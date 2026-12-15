use crate::{lock, Application};
use serde_json::{json, Value};
use std::{
    io::{self, ErrorKind},
    path::Path,
};

fn same_directory(path: &str, requested: &str) -> bool {
    let left = Path::new(path);
    let right = Path::new(requested);
    left == right
        || cfg!(windows)
            && left
                .components()
                .map(|c| c.as_os_str().to_ascii_lowercase())
                .eq(right
                    .components()
                    .map(|c| c.as_os_str().to_ascii_lowercase()))
}

impl Application {
    pub(super) async fn form_route(
        &self,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Option<io::Result<Value>> {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        let route = route.strip_prefix("/api").unwrap_or(route);
        if method == "GET" && route == "/form" {
            let directory = url::form_urlencoded::parse(query.as_bytes())
                .find(|(k, _)| k == "location[directory]" || k == "directory")
                .map(|(_, v)| v);
            return Some(lock(&self.active).map(|active| {
                let forms = active
                    .values()
                    .filter_map(|run| run.control.questions.as_ref()?.current())
                    .filter(|form| {
                        directory.as_ref().is_none_or(|dir| {
                            form["location"]["directory"]
                                .as_str()
                                .is_some_and(|cwd| same_directory(cwd, dir))
                        })
                    })
                    .collect();
                Value::Array(forms)
            }));
        }
        let (sid, action) = route.strip_prefix("/session/")?.split_once('/')?;
        if action != "form" && !action.starts_with("form/") {
            return None;
        }
        Some(self.session_form(method, sid, action, body).await)
    }

    async fn session_form(
        &self,
        method: &str,
        sid: &str,
        action: &str,
        body: &Value,
    ) -> io::Result<Value> {
        let control = self.running(sid)?;
        let questions = control.as_ref().and_then(|c| c.questions.as_ref());
        if method == "GET" && action == "form" {
            return Ok(Value::Array(
                questions.and_then(|q| q.current()).into_iter().collect(),
            ));
        }
        let questions = questions.ok_or(ErrorKind::NotFound)?;
        let tail = action.strip_prefix("form/").ok_or(ErrorKind::NotFound)?;
        match (method, tail.split_once('/')) {
            ("GET", None) => questions
                .current()
                .filter(|form| form["id"] == tail)
                .ok_or_else(|| ErrorKind::NotFound.into()),
            ("POST", Some((id, action @ ("reply" | "cancel")))) => {
                let answer = (action == "reply").then_some(&body["answer"]);
                questions.resolve(id, answer).await?;
                Ok(json!({"ok":true}))
            }
            _ => Err(ErrorKind::NotFound.into()),
        }
    }
}
