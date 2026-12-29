//! Choices that are seen before they are made: a picture with its name, a
//! line with what it does under it, a sound that was said more than once,
//! and a video in a list (docs/apps/studio/component-kit.md, "Choices").
//!
//! The film pages, and any other that asks a person to pick by looking.

use dear_imgui_rs::Ui;

use super::card::{self, Shown};
use super::feedback;
use super::icon::{self, Icon};
use super::layout::Area;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, disabled, end_at, fill, label, line, mid, text, touch};
use crate::theme::{self, Paint};

const NAME_LINE: f32 = size::BODY_LINE;

/// How tall a [`Line`] is.
pub(crate) const LINE: f32 = 44.0;
/// How tall a [`Said`] is.
pub(crate) const SAID: f32 = 28.0;
/// How tall a [`Film`] is.
pub(crate) const FILM: f32 = 66.0;
/// Over and under a name.
const GAP: f32 = 3.0;
const FILM_PICTURE: [f32; 2] = [86.0, 50.0];

/// The ground of a choice: blue round the one that is chosen.
fn ground(dl: &Paint, on: &Touch, selected: bool) {
    fill(dl, on.min, on.max, on.ease(if selected { t::SELECTED_CARD } else { theme::FLAT_BUTTON }, t::FIELD_HOVER, t::BUTTON_PRESS));
    line(dl, on.min, on.max, if selected { t::LINK } else { t::LINE });
}

fn inks(off: Option<&str>) -> ([f32; 4], [f32; 4]) {
    if off.is_some() { (t::DISABLED, t::DISABLED) } else { (t::TEXT, t::DIM) }
}

/// A picture with its name under it, cut to fill its room.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Card<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub picture: Option<Shown>,
    /// Stands for the picture while there is none.
    pub icon: Icon,
    pub selected: bool,
    pub off: Option<&'a str>,
}

impl Card<'_> {
    /// How tall one with a picture `high` is.
    pub(crate) fn height(high: f32) -> f32 {
        high + NAME_LINE + 2.0 * GAP
    }

    /// Draw it `width` wide, its picture `high`.
    pub(crate) fn show(&self, ui: &Ui, width: f32, high: f32) -> Touch {
        if width <= 0.0 {
            return Touch::default();
        }
        let _off = disabled::off(ui, self.off);
        let on = touch(ui, &label(self.tip.name, self.id), [width, Self::height(high)], &self.tip.taken(self.selected));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(if self.selected { t::SELECTED_CARD } else { t::PANE }, t::FIELD_HOVER, t::BUTTON_PRESS));
        let foot = [on.max[0], on.min[1] + high];
        card::picture::preview(ui, &dl, on.min, foot, self.picture, self.icon);
        card::thumb_edge(&dl, on.min, on.max, self.selected);
        text(ui, &dl, on.min[0] + space::FIELD, foot[1] + GAP, NAME_LINE, width - 2.0 * space::FIELD, inks(self.off).0, self.tip.name);
        on.ring(ui, &dl, false);
        on
    }
}

/// `cards` in rows of `columns` across the pane, each picture `high`.
/// Answers the touch of each one in sight, for what is dragged off it.
pub(crate) fn cards(ui: &Ui, columns: usize, high: f32, cards: &[Card<'_>], mut hit: impl FnMut(usize, &Touch)) {
    let [x, y] = ui.cursor_screen_pos();
    let columns = columns.max(1);
    let gap = space::EDGE;
    let width = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let wide = ((width - (columns - 1) as f32 * gap) / columns as f32).floor();
    if wide <= 0.0 || cards.is_empty() {
        return;
    }
    let tall = Card::height(high);
    for (n, card) in cards.iter().enumerate() {
        let (column, row) = ((n % columns) as f32, (n / columns) as f32);
        let at = [x + space::EDGE + column * (wide + gap), y + space::EDGE + row * (tall + gap)];
        if !ui.is_rect_visible_min_max(at, [at[0] + wide, at[1] + tall]) {
            continue;
        }
        ui.set_cursor_screen_pos(at);
        let on = card.show(ui, wide, high);
        hit(n, &on);
    }
    end_at(ui, [x, y + space::EDGE + cards.len().div_ceil(columns) as f32 * (tall + gap)]);
}

/// One way of several to go on: its name, and under it what it does. Its key
/// is at its right.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line<'a> {
    pub id: &'a str,
    pub icon: Option<Icon>,
    pub name: &'a str,
    pub under: &'a str,
    pub does: &'a str,
    pub key: Bound,
    pub selected: bool,
    pub off: Option<&'a str>,
}

impl Line<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        self.show_high(ui, width, LINE)
    }

    pub(crate) fn show_high(&self, ui: &Ui, width: f32, high: f32) -> Touch {
        if width <= 0.0 {
            return Touch::default();
        }
        let _off = disabled::off(ui, self.off);
        let tip = Tip::new(self.name, self.does).key(self.key).taken(self.selected);
        let on = touch(ui, &label(self.name, self.id), [width, high], &tip);
        let dl = theme::paint();
        ground(&dl, &on, self.selected);
        let (ink, dim) = inks(self.off);
        let mut x = on.min[0] + space::WORD;
        if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x, mid(on.min[1], high, size::ICON)], size::ICON, if self.off.is_some() { 0.4 } else { 1.0 });
            x += size::ICON + space::WORD;
        }
        let mut right = on.max[0] - space::WORD;
        let chord = self.key.chord();
        if !chord.is_empty() {
            let wide = ui.calc_text_size(&chord)[0].ceil();
            text(ui, &dl, right - wide, on.min[1], high, wide + 1.0, dim, &chord);
            right -= wide + space::WORD;
        }
        let top = mid(on.min[1], high, NAME_LINE + if self.under.is_empty() { 0.0 } else { NAME_LINE });
        text(ui, &dl, x, top, NAME_LINE, right - x, ink, self.name);
        if !self.under.is_empty() {
            text(ui, &dl, x, top + NAME_LINE, NAME_LINE, right - x, dim, self.under);
        }
        on.ring(ui, &dl, false);
        on
    }
}

/// The shape of a picture, drawn in its own proportions over its name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// Its width against its height.
    pub sides: [f32; 2],
    pub selected: bool,
}

impl Shape<'_> {
    pub(crate) fn show(&self, ui: &Ui, [width, high]: [f32; 2]) -> Touch {
        if width <= 0.0 {
            return Touch::default();
        }
        let on = touch(ui, &label(self.tip.name, self.id), [width, high], &self.tip.taken(self.selected));
        let dl = theme::paint();
        ground(&dl, &on, self.selected);
        let room = high - NAME_LINE - 3.0 * space::FIELD;
        let by = room / self.sides[0].max(self.sides[1]);
        let [w, h] = self.sides.map(|s| (s * by).round());
        let at = [mid(on.min[0], width, w), mid(on.min[1] + space::FIELD, room, h)];
        line(&dl, at, [at[0] + w, at[1] + h], if self.selected { t::LINK } else { t::LABEL });
        let words = ui.calc_text_size(self.tip.name)[0].ceil();
        text(ui, &dl, mid(on.min[0], width, words).max(on.min[0]), on.max[1] - NAME_LINE - space::FIELD, NAME_LINE, width, t::TEXT, self.tip.name);
        on.ring(ui, &dl, false);
        on
    }
}

/// What a press on a [`Said`] or a [`Film`] was on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pressed {
    pub row: bool,
    pub play: bool,
    pub other: bool,
}

/// One way something was said: played with the button at its left, picked by
/// a press on the rest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Said<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// Its loudness from its start to its end, 0 to 1.
    pub wave: &'a [f32],
    pub note: &'a str,
    pub playing: bool,
    pub selected: bool,
}

impl Said<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Pressed {
        let [x, y] = ui.cursor_screen_pos();
        let play = SAID;
        if width <= play {
            return Pressed::default();
        }
        let tip = Tip::new(self.name, "Says the line with this one").key(Bound::Focused("Return")).taken(self.selected);
        ui.set_cursor_screen_pos([x + play, y]);
        let row = touch(ui, &label(self.name, self.id), [width - play, SAID], &tip);
        ui.set_cursor_screen_pos([x, y]);
        let name = if self.playing { "Stop" } else { "Play" };
        let does = format!("{name} {}", self.name);
        let button = touch(ui, &label(name, &format!("{}-play", self.id)), [play, SAID], &Tip::new(name, &does));
        let dl = theme::paint();
        let b = [x + width, y + SAID];
        fill(&dl, [x, y], b, row.ease(if self.selected { t::SELECTED_CARD } else { t::PANE }, t::FIELD_HOVER, t::BUTTON_PRESS));
        fill(&dl, button.min, button.max, button.ease(theme::FLAT_BUTTON, t::OVER_ANY, t::HELD_ANY));
        icon::draw(ui, if self.playing { Icon::Stop } else { Icon::Play }, [mid(x, play, size::ICON), mid(y, SAID, size::ICON)]);
        let mut right = b[0] - space::WORD;
        if self.selected {
            right -= size::ICON;
            icon::draw(ui, Icon::Done, [right, mid(y, SAID, size::ICON)]);
            right -= space::WORD;
        }
        let long = ui.calc_text_size(self.note)[0].ceil();
        text(ui, &dl, right - long, y, SAID, long + 1.0, t::DIM, self.note);
        right -= long + space::WORD;
        let left = x + play + space::FIELD;
        let words = text(ui, &dl, left, y, SAID, right - left, t::TEXT, self.name).ceil();
        loudness(&dl, self.wave, [left + words + space::WORD, y + 4.0], [right, y + SAID - 4.0]);
        row.ring(ui, &dl, false);
        button.ring(ui, &dl, false);
        end_at(ui, [x, y + SAID]);
        Pressed { row: row.clicked, play: button.clicked, other: false }
    }
}

/// A sound's loudness, from its start to its end.
pub(crate) fn loudness(dl: &Paint, wave: &[f32], a: [f32; 2], b: [f32; 2]) {
    let wide = b[0] - a[0];
    if wide < 1.0 || wave.is_empty() {
        return;
    }
    let (middle, half) = ((a[1] + b[1]) * 0.5, (b[1] - a[1]) * 0.5);
    let mut x = 0.0;
    while x < wide {
        let loud = wave[((x / wide * wave.len() as f32) as usize).min(wave.len() - 1)].clamp(0.0, 1.0) * half;
        fill(dl, [a[0] + x, middle - loud.max(0.5)], [a[0] + x + 1.0, middle + loud.max(0.5)], t::BUMP_BODY);
        x += 2.0;
    }
}

/// A video in a list, with how far it is while it is made and two buttons
/// when it is done.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Film<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub facts: &'a str,
    pub picture: Option<Shown>,
    /// 0 to 1, while it is made.
    pub done: Option<f32>,
    pub selected: bool,
    /// What the second button is called: "Show in Finder".
    pub shows: &'a str,
}

impl Film<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Pressed {
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = FILM_PICTURE;
        let left = x + 2.0 * space::EDGE + w;
        let right = x + width - space::EDGE;
        if right <= left {
            return Pressed::default();
        }
        let foot = y + FILM - size::TOOL - space::ICON;
        let mut pressed = Pressed::default();
        let on = touch(ui, &label(self.name, self.id), [width, foot - y], &Tip::new(self.name, "Shows it over the page").note(self.facts));
        pressed.row = on.clicked;
        let dl = theme::paint();
        let b = [x + width, y + FILM];
        fill(&dl, [x, y], b, on.ease(if self.selected { t::SELECTED_CARD } else { t::PANE }, t::FIELD_HOVER, t::BUTTON_PRESS));
        let at = [x + space::EDGE, mid(y, FILM, h)];
        card::picture::preview(ui, &dl, at, [at[0] + w, at[1] + h], self.picture, Icon::Film);
        text(ui, &dl, left, y + space::ICON, NAME_LINE, right - left, t::TEXT, self.name);
        text(ui, &dl, left, y + space::ICON + NAME_LINE, NAME_LINE, right - left, t::DIM, self.facts);
        on.ring(ui, &dl, false);
        ui.set_cursor_screen_pos([left, foot]);
        if let Some(done) = self.done {
            feedback::progress(ui, right - left, Some(done));
        } else {
            let play = format!("{}-play", self.id);
            let play = super::button::Button::new(&play, "Play", "Plays it in the app that opens films on this Mac").icon(Icon::Play);
            let wide = play.natural(ui).min(right - left);
            pressed.play = play.width(wide).show(ui);
            let show = format!("{}-show", self.id);
            let room = right - left - wide - space::ICON;
            ui.set_cursor_screen_pos([left + wide + space::ICON, foot]);
            let show = super::button::Button::new(&show, self.shows, "Shows the file in its folder");
            pressed.other = room > 0.0 && show.width(show.natural(ui).min(room)).show(ui);
        }
        end_at(ui, [x, y + FILM]);
        pressed
    }
}

/// Pictures side by side in time, over `area`. Those not made yet are dark.
pub(crate) fn frames(ui: &Ui, area: Area, count: usize, picture: impl Fn(usize) -> Option<Shown>) {
    let (a, b) = area.corners();
    let dl = theme::paint();
    let wide = (b[0] - a[0]) / count.max(1) as f32;
    for n in 0..count {
        let from = [(a[0] + wide * n as f32).round(), a[1]];
        let to = [(a[0] + wide * (n + 1) as f32).round() - 1.0, b[1]];
        fill(&dl, from, to, card::THUMB);
        if let Some(shown) = picture(n) {
            card::cover(ui, shown, from, to, [0.5; 2]);
        }
    }
}

/// What is being said, over the foot of a picture: each word, and whether it
/// is the one said now. They go on to the next line where the room ends.
pub(crate) fn spoken(ui: &Ui, area: Area, words: &[(&str, bool)]) {
    let _title = super::words::push_title(ui);
    let high = ui.text_line_height();
    let gap = ui.calc_text_size(" ")[0];
    let ([x, _], [right, foot]) = area.corners();
    let room = (right - x) - 4.0 * space::EDGE;
    let mut lines: Vec<(f32, Vec<(f32, &str, bool)>)> = Vec::new();
    for &(word, now) in words {
        let wide = ui.calc_text_size(word)[0].ceil();
        match lines.last_mut().filter(|(long, _)| *long + gap + wide <= room) {
            Some((long, line)) => {
                line.push((*long + gap, word, now));
                *long += gap + wide;
            }
            None => lines.push((wide, vec![(0.0, word, now)])),
        }
    }
    let dl = theme::paint();
    let mut y = foot - 3.0 * space::EDGE - high * lines.len() as f32;
    for (long, line) in lines {
        let left = mid(x, right - x, long);
        fill(&dl, [left - space::WORD, y], [left + long + space::WORD, y + high], t::WINDOW);
        for (at, word, now) in line {
            text(ui, &dl, left + at, y, high, room, if now { t::STAGE_GOLD } else { t::TEXT }, word);
        }
        y += high;
    }
}
