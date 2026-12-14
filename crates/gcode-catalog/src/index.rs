use crate::{Pricing, Usage};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    io,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metadata {
    pub provider: String,
    pub context_window: u64,
    pub max_output: u64,
    pub input_types: Vec<String>,
    pub reasoning_levels: Vec<String>,
    pub pricing: Option<Pricing>,
}

impl Metadata {
    pub fn cost_usd(&self, usage: Usage) -> Option<f64> {
        self.pricing.as_ref()?.cost_usd(usage)
    }
}

#[derive(Deserialize)]
struct Provider {
    api: Option<String>,
    #[serde(default)]
    models: BTreeMap<String, Model>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    tool_call: Option<bool>,
    canonical_model_id: Option<String>,
    #[serde(default)]
    limit: Limits,
    modalities: Option<Modalities>,
    #[serde(default)]
    reasoning_options: Vec<Reasoning>,
    cost: Option<Pricing>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Limits {
    context: u64,
    output: u64,
}

#[derive(Deserialize)]
struct Modalities {
    #[serde(default)]
    input: Vec<String>,
}

#[derive(Deserialize)]
struct Reasoning {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    values: Vec<String>,
}

fn host(url: &str) -> Option<String> {
    // V1 ranks by URL.Host, which retains explicit default ports.
    let parsed = Url::parse(url).ok()?;
    parsed.host_str()?;
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    (!authority.is_empty()).then(|| authority.to_ascii_lowercase())
}

struct Candidate {
    host: Option<String>,
    metadata: Metadata,
    tool_call: Option<bool>,
}

#[derive(Default)]
pub(crate) struct Index {
    models: Vec<Candidate>,
    aliases: HashMap<String, Vec<usize>>,
}

impl Index {
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let providers: BTreeMap<String, Provider> = serde_json::from_slice(data)?;
        let mut index = Self::default();
        for (name, provider) in providers {
            let domain = provider.api.as_deref().and_then(host);
            for (key, model) in provider.models {
                if model.id.trim().is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "missing model id",
                    ));
                }
                let scoped = format!("{name}/{}", model.id);
                let pos = index.models.len();
                for alias in [
                    model.id,
                    key,
                    scoped,
                    model.canonical_model_id.unwrap_or_default(),
                ] {
                    if alias.is_empty() {
                        continue;
                    }
                    let matches = index.aliases.entry(alias).or_default();
                    if matches.last() != Some(&pos) {
                        matches.push(pos);
                    }
                }
                let inputs = model.modalities.map(|m| m.input).unwrap_or_default();
                let input_types = ["text", "image", "audio", "video", "pdf"]
                    .into_iter()
                    .filter(|v| *v == "text" || inputs.iter().any(|i| i == v))
                    .map(String::from)
                    .collect();
                let reasoning_levels = ["none", "minimal", "low", "medium", "high", "xhigh", "max"]
                    .into_iter()
                    .filter(|v| {
                        model
                            .reasoning_options
                            .iter()
                            .any(|o| o.kind == "effort" && o.values.iter().any(|value| value == v))
                    })
                    .map(String::from)
                    .collect();
                index.models.push(Candidate {
                    host: domain.clone(),
                    tool_call: model.tool_call,
                    metadata: Metadata {
                        provider: name.clone(),
                        context_window: model.limit.context,
                        max_output: model.limit.output,
                        input_types,
                        reasoning_levels,
                        pricing: model.cost,
                    },
                });
            }
        }
        if index.models.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty model catalog",
            ));
        }
        Ok(index)
    }

    pub fn lookup(&self, id: &str, base_url: &str) -> Option<Metadata> {
        self.candidate(id, base_url).map(|row| row.metadata.clone())
    }

    pub fn tool_call(&self, id: &str, base_url: &str) -> Option<bool> {
        self.candidate(id, base_url)?.tool_call
    }

    fn candidate(&self, id: &str, base_url: &str) -> Option<&Candidate> {
        let id = if self.aliases.contains_key(id) {
            id
        } else {
            id.rsplit('/').next()?.split(':').next()?
        };
        let candidates = self.aliases.get(id)?;
        let domain = host(base_url);
        let prefix = id.split_once('/').map(|(p, _)| p);
        candidates
            .iter()
            .map(|&pos| &self.models[pos])
            .min_by_key(|candidate| {
                if candidate.host.is_some() && candidate.host == domain {
                    0
                } else if prefix == Some(&candidate.metadata.provider) {
                    1
                } else {
                    2
                }
            })
    }
}
