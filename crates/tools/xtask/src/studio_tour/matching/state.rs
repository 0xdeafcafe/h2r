use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::Frame;

#[derive(Debug, Deserialize)]
pub(super) struct State {
    tabs: Vec<Tab>,
    panes: Vec<Pane>,
    selection: Option<Selection>,
    focused_pane: Option<String>,
    menu: Option<String>,
    game: Option<String>,
    lights: Option<bool>,
    level: Option<String>,
    tool: Option<String>,
    #[serde(default)]
    popups: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Tab {
    title: String,
    front: bool,
    dirty: bool,
}

#[derive(Debug, Deserialize)]
struct Pane {
    id: Option<String>,
    title: String,
}

#[derive(Debug, Deserialize)]
struct Selection {
    kind: String,
    block: Option<String>,
}

fn normalized(label: &str) -> String {
    label
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn tab_identity(title: &str) -> String {
    let title = title.trim_end_matches(['*', ' ']);
    if let Some((_, ext)) = title.rsplit_once('.') {
        if matches!(
            ext,
            "vehicle"
                | "weapon"
                | "model"
                | "character"
                | "sound"
                | "effect"
                | "bitmap"
                | "shader"
                | "scenery"
        ) {
            return format!("tag.{ext}");
        }
    }
    normalized(title)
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
        if tab_identity(&a.title) != tab_identity(&b.title) {
            reasons.push(format!(
                "Tab {}: drawing shows {:?}, Studio shows {:?}.",
                index + 1,
                a.title,
                b.title
            ));
        }
        if a.front != b.front {
            reasons.push(format!(
                "Front tab differs at position {} ({:?} / {:?}).",
                index + 1,
                a.title,
                b.title
            ));
        }
        if a.dirty != b.dirty {
            reasons.push(format!(
                "Unsaved marker differs at tab {} ({:?} / {:?}).",
                index + 1,
                a.title,
                b.title
            ));
        }
    }
}

fn caption_counts<'a>(labels: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for label in labels {
        let label = normalized(label);
        if label.chars().any(|c| c.is_alphabetic()) {
            *counts.entry(label).or_default() += 1;
        }
    }
    counts
}

fn caption_difference(
    role: &str,
    drawn: &BTreeMap<String, usize>,
    built: &BTreeMap<String, usize>,
    reasons: &mut Vec<String>,
) {
    for (a, b, side) in [(drawn, built, "Studio"), (built, drawn, "the drawing")] {
        let missing: Vec<_> = a
            .iter()
            .filter_map(|(word, &count)| {
                let missing = count.saturating_sub(b.get(word).copied().unwrap_or_default());
                match missing {
                    0 => None,
                    1 => Some(word.clone()),
                    _ => Some(format!("{word} ×{missing}")),
                }
            })
            .collect();
        if !missing.is_empty() {
            reasons.push(format!("Missing {role} in {side}: {}.", missing.join(", ")));
        }
    }
}

fn focus(state: &State) -> Option<String> {
    let id = state.focused_pane.as_ref()?;
    Some(normalized(
        state
            .panes
            .iter()
            .find(|p| p.id.as_deref() == Some(id))
            .map_or(id.as_str(), |p| p.title.as_str()),
    ))
}

fn band_counts(frame: &Frame) -> BTreeMap<String, usize> {
    caption_counts(
        frame
            .structures
            .iter()
            .filter(|s| s.role == "band")
            .filter_map(|s| s.label.as_deref()),
    )
}

fn fixed_words(frame: &Frame) -> BTreeSet<String> {
    frame
        .text
        .iter()
        .filter(|run| {
            matches!(
                run.role.as_str(),
                "menu" | "menu-item" | "band" | "form-label" | "button" | "heading"
            )
        })
        .flat_map(|run| run.text.split(|c: char| !c.is_alphabetic()))
        .filter(|word| word.chars().count() > 1)
        .map(str::to_lowercase)
        .collect()
}

fn selection_matches(a: Option<&Selection>, b: Option<&Selection>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) if a.kind == b.kind => match (&a.block, &b.block) {
            (None, _) => true,
            (Some(a), Some(b)) => {
                let vehicle_slot = |block: &str| matches!(block, "vehicles" | "netgame_equipment");
                a == b || vehicle_slot(a) && vehicle_slot(b)
            }
            _ => false,
        },
        _ => false,
    }
}

pub(super) fn mismatches(drawn: &Frame, built: &Frame) -> Vec<String> {
    let (Some(a), Some(b)) = (&drawn.state, &built.state) else {
        return vec!["The browser or Studio returned no visible state.".into()];
    };
    let mut reasons = Vec::new();
    tabs(&a.tabs, &b.tabs, &mut reasons);
    if a.panes.len() != b.panes.len() {
        reasons.push(format!(
            "Panes: drawing has {}, Studio has {}.",
            a.panes.len(),
            b.panes.len()
        ));
    }
    let panes = |s: &State| caption_counts(s.panes.iter().map(|p| p.title.as_str()));
    caption_difference("panes", &panes(a), &panes(b), &mut reasons);
    caption_difference(
        "bands",
        &band_counts(drawn),
        &band_counts(built),
        &mut reasons,
    );
    if focus(a) != focus(b) {
        reasons.push(format!(
            "Focused pane: drawing {:?}, Studio {:?}.",
            focus(a),
            focus(b)
        ));
    }
    if !selection_matches(a.selection.as_ref(), b.selection.as_ref()) {
        reasons.push(format!(
            "Selection kind: drawing {:?}, Studio {:?}.",
            a.selection, b.selection
        ));
    }
    if a.menu.as_deref().map(normalized) != b.menu.as_deref().map(normalized) {
        reasons.push(format!(
            "Open menu: drawing {:?}, Studio {:?}.",
            a.menu, b.menu
        ));
    }
    if a.popups.len() != b.popups.len() {
        reasons.push(format!(
            "Open popups: drawing has {}, Studio has {}.",
            a.popups.len(),
            b.popups.len()
        ));
    }
    if a.game != b.game {
        reasons.push(format!(
            "Game state: drawing {:?}, Studio {:?}.",
            a.game, b.game
        ));
    }
    if a.lights != b.lights {
        reasons.push(format!(
            "Window lights: drawing {:?}, Studio {:?}.",
            a.lights, b.lights
        ));
    }
    let (left, right) = (fixed_words(drawn), fixed_words(built));
    let shared = left.intersection(&right).count();
    let target = left.len().max(right.len());
    if target > 0 && shared * 3 < target * 2 {
        let missing: Vec<_> = left
            .difference(&right)
            .take(16)
            .map(String::as_str)
            .collect();
        let extra: Vec<_> = right
            .difference(&left)
            .take(16)
            .map(String::as_str)
            .collect();
        reasons.push(format!(
            "Only {shared}/{target} fixed words in common. Missing in Studio: [{}]. Extra: [{}].",
            missing.join(", "),
            extra.join(", ")
        ));
    }
    reasons
}

pub(super) fn replay_mismatches(
    frame: &Frame,
    expected_level: Option<&str>,
    expected_tool: Option<&str>,
) -> Vec<String> {
    let Some(state) = &frame.state else {
        return Vec::new();
    };
    let mut reasons = Vec::new();
    for (name, expected, actual) in [
        ("Level", expected_level, state.level.as_deref()),
        ("World tool", expected_tool, state.tool.as_deref()),
    ] {
        if let Some(expected) = expected
            && !actual.is_some_and(|actual| actual.eq_ignore_ascii_case(expected))
        {
            reasons.push(format!(
                "{name}: recipe requests {expected:?}, Studio reports {actual:?}."
            ));
        }
    }
    reasons
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn frame(tabs: serde_json::Value, heading: &str, selection: serde_json::Value) -> Frame {
        serde_json::from_value(json!({
            "size": [1440, 900], "text": [], "boxes": [],
            "structures": [{"role":"band","rect":[4,4,50,24],"label":heading,"metrics":{}}],
            "state": {"tabs":tabs,"panes":[{"title":"Properties"}],"selection":selection,"game":"none"}
        })).unwrap()
    }

    #[test]
    fn studio_match_state_rejects_wrong_tabs_bands_and_selection() {
        let a = frame(
            json!([{"title":"World","front":true,"dirty":true}]),
            "Properties",
            json!({"kind":"placement","block":"vehicles"}),
        );
        let b = frame(
            json!([{"title":"Home","front":true,"dirty":false}]),
            "History",
            json!(null),
        );
        let reasons = mismatches(&a, &b);
        for keyword in ["Tab 1", "Unsaved marker", "Missing bands", "Selection kind"] {
            assert!(
                reasons.iter().any(|reason| reason.contains(keyword)),
                "{reasons:?}"
            );
        }
    }

    #[test]
    fn studio_match_state_allows_representative_names_in_the_same_tag_kind() {
        let a = frame(
            json!([{"title":"blue.vehicle","front":true,"dirty":false}]),
            "Properties",
            json!(null),
        );
        let b = frame(
            json!([{"title":"warthog.vehicle","front":true,"dirty":false}]),
            "properties",
            json!(null),
        );
        assert!(mismatches(&a, &b).is_empty());
    }
}
