//! A brief: the text and ids a generator receives, cut from approved cards
//! (docs/apps/studio/visual-bible.md, "Assembling a brief").
//!
//! The rules: at most [`CARDS_MAX`] cards; [`BUDGET_MAX`] characters of
//! text (each card's `feels`, rules and `avoid`); `approved` cards only,
//! `proposed` ones too with `allow_proposed` (each marked so in the text);
//! ordered `space`, `assembly`, `material`, `palette`, and within a kind
//! the most `use` matches first; measured numbers joined in, an estimate
//! with `~`; the index revision pinned. A brief never holds a retail
//! picture, a path under `<data>/reference` or a tag's bytes: it carries
//! words, numbers and material ids, and [`leak`] refuses any card whose
//! text would carry a path, a picture or a digest.
//!
//! A cut is a function of the card files and the rows handed in: the same
//! inputs give the same bytes ([`Brief::to_json`]), and `sha256` is taken
//! over those bytes with `sha256` empty.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use crate::card::{Card, Faction, Kind, Row, State};
use crate::index::Loaded;
use crate::join::join;

/// Cards a brief holds, at most.
pub const CARDS_MAX: usize = 4;
/// Characters of text a brief holds, at most.
pub const BUDGET_MAX: usize = 1600;

/// What the brief is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum For {
    Plan,
    Image,
    Material,
    Model,
}

impl For {
    pub const ALL: [For; 4] = [For::Plan, For::Image, For::Material, For::Model];

    pub const fn id(self) -> &'static str {
        match self {
            For::Plan => "plan",
            For::Image => "image",
            For::Material => "material",
            For::Model => "model",
        }
    }

    pub fn parse(s: &str) -> Option<For> {
        For::ALL.into_iter().find(|f| f.id() == s)
    }

    /// The card kinds a brief of this kind takes ("For AI asset tools").
    pub fn kinds(self) -> &'static [Kind] {
        match self {
            For::Plan => &[Kind::Space, Kind::Assembly, Kind::Material, Kind::Palette],
            For::Material | For::Image => &[Kind::Material, Kind::Palette],
            For::Model => &[Kind::Assembly, Kind::Material, Kind::Palette],
        }
    }

    /// Whether the brief carries the cards' material bindings.
    fn binds(self) -> bool {
        !matches!(self, For::Image)
    }
}

/// A brief's request.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub for_: For,
    /// The cards by id; `None` retrieves them by `uses` and `faction`.
    pub cards: Option<Vec<String>>,
    /// Plan tips the cards are retrieved and ordered by.
    pub uses: Vec<String>,
    pub faction: Option<Faction>,
    /// Characters of text, 1 to [`BUDGET_MAX`].
    pub budget: usize,
    pub allow_proposed: bool,
    /// Encyclopedia articles whose `## Look` rules follow the cards.
    pub articles: Vec<Look>,
}

/// An encyclopedia article asked for a brief: its `## Look` rules as the
/// text a brief carries, or why there are none (no such article, no Look
/// section).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub slug: String,
    pub text: Result<String, String>,
}

impl Ask {
    pub fn new(for_: For) -> Ask {
        Ask { for_, cards: None, uses: Vec::new(), faction: None, budget: BUDGET_MAX, allow_proposed: false, articles: Vec::new() }
    }
}

/// A card left out, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dropped {
    pub id: String,
    pub why: String,
}

/// A cut brief: what `reference.brief` answers and a frozen
/// `<name>.brief.json` holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    #[serde(rename = "for")]
    pub for_: For,
    /// The index revision of the cards it was cut from.
    pub index_revision: String,
    pub allow_proposed: bool,
    pub budget: usize,
    /// The cards in it, in order.
    pub cards: Vec<String>,
    /// Those of them still `proposed`.
    pub proposed: Vec<String>,
    /// The encyclopedia articles whose `## Look` rules are in the text, in
    /// order, after the cards.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub articles: Vec<String>,
    /// The prompt's first part: each card's feels, rules and avoid.
    pub text: String,
    /// Card to role to material id (`starter/<name>`, `shad:<path>`); none
    /// for an image.
    pub bindings: BTreeMap<String, BTreeMap<String, String>>,
    /// Card to generator knob to value, for a plan.
    pub params: BTreeMap<String, BTreeMap<String, Json>>,
    pub dropped: Vec<Dropped>,
    /// SHA-256 of [`Brief::to_json`] with this field empty.
    pub sha256: String,
}

/// The digest and revision a generated asset's provenance records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub sha256: String,
    pub index_revision: String,
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Brief {
    /// The brief's text: pretty JSON and a newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("a brief is plain data");
        text.push('\n');
        text
    }

    /// The digest `sha256` should hold.
    pub fn digest(&self) -> String {
        let mut bare = self.clone();
        bare.sha256.clear();
        hex(bare.to_json().as_bytes())
    }

    /// A brief from its file's text, refused when its digest does not match.
    pub fn parse(text: &str) -> Result<Brief, String> {
        let b: Brief = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let want = b.digest();
        if b.sha256 != want {
            return Err(format!("sha256 {} does not match its content ({want})", b.sha256));
        }
        Ok(b)
    }

    pub fn stamp(&self) -> Stamp {
        Stamp { sha256: self.sha256.clone(), index_revision: self.index_revision.clone() }
    }
}

/// What in `s` a brief must never carry: a picture's file name, a path
/// (absolute, home-relative, or under a `reference` data directory) or a
/// 64-digit digest (a disc digest, a capture's SHA-256). `None` when clean.
pub fn leak(s: &str) -> Option<&'static str> {
    let lower = s.to_ascii_lowercase();
    if [".png", ".jpg", ".jpeg", ".dds", ".tga", ".bmp"].iter().any(|x| lower.contains(x)) {
        return Some("a picture's file name");
    }
    if lower.contains("/reference/") || lower.contains("\\reference\\") || lower.contains("measures.json") || lower.contains("receipt.json") {
        return Some("a path under the reference data");
    }
    let pathy = lower.split_whitespace().any(|w| {
        let w = w.trim_start_matches(['(', '"', '\'', '`']);
        w.starts_with('/') && w[1..].contains('/') || w.starts_with("~/") || w.get(1..3) == Some(":\\")
    });
    if pathy {
        return Some("a file path");
    }
    let mut run = 0;
    for b in lower.bytes() {
        run = if b.is_ascii_hexdigit() { run + 1 } else { 0 };
        if run >= 64 {
            return Some("a digest");
        }
    }
    None
}

const fn rank(kind: Kind) -> u8 {
    match kind {
        Kind::Space => 0,
        Kind::Assembly => 1,
        Kind::Material => 2,
        Kind::Palette => 3,
        Kind::Application => 4,
    }
}

fn matches(card: &Card, uses: &[String]) -> usize {
    card.applies_to.uses.iter().filter(|u| uses.contains(u)).count()
}

/// One card's part of the text.
fn block(card: &Card, rules: &[String], proposed: bool) -> String {
    let title = if card.title.is_empty() { card.id.as_str() } else { card.title.as_str() };
    let state = if proposed { ", proposed" } else { "" };
    let mut out = format!("{title} ({}, {}{state}): {}", card.kind.id(), card.faction.id(), card.feels.trim());
    for r in rules {
        out.push_str("\n- ");
        out.push_str(r.trim());
    }
    if !card.avoid.is_empty() {
        out.push_str("\nAvoid: ");
        out.push_str(&card.avoid.join("; "));
    }
    out
}

/// Cuts a brief from `loaded`. `rows` answers a card's `measures.json`
/// rows on this machine (`None` when the file is not here).
pub fn cut(loaded: &Loaded, rows: &dyn Fn(&str) -> Option<Vec<Row>>, ask: &Ask) -> Brief {
    let mut dropped = Vec::new();
    let refuse = |dropped: &mut Vec<Dropped>, id: &str, why: String| dropped.push(Dropped { id: id.to_owned(), why });
    let kinds = ask.for_.kinds();

    // Retrieve.
    let mut picked: Vec<&Card> = Vec::new();
    match &ask.cards {
        Some(ids) => {
            for id in ids {
                if picked.iter().any(|c| &c.id == id) || dropped.iter().any(|d: &Dropped| &d.id == id) {
                    continue;
                }
                match loaded.card(id) {
                    None => refuse(&mut dropped, id, "no such card".into()),
                    Some(lc) if !kinds.contains(&lc.card.kind) => refuse(
                        &mut dropped,
                        id,
                        format!("a card of kind {} is not briefed for {}", lc.card.kind.id(), ask.for_.id()),
                    ),
                    Some(lc) => picked.push(&lc.card),
                }
            }
        }
        None => {
            let all = loaded
                .cards
                .iter()
                .map(|lc| &lc.card)
                .filter(|c| kinds.contains(&c.kind))
                .filter(|c| ask.faction.is_none_or(|f| c.faction == f));
            if ask.uses.is_empty() {
                picked.extend(all);
            } else {
                let all: Vec<&Card> = all.collect();
                let factions: Vec<Faction> =
                    all.iter().filter(|c| matches(c, &ask.uses) > 0).map(|c| c.faction).collect();
                picked.extend(all.into_iter().filter(|c| {
                    matches(c, &ask.uses) > 0
                        || (c.applies_to.uses.is_empty()
                            && matches!(c.kind, Kind::Palette | Kind::Material)
                            && (ask.faction.is_some() || factions.contains(&c.faction)))
                }));
            }
        }
    }

    // Filter by state, then by what this machine has measured.
    let mut ready: Vec<(&Card, Vec<String>, BTreeMap<String, Json>)> = Vec::new();
    for card in picked {
        match card.state {
            State::Approved => {}
            State::Proposed if ask.allow_proposed => {}
            State::Proposed => {
                refuse(&mut dropped, &card.id, "proposed: only the owner approves it; allow_proposed briefs it anyway".into());
                continue;
            }
            s => {
                refuse(&mut dropped, &card.id, format!("state {} is not briefed", s.id()));
                continue;
            }
        }
        let r = rows(&card.id);
        let resolved = join(card, r.as_deref());
        if !resolved.missing.is_empty() {
            refuse(&mut dropped, &card.id, format!("not measured on this machine: {}", resolved.missing.join(", ")));
            continue;
        }
        let mut params = BTreeMap::new();
        for (knob, key) in &card.params {
            if let Some(v) = resolved.values.get(key).and_then(|v| v.value.clone()) {
                params.insert(knob.clone(), v);
            }
        }
        ready.push((card, resolved.rules, params));
    }

    // Order: kind, then use matches, then id.
    ready.sort_by(|a, b| {
        rank(a.0.kind)
            .cmp(&rank(b.0.kind))
            .then(matches(b.0, &ask.uses).cmp(&matches(a.0, &ask.uses)))
            .then(a.0.id.cmp(&b.0.id))
    });

    // Trim to the cards and the budget.
    let budget = ask.budget.clamp(1, BUDGET_MAX);
    let mut text = String::new();
    let mut brief = Brief {
        for_: ask.for_,
        index_revision: loaded.revision(),
        allow_proposed: ask.allow_proposed,
        budget,
        cards: Vec::new(),
        proposed: Vec::new(),
        articles: Vec::new(),
        text: String::new(),
        bindings: BTreeMap::new(),
        params: BTreeMap::new(),
        dropped: Vec::new(),
        sha256: String::new(),
    };
    for (card, rules, params) in ready {
        if brief.cards.len() == CARDS_MAX {
            refuse(&mut dropped, &card.id, format!("over {CARDS_MAX} cards"));
            continue;
        }
        let proposed = card.state == State::Proposed;
        let part = block(card, &rules, proposed);
        let carried = std::iter::once(part.as_str()).chain(card.bindings.values().map(String::as_str));
        if let Some(what) = carried.into_iter().find_map(leak) {
            refuse(&mut dropped, &card.id, format!("would carry {what}"));
            continue;
        }
        let sep = if text.is_empty() { 0 } else { 2 };
        let need = text.chars().count() + sep + part.chars().count();
        if need > budget {
            refuse(&mut dropped, &card.id, format!("over the budget: {need} of {budget} characters"));
            continue;
        }
        if sep > 0 {
            text.push_str("\n\n");
        }
        text.push_str(&part);
        brief.cards.push(card.id.clone());
        if proposed {
            brief.proposed.push(card.id.clone());
        }
        if ask.for_.binds() && !card.bindings.is_empty() {
            brief.bindings.insert(card.id.clone(), card.bindings.clone());
        }
        if ask.for_ == For::Plan && !params.is_empty() {
            brief.params.insert(card.id.clone(), params);
        }
    }
    for look in &ask.articles {
        let id = format!("article:{}", look.slug);
        if brief.articles.contains(&look.slug) || dropped.iter().any(|d| d.id == id) {
            continue;
        }
        let part = match &look.text {
            Ok(t) => t,
            Err(why) => {
                refuse(&mut dropped, &id, why.clone());
                continue;
            }
        };
        if let Some(what) = leak(part) {
            refuse(&mut dropped, &id, format!("would carry {what}"));
            continue;
        }
        let sep = if text.is_empty() { 0 } else { 2 };
        let need = text.chars().count() + sep + part.chars().count();
        if need > budget {
            refuse(&mut dropped, &id, format!("over the budget: {need} of {budget} characters"));
            continue;
        }
        if sep > 0 {
            text.push_str("\n\n");
        }
        text.push_str(part);
        brief.articles.push(look.slug.clone());
    }
    brief.text = text;
    brief.dropped = dropped;
    brief.sha256 = brief.digest();
    brief
}
