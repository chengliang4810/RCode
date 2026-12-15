use gcode_agent::{
    delegation::{Mode, Profile, State},
    Delivery, Inbox,
};
use gcode_ai::{Client, Message, Protocol, ToolCall};
use gcode_coding_agent::{
    delegate::{self, Parent},
    Control, Event, Run,
};
use gcode_context::Catalog;
use gcode_progress::Progress;
use gcode_sessions::{history::history, Session};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

fn receive(listener: &TcpListener) -> io::Result<(TcpStream, Value)> {
    let (socket, _) = listener.accept()?;
    socket.set_read_timeout(Some(Duration::from_secs(4)))?;
    let mut reader = BufReader::new(&socket);
    let mut size = 0;
    for line in reader.by_ref().lines() {
        let line = line?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(length) = line.strip_prefix("content-length:") {
            size = length.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body)?;
    Ok((socket, serde_json::from_slice(&body)?))
}

fn respond(mut socket: TcpStream, delta: Value) -> io::Result<()> {
    let reason = if delta.get("tool_calls").is_some() {
        "tool_calls"
    } else {
        "stop"
    };
    let event = json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}],
        "usage":{"prompt_tokens":10,"completion_tokens":5}});
    let body = format!("data: {event}\n\ndata: [DONE]\n\n");
    write!(socket,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{body}",body.len())
}

fn delegate_call() -> Value {
    let tasks = json!({"tasks":[{"prompt":"A"},{"prompt":"B","model":"other","effort":"low"}]});
    json!({"tool_calls":[{"index":0,"id":"parallel","type":"function","function":{"name":"subagent","arguments":tasks.to_string()}}]})
}

fn advertised(payload: &Value, name: &str) -> bool {
    payload["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|tool| tool["function"]["name"] == name)
}

#[tokio::test]
async fn parent_cancels_an_inflight_provider_request_and_prevents_queued_network_work(
) -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let (started, ready) = tokio::sync::oneshot::channel();
    let thread = std::thread::spawn(move || -> io::Result<()> {
        let (mut socket, _) = receive(&listener)?;
        started.send(()).unwrap();
        let mut byte = [0u8; 1];
        match socket.read(&mut byte) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            other => panic!("connection did not close: {other:?}"),
        }
        listener.set_nonblocking(true)?;
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        Ok(())
    });
    let directory = std::env::temp_dir().join(format!(
        "gcode-inflight-{}-{}",
        std::process::id(),
        addr.port()
    ));
    fs::create_dir(&directory)?;
    let mut session = Session::create(&directory, &directory)?;
    let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
    let profile = Profile {
        directory: directory.clone(),
        model: "parent".into(),
        effort: None,
        mode: Mode::Execute,
    };
    let mut control = Control::new(Inbox::new(Delivery::Steer));
    control.set_concurrency(std::num::NonZeroUsize::MIN);
    let context = Catalog::default();
    let parent = Parent {
        mcp: &[],
        profile: &profile,
        client: &client,
        control: &control,
        session: &mut session,
        turn: "turn",
        system: "system",
        context: &context,
        pricing: None,
        max_output: 200,
        context_window: 64000,
        snapshot_root: &directory.join("undo"),
        progress: &Progress::default(),
    };
    let call = ToolCall {
        id: "inflight".into(),
        name: "subagent".into(),
        arguments: json!({"tasks":[{"prompt":"a"},{"prompt":"b"}]}),
    };
    let mut stopped = 0;
    let mut observe = |event| {
        if let Event::Child {
            state: State::Stopped,
            ..
        } = event
        {
            stopped += 1;
        }
    };
    let stop = async {
        ready.await.unwrap();
        control.stop();
    };
    let delegated = delegate::execute(parent, call, &mut observe);
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(delegated, stop).0
    })
    .await??;
    assert!(matches!(result, Message::ToolResult { is_error: true, .. }));
    assert_eq!(stopped, 2);
    tokio::task::spawn_blocking(move || thread.join().unwrap()).await??;
    drop(session);
    fs::remove_dir_all(directory)?;
    Ok(())
}

fn serve(listener: TcpListener) -> io::Result<()> {
    let (parent, body) = receive(&listener)?;
    assert!(advertised(&body, "subagent"));
    respond(parent, delegate_call())?;
    let mut children = [receive(&listener)?, receive(&listener)?];
    children.sort_by_key(|(_, body)| body["model"] == "other");
    let [(first, a), (second, b)] = children;
    for body in [&a, &b] {
        assert!(!advertised(body, "subagent"));
        assert!(!advertised(body, "edit"));
        assert!(!advertised(body, "write"));
        assert!(advertised(body, "bash"));
        assert_eq!(body["messages"].as_array().unwrap().len(), 2);
    }
    assert_eq!(a["model"], "parent");
    assert_eq!(a["reasoning_effort"], "high");
    assert_eq!(b["model"], "other");
    assert_eq!(b["reasoning_effort"], "low");
    respond(second, json!({"content":"second"}))?;
    respond(first, delegate_call())?;
    let (retry, body) = receive(&listener)?;
    let result = body["messages"].as_array().unwrap().last().unwrap();
    assert!(result["content"].as_str().unwrap().contains("Recursive"));
    respond(retry, json!({"content":"first"}))?;
    let (parent, body) = receive(&listener)?;
    let result = body["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(result["tool_call_id"], "parallel");
    let ordered: Value = serde_json::from_str(result["content"].as_str().unwrap())?;
    assert_eq!(ordered[0]["text"], "first");
    assert_eq!(ordered[1]["text"], "second");
    respond(parent, json!({"content":"complete"}))
}

#[tokio::test]
async fn multiple_live_connections_independent_histories_and_ordered_results() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let worker = std::thread::spawn(move || serve(listener));
    let directory = std::env::temp_dir().join(format!(
        "gcode-batch-{}-{}",
        std::process::id(),
        addr.port()
    ));
    fs::create_dir(&directory)?;
    let mut session = Session::create(&directory, &directory)?;
    let path = session.path().to_owned();
    let parent_id = session.header().id.clone();
    let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
    let profile = Profile {
        directory: directory.clone(),
        model: "parent".into(),
        effort: Some("high".into()),
        mode: Mode::Execute,
    };
    let mut progress = Progress::default();
    progress.begin_plan();
    let mut calls = 0;
    let control = Control::new(Inbox::new(Delivery::Steer));
    let context = Catalog::default();
    let run = Run {
        snapshot_root: &directory.join("undo"),
        mcp: &mut [],
        client: &client,
        session: &mut session,
        profile: &profile,
        system: "system".into(),
        context: &context,
        pricing: None,
        max_output: 200,
        context_window: 64000,
        control: &control,
        progress: &mut progress,
    };
    let output = tokio::time::timeout(
        Duration::from_secs(8),
        run.send(
            Message::User {
                text: "test".into(),
                images: vec![],
            },
            |event| {
                if let Event::Usage(_, _) = event {
                    calls += 1;
                }
            },
        ),
    )
    .await??;
    assert_eq!(output, "complete");
    worker.join().unwrap()?;
    assert_eq!(calls, 5);
    drop(session);
    let restored = Session::open(&path)?;
    assert_eq!(history(&restored)?.len(), 4);
    drop(restored);
    let mut lengths = Vec::new();
    for child in fs::read_dir(&directory)? {
        let path = child?.path();
        if path.extension().is_none_or(|ext| ext != "jsonl") {
            continue;
        }
        let child = Session::open(&path)?;
        if child.header().id == parent_id {
            continue;
        }
        assert!(fs::read_to_string(&path)?.contains(&format!(r#""parent":"{parent_id}""#)));
        lengths.push(history(&child)?.len());
    }
    lengths.sort();
    assert_eq!(lengths, vec![2, 4]);
    fs::remove_dir_all(directory)?;
    Ok(())
}

#[tokio::test]
async fn cancellation_reaches_running_and_queued_children_before_inference() -> io::Result<()> {
    for all in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let directory = std::env::temp_dir().join(format!(
            "gcode-cancel-{}-{}",
            std::process::id(),
            addr.port()
        ));
        fs::create_dir(&directory)?;
        let mut session = Session::create(&directory, &directory)?;
        let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
        let profile = Profile {
            directory: directory.clone(),
            model: "parent".into(),
            effort: None,
            mode: Mode::Execute,
        };
        let mut control = Control::new(Inbox::new(Delivery::Steer));
        control.set_concurrency(std::num::NonZeroUsize::MIN);
        let context = Catalog::default();
        let parent = Parent {
            mcp: &[],
            profile: &profile,
            client: &client,
            control: &control,
            session: &mut session,
            turn: "turn",
            system: "system",
            context: &context,
            pricing: None,
            max_output: 200,
            context_window: 64000,
            snapshot_root: &directory.join("undo"),
            progress: &Progress::default(),
        };
        let call = ToolCall {
            id: "id".into(),
            name: "subagent".into(),
            arguments: json!({"tasks":[{"prompt":"a"},{"prompt":"b"}]}),
        };
        let mut stopped = 0;
        let result = delegate::execute(parent, call, &mut |event| match event {
            Event::Child {
                state: State::Running,
                id,
                ..
            } => {
                if all {
                    control.stop();
                } else {
                    assert!(control.stop_child(&id));
                }
            }
            Event::Child {
                state: State::Stopped,
                id,
                ..
            } => {
                assert!(control.child_control(&id).is_none(), "{id}");
                assert!(!control.stop_child(&id));
                stopped += 1;
            }
            _ => {}
        })
        .await?;
        assert_eq!(stopped, 2);
        assert_eq!(control.stopped(), all);
        assert!(matches!(result, Message::ToolResult { is_error: true, .. }));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(session);
        fs::remove_dir_all(directory)?;
    }
    Ok(())
}

#[tokio::test]
async fn provider_failure_releases_slot_and_next_batch_can_reuse_control() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let directory = std::env::temp_dir().join(format!(
        "gcode-batches-{}-{}",
        std::process::id(),
        addr.port()
    ));
    fs::create_dir(&directory)?;
    let mut session = Session::create(&directory, &directory)?;
    let profile = Profile {
        directory: directory.clone(),
        model: "parent".into(),
        effort: None,
        mode: Mode::Execute,
    };
    let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
    let mut control = Control::new(Inbox::new(Delivery::Steer));
    control.set_concurrency(std::num::NonZeroUsize::MIN);
    let server = std::thread::spawn(move || -> io::Result<()> {
        for prompt in ["reject", "recover", "again"] {
            let (mut socket, request) = receive(&listener)?;
            assert!(request["messages"].to_string().contains(prompt));
            if prompt == "reject" {
                socket.write_all(
                    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )?;
            } else {
                respond(socket, json!({"content":prompt}))?;
            }
        }
        Ok(())
    });
    for (batch, prompts) in [("a", vec!["reject", "recover"]), ("b", vec!["again"])] {
        let parent = Parent {
            mcp: &[],
            profile: &profile,
            client: &client,
            control: &control,
            session: &mut session,
            turn: "turn",
            system: "system",
            context: &Catalog::default(),
            pricing: None,
            max_output: 200,
            context_window: 64000,
            snapshot_root: &directory.join("undo"),
            progress: &Progress::default(),
        };
        let tasks = prompts
            .iter()
            .map(|prompt| json!({"prompt":prompt}))
            .collect::<Vec<_>>();
        let call = ToolCall {
            id: batch.into(),
            name: "subagent".into(),
            arguments: json!({"tasks":tasks}),
        };
        let mut observe = |event| {
            if let Event::Child {
                id,
                state: State::Failed | State::Completed,
                ..
            } = event
            {
                assert!(control.child_control(&id).is_none());
            }
        };
        let reply = tokio::time::timeout(
            Duration::from_secs(8),
            delegate::execute(parent, call, &mut observe),
        )
        .await??;
        let Message::ToolResult {
            content, is_error, ..
        } = reply
        else {
            panic!("missing batch result")
        };
        assert_eq!(is_error, batch == "a");
        let items: Vec<Value> = serde_json::from_str(&content)?;
        assert_eq!(items.len(), prompts.len());
        for (item, prompt) in items.iter().zip(prompts) {
            if prompt == "reject" {
                assert_eq!(item["status"], "failed");
            } else {
                assert_eq!(item["text"], prompt);
            }
        }
    }
    server.join().unwrap()?;
    drop(session);
    fs::remove_dir_all(directory)
}

#[tokio::test]
async fn default_pool_replaces_only_cancelled_child_and_charges_each_reply_immediately(
) -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let directory = std::env::temp_dir().join(format!(
        "gcode-usage-{}-{}",
        std::process::id(),
        addr.port()
    ));
    fs::create_dir(&directory)?;
    let mut session = Session::create(&directory, &directory)?;
    let path = session.path().to_owned();
    let profile = Profile {
        directory: directory.clone(),
        model: "parent".into(),
        effort: None,
        mode: Mode::Execute,
    };
    let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
    let pricing = serde_json::from_value(json!({"input":2,"output":8})).unwrap();
    let mut control = Control::new(Inbox::new(Delivery::Steer));
    control.set_child_model(
        "review".into(),
        delegate::ChildModel {
            provider: "separate".into(),
            reasoning_levels: None,
            client: client.clone(),
            pricing: Some(serde_json::from_value(json!({"input":4,"output":12})).unwrap()),
            context_window: 64000,
            max_output: 200,
        },
    );
    let parent = Parent {
        mcp: &[],
        profile: &profile,
        client: &client,
        control: &control,
        session: &mut session,
        turn: "turn",
        system: "system",
        context: &Catalog::default(),
        pricing: Some(&pricing),
        max_output: 200,
        context_window: 64000,
        snapshot_root: &directory.join("undo"),
        progress: &Progress::default(),
    };
    let mut tasks = vec![json!({"prompt":"first","model":"review"})];
    tasks.extend((2..=11).map(|i| json!({"prompt":format!("task {i}")})));
    let call = ToolCall {
        id: "batch".into(),
        name: "subagent".into(),
        arguments: json!({"tasks":tasks}),
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let server = std::thread::spawn(move || -> io::Result<()> {
        let mut outstanding = Vec::new();
        let mut first = None;
        for _ in 0..9 {
            let (stream, req) = receive(&listener)?;
            if req["model"] == "review" {
                first = Some(stream);
            } else {
                outstanding.push(stream);
            }
        }
        assert_eq!(outstanding.len(), 8);
        respond(
            first.unwrap(),
            json!({"tool_calls":[{"index":0,"id":"list","type":"function","function":{"name":"ls","arguments":"{}"}}]}),
        )?;
        let (mut stream, req) = receive(&listener)?;
        assert_eq!(req["model"], "review");
        tx.send(()).unwrap();
        let mut byte = [0u8; 1];
        match stream.read(&mut byte) {
            Ok(0) => {}
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
            other => panic!("cancelled request stayed open: {other:?}"),
        }
        let (last, req) = receive(&listener)?;
        assert!(req["messages"].to_string().contains("task 11"));
        outstanding.push(last);
        for stream in outstanding {
            respond(stream, json!({"content":"complete"}))?;
        }
        Ok(())
    });
    let mut active = 0;
    let mut peak = 0;
    let mut billed = 0;
    let mut observe = |event| match event {
        Event::Child {
            state: State::Running,
            ..
        } => {
            active += 1;
            peak = peak.max(active);
        }
        Event::Child {
            state: State::Stopped,
            session_id: None,
            id,
        } => {
            assert_eq!(id, "turn:batch:10");
            assert!(control.child_control(&id).is_none());
        }
        Event::Child {
            state: State::Stopped | State::Completed,
            ..
        } => active -= 1,
        Event::Usage(usage, cost) => {
            assert_eq!((usage.input, usage.output), (Some(10), Some(5)));
            assert!(cost.is_some());
            billed += 1;
        }
        _ => {}
    };
    let cancel = async {
        rx.await.unwrap();
        let ledger = fs::read_to_string(path)?;
        assert!(control.stop_child("turn:batch:10"));
        assert!(control.stop_child("turn:batch:1"));
        Ok::<_, io::Error>(ledger)
    };
    let (reply, during) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(delegate::execute(parent, call, &mut observe), cancel)
    })
    .await?;
    server.join().unwrap()?;
    let Message::ToolResult {
        is_error, content, ..
    } = reply?
    else {
        panic!("missing tool result")
    };
    let items: Vec<Value> = serde_json::from_str(&content)?;
    assert!(is_error);
    assert_eq!(items.len(), 11);
    assert_eq!(items[0]["status"], "stopped");
    assert!(items[1..9].iter().all(|item| item["status"] == "completed"));
    assert_eq!(items[9]["status"], "stopped");
    assert_eq!(items[10]["status"], "completed");
    assert_eq!((peak, active, billed), (9, 0, 10));
    let charges = session
        .entries()
        .iter()
        .filter_map(|e| match &e.body {
            gcode_sessions::Body::Custom { custom_type, data } if custom_type == "gcode.usage" => {
                Some(data)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(charges.len(), 10);
    let total = gcode_coding_agent::billing::branch_cost_usd(&session).unwrap();
    assert!((total - 0.00064).abs() < 1e-12);
    assert_eq!(charges[0]["model"], "review");
    assert_eq!(charges[0]["provider"], "separate");
    assert_eq!(charges[0]["usd"], 0.0001);
    let mut per_child = charges
        .iter()
        .map(|entry| {
            assert_eq!(entry["turn"], "turn");
            (
                entry["childSessionId"].as_str().unwrap(),
                entry["usd"].as_f64().unwrap(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(per_child.len(), 10);
    for entry in fs::read_dir(&directory)? {
        let path = entry?.path();
        if path == session.path() || path.extension().is_none_or(|ext| ext != "jsonl") {
            continue;
        }
        let child = Session::open(&path)?;
        let billed = per_child.remove(child.header().id.as_str()).unwrap();
        assert_eq!(
            gcode_coding_agent::billing::branch_cost_usd(&child),
            Some(billed)
        );
    }
    assert!(per_child.is_empty());
    let during = during?;
    drop(session);
    fs::remove_dir_all(directory)?;
    assert!(
        during.contains("gcode.usage"),
        "parent ledger missed completed child inference while the next request was pending"
    );
    Ok(())
}
