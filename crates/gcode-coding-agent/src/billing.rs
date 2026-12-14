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

pub(crate) fn record_usage(
    session: &mut Session,
    turn: &str,
    entry: &str,
    provider: Option<&str>,
    model: &str,
    usage: &Usage,
    pricing: Option<&Pricing>,
) -> io::Result<Option<f64>> {
    let usd = pricing.and_then(|p| estimate(usage, p));
    session.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: serde_json::json!({"turn":turn,"entry":entry,"provider":provider,"model":model,"usage":usage,"usd":usd}),
    })?;
    Ok(usd)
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

pub(crate) fn record_interrupted(
    session: &mut Session,
    turn: &str,
    entry: &str,
    client: &gcode_ai::Client,
    model: &str,
    pricing: Option<&Pricing>,
    emit: &mut impl FnMut(crate::Event),
) -> io::Result<()> {
    for usage in client.take_interrupted_usage() {
        let cost = record_usage(
            session,
            turn,
            entry,
            client.connection_id(),
            model,
            &usage,
            pricing,
        )?;
        emit(crate::Event::Usage(usage, cost));
    }
    Ok(())
}
