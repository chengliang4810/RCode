use crate::{native_http::Reply, pairing::DeviceAccess};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    Response,
    body::{Bytes, Frame},
};
use ring::hmac;
use serde_json::{Value, json};
use std::{collections::VecDeque, io, time::Duration};
use tokio::sync::watch;

const CAPACITY: usize = 256;

struct Journal {
    key: hmac::Key,
    sequence: u64,
    entries: VecDeque<(String, String)>,
}

#[derive(Clone)]
pub(crate) struct Feed(watch::Sender<Journal>);

impl Default for Feed {
    fn default() -> Self {
        Self(
            watch::channel(Journal {
                key: hmac::Key::generate(hmac::HMAC_SHA256, &ring::rand::SystemRandom::new())
                    .expect("notification cursor entropy"),
                sequence: 0,
                entries: VecDeque::with_capacity(CAPACITY),
            })
            .0,
        )
    }
}

impl Journal {
    fn id(&self, device: &str, sequence: u64) -> String {
        let tag = hmac::sign(&self.key, format!("{device}:{sequence}").as_bytes());
        format!("{sequence}.{}", URL_SAFE_NO_PAD.encode(tag))
    }
    fn first(&self) -> u64 {
        self.sequence - self.entries.len() as u64
    }
    fn resume(&self, device: &str, cursor: Option<&str>) -> (u64, bool) {
        let Some(cursor) = cursor else {
            return (self.sequence, false);
        };
        if let Some((number, _)) = cursor.split_once('.')
            && let Ok(value) = number.parse::<u64>()
            && (self.first()..=self.sequence).contains(&value)
            && self.id(device, value) == cursor
        {
            return (value, false);
        }
        (self.sequence, true)
    }
}

impl Feed {
    pub(super) fn record(&self, proof: &Value) {
        let Some(event) = proof["eventID"].as_str() else {
            return;
        };
        let source = &proof["source"];
        let mut payload =
            json!({"type":"notification","title":"GCode","kind":proof["kind"],"tag":event});
        match source["type"].as_str() {
            Some("session") => payload["sessionId"] = source["sessionID"].clone(),
            Some("assistant") => payload["assistantID"] = source["assistantID"].clone(),
            Some("schedule") => {
                payload["taskID"] = source["taskID"].clone();
                payload["projectID"] = source["projectID"].clone();
            }
            _ => return,
        }
        self.0.send_if_modified(|journal| {
            if journal.entries.iter().any(|(id, _)| id == event) {
                return false;
            }
            if journal.entries.len() == CAPACITY {
                journal.entries.pop_front();
            }
            journal.sequence += 1;
            journal
                .entries
                .push_back((event.to_owned(), payload.to_string()));
            true
        });
    }

    pub(crate) fn subscribe(&self, grant: DeviceAccess, cursor: Option<&str>) -> Reply {
        let rx = self.0.subscribe();
        let (position, gap) = rx.borrow().resume(grant.id(), cursor);
        let frames = futures_util::stream::unfold(
            (rx, grant, position, Some(gap)),
            |(mut rx, grant, mut position, ready)| async move {
                let frame = loop {
                    if !grant.valid() {
                        return None;
                    }
                    {
                        let journal = rx.borrow_and_update();
                        let lost = position < journal.first();
                        if ready.is_some() || lost {
                            if lost {
                                position = journal.sequence;
                            }
                            let data = json!({"type":"ready","gap":lost || ready==Some(true)});
                            break format!(
                                "id: {}\ndata: {data}\n\n",
                                journal.id(grant.id(), position)
                            );
                        }
                        if let Some((_, data)) =
                            journal.entries.get((position - journal.first()) as usize)
                        {
                            position += 1;
                            break format!(
                                "id: {}\ndata: {data}\n\n",
                                journal.id(grant.id(), position)
                            );
                        }
                    }
                    tokio::select! {
                        biased;
                        _=grant.revoked()=>return None,
                        result=rx.changed()=>if result.is_err(){return None},
                        _=tokio::time::sleep(Duration::from_secs(15))=>break ": heartbeat\n\n".to_owned(),
                    }
                };
                grant.valid().then_some((
                    Ok::<_, io::Error>(Frame::data(Bytes::from(frame))),
                    (rx, grant, position, None),
                ))
            },
        );
        Response::builder()
            .header("content-type", "text/event-stream")
            .header("cache-control", "no-store")
            .body(StreamBody::new(frames).boxed_unsync())
            .unwrap()
    }
}
