use crate::core_host::CoreHost;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, ErrorKind},
    path::Path,
    sync::Mutex,
};

static VOICE_LOCK: Mutex<()> = Mutex::new(());
mod magic_prompts;

fn themes(root: &Path) -> io::Result<Value> {
    let entries = match fs::read_dir(root.join("themes")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(json!({"themes":[]})),
        Err(e) => return Err(e),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.path().extension().is_some_and(|e| e == "json")
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            paths.push(entry.path());
        }
    }
    paths.sort();
    let mut themes = Vec::new();
    let mut skipped = 0;
    for path in paths {
        let theme = fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= 1024 * 1024)
            .and_then(|_| fs::read(path).ok())
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .filter(|v| v["metadata"].is_object() && v["colors"].is_object());
        if let Some(theme) = theme {
            themes.push(theme);
            if themes.len() == 256 {
                break;
            }
        } else {
            skipped += 1;
        }
    }
    Ok(json!({"themes":themes,"skipped":skipped}))
}

fn defaults() -> Value {
    json!({
        "asrContext": "The speaker is discussing software development and technical tasks with an AI assistant. Speech may mix Mandarin Chinese and English within the same sentence. The conversation may cover requirements, system design, implementation, debugging, testing, deployment, and maintenance. Common software engineering terms include alpha, beta, release, stable, version, build, branch, commit, merge, pull request, code review, bug, fix, hotfix, patch, refactor, rollback, deploy, CI/CD, API, SDK, and CLI. Technical terms, product names, acronyms, and code identifiers may be spoken in English within otherwise Chinese sentences.",
        "asrResourceId":"volc.seedasr.sauc.duration",
        "dictationEnabled":false,
        "sttProvider":"local",
        "sttServerUrl":"http://localhost:8001/v1",
        "sttModel":"deepdml/faster-whisper-large-v3-turbo-ct2",
        "sttLocalModel":"",
        "sttLanguage":"",
        "apiKey":"",
        "sttApiKey":""
    })
}

fn apply(data: &mut Value, patch: &Value) -> io::Result<()> {
    let fields = patch.as_object().ok_or(ErrorKind::InvalidInput)?;
    for (name, value) in fields {
        match (name.as_str(), value) {
            ("dictationEnabled", Value::Bool(_)) => data[name] = value.clone(),
            (_, Value::String(s))
                if data[name].is_string()
                    && !s.contains('\0')
                    && (if name == "asrContext" {
                        s.encode_utf16().count() <= 2000
                    } else {
                        s.len() <= 4096 && !s.contains(['\r', '\n'])
                    }) =>
            {
                let trimmed = s.trim();
                if name == "sttProvider"
                    && !matches!(trimmed, "local" | "volcengine" | "openai-compatible")
                {
                    return Err(ErrorKind::InvalidInput.into());
                }
                if name == "sttServerUrl"
                    && !trimmed.is_empty()
                    && !url::Url::parse(trimmed).is_ok_and(|u| {
                        matches!(u.scheme(), "http" | "https")
                            && u.username().is_empty()
                            && u.password().is_none()
                            && u.fragment().is_none()
                            && u.has_host()
                    })
                {
                    return Err(ErrorKind::InvalidInput.into());
                }
                data[name] = json!(trimmed);
            }
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
    }
    Ok(())
}

pub(crate) fn speech_config(
    root: &Path,
    settings: &Value,
    patch: Option<&Value>,
) -> io::Result<Value> {
    let _guard = VOICE_LOCK
        .lock()
        .map_err(|_| io::Error::other("voice settings unavailable"))?;
    let file = root.join("voice-settings.json");
    let mut data = defaults();
    for (key, value) in data.as_object_mut().unwrap() {
        if !matches!(key.as_str(), "apiKey" | "sttApiKey")
            && let Some(saved) = settings.get(key)
            && (saved.is_boolean() && value.is_boolean() || saved.is_string() && value.is_string())
        {
            *value = saved.clone();
        }
    }
    let mut stored: Value = match fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e),
    };
    let fields = stored.as_object_mut().ok_or(ErrorKind::InvalidData)?;
    let reference = fields.remove("credential");
    if fields.contains_key("apiKey") || fields.contains_key("sttApiKey") {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "plaintext voice credentials are unsupported",
        ));
    }
    apply(&mut data, &stored).map_err(|_| ErrorKind::InvalidData)?;
    if let Some(handle) = &reference {
        let bytes =
            gcode_core::speech_vault::load(root, handle.as_str().ok_or(ErrorKind::InvalidData)?)
                .map_err(io::Error::other)?;
        let keys: Value = serde_json::from_slice(&bytes)?;
        if keys["server"] != data["sttServerUrl"] {
            return Err(ErrorKind::InvalidData.into());
        }
        apply(&mut data, &keys["secrets"]).map_err(|_| ErrorKind::InvalidData)?;
    }
    let old_server = data["sttServerUrl"].clone();
    if let Some(patch) = patch {
        let local_enabled =
            |value: &Value| value["dictationEnabled"] == true && value["sttProvider"] == "local";
        let was_local = local_enabled(&data);
        let old_language = data["sttLanguage"].clone();
        apply(&mut data, patch)?;
        if local_enabled(&data) && (!was_local || old_language != data["sttLanguage"]) {
            crate::native_dictation::local_language(
                data["sttLanguage"].as_str().unwrap_or_default(),
            )
            .map_err(|code| io::Error::new(ErrorKind::Unsupported, code))?;
        }
        if old_server != data["sttServerUrl"] && patch.get("sttApiKey").is_none() {
            data["sttApiKey"] = json!("");
        }
    }
    if patch.is_some() {
        fs::create_dir_all(root)?;
        let mut public = data.clone();
        let mut secrets = json!({});
        let mut configured = false;
        for key in ["apiKey", "sttApiKey"] {
            secrets[key] = public
                .as_object_mut()
                .unwrap()
                .remove(key)
                .ok_or(ErrorKind::InvalidData)?;
            configured |= secrets[key] != "";
        }
        if configured {
            let bytes =
                serde_json::to_vec(&json!({"server":data["sttServerUrl"],"secrets":secrets}))?;
            public["credential"] =
                json!(gcode_core::speech_vault::store(root, &bytes).map_err(io::Error::other)?);
        }
        let result = crate::os::write_atomic_private(&file, &serde_json::to_vec(&public)?)
            .map_err(io::Error::other);
        let stale = if result.is_ok() {
            reference.as_ref().and_then(Value::as_str)
        } else {
            public["credential"].as_str()
        };
        if let Some(id) = stale {
            gcode_core::speech_vault::remove(root, id).map_err(io::Error::other)?;
        }
        result?;
    }
    Ok(data)
}
fn voice(root: &Path, settings: &Value, patch: Option<&Value>) -> io::Result<Value> {
    let mut data = speech_config(root, settings, patch)?;
    let fields = data.as_object_mut().unwrap();
    for (secret, flag) in [
        ("apiKey", "configured"),
        ("sttApiKey", "sttApiKeyConfigured"),
    ] {
        let configured = fields
            .remove(secret)
            .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()));
        fields.insert(flag.to_owned(), json!(configured));
    }
    Ok(data)
}

fn settings_document(root: &Path, name: &str, patch: Option<&Value>) -> io::Result<Value> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let path = root.join(name);
    let invalid = || io::Error::from(ErrorKind::InvalidInput);
    let conflict = || io::Error::from(ErrorKind::AlreadyExists);
    let files = gcode_core::native::ClientFiles::default();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let (current, size) = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() <= LIMIT => (
            files.handle(
                root,
                "GET",
                &format!("/api/fs/read?path={name}&revision=true"),
                &Value::Null,
                &stop,
            )?,
            meta.len(),
        ),
        Ok(_) => return Err(invalid()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            (json!({"content":"","revision":"missing"}), 0)
        }
        Err(e) => return Err(e),
    };
    let raw = current["content"].as_str().ok_or_else(invalid)?;
    let normalized = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    let Some(patch) = patch else {
        return Ok(json!({"content":normalized(raw),"revision":current["revision"]}));
    };
    let revision = patch["revision"].as_str().ok_or_else(invalid)?;
    let content = normalized(patch["content"].as_str().ok_or_else(invalid)?);
    if current["revision"] != revision {
        return Err(conflict());
    }
    let overhead = size.saturating_sub(raw.len() as u64)
        + if raw.contains("\r\n") {
            content.matches('\n').count() as u64
        } else {
            0
        };
    if content.len() as u64 + overhead > LIMIT || content.contains('\0') {
        return Err(invalid());
    }
    let mut write = json!({"path":name,"content":content});
    if revision != "missing" {
        write["revision"] = current["revision"].clone();
    }
    let saved = files.handle(root, "POST", "/api/fs/write", &write, &stop)?;
    Ok(json!({"content":content,"revision":saved["revision"]}))
}

pub async fn request(host: &CoreHost, method: &str, route: &str, body: &Value) -> Option<Value> {
    let magic = magic_prompts::operation(method, route);
    match (method, route) {
        ("GET", "/api/system/info") => {
            let version = crate::ota::DesktopClientMetadata::default().version;
            return Some(json!({"status":200,"body":{"gcodeVersion":version}}));
        }
        ("POST", "/api/voice/session") => {
            return Some(crate::native_dictation::ticket(host, body).await);
        }
        (
            "GET",
            "/api/debug/location" | "/api/config" | "/api/config/themes" | "/api/voice/settings",
        )
        | ("PUT", "/api/voice/settings")
        | ("GET" | "PUT", "/api/behavior/agents-md") => (),
        _ if magic.is_some() => (),
        _ => return None,
    }
    let Ok(core) = host.open().await.cloned() else {
        return Some(json!({"status":503,"body":{"code":"CORE_UNAVAILABLE"}}));
    };
    let active = if route == "/api/debug/location" {
        match core
            .app
            .prompt("GET", "/api/session/active", &Value::Null, |_, _| {})
            .await
        {
            Some(Ok(Value::Object(sessions))) => Some(sessions),
            _ => return Some(json!({"status":503,"body":{"code":"SESSION_STATUS_UNAVAILABLE"}})),
        }
    } else {
        None
    };
    let patch = (method == "PUT").then(|| body.clone());
    let read_voice = route == "/api/voice/settings";
    let behavior = route == "/api/behavior/agents-md";
    let read_themes = route == "/api/config/themes";
    let result = tokio::task::spawn_blocking(move || -> io::Result<Value> {
        if behavior {
            return settings_document(core.app.sessions.config_dir(), "AGENTS.md", patch.as_ref());
        }
        if let Some(operation) = magic {
            return operation.run(core.app.sessions.config_dir(), patch.as_ref());
        }
        if read_themes {
            return themes(core.app.sessions.config_dir());
        }
        if let Some(active) = active {
            let mut dirs = BTreeSet::new();
            for id in active.keys() {
                let session = core.app.sessions.snapshot(id)?;
                dirs.insert(session.header().cwd.clone());
            }
            return Ok(Value::Array(
                dirs.into_iter()
                    .map(|dir| json!({"directory":dir}))
                    .collect(),
            ));
        }
        let settings = core.app.settings("GET", &Value::Null)?;
        if read_voice {
            return voice(core.app.sessions.config_dir(), &settings, patch.as_ref());
        }
        let mut config = json!({});
        if let Some(model) = settings["defaultModel"].as_str().filter(|s| !s.is_empty()) {
            config["model"] = json!(model);
        }
        Ok(config)
    })
    .await;
    Some(match result {
        Ok(Ok(body)) => json!({"status":200,"body":body}),
        Ok(Err(e)) if behavior && e.kind() == ErrorKind::AlreadyExists => {
            json!({"status":409,"body":{"code":"BEHAVIOR_DOCUMENT_CHANGED"}})
        }
        Ok(Err(e)) if e.kind() == ErrorKind::AlreadyExists => {
            json!({"status":409,"body":{"code":"SETTINGS_CHANGED"}})
        }
        Ok(Err(e)) if read_voice && method == "PUT" && e.kind() == ErrorKind::Unsupported => {
            let code = match e.to_string().as_str() {
                "local_language_unsupported" => "local_language_unsupported",
                "local_not_installed" => "local_not_installed",
                _ => crate::native_dictation::LOCAL_UNSUPPORTED,
            };
            json!({"status":400,"body":{"code":code,"error":code}})
        }
        Ok(Err(e)) if e.kind() == ErrorKind::InvalidInput => {
            json!({"status":400,"body":{"code":"INVALID_SETTINGS"}})
        }
        _ => json!({"status":500,"body":{"code":"RUNTIME_SETTINGS_UNAVAILABLE"}}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn voice_rejects_plaintext_and_rebinds_vault_credentials() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::os::random_uuid());
        fs::create_dir(&root)?;
        let path = root.join("voice-settings.json");
        let secret = crate::os::random_uuid();
        for key in ["apiKey", "sttApiKey"] {
            let bytes = serde_json::to_vec(&json!({(key):secret}))?;
            fs::write(&path, &bytes)?;
            let patch = json!({"dictationEnabled":false});
            for change in [None, Some(&patch)] {
                let error = voice(&root, &json!({}), change).unwrap_err();
                assert_eq!(error.kind(), ErrorKind::InvalidData);
                assert!(!error.to_string().contains(&secret));
                assert!(fs::read(&path)? == bytes);
            }
        }
        fs::remove_file(&path)?;
        let patch = json!({"sttApiKey":secret,"sttServerUrl":"https://example.com/v1"});
        let view = voice(&root, &json!({}), Some(&patch))?;
        assert_eq!(view["sttApiKeyConfigured"], true);
        assert!(!view.to_string().contains(&secret));
        assert!(!fs::read_to_string(&path)?.contains(&secret));
        assert!(speech_config(&root, &json!({}), None)?["sttApiKey"] == secret);
        let patch = json!({"sttServerUrl":"https://example.org/v1"});
        assert_eq!(
            voice(&root, &json!({}), Some(&patch))?["sttApiKeyConfigured"],
            false
        );
        assert!(speech_config(&root, &json!({}), None)?["sttApiKey"] == "");
        fs::remove_dir_all(root)
    }
    #[test]
    fn enabled_local_dictation_can_be_edited_and_disabled_without_reactivation() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::os::random_uuid());
        fs::create_dir(&root)?;
        let path = root.join("voice-settings.json");
        fs::write(&path, r#"{"dictationEnabled":true,"sttProvider":"local"}"#)?;
        let read = || voice(&root, &Value::Null, None);
        let save = |patch: Value| voice(&root, &Value::Null, Some(&patch));
        assert_eq!(read()?["dictationEnabled"], true);
        assert_eq!(
            save(json!({"asrContext":"context"}))?["asrContext"],
            "context"
        );
        assert_eq!(
            save(json!({"sttLanguage":"zz-ZZ"})).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
        let disabled = save(json!({"dictationEnabled":false}))?;
        assert_eq!(disabled["dictationEnabled"], false);
        let error = save(json!({"dictationEnabled":true,"sttLanguage":"zz-ZZ"})).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(read()?, disabled);
        for provider in ["volcengine", "openai-compatible"] {
            let enabled = save(json!({"sttProvider":provider,"dictationEnabled":true}))?;
            assert_eq!(enabled["sttProvider"], provider);
            assert_eq!(enabled["dictationEnabled"], true);
            let error = save(json!({"sttProvider":" local ","sttLanguage":"zz-ZZ"})).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Unsupported);
            assert_eq!(read()?, enabled);
            assert_eq!(
                save(json!({"sttProvider":"local","dictationEnabled":false}))?,
                disabled
            );
        }
        fs::remove_dir_all(root)
    }
    #[test]
    fn voice_persists_and_does_not_expose_secrets() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::os::random_uuid());
        let initial = voice(&root, &json!({}), None)?;
        assert_eq!(initial["dictationEnabled"], false);
        assert!(initial.get("apiKey").is_none());
        let saved = voice(
            &root,
            &json!({}),
            Some(
                &json!({"dictationEnabled":true,"sttLanguage":" zh ","sttProvider":"openai-compatible"}),
            ),
        )?;
        assert_eq!(saved["sttLanguage"], "zh");
        assert!(saved.get("sttApiKey").is_none());
        assert!(voice(&root, &json!({}), Some(&json!({"sttProvider":"invalid"}))).is_err());
        assert_eq!(voice(&root, &json!({}), None)?, saved);
        fs::remove_dir_all(root)
    }
}
