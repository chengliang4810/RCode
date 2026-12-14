mod editor;
pub mod native;
mod search;
pub use editor::{Document, LineEnding};
pub use search::{Hit, Search, SearchKind};

use ignore::WalkBuilder;
use serde::Serialize;
use std::{
    fs::{self, File},
    io,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Workspace {
    root: PathBuf,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub entries: Vec<T>,
    pub next_offset: Option<usize>,
    pub skipped: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_directory: bool,
    pub is_file: bool,
    pub is_symbolic_link: bool,
}

fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.to_string())
}

fn validate(limit: usize) -> io::Result<()> {
    if !(1..=1000).contains(&limit) {
        return Err(invalid("page size must be between 1 and 1000"));
    }
    Ok(())
}

impl Workspace {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(invalid("expected project directory"));
        }
        Ok(Self { root })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    fn resolve(&self, path: &Path) -> io::Result<PathBuf> {
        let resolved = self.root.join(path).canonicalize()?;
        if !resolved.starts_with(&self.root) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "outside project directory",
            ));
        }
        Ok(resolved)
    }
    fn relative(&self, path: &Path) -> io::Result<PathBuf> {
        path.strip_prefix(&self.root)
            .map(Path::to_path_buf)
            .map_err(invalid)
    }
    fn file(&self, path: &Path) -> io::Result<PathBuf> {
        let file = self.resolve(path)?;
        if !file.is_file() {
            return Err(invalid("expected regular file"));
        }
        Ok(file)
    }
    fn walker(&self, dir: &Path, hidden: bool, ignored: bool) -> WalkBuilder {
        let mut walk = WalkBuilder::new(dir);
        walk.standard_filters(!ignored)
            .hidden(!hidden)
            .require_git(false)
            .follow_links(false)
            .sort_by_file_name(Ord::cmp)
            .filter_entry(|entry| entry.depth() == 0 || entry.file_name() != ".git");
        walk
    }
    pub fn list(
        &self,
        path: &Path,
        offset: usize,
        limit: usize,
        include_hidden: bool,
        include_ignored: bool,
    ) -> io::Result<Page<Entry>> {
        validate(limit)?;
        self.list_entries(path, offset, limit, include_hidden, include_ignored)
    }

    fn list_entries(
        &self,
        path: &Path,
        offset: usize,
        limit: usize,
        include_hidden: bool,
        include_ignored: bool,
    ) -> io::Result<Page<Entry>> {
        let dir = self.resolve(path)?;
        if !dir.is_dir() {
            return Err(invalid("expected directory"));
        }
        let mut entries = Vec::with_capacity(limit.min(1000));
        let mut skipped = 0;
        let mut seen = 0;
        for item in self
            .walker(&dir, include_hidden, include_ignored)
            .max_depth(Some(1))
            .build()
        {
            let item = match item {
                Ok(v) => v,
                Err(e) if e.depth() == Some(0) => return Err(io::Error::other(e)),
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            };
            if item.depth() == 0 {
                continue;
            }
            if seen < offset {
                seen += 1;
                continue;
            }
            if entries.len() == limit {
                return Ok(Page {
                    entries,
                    next_offset: Some(offset + limit),
                    skipped,
                });
            }
            let Some(ty) = item.file_type() else {
                skipped += 1;
                continue;
            };
            let name = item
                .file_name()
                .to_str()
                .ok_or_else(|| invalid("non-UTF8 file name"))?
                .to_owned();
            let is_directory = ty.is_dir()
                || (ty.is_symlink() && self.resolve(item.path()).is_ok_and(|p| p.is_dir()));
            entries.push(Entry {
                path: self.relative(item.path())?,
                name,
                is_file: ty.is_file(),
                is_directory,
                is_symbolic_link: ty.is_symlink(),
            });
        }
        Ok(Page {
            entries,
            next_offset: None,
            skipped,
        })
    }

    pub fn read_range(&self, path: &Path, offset: u64, limit: usize) -> io::Result<Vec<u8>> {
        if limit == 0 || limit > 1024 * 1024 {
            return Err(invalid("range size must be between 1 byte and 1 MiB"));
        }
        let mut input = File::open(self.file(path)?)?;
        input.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        input.take(limit as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub fn mkdir(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(self.new_target(path)?)
    }
    fn new_target(&self, path: &Path) -> io::Result<PathBuf> {
        let name = path
            .file_name()
            .ok_or_else(|| invalid("missing file name"))?;
        let dir = self.resolve(path.parent().ok_or_else(|| invalid("missing parent"))?)?;
        if !dir.is_dir() {
            return Err(invalid("expected parent directory"));
        }
        Ok(dir.join(name))
    }
}
