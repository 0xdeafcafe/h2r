//! The citation catalogue, `content/reference/sources.md`: public
//! Bungie-era material a card's `published` evidence may cite, as Markdown
//! tables under `##` sections. Each table row is one source; this reads
//! them and finds the ones a query names (`reference.sources`).

use std::collections::BTreeMap;

use serde::Serialize;

/// One row of the catalogue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceRow {
    /// The row's first cell: `H2-1`, or an artist's name.
    pub id: String,
    /// The `##` section the row is under.
    pub section: String,
    /// The section holds retro notes: recollections written after the
    /// Bungie era, a hint to check against the game, not evidence.
    pub retro: bool,
    /// 1-based line in the file.
    pub line: usize,
    /// Column header to cell, as written.
    pub fields: BTreeMap<String, String>,
}

fn cells(line: &str) -> Option<Vec<String>> {
    let t = line.trim();
    let t = t.strip_prefix('|')?;
    let t = t.strip_suffix('|').unwrap_or(t);
    Some(t.split('|').map(|c| c.trim().to_owned()).collect())
}

fn is_rule(cells: &[String]) -> bool {
    !cells.is_empty() && cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
}

/// Every table row of `md`.
pub fn parse(md: &str) -> Vec<SourceRow> {
    let mut out = Vec::new();
    let mut section = String::new();
    let mut header: Option<Vec<String>> = None;
    let mut pending: Option<Vec<String>> = None;
    for (i, line) in md.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            section = h.trim().to_owned();
            header = None;
            pending = None;
            continue;
        }
        let Some(row) = cells(line) else {
            header = None;
            pending = None;
            continue;
        };
        if header.is_none() {
            if is_rule(&row) {
                header = pending.take();
            } else {
                pending = Some(row);
            }
            continue;
        }
        let names = header.as_ref().expect("checked above");
        let fields: BTreeMap<String, String> = names.iter().cloned().zip(row.iter().cloned()).collect();
        out.push(SourceRow {
            id: row.first().cloned().unwrap_or_default(),
            retro: section.to_ascii_lowercase().starts_with("retro"),
            section: section.clone(),
            line: i + 1,
            fields,
        });
    }
    out
}

/// The rows every word of `query` appears in (any case), in file order:
/// in a cell, the section or the id. An empty query is every row.
pub fn search(md: &str, query: &str) -> Vec<SourceRow> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    parse(md)
        .into_iter()
        .filter(|r| {
            let hay = format!("{} {} {}", r.section, r.id, r.fields.values().cloned().collect::<Vec<_>>().join(" ")).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}
