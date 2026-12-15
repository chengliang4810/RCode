use gcode_agent::{
    delegation::{Mode, Profile},
    Delivery, Inbox,
};
use gcode_ai::{Client, Message, Protocol};
use gcode_coding_agent::{
    group::{Discussion, Speaker},
    Control, Event, Run,
};
use gcode_progress::Progress;
use gcode_sessions::{Body, Session};
use serde_json::json;
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Copy)]
enum End {
    Cancel,
    Disconnect,
    Truncated,
    Complete,
    Rejected,
}

fn serve(listener: TcpListener, control: Arc<Control>, end: End) -> io::Result<()> {
    let (mut socket, _) = listener.accept()?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(&socket);
    let mut size = 0;
    for line in reader.by_ref().lines() {
        let line = line?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(count) = line.strip_prefix("content-length:") {
            size = count.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body)?;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body)?["model"],
        "member"
    );
    if matches!(end, End::Rejected) {
        return write!(
            socket,
            "HTTP/1.1 400 Bad Request\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
    }
    let finish = match end {
        End::Truncated => Some("length"),
        End::Complete => Some("stop"),
        _ => None,
    };
    let data = json!({"choices":[{"delta":{"content":"answer"},"finish_reason":finish}],
        "usage":{"prompt_tokens":70,"completion_tokens":10,"prompt_tokens_details":{"cached_tokens":20}}});
    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {data}\n\n")?;
    if finish.is_some() {
        write!(socket, "data: [DONE]\n\n")?;
    } else if matches!(end, End::Cancel) {
        // Keep the request open and drive the reader past the usage frame before stopping.
        let padding = format!(":{}\n\n", " ".repeat(8192));
        for _ in 0..512 {
            socket.write_all(padding.as_bytes())?;
        }
        control.stop();
        let _ = socket.read(&mut [0]);
    }
    Ok(())
}

async fn check(end: End) -> io::Result<()> {
    let dir = std::env::temp_dir().join(gcode_sessions::new_run_id()?);
    fs::create_dir(&dir)?;
    let mut session = Session::create(&dir.join("history"), &dir)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let client = Client::new(
        Protocol::Chat,
        &format!("http://{}", listener.local_addr()?),
        "",
    )
    .unwrap();
    let mut control = Control::new(Inbox::new(Delivery::Steer));
    control.discussion = Some(Discussion {
        speakers: vec![Speaker {
            id: "peer".into(),
            name: "Reader".into(),
            role: "review".into(),
            client: client.clone(),
            model: "member".into(),
            pricing: Some(serde_json::from_value(
                json!({"input":2,"output":4,"cache_read":1}),
            )?),
            max_output: 200,
            effort: None,
        }],
        lead: None,
        lead_id: String::new(),
        role: String::new(),
        roster: "Reader".into(),
        topic: "review".into(),
    });
    let control = Arc::new(control);
    let peer = control.clone();
    let server = std::thread::spawn(move || serve(listener, peer, end));
    let mut charges = vec![];
    let run = Run {
        snapshot_root: &dir.join("snapshots"),
        mcp: &mut [],
        client: &client,
        session: &mut session,
        profile: &Profile {
            model: "leader".into(),
            mode: Mode::Execute,
            effort: None,
            directory: dir.clone(),
        },
        system: String::new(),
        context: &gcode_context::Catalog::load(&dir, &dir, true)?,
        pricing: None,
        max_output: 200,
        context_window: 200_000,
        control: &control,
        progress: &mut Progress::default(),
    };
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        run.send(
            Message::User {
                text: "review".into(),
                images: vec![],
            },
            |event| {
                if let Event::Usage(usage, cost) = event {
                    charges.push((usage, cost));
                }
            },
        ),
    )
    .await
    .unwrap();
    server.join().unwrap()?;
    match end {
        End::Cancel => assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted),
        End::Complete => assert!(result?.contains("answer")),
        _ => assert!(result?.contains("未能取得完整回复")),
    }
    let path = session.path().to_owned();
    drop(session);
    let reopened = Session::open(&path)?;
    let rows: Vec<_> = reopened
        .entries()
        .iter()
        .filter_map(|entry| match &entry.body {
            Body::Custom { custom_type, data } if custom_type == "gcode.usage" => Some(data),
            _ => None,
        })
        .collect();
    let expected = usize::from(!matches!(end, End::Rejected));
    assert_eq!(rows.len(), expected);
    assert_eq!(charges.len(), expected);
    if let Some((usage, cost)) = charges.first() {
        assert_eq!(
            (usage.input, usage.cache_read, usage.output),
            (Some(50), Some(20), Some(10))
        );
        assert_eq!(*cost, Some(160.0 / 1_000_000.0));
        assert_eq!(rows[0]["usage"], json!(usage));
        assert_eq!(rows[0]["model"], "member");
        assert_eq!(rows[0]["usd"], json!(cost));
    }
    drop(reopened);
    fs::remove_dir_all(dir)
}

#[tokio::test]
async fn cancelled_group_keeps_received_usage() -> io::Result<()> {
    check(End::Cancel).await
}

#[tokio::test]
async fn interrupted_group_has_no_synthetic_charge() -> io::Result<()> {
    check(End::Disconnect).await?;
    check(End::Rejected).await
}

#[tokio::test]
async fn completed_group_accounts_for_truncated_and_normal_replies() -> io::Result<()> {
    check(End::Truncated).await?;
    check(End::Complete).await
}
