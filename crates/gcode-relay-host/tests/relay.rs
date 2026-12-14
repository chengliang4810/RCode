use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use futures_util::{SinkExt, StreamExt};
use gcode_relay_host::{Host, relay_crypto::*, tunnel_codec::*};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use tokio_tungstenite::{accept_async, connect_async, tungstenite::Message};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
struct Mobile(Child);
impl Drop for Mobile {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn request(local: &TcpListener, marker: &str, start: &str) -> Result<(TcpStream, String)> {
    let (mut socket, _) = local.accept().await?;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(socket.read_u8().await?);
        assert!(head.len() < 16384);
    }
    let head = String::from_utf8(head)?;
    assert!(head.starts_with(start));
    assert!(head.contains(&format!("x-gcode-relay-marker: {marker}\r\n")));
    Ok((socket, head))
}

async fn chunked(input: &mut TcpStream, limit: usize) -> Result<Vec<u8>> {
    use tokio::io::AsyncBufReadExt;
    let mut input = tokio::io::BufReader::new(input);
    let mut bytes = Vec::new();
    loop {
        let mut line = String::new();
        input.read_line(&mut line).await?;
        let len = usize::from_str_radix(line.trim(), 16)?;
        let offset = bytes.len();
        assert!(len <= limit - offset);
        bytes.resize(offset + len, 0);
        input.read_exact(&mut bytes[offset..]).await?;
        assert_eq!(input.read_u16().await?, 0x0d0a);
        if len == 0 {
            return Ok(bytes);
        }
    }
}

async fn preview(local: &TcpListener, marker: &str) -> Result<()> {
    use tokio_tungstenite::tungstenite::handshake::server::Request;
    let (mut admission, head) =
        request(local, marker, "POST /api/preview/targets HTTP/1.1").await?;
    assert!(head.contains("x-gcode-native-preview: 1\r\n"));
    assert!(!head.contains("x-gcode-preview-token:"));
    let body: Value = serde_json::from_slice(&chunked(&mut admission, 4096).await?)?;
    assert_eq!(
        body,
        json!({"url":"http://127.0.0.1:5173/app/index.html?q=1","ttlMs":300000,"allowExternal":false})
    );
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).unwrap();
    let id = format!("{:032x}", u128::from_be_bytes(random[..16].try_into()?));
    let token = format!("{:032x}", u128::from_be_bytes(random[16..].try_into()?));
    let base = format!("/api/preview/proxy/{id}");
    let expires = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis()
        + 300_000;
    let result =
        json!({"id":id,"previewToken":token,"proxyBasePath":base,"expiresAt":expires}).to_string();
    admission.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{result}",result.len()).as_bytes()).await?;
    drop(admission);
    let (mut page, head) = request(
        local,
        marker,
        &format!("GET {base}/app/index.html?q=1 HTTP/1.1"),
    )
    .await?;
    assert!(head.contains(&format!("x-gcode-preview-token: {token}\r\n")));
    assert!(!head.contains("x-gcode-native-preview:"));
    page.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 14\r\nConnection: close\r\n\r\n<p>preview</p>").await?;
    drop(page);
    let (socket, _) = local.accept().await?;
    let mut gui = tokio_tungstenite::accept_hdr_async(socket, |req: &Request, response| {
        assert_eq!(req.uri().path(), "/api/gui-network/ws");
        assert!(req.uri().query().is_some_and(|q| {
            q.strip_prefix("gcode_url_token=")
                .is_some_and(|v| !v.is_empty())
        }));
        assert!(req.headers()["x-gcode-relay-marker"] == marker);
        Ok(response)
    })
    .await?;
    gui.send(Message::text(r#"{"type":"ready","version":1}"#))
        .await?;
    let packet = gui.next().await.ok_or("preview channel closed")??;
    assert_eq!(packet, Message::binary(vec![0, 0, 0, 1, 0, 255, 42]));
    gui.send(packet).await?;
    assert!(gui.next().await.ok_or("missing preview close")??.is_close());
    Ok(())
}

async fn mobile_origin(local: TcpListener, marker: &str, file: PathBuf) -> Result<()> {
    preview(&local, marker).await?;
    let (mut put, head) = request(
        &local,
        marker,
        "PUT /api/fs/upload?path=mobile.bin HTTP/1.1",
    )
    .await?;
    assert!(head.contains("x-gcode-content-length: 196613\r\n"));
    let bytes = chunked(&mut put, 196613).await?;
    assert_eq!(bytes.len(), 196613);
    fs::write(&file, &bytes)?;
    put.write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .await?;
    drop(put);
    let (mut metadata, head) =
        request(&local, marker, "HEAD /api/fs/raw?path=mobile.bin HTTP/1.1").await?;
    assert!(head.contains("range: bytes=65496-\r\n"));
    let size = fs::metadata(&file)?.len();
    metadata
        .write_all(
            format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await?;
    drop(metadata);
    let (mut get, head) =
        request(&local, marker, "GET /api/fs/raw?path=mobile.bin HTTP/1.1").await?;
    assert!(head.contains("range: bytes=65496-196600\r\n"));
    let stored = fs::read(file)?;
    let range = &stored[65496..=196600];
    get.write_all(format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 65496-196600/196613\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", range.len()).as_bytes()).await?;
    get.write_all(range).await?;
    drop(get);
    let (socket, _) = local.accept().await?;
    let mut terminal = accept_async(socket).await?;
    let (mut events, _) = request(&local, marker, "GET /api/global/event HTTP/1.1").await?;
    events.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: connected\n\n").await?;
    let packet = terminal.next().await.ok_or("terminal closed")??;
    assert!(
        packet.is_binary() && packet.len() == stored.len() && packet.clone().into_data() == stored
    );
    terminal.send(packet).await?;
    assert!(
        terminal
            .next()
            .await
            .ok_or("missing terminal close")??
            .is_close()
    );
    events
        .write_all(format!("data: {}\n\n", stored.len()).as_bytes())
        .await?;
    events.shutdown().await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires built gcode-relay server and JDK 17"]
async fn android_tunnel_binary_upload_range_and_live_events() -> Result<()> {
    let (server, url) = launch().await?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let status = Command::new("javac")
        .args(["-encoding", "UTF-8", "-sourcepath"])
        .arg(root.join("../../packages/nsh/android/src"))
        .arg("-d")
        .arg(&server.1)
        .arg(root.join("tests/MobileRelay.java"))
        .status()?;
    assert!(status.success());
    let local = TcpListener::bind("127.0.0.1:0").await?;
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).unwrap();
    let marker = B64.encode(nonce);
    let host = Host::start_at(&server.1, local.local_addr()?.port(), marker.clone(), &url)?;
    let candidate = host.candidate();
    let key = &candidate["hostEncPubJwk"];
    let mut mobile = Mobile(
        Command::new("java")
            .arg("-cp")
            .arg(&server.1)
            .arg("com.jimuqu.gcode.nsh.MobileRelay")
            .arg(&url)
            .arg(candidate["serverId"].as_str().unwrap())
            .arg(key["x"].as_str().unwrap())
            .arg(key["y"].as_str().unwrap())
            .spawn()?,
    );
    let wait = async {
        loop {
            if let Some(status) = mobile.0.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err("Android relay client failed".into())
                };
            }
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(20), async {
        tokio::try_join!(
            mobile_origin(local, &marker, server.1.join("mobile.bin")),
            wait
        )
    })
    .await??;
    host.stop();
    Ok(())
}
struct TestHost(Child, PathBuf);
impl Drop for TestHost {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = fs::remove_dir_all(&self.1);
    }
}

#[tokio::test]
#[ignore = "requires built gcode-relay server"]
async fn native_relay_http_and_websocket() -> Result<()> {
    timeout(Duration::from_secs(20), exercise()).await?
}
async fn launch() -> Result<(TestHost, String)> {
    let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/relay-native/target/debug")
        .join(format!("gcode-relay{}", std::env::consts::EXE_SUFFIX));
    let port = TcpListener::bind("127.0.0.1:0").await?.local_addr()?.port();
    let root = std::env::temp_dir().join(format!("gcode-relay-{}-{}", std::process::id(), port));
    fs::create_dir(&root)?;
    let mut command = Command::new(exe);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GCODE_RELAY_SERVER_")
        {
            command.env_remove(key);
        }
    }
    let child = command
        .current_dir(&root)
        .args(["--host", "127.0.0.1", "--port", &port.to_string(), "--json"])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut server = TestHost(child, root);
    let ready: Value = serde_json::from_str(
        &BufReader::new(server.0.stdout.take().unwrap())
            .lines()
            .next()
            .unwrap()?,
    )?;
    let url = ready["url"].as_str().unwrap().to_owned();
    assert_eq!(url::Url::parse(&url)?.host_str(), Some("127.0.0.1"));
    Ok((server, url))
}
async fn exercise() -> Result<()> {
    let (server, url) = launch().await?;
    let url = url.as_str();
    let local = TcpListener::bind("127.0.0.1:0").await?;
    let local_port = local.local_addr()?.port();
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).unwrap();
    let marker = B64.encode(nonce);
    let host = Host::start_at(&server.1, local_port, marker.clone(), url)?;
    let candidate = host.candidate().clone();
    host.stop();
    let host = Host::start_at(&server.1, local_port, marker.clone(), url)?;
    assert_eq!(host.candidate(), &candidate);
    let origin = tokio::spawn(async move {
        let (mut http, _) = local.accept().await?;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(http.read_u8().await?);
        }
        let req = String::from_utf8(head)?;
        assert!(req.starts_with("GET /api/test?q=1 HTTP/1.1"));
        assert!(req.contains(&format!("x-gcode-relay-marker: {marker}")));
        assert!(!req.contains("spoof"));
        http.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
            .await?;
        drop(http);
        let (mut post, _) = local.accept().await?;
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\r\n0\r\n\r\n") {
            bytes.push(post.read_u8().await?);
        }
        assert!(bytes.starts_with(b"POST /api/test HTTP/1.1"));
        assert!(bytes.ends_with(b"5\r\nworld\r\n0\r\n\r\n"));
        post.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await?;
        drop(post);
        let (tcp, _) = local.accept().await?;
        let mut socket = accept_async(tcp).await?;
        assert_eq!(socket.next().await.unwrap()?.into_text()?, "hello");
        socket.send(Message::binary(vec![7; 90000])).await?;
        socket.close(None).await?;
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    });
    sleep(Duration::from_millis(250)).await;
    let (mut client, _) = connect_async(format!(
        "{url}?v=1&role=client&serverId={}",
        candidate["serverId"].as_str().unwrap()
    ))
    .await?;
    let keys = generate_keypair()?;
    let peer: Jwk = serde_json::from_value(candidate["hostEncPubJwk"].clone())?;
    getrandom::fill(&mut nonce).unwrap();
    let material = derive_session_keys(&keys.private_jwk, &peer, &nonce)?;
    let mut tx = FrameEncryptor::new(&material.client_to_host)?;
    let mut rx = FrameDecryptor::new(&material.host_to_client)?;
    let hello=Message::text(json!({"t":"hello","v":1,"clientPubJwk":keys.public_jwk,"nonce":B64.encode(nonce),"batch":true}).to_string());
    client.send(hello).await?;
    let ready = client.next().await.unwrap()?;
    assert!(ready.is_text());
    use TunnelFrameType::*;
    let frame = |kind, id, data: &[u8]| encode_tunnel_frame(kind, id, data, false).unwrap();
    let request=frame(HttpRequest,1,br#"{"method":"GET","path":"/api/test","query":"q=1","headers":{"x-gcode-relay-marker":"spoof","host":"spoof"}}"#);
    let end = frame(StreamEnd, 1, &[]);
    client
        .send(Message::binary(
            tx.encrypt(&encode_batch(&[request, end])?)?,
        ))
        .await?;
    let mut body = vec![];
    let mut ws = vec![];
    loop {
        let next = client.next().await.ok_or("disconnected")??;
        if next.is_ping() {
            continue;
        }
        assert!(next.is_binary());
        let plaintext = rx.decrypt(&next.into_data())?;
        for bytes in decode_batch(&plaintext)? {
            let f = decode_tunnel_frame(bytes)?;
            match f.frame_type {
                HttpResponse => {
                    assert_eq!(serde_json::from_slice::<Value>(f.payload)?["status"], 200)
                }
                HttpBody => body.extend_from_slice(f.payload),
                StreamEnd if f.stream_id == 1 => {
                    let post = frame(
                        HttpRequest,
                        5,
                        br#"{"method":"POST","path":"/api/test","query":"","headers":{}}"#,
                    );
                    let body = frame(HttpBody, 5, b"world");
                    let end = frame(StreamEnd, 5, &[]);
                    client
                        .send(Message::binary(
                            tx.encrypt(&encode_batch(&[post, body, end])?)?,
                        ))
                        .await?;
                }
                StreamEnd => {
                    assert_eq!(body, b"hello");
                    let open = frame(
                        WsOpen,
                        3,
                        br#"{"path":"/api/remote-desktop/ws","query":""}"#,
                    );
                    client
                        .send(Message::binary(tx.encrypt(&encode_batch(&[open])?)?))
                        .await?;
                }
                WsOpened => {
                    let parts = [
                        encode_tunnel_frame(WsText, 3, b"he", true)?,
                        frame(WsText, 3, b"llo"),
                    ];
                    client
                        .send(Message::binary(tx.encrypt(&encode_batch(&parts)?)?))
                        .await?;
                }
                WsBinary => ws.extend_from_slice(f.payload),
                WsClose => {
                    assert_eq!(ws, vec![7; 90000]);
                    origin.await??;
                    host.stop();
                    return Ok(());
                }
                other => panic!("{other:?}"),
            }
        }
    }
}
