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

#[derive(Clone, Copy)]
enum Kind {
    List,
    Find,
    Grep,
}

struct Results {
    lines: Vec<String>,
    bytes: usize,
    count: usize,
    limit: usize,
    overflow: bool,
    limited: bool,
    shortened: bool,
}
impl Results {
    fn new(limit: usize) -> Self {
        Self {
            lines: vec![],
            bytes: 0,
            count: 0,
            limit: limit.max(1),
            overflow: false,
            limited: false,
            shortened: false,
        }
    }
    fn add(&mut self, line: String, matched: bool) {
        if matched && self.count == self.limit {
            self.limited = true;
            return;
        }
        let bytes = self.bytes + line.len() + usize::from(!self.lines.is_empty());
        if bytes > MAX_BYTES {
            self.overflow = true;
            return;
        }
        self.bytes = bytes;
        self.count += usize::from(matched);
        self.lines.push(line);
    }
    fn finish(self, kind: Kind) -> Value {
        let (empty, unit, key) = match kind {
            Kind::List => ("(empty directory)", "entries", "entryLimitReached"),
            Kind::Find => (
                "No files found matching pattern",
                "results",
                "resultLimitReached",
            ),
            Kind::Grep => ("No matches found", "matches", "matchLimitReached"),
        };
        let mut details =
            json!({"truncated":self.limited || self.overflow || self.shortened,"count":self.count});
        let mut notices = Vec::new();
        if self.limited {
            let suffix = if matches!(kind, Kind::List) {
                ""
            } else {
                ", or refine pattern"
            };
            notices.push(format!(
                "{} {unit} limit reached. Use limit={} for more{suffix}",
                self.limit,
                self.limit.saturating_mul(2)
            ));
            details[key] = json!(self.limit);
        }
        if self.overflow {
            notices.push(format!("{:.1}KB limit reached", MAX_BYTES as f64 / 1024.0));
            details["truncation"] = json!({"truncated":true,"truncatedBy":"bytes","outputLines":self.lines.len(),"outputBytes":self.bytes,"maxBytes":MAX_BYTES});
        }
        if self.shortened {
            notices.push(
                "Some lines truncated to 500 chars. Use read tool to see full lines".to_owned(),
            );
            details["linesTruncated"] = json!(true);
        }
        let mut text = self.lines.join("\n");
        if !notices.is_empty() {
            text.push_str(&format!("\n\n[{}]", notices.join(". ")));
        } else if self.lines.is_empty() {
            text.push_str(empty);
        }
        json!({"text":text,"details":details})
    }
}

pub fn list(path: &Path, limit: usize, stop: &AtomicBool) -> io::Result<Value> {
    let mut out = Results::new(limit);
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
        if out.limited || out.overflow {
            break;
        }
    }
    Ok(out.finish(Kind::List))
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
            let line = line.strip_suffix('\n').unwrap_or(&line);
            let line = line.strip_suffix('\r').unwrap_or(line);
            let hit = self.regex.is_match(line);
            let matched = hit && out.count < out.limit;
            out.limited |= hit && !matched;
            if !matched && after == 0 && (out.count == out.limit || self.context == 0) {
                if out.limited {
                    break;
                }
                continue;
            }
            let sep = if matched { ':' } else { '-' };
            let mut units = 0;
            let end = line.char_indices().find_map(|(i, c)| {
                units += c.len_utf16();
                (units > 500).then_some(i)
            });
            let mut item = format!(
                "{label}{sep}{n}{sep} {}",
                &line[..end.unwrap_or(line.len())]
            );
            if end.is_some() {
                item.push_str("... [truncated]");
            }
            if matched {
                for (entry, shortened) in before.drain(..) {
                    out.shortened |= shortened;
                    out.add(entry, false);
                    if out.overflow {
                        return Ok(());
                    }
                }
                out.shortened |= end.is_some();
                out.add(item, true);
                after = self.context;
            } else if after > 0 {
                out.shortened |= end.is_some();
                out.add(item, false);
                after -= 1;
            } else if self.context > 0 {
                before.push_back((item, end.is_some()));
                if before.len() > self.context {
                    before.pop_front();
                }
            }
            if out.overflow || (out.limited && after == 0) {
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
    let find = grep.is_none();
    let mut out = Results::new(limit);
    let file = root.metadata()?.is_file();
    if file && find {
        return Err(invalid(format!("Not a directory: {}", root.display())));
    }
    let raw = pattern.unwrap_or_default();
    let normalized = if find && cfg!(windows) {
        raw.replace('\\', "/")
    } else {
        raw.to_owned()
    };
    let negative = !find && normalized.starts_with('!');
    let glob = if negative {
        &normalized[1..]
    } else {
        &normalized
    };
    let glob = glob.trim_start_matches("./");
    let absolute = find && Path::new(glob).is_absolute();
    let relative = glob.contains('/');
    let matcher = if !find && glob.is_empty() {
        None
    } else {
        Some(
            GlobBuilder::new(glob)
                .literal_separator(true)
                .case_insensitive(find && glob.to_lowercase() == glob)
                .backslash_escape(!find || !cfg!(windows))
                .build()
                .map_err(invalid)?
                .compile_matcher(),
        )
    };
    let normalized_root;
    let root = if absolute {
        normalized_root = root.components().collect::<std::path::PathBuf>();
        normalized_root.as_path()
    } else {
        root
    };
    let in_repository = !file
        && root.canonicalize()?.ancestors().any(|directory| {
            directory
                .join(".git")
                .metadata()
                .is_ok_and(|m| m.is_dir() || m.is_file())
        });
    for entry in WalkBuilder::new(root)
        .hidden(false)
        .require_git(in_repository)
        .sort_by_file_name(Ord::cmp)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
    {
        check(stop)?;
        let entry = entry.map_err(io::Error::other)?;
        let directory = entry.file_type().is_some_and(|t| t.is_dir());
        if directory && (!find || entry.depth() == 0) {
            continue;
        }
        if !directory && !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        let rel = if file {
            Path::new(entry.file_name())
        } else {
            path.strip_prefix(root).map_err(invalid)?
        };
        let candidate = if absolute {
            path
        } else if relative {
            rel
        } else {
            Path::new(entry.file_name())
        };
        if !file
            && matcher
                .as_ref()
                .is_some_and(|m| m.is_match(candidate) == negative)
        {
            continue;
        }
        let mut name = rel.to_string_lossy().replace('\\', "/");
        if let Some(ref g) = grep {
            g.scan(path, &name, &mut out, stop)?
        } else {
            if directory {
                name.push('/');
            }
            out.add(name, true)
        }
        if out.limited || out.overflow {
            break;
        }
    }
    Ok(out.finish(if find { Kind::Find } else { Kind::Grep }))
}
