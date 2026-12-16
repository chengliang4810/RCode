use crate::{Control, Event, Message, Tool, ToolCall};
use gcode_sessions::{history::record, Session};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{self, ErrorKind},
    path::Path,
    sync::Mutex,
};
use tokio::sync::oneshot;

const MAX_QUESTIONS: usize = 16;
const MAX_OPTIONS: usize = 64;
const MAX_ANSWER: usize = 16384;

pub(super) fn definition() -> Tool {
    Tool {
        name: "question".into(),
        description: "Ask the user for a decision or clarification when their input is needed. Group related questions. Set multiple for multiple selections. By default the user may provide a custom answer. Empty options allow free text. If dismissed, continue without assuming an answer.".into(),
        parameters: json!({
            "type":"object","additionalProperties":false,"required":["questions"],
            "properties":{"questions":{"type":"array","minItems":1,"maxItems":MAX_QUESTIONS,"items":{
                "type":"object","additionalProperties":false,"required":["header","question","options"],
                "properties":{
                    "header":{"type":"string","description":"Short tab title"},
                    "question":{"type":"string","description":"Full question to display"},
                    "multiple":{"type":"boolean","description":"Allow multiple selections (default false)"},
                    "custom":{"type":"boolean","description":"Allow a custom answer (default true)"},
                    "options":{"type":"array","maxItems":MAX_OPTIONS,"items":{
                        "type":"object","additionalProperties":false,"required":["label","description"],
                        "properties":{"label":{"type":"string"},"description":{"type":"string"}}
                    }}
                }
            }}}
        }),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    questions: Vec<Question>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    header: String,
    question: String,
    options: Vec<Choice>,
    #[serde(default)]
    multiple: bool,
    #[serde(default = "allow_custom")]
    custom: bool,
}

fn allow_custom() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    label: String,
    #[serde(default)]
    description: String,
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "invalid question or answer")
}

impl Question {
    fn field(&self, index: usize) -> io::Result<Value> {
        if self.header.trim().is_empty()
            || self.question.trim().is_empty()
            || self.options.len() > MAX_OPTIONS
            || self.options.is_empty() && !self.custom
        {
            return Err(invalid());
        }
        let mut labels = HashSet::new();
        let mut options = Vec::new();
        for option in &self.options {
            let label = &option.label;
            if label.trim().is_empty() || label.len() > MAX_ANSWER || !labels.insert(label.trim()) {
                return Err(invalid());
            }
            options.push(json!({"label":label,"value":label,"description":option.description}));
        }
        let kind = if self.multiple {
            "multiselect"
        } else if options.is_empty() {
            "text"
        } else {
            "select"
        };
        Ok(
            json!({"key":format!("q{}",index+1),"type":kind,"title":self.header,
            "description":self.question,"options":options,"custom":self.custom}),
        )
    }

    fn answer<'a>(&self, value: &'a Value) -> io::Result<Vec<&'a str>> {
        let values = if self.multiple {
            value.as_array().ok_or_else(invalid)?.as_slice()
        } else {
            std::slice::from_ref(value)
        };
        if values.is_empty() || values.len() > MAX_OPTIONS {
            return Err(invalid());
        }
        let mut answers = Vec::new();
        for value in values {
            let text = value.as_str().ok_or_else(invalid)?;
            if text.trim().is_empty()
                || text.len() > MAX_ANSWER
                || answers.contains(&text)
                || !(self.options.iter().any(|choice| choice.label == text)
                    || self.custom && values.len() == 1)
            {
                return Err(invalid());
            }
            answers.push(text);
        }
        Ok(answers)
    }
}

struct Submission {
    result: Value,
    committed: oneshot::Sender<io::Result<()>>,
}

struct Pending {
    form: Value,
    questions: Vec<Question>,
    sender: Option<oneshot::Sender<Submission>>,
}

#[derive(Default)]
pub struct Questions(Mutex<Option<Pending>>);

impl Questions {
    pub fn current(&self) -> Option<Value> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|p| p.form.clone())
    }

    pub(super) fn stop(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    pub async fn resolve(&self, id: &str, answer: Option<&Value>) -> io::Result<()> {
        let (committed, receipt) = oneshot::channel();
        self.submit(id, answer, committed)?;
        receipt
            .await
            .map_err(|_| io::Error::from(ErrorKind::Interrupted))?
    }

    fn submit(
        &self,
        id: &str,
        answer: Option<&Value>,
        committed: oneshot::Sender<io::Result<()>>,
    ) -> io::Result<()> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let pending = slot
            .as_mut()
            .filter(|p| p.form["id"] == id)
            .ok_or(ErrorKind::NotFound)?;
        if pending.sender.is_none() {
            return Err(ErrorKind::WouldBlock.into());
        }
        let result = if let Some(answer) = answer {
            let fields = answer.as_object().ok_or_else(invalid)?;
            if fields.len() != pending.questions.len() {
                return Err(invalid());
            }
            let mut answers = Vec::new();
            for (i, question) in pending.questions.iter().enumerate() {
                answers.push(
                    question.answer(fields.get(&format!("q{}", i + 1)).ok_or_else(invalid)?)?,
                );
            }
            json!({"answers":answers})
        } else {
            json!({"cancelled":true})
        };
        pending
            .sender
            .take()
            .ok_or(ErrorKind::WouldBlock)?
            .send(Submission { result, committed })
            .map_err(|_| ErrorKind::NotFound.into())
    }
}

struct Registration<'a>(&'a Questions);
impl Drop for Registration<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

async fn ask(
    control: &Control,
    session: &mut Session,
    directory: &Path,
    message: &str,
    call: &ToolCall,
    emit: &mut impl FnMut(Event),
) -> io::Result<Message> {
    let questions = control.questions.as_ref().ok_or(ErrorKind::Unsupported)?;
    let input: Input = serde_json::from_value(call.arguments.clone()).map_err(|_| invalid())?;
    if !(1..=MAX_QUESTIONS).contains(&input.questions.len()) {
        return Err(invalid());
    }
    let fields = input
        .questions
        .iter()
        .enumerate()
        .map(|(i, q)| q.field(i))
        .collect::<io::Result<Vec<_>>>()?;
    let id = gcode_sessions::new_message_id()?;
    let form = json!({"id":id,"sessionID":session.header().id,"location":{"directory":directory},
        "metadata":{"kind":"question","tool":{"messageID":message,"id":call.id}},"fields":fields});
    let (sender, mut receiver) = oneshot::channel();
    {
        let mut slot = questions.0.lock().unwrap_or_else(|e| e.into_inner());
        if control.stopped() {
            return Err(ErrorKind::Interrupted.into());
        }
        if slot.is_some() {
            return Err(ErrorKind::WouldBlock.into());
        }
        *slot = Some(Pending {
            form: form.clone(),
            questions: input.questions,
            sender: Some(sender),
        });
    }
    let _registration = Registration(questions);
    emit(Event::FormOpened(form.clone()));
    loop {
        let submission = tokio::select! {
            _ = control.rename_ready.notified() => {
                control.persist_rename(session);
                continue;
            }
            result = &mut receiver => match result {
                Ok(submission) => submission,
                Err(_) => break,
            }
        };
        let cancelled = submission.result["cancelled"] == true;
        let message = Message::ToolResult {
            id: call.id.clone(),
            is_error: false,
            content: submission.result.to_string(),
            images: Vec::new(),
        };
        match record(session, &message) {
            Ok(_) => {
                questions.stop();
                let _ = submission.committed.send(Ok(()));
                emit(Event::FormClosed { form, cancelled });
                return Ok(message);
            }
            Err(error) => {
                let mut slot = questions.0.lock().unwrap_or_else(|e| e.into_inner());
                let Some(pending) = slot.as_mut() else {
                    let _ = submission.committed.send(Err(error));
                    break;
                };
                let (sender, retry) = oneshot::channel();
                pending.sender = Some(sender);
                receiver = retry;
                let _ = submission.committed.send(Err(error));
            }
        }
    }
    emit(Event::FormClosed {
        form,
        cancelled: true,
    });
    Err(ErrorKind::Interrupted.into())
}

pub(super) async fn execute(
    control: &Control,
    session: &mut Session,
    directory: &Path,
    message: &str,
    call: ToolCall,
    emit: &mut impl FnMut(Event),
) -> io::Result<Message> {
    let error = match ask(control, session, directory, message, &call, emit).await {
        Ok(result) => return Ok(result),
        Err(error) => error,
    };
    let result = Message::ToolResult {
        id: call.id,
        is_error: true,
        content: error.to_string(),
        images: Vec::new(),
    };
    record(session, &result)?;
    Ok(result)
}
