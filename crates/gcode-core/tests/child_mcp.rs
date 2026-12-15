#![cfg(any(windows, target_os = "macos"))]
mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

const ECHO: &str = "mcp__local__echo";
const READ: &str = "mcp__local__read_resource";

fn reply(mut socket: TcpStream, session: &str, id: &Value, result: Value) -> io::Result<()> {
    let (status, body) = if id.is_null() {
        ("202 Accepted", String::new())
    } else {
        (
            "200 OK",
            json!({"jsonrpc":"2.0","id":id,"result":result}).to_string(),
        )
    };
    write!(socket,"HTTP/1.1 {status}\r\nMcp-Session-Id: {session}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
}

fn serve(listener: TcpListener, expected: usize) -> io::Result<HashMap<String, String>> {
    listener.set_nonblocking(true)?;
    let end = Instant::now() + Duration::from_secs(25);
    let mut open = HashSet::new();
    let mut owners = HashMap::new();
    let mut pending: Option<(TcpStream, String, Value, Value)> = None;
    let mut created = 0;
    loop {
        let mut socket = match listener.accept() {
            Ok((socket, _)) => socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(3));
                continue;
            }
            Err(e) => return Err(e),
        };
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_secs(4)))?;
        let mut reader = BufReader::new(&socket);
        let mut session = String::new();
        let mut size = 0;
        let mut delete = false;
        for line in reader.by_ref().lines() {
            let line = line?;
            if line.is_empty() {
                break;
            }
            if line.starts_with("DELETE ") {
                delete = true
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("mcp-session-id") {
                    session = value.trim().into()
                }
                if name.eq_ignore_ascii_case("content-length") {
                    size = value.trim().parse().unwrap()
                }
            }
        }
        if delete {
            assert!(open.remove(&session));
            write!(
                socket,
                "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
            )?;
            if open.is_empty() && created == expected {
                return Ok(owners);
            }
            continue;
        }
        let mut bytes = vec![0; size];
        reader.read_exact(&mut bytes)?;
        let request: Value = serde_json::from_slice(&bytes)?;
        let id = &request["id"];
        let params = &request["params"];
        let method = request["method"].as_str().unwrap();
        if method != "initialize" {
            assert!(open.contains(&session));
        }
        let result = match method {
            "initialize" => {
                assert!(session.is_empty());
                created += 1;
                assert!(created <= expected, "unexpected additional MCP connection");
                session = format!("connection-{created}");
                open.insert(session.clone());
                json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{},"resources":{}}})
            }
            "notifications/initialized" => Value::Null,
            "tools/list" => {
                json!({"tools":[{"name":"echo","description":"echo","inputSchema":{"type":"object","properties":{"tag":{"type":"string"}}}}]})
            }
            "tools/call" => {
                assert_eq!(params["name"], "echo");
                let tag = params["arguments"]["tag"].as_str().unwrap();
                assert!(owners.insert(tag.to_owned(), session.clone()).is_none());
                let value = json!({"content":[{"type":"text","text":format!("echo-{tag}")}]});
                if tag != "parent" {
                    // Both child calls must be in flight before either can finish.
                    if let Some((peer, saved, call, output)) = pending.take() {
                        assert_ne!(session, saved);
                        reply(peer, &saved, &call, output)?;
                    } else {
                        pending = Some((socket, session, id.clone(), value));
                        continue;
                    }
                }
                value
            }
            "resources/read" => {
                let tag = params["uri"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("memory://")
                    .unwrap();
                assert_eq!(owners[tag], session);
                json!({"contents":[{"uri":params["uri"],"text":format!("resource-{tag}")}]})
            }
            _ => panic!("unexpected MCP request {method}"),
        };
        reply(socket, &session, id, result)?;
    }
}

fn call(id: &str, name: &str, args: Value) -> Value {
    json!({"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}]})
}
fn exposed(request: &Value, expected: bool) {
    for name in [ECHO, READ, "mcp__local__list_resources"] {
        assert_eq!(
            request["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["function"]["name"] == name),
            expected,
            "{name}"
        );
    }
}
fn result(request: &Value, id: &str, needle: &str) {
    let last = request["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["tool_call_id"], id);
    assert!(last["content"].as_str().unwrap().contains(needle), "{last}");
}

fn parallel(model: &TcpListener) -> io::Result<()> {
    let (socket, req) = receive(model)?;
    exposed(&req, true);
    respond(
        socket,
        call(
            "siblings",
            "subagent",
            json!({"tasks":[{"agent":"worker","prompt":"left assignment"},{"prompt":"right assignment"}]}),
        ),
    )?;
    for (socket, req) in [receive(model)?, receive(model)?] {
        exposed(&req, true);
        let tag = if req["messages"].to_string().contains("left assignment") {
            "left"
        } else {
            assert!(req["messages"].to_string().contains("right assignment"));
            "right"
        };
        respond(socket, call(tag, ECHO, json!({"tag":tag})))?;
    }
    for (socket, req) in [receive(model)?, receive(model)?] {
        let tag = if req["messages"].to_string().contains("left assignment") {
            "left"
        } else {
            "right"
        };
        result(&req, tag, &format!("echo-{tag}"));
        respond(
            socket,
            call(
                &format!("read-{tag}"),
                READ,
                json!({"uri":format!("memory://{tag}")}),
            ),
        )?;
    }
    for _ in 0..2 {
        let (socket, req) = receive(model)?;
        let tag = if req["messages"].to_string().contains("left assignment") {
            "left"
        } else {
            "right"
        };
        let name = format!("resource-{tag}");
        result(&req, &format!("read-{tag}"), &name);
        respond(socket, json!({"content":name}))?;
    }
    let (socket, req) = receive(model)?;
    result(&req, "siblings", "resource-left");
    result(&req, "siblings", "resource-right");
    respond(socket, call("parent", ECHO, json!({"tag":"parent"})))?;
    let (socket, req) = receive(model)?;
    result(&req, "parent", "echo-parent");
    respond(socket, json!({"content":"done"}))
}

fn restricted(model: &TcpListener, plan: bool) -> io::Result<()> {
    let (mut socket, req) = receive(model)?;
    exposed(&req, !plan);
    if plan {
        respond(
            socket,
            call("forbidden-parent", ECHO, json!({"tag":"unexpected"})),
        )?;
        let (next, req) = receive(model)?;
        result(&req, "forbidden-parent", "Tool unavailable");
        socket = next;
    }
    let agent = if plan { "worker" } else { "planner" };
    respond(
        socket,
        call(
            "child",
            "subagent",
            json!({"tasks":[{"agent":agent,"prompt":"inspect"}]}),
        ),
    )?;
    let (socket, req) = receive(model)?;
    exposed(&req, false);
    respond(
        socket,
        call(
            "forbidden-child",
            READ,
            json!({"uri":"memory://unexpected"}),
        ),
    )?;
    let (socket, req) = receive(model)?;
    result(&req, "forbidden-child", "Tool unavailable");
    respond(socket, json!({"content":"restricted child done"}))?;
    let (socket, req) = receive(model)?;
    result(&req, "child", "restricted child done");
    respond(socket, json!({"content":"done"}))
}

async fn exercise(
    text: &str,
    expected: usize,
    model: impl FnOnce(&TcpListener) -> io::Result<()>,
) -> io::Result<HashMap<String, String>> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let mcp = TcpListener::bind("127.0.0.1:0")?;
    let config = json!({"type":"remote","url":format!("http://{}/mcp",mcp.local_addr()?),"scope":"user","timeout":6000});
    let worker = tokio::task::spawn_blocking(move || serve(mcp, expected));
    let saved = app
        .mcp
        .route("POST", "/api/config/mcp/local", &config)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved["reloadFailed"], false);
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{sid}/prompt"),
        &json!({"id":"start","text":text}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    model(&listener)?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    app.mcp.shutdown().await?;
    worker.await?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn siblings_use_independent_sessions_for_tools_and_resources() -> io::Result<()> {
    let owners = exercise("delegate", 3, parallel).await?;
    assert_eq!(owners["parent"], "connection-1");
    assert_eq!(owners.values().collect::<HashSet<_>>().len(), 3);
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plan_blocks_parent_and_worker_mcp_calls() -> io::Result<()> {
    assert!(
        exercise("/plan inspect", 1, |model| restricted(model, true))
            .await?
            .is_empty()
    );
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn planner_does_not_open_an_mcp_session() -> io::Result<()> {
    assert!(exercise("delegate", 1, |model| restricted(model, false))
        .await?
        .is_empty());
    Ok(())
}
