//! What Home, and the pages that begin like it, are made of: the bar over a
//! section, commands as links, the rows of where the user was, what waits
//! for an answer, what is under way, numbered steps, the things that can be
//! made, what is new and the games found.
//!
//! Each is drawn at the cursor across a width it is given, and leaves the
//! cursor under itself. They stand edge to edge: a list of rows has a line
//! between two of them and no gap.

use dear_imgui_rs::Ui;

use super::button::{Button, Tone, Tool};
use super::card::{Shown, picture as card_picture};
pub(crate) use super::card::topic::Topic;
use super::icon::{self, Icon};
use super::layout::{Area, Pad, Stick};
use super::row::RowGrid;
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Touch, cut_to, end_at, fill, label, line, mid, text, tight, touch, wash};
use crate::theme::{self, Paint};

/// The bar over a section, and what is kept clear inside its two ends and
/// those of the rows under it.
pub(crate) const SECTION: f32 = 28.0;
pub(crate) const INSET: f32 = 12.0;
/// A row of [`Link`]s, and one of [`Was`].
pub(crate) const LINK: f32 = 22.0;
pub(crate) const WAS: f32 = LINK;
/// A line of words that go over several.
const LINE: f32 = 16.0;
/// Over and under a row of words.
const ROW_PAD: f32 = 6.0;

/// Words over as many lines as they need, from `y` down. How tall they are.
fn flow(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], width: f32, step: f32, ink: [f32; 4], words: &str) -> f32 {
    let lines = crate::ui::kit::words::wrap_lines(ui, words, width);
    for (n, words) in lines.iter().enumerate() {
        text(ui, dl, x, y + n as f32 * step, step, width + 1.0, ink, words);
    }
    lines.len() as f32 * step
}

/// How tall [`flow`] is.
fn flow_h(ui: &Ui, width: f32, step: f32, words: &str) -> f32 {
    if words.is_empty() { 0.0 } else { crate::ui::kit::words::wrap_lines(ui, words, width).len() as f32 * step }
}

/// The line under a row of a list, `width` wide.
fn under(dl: &Paint, x: f32, foot: f32, width: f32) {
    fill(dl, [x, foot - 1.0], [x + width, foot], t::ROW_LINE);
}

/// The bar over a section: its title, and at its right end what `draw`
/// draws, which is `right` big.
pub(crate) fn section<T>(ui: &Ui, title: &str, width: f32, right: [f32; 2], draw: impl FnOnce() -> T) -> T {
    let band = Area::here(ui, [width, SECTION]);
    let (a, b) = band.corners();
    let inside = band.pad(Pad::sides(INSET, 0.0));
    let (title_at, _) = inside.corners();
    let (action, _) = inside.stick(Stick::Right, right).corners();
    let gap = if right[0] > 0.0 { space::WORD } else { 0.0 };
    {
        let dl = theme::paint();
        wash(&dl, a, b, t::BAND);
        fill(&dl, a, [b[0], a[1] + 1.0], t::BAND_EDGE);
        fill(&dl, [a[0], b[1] - 1.0], b, t::LINE);
        let _bold = crate::ui::kit::words::push_bold(ui);
        text(ui, &dl, title_at[0], title_at[1], SECTION, action[0] - title_at[0] - gap, t::TEXT, title);
    }
    ui.set_cursor_screen_pos(action);
    let out = draw();
    end_at(ui, [a[0], b[1]]);
    out
}

/// How wide a section's title is, for what has to fit beside it.
pub(crate) fn title_width(ui: &Ui, title: &str) -> f32 {
    let _bold = crate::ui::kit::words::push_bold(ui);
    ui.calc_text_size(title)[0].ceil()
}

/// A [`section`] with dim words at its right: a count, the keys that open
/// it.
pub(crate) fn section_note(ui: &Ui, title: &str, note: &str, width: f32) {
    let w = ui.calc_text_size(note)[0].ceil();
    section(ui, title, width, [w, size::ROW], || {
        let [x, y] = ui.cursor_screen_pos();
        text(ui, &theme::paint(), x, y, size::ROW, w + 1.0, t::DIM, note);
    });
}

/// A [`section`] with a link at its right. Whether that was pressed.
pub(crate) fn section_link(ui: &Ui, title: &str, link: &Button<'_>, width: f32) -> bool {
    let link = link.tone(Tone::Link);
    section(ui, title, width, [link.natural(ui), size::BUTTON], || link.show(ui))
}

/// A quick action with its key cap at the far end of the face.
pub(crate) enum Quick {
    Search,
    Action(Icon),
}

impl Quick {
    pub(crate) const fn height(&self) -> f32 {
        match self { Self::Search => 36.0, Self::Action(_) => 32.0 }
    }

    pub(crate) fn show(&self, ui: &Ui, id: &str, tip: Tip<'_>, width: f32) -> bool {
        use super::keys::cap;
        let h = self.height();
        let on = touch(ui, &label(tip.name, id), [width, h], &tip);
        let dl = theme::paint();
        let search = matches!(self, Self::Search);
        let shown = match self {
            Self::Search => Icon::Search,
            Self::Action(icon) => *icon,
        };
        if search {
            fill(&dl, on.min, on.max, on.ease(t::FIELD, t::FIELD_HOVER, t::BUTTON_PRESS));
        } else {
            let top = on.ease(t::QUICK_ACTION, t::BUTTON_HOVER, t::BUTTON_PRESS);
            let foot = on.ease(t::FIELD, t::BUTTON_HOVER, t::BUTTON_PRESS);
            dl.add_rect_down(on.min, on.max, theme::ink(top), theme::ink(foot));
        }
        let edge = if search || on.focused { t::LINK } else { t::BUTTON_LINE };
        line(&dl, on.min, on.max, edge);
        let pad = INSET.min(width * 0.1);
        let left = on.min[0] + pad;
        let mut right = on.max[0] - pad;
        if right - left >= size::ICON {
            icon::draw_on(ui, &dl, shown, [left, mid(on.min[1], h, size::ICON)], size::ICON, 1.0);
        }
        let left = left + size::ICON + space::WORD;
        let chord = tip.key.chord();
        let cap = cap::width(ui, &chord);
        if cap > 0.0 && right - left > cap + space::WORD + 36.0 {
            let y = mid(on.min[1], h, cap::HEIGHT);
            cap::draw(ui, &dl, [[right - cap, y], [right, y + cap::HEIGHT]], &chord);
            right -= cap + space::WORD;
        }
        let _font = search.then(|| ui.push_font_with_size(None, 14.0));
        text(ui, &dl, left, on.min[1], h, right - left, if search { t::DIM } else { t::TEXT }, tip.name);
        on.ring(ui, &dl, false);
        on.clicked
    }
}

/// A plain section heading with a link at the right.
pub(crate) fn quick_heading(ui: &Ui, area: Area, title: &str, action: Button<'_>) -> bool {
    let width = action.natural(ui).min(if title.is_empty() { area.width() } else { area.width() * 0.6 });
    let pos = area.stick(Stick::Right, [width, size::button()]);
    {
        let _title = super::words::push_title_at(ui, 14.0);
        let (a, _) = area.corners();
        text(ui, &theme::paint(), a[0], a[1], area.height(), (area.width() - width - space::WORD).max(0.0), t::TEXT, title);
    }
    pos.draw(ui, |area| action.width(area.width()).show(ui)).unwrap_or(false)
}

/// A command, a document or a guide, as an icon and a link.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Link<'a> {
    pub id: &'a str,
    pub icon: Icon,
    /// Its words, what it does, and its keys, which stand at its right.
    pub tip: Tip<'a>,
    pub off: Option<&'a str>,
}

impl<'a> Link<'a> {
    pub(crate) fn new(id: &'a str, icon: Icon, tip: Tip<'a>) -> Self {
        Self { id, icon, tip, off: None }
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Draw it across `width`. Whether it was pressed.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> bool {
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [width, LINK], &self.tip));
        let dl = theme::paint();
        let y = on.min[1];
        let grid = RowGrid::new(ui, on.min[0], width, 0, 0.0);
        icon::draw_at(ui, self.icon, [grid.icon, mid(y, LINK, size::ICON)], size::ICON, if self.off.is_some() { 0.6 } else { 1.0 });
        let chord = self.tip.key.chord();
        super::audit::row(ui, self.id, grid, y, LINK);
        let fit = grid.fit(ui, self.tip.name, &chord);
        let ink = on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS);
        let w = text(ui, &dl, grid.name, y, LINK, fit.room, ink, self.tip.name);
        if on.hovered {
            fill(&dl, [grid.name, y + LINK - 5.0], [grid.name + w, y + LINK - 4.0], ink);
        }
        text(ui, &dl, fit.x, y, LINK, fit.width, t::DIM, fit.value);
        on.ring(ui, &dl, false);
        on.clicked
    }
}

/// A photo or illustration, inside a frame.
pub(in crate::ui) fn picture(ui: &Ui, dl: &Paint, a: [f32; 2], size: [f32; 2], shown: Option<Shown>, icon: Icon) {
    let b = [a[0] + size[0], a[1] + size[1]];
    card_picture::preview(ui, dl, a, b, shown, icon);
    line(dl, a, b, t::LINE);
}

/// Somewhere the user was: one row of a list of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Was<'a> {
    pub id: &'a str,
    /// Its name, and where it is and when it was saved.
    pub tip: Tip<'a>,
    pub picture: Option<Shown>,
    pub icon: Icon,
    /// What it is: "Vehicle".
    pub kind: &'a str,
    /// It holds work that is not kept: its name ends in a star.
    pub unsaved: bool,
    /// What was done to it.
    pub said: &'a str,
    pub package: &'a str,
    pub when: &'a str,
    pub selected: bool,
    /// Its list has the keyboard.
    pub focused: bool,
}

/// The columns of a [`Was`]: where each starts in the row and how wide it
/// is. A width of 0 is one there is no room for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct WasColumns {
    name: (f32, f32),
    said: (f32, f32),
    package: (f32, f32),
}

/// A row's picture, its last two columns and the gap between any two.
const WAS_PICTURE: [f32; 2] = [size::ICON; 2];
const WAS_PACKAGE: f32 = 104.0;
const WAS_WHEN: f32 = 88.0;
/// The least a row is wide to say what was done, and to name the package.
const WAS_SAYS: f32 = 700.0;
const WAS_NAMES_PACKAGE: f32 = 440.0;

fn was_columns(grid: RowGrid) -> WasColumns {
    let width = grid.end - grid.icon;
    let x = grid.name;
    let mut end = grid.value - WAS_WHEN - space::WORD;
    let mut package = (end, 0.0);
    if width >= WAS_NAMES_PACKAGE {
        package = (end - WAS_PACKAGE, WAS_PACKAGE);
        end = package.0 - space::WORD;
    }
    let room = (end - x).max(0.0);
    if width < WAS_SAYS {
        return WasColumns { name: (x, room), said: (x, 0.0), package };
    }
    let name = ((room - space::WORD) * 1.05 / 2.95).floor();
    WasColumns { name: (x, name), said: (x + name + space::WORD, room - space::WORD - name), package }
}

impl Was<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        let detail = format!("{} · {}\n{}", self.kind, self.when, self.tip.note);
        let on = tight(ui, || touch(ui, &label(self.tip.name, self.id), [width, WAS], &self.tip.note(&detail)));
        crate::ui::interact::copy_cursor_row(ui, &[self.tip.name, self.kind, self.said, self.package, self.when], Some(self.selected && self.focused));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, super::row::row_fill(&on, self.selected, self.focused));
        let lit = self.selected && self.focused;
        if !lit {
            under(&dl, on.min[0], on.max[1], width);
        }
        let [ink, label_ink, dim] = if lit { [t::ON_SELECTED, t::ON_SELECTED, t::ON_SELECTED_NOTE] } else { [t::TEXT, t::LABEL, t::DIM] };
        let [x, y] = on.min;
        let grid = RowGrid::new(ui, x, width, 0, 0.0);
        super::audit::row(ui, self.id, grid, y, WAS);
        picture(ui, &dl, [grid.icon, mid(y, WAS, size::ICON)], WAS_PICTURE, self.picture, self.icon);
        let c = was_columns(grid);
        let star = if self.unsaved { "*" } else { "" };
        let name = format!("{}{star}", self.tip.name);
        let fit = grid.fit(ui, &name, self.when);
        let room = if c.package.1 == 0.0 { fit.room } else { fit.room.min(c.name.1) };
        text(ui, &dl, c.name.0, y, WAS, room, ink, &name);
        for ((at, w), colour, words) in [(c.said, label_ink, self.said), (c.package, dim, self.package)] {
            if w > 0.0 && at + w < fit.x && ui.calc_text_size(words)[0] <= w {
                text(ui, &dl, at, y, WAS, w, colour, words);
            }
        }
        text(ui, &dl, fit.x, y, WAS, fit.width, dim, fit.value);
        on.ring(ui, &dl, lit);
        on
    }
}

/// An icon and a line about something, over as many lines as it needs.
pub(crate) fn fact(ui: &Ui, icon: Icon, words: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    icon::draw(ui, icon, [x, mid(y, size::ROW, size::ICON)]);
    let left = size::ICON + space::WORD;
    let tall = flow(ui, &dl, [x + left, y + 2.0], width - left, LINE, t::TEXT, words);
    end_at(ui, [x, y + (tall + 4.0).max(size::ROW)]);
}

/// One thing that waits for an answer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Want<'a> {
    pub id: &'a str,
    pub icon: Icon,
    pub words: &'a str,
    /// Where it is, or since when; "" for none.
    pub note: &'a str,
    /// Why it matters, and where a press on its words goes.
    pub why: &'a str,
    /// The one thing to do about it: its word and what it does.
    pub act: (&'a str, &'a str),
    /// The other answer, when there are two.
    pub other: Option<(&'a str, &'a str)>,
    /// Why neither can be pressed now.
    pub off: Option<&'a str>,
}

/// What was pressed of a [`Want`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Act,
    Other,
    /// Its words: go to where it is put right.
    Go,
}

impl Want<'_> {
    /// Draw it across `width`: its words with the answer at their right, or
    /// two answers under them. The ids are `{id}` for the answer,
    /// `{id}-other` and `{id}-go` for the words.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<Answer> {
        let [x, y] = ui.cursor_screen_pos();
        let act = Button::new(self.id, self.act.0, self.act.1).tone(Tone::Link).off(self.off);
        let act_w = act.natural(ui);
        let beside = self.other.is_none();
        let wide = if beside { width - act_w - INSET - space::WORD } else { width };
        let left = INSET + size::ICON + space::WORD;
        let room = (wide - left - if beside { 0.0 } else { INSET }).max(40.0);
        let words = crate::ui::kit::words::wrap_lines(ui, self.words, room);
        let note_h = flow_h(ui, room, LINE, self.note);
        let tall = 2.0 * ROW_PAD + words.len() as f32 * LINE + note_h;

        let mut hit = None;
        let tip = Tip::new(self.words, self.why).note(self.note);
        let on = tight(ui, || touch(ui, &label(self.words, &format!("{}-go", self.id)), [wide, tall], &tip));
        if let [first, _, ..] = words.as_slice() {
            cut_to(self.words, first);
        }
        if on.clicked {
            hit = Some(Answer::Go);
        }
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        icon::draw(ui, self.icon, [x + INSET, y + ROW_PAD]);
        for (n, words) in words.iter().enumerate() {
            text(ui, &dl, x + left, y + ROW_PAD + n as f32 * LINE, LINE, room + 1.0, t::TEXT, words);
        }
        if note_h > 0.0 {
            flow(ui, &dl, [x + left, y + ROW_PAD + words.len() as f32 * LINE], room, LINE, t::DIM, self.note);
        }
        on.ring(ui, &dl, false);

        let mut foot = y + tall;
        let at = if beside { [x + width - INSET - act_w, y + ROW_PAD - 2.0] } else { [x + left, foot - 2.0] };
        ui.set_cursor_screen_pos(at);
        if act.show(ui) {
            hit = Some(Answer::Act);
        }
        if let Some((words, does)) = self.other {
            ui.set_cursor_screen_pos([at[0] + act_w + 2.0 * space::WORD, at[1]]);
            if Button::new(&format!("{}-other", self.id), words, does).tone(Tone::Link).off(self.off).show(ui) {
                hit = Some(Answer::Other);
            }
            foot += size::BUTTON + space::ICON;
        }
        under(&dl, x, foot + 1.0, width);
        end_at(ui, [x, foot + 1.0]);
        hit
    }
}

/// Something under way.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Running<'a> {
    pub id: &'a str,
    pub words: &'a str,
    /// What it is on now; "" when it does not say.
    pub step: &'a str,
    /// How far it is, in words and as a share.
    pub amount: &'a str,
    pub done: Option<f32>,
    /// What stopping it does, when it can be stopped.
    pub stops: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunningHit {
    /// Its words: show what it has said.
    Show,
    Stop,
}

impl Running<'_> {
    /// Draw it across `width`. Its cross has the id `{id}-stop`.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<RunningHit> {
        const BAR: f32 = 4.0;
        let [x, y] = ui.cursor_screen_pos();
        let stop = if self.stops.is_some() { size::BUTTON + space::ICON } else { 0.0 };
        let wide = width - if stop > 0.0 { stop + INSET } else { 0.0 };
        let step = if self.step.is_empty() { 0.0 } else { LINE };
        let words_h = space::EDGE + LINE + step + space::ICON;
        let tip = Tip::new(self.words, "Opens Output at what it has said").note(self.step);
        let on = tight(ui, || touch(ui, &label(self.words, self.id), [wide, words_h], &tip));
        let mut hit = on.clicked.then_some(RunningHit::Show);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        let end = x + width - INSET - stop;
        let amount_w = ui.calc_text_size(self.amount)[0];
        text(ui, &dl, end - amount_w, y + space::EDGE, LINE, amount_w + 1.0, t::DIM, self.amount);
        text(ui, &dl, x + INSET, y + space::EDGE, LINE, end - amount_w - space::WORD - x - INSET, t::TEXT, self.words);
        text(ui, &dl, x + INSET, y + space::EDGE + LINE, LINE, end - x - INSET, t::DIM, self.step);
        on.ring(ui, &dl, false);
        if let Some(does) = self.stops {
            ui.set_cursor_screen_pos([end + space::ICON, y + space::EDGE - 2.0]);
            if Tool::new(&format!("{}-stop", self.id), Icon::Close, "Stop", does).side(size::BUTTON).show(ui) {
                hit = Some(RunningHit::Stop);
            }
        }
        ui.set_cursor_screen_pos([x + INSET, y + words_h]);
        super::feedback::progress_of(ui, width - 2.0 * INSET, BAR, self.done);
        end_at(ui, [x, y + words_h + BAR + space::EDGE]);
        hit
    }
}

/// How far a numbered step is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Done,
    /// The one to do now.
    Next,
    Later,
}

/// Of `done`, a flag a step, how far step `n` is: the first that is not
/// done is the next.
pub(crate) fn stage(done: &[bool], n: usize) -> Stage {
    match done.get(n) {
        Some(true) => Stage::Done,
        _ if done.iter().position(|d| !d) == Some(n) => Stage::Next,
        _ => Stage::Later,
    }
}

/// A step's number in its circle, or its tick.
pub(super) const MARK: f32 = 20.0;

pub(super) fn mark(ui: &Ui, dl: &Paint, at: [f32; 2], n: usize, stage: Stage) {
    let (face, ink) = match stage {
        Stage::Done => (t::STEP_DONE, t::ON_SELECTED),
        Stage::Next => (t::ACCENT, t::ON_SELECTED),
        Stage::Later => (t::BUTTON, t::LABEL),
    };
    let r = MARK * 0.5;
    dl.add_circle([at[0] + r, at[1] + r], r, theme::ink(face)).filled(true).build();
    if stage == Stage::Done {
        // The 12-point tick inside the same 20-point circle as the number.
        let point = |x, y| [at[0] + space::ICON + x, at[1] + space::ICON + y];
        let joint = point(5.0, 8.5);
        for end in [point(2.5, 6.0), point(9.5, 3.5)] {
            dl.add_line(joint, end, theme::ink(ink)).thickness(1.8).build();
        }
        return;
    }
    let _bold = crate::ui::kit::words::push_bold(ui);
    let _caption = ui.push_font_with_size(None, theme::CAPTION_SIZE);
    let words = (n + 1).to_string();
    let w = ui.calc_text_size(&words)[0];
    text(ui, dl, at[0] + ((MARK - w) * 0.5).round(), at[1], MARK, MARK, ink, &words);
}

/// Between two steps of a line of them.
const STEPS_GAP: f32 = 20.0;

/// How wide [`steps`] is.
pub(crate) fn steps_width(ui: &Ui, steps: &[(&str, &str)]) -> f32 {
    let words: f32 = steps.iter().map(|(words, _)| (ui.calc_text_size(words)[0] + MARK + space::WORD).ceil()).sum();
    words + STEPS_GAP * steps.len().saturating_sub(1) as f32
}

/// Numbered steps side by side, each its words and what a press on it
/// does. The one pressed.
pub(crate) fn steps(ui: &Ui, id: &str, steps: &[(&str, &str)], done: &[bool]) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let mut at = [x, y];
    let mut hit = None;
    for (n, (words, does)) in steps.iter().enumerate() {
        let w = (ui.calc_text_size(words)[0] + MARK + space::WORD).ceil();
        ui.set_cursor_screen_pos(at);
        let on = touch(ui, &label(words, &format!("{id}-{n}")), [w, MARK], &Tip::new(words, does));
        let dl = theme::paint();
        let stage = stage(done, n);
        mark(ui, &dl, on.min, n, stage);
        let rest = if stage == Stage::Next { t::LINK } else { t::DIM };
        let ink = on.ease(rest, t::ACCENT_HOVER, t::ACCENT_PRESS);
        text(ui, &dl, on.min[0] + MARK + space::WORD, on.min[1], MARK, w, ink, words);
        on.ring(ui, &dl, false);
        if on.clicked {
            hit = Some(n);
        }
        at[0] += w + STEPS_GAP;
    }
    end_at(ui, [x, y + MARK]);
    hit
}

const STEP_HEIGHT: f32 = 44.0;
const STEP_INSET: f32 = 16.0;
const STEP_MARK: f32 = size::ICON;
const DISC_STEP_HEIGHT: f32 = 40.0;
const DISC_STEP_INSET: f32 = 20.0;

/// Where the words of a [`step`] start.
pub(crate) const STEP_WORDS: f32 = STEP_INSET + STEP_MARK + space::WORD;

/// One step of a list of them, `width` wide: its mark, what it is and a
/// line about it.
pub(crate) fn step(ui: &Ui, n: usize, stage: Stage, title: &str, about: &str, width: f32) {
    step_open(ui, n, stage, title, about, width);
    rule(ui, width);
}

/// The line that ends a row of a page, just over the cursor.
pub(crate) fn rule(ui: &Ui, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    under(&theme::paint(), x, y, width);
}

/// A [`step`] with room for its controls below, inset by [`STEP_WORDS`].
pub(crate) fn step_open(ui: &Ui, n: usize, stage: Stage, title: &str, about: &str, width: f32) {
    step_outcome(ui, n, stage, title, about, "", width);
}

/// A step with a trailing outcome supplied by the page.
pub(crate) fn step_outcome(ui: &Ui, n: usize, stage: Stage, title: &str, about: &str, outcome: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    if title.is_empty() && about.is_empty() && outcome.is_empty() {
        // Home's disc reader supplies its own text and row.
        mark(ui, &dl, [x + DISC_STEP_INSET, mid(y, DISC_STEP_HEIGHT, MARK)], n, stage);
        end_at(ui, [x, y + DISC_STEP_HEIGHT]);
        return;
    }

    if stage == Stage::Next {
        fill(&dl, [x, y], [x + width, y + STEP_HEIGHT], t::VALUE);
    }
    let mark_x = x + STEP_INSET;
    if stage == Stage::Done {
        icon::draw_at(ui, Icon::Done, [mark_x, mid(y, STEP_HEIGHT, STEP_MARK)], STEP_MARK, 1.0);
    } else {
        let number = (n + 1).to_string();
        let top = mid(y, STEP_HEIGHT, STEP_MARK);
        let left = [mark_x, top];
        let right = [mark_x + STEP_MARK, top + STEP_MARK];
        fill(&dl, left, right, t::WELL);
        line(&dl, left, right, t::LINE);
        let w = ui.calc_text_size(&number)[0].min(STEP_MARK);
        text(ui, &dl, mark_x + ((STEP_MARK - w) * 0.5).floor(), y, STEP_HEIGHT, w, t::LABEL, &number);
    }

    let room = (width - STEP_WORDS - STEP_INSET).max(0.0);
    let outcome_w = ui.calc_text_size(outcome)[0].ceil().min(room * 0.5);
    let title_room = if outcome_w > 0.0 { room - outcome_w - space::WORD } else { room };
    {
        let _bold = crate::ui::kit::words::push_bold(ui);
        let ink = if stage == Stage::Later { t::DIM } else { t::TEXT };
        text(ui, &dl, x + STEP_WORDS, y, STEP_HEIGHT, title_room, ink, title);
    }
    text(ui, &dl, x + width - STEP_INSET - outcome_w, y, STEP_HEIGHT, outcome_w, t::DIM, outcome);

    let mut foot = y + STEP_HEIGHT;
    if !about.is_empty() {
        foot += INSET;
        foot += flow(ui, &dl, [x + STEP_WORDS, foot], room, LINE, t::DIM, about);
    }
    end_at(ui, [x, foot]);
}

/// The compact cards of what can be made.
pub(crate) fn topics(ui: &Ui, cards: &[Topic<'_>], width: f32) -> Option<usize> {
    super::card::topic::show(ui, cards, width, false)
}

/// Something new, `width` wide: its name with a link at its right, and a
/// line about it. `fresh` has a dot, until it was looked at. Whether the
/// link was pressed.
pub(crate) fn news(ui: &Ui, id: &str, name: &str, about: &str, (words, does): (&str, &str), fresh: bool, width: f32) -> bool {
    const DOT: f32 = 3.0;
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let link = Button::new(id, words, does).tone(Tone::Link);
    let link_w = link.natural(ui);
    let room = width - 2.0 * INSET;
    let name_w = text(ui, &dl, x + INSET, y + ROW_PAD, LINE, room - link_w - 2.0 * space::WORD - 2.0 * DOT, t::TEXT, name);
    if fresh {
        dl.add_circle([x + INSET + name_w + space::WORD + DOT, y + ROW_PAD + LINE * 0.5 + 1.0], DOT, theme::ink(t::LINK)).filled(true).build();
    }
    ui.set_cursor_screen_pos([x + width - INSET - link_w, y + ROW_PAD - 2.0]);
    let hit = link.show(ui);
    let foot = y + ROW_PAD + LINE + flow(ui, &dl, [x + INSET, y + ROW_PAD + LINE], room, LINE, t::DIM, about) + ROW_PAD;
    under(&dl, x, foot, width);
    end_at(ui, [x, foot]);
    hit
}

/// A game found on this computer, and the one thing to do about it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Found<'a> {
    pub id: &'a str,
    pub icon: Icon,
    pub game: &'a str,
    pub place: &'a str,
    /// How much of it there is: "27 levels".
    pub has: &'a str,
    pub act: (&'a str, &'a str),
    pub off: Option<&'a str>,
}

/// A box of the games found, `width` wide, under its title. The one whose
/// link was pressed.
pub(crate) fn found(ui: &Ui, title: &str, rows: &[Found<'_>], width: f32) -> Option<usize> {
    const ROW: f32 = LINK;
    let [x, y] = ui.cursor_screen_pos();
    let foot = y + SECTION + rows.len() as f32 * ROW;
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, foot], t::PANE);
    text(ui, &dl, x + INSET, y, SECTION, width - 2.0 * INSET, t::LABEL, title);
    let links = rows.iter().map(|r| Button::new(r.id, r.act.0, r.act.1).tone(Tone::Link).natural(ui)).fold(0.0, f32::max);
    let grid = RowGrid::new(ui, x, width, 0, links);
    let mut hit = None;
    for (n, row) in rows.iter().enumerate() {
        let top = y + SECTION + n as f32 * ROW;
        fill(&dl, [x + 1.0, top], [x + width - 1.0, top + 1.0], t::ROW_LINE);
        super::audit::row(ui, row.id, grid, top, ROW);
        icon::draw(ui, row.icon, [grid.icon, mid(top, ROW, size::ICON)]);
        let fit = grid.fit(ui, row.game, row.has);
        let used = text(ui, &dl, grid.name, top, ROW, fit.room, t::TEXT, row.game);
        let place = grid.name + used + space::WORD;
        text(ui, &dl, place, top, ROW, fit.room - used - space::WORD, t::DIM, row.place);
        text(ui, &dl, fit.x, top, ROW, fit.width, t::DIM, fit.value);
        let does = format!("{}. {} · {} · {}", row.act.1, row.game, row.place, row.has);
        let link = Button::new(row.id, row.act.0, &does).tone(Tone::Link).off(row.off);
        ui.set_cursor_screen_pos([grid.end - link.natural(ui), mid(top, ROW, size::BUTTON)]);
        if link.show(ui) {
            hit = Some(n);
        }
    }
    line(&dl, [x, y], [x + width, foot], t::LINE);
    end_at(ui, [x, foot]);
    hit
}

/// What came of something, over the buttons that answer it: an icon, what
/// happened in a line, and what it means.
pub(crate) fn outcome(ui: &Ui, icon: Icon, words: &str, about: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    icon::draw(ui, icon, [x, y + 1.0]);
    let left = size::ICON + space::WORD;
    let mut foot = y;
    {
        let _bold = crate::ui::kit::words::push_bold(ui);
        foot += flow(ui, &dl, [x + left, foot], width - left, LINE + 2.0, t::TEXT, words);
    }
    if !about.is_empty() {
        foot += 2.0 + flow(ui, &dl, [x + left, foot + 2.0], width - left, LINE, t::DIM, about);
    }
    end_at(ui, [x, foot]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name keeps its room: what was done goes first, then the package.
    #[test]
    fn a_narrow_row_keeps_its_name() {
        let grid = |width| RowGrid::at(0.0, width, 0, 0.0);
        let wide = was_columns(grid(884.0));
        assert!(wide.said.1 > wide.name.1 && wide.package.1 > 0.0, "{wide:?}");
        let under = was_columns(grid(699.0));
        assert!(under.said.1 == 0.0 && under.package.1 > 0.0);
        assert!(under.name.1 > wide.name.1, "the name has the room of what went");
        let thin = was_columns(grid(400.0));
        assert!(thin.package.1 == 0.0 && thin.name.1 >= 150.0, "{thin:?}");
        for width in [884.0, 699.0, 400.0] {
            let g = grid(width);
            let c = was_columns(g);
            assert_eq!(c.name.0, g.name);
            let mut end = g.name - space::WORD;
            for (x, w) in [c.name, c.said, c.package].into_iter().filter(|(_, w)| *w > 0.0) {
                assert!(x >= end + space::WORD - 0.01, "{width}: {c:?}");
                end = x + w;
            }
            assert_eq!(end + space::WORD + WAS_WHEN, g.value);
        }
    }

    /// The first step that is not done is the one to do, whatever was done
    /// after it.
    #[test]
    fn the_next_step_is_the_first_that_is_not_done() {
        let done = [true, false, true, false];
        assert_eq!([0, 1, 2, 3].map(|n| stage(&done, n)), [Stage::Done, Stage::Next, Stage::Done, Stage::Later]);
        assert_eq!(stage(&[true; 4], 3), Stage::Done);
    }
}
