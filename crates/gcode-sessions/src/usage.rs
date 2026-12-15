use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub struct Ledger {
    pub id: String,
    pub created: String,
    pub project: String,
    pub charges: Vec<Charge>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Charge {
    pub id: String,
    pub ts: i64,
    pub turn: String,
    pub provider: String,
    pub model: String,
    pub child: Option<String>,
    pub usage: gcode_ai::Usage,
    pub usd: Option<f64>,
}

impl Charge {
    pub(crate) fn read(
        id: String,
        time: &str,
        selection: &Value,
        data: Value,
    ) -> std::io::Result<Self> {
        let ts = DateTime::parse_from_rfc3339(time)
            .map_err(|_| crate::invalid("invalid usage timestamp"))?
            .timestamp_millis();
        Ok(Self {
            ts,
            turn: data["turn"].as_str().unwrap_or(&id).to_owned(),
            id: data["chargeId"].as_str().map(str::to_owned).unwrap_or(id),
            provider: data["provider"]
                .as_str()
                .or_else(|| selection["providerID"].as_str())
                .unwrap_or("unknown")
                .into(),
            model: data["model"]
                .as_str()
                .or_else(|| selection["id"].as_str())
                .unwrap_or("unknown")
                .into(),
            child: data["childSessionId"].as_str().map(str::to_owned),
            usage: serde_json::from_value(data["usage"].clone())?,
            usd: data["usd"].as_f64().filter(|v| *v >= 0.),
        })
    }
}

pub fn label(local_ms: i64, hourly: bool) -> String {
    DateTime::from_timestamp_millis(local_ms)
        .map(|t| {
            t.format(if hourly { "%H:%M" } else { "%Y-%m-%d" })
                .to_string()
        })
        .unwrap_or_default()
}
