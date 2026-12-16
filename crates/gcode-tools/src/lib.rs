use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

mod files;
mod paths;
mod picture;
mod read;
mod search;
mod shell;
mod staged;
pub use staged::StagedFile;
mod undo;

pub use paths::mutation_key;
pub use picture::{inline_image, is_image, valid_icon_image, MAX_IMAGE_BYTES};
pub use undo::TurnChanges;

const MAX_BYTES: usize = 50 * 1024;
const MAX_LINES: usize = 2000;
const GREP_LIMIT: usize = 100;
const FIND_LIMIT: usize = 1000;
const LIST_LIMIT: usize = 500;

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,"parameters":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
}

pub fn read_description(supports_images: bool) -> &'static str {
    if supports_images {
        "Read UTF-8 text or a JPEG, PNG, GIF, WebP or BMP image. Text stops at 2000 lines or 50 KiB, whichever comes first. Continue at the returned offset."
    } else {
        "Read UTF-8 text. This model cannot receive images. Text stops at 2000 lines or 50 KiB, whichever comes first. Continue at the returned offset."
    }
}

pub fn definitions() -> Vec<Value> {
    let path = json!({"type":"string","minLength":1,"description":"Absolute file path or path relative to the working directory."});
    let directory = json!({"type":"string","minLength":1,"description":"Directory path. Defaults to the working directory."});
    let limit = |unit: &str, count: usize| json!({"type":"integer","minimum":1,"description":format!("Maximum {unit} to return. Defaults to {count}.")});
    let shell = if cfg!(windows) {
        "Run a non-interactive PowerShell command on Windows (pwsh.exe, falling back to powershell.exe). Use PowerShell syntax and explicit cmdlet names."
    } else {
        "Run a non-interactive Bash command."
    };
    let kib = MAX_BYTES / 1024;
    let edit = json!({
        "type": "object",
        "required": ["oldText", "newText"],
        "additionalProperties": false,
        "properties": {
            "oldText": {"type": "string", "minLength": 1, "description": "Exact text unique in the original file, including whitespace."},
            "newText": {"type": "string", "description": "Replacement text. Use an empty string to delete the match."}
        }
    });
    vec![
        tool(
            "read",
            read_description(true),
            json!({
                "path":path,
                "offset":{"type":"integer","minimum":1,"description":"First text line to read, starting at 1."},
                "limit":limit("text lines", MAX_LINES)
            }),
            &["path"],
        ),
        tool(
            "write",
            "Write a file, creating parent directories and replacing existing contents.",
            json!({"path":path,"content":{"type":"string","description":"Complete UTF-8 file contents."}}),
            &["path","content"],
        ),
        tool(
            "edit",
            "Apply precise replacements to one text file. All matches use the original contents. Merge overlapping edits into a single replacement.",
            json!({"path":path,"edits":{"type":"array","minItems":1,"items":edit,"description":"One or more non-overlapping replacements."}}),
            &["path","edits"],
        ),
        tool(
            "bash",
            &format!("{shell} Each call starts in the working directory. Returns the last {MAX_LINES} lines or {kib} KiB of combined stdout and stderr, whichever is smaller. Truncated output includes the full log path."),
            json!({
                "command":{"type":"string","minLength":1,"description":"Shell command to execute without interactive input."},
                "timeout":{"type":"number","exclusiveMinimum":0,"description":"Timeout in seconds. No timeout by default."}
            }),
            &["command"],
        ),
        tool(
            "grep",
            &format!("Search file contents. Returns paths, line numbers and up to 500 characters per line. Respects .gitignore. Output is limited to {kib} KiB."),
            json!({
                "path":{"type":"string","minLength":1,"description":"File or directory to search. Defaults to the working directory."},
                "pattern":{"type":"string","description":"Regular expression or literal text to match within each line."},
                "glob":{"type":"string","description":"Restrict files by name or relative path, e.g. *.rs or src/**/*.ts."},
                "ignoreCase":{"type":"boolean","description":"Ignore case. Defaults to false."},
                "literal":{"type":"boolean","description":"Match plain text instead of a regex. Defaults to false."},
                "context":{"type":"integer","minimum":0,"description":"Lines before and after each match. Defaults to 0."},
                "limit":limit("matching lines", GREP_LIMIT)
            }),
            &["pattern"],
        ),
        tool(
            "find",
            &format!("Find files recursively and return relative paths. Respects .gitignore. Output is limited to {kib} KiB."),
            json!({
                "pattern":{"type":"string","description":"Glob matching file names or relative paths, e.g. *.rs or src/**/*.ts."},
                "path":directory,"limit":limit("files", FIND_LIMIT)
            }),
            &["pattern"],
        ),
        tool(
            "ls",
            &format!("List a directory alphabetically, including hidden entries. Directories end with /. Output is limited to {kib} KiB."),
            json!({"path":directory,"limit":limit("entries", LIST_LIMIT)}),
            &[],
        ),
    ]
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Edit {
    old_text: String,
    new_text: String,
}

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Read {
        path: String,
        offset: Option<usize>,
        limit: Option<usize>,
    },
    Write {
        path: String,
        content: String,
    },
    Edit {
        path: String,
        edits: Vec<Edit>,
    },
    Bash {
        command: String,
        timeout: Option<f64>,
    },
    Ls {
        path: Option<String>,
        limit: Option<usize>,
    },
    Find {
        pattern: String,
        path: Option<String>,
        limit: Option<usize>,
    },
    Grep {
        pattern: String,
        path: Option<String>,
        limit: Option<usize>,
        glob: Option<String>,
        #[serde(rename = "ignoreCase")]
        ignore_case: Option<bool>,
        literal: Option<bool>,
        context: Option<usize>,
    },
}

fn check(cancelled: &AtomicBool) -> io::Result<()> {
    if cancelled.load(Ordering::Acquire) {
        Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
    } else {
        Ok(())
    }
}
fn invalid(e: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, e.to_string())
}
pub fn read_path(cwd: &Path, path: &str) -> io::Result<std::path::PathBuf> {
    let Some(rest) = path.strip_prefix('@') else {
        return paths::existing(cwd, path);
    };
    if rest.is_empty() {
        return Err(invalid("missing path after @"));
    }
    if cfg!(windows) && (Path::new(rest).is_absolute() || rest.starts_with("file://")) {
        return paths::existing(cwd, rest);
    }
    let exact = paths::existing(cwd, path)?;
    match exact.symlink_metadata() {
        Ok(_) => return Ok(exact),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Some(first) = Path::new(path).iter().next() {
        match cwd.join(first).symlink_metadata() {
            Ok(_) => return Ok(exact),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    paths::existing(cwd, rest)
}
fn run(
    cwd: &Path,
    request: Request,
    cancelled: &AtomicBool,
    output: &mut dyn FnMut(&[u8]),
    turn: Option<&TurnChanges>,
) -> io::Result<Value> {
    check(cancelled)?;
    let dir = |path: Option<String>| read_path(cwd, path.as_deref().unwrap_or("."));
    match request {
        Request::Read {
            path,
            offset,
            limit,
        } => read::read(
            &read_path(cwd, &path)?,
            offset.unwrap_or(1),
            limit,
            cancelled,
        ),
        Request::Write { path, content } => files::update(
            paths::resolve(cwd, &path)?,
            files::Change::Write(content),
            cancelled,
            turn,
        ),
        Request::Edit { path, edits } => files::update(
            paths::existing(cwd, &path)?,
            files::Change::Edit(edits),
            cancelled,
            turn,
        ),
        Request::Bash { command, timeout } => {
            shell::run(cwd, &command, timeout, cancelled, output, || None, None)
        }
        Request::Ls { path, limit } => {
            search::list(&dir(path)?, limit.unwrap_or(LIST_LIMIT), cancelled)
        }
        Request::Find {
            pattern,
            path,
            limit,
        } => search::walk(
            &dir(path)?,
            Some(&pattern),
            None,
            limit.unwrap_or(FIND_LIMIT),
            cancelled,
        ),
        Request::Grep {
            pattern,
            path,
            limit,
            glob,
            ignore_case,
            literal,
            context,
        } => {
            let grep = search::Grep::new(
                &pattern,
                literal.unwrap_or(false),
                ignore_case.unwrap_or(false),
                context.unwrap_or(0),
            )?;
            search::walk(
                &dir(path)?,
                glob.as_deref(),
                Some(grep),
                limit.unwrap_or(GREP_LIMIT),
                cancelled,
            )
        }
    }
}

pub fn execute(
    cwd: &Path,
    name: &str,
    args: &Value,
    cancelled: &AtomicBool,
) -> Result<Value, String> {
    execute_with_output(cwd, name, args, cancelled, |_| {})
}

pub fn execute_with_output(
    cwd: &Path,
    name: &str,
    args: &Value,
    cancelled: &AtomicBool,
    output: impl FnMut(&[u8]),
) -> Result<Value, String> {
    dispatch(cwd, name, args, cancelled, output, None)
}

fn dispatch(
    cwd: &Path,
    name: &str,
    args: &Value,
    cancelled: &AtomicBool,
    mut output: impl FnMut(&[u8]),
    turn: Option<&TurnChanges>,
) -> Result<Value, String> {
    let request = parse_request(name, args)?;
    run(cwd, request, cancelled, &mut output, turn).map_err(|e| format!("{name}: {e}"))
}

fn parse_request(name: &str, args: &Value) -> Result<Request, String> {
    let mut params = args.as_object().ok_or("expected object")?.clone();
    if params.insert("tool".into(), json!(name)).is_some() || params.values().any(Value::is_null) {
        return Err("invalid tool arguments".into());
    }
    serde_json::from_value(Value::Object(params)).map_err(|e| e.to_string())
}

pub fn execute_managed_shell(
    log_path: &Path,
    cwd: &Path,
    args: &Value,
    cancelled: &AtomicBool,
    mut output: impl FnMut(&[u8]),
    background_limit: impl FnOnce() -> Option<usize>,
) -> Result<Value, String> {
    let Request::Bash { command, timeout } = parse_request("bash", args)? else {
        return Err("invalid shell request".into());
    };
    shell::run(
        cwd,
        &command,
        timeout,
        cancelled,
        &mut output,
        background_limit,
        Some(log_path),
    )
    .map_err(|error| format!("bash: {error}"))
}
