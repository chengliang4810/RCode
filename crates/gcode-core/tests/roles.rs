use gcode_core::Application;
use serde_json::{json, Value};
use std::{
    fs,
    io::{ErrorKind, Result},
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

struct Home(PathBuf);
impl Home {
    fn open() -> Result<(Self, Application)> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "gcode-角色-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        let home = Self(path);
        let app = Application::open(&home.0)?;
        Ok((home, app))
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_editor_persists_roles_and_restores_shadowed_config() -> Result<()> {
    let (home, app) = Home::open()?;
    let project = home.0.join("项目 + code");
    fs::create_dir(&project)?;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("location[directory]", project.to_str().unwrap())
        .finish();
    let list = app
        .role_request("GET", "/api/agent", &Value::Null)
        .unwrap()?;
    assert_eq!(list.as_array().unwrap().len(), 4);
    let base = "/api/config/agents/%E8%AF%84%E5%AE%A1";
    let project_path = format!("{base}?{query}");
    let detail = format!("{base}/config?{query}");
    let payload = json!({"scope":"user","native":{"prompt":"review","model":"connection/vendor/model#high","steps":8}});
    app.role_request("POST", base, &payload).unwrap()?;
    assert_eq!(
        app.role_request("POST", base, &payload)
            .unwrap()
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    app.role_request(
        "POST",
        &project_path,
        &json!({"scope":"project","native":{"prompt":"project review"}}),
    )
    .unwrap()?;
    drop(app);
    let app = Application::open(&home.0)?;
    let row = app.role_request("GET", &detail, &Value::Null).unwrap()?;
    assert_eq!(row["scope"], "project");
    assert_eq!(row["config"]["prompt"], "project review");
    app.role_request(
        "PATCH",
        &project_path,
        &json!({"scope":"project","native":{"steps":2}}),
    )
    .unwrap()?;
    let metadata = app
        .role_request(
            "POST",
            &format!("/api/config/agents/metadata?{query}"),
            &json!({"names":[]}),
        )
        .unwrap()?;
    assert_eq!(metadata["agents"]["评审"]["scope"], "project");
    assert_eq!(
        app.role_request("GET", &format!("/api/agent?{query}"), &Value::Null)
            .unwrap()?
            .as_array()
            .unwrap()
            .len(),
        5
    );
    app.role_request("DELETE", &project_path, &json!({"scope":"project"}))
        .unwrap()?;
    let restored = app.role_request("GET", &detail, &Value::Null).unwrap()?;
    assert_eq!(restored["scope"], "user");
    assert_eq!(restored["config"]["model"], "connection/vendor/model#high");
    assert_eq!(restored["config"]["prompt"], "review");
    app.role_request(
        "PATCH",
        base,
        &json!({"scope":"user","native":{"model":null,"prompt":"updated"}}),
    )
    .unwrap()?;
    let updated = app.role_request("GET", &detail, &Value::Null).unwrap()?;
    assert_eq!(updated["config"], json!({"prompt":"updated","steps":8}));
    Ok(())
}

#[test]
fn roles_reject_invalid_scopes_names_and_permissions_without_overwriting_files() -> Result<()> {
    let (home, app) = Home::open()?;
    let base = "/api/config/agents/";
    for name in [
        "..",
        "%2e%2e%2foutside",
        "x%5Cy",
        "%00",
        "x%3Aads",
        "%ff",
        "%2F",
    ] {
        assert!(app
            .role_request(
                "POST",
                &format!("{base}{name}"),
                &json!({"scope":"user","native":{}})
            )
            .unwrap()
            .is_err());
    }
    for body in [
        json!({"scope":"project"}),
        json!({"scope":"user","native":{"mode":"primary"}}),
        json!({"scope":"user","native":{"mode":"all"}}),
        json!({"scope":"user","native":{"mode":"subagent"}}),
        json!({"scope":"user","native":{"system":"wrong"}}),
        json!({"scope":"user","prompt":"wrong"}),
        json!({"scope":"user","permission":"allow"}),
        json!({"scope":"user","native":{"permissions":[]}}),
        json!({"scope":"user","native":{"model":"invalid"}}),
    ] {
        assert!(app
            .role_request("POST", "/api/config/agents/test", &body)
            .unwrap()
            .is_err());
    }
    let file = home.0.join(".gcode/roles.json");
    assert!(!file.exists());
    fs::write(&file, b"broken")?;
    assert!(app
        .role_request("POST", "/api/config/agents/test", &json!({"scope":"user"}))
        .unwrap()
        .is_err());
    assert_eq!(fs::read(file)?, b"broken");
    Ok(())
}

#[test]
fn copied_configuration_round_trips_and_bad_requests_do_not_change_the_user_file() -> Result<()> {
    let (home, app) = Home::open()?;
    let file = home.0.join(".gcode/roles.json");
    let path = "/api/config/agents/example";
    let config = json!({"prompt":"Read the code","model":"local/model#high"});
    let create = json!({"scope":"user","native":config});
    app.role_request("POST", path, &create).unwrap()?;
    let original = fs::read(&file)?;
    let copy = app
        .role_request("GET", "/api/config/agents/example/config", &Value::Null)
        .unwrap()?["config"]
        .clone();
    assert_eq!(copy, config);
    let copy = json!({"scope":"user","native":copy});
    for query in [
        "directory=relative",
        "location%5Bdirectory%5D=",
        "directory=one&directory=two",
    ] {
        assert!(app
            .role_request(
                "DELETE",
                &format!("{path}?{query}"),
                &json!({"scope":"user"})
            )
            .unwrap()
            .is_err());
    }
    assert!(app
        .role_request("POST", "/api/config/agents/metadata", &json!({"names":{}}))
        .unwrap()
        .is_err());
    assert_eq!(fs::read(&file)?, original);
    let other = "/api/config/agents/example-copy";
    app.role_request("POST", other, &copy).unwrap()?;
    app.role_request(
        "PATCH",
        other,
        &json!({"scope":"user","native":{"steps":3}}),
    )
    .unwrap()?;
    let active = app
        .role_request("GET", "/api/agent", &Value::Null)
        .unwrap()?;
    assert_eq!(active[5]["name"], "example-copy");
    assert_eq!(active[5]["model"], config["model"]);
    let saved = app
        .role_request(
            "GET",
            "/api/config/agents/example-copy/config",
            &Value::Null,
        )
        .unwrap()?;
    assert_eq!(saved["config"]["prompt"], config["prompt"]);
    assert_eq!(saved["scope"], "user");
    assert_eq!(
        app.role_request("GET", "/api/config/agents/example/config", &Value::Null)
            .unwrap()?["config"],
        config
    );
    Ok(())
}

#[test]
fn builtin_catalog_and_user_defined_build_are_distinct() -> Result<()> {
    let (_home, app) = Home::open()?;
    let path = "/api/config/agents/build";
    let details = "/api/config/agents/build/config";
    let builtins = app
        .role_request("GET", "/api/agent", &Value::Null)
        .unwrap()?;
    let rows = builtins.as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["scout", "planner", "worker", "reviewer"]
    );
    for row in rows {
        assert!(row.get("mode").is_none());
        assert_eq!(row["scope"], "builtin");
        assert_eq!(row["builtin"], true);
        assert!(row["model"].is_null());
        let detail = app
            .role_request(
                "GET",
                &format!("/api/config/agents/{}/config", row["id"].as_str().unwrap()),
                &Value::Null,
            )
            .unwrap()?;
        assert!(detail["config"]["prompt"]
            .as_str()
            .unwrap()
            .contains("You are"));
        assert!(detail["config"].get("mode").is_none());
    }
    for query in ["", "?directory=", "?location%5Bdirectory%5D="] {
        assert_eq!(
            app.role_request("GET", &format!("/api/agent{query}"), &Value::Null)
                .unwrap()?,
            builtins
        );
        let metadata = app
            .role_request(
                "POST",
                &format!("/api/config/agents/metadata{query}"),
                &json!({"names":[]}),
            )
            .unwrap()?;
        assert!(metadata.get("disabled").is_none());
        assert_eq!(metadata["agents"].as_object().unwrap().len(), 4);
        assert_eq!(
            metadata["agents"]["scout"],
            json!({"scope":"builtin","builtin":true,"sources":{}})
        );
    }
    for query in [
        "directory=relative",
        "directory=&directory=",
        "location%5Bdirectory%5D=&directory=relative",
        "directory=%ff",
    ] {
        assert!(app
            .role_request("GET", &format!("/api/agent?{query}"), &Value::Null)
            .unwrap()
            .is_err());
    }
    app.role_request(
        "POST",
        path,
        &json!({"scope":"user","native":{"prompt":"test"}}),
    )
    .unwrap()?;
    assert_eq!(
        app.role_request("GET", details, &Value::Null).unwrap()?["config"]["prompt"],
        "test"
    );
    assert_eq!(
        app.role_request("GET", "/api/agent?location%5Bdirectory%5D=", &Value::Null)
            .unwrap()?[4],
        json!({"id":"build","name":"build","scope":"user","native":true})
    );
    let metadata = app
        .role_request(
            "POST",
            "/api/config/agents/metadata",
            &json!({"names":["build"]}),
        )
        .unwrap()?;
    assert_eq!(
        metadata["agents"]["build"]["sources"]["json"]["scope"],
        "user"
    );
    app.role_request("DELETE", path, &json!({"scope":"user"}))
        .unwrap()?;
    assert_eq!(
        app.role_request("GET", details, &Value::Null)
            .unwrap()
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    Ok(())
}

#[test]
fn user_and_project_overrides_unwind_to_builtin() -> Result<()> {
    let (home, app) = Home::open()?;
    let folder = home.0.join(".gcode");
    fs::create_dir_all(&folder)?;
    let roles = folder.join("roles.json");
    let original = serde_json::to_vec(
        &json!({"scout":{"prompt":"user","model":"custom/custom#high"},"custom":{"description":"example"}}),
    )?;
    fs::write(&roles, &original)?;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("directory", home.0.to_str().unwrap())
        .finish();
    let detail = format!("/api/config/agents/scout/config?{query}");
    let route = format!("/api/config/agents/scout?{query}");
    let get = || app.role_request("GET", &detail, &Value::Null).unwrap();
    assert_eq!(
        get()?["config"],
        json!({"prompt":"user","model":"custom/custom#high"})
    );
    let listed = app
        .role_request("GET", "/api/agent", &Value::Null)
        .unwrap()?;
    assert_eq!(listed.as_array().unwrap().len(), 5);
    assert_eq!(listed[0]["scope"], "user");
    assert!(listed[4].get("mode").is_none());
    assert_eq!(fs::read(&roles)?, original);
    app.role_request(
        "POST",
        &route,
        &json!({"scope":"project","native":{"prompt":"local"}}),
    )
    .unwrap()?;
    assert_eq!(get()?["config"]["prompt"], "local");
    app.role_request("DELETE", &route, &json!({"scope":"project"}))
        .unwrap()?;
    assert_eq!(get()?["config"]["prompt"], "user");
    app.role_request("DELETE", &route, &json!({"scope":"user"}))
        .unwrap()?;
    assert_eq!(get()?["scope"], "builtin");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&roles)?)?,
        json!({"custom":{"description":"example"}})
    );
    assert_eq!(
        app.role_request("DELETE", &route, &json!({"scope":"user"}))
            .unwrap()
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    Ok(())
}

#[test]
fn default_agent_is_inert_and_survives_unrelated_settings_writes() -> Result<()> {
    let (home, app) = Home::open()?;
    let folder = home.0.join(".gcode");
    fs::create_dir_all(&folder)?;
    let file = folder.join("settings.json");
    fs::write(&file, br#"{"defaultAgent":"reviewer"}"#)?;
    assert!(app
        .settings("GET", &Value::Null)?
        .get("defaultAgent")
        .is_none());
    assert!(app
        .settings("PUT", &json!({"defaultAgent":"scout"}))
        .is_err());
    assert!(app
        .settings("PUT", &json!({"followUpBehavior":"queue"}))?
        .get("defaultAgent")
        .is_none());
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(file)?)?["defaultAgent"],
        "reviewer"
    );
    Ok(())
}

#[test]
fn unknown_disk_fields_are_rejected_without_rewriting() -> Result<()> {
    let (home, app) = Home::open()?;
    let folder = home.0.join(".gcode");
    fs::create_dir_all(&folder)?;
    let file = folder.join("roles.json");
    let raw = br#"{"worker":{"mode":"primary","prompt":"untouched"}}"#;
    fs::write(&file, raw)?;
    assert!(app
        .role_request("GET", "/api/agent", &Value::Null)
        .unwrap()
        .is_err());
    assert!(app
        .role_request(
            "POST",
            "/api/config/agents/custom",
            &json!({"scope":"user","native":{"prompt":"new"}})
        )
        .unwrap()
        .is_err());
    assert_eq!(fs::read(file)?, raw);
    Ok(())
}

#[test]
fn builtin_model_and_project_rules_persist_without_unlocking_the_role() -> Result<()> {
    let (home, app) = Home::open()?;
    let path = "/api/config/agents/scout";
    let get = |app: &Application| {
        app.role_request("GET", &format!("{path}/config"), &Value::Null)
            .unwrap()
    };
    let original = get(&app)?;
    let patch = |app: &Application, enabled: bool| {
        app.role_request(
            "PATCH",
            path,
            &json!({"scope":"builtin","native":{"loadProjectAgents":enabled}}),
        )
        .unwrap()
    };
    let select = |app: &Application, model: Value| {
        app.role_request(
            "PATCH",
            path,
            &json!({"scope":"builtin","native":{"model":model}}),
        )
        .unwrap()
    };
    select(&app, json!("provider/model#high"))?;
    patch(&app, true)?;
    drop(app);
    let reopened = Application::open(&home.0)?;
    let mut expected = original.clone();
    expected["config"]["model"] = json!("provider/model#high");
    expected["config"]["loadProjectAgents"] = true.into();
    assert_eq!(get(&reopened)?, expected);
    assert!(reopened
        .role_request(
            "PATCH",
            path,
            &json!({"scope":"builtin","native":{"loadProjectAgents":true,"prompt":"changed"}})
        )
        .unwrap()
        .is_err());
    select(&reopened, Value::Null)?;
    assert_eq!(get(&reopened)?["config"]["loadProjectAgents"], true);
    patch(&reopened, false)?;
    assert_eq!(get(&reopened)?, original);
    Ok(())
}

#[test]
fn retired_flags_cannot_filter_roles_or_be_written() -> Result<()> {
    let (home, app) = Home::open()?;
    let folder = home.0.join(".gcode");
    fs::create_dir_all(&folder)?;
    fs::write(
        folder.join("roles.json"),
        r#"{"helper":{"hidden":true,"disabled":true,"prompt":"inspect"}}"#,
    )?;
    let rows = app
        .role_request("GET", "/api/agent", &Value::Null)
        .unwrap()?;
    assert_eq!(rows[4]["name"], "helper");
    let path = "/api/config/agents/helper";
    let detail = app
        .role_request("GET", &format!("{path}/config"), &Value::Null)
        .unwrap()?;
    assert_eq!(detail["config"], json!({"prompt":"inspect"}));
    for key in ["hidden", "disabled"] {
        assert!(app
            .role_request(
                "PATCH",
                path,
                &json!({"scope":"user","native":{(key):true}})
            )
            .unwrap()
            .is_err());
    }
    Ok(())
}
