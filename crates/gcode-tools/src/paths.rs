use super::invalid;
use std::{
    io,
    path::{Path, PathBuf},
};

fn file_url(raw: &str) -> io::Result<PathBuf> {
    let (host, path) = raw
        .split_once('/')
        .ok_or_else(|| invalid("missing absolute file path"))?;
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost"))
        || path.starts_with('/')
        || path.contains(['\\', '?', '#', '\0'])
    {
        return Err(invalid("expected a local file URL"));
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut input = path.bytes();
    while let Some(b) = input.next() {
        if b != b'%' {
            decoded.push(b);
            continue;
        }
        let mut digit = || {
            input
                .next()
                .and_then(|n| (n as char).to_digit(16))
                .ok_or_else(|| invalid("invalid file URL escape"))
        };
        let byte = (digit()? * 16 + digit()?) as u8;
        if matches!(byte, 0 | b'/' | b'\\') {
            return Err(invalid("invalid file URL separator"));
        }
        decoded.push(byte);
    }
    let text = String::from_utf8(decoded).map_err(invalid)?;
    #[cfg(windows)]
    {
        if !text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            || text.get(1..3) != Some(":/")
            || text[3..].contains(':')
        {
            return Err(invalid("expected absolute drive path"));
        }
        Ok(PathBuf::from(text))
    }
    #[cfg(not(windows))]
    Ok(Path::new("/").join(text))
}

pub fn resolve(cwd: &Path, path: &str) -> io::Result<PathBuf> {
    if path.is_empty() {
        return Err(invalid("empty path"));
    }
    if let Some(url) = path.strip_prefix("file://") {
        return file_url(url);
    }
    if path == "~" || path.starts_with("~/") {
        return std::env::home_dir()
            .map(|dir| dir.join(path.get(2..).unwrap_or_default()))
            .ok_or_else(|| invalid("home unavailable"));
    }
    Ok(cwd.join(path))
}

pub fn existing(cwd: &Path, path: &str) -> io::Result<PathBuf> {
    let exact = resolve(cwd, path)?;
    let relative = exact.strip_prefix(cwd).unwrap_or(&exact);
    let Some(text) = relative.to_str() else {
        return Ok(exact);
    };
    let plain = text.replace(unicode_space, " ");
    if plain != text {
        match exact.symlink_metadata() {
            Ok(_) => return Ok(exact),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let alternate = cwd.join(plain);
        if alternate.try_exists()? {
            return Ok(alternate);
        }
    }
    Ok(exact)
}

pub fn unicode_space(c: char) -> bool {
    matches!(
        c,
        '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

pub(crate) fn comparison_key(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(path.to_string_lossy().to_lowercase());
    #[cfg(not(windows))]
    path
}

pub fn mutation_key(cwd: &Path, tool: &str, path: &str) -> io::Result<PathBuf> {
    let path = match tool {
        "write" => resolve(cwd, path)?,
        "edit" => existing(cwd, path)?,
        _ => return Err(invalid("not a file mutation")),
    };
    // A new file can still be reached through a symlink to an existing ancestor.
    let mut components = path.components();
    let mut missing = Vec::new();
    let mut key = loop {
        match components.as_path().canonicalize() {
            Ok(real) => break real,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                missing.push(components.next_back().ok_or(error)?);
            }
            Err(error) => return Err(error),
        }
    };
    for part in missing.into_iter().rev() {
        match part {
            std::path::Component::ParentDir => {
                key.pop();
            }
            std::path::Component::Normal(name) => key.push(name),
            _ => {}
        }
    }
    Ok(comparison_key(key))
}
