use serde_json::{json, Value};

fn seconds(part: &str) -> Option<f64> {
    let mut words = part.split_whitespace();
    let cmd = words.next()?.to_ascii_lowercase();
    let first = words.next()?.to_ascii_lowercase();
    let (number, scale) = match cmd.as_str() {
        "sleep" | "start-sleep" => match first.as_str() {
            "-seconds" | "-s" => (words.next()?, 1.0),
            "-milliseconds" | "-m" => (words.next()?, 0.001),
            _ => {
                let raw = first
                    .strip_prefix("-seconds:")
                    .or_else(|| first.strip_prefix("-milliseconds:"))
                    .unwrap_or(&first);
                if first.starts_with("-milliseconds:") {
                    (raw, 0.001)
                } else if let Some(v) = raw.strip_suffix('m') {
                    (v, 60.0)
                } else if let Some(v) = raw.strip_suffix('h') {
                    (v, 3600.0)
                } else {
                    (raw.strip_suffix('s').unwrap_or(raw), 1.0)
                }
            }
        },
        "timeout" | "timeout.exe" => {
            let raw = if first == "/t" { words.next()? } else { &first };
            // Unix timeout wraps a command; it isn't a sleep.
            if words.any(|w| !w.eq_ignore_ascii_case("/nobreak") && !w.starts_with('>')) {
                return None;
            }
            (raw, 1.0)
        }
        _ => return None,
    };
    let value = number.trim_matches(['\'', '"']).parse::<f64>().ok()?;
    Some(if value == -1.0 && cmd.starts_with("timeout") {
        f64::INFINITY
    } else {
        value * scale
    })
}

// Inspect leading literal waits only. Do not interpret quoted script bodies or arguments as commands.
pub(super) fn blocked(command: &str, previous: &mut f64) -> Option<Value> {
    let mut duration = *previous;
    for part in command
        .split([';', '&', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let Some(value) = seconds(part) else {
            duration = 0.;
            break;
        };
        duration += value;
        if duration >= 25.0 {
            return Some(json!({"status":"blocked","code":"foreground_wait",
                "message":"Foreground waits of 25 seconds or longer are blocked. No command was started. Do not chain shorter waits. For an existing background task, finish this turn and wait for its completion notification. For a condition, run a bounded check loop in the background."}));
        }
    }
    *previous = duration;
    None
}

#[test]
fn waits_and_real_commands() {
    let mut prior = 0.;
    assert!(blocked("sleep 15", &mut prior).is_none());
    assert!(blocked("sleep 10", &mut prior).is_some());
    for s in [
        "sleep 25",
        "SLEEP 30 && echo done",
        "Start-Sleep -Seconds 280; echo waited",
        "Start-Sleep 420",
        "start-sleep -Milliseconds 25000",
        "timeout /t 60",
        "timeout.exe /T 30 /nobreak",
        "sleep 15; sleep 12",
    ] {
        assert!(blocked(s, &mut 0.).is_some(), "{s}");
    }
    for s in [
        "sleep 24.9",
        "timeout 30 cargo build",
        "echo sleep 300",
        "start-sleep -Milliseconds 100",
        "while ($true) { Start-Sleep 3 }",
    ] {
        assert!(blocked(s, &mut 0.).is_none(), "{s}");
    }
}
