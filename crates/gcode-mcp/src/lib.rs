use gcode_ai::Tool;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};
mod process;
mod transport;
use std::sync::Arc;
use tokio::sync::{watch, Mutex};
use transport::Wire;

pub enum Transport {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Config,
    Connect,
    Auth,
    Status(u16),
    Protocol,
    Rpc(i64),
    Closed,
    Timeout,
    Limit,
    ToolName,
    UnknownTool,
    Unsupported,
    Cancelled,
    Sensitive,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MCP: {self:?}")
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;

struct Session {
    wire: Wire,
    seq: u64,
}
#[derive(Clone)]
pub struct Client {
    server: String,
    session: Arc<Mutex<Session>>,
    closed: watch::Sender<bool>,
    timeout: Duration,
    tools: Vec<Tool>,
    names: BTreeMap<String, String>,
    capabilities: Value,
    secrets: Secrets,
}

fn qualify(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}
fn identifier(s: &str) -> bool {
    !s.is_empty() && s.chars().any(|c| c.is_ascii_alphanumeric())
}
#[derive(Clone, Default)]
struct Secrets(Vec<(String, bool)>);

impl Secrets {
    fn add(&mut self, value: &str, credential: bool) {
        if !value.is_empty() {
            self.0.push((value.to_owned(), credential));
        }
    }

    fn contains(&self, text: &str, identifier: bool) -> bool {
        self.0.iter().any(|(value, credential)| {
            if value.len() >= 8 || (*credential && identifier) {
                return text.contains(value);
            }
            if !credential {
                return text == value;
            }
            text.match_indices(value).any(|(at, _)| {
                !text[..at].ends_with(char::is_alphanumeric)
                    && !text[at + value.len()..].starts_with(char::is_alphanumeric)
            })
        })
    }

    fn leaked(&self, value: &Value, field: &str) -> bool {
        match value {
            Value::Object(obj) => obj.iter().any(|(k, v)| {
                let structural = matches!(
                    k.as_str(),
                    "type"
                        | "properties"
                        | "required"
                        | "inputSchema"
                        | "name"
                        | "description"
                        | "tools"
                        | "resources"
                        | "content"
                        | "contents"
                        | "text"
                        | "uri"
                        | "blob"
                        | "capabilities"
                        | "protocolVersion"
                        | "serverInfo"
                        | "version"
                );
                ((!structural || field == "properties") && self.contains(k, true))
                    || self.leaked(v, k)
            }),
            Value::Array(items) => items.iter().any(|item| self.leaked(item, field)),
            Value::String(s)
                if field == "type"
                    && matches!(
                        s.as_str(),
                        "string"
                            | "integer"
                            | "number"
                            | "object"
                            | "boolean"
                            | "array"
                            | "null"
                            | "text"
                            | "image"
                            | "audio"
                            | "resource"
                            | "resource_link"
                    ) =>
            {
                false
            }
            Value::String(s) => self.contains(s, matches!(field, "name" | "uri")),
            _ => false,
        }
    }
}

impl Transport {
    fn secrets(&self) -> Secrets {
        let mut secrets = Secrets::default();
        let sensitive = |key: &str| {
            let key = key.to_ascii_lowercase();
            [
                "key",
                "auth",
                "token",
                "secret",
                "pass",
                "cookie",
                "credential",
                "signature",
                "session",
                "access",
                "bearer",
                "private",
            ]
            .iter()
            .any(|s| key.contains(s))
                || key == "sig"
        };
        let vars = match self {
            Transport::Stdio { args, env, .. } => {
                let mut private = false;
                for arg in args {
                    if private {
                        secrets.add(arg, true);
                        private = false;
                    } else if let Some((key, value)) = arg.split_once('=') {
                        secrets.add(value, sensitive(key));
                        if !arg.starts_with('-') {
                            secrets.add(arg, false);
                        }
                    } else if arg.starts_with('-') {
                        private = sensitive(arg);
                    } else {
                        secrets.add(arg, false);
                    }
                }
                env
            }
            Transport::Http { url, headers } => {
                if let Ok(url) = reqwest::Url::parse(url) {
                    for (_, value) in url.query_pairs() {
                        secrets.add(&value, true);
                    }
                    for pair in url.query().unwrap_or_default().split('&') {
                        if let Some((_, value)) = pair.split_once('=') {
                            secrets.add(value, true);
                        }
                    }
                }
                headers
            }
        };
        for (key, value) in vars {
            let private = sensitive(key) || matches!(self, Transport::Http { .. });
            secrets.add(value, private);
            if private {
                if let Some((_, token)) = value.split_once(' ') {
                    secrets.add(token.trim(), true);
                }
            }
        }
        secrets
    }

    pub fn validate_server_name(&self, name: &str) -> Result<()> {
        if self.secrets().contains(name, true) {
            return Err(Error::Sensitive);
        }
        Ok(())
    }
}
impl Client {
    pub async fn connect(name: &str, transport: Transport, timeout: Duration) -> Result<Self> {
        if !identifier(name) || timeout.is_zero() {
            return Err(Error::Config);
        }
        let secrets = transport.secrets();
        if secrets.contains(name, true) {
            return Err(Error::Sensitive);
        }
        let wire = Wire::open(transport)?;
        let mut client = Self {
            server: name.into(),
            session: Arc::new(Mutex::new(Session { wire, seq: 0 })),
            closed: watch::channel(false).0,
            timeout,
            tools: vec![],
            names: BTreeMap::new(),
            capabilities: Value::Null,
            secrets,
        };
        let params = json!({
            "protocolVersion":"2025-11-25",
            "capabilities":{},
            "clientInfo":{"name":"gcode","version":env!("CARGO_PKG_VERSION")}
        });
        let start = client.rpc("initialize", params).await?;
        let version = start["protocolVersion"].as_str().ok_or(Error::Protocol)?;
        if !matches!(
            version,
            "2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05"
        ) || !start["capabilities"].is_object()
        {
            return Err(Error::Protocol);
        }
        client.capabilities = start["capabilities"].clone();
        client
            .session
            .lock()
            .await
            .wire
            .initialized(version, timeout)
            .await?;
        client.refresh_tools().await?;
        Ok(client)
    }
    pub fn name(&self) -> &str {
        &self.server
    }
    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }
    pub fn supports_resources(&self) -> bool {
        self.capabilities["resources"].is_object()
    }
    pub fn for_agent(&self, protocol: gcode_ai::Protocol) -> Result<Self> {
        let mut client = self.clone();
        if self.supports_resources() {
            let text = |name: &str| format!("mcp__{}__{name}", qualify(&self.server));
            for (method, description, parameters) in [
                (
                    "list_resources",
                    "List available resource URIs",
                    json!({"type":"object","properties":{}}),
                ),
                (
                    "read_resource",
                    "Read one resource by URI",
                    json!({"type":"object","properties":{"uri":{"type":"string"}},"required":["uri"]}),
                ),
            ] {
                let name = text(method);
                if client.names.contains_key(&name) {
                    return Err(Error::ToolName);
                }
                client.tools.push(Tool {
                    name,
                    description: description.into(),
                    parameters,
                });
            }
        }
        let limit = if protocol == gcode_ai::Protocol::Chat {
            64
        } else {
            128
        };
        if client.tools.iter().any(|t| t.name.len() > limit) {
            return Err(Error::ToolName);
        }
        Ok(client)
    }
    pub async fn close(&mut self) -> Result<()> {
        self.closed.send_replace(true);
        self.session.lock().await.wire.close(self.timeout).await
    }
    pub fn active(&self) -> bool {
        !*self.closed.borrow()
            && self
                .session
                .try_lock()
                .map(|session| !matches!(session.wire, Wire::Closed))
                .unwrap_or(true)
    }
    async fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        let mut session = self.session.lock().await;
        let mut closed = self.closed.subscribe();
        if *closed.borrow() {
            return Err(Error::Closed);
        }
        session.seq += 1;
        let id = session.seq;
        let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        let result = tokio::select! {
            biased;
            _=closed.changed()=>return Err(Error::Closed),
            value=session.wire.request(msg,id,self.timeout)=>value?,
        };
        if method == "initialize" {
            if let Some(session) = session.wire.session() {
                self.secrets.add(session, true);
            }
        }
        if self.secrets.leaked(&result, "") {
            return Err(Error::Sensitive);
        }
        Ok(result)
    }
    async fn list(&mut self, key: &str) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let mut params = json!({});
        let mut bytes = 0;
        for _ in 0..128 {
            let page = self.rpc(&format!("{key}/list"), params).await?;
            bytes += page.to_string().len();
            let items = page[key].as_array().ok_or(Error::Protocol)?;
            if bytes > 16 * 1024 * 1024 || all.len() + items.len() > 16384 {
                return Err(Error::Limit);
            }
            all.extend(items.iter().cloned());
            if page.get("nextCursor").is_none() {
                return Ok(all);
            }
            let cursor = page["nextCursor"].as_str().ok_or(Error::Protocol)?;
            if cursor.is_empty() || !seen.insert(cursor.to_owned()) {
                return Err(Error::Protocol);
            }
            params = json!({"cursor":cursor});
        }
        Err(Error::Limit)
    }
    pub async fn refresh_tools(&mut self) -> Result<()> {
        if !self.capabilities["tools"].is_object() {
            return Ok(());
        }
        let mut tools = Vec::new();
        let mut names = BTreeMap::new();
        for t in self.list("tools").await? {
            let original = t["name"].as_str().ok_or(Error::Protocol)?;
            let name = format!("mcp__{}__{}", qualify(&self.server), qualify(original));
            if !identifier(original)
                || name.len() > 128
                || names.insert(name.clone(), original.to_owned()).is_some()
            {
                return Err(Error::ToolName);
            }
            if !t["inputSchema"].is_object() {
                return Err(Error::Protocol);
            }
            tools.push(Tool {
                name,
                description: t["description"].as_str().unwrap_or("").to_owned(),
                parameters: t["inputSchema"].clone(),
            });
        }
        self.tools = tools;
        self.names = names;
        Ok(())
    }
    pub async fn call(&mut self, qualified_name: &str, arguments: Value) -> Result<Value> {
        if self.supports_resources()
            && !self.names.contains_key(qualified_name)
            && self.tools.iter().any(|t| t.name == qualified_name)
        {
            let result = if qualified_name.ends_with("__read_resource") {
                self.read_resource(arguments["uri"].as_str().ok_or(Error::Protocol)?)
                    .await?
            } else {
                self.resources().await?
            };
            return Ok(
                json!({"content":[{"type":"text","text":Value::Array(result).to_string()}]}),
            );
        }
        let name = self.names.get(qualified_name).ok_or(Error::UnknownTool)?;
        if !arguments.is_object() {
            return Err(Error::Protocol);
        }
        let result = self
            .rpc("tools/call", json!({"name":name,"arguments":arguments}))
            .await?;
        if !result["content"].is_array() || result.get("isError").is_some_and(|v| !v.is_boolean()) {
            return Err(Error::Protocol);
        }
        Ok(result)
    }
    pub async fn resources(&mut self) -> Result<Vec<Value>> {
        if !self.supports_resources() {
            return Err(Error::Unsupported);
        }
        let resources = self.list("resources").await?;
        for r in &resources {
            validate_uri(&r["uri"])?;
        }
        Ok(resources)
    }
    pub async fn read_resource(&mut self, uri: &str) -> Result<Vec<Value>> {
        if !self.supports_resources() {
            return Err(Error::Unsupported);
        }
        validate_uri(&json!(uri))?;
        let mut result = self.rpc("resources/read", json!({"uri":uri})).await?;
        let items = result["contents"].take();
        let Value::Array(contents) = items else {
            return Err(Error::Protocol);
        };
        if contents.is_empty() || (contents.len() == 1 && contents[0]["uri"] != uri) {
            return Err(Error::Protocol);
        }
        for item in &contents {
            validate_uri(&item["uri"])?;
            if !matches!(
                (item.get("text"), item.get("blob")),
                (Some(Value::String(_)), None) | (None, Some(Value::String(_)))
            ) || item.get("mimeType").is_some_and(|v| !v.is_string())
            {
                return Err(Error::Protocol);
            }
        }
        Ok(contents)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.wire.session().is_none() {
            return;
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let mut wire = std::mem::replace(&mut self.wire, Wire::Closed);
            runtime.spawn(async move {
                let _ = wire.close(Duration::from_secs(2)).await;
            });
        }
    }
}
fn validate_uri(v: &Value) -> Result<()> {
    let uri = v.as_str().ok_or(Error::Protocol)?;
    if uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(Error::Protocol);
    }
    reqwest::Url::parse(uri).map_err(|_| Error::Protocol)?;
    Ok(())
}
