//! Bars: a toolbar and its groups, the strip of tools beside the picture,
//! the status bar, and the glass panels that float over the 3D view.

use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::{DrawListMut, StyleVar, Ui};

use super::button::{Tool, fly_out};
use super::icon::{self, Icon};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Room, Touch, end_at, fill, follows, label, line, mid, parts, text, tight, touch, wash, within};
use crate::theme;

/// The ground of a bar `width` wide and `height` tall, with a line under
/// it. The cursor goes to where its first tool sits.
pub(crate) fn ground(ui: &Ui, width: f32, height: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + height], t::WINDOW);
    fill(&dl, [x, y + height - 1.0], [x + width, y + height], t::LINE);
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, height, size::TOOL)]);
}

/// A row of the window's top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Top {
    Title,
    Menu,
    Tools,
}

/// The ground of a row of the window's top, `width` wide: the three are one
/// gradient. The cursor goes to where the row's first part sits.
pub(crate) fn top(ui: &Ui, row: Top, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let (n, height, part) = match row {
        Top::Title => (0, size::TITLE, size::SEARCH),
        Top::Menu => (1, size::MENU_BAR, size::MENU_BAR),
        Top::Tools => (2, size::TOOLBAR, size::TOOL),
    };
    theme::paint().add_rect_down([x, y], [x + width, y + height], theme::ink(t::TOP[n]), theme::ink(t::TOP[n + 1]));
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, height, part)]);
}

/// A part `height` tall in the middle of a bar's tools, which stand taller.
/// What comes after it on the line keeps the tools' place.
pub(crate) fn centred<T>(ui: &Ui, height: f32, draw: impl FnOnce() -> T) -> T {
    let [x, y] = ui.cursor_screen_pos();
    ui.group(|| {
        ui.set_cursor_screen_pos([x, mid(y, size::TOOL, height)]);
        draw()
    })
}

/// The ground of an upright strip of tools, [`size::STRIP`] wide, with
/// `tools` drawn one under another in it. What does not stand whole in
/// `height` is left out, and an arrow under the rest opens the others: it
/// is lit while one of them is in hand, and running one closes them.
pub(crate) fn strip(ui: &Ui, height: f32, mut tools: impl FnMut()) {
    let [x, y] = ui.cursor_screen_pos();
    let w = size::STRIP;
    let dl = theme::paint();
    fill(&dl, [x, y], [x + w, y + height], t::WINDOW);
    fill(&dl, [x + w - 1.0, y], [x + w, y + height], t::LINE);
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let (left, top) = (mid(x, w, size::TOOL), y + space::ICON);
    let room = (height - 2.0 * space::ICON).max(0.0);
    let id = "strip-more";
    let key = ui.get_id(id).raw();
    let cut = ENDED.with_borrow(|all| all.get(&key).and_then(|ends| whole(ends, room, size::TOOL)));
    let end = top + cut.unwrap_or(room);
    ui.set_cursor_screen_pos([left, top]);
    let drawn = within([x + w, y + height], || {
        parts(ui, 1, Room::To(end), || ui.with_clip_rect([x, y], [x + w, end], true, || ui.group(&mut tools)))
    });
    let out = drawn.ends.iter().map(|at| *at > end + 0.5).collect();
    ENDED.with_borrow_mut(|all| all.insert(key, drawn.ends.into_iter().map(|at| at - top).collect()));
    if cut.is_some() {
        ui.set_cursor_screen_pos([left, end]);
        let open = Tool::new(id, Icon::More, "The other tools", "Shows what has no room in this strip").on(drawn.lit).show(ui);
        fly_out(ui, id, open, || {
            if parts(ui, 1, Room::Rest(out), &mut tools).hit {
                ui.close_current_popup();
            }
        });
    }
}

/// A line between two groups of a strip, under the last tool.
pub(crate) fn strip_gap(ui: &Ui) {
    if !follows() {
        return;
    }
    let [x, y] = ui.cursor_screen_pos();
    fill(&theme::paint(), [x + 4.0, y + 4.0], [x + size::TOOL - 4.0, y + 5.0], t::TOOL_LINE);
    ui.dummy([size::TOOL, 9.0]);
}

/// The dots a group of tools begins with. The next tool goes beside it.
pub(crate) fn grip(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    super::pane::grip(&theme::paint(), [x + 2.0, y + 4.0], [x + 6.0, y + size::TOOL - 4.0], t::GRIP);
    ui.dummy([8.0, size::TOOL]);
    ui.same_line_with_spacing(0.0, 0.0);
}

/// Beside the last tool.
pub(crate) fn next(ui: &Ui) {
    ui.same_line_with_spacing(0.0, 2.0);
}

/// A line between two groups of a bar, beside the last tool.
pub(crate) fn gap(ui: &Ui) {
    ui.same_line_with_spacing(0.0, space::ICON);
    let [x, y] = ui.cursor_screen_pos();
    fill(&theme::paint(), [x, y + 4.0], [x + 1.0, y + size::TOOL - 4.0], t::TOOL_LINE);
    ui.dummy([1.0, size::TOOL]);
    ui.same_line_with_spacing(0.0, space::ICON);
}

/// One part of the status bar.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Status<'a> {
    pub id: &'a str,
    pub words: &'a str,
    pub does: &'a str,
    /// Pressing it goes somewhere.
    pub acts: bool,
    pub icon: Option<Icon>,
    /// Work under way: how much is done, or `Some(None)` for work that
    /// cannot say.
    pub work: Option<Option<f32>>,
}

/// The room a [`Status`]'s work takes for its bar.
const WORK_W: f32 = 48.0;

/// What the window is doing, which the status bar's colour says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Ready to edit: blue.
    #[default]
    Ready,
    /// The game has the controls: orange.
    Playing,
    /// Nothing is open: purple.
    Nothing,
}

impl Mode {
    fn colour(self) -> [f32; 4] {
        match self {
            Mode::Ready => t::ACCENT,
            Mode::Playing => t::PLAYING,
            Mode::Nothing => t::NOTHING_OPEN,
        }
    }
}

/// Beside a cell's words: 24 lie between those of two cells.
const CELL: f32 = 12.0;

/// The status bar, `width` wide: what the pointer would do at the left,
/// then `right` from the window's edge in. The one pressed.
pub(crate) fn status(ui: &Ui, mode: Mode, width: f32, hint: &str, right: &[Status<'_>]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    wash(&dl, [x, y], [x + width, y + size::STATUS], mode.colour());
    // The last words end where a pane's would, and its cell with the window.
    let mut end = x + width;
    let mut hit = None;
    for (n, part) in right.iter().enumerate().rev() {
        let after = if n + 1 == right.len() { space::EDGE } else { CELL };
        let icon_w = if part.icon.is_some() { size::ICON + space::ICON } else { 0.0 };
        let work_w = if part.work.is_some() { WORK_W + space::WORD } else { 0.0 };
        let w = (ui.calc_text_size(part.words)[0] + icon_w + work_w + CELL + after).ceil();
        if end - w < x + 120.0 {
            continue;
        }
        end -= w;
        ui.set_cursor_screen_pos([end, y]);
        if part.acts {
            let on = tight(ui, || touch(ui, &label(part.words, part.id), [w, size::STATUS], &Tip::new(part.words, part.does)));
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::OVER_ANY, t::HELD_ANY));
            on.ring(ui, &dl, true);
            if on.clicked {
                hit = Some(n);
            }
        }
        let mut at = end + CELL;
        if let Some(icon) = part.icon {
            icon::draw(ui, icon, [at, mid(y, size::STATUS, size::ICON)]);
            at += icon_w;
        }
        if let Some(done) = part.work {
            let top = mid(y, size::STATUS, 4.0);
            let (a, b) = ([at, top], [at + WORK_W, top + 4.0]);
            fill(&dl, a, b, t::HELD_ANY);
            let (from, to) = match done {
                Some(done) => (0.0, done.clamp(0.0, 1.0)),
                None => {
                    crate::perf::keep_drawing("status work");
                    let on = (ui.time() % 1.4 / 1.4) as f32 * 1.3;
                    ((on - 0.3).max(0.0), on.min(1.0))
                }
            };
            fill(&dl, [a[0] + WORK_W * from, a[1]], [a[0] + WORK_W * to, b[1]], t::ON_SELECTED);
            at += work_w;
        }
        text(ui, &dl, at, y, size::STATUS, w, t::ON_SELECTED, part.words);
    }
    text(ui, &dl, x + space::EDGE, y, size::STATUS, end - x - space::EDGE, t::ON_SELECTED, hint);
    end_at(ui, [x, y + size::STATUS]);
    hit
}

/// The box that opens the command pane: `hint`, its key and the glass.
/// It is a button: the typing happens in the pane, and it is lit while that
/// is `open`.
pub(crate) fn find(ui: &Ui, id: &str, hint: &str, tip: &Tip<'_>, width: f32, open: bool) -> Touch {
    let on = touch(ui, &label(hint, id), [width, size::SEARCH], tip);
    let dl = theme::paint();
    fill(&dl, on.min, on.max, if open { t::FIELD_HOVER } else { on.ease(t::FIELD, t::FIELD_HOVER, t::FIELD_HOVER) });
    line(&dl, on.min, on.max, if open { t::ACCENT } else { on.ease(t::FIELD_LINE, t::ACCENT, t::ACCENT) });
    let glass = mid(on.max[0] - size::SEARCH, size::SEARCH, 14.0);
    icon::draw_at(ui, Icon::Search, [glass, mid(on.min[1], size::SEARCH, 14.0)], 14.0, 1.0);
    let chord = tip.key.chord();
    let cap = ui.calc_text_size(&chord)[0] + 2.0 * space::ICON;
    let mut end = glass - space::ICON;
    if !chord.is_empty() && width > 140.0 {
        let a = [end - cap, on.min[1] + 3.0];
        let b = [end, on.max[1] - 3.0];
        fill(&dl, a, b, t::BUTTON);
        text(ui, &dl, a[0] + space::ICON, a[1], b[1] - a[1], cap, t::LABEL, &chord);
        end = a[0] - space::ICON;
    }
    text(ui, &dl, on.min[0] + space::EDGE, on.min[1], size::SEARCH, end - on.min[0] - space::EDGE, t::DIM, hint);
    on.ring(ui, &dl, false);
    on
}

/// A panel that floats over the 3D view, `size` big at the cursor: seen
/// through, with light along its top edge. The cursor stays.
pub(crate) fn glass(ui: &Ui, size: [f32; 2]) {
    let a = ui.cursor_screen_pos();
    glass_face(ui, a, [a[0] + size[0], a[1] + size[1]]);
}

/// The kit's glass surface, including the edge, inset light and exterior shadow.
pub(super) fn glass_face(ui: &Ui, a: [f32; 2], b: [f32; 2]) {
    let [x, y] = a;
    let dl = theme::paint();
    let top = theme::faded(theme::rgb(0x3c, 0x3c, 0x42), 200.0 / 255.0);
    let bottom = theme::faded(theme::rgb(0x28, 0x28, 0x2c), 192.0 / 255.0);
    drop_shadow(&ui.get_window_draw_list(), a, b, 2.0, 8.0, 0.4);
    dl.add_rect_down(a, b, theme::ink(top), theme::ink(bottom));
    line(&dl, a, b, [1.0, 1.0, 1.0, 38.0 / 255.0]);
    fill(&dl, [x + 1.0, y + 1.0], [b[0] - 1.0, y + 2.0], [1.0, 1.0, 1.0, 20.0 / 255.0]);
}

/// Shadow of the current popup, painted on its list so it fades with the window.
pub(super) fn window_shadow(ui: &Ui, offset: f32, blur: f32, opacity: f32) {
    let a = ui.window_pos();
    let [w, h] = ui.window_size();
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect_full_screen();
    drop_shadow(&dl, a, [a[0] + w, a[1] + h], offset, blur, opacity);
}

/// Approximate a blurred box shadow with feathered bands outside the face.
/// The cut-out keeps the shadow from darkening translucent faces.
pub(super) fn drop_shadow(dl: &DrawListMut<'_>, [x, y]: [f32; 2], [r, b]: [f32; 2], offset: f32, blur: f32, opacity: f32) {
    let left = x - blur;
    let right = r + blur;
    let top = y + offset - blur;
    let bottom = b + offset + blur;
    let strips = [
        ([left, top], [right, y]),
        ([left, y], [x, b]),
        ([r, y], [right, b]),
        ([left, b], [right, bottom]),
    ];
    for (clip_min, clip_max) in strips {
        let _clip = dl.push_clip_rect(clip_min, clip_max, true);
        for (reach, shade) in [(1.0, 0.06), (0.72, 0.12), (0.48, 0.21), (0.24, 0.36)] {
            let spread = blur * reach;
            dl.add_rect([x - spread, y + offset - spread], [r + spread, b + offset + spread], [0.0, 0.0, 0.0, opacity * shade])
                .rounding(spread)
                .filled(true)
                .build();
        }
    }
}

/// A word on a bar, before the combo it names. What comes next goes beside
/// it.
pub(crate) fn word(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.calc_text_size(words)[0].ceil();
    text(ui, &theme::paint(), x + space::ICON, y, size::TOOL, w, t::LABEL, words);
    ui.dummy([w + 2.0 * space::ICON, size::TOOL]);
    ui.same_line_with_spacing(0.0, 0.0);
}

/// What a [`word`] on a bar says when nothing changes it: plain words, with
/// no box. What comes next goes beside it.
pub(crate) fn stated(ui: &Ui, id: &str, tip: &Tip<'_>, words: &str) {
    let w = ui.calc_text_size(words)[0].ceil();
    let on = touch(ui, &label(words, id), [w + 2.0 * space::ICON, size::TOOL], tip);
    let dl = theme::paint();
    text(ui, &dl, on.min[0], on.min[1], size::TOOL, w + 1.0, t::DIM, words);
    on.ring(ui, &dl, false);
    ui.same_line_with_spacing(0.0, 0.0);
}

/// An end of a bar ([`ends`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Left,
    Right,
}

/// The two ends of a bar `width` wide, after its [`ground`]: `draw` draws
/// the left one from its start, then the right one, `right_w` wide, against
/// its end. The right one is always whole; the left one is cut off where it
/// would run under it.
pub(crate) fn ends(ui: &Ui, width: f32, right_w: f32, mut draw: impl FnMut(End)) {
    let [x, y] = ui.cursor_screen_pos();
    let end = x + width - 2.0 * space::ICON;
    let from = (end - right_w).max(x);
    ui.with_clip_rect([x, y - space::ICON], [(from - space::WORD).max(x), y + size::TOOL + space::ICON], true, || draw(End::Left));
    ui.set_cursor_screen_pos([from, y]);
    draw(End::Right);
}

thread_local! {
    /// Where the parts of each [`strip`], and at the left of each bar of
    /// [`tools`], ended last frame, from the bar's start.
    static ENDED: RefCell<HashMap<u32, Vec<f32>>> = RefCell::default();
}

/// How wide the parts that stand whole in `room` are, where `ends` are
/// theirs; `None` when all of them do. With some left out, `more` is kept
/// for the arrow that shows them.
fn whole(ends: &[f32], room: f32, more: f32) -> Option<f32> {
    if ends.iter().all(|end| *end <= room) {
        return None;
    }
    Some(ends.iter().copied().filter(|end| *end <= room - more).fold(0.0, f32::max))
}

/// The two [`ends`] of a bar of tools, for a left end that may be longer
/// than its room: what does not stand whole there is not drawn, and an
/// arrow after the rest, `id`, opens all of it under the bar. `draw` is
/// told the room its end has, and draws the left one a second time while
/// that is open.
pub(crate) fn tools(ui: &Ui, id: &str, width: f32, right_w: f32, mut draw: impl FnMut(End, f32)) {
    let [x, y] = ui.cursor_screen_pos();
    let from = (x + width - 2.0 * space::ICON - right_w).max(x);
    let room = (from - space::WORD - x).max(0.0);
    let key = ui.get_id(id).raw();
    let cut = ENDED.with_borrow(|all| all.get(&key).and_then(|ends| whole(ends, room, NEXT + size::TOOL)));
    let end = x + cut.unwrap_or(room);
    let clip = [end, y + size::TOOL + space::ICON];
    let drawn = within([x + room, f32::MAX], || {
        parts(ui, 0, Room::To(end), || ui.with_clip_rect([x, y - space::ICON], clip, true, || draw(End::Left, room)))
    });
    ENDED.with_borrow_mut(|all| all.insert(key, drawn.ends.into_iter().map(|at| at - x).collect()));
    if let Some(cut) = cut {
        ui.set_cursor_screen_pos([if cut > 0.0 { x + cut + NEXT } else { x }, y]);
        let open = Tool::new(id, Icon::More, "The other tools", "Shows what has no room in this bar").show(ui);
        fly_out(ui, id, open, || draw(End::Left, ui.io().display_size()[0]));
    }
    ui.set_cursor_screen_pos([from, y]);
    draw(End::Right, right_w);
}

/// The tools over a pane's content, `width` wide and
/// [`size::PANE_TOOLS`] tall: their two [`ends`], on the pane's own
/// ground. What follows starts under them.
pub(crate) fn pane_tools(ui: &Ui, width: f32, right_w: f32, draw: impl FnMut(End)) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    ends(ui, width, right_w, draw);
    end_at(ui, [x, y + size::PANE_TOOLS]);
}

/// The same with [`tools`] for its ends: what does not stand whole at the
/// left is behind an arrow.
pub(crate) fn pane_bar(ui: &Ui, id: &str, width: f32, right_w: f32, draw: impl FnMut(End, f32)) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, mid(y, size::PANE_TOOLS, size::TOOL)]);
    tools(ui, id, width, right_w, draw);
    end_at(ui, [x, y + size::PANE_TOOLS]);
}

/// Words said among a bar's tools, dim: a count, a state.
pub(crate) fn said(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.calc_text_size(words)[0].ceil();
    text(ui, &theme::paint(), x, y, size::TOOL, w + 1.0, t::DIM, words);
    ui.dummy([w, size::TOOL]);
}

/// The room a gap between two groups of a bar takes ([`gap`]).
pub(crate) const GAP: f32 = 2.0 * space::ICON + 1.0;
/// The room between two parts of a group ([`next`]).
pub(crate) const NEXT: f32 = 2.0;

/// The chip at the foot of the 3D view, its left end at `at` and its foot
/// there too: a name, then what is said of it, dim. At most `room` wide.
pub(crate) fn facts(ui: &Ui, at: [f32; 2], room: f32, name: &str, facts: &str) {
    let inset = 2.0 * space::WORD;
    let name_w = ui.calc_text_size(name)[0].min((room - inset).max(0.0)).ceil();
    let facts_w = if facts.is_empty() { 0.0 } else { ui.calc_text_size(facts)[0].ceil() + space::WORD };
    let w = (name_w + facts_w + inset).min(room);
    let [x, y] = [at[0], at[1] - size::TOOL];
    ui.set_cursor_screen_pos([x, y]);
    glass(ui, [w, size::TOOL]);
    let dl = theme::paint();
    text(ui, &dl, x + space::WORD, y, size::TOOL, name_w + 1.0, t::TEXT, name);
    let after = x + space::WORD + name_w + space::WORD;
    text(ui, &dl, after, y, size::TOOL, x + w - space::WORD - after + 1.0, t::LABEL, facts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_keeps_the_tools_that_stand_whole_and_leaves_room_for_its_arrow() {
        let ends = [24.0, 90.0, 148.0];
        assert_eq!(whole(&ends, 148.0, 26.0), None, "all of them fit");
        assert_eq!(whole(&ends, 147.0, 26.0), Some(90.0));
        assert_eq!(whole(&ends, 100.0, 26.0), Some(24.0), "the arrow needs room too");
        assert_eq!(whole(&ends, 30.0, 26.0), Some(0.0), "none stands beside the arrow");
        assert_eq!(whole(&[], 30.0, 26.0), None);
    }

    /// Two of the four tools of a strip have no room: they are no items,
    /// they keep their places, and what holds the rest draws those two alone.
    #[cfg(feature = "native")]
    #[test]
    fn a_tool_without_room_is_left_out_and_kept_for_the_arrow() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = crate::headless::Headless::new([300.0, 300.0], 1.0).unwrap();
        let mut seen = None;
        h.draw(|ui| {
            let mut tools = |ends: &mut Vec<bool>| {
                for (n, id) in ["bar-a", "bar-b", "bar-c", "bar-d"].into_iter().enumerate() {
                    let on = touch(ui, &format!("##{id}"), [size::TOOL; 2], &Tip::new(id, "Is a tool"));
                    ends.push(on.id != 0);
                    if n == 3 && on.id == 0 {
                        super::super::touch::in_hand();
                    }
                }
            };
            ui.window("##bar-parts").build(|| {
                let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
                let top = ui.cursor_screen_pos()[1];
                let end = top + 2.0 * size::TOOL;
                let mut drawn = Vec::new();
                let first = parts(ui, 1, Room::To(end), || tools(&mut drawn));
                assert_eq!(drawn, [true, true, false, false]);
                assert_eq!(first.ends.last(), Some(&(top + 4.0 * size::TOOL)), "one left out keeps its place");
                assert!(first.lit && !first.hit);
                let mut rest = Vec::new();
                let out = first.ends.iter().map(|at| *at > end + 0.5).collect();
                parts(ui, 1, Room::Rest(out), || tools(&mut rest));
                assert_eq!(rest, [false, false, true, true]);
                seen = Some(());
            });
        })
        .unwrap();
        assert!(seen.is_some());
    }
}
