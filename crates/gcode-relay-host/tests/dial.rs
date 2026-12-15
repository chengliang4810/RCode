use futures_util::{SinkExt, StreamExt};
use gcode_relay_host::{connect_relay, set_proxy_resolver};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    net::SocketAddr,
    process::{Child, Command, Stdio},
    sync::{LazyLock, Mutex, Once},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{accept_async, tungstenite::Message};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Routes = HashMap<u16, (String, String, usize)>;
static ROUTES: LazyLock<Mutex<Routes>> = LazyLock::new(Default::default);

struct Route(u16);
impl Route {
    fn register(dest: SocketAddr, proxy: Option<SocketAddr>, scheme: &str) -> Self {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            set_proxy_resolver(|url| {
                assert!(url.query().is_none() && url.fragment().is_none() && url.path() == "/");
                assert!(url.username().is_empty() && url.password().is_none());
                let mut routes = ROUTES.lock().unwrap();
                let (scheme, proxy, count) = routes
                    .get_mut(&url.port().unwrap())
                    .expect("registered origin");
                assert!(url.scheme() == scheme);
                *count += 1;
                (!proxy.is_empty()).then(|| proxy.clone())
            });
        });
        ROUTES.lock().unwrap().insert(
            dest.port(),
            (
                scheme.into(),
                proxy.map(|p| format!("http://{p}")).unwrap_or_default(),
                0,
            ),
        );
        Self(dest.port())
    }
    #[cfg(windows)]
    fn basic_auth(&self, proxy: SocketAddr) {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).unwrap();
        let generated = u128::from_be_bytes(bytes);
        ROUTES.lock().unwrap().get_mut(&self.0).unwrap().1 =
            format!("http://test+%40:{generated}+%40@{proxy}");
    }
    fn calls(&self) -> usize {
        ROUTES.lock().unwrap()[&self.0].2
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        ROUTES.lock().unwrap().remove(&self.0);
    }
}

async fn connect_head(proxy: &TcpListener, dest: SocketAddr) -> Result<TcpStream> {
    let (mut input, _) = proxy.accept().await?;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(input.read_u8().await?);
        assert!(head.len() < 4096);
    }
    let head = std::str::from_utf8(&head)?;
    assert!(head.starts_with(&format!("CONNECT {dest} HTTP/1.1\r\n")));
    assert!(
        !head.contains('?')
            && !head.contains("/ws")
            && !head.contains("sig=")
            && !head.contains("serverId=")
            && !head.contains("private-probe")
            && !head.contains("Origin:")
    );
    let routes = ROUTES.lock().unwrap();
    let selected = &routes[&dest.port()].1;
    let authorization = head
        .lines()
        .find_map(|line| line.strip_prefix("Proxy-Authorization: Basic "));
    if let Some(auth) = selected.strip_prefix("http://test+%40:") {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let (generated, _) = auth.split_once("+%40@").unwrap();
        let expected = STANDARD.encode(format!("test+@:{generated}+@"));
        assert!(authorization == Some(expected.as_str()));
    } else {
        assert!(authorization.is_none());
    }
    Ok(input)
}

async fn tunnel(proxy: &TcpListener, dest: SocketAddr) -> Result<()> {
    let mut input = connect_head(proxy, dest).await?;
    let mut output = TcpStream::connect(dest).await?;
    input
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;
    copy_bidirectional(&mut input, &mut output).await?;
    Ok(())
}

#[tokio::test]
async fn refusal_never_dials_direct_or_exposes_query() -> Result<()> {
    let relay = TcpListener::bind("127.0.0.1:0").await?;
    let dest = relay.local_addr()?;
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let route = Route::register(dest, Some(proxy.local_addr()?), "http");
    let dial = async {
        let url = format!("ws://{dest}/ws?sig=private-probe");
        let error = connect_relay(&url, None).await.expect_err("proxy refused");
        let report = format!("{error} {error:?}");
        assert!(!report.contains("private-probe") && !report.contains("sig="));
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let reject = async {
        let mut stream = connect_head(&proxy, dest).await?;
        stream
            .write_all(b"HTTP/1.1 407 private-probe\r\nContent-Length: 0\r\n\r\n")
            .await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    timeout(Duration::from_secs(5), async {
        tokio::select! {
            outcome=async{tokio::try_join!(dial,reject)}=>outcome,
            _=relay.accept()=>panic!("direct fallback"),
        }
    })
    .await??;
    assert!(
        timeout(Duration::from_millis(80), relay.accept())
            .await
            .is_err()
    );
    assert_eq!(route.calls(), 1);
    Ok(())
}

#[tokio::test]
async fn dictation_headers_reach_only_the_target_after_connect() -> Result<()> {
    use tokio_tungstenite::{
        accept_hdr_async,
        tungstenite::{client::IntoClientRequest, handshake::server::Request},
    };
    let host = TcpListener::bind("127.0.0.1:0").await?;
    let dest = host.local_addr()?;
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let route = Route::register(dest, Some(proxy.local_addr()?), "http");
    let check = async {
        let mut request =
            format!("ws://{dest}/api/dictation/ws?sig=private-probe").into_client_request()?;
        request
            .headers_mut()
            .insert("Origin", format!("http://{dest}").parse()?);
        request
            .headers_mut()
            .insert("Authorization", "private-probe".parse()?);
        let mut ws = gcode_relay_host::connect_websocket(request, None).await?;
        assert_eq!(ws.next().await.unwrap()?.into_text()?, "ready");
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let target = async {
        let mut ws = accept_hdr_async(host.accept().await?.0, |r: &Request, response| {
            assert_eq!(r.uri().query(), Some("sig=private-probe"));
            assert_eq!(r.headers()["origin"], format!("http://{dest}"));
            assert_eq!(r.headers()["authorization"], "private-probe");
            assert!(!r.headers().contains_key("proxy-authorization"));
            Ok(response)
        })
        .await?;
        ws.send(Message::text("ready")).await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    timeout(Duration::from_secs(5), async {
        tokio::try_join!(check, target, tunnel(&proxy, dest))
    })
    .await??;
    assert_eq!(route.calls(), 1);
    Ok(())
}

#[tokio::test]
async fn direct_route_preserves_websocket_frames() -> Result<()> {
    let relay = TcpListener::bind("127.0.0.1:0").await?;
    let dest = relay.local_addr()?;
    let route = Route::register(dest, None, "http");
    timeout(Duration::from_secs(4), async {
        let client = async {
            let mut socket = connect_relay(&format!("ws://{dest}/ws"), None).await?;
            socket.send(Message::binary(vec![1, 2, 3])).await?;
            assert_eq!(
                socket.next().await.unwrap()?.into_data().as_ref(),
                [1, 2, 3]
            );
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        };
        let server = async {
            let mut socket = accept_async(relay.accept().await?.0).await?;
            let value = socket.next().await.unwrap()?;
            socket.send(value).await?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        };
        tokio::try_join!(client, server)
    })
    .await??;
    assert_eq!(route.calls(), 1);
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn signed_host_control_and_data_establish_distinct_tunnels() -> Result<()> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    use gcode_relay_host::{
        Host,
        relay_crypto::{HANDSHAKE_NONCE_BYTES, generate_keypair},
    };
    use serde_json::{Value, json};
    use tokio_tungstenite::{accept_hdr_async, tungstenite::handshake::server::Request};
    struct Root(std::path::PathBuf);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let relay = TcpListener::bind("127.0.0.1:0").await?;
    let local = TcpListener::bind("127.0.0.1:0").await?;
    let dest = relay.local_addr()?;
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let route = Route::register(dest, Some(proxy.local_addr()?), "http");
    route.basic_auth(proxy.local_addr()?);
    let path = std::env::temp_dir().join(format!("dial-{}-{}", std::process::id(), dest.port()));
    std::fs::create_dir(&path)?;
    let root = Root(path);
    let host = Host::start_at(
        &root.0,
        local.local_addr()?.port(),
        "loopback".into(),
        &format!("ws://{dest}/ws"),
    )?;
    let relay = &relay;
    let host = &host;
    let handshake = |role: &'static str| async move {
        let (tcp, _) = relay.accept().await?;
        let socket = accept_hdr_async(tcp, move |request: &Request, response| {
            assert_eq!(request.uri().path(), "/ws");
            let query = url::form_urlencoded::parse(request.uri().query().unwrap().as_bytes())
                .into_owned()
                .collect::<HashMap<_, _>>();
            assert!(query["role"] == role);
            assert!(query["serverId"] == host.candidate()["serverId"]);
            assert!(query["sig"].len() > 32 && query["pk"].len() > 32);
            assert!(request.headers().get("proxy-authorization").is_none());
            if role == "host-data" {
                assert!(query["connectionId"] == "test-stream");
            } else {
                assert!(!query.contains_key("connectionId"));
            }
            Ok(response)
        })
        .await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(socket)
    };
    let exchange = async {
        let mut control = handshake("host-control").await?;
        control
            .send(Message::text(
                r#"{"type":"connected","connectionId":"test-stream"}"#,
            ))
            .await?;
        let mut data = handshake("host-data").await?;
        let keys = generate_keypair()?;
        let mut nonce = [0; HANDSHAKE_NONCE_BYTES];
        getrandom::fill(&mut nonce).unwrap();
        data.send(Message::text(json!({"t":"hello","v":1,"clientPubJwk":keys.public_jwk,"nonce":B64.encode(nonce),"batch":true}).to_string())).await?;
        let ready: Value = serde_json::from_str(data.next().await.unwrap()?.to_text()?)?;
        assert_eq!(ready, json!({"t":"ready","v":1,"batch":true}));
        assert_eq!(route.calls(), 2);
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    timeout(Duration::from_secs(6), async {
        tokio::select! {
            result=exchange=>result,
            result=tunnel(&proxy,dest)=>{result?;panic!("first tunnel closed early")},
            result=tunnel(&proxy,dest)=>{result?;panic!("second tunnel closed early")},
        }
    })
    .await??;
    host.stop();
    Ok(())
}

struct TlsServer(Child);
impl Drop for TlsServer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn tunnel_rejects_an_untrusted_tls_certificate() -> Result<()> {
    let js = r#"
const {generateKeyPairSync,sign,X509Certificate}=require('node:crypto')
const tls=require('node:tls')
const {publicKey,privateKey}=generateKeyPairSync('ec',{namedCurve:'prime256v1'})
const hex=s=>Buffer.from(s,'hex')
function der(tag,...values){
  const b=Buffer.concat(values),n=b.length
  const len=n<128?[n]:n<256?[129,n]:[130,n>>8,n&255]
  return Buffer.concat([Buffer.from([tag,...len]),b])
}
const seq=(...v)=>der(48,...v)
const algo=hex('300a06082a8648ce3d040302')
const name=seq(der(49,seq(hex('0603550403'),der(12,Buffer.from('localhost')))))
const dates=seq(der(23,Buffer.from('240101000000Z')),der(23,Buffer.from('490101000000Z')))
const san=der(163,seq(seq(hex('0603551d11'),der(4,seq(hex('87047f000001'))))))
const tbs=seq(hex('a003020102020101'),algo,name,dates, name,publicKey.export({type:'spki',format:'der'}),san)
const cert=new X509Certificate(seq(tbs,algo,der(3,Buffer.from([0]),sign('sha256',tbs,privateKey))))
if(!cert.verify(publicKey)||!cert.checkIP('127.0.0.1')) process.exit(2)
const server=tls.createServer({cert:cert.toString(),key:privateKey.export({type:'pkcs8',format:'pem'})},socket=>{socket.destroy();process.exit(3)})
server.on('tlsClientError',error=>process.exit(/unknown ca|certificate unknown|bad certificate/i.test(error.message)?0:4))
server.listen(0,'127.0.0.1',()=>console.log(server.address().port))
setTimeout(()=>process.exit(5),7000)
"#;
    let mut server = TlsServer(
        Command::new("node")
            .args(["-e", js])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut port = String::new();
    BufReader::new(server.0.stdout.take().unwrap()).read_line(&mut port)?;
    let dest = SocketAddr::from(([127, 0, 0, 1], port.trim().parse::<u16>()?));
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let route = Route::register(dest, Some(proxy.local_addr()?), "https");
    let url = format!("wss://{dest}/ws?sig=private-probe");
    let dial = async {
        let error = connect_relay(&url, None)
            .await
            .expect_err("untrusted certificate");
        assert!(!format!("{error} {error:?}").contains("private-probe"));
    };
    let (_, forwarded) = timeout(Duration::from_secs(6), async {
        tokio::join!(dial, tunnel(&proxy, dest))
    })
    .await?;
    if let Err(error) = forwarded
        && !error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
    {
        return Err(error);
    }
    let status = server.0.wait()?;
    assert!(
        status.success(),
        "TLS server did not receive a certificate rejection: {status}"
    );
    assert_eq!(route.calls(), 1);
    Ok(())
}
