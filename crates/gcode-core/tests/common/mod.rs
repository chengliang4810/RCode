use gcode_ai::{
    settings::{Connection, Credential, Model},
    Protocol,
};
use gcode_catalog::Metadata;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    time::{Duration, Instant},
};

pub struct Project(pub PathBuf);
impl Project {
    pub fn open() -> io::Result<(Self, Application, TcpListener)> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let root = std::env::temp_dir().join(format!(
            "GCode 自动化 {} {}",
            std::process::id(),
            addr.port()
        ));
        fs::create_dir(&root)?;
        let dir = Self(root);
        let app = Application::open(&dir.0)?;
        app.models()?
            .save(
                Connection {
                    id: "connection".into(),
                    name: "local".into(),
                    protocol: Protocol::Chat,
                    base_url: format!("http://{addr}"),
                    models: vec![Model {
                        id: "vendor/model".into(),
                        name: None,
                        tools: Some(true),
                        cleared_limits: vec![],
                        metadata: Metadata {
                            provider: "local".into(),
                            context_window: 65536,
                            max_output: 4096,
                            input_types: vec!["text".into()],
                            reasoning_levels: vec![],
                            pricing: None,
                        },
                    }],
                },
                Credential::Clear,
            )
            .map_err(io::Error::other)?;
        Ok((dir, app, listener))
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn receive(listener: &TcpListener) -> io::Result<(TcpStream, Value)> {
    let (socket, request) = receive_json(listener)?;
    assert_eq!(request["model"], "vendor/model");
    Ok((socket, request))
}

pub fn receive_json(listener: &TcpListener) -> io::Result<(TcpStream, Value)> {
    listener.set_nonblocking(true)?;
    let end = Instant::now() + Duration::from_secs(8);
    let socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => return Err(e),
        }
    };
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(&socket);
    let mut size = 0;
    for line in reader.by_ref().lines() {
        let line = line?.to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(length) = line.strip_prefix("content-length:") {
            size = length.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body)?;
    let request: Value = serde_json::from_slice(&body)?;
    Ok((socket, request))
}

pub fn respond(mut stream: TcpStream, delta: Value) -> io::Result<()> {
    let reason = if delta.get("tool_calls").is_some() {
        "tool_calls"
    } else {
        "stop"
    };
    let event = json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}],"usage":{"prompt_tokens":10,"completion_tokens":5}});
    let body = format!("data: {event}\n\ndata: [DONE]\n\n");
    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
}
