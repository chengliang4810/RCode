use crate::{
    local_server::LocalServerManager,
    native_http::{Reply, json_reply},
    pairing::DeviceAccess,
    remote_desktop::FRAME_DEADLINE,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Empty};
use hyper::{
    Request,
    body::{Bytes, Incoming},
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{io, net::Ipv4Addr, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::Semaphore,
    time::{Instant, timeout},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::server::create_response_with_body,
        protocol::{CloseFrame, Role, WebSocketConfig},
    },
};

static SESSION: Semaphore = Semaphore::const_new(1);
const SIGNAL: usize = 96 * 1024;
const JPEG: usize = 512 * 1024;
const DEADLINE: Duration = Duration::from_secs(3);
const LOST: &str = "connection_failed";
const INVALID: &str = "invalid_message";
const REVOKED: &str = "authentication_required";
type Outcome<T> = Result<T, &'static str>;

pub fn upgrade(req: Request<Incoming>, grant: DeviceAccess) -> Reply {
    if !grant.valid() {
        return json_reply(401, json!({"code":REVOKED}));
    }
    if req
        .headers()
        .get("sec-websocket-key")
        .and_then(|k| STANDARD.decode(k.as_bytes()).ok())
        .is_none_or(|v| v.len() != 16)
    {
        return json_reply(400, json!({"code":INVALID}));
    }
    let Ok(response) = create_response_with_body(&req, || {
        Empty::<Bytes>::new()
            .map_err(|never| match never {})
            .boxed_unsync()
    }) else {
        return json_reply(400, json!({"code":INVALID}));
    };
    let upgrade = hyper::upgrade::on(req);
    tokio::spawn(async move {
        let Ok(Ok(stream)) = timeout(DEADLINE, upgrade).await else {
            return;
        };
        let limits = WebSocketConfig::default()
            .max_message_size(Some(SIGNAL))
            .max_frame_size(Some(SIGNAL));
        let mut socket =
            WebSocketStream::from_raw_socket(TokioIo::new(stream), Role::Server, Some(limits))
                .await;
        let Some(outcome) = grant
            .while_paired(async {
                if !grant.valid() {
                    return Err(REVOKED.to_owned());
                }
                let _session = SESSION.try_acquire().map_err(|_| "occupied".to_owned())?;
                let manager = LocalServerManager::current().ok_or("desktop_failed")?;
                let ticket = manager.open_remote_desktop().map_err(|(code, _)| code)?;
                let mut desktop = timeout(DEADLINE, connect(ticket.port, &ticket.ticket))
                    .await
                    .map_err(|_| LOST)?
                    .map_err(|_| LOST)?;
                bridge(&mut socket, &mut desktop, &grant, FRAME_DEADLINE)
                    .await
                    .map_err(String::from)
            })
            .await
        else {
            return;
        };
        if let Err(code) = outcome {
            let status = match code.as_str() {
                REVOKED => 4001,
                LOST => 1001,
                "desktop_failed" | "desktop_ended" => 1011,
                _ => 1008,
            };
            let _ = timeout(Duration::from_secs(1), async {
                let _ = socket
                    .send(Message::text(
                        json!({"type":"error","code":code}).to_string(),
                    ))
                    .await;
                socket
                    .close(Some(CloseFrame {
                        code: status.into(),
                        reason: code.into(),
                    }))
                    .await
            })
            .await;
        }
    });
    response
}

async fn connect(port: u16, hex: &str) -> io::Result<TcpStream> {
    if hex.len() != 64 || !hex.is_ascii() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut ticket = [0u8; 32];
    for (i, byte) in ticket.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| io::ErrorKind::InvalidData)?;
    }
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    stream.set_nodelay(true)?;
    stream.write_all(&ticket).await?;
    Ok(stream)
}

struct Limits {
    window: Instant,
    inputs: u32,
    ice: u32,
    pointer_down: bool,
}
impl Limits {
    fn signal(&mut self, raw: &str) -> Outcome<Option<Value>> {
        if raw.len() > SIGNAL {
            return Err(INVALID);
        }
        let v: Value = serde_json::from_str(raw).map_err(|_| INVALID)?;
        let kind = v["type"].as_str().ok_or(INVALID)?;
        let number = |k: &str| v[k].as_f64().filter(|v| v.is_finite()).ok_or(INVALID);
        let msg = match kind {
            "ping" | "ack" | "release" | "fallback" => json!({"type":kind}),
            "view" if v["zoomed"].is_boolean() => json!({"type":kind,"zoomed":v["zoomed"]}),
            "answer"
                if v["sdp"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.len() <= 65536) =>
            {
                json!({"type":kind,"sdp":v["sdp"]})
            }
            "ice" if v["candidate"].is_object() && self.ice < 128 => {
                self.ice += 1;
                json!({"type":kind,"candidate":v["candidate"]})
            }
            "pointer"
                if matches!(
                    v["action"].as_str(),
                    Some("move" | "down" | "up" | "click" | "right")
                ) =>
            {
                let (x, y) = (number("x")?, number("y")?);
                if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
                    return Err(INVALID);
                }
                json!({"type":kind,"action":v["action"],"x":x,"y":y})
            }
            "scroll" => {
                json!({"type":kind,"dx":number("dx")?.clamp(-1000.,1000.),"dy":number("dy")?.clamp(-1000.,1000.)})
            }
            "text"
                if v["text"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.encode_utf16().count() <= 1024) =>
            {
                json!({"type":kind,"text":v["text"]})
            }
            "key"
                if matches!(
                    v["key"].as_str(),
                    Some(
                        "Enter"
                            | "Backspace"
                            | "Tab"
                            | "Escape"
                            | "ArrowUp"
                            | "ArrowDown"
                            | "ArrowLeft"
                            | "ArrowRight"
                            | "Delete"
                            | "Home"
                            | "End"
                            | "PageUp"
                            | "PageDown"
                    )
                ) =>
            {
                json!({"type":kind,"key":v["key"]})
            }
            _ => return Err(INVALID),
        };
        let action = if kind == "pointer" {
            msg["action"].as_str()
        } else {
            None
        };
        if kind == "release" || action == Some("up") {
            return Ok(std::mem::take(&mut self.pointer_down).then_some(msg));
        }
        if self.pointer_down && matches!(action, Some("down" | "click" | "right")) {
            return Ok(None);
        }
        if matches!(kind, "pointer" | "scroll" | "text" | "key") {
            if self.window.elapsed() >= Duration::from_secs(1) {
                self.window = Instant::now();
                self.inputs = 0;
            }
            if self.inputs >= 256 {
                return Ok(None);
            }
            self.inputs += 1;
            if action == Some("down") {
                self.pointer_down = true;
            }
        }
        Ok(Some(msg))
    }
}

async fn frame(reader: &mut (impl AsyncRead + Unpin)) -> Outcome<Message> {
    let kind = reader.read_u8().await.map_err(|_| "desktop_ended")?;
    let len = reader.read_u32().await.map_err(|_| LOST)? as usize;
    if len == 0 || !matches!(kind, 1 | 2) || len > if kind == 1 { SIGNAL } else { JPEG } {
        return Err(INVALID);
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).await.map_err(|_| LOST)?;
    if kind == 2 {
        return Ok(Message::Binary(bytes.into()));
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    if !v.is_object() {
        return Err(INVALID);
    }
    Ok(Message::text(
        String::from_utf8(bytes).map_err(|_| INVALID)?,
    ))
}
async fn send<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    message: Message,
) -> Outcome<()> {
    timeout(DEADLINE, socket.send(message))
        .await
        .map_err(|_| LOST)?
        .map_err(|_| LOST)
}

async fn bridge<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    desktop: &mut TcpStream,
    grant: &DeviceAccess,
    frame_deadline: Duration,
) -> Outcome<()> {
    let (mut reader, mut writer) = desktop.split();
    let mut limits = Limits {
        window: Instant::now(),
        inputs: 0,
        ice: 0,
        pointer_down: false,
    };
    let mut idle = Instant::now() + frame_deadline;
    let mut fallback = false;
    let mut awaiting_ack = false;
    loop {
        // Preserve partial length headers across incoming control messages.
        let read = frame(&mut reader);
        tokio::pin!(read);
        loop {
            tokio::select! {
                _=tokio::time::sleep_until(idle)=>return Err(LOST),
                result=&mut read=>{
                    let msg=result?;
                    if !grant.valid(){return Err(REVOKED);}
                    if msg.is_binary() {
                        if awaiting_ack {return Err(INVALID);}
                        awaiting_ack=true;
                        idle=Instant::now()+frame_deadline;
                    }
                    send(socket,msg).await?;
                    break;
                }
                msg=socket.next()=>{
                    if !grant.valid(){return Err(REVOKED);}
                    let text=match msg{
                        Some(Ok(Message::Text(s)))=>s,
                        Some(Ok(Message::Close(_)))|None=>{let _=timeout(DEADLINE,socket.flush()).await;return Ok(());}
                        Some(Ok(Message::Ping(_)))=>{timeout(DEADLINE,socket.flush()).await.map_err(|_|LOST)?.map_err(|_|LOST)?;continue;}
                        Some(Ok(Message::Pong(_)))=>continue,
                        _=>return Err(INVALID)
                    };
                    let Some(signal)=limits.signal(&text)? else{continue;};
                    if signal["type"]=="fallback" && std::mem::replace(&mut fallback,true) {continue;}
                    if signal["type"]=="ack" {
                        if !std::mem::take(&mut awaiting_ack){continue;}
                        idle=Instant::now()+frame_deadline;
                    }
                    if signal["type"]=="ping"{
                        send(socket,Message::text(r#"{"type":"pong"}"#)).await?;
                        continue;
                    }
                    let bytes=serde_json::to_vec(&signal).map_err(|_|INVALID)?;
                    if bytes.len()>SIGNAL{return Err(INVALID);}
                    let mut buf=Vec::with_capacity(bytes.len()+5);
                    buf.push(1);
                    buf.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                    buf.extend_from_slice(&bytes);
                    timeout(DEADLINE,writer.write_all(&buf)).await.map_err(|_|LOST)?.map_err(|_|LOST)?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{os::random_uuid, pairing::Pairing};
    use ring::rand::{SecureRandom, SystemRandom};
    use tokio::net::TcpListener;

    #[test]
    fn a_throttled_drag_releases_only_the_button_accepted_on_this_connection() {
        let down = r#"{"type":"pointer","action":"down","x":0.1,"y":0.2}"#;
        let up = r#"{"type":"pointer","action":"up","x":0.5,"y":0.8}"#;
        let release = r#"{"type":"release"}"#;
        for end in [up, release] {
            let mut limits = Limits {
                window: Instant::now(),
                inputs: 0,
                ice: 0,
                pointer_down: false,
            };
            assert!(limits.signal(end).unwrap().is_none());
            assert!(limits.signal(down).unwrap().is_some());
            assert!(limits.signal(down).unwrap().is_none());
            for _ in 0..255 {
                assert!(
                    limits
                        .signal(r#"{"type":"scroll","dx":0,"dy":1}"#)
                        .unwrap()
                        .is_some()
                );
            }
            assert!(
                limits
                    .signal(r#"{"type":"key","key":"Enter"}"#)
                    .unwrap()
                    .is_none()
            );
            assert!(limits.signal(end).unwrap().is_some());
            assert!(limits.signal(down).unwrap().is_none());
            assert!(limits.signal(up).unwrap().is_none());
            assert!(limits.signal(release).unwrap().is_none());
        }
    }

    #[tokio::test]
    async fn desktop_ticket_split_frame_controls_and_revocation() {
        timeout(Duration::from_secs(6), async {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let mut bytes = [0u8; 32];
            SystemRandom::new().fill(&mut bytes).unwrap();
            let hex = bytes.iter().map(|v| format!("{v:02x}")).collect::<String>();
            let mut desktop = connect(listener.local_addr().unwrap().port(), &hex)
                .await
                .unwrap();
            let (mut host, _) = listener.accept().await.unwrap();
            let mut accepted = [0; 32];
            host.read_exact(&mut accepted).await.unwrap();
            assert!(accepted == bytes);
            let (server, client) = tokio::io::duplex(4096);
            let mut phone = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
            let mut socket = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
            let root = std::env::temp_dir().join(random_uuid());
            let pairing = Pairing::open(&root).unwrap();
            let device = pairing.pair_test_device(true);
            let grant = pairing.watch_device(device.id(), true).unwrap();
            let session = tokio::spawn(async move {
                grant
                    .while_paired(bridge(&mut socket, &mut desktop, &grant, FRAME_DEADLINE))
                    .await
            });
            host.write_all(&[2, 0, 0]).await.unwrap();
            send(&mut phone, Message::text(r#"{"type":"ping"}"#))
                .await
                .unwrap();
            assert_eq!(
                phone.next().await.unwrap().unwrap().into_text().unwrap(),
                r#"{"type":"pong"}"#
            );
            host.write_all(&[0, 3, 1, 2, 3]).await.unwrap();
            assert_eq!(
                phone.next().await.unwrap().unwrap().into_data().as_ref(),
                &[1, 2, 3]
            );
            send(
                &mut phone,
                Message::text(r#"{"type":"scroll","dx":2300,"dy":-3000,"extra":true}"#),
            )
            .await
            .unwrap();
            let command = frame(&mut host).await.unwrap();
            let value: Value = serde_json::from_str(command.to_text().unwrap()).unwrap();
            assert_eq!(value, json!({"type":"scroll","dx":1000.0,"dy":-1000.0}));
            send(&mut phone, Message::text(r#"{"type":"ack"}"#))
                .await
                .unwrap();
            let ack = frame(&mut host).await.unwrap();
            assert_eq!(ack.to_text().unwrap(), r#"{"type":"ack"}"#);
            host.write_all(&[2, 0, 0, 32, 0]).await.unwrap();
            host.write_all(&[0; 8192]).await.unwrap();
            // Leave a binary frame larger than the duplex buffer in flight.
            assert_eq!(phone.get_mut().read_u8().await.unwrap(), 0x82);
            pairing.revoke_test_device(&device);
            assert!(
                timeout(Duration::from_secs(1), session)
                    .await
                    .unwrap()
                    .unwrap()
                    .is_none()
            );
            assert_eq!(host.read(&mut accepted).await.unwrap(), 0);
            let mut remaining = Vec::new();
            phone.get_mut().read_to_end(&mut remaining).await.unwrap();
            assert!(remaining.len() < 8192);
            std::fs::remove_dir_all(root).unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn duplicate_fallback_and_keepalives_do_not_extend_frame_deadlines() {
        timeout(Duration::from_secs(6), async {
            let root = std::env::temp_dir().join(random_uuid());
            let pairing = Pairing::open(&root).unwrap();
            let device = pairing.pair_test_device(true);
            for frames in 0..=2 {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
                let addr = listener.local_addr().unwrap();
                let mut desktop = TcpStream::connect(addr).await.unwrap();
                let (mut host, _) = listener.accept().await.unwrap();
                let client = TcpStream::connect(addr).await.unwrap();
                let (server, _) = listener.accept().await.unwrap();
                let mut phone = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
                let mut socket = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
                let grant = pairing.watch_device(device.id(), true).unwrap();
                let session = tokio::spawn(async move {
                    bridge(
                        &mut socket,
                        &mut desktop,
                        &grant,
                        Duration::from_millis(450),
                    )
                    .await
                });
                host.write_all(b"\x01\x00\x00\x00\x10{\"type\":\"ready\"}")
                    .await
                    .unwrap();
                assert_eq!(
                    phone.next().await.unwrap().unwrap().into_text().unwrap(),
                    r#"{"type":"ready"}"#
                );
                for _ in 0..3 {
                    send(&mut phone, Message::text(r#"{"type":"fallback"}"#))
                        .await
                        .unwrap();
                }
                assert_eq!(
                    frame(&mut host).await.unwrap().to_text().unwrap(),
                    r#"{"type":"fallback"}"#
                );
                for i in 0..frames {
                    host.write_all(&[2, 0, 0, 0, 4, 255, 216, 255, 217])
                        .await
                        .unwrap();
                    assert!(phone.next().await.unwrap().unwrap().is_binary());
                    if i == 0 && frames == 2 {
                        send(&mut phone, Message::text(r#"{"type":"ack"}"#))
                            .await
                            .unwrap();
                        assert_eq!(
                            frame(&mut host).await.unwrap().to_text().unwrap(),
                            r#"{"type":"ack"}"#
                        );
                    }
                }
                let ping = async {
                    loop {
                        if send(&mut phone, Message::text(r#"{"type":"ping"}"#))
                            .await
                            .is_err()
                        {
                            break;
                        }
                        if frames == 0 {
                            let _ = send(&mut phone, Message::text(r#"{"type":"ack"}"#)).await;
                        }
                        if !matches!(phone.next().await, Some(Ok(Message::Text(_)))) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                };
                let (result, _) = tokio::join!(session, ping);
                assert_eq!(result.unwrap(), Err(LOST));
                assert_eq!(host.read(&mut [0u8; 1]).await.unwrap(), 0);
            }
            drop(pairing);
            std::fs::remove_dir_all(root).unwrap();
        })
        .await
        .unwrap();
    }
}
