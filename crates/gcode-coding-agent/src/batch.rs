use super::{execute, Control, Event, Message, Profile, Progress, ToolCall};
use futures_util::{stream, StreamExt};
use gcode_tools::TurnChanges;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

pub fn independent(calls: &[ToolCall]) -> bool {
    !calls.is_empty()
        && calls.iter().all(|call| {
            matches!(
                call.name.as_str(),
                "read" | "write" | "edit" | "ls" | "find" | "grep" | "bash"
            )
        })
}

fn output(id: String, sender: mpsc::Sender<Event>) -> impl FnMut(&[u8]) {
    let mut tail = Vec::new();
    let mut last: Option<Instant> = None;
    move |bytes| {
        tail.extend_from_slice(bytes);
        if tail.len() > 8192 {
            tail.drain(..tail.len() - 8192);
        }
        if last.is_some_and(|t| t.elapsed() < Duration::from_millis(100)) {
            return;
        }
        if let Ok(slot) = sender.try_reserve() {
            slot.send(Event::ToolProgress {
                id: id.clone(),
                output: String::from_utf8_lossy(&tail).into_owned(),
            });
            last = Some(Instant::now());
        }
    }
}

pub async fn run(
    calls: Vec<ToolCall>,
    session: &mut gcode_sessions::Session,
    changes: &TurnChanges,
    profile: &Profile,
    control: &Control,
    progress: &Progress,
    mut emit: impl FnMut(Event),
) -> std::io::Result<Vec<Message>> {
    let (tx, mut rx) = mpsc::channel(16);
    let mut results = Vec::with_capacity(calls.len());
    let mut failure = None;
    let mut previous = None;
    let mut jobs = Vec::with_capacity(calls.len());
    for (index, call) in calls.into_iter().enumerate() {
        emit(Event::ToolStarted(call.clone()));
        // All writes in one turn share a single undo journal.
        let order = if matches!(call.name.as_str(), "write" | "edit") {
            let (done, next) = oneshot::channel::<()>();
            Some((previous.replace(next), done))
        } else {
            None
        };
        let sender = tx.clone();
        jobs.push(async move {
            let _done = match order {
                Some((wait, done)) => {
                    if let Some(wait) = wait {
                        let _ = wait.await;
                    }
                    Some(done)
                }
                None => None,
            };
            let update = output(call.id.clone(), sender);
            let result = execute(
                changes.clone(),
                &mut [],
                profile,
                call,
                control,
                &mut progress.clone(),
                update,
            )
            .await;
            (index, result)
        });
    }
    let mut pending = stream::iter(jobs).buffer_unordered(16);
    loop {
        tokio::select! {
            biased;
            Some(event) = rx.recv() => emit(event),
            result = pending.next() => {
                let Some((index,message)) = result else { break };
                while let Ok(event) = rx.try_recv() { emit(event); }
                if let Err(error) = gcode_sessions::history::record(session, &message) {
                    failure.get_or_insert(error);
                    control.stop();
                    continue;
                }
                emit(Event::ToolFinished(message.clone()));
                results.push((index,message));
            }
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    results.sort_unstable_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, message)| message).collect())
}
