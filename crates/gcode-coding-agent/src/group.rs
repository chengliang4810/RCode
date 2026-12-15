use super::{billing, Client, Control, Event, Message, Session};
use gcode_ai::Request;
use std::io::Result;

pub(crate) fn author(id: &str, name: &str, text: &str) -> serde_json::Value {
    serde_json::json!([{"type":"text","text":text,"botAuthor":{"id":id,"name":name}}])
}

pub struct Speaker {
    pub id: String,
    pub name: String,
    pub role: String,
    pub client: Client,
    pub model: String,
    pub pricing: Option<gcode_catalog::Pricing>,
    pub max_output: u32,
    pub effort: Option<String>,
}
pub struct Discussion {
    pub speakers: Vec<Speaker>,
    pub lead: Option<String>,
    pub lead_id: String,
    pub role: String,
    pub roster: String,
    pub topic: String,
}

impl Discussion {
    // Members see the public dialogue only. Never relay provider replay, reasoning or tool payloads.
    pub(crate) async fn discuss(
        &self,
        session: &mut Session,
        turn: &str,
        control: &Control,
        history: &mut Vec<Message>,
        emit: &mut impl FnMut(Event),
    ) -> Result<String> {
        let mut last = String::new();
        for speaker in &self.speakers {
            let mut lines = vec![];
            let mut budget = 24000;
            for msg in history.iter().rev().take(80) {
                let line = match msg {
                    Message::User { text, .. } => format!("User: {text}"),
                    Message::Assistant(r) if !r.text.is_empty() => r.text.clone(),
                    _ => continue,
                };
                let part: String = line.chars().take(budget).collect();
                budget -= part.chars().count();
                lines.push(part);
                if budget == 0 {
                    break;
                }
            }
            lines.reverse();
            let req=Request{model:speaker.model.clone(),max_output:speaker.max_output,effort:speaker.effort.clone(),tools:vec![],
                system:format!("你在 Bots 群聊中，成员：{}。群职责：{}。你是 {}，角色：{}。只以自己的身份用用户语言简明发言，直接回答最新问题，补充不同观点和证据，不代替其他成员，不复述前文。你只能讨论文本，不能声称已执行操作。",self.roster,self.topic,speaker.name,speaker.role),
                messages:vec![Message::User{text:lines.join("\n"),images:vec![]}]};
            let id = gcode_sessions::new_message_id()?;
            emit(Event::Inference(id.clone()));
            let inference = speaker
                .client
                .clone()
                .with_retry(tokio::time::sleep)
                .track_interrupted_usage();
            let ledger = billing::Recorder {
                control,
                client: &inference,
                model: &req.model,
                pricing: speaker.pricing.as_ref(),
            };
            let result = tokio::select! {
                biased;
                _ = control.cancelled() => None,
                response = inference.stream(&req, |_| {}) => Some(response),
            };
            let Some(result) = result else {
                ledger.interrupted(session, turn, &id, emit)?;
                return Err(std::io::ErrorKind::Interrupted.into());
            };
            let completed = result.is_ok();
            let mut reply = match result {
                Ok(r) if !r.truncated && r.calls.is_empty() && !r.text.trim().is_empty() => r,
                failure => {
                    let usage = failure.ok().map(|r| r.usage).unwrap_or_default();
                    emit(Event::HookError(format!(
                        "{}: incomplete group reply",
                        speaker.name
                    )));
                    gcode_ai::Reply {
                        text: "本轮未能取得完整回复，请稍后单独 @ 我重试。".into(),
                        usage,
                        ..Default::default()
                    }
                }
            };
            let parts = author(&speaker.id, &speaker.name, &reply.text);
            reply.text = format!("**{}**\n\n{}", speaker.name, reply.text);
            reply.replay = None;
            reply.thinking.clear();
            last.clone_from(&reply.text);
            let usage = reply.usage.clone();
            let message = Message::Assistant(reply);
            let entry =
                gcode_sessions::history::record_with_parts(session, &message, &id, Some(&parts))?;
            ledger.interrupted(session, turn, &entry, emit)?;
            if completed {
                let cost = ledger.record(session, turn, &entry, &usage)?;
                emit(Event::Usage(usage, cost));
            }
            history.push(message);
        }
        Ok(last)
    }
}
