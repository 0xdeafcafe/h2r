//! The one audited door into `measures.json` (docs/apps/studio/visual-bible.md,
//! `reference.measure`): a row is written only for a key the card names,
//! with the source the card gives it, a unit of the page's table and, for a
//! `measured` pixel sample, a capture that may be measured.

use crate::card::{Card, Row, Source};
use crate::check::measured_problem;

/// The units a row may carry ("The card", the `unit` table).
pub const UNITS: [&str; 6] = ["wu", "share", "srgb", "deg", "count", "texels_per_wu"];

/// `rows` with `row` put in (a row of the same key replaced), sorted by
/// key; or why the row is refused. The card is not changed.
pub fn put(card: &Card, rows: &[Row], row: Row) -> Result<Vec<Row>, String> {
    if row.source == Source::Authored {
        return Err("source: an authored value lives in the card, not in measures.json".into());
    }
    let Some((name, value)) = card.values.iter().find(|(_, v)| v.key.as_deref() == Some(row.key.as_str())) else {
        let keys: Vec<&str> = card.values.values().filter_map(|v| v.key.as_deref()).collect();
        return Err(format!("key: the card names no value with key {:?} (keys: {})", row.key, keys.join(", ")));
    };
    if value.source != Some(row.source) {
        return Err(format!(
            "source: value {name} is {}, not {}",
            value.source.map_or("without a source", Source::id),
            row.source.id()
        ));
    }
    if !UNITS.contains(&row.unit.as_str()) {
        return Err(format!("unit: {}, not {:?}", UNITS.join(", "), row.unit));
    }
    if let Some(unit) = value.unit.as_deref()
        && unit != row.unit
    {
        return Err(format!("unit: value {name} is in {unit}, not {}", row.unit));
    }
    if row.method.trim().is_empty() {
        return Err("method: name the method the number came from".into());
    }
    if let Some(id) = row.capture.as_deref()
        && card.capture(id).is_none()
    {
        return Err(format!("capture: the card has no capture {id:?}"));
    }
    let number = row.value.is_number() || (row.unit == "srgb" && row.value.as_str().is_some_and(is_hex));
    if !number {
        return Err(format!("value: a number (or #rrggbb in srgb), not {}", row.value));
    }
    if let Some(why) = measured_problem(card, &row) {
        return Err(why);
    }
    let mut out: Vec<Row> = rows.iter().filter(|r| r.key != row.key).cloned().collect();
    out.push(row);
    out.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(out)
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// The text `measures.json` holds.
pub fn to_json(rows: &[Row]) -> String {
    let mut text = serde_json::to_string_pretty(rows).expect("rows are plain data");
    text.push('\n');
    text
}
