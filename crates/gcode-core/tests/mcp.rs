#![cfg(any(windows, target_os = "macos"))]
mod common;
use common::{receive, respond, Project};
use gcode_agent::Delivery;
use gcode_ai::{Message, Protocol};
use gcode_core::{Application, Submission};
use gcode_progress::Progress;
use serde_json::{json, Value};
use std::io;

const PROGRAM: &str = r#"
require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
 const {method,id,params}=JSON.parse(line);
 if(id===undefined)return;
 let result;
 switch(method){
 case 'initialize': result={protocolVersion:'2025-11-25',capabilities:{tools:{},resources:{}}};break;
 case 'tools/list':result={tools:[{name:'sum',description:'add',inputSchema:{type:'object'}}]};break;
 case 'tools/call':result={content:[{type:'text',text:String(params.arguments.a+params.arguments.b)}]};break;
 case 'resources/list':result={resources:[{uri:'memory://entry'}]};break;
 case 'resources/read':result={contents:[{uri:params.uri,text:'value'}]};break;
 default:process.exit(12);
 }
 console.log(JSON.stringify({jsonrpc:'2.0',id,result}))
})"#;

#[tokio::test]
async fn interrupt_during_mcp_discovery_closes_the_connection_before_model_dispatch(
) -> io::Result<()> {
    use std::{sync::Arc, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };
    let (dir, app, model) = Project::open()?;
    model.set_nonblocking(true)?;
    let server = TcpListener::bind("127.0.0.1:0").await?;
    let config = json!({"type":"remote","url":format!("http://{}/mcp",server.local_addr()?),"scope":"user","timeout":30000});
    let path = "/api/config/mcp/discovery";
    let save = app.mcp.route("POST", path, &config);
    let reject = async {
        let (mut socket, _) = server.accept().await?;
        let mut data = [0; 4096];
        assert!(socket.read(&mut data).await? > 0);
        socket
            .write_all(
                b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
    };
    let (saved, rejected) =
        timeout(Duration::from_secs(5), async { tokio::join!(save, reject) }).await?;
    rejected?;
    assert_eq!(saved.unwrap().unwrap()["reloadFailed"], true);
    let app = Arc::new(app);
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let pending = {
        let app = app.clone();
        let route = format!("/api/session/{sid}/prompt");
        tokio::spawn(async move {
            app.prompt(
                "POST",
                &route,
                &json!({"id":"pending","text":"check"}),
                |_, _| {},
            )
            .await
            .unwrap()
        })
    };
    let (mut socket, _) = timeout(Duration::from_secs(5), server.accept()).await??;
    let mut data = [0; 4096];
    assert!(timeout(Duration::from_secs(3), socket.read(&mut data)).await?? > 0);
    let interrupt = format!("/api/session/{sid}/interrupt");
    let active = app
        .prompt("GET", "/api/session/active", &Value::Null, |_, _| {})
        .await
        .unwrap()?;
    let body = serde_json::json!({"runID":active[&sid]["runID"]});
    let stop = app.prompt("POST", &interrupt, &body, |_, _| {});
    assert_eq!(
        timeout(Duration::from_secs(2), stop).await?.unwrap()?["interrupted"],
        true
    );
    assert_eq!(
        pending.await?.unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    let mut tail = Vec::new();
    timeout(Duration::from_secs(2), socket.read_to_end(&mut tail)).await??;
    assert!(app.running(&sid)?.is_none());
    assert_eq!(
        model.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    app.mcp
        .route("DELETE", path, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    Ok(())
}

#[tokio::test]
async fn shutdown_releases_http_sessions_even_with_unresponsive_peer() -> io::Result<()> {
    use std::time::Duration;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
        time::timeout,
    };
    let (_dir, app, _model) = Project::open()?;
    let mut peers = Vec::new();
    for name in ["slow", "normal"] {
        let server = TcpListener::bind("127.0.0.1:0").await?;
        let config = json!({"type":"remote","url":format!("http://{}/mcp",server.local_addr()?),"scope":"user","timeout":30000});
        peers.push(tokio::spawn(async move {
            for method in ["initialize", "notifications/initialized", "DELETE"] {
                let (socket, _) = server.accept().await?;
                let mut reader = BufReader::new(socket);
                let mut header = String::new();
                while !header.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut header).await?, 0);
                }
                let header = header.to_ascii_lowercase();
                if method == "DELETE" {
                    assert!(header.starts_with("delete /mcp "));
                    assert!(header.contains(&format!("mcp-session-id: session-{name}\r\n")));
                    if name == "slow" {
                        let _ = reader.read(&mut [0]).await;
                    } else {
                        reader.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").await?;
                    }
                    continue;
                }
                let size = header.lines().find_map(|line|line.strip_prefix("content-length: ")).unwrap().parse::<usize>().unwrap();
                let mut data = vec![0;size];
                reader.read_exact(&mut data).await?;
                let request:Value=serde_json::from_slice(&data)?;
                assert_eq!(request["method"],method);
                let (status,body) = if method=="initialize" {
                    ("200 OK",json!({"jsonrpc":"2.0","id":request["id"],"result":{"protocolVersion":"2025-11-25","capabilities":{}}}).to_string())
                } else {
                    ("202 Accepted",String::new())
                };
                reader.write_all(format!("HTTP/1.1 {status}\r\nMcp-Session-Id: session-{name}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await?;
            }
            Ok::<_,io::Error>(())
        }));
        let path = format!("/api/config/mcp/{name}");
        let saved = app
            .mcp
            .route("POST", &path, &config)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved["reloadFailed"], false);
    }
    let error = timeout(Duration::from_secs(5), app.mcp.shutdown())
        .await?
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    for peer in peers {
        timeout(Duration::from_secs(2), peer).await???;
    }
    assert_eq!(
        app.mcp
            .route("POST", "/api/config/mcp/after", &json!({}))
            .await
            .unwrap()
            .unwrap_err()
            .code,
        "MCP_SHUTDOWN"
    );
    app.mcp.shutdown().await
}

#[tokio::test]
async fn expired_remote_session_reconnects_only_on_next_request() -> io::Result<()> {
    use std::{io::Write, net::TcpListener};
    let (_dir, app, _model) = Project::open()?;
    let server = TcpListener::bind("127.0.0.1:0")?;
    let config = json!({"type":"remote","url":format!("http://{}/mcp",server.local_addr()?),"scope":"user","timeout":4000});
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for generation in 1..=2 {
            for method in ["initialize", "notifications/initialized", "resources/read"] {
                let (mut stream, req) = common::receive_json(&server)?;
                assert_eq!(req["method"], method);
                let (status, body) = match method {
                    "initialize" => ("200 OK", json!({"jsonrpc":"2.0","id":req["id"],"result":{"protocolVersion":"2025-11-25","capabilities":{"resources":{}}}}).to_string()),
                    "notifications/initialized" => ("202 Accepted", String::new()),
                    _ => {
                        let uri = format!("memory://entry/{generation}");
                        assert_eq!(req["params"]["uri"], uri);
                        if generation == 1 {
                            ("404 Not Found", String::new())
                        } else {
                            ("200 OK", json!({"jsonrpc":"2.0","id":req["id"],"result":{"contents":[{"uri":uri,"text":"recovered"}]}}).to_string())
                        }
                    }
                };
                write!(stream,"HTTP/1.1 {status}\r\nMcp-Session-Id: generation-{generation}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())?;
            }
        }
        Ok(())
    });
    let saved = app
        .mcp
        .route("POST", "/api/config/mcp/archive", &config)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved["reloadFailed"], false);
    let read = "/api/mcp/archive/resources/read";
    let error = app
        .mcp
        .route("POST", read, &json!({"uri":"memory://entry/1"}))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, "MCP_CONNECTION_FAILED");
    let status = app
        .mcp
        .route("GET", "/api/mcp/status", &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status["archive"]["status"], "disconnected");
    let resource = app
        .mcp
        .route("POST", read, &json!({"uri":"memory://entry/2"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resource["contents"][0]["text"], "recovered");
    worker.await??;
    Ok(())
}

#[tokio::test]
async fn mcp_description_round_trips_without_exposing_server_credentials() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let path = "/api/config/mcp/docs";
    let cfg = json!({"type":"remote","enabled":false,"url":"https://example.invalid/mcp",
        "headers":{"X-Test":"private-value"},"description":"Docs","scope":"user"});
    app.mcp.route("POST", path, &cfg).await.unwrap().unwrap();
    for patch in [
        json!({"description":false}),
        json!({"description":"x".repeat(4097)}),
        json!({"scope":"project"}),
        json!({"oauth":{"clientId":"client"}}),
    ] {
        assert!(app.mcp.route("PATCH", path, &patch).await.unwrap().is_err());
    }
    let row = app
        .mcp
        .route("GET", path, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row["description"], "Docs");
    assert!(!row.to_string().contains("private-value"));
    let patch = json!({"description":"Team docs"});
    app.mcp.route("PATCH", path, &patch).await.unwrap().unwrap();
    drop(app);
    let app = Application::open(&dir.0)?;
    let rows = app
        .mcp
        .route("GET", "/api/config/mcp", &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rows[0]["description"], "Team docs");
    assert_eq!(rows[0]["scope"], "user");
    assert!(!rows.to_string().contains("private-value"));
    app.mcp
        .route("PATCH", path, &json!({"description":""}))
        .await
        .unwrap()
        .unwrap();
    let row = app
        .mcp
        .route("GET", path, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row["description"], "");
    Ok(())
}

#[tokio::test]
async fn metadata_updates_preserve_live_and_disconnected_servers_and_disabled_survives_restart(
) -> io::Result<()> {
    let (dir, app, _) = Project::open()?;
    let path = "/api/config/mcp/probe";
    let starts = dir.0.join("started");
    let program = format!("require('fs').appendFileSync(process.env.STARTS,'x');{PROGRAM}");
    let config =
        json!({"type":"local","command":["node","-e",program],"environment":{"STARTS":starts}});
    let disconnect = "/api/mcp/probe/disconnect";
    let connect = "/api/mcp/probe/connect";
    let status = "/api/mcp/status";
    let m = &app.mcp;
    assert_eq!(
        m.route("POST", path, &config).await.unwrap().unwrap()["reloadFailed"],
        false
    );
    let clients = m
        .clients(Protocol::Chat, &Progress::default(), |e| panic!("{e}"))
        .await;
    m.route("PATCH", path, &json!({"description":"first"}))
        .await
        .unwrap()
        .unwrap();
    assert!(clients[0].active());
    m.route("POST", disconnect, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert!(!clients[0].active());
    m.route(
        "PATCH",
        path,
        &json!({"description":"second","enabled":true}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        m.route("GET", status, &Value::Null).await.unwrap().unwrap()["probe"]["status"],
        "disconnected"
    );
    assert!(m
        .clients(Protocol::Chat, &Progress::default(), |e| panic!("{e}"))
        .await
        .is_empty());
    assert_eq!(std::fs::read_to_string(&starts)?, "x");
    m.route("POST", connect, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read_to_string(&starts)?, "xx");
    m.route("PATCH", path, &json!({"enabled":false}))
        .await
        .unwrap()
        .unwrap();
    m.route("POST", disconnect, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        m.route("GET", status, &Value::Null).await.unwrap().unwrap()["probe"]["status"],
        "disabled"
    );
    drop(app);
    let app = Application::open(&dir.0)?;
    for (method, route) in [("POST", connect), ("GET", "/api/mcp/probe/resources")] {
        let err = app
            .mcp
            .route(method, route, &Value::Null)
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(err.code, "MCP_DISABLED");
    }
    assert_eq!(std::fs::read_to_string(&starts)?, "xx");
    app.mcp
        .route("PATCH", path, &json!({"enabled":true}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read_to_string(starts)?, "xxx");
    app.mcp
        .route("DELETE", path, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    Ok(())
}

#[tokio::test]
async fn configured_tools_reach_model_and_disabled_client_stops() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let path = "/api/config/mcp/arithmetic";
    let secret = format!("test-{}", std::process::id());
    let config = json!({"type":"local","command":["node","-e",PROGRAM],"scope":"user","environment":{"TEST_PASSWORD":secret}});
    let saved = app.mcp.route("POST", path, &config).await.unwrap().unwrap();
    assert_eq!(saved["reloadFailed"], false);
    let row = app
        .mcp
        .route("GET", path, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert!(!row.to_string().contains(&secret));
    assert!(!std::fs::read_to_string(dir.0.join(".gcode/mcp.json"))?.contains(&secret));
    drop(app);
    let app = Application::open(&dir.0)?;
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (socket, req) = receive(&listener)?;
        let tools = req["tools"].as_array().unwrap();
        for name in ["sum", "read_resource", "list_resources"] {
            assert!(tools
                .iter()
                .any(|v| v["function"]["name"] == format!("mcp__arithmetic__{name}")));
        }
        respond(
            socket,
            json!({"tool_calls":[{"index":0,"id":"calc","type":"function","function":{"name":"mcp__arithmetic__sum","arguments":json!({"a":500,"b":113}).to_string()}}]}),
        )?;
        let (socket, req) = receive(&listener)?;
        let msg = req["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(msg["tool_call_id"], "calc");
        assert!(msg["content"].as_str().unwrap().contains("613"));
        respond(socket, json!({"content":"done"}))
    });
    let submission = Submission {
        session: app.sessions.create(&dir.0)?,
        connection: "connection".into(),
        model: "vendor/model".into(),
        effort: None,
        input: Message::User {
            text: "sum".into(),
            images: vec![],
        },
        delivery: Delivery::Steer,
    };
    assert_eq!(app.submit(submission, |_| {}).await?, "done");
    worker.await??;
    let resource = app
        .mcp
        .route(
            "POST",
            "/api/mcp/arithmetic/resources/read",
            &json!({"uri":"memory://entry"}),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resource["contents"][0]["text"], "value");
    let mut progress = Progress::default();
    let mut clients = app
        .mcp
        .clients(Protocol::Chat, &progress, |e| panic!("{e}"))
        .await;
    assert_eq!(clients.len(), 1);
    progress.begin_plan();
    assert!(app
        .mcp
        .clients(Protocol::Chat, &progress, |e| panic!("{e}"))
        .await
        .is_empty());
    app.mcp
        .route(
            "POST",
            "/api/experimental/mcp/arithmetic/disconnect",
            &Value::Null,
        )
        .await
        .unwrap()
        .unwrap();
    assert!(!clients[0].active());
    assert!(clients[0].resources().await.is_err());
    app.mcp
        .route("DELETE", path, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    Ok(())
}
