use crate::Progress;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

const PLAN_PROMPT: &str = r#"[PLAN MODE ACTIVE]
You are in plan mode - a read-only exploration mode for safe code analysis.

Restrictions:
- Built-in edit and write tools are disabled
- Other currently active tools remain available
- Use only read-only commands with the bash tool

Create a detailed numbered plan under a "Plan:" header:

Plan:
1. First step description
2. Second step description
...

Do NOT attempt to make changes - just describe what you would do."#;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanMode {
    #[default]
    Normal,
    Explore,
    Execute,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub step: usize,
    pub text: String,
    pub completed: bool,
}

fn parse_steps(message: &str) -> Vec<Step> {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im)\*{0,2}(?:Plan|计划|执行计划)[:：]\*{0,2}[ \t\r]*$").unwrap()
    });
    static ITEM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^[ \t]*[0-9]+[.)][ \t]+(.+)$").unwrap());
    static STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*{1,2}([^*]+)\*{1,2}").unwrap());
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x60([^\x60]+)\x60").unwrap());
    static VERB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(Use|Run|Execute|Create|Write|Read|Check|Verify|Update|Modify|Add|Remove|Delete|Install)\s+(the\s+)?").unwrap()
    });

    let Some(header) = HEADER.find_iter(message).last() else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    for captures in ITEM.captures_iter(&message[header.end()..]) {
        let raw = captures[1].trim().trim_end_matches('*').trim();
        if (raw.is_ascii() && raw.len() <= 5) || raw.starts_with(['/', '-']) {
            continue;
        }
        let text = STYLE.replace_all(raw, "$1");
        let text = CODE.replace_all(&text, "$1");
        let text = VERB.replace(&text, "");
        let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || (text.is_ascii() && text.len() <= 3) {
            continue;
        }
        let first = text.chars().next().unwrap();
        text.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
        steps.push(Step {
            step: steps.len() + 1,
            text,
            completed: false,
        });
    }
    steps
}

impl Progress {
    pub fn mode(&self) -> PlanMode {
        self.mode
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn begin_plan(&mut self) {
        self.steps.clear();
        self.mode = PlanMode::Explore;
    }

    pub fn confirm_plan(&mut self) -> Result<(), String> {
        if self.mode != PlanMode::Explore || self.steps.is_empty() {
            return Err("No proposed plan to execute".into());
        }
        self.mode = PlanMode::Execute;
        Ok(())
    }

    pub fn leave_plan(&mut self) {
        self.mode = PlanMode::Normal;
        self.steps.clear();
    }

    pub fn allows_tool(&self, name: &str) -> bool {
        self.mode != PlanMode::Explore || !matches!(name, "edit" | "write")
    }

    pub fn prompt(&self) -> Option<String> {
        self.prompt_for_tools(true)
    }

    pub fn prompt_for_tools(&self, available: bool) -> Option<String> {
        match self.mode {
            PlanMode::Normal => None,
            PlanMode::Explore if !available => Some(
                "[PLAN MODE ACTIVE]\nCreate a detailed numbered plan under a \"Plan:\" header:\n\nPlan:\n1. First step description\n2. Second step description\n...\n\nDo NOT attempt to make changes - just describe what you would do.".into(),
            ),
            PlanMode::Explore => Some(PLAN_PROMPT.into()),
            PlanMode::Execute => {
                let remaining = self
                    .steps
                    .iter()
                    .filter(|s| !s.completed)
                    .map(|s| format!("{}. {}", s.step, s.text))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !available {
                    return Some(format!("[EXECUTING PLAN]\n\nRemaining steps:\n{remaining}\n\nInclude a [DONE:n] tag only for steps already completed."));
                }
                Some(format!("[EXECUTING PLAN - Full tool access enabled]\n\nRemaining steps:\n{remaining}\n\nExecute each step in order.\nAfter completing a step, include a [DONE:n] tag in your response."))
            }
        }
    }

    pub fn observe_reply(&mut self, text: &str) -> bool {
        match self.mode {
            PlanMode::Normal => false,
            PlanMode::Explore => {
                let steps = parse_steps(text);
                if steps.is_empty() || steps == self.steps {
                    return false;
                }
                self.steps = steps;
                true
            }
            PlanMode::Execute => self.mark_completed(text),
        }
    }

    fn mark_completed(&mut self, text: &str) -> bool {
        static DONE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\[DONE\s*:?\s*([0-9]+)\]|\bDone\s*:\s*([0-9]+)\b|\bStep\s*([0-9]+)\s+(?:is\s+)?(?:done|complete|completed|finished)\b").unwrap()
        });
        let mut changed = false;
        for captures in DONE.captures_iter(text) {
            let index = captures
                .iter()
                .skip(1)
                .flatten()
                .next()
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .and_then(|step| step.checked_sub(1));
            if let Some(item) = index.and_then(|i| self.steps.get_mut(i)) {
                changed |= !item.completed;
                item.completed = true;
            }
        }
        if changed && self.steps.iter().all(|item| item.completed) {
            self.mode = PlanMode::Normal;
        }
        changed
    }
}
