mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{
    io::{self, ErrorKind},
    net::TcpListener,
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};

struct Session {
    app: Arc<Application>,
    id: String,
    send: mpsc::UnboundedSender<(String, Event)>,
    events: mpsc::UnboundedReceiver<(String, Event)>,
}

impl Session {
    fn new(app: &Arc<Application>, dir: &Path) -> io::Result<Self> {
        let id = app.sessions.create(dir)?.header().id.clone();
        let (send, events) = mpsc::unbounded_channel();
        Ok(Self {
            app: app.clone(),
            id,
            send,
            events,
        })
    }
    async fn call(&self, method: &str, route: &str, body: Value) -> io::Result<Value> {
        let path = if route.starts_with('/') {
            route.to_owned()
        } else {
            format!("/api/session/{}/{route}", self.id)
        };
        let send = self.send.clone();
        self.app
            .prompt(method, &path, &body, move |sid, event| {
                let _ = send.send((sid, event));
            })
            .await
            .unwrap_or_else(|| panic!("missing {method} {path}"))
    }
    async fn get(&self, route: &str) -> io::Result<Value> {
        self.call("GET", route, Value::Null).await
    }
    async fn event(&mut self) -> Event {
        let (sid, event) = timeout(Duration::from_secs(8), self.events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sid, self.id);
        event
    }
    async fn ask(&mut self, listener: &TcpListener, plan: bool) -> io::Result<Value> {
        let text = if plan {
            "/plan 确认需求"
        } else {
            "确认需求"
        };
        self.call("POST", "prompt", json!({"id":"request-1","text":text}))
            .await?;
        let incoming = listener.try_clone()?;
        let (socket, request) = tokio::task::spawn_blocking(move || receive(&incoming)).await??;
        let tools = request["tools"].as_array().unwrap();
        let has = |name: &str| tools.iter().any(|t| t["function"]["name"] == name);
        assert!(has("question"));
        assert_eq!(has("edit"), !plan);
        assert_eq!(has("write"), !plan);
        let args = json!({"questions":[
         {"header":"语言","question":"选择语言","custom":false,"options":[{"label":"中文","description":"简体中文"},{"label":"英文","description":"英语"}]},
         {"header":"平台","question":"支持哪些平台","multiple":true,"custom":false,"options":[{"label":"桌面","description":"电脑"},{"label":"手机","description":"移动端"}]},
         {"header":"范围","question":"测试范围","options":[{"label":"全部","description":"全量测试"}]},
         {"header":"补充","question":"补充说明","options":[]}
        ]});
        respond(
            socket,
            json!({"tool_calls":[{"index":0,"id":"ask","type":"function","function":{"name":"question","arguments":args.to_string()}}]}),
        )?;
        loop {
            match self.event().await {
                Event::FormOpened(form) => {
                    assert_eq!(form["sessionID"], self.id);
                    assert_eq!(form["metadata"]["kind"], "question");
                    assert!(form["metadata"]["tool"]["messageID"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty()));
                    let fields = form["fields"].as_array().unwrap();
                    assert_eq!(fields.len(), 4);
                    for (i, ty) in ["select", "multiselect", "select", "text"]
                        .iter()
                        .enumerate()
                    {
                        assert_eq!(fields[i]["key"], format!("q{}", i + 1));
                        assert_eq!(fields[i]["type"], *ty);
                    }
                    assert_eq!(fields[0]["custom"], false);
                    assert_eq!(fields[0]["options"][0]["value"], "中文");
                    assert_eq!(fields[2]["custom"], true);
                    return Ok(form);
                }
                Event::Finished { error, .. } => panic!("ended before question: {error:?}"),
                _ => {}
            }
        }
    }
    async fn finished(&mut self, form: &Value, closed: bool, stopped: bool) -> io::Result<()> {
        let mut count = 0;
        loop {
            match self.event().await {
                Event::FormClosed {
                    form: actual,
                    cancelled,
                } => {
                    assert_eq!(actual["id"], form["id"]);
                    assert_eq!(actual["sessionID"], self.id);
                    assert_eq!(cancelled, closed);
                    count += 1;
                }
                Event::Finished { error, cancelled } => {
                    assert_eq!(error, None);
                    assert_eq!(cancelled, stopped);
                    assert_eq!(count, 1);
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(self.get("form").await?, json!([]));
        assert!(self
            .get("/api/session/active")
            .await?
            .get(&self.id)
            .is_none());
        Ok(())
    }
}

fn continuation(listener: &TcpListener, expected: Value) -> io::Result<()> {
    let (socket, req) = receive(listener)?;
    let results: Vec<_> = req["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .collect();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["tool_call_id"], "ask");
    let output: Value = serde_json::from_str(results[0]["content"].as_str().unwrap())?;
    assert_eq!(output, expected);
    respond(socket, json!({"content":"Plan:\n1. 核对需求"}))
}

fn answer() -> Value {
    json!({"q1":"中文","q2":["桌面","手机"],"q3":"只验收本次变更","q4":"保留历史\n不修改已有文件"})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn question_recovers_and_only_valid_replies_resume_regular_and_plan_turns() -> io::Result<()>
{
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("location[directory]", &dir.0.to_string_lossy())
        .finish();
    let index = format!("/api/form?{query}");
    let mut sessions = Vec::new();
    let expected = json!({"answers":[["中文"],["桌面","手机"],["只验收本次变更"],["保留历史\n不修改已有文件"]]});
    for plan in [false, true] {
        let mut session = Session::new(&app, &dir.0)?;
        let form = session.ask(&listener, plan).await?;
        let path = format!("/api/session/{}", session.id);
        let saved = timeout(
            Duration::from_secs(3),
            session.call("PATCH", &path, json!({"title":"renamed while running"})),
        )
        .await
        .unwrap()?;
        assert_eq!(saved["title"], "renamed while running");
        assert_eq!(
            app.sessions.route("GET", &path, &Value::Null).unwrap()?["title"],
            saved["title"]
        );
        let route = format!("form/{}", form["id"].as_str().unwrap());
        let reply = format!("{route}/reply");
        assert_eq!(session.get(&index).await?, json!([form]));
        assert_eq!(session.get("form").await?, json!([form]));
        assert_eq!(
            session
                .get("/api/form?location%5Bdirectory%5D=unrelated")
                .await?,
            json!([])
        );
        assert_eq!(session.get(&route).await?, form);
        for (k, v) in [
            ("q1", json!("未列出")),
            ("q2", json!("手机")),
            ("q2", json!(["桌面", "未知"])),
            ("q2", json!(["手机", "手机"])),
            ("q4", json!(" ")),
            ("q5", json!("额外字段")),
        ] {
            let mut invalid = answer();
            invalid[k] = v;
            let err = session
                .call("POST", &reply, json!({"answer":invalid}))
                .await
                .unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidInput);
            assert_eq!(session.get(&route).await?, form);
        }
        let body = json!({"answer":answer()});
        assert_eq!(
            session.call("POST", &reply, body.clone()).await?["ok"],
            true
        );
        assert_eq!(
            session.call("POST", &reply, body).await.unwrap_err().kind(),
            ErrorKind::NotFound
        );
        continuation(&listener, expected.clone())?;
        session.finished(&form, false, false).await?;
        assert_eq!(session.get(&index).await?, json!([]));
        sessions.push(session.id);
    }
    drop(app);
    let reopened = Application::open(&dir.0)?;
    for id in sessions {
        let snapshot = reopened.sessions.snapshot(&id)?;
        let history = gcode_sessions::history::history(&snapshot)?;
        let results: Vec<_> = history
            .iter()
            .filter_map(|msg| match msg {
                gcode_ai::Message::ToolResult {
                    id,
                    content,
                    is_error: false,
                    ..
                } if id == "ask" => Some(serde_json::from_str::<Value>(content).unwrap()),
                _ => None,
            })
            .collect();
        assert_eq!(results.as_slice(), std::slice::from_ref(&expected));
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_a_question_continues_while_interrupting_another_session_reclaims_it(
) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let mut first = Session::new(&app, &dir.0)?;
    let mut other = Session::new(&app, &dir.0)?;
    let a = first.ask(&listener, false).await?;
    let b = other.ask(&listener, true).await?;
    assert_ne!(a["id"], b["id"]);
    let route = format!("form/{}", a["id"].as_str().unwrap());
    assert_eq!(
        other.get(&route).await.unwrap_err().kind(),
        ErrorKind::NotFound
    );
    for action in ["cancel", "reply"] {
        let err = other
            .call(
                "POST",
                &format!("{route}/{action}"),
                json!({"answer":answer()}),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::NotFound);
    }
    let active = first.get("/api/session/active").await?;
    let stopped = first
        .call(
            "POST",
            "interrupt",
            json!({"runID":active[&first.id]["runID"]}),
        )
        .await?;
    assert_eq!(stopped["interrupted"], true);
    first.finished(&a, true, true).await?;
    assert_eq!(
        first
            .call(
                "POST",
                &format!("{route}/reply"),
                json!({"answer":answer()})
            )
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(other.get("form").await?, json!([b]));
    let cancel = format!("form/{}/cancel", b["id"].as_str().unwrap());
    assert_eq!(other.call("POST", &cancel, json!({})).await?["ok"], true);
    continuation(&listener, json!({"cancelled":true}))?;
    other.finished(&b, true, false).await?;
    Ok(())
}

async fn submit_with_contenders(
    session: &Session,
    form: &Value,
    path: &str,
    body: Value,
) -> io::Result<Value> {
    let id = form["id"].as_str().unwrap();
    // Poll the owner first. The single-threaded runtime cannot commit until this task yields.
    let (result, ()) = tokio::join!(
        biased;
        session.call("POST", path, body),
        async {
            assert_eq!(session.get("form").await.unwrap(), json!([form]));
            for action in ["reply", "cancel"] {
                for (target, expected) in [(id, ErrorKind::WouldBlock), ("wrong", ErrorKind::NotFound)] {
                    let route = format!("form/{target}/{action}");
                    let error = session
                        .call("POST", &route, json!({"answer":answer()}))
                        .await
                        .unwrap_err();
                    assert_eq!(error.kind(), expected, "{route}");
                }
            }
        }
    );
    result
}

#[tokio::test(flavor = "current_thread")]
async fn reply_and_dismiss_wait_for_jsonl_and_retry_the_same_form_after_a_write_conflict(
) -> io::Result<()> {
    use std::{
        fs::OpenOptions,
        io::{Seek, SeekFrom, Write},
    };
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    for dismiss in [false, true] {
        let mut session = Session::new(&app, &dir.0)?;
        let form = session.ask(&listener, false).await?;
        let action = if dismiss { "cancel" } else { "reply" };
        let path = format!("form/{}/{action}", form["id"].as_str().unwrap());
        let body = if dismiss {
            json!({})
        } else {
            json!({"answer":answer()})
        };
        let expected = if dismiss {
            json!({"cancelled":true})
        } else {
            json!({"answers":[["中文"],["桌面","手机"],["只验收本次变更"],["保留历史\n不修改已有文件"]]})
        };

        let file = app.sessions.snapshot(&session.id)?.path().to_owned();
        let mut writer = OpenOptions::new().write(true).open(&file)?;
        let size = writer.seek(SeekFrom::End(0))?;
        writer.write_all(b" ")?;
        writer.sync_data()?;
        let error = submit_with_contenders(&session, &form, &path, body.clone())
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("session changed externally"),
            "{error}"
        );
        assert_eq!(session.get("form").await?, json!([form]));
        assert_eq!(writer.metadata()?.len(), size + 1);
        writer.set_len(size)?;
        writer.sync_data()?;
        drop(writer);

        let ok = submit_with_contenders(&session, &form, &path, body.clone()).await?;
        assert_eq!(ok, json!({"ok":true}));
        let duplicate = session.call("POST", &path, body).await.unwrap_err();
        assert_eq!(duplicate.kind(), ErrorKind::NotFound);
        assert_eq!(session.get("form").await?, json!([]));
        let snapshot = app.sessions.snapshot(&session.id)?;
        let history = gcode_sessions::history::history(&snapshot)?;
        assert!(
            matches!(history.last(),Some(gcode_ai::Message::ToolResult{id,content,is_error:false,..})
            if id=="ask" && serde_json::from_str::<Value>(content)?==expected)
        );
        let incoming = listener.try_clone()?;
        tokio::task::spawn_blocking(move || continuation(&incoming, expected)).await??;
        session.finished(&form, dismiss, false).await?;
    }
    Ok(())
}
