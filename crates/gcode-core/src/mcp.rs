use gcode_ai::{native::NativeError, settings::mcp_vault, Protocol};
use gcode_mcp::{Client, Transport};
use gcode_progress::{PlanMode, Progress};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::sync::{watch, Mutex, RwLock};

const MASK: &str = "••••••••";
type Result<T> = std::result::Result<T, NativeError>;
fn error(status: u16, code: &'static str) -> NativeError {
    NativeError { status, code }
}
fn invalid() -> NativeError {
    error(400, "INVALID_MCP_CONFIG")
}
fn storage() -> NativeError {
    error(500, "MCP_STORAGE_FAILED")
}
fn failed(e: gcode_mcp::Error) -> NativeError {
    use gcode_mcp::Error::*;
    match e {
        Auth => error(502, "MCP_AUTH_FAILED"),
        Timeout => error(504, "MCP_TIMEOUT"),
        Connect | Closed | Status(_) => error(502, "MCP_CONNECTION_FAILED"),
        ToolName => error(422, "MCP_TOOL_NAME"),
        Sensitive => error(422, "MCP_SENSITIVE_RESULT"),
        Unsupported => error(422, "MCP_UNSUPPORTED"),
        Config => invalid(),
        _ => error(502, "MCP_PROTOCOL_FAILED"),
    }
}
fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 100
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
    {
        return Err(invalid());
    }
    Ok(())
}
fn transport(v: &Value) -> Result<(Transport, Duration)> {
    let map = |k: &str| -> Result<BTreeMap<String, String>> {
        match v.get(k) {
            None => Ok(BTreeMap::new()),
            Some(val) => serde_json::from_value(val.clone()).map_err(|_| invalid()),
        }
    };
    let ms = match v.get("timeout") {
        None | Some(Value::Null) => 30000,
        Some(Value::String(s)) if s.is_empty() => 30000,
        Some(Value::String(s)) => s.parse().map_err(|_| invalid())?,
        Some(n) => n.as_u64().ok_or_else(invalid)?,
    };
    if !(1..=600000).contains(&ms) {
        return Err(invalid());
    }
    let transport = match v["type"].as_str() {
        Some("local") => {
            let mut args: Vec<String> =
                serde_json::from_value(v["command"].clone()).map_err(|_| invalid())?;
            if args.first().is_none_or(|s| s.trim().is_empty()) {
                return Err(invalid());
            }
            Transport::Stdio {
                command: args.remove(0),
                args,
                env: map("environment")?,
            }
        }
        Some("remote") => {
            let url = v["url"].as_str().ok_or_else(invalid)?;
            if !url.starts_with("https://") && !url.starts_with("http://") {
                return Err(invalid());
            }
            Transport::Http {
                url: url.into(),
                headers: map("headers")?,
            }
        }
        _ => return Err(invalid()),
    };
    transport
        .validate_server_name(v["name"].as_str().ok_or_else(invalid)?)
        .map_err(failed)?;
    Ok((transport, Duration::from_millis(ms)))
}
fn visible(config: &Value) -> Value {
    let mut v = config.clone();
    for key in ["headers", "environment"] {
        if let Some(map) = v[key].as_object_mut() {
            for val in map.values_mut() {
                *val = json!(MASK)
            }
        }
    }
    if v["url"].as_str().is_some_and(|s| s.contains(['?', '@'])) {
        v["url"] = json!(MASK)
    }
    if let Some(args) = v["command"].as_array_mut() {
        for arg in args.iter_mut().skip(1) {
            *arg = json!(MASK)
        }
    }
    v
}
fn merge(name: &str, old: Option<&Value>, patch: &Value) -> Result<Value> {
    let mut config = old
        .cloned()
        .unwrap_or_else(|| json!({"enabled":true,"scope":"user","name":name}));
    for (k, val) in patch.as_object().ok_or_else(invalid)? {
        match k.as_str() {
            "name" | "directory" => {}
            "scope" if val == "user" => {}
            "enabled" if val.is_boolean() => config[k] = val.clone(),
            "description" => {
                let text = val
                    .as_str()
                    .filter(|text| text.len() <= 4096 && !text.contains('\0'))
                    .ok_or_else(invalid)?;
                config[k] = json!(text);
            }
            "headers" | "environment" => {
                let mut next = val.as_object().ok_or_else(invalid)?.clone();
                for (key, v) in &mut next {
                    if v == MASK {
                        *v = config[k].get(key).ok_or_else(invalid)?.clone()
                    }
                }
                config[k] = Value::Object(next)
            }
            "command" => {
                let mut next = val.as_array().ok_or_else(invalid)?.clone();
                for (i, v) in next.iter_mut().enumerate() {
                    if v == MASK {
                        *v = config[k].get(i).ok_or_else(invalid)?.clone()
                    }
                }
                config[k] = Value::Array(next)
            }
            "url" if val == MASK => {}
            "type" | "url" | "timeout" => config[k] = val.clone(),
            _ => return Err(invalid()),
        }
    }
    if let Some(old) = old {
        let changed = old["url"] != config["url"]
            || old["command"] != config["command"]
            || old["type"] != config["type"];
        if changed
            && ["headers", "environment"].iter().any(|&k| {
                config[k]
                    .as_object()
                    .is_some_and(|o| o.iter().any(|(key, v)| old[k].get(key) == Some(v)))
            })
        {
            return Err(error(409, "MCP_CREDENTIAL_BINDING"));
        }
    }
    transport(&config)?;
    Ok(config)
}

#[derive(Clone)]
struct Service {
    config: Value,
    reference: String,
    client: Arc<Mutex<Option<Client>>>,
    status: watch::Sender<Value>,
    disabled: watch::Sender<bool>,
}
impl Service {
    fn new(config: Value, reference: String) -> Self {
        let enabled = config["enabled"] == true;
        Self {
            config,
            reference,
            client: Arc::new(Mutex::new(None)),
            status: watch::channel(json!({"status":if enabled{"disconnected"}else{"disabled"}})).0,
            disabled: watch::channel(!enabled).0,
        }
    }
    async fn connect(&self) -> Result<Client> {
        let mut disabled = self.disabled.subscribe();
        let mut slot = self.client.lock().await;
        if *disabled.borrow() {
            return Err(error(409, "MCP_DISABLED"));
        }
        if let Some(c) = slot.as_ref().filter(|c| c.active()) {
            return Ok(c.clone());
        }
        if let Some(mut stale) = slot.take() {
            stale.close().await.map_err(failed)?;
            if *disabled.borrow() {
                return Err(error(409, "MCP_DISABLED"));
            }
        }
        let (config, timeout) = transport(&self.config)?;
        let name = self.config["name"].as_str().ok_or_else(invalid)?;
        let result = tokio::select! {
        biased;
        _=disabled.changed()=>return Err(error(409,"MCP_DISABLED")),
        c=Client::connect(name,config,timeout)=>c.map_err(failed)
        };
        match result {
            Ok(c) => {
                self.status.send_replace(json!({"status":"connected"}));
                *slot = Some(c.clone());
                Ok(c)
            }
            Err(e) => {
                self.status
                    .send_replace(json!({"status":"failed","error":e.code}));
                Err(e)
            }
        }
    }
    async fn stop(&self) -> Result<()> {
        self.disabled.send_replace(true);
        if self.config["enabled"] == true {
            self.status.send_replace(json!({"status":"disconnected"}));
        }
        if let Some(mut c) = self.client.lock().await.take() {
            c.close().await.map_err(failed)?
        }
        Ok(())
    }
    fn snapshot(&self) -> Value {
        let status = self.status.borrow().clone();
        if status["status"] == "connected"
            && self
                .client
                .try_lock()
                .is_ok_and(|c| !c.as_ref().is_some_and(Client::active))
        {
            return json!({"status":"disconnected"});
        }
        status
    }
}

type Services = BTreeMap<String, Arc<Service>>;
pub struct Manager {
    root: PathBuf,
    services: RwLock<Services>,
    shutting_down: AtomicBool,
}
impl Manager {
    pub fn open(root: &Path) -> io::Result<Self> {
        let path = root.join("mcp.json");
        let refs: BTreeMap<String, String> = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        let mut services = Services::new();
        for (name, reference) in refs {
            let config = mcp_vault::load(root, &reference)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .filter(|v| v["name"] == name && transport(v).is_ok());
            let service = if let Some(config) = config {
                Service::new(config, reference)
            } else {
                let failed = Service::new(
                    json!({"name":name,"scope":"user","enabled":false,"error":"MCP_CONFIG_UNAVAILABLE"}),
                    reference,
                );
                failed
                    .status
                    .send_replace(json!({"status":"failed","error":"MCP_CONFIG_UNAVAILABLE"}));
                failed
            };
            services.insert(name, Arc::new(service));
        }
        Ok(Self {
            root: root.into(),
            services: RwLock::new(services),
            shutting_down: AtomicBool::new(false),
        })
    }
    pub async fn shutdown(&self) -> io::Result<()> {
        self.shutting_down.store(true, Ordering::Release);
        tokio::time::timeout(Duration::from_secs(3), async {
            let services = std::mem::take(&mut *self.services.write().await);
            let mut closing = tokio::task::JoinSet::new();
            for service in services.into_values() {
                service.disabled.send_replace(true);
                closing.spawn(async move { service.stop().await });
            }
            let mut failed = false;
            while let Some(result) = closing.join_next().await {
                failed |= !matches!(result, Ok(Ok(())));
            }
            if failed {
                return Err(io::Error::other("MCP shutdown failed"));
            }
            Ok(())
        })
        .await
        .map_err(|_| io::ErrorKind::TimedOut)?
    }
    pub async fn clients(
        &self,
        protocol: Protocol,
        progress: &Progress,
        mut report: impl FnMut(String),
    ) -> Vec<Client> {
        if progress.mode() == PlanMode::Explore {
            return vec![];
        }
        let mut clients = vec![];
        let mut seen = HashSet::new();
        let services = self.services.read().await.clone();
        let mut tasks = tokio::task::JoinSet::new();
        for (name, service) in services {
            if *service.disabled.borrow() {
                continue;
            }
            tasks.spawn(async move {
                let result = service
                    .connect()
                    .await
                    .and_then(|c| c.for_agent(protocol).map_err(failed));
                (name, result)
            });
        }
        let mut results = BTreeMap::new();
        while let Some(outcome) = tasks.join_next().await {
            match outcome {
                Ok((name, out)) => {
                    results.insert(name, out);
                }
                Err(_) => report("MCP_CONNECTION_FAILED".into()),
            }
        }
        for (name, outcome) in results {
            match outcome {
                Ok(client) if client.tools().iter().any(|t| seen.contains(&t.name)) => {
                    report(format!("{name}: MCP_TOOL_NAME"))
                }
                Ok(client) => {
                    seen.extend(client.tools().iter().map(|t| t.name.clone()));
                    clients.push(client)
                }
                Err(e) => report(format!("{name}: {}", e.code)),
            }
        }
        clients
    }
    fn persist(&self, services: &Services) -> Result<()> {
        let refs: BTreeMap<_, _> = services
            .iter()
            .map(|(name, s)| (name, &s.reference))
            .collect();
        let bytes = serde_json::to_vec_pretty(&refs).map_err(|_| storage())?;
        let path = self.root.join(format!(
            ".mcp-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut file = File::create_new(&path).map_err(|_| storage())?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        if written
            .and_then(|_| fs::rename(&path, self.root.join("mcp.json")))
            .is_err()
        {
            let _ = fs::remove_file(path);
            return Err(storage());
        }
        Ok(())
    }
    async fn edit(&self, name: &str, method: &str, body: &Value) -> Result<Value> {
        validate_name(name)?;
        let mut services = self.services.write().await;
        if self.shutting_down.load(Ordering::Acquire) {
            return Err(error(503, "MCP_SHUTDOWN"));
        }
        let old = services.get(name).cloned();
        if method == "POST" && old.is_some() {
            return Err(error(409, "MCP_EXISTS"));
        }
        if method != "POST" && old.is_none() {
            return Err(error(404, "MCP_NOT_FOUND"));
        }
        if method == "PATCH" && old.as_ref().is_some_and(|s| s.config["error"].is_string()) {
            return Err(error(409, "MCP_CONFIG_UNAVAILABLE"));
        }
        let mut next = services.clone();
        let mut reuse = false;
        let new = if method == "DELETE" {
            next.remove(name);
            None
        } else {
            let cfg = merge(name, old.as_ref().map(|s| &s.config), body)?;
            let bytes = serde_json::to_vec(&cfg).map_err(|_| invalid())?;
            let reference = mcp_vault::store(&self.root, &bytes).map_err(|_| storage())?;
            let server = if let Some(previous) = old.as_deref().filter(|s| {
                [
                    "enabled",
                    "type",
                    "command",
                    "environment",
                    "url",
                    "headers",
                    "timeout",
                ]
                .iter()
                .all(|key| s.config[*key] == cfg[*key])
            }) {
                reuse = true;
                Arc::new(Service {
                    config: cfg,
                    reference,
                    ..previous.clone()
                })
            } else {
                let server = Service::new(cfg, reference);
                if old
                    .as_ref()
                    .is_some_and(|s| s.config["enabled"] == true && *s.disabled.borrow())
                {
                    server.disabled.send_replace(true);
                }
                Arc::new(server)
            };
            next.insert(name.to_owned(), server.clone());
            Some(server)
        };
        if let Err(e) = self.persist(&next) {
            if let Some(s) = new {
                mcp_vault::remove(&self.root, &s.reference).map_err(|_| storage())?
            }
            return Err(e);
        }
        *services = next;
        drop(services);
        if let Some(s) = old {
            let cleanup = mcp_vault::remove(&self.root, &s.reference);
            if !reuse {
                s.stop().await?;
            }
            cleanup.map_err(|_| error(500, "MCP_SAVED_CLEANUP_FAILED"))?;
        }
        let mut failed = false;
        if let Some(s) = new {
            if !reuse && !*s.disabled.borrow() {
                failed = s.connect().await.is_err();
            }
        }
        Ok(json!({"success":true,"reloadFailed":failed}))
    }
    async fn action(&self, name: &str, action: &str, body: &Value) -> Result<Value> {
        let services = self.services.read().await;
        let s = services
            .get(name)
            .cloned()
            .ok_or(error(404, "MCP_NOT_FOUND"))?;
        if action == "connect" {
            if s.config["enabled"] != true {
                return Err(error(409, "MCP_DISABLED"));
            }
            s.disabled.send_if_modified(std::mem::take);
        }
        drop(services);
        match action {
            "connect" => {
                s.connect().await?;
                Ok(json!({"success":true}))
            }
            "disconnect" => {
                s.stop().await?;
                Ok(json!({"success":true}))
            }
            "resources" => {
                Ok(json!({"resources":s.connect().await?.resources().await.map_err(failed)?}))
            }
            "resources/read" => Ok(
                json!({"contents":s.connect().await?.read_resource(body["uri"].as_str().ok_or_else(invalid)?).await.map_err(failed)?}),
            ),
            _ => Err(invalid()),
        }
    }
    pub async fn route(&self, method: &str, path: &str, body: &Value) -> Option<Result<Value>> {
        let path = path.split('?').next()?;
        if let Some(name) = path.strip_prefix("/api/config/mcp/") {
            if matches!(method, "POST" | "PATCH" | "DELETE") {
                return Some(self.edit(name, method, body).await);
            }
            if method == "GET" {
                return Some(
                    self.services
                        .read()
                        .await
                        .get(name)
                        .map(|s| visible(&s.config))
                        .ok_or(error(404, "MCP_NOT_FOUND")),
                );
            }
        }
        if let Some((name, action)) = path
            .strip_prefix("/api/mcp/")
            .or_else(|| path.strip_prefix("/api/experimental/mcp/"))
            .and_then(|s| s.split_once('/'))
        {
            if matches!(
                (method, action),
                ("POST", "connect" | "disconnect" | "resources/read") | ("GET", "resources")
            ) {
                return Some(self.action(name, action, body).await);
            }
        }
        if method != "GET" {
            return None;
        }
        let all = self.services.read().await;
        let data = match path {
            "/api/config/mcp" => Value::Array(all.values().map(|s| visible(&s.config)).collect()),
            "/api/mcp" => {
                json!({"data":all.iter().map(|(name,s)|json!({"name":name,"status":s.snapshot()})).collect::<Vec<_>>()})
            }
            "/api/mcp/status" => Value::Object(
                all.iter()
                    .map(|(name, s)| (name.clone(), s.snapshot()))
                    .collect(),
            ),
            _ => return None,
        };
        Some(Ok(data))
    }
}
