use super::{Error, Result, Transport};
use reqwest::{
    header::{HeaderMap, HeaderName, HeaderValue},
    Url,
};
use serde_json::{json, Value};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

const LIMIT: usize = 8 * 1024 * 1024;
pub(crate) enum Wire {
    Process(Box<Pipe>),
    Http(Box<Http>),
    Closed,
}
pub(crate) struct Pipe {
    group: Option<super::process::Group>,
    child: Child,
    reader: BufReader<ChildStdout>,
}
#[derive(Clone)]
pub(crate) struct Http {
    http: reqwest::Client,
    url: Url,
    headers: HeaderMap,
}
fn server_reply(v: &Value) -> Result<Option<Value>> {
    let (Some(method), Some(id)) = (v.get("method"), v.get("id")) else {
        return Ok(None);
    };
    if v["jsonrpc"] != "2.0"
        || !method.is_string()
        || !(id.is_string() || id.is_i64() || id.is_u64())
        || v.get("result").is_some()
        || v.get("error").is_some()
    {
        return Err(Error::Protocol);
    }
    Ok(Some(if method == "ping" {
        json!({"jsonrpc":"2.0","id":id,"result":{}})
    } else {
        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
    }))
}

fn response(v: Value, id: u64) -> Result<Option<Value>> {
    if v["jsonrpc"] != "2.0" {
        return Err(Error::Protocol);
    }
    if let Some(method) = v["method"].as_str() {
        if method == "notifications/cancelled" && v["params"]["requestId"] == id {
            return Err(Error::Cancelled);
        }
        return Ok(None);
    }
    if v["id"] != id {
        return Err(Error::Protocol);
    }
    if let Some(code) = v["error"]["code"].as_i64() {
        return Err(Error::Rpc(code));
    }
    if !v["result"].is_object() {
        return Err(Error::Protocol);
    }
    Ok(Some(v["result"].clone()))
}
impl Pipe {
    async fn send(&mut self, value: &Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(value).map_err(|_| Error::Protocol)?;
        bytes.push(b'\n');
        self.child
            .stdin
            .as_mut()
            .ok_or(Error::Closed)?
            .write_all(&bytes)
            .await
            .map_err(|_| Error::Closed)
    }
    async fn request(&mut self, msg: Value, id: u64) -> Result<Value> {
        self.send(&msg).await?;
        loop {
            let mut buf = Vec::new();
            let n = (&mut self.reader)
                .take(LIMIT as u64 + 1)
                .read_until(b'\n', &mut buf)
                .await
                .map_err(|_| Error::Closed)?;
            if n > LIMIT {
                return Err(Error::Limit);
            }
            if n == 0 || !buf.ends_with(b"\n") {
                return Err(Error::Closed);
            }
            let v: Value = serde_json::from_slice(&buf).map_err(|_| Error::Protocol)?;
            if let Some(reply) = server_reply(&v)? {
                self.send(&reply).await?;
                continue;
            }
            if let Some(result) = response(v, id)? {
                return Ok(result);
            }
        }
    }
}

impl Http {
    fn new(url: String, headers: BTreeHeaders) -> Result<Self> {
        let url = Url::parse(&url).map_err(|_| Error::Config)?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::Config);
        }
        let mut map = HeaderMap::new();
        for (key, value) in headers {
            let key: HeaderName = key.parse().map_err(|_| Error::Config)?;
            if matches!(
                key.as_str(),
                "host"
                    | "content-length"
                    | "transfer-encoding"
                    | "mcp-session-id"
                    | "mcp-protocol-version"
                    | "content-type"
                    | "accept"
            ) {
                return Err(Error::Config);
            }
            let mut value = HeaderValue::from_str(&value).map_err(|_| Error::Config)?;
            value.set_sensitive(true);
            map.insert(key, value);
        }
        map.insert(
            "accept",
            HeaderValue::from_static("application/json, text/event-stream"),
        );
        let http = gcode_network::client()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Error::Config)?;
        Ok(Self {
            http,
            url,
            headers: map,
        })
    }
    async fn send(&mut self, msg: &Value) -> Result<reqwest::Response> {
        let result = self
            .http
            .post(self.url.clone())
            .headers(self.headers.clone())
            .json(msg)
            .send()
            .await
            .map_err(|_| Error::Connect)?;
        status(&result)?;
        if msg["method"] == "initialize" {
            if let Some(sid) = result.headers().get("mcp-session-id") {
                if sid.is_empty() || !sid.as_bytes().iter().all(u8::is_ascii_graphic) {
                    return Err(Error::Protocol);
                }
                let mut value = sid.clone();
                value.set_sensitive(true);
                self.headers.insert("mcp-session-id", value);
            }
        }
        Ok(result)
    }
    async fn request(&mut self, msg: Value, id: u64) -> Result<Value> {
        let mut cancel = Cancel((msg["method"] != "initialize").then(|| (self.clone(), id)));
        let result = self.exchange(msg, id).await;
        cancel.0 = None;
        result
    }
    async fn exchange(&mut self, msg: Value, id: u64) -> Result<Value> {
        let mut res = self.send(&msg).await?;
        let sse = match res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .map(str::trim)
        {
            Some("application/json") => false,
            Some("text/event-stream") => true,
            _ => return Err(Error::Protocol),
        };
        let mut buf = Vec::new();
        let mut data = Vec::new();
        let mut cr = false;
        while let Some(bytes) = res.chunk().await.map_err(|_| Error::Connect)? {
            if !sse {
                if buf.len() + bytes.len() > LIMIT {
                    return Err(Error::Limit);
                }
                buf.extend_from_slice(&bytes);
                continue;
            }
            for b in bytes {
                if b == b'\n' && cr {
                    cr = false;
                    continue;
                }
                cr = b == b'\r';
                if !cr && b != b'\n' {
                    if buf.len() + data.len() >= LIMIT {
                        return Err(Error::Limit);
                    }
                    buf.push(b);
                    continue;
                }
                if buf.is_empty() && !data.is_empty() {
                    // Resumable MCP streams can open with an empty event carrying only an ID.
                    if data == b"\n" {
                        data.clear();
                        continue;
                    }
                    let value = serde_json::from_slice(&data).map_err(|_| Error::Protocol)?;
                    if let Some(reply) = server_reply(&value)? {
                        self.send(&reply).await?;
                    } else if let Some(result) = response(value, id)? {
                        return Ok(result);
                    }
                    data.clear();
                } else if let Some(line) = buf.strip_prefix(b"data:") {
                    data.extend_from_slice(line.strip_prefix(b" ").unwrap_or(line));
                    data.push(b'\n');
                }
                buf.clear();
            }
        }
        if sse {
            return Err(Error::Closed);
        }
        response(
            serde_json::from_slice(&buf).map_err(|_| Error::Protocol)?,
            id,
        )?
        .ok_or(Error::Protocol)
    }
    async fn close(&self) -> Result<()> {
        if !self.headers.contains_key("mcp-session-id") {
            return Ok(());
        }
        let res = self
            .http
            .delete(self.url.clone())
            .headers(self.headers.clone())
            .send()
            .await
            .map_err(|_| Error::Connect)?;
        if matches!(res.status().as_u16(), 404 | 405) {
            return Ok(());
        }
        status(&res)
    }
}
type BTreeHeaders = std::collections::BTreeMap<String, String>;
fn status(res: &reqwest::Response) -> Result<()> {
    match res.status().as_u16() {
        200..=299 => Ok(()),
        401 | 403 => Err(Error::Auth),
        code => Err(Error::Status(code)),
    }
}
struct Cancel(Option<(Http, u64)>);
impl Drop for Cancel {
    fn drop(&mut self) {
        if let (Some((mut http, id)), Ok(runtime)) =
            (self.0.take(), tokio::runtime::Handle::try_current())
        {
            runtime.spawn(async move{
 let msg=json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}});
 let _=timeout(Duration::from_secs(2),http.send(&msg)).await;
 });
        }
    }
}

impl Wire {
    pub fn session(&self) -> Option<&str> {
        let Self::Http(http) = self else { return None };
        http.headers.get("mcp-session-id")?.to_str().ok()
    }
    pub fn open(config: Transport) -> Result<Self> {
        match config {
            Transport::Http { url, headers } => Ok(Self::Http(Box::new(Http::new(url, headers)?))),
            Transport::Stdio { command, args, env } => {
                let (group, mut child) = super::process::spawn(
                    Command::new(command)
                        .args(args)
                        .envs(env)
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .kill_on_drop(true),
                )?;
                let reader = BufReader::new(child.stdout.take().ok_or(Error::Closed)?);
                Ok(Self::Process(Box::new(Pipe {
                    group: Some(group),
                    child,
                    reader,
                })))
            }
        }
    }
    pub async fn initialized(&mut self, version: &str, deadline: Duration) -> Result<()> {
        let msg = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        timeout(deadline, async {
            match self {
                Self::Process(pipe) => pipe.send(&msg).await,
                Self::Http(h) => {
                    h.headers.insert(
                        "mcp-protocol-version",
                        HeaderValue::from_str(version).map_err(|_| Error::Protocol)?,
                    );
                    h.send(&msg).await.map(|_| ())
                }
                Self::Closed => Err(Error::Closed),
            }
        })
        .await
        .map_err(|_| Error::Timeout)?
    }
    pub async fn request(&mut self, msg: Value, id: u64, deadline: Duration) -> Result<Value> {
        if let Self::Http(h) = self {
            let result = timeout(deadline, h.request(msg, id))
                .await
                .map_err(|_| Error::Timeout)?;
            if matches!(result, Err(Error::Status(404))) && self.session().is_some() {
                *self = Self::Closed;
            }
            return result;
        }
        let Self::Process(mut pipe) = std::mem::replace(self, Self::Closed) else {
            return Err(Error::Closed);
        };
        let result = timeout(deadline, pipe.request(msg, id))
            .await
            .map_err(|_| Error::Timeout)?;
        if matches!(result, Ok(_) | Err(Error::Rpc(_)) | Err(Error::Cancelled)) {
            *self = Self::Process(pipe)
        }
        result
    }
    pub async fn close(&mut self, deadline: Duration) -> Result<()> {
        let wire = std::mem::replace(self, Self::Closed);
        timeout(deadline, async move {
            match wire {
                Self::Process(mut p) => {
                    drop(p.group.take());
                    p.child.wait().await.map(|_| ()).map_err(|_| Error::Closed)
                }
                Self::Http(h) => h.close().await,
                Self::Closed => Ok(()),
            }
        })
        .await
        .map_err(|_| Error::Timeout)?
    }
}
