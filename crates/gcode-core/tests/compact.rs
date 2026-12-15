mod common;

use common::{receive, respond, Project};
use gcode_ai::Message;
use gcode_coding_agent::Event;
use gcode_core::Application;
use gcode_sessions::history::{history, record};
use serde_json::{json, Value};
use std::{fs, io, sync::Arc, time::Duration};
use tokio::{
    sync::mpsc,
    time::{sleep, timeout},
};

const EARLY: &str = "original-design-decisions";
const SUMMARY: &str = "Preserve the desktop user's design decisions.";

struct Seed {
    id: String,
    path: std::path::PathBuf,
    early_id: String,
    recent_id: String,
    recent: String,
}

fn seed(project: &Project, app: &Application) -> io::Result<Seed> {
    let mut session = app.sessions.create(&project.0)?;
    let recent = format!("recent-only:{}", "x".repeat(82_001));
    let user = |s: &str| Message::User {
        text: s.into(),
        images: vec![],
    };
    Ok(Seed {
        id: session.header().id.clone(),
        path: session.path().to_owned(),
        early_id: record(&mut session, &user(EARLY))?,
        recent_id: record(&mut session, &user(&recent))?,
        recent,
    })
}

async fn compact(
    app: &Arc<Application>,
    id: &str,
    mode: &str,
) -> io::Result<(Value, mpsc::UnboundedReceiver<Event>)> {
    let (events, rx) = mpsc::unbounded_channel();
    let accepted = app
        .prompt(
            "POST",
            &format!("/api/session/{id}/compact"),
            &json!({"delivery":mode}),
            move |_, event| {
                let _ = events.send(event);
            },
        )
        .await
        .expect("compact endpoint")?;
    assert!(accepted["id"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(accepted["sessionID"], id);
    assert_eq!(accepted["type"], "compaction");
    Ok((accepted, rx))
}

async fn delivery(app: &Arc<Application>, id: &str) -> io::Result<Value> {
    let state = app
        .prompt(
            "GET",
            &format!("/api/sessions/{id}/delivery?directory=workspace"),
            &Value::Null,
            |_, _| {},
        )
        .await
        .expect("delivery endpoint")?;
    assert!(state["compactionRunning"].is_boolean());
    assert!(state["data"].is_array());
    Ok(state)
}

async fn wait_idle(app: &Arc<Application>, id: &str) -> io::Result<()> {
    timeout(Duration::from_secs(5), async {
        loop {
            let state = delivery(app, id).await?;
            if state["compactionRunning"] == false
                && state["data"] == json!([])
                && app.running(id)?.is_none()
            {
                return Ok(());
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await?
}

#[tokio::test]
async fn compacted_history_survives_restart_without_replay() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let Seed {
        id,
        path,
        early_id,
        recent_id,
        recent,
    } = seed(&project, &app)?;

    let (accepted, mut events) = compact(&app, &id, "queue").await?;
    let (listener, stream, request) = tokio::task::spawn_blocking(move || -> io::Result<_> {
        let (stream, request) = receive(&listener)?;
        Ok((listener, stream, request))
    })
    .await??;
    let transcript = request["messages"].to_string();
    assert!(transcript.contains(EARLY));
    assert!(!transcript.contains("recent-only:"));
    assert_eq!(delivery(&app, &id).await?["compactionRunning"], true);
    respond(stream, json!({"content": SUMMARY}))?;
    wait_idle(&app, &id).await?;
    let mut started = false;
    let mut ended = false;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::CompactStarted(input) => {
                assert_eq!(input, accepted["id"]);
                assert!(!started);
                started = true;
            }
            Event::CompactEnded(input, summary) => {
                assert_eq!(input, accepted["id"]);
                assert!(started && !ended);
                assert!(summary.contains(SUMMARY));
                ended = true;
            }
            Event::CompactFailed(_, error) => panic!("unexpected compression failure: {error}"),
            _ => {}
        }
    }
    assert!(ended);
    drop(app);

    let rows = fs::read_to_string(&path)?
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<Result<Vec<_>, _>>()?;
    let users = rows
        .iter()
        .filter(|r| r["message"]["role"] == "user")
        .collect::<Vec<_>>();
    assert_eq!(users.len(), 2);
    assert_eq!(users[0]["id"], early_id);
    assert_eq!(users[1]["id"], recent_id);
    let summaries = rows
        .iter()
        .filter(|r| r["type"] == "compaction")
        .collect::<Vec<_>>();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0]["summary"], SUMMARY);
    assert_eq!(summaries[0]["firstKeptEntryId"], recent_id);

    let app = Arc::new(Application::open(&project.0)?);
    let messages = history(&app.sessions.resume(&id)?)?;
    assert!(
        matches!(messages.as_slice(), [Message::User{text: summary,..}, Message::User{text: tail,..}] if summary.contains(SUMMARY) && !summary.contains(EARLY) && tail == &recent)
    );
    let before = fs::read(&path)?;
    let (repeated, mut events) = compact(&app, &id, "queue").await?;
    timeout(Duration::from_secs(4), async {
        loop {
            if let Event::CompactFailed(input, error) =
                events.recv().await.expect("missing compression failure")
            {
                assert_eq!(input, repeated["id"]);
                assert!(!error.is_empty());
                break;
            }
        }
    })
    .await?;
    wait_idle(&app, &id).await?;
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(fs::read(&path)? == before);
    Ok(())
}

async fn compact_during_turn(mode: &'static str) -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = seed(&project, &app)?.id;
    let target = project.0.join("batch.txt");
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"msg_job","text":"run the tool"}),
        |_, _| {},
    )
    .await
    .expect("prompt endpoint")?;
    let (listener, stream) = tokio::task::spawn_blocking(move || -> io::Result<_> {
        let (stream, req) = receive(&listener)?;
        assert!(req["messages"].to_string().contains("run the tool"));
        Ok((listener, stream))
    })
    .await??;
    let (accepted, _) = compact(&app, &id, mode).await?;
    let waiting = delivery(&app, &id).await?;
    assert_eq!(waiting["compactionRunning"], false);
    let queued = &waiting["data"][0];
    assert_eq!(queued["id"], accepted["id"]);
    assert_eq!(queued["sessionID"], id);
    assert_eq!(queued["type"], "compaction");
    let args = json!({"path":"batch.txt","content":"tool finished"});
    respond(
        stream,
        json!({"tool_calls":[{"index":0,"id":"write_file","type":"function","function":{"name":"write","arguments":args.to_string()}}]}),
    )?;
    let server = tokio::task::spawn_blocking(move || -> io::Result<_> {
        for summarize in [mode == "steer", mode == "queue"] {
            let (stream, request) = receive(&listener)?;
            assert_eq!(fs::read_to_string(&target)?, "tool finished");
            let messages = &request["messages"];
            let transcript = messages.to_string();
            if summarize {
                assert!(transcript.contains(EARLY));
                assert!(!transcript.contains("recent-only:"));
                respond(stream, json!({"content":SUMMARY}))?;
            } else {
                assert!(transcript.contains("recent-only:"));
                assert_eq!(transcript.contains(SUMMARY), mode == "steer");
                assert_eq!(transcript.contains(EARLY), mode == "queue");
                let last = messages.as_array().unwrap().last().unwrap();
                assert_eq!(last["role"], "tool");
                assert_eq!(last["tool_call_id"], "write_file");
                respond(stream, json!({"content":"agent finished"}))?;
            }
        }
        Ok(listener)
    });
    let listener = server.await??;
    wait_idle(&app, &id).await?;
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    let session = app.sessions.resume(&id)?;
    let messages = history(&session)?;
    assert!(matches!(messages.first(),Some(Message::User{text,..}) if text.contains(SUMMARY)));
    assert!(
        matches!(messages.last(),Some(Message::Assistant(reply)) if reply.text=="agent finished")
    );
    Ok(())
}

#[tokio::test]
async fn steering_compacts_after_tools_before_next_inference() -> io::Result<()> {
    compact_during_turn("steer").await
}

#[tokio::test]
async fn queued_compaction_waits_for_final_answer() -> io::Result<()> {
    compact_during_turn("queue").await
}

#[tokio::test]
async fn automatic_compaction_reports_running_and_reuses_the_checkpoint_id() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let id = seed(&project, &app)?.id;
    {
        let mut models = app.models()?;
        let mut config = models.connections().next().unwrap().clone();
        config.models[0].metadata.context_window = 35000;
        models
            .save(config, gcode_ai::settings::Credential::Keep)
            .map_err(io::Error::other)?;
    }
    let app = Arc::new(app);
    let (events, mut rx) = mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"msg_auto","text":"continue"}),
        move |_, event| {
            let _ = events.send(event);
        },
    )
    .await
    .unwrap()?;
    let (listener, stream) = tokio::task::spawn_blocking(move || -> io::Result<_> {
        let (stream, request) = receive(&listener)?;
        assert!(request["messages"].to_string().contains(EARLY));
        Ok((listener, stream))
    })
    .await??;
    assert_eq!(delivery(&app, &id).await?["compactionRunning"], true);
    respond(stream, json!({"content":SUMMARY}))?;
    tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, request) = receive(&listener)?;
        let transcript = request["messages"].to_string();
        assert!(
            transcript.contains(SUMMARY)
                && transcript.contains("recent-only:")
                && !transcript.contains(EARLY)
        );
        respond(stream, json!({"content":"ok"}))
    })
    .await??;
    wait_idle(&app, &id).await?;
    let mut started = None;
    let mut ended = None;
    while let Ok(event) = rx.try_recv() {
        match event {
            Event::AutoCompactStarted(id) => started = Some(id),
            Event::CompactEnded(id, _) => ended = Some(id),
            _ => {}
        }
    }
    assert_eq!(started, ended);
    let checkpoint = started.unwrap();
    assert!(app
        .sessions
        .snapshot(&id)?
        .entries()
        .iter()
        .any(|e| e.id == checkpoint && matches!(e.body, gcode_sessions::Body::Compaction { .. })));
    Ok(())
}

fn split_turn() -> io::Result<(Project, Arc<Application>, std::net::TcpListener, String)> {
    let (project, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.pricing = Some(serde_json::from_value(json!({
        "input":2,"output":4,"tiers":[{"tier":{"type":"context","size":15},"input":10,"output":20}]
    }))?);
    app.models()?
        .save(config, gcode_ai::settings::Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let mut session = app.sessions.create(&project.0)?;
    let id = session.header().id.clone();
    for text in ["earlier", "split"] {
        record(
            &mut session,
            &Message::User {
                text: text.into(),
                images: vec![],
            },
        )?;
    }
    record(
        &mut session,
        &Message::Assistant(gcode_ai::Reply {
            text: "a".repeat(82_001),
            ..Default::default()
        }),
    )?;
    drop(session);
    Ok((project, app, listener, id))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_turn_failure_keeps_partial_usage_and_emits_confirmed_cost() -> io::Result<()> {
    use std::io::Write;
    let (project, app, listener, id) = split_turn()?;
    let (_, mut events) = compact(&app, &id, "queue").await?;
    let (first, _) = receive(&listener)?;
    respond(first, json!({"content":SUMMARY}))?;
    let (mut second, _) = receive(&listener)?;
    let body = "event: error\ndata: {\"error\":{\"message\":\"stopped\"},\"usage\":{\"prompt_tokens\":7}}\n\n";
    write!(second,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())?;
    drop(second);
    wait_idle(&app, &id).await?;
    let mut costs = Vec::new();
    let mut failed = false;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::Usage(usage, cost) => costs.push((usage.input, usage.output, cost)),
            Event::CompactFailed(_, _) => failed = true,
            _ => (),
        }
    }
    assert!(failed);
    assert_eq!(costs.len(), 2);
    assert!(costs.contains(&(Some(7), None, None)));
    assert!(costs.contains(&(Some(10), Some(5), Some(0.00004))));
    drop(app);
    let reopened = Application::open(&project.0)?;
    let report = reopened
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    assert_eq!(report["summary"]["totalTokens"], 22);
    assert_eq!(report["summary"]["missingUsageCalls"], 1);
    assert_eq!(report["summary"]["unpricedCalls"], 1);
    assert_eq!(report["summary"]["costUsd"], 0.00004);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_turn_compaction_prices_each_request_before_summing() -> io::Result<()> {
    let (project, app, listener, id) = split_turn()?;
    let (_, mut events) = compact(&app, &id, "queue").await?;
    for _ in 0..2 {
        let (stream, _) = receive(&listener)?;
        respond(stream, json!({"content":SUMMARY}))?;
    }
    wait_idle(&app, &id).await?;
    let mut costs = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::Usage(usage, cost) = event {
            assert_eq!((usage.input, usage.output), (Some(20), Some(10)));
            costs.push(cost.unwrap());
        }
    }
    assert_eq!(costs.len(), 1);
    assert!((costs[0] - 0.00008).abs() < 1e-12);
    drop(app);
    let reopened = Application::open(&project.0)?;
    let rows = gcode_sessions::projection::messages(&reopened.sessions.resume(&id)?)?;
    let row = rows.iter().find(|r| r["type"] == "compaction").unwrap();
    assert!((row["cost"].as_f64().unwrap() - 0.00008).abs() < 1e-12);
    let report = reopened
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    assert_eq!(report["summary"]["totalTokens"], 30);
    assert_eq!(report["summary"]["turns"], 1);
    assert!((report["summary"]["costUsd"].as_f64().unwrap() - 0.00008).abs() < 1e-12);
    Ok(())
}

fn wire(mut stream: std::net::TcpStream, status: &str, body: &str) -> io::Result<()> {
    use std::io::Write;
    let mime = if status == "200 OK" {
        "text/event-stream"
    } else {
        "application/json"
    };
    write!(stream,"HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
}

fn answer(stream: std::net::TcpStream, protocol: gcode_ai::Protocol, text: &str) -> io::Result<()> {
    use gcode_ai::Protocol::*;
    let events = match protocol {
        Chat => return respond(stream, json!({"content":text})),
        Responses => vec![
            json!({"type":"response.completed","response":{"output":[{"type":"message","content":[{"type":"output_text","text":text}]}],"usage":{"input_tokens":10,"output_tokens":5}}}),
        ],
        Anthropic => vec![
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":text}}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"input_tokens":10,"output_tokens":5}}),
            json!({"type":"message_stop"}),
        ],
    };
    let body: String = events
        .into_iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect();
    wire(stream, "200 OK", &body)
}

fn configured(
    protocol: gcode_ai::Protocol,
    window: u64,
) -> io::Result<(Project, Arc<Application>, std::net::TcpListener, String)> {
    let (project, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.protocol = protocol;
    config.models[0].metadata.context_window = window;
    app.models()?
        .save(config, gcode_ai::settings::Credential::Clear)
        .map_err(io::Error::other)?;
    let mut s = app.sessions.create(&project.0)?;
    let id = s.header().id.clone();
    record(
        &mut s,
        &Message::User {
            text: format!("{EARLY}{}", "a".repeat(9600)),
            images: vec![],
        },
    )?;
    Ok((project, Arc::new(app), listener, id))
}

async fn submit(app: &Arc<Application>, id: &str) -> io::Result<()> {
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"msg_overflow","text":"unique-active-input"}),
        |_, _| {},
    )
    .await
    .unwrap()?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn small_context_compacts_automatically_and_manually() -> io::Result<()> {
    for manual in [false, true] {
        let (_project, app, listener, id) = configured(gcode_ai::Protocol::Chat, 8192)?;
        let mut s = app.sessions.resume(&id)?;
        record(
            &mut s,
            &Message::User {
                text: format!("retain-me{}", "b".repeat(8750)),
                images: vec![],
            },
        )?;
        drop(s);
        if manual {
            compact(&app, &id, "queue").await?;
        } else {
            submit(&app, &id).await?;
        }
        let (stream, request) = receive(&listener)?;
        let input = request.to_string();
        assert!(input.contains(EARLY) && !input.contains("retain-me"));
        respond(stream, json!({"content":SUMMARY}))?;
        if !manual {
            let (stream, request) = receive(&listener)?;
            let input = request.to_string();
            assert!(
                input.contains(SUMMARY) && input.contains("retain-me") && !input.contains(EARLY)
            );
            respond(stream, json!({"content":"done"}))?;
        }
        wait_idle(&app, &id).await?;
        assert!(history(&app.sessions.snapshot(&id)?)?
            .iter()
            .any(|m| matches!(m,Message::User{text,..} if text.contains(SUMMARY))));
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn precise_overflow_retries_the_inference_once_across_protocols() -> io::Result<()> {
    use gcode_ai::Protocol::*;
    for protocol in [Chat, Responses, Anthropic] {
        let (project, app, listener, id) = configured(protocol, 65536)?;
        if protocol == Responses {
            fs::write(
                project.0.join(".gcode/hooks.json"),
                json!({"hooks":[
                    {"name":"submission","events":["submitted"],"command":"echo ONE_SUBMISSION"},
                    {"name":"restoration","events":["restored"],"command":"echo ONE_RESTORATION"}
                ]})
                .to_string(),
            )?;
        }
        submit(&app, &id).await?;
        let (mut stream, request) = receive(&listener)?;
        assert!(request.to_string().contains(EARLY));
        if protocol == Chat {
            let args = json!({"path":"once.txt","content":"once"});
            respond(
                stream,
                json!({"tool_calls":[{"index":0,"id":"only_once","type":"function","function":{"name":"write","arguments":args.to_string()}}]}),
            )?;
            let next = receive(&listener)?;
            stream = next.0;
            assert!(next.1.to_string().contains("only_once"));
            assert_eq!(fs::read_to_string(project.0.join("once.txt"))?, "once");
            fs::write(project.0.join("once.txt"), "external edit")?;
        }
        match protocol {
            Chat => wire(stream,"400 Bad Request",r#"{"error":{"code":"context_length_exceeded"}}"#)?,
            Responses => wire(stream,"200 OK","event: response.failed\ndata: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"context_length_exceeded\"},\"usage\":{\"input_tokens\":17,\"output_tokens\":0}}}\n\n")?,
            Anthropic => wire(stream,"400 Bad Request",r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 9500 tokens > 8192 maximum"}}"#)?,
        }
        let (stream, summary) = receive(&listener)?;
        let input = summary.to_string();
        assert!(input.contains(EARLY) && !input.contains("unique-active-input"));
        answer(stream, protocol, SUMMARY)?;
        let (stream, retry) = receive(&listener)?;
        let input = retry.to_string();
        assert!(input.contains(SUMMARY) && !input.contains(EARLY));
        assert_eq!(input.matches("unique-active-input").count(), 1);
        if protocol == Responses {
            assert_eq!(input.matches("ONE_SUBMISSION").count(), 1);
            assert_eq!(input.matches("ONE_RESTORATION").count(), 1);
        }
        if protocol == Chat {
            assert!(input.contains("only_once"));
            assert_eq!(
                fs::read_to_string(project.0.join("once.txt"))?,
                "external edit"
            );
        }
        answer(stream, protocol, "recovered")?;
        wait_idle(&app, &id).await?;
        let session = app.sessions.snapshot(&id)?;
        let messages = history(&session)?;
        assert!(
            matches!(messages.last(),Some(Message::Assistant(reply)) if reply.text=="recovered")
        );
        assert_eq!(
            messages
                .iter()
                .filter(|m| matches!(m,Message::User{text,..} if text=="unique-active-input"))
                .count(),
            1
        );
        if protocol == Responses {
            let report = app
                .usage_request("GET", "/api/usage/analytics?range=all")
                .unwrap()?;
            assert_eq!(report["summary"]["totalTokens"], 47);
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_input_partial_stream_and_repeated_overflow_do_not_loop() -> io::Result<()> {
    use gcode_ai::Protocol::*;
    let overflow = r#"{"error":{"code":"context_length_exceeded"}}"#;
    for (protocol,status,body) in [
        (Chat,"400 Bad Request",r#"{"error":{"code":"invalid_request_error","message":"context_length_exceeded"}}"#),
        (Anthropic,"400 Bad Request",r#"{"error":{"type":"invalid_request_error","message":"prompt is too long: 1 tokens > 8192 maximum"}}"#),
        (Chat,"200 OK","data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"}}]}\n\ndata: {\"error\":{\"code\":\"context_length_exceeded\"}}\n\n"),
        (Chat,"400 Bad Request",overflow),
    ] {
        let (_project,app,listener,id)=configured(protocol,65536)?;
        submit(&app,&id).await?;
        let (stream,_)=receive(&listener)?;
        wire(stream,status,body)?;
        if body==overflow {
            let (stream,_)=receive(&listener)?;
            respond(stream,json!({"content":SUMMARY}))?;
            let (stream,_)=receive(&listener)?;
            wire(stream,status,body)?;
        }
        wait_idle(&app,&id).await?;
        assert_eq!(listener.accept().unwrap_err().kind(),io::ErrorKind::WouldBlock);
        let session=app.sessions.snapshot(&id)?;
        assert_eq!(session.branch().iter().filter(|e| matches!(e.body,gcode_sessions::Body::Compaction{..})).count(),usize::from(body==overflow));
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rolling_summaries_are_bounded_cancellable_and_commit_only_on_success() -> io::Result<()> {
    for cancel in [false, true] {
        let (_project, app, listener, id) = configured(gcode_ai::Protocol::Chat, 8192)?;
        let mut session = app.sessions.resume(&id)?;
        for marker in ["chunk-b", "chunk-c", "recent-only"] {
            record(
                &mut session,
                &Message::User {
                    text: format!("{marker}{}", "x".repeat(13000)),
                    images: vec![],
                },
            )?;
        }
        drop(session);
        let (_, mut events) = compact(&app, &id, "steer").await?;
        for (i, marker) in [EARLY, "chunk-b", "chunk-c"].into_iter().enumerate() {
            let (stream, request) = receive(&listener)?;
            let input = request["messages"].to_string();
            assert!(input.contains(marker) && !input.contains("recent-only"));
            assert_eq!(request["max_completion_tokens"], 1024);
            assert!(input.len().div_ceil(4) + 1024 < 8192);
            if i > 0 {
                assert!(!input.contains(EARLY));
                assert!(input.contains(&format!("carried-{}", i - 1)));
            }
            if cancel && i == 1 {
                app.running(&id)?.unwrap().stop();
                wait_idle(&app, &id).await?;
                break;
            }
            respond(stream, json!({"content":format!("carried-{i}")}))?;
        }
        wait_idle(&app, &id).await?;
        let s = app.sessions.snapshot(&id)?;
        let saved = s
            .branch()
            .into_iter()
            .filter(|e| matches!(e.body, gcode_sessions::Body::Compaction { .. }))
            .count();
        assert_eq!(saved, usize::from(!cancel));
        let rows = history(&s)?;
        assert!(
            matches!(&rows[0],Message::User{text,..} if text.contains(if cancel {EARLY} else {"carried-2"}))
        );
        let mut usage = 0;
        while let Ok(event) = events.try_recv() {
            if let Event::Usage(tokens, _) = event {
                usage += tokens.input.unwrap_or_default();
            }
        }
        assert_eq!(usage, if cancel { 10 } else { 30 });
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_single_oversize_message_fails_before_sending_and_preserves_history() -> io::Result<()> {
    let (_project, app, listener, id) = configured(gcode_ai::Protocol::Chat, 8192)?;
    let mut session = app.sessions.resume(&id)?;
    for n in [40000, 9000] {
        record(
            &mut session,
            &Message::User {
                text: "x".repeat(n),
                images: vec![],
            },
        )?;
    }
    let leaf = session.leaf().unwrap().id.clone();
    drop(session);
    listener.set_nonblocking(true)?;
    let (_, mut events) = compact(&app, &id, "queue").await?;
    wait_idle(&app, &id).await?;
    let mut failed = false;
    while let Ok(event) = events.try_recv() {
        if let Event::CompactFailed(_, error) = event {
            assert!(error.contains("single message exceeds compaction input budget"));
            failed = true;
        }
    }
    assert!(failed);
    assert_eq!(app.sessions.snapshot(&id)?.leaf().unwrap().id, leaf);
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overflow_error_body_is_size_and_time_bounded() -> io::Result<()> {
    use std::io::Write;
    let (_project, app, listener, id) = configured(gcode_ai::Protocol::Chat, 65536)?;
    submit(&app, &id).await?;
    let (mut stream, _) = receive(&listener)?;
    write!(
        stream,
        "HTTP/1.1 400 Bad Request\r\nContent-Length: 300\r\n\r\n"
    )?;
    wait_idle(&app, &id).await?;
    drop(stream);
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    let (_project, app, listener, id) = configured(gcode_ai::Protocol::Chat, 65536)?;
    submit(&app, &id).await?;
    let (stream, _) = receive(&listener)?;
    wire(
        stream,
        "400 Bad Request",
        &json!({"error":{"code":"context_length_exceeded","message":"x".repeat(17000)}})
            .to_string(),
    )?;
    wait_idle(&app, &id).await?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}
