use crate::{
    Result, bad,
    tunnel_codec::{
        MAX_TUNNEL_PAYLOAD_BYTES as CHUNK, TunnelFrameType as Kind, encode_tunnel_frame,
    },
};
use futures_util::{SinkExt, StreamExt, stream};
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    Method, Request,
    body::{Bytes, Frame},
    client::conn::http1,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{io, net::Ipv4Addr, sync::Arc, time::Duration};
use tokio::{net::TcpStream, sync::mpsc, time::timeout};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig},
};

pub struct Local {
    pub port: u16,
    pub marker: String,
}
pub type Input = (Kind, Vec<u8>);
pub struct Stream {
    pub local: Arc<Local>,
    pub id: u32,
    pub input: mpsc::Receiver<Input>,
    pub output: mpsc::Sender<Vec<u8>>,
}

impl Stream {
    pub async fn start(mut self, kind: Kind, head: Vec<u8>) {
        if self.serve(kind, head).await.is_err() {
            let _ = self
                .send(Kind::StreamAbort, br#"{"reason":"stream failed"}"#)
                .await;
        }
    }
    async fn serve(&mut self, kind: Kind, head: Vec<u8>) -> Result<()> {
        let req: Value = serde_json::from_slice(&head)?;
        let path = req["path"].as_str().ok_or_else(bad)?;
        let query = req["query"].as_str().ok_or_else(bad)?;
        if path.contains(['?', '#', '\\', '\r', '\n', '\t'])
            || query.contains(['#', '\r', '\n', '\t'])
            || path.split('/').any(|part| {
                matches!(
                    part.to_ascii_lowercase().replace("%2e", ".").as_str(),
                    "." | ".."
                )
            })
        {
            return Err(bad());
        }
        let target = if query.is_empty() {
            path.into()
        } else {
            format!("{path}?{query}")
        };
        if kind == Kind::WsOpen {
            if !matches!(
                path,
                "/api/remote-desktop/ws"
                    | "/api/gui-network/ws"
                    | "/api/terminal/ws"
                    | "/api/dictation/ws"
                    | "/api/global/event/ws"
            ) {
                return Err(bad());
            }
            self.websocket(&target).await
        } else {
            if !(path.starts_with("/api/") || matches!(path, "/auth/url-token" | "/health")) {
                return Err(bad());
            }
            self.http(&req, &target).await
        }
    }
    async fn send(&self, kind: Kind, bytes: &[u8]) -> Result<()> {
        let mut chunks = bytes.chunks(CHUNK);
        loop {
            let payload = chunks.next().unwrap_or_default();
            let more = chunks.len() > 0;
            let fragment = more && matches!(kind, Kind::WsText | Kind::WsBinary);
            self.output
                .send(encode_tunnel_frame(kind, self.id, payload, fragment)?)
                .await
                .map_err(|_| bad())?;
            if !more {
                return Ok(());
            }
        }
    }
    async fn http(&mut self, req: &Value, target: &str) -> Result<()> {
        let method = Method::from_bytes(req["method"].as_str().ok_or_else(bad)?.as_bytes())?;
        if !matches!(
            method,
            Method::GET
                | Method::HEAD
                | Method::POST
                | Method::PUT
                | Method::DELETE
                | Method::PATCH
        ) {
            return Err(bad());
        }
        let mut builder = Request::builder()
            .method(method.clone())
            .uri(target)
            .header("host", format!("127.0.0.1:{}", self.local.port))
            .header("x-gcode-relay-marker", &self.local.marker);
        for (k, v) in req["headers"].as_object().ok_or_else(bad)? {
            let key = k.to_ascii_lowercase();
            if matches!(
                key.as_str(),
                "authorization"
                    | "content-type"
                    | "accept"
                    | "range"
                    | "if-range"
                    | "if-none-match"
                    | "last-event-id"
                    | "x-gcode-directory"
                    | "x-gcode-native-preview"
                    | "x-gcode-preview-token"
                    | "x-gcode-project"
                    | "x-gcode-filename"
                    | "x-gcode-content-length"
                    | "x-gcode-sha256"
                    | "x-gcode-mime"
                    | "x-content-size"
                    | "x-content-sha256"
                    | "x-attachment-filename"
                    | "x-contact-generation"
            ) {
                builder = builder.header(&key, v.as_str().ok_or_else(bad)?);
            } else if key == "content-length"
                && !matches!(method, Method::GET | Method::HEAD)
                && !req["headers"].as_object().is_some_and(|h| {
                    h.keys()
                        .any(|k| k.eq_ignore_ascii_case("x-gcode-content-length"))
                })
            {
                builder = builder.header(
                    "x-gcode-content-length",
                    v.as_str().ok_or_else(bad)?.parse::<u64>()?,
                );
            }
        }
        let (_, empty) = mpsc::channel(1);
        let rx = std::mem::replace(&mut self.input, empty);
        let stream = stream::unfold(
            (rx, matches!(method, Method::GET | Method::HEAD)),
            |(mut rx, done)| async move {
                if done {
                    return None;
                }
                match timeout(Duration::from_secs(60), rx.recv()).await {
                    Ok(Some((Kind::HttpBody, data))) => {
                        Some((Ok(Frame::data(Bytes::from(data))), (rx, false)))
                    }
                    Ok(Some((Kind::StreamEnd, _))) => None,
                    _ => Some((
                        Err(io::Error::other("relay request interrupted")),
                        (rx, true),
                    )),
                }
            },
        );
        let body = StreamBody::new(stream).boxed_unsync();
        let request = builder.body(body)?;
        let local = TcpStream::connect((Ipv4Addr::LOCALHOST, self.local.port)).await?;
        local.set_nodelay(true)?;
        let (mut sender, conn) = http1::handshake(TokioIo::new(local)).await?;
        let transfer = async {
            let response = sender.send_request(request).await?;
            let mut headers = serde_json::Map::new();
            for (k, v) in response.headers() {
                if k == "content-length" && method != Method::HEAD {
                    continue;
                }
                if !matches!(
                    k.as_str(),
                    "connection"
                        | "keep-alive"
                        | "transfer-encoding"
                        | "set-cookie"
                        | "x-gcode-relay-marker"
                ) && let Ok(value) = v.to_str()
                {
                    headers.insert(k.to_string(), json!(value));
                }
            }
            self.send(
                Kind::HttpResponse,
                &serde_json::to_vec(
                    &json!({"status":response.status().as_u16(),"headers":headers}),
                )?,
            )
            .await?;
            let mut body = response.into_body();
            while let Some(frame) = body.frame().await {
                if let Ok(bytes) = frame?.into_data()
                    && !bytes.is_empty()
                {
                    self.send(Kind::HttpBody, &bytes).await?;
                }
            }
            self.send(Kind::StreamEnd, &[]).await
        };
        tokio::pin!(transfer);
        tokio::select! {result=&mut transfer=>result,result=conn=>{result?;transfer.await}}
    }
    async fn websocket(&mut self, target: &str) -> Result<()> {
        let mut request =
            format!("ws://127.0.0.1:{}{target}", self.local.port).into_client_request()?;
        request
            .headers_mut()
            .insert("x-gcode-relay-marker", self.local.marker.parse()?);
        let config = WebSocketConfig::default()
            .max_message_size(Some(16 << 20))
            .max_frame_size(Some(16 << 20));
        let (mut socket, _) = timeout(
            Duration::from_secs(10),
            connect_async_with_config(request, Some(config), true),
        )
        .await??;
        self.send(Kind::WsOpened, b"{}").await?;
        loop {
            tokio::select! {
                next=self.input.recv()=>match next{
                    Some((Kind::WsText,v))=>socket.send(Message::text(String::from_utf8(v)?)).await?,
                    Some((Kind::WsBinary,v))=>socket.send(Message::binary(v)).await?,
                    Some((Kind::WsClose,_))|None=>{socket.close(None).await?;return Ok(());}
                    _=>return Err(bad())
                },
                msg=socket.next()=>match msg.transpose()?{
                    Some(Message::Text(t))=>self.send(Kind::WsText,t.as_bytes()).await?,
                    Some(Message::Binary(v))=>self.send(Kind::WsBinary,&v).await?,
                    Some(Message::Close(close))=>{
                        let code=close.map(|c|u16::from(c.code)).unwrap_or(1000);
                        return self.send(Kind::WsClose,&serde_json::to_vec(&json!({"code":code}))?).await;
                    }
                    Some(_)=>{}
                    None=>return self.send(Kind::WsClose,br#"{"code":1006}"#).await
                }
            }
        }
    }
}
