use crate::{core_host::CoreHost, pairing::Pairing};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::stream;
use http_body_util::{BodyExt, Full, Limited, StreamBody, combinators::UnsyncBoxBody};
use hyper::{
    Request, Response,
    body::{Bytes, Frame, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};
use std::{convert::Infallible, io, path::Path, sync::Arc, time::Duration};
use tokio::{net::TcpListener, task::JoinHandle};

mod listener;

pub type Reply = Response<UnsyncBoxBody<Bytes, io::Error>>;
pub fn json_reply(status: u16, data: Value) -> Reply {
    let body = Full::new(Bytes::from(data.to_string()))
        .map_err(|never| match never {})
        .boxed_unsync();
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(body)
        .unwrap()
}
struct Access {
    previews: crate::native_preview::Previews,
    relay: Option<crate::native_relay::Host>,
    pairing: Pairing,
    tickets: std::sync::Mutex<std::collections::HashMap<String, Ticket>>,
    marker: String,
    secret: String,
    port: u16,
}
struct Ticket {
    device: String,
    relay: bool,
    expires: std::time::Instant,
}
fn nonce() -> io::Result<String> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("secure randomness unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
impl Access {
    fn mint(&self, device: String, relay: bool) -> Reply {
        let Ok(token) = nonce() else {
            return json_reply(503, Value::Null);
        };
        let mut tickets = self.tickets.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        tickets.retain(|_, v| v.expires > now);
        if tickets.len() >= 1024 {
            return json_reply(429, Value::Null);
        }
        tickets.insert(
            token.clone(),
            Ticket {
                device,
                relay,
                expires: now + Duration::from_secs(30),
            },
        );
        json_reply(
            200,
            json!({"token":token,"expiresAt":chrono::Utc::now().timestamp_millis()+30000}),
        )
    }
    fn consume(&self, key: &str, relay: bool) -> Option<String> {
        let ticket = self.tickets.lock().ok()?.remove(key)?;
        (ticket.relay == relay && ticket.expires > std::time::Instant::now())
            .then_some(ticket.device)
    }
}
pub struct Network {
    access: Arc<Access>,
    worker: JoinHandle<()>,
}
impl Network {
    pub fn local(&self) -> (String, u16, String) {
        (
            format!("http://127.0.0.1:{}", self.access.port),
            self.access.port,
            self.access.secret.clone(),
        )
    }
    pub fn pair(&self, method: &str, path: &str, body: &Value) -> Option<(u16, Value)> {
        let route = path.split('?').next()?;
        let origins = match (method, route) {
            (
                "GET",
                "/api/client-auth/pairing/transports" | "/api/client-auth/connection/candidates",
            )
            | ("POST", "/api/client-auth/pairing/sessions") => {
                crate::lan::origins(self.access.port)
            }
            _ => Vec::new(),
        };
        self.access.pairing.route_with_relay(
            method,
            path,
            body,
            &origins,
            self.access.relay.as_ref().map(|r| r.candidate()),
        )
    }
    pub fn stop(&self) {
        self.access.pairing.stop();
        crate::native_terminal::close_revoked();
        if let Some(relay) = &self.access.relay {
            relay.stop()
        }
        self.worker.abort()
    }
    pub async fn start(host: Arc<CoreHost>, data: &Path) -> io::Result<Self> {
        let marker = nonce()?;
        let secret = nonce()?;
        let (listener, mut pairing) = listener::open(data).await?;
        pairing.attach_drafts(host.device_drafts.clone())?;
        let port = listener.local_addr()?.port();
        let relay =
            crate::native_relay::Host::start(data, port, marker.clone()).unwrap_or_else(|error| {
                log::warn!("Relay unavailable: {:?}", error.kind());
                None
            });
        let access = Arc::new(Access {
            previews: Default::default(),
            port,
            secret,
            relay,
            marker,
            pairing,
            tickets: Default::default(),
        });
        let worker = tokio::spawn(serve(listener, host, access.clone()));
        Ok(Self { access, worker })
    }
}
async fn serve(listener: TcpListener, host: Arc<CoreHost>, access: Arc<Access>) {
    let mut clients = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            Some(_)=clients.join_next(), if !clients.is_empty()=>{},
            result=listener.accept()=>{
                let Ok((socket,peer))=result else {tokio::time::sleep(Duration::from_millis(100)).await;continue};
                let std::net::IpAddr::V4(ip)=peer.ip() else {continue};
                if !(ip.is_private()||ip.is_loopback())||clients.len()>=128 {continue}
                let host=host.clone();
                let access=access.clone();
                clients.spawn(async move{
                    let svc=service_fn(move |req|{
                        let host=host.clone();
                        let access=access.clone();
                        async move{Ok::<_,Infallible>(handle(host,access,ip.is_loopback(),req).await)}
                    });
                    let _=http1::Builder::new().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10))
                        .serve_connection(TokioIo::new(socket),svc).with_upgrades().await;
                });
            }
        }
    }
}
async fn handle(
    host: Arc<CoreHost>,
    access: Arc<Access>,
    local: bool,
    req: Request<Incoming>,
) -> Reply {
    let method = req.method().to_string();
    let path = req
        .uri()
        .path_and_query()
        .map_or("/", |v| v.as_str())
        .to_owned();
    let route = req.uri().path();
    if method == "GET" && route == "/health" {
        let server_id = access
            .pairing
            .server_id(access.relay.as_ref().map(|r| r.candidate()));
        return json_reply(
            200,
            json!({"status":"ok","serverId":server_id,"hostId":access.pairing.host_id()}),
        );
    }
    let relay = if let Some(marker) = req.headers().get("x-gcode-relay-marker") {
        if !local || marker.as_bytes() != access.marker.as_bytes() {
            return json_reply(403, Value::Null);
        }
        true
    } else {
        false
    };
    let token = req
        .headers()
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or_default();
    let ticket = if let Some((_, key)) =
        url::form_urlencoded::parse(req.uri().query().unwrap_or_default().as_bytes())
            .find(|(key, _)| key == "gcode_url_token")
    {
        if method != "GET"
            || !matches!(
                route,
                "/api/remote-desktop/ws"
                    | "/api/gui-network/ws"
                    | "/api/terminal/ws"
                    | "/api/dictation/ws"
                    | "/api/event"
                    | "/api/global/event"
                    | "/api/gcode/events"
            )
        {
            return json_reply(403, Value::Null);
        }
        let Some(device) = access.consume(&key, relay) else {
            return json_reply(401, Value::Null);
        };
        Some(device)
    } else {
        None
    };
    let owner = ticket.is_none() && local && !relay && token == access.secret;
    let redeem = method == "POST" && route == "/api/client-auth/pairing/redeem";
    let device = match ticket {
        Some(device) if access.pairing.is_paired(&device, relay) => device,
        Some(_) => return json_reply(401, Value::Null),
        None if owner || redeem => String::new(),
        None => match access.pairing.client_id(token, relay) {
            Some(device) => device,
            None => return json_reply(401, json!({"code":"unauthorized"})),
        },
    };
    if route == "/api/notifications/native-stream" {
        if method != "GET" {
            return json_reply(405, Value::Null);
        }
        let Some(grant) = access.pairing.watch_device(&device, relay) else {
            return json_reply(403, Value::Null);
        };
        let cursor = req.headers().get("last-event-id").map(|v| v.to_str().unwrap_or(""));
        return host.notifications.subscribe(grant, cursor);
    }
    if method == "POST" && route == "/auth/url-token" {
        if owner {
            return json_reply(403, Value::Null);
        }
        return access.mint(device, relay);
    }
    if !owner && method == "GET" && route == "/api/client-auth/connection/candidates" {
        let (status, body) = access.pairing.device_candidates(
            &device,
            relay,
            &crate::lan::origins(access.port),
            access.relay.as_ref().map(|r| r.candidate()),
        );
        return json_reply(status, body);
    }
    if !owner
        && !redeem
        && (route.starts_with("/api/client-auth/")
            || route == "/api/config/storage"
            || route.starts_with("/api/config/mcp")
            || route.starts_with("/api/config/providers") && method != "GET")
    {
        return json_reply(403, json!({"code":"desktop_only"}));
    }
    if route == "/api/preview/targets" || route.starts_with("/api/preview/proxy/") {
        let Some(grant) = access.pairing.watch_device(&device, relay) else {
            return json_reply(401, Value::Null);
        };
        return access.previews.handle(req, grant, relay, access.port).await;
    }
    if method == "GET" && route == "/api/gui-network/ws" {
        let Some(grant) = access.pairing.watch_device(&device, relay) else {
            return json_reply(401, Value::Null);
        };
        return preview_upgrade(req, access.port, StreamAccess::Device(grant));
    }
    if method == "GET" && route == "/api/dictation/ws" {
        return crate::native_dictation::upgrade(host.clone(), req, move || {
            owner || access.pairing.is_paired(&device, relay)
        });
    }
    if method == "GET" && route == "/api/remote-desktop/ws" {
        if owner {
            return json_reply(403, Value::Null);
        }
        let Some(grant) = access.pairing.watch_device(&device, relay) else {
            return json_reply(401, Value::Null);
        };
        return crate::native_remote::upgrade(req, grant);
    }
    let terminal = route == "/api/terminal" || route.starts_with("/api/terminal/");
    if terminal && owner {
        return json_reply(403, Value::Null);
    }
    if method == "GET" && route == "/api/terminal/ws" {
        let Some(grant) = access.pairing.watch_device(&device, relay) else {
            return json_reply(401, Value::Null);
        };
        return crate::native_terminal::upgrade(req, grant);
    }
    let plain = terminal
        && route.ends_with("/input")
        && req
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|s| s.starts_with("text/plain"));
    if method == "GET"
        && matches!(
            route,
            "/api/event" | "/api/global/event" | "/api/gcode/events"
        )
    {
        let Some(grant) = StreamAccess::watch(&access, owner, &device, relay) else {
            return json_reply(401, Value::Null);
        };
        return events(&host, grant, path);
    }
    if method == "GET" && crate::project_icons::matches(route) {
        let reply = crate::project_icons::request(&host, &method, &path, &Value::Null).await;
        if !owner && !access.pairing.is_paired(&device, relay) {
            return json_reply(401, Value::Null);
        }
        return reply.http();
    }
    if (route.starts_with("/api/gcode/assistants/") && route.contains("/contact/attachments/"))
        || route.starts_with("/api/fs/serve/")
        || route == "/api/fs/raw"
        || route == "/api/fs/upload"
        || route.starts_with("/api/fs/prompt-attachments/")
    {
        let Some(grant) = StreamAccess::watch(&access, owner, &device, relay) else {
            return json_reply(401, Value::Null);
        };
        return match crate::native_transfer::handle(&host, req, grant).await {
            Ok(reply) => reply,
            Err(err) => json_reply(
                match err.kind() {
                    io::ErrorKind::NotFound => 404,
                    io::ErrorKind::AlreadyExists => 409,
                    io::ErrorKind::PermissionDenied => 403,
                    io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => 400,
                    _ => 500,
                },
                json!({"code":"transfer_failed"}),
            ),
        };
    }
    if method == "POST" && route == "/api/stt/transcribe" {
        return crate::native_dictation::transcribe(&host, req).await;
    }
    let local_provider_edit = owner && method == "PUT" && route == "/api/config/providers/custom";
    let limit = if redeem { 16384 } else { 16 * 1024 * 1024 };
    let bytes = match tokio::time::timeout(
        Duration::from_secs(30),
        Limited::new(req.into_body(), limit).collect(),
    )
    .await
    {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(_)) => return json_reply(413, Value::Null),
        Err(_) => return json_reply(408, Value::Null),
    };
    if !owner && !redeem && !access.pairing.is_paired(&device, relay) {
        return json_reply(401, json!({"code":"unauthorized"}));
    }
    let data = if plain {
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return json_reply(400, Value::Null);
        };
        Value::String(text.to_owned())
    } else if bytes.is_empty() {
        Value::Null
    } else if let Ok(body) = serde_json::from_slice(&bytes) {
        body
    } else {
        return json_reply(400, Value::Null);
    };
    if path.split('?').next() == Some("/api/session/retention/drafts") {
        if owner {
            return json_reply(403, json!({"code":"paired_device_only"}));
        }
        if path.contains('?') {
            return json_reply(400, json!({"code":"invalid_drafts"}));
        }
        return match tokio::task::spawn_blocking(move || {
            access.pairing.device_drafts(&device, relay, &method, data)
        })
        .await
        {
            Ok((status, body)) => json_reply(status, body),
            Err(_) => json_reply(500, json!({"code":"drafts_unavailable"})),
        };
    }
    if !owner && method == "POST" && path.split('?').next() == Some("/api/system/probe-url") {
        return crate::native_terminal::probe(&data).await;
    }
    if terminal {
        let Some(grant) = access.pairing.watch_device(&device, relay) else {
            return json_reply(401, Value::Null);
        };
        return crate::native_terminal::handle(&method, &path, &data, grant);
    }
    if redeem && relay {
        let (status, body) = access.pairing.redeem_relay(&data);
        return json_reply(status, body);
    }
    let response = if local_provider_edit {
        host.local_request(&method, &path, &data).await
    } else {
        host.request(&method, &path, &data).await
    };
    let Some(mut response) = response else {
        return json_reply(404, json!({"code":"route_unavailable"}));
    };
    if !owner
        && method == "PUT"
        && path.split('?').next() == Some("/api/voice/settings")
        && response["status"] == 200
    {
        host.voice_settings_changed();
    }
    json_reply(
        response["status"].as_u64().unwrap_or(500) as u16,
        response["body"].take(),
    )
}
#[derive(Clone)]
pub(crate) enum StreamAccess {
    Owner,
    Device(crate::pairing::DeviceAccess),
}

impl StreamAccess {
    fn watch(access: &Access, owner: bool, device: &str, relay: bool) -> Option<Self> {
        if owner {
            return Some(Self::Owner);
        }
        access.pairing.watch_device(device, relay).map(Self::Device)
    }

    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Owner => true,
            Self::Device(device) => device.valid(),
        }
    }

    pub(crate) async fn revoked(&self) {
        match self {
            Self::Owner => std::future::pending().await,
            Self::Device(device) => device.revoked().await,
        }
    }
}

fn preview_upgrade(req: Request<Incoming>, port: u16, grant: StreamAccess) -> Reply {
    use base64::engine::general_purpose::STANDARD;
    use tokio_tungstenite::{
        WebSocketStream,
        tungstenite::{
            handshake::server::create_response_with_body,
            protocol::{Role, WebSocketConfig},
        },
    };
    if req
        .headers()
        .get("sec-websocket-key")
        .and_then(|key| STANDARD.decode(key.as_bytes()).ok())
        .is_none_or(|key| key.len() != 16)
    {
        return json_reply(400, json!({"code":"invalid_upgrade"}));
    }
    let Ok(response) = create_response_with_body(&req, || {
        http_body_util::Empty::<Bytes>::new()
            .map_err(|never| match never {})
            .boxed_unsync()
    }) else {
        return json_reply(400, json!({"code":"invalid_upgrade"}));
    };
    let upgraded = hyper::upgrade::on(req);
    tokio::spawn(async move {
        let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(5), upgraded).await else {
            return;
        };
        if !grant.valid() {
            return;
        }
        let limit = 16 * 1024 + 4;
        let config = WebSocketConfig::default()
            .max_message_size(Some(limit))
            .max_frame_size(Some(limit));
        let socket =
            WebSocketStream::from_raw_socket(TokioIo::new(stream), Role::Server, Some(config))
                .await;
        crate::gui_network::serve(socket, vec![port], grant).await;
    });
    response
}

fn events(host: &CoreHost, grant: StreamAccess, path: String) -> Reply {
    let receiver = host.subscribe_events();
    let (route, query) = path.split_once('?').unwrap_or((&path, ""));
    let global = route == "/api/global/event";
    let catalog = route == "/api/gcode/events";
    let params = url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect::<std::collections::HashMap<_, _>>();
    let stream = stream::unfold(
        (receiver, grant, params, true),
        move |(mut rx, grant, params, first)| async move {
            let message = loop {
                if !grant.valid() {
                    return None;
                }
                if first {
                    if catalog {
                        break "data: {\"type\":\"gcode:event-stream-ready\",\"properties\":{\"sessionWork\":true}}\n\n".to_owned();
                    }
                    break ": connected\n\n".to_owned();
                }
                let next = tokio::select! {
                    biased;
                    _ = grant.revoked() => return None,
                    value = tokio::time::timeout(Duration::from_secs(12), rx.recv()) => value,
                };
                match next {
                    Err(_) => break ": ping\n\n".to_owned(),
                    Ok(Err(_)) => return None,
                    Ok(Ok((directory, event))) => {
                        let kind = event["type"].as_str().unwrap_or_default();
                        if catalog {
                            if kind.starts_with("gcode:")
                                || matches!(
                                    kind,
                                    "form.created" | "form.replied" | "form.cancelled"
                                )
                            {
                                break format!("data: {event}\n\n");
                            }
                            if !kind.starts_with("session.execution.") {
                                continue;
                            }
                            let work = json!({"type":"gcode:session-work","properties":{"type":kind,"directory":directory,
                                "properties":event["properties"],"created":event["created"]}});
                            let mut frames = format!("data: {work}\n\n");
                            if kind != "session.execution.started" {
                                frames.push_str("data: {\"type\":\"gcode:session-unread-changed\",\"properties\":{}}\n\n");
                            }
                            break frames;
                        }
                        if kind.starts_with("gcode:") {
                            continue;
                        }
                        if !global && params.get("directory").is_some_and(|d| !crate::core_host::same_event_directory(d, &directory)) {
                            continue;
                        }
                        if params.get("includeReasoning").is_some_and(|v| v == "false")
                            && event["type"]
                                .as_str()
                                .is_some_and(|v| v.starts_with("session.reasoning."))
                        {
                            continue;
                        }
                        let value = if global {
                            json!({"directory":directory,"payload":event.as_ref()}).to_string()
                        } else {
                            event.to_string()
                        };
                        break format!("data: {value}\n\n");
                    }
                }
            };
            grant.valid().then_some((
                Ok::<_, io::Error>(Frame::data(Bytes::from(message))),
                (rx, grant, params, false),
            ))
        },
    );
    Response::builder()
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-cache")
        .body(StreamBody::new(stream).boxed_unsync())
        .unwrap()
}
