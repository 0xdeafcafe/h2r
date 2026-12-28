//! Control labels and kinds for the headless interface checks.

use std::cell::RefCell;

use super::overlay;
use crate::theme::ELLIPSIS;

pub(crate) const CHEVRON: &str = "\u{25be}";

/// What a control is, which fixes how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Tab,
    Breadcrumb,
    Action,
    Menu,
    Picker,
    Readout,
    Toggle,
    Tool,
}

/// A control a frame drew, recorded while the probe runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub kind: Kind,
    /// The label as given to Dear ImGui, ids included.
    pub label: String,
    /// What it shows, the drawn ▾ included.
    pub shown: String,
    /// The window it was drawn in, by name.
    pub window: String,
    /// Whether what it shows is a label [`super::overlay::fit_text`] cut, so its … is the
    /// cut mark and not a picker's.
    pub cut: bool,
}

thread_local! {
    static DRAWN: RefCell<Option<Vec<Drawn>>> = const { RefCell::new(None) };
}

/// Duplicate IDs Dear ImGui counted (`Headless::id_conflicts`): two visible
/// items hashing to one ID act as one, so each is a failure. Players run
/// with `ConfigDebugHighlightIdConflicts` off; this gate stands in for it.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_id_conflicts(notes: &[String]) -> Vec<String> {
    notes.iter().map(|n| format!("conflicting ID: {n}")).collect()
}

/// Kinds listed with nothing in them (`...  (0)`) while **Show empty
/// kinds** is off.
#[cfg_attr(not(test), allow(dead_code))]
#[cfg(feature = "native")]
pub fn check_empty_kinds(items: &[crate::probe::Item], show_empty: bool) -> Vec<String> {
    if show_empty {
        return Vec::new();
    }
    items
        .iter()
        .filter(|i| visible(&i.label).trim_end().ends_with("  (0)"))
        .map(|i| format!("{:?} is listed with Show empty kinds off", i.label))
        .collect()
}

/// Start recording this frame's controls (the headless frames,
/// beside `probe::begin`); the real window never records.
pub fn begin() {
    #[cfg(all(test, feature = "native"))]
    FORMS.with_borrow_mut(|a| *a = FormAudit::default());
    DRAWN.with(|d| *d.borrow_mut() = Some(Vec::new()));
    overlay::begin();
}

#[cfg(all(test, feature = "native"))]
#[derive(Clone, Debug, Default)]
pub(crate) struct FormAudit {
    /// Window, label, label right, allocated field edges and actual group edges.
    pub rows: Vec<(String, String, f32, [f32; 2], [f32; 2])>,
    pub errors: Vec<String>,
}

#[cfg(all(test, feature = "native"))]
impl FormAudit {
    pub(crate) fn assert_aligned(&self) {
        assert!(self.errors.is_empty(), "error on opening: {:?}", self.errors);
        let mut grids = std::collections::HashMap::new();
        for (window, label, right, edges, actual) in &self.rows {
            let grid = grids.entry(window).or_insert((*right, *edges));
            assert_eq!(*grid, (*right, *edges), "{window}: {label} moved off the form grid");
            assert!((actual[0] - edges[0]).abs() <= 1.0 && actual[1] <= edges[1] + 1.0,
                "{window}: {label} extends outside the field column: {actual:?} vs {edges:?}");
        }
    }
}

#[cfg(all(test, feature = "native"))]
thread_local! {
    static FORMS: RefCell<FormAudit> = RefCell::new(FormAudit::default());
}

#[cfg(all(test, feature = "native"))]
pub(super) fn form_row(label: &str, right: f32, edges: [f32; 2], min: [f32; 2], max: [f32; 2]) {
    FORMS.with_borrow_mut(|a| a.rows.push((crate::probe::current_window(), label.into(), right, edges, [min[0], max[0]])));
}

#[cfg(all(test, feature = "native"))]
pub(super) fn form_error(why: &str) {
    FORMS.with_borrow_mut(|a| a.errors.push(why.into()));
}

#[cfg(all(test, feature = "native"))]
pub(crate) fn forms() -> FormAudit {
    FORMS.with_borrow(Clone::clone)
}

/// The controls drawn since [`begin`].
pub fn drawn() -> Vec<Drawn> {
    DRAWN.with(|d| d.borrow().clone().unwrap_or_default())
}

pub(crate) fn record(kind: Kind, label: &str) {
    record_shown(kind, label, visible(label));
}

pub(crate) fn record_shown(kind: Kind, label: &str, shown: &str) {
    #[cfg(test)]
    if !matches!(kind, Kind::Readout | Kind::Breadcrumb) {
        crate::ui::kit::tips::owed(label);
    }
    DRAWN.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            let cut = overlay::was_cut(shown);
            v.push(Drawn {
                kind,
                label: label.to_owned(),
                shown: shown.to_owned(),
                #[cfg(feature = "native")]
                window: crate::probe::current_window(),
                #[cfg(not(feature = "native"))]
                window: Default::default(),
                cut,
            });
        }
    });
}

/// The windows whose every labelled widget must be one of the kinds: the
/// Bench header and the Map home's rail of tools.
pub const CHROME: [&str; 2] = ["##bench-head", "##side-rail"];

/// What a label shows: the part before its `##` id.
#[cfg_attr(not(test), allow(dead_code))]
pub fn visible(label: &str) -> &str {
    label.split("##").next().unwrap_or(label).trim()
}

/// The name two controls must not share: the visible text without its
/// mark, cut before a count, in lower case. Empty for an icon.
#[cfg_attr(not(test), allow(dead_code))]
fn name(label: &str) -> String {
    let v = visible(label).trim_end_matches(CHEVRON).trim_end_matches(ELLIPSIS);
    let cut = v.find(|c: char| c == '(' || c.is_ascii_digit()).unwrap_or(v.len());
    let n = v[..cut].trim().to_lowercase();
    if n.chars().any(|c| c.is_alphabetic()) { n } else { String::new() }
}

/// What breaks the grammar in a drawn frame: a control whose look is not
/// its kind's, a labelled widget of [`CHROME`] drawn without a kind, and
/// two controls with one name.
#[cfg_attr(not(test), allow(dead_code))]
#[cfg(feature = "native")]
pub fn check(items: &[crate::probe::Item], drawn: &[Drawn]) -> Vec<String> {
    let mut out = Vec::new();
    for d in drawn {
        let v = d.shown.as_str();
        let menu = v.ends_with(CHEVRON);
        let picker = v.ends_with(ELLIPSIS);
        // A label cut to fit ends in the ellipsis too; only there.
        let stray_ellipsis = if d.cut { v.trim_end_matches(ELLIPSIS).contains(ELLIPSIS) } else { v.contains(ELLIPSIS) };
        let wrong = match d.kind {
            Kind::Menu => (!menu).then_some("a menu ends in its chevron mark"),
            Kind::Picker => (!picker).then_some("a picker ends in …"),
            Kind::Tool | Kind::Readout => None,
            _ if menu || stray_ellipsis => Some("only a menu has the chevron mark and only a picker the ellipsis"),
            _ => None,
        };
        let wrong = wrong.or((v.contains("...") || v.contains('<') && v.contains('>') && d.kind != Kind::Readout)
            .then_some("no ASCII ... and no < x > arrows"));
        if let Some(why) = wrong {
            out.push(format!("{:?} {:?} in {}: {why}", d.kind, d.label, d.window));
        }
    }
    for i in items {
        if !CHROME.contains(&i.window.as_str()) || visible(&i.label).is_empty() {
            continue;
        }
        if !drawn.iter().any(|d| d.window == i.window && d.label == i.label) {
            out.push(format!("{:?} in {} is drawn without a kind (use ui::kit)", i.label, i.window));
        }
    }
    let mut seen: Vec<(String, &Drawn)> = Vec::new();
    // Breadcrumbs name assets: two open tags can share a leaf name.
    for d in drawn.iter().filter(|d| !matches!(d.kind, Kind::Readout | Kind::Tool | Kind::Breadcrumb)
        // The Open level picker's game tabs are the games' names, which differ by a number.
        && !d.label.contains("###here-tabs-")) {
        let n = name(&d.shown);
        if n.is_empty() {
            continue;
        }
        match seen.iter().find(|(m, e)| *m == n && e.label != d.label) {
            Some((_, e)) => out.push(format!(
                "{:?} and {:?} share the name {n:?} ({:?} {} in {}, {:?} {} in {})",
                e.shown, d.shown, e.kind, e.label, e.window, d.kind, d.label, d.window
            )),
            None => seen.push((n, d)),
        }
    }
    out
}

/// The labels of a drawn frame (the items the probe saw and the controls
/// drawn, ids cut) with a character neither Inter nor the icon font has:
/// Dear ImGui draws a "?" for it.
#[cfg_attr(not(test), allow(dead_code))]
#[cfg(feature = "native")]
pub fn check_glyphs(items: &[crate::probe::Item], drawn: &[Drawn]) -> Vec<String> {
    let mut out = Vec::new();
    let labels = items
        .iter()
        .map(|i| (i.label.as_str(), i.window.as_str()))
        .chain(drawn.iter().map(|d| (d.label.as_str(), d.window.as_str())));
    for (label, window) in labels {
        let missing = crate::theme::missing_glyphs(visible(label));
        let finding = format!("{:?} in {window} has glyphs the font lacks: {missing:?}", visible(label));
        if !missing.is_empty() && !out.contains(&finding) {
            out.push(finding);
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;
    use super::overlay::{OverlayText, check_overlay};

    /// A rect as (x, y, w, h); the right and bottom edges are the sums.
    fn rect(x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [x, y, x + w, y + h]
    }

    fn d(kind: Kind, label: &str, window: &str) -> Drawn {
        Drawn { kind, label: label.into(), shown: visible(label).into(), window: window.into(), cut: false }
    }

    fn item(label: &str, window: &str) -> crate::probe::Item {
        crate::probe::Item { label: label.into(), window: window.into(), ..Default::default() }
    }

    #[cfg(feature = "native")]
    #[test]
    fn text_with_a_glyph_the_font_lacks_is_found() {
        let t = |text: &str| OverlayText { text: text.into(), rect: [0.0, 0.0, 10.0, 0.0 + 10.0] };
        assert!(check_overlay(&[t("Grid 1 u")], None).is_empty());
        assert!(check_overlay(&[t(&format!("name{ELLIPSIS}"))], None).is_empty(), "the cut mark is in the font");
        assert_eq!(check_overlay(&[t("cut\u{2025}")], None).len(), 1);
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_label_with_a_glyph_the_font_lacks_is_found() {
        let items = [item("Fine \u{2026}###a", "bar"), item("Cut\u{2025}###b", "bar"), item("\u{e408}", "bar")];
        assert_eq!(check_glyphs(&items, &[]).len(), 1);
    }

    #[test]
    fn a_handle_under_a_label_is_found_but_two_handles_are_not() {
        let r = |x: f32, y: f32| [x, y, x + 8.0, y + 8.0];
        let handle = |rect| OverlayText { text: format!("{}face handle", overlay::BLOCK), rect };
        let label = OverlayText { text: "stand 72 u".into(), rect: rect(0.0, 0.0, 60.0, 14.0) };
        assert_eq!(check_overlay(&[label.clone(), handle(r(20.0, 4.0))], None).len(), 1);
        assert!(check_overlay(&[handle(r(0.0, 0.0)), handle(r(2.0, 2.0))], None).is_empty());
    }

    #[test]
    fn overlapping_world_text_and_empty_kinds_are_found() {
        // Rects as (x, y, w, h), so no four-number array reads as a colour.
        let r = |x: f32, y: f32, w: f32, h: f32| [x, y, x + w, y + h];
        let t = |text: &str, rect: [f32; 4]| OverlayText { text: text.into(), rect };
        let picture = Some(r(0.0, 0.0, 200.0, 200.0));
        let texts = [t("warthog 150 u", r(10.0, 10.0, 80.0, 14.0)), t("crouch 50 u", r(10.0, 18.0, 70.0, 14.0)), t("far", r(10.0, 100.0, 30.0, 14.0))];
        let found = check_overlay(&texts, picture);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(check_overlay(&[t("wide", r(0.0, 0.0, 300.0, 10.0))], picture).len(), 1);
        let rows = [item("\u{f1b2}  Volumes  (0)", "outliner"), item("Scenery  (2)", "outliner")];
        assert_eq!(check_empty_kinds(&rows, false).len(), 1);
        assert!(check_empty_kinds(&rows, true).is_empty());
    }

    #[test]
    fn a_frame_in_the_grammar_has_no_findings() {
        let drawn = [
            d(Kind::Tool, "\u{e151}##bar-studio", "##bench-head"),
            d(Kind::Menu, "Maps \u{25be}###bar-menu-maps", "##bench-head"),
            d(Kind::Menu, "Modes \u{25be}###bar-menu-modes", "##bench-head"),
            d(Kind::Menu, "Unsaved content package \u{25be}###bar-writes", "##bench-head"),
            d(Kind::Menu, "Example level \u{25be}###link-pill", "##bench-head"),
            d(Kind::Tab, "Tag data###lens-primary", "##bench-head"),
            d(Kind::Tab, "Changes###lens-changes", "##bench-head"),
            d(Kind::Readout, "EDITS GO TO scratch", "##bench-head"),
        ];
        let items: Vec<_> = drawn.iter().filter(|x| x.kind != Kind::Readout).map(|x| item(&x.label, &x.window)).collect();
        assert_eq!(check(&items, &drawn), Vec::<String>::new());
    }

    #[test]
    fn the_check_finds_a_wrong_look_a_control_without_a_kind_and_a_shared_name() {
        let drawn = [
            d(Kind::Action, "Find...###find", "##bench-head"),
            d(Kind::Tab, "Packages \u{25be}###tab", "##bench-head"),
            d(Kind::Menu, "Package###package", "##bench-head"),
            d(Kind::Picker, "Level###level", "##bench-head"),
            d(Kind::Tab, "Packages###lens", "##bench-head"),
            d(Kind::Menu, "Packages (10 on) \u{25be}###bar-packages", "##bench-head"),
        ];
        let items = [item("New...###new", "##side-rail"), item("##hidden", "##bench-head")];
        let found = check(&items, &drawn);
        let has = |s: &str| found.iter().any(|f| f.contains(s));
        assert!(has("Find...###find"), "{found:?}");
        assert!(has("\"Packages \u{25be}###tab\" in ##bench-head: only a menu"), "{found:?}");
        assert!(has("a menu ends in"), "{found:?}");
        assert!(has("a picker ends in"), "{found:?}");
        assert!(has("New...###new\" in ##side-rail is drawn without a kind"), "{found:?}");
        assert!(has("share the name \"packages\""), "{found:?}");
        // A menu's ▾ is drawn, not in its Dear ImGui label: what shows counts.
        let drawn_mark = Drawn { shown: "Levels \u{25be}".into(), ..d(Kind::Menu, "Levels###levels", "##bench-head") };
        assert_eq!(check(&[item("Levels###levels", "##bench-head")], &[drawn_mark]), Vec::<String>::new());
        assert!(!has("##hidden"), "{found:?}");
    }

}
