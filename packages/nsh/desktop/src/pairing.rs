use crate::os::{random_uuid, write_atomic_private};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

type Response = (u16, Value);

const PREFIX: &str = "/api/client-auth/";

#[derive(Clone, Serialize, Deserialize)]
struct Client {
    tag: Vec<u8>,
    public: Value,
    written: i64,
    #[serde(default)]
    drafts: DraftSnapshot,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DraftSnapshot {
    revision: u64,
    #[serde(rename = "protectedIDs")]
    ids: Vec<String>,
}

#[derive(Clone, Default)]
pub(crate) struct DeviceDrafts(Arc<Mutex<Option<HashSet<String>>>>);

impl DeviceDrafts {
    pub fn load(&self, data: &Path) -> io::Result<()> {
        match fs::read(data.join("paired-devices.json")) {
            Ok(bytes) => self.refresh(&serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                *self
                    .0
                    .lock()
                    .map_err(|_| io::Error::other("draft index unavailable"))? =
                    Some(HashSet::new());
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    fn refresh(&self, registry: &Registry) -> io::Result<()> {
        let ids = registry
            .clients
            .iter()
            .filter(|client| client.public["revokedAt"].is_null())
            .flat_map(|client| client.drafts.ids.iter().cloned())
            .collect();
        *self
            .0
            .lock()
            .map_err(|_| io::Error::other("draft index unavailable"))? = Some(ids);
        Ok(())
    }

    pub fn protects(&self, id: &str) -> bool {
        self.0
            .lock()
            .map_or(true, |ids| ids.as_ref().is_none_or(|ids| ids.contains(id)))
    }
}

struct Session {
    public: Value,
    tag: Vec<u8>,
    expires: i64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Registry {
    id: String,
    clients: Vec<Client>,
}

struct State {
    registry: Registry,
    pending: Vec<Session>,
    devices: HashMap<String, watch::Sender<()>>,
    stopped: bool,
}

impl State {
    fn paired(&self, id: &str, relay: bool) -> bool {
        self.active_client(id, relay).is_some()
    }

    fn active_client(&self, id: &str, relay: bool) -> Option<&Value> {
        if self.stopped || id.is_empty() {
            return None;
        }
        self.registry.clients.iter().map(|c| &c.public).find(|c| {
            c["id"] == id && c["revokedAt"].is_null() && (!relay || c["usesRelay"] == true)
        })
    }
}

#[derive(Clone)]
pub struct DeviceAccess {
    id: String,
    lifecycle: watch::Receiver<()>,
}

impl DeviceAccess {
    pub fn same_device(&self, other: &Self) -> bool {
        self.lifecycle.same_channel(&other.lifecycle)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn valid(&self) -> bool {
        self.lifecycle.has_changed().is_ok()
    }

    pub async fn revoked(&self) {
        let _ = self.lifecycle.clone().changed().await;
    }

    pub async fn while_paired<F: std::future::Future>(&self, work: F) -> Option<F::Output> {
        tokio::select! {
            biased;
            _ = self.revoked() => None,
            value = work => Some(value),
        }
    }
}

pub struct Pairing {
    file: PathBuf,
    id: String,
    label: String,
    state: Mutex<State>,
    drafts: DeviceDrafts,
}

fn secret() -> Result<String, Response> {
    let mut buf = [0; 32];
    SystemRandom::new()
        .fill(&mut buf)
        .map_err(|_| error(500, "random_unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}
fn key(value: &str) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, value.as_bytes())
}
fn tag(value: &str, id: &str) -> Vec<u8> {
    hmac::sign(&key(value), id.as_bytes()).as_ref().to_vec()
}
fn text<'a>(body: &'a Value, name: &str) -> &'a str {
    body[name].as_str().unwrap_or("").trim()
}
fn label(value: &str) -> String {
    value.chars().filter(|v| !v.is_control()).take(80).collect()
}
fn error(status: u16, message: &str) -> Response {
    (status, json!({"error":message}))
}
fn save(file: &Path, registry: &Registry) -> io::Result<()> {
    write_atomic_private(file, &serde_json::to_vec(registry)?).map_err(io::Error::other)
}
fn loopback(s: &str) -> bool {
    s.starts_with("http://127.")
        || s.starts_with("http://localhost:")
        || s.starts_with("http://[::1]")
}

fn direct(origin: &str) -> Value {
    json!({"type":if origin.starts_with("https:"){"tunnel"}else{"lan"},"url":origin,"priority":10})
}

impl Pairing {
    pub fn open(data: &Path) -> io::Result<Self> {
        let file = data.join("paired-devices.json");
        let registry: Registry = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let registry = Registry {
                    id: random_uuid(),
                    clients: Vec::new(),
                };
                save(&file, &registry)?;
                registry
            }
            Err(e) => return Err(e),
        };
        let label = ["COMPUTERNAME", "HOSTNAME"]
            .into_iter()
            .find_map(|k| std::env::var(k).ok())
            .unwrap_or_else(|| "GCode".to_owned());
        Ok(Self {
            file,
            id: registry.id.clone(),
            label,
            drafts: DeviceDrafts::default(),
            state: Mutex::new(State {
                registry,
                pending: vec![],
                devices: HashMap::new(),
                stopped: false,
            }),
        })
    }

    pub fn host_id(&self) -> &str {
        &self.id
    }

    pub fn server_id<'a>(&'a self, relay: Option<&'a Value>) -> &'a str {
        relay
            .and_then(|v| v["serverId"].as_str())
            .unwrap_or_else(|| self.host_id())
    }

    pub fn device_candidates(
        &self,
        device: &str,
        via_relay: bool,
        origins: &[String],
        relay: Option<&Value>,
    ) -> Response {
        let Ok(state) = self.state.lock() else {
            return error(500, "store_unavailable");
        };
        let Some(client) = state.active_client(device, via_relay) else {
            return error(401, "unauthorized");
        };
        self.candidates(origins, relay, Some(client))
    }

    fn candidates(
        &self,
        origins: &[String],
        relay: Option<&Value>,
        client: Option<&Value>,
    ) -> Response {
        let allowed = client.is_none_or(|c| c["usesRelay"] == true);
        let candidates = origins
            .iter()
            .filter(|s| !loopback(s))
            .map(|s| direct(s))
            .chain(relay.filter(|_| allowed).cloned())
            .collect::<Vec<_>>();
        let server_id = self.server_id(relay);
        let mut body = json!({"serverId":server_id,"label":self.label,"candidates":candidates});
        if let Some(client) = client {
            body["client"] =
                json!({"id":client["id"],"pairingId":client["pairingId"],"usesRelay":allowed});
        }
        (200, body)
    }

    pub fn stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.stopped = true;
        state.devices.clear();
    }

    #[cfg(test)]
    pub fn verify(&self, token: &str) -> bool {
        self.verify_transport(token, false)
    }

    #[cfg(test)]
    pub fn verify_transport(&self, token: &str, relay: bool) -> bool {
        self.client_id(token, relay).is_some()
    }

    pub fn is_paired(&self, id: &str, relay: bool) -> bool {
        self.state.lock().is_ok_and(|state| state.paired(id, relay))
    }

    pub fn watch_device(&self, id: &str, relay: bool) -> Option<DeviceAccess> {
        let mut state = self.state.lock().ok()?;
        if !state.paired(id, relay) {
            return None;
        }
        let lifecycle = state
            .devices
            .entry(id.to_owned())
            .or_insert_with(|| watch::channel(()).0);
        Some(DeviceAccess {
            id: id.to_owned(),
            lifecycle: lifecycle.subscribe(),
        })
    }

    pub(crate) fn attach_drafts(&mut self, drafts: DeviceDrafts) -> io::Result<()> {
        drafts.refresh(
            &self
                .state
                .get_mut()
                .map_err(|_| io::Error::other("pairing unavailable"))?
                .registry,
        )?;
        self.drafts = drafts;
        Ok(())
    }

    pub(crate) fn device_drafts(
        &self,
        id: &str,
        relay: bool,
        method: &str,
        body: Value,
    ) -> Response {
        let update = match method {
            "GET" if body.is_null() => None,
            "GET" => return error(400, "invalid_drafts"),
            "PUT" => {
                let Ok(snapshot) = serde_json::from_value::<DraftSnapshot>(body) else {
                    return error(400, "invalid_drafts");
                };
                let mut seen = HashSet::new();
                if snapshot.ids.len() > 4096
                    || snapshot.ids.iter().any(|v| {
                        v.is_empty()
                            || v.trim() != v
                            || v.len() > 256
                            || v.contains(char::is_control)
                            || !seen.insert(v)
                    })
                {
                    return error(400, "invalid_drafts");
                }
                Some(snapshot)
            }
            _ => return error(405, "method_not_allowed"),
        };
        let Ok(_writes) = update
            .as_ref()
            .map(|_| crate::store::DRAFT_WRITES.lock())
            .transpose()
        else {
            return error(500, "drafts_unavailable");
        };
        let Ok(mut state) = self.state.lock() else {
            return error(500, "store_unavailable");
        };
        if !state.paired(id, relay) {
            return (401, json!({"code":"unauthorized"}));
        }
        let Some(index) = state
            .registry
            .clients
            .iter()
            .position(|c| c.public["id"] == id)
        else {
            return error(401, "unauthorized");
        };
        let current = &state.registry.clients[index].drafts;
        let Some(mut snapshot) = update else {
            return (200, json!(current));
        };
        if snapshot.revision != current.revision {
            return error(409, "drafts_changed");
        }
        if snapshot.revision >= 9_007_199_254_740_991 {
            return error(500, "revision_exhausted");
        }
        snapshot.revision += 1;
        let mut next = state.registry.clone();
        next.clients[index].drafts = snapshot;
        if save(&self.file, &next).is_err() {
            return error(500, "save_failed");
        }
        state.registry = next;
        if self.drafts.refresh(&state.registry).is_err() {
            return error(500, "drafts_unavailable");
        }
        (200, json!(state.registry.clients[index].drafts))
    }

    pub fn client_id(&self, token: &str, relay: bool) -> Option<String> {
        if token.len() != 56 || !token.starts_with("gcode_client_") {
            return None;
        }
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        let key = key(token);
        let client = state.registry.clients.iter_mut().find(|c| {
            c.public["revokedAt"].is_null()
                && (!relay || c.public["usesRelay"] == true)
                && hmac::verify(&key, text(&c.public, "id").as_bytes(), &c.tag).is_ok()
        })?;
        let id = client.public["id"].as_str()?.to_owned();
        let now = Utc::now();
        client.public["lastUsedAt"] = json!(now.to_rfc3339());
        client.public["lastTransport"] = json!(if relay { "relay" } else { "direct" });
        if now.timestamp().saturating_sub(client.written) >= 60 {
            client.written = now.timestamp();
            if save(&self.file, &state.registry).is_err() {
                log::warn!("设备最近使用时间保存失败");
            }
        }
        Some(id)
    }

    #[cfg(test)]
    pub fn route(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        origins: &[String],
    ) -> Option<Response> {
        self.route_with_relay(method, path, body, origins, None)
    }

    pub fn route_with_relay(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        origins: &[String],
        relay: Option<&Value>,
    ) -> Option<Response> {
        let path = path.split('?').next()?.strip_prefix(PREFIX)?;
        let Ok(_writes) = (method == "DELETE" && path.starts_with("clients/"))
            .then(|| crate::store::DRAFT_WRITES.lock())
            .transpose()
        else {
            return Some(error(500, "drafts_unavailable"));
        };
        let Ok(mut state) = self.state.lock() else {
            return Some(error(500, "store_unavailable"));
        };
        let now = Utc::now();
        state.pending.retain(|s| s.expires > now.timestamp_millis());
        if (method, path) == ("GET", "connection/candidates") {
            return Some(self.candidates(origins, relay, None));
        }
        let (local, lan): (Vec<_>, Vec<_>) = origins.iter().partition(|s| loopback(s));
        let result = match (method, path) {
            ("GET", "pairing/transports") => (
                200,
                json!({"serverName":self.label,"local":local.first(),"lan":lan.first(),"relayAvailable":relay.is_some(),"relayUrl":relay.map(|v|&v["relayUrl"]),"relayUrlLocked":relay.is_some()}),
            ),
            ("GET", "pairing/sessions") => (
                200,
                json!({"pending":state.pending.iter().map(|s|&s.public).collect::<Vec<_>>()}),
            ),
            ("POST", "pairing/sessions") => {
                let mut candidates = vec![];
                if body["includeDirect"] != false {
                    let requested = text(body, "serverUrl");
                    let endpoint = if requested.is_empty() {
                        lan.first().or(local.first()).copied()
                    } else {
                        origins.iter().find(|s| s.as_str() == requested)
                    };
                    if let Some(origin) = endpoint {
                        candidates.push(direct(origin));
                        if lan.contains(&origin) {
                            candidates.extend(
                                lan.iter()
                                    .filter(|&&url| url != origin)
                                    .take(3)
                                    .map(|url| direct(url)),
                            );
                        }
                    }
                }
                let server_id = self.server_id(relay);
                let relay = relay.filter(|_| body["includeRelay"] == true);
                candidates.extend(relay.cloned());
                if candidates.is_empty() {
                    return Some(error(400, "no_available_transport"));
                }
                let allowed = body["allowedClientKinds"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .filter(|k| matches!(*k, "mobile" | "desktop"))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_else(|| vec!["mobile", "desktop"]);
                if allowed.is_empty() {
                    return Some(error(400, "invalid_client_kind"));
                }
                let id = format!("pair_{}", random_uuid());
                let secret = match secret() {
                    Ok(v) => v,
                    Err(e) => return Some(e),
                };
                let expires = now + Duration::minutes(10);
                let stamp = random_uuid().to_ascii_uppercase();
                let fingerprint = format!("{}-{}", &stamp[..4], &stamp[4..8]);
                let mut public = json!({"id":id,"label":label(text(body,"label")),"createdAt":now.to_rfc3339(),"expiresAt":expires.to_rfc3339(),"allowedClientKinds":allowed,"usesRelay":relay.is_some(),"fingerprint":fingerprint});
                state.pending.push(Session {
                    public: public.clone(),
                    tag: tag(&secret, &id),
                    expires: expires.timestamp_millis(),
                });
                public["secret"] = json!(secret);
                (
                    201,
                    json!({"pairing":public,"server":{"serverId":server_id,"label":self.label,"candidates":candidates}}),
                )
            }
            ("POST", "pairing/redeem") => self.redeem(&mut state, body, false),
            ("DELETE", p) if p.starts_with("pairing/sessions/") => {
                let id = &p["pairing/sessions/".len()..];
                let old = state.pending.len();
                state.pending.retain(|s| s.public["id"] != id);
                if state.pending.len() == old {
                    error(404, "not_found")
                } else {
                    (200, json!({"cancelled":true}))
                }
            }
            ("GET", "clients") => (
                200,
                json!({"clients":state.registry.clients.iter().map(|c|&c.public).collect::<Vec<_>>(),"currentClientId":null}),
            ),
            ("PATCH" | "DELETE", _)
                if (method == "DELETE" && path == "clients") || path.starts_with("clients/") =>
            {
                let mut next = state.registry.clone();
                let response = if path == "clients" {
                    let old = next.clients.len();
                    next.clients.retain(|c| c.public["revokedAt"].is_null());
                    json!({"removed":old-next.clients.len()})
                } else {
                    let id = &path["clients/".len()..];
                    let Some(client) = next.clients.iter_mut().find(|c| c.public["id"] == id)
                    else {
                        return Some(error(404, "not_found"));
                    };
                    if method == "DELETE" {
                        client.public["revokedAt"] = json!(now.to_rfc3339());
                        client.tag.clear();
                        client.drafts = DraftSnapshot::default();
                        json!({"revoked":true})
                    } else {
                        let name = label(text(body, "label"));
                        if name.is_empty() {
                            return Some(error(400, "invalid_label"));
                        }
                        client.public["label"] = json!(name);
                        json!({"client":client.public})
                    }
                };
                if save(&self.file, &next).is_err() {
                    return Some(error(500, "save_failed"));
                }
                state.registry = next;
                if method == "DELETE"
                    && let Some(id) = path.strip_prefix("clients/")
                {
                    state.devices.remove(id);
                    if self.drafts.refresh(&state.registry).is_err() {
                        return Some(error(500, "drafts_unavailable"));
                    }
                }
                (200, response)
            }
            _ => return None,
        };
        Some(result)
    }

    pub fn redeem_relay(&self, body: &Value) -> Response {
        let Ok(mut state) = self.state.lock() else {
            return error(500, "store_unavailable");
        };
        self.redeem(&mut state, body, true)
    }
    fn redeem(&self, state: &mut State, body: &Value, relay: bool) -> Response {
        let id = text(body, "pairingId");
        let kind = text(body, "clientKind");
        let Some(index) = state.pending.iter().position(|s| s.public["id"] == id) else {
            return error(410, "pairing_expired");
        };
        let session = &state.pending[index];
        if session.expires <= Utc::now().timestamp_millis() {
            return error(410, "pairing_expired");
        }
        if relay && session.public["usesRelay"] != true {
            return error(403, "invalid_pairing");
        }
        if !session.public["allowedClientKinds"]
            .as_array()
            .is_some_and(|kinds| kinds.iter().any(|k| k == kind))
            || hmac::verify(&key(text(body, "secret")), id.as_bytes(), &session.tag).is_err()
        {
            return error(403, "invalid_pairing");
        }
        let token = match secret() {
            Ok(v) => format!("gcode_client_{v}"),
            Err(e) => return e,
        };
        let now = Utc::now();
        let client_id = random_uuid();
        let name = label(text(body, "clientLabel"));
        let public = json!({"id":client_id,"label":if name.is_empty(){kind}else{&name},"devicePlatform":label(text(body,"devicePlatform")),"clientKind":kind,"pairingId":id,"usesRelay":session.public["usesRelay"],"createdAt":now.to_rfc3339(),"lastUsedAt":now.to_rfc3339(),"authMethod":"pairing"});
        let mut next = state.registry.clone();
        next.clients.push(Client {
            tag: tag(&token, &client_id),
            public: public.clone(),
            written: now.timestamp(),
            drafts: DraftSnapshot::default(),
        });
        if save(&self.file, &next).is_err() {
            return error(500, "save_failed");
        }
        state.registry = next;
        let session = state.pending.remove(index);
        (
            200,
            json!({"clientToken":token,"client":public,"server":{"hostId":self.host_id(),"label":self.label,"fingerprint":session.public["fingerprint"]}}),
        )
    }
}
#[cfg(test)]
impl Pairing {
    pub fn pair_test_device(&self, relay: bool) -> DeviceAccess {
        let candidate = json!({"relayUrl":"wss://relay.example.invalid/ws","serverId":self.server_id(None),"type":"relay"});
        let (status, created) = self.route_with_relay(
            "POST",
            "/api/client-auth/pairing/sessions",
            &json!({"includeRelay":relay,"includeDirect":!relay,"allowedClientKinds":["mobile"]}),
            &["http://127.0.0.1:8888".to_owned()],
            relay.then_some(&candidate),
        ).unwrap();
        assert_eq!(status, 201);
        let request = json!({"pairingId":created["pairing"]["id"],"clientKind":"mobile","secret":created["pairing"]["secret"]});
        let (status, redeemed) = if relay {
            self.redeem_relay(&request)
        } else {
            self.route("POST", "/api/client-auth/pairing/redeem", &request, &[])
                .unwrap()
        };
        assert_eq!(status, 200);
        let id = self
            .client_id(text(&redeemed, "clientToken"), relay)
            .unwrap();
        self.watch_device(&id, relay).unwrap()
    }

    pub fn revoke_test_device(&self, device: &DeviceAccess) {
        let path = format!("/api/client-auth/clients/{}", device.id());
        assert_eq!(
            self.route("DELETE", &path, &Value::Null, &[]).unwrap().0,
            200
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn device_revocation_wakes_both_transports_without_revoking_other_clients() {
        let root = std::env::temp_dir().join(random_uuid());
        let store = Pairing::open(&root).unwrap();
        let relay = store.pair_test_device(true);
        let direct = store.watch_device(relay.id(), false).unwrap();
        let other = store.pair_test_device(false);
        assert!(store.watch_device(other.id(), true).is_none());
        let updated = store.device_drafts(
            relay.id(),
            true,
            "PUT",
            json!({"revision":0,"protectedIDs":["session"]}),
        );
        assert_eq!(
            updated,
            (200, json!({"revision":1,"protectedIDs":["session"]}))
        );
        assert_eq!(
            store.device_drafts(direct.id(), false, "GET", Value::Null),
            updated
        );
        assert_eq!(
            store.device_drafts(other.id(), true, "GET", Value::Null).0,
            401
        );
        let pending =
            tokio::spawn(async move { direct.while_paired(std::future::pending::<()>()).await });
        tokio::task::yield_now().await;
        assert!(!pending.is_finished());
        store.revoke_test_device(&relay);
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(1), pending)
                .await
                .unwrap()
                .unwrap()
                .is_none()
        );
        assert!(!relay.valid());
        assert!(relay.while_paired(std::future::ready(())).await.is_none());
        assert!(store.watch_device(relay.id(), true).is_none());
        assert!(store.watch_device(relay.id(), false).is_none());
        assert!(other.valid());
        assert_eq!(other.while_paired(std::future::ready(42)).await, Some(42));
        drop(store);
        assert!(!other.valid());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn redeem_once_restart_revoke_and_purge() {
        let root = std::env::temp_dir().join(random_uuid());
        let store = Pairing::open(&root).unwrap();
        let id = store.server_id(None).to_owned();
        let origins = [
            "http://127.0.0.1:8888".to_owned(),
            "http://192.168.1.2:8888".to_owned(),
            "http://10.0.0.2:8888".to_owned(),
        ];
        let route = |method: &str, path: &str, body: &Value| {
            store.route(method, path, body, &origins).unwrap()
        };
        let sessions = "/api/client-auth/pairing/sessions";
        let redeem = "/api/client-auth/pairing/redeem";
        let clients = "/api/client-auth/clients";
        let created = route("POST", sessions, &json!({"allowedClientKinds":["mobile"]})).1;
        assert_eq!(created["server"]["serverId"], id);
        assert_eq!(created["server"]["candidates"][0]["url"], origins[1]);
        assert_eq!(created["server"]["candidates"][1]["url"], origins[2]);
        let local = route("POST", sessions, &json!({"serverUrl": origins[0]})).1;
        assert_eq!(local["server"]["candidates"], json!([direct(&origins[0])]));
        let preferred = route("POST", sessions, &json!({"serverUrl": origins[2]})).1;
        assert_eq!(
            preferred["server"]["candidates"],
            json!([direct(&origins[2]), direct(&origins[1])])
        );
        let pairing = &created["pairing"];
        assert!(
            route("GET", sessions, &Value::Null).1["pending"][0]
                .get("secret")
                .is_none()
        );
        let mut request =
            json!({"pairingId":pairing["id"],"secret":pairing["secret"],"clientKind":"desktop"});
        assert_eq!(route("POST", redeem, &request).0, 403);
        request["clientKind"] = json!("mobile");
        assert_eq!(store.redeem_relay(&request).0, 403);
        let mut responses = std::thread::scope(|scope| {
            let task = scope.spawn(|| route("POST", redeem, &request));
            [route("POST", redeem, &request), task.join().unwrap()]
        });
        responses.sort_by_key(|r| r.0);
        assert_eq!(responses.each_ref().map(|r| r.0), [200, 410]);
        assert_eq!(responses[0].1["server"]["hostId"], id);
        let token = text(&responses[0].1, "clientToken");
        assert!(store.verify(token));
        assert!(!store.verify_transport(token, true));
        let paired = store.client_id(token, false).unwrap();
        assert!(store.is_paired(&paired, false));
        assert!(!store.is_paired(&paired, true));
        let disk = fs::read_to_string(&store.file).unwrap();
        assert!(!disk.contains(token));
        assert!(!disk.contains(text(pairing, "secret")));
        let device = format!("{clients}/{}", text(&responses[0].1["client"], "id"));
        assert_eq!(route("PATCH", &device, &json!({"label":"phone"})).0, 200);
        drop(store);
        let store = Pairing::open(&root).unwrap();
        assert_eq!(store.server_id(None), id);
        assert_eq!(store.host_id(), id);
        assert!(store.verify(token));
        let route =
            |method: &str, path: &str| store.route(method, path, &Value::Null, &origins).unwrap();
        assert_eq!(route("GET", clients).1["clients"][0]["label"], "phone");
        assert_eq!(route("DELETE", &device).0, 200);
        assert!(!store.verify(token));
        assert!(!store.is_paired(&paired, false));
        assert_eq!(route("DELETE", clients).1["removed"], 1);
        assert!(!Pairing::open(&root).unwrap().verify(token));
        let candidate = json!({"relayUrl":"wss://relay.example.invalid/ws","serverId":random_uuid(),"type":"relay"});
        for include in [false, true] {
            let (status, created) = store
                .route_with_relay(
                    "POST",
                    sessions,
                    &json!({"includeDirect":true,"includeRelay":include}),
                    &origins,
                    Some(&candidate),
                )
                .unwrap();
            assert_eq!(status, 201);
            assert_eq!(created["server"]["serverId"], candidate["serverId"]);
            assert_eq!(created["pairing"]["usesRelay"], include);
            let endpoints = created["server"]["candidates"].as_array().unwrap();
            assert_eq!(endpoints.contains(&candidate), include);
            assert_eq!(endpoints[0], direct(&origins[1]));
        }
        let (status, created) = store
            .route_with_relay(
                "POST",
                sessions,
                &json!({"includeRelay":true,"includeDirect":false}),
                &origins,
                Some(&candidate),
            )
            .unwrap();
        assert_eq!(status, 201);
        assert_eq!(created["server"]["candidates"], json!([candidate]));
        assert_eq!(created["server"]["serverId"], candidate["serverId"]);
        let redeemed=store.redeem_relay(&json!({"pairingId":created["pairing"]["id"],"clientKind":"mobile","secret":created["pairing"]["secret"]}));
        assert_eq!(redeemed.0, 200);
        assert_eq!(redeemed.1["server"]["hostId"], id);
        assert_ne!(redeemed.1["server"]["hostId"], candidate["serverId"]);
        assert!(store.verify_transport(text(&redeemed.1, "clientToken"), true));
        drop(store);
        let restarted = Pairing::open(&root).unwrap();
        assert_eq!(restarted.host_id(), id);
        assert_eq!(restarted.server_id(None), id);
        assert!(restarted.verify(text(&redeemed.1, "clientToken")));
        let moved = ["http://127.0.0.1:9988".to_owned()];
        let (status, created) = restarted
            .route("POST", sessions, &json!({"includeRelay":false}), &moved)
            .unwrap();
        assert_eq!(status, 201);
        assert_eq!(created["server"]["candidates"][0]["url"], moved[0]);
        assert_eq!(created["server"]["serverId"], id);
        let request = json!({
            "pairingId":created["pairing"]["id"],
            "clientKind":"mobile",
            "secret":created["pairing"]["secret"]
        });
        let (status, paired) = restarted.route("POST", redeem, &request, &moved).unwrap();
        assert_eq!(status, 200);
        assert_eq!(paired["server"]["hostId"], id);
        fs::remove_dir_all(root).unwrap();
    }
}
