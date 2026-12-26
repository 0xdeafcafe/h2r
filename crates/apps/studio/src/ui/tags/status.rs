//! The tag page's status bar, band F (docs/apps/studio/design-standards.md,
//! "The tag document grid"): one row of Meta text on `CHROME`, its parts on
//! one centre line inset the grid's edge from both ends. At the left, on
//! Tag data, what the row the cursor is on is and how it is stored, or the
//! keys that drive the rows; on the other tabs the selected field in words
//! (`Parts 0 › Value`; on the Bytes tab with its offset and size, `· +0x4C
//! · 8 bytes`); in the middle the tag's
//! problems; pinned right, how edits reach a game (a click shows the Live
//! tab), the tag's format, its size and the maps that hold it. A narrow
//! document drops the size and the format first; the order never changes.
use dear_imgui_rs::Ui;

use super::grid::{EDGE, GAP, STATUS_H};
use crate::app::App;
use crate::app::graph::Address;
use crate::app::live::Target;
use crate::play::issues::Kind;
use crate::theme;

/// What a click on the bar asks of its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusClick {
    /// Show the Live tab.
    Live,
}

/// Where a part stands on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Middle,
    Right,
}

/// How the game takes this tag's edits.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Live {
    Off,
    Linked(String),
    Sending,
    Reload,
    Blocked,
}

/// The facts the bar says, gathered from the app.
#[derive(Clone, Debug, PartialEq)]
struct Facts {
    /// The selected field: its path in words, and on the Bytes tab its
    /// offset and size (`None` elsewhere: offsets are the Bytes tab's).
    selected: Option<(String, Option<(u32, u32)>)>,
    problems: usize,
    live: Live,
    game: &'static str,
    size: Option<u32>,
    maps: Option<usize>,
    /// How edits reach the game, in a sentence: the live part's tooltip.
    live_tip: &'static str,
}

/// One part of the bar.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    id: &'static str,
    text: String,
    ink: [f32; 4],
    side: Side,
    click: Option<StatusClick>,
    /// A dot before the words: filled (`true`) or a ring.
    dot: Option<bool>,
}

/// The live part's dot, and the gap after it.
const DOT: f32 = 6.0;
const DOT_GAP: f32 = theme::TIGHT;

/// Under this document width the bar drops the size and the format.
const NARROW: f32 = 720.0;

/// The bar's parts for `f` in a document `w` wide, left to right.
fn parts(f: &Facts, w: f32) -> Vec<Part> {
    let part = |id, text: String, ink, side, click| Part { id, text, ink, side, click, dot: None };
    let mut out = Vec::new();
    if let Some((path, place)) = &f.selected {
        let text = match place {
            Some((at, len)) => {
                let bytes = if *len == 1 { "1 byte".to_owned() } else { format!("{len} bytes") };
                format!("{path} \u{b7} +{at:#x} \u{b7} {bytes}")
            }
            None => path.clone(),
        };
        out.push(part("##tag-status-selection", text, theme::FAINT, Side::Left, None));
    }
    if f.problems > 0 {
        let words = crate::app::frame::plural(f.problems, "problem", "problems");
        out.push(part("##tag-status-problems", format!("! {words}"), theme::ERROR, Side::Middle, None));
    }
    let (text, ink) = match &f.live {
        Live::Off => ("No game".to_owned(), theme::FAINT),
        Live::Linked(map) if map.is_empty() => ("Live".to_owned(), theme::OK),
        Live::Linked(map) => (format!("Live \u{b7} {map}"), theme::OK),
        Live::Sending => ("Sending".to_owned(), theme::ACTIVITY),
        Live::Reload => ("Reload needed".to_owned(), theme::WARN),
        Live::Blocked => ("Blocked".to_owned(), theme::ERROR),
    };
    let dot = Some(f.live != Live::Off);
    out.push(Part { dot, ..part("##tag-status-live", text, ink, Side::Right, Some(StatusClick::Live)) });
    if w >= NARROW {
        out.push(part("##tag-status-format", format!("{} Xbox", f.game), theme::FAINT, Side::Right, None));
        if let Some(size) = f.size {
            out.push(part("##tag-status-size", crate::app::map_tags::size_text(size), theme::FAINT, Side::Right, None));
        }
    }
    if let Some(n) = f.maps.filter(|n| *n > 1) {
        out.push(part("##tag-status-maps", format!("In {n} maps"), theme::FAINT, Side::Right, None));
    }
    out
}

/// The facts of the tag at `a` as the app has them now.
fn facts(app: &mut App, a: &Address, help: Option<&str>) -> Facts {
    let maps = app.index().ok().and_then(|ix| ix.reach(a)).map(|m| m.len());
    let Address::Tag { key, .. } = a else {
        return Facts { selected: None, problems: 0, live: Live::Off, game: "Halo 2", size: None, maps: None, live_tip: "" };
    };
    let tag = ::workspace::edits::key_text(key);
    let id = crate::app::tag_api::find_tag(app.shown_tags(), &tag);
    let bytes_tab = app.frame.chain.current().is_some_and(|l| l.lens == "bytes");
    let selected = app
        .tag_views
        .live
        .selected
        .as_ref()
        .filter(|s| Some(s.tag) == id)
        .map(|s| (s.path.words(), bytes_tab.then_some((s.at, s.len))));
    let selected = help.map(|h| (h.to_owned(), None)).or(selected);
    let issue = id.and_then(|id| crate::ui::frame::issue_of(app, id));
    let live = match (app.live.target(), issue) {
        (_, Some(Kind::Mismatch | Kind::Refused)) => Live::Blocked,
        (_, Some(Kind::Reload)) => Live::Reload,
        (Target::Off, _) => Live::Off,
        (_, Some(Kind::Waiting)) => Live::Sending,
        _ => Live::Linked(app.browsing().or_else(|| app.loaded_map()).unwrap_or_default().to_owned()),
    };
    Facts {
        selected,
        problems: id.map_or(0, |id| app.doc_problem_count(crate::app::Doc::Tag(id))),
        live,
        game: crate::ui::frame::foreign_game(app).unwrap_or("Halo 2"),
        size: id.and_then(|id| app.shown_tags().tag(id)).map(|t| t.size),
        maps,
        live_tip: crate::ui::frame::delivery(app.live.target(), issue).1,
    }
}

/// The bar for the tag at `a`, one row [`STATUS_H`] high at the cursor of a
/// window `w` wide, its parts inset [`EDGE`] from both ends. What a click
/// asked.
///
/// `help` is the form's line about the row its cursor is on.
pub(crate) fn bar(ui: &Ui, app: &mut App, a: &Address, w: f32, help: Option<&str>) -> Option<StatusClick> {
    let f = facts(app, a, help);
    let list = parts(&f, w);
    let [x0, y0] = ui.cursor_screen_pos();
    let text_y = (y0 + (STATUS_H - ui.text_line_height()) * 0.5).round();
    let lead = |p: &Part| if p.dot.is_some() { DOT + DOT_GAP } else { 0.0 };
    let width = |p: &Part| ui.calc_text_size(&p.text)[0] + lead(p);
    let mut clicked = None;
    let mut draw = |p: &Part, x: f32| {
        if let Some(filled) = p.dot {
            let c = [x + DOT * 0.5, y0 + STATUS_H * 0.5];
            let dl = theme::paint();
            if filled {
                dl.add_circle(c, DOT * 0.5, p.ink).filled(true).build();
            } else {
                dl.add_circle(c, DOT * 0.5 - 0.5, p.ink).build();
            }
        }
        ui.set_cursor_screen_pos([x + lead(p), text_y]);
        ui.text_colored(p.ink, &p.text);
        if p.click == Some(StatusClick::Live) && !f.live_tip.is_empty() {
            ui.set_item_tooltip(f.live_tip);
        }
        if p.click.is_some() && ui.is_item_hovered() {
            ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::Hand));
        }
        if let Some(c) = p.click
            && ui.is_item_clicked()
        {
            clicked = Some(c);
        }
    };
    // The right group, from the right edge leftwards; it keeps its order.
    let right: Vec<&Part> = list.iter().filter(|p| p.side == Side::Right).collect();
    let mut x = x0 + w - EDGE;
    let mut right_x = Vec::with_capacity(right.len());
    for p in right.iter().rev() {
        x -= width(p);
        right_x.push(x);
        x -= 2.0 * GAP;
    }
    let right_start = x + 2.0 * GAP;
    // The left, cut before the middle and the right.
    let mut left = x0 + EDGE;
    for p in list.iter().filter(|p| p.side == Side::Left) {
        let room = (right_start - 2.0 * GAP - left).max(0.0);
        let cut = Part { text: if help.is_some() { theme::fit(ui, &p.text, room) } else { theme::fit_middle(ui, &p.text, room) }, ..p.clone() };
        draw(&cut, left);
        if cut.text != p.text {
            ui.set_item_tooltip(&p.text);
        }
        left += width(&cut) + 2.0 * GAP;
    }
    for p in list.iter().filter(|p| p.side == Side::Middle) {
        let mid = (x0 + w * 0.5 - width(p) * 0.5).max(left);
        if mid + width(p) <= right_start - GAP {
            draw(p, mid);
        }
    }
    for (p, x) in right.iter().rev().zip(right_x) {
        draw(p, x);
    }
    // The cursor ends under the bar, with an item there so Dear ImGui
    // grows the window to it rather than asserting.
    ui.set_cursor_screen_pos([x0, y0 + STATUS_H]);
    ui.dummy([0.0, 0.0]);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            selected: Some(("Parts 0 \u{203a} Value".into(), None)),
            problems: 1,
            live: Live::Linked("lockout".into()),
            game: "Halo 2",
            size: Some(18_840),
            maps: Some(14),
            live_tip: "",
        }
    }

    #[test]
    fn the_bar_says_the_selection_problems_and_live_in_order() {
        let list = parts(&facts(), 1440.0);
        let ids: Vec<&str> = list.iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            ["##tag-status-selection", "##tag-status-problems", "##tag-status-live", "##tag-status-format", "##tag-status-size", "##tag-status-maps"]
        );
        // The selection in words; its offset and size only on the Bytes tab.
        assert_eq!(list[0].text, "Parts 0 \u{203a} Value");
        let bytes = Facts { selected: Some(("Parts 0 \u{203a} Value".into(), Some((0x4c, 8)))), ..facts() };
        assert_eq!(parts(&bytes, 1440.0)[0].text, "Parts 0 \u{203a} Value \u{b7} +0x4c \u{b7} 8 bytes");
        assert_eq!(list[1].text, "! 1 problem");
        assert_eq!(list[2].text, "Live \u{b7} lockout");
        assert_eq!(list[2].dot, Some(true));
        assert_eq!(list[2].click, Some(StatusClick::Live));
        assert_eq!(list[3].text, "Halo 2 Xbox");
        assert_eq!(list[5].text, "In 14 maps");
        // Narrow: the format and the size go first, the order stays.
        let narrow: Vec<&str> = parts(&facts(), 520.0).iter().map(|p| p.id).collect();
        assert_eq!(narrow, ["##tag-status-selection", "##tag-status-problems", "##tag-status-live", "##tag-status-maps"]);
        // No game, nothing selected, no problems, one map.
        let quiet = Facts { selected: None, problems: 0, live: Live::Off, maps: Some(1), ..facts() };
        let words: Vec<String> = parts(&quiet, 1440.0).into_iter().map(|p| p.text).collect();
        assert_eq!(words[0], "No game");
        assert!(!words.iter().any(|w| w.starts_with("In ")), "{words:?}");
    }
}
