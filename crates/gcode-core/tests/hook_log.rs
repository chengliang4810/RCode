mod common;

use common::{receive, respond, Project};
use gcode_agent::Delivery;
use gcode_ai::Message;
use gcode_core::{runtime_log, Submission};
use serde_json::json;
use std::{fs, io};

#[tokio::test]
async fn runtime_log_contains_only_hook_event_and_failure_category() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let path = project.0.join(".gcode/hooks.json");
    let sid = app.sessions.create(&project.0)?.header().id.clone();
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for _ in 0..3 {
            let (socket, request) = receive(&listener)?;
            let system = request["messages"][0]["content"].as_str().unwrap();
            assert!(!system.contains("private-output"));
            respond(socket, json!({"content":"done"}))?;
        }
        Ok(())
    });
    #[cfg(windows)]
    let fail = "[Console]::Error.WriteLine('private-output'); exit 17";
    #[cfg(not(windows))]
    let fail = "echo private-output >&2; exit 17";
    #[cfg(windows)]
    let slow = "Start-Sleep -Seconds 4";
    #[cfg(not(windows))]
    let slow = "sleep 4";
    let config = json!({"hooks":[
        {"name":"private-name","events":["start"],"command":fail},
        {"name":"private-name-2","events":["resume"],"command":"echo private-output","max_output":2},
        {"name":"private-name-3","events":["submitted"],"command":slow,"timeout":"100ms"}
    ]});
    fs::write(&path, config.to_string())?;
    for index in 0..3 {
        if index == 2 {
            fs::write(&path, "invalid private-configuration")?;
        }
        let submission = Submission {
            session: app.sessions.resume(&sid)?,
            connection: "connection".into(),
            model: "vendor/model".into(),
            effort: None,
            input: Message::User {
                text: "private-prompt".into(),
                images: vec![],
            },
            delivery: Delivery::Steer,
        };
        app.submit(submission, |_| {}).await?;
    }
    server.await??;
    let logs = runtime_log::locations(&app.sessions.data_dir())?;
    assert_eq!(logs.len(), 1);
    let log = fs::read_to_string(&logs[0])?;
    let events: Vec<_> = log
        .lines()
        .map(|line| {
            let mut fields = line.split(' ');
            assert_eq!(fields.next(), Some("4743400002"));
            assert!(fields.next().unwrap().parse::<u64>().is_ok());
            let event = fields.next().unwrap();
            assert_eq!(fields.next(), None);
            event
        })
        .collect();
    assert_eq!(
        events,
        [
            "Started",
            "HookFailed.Submitted.Timeout",
            "HookFailed.Start.Execution",
            "ManualCompleted",
            "HookFailed.Submitted.Timeout",
            "HookFailed.Resume.OutputLimit",
            "ManualCompleted",
            "HookFailed.Context.Configuration",
            "ManualCompleted",
        ]
    );
    Ok(())
}
