//! The budget: a dated price table, a ledger of what was spent
//! (`<root>/ledger.jsonl`) and a monthly cap per provider
//! (`<root>/budget.json`, default [`DEFAULT_CAP_USD`]).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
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
    // One answer of the Join tool on the owner's own key: about 8,000 pieces
    // of words in and 4,000 out. With a sign-in it costs nothing more.
    Price { provider: "claude", model: "join", tier: "key", usd: 0.09, unit: "answer" },
    Price { provider: "codex", model: "join", tier: "key", usd: 0.09, unit: "answer" },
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

// ---- Reservations -------------------------------------------------------
//
// A paid call holds its estimated cost against the month's cap before it is
// sent (`<root>/reservations.jsonl`, one line per step). A held amount counts
// with what was spent, so two sets cannot both fit under the cap by each
// looking at the ledger alone. Each reservation has an ID (one dispatch) and
// ends once: charged (also a ledger line), released (nothing was billed), or
// unknown (the call may have been billed: the hold stays until
// [`resolve`]). Used by concepts (docs/apps/studio/concepts.md, "Flow 2").

/// A set whose estimate is over this many USD needs `confirm`.
pub const SET_THRESHOLD_USD: f64 = 2.0;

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

/// Serialises every read-modify-append of the reservations and ledger in
/// this process.
static LOCK: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// This run of the program: a reservation made by another one is a call
/// whose outcome nobody saw.
pub fn session() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        format!("{}-{nanos:x}", std::process::id())
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Hold {
    /// Held for a call that may be in flight (of that session).
    Reserved { session: String },
    /// The call may have been billed; held until resolved.
    Unknown,
    Charged,
    Released,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reservation {
    pub id: String,
    pub provider: String,
    pub usd: f64,
    pub day: String,
    pub hold: Hold,
}

impl Reservation {
    /// Counts against the cap: reserved or unknown.
    pub fn held(&self) -> bool {
        matches!(self.hold, Hold::Reserved { .. } | Hold::Unknown)
    }

    /// A hold nobody will settle: unknown, or reserved by another run.
    pub fn ambiguous(&self) -> bool {
        match &self.hold {
            Hold::Unknown => true,
            Hold::Reserved { session: s } => s != session(),
            _ => false,
        }
    }
}

fn append(root: &Path, line: Value) -> Result<(), AiError> {
    fs::create_dir_all(root).map_err(|e| AiError::Failed(format!("{}: {e}", root.display())))?;
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("reservations.jsonl"))
        .map_err(|e| AiError::Failed(format!("reservations.jsonl: {e}")))?;
    writeln!(f, "{line}").map_err(|e| AiError::Failed(format!("reservations.jsonl: {e}")))
}

fn fold(root: &Path) -> BTreeMap<String, Reservation> {
    let mut out: BTreeMap<String, Reservation> = BTreeMap::new();
    let Ok(text) = fs::read_to_string(root.join("reservations.jsonl")) else {
        return out;
    };
    for v in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let Some(id) = v["id"].as_str() else { continue };
        match v["op"].as_str() {
            Some("reserve") => {
                out.insert(
                    id.to_owned(),
                    Reservation {
                        id: id.to_owned(),
                        provider: v["provider"].as_str().unwrap_or_default().to_owned(),
                        usd: v["usd"].as_f64().unwrap_or(0.0),
                        day: v["day"].as_str().unwrap_or_default().to_owned(),
                        hold: Hold::Reserved { session: v["session"].as_str().unwrap_or_default().to_owned() },
                    },
                );
            }
            Some(op) => {
                if let Some(r) = out.get_mut(id) {
                    r.hold = match op {
                        "charge" => {
                            if let Some(usd) = v["usd"].as_f64() {
                                r.usd = usd;
                            }
                            Hold::Charged
                        }
                        "release" => Hold::Released,
                        "unknown" => Hold::Unknown,
                        _ => continue,
                    };
                }
            }
            None => {}
        }
    }
    out
}

/// What the reservations file says of `id`.
pub fn hold(root: &Path, id: &str) -> Option<Reservation> {
    fold(root).remove(id)
}

/// USD held (reserved or unknown) for `provider` on days starting with
/// `day_prefix`.
pub fn held(root: &Path, provider: &str, day_prefix: &str) -> f64 {
    fold(root)
        .values()
        .filter(|r| r.held() && r.provider == provider && r.day.starts_with(day_prefix))
        .map(|r| r.usd)
        .sum()
}

/// Holds nobody will settle: for the owner to reconcile.
pub fn pending(root: &Path) -> Vec<Reservation> {
    fold(root).into_values().filter(Reservation::ambiguous).collect()
}

/// Each limit an `estimate_usd` for `provider` would pass, as a sentence:
/// the set threshold, and the month's cap counting what is held.
pub fn exceeded(root: &Path, provider: &str, estimate_usd: f64, day: &str) -> Vec<String> {
    let mut out = Vec::new();
    if estimate_usd > SET_THRESHOLD_USD {
        out.push(format!(
            "the set's estimate ${estimate_usd:.2} is over the ${SET_THRESHOLD_USD:.2} set threshold"
        ));
    }
    let month = &day[..day.len().min(7)];
    let spent = spent(root, Some(provider), month);
    let held = held(root, provider, month);
    let cap = cap(root, provider);
    if spent + held + estimate_usd > cap {
        out.push(format!(
            "{provider}: ${spent:.2} spent and ${held:.2} held this month plus ${estimate_usd:.2} would pass the ${cap:.2} cap"
        ));
    }
    out
}

/// Holds `items` (dispatch ID, USD) together against `provider`'s cap, or
/// none of them. Refuses an ID already charged, unknown or held (an
/// ambiguous submission needs the owner's review before another charge),
/// and, without `confirm`, a total that with what is spent and held passes
/// the cap.
pub fn reserve_many(
    root: &Path,
    provider: &str,
    items: &[(String, f64)],
    confirm: bool,
    day: &str,
) -> Result<(), AiError> {
    reserve_many_as(root, provider, items, confirm, day, session())
}

pub fn reserve_many_as(
    root: &Path,
    provider: &str,
    items: &[(String, f64)],
    confirm: bool,
    day: &str,
    session: &str,
) -> Result<(), AiError> {
    let _guard = lock();
    let all = fold(root);
    for (id, _) in items {
        match all.get(id).map(|r| &r.hold) {
            None | Some(Hold::Released) => {}
            Some(Hold::Charged) => {
                return Err(AiError::Failed(format!(
                    "dispatch {id} was already charged: give a new request_id"
                )));
            }
            Some(Hold::Unknown) | Some(Hold::Reserved { .. }) => {
                return Err(AiError::Failed(format!(
                    "dispatch {id} may already have been billed (its outcome is unknown): the owner reviews it before another charge"
                )));
            }
        }
    }
    let month = &day[..day.len().min(7)];
    let total: f64 = items.iter().map(|(_, u)| u).sum();
    let spent = spent(root, Some(provider), month);
    let held: f64 = all
        .values()
        .filter(|r| r.held() && r.provider == provider && r.day.starts_with(month))
        .map(|r| r.usd)
        .sum();
    let cap = cap(root, provider);
    if !confirm && spent + held + total > cap {
        return Err(AiError::OverBudget(format!(
            "{provider}: ${spent:.2} spent and ${held:.2} held this month plus ${total:.2} would pass the ${cap:.2} cap; send confirm:true to go on"
        )));
    }
    for (id, usd) in items {
        append(
            root,
            json!({"op": "reserve", "id": id, "provider": provider, "usd": usd, "day": day, "session": session}),
        )?;
    }
    Ok(())
}

/// The call for `id` was billed `usd` (the estimate when the provider does
/// not say): one ledger line, once. `Ok(false)` when it was charged before.
pub fn charge(root: &Path, id: &str, provider: &str, usd: f64, day: &str) -> Result<bool, AiError> {
    let _guard = lock();
    if fold(root).get(id).is_some_and(|r| r.hold == Hold::Charged) {
        return Ok(false);
    }
    record(
        root,
        &Entry {
            t: now(),
            day: day.to_owned(),
            provider: provider.to_owned(),
            kind: "concept-image".to_owned(),
            usd,
            job: 0,
        },
    )?;
    append(root, json!({"op": "charge", "id": id, "usd": usd}))?;
    Ok(true)
}

/// Nothing was billed for `id`: its hold ends. A no-op unless it is held.
pub fn release(root: &Path, id: &str) -> Result<(), AiError> {
    let _guard = lock();
    if fold(root).get(id).is_some_and(Reservation::held) {
        append(root, json!({"op": "release", "id": id}))?;
    }
    Ok(())
}

/// The call for `id` may have been billed: its hold stays against the cap.
pub fn mark_unknown(root: &Path, id: &str) -> Result<(), AiError> {
    let _guard = lock();
    if fold(root).get(id).is_some_and(Reservation::held) {
        append(root, json!({"op": "unknown", "id": id}))?;
    }
    Ok(())
}

/// The owner's reconciliation of a held `id`: charged `usd`, or released.
pub fn resolve(root: &Path, id: &str, provider: &str, charged: Option<f64>, day: &str) -> Result<(), AiError> {
    if !hold(root, id).is_some_and(|r| r.held()) {
        return Err(AiError::NotFound(format!("no held reservation {id}")));
    }
    match charged {
        Some(usd) => charge(root, id, provider, usd, day).map(|_| ()),
        None => release(root, id),
    }
}
