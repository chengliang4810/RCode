use super::{encode, stream::Stream, Delta, Error, Protocol, Reply, Request, Usage};
use reqwest::{
    header::{HeaderValue, ACCEPT},
    redirect::Policy,
    RequestBuilder, Response, Url,
};
use std::{
    collections::HashSet,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type Sleep = Arc<dyn Fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

const RETRY_DELAYS: [u64; 3] = [2, 4, 8];
const MAX_MODEL_PAGES: usize = 100;

async fn inference_error(
    protocol: Protocol,
    mut response: Response,
    sleep: Option<&Sleep>,
) -> Error {
    let status = response.status().as_u16();
    if matches!(status, 400 | 422) {
        let Some(sleep) = sleep else {
            return Error::Status(status);
        };
        let mut timer = sleep(Duration::from_secs(3));
        let mut bytes = Vec::new();
        loop {
            let mut read = std::pin::pin!(response.chunk());
            let next = std::future::poll_fn(|cx| {
                if timer.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(None);
                }
                read.as_mut().poll(cx).map(Some)
            })
            .await;
            match next {
                Some(Ok(Some(chunk))) if bytes.len() + chunk.len() <= 16 * 1024 => {
                    bytes.extend_from_slice(&chunk)
                }
                Some(Ok(None)) => break,
                _ => return Error::Status(status),
            }
        }
        if serde_json::from_slice(&bytes)
            .is_ok_and(|v| super::stream::context_overflow(protocol, &v))
        {
            return Error::ContextOverflow;
        }
    }
    Error::Status(status)
}

#[derive(serde::Deserialize)]
struct CatalogPage {
    data: Vec<Option<Model>>,
    #[serde(default)]
    has_more: bool,
    last_id: Option<String>,
}

#[derive(serde::Deserialize)]
struct Model {
    id: Option<String>,
}

fn pagination_base(target: &Url, cursor: &str) -> (Url, HashSet<String>) {
    let mut base = target.clone();
    let mut seen = HashSet::new();
    if let Some(query) = target.query() {
        // Remove decoded cursor names without rewriting signed or repeated query parameters.
        let mut pairs = target.query_pairs();
        let kept = query
            .split('&')
            .filter(|part| {
                if part.is_empty() {
                    return true;
                }
                let Some((key, value)) = pairs.next() else {
                    return true;
                };
                if key != cursor {
                    return true;
                }
                seen.insert(value.into_owned());
                false
            })
            .collect::<Vec<_>>()
            .join("&");
        base.set_query((!kept.is_empty()).then_some(&kept));
    }
    (base, seen)
}

fn retry_delay(response: &Response, fallback: Duration) -> Option<Duration> {
    let headers = response.headers();
    let retry = match headers.get("x-should-retry").and_then(|v| v.to_str().ok()) {
        Some("false") => false,
        Some("true") => true,
        _ => matches!(response.status().as_u16(), 408 | 409 | 429 | 500..=599),
    };
    if !retry {
        return None;
    }
    for (name, scale) in [("retry-after-ms", 0.001), ("retry-after", 1.0)] {
        let Some(delay) = headers
            .get(name)
            .and_then(|v| v.to_str().ok()?.parse::<f64>().ok())
        else {
            continue;
        };
        let seconds = delay * scale;
        if seconds.is_finite() && seconds >= 0.0 {
            return (seconds <= 60.0).then(|| Duration::from_secs_f64(seconds));
        }
    }
    Some(fallback)
}

fn suffix(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Chat => "/chat/completions",
        Protocol::Responses => "/responses",
        Protocol::Anthropic => "/messages",
    }
}

fn version_suffix(base: &str) -> &'static str {
    match base.split_once("://") {
        Some((_, resource)) if resource.ends_with("/v1") => "",
        _ => "/v1",
    }
}

pub(crate) fn normalize(protocol: Protocol, base_url: &str) -> Result<String, Error> {
    let exact = base_url.ends_with('#');
    let raw = base_url.strip_suffix('#').unwrap_or(base_url);
    let url = Url::parse(raw).map_err(|_| Error::Address)?;
    let (scheme, authority) = raw.split_once("://").ok_or(Error::Address)?;
    if !matches!(url.scheme(), "http" | "https")
        || !scheme.eq_ignore_ascii_case(url.scheme())
        || authority.starts_with(['/', '?'])
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || raw.contains('#')
        || raw.contains(char::is_whitespace)
        || raw.contains(char::is_control)
        || raw.contains('\\')
    {
        return Err(Error::Address);
    }
    if exact {
        return Ok(base_url.to_owned());
    }
    let (path, query) = raw.split_at(raw.find('?').unwrap_or(raw.len()));
    let path = path.trim_end_matches('/');
    let resource = &path[scheme.len() + 3..];
    for endpoint in ["/models", "/chat/completions", "/responses", "/messages"] {
        if resource.ends_with(endpoint) {
            if endpoint != "/models" && endpoint != suffix(protocol) {
                return Err(Error::Address);
            }
            let base = path[..path.len() - endpoint.len()].trim_end_matches('/');
            let version = version_suffix(base);
            return Ok(format!("{base}{version}{query}"));
        }
    }
    Ok(format!("{path}{query}"))
}

pub fn endpoints(protocol: Protocol, base_url: &str) -> Result<(String, Option<String>), Error> {
    let base = normalize(protocol, base_url)?;
    if let Some(raw) = base.strip_suffix('#') {
        return Ok((raw.to_owned(), None));
    }
    let (path, query) = base.split_at(base.find('?').unwrap_or(base.len()));
    let version = version_suffix(path);
    let suffix = suffix(protocol);
    Ok((
        format!("{path}{version}{suffix}{query}"),
        Some(format!("{path}{version}/models{query}")),
    ))
}

#[derive(Clone)]
pub struct Client {
    pub(crate) connection_id: Option<String>,
    http: reqwest::Client,
    protocol: Protocol,
    inference: String,
    catalog: Option<String>,
    credential: Option<HeaderValue>,
    image_input: bool,
    tool_call: bool,
    sleep: Option<Sleep>,
    interrupted: Option<Arc<Mutex<Vec<Usage>>>>,
}
fn network(e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}
impl Client {
    pub fn track_interrupted_usage(mut self) -> Self {
        self.interrupted = Some(Arc::default());
        self
    }

    pub fn take_interrupted_usage(&self) -> Vec<Usage> {
        self.interrupted
            .as_ref()
            .map(|sink| std::mem::take(&mut *sink.lock().unwrap_or_else(|e| e.into_inner())))
            .unwrap_or_default()
    }

    pub fn with_retry<F: Future<Output = ()> + Send + 'static>(
        mut self,
        sleep: fn(Duration) -> F,
    ) -> Self {
        self.sleep = Some(Arc::new(move |delay| Box::pin(sleep(delay))));
        self
    }
    pub fn connection_id(&self) -> Option<&str> {
        self.connection_id.as_deref()
    }

    pub fn with_image_input(mut self, enabled: bool) -> Self {
        self.image_input = enabled;
        self
    }
    pub fn supports_images(&self) -> bool {
        self.image_input
    }
    pub fn with_tool_call(mut self, enabled: bool) -> Self {
        self.tool_call = enabled;
        self
    }
    pub fn supports_tools(&self) -> bool {
        self.tool_call
    }
    pub fn protocol(&self) -> Protocol {
        self.protocol
    }
    pub fn new(protocol: Protocol, base_url: &str, key: &str) -> Result<Self, Error> {
        let (inference, catalog) = endpoints(protocol, base_url)?;
        let credential = if key.is_empty() {
            None
        } else {
            let raw = if protocol == Protocol::Anthropic {
                key.to_string()
            } else {
                format!("Bearer {key}")
            };
            let mut value = HeaderValue::from_str(&raw).map_err(|_| Error::InvalidRequest)?;
            value.set_sensitive(true);
            Some(value)
        };
        let http = gcode_network::client()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(120))
            .build()
            .map_err(network)?;
        Ok(Self {
            http,
            protocol,
            inference,
            catalog,
            credential,
            image_input: true,
            tool_call: true,
            sleep: None,
            interrupted: None,
            connection_id: None,
        })
    }
    async fn send(&self, mut request: RequestBuilder) -> Result<Response, Error> {
        let header = if self.protocol == Protocol::Anthropic {
            request = request.header("anthropic-version", "2023-06-01");
            "x-api-key"
        } else {
            "authorization"
        };
        if let Some(value) = &self.credential {
            request = request.header(header, value)
        }
        request.send().await.map_err(network)
    }
    async fn model_page(
        &self,
        target: Url,
        deadline: Instant,
        remaining: &mut usize,
    ) -> Result<CatalogPage, Error> {
        let timeout = deadline
            .checked_duration_since(Instant::now())
            .ok_or(Error::Timeout)?;
        let mut res = self.send(self.http.get(target).timeout(timeout)).await?;
        if !res.status().is_success() {
            return Err(Error::Status(res.status().as_u16()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(network)? {
            *remaining = remaining.checked_sub(chunk.len()).ok_or(Error::TooLarge)?;
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| Error::Malformed)
    }

    pub async fn models(&self) -> Result<Vec<String>, Error> {
        let target = self.catalog.as_ref().ok_or(Error::ModelsDisabled)?;
        let mut next = Url::parse(target).map_err(|_| Error::Address)?;
        let cursor = if self.protocol == Protocol::Anthropic {
            "after_id"
        } else {
            "after"
        };
        let (base, mut seen) = pagination_base(&next, cursor);
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut remaining = 16 * 1024 * 1024;
        let mut ids = Vec::new();
        for _ in 0..MAX_MODEL_PAGES {
            let page = self.model_page(next, deadline, &mut remaining).await?;
            let previous = ids.len();
            ids.extend(
                page.data
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item.id)
                    .map(|id| id.trim().to_owned())
                    .filter(|id| !id.is_empty()),
            );
            if !page.has_more {
                ids.sort();
                ids.dedup();
                return Ok(ids);
            }
            let id = page
                .last_id
                .filter(|s| !s.trim().is_empty())
                .ok_or(Error::Malformed)?;
            if ids.len() == previous || seen.contains(&id) {
                return Err(Error::Malformed);
            }
            next = base.clone();
            next.query_pairs_mut().append_pair(cursor, &id);
            seen.insert(id);
        }
        Err(Error::TooLarge)
    }
    pub async fn stream(
        &self,
        input: &Request,
        mut emit: impl FnMut(Delta),
    ) -> Result<Reply, Error> {
        let body = encode::body(self.protocol, input, self.image_input, self.tool_call)?;
        let mut backoff = RETRY_DELAYS.into_iter().map(Duration::from_secs);
        loop {
            let mut emitted = false;
            let mut delay = backoff.next();
            let response = self
                .send(
                    self.http
                        .post(&self.inference)
                        .header(ACCEPT, "text/event-stream")
                        .json(&body),
                )
                .await;
            let result = match response {
                Ok(response) if !response.status().is_success() => {
                    delay = delay.and_then(|d| retry_delay(&response, d));
                    Err(inference_error(self.protocol, response, self.sleep.as_ref()).await)
                }
                Ok(response) => {
                    self.read_stream(response, |delta| {
                        emitted = true;
                        emit(delta);
                    })
                    .await
                }
                Err(error) => Err(error),
            };
            match (result, delay, &self.sleep) {
                (
                    Err(Error::Transport | Error::Timeout | Error::Interrupted | Error::Status(_)),
                    Some(wait),
                    Some(sleep),
                ) if !emitted => {
                    sleep(wait).await;
                }
                (result, _, _) => return result,
            }
        }
    }

    async fn read_stream(
        &self,
        mut response: Response,
        mut emit: impl FnMut(Delta),
    ) -> Result<Reply, Error> {
        let mut stream = Stream::new(self.protocol, self.interrupted.clone());
        let mut line = Vec::new();
        let mut data = String::new();
        let mut size = 0;
        let mut previous_cr = false;
        let mut first_line = true;
        let mut error_event = false;
        while let Some(chunk) = response.chunk().await.map_err(network)? {
            size += chunk.len();
            if size > 64 * 1024 * 1024 {
                return Err(Error::TooLarge);
            }
            for b in chunk {
                if b == b'\n' && previous_cr {
                    previous_cr = false;
                    continue;
                }
                previous_cr = b == b'\r';
                if b != b'\n' && !previous_cr {
                    line.push(b);
                    continue;
                }
                if first_line {
                    first_line = false;
                    if line.starts_with(b"\xef\xbb\xbf") {
                        line.drain(..3);
                    }
                }
                if line.is_empty() {
                    if !data.is_empty() && stream.event(&data, error_event, &mut emit)? {
                        return stream.finish();
                    }
                    error_event = false;
                    data.clear();
                } else if let Some(field) = line.strip_prefix(b"event:") {
                    error_event = matches!(
                        field.trim_ascii(),
                        b"error" | b"response.failed" | b"response.cancelled"
                    );
                } else if let Some(field) = line.strip_prefix(b"data:") {
                    if !data.is_empty() {
                        data.push('\n')
                    }
                    data.push_str(
                        std::str::from_utf8(field.strip_prefix(b" ").unwrap_or(field))
                            .map_err(|_| Error::Malformed)?,
                    );
                }
                line.clear();
            }
        }
        if line.is_empty() && !data.is_empty() && stream.event(&data, error_event, &mut emit)? {
            return stream.finish();
        }
        Err(Error::Interrupted)
    }
}
