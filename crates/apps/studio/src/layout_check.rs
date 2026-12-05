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
//!
//! A widget that holds another (a row and the buttons in it) is not an
//! overlap. Widgets that scroll out of a window that scrolls are not
//! findings: the scroll reaches them.

use crate::probe::{Item, Window};

/// What a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Overlap,
    Clipped,
    Unreachable,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Overlap => "overlap",
            Kind::Clipped => "clipped",
            Kind::Unreachable => "unreachable",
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
    /// The other widget, for an overlap.
    pub other: Option<String>,
    pub rect: [f32; 4],
}

impl Finding {
    /// One line: kind, window, widget (and the other), rectangle.
    pub fn line(&self) -> String {
        let other = self
            .other
            .as_deref()
            .map(|o| format!(" over {o:?}"))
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
            if j.window != i.window || holds(i.rect, j.rect) || holds(j.rect, i.rect) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, window: &str, rect: [f32; 4]) -> Item {
        Item {
            label: label.into(),
            window: window.into(),
            rect,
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
}
