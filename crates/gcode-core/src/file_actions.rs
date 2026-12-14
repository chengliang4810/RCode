use serde_json::{json, Value};
use std::{
    fs,
    io::{self, ErrorKind, Result},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn entry(value: &Value) -> Result<PathBuf> {
    let path = Path::new(value.as_str().ok_or(ErrorKind::InvalidInput)?);
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    let parent = path
        .parent()
        .ok_or(ErrorKind::InvalidInput)?
        .canonicalize()?;
    Ok(parent.join(name))
}

pub fn rename(body: &Value) -> Result<Value> {
    let from = entry(&body["oldPath"])?;
    let to = entry(&body["newPath"])?;
    if from.parent() != to.parent() {
        return Err(ErrorKind::InvalidInput.into());
    }
    match fs::symlink_metadata(&to) {
        Ok(_) => return Err(ErrorKind::AlreadyExists.into()),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    fs::rename(from, to)?;
    Ok(json!({"success":true}))
}

pub fn remove(data_dir: &Path, body: &Value) -> Result<Value> {
    let source = entry(&body["path"])?;
    fs::symlink_metadata(&source)?;
    let root = data_dir.canonicalize()?;
    if root.starts_with(&source) || source.starts_with(root.join("deleted-files")) {
        return Err(ErrorKind::InvalidInput.into());
    }
    let trash = root.join("deleted-files");
    fs::create_dir_all(&trash)?;
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let destination = trash.join(id.to_string());
    fs::create_dir(&destination)?;
    let receipt = destination.join("original.json");
    fs::write(&receipt, serde_json::to_vec(&body["path"])?)?;
    if let Err(error) = fs::rename(source, destination.join("entry")) {
        let _ = fs::remove_file(receipt);
        let _ = fs::remove_dir(destination);
        return Err(error);
    }
    Ok(json!({"success":true}))
}
