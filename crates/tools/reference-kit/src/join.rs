//! A card joined with this machine's measures: each value resolved, each
//! rule printed with its numbers in, and what is absent named
//! (docs/apps/studio/visual-bible.md, "The catalogue on disk").

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value as Json;

use crate::card::{Card, Row, Source};

/// A value as this machine knows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Joined {
    pub source: Option<&'static str>,
    pub unit: Option<String>,
    /// The number: the card's own (`authored`) or the row's; `None` when
    /// the row is not on this machine.
    pub value: Option<Json>,
    /// The `measures.json` key, for a measured or estimated value.
    pub key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Resolved {
    pub values: BTreeMap<String, Joined>,
    /// Keys of measured and estimated values with no row here.
    pub missing: Vec<String>,
    /// Each rule's text with the values put in; an absent value prints its
    /// key in angle brackets, an estimate prints with `~`.
    pub rules: Vec<String>,
}

/// A number or colour with its unit as a rule prints it: `1.6 wu`,
/// `40 %`, `#aabbcc`.
pub fn show(value: &Json, unit: &str) -> String {
    let Some(n) = value.as_f64() else {
        return value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    };
    let n = (n * 1000.0).round() / 1000.0;
    match unit {
        "share" => format!("{} %", trim(n * 100.0)),
        "" => trim(n),
        u => format!("{} {u}", trim(n)),
    }
}

fn trim(n: f64) -> String {
    let n = (n * 1000.0).round() / 1000.0;
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

pub fn join(card: &Card, rows: Option<&[Row]>) -> Resolved {
    let mut values = BTreeMap::new();
    let mut missing = Vec::new();
    let mut printed: BTreeMap<&str, String> = BTreeMap::new();
    for (name, v) in &card.values {
        let unit = v.unit.clone().unwrap_or_default();
        let (value, shown) = match (v.source, &v.key) {
            (Some(Source::Measured | Source::Estimated), Some(key)) => {
                match rows.and_then(|r| r.iter().find(|row| &row.key == key)) {
                    Some(row) => {
                        let tilde = if v.source == Some(Source::Estimated) { "~" } else { "" };
                        (Some(row.value.clone()), format!("{tilde}{}", show(&row.value, &row.unit)))
                    }
                    None => {
                        missing.push(key.clone());
                        (None, format!("<{key}>"))
                    }
                }
            }
            _ => match &v.value {
                Some(j) => (Some(j.clone()), show(j, &unit)),
                None => (None, format!("<{name}>")),
            },
        };
        printed.insert(name.as_str(), shown);
        values.insert(
            name.clone(),
            Joined {
                source: v.source.map(Source::id),
                unit: v.unit.clone(),
                value,
                key: v.key.clone(),
            },
        );
    }
    missing.sort();
    missing.dedup();
    let rules = card
        .rules
        .iter()
        .map(|rule| {
            let mut text = rule.text.clone();
            for (name, shown) in &printed {
                text = text.replace(&format!("{{{name}}}"), shown);
            }
            text
        })
        .collect();
    Resolved { values, missing, rules }
}
