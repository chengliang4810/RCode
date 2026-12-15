use gcode_core::transfer::Transfer;
use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Read, Seek, SeekFrom},
    path::PathBuf,
};
struct Temp(PathBuf);
#[test]
fn preview_preserves_charset_and_binary_bytes() {
    let (root, service) = setup();
    for (name, mime) in [
        ("文档 + &.html", "text/html; charset=utf-8"),
        ("style.css", "text/css; charset=utf-8"),
        ("app.js", "application/javascript; charset=utf-8"),
        ("raw.bin", "application/octet-stream"),
    ] {
        let path = root.0.join("project").join(name);
        let bytes = if name.ends_with(".bin") {
            &[0xff, 0, 0x80][..]
        } else {
            "<p>资源预览</p>".as_bytes()
        };
        fs::write(&path, bytes).unwrap();
        let path = path.to_str().unwrap().replace('\\', "/");
        let encoded = path
            .trim_start_matches('/')
            .split('/')
            .map(|part| {
                url::form_urlencoded::byte_serialize(part.as_bytes())
                    .collect::<String>()
                    .replace('+', "%20")
            })
            .collect::<Vec<_>>()
            .join("/");
        let route = format!("/api/fs/serve/{encoded}?path=ignored");
        let mut reply = service.download("GET", &route, &HashMap::new()).unwrap();
        assert_eq!(reply.headers["Content-Type"], mime);
        assert_eq!(reply.headers["X-Content-Type-Options"], "nosniff");
        let mut content = Vec::new();
        reply
            .file
            .take()
            .unwrap()
            .read_to_end(&mut content)
            .unwrap();
        assert_eq!(content, bytes);
    }
    for route in [
        "/api/fs/serve/%2e%2e/unsafe",
        "/api/fs/serve/test%",
        "/api/fs/serve/a%00b",
    ] {
        assert!(gcode_core::transfer::preview_path(route).is_err());
    }
}

#[test]
fn contact_upload_is_scoped_to_assistant_and_generation() {
    let (root, _) = setup();
    let data = root.0.join("data");
    let service = Transfer::for_contact(&data, "assistant 1".into(), 2).unwrap();
    let uri = "/api/gcode/assistants/assistant%201/contact/attachments/upload-1";
    let put = format!("{uri}?generation=2");
    let headers = HashMap::from([
        ("X-Content-Size".into(), "3".into()),
        (
            "X-Content-Sha256".into(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        ),
        (
            "X-Attachment-Filename".into(),
            "%E6%96%87%E4%BB%B6.txt".into(),
        ),
        ("Content-Type".into(), "text/plain".into()),
    ]);
    let desc = service.upload(&put, &headers, &b"abc"[..]).unwrap();
    assert_eq!(desc["filename"], "文件.txt");
    assert_eq!(desc["generation"], 2);
    assert_eq!(service.upload(&put, &headers, &b"abc"[..]).unwrap(), desc);
    assert!(service
        .upload(&format!("{uri}?generation=1"), &headers, &b"abc"[..])
        .is_err());
    let head = service.download("HEAD", uri, &headers).unwrap();
    assert_eq!(head.headers["ETag"], desc["sha256"].to_string());
    let mut conditional = HashMap::from([
        ("Range".into(), "bytes=1-".into()),
        ("If-Range".into(), head.headers["ETag"].clone()),
    ]);
    let part = service.download("GET", uri, &conditional).unwrap();
    assert_eq!((part.status, part.offset, part.length), (206, 1, 2));
    drop(part);
    conditional.insert("If-Range".into(), "\"stale\"".into());
    let full = service.download("GET", uri, &conditional).unwrap();
    assert_eq!((full.status, full.offset, full.length), (200, 0, 3));
    drop(full);
    assert_eq!(head.headers["Content-Type"], "text/plain");
    assert_eq!(head.length, 3);
    let mut data_read = Vec::new();
    service
        .download("GET", uri, &headers)
        .unwrap()
        .file
        .unwrap()
        .read_to_end(&mut data_read)
        .unwrap();
    assert_eq!(data_read, b"abc");
    let (path, authoritative) =
        gcode_core::transfer::contact_attachment(&data, "assistant 1", "upload-1", 2).unwrap();
    assert_eq!(authoritative, desc);
    assert!(gcode_core::transfer::contact_attachment(&data, "assistant 1", "upload-1", 3).is_err());
    assert!(gcode_core::transfer::contact_attachment(&data, "assistant 2", "upload-1", 2).is_err());
    let next = root.0.join("next");
    fs::create_dir(&next).unwrap();
    let switched = |generation| {
        Transfer::for_contact(&next, "assistant 1".into(), generation)
            .unwrap()
            .with_history(vec![data.clone(), root.0.join("offline")])
    };
    assert_eq!(
        switched(2).download("HEAD", &put, &headers).unwrap().length,
        3
    );
    assert!(switched(3).download("GET", uri, &headers).is_err());
    assert!(switched(2)
        .download("GET", &format!("{uri}?generation=1"), &headers)
        .is_err());
    assert!(!next.join("contact-attachments").exists());
    let current = switched(2);
    current.upload(&put, &headers, &b"abc"[..]).unwrap();
    let (new_path, _) =
        gcode_core::transfer::contact_attachment(&next, "assistant 1", "upload-1", 2).unwrap();
    fs::write(new_path, "bad").unwrap();
    assert!(current.download("GET", uri, &headers).is_err());
    fs::write(path, "bad").unwrap();
    assert!(service.download("GET", uri, &headers).is_err());
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}
fn setup() -> (Temp, Transfer) {
    let root = Temp(std::env::temp_dir().join(format!(
        "gcode-transfer-{}",
        gcode_sessions::new_message_id().unwrap()
    )));
    let project = root.0.join("project");
    fs::create_dir_all(&project).unwrap();
    let service = Transfer::new(&project, &root.0.join("data")).unwrap();
    (root, service)
}
#[test]
fn oversized_images_are_rejected_for_both_prompt_and_contact_uploads() {
    let (root, prompt) = setup();
    let contact = Transfer::for_contact(&root.0.join("data"), "assistant".into(), 1).unwrap();
    let length = (gcode_tools::MAX_IMAGE_BYTES + 1).to_string();
    for mime in ["image/png", "application/octet-stream"] {
        let headers = HashMap::from([
            ("Content-Length".into(), length.clone()),
            ("Content-Type".into(), mime.into()),
            ("X-GCode-Sha256".into(), "a".repeat(64)),
            ("X-Content-Sha256".into(), "a".repeat(64)),
        ]);
        for (transfer, uri) in [
            (&prompt, "/api/fs/prompt-attachments/one"),
            (
                &contact,
                "/api/gcode/assistants/assistant/contact/attachments/one?generation=1",
            ),
        ] {
            let mut header = [0; 32];
            header[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
            let error = transfer.upload(uri, &headers, &header[..]).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidInput);
            assert_eq!(error.to_string(), "image exceeds 24 MiB");
        }
    }
}

#[test]
fn upload_integrity_and_retry() {
    let (root, t) = setup();
    let uri = "/api/fs/prompt-attachments/abc-123?storage=temporary";
    let mut h = HashMap::from([
        ("X-GCode-Content-Length".into(), "3".into()),
        ("X-GCode-Mime".into(), "text/plain; charset=utf-8".into()),
    ]);
    assert!(t.upload(uri, &h, &b"abc"[..]).is_err());
    h.insert(
        "X-GCode-Sha256".into(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
    );
    assert!(t.upload(uri, &h, &b"bad"[..]).is_err());
    let result = t.upload(uri, &h, &b"abc"[..]).unwrap();
    assert_eq!(t.upload(uri, &h, &b"abc"[..]).unwrap(), result);
    let path = result["path"].as_str().unwrap();
    assert!(path.ends_with(".txt"));
    assert_eq!(fs::read(path).unwrap(), b"abc");
    let next = root.0.join("next");
    let switched = Transfer::new(&root.0.join("project"), &next)
        .unwrap()
        .with_history(vec![root.0.join("data")]);
    let raw = |path: &str| {
        format!(
            "/api/fs/raw?path={}",
            url::form_urlencoded::byte_serialize(path.as_bytes()).collect::<String>()
        )
    };
    assert_eq!(switched.download("GET", &raw(path), &h).unwrap().length, 3);
    let unrelated = root.0.join("data/settings.json");
    fs::write(&unrelated, "{}").unwrap();
    assert!(switched
        .download("GET", &raw(unrelated.to_str().unwrap()), &h)
        .is_err());
    let new = switched.upload(uri, &h, &b"abc"[..]).unwrap();
    assert_ne!(new["path"], result["path"]);
    fs::write(path, b"bad").unwrap();
    assert!(t.upload(uri, &h, &b"abc"[..]).is_err());
}
#[test]
fn revoked_after_copy_discards_staged_upload() -> std::io::Result<()> {
    let (root, transfer) = setup();
    let project = root.0.join("project");
    let source = root.0.join("mobile.bin");
    let payload = vec![0xa5; 131_073];
    fs::write(&source, &payload)?;
    let headers = HashMap::from([("Content-Length".into(), payload.len().to_string())]);
    let result = transfer.upload_checked(
        "/api/fs/upload?path=copy.bin",
        &headers,
        fs::File::open(&source)?,
        || {
            if let Some(staged) = fs::read_dir(&project)?.next().transpose()? {
                assert_eq!(staged.path().extension().unwrap(), "upload");
                assert_eq!(fs::read(staged.path())?, payload);
                return Err(ErrorKind::PermissionDenied.into());
            }
            Ok(())
        },
    );
    assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
    assert_eq!(fs::read_dir(project)?.count(), 0);
    Ok(())
}

#[test]
fn project_upload_no_clobber() {
    let (root, t) = setup();
    let uri = "/api/fs/upload?path=数据.bin";
    let h = HashMap::from([("Content-Length".into(), "3".into())]);
    for body in [&b""[..], &b"1234"[..]] {
        assert!(t.upload(uri, &h, body).is_err())
    }
    assert!(t
        .upload("/api/fs/upload?path=../bad", &h, &b"123"[..])
        .is_err());
    t.upload(uri, &h, &b"123"[..]).unwrap();
    assert_eq!(
        t.upload(uri, &h, &b"456"[..]).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(root.0.join("project/数据.bin")).unwrap(), b"123");
    assert_eq!(fs::read_dir(root.0.join("project")).unwrap().count(), 1);
}

#[test]
fn upload_preserves_binary_content_across_chunks() {
    let (root, t) = setup();
    let src = root.0.join("original.bin");
    let bytes: Vec<u8> = (0..=255u8).cycle().take(196_613).collect();
    fs::write(&src, &bytes).unwrap();
    let headers = HashMap::from([("content-length".into(), bytes.len().to_string())]);
    let result = t
        .upload(
            "/api/fs/upload?path=copy.bin",
            &headers,
            fs::File::open(&src).unwrap(),
        )
        .unwrap();
    assert_eq!(result["size"], bytes.len());
    let mut response = t
        .download("GET", "/api/fs/raw?path=copy.bin", &HashMap::new())
        .unwrap();
    let mut received = Vec::new();
    response
        .file
        .take()
        .unwrap()
        .read_to_end(&mut received)
        .unwrap();
    assert_eq!(received, bytes);
    let outside: String =
        url::form_urlencoded::byte_serialize(src.to_string_lossy().as_bytes()).collect();
    let err = t
        .download(
            "GET",
            &format!("/api/fs/raw?path={outside}"),
            &HashMap::new(),
        )
        .err()
        .unwrap();
    assert_eq!(err.kind(), ErrorKind::PermissionDenied);
}
#[test]
fn ranges_identify_same_size_replacements_and_reject_mid_read_edits() -> std::io::Result<()> {
    let (root, transfer) = setup();
    let uri = "/api/fs/raw?path=movie.bin";
    let path = root.0.join("project/movie.bin");
    let replacement = path.with_file_name("new.bin");
    fs::write(&path, b"abcd1234")?;
    let modified = path.metadata()?.modified()?;
    let tag = transfer.download("HEAD", uri, &HashMap::new())?.headers["ETag"].clone();
    assert!(tag.starts_with('"') && tag.ends_with('"') && tag.len() > 2);
    let range = |value: &str| {
        transfer.download("GET", uri, &HashMap::from([("Range".into(), value.into())]))
    };
    let first = range("bytes=0-3")?;
    assert_eq!(first.headers["ETag"], tag);
    assert_eq!(first.headers["Content-Range"], "bytes 0-3/8");
    let mut data = [0; 4];
    first.file.unwrap().read_exact(&mut data)?;
    assert_eq!(&data, b"abcd");
    let resume = |version: &str| {
        transfer.download(
            "GET",
            uri,
            &HashMap::from([
                ("Range".into(), "bytes=4-7".into()),
                ("If-Range".into(), version.into()),
            ]),
        )
    };
    assert_eq!(resume(&tag)?.status, 206);
    assert_eq!(resume(&format!("W/{tag}"))?.status, 200);
    fs::write(&replacement, b"ijkl5678")?;
    fs::File::options()
        .write(true)
        .open(&replacement)?
        .set_modified(modified)?;
    fs::rename(replacement, &path)?;
    let restarted = resume(&tag)?;
    assert_eq!(
        (restarted.status, restarted.offset, restarted.length),
        (200, 0, 8)
    );
    assert!(!restarted.headers.contains_key("Content-Range"));
    let mut whole = [0; 8];
    restarted.file.unwrap().read_exact(&mut whole)?;
    assert_eq!(&whole, b"ijkl5678");
    let second = range("bytes=4-7")?;
    assert_eq!(second.headers["Content-Range"], "bytes 4-7/8");
    assert_ne!(second.headers["ETag"], tag);
    assert_eq!(
        second.headers["ETag"],
        transfer.download("HEAD", uri, &HashMap::new())?.headers["ETag"]
    );
    let mut file = second.file.unwrap();
    file.seek(SeekFrom::Start(second.offset))?;
    file.read_exact(&mut data[..2])?;
    assert_eq!(&data[..2], b"56");
    fs::write(&path, b"ijkl5600")?;
    assert_eq!(
        file.read_exact(&mut data[2..]).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert_ne!(range("bytes=6-7")?.headers["ETag"], second.headers["ETag"]);
    Ok(())
}

#[test]
fn disjoint_ranges_share_the_large_file_version() -> std::io::Result<()> {
    let (root, transfer) = setup();
    let uri = "/api/fs/raw?path=large.bin";
    let size = 64 * 1024 * 1024;
    fs::File::create(root.0.join("project/large.bin"))?.set_len(size)?;
    let started = std::time::Instant::now();
    let head = transfer.download("HEAD", uri, &HashMap::new())?;
    assert_eq!(head.length, size);
    for i in 1..=32 {
        let end = i * (size / 32) - 1;
        let headers = HashMap::from([("Range".into(), format!("bytes={}-{end}", end - 4095))]);
        let response = transfer.download("GET", uri, &headers)?;
        assert_eq!(response.status, 206);
        assert_eq!(response.headers["ETag"], head.headers["ETag"]);
        assert_eq!(response.length, 4096);
        let mut file = response.file.unwrap();
        file.seek(SeekFrom::Start(response.offset))?;
        file.read_exact(&mut [0; 4096])?;
    }
    println!("64 MiB, 32 ranges of 4096 bytes: {:?}", started.elapsed());
    Ok(())
}

#[test]
fn download_metadata_ignores_resume_offset_even_after_truncation() -> std::io::Result<()> {
    let (root, transfer) = setup();
    let uri = "/api/fs/raw?path=mobile.bin&download=true";
    let path = root.0.join("project/mobile.bin");
    let resume = HashMap::from([("Range".into(), "bytes=4-".into())]);
    for bytes in [&b"abcdefgh"[..], b"ab", b""] {
        fs::write(&path, bytes)?;
        let full = transfer.download("GET", uri, &HashMap::new())?;
        let head = transfer.download("HEAD", uri, &resume)?;
        assert_eq!(head.status, 200);
        assert_eq!(head.length, bytes.len() as u64);
        assert_eq!(head.headers, full.headers);
        assert!(head.file.is_none());
        let partial = transfer.download("GET", uri, &resume)?;
        assert_eq!(partial.status, if bytes.len() > 4 { 206 } else { 416 });
    }
    Ok(())
}

#[test]
fn downloads_handle_ranges() {
    let (root, t) = setup();
    let uri = "/api/fs/raw?path=测试+1.txt&download=true";
    let path = root.0.join("project/测试 1.txt");
    fs::write(&path, b"abcdefgh").unwrap();
    for (range, expected) in [
        ("bytes=2-5", "cdef"),
        ("bytes=4-", "efgh"),
        ("bytes=-3", "fgh"),
        ("bytes=7-20", "h"),
    ] {
        let h = HashMap::from([("range".into(), range.into())]);
        let r = t.download("GET", uri, &h).unwrap();
        assert_eq!(r.status, 206);
        assert!(r.headers["Content-Disposition"].contains("%20"));
        let mut f = r.file.unwrap();
        f.seek(SeekFrom::Start(r.offset)).unwrap();
        let mut content = String::new();
        f.take(r.length).read_to_string(&mut content).unwrap();
        assert_eq!(content, expected);
    }
    let head = t.download("HEAD", uri, &HashMap::new()).unwrap();
    assert!(head.file.is_none());
    assert_eq!(head.length, 8);
    for range in ["bytes=8-", "bytes=2-1", "bytes=-0", "bytes=0-1,3-4"] {
        let r = t
            .download("GET", uri, &HashMap::from([("Range".into(), range.into())]))
            .unwrap();
        assert_eq!(r.status, 416);
        assert!(r.file.is_none());
        assert_eq!(r.headers["Content-Range"], "bytes */8");
    }
    fs::write(path, []).unwrap();
    assert_eq!(t.download("GET", uri, &HashMap::new()).unwrap().length, 0);
    assert!(t
        .download("GET", "/api/fs/raw?path=%2E%2E/secret", &HashMap::new())
        .is_err());
}

#[test]
fn commit_never_publishes_or_unlinks_a_replaced_stage() -> std::io::Result<()> {
    for cancel in [true, false] {
        let (root, transfer) = setup();
        let project = root.0.join("project");
        let destination = project.join("received.bin");
        let checked = std::cell::Cell::new(false);
        let result = transfer.upload_checked(
            "/api/fs/upload?path=received.bin",
            &HashMap::from([("Content-Length".into(), "3".into())]),
            &b"abc"[..],
            || {
                if let Some(entry) = fs::read_dir(&project)?.next().transpose()? {
                    let staged = entry.path();
                    assert_eq!(fs::read(&staged)?, b"abc");
                    checked.set(true);
                    #[cfg(windows)]
                    {
                        assert!(fs::write(&staged, b"mutated").is_err());
                        assert!(fs::rename(&staged, root.0.join("moved")).is_err());
                        assert!(fs::remove_file(&staged).is_err());
                    }
                    #[cfg(unix)]
                    {
                        fs::rename(&staged, root.0.join("moved"))?;
                        fs::write(&staged, b"other")?;
                    }
                    if cancel {
                        return Err(ErrorKind::PermissionDenied.into());
                    }
                }
                Ok(())
            },
        );
        assert!(checked.get());
        #[cfg(windows)]
        if cancel {
            assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
            assert_eq!(fs::read_dir(&project)?.count(), 0);
        } else {
            result?;
            assert_eq!(fs::read(&destination)?, b"abc");
            assert_eq!(fs::read_dir(&project)?.count(), 1);
        }
        #[cfg(unix)]
        {
            assert!(result.is_err());
            assert!(!destination.exists());
            assert_eq!(
                fs::read(fs::read_dir(&project)?.next().unwrap()?.path())?,
                b"other"
            );
        }
    }
    Ok(())
}

#[test]
fn disconnect_after_a_complete_chunk_discards_only_the_partial_file() -> std::io::Result<()> {
    use std::io::Write;
    use std::net::{Shutdown, TcpListener, TcpStream};
    let (root, transfer) = setup();
    let project = root.0.join("project");
    let destination = project.join("existing.bin");
    fs::write(&destination, b"original")?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let mut sender = TcpStream::connect(listener.local_addr()?)?;
    let (receiver, _) = listener.accept()?;
    let writer = std::thread::spawn(move || {
        sender.write_all(&vec![42; 65537])?;
        sender.shutdown(Shutdown::Write)
    });
    let result = transfer.upload(
        "/api/fs/upload?path=existing.bin",
        &HashMap::from([("Content-Length".into(), "131072".into())]),
        receiver,
    );
    writer.join().unwrap()?;
    assert_eq!(result.unwrap_err().kind(), ErrorKind::UnexpectedEof);
    assert_eq!(fs::read(destination)?, b"original");
    assert_eq!(fs::read_dir(project)?.count(), 1);
    Ok(())
}

#[test]
fn concurrent_creation_during_upload_keeps_the_original() -> std::io::Result<()> {
    let (root, transfer) = setup();
    let project = root.0.join("project");
    let destination = project.join("original.bin");
    let result = transfer.upload_checked(
        "/api/fs/upload?path=original.bin",
        &HashMap::from([("Content-Length".into(), "3".into())]),
        &b"abc"[..],
        || {
            if fs::read_dir(&project)?.next().is_some() {
                fs::write(&destination, b"original")?;
            }
            Ok(())
        },
    );
    assert_eq!(result.unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(destination)?, b"original");
    assert_eq!(fs::read_dir(project)?.count(), 1);
    Ok(())
}

#[cfg(windows)]
#[test]
fn terminating_upload_process_discards_partial_file_and_preserves_original() -> std::io::Result<()>
{
    use std::io::{self, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    const PORT: &str = "GCODE_TRANSFER_TEST_CHILD_PORT";
    const TIMEOUT: Duration = Duration::from_secs(10);

    struct Upload {
        socket: TcpStream,
        received: usize,
    }
    impl Read for Upload {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.received == 65536 {
                self.socket.write_all(b"next")?;
            }
            let n = self.socket.read(buffer)?;
            self.received += n;
            Ok(n)
        }
    }
    if let Ok(port) = std::env::var(PORT) {
        let root = std::env::current_dir()?;
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("gcode-transfer-"));
        assert_eq!(
            root.parent().unwrap().canonicalize()?,
            std::env::temp_dir().canonicalize()?
        );
        let socket = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port.parse::<u16>().unwrap()).into(),
            TIMEOUT,
        )?;
        socket.set_read_timeout(Some(TIMEOUT))?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        let transfer = Transfer::new(&root.join("project"), &root.join("data"))?;
        transfer.upload(
            "/api/fs/upload?path=existing.bin",
            &HashMap::from([("Content-Length".into(), "131072".into())]),
            Upload {
                socket,
                received: 0,
            },
        )?;
        panic!("upload completed without the second chunk");
    }

    struct Worker(Child);
    impl Drop for Worker {
        fn drop(&mut self) {
            if matches!(self.0.try_wait(), Ok(None)) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }
    let (root, _) = setup();
    let project = root.0.join("project");
    let destination = project.join("existing.bin");
    fs::write(&destination, b"original")?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let mut worker = Worker(
        Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "terminating_upload_process_discards_partial_file_and_preserves_original",
            ])
            .current_dir(&root.0)
            .env(PORT, listener.local_addr()?.port().to_string())
            .spawn()?,
    );
    let deadline = Instant::now() + TIMEOUT;
    let mut sender = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                assert!(
                    worker.0.try_wait()?.is_none(),
                    "upload child exited before connecting"
                );
                assert!(
                    Instant::now() < deadline,
                    "upload child connection timed out"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(e),
        }
    };
    sender.set_nonblocking(false)?;
    sender.set_write_timeout(Some(TIMEOUT))?;
    sender.set_read_timeout(Some(TIMEOUT))?;
    sender.write_all(&vec![42; 65536])?;
    let mut progress = [0; 4];
    sender.read_exact(&mut progress)?;
    assert_eq!(&progress, b"next");
    assert_eq!(fs::read(&destination)?, b"original");
    worker.0.kill()?;
    assert!(!worker.0.wait()?.success());
    assert_eq!(fs::read(destination)?, b"original");
    assert_eq!(fs::read_dir(project)?.count(), 1);
    Ok(())
}
