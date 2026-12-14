use super::{check, invalid, MAX_BYTES};
use globset::GlobBuilder;
use ignore::WalkBuilder;
use regex::{Regex, RegexBuilder};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    io::{self, BufRead, BufReader, Read},
    path::Path,
    sync::atomic::AtomicBool,
};

struct Results {
    lines: Vec<String>,
    bytes: usize,
    count: usize,
    limit: usize,
    truncated: bool,
}
impl Results {
    fn new(limit: usize) -> io::Result<Self> {
        if limit == 0 {
            return Err(invalid("limit starts at 1"));
        }
        Ok(Self {
            lines: vec![],
            bytes: 0,
            count: 0,
            limit,
            truncated: false,
        })
    }
    fn add(&mut self, line: String, matched: bool) {
        self.bytes += line.len() + 1;
        self.count += usize::from(matched);
        if self.count > self.limit || self.bytes > MAX_BYTES {
            self.truncated = true;
            return;
        }
        self.lines.push(line);
    }
    fn finish(mut self) -> Value {
        if self.truncated {
            self.lines
                .push("[Results truncated; narrow the search or increase limit]".into());
        }
        json!({"text":self.lines.join("\n"),"details":{"truncated":self.truncated,"count":self.count.min(self.limit)}})
    }
}

pub fn list(path: &Path, limit: usize, stop: &AtomicBool) -> io::Result<Value> {
    let mut out = Results::new(limit)?;
    let mut names = vec![];
    for entry in fs::read_dir(path)? {
        check(stop)?;
        let entry = entry?;
        let mut name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            name.push('/')
        }
        names.push(name)
    }
    names.sort_by_cached_key(|name| name.to_lowercase());
    for name in names {
        out.add(name, true);
        if out.truncated {
            break;
        }
    }
    Ok(out.finish())
}

pub struct Grep {
    regex: Regex,
    context: usize,
}
impl Grep {
    pub fn new(pattern: &str, literal: bool, ignore: bool, context: usize) -> io::Result<Self> {
        let src = if literal {
            regex::escape(pattern)
        } else {
            pattern.to_string()
        };
        let regex = RegexBuilder::new(&src)
            .case_insensitive(ignore)
            .build()
            .map_err(invalid)?;
        Ok(Self {
            regex,
            context: context.min(MAX_BYTES),
        })
    }
    fn scan(
        &self,
        path: &Path,
        label: &str,
        out: &mut Results,
        stop: &AtomicBool,
    ) -> io::Result<()> {
        let mut input = BufReader::new(fs::File::open(path)?);
        if input.fill_buf()?.contains(&0) {
            return Ok(());
        }
        let mut after = 0;
        let mut before = VecDeque::new();
        let mut buf = Vec::new();
        for n in 1usize.. {
            check(stop)?;
            buf.clear();
            if input
                .by_ref()
                .take(8 * 1024 * 1024 + 1)
                .read_until(b'\n', &mut buf)?
                == 0
            {
                break;
            }
            if buf.len() > 8 * 1024 * 1024 {
                return Err(invalid(format!("{label}:{n}: line exceeds 8 MiB")));
            }
            let line = String::from_utf8_lossy(&buf);
            let line = line.trim_end_matches(['\r', '\n']);
            let matched = self.regex.is_match(line);
            let sep = if matched { ':' } else { '-' };
            let mut snippet: String = line.chars().take(500).collect();
            if snippet.len() < line.len() {
                snippet.push_str(" [truncated]")
            }
            let item = format!("{label}{sep}{n}{sep} {snippet}");
            if matched {
                for entry in before.drain(..) {
                    out.add(entry, false)
                }
                out.add(item, true);
                after = self.context;
            } else if after > 0 {
                out.add(item, false);
                after -= 1;
            } else if self.context > 0 {
                before.push_back(item);
                if before.len() > self.context {
                    before.pop_front();
                }
            }
            if out.truncated {
                break;
            }
        }
        Ok(())
    }
}

pub fn walk(
    root: &Path,
    pattern: Option<&str>,
    grep: Option<Grep>,
    limit: usize,
    stop: &AtomicBool,
) -> io::Result<Value> {
    let matcher = pattern
        .map(|p| {
            GlobBuilder::new(p)
                .literal_separator(true)
                .build()
                .map(|g| g.compile_matcher())
        })
        .transpose()
        .map_err(invalid)?;
    let mut out = Results::new(limit)?;
    let file = root.metadata()?.is_file();
    for entry in WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .sort_by_file_name(Ord::cmp)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
    {
        check(stop)?;
        let entry = entry.map_err(io::Error::other)?;
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        let rel = if file {
            Path::new(entry.file_name())
        } else {
            path.strip_prefix(root).map_err(invalid)?
        };
        if matcher
            .as_ref()
            .is_some_and(|m| !m.is_match(rel) && !m.is_match(Path::new(entry.file_name())))
        {
            continue;
        }
        let name = rel.to_string_lossy().replace('\\', "/");
        if let Some(ref g) = grep {
            g.scan(path, &name, &mut out, stop)?
        } else {
            out.add(name, true)
        }
        if out.truncated {
            break;
        }
    }
    Ok(out.finish())
}
