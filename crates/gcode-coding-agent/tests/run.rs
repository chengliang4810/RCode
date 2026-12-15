use gcode_agent::{
    delegation::{Mode, Profile},
    Delivery, Inbox,
};
use gcode_ai::{Client, Message, Protocol};
use gcode_coding_agent::{Control, Run};
use gcode_progress::Progress;
use gcode_sessions::{history::history, Session};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
};

fn request(listener: &TcpListener) -> (std::net::TcpStream, Value) {
    let (socket, _) = listener.accept().unwrap();
    socket
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&socket);
    let mut size = 0;
    for line in reader.by_ref().lines() {
        let l = line.unwrap().to_ascii_lowercase();
        if l.is_empty() {
            break;
        }
        if let Some(v) = l.strip_prefix("content-length:") {
            size = v.trim().parse().unwrap()
        }
    }
    let mut data = vec![0; size];
    reader.read_exact(&mut data).unwrap();
    let body: Value = serde_json::from_slice(&data).unwrap();
    (socket, body)
}
fn respond(socket: &mut std::net::TcpStream, choice: Value) {
    let payload = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices":[choice],"usage":{"prompt_tokens":100,"completion_tokens":20,"prompt_tokens_details":{"cached_tokens":10},"completion_tokens_details":{"reasoning_tokens":5}}})
    );
    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",payload.len(),payload).unwrap();
}

#[tokio::test]
async fn steering_during_context_preparation_precedes_inference() -> std::io::Result<()> {
    use gcode_coding_agent::{Event, Pending};
    use std::time::Duration;
    for (plan, stop) in [(false, false), (true, false), (false, true)] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let directory =
            std::env::temp_dir().join(format!("gcode-steer-{}", gcode_sessions::new_run_id()?));
        fs::create_dir_all(directory.join(".gcode"))?;
        let script = if cfg!(windows) {
            "Set-Content -LiteralPath hook-started -Value started; while (-not (Test-Path -LiteralPath hook-release)) { Start-Sleep -Milliseconds 20 }; Write-Output CONTEXT_READY"
        } else {
            ": >hook-started; while [ ! -e hook-release ]; do sleep 0.02; done; echo CONTEXT_READY"
        };
        let submitted = if cfg!(windows) {
            "$body = [Console]::In.ReadToEnd(); if ($body.Contains('msg_steer')) { 'CORRECTED' } elseif ($body.Contains('msg_first')) { 'ORIGINAL' } else { 'NEXT_INPUT' }"
        } else {
            "case $(cat) in *msg_steer*) echo CORRECTED;; *msg_first*) echo ORIGINAL;; *) echo NEXT_INPUT;; esac"
        };
        let started = if cfg!(windows) {
            "if (Test-Path starts.txt) { exit 1 }; Set-Content starts.txt yes; echo SESSION_OPENED"
        } else {
            "test ! -e starts.txt || exit 1; touch starts.txt; echo SESSION_OPENED"
        };
        fs::write(
            directory.join(".gcode/hooks.json"),
            json!({"hooks":[
                {"name":"gate","events":["context"],"command":script,"timeout":"15s"},
                {"name":"submitted","events":["submitted"],"command":submitted},
                {"name":"initial","events":["start"],"command":started}
            ]})
            .to_string(),
        )?;
        let context = gcode_context::Catalog::load(&directory, &directory, true)?;
        let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
        let mut session = Session::create(&directory.join("history"), &directory)?;
        let path = session.path().to_owned();
        let profile = Profile {
            model: "local".into(),
            mode: if plan { Mode::Plan } else { Mode::Execute },
            effort: None,
            directory: directory.clone(),
        };
        let mut progress = Progress::default();
        if plan {
            progress.begin_plan()
        }
        let mut control = Control::new(Inbox::new(Delivery::Steer));
        control.initial_id = Some("msg_first".into());
        let run = Run {
            snapshot_root: &directory.join("snapshots"),
            mcp: &mut [],
            context: &context,
            pricing: None,
            client: &client,
            session: &mut session,
            profile: &profile,
            system: "test".into(),
            max_output: 200,
            context_window: 200_000,
            control: &control,
            progress: &mut progress,
        };
        let user = |id: &str| Message::User {
            text: id.into(),
            images: vec![],
        };
        let pending = |id: &str| Pending {
            id: id.into(),
            input: Some(user(id)),
            goal: None,
            payload: Value::Null,
            source: None,
        };
        if plan {
            control
                .inbox
                .lock()
                .unwrap()
                .pending
                .enqueue(pending("msg_steer"), Some(Delivery::Steer));
        }
        let mut events = Vec::new();
        let send = run.send(user("msg_first"), |event| match event {
            Event::Delivered(id) => events.push(id),
            Event::Inference(_) => events.push("model".to_owned()),
            Event::HookError(err) if !stop || !err.contains("cancelled") => panic!("{err}"),
            _ => {}
        });
        let gate = async {
            while !directory.join("hook-started").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            {
                let mut queue = control.inbox.lock().unwrap();
                assert!(queue.accepting);
                queue
                    .pending
                    .enqueue(pending("msg_queued"), Some(Delivery::FollowUp));
                if !plan {
                    queue
                        .pending
                        .enqueue(pending("msg_steer"), Some(Delivery::Steer));
                }
                if !stop {
                    queue
                        .pending
                        .enqueue(pending("msg_second"), Some(Delivery::Steer));
                }
            }
            if stop {
                control.stop();
            } else {
                gcode_context::MemoryStore::open(&directory, &directory)
                    .unwrap()
                    .save(gcode_context::MemoryScope::Project, None, "UPDATED_MEMORY")
                    .unwrap();
            }
            fs::write(directory.join("hook-release"), "go").unwrap();
        };
        let worker = (!stop).then(move || {
            std::thread::spawn(move || {
                let mut requests = Vec::new();
                loop {
                    let (mut socket, body) = request(&listener);
                    respond(
                        &mut socket,
                        json!({"index":0,"delta":{"content":"finished"},"finish_reason":"stop"}),
                    );
                    let last = body["messages"].to_string().contains("msg_queued");
                    requests.push(body);
                    if last {
                        return requests;
                    }
                }
            })
        });
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(25), async { tokio::join!(send, gate) })
                .await
                .unwrap();
        if let Some(worker) = worker {
            assert_eq!(result?, "finished");
            let requests = worker.join().unwrap();
            assert_eq!(requests.len(), 3);
            let first = requests[0]["messages"].to_string();
            for mark in [
                "CONTEXT_READY",
                "SESSION_OPENED",
                "ORIGINAL",
                "CORRECTED",
                "UPDATED_MEMORY",
            ] {
                assert_eq!(first.matches(mark).count(), 1, "{mark}");
            }
            for next in &requests[1..] {
                let system = next["messages"][0]["content"].as_str().unwrap();
                assert!(system.contains("NEXT_INPUT"));
                assert!(!system.contains("SESSION_OPENED"));
                assert!(!system.contains("CORRECTED"));
            }
            assert!(!first.contains("msg_second"));
            assert!(requests[1]["messages"].to_string().contains("msg_second"));
            assert!(!requests[1]["messages"].to_string().contains("msg_queued"));
            assert_eq!(first.matches("msg_first").count(), 1);
            assert_eq!(first.matches("msg_steer").count(), 1);
            assert!(!first.contains("msg_queued"));
            assert_eq!(
                events,
                [
                    "msg_first",
                    "msg_steer",
                    "model",
                    "msg_second",
                    "model",
                    "msg_queued",
                    "model"
                ]
            );
            if plan {
                for body in requests {
                    assert!(!body["tools"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|t| matches!(t["function"]["name"].as_str(), Some("write" | "edit"))));
                }
            }
        } else {
            assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
            assert_eq!(events, ["msg_first"]);
            assert_eq!(control.inbox.lock().unwrap().pending.pending().count(), 2);
        }
        drop(session);
        let reopened = Session::open(&path)?;
        for id in ["msg_first", "msg_steer", "msg_second", "msg_queued"] {
            let entries = reopened
                .entries()
                .iter()
                .filter(|e| e.id == id)
                .collect::<Vec<_>>();
            assert_eq!(entries.len(), usize::from(!stop || id == "msg_first"));
            if let Some(entry) = entries.first() {
                let gcode_sessions::Body::Message { message } = &entry.body else {
                    panic!()
                };
                assert_eq!(
                    message["gcodeTurnId"],
                    if matches!(id, "msg_queued" | "msg_second") {
                        id
                    } else {
                        "msg_first"
                    }
                );
            }
        }
        drop(reopened);
        fs::remove_dir_all(directory)?;
    }
    Ok(())
}

#[tokio::test]
async fn interrupted_and_cancelled_streams_record_one_charge_after_restart() -> std::io::Result<()>
{
    use gcode_coding_agent::Event;
    use gcode_sessions::Body;
    for (protocol, cancel, usage) in [
        (Protocol::Anthropic, true, true),
        (Protocol::Chat, false, true),
        (Protocol::Chat, false, false),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let directory =
            std::env::temp_dir().join(format!("gcode-bill-{}-{}", std::process::id(), addr.port()));
        fs::create_dir(&directory)?;
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = request(&listener);
            let mut frame = String::new();
            if cancel {
                let start = json!({"type":"message_start","message":{"usage":{"input_tokens":15,
                    "output_tokens":1,"cache_read_input_tokens":7,"cache_creation_input_tokens":6,
                    "cache_creation":{"ephemeral_1h_input_tokens":4,"ephemeral_5m_input_tokens":2}}}});
                let text = json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"partial"}});
                frame.push_str(&format!("data: {start}\n\ndata: {text}\n\n"));
            } else {
                let text = json!({"choices":[{"index":0,"delta":{"content":"partial"}}]});
                frame.push_str(&format!("data: {text}\n\n"));
                if usage {
                    frame.push_str("data: {\"usage\":{\"prompt_tokens\":15,\"completion_tokens\":10},\"choices\":[]}\n\n");
                }
            }
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{frame}").unwrap();
            if cancel {
                let mut byte = [0];
                assert!(matches!(socket.read(&mut byte), Ok(0) | Err(_)));
            }
        });
        let client = Client::new(protocol, &format!("http://{addr}"), "").unwrap();
        let mut session = Session::create(&directory.join("history"), &directory)?;
        let path = session.path().to_owned();
        let profile = Profile {
            model: "local".into(),
            mode: Mode::Execute,
            effort: None,
            directory: directory.clone(),
        };
        let control = Control::new(Inbox::new(Delivery::Steer));
        let pricing =
            serde_json::from_value(json!({"input":2,"output":4,"cache_read":1,"cache_write":3}))?;
        let mut seen = Vec::new();
        let run = Run {
            snapshot_root: &directory.join("snapshots"),
            mcp: &mut [],
            context: &gcode_context::Catalog::load(&directory, &directory, false)?,
            pricing: Some(&pricing),
            client: &client,
            session: &mut session,
            profile: &profile,
            system: "test".into(),
            max_output: 200,
            context_window: 200_000,
            control: &control,
            progress: &mut Progress::default(),
        };
        let err = run
            .send(
                Message::User {
                    text: "test".into(),
                    images: vec![],
                },
                |e| match e {
                    Event::Stream(_) if cancel => control.stop(),
                    Event::Usage(u, cost) => seen.push((u, cost)),
                    _ => (),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind() == std::io::ErrorKind::Interrupted, cancel);
        worker.join().unwrap();
        assert_eq!(seen.len(), 1);
        let (u, cost) = &seen[0];
        assert_eq!(u.input, usage.then_some(15));
        if cancel {
            assert_eq!(
                (u.cache_read, u.cache_write, u.cache_write_1h),
                (Some(7), Some(6), Some(4))
            );
        }
        if usage && !cancel {
            assert_eq!(u.output, Some(10));
            assert_eq!(*cost, Some(70.0 / 1_000_000.0));
        } else {
            assert_eq!(u.output, None);
            assert_eq!(*cost, None);
        }
        drop(session);
        let stored = Session::open(&path)?;
        let charges = stored
            .entries()
            .iter()
            .filter_map(|e| match &e.body {
                Body::Custom { custom_type, data } if custom_type == "gcode.usage" => Some(data),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(charges.len(), 1);
        assert_eq!(charges[0]["usage"], json!(u));
        assert_eq!(charges[0]["usd"], json!(cost));
        drop(stored);
        fs::remove_dir_all(directory)?;
    }
    Ok(())
}
fn serve(listener: TcpListener, plan: bool) {
    for step in 0..2 {
        let (mut socket, body) = request(&listener);
        assert!(body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("PROJECT_RULE"));
        let advertised = body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["function"]["name"] == "write");
        assert_ne!(advertised, plan);
        let choice = if step == 0 {
            json!({"index":0,"delta":{"tool_calls":[{"index":0,"id":"write1","type":"function","function":{"name":"write","arguments":json!({"path":"test.txt","content":"文件"}).to_string()}}]},"finish_reason":"tool_calls"})
        } else {
            let last = body["messages"].as_array().unwrap().last().unwrap();
            assert_eq!(last["tool_call_id"], "write1");
            assert_eq!(
                last["content"].as_str().unwrap().contains("unavailable"),
                plan
            );
            json!({"index":0,"delta":{"content":"finished"},"finish_reason":"stop"})
        };
        respond(&mut socket, choice);
    }
}

#[tokio::test]
async fn writing_and_plan_rejection_survive_restart() -> std::io::Result<()> {
    for plan in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let directory =
            std::env::temp_dir().join(format!("gcode-run-{}-{}", std::process::id(), addr.port()));
        fs::create_dir(&directory)?;
        let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
        let worker = std::thread::spawn(move || serve(listener, plan));
        let mut session = Session::create(&directory.join("history"), &directory)?;
        let path = session.path().to_owned();
        let profile = Profile {
            model: "local".into(),
            mode: Mode::Execute,
            effort: None,
            directory: directory.clone(),
        };
        let mut progress = Progress::default();
        if plan {
            progress.begin_plan()
        }
        let control = Control::new(Inbox::new(Delivery::Steer));
        fs::write(directory.join("AGENTS.md"), "PROJECT_RULE")?;
        let context = gcode_context::Catalog::load(&directory, &directory, false)?;
        let pricing =
            serde_json::from_value(json!({"input":2,"output":4,"reasoning":6,"cache_read":1}))?;
        let run = Run {
            snapshot_root: &directory.join("snapshots"),
            mcp: &mut [],
            context: &context,
            pricing: Some(&pricing),
            client: &client,
            session: &mut session,
            profile: &profile,
            system: "test".into(),
            max_output: 200,
            context_window: 200_000,
            control: &control,
            progress: &mut progress,
        };
        let text = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            run.send(
                Message::User {
                    text: "test".into(),
                    images: vec![],
                },
                |_| {},
            ),
        )
        .await??;
        assert_eq!(text, "finished");
        worker.join().unwrap();
        drop(session);
        let mut restored = Session::open(&path)?;
        assert_eq!(history(&restored)?.len(), 4);
        assert!(
            (gcode_coding_agent::billing::branch_cost_usd(&restored).unwrap() - 0.00056).abs()
                < 1e-10
        );
        assert_eq!(Run::restore_progress(&restored)?, progress);
        let id = restored.entries()[0].id.clone();
        fs::remove_file(directory.join("AGENTS.md"))?;
        if plan {
            assert!(!directory.join("test.txt").exists())
        } else {
            assert_eq!(fs::read_to_string(directory.join("test.txt"))?, "文件");
            let changes = gcode_tools::TurnChanges::open(&directory.join("snapshots"), &id)?;
            let leaf = restored.leaf().unwrap().id.clone();
            restored.revert_to(&id)?;
            assert_eq!(fs::read_to_string(directory.join("test.txt"))?, "文件");
            restored.switch_to(Some(&leaf))?;
            changes.undo()?;
            assert!(!directory.join("test.txt").exists());
            assert_eq!(history(&restored)?.len(), 4);
        }
        let projected = gcode_sessions::projection::messages(&restored)?;
        let times: Vec<_> = projected.iter().filter(|row| row["type"] == "assistant")
            .map(|row| &row["time"]).collect();
        assert!(!times.is_empty());
        for time in times {
            assert!(time["firstTokenMs"].as_u64().unwrap() <= time["requestMs"].as_u64().unwrap());
        }
        drop(restored);
        fs::remove_dir_all(directory.join("snapshots"))?;
        fs::remove_dir_all(directory.join("history"))?;
        fs::remove_dir(directory)?;
    }
    Ok(())
}

#[tokio::test]
async fn confirmed_plan_restores_tools_and_refreshes_remaining_steps() -> std::io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let directory =
        std::env::temp_dir().join(format!("gcode-plan-{}-{}", std::process::id(), addr.port()));
    fs::create_dir(&directory)?;
    let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
    let worker = std::thread::spawn(move || {
        let mut requests = vec![];
        let call = |index: usize, id: &str, name: &str, args: Value| json!({"index":index,"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}});
        let write = json!({"path":"plan.txt","content":"before"});
        let edit = json!({"path":"plan.txt","edits":[{"oldText":"before","newText":"after"}]});
        for delta in [
            json!({"tool_calls":[call(0,"blocked_write","write",write.clone()),call(1,"blocked_edit","edit",edit.clone())]}),
            json!({"content":"Plan:\n1. Initialize plan.txt\n2. Edit the file"}),
            json!({"tool_calls":[call(0,"write","write",write)]}),
            json!({"content":"[DONE:1]","tool_calls":[call(0,"edit","edit",edit)]}),
            json!({"content":"[DONE:2]","tool_calls":[call(0,"read","read",json!({"path":"plan.txt"}))]}),
            json!({"content":"Verified"}),
        ] {
            let (mut socket, body) = request(&listener);
            requests.push(body);
            let finish = if delta["tool_calls"].is_array() {
                "tool_calls"
            } else {
                "stop"
            };
            let choice = json!({"index":0,"delta":delta,"finish_reason":finish});
            respond(&mut socket, choice);
        }
        requests
    });
    let file = directory.join("plan.txt");
    let mut session = Session::create(&directory.join("history"), &directory)?;
    let path = session.path().to_owned();
    let context = gcode_context::Catalog::load(&directory, &directory, false)?;
    let control = Control::new(Inbox::new(Delivery::Steer));
    for (mode, input) in [(Mode::Plan, "/plan"), (Mode::Execute, "/plan confirm")] {
        let mut progress = Run::restore_progress(&session)?;
        if mode == Mode::Plan {
            assert!(progress.confirm_plan().is_err());
            progress.begin_plan();
        } else {
            assert_eq!(progress.steps().len(), 2);
            progress.confirm_plan().unwrap();
        }
        let profile = Profile {
            model: "local".into(),
            mode,
            effort: None,
            directory: directory.clone(),
        };
        let run = Run {
            snapshot_root: &directory.join("snapshots"),
            mcp: &mut [],
            context: &context,
            pricing: None,
            client: &client,
            session: &mut session,
            profile: &profile,
            system: String::new(),
            max_output: 512,
            context_window: 200_000,
            control: &control,
            progress: &mut progress,
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            run.send(
                Message::User {
                    text: input.to_owned(),
                    images: vec![],
                },
                |_| {},
            ),
        )
        .await??;
        drop(session);
        session = Session::open(&path)?;
        assert_eq!(Run::restore_progress(&session)?, progress);
        if mode == Mode::Plan {
            assert!(!file.exists());
        } else {
            assert_eq!(fs::read_to_string(&file)?, "after");
            assert_eq!(progress.mode(), gcode_progress::PlanMode::Normal);
            assert!(progress.steps().iter().all(|s| s.completed));
        }
    }
    drop(session);
    let requests = worker.join().unwrap();
    fs::remove_dir_all(&directory)?;
    for (index, request) in requests.iter().enumerate() {
        let has = |name: &str| {
            request["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["function"]["name"] == name)
        };
        assert!(has("bash"));
        assert_eq!(has("write"), index >= 2);
        assert_eq!(has("edit"), index >= 2);
    }
    for result in requests[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .take(2)
    {
        assert!(result["content"].as_str().unwrap().contains("unavailable"));
    }
    let system = |i: usize| requests[i]["messages"][0]["content"].as_str().unwrap();
    assert!(system(0).contains("Use only read-only commands"));
    assert!(!system(0).contains("Ask clarifying questions using the question tool"));
    assert!(system(2).contains("EXECUTING PLAN"));
    assert!(system(2).contains("1. Initialize plan.txt"));
    assert!(system(4).contains("2. Edit the file"));
    assert!(!system(4).contains("1. Initialize plan.txt"));
    assert!(!system(5).contains("EXECUTING PLAN"));
    Ok(())
}

#[tokio::test]
async fn plan_instructions_match_parent_child_and_tool_free_requests() -> std::io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let directory = std::env::temp_dir().join(format!(
        "gcode-plan-tools-{}-{}",
        std::process::id(),
        addr.port()
    ));
    fs::create_dir(&directory)?;
    let worker = std::thread::spawn(move || {
        let mut requests = Vec::new();
        let tasks = json!({"tasks":[{"agent":"reader","prompt":"Inspect files"}]});
        for delta in [
            json!({"tool_calls":[{"index":0,"id":"inspect","type":"function","function":{"name":"subagent","arguments":tasks.to_string()}}]}),
            json!({"content":"Inspection complete"}),
            json!({"content":"Plan:\n1. Inspect files"}),
            json!({"content":"Plan:\n1. Review requirements"}),
        ] {
            let (mut socket, body) = request(&listener);
            requests.push(body);
            let finish = if delta["tool_calls"].is_array() {
                "tool_calls"
            } else {
                "stop"
            };
            respond(
                &mut socket,
                json!({"index":0,"delta":delta,"finish_reason":finish}),
            );
        }
        requests
    });
    let context = gcode_context::Catalog::load(&directory, &directory, false)?;
    let profile = Profile {
        directory: directory.clone(),
        mode: Mode::Plan,
        model: "local".into(),
        effort: None,
    };
    for enabled in [true, false] {
        let mut session = Session::create(&directory.join("history"), &directory)?;
        let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "")
            .unwrap()
            .with_tool_call(enabled);
        let mut control = Control::new(Inbox::new(Delivery::Steer));
        control.questions = Some(Default::default());
        control.set_child_context(directory.clone(), false);
        control.set_child_roles(
            vec![("reader".into(), "Inspect files".into())],
            |_, _, name| {
                assert_eq!(name, "reader");
                Ok(gcode_coding_agent::delegate::ChildRole {
                    load_project_agents: false,
                    system: "Inspect files".into(),
                    model: None,
                    steps: None,
                    tools: Some(vec!["read".into()]),
                })
            },
        );
        let mut progress = Progress::default();
        progress.begin_plan();
        let run = Run {
            snapshot_root: &directory.join("snapshots"),
            mcp: &mut [],
            context: &context,
            pricing: None,
            client: &client,
            session: &mut session,
            profile: &profile,
            system: String::new(),
            max_output: 512,
            context_window: 200_000,
            control: &control,
            progress: &mut progress,
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            run.send(
                Message::User {
                    text: "Plan review".into(),
                    images: vec![],
                },
                |_| {},
            ),
        )
        .await??;
        assert_eq!(progress.steps().len(), 1);
        assert_eq!(
            progress.steps()[0].text,
            if enabled {
                "Inspect files"
            } else {
                "Review requirements"
            }
        );
    }
    let requests = worker.join().unwrap();
    fs::remove_dir_all(&directory)?;
    for (index, body) in requests.iter().enumerate() {
        let tools: Vec<_> = body["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        match index {
            1 => assert_eq!(tools, ["read"]),
            3 => assert!(tools.is_empty()),
            _ => assert!(tools.contains(&"bash") && tools.contains(&"question")),
        }
        let system = body["messages"][0]["content"].as_str().unwrap();
        let (_, plan) = system.split_once("[PLAN MODE ACTIVE]").unwrap();
        assert_eq!(
            plan.contains("Use only read-only commands with the bash tool"),
            tools.contains(&"bash")
        );
        assert_eq!(
            plan.contains("Ask clarifying questions using the question tool"),
            tools.contains(&"question")
        );
        assert_eq!(plan.contains("Restrictions:"), !tools.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn independent_files_stage_together_while_alias_edits_wait_for_their_predecessor(
) -> std::io::Result<()> {
    use std::time::{Duration, Instant};
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let directory =
        std::env::temp_dir().join(format!("gcode-batch-{}", gcode_sessions::new_run_id()?));
    let left = directory.join("left");
    let right = directory.join("right");
    fs::create_dir_all(&left)?;
    fs::create_dir(&right)?;
    fs::write(left.join("note.txt"), "before")?;
    let alias = directory.join("alias");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&left, &alias)?;
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_dir(&left, &alias) {
        if error.raw_os_error() != Some(1314) {
            return Err(error);
        }
        let status = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg("New-Item -ItemType Junction -Path $env:GCODE_TEST_LINK -Target $env:GCODE_TEST_SOURCE -ErrorAction Stop | Out-Null")
            .env("GCODE_TEST_LINK", &alias)
            .env("GCODE_TEST_SOURCE", &left)
            .status()?;
        assert!(status.success());
    }
    assert_eq!(alias.canonicalize()?, left.canonicalize()?);
    let alternate = "alias/note.txt";
    let target = if cfg!(windows) {
        "LEFT/NOTE.TXT"
    } else {
        "./left/note.txt"
    };
    for path in [target, alternate, "left/../left/note.txt"] {
        assert_eq!(
            gcode_tools::mutation_key(&directory, "edit", path)?,
            gcode_tools::mutation_key(&directory, "write", "left/note.txt")?
        );
    }
    assert_eq!(
        gcode_tools::mutation_key(&directory, "write", "alias/new/文件")?,
        gcode_tools::mutation_key(&directory, "write", "left/new/文件")?
    );
    let root = directory.join("snapshots");
    let snapshots = root.clone();
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = request(&listener);
        let journal = fs::read_dir(&snapshots)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(journal.join("lock"))
            .unwrap();
        lock.lock().unwrap();
        let tool = |index: usize, name: &str, args: Value| json!({"index":index,"id":format!("call{index}"),"type":"function","function":{"name":name,"arguments":args.to_string()}});
        let mut calls = vec![tool(
            0,
            "write",
            json!({"path":"left/note.txt","content":"line0"}),
        )];
        for index in 1..=17 {
            calls.push(tool(index,"edit",json!({"path":if index%2==0 { alternate } else { target },"edits":[{"oldText":format!("line{}",index-1),"newText":format!("line{index}")}]})));
        }
        calls.push(tool(
            18,
            "write",
            json!({"path":"right/new.txt","content":"文件"}),
        ));
        respond(
            &mut socket,
            json!({"index":0,"delta":{"tool_calls":calls},"finish_reason":"tool_calls"}),
        );
        let staged = |dir: &std::path::Path| {
            fs::read_dir(dir)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|f| f.file_name().to_string_lossy().starts_with(".gcode-"))
                .count()
        };
        // Holding the real undo lock keeps both prepared files observable before publication.
        let start = Instant::now();
        while (staged(&left) == 0 || staged(&right) == 0)
            && start.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        let observed = (
            staged(&left),
            staged(&right),
            fs::read_to_string(left.join("note.txt")).unwrap(),
            right.join("new.txt").exists(),
        );
        drop(lock);
        let (mut socket, req) = request(&listener);
        respond(
            &mut socket,
            json!({"index":0,"delta":{"content":"finished"},"finish_reason":"stop"}),
        );
        (observed, req)
    });
    let client = Client::new(Protocol::Chat, &format!("http://{addr}"), "").unwrap();
    let mut session = Session::create(&directory.join("history"), &directory)?;
    let profile = Profile {
        model: "local".into(),
        mode: Mode::Execute,
        effort: None,
        directory: directory.clone(),
    };
    let context = gcode_context::Catalog::load(&directory, &directory, false)?;
    let control = Control::new(Inbox::new(Delivery::Steer));
    let run = Run {
        snapshot_root: &root,
        mcp: &mut [],
        context: &context,
        pricing: None,
        client: &client,
        session: &mut session,
        profile: &profile,
        system: String::new(),
        max_output: 4096,
        context_window: 200_000,
        control: &control,
        progress: &mut Progress::default(),
    };
    let mut completed = vec![];
    let answer = tokio::time::timeout(
        Duration::from_secs(25),
        run.send(
            Message::User {
                text: "edit files".into(),
                images: vec![],
            },
            |event| {
                if let gcode_coding_agent::Event::ToolFinished(Message::ToolResult {
                    id,
                    is_error,
                    content,
                    ..
                }) = event
                {
                    assert!(!is_error, "{id} {content}");
                    completed.push(id);
                }
            },
        ),
    )
    .await??;
    let (observed, req) = worker.join().unwrap();
    assert_eq!(answer, "finished");
    assert_eq!(observed, (1, 1, "before".to_owned(), false));
    let expected: Vec<_> = (0..19).map(|i| format!("call{i}")).collect();
    completed.retain(|id| id != "call18");
    assert_eq!(completed, expected[..18]);
    let returned: Vec<_> = req["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["tool_call_id"].as_str())
        .collect();
    assert_eq!(returned, expected);
    assert_eq!(
        fs::read_to_string(directory.join("left/note.txt"))?,
        "line17"
    );
    assert_eq!(fs::read_to_string(directory.join("right/new.txt"))?, "文件");
    let id = session.entries()[0].id.clone();
    let changes = gcode_tools::TurnChanges::open(&root, &id)?;
    assert_eq!(changes.undo()?.len(), 2);
    assert_eq!(
        fs::read_to_string(directory.join("left/note.txt"))?,
        "before"
    );
    assert!(!directory.join("right/new.txt").exists());
    drop(session);
    #[cfg(windows)]
    fs::remove_dir(&alias)?;
    #[cfg(unix)]
    fs::remove_file(&alias)?;
    assert_eq!(
        fs::read_to_string(directory.join("left/note.txt"))?,
        "before"
    );
    fs::remove_dir_all(directory)?;
    Ok(())
}
