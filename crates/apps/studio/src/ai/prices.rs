//! List prices, dated: what an estimate of the job in hand is made from.

/// The date the table was written. The lane that wires each provider
/// confirms its prices against the provider's page.
pub const PRICES_DATED: &str = "2026-11-29";

/// One list price.
pub struct Price {
    pub provider: &'static str,
    pub model: &'static str,
    pub tier: &'static str,
    pub usd: f64,
    pub unit: &'static str,
}

/// List prices, rough, from memory (see [`PRICES_DATED`]).
pub const PRICES: &[Price] = &[
    Price { provider: "openai", model: "gpt-image-1", tier: "low", usd: 0.01, unit: "image" },
    Price { provider: "openai", model: "gpt-image-1", tier: "medium", usd: 0.04, unit: "image" },
    Price { provider: "openai", model: "gpt-image-1", tier: "high", usd: 0.17, unit: "image" },
    Price { provider: "fish", model: "tts", tier: "default", usd: 0.015, unit: "minute" },
    Price { provider: "elevenlabs", model: "sound-effects", tier: "default", usd: 0.15, unit: "clip" },
];

pub fn price(provider: &str, model: &str, tier: &str) -> Option<f64> {
    PRICES
        .iter()
        .find(|p| p.provider == provider && p.model == model && p.tier == tier)
        .map(|p| p.usd)
}

/// Approximate cost of the one input picture of an edit call, per call,
/// from the provider's image-input token price (see [`PRICES_DATED`]).
/// A model absent here has no quote for an edit.
pub const INPUT_PRICES: &[(&str, &str, f64)] = &[("openai", "gpt-image-1", 0.011)];

pub fn input_price(provider: &str, model: &str) -> Option<f64> {
    INPUT_PRICES
        .iter()
        .find(|(p, m, _)| *p == provider && *m == model)
        .map(|(_, _, usd)| *usd)
}
