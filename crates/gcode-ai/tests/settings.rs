use gcode_ai::{
    settings::{Connection, Credential, Error, Model, ModelStore},
    Protocol,
};
use gcode_catalog::Catalog;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
struct Directory(PathBuf);
fn unique() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!(
        "gcode-test-{}-{}-{}",
        NEXT.fetch_add(1, Ordering::Relaxed),
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}
impl Directory {
    fn create() -> Self {
        let path = std::env::temp_dir().join(unique());
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn connection() -> Connection {
    Connection {
        id: "local".into(),
        name: "Local".into(),
        protocol: Protocol::Chat,
        base_url: "https://example.com/v1".into(),
        models: vec![],
    }
}
#[tokio::test]
async fn native_provider_lifecycle() {
    use gcode_ai::native::{mutate, query};
    use serde_json::{json, Value};
    let dir = Directory::create();
    let mut store = ModelStore::open(&dir.0).unwrap();
    let catalog = Catalog::open(&dir.0.join("cache")).unwrap();
    let create = "/api/config/providers/custom";
    let read = "/api/config/catalog/providers?directory=demo";
    let delete = "/api/config/providers/custom/custom-1";
    let secret = unique();
    let mut body = json!({
    "providerId":"custom-1",
    "config":{"name":"Demo","package":"unsupported","settings":{"baseURL":"https://example.com/custom/#"},
    "models":{"gpt-4o":{"name":"Model","capabilities":{"tools":true,"input":["text","image"]},"limit":{"context":200000,"output":12800}}}}
    });
    if cfg!(windows) {
        body["apiKey"] = json!(secret);
    }
    assert_eq!(
        mutate(&mut store, &catalog, "POST", create, &body)
            .unwrap()
            .unwrap_err()
            .status,
        400
    );
    body["config"]["package"] = json!("openai-responses");
    assert_eq!(
        mutate(&mut store, &catalog, "POST", create, &body)
            .unwrap()
            .unwrap()["providerId"],
        "custom-1"
    );
    assert_eq!(
        mutate(&mut store, &catalog, "POST", create, &body)
            .unwrap()
            .unwrap_err()
            .status,
        409
    );
    for path in [read, "/api/provider", "/api/config/providers/sources"] {
        let data = query(&store, &catalog, "GET", path, &Value::Null)
            .await
            .unwrap()
            .unwrap()
            .to_string();
        assert!(
            !data.contains(&secret) && !data.contains("apiKey") && !data.contains("example.com")
        );
    }
    let snapshot = query(
        &store,
        &catalog,
        "POST",
        "/api/config/providers/custom/read",
        &json!({"providerId":"custom-1"}),
    )
    .await
    .unwrap()
    .unwrap();
    let mut edit = json!({"providerId":"custom-1","modelId":"gpt-4o","name":"Edited","tools":false,"vision":false,"inputModalities":["text","image"],"context":100000,"output":null});
    let single = "/api/config/providers/model";
    assert_eq!(
        mutate(&mut store, &catalog, "PUT", single, &edit)
            .unwrap()
            .unwrap_err()
            .status,
        409
    );
    edit["revision"] = snapshot["revision"].clone();
    let receipt = mutate(&mut store, &catalog, "PUT", single, &edit)
        .unwrap()
        .unwrap();
    assert_eq!(receipt["modelId"], "gpt-4o");
    edit["name"] = json!("Stale");
    assert_eq!(
        mutate(&mut store, &catalog, "PUT", single, &edit)
            .unwrap()
            .unwrap_err()
            .status,
        409
    );
    drop(store);
    let mut store = ModelStore::open(&dir.0).unwrap();
    let data = query(&store, &catalog, "GET", read, &Value::Null)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(data["schemaVersion"], 1);
    let model = &data["providers"][0]["models"]["gpt-4o"];
    assert_eq!(model["name"], "Edited");
    assert_eq!(model["capabilities"]["input"], json!(["text"]));
    assert_eq!(model["capabilities"]["tools"], false);
    assert_eq!(model["limit"], json!({"context":100000,"output":null}));
    assert!(model["cost"].is_object());
    store.client("custom-1").unwrap();
    let old = "/api/provider/custom-1/auth?scope=config";
    assert!(mutate(&mut store, &catalog, "DELETE", old, &Value::Null).is_none());
    for suffix in [
        "",
        "?scope=auth",
        "?scope=config&scope=config",
        "?scope=config&%73cope=auth",
        "?scope=config&directory=",
        "?scope=config&directory=bad%ZZ",
        "?scope=config&directory=%00",
        "?scope=config&directory=a&directory=b",
        "?scope=config&other=1",
        "/extra?scope=config",
    ] {
        assert_eq!(
            mutate(
                &mut store,
                &catalog,
                "DELETE",
                &format!("{delete}{suffix}"),
                &Value::Null
            )
            .unwrap()
            .unwrap_err()
            .status,
            400
        );
    }
    let scoped = format!("{delete}?scope=config&directory=%2Fdemo");
    assert!(mutate(&mut store, &catalog, "DELETE", &scoped, &json!({}))
        .unwrap()
        .is_err());
    store.client("custom-1").unwrap();
    for expected in [true, false] {
        let route = if expected {
            scoped.clone()
        } else {
            format!("{delete}?scope=config")
        };
        let receipt = mutate(&mut store, &catalog, "DELETE", &route, &Value::Null)
            .unwrap()
            .unwrap();
        assert_eq!(receipt["removed"], expected);
    }
    assert_eq!(store.connections().count(), 0);
    let discover = json!({"package":"anthropic-messages","baseURL":"https://example.com/custom/#","apiKey":""});
    assert_eq!(
        query(
            &store,
            &catalog,
            "POST",
            "/api/config/providers/custom/models",
            &discover
        )
        .await
        .unwrap()
        .unwrap_err()
        .code,
        "MODEL_DISCOVERY_DISABLED"
    );
}
#[test]
fn saved_models_survive_restart_and_catalog_suggestions() {
    let dir = Directory::create();
    let catalog = Catalog::open(&dir.0.join("cache")).unwrap();
    let mut store = ModelStore::open(&dir.0).unwrap();
    assert!(ModelStore::open(&dir.0).is_err());
    let mut conn = connection();
    let known = Model::suggest("gpt-4o", &catalog, &conn);
    assert!(known.metadata.pricing.is_some());
    let mut unknown = Model::suggest("test-custom-model", &catalog, &conn);
    assert_eq!(unknown.metadata.context_window, 200000);
    assert_eq!(unknown.metadata.max_output, 12800);
    assert!(unknown.metadata.pricing.is_none());
    unknown.metadata.max_output = 3072;
    conn.models = vec![known, unknown];
    store.save(conn.clone(), Credential::Clear).unwrap();
    conn.models.push(conn.models[0].clone());
    assert!(matches!(
        store.save(conn, Credential::Keep),
        Err(Error::Invalid)
    ));
    drop(store);
    let mut store = ModelStore::open(&dir.0).unwrap();
    let (_, m) = store.resolve("local", "test-custom-model").unwrap();
    assert_eq!(m.metadata.max_output, 3072);
    assert!(store
        .resolve("local", "gpt-4o")
        .unwrap()
        .1
        .metadata
        .pricing
        .is_some());
    assert_eq!(store.connections().count(), 1);
    store.remove("local").unwrap();
    assert_eq!(store.connections().count(), 0);
}
#[cfg(windows)]
#[test]
fn protect_rotate_rebind_and_clear() {
    let dir = Directory::create();
    let secret = unique();
    let mut store = ModelStore::open(&dir.0).unwrap();
    let mut conn = connection();
    store
        .save(conn.clone(), Credential::Replace(&secret))
        .unwrap();
    assert!(store.has_key("local"));
    drop(store);
    for entry in fs::read_dir(&dir.0).unwrap() {
        let content = fs::read(entry.unwrap().path()).unwrap();
        assert!(!content
            .windows(secret.len())
            .any(|w| w == secret.as_bytes()));
    }
    let mut store = ModelStore::open(&dir.0).unwrap();
    store.client("local").unwrap();
    conn.base_url = "https://other.example.com#".into();
    assert!(matches!(
        store.save(conn.clone(), Credential::Keep),
        Err(Error::Binding)
    ));
    store
        .save(conn.clone(), Credential::Replace(&unique()))
        .unwrap();
    store.client("local").unwrap();
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
    store.save(conn, Credential::Clear).unwrap();
    assert!(!store.has_key("local"));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}
#[cfg(windows)]
#[test]
fn failed_save_keeps_prior_credential() {
    let dir = Directory::create();
    let mut store = ModelStore::open(&dir.0).unwrap();
    store
        .save(connection(), Credential::Replace(&unique()))
        .unwrap();
    let path = dir.0.join("models.json");
    fs::rename(&path, dir.0.join("previous")).unwrap();
    fs::create_dir(path).unwrap();
    assert!(store
        .save(connection(), Credential::Replace(&unique()))
        .is_err());
    store.client("local").unwrap();
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 4);
}
#[tokio::test]
async fn manual_model_exact_endpoint_inherits_catalog_and_keeps_explicit_choices() {
    use gcode_ai::native::{mutate, query};
    use serde_json::{json, Value};
    let dir = Directory::create();
    let mut store = ModelStore::open(&dir.0).unwrap();
    let site = "https://example.com/custom#";
    let cache = dir.0.join("cache");
    fs::create_dir(&cache).unwrap();
    fs::write(
        cache.join("models-dev.json"),
        r#"{"demo":{"models":{"m":{"id":"m","canonical_model_id":"alias","tool_call":false,"limit":{"context":8192,"output":512},"modalities":{"input":["text","image"]}}}}}"#,
    )
    .unwrap();
    let catalog = Catalog::open(&cache).unwrap();
    let route = "/api/config/providers/custom/models";
    let row = query(
        &store,
        &catalog,
        "POST",
        route,
        &json!({"catalogModelId":"m","baseURL":site}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        row["model"],
        json!({"id":"m","tools":false,"vision":true,"context":8192,"output":512})
    );
    let body = json!({
        "providerId":"custom-test",
        "config":{"name":"Demo","package":"openai-responses","settings":{"baseURL":site},
        "models":{
            "m":{"capabilities":{"output":["text"]}},
            "alias":{"capabilities":{"tools":true,"input":["text"]}},
            "unknown":{}
        }}
    });
    mutate(
        &mut store,
        &catalog,
        "POST",
        "/api/config/providers/custom",
        &body,
    )
    .unwrap()
    .unwrap();
    drop(store);
    let store = ModelStore::open(&dir.0).unwrap();
    let read = query(&store, &catalog, "GET", "/api/provider", &Value::Null)
        .await
        .unwrap()
        .unwrap();
    let models = &read["data"][0]["models"];
    assert_eq!(models["m"]["capabilities"]["tools"], false);
    assert_eq!(models["m"]["capabilities"]["toolcall"], false);
    assert_eq!(
        models["m"]["capabilities"]["input"],
        json!(["text", "image"])
    );
    assert_eq!(models["m"]["limit"], json!({"context":8192,"output":512}));
    assert_eq!(models["alias"]["capabilities"]["tools"], true);
    assert_eq!(models["alias"]["capabilities"]["input"], json!(["text"]));
    assert_eq!(models["unknown"]["capabilities"]["tools"], true);
    assert_eq!(models["unknown"]["capabilities"]["input"], json!(["text"]));
}

#[tokio::test]
async fn provider_edit_requires_new_credentials_and_rejects_stale_writes() {
    use gcode_ai::native::{mutate, query};
    use serde_json::json;
    let dir = Directory::create();
    let mut store = ModelStore::open(&dir.0).unwrap();
    let catalog = Catalog::open(&dir.0.join("cache")).unwrap();
    let route = "/api/config/providers/custom";
    let read = "/api/config/providers/custom/read";
    let id = json!({"providerId":"existing"});
    let secret = unique();
    let mut body = json!({"providerId":"existing","config":{"name":"Before","package":"openai-responses","settings":{"baseURL":"http://127.0.0.1:2"},"models":{"a":{"name":"First"}}}});
    if cfg!(windows) {
        body["apiKey"] = json!(secret);
    }
    mutate(&mut store, &catalog, "POST", route, &body)
        .unwrap()
        .unwrap();
    let draft = query(&store, &catalog, "POST", read, &id)
        .await
        .unwrap()
        .unwrap();
    assert!(!draft.to_string().contains(&secret));
    assert!(draft.get("apiKey").is_none());
    body.as_object_mut().unwrap().remove("apiKey");
    body["revision"] = draft["revision"].clone();
    body["config"]["name"] = json!("After");
    body["config"]["logo"] = json!("deepseek");
    body["config"]["models"] = json!({"a":{"preserve":true},"b":{"name":"Second"}});
    if cfg!(windows) {
        for (url, package) in [
            ("http://127.0.0.1:1", "openai-responses"),
            ("http://127.0.0.1:2", "openai-completions"),
        ] {
            let mut changed = body.clone();
            changed["config"]["settings"]["baseURL"] = json!(url);
            changed["config"]["package"] = json!(package);
            assert_eq!(
                mutate(&mut store, &catalog, "PUT", route, &changed)
                    .unwrap()
                    .unwrap_err()
                    .status,
                409
            );
            let discovery = json!({"providerId":"existing","revision":draft["revision"],"package":package,"baseURL":url});
            assert_eq!(
                query(
                    &store,
                    &catalog,
                    "POST",
                    "/api/config/providers/custom/models",
                    &discovery
                )
                .await
                .unwrap()
                .unwrap_err()
                .status,
                409
            );
        }
    }
    mutate(&mut store, &catalog, "PUT", route, &body)
        .unwrap()
        .unwrap();
    let unchanged = query(&store, &catalog, "POST", read, &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unchanged["hasKey"], cfg!(windows));
    body["revision"] = unchanged["revision"].clone();
    let replacement = unique();
    if cfg!(windows) {
        body["apiKey"] = json!(replacement);
    }
    body["config"]["settings"]["baseURL"] = json!("https://other.example.com");
    body["config"]["package"] = json!("openai-completions");
    mutate(&mut store, &catalog, "PUT", route, &body)
        .unwrap()
        .unwrap();
    assert_eq!(
        mutate(&mut store, &catalog, "PUT", route, &body)
            .unwrap()
            .unwrap_err()
            .status,
        409
    );
    drop(store);
    let mut store = ModelStore::open(&dir.0).unwrap();
    let saved = query(&store, &catalog, "POST", read, &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved["name"], "After");
    assert_eq!(saved["logo"], "deepseek");
    assert_eq!(saved["models"]["a"], draft["models"]["a"]);
    assert_eq!(saved["models"]["b"]["name"], "Second");
    assert_eq!(saved["hasKey"], cfg!(windows));
    let export = "/api/config/providers/custom/export";
    assert!(query(&store, &catalog, "POST", export, &id)
        .await
        .unwrap()
        .is_err());
    let export_request =
        json!({"providerId":"existing","includeKey":true,"revision":saved["revision"]});
    let exported = query(&store, &catalog, "POST", export, &export_request)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        exported["apiKey"],
        if cfg!(windows) {
            replacement.as_str()
        } else {
            ""
        }
    );
    assert_eq!(exported["baseURL"], "https://other.example.com");
    assert_eq!(exported["package"], "openai-completions");
    body["revision"] = saved["revision"].clone();
    body["apiKey"] = json!("");
    body["config"]["settings"]["baseURL"] = json!("https://third.example.com");
    body["config"]["models"] = json!({"renamed":{"name":"Third"}});
    mutate(&mut store, &catalog, "PUT", route, &body)
        .unwrap()
        .unwrap();
    assert!(!store.has_key("existing"));
    assert_eq!(store.connections().next().unwrap().models[0].id, "renamed");
}

#[tokio::test]
async fn discovery_rejects_redirects_without_replaying_credentials() {
    use gcode_ai::native::query;
    use serde_json::json;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };
    let dir = Directory::create();
    let store = ModelStore::open(&dir.0).unwrap();
    let catalog = Catalog::open(&dir.0.join("cache")).unwrap();
    for package in [
        "openai-completions",
        "openai-responses",
        "anthropic-messages",
    ] {
        let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        other.set_nonblocking(true).unwrap();
        let address = format!("http://{}", origin.local_addr().unwrap());
        let redirect = format!("http://{}/unrelated", other.local_addr().unwrap());
        let key = unique();
        let form = json!({"package":package,"baseURL":address,"apiKey":key});
        let server = tokio::spawn(async move {
            let (mut socket, _) = origin.accept().await.unwrap();
            let mut lines = BufReader::new(&mut socket).lines();
            let mut authenticated = false;
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.is_empty() {
                    break;
                }
                authenticated |= line.ends_with(&key);
            }
            assert!(authenticated);
            socket.write_all(format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {redirect}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        });
        let error = query(
            &store,
            &catalog,
            "POST",
            "/api/config/providers/custom/models",
            &form,
        )
        .await
        .unwrap()
        .unwrap_err();
        server.await.unwrap();
        assert_eq!(
            other.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(error.status, 502);
    }
}

#[tokio::test]
async fn native_rebind_replaces_saved_rates_without_importing_old_cache_prices() {
    use gcode_ai::native::{mutate, query};
    use serde_json::json;
    let dir = Directory::create();
    let cache = dir.0.join("cache");
    fs::create_dir(&cache).unwrap();
    let data = json!({
        "first":{"api":"https://first.example.com","models":{"m":{"id":"m","cost":{"input":5,"output":6,"cache_read":1}}}},
        "second":{"api":"https://second.example.com","models":{"m":{"id":"m","cost":{"input":2,"output":3}}}},
        "third":{"api":"https://third.example.com","models":{"m":{"id":"m"}}}
    });
    fs::write(cache.join("models-dev.json"), data.to_string()).unwrap();
    let catalog = Catalog::open(&cache).unwrap();
    let mut store = ModelStore::open(&dir.0).unwrap();
    let route = "/api/config/providers/custom";
    let id = json!({"providerId":"demo"});
    let mut body = json!({"providerId":"demo","apiKey":"","config":{"name":"demo","package":"openai-completions","settings":{"baseURL":"https://first.example.com"},"models":{"m":{"name":"Test"}}}});
    mutate(&mut store, &catalog, "POST", route, &body)
        .unwrap()
        .unwrap();
    for (host, input, cache_read) in [
        ("first", Some(5.), Some(1.)),
        ("second", Some(2.), None),
        ("third", None, None),
    ] {
        let draft = query(
            &store,
            &catalog,
            "POST",
            "/api/config/providers/custom/read",
            &id,
        )
        .await
        .unwrap()
        .unwrap();
        body["revision"] = draft["revision"].clone();
        body["config"]["settings"]["baseURL"] = json!(format!("https://{host}.example.com/v1"));
        body["config"]["models"]["m"] = if host == "third" {
            json!({"name":"Renamed"})
        } else {
            json!({"preserve":true})
        };
        mutate(&mut store, &catalog, "PUT", route, &body)
            .unwrap()
            .unwrap();
        drop(store);
        store = ModelStore::open(&dir.0).unwrap();
        let (_, model) = store.resolve("demo", "m").unwrap();
        let price = serde_json::to_value(&model.metadata.pricing).unwrap();
        assert_eq!(price["input"].as_f64(), input);
        assert_eq!(price["cache_read"].as_f64(), cache_read);
    }
}

#[tokio::test]
async fn empty_provider_reopens_and_only_local_edits_can_rebind_a_key() {
    use gcode_ai::native::{mutate, query, update_local_provider};
    use serde_json::json;
    let dir = Directory::create();
    let catalog = Catalog::open(&dir.0.join("cache")).unwrap();
    let mut store = ModelStore::open(&dir.0).unwrap();
    let route = "/api/config/providers/custom";
    let mut body = json!({"providerId":"blank","config":{"name":"New","package":"openai-completions","settings":{"baseURL":""},"models":{}}});
    let created = mutate(&mut store, &catalog, "POST", route, &body)
        .unwrap()
        .unwrap();
    drop(store);
    let mut store = ModelStore::open(&dir.0).unwrap();
    assert!(store.client("blank").is_err());
    let read = query(
        &store,
        &catalog,
        "POST",
        "/api/config/providers/custom/read",
        &body,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(read["baseURL"], "");
    assert_eq!(read["models"], json!({}));
    body["revision"] = created["revision"].clone();
    body["config"]["settings"]["baseURL"] = json!("invalid");
    assert!(update_local_provider(&mut store, &catalog, &body).is_err());
    body["config"]["settings"]["baseURL"] = json!("");
    let secret = unique();
    if cfg!(windows) {
        body["apiKey"] = json!(secret);
    }
    let saved = update_local_provider(&mut store, &catalog, &body).unwrap();
    body.as_object_mut().unwrap().remove("apiKey");
    body["revision"] = saved["revision"].clone();
    body["config"]["settings"]["baseURL"] = json!("https://example.com");
    body["config"]["package"] = json!("openai-responses");
    if cfg!(windows) {
        assert!(mutate(&mut store, &catalog, "PUT", route, &body)
            .unwrap()
            .is_err());
    }
    let updated = update_local_provider(&mut store, &catalog, &body).unwrap();
    assert!(update_local_provider(&mut store, &catalog, &body).is_err());
    drop(store);
    let store = ModelStore::open(&dir.0).unwrap();
    assert!(store.client("blank").is_ok());
    if cfg!(windows) {
        let export = json!({"providerId":"blank","revision":updated["revision"],"includeKey":true});
        let result = query(
            &store,
            &catalog,
            "POST",
            "/api/config/providers/custom/export",
            &export,
        )
        .await
        .unwrap()
        .unwrap();
        assert!(result["apiKey"] == secret);
    }
}
