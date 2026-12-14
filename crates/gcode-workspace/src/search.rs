use super::{invalid, validate, Page, Workspace};
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, Read},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchKind {
    Path,
    Directory,
    All,
    Content,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Search {
    pub kind: SearchKind,
    pub query: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub include_hidden: bool,
    pub include_ignored: bool,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub path: PathBuf,
    pub is_directory: bool,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub snippet: Option<String>,
}

fn check(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "search cancelled",
        ));
    }
    Ok(())
}
impl Workspace {
    pub fn search(&self, request: &Search, stop: &AtomicBool) -> io::Result<Page<Hit>> {
        check(stop)?;
        validate(request.limit)?;
        if (request.query.is_empty() && matches!(request.kind, SearchKind::Content))
            || request.query.len() > 4096
        {
            return Err(invalid(
                "content search requires a query, maximum 4096 bytes",
            ));
        }
        let expression = if request.regex {
            request.query.clone()
        } else {
            regex::escape(&request.query)
        };
        let regex = RegexBuilder::new(&expression)
            .case_insensitive(!request.case_sensitive)
            .build()
            .map_err(invalid)?;
        let mut hits = Vec::with_capacity(request.limit);
        let mut skipped = 0;
        let mut offset = request.offset;
        let mut bytes = Vec::new();
        let mut more = false;
        'files: for item in self
            .walker(self.root(), request.include_hidden, request.include_ignored)
            .build()
        {
            check(stop)?;
            let entry = match item {
                Ok(v) => v,
                Err(e) if e.depth() == Some(0) => return Err(io::Error::other(e)),
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            };
            let Some(ty) = entry.file_type() else {
                skipped += 1;
                continue;
            };
            let eligible = match request.kind {
                SearchKind::Directory => ty.is_dir(),
                SearchKind::All => ty.is_dir() || ty.is_file(),
                _ => ty.is_file(),
            };
            if entry.depth() == 0 || !eligible {
                continue;
            }
            let path = self.relative(entry.path())?;
            if !matches!(request.kind, SearchKind::Content) {
                if !regex.is_match(&path.to_string_lossy().replace('\\', "/")) {
                    continue;
                }
                if offset > 0 {
                    offset -= 1;
                    continue;
                }
                if hits.len() == request.limit {
                    more = true;
                    break;
                }
                hits.push(Hit {
                    path,
                    is_directory: ty.is_dir(),
                    line: None,
                    column: None,
                    snippet: None,
                });
                continue;
            }
            const CAP: usize = 8 << 20;
            bytes.clear();
            let read = self
                .file(entry.path())
                .and_then(File::open)
                .and_then(|file| {
                    if file.metadata()?.len() > CAP as u64 {
                        return Err(invalid("file exceeds search budget"));
                    }
                    file.take(CAP as u64 + 1).read_to_end(&mut bytes)
                });
            if read.is_err() || bytes.len() > CAP || bytes.contains(&0) {
                skipped += 1;
                continue;
            }
            let Ok(text) = std::str::from_utf8(&bytes) else {
                skipped += 1;
                continue;
            };
            for (index, line) in text.lines().enumerate() {
                if index % 128 == 0 {
                    check(stop)?
                }
                let Some(found) = regex.find(line) else {
                    continue;
                };
                if offset > 0 {
                    offset -= 1;
                    continue;
                }
                if hits.len() == request.limit {
                    more = true;
                    break 'files;
                }
                let before = &line[..found.start()];
                let start = before.char_indices().rev().nth(119).map_or(0, |(i, _)| i);
                hits.push(Hit {
                    path: path.clone(),
                    is_directory: false,
                    line: Some(index + 1),
                    column: Some(before.encode_utf16().count() + 1),
                    snippet: Some(line[start..].chars().take(500).collect()),
                });
            }
        }
        Ok(Page {
            entries: hits,
            next_offset: more.then(|| request.offset + request.limit),
            skipped,
        })
    }
}
