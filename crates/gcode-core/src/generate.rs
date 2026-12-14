use crate::{lock, Application};
use gcode_ai::{Message, Reply, Request};
use gcode_sessions::{
    history::history,
    new_message_id,
    usage::{Charge, Ledger},
    Body,
};
use serde_json::{json, Value};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Error, ErrorKind, Result, Write},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

static USAGE: Mutex<()> = Mutex::new(());

fn field<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn text_only(message: Message) -> Option<Message> {
    match message {
        Message::User { text, .. } if !text.trim().is_empty() => Some(Message::User {
            text,
            images: vec![],
        }),
        Message::Assistant(reply) if !reply.text.trim().is_empty() => {
            Some(Message::Assistant(Reply {
                text: reply.text,
                ..Reply::default()
            }))
        }
        _ => None,
    }
}

impl Application {
    pub async fn generate_request(
        &self,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Option<Result<Value>> {
        if method != "POST" {
            return None;
        }
        let route = path.split('?').next()?;
        let session = match route {
            "/api/small-model/generate" | "/api/small-model/test" => None,
            _ => {
                let id = route
                    .strip_prefix("/api/session/")?
                    .strip_suffix("/generate")?;
                if id.is_empty() || id.contains('/') {
                    return None;
                }
                Some(id)
            }
        };
        Some(
            self.generate(session, route == "/api/small-model/test", body)
                .await,
        )
    }

    async fn generate(&self, session: Option<&str>, test: bool, body: &Value) -> Result<Value> {
        let invalid = || Error::new(ErrorKind::InvalidInput, "invalid generation request");
        let prompt = if test {
            "Reply with OK."
        } else {
            field(body, "prompt").ok_or_else(invalid)?
        };
        let settings = self.settings("GET", &Value::Null)?;
        let mut messages = Vec::new();
        let mut project = field(body, "directory").unwrap_or_default().to_owned();
        let mut effort = None;
        let mut preferred = if test {
            match (field(body, "providerID"), field(body, "modelID")) {
                (Some(provider), Some(model)) => Some((provider.to_owned(), model.to_owned())),
                (None, None) if body["providerID"] == "" && body["modelID"] == "" => None,
                _ => return Err(invalid()),
            }
        } else if let Some(id) = session {
            let snapshot = self.sessions.snapshot(id)?;
            project = snapshot.header().cwd.to_string_lossy().into_owned();
            let branch = snapshot.branch();
            messages = history(&snapshot)?
                .into_iter()
                .filter_map(text_only)
                .collect();
            effort = branch
                .iter()
                .rev()
                .find_map(|entry| match &entry.body {
                    Body::ThinkingLevelChange { thinking_level } => Some(thinking_level.clone()),
                    _ => None,
                })
                .filter(|level| level != "off");
            branch.iter().rev().find_map(|entry| match &entry.body {
                Body::ModelChange { provider, model_id } => {
                    Some((provider.clone(), model_id.clone()))
                }
                _ => None,
            })
        } else {
            field(&settings, "summaryProviderID")
                .zip(field(&settings, "summaryModelID"))
                .or_else(|| field(body, "preferredProviderID").zip(field(body, "preferredModelID")))
                .map(|(p, m)| (p.to_owned(), m.to_owned()))
        };
        if preferred.is_none() {
            preferred = field(&settings, "defaultModel")
                .and_then(|s| s.split('#').next()?.split_once('/'))
                .map(|(p, m)| (p.to_owned(), m.to_owned()));
        }
        let (provider, client, model) = {
            let store = self.models.read().await;
            let (provider, id) = preferred
                .or_else(|| {
                    store
                        .connections()
                        .find_map(|c| c.models.first().map(|m| (c.id.clone(), m.id.clone())))
                })
                .ok_or_else(|| Error::other("model required"))?;
            let (client, model) = store.resolve(&provider, &id).map_err(Error::other)?;
            (provider, client, model)
        };
        messages.push(Message::User {
            text: prompt.to_owned(),
            images: vec![],
        });
        let request = Request {
            model: model.id.clone(),
            system: field(body, "system").unwrap_or_default().to_owned(),
            messages,
            tools: vec![],
            effort,
            max_output: model.metadata.max_output.try_into().map_err(Error::other)?,
        };
        let response = client
            .with_retry(tokio::time::sleep)
            .stream(&request, |_| {})
            .await
            .map_err(Error::other)?;
        let id = new_message_id()?;
        let charge = Charge {
            ts: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(Error::other)?
                .as_millis() as i64,
            turn: id.clone(),
            id,
            provider,
            model: model.id,
            child: None,
            usd: model
                .metadata
                .pricing
                .as_ref()
                .and_then(|p| gcode_coding_agent::billing::estimate(&response.usage, p)),
            usage: response.usage,
        };
        self.record_generation(session, &project, charge)?;
        if response.truncated || !response.calls.is_empty() || response.text.trim().is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "invalid generation response",
            ));
        }
        Ok(if test {
            json!({"ok":true})
        } else {
            json!({"text":response.text})
        })
    }

    fn record_generation(
        &self,
        session: Option<&str>,
        project: &str,
        charge: Charge,
    ) -> Result<()> {
        let mut data = serde_json::to_vec(&(session, project, charge))?;
        data.push(b'\n');
        let _guard = lock(&USAGE)?;
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.home.join(".gcode/generation-usage.jsonl"))?;
        log.write_all(&data)?;
        log.sync_data()
    }

    pub(crate) fn generation_charges(&self, ledger: &mut Vec<Ledger>) -> Result<()> {
        let _guard = lock(&USAGE)?;
        let file = match File::open(self.home.join(".gcode/generation-usage.jsonl")) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        for line in BufReader::new(file).lines() {
            let (id, project, charge): (Option<String>, String, Charge) =
                serde_json::from_str(&line?)?;
            ledger.push(Ledger {
                id: id.unwrap_or_default(),
                project,
                created: String::new(),
                charges: vec![charge],
            });
        }
        Ok(())
    }
}
