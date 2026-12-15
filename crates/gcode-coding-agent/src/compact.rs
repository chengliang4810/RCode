use crate::{billing, Control, Event};
use gcode_ai::{Client, Request};
use gcode_catalog::Pricing;
use gcode_sessions::{
    compaction::{compact_prepared_tracked, prepare_for_window, Trigger},
    Body, Session,
};
use std::io::{Error, ErrorKind, Result};

pub enum Compaction<'a> {
    Manual { id: String, context_window: u64 },
    Automatic { turn: &'a str, context_window: u64 },
    Overflow { turn: &'a str, context_window: u64 },
}

impl Control {
    pub async fn compact_context(
        &self,
        session: &mut Session,
        client: &Client,
        request: &Request,
        pricing: Option<&Pricing>,
        mode: Compaction<'_>,
        mut emit: impl FnMut(Event),
    ) -> Result<bool> {
        let (id, turn, plan) = match mode {
            Compaction::Manual { id, context_window } => {
                emit(Event::Delivered(id.clone()));
                emit(Event::CompactStarted(id.clone()));
                let plan = prepare_for_window(session, request, Trigger::Manual, context_window)
                    .and_then(|value| {
                        value.ok_or_else(|| Error::other("no earlier messages to compact"))
                    });
                (id, None, plan)
            }
            Compaction::Automatic {
                turn,
                context_window,
            }
            | Compaction::Overflow {
                turn,
                context_window,
            } => {
                let trigger = if matches!(mode, Compaction::Overflow { .. }) {
                    Trigger::Overflow
                } else {
                    Trigger::Automatic { context_window }
                };
                let Some(plan) =
                    prepare_for_window(session, request, trigger, context_window).transpose()
                else {
                    return Ok(false);
                };
                let id = gcode_sessions::new_message_id()?;
                self.inbox
                    .lock()
                    .map_err(|_| Error::other("queue unavailable"))?
                    .compacting = true;
                emit(Event::AutoCompactStarted(id.clone()));
                (id, Some(turn), plan)
            }
        };
        let result: Result<String> = async {
            let plan = plan?;
            if self.stopped() {
                return Err(ErrorKind::Interrupted.into());
            }
            let mut requests = Vec::new();
            let inference = client
                .clone()
                .with_retry(tokio::time::sleep)
                .track_interrupted_usage();
            let outcome = tokio::select! {
                biased;
                _ = self.notify.notified()=>Err(ErrorKind::Interrupted.into()),
                r = compact_prepared_tracked(session,&inference,plan,id.clone(), &mut requests)=>r,
            };
            let text = session.leaf().and_then(|entry| match &entry.body {
                Body::Compaction { summary, .. } if entry.id == id => Some(summary.clone()),
                _ => None,
            });
            let mut cost = Some(0.0);
            billing::record_interrupted(
                session,
                turn.unwrap_or(&id),
                &id,
                &inference,
                &request.model,
                pricing,
                &mut emit,
            )?;
            for request_usage in &requests {
                let usd = billing::record_usage(
                    session,
                    turn.unwrap_or(&id),
                    &id,
                    client.connection_id(),
                    &request.model,
                    request_usage,
                    pricing,
                )?;
                cost = cost.zip(usd).map(|(sum, price)| sum + price);
                if outcome.is_err() {
                    emit(Event::Usage(request_usage.clone(), usd));
                }
            }
            let usage = outcome?;
            let text = text.ok_or_else(|| Error::other("missing compaction entry"))?;
            emit(Event::Usage(usage, cost));
            Ok(text)
        }
        .await;
        self.inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .compacting = false;
        match result {
            Ok(text) => {
                emit(Event::CompactEnded(id, text));
                Ok(true)
            }
            Err(error) => {
                emit(Event::CompactFailed(id, error.to_string()));
                Err(error)
            }
        }
    }
}
