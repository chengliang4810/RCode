use gcode_network::{client, configure, proxy_for, set_resolver};
use reqwest::Url;
use std::{
    io,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

static LOOKUPS: AtomicUsize = AtomicUsize::new(0);
fn resolve(origin: &str) -> Option<String> {
    assert_eq!(Url::parse(origin).unwrap().path(), "/");
    assert!(!origin.contains(['?', '#', '@']));
    LOOKUPS.fetch_add(1, Ordering::SeqCst);
    match origin {
        "https://auto.example/" => Some("socks5h://127.0.0.1:1080".into()),
        "https://direct.example/" => Some(String::new()),
        _ => None,
    }
}
async fn headers(socket: &mut TcpStream) -> io::Result<String> {
    let mut buffer = Vec::new();
    while !buffer.ends_with(b"\r\n\r\n") {
        if buffer.len() >= 8192 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        buffer.push(socket.read_u8().await?);
    }
    String::from_utf8(buffer).map_err(io::Error::other)
}
#[tokio::test]
async fn system_proxy_forwarding_and_local_bypass() -> Result<(), Box<dyn std::error::Error>> {
    let origin = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = origin.local_addr()?;
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let address = format!("http://{}", proxy.local_addr()?);
    configure(
        Some(address.clone()),
        Some(address.clone()),
        "<local>,*.example.org,198.51.100.0/24,proxy-exempt.test:8080,[2001:db8::1]".into(),
    );
    set_resolver(resolve);
    let select = |s: &str| proxy_for(&Url::parse(s).unwrap());
    for url in [
        "http://localhost",
        "https://api.localhost",
        "http://127.1.2.3",
        "http://[::1]",
        "http://[::ffff:127.0.0.1]",
        "https://192.168.1.1",
        "https://172.25.0.1",
        "http://10.0.0.1",
        "http://[fd00::10]",
        "https://nas.local",
        "http://printer",
        "https://app.example.org",
        "http://198.51.100.100",
        "http://proxy-exempt.test:8080",
        "http://[2001:db8::1]",
    ] {
        assert!(select(url).is_none(), "{url}");
    }
    assert_eq!(LOOKUPS.load(Ordering::SeqCst), 0);
    for path in ["one", "two"] {
        assert_eq!(
            select(&format!("https://auto.example/{path}?private=1")).as_deref(),
            Some("socks5h://127.0.0.1:1080")
        );
    }
    assert_eq!(LOOKUPS.load(Ordering::SeqCst), 1);
    assert_eq!(select("https://direct.example"), None);
    assert_eq!(select("https://notexample.org"), Some(address.clone()));
    assert_eq!(select("https://proxy-exempt.test"), Some(address));
    let server = tokio::spawn(async move {
        for path in ["/local", "/proxied"] {
            let (mut socket, _) = origin.accept().await?;
            assert!(headers(&mut socket)
                .await?
                .starts_with(&format!("GET {path} HTTP/1.1")));
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await?;
        }
        io::Result::Ok(())
    });
    let forward = tokio::spawn(async move {
        let (mut socket, _) = proxy.accept().await?;
        let request = headers(&mut socket).await?;
        assert!(request.starts_with("GET http://proxy-test.invalid/proxied HTTP/1.1"));
        let mut upstream = TcpStream::connect(endpoint).await?;
        upstream
            .write_all(
                request
                    .replacen("http://proxy-test.invalid", "", 1)
                    .as_bytes(),
            )
            .await?;
        tokio::io::copy(&mut upstream, &mut socket).await?;
        io::Result::Ok(())
    });
    let http = client().timeout(Duration::from_secs(5)).build()?;
    for url in [
        format!("http://{endpoint}/local"),
        "http://proxy-test.invalid/proxied".into(),
    ] {
        assert_eq!(http.get(url).send().await?.text().await?, "ok");
    }
    server.await??;
    forward.await??;
    Ok(())
}
