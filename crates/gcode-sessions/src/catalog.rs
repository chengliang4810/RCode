use crate::{
    invalid,
    projection::{session_info, summary},
    repository::valid_id,
    sqlite::{quoted, Database},
    Repository,
};
use serde_json::{json, Value};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, HashMap},
    hash::{Hash, Hasher},
    io::Result,
};

#[derive(Default)]
struct Flags {
    pinned: i64,
    settled: i64,
}
type States = HashMap<String, Flags>;
const DIRECTORY_LIMIT: usize = 20;

impl Repository {
    fn flags(&self) -> Result<States> {
        let db = Database::open(&self.database)?;
        let rows =
            db.exec("SELECT id||':'||coalesce(pinned,0)||':'||coalesce(settled,0) FROM flags")?;
        let mut states = HashMap::new();
        for row in rows {
            let invalid_row = || invalid("invalid index flags");
            let text = std::str::from_utf8(&row).map_err(|_| invalid_row())?;
            let mut fields = text.split(':');
            let id = fields.next().ok_or_else(invalid_row)?;
            let mut number = || {
                fields
                    .next()
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(invalid_row)
            };
            states.insert(
                id.to_owned(),
                Flags {
                    pinned: number()?,
                    settled: number()?,
                },
            );
        }
        Ok(states)
    }

    fn update_flag(&self, id: &str, action: &str, enabled: bool) -> Result<Value> {
        if !valid_id(id) {
            return Err(invalid("invalid session ID"));
        }
        let _guard = self.storage.retention_guard()?;
        self.resolve(id)?;
        let field = match action {
            "pin" => "pinned",
            "settle" => "settled",
            _ => return Err(invalid("unknown flag")),
        };
        let now = if enabled {
            chrono::Utc::now().timestamp_millis()
        } else {
            0
        };
        let id = quoted(id);
        Database::open(&self.database)?.exec(&format!("BEGIN IMMEDIATE;INSERT OR IGNORE INTO flags(id) VALUES({id});UPDATE flags SET {field}={now} WHERE id={id};DELETE FROM flags WHERE id={id} AND coalesce(pinned,0)=0 AND coalesce(settled,0)=0;COMMIT;"))?;
        Ok(json!({"ok":true}))
    }

    pub(super) fn decorate_page(&self, data: &mut [Value]) -> Result<()> {
        let flags = self.flags()?;
        for row in data {
            if let Some(state) = row["id"]
                .as_str()
                .and_then(|id| flags.get(id))
                .filter(|f| f.settled > 0)
            {
                row["time"]["settled"] = state.settled.into();
            }
        }
        Ok(())
    }

    fn catalog(&self, tag: Option<&str>) -> Result<Value> {
        let page = self.list_by_parent(None, false, "", 0..usize::MAX, Some("null"))?;
        let flags = self.flags()?;
        let mut directories = BTreeMap::new();
        let mut pinned = Vec::new();
        for row in page.items {
            let state = flags.get(&row.id);
            if let Some(flag) = state.filter(|s| s.pinned > 0) {
                pinned.push((flag.pinned, row.id.clone()));
            }
            let (sessions, more) = directories
                .entry(row.cwd.clone())
                .or_insert((Vec::new(), false));
            if sessions.len() >= DIRECTORY_LIMIT {
                *more = true;
                continue;
            }
            let mut session = summary(&row)?;
            if let Some(flag) = state.filter(|s| s.settled > 0) {
                session["time"]["settled"] = flag.settled.into();
            }
            sessions.push(session);
        }
        pinned.sort_by_key(|a| std::cmp::Reverse(a.0));
        let pins: Vec<_> = pinned.into_iter().map(|(_, id)| id).collect();
        let dirs:Vec<_>=directories.into_iter().map(|(dir,(sessions,more))|json!({"directory":dir,"sessions":sessions,"hasMore":more,"nextCursor":more.then(||DIRECTORY_LIMIT.to_string())})).collect();
        let complete = page.errors.is_empty();
        let mut data = json!({"available":true,"complete":complete,"partial":!complete,"errors":page.errors,"directories":dirs,"pinnedSessionIds":pins,"supportsTaskSettle":true});
        if complete {
            let mut hasher = DefaultHasher::new();
            data.hash(&mut hasher);
            let digest = format!("{:016x}", hasher.finish());
            if tag == Some(digest.as_str()) {
                return Ok(json!({"contentTag":digest,"unchanged":true}));
            }
            data["contentTag"] = digest.into();
        }
        Ok(data)
    }

    pub(super) fn index_route(
        &self,
        method: &str,
        tail: &str,
        query: &str,
    ) -> Option<Result<Value>> {
        let tag = url::form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == "contentTag")
            .map(|(_, v)| v);
        match (method, tail) {
            ("GET", "" | "/") => return Some(self.catalog(tag.as_deref())),
            ("POST", "/sync") => return Some(self.catalog(None)),
            _ => {}
        }
        let rest = tail.strip_prefix("/session/")?;
        let (sid, action) = rest.split_once('/').unwrap_or((rest, ""));
        match (method, action) {
            ("GET", "") => Some(self.snapshot(sid).and_then(|s| {
                let mut session = session_info(&s)?;
                self.decorate_page(std::slice::from_mut(&mut session))?;
                Ok(json!({"session":session}))
            })),
            ("POST" | "DELETE", "pin" | "settle") => {
                Some(self.update_flag(sid, action, method == "POST"))
            }
            _ => None,
        }
    }
}
