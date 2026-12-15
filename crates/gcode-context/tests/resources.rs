use gcode_context::{
    Catalog, HookEvent, HookInput, HookRegistry,
    MemoryScope::{Global, Project as ProjectScope},
    MemoryStore, Ponytail,
};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "gcode-context 测试 {}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir_all(path.join("repo/project")).unwrap();
        Self(path)
    }

    fn write(&self, file: &str, text: &str) -> PathBuf {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn load(&self, shared: bool) -> Catalog {
        Catalog::load(&self.0, &self.0.join("repo/project"), shared).unwrap()
    }
}

#[test]
fn memory_is_scoped_versioned_and_bounded() {
    let p = Project::new();
    let project = p.0.join("repo/project");
    let store = MemoryStore::open(&p.0, &project).unwrap();
    let other = MemoryStore::open(&p.0, &p.0.join("repo")).unwrap();
    assert_eq!(store.read(Global).unwrap(), None);
    let initial = p.load(true).memory;
    assert!(initial.contains("Global index does not exist yet"));
    assert!(initial.contains("Project index does not exist yet"));
    assert!(!store.path(ProjectScope).exists());
    store.save(Global, None, "只输出中文").unwrap();
    let partial = p.load(true).memory;
    assert!(!partial.contains("Global index does not exist yet"));
    assert!(partial.contains("Project index does not exist yet"));
    let lines = "工作树里的规则\n".repeat(201);
    store.save(ProjectScope, None, &lines).unwrap();
    assert_eq!(other.read(ProjectScope).unwrap(), None);
    assert_eq!(other.read(Global).unwrap().as_deref(), Some("只输出中文"));
    let prompt = p.load(true).prompt();
    assert!(!prompt.contains("index does not exist yet"));
    assert!(prompt.contains("只输出中文"));
    assert_eq!(prompt.matches("工作树里的规则").count(), 200);
    assert!(prompt.contains("truncated"));
    let original = store.read(ProjectScope).unwrap().unwrap();
    store.save(ProjectScope, Some(&original), "改动后").unwrap();
    assert_eq!(
        store
            .save(ProjectScope, Some(&original), "stale")
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert!(store.delete(ProjectScope, &original).is_err());
    assert_eq!(store.read(ProjectScope).unwrap().as_deref(), Some("改动后"));
    store.delete(ProjectScope, "改动后").unwrap();
    assert!(!store.path(ProjectScope).exists());
}

#[test]
fn linked_project_index_does_not_disclose_another_worktree() {
    let project = Project::new();
    let main = MemoryStore::open(&project.0, &project.0.join("repo")).unwrap();
    let worktree = MemoryStore::open(&project.0, &project.0.join("repo/project")).unwrap();
    main.save(Global, None, "global preference").unwrap();
    main.save(ProjectScope, None, "other worktree notes")
        .unwrap();
    let path = worktree.path(ProjectScope);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::hard_link(main.path(ProjectScope), &path).unwrap();
    let loaded = project.load(true);
    assert!(!loaded.prompt().contains("other worktree notes"));
    assert!(loaded.prompt().contains("global preference"));
    assert_eq!(loaded.diagnostics.len(), 1);
    assert_eq!(loaded.diagnostics[0].path, path);
    assert!(worktree.read(ProjectScope).is_err());
    assert!(worktree
        .save(ProjectScope, Some("other worktree notes"), "edit")
        .is_err());
    assert!(worktree
        .delete(ProjectScope, "other worktree notes")
        .is_err());
    fs::remove_file(path).unwrap();
    assert_eq!(
        main.read(ProjectScope).unwrap().as_deref(),
        Some("other worktree notes")
    );
}

#[cfg(unix)]
#[test]
fn redirected_configuration_root_cannot_read_or_update_memory() {
    let project = Project::new();
    let other = Project::new();
    let external = other.write(".gcode/memory/MEMORY.md", "unrelated notes");
    std::os::unix::fs::symlink(other.0.join(".gcode"), project.0.join(".gcode")).unwrap();
    let memory = MemoryStore::open(&project.0, &project.0.join("repo")).unwrap();
    assert!(!project.load(true).prompt().contains("unrelated notes"));
    assert!(memory.read(Global).is_err());
    assert!(memory.save(ProjectScope, None, "new entry").is_err());
    assert!(memory.delete(Global, "unrelated notes").is_err());
    assert_eq!(fs::read_to_string(external).unwrap(), "unrelated notes");
}

#[test]
fn long_memory_prompts_keep_complete_lines_and_preserve_the_full_index() {
    let project = Project::new();
    let store = MemoryStore::open(&project.0, &project.0.join("repo/project")).unwrap();
    let prefix = format!("{}\r\n", "甲".repeat(41)).repeat(199);
    let raw = format!(
        "\u{feff}{prefix}最后一行\r\n{}\r\n文件结尾",
        "资料".repeat(400_000)
    );
    store.save(Global, None, &raw).unwrap();
    let catalog = project.load(true);
    assert!(catalog.diagnostics.is_empty());
    assert!(catalog
        .memory
        .contains("最后一行\n[Memory index truncated."));
    assert!(!catalog.memory.contains(['\r', '\u{feff}', '资']));
    assert!(store.read(Global).unwrap().unwrap().ends_with("文件结尾"));
    assert_eq!(fs::read_to_string(store.path(Global)).unwrap(), raw);
    let exact = format!("{}\n", "x".repeat(24_999));
    store.save(ProjectScope, None, &exact).unwrap();
    let memory = project.load(true).memory;
    assert_eq!(memory.matches("Memory index truncated").count(), 1);
    assert!(memory.contains(&exact));
}

#[test]
fn invalid_optional_resources_leave_unrelated_context_intact() {
    let p = Project::new();
    p.write(".gcode/hooks.json", "invalid");
    p.write(".gcode/memory/MEMORY.md", "global notes");
    let store = MemoryStore::open(&p.0, &p.0.join("repo/project")).unwrap();
    fs::create_dir_all(store.path(ProjectScope)).unwrap();
    let catalog = p.load(true);
    assert_eq!(catalog.diagnostics.len(), 2);
    assert!(catalog.prompt().contains("global notes"));
    assert!(!catalog.prompt().contains("Project index: "));
}

#[tokio::test]
#[ignore = "requires original pinned upstream skill files under GCODE_CONTEXT_UPSTREAM"]
async fn upstream_guidance_survives_restore_and_child_dispatch() {
    let p = Project::new();
    let upstream = PathBuf::from(std::env::var_os("GCODE_CONTEXT_UPSTREAM").unwrap());
    let superpowers = upstream.join(gcode_context::hooks::SUPERPOWERS_COMMIT);
    let ponytail = upstream.join(gcode_context::hooks::PONYTAIL_COMMIT);
    for (root, name) in [(&superpowers, "using-superpowers"), (&ponytail, "ponytail")] {
        let path = format!("skills/{name}/SKILL.md");
        p.write(
            &format!(".gcode/{path}"),
            &fs::read_to_string(root.join(path)).unwrap(),
        );
    }
    p.write(
        ".gcode/hooks.json",
        &json!({
            "superpowers":{"root":superpowers},"ponytail":{"root":ponytail}
        })
        .to_string(),
    );
    let catalog = p.load(true);
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
    assert!(catalog.skills.contains_key("using-superpowers"));
    assert!(catalog.skills.contains_key("ponytail"));
    let cancel = AtomicBool::new(false);
    for event in [
        HookEvent::Start,
        HookEvent::Resume,
        HookEvent::Submitted,
        HookEvent::Restored,
        HookEvent::Child,
    ] {
        for level in [
            None,
            Some(Ponytail::Lite),
            Some(Ponytail::Full),
            Some(Ponytail::Ultra),
        ] {
            let output = catalog
                .hooks
                .run(
                    &HookInput {
                        events: &[event],
                        ..request(level)
                    },
                    &cancel,
                )
                .await;
            assert!(output.errors.is_empty(), "{:?}", output.errors);
            assert_eq!(output.context.matches("<superpowers>").count(), 1);
            assert!(output.context.contains("subagent for Task"));
            if let Some(level) = level {
                assert_eq!(
                    output
                        .context
                        .matches(&format!("<ponytail mode=\"{}\">", level.as_str()))
                        .count(),
                    1
                );
            } else {
                assert!(!output.context.contains("<ponytail "));
            }
        }
    }
}

fn request(ponytail: Option<Ponytail>) -> HookInput<'static> {
    HookInput {
        session_id: "abc",
        prompt: "确认",
        events: &[HookEvent::Submitted, HookEvent::Child, HookEvent::Start],
        ponytail,
    }
}

#[tokio::test]
async fn hooks_scope_dispatch_and_reinject_once_per_request() {
    let p = Project::new();
    let project = p.0.join("repo/project");
    let script = if cfg!(windows) {
        r#"$data=[Console]::In.ReadToEnd() | ConvertFrom-Json; Write-Output "$($data.Prompt) $($data.SessionID) $env:GCODE_HOOK_EVENT""#
    } else {
        r#"cat; echo "$GCODE_SESSION_ID $GCODE_HOOK_EVENT""#
    };
    let config = json!({
        "hooks":[
            {"name":"on-submit","scope":"project","project":project,"events":["submitted","start"],"command":script,"timeout":"20s"},
            {"id":"shared","events":["start","child"],"command":"echo first","timeout":"20s"},
            {"id":"shared","events":["start"],"command":"echo duplicate"},
            {"command":"echo never","enabled":false}
        ],
        "superpowers":{"enabled":true},"ponytail":{"enabled":true}
    });
    p.write(".gcode/hooks.json", &config.to_string());
    p.write(
        ".gcode/superpowers/skills/using-superpowers/SKILL.md",
        "---\ndescription: workflow\n---\nStart your workflow",
    );
    p.write(".gcode/ponytail/skills/ponytail/SKILL.md", "Brevity");
    p.write(
        "repo/project/.agents/hooks.json",
        r#"{"hooks":[{"command":"echo untrusted"}]}"#,
    );
    let catalog = p.load(true);
    let cancel = AtomicBool::new(false);
    let out = catalog
        .hooks
        .run(&request(Some(Ponytail::Ultra)), &cancel)
        .await;
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(out.context.contains("确认"));
    assert!(out.context.contains("abc submitted"));
    assert_eq!(out.context.matches("first").count(), 1);
    assert_eq!(out.context.matches("Start your workflow").count(), 1);
    assert!(out.context.contains(r#"<ponytail mode="ultra">"#));
    assert!(
        !out.context.contains("duplicate")
            && !out.context.contains("never")
            && !out.context.contains("untrusted")
    );
    let other = HookRegistry::load(&p.0, &p.0.join("repo")).unwrap();
    let out = other
        .run(
            &HookInput {
                events: &[HookEvent::Restored, HookEvent::Submitted],
                ..request(None)
            },
            &cancel,
        )
        .await;
    assert!(out.errors.is_empty());
    assert!(!out.context.contains("abc") && !out.context.contains("<ponytail"));
    assert_eq!(out.context.matches("<superpowers>").count(), 1);
}

#[tokio::test]
async fn hooks_cancel_time_out_and_limit_output_without_losing_successful_results() {
    let p = Project::new();
    let wait = if cfg!(windows) {
        "Start-Sleep -Seconds 10"
    } else {
        "sleep 10"
    };
    p.write(
        ".gcode/hooks.json",
        &json!({"hooks":[
            {"name":"short","command":wait,"timeout":"25ms"},
            {"name":"big","command":"echo oversized","max_output":2,"timeout":"20s"},
            {"name":"keep","command":"echo successful","timeout":"20s"},
            {"name":"abort","events":["resume"],"command":wait}
        ]})
        .to_string(),
    );
    let catalog = p.load(true);
    let cancel = AtomicBool::new(false);
    let out = catalog.hooks.run(&request(None), &cancel).await;
    assert_eq!(out.context, "successful", "{:?}", out.errors);
    assert_eq!(out.errors.len(), 2);
    assert!(out.errors[0].contains("timed out"));
    assert!(out.errors[1].contains("limit exceeded"));
    p.write(
        ".gcode/hooks.json",
        &json!({"hooks":[{"command":wait,"events":["resume"]}]}).to_string(),
    );
    let hooks = p.load(true).hooks;
    let input = HookInput {
        events: &[HookEvent::Resume],
        ..request(None)
    };
    let (out, _) = tokio::join!(hooks.run(&input, &cancel), async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        cancel.store(true, Ordering::Release);
    });
    assert!(out.cancelled);
    assert!(out.errors[0].contains("cancelled"));
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn instruction_sources_are_ordered_and_scoped_to_the_open_directory() {
    let p = Project::new();
    p.write(".gcode/AGENTS.md", "\u{feff}User\n");
    p.write("repo/AGENTS.md", "Ignored");
    let path = p.write("repo/project/AGENTS.md", "Project");
    let prompt = p.load(true).prompt();
    assert!(prompt.starts_with("<addendum>\nUser\n</addendum>\n\n<project_context>"));
    assert!(prompt.contains(&format!(
        "<project_instructions path=\"{}\">\nProject\n",
        std::path::absolute(path).unwrap().display()
    )));
    assert!(!prompt.contains("Ignored"));
    p.write("repo/project/AGENTS.override.md", "OverrideOnly");
    let catalog = p.load(true);
    for prompt in [catalog.prompt(), catalog.child_prompt(true, true)] {
        assert!(prompt.contains("OverrideOnly"));
        assert!(!prompt.contains("AGENTS.md\""));
        assert!(prompt.contains("User"));
    }
    let child = catalog.child_prompt(false, true);
    assert!(child.contains("User"));
    assert!(!child.contains("<memory>") && !child.contains("<project_context>"));
    p.write("repo/project/AGENTS.override.md", "  ");
    assert!(!p.load(true).prompt().contains("<project_context>"));
    let same = p.0.join(".gcode");
    assert_eq!(
        Catalog::load(&p.0, &same, true)
            .unwrap()
            .prompt()
            .matches("\nUser\n")
            .count(),
        1
    );
    assert!(Catalog::load(&p.0, Path::new(""), true).is_err());
}

#[test]
fn skills_prioritize_project_then_user_then_shared_without_parent_search() {
    let p = Project::new();
    for (dir, source) in [
        ("repo/project/.agents/skills/group/demo", "project"),
        ("repo/project/.agents/skills/group/demo/child", "child"),
        ("repo/project/.agents/skills/.secret", "secret"),
        ("repo/project/.agents/skills/node_modules/mod", "dependency"),
        ("repo/project/.agents/skills/ignoreme", "ignored"),
        ("repo/.agents/skills/parent", "parent"),
        (".gcode/skills/demo", "user"),
        (".agents/skills/demo", "shared"),
        (".agents/skills/external", "external"),
    ] {
        p.write(
            &format!("{dir}/SKILL.md"),
            &format!("---\ndescription: {source}\n---\nprivate contents"),
        );
    }
    p.write("repo/project/.agents/skills/.fdignore", "ignoreme/\n");
    let catalog = p.load(true);
    assert!(catalog.diagnostics.is_empty());
    assert_eq!(catalog.skills.len(), 2);
    assert_eq!(catalog.skills["demo"].description, "project");
    assert!(catalog.skills.contains_key("external"));
    assert_eq!(p.load(false).skills.len(), 1);
    fs::remove_file(p.0.join("repo/project/.agents/skills/group/demo/SKILL.md")).unwrap();
    let updated = p.load(false);
    assert_eq!(updated.skills["demo"].description, "user");
    assert!(updated.skills.contains_key("child"));
}

#[test]
fn manual_skills_read_current_body_without_injecting_it_in_system_prompt() {
    let p = Project::new();
    let path = p.write(
        ".gcode/skills/private/SKILL.md",
        "---\ndescription: manual\ndisable-model-invocation: true\n---\nbody",
    );
    p.write(
        ".gcode/skills/xml/SKILL.md",
        "\u{feff}---\r\nname: 'a&b'\r\ndescription: >-\r\n  use\r\n  <task>\r\n---\r\nbody",
    );
    p.write(
        ".gcode/skills/bad/SKILL.md",
        "---\ndescription: [\n---\nbody",
    );
    p.write(".gcode/skills/invalid/SKILL.md", "missing header");
    let catalog = p.load(true);
    assert_eq!(catalog.diagnostics.len(), 2);
    let prompt = catalog.prompt();
    assert!(prompt.contains("<name>a&amp;b</name>"));
    assert!(prompt.contains("<description>use &lt;task&gt;</description>"));
    assert!(!prompt.contains("manual"));
    assert!(!prompt.contains("body"));
    fs::write(
        &path,
        "---\ndescription: manual\ndisable-model-invocation: true\n---\nUpdated body",
    )
    .unwrap();
    assert!(catalog.skills["private"]
        .invoke(" run ")
        .unwrap()
        .ends_with("Updated body\n</skill>\n\nrun"));
    fs::remove_file(path).unwrap();
    assert!(catalog.skills["private"].invoke("").is_err());
}

#[test]
fn refreshing_templates_preserves_literal_arguments_and_updates_selection() {
    let p = Project::new();
    p.write(".gcode/prompts/review.md", "fallback");
    p.write(".agents/prompts/never.md", "ignored");
    p.write("repo/project/.agents/prompts/nested/never.md", "ignored");
    p.write(".gcode/prompts/title.md", &"测".repeat(61));
    let path=p.write("repo/project/.agents/prompts/review.md","---\ndescription: \"Review code\"\nargument-hint: <file>\n---\n$1|$2|$3|$4|$@|$ARGUMENTS|$");
    let catalog = p.load(true);
    assert_eq!(catalog.templates.len(), 2);
    assert_eq!(
        catalog.templates["title"].description,
        format!("{}...", "测".repeat(60))
    );
    let review = &catalog.templates["review"];
    let selected = gcode_context::TemplateSelection {
        name: review.name.clone(),
        path: review.path.clone(),
        arguments: "abc".into(),
        preview: Some(review.expand("abc")),
    };
    assert_eq!(review.description, "Review code");
    assert_eq!(review.argument_hint.as_deref(), Some("<file>"));
    assert_eq!(
        review.expand(r#""x \"y\"" '' don't '$2'"#),
        r#"x "y"||don't|$2|x "y"  don't $2|x "y"  don't $2|$"#
    );
    fs::write(
        &path,
        "$1|$2|${2:-missing}|${@:2:2}|${@:1:0}|${ARGUMENTS:-$1}",
    )
    .unwrap();
    let refreshed = p.load(false);
    let selected = selected.refresh(&refreshed).unwrap();
    assert_eq!(selected.arguments, "abc");
    assert!(selected.preview.is_none());
    let template = &refreshed.templates["review"];
    assert_eq!(template.argument_hint, None);
    assert_eq!(template.expand("a '' c d"), "a||missing| c||a  c d");
    assert_eq!(template.expand(""), "||missing|||$1");
    assert_eq!(template.expand("'abc def"), "'abc|def|def|def||'abc def");
    fs::remove_file(path).unwrap();
    assert_eq!(p.load(true).templates["review"].content, "fallback");
    assert!(selected.refresh(&p.load(true)).is_none());
}
