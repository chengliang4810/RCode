use gcode_core::worktrees::route;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "gcode worktrees {}",
            gcode_sessions::new_message_id()?
        ));
        fs::create_dir(&path)?;
        fs::create_dir(path.join("project"))?;
        fs::create_dir(path.join("data"))?;
        Ok(Self(path))
    }
    fn call(&self, method: &str, path: &str, body: Value) -> io::Result<Value> {
        self.call_at(&self.0.join("project"), method, path, body)
    }
    fn call_at(
        &self,
        directory: &Path,
        method: &str,
        path: &str,
        body: Value,
    ) -> io::Result<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("directory", directory.to_str().unwrap())
            .finish();
        route(
            &self.0.join("data"),
            method,
            &format!("/api/git/{path}?{query}"),
            &body,
        )
        .unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}

#[test]
fn rejects_malformed_requests_before_running_any_commands() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    for action in ["diff", "file-diff"] {
        for input in [
            "",
            "path=..%2Fprivate",
            "path=.git%2FHEAD",
            "path=%2Fetc",
            "path=a&path=b",
            "path=a&staged=other",
        ] {
            let query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("directory", sandbox.0.join("project").to_str().unwrap())
                .finish();
            let err = route(
                &sandbox.0.join("data"),
                "GET",
                &format!("/api/git/{action}?{query}&{input}"),
                &Value::Null,
            )
            .unwrap()
            .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }
    }
    for action in ["check", "primary-root"] {
        let err = sandbox
            .call_at(Path::new("."), "GET", action, Value::Null)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let err = sandbox.call("POST", action, Value::Null).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
    }
    assert!(route(
        &sandbox.0,
        "GET",
        "/api/git/worktrees?directory=.",
        &Value::Null
    )
    .unwrap()
    .is_err());
    assert!(route(&sandbox.0, "GET", "/api/git/unknown", &Value::Null).is_none());
    for (branch, folder) in [
        ("-f", "test"),
        ("test", ".."),
        ("branch.lock", "test"),
        ("test", "../escape"),
        ("test", r"..\escape"),
        ("test", "a:b"),
        ("ref@{1}", "test"),
        ("feature/../part", "test"),
    ] {
        let input = json!({"mode":"new","worktreeName":folder,"branchName":branch});
        let result = sandbox.call("POST", "worktrees/validate", input.clone())?;
        assert_eq!(result["ok"], false);
        assert!(sandbox.call("POST", "worktrees", input).is_err());
    }
    assert!(sandbox
        .call("DELETE", "worktrees", json!({"directory":"../other"}))
        .is_err());
    assert!(sandbox
        .call("POST", "checkout", json!({"branch":"--discard-changes"}))
        .is_err());
    assert!(sandbox
        .call(
            "POST",
            "branches",
            json!({"name":"feature","startPoint":"-B"})
        )
        .is_err());
    assert_eq!(fs::read_dir(sandbox.0.join("data"))?.count(), 0);
    Ok(())
}

fn initialize(dir: &Path) -> io::Result<()> {
    for args in [
        &["init", "-b", "main"][..],
        &[
            "-c",
            "user.name=GCode",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "--allow-empty",
            "-m",
            "test",
        ],
    ] {
        assert!(Command::new("git")
            .current_dir(dir)
            .args(args)
            .status()?
            .success());
    }
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn workspace_diff_reads_distinct_index_and_working_files() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let dir = sandbox.0.join("project");
    initialize(&dir)?;
    let path = "变更 #1[2].txt";
    let file = dir.join(path);
    let read = |action: &str, staged: bool| {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("directory", dir.to_str().unwrap())
            .append_pair("path", path)
            .append_pair("staged", if staged { "true" } else { "false" })
            .finish();
        route(
            &sandbox.0.join("data"),
            "GET",
            &format!("/api/git/{action}?{query}"),
            &Value::Null,
        )
        .unwrap()
    };
    fs::write(&file, "第一行")?;
    assert_eq!(read("file-diff", false)?["modified"], "第一行");
    assert!(read("diff", false)?["diff"]
        .as_str()
        .unwrap()
        .contains("+第一行"));
    assert!(Command::new("git")
        .current_dir(&dir)
        .args(["--literal-pathspecs", "add", "--", path])
        .status()?
        .success());
    fs::write(&file, "第二行")?;
    let stamp = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let reset_stamp = || {
        fs::OpenOptions::new()
            .write(true)
            .open(&file)?
            .set_modified(stamp)
    };
    reset_stamp()?;
    let staged = read("diff", true)?;
    let patch = staged["diff"].as_str().unwrap();
    assert!(patch.contains("+第一行") && !patch.contains("第二行"));
    assert_eq!(
        read("file-diff", true)?,
        json!({"original":"","modified":"第一行","isBinary":false})
    );
    assert_eq!(
        read("file-diff", false)?,
        json!({"original":"第一行","modified":"第二行","isBinary":false})
    );
    assert!(read("diff", false)?["diff"]
        .as_str()
        .unwrap()
        .contains("+第二行"));
    let status = |since: &str, mode: &str| {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("directory", dir.to_str().unwrap())
            .append_pair("since", since)
            .append_pair("mode", mode)
            .finish();
        route(
            &sandbox.0.join("data"),
            "GET",
            &format!("/api/git/status?{query}"),
            &Value::Null,
        )
        .unwrap()
    };
    let before = status("", "full")?;
    let revision = before["revision"].as_str().unwrap();
    assert_eq!(before["files"][0]["working_dir"], "M");
    assert_eq!(before["files"][0]["index"], "A");
    assert_eq!(status(revision, "full")?["unchanged"], true);
    let light = status("", "light")?;
    assert_eq!(light["files"], before["files"]);
    assert!(light.get("revision").is_none());
    fs::write(&file, "第三行")?;
    reset_stamp()?;
    let after = status(revision, "full")?;
    assert_eq!(after["files"], before["files"]);
    assert_ne!(after["revision"], revision);
    assert_eq!(read("diff", true)?, staged);
    assert_eq!(read("file-diff", false)?["modified"], "第三行");
    fs::write(&file, b"x\0y")?;
    assert_eq!(read("file-diff", false)?["isBinary"], true);
    fs::remove_file(&file)?;
    assert_eq!(
        read("file-diff", false)?,
        json!({"original":"第一行","modified":"","isBinary":false})
    );
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn check_before_repository_initialization() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    assert_eq!(
        sandbox.call("GET", "check", Value::Null)?,
        json!({"isGitRepository":false})
    );
    assert_eq!(
        sandbox.call("GET", "branches", Value::Null)?["isGitRepository"],
        false
    );
    assert!(sandbox.call("GET", "primary-root", Value::Null).is_err());
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn long_path_rejected_before_creating_a_branch() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    let data = sandbox.0.join("数据".repeat(21));
    fs::create_dir(&data)?;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("directory", primary.to_str().unwrap())
        .finish();
    let input = json!({"mode":"new","branchName":"feature/one","worktreeName":"feature-one"});
    let call =
        |action: &str| route(&data, "POST", &format!("/api/git/{action}?{query}"), &input).unwrap();
    let before = sandbox.call("GET", "branches", Value::Null)?;
    let validation = call("worktrees/validate")?;
    assert_eq!(validation["ok"], false);
    assert_eq!(validation["errors"][0]["code"], "worktree_path_too_long");
    let error = call("worktrees").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("工作树路径过长"));
    assert_eq!(validation["errors"][0]["message"], error.to_string());
    assert_eq!(sandbox.call("GET", "branches", Value::Null)?, before);
    assert!(!primary.join(".git/worktrees").exists());
    assert!(!data.join("worktrees").exists());
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn linked_tree_lifecycle() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    assert_eq!(
        sandbox.call("GET", "check", Value::Null)?,
        json!({"isGitRepository":true})
    );
    assert_eq!(
        sandbox.call("GET", "branches", Value::Null)?["isGitRepository"],
        true
    );
    let input = json!({"mode":"new","branchName":"feature/one","worktreeName":"feature-one","startRef":"main"});
    assert_eq!(
        sandbox.call("POST", "worktrees/validate", input.clone())?["ok"],
        true
    );
    let tree = sandbox.call("POST", "worktrees", input.clone())?;
    assert_eq!(
        sandbox.call("POST", "worktrees/validate", input)?["ok"],
        false
    );
    let target = Path::new(tree["path"].as_str().unwrap());
    assert!(target.is_dir());
    let nested = target.join("子目录 #1");
    fs::create_dir(&nested)?;
    for directory in [&primary as &Path, target, &nested] {
        let response = sandbox.call_at(directory, "GET", "primary-root", Value::Null)?;
        assert_eq!(
            Path::new(response["root"].as_str().unwrap()).canonicalize()?,
            primary.canonicalize()?
        );
    }
    assert_eq!(
        sandbox.call("GET", "branches", Value::Null)?["current"],
        "main"
    );
    assert_eq!(
        sandbox
            .call("GET", "worktrees", Value::Null)?
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(sandbox
        .call("DELETE", "worktrees", json!({"directory":primary}))
        .is_err());
    let remove = json!({"directory":target,"deleteLocalBranch":false});
    fs::write(target.join("未提交 file.txt"), "keep")?;
    assert!(sandbox.call("DELETE", "worktrees", remove.clone()).is_err());
    assert_eq!(fs::read_to_string(target.join("未提交 file.txt"))?, "keep");
    fs::remove_file(target.join("未提交 file.txt"))?;
    assert_eq!(
        sandbox.call("DELETE", "worktrees", remove)?["success"],
        true
    );
    let existing = json!({"mode":"existing","existingBranch":"feature/one","worktreeName":"reuse"});
    let created = sandbox.call("POST", "worktrees", existing)?;
    assert_eq!(created["branch"], "feature/one");
    sandbox.call(
        "DELETE",
        "worktrees",
        json!({"directory":created["path"],"deleteLocalBranch":true}),
    )?;
    assert_eq!(
        sandbox
            .call("GET", "worktrees", Value::Null)?
            .as_array()
            .unwrap()
            .len(),
        1
    );
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn local_index_mutations_preserve_partial_staging() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let dir = sandbox.0.join("project");
    initialize(&dir)?;
    let git = |args: &[&str]| -> io::Result<Vec<u8>> {
        let result = Command::new("git").current_dir(&dir).args(args).output()?;
        assert!(result.status.success(), "{:?}", result.status);
        Ok(result.stdout)
    };
    git(&["config", "--local", "user.useConfigOnly", "true"])?;
    let original = git(&["rev-parse", "HEAD"])?;
    let name = "变更 #1[2].txt";
    fs::write(dir.join(name), "staged")?;
    fs::write(dir.join("变更 #12.txt"), "not selected")?;
    fs::write(dir.join("other"), "other")?;
    let write = |action: &str, body: Value| sandbox.call("POST", action, body);
    for paths in [
        json!([]),
        json!(["../data"]),
        json!([".git/HEAD"]),
        json!(["."]),
        json!(["*"]),
        json!([name, name]),
        json!([name, "missing"]),
    ] {
        assert!(write("stage", json!({"paths":paths})).is_err());
    }
    assert!(git(&["ls-files"])?.is_empty());
    assert_eq!(write("stage", json!({"paths":[name]}))?["success"], true);
    assert_eq!(git(&["ls-files", "-z"])?, format!("{name}\0").as_bytes());
    fs::write(dir.join(name), "working")?;
    write("stage", json!({"paths":["other"]}))?;
    let body = json!({"files":[name],"stageFiles":[],"message":"commit index"});
    assert!(write("commit", body.clone()).is_err());
    write("unstage", json!({"paths":["other"]}))?;
    assert_eq!(fs::read(dir.join("other"))?, b"other");
    for invalid in [
        json!({"files":[],"stageFiles":[],"message":"test"}),
        json!({"files":[name],"stageFiles":["other"],"message":"test"}),
        json!({"files":["other"],"stageFiles":[],"message":"test"}),
        json!({"files":[name],"stageFiles":[],"message":"  "}),
    ] {
        assert!(write("commit", invalid).is_err());
    }
    let lock = dir.join(".git/index.lock");
    fs::write(&lock, "busy")?;
    assert_eq!(
        write("stage", json!({"paths":["other"]}))
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        write("commit", body.clone()).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&lock)?, b"busy");
    fs::remove_file(&lock)?;
    assert_eq!(
        write("commit", body.clone()).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert!(!lock.exists());
    git(&["config", "--local", "user.name", "GCode"])?;
    git(&["config", "--local", "user.email", "test@example.com"])?;
    assert_eq!(git(&["rev-parse", "HEAD"])?, original);
    assert_eq!(write("commit", body.clone())?["success"], true);
    assert!(!lock.exists());
    assert_eq!(git(&["show", &format!("HEAD:{name}")])?, b"staged");
    assert_eq!(fs::read(dir.join(name))?, b"working");
    assert!(git(&["diff", "--cached", "--name-only"])?.is_empty());
    assert!(write("commit", body).is_err());
    fs::rename(dir.join(name), dir.join("renamed"))?;
    fs::write(dir.join("renamed"), "staged")?;
    write("stage", json!({"paths":[name,"renamed"]}))?;
    write("unstage", json!({"paths":["renamed"]}))?;
    assert!(git(&["diff", "--cached", "--name-only"])?.is_empty());
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn protects_external_linked_tree() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    let external = sandbox.0.join("external");
    add_external(&primary, &external, "external")?;
    let preflight = sandbox.call(
        "POST",
        "worktrees/validate-remove",
        json!({"directory":external}),
    );
    assert_eq!(preflight.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    let result = sandbox.call("DELETE", "worktrees", json!({"directory":external}));
    assert!(
        external.join(".git").is_file(),
        "external tree removed: {result:?}"
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn protects_ignored_files_in_managed_tree() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    fs::create_dir_all(primary.join(".git/info"))?;
    fs::write(primary.join(".git/info/exclude"), "local-only/\n")?;
    let tree = sandbox.call("POST", "worktrees", create_tree("held"))?;
    let target = Path::new(tree["path"].as_str().unwrap());
    assert_eq!(tree["managed"], true);
    for option in [
        json!({"directory":target, "deleteRemoteBranch":true}),
        json!({"directory":target, "deleteRemoteBranch":"false"}),
        json!({"directory":target, "force":true}),
        json!({"directory":target, "deleteLocalBranch":"true"}),
    ] {
        assert!(sandbox
            .call("POST", "worktrees/validate-remove", option.clone())
            .is_err());
        assert!(sandbox.call("DELETE", "worktrees", option).is_err());
        assert!(target.join(".git").is_file());
    }
    let remove = json!({"directory":target,"deleteRemoteBranch":false});
    let validate = || sandbox.call("POST", "worktrees/validate-remove", remove.clone());
    assert_eq!(validate()?, json!({"ok":true}));
    assert!(target.join(".git").is_file());
    let local = target.join("local-only");
    fs::create_dir(&local)?;
    let sample = local.join("sample");
    fs::write(&sample, "keep")?;
    let result = sandbox.call("DELETE", "worktrees", remove.clone());
    assert!(sample.is_file(), "ignored content removed: {result:?}");
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(validate().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(fs::read_to_string(&sample)?, "keep");
    fs::remove_file(sample)?;
    fs::remove_dir(local)?;
    assert_eq!(validate()?, json!({"ok":true}));
    assert_eq!(sandbox.call("DELETE", "worktrees", remove)?["success"], true);
    Ok(())
}

fn create_tree(name: &str) -> Value {
    json!({"mode":"new","branchName":name,"worktreeName":name})
}

fn add_external(primary: &Path, target: &Path, branch: &str) -> io::Result<()> {
    assert!(Command::new("git")
        .current_dir(primary)
        .args(["worktree", "add", "-b", branch, "--"])
        .arg(target)
        .arg("main")
        .status()?
        .success());
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn replacement_and_unverified_siblings_remain_readable_but_cannot_be_removed() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    let tree = sandbox.call("POST", "worktrees", create_tree("managed"))?;
    let path = Path::new(tree["path"].as_str().unwrap());
    let sibling = path.with_file_name("legacy");
    add_external(&primary, &sibling, "legacy")?;
    let check = |target: &Path| {
        sandbox.call(
            "POST",
            "worktrees/validate-remove",
            json!({"directory":target,"deleteLocalBranch":false}),
        )
    };
    assert_eq!(check(path)?, json!({"ok":true}));
    assert!(Command::new("git")
        .current_dir(&primary)
        .args(["worktree", "remove", "--"])
        .arg(path)
        .status()?
        .success());
    add_external(&primary, path, "replacement")?;
    for target in [path, sibling.as_path()] {
        let root = sandbox.call_at(target, "GET", "primary-root", Value::Null)?;
        assert_eq!(
            Path::new(root["root"].as_str().unwrap()).canonicalize()?,
            primary.canonicalize()?
        );
        let result = sandbox.call("DELETE", "worktrees", json!({"directory":target}));
        assert_eq!(check(target).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(target.join(".git").is_file());
    }
    let list = sandbox.call("GET", "worktrees", Value::Null)?;
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row["managed"] == false));
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn managed_trees_follow_storage_switch_and_reopen_across_roots() -> io::Result<()> {
    use gcode_core::worktrees::route_with_history;
    use gcode_sessions::Repository;
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    let first = sandbox.0.join("data");
    let second = sandbox.0.join("新数据");
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("directory", primary.to_str().unwrap())
        .finish();
    let uri = format!("/api/git/worktrees?{query}");
    let call = |repo: &Repository, method: &str, body: Value| {
        route_with_history(&repo.data_roots(), method, &uri, &body).unwrap()
    };
    let repo = Repository::open(&first)?;
    let previous = call(&repo, "POST", create_tree("previous"))?;
    repo.set_data_dir(&second)?;
    let current = call(&repo, "POST", create_tree("current"))?;
    drop(repo);
    let repo = Repository::open(&first)?;
    assert_eq!(repo.data_dir(), second);
    let list = call(&repo, "GET", Value::Null)?;
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["managed"], false);
    assert!(rows[1..].iter().all(|row| row["managed"] == true));
    for (tree, base) in [(previous, &first), (current, &second)] {
        let target = Path::new(tree["path"].as_str().unwrap());
        assert!(target.starts_with(base.join("worktrees")));
        let root = sandbox.call_at(target, "GET", "primary-root", Value::Null)?;
        assert_eq!(
            Path::new(root["root"].as_str().unwrap()).canonicalize()?,
            primary.canonicalize()?
        );
        let remove = json!({"directory":target});
        let file = target.join("local.txt");
        fs::write(&file, "pending")?;
        assert_eq!(
            call(&repo, "DELETE", remove.clone()).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read_to_string(&file)?, "pending");
        fs::remove_file(file)?;
        assert_eq!(call(&repo, "DELETE", remove)?["success"], true);
        assert!(!target.exists());
    }
    assert_eq!(call(&repo, "GET", Value::Null)?.as_array().unwrap().len(), 1);
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn archived_nested_session_pins_tree_after_alias_redirect_and_restart() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    let app = gcode_core::Application::open(&sandbox.0)?;
    app.sessions.set_data_dir(&sandbox.0.join("data"))?;
    let tree = sandbox.call("POST", "worktrees", create_tree("pinned"))?;
    let dir = Path::new(tree["path"].as_str().unwrap());
    let relative = Path::new("nested").join("child");
    fs::create_dir_all(dir.join(&relative))?;
    fs::create_dir_all(primary.join(&relative))?;
    let alias = sandbox.0.join("linked project");
    let point_at = |target: &Path| -> io::Result<()> {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &alias)?;
        #[cfg(windows)]
        assert!(Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg("New-Item -ItemType Junction -Path $env:GCODE_TEST_LINK -Target $env:GCODE_TEST_SOURCE -ErrorAction Stop | Out-Null")
            .env("GCODE_TEST_LINK", &alias)
            .env("GCODE_TEST_SOURCE", gcode_sessions::resolved_project(target)?)
            .status()?
            .success());
        assert_eq!(alias.canonicalize()?, target.canonicalize()?);
        Ok(())
    };
    #[cfg(unix)]
    let unlink = || fs::remove_file(&alias);
    #[cfg(windows)]
    let unlink = || fs::remove_dir(&alias);
    point_at(dir)?;
    let display = alias.join(&relative);
    let archived = app.sessions.create(&display)?.header().id.clone();
    let direct = app.sessions.create(dir)?.header().id.clone();
    app.sessions.archive(&archived, true)?;
    let page = app.sessions.list(None, true, "", 0, 10)?;
    assert_eq!(page.items[0].id, archived);
    let original = gcode_sessions::resolved_project(&dir.join(&relative))?;
    assert_eq!(page.items[0].project_root.as_ref(), Some(&original));
    drop(app);
    unlink()?;
    point_at(&primary)?;
    let app = gcode_core::Application::open(&sandbox.0)?;
    assert!(app.sessions.resume(&archived)?.project_root().is_err());
    let result = app.delete_session(&direct, dir, true, |_, _| {})?;
    assert_eq!(result["worktree"], "shared");
    assert!(app.sessions.resolve(&direct).is_err());
    assert!(dir.exists());
    unlink()?;
    point_at(dir)?;
    assert_eq!(app.sessions.resume(&archived)?.project_root()?, original);
    app.delete_session(&archived, &display, true, |_, _| {})?;
    unlink()?;
    let last = app.sessions.create(dir)?.header().id.clone();
    let result = app.delete_session(&last, dir, true, |_, _| {})?;
    assert_eq!(result["worktree"], "removed");
    assert!(!dir.exists());
    assert!(primary.exists());
    Ok(())
}

#[test]
#[ignore = "需要明确授权在独立临时仓库中执行 Git 命令"]
fn session_deletion_releases_only_exclusive_clean_managed_trees() -> io::Result<()> {
    let sandbox = Sandbox::new()?;
    let primary = sandbox.0.join("project");
    initialize(&primary)?;
    let app = gcode_core::Application::open(&sandbox.0)?;
    app.sessions.set_data_dir(&sandbox.0.join("data"))?;
    let create =
        |dir: &Path| -> io::Result<String> { Ok(app.sessions.create(dir)?.header().id.clone()) };
    let delete = |id: &str, dir: &Path| app.delete_session(id, dir, true, |_, _| {});
    assert_eq!(delete(&create(&primary)?, &primary)?["worktree"], "none");
    let tree = sandbox.call("POST", "worktrees", create_tree("exclusive"))?;
    let dir = Path::new(tree["path"].as_str().unwrap());
    let first = create(dir)?;
    let second = create(dir)?;
    app.sessions.archive(&second, true)?;
    assert_eq!(delete(&first, dir)?["worktree"], "shared");
    assert!(dir.exists());
    assert_eq!(delete(&second, dir)?["worktree"], "removed");
    assert!(!dir.exists());
    assert!(primary.exists());
    let tree = sandbox.call("POST", "worktrees", create_tree("dirty"))?;
    let dir = Path::new(tree["path"].as_str().unwrap());
    let id = create(dir)?;
    fs::write(dir.join("keep.txt"), "user edits")?;
    assert_eq!(delete(&id, dir)?["worktree"], "retained");
    assert_eq!(fs::read_to_string(dir.join("keep.txt"))?, "user edits");
    Ok(())
}
