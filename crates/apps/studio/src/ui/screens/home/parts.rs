//! What both Homes put down: a pen that goes down a column, and the cards
//! of what can be made.

use dear_imgui_rs::Ui;

use crate::app::guide::{TOPICS, Topic};
use crate::theme;
use crate::ui::guide;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{self, Shown};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, fill, label, line, mid, text, tight, touch};
use crate::ui::kit::words;

/// How wide the ways in are at the left, and what is said at the right.
/// Under [`WIDE`] the right column goes under the middle one.
pub(super) const LEFT: f32 = size::LEFT.0;
pub(super) const RIGHT: f32 = size::RIGHT.0;
pub(super) const WIDE: f32 = 50.0 * size::ROW;

/// Widths shared by desktop and browser Home.
pub(super) fn columns(width: f32) -> (f32, f32) {
    let right = if width >= WIDE { RIGHT } else { 0.0 };
    ((width - LEFT - right).max(1.0), right)
}

/// The document has a rule on the sides and bottom. The tab strip supplies
/// its top edge. Keep these out of the three scrolling regions.
pub(super) fn frame(ui: &Ui, [w, h]: [f32; 2]) -> ([f32; 2], [f32; 2], f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + w, y + h], t::LINE);
    let at = [x + BORDER, y];
    let (middle, right) = columns(w - 2.0 * BORDER);
    let centre = at[0] + LEFT;
    let foot = y + h - BORDER;
    fill(&dl, at, [centre - BORDER, foot], t::PANE);
    fill(&dl, [centre, y], [centre + middle, foot], t::DOCUMENT);
    if right > 0.0 {
        fill(&dl, [centre + middle + BORDER, y], [x + w - BORDER, foot], t::PANE);
    }
    ui.set_cursor_screen_pos(at);
    (at, [middle, h - BORDER], right)
}

/// Where the next thing of a column goes. Everything on the page is put
/// down with it, one under another.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui::screens) struct Pen {
    pub x: f32,
    pub y: f32,
    pub w: f32,
}

impl Pen {
    /// At the cursor, as wide as what is left.
    pub(in crate::ui::screens) fn here(ui: &Ui) -> Self {
        let [x, y] = ui.cursor_screen_pos();
        Self { x, y, w: ui.content_region_avail()[0].max(1.0) }
    }

    /// The same, kept clear of the two edges.
    pub(in crate::ui::screens) fn inside(self, edge: f32) -> Self {
        Self { x: self.x + edge, w: (self.w - 2.0 * edge).max(1.0), ..self }
    }

    /// Draw something here; the next goes under it.
    pub(in crate::ui::screens) fn put<T>(&mut self, ui: &Ui, draw: impl FnOnce(f32) -> T) -> T {
        ui.set_cursor_screen_pos([self.x, self.y]);
        let out = tight(ui, || draw(self.w));
        self.y = ui.cursor_screen_pos()[1];
        out
    }

    /// Words that go over as many lines as they need.
    pub(in crate::ui::screens) fn tell(&mut self, ui: &Ui, colour: [f32; 4], text: &str) {
        self.put(ui, |w| words::paragraph(ui, text, colour, w));
    }

    /// Body copy on the drawing's baseline grid, independent of atlas height.
    pub(super) fn lines(&mut self, ui: &Ui, colour: [f32; 4], body: &str) {
        for line in words::wrap_lines(ui, body, self.w) {
            text(ui, &theme::paint(), self.x, self.y, LINE, self.w, colour, &line);
            self.gap(LINE);
        }
    }

    /// Buttons side by side, over as many rows as they need. The one
    /// pressed.
    pub(in crate::ui::screens) fn buttons(&mut self, ui: &Ui, all: &[Button<'_>]) -> Option<usize> {
        self.button_row(ui, all, true)
    }

    pub(super) fn button_row(&mut self, ui: &Ui, all: &[Button<'_>], wide: bool) -> Option<usize> {
        let mut at = [self.x, self.y];
        let tall = if wide { size::dialog_button_height() } else { size::BUTTON };
        let mut hit = None;
        for (n, button) in all.iter().enumerate() {
            let w = button.natural(ui).max(if wide { size::DIALOG_BUTTON[0] } else { 0.0 });
            let button = if wide { button.wide(ui) } else { *button };
            if at[0] > self.x && at[0] + w > self.x + self.w {
                at = [self.x, at[1] + tall + space::WORD];
            }
            ui.set_cursor_screen_pos(at);
            if tight(ui, || button.show(ui)) {
                hit = Some(n);
            }
            at[0] += w + space::WORD;
        }
        self.y = at[1] + tall;
        hit
    }

    pub(in crate::ui::screens) fn gap(&mut self, tall: f32) {
        self.y += tall;
    }
}

/// The link of a section that opens Getting started.
pub(super) const OPEN_STEPS: (&str, &str, &str) = ("home-steps-open", "Open", "Opens Getting started: the first steps, and what can be made");

/// What was pressed of the bar of first steps: one of them, or its link.
#[cfg_attr(not(feature = "native"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pressed {
    Step(usize),
    All,
}

/// Getting started in one bar: the steps with how far each is, or where
/// they do not fit how many are done.
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub(super) fn steps_bar(ui: &Ui, pen: &mut Pen, done: [bool; 4]) -> Option<Pressed> {
    let steps = guide::STEPS.map(|s| (s.name, s.does));
    let link = Button::new(OPEN_STEPS.0, OPEN_STEPS.1, OPEN_STEPS.2).tone(Tone::Link);
    let link_w = link.natural(ui);
    let title = "Getting started";
    let steps_w = start::steps_width(ui, &steps) + INSET + 2.0 * space::WORD;
    let fits = start::title_width(ui, title) + steps_w + link_w + 3.0 * INSET <= pen.w;
    pen.put(ui, |w| {
        if !fits {
            let far = format!("{title}: {} of {} done", done.iter().filter(|d| **d).count(), done.len());
            return start::section_link(ui, &far, &link, w).then_some(Pressed::All);
        }
        start::section(ui, title, w, [steps_w + link_w, size::BUTTON], || {
            let [x, y] = ui.cursor_screen_pos();
            let step = start::steps(ui, "home-step", &steps, &done).map(Pressed::Step);
            ui.set_cursor_screen_pos([x + steps_w, y]);
            let all = link.show(ui);
            all.then_some(Pressed::All).or(step)
        })
    })
}

/// The body line and the short space between adjacent lines of a group.
pub(super) const LINE: f32 = size::ICON;
pub(super) const GAP: f32 = space::ICON / 2.0;
pub(super) const BORDER: f32 = size::DIALOG_BORDER;

/// A missing render has the same frame and a single kit icon. A Shot's
/// default fallback would put a drawing in place of the missing pixels.
pub(super) fn preview(ui: &Ui, at: [f32; 2], size: [f32; 2], picture: Option<Shown>, icon: Icon) {
    let end = [at[0] + size[0], at[1] + size[1]];
    let dl = theme::paint();
    if let Some(picture) = picture {
        card::cover(ui, picture, at, end, [0.5; 2]);
    } else {
        fill(&dl, at, end, t::DOCUMENT);
        icon::draw(ui, icon, [mid(at[0], size[0], size::ICON), mid(at[1], size[1], size::ICON)]);
    }
    line(&dl, at, end, t::LINE);
}

/// The hero and the three starter levels have the same focus and fallback.
pub(super) fn shot(ui: &Ui, shot: &card::Shot<'_>, size: [f32; 2], caption: bool) -> Touch {
    let tall = size[1] + if caption { space::ICON + LINE } else { 0.0 };
    let on = touch(ui, &label(shot.tip.name, shot.id), [size[0], tall], &shot.tip);
    crate::ui::kit::focus::row(ui);
    preview(ui, on.min, size, shot.picture, shot.icon);
    let dl = theme::paint();
    if caption {
        let ink = on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS);
        text(ui, &dl, on.min[0], on.max[1] - LINE, LINE, size[0], ink, shot.tip.name);
    }
    on.ring(ui, &dl, false);
    on
}

/// Reserve the full picture even when the last visit has only one line.
const LEAD: [f32; 2] = [31.0 * space::WORD, 7.0 * size::ROW];

pub(super) fn lead(ui: &Ui, pen: &mut Pen, photo: &card::Shot<'_>, title: &str, about: &str) -> (Touch, Pen) {
    let mut inner = Pen { y: pen.y + INSET, ..pen.inside(INSET) };
    let wide = LEAD[0].min((inner.w - LINE - size::LEFT.1[0]).max(0.0));
    let beside = wide >= LEAD[0] / 2.0;
    let width = if beside { wide } else { inner.w.min(LEAD[0]) };
    let height = (width * LEAD[1] / LEAD[0]).round();
    let top = inner.y;
    let on = inner.put(ui, |_| shot(ui, photo, [width, height], false));
    let mut words = if beside {
        Pen { x: inner.x + width + LINE, y: top, w: inner.w - width - LINE }
    } else {
        Pen { y: inner.y + INSET, ..inner }
    };
    let dl = theme::paint();
    {
        let _title = words::push_title_at(ui, LINE);
        text(ui, &dl, words.x, words.y, size::ROW, words.w, t::TEXT, title);
    }
    words.gap(size::ROW + GAP);
    words.lines(ui, t::DIM, about);
    (on, words)
}

pub(super) fn finish_lead(ui: &Ui, pen: &mut Pen, bottom: f32) {
    pen.y = bottom + INSET + BORDER;
    pen.put(ui, |w| start::rule(ui, w));
}

// home.html uses five equal tracks, with the picture and both text lines
// centred independently. Leave the odd point in the track that owns it.
const CARD_H: f32 = 2.0 * LINE + 2.0 * CAPTION + space::ICON;
const CAPTION: f32 = size::CHECK - BORDER;
const PHOTO: [f32; 2] = [7.0 * space::WORD, CARD_H - 2.0 * space::EDGE];

pub(super) struct Grid {
    pub across: usize,
    pitch: f32,
}

impl Grid {
    pub(super) fn new(width: f32) -> Self {
        let room = (width - 2.0 * space::EDGE + space::ICON).max(1.0);
        let across = [5, 2].into_iter().find(|&n| room / n as f32 >= size::LEVEL_CARD).unwrap_or(1);
        Self { across, pitch: room / across as f32 }
    }

    pub(super) fn bounds(&self, n: usize) -> [[f32; 2]; 2] {
        let column = n % self.across;
        let edge = |i| space::EDGE + (self.pitch * i as f32).round();
        let top = space::EDGE + (n / self.across) as f32 * (CARD_H + space::ICON);
        [[edge(column), top], [edge(column + 1) - space::ICON, top + CARD_H]]
    }
}

pub(super) fn topics(ui: &Ui, pen: &mut Pen, mut picture: impl FnMut(&str) -> Option<Shown>) -> Option<&'static Topic> {
    let grid = Grid::new(pen.w);
    let mut hit = None;
    for (n, topic) in TOPICS.iter().enumerate() {
        let [[x, y], [right, bottom]] = grid.bounds(n);
        ui.set_cursor_screen_pos([pen.x + x, pen.y + y]);
        let id = format!("home-topic-{}", topic.id);
        let about = if topic.id == "level" { "Ground, bases, starts" } else { topic.about };
        let tip = Tip::new(topic.name, topic.line).note(about).key(Bound::Focused("Return"));
        let on = tight(ui, || touch(ui, &label(topic.name, &id), [right - x, bottom - y], &tip));
        crate::ui::kit::focus::row(ui);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS));
        line(&dl, on.min, on.max, on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT));
        let level = if topic.id == "game-type" { "midship" } else { topic.picture() };
        let photo = (!level.is_empty()).then(|| picture(level)).flatten();
        let at = [on.min[0] + BORDER + space::ICON, mid(on.min[1], CARD_H, PHOTO[1])];
        preview(ui, at, PHOTO, photo, guide::icon(topic.page));
        let left = at[0] + PHOTO[0] + space::WORD;
        let room = (on.max[0] - left - space::EDGE - BORDER).max(1.0);
        let name = words::wrap_lines(ui, topic.name, room);
        if let Some(first) = name.first() {
            crate::ui::kit::touch::cut_to(topic.name, first);
        }
        let detail = {
            let _small = words::push_caption(ui);
            words::wrap_lines(ui, about, room)
        };
        let tall = LINE * name.len().min(2) as f32 + CAPTION * detail.len().min(2) as f32;
        let mut y = mid(on.min[1], CARD_H, tall);
        for words in name.iter().take(2) {
            text(ui, &dl, left, y, LINE, room, t::TEXT, words);
            y += LINE;
        }
        {
            let _small = words::push_caption(ui);
            for words in detail.iter().take(2) {
                text(ui, &dl, left, y, CAPTION, room, t::DIM, words);
                y += CAPTION;
            }
        }
        on.ring(ui, &dl, false);
        if on.clicked {
            hit = Some(topic);
        }
    }
    pen.gap(grid.bounds(TOPICS.len() - 1)[1][1] + space::EDGE);
    hit
}

/// The things worth knowing before there is a disc.
pub(super) fn good_to_know(ui: &Ui, pen: &mut Pen, facts: &[&str]) {
    pen.put(ui, |w| start::section_note(ui, "Good to know", "", w));
    let mut inner = pen.inside(INSET);
    inner.gap(space::EDGE);
    for fact in facts {
        inner.lines(ui, t::LABEL, fact);
        inner.gap(space::WORD);
    }
    pen.y = inner.y;
}
