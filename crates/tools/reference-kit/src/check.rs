//! The checks of `reference.check` (docs/apps/studio/visual-bible.md,
//! "Rules and limits"): `source`, `measured`, `rules`, `bindings`,
//! `evidence`, `repo`, `names`, `stale`. Each reads a card, and what it
//! needs of this machine through a [`Context`]; a fact the machine cannot
//! give (no disc here) is left out of the verdict and named in
//! [`Report::skipped`], never guessed.

use std::path::Path;

use serde::Serialize;

use crate::card::{Card, Evidence, Receipt, Row, Source};
use crate::index::Loaded;

/// Every check's name, in the order the page lists them.
pub const CHECKS: [&str; 8] = [
    "source", "measured", "rules", "bindings", "evidence", "repo", "names", "stale",
];

/// One finding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// The card's id (a path for a file that is no card).
    pub card: String,
    pub check: &'static str,
    pub text: String,
}

/// What a run found, and what it could not check here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub problems: Vec<Problem>,
    pub skipped: Vec<Problem>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// What resolves on this machine. `None` is "cannot tell here" (the card's
/// map is not open, there is no disc): the check skips it.
pub trait Resolver {
    /// Whether `name` is a starter material of `content/blockout/materials.yaml`.
    fn starter(&self, name: &str) -> bool;
    /// Whether the shader tag `path` exists on `map`.
    fn shad(&self, map: &str, path: &str) -> Option<bool>;
    /// Whether the tag `<group>:<path>` exists on `map`.
    fn tag(&self, map: &str, tag: &str) -> Option<bool>;
}

/// A resolver with no disc: the starter names it was given and nothing else.
pub struct StarterOnly<'a>(pub &'a [String]);

impl Resolver for StarterOnly<'_> {
    fn starter(&self, name: &str) -> bool {
        self.0.iter().any(|s| s == name)
    }
    fn shad(&self, _: &str, _: &str) -> Option<bool> {
        None
    }
    fn tag(&self, _: &str, _: &str) -> Option<bool> {
        None
    }
}

/// What a card is checked against on this machine.
pub struct Context<'a> {
    pub resolver: &'a dyn Resolver,
    /// The card's `measures.json` rows, when the file is here.
    pub measures: Option<&'a [Row]>,
    /// The card's `receipt.json`, when the file is here.
    pub receipt: Option<&'a Receipt>,
    /// This machine's disc digest, when a disc is installed.
    pub disc: Option<&'a str>,
    /// This machine's renderer revision.
    pub renderer: Option<&'a str>,
}

/// The longest rule and `feels`, in characters.
pub const LINE_MAX: usize = 130;
/// Rules a card holds, fewest and most.
pub const RULES: std::ops::RangeInclusive<usize> = 3..=6;

/// Methods that sample pixels of a picture, as opposed to reading tags.
const PIXEL_METHODS: [&str; 2] = ["reference.sample", "pixels"];

/// Retail level names (stems without the number) that an id or a value key
/// must not carry. Common words that are also levels (terminal, foundation,
/// relic) are left out: a card is named by role, and these would refuse a
/// role.
const LEVELS: &[&str] = &[
    "spacestation", "oldmombasa", "newmombasa", "gasgiant", "floodzone", "deltaapproach",
    "deltatowers", "sentinelwalls", "highcharity", "forerunnership", "deltacliffs",
    "deltacontrol", "ivorytower", "burialmounds", "beavercreek", "lockout", "ascension",
    "midship", "colossus", "headlong", "waterworks", "zanzibar", "coagulation", "backwash",
    "warlock", "elongation", "tombstone", "gemini", "lockdown", "cairostation", "outskirts",
    "metropolis", "regret", "gravemind", "uprising",
];

pub fn check_card(card: &Card, ctx: &Context) -> Report {
    let mut r = Report::default();
    source(card, &mut r);
    measured(card, ctx, &mut r);
    rules(card, &mut r);
    bindings(card, ctx, &mut r);
    evidence(card, ctx, &mut r);
    repo_numbers(card, &mut r);
    names(card, &mut r);
    stale(card, ctx, &mut r);
    r
}

fn push(r: &mut Report, card: &Card, check: &'static str, text: String) {
    r.problems.push(Problem { card: card.id.clone(), check, text });
}

fn skip(r: &mut Report, card: &Card, check: &'static str, text: String) {
    r.skipped.push(Problem { card: card.id.clone(), check, text });
}

/// `source`: every value says how it is known; an `authored` one holds its
/// number, a `measured` or `estimated` one a key.
fn source(card: &Card, r: &mut Report) {
    for (k, v) in &card.values {
        match v.source {
            None => push(r, card, "source", format!("value {k}: no source (measured, estimated or authored)")),
            Some(Source::Authored) => {
                if v.key.is_some() {
                    push(r, card, "source", format!("value {k}: authored holds a value, not a key"));
                }
                if v.value.is_none() {
                    push(r, card, "source", format!("value {k}: authored holds no value"));
                }
            }
            Some(Source::Measured | Source::Estimated) => {
                if v.key.is_none() {
                    push(r, card, "source", format!("value {k}: holds no key into measures.json"));
                }
            }
        }
    }
}

/// `measured`: a row is `measured` only from a tag, or a capture that is
/// orthographic or neutral-lit with its scale recorded.
fn measured(card: &Card, ctx: &Context, r: &mut Report) {
    let Some(rows) = ctx.measures else { return };
    for row in rows {
        if let Some(text) = measured_problem(card, row) {
            push(r, card, "measured", text);
        }
    }
}

/// Why `row` may not say `measured` for `card`, or `None` when it may: a
/// pixel sample (`reference.sample`, `pixels`) is `measured` only from a
/// capture of the card that is orthographic or on the neutral rig.
pub fn measured_problem(card: &Card, row: &Row) -> Option<String> {
    if row.source != Source::Measured || !PIXEL_METHODS.contains(&row.method.as_str()) {
        return None;
    }
    let Some(id) = row.capture.as_deref() else {
        return Some(format!("row {}: a pixel sample names no capture, so it is estimated", row.key));
    };
    let Some(cap) = card.capture(id) else {
        return Some(format!("row {}: capture {id} is not in the card", row.key));
    };
    let ortho = cap.params.get("projection").and_then(|v| v.as_str()) == Some("ortho");
    let neutral = cap.params.get("rig").and_then(|v| v.as_str()) == Some("neutral");
    (!(ortho || neutral)).then(|| {
        format!("row {}: sampled from capture {id}, which is perspective or game-lit; it is estimated", row.key)
    })
}

/// Whether `text` holds a coordinate: a bracketed list of two or more
/// numbers, or `x=`, `y:` or `z=` followed by a number.
pub fn has_coordinates(text: &str) -> bool {
    let b = text.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if matches!(c, b'(' | b'[')
            && let Some(len) = text[i + 1..].find([')', ']'])
        {
            let inner = &text[i + 1..i + 1 + len];
            let parts: Vec<&str> = inner.split(',').collect();
            if parts.len() >= 2 && parts.iter().all(|p| p.trim().parse::<f64>().is_ok()) {
                return true;
            }
        }
        if matches!(c, b'x' | b'y' | b'z' | b'X' | b'Y' | b'Z')
            && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
        {
            let rest = text[i + 1..].trim_start();
            if let Some(after) = rest.strip_prefix(['=', ':']) {
                let after = after.trim_start().trim_start_matches('-');
                if after.starts_with(|d: char| d.is_ascii_digit()) {
                    return true;
                }
            }
        }
    }
    false
}

/// `rules`: three to six, one line each, a number in each, no coordinates,
/// every `uses` key a value of the card.
fn rules(card: &Card, r: &mut Report) {
    if !RULES.contains(&card.rules.len()) {
        push(
            r,
            card,
            "rules",
            format!("{} rules (3 to 6)", card.rules.len()),
        );
    }
    if card.feels.chars().count() > LINE_MAX {
        push(r, card, "rules", format!("feels is over {LINE_MAX} characters"));
    }
    for (i, rule) in card.rules.iter().enumerate() {
        let n = i + 1;
        if rule.text.chars().count() > LINE_MAX {
            push(r, card, "rules", format!("rule {n}: over {LINE_MAX} characters"));
        }
        if rule.text.contains('\n') {
            push(r, card, "rules", format!("rule {n}: more than one line"));
        }
        if !rule.text.contains(|c: char| c.is_ascii_digit() || c == '{') {
            push(r, card, "rules", format!("rule {n}: no number and no {{value}}"));
        }
        if has_coordinates(&rule.text) {
            push(r, card, "rules", format!("rule {n}: holds coordinates (write shares and relations)"));
        }
        for key in &rule.uses {
            if !card.values.contains_key(key) {
                push(r, card, "rules", format!("rule {n}: uses {key}, which is not a value of the card"));
            }
        }
        for name in placeholders(&rule.text) {
            if !card.values.contains_key(name) {
                push(r, card, "rules", format!("rule {n}: {{{name}}} is not a value of the card"));
            }
        }
    }
}

/// The `{name}`s of `text`.
pub fn placeholders(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        out.push(&rest[open + 1..open + close]);
        rest = &rest[open + close + 1..];
    }
    out
}

/// `bindings`: a material id of the starter set, `dev`, or a `shad:` tag
/// that resolves on the card's map.
fn bindings(card: &Card, ctx: &Context, r: &mut Report) {
    for (role, id) in &card.bindings {
        if id == "dev" {
            continue;
        }
        if let Some(name) = id.strip_prefix("starter/") {
            if !ctx.resolver.starter(name) {
                push(r, card, "bindings", format!("{role}: {id} is not in content/blockout/materials.yaml"));
            }
        } else if let Some(path) = id.strip_prefix("shad:") {
            let Some(map) = card.map() else {
                push(r, card, "bindings", format!("{role}: {id} needs a local evidence entry naming the map it resolves on"));
                continue;
            };
            match ctx.resolver.shad(map, path) {
                Some(true) => {}
                Some(false) => push(r, card, "bindings", format!("{role}: {id} is not on {map}")),
                None => skip(r, card, "bindings", format!("{role}: {id} not resolved here ({map} is not readable)")),
            }
        } else {
            push(r, card, "bindings", format!("{role}: {id} is neither starter/<name>, shad:<tag path> nor dev"));
        }
    }
}

/// `evidence`: a `published` entry cites its source; a `local` entry's tags
/// resolve.
fn evidence(card: &Card, ctx: &Context, r: &mut Report) {
    if card.evidence.is_empty() {
        push(r, card, "evidence", "no evidence".into());
    }
    for (i, e) in card.evidence.iter().enumerate() {
        let n = i + 1;
        match e {
            Evidence::Published { title, author, url, section, observation } => {
                for (name, v) in [("title", title), ("author", author), ("url", url), ("section", section), ("observation", observation)] {
                    if v.trim().is_empty() {
                        push(r, card, "evidence", format!("evidence {n}: published, no {name}"));
                    }
                }
                if !url.is_empty() && !url.starts_with("http") {
                    push(r, card, "evidence", format!("evidence {n}: url is not a web address"));
                }
            }
            Evidence::Local { map, tags, .. } => {
                if map.is_empty() {
                    push(r, card, "evidence", format!("evidence {n}: local, no map"));
                }
                if tags.is_empty() {
                    push(r, card, "evidence", format!("evidence {n}: local, no tags"));
                }
                for t in tags {
                    if let Some(name) = t.strip_prefix("starter/") {
                        if !ctx.resolver.starter(name) {
                            push(r, card, "evidence", format!("evidence {n}: {t} is not a starter material"));
                        }
                    } else if !t.contains(':') {
                        push(r, card, "evidence", format!("evidence {n}: {t} is neither starter/<name> nor <group>:<path>"));
                    } else if !map.is_empty() {
                        match ctx.resolver.tag(map, t) {
                            Some(true) => {}
                            Some(false) => push(r, card, "evidence", format!("evidence {n}: {t} does not resolve on {map}")),
                            None => skip(r, card, "evidence", format!("evidence {n}: {t} not resolved here ({map} is not readable)")),
                        }
                    }
                }
            }
        }
    }
}

/// `repo`, the card's half: a `measured` or `estimated` value holds a key,
/// never the number the disc gave.
fn repo_numbers(card: &Card, r: &mut Report) {
    for (k, v) in &card.values {
        if matches!(v.source, Some(Source::Measured | Source::Estimated)) && v.value.is_some() {
            push(r, card, "repo", format!("value {k}: a {} value holds a number; keep the number in measures.json", v.source.map_or("", Source::id)));
        }
    }
}

/// Whether `name` (an id or a value key) names a retail level.
pub fn names_a_level(name: &str) -> bool {
    let squashed: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    // A stem as the disc names it: 08a_deltacliffs.
    let stem = name.split(['-', '_', '.']).any(|t| {
        let b = t.as_bytes();
        b.len() == 3 && b[0].is_ascii_digit() && b[1].is_ascii_digit() && b[2].is_ascii_lowercase()
    });
    stem || LEVELS.iter().any(|l| squashed.contains(l))
}

/// `names`: an id is a slug named by role; no id or key names a level.
fn names(card: &Card, r: &mut Report) {
    let slug = |s: &str, extra: &[char]| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || extra.contains(&c))
    };
    if !slug(&card.id, &[]) {
        push(r, card, "names", format!("id {:?} is not a lower-case slug", card.id));
    }
    if names_a_level(&card.id) {
        push(r, card, "names", format!("id {} names a retail level; name it for its role", card.id));
    }
    for k in card.values.keys() {
        if !slug(k, &['_', '.']) {
            push(r, card, "names", format!("value key {k:?} is not lower-case words with _ or ."));
        }
        if names_a_level(k) {
            push(r, card, "names", format!("value key {k} names a retail level; name it for its role"));
        }
    }
}

/// `stale`: a receipt made on another disc or renderer.
fn stale(card: &Card, ctx: &Context, r: &mut Report) {
    let Some(receipt) = ctx.receipt else { return };
    if let Some(disc) = ctx.disc
        && receipt.disc != disc
    {
        push(r, card, "stale", format!("captured on disc {}, this machine's is {disc}", short(&receipt.disc)));
    }
    if let Some(now) = ctx.renderer {
        if receipt.renderer != now {
            push(r, card, "stale", format!("captured with renderer {}, this machine's is {now}", receipt.renderer));
        }
        for c in receipt.captures.iter().filter(|c| c.renderer != now) {
            push(r, card, "stale", format!("capture {} was made with renderer {}", c.id, c.renderer));
        }
    }
}

fn short(digest: &str) -> &str {
    digest.get(..12).unwrap_or(digest)
}

/// The set-level half of `names` and `repo`: an id is its file's stem and
/// is unique; no PNG, `measures.json` or `receipt.json` lies under the
/// cards' directory, which is inside a checkout.
pub fn check_set(loaded: &Loaded, dir: &Path) -> Report {
    let mut r = Report::default();
    let mut seen: Vec<&str> = Vec::new();
    for c in &loaded.cards {
        let stem = c.path.rsplit('/').next().and_then(|f| f.strip_suffix(".card.json")).unwrap_or("");
        if c.card.id != stem {
            r.problems.push(Problem {
                card: c.card.id.clone(),
                check: "names",
                text: format!("id {} is not its file's stem {stem}", c.card.id),
            });
        }
        if seen.contains(&c.card.id.as_str()) {
            r.problems.push(Problem {
                card: c.card.id.clone(),
                check: "names",
                text: format!("id {} is used by more than one card", c.card.id),
            });
        }
        seen.push(&c.card.id);
    }
    for e in &loaded.errors {
        r.problems.push(Problem { card: e.path.clone(), check: "evidence", text: format!("does not read as a card: {}", e.error) });
    }
    walk(dir, dir, &mut r);
    r
}

fn walk(root: &Path, at: &Path, r: &mut Report) {
    let Ok(read) = std::fs::read_dir(at) else { return };
    let mut entries: Vec<_> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(root, &p, r);
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let banned = name.ends_with(".png") || name == "measures.json" || name == "receipt.json";
        if banned {
            let rel = p.strip_prefix(root).unwrap_or(&p).display().to_string();
            r.problems.push(Problem {
                card: rel,
                check: "repo",
                text: "retail pictures and measured numbers stay under <data>/reference, outside the checkout".into(),
            });
        }
    }
}
