use crate::native_http::StreamAccess;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::VecDeque,
    future::{Future, poll_fn},
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    num::NonZeroU32,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
    sync::Semaphore,
    time::{Instant, Sleep, sleep, timeout},
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

const CHUNK: usize = 16 * 1024;
const WINDOW: usize = 128 * 1024;
const STREAMS: usize = 32;
const IDLE: Duration = Duration::from_secs(120);
static CHANNELS: Semaphore = Semaphore::const_new(8);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Control {
    Ping,
    Open {
        id: NonZeroU32,
        hostname: String,
        port: u16,
    },
    Credit {
        id: NonZeroU32,
        bytes: usize,
    },
    Fin {
        id: NonZeroU32,
    },
    Close {
        id: NonZeroU32,
    },
}

fn close(id: u32) -> Message {
    Message::Text(json!({"type":"close","id":id}).to_string().into())
}

fn targets(host: &str, port: u16, blocked: &[u16]) -> Option<Vec<SocketAddr>> {
    if port == 0 || blocked.is_empty() || blocked.contains(&port) {
        return None;
    }
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    match host {
        "127.0.0.1" => Some(vec![v4]),
        "::1" | "[::1]" => Some(vec![v6]),
        _ if host.eq_ignore_ascii_case("localhost") => Some(vec![v4, v6]),
        _ => None,
    }
}

enum State {
    Connecting(Pin<Box<dyn Future<Output = io::Result<TcpStream>> + Send>>),
    Connected(TcpStream),
}

struct Flow {
    id: u32,
    state: State,
    pending: VecDeque<u8>,
    credit: usize,
    fin_received: bool,
    write_closed: bool,
    read_closed: bool,
    read_first: bool,
    idle: Pin<Box<Sleep>>,
}

impl Flow {
    fn new(id: u32, addresses: Vec<SocketAddr>) -> Self {
        Self {
            id,
            state: State::Connecting(Box::pin(async move {
                TcpStream::connect(addresses.as_slice()).await
            })),
            pending: VecDeque::new(),
            credit: WINDOW,
            fin_received: false,
            write_closed: false,
            read_closed: false,
            read_first: false,
            idle: Box::pin(sleep(Duration::from_secs(12))),
        }
    }

    fn poll(&mut self, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<Message>> {
        if self.idle.as_mut().poll(cx).is_ready() || (self.read_closed && self.write_closed) {
            return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
        }
        let id = self.id;
        let socket = match &mut self.state {
            State::Connecting(connect) => {
                let socket = std::task::ready!(connect.as_mut().poll(cx))?;
                socket.set_nodelay(true)?;
                self.state = State::Connected(socket);
                return Poll::Ready(Ok(Message::Text(
                    json!({"type":"opened","id":id,"credit":WINDOW})
                        .to_string()
                        .into(),
                )));
            }
            State::Connected(s) => s,
        };
        for reading in [self.read_first, !self.read_first] {
            if reading {
                if self.read_closed || self.credit == 0 {
                    continue;
                }
                let mut data = ReadBuf::new(&mut buf[4..4 + CHUNK.min(self.credit)]);
                if let Poll::Ready(result) = Pin::new(&mut *socket).poll_read(cx, &mut data) {
                    result?;
                    let n = data.filled().len();
                    self.read_first = false;
                    if n == 0 {
                        self.read_closed = true;
                        return Poll::Ready(Ok(Message::Text(
                            json!({"type":"fin","id":id}).to_string().into(),
                        )));
                    }
                    self.credit -= n;
                    buf[..4].copy_from_slice(&id.to_be_bytes());
                    return Poll::Ready(Ok(Message::Binary(buf[..n + 4].to_vec().into())));
                }
            } else if !self.pending.is_empty() {
                if let Poll::Ready(result) =
                    Pin::new(&mut *socket).poll_write(cx, self.pending.as_slices().0)
                {
                    let n = result?;
                    if n == 0 {
                        return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
                    }
                    self.pending.drain(..n);
                    self.read_first = true;
                    return Poll::Ready(Ok(Message::Text(
                        json!({"type":"credit","id":id,"bytes":n})
                            .to_string()
                            .into(),
                    )));
                }
            } else if self.fin_received
                && !self.write_closed
                && let Poll::Ready(result) = Pin::new(&mut *socket).poll_shutdown(cx)
            {
                result?;
                self.write_closed = true;
                if self.read_closed {
                    return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
                }
            }
        }
        Poll::Pending
    }
}

#[derive(Default)]
struct Channel(VecDeque<Flow>);

impl Channel {
    fn receive(&mut self, message: Message, blocked: &[u16]) -> Result<Option<Message>, ()> {
        if message.len() > CHUNK + 4 {
            return Err(());
        }
        match message {
            Message::Text(raw) => match serde_json::from_str(&raw).map_err(|_| ())? {
                Control::Ping => return Ok(Some(Message::Text(r#"{"type":"pong"}"#.into()))),
                Control::Open { id, hostname, port } => {
                    let id = id.get();
                    if self.0.iter().any(|s| s.id == id) {
                        return Err(());
                    }
                    let Some(addresses) =
                        targets(&hostname, port, blocked).filter(|_| self.0.len() < STREAMS)
                    else {
                        return Ok(Some(close(id)));
                    };
                    self.0.push_back(Flow::new(id, addresses));
                }
                Control::Credit { id, bytes } => {
                    if let Some(flow) = self.0.iter_mut().find(|s| s.id == id.get()) {
                        if !matches!(flow.state, State::Connected(_))
                            || bytes == 0
                            || bytes > WINDOW - flow.credit
                        {
                            return Err(());
                        }
                        flow.credit += bytes;
                    }
                }
                Control::Fin { id } => {
                    if let Some(flow) = self.0.iter_mut().find(|s| s.id == id.get()) {
                        if flow.fin_received || !matches!(flow.state, State::Connected(_)) {
                            return Err(());
                        }
                        flow.fin_received = true;
                    }
                }
                Control::Close { id } => self.0.retain(|s| s.id != id.get()),
            },
            Message::Binary(bytes) if bytes.len() > 4 => {
                let id = u32::from_be_bytes(bytes[..4].try_into().map_err(|_| ())?);
                if id == 0 {
                    return Err(());
                }
                if let Some(flow) = self.0.iter_mut().find(|s| s.id == id) {
                    if !matches!(flow.state, State::Connected(_))
                        || flow.fin_received
                        || bytes.len() - 4 > WINDOW - flow.pending.len()
                    {
                        return Err(());
                    }
                    flow.pending.extend(&bytes[4..]);
                }
            }
            Message::Pong(_) => {}
            _ => return Err(()),
        }
        Ok(None)
    }

    fn poll(&mut self, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<Message> {
        // Rotate after each frame so a busy preview cannot starve another tab.
        for _ in 0..self.0.len() {
            let flow = self.0.front_mut().unwrap();
            match flow.poll(cx, buf) {
                Poll::Pending => self.0.rotate_left(1),
                Poll::Ready(Ok(frame)) => {
                    flow.idle.as_mut().reset(Instant::now() + IDLE);
                    self.0.rotate_left(1);
                    return Poll::Ready(frame);
                }
                Poll::Ready(Err(_)) => {
                    let id = flow.id;
                    self.0.pop_front();
                    return Poll::Ready(close(id));
                }
            }
        }
        Poll::Pending
    }
}

pub(crate) async fn serve<S>(
    mut socket: WebSocketStream<S>,
    blocked_ports: Vec<u16>,
    grant: StreamAccess,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Ok(_permit) = CHANNELS.try_acquire() else {
        return;
    };
    if !grant.valid() {
        return;
    }
    let work = async {
        let mut channel = Channel::default();
        let mut buffer = vec![0; CHUNK + 4];
        let ready = json!({
            "type":"ready", "version":1, "chunk":CHUNK, "window":WINDOW, "streams":STREAMS
        });
        let mut frame = Message::Text(ready.to_string().into());
        loop {
            let send = socket.send(frame);
            if !matches!(timeout(Duration::from_secs(15), send).await, Ok(Ok(()))) {
                return;
            }
            frame = loop {
                let packet = tokio::select! {
                    packet = socket.next() => packet,
                    output = poll_fn(|cx| channel.poll(cx, &mut buffer)) => break output,
                    _ = sleep(IDLE) => return,
                };
                match packet {
                    Some(Ok(Message::Ping(_) | Message::Close(_))) => {
                        let flushed = timeout(Duration::from_secs(5), socket.flush()).await;
                        if !matches!(flushed, Ok(Ok(())))
                            || matches!(packet, Some(Ok(Message::Close(_))))
                        {
                            return;
                        }
                    }
                    Some(Ok(packet)) => match channel.receive(packet, &blocked_ports) {
                        Ok(Some(response)) => break response,
                        Ok(None) => {}
                        Err(()) => return,
                    },
                    _ => return,
                }
            };
        }
    };
    tokio::select! {
        biased;
        _ = grant.revoked() => {}
        _ = work => {}
    }
    let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
        net::TcpListener,
    };
    use tokio_tungstenite::tungstenite::protocol::Role;

    type Browser = WebSocketStream<DuplexStream>;

    async fn send(ws: &mut Browser, value: Value) {
        ws.send(Message::Text(value.to_string().into()))
            .await
            .unwrap();
    }

    async fn frame(ws: &mut Browser) -> Message {
        timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    }

    async fn control(ws: &mut Browser) -> Value {
        serde_json::from_str(frame(ws).await.to_text().unwrap()).unwrap()
    }

    async fn channel(blocked: u16, grant: StreamAccess) -> Browser {
        let (client, server) = tokio::io::duplex(2 * WINDOW);
        let mut ws = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
        let server = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
        tokio::spawn(serve(server, vec![blocked], grant));
        assert_eq!(
            control(&mut ws).await,
            json!({"type":"ready","version":1,"chunk":16384,"window":131072,"streams":32})
        );
        ws
    }

    async fn open(ws: &mut Browser, listener: &TcpListener, id: u32) -> TcpStream {
        send(ws,json!({"type":"open","id":id,"hostname":"localhost","port":listener.local_addr().unwrap().port()})).await;
        assert_eq!(
            control(ws).await,
            json!({"type":"opened","id":id,"credit":WINDOW})
        );
        timeout(Duration::from_secs(3), listener.accept())
            .await
            .unwrap()
            .unwrap()
            .0
    }

    async fn read_data(ws: &mut Browser, id: u32, size: usize) -> Vec<u8> {
        let mut result = Vec::new();
        while result.len() < size {
            let Message::Binary(payload) = frame(ws).await else {
                panic!("expected binary frame")
            };
            assert_eq!(&payload[..4], &id.to_be_bytes());
            assert!((5..=CHUNK + 4).contains(&payload.len()));
            result.extend_from_slice(&payload[4..]);
        }
        assert_eq!(result.len(), size);
        result
    }

    #[tokio::test]
    async fn multiplexes_preview_data_with_independent_windows_and_half_closes() -> io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let mut ws = channel(1, StreamAccess::Owner).await;
        let mut slow = open(&mut ws, &listener, 1).await;
        let mut page = open(&mut ws, &listener, 0x1020304).await;
        let body = vec![42; WINDOW + 123];
        let transfer = tokio::spawn(async move {
            slow.write_all(&body).await?;
            slow.shutdown().await
        });
        assert_eq!(read_data(&mut ws, 1, WINDOW).await, vec![42; WINDOW]);
        send(&mut ws, json!({"type":"ping"})).await;
        assert_eq!(control(&mut ws).await, json!({"type":"pong"}));
        let request = b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let mut payload = vec![1, 2, 3, 4];
        payload.extend_from_slice(request);
        ws.send(Message::Binary(payload.into())).await.unwrap();
        send(&mut ws, json!({"type":"fin","id":0x1020304})).await;
        let mut received = Vec::new();
        timeout(Duration::from_secs(4), page.read_to_end(&mut received)).await??;
        assert_eq!(received, request);
        let mut credited = 0;
        while credited < request.len() {
            let credit = control(&mut ws).await;
            assert_eq!(credit["type"], "credit");
            assert_eq!(credit["id"], 0x1020304);
            credited += credit["bytes"].as_u64().unwrap() as usize;
        }
        assert_eq!(credited, request.len());
        let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
        page.write_all(reply).await?;
        page.shutdown().await?;
        assert_eq!(read_data(&mut ws, 0x1020304, reply.len()).await, reply);
        for kind in ["fin", "close"] {
            assert_eq!(control(&mut ws).await, json!({"type":kind,"id":0x1020304}));
        }
        send(&mut ws, json!({"type":"credit","id":1,"bytes":WINDOW})).await;
        assert_eq!(read_data(&mut ws, 1, 123).await, vec![42; 123]);
        transfer.await??;
        assert_eq!(control(&mut ws).await, json!({"type":"fin","id":1}));
        send(&mut ws, json!({"type":"fin","id":1})).await;
        assert_eq!(control(&mut ws).await, json!({"type":"close","id":1}));
        Ok(())
    }

    #[tokio::test]
    async fn denies_external_names_and_control_ports_and_reclaims_revoked_connections()
    -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::os::random_uuid());
        let store = crate::pairing::Pairing::open(&root)?;
        let control_port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = control_port.local_addr()?.port();
        for relay in [false, true] {
            let device = store.pair_test_device(relay);
            let mut ws = channel(port, StreamAccess::Device(device.clone())).await;
            for host in [
                "localhost",
                "127.0.0.1",
                "::1",
                "[::1]",
                "localhost.",
                "127.0.0.1.example.invalid",
                "example.invalid",
                "0.0.0.0",
                "::ffff:127.0.0.1",
            ] {
                send(
                    &mut ws,
                    json!({"type":"open","id":2,"hostname":host,"port":port}),
                )
                .await;
                assert_eq!(control(&mut ws).await, json!({"type":"close","id":2}));
            }
            assert!(
                timeout(Duration::from_millis(30), control_port.accept())
                    .await
                    .is_err()
            );
            for host in [
                "example.invalid",
                "192.0.2.1",
                "127.0.0.1@localhost",
                "localhost.",
                "0.0.0.0",
                "::ffff:127.0.0.1",
            ] {
                send(&mut ws,json!({"type":"open","id":2,"hostname":host,"port":listener.local_addr()?.port()})).await;
                assert_eq!(control(&mut ws).await, json!({"type":"close","id":2}));
            }
            let mut tcp = open(&mut ws, &listener, 2).await;
            store.revoke_test_device(&device);
            assert!(matches!(frame(&mut ws).await, Message::Close(_)));
            assert_eq!(
                timeout(Duration::from_secs(2), tcp.read(&mut [0])).await??,
                0
            );
        }
        std::fs::remove_dir_all(root)
    }

    #[tokio::test]
    async fn frees_closed_slots_and_rejects_credit_inflation() -> io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let mut ws = channel(1, StreamAccess::Owner).await;
        let mut peers = Vec::new();
        for id in 1..=STREAMS as u32 {
            peers.push(open(&mut ws, &listener, id).await);
        }
        send(&mut ws,json!({"type":"open","id":33,"hostname":"127.0.0.1","port":listener.local_addr()?.port()})).await;
        assert_eq!(control(&mut ws).await, json!({"type":"close","id":33}));
        send(&mut ws, json!({"type":"close","id":1})).await;
        assert_eq!(
            timeout(Duration::from_secs(2), peers[0].read(&mut [0])).await??,
            0
        );
        let mut replacement = open(&mut ws, &listener, 33).await;
        send(&mut ws, json!({"type":"credit","id":33,"bytes":1})).await;
        assert!(matches!(frame(&mut ws).await, Message::Close(_)));
        assert_eq!(
            timeout(Duration::from_secs(2), replacement.read(&mut [0])).await??,
            0
        );
        Ok(())
    }

    #[tokio::test]
    async fn malformed_frames_close_the_channel_and_release_upstream() -> io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        for malformed in [
            Message::Text(r#"{"type":"open","id":0,"port":80,"hostname":"localhost"}"#.into()),
            Message::Text(r#"{"type":"open","id":1,"port":80,"hostname":"localhost"}"#.into()),
            Message::Text(r#"{"type":"credit","id":1,"bytes":0}"#.into()),
            Message::Binary(vec![0, 0, 0, 1].into()),
            Message::Binary(vec![0; CHUNK + 5].into()),
        ] {
            let mut ws = channel(1, StreamAccess::Owner).await;
            let mut tcp = open(&mut ws, &listener, 1).await;
            ws.send(malformed).await.unwrap();
            assert!(matches!(frame(&mut ws).await, Message::Close(_)));
            assert_eq!(
                timeout(Duration::from_secs(2), tcp.read(&mut [0])).await??,
                0
            );
        }
        Ok(())
    }
}
