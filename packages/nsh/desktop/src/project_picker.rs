use crate::core_host::CoreHost;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::Path,
    time::UNIX_EPOCH,
};

fn identities(data: &Path) -> io::Result<Value> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let file = match File::open(data.join("git-identities.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(json!([])),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut stored: Value = serde_json::from_slice(&bytes)?;
    let profiles = stored["profiles"]
        .as_array_mut()
        .ok_or(io::ErrorKind::InvalidData)?;
    for row in profiles.iter_mut() {
        let fields = row.as_object_mut().ok_or(io::ErrorKind::InvalidData)?;
        fields.retain(|key, _| {
            matches!(
                key.as_str(),
                "id" | "name" | "userName" | "userEmail" | "color" | "icon"
            )
        });
    }
    Ok(stored["profiles"].take())
}

fn normalized(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        s.trim_end_matches('/').to_lowercase()
    } else {
        s.trim_end_matches('/').to_owned()
    }
}
fn recent(home: &Path, settings: &Value) -> io::Result<Value> {
    let mut seen: HashSet<_> = settings["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["path"].as_str())
        .map(|p| normalized(Path::new(p)))
        .collect();
    let mut repositories = Vec::new();
    let mut bases = HashSet::new();
    for dir in [
        "",
        "code",
        "Code",
        "projects",
        "Projects",
        "src",
        "repos",
        "workspace",
        "Developer",
    ] {
        let base = home.join(dir);
        if !bases.insert(normalized(&base)) {
            continue;
        }
        let entries = match fs::read_dir(&base) {
            Ok(entries) => entries,
            Err(e) if dir.is_empty() => return Err(e),
            Err(_) => continue,
        };
        for entry in entries.take(4096).flatten() {
            if repositories.len() >= 200 {
                break;
            }
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.')
                || !entry.file_type().is_ok_and(|ty| ty.is_dir())
            {
                continue;
            }
            let candidate = entry.path();
            if !seen.insert(normalized(&candidate)) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(candidate.join(".git")) else {
                continue;
            };
            if !meta.is_file() && !meta.is_dir() {
                continue;
            }
            let timestamp = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            repositories.push(json!({"path":candidate.to_string_lossy(),"name":name.to_string_lossy(),"lastModified":timestamp}));
        }
        if repositories.len() >= 200 {
            break;
        }
    }
    repositories.sort_by_key(|r| std::cmp::Reverse(r["lastModified"].as_u64()));
    repositories.truncate(50);
    Ok(json!({"repositories":repositories}))
}

pub async fn request(host: &CoreHost, method: &str, route: &str) -> Option<Value> {
    if method != "GET" || !matches!(route, "/api/git/identities" | "/api/fs/recent-repositories") {
        return None;
    }
    let result = {
        let Ok(core) = host.open().await.cloned() else {
            return Some(json!({"status":503,"body":{"code":"CORE_UNAVAILABLE"}}));
        };
        let identities_request = route == "/api/git/identities";
        tokio::task::spawn_blocking(move || {
            if identities_request {
                return identities(core.app.sessions.config_dir());
            }
            let home = std::env::home_dir().ok_or(io::ErrorKind::NotFound)?;
            recent(&home, &core.app.settings("GET", &Value::Null)?)
        })
        .await
        .unwrap_or_else(|error| Err(io::Error::other(error)))
    };
    Some(match result {
        Ok(body) => json!({"status":200,"body":body}),
        Err(error) => {
            json!({"status":if error.kind()==io::ErrorKind::NotConnected{503}else{500},"body":{"code":"PROJECT_PICKER_UNAVAILABLE","message":error.to_string()}})
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovers_only_unregistered_repositories_and_reads_profiles() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::os::random_uuid());
        let found = root.join("projects").join("one");
        let known = root.join("projects").join("two");
        fs::create_dir_all(found.join(".git"))?;
        fs::create_dir_all(known.join(".git"))?;
        let result = recent(&root, &json!({"projects":[{"path":known}]}))?;
        assert_eq!(result["repositories"].as_array().unwrap().len(), 1);
        assert_eq!(result["repositories"][0]["path"], json!(found));
        assert_eq!(identities(&root)?, json!([]));
        let file = root.join("git-identities.json");
        fs::write(&file, b"invalid")?;
        assert!(identities(&root).is_err());
        fs::write(
            file,
            br#"{"profiles":[{"id":"a","name":"example","extra":true}]}"#,
        )?;
        assert_eq!(identities(&root)?, json!([{"id":"a","name":"example"}]));
        fs::remove_dir_all(root)
    }
}
