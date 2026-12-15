use super::{DictationWsClient, SavedConnection, VolcengineBinaryWs};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_tungstenite::accept_async;

async fn tunnel(listener: &TcpListener, address: &str) -> TcpStream {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        assert!(bytes.len() < 2048);
        bytes.push(stream.read_u8().await.unwrap());
    }
    assert_eq!(
        bytes,
        format!("CONNECT {address} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes()
    );
    stream
}

#[tokio::test]
async fn dictation_proxy_preserves_binary_frames_and_protects_tickets() {
    const CHILD: &str = "GCODE_DICTATION_PROXY_TEST";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .args([
                "--exact",
                "voice::asr::proxy_tests::dictation_proxy_preserves_binary_frames_and_protects_tickets",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let plain = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let secure = TcpListener::bind("127.0.0.1:0").await.unwrap();
    crate::system_proxy::configure_transports(
        Some(format!("http://{}", plain.local_addr().unwrap())),
        Some(format!("http://{}", secure.local_addr().unwrap())),
        String::new(),
        "",
    );
    let proxy = async {
        let mut socket = tunnel(&plain, "speech.invalid:80").await;
        socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        let mut ws = accept_async(socket).await.unwrap();
        let frame = ws.next().await.unwrap().unwrap();
        assert!(frame.is_binary());
        ws.send(frame).await.unwrap();
        for host in ["speech.invalid:443", "dictation.invalid:443"] {
            let mut stream = tunnel(&secure, host).await;
            stream
                .write_all(b"HTTP/1.1 407 probe-only\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        }
    };
    let client = async {
        let mut ws = VolcengineBinaryWs::connect("ws://speech.invalid/audio")
            .await
            .unwrap();
        let bytes = vec![0, 128, 255];
        ws.send_binary(bytes.clone()).unwrap();
        assert_eq!(ws.rx.recv().await.unwrap(), Some(bytes));
        let error = VolcengineBinaryWs::connect("wss://speech.invalid/audio?ticket=probe-only")
            .await
            .err()
            .unwrap();
        assert!(error.contains("CONNECT rejected") && !error.contains("probe-only"));
        let connection = SavedConnection {
            id: "test".into(),
            label: String::new(),
            url: "https://dictation.invalid".into(),
            token: "probe-only".into(),
            last_used_at: 0.0,
            relay: None,
            editor_version: None,
            authorization_id: None,
            transport_id: None,
        };
        let error = DictationWsClient::connect(&connection, None)
            .await
            .err()
            .unwrap();
        assert!(error.contains("CONNECT rejected") && !error.contains("probe-only"));
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(proxy, client)
    })
    .await
    .unwrap();
}
