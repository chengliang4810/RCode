use gcode_agent::delegation::*;
use std::sync::atomic::Ordering;

#[test]
fn cancellation_retains_capacity_until_child_exits() {
    let parent = Profile {
        model: "main".into(),
        effort: Some("high".into()),
        mode: Mode::Plan,
        directory: "workspace".into(),
    };
    let mut pool = Pool::new(DEFAULT_CONCURRENCY.try_into().unwrap());
    for n in 0..12 {
        pool.enqueue(
            &parent,
            Task {
                id: n.to_string(),
                prompt: "review".into(),
                directory: None,
                model: (n == 9).then(|| "other".into()),
                effort: (n == 9).then(|| "low".into()),
            },
        )
        .unwrap();
    }
    let children: Vec<_> = std::iter::from_fn(|| pool.start_next()).collect();
    assert_eq!(children.len(), 9);
    assert_eq!(children[0].profile, parent);
    for tool in ["write", "edit", "subagent", "external"] {
        assert!(!children[0].profile.allows(tool, true));
    }
    assert!(children[0].profile.allows("bash", true));
    pool.stop("0");
    assert!(pool.start_next().is_none());
    assert!(children[0].cancelled.load(Ordering::Acquire));
    assert!(!children[1].cancelled.load(Ordering::Acquire));
    pool.finish("0", true).unwrap();
    assert_eq!(pool.state("0"), Some(&State::Stopped));
    let next = pool.start_next().unwrap();
    assert_eq!(next.profile.model, "other");
    assert_eq!(next.profile.effort.as_deref(), Some("low"));
    pool.stop_all();
    assert!(next.cancelled.load(Ordering::Acquire));
    assert!(children.iter().all(|c| c.cancelled.load(Ordering::Acquire)));
    assert_eq!(pool.state("10"), Some(&State::Stopped));
    assert!(pool.start_next().is_none());
}
