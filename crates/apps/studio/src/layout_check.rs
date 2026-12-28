//! Geometry checks on a drawn frame (docs/apps/studio/ui-quality-gate.md):
//! from the labelled widgets and windows [`probe`](crate::probe) recorded,
//! what overlaps, what is cut off and what cannot be reached. The UI quality
//! gate runs them over every panel's fixtures at compact and normal sizes
//! and 1x and 2x (`headless::gate`), and `shell.capture` answers them for
//! the state the window is in.
//!
//! | Finding | A labelled widget that |
//! | --- | --- |
//! | [`Kind::Overlap`] | partly covers another in its window, neither holding the other (a button over a label) |
//! | [`Kind::Clipped`] | is cut by its window's edge where the window cannot scroll that way, or by the screen's |
//! | [`Kind::Unreachable`] | lies wholly outside its window or the screen where nothing scrolls it into view |
//! | [`Kind::Outside`] | sits in a child window and is cut or hidden by a panel around it that cannot scroll that way |
//! | [`Kind::TextCut`] | is narrower than its own label's text, so the text is cut off |
//! | [`Kind::Narrow`] | is narrower than [`MIN_WIDTH`]: squeezed past use |
//!
//! A widget that holds another (a row and the buttons in it) is not an
//! overlap. Widgets that scroll out of a window that scrolls are not
//! findings: the scroll reaches them.
//!
//! [`check`] finds the first three; `shell.capture` answers them.
//! [`check_items`] and [`check_text`] find the other three for the gate and
//! the frame's screens (`headless::gate`, `headless::frame_shots`).

use crate::probe::{Cut, GraphHit, Item, Window};

/// What a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Overlap,
    Clipped,
    Unreachable,
    Outside,
    TextCut,
    Narrow,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Overlap => "overlap",
            Kind::Clipped => "clipped",
            Kind::Unreachable => "unreachable",
            Kind::Outside => "outside",
            Kind::TextCut => "text-cut",
            Kind::Narrow => "narrow",
        }
    }
}

/// One thing wrong with a frame's geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: Kind,
    /// The window the widget is in, by name.
    pub window: String,
    /// The widget's label.
    pub item: String,
    /// The other widget, for an overlap; the panel, for [`Kind::Outside`].
    pub other: Option<String>,
    pub rect: [f32; 4],
}

impl Finding {
    /// One line: kind, window, widget (and the other), rectangle.
    pub fn line(&self) -> String {
        let other = self
            .other
            .as_deref()
            .map(|o| match self.kind {
                Kind::Outside => format!(" outside panel {o:?}"),
                _ => format!(" over {o:?}"),
            })
            .unwrap_or_default();
        format!(
            "{} in {:?}: {:?}{other} at [{:.0} {:.0} {:.0} {:.0}]",
            self.kind.id(),
            self.window,
            self.item,
            self.rect[0],
            self.rect[1],
            self.rect[2],
            self.rect[3],
        )
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": self.kind.id(),
            "window": self.window,
            "item": self.item,
            "other": self.other,
            "rect": self.rect,
        })
    }
}

/// How far (points) a window's content may run past its edge, with no way
/// to scroll, before it counts: padding and rounding.
pub const OVERFLOW: f32 = 4.0;

/// How far (points) a widget may stick out, or two overlap, before it
/// counts: Dear ImGui's own 1 px borders and rounding.
pub const SLOP: f32 = 2.0;

/// How far two widgets may overlap in x and y before it counts: the theme's
/// item spacing (`theme.rs`, 8 by 6), as a selectable's hit area grows by
/// half of it on each side, so neighbours in a row overlap by it.
pub const SPACING: [f32; 2] = [8.0, 6.0];

/// The narrowest (points) a widget may be: less than one glyph and its
/// padding, so a field or button squeezed to it shows nothing usable.
pub const MIN_WIDTH: f32 = 12.0;

fn size(r: [f32; 4]) -> [f32; 2] {
    [r[2] - r[0], r[3] - r[1]]
}

fn holds(outer: [f32; 4], inner: [f32; 4]) -> bool {
    inner[0] >= outer[0] - SLOP
        && inner[1] >= outer[1] - SLOP
        && inner[2] <= outer[2] + SLOP
        && inner[3] <= outer[3] + SLOP
}

/// How far two rectangles overlap in x and y; negative or zero when they
/// do not.
fn depth(a: [f32; 4], b: [f32; 4]) -> [f32; 2] {
    [
        a[2].min(b[2]) - a[0].max(b[0]),
        a[3].min(b[3]) - a[1].max(b[1]),
    ]
}

/// The findings in a frame of `display` points drawn with `items` in
/// `windows`.
pub fn check(items: &[Item], windows: &[Window], display: [f32; 2]) -> Vec<Finding> {
    let screen = [0.0, 0.0, display[0], display[1]];
    let mut out = Vec::new();
    let finding = |kind, i: &Item, other: Option<&Item>| Finding {
        kind,
        window: i.window.clone(),
        item: i.label.clone(),
        other: other.map(|o| o.label.clone()),
        rect: i.rect,
    };
    // A window reports itself as an item, title bar and all: not a widget
    // in it. Nor is a widget with no area.
    let shown = |i: &&Item| i.label != i.window && size(i.rect).iter().all(|&s| s > 0.0);
    let items: Vec<&Item> = items.iter().filter(shown).collect();
    // Content past the edge of a window that cannot scroll: ImGui draws
    // none of it, so no widget of it is seen, but the window knows.
    for w in windows.iter().filter(|w| w.no_scroll && !w.transient) {
        if (0..2).any(|axis| w.scroll_max[axis] > OVERFLOW) {
            out.push(Finding {
                kind: Kind::Unreachable,
                window: w.name.clone(),
                item: "(content past the window's edge)".into(),
                other: None,
                rect: w.inner,
            });
        }
    }
    for (n, i) in items.iter().enumerate() {
        let w = windows.iter().find(|w| w.name == i.window);
        // The window's content area; a window we have no rectangle of is
        // judged by the screen alone.
        let area = match w {
            Some(w) if w.inner[2] > w.inner[0] && w.inner[3] > w.inner[1] => Some(w),
            _ => None,
        };
        let mut cut = false;
        let mut out_of_reach = false;
        // The part of the widget a scroll could put on show.
        let mut eff = i.rect;
        if let Some(w) = area {
            for axis in 0..2 {
                let (lo, hi) = (w.inner[axis], w.inner[axis + 2]);
                let (a, b) = (i.rect[axis], i.rect[axis + 2]);
                if w.scrolls(axis) {
                    // Scrolled out of view: the scroll reaches it.
                    eff[axis] = a.max(lo);
                    eff[axis + 2] = b.min(hi);
                } else if b <= lo + SLOP || a >= hi - SLOP {
                    out_of_reach = true;
                } else if a < lo - SLOP || b > hi + SLOP {
                    cut = true;
                }
            }
        }
        if !out_of_reach && size(eff).iter().all(|&s| s > 0.0) && !holds(screen, eff) {
            let d = depth(eff, screen);
            if d[0] <= SLOP || d[1] <= SLOP {
                out_of_reach = true;
            } else {
                cut = true;
            }
        }
        if out_of_reach {
            out.push(finding(Kind::Unreachable, i, None));
        } else if cut {
            out.push(finding(Kind::Clipped, i, None));
        }
        // Overlaps with the widgets after it in its window.
        for j in &items[n + 1..] {
            // Two that are where they should be are as near as they should be.
            if i.exact && j.exact {
                continue;
            }
            if j.window != i.window || holds(i.rect, j.rect) || holds(j.rect, i.rect) {
                continue;
            }
            // A drawn port straddles the edge of its own card or preview.
            if matches!(
                (i.graph_hit, j.graph_hit),
                (Some(GraphHit::Port(a)), Some(GraphHit::Card(b)))
                    | (Some(GraphHit::Card(a)), Some(GraphHit::Port(b))) if a == b
            ) {
                continue;
            }
            let d = depth(i.rect, j.rect);
            if d[0] > SPACING[0] && d[1] > SPACING[1] {
                out.push(finding(Kind::Overlap, i, Some(j)));
            }
        }
    }
    out
}

/// A widget the checks judge: not a window reporting itself, and with area.
fn is_widget(i: &Item) -> bool {
    i.label != i.window && size(i.rect).iter().all(|&s| s > 0.0)
}

/// Dear ImGui's own parts (`#SCROLLY`, `#CLOSE`, `#COLLAPSE`): one `#`
/// then a name, which no label of Studio's starts with.
fn is_internal(label: &str) -> bool {
    label.starts_with('#') && !label.starts_with("##")
}

/// The text a widget's label shows: what comes before `##`, as Dear ImGui
/// draws it. `None` for a label that shows nothing.
pub fn visible_text(label: &str) -> Option<&str> {
    if is_internal(label) {
        return None;
    }
    let text = label.split("##").next().unwrap_or_default();
    (!text.trim().is_empty()).then_some(text)
}

/// The windows around a child window, nearest first: Dear ImGui names a
/// child `<parent>/<name>_<id>`, so each `/` ends an ancestor's name.
fn ancestors<'a>(name: &'a str, windows: &'a [Window]) -> impl Iterator<Item = &'a Window> + 'a {
    let mut ends: Vec<usize> = name.match_indices('/').map(|(n, _)| n).collect();
    ends.reverse();
    ends.into_iter().filter_map(move |n| {
        windows
            .iter()
            .find(|w| w.name == name[..n] && w.inner[2] > w.inner[0] && w.inner[3] > w.inner[1])
    })
}

/// The panel findings [`check`] leaves out: a widget of a child window cut
/// or hidden by a panel around it ([`Kind::Outside`]), and a widget
/// narrower than [`MIN_WIDTH`] ([`Kind::Narrow`]).
///
/// Only the part of a widget its own window shows is held against the
/// panels around it: what the window itself cuts, [`check`] reports, and
/// what a window scrolls out of view, the scroll reaches. A panel that
/// scrolls along an axis carries its children with it on that axis.
pub fn check_items(items: &[Item], windows: &[Window]) -> Vec<Finding> {
    let mut out = Vec::new();
    for i in items.iter().filter(|i| is_widget(i)) {
        let s = size(i.rect);
        // A splitter or a rule is thin on purpose; a squeezed field or
        // button is a line high.
        if !i.exact && !is_internal(&i.label) && s[0] < MIN_WIDTH && s[1] < 4.0 * MIN_WIDTH {
            out.push(Finding {
                kind: Kind::Narrow,
                window: i.window.clone(),
                item: i.label.clone(),
                other: None,
                rect: i.rect,
            });
        }
        // The part its own window shows.
        let mut eff = i.rect;
        if let Some(w) = windows
            .iter()
            .find(|w| w.name == i.window && w.inner[2] > w.inner[0] && w.inner[3] > w.inner[1])
        {
            for axis in 0..2 {
                eff[axis] = eff[axis].max(w.inner[axis]);
                eff[axis + 2] = eff[axis + 2].min(w.inner[axis + 2]);
            }
        }
        for p in ancestors(&i.window, windows) {
            if size(eff).iter().any(|&s| s <= 0.0) {
                break;
            }
            let mut outside = false;
            for axis in 0..2 {
                let (lo, hi) = (p.inner[axis], p.inner[axis + 2]);
                if p.scrolls(axis) {
                    eff[axis] = eff[axis].max(lo);
                    eff[axis + 2] = eff[axis + 2].min(hi);
                } else if eff[axis] < lo - SLOP || eff[axis + 2] > hi + SLOP {
                    outside = true;
                }
            }
            if outside {
                out.push(Finding {
                    kind: Kind::Outside,
                    window: i.window.clone(),
                    item: i.label.clone(),
                    other: Some(p.name.clone()),
                    rect: i.rect,
                });
                break;
            }
        }
    }
    out
}

/// The room an item has for its words: its width, or its height when they
/// read downwards.
fn along(i: &Item) -> f32 {
    size(i.rect)[usize::from(i.down)]
}

/// Whether words the kit shortened on purpose are right: what is left of
/// them fits the widget, and its tooltip says them in full.
fn shortened_well(i: &Item, cut: &Cut) -> bool {
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    cut.width <= along(i) + SLOP && one_line(&i.tip).contains(&one_line(&cut.whole))
}

/// Widgets narrower than the text their label shows ([`Kind::TextCut`]).
/// `width_of` measures a text in the frame's font, in points; a text it
/// cannot measure is not judged. Words the kit says it shortened
/// ([`crate::probe::cut_last_item`]) are held to [`shortened_well`] instead.
pub fn check_text(items: &[Item], width_of: impl Fn(&str) -> Option<f32>) -> Vec<Finding> {
    items
        .iter()
        .filter(|i| is_widget(i) && !i.exact)
        .filter_map(|i| {
            let cut = match &i.cut {
                Some(cut) => !shortened_well(i, cut),
                None => width_of(visible_text(&i.label)?)? > along(i) + SLOP,
            };
            cut.then(|| Finding {
                kind: Kind::TextCut,
                window: i.window.clone(),
                item: i.label.clone(),
                other: None,
                rect: i.rect,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, window: &str, rect: [f32; 4]) -> Item {
        Item {
            label: label.into(),
            window: window.into(),
            rect,
            ..Item::default()
        }
    }

    fn window(name: &str, inner: [f32; 4], scroll: [f32; 2]) -> Window {
        Window {
            name: name.into(),
            rect: inner,
            inner,
            scroll_max: scroll,
            ..Window::default()
        }
    }

    const DISPLAY: [f32; 2] = [1000.0, 700.0];

    #[test]
    fn a_tidy_panel_has_no_findings() {
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [
            item("row", "w", [0.0, 0.0, 300.0, 28.0]),
            // Held by the row.
            item("go", "w", [250.0, 2.0, 298.0, 26.0]),
            item("next", "w", [0.0, 28.0, 300.0, 56.0]),
        ];
        assert_eq!(check(&items, &[w], DISPLAY), []);
    }

    #[test]
    fn content_past_a_window_that_cannot_scroll_is_unreachable() {
        let w = Window {
            no_scroll: true,
            ..window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 90.0])
        };
        let got = check(&[], std::slice::from_ref(&w), DISPLAY);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, Kind::Unreachable);
        // Padding's worth of overrun is not content, and a window that
        // scrolls reaches its own.
        let snug = Window {
            scroll_max: [0.0, 3.0],
            ..w.clone()
        };
        assert_eq!(check(&[], &[snug], DISPLAY), []);
        let scrolls = Window {
            no_scroll: false,
            ..w
        };
        assert_eq!(check(&[], &[scrolls], DISPLAY), []);
    }

    #[test]
    fn a_window_reporting_itself_is_not_a_widget_of_itself() {
        let w = window("Scene###outliner", [0.0, 20.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [item(
            "Scene###outliner",
            "Scene###outliner",
            [0.0, 0.0, 300.0, 200.0],
        )];
        assert_eq!(check(&items, &[w], DISPLAY), []);
    }

    #[test]
    fn a_button_across_a_label_is_an_overlap() {
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [
            item("name", "w", [10.0, 10.0, 160.0, 30.0]),
            item("Save", "w", [120.0, 8.0, 200.0, 32.0]),
        ];
        let got = check(&items, &[w], DISPLAY);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].kind, got[0].item.as_str()), (Kind::Overlap, "name"));
        assert_eq!(got[0].other.as_deref(), Some("Save"));
        // Touching edges and the same place in another window are not.
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [
            item("a", "w", [0.0, 0.0, 100.0, 20.0]),
            item("b", "w", [100.0, 0.0, 200.0, 20.0]),
            item("c", "x", [50.0, 0.0, 150.0, 20.0]),
        ];
        assert_eq!(check(&items, &[w], DISPLAY), []);
    }

    #[test]
    fn a_button_cut_by_a_window_that_cannot_scroll_is_clipped() {
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [item("Apply", "w", [250.0, 10.0, 340.0, 34.0])];
        let got = check(&items, std::slice::from_ref(&w), DISPLAY);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, Kind::Clipped);
        // The same in a window that scrolls sideways is reached.
        let scrolls = Window {
            scroll_max: [60.0, 0.0],
            ..w
        };
        assert_eq!(check(&items, &[scrolls], DISPLAY), []);
    }

    #[test]
    fn a_button_wholly_outside_a_window_that_cannot_scroll_is_unreachable() {
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [item("Apply", "w", [10.0, 230.0, 90.0, 254.0])];
        let got = check(&items, std::slice::from_ref(&w), DISPLAY);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, Kind::Unreachable);
        // Scrolled out of a window that scrolls: reachable.
        let scrolls = Window {
            scroll_max: [0.0, 100.0],
            ..w
        };
        assert_eq!(check(&items, &[scrolls], DISPLAY), []);
    }

    #[test]
    fn a_widget_past_the_screen_is_cut_or_unreachable() {
        let w = window("w", [900.0, 0.0, 1100.0, 200.0], [0.0, 0.0]);
        let items = [
            item("half", "w", [950.0, 10.0, 1050.0, 34.0]),
            item("gone", "w", [1010.0, 40.0, 1090.0, 64.0]),
        ];
        let got = check(&items, &[w], DISPLAY);
        assert_eq!(
            got.iter().map(|f| f.kind).collect::<Vec<_>>(),
            [Kind::Clipped, Kind::Unreachable]
        );
    }

    /// 7 points a character: the tests' stand-in for the frame's font.
    fn width_of(text: &str) -> Option<f32> {
        Some(7.0 * text.chars().count() as f32)
    }

    #[test]
    fn a_label_longer_than_its_widget_is_text_cut() {
        let items = [
            // 15 characters, 105 points, in 60.
            item("Rebuild the map##rebuild", "w", [0.0, 0.0, 60.0, 24.0]),
            // Fits.
            item("Save##save", "w", [0.0, 30.0, 60.0, 54.0]),
            // Shows no text: not judged.
            item("##a-field-with-no-label", "w", [0.0, 60.0, 20.0, 84.0]),
            item("#SCROLLY", "w", [290.0, 0.0, 300.0, 200.0]),
        ];
        let got = check_text(&items, width_of);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!((got[0].kind, got[0].item.as_str()), (Kind::TextCut, "Rebuild the map##rebuild"));
        assert_eq!(visible_text("Rebuild the map##rebuild"), Some("Rebuild the map"));
        assert_eq!(visible_text("Scene###outliner"), Some("Scene"));
        assert_eq!(visible_text("##name"), None);
        assert_eq!(visible_text("#CLOSE"), None);
    }

    /// A name shortened with a … is right only while what is left fits and
    /// the tooltip has all of it.
    #[test]
    fn words_shortened_on_purpose_need_to_fit_and_to_be_whole_in_the_tooltip() {
        let whole = "Rebuild the whole map";
        let cut = |width: f32, tip: &str| Item {
            tip: tip.into(),
            cut: Some(Cut { width, whole: whole.into() }),
            ..item("Rebuil…##Rebuild the whole map###rebuild", "w", [0.0, 0.0, 60.0, 24.0])
        };
        let found = |i: Item| check_text(&[i], width_of).iter().map(|f| f.kind).collect::<Vec<_>>();
        assert_eq!(found(cut(49.0, "Rebuild the whole map\nMakes it again\n")), []);
        assert_eq!(found(cut(49.0, "Rebuild\nMakes the whole\nmap again")), [Kind::TextCut], "the tooltip lacks the name");
        assert_eq!(found(cut(49.0, "")), [Kind::TextCut], "it has no tooltip");
        assert_eq!(found(cut(80.0, whole)), [Kind::TextCut], "what is left still does not fit");
        // One that is only too wide, with all of it in its tooltip: nothing
        // shortened it, so it is cut by the widget's edge.
        let wide = Item { tip: whole.into(), ..item("Rebuild the whole map###rebuild", "w", [0.0, 0.0, 60.0, 24.0]) };
        assert_eq!(found(wide), [Kind::TextCut]);
    }

    /// A pane put away at the window's side has its name down the edge.
    #[test]
    fn words_that_read_downwards_have_the_height_of_their_tab() {
        let edge = |high: f32| Item { down: true, ..item("Library###edge-library", "w", [0.0, 0.0, 24.0, high]) };
        assert!(check_text(&[edge(50.0)], width_of).is_empty());
        assert_eq!(check_text(&[edge(30.0)], width_of).len(), 1, "too short for its name");
        assert_eq!(check_text(&[Item { down: false, ..edge(50.0) }], width_of).len(), 1);
    }

    #[test]
    fn a_widget_squeezed_under_the_minimum_is_narrow() {
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [
            item("##path", "w", [10.0, 10.0, 16.0, 34.0]),
            // A splitter is thin on purpose, and Dear ImGui's own parts are
            // not Studio's.
            item("##split", "w", [150.0, 0.0, 154.0, 200.0]),
            item("#CLOSE", "w", [280.0, 2.0, 290.0, 12.0]),
            item("##wide", "w", [20.0, 10.0, 120.0, 34.0]),
        ];
        let got = check_items(&items, std::slice::from_ref(&w));
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!((got[0].kind, got[0].item.as_str()), (Kind::Narrow, "##path"));
    }

    /// A timeline's keys stand at their times: near one another and thin,
    /// they are right. A button over one of them is not, nor is a key that
    /// a window cuts.
    #[test]
    fn what_stands_where_it_should_is_only_held_against_the_rest() {
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let exact = |label, rect| Item { exact: true, ..item(label, "w", rect) };
        let keys = [exact("##key-1", [40.0, 10.0, 52.0, 22.0]), exact("##key-2", [43.0, 10.0, 55.0, 22.0]), exact("Shot##clip", [100.0, 10.0, 104.0, 26.0])];
        let windows = std::slice::from_ref(&w);
        let mut got = check(&keys, windows, [300.0, 200.0]);
        got.extend(check_items(&keys, windows));
        got.extend(check_text(&keys, |_| Some(30.0)));
        assert!(got.is_empty(), "{got:?}");

        let [near, ..] = &keys;
        // Not all of the key: what lies whole inside another is a part of it.
        let over = [near.clone(), item("##button", "w", [43.0, 12.0, 90.0, 40.0])];
        assert_eq!(check(&over, windows, [300.0, 200.0])[0].kind, Kind::Overlap);
        let cut = [exact("##key-3", [294.0, 10.0, 306.0, 22.0])];
        assert_eq!(check(&cut, windows, [400.0, 200.0])[0].kind, Kind::Clipped);
    }

    #[test]
    fn a_graph_port_can_overlap_its_own_card_only() {
        let w = window("w", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        let items = [
            Item {
                graph_hit: Some(GraphHit::Card(1)),
                ..item("##card", "w", [90.0, 0.0, 180.0, 60.0])
            },
            Item {
                graph_hit: Some(GraphHit::Port(1)),
                ..item("##port", "w", [80.0, 20.0, 100.0, 40.0])
            },
            Item {
                graph_hit: Some(GraphHit::Card(2)),
                ..item("##neighbour", "w", [0.0, 0.0, 90.0, 60.0])
            },
        ];
        let got = check(&items, &[w], [300.0, 200.0]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].kind, Kind::Overlap);
        assert_eq!(got[0].item, "##port");
        assert_eq!(got[0].other.as_deref(), Some("##neighbour"));
    }

    #[test]
    fn a_child_wider_than_its_panel_puts_widgets_outside_it() {
        let panel = window("Props###props", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        // The child runs 200 points past the panel, which cannot scroll
        // sideways.
        let child = window("Props###props/rows_1A2B", [0.0, 20.0, 500.0, 120.0], [0.0, 0.0]);
        let items = [
            item("Name##name", "Props###props/rows_1A2B", [10.0, 30.0, 120.0, 54.0]),
            item("Apply##apply", "Props###props/rows_1A2B", [260.0, 30.0, 340.0, 54.0]),
            item("Reset##reset", "Props###props/rows_1A2B", [400.0, 30.0, 480.0, 54.0]),
        ];
        let windows = [panel.clone(), child.clone()];
        let got = check_items(&items, &windows);
        let got: Vec<_> = got.iter().map(|f| (f.kind, f.item.as_str(), f.other.as_deref())).collect();
        assert_eq!(
            got,
            [
                (Kind::Outside, "Apply##apply", Some("Props###props")),
                (Kind::Outside, "Reset##reset", Some("Props###props")),
            ]
        );
        // A panel that scrolls sideways reaches them.
        let scrolls = Window {
            scroll_max: [200.0, 0.0],
            ..panel
        };
        assert_eq!(check_items(&items, &[scrolls, child.clone()]), []);
        // What the child scrolls out of its own view is the child's to reach.
        let below = [item("Last##last", "Props###props/rows_1A2B", [10.0, 400.0, 120.0, 424.0])];
        let child_scrolls = Window {
            scroll_max: [0.0, 300.0],
            ..child
        };
        let panel = window("Props###props", [0.0, 0.0, 300.0, 200.0], [0.0, 0.0]);
        assert_eq!(check_items(&below, &[panel, child_scrolls]), []);
    }
}
