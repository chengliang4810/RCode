use super::{execute, Control, Event, Message, Profile, Progress, ToolCall};
use futures_util::{stream, StreamExt};
use gcode_tools::TurnChanges;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub fn independent(calls: &[ToolCall]) -> bool {
    !calls.is_empty()
        && calls.iter().all(|call| {
            matches!(
                call.name.as_str(),
                "read" | "write" | "edit" | "ls" | "find" | "grep" | "bash"
            )
        })
}

pub(super) fn preview(tail: &[u8]) -> String {
    let start = tail.iter().take_while(|b| **b & 0xc0 == 0x80).count();
    let bytes = &tail[start..];
    let end = bytes.iter().rposition(|b| b & 0xc0 != 0x80).unwrap_or(0);
    let complete = match std::str::from_utf8(&bytes[end..]) {
        Err(error) if error.error_len().is_none() => &bytes[..end],
        _ => bytes,
    };
    String::from_utf8_lossy(complete).into_owned()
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
            let output = preview(&tail);
            if output.is_empty() {
                return;
            }
            slot.send(Event::ToolProgress {
                id: id.clone(),
                output,
            });
            last = Some(Instant::now());
        }
    }
}

fn queues(cwd: &std::path::Path, calls: Vec<ToolCall>) -> Vec<Vec<(usize, ToolCall)>> {
    let mut paths = std::collections::HashMap::new();
    let mut queues: Vec<Vec<_>> = Vec::new();
    for (index, call) in calls.into_iter().enumerate() {
        let slot = if matches!(call.name.as_str(), "write" | "edit") {
            let key = call.arguments["path"]
                .as_str()
                .and_then(|path| gcode_tools::mutation_key(cwd, &call.name, path).ok());
            *paths.entry(key).or_insert(queues.len())
        } else {
            queues.len()
        };
        if slot == queues.len() {
            queues.push(Vec::new());
        }
        queues[slot].push((index, call));
    }
    queues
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
    for call in &calls {
        emit(Event::ToolStarted(call.clone()));
    }
    let cwd = profile.directory.clone();
    let groups = tokio::task::spawn_blocking(move || queues(&cwd, calls))
        .await
        .map_err(std::io::Error::other)?;
    // A backlog on one path must not occupy slots reserved for independent work.
    let mut pending = stream::iter(groups)
        .map(|group| {
            stream::iter(group)
                .then(|(index, call)| {
                    let update = output(call.id.clone(), tx.clone());
                    async move {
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
                    }
                })
                .boxed()
        })
        .flatten_unordered(16);
    loop {
        tokio::select! {
            biased;
            _ = control.rename_ready.notified() => control.persist_rename(session),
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
