mod identity;
mod proxy;
pub mod relay_crypto;
pub mod tunnel_codec;
use futures_util::{SinkExt, StreamExt};
use identity::Identity;
use proxy::{Input, Local, Stream};
use serde_json::{Value, json};
use std::{collections::HashMap, io, path::Path, sync::Arc, time::Duration};
use tokio::{
    net::TcpStream,
    sync::mpsc,
    task::{AbortHandle, JoinHandle, JoinSet},
    time::{Instant, sleep, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};
use tunnel_codec::{
    TunnelFrameType as Kind, decode_batch, decode_tunnel_frame, encode_batch, encode_tunnel_frame,
};
use url::Url;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
fn bad() -> Box<dyn std::error::Error + Send + Sync> {
    io::Error::other("invalid relay stream").into()
}

pub struct Host {
    candidate: Value,
    worker: JoinHandle<()>,
}
impl Host {
    pub fn start(data: &Path, port: u16, marker: String) -> io::Result<Option<Self>> {
        let Ok(raw) = std::env::var("GCODE_RELAY_URL") else {
            return Ok(None);
        };
        if raw.trim().is_empty() {
            return Ok(None);
        }
        Self::start_at(data, port, marker, raw.trim()).map(Some)
    }
    pub fn start_at(data: &Path, port: u16, marker: String, endpoint: &str) -> io::Result<Self> {
        let url = Url::parse(endpoint).map_err(io::Error::other)?;
        if !matches!(url.scheme(), "ws" | "wss")
            || url.host_str().is_none()
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || port == 0
            || marker.is_empty()
        {
            return Err(io::Error::other("invalid relay configuration"));
        }
        let identity = Identity::open(data)?;
        let candidate = identity.candidate(&url);
        let relay = Arc::new(Relay {
            identity,
            url,
            local: Arc::new(Local { port, marker }),
        });
        Ok(Self {
            candidate,
            worker: tokio::spawn(relay.run()),
        })
    }
    pub fn candidate(&self) -> &Value {
        &self.candidate
    }
    pub fn stop(&self) {
        self.worker.abort();
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Relay {
    identity: Identity,
    url: Url,
    local: Arc<Local>,
}
const DIAL: Duration = Duration::from_secs(10);
async fn send(socket: &mut Socket, msg: Message) -> Result<()> {
    timeout(DIAL, socket.send(msg)).await??;
    Ok(())
}
impl Relay {
    async fn connect(&self, id: Option<&str>) -> Result<Socket> {
        let url = self.identity.signed(&self.url, id)?;
        let config = WebSocketConfig::default()
            .max_frame_size(Some(128 * 1024))
            .max_message_size(Some(128 * 1024));
        Ok(
            timeout(DIAL, connect_async_with_config(url, Some(config), true))
                .await??
                .0,
        )
    }
    async fn run(self: Arc<Self>) {
        let mut delay = 1;
        let mut workers = JoinSet::new();
        let mut active = HashMap::new();
        loop {
            let start = Instant::now();
            let _ = self.control(&mut workers, &mut active).await;
            if start.elapsed() > Duration::from_secs(20) {
                delay = 1;
            }
            sleep(Duration::from_secs(delay)).await;
            delay = (delay * 2).min(30);
        }
    }
    async fn control(
        self: &Arc<Self>,
        workers: &mut JoinSet<String>,
        active: &mut HashMap<String, AbortHandle>,
    ) -> Result<()> {
        let mut socket = self.connect(None).await?;
        let mut beat = tokio::time::interval(Duration::from_secs(12));
        let mut last = Instant::now();
        loop {
            let msg = tokio::select! {
                done=workers.join_next(),if !workers.is_empty()=>{
                    if let Some(Ok(id))=done{active.remove(&id);}
                    continue;
                }
                _=beat.tick()=>{
                    if last.elapsed()>Duration::from_secs(48){return Err(bad());}
                    send(&mut socket,Message::Ping(Bytes::new())).await?;
                    continue;
                }
                next=socket.next()=>next.ok_or_else(bad)??
            };
            last = Instant::now();
            match msg {
                Message::Text(raw) => {
                    let value: Value = serde_json::from_str(&raw)?;
                    let ids = match value["type"].as_str() {
                        Some("sync") => {
                            let wanted = value["connectionIds"].as_array().ok_or_else(bad)?;
                            active.retain(|key, task| {
                                let keep = wanted.iter().any(|v| v == key);
                                if !keep {
                                    task.abort();
                                }
                                keep
                            });
                            wanted.iter().filter_map(Value::as_str).collect::<Vec<_>>()
                        }
                        Some("connected") => vec![value["connectionId"].as_str().ok_or_else(bad)?],
                        Some("disconnected") => {
                            if let Some(task) =
                                active.remove(value["connectionId"].as_str().ok_or_else(bad)?)
                            {
                                task.abort();
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    for id in ids {
                        if active.contains_key(id)
                            || active.len() >= 32
                            || id.is_empty()
                            || id.len() > 256
                        {
                            continue;
                        }
                        let relay = self.clone();
                        let key = id.to_owned();
                        let worker = workers.spawn(async move {
                            let _ = relay.data(&key).await;
                            key
                        });
                        active.insert(id.to_owned(), worker);
                    }
                }
                Message::Close(_) => return Ok(()),
                Message::Ping(_) => socket.flush().await?,
                _ => {}
            }
        }
    }
    async fn data(&self, id: &str) -> Result<()> {
        let mut socket = self.connect(Some(id)).await?;
        let hello: Value = timeout(DIAL, async {
            loop {
                match socket.next().await.ok_or_else(bad)?? {
                    Message::Text(v) => {
                        return Ok::<Value, Box<dyn std::error::Error + Send + Sync>>(
                            serde_json::from_str(&v)?,
                        );
                    }
                    Message::Ping(_) => socket.flush().await?,
                    Message::Pong(_) => continue,
                    _ => return Err(bad()),
                }
            }
        })
        .await??;
        let (mut encrypt, mut decrypt) = self.identity.handshake(&hello)?;
        let batch = hello["batch"] == true;
        let ready = Message::text(json!({"t":"ready","v":1,"batch":batch}).to_string());
        send(&mut socket, ready.clone()).await?;
        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(32);
        let mut mux = Mux {
            local: self.local.clone(),
            tx,
            workers: JoinSet::new(),
            streams: HashMap::new(),
        };
        let mut last = Instant::now();
        loop {
            tokio::select! {
                _=tokio::time::sleep_until(last+Duration::from_secs(300))=>return Ok(()),
                done=mux.workers.join_next_with_id(),if !mux.workers.is_empty()=>{
                    if let Some(Ok((task,id)))=done && mux.streams.get(&id).is_some_and(|s|s.task.id()==task){mux.streams.remove(&id);}
                }
                Some(frame)=rx.recv()=>{
                    let clear=if batch{encode_batch(&[frame])?}else{frame};
                    send(&mut socket,Message::binary(encrypt.encrypt(&clear)?)).await?;
                    last=Instant::now();
                }
                next=socket.next()=>{
                    match next.ok_or_else(bad)??{
                        Message::Ping(_)=>socket.flush().await?,
                        Message::Pong(_)=>{},
                        Message::Text(raw) if serde_json::from_str::<Value>(&raw)?==hello=>send(&mut socket,ready.clone()).await?,
                        Message::Binary(bytes)=>{
                            let clear=decrypt.decrypt(&bytes)?;
                            let frames=if batch{decode_batch(&clear)?}else{vec![clear.as_slice()]};
                            for frame in frames{mux.handle(frame).await?;}
                            last=Instant::now();
                        }
                        _=>return Ok(())
                    }
                }
            }
        }
    }
}
use hyper::body::Bytes;
struct Entry {
    websocket: bool,
    task: AbortHandle,
    input: mpsc::Sender<Input>,
    partial: Option<Input>,
}
struct Mux {
    local: Arc<Local>,
    tx: mpsc::Sender<Vec<u8>>,
    workers: JoinSet<u32>,
    streams: HashMap<u32, Entry>,
}
impl Mux {
    async fn handle(&mut self, frame: &[u8]) -> Result<()> {
        let frame = decode_tunnel_frame(frame)?;
        let id = frame.stream_id;
        let kind = frame.frame_type;
        match kind {
            Kind::HttpRequest | Kind::WsOpen => {
                if self.streams.len() >= 32 || self.streams.contains_key(&id) {
                    return Err(bad());
                }
                let (input, rx) = mpsc::channel(8);
                let stream = Stream {
                    local: self.local.clone(),
                    id,
                    input: rx,
                    output: self.tx.clone(),
                };
                let head = frame.payload.to_vec();
                let task = self.workers.spawn(async move {
                    stream.start(kind, head).await;
                    id
                });
                self.streams.insert(
                    id,
                    Entry {
                        websocket: kind == Kind::WsOpen,
                        task,
                        input,
                        partial: None,
                    },
                );
            }
            Kind::StreamAbort => {
                if let Some(stream) = self.streams.remove(&id) {
                    stream.task.abort();
                }
            }
            Kind::Ping => self
                .tx
                .try_send(encode_tunnel_frame(Kind::Pong, id, &[], false)?)
                .map_err(|_| bad())?,
            Kind::Pong => {}
            Kind::WsBinary | Kind::WsText | Kind::HttpBody | Kind::StreamEnd | Kind::WsClose => {
                let Some(stream) = self.streams.get_mut(&id) else {
                    return Ok(());
                };
                if stream.websocket != matches!(kind, Kind::WsText | Kind::WsBinary | Kind::WsClose)
                {
                    return Err(bad());
                }
                let mut data = stream.partial.take().unwrap_or((kind, Vec::new()));
                if data.0 != kind || data.1.len() + frame.payload.len() > 1024 * 1024 {
                    return Err(bad());
                }
                data.1.extend_from_slice(frame.payload);
                if frame.has_more_fragments {
                    if !matches!(kind, Kind::WsBinary | Kind::WsText) {
                        return Err(bad());
                    }
                    stream.partial = Some(data);
                } else {
                    let _ = timeout(DIAL, stream.input.send(data)).await?;
                }
            }
            _ => return Err(bad()),
        }
        Ok(())
    }
}
