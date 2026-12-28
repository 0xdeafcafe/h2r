use std::collections::BTreeSet;

use serde::Deserialize;

use super::{Frame, Rect, Structure};

#[derive(Debug, Deserialize)]
pub(super) struct State {
    tabs: Vec<Tab>,
    panes: Vec<Pane>,
    selection: Option<Selection>,
    focused_pane: Option<String>,
    menu: Option<String>,
    game: Option<String>,
    mode: Option<String>,
    options: Option<bool>,
    tool: Option<String>,
    #[serde(default)]
    popups: Vec<String>,
    popup_kinds: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Tab {
    front: bool,
    dirty: bool,
}

#[derive(Debug, Deserialize)]
struct Pane {
    id: Option<String>,
    title: String,
    rect: Option<Rect>,
    place: Option<String>,
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Selection {
    kind: String,
}

fn tabs(drawn: &[Tab], built: &[Tab], reasons: &mut Vec<String>) {
    if drawn.len() != built.len() {
        reasons.push(format!(
            "Tabs: drawing has {}, Studio has {}.",
            drawn.len(),
            built.len()
        ));
    }
    for (index, (a, b)) in drawn.iter().zip(built).enumerate() {
        if a.front != b.front {
            reasons.push(format!("Front-tab flag differs at tab {}.", index + 1));
        }
        if a.dirty != b.dirty {
            reasons.push(format!("Unsaved marker differs at tab {}.", index + 1));
        }
    }
}

fn centre([left, top, right, bottom]: Rect) -> [f64; 2] {
    [(left + right) * 0.5, (top + bottom) * 0.5]
}

fn area([left, top, right, bottom]: Rect) -> f64 {
    (right - left) * (bottom - top)
}

/// Associate visible panes by position, with no geometry threshold.
/// Measurements, including large layout shifts, belong after this gate.
fn pane_pairs(drawn: &[Pane], built: &[Pane]) -> Option<Vec<(usize, usize)>> {
    if drawn.len() != built.len() {
        return None;
    }
    let centres = |panes: &[Pane]| {
        panes
            .iter()
            .map(|pane| pane.rect.map(centre))
            .collect::<Option<Vec<_>>>()
    };
    let (a, b) = (centres(drawn)?, centres(built)?);
    let mut candidates = Vec::new();
    for (i, [x, y]) in a.iter().copied().enumerate() {
        for (j, [u, v]) in b.iter().copied().enumerate() {
            candidates.push(((x - u).hypot(y - v), i, j));
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut left = vec![false; a.len()];
    let mut right = vec![false; b.len()];
    let mut pairs = Vec::new();
    for (_, i, j) in candidates {
        if !left[i] && !right[j] {
            left[i] = true;
            right[j] = true;
            pairs.push((i, j));
        }
    }
    pairs.sort_unstable();
    Some(pairs)
}

fn pane_at(rect: Rect, panes: &[Pane]) -> Option<usize> {
    let [x, y] = centre(rect);
    panes
        .iter()
        .enumerate()
        .filter_map(|(i, pane)| {
            let rect @ [l, t, r, b] = pane.rect?;
            (l <= x && x < r && t <= y && y < b).then_some((i, area(rect)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

fn focused_pane(state: &State) -> Option<usize> {
    let focus = state.focused_pane.as_ref()?;
    // The browser currently identifies focus by its own pane title.
    // Studio uses a pane id. Resolve within the same frame in either case.
    let mut found = state
        .panes
        .iter()
        .enumerate()
        .filter(|(_, pane)| pane.id.as_ref() == Some(focus) || &pane.title == focus)
        .map(|(index, _)| index);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

#[derive(Default)]
struct Region {
    bands: usize,
    row_kinds: BTreeSet<&'static str>,
}

impl Region {
    fn record(&mut self, structure: &Structure) {
        match structure.role.as_str() {
            "band" => self.bands += 1,
            "list-row" => {
                self.row_kinds.insert("list row");
            }
            "form-row" => {
                self.row_kinds.insert("form row");
            }
            _ => {}
        }
    }

    fn compare(&self, other: &Self, where_: &str, reasons: &mut Vec<String>) {
        if self.bands != other.bands {
            reasons.push(format!(
                "Bands {where_}: drawing has {}, Studio has {}.",
                self.bands, other.bands
            ));
        }
        for kind in self.row_kinds.difference(&other.row_kinds) {
            reasons.push(format!("Studio has no {kind} {where_}."));
        }
        for kind in other.row_kinds.difference(&self.row_kinds) {
            reasons.push(format!("The drawing has no {kind} {where_}."));
        }
    }
}

fn regions(frame: &Frame, panes: &[Pane]) -> Vec<Region> {
    // The final slot covers the area outside the recorded panes.
    let mut regions: Vec<_> = (0..=panes.len()).map(|_| Region::default()).collect();
    for structure in &frame.structures {
        let i = pane_at(structure.rect, panes).unwrap_or(panes.len());
        regions[i].record(structure);
    }
    regions
}

fn compare_regions(drawn: &Frame, built: &Frame, a: &State, b: &State, reasons: &mut Vec<String>) {
    if a.panes.len() != b.panes.len() {
        reasons.push(format!(
            "Panes: drawing has {}, Studio has {}.",
            a.panes.len(),
            b.panes.len()
        ));
    }
    if a.focused_pane.is_some() != b.focused_pane.is_some() {
        reasons.push("Only one frame has a focused pane.".into());
    }
    let Some(pairs) = pane_pairs(&a.panes, &b.panes) else {
        regions(drawn, &[])[0].compare(&regions(built, &[])[0], "in the visible frame", reasons);
        return;
    };

    let (left, right) = (regions(drawn, &a.panes), regions(built, &b.panes));
    let focus = focused_pane(a).zip(focused_pane(b));
    for (i, j) in pairs {
        if focus.is_some_and(|(x, y)| x == i && y != j) {
            reasons.push("Focus is in different panes.".into());
        }
        let (pane_a, pane_b) = (&a.panes[i], &b.panes[j]);
        let where_ = format!("in pane {}", i + 1);
        known_difference(
            &format!("Pane kind {where_}"),
            pane_a.kind.as_deref(),
            pane_b.kind.as_deref(),
            reasons,
        );
        known_difference(
            &format!("Dock {where_}"),
            pane_a.place.as_deref(),
            pane_b.place.as_deref(),
            reasons,
        );
        left[i].compare(&right[j], &where_, reasons);
    }
    left[a.panes.len()].compare(&right[b.panes.len()], "outside the panes", reasons);
}

/// Optional structural metadata is comparable when both captures expose it.
fn known_difference<T: PartialEq + std::fmt::Debug>(
    field: &str,
    a: Option<T>,
    b: Option<T>,
    reasons: &mut Vec<String>,
) {
    if let (Some(a), Some(b)) = (a, b)
        && a != b
    {
        reasons.push(format!("{field}: drawing {a:?}, Studio {b:?}."));
    }
}

pub(super) fn mismatches(drawn: &Frame, built: &Frame) -> Vec<String> {
    let (Some(a), Some(b)) = (&drawn.state, &built.state) else {
        return vec!["The browser or Studio returned no visible state.".into()];
    };
    let mut reasons = Vec::new();
    tabs(&a.tabs, &b.tabs, &mut reasons);
    compare_regions(drawn, built, a, b, &mut reasons);

    let kind = |state: &State| {
        state
            .selection
            .as_ref()
            .map(|selected| selected.kind.to_lowercase())
    };
    if kind(a) != kind(b) {
        reasons.push(format!(
            "Selection kind: drawing {:?}, Studio {:?}.",
            kind(a),
            kind(b)
        ));
    }
    if a.menu.is_some() != b.menu.is_some() {
        reasons.push("Only one frame has a menu open.".into());
    }
    if a.popups.len() != b.popups.len() {
        reasons.push(format!(
            "Open popups: drawing has {}, Studio has {}.",
            a.popups.len(),
            b.popups.len()
        ));
    }
    let kinds = |state: &State| {
        let mut kinds = state.popup_kinds.clone()?;
        kinds.sort_unstable();
        Some(kinds)
    };
    known_difference("Popup kinds", kinds(a), kinds(b), &mut reasons);
    known_difference(
        "Game mode",
        a.game.as_deref(),
        b.game.as_deref(),
        &mut reasons,
    );
    known_difference(
        "Editor mode",
        a.mode.as_deref(),
        b.mode.as_deref(),
        &mut reasons,
    );
    known_difference("Option overlay", a.options, b.options, &mut reasons);
    known_difference(
        "World tool",
        a.tool.as_deref(),
        b.tool.as_deref(),
        &mut reasons,
    );
    reasons
}

pub(super) fn replay_mismatches(
    frame: &Frame,
    expected_level: Option<&str>,
    expected_tool: Option<&str>,
) -> Vec<String> {
    // Level names identify example content rather than a UI state.
    let _ = expected_level;
    let Some(state) = &frame.state else {
        return Vec::new();
    };
    let actual = state.tool.as_deref();
    if let Some(expected) = expected_tool
        && !actual.is_some_and(|actual| actual.eq_ignore_ascii_case(expected))
    {
        return vec![format!(
            "World tool: recipe requests {expected:?}, Studio reports {actual:?}."
        )];
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn frame(state: Value, structures: Vec<Value>) -> Frame {
        serde_json::from_value(json!({
            "size": [1440, 900], "text": [], "boxes": [],
            "structures": structures,
            "state": state,
        }))
        .unwrap()
    }

    fn structure(role: &str, label: &str, rect: Rect) -> Value {
        json!({"role": role, "label": label, "rect": rect, "metrics": {}})
    }

    #[test]
    fn studio_match_state_allows_different_names_values_and_number_of_rows() {
        let a = frame(
            json!({
                "tabs": [{"title":"Lake Temple","front":true,"dirty":true}],
                "panes": [{"title":"Lake creatures","rect":[4,4,236,600]}],
                "focused_pane": "Lake creatures",
                "selection": {"kind":"placement","block":"fish","index":12},
                "popups": ["Create creature"], "game": "none", "level": "lake_temple"
            }),
            vec![
                structure("band", "Creatures at the lake", [4., 4., 236., 24.]),
                structure("list-row", "Blue fish · 12", [4., 28., 236., 48.]),
            ],
        );
        let b = frame(
            json!({
                "tabs": [{"title":"Regret","front":true,"dirty":true}],
                "panes": [{"id":"objects","title":"Objects","rect":[8,12,290,620]}],
                "focused_pane": "objects",
                "selection": {"kind":"placement","block":"vehicles","index":4},
                "popups": ["Add object"], "game": "none", "level": "regret"
            }),
            vec![
                structure("band", "Covenant vehicles", [8., 12., 290., 32.]),
                structure("list-row", "Shadow · 4", [8., 36., 290., 56.]),
                structure("list-row", "Banshee · 2", [8., 60., 290., 80.]),
            ],
        );
        assert!(mismatches(&a, &b).is_empty());
        assert!(replay_mismatches(&b, Some("Lake Temple"), None).is_empty());
    }

    #[test]
    fn studio_match_state_rejects_missing_panes_bands_rows_and_modes() {
        let a = frame(
            json!({
                "tabs": [
                    {"front":false,"dirty":true},
                    {"front":true,"dirty":false}
                ],
                "panes": [{"title":"Properties"}], "selection": {"kind":"placement"},
                "menu":"File", "popups":["List"], "game":"playing", "tool":"move", "options":true
            }),
            vec![
                structure("band", "Vehicle", [4., 4., 122., 24.]),
                structure("form-row", "Speed", [4., 28., 122., 48.]),
            ],
        );
        let b = frame(
            json!({
                "tabs": [{"front":true,"dirty":false}],
                "panes": [], "selection": null, "popups":[], "game":"running", "tool":"select", "options":false
            }),
            vec![],
        );
        let reasons = mismatches(&a, &b);
        for expected in [
            "Tabs",
            "Front-tab",
            "Unsaved marker",
            "Panes",
            "Bands",
            "form row",
            "Selection kind",
            "has a menu open",
            "Open popups",
            "Game mode",
            "World tool",
            "Option overlay",
        ] {
            assert!(reasons.iter().any(|r| r.contains(expected)), "{reasons:?}");
        }
        assert!(!replay_mismatches(&b, None, Some("move")).is_empty());
    }

    #[test]
    fn studio_match_state_checks_rows_and_focus_in_corresponding_panes() {
        let a = frame(
            json!({
                "tabs": [], "panes": [
                    {"title":"Left description","rect":[4,4,236,600]},
                    {"title":"Right description","rect":[1200,4,1440,600]}
                ],
                "focused_pane":"Left description"
            }),
            vec![structure("list-row", "A", [4., 50., 236., 70.])],
        );
        let b = frame(
            json!({
                "tabs": [], "panes": [
                    {"id":"details","title":"Details","rect":[1190,4,1440,620]},
                    {"id":"items","title":"Items","rect":[8,4,280,620]}
                ],
                "focused_pane":"details"
            }),
            vec![structure("list-row", "B", [1190., 50., 1440., 70.])],
        );
        let reasons = mismatches(&a, &b);
        for expected in [
            "Focus is in different panes",
            "list row in pane 1",
            "list row in pane 2",
        ] {
            assert!(reasons.iter().any(|r| r.contains(expected)), "{reasons:?}");
        }
    }

    #[test]
    fn studio_match_state_does_not_infer_structure_from_missing_mode_metadata() {
        let a = frame(json!({"tabs": [], "panes": []}), vec![]);
        let b = frame(
            json!({"tabs": [], "panes": [], "game": "running", "options": true, "tool": "move"}),
            vec![],
        );
        assert!(mismatches(&a, &b).is_empty());
    }
}
