use crate::{
    browser_proxy::parse_loopback_target,
    native_http::{Reply, json_reply},
    pairing::DeviceAccess,
};
use futures_util::stream;
use http_body_util::{BodyExt, Limited, StreamBody};
use hyper::{
    Request, Response,
    body::{Bytes, Frame, Incoming},
};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, Read},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::Semaphore,
    time::{Instant, timeout, timeout_at},
};
use ureq::unversioned::{
    resolver::{ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};
use url::Url;

const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_TARGETS: usize = 256;
const MAX_PER_DEVICE: usize = 32;
const MAX_TTL: u64 = 300_000;

pub struct Previews {
    targets: Mutex<HashMap<String, Target>>,
    slots: Arc<Semaphore>,
}

impl Default for Previews {
    fn default() -> Self {
        Self {
            targets: Mutex::new(HashMap::new()),
            slots: Arc::new(Semaphore::new(32)),
        }
    }
}

#[derive(Clone)]
struct Target {
    origin: String,
    resolver: Loopback,
    device: DeviceAccess,
    relay: bool,
    token: String,
    expires: Instant,
}

#[derive(Clone, Debug)]
struct Loopback {
    port: u16,
    host: String,
}

impl Resolver for Loopback {
    fn resolve(
        &self,
        _: &ureq::http::Uri,
        _: &ureq::config::Config,
        _: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut addresses = self.empty();
        if self.host != "::1" {
            addresses.push(SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)));
        }
        if self.host != "127.0.0.1" {
            addresses.push(SocketAddr::from((Ipv6Addr::LOCALHOST, self.port)));
        }
        Ok(addresses)
    }
}

fn random_hex() -> Result<String, u16> {
    let mut bytes = [0; 16];
    SystemRandom::new().fill(&mut bytes).map_err(|_| 503u16)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn safe_query(url: &Url) -> bool {
    url.query_pairs().all(|(name, value)| {
        !matches!(
            name.to_ascii_lowercase().as_str(),
            "authorization"
                | "access_token"
                | "token"
                | "gcode_preview_token"
                | "gcode_client_token"
                | "gcode_url_token"
                | "oc_client_token"
        ) && !name.chars().chain(value.chars()).any(char::is_control)
    })
}

impl Previews {
    pub async fn handle(
        &self,
        req: Request<Incoming>,
        grant: DeviceAccess,
        relay: bool,
        control_port: u16,
    ) -> Reply {
        self.route(req, grant, relay, control_port)
            .await
            .unwrap_or_else(|status| json_reply(status, Value::Null))
    }

    async fn route(
        &self,
        req: Request<Incoming>,
        grant: DeviceAccess,
        relay: bool,
        control_port: u16,
    ) -> Result<Reply, u16> {
        if !grant.valid()
            || req
                .headers()
                .get("x-gcode-native-preview")
                .is_none_or(|v| v != "1")
        {
            return Err(403);
        }
        if req.uri().path() == "/api/preview/targets" {
            if req.method() != "POST" {
                return Err(405);
            }
            let body = timeout(
                Duration::from_secs(5),
                Limited::new(req.into_body(), 16384).collect(),
            )
            .await
            .map_err(|_| 408u16)?
            .map_err(|_| 413u16)?;
            let data = serde_json::from_slice(&body.to_bytes()).map_err(|_| 400u16)?;
            return self
                .create(data, grant, relay, control_port)
                .map(|data| json_reply(200, data));
        }
        if req.method() != "GET" {
            return Err(405);
        }
        let (id, path) = req
            .uri()
            .path()
            .strip_prefix("/api/preview/proxy/")
            .and_then(|s| s.split_once('/'))
            .ok_or(404u16)?;
        let token = req
            .headers()
            .get("x-gcode-preview-token")
            .and_then(|v| v.to_str().ok())
            .ok_or(403u16)?;
        let target = self
            .targets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .filter(|target| {
                target.device.id() == grant.id() && target.relay == relay && target.token == token
            })
            .cloned()
            .ok_or(403u16)?;
        if target.expires <= Instant::now() || !target.device.valid() {
            return Err(410);
        }
        if path.starts_with('/') || path.contains('\\') || path.len() > 8192 {
            return Err(400);
        }
        let mut url = Url::parse(&format!("{}/{path}", target.origin)).map_err(|_| 400u16)?;
        url.set_query(req.uri().query());
        if url.as_str().len() > 8192
            || !safe_query(&url)
            || url.origin().ascii_serialization() != target.origin
        {
            return Err(400);
        }
        self.fetch(target, url).await
    }

    fn create(
        &self,
        data: Value,
        device: DeviceAccess,
        relay: bool,
        control_port: u16,
    ) -> Result<Value, u16> {
        let raw = data["url"].as_str().ok_or(400u16)?;
        let ttl = data["ttlMs"]
            .as_u64()
            .filter(|v| (1..=MAX_TTL).contains(v))
            .ok_or(400u16)?;
        let parsed = parse_loopback_target(raw).map_err(|_| 400u16)?;
        if parsed.port == control_port
            || data["allowExternal"] != false
            || !safe_query(&Url::parse(raw).map_err(|_| 400u16)?)
        {
            return Err(403);
        }
        let id = random_hex()?;
        let token = random_hex()?;
        let mut targets = self.targets.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        targets.retain(|_, v| v.expires > now && v.device.valid());
        if !device.valid() {
            return Err(403);
        }
        if targets.len() >= MAX_TARGETS
            || targets
                .values()
                .filter(|v| v.device.id() == device.id())
                .count()
                >= MAX_PER_DEVICE
        {
            return Err(429);
        }
        let reply = json!({"id":id,"proxyBasePath":format!("/api/preview/proxy/{id}"),"previewToken":token,"expiresAt":chrono::Utc::now().timestamp_millis()+ttl as i64});
        targets.insert(
            id,
            Target {
                origin: parsed.target_origin,
                resolver: Loopback {
                    port: parsed.port,
                    host: parsed.dial_host,
                },
                device,
                relay,
                token,
                expires: now + Duration::from_millis(ttl),
            },
        );
        Ok(reply)
    }

    async fn fetch(&self, target: Target, url: Url) -> Result<Reply, u16> {
        let permit = self.slots.clone().try_acquire_owned().map_err(|_| 429u16)?;
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(30)))
            .max_response_header_size(65536)
            .build();
        let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), target.resolver);
        let stop = Shutdown(Some(agent.clone()));
        let deadline = target.expires.min(Instant::now() + Duration::from_secs(30));
        let device = target.device;
        let guard = device.clone();
        let task = tokio::task::spawn_blocking(move || {
            if !guard.valid() || Instant::now() >= deadline {
                return Err(403u16);
            }
            let response = agent
                .get(url.as_str())
                .header("accept-encoding", "identity")
                .call()
                .map_err(|_| 502u16)?;
            if !response.status().is_success() {
                return Err(if response.status().is_redirection() {
                    502
                } else {
                    response.status().as_u16()
                });
            }
            let mime = response
                .headers()
                .get("content-type")
                .cloned()
                .ok_or(502u16)?;
            if response
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                .is_some_and(|n| n > MAX_BODY as u64)
            {
                return Err(413);
            }
            Ok((
                response.status(),
                mime,
                response.into_body().into_reader(),
                permit,
            ))
        });
        let (status, mime, reader, permit) = device
            .while_paired(timeout_at(deadline, task))
            .await
            .ok_or(403u16)?
            .map_err(|_| 504u16)?
            .map_err(|_| 502u16)??;
        let body = stream::try_unfold(
            (reader, permit, stop, MAX_BODY),
            move |(mut reader, permit, stop, remaining)| {
                let device = device.clone();
                async move {
                    let read = tokio::task::spawn_blocking(move || {
                        let mut bytes = vec![0; (remaining + 1).min(32 * 1024)];
                        let n = reader.read(&mut bytes)?;
                        bytes.truncate(n);
                        Ok::<_, io::Error>((bytes, reader, permit))
                    });
                    let (bytes, reader, permit) = device
                        .while_paired(timeout_at(deadline, read))
                        .await
                        .ok_or(io::ErrorKind::PermissionDenied)?
                        .map_err(|_| io::ErrorKind::TimedOut)?
                        .map_err(io::Error::other)??;
                    if bytes.is_empty() {
                        return Ok::<_, io::Error>(None);
                    }
                    let left = remaining
                        .checked_sub(bytes.len())
                        .ok_or(io::ErrorKind::InvalidData)?;
                    Ok(Some((
                        Frame::data(Bytes::from(bytes)),
                        (reader, permit, stop, left),
                    )))
                }
            },
        );
        Response::builder()
            .status(status)
            .header("content-type", mime)
            .header("cache-control", "no-store")
            .header("x-content-type-options", "nosniff")
            .body(StreamBody::new(body).boxed_unsync())
            .map_err(|_| 502u16)
    }
}

struct Shutdown(Option<ureq::Agent>);
impl Drop for Shutdown {
    fn drop(&mut self) {
        if let Some(agent) = self.0.take() {
            agent.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing::Pairing;
    use hyper::{server::conn::http1, service::service_fn};
    use hyper_util::rt::TokioIo;
    use std::convert::Infallible;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Fixture {
        previews: Previews,
        root: std::path::PathBuf,
        pairing: Pairing,
        device: DeviceAccess,
    }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(random_hex().unwrap());
            let pairing = Pairing::open(&root).unwrap();
            let device = pairing.pair_test_device(true);
            Self {
                previews: Previews::default(),
                root,
                pairing,
                device,
            }
        }
        async fn call(
            &self,
            device: &DeviceAccess,
            relay: bool,
            path: &str,
            token: &str,
            body: &str,
        ) -> Vec<u8> {
            let (mut client, server) = tokio::io::duplex(65536);
            let service = service_fn(|req| async {
                Ok::<_, Infallible>(self.previews.handle(req, device.clone(), relay, 8080).await)
            });
            let session = http1::Builder::new().serve_connection(TokioIo::new(server), service);
            let request = async {
                let method = if body.is_empty() { "GET" } else { "POST" };
                client.write_all(format!("{method} {path} HTTP/1.1\r\nHost: fixture\r\nConnection: close\r\nAuthorization: Bearer removed\r\nCookie: removed\r\nX-GCode-Native-Preview: 1\r\nX-GCode-Preview-Token: {token}\r\nContent-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
                let mut data = Vec::new();
                client.read_to_end(&mut data).await.unwrap();
                data
            };
            let (result, data) = tokio::join!(session, request);
            result.unwrap();
            data
        }
        async fn open(&self, port: u16) -> Value {
            let data = json!({"url":format!("http://localhost:{port}/index.html"),"ttlMs":300000,"allowExternal":false});
            let response = self
                .call(
                    &self.device,
                    false,
                    "/api/preview/targets",
                    "",
                    &data.to_string(),
                )
                .await;
            assert!(response.starts_with(b"HTTP/1.1 200"));
            let bytes = response.split(|b| *b == b'\n').next_back().unwrap();
            let value: Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(value["previewToken"].as_str().unwrap().len(), 32);
            assert_eq!(
                value["proxyBasePath"],
                format!("/api/preview/proxy/{}", value["id"].as_str().unwrap())
            );
            value
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
    #[tokio::test]
    async fn preview_http_is_scoped_and_strips_both_header_sets() {
        let f = Fixture::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let value = f.open(listener.local_addr().unwrap().port()).await;
        let token = value["previewToken"].as_str().unwrap();
        let path = format!(
            "{}/index.html?q=a%2Bb",
            value["proxyBasePath"].as_str().unwrap()
        );
        let other = f.pairing.pair_test_device(false);
        for (device, relay, key) in [
            (&other, false, token),
            (&f.device, true, token),
            (&f.device, false, "wrong"),
        ] {
            assert!(
                f.call(device, relay, &path, key, "")
                    .await
                    .starts_with(b"HTTP/1.1 403")
            );
        }
        assert!(
            f.call(&f.device, false, &format!("{path}&%74oken=x"), token, "")
                .await
                .starts_with(b"HTTP/1.1 400")
        );
        let server = tokio::spawn(async move {
            for redirect in [false, true] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                let head = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(head.starts_with("get /index.html?q=a%2bb http/1.1"));
                for field in ["authorization:", "cookie:", "x-gcode-"] {
                    assert!(!head.contains(field));
                }
                if redirect {
                    socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://example.invalid/\r\nContent-Length: 0\r\n\r\n").await.unwrap();
                } else {
                    socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nSet-Cookie: hidden\r\nContent-Length: 131072\r\n\r\n").await.unwrap();
                    socket.write_all(&vec![b'X'; 131072]).await.unwrap();
                }
            }
        });
        let response = f.call(&f.device, false, &path, token, "").await;
        let text = String::from_utf8(response).unwrap();
        assert!(text.starts_with("HTTP/1.1 200"));
        assert!(text.contains("text/html; charset=utf-8"));
        assert!(!text.contains("hidden"));
        assert_eq!(text.matches('X').count(), 131072);
        assert!(
            f.call(&f.device, false, &path, token, "")
                .await
                .starts_with(b"HTTP/1.1 502")
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn preview_rejects_external_credentials_control_ports_and_expired_or_revoked_devices() {
        let f = Fixture::new();
        for url in [
            "https://example.invalid",
            "http://localhost:8080/",
            "http://[::1]:8080/",
            "http://user@localhost/",
            "http://localhost/?authorization=x",
        ] {
            let body = json!({"url":url,"ttlMs":300000,"allowExternal":false});
            assert!(
                f.call(
                    &f.device,
                    false,
                    "/api/preview/targets",
                    "",
                    &body.to_string()
                )
                .await
                .starts_with(b"HTTP/1.1 4")
            );
        }
        let target = f.open(9000).await;
        let path = format!("{}/", target["proxyBasePath"].as_str().unwrap());
        f.previews
            .targets
            .lock()
            .unwrap()
            .get_mut(target["id"].as_str().unwrap())
            .unwrap()
            .expires = Instant::now();
        assert!(
            f.call(
                &f.device,
                false,
                &path,
                target["previewToken"].as_str().unwrap(),
                ""
            )
            .await
            .starts_with(b"HTTP/1.1 410")
        );
        for _ in 0..MAX_PER_DEVICE {
            f.open(9000).await;
        }
        let data = json!({"url":"http://localhost:9000/","ttlMs":300000,"allowExternal":false});
        assert_eq!(
            f.previews.create(data, f.device.clone(), false, 8080),
            Err(429)
        );
        f.pairing.revoke_test_device(&f.device);
        assert!(
            f.call(&f.device, false, &path, "", "")
                .await
                .starts_with(b"HTTP/1.1 403")
        );
    }
}
