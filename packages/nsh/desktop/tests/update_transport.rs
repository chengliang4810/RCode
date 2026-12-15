#[path = "../src/update_transport.rs"]
mod update_transport;

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

fn request(stream: &mut BufReader<TcpStream>) -> Vec<String> {
    stream
        .lines()
        .map(Result::unwrap)
        .take_while(|v| !v.is_empty())
        .collect()
}

fn exchange(
    listener: TcpListener,
    proxy: bool,
    replies: Vec<(&'static str, u64, &'static str)>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for (path, offset, reply) in replies {
            let (socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut stream = BufReader::new(socket);
            if proxy {
                assert_eq!(
                    request(&mut stream)[0],
                    "CONNECT updates.invalid:8080 HTTP/1.1"
                );
                stream
                    .get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\n\r\n")
                    .unwrap();
            }
            let lines = request(&mut stream);
            assert_eq!(lines[0], format!("GET {path} HTTP/1.1"));
            assert!(
                lines
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case("Accept-Encoding: identity"))
            );
            assert!(
                lines
                    .iter()
                    .all(|s| !s.to_ascii_lowercase().contains("authorization:"))
            );
            if offset > 0 {
                assert!(
                    lines
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(&format!("Range: bytes={offset}-")))
                );
            }
            write!(stream.get_mut(), "HTTP/1.1 {reply}").unwrap();
        }
    })
}

#[test]
fn registered_updater_uses_proxy_honors_sink_and_resumes_at_verified_offsets() {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    let local_url = format!("http://{}/latest.json", local.local_addr().unwrap());
    gcode_network::configure(
        Some(format!("http://{}", proxy.local_addr().unwrap())),
        None,
        String::new(),
    );
    update_transport::register();
    let get = nsh_core::runtime::updater_transport().unwrap();
    let direct = exchange(
        local,
        false,
        vec![("/latest.json", 0, "200 OK\r\nContent-Length: 2\r\n\r\n{}")],
    );
    let upstream = exchange(
        proxy,
        true,
        vec![
            ("/latest.json", 0, "200 OK\r\nContent-Length: 2\r\n\r\n{}"),
            (
                "/archive",
                3,
                "307 Temporary Redirect\r\nLocation: /next\r\nContent-Length: 0\r\n\r\n",
            ),
            (
                "/next",
                3,
                "206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\n\r\ndef",
            ),
            ("/full", 3, "200 OK\r\nContent-Length: 6\r\n\r\nabcdef"),
            (
                "/wrong",
                3,
                "206 Partial Content\r\nContent-Range: bytes 2-4/6\r\nContent-Length: 3\r\n\r\ncde",
            ),
            (
                "/end",
                6,
                "416 Range Not Satisfiable\r\nContent-Length: 0\r\n\r\n",
            ),
            ("/partial", 0, "200 OK\r\nContent-Length: 20\r\n\r\nshort"),
            ("/cancel", 0, "200 OK\r\nContent-Length: 5\r\n\r\nhello"),
            (
                "/limit",
                0,
                "429 Too Many Requests\r\nContent-Length: 0\r\n\r\n",
            ),
            (
                "/unsafe",
                0,
                "302 Found\r\nLocation: http://private.invalid/private\r\nContent-Length: 0\r\n\r\n",
            ),
        ],
    );
    let base = "http://updates.invalid:8080";
    for (url, offset, start, value) in [
        (local_url, 0, 0, "{}"),
        (format!("{base}/latest.json"), 0, 0, "{}"),
        (format!("{base}/archive"), 3, 3, "def"),
        (format!("{base}/full"), 3, 0, "abcdef"),
        (format!("{base}/wrong"), 3, 0, ""),
        (format!("{base}/end"), 6, 0, ""),
    ] {
        let mut received = Vec::new();
        get(&url, offset, &mut |at, bytes, total| {
            assert_eq!(at, start + received.len() as u64);
            assert_eq!(total, Some(start + value.len() as u64));
            received.extend_from_slice(bytes);
            Ok(())
        })
        .unwrap();
        assert_eq!(received, value.as_bytes());
    }
    assert!(get(&format!("{base}/partial"), 0, &mut |_, _, _| Ok(())).is_err());
    assert_eq!(
        get(&format!("{base}/cancel"), 0, &mut |_, _, _| Err(
            "cancelled".into()
        ))
        .unwrap_err(),
        "cancelled"
    );
    assert_eq!(
        get(&format!("{base}/limit"), 0, &mut |_, _, _| panic!()).unwrap_err(),
        "HTTP 429"
    );
    assert!(get(&format!("{base}/unsafe"), 0, &mut |_, _, _| panic!()).is_err());
    direct.join().unwrap();
    upstream.join().unwrap();
}

#[test]
fn first_byte_deadline_does_not_limit_later_chunks_or_deliver_late_data() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/asset", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        for first in [true, false] {
            let (socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket);
            assert_eq!(request(&mut reader)[0], "GET /asset HTTP/1.1");
            let socket = reader.get_mut();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n")
                .unwrap();
            if first {
                socket.write_all(b"a").unwrap();
            }
            thread::sleep(Duration::from_millis(900));
            if first {
                socket.write_all(b"b").unwrap();
            } else {
                let _ = socket.write_all(b"ab");
            }
        }
    });
    let timeout = Some(Duration::from_millis(500));
    let mut data = Vec::new();
    update_transport::fetch(
        &origin,
        0,
        &mut |at, bytes, total| {
            assert_eq!(at, data.len() as u64);
            assert_eq!(total, Some(2));
            data.extend_from_slice(bytes);
            Ok(())
        },
        timeout,
    )
    .unwrap();
    assert_eq!(data, b"ab");
    assert_eq!(
        update_transport::fetch(&origin, 0, &mut |_, _, _| panic!("late sink"), timeout)
            .unwrap_err(),
        "update timed out"
    );
    server.join().unwrap();
}
