use gcode_ai::{Image, Message, Protocol, Reply, Request, ToolCall, Usage};
use gcode_sessions::compaction::{prepare, Settings, Trigger};
use gcode_sessions::history::{history, record};
use gcode_sessions::{Body, Repository, Session};
use serde_json::json;
use std::{fs, io::Result, path::PathBuf};

struct Scratch(PathBuf);

#[cfg(windows)]
#[test]
fn redirected_junction_keeps_history_but_cannot_rebind_a_session() -> Result<()> {
    use std::io::ErrorKind;
    use std::path::Path;
    use std::process::Command;

    let scratch = Scratch::create()?;
    let first = scratch.0.join("项目 A");
    let second = scratch.0.join("项目 B");
    let alias = scratch.0.join("当前项目");
    fs::create_dir(&first)?;
    fs::create_dir(&second)?;
    fs::write(first.join("marker"), "A")?;
    fs::write(second.join("marker"), "B")?;
    let point_at = |target: &Path| -> Result<()> {
        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg("New-Item -ItemType Junction -Path $env:GCODE_TEST_LINK -Target $env:GCODE_TEST_SOURCE -ErrorAction Stop | Out-Null")
            .env("GCODE_TEST_LINK", &alias)
            .env("GCODE_TEST_SOURCE", target)
            .status()?;
        assert!(status.success());
        assert_eq!(alias.canonicalize()?, target.canonicalize()?);
        Ok(())
    };
    point_at(&first)?;
    let data = scratch.0.join("data");
    let mut session = Repository::open(&data)?.create(&alias)?;
    let id = session.header().id.clone();
    let input = session.append_message(json!({"role":"user","content":"original"}))?;
    let bound = session.project_root()?;
    assert!(!bound.to_string_lossy().starts_with(r"\\?\"));
    let fork = session.fork_at(&input)?.header().id.clone();
    let copy = session.clone_branch()?.header().id.clone();
    drop(session);
    fs::remove_dir(&alias)?;
    point_at(&second)?;
    assert_eq!(fs::read_to_string(bound.join("marker"))?, "A");
    let repo = Repository::open(&data)?;
    for sid in [&id, &fork, &copy] {
        let original = repo.resume(sid)?;
        assert_eq!(original.header().cwd, alias);
        assert_eq!(
            fs::read_to_string(original.header().cwd.join("marker"))?,
            "B"
        );
        assert_eq!(history(&original)?.len(), 1);
        assert_eq!(
            original.project_root().unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        assert!(matches!(original.clone_branch(), Err(e) if e.kind() == ErrorKind::WouldBlock));
    }
    let other = repo.create(&alias)?;
    assert_eq!(
        other.project_root()?.canonicalize()?,
        second.canonicalize()?
    );
    fs::remove_dir(&alias)?;
    point_at(&first)?;
    assert_eq!(repo.resume(&id)?.project_root()?, bound);
    assert_eq!(
        other.project_root().unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    fs::remove_dir(&alias)?;
    Ok(())
}

#[test]
fn history_replays_original_user_text_without_retired_instructions() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    session.append_message(json!({
        "role": "user",
        "content": "原始消息",
        "gcodeResponseStyle": "不应再注入的旧指令"
    }))?;
    let messages = history(&session)?;
    assert!(matches!(&messages[..], [Message::User { text, .. }] if text == "原始消息"));
    Ok(())
}

#[test]
fn native_partial_responses_and_out_of_order_tool_results_survive_restart() -> Result<()> {
    use std::process::{Command, Stdio};
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    let sid = session.header().id.clone();
    session.append_message(json!({"role":"user","content":"x".repeat(270_000)}))?;
    let tools = ["first", "second"]
        .into_iter()
        .map(|id| ToolCall {
            id: id.into(),
            name: "read".into(),
            arguments: json!({"path":id}),
        })
        .collect();
    record(
        &mut session,
        &Message::Assistant(Reply {
            calls: tools,
            ..Default::default()
        }),
    )?;
    for id in ["second", "first"] {
        record(
            &mut session,
            &Message::ToolResult {
                id: id.into(),
                content: format!("{id} result"),
                is_error: false,
                images: vec![],
            },
        )?;
    }
    gcode_sessions::history::record_partial(&mut session, "stopped", "用户停止前的文本", true)?;
    session.append_message(json!({"role":"user","content":"继续"}))?;
    gcode_sessions::history::record_partial(&mut session, "failed", "连接中断前的文本", false)?;
    drop((session, repo));
    let repo = Repository::open(&scratch.0)?;
    let page = repo
        .route(
            "GET",
            &format!("/api/session/{sid}/message?limit=4"),
            &json!({}),
        )
        .unwrap()?;
    for row in page["data"].as_array().unwrap() {
        assert_eq!(row["error"], row["info"]["error"]);
    }
    let mut child = Command::new("bun")
        .args([
            "-e",
            r#"
import {messagesFrom} from './packages/nsh/model.ts';
import assert from 'node:assert/strict';
const [batch,stopped,user,failed]=messagesFrom(await Bun.stdin.json(),false,4).messages;
assert.deepEqual(batch.tools.map(t=>t.state.output),['first result','second result']);
assert.equal(batch.finish,'tool-calls');
assert.equal(stopped.text,'用户停止前的文本');
assert.equal(stopped.finish,'aborted');
assert.equal(stopped.projectionInfo.error.type,'aborted');
assert.equal(stopped.error,'Session interrupted by user');
assert.equal(user.text,'继续');
assert.equal(failed.text,'连接中断前的文本');
assert.equal(failed.finish,'error');
assert.equal(failed.projectionInfo.error.type,'error');
assert.equal(failed.error,'model stream failed');
"#,
        ])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .stdin(Stdio::piped())
        .spawn()?;
    serde_json::to_writer(child.stdin.take().unwrap(), &page)?;
    assert!(child.wait()?.success());
    Ok(())
}

#[test]
fn damaged_turn_preview_keeps_archived_history_and_other_sessions_readable() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut sessions = Vec::new();
    for index in 0..2 {
        let mut session = repo.create(&scratch.0)?;
        let sid = session.header().id.clone();
        let owner = repo.data_dir().join("snapshots").join(&sid);
        let mut replies = Vec::new();
        for i in 0..2 {
            let turn = session.append_message(json!({"role":"user","content":"edit"}))?;
            let file = format!("sample-{index}-{i}.txt");
            gcode_tools::TurnChanges::open(&owner, &turn)?
                .execute(
                    &scratch.0,
                    "write",
                    &json!({"path":file,"content":"saved"}),
                    &false.into(),
                    |_| {},
                )
                .map_err(std::io::Error::other)?;
            replies.push(session.append_message(json!({"role":"assistant","content":"done"}))?);
            if index == 0 && i == 0 {
                let dir = owner.join(format!("turn-{turn}-changes"));
                fs::write(dir.join("paths.pending"), [])?;
                fs::write(dir.join("changes.json"), "!")?;
            }
        }
        session.archive(true)?;
        sessions.push((sid, replies));
    }
    drop(repo);
    let repo = Repository::open(&scratch.0)?;
    for (index, (id, replies)) in sessions.iter().enumerate() {
        let page = repo
            .route("GET", &format!("/api/session/{id}/message"), &json!({}))
            .unwrap()?;
        let rows = page["data"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        let reply = |i: usize| rows.iter().find(|row| row["id"] == replies[i]).unwrap();
        if index == 0 {
            assert_eq!(reply(0)["snapshotError"], "InvalidData");
            assert!(reply(0)["snapshot"].is_null());
        } else {
            assert_eq!(reply(0)["snapshot"]["files"], json!(["sample-1-0.txt"]));
        }
        assert_eq!(
            reply(1)["snapshot"]["files"],
            json!([format!("sample-{index}-1.txt")])
        );
    }
    Ok(())
}

#[test]
fn copies_isolate_session_ownership_and_undo_across_reverts() -> Result<()> {
    use gcode_sessions::history::record_submission;
    use gcode_tools::TurnChanges;
    use std::sync::atomic::AtomicBool;
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut source = repo.create(&scratch.0)?;
    let sid = source.header().id.clone();
    source.append(gcode_sessions::Body::Custom {
        custom_type: "example".into(),
        data: json!({"topic":"review"}),
    })?;
    let root = source.leaf().unwrap().id.clone();
    let input = Message::User {
        text: "检查原文".into(),
        images: vec![],
    };
    let turn = record_submission(&mut source, &input, None, None, None)?;
    let file = scratch.0.join("sample.txt");
    fs::write(&file, "before")?;
    let changes = TurnChanges::open(&repo.data_dir().join("snapshots").join(&sid), &turn)?;
    changes
        .execute(
            &scratch.0,
            "write",
            &json!({"path":"sample.txt","content":"after"}),
            &AtomicBool::new(false),
            |_| {},
        )
        .map_err(std::io::Error::other)?;
    let reply = source.append_message(json!({"role":"assistant","content":"完成"}))?;
    source.append(Body::Custom {
        custom_type:"gcode.metadata".into(),
        data:json!({"custom":{"topic":"保留"},"gcode":{"worker":{"parentSessionID":"parent"},"sessionStatus":{"busy":true},"workspaceId":"project","worktree":{"branch":"feature"},"extra":123}}),
    })?;
    source.append(Body::Custom {
        custom_type: "gcode.child.start".into(),
        data: json!({"id":"job","sessionId":"ses_old"}),
    })?;
    let cloned = source.clone_branch()?;
    let fork = source.fork_at(&reply)?;
    let clone_id = cloned.header().id.clone();
    let fork_id = fork.header().id.clone();
    drop((cloned, fork));
    source.revert_to(&turn)?;
    assert_eq!(source.agent(), "");
    assert!(history(&source)?.is_empty());
    assert_eq!(fs::read_to_string(&file)?, "after");
    let rewound = source.clone_branch()?;
    assert_eq!(rewound.branch().last().unwrap().id, root);
    let rewound_info = gcode_sessions::projection::session_info(&rewound)?;
    assert_eq!(
        rewound_info["metadata"],
        json!({"gcode":{"workspaceId":"project","worktree":{"branch":"feature"}}})
    );
    source.switch_to(Some(&reply))?;
    drop((rewound, source, repo));
    let repo = Repository::open(&scratch.0)?;
    for id in [&clone_id, &fork_id] {
        let session = repo.snapshot(id)?;
        let info = gcode_sessions::projection::session_info(&session)?;
        assert!(info.get("agent").is_none());
        assert_eq!(info["metadata"]["gcode"]["workspaceId"], "project");
        assert_eq!(info["metadata"]["gcode"]["worktree"]["branch"], "feature");
        assert!(info["metadata"]["gcode"]["worker"].is_null());
        assert!(info["metadata"]["gcode"]["sessionStatus"].is_null());
        assert!(!fs::read_to_string(session.path())?.contains("ses_old"));
        if id == &clone_id {
            assert_eq!(info["metadata"]["custom"]["topic"], "保留");
            assert_eq!(info["metadata"]["gcode"]["extra"], 123);
        } else {
            assert!(info["metadata"]["custom"].is_null());
        }
        assert_eq!(
            serde_json::to_string(&history(&session)?)?
                .matches("检查原文")
                .count(),
            1
        );
        let messages = gcode_sessions::projection::messages(&session)?;
        assert_eq!(messages[0]["parts"][0]["text"], "检查原文");
        assert!(messages[1]["snapshot"].is_null());
        assert!(TurnChanges::find(&[repo.data_dir().to_owned()], id, &turn)?.is_none());
    }
    let source = repo.snapshot(&sid)?;
    assert_eq!(
        gcode_sessions::projection::messages(&source)?[1]["snapshot"]["files"],
        json!(["sample.txt"])
    );
    changes.undo()?;
    assert_eq!(fs::read_to_string(&file)?, "before");
    assert_eq!(history(&source)?.len(), 2);
    Ok(())
}

#[test]
fn delegated_session_role_stays_on_the_child_after_restart() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    let sid = session.header().id.clone();
    session.append_message(json!({"role":"user","content":"main"}))?;
    let mut child = repo.create(&scratch.0)?;
    child.set_parent(&sid, "planner")?;
    let child_id = child.header().id.clone();
    child.append_message(json!({"role":"user","content":"x".repeat(270_000)}))?;
    child.append_message(json!({"role":"assistant","content":"answer"}))?;
    assert_eq!(child.clone_branch()?.agent(), "");
    drop((session, child, repo));
    let repo = Repository::open(&scratch.0)?;
    let get = |path: &str| repo.route("GET", path, &json!({})).unwrap();
    assert!(get(&format!("/api/session/{sid}"))?.get("agent").is_none());
    assert!(get(&format!("/api/session/{sid}/message"))?["data"][0]
        .get("agent")
        .is_none());
    assert_eq!(repo.snapshot(&child_id)?.agent(), "planner");
    assert_eq!(
        get(&format!("/api/session/{child_id}"))?["agent"],
        "planner"
    );
    let path = format!("/api/session/{child_id}/message?limit=1");
    let first = get(&path)?;
    assert_eq!(first["data"][0]["agent"], "planner");
    let next = first["cursor"]["next"].as_str().unwrap();
    assert_eq!(
        get(&format!("{path}&cursor={next}"))?["data"][0]["info"]["agent"],
        "planner"
    );
    let all = repo.list(None, false, "", 0, 20)?;
    assert_eq!(
        all.items.iter().find(|r| r.id == child_id).unwrap().agent,
        "planner"
    );
    Ok(())
}

fn large_history() -> Result<(Scratch, Repository, PathBuf, String)> {
    use std::io::{BufWriter, Write};
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let session = repo.create(&scratch.0)?;
    let path = session.path().to_owned();
    let endpoint = format!("/api/session/{}/message?limit=50", session.header().id);
    drop(session);
    let mut file = BufWriter::new(fs::OpenOptions::new().append(true).open(&path)?);
    let text = "x".repeat(4096);
    let mut parent = None;
    for index in 0..16_384 {
        let id = format!("m{index}");
        let role = if index % 2 == 0 { "user" } else { "assistant" };
        writeln!(
            file,
            "{}",
            json!({"type":"message","id":id,"parentId":parent,
            "timestamp":"2026-01-01T00:00:00.000Z","message":{"role":role,"content":text}})
        )?;
        parent = Some(id);
    }
    file.flush()?;
    drop(file);
    Ok((scratch, repo, path, endpoint))
}

#[test]
#[ignore = "process-isolated history search benchmark"]
fn large_history_search() -> Result<()> {
    use std::time::Instant;
    let (_scratch, repo, path, _) = large_history()?;
    let mut elapsed = Vec::new();
    for query in ["xxx", "missing", "XXX"] {
        let url = format!("/api/gcode/content-search?q={query}&limit=30");
        let start = Instant::now();
        let result = repo.route("GET", &url, &json!({})).unwrap()?;
        elapsed.push(start.elapsed().as_micros());
        assert_eq!(result["errors"], json!([]));
        let hits = result["hits"].as_array().unwrap();
        if query == "missing" {
            assert!(hits.is_empty());
            continue;
        }
        assert_eq!(hits.len(), 30);
        for (index, hit) in hits.iter().enumerate() {
            assert_eq!(hit["messageID"], format!("m{}", 16_383 - index));
            assert_eq!(hit["snippet"], format!("{}…", "x".repeat(192)));
        }
    }
    println!(
        "search bytes={} queries_us={elapsed:?}",
        fs::metadata(path)?.len()
    );
    Ok(())
}

#[test]
#[ignore = "process-isolated history paging benchmark"]
fn large_history_pages() -> Result<()> {
    use std::time::Instant;
    let (_scratch, repo, path, endpoint) = large_history()?;
    let text = "x".repeat(4096);
    let mut url = endpoint.clone();
    let mut elapsed = Vec::new();
    for page in 0..6 {
        let start = Instant::now();
        let result = repo.route("GET", &url, &json!({})).unwrap()?;
        let bytes = serde_json::to_vec(&result)?;
        elapsed.push(start.elapsed().as_micros());
        assert!(bytes.len() < 300_000);
        let rows = result["data"].as_array().unwrap();
        assert_eq!(rows.len(), 50);
        for (i, row) in rows.iter().enumerate() {
            let index = 16_383 - page * 50 - i;
            assert_eq!(row["id"], format!("m{index}"));
            assert_eq!(row["parts"][0]["text"], text);
            if index % 2 == 1 {
                assert_eq!(row["parentID"], format!("m{}", index - 1));
            }
        }
        url = format!(
            "{endpoint}&cursor={}",
            result["cursor"]["next"].as_str().unwrap()
        );
    }
    println!(
        "history bytes={} first_us={} subsequent_us={:?}",
        fs::metadata(path)?.len(),
        elapsed[0],
        &elapsed[1..]
    );
    Ok(())
}

#[test]
fn native_indexed_pages_match_the_jsonl_branch_across_edits_and_segments() -> Result<()> {
    use gcode_sessions::projection::message_page;
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    let endpoint = format!("/api/session/{}/message", session.header().id);
    let read = |repo: &Repository, query: &str| {
        repo.route("GET", &format!("{endpoint}{query}"), &json!({}))
            .unwrap()
    };
    session.append(Body::ModelChange {
        provider: "local".into(),
        model_id: "alpha".into(),
    })?;
    let first = session.append_message(json!({"role":"user","content":"起点".repeat(50000)}))?;
    let reply = record(
        &mut session,
        &Message::Assistant(Reply {
            calls: vec![ToolCall {
                id: "call".into(),
                name: "read".into(),
                arguments: json!({"path":"example"}),
            }],
            ..Default::default()
        }),
    )?;
    record(
        &mut session,
        &Message::ToolResult {
            id: "call".into(),
            content: "done".into(),
            is_error: false,
            images: Vec::new(),
        },
    )?;
    session.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"entry":reply,"usd":0.5}),
    })?;
    let old = session.append_message(json!({"role":"assistant","content":"previous"}))?;
    let before = fs::read(session.path())?;
    let page = read(&repo, "?limit=2")?;
    assert_eq!(page, message_page(&session, 2, None)?);
    assert_eq!(page["data"][1]["parts"][0]["state"]["output"], "done");
    assert_eq!(page["data"][1]["cost"], 0.5);
    assert_eq!(read(&repo, &format!("/{reply}"))?, page["data"][1]);
    assert_eq!(
        read(&repo, &format!("?cursor={reply}&limit=1"))?,
        message_page(&session, 1, Some(&reply))?
    );
    assert_eq!(fs::read(session.path())?, before);
    session.switch_to(Some(&first))?;
    let replacement = session.append_message(json!({"role":"assistant","content":"new"}))?;
    assert!(read(&repo, &format!("?cursor={old}")).is_err());
    assert_eq!(read(&repo, "?limit=1")?, message_page(&session, 1, None)?);
    repo.set_data_dir(&scratch.0.join("分段"))?;
    session.append(Body::ThinkingLevelChange {
        thinking_level: "high".into(),
    })?;
    let user = session.append_message(json!({"role":"user","content":"another"}))?;
    session.append_message(json!({"role":"assistant","content":"last"}))?;
    let filtered = read(&repo, "?limit=2&type=assistant")?;
    assert_eq!(filtered["data"][0]["parentID"], user);
    assert_eq!(filtered["data"][0]["model"]["variant"], "high");
    assert_eq!(filtered["data"][1]["id"], replacement);
    assert_eq!(filtered["data"][1]["parentID"], first);
    assert_eq!(read(&repo, "?limit=3")?, message_page(&session, 3, None)?);
    let part = session.path().to_owned();
    drop(session);
    let mut contents = fs::read(&part)?;
    contents.extend_from_slice(b"{");
    fs::write(&part, &contents)?;
    assert!(read(&repo, "?limit=1").is_err());
    assert_eq!(fs::read(part)?, contents);
    Ok(())
}

#[test]
fn native_message_pages_match_client_parsers() -> Result<()> {
    use gcode_sessions::projection::{message_page, messages, session_info, summary, todos};
    use std::process::{Command, Stdio};
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    session.append(Body::ModelChange {
        provider: "provider".into(),
        model_id: "chosen".into(),
    })?;
    session.append(Body::ThinkingLevelChange {
        thinking_level: "high".into(),
    })?;
    let turn = record(
        &mut session,
        &Message::User {
            text: "新需求".into(),
            images: vec![Image {
                media_type: "image/png".into(),
                data: "iVBORw0KGgo=".into(),
            }],
        },
    )?;
    let entry = record(
        &mut session,
        &Message::Assistant(Reply {
            calls: vec![ToolCall {
                id: "todo1".into(),
                name: "todo".into(),
                arguments: json!({"action":"add","text":"检查历史"}),
            }],
            text: "正在检查".into(),
            thinking: "先规划".into(),
            usage: Usage {
                input: Some(100),
                output: Some(20),
                reasoning: Some(7),
                cache_read: Some(11),
                cache_write: Some(2),
                cache_write_1h: None,
            },
            ..Reply::default()
        }),
    )?;
    session.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"entry":entry,"turn":turn,"usd":0.05,"model":"chosen"}),
    })?;
    session.append(Body::Custom{
        custom_type:"gcode.usage".into(),
        data:json!({"entry":"child:1","turn":turn,"usd":0.02,"model":"second","childSessionId":"child"}),
    })?;
    record(
        &mut session,
        &Message::ToolResult {
            id: "todo1".into(),
            content: "ok".into(),
            is_error: false,
            images: vec![],
        },
    )?;
    session.append(Body::Custom {
        custom_type: "gcode.progress".into(),
        data: json!({"todos":[{"id":1,"text":"检查历史","done":true}],"steps":[]}),
    })?;
    record(
        &mut session,
        &Message::Assistant(Reply {
            text: "完成".into(),
            ..Reply::default()
        }),
    )?;
    let all = messages(&session)?;
    assert_eq!(all.len(), 3);
    let recent = message_page(&session, 2, None)?;
    let cursor = recent["cursor"]["next"].as_str().unwrap();
    assert_eq!(cursor, entry);
    let older = message_page(&session, 2, Some(cursor))?;
    assert_eq!(older["data"][0]["info"]["id"], turn);
    assert!(older["cursor"]["next"].is_null());
    assert!(message_page(&session, 2, Some("unknown")).is_err());
    let row = summary(&repo.list(None, false, "", 0, 1)?.items[0])?;
    let tasks = todos(&session)?;
    assert_eq!(tasks[0]["content"], "检查历史");
    assert_eq!(all[1]["info"]["tokens"]["output"], 13);
    assert_eq!(all[1]["info"]["cost"], 0.07);
    assert_eq!(all[1]["info"]["childUsage"][0]["usd"], 0.02);
    let search = repo
        .route("GET", "/api/gcode/content-search?q=检查", &json!({}))
        .unwrap()?;
    let data = json!({"search":search,"recent":recent,"older":older,"root":session_info(&session)?,"row":row,"tasks":tasks});
    let mut child=Command::new("bun").args(["-e",r#"
import {messagesFrom,sessionsFrom} from './packages/nsh/model.ts';
import {createTasksProjection} from './packages/nsh/chat-tasks-model.ts';
import assert from 'node:assert/strict';
import {searchMessagesFrom} from './packages/nsh/projects-search-core.ts';
const {recent,older,root,row,tasks,search} = await Bun.stdin.json();
const newer=messagesFrom(recent,false,2);
assert.equal(newer.complete,false);
const rows=messagesFrom(older,false,2).messages.concat(newer.messages);
assert.deepEqual(rows.map(r=>r.text),['新需求','正在检查','完成']);
assert.equal(rows[0].files[0].mime,'image/png');
assert.equal(rows[1].tools[0].state.output,'ok');
assert.equal(rows[1].reasoning,'先规划');
assert.equal(searchMessagesFrom(search)[0].messageID,rows[1].id);
assert.equal(rows[1].modelID,'chosen');
assert.equal(rows[1].variant,'high');
assert.deepEqual(createTasksProjection()(rows),tasks);
const [session]=sessionsFrom({available:true,directories:[{directory:root.directory,sessions:[row]}]});
assert.equal(session.title,'新需求');
assert.equal(session.id,root.id);
"#]).current_dir(concat!(env!("CARGO_MANIFEST_DIR"),"/../..")).stdin(Stdio::piped()).spawn()?;
    serde_json::to_writer(child.stdin.take().unwrap(), &data)?;
    assert!(child.wait()?.success());
    Ok(())
}

#[test]
fn repository_rotates_active_sessions_and_restarts_across_data_roots() -> Result<()> {
    let scratch = Scratch::create()?;
    let dir = scratch.0.join("配置");
    let new = scratch.0.join("新目录");
    let repo = Repository::open(&dir)?;
    let mut active = repo.create(&scratch.0)?;
    let id = active.header().id.clone();
    let first = active.append_message(json!({"role":"user","content":"part1"}))?;
    let path = active.path().to_owned();
    let original = fs::read(&path)?;
    repo.set_data_dir(&new)?;
    assert!(repo.set_data_dir(&path).is_err());
    assert_eq!(repo.data_dir(), new);
    active.append_message(json!({"role":"assistant","content":"part2"}))?;
    assert!(active.path().starts_with(&new));
    assert!(!fs::read_to_string(active.path())?.contains("part1"));
    assert_eq!(repo.resolve(&id)?, active.path());
    let second = active.path().to_owned();
    let copy = active.clone_branch()?;
    assert!(copy.path().starts_with(&new));
    assert_eq!(
        copy.header().parent_session.as_deref(),
        Some(path.as_path())
    );
    assert_eq!(copy.entries().len(), 2);
    assert_eq!(repo.list(None, false, "part2", 0, 30)?.total, 2);
    assert!(repo.resume(&id).is_err());
    drop(active);
    drop(repo);
    let repo = Repository::open(&dir)?;
    assert_eq!(repo.data_dir(), new);
    let mut resumed = repo.resume(&id)?;
    assert_eq!(resumed.entries().len(), 2);
    repo.set_data_dir(&dir)?;
    resumed.append_message(json!({"role":"user","content":"part3"}))?;
    assert!(resumed.path().starts_with(&dir));
    assert_ne!(resumed.path(), path);
    assert_eq!(fs::read(&path)?, original);
    drop(resumed);
    let mut reopened = repo.resume(&id)?;
    assert_eq!(history(&reopened)?.len(), 3);
    reopened.switch_to(Some(&first))?;
    drop(reopened);
    assert_eq!(history(&repo.resume(&id)?)?.len(), 1);
    assert!(Session::open(&path).is_err());
    let latest = repo.resolve(&id)?;
    let backup = latest.with_extension("unavailable");
    fs::rename(&latest, &backup)?;
    assert!(repo.resume(&id).is_err());
    assert_eq!(repo.list(None, false, "", 0, 10)?.errors.len(), 1);
    fs::rename(backup, latest)?;
    fs::rename(&second, second.with_extension("unavailable"))?;
    assert!(repo.resume(&id).is_err());
    let page = repo.list(None, false, "", 0, 10)?;
    assert_eq!(page.errors.len(), 1);
    assert_eq!(page.total, 1);
    Ok(())
}

#[test]
fn archive_and_restore_notify_only_the_changed_session_after_success() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    session.rename("original")?;
    session.append_message(json!({"role":"user","content":"first"}))?;
    let id = session.header().id.clone();
    let directory = session.header().cwd.clone();
    drop(session);
    let path = format!("/api/gcode/sessions/{id}/archive");
    let events = std::cell::RefCell::new(Vec::new());
    let send = |at: i64, expected: i64| {
        let body = json!({"archivedAt":at,"expectedArchivedAt":expected});
        repo.route_with_events("PUT", &path, &body, |dir, event| {
            events.borrow_mut().push((dir.to_owned(), event));
        })
        .unwrap()
    };
    let archived = send(1234, 0)?;
    assert_eq!(archived["session"]["time"]["archived"], 1234);
    assert_eq!(events.borrow().len(), 1);
    assert_eq!(
        send(0, 999).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(send(-1, 1234).is_err());
    assert_eq!(events.borrow().len(), 1);
    repo.rename(&id, "renamed while archived")?;
    let restored = send(0, 1234)?;
    assert_eq!(restored["session"]["title"], "renamed while archived");
    assert!(restored["session"]["time"].get("archived").is_none());
    let events = events.into_inner();
    assert_eq!(events.len(), 2);
    assert_ne!(events[0].1["id"], events[1].1["id"]);
    assert_eq!(events[0].1["properties"]["archivedAt"], 1234);
    assert!(events[0].1["properties"].get("session").is_none());
    assert_eq!(events[1].1["properties"]["archivedAt"], 0);
    assert_eq!(events[1].1["properties"]["session"], restored["session"]);
    for (dir, event) in events {
        assert_eq!(PathBuf::from(&dir), directory);
        assert_eq!(event["type"], "gcode:session-index-changed");
        assert_eq!(event["properties"]["sessionID"], id);
        assert_eq!(event["properties"]["directory"], dir);
        assert!(event["created"].is_i64());
        assert_eq!(event["properties"]["occurredAt"], event["created"]);
    }
    let copies = std::cell::RefCell::new(Vec::new());
    let copy = repo
        .route_with_events(
            "POST",
            &format!("/api/session/{id}/clone"),
            &json!({}),
            |_, event| copies.borrow_mut().push(event),
        )
        .unwrap()?;
    let copies = copies.into_inner();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0]["type"], "gcode:session-index-changed");
    assert_eq!(copies[0]["properties"]["sessionID"], copy["id"]);
    assert!(copies[0]["properties"].get("archivedAt").is_none());
    Ok(())
}

#[test]
fn archived_revert_times_match_list_and_detail_across_restart() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    let id = session.header().id.clone();
    let path = session.path().to_owned();
    let user = session.append_message(json!({"role":"user","content":"first"}))?;
    session.archive(true)?;
    drop(session);
    let mut legacy = Vec::new();
    for line in fs::read_to_string(&path)?.lines() {
        let mut row: serde_json::Value = serde_json::from_str(line)?;
        row["timestamp"] = json!("2020-01-01T00:00:00.000Z");
        serde_json::to_writer(&mut legacy, &row)?;
        legacy.push(b'\n');
    }
    fs::write(path, legacy)?;
    let detail = format!("/api/session/{id}");
    let check = |repo: &Repository| -> Result<serde_json::Value> {
        let info = repo.route("GET", &detail, &json!({})).unwrap()?;
        let page = repo
            .route("GET", "/api/session?archived=true&limit=1", &json!({}))
            .unwrap()?;
        assert_eq!(page["data"][0]["id"], id);
        assert_eq!(info["time"]["archived"], 1_577_836_800_000_i64);
        assert!(info["time"]["updated"].as_i64().unwrap() > 1_577_836_800_000);
        assert_eq!(info["time"], page["data"][0]["time"]);
        Ok(info)
    };
    repo.route(
        "POST",
        &format!("{detail}/revert/stage"),
        &json!({"messageID":user}),
    )
    .unwrap()?;
    assert_eq!(check(&repo)?["revert"]["messageID"], user);
    let committed = repo
        .route("POST", &format!("{detail}/revert/commit"), &json!({}))
        .unwrap()?;
    assert_eq!(committed["time"], check(&repo)?["time"]);
    drop(repo);
    let reopened = Repository::open(&scratch.0)?;
    assert_eq!(committed["time"], check(&reopened)?["time"]);
    Ok(())
}

#[test]
fn archive_rejects_wrong_directory_before_mutation_or_notification() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let session = repo.create(&scratch.0)?;
    let id = session.header().id.clone();
    let directory = session.header().cwd.clone();
    drop(session);
    let path = format!("/api/gcode/sessions/{id}/archive");
    let put = |route: &str, body: serde_json::Value| {
        repo.route_with_events("PUT", route, &body, |_, _| panic!("unexpected event"))
            .unwrap()
            .unwrap_err()
    };
    let wrong = directory.join("other");
    assert_eq!(
        put(&path, json!({"archivedAt":1234,"directory":wrong})).kind(),
        std::io::ErrorKind::InvalidInput
    );
    repo.route(
        "PUT",
        &path,
        &json!({"archivedAt":1234,"directory":directory}),
    )
    .unwrap()?;
    let count = repo.snapshot(&id)?.entries().len();
    for value in [json!(wrong), json!(null), json!(""), json!(42)] {
        let body = json!({"archivedAt":0,"expectedArchivedAt":1234,"directory":value});
        assert_eq!(put(&path, body).to_string(), "session directory mismatch");
    }
    for query in ["directory=other", "location[directory]=other"] {
        let body = json!({"archivedAt":0,"directory":directory});
        assert_eq!(
            put(&format!("{path}?{query}"), body).to_string(),
            "session directory mismatch"
        );
    }
    assert_eq!(repo.snapshot(&id)?.entries().len(), count);
    let restore = json!({"archivedAt":0,"expectedArchivedAt":1234,"directory":directory});
    let response = repo.route("PUT", &path, &restore).unwrap()?;
    assert!(response["session"]["time"]["archived"].is_null());
    Ok(())
}

#[test]
fn archive_millis_survive_rename_restart_and_conditional_restore() -> Result<()> {
    use std::io::ErrorKind;

    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let session = repo.create(&scratch.0)?;
    let id = session.header().id.clone();
    let directory = session.header().cwd.clone();
    drop(session);
    let archive = format!("/api/gcode/sessions/{id}/archive");
    let detail = format!("/api/session/{id}");
    let archived = "/api/session?archived=true";
    let stamp = 1_709_345_678_901_i64;
    let request = json!({"archivedAt":stamp,"expectedArchivedAt":0,"directory":directory});
    let response = repo.route("PUT", &archive, &request).unwrap()?;
    assert_eq!(response["session"]["time"]["archived"], stamp);
    repo.rename(&id, "renamed after archive")?;
    let page = repo.route("GET", archived, &json!({})).unwrap()?;
    assert_eq!(page["data"][0]["time"]["archived"], stamp);
    drop(repo);

    let repo = Repository::open(&scratch.0)?;
    let info = repo.route("GET", &detail, &json!({})).unwrap()?;
    assert_eq!(info["id"], id);
    assert_eq!(info["directory"], json!(directory));
    assert_eq!(info["time"]["archived"], stamp);
    assert_eq!(
        repo.route("GET", archived, &json!({})).unwrap()?["data"][0]["time"]["archived"],
        stamp
    );
    let entries = repo.snapshot(&id)?.entries().len();
    for body in [
        request,
        json!({"archivedAt":0,"expectedArchivedAt":stamp+1}),
    ] {
        let error = repo.route("PUT", &archive, &body).unwrap().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), "session archive changed");
    }
    for body in [
        json!({}),
        json!({"archivedAt":-1}),
        json!({"archivedAt":1.5}),
        json!({"archivedAt":8_640_000_000_000_001_i64}),
        json!({"archivedAt":0,"expectedArchivedAt":null}),
    ] {
        let error = repo.route("PUT", &archive, &body).unwrap().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
    assert_eq!(repo.snapshot(&id)?.entries().len(), entries);
    let restore = json!({"archivedAt":0,"expectedArchivedAt":stamp,"directory":directory});
    let response = repo.route("PUT", &archive, &restore).unwrap()?;
    assert!(response["session"]["time"]["archived"].is_null());
    drop(repo);

    let repo = Repository::open(&scratch.0)?;
    let info = repo.route("GET", &detail, &json!({})).unwrap()?;
    assert!(info["time"]["archived"].is_null());
    assert_eq!(repo.list(None, true, "", 0, 1)?.total, 0);
    repo.archive(&id, true)?;
    let legacy = repo.route("GET", &detail, &json!({})).unwrap()?;
    let stamp = legacy["time"]["archived"].as_i64().unwrap();
    assert!(stamp > 0);
    repo.rename(&id, "legacy archive")?;
    assert_eq!(
        repo.list(None, true, "", 0, 1)?.items[0].archived_at,
        Some(stamp)
    );
    let response = repo
        .route("PUT", &archive, &json!({"archivedAt":0}))
        .unwrap()?;
    assert!(response["session"]["time"]["archived"].is_null());
    let mut damaged = repo.create(&scratch.0)?;
    let detail = format!("/api/session/{}", damaged.header().id);
    damaged.append(Body::Custom {
        custom_type: "gcode.archive".into(),
        data: json!(-1),
    })?;
    drop(damaged);
    let error = repo.route("GET", &detail, &json!({})).unwrap().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    Ok(())
}

#[test]
fn listing_search_archive_and_paging_tolerate_unrelated_failures() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let dir = scratch.0.join("目录");
    fs::create_dir_all(&dir)?;
    let mut active = repo.create(&dir)?;
    let id = active.header().id.clone();
    record(
        &mut active,
        &Message::User {
            text: "寻找示例".into(),
            images: vec![],
        },
    )?;
    assert_eq!(
        repo.list(Some(&dir), false, "", 0, 1)?.items[0].name,
        "寻找示例"
    );
    active.rename("新名称")?;
    assert_eq!(
        repo.list(Some(&dir), false, "", 0, 1)?.items[0].name,
        "新名称"
    );
    active.archive(true)?;
    drop(active);
    assert_eq!(repo.list(None, true, "寻找", 0, 10)?.total, 1);
    assert_eq!(repo.list(None, false, "", 0, 10)?.total, 0);
    repo.archive(&id, false)?;
    repo.rename(&id, "Test Name")?;
    assert!(repo.rename(&id, " ").is_err());
    assert_eq!(
        repo.list(None, false, "test", 0, 5)?.items[0].name,
        "Test Name"
    );
    assert!(repo.resolve("../escape").is_err());
    let mut other = repo.create(&scratch.0)?;
    other.rename("other")?;
    let broken = repo.create(&scratch.0)?;
    let path = broken.path().to_owned();
    drop(broken);
    fs::write(path, b"{")?;
    let first = repo.list(None, false, "", 0, 1)?;
    let second = repo.list(None, false, "", 1, 1)?;
    assert_eq!(first.total, 2);
    assert_ne!(first.items[0].id, second.items[0].id);
    assert_eq!(first.errors.len(), 1);
    assert_eq!(repo.list(Some(&dir), false, "", 0, 1)?.items[0].id, id);
    assert_eq!(
        repo.list(Some(&scratch.0), false, "", 0, 1)?.items[0].id,
        other.header().id
    );
    Ok(())
}

fn base_request() -> Request {
    Request {
        model: "selected".into(),
        system: "coding".into(),
        messages: vec![],
        tools: vec![],
        max_output: 4096,
        effort: Some("medium".into()),
    }
}

fn prompt(request: &Request) -> &str {
    let [Message::User { text, .. }] = &request.messages[..] else {
        panic!("expected one user request")
    };
    text
}

#[test]
fn compaction_split_omits_thinking_and_pairs_tool_results() -> Result<()> {
    let scratch = Scratch::create()?;
    let mut s = scratch.start()?;
    let base = base_request();
    let settings = Settings {
        reserve_tokens: 10,
        keep_recent_tokens: 10,
    };
    let first = s.append_message(json!({"role":"user","content":"first request"}))?;
    s.append_message(json!({"role":"assistant","content":"done"}))?;
    s.append_message(json!({"role":"user","content":"second request"}))?;
    record(
        &mut s,
        &Message::Assistant(Reply {
            thinking: "private reasoning".into(),
            calls: vec![ToolCall {
                id: "a".into(),
                name: "read".into(),
                arguments: json!({"path":"docs.md"}),
            }],
            ..Reply::default()
        }),
    )?;
    record(
        &mut s,
        &Message::ToolResult {
            id: "a".into(),
            content: "😀".repeat(1300),
            is_error: false,
            images: vec![Image {
                media_type: "image/png".into(),
                data: "dG9vbC1pbWFnZQ==".into(),
            }],
        },
    )?;
    let estimated = prepare(
        &s,
        &base,
        Trigger::Automatic {
            context_window: 1800,
        },
        settings,
    )?
    .unwrap();
    assert!((1850..1900).contains(&estimated.tokens_before));
    let leaf = record(
        &mut s,
        &Message::Assistant(Reply {
            text: "Done".into(),
            usage: Usage {
                input: Some(600),
                output: Some(300),
                cache_write: Some(100),
                ..Usage::default()
            },
            ..Reply::default()
        }),
    )?;
    assert!(prepare(
        &s,
        &base,
        Trigger::Automatic {
            context_window: 1010
        },
        settings
    )?
    .is_none());
    let plan = prepare(
        &s,
        &base,
        Trigger::Automatic {
            context_window: 1009,
        },
        settings,
    )?
    .unwrap();
    assert_eq!(plan.tokens_before, 1000);
    assert_eq!(plan.first_kept_entry_id, leaf);
    let history_request = plan.history_request.unwrap();
    assert_eq!(history_request.max_output, 4096);
    assert_eq!(history_request.effort, base.effort);
    assert!(history_request.tools.is_empty());
    assert!(prompt(&history_request).contains("first request"));
    assert!(!prompt(&history_request).contains("second request"));
    let prefix = plan.prefix_request.unwrap();
    assert!(prompt(&prefix).contains("second request"));
    assert!(prompt(&prefix).contains("read(path=\"docs.md\")"));
    assert!(prompt(&prefix).contains("600 more characters truncated"));
    assert!(!prompt(&prefix).contains("dG9vbC1pbWFnZQ=="));
    assert!(!prompt(&prefix).contains("private reasoning"));
    assert_eq!(s.leaf().unwrap().id, leaf);
    s.switch_to(Some(&first))?;
    assert!(prepare(&s, &base, Trigger::Manual, settings)?.is_none());
    Ok(())
}

#[test]
fn repeated_compaction_uses_only_last_summary_and_kept_tail() -> Result<()> {
    let scratch = Scratch::create()?;
    let mut s = scratch.start()?;
    let base = base_request();
    let settings = Settings {
        reserve_tokens: 10,
        keep_recent_tokens: 1,
    };
    s.append_message(json!({"role":"user","content":"expired"}))?;
    let retained = s.append_message(json!({"role":"user","content":"retained"}))?;
    s.append(Body::Compaction {
        summary: "prior".into(),
        first_kept_entry_id: retained,
        tokens_before: 1000,
        extra: Default::default(),
    })?;
    assert!(prepare(&s, &base, Trigger::Manual, settings)?.is_none());
    let latest = s.append_message(json!({"role":"user","content":"latest"}))?;
    let plan = prepare(&s, &base, Trigger::Manual, settings)?.unwrap();
    assert_eq!(plan.first_kept_entry_id, latest);
    assert!(plan.prefix_request.is_none());
    let req = plan.history_request.unwrap();
    assert!(prompt(&req).contains("<previous-summary>\nprior\n</previous-summary>"));
    assert!(prompt(&req).contains("retained"));
    assert!(!prompt(&req).contains("expired"));
    assert!(!prompt(&req).contains("[User]: latest"));
    s.append(Body::Compaction {
        summary: "second".into(),
        first_kept_entry_id: latest,
        tokens_before: 100,
        extra: Default::default(),
    })?;
    let path = s.path().to_owned();
    drop(s);
    let restored = Session::open(&path)?;
    let projected = history(&restored)?;
    assert_eq!(projected.len(), 2);
    assert!(
        matches!(&projected[0], Message::User{text,..} if text.contains("second") && !text.contains("prior"))
    );
    assert!(matches!(&projected[1], Message::User{text,..} if text=="latest"));
    Ok(())
}

#[test]
fn recover_unfinished_delegation_once_without_replaying_user_input() -> Result<()> {
    use gcode_sessions::projection::{message_page, messages};
    for child_first in [true, false] {
        let scratch = Scratch::create()?;
        let repo = Repository::open(&scratch.0)?;
        let mut parent = repo.create(&scratch.0)?;
        let mut child = repo.create(&scratch.0)?;
        let parent_id = parent.header().id.clone();
        let child_id = child.header().id.clone();
        child.set_parent(&parent_id, "worker")?;
        let turn = parent.append_message(json!({"role":"user","content":"parallel"}))?;
        record(
            &mut parent,
            &Message::Assistant(Reply {
                calls: vec![ToolCall {
                    id: "parallel".into(),
                    name: "delegate".into(),
                    arguments: json!({}),
                }],
                ..Default::default()
            }),
        )?;
        parent.append(Body::Custom {
            custom_type: "gcode.child.start".into(),
            data: json!({"sessionId":child_id,"turn":turn,"id":"task-1","model":"chosen"}),
        })?;
        let user = child.append_message(json!({"role":"user","content":"inspect project"}))?;
        let observer = Repository::open(&scratch.0)?;
        assert_eq!(messages(&observer.snapshot(&child_id)?)?.len(), 1);
        assert_eq!(observer.snapshot(&parent_id)?.entries().len(), 3);
        drop(child);
        assert_eq!(messages(&observer.snapshot(&child_id)?)?.len(), 1);
        drop(parent);
        drop(observer);
        drop(repo);
        let restarted = Repository::open(&scratch.0)?;
        if child_first {
            assert!(restarted.snapshot(&child_id)?.rename("read only").is_err());
        } else {
            drop(restarted.resume(&parent_id)?);
        }
        let child = restarted.snapshot(&child_id)?;
        let rows = messages(&child)?;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"], user);
        assert_eq!(rows[1]["type"], "idle");
        assert_eq!(rows[1]["outcome"], "interrupted");
        assert_eq!(history(&child)?.len(), 1);
        let newest = message_page(&child, 1, None)?;
        let cursor = newest["cursor"]["next"].as_str().unwrap();
        assert_eq!(
            message_page(&child, 1, Some(cursor))?["data"][0]["id"],
            user
        );
        let parent = restarted.snapshot(&parent_id)?;
        assert_eq!(messages(&parent)?[1]["finish"], "interrupted");
        assert!(
            matches!(&parent.leaf().unwrap().body, Body::Custom{custom_type,data}
            if custom_type == "gcode.child.end" && data["status"]=="interrupted" && data["sessionId"]==child_id)
        );
        let reopened = Repository::open(&scratch.0)?;
        assert_eq!(reopened.resume(&parent_id)?.entries().len(), 4);
        let mut resumed = reopened.resume(&child_id)?;
        assert_eq!(resumed.entries().len(), 3);
        resumed.append_message(json!({"role":"user","content":"continue"}))?;
        drop(resumed);
        assert_eq!(reopened.snapshot(&child_id)?.entries().len(), 4);
    }
    Ok(())
}

#[test]
fn explicit_delegation_outcomes_survive_restart() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut parent = repo.create(&scratch.0)?;
    let turn = parent.append_message(json!({"role":"user","content":"parallel"}))?;
    let mut ids = Vec::new();
    for status in ["failed", "stopped", "completed"] {
        let mut child = repo.create(&scratch.0)?;
        let sid = child.header().id.clone();
        child.set_parent(&parent.header().id, "worker")?;
        child.append_message(json!({"role":"user","content":status}))?;
        for action in ["start", "end"] {
            parent.append(Body::Custom {
                custom_type: format!("gcode.child.{action}"),
                data: json!({"sessionId":sid,"turn":turn,"id":status,"status":status}),
            })?;
        }
        ids.push(sid);
    }
    let id = parent.header().id.clone();
    drop(parent);
    let reopened = Repository::open(&scratch.0)?;
    for sid in ids {
        assert_eq!(reopened.snapshot(&sid)?.entries().len(), 2);
    }
    assert_eq!(reopened.snapshot(&id)?.entries().len(), 7);
    Ok(())
}

#[test]
fn restore_multimodal_reply_and_interrupt_only_unfinished_calls() -> Result<()> {
    let scratch = Scratch::create()?;
    let mut session = scratch.start()?;
    let path = session.path().to_owned();
    let input = [
        Message::User {
            text: "图片\n问题".into(),
            images: vec![Image {
                media_type: "image/png".into(),
                data: "iVBORw0KGgo=".into(),
            }],
        },
        Message::Assistant(Reply {
            text: "检查文件".into(),
            thinking: "先读取".into(),
            replay: Some((
                Protocol::Anthropic,
                vec![json!({"type":"thinking","signature":"example"})],
            )),
            usage: Usage {
                cache_read: Some(123),
                ..Usage::default()
            },
            calls: ["one", "two"]
                .map(|id| ToolCall {
                    id: id.into(),
                    name: "read".into(),
                    arguments: json!({"path":id}),
                })
                .to_vec(),
            truncated: false,
        }),
        Message::ToolResult {
            id: "two".into(),
            content: "done".into(),
            is_error: false,
            images: vec![Image {
                media_type: "image/png".into(),
                data: "dG9vbC1pbWFnZQ==".into(),
            }],
        },
    ];
    for message in &input {
        record(&mut session, message)?;
    }
    drop(session);
    let mut session = Session::open(&path)?;
    let recovered = history(&session)?;
    let rows = gcode_sessions::projection::messages(&session)?;
    assert_eq!(
        rows[1]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|part| part["callID"] == "two")
            .unwrap()["state"]["output"],
        "done"
    );
    assert!(!serde_json::to_string(&rows)?.contains("dG9vbC1pbWFnZQ=="));
    assert_eq!(recovered.len(), 4);
    assert_eq!(
        serde_json::to_value(&recovered[..2])?,
        serde_json::to_value(&input[..2])?
    );
    assert!(matches!(&recovered[2], Message::ToolResult{id,is_error:true,..} if id=="one"));
    assert_eq!(
        serde_json::to_value(&recovered[3])?,
        serde_json::to_value(&input[2])?
    );
    assert_eq!(session.entries().len(), 3);
    let boundary = session.leaf().unwrap().id.clone();
    record(&mut session, &input[2])?;
    assert!(history(&session).is_err());
    session.switch_to(Some(&boundary))?;
    let kept = record(
        &mut session,
        &Message::User {
            text: "continue".into(),
            images: vec![],
        },
    )?;
    assert_eq!(history(&session)?.len(), 5);
    let resumed_copy = session.clone_branch()?;
    assert_eq!(
        serde_json::to_value(history(&resumed_copy)?)?,
        serde_json::to_value(history(&session)?)?
    );
    session.append(Body::Compaction {
        summary: "summary".into(),
        first_kept_entry_id: kept,
        tokens_before: 123,
        extra: Default::default(),
    })?;
    drop(session);
    let session = Session::open(&path)?;
    let compacted = history(&session)?;
    assert_eq!(compacted.len(), 2);
    assert!(matches!(&compacted[0],Message::User{text,..} if text.contains("<summary>")));
    assert!(matches!(&compacted[1],Message::User{text,..} if text=="continue"));
    assert_eq!(history(&session.clone_branch()?)?.len(), 2);
    assert_eq!(session.branch().len(), 5);
    assert_eq!(session.entries().len(), 6);
    Ok(())
}
impl Scratch {
    fn create() -> Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "gcode-会话 测试-{}-{}",
            std::process::id(),
            getrandom::u64().unwrap()
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
    fn start(&self) -> Result<Session> {
        Session::create(&self.0.join("sessions"), &self.0)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn revert_changes_only_the_persistent_conversation_cursor() -> Result<()> {
    let scratch = Scratch::create()?;
    let code = scratch.0.join("source.txt");
    let mut session = scratch.start()?;
    let path = session.path().to_owned();
    let question = json!({"role":"user","content":"创建文件"});
    let a = session.append_message(question.clone())?;
    fs::write(&code, "created")?;
    let b = session.append_message(json!({"role":"assistant","content":"已创建"}))?;
    assert!(session.revert_to(&b).is_err());
    assert_eq!(session.revert_to(&a)?, question);
    drop(session);
    let mut session = Session::open(&path)?;
    assert!(session.branch().is_empty());
    assert_eq!(session.entries().len(), 2);
    let c = session.append_message(json!({"role":"user","content":"另一条分支"}))?;
    assert!(session.revert_to(&a).is_err());
    session.switch_to(Some(&b))?;
    drop(session);
    let mut session = Session::open(&path)?;
    assert_eq!(session.branch().len(), 2);
    assert_eq!(session.leaf().unwrap().id, b);
    session.switch_to(Some(&c))?;
    assert_eq!(session.branch().len(), 1);
    assert_eq!(fs::read_to_string(code)?, "created");
    Ok(())
}

#[test]
fn exact_tree_navigation_round_trips_across_pages_without_rewriting_drafts() -> Result<()> {
    use std::io::ErrorKind;
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    let sid = session.header().id.clone();
    let route = |method: &str, suffix: &str, body: serde_json::Value| {
        repo.route(method, &format!("/api/session/{sid}/{suffix}"), &body)
            .unwrap()
    };
    let jump = |leaf: Option<&str>, expected: Option<&str>| {
        route(
            "POST",
            "branch",
            json!({"leafID":leaf,"expectedLeafID":expected}),
        )
    };
    let title = session.append(Body::SessionInfo {
        name: "Branches".into(),
    })?;
    let question = session.append_message(json!({"role":"user","content":[
        {"type":"text","text":"   你好\n"},
        {"type":"image","mimeType":"image/png","data":"SECRET_IMAGE"},
        {"type":"text","text":"  跨页"}
    ]}))?;
    let call = session.append_message(json!({"role":"assistant","content":[
        {"type":"thinking","thinking":"SECRET_THINKING"},
        {"type":"text","text":"🦀".repeat(500)},
        {"type":"toolCall","id":"first","name":"read","arguments":{"path":"SECRET_PATH"}},
        {"type":"toolCall","id":"second","name":"ls","arguments":{}}
    ]}))?;
    let result = |id: &str| json!({"role":"toolResult","toolCallId":id,"content":"SECRET_RESULT"});
    let partial = session.append_message(result("second"))?;
    let tree = route("GET", "tree?limit=1", json!({}))?;
    assert_eq!(tree["leafID"], partial);
    let page = |cursor: &str| route("GET", &format!("tree?limit=1&cursor={cursor}"), json!({}));
    assert_eq!(page(&question)?["data"][0]["navigable"], false);
    let path = session.path().to_owned();
    let bytes = fs::read(&path)?;
    assert_eq!(
        jump(None, Some(&partial)).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(fs::read(&path)?, bytes);
    let complete = session.append_message(result("first"))?;
    let answer = session.append_message(json!({"role":"assistant","content":"done"}))?;
    let original = session.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"entry":answer}),
    })?;
    drop(session);
    let mut cursor = title;
    for expected in [&question, &call, &partial, &complete, &answer, &original] {
        let next = page(&cursor)?;
        assert_eq!(next["leafID"], original);
        assert!(!next.to_string().contains("SECRET_"));
        let item = &next["data"][0];
        assert_eq!(item["id"], *expected);
        assert_eq!(item["onBranch"], true);
        if expected == &question {
            assert_eq!(item["preview"], "你好 跨页");
            assert_eq!(item["leafID"], question);
        } else if expected == &call {
            assert_eq!(item["navigable"], true);
            assert_eq!(item["leafID"], complete);
            assert_eq!(item["preview"].as_str().unwrap().chars().count(), 160);
            assert!(item["preview"].as_str().unwrap().ends_with('…'));
        } else if expected == &answer {
            assert_eq!(item["leafID"], original);
        } else {
            assert!(item.get("preview").is_none());
        }
        if expected == &original {
            assert!(next["cursor"]["next"].is_null());
        } else {
            assert_eq!(next["cursor"]["next"], *expected);
        }
        cursor = expected.clone();
    }
    for bad in [
        json!({"leafID":question}),
        json!({"leafID":question,"entryID":question,"expectedLeafID":original}),
        json!({"leafID":question,"expectedLeafID":false}),
        json!({"leafID":partial,"expectedLeafID":original}),
        json!({"leafID":call,"expectedLeafID":original}),
    ] {
        assert_eq!(
            route("POST", "branch", bad).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }
    let exact = jump(Some(&question), Some(&original))?;
    assert_eq!(exact["leafID"], question);
    assert!(exact.get("editorText").is_none() && exact.get("editorFiles").is_none());
    let before = fs::read(&path)?;
    for bad in [
        json!({"leafID":null,"expectedLeafID":original}),
        json!({"entryID":question,"expectedLeafID":null}),
    ] {
        let failure = repo
            .route_with_events(
                "POST",
                &format!("/api/session/{sid}/branch"),
                &bad,
                |_, _| panic!("conflict emitted a change"),
            )
            .unwrap()
            .unwrap_err();
        assert_eq!(failure.kind(), ErrorKind::AlreadyExists);
    }
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(jump(Some(&complete), Some(&question))?["leafID"], complete);
    assert!(jump(None, Some(&complete))?["leafID"].is_null());
    assert_eq!(jump(Some(&original), None)?["leafID"], original);
    let restored = Repository::open(&scratch.0)?.snapshot(&sid)?;
    assert_eq!(restored.leaf().unwrap().id, original);
    assert_eq!(restored.entries().len(), 7);
    drop(restored);
    let draft = route(
        "POST",
        "branch",
        json!({"entryID":question,"expectedLeafID":original}),
    )?;
    assert_eq!(draft["editorText"], "   你好\n  跨页");
    assert_eq!(
        draft["editorFiles"][0]["url"],
        "data:image/png;base64,SECRET_IMAGE"
    );
    assert_eq!(draft["leafID"], tree["data"][0]["id"]);
    assert_eq!(
        jump(Some(&original), draft["leafID"].as_str())?["leafID"],
        original
    );
    Ok(())
}

#[test]
fn navigate_native_tree_restores_branch_state_and_rejects_partial_tools() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let file = scratch.0.join("code.rs");
    fs::write(&file, "latest")?;
    let mut session = repo.create(&scratch.0)?;
    let sid = session.header().id.clone();
    let send = |method: &str, suffix: &str, body: serde_json::Value| {
        repo.route(method, &format!("/api/session/{sid}/{suffix}"), &body)
            .unwrap()
    };
    let switch = |entry: &str| send("POST", "branch", json!({"entryID":entry}));
    let model = |id: &str| Body::ModelChange {
        provider: "local".into(),
        model_id: id.into(),
    };
    let task = |text: &str| Body::Custom {
        custom_type: "gcode.progress".into(),
        data: json!({"todos":[{"id":1,"text":text,"done":false}],"steps":[]}),
    };
    session.append(model("original"))?;
    session.append(Body::ThinkingLevelChange {
        thinking_level: "high".into(),
    })?;
    let parent = session.append(task("original"))?;
    let user = session.append_message(json!({"role":"user","content":[{"type":"text","text":"old"},{"type":"text","text":" input"}]}))?;
    let call = record(
        &mut session,
        &Message::Assistant(Reply {
            calls: ["one", "two"]
                .map(|id| ToolCall {
                    id: id.into(),
                    name: "read".into(),
                    arguments: json!({}),
                })
                .to_vec(),
            ..Default::default()
        }),
    )?;
    let result = |id: &str| Message::ToolResult {
        id: id.into(),
        content: "private tool output".into(),
        is_error: false,
        images: vec![],
    };
    let first_result = record(&mut session, &result("one"))?;
    let partial = session.append(task("partial"))?;
    record(&mut session, &result("two"))?;
    let original = session.append_message(json!({"role":"assistant","content":"done"}))?;
    assert!(switch(&original).is_err());
    drop(session);
    for rejected in [&first_result, &partial, &call, &"unknown".to_owned()] {
        assert!(switch(rejected).is_err());
    }
    assert_eq!(repo.snapshot(&sid)?.leaf().unwrap().id, original);
    let draft = switch(&user)?;
    assert_eq!(draft["editorText"], "old input");
    assert_eq!(draft["leafID"], parent);
    let mut branch = repo.resume(&sid)?;
    branch.append(model("alternative"))?;
    branch.append(task("other"))?;
    let edited = branch.append_message(json!({"role":"user","content":"edited"}))?;
    let alternate = branch.append_message(json!({"role":"assistant","content":"new"}))?;
    drop(branch);
    let first = send("GET", "tree?limit=3", json!({}))?;
    assert_eq!(first["cursor"]["next"], parent);
    let remaining = send("GET", &format!("tree?cursor={parent}"), json!({}))?;
    assert_eq!(remaining["leafID"], alternate);
    let rows = remaining["data"].as_array().unwrap();
    assert!(rows
        .iter()
        .any(|e| e["id"] == original && e["onBranch"] == false));
    assert!(rows
        .iter()
        .any(|e| e["id"] == edited && e["onBranch"] == true));
    assert!(!remaining.to_string().contains("private tool output"));
    assert!(send("GET", "tree?cursor=stale", json!({})).is_err());
    send(
        "POST",
        "revert/stage",
        json!({"messageID":edited,"files":false}),
    )?;
    assert_eq!(
        switch(&original).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    send("DELETE", "revert", json!({"expectedMessageID":edited}))?;
    let restored = switch(&original)?;
    assert!(restored["revert"].is_null());
    assert_eq!(restored["model"]["id"], "original");
    assert_eq!(restored["model"]["variant"], "high");
    assert_eq!(send("GET", "todo", json!({}))?[0]["content"], "partial");
    assert_eq!(
        repo.list(None, false, "", 0, 10)?.items[0].model,
        restored["model"]
    );
    let after = switch(&alternate)?;
    assert_eq!(after["model"]["id"], "alternative");
    assert_eq!(after["model"]["variant"], "high");
    assert_eq!(send("GET", "todos", json!({}))?[0]["content"], "other");
    let cold = Repository::open(&scratch.0)?;
    assert_eq!(
        cold.list(None, false, "", 0, 10)?.items[0].model,
        after["model"]
    );
    assert_eq!(cold.snapshot(&sid)?.leaf().unwrap().id, alternate);
    send("POST", "branch", json!({"entryID":null}))?;
    assert!(history(&repo.snapshot(&sid)?)?.is_empty());
    assert!(repo.list(None, false, "", 0, 10)?.items[0].model.is_null());
    assert_eq!(switch(&original)?["leafID"], original);
    assert_eq!(fs::read_to_string(file)?, "latest");
    Ok(())
}

#[test]
fn native_session_boundaries_copy_and_rewind_independently() -> Result<()> {
    use std::process::{Command, Stdio};
    let tmp = Scratch::create()?;
    let repo = Repository::open(&tmp.0)?;
    let file = tmp.0.join("working.txt");
    fs::write(&file, "keep changes")?;
    let mut session = repo.create(&tmp.0)?;
    let id = session.header().id.clone();
    let ask = session.append_message(json!({"role":"user","content":"first"}))?;
    let answer = record(
        &mut session,
        &Message::Assistant(Reply {
            text: "answer".into(),
            ..Default::default()
        }),
    )?;
    let send = |method: &str, action: &str, body: serde_json::Value| {
        repo.route(method, &format!("/api/session/{id}/{action}"), &body)
            .unwrap()
    };
    let page = send("GET", "message?limit=100&order=desc", json!({}))?;
    let mut js = Command::new("bun")
        .args([
            "-e",
            r#"
import {resolveNativeForkBoundary} from './packages/nsh/shared/sync/session-fork-boundary.ts';
const rows=(await Bun.stdin.json()).data.reverse();
console.log(JSON.stringify({before:resolveNativeForkBoundary(rows, undefined, true)}));
"#,
        ])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    serde_json::to_writer(js.stdin.take().unwrap(), &page)?;
    let result = js.wait_with_output()?;
    assert!(result.status.success());
    let request: serde_json::Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(request["before"], answer);
    let fork = send("POST", "fork", request)?;
    let fork_id = fork["id"].as_str().unwrap();
    assert_eq!(repo.snapshot(fork_id)?.leaf().unwrap().id, ask);
    let second = session.append_message(json!({"role":"user","content":"second"}))?;
    session.archive(true)?;
    drop(session);
    let clone = send("POST", "clone", json!({}))?;
    let copy = clone["id"].as_str().unwrap();
    assert!(clone["time"]["archived"].is_null());
    assert!(clone["time"]["updated"].as_i64() >= clone["time"]["created"].as_i64());
    assert_eq!(repo.list(None, false, "", 0, 10)?.items.len(), 2);
    assert!(send("POST", "fork", json!({"before":null})).is_err());
    send(
        "POST",
        "revert/stage",
        json!({"messageID":second,"files":false}),
    )?;
    send("POST", "revert/commit", json!({}))?;
    assert!(send("POST", "fork", json!({"before":second})).is_err());
    let reopened = Repository::open(&tmp.0)?;
    assert_eq!(reopened.snapshot(&id)?.leaf().unwrap().id, answer);
    assert_eq!(reopened.snapshot(fork_id)?.leaf().unwrap().id, ask);
    let copied = gcode_sessions::projection::messages(&reopened.snapshot(copy)?)?;
    assert_eq!(copied.last().unwrap()["id"], second);
    assert_eq!(fs::read_to_string(file)?, "keep changes");
    Ok(())
}

#[test]
fn pi_labels_rechain_forks_and_clones_without_orphaning_compaction() -> Result<()> {
    let scratch = Scratch::create()?;
    let mut source = scratch.start()?;
    let first = source.append_message(json!({"role":"user","content":"start"}))?;
    let mark = |target: &str, label: Option<&str>| Body::Label {
        target_id: target.into(),
        label: label.map(str::to_owned),
    };
    let old = source.append(mark(&first, Some("old")))?;
    let reply = source.append_message(json!({"role":"assistant","content":"answer"}))?;
    source.append(mark(&reply, Some("remove")))?;
    let checkpoint = source.append(Body::Compaction {
        summary: "summary".into(),
        first_kept_entry_id: old.clone(),
        tokens_before: 100,
        extra: Default::default(),
    })?;
    let edit = source.append_message(json!({"role":"user","content":"edit"}))?;
    source.switch_to(Some(&first))?;
    source.append(mark(&first, Some("updated")))?;
    source.append(mark(&reply, None))?;
    let off_path = source.append_message(json!({"role":"user","content":"other"}))?;
    source.append(mark(&off_path, Some("unrelated")))?;
    source.switch_to(Some(&edit))?;
    let source_path = source.path().to_owned();
    drop(source);
    let source = Session::open(&source_path)?;
    let before = fs::read(&source_path)?;
    let (fork, draft) = source.fork(&edit)?;
    assert_eq!(draft["content"], "edit");
    let clone = source.clone_branch()?;
    for (copy, length) in [(fork, 4), (clone, 5)] {
        let file = copy.path().to_owned();
        drop(copy);
        let mut copy = Session::open(&file)?;
        let items = copy.branch();
        assert_eq!(items.len(), length);
        assert_eq!(items[1].parent_id.as_ref(), Some(&first));
        assert_eq!(items[2].id, checkpoint);
        assert!(
            matches!(&items[2].body, Body::Compaction { first_kept_entry_id, .. } if first_kept_entry_id == &reply)
        );
        let label = items.last().unwrap();
        assert_ne!(label.id, old);
        assert!(
            matches!(&label.body, Body::Label { target_id, label: Some(value) } if *target_id == first && value == "updated")
        );
        assert_eq!(history(&copy)?.len(), length - 2);
        copy.append_message(json!({"role":"user","content":"independent"}))?;
    }
    assert_eq!(fs::read(&source_path)?, before);
    Ok(())
}

#[test]
fn draft_images_are_returned_only_for_the_selected_user_before_the_boundary() -> Result<()> {
    let tmp = Scratch::create()?;
    let repo = Repository::open(&tmp.0)?;
    let mut source = repo.create(&tmp.0)?;
    let sid = source.header().id.clone();
    source.append_message(json!({"role":"user","content":[
        {"type":"image","mimeType":"image/png","data":"cHJldmlvdXM="}
    ]}))?;
    let parent = source.append_message(json!({"role":"assistant","content":"first reply"}))?;
    let data = "QUJD".repeat(65_536);
    let selected = source.append_message(json!({"role":"user","content":[
        {"type":"image","mimeType":"image/png","data":data},
        {"type":"image","mimeType":"image/jpeg","data":"c2Vjb25k"}
    ],"contactParts":[{"type":"file","data":data}]}))?;
    let reply = source.append_message(json!({"role":"assistant","content":"second reply"}))?;
    drop(source);
    let send = |action: &str, body| {
        repo.route("POST", &format!("/api/session/{sid}/{action}"), &body)
            .unwrap()
    };
    for result in [
        send("fork", json!({"before":selected}))?,
        send("fork", json!({"messageID":selected}))?,
        send("fork", json!({"entryID":selected,"position":"at"}))?,
        send("clone", json!({}))?,
    ] {
        assert!(result.get("selectedFiles").is_none());
        assert!(result.get("selectedText").is_none());
        assert!(!result.to_string().contains(data.as_str()));
    }
    let branch = send("branch", json!({"entryID":selected}))?;
    assert_eq!(branch["leafID"], parent);
    assert_eq!(branch["editorText"], "");
    let fork = send("fork", json!({"entryID":selected,"position":"before"}))?;
    assert_eq!(fork["selectedText"], "");
    let files = &branch["editorFiles"];
    assert_eq!(files, &fork["selectedFiles"]);
    assert_eq!(files.as_array().unwrap().len(), 2);
    assert_eq!(files[0]["type"], "file");
    assert_eq!(files[0]["mime"], "image/png");
    assert_eq!(files[0]["url"], format!("data:image/png;base64,{data}"));
    assert_eq!(files[1]["url"], "data:image/jpeg;base64,c2Vjb25k");
    for info in [&branch, &fork] {
        let serialized = info.to_string();
        assert_eq!(serialized.matches(data.as_str()).count(), 1);
        assert!(!serialized.contains("cHJldmlvdXM="));
        let session = repo.snapshot(info["id"].as_str().unwrap())?;
        assert_eq!(session.leaf().unwrap().id, parent);
        assert_eq!(history(&session)?.len(), 2);
    }
    let original = send("branch", json!({"entryID":reply}))?;
    assert!(original.get("editorFiles").is_none());
    assert_eq!(history(&repo.snapshot(&sid)?)?.len(), 4);
    Ok(())
}

#[test]
fn pi_fork_positions_select_inactive_history_and_isolate_session_lifecycle() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let parent = repo.create(&scratch.0)?;
    let mut source = repo.create(&scratch.0)?;
    source.set_parent(&parent.header().id, "worker")?;
    let sid = &source.header().id.clone();
    let first = source.append_message(json!({"role":"user","content":"question"}))?;
    let call = record(
        &mut source,
        &Message::Assistant(Reply {
            calls: vec![ToolCall {
                id: "tool1".into(),
                name: "read".into(),
                arguments: json!({}),
            }],
            ..Default::default()
        }),
    )?;
    let result = record(
        &mut source,
        &Message::ToolResult {
            id: "tool1".into(),
            content: "answer".into(),
            is_error: false,
            images: vec![],
        },
    )?;
    let old = source.append_message(json!({"role":"user","content":[
        {"type":"text","text":"修改"},{"type":"image","mimeType":"image/png","data":"iVBORw0KGgo="},{"type":"text","text":"请求"}
    ]}))?;
    source.switch_to(Some(&first))?;
    let live = source.append_message(json!({"role":"assistant","content":"current"}))?;
    source.archive(true)?;
    let original = fs::read(source.path())?;
    let copy = |action: &str, body| {
        repo.route("POST", &format!("/api/session/{sid}/{action}"), &body)
            .unwrap()
    };
    for body in [
        json!({"entryID":call,"position":"at"}),
        json!({"entryID":live,"position":"before"}),
        json!({"entryID":old,"position":"unknown"}),
        json!({"entryID":old,"before":first}),
        json!({"position":"at"}),
    ] {
        assert!(copy("fork", body).is_err());
    }
    assert!(copy("clone", json!({"entryID":old})).is_err());
    assert_eq!(repo.list(None, false, "", 0, 10)?.total, 1);
    let before = copy("fork", json!({"entryID":old}))?;
    assert_eq!(before["selectedText"], "修改请求");
    assert_eq!(
        before["selectedFiles"][0]["url"],
        "data:image/png;base64,iVBORw0KGgo="
    );
    let inclusive = copy("fork", json!({"entryId":old,"position":"at"}))?;
    assert!(inclusive.get("selectedText").is_none());
    let clone = source.clone_branch()?;
    let clone_id = clone.header().id.clone();
    drop(clone);
    assert_eq!(fs::read(source.path())?, original);
    drop(source);
    drop(parent);
    drop(repo);
    let repo = Repository::open(&scratch.0)?;
    for (id, last, count) in [
        (before["id"].as_str().unwrap(), &result, 3),
        (inclusive["id"].as_str().unwrap(), &old, 4),
        (clone_id.as_str(), &live, 2),
    ] {
        let mut branch = repo.resume(id)?;
        assert_eq!(&branch.leaf().unwrap().id, last);
        assert_eq!(history(&branch)?.len(), count);
        let info = gcode_sessions::projection::session_info(&branch)?;
        assert!(info["parentID"].is_null() && info["time"]["archived"].is_null());
        branch.append_message(json!({"role":"user","content":"continued"}))?;
    }
    let original_session = repo.snapshot(sid)?;
    assert_eq!(fs::read(original_session.path())?, original);
    assert_eq!(repo.list(None, true, "", 0, 10)?.items[0].id, *sid);
    Ok(())
}

#[test]
fn independent_copies_require_all_parallel_tool_results() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut source = repo.create(&scratch.0)?;
    let base = format!("/api/session/{}", source.header().id);
    let user = source.append_message(json!({"role":"user","content":"read both"}))?;
    record(
        &mut source,
        &Message::Assistant(Reply {
            calls: ["first", "second"]
                .map(|id| ToolCall {
                    id: id.into(),
                    name: "read".into(),
                    arguments: json!({"path":id}),
                })
                .to_vec(),
            ..Default::default()
        }),
    )?;
    let result = |id: &str| Message::ToolResult {
        id: id.into(),
        content: "ok".into(),
        is_error: false,
        images: vec![],
    };
    let partial = record(&mut source, &result("second"))?;
    let files = || {
        fs::read_dir(source.path().parent().unwrap())
            .unwrap()
            .count()
    };
    let before = files();
    let original = fs::read(source.path())?;
    for action in ["clone", "fork"] {
        let response = repo
            .route("POST", &format!("{base}/{action}"), &json!({}))
            .unwrap();
        assert_eq!(
            response.unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
    }
    assert!(source.fork_at(&partial).is_err());
    assert_eq!(files(), before);
    assert_eq!(fs::read(source.path())?, original);
    assert_eq!(source.fork_at(&user)?.branch().len(), 1);
    record(&mut source, &result("first"))?;
    let cloned = repo
        .route("POST", &format!("{base}/clone"), &json!({}))
        .unwrap()?;
    let copy = repo.snapshot(cloned["id"].as_str().unwrap())?;
    assert_ne!(copy.header().id, source.header().id);
    assert_eq!(
        serde_json::to_value(history(&copy)?)?,
        serde_json::to_value(history(&source)?)?
    );
    Ok(())
}

#[test]
fn whole_session_copies_stop_before_staged_input_without_committing_it() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut source = repo.create(&scratch.0)?;
    let base = format!("/api/session/{}", source.header().id);
    let first = source.append_message(json!({"role":"user","content":"first"}))?;
    let visible = source.append_message(json!({"role":"assistant","content":"visible"}))?;
    let hidden = source.append_message(json!({"role":"user","content":"hidden input"}))?;
    let last = source.append_message(json!({"role":"assistant","content":"hidden reply"}))?;
    let path = source.path().to_owned();
    drop(source);
    repo.route(
        "POST",
        &format!("{base}/revert/stage"),
        &json!({"messageID":hidden}),
    )
    .unwrap()?;
    let original = fs::read(&path)?;
    drop(repo);
    let repo = Repository::open(&scratch.0)?;
    let post = |action: &str, body| {
        repo.route("POST", &format!("{base}/{action}"), &body)
            .unwrap()
    };
    for action in ["clone", "fork"] {
        let info = post(action, json!({}))?;
        assert!(info["revert"].is_null() && info["selectedText"].is_null());
        let copy = repo.snapshot(info["id"].as_str().unwrap())?;
        assert_eq!(copy.entries().len(), 2);
        assert_eq!(copy.leaf().unwrap().id, visible);
        assert_eq!(history(&copy)?.len(), 2);
        assert!(!fs::read_to_string(copy.path())?.contains("hidden"));
    }
    let explicit = post("fork", json!({"entryID":last,"position":"at"}))?;
    assert_eq!(
        repo.snapshot(explicit["id"].as_str().unwrap())?
            .leaf()
            .unwrap()
            .id,
        last
    );
    assert_eq!(fs::read(&path)?, original);
    assert_eq!(
        repo.route("GET", &base, &json!({})).unwrap()?["revert"]["messageID"],
        hidden
    );
    repo.route(
        "DELETE",
        &format!("{base}/revert"),
        &json!({"expectedMessageID":hidden}),
    )
    .unwrap()?;
    let full = post("clone", json!({}))?;
    assert_eq!(
        repo.snapshot(full["id"].as_str().unwrap())?
            .leaf()
            .unwrap()
            .id,
        last
    );
    post("revert/stage", json!({"messageID":first}))?;
    for action in ["clone", "fork"] {
        assert_eq!(
            post(action, json!({})).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }
    Ok(())
}

#[test]
fn staged_first_input_preserves_only_preceding_model_selection() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut source = repo.create(&scratch.0)?;
    let sid = source.header().id.clone();
    let model = source.append(Body::ModelChange {
        provider: "local".into(),
        model_id: "example".into(),
    })?;
    let first = source.append_message(json!({"role":"user","content":"hidden input"}))?;
    drop(source);
    repo.route(
        "POST",
        &format!("/api/session/{sid}/revert/stage"),
        &json!({"messageID":first}),
    )
    .unwrap()?;
    let copy = repo.snapshot(&sid)?.clone_branch()?;
    assert_eq!(copy.entries().len(), 1);
    assert_eq!(copy.leaf().unwrap().id, model);
    assert!(history(&copy)?.is_empty());
    Ok(())
}

#[test]
fn fork_returns_editable_input_and_clone_copies_only_active_path() -> Result<()> {
    let scratch = Scratch::create()?;
    let mut s = scratch.start()?;
    assert!(s.clone_branch().is_err());
    let first = s.append_message(json!({"role":"user","content":"first"}))?;
    assert!(s.fork(&first)?.0.branch().is_empty());
    s.append_message(json!({"role":"assistant","content":"old"}))?;
    s.switch_to(Some(&first))?;
    let next = s.append_message(json!({"role":"assistant","content":"new"}))?;
    let draft = json!({"role":"user","content":[{"type":"text","text":"next"}]});
    let ask = s.append_message(draft.clone())?;
    let before = fs::metadata(s.path())?.len();
    let (mut fork, text) = s.fork(&ask)?;
    assert_eq!(text, draft);
    assert_eq!(fork.leaf().unwrap().id, next);
    fork.append_message(json!({"role":"user","content":"different"}))?;
    let clone = s.clone_branch()?;
    assert_eq!(clone.entries().len(), 3);
    assert_eq!(clone.leaf().unwrap().id, ask);
    assert_ne!(clone.header().id, s.header().id);
    assert_ne!(clone.header().id, fork.header().id);
    assert_eq!(clone.header().parent_session.as_deref(), Some(s.path()));
    assert_eq!(fs::metadata(s.path())?.len(), before);
    Ok(())
}

#[test]
fn exclusive_writer_and_invalid_appends_preserve_state() -> Result<()> {
    let scratch = Scratch::create()?;
    let mut session = scratch.start()?;
    assert!(Session::open(session.path()).is_err());
    let before = fs::metadata(session.path())?.len();
    assert!(session.append_message(json!({})).is_err());
    assert!(session.switch_to(Some("missing")).is_err());
    assert!(session
        .append(Body::Custom {
            custom_type: "gcode.cursor".into(),
            data: json!(null)
        })
        .is_err());
    assert!(session.entries().is_empty());
    assert_eq!(before, fs::metadata(session.path())?.len());
    Ok(())
}

#[test]
fn malformed_records_never_replace_existing_history() -> Result<()> {
    let scratch = Scratch::create()?;
    let session = scratch.start()?;
    let path = session.path().to_owned();
    drop(session);
    let header = fs::read_to_string(&path)?;
    let entry = r#"{"id":"a","type":"message","timestamp":"2026-12-13T00:00:00Z","parentId":null,"message":{"role":"user","content":"question"}}"#;
    for bad in [
        format!("{entry}\n{entry}"),
        entry.replace("null", "\"unknown\""),
        "{".into(),
    ] {
        let bytes = format!("{header}{bad}");
        fs::write(&path, &bytes)?;
        assert!(Session::open(&path).is_err());
        assert_eq!(fs::read_to_string(&path)?, bytes);
    }
    fs::write(&path, format!("{header}{entry}"))?;
    let mut session = Session::open(&path)?;
    session.append(Body::ModelChange {
        provider: "local".into(),
        model_id: "model".into(),
    })?;
    session.append(Body::Compaction {
        summary: "summary".into(),
        first_kept_entry_id: "a".into(),
        tokens_before: 500,
        extra: Default::default(),
    })?;
    drop(session);
    assert_eq!(Session::open(&path)?.branch().len(), 3);
    Ok(())
}

#[test]
fn stale_windows_cannot_commit_clear_or_restore_another_revert() -> Result<()> {
    use std::io::ErrorKind;

    let tmp = Scratch::create()?;
    let first = Repository::open(&tmp.0)?;
    let mut session = first.create(&tmp.0)?;
    let sid = session.header().id.clone();
    let path = session.path().to_owned();
    let one = session.append_message(json!({"role":"user","content":"first"}))?;
    let reply = session.append_message(json!({"role":"assistant","content":"one"}))?;
    let two = session.append_message(json!({"role":"user","content":"second"}))?;
    let tail = session.append_message(json!({"role":"assistant","content":"two"}))?;
    drop(session);
    let other = Repository::open(&tmp.0)?;
    let events = std::cell::RefCell::new(Vec::new());
    let send = |repo: &Repository, method: &str, action: &str, body| {
        repo.route_with_events(
            method,
            &format!("/api/session/{sid}/revert{action}"),
            &body,
            |_, event| events.borrow_mut().push(event),
        )
        .unwrap()
    };
    let stage = |repo: &Repository, body| send(repo, "POST", "/stage", body);
    let initial = json!({"messageID":two,"expectedMessageID":null});
    let to_one = json!({"messageID":one,"expectedMessageID":two});
    let stale = json!({"expectedMessageID":two});
    let current = json!({"expectedMessageID":one});
    assert_eq!(stage(&first, initial.clone())?["messageID"], two);
    assert_eq!(stage(&other, to_one.clone())?["messageID"], one);
    let before = fs::read(&path)?;
    let branch = |body| {
        first
            .route_with_events(
                "POST",
                &format!("/api/session/{sid}/branch"),
                &body,
                |_, event| events.borrow_mut().push(event),
            )
            .unwrap()
    };
    let change = json!({"leafID":reply, "expectedLeafID":tail});
    for body in [
        change.clone(),
        json!({"entryID":two}),
        json!({"entryID":null}),
    ] {
        let error = branch(body).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), "session revert pending");
    }
    for result in [
        send(&first, "POST", "/commit", stale.clone()),
        send(&first, "DELETE", "", stale.clone()),
        stage(&first, initial.clone()),
        stage(&first, to_one),
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), "session revert changed");
    }
    for value in [json!(""), json!(false), json!(123)] {
        let bad = json!({"expectedMessageID":value});
        let error = send(&first, "DELETE", "", bad).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(events.borrow().len(), 2);
    let restarted = Repository::open(&tmp.0)?;
    let info = restarted
        .route("GET", &format!("/api/session/{sid}"), &json!({}))
        .unwrap()?;
    assert_eq!(info["revert"]["messageID"], one);
    assert_eq!(restarted.snapshot(&sid)?.leaf().unwrap().id, tail);
    assert!(send(&other, "DELETE", "", current.clone())?.is_null());
    assert_eq!(
        send(&first, "DELETE", "", current).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    stage(&first, initial)?;
    let writer = other.resume(&sid)?;
    assert!(send(&first, "POST", "/commit", stale.clone()).is_err());
    drop(writer);
    let committed = send(&first, "POST", "/commit", stale.clone())?;
    assert!(committed["revert"].is_null());
    assert_eq!(other.snapshot(&sid)?.leaf().unwrap().id, reply);
    assert_eq!(
        send(&other, "POST", "/commit", stale).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(events.borrow().len(), 5);
    assert_eq!(events.borrow()[4]["properties"]["to"], two);
    assert_eq!(
        branch(json!({"leafID":tail,"expectedLeafID":reply}))?["leafID"],
        tail
    );
    stage(&first, json!({"messageID":one,"expectedMessageID":null}))?;
    send(&other, "DELETE", "", json!({"expectedMessageID":one}))?;
    assert_eq!(branch(change)?["leafID"], reply);
    Ok(())
}

#[test]
fn native_routes_preserve_active_writer_and_conversation_branches() -> Result<()> {
    let tmp = Scratch::create()?;
    let repo = Repository::open(&tmp.0)?;
    let send = |method: &str, path: &str, body| repo.route(method, path, &body).unwrap();
    let create = json!({"id":"ses_native","location":{"directory":tmp.0},"model":{"providerID":"local","id":"example","variant":"high"}});
    let created = send("POST", "/api/session", create.clone())?;
    assert_eq!(created["id"], "ses_native");
    assert_eq!(send("POST", "/api/session", create.clone())?, created);
    let reopened = Repository::open(&tmp.0)?;
    assert_eq!(
        reopened.route("POST", "/api/session", &create).unwrap()?,
        created
    );
    for malformed in [serde_json::Value::Null, json!(42), json!("")] {
        let mut request = create.clone();
        request["id"] = malformed;
        assert!(send("POST", "/api/session", request).is_err());
    }
    assert_eq!(repo.list(None, false, "", 0, 20)?.total, 1);
    assert!(repo
        .route(
            "POST",
            "/api/session/ses_native/agent",
            &json!({"agent":"planner"})
        )
        .is_none());
    for agent in [json!("planner"), json!(""), json!(null)] {
        assert_eq!(
            send(
                "POST",
                "/api/session",
                json!({"agent":agent,"location":{"directory":tmp.0}})
            )
            .unwrap_err()
            .kind(),
            std::io::ErrorKind::InvalidInput
        );
    }
    assert_eq!(repo.list(None, false, "", 0, 20)?.total, 1);
    let selected = send(
        "POST",
        "/api/session/ses_native/model",
        json!({"model":{"providerID":"custom","id":"chosen","variant":"high"}}),
    )?;
    assert_eq!(selected["model"]["id"], "chosen");
    let restored = send("GET", "/api/session/ses_native", json!({}))?;
    assert_eq!(restored["model"], selected["model"]);
    for variant in [json!(null), json!("none"), json!("low")] {
        let saved = send(
            "POST",
            "/api/session/ses_native/model",
            json!({"model":{"providerID":"custom","id":"chosen","variant":variant}}),
        )?;
        let current = send("GET", "/api/session/ses_native", json!({}))?;
        assert_eq!(current["model"], saved["model"]);
        assert_eq!(current["model"]["variant"], variant);
        if variant.is_null() {
            assert!(current["model"].get("variant").is_none());
        }
    }
    let mut active = repo.resume("ses_native")?;
    let id = gcode_sessions::new_message_id()?;
    let msg = Message::User {
        text: "hello".into(),
        images: vec![],
    };
    gcode_sessions::history::record_with_id(&mut active, &msg, &id)?;
    assert!(gcode_sessions::history::record_with_id(&mut active, &msg, &id).is_err());
    assert!(repo.resume("ses_native").is_err());
    assert!(repo.snapshot("ses_native")?.rename("blocked").is_err());
    let page = send("GET", "/api/session/ses_native/message?limit=1", json!({}))?;
    assert_eq!(page["data"][0]["id"], id);
    assert_eq!(
        send(
            "GET",
            &format!("/session/ses_native/message/{id}"),
            json!({})
        )?,
        page["data"][0]
    );
    assert_eq!(
        send(
            "GET",
            "/session/ses_native/message?type=assistant",
            json!({})
        )?["data"],
        json!([])
    );
    assert_eq!(send("GET", "/api/session?limit=5", json!({}))?["total"], 1);
    let fork = send("POST", "/session/ses_native/fork", json!({"before":id}))?;
    let copy = send("POST", "/session/ses_native/clone", json!({}))?;
    assert_ne!(copy["id"], fork["id"]);
    let child = send(
        "POST",
        "/api/session",
        json!({"parentID":"ses_native","location":{"directory":tmp.0}}),
    )?;
    assert_eq!(
        send("GET", "/api/session?parentID=ses_native", json!({}))?["data"][0]["id"],
        child["id"]
    );
    assert_eq!(
        send("GET", "/api/session?parentID=null", json!({}))?["total"],
        3
    );
    drop(active);
    let stage = || {
        send(
            "PUT",
            "/api/gcode/sessions/ses_native/metadata",
            json!({"patch":{"gcode":{"annotation":{"label":"renamed"}}}}),
        )?;
        assert_eq!(
            send("GET", "/session/ses_native", json!({}))?["metadata"]["gcode"]["annotation"]
                ["label"],
            "renamed"
        );
        send(
            "POST",
            "/session/ses_native/revert/stage",
            json!({"messageID":id,"files":true}),
        )
    };
    assert_eq!(stage()?["files"], json!([]));
    assert_eq!(
        send("GET", "/session/ses_native", json!({}))?["revert"]["messageID"],
        id
    );
    send("DELETE", "/session/ses_native/revert", json!({}))?;
    assert!(send("GET", "/session/ses_native", json!({}))?["revert"].is_null());
    stage()?;
    send("POST", "/session/ses_native/revert/commit", json!({}))?;
    assert!(history(&repo.snapshot("ses_native")?)?.is_empty());
    assert_eq!(
        history(&repo.snapshot(copy["id"].as_str().unwrap())?)?.len(),
        1
    );
    send("PATCH", "/session/ses_native", json!({"title":"renamed"}))?;
    let archived = send(
        "PUT",
        "/api/gcode/sessions/ses_native/archive",
        json!({"archivedAt":1234}),
    )?;
    assert_eq!(archived["session"]["title"], "renamed");
    assert_eq!(archived["session"]["time"]["archived"], 1234);
    assert_eq!(
        send("GET", "/session?archived=true", json!({}))?["total"],
        1
    );
    assert!(repo
        .route("GET", "/api/session/active", &json!({}))
        .is_none());
    Ok(())
}

#[test]
fn persistent_catalog_routes_and_timings() -> Result<()> {
    use std::time::Instant;
    let tmp = Scratch::create()?;
    let repo = Repository::open(&tmp.0)?;
    let mut id = String::new();
    let text = "x".repeat(65536);
    for i in 0..256 {
        let mut active = repo.create(&tmp.0)?;
        active.rename(&format!("test '{i}'"))?;
        active.append_message(json!({"role":"user","content":text}))?;
        id = active.header().id.clone();
    }
    let call =
        |repo: &Repository, method: &str, path: &str| repo.route(method, path, &json!({})).unwrap();
    let index = "/api/gcode/session-index";
    let now = Instant::now();
    let initial = call(&repo, "GET", index)?;
    let rebuild = now.elapsed();
    assert_eq!(
        initial["directories"][0]["sessions"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    assert_eq!(initial["directories"][0]["nextCursor"], "20");
    assert_eq!(initial["complete"], true);
    let url = format!(
        "{index}?contentTag={}",
        initial["contentTag"].as_str().unwrap()
    );
    let now = Instant::now();
    assert_eq!(call(&repo, "GET", &url)?["unchanged"], true);
    let warm = now.elapsed();
    drop(repo);
    let now = Instant::now();
    let repo = Repository::open(&tmp.0)?;
    assert_eq!(call(&repo, "GET", index)?, initial);
    let restart = now.elapsed();
    repo.rename(&id, "new title")?;
    let now = Instant::now();
    let result = call(&repo, "GET", &url)?;
    let refresh = now.elapsed();
    assert_eq!(
        result["directories"][0]["sessions"][0]["title"],
        "new title"
    );
    eprintln!("256 x 64 KiB, build={rebuild:?}, restart={restart:?}, warm={warm:?}, one change={refresh:?}");
    let now = Instant::now();
    let search = "/api/gcode/content-search?q=xxx&limit=30";
    let matches = call(&repo, "GET", search)?;
    let cold_search = now.elapsed();
    assert_eq!(matches["hits"].as_array().unwrap().len(), 30);
    let now = Instant::now();
    assert_eq!(call(&repo, "GET", search)?, matches);
    eprintln!(
        "content search initial={cold_search:?}, warm={:?}",
        now.elapsed()
    );
    let detail = format!("{index}/session/{id}");
    let active = repo.resume(&id)?;
    for flag in ["pin", "settle"] {
        call(&repo, "POST", &format!("{detail}/{flag}"))?;
    }
    drop(repo);
    let repo = Repository::open(&tmp.0)?;
    let page = call(&repo, "POST", &format!("{index}/sync"))?;
    assert_eq!(page["pinnedSessionIds"][0], id);
    assert!(call(&repo, "GET", &detail)?["session"]["time"]["settled"].is_number());
    for flag in ["pin", "settle"] {
        call(&repo, "DELETE", &format!("{detail}/{flag}"))?;
    }
    assert_eq!(call(&repo, "GET", index)?["pinnedSessionIds"], json!([]));
    drop(active);
    Ok(())
}

#[test]
fn chinese_search_tracks_branch_titles_across_directories_and_restart() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let a = scratch.0.join("项目 A+测试");
    let b = scratch.0.join("项目 B&第二组");
    fs::create_dir_all(&a)?;
    fs::create_dir_all(&b)?;
    let mut session = repo.create(&a)?;
    let sid = session.header().id.clone();
    let question = session.append_message(json!({"role":"user","content":[
        {"type":"text","text":"中文"},{"type":"image","data":"iVBORw0KGgo=","mimeType":"image/png"},{"type":"text","text":"检索测试"}
    ]}))?;
    let mut other = repo.create(&b)?;
    other.append_message(json!({"role":"user","content":"中文检索测试"}))?;
    other.rename("手动命名")?;
    let get = |repo: &Repository, path: &str| repo.route("GET", path, &json!({})).unwrap();
    let focus = |repo: &Repository, dir: &std::path::Path, titles: bool| {
        let (path, key) = if titles {
            ("/api/session?parentID=null&limit=30&order=desc", "search")
        } else {
            ("/api/gcode/content-search?limit=30", "q")
        };
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair(key, "中文检索测试")
            .append_pair("directory", dir.to_str().unwrap())
            .finish();
        get(repo, &format!("{path}&{query}"))
    };
    let global = "/api/gcode/content-search?q=中文检索测试&limit=30";
    let detail = format!("/api/session/{sid}");
    assert_eq!(get(&repo, global)?["hits"].as_array().unwrap().len(), 2);
    assert_eq!(focus(&repo, &a, true)?["data"][0]["title"], "中文检索测试");
    assert_eq!(focus(&repo, &a, false)?["hits"][0]["messageID"], question);
    assert_eq!(focus(&repo, &b, false)?["hits"][0]["title"], "手动命名");
    assert_eq!(focus(&repo, &b, true)?["total"], 0);
    session.revert_to(&question)?;
    assert_eq!(focus(&repo, &a, true)?["total"], 0);
    assert_eq!(focus(&repo, &a, false)?["hits"], json!([]));
    assert_eq!(get(&repo, &detail)?["title"], "");
    let replacement = session.append_message(json!({"role":"user","content":"切换后的问题"}))?;
    assert_eq!(repo.list(Some(&a), false, "中文检索测试", 0, 30)?.total, 0);
    assert_eq!(get(&repo, global)?["hits"][0]["directory"], json!(b));
    assert_eq!(get(&repo, &detail)?["title"], "切换后的问题");
    drop(session);
    drop(other);
    drop(repo);
    let repo = Repository::open(&scratch.0)?;
    assert_eq!(focus(&repo, &a, true)?["total"], 0);
    assert_eq!(focus(&repo, &a, false)?["hits"], json!([]));
    let mut session = repo.resume(&sid)?;
    session.switch_to(Some(&question))?;
    assert_eq!(focus(&repo, &a, false)?["hits"][0]["messageID"], question);
    assert_eq!(focus(&repo, &a, true)?["data"][0]["id"], sid);
    session.rename("固定标题")?;
    session.switch_to(Some(&replacement))?;
    assert_eq!(
        repo.list(Some(&a), false, "", 0, 1)?.items[0].name,
        "固定标题"
    );
    assert_eq!(get(&repo, &detail)?["title"], "固定标题");
    Ok(())
}

#[test]
fn content_search_follows_active_branches_and_exact_native_anchors() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let dir = scratch.0.join("focused #1");
    fs::create_dir(&dir)?;
    let mut session = repo.create(&dir)?;
    session.rename("Review")?;
    let first = record(
        &mut session,
        &Message::User {
            text: format!("{}Needle 中文{}", "界İ".repeat(60), "🎯".repeat(200)),
            images: vec![],
        },
    )?;
    let second = record(
        &mut session,
        &Message::Assistant(Reply {
            text: "Another needle".into(),
            thinking: "private-thinking".into(),
            calls: vec![ToolCall {
                id: "c".into(),
                name: "read".into(),
                arguments: json!({"path":"private-file"}),
            }],
            ..Reply::default()
        }),
    )?;
    record(
        &mut session,
        &Message::ToolResult {
            id: "c".into(),
            content: "private-tool".into(),
            is_error: false,
            images: vec![],
        },
    )?;
    let query = |repo: &Repository, q: &str| {
        repo.route("GET", &format!("/api/gcode/content-search?{q}"), &json!({}))
            .unwrap()
    };
    let mut child = repo.create(&dir)?;
    child.set_parent(&session.header().id, "worker")?;
    child.append_message(json!({"role":"assistant","content":"needle"}))?;
    let mut scheduled = repo.create(&dir)?;
    scheduled.append(Body::Custom {
        custom_type: "gcode.metadata".into(),
        data: json!({"gcode":{"scheduledTask":{"taskID":"task"}}}),
    })?;
    scheduled.append_message(json!({"role":"user","content":"needle"}))?;
    let result = query(&repo, "q=NEEDLE&limit=30")?;
    let hits = result["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0]["messageID"], second);
    assert_eq!(hits[1]["messageID"], first);
    assert_eq!(hits[1]["title"], "Review");
    assert_eq!(hits[1]["directory"], json!(dir));
    assert_eq!(hits[1]["sessionID"], session.header().id);
    assert!(hits[1]["createdAt"].as_i64().unwrap() > 0);
    let snippet = hits[1]["snippet"].as_str().unwrap();
    assert!(snippet.contains("Needle 中文") && snippet.chars().count() <= 194);
    assert_eq!(query(&repo, "q=needle&limit=1")?["hits"], json!([hits[0]]));
    assert_eq!(query(&repo, "q=private")?["hits"], json!([]));
    assert!(query(&repo, "q=+").is_err());
    assert!(query(&repo, "q=test&limit=0").is_err());
    session.switch_to(Some(&first))?;
    assert_eq!(query(&repo, "q=needle")?["hits"], json!([hits[1]]));
    repo.set_data_dir(&scratch.0.join("new-data"))?;
    session.archive(true)?;
    session.rename("Archived")?;
    let mut other = repo.create(&scratch.0)?;
    other.append_message(json!({"role":"user","content":"needle"}))?;
    let focused = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("q", "needle 中文")
        .append_pair("directory", dir.to_str().unwrap())
        .finish();
    assert_eq!(query(&repo, &focused)?["hits"][0]["title"], "Archived");
    assert_eq!(
        query(&repo, "q=needle")?["hits"].as_array().unwrap().len(),
        2
    );
    drop(session);
    drop(other);
    let repo = Repository::open(&scratch.0)?;
    let titles = repo
        .route(
            "GET",
            "/api/session?search=archived&parentID=null&limit=1",
            &json!({}),
        )
        .unwrap()?;
    assert_eq!(titles["data"][0]["title"], "Archived");
    let hidden = repo
        .route(
            "GET",
            "/api/session?search=private&parentID=null",
            &json!({}),
        )
        .unwrap()?;
    assert_eq!(hidden["total"], 0);
    let result = query(&repo, &focused)?;
    assert_eq!(result["hits"][0]["messageID"], first);
    assert!(result["errors"].as_array().unwrap().is_empty());
    Ok(())
}

#[test]
fn storage_aliases_keep_one_history_and_do_not_rotate_active_session() -> Result<()> {
    let scratch = Scratch::create()?;
    let base = scratch.0.join("MixedCaseRoot");
    let other = scratch.0.join("other");
    let repo = Repository::open(&base)?;
    let mut session = repo.create(&scratch.0)?;
    let sid = session.header().id.clone();
    let path = session.path().to_owned();
    session.append_message(json!({"role":"user","content":"first"}))?;
    #[cfg(windows)]
    let alias = scratch.0.join("mixedcaseroot");
    #[cfg(unix)]
    let alias = {
        let alias = scratch.0.join("linked");
        std::os::unix::fs::symlink(&base, &alias)?;
        alias
    };
    repo.set_data_dir(&alias)?;
    assert_eq!(&*repo.data_roots(), &[base.clone()][..]);
    session.append_message(json!({"role":"user","content":"second"}))?;
    assert_eq!(path, session.path());
    repo.set_data_dir(&other)?;
    session.append_message(json!({"role":"user","content":"third"}))?;
    drop(session);
    drop(repo);
    let config = base.join("session-roots.json");
    fs::write(&config, serde_json::to_vec(&[&base, &other, &alias])?)?;
    let repo = Repository::open(&base)?;
    assert_eq!(repo.data_dir(), base);
    assert_eq!(&*repo.data_roots(), &[other.clone(), base.clone()][..]);
    assert!(repo.list(None, false, "", 0, 10)?.errors.is_empty());
    assert_eq!(repo.resume(&sid)?.entries().len(), 3);
    repo.set_data_dir(&other)?;
    assert_eq!(
        serde_json::from_slice::<Vec<PathBuf>>(&fs::read(&config)?)?,
        [base, other]
    );
    Ok(())
}

#[test]
fn storage_rejects_unusable_subdirectories_before_publishing_a_switch() -> Result<()> {
    let scratch = Scratch::create()?;
    let base = scratch.0.join("base");
    let active = scratch.0.join("active");
    let mut repo = Repository::open(&base)?;
    let contacts = repo.namespace("assistants")?;
    repo.set_data_dir(&active)?;
    let config = base.join("session-roots.json");
    let before = fs::read(&config)?;
    for (index, folder) in [
        "logs",
        "cache",
        "sessions",
        "worktrees",
        "workspaces",
        "prompt-attachments",
        "temporary-prompt-attachments",
        "contact-attachments",
        "snapshots",
        "assistants/sessions",
    ]
    .iter()
    .enumerate()
    {
        let target = scratch.0.join(index.to_string());
        let occupied = target.join(folder);
        fs::create_dir_all(occupied.parent().unwrap())?;
        fs::write(&occupied, b"keep")?;
        assert!(repo.set_data_dir(&target).is_err(), "{folder}");
        assert_eq!(repo.data_dir(), active);
        assert_eq!(contacts.data_dir(), active.join("assistants"));
        assert_eq!(fs::read(&config)?, before);
        assert_eq!(fs::read(&occupied)?, b"keep");
    }
    drop(contacts);
    drop(repo);
    assert_eq!(Repository::open(&base)?.data_dir(), active);
    Ok(())
}

#[test]
fn interrupted_segmented_retention_recovers_on_both_sides_of_commit() -> Result<()> {
    for committed in [false, true] {
        let scratch = Scratch::create()?;
        let repo = Repository::open(&scratch.0)?;
        let mut session = repo.create(&scratch.0)?;
        let id = session.header().id.clone();
        session.append_message(json!({"role":"user","content":"before"}))?;
        let head = session.path().to_owned();
        repo.set_data_dir(&scratch.0.join("second"))?;
        session.append_message(json!({"role":"assistant","content":"after"}))?;
        let tail = session.path().to_owned();
        drop(session);
        let original = [fs::read(&head)?, fs::read(&tail)?];
        let survivor = repo.create(&scratch.0)?.header().id.clone();
        drop(repo);
        let op = "b".repeat(64);
        let journal = scratch.0.join("session-retention");
        fs::create_dir_all(&journal)?;
        fs::write(
            journal.join(format!("{op}.json")),
            serde_json::to_vec(&json!({
                "id":id,"directory":scratch.0,"action":"delete","status":"uncertain"
            }))?,
        )?;
        let owner = scratch.0.join("snapshots").join(&id);
        let staged_owner = owner.with_file_name(format!(".{op}.retiring"));
        fs::create_dir_all(staged_owner.join("turn-m-changes"))?;
        fs::write(staged_owner.join("turn-m-changes/changes.json"), "recover")?;
        let pending = journal.join("removal.json");
        fs::write(
            &pending,
            serde_json::to_vec(&json!({"op":op,"paths":[head,tail],"snapshots":[owner]}))?,
        )?;
        let staged = |p: &std::path::Path| p.with_extension(format!("{op}.retiring"));
        fs::rename(&tail, staged(&tail))?;
        if committed {
            fs::rename(&head, staged(&head))?;
        }
        for _ in 0..2 {
            let repo = Repository::open(&scratch.0)?;
            repo.resume(&survivor)?;
            assert!(!pending.exists() && !staged(&head).exists() && !staged(&tail).exists());
            assert!(!staged_owner.exists());
            if committed {
                assert!(!owner.exists());
            } else {
                assert_eq!(
                    fs::read_to_string(owner.join("turn-m-changes/changes.json"))?,
                    "recover"
                );
            }
            let receipt = repo.retention_receipt(&op)?.unwrap().value();
            if committed {
                assert_eq!(receipt["status"], "completed");
                assert!(
                    !head.exists() && !tail.exists() && !head.with_extension("segments").exists()
                );
                assert!(repo.resolve(&id).is_err());
            } else {
                assert_eq!(receipt["status"], "failed");
                assert_eq!([fs::read(&head)?, fs::read(&tail)?], original);
                assert_eq!(repo.resume(&id)?.entries().len(), 2);
            }
        }
    }
    Ok(())
}

#[test]
fn damaged_removal_journal_blocks_retention_only() -> Result<()> {
    use gcode_sessions::retention::{Action, Policy};
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let id = repo.create(&scratch.0)?.header().id.clone();
    drop(repo);
    let journal = scratch.0.join("session-retention");
    fs::create_dir_all(&journal)?;
    fs::write(journal.join("removal.json"), "{")?;
    let repo = Repository::open(&scratch.0)?;
    repo.resume(&id)?.rename("still writable")?;
    assert!(repo
        .retention_plan(
            Policy {
                action: Action::Archive,
                days: 30
            },
            2_000_000_000_000,
            &Default::default()
        )
        .is_err());
    assert_eq!(fs::read_to_string(journal.join("removal.json"))?, "{");
    Ok(())
}

#[test]
fn retention_cleans_only_owned_snapshots_and_replay_preserves_new_owner() -> Result<()> {
    use gcode_sessions::retention::{Action, Policy};
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut session = repo.create(&scratch.0)?;
    let id = session.header().id.clone();
    session.append_message(json!({"role":"user","content":"first"}))?;
    repo.set_data_dir(&scratch.0.join("other"))?;
    session.append_message(json!({"role":"user","content":"second"}))?;
    drop(session);
    let project = scratch.0.join("project");
    fs::create_dir(&project)?;
    let roots = repo.data_roots();
    for (i, root) in roots.iter().enumerate() {
        let owner = root.join("snapshots").join(&id);
        let name = format!("m{i}");
        let turn = gcode_tools::TurnChanges::open(&owner, &name)?;
        turn.execute(
            &project,
            "write",
            &json!({"path":format!("file{i}"),"content":"keep"}),
            &false.into(),
            |_| {},
        )
        .unwrap();
        if i == 1 {
            fs::write(owner.join("turn-m1-changes/changes.json"), "{")?;
            fs::write(owner.join("turn-m1-changes/paths.pending"), [])?;
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    for _ in 0..5 {
        repo.create(&project)?;
    }
    let policy = Policy {
        action: Action::Delete,
        days: 1,
    };
    let now = chrono::Utc::now().timestamp_millis() + 172_800_000;
    let plan = repo.retention_plan(policy, now, &Default::default())?;
    let [candidate] = plan.candidates() else {
        panic!("expected one candidate")
    };
    assert_eq!(candidate.id, id);
    let run = |op: &str| {
        repo.apply_retention(&op.repeat(64), &plan, candidate, now, &Default::default())
            .map(|v| v.value()["status"].clone())
    };
    let owner = roots[0].join("snapshots").join(&id);
    let foreign = owner.join("unrelated.txt");
    fs::write(&foreign, "keep")?;
    assert_eq!(run("a")?, "failed");
    assert_eq!(fs::read_to_string(&foreign)?, "keep");
    fs::remove_file(foreign)?;
    let outside = project.join("changes.json");
    fs::write(&outside, "survivor")?;
    let link = owner.join("turn-danger-changes");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&project, &link)?;
    #[cfg(windows)]
    {
        let status=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:GCODE_TEST_LINK -Target $env:GCODE_TEST_TARGET | Out-Null"]).env("GCODE_TEST_LINK",&link).env("GCODE_TEST_TARGET",&project).status()?;
        assert!(status.success());
    }
    assert_eq!(run("b")?, "failed");
    assert_eq!(fs::read_to_string(&outside)?, "survivor");
    #[cfg(windows)]
    fs::remove_dir(&link)?;
    #[cfg(unix)]
    fs::remove_file(&link)?;
    assert_eq!(run("c")?, "completed");
    assert!(repo.resolve(&id).is_err());
    for (i, root) in roots.iter().enumerate() {
        assert!(!root.join("snapshots").join(&id).exists());
        assert_eq!(
            fs::read_to_string(project.join(format!("file{i}")))?,
            "keep"
        );
    }
    let create = json!({"id":id,"location":{"directory":scratch.0}});
    fs::create_dir(&owner)?;
    assert!(repo
        .route("POST", "/api/session", &create)
        .unwrap()
        .is_err());
    fs::remove_dir(&owner)?;
    assert_eq!(
        repo.route("POST", "/api/session", &create).unwrap()?["id"],
        id
    );
    fs::create_dir(&owner)?;
    fs::write(owner.join("survivor"), "new")?;
    assert_eq!(run("c")?, "completed");
    repo.resume(&id)?;
    assert_eq!(fs::read_to_string(owner.join("survivor"))?, "new");
    Ok(())
}

#[test]
fn permanent_delete_checks_directory_and_writer_and_survives_reopen() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let session = repo.create(&scratch.0)?;
    let id = session.header().id.clone();
    let other = repo.create(&scratch.0)?.header().id.clone();
    let path = repo.resolve(&id)?;
    assert!(repo.delete_local(&id, &scratch.0).is_err());
    drop(session);
    assert!(repo
        .delete_local(&id, &scratch.0.join("elsewhere"))
        .is_err());
    assert!(path.exists());
    repo.delete_local(&id, &scratch.0)?;
    assert!(!path.exists());
    assert!(repo.delete_local(&id, &scratch.0).is_err());
    drop(repo);
    let reopened = Repository::open(&scratch.0)?;
    assert!(reopened.resolve(&id).is_err());
    assert!(reopened.resolve(&other).is_ok());
    Ok(())
}

#[test]
fn permanent_delete_refuses_new_children_after_confirmation() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let id = repo.create(&scratch.0)?.header().id.clone();
    let mut child = repo.create(&scratch.0)?;
    child.set_parent(&id, "worker")?;
    let child_id = child.header().id.clone();
    drop(child);
    assert!(repo.delete_local(&id, &scratch.0).is_err());
    assert!(repo.resolve(&id).is_ok());
    assert!(repo.delete_local(&child_id, &scratch.0)?);
    assert!(repo.delete_local(&id, &scratch.0)?);
    Ok(())
}

#[test]
fn interrupted_message_uses_last_own_usage_but_bills_all_attempts_after_reopen() -> Result<()> {
    let scratch = Scratch::create()?;
    let root = scratch.0.join("data");
    let repo = Repository::open(&root)?;
    let mut session = repo.create(&scratch.0)?;
    let sid = session.header().id.clone();
    session.append_message(json!({"role":"user","content":"inspect"}))?;
    gcode_sessions::history::record_partial(&mut session, "partial", "partial text", false)?;
    for data in [
        json!({"entry":"partial","usage":{"input":1000,"output":400},"usd":0.125}),
        json!({"entry":"partial","usage":{"input":23,"output":9,"cache_read":8,"reasoning":4},"usd":0.25}),
        json!({"entry":"another","usage":{"input":999,"output":99},"usd":1.0}),
        json!({"entry":"partial","childSessionId":"child","usage":{"input":888,"output":88},"usd":0.5}),
    ] {
        session.append(Body::Custom {
            custom_type: "gcode.usage".into(),
            data,
        })?;
    }
    drop(session);
    drop(repo);
    let reopened = Repository::open(&root)?;
    let page = reopened
        .route(
            "GET",
            &format!("/api/session/{sid}/message?limit=1&order=desc"),
            &json!({}),
        )
        .unwrap()?;
    let row = &page["data"][0];
    let expected = json!({"input":23,"output":5,"reasoning":4,"cache":{"read":8,"write":null}});
    assert_eq!(row["tokens"], expected);
    assert_eq!(row["info"]["tokens"], expected);
    assert_eq!(row["info"]["finish"], "error");
    assert_eq!(row["parts"][0]["text"], "partial text");
    assert_eq!(row["info"]["childUsage"][0]["childSessionId"], "child");
    assert_eq!(row["cost"], 0.875);
    let all = gcode_sessions::projection::messages(&reopened.snapshot(&sid)?)?;
    assert_eq!(all[1]["tokens"], expected);
    Ok(())
}

#[test]
fn retry_ledger_preserves_reported_tokens_and_unknown_counts() -> Result<()> {
    let scratch = Scratch::create()?;
    let mut session = scratch.start()?;
    let complete = record(
        &mut session,
        &Message::Assistant(Reply {
            text: "done".into(),
            usage: Usage {
                input: Some(12),
                output: Some(7),
                ..Default::default()
            },
            ..Default::default()
        }),
    )?;
    session.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"entry":complete,"usage":{"input":900,"output":100,"reasoning":50},"usd":0.5}),
    })?;
    gcode_sessions::history::record_partial(&mut session, "cancelled", "stopped", true)?;
    for data in [
        json!({"entry":"cancelled","usage":{"input":200,"output":20,"cache_read":10},"usd":0.125}),
        json!({"entry":"cancelled","usage":{"input":0,"cache_write":13,"cache_write_1h":5},"usd":null}),
    ] {
        session.append(Body::Custom {
            custom_type: "gcode.usage".into(),
            data,
        })?;
    }
    let rows = gcode_sessions::projection::messages(&session)?;
    assert_eq!(
        rows[0]["tokens"],
        json!({"input":12,"output":7,"reasoning":null,"cache":{"read":null,"write":null}})
    );
    assert_eq!(
        rows[1]["tokens"],
        json!({"input":0,"output":null,"reasoning":null,"cache":{"read":null,"write":13}})
    );
    assert!(rows[1]["cost"].is_null());
    assert_eq!(rows[1]["info"]["finish"], "aborted");
    let unknown = record(&mut session, &Message::Assistant(Reply::default()))?;
    session.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"entry":unknown,"usage":{"input":50,"output":22},"usd":0.125}),
    })?;
    let rows = gcode_sessions::projection::messages(&session)?;
    assert!(rows[2]["tokens"]["input"].is_null());
    assert!(rows[2]["tokens"]["output"].is_null());
    Ok(())
}

#[test]
fn only_live_tool_reply_is_running_on_history_refresh() -> Result<()> {
    let scratch = Scratch::create()?;
    let repo = Repository::open(&scratch.0)?;
    let mut writer = repo.create(&scratch.0)?;
    let sid = writer.header().id.clone();
    writer.append_message(json!({"role":"user","content":"run"}))?;
    let reply = Message::Assistant(Reply {
        calls: vec![ToolCall {
            id: "cmd".into(),
            name: "bash".into(),
            arguments: json!({}),
        }],
        ..Default::default()
    });
    let id = record(&mut writer, &reply)?;
    let live = writer.track_tool_reply(&id);
    let read = || -> Result<_> {
        Ok(repo
            .route(
                "GET",
                &format!("/api/session/{sid}/message"),
                &serde_json::Value::Null,
            )
            .unwrap()?["data"][0]
            .clone())
    };
    let row = read()?;
    assert_eq!(row["parts"][0]["state"]["status"], "running");
    assert!(row["parts"][0]["state"]["error"].is_null());
    assert!(row["finish"].is_null() && row["time"]["completed"].is_null());
    drop(live);
    assert_eq!(read()?["finish"], "interrupted");
    let current = writer.track_tool_reply(&id);
    record(
        &mut writer,
        &Message::ToolResult {
            id: "cmd".into(),
            content: "failed".into(),
            is_error: true,
            images: vec![],
        },
    )?;
    assert_eq!(read()?["parts"][0]["state"]["error"], "failed");
    drop(current);
    Ok(())
}
