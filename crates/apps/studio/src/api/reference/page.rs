//! What the card page draws (docs/apps/studio/visual-bible.md, "Review and
//! approval"; `ui/reference.rs`): one card joined with this machine's
//! measures and captures, read the way `reference.read` reads it. The
//! pictures stay under `<data>/reference/<disc digest>/<id>/captures/`;
//! nothing here copies one.

use std::path::{Path, PathBuf};

use reference_kit::Card;
use reference_kit::index::load;
use reference_kit::join::{Resolved, join, show};

use super::{disc_digest, local};
use crate::App;

/// One value of the card, as the page prints it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ValueRow {
    pub name: String,
    /// The number with its unit; `~` first for an estimate, the key in
    /// angle brackets when the measure is not on this machine.
    pub shown: String,
    /// `measured`, `estimated` or `authored`.
    pub source: &'static str,
    pub absent: bool,
}

/// A capture the card's recipes name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CaptureFile {
    pub id: String,
    /// The PNG, when it is on this machine.
    pub png: Option<PathBuf>,
}

/// One card, resolved against this machine.
#[derive(Clone, Debug)]
pub(crate) struct Page {
    pub card: Card,
    pub resolved: Resolved,
    pub values: Vec<ValueRow>,
    pub captures: Vec<CaptureFile>,
    pub stale: bool,
    pub disc: Option<String>,
}

/// The value rows of a resolved card: each row prints its number as a rule
/// does, an estimate with `~`.
pub(crate) fn value_rows(resolved: &Resolved) -> Vec<ValueRow> {
    resolved
        .values
        .iter()
        .map(|(name, v)| {
            let source = v.source.unwrap_or("authored");
            let unit = v.unit.clone().unwrap_or_default();
            let (shown, absent) = match &v.value {
                Some(j) => (format!("{}{}", if source == "estimated" { "~" } else { "" }, show(j, &unit)), false),
                None => (format!("<{}>", v.key.as_deref().unwrap_or(name)), true),
            };
            ValueRow { name: name.clone(), shown, source, absent }
        })
        .collect()
}

pub(crate) fn page(app: &App, dir: &Path, id: &str) -> Result<Page, String> {
    let loaded = load(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lc = loaded.card(id).ok_or_else(|| format!("no card {id:?} (reference.list has them)"))?;
    let card = lc.card.clone();
    let disc = disc_digest(app);
    let here = local(app, disc.as_deref(), &card.id).map_err(|e| e.message)?;
    let resolved = join(&card, here.rows.as_deref());
    let captures = card
        .captures
        .iter()
        .map(|c| {
            let png = here
                .dir
                .as_ref()
                .map(|d| d.join("captures").join(format!("{}.png", c.id)))
                .filter(|p| p.is_file());
            CaptureFile { id: c.id.clone(), png }
        })
        .collect();
    let stale = here.stale(&card, disc.as_deref());
    Ok(Page { values: value_rows(&resolved), resolved, card, captures, stale, disc })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_kit::card::Row;

    #[test]
    fn estimates_print_with_a_tilde_and_absent_measures_name_their_key() {
        let card = Card::parse(
            r##"{"id":"a","kind":"material","faction":"human","state":"draft","values":{
                "ground":{"source":"measured","key":"swatch.mean","unit":"srgb"},
                "share":{"source":"estimated","key":"ctx.share","unit":"share"},
                "gone":{"source":"measured","key":"nope","unit":"wu"},
                "width":{"source":"authored","value":1.6,"unit":"wu"}}}"##,
        )
        .unwrap();
        let rows: Vec<Row> = serde_json::from_str(
            r##"[{"key":"swatch.mean","value":"#808080","unit":"srgb","source":"measured","method":"m"},
                 {"key":"ctx.share","value":0.25,"unit":"share","source":"estimated","method":"m"}]"##,
        )
        .unwrap();
        let rows = value_rows(&join(&card, Some(&rows)));
        let by = |n: &str| rows.iter().find(|r| r.name == n).unwrap();
        assert_eq!(by("ground").shown, "#808080");
        assert_eq!(by("share").shown, "~25 %");
        assert!(by("gone").absent && by("gone").shown == "<nope>");
        assert_eq!((by("width").shown.as_str(), by("width").source), ("1.6 wu", "authored"));
    }
}
