use super::*;
use gcode_ai::native::{self, NativeError};
use gcode_workspace::{native::Routes, Workspace};
use serde_json::Value;
use std::sync::atomic::AtomicBool;

pub struct Desktop {
    pub app: Arc<Application>,
    pub catalog: Arc<gcode_catalog::Catalog>,
}
impl Desktop {
    pub fn open(home: &Path) -> Result<Self> {
        let app = Arc::new(Application::open(home)?);
        let catalog = Arc::new(gcode_catalog::Catalog::open(
            &app.sessions.data_dir().join("cache"),
        )?);
        app.models()?.attach_catalog(catalog.clone());
        Ok(Self { app, catalog })
    }

    pub async fn update_local_provider(
        &self,
        body: &Value,
    ) -> std::result::Result<Value, NativeError> {
        let mut write = self.app.models.write().await;
        native::update_local_provider(&mut write, &self.catalog, body)
    }

    pub async fn models(
        &self,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Option<std::result::Result<Value, NativeError>> {
        let read = self.app.models.read().await;
        if let Some(response) = native::query(&read, &self.catalog, method, path, body).await {
            return Some(response);
        }
        drop(read);
        let mut write = self.app.models.write().await;
        native::mutate(&mut write, &self.catalog, method, path, body)
    }
}

#[derive(Default)]
pub struct ClientFiles {
    projects: Mutex<HashMap<PathBuf, Arc<Routes>>>,
}
impl ClientFiles {
    pub fn handle(
        &self,
        root: &Path,
        method: &str,
        path: &str,
        body: &Value,
        stop: &AtomicBool,
    ) -> Result<Value> {
        let key = root.canonicalize()?;
        let routes = {
            let mut projects = lock(&self.projects)?;
            if let Some(routes) = projects.get(&key) {
                routes.clone()
            } else {
                let routes = Arc::new(Routes::new(Workspace::open(&key)?));
                projects.insert(key, routes.clone());
                routes
            }
        };
        routes.handle(method, path, body, stop)
    }
    pub fn close(&self, root: &Path) -> Result<()> {
        lock(&self.projects)?.remove(&root.canonicalize()?);
        Ok(())
    }
}
