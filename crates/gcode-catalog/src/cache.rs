use crate::{index::Index, Metadata};
use reqwest::{header, StatusCode};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::RwLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;

pub const REFRESH_INTERVAL: Duration = Duration::from_secs(3 * 3600);
const LIMIT: usize = 24 << 20;
const URL: &str = "https://models.dev/api.json";
const SEED: &[u8] = include_bytes!("../data/models-dev.json");

#[derive(Default, Deserialize, Serialize)]
struct State {
    checked: u64,
    etag: Option<String>,
    modified: Option<String>,
}

pub struct Catalog {
    path: PathBuf,
    index: RwLock<Index>,
    state: Mutex<State>,
}

fn read(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data)?;
    Ok((data.len() <= limit).then_some(data))
}

fn save(path: &Path, data: &[u8]) -> io::Result<()> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_extension(format!("{}-{stamp}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Catalog {
    pub fn open(cache_dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(cache_dir)?;
        let path = cache_dir.join("models-dev.json");
        let mut state = read(&cache_dir.join("models-dev-state.json"), 65536)?
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let index = match read(&path, LIMIT)?.and_then(|bytes| Index::parse(&bytes).ok()) {
            Some(index) => index,
            None => {
                let index = Index::parse(SEED)?;
                state = State::default();
                save(
                    &cache_dir.join("models-dev-state.json"),
                    &serde_json::to_vec(&state)?,
                )?;
                save(&path, SEED)?;
                index
            }
        };
        Ok(Self {
            path,
            index: RwLock::new(index),
            state: Mutex::new(state),
        })
    }

    pub fn tool_call(&self, id: &str, base_url: &str) -> Option<bool> {
        self.index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .tool_call(id, base_url)
    }

    pub fn lookup(&self, id: &str, base_url: &str) -> Option<Metadata> {
        self.index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .lookup(id, base_url)
    }

    pub async fn run_refresh_loop(&self, mut report: impl FnMut(io::Result<bool>)) {
        loop {
            let checked = self.state.lock().await.checked;
            let elapsed = now().checked_sub(checked).unwrap_or(u64::MAX);
            let wait = REFRESH_INTERVAL.saturating_sub(Duration::from_secs(elapsed));
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            report(self.refresh_if_due().await);
        }
    }

    pub async fn refresh_if_due(&self) -> io::Result<bool> {
        let mut state = self.state.lock().await;
        let checked = now();
        if checked >= state.checked && checked - state.checked < REFRESH_INTERVAL.as_secs() {
            return Ok(false);
        }
        let state_path = self.path.with_file_name("models-dev-state.json");
        state.checked = checked;
        save(&state_path, &serde_json::to_vec(&*state)?)?;
        let client = gcode_network::client()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(90))
            .user_agent(concat!("gcode-catalog/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(io::Error::other)?;
        let mut request = client.get(URL);
        if let Some(value) = &state.etag {
            request = request.header(header::IF_NONE_MATCH, value);
        }
        if let Some(value) = &state.modified {
            request = request.header(header::IF_MODIFIED_SINCE, value);
        }
        let mut response = request.send().await.map_err(io::Error::other)?;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(false);
        }
        if response.status() != StatusCode::OK {
            return Err(io::Error::other(format!(
                "catalog HTTP {}",
                response.status()
            )));
        }
        let validator = |key| response.headers().get(key)?.to_str().ok().map(String::from);
        let next = State {
            checked,
            etag: validator(header::ETAG),
            modified: validator(header::LAST_MODIFIED),
        };
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(io::Error::other)? {
            if chunk.len() > LIMIT - data.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "catalog response exceeds limit",
                ));
            }
            data.extend_from_slice(&chunk);
        }
        let (data, index) =
            tokio::task::spawn_blocking(move || Index::parse(&data).map(|index| (data, index)))
                .await
                .map_err(io::Error::other)??;
        save(&self.path, &data)?;
        let old = std::mem::replace(
            &mut *self.index.write().unwrap_or_else(|e| e.into_inner()),
            index,
        );
        drop(old);
        *state = next;
        save(&state_path, &serde_json::to_vec(&*state)?)?;
        Ok(true)
    }
}
