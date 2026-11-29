//! The budget: a dated price table, a ledger of what was spent
//! (`<root>/ledger.jsonl`) and a monthly cap per provider
//! (`<root>/budget.json`, default [`DEFAULT_CAP_USD`]).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::AiError;

pub const DEFAULT_CAP_USD: f64 = 50.0;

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

/// One ledger line.
pub struct Entry {
    pub t: u64,
    pub day: String,
    pub provider: String,
    pub kind: String,
    pub usd: f64,
    pub job: u64,
}

/// `YYYY-MM-DD` of a Unix time (UTC).
pub fn day_of(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    // Days since 1970-01-01 to a civil date (Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn today() -> String {
    day_of(now())
}

/// Every provider's cap that was set.
pub fn caps(root: &Path) -> BTreeMap<String, f64> {
    let Ok(text) = fs::read_to_string(root.join("budget.json")) else {
        return BTreeMap::new();
    };
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    v["caps"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                .collect()
        })
        .unwrap_or_default()
}

pub fn cap(root: &Path, provider: &str) -> f64 {
    caps(root).get(provider).copied().unwrap_or(DEFAULT_CAP_USD)
}

pub fn set_cap(root: &Path, provider: &str, usd: f64) -> Result<(), AiError> {
    let mut all = caps(root);
    all.insert(provider.to_owned(), usd);
    fs::create_dir_all(root).map_err(|e| AiError::Failed(format!("{}: {e}", root.display())))?;
    let text = json!({ "caps": all }).to_string();
    fs::write(root.join("budget.json"), text)
        .map_err(|e| AiError::Failed(format!("budget.json: {e}")))
}

/// Appends one line to the ledger.
pub fn record(root: &Path, e: &Entry) -> Result<(), AiError> {
    fs::create_dir_all(root).map_err(|e| AiError::Failed(format!("{}: {e}", root.display())))?;
    let line = json!({
        "t": e.t, "day": e.day, "provider": e.provider, "kind": e.kind,
        "usd": e.usd, "job": e.job,
    });
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("ledger.jsonl"))
        .map_err(|e| AiError::Failed(format!("ledger.jsonl: {e}")))?;
    writeln!(f, "{line}").map_err(|e| AiError::Failed(format!("ledger.jsonl: {e}")))
}

/// What was spent on days starting with `day_prefix` (`2026-11` for a
/// month, `2026-11-29` for a day), by `provider` or by all.
pub fn spent(root: &Path, provider: Option<&str>, day_prefix: &str) -> f64 {
    let Ok(text) = fs::read_to_string(root.join("ledger.jsonl")) else {
        return 0.0;
    };
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["day"].as_str().is_some_and(|d| d.starts_with(day_prefix)))
        .filter(|v| provider.is_none_or(|p| v["provider"].as_str() == Some(p)))
        .filter_map(|v| v["usd"].as_f64())
        .sum()
}

/// `Err(OverBudget)` when `estimate_usd` would take `provider` past its
/// cap this month and the caller did not `confirm`.
pub fn gate(
    root: &Path,
    provider: &str,
    estimate_usd: f64,
    confirm: bool,
    day: &str,
) -> Result<(), AiError> {
    let month = &day[..day.len().min(7)];
    let spent = spent(root, Some(provider), month);
    let cap = cap(root, provider);
    if !confirm && spent + estimate_usd > cap {
        return Err(AiError::OverBudget(format!(
            "{provider}: ${spent:.2} spent this month plus ${estimate_usd:.2} would pass the ${cap:.2} cap; send confirm:true to go on"
        )));
    }
    Ok(())
}
