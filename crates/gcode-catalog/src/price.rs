use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    #[serde(default)]
    pub cache_write_1h: u64,
    pub reasoning: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pricing {
    #[serde(flatten)]
    base: Rates,
    #[serde(default)]
    tiers: Vec<Tier>,
    context_over_200k: Option<Rates>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Tier {
    tier: Threshold,
    #[serde(flatten)]
    rates: Rates,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Threshold {
    #[serde(rename = "type")]
    kind: String,
    size: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Rates {
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    reasoning: Option<f64>,
}

impl Pricing {
    pub fn with_fallback(mut self, saved: Option<&Self>) -> Self {
        let fallback = saved.map(|p| &p.base);
        let valid = |rate: &f64| rate.is_finite() && *rate >= 0.;
        let merge = |rate: &mut Rates, prior: Option<&Rates>| {
            for (current, previous) in [
                (&mut rate.input, prior.and_then(|r| r.input)),
                (&mut rate.output, prior.and_then(|r| r.output)),
                (&mut rate.cache_read, prior.and_then(|r| r.cache_read)),
                (&mut rate.cache_write, prior.and_then(|r| r.cache_write)),
                (&mut rate.reasoning, prior.and_then(|r| r.reasoning)),
            ] {
                *current = current.filter(valid).or(previous.filter(valid));
            }
        };
        merge(&mut self.base, fallback);
        for tier in &mut self.tiers {
            merge(&mut tier.rates, None);
        }
        if let Some(rate) = &mut self.context_over_200k {
            merge(rate, None);
        }
        self
    }

    pub fn cost_usd(&self, usage: Usage) -> Option<f64> {
        let context = usage
            .input
            .checked_add(usage.cache_read)?
            .checked_add(usage.cache_write)?;
        let rates = self
            .tiers
            .iter()
            .filter(|t| t.tier.kind == "context" && context > t.tier.size)
            .max_by_key(|t| t.tier.size)
            .map(|t| &t.rates)
            .or_else(|| {
                self.context_over_200k
                    .as_ref()
                    .filter(|_| self.tiers.is_empty() && context > 200_000)
            })
            .unwrap_or(&self.base);
        let output = rates.output.or(self.base.output);
        let items = [
            (usage.input, rates.input.or(self.base.input)),
            (usage.output, output),
            (usage.cache_read, rates.cache_read.or(self.base.cache_read)),
            (
                usage.cache_write.checked_sub(usage.cache_write_1h)?,
                rates.cache_write.or(self.base.cache_write),
            ),
            (
                usage.cache_write_1h,
                rates.input.or(self.base.input).map(|price| price * 2.0),
            ),
            (
                usage.reasoning,
                rates.reasoning.or(self.base.reasoning).or(output),
            ),
        ];
        let mut total = 0.0;
        for (count, rate) in items {
            if count > 0 {
                total += count as f64 * rate.filter(|r| *r >= 0.0)?;
            }
        }
        total.is_finite().then_some(total / 1_000_000.0)
    }
}
