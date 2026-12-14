use crate::{
    local_pty::{Event, Session, Size},
    native_http::{Reply, json_reply},
    os::random_uuid,
    pairing::DeviceAccess,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt, stream};
use http_body_util::{BodyExt, Empty, StreamBody};
use hyper::{
    Request, Response,
    body::{Bytes, Frame, Incoming},
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    io,
    path::{Component, Path},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::watch,
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::server::create_response_with_body,
        protocol::{Role, WebSocketConfig},
    },
};

const HISTORY_BYTES: usize = 1024 * 1024;
const INPUT_BYTES: usize = 262_144;
const DEADLINE: Duration = Duration::from_secs(5);
const WATCH: Duration = Duration::from_secs(1);
static TABS: LazyLock<Mutex<HashMap<String, Arc<Tab>>>> = LazyLock::new(Mutex::default);

struct Tab {
    device: DeviceAccess,
    state: Mutex<State>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    session: Option<Session>,
    cursor: u64,
    bytes: usize,
    chunks: VecDeque<(u64, Arc<str>)>,
    ended: Option<Instant>,
}

impl Tab {
    fn push(&self, event: Event) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.ended.is_some() {
            return;
        }
        match event {
            Event::Data(text) => {
                state.cursor += 1;
                let id = state.cursor;
                state.bytes += text.len();
                state.chunks.push_back((id, text.into()));
                while state.bytes > HISTORY_BYTES || state.chunks.len() > 4096 {
                    let Some((_, oldest)) = state.chunks.pop_front() else {
                        break;
                    };
                    state.bytes -= oldest.len();
                }
            }
            Event::Closed => {
                state.session = None;
                state.ended = Some(Instant::now());
            }
        }
        self.changed.send_replace(());
    }

    fn input(&self, data: &str) -> Result<(), &'static str> {
        if data.len() > INPUT_BYTES {
            return Err("input_too_large");
        }
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .session
            .as_ref()
            .ok_or("terminal_closed")?
            .input(data.to_owned())
    }

    fn next(&self, cursor: u64) -> Option<Output> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((first, _)) = state.chunks.front() {
            let index = cursor.saturating_add(1).saturating_sub(*first) as usize;
            if let Some((id, text)) = state.chunks.get(index) {
                return Some(Output::Data(*id, text.clone()));
            }
        }
        state.ended.map(|_| Output::Exit)
    }
}

enum Output {
    Data(u64, Arc<str>),
    Exit,
}

#[cfg(test)]
pub(crate) fn registered(sid: &str) -> bool {
    TABS.lock().unwrap().contains_key(sid)
}

fn lookup(device: &DeviceAccess, sid: &str) -> Option<Arc<Tab>> {
    TABS.lock()
        .ok()?
        .get(sid)
        .filter(|tab| tab.device.same_device(device))
        .cloned()
}

fn remove(device: &DeviceAccess, sid: &str) -> bool {
    let mut tabs = TABS.lock().unwrap_or_else(|e| e.into_inner());
    if tabs.get(sid).is_none_or(|t| !t.device.same_device(device)) {
        return false;
    }
    if let Some(tab) = tabs.remove(sid) {
        tab.push(Event::Closed);
    }
    true
}

pub fn close_revoked() {
    TABS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|_, tab| {
            if tab.device.valid() {
                return true;
            }
            tab.push(Event::Closed);
            false
        });
}

fn size(body: &Value) -> Option<Size> {
    let cols = body["cols"].as_u64()?;
    let rows = body["rows"].as_u64()?;
    ((2..=1000).contains(&cols) && (1..=1000).contains(&rows)).then(|| Size::new(cols, rows))
}

fn fail(status: u16, code: &str) -> Reply {
    json_reply(status, json!({"code":code,"success":false}))
}

fn create(body: &Value, grant: DeviceAccess) -> Reply {
    let Some(size) = size(body) else {
        return fail(400, "invalid_size");
    };
    let cwd = Path::new(body["cwd"].as_str().unwrap_or_default());
    if !cwd.is_absolute() || cwd.components().any(|c| c == Component::ParentDir) || !cwd.is_dir() {
        return fail(400, "invalid_directory");
    }
    let sid = random_uuid();
    let tab = Arc::new(Tab {
        device: grant.clone(),
        state: Mutex::default(),
        changed: watch::channel(()).0,
    });
    {
        let mut tabs = TABS.lock().unwrap_or_else(|e| e.into_inner());
        if !grant.valid() {
            return fail(401, "pairing_revoked");
        }
        if tabs.len() >= 64
            || tabs
                .values()
                .filter(|t| t.device.same_device(&grant))
                .count()
                >= 16
        {
            return fail(429, "terminal_limit");
        }
        tabs.insert(sid.clone(), tab.clone());
    }
    let output = Arc::downgrade(&tab);
    let Ok(session) = Session::start(cwd, size, move |ev| {
        if let Some(tab) = output.upgrade() {
            tab.push(ev);
        }
    }) else {
        remove(&grant, &sid);
        return fail(500, "terminal_start_failed");
    };
    if !grant.valid() {
        remove(&grant, &sid);
        return fail(401, "pairing_revoked");
    }
    {
        let mut state = tab.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.ended.is_none() {
            state.session = Some(session);
        }
    }
    let id = sid.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = grant.revoked() => { remove(&grant, &id); break; }
                _ = tokio::time::sleep(WATCH) => {}
            }
            let Some(tab) = lookup(&grant, &id) else {
                break;
            };
            let expired = tab
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .ended
                .is_some_and(|when| when.elapsed() > Duration::from_secs(60));
            if expired {
                remove(&grant, &id);
                break;
            }
        }
    });
    json_reply(
        200,
        json!({"sessionId":sid,"capabilities":{
            "stream":{"preferred":"ws","transports":["ws","sse"]},
            "input":{"preferred":"ws","transports":["ws","http"]}
        }}),
    )
}

pub fn handle(method: &str, route: &str, body: &Value, grant: DeviceAccess) -> Reply {
    if !grant.valid() {
        return fail(401, "pairing_required");
    }
    let (route, query) = route.split_once('?').unwrap_or((route, ""));
    if method == "POST" && route == "/api/terminal/create" {
        return create(body, grant);
    }
    let (sid, action) = if method == "POST" && route == "/api/terminal/force-kill" {
        (body["sessionId"].as_str().unwrap_or_default(), "force-kill")
    } else {
        let tail = route.strip_prefix("/api/terminal/").unwrap_or_default();
        tail.split_once('/').unwrap_or((tail, ""))
    };
    let Some(tab) = lookup(&grant, sid) else {
        return fail(404, "SESSION_NOT_FOUND");
    };
    let result = match (method, action) {
        ("DELETE", "") | ("POST", "force-kill") => {
            remove(&grant, sid);
            Ok(())
        }
        ("GET", "stream") => {
            let mut cursors =
                url::form_urlencoded::parse(query.as_bytes()).filter(|(key, _)| key == "cursor");
            let cursor = match cursors.next() {
                None => 0,
                Some((_, raw)) => {
                    let Ok(cursor) = raw.parse::<u64>() else {
                        return fail(400, "invalid_cursor");
                    };
                    if cursors.next().is_some()
                        || cursor > tab.state.lock().unwrap_or_else(|e| e.into_inner()).cursor
                    {
                        return fail(400, "invalid_cursor");
                    }
                    cursor
                }
            };
            return stream_reply(tab, grant, cursor);
        }
        ("POST", "resize") => {
            let Some(size) = size(body) else {
                return fail(400, "invalid_size");
            };
            tab.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .session
                .as_ref()
                .ok_or("terminal_closed")
                .and_then(|session| session.resize(size))
        }
        ("POST", "input") => {
            let Some(text) = body.as_str().or_else(|| body["data"].as_str()) else {
                return fail(400, "invalid_input");
            };
            tab.input(text)
        }
        _ => return fail(404, "unknown_terminal_route"),
    };
    match result {
        Ok(()) => json_reply(200, json!({"success":true})),
        Err(code) => fail(409, code),
    }
}

fn stream_reply(tab: Arc<Tab>, grant: DeviceAccess, cursor: u64) -> Reply {
    let rx = tab.changed.subscribe();
    let stream = stream::unfold(
        (tab, rx, cursor, true, false, grant),
        |(tab, mut rx, mut cursor, first, mut done, grant)| async move {
            if done || !grant.valid() {
                return None;
            }
            let data = if first {
                json!({"type":"connected","cursor":cursor})
            } else {
                loop {
                    rx.borrow_and_update();
                    if !grant.valid() {
                        return None;
                    }
                    match tab.next(cursor) {
                        Some(Output::Data(id, data)) => {
                            cursor = id;
                            break json!({"type":"data","seq":id,"data":data.as_ref()});
                        }
                        Some(Output::Exit) => {
                            done = true;
                            break json!({"type":"exit"});
                        }
                        None => {
                            if !matches!(grant.while_paired(rx.changed()).await, Some(Ok(()))) {
                                return None;
                            }
                        }
                    }
                }
            };
            Some((
                Ok::<_, io::Error>(Frame::data(Bytes::from(format!("data: {data}\n\n")))),
                (tab, rx, cursor, false, done, grant),
            ))
        },
    );
    Response::builder()
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-cache")
        .body(StreamBody::new(stream).boxed_unsync())
        .unwrap()
}

fn preview_target(raw: &str) -> Option<url::Url> {
    if raw.len() > 8192 || raw.contains(['\\', '\r', '\n', '\t']) {
        return None;
    }
    let mut url = url::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
        || url.query_pairs().any(|(key, _)| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "token"
                    | "access_token"
                    | "authorization"
                    | "password"
                    | "secret"
                    | "gcode_client_token"
                    | "gcode_url_token"
            )
        })
    {
        return None;
    }
    match url.host_str()? {
        "localhost" | "0.0.0.0" => url.set_host(Some("127.0.0.1")).ok()?,
        "127.0.0.1" | "[::1]" => {}
        _ => return None,
    }
    url.set_fragment(None);
    Some(url)
}

pub async fn probe(body: &Value) -> Reply {
    let Some(url) = body["url"].as_str().and_then(preview_target) else {
        return fail(400, "invalid_preview_url");
    };
    let result = tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .into();
        agent.head(url.as_str()).call().is_ok()
    })
    .await;
    match result {
        Ok(ok) => json_reply(200, json!({"ok":ok})),
        Err(_) => fail(500, "preview_probe_failed"),
    }
}

pub fn upgrade(req: Request<Incoming>, grant: DeviceAccess) -> Reply {
    if !grant.valid() {
        return fail(401, "pairing_required");
    }
    if req
        .headers()
        .get("sec-websocket-key")
        .and_then(|k| STANDARD.decode(k.as_bytes()).ok())
        .is_none_or(|v| v.len() != 16)
    {
        return fail(400, "invalid_upgrade");
    }
    let Ok(reply) = create_response_with_body(&req, || {
        Empty::<Bytes>::new()
            .map_err(|never| match never {})
            .boxed_unsync()
    }) else {
        return fail(400, "invalid_upgrade");
    };
    let upgraded = hyper::upgrade::on(req);
    tokio::spawn(async move {
        let Ok(Ok(stream)) = timeout(DEADLINE, upgraded).await else {
            return;
        };
        let config = WebSocketConfig::default()
            .max_message_size(Some(INPUT_BYTES))
            .max_frame_size(Some(INPUT_BYTES));
        let mut socket =
            WebSocketStream::from_raw_socket(TokioIo::new(stream), Role::Server, Some(config))
                .await;
        serve(&mut socket, &grant).await;
    });
    reply
}

fn control(message: Message) -> Option<Value> {
    let Message::Binary(bytes) = message else {
        return None;
    };
    serde_json::from_slice(bytes.strip_prefix(&[1])?).ok()
}

fn frame(body: Value) -> Message {
    let mut bytes = vec![1];
    bytes.extend(body.to_string().as_bytes());
    Message::Binary(bytes.into())
}

async fn output(tab: &Tab, rx: &mut watch::Receiver<()>, cursor: u64) -> Output {
    loop {
        rx.borrow_and_update();
        if let Some(event) = tab.next(cursor) {
            return event;
        }
        if rx.changed().await.is_err() {
            return Output::Exit;
        }
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    grant: &DeviceAccess,
) {
    let _ = grant
        .while_paired(async {
            serve_bound(socket, grant).await;
            let _ = timeout(DEADLINE, socket.close(None)).await;
        })
        .await;
}

async fn serve_bound<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    grant: &DeviceAccess,
) {
    let Ok(Some(Ok(first))) = timeout(DEADLINE, socket.next()).await else {
        return;
    };
    let Some(bind) = control(first) else {
        return;
    };
    if bind["t"] != "b" || bind["v"] != 2 || !grant.valid() {
        return;
    }
    let (Some(id), Some(mut cursor)) = (bind["s"].as_str(), bind["r"].as_u64()) else {
        return;
    };
    let Some(tab) = lookup(grant, id) else {
        let _ = timeout(
            DEADLINE,
            socket.send(frame(json!({"t":"e","c":"SESSION_NOT_FOUND","f":true}))),
        )
        .await;
        return;
    };
    let mut rx = tab.changed.subscribe();
    let mut reply = json!({"t":"bok","s":id,"v":2});
    loop {
        if !grant.valid() {
            remove(grant, id);
            return;
        }
        let exit = reply["t"] == "x";
        if !matches!(
            timeout(DEADLINE, socket.send(frame(reply))).await,
            Ok(Ok(()))
        ) || exit
        {
            return;
        }
        reply = loop {
            let event = tokio::select! {
                msg=socket.next()=>msg,
                ev=output(&tab,&mut rx,cursor)=>break match ev{
                    Output::Data(seq,data)=>{cursor=seq;json!({"t":"d","s":id,"i":seq,"d":data.as_ref()})},
                    Output::Exit=>json!({"t":"x","s":id}),
                },
            };
            if !grant.valid() {
                remove(grant, id);
                return;
            }
            match event {
                Some(Ok(Message::Text(data))) => {
                    if tab.input(&data).is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(msg)) if control(msg.clone()).is_some_and(|m| m["t"] == "p") => {
                    break json!({"t":"po","v":2});
                }
                _ => return,
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preview_checks_only_the_desktop_loopback() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for url in [
            "http://example.com",
            "https://127.0.0.1:0",
            "http://a@localhost:8080",
            "http://localhost/?%74oken=x",
        ] {
            assert_eq!(probe(&json!({"url":url})).await.status(), 400);
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let service = tokio::spawn(async move {
            let (mut conn, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                assert!(headers.len() < 16384);
                headers.push(conn.read_u8().await.unwrap());
            }
            assert!(headers.starts_with(b"HEAD /app "));
            conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        });
        let reply = probe(&json!({"url":format!("http://localhost:{port}/app")})).await;
        let result: Value =
            serde_json::from_slice(&reply.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(result["ok"], true);
        service.await.unwrap();
    }

    #[tokio::test]
    async fn paired_terminal_replays_shell_output_and_closes_on_revocation() {
        let root = std::env::temp_dir().join(random_uuid());
        let pairing = crate::pairing::Pairing::open(&root).unwrap();
        let grant = pairing.pair_test_device(false);
        let other = pairing.pair_test_device(true);
        let device = grant.id().to_owned();
        let reply = handle(
            "POST",
            "/api/terminal/create",
            &json!({"cwd":std::env::temp_dir(),"cols":90,"rows":24}),
            grant.clone(),
        );
        assert_eq!(reply.status(), 200);
        let result: Value =
            serde_json::from_slice(&reply.into_body().collect().await.unwrap().to_bytes()).unwrap();
        let id = result["sessionId"].as_str().unwrap();
        let path = format!("/api/terminal/{id}/input");
        assert_eq!(
            handle("POST", &path, &json!("test"), other.clone()).status(),
            404
        );
        timeout(Duration::from_secs(20), async {
            let resize = handle(
                "POST",
                &format!("/api/terminal/{id}/resize"),
                &json!({"cols":85,"rows":26}),
                grant.clone(),
            );
            assert_eq!(resize.status(), 200);
            #[cfg(windows)]
            let command = "set /a 224400+330011\r";
            #[cfg(target_os = "macos")]
            let command = "echo $((224400+330011))\n";
            let input = handle("POST", &path, &json!(command), grant.clone());
            assert_eq!(input.status(), 200);
            let mut sse = handle(
                "GET",
                &format!("/api/terminal/{id}/stream"),
                &Value::Null,
                grant.clone(),
            )
            .into_body();
            let mut output = String::new();
            let mut cursor = 0;
            while !output.contains("554411") {
                let chunk = sse.frame().await.unwrap().unwrap().into_data().unwrap();
                let line = std::str::from_utf8(&chunk).unwrap();
                let value: Value =
                    serde_json::from_str(line.strip_prefix("data: ").unwrap()).unwrap();
                if value["type"] == "connected" {
                    assert_eq!(value["cursor"], 0);
                    continue;
                }
                assert_eq!(value["type"], "data");
                assert_eq!(value["seq"], cursor + 1);
                cursor += 1;
                output.push_str(value["data"].as_str().unwrap());
            }
            drop(sse);
            for bad in ["-1", "0&cursor=1", "18446744073709551615"] {
                assert_eq!(
                    handle(
                        "GET",
                        &format!("/api/terminal/{id}/stream?cursor={bad}"),
                        &Value::Null,
                        grant.clone()
                    )
                    .status(),
                    400
                );
            }
            #[cfg(windows)]
            let command = "set /a 200000+17531\r";
            #[cfg(target_os = "macos")]
            let command = "echo $((200000+17531))\n";
            assert_eq!(
                handle("POST", &path, &json!(command), grant.clone()).status(),
                200
            );
            let mut resumed = handle(
                "GET",
                &format!("/api/terminal/{id}/stream?cursor={cursor}"),
                &Value::Null,
                grant.clone(),
            )
            .into_body();
            output.clear();
            let mut connected = false;
            while !output.contains("217531") {
                let chunk = resumed.frame().await.unwrap().unwrap().into_data().unwrap();
                let value: Value =
                    serde_json::from_slice(chunk.strip_prefix(b"data: ").unwrap()).unwrap();
                if !connected {
                    assert_eq!(value, json!({"type":"connected","cursor":cursor}));
                    connected = true;
                    continue;
                }
                assert_eq!(value["seq"], cursor + 1);
                cursor += 1;
                output.push_str(value["data"].as_str().unwrap());
            }
            assert!(!output.contains("554411"));
            let mut replay = cursor;
            for pass in 0..2 {
                let (a, b) = tokio::io::duplex(65536);
                let check = grant.clone();
                let task = tokio::spawn(async move {
                    let mut server = WebSocketStream::from_raw_socket(a, Role::Server, None).await;
                    serve(&mut server, &check).await;
                });
                let mut client = WebSocketStream::from_raw_socket(b, Role::Client, None).await;
                client
                    .send(frame(json!({"t":"b","s":id,"r":replay,"v":2})))
                    .await
                    .unwrap();
                let bound = control(client.next().await.unwrap().unwrap()).unwrap();
                assert_eq!(bound["t"], "bok");
                if pass == 0 {
                    #[cfg(windows)]
                    let command = "set /a 112233+331122\r";
                    #[cfg(target_os = "macos")]
                    let command = "echo $((112233+331122))\n";
                    client.send(Message::Text(command.into())).await.unwrap();
                }
                let mut text = String::new();
                while !text.contains("443355") {
                    let event = control(client.next().await.unwrap().unwrap()).unwrap();
                    let seq = event["i"].as_u64().unwrap();
                    assert_eq!(seq, replay + 1);
                    text.push_str(event["d"].as_str().unwrap());
                    replay = seq;
                }
                assert!(!text.contains("217531"));
                if pass == 0 {
                    replay = cursor;
                    client.close(None).await.unwrap();
                } else {
                    use tokio::io::AsyncReadExt;
                    let (a, b) = tokio::io::duplex(8);
                    let check = pairing.watch_device(&device, false).unwrap();
                    let stalled = tokio::spawn(async move {
                        let mut server =
                            WebSocketStream::from_raw_socket(a, Role::Server, None).await;
                        serve(&mut server, &check).await;
                    });
                    let mut slow = WebSocketStream::from_raw_socket(b, Role::Client, None).await;
                    slow.send(frame(json!({"t":"b","s":id,"r":0,"v":2})))
                        .await
                        .unwrap();
                    assert_eq!(slow.get_mut().read_u8().await.unwrap(), 0x82);
                    pairing.revoke_test_device(&grant);
                    timeout(Duration::from_secs(1), stalled)
                        .await
                        .unwrap()
                        .unwrap();
                    assert!(other.valid());
                    assert_eq!(
                        handle("POST", &path, &json!("test"), grant.clone()).status(),
                        401
                    );
                }
                task.await.unwrap();
            }
            assert!(resumed.frame().await.is_none());
            while lookup(&grant, id).is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
