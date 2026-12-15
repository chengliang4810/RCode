use super::{key, Repository, SessionSummary};
use crate::{invalid, projection::millis, Body, Session};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    io::{self, Result},
    path::{Path, PathBuf},
    time::SystemTime,
};

type Stamp = Vec<(PathBuf, u64, SystemTime)>;
const MEMORY_LIMIT: usize = 32 * 1024 * 1024;

struct Document {
    id: String,
    created: i64,
    role: &'static str,
    text: String,
    folded: Option<String>,
}

struct Transcript {
    stamp: Stamp,
    documents: Vec<Document>,
    cache_bytes: Option<usize>,
}

impl Transcript {
    fn load(row: &SessionSummary, stamp: Stamp, needle: &str, limit: usize) -> Result<Self> {
        let mut paths: Vec<_> = stamp.iter().map(|(p, _, _)| p.clone()).collect();
        paths.sort_by_key(|p| key(p).map(|(_, n)| n));
        if stamp.iter().map(|(_, len, _)| len).sum::<u64>() > MEMORY_LIMIT as u64 / 2 {
            return crate::paging::Index::scan(paths, |session, reader| {
                if session.header().id != row.id || session.header().cwd != row.cwd {
                    return Err(invalid("session identity changed"));
                }
                let mut candidates = Vec::new();
                for entry in session.branch() {
                    let Body::Message { message } = &entry.body else {
                        continue;
                    };
                    let role = match message["role"].as_str() {
                        Some("user") => "user",
                        Some("assistant") => "assistant",
                        _ => continue,
                    };
                    candidates.push((millis(&entry.timestamp)?, entry, role));
                }
                candidates.sort_by_key(|(created, _, _)| *created);
                let mut documents = Vec::new();
                for batch in candidates.rchunks(128) {
                    let mut matches = Vec::new();
                    for &(created, entry, role) in batch {
                        let Body::Message { message } = reader.load(entry)?.body else {
                            return Err(invalid("invalid search message"));
                        };
                        let text = super::message_text(&message);
                        let Some(offset) = text.to_lowercase().find(needle) else {
                            continue;
                        };
                        matches.push(Document {
                            id: entry.id.clone(),
                            created,
                            role,
                            text: snippet(&text, offset),
                            folded: None,
                        });
                    }
                    documents.extend(matches.into_iter().rev().take(limit - documents.len()));
                    if documents.len() == limit {
                        break;
                    }
                }
                documents.reverse();
                Ok(Self {
                    stamp,
                    documents,
                    cache_bytes: None,
                })
            });
        }
        let session = Session::open_parts(&paths, false)?;
        if session.header().id != row.id || session.header().cwd != row.cwd {
            return Err(invalid("session identity changed"));
        }
        let mut documents = Vec::new();
        let mut bytes = 0;
        for entry in session.branch() {
            let Body::Message { message } = &entry.body else {
                continue;
            };
            let role = match message["role"].as_str() {
                Some("user") => "user",
                Some("assistant") => "assistant",
                _ => continue,
            };
            let text = super::message_text(message).into_owned();
            if text.trim().is_empty() {
                continue;
            }
            let folded = text.to_lowercase();
            bytes += size_of::<Document>() + entry.id.len() + text.capacity() + folded.capacity();
            documents.push(Document {
                id: entry.id.clone(),
                created: millis(&entry.timestamp)?,
                role,
                text,
                folded: Some(folded),
            });
        }
        Ok(Self {
            stamp,
            documents,
            cache_bytes: Some(bytes),
        })
    }
}

#[derive(Default)]
pub(super) struct Documents {
    entries: HashMap<String, Transcript>,
}

impl Documents {
    pub(super) fn forget(&mut self, id: &str) {
        self.entries.remove(id);
    }
}

fn snippet(text: &str, folded_offset: usize) -> String {
    let mut remaining = folded_offset;
    let mut center = 0;
    for (i, ch) in text.char_indices() {
        center = i;
        let width: usize = ch.to_lowercase().map(char::len_utf8).sum();
        if remaining < width {
            break;
        }
        remaining -= width;
    }
    let start = text[..center]
        .char_indices()
        .rev()
        .nth(47)
        .map_or(0, |(i, _)| i);
    let end = text[start..]
        .char_indices()
        .nth(192)
        .map_or(text.len(), |(i, _)| start + i);
    let mut value = String::new();
    if start > 0 {
        value.push('…');
    }
    value.push_str(&text[start..end]);
    if end < text.len() {
        value.push('…');
    }
    value
}

fn visible(row: &SessionSummary) -> bool {
    if row.name == "smartfetch-secondary"
        || ["[Scheduled]", "[Assistant]", "[gcode-llm]"]
            .iter()
            .any(|s| row.name.starts_with(s))
    {
        return false;
    }
    let meta = &row.metadata["gcode"];
    let has = |kind: &str, field: &str| meta[kind][field].as_str().is_some_and(|s| !s.is_empty());
    if has("worker", "parentSessionID") {
        return false;
    }
    meta["assigned"]["from"] == "contact"
        || !(has("assistant", "assistantID")
            || has("scheduledTask", "taskID")
            || has("smallModel", "purpose")
            || has("llm", "purpose"))
}

impl Repository {
    pub(crate) fn search_titles(
        &self,
        directory: Option<&Path>,
        archived: Option<bool>,
        needle: &str,
        range: std::ops::Range<usize>,
        parent: Option<&str>,
    ) -> Result<super::Page> {
        let mut page = self.list_by_parent(directory, archived, "", 0..usize::MAX, parent)?;
        let needle = needle.trim().to_lowercase();
        page.items.retain(|row| {
            (parent != Some("null") || visible(row)) && row.name.to_lowercase().contains(&needle)
        });
        page.total = page.items.len();
        page.items = page
            .items
            .into_iter()
            .skip(range.start)
            .take(range.len())
            .collect();
        Ok(page)
    }

    pub(crate) fn content_search(&self, query: &str) -> Result<Value> {
        let params: HashMap<_, _> = url::form_urlencoded::parse(query.as_bytes()).collect();
        let get = |k: &str| params.get(k).map(|v| v.as_ref());
        let needle = get("q").unwrap_or_default().trim().to_lowercase();
        if needle.is_empty() {
            return Err(invalid("missing search query"));
        }
        let limit = get("limit")
            .unwrap_or("30")
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| invalid("invalid limit"))?
            .min(1000);
        let directory = get("directory").filter(|s| !s.is_empty()).map(Path::new);
        let mut cache = self
            .search
            .lock()
            .map_err(|_| io::Error::other("search unavailable"))?;
        let mut page = self.list_by_parent(directory, None, "", 0..usize::MAX, Some("null"))?;
        page.items.retain(visible);
        let mut errors = page.errors;
        let mut available = MEMORY_LIMIT;
        let mut hits = BTreeMap::<(i64, &str, usize), Value>::new();
        let mut previous = std::mem::take(&mut cache.entries);
        let stamps = {
            let index = self
                .index
                .lock()
                .map_err(|_| io::Error::other("index unavailable"))?;
            page.items
                .iter()
                .map(|row| index.get(&row.id).map(|c| c.files.clone()))
                .collect::<Vec<_>>()
        };
        for (row, stamp) in page.items.iter().zip(stamps) {
            let stamp = stamp.ok_or_else(|| invalid("session index changed"))?;
            let transcript = match previous.remove(&row.id).filter(|t| t.stamp == stamp) {
                Some(t) => t,
                None => match Transcript::load(row, stamp, &needle, limit) {
                    Ok(t) => t,
                    Err(e) => {
                        errors.push(format!("{}: {e}", row.id));
                        continue;
                    }
                },
            };
            for (n, doc) in transcript.documents.iter().enumerate().rev() {
                let key = (doc.created, row.id.as_str(), n);
                if hits.len() == limit
                    && hits
                        .first_key_value()
                        .is_some_and(|(first, _)| key <= *first)
                {
                    continue;
                }
                let excerpt = match &doc.folded {
                    Some(folded) => {
                        let Some(offset) = folded.find(&needle) else {
                            continue;
                        };
                        snippet(&doc.text, offset)
                    }
                    None => doc.text.clone(),
                };
                hits.insert(
                    key,
                    json!({
                        "sessionID":row.id, "messageID":doc.id, "directory":row.cwd,
                        "title":row.name, "role":doc.role, "createdAt":doc.created,
                        "snippet":excerpt
                    }),
                );
                if hits.len() > limit {
                    hits.pop_first();
                }
            }
            if let Some(bytes) = transcript.cache_bytes.filter(|bytes| *bytes <= available) {
                available -= bytes;
                cache.entries.insert(row.id.clone(), transcript);
            }
        }
        if directory.is_some() {
            for (id, transcript) in previous {
                if let Some(bytes) = transcript.cache_bytes.filter(|bytes| *bytes <= available) {
                    available -= bytes;
                    cache.entries.insert(id, transcript);
                }
            }
        }
        if hits.is_empty() && !errors.is_empty() {
            return Err(invalid(errors.join("; ")));
        }
        Ok(json!({"hits":hits.into_values().rev().collect::<Vec<_>>(),"errors":errors}))
    }
}
