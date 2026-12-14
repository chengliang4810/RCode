mod plan;
mod todo;

pub use plan::{PlanMode, Step, PLAN_INSTRUCTIONS};
use serde::{Deserialize, Serialize};
pub use todo::{todo_definition, Todo};

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    todos: Vec<Todo>,
    #[serde(default)]
    cleared_through: usize,
    mode: PlanMode,
    steps: Vec<Step>,
}
