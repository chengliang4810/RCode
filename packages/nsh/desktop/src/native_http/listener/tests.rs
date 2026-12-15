use super::*;
use serde_json::json;
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn occupied_loopback_preserves_device_and_persists_replacement() -> io::Result<()> {
    let root = std::env::temp_dir().join(crate::os::random_uuid());
    fs::create_dir(&root)?;
    let original = socket()?;
    original.bind((Ipv4Addr::LOCALHOST, 0).into())?;
    let original = original.listen(8)?;
    let old = original.local_addr()?.port();
    let path = root.join("native-port");
    fs::write(&path, old.to_string())?;
    let store = Pairing::open(&root)?;
    let identity = store.server_id(None).to_owned();
    let origins = [format!("http://127.0.0.1:{old}")];
    let (status, session) = store
        .route(
            "POST",
            "/api/client-auth/pairing/sessions",
            &json!({"allowedClientKinds":["mobile"]}),
            &origins,
        )
        .unwrap();
    assert_eq!(status, 201);
    let (status, paired) = store
        .route(
            "POST",
            "/api/client-auth/pairing/redeem",
            &json!({"pairingId":session["pairing"]["id"],"secret":session["pairing"]["secret"],"clientKind":"mobile"}),
            &origins,
        )
        .unwrap();
    assert_eq!(status, 200);
    drop(store);
    let registry = root.join("paired-devices.json");
    let before = fs::read(&registry)?;
    let (listener, store) = open(&root).await?;
    let port = listener.local_addr()?.port();
    assert_ne!(port, old);
    assert_eq!(fs::read_to_string(&path)?, port.to_string());
    assert!(fs::read(&registry)? == before);
    assert_eq!(store.server_id(None), identity);
    assert!(
        store
            .client_id(paired["clientToken"].as_str().unwrap(), false)
            .is_some()
    );
    assert!(owns_loopback(&listener).await?);
    if let Ok(result) = timeout(Duration::from_millis(100), original.accept()).await {
        let mut incoming = result?.0;
        assert_eq!(
            timeout(Duration::from_secs(1), incoming.read(&mut [0])).await??,
            0
        );
    }
    drop((listener, store));
    let (restarted, _) = open(&root).await?;
    assert_eq!(restarted.local_addr()?.port(), port);
    fs::remove_dir_all(root)
}

#[tokio::test]
async fn probe_skips_an_unrelated_pending_connection() -> io::Result<()> {
    let listener = listen(0).await?;
    let port = listener.local_addr()?.port();
    let mut other = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    assert!(owns_loopback(&listener).await?);
    assert_eq!(
        timeout(Duration::from_secs(1), other.read(&mut [0])).await??,
        0
    );
    Ok(())
}

#[tokio::test]
async fn startup_failure_does_not_replace_the_saved_port() -> io::Result<()> {
    let root = std::env::temp_dir().join(crate::os::random_uuid());
    fs::create_dir(&root)?;
    let original = listen(0).await?;
    let port = original.local_addr()?.port().to_string();
    let path = root.join("native-port");
    fs::write(&path, &port)?;
    fs::write(root.join("paired-devices.json"), b"invalid")?;
    assert!(open(&root).await.is_err());
    assert_eq!(fs::read_to_string(&path)?, port);
    fs::remove_dir_all(root)
}

#[cfg(windows)]
#[tokio::test]
async fn exclusive_listener_blocks_reuse_and_recovers_with_active_connections() -> io::Result<()> {
    let listener = listen(0).await?;
    let port = listener.local_addr()?.port();
    let contender = TcpSocket::new_v4()?;
    contender.set_reuseaddr(true)?;
    let address = (Ipv4Addr::LOCALHOST, port);
    assert!(occupied(&contender.bind(address.into()).unwrap_err()));
    drop(contender);
    let mut client = TcpStream::connect(address).await?;
    let (server, _) = listener.accept().await?;
    drop(listener);
    let active = listen(port).await?;
    assert!(owns_loopback(&active).await?);
    drop(active);
    drop(server);
    assert_eq!(
        timeout(Duration::from_secs(1), client.read(&mut [0])).await??,
        0
    );
    drop(client);
    let restarted = listen(port).await?;
    assert!(owns_loopback(&restarted).await?);
    Ok(())
}
