use serde_json::{json, Value};
use sha2::{Digest, Sha256};
mod diff;
mod mutations;
mod ownership;
mod revision;
use std::{
    fs,
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn invalid(msg: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, msg.to_owned())
}
fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(key))
}
fn reference(name: &str) -> Result<&str> {
    if name.is_empty()
        || name.starts_with(['-', '/'])
        || name.ends_with(['.', '/'])
        || name.contains("..")
        || name.contains("@{")
        || name == "@"
        || name
            .chars()
            .any(|c| c.is_control() || " ~^:?*[\\".contains(c))
        || name
            .split('/')
            .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
    {
        return Err(invalid("invalid git reference"));
    }
    Ok(name)
}
fn folder(name: &str) -> Result<&str> {
    if name.len() > 80
        || !name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(invalid("invalid worktree name"));
    }
    Ok(name)
}
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    String::from_utf8(git_bytes(dir, args)?).map_err(|e| Error::new(ErrorKind::InvalidData, e))
}
fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    run_git(dir, args, None)
}
fn git_output(dir: &Path, args: &[&str], index: Option<&Path>) -> Result<std::process::Output> {
    let mut cmd = Command::new("git");
    if matches!(args.first(), Some(&"diff" | &"ls-files" | &"add" | &"reset")) {
        cmd.env("GIT_LITERAL_PATHSPECS", "1")
            .env_remove("GIT_GLOB_PATHSPECS")
            .env_remove("GIT_NOGLOB_PATHSPECS")
            .env_remove("GIT_ICASE_PATHSPECS");
    }
    if args.first() == Some(&"clone") {
        if let Some(remote) = args.get(2).and_then(|raw| url::Url::parse(raw).ok()) {
            if let Some(proxy) = gcode_network::proxy_for(&remote) {
                cmd.env("https_proxy", &proxy).env("HTTPS_PROXY", proxy);
            } else {
                cmd.env("no_proxy", "*").env("NO_PROXY", "*");
            }
        }
        cmd.env("GIT_ALLOW_PROTOCOL", "https")
            .env("GCM_INTERACTIVE", "never")
            .env_remove("GIT_ASKPASS")
            .env_remove("SSH_ASKPASS")
            .env_remove("GIT_SSL_NO_VERIFY")
            .args([
                "-c",
                "http.followRedirects=false",
                "-c",
                "http.sslVerify=true",
            ]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.env_remove("GIT_INDEX_FILE");
    if let Some(path) = index {
        cmd.env("GIT_INDEX_FILE", path);
    }
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .args([
            "--no-pager",
            "--no-optional-locks",
            "-c",
            "core.quotePath=false",
        ])
        .args(args)
        .output()
}
fn run_git(dir: &Path, args: &[&str], index: Option<&Path>) -> Result<Vec<u8>> {
    let result = git_output(dir, args, index)?;
    if !result.status.success() {
        let reason = String::from_utf8_lossy(&result.stderr);
        if reason.contains("not a git repository") {
            return Err(ErrorKind::NotADirectory.into());
        }
        if matches!(args.first(), Some(&"add" | &"reset" | &"commit")) {
            if reason.contains("index.lock") && reason.contains("File exists") {
                return Err(ErrorKind::AlreadyExists.into());
            }
            if reason.contains("Author identity unknown")
                || reason.contains("Committer identity unknown")
            {
                return Err(invalid("Git author name and email are required"));
            }
            if result.status.code() == Some(1) {
                return Err(invalid(&format!("git {} rejected the change", args[0])));
            }
        }
        return Err(Error::other(format!(
            "git {} failed ({})",
            args[0], result.status
        )));
    }
    Ok(result.stdout)
}
fn clone_remote(body: &Value) -> Result<url::Url> {
    let raw = field(body, "remoteUrl")?;
    let invalid_url = || invalid("expected an HTTPS repository URL without credentials");
    if raw.len() > 4096
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
        || raw.contains(['\\', '?', '#'])
    {
        return Err(invalid_url());
    }
    let (scheme, rest) = raw.split_once("://").ok_or_else(invalid_url)?;
    let (authority, path) = rest.split_once('/').ok_or_else(invalid_url)?;
    if !scheme.eq_ignore_ascii_case("https")
        || authority.is_empty()
        || authority.contains(['@', '%'])
        || path.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(invalid_url());
    }
    let url = url::Url::parse(raw).map_err(|_| invalid_url())?;
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path().trim_matches('/').is_empty()
    {
        return Err(invalid_url());
    }
    Ok(url)
}

fn clone_destination(body: &Value) -> Result<&Path> {
    let raw = field(body, "destinationPath")?;
    let dest = Path::new(raw);
    if !dest.is_absolute()
        || dest.file_name().is_none()
        || raw.chars().any(char::is_control)
        || raw
            .split(['/', '\\'])
            .any(|part| matches!(part, "." | ".."))
    {
        return Err(invalid("expected an absolute new repository directory"));
    }
    #[cfg(windows)]
    if !matches!(
        dest.components().next(),
        Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_))
    ) || raw[2..].contains(':')
    {
        return Err(invalid("expected a local repository directory"));
    }
    let parent = dest
        .parent()
        .ok_or_else(|| invalid("missing parent directory"))?;
    if !fs::symlink_metadata(parent)?.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    Ok(dest)
}

pub fn clone_repository(body: &Value) -> Result<Value> {
    if !body["gitIdentityId"].is_null() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "custom clone identity unavailable",
        ));
    }
    let remote = clone_remote(body)?;
    let dest = clone_destination(body)?;
    fs::create_dir(dest)?;
    if let Err(error) = git(dest, &["clone", "--", remote.as_str(), "."]) {
        return match fs::remove_dir(dest) {
            Ok(()) => Err(error),
            Err(e) if e.kind() == ErrorKind::NotFound => Err(error),
            Err(_) => Err(Error::other(
                "clone failed; destination retained for inspection",
            )),
        };
    }
    Ok(json!({"success":true,"path":dest}))
}

fn catalog(dir: &Path) -> Result<Vec<Value>> {
    let raw = git(dir, &["worktree", "list", "--porcelain", "-z"])?;
    let mut rows = Vec::new();
    for record in raw.split("\0\0").filter(|s| !s.is_empty()) {
        let mut fields = record.split('\0');
        let path = fields
            .next()
            .and_then(|line| line.strip_prefix("worktree "))
            .filter(|s| Path::new(s).is_absolute())
            .ok_or_else(|| invalid("invalid worktree path"))?;
        let name = Path::new(path).file_name().unwrap_or_default();
        let mut row = json!({"path":path,"name":name.to_string_lossy(),"branch":""});
        for field in fields {
            let (key, value) = field.split_once(' ').unwrap_or((field, ""));
            match key {
                "HEAD" => row["head"] = value.into(),
                "branch" => {
                    row["branch"] = value.strip_prefix("refs/heads/").unwrap_or(value).into()
                }
                "locked" | "prunable" | "bare" | "detached" => row[key] = true.into(),
                _ => (),
            }
        }
        rows.push(row)
    }
    if rows.is_empty() {
        return Err(invalid("missing primary worktree"));
    }
    Ok(rows)
}
fn branches(dir: &Path) -> Result<Value> {
    let raw=git(dir,&["for-each-ref","--format=%(refname)%09%(objectname:short)%09%(committerdate:unix)%09%(contents:subject)","refs/heads","refs/remotes"])?;
    let current = git(dir, &["branch", "--show-current"])?;
    let current = current.trim();
    let mut all = Vec::new();
    let mut details = json!({});
    for line in raw.lines() {
        let mut fields = line.splitn(4, '\t');
        let full = fields.next().unwrap_or_default();
        let name = full
            .strip_prefix("refs/heads/")
            .or_else(|| full.strip_prefix("refs/"))
            .ok_or_else(|| invalid("invalid branch"))?;
        if name.starts_with("remotes/") && name.ends_with("/HEAD") {
            continue;
        }
        let commit = fields.next();
        let time = fields.next().and_then(|v| v.parse::<u64>().ok());
        all.push(name);
        details[name] = json!({"name":name,"current":name==current,"commit":commit,"lastUsedAt":time,"label":fields.next()});
    }
    Ok(json!({"isGitRepository":true,"current":current,"branches":details,"all":all,"supportsCreateWithoutCheckout":true}))
}
fn read_status(dir: &Path, query: &str) -> Result<Value> {
    let raw = git(
        dir,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    let mut entries = raw.split_terminator('\0');
    let mut result =
        json!({"isGitRepository":true,"current":"","tracking":null,"ahead":0,"behind":0});
    let mut files = Vec::new();
    while let Some(line) = entries.next() {
        if let Some(value) = line.strip_prefix("# branch.head ") {
            if value != "(detached)" {
                result["current"] = value.into()
            }
            continue;
        }
        if let Some(value) = line.strip_prefix("# branch.upstream ") {
            result["tracking"] = value.into();
            continue;
        }
        if let Some(value) = line.strip_prefix("# branch.ab ") {
            let (a, b) = value
                .split_once(' ')
                .ok_or_else(|| invalid("invalid branch position"))?;
            result["ahead"] = a
                .parse::<u64>()
                .map_err(|_| invalid("invalid ahead count"))?
                .into();
            result["behind"] = b
                .trim_start_matches('-')
                .parse::<u64>()
                .map_err(|_| invalid("invalid behind count"))?
                .into();
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(path) = line.strip_prefix("? ") {
            files.push(json!({"path":path,"index":"?","working_dir":"?"}));
            continue;
        }
        let n = match line.as_bytes().first() {
            Some(b'1') => 9,
            Some(b'2') => 10,
            Some(b'u') => 11,
            _ => return Err(invalid("invalid status")),
        };
        let fields: Vec<_> = line.splitn(n, ' ').collect();
        if fields.len() != n || !fields[1].is_ascii() || fields[1].len() != 2 {
            return Err(invalid("invalid status record"));
        }
        let xy = fields[1].replace('.', " ");
        let mut row = json!({"index":&xy[..1],"working_dir":&xy[1..],"path":fields[n-1]});
        if n == 10 {
            row["from"] = entries
                .next()
                .ok_or_else(|| invalid("missing rename source"))?
                .into()
        }
        files.push(row);
    }
    result["isClean"] = files.is_empty().into();
    result["files"] = files.into();
    Ok(revision::snapshot(dir, &raw, result, query))
}

#[cfg(windows)]
fn worktree_path_too_long(primary: &Path, target: &Path) -> Result<bool> {
    // Git for Windows can create the branch before rejecting the new checkout's GIT_DIR.
    let path = target.to_str().ok_or_else(|| invalid("invalid path"))?;
    let probe = git_output(
        primary,
        &[&format!("--git-dir={path}/.git"), "rev-parse", "--git-dir"],
        None,
    )?;
    let reason = String::from_utf8_lossy(&probe.stderr);
    if reason
        .lines()
        .any(|line| line == "fatal: '$GIT_DIR' too big")
    {
        return Ok(true);
    }
    if !probe.status.success() && !reason.contains("not a git repository") {
        return Err(Error::other("Git 工作树路径检查失败"));
    }
    Ok(false)
}

fn create(dir: &Path, data: &Path, input: &Value, validate: bool) -> Result<Value> {
    let existing = match field(input, "mode")? {
        "new" => false,
        "existing" => true,
        _ => return Err(invalid("invalid worktree mode")),
    };
    let branch = reference(field(
        input,
        if existing {
            "existingBranch"
        } else {
            "branchName"
        },
    )?)?;
    let name = folder(field(input, "worktreeName")?)?;
    let start = reference(input["startRef"].as_str().unwrap_or("HEAD"))?;
    let trees = catalog(dir)?;
    let primary = Path::new(field(&trees[0], "path")?);
    let home = ownership::home(data, primary)?;
    let target = home.join(name);
    let mut errors = Vec::new();
    if target.try_exists()?
        || trees
            .iter()
            .any(|r| r["path"].as_str().is_some_and(|s| Path::new(s) == target))
    {
        errors.push(json!({"code":"worktree_exists","message":"工作树目录已存在"}));
    }
    let refs = branches(primary)?;
    let present = refs["branches"].get(branch).is_some();
    if existing && trees.iter().any(|r| r["branch"] == branch) {
        errors.push(json!({"code":"branch_in_use","message":"分支已在其他工作树使用"}));
    } else if existing && !present {
        errors.push(json!({"code":"branch_missing","message":"分支不存在"}));
    } else if !existing && present {
        errors.push(json!({"code":"branch_exists","message":"分支已存在"}));
    }
    if !existing
        && git(
            primary,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{start}^{{commit}}"),
            ],
        )
        .is_err()
    {
        errors.push(json!({"code":"branch_start","message":"起始提交不可用"}));
    }
    #[cfg(windows)]
    if errors.is_empty() && worktree_path_too_long(primary, &target)? {
        let message = "工作树路径过长，请缩短工作树名称或数据目录路径";
        if !validate {
            return Err(invalid(message));
        }
        errors.push(json!({"code":"worktree_path_too_long","message":message}));
    }
    if validate {
        return Ok(json!({"ok":errors.is_empty(),"errors":errors}));
    }
    if !errors.is_empty() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    ownership::prepare(data, primary)?;
    let location = target.to_str().ok_or_else(|| invalid("invalid path"))?;
    if existing {
        git(primary, &["worktree", "add", "--", location, branch])?;
    } else {
        git(
            primary,
            &["worktree", "add", "-b", branch, "--", location, start],
        )?;
    }
    ownership::record(primary, &target)
        .map_err(|e| Error::other(format!("worktree created but ownership not recorded: {e}")))?;
    let head = git(&target, &["rev-parse", "HEAD"])
        .map_err(|e| Error::other(format!("worktree created but HEAD unavailable: {e}")))?;
    Ok(json!({"path":location,"name":name,"branch":branch,"head":head.trim(),"managed":true}))
}

fn remove(dir: &Path, roots: &[PathBuf], input: &Value, validate: bool) -> Result<Value> {
    for (key, value) in input.as_object().ok_or_else(|| invalid("invalid removal"))? {
        match key.as_str() {
            "directory" => (),
            "deleteLocalBranch" if value.is_boolean() => (),
            "deleteRemoteBranch" if value.as_bool() == Some(false) => (),
            "deleteRemoteBranch" => return Err(ErrorKind::Unsupported.into()),
            _ => return Err(invalid("unsupported worktree removal option")),
        }
    }
    let supplied = Path::new(field(input, "directory")?);
    if !supplied.is_absolute() || supplied.is_symlink() {
        return Err(invalid("invalid worktree path"));
    }
    let target = supplied.canonicalize()?;
    let trees = catalog(dir)?;
    let primary = Path::new(field(&trees[0], "path")?);
    if primary.canonicalize()? == target {
        return Err(invalid("cannot remove primary worktree"));
    }
    let row = trees
        .iter()
        .skip(1)
        .find(|r| {
            r["path"]
                .as_str()
                .is_some_and(|s| Path::new(s).canonicalize().ok().as_ref() == Some(&target))
        })
        .ok_or(ErrorKind::NotFound)?;
    let path = field(row, "path")?;
    let branch = row["branch"].as_str().unwrap_or_default();
    let record = ownership::verify(roots, primary, Path::new(path))?;
    if row["locked"] == true {
        return Err(Error::new(ErrorKind::WouldBlock, "worktree is locked"));
    }
    if !ownership::clean(Path::new(path))? {
        return Err(Error::new(
            ErrorKind::WouldBlock,
            "worktree contains changes, ignored files or unverified index entries",
        ));
    }
    if validate {
        return Ok(json!({"ok":true}));
    }
    git(primary, &["worktree", "remove", "--", path])?;
    fs::remove_file(record)
        .map_err(|e| Error::other(format!("worktree removed but ownership record retained: {e}")))?;
    if input["deleteLocalBranch"] == true && !branch.is_empty() {
        git(primary, &["branch", "-d", "--", branch])
            .map_err(|e| Error::other(format!("worktree removed but branch retained: {e}")))?;
    }
    Ok(json!({"success":true}))
}
static LIFECYCLE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn release_session_tree(
    repo: &gcode_sessions::Repository,
    directory: &Path,
) -> Result<&'static str> {
    let roots = repo.data_roots();
    let Some(tree) = directory.ancestors().find(|p| {
        roots
            .iter()
            .any(|root| p.parent().and_then(Path::parent) == Some(root.join("worktrees").as_path()))
    }) else {
        return Ok("none");
    };
    let _guard = LIFECYCLE
        .lock()
        .map_err(|_| Error::other("worktree lock unavailable"))?;
    let target = tree.canonicalize()?;
    let bound_root = gcode_sessions::resolved_project(tree)?;
    repo.with_session_catalog(|sessions| {
        for row in sessions {
            if row.cwd.starts_with(tree)
                || row
                    .project_root
                    .as_ref()
                    .unwrap_or(&row.cwd)
                    .starts_with(&bound_root)
                || row
                    .cwd
                    .canonicalize()
                    .is_ok_and(|dir| dir.starts_with(&target))
            {
                return Ok("shared");
            }
        }
        let trees = catalog(tree)?;
        let primary = Path::new(field(&trees[0], "path")?);
        ownership::verify(&roots, primary, tree)?;
        let row = trees
            .iter()
            .skip(1)
            .find(|r| {
                r["path"]
                    .as_str()
                    .is_some_and(|p| Path::new(p).canonicalize().ok().as_ref() == Some(&target))
            })
            .ok_or(ErrorKind::NotFound)?;
        let head = field(row, "head")?;
        if git(primary, &["merge-base", "--is-ancestor", head, "HEAD"]).is_err() {
            return Ok("unmerged");
        }
        remove(primary, &roots, &json!({"directory":tree}), false)?;
        Ok("removed")
    })
}

fn dispatch(
    dir: &Path,
    roots: &[PathBuf],
    method: &str,
    action: &str,
    body: &Value,
) -> Result<Value> {
    let _guard = if matches!(
        (method, action),
        ("POST" | "DELETE", "worktrees") | ("POST", "worktrees/validate-remove")
    ) {
        Some(LIFECYCLE.lock().map_err(|_| Error::other("worktree lock unavailable"))?)
    } else {
        None
    };
    match (method, action) {
        ("GET", "check") => match git(dir, &["rev-parse", "--is-inside-work-tree"])?.trim() {
            "true" => Ok(json!({"isGitRepository":true})),
            "false" => Ok(json!({"isGitRepository":false})),
            _ => Err(ErrorKind::InvalidData.into()),
        },
        ("GET", "primary-root") => {
            let trees = catalog(dir)?;
            let primary = &trees[0];
            if primary["bare"] == true {
                return Err(invalid("no primary working directory"));
            }
            Ok(json!({"root":field(primary, "path")?}))
        }
        ("GET", "worktrees") => {
            let mut trees = catalog(dir)?;
            let primary = PathBuf::from(field(&trees[0], "path")?);
            for (index, row) in trees.iter_mut().enumerate() {
                let path = Path::new(field(row, "path")?);
                let managed = index != 0 && ownership::verify(roots, &primary, path).is_ok();
                row["managed"] = managed.into();
            }
            Ok(Value::Array(trees))
        }
        ("POST", "worktrees" | "worktrees/validate") => {
            let data = roots.last().ok_or_else(|| invalid("missing data root"))?;
            create(dir, data, body, action.ends_with("/validate"))
        }
        ("POST", "worktrees/validate-remove") => remove(dir, roots, body, true),
        ("DELETE", "worktrees") => remove(dir, roots, body, false),
        ("GET", "branches") => branches(dir),
        ("POST", "stage" | "unstage" | "commit") => mutations::apply(dir, action, body),
        ("GET", "remotes") => Ok(Value::Array(
            git(dir, &["remote"])?
                .lines()
                .map(|name| json!({"name":name}))
                .collect(),
        )),
        ("POST", "branches") => {
            let branch = reference(field(body, "name")?)?;
            let start = reference(body["startPoint"].as_str().unwrap_or("HEAD"))?;
            if body["checkout"] == false {
                git(dir, &["branch", branch, start])?;
            } else {
                git(dir, &["checkout", "-b", branch, start])?;
            }
            Ok(json!({"success":true,"branch":branch}))
        }
        ("POST", "checkout") => {
            let branch = reference(field(body, "branch")?)?;
            git(dir, &["switch", branch])?;
            Ok(json!({"success":true,"branch":branch}))
        }
        _ => Err(ErrorKind::Unsupported.into()),
    }
}
pub fn route(data: &Path, method: &str, uri: &str, body: &Value) -> Option<Result<Value>> {
    route_with_history(&[data.to_path_buf()], method, uri, body)
}
pub fn route_with_history(
    roots: &[PathBuf],
    method: &str,
    uri: &str,
    body: &Value,
) -> Option<Result<Value>> {
    let (path, q) = uri.split_once('?').unwrap_or((uri, ""));
    let action = path.strip_prefix("/api/git/")?;
    if !matches!(
        action,
        "diff"
            | "stage"
            | "unstage"
            | "commit"
            | "file-diff"
            | "worktrees"
            | "worktrees/validate"
            | "worktrees/validate-remove"
            | "status"
            | "branches"
            | "remotes"
            | "checkout"
            | "check"
            | "primary-root"
    ) {
        return None;
    }
    let directory = url::form_urlencoded::parse(q.as_bytes())
        .find(|(k, _)| k == "directory")
        .map(|(_, v)| PathBuf::from(v.as_ref()));
    let Some(dir) = directory.filter(|dir| dir.is_absolute() && dir.is_dir()) else {
        return Some(Err(invalid("invalid project path")));
    };
    if method == "GET" && matches!(action, "diff" | "file-diff") {
        return Some(diff::read(&dir, q, action == "diff"));
    }
    let result = if method == "GET" && action == "status" {
        read_status(&dir, q)
    } else {
        dispatch(&dir, roots, method, action, body)
    };
    Some(match result {
        Err(e) if e.kind() == ErrorKind::NotADirectory && method == "GET" => match action {
            "branches" => Ok(json!({"isGitRepository":false,"all":[],"current":"","branches":{}})),
            "status" | "check" => Ok(json!({"isGitRepository":false})),
            "worktrees" | "remotes" => Ok(json!([])),
            _ => Err(e),
        },
        Err(e) if e.kind() == ErrorKind::InvalidInput && action == "worktrees/validate" => {
            Ok(json!({"ok":false,"errors":[{"code":"validation_error","message":e.to_string()}]}))
        }
        other => other,
    })
}

#[cfg(test)]
mod clone_tests {
    use super::*;

    #[test]
    fn clone_accepts_only_clean_https_urls() -> Result<()> {
        for raw in [
            "https://example.com/team/project.git",
            "https://example.com:8443/team/repo%20name",
            "https://[::1]/project",
        ] {
            assert_eq!(clone_remote(&json!({"remoteUrl":raw}))?.as_str(), raw);
        }
        for raw in [
            "file:///example",
            "ssh://example.com/team/repo",
            "git@example.com:team/repo",
            "http://example.com/project",
            "https://example.com/",
            "https:///example.com/repo",
            "https://example.com/../repo",
            "https://private-marker@example.com/team/repo",
            "https://example.com/repo?private-marker",
            "https://example.com/repo#private-marker",
            "https://example.com/repo\nprivate-marker",
            "--upload-pack=private-marker",
        ] {
            let error = clone_remote(&json!({"remoteUrl":raw})).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidInput);
            assert!(!error.to_string().contains("private-marker"));
        }
        Ok(())
    }

    #[test]
    fn clone_rejects_occupied_and_invalid_paths_before_launch() -> Result<()> {
        let root =
            std::env::temp_dir().join(format!("gcode-clone-{}", gcode_sessions::new_message_id()?));
        fs::create_dir(&root)?;
        let request = |path: &Path| {
            json!({
                "remoteUrl":"https://example.com/team/project",
                "destinationPath":path,
                "gitIdentityId":null
            })
        };
        let empty = root.join("empty");
        let occupied = root.join("occupied");
        fs::create_dir(&empty)?;
        fs::create_dir(&occupied)?;
        let marker = occupied.join("keep");
        fs::write(&marker, b"preserved")?;
        for path in [&empty, &occupied, &marker] {
            let err = clone_repository(&request(path)).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read(&marker)?, b"preserved");
        assert!(empty.is_dir());
        for path in [
            PathBuf::from("relative"),
            root.join("../escape"),
            root.join("missing/new"),
            marker.join("new"),
        ] {
            assert!(clone_destination(&request(&path)).is_err());
        }
        let target = root.join("新项目");
        let mut body = request(&target);
        assert_eq!(clone_destination(&body)?, target);
        body["gitIdentityId"] = json!("custom");
        assert_eq!(
            clone_repository(&body).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
        assert!(!target.exists());
        fs::remove_file(marker)?;
        fs::remove_dir(occupied)?;
        fs::remove_dir(empty)?;
        fs::remove_dir(root)
    }
}
