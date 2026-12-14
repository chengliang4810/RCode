use chrono::DateTime;
use gcode_automation::{Schedule, Scheduler, SessionPolicy, Status, Task};
use std::{fs, path::PathBuf, sync::atomic::Ordering};

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "gcode-automation-{:032x}",
            getrandom::u64().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn task(&self, id: &str, schedule: Schedule) -> Task {
        Task {
            id: id.into(),
            name: "test".into(),
            project: self.0.clone(),
            model: "model".into(),
            effort: None,
            prompt: "check".into(),
            timezone: "Asia/Shanghai".into(),
            schedule,
            session: SessionPolicy::New,
            enabled: true,
        }
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn time(t: &str) -> i64 {
    DateTime::parse_from_rfc3339(t).unwrap().timestamp()
}

#[test]
fn wall_clock_skips_gaps_and_runs_only_first_repeated_slot() {
    let cases = [
        (
            "America/New_York",
            "30 2 * * *",
            "2026-03-08T06:59:00Z",
            "2026-03-08T07:00:00Z",
        ),
        (
            "America/New_York",
            "30 1 * * *",
            "2026-11-01T04:00:00Z",
            "2026-11-01T05:30:00Z",
        ),
        (
            "America/New_York",
            "30 1 * * *",
            "2026-11-01T06:01:00Z",
            "2026-11-02T06:30:00Z",
        ),
        (
            "America/New_York",
            "*/15 * * * *",
            "2026-11-01T05:45:00Z",
            "2026-11-01T07:00:00Z",
        ),
        (
            "Europe/Berlin",
            "30 2 * * *",
            "2026-10-25T00:00:00Z",
            "2026-10-25T00:30:00Z",
        ),
        (
            "Asia/Shanghai",
            "0,15 9 * NOV MON-FRI",
            "2026-11-18T00:00:00Z",
            "2026-11-18T01:00:00Z",
        ),
        (
            "UTC",
            "0 9 29 2 *",
            "2026-11-18T00:00:00Z",
            "2028-02-29T09:00:00Z",
        ),
    ];
    for (zone, cron, start, end) in cases {
        assert_eq!(
            Schedule::Cron(cron.into())
                .next_after(time(start), zone)
                .unwrap(),
            Some(time(end)),
            "{zone} {cron} {start}"
        );
    }
    for expr in [
        "* * * *",
        "*/0 * * * *",
        "0 9 31 2 *",
        "0 9 * * 2-1",
        "60 9 * * *",
    ] {
        assert!(Schedule::Cron(expr.into()).next_after(0, "UTC").is_err());
    }
    assert!(Schedule::Interval(60)
        .next_after(0, "Invalid/Zone")
        .is_err());
}

#[test]
fn late_stop_cannot_cancel_a_new_run_and_interval_starts_on_completion() {
    let dir = Directory::new();
    let mut scheduler = Scheduler::open(&dir.0, 0).unwrap();
    assert!(Scheduler::open(&dir.0, 0).is_err());
    scheduler
        .save(dir.task("a", Schedule::Interval(60)), 0)
        .unwrap();
    assert!(scheduler.claim_due(59).unwrap().is_none());
    let first = scheduler.claim_due(60).unwrap().unwrap();
    assert!(scheduler.claim_due(60).unwrap().is_none());
    assert!(scheduler.run_now("a", 61).is_err());
    scheduler.bind_session("a", &first.run.id, "saved").unwrap();
    assert!(scheduler
        .bind_session("a", &first.run.id, "unrelated")
        .is_err());
    scheduler
        .finish("a", &first.run.id, Status::Failed, 80)
        .unwrap();
    assert_eq!(scheduler.next_wake(), Some(140));
    let second = scheduler.claim_due(140).unwrap().unwrap();
    assert!(scheduler.stop("a", &first.run.id).is_err());
    assert!(scheduler.stop("b", &second.run.id).is_err());
    assert!(!second.cancelled.load(Ordering::Acquire));
    scheduler.stop("a", &second.run.id).unwrap();
    assert!(second.cancelled.load(Ordering::Acquire));
    assert!(scheduler.run_now("a", 145).is_err());
    scheduler
        .finish("a", &second.run.id, Status::Completed, 148)
        .unwrap();
    assert_eq!(scheduler.runs()[1].status, Status::Stopped);
    let third = scheduler.run_now("a", 149).unwrap();
    scheduler.set_enabled("a", false, 150).unwrap();
    assert!(third.cancelled.load(Ordering::Acquire));
    scheduler
        .finish("a", &third.run.id, Status::Stopped, 151)
        .unwrap();
    assert_eq!(scheduler.next_wake(), None);
    scheduler.set_enabled("a", true, 152).unwrap();
    assert_eq!(scheduler.next_wake(), Some(212));
    scheduler.remove("a").unwrap();
    assert!(scheduler.jobs().is_empty());
}

#[test]
fn restart_skips_offline_and_never_replays_accepted_runs() {
    let dir = Directory::new();
    let mut scheduler = Scheduler::open(&dir.0, 0).unwrap();
    scheduler
        .save(dir.task("a", Schedule::Interval(60)), 0)
        .unwrap();
    scheduler
        .save(dir.task("b", Schedule::Once(85)), 0)
        .unwrap();
    let mut once = dir.task("c", Schedule::Once(61));
    once.session = SessionPolicy::Continue("prior".into());
    scheduler.save(once, 0).unwrap();
    let run = scheduler.claim_due(60).unwrap().unwrap();
    let once = scheduler.claim_due(61).unwrap().unwrap();
    assert_eq!(once.run.session_id.as_deref(), Some("prior"));
    drop(scheduler);
    assert!(run.cancelled.load(Ordering::Acquire));
    let mut scheduler = Scheduler::open(&dir.0, 1000).unwrap();
    assert_eq!(scheduler.runs().len(), 2);
    assert!(scheduler
        .runs()
        .iter()
        .all(|r| r.status == Status::Interrupted));
    assert!(scheduler.claim_due(1000).unwrap().is_none());
    assert_eq!(scheduler.next_wake(), Some(1060));
    assert!(!scheduler.jobs()["b"].task.enabled);
    assert!(!scheduler.jobs()["c"].task.enabled);
}

#[test]
fn failed_persistence_does_not_claim_or_cancel_and_invalid_rules_are_isolated() {
    let dir = Directory::new();
    let mut scheduler = Scheduler::open(&dir.0, 0).unwrap();
    scheduler
        .save(dir.task("unsupported", Schedule::Interval(60)), 0)
        .unwrap();
    scheduler
        .save(dir.task("a", Schedule::Interval(60)), 0)
        .unwrap();
    scheduler
        .save(dir.task("b", Schedule::Cron("0 9 * * *".into())), 0)
        .unwrap();
    let temp = dir.0.join("automation.json.new");
    fs::create_dir(&temp).unwrap();
    assert!(scheduler.claim_due(60).is_err());
    assert!(scheduler.runs().is_empty());
    fs::remove_dir(&temp).unwrap();
    let run = scheduler.claim_due(60).unwrap().unwrap();
    fs::create_dir(&temp).unwrap();
    assert!(scheduler.stop("a", &run.run.id).is_err());
    assert!(!run.cancelled.load(Ordering::Acquire));
    fs::remove_dir(&temp).unwrap();
    drop(scheduler);
    let path = dir.0.join("automation.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data["jobs"]["b"]["task"]["schedule"]["cron"] = "bad".into();
    let unsupported = serde_json::json!({"other":"later"});
    data["jobs"]["unsupported"]["task"]["schedule"] = unsupported.clone();
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let mut scheduler = Scheduler::open(&dir.0, 200).unwrap();
    assert!(scheduler.jobs()["b"].error.is_some());
    assert!(!scheduler.jobs()["b"].task.enabled);
    assert!(scheduler.jobs()["unsupported"].error.is_some());
    assert_eq!(
        scheduler.jobs()["unsupported"].task.schedule,
        Schedule::Invalid(unsupported)
    );
    assert_eq!(scheduler.claim_due(260).unwrap().unwrap().task.id, "a");
}

#[test]
fn repeated_local_slot_is_not_dispatched_from_a_restored_deadline() {
    let dir = Directory::new();
    let first = time("2026-11-01T05:30:00Z");
    let repeated = time("2026-11-01T06:30:00Z");
    let tomorrow = time("2026-11-02T06:30:00Z");
    let mut scheduler = Scheduler::open(&dir.0, first - 60).unwrap();
    for (id, rule) in [
        ("a", Schedule::Cron("30 1 * * *".into())),
        (
            "b",
            Schedule::Calendar {
                times: vec!["01:30".into()],
                weekdays: (0..7).collect(),
            },
        ),
    ] {
        let mut task = dir.task(id, rule);
        task.timezone = "America/New_York".into();
        scheduler.save(task, first - 60).unwrap();
        let run = scheduler.claim_due(first + 7).unwrap().unwrap();
        scheduler
            .finish(id, &run.run.id, Status::Completed, first + 12)
            .unwrap();
    }
    scheduler
        .save(dir.task("c", Schedule::Interval(60)), repeated - 60)
        .unwrap();
    drop(scheduler);
    let path = dir.0.join("automation.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for id in ["a", "b"] {
        state["jobs"][id]["nextAt"] = repeated.into();
    }
    fs::write(path, serde_json::to_vec(&state).unwrap()).unwrap();
    let mut scheduler = Scheduler::open(&dir.0, repeated - 20).unwrap();
    let due = scheduler.claim_due(repeated).unwrap().unwrap();
    assert_eq!(due.task.id, "c");
    assert_eq!(scheduler.runs().len(), 3);
    assert_eq!(scheduler.next_wake(), Some(tomorrow));
    assert!(scheduler.claim_due(repeated).unwrap().is_none());
    assert_eq!(scheduler.claim_due(tomorrow).unwrap().unwrap().task.id, "a");
}

#[test]
fn mistyped_rule_fields_survive_restart_without_blocking_healthy_jobs() {
    let dir = Directory::new();
    let mut scheduler = Scheduler::open(&dir.0, 0).unwrap();
    for id in ["zone", "deadline", "healthy"] {
        scheduler
            .save(dir.task(id, Schedule::Interval(60)), 0)
            .unwrap();
    }
    drop(scheduler);
    let path = dir.0.join("automation.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["jobs"]["zone"]["task"]["timezone"] = 42.into();
    state["jobs"]["deadline"]["nextAt"] = "tomorrow".into();
    fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    for now in [1, 2] {
        let mut scheduler = Scheduler::open(&dir.0, now).unwrap();
        for id in ["zone", "deadline"] {
            let job = &scheduler.jobs()[id];
            assert!(!job.task.enabled && job.next_at.is_none() && job.error.is_some());
            assert!(scheduler.set_enabled(id, true, now).is_err());
            assert!(scheduler.run_now(id, now).is_err());
            let restored: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(restored["jobs"][id]["invalidDefinition"], state["jobs"][id]);
        }
    }
    let mut scheduler = Scheduler::open(&dir.0, 3).unwrap();
    assert_eq!(scheduler.claim_due(60).unwrap().unwrap().task.id, "healthy");
    scheduler
        .save(dir.task("zone", Schedule::Interval(60)), 61)
        .unwrap();
    assert_eq!(scheduler.claim_due(121).unwrap().unwrap().task.id, "zone");
}

#[test]
fn incomplete_rules_do_not_prevent_recovery_of_unrelated_tasks() {
    let dir = Directory::new();
    let mut scheduler = Scheduler::open(&dir.0, 0).unwrap();
    for id in ["a", "b", "c", "d"] {
        scheduler
            .save(dir.task(id, Schedule::Interval(60)), 0)
            .unwrap();
    }
    drop(scheduler);
    let path = dir.0.join("automation.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["jobs"]["a"]["task"]
        .as_object_mut()
        .unwrap()
        .remove("timezone");
    state["jobs"]["b"]["task"]
        .as_object_mut()
        .unwrap()
        .remove("schedule");
    state["jobs"]["c"]["task"]["timezone"] = "not/a/zone".into();
    fs::write(path, serde_json::to_vec(&state).unwrap()).unwrap();
    let mut scheduler = Scheduler::open(&dir.0, 15).unwrap();
    for id in ["a", "b", "c"] {
        let job = &scheduler.jobs()[id];
        assert!(job.error.is_some());
        assert!(!job.task.enabled);
        assert_eq!(job.next_at, None);
    }
    assert_eq!(scheduler.claim_due(60).unwrap().unwrap().task.id, "d");
}

#[test]
fn editing_an_interval_keeps_the_completion_deadline_and_commits_pause_before_stop() {
    let dir = Directory::new();
    let mut scheduler = Scheduler::open(&dir.0, 0).unwrap();
    let mut task = dir.task("editing", Schedule::Interval(60));
    scheduler.save(task.clone(), 0).unwrap();
    let first = scheduler.claim_due(60).unwrap().unwrap();
    scheduler
        .finish("editing", &first.run.id, Status::Completed, 111)
        .unwrap();
    task.name = "renamed".into();
    scheduler.save(task.clone(), 150).unwrap();
    assert_eq!(scheduler.next_wake(), Some(171));
    let run = scheduler.claim_due(171).unwrap().unwrap();
    task.prompt = "next prompt".into();
    task.enabled = false;
    let tmp = dir.0.join("automation.json.new");
    fs::create_dir(&tmp).unwrap();
    assert!(scheduler.save(task.clone(), 172).is_err());
    assert!(!run.cancelled.load(Ordering::Acquire));
    assert_eq!(scheduler.jobs()["editing"].task, run.task);
    fs::remove_dir(tmp).unwrap();
    scheduler.save(task.clone(), 173).unwrap();
    assert!(run.cancelled.load(Ordering::Acquire));
    assert_eq!(scheduler.runs().last().unwrap().status, Status::Stopping);
    scheduler
        .finish("editing", &run.run.id, Status::Failed, 175)
        .unwrap();
    drop(scheduler);
    let scheduler = Scheduler::open(&dir.0, 500).unwrap();
    assert_eq!(scheduler.jobs()["editing"].task, task);
    assert_eq!(scheduler.next_wake(), None);
    assert_eq!(scheduler.runs().last().unwrap().status, Status::Stopped);
}

#[test]
fn pause_is_durable_before_cancellation_and_restart_does_not_replay_a_queued_run() {
    let dir = Directory::new();
    let mut scheduler = Scheduler::open(&dir.0, 0).unwrap();
    scheduler
        .save(dir.task("paused", Schedule::Interval(60)), 0)
        .unwrap();
    scheduler
        .save(dir.task("queued", Schedule::Interval(60)), 0)
        .unwrap();
    let active = scheduler.run_now("paused", 10).unwrap();
    let tmp = dir.0.join("automation.json.new");
    fs::create_dir(&tmp).unwrap();
    assert!(scheduler.set_enabled("paused", false, 11).is_err());
    assert!(scheduler.jobs()["paused"].task.enabled);
    assert!(!active.cancelled.load(Ordering::Acquire));
    fs::remove_dir(&tmp).unwrap();
    scheduler.set_enabled("paused", false, 12).unwrap();
    assert!(active.cancelled.load(Ordering::Acquire));
    scheduler.enqueue("queued", 13).unwrap();
    let queued = scheduler.runs().last().unwrap().id.clone();
    drop(scheduler);
    let mut scheduler = Scheduler::open(&dir.0, 180).unwrap();
    assert!(scheduler.claim_due(180).unwrap().is_none());
    assert_eq!(scheduler.runs().len(), 2);
    assert!(scheduler
        .runs()
        .iter()
        .all(|run| run.status == Status::Interrupted && run.finished_at == Some(180)));
    assert!(!scheduler.jobs()["paused"].task.enabled);
    assert_eq!(scheduler.jobs()["paused"].next_at, None);
    let next = scheduler.claim_due(240).unwrap().unwrap();
    assert_eq!(next.task.id, "queued");
    assert_ne!(next.run.id, queued);
    assert!(scheduler.stop("queued", &queued).is_err());
    assert!(!next.cancelled.load(Ordering::Acquire));
}

#[test]
fn restored_fold_after_other_slots_and_manual_run_is_not_replayed() {
    let dir = Directory::new();
    let first = time("2026-11-01T05:00:00Z");
    let mut scheduler = Scheduler::open(&dir.0, first - 60).unwrap();
    let mut task = dir.task("a", Schedule::Cron("*/30 * * * *".into()));
    task.timezone = "America/New_York".into();
    scheduler.save(task, first - 60).unwrap();
    for offset in [0, 1800] {
        let run = scheduler.claim_due(first + offset).unwrap().unwrap();
        scheduler
            .finish("a", &run.run.id, Status::Completed, first + offset + 5)
            .unwrap();
    }
    let manual = scheduler.run_now("a", first + 2400).unwrap();
    scheduler
        .finish("a", &manual.run.id, Status::Completed, first + 2405)
        .unwrap();
    assert_eq!(scheduler.next_wake(), Some(first + 7200));
    drop(scheduler);
    let path = dir.0.join("automation.json");
    for offset in [3600, 5400] {
        let mut state: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        state["jobs"]["a"]["nextAt"] = (first + offset).into();
        fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
        let mut reopened = Scheduler::open(&dir.0, first + offset - 15).unwrap();
        assert!(reopened.claim_due(first + offset).unwrap().is_none());
        assert_eq!(reopened.runs().len(), 3);
        assert_eq!(reopened.next_wake(), Some(first + 7200));
    }
}
