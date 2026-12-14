mod common;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct Home(PathBuf);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_command_expands_selected_skills_before_model_dispatch() -> io::Result<()> {
    use gcode_coding_agent::Event;
    use std::{sync::Arc, time::Duration};
    let (dir, app, listener) = common::Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    for (path, body) in [
        (
            "skills/review",
            json!({"scope":"user","description":"Code review","instructions":"Inspect code carefully."}),
        ),
        (
            "commands/explain",
            json!({"scope":"user","template":"Explain $1 and $2"}),
        ),
    ] {
        app.skill_request("POST", &format!("/api/config/{path}"), &body)
            .unwrap()?;
    }
    let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/command"),
        &json!({"name":"explain","text":"one two","skills":[{"id":"review"}]}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = send.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, body) = common::receive(&listener)?;
    let user = body["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(user["role"], "user");
    let content = user["content"].to_string();
    assert!(content.contains("Inspect code carefully.") && content.contains("Explain one and two"));
    common::respond(socket, json!({"content":"Done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), recv.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    Ok(())
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_resources_survive_edits_and_resolve_prompt_references() -> io::Result<()> {
    let root = std::env::temp_dir().join(format!(
        "gcode-skills-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root)?;
    let home = Home(root);
    let cwd = home.0.join("project 目录");
    fs::create_dir(&cwd)?;
    let app = Application::open(&home.0)?;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("location[directory]", &cwd.to_string_lossy())
        .finish();
    let call = |method: &str, path: &str, body: Value| {
        app.skill_request(method, &format!("/api/{path}?{query}"), &body)
            .unwrap()
    };
    let resource = "config/skills/review";
    call(
        "POST",
        resource,
        json!({"scope":"project","description":"Safety: review","instructions":"Read changes.","supportingFiles":[{"path":"ref/file.md","content":"sample"}]}),
    )?;
    assert_eq!(
        call("GET", "skill", Value::Null)?["data"][0]["name"],
        "review"
    );
    assert_eq!(
        call("GET", "config/skills", Value::Null)?["skills"][0]["scope"],
        "project"
    );
    let file = "config/skills/review/files/ref%2Ffile.md";
    assert_eq!(call("GET", file, Value::Null)?["content"], "sample");
    call("PUT", file, json!({"content":"edited"}))?;
    assert!(call(
        "PUT",
        "config/skills/review/files/..%2Fescape",
        json!({"content":"bad"})
    )
    .is_err());
    assert!(call("DELETE", "config/skills/review/files/SKILL.md", Value::Null).is_err());
    call("PATCH", resource, json!({"instructions":"Inspect code."}))?;
    assert_eq!(
        call("GET", resource, Value::Null)?["sources"]["md"]["description"],
        "Safety: review"
    );
    assert_eq!(call("GET", file, Value::Null)?["content"], "edited");
    call(
        "POST",
        "config/commands/explain",
        json!({"template":"Explain $1 and $2","model":"demo/team/model#high","argument-hint":"first second"}),
    )?;
    assert_eq!(
        call("GET", "command", Value::Null)?["data"][0]["name"],
        "explain"
    );
    let text = app.expand_resources(
        &cwd,
        &json!({"skills":[{"id":"review"}]}),
        "[command:explain] one two",
    )?;
    assert!(text.contains("Inspect code.") && text.ends_with("Explain one and two"));
    let command = "config/commands/explain";
    call("PATCH", command, json!({"description":"Explain two items"}))?;
    let list = call("GET", "command", Value::Null)?;
    assert_eq!(list["data"][0]["model"], "demo/team/model#high");
    assert!(list["data"][0].get("agent").is_none());
    assert_eq!(list["data"][0]["argumentHint"], "first second");
    let details = call("GET", command, Value::Null)?;
    assert_eq!(details["sources"]["md"]["model"], "demo/team/model#high");
    for invocation in ["/explain one two", "[command:explain] one two"] {
        let (prompt, model) =
            app.expand_resources_with_selection(&cwd, &Value::Null, invocation)?;
        assert_eq!(prompt, "Explain one and two");
        assert_eq!(model.as_deref(), Some("demo/team/model#high"));
    }
    assert!(call("PATCH", command, json!({"agent":"worker"})).is_err());
    assert!(details["sources"]["md"].get("agent").is_none());
    call("PATCH", command, json!({"model":""}))?;
    assert_eq!(
        app.expand_resources_with_selection(&cwd, &Value::Null, "/explain one two")?,
        ("Explain one and two".to_owned(), None)
    );
    assert!(app
        .expand_resources(&cwd, &Value::Null, "/skill:review fix")
        .unwrap()
        .contains("Inspect code."));
    call("DELETE", resource, Value::Null)?;
    assert!(call("GET", resource, Value::Null).is_err());
    assert!(app
        .expand_resources(&cwd, &Value::Null, "/skill:review fix")
        .is_err());
    Ok(())
}
