#[path = "../src/runtime_http.rs"]
mod runtime_http;

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::thread;
use std::time::Duration;

fn request(reader: &mut BufReader<TcpStream>) -> String {
    let mut lines = reader.lines().map(Result::unwrap);
    let first = lines.next().unwrap();
    assert!(lines.any(|line| line.is_empty()));
    first
}

fn serve(listener: TcpListener, via_proxy: bool) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for path in ["/health", "/events"] {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(socket);
            if via_proxy {
                assert_eq!(
                    request(&mut reader),
                    "CONNECT external.invalid:8080 HTTP/1.1"
                );
                reader
                    .get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\n\r\n")
                    .unwrap();
            }
            assert_eq!(request(&mut reader), format!("GET {path} HTTP/1.1"));
            let body = if via_proxy { "proxy" } else { "direct" };
            write!(
                reader.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    })
}

#[test]
fn http_and_sse_route_local_and_external_requests() {
    let Ok(proxy) = std::env::var("GCODE_TEST_RUNTIME_PROXY") else {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = serve(listener, true);
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "http_and_sse_route_local_and_external_requests"])
            .env("GCODE_TEST_RUNTIME_PROXY", &address)
            .env("ALL_PROXY", &address)
            .env("HTTP_PROXY", &address)
            .env("NO_PROXY", "")
            .env_remove("no_proxy")
            .status()
            .unwrap();
        assert!(status.success());
        server.join().unwrap();
        return;
    };
    assert!(proxy.starts_with("http://127.0.0.1:"));
    gcode_network::configure(Some(proxy), None, String::new());
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = origin.local_addr().unwrap().port();
    let server = serve(origin, false);
    for (pool, path, host) in [
        (&runtime_http::HTTP, "/health", "127.0.0.1"),
        (&runtime_http::SSE, "/events", "localhost"),
    ] {
        for (target, expected) in [
            (format!("http://{host}:{port}{path}"), "direct"),
            (format!("http://external.invalid:8080{path}"), "proxy"),
        ] {
            let mut response = pool.agent(&target).unwrap().get(&target).call().unwrap();
            assert_eq!(response.body_mut().read_to_string().unwrap(), expected);
        }
    }
    server.join().unwrap();
}
