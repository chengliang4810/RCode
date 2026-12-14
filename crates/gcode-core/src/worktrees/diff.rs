use super::{git, git_bytes, invalid};
use serde_json::{json, Value};
use std::{
    fs,
    io::{ErrorKind, Read, Result},
    path::{Component, Path},
};

const MAX_BYTES: u64 = 2 * 1024 * 1024;

fn parameters(q: &str) -> Result<(String, bool)> {
    let (mut name, mut staged) = (None, None);
    for (k, v) in url::form_urlencoded::parse(q.as_bytes()) {
        match k.as_ref() {
            "path" if name.is_none() => name = Some(v.into_owned()),
            "staged" if staged.is_none() => {
                staged = Some(v.parse().map_err(|_| invalid("invalid stage"))?)
            }
            "path" | "staged" => return Err(invalid("duplicate diff parameter")),
            _ => (),
        }
    }
    let name = name.ok_or_else(|| invalid("missing diff path"))?;
    if name.contains(['\0', '\r', '\n'])
        || Path::new(&name)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        || name
            .split('/')
            .any(|s| s.is_empty() || s == "." || s.eq_ignore_ascii_case(".git"))
        || cfg!(windows) && name.contains(['\\', ':'])
    {
        return Err(invalid("invalid diff path"));
    }
    Ok((name, staged.unwrap_or(false)))
}

fn blob(dir: &Path, oid: &str) -> Result<Vec<u8>> {
    if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ErrorKind::InvalidData.into());
    }
    if oid.bytes().all(|b| b == b'0') {
        return Ok(vec![]);
    }
    let size = git(dir, &["cat-file", "-s", oid])?;
    if size
        .trim()
        .parse::<u64>()
        .map_err(|_| ErrorKind::InvalidData)?
        > MAX_BYTES
    {
        return Err(ErrorKind::FileTooLarge.into());
    }
    git_bytes(dir, &["cat-file", "blob", oid])
}

fn working(root: &Path, name: &str) -> Result<Vec<u8>> {
    let path = root.join(name);
    let meta = path.symlink_metadata()?;
    if meta.is_symlink() {
        return Ok(fs::read_link(&path)?
            .as_os_str()
            .as_encoded_bytes()
            .to_vec());
    }
    if !meta.is_file() || !path.canonicalize()?.starts_with(root) {
        return Err(invalid("invalid working file"));
    }
    let mut bytes = vec![];
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

fn added(name: &str, text: &str) -> String {
    let mut patch = format!("--- /dev/null\n+++ b/{name}\n");
    if text.is_empty() {
        return patch;
    }
    patch.push_str(&format!("@@ -0,0 +1,{} @@\n", text.lines().count()));
    for line in text.split_inclusive('\n') {
        patch.push('+');
        patch.push_str(line)
    }
    if !text.ends_with('\n') {
        patch.push_str("\n\\ No newline at end of file\n")
    }
    patch
}

pub(super) fn read(dir: &Path, q: &str, patch: bool) -> Result<Value> {
    let (name, staged) = parameters(q)?;
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    let root = Path::new(top.trim_end_matches(['\r', '\n'])).canonicalize()?;
    let mut args = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--no-abbrev",
    ];
    if staged {
        args.push("--cached")
    }
    let raw = git(
        &root,
        &[args.as_slice(), &["--raw", "-z", "--", &name]].concat(),
    )?;
    let untracked = raw.is_empty()
        && !staged
        && git(
            &root,
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                &name,
            ],
        )? == format!("{name}\0");
    let (before, after) = if untracked {
        (vec![], working(&root, &name)?)
    } else if raw.is_empty() {
        if patch {
            return Ok(json!({"diff":""}));
        }
        return Err(ErrorKind::NotFound.into());
    } else {
        let mut records = raw.split_terminator('\0');
        let header = records.next().ok_or(ErrorKind::InvalidData)?;
        if records.next() != Some(name.as_str()) || records.next().is_some() {
            return Err(invalid("expected one file"));
        }
        let fields: Vec<_> = header.split_ascii_whitespace().collect();
        let [old_mode, new_mode, old, new, status] = fields.as_slice() else {
            return Err(ErrorKind::InvalidData.into());
        };
        if *old_mode == ":160000" || *new_mode == "160000" || *status == "U" {
            return Err(ErrorKind::Unsupported.into());
        }
        let after = if staged {
            blob(&root, new)?
        } else if *status == "D" {
            vec![]
        } else {
            working(&root, &name)?
        };
        (blob(&root, old)?, after)
    };
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).ok().filter(|s| !s.contains('\0'));
    let (Some(original), Some(modified)) = (text(before), text(after)) else {
        return Ok(if patch {
            json!({"diff":format!("Binary files a/{name} and b/{name} differ\n")})
        } else {
            json!({"original":"","modified":"","isBinary":true})
        });
    };
    if !patch {
        return Ok(json!({"original":original,"modified":modified,"isBinary":false}));
    }
    let diff = if untracked {
        added(&name, &modified)
    } else {
        args.extend(["--", &name]);
        git(&root, &args)?
    };
    Ok(json!({"diff":diff}))
}
