mod socks;

use super::{DIAL, Socket};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    io::{self, Error, ErrorKind},
    sync::OnceLock,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    task::spawn_blocking,
    time::timeout,
};
use tokio_tungstenite::{
    client_async_tls_with_config,
    tungstenite::{client::IntoClientRequest, protocol::WebSocketConfig},
};
use url::Url;

type Resolver = fn(&Url) -> Option<String>;
static RESOLVER: OnceLock<Resolver> = OnceLock::new();

pub fn set_proxy_resolver(resolver: Resolver) {
    let _ = RESOLVER.set(resolver);
}

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "invalid WebSocket or proxy endpoint")
}

fn decode(value: &str) -> io::Result<String> {
    let mut bytes = value.bytes();
    let mut out = Vec::with_capacity(value.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut digit = || {
                bytes
                    .next()
                    .and_then(|v| char::from(v).to_digit(16))
                    .ok_or_else(invalid)
            };
            out.push((digit()? * 16 + digit()?) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).map_err(|_| invalid())
}

fn credentials(proxy: &Url) -> io::Result<Option<(String, String)>> {
    if proxy.username().is_empty() && proxy.password().is_none() {
        return Ok(None);
    }
    Ok(Some((
        decode(proxy.username())?,
        decode(proxy.password().unwrap_or_default())?,
    )))
}

async fn connect_http(stream: &mut TcpStream, proxy: &Url, target: &Url) -> io::Result<()> {
    let host = target.host_str().ok_or_else(invalid)?;
    let port = target.port_or_known_default().ok_or_else(invalid)?;
    let mut request = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if let Some((user, password)) = credentials(proxy)? {
        if user.contains(':') {
            return Err(invalid());
        }
        let auth = STANDARD.encode(format!("{user}:{password}"));
        request.push_str(&format!("Proxy-Authorization: Basic {auth}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut response = [0; 16 * 1024];
    let mut len = 0;
    loop {
        let n = stream.read(&mut response[len..]).await?;
        if n == 0 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "invalid CONNECT response",
            ));
        }
        let start = len.saturating_sub(3);
        len += n;
        if response[start..len]
            .windows(4)
            .any(|part| part == b"\r\n\r\n")
        {
            break;
        }
    }
    let line = response[..len]
        .split(|b| *b == b'\r')
        .next()
        .unwrap_or_default();
    let mut fields = line.split(|b| *b == b' ');
    if !matches!(fields.next(), Some(b"HTTP/1.0" | b"HTTP/1.1"))
        || !matches!(fields.next(), Some([b'2', b'0'..=b'9', b'0'..=b'9']))
    {
        return Err(Error::new(
            ErrorKind::ConnectionRefused,
            "WebSocket CONNECT rejected",
        ));
    }
    Ok(())
}

async fn proxy_for(target: &Url) -> io::Result<Option<Url>> {
    let Some(&resolve) = RESOLVER.get() else {
        return Ok(None);
    };
    let mut origin = target.clone();
    origin.set_query(None);
    origin.set_path("/");
    origin
        .set_scheme(if target.scheme() == "wss" {
            "https"
        } else {
            "http"
        })
        .map_err(|_| invalid())?;
    let raw = spawn_blocking(move || resolve(&origin))
        .await
        .map_err(|_| Error::other("WebSocket proxy resolution failed"))?;
    raw.map(|value| Url::parse(&value).map_err(|_| invalid()))
        .transpose()
}

async fn tcp(endpoint: &Url, port: u16) -> io::Result<TcpStream> {
    let host = endpoint
        .host_str()
        .ok_or_else(invalid)?
        .trim_matches(['[', ']']);
    if port == 0 {
        return Err(invalid());
    }
    let stream = TcpStream::connect((host, port)).await?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

pub async fn connect_websocket(
    request: impl IntoClientRequest,
    config: Option<WebSocketConfig>,
) -> io::Result<Socket> {
    let request = request.into_client_request().map_err(|_| invalid())?;
    let target = Url::parse(&request.uri().to_string()).map_err(|_| invalid())?;
    if !matches!(target.scheme(), "ws" | "wss")
        || !target.username().is_empty()
        || target.password().is_some()
        || target.fragment().is_some()
        || target.port() == Some(0)
    {
        return Err(invalid());
    }
    let stream = if let Some(proxy) = proxy_for(&target).await? {
        if !matches!(proxy.path(), "" | "/")
            || proxy.query().is_some()
            || proxy.fragment().is_some()
        {
            return Err(invalid());
        }
        let port = match proxy.scheme() {
            "http" => proxy.port().unwrap_or(80),
            "socks5" | "socks5h" => proxy.port().unwrap_or(1080),
            _ => return Err(invalid()),
        };
        let mut stream = tcp(&proxy, port).await?;
        if proxy.scheme() == "http" {
            connect_http(&mut stream, &proxy, &target).await?;
        } else {
            socks::connect(&mut stream, &proxy, &target).await?;
        }
        stream
    } else {
        tcp(&target, target.port_or_known_default().ok_or_else(invalid)?).await?
    };
    client_async_tls_with_config(request, stream, config, None)
        .await
        .map(|(socket, _)| socket)
        .map_err(|_| Error::other("WebSocket handshake failed"))
}

pub async fn connect_relay(url: &str, config: Option<WebSocketConfig>) -> io::Result<Socket> {
    let endpoint = Url::parse(url).map_err(|_| invalid())?;
    if endpoint.fragment().is_some() {
        return Err(invalid());
    }
    timeout(DIAL, connect_websocket(endpoint.as_str(), config)).await?
}
