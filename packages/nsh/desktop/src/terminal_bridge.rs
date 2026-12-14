use super::BridgeState;
use crate::{
    local_pty::{Event, Session, Size},
    os::random_uuid,
    store::LOCAL_CONNECTION_ID,
};
use nsh_engine::{HostCall, HostChannel};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

pub(super) type Tabs = HashMap<String, Tab>;

pub(super) struct Tab {
    scope: Value,
    cwd: PathBuf,
    size: Size,
    created: Instant,
    attaching: bool,
    session: Option<Session>,
}

const PREFIX: &str = "local-pty-";

fn size(args: &Value) -> Size {
    Size::new(
        args["cols"].as_u64().unwrap_or(80),
        args["rows"].as_u64().unwrap_or(24),
    )
}

pub(super) fn handle<F, Fut>(
    host: &HostChannel,
    name: &'static str,
    rt: Handle,
    state: &Arc<Mutex<BridgeState>>,
    remote: F,
) where
    F: Fn(HostCall) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let state = Arc::clone(state);
    let channel = host.clone();
    host.handle(name, move |call| {
        let args = call.data();
        let local = args["expectedHost"]["hostID"].as_str() == Some(LOCAL_CONNECTION_ID)
            || args["sessionId"]
                .as_str()
                .is_some_and(|id| id.starts_with(PREFIX));
        if !local {
            rt.spawn(remote(call));
            return;
        }
        if name == "terminal.attach" {
            let state = Arc::clone(&state);
            let channel = channel.clone();
            let args = args.clone();
            rt.spawn_blocking(move || finish(call, attach(state, channel, args)));
        } else {
            // Enqueue local keystrokes in host dispatch order.
            let result = dispatch(
                &mut state.lock().unwrap_or_else(|err| err.into_inner()),
                name,
                args,
            );
            finish(call, result);
        }
    });
}

fn finish(call: HostCall, result: Result<Value, String>) {
    match result {
        Ok(body) => call.resolve(body),
        Err(error) => call.reject(error),
    }
}

fn validate(state: &BridgeState, scope: &Value) -> Result<(), String> {
    if state.store.verify_scope(Some(scope), true)?.id != LOCAL_CONNECTION_ID {
        return Err("host_scope_stale".into());
    }
    Ok(())
}

fn dispatch(state: &mut BridgeState, name: &str, args: &Value) -> Result<Value, String> {
    let scope = &args["expectedHost"];
    let sid = args["sessionId"].as_str().unwrap_or_default();
    if name == "terminal.close" || name == "terminal.forceKill" {
        if !scope.is_null() {
            validate(state, scope)?;
        }
        if let Some(tab) = state.local_terminals.get(sid)
            && !scope.is_null()
            && scope != &tab.scope
        {
            return Err("host_scope_stale".into());
        }
        state.local_terminals.remove(sid);
        return Ok(json!({"closed": true}));
    }
    validate(state, scope)?;
    if name == "terminal.create" {
        state.local_terminals.retain(|_, tab| {
            tab.session.is_some() || tab.created.elapsed() < Duration::from_secs(60)
        });
        if state.local_terminals.len() >= 64 {
            return Err("terminal_limit".into());
        }
        let sid = format!("{PREFIX}{}", random_uuid());
        let cwd = args["cwd"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(".");
        state.local_terminals.insert(
            sid.clone(),
            Tab {
                scope: scope.clone(),
                cwd: PathBuf::from(cwd),
                size: size(args),
                created: Instant::now(),
                attaching: false,
                session: None,
            },
        );
        return Ok(json!({"sessionId":sid}));
    }
    let tab = state
        .local_terminals
        .get_mut(sid)
        .ok_or("terminal_closed")?;
    if &tab.scope != scope {
        return Err("host_scope_stale".into());
    }
    match name {
        "terminal.input" => tab.session.as_ref().ok_or("terminal_closed")?.input(
            args["data"]
                .as_str()
                .ok_or("terminal_invalid_input")?
                .to_owned(),
        )?,
        "terminal.resize" => {
            tab.size = size(args);
            if let Some(session) = &tab.session {
                session.resize(tab.size)?;
            }
        }
        _ => return Err("terminal_unsupported".into()),
    }
    Ok(json!(true))
}

fn attach(
    state: Arc<Mutex<BridgeState>>,
    channel: HostChannel,
    args: Value,
) -> Result<Value, String> {
    let sid = args["sessionId"]
        .as_str()
        .ok_or("missing_session_id")?
        .to_owned();
    let scope = &args["expectedHost"];
    let (cwd, size) = {
        let mut guard = state.lock().unwrap_or_else(|err| err.into_inner());
        validate(&guard, scope)?;
        let tab = guard
            .local_terminals
            .get_mut(&sid)
            .ok_or("terminal_closed")?;
        if &tab.scope != scope {
            return Err("host_scope_stale".into());
        }
        if tab.session.is_some() {
            return Ok(json!(true));
        }
        if tab.attaching {
            return Err("terminal_busy".into());
        }
        tab.attaching = true;
        (tab.cwd.clone(), tab.size)
    };
    let weak = Arc::downgrade(&state);
    let event_sid = sid.clone();
    let event_scope = scope.clone();
    let started = Session::start(&cwd, size, move |event| {
        let Some(state) = weak.upgrade() else { return };
        let payload = {
            let mut guard = state.lock().unwrap_or_else(|err| err.into_inner());
            if !guard.local_terminals.contains_key(&event_sid) {
                return;
            }
            if validate(&guard, &event_scope).is_err() {
                guard.local_terminals.remove(&event_sid);
                return;
            }
            match event {
                Event::Data(data) => json!({"type":"data","data":data}),
                Event::Closed => {
                    guard.local_terminals.remove(&event_sid);
                    json!({"type":"closed"})
                }
            }
        };
        let _ = channel.send("terminal.event", json!({
            "hostID": LOCAL_CONNECTION_ID, "sessionId": event_sid, "expectedHost": event_scope, "event": payload,
        }));
    });
    let mut guard = state.lock().unwrap_or_else(|err| err.into_inner());
    validate(&guard, scope)?;
    let Some(tab) = guard.local_terminals.get_mut(&sid) else {
        return Err("terminal_closed".into());
    };
    tab.attaching = false;
    tab.session = Some(started.map_err(|err| format!("terminal_start_failed: {err}"))?);
    Ok(json!(true))
}
