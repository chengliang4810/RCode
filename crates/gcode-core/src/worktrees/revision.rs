use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Component, Path},
    time::UNIX_EPOCH,
};

const MAX_FILE: u64 = 64 * 1024;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_READS: usize = 128;

fn fingerprint(root: &Path, files: &[Value], hash: &mut Sha256) {
    let mut budget = MAX_BYTES;
    let mut reads = MAX_READS;
    let mut bytes = Vec::new();
    for file in files {
        if matches!(file["working_dir"].as_str(), Some(" " | "D") | None) {
            continue;
        }
        let Some(path) = file["path"].as_str().map(Path::new) else {
            continue;
        };
        if path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            continue;
        }
        let path = root.join(path);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            hash.update(b"missing");
            continue;
        };
        let stamp = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        hash.update(meta.len().to_le_bytes());
        hash.update(stamp.unwrap_or_default().as_nanos().to_le_bytes());
        if !meta.is_file() || meta.len() > budget.min(MAX_FILE) || reads == 0 {
            continue;
        }
        reads -= 1;
        if !path.canonicalize().is_ok_and(|p| p.starts_with(root)) {
            continue;
        }
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        bytes.clear();
        let length = meta.len();
        budget -= length;
        if file.take(length).read_to_end(&mut bytes).is_ok() {
            hash.update(&bytes);
        }
    }
}

pub(super) fn snapshot(dir: &Path, raw: &str, mut result: Value, query: &str) -> Value {
    let mut since = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "mode" if value == "light" => return result,
            "since" => since = Some(value),
            _ => (),
        }
    }
    let mut hash = Sha256::new();
    hash.update(raw.as_bytes());
    if let Some(files) = result["files"].as_array().filter(|files| !files.is_empty()) {
        // Porcelain paths are relative to the repository root even for a nested project.
        if let Some(root) = dir
            .canonicalize()
            .ok()
            .as_deref()
            .and_then(|base| base.ancestors().find(|path| path.join(".git").exists()))
        {
            fingerprint(root, files, &mut hash);
        }
    }
    let mut revision = String::from("full:");
    for byte in hash.finalize() {
        use std::fmt::Write;
        write!(revision, "{byte:02x}").unwrap();
    }
    if since.as_deref() == Some(revision.as_str()) {
        return json!({"unchanged":true,"revision":revision});
    }
    result["revision"] = revision.into();
    result
}
