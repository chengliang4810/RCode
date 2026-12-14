use crate::markdown::{invalid, read_markdown};
use regex::{Captures, Regex};
use std::{
    io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Debug)]
pub struct Template {
    pub name: String,
    pub path: PathBuf,
    pub description: String,
    pub argument_hint: Option<String>,
    pub model: Option<String>,
    pub agent: Option<String>,
    pub content: String,
}

#[derive(Debug)]
pub struct TemplateSelection {
    pub name: String,
    pub path: PathBuf,
    pub arguments: String,
    pub preview: Option<String>,
}

impl TemplateSelection {
    pub fn refresh(mut self, catalog: &crate::Catalog) -> Option<Self> {
        if catalog.templates.get(&self.name)?.path != self.path {
            return None;
        }
        self.preview = None;
        Some(self)
    }
}

fn parse_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(first) = chars.next() {
        if first.is_whitespace() {
            continue;
        }
        let mut token = String::new();
        if matches!(first, '\'' | '"') {
            let start = chars.clone();
            loop {
                let Some(ch) = chars.next() else {
                    chars = start;
                    token.clear();
                    token.push(first);
                    break;
                };
                if ch == first {
                    break;
                }
                if ch == '\\' && chars.next_if_eq(&first).is_some() {
                    token.push(first);
                } else {
                    token.push(ch);
                }
            }
        } else {
            token.push(first);
        }
        while let Some(ch) = chars.next_if(|c| !c.is_whitespace()) {
            token.push(ch);
        }
        args.push(token);
    }
    args
}

impl Template {
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        let (mut meta, content) = read_markdown(path)?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("invalid prompt name"))?
            .to_owned();
        let description = meta
            .remove("description")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let mut chars = content
                    .lines()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or_default()
                    .chars();
                let mut description: String = chars.by_ref().take(60).collect();
                if chars.next().is_some() {
                    description.push_str("...");
                }
                description
            });
        Ok(Self {
            name,
            path: path.to_owned(),
            description,
            argument_hint: meta.remove("argument-hint"),
            model: meta.remove("model").filter(|v| !v.trim().is_empty()),
            agent: meta.remove("agent").filter(|v| !v.trim().is_empty()),
            content,
        })
    }

    pub fn expand(&self, input: &str) -> String {
        static PARAM: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\$\{([0-9]+|@|ARGUMENTS):-([^}]*)\}|\$\{@:([0-9]+)(?::([0-9]+))?\}|\$(ARGUMENTS|@|[0-9]+)").unwrap()
        });
        let args = parse_args(input);
        let all = args.join(" ");
        PARAM
            .replace_all(&self.content, |m: &Captures<'_>| {
                if let Some(from) = m.get(3) {
                    let start = from
                        .as_str()
                        .parse::<usize>()
                        .unwrap_or(usize::MAX)
                        .saturating_sub(1)
                        .min(args.len());
                    let count = m
                        .get(4)
                        .and_then(|n| n.as_str().parse().ok())
                        .unwrap_or(args.len());
                    return args[start..start.saturating_add(count).min(args.len())].join(" ");
                }
                let key = m.get(1).or_else(|| m.get(5)).unwrap().as_str();
                let value = match key {
                    "@" | "ARGUMENTS" => all.as_str(),
                    n => n
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| i.checked_sub(1))
                        .and_then(|i| args.get(i))
                        .map(String::as_str)
                        .unwrap_or_default(),
                };
                if value.is_empty() {
                    m.get(2).map(|d| d.as_str()).unwrap_or_default().to_owned()
                } else {
                    value.to_owned()
                }
            })
            .into_owned()
    }
}
