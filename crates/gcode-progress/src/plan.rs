use crate::Progress;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const PLAN_INSTRUCTIONS: &str =
    "Explore the relevant code and create a detailed plan before making changes.";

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
        Regex::new(
            r"(?im)^[ \t]*(?:#{1,6}[ \t]+)?\*{0,2}(?:Plan|计划|执行计划)[:：]\*{0,2}[ \t\r]*$",
        )
        .unwrap()
    });
    static ITEM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^[ \t]*[0-9]+[.)][ \t]+(.+)$").unwrap());
    static STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*{1,2}([^*]+)\*{1,2}").unwrap());
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x60([^\x60]+)\x60").unwrap());
    static VERB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(Use|Run|Execute|Create|Write|Read|Check|Verify|Update|Modify|Add|Remove|Delete|Install)\s+(the\s+)?").unwrap()
    });

    let message = plan_prose(message, true);
    let Some(header) = HEADER.find_iter(&message).last() else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    for captures in ITEM.captures_iter(&message[header.end()..]) {
        let raw = captures[1].trim().trim_end_matches('*').trim();
        if raw.starts_with('-')
            || raw.strip_prefix('/').is_some_and(|s| {
                s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            })
        {
            continue;
        }
        let text = STYLE.replace_all(raw, "$1");
        let text = CODE.replace_all(&text, "$1");
        let text = VERB.replace(&text, "");
        let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.chars().any(char::is_alphanumeric) {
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

fn plan_prose(text: &str, proposal: bool) -> String {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""[^"\n]*"|“[^”\n]*”|‘[^’\n]*’|「[^」\n]*」|『[^』\n]*』|\B'[^'\n]*'\B"#)
            .unwrap()
    });
    let mut prose = String::with_capacity(text.len());
    let mut fence = None;
    let mut inline = None;
    for line in text.lines() {
        let body = line.trim_start();
        if let Some((delimiter, width)) = fence {
            let rest = body.trim_start_matches(delimiter);
            if body.len() - rest.len() >= width && rest.trim().is_empty() {
                fence = None;
            }
            continue;
        }
        let numbered = proposal && body.starts_with(|c: char| c.is_ascii_digit());
        if body.is_empty()
            || body.starts_with('>')
            || (!numbered && (line.starts_with("    ") || line.starts_with('\t')))
        {
            inline = None;
            prose.push_str("|\n");
            continue;
        }
        if let Some(delimiter @ ('`' | '~')) = body.chars().next() {
            let rest = body.trim_start_matches(delimiter);
            let width = body.len() - rest.len();
            if width >= 3 && (delimiter == '~' || !rest.contains('`')) {
                fence = Some((delimiter, width));
                inline = None;
                prose.push_str("|\n");
                continue;
            }
        }
        if numbered && inline.is_none() {
            prose.push_str(line);
            prose.push('\n');
            continue;
        }
        let mut rest = line;
        while let Some(offset) = rest.find('`') {
            if inline.is_none() {
                prose.push_str(&rest[..offset]);
                prose.push('|');
            }
            let ticks = &rest[offset..];
            rest = ticks.trim_start_matches('`');
            let width = ticks.len() - rest.len();
            if inline.is_none() {
                inline = Some(width);
            } else if inline == Some(width) {
                inline = None;
            }
        }
        if inline.is_none() {
            prose.push_str(rest);
            prose.push('\n');
        }
    }
    if proposal {
        prose
    } else {
        QUOTED.replace_all(&prose, "|").into_owned()
    }
}

fn whole_plan_complete(prose: &str) -> bool {
    static COMPLETE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?ix)(?:^|[.!。！])\s*(?:\[DONE\s*:?\s*[0-9]+\]\s*)*(?:\*\*)?(?:",
            r"(?:(?:all\s+steps(?:\s+are)?|every\s+step(?:\s+is)?|(?:the\s+)?plan(?:\s+is)?)",
            r"\s+(?:done|complete|completed|finished))(?:,\s*wrapping\s+up)?",
            r"|(?:计划(?:中)?的?)?(?:所有|全部)步骤(?:均|都)?(?:已经|已)?完成",
            r"|(?:计划|整个计划|执行计划)(?:已经|已)(?:全部)?完成",
            r")\s*(?:\*\*)?[.!。！]?\s*$"
        ))
        .unwrap()
    });
    COMPLETE.is_match(prose)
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
        self.prompt_for_tools(["bash", "edit", "write"], PLAN_INSTRUCTIONS)
    }

    pub fn prompt_for_tools<'a>(
        &self,
        tools: impl IntoIterator<Item = &'a str>,
        instructions: &str,
    ) -> Option<String> {
        match self.mode {
            PlanMode::Normal => None,
            PlanMode::Explore => {
                let tools: Vec<_> = tools.into_iter().collect();
                let mut prompt = format!("[PLAN MODE ACTIVE]\nYou are in plan mode - a read-only exploration mode for safe code analysis.\n{instructions}\n\n");
                if !tools.is_empty() {
                    prompt.push_str("Restrictions:\n- Built-in edit and write tools are disabled\n- Other currently active tools remain available\n");
                    if tools.contains(&"bash") {
                        prompt.push_str("- Use only read-only commands with the bash tool.\n");
                    }
                    prompt.push('\n');
                }
                if tools.contains(&"question") {
                    prompt.push_str("Ask clarifying questions using the question tool.\n\n");
                }
                prompt.push_str("Create a detailed numbered plan under a \"Plan:\" header:\n\nPlan:\n1. First step description\n2. Second step description\n...\n\nDo NOT attempt to make changes - just describe what you would do.");
                Some(prompt)
            }
            PlanMode::Execute => {
                let tools: Vec<_> = tools.into_iter().collect();
                let remaining = self
                    .steps
                    .iter()
                    .filter(|s| !s.completed)
                    .map(|s| format!("{}. {}", s.step, s.text))
                    .collect::<Vec<_>>()
                    .join("\n");
                if tools.is_empty() {
                    return Some(format!("[EXECUTING PLAN]\n\nRemaining steps:\n{remaining}\n\nInclude a [DONE:n] tag only for steps already completed."));
                }
                let header = if tools.contains(&"edit") && tools.contains(&"write") {
                    "[EXECUTING PLAN - Full tool access enabled]"
                } else {
                    "[EXECUTING PLAN]"
                };
                Some(format!("{header}\n\nRemaining steps:\n{remaining}\n\nExecute each step in order.\nAfter completing a step, include a [DONE:n] tag in your response."))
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
            PlanMode::Execute => self.mark_completed(text, true),
        }
    }

    pub fn observe_tool_reply(&mut self, text: &str) -> bool {
        self.mode == PlanMode::Execute && self.mark_completed(text, false)
    }

    fn mark_completed(&mut self, text: &str, final_reply: bool) -> bool {
        static DONE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\[DONE\s*:?\s*([0-9]+)\]|\bDone\s*:\s*([0-9]+)\b|\bStep\s*([0-9]+)\s+(?:is\s+)?(?:done|complete|completed|finished)\b").unwrap()
        });
        let prose = plan_prose(text, false);
        if final_reply && whole_plan_complete(&prose) {
            for item in &mut self.steps {
                item.completed = true;
            }
            self.mode = PlanMode::Normal;
            return true;
        }
        let mut changed = false;
        for captures in DONE.captures_iter(&prose) {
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
