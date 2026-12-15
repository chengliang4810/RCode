use super::*;

impl Application {
    // Hold the contact admission gate while opening the writable session. A running
    // chat owns its branch; in that case the next snapshot or send drains the queue.
    pub(crate) async fn bot_report(
        &self,
        id: &str,
        generation: u64,
        run: &str,
        text: &str,
        card: Option<Value>,
    ) -> Result<(String, u64)> {
        let _gate = self.contacts.writes.lock().await;
        let key = format!("report_{run}");
        let (sid, rev) = self.contacts.change(|list, _| {
            let bot = list
                .iter_mut()
                .find(|v| v["id"] == id && v["sessionGeneration"] == generation)
                .ok_or_else(missing)?;
            if bot["pendingReports"].is_null() {
                bot["pendingReports"] = json!([]);
            }
            let queue = bot["pendingReports"].as_array_mut().ok_or_else(missing)?;
            if !queue.iter().any(|v| v["id"] == key) {
                let mut summary = text.chars().take(8000).collect::<String>();
                if summary.len() < text.len() {
                    summary.push_str("\n…（完整结果见任务会话）");
                }
                queue.push(json!({"id":key,"text":summary,"card":card}));
            }
            Ok(bot["sessionID"].clone())
        })?;
        Ok((
            sid.as_str().ok_or_else(missing)?.to_owned(),
            self.drain_reports(id)?.unwrap_or(rev),
        ))
    }

    pub(super) async fn flush_reports(&self) -> Result<()> {
        let pending = bots(&*lock(&self.contacts.data)?)?
            .iter()
            .filter(|v| v["pendingReports"].is_array())
            .filter_map(|v| v["id"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        if !pending.is_empty() {
            let _gate = self.contacts.writes.lock().await;
            for id in pending {
                self.drain_reports(&id)?;
            }
        }
        Ok(())
    }

    pub(super) fn drain_reports(&self, id: &str) -> Result<Option<u64>> {
        let bot = self.contacts.bot(id)?;
        let Some(queue) = bot["pendingReports"].as_array() else {
            return Ok(None);
        };
        let sid = field(&bot, "sessionID")?;
        if self.running(sid)?.is_some() {
            return Ok(None);
        }
        let mut session = self.contacts.sessions.resume(sid)?;
        for report in queue {
            let key = field(report, "id")?;
            if !session.entries().iter().any(|e| e.id == key) {
                let message = gcode_ai::Message::Assistant(gcode_ai::Reply {
                    text: field(report, "text")?.to_owned(),
                    ..Default::default()
                });
                let mut parts = vec![json!({"type":"text","text":report["text"]})];
                if report["card"].is_object() {
                    parts.push(report["card"].clone());
                }
                gcode_sessions::history::record_with_parts(
                    &mut session,
                    &message,
                    key,
                    Some(&Value::Array(parts)),
                )?;
            }
        }
        drop(session);
        let (_, rev) = self.contacts.change(|list, rev| {
            let bot = list
                .iter_mut()
                .find(|v| v["id"] == id && v["sessionID"] == sid)
                .ok_or_else(missing)?;
            bot["pendingReports"] = Value::Null;
            self.contacts.update_tip(bot, None, rev)
        })?;
        Ok(Some(rev))
    }
}
