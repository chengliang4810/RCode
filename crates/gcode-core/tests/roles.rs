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
    assert_eq!(list, json!([]));
    let base = "/api/config/agents/%E8%AF%84%E5%AE%A1";
    let project_path = format!("{base}?{query}");
    let detail = format!("{base}/config?{query}");
    let payload = json!({"scope":"user","native":{"system":"review","model":"connection/vendor/model#high","mode":"all","steps":8}});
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
        &json!({"scope":"project","prompt":"project review","hidden":true}),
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
        &json!({"scope":"project","native":{"disabled":true}}),
    )
    .unwrap()?;
    let metadata = app
        .role_request(
            "POST",
            &format!("/api/config/agents/metadata?{query}"),
            &json!({"names":[]}),
        )
        .unwrap()?;
    assert_eq!(metadata["disabled"][0]["name"], "评审");
    assert_eq!(
        app.role_request("GET", &format!("/api/agent?{query}"), &Value::Null)
            .unwrap()?
            .as_array()
            .unwrap()
            .len(),
        0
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
        &json!({"scope":"user","native":{"model":null,"system":"updated"}}),
    )
    .unwrap()?;
    let updated = app.role_request("GET", &detail, &Value::Null).unwrap()?;
    assert_eq!(
        updated["config"],
        json!({"prompt":"updated","mode":"all","steps":8})
    );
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
    let config = json!({"prompt":"Read the code","model":"local/model#high","disabled":true,"mode":"subagent"});
    let mut create = config.clone();
    create["scope"] = json!("user");
    app.role_request("POST", path, &create).unwrap()?;
    let original = fs::read(&file)?;
    let mut copy = app
        .role_request("GET", "/api/config/agents/example/config", &Value::Null)
        .unwrap()?["config"]
        .clone();
    assert_eq!(copy, config);
    copy["scope"] = json!("user");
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
        &json!({"scope":"user","native":{"disabled":false}}),
    )
    .unwrap()?;
    let active = app
        .role_request("GET", "/api/agent", &Value::Null)
        .unwrap()?;
    assert_eq!(active[0]["name"], "example-copy");
    assert_eq!(active[0]["model"], config["model"]);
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
fn empty_catalog_and_user_defined_build_are_distinct() -> Result<()> {
    let (_home, app) = Home::open()?;
    let path = "/api/config/agents/build";
    let details = "/api/config/agents/build/config";
    for query in ["", "?directory=", "?location%5Bdirectory%5D="] {
        assert_eq!(
            app.role_request("GET", &format!("/api/agent{query}"), &Value::Null)
                .unwrap()?,
            json!([])
        );
        assert_eq!(
            app.role_request(
                "POST",
                &format!("/api/config/agents/metadata{query}"),
                &json!({"names":[]})
            )
            .unwrap()?,
            json!({"agents":{},"disabled":[]})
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
        &json!({"scope":"user","native":{"system":"test"}}),
    )
    .unwrap()?;
    assert_eq!(
        app.role_request("GET", details, &Value::Null).unwrap()?["config"]["prompt"],
        "test"
    );
    assert_eq!(
        app.role_request("GET", "/api/agent?location%5Bdirectory%5D=", &Value::Null)
            .unwrap()?,
        json!([{"id":"build","name":"build","scope":"user","native":true,"mode":"primary"}])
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
    app.role_request(
        "PATCH",
        path,
        &json!({"scope":"user","native":{"mode":"subagent","disabled":true}}),
    )
    .unwrap()?;
    assert_eq!(
        app.role_request("GET", "/api/agent", &Value::Null)
            .unwrap()?,
        json!([])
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
