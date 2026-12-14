#![cfg(any(windows, target_os = "macos"))]
mod common;
use common::{receive, respond, Project};
use serde_json::{json, Value};
use std::{io::Result, time::Duration};
use tokio::time::timeout;

#[tokio::test]
async fn continued_session_is_checked_before_replacing_a_task() -> Result<()> {
    let (project, app, _listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":project.0}]}))?;
    let nested = project.0.join("other");
    std::fs::create_dir(&nested)?;
    let owned = app.sessions.create(&project.0)?.header().id.clone();
    let other = app.sessions.create(&nested)?.header().id.clone();
    let save = |session: &str| {
        app.schedule_route("PUT", "/api/projects/p/scheduled-tasks", &json!({"task":{
            "id":"continued","name":"check","enabled":true,
            "schedule":{"kind":"interval","seconds":60,"timezone":"UTC"},
            "execution":{"kind":"session","sessionId":session,"prompt":"check","providerID":"connection","modelID":"vendor/model"}
        }})).unwrap()
    };
    save(&owned)?;
    assert!(save(&other).is_err());
    assert!(save("missing").is_err());
    let current = app
        .schedule_route(
            "GET",
            "/api/projects/p/scheduled-tasks/continued",
            &Value::Null,
        )
        .unwrap()?;
    assert_eq!(current["task"]["execution"]["sessionId"], owned);
    Ok(())
}

#[tokio::test]
async fn editor_pause_and_catalog_toggle_preserve_the_running_script_snapshot() -> Result<()> {
    let (dir, app, _listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":dir.0}]}))?;
    let route = |m: &str, p: &str, b: Value| app.schedule_route(m, p, &b).unwrap();
    let catalog = "/api/gcode/scheduled-tasks";
    for project in ["p", ""] {
        let global = project.is_empty();
        let collection = if global {
            catalog
        } else {
            "/api/projects/p/scheduled-tasks"
        };
        let id = if global { "shared" } else { "local" };
        let suffix = if global { "?projectId=" } else { "" };
        let one = format!("{collection}/{id}{suffix}");
        let patch = if global { &one } else { collection };
        let run = format!("{collection}/{id}/run{suffix}");
        let source = if global {
            "const { projects } = await gcode.projects.list()\nif (!projects.length) return run.skip(\"empty\")\nawait gcode.sessions.create({\n project: projects[0].id,\n prompt: `first`,\n wait: true,\n})"
        } else {
            "await gcode.sessions.create({\n project: \"p\",\n prompt: `first`,\n wait: true,\n})"
        };
        let mut body = json!({"task":{"id":id,"enabled":true,"name":"first","execution":{"kind":"script","source":source},"schedule":{"kind":"daily","times":["09:00"],"timezone":"UTC"}}});
        if global {
            body["projectId"] = json!("");
        }
        route(
            if global { "POST" } else { "PUT" },
            collection,
            body.clone(),
        )?;
        let started = route("POST", &run, Value::Null)?;
        let detail = format!(
            "/api/gcode/scripts/runs/{}",
            started["runId"].as_str().unwrap()
        );
        body["task"]["enabled"] = json!(false);
        body["task"]["name"] = json!("edited");
        body["task"]["execution"]["source"] = json!(source.replace("first", "second"));
        let saved = route("PATCH", patch, body.clone())?;
        assert_eq!(saved["task"]["enabled"], false);
        assert_eq!(saved["task"]["state"]["nextRunAt"], Value::Null);
        assert_eq!(saved["tasks"][0]["name"], "edited");
        let dispatch = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
        assert_eq!(dispatch.task.prompt, "first");
        assert!(app.dispatch(dispatch, |_| {}).await.is_err());
        let ended = route("GET", &detail, Value::Null)?;
        assert_eq!(ended["run"]["status"], "cancelled");
        assert_eq!(ended["run"]["sourceSnapshot"], source);
        let resumed = route("PATCH", patch, json!({"task":{"id":id,"enabled":true}}))?;
        assert_eq!(resumed["task"]["execution"], body["task"]["execution"]);
        assert!(resumed["task"]["state"]["nextRunAt"].is_number());
        route("POST", &run, Value::Null)?;
        assert!(route("POST", &format!("{detail}/cancel"), Value::Null).is_err());
        route("PATCH", patch, json!({"task":{"id":id,"enabled":false}}))?;
        let dispatch = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
        assert_eq!(dispatch.task.prompt, "second");
        assert!(app.dispatch(dispatch, |_| {}).await.is_err());
        route("DELETE", &one, Value::Null)?;
    }
    Ok(())
}

#[tokio::test]
async fn native_template_history_and_manual_execution() -> Result<()> {
    let (project, app, listener) = Project::open()?;
    app.settings(
        "PATCH",
        &json!({"projects":[{"id":"p /","path":project.0}]}),
    )?;
    let catalog = "/api/gcode/scheduled-tasks";
    let collection = "/api/projects/p%20%2F/scheduled-tasks";
    let task = format!("{collection}/daily");
    let route = |m: &str, p: &str, b: Value| app.schedule_route(m, p, &b).unwrap();
    let api = route("GET", "/api/gcode/scripts/api", Value::Null)?;
    let methods = api["methods"].as_array().unwrap();
    assert_eq!(
        methods
            .iter()
            .map(|method| {
                assert!(!method["description"].as_str().unwrap().is_empty());
                (
                    method["name"].as_str().unwrap(),
                    method["signature"].as_str().unwrap(),
                )
            })
            .collect::<Vec<_>>(),
        [
            (
                "gcode.sessions.create",
                "create({ project, prompt, model, wait })"
            ),
            ("gcode.models.match", "match(query)"),
            ("gcode.projects.list", "list()"),
        ]
    );
    let source = r#"// scheduled project
const model = await gcode.models.match("vendor/model")
await gcode.sessions.create({
  project: "p /", // demo
  prompt: `test scheduled
second line`,
  model,
  wait: true,
})
"#;
    let body = json!({"task":{"name":"daily","id":"daily","enabled":true,"execution":{"kind":"script","source":source},"schedule":{"kind":"weekly","times":["09:30","18:00"],"weekdays":[1,3,5],"timezone":"Asia/Shanghai"}}});
    route("PUT", collection, body.clone())?;
    let saved = route("GET", catalog, Value::Null)?;
    assert_eq!(
        saved["tasks"][0]["task"]["execution"],
        body["task"]["execution"]
    );
    assert_eq!(saved["tasks"][0]["projectId"], "p /");
    assert!(route(
        "GET",
        "/api/projects/other/scheduled-tasks/daily",
        Value::Null
    )
    .is_err());
    let mut invalid = body;
    invalid["task"]["execution"]["source"] = json!(format!("{source}return 42"));
    assert!(route("PATCH", collection, invalid).is_err());
    let server = std::thread::spawn(move || -> Result<()> {
        let (stream, request) = receive(&listener)?;
        assert!(request.to_string().contains("test scheduled"));
        respond(stream, json!({"content":"complete"}))
    });
    let run = route("POST", &format!("{task}/run"), Value::Null)?;
    assert!(route("POST", &format!("{task}/run"), Value::Null).is_err());
    let dispatch = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    assert_eq!(run["runId"], dispatch.run.id);
    assert_eq!(dispatch.task.prompt, "test scheduled\nsecond line");
    app.dispatch(dispatch, |_| {}).await?;
    server.join().unwrap()?;
    let result = route("GET", &task, Value::Null)?;
    assert_eq!(result["task"]["state"]["lastStatus"], "success");
    assert!(result["task"]["state"]["lastSessionId"].is_string());
    let again = route("POST", &format!("{task}/run"), Value::Null)?;
    assert!(route(
        "POST",
        &format!("{task}/stop"),
        json!({"runId":run["runId"]})
    )
    .is_err());
    route(
        "POST",
        &format!("{task}/stop"),
        json!({"runId":again["runId"]}),
    )?;
    let dispatch = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    assert!(app.dispatch(dispatch, |_| {}).await.is_err());
    route(
        "PATCH",
        collection,
        json!({"task":{"id":"daily","enabled":false}}),
    )?;
    assert!(route("POST", &format!("{task}/run"), Value::Null).is_err());
    route("DELETE", &task, Value::Null)?;
    let history = "/api/gcode/scheduled-task-runs?limit=1&projectId=p%20%2F&taskId=daily";
    let page = route("GET", history, Value::Null)?;
    assert_eq!(page["runs"][0]["status"], "cancelled");
    let cursor = page["nextCursor"].as_str().unwrap();
    let older = route("GET", &format!("{history}&before={cursor}"), Value::Null)?;
    assert_eq!(older["runs"][0]["status"], "success");
    assert_eq!(older["runs"][0]["trigger"], "manual");
    assert_eq!(older["complete"], true);
    let test = route("POST", "/api/gcode/scripts/run", json!({"source":source}))?;
    assert_eq!(test["run"]["trigger"], "adhoc");
    assert_eq!(test["run"]["taskId"], "");
    let detail = format!(
        "/api/gcode/scripts/runs/{}",
        test["run"]["id"].as_str().unwrap()
    );
    assert_eq!(
        route("GET", &detail, Value::Null)?["run"]["sourceSnapshot"],
        source
    );
    route("POST", &format!("{detail}/cancel"), Value::Null)?;
    let dispatch = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    assert!(app.dispatch(dispatch, |_| {}).await.is_err());
    assert_eq!(
        route("GET", &detail, Value::Null)?["run"]["status"],
        "cancelled"
    );
    assert_eq!(route("GET", catalog, Value::Null)?["tasks"], json!([]));
    let global = r#"const { projects } = await gcode.projects.list()
if (!projects.length) return run.skip("empty")
await gcode.sessions.create({
  project: projects[0].id,
  prompt: `global`,
  wait: true,
})"#;
    route(
        "POST",
        catalog,
        json!({"projectId":"","task":{"id":"g","name":"global","enabled":true,"schedule":{"kind":"once","date":"2099-12-31","time":"15:00","timezone":"UTC"},"execution":{"kind":"script","source":global}}}),
    )?;
    assert_eq!(
        route("GET", &format!("{catalog}/g?projectId="), Value::Null)?["task"]["execution"]
            ["source"],
        global
    );
    Ok(())
}

#[tokio::test]
async fn desktop_resumes_timer_and_publishes_linked_history() -> Result<()> {
    use gcode_core::native::Desktop;
    use gcode_sessions::history::history;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tokio::sync::{mpsc, oneshot};

    let (project, app, listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":project.0}]}))?;
    let path = "/api/projects/p/scheduled-tasks";
    app.schedule_route("PUT",path,&json!({"task":{
        "id":"timer","name":"audit","enabled":true,
        "execution":{"kind":"script","source":"await gcode.sessions.create({\n  project: \"p\",\n  prompt: `scheduled audit`,\n  wait: true,\n})"},
        "schedule":{"kind":"interval","seconds":60,"timezone":"Asia/Shanghai"}
    }})).unwrap()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    app.schedule(|s| {
        s.set_enabled("timer", false, now - 58)?;
        s.set_enabled("timer", true, now - 57)?;
        assert_eq!(s.next_wake(), Some(now + 3));
        Ok(())
    })?;
    drop(app);
    let desktop = Desktop::open(&project.0)?;
    let app = desktop.app.clone();
    let (stop, exit) = oneshot::channel();
    let (tx, mut events) = mpsc::unbounded_channel();
    let driver = tokio::spawn(desktop.app.clone().drive(exit, move |event| {
        if let Some(payload) = app.schedule_event(&event).unwrap() {
            tx.send(payload).unwrap();
        }
    }));
    let started = timeout(Duration::from_secs(8), events.recv())
        .await?
        .unwrap();
    assert_eq!(started["type"], "gcode:scheduled-task-ran");
    assert_eq!(started["properties"]["status"], "running");
    assert_eq!(started["properties"]["projectId"], "p");
    assert_eq!(started["properties"]["taskId"], "timer");
    assert!(started["properties"]["ranAt"].as_i64().unwrap() >= (now + 3) * 1000);
    let server = std::thread::spawn(move || -> Result<()> {
        let (stream, request) = receive(&listener)?;
        assert!(request.to_string().contains("scheduled audit"));
        respond(stream, json!({"content":"audit complete"}))
    });
    let finished = timeout(Duration::from_secs(8), events.recv())
        .await?
        .unwrap();
    stop.send(()).unwrap();
    timeout(Duration::from_secs(4), driver).await???;
    server.join().unwrap()?;
    assert_eq!(
        started["properties"]["runId"],
        finished["properties"]["runId"]
    );
    assert_eq!(finished["properties"]["status"], "success");
    let rows = desktop
        .app
        .schedule_route("GET", "/api/gcode/scheduled-task-runs", &Value::Null)
        .unwrap()?;
    assert_eq!(rows["runs"].as_array().unwrap().len(), 1);
    assert_eq!(rows["runs"][0]["trigger"], "scheduled");
    assert_eq!(
        rows["runs"][0]["sessionId"],
        finished["properties"]["sessionId"]
    );
    let session = desktop
        .app
        .sessions
        .resume(rows["runs"][0]["sessionId"].as_str().unwrap())?;
    assert_eq!(history(&session)?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn saved_global_task_stays_bound_across_reorder_and_rejects_replacement() -> Result<()> {
    let (dir, app, listener) = Project::open()?;
    let other = dir.0.join("other");
    std::fs::create_dir(&other)?;
    let original = json!({"id":"p","path":dir.0});
    let alternate = json!({"id":"q","path":other});
    let projects = |rows: Value| app.settings("PATCH", &json!({"projects":rows}));
    projects(json!([original, alternate]))?;
    let collection = "/api/gcode/scheduled-tasks";
    let one = "/api/gcode/scheduled-tasks/bound?projectId=";
    let route = |m: &str, p: &str, b: Value| app.schedule_route(m, p, &b).unwrap();
    let mut body = json!({"projectId":"","task":{
        "id":"bound","enabled":true,"name":"first",
        "execution":{"kind":"prompt","prompt":"check","providerID":"connection","modelID":"vendor/model"},
        "schedule":{"kind":"interval","seconds":600,"timezone":"UTC"}
    }});
    route("POST", collection, body.clone())?;
    projects(json!([alternate, original]))?;
    body["task"]["name"] = json!("renamed");
    route("PATCH", one, body.clone())?;
    route(
        "POST",
        "/api/gcode/scheduled-tasks/bound/run?projectId=",
        Value::Null,
    )?;
    let dispatch = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    assert_eq!(dispatch.task.project, dir.0);
    assert_eq!(dispatch.task.model, "connection/vendor/model");
    projects(json!([alternate,{"id":"replacement","path":dir.0}]))?;
    let failure = app.dispatch(dispatch, |_| {}).await.unwrap_err();
    assert_eq!(failure.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(
        route("GET", one, Value::Null)?["task"]["state"]["lastStatus"],
        "error"
    );
    assert!(route("PATCH", one, body).is_err());
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[tokio::test]
async fn scheduled_script_distinguishes_connections_and_preserves_the_continued_session(
) -> Result<()> {
    let (project, app, listener) = Project::open()?;
    app.settings(
        "PATCH",
        &json!({"projects":[{"id":"p","path":project.0,"defaultModel":"connection/vendor/model"}]}),
    )?;
    {
        let mut models = app.models()?;
        let mut duplicate = models.connections().next().unwrap().clone();
        duplicate.id = "secondary".into();
        duplicate.models[0].metadata.reasoning_levels = vec!["high".into()];
        models
            .save(duplicate, gcode_ai::settings::Credential::Clear)
            .map_err(std::io::Error::other)?;
    }
    let sid = app.sessions.create(&project.0)?.header().id.clone();
    let source = |query: Value| {
        format!("const model = await gcode.models.match({query})\nawait gcode.sessions.create({{\n project: \"p\",\n prompt: `preserved`,\n model,\n wait: true,\n}})")
    };
    let exact = source(json!({"providerID":"secondary","modelID":"vendor/model"}));
    let path = "/api/projects/p/scheduled-tasks";
    let mut body = json!({"task":{"id":"continued","name":"first","enabled":true,
        "execution":{"kind":"script","sessionId":sid,"source":exact,"variant":"high"},
        "schedule":{"kind":"interval","seconds":300,"timezone":"UTC"}}});
    app.schedule_route("PUT", path, &body).unwrap()?;
    body["task"]["name"] = json!("edited");
    app.schedule_route("PATCH", path, &body).unwrap()?;
    for variant in [json!("removed"), json!("low"), json!(12)] {
        let mut rejected = body.clone();
        rejected["task"]["execution"]["variant"] = variant.clone();
        assert_eq!(
            app.schedule_route("PATCH", path, &rejected)
                .unwrap()
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert!(app
            .schedule_route(
                "POST",
                "/api/gcode/scripts/run",
                &json!({"source":exact,"variant":variant})
            )
            .unwrap()
            .is_err());
    }
    for bad in [
        json!("vendor/model"),
        json!({"providerID":"missing","modelID":"vendor/model"}),
        json!(""),
        Value::Null,
    ] {
        let script = source(bad);
        body["task"]["execution"]["source"] = json!(script);
        assert_eq!(
            app.schedule_route("PATCH", path, &body)
                .unwrap()
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert!(app
            .schedule_route("POST", "/api/gcode/scripts/run", &json!({"source":script}))
            .unwrap()
            .is_err());
    }
    app.schedule_route("POST", &format!("{path}/continued/run"), &Value::Null)
        .unwrap()?;
    let job = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    assert_eq!(job.task.model, "secondary/vendor/model");
    assert_eq!(job.task.name, "edited");
    assert_eq!(job.task.schedule, gcode_automation::Schedule::Interval(300));
    assert_eq!(
        job.task.session,
        gcode_automation::SessionPolicy::Continue(sid.clone())
    );
    let server = std::thread::spawn(move || -> Result<()> {
        let (stream, request) = receive(&listener)?;
        assert!(request.to_string().contains("preserved"));
        assert_eq!(request["reasoning_effort"], "high");
        respond(stream, json!({"content":"continued reply"}))
    });
    app.dispatch(job, |_| {}).await?;
    server.join().unwrap()?;
    let history = gcode_sessions::history::history(&app.sessions.resume(&sid)?)?;
    assert!(
        matches!(history.last(), Some(gcode_ai::Message::Assistant(reply)) if reply.text == "continued reply")
    );
    app.schedule_route("POST", &format!("{path}/continued/run"), &Value::Null)
        .unwrap()?;
    let queued = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    {
        let mut models = app.models()?;
        let mut duplicate = models
            .connections()
            .find(|c| c.id == "secondary")
            .unwrap()
            .clone();
        duplicate.models[0].metadata.reasoning_levels.clear();
        models
            .save(duplicate, gcode_ai::settings::Credential::Clear)
            .map_err(std::io::Error::other)?;
    }
    assert_eq!(
        app.dispatch(queued, |_| {}).await.unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
    Ok(())
}

#[tokio::test]
async fn assistant_schedule_ownership_is_atomic_and_survives_editor_saves() -> Result<()> {
    let (dir, app, _listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":dir.0}]}))?;
    let app = std::sync::Arc::new(app);
    let mut ids = Vec::new();
    for name in ["one", "two"] {
        let bot = app
            .assistant(
                "POST",
                "/api/gcode/assistants",
                &json!({"name":name,"providerID":"connection","modelID":"vendor/model"}),
                |_, _| {},
            )
            .await
            .unwrap()?;
        ids.push(bot["id"].as_str().unwrap().to_owned());
    }
    let create = json!({"action":"create","projectID":"p","name":"report","schedule":{"kind":"daily","times":["12:30"],"timezone":"UTC"},"prompt":"report"});
    let saved = app.assistant_schedule(&ids[0], &create)?;
    assert_eq!(saved["projectID"], "p");
    assert_eq!(saved["taskID"], saved["task"]["id"]);
    let incomplete = json!({"action":"update","taskID":saved["taskID"],"enabled":false});
    let hint = app
        .assistant_schedule(&ids[0], &incomplete)
        .unwrap_err()
        .to_string();
    assert!(hint.contains(r#""projectID":"p""#));
    let denied = app
        .assistant_schedule(&ids[1], &incomplete)
        .unwrap_err()
        .to_string();
    assert!(!denied.contains(r#""projectID":"p""#));
    let task = &saved["task"];
    assert_eq!(task["execution"]["assistantID"], ids[0]);
    assert_eq!(task["execution"]["providerID"], "connection");
    assert_eq!(task["execution"]["modelID"], "vendor/model");
    let mut patch = json!({"action":"update","projectID":"p","taskID":task["id"]});
    assert!(app.assistant_schedule(&ids[0], &patch).is_err());
    patch["enabled"] = json!(false);
    assert!(app.assistant_schedule(&ids[1], &patch).is_err());
    let paused = app.assistant_schedule(&ids[0], &patch)?;
    assert_eq!(paused["task"]["enabled"], false);
    assert_eq!(paused["task"]["execution"], task["execution"]);
    assert_eq!(paused["task"]["schedule"], task["schedule"]);
    assert_eq!(
        app.assistant_schedule(&ids[1], &json!({"action":"list"}))?["tasks"],
        json!([])
    );
    let put = |row: &Value| {
        app.schedule_route(
            "PUT",
            "/api/projects/p/scheduled-tasks",
            &json!({"task":row}),
        )
        .unwrap()
    };
    let mut row = task.clone();
    row["execution"]["assistantID"] = json!(ids[1]);
    assert!(put(&row).is_err());
    row["execution"]
        .as_object_mut()
        .unwrap()
        .remove("assistantID");
    row["name"] = json!("editor");
    assert_eq!(put(&row)?["task"]["execution"]["assistantID"], ids[0]);
    row["id"] = json!("shared");
    row["execution"]["assistantId"] = json!(ids[0]);
    assert!(put(&row).is_err());
    row["execution"]
        .as_object_mut()
        .unwrap()
        .remove("assistantId");
    put(&row)?;
    let list = json!({"action":"list"});
    let exact = json!({"action":"list","projectID":"p","taskID":"shared"});
    assert_eq!(app.assistant_schedule(&ids[1], &list)?["tasks"], json!([]));
    assert_eq!(
        app.assistant_schedule(&ids[0], &list)?["tasks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        app.assistant_schedule(&ids[1], &exact)?["tasks"][0]["task"]["id"],
        "shared"
    );
    assert!(app
        .assistant_schedule(&ids[1], &json!({"action":"list","taskID":"shared"}))
        .is_err());
    assert!(app
        .assistant_schedule(
            &ids[1],
            &json!({"action":"list","projectID":"wrong","taskID":"shared"})
        )
        .is_err());
    let claim = json!({"action":"update","projectID":"p","taskID":"shared","name":"claimed"});
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let run = |index: usize| {
            barrier.wait();
            app.assistant_schedule(&ids[index], &claim)
        };
        let first = scope.spawn(move || run(0));
        let second = run(1);
        [first.join().unwrap(), second]
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let winner = results.iter().position(Result::is_ok).unwrap();
    assert_eq!(
        results[winner].as_ref().unwrap()["task"]["execution"]["assistantID"],
        ids[winner]
    );
    assert!(app.assistant_schedule(&ids[1 - winner], &exact).is_err());
    drop(app);
    let reopened = gcode_core::Application::open(&dir.0)?;
    let current = reopened
        .schedule_route(
            "GET",
            "/api/projects/p/scheduled-tasks/shared",
            &Value::Null,
        )
        .unwrap()?;
    assert_eq!(current["task"]["execution"]["assistantID"], ids[winner]);
    let mut script =
        json!({"action":"update","projectID":"p","taskID":"shared","source":"invalid"});
    assert!(reopened.assistant_schedule(&ids[winner], &script).is_err());
    script["source"] = json!(
        "await gcode.sessions.create({\n project: \"p\",\n prompt: `second`,\n wait: true,\n})"
    );
    let changed = reopened.assistant_schedule(&ids[winner], &script)?;
    assert_eq!(changed["task"]["execution"]["source"], script["source"]);
    assert_eq!(changed["task"]["execution"]["assistantID"], ids[winner]);
    assert_eq!(changed["task"]["schedule"], current["task"]["schedule"]);
    assert!(changed["task"]["execution"].get("prompt").is_none());
    script["prompt"] = json!("ambiguous");
    assert!(reopened.assistant_schedule(&ids[winner], &script).is_err());
    Ok(())
}
