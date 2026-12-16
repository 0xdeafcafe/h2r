//! Inlay hints and code lenses: what an editor draws in the text and above
//! it, without changing it.
//!
//! Hints name the parameter at each argument of a call to a `fn` or to an
//! API entry of two or more parameters, and label a `settings { }` or preset line's
//! value with its row's label (`respawn_time = 3` reads "Respawn Time: 3
//! s"). Lenses sit above the `rules` header (Check, Run in game: commands
//! the host owns) and above each handler, with its worst-case ops against
//! the tick budget (`crate::verify`).

use serde::Serialize;

use super::model::{DefKind, Model};
use super::scan::K;
use super::{Position, Range, info};
use crate::caps;
use crate::ir::Event;
use crate::settings::{self, Kind as SettingKind};

/// LSP's `InlayHintKind` for a parameter name.
pub const PARAMETER_HINT: u8 = 2;

/// Text an editor draws in the line at a place: LSP's `InlayHint`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlayHint {
    pub position: Position,
    pub label: String,
    /// [`PARAMETER_HINT`], or none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<u8>,
    pub padding_left: bool,
    pub padding_right: bool,
}

/// What a lens does when clicked: the host's command id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LensCommand {
    pub title: String,
    pub command: &'static str,
}

/// A line of actions or facts above a range: LSP's `CodeLens`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodeLens {
    pub range: Range,
    pub command: LensCommand,
}

/// The command ids the host knows: check the script, run it in the game.
pub mod command {
    pub const CHECK: &str = "studio.check";
    pub const RUN: &str = "studio.run";
    /// A lens that only states a fact.
    pub const NONE: &str = "studio.none";
}

pub(crate) fn inlay_hints(m: &Model, range: Range) -> Vec<InlayHint> {
    let mut out = Vec::new();
    parameter_hints(m, &mut out);
    setting_hints(m, &mut out);
    out.retain(|h| h.position.line >= range.start.line && h.position.line <= range.end.line);
    out
}

fn parameter_hints(m: &Model, out: &mut Vec<InlayHint>) {
    for i in 0..m.code.len() {
        if m.code[i].k != K::Ident || !m.is_punct(i + 1, "(") {
            continue;
        }
        if i > 0 && (m.is_word(i - 1, "fn") || m.is_word(i - 1, "on") || m.is_punct(i - 1, ".")) {
            continue;
        }
        let name = m.text(&m.code[i]);
        let params: Vec<String> = if let Some(d) = m.top_kind(name, DefKind::Fn) {
            m.children(d, DefKind::Param).map(|p| m.defs[p].name.clone()).collect()
        } else if let Some(e) = caps::entry_named(name) {
            let (parts, _) = info::entry_parts(e);
            if parts.len() < 2 {
                continue;
            }
            parts
                .iter()
                .map(|p| p.split(':').next().unwrap_or("").trim().to_string())
                .collect()
        } else {
            continue;
        };
        let Some(close) = m.partner(i + 1) else { continue };
        let mut depth = 0usize;
        let mut starts = vec![i + 2];
        for j in i + 2..close {
            if ["(", "[", "{"].iter().any(|p| m.is_punct(j, p)) {
                depth += 1;
            } else if [")", "]", "}"].iter().any(|p| m.is_punct(j, p)) {
                depth = depth.saturating_sub(1);
            } else if depth == 0 && m.is_punct(j, ",") {
                starts.push(j + 1);
            }
        }
        for (k, &a) in starts.iter().enumerate() {
            if a >= close {
                continue;
            }
            let Some(p) = params.get(k).filter(|p| !p.is_empty()) else { break };
            let end = starts.get(k + 1).map_or(close, |&n| n - 1);
            // An argument that is the parameter's own name says it already.
            if end == a + 1 && m.code[a].k == K::Ident && m.text(&m.code[a]) == p {
                continue;
            }
            out.push(InlayHint {
                position: m.li.position(m.code[a].s),
                label: format!("{p}:"),
                kind: Some(PARAMETER_HINT),
                padding_left: false,
                padding_right: true,
            });
        }
    }
}

/// A setting's row label with its value read: a choice's name, a time's
/// seconds, a percent, a switch's state.
fn setting_label(row: &settings::Row, value: &str) -> String {
    let label = row.label;
    let number = value.strip_suffix('s').unwrap_or(value).parse::<i64>().ok();
    match row.kind {
        SettingKind::Choice { names, .. } => names
            .iter()
            .find(|n| n.name == value || value.parse::<i32>().ok() == Some(n.value))
            .map_or_else(|| label.to_string(), |n| format!("{label}: {}", n.label)),
        SettingKind::Seconds { .. } => number.map_or_else(|| label.to_string(), |n| format!("{label}: {n} s")),
        SettingKind::Percent { .. } => number.map_or_else(|| label.to_string(), |n| format!("{label}: {n}%")),
        SettingKind::Bool => match value {
            "true" => format!("{label}: on"),
            "false" => format!("{label}: off"),
            _ => label.to_string(),
        },
        SettingKind::Int { .. } => format!("{label}: {value}"),
    }
}

fn setting_hints(m: &Model, out: &mut Vec<InlayHint>) {
    for open in 1..m.code.len() {
        if !(m.is_punct(open, "{") && (m.is_word(open - 1, "settings") || m.preset_open(open))) {
            continue;
        }
        let end = m.partner(open).unwrap_or(m.code.len());
        for j in open + 1..end {
            if m.code[j].k != K::Ident || !m.is_punct(j + 1, "=") {
                continue;
            }
            let starts = j == open + 1
                || m.is_punct(j - 1, ";")
                || m.li.line_of(m.code[j - 1].s) < m.li.line_of(m.code[j].s);
            if !starts {
                continue;
            }
            let Some((_, row)) = settings::named(m.text(&m.code[j])) else { continue };
            let line = m.li.line_of(m.code[j].s);
            let mut last = j + 1;
            let mut k = j + 2;
            while k < end && m.li.line_of(m.code[k].s) == line && !m.is_punct(k, ";") {
                last = k;
                k += 1;
            }
            if last == j + 1 {
                continue;
            }
            out.push(InlayHint {
                position: m.li.position(m.code[last].e),
                label: setting_label(row, m.text(&m.code[j + 2])),
                kind: None,
                padding_left: true,
                padding_right: false,
            });
        }
    }
}

fn lens(range: Range, title: impl Into<String>, command: &'static str) -> CodeLens {
    CodeLens {
        range,
        command: LensCommand {
            title: title.into(),
            command,
        },
    }
}

pub(crate) fn code_lenses(m: &Model) -> Vec<CodeLens> {
    let mut out = Vec::new();
    if let Some(h) = m.code.iter().position(|t| t.k == K::Ident && m.text(t) == "rules") {
        let range = m.li.range(m.code[h].s, m.code[h].e);
        out.push(lens(range, "Check", command::CHECK));
        out.push(lens(range, "Run in game", command::RUN));
    }
    if !m.errors.is_empty() || m.checked.has_errors() {
        return out;
    }
    // The handlers, at the top level, in source order.
    let mut depth = 0usize;
    let mut handlers: Vec<usize> = Vec::new();
    for i in 0..m.code.len() {
        if m.is_punct(i, "{") {
            depth += 1;
        } else if m.is_punct(i, "}") {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && m.is_word(i, "on") && m.code.get(i + 1).is_some_and(|t| t.k == K::Ident) {
            handlers.push(i);
        }
    }
    let Ok(ir) = crate::lang::lower::lower(&m.checked) else { return out };
    let Ok(report) = crate::verify(&ir) else { return out };
    // The IR keeps the handlers in source order; a script where it does
    // not (or a count that differs) gets no cost lens rather than a wrong one.
    let same = handlers.len() == ir.handlers.len()
        && handlers.len() == report.handler_ops.len()
        && handlers
            .iter()
            .zip(&ir.handlers)
            .all(|(&on, h)| Event::named(m.text(&m.code[on + 1])).is_some_and(|ev| ev == h.event));
    if !same {
        return out;
    }
    let budget = u64::from(crate::vm::TICK_BUDGET);
    for (&on, &ops) in handlers.iter().zip(&report.handler_ops) {
        let range = m.li.range(m.code[on].s, m.code[on + 1].e);
        let share = ops as f64 * 100.0 / budget as f64;
        out.push(lens(
            range,
            format!("worst case {ops} ops, {share:.1}% of the {budget} op tick budget"),
            command::NONE,
        ));
    }
    out
}
