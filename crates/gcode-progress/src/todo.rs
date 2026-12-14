use crate::Progress;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Todo {
    pub id: usize,
    pub text: String,
    pub done: bool,
}

pub fn todo_definition() -> Value {
    json!({
        "name": "todo",
        "description": "Manage a todo list. Actions: list, add (text), toggle (id), clear",
        "parameters": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["list", "add", "toggle", "clear"]},
                "text": {"type": "string", "description": "Todo text (for add)"},
                "id": {"type": "integer", "minimum": 1, "description": "Todo ID (for toggle)"}
            },
            "required": ["action"],
            "additionalProperties": false
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    action: String,
    text: Option<String>,
    id: Option<usize>,
}

impl Progress {
    fn next_todo_id(&self) -> Result<usize, String> {
        self.todos
            .last()
            .map_or(self.cleared_through, |todo| todo.id)
            .checked_add(1)
            .ok_or_else(|| "Todo ID exhausted".to_owned())
    }

    pub fn todos(&self) -> &[Todo] {
        &self.todos
    }

    pub fn todo(&mut self, args: &Value) -> Result<Value, String> {
        let Args { action, text, id } = Args::deserialize(args).map_err(|e| e.to_string())?;
        let text = match action.as_str() {
            "list" if self.todos.is_empty() => "No todos".to_owned(),
            "list" => self
                .todos
                .iter()
                .map(|t| {
                    let mark = if t.done { 'x' } else { ' ' };
                    format!("[{mark}] #{}: {}", t.id, t.text)
                })
                .collect::<Vec<_>>()
                .join("\n"),
            "add" => {
                let text = text
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("text required for add")?;
                let id = self.next_todo_id()?;
                id.checked_add(1).ok_or("Todo ID exhausted")?;
                let result = format!("Added todo #{id}: {text}");
                self.todos.push(Todo {
                    id,
                    text,
                    done: false,
                });
                result
            }
            "toggle" => {
                let id = id.ok_or("id required for toggle")?;
                let item = self
                    .todos
                    .iter_mut()
                    .find(|item| item.id == id)
                    .ok_or_else(|| format!("Todo #{id} not found"))?;
                item.done = !item.done;
                let result = if item.done {
                    "completed"
                } else {
                    "uncompleted"
                };
                format!("Todo #{id} {result}")
            }
            "clear" => {
                let count = self.todos.len();
                if let Some(last) = self.todos.last() {
                    self.cleared_through = last.id;
                }
                self.todos.clear();
                format!("Cleared {count} todos")
            }
            _ => return Err(format!("Unknown action: {action}")),
        };
        Ok(json!({"text": text, "details": {
            "action": action, "todos": self.todos, "nextId": self.next_todo_id()?
        }}))
    }
}
