use futures_util::{SinkExt, StreamExt};
use gcode_relay_host::{connect_relay, set_proxy_resolver};
use std::{
    io,
    net::{Ipv4Addr, Ipv6Addr},
    sync::Mutex,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{accept_async, tungstenite::Message};

static PROXY: Mutex<Option<String>> = Mutex::new(None);

async fn field(socket: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; socket.read_u8().await? as usize];
    socket.read_exact(&mut bytes).await?;
    Ok(bytes)
}

async fn check_target(socket: &mut TcpStream, host: &str) -> io::Result<()> {
    let mut head = [0; 4];
    socket.read_exact(&mut head).await?;
    assert_eq!(&head[..3], &[5, 1, 0]);
    match head[3] {
        1 => {
            let mut bytes = [0; 4];
            socket.read_exact(&mut bytes).await?;
            assert!(matches!(host, "127.0.0.1" | "localhost"));
            assert!(Ipv4Addr::from(bytes).is_loopback());
        }
        4 => {
            let mut bytes = [0; 16];
            socket.read_exact(&mut bytes).await?;
            assert!(matches!(host, "[::1]" | "localhost"));
            assert!(Ipv6Addr::from(bytes).is_loopback());
        }
        3 => {
            assert_eq!(host, "relay.invalid");
            assert_eq!(field(socket).await?, host.as_bytes());
        }
        _ => panic!("invalid address type"),
    }
    assert_eq!(socket.read_u16().await?, 9443);
    Ok(())
}

async fn proxy(scheme: &str, auth: bool) -> io::Result<TcpListener> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let login = if auth {
        "local%40fixture:test%3A%2Fvalue@"
    } else {
        ""
    };
    *PROXY.lock().unwrap() = Some(format!("{scheme}://{login}{}", listener.local_addr()?));
    Ok(listener)
}

async fn negotiate(socket: &mut TcpStream, auth: bool, downgrade: bool) -> io::Result<()> {
    let mut hello = [0; 3];
    socket.read_exact(&mut hello).await?;
    assert_eq!(hello, [5, 1, if auth { 2 } else { 0 }]);
    if !auth || downgrade {
        return socket.write_all(&[5, 0]).await;
    }
    socket.write_all(&[5, 2]).await?;
    assert_eq!(socket.read_u8().await?, 1);
    assert!(field(socket).await? == b"local@fixture");
    assert!(field(socket).await? == b"test:/value");
    Ok(())
}

async fn round_trip(scheme: &str, host: &str, auth: bool, bound: &[u8]) -> io::Result<()> {
    let listener = proxy(scheme, auth).await?;
    let dest = TcpListener::bind("127.0.0.1:0").await?;
    let dest_addr = dest.local_addr()?;
    let tunnel = async {
        let (mut downstream, _) = listener.accept().await?;
        negotiate(&mut downstream, auth, false).await?;
        if auth {
            downstream.write_all(&[1, 0]).await?;
        }
        check_target(&mut downstream, host).await?;
        let mut upstream = TcpStream::connect(dest_addr).await?;
        downstream.write_all(&[5, 0, 0]).await?;
        downstream.write_all(bound).await?;
        copy_bidirectional(&mut downstream, &mut upstream).await?;
        Ok::<_, io::Error>(())
    };
    let relay = async {
        let (socket, _) = dest.accept().await?;
        let mut ws = accept_async(socket).await.unwrap();
        assert_eq!(ws.next().await.unwrap().unwrap(), Message::text("probe"));
        ws.send(Message::text("received")).await.unwrap();
        Ok::<_, io::Error>(())
    };
    let client = async {
        let mut ws = connect_relay(&format!("ws://{host}:9443/tunnel"), None).await?;
        ws.send(Message::text("probe")).await.unwrap();
        assert_eq!(ws.next().await.unwrap().unwrap(), Message::text("received"));
        Ok::<_, io::Error>(())
    };
    tokio::try_join!(tunnel, relay, client)?;
    Ok(())
}

async fn reject(downgrade: bool) -> io::Result<()> {
    let listener = proxy("socks5h", true).await?;
    let server = async {
        let (mut socket, _) = listener.accept().await?;
        negotiate(&mut socket, true, downgrade).await?;
        if !downgrade {
            socket.write_all(&[1, 1]).await?;
        }
        assert_eq!(socket.read(&mut [0]).await?, 0);
        Ok::<_, io::Error>(())
    };
    let (server, result) = tokio::join!(
        server,
        connect_relay("ws://relay.invalid:9443/tunnel", None)
    );
    server?;
    let Err(error) = result else {
        panic!("proxy rejection must abort the handshake");
    };
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let message = format!("{error:?} {error}");
    assert!(!message.contains("fixture") && !message.contains("value"));
    Ok(())
}

#[tokio::test]
async fn socks_tunnels_use_selected_dns_and_reject_authentication_downgrade() -> io::Result<()> {
    set_proxy_resolver(|_| PROXY.lock().unwrap().clone());
    timeout(Duration::from_secs(12), async {
        round_trip("socks5h", "relay.invalid", true, &[3, 1, b'x', 0, 0]).await?;
        round_trip("socks5", "localhost", false, &[1, 127, 0, 0, 1, 0, 0]).await?;
        round_trip(
            "socks5h",
            "[::1]",
            false,
            &[4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0],
        )
        .await?;
        round_trip("socks5", "127.0.0.1", false, &[1, 127, 0, 0, 1, 0, 0]).await?;
        reject(true).await?;
        reject(false).await
    })
    .await?
}
