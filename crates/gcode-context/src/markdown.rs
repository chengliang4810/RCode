use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

pub(crate) const MAX_RESOURCE_BYTES: u64 = 4 * 1024 * 1024;

pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub fn read_text(path: &Path) -> io::Result<String> {
    if !fs::metadata(path)?.is_file() {
        return Err(invalid("resource must be a regular file"));
    }
    read_text_file(fs::File::open(path)?)
}

pub(crate) fn read_text_file(file: fs::File) -> io::Result<String> {
    let mut text = String::new();
    file.take(MAX_RESOURCE_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_RESOURCE_BYTES {
        return Err(invalid("resource exceeds 4 MiB"));
    }
    Ok(text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n"))
}

fn scalar(raw: &str) -> io::Result<String> {
    if raw.starts_with('"') {
        let mut values = serde_json::Deserializer::from_str(raw).into_iter::<String>();
        let value = values
            .next()
            .ok_or_else(|| invalid("empty quoted scalar"))??;
        let rest = raw[values.byte_offset()..].trim_start();
        if !rest.is_empty() && !rest.starts_with('#') {
            return Err(invalid("invalid quoted scalar"));
        }
        return Ok(value);
    }
    if let Some(quoted) = raw.strip_prefix('\'') {
        let mut value = String::new();
        let mut chars = quoted.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch != '\'' {
                value.push(ch);
                continue;
            }
            if chars.next_if_eq(&'\'').is_some() {
                value.push(ch);
                continue;
            }
            let rest: String = chars.collect();
            if !rest.trim().is_empty() && !rest.trim_start().starts_with('#') {
                return Err(invalid("invalid quoted scalar"));
            }
            return Ok(value);
        }
        return Err(invalid("unclosed quoted scalar"));
    }
    if raw.starts_with(['[', '{', '*', '&', '!']) {
        return Err(invalid("expected scalar frontmatter"));
    }
    if raw.starts_with('#') {
        return Ok(String::new());
    }
    Ok(raw.split_once(" #").map_or(raw, |(v, _)| v).trim().into())
}

pub fn read_markdown(path: &Path) -> io::Result<(BTreeMap<String, String>, String)> {
    let text = read_text(path)?;
    let mut fields = BTreeMap::new();
    let Some((header, body)) = text
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
    else {
        return Ok((fields, text));
    };
    let mut lines = header.lines().peekable();
    while let Some(line) = lines.next() {
        if line.is_empty() || line.starts_with(['#', ' ', '\t']) {
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| invalid("invalid frontmatter field"))?;
        let key = key.trim();
        if !matches!(
            key,
            "name"
                | "description"
                | "argument-hint"
                | "disable-model-invocation"
                | "model"
                | "agent"
        ) {
            continue;
        }
        let mut raw = value.trim().to_owned();
        let block = raw.starts_with(['|', '>']);
        let separator = if raw.starts_with('|') { "\n" } else { " " };
        let mut parts = Vec::new();
        while let Some(next) = lines.next_if(|s| s.is_empty() || s.starts_with([' ', '\t'])) {
            parts.push(next.trim());
        }
        let value = if block {
            parts.join(separator).trim().to_owned()
        } else {
            if !parts.is_empty() {
                raw.push(' ');
                raw.push_str(&parts.join(" "));
            }
            scalar(raw.trim())?
        };
        if fields.insert(key.to_owned(), value).is_some() {
            return Err(invalid("duplicate frontmatter field"));
        }
    }
    Ok((fields, body.trim().to_owned()))
}
