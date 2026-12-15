use crate::{invalid, Body, Entry, Repository, Session};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Result, Seek, SeekFrom},
    path::PathBuf,
    sync::Arc,
    time::SystemTime,
};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    parent_id: Option<String>,
    timestamp: String,
    message: Option<MessageHeader>,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageHeader {
    role: String,
    stop_reason: Option<String>,
    gcode_turn_id: Option<Value>,
    gcode_awaiting_reply: Option<String>,
}

pub(super) fn metadata(line: &str) -> serde_json::Result<Entry> {
    if let Ok(Envelope {
        kind,
        id,
        parent_id,
        timestamp,
        message: Some(head),
    }) = serde_json::from_str(line)
    {
        if kind == "message" {
            let mut message = serde_json::Map::new();
            message.insert("role".into(), head.role.into());
            if let Some(reason) = head.stop_reason {
                message.insert("stopReason".into(), reason.into());
            }
            if let Some(turn) = head.gcode_turn_id {
                message.insert("gcodeTurnId".into(), turn);
            }
            if let Some(owner) = head.gcode_awaiting_reply {
                message.insert("gcodeAwaitingReply".into(), owner.into());
            }
            return Ok(Entry {
                id,
                parent_id,
                timestamp,
                body: Body::Message {
                    message: Value::Object(message),
                },
            });
        }
    }
    Ok(trim_entry(serde_json::from_str(line)?))
}

fn trim_entry(mut entry: Entry) -> Entry {
    match &mut entry.body {
        Body::Custom { custom_type, data } => match custom_type.as_str() {
            "gcode.parent" | "gcode.child.start" | "gcode.child.end" => {
                if let Some(fields) = data.as_object_mut() {
                    fields.retain(|key, _| {
                        matches!(key.as_str(), "parent" | "child" | "sessionId" | "agent")
                    });
                }
            }
            "gcode.revert" => {}
            _ => *data = Value::Null,
        },
        Body::Compaction { summary, extra, .. } => {
            *summary = String::new();
            extra.clear();
        }
        _ => {}
    }
    entry
}

type Stamp = (u64, SystemTime);

fn stamps(paths: &[PathBuf]) -> Result<Vec<Stamp>> {
    paths
        .iter()
        .map(|path| {
            let meta = fs::metadata(path)?;
            Ok((meta.len(), meta.modified()?))
        })
        .collect()
}

pub(super) struct Index {
    awaiting_reply: bool,
    contacts: bool,
    paths: Vec<PathBuf>,
    stamps: Vec<Stamp>,
    offsets: Vec<(usize, u64)>,
    session: Session,
}

pub(super) struct Reader<'a> {
    index: &'a Index,
    input: Option<(usize, BufReader<File>)>,
    position: u64,
    buffer: String,
}

impl Index {
    fn open(paths: Vec<PathBuf>, stamps: Vec<Stamp>, contacts: bool) -> Result<Self> {
        let mut offsets = Vec::new();
        let project = if contacts { contact_metadata } else { metadata };
        let session = Session::read_parts(&paths, false, Some(&mut offsets), project)?;
        Ok(Self {
            awaiting_reply: session.awaiting_reply().is_some(),
            contacts,
            paths,
            stamps,
            offsets,
            session,
        })
    }

    fn reader(&self) -> Reader<'_> {
        Reader {
            index: self,
            input: None,
            position: 0,
            buffer: String::new(),
        }
    }

    pub(super) fn scan<T>(
        paths: Vec<PathBuf>,
        read: impl FnOnce(&Session, &mut Reader<'_>) -> Result<T>,
    ) -> Result<T> {
        let stamp = stamps(&paths)?;
        let index = Self::open(paths, stamp, false)?;
        let result = read(&index.session, &mut index.reader())?;
        if stamps(&index.paths)? != index.stamps {
            return Err(invalid("session changed during search"));
        }
        Ok(result)
    }
}

impl Reader<'_> {
    pub(super) fn load(&mut self, entry: &Entry) -> Result<Entry> {
        let index = self.index.session.tree.position(&entry.id)?;
        let (part, offset) = self.index.offsets[index];
        if self.input.as_ref().is_none_or(|(n, _)| *n != part) {
            self.input = Some((
                part,
                BufReader::with_capacity(64 * 1024, File::open(&self.index.paths[part])?),
            ));
            self.position = 0;
        }
        let input = &mut self.input.as_mut().unwrap().1;
        if self.position != offset {
            input.seek(SeekFrom::Start(offset))?;
        }
        self.buffer.clear();
        self.position = offset + input.read_line(&mut self.buffer)? as u64;
        let value: Entry = serde_json::from_str(&self.buffer)?;
        if value.id != entry.id || value.parent_id != entry.parent_id {
            return Err(invalid("session changed while reading message"));
        }
        Ok(value)
    }
}

impl Repository {
    pub(super) fn read_messages<T>(
        &self,
        id: &str,
        read: impl Fn(&Session, Option<&mut Reader<'_>>) -> Result<T>,
    ) -> Result<T> {
        self.indexed_read(id, false, read)
    }

    fn indexed_read<T>(
        &self,
        id: &str,
        contacts: bool,
        read: impl Fn(&Session, Option<&mut Reader<'_>>) -> Result<T>,
    ) -> Result<T> {
        let paths = self.parts(id)?;
        let stamp = stamps(&paths)?;
        if paths.len() == 1 && stamp[0].0 < 256 * 1024 {
            let session = self.recovered_snapshot(self.load_paths(id, &paths, false)?)?;
            return read(&session, None);
        }
        let cache = || {
            self.pages
                .lock()
                .map_err(|_| io::Error::other("history index unavailable"))
        };
        let cached = cache()?
            .as_ref()
            .filter(|page| page.contacts == contacts && page.paths == paths && page.stamps == stamp)
            .cloned();
        let mut index = if let Some(index) = cached {
            index
        } else {
            let mut index = Index::open(paths, stamp, contacts)?;
            let session = &mut index.session;
            if session.header.id != id {
                return Err(invalid("session ID mismatch"));
            }
            session.storage = Some(self.storage.clone());
            if Self::needs_delegation_recovery(session) {
                return read(&self.snapshot(id)?, None);
            }
            Arc::new(index)
        };
        // A cached pending request can outlive the writer without a file change.
        if index.awaiting_reply {
            match Session::read_parts(&index.paths, true, Some(&mut Vec::new()), metadata) {
                Ok(mut writer) => {
                    if writer.header.id != id {
                        return Err(invalid("session ID mismatch"));
                    }
                    writer.storage = Some(self.storage.clone());
                    writer.recover_request()?;
                    let paths = self.parts(id)?;
                    let stamp = stamps(&paths)?;
                    let mut fresh = Index::open(paths, stamp, contacts)?;
                    fresh.session.storage = Some(self.storage.clone());
                    index = Arc::new(fresh);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
        let mut reader = index.reader();
        let value = read(&index.session, Some(&mut reader));
        if stamps(&index.paths)? != index.stamps {
            return read(&self.snapshot(id)?, None);
        }
        if index.offsets.len() <= 65_536 {
            *cache()? = Some(index);
        }
        value
    }

    pub fn contact_history<T>(
        &self,
        id: &str,
        read: impl Fn(&mut ContactHistory<'_, '_, '_>) -> Result<T>,
    ) -> Result<T> {
        self.indexed_read(id, true, |session, reader| {
            let mut rows = Vec::new();
            let mut turn_id = "";
            for entry in session.branch() {
                let Body::Message { message } = &entry.body else {
                    continue;
                };
                let assistant = match message["role"].as_str() {
                    Some("user") => {
                        turn_id = &entry.id;
                        false
                    }
                    Some("assistant") => true,
                    _ => continue,
                };
                let visible = if reader.is_some() {
                    message["contactVisible"] == true
                } else {
                    contact_visible(message)
                };
                if visible {
                    rows.push(ContactRow {
                        entry,
                        turn_id,
                        assistant,
                        ordinal: rows.len() as u64 + 1,
                    });
                }
            }
            read(&mut ContactHistory { rows, reader })
        })
    }
}

pub struct ContactRow<'a> {
    entry: &'a Entry,
    pub turn_id: &'a str,
    pub assistant: bool,
    pub ordinal: u64,
}

impl ContactRow<'_> {
    pub fn id(&self) -> &str {
        &self.entry.id
    }
}

pub struct ContactHistory<'a, 'b, 'c> {
    rows: Vec<ContactRow<'a>>,
    reader: Option<&'b mut Reader<'c>>,
}

impl ContactHistory<'_, '_, '_> {
    pub fn rows(&self) -> &[ContactRow<'_>] {
        &self.rows
    }

    pub fn message(&mut self, index: usize) -> Result<Value> {
        let entry = self
            .rows
            .get(index)
            .ok_or_else(|| invalid("missing contact row"))?
            .entry;
        let body = match self.reader.as_deref_mut() {
            Some(reader) => reader.load(entry)?.body,
            None => entry.body.clone(),
        };
        let Body::Message { message } = body else {
            return Err(invalid("invalid contact row"));
        };
        Ok(message)
    }
}

fn contact_visible(message: &Value) -> bool {
    message
        .get("contactParts")
        .unwrap_or(&message["content"])
        .as_array()
        .is_some_and(|parts| {
            parts
                .iter()
                .any(|part| matches!(part["type"].as_str(), Some("text" | "file" | "image")))
        })
}

fn contact_metadata(line: &str) -> serde_json::Result<Entry> {
    let mut entry: Entry = serde_json::from_str(line)?;
    if let Body::Message { message } = &mut entry.body {
        let visible = contact_visible(message);
        if let Some(fields) = message.as_object_mut() {
            fields.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "role" | "stopReason" | "gcodeTurnId" | "gcodeAwaitingReply"
                )
            });
            if visible {
                fields.insert("contactVisible".into(), true.into());
            }
        }
        return Ok(entry);
    }
    Ok(trim_entry(entry))
}
