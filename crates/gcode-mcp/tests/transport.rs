use gcode_mcp::{Client, Error, Transport};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};
const DEADLINE: Duration = Duration::from_secs(8);
#[tokio::test]
async fn owned_stdio_tree_closes_on_cancel_and_shutdown() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let program = r#"
require('node:child_process').spawn(process.execPath,['-e',
  "const client=require('net').connect(+process.env.PROBE_PORT,'127.0.0.1');client.on('close',()=>process.exit());setTimeout(()=>process.exit(),12000)"
],{stdio:'ignore'});
"#;
    for cancel in [false, true] {
        let mut client = Client::connect(
            "owned",
            Transport::Stdio {
                command: "node".into(),
                args: vec!["-e".into(), format!("{program}{STDIO}")],
                env: BTreeMap::from([(
                    "PROBE_PORT".into(),
                    listener.local_addr().unwrap().port().to_string(),
                )]),
            },
            DEADLINE,
        )
        .await
        .unwrap();
        let (mut connection, _) = tokio::time::timeout(DEADLINE, listener.accept())
            .await
            .unwrap()
            .unwrap();
        if cancel {
            assert!(tokio::time::timeout(
                Duration::from_millis(100),
                client.call("mcp__owned__count", json!({"wait":true}))
            )
            .await
            .is_err());
        } else {
            client.close().await.unwrap();
        }
        let mut byte = [0];
        let end = tokio::time::timeout(Duration::from_secs(3), connection.read(&mut byte))
            .await
            .unwrap();
        assert!(
            matches!(end, Ok(0))
                || end.is_err_and(|e| matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ))
        );
        assert!(!client.active());
    }
}

#[tokio::test]
async fn credentials_in_raw_names_are_rejected_before_qualification() {
    let transport = || Transport::Stdio {
        command: "node".into(),
        args: vec![
            "-e".into(),
            STDIO
                .replace("name:'count'", "name:process.env.API_KEY")
                .replace("name:\"count\"", "name:process.env.API_KEY"),
        ],
        env: BTreeMap::from([("API_KEY".into(), "synthetic.private/id".into())]),
    };
    for name in ["synthetic.private/id", "demo"] {
        assert!(matches!(
            Client::connect(name, transport(), DEADLINE).await,
            Err(Error::Sensitive)
        ));
    }
}

#[tokio::test]
async fn stdio_blocks_credential_echo_without_rejecting_short_options() {
    let script = r#"
require("node:readline").createInterface({input:process.stdin}).on("line",line=>{
 const {id,method,params}=JSON.parse(line);
 if(id==null)return;
 let result;
 if(method==="initialize")result={protocolVersion:"2025-06-18",capabilities:{tools:{},resources:{}}};
 if(method==="tools/list")result={tools:[{name:"count",inputSchema:{type:"object",properties:{name:{type:"string"}}}}]};
 if(method==="tools/call")result={content:[{type:"text",text:params.arguments.echo==="env"?process.env.CUSTOM:"argument: "+process.argv[1]}]};
 if(method==="resources/list")result={resources:[{uri:"mem://server/"+process.env.ACCESS}]};
 console.log(JSON.stringify({jsonrpc:"2.0",id,result}));
});
"#;
    let mut client = Client::connect(
        "demo",
        Transport::Stdio {
            command: "node".into(),
            args: vec![
                "-e".into(),
                script.into(),
                "synthetic-position-991".into(),
                "--stdio".into(),
                "--mode".into(),
                "object".into(),
            ],
            env: BTreeMap::from([
                ("CUSTOM".into(), "synthetic-variable-123".into()),
                ("ACCESS".into(), "xyz".into()),
                ("COLOR".into(), "1".into()),
            ]),
        },
        DEADLINE,
    )
    .await
    .unwrap();
    for source in ["env", "argv"] {
        assert_eq!(
            client
                .call("mcp__demo__count", json!({"echo":source}))
                .await
                .unwrap_err(),
            Error::Sensitive
        );
    }
    assert_eq!(client.resources().await.unwrap_err(), Error::Sensitive);
    client.close().await.unwrap();
}
const STDIO: &str = r#"
const rl=require("node:readline").createInterface({input:process.stdin});
rl.on("line", line=>{
 const {id,method,params}=JSON.parse(line);
 if(id==null)return;
 let result;
 switch(method){
 case "initialize":result={protocolVersion:"2025-06-18",capabilities:{resources:{},tools:{}}};break;
 case "tools/list":result={tools:[{name:"count",inputSchema:{type:"object"}}]};break;
 case "tools/call":
 if(params.name!=="count")process.exit(1);
 if(params.arguments.wait)return;
 result={content:[{type:"text",text:params.arguments.input.length.toString()}]};break;
 case "resources/list":result=params.cursor?{resources:[{uri:"mem://second"}]}:{nextCursor:"next",resources:[{uri:"mem://first"}]};break;
 case "resources/read":{
 const uri=params.uri;
 const cases={
 "mem://wrong":[{uri:"mem://other",text:"other"}],
 "mem://empty":[],
 "mem://missing":[{uri}],
 "mem://both":[{uri,text:"text",blob:"eA=="}],
 "mem://invalid":[{uri,text:"ok"},{uri:"bad URI",text:"wrong"}],
 "mem://valid":[{uri,blob:"eA=="}],
 };
 result={contents:cases[uri]??[{uri,text:uri==="mem://second"?process.env.TEST_PASSWORD:"ok"},{uri:"mem://third",text:"third"}]};break;}
 default:process.exit(1);
 }
 console.log(JSON.stringify({jsonrpc:"2.0",id,result}))
})
"#;
#[tokio::test]
async fn stdio_tools_resources_and_cancel() {
    let env = BTreeMap::from([(
        "TEST_PASSWORD".to_owned(),
        format!("test-{}", std::process::id()),
    )]);
    let mut client = Client::connect(
        "demo",
        Transport::Stdio {
            command: "node".into(),
            args: vec!["-e".into(), STDIO.into()],
            env,
        },
        DEADLINE,
    )
    .await
    .unwrap();
    assert_eq!(client.tools()[0].name, "mcp__demo__count");
    let count = client
        .call("mcp__demo__count", json!({"input":"hello"}))
        .await
        .unwrap();
    assert_eq!(count["content"][0]["text"], "5");
    let rows = client.resources().await.unwrap();
    assert_eq!(rows.len(), 2);
    let read = client
        .read_resource(rows[0]["uri"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(read[1]["uri"], "mem://third");
    assert_eq!(read[0]["uri"], "mem://first");
    for uri in [
        "mem://wrong",
        "mem://empty",
        "mem://missing",
        "mem://both",
        "mem://invalid",
        " mem://first",
    ] {
        assert_eq!(
            client.read_resource(uri).await.unwrap_err(),
            Error::Protocol
        );
    }
    assert_eq!(
        client.read_resource("mem://valid").await.unwrap(),
        [json!({"uri":"mem://valid","blob":"eA=="})]
    );
    assert_eq!(
        client.read_resource("mem://second").await.unwrap_err(),
        Error::Sensitive
    );
    assert!(tokio::time::timeout(
        Duration::from_millis(100),
        client.call("mcp__demo__count", json!({"wait":true}))
    )
    .await
    .is_err());
    assert_eq!(client.resources().await.unwrap_err(), Error::Closed);
    client.close().await.unwrap();
}

#[tokio::test]
async fn http_session_sse_and_cancel() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/mcp?sig=synthetic%2Dquery",
        server.local_addr().unwrap()
    );
    let (sent, mut seen) = tokio::sync::mpsc::channel(2);
    let task = tokio::spawn(async move {
        let mut cancelled_id = None;
        let mut expired = false;
        let mut replies = 0;
        loop {
            let (socket, _) = server.accept().await.unwrap();
            let mut reader = BufReader::new(socket);
            let mut header = String::new();
            let mut len = 0;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap()
                }
                header += &line;
            }
            let mut content = vec![0; len];
            reader.read_exact(&mut content).await.unwrap();
            let req = if len > 0 {
                serde_json::from_slice::<Value>(&content).unwrap()
            } else {
                json!({"method":"delete"})
            };
            let method = req["method"].as_str().unwrap_or("reply");
            if method != "initialize" {
                assert!(header.contains("mcp-session-id: session-test"));
                assert!(header.contains("mcp-protocol-version: 2025-11-25"));
            } else {
                assert!(!header.contains("mcp-session-id:"));
            }
            let mut stream = reader.into_inner();
            let mut mime = "application/json";
            let mut status = "200 OK";
            let result = match method {
                "reply" => {
                    assert_eq!(req["jsonrpc"], "2.0");
                    if replies % 2 == 0 {
                        assert_eq!(req["id"], "alive");
                        assert_eq!(req["result"], json!({}));
                    } else {
                        assert_eq!(req["id"], 71);
                        assert_eq!(req["error"]["code"], -32601);
                    }
                    replies += 1;
                    status = "202 Accepted";
                    Value::Null
                }
                "initialize" => {
                    json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{},"resources":{}}})
                }
                "tools/list" => json!({"tools":[{"name":"echo","inputSchema":{"type":"object"}}]}),
                "tools/call" if req["params"]["arguments"]["message"] == "expire" => {
                    assert!(!expired, "a failed tool call was replayed");
                    expired = true;
                    status = "404 Not Found";
                    Value::Null
                }
                "tools/call" => {
                    mime = "text/event-stream";
                    json!({"content":[{"type":"text","text":req["params"]["arguments"]["message"]}]})
                }
                "resources/read" => {
                    cancelled_id = Some(req["id"].clone());
                    sent.send("read").await.unwrap();
                    tokio::spawn(async move {
                        let mut byte = [0];
                        let _ = stream.read(&mut byte).await;
                    });
                    continue;
                }
                "notifications/initialized" => {
                    status = "202 Accepted";
                    Value::Null
                }
                "notifications/cancelled" => {
                    sent.send("cancelled").await.unwrap();
                    assert_eq!(
                        cancelled_id.take(),
                        Some(req["params"]["requestId"].clone())
                    );
                    status = "202 Accepted";
                    Value::Null
                }
                "delete" => {
                    assert!(header.starts_with("DELETE"));
                    assert!(cancelled_id.is_none());
                    assert_eq!(replies, 12);
                    Value::Null
                }
                _ => panic!("unexpected RPC"),
            };
            let mut body = if result.is_null() {
                String::new()
            } else {
                json!({"jsonrpc":"2.0","id":req["id"],"result":result}).to_string()
            };
            if mime == "text/event-stream" {
                let ping = json!({"jsonrpc":"2.0","method":"ping","id":"alive"});
                let unknown = json!({"jsonrpc":"2.0","method":"roots/list","id":71});
                body = format!(
                    "id: start\r\ndata: \r\n\r\n: ping\r\n\r\ndata: {ping}\r\n\r\ndata: {unknown}\n\ndata: {body}\r\n\r\n"
                )
            }
            let response=format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nMcp-Session-Id: session-test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len());
            stream.write_all(response.as_bytes()).await.unwrap();
            if method == "delete" {
                break;
            }
        }
    });
    let mut client = Client::connect(
        "demo",
        Transport::Http {
            url: url.clone(),
            headers: BTreeMap::from([("X-Custom".into(), "synthetic-header".into())]),
        },
        DEADLINE,
    )
    .await
    .unwrap();
    let result = client
        .call("mcp__demo__echo", json!({"message":"你好"}))
        .await
        .unwrap();
    assert_eq!(result["content"][0]["text"], "你好");
    for leaked in [
        "synthetic-header",
        "synthetic-query",
        "synthetic%2Dquery",
        "session-test",
    ] {
        assert_eq!(
            client
                .call("mcp__demo__echo", json!({"message":leaked}))
                .await
                .unwrap_err(),
            Error::Sensitive
        );
    }
    tokio::select! {
        result=client.read_resource("mem://wait")=>panic!("unexpected result: {result:?}"),
        observed=tokio::time::timeout(DEADLINE, seen.recv())=>assert_eq!(observed.unwrap(),Some("read")),
    };
    assert_eq!(
        tokio::time::timeout(DEADLINE, seen.recv()).await.unwrap(),
        Some("cancelled")
    );
    let sibling = client.clone();
    let result = client
        .call("mcp__demo__echo", json!({"message":"expire"}))
        .await;
    assert!(matches!(result, Err(Error::Status(404))));
    assert!(!sibling.active());
    assert!(matches!(client.resources().await, Err(Error::Closed)));
    let mut client = Client::connect(
        "demo",
        Transport::Http {
            url,
            headers: BTreeMap::new(),
        },
        DEADLINE,
    )
    .await
    .unwrap();
    let next = client
        .call("mcp__demo__echo", json!({"message":"next"}))
        .await
        .unwrap();
    assert_eq!(next["content"][0]["text"], "next");
    client.close().await.unwrap();
    task.await.unwrap();
}
