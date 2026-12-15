mod common;
use common::{receive, respond, Project};
use gcode_agent::Delivery;
use gcode_ai::Message;
use gcode_coding_agent::Event;
use gcode_core::Submission;
use serde_json::{json, Value};
use std::{fs, io, time::Duration};

fn rendezvous(me: &str, peer: &str) -> Value {
    #[cfg(windows)]
    let command=format!("Set-Content -LiteralPath {me}.ready -Value ready; Write-Output '{me}-started'; while (-not (Test-Path -LiteralPath {peer}.ready)) {{ Start-Sleep -Milliseconds 30 }}; Write-Output '{me}-joined'");
    #[cfg(not(windows))]
    let command=format!("echo ready > {me}.ready; echo {me}-started; until test -f {peer}.ready; do sleep 0.03; done; echo {me}-joined");
    json!({"command":command,"timeout":5})
}

fn tool(id: &str, name: &str, arguments: Value) -> Value {
    json!({"tool_calls":[{"index":0, "id":id, "type":"function",
        "function":{"name":name,"arguments":arguments.to_string()}}]})
}

#[tokio::test]
async fn shell_progress_keeps_whole_characters_at_chunk_and_tail_boundaries() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let session = app.sessions.create(&project.0)?;
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, _) = receive(&listener)?;
        let command = if cfg!(windows) {
            "[Console]::Write('音' * 7000)"
        } else {
            "printf '音%.0s' {1..7000}"
        };
        respond(stream, tool("sound", "bash", json!({"command":command})))?;
        let (stream, request) = receive(&listener)?;
        let output = request["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(output["tool_call_id"], "sound");
        assert!(output["content"].to_string().contains(&"音".repeat(7000)));
        respond(stream, json!({"content":"done"}))
    });
    let submission = Submission {
        session,
        connection: "connection".into(),
        model: "vendor/model".into(),
        effort: None,
        input: Message::User {
            text: "print".into(),
            images: vec![],
        },
        delivery: Delivery::Steer,
    };
    let mut previews = Vec::new();
    let answer = tokio::time::timeout(
        Duration::from_secs(15),
        app.submit(submission, |event| {
            if let Event::ToolProgress { id, output } = event {
                assert_eq!(id, "sound");
                previews.push(output);
            }
        }),
    )
    .await??;
    server.await??;
    assert_eq!(answer, "done");
    assert!(!previews.is_empty());
    for output in previews {
        assert!(!output.is_empty() && output.len() <= 8192);
        assert!(output.chars().all(|c| c == '音'));
    }
    Ok(())
}

#[tokio::test]
async fn delegated_edits_share_only_the_parent_turn_and_preserve_child_history() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let shared = project.0.join("shared.txt");
    let created = project.0.join("nested").join("new.txt");
    fs::create_dir(project.0.join("nested"))?;
    fs::write(&shared, "local unsaved changes\r\n")?;
    let sid = app.sessions.create(&project.0)?.header().id.clone();
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "parent-write",
                "write",
                json!({
                    "path":"shared.txt","content":"[left] [right]"
                }),
            ),
        )?;
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "siblings",
                "subagent",
                json!({"tasks":[
                    {"prompt":"left child"},{"prompt":"right child"}
                ]}),
            ),
        )?;
        let first = receive(&listener)?;
        let second = receive(&listener)?;
        for (socket, request) in [first, second] {
            assert!(!request["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["function"]["name"] == "subagent"));
            let side = if request["messages"].to_string().contains("left child") {
                "left"
            } else {
                assert!(request["messages"].to_string().contains("right child"));
                "right"
            };
            respond(
                socket,
                tool(
                    side,
                    "edit",
                    json!({
                        "path":"shared.txt","edits":[{"oldText":format!("[{side}]"),"newText":side}]
                    }),
                ),
            )?;
        }
        for _ in 0..2 {
            let (socket, _) = receive(&listener)?;
            respond(socket, json!({"content":"edited"}))?;
        }
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "next-child",
                "subagent",
                json!({"tasks":[
                    {"prompt":"create a file", "directory":"nested"}
                ]}),
            ),
        )?;
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "child-write",
                "write",
                json!({
                    "path":"new.txt","content":"first"
                }),
            ),
        )?;
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "child-edit",
                "edit",
                json!({
                    "path":"new.txt","edits":[{"oldText":"first","newText":"second"}]
                }),
            ),
        )?;
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "recursive",
                "subagent",
                json!({"tasks":[{"prompt":"must not run"}]}),
            ),
        )?;
        let (socket, request) = receive(&listener)?;
        let rejected = request["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(rejected["tool_call_id"], "recursive");
        assert!(rejected["content"]
            .as_str()
            .unwrap()
            .contains("not executed"));
        respond(socket, json!({"content":"created"}))?;
        let (socket, _) = receive(&listener)?;
        respond(socket, json!({"content":"complete"}))?;
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "new-turn",
                "subagent",
                json!({"tasks":[{"prompt":"revise"}]}),
            ),
        )?;
        let (socket, _) = receive(&listener)?;
        respond(
            socket,
            tool(
                "revise",
                "write",
                json!({"path":"shared.txt","content":"later"}),
            ),
        )?;
        for _ in 0..2 {
            let (socket, _) = receive(&listener)?;
            respond(socket, json!({"content":"complete"}))?;
        }
        Ok(())
    });
    let mut children = Vec::new();
    for text in ["delegate", "another turn"] {
        let submission = Submission {
            session: app.sessions.resume(&sid)?,
            connection: "connection".into(),
            model: "vendor/model".into(),
            effort: None,
            input: Message::User {
                text: text.into(),
                images: vec![],
            },
            delivery: Delivery::Steer,
        };
        let answer = tokio::time::timeout(
            Duration::from_secs(20),
            app.submit(submission, |event| {
                if let Event::Child {
                    state: gcode_agent::delegation::State::Completed,
                    session_id: Some(child),
                    ..
                } = event
                {
                    children.push(child);
                }
            }),
        )
        .await??;
        assert_eq!(answer, "complete");
        if text == "delegate" {
            assert_eq!(fs::read_to_string(&shared)?, "left right");
            assert_eq!(fs::read_to_string(&created)?, "second");
        }
    }
    server.await??;
    assert_eq!(children.len(), 4);
    drop(app);
    let app = gcode_core::Application::open(&project.0)?;
    let undo = |directory: &std::path::Path, session: &str, turn: &str| {
        app.undo_changes(
            directory,
            "POST",
            &format!("/api/session/{session}/changes/undo"),
            &json!({"messageID":turn}),
        )
        .unwrap()
    };
    let turns = |session: &gcode_sessions::Session| {
        session.branch().into_iter().filter(|entry| {
        matches!(&entry.body, gcode_sessions::Body::Message{message} if message["role"]=="user")
    }).map(|entry| entry.id.clone()).collect::<Vec<_>>()
    };
    let parent = app.sessions.snapshot(&sid)?;
    let ids = turns(&parent);
    assert_eq!(ids.len(), 2);
    let mut histories = Vec::new();
    for id in &children {
        let child = app.sessions.snapshot(id)?;
        let user = turns(&child);
        assert_eq!(user.len(), 1);
        assert_eq!(
            undo(&child.header().cwd, id, &user[0]).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(gcode_sessions::history::history(&child)?
            .iter()
            .any(|message| matches!(
                message,
                Message::ToolResult {
                    is_error: false,
                    ..
                }
            )));
        histories.push((child.path().to_owned(), fs::read(child.path())?));
    }
    assert!(undo(&project.0, &sid, &ids[0]).is_err());
    assert_eq!(fs::read_to_string(&created)?, "second");
    assert_eq!(fs::read_to_string(&shared)?, "later");
    undo(&project.0, &sid, &ids[1])?;
    assert_eq!(fs::read_to_string(&shared)?, "left right");
    fs::write(&created, "external")?;
    assert!(undo(&project.0, &sid, &ids[0]).is_err());
    assert_eq!(fs::read_to_string(&shared)?, "left right");
    assert_eq!(fs::read_to_string(&created)?, "external");
    fs::write(&created, "second")?;
    let restored = undo(&project.0, &sid, &ids[0])?;
    assert_eq!(restored["paths"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read(&shared)?, b"local unsaved changes\r\n");
    assert!(!created.exists());
    for (path, bytes) in histories {
        assert_eq!(fs::read(path)?, bytes);
    }
    Ok(())
}

#[tokio::test]
async fn parallel_shells_and_ordered_mutations_share_one_undo_turn() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let file = project.0.join("work.txt");
    fs::write(&file, "original")?;
    let session = app.sessions.create(&project.0)?;
    let sid = session.header().id.clone();
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, _) = receive(&listener)?;
        let batch = [
            ("left", "bash", rendezvous("left", "right")),
            ("right", "bash", rendezvous("right", "left")),
            (
                "replace",
                "write",
                json!({"path":"work.txt","content":"stage one"}),
            ),
            (
                "revise",
                "edit",
                json!({"path":"work.txt","edits":[{"oldText":"stage one","newText":"stage two"}]}),
            ),
        ];
        let calls=batch.into_iter().enumerate().map(|(index,(id,name,args))|json!({
            "index":index,"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}
        })).collect::<Vec<_>>();
        respond(stream, json!({"tool_calls":calls}))?;
        let (stream, request) = receive(&listener)?;
        let tools = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .collect::<Vec<_>>();
        assert_eq!(
            tools
                .iter()
                .map(|m| m["tool_call_id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["left", "right", "replace", "revise"]
        );
        for (msg, id) in tools.iter().zip(["left", "right"]) {
            assert!(
                msg["content"].to_string().contains(&format!("{id}-joined")),
                "{msg}"
            );
        }
        respond(stream, json!({"content":"done"}))
    });
    let submission = Submission {
        session,
        connection: "connection".into(),
        model: "vendor/model".into(),
        effort: None,
        input: Message::User {
            text: "run batch".into(),
            images: vec![],
        },
        delivery: Delivery::Steer,
    };
    let mut progress = Vec::new();
    let mut finished = Vec::new();
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        app.submit(submission, |event| match event {
            Event::ToolProgress { id, output } => {
                assert!(!finished.contains(&id));
                if output.contains(&format!("{id}-started")) {
                    progress.push(id);
                }
            }
            Event::ToolFinished(Message::ToolResult {
                id,
                is_error,
                content,
                ..
            }) => {
                assert!(!is_error, "{id}: {content}");
                finished.push(id);
            }
            _ => {}
        }),
    )
    .await?;
    server.await??;
    assert_eq!(result?, "done");
    for id in ["left", "right"] {
        assert!(progress.iter().any(|item| item == id));
        assert_eq!(
            fs::read_to_string(project.0.join(format!("{id}.ready")))?.trim(),
            "ready"
        );
    }
    assert_eq!(finished.len(), 4);
    assert_eq!(fs::read_to_string(&file)?, "stage two");
    let snapshot = app.sessions.snapshot(&sid)?;
    let branch = snapshot.branch();
    let turn = branch
        .iter()
        .find(
            |e| matches!(&e.body,gcode_sessions::Body::Message{message} if message["role"]=="user"),
        )
        .unwrap()
        .id
        .clone();
    let count = branch.len();
    drop(snapshot);
    app.undo_changes(
        &project.0,
        "POST",
        &format!("/api/session/{sid}/changes/undo"),
        &json!({"messageID":turn}),
    )
    .unwrap()?;
    assert_eq!(fs::read_to_string(&file)?, "original");
    assert_eq!(app.sessions.snapshot(&sid)?.branch().len(), count);
    Ok(())
}
