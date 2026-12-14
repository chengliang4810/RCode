use super::{invalid, lock, projects, read, write, Application, WRITES};
use crate::checked_file::{linked, single_link};
pub use gcode_coding_agent::valid_icon_image;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Result, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const LIMIT: usize = 5 * 1024 * 1024;

pub(super) fn retain_metadata(previous: Option<&Value>, rows: &mut Value) -> Result<()> {
    let existing: std::collections::HashMap<_, _> = previous
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some((
                (item["id"].as_str()?, item["path"].as_str()?),
                item.get("iconImage")?,
            ))
        })
        .collect();
    for item in rows.as_array_mut().ok_or_else(invalid)? {
        let current = existing
            .get(&(
                item["id"].as_str().ok_or_else(invalid)?,
                item["path"].as_str().ok_or_else(invalid)?,
            ))
            .copied();
        let object = item.as_object_mut().ok_or_else(invalid)?;
        if object.remove("iconImage") != Some(Value::Null) {
            if let Some(image) = current {
                object.insert("iconImage".into(), image.clone());
            }
        }
    }
    Ok(())
}

fn directory(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || linked(&meta) {
        return Err(invalid());
    }
    Ok(())
}

fn bytes(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || linked(&meta) || meta.len() > LIMIT as u64 {
        return Err(invalid());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        options.custom_flags(0x20000);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        options.custom_flags(0x100);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || linked(&opened) || !single_link(&file)? {
        return Err(invalid());
    }
    let mut data = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
    if data.is_empty() || data.len() > LIMIT {
        return Err(invalid());
    }
    Ok(data)
}

pub fn discover<T>(project: &Value, parse: impl Fn(&str, Vec<u8>) -> Option<T>) -> Result<T> {
    let dir = Path::new(project["path"].as_str().ok_or_else(invalid)?);
    if !dir.is_absolute()
        || dir.to_string_lossy().starts_with(['\\', '/']) && cfg!(windows)
        || dir.to_string_lossy().starts_with("//")
    {
        return Err(invalid());
    }
    let mut root = PathBuf::new();
    for part in dir.components() {
        if matches!(part, Component::ParentDir) {
            return Err(invalid());
        }
        root.push(part);
        if matches!(part, Component::Normal(_)) {
            directory(&root)?;
        }
    }
    if root.parent().is_none() {
        return Err(invalid());
    }
    for sub in ["", "public", "static", "assets"] {
        let parent = root.join(sub);
        if directory(&parent).is_err() {
            continue;
        }
        for name in [
            "favicon.png",
            "favicon.ico",
            "favicon.svg",
            "apple-touch-icon.png",
            "icon.png",
            "logo.png",
            "logo.svg",
            "logo.jpg",
        ] {
            match bytes(&parent.join(name)) {
                Ok(data) => {
                    if let Some(icon) = parse(name, data) {
                        return Ok(icon);
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidInput) => (),
                Err(e) => return Err(e),
            }
        }
    }
    Err(ErrorKind::NotFound.into())
}

fn version(project: &Value) -> u64 {
    project["iconImage"]["updatedAt"]
        .as_u64()
        .unwrap_or_default()
}

fn blob(dir: &Path, project: &Value) -> Result<PathBuf> {
    let hash = Sha256::digest(serde_json::to_vec(&(
        &project["id"],
        &project["path"],
        version(project),
    ))?);
    let key = u128::from_be_bytes(hash[..16].try_into().map_err(|_| invalid())?);
    Ok(dir.join(format!("project-icon-{key:032x}.bin")))
}

impl Application {
    pub fn icon_project(&self, id: &str) -> Result<Value> {
        self.settings("GET", &Value::Null)?["projects"]
            .as_array()
            .ok_or_else(invalid)?
            .iter()
            .find(|item| item["id"] == id)
            .cloned()
            .ok_or_else(|| ErrorKind::NotFound.into())
    }

    pub fn project_icon(&self, id: &str, expected: Option<u64>) -> Result<(String, Vec<u8>)> {
        let project = self.icon_project(id)?;
        let revision = version(&project);
        if revision == 0 || expected.is_some_and(|v| v != revision) {
            return Err(ErrorKind::NotFound.into());
        }
        let dir = self.home.join(".gcode");
        directory(&dir)?;
        let mime = project["iconImage"]["mime"].as_str().ok_or_else(invalid)?;
        Ok((mime.into(), bytes(&blob(&dir, &project)?)?))
    }

    pub fn set_project_icon(
        &self,
        expected: &Value,
        icon: Option<(&str, &[u8], bool)>,
    ) -> Result<Value> {
        let _guard = lock(&WRITES)?;
        let dir = self.home.join(".gcode");
        directory(&dir)?;
        let path = dir.join("settings.json");
        let mut data = read(&path)?;
        let mut items = projects(data.get("projects").ok_or(ErrorKind::NotFound)?)?;
        let project = items
            .as_array_mut()
            .ok_or_else(invalid)?
            .iter_mut()
            .find(|item| item["id"] == expected["id"])
            .ok_or(ErrorKind::NotFound)?;
        if project["path"] != expected["path"] || project["iconImage"] != expected["iconImage"] {
            return Err(ErrorKind::WouldBlock.into());
        }
        let previous = version(project);
        let old = blob(&dir, project)?;
        let mut created = None;
        if let Some((mime, content, custom)) = icon {
            if content.is_empty()
                || content.len() > LIMIT
                || !matches!(mime, "image/png" | "image/jpeg")
            {
                return Err(invalid());
            }
            let clock = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let next = previous
                .max(
                    data.get("lastProjectIconVersion")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                )
                .checked_add(1)
                .ok_or_else(invalid)?
                .max(clock);
            if next > 9_007_199_254_740_991 {
                return Err(invalid());
            }
            project["iconImage"] =
                json!({"mime":mime,"updatedAt":next,"source":if custom{"custom"}else{"auto"}});
            data.insert("lastProjectIconVersion".into(), json!(next));
            let target = blob(&dir, project)?;
            let mut options = File::options();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&target)?;
            let saved = file.write_all(content).and_then(|()| file.sync_all());
            drop(file);
            if let Err(e) = saved {
                let _ = fs::remove_file(target);
                return Err(e);
            }
            created = Some(target);
        } else {
            let object = project.as_object_mut().ok_or_else(invalid)?;
            object.remove("iconImage");
            object.remove("iconBackground");
        }
        let result = project.clone();
        data.insert("projects".into(), items);
        if let Err(e) = write(&path, &data) {
            if let Some(p) = created {
                let _ = fs::remove_file(p);
            }
            return Err(e);
        }
        if previous > 0 && fs::symlink_metadata(&old).is_ok_and(|m| m.is_file() && !linked(&m)) {
            let _ = fs::remove_file(old);
        }
        Ok(result)
    }
}
