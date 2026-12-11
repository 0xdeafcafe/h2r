//! What the Halo 3 import says of conversion losses (docs/games/h3/import.md,
//! "Losses"). A loss is a thing a conversion leaves out or changes and
//! names: a shader's detail map drawn with the base map alone, a start
//! placed without its grenades. It is not an error, and a retail import
//! has thousands, so the console gets a summary ([`summary`]): one line per
//! kind with its count and up to [`EXAMPLES`] example tags. The full list,
//! tag by tag, is `<store>/halo3/losses.txt` ([`merge_file`]: one `== level ==`
//! section per level; a run replaces the sections of the levels it
//! imported). `h2 import halo3 --verbose` prints the full list as well.
//!
//! A loss every shader has by construction ([`is_structural`]: its camera
//! atmosphere follows the camera's cluster, which a stored shader cannot) is
//! said once as a note and left out of the counts.
use std::collections::{BTreeMap, BTreeSet};

/// Most example tags shown for a kind.
pub const EXAMPLES: usize = 3;
/// Most kinds one summary block lists.
const MAX_KINDS: usize = 12;
/// Longest kind text shown.
const KIND_MAX: usize = 110;

/// One named loss.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    /// The level (map stem) whose import named it.
    pub level: String,
    /// The tag it concerns, as a key's text.
    pub tag: String,
    /// What was left out or changed.
    pub why: String,
}

/// Whether `why` is a placement loss (an entry of the scenario left out).
pub fn is_placement(why: &str) -> bool {
    why.starts_with("placed without") || why.starts_with("not placed")
}

/// Differences that are Halo 2's design, not conversion errors: a field,
/// zone or mode Halo 2's game has no concept of, so nothing it shows or
/// plays is left out. They are kept in `losses.txt` and printed with
/// `--verbose`, and are not recorded as errors in `errors.txt` nor counted in
/// the console summary (docs/games/h3/scenario.md, "By-design differences").
const BY_DESIGN: &[&str] = &[
    "a respawn zone (a spawn influence volume)",
    "symmetric_placement",
    "a Juggernaut destination",
    "a VIP destination",
    "an Infection haven",
    "starting grenades",
    "production_frequency_bounds",
    "placement_flags",
    "spawn_flags unique_spawn",
    "an invisible multiplayer area marker",
    "a Halo 2 projectile flies as a point and has none",
    // A loss that says why it is Halo 2's design in its own text.
    "(by design:",
    // Halo 2 has no per-vertex PRT lighting (its lightmaps are baked).
    "Halo 2 has no PRT lighting",
    // The skeleton node's Halo 3 pose helper: no animation reads it in Halo 2.
    "node z positions",
    // Halo 2's flock has no target, and its source names no BSP or cluster
    // (the position finds them).
    "Halo 2's flock has no target to chase",
    "Halo 2's source names neither",
    // Halo 2's sound scenery volume is a sphere or a cylinder.
    "Halo 2 has no pill",
    // A placement of nothing.
    "the placement names no tag",
];

/// Whether `why` is a by-design difference ([`BY_DESIGN`]).
pub fn is_by_design(why: &str) -> bool {
    BY_DESIGN.iter().any(|p| why.contains(p))
}

/// Whether `why` is the loss every shader has: its camera atmosphere
/// follows the camera's cluster.
pub fn is_structural(why: &str) -> bool {
    why.contains("the setting follows the camera's cluster")
}

/// `why` with what varies between entries of one kind (numbers, bracketed
/// lists) replaced, so entries of a kind group.
pub fn kind_of(why: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut digits = false;
    for c in why.chars() {
        match c {
            '[' => {
                if depth == 0 {
                    out.push_str("[..]");
                }
                depth += 1;
                digits = false;
            }
            ']' if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            c if c.is_ascii_digit() => {
                if !digits {
                    out.push('N');
                }
                digits = true;
            }
            c => {
                digits = false;
                out.push(c);
            }
        }
    }
    let out = out.replace(" (xN)", "");
    if out.chars().count() > KIND_MAX {
        let cut: String = out.chars().take(KIND_MAX).collect();
        format!("{cut}...")
    } else {
        out
    }
}

/// What a tag is, for the summary's count: `shaders` or `tags`.
fn noun(tag: &str) -> &'static str {
    if tag.ends_with(".rmsh") || tag.ends_with(".shad") || tag.contains(".rmsh@") {
        "shaders"
    } else {
        "tags"
    }
}

/// `why` as printed for its kind: the first member's own text (its digits
/// kept), a bracketed list shortened to `[..]`, a repeat count (` (x12)`)
/// dropped, and `; ` made `, ` so the console, which splits a line on `; `
/// into a block of items, leaves a kind on one line.
pub fn shown_of(why: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in why.chars() {
        match c {
            '[' => {
                if depth == 0 {
                    out.push_str("[..]");
                }
                depth += 1;
            }
            ']' if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            c => out.push(c),
        }
    }
    let mut text = String::new();
    let mut rest = out.as_str();
    while let Some(at) = rest.find(" (x") {
        let tail = &rest[at + 3..];
        let digits = tail.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && tail[digits..].starts_with(')') {
            text.push_str(&rest[..at]);
            rest = &tail[digits + 1..];
        } else {
            text.push_str(&rest[..at + 3]);
            rest = tail;
        }
    }
    text.push_str(rest);
    let text = text.replace("; ", ", ");
    if text.chars().count() > KIND_MAX {
        let cut: String = text.chars().take(KIND_MAX).collect();
        format!("{cut}...")
    } else {
        text
    }
}

/// One group's lines: its kinds by count (most first), each with examples.
/// Entries group by [`kind_of`]; a line prints the text of the kind's first
/// member ([`shown_of`]).
fn kinds(rows: &[(&str, &str)], out: &mut Vec<String>) {
    let mut by: BTreeMap<String, (&str, BTreeSet<&str>)> = BTreeMap::new();
    for (tag, why) in rows {
        by.entry(kind_of(why)).or_insert_with(|| (*why, BTreeSet::new())).1.insert(tag);
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.1.len().cmp(&a.1.1.len()).then_with(|| a.0.cmp(&b.0)));
    let more = v.len().saturating_sub(MAX_KINDS);
    for (_, (first, tags)) in v.into_iter().take(MAX_KINDS) {
        let eg: Vec<&str> = tags.iter().copied().filter(|t| !t.is_empty()).take(EXAMPLES).collect();
        let eg = if eg.is_empty() { String::new() } else { format!(": e.g. {}", eg.join(", ")) };
        out.push(format!("  {} ({}){eg}", shown_of(first), tags.len()));
    }
    if more > 0 {
        out.push(format!("  ... and {more} more kind(s); see the full list"));
    }
}

/// The console summary of `losses`: the structural note once, one block
/// per noun for the shader and tag losses (distinct tags per kind), one block
/// per level for its placement losses. Empty when there are none.
pub fn summary(losses: &[Loss]) -> Vec<String> {
    let mut out = Vec::new();
    let structural: BTreeSet<&str> =
        losses.iter().filter(|l| is_structural(&l.why)).map(|l| l.tag.as_str()).collect();
    if !structural.is_empty() {
        out.push(format!(
            "note: the camera atmosphere of every shader ({} here) follows the camera's cluster, which a stored shader cannot; not counted below",
            structural.len()
        ));
    }
    let mut tags: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    let mut placed: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for l in losses.iter().filter(|l| !is_structural(&l.why)) {
        if is_placement(&l.why) {
            placed.entry(l.level.as_str()).or_default().push((l.tag.as_str(), l.why.as_str()));
        } else {
            tags.entry(noun(&l.tag)).or_default().push((l.tag.as_str(), l.why.as_str()));
        }
    }
    for (noun, rows) in &tags {
        let distinct: BTreeSet<&str> = rows.iter().map(|r| r.0).collect();
        out.push(format!("{} {noun} with a loss:", distinct.len()));
        kinds(rows, &mut out);
    }
    for (level, rows) in &placed {
        out.push(format!("{level}: {} placement loss(es):", rows.len()));
        kinds(rows, &mut out);
    }
    out
}

/// The text of `losses.txt`: `old` (a previous file) without the sections of
/// `levels` (every level this run imported, so one with no loss is cleared),
/// then `losses` added under their levels.
pub fn merge_file(old: Option<&str>, levels: &[String], losses: &[Loss]) -> String {
    let mut sections: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut cur: Option<String> = None;
    for line in old.unwrap_or("").lines() {
        if let Some(name) = line.strip_prefix("== ").and_then(|l| l.strip_suffix(" ==")) {
            cur = Some(name.to_owned());
            sections.entry(name.to_owned()).or_default();
        } else if let Some(c) = &cur
            && !line.is_empty()
        {
            sections.get_mut(c).unwrap().push(line.to_owned());
        }
    }
    for l in levels {
        sections.remove(l);
    }
    for l in losses {
        sections.entry(l.level.clone()).or_default().push(format!("{}: {}", l.tag, l.why));
    }
    let mut text = String::from("# Halo 3 import: conversion losses by level (not errors; see errors.txt)\n");
    for (name, lines) in &sections {
        if lines.is_empty() {
            continue;
        }
        text.push_str(&format!("\n== {name} ==\n"));
        for l in lines {
            text.push_str(l);
            text.push('\n');
        }
    }
    text
}

/// The full list, as the lines `--verbose` prints.
pub fn full(losses: &[Loss]) -> Vec<String> {
    losses.iter().map(|l| format!("  {}: {}: {}", l.level, l.tag, l.why)).collect()
}

#[cfg(test)]
#[path = "h3_store_losses_tests.rs"]
mod tests;
