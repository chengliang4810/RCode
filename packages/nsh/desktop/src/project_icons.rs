use crate::{
    core_host::CoreHost,
    native_http::{Reply, json_reply},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use gcode_core::{
    Application,
    settings::project_icons::{LIMIT, discover, valid_icon_image},
};
use http_body_util::{BodyExt, Full};
use hyper::{Response, body::Bytes};
use serde_json::{Value, json};
use std::io::{self, ErrorKind};

pub enum IconReply {
    Image(String, Vec<u8>),
    Json(u16, Value),
}

impl IconReply {
    pub fn local(self) -> Value {
        match self {
            Self::Image(mime, bytes) => {
                json!({"status":200,"body":format!("data:{mime};base64,{}",STANDARD.encode(bytes))})
            }
            Self::Json(status, body) => json!({"status":status,"body":body}),
        }
    }
    pub fn http(self) -> Reply {
        match self {
            Self::Image(mime, bytes) => Response::builder()
                .header("content-type", mime)
                .header("cache-control", "private, no-store")
                .header("x-content-type-options", "nosniff")
                .body(
                    Full::new(Bytes::from(bytes))
                        .map_err(|never| match never {})
                        .boxed_unsync(),
                )
                .unwrap(),
            Self::Json(status, body) => json_reply(status, body),
        }
    }
}

fn ico(data: &[u8]) -> Option<Vec<u8>> {
    if !data.starts_with(&[0, 0, 1, 0]) {
        return None;
    }
    let count = u16::from_le_bytes(data.get(4..6)?.try_into().ok()?) as usize;
    if !(1..=64).contains(&count) {
        return None;
    }
    let header = 6 + 16 * count;
    let mut best = None;
    for entry in data.get(6..header)?.as_chunks::<16>().0 {
        let len = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let start = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        let image = data.get(start..start.checked_add(len)?)?;
        if start < header {
            return None;
        }
        if image.starts_with(b"\x89PNG\r\n\x1a\n")
            && best.is_none_or(|prior: &[u8]| prior.len() < len)
        {
            best = Some(image);
        }
    }
    let png = best?;
    valid_icon_image("image/png", png).then(|| png.to_vec())
}
fn normalize(mime: &str, data: Vec<u8>) -> Option<(&'static str, Vec<u8>)> {
    if data.len() > LIMIT {
        return None;
    }
    match mime {
        "image/png" if valid_icon_image(mime, &data) => Some(("image/png", data)),
        "image/jpeg" if valid_icon_image(mime, &data) => Some(("image/jpeg", data)),
        "image/x-icon" => Some(("image/png", ico(&data)?)),
        "image/svg+xml" if data.len() <= 65536 => {
            let svg = std::str::from_utf8(&data).ok()?.trim();
            let lower = svg.to_ascii_lowercase();
            if !lower.starts_with("<svg")
                || lower.contains(['&', '\\', '@', '\0'])
                || [
                    "<!",
                    "<?",
                    "href",
                    "url(",
                    "<image",
                    "<use",
                    "<filter",
                    "<style",
                    "<script",
                    "<foreignobject",
                    "<text",
                    "<animate",
                    "<set",
                    "data:",
                    "file:",
                ]
                .iter()
                .any(|s| lower.contains(*s))
            {
                return None;
            }
            let out = crate::composer_inline_chips::rasterize_avatar_png(svg, 256, false)?;
            valid_icon_image("image/png", &out).then_some(("image/png", out))
        }
        _ => None,
    }
}

fn upload(body: &Value) -> Option<(&'static str, Vec<u8>)> {
    let (mime, raw) = body["dataUrl"]
        .as_str()?
        .strip_prefix("data:")?
        .split_once(";base64,")?;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/svg+xml")
        || raw.len() > LIMIT.div_ceil(3) * 4
    {
        return None;
    }
    normalize(mime, STANDARD.decode(raw).ok()?)
}

fn execute(app: &Application, method: &str, path: &str, body: &Value) -> io::Result<IconReply> {
    let bad = || io::Error::from(ErrorKind::InvalidInput);
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    let mut parts = route
        .strip_prefix("/api/projects/")
        .ok_or_else(bad)?
        .split('/');
    let id = percent_encoding::percent_decode_str(parts.next().ok_or_else(bad)?)
        .decode_utf8()
        .map_err(|_| bad())?;
    if id.is_empty()
        || id.len() > 512
        || id.contains(['/', '\\', '\0'])
        || matches!(id.as_ref(), "." | "..")
        || parts.next() != Some("icon")
    {
        return Err(bad());
    }
    let action = parts.next();
    if parts.next().is_some() {
        return Err(bad());
    }
    if method == "GET" && action.is_none() {
        let v = url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == "v")
            .map(|(_, v)| v.parse::<u64>().map_err(|_| bad()))
            .transpose()?;
        let (mime, data) = app.project_icon(&id, v)?;
        let (mime, bytes) = normalize(&mime, data).ok_or_else(bad)?;
        return Ok(IconReply::Image(mime.into(), bytes));
    }
    let current = app.icon_project(&id)?;
    let image = match (method, action) {
        ("DELETE", None) => None,
        ("PUT", None) => Some(upload(body).ok_or_else(bad)?),
        ("POST", Some("discover")) => {
            if current["iconImage"]["source"] == "custom" {
                return Ok(IconReply::Json(
                    200,
                    json!({"project":current,"skipped":true}),
                ));
            }
            Some(discover(&current, |name, data| {
                normalize(
                    match name.rsplit('.').next()? {
                        "png" => "image/png",
                        "jpg" => "image/jpeg",
                        "ico" => "image/x-icon",
                        "svg" => "image/svg+xml",
                        _ => return None,
                    },
                    data,
                )
            })?)
        }
        _ => return Ok(IconReply::Json(405, json!({"code":"method_not_allowed"}))),
    };
    let project = app.set_project_icon(
        &current,
        image
            .as_ref()
            .map(|(mime, bytes)| (*mime, bytes.as_slice(), method == "PUT")),
    )?;
    Ok(IconReply::Json(200, json!({"project":project})))
}

pub fn matches(path: &str) -> bool {
    path.split('?')
        .next()
        .and_then(|v| v.strip_prefix("/api/projects/"))
        .and_then(|v| v.split_once('/'))
        .is_some_and(|(_, tail)| matches!(tail, "icon" | "icon/discover"))
}

pub async fn request(host: &CoreHost, method: &str, path: &str, body: &Value) -> IconReply {
    let failure = || IconReply::Json(500, json!({"code":"project_icon_failed"}));
    let Ok(core) = host.open().await else {
        return failure();
    };
    let app = core.app.clone();
    let (method, path, body) = (method.to_owned(), path.to_owned(), body.clone());
    match tokio::task::spawn_blocking(move || execute(&app, &method, &path, &body)).await {
        Ok(Ok(value)) => value,
        Ok(Err(e)) => {
            let (status, code) = match e.kind() {
                ErrorKind::NotFound => (404, "icon_not_found"),
                ErrorKind::InvalidInput | ErrorKind::InvalidData => (400, "invalid_icon"),
                ErrorKind::WouldBlock | ErrorKind::AlreadyExists => (409, "project_icon_changed"),
                _ => return failure(),
            };
            IconReply::Json(status, json!({"code":code}))
        }
        Err(_) => failure(),
    }
}
