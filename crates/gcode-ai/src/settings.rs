use crate::{endpoints, Client, Protocol};
use gcode_catalog::{Catalog, Metadata, Pricing};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
#[cfg(windows)]
#[path = "vault_windows.rs"]
mod vault;
#[cfg(target_os = "macos")]
#[path = "vault_macos.rs"]
mod vault;
#[cfg(not(any(windows, target_os = "macos")))]
mod vault {
    use super::*;
    pub(super) fn store(_: &Path, _: &str, _: &[u8]) -> Result<()> {
        Err(Error::Vault)
    }
    pub(super) fn load(_: &Path, _: &str) -> Result<Vec<u8>> {
        Err(Error::Vault)
    }
    pub(super) fn remove(_: &Path, _: &str) -> Result<()> {
        Err(Error::Vault)
    }
}

#[derive(Debug)]
pub enum Error {
    Invalid,
    Missing,
    Unavailable,
    Binding,
    Vault,
    Cleanup { saved: bool },
    Model(crate::Error),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "model settings: {self:?}")
    }
}
impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Unavailable
    }
}
impl From<crate::Error> for Error {
    fn from(e: crate::Error) -> Self {
        Self::Model(e)
    }
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub base_url: String,
    pub models: Vec<Model>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub metadata: Metadata,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub tools: Option<bool>,
    #[serde(default)]
    pub cleared_limits: Vec<String>,
}
#[derive(Clone, Copy)]
pub enum Credential<'a> {
    Keep,
    Replace(&'a str),
    Clear,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(default)]
    logo: String,
    #[serde(default)]
    revision: String,
    connection: Connection,
    credential: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct BoundKey {
    connection: String,
    base_url: String,
    protocol: Protocol,
    key: String,
}
pub struct ModelStore {
    catalog: Option<Arc<Catalog>>,
    root: PathBuf,
    entries: BTreeMap<String, Entry>,
    _lock: File,
}
const LIMIT: u64 = 16 * 1024 * 1024;
pub fn relay_identity(
    root: &Path,
    generate: impl FnOnce() -> io::Result<Vec<u8>>,
) -> io::Result<Vec<u8>> {
    let path = root.join("relay-identity");
    let reference = match fs::read_to_string(&path) {
        Ok(id) if id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()) => id,
        Ok(_) => return Err(io::Error::other("invalid relay identity")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let bytes = generate()?;
            let id = unique();
            let key = format!("relay-{id}");
            vault::store(root, &key, &bytes).map_err(io::Error::other)?;
            if let Err(e) = File::create_new(path).and_then(|mut f| {
                f.write_all(id.as_bytes())?;
                f.sync_all()
            }) {
                let _ = vault::remove(root, &key);
                return Err(e);
            }
            return Ok(bytes);
        }
        Err(e) => return Err(e),
    };
    vault::load(root, &format!("relay-{reference}")).map_err(io::Error::other)
}
pub mod speech_vault {
    use super::*;
    fn reference(id: &str) -> Result<String> {
        if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Invalid);
        }
        Ok(format!("speech-{id}"))
    }
    pub fn store(root: &Path, bytes: &[u8]) -> Result<String> {
        let id = unique();
        vault::store(root, &reference(&id)?, bytes)?;
        Ok(id)
    }
    pub fn load(root: &Path, id: &str) -> Result<Vec<u8>> {
        vault::load(root, &reference(id)?)
    }
    pub fn remove(root: &Path, id: &str) -> Result<()> {
        vault::remove(root, &reference(id)?)
    }
}

pub mod mcp_vault {
    use super::*;
    fn reference(id: &str) -> Result<String> {
        if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Invalid);
        }
        Ok(format!("mcp-{id}"))
    }
    pub fn store(root: &Path, config: &[u8]) -> Result<String> {
        let id = unique();
        vault::store(root, &reference(&id)?, config)?;
        Ok(id)
    }
    pub fn load(root: &Path, id: &str) -> Result<Vec<u8>> {
        vault::load(root, &reference(id)?)
    }
    pub fn remove(root: &Path, id: &str) -> Result<()> {
        vault::remove(root, &reference(id)?)
    }
}
fn unique() -> String {
    format!(
        "{:032x}{:08x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id()
    )
}
fn validate(c: &Connection) -> Result<()> {
    if !c.base_url.is_empty() {
        endpoints(c.protocol, &c.base_url)?;
        let url =
            reqwest::Url::parse(c.base_url.trim_end_matches('#')).map_err(|_| Error::Invalid)?;
        if url.query_pairs().any(|(key, _)| {
            [
                "key",
                "token",
                "signature",
                "auth",
                "secret",
                "password",
                "credential",
            ]
            .iter()
            .any(|word| key.to_ascii_lowercase().contains(word))
        }) {
            return Err(Error::Invalid);
        }
    }
    if c.id.trim().is_empty() || c.name.trim().is_empty() {
        return Err(Error::Invalid);
    }
    let mut ids = HashSet::new();
    for m in &c.models {
        if m.id.trim().is_empty()
            || !ids.insert(&m.id)
            || m.metadata.context_window == 0
            || m.metadata.max_output == 0
            || m.metadata.max_output > u32::MAX.into()
            || m.metadata.reasoning_levels.iter().any(|s| {
                !matches!(
                    s.as_str(),
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
                ) || (c.protocol == Protocol::Anthropic && s == "minimal")
            })
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}
const DEFAULT_CONTEXT: u64 = 200_000;
const DEFAULT_OUTPUT: u64 = 12_800;

impl Model {
    pub(crate) fn effective_limits(&self, catalog: &Catalog, base_url: &str) -> (u64, u64) {
        let mut context = self.metadata.context_window;
        let mut output = self.metadata.max_output;
        if !self.cleared_limits.is_empty() {
            let current = catalog.lookup(&self.id, base_url);
            if self.cleared("context") {
                context = current
                    .as_ref()
                    .map(|m| m.context_window)
                    .filter(|n| *n > 0)
                    .unwrap_or(DEFAULT_CONTEXT);
            }
            if self.cleared("output") {
                output = current
                    .as_ref()
                    .map(|m| m.max_output)
                    .filter(|n| *n > 0)
                    .unwrap_or(DEFAULT_OUTPUT);
            }
        }
        (context, output.min(context))
    }

    pub(crate) fn cleared(&self, key: &str) -> bool {
        self.cleared_limits.iter().any(|k| k == key)
    }

    pub(crate) fn visible_limits(&self) -> (Option<u64>, Option<u64>) {
        (
            (!self.cleared("context")).then_some(self.metadata.context_window),
            (!self.cleared("output")).then_some(self.metadata.max_output),
        )
    }

    pub fn supports_tools(&self) -> bool {
        self.tools.unwrap_or(true)
    }

    pub(crate) fn pricing(&self, catalog: &Catalog, connection: &Connection) -> Option<Pricing> {
        let saved = self.metadata.pricing.as_ref();
        catalog
            .lookup(&self.id, &connection.base_url)
            .and_then(|m| m.pricing)
            .map(|price| price.with_fallback(saved))
            .or_else(|| saved.cloned())
    }

    pub fn reasoning_levels(&self, connection: &Connection) -> Option<Vec<String>> {
        self.budget_levels(connection, self.metadata.max_output)
            .or_else(|| {
                (!self.metadata.reasoning_levels.is_empty())
                    .then(|| self.metadata.reasoning_levels.clone())
            })
    }

    pub(crate) fn budget_levels(
        &self,
        connection: &Connection,
        max_output: u64,
    ) -> Option<Vec<String>> {
        if connection.protocol != Protocol::Anthropic
            || !crate::encode::uses_thinking_budget(&self.id)
        {
            return None;
        }
        if max_output < u64::from(crate::encode::MIN_THINKING_OUTPUT) {
            return Some(Vec::new());
        }
        Some(
            crate::encode::THINKING_BUDGETS
                .iter()
                .map(|(level, _)| (*level).to_owned())
                .collect(),
        )
    }

    pub fn suggest(id: &str, catalog: &Catalog, connection: &Connection) -> Self {
        Self::suggest_limits(id, catalog, connection, false)
    }

    pub(crate) fn suggest_limits(
        id: &str,
        catalog: &Catalog,
        connection: &Connection,
        hide_unknown: bool,
    ) -> Self {
        let mut metadata = catalog
            .lookup(id, &connection.base_url)
            .unwrap_or_else(|| Metadata {
                provider: String::new(),
                context_window: 0,
                max_output: 0,
                input_types: vec!["text".into()],
                reasoning_levels: vec![],
                pricing: None,
            });
        let mut cleared_limits = Vec::new();
        if metadata.context_window == 0 {
            if hide_unknown {
                cleared_limits.push("context".to_owned());
            }
            metadata.context_window = DEFAULT_CONTEXT
        }
        if metadata.max_output == 0 {
            if hide_unknown {
                cleared_limits.push("output".to_owned());
            }
            metadata.max_output = DEFAULT_OUTPUT;
        }
        metadata.max_output = metadata.max_output.min(metadata.context_window);
        if connection.protocol == Protocol::Anthropic {
            metadata.reasoning_levels.retain(|s| s != "minimal")
        }
        let mut model = Self {
            id: id.to_owned(),
            metadata,
            name: None,
            tools: catalog.tool_call(id, &connection.base_url),
            cleared_limits,
        };
        if let Some(levels) = model.budget_levels(connection, model.metadata.max_output) {
            model.metadata.reasoning_levels = levels;
        }
        model
    }
}
impl ModelStore {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("models.lock"))?;
        lock.try_lock().map_err(|_| Error::Unavailable)?;
        let entries: BTreeMap<String, Entry> = match File::open(root.join("models.json")) {
            Ok(file) => {
                if file.metadata()?.len() > LIMIT {
                    return Err(Error::Invalid);
                }
                serde_json::from_reader(file.take(LIMIT)).map_err(|_| Error::Invalid)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        let mut refs = HashSet::new();
        for (id, e) in &entries {
            validate(&e.connection)?;
            if id != &e.connection.id {
                return Err(Error::Invalid);
            }
            if let Some(k) = &e.credential {
                if k.len() != 40 || !k.bytes().all(|c| c.is_ascii_hexdigit()) || !refs.insert(k) {
                    return Err(Error::Invalid);
                }
            }
        }
        Ok(Self {
            catalog: None,
            root,
            entries,
            _lock: lock,
        })
    }
    pub fn connections(&self) -> impl Iterator<Item = &Connection> {
        self.entries.values().map(|e| &e.connection)
    }
    pub fn attach_catalog(&mut self, catalog: Arc<Catalog>) {
        self.catalog = Some(catalog);
    }
    pub fn pricing(&self, connection: &Connection, model: &Model) -> Option<Pricing> {
        match &self.catalog {
            Some(catalog) => model.pricing(catalog, connection),
            None => model.metadata.pricing.clone(),
        }
    }

    pub fn tool_call(&self, connection: &Connection, model: &Model) -> Option<bool> {
        model.tools.or_else(|| {
            self.catalog
                .as_ref()?
                .tool_call(&model.id, &connection.base_url)
        })
    }
    pub fn has_key(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| e.credential.is_some())
    }
    pub(crate) fn read_key(&self, c: &Connection) -> Result<String> {
        let Some(k) = self.entries.get(&c.id).and_then(|e| e.credential.as_ref()) else {
            return Ok(String::new());
        };
        let data = vault::load(&self.root, k)?;
        let bound: BoundKey = serde_json::from_slice(&data).map_err(|_| Error::Vault)?;
        if bound.base_url != c.base_url || bound.connection != c.id || bound.protocol != c.protocol
        {
            return Err(Error::Binding);
        }
        Ok(bound.key)
    }
    fn draft_client(&self, c: &Connection, credential: Credential<'_>) -> Result<Client> {
        validate(c)?;
        let stored;
        let key = match credential {
            Credential::Keep => {
                stored = self.read_key(c)?;
                &stored
            }
            Credential::Replace(key) if !key.is_empty() && key.len() <= 16384 => key,
            Credential::Replace(_) => return Err(Error::Invalid),
            Credential::Clear => "",
        };
        Ok(Client::new(c.protocol, &c.base_url, key)?)
    }
    pub fn client(&self, id: &str) -> Result<Client> {
        let c = &self.entries.get(id).ok_or(Error::Missing)?.connection;
        let mut client = self.draft_client(c, Credential::Keep)?;
        client.connection_id = Some(id.to_owned());
        Ok(client)
    }
    pub fn resolve(&self, id: &str, model: &str) -> Result<(Client, Model)> {
        let c = &self.entries.get(id).ok_or(Error::Missing)?.connection;
        let model = c
            .models
            .iter()
            .find(|m| m.id == model)
            .ok_or(Error::Missing)?;
        let resolved = self.resolved_model(c, model);
        let client = self.client(id)?.with_tool_call(resolved.supports_tools());
        Ok((client, resolved))
    }
    pub fn resolved_model(&self, c: &Connection, model: &Model) -> Model {
        let mut resolved = model.clone();
        if let Some(catalog) = &self.catalog {
            (
                resolved.metadata.context_window,
                resolved.metadata.max_output,
            ) = model.effective_limits(catalog, &c.base_url);
        } else {
            resolved.metadata.max_output = resolved
                .metadata
                .max_output
                .min(resolved.metadata.context_window);
        }
        resolved.metadata.pricing = self.pricing(c, model);
        resolved.tools = self.tool_call(c, model);
        if let Some(levels) = resolved.budget_levels(c, resolved.metadata.max_output) {
            resolved.metadata.reasoning_levels = levels;
        }
        resolved
    }

    pub async fn discover(
        &self,
        c: &Connection,
        credential: Credential<'_>,
        catalog: &Catalog,
    ) -> Result<Vec<Model>> {
        let ids = self.draft_client(c, credential)?.models().await?;
        let stored;
        let key = match credential {
            Credential::Keep => {
                stored = self.read_key(c)?;
                stored.as_str()
            }
            Credential::Replace(key) => key,
            Credential::Clear => "",
        };
        if !key.is_empty() && ids.iter().any(|id| id.contains(key)) {
            return Err(Error::Invalid);
        }
        Ok(ids
            .into_iter()
            .map(|id| {
                c.models
                    .iter()
                    .find(|m| m.id == id)
                    .map(|stored| {
                        let mut model = stored.clone();
                        model.metadata.pricing = stored.pricing(catalog, c);
                        model.tools = stored.tools.or_else(|| catalog.tool_call(&id, &c.base_url));
                        model
                    })
                    .unwrap_or_else(|| Model::suggest_limits(&id, catalog, c, true))
            })
            .collect())
    }
    pub(crate) fn presentation(&self, id: &str) -> Option<(&str, &str)> {
        self.entries
            .get(id)
            .map(|e| (e.logo.as_str(), e.revision.as_str()))
    }

    pub fn save(&mut self, connection: Connection, credential: Credential<'_>) -> Result<()> {
        let logo = self
            .presentation(&connection.id)
            .map_or("", |p| p.0)
            .to_owned();
        self.save_config(connection, credential, logo, None)
    }

    pub(crate) fn save_config(
        &mut self,
        mut connection: Connection,
        credential: Credential<'_>,
        logo: String,
        catalog: Option<&Catalog>,
    ) -> Result<()> {
        if connection.base_url.is_empty() {
            validate(&connection)?;
            if let Credential::Replace(key) = credential {
                if key.is_empty()
                    || key.len() > 16384
                    || reqwest::header::HeaderValue::from_str(key).is_err()
                {
                    return Err(Error::Invalid);
                }
            }
        } else {
            connection.base_url =
                crate::client::normalize(connection.protocol, &connection.base_url)?;
            self.draft_client(&connection, credential)?;
        }
        let id = connection.id.clone();
        if let Some(previous) = self.entries.get(&id).map(|e| &e.connection) {
            if previous.base_url != connection.base_url || previous.protocol != connection.protocol
            {
                if matches!(credential, Credential::Keep) && self.has_key(&id) {
                    return Err(Error::Binding);
                }
                let saved: HashSet<_> = previous
                    .models
                    .iter()
                    .filter(|m| catalog.is_some() || m.metadata.pricing.is_some())
                    .map(|m| m.id.as_str())
                    .collect();
                let catalog = catalog.or(self.catalog.as_deref());
                for model in &mut connection.models {
                    if saved.contains(model.id.as_str()) {
                        model.metadata.pricing = catalog
                            .and_then(|c| c.lookup(&model.id, &connection.base_url))
                            .and_then(|m| m.pricing);
                    }
                }
            }
        }
        let old = self.entries.get(&id).and_then(|e| e.credential.clone());
        let reference = match credential {
            Credential::Keep => old.clone(),
            Credential::Clear => None,
            Credential::Replace(key) => {
                let reference = unique();
                let bytes = serde_json::to_vec(&BoundKey {
                    connection: id.clone(),
                    base_url: connection.base_url.clone(),
                    protocol: connection.protocol,
                    key: key.to_owned(),
                })
                .map_err(|_| Error::Invalid)?;
                vault::store(&self.root, &reference, &bytes)?;
                Some(reference)
            }
        };
        self.commit(
            id,
            Some(Entry {
                logo,
                revision: unique(),
                connection,
                credential: reference,
            }),
            old,
        )
    }
    pub fn remove(&mut self, id: &str) -> Result<()> {
        let old = self
            .entries
            .get(id)
            .ok_or(Error::Missing)?
            .credential
            .clone();
        self.commit(id.to_owned(), None, old)
    }
    fn commit(&mut self, id: String, next: Option<Entry>, old: Option<String>) -> Result<()> {
        let reference = next.as_ref().and_then(|e| e.credential.clone());
        let mut entries = self.entries.clone();
        if let Some(entry) = next {
            entries.insert(id, entry);
        } else {
            entries.remove(&id);
        }
        let saved = write_config(&self.root, &entries);
        let cleanup = if saved.is_ok() {
            self.entries = entries;
            &old
        } else {
            &reference
        };
        if old != reference {
            if let Some(k) = cleanup {
                vault::remove(&self.root, k).map_err(|_| Error::Cleanup {
                    saved: saved.is_ok(),
                })?
            }
        }
        saved
    }
}

fn write_config(root: &Path, entries: &BTreeMap<String, Entry>) -> Result<()> {
    let data = serde_json::to_vec_pretty(entries).map_err(|_| Error::Invalid)?;
    if data.len() as u64 > LIMIT {
        return Err(Error::Invalid);
    }
    let tmp = root.join(format!("models-{}.tmp", unique()));
    let mut file = File::create_new(&tmp)?;
    let written = file.write_all(&data).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = written.and_then(|_| fs::rename(&tmp, root.join("models.json"))) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}
