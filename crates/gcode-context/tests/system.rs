use gcode_context::{request_prompt, system_prompt, system_prompt_for};
use std::path::Path;

#[test]
fn base_instructions_follow_upstream_section_and_tool_order() {
    let cwd = Path::new(r"workspace\测试 path");
    let prompt = system_prompt(cwd);
    let shell = if cfg!(windows) {
        "Execute PowerShell commands. Use PowerShell syntax on Windows."
    } else {
        "Execute bash commands (ls, grep, find, etc.)"
    };
    assert_eq!(prompt,format!("You are a coding assistant running inside GCode, a coding agent harness. Help users inspect files, run commands, and modify code.

<tools>
- read: Read file contents
- bash: {shell}
- edit: Make precise file edits with exact text replacement, including multiple disjoint edits in one call
- write: Create or overwrite files
- grep: Search file contents for patterns (respects .gitignore)
- find: Find files by glob pattern (respects .gitignore)
- ls: List directory contents
- subagent: Delegate tasks to subagents with independent context
- todo: Manage a todo list

Additional tools may be available.
</tools>

<rules>
- Use read to examine files instead of cat or sed.
- Use edit for targeted changes. Batch changes to one file in a single call.
- Each edits[].oldText must exactly and uniquely match the original file. Keep matches short and non-overlapping; merge nearby changes without including large unchanged regions.
- Use write only for new files or complete rewrites.
- When the user requests delegation, call subagent before doing the delegated work. Put independent assignments in one tasks array, each with a self-contained prompt including the user's constraints. Report the children's actual results.
- Be concise in your responses
- Show file paths clearly when working with files
</rules>

<cwd>
workspace/测试 path
</cwd>
Honor explicit user limits on tool use. When tools are disallowed, answer only from the conversation or explain what is unknown."));
}

#[test]
fn tool_limits_belong_only_to_the_default_instructions() {
    let cwd = Path::new("workspace");
    let disabled = system_prompt_for(cwd, |_| false);
    assert!(disabled.contains("<tools>\n(none)\n</tools>"));
    assert!(disabled.ends_with("</cwd>\nHonor explicit user limits on tool use. When tools are disallowed, answer only from the conversation or explain what is unknown."));
    let custom = request_prompt(
        cwd,
        "Custom instructions",
        "",
        "Project context",
        None,
        ["read"],
    );
    assert_eq!(
        custom,
        "Custom instructions\n\nProject context\n\n<cwd>\nworkspace\n</cwd>"
    );
}

#[test]
fn plan_children_never_advertise_mutation_or_delegation() {
    let prompt = system_prompt_for(Path::new("a&b"), |name| {
        !matches!(name, "write" | "edit" | "subagent")
    });
    assert!(prompt.contains("<cwd>\na&amp;b\n</cwd>"));
    for text in [
        "- write:",
        "- edit:",
        "subagent",
        "Use write",
        "Use edit",
        "oldText",
    ] {
        assert!(!prompt.contains(text), "{text}");
    }
    assert!(prompt.contains("- bash:"));
    assert!(prompt.contains("- todo:"));
}
