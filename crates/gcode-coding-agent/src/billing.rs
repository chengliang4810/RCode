use gcode_ai::Usage;
use gcode_catalog::{Pricing, Usage as Counts};
use gcode_sessions::{Body, Session};
use std::io;

pub fn estimate(usage: &Usage, pricing: &Pricing) -> Option<f64> {
    let reasoning = usage.reasoning.unwrap_or_default();
    pricing.cost_usd(Counts {
        input: usage.input?,
        output: usage.output?.checked_sub(reasoning)?,
        reasoning,
        cache_read: usage.cache_read.unwrap_or_default(),
        cache_write: usage.cache_write.unwrap_or_default(),
        cache_write_1h: usage.cache_write_1h.unwrap_or_default(),
    })
}

pub fn branch_cost_usd(session: &Session) -> Option<f64> {
    session
        .branch()
        .into_iter()
        .filter_map(|e| match &e.body {
            Body::Custom { custom_type, data } if custom_type == "gcode.usage" => {
                Some(&data["usd"])
            }
            _ => None,
        })
        .try_fold(0.0, |sum, v| Some(sum + v.as_f64()?))
}

pub(crate) struct Recorder<'a> {
    pub control: &'a crate::Control,
    pub client: &'a gcode_ai::Client,
    pub model: &'a str,
    pub pricing: Option<&'a Pricing>,
}

impl Recorder<'_> {
    pub fn record(
        &self,
        session: &mut Session,
        turn: &str,
        entry: &str,
        usage: &Usage,
    ) -> io::Result<Option<f64>> {
        let usd = self.pricing.and_then(|p| estimate(usage, p));
        let provider = self.client.connection_id();
        let id = session.append(Body::Custom {
            custom_type: "gcode.usage".into(),
            data: serde_json::json!({"turn":turn,"entry":entry,"provider":provider,"model":self.model,"usage":usage,"usd":usd}),
        })?;
        if let Some(charges) = &self.control.delegation.charges {
            let provider = provider.map(str::to_owned).or_else(|| {
                session.entries().iter().rev().find_map(|item| match &item.body {
                    Body::ModelChange { provider, .. } => Some(provider.clone()),
                    _ => None,
                })
            });
            let _ = charges.send(crate::delegate::Charge {
                entry: id,
                session_id: session.header().id.clone(),
                provider,
                model: self.model.to_owned(),
                usage: usage.clone(),
                usd,
            });
        }
        Ok(usd)
    }

    pub fn interrupted(
        &self,
        session: &mut Session,
        turn: &str,
        entry: &str,
        emit: &mut impl FnMut(crate::Event),
    ) -> io::Result<()> {
        for usage in self.client.take_interrupted_usage() {
            let cost = self.record(session, turn, entry, &usage)?;
            emit(crate::Event::Usage(usage, cost));
        }
        Ok(())
    }
}
