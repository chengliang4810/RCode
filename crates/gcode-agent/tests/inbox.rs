use gcode_agent::{Checkpoint::*, Delivery, Inbox};

#[test]
fn changing_default_only_affects_future_messages() {
    let mut inbox = Inbox::new(Delivery::default());
    inbox.enqueue("later", Some(Delivery::FollowUp));
    inbox.enqueue("correct", None);
    inbox.default_delivery = Delivery::FollowUp;
    inbox.enqueue("last", None);
    inbox.enqueue("correct again", Some(Delivery::Steer));
    assert_eq!(inbox.take_next(BeforeInference), Some("correct"));
    assert_eq!(inbox.take_next(LoopFinished), Some("correct again"));
    assert_eq!(inbox.take_next(BeforeInference), None);
    assert_eq!(inbox.take_next(LoopFinished), Some("later"));
    assert_eq!(inbox.take_next(LoopFinished), Some("last"));
    assert_eq!(inbox.take_next(LoopFinished), None);
}

#[test]
fn stopping_recovers_only_unsent_messages_in_submission_order() {
    let mut inbox = Inbox::new(Delivery::Steer);
    inbox.enqueue(1, Some(Delivery::FollowUp));
    inbox.enqueue(2, None);
    inbox.enqueue(3, None);
    inbox.enqueue(4, None);
    assert_eq!(inbox.take_next(BeforeInference), Some(2));
    assert_eq!(inbox.withdraw(|id| *id == 3), Some(3));
    assert_eq!(inbox.recover_drafts(), vec![1, 4]);
    assert_eq!(inbox.pending().count(), 0);
}
