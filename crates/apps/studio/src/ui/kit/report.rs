//! A report's navigation, title band and visual evidence. The measured
//! dimensions live here so a page supplies only content and commands.

use dear_imgui_rs::Ui;

use super::button::Button;
use super::card::{self, Shown};
use super::feedback::{self, Level};
use super::icon::{self, Icon};
use super::layout::{Area, Dock, Edge, Len, Pad, Stick};
use super::plot::Canvas;
use super::tokens::{self as t, size, space};
use super::touch::text;
use super::words;
use crate::theme;

const NAV: f32 = 240.0;
/// How far a verdict's dot reaches from its middle.
const DOT: f32 = 4.0;
const WIDE_NAV: f32 = 300.0;
pub(crate) const BAR: f32 = 28.0;
pub(crate) const GROUP: f32 = 24.0;
pub(crate) const FILTER: f32 = 28.0;
pub(crate) const STEP: f32 = 32.0;
pub(crate) const TRIAL: f32 = 48.0;
pub(crate) const FILM_FRAME: [f32; 2] = [176.0, 100.0];
pub(crate) const EVIDENCE: f32 = 170.0;
pub(crate) const PHYSICS_EVIDENCE: f32 = 240.0;
pub(crate) const TRACE_ROW: f32 = 46.0;
pub(crate) const TRACE_LEGEND: f32 = 140.0;
pub(crate) const NOTE: f32 = 636.0;
pub(crate) const SEARCH: f32 = 200.0;
pub(crate) const RUN_PROGRESS: f32 = 280.0;

#[derive(Clone, Copy)]
pub(crate) struct Ledger {
    pub row: f32,
    pub thumbnail: [f32; 2],
    pub picture_col: f32,
    pub title_col: f32,
    pub status_col: f32,
    pub check_col: f32,
}

/// The least a column of one check takes: its name in the heading.
const CHECK_LEAST: f32 = 68.0;
/// The least of a level's name that is shown.
const TITLE_LEAST: f32 = 96.0;

impl Ledger {
    /// What its columns take before the last, with `checks` of marks.
    pub(crate) fn fixed(&self, checks: usize) -> f32 {
        self.picture_col + self.title_col + self.status_col + self.check_col * checks as f32
    }

    /// The same in a list `short` too narrow for what its last column holds:
    /// the room beside the pictures goes first, then what `checks` columns
    /// have to spare, then the names.
    pub(crate) fn narrowed(mut self, mut short: f32, checks: usize) -> Self {
        let mut give = |from: &mut f32, least: f32, times: f32| {
            let by = (short / times).ceil().clamp(0.0, (*from - least).max(0.0));
            *from -= by;
            short -= by * times;
        };
        give(&mut self.picture_col, self.thumbnail[0] + space::EDGE, 1.0);
        give(&mut self.check_col, CHECK_LEAST, checks.max(1) as f32);
        give(&mut self.title_col, TITLE_LEAST, 1.0);
        self
    }
}

pub(crate) const SHORT: Ledger = Ledger {
    row: 44.0, thumbnail: [56.0, 36.0], picture_col: 80.0, title_col: 136.0,
    status_col: 84.0, check_col: 70.0,
};

pub(crate) const TALL: Ledger = Ledger {
    row: 60.0, thumbnail: [120.0, 50.0], picture_col: 144.0, title_col: 148.0,
    status_col: 84.0, check_col: 76.0,
};

pub(crate) fn split(ui: &Ui, room: [f32; 2], wide: bool) -> (Area, Area) {
    let mut dock = Dock::new(ui, Area::here(ui, room).paint(t::DOCUMENT));
    dock.gap(1.0);
    let preferred = if wide { WIDE_NAV } else { NAV };
    let nav = dock.cut(Edge::Left, Len::Is(preferred.min(room[0] * 0.34)));
    (nav.paint(t::PANE), dock.rest())
}

pub(crate) const HEAD: f32 = 56.0;
const TITLE: f32 = 18.0;
const TITLE_LINE: f32 = 24.0;
const PACE: f32 = 44.0;

pub(crate) enum Aside<'a> {
    Progress { note: &'a str, done: Option<f32> },
    Checked { when: &'a str, took: &'a str },
}

pub(crate) fn heading(
    ui: &Ui,
    area: Area,
    status: Level,
    title: &str,
    detail: &str,
    actions: &[Button<'_>],
    beside: Option<Aside<'_>>,
) -> Option<usize> {
    area.paint(t::WINDOW);
    area.stick(Stick::Bottom, [area.width(), 1.0]).paint(t::LINE);
    let mut dock = Dock::new(ui, area.pad(Pad::sides(12.0, 0.0)));
    dock.gap(space::ICON);
    let mut pressed = None;
    for (i, button) in actions.iter().enumerate().rev() {
        let w = button.natural(ui);
        let cell = dock.cut(Edge::Right, Len::Is(w));
        let button_h = size::button();
        cell.stick(Stick::Centre, [w, button_h]).draw(ui, |_| {
            if button.show(ui) {
                pressed = Some(i);
            }
        });
    }
    if let Some(beside) = beside {
        let cell = dock.cut(Edge::Right, Len::Part { share: 0.32, least: 96.0, most: RUN_PROGRESS });
        match beside {
            Aside::Progress { note, done } => {
                cell.stick(Stick::Centre, [cell.width(), 26.0]).draw(ui, |cell| {
                    let caption = cell.stick(Stick::Top, [cell.width(), 18.0]);
                    line(ui, caption, t::LABEL, note);
                    cell.stick(Stick::Bottom, [cell.width(), 6.0]).draw(ui, |a| {
                        feedback::progress_labelled(ui, a.size(), done, t::ACCENT, "");
                    });
                });
            }
            Aside::Checked { when, took } => {
                let [check, elapsed] = cell.two_lines();
                let right = |row: Area, words: &str| row.stick(Stick::Right, [ui.calc_text_size(words)[0], row.height()]);
                line(ui, right(check, when), t::TEXT, when);
                line(ui, right(elapsed, took), t::LABEL, took);
            }
        }
    }
    let mut head = Dock::new(ui, dock.rest());
    head.gap(space::ICON);
    let dot = head.cut(Edge::Left, Len::Is(size::ICON));
    icon::draw(ui, status.icon(), dot.stick(Stick::Centre, [size::ICON; 2]).corners().0);
    let words = head.rest();
    let block = words.stick(Stick::Centre, [words.width(), TITLE_LINE + size::BODY_LINE]);
    let title_row = block.stick(Stick::Top, [block.width(), TITLE_LINE]);
    let detail_row = block.stick(Stick::Bottom, [block.width(), size::BODY_LINE]);
    {
        let _title = words::push_title_at(ui, TITLE);
        line(ui, title_row, t::TEXT, title);
    }
    line(ui, detail_row, t::LABEL, detail);
    pressed
}

pub(crate) fn line(ui: &Ui, area: Area, colour: [f32; 4], value: &str) {
    if !area.is_empty() {
        let [x, y] = area.corners().0;
        text(ui, &theme::paint(), x, y, area.height(), area.width(), colour, value);
    }
}

/// How tall [`lines`] of `value` are in `width`.
pub(crate) fn lines_height(ui: &Ui, value: &str, width: f32) -> f32 {
    if value.is_empty() { 0.0 } else { words::wrap_lines(ui, value, width.max(1.0)).len() as f32 * size::BODY_LINE }
}

/// Words on as many lines as they take, in the middle of `area`.
pub(crate) fn lines(ui: &Ui, area: Area, colour: [f32; 4], value: &str) {
    if area.is_empty() || value.is_empty() {
        return;
    }
    let all = words::wrap_lines(ui, value, area.width());
    let [x, y] = area.corners().0;
    let top = y + ((area.height() - all.len() as f32 * size::BODY_LINE) * 0.5).floor().max(0.0);
    let paint = theme::paint();
    for (n, words) in all.iter().enumerate() {
        text(ui, &paint, x, top + n as f32 * size::BODY_LINE, size::BODY_LINE, area.width(), colour, words);
    }
}

/// A verdict as a dot, and how many beside it when there is something to count.
pub(crate) fn dot(ui: &Ui, area: Area, ink: [f32; 4], value: &str) {
    if area.is_empty() {
        return;
    }
    let ([x, y], _) = area.corners();
    feedback::badge::dot(&theme::paint(), [x + DOT, y + area.height() * 0.5], DOT, theme::ink(ink), true);
    line(ui, area.columns(&[Len::Is(2.0 * DOT + space::ICON), Len::REST], 0.0)[1], ink, value);
}

pub(crate) fn image(ui: &Ui, area: Area, image: Option<Shown>, empty: Icon) {
    let (a, b) = area.corners();
    card::picture::preview(ui, &theme::paint(), a, b, image, empty);
}

pub(crate) fn verdict(ui: &Ui, status: Level, label: &str) {
    let ink = match status {
        Level::Done => t::OK,
        Level::Warning => t::WARN,
        Level::Error => t::ERROR,
        Level::Info => t::DIM,
    };
    words::coloured(ui, ink, label);
}

/// Numbered observations on a real picture. Coordinates are fractions of
/// that picture, from a camera projection, never authored screen points.
pub(crate) struct Point<'a> {
    pub id: Option<&'a str>,
    pub at: [f32; 2],
    pub label: &'a str,
    pub caption: &'a str,
    pub status: Level,
    pub selected: bool,
}

fn picture_point(area: Area, [x, y]: [f32; 2]) -> [f32; 2] {
    let (a, _) = area.corners();
    [a[0] + area.width() * x, a[1] + area.height() * y]
}

pub(crate) fn points(ui: &Ui, area: Area, points: &[Point<'_>], connect: bool) -> Option<usize> {
    let (a, b) = area.corners();
    let at = |point: &Point<'_>| picture_point(area, point.at);
    let dl = theme::paint();
    let _clip = dl.clip(a, b);
    if connect {
        for pair in points.windows(2) {
            let from = at(&pair[0]);
            let to = at(&pair[1]);
            if pair[0].status == Level::Done && pair[1].status == Level::Done {
                dl.add_line(from, to, theme::ink(t::LINK)).thickness(2.0).build();
            } else {
                for step in (0..10).step_by(2) {
                    let part = |n: usize| std::array::from_fn(|i| from[i] + (to[i] - from[i]) * n as f32 / 10.0);
                    dl.add_line(part(step), part(step + 1), theme::ink(t::DIM)).thickness(1.0).build();
                }
            }
        }
    }

    let mut pressed = None;
    for (n, point) in points.iter().enumerate() {
        if point.at.iter().any(|side| !(0.0..=1.0).contains(side)) {
            continue;
        }
        let [x, y] = at(point);
        let side = size::BADGE;
        let here = Area::new([x - side * 0.5, y - side * 0.5], [side; 2]);
        let ink = match point.status {
            Level::Done => t::ACCENT,
            Level::Warning => t::WARN,
            Level::Error => t::ERROR,
            Level::Info => t::DIM,
        };
        dl.add_circle([x, y], side * 0.5, theme::ink(ink)).filled(true).build();
        let w = ui.calc_text_size(point.label)[0];
        line(ui, here.stick(Stick::Centre, [w, side]), t::TEXT, point.label);
        if let Some(id) = point.id {
            here.overlay(ui, |_| {
                let tip = super::tips::Tip::new(point.caption, "Shows this observed place and its check");
                let on = super::touch::touch(ui, &super::touch::label(point.caption, id), here.size(), &tip);
                on.ring(ui, &dl, false);
                if on.clicked {
                    pressed = Some(n);
                }
            });
        }
        if point.selected {
            let label = ui.calc_text_size(point.caption)[0].min(area.width() / 2.0) + 2.0 * space::EDGE;
            let name = Area::new([x - label * 0.5, y - side * 1.65], [label, size::CHIP]).paint(t::WINDOW);
            line(ui, name.pad(Pad::sides(space::EDGE, 0.0)), t::TEXT, point.caption);
        }
    }
    pressed
}

/// A picture and its caption in a horizontal evidence strip.
pub(crate) fn frame(ui: &Ui, id: &str, title: &str, picture: Option<Shown>, selected: bool) -> bool {
    let tip = super::tips::Tip::new(title, "Shows this recorded picture");
    let on = super::touch::touch(ui, &super::touch::label(title, id), FILM_FRAME, &tip);
    let whole = Area::new(on.min, FILM_FRAME);
    let mut frame = Dock::new(ui, whole);
    let footer = frame.cut(Edge::Bottom, Len::Is(size::CAPTION_LINE));
    image(ui, frame.rest(), picture, Icon::Film);
    line(ui, footer.paint(if selected { t::ACCENT } else { t::WINDOW }).pad(Pad::sides(space::ICON, 0.0)), t::TEXT, title);
    on.ring(ui, &theme::paint(), false);
    on.clicked
}

/// Caption and commands on a report drawer's one band.
pub(crate) fn actions(ui: &Ui, area: Area, title: &str, buttons: &[Button<'_>]) -> Option<usize> {
    let mut dock = Dock::new(ui, area.paint(t::WINDOW).pad(Pad::sides(space::EDGE, 0.0)));
    dock.gap(space::ICON);
    let mut hit = None;
    for (n, button) in buttons.iter().enumerate().rev() {
        let w = button.natural(ui);
        dock.cut(Edge::Right, Len::Is(w)).stick(Stick::Centre, [w, size::button()]).draw(ui, |_| {
            if button.show(ui) { hit = Some(n); }
        });
    }
    line(ui, dock.rest(), t::LABEL, title);
    hit
}

/// Shared scales for two sets of recorded samples. Two endpoints are
/// dots. A sampled trace is joined only on consecutive ticks.
pub(crate) fn traces(
    ui: &Ui,
    area: Area,
    id: &str,
    name: &str,
    tracks: [&[(u64, f32)]; 2],
    last: u64,
    tick: &mut u64,
) {
    use dear_imgui_rs::Key;
    let mut dock = Dock::new(ui, area.paint(t::DOCUMENT).pad(Pad::sides(space::EDGE, space::ICON)));
    let caption = dock.cut(Edge::Left, Len::Is(112.0));
    line(ui, caption, t::LABEL, name);
    let chart = dock.rest();
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for (_, value) in tracks.into_iter().flatten().filter(|(_, value)| value.is_finite()) {
        low = low.min(*value);
        high = high.max(*value);
    }
    if !low.is_finite() {
        line(ui, chart, t::DIM, "Not checked yet");
        return;
    }
    let tip = super::tips::Tip::new(name, "Drag to inspect recorded ticks. Left and Right step one tick");
    chart.draw(ui, |chart| {
        let on = super::touch::touch(ui, &super::touch::label(name, id), chart.size(), &tip);
        if on.held || on.pressed {
            let from = (ui.io().mouse_pos()[0] - on.min[0]) / chart.width();
            *tick = (from.clamp(0.0, 1.0) * last as f32).round() as u64;
        }
        if on.key(ui, Key::LeftArrow) { *tick = tick.saturating_sub(1); }
        if on.key(ui, Key::RightArrow) { *tick = tick.saturating_add(1).min(last); }
        let (a, b) = chart.corners();
        let canvas = Canvas { origin: a, size: chart.size() };
        let draw = theme::paint();
        let _clip = draw.clip(a, b);
        for n in 0..=4 {
            let y = canvas.point([0.0, n as f32 / 4.0])[1];
            draw.add_line([a[0], y], [b[0], y], theme::ink(t::LINE)).build();
        }
        let x = |n: u64| n.min(last) as f32 / last.max(1) as f32;
        let y = |value: f32| if low == high { 0.5 } else { (value - low) / (high - low) * 0.86 + 0.07 };
        for (samples, colour) in tracks.into_iter().zip([t::GOLD, t::LINK]) {
            let ink = theme::ink(colour);
            for pair in samples.windows(2) {
                let [(first, low), (second, high)] = [pair[0], pair[1]];
                if first.checked_add(1) == Some(second) {
                    draw.add_line(canvas.point([x(first), y(low)]), canvas.point([x(second), y(high)]), ink).thickness(1.5).build();
                }
            }
            for &(n, value) in samples {
                draw.add_circle(canvas.point([x(n), y(value)]), 2.0, ink).filled(true).build();
            }
        }
        let cursor = canvas.point([x(*tick), 0.0])[0];
        draw.add_line([cursor, a[1]], [cursor, b[1]], theme::ink(t::TEXT)).build();
        on.ring(ui, &draw, false);
    });
}

/// Colour convention shared by the plot and its positions on the level.
pub(crate) fn trace_key(ui: &Ui, area: Area, title: &str, compared: &str) {
    let [a, b] = area.two_lines();
    line(ui, a, t::GOLD, title);
    line(ui, b, t::LINK, compared);
}

/// Draw the movement samples that project into the current level picture.
/// A stretch without samples or behind the camera breaks the line.
pub(crate) fn movement(area: Area, track: &[(u64, Option<[f32; 2]>)], tick: u64, compared: bool) {
    let (a, b) = area.corners();
    let draw = theme::paint();
    let _clip = draw.clip(a, b);
    let ink = theme::ink(if compared { t::LINK } else { t::GOLD });
    for pair in track.windows(2) {
        let [(first, start), (second, end)] = [pair[0], pair[1]];
        if first.checked_add(1) == Some(second) && let (Some(start), Some(end)) = (start, end) {
            draw.add_line(picture_point(area, start), picture_point(area, end), ink).thickness(2.0).build();
        }
    }
    if let Some((_, Some(at))) = track.iter().min_by_key(|(sample, _)| sample.abs_diff(tick)) {
        let centre = picture_point(area, *at);
        draw.add_circle(centre, 5.0, ink).filled(true).build();
        draw.add_circle(centre, 7.0, theme::ink(t::TEXT)).build();
    }
}

/// A group in a report's navigation, with a count and its proportion.
pub(crate) fn group_pick(
    ui: &Ui, id: &str, name: &str, icon: Icon, count: &str,
    done: Option<f32>, selected: bool,
) -> bool {
    let area = Area::here(ui, [ui.content_region_avail()[0], BAR]);
    let line = super::row::Row::new(id, name).list().pitch(BAR).icon(icon).note(count)
        .selected(selected, true).does("Shows the installed levels and their most recent results");
    // Reserve room beside the item without moving its keyboard target.
    let hit = line.show_width(ui, (area.width() - PACE - space::EDGE).max(1.0));
    if area.width() >= 168.0 {
        let road = area.pad(Pad { right: space::EDGE, ..Pad::default() }).stick(Stick::Right, [PACE, 4.0]);
        road.overlay(ui, |a| feedback::progress_labelled(ui, a.size(), done, t::OK, ""));
    }
    hit.clicked || hit.opened
}

/// A group caption with a measure at its far edge.
pub(crate) fn group_summary(ui: &Ui, title: &str, icon: Icon, measure: &str) {
    let area = Area::here(ui, [ui.content_region_avail()[0], GROUP]);
    area.draw(ui, |area| {
        let mut row = Dock::new(ui, area.pad(Pad::sides(space::EDGE, 0.0)));
        row.gap(space::ICON);
        let glyph = row.cut(Edge::Left, Len::Is(size::ICON));
        icon::draw(ui, icon, glyph.stick(Stick::Centre, [size::ICON; 2]).corners().0);
        let width = ui.calc_text_size(measure)[0].min(area.width() * 0.56);
        line(ui, row.cut(Edge::Right, Len::Is(width)), t::DIM, measure);
        line(ui, row.rest(), t::LABEL, title);
    });
}
