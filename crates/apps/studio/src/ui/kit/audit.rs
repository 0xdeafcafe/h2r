//! Control labels and kinds for the headless interface checks.

use std::cell::RefCell;

use super::overlay;
use super::row::RowGrid;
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
    row: Option<RowSample>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RowSample {
    grid: RowGrid,
    top: f32,
    bottom: f32,
    whole_list: bool,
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

/// Items in a layout box may run past it only along its scrolling axis.
#[cfg(all(test, feature = "native"))]
pub(crate) fn check_contained<'a>(
    items: impl IntoIterator<Item = &'a crate::probe::Item>,
    bounds: [f32; 4],
    scroll_axis: Option<usize>,
) -> Vec<String> {
    let mut findings = Vec::new();
    for item in items {
        let outside = (0..2).any(|axis| {
            Some(axis) != scroll_axis
                && (item.rect[axis] < bounds[axis] - 1.0 || item.rect[axis + 2] > bounds[axis + 2] + 1.0)
        });
        if outside {
            findings.push(format!("{:?} at {:?} is outside {:?}", item.label, item.rect, bounds));
        }
    }
    findings
}

/// Start recording this frame's controls (the headless frames,
/// beside `probe::begin`); the real window never records.
pub fn begin() {
    #[cfg(test)]
    FORMS.with_borrow_mut(|a| *a = FormAudit::default());
    DRAWN.with(|d| *d.borrow_mut() = Some(Vec::new()));
    overlay::begin();
}

#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(crate) struct FormAudit {
    /// Window, label, label right, allocated field edges and actual group edges.
    pub rows: Vec<(String, String, f32, [f32; 2], [f32; 2])>,
    pub errors: Vec<String>,
}

#[cfg(test)]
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

#[cfg(test)]
thread_local! {
    static FORMS: RefCell<FormAudit> = RefCell::new(FormAudit::default());
}

#[cfg(test)]
pub(super) fn form_row(label: &str, right: f32, edges: [f32; 2], min: [f32; 2], max: [f32; 2]) {
    FORMS.with_borrow_mut(|a| a.rows.push((crate::probe::current_window(), label.into(), right, edges, [min[0], max[0]])));
}

#[cfg(test)]
pub(super) fn form_error(why: &str) {
    FORMS.with_borrow_mut(|a| a.errors.push(why.into()));
}

#[cfg(test)]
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

/// A menu under a control that is drawn and has said what it does: the menu
/// owes no tooltip of its own.
pub(crate) fn record_menu_of_told(label: &str, shown: &str) {
    record_item(Kind::Menu, label, shown, || None);
}

pub(crate) fn record_shown(kind: Kind, label: &str, shown: &str) {
    #[cfg(test)]
    if !matches!(kind, Kind::Readout | Kind::Breadcrumb) {
        crate::ui::kit::tips::owed(label);
    }
    record_item(kind, label, shown, || None);
}

fn record_item(kind: Kind, label: &str, shown: &str, sample: impl FnOnce() -> Option<RowSample>) {
    DRAWN.with(|d| {
        if let Some(v) = d.borrow_mut().as_mut() {
            let row = sample();
            let cut = row.is_none() && overlay::was_cut(shown);
            v.push(Drawn {
                kind,
                label: label.to_owned(),
                shown: shown.to_owned(),
                #[cfg(feature = "native")]
                window: crate::probe::current_window(),
                #[cfg(not(feature = "native"))]
                window: Default::default(),
                cut,
                row,
            });
        }
    });
}

/// Record the coordinates used to paint, including blank slots. Keep them
/// with the frame so checking a saved frame cannot read a later layout.
pub(super) fn row(ui: &dear_imgui_rs::Ui, label: &str, grid: RowGrid, top: f32, height: f32) {
    record_item(Kind::Readout, label, "", || {
        Some(RowSample { grid, top, bottom: top + height, whole_list: super::row::Rows::here(ui).is_some() })
    });
}

/// Record the slots of the visible row rather than the width of its words.
pub(super) fn list_row(label: &str, rect: [f32; 4], grid: RowGrid, arrow: bool, icon: bool) {
    let left = rect[0];
    let mut metrics = [("name_inset", grid.name - left), ("right_gap", rect[2] - grid.end), ("", 0.0), ("", 0.0)];
    let mut count = 2;
    if arrow {
        metrics[count] = ("arrow_inset", grid.arrow - left);
        count += 1;
    }
    if icon {
        metrics[count] = ("icon_inset", grid.icon - left);
        count += 1;
    }
    crate::paint_probe::structure("list-row", label, rect, &metrics[..count]);
}

/// A declared list can include section breaks and clipped ranges. In a
/// general-purpose pane compare consecutive rows, stopping at other content.
fn check_rows(drawn: &[Drawn]) -> Vec<String> {
    let mut groups = std::collections::HashMap::new();
    let mut findings = Vec::new();
    for (d, row) in drawn.iter().filter_map(|d| d.row.map(|r| (d, r))) {
        let (first, grid, bottom) = groups.entry(&d.window).or_insert((d, row.grid, row.top));
        if !row.whole_list && (row.top - *bottom).abs() > 0.5 {
            (*first, *grid) = (d, row.grid);
        }
        *bottom = row.bottom;
        let here = row.grid;
        // A root has no arrow before its icon. Normalise both sets of
        // columns for their depth, at the pitch this width takes, before
        // checking the shared left edge.
        let list = RowGrid { branch: grid.branch || here.branch, ..*grid };
        let base = list.beside(grid.level);
        let nested = list.beside(here.level);
        // One with no picture has its name where the picture would be.
        let bare = |g: &RowGrid| (g.name - g.icon).abs() < 0.5;
        let named = if bare(grid) || bare(&here) { here.name } else { grid.name - base.name + nested.name };
        for (column, expected, actual) in [
            ("arrow", grid.arrow - base.arrow + nested.arrow, here.arrow),
            ("icon", grid.icon - base.icon + nested.icon, here.icon),
            ("name", named, here.name),
            ("value", grid.value, here.value),
            ("action", grid.action, here.action),
            ("right edge", grid.end, here.end),
        ] {
            if (actual - expected).abs() > 0.5 {
                findings.push(format!(
                    "row {:?} in {} disagrees with {:?} on the {column} column (x {actual}, expected {expected})",
                    d.label, d.window, first.label,
                ));
                break;
            }
        }
    }
    findings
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
/// two controls with one name. Rows also agree on the columns of their list.
#[cfg_attr(not(test), allow(dead_code))]
#[cfg(feature = "native")]
pub fn check(items: &[crate::probe::Item], drawn: &[Drawn]) -> Vec<String> {
    let mut out = check_rows(drawn);
    for d in drawn.iter().filter(|d| d.row.is_none()) {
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
        .chain(drawn.iter().filter(|d| d.row.is_none()).map(|d| (d.label.as_str(), d.window.as_str())));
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

    #[test]
    fn row_grid_reports_each_column_and_keeps_lists_separate() {
        let sample = |window: &str, grid: RowGrid| Drawn {
            row: Some(RowSample { grid, top: 0.0, bottom: 20.0, whole_list: true }),
            ..d(Kind::Readout, "row", window)
        };
        let root = RowGrid::at(4.0, 224.0, 0, 20.0);
        let child = RowGrid::at(4.0, 224.0, 2, 20.0);
        let rows = |grid| [sample("Level", root), sample("Library", RowGrid::at(10.0, 360.0, 1, 0.0)), sample("Level", grid)];
        assert!(check_rows(&rows(child)).is_empty());
        for (column, bad) in [
            ("arrow", RowGrid { arrow: child.arrow + 1.0, ..child }),
            ("icon", RowGrid { icon: child.icon - 2.0, ..child }),
            ("name", RowGrid { name: child.name + 4.0, ..child }),
            ("value", RowGrid { value: child.value + 20.0, ..child }),
            ("action", RowGrid { action: child.action + 1.0, ..child }),
            ("right edge", RowGrid { end: child.end - 12.0, ..child }),
        ] {
            let findings = check_rows(&rows(bad));
            assert_eq!(findings.len(), 1);
            assert!(findings[0].contains(column), "{findings:?}");
        }
        let no_slot = RowGrid::at(4.0, 224.0, 2, 0.0);
        assert!(!check(&[], &rows(no_slot)).is_empty());
    }

    #[test]
    fn row_grid_nested_eyes_and_values_hold_with_and_without_a_scrollbar_in_both_themes() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::theme::{self, Theme};
        use crate::ui::kit::{icon::Icon, row::{Row, Rows}, tokens::size};
        use dear_imgui_rs::Condition;

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 380.0], 1.0) else { return };
        let long = "A description that only fits in the wide pane";
        for theme in [Theme::Dark, Theme::Light] {
            let _shot = theme::photograph(theme);
            for width in [232.0, 480.0] {
                let mut baseline = None;
                let mut saw_bar = false;
                let mut saw_clear = false;
                // ImGui determines the scrollbar from the preceding frame.
                for extra in [false, false, true, true, false, false] {
                    let mut edge = 0.0;
                    let mut scrolls = false;
                    h.draw(|ui| {
                        ui.window("Rows###row-grid-host")
                            .position([12.0, 12.0], Condition::Always)
                            .size([560.0, 300.0], Condition::Always)
                            .build(|| {
                                edge = ui.cursor_screen_pos()[0];
                                Rows::default().rooted().actions().scroll(ui, "##grid-rows", [width, 140.0], || {
                                    scrolls = ui.scroll_max_y() > 0.0;
                                    saw_bar |= scrolls;
                                    saw_clear |= !scrolls;
                                    Row::new("root", "Level").tree(0, None).icon(Icon::Level).note("125").show(ui);
                                    Row::new("branch", "Scenery").tree(1, Some(true)).icon(Icon::Crate).note("11").eye(true, "Hide", "Hide scenery").show(ui);
                                    Row::new("fog", "Fog").tree(1, None).icon(Icon::Fog).note("you see 150 units").show(ui);
                                    Row::new("child", "A long name of a placement inside a fold").tree(2, None).note("42").show(ui);
                                    Row::new("hidden", "Mist").tree(2, None).swatch([0.5; 3]).eye(false, "Show", "Show mist").note("7").show(ui);
                                    Row::new("note", "Sky").tree(1, None).note(long).show(ui);
                                    if extra {
                                        ui.dummy([1.0, 100.0]);
                                    }
                                });
                            });
                    }).unwrap();
                    let grids: Vec<_> = h.controls.iter().filter_map(|d| d.row.map(|r| r.grid)).collect();
                    assert_eq!(grids.len(), 6);
                    assert_eq!(grids[0].icon, edge + super::super::row::row_inset());
                    assert_eq!(grids[1].arrow, grids[0].icon);
                    // A narrow pane takes the levels closer together.
                    assert!(grids[3].arrow > grids[1].arrow && grids[3].arrow <= grids[1].icon);
                    // With room, a level is one indent further in, as drawn.
                    assert!(width < 300.0 || grids[3].arrow == grids[1].arrow + size::INDENT);
                    assert_eq!(grids[3].name, grids[3].icon, "with no picture its name starts where one would");
                    assert_eq!(grids[4].name, grids[4].icon + size::ICON + super::super::tokens::space::icon());
                    assert_eq!(grids[1].end - grids[1].action, size::row());
                    assert!(check_rows(&h.controls).is_empty());
                    assert!(crate::probe::says("grid-rows", "you see 150 units"));
                    assert!(crate::probe::says("grid-rows", "42"));
                    // The name is read first: a long note is whole only where there is room.
                    assert!(crate::probe::says("grid-rows", "Sky"));
                    assert_eq!(crate::probe::says("grid-rows", long), width > 300.0);
                    // A row ends as far from its pane's edge as it is drawn, or from
                    // the scrollbar while there is one. Nothing else of it moves.
                    let bar = if scrolls { theme::SCROLLBAR_W } else { 0.0 };
                    let whole = grids[0];
                    assert_eq!(whole.end, edge + width - bar - super::super::tokens::space::WORD);
                    let whole = RowGrid { value: whole.value + bar, action: whole.action + bar, end: whole.end + bar, ..whole };
                    assert_eq!(*baseline.get_or_insert(whole), whole);
                }
                assert!(saw_bar && saw_clear);
            }
        }
    }

    /// A rect as (x, y, w, h); the right and bottom edges are the sums.
    fn rect(x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [x, y, x + w, y + h]
    }

    fn d(kind: Kind, label: &str, window: &str) -> Drawn {
        Drawn { kind, label: label.into(), shown: visible(label).into(), window: window.into(), cut: false, row: None }
    }

    fn item(label: &str, window: &str) -> crate::probe::Item {
        crate::probe::Item { label: label.into(), window: window.into(), ..Default::default() }
    }

    #[test]
    fn a_scrolling_strip_keeps_its_rows_across_the_box() {
        let mut row = item("Preview", "Strip");
        let bounds = rect(120.0, 0.0, 100.0, 200.0);
        row.rect = rect(125.0, 180.0, 90.0, 40.0);
        assert!(check_contained([&row], bounds, Some(1)).is_empty());
        assert_eq!(check_contained([&row], bounds, None).len(), 1);
        row.rect = rect(0.0, 20.0, 90.0, 40.0);
        assert_eq!(check_contained([&row], bounds, Some(1)).len(), 1);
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
