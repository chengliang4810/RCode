use crate::core_host::CoreHost;
use nsh_engine::HostChannel;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

pub type OpenRemoteDesktopHandler = Arc<
    dyn Fn() -> Result<crate::remote_desktop::RemoteDesktopTicket, (String, u16)>
        + Send
        + Sync
        + 'static,
>;
pub type DesktopNotificationHandler = Arc<dyn Fn(Value) -> Result<(), String> + Send + Sync + 'static>;

#[derive(Clone)]
pub struct LocalServerReady {
    pub url: String,
    pub port: u16,
    pub client_token: String,
    pub terminal_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalServerPhase {
    Stopped,
    Starting,
    Ready,
    Error,
}

impl LocalServerPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Error => "error",
        }
    }
}

struct Inner {
    phase: LocalServerPhase,
    ready: Option<LocalServerReady>,
    error: Option<String>,
    shutting_down: bool,
}

static CURRENT: Mutex<Weak<LocalServerManager>> = Mutex::new(Weak::new());

pub struct LocalServerManager {
    inner: Mutex<Inner>,
    startup: tokio::sync::Mutex<()>,
    remote_desktop_handler: OnceLock<OpenRemoteDesktopHandler>,
    remote_desktop_state: Mutex<(bool, bool)>,
    notification_handler: OnceLock<DesktopNotificationHandler>,
    desktop_updater: OnceLock<(HostChannel, Value)>,
}

impl LocalServerManager {
    pub fn new() -> Arc<Self> {
        let manager = Arc::new(Self {
            inner: Mutex::new(Inner {
                phase: LocalServerPhase::Stopped,
                ready: None,
                error: None,
                shutting_down: false,
            }),
            startup: Default::default(),
            remote_desktop_handler: Default::default(),
            remote_desktop_state: Default::default(),
            notification_handler: Default::default(),
            desktop_updater: Default::default(),
        });
        *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(&manager);
        manager
    }

    pub fn current() -> Option<Arc<Self>> {
        CURRENT.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
    }

    pub fn register_desktop_updater(&self, host: &HostChannel, metadata: Value) {
        let _ = self.desktop_updater.set((host.clone(), metadata));
        host.handle("desktop.hostUpdate.reply", |call| {
            call.reject("desktop_update_request_expired");
        });
    }

    pub fn set_open_remote_desktop_handler(&self, handler: OpenRemoteDesktopHandler) {
        let _ = self.remote_desktop_handler.set(handler);
    }

    pub fn open_remote_desktop(
        &self,
    ) -> Result<crate::remote_desktop::RemoteDesktopTicket, (String, u16)> {
        let handler = self
            .remote_desktop_handler
            .get()
            .ok_or_else(|| ("remote_desktop_unavailable".to_owned(), 503))?;
        handler()
    }

    pub fn notify_remote_desktop_state(&self, supported: bool, enabled: bool) {
        *self
            .remote_desktop_state
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = (supported, enabled);
    }

    pub fn remote_desktop_state(&self) -> (bool, bool) {
        *self
            .remote_desktop_state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_notification_handler(&self, handler: DesktopNotificationHandler) {
        let _ = self.notification_handler.set(handler);
    }

    pub fn notify(&self, payload: Value) -> Result<(), String> {
        let handler = self
            .notification_handler
            .get()
            .ok_or_else(|| "notification_unavailable".to_owned())?;
        handler(payload)
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Value {
        let guard = self.inner();
        json!({
            "state": guard.phase.as_str(),
            "url": guard.ready.as_ref().map(|r|r.url.as_str()),
            "port": guard.ready.as_ref().map(|r|r.port),
            "runtimeKind": "rust",
            "nativeEngineMode": "embedded",
            "error": guard.error,
        })
    }

    pub fn ready_info(&self) -> Option<LocalServerReady> {
        self.inner().ready.clone()
    }

    pub async fn ensure_ready(&self, timeout_secs: u64) -> Result<LocalServerReady, String> {
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        let _startup = timeout_at(deadline, self.startup.lock())
            .await
            .map_err(|_| "local_server_timeout".to_owned())?;
        {
            let mut guard = self.inner();
            if guard.shutting_down {
                return Err("local_server_stopped".to_owned());
            }
            if matches!(
                std::env::var("GCODE_NSH_NO_LOCAL_SERVER").as_deref(),
                Ok("1" | "true" | "TRUE" | "yes")
            ) {
                return Err("local_server_disabled".to_owned());
            }
            if guard.ready.is_none() {
                guard.phase = LocalServerPhase::Starting;
                guard.error = None;
            }
        }
        let result = match timeout_at(deadline, CoreHost::local_ready()).await {
            Ok(Ok((url, port, client_token)))
                if !url.is_empty() && port != 0 && !client_token.is_empty() =>
            {
                Ok(LocalServerReady {
                    url,
                    port,
                    client_token,
                    terminal_available: cfg!(any(windows, target_os = "macos")),
                })
            }
            Ok(Ok(_)) => Err("local_server_invalid_endpoint".to_owned()),
            Ok(Err(err)) => Err(format!("local_server_start_failed: {err}")),
            Err(_) => Err("local_server_timeout".to_owned()),
        };
        let mut guard = self.inner();
        if guard.shutting_down {
            return Err("local_server_stopped".to_owned());
        }
        guard.phase = if result.is_ok() {
            LocalServerPhase::Ready
        } else {
            LocalServerPhase::Error
        };
        guard.ready = result.as_ref().ok().cloned();
        guard.error = result.as_ref().err().cloned();
        result
    }

    pub fn shutdown(&self) {
        let mut guard = self.inner();
        guard.shutting_down = true;
        guard.phase = LocalServerPhase::Stopped;
        guard.ready = None;
        guard.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn shutdown_rejects_late_start() {
        let manager = LocalServerManager::new();
        manager.shutdown();
        assert_eq!(
            manager.ensure_ready(1).await.err().as_deref(),
            Some("local_server_stopped")
        );
        assert_eq!(manager.status()["state"], "stopped");
        assert!(manager.ready_info().is_none());
    }
}
