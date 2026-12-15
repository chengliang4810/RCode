use crate::{
    settings::{Connection, Credential, Error, Model, ModelStore},
    Protocol,
};
use gcode_catalog::Catalog;
use serde_json::{json, Map, Value};

#[derive(Debug, PartialEq, Eq)]
pub struct NativeError {
    pub status: u16,
    pub code: &'static str,
}
type Result<T> = std::result::Result<T, NativeError>;
fn failure(status: u16, code: &'static str) -> NativeError {
    NativeError { status, code }
}
fn invalid() -> NativeError {
    failure(400, "INVALID_MODEL")
}
impl From<Error> for NativeError {
    fn from(e: Error) -> Self {
        match e {
            Error::Invalid | Error::Model(crate::Error::Address | crate::Error::InvalidRequest) => {
                invalid()
            }
            Error::Missing => failure(404, "PROVIDER_NOT_FOUND"),
            Error::Binding => failure(409, "CONNECTION_CHANGED"),
            Error::Model(crate::Error::ModelsDisabled) => failure(400, "MODEL_DISCOVERY_DISABLED"),
            Error::Model(crate::Error::Status(401 | 403)) => failure(502, "MODEL_AUTH_FAILED"),
            Error::Model(crate::Error::Timeout) => failure(504, "MODEL_DISCOVERY_TIMEOUT"),
            Error::Model(_) => failure(502, "MODEL_DISCOVERY_FAILED"),
            Error::Cleanup { saved: true } => failure(500, "CONFIG_SAVED_CLEANUP_FAILED"),
            Error::Cleanup { saved: false } | Error::Vault => {
                failure(500, "CREDENTIAL_STORAGE_FAILED")
            }
            Error::Unavailable => failure(500, "CONFIG_UNAVAILABLE"),
        }
    }
}

fn provider(c: &Connection, catalog: &Catalog, store: &ModelStore) -> Value {
    let models:Map<_,_>=c.models.iter().map(|m|{
 let meta=&m.metadata;
 let budget=m.budget_levels(c,m.effective_limits(catalog,&c.base_url).1);
 let levels=budget.as_ref().unwrap_or(&meta.reasoning_levels);
 let (context,output)=m.visible_limits();
 let limit=json!({"context":context,"output":output});
 let tools=m.tools.or_else(||catalog.tool_call(&m.id,&c.base_url)).unwrap_or(true);
 (m.id.clone(),json!({
 "id":m.id,"providerID":c.id,"name":m.name.as_ref().unwrap_or(&m.id),
 "limit":limit,"variants":levels,
 "capabilities":{"tools":tools,"toolcall":tools,"input":meta.input_types,"output":["text"],"reasoning":!levels.is_empty()},
 "cost":m.pricing(catalog,c)
 }))
 }).collect();
    let (logo, revision) = store.presentation(&c.id).unwrap_or_default();
    json!({"id":c.id,"name":c.name,"logo":logo,"revision":revision,"models":models,"package":c.protocol,"connected":true})
}
fn id(v: &Value) -> Result<&str> {
    let s = v.as_str().ok_or_else(invalid)?;
    if valid(s) {
        Ok(s)
    } else {
        Err(invalid())
    }
}
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 512
        && !s.contains(['#', '\0'])
        && !s.contains(char::is_whitespace)
        && !matches!(s, "__proto__" | "constructor" | "prototype")
}
fn pin(s: &str) -> Result<&str> {
    if !valid(s)
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(invalid());
    }
    Ok(s)
}
fn protocol(p: &Value) -> Result<Protocol> {
    serde_json::from_value(p.clone()).map_err(|_| invalid())
}
fn credential(body: &Value) -> Result<Credential<'_>> {
    match body.get("apiKey") {
        None => Ok(Credential::Clear),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Credential::Clear),
        Some(Value::String(s)) => Ok(Credential::Replace(s.trim())),
        _ => Err(invalid()),
    }
}
fn address(v: &Value) -> Result<String> {
    v.as_str().map(String::from).ok_or_else(invalid)
}
async fn discover(store: &ModelStore, catalog: &Catalog, body: &Value) -> Result<Value> {
    if let Some(model_id) = body.get("catalogModelId") {
        let mid = id(model_id)?;
        let base_url = address(&body["baseURL"])?;
        let model = catalog.lookup(mid, &base_url).map(|meta| {
            json!({
                "id": mid, "context": (meta.context_window > 0).then_some(meta.context_window),
                "output": (meta.max_output > 0).then_some(meta.max_output),
                "vision": meta.input_types.iter().any(|v| v == "image"),
                "tools": catalog.tool_call(mid, &base_url).unwrap_or(true)
            })
        });
        return Ok(json!({"model":model}));
    }
    let saved = if body.get("providerId").is_some() {
        Some(checked_connection(store, body)?)
    } else {
        None
    };
    let c = Connection {
        id: saved.map_or("discovery", |c| c.id.as_str()).into(),
        name: "discovery".into(),
        protocol: protocol(&body["package"])?,
        base_url: address(&body["baseURL"])?,
        models: vec![],
    };
    let key = if saved.is_some() {
        if body.get("apiKey").is_some() {
            return Err(invalid());
        }
        Credential::Keep
    } else {
        credential(body)?
    };
    let models = store.discover(&c, key, catalog).await?;
    let rows: Vec<_> = models
        .iter()
        .filter(|m| valid(&m.id))
        .map(|m| {
            let (context, output) = m.visible_limits();
            json!({
                "id": m.id, "name": m.name.as_ref().unwrap_or(&m.id),
                "context": context, "output": output,
                "vision": m.metadata.input_types.iter().any(|v| v == "image"),
                "tools": m.tools.unwrap_or(true)
            })
        })
        .collect();
    if !models.is_empty() && rows.is_empty() {
        return Err(failure(502, "INVALID_MODEL_LIST"));
    }
    Ok(json!({"models":rows}))
}
fn path_only(path: &str) -> &str {
    path.split_once('?').map_or(path, |(p, _)| p)
}
pub async fn query(
    store: &ModelStore,
    catalog: &Catalog,
    method: &str,
    path: &str,
    body: &Value,
) -> Option<Result<Value>> {
    let value = match (method, path_only(path)) {
        ("GET", "/api/config/catalog/providers") => {
            json!({"schemaVersion":1,"providers":store.connections().map(|c|provider(c,catalog,store)).collect::<Vec<_>>()})
        }
        ("GET", "/api/provider") => {
            json!({"data":store.connections().map(|c|provider(c,catalog,store)).collect::<Vec<_>>()})
        }
        ("GET", "/api/config/providers/sources") => {
            let sources:Map<_,_>=store.connections().map(|c|{
 let has=store.has_key(&c.id);
 (c.id.clone(),json!({"origin":"user","auth":{"exists":has,"type":if has{Some("api")}else{None}},"user":{"exists":true,"path":"models.json"},"files":[{"scope":"user","path":"models.json"}]}))
 }).collect();
            Value::Object(sources)
        }
        ("POST", "/api/config/providers/custom/export") => {
            return Some(export_config(store, catalog, body))
        }
        ("POST", "/api/config/providers/custom/read") => {
            return Some(read_config(store, catalog, body))
        }
        ("POST", "/api/config/providers/custom/models") => {
            return Some(discover(store, catalog, body).await)
        }
        _ => return None,
    };
    Some(Ok(value))
}

fn customize(m: &mut Model, name: Option<&Value>, tools: Option<bool>, vision: bool) -> Result<()> {
    if let Some(value) = name {
        let text = value.as_str().ok_or_else(invalid)?.trim();
        if text.len() > 1024 {
            return Err(invalid());
        }
        m.name = (!text.is_empty()).then(|| text.to_owned());
    }
    m.tools = tools;
    m.metadata.input_types.retain(|s| s != "image");
    if vision {
        m.metadata.input_types.push("image".into())
    }
    Ok(())
}

fn set_limits(
    m: &mut Model,
    limit: &Value,
    catalog: &Catalog,
    base_url: &str,
    creating: bool,
) -> Result<()> {
    if !limit.is_null() && !limit.is_object() {
        return Err(invalid());
    }
    for (key, field) in [
        ("context", &mut m.metadata.context_window),
        ("output", &mut m.metadata.max_output),
    ] {
        let Some(value) = limit.get(key) else {
            continue;
        };
        m.cleared_limits.retain(|k| k != key);
        if value.is_null() {
            m.cleared_limits.push(key.to_owned());
        } else {
            *field = value
                .as_u64()
                .filter(|n| *n > 0 && *n <= 9_007_199_254_740_991)
                .ok_or_else(invalid)?;
        }
    }
    let (context, output) = m.effective_limits(catalog, base_url);
    if m.metadata.max_output > context
        && !m.cleared("output")
        && (!creating || limit.get("output").is_some())
    {
        return Err(invalid());
    }
    m.metadata.context_window = context;
    m.metadata.max_output = output;
    Ok(())
}

fn checked_connection<'a>(store: &'a ModelStore, body: &Value) -> Result<&'a Connection> {
    let pid = pin(id(&body["providerId"])?)?;
    let (_, revision) = store.presentation(pid).ok_or(Error::Missing)?;
    if body["revision"].as_str() != Some(revision) {
        return Err(failure(409, "CONNECTION_CHANGED"));
    }
    store
        .connections()
        .find(|c| c.id == pid)
        .ok_or_else(|| Error::Missing.into())
}

fn export_config(store: &ModelStore, catalog: &Catalog, body: &Value) -> Result<Value> {
    if body["includeKey"] != true {
        return Err(invalid());
    }
    let c = checked_connection(store, body)?;
    let mut data = read_config(store, catalog, body)?;
    data["apiKey"] = json!(store.read_key(c)?);
    Ok(data)
}

fn read_config(store: &ModelStore, catalog: &Catalog, body: &Value) -> Result<Value> {
    let pid = pin(id(&body["providerId"])?)?;
    let c = store
        .connections()
        .find(|c| c.id == pid)
        .ok_or(Error::Missing)?;
    let mut data = provider(c, catalog, store);
    data["baseURL"] = json!(c.base_url);
    data["hasKey"] = json!(store.has_key(pid));
    Ok(data)
}

/// Only the local desktop owner can carry a stored key to another endpoint.
pub fn update_local_provider(
    store: &mut ModelStore,
    catalog: &Catalog,
    body: &Value,
) -> Result<Value> {
    save_config(store, catalog, body, true, true)
}

fn save_config(
    store: &mut ModelStore,
    catalog: &Catalog,
    body: &Value,
    update: bool,
    local_owner: bool,
) -> Result<Value> {
    let pid = pin(id(&body["providerId"])?)?;
    let previous = if update {
        Some(checked_connection(store, body)?)
    } else if store.connections().any(|c| c.id == pid) {
        return Err(failure(409, "PROVIDER_EXISTS"));
    } else {
        None
    };
    let config = &body["config"];
    let name = config["name"].as_str().ok_or_else(invalid)?.trim();
    let mut connection = Connection {
        id: pid.into(),
        name: name.into(),
        protocol: protocol(&config["package"])?,
        base_url: address(&config["settings"]["baseURL"])?,
        models: vec![],
    };
    let logo = match config.get("logo") {
        None => "",
        Some(v) => v.as_str().ok_or_else(invalid)?,
    };
    if !logo.is_empty() && (logo.len() > 64 || pin(logo).is_err()) {
        return Err(invalid());
    }
    let models = config["models"].as_object().ok_or_else(invalid)?;
    for (mid, v) in models {
        if !valid(mid) || !v.is_object() {
            return Err(invalid());
        }
        let original = previous.and_then(|c| c.models.iter().find(|m| m.id == *mid));
        if let Some(m) = original.filter(|_| v == &json!({"preserve":true})) {
            connection.models.push(m.clone());
            continue;
        }
        if v.get("preserve").is_some() {
            return Err(invalid());
        }
        let mut m = original
            .cloned()
            .unwrap_or_else(|| Model::suggest_limits(mid, catalog, &connection, true));
        let caps = &v["capabilities"];
        let tools = match caps.get("tools") {
            None => m.tools,
            Some(t) => Some(t.as_bool().ok_or_else(invalid)?),
        };
        let vision = match caps.get("input") {
            None => m.metadata.input_types.iter().any(|s| s == "image"),
            Some(inputs) => inputs
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .any(|s| s == "image"),
        };
        customize(&mut m, v.get("name"), tools, vision)?;
        set_limits(
            &mut m,
            &v["limit"],
            catalog,
            &connection.base_url,
            original.is_none(),
        )?;
        connection.models.push(m)
    }
    let retained;
    let key = if let Some(old) = previous.filter(|_| body.get("apiKey").is_none()) {
        if local_owner
            && store.has_key(pid)
            && (old.base_url != connection.base_url || old.protocol != connection.protocol)
        {
            retained = store.read_key(old)?;
            Credential::Replace(&retained)
        } else {
            Credential::Keep
        }
    } else {
        credential(body)?
    };
    if let Credential::Replace(secret) = key {
        if logo.contains(secret)
            || pid.contains(secret)
            || connection.name.contains(secret)
            || connection.base_url.contains(secret)
            || connection.models.iter().any(|m| {
                m.id.contains(secret) || m.name.as_ref().is_some_and(|s| s.contains(secret))
            })
        {
            return Err(invalid());
        }
    }
    store.save_config(connection, key, logo.to_owned(), Some(catalog))?;
    Ok(json!({"providerId":pid, "revision":store.presentation(pid).ok_or(Error::Missing)?.1}))
}
fn update_model(store: &mut ModelStore, catalog: &Catalog, body: &Value) -> Result<Value> {
    let pid = pin(id(&body["providerId"])?)?;
    let mid = id(&body["modelId"])?;
    let mut c = checked_connection(store, body)?.clone();
    let m = c
        .models
        .iter_mut()
        .find(|m| m.id == mid)
        .ok_or_else(invalid)?;
    let tools = body
        .get("tools")
        .map(|v| v.as_bool().ok_or_else(invalid))
        .transpose()?
        .or(m.tools);
    let vision = match body.get("vision") {
        Some(v) => v.as_bool().ok_or_else(invalid)?,
        None => m.metadata.input_types.iter().any(|s| s == "image"),
    };
    if let Some(value) = body.get("inputModalities") {
        let inputs = value.as_array().ok_or_else(invalid)?;
        m.metadata.input_types = ["text", "audio", "video", "pdf"]
            .into_iter()
            .filter(|kind| *kind == "text" || inputs.iter().any(|i| i == kind))
            .map(String::from)
            .collect();
    }
    customize(m, body.get("name"), tools, vision)?;
    set_limits(m, body, catalog, &c.base_url, false)?;
    store.save(c, Credential::Keep)?;
    Ok(json!({"providerId":pid,"modelId":mid}))
}
fn remove(store: &mut ModelStore, pid: &str) -> Result<Value> {
    let pid = pin(pid)?;
    let removed = store.connections().any(|c| c.id == pid);
    if removed {
        store.remove(pid)?
    }
    Ok(json!({"success":true,"removed":removed}))
}

fn valid_directory(value: &str) -> bool {
    !value.trim().is_empty()
        && !value.contains(['#', '\0'])
        && value.split('%').skip(1).all(|part| {
            part.get(..2)
                .is_some_and(|hex| hex != "00" && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        })
}

fn valid_removal_scope(path: &str) -> bool {
    let mut config = false;
    let mut directory = false;
    let Some((_, query)) = path.split_once('?') else {
        return false;
    };
    for field in query.split('&') {
        match field.split_once('=') {
            Some(("scope", "config")) if !config => config = true,
            Some(("directory", value)) if !directory && valid_directory(value) => directory = true,
            _ => return false,
        }
    }
    config
}

pub fn mutate(
    store: &mut ModelStore,
    catalog: &Catalog,
    method: &str,
    path: &str,
    body: &Value,
) -> Option<Result<Value>> {
    Some(match (method, path_only(path)) {
        ("POST", "/api/config/providers/custom") => save_config(store, catalog, body, false, false),
        ("PUT", "/api/config/providers/custom") => save_config(store, catalog, body, true, false),
        ("PUT", "/api/config/providers/model") => update_model(store, catalog, body),
        ("DELETE", p) => {
            let pid = p.strip_prefix("/api/config/providers/custom/")?;
            if !body.is_null() || !valid_removal_scope(path) {
                return Some(Err(failure(400, "CONFIG_SCOPE_REQUIRED")));
            }
            remove(store, pid)
        }
        _ => return None,
    })
}
