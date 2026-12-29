//! Bars: a toolbar and its groups, the strip of tools beside the picture,
//! the status bar, and the glass panels that float over the 3D view.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use dear_imgui_rs::{StyleVar, Ui};

use super::button::{self, Button, Tool, fly_out};
use super::icon::{self, Icon};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Room, Touch, end_at, fill, follows, label, mid, parts, text, tight, touch, within};
use crate::theme;

const RULE: [f32; 4] = t::TOOL_LINE;
const RULE_LENGTH: f32 = 16.0;
const RULE_MARGIN: f32 = 4.0;
const GRIP_INK: [f32; 4] = t::GRIP_INK;
const GRIP_WIDTH: f32 = 5.0;
const GRIP_MARGIN: f32 = 2.0;
/// Side inset for a pane toolbar whose contents use a dock.
pub(crate) const PANE_INSET: f32 = 4.0;

/// The ground of a bar `width` wide and `height` tall, with a line under
/// it. The cursor goes to where its first tool sits.
pub(crate) fn ground(ui: &Ui, width: f32, height: f32) {
    let [x, y] = ui.cursor_screen_pos();
    command_face(ui, width, height);
    let top = mid(y, height, size::TOOL);
    ui.set_cursor_screen_pos([x + space::icon(), top]);
    line_at(ui, top, [x, x + width]);
}

fn command_face(ui: &Ui, width: f32, height: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + height], t::WINDOW);
    fill(&dl, [x, y + height - 1.0], [x + width, y + height], t::LINE);
}

/// The viewport's own ground behind the gaps between panes.
pub(crate) fn window_ground(ui: &Ui, min: [f32; 2], max: [f32; 2]) {
    ui.get_background_draw_list().add_rect(min, max, theme::look_colour(t::WINDOW)).filled(true).build();
}

/// The rule at a title band's lower edge.
pub(crate) fn bottom_border([x, bottom]: [f32; 2], width: f32) {
    fill(&theme::paint(), [x, bottom - 1.0], [x + width, bottom], t::DIALOG_LINE);
}

/// A divider between measured groups of commands.
pub(crate) fn command_divider_at([x, centre]: [f32; 2]) {
    divider_at(x.round(), centre - RULE_LENGTH * 0.5, t::LINE);
}

/// A row of the window's top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Top {
    Title,
    Menu,
    Tools,
}

/// The ground of a row of the window's top, `width` wide: the three are one
/// flat colour. The cursor goes to where the row's first part sits.
pub(crate) fn top(ui: &Ui, row: Top, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let _paint = crate::paint_probe::role(match row {
        Top::Title => "title",
        Top::Menu => "menu",
        Top::Tools => "toolbar",
    });
    let (height, part) = match row {
        Top::Title => (size::TITLE, size::SEARCH),
        Top::Menu => (size::MENU_BAR, size::MENU_BAR),
        Top::Tools => (size::toolbar(), size::TOOL),
    };
    fill(&theme::paint(), [x, y], [x + width, y + height], t::WINDOW);
    ui.set_cursor_screen_pos([x + space::icon(), mid(y, height, part)]);
}

thread_local! {
    /// The lines of tools drawn this frame: their window, their top, and
    /// where they start and end across.
    static LINES: RefCell<(usize, Vec<(u32, f32, [f32; 2])>)> = const { RefCell::new((usize::MAX, Vec::new())) };
}

/// Says that a line of tools [`size::TOOL`] tall starts at `top`, between
/// `across`: each control of the kit put on it stands in its middle.
pub(super) fn line_at(ui: &Ui, top: f32, across: [f32; 2]) {
    let (frame, window) = (ui.frame_count(), super::form::window_id());
    LINES.with_borrow_mut(|(at, lines)| {
        if *at != frame {
            *at = frame;
            lines.clear();
        }
        if !lines.contains(&(window, top, across)) {
            lines.push((window, top, across));
        }
    });
}

/// Whether the cursor is on a line of tools, at its top.
fn on_line(ui: &Ui) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    LINES.with_borrow(|(at, lines)| {
        !lines.is_empty() && *at == ui.frame_count() && {
            let window = super::form::window_id();
            lines.iter().any(|(w, top, [from, to])| *w == window && (y - top).abs() < 0.5 && x >= *from && x <= *to)
        }
    })
}

/// A control `height` tall: in the middle of the bar when it is put on one,
/// and at the cursor everywhere else. Every control of the kit draws itself
/// through this, so a page has nothing to line up.
pub(super) fn stand<T>(ui: &Ui, height: f32, draw: impl FnOnce() -> T) -> T {
    if height < size::TOOL && on_line(ui) { centred(ui, height, draw) } else { draw() }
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

/// A horizontal action row that wraps its controls at the pane edge.
pub(crate) struct ActionGroup<'ui> {
    ui: &'ui Ui,
    start: f32,
    edge: f32,
    gap: Option<f32>,
    end: Option<f32>,
}

/// Lay out the items in `body`, wrapping those that would cross the pane's
/// edge. The next widget starts on its own line.
pub(crate) fn action_group<R>(ui: &Ui, body: impl FnOnce(&mut ActionGroup<'_>) -> R) -> R {
    action_group_with(ui, None, body)
}

/// A compact action group with an explicit gap between its items.
pub(crate) fn action_group_spaced<R>(ui: &Ui, gap: f32, body: impl FnOnce(&mut ActionGroup<'_>) -> R) -> R {
    action_group_with(ui, Some(gap), body)
}

fn action_group_with<R>(ui: &Ui, gap: Option<f32>, body: impl FnOnce(&mut ActionGroup<'_>) -> R) -> R {
    let start = ui.cursor_screen_pos()[0];
    let edge = start + ui.content_region_avail()[0];
    body(&mut ActionGroup { ui, start, edge, gap, end: None })
}

/// The width a command, including an exact-label command, takes in a group.
pub(crate) fn action_width(ui: &Ui, label: &str, kind: crate::ui::kit::button::ButtonKind) -> f32 {
    Button::from_label(label, kind).natural(ui)
}

impl<'ui> ActionGroup<'ui> {
    pub(crate) fn ui(&self) -> &'ui Ui {
        self.ui
    }

    /// Place an item of a known width. The closure must draw an item.
    pub(crate) fn item<R>(&mut self, width: f32, draw: impl FnOnce(&Ui) -> R) -> R {
        let gap = self.gap.unwrap_or_else(|| self.ui.clone_style().item_spacing()[0]);
        if let Some(end) = self.end {
            if fits(end, gap, width, self.edge) {
                self.ui.same_line_with_spacing(0.0, gap);
            } else {
                self.ui.set_cursor_screen_pos([self.start, self.ui.cursor_screen_pos()[1]]);
            }
        }
        let out = draw(self.ui);
        self.end = Some(self.ui.item_rect_max()[0]);
        out
    }

    /// Place a button. One given less room than its words need is as wide as
    /// they are, on the next line if it has to be.
    pub(crate) fn show(&mut self, button: Button<'_>) -> bool {
        let mut width = button.measured_width(self.ui);
        if width < button.least_width(self.ui) {
            width = width.max(button.natural(self.ui).min(self.edge - self.start));
        }
        self.item(width, |ui| button.width(width).show(ui))
    }

    pub(crate) fn button(&mut self, label: &str, kind: crate::ui::kit::button::ButtonKind) -> bool {
        self.show(Button::from_label(label, kind))
    }

    pub(crate) fn action_off(&mut self, words: &str, id: &str, off: Option<&str>) -> bool {
        let width = action_width(self.ui, words, crate::ui::kit::button::ButtonKind::Secondary);
        self.item(width, |ui| button::action_off(ui, words, id, off))
    }

    pub(crate) fn primary_action_off(&mut self, words: &str, id: &str, off: Option<&str>) -> bool {
        let width = action_width(self.ui, words, crate::ui::kit::button::ButtonKind::Primary);
        self.item(width, |ui| button::primary_action_off(ui, words, id, off))
    }

    pub(crate) fn ghost(&mut self, words: &str, id: &str) -> bool {
        let width = action_width(self.ui, words, crate::ui::kit::button::ButtonKind::Ghost);
        self.item(width, |ui| button::ghost(ui, words, id))
    }
}

fn fits(end: f32, gap: f32, width: f32, edge: f32) -> bool {
    end + gap + width <= edge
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
    let (left, top) = (mid(x, w, size::TOOL), y + space::icon());
    let room = (height - 2.0 * space::icon()).max(0.0);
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
    if cut.is_some() && room >= size::TOOL {
        ui.set_cursor_screen_pos([left, end]);
        let open = Tool::new(id, Icon::Down, "The other tools", "Shows what has no room in this strip").on(drawn.lit).show(ui);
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
    let left = mid(x, size::TOOL, RULE_LENGTH);
    let top = y + RULE_MARGIN;
    fill(&theme::paint(), [left, top], [left + RULE_LENGTH, top + 1.0], RULE);
    ui.dummy([size::TOOL, 2.0 * RULE_MARGIN + 1.0]);
}

/// The dots a group of tools begins with. The next tool goes beside it.
pub(crate) fn grip(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let top = mid(y, size::TOOL, RULE_LENGTH);
    for row in 0..4 {
        dl.add_circle([x + GRIP_MARGIN + 2.0, top + 2.0 + row as f32 * 4.0], 1.0, theme::ink(GRIP_INK)).build();
    }
    ui.dummy([GRIP_WIDTH + 2.0 * GRIP_MARGIN, size::TOOL]);
    next(ui);
}

thread_local! {
    static TOOL_GAP: Cell<f32> = const { Cell::new(NEXT) };
    static PANE_COMMANDS: Cell<bool> = const { Cell::new(false) };
}

/// Document tools use a four-point gap. Window and pane tools use two.
pub(crate) fn document_tools(draw: impl FnOnce()) {
    tool_spacing(space::icon(), draw);
}

pub(super) fn pane_commands() -> bool {
    PANE_COMMANDS.get()
}

fn pane_spacing(draw: impl FnOnce()) {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            PANE_COMMANDS.set(self.0);
        }
    }
    let _restore = Restore(PANE_COMMANDS.replace(true));
    tool_spacing(NEXT, draw);
}

fn tool_spacing(gap: f32, draw: impl FnOnce()) {
    struct Restore(f32);
    impl Drop for Restore {
        fn drop(&mut self) {
            TOOL_GAP.set(self.0);
        }
    }
    let _restore = Restore(TOOL_GAP.replace(gap));
    draw();
}

/// The space after a tool in the current toolbar.
pub(crate) fn next_width() -> f32 {
    TOOL_GAP.get()
}

/// The width of a group divider in the current toolbar.
pub(crate) fn gap_width() -> f32 {
    2.0 * (next_width() + RULE_MARGIN) + 1.0
}

/// Beside the last tool.
pub(crate) fn next(ui: &Ui) {
    ui.same_line_with_spacing(0.0, next_width());
}

/// A line between two groups of a bar, beside the last tool.
pub(crate) fn gap(ui: &Ui) {
    divide(ui, next_width() + RULE_MARGIN, size::TOOL);
}

/// The room a divider and its margins take on a row of compact controls.
pub(crate) const fn strip_rule_width() -> f32 {
    2.0 * RULE_MARGIN + 1.0
}

/// A divider in a row whose height follows the current density.
pub(crate) fn strip_rule(ui: &Ui) {
    divide(ui, RULE_MARGIN, crate::ui::kit::tokens::density::control_h());
}

fn divide(ui: &Ui, margin: f32, height: f32) {
    ui.same_line_with_spacing(0.0, margin);
    let [x, y] = ui.cursor_screen_pos();
    let top = mid(y, height, RULE_LENGTH);
    divider_at(x, top, RULE);
    ui.dummy([1.0, height]);
    ui.same_line_with_spacing(0.0, margin);
}

fn divider_at(x: f32, top: f32, ink: [f32; 4]) {
    fill(&theme::paint(), [x, top], [x + 1.0, top + RULE_LENGTH], ink);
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
    /// A level is played, whoever has the keys: orange.
    Playing,
    /// Nothing is open: purple.
    Nothing,
}

impl Mode {
    fn face(self) -> [f32; 4] {
        match self {
            Mode::Ready => t::ACCENT,
            Mode::Playing => t::PLAYING,
            Mode::Nothing => t::NOTHING_OPEN,
        }
    }
}

/// The widest an error's words are drawn in a status bar `width` wide: what
/// the other cells leave of it. The whole of it is in the Console.
pub(crate) fn error_room(width: f32) -> f32 {
    const LEAST: f32 = size::LIST_SIDE_MIN * 2.0;
    (width - 3.0 * LEAST).clamp(LEAST, 2.0 * LEAST)
}

/// Beside a cell's words: 24 lie between those of two cells.
const CELL: f32 = 12.0;

/// What stands between the facts of one status cell.
pub(crate) const FACTS: &str = "   ";

/// The status bar, `width` wide: what the pointer would do at the left,
/// then `right` from the window's edge in. The one pressed.
pub(crate) fn status(ui: &Ui, mode: Mode, width: f32, hint: &str, right: &[Status<'_>]) -> Option<usize> {
    status_cells(ui, mode, width, hint, right, space::edge())
}

/// [`status`] with a [`seat`] after it: the cells end where that begins.
pub(crate) fn status_with_seat(ui: &Ui, mode: Mode, width: f32, hint: &str, right: &[Status<'_>]) -> Option<usize> {
    status_cells(ui, mode, width - SEAT, hint, right, CELL)
}

/// The cells, with `edge` after the last one's words.
fn status_cells(ui: &Ui, mode: Mode, width: f32, hint: &str, right: &[Status<'_>], edge: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + size::STATUS], mode.face());
    // The last words end where a pane's would, and its cell with the window.
    let mut end = x + width;
    let mut hit = None;
    for (n, part) in right.iter().enumerate().rev() {
        let after = if n + 1 == right.len() { edge } else { CELL };
        let icon_w = if part.icon.is_some() { size::ICON + space::icon() } else { 0.0 };
        let work_w = if part.work.is_some() { WORK_W + space::WORD } else { 0.0 };
        // Facts of one cell stand as far apart as cells do.
        let facts: Vec<(&str, f32)> = part.words.split(FACTS).map(|fact| (fact, ui.calc_text_size(fact)[0])).collect();
        let words_w = facts.iter().map(|(_, w)| w).sum::<f32>() + (facts.len() - 1) as f32 * 2.0 * CELL;
        let w = (words_w + icon_w + work_w + CELL + after).ceil();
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
        } else if !part.does.is_empty() && super::touch::over(ui, [end, y], [end + w, y + size::STATUS]) {
            // Read-only facts can explain why an operation is unavailable.
            // Keep them out of the tab order and leave clicks alone.
            super::tips::over_mark(ui, part.id, Tip::new(part.words, part.does));
        }
        let mut at = end + CELL;
        if let Some(icon) = part.icon {
            icon::on_face(ui, icon, [at, mid(y, size::STATUS, size::ICON)], size::ICON, 1.0, true);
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
        for (fact, fact_w) in facts {
            text(ui, &dl, at, y, size::STATUS, fact_w + 1.0, t::ON_SELECTED, fact);
            at += fact_w + 2.0 * CELL;
        }
    }
    text(ui, &dl, x + space::edge(), y, size::STATUS, end - x - space::edge(), t::ON_SELECTED, hint);
    end_at(ui, [x, y + size::STATUS]);
    hit
}

/// How wide a [`seat`] is.
pub(crate) const SEAT: f32 = 32.0;

/// The status bar's last cell, against the window's edge: a picture with no
/// words, [`SEAT`] wide at the cursor. [`status_with_seat`] leaves it that room
/// however narrow the window is.
pub(crate) fn seat(ui: &Ui, mode: Mode, id: &str, icon: Icon, tip: &Tip<'_>) -> Touch {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + SEAT, y + size::STATUS], mode.face());
    let on = tight(ui, || touch(ui, &label(tip.name, id), [SEAT, size::STATUS], tip));
    // A picture with no words: the tooltip has them.
    super::touch::cut_to(tip.name, "");
    fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::OVER_ANY, t::HELD_ANY));
    on.ring(ui, &dl, true);
    icon::on_face(ui, icon, [x + mid(0.0, SEAT, size::ICON), mid(y, size::STATUS, size::ICON)], size::ICON, 1.0, true);
    on
}

/// The box that opens the command pane: `hint`, its key and the glass.
/// It is a button: the typing happens in the pane, and it is lit while that
/// is `open`.
pub(crate) fn find(ui: &Ui, id: &str, hint: &str, tip: &Tip<'_>, width: f32, open: bool) -> Touch {
    super::field::search_button(ui, id, hint, tip, width, open)
}

/// The ground of a panel that lies over the 3D view, `size` big at the
/// cursor, which stays ([`super::touch::plate`]).
pub(crate) fn plate(ui: &Ui, size: [f32; 2]) {
    let a = ui.cursor_screen_pos();
    super::touch::plate(&theme::paint(), a, [a[0] + size[0], a[1] + size[1]]);
}

/// Paint a specimen's face behind its contents, sized to the group it wraps.
pub(super) fn surface_sample(ui: &Ui, inset: f32, body: impl FnOnce(), face: impl FnOnce([f32; 2], [f32; 2])) {
    let [x, y] = ui.cursor_screen_pos();
    let layers = theme::Layers::split();
    ui.set_cursor_screen_pos([x + inset, y + inset]);
    ui.group(body);
    let [r, b] = ui.item_rect_max();
    layers.fills();
    face([x, y], [r + inset, b + inset]);
    drop(layers);
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([r - x + inset, b - y + inset]);
}

/// Approximate a blurred box shadow with layers outside the face.
/// The cut-out keeps the shadow from darkening translucent faces.
pub(super) fn drop_shadow(
    [x, y]: [f32; 2], [r, b]: [f32; 2], offset: f32, blur: f32, opacity: f32,
    mut fill: impl FnMut([f32; 2], [f32; 2], [f32; 4]),
) {
    let opacity = if theme::is_light() { opacity * 0.5 } else { opacity };
    for (reach, shade) in [(1.0, 0.06), (0.72, 0.12), (0.48, 0.21), (0.24, 0.36)] {
        let spread = (blur * reach).round();
        let top = y + offset - spread;
        let bottom = b + offset + spread;
        let ink = theme::black(opacity * shade);
        fill([x - spread, top], [x, bottom], ink);
        fill([r, top], [r + spread, bottom], ink);
        if top < y {
            fill([x, top], [r, y], ink);
        }
        fill([x, b.max(top)], [r, bottom], ink);
    }
}

/// The key of the tool before it, in its cap.
pub(crate) fn key(ui: &Ui, chord: &str) {
    let w = super::key_strip::cap_width(ui, chord);
    let [x, y] = ui.cursor_screen_pos();
    super::key_strip::cap(ui, &theme::paint(), [x, mid(y, size::TOOL, super::key_strip::CAP)], chord, None, false);
    ui.dummy([w, size::TOOL]);
}

/// A word on a bar, before the combo it names. What comes next goes beside
/// it.
pub(crate) fn word(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.calc_text_size(words)[0].ceil();
    text(ui, &theme::paint(), x + space::icon(), y, size::TOOL, w, t::DIM, words);
    ui.dummy([w + 2.0 * space::icon(), size::TOOL]);
    ui.same_line_with_spacing(0.0, 0.0);
}

/// What a [`word`] on a bar says when nothing changes it: plain words, with
/// no box. What comes next goes beside it.
pub(crate) fn stated(ui: &Ui, id: &str, tip: &Tip<'_>, words: &str) {
    let w = ui.calc_text_size(words)[0].ceil();
    let on = touch(ui, &label(words, id), [w + 2.0 * space::icon(), size::TOOL], &tip.only_says());
    let dl = theme::paint();
    text(ui, &dl, on.min[0], on.min[1], size::TOOL, w + 1.0, t::DIM, words);
    on.ring(ui, &dl, false);
    ui.same_line_with_spacing(0.0, 0.0);
}

/// A read-only fact with its explanation on hover. It takes no focus
/// from the controls either side.
pub(crate) fn locked(ui: &Ui, id: &str, tip: &Tip<'_>, words: &str) {
    let _skip = super::touch::passed_by(ui);
    let w = ui.calc_text_size(words)[0].ceil();
    let indent = size::TOOL + space::icon();
    let on = touch(ui, &label(words, id), [w + indent, size::TOOL], &tip.only_says());
    let dl = theme::paint();
    icon::draw_tool(ui, &dl, Icon::Lock, [on.min[0], mid(on.min[1], size::TOOL, 16.0)], false);
    text(ui, &dl, on.min[0] + indent, on.min[1], size::TOOL, w + 1.0, t::DIM, words);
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
pub(crate) fn ends(ui: &Ui, width: f32, right_w: f32, draw: impl FnMut(End)) {
    ends_at(ui, width, right_w, space::icon(), space::WORD, draw);
}

fn ends_at(ui: &Ui, width: f32, right_w: f32, inset: f32, between: f32, mut draw: impl FnMut(End)) {
    let [x, y] = ui.cursor_screen_pos();
    line_at(ui, y, [x, x + width]);
    let key = ui.get_id("bar-ends").raw();
    let row = (y - ui.window_pos()[1] + ui.scroll_y()).round() as i32;
    let from = right_from(key, row, [x, x + width - 2.0 * inset], right_w);
    ui.with_clip_rect([x, y - space::icon()], [(from - between).max(x), y + size::TOOL + space::icon()], true, || draw(End::Left));
    right_end(ui, key, row, [from, y], right_w, || draw(End::Right));
}

thread_local! {
    /// How much wider the right end of each bar was last frame than its
    /// page said, by its window and its height there.
    static WIDER: RefCell<HashMap<(u32, i32), f32>> = RefCell::default();
}

/// Where a right end said to be `right_w` wide starts, to end at `end`. A
/// page that counts its tools and not the gaps between them still leaves as
/// much room at the right as at the left.
fn right_from(key: u32, row: i32, [start, end]: [f32; 2], right_w: f32) -> f32 {
    let wider = WIDER.with_borrow(|all| all.get(&(key, row)).copied().unwrap_or_default());
    (end - right_w - wider).max(start)
}

/// Draws a right end at `at` and keeps how wide it came out for the next
/// frame.
fn right_end(ui: &Ui, key: u32, row: i32, at: [f32; 2], right_w: f32, draw: impl FnOnce()) {
    ui.set_cursor_screen_pos(at);
    ui.group(draw);
    let drawn = ui.item_rect_max()[0] - at[0];
    let wider = if drawn > 1.0 && right_w > 0.0 { (drawn - right_w).round() } else { 0.0 };
    WIDER.with_borrow_mut(|all| all.insert((key, row), wider));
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
pub(crate) fn tools(ui: &Ui, id: &str, width: f32, right_w: f32, draw: impl FnMut(End, f32)) {
    tools_at(ui, id, width, right_w, [space::icon(), space::WORD], draw);
}

fn tools_at(ui: &Ui, id: &str, width: f32, right_w: f32, [inset, between]: [f32; 2], mut draw: impl FnMut(End, f32)) {
    let [x, y] = ui.cursor_screen_pos();
    line_at(ui, y, [x, x + width]);
    let key = ui.get_id(id).raw();
    let from = right_from(key, 0, [x, x + width - 2.0 * inset], right_w);
    let room = (from - between - x).max(0.0);
    let gap = TOOL_GAP.get();
    let cut = ENDED.with_borrow(|all| all.get(&key).and_then(|ends| whole(ends, room, gap + size::TOOL)));
    let end = x + cut.unwrap_or(room);
    let clip = [end, y + size::TOOL + space::icon()];
    let drawn = within([x + room, f32::MAX], || {
        parts(ui, 0, Room::To(end), || ui.with_clip_rect([x, y - space::icon()], clip, true, || draw(End::Left, room)))
    });
    ENDED.with_borrow_mut(|all| all.insert(key, drawn.ends.into_iter().map(|at| at - x).collect()));
    // Where nothing stands whole the arrow may take the space before the right
    // end: without it no tool of a narrow window is to be reached.
    if let Some(cut) = cut.filter(|_| from - x >= size::TOOL) {
        ui.set_cursor_screen_pos([if cut > 0.0 { x + cut + gap } else { x }, y]);
        let open = Tool::new(id, Icon::Down, "The other tools", "Shows what has no room in this bar").on(drawn.lit).show(ui);
        fly_out(ui, id, open, || draw(End::Left, ui.io().display_size()[0]));
    }
    right_end(ui, key, 0, [from, y], right_w, || draw(End::Right, right_w));
}

/// The room between the two ends of a pane's bar.
fn pane_between(right_w: f32) -> f32 {
    if right_w > 0.0 { PANE_INSET } else { 0.0 }
}

pub(crate) fn pane_header(ui: &Ui, width: f32, draw: impl FnOnce()) {
    command_face(ui, width, size::PANE_TOOLS);
    pane_spacing(draw);
}

/// The tools over a pane's content, `width` wide and
/// [`size::PANE_TOOLS`] tall: their two [`ends`] on the document toolbar face. What follows starts under them.
pub(crate) fn pane_tools(ui: &Ui, width: f32, right_w: f32, draw: impl FnMut(End)) {
    let [x, y] = ui.cursor_screen_pos();
    command_face(ui, width, size::PANE_TOOLS);
    ui.set_cursor_screen_pos([x + PANE_INSET, mid(y, size::PANE_TOOLS, size::TOOL)]);
    pane_spacing(|| ends_at(ui, width, right_w, PANE_INSET, pane_between(right_w), draw));
    end_at(ui, [x, y + size::PANE_TOOLS]);
}

/// The same with [`tools`] for its ends: what does not stand whole at the
/// left is behind an arrow.
pub(crate) fn pane_bar(ui: &Ui, id: &str, width: f32, right_w: f32, draw: impl FnMut(End, f32)) {
    let [x, y] = ui.cursor_screen_pos();
    command_face(ui, width, size::PANE_TOOLS);
    ui.set_cursor_screen_pos([x + PANE_INSET, mid(y, size::PANE_TOOLS, size::TOOL)]);
    pane_spacing(|| tools_at(ui, id, width, right_w, [PANE_INSET, pane_between(right_w)], draw));
    end_at(ui, [x, y + size::PANE_TOOLS]);
}

/// Words said among a bar's tools, dim: a count, a state.
pub(crate) fn said(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.calc_text_size(words)[0].ceil();
    text(ui, &theme::paint(), x, y, size::TOOL, w + 1.0, t::DIM, words);
    ui.dummy([w, size::TOOL]);
}

/// How a whole pane stands, said among its bar's tools: an icon and words.
pub(crate) fn stands(ui: &Ui, level: super::feedback::Level, words: &str) {
    let w = ui.calc_text_size(words)[0].ceil() + size::ICON + space::WORD + 1.0;
    centred(ui, size::MESSAGE_ROW, || super::feedback::message(ui, level, words, w));
}

/// Horizontal space to reserve for a document bar's next control and divider.
/// Window bars retain their narrower pitch.
pub(crate) const DOCUMENT_NEXT: f32 = space::ICON;
pub(crate) const DOCUMENT_GAP: f32 = 2.0 * (DOCUMENT_NEXT + RULE_MARGIN) + 1.0;

/// The room a gap between two groups of a window bar takes ([`gap`]).
/// In a bar of a document's tools it is [`gap_width`].
pub(crate) const GAP: f32 = 2.0 * (NEXT + RULE_MARGIN) + 1.0;
/// The room between two parts of a group ([`next`]). In a bar of a
/// document's tools it is [`next_width`].
pub(crate) const NEXT: f32 = 2.0;

/// Space between facts in a glass chip.
pub(crate) const CHIP_GAP: f32 = 12.0;

/// The chip at the foot of the 3D view, its left end at `at` and its foot
/// there too: a name, then what is said of it, dim. At most `room` wide.
pub(crate) fn facts(ui: &Ui, at: [f32; 2], room: f32, name: &str, facts: &str) {
    let inset = 2.0 * space::WORD;
    let name_w = ui.calc_text_size(name)[0].min((room - inset).max(0.0)).ceil();
    let facts_w = if facts.is_empty() { 0.0 } else { ui.calc_text_size(facts)[0].ceil() + CHIP_GAP };
    let w = (name_w + facts_w + inset).min(room);
    let [x, y] = [at[0], at[1] - size::TOOL];
    ui.set_cursor_screen_pos([x, y]);
    plate(ui, [w, size::TOOL]);
    let dl = theme::paint();
    text(ui, &dl, x + space::WORD, y, size::TOOL, name_w + 1.0, t::TEXT, name);
    let after = x + space::WORD + name_w + CHIP_GAP;
    text(ui, &dl, after, y, size::TOOL, x + w - space::WORD - after + 1.0, t::LABEL, facts);
}

/// [`facts`] over a point of a picture: its middle at `at`, moved to stand
/// whole between `min` and `max`.
pub(crate) fn facts_at(ui: &Ui, at: [f32; 2], [min, max]: [[f32; 2]; 2], name: &str, said: &str) {
    let gap = if said.is_empty() { 0.0 } else { CHIP_GAP };
    let w = ui.calc_text_size(name)[0].ceil() + gap + ui.calc_text_size(said)[0].ceil() + 2.0 * space::WORD;
    let x = (at[0] - w * 0.5).min(max[0] - w - space::WORD).max(min[0] + space::WORD).round();
    let foot = (at[1] + size::TOOL * 0.5).min(max[1] - space::WORD).max(min[1] + space::WORD + size::TOOL).round();
    facts(ui, [x, foot], max[0] - min[0], name, said);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_tools_leave_four_points_at_each_end() {
        assert_eq!(PANE_INSET, 4.0);
        assert_eq!(GRIP_WIDTH + 2.0 * GRIP_MARGIN, 9.0);
        assert_eq!(GAP, 13.0);
        assert_eq!(DOCUMENT_GAP, 17.0);
        let ends = [24.0, 48.0, 72.0];
        let room = 58.0 - 2.0 * PANE_INSET;
        pane_spacing(|| {
            assert!(pane_commands());
            assert_eq!(TOOL_GAP.get(), NEXT);
            assert_eq!(whole(&ends, room, TOOL_GAP.get() + size::TOOL), Some(24.0));
        });
        document_tools(|| {
            assert_eq!(TOOL_GAP.get(), DOCUMENT_NEXT);
            pane_spacing(|| assert_eq!(TOOL_GAP.get(), NEXT));
            assert_eq!(TOOL_GAP.get(), DOCUMENT_NEXT);
        });
        assert_eq!(TOOL_GAP.get(), 2.0);
    }

    #[test]
    fn a_bar_keeps_the_tools_that_stand_whole_and_leaves_room_for_its_arrow() {
        let ends = [24.0, 90.0, 148.0];
        assert_eq!(whole(&ends, 148.0, 26.0), None, "all of them fit");
        assert_eq!(whole(&ends, 147.0, 26.0), Some(90.0));
        assert_eq!(whole(&ends, 100.0, 26.0), Some(24.0), "the arrow needs room too");
        assert_eq!(whole(&ends, 30.0, 26.0), Some(0.0), "none stands beside the arrow");
        assert_eq!(whole(&[], 30.0, 26.0), None);
    }

    /// A page that counts its two tools and not the gap between them still
    /// has them end as far from the right as the first starts from the left.
    #[cfg(feature = "native")]
    #[test]
    fn a_bar_has_as_much_room_at_its_right_as_at_its_left() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = crate::headless::Headless::new([400.0, 200.0], 1.0).unwrap();
        let mut ends = [0.0; 4];
        for _ in 0..3 {
            h.draw(|ui| {
                ui.window("##bar-ends").build(|| {
                    let [x, _] = ui.cursor_screen_pos();
                    ends[0] = x;
                    ends[3] = x + 200.0;
                    pane_tools(ui, 200.0, 2.0 * size::TOOL, |end| match end {
                        End::Left => {
                            Tool::new("bar-first", Icon::Add, "First", "Is a tool").show(ui);
                            ends[1] = ui.item_rect_min()[0];
                        }
                        End::Right => {
                            Tool::new("bar-second", Icon::Add, "Second", "Is a tool").show(ui);
                            next(ui);
                            Tool::new("bar-last", Icon::Add, "Last", "Is a tool").show(ui);
                            ends[2] = ui.item_rect_max()[0];
                        }
                    });
                });
            })
            .unwrap();
        }
        assert_eq!(ends[1] - ends[0], PANE_INSET);
        assert_eq!(ends[3] - ends[2], PANE_INSET);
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

#[cfg(test)]
mod action_tests {
    use super::*;
    use crate::ui::kit::button::ButtonKind;

    /// A page puts a control on a bar and nothing else: whatever its
    /// height, its middle is the bar's. Under the bar it stays where it is.
    #[cfg(feature = "native")]
    #[test]
    fn every_control_on_a_bar_shares_its_middle_line() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([800.0, 300.0], 1.0) else {
            return;
        };
        let mut seen = false;
        h.draw(|ui| {
            ui.window("##bar-line").size([700.0, 200.0], dear_imgui_rs::Condition::Always).build(|| {
                let [x, y] = ui.cursor_screen_pos();
                let middle = |height: f32| stand(ui, height, || {
                    let top = ui.cursor_screen_pos()[1];
                    ui.dummy([40.0, height]);
                    top + height * 0.5
                });
                pane_bar(ui, "bar-line", 600.0, 100.0, |end, _| {
                    for height in [size::field(), size::SEARCH, size::field()] {
                        assert_eq!(middle(height), y + size::PANE_TOOLS * 0.5, "{height} tall");
                        next(ui);
                    }
                    if matches!(end, End::Left) {
                        word(ui, "Lens");
                        assert_eq!(middle(size::field()), y + size::PANE_TOOLS * 0.5, "after a word");
                    }
                });
                let below = y + size::PANE_TOOLS + 10.0;
                ui.set_cursor_screen_pos([x, below]);
                assert_eq!(middle(size::field()), below + size::field() * 0.5, "off the bar");
                seen = true;
            });
        });
        assert!(seen);
    }

    #[test]
    fn an_item_fits_up_to_the_edge_and_wraps_past_it() {
        assert!(fits(50.0, 6.0, 44.0, 100.0));
        assert!(!fits(50.0, 6.0, 44.5, 100.0));
    }

    /// Skipped without a wgpu adapter.
    #[cfg(feature = "native")]
    #[test]
    fn a_group_wraps_and_leaves_no_line_after_it() {
        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([800.0, 700.0], 1.0) else {
            return;
        };
        h.draw(|ui| {
            let window = ui
                .window("Actions###actions-test")
                .size([220.0, 400.0], dear_imgui_rs::Condition::Always);
            window.build(|| {
                let gap = ui.clone_style().item_spacing();
                let primary = "Key node###key-measure";
                let width = action_width(ui, primary, ButtonKind::Primary);
                action_group(ui, |row| {
                    row.button(primary, ButtonKind::Primary);
                    assert_eq!(ui.item_rect_size()[0], width);
                    row.item(320.0, |ui| {
                        ui.invisible_button("oversize", [320., 20.]);
                        assert_eq!(
                            ui.item_rect_min()[0],
                            ui.window_pos()[0] + ui.clone_style().window_padding()[0]
                        );
                    });
                });
                let rects = action_group(ui, |row| {
                    ["a", "b", "c"].map(|id| {
                        row.item(80.0, |ui| {
                            ui.invisible_button(id, [80.0, 20.0]);
                            (ui.item_rect_min(), ui.item_rect_max())
                        })
                    })
                });
                let [a, b, c] = rects;
                assert_eq!(b.0[1], a.0[1], "the second shares the line");
                assert_eq!(b.0[0], a.1[0] + gap[0]);
                assert_eq!(c.0[0], a.0[0], "the third wraps to the left edge");
                assert_eq!(c.0[1], a.1[1] + gap[1]);
                assert_eq!(ui.cursor_screen_pos(), [a.0[0], c.1[1] + gap[1]]);
            });
        })
        .unwrap();
    }
}

pub(crate) fn same_line_if_fits(ui: &Ui, label: &str) {
    same_line_with_room(ui, crate::ui::kit::menu::rich::menu_width(ui, label));
}

pub(crate) fn same_line_with_room(ui: &Ui, width: f32) {
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    if ui.item_rect_max()[0] + width <= right {
        ui.same_line();
    }
}
