use reqwest::{Client, ClientBuilder, Proxy, Url};
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

type Resolver = fn(&str) -> Option<String>;
type Answers = HashMap<String, (Instant, Option<String>)>;
static CONFIG: OnceLock<Settings> = OnceLock::new();
static RESOLVER: OnceLock<Resolver> = OnceLock::new();
static ANSWERS: OnceLock<Mutex<Answers>> = OnceLock::new();

struct Settings {
    http: Option<String>,
    https: Option<String>,
    bypass: Vec<String>,
    system_bypass: Vec<String>,
}
pub fn configure(http: Option<String>, https: Option<String>, bypass: String) {
    configure_with_system_bypass(http, https, bypass, "");
}

pub fn configure_with_system_bypass(
    http: Option<String>,
    https: Option<String>,
    bypass: String,
    exceptions: &str,
) {
    let _ = CONFIG.set(Settings {
        http,
        https,
        system_bypass: system_rules(exceptions).collect(),
        bypass: bypass
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .collect(),
    });
}
pub fn set_resolver(resolve: Resolver) {
    let _ = RESOLVER.set(resolve);
}

fn automatic(origin: &str) -> Option<String> {
    let resolve = RESOLVER.get()?;
    let cache = ANSWERS.get_or_init(Mutex::default);
    if let Ok(map) = cache.lock() {
        if let Some((at, value)) = map.get(origin) {
            if at.elapsed() < Duration::from_secs(5) {
                return value.clone();
            }
        }
    }
    let value = resolve(origin);
    if let Ok(mut map) = cache.lock() {
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(origin.to_owned(), (Instant::now(), value.clone()));
    }
    value
}

fn local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            v.is_loopback() || v.is_unspecified() || v.is_private() || v.is_link_local()
        }
        IpAddr::V6(v) => {
            v.is_loopback()
                || v.is_unspecified()
                || v.is_unique_local()
                || v.is_unicast_link_local()
        }
    }
}

fn system_rules(list: &str) -> impl Iterator<Item = String> + '_ {
    list.split(|c: char| matches!(c, ',' | ';') || c.is_ascii_whitespace())
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let rule = entry.split_once("://").map_or(entry, |(_, s)| s);
            let mut pattern = rule.to_ascii_lowercase();
            if pattern.starts_with('.') {
                pattern.insert(0, '*');
            }
            pattern
        })
}

fn glob(pattern: &str, host: &str) -> bool {
    let Some((prefix, rest)) = pattern.split_once('*') else {
        return pattern == host;
    };
    let Some(tail) = host.strip_prefix(prefix) else {
        return false;
    };
    let mut segments = rest.split('*');
    let suffix = segments.next_back().unwrap_or_default();
    let Some(mut remaining) = tail.strip_suffix(suffix) else {
        return false;
    };
    for segment in segments {
        let Some((_, next)) = remaining.split_once(segment) else {
            return false;
        };
        remaining = next;
    }
    true
}

fn system_excluded(host: &str, ip: Option<IpAddr>, pattern: &str) -> bool {
    if pattern == "<local>" || pattern.contains('/') {
        return excluded(host, ip.map(|v| v.to_canonical()), None, pattern);
    }
    if pattern.starts_with('<') {
        return false;
    }
    let pattern = match pattern.rsplit_once(':') {
        Some((name, _)) if !name.contains(':') || name.ends_with(']') => name,
        _ => pattern,
    };
    glob(pattern.trim_matches(['[', ']']), host)
}

pub fn system_bypassed(host: &str, list: &str) -> bool {
    let host = host
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let ip = host.parse::<IpAddr>().ok();
    !host.is_empty() && system_rules(list).any(|rule| system_excluded(&host, ip, &rule))
}

fn excluded(host: &str, ip: Option<IpAddr>, port: Option<u16>, pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if pattern == "<local>" {
        return ip.is_none() && !host.contains('.');
    }
    if let Some((network, bits)) = pattern.split_once('/') {
        let (Ok(network), Ok(bits)) = (network.parse::<IpAddr>(), bits.parse::<u32>()) else {
            return false;
        };
        return match (ip, network) {
            (Some(IpAddr::V4(a)), IpAddr::V4(b)) => {
                bits <= 32 && (u32::from(a) ^ u32::from(b)).leading_zeros() >= bits
            }
            (Some(IpAddr::V6(a)), IpAddr::V6(b)) => {
                bits <= 128 && (u128::from(a) ^ u128::from(b)).leading_zeros() >= bits
            }
            _ => false,
        };
    }
    let rule = match pattern.rsplit_once(':') {
        Some((name, n)) if !name.contains(':') || name.ends_with(']') => {
            if port.is_none() || port != n.parse().ok() {
                return false;
            }
            name
        }
        _ => pattern,
    };
    let rule = rule
        .trim_matches(['[', ']'])
        .trim_start_matches("*.")
        .trim_matches('.');
    !rule.is_empty()
        && (host == rule
            || (ip.is_none() && host.strip_suffix(rule).is_some_and(|s| s.ends_with('.'))))
}

pub fn proxy_for(url: &Url) -> Option<String> {
    let host = url
        .host_str()?
        .trim_matches(['[', ']'])
        .trim_end_matches('.');
    let ip = host.parse::<IpAddr>().ok();
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || ip.is_some_and(local)
    {
        return None;
    }
    let cfg = CONFIG.get()?;
    if cfg
        .bypass
        .iter()
        .any(|rule| excluded(host, ip, url.port_or_known_default(), rule))
    {
        return None;
    }
    let fallback = match url.scheme() {
        "https" | "wss" => &cfg.https,
        "http" | "ws" => &cfg.http,
        _ => return None,
    };
    let origin = format!("{}/", url.origin().ascii_serialization());
    if let Some(answer) = automatic(&origin) {
        return (!answer.is_empty()).then_some(answer);
    }
    if cfg
        .system_bypass
        .iter()
        .any(|rule| system_excluded(host, ip, rule))
    {
        return None;
    }
    fallback.clone().filter(|s| !s.is_empty())
}
pub fn client() -> ClientBuilder {
    let builder = Client::builder();
    if CONFIG.get().is_some() {
        builder.proxy(Proxy::custom(proxy_for))
    } else {
        builder
    }
}
