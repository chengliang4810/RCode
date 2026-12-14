use std::path::Path;

const PREAMBLE:&str = "You are a coding assistant running inside GCode, a coding agent harness. Help users inspect files, run commands, and modify code.";

#[cfg(windows)]
const SHELL: &str = "Execute PowerShell commands. Use PowerShell syntax on Windows.";
#[cfg(not(windows))]
const SHELL: &str = "Execute bash commands (ls, grep, find, etc.)";

const TOOLS: &[(&str,&str,&[&str])] = &[
    ("read","Read file contents",&["Use read to examine files instead of cat or sed."]),
    ("bash",SHELL,&[]),
    (
        "edit",
        "Make precise file edits with exact text replacement, including multiple disjoint edits in one call",
        &[
            "Use edit for targeted changes. Batch changes to one file in a single call.",
            "Each edits[].oldText must exactly and uniquely match the original file. Keep matches short and non-overlapping; merge nearby changes without including large unchanged regions.",
        ]
    ),
    ("write","Create or overwrite files",&["Use write only for new files or complete rewrites."]),
    ("grep","Search file contents for patterns (respects .gitignore)",&[]),
    ("find","Find files by glob pattern (respects .gitignore)",&[]),
    ("ls","List directory contents",&[]),
    ("subagent","Delegate tasks to subagents with independent context",&[
        "When the user requests delegation, call subagent before doing the delegated work. Put independent assignments in one tasks array, each with a self-contained prompt including the user's constraints. Report the children's actual results.",
    ]),
    ("todo","Manage a todo list",&[]),
];

pub fn system_prompt(cwd: &Path) -> String {
    system_prompt_for(cwd, |_| true)
}

pub fn system_prompt_for(cwd: &Path, enabled: impl Fn(&str) -> bool) -> String {
    request_prompt(
        cwd,
        "",
        "",
        "",
        None,
        TOOLS.iter().map(|t| t.0).filter(|name| enabled(name)),
    )
}

pub fn tool_order(name: &str) -> usize {
    TOOLS
        .iter()
        .position(|t| t.0 == name)
        .unwrap_or(TOOLS.len())
}

pub fn request_prompt<'a>(
    cwd: &Path,
    custom: &str,
    role: &str,
    context: &str,
    model: Option<(&str, Option<&str>)>,
    names: impl IntoIterator<Item = &'a str>,
) -> String {
    let mut prompt = if custom.is_empty() {
        default_prompt(names)
    } else {
        custom.to_owned()
    };
    for section in [role, context] {
        if !section.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(section);
        }
    }
    if let Some((name, provider)) = model {
        let name = crate::xml(name);
        let source = provider
            .map(|id| format!(" (provider: {})", crate::xml(id)))
            .unwrap_or_default();
        prompt.push_str(&format!(
            "\n\n<model>\nYou are powered by the model {name}{source}.\n</model>"
        ));
    }
    let cwd = crate::xml(&cwd.to_string_lossy().replace('\\', "/"));
    prompt.push_str(&format!("\n\n<cwd>\n{cwd}\n</cwd>"));
    if custom.is_empty() {
        prompt.push_str("\nHonor explicit user limits on tool use. When tools are disallowed, answer only from the conversation or explain what is unknown.");
    }
    prompt
}

fn default_prompt<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let mut tools = Vec::new();
    let mut rules = Vec::new();
    for name in names {
        if let Some(&(_, description, guidelines)) = TOOLS.get(tool_order(name)) {
            tools.push(format!("- {name}: {description}"));
            rules.extend_from_slice(guidelines);
        } else if name == "schedule_task" {
            tools.push(
                "- schedule_task: List projects and manage scheduled tasks for this assistant"
                    .into(),
            );
        } else if name == "question" {
            tools.push("- question: Ask the user for a decision or clarification and wait for their response".into());
        } else if name == "goal" {
            tools
                .push("- goal: Read or manage the session goal using the available actions".into());
        } else {
            tools.push(format!("- {}: MCP tool", crate::xml(name)));
        }
    }
    if tools.is_empty() {
        tools.push("(none)".into());
    } else {
        tools.push("\nAdditional tools may be available.".into());
    }
    rules.extend([
        "Be concise in your responses",
        "Show file paths clearly when working with files",
    ]);
    let tools = tools.join("\n");
    let rules = rules.join("\n- ");
    format!("{PREAMBLE}\n\n<tools>\n{tools}\n</tools>\n\n<rules>\n- {rules}\n</rules>")
}
