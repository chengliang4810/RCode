use crate::Event;
use gcode_ai::{Message, Tool, ToolCall};
use gcode_sessions::{Body, Session};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{Error, Result},
    time::{SystemTime, UNIX_EPOCH},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Paused,
    Complete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    id: String,
    pub objective: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    rounds: u32,
    max_rounds: u32,
    stalls: u32,
    boot: String,
    updated_at: u64,
    #[serde(skip)]
    last: String,
}

pub fn load(session: &Session) -> Result<Option<Goal>> {
    for entry in session.branch().iter().rev() {
        if let Body::Custom { custom_type, data } = &entry.body {
            if custom_type == "gcode.goal" {
                return Ok(serde_json::from_value(data.clone())?);
            }
        }
    }
    Ok(None)
}
pub fn save(
    session: &mut Session,
    goal: Option<&Goal>,
    emit: &mut impl FnMut(Event),
) -> Result<()> {
    let data = serde_json::to_value(goal)?;
    session.append(Body::Custom {
        custom_type: "gcode.goal".into(),
        data: data.clone(),
    })?;
    emit(Event::Goal(data));
    Ok(())
}
impl Goal {
    fn validate(objective: &str) -> Result<()> {
        if objective.trim().is_empty() || objective.encode_utf16().count() > 4000 {
            return Err(Error::other("invalid goal objective"));
        }
        Ok(())
    }
    pub fn new(objective: &str) -> Result<Self> {
        Self::validate(objective)?;
        Ok(Self {
            id: gcode_sessions::new_message_id()?,
            objective: objective.into(),
            status: Status::Active,
            reason: None,
            rounds: 0,
            max_rounds: 20,
            stalls: 0,
            boot: gcode_sessions::new_message_id()?,
            updated_at: now(),
            last: String::new(),
        })
    }
    pub fn resume(&mut self) -> Result<()> {
        if self.status != Status::Paused {
            return Err(Error::other("goal is not paused"));
        }
        self.status = Status::Active;
        self.reason = None;
        self.stalls = 0;
        if self.rounds >= self.max_rounds {
            self.max_rounds = self.max_rounds.saturating_add(20);
        }
        self.boot = gcode_sessions::new_message_id()?;
        self.updated_at = now();
        Ok(())
    }
    pub fn reconcile_execution(&mut self, boot: Option<&str>) {
        if self.status == Status::Active && boot != Some(self.boot.as_str()) {
            self.status = Status::Paused;
            self.reason = Some("interrupted".into());
        }
    }

    pub fn pause(&mut self, reason: &str) {
        self.status = Status::Paused;
        self.reason = Some(reason.into());
        self.updated_at = now();
    }
    pub(crate) fn prompt(&self, instructions: &str) -> String {
        format!("Active user goal: {}\n{instructions}\nUse update_goal with status complete and concrete evidence when finished. Use paused and a reason if blocked. Round {} of {}.",self.objective,self.rounds+1,self.max_rounds)
    }
    pub(crate) fn advance(&mut self, text: &str) {
        self.rounds = self.rounds.saturating_add(1);
        if text.trim() == self.last {
            self.stalls += 1;
        } else {
            self.stalls = 0;
        }
        self.last = text.trim().to_owned();
        self.updated_at = now();
        if self.rounds >= self.max_rounds {
            self.pause("round_limit");
        } else if self.stalls >= 3 {
            self.pause("no_progress");
        }
    }
    fn update(&mut self, args: &Value) -> Result<()> {
        if self.status != Status::Active {
            return Err(Error::other("goal is not active"));
        }
        let reason = args["reason"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 4000)
            .ok_or_else(|| Error::other("goal reason required"))?;
        self.status = match args["status"].as_str() {
            Some("complete") => Status::Complete,
            Some("paused") => Status::Paused,
            _ => return Err(Error::other("invalid goal status")),
        };
        self.rounds = self.rounds.saturating_add(1);
        self.updated_at = now();
        self.reason = Some(reason.into());
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    id: String,
    boot: String,
    previous: String,
    objective: String,
}

impl Edit {
    pub fn apply(
        self,
        goal: &mut Goal,
        session: &mut Session,
        emit: &mut impl FnMut(Event),
    ) -> Result<()> {
        if goal.id != self.id
            || goal.boot != self.boot
            || goal.objective != self.previous
            || goal.status == Status::Complete
        {
            return Err(Error::other("goal changed; reopen the editor"));
        }
        Goal::validate(&self.objective)?;
        let mut next = goal.clone();
        next.objective = self.objective;
        next.last.clear();
        next.stalls = 0;
        next.updated_at = now();
        save(session, Some(&next), emit)?;
        *goal = next;
        Ok(())
    }
}

pub(crate) struct EditRequest {
    edit: Edit,
    reply: tokio::sync::oneshot::Sender<Result<()>>,
}

impl EditRequest {
    pub fn persist(
        self,
        current: &mut Option<Goal>,
        session: &mut Session,
        emit: &mut impl FnMut(Event),
    ) -> bool {
        if self.reply.is_closed() {
            return false;
        }
        let result = current
            .as_mut()
            .filter(|g| g.status == Status::Active)
            .ok_or_else(|| Error::other("no active goal"))
            .and_then(|goal| self.edit.apply(goal, session, emit));
        let changed = result.is_ok();
        let _ = self.reply.send(result);
        changed
    }
}

impl crate::Control {
    pub async fn edit_goal(&self, edit: Edit) -> Result<()> {
        let (reply, response) = tokio::sync::oneshot::channel();
        self.goal_edits
            .lock()
            .map_err(|_| Error::other("goal editor unavailable"))?
            .as_ref()
            .ok_or_else(|| Error::other("goal is not running"))?
            .try_send(EditRequest { edit, reply })
            .map_err(|_| Error::other("goal editor busy"))?;
        response
            .await
            .map_err(|_| Error::other("goal stopped before edit"))?
    }
}

pub(crate) fn create_definition() -> Tool {
    Tool {
        name: "create_goal".into(),
        description: "Create and start a persistent goal for this session ONLY when the user explicitly asks to create or start a goal. Never use for ordinary tasks, drafting a goal or proposing one. Specify the objective and verifiable completion criteria. Do not replace an active or paused goal.".into(),
        parameters: json!({"type":"object","properties":{"objective":{"type":"string","minLength":1,"maxLength":4000}},"required":["objective"],"additionalProperties":false}),
    }
}

pub(crate) fn definition() -> Tool {
    Tool{name:"update_goal".into(),description:"Finish the active user goal with verification evidence or pause it with a specific blocker.".into(),parameters:json!({"type":"object","properties":{"status":{"type":"string","enum":["complete","paused"]},"reason":{"type":"string","minLength":1,"maxLength":4000}},"required":["status","reason"],"additionalProperties":false})}
}
pub(crate) fn apply(
    goal: &mut Option<Goal>,
    call: ToolCall,
    edited: bool,
    session: &mut Session,
    emit: &mut impl FnMut(Event),
) -> Result<Message> {
    let creating = call.name == "create_goal";
    let updated = if edited {
        Err(Error::other(
            "The user changed the goal. Review the new objective before updating it.",
        ))
    } else if creating {
        if goal.is_some() || load(session)?.is_some_and(|g| g.status != Status::Complete) {
            Err(Error::other("A goal already exists"))
        } else {
            Goal::new(call.arguments["objective"].as_str().unwrap_or_default())
                .map(|g| *goal = Some(g))
        }
    } else {
        goal.as_mut()
            .ok_or_else(|| Error::other("no active goal"))
            .and_then(|g| g.update(&call.arguments))
    };
    let (is_error, content) = match updated {
        Ok(()) => {
            save(session, goal.as_ref(), emit)?;
            (
                false,
                if creating {
                    "Goal created and active. Continue working on the objective now.".into()
                } else {
                    "Goal state saved. Summarize the outcome for the user.".into()
                },
            )
        }
        Err(e) => (true, e.to_string()),
    };
    Ok(Message::ToolResult {
        images: vec![],
        id: call.id,
        content,
        is_error,
    })
}
