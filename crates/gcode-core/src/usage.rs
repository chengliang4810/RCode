use crate::Application;
use gcode_sessions::usage::{label, Charge, Ledger};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    io::{Error, ErrorKind, Result},
};

const HOUR: i64 = 3_600_000;
const DAY: i64 = HOUR * 24;

fn series_key((provider, id): (&str, &str)) -> String {
    if provider.is_empty() {
        id.to_owned()
    } else {
        format!("{provider}:{id}")
    }
}

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "Invalid usage query")
}

impl Application {
    pub fn usage_request(&self, method: &str, path: &str) -> Option<Result<Value>> {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        if method != "GET" || route != "/api/usage/analytics" {
            return None;
        }
        Some((|| {
            let params = url::form_urlencoded::parse(query.as_bytes()).collect::<BTreeMap<_, _>>();
            let get = |key: &str| params.get(key).map(|s| s.as_ref());
            let range = get("range").unwrap_or("7d");
            let group = get("groupBy").unwrap_or("total");
            if !matches!(group, "model" | "provider" | "project" | "total") {
                return Err(invalid());
            }
            let offset = get("tzOffsetMinutes")
                .unwrap_or("0")
                .parse::<i64>()
                .ok()
                .filter(|n| (-840..=840).contains(n))
                .ok_or_else(invalid)?
                * 60000;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(Error::other)?
                .as_millis() as i64;
            let floor = |t: i64, unit: i64| (t - offset).div_euclid(unit) * unit + offset;
            let today = floor(now, DAY);
            let mut ledger = self.sessions.charges()?;
            ledger.extend(self.contacts.charges()?);
            // Independent generation shares session IDs but never replaces delegated usage.
            let billed_sessions: HashSet<_> = ledger.iter().map(|s| s.id.clone()).collect();
            self.generation_charges(&mut ledger)?;
            ledger.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
            let mut seen = HashSet::new();
            let mut events = Vec::new();
            let mut mirrors = Vec::new();
            for session in &ledger {
                for c in &session.charges {
                    if c.ts > now || c.ts < 0 {
                        continue;
                    }
                    if let Some(child) = &c.child {
                        if !billed_sessions.contains(child) {
                            mirrors.push((session, c));
                        }
                    } else if seen.insert(&c.id) {
                        events.push((session, c));
                    }
                }
            }
            // A surviving fork may own only some of the deleted child's requests.
            events.extend(mirrors.into_iter().filter(|(_, c)| seen.insert(&c.id)));
            let start = match range {
                "today" => today,
                "24h" => floor(now, HOUR) - 23 * HOUR,
                "7d" => today - 6 * DAY,
                "30d" => today - 29 * DAY,
                "90d" => today - 89 * DAY,
                "all" => floor(events.iter().map(|(_, c)| c.ts).min().unwrap_or(today), DAY),
                _ => return Err(invalid()),
            };
            let (unit, granularity) = match range {
                "today" | "24h" => (HOUR, "hour"),
                "all" if now - start > 90 * DAY => (7 * DAY, "week"),
                _ => (DAY, "day"),
            };
            let span = match range {
                "today" => DAY,
                "24h" => 24 * HOUR,
                _ => today + DAY - start,
            };
            let mut complete = Totals::default();
            let mut previous = Totals::default();
            let mut providers = BTreeMap::new();
            let mut models = BTreeMap::new();
            let mut projects = BTreeMap::new();
            let mut series = BTreeMap::new();
            let mut days = BTreeMap::new();
            let mut available_providers = BTreeMap::new();
            let mut available_models = BTreeMap::new();
            let mut available_projects = BTreeMap::new();
            let mut buckets = (0..=(now - start) / unit)
                .map(|_| Bucket::default())
                .collect::<Vec<_>>();
            for (s, c) in events {
                let p = c.provider.as_str();
                let m = c.model.as_str();
                let dir = s.project.as_str();
                let name = dir
                    .rsplit(['/', '\\'])
                    .find(|part| !part.is_empty())
                    .unwrap_or(dir);
                available_providers
                    .entry(p)
                    .or_insert_with(|| json!({"id":p,"label":p}));
                available_models
                    .entry((p, m))
                    .or_insert_with(|| json!({"id":m,"label":m,"providerId":p,"providerLabel":p}));
                available_projects
                    .entry(dir)
                    .or_insert_with(|| json!({"dir":dir,"label":name}));
                if get("provider").is_some_and(|x| x != p)
                    || get("model").is_some_and(|x| x != m)
                    || get("project").is_some_and(|x| x != dir)
                {
                    continue;
                }
                let day = floor(c.ts, DAY);
                if day >= today - 364 * DAY || day >= start {
                    days.entry(day).or_insert_with(Totals::default).add(s, c)
                }
                if c.ts < start {
                    if c.ts >= start - span && c.ts <= now - span {
                        previous.add(s, c)
                    }
                    continue;
                }
                complete.add(s, c);
                providers.entry(p).or_insert_with(Totals::default).add(s, c);
                models
                    .entry((p, m))
                    .or_insert_with(Totals::default)
                    .add(s, c);
                projects
                    .entry(dir)
                    .or_insert_with(Totals::default)
                    .add(s, c);
                let (key, title) = match group {
                    "model" => ((p, m), m),
                    "provider" => (("", p), p),
                    "project" => (("", dir), name),
                    _ => (("", "total"), "Total"),
                };
                series.insert(key, title);
                let b = &mut buckets[((c.ts - start) / unit) as usize];
                b.total.add(s, c);
                b.groups.entry(key).or_default().add(s, c);
            }
            let mut streak = 0;
            let mut longest = 0;
            let mut last = None;
            let mut active = 0;
            for &ts in days.keys().filter(|&&ts| ts >= floor(start, DAY)) {
                streak = if last == Some(ts - DAY) {
                    streak + 1
                } else {
                    1
                };
                longest = longest.max(streak);
                last = Some(ts);
                active += 1;
            }
            if last.is_none_or(|ts| ts < today - DAY) {
                streak = 0
            }
            let mut summary = complete.values();
            summary["activeDays"] = json!(active);
            summary["currentStreakDays"] = json!(streak);
            summary["longestStreakDays"] = json!(longest);
            summary["errors"] = Value::Null;
            summary["avgCostPerSession"] =
                json!(ratio(complete.usd, complete.sessions.len() as f64));
            summary["avgTokensPerTurn"] =
                json!(ratio(complete.tokens() as f64, complete.turns.len() as f64));
            summary["cacheHitRate"] = json!(ratio(
                complete.read as f64,
                complete.read as f64 + complete.input as f64 + complete.write as f64
            ));
            let prior = (range != "all").then(|| {
                let mut out = previous.values();
                for (field, key) in [
                    ("costUsd", "costDeltaPct"),
                    ("totalTokens", "tokensDeltaPct"),
                    ("sessions", "sessionsDeltaPct"),
                    ("turns", "turnsDeltaPct"),
                ] {
                    let old = out[field].as_f64().unwrap_or_default();
                    let incomplete = match field {
                        "costUsd" => previous.unpriced > 0 || complete.unpriced > 0,
                        "totalTokens" => previous.missing_usage > 0 || complete.missing_usage > 0,
                        _ => false,
                    };
                    if old > 0. && !incomplete {
                        out[key] =
                            json!((summary[field].as_f64().unwrap_or_default() / old - 1.) * 100.)
                    } else {
                        out[key] = Value::Null
                    }
                }
                out
            });
            let rows = |mut items: Vec<Value>| {
                items.sort_by(|a, b| {
                    b["costUsd"]
                        .as_f64()
                        .partial_cmp(&a["costUsd"].as_f64())
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(b["totalTokens"].as_u64().cmp(&a["totalTokens"].as_u64()))
                });
                items
            };
            let providers = rows(
                providers
                    .iter()
                    .map(|(id, t)| t.row(&available_providers[id], &complete))
                    .collect(),
            );
            let models = rows(
                models
                    .iter()
                    .map(|(key, t)| t.row(&available_models[key], &complete))
                    .collect(),
            );
            let projects = rows(
                projects
                    .iter()
                    .map(|(dir, t)| t.row(&available_projects[dir], &complete))
                    .collect(),
            );
            let series: Vec<_> = series
                .into_iter()
                .map(|(key, label)| {
                    let title = if key.0.is_empty() {
                        label.to_owned()
                    } else {
                        format!("{label} · {}", key.0)
                    };
                    json!({"key":series_key(key),"label":title})
                })
                .collect();
            let buckets:Vec<_>=buckets.into_iter().enumerate().map(|(i,b)|{
                let ts=start+i as i64*unit;
                let mut row=b.total.values();
                row["ts"]=json!(ts);
                row["label"]=json!(label(ts-offset,unit==HOUR));
                row["totalCostUsd"]=json!(b.total.usd);
                row["breakdown"]=Value::Object(b.groups.into_iter().map(|(key,t)|(series_key(key),json!({"tokens":t.tokens(),"costUsd":t.usd,"unpricedCalls":t.unpriced,"missingUsageCalls":t.missing_usage,"sessions":t.sessions.len(),"turns":t.turns.len()}))).collect());
                row
            }).collect();
            let max = days
                .range(today - 364 * DAY..)
                .map(|(_, d)| d.tokens())
                .max()
                .unwrap_or(0)
                .max(1);
            let empty = Totals::default();
            let heatmap:Vec<_>=(0..365).rev().map(|i|{
                let ts=today-i*DAY;
                let d=days.get(&ts).unwrap_or(&empty);
                json!({"ts":ts,"date":label(ts-offset,false),"level":(4.*d.tokens() as f64/max as f64).ceil() as u8,"unpricedCalls":d.unpriced,"costUsd":d.usd,"totalTokens":d.tokens(),"sessions":d.sessions.len(),"turns":d.turns.len()})
            }).collect();
            let filtered = ["provider", "model", "project"]
                .iter()
                .any(|k| get(k).is_some());
            let reason = complete.turns.is_empty().then_some(if filtered {
                "filtered_empty"
            } else {
                "no_usage_in_range"
            });
            Ok(
                json!({"summary":summary,"previousPeriod":prior,"buckets":buckets,"series":series,"providers":providers,"models":models,"projects":projects,"heatmap":heatmap,
                    "availableFilters":{"providers":available_providers.into_values().collect::<Vec<_>>(),"models":available_models.into_values().collect::<Vec<_>>(),"projects":available_projects.into_values().collect::<Vec<_>>()},
                    "meta":{"range":range,"groupBy":group,"bucketGranularity":granularity,"startTs":start,"endTs":now,"sourcesCount":ledger.len(),"lastSyncedAt":now,"backfilling":false,"backfillEarliestTs":null,"emptyReason":reason,"generatedAt":now}
                }),
            )
        })())
    }
}

fn ratio(a: f64, b: f64) -> f64 {
    if b > 0. {
        a / b
    } else {
        0.
    }
}
#[derive(Default)]
struct Bucket<'a> {
    total: Totals<'a>,
    groups: BTreeMap<(&'a str, &'a str), Totals<'a>>,
}

#[derive(Default)]
struct Totals<'a> {
    sessions: HashSet<&'a str>,
    turns: HashSet<(&'a str, &'a str)>,
    input: u64,
    output: u64,
    reasoning: u64,
    read: u64,
    write: u64,
    usd: f64,
    unpriced: usize,
    missing_usage: usize,
}

impl<'a> Totals<'a> {
    fn add(&mut self, s: &'a Ledger, c: &'a Charge) {
        if !s.id.is_empty() {
            self.sessions.insert(&s.id);
        }
        self.turns.insert((&s.id, &c.turn));
        let u = &c.usage;
        let inconsistent_reasoning = u
            .output
            .zip(u.reasoning)
            .is_some_and(|(output, reasoning)| reasoning > output);
        let inconsistent_cache =
            u.cache_write_1h.unwrap_or_default() > u.cache_write.unwrap_or_default();
        if u.input.is_none() || u.output.is_none() || inconsistent_reasoning || inconsistent_cache {
            self.missing_usage += 1;
        }
        let reasoning = u
            .reasoning
            .filter(|_| !inconsistent_reasoning)
            .unwrap_or_default();
        self.input += u.input.unwrap_or_default();
        self.output += u.output.unwrap_or_default().saturating_sub(reasoning);
        self.reasoning += reasoning;
        self.read += u.cache_read.unwrap_or_default();
        self.write += u.cache_write.unwrap_or_default();
        if let Some(usd) = c.usd {
            self.usd += usd
        } else {
            self.unpriced += 1
        }
    }
    fn tokens(&self) -> u64 {
        self.input + self.output + self.read + self.write + self.reasoning
    }
    fn values(&self) -> Value {
        json!({"costUsd":self.usd,"unpricedCalls":self.unpriced,"missingUsageCalls":self.missing_usage,"totalTokens":self.tokens(),"inputTokens":self.input,"outputTokens":self.output,"reasoningTokens":self.reasoning,"cacheReadTokens":self.read,"cacheWriteTokens":self.write,"sessions":self.sessions.len(),"turns":self.turns.len()})
    }
    fn row(&self, fields: &Value, total: &Self) -> Value {
        let mut row = self.values();
        row["share"] = json!(if total.usd > 0. {
            self.usd / total.usd
        } else {
            ratio(self.tokens() as f64, total.tokens() as f64)
        });
        if let (Some(values), Some(fields)) = (row.as_object_mut(), fields.as_object()) {
            values.extend(fields.clone());
        }
        row
    }
}
