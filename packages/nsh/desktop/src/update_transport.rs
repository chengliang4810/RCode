use nsh_core::runtime::UpdaterSink;
use std::{
    io::{BufRead, BufReader, Read},
    sync::{Arc, OnceLock, mpsc},
    time::{Duration, Instant},
};
use ureq::{Agent, Proxy, http::HeaderMap};
use url::Url;

const STALL: Duration = Duration::from_secs(60);

pub fn register() {
    #[cfg(feature = "staged-public-updater")]
    nsh_core::runtime::set_public_updater_transport(get);
    #[cfg(not(feature = "staged-public-updater"))]
    nsh_core::runtime::set_updater_transport(get);
}

fn agent(url: &Url, remaining: Duration, stall: Duration) -> Result<Agent, String> {
    let proxy = gcode_network::proxy_for(url)
        .map(|p| Proxy::new(&p))
        .transpose()
        .map_err(|_| "invalid update proxy")?;
    Ok(Agent::config_builder()
        .proxy(proxy)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_resolve(Some(remaining))
        .timeout_connect(Some(remaining.min(Duration::from_secs(30))))
        .timeout_send_request(Some(remaining))
        .timeout_recv_response(Some(remaining))
        .timeout_per_read(Some(stall))
        .build()
        .into())
}

fn header<'a>(headers: &'a HeaderMap, key: &str) -> Result<Option<&'a str>, String> {
    let mut values = headers.get_all(key).iter();
    let first = values
        .next()
        .map(|value| value.to_str())
        .transpose()
        .map_err(|_| "invalid update header")?;
    if values.next().is_some() {
        return Err("duplicate update header".into());
    }
    Ok(first)
}

fn number(raw: &str) -> Option<u64> {
    raw.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| raw.parse().ok())
        .flatten()
}

fn range(raw: &str, from: u64, length: Option<u64>) -> Option<(u64, Option<u64>)> {
    let (unit, value) = raw.split_once(' ')?;
    let (bounds, total) = value.trim_start().split_once('/')?;
    let (start, end) = bounds.split_once('-')?;
    let end = number(end)?;
    let size = end.checked_sub(from)?.checked_add(1)?;
    if !unit.eq_ignore_ascii_case("bytes")
        || number(start)? != from
        || length.is_some_and(|n| n != size)
    {
        return None;
    }
    let total = if total == "*" {
        None
    } else {
        Some(number(total)?)
    };
    (!total.is_some_and(|n| n <= end)).then_some((size, total))
}

fn valid(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn redirect(from: &Url, location: &str, release: bool) -> Result<Url, String> {
    let next = from.join(location).map_err(|_| "invalid update redirect")?;
    if !valid(&next) || (next.scheme() != "https" && from.origin() != next.origin()) {
        return Err("redirect to non-HTTPS or invalid update URL".into());
    }
    #[cfg(feature = "staged-public-updater")]
    if release && !nsh_engine::gcode_release_redirect(next.as_str()) {
        return Err("unexpected release redirect".into());
    }
    #[cfg(not(feature = "staged-public-updater"))]
    let _ = release;
    Ok(next)
}

fn get(raw: &str, from: u64, sink: UpdaterSink<'_>) -> Result<(), String> {
    #[cfg(feature = "staged-public-updater")]
    let limit = nsh_engine::gcode_release_timeout(raw);
    #[cfg(not(feature = "staged-public-updater"))]
    let limit: Option<Duration> = None;
    fetch(raw, from, sink, limit)
}

struct Transfer {
    body: BufReader<ureq::BodyReader<'static>>,
    at: u64,
    left: Option<u64>,
    total: Option<u64>,
}

pub(super) fn fetch(
    raw: &str,
    from: u64,
    sink: UpdaterSink<'_>,
    limit: Option<Duration>,
) -> Result<(), String> {
    let url = Url::parse(raw).map_err(|_| "invalid update URL")?;
    if !valid(&url) {
        return Err("invalid update URL".into());
    }
    let response = match limit {
        Some(timeout) => first_block(url, from, Instant::now() + timeout)?,
        None => open(url, from, None)?,
    };
    let Some(Transfer {
        mut body,
        mut at,
        mut left,
        total,
    }) = response
    else {
        return Ok(());
    };
    let mut bytes = [0u8; 32 * 1024];
    loop {
        let n = body.read(&mut bytes).map_err(|_| "update read failed")?;
        if n == 0 {
            return if left.unwrap_or_default() == 0 {
                Ok(())
            } else {
                Err("truncated response".into())
            };
        }
        if let Some(size) = left {
            left = Some(size.checked_sub(n as u64).ok_or("oversized response")?);
        }
        sink(at, &bytes[..n], total)?;
        at = at.checked_add(n as u64).ok_or("update offset overflow")?;
    }
}

fn first_block(url: Url, from: u64, deadline: Instant) -> Result<Option<Transfer>, String> {
    static POOL: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    let permit = POOL
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(8)))
        .clone()
        .try_acquire_owned()
        .map_err(|_| "too many pending updates")?;
    let (tx, rx) = mpsc::sync_channel(0);
    // The sink stays on the caller. A late response can only drop its bounded buffer.
    std::thread::Builder::new()
        .name("update-first-block".into())
        .spawn(move || {
            let _permit = permit;
            let _ = tx.send(open(url, from, Some(deadline)));
        })
        .map_err(|_| "update worker unavailable")?;
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "update timed out".to_owned())?
}

fn open(mut url: Url, from: u64, deadline: Option<Instant>) -> Result<Option<Transfer>, String> {
    let stall = if deadline.is_some() {
        Duration::from_secs(30)
    } else {
        STALL
    };
    for _ in 0..=20 {
        let remaining = deadline.map_or(STALL, |until| {
            until.saturating_duration_since(Instant::now())
        });
        if remaining.is_zero() {
            return Err("update timed out".into());
        }
        let client = agent(&url, remaining, stall)?;
        let mut request = client
            .get(url.as_str())
            .header("Accept-Encoding", "identity");
        if from > 0 {
            request = request.header("Range", format!("bytes={from}-"));
        }
        if deadline.is_some_and(|until| Instant::now() >= until) {
            return Err("update timed out".into());
        }
        let response = request.call().map_err(|_| "update request failed")?;
        if deadline.is_some_and(|until| Instant::now() >= until) {
            return Err("update timed out".into());
        }
        let status = response.status().as_u16();
        let headers = response.headers();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = header(headers, "location")?.ok_or("missing update location")?;
            url = redirect(&url, location, deadline.is_some())?;
            continue;
        }
        if from > 0 && status == 416 {
            return Ok(None);
        }
        if !matches!(status, 200 | 206) {
            return Err(format!("HTTP {status}"));
        }
        if header(headers, "content-encoding")?.is_some_and(|s| !s.eq_ignore_ascii_case("identity"))
        {
            return Err("unexpected update encoding".into());
        }
        let length = header(headers, "content-length")?
            .map(|s| number(s).ok_or("invalid update length"))
            .transpose()?;
        let (at, left, total) = if status == 206 {
            let parsed = header(headers, "content-range")?.and_then(|s| range(s, from, length));
            let Some((size, total)) = parsed else {
                return if from > 0 {
                    Ok(None)
                } else {
                    Err("invalid update range".into())
                };
            };
            (from, Some(size), total)
        } else {
            (0, length, length)
        };
        let mut body = BufReader::new(response.into_body().into_reader());
        body.fill_buf().map_err(|_| "update read failed")?;
        if deadline.is_some_and(|until| Instant::now() >= until) {
            return Err("update timed out".into());
        }
        return Ok(Some(Transfer {
            body,
            at,
            left,
            total,
        }));
    }
    Err("too many redirects".into())
}
