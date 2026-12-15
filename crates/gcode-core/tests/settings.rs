use gcode_agent::Delivery;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct Home(PathBuf);
impl Home {
    fn create() -> io::Result<Self> {
        let root = std::env::temp_dir().join(format!(
            "gcode-settings-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root)?;
        Ok(Self(root))
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn project_layout_merges_per_hub_and_preserves_manual_order() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    let update = |body: Value| app.settings("PUT", &body);
    update(
        json!({"hubProjectLayout":{"hubId":"one","order":["second","first"],"collapsed":{"second":true}}}),
    )?;
    let data =
        update(json!({"hubProjectLayout":{"hubId":"one","order":[],"collapsed":{"first":false}}}))?;
    assert_eq!(
        data["hubProjectLayout"]["collapsed"],
        json!({"first":false,"second":true})
    );
    let data = update(json!({"promoteProjects":{"activity":{"first":1}}}))?;
    assert_eq!(
        data["hubProjectLayout"]["order"],
        json!(["second", "first"])
    );
    let data = update(json!({"hubProjectLayout":{"hubId":"two","order":["other"]}}))?;
    assert_eq!(data["hubProjectLayout"]["collapsed"], json!({}));
    assert_eq!(data["hubProjectLayout"]["order"], json!(["other"]));
    Ok(())
}

#[test]
fn delivery_and_partial_settings_survive_reopen() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    assert_eq!(app.default_delivery()?, Delivery::Steer);
    let projects = json!([{"id":"test","path":"workspace"}]);
    app.settings(
        "PUT",
        &json!({"projects":projects,"hiddenModels":[{"providerID":"custom","modelID":"local"}]}),
    )?;
    app.settings("PATCH", &json!({"followUpBehavior":"queue","hiddenProviders":["custom"],"providerOrder":["other","custom"],"providerModelOrder":{"custom":["b","a"]}}))?;
    drop(app);
    let app = Application::open(&home.0)?;
    assert_eq!(app.default_delivery()?, Delivery::FollowUp);
    assert!(app
        .settings("PUT", &json!({"followUpBehavior":"invalid","projects":[]}))
        .is_err());
    assert!(app
        .settings("PUT", &json!({"projects":[{"id":"test"}]}))
        .is_err());
    let data = app.settings("PUT", &json!({"followUpBehavior":"steer"}))?;
    assert_eq!(data["projects"], projects);
    assert_eq!(data["hiddenModels"][0]["modelID"], "local");
    assert_eq!(data["hiddenProviders"], json!(["custom"]));
    assert_eq!(data["providerOrder"], json!(["other","custom"]));
    assert_eq!(data["providerModelOrder"]["custom"], json!(["b","a"]));
    assert!(app
        .settings("PUT", &json!({"providerModelOrder":{"custom":false}}))
        .is_err());
    assert_eq!(app.default_delivery()?, Delivery::Steer);
    Ok(())
}

#[test]
fn retention_requires_complete_preferences_and_rejects_old_previews() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    let path = home.0.join(".gcode/settings.json");
    let legacy =
        json!({"autoDeleteEnabled":true,"autoDeleteAfterDays":1,"sessionRetentionAction":"delete"});
    fs::write(&path, serde_json::to_vec(&legacy)?)?;
    let defaults = app.settings("GET", &Value::Null)?;
    assert_eq!(defaults["autoDeleteEnabled"], false);
    assert_eq!(defaults["autoDeleteAfterDays"], 30);
    assert_eq!(defaults["sessionRetentionAction"], "archive");
    assert!(app.check_retention(|_, _| {})?.is_none());
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path)?)?, legacy);
    let incomplete =
        json!({"sessionRetention":{"autoDeleteEnabled":true,"sessionRetentionAction":"delete"}});
    fs::write(&path, serde_json::to_vec(&incomplete)?)?;
    assert!(app.check_retention(|_, _| {}).is_err());
    assert!(!home.0.join(".gcode/retention-state.json").exists());

    let mut prefs = json!({"autoDeleteEnabled":false,"autoDeleteAfterDays":30,"sessionRetentionAction":"archive"});
    fs::write(&path, b"{}")?;
    for days in [1, 365] {
        let next = app.settings(
            "PATCH",
            &json!({"expectedRetention":prefs,"autoDeleteAfterDays":days}),
        )?;
        assert_eq!(next["autoDeleteAfterDays"], days);
        assert_eq!(next["autoDeleteEnabled"], false);
        assert!(next.get("expectedRetention").is_none());
        let stale = app.retention_request(
            "POST",
            "/api/session/retention/preview",
            &json!({"expectedRetention":prefs,"protectedIDs":[]}),
            |_, _| {},
        );
        assert_eq!(stale.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        prefs["autoDeleteAfterDays"] = json!(days);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&path)?)?,
            json!({"sessionRetention":prefs})
        );
    }
    Ok(())
}

#[test]
fn preserves_unrelated_fields_and_rejects_damaged_files() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    let path = home.0.join(".gcode/settings.json");
    fs::write(&path, br#"{"private":42}"#)?;
    assert_eq!(app.default_delivery()?, Delivery::Steer);
    let themes = json!({"lightThemeId":"carbonfox-light","darkThemeId":"cursor-dark","themeVariant":"dark","useSystemTheme":false});
    let data = app.settings("PUT", &themes)?;
    let stored = app.settings("GET", &Value::Null)?;
    for (key, value) in themes.as_object().unwrap() {
        assert_eq!(&stored[key], value);
    }
    assert!(data.get("private").is_none());
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?["private"],
        42
    );
    fs::write(&path, b"{")?;
    assert!(app.settings("GET", &Value::Null).is_err());
    assert!(app.settings("PUT", &json!({"themeVariant":"light"})).is_err());
    assert_eq!(fs::read(path)?, b"{");
    Ok(())
}

const WORKSPACES: &str = "/api/gcode/workspaces";
fn user_path(path: &std::path::Path) -> String {
    path.to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/")
}

#[test]
fn workspace_attaches_orders_detaches_and_reopens() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    let first = home.0.join("项目 1");
    let second = home.0.join("notes");
    fs::create_dir(&first)?;
    fs::create_dir(&second)?;
    let a = user_path(&first.canonicalize()?);
    let b = user_path(&second.canonicalize()?);
    let legacy = json!({"id":"legacy/project","path":a,"label":"Existing","color":"keyword"});
    app.settings(
        "PUT",
        &json!({"projects":[legacy],"activeProjectId":"legacy/project","followUpBehavior":"queue"}),
    )?;
    let body = json!({"paths":[a,b,first.join(".")],"label":" Shared ","activate":true,"prepend":true,"createWorkspace":true});
    let created = app.workspaces("POST", WORKSPACES, &body).unwrap()?;
    let project = &created["project"];
    let id = project["id"].as_str().unwrap();
    assert!(id.starts_with("ws_"));
    assert_eq!(created["settings"]["activeProjectId"], id);
    assert_eq!(created["settings"]["projects"], json!([project, legacy]));
    assert_eq!(project["label"], "Shared");
    assert_eq!(project["paths"], json!([a, b]));
    assert_eq!(project["path"], a);
    let patch = |id: &str, paths: Value| {
        app.workspaces(
            "PATCH",
            &format!("{WORKSPACES}/{id}"),
            &json!({"paths":paths}),
        )
        .unwrap()
    };
    let edited = patch("legacy%2Fproject", json!([b, a]))?;
    assert_eq!(edited["project"]["id"], "legacy/project");
    assert_eq!(edited["project"]["color"], "keyword");
    assert_eq!(edited["project"]["path"], b);
    assert_eq!(edited["project"]["paths"], json!([b, a]));
    assert_eq!(edited["settings"]["projects"][1], edited["project"]);
    let blank = patch("legacy%2Fproject", json!([]))?;
    let dir = PathBuf::from(blank["project"]["path"].as_str().unwrap());
    assert!(dir.is_dir());
    assert_eq!(blank["project"]["paths"], json!([]));
    fs::write(dir.join("keep"), "content")?;
    patch("legacy%2Fproject", json!([a]))?;
    let detached = patch("legacy%2Fproject", json!([]))?;
    assert_eq!(detached, blank);
    assert_eq!(fs::read_to_string(dir.join("keep"))?, "content");
    let scratch = app
        .workspaces(
            "POST",
            WORKSPACES,
            &json!({"paths":[],"label":"Scratch","createWorkspace":true}),
        )
        .unwrap()?;
    assert_ne!(scratch["project"]["path"], blank["project"]["path"]);
    assert!(std::path::Path::new(scratch["project"]["path"].as_str().unwrap()).is_dir());
    assert_eq!(scratch["settings"]["activeProjectId"], id);
    assert_eq!(scratch["settings"]["projects"][2], scratch["project"]);
    drop(app);
    let reopened = Application::open(&home.0)?;
    assert_eq!(reopened.settings("GET", &Value::Null)?, scratch["settings"]);
    assert_eq!(reopened.default_delivery()?, Delivery::FollowUp);
    Ok(())
}

#[test]
fn invalid_workspace_changes_preserve_authority() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    let dir = user_path(&home.0);
    let before=app.settings("PUT",&json!({"projects":[{"id":"foreign","hostId":"other","path":dir},{"id":"local","path":dir}]}))?;
    for paths in [
        json!([dir, "relative"]),
        json!([home.0.join("missing")]),
        json!([home.0.join(".gcode/settings.json")]),
        json!([{"path":dir}]),
        json!(vec![dir.clone(); 25]),
    ] {
        assert!(app
            .workspaces(
                "POST",
                WORKSPACES,
                &json!({"paths":paths,"label":"invalid"})
            )
            .unwrap()
            .is_err());
    }
    for id in ["foreign", "missing", "local%", "local%00", "local/other"] {
        assert!(app
            .workspaces("PATCH", &format!("{WORKSPACES}/{id}"), &json!({"paths":[]}))
            .unwrap()
            .is_err());
    }
    assert!(app
        .workspaces(
            "PATCH",
            &format!("{WORKSPACES}/local"),
            &json!({"paths":[dir,dir]})
        )
        .unwrap()
        .is_err());
    assert_eq!(app.settings("GET", &Value::Null)?, before);
    Ok(())
}

#[test]
fn concurrent_workspace_creates_retain_every_project() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    std::thread::scope(|scope| {
        for n in 0..6 {
            let app = &app;
            scope.spawn(move || {
         let body=json!({"paths":[],"label":format!("Scratch {n}"),"activate":true,"prepend":true});
         app.workspaces("POST",WORKSPACES,&body).unwrap().unwrap();
      });
        }
    });
    let settings = app.settings("GET", &Value::Null)?;
    assert_eq!(settings["projects"].as_array().unwrap().len(), 6);
    assert_eq!(settings["projects"][0]["id"], settings["activeProjectId"]);
    Ok(())
}

#[test]
fn retired_preferences_are_hidden_and_reject_writes() -> io::Result<()> {
    let home = Home::create()?;
    let app = Application::open(&home.0)?;
    let keys = [
        "autoCreateWorktree",
        "collapsedModelProviders",
        "defaultFileViewerPreview",
        "desktopKeepAwakeEnabled",
        "desktopLanAccessEnabled",
        "desktopMinimizeToTrayEnabled",
        "desktopWindowControlsPosition",
        "directoryShowHidden",
        "gitModelId",
        "gitProviderId",
        "globalBehaviorPrompt",
        "homeDirectory",
        "inputSpellcheckEnabled",
        "markdownDisplayMode",
        "maxLastMessageLength",
        "notificationTemplates",
        "pinnedDirectories",
        "recentAgents",
        "recentEfforts",
        "showExpandedBashTools",
        "showSplitAssistantMessageActions",
        "showSubagentTaskDetails",
        "showToolFileIcons",
        "skillCatalogs",
        "splashBgDark",
        "splashBgLight",
        "splashFgDark",
        "splashFgLight",
        "stickyUserHeader",
        "summarizeLastMessage",
        "toolCallExpansion",
        "typographySizes",
        "uiLanguage",
        "userMessageRenderingMode",
        "questionAutoDelegateEnabled",
        "sessionTitleRefreshEnabled",
        "responseStyleEnabled",
        "responseStylePreset",
        "responseStyleCustomInstructions",
        "summaryCustomBaseURL",
        "summaryCustomModelID",
        "summaryLength",
        "summaryModelID",
        "summaryModelMode",
        "summaryProviderID",
        "summaryThreshold",
        "summaryCommitPrompt",
        "summarySessionTitlePrompt",
        "defaultGitIdentityId",
        "gitChangesViewMode",
        "gitmojiEnabled",
        "filesViewShowGitignored",
        "inputBarOffset",
        "mobileKeyboardMode",
        "reportUsage",
        "smallModelUseDefault",
        "smallModelOverride",
        "showDeletionDialog",
    ];
    let mut stored = json!({"defaultModel": "selected"});
    for key in keys {
        stored[key] = json!(true);
    }
    fs::create_dir_all(home.0.join(".gcode"))?;
    fs::write(home.0.join(".gcode/settings.json"), stored.to_string())?;
    let visible = app.settings("GET", &Value::Null)?;
    assert_eq!(visible["defaultModel"], "selected");
    for key in keys {
        assert!(visible.get(key).is_none(), "{key}");
        assert!(app.settings("PUT", &json!({(key): true})).is_err(), "{key}");
    }
    Ok(())
}
