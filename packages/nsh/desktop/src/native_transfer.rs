use crate::{
    core_host::CoreHost,
    native_http::{Reply, StreamAccess, json_reply},
};
use futures_util::stream;
use gcode_core::transfer::{Download, Transfer};
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    Request, Response,
    body::{Bytes, Frame, Incoming},
};
use std::{
    collections::HashMap,
    io::{self, Error, ErrorKind, Read, Result, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tokio::{sync::mpsc, task::spawn_blocking};

const CHUNK: usize = 64 * 1024;
type Headers = HashMap<String, String>;

fn invalid() -> Error {
    ErrorKind::InvalidInput.into()
}
fn project(uri: &hyper::Uri, data: &Path) -> Result<PathBuf> {
    let params: Headers = url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    if uri.path().starts_with("/api/fs/prompt-attachments/") {
        return Ok(data.to_owned());
    }
    if let Some(dir) = params.get("directory").filter(|s| !s.is_empty()) {
        let root = Path::new(dir);
        return root
            .is_absolute()
            .then(|| root.to_owned())
            .ok_or_else(invalid);
    }
    if uri.path().starts_with("/api/fs/serve/") {
        let file = gcode_core::transfer::preview_path(uri.path())?;
        return file.parent().map(Path::to_owned).ok_or_else(invalid);
    }
    let file = Path::new(params.get("path").ok_or_else(invalid)?);
    if !file.is_absolute() {
        return Err(invalid());
    }
    Ok(file.parent().ok_or_else(invalid)?.to_owned())
}

fn check(grant: &StreamAccess) -> Result<()> {
    grant
        .valid()
        .then_some(())
        .ok_or_else(|| ErrorKind::PermissionDenied.into())
}

struct Upload {
    receiver: mpsc::Receiver<Option<Bytes>>,
    pending: Bytes,
    grant: StreamAccess,
}
impl Read for Upload {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        while self.pending.is_empty() {
            match self.receiver.blocking_recv() {
                Some(Some(bytes)) => self.pending = bytes,
                Some(None) => return check(&self.grant).map(|_| 0),
                None => return Err(ErrorKind::ConnectionAborted.into()),
            }
        }
        check(&self.grant)?;
        let n = self.pending.len().min(out.len());
        out[..n].copy_from_slice(&self.pending.split_to(n));
        Ok(n)
    }
}
async fn upload(
    mut body: Incoming,
    transfer: Transfer,
    uri: String,
    headers: Headers,
    grant: StreamAccess,
) -> Result<Reply> {
    let (sender, receiver) = mpsc::channel(2);
    let worker_grant = grant.clone();
    let worker = spawn_blocking(move || {
        transfer.upload_checked(
            &uri,
            &headers,
            Upload {
                receiver,
                pending: Bytes::new(),
                grant: worker_grant.clone(),
            },
            || check(&worker_grant),
        )
    });
    loop {
        let frame = tokio::select! {
            biased;
            _ = grant.revoked() => break,
            _ = sender.closed() => break,
            frame = tokio::time::timeout(std::time::Duration::from_secs(60),body.frame()) =>
                frame.map_err(|_| Error::from(ErrorKind::TimedOut))?,
        };
        let Some(frame) = frame else { break };
        let Ok(data) = frame.map_err(Error::other)?.into_data() else {
            continue;
        };
        tokio::select! {
            biased;
            _ = grant.revoked() => break,
            result = sender.send(Some(data)) => if result.is_err() { break; },
        }
    }
    if grant.valid() {
        let _ = sender.send(None).await;
    }
    drop(sender);
    let result = worker.await.map_err(Error::other)?;
    check(&grant)?;
    Ok(json_reply(200, result?))
}
fn download(result: Download, grant: StreamAccess) -> Result<Reply> {
    let mut builder = Response::builder().status(result.status);
    for (key, value) in result.headers {
        builder = builder.header(key, value)
    }
    let (tx, rx) = mpsc::channel(2);
    if let Some(mut file) = result.file {
        let reader = grant.clone();
        spawn_blocking(move || {
            let runtime = tokio::runtime::Handle::current();
            let enqueue = |frame| match tx.try_send(frame) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Closed(_)) => false,
                Err(mpsc::error::TrySendError::Full(frame)) => runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = reader.revoked() => false,
                        result = tx.send(frame) => result.is_ok(),
                    }
                }),
            };
            let mut send = || -> Result<()> {
                file.seek(SeekFrom::Start(result.offset))?;
                let mut remaining = result.length;
                while remaining > 0 {
                    check(&reader)?;
                    let n = remaining.min(CHUNK as u64) as usize;
                    let mut buf = vec![0; n];
                    file.read_exact(&mut buf)?;
                    if !enqueue(Ok(Frame::data(Bytes::from(buf)))) {
                        break;
                    }
                    remaining -= n as u64;
                }
                Ok(())
            };
            if let Err(e) = send() {
                enqueue(Err(e));
            }
        });
    } else {
        drop(tx);
    }
    let frames = stream::try_unfold((rx, grant), |(mut receiver, grant)| async move {
        let frame = tokio::select! {
            biased;
            _ = grant.revoked() => return Err(Error::from(ErrorKind::PermissionDenied)),
            frame = receiver.recv() => frame.transpose()?,
        };
        check(&grant)?;
        Ok(frame.map(|frame| (frame, (receiver, grant))))
    });
    builder
        .body(StreamBody::new(frames).boxed_unsync())
        .map_err(Error::other)
}

pub async fn handle(
    host: &CoreHost,
    req: Request<Incoming>,
    grant: StreamAccess,
) -> io::Result<Reply> {
    let app = &host.open().await?.app;
    let mut history = app.sessions.data_roots().to_vec();
    let data = history.pop().ok_or_else(invalid)?;
    let contact = if req.uri().path().starts_with("/api/gcode/assistants/") {
        let owner = gcode_core::transfer::contact_owner(req.uri().path())?;
        let generation = app.contact_generation(&owner)?;
        Some((owner, generation))
    } else {
        None
    };
    let root = if contact.is_none() {
        project(req.uri(), &data)?
    } else {
        data.clone()
    };
    let method = req.method().to_string();
    let uri = req.uri().path_and_query().ok_or_else(invalid)?.to_string();
    let mut headers = Headers::new();
    for name in [
        "content-length",
        "content-type",
        "x-gcode-content-length",
        "x-gcode-sha256",
        "x-gcode-mime",
        "x-content-size",
        "x-content-sha256",
        "x-attachment-filename",
        "x-contact-generation",
        "range",
        "if-range",
    ] {
        if let Some(value) = req.headers().get(name) {
            headers.insert(
                name.into(),
                value.to_str().map_err(|_| invalid())?.to_owned(),
            );
        }
    }
    let transfer = spawn_blocking(move || match contact {
        Some((id, generation)) => Transfer::for_contact(&data, id, generation),
        None => Transfer::new(&root, &data),
    })
    .await
    .map_err(Error::other)??;
    if method == "PUT" {
        return upload(req.into_body(), transfer, uri, headers, grant).await;
    }
    let result = spawn_blocking(move || {
        transfer
            .with_history(history)
            .download(&method, &uri, &headers)
    })
    .await
    .map_err(Error::other)??;
    check(&grant)?;
    download(result, grant)
}
