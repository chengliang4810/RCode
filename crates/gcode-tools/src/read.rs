use super::{check, invalid, picture, MAX_BYTES, MAX_LINES};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
    sync::atomic::AtomicBool,
};

#[derive(Default)]
struct Selection {
    head: Vec<u8>,
    bytes: usize,
    lines: usize,
    first_bytes: usize,
    ends_in_newline: bool,
}

impl Selection {
    fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.contains(&0) {
            return Err(invalid("binary file"));
        }
        if self.lines == 0 {
            self.first_bytes += bytes.strip_suffix(b"\n").unwrap_or(bytes).len();
        }
        self.ends_in_newline = bytes.ends_with(b"\n");
        self.lines += usize::from(self.ends_in_newline);
        self.bytes += bytes.len();
        let keep = bytes.len().min(MAX_BYTES + 1 - self.head.len());
        self.head.extend_from_slice(&bytes[..keep]);
        Ok(())
    }

    fn finish(mut self, offset: usize, total: usize, limit: Option<usize>) -> io::Result<Value> {
        self.lines += usize::from(self.bytes > 0 && !self.ends_in_newline);
        let mut details = json!({});
        let remaining = (total - (offset - 1)).saturating_sub(limit.unwrap_or(usize::MAX));
        let truncated = self.bytes > MAX_BYTES || self.lines > MAX_LINES;
        let mut count = self.lines;
        let mut reason = "bytes";
        if truncated {
            count = 0;
            let mut end = 0;
            for line in self.head.split_inclusive(|b| *b == b'\n') {
                let len = line.strip_suffix(b"\n").unwrap_or(line).len();
                let next = end + usize::from(count > 0) + len;
                if next > MAX_BYTES {
                    break;
                }
                end = next;
                count += 1;
                if count == MAX_LINES || count == self.lines {
                    reason = "lines";
                    break;
                }
            }
            self.head.truncate(end);
            details["truncation"] = json!({
                "truncated":true,"truncatedBy":reason,"totalLines":self.lines,"totalBytes":self.bytes,
                "outputLines":count,"outputBytes":end,"lastLinePartial":false,
                "firstLineExceedsLimit":self.first_bytes>MAX_BYTES,"maxBytes":MAX_BYTES,"maxLines":MAX_LINES
            });
        }
        let mut text = String::from_utf8(self.head).map_err(invalid)?;
        if self.first_bytes > MAX_BYTES {
            let size = if self.first_bytes >= 1024 * 1024 {
                format!("{:.1}MB", self.first_bytes as f64 / 1048576.0)
            } else {
                format!("{:.1}KB", self.first_bytes as f64 / 1024.0)
            };
            let shell = if cfg!(windows) { "PowerShell" } else { "Bash" };
            text = format!("[Line {offset} is {size}, exceeds 50.0KB limit. Use {shell} to read a slice of the line.]");
        } else if truncated {
            let end = offset + count - 1;
            let suffix = if reason == "bytes" {
                " (50.0KB limit)"
            } else {
                ""
            };
            text.push_str(&format!(
                "\n\n[Showing lines {offset}-{end} of {total}{suffix}. Use offset={} to continue.]",
                end + 1
            ));
        } else if remaining > 0 {
            text.push_str(&format!(
                "\n\n[{remaining} more lines in file. Use offset={} to continue.]",
                total - remaining + 1
            ));
        }
        details["truncated"] = json!(truncated || remaining > 0);
        details["lines"] = json!(count);
        Ok(json!({"text":text,"details":details}))
    }
}

pub fn read(
    path: &Path,
    offset: usize,
    limit: Option<usize>,
    stop: &AtomicBool,
) -> io::Result<Value> {
    if offset == 0 || limit == Some(0) {
        return Err(invalid("offset and limit start at 1"));
    }
    let mut reader = BufReader::new(File::open(path)?);
    if picture::is_image(reader.fill_buf()?) {
        return picture::read(reader, stop);
    }
    let mut selected = Selection::default();
    let last = offset.saturating_add(limit.unwrap_or(usize::MAX) - 1);
    let mut number = 1;
    loop {
        check(stop)?;
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            let newline = part.ends_with(b"\n");
            if (offset..=last).contains(&number) {
                let n = part.len() - usize::from(number == last && newline);
                if n > 0 {
                    selected.push(&part[..n])?;
                }
            }
            number += usize::from(newline);
        }
        let n = bytes.len();
        reader.consume(n);
    }
    if offset > number {
        return Err(invalid(format!(
            "Offset {offset} is beyond end of file ({number} lines total)"
        )));
    }
    selected.finish(offset, number, limit)
}
