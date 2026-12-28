//! Home's shared panes, lead picture and topic cards.
use dear_imgui_rs::Ui;

use crate::app::guide::{TOPICS, Topic};
use crate::theme;
use crate::ui::guide;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{self, Shown};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Column, Dock, Edge, Len, Pad, Stick, across, solve};
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, label, line, text, touch};
use crate::ui::kit::words;

/// The sides and bottom have a rule. The document tabs supply the top.
pub(super) fn frame(ui: &Ui, room: [f32; 2]) -> [Area; 3] {
    let page = Area::here(ui, room).paint(t::LINE).pad(Pad { top: 0.0, ..Pad::all(BORDER) });
    let mut dock = Dock::new(ui, page);
    let ways = dock.cut(Edge::Left, Len::Is(size::LEFT.0)).pad(Pad { right: BORDER, ..Pad::default() }).paint(t::PANE);
    let side = if page.width() >= size::ROW * 50.0 {
        dock.cut(Edge::Right, Len::Is(size::RIGHT.0)).pad(Pad { left: BORDER, ..Pad::default() }).paint(t::PANE)
    } else {
        Area::default()
    };
    [ways, dock.rest().paint(t::DOCUMENT), side]
}

pub(super) fn write(ui: &Ui, area: Area, colour: [f32; 4], body: &str) {
    if !area.is_empty() {
        let [x, y] = area.corners().0;
        text(ui, &theme::paint(), x, y, area.height(), area.width(), colour, body);
    }
}

pub(super) fn lines(ui: &Ui, col: &mut Column<'_>, colour: [f32; 4], body: &str) {
    for line in words::wrap_lines(ui, body, col.width()) {
        col.band(LINE, |a| write(ui, a, colour, &line));
    }
}

pub(super) fn actions(ui: &Ui, col: &mut Column<'_>, all: &[Button<'_>]) -> Option<usize> {
    crate::ui::screens::parts::button_flow(ui, col, all, 0.0, size::button())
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
pub(super) fn steps_bar(ui: &Ui, col: &mut Column<'_>, done: [bool; 4]) -> Option<Pressed> {
    let steps = guide::STEPS.map(|s| (s.name, s.does));
    let link = Button::new(OPEN_STEPS.0, OPEN_STEPS.1, OPEN_STEPS.2).tone(Tone::Link);
    let link_w = link.natural(ui);
    let title = "Getting started";
    if done.into_iter().all(|step| step) {
        return col.put(|w| start::section_link(ui, title, &link, w)).then_some(Pressed::All);
    }
    let steps_w = start::steps_width(ui, &steps) + INSET + 2.0 * space::WORD;
    let fits = start::title_width(ui, title) + steps_w + link_w + 3.0 * INSET <= col.width();
    col.put(|w| {
        if !fits {
            let far = format!("{title}: {} of {} done", done.iter().filter(|d| **d).count(), done.len());
            return start::section_link(ui, &far, &link, w).then_some(Pressed::All);
        }
        start::section(ui, title, w, [steps_w + link_w, size::BUTTON], || {
            let mut hit = None;
            across(ui, [steps_w + link_w, size::BUTTON], &[Len::REST, Len::Is(link_w)], 0.0, |i, _| {
                if i == 0 {
                    hit = start::steps(ui, "home-step", &steps, &done).map(Pressed::Step)
                } else if link.show(ui) {
                    hit = Some(Pressed::All)
                }
            });
            hit
        })
    })
}

/// The body line and the short space between adjacent lines of a group.
pub(super) const LINE: f32 = size::BODY_LINE;
pub(super) const GAP: f32 = space::ICON / 2.0;
pub(super) const BORDER: f32 = size::DIALOG_BORDER;

/// A missing render has the same frame and a single kit icon. A Shot's
/// default fallback would put a drawing in place of the missing pixels.
pub(super) fn preview(ui: &Ui, area: Area, picture: Option<Shown>, icon: Icon) {
    if area.is_empty() {
        return;
    }
    let (at, end) = area.corners();
    if let Some(picture) = picture {
        card::cover(ui, picture, at, end, [0.5; 2]);
    } else {
        area.paint(t::DOCUMENT);
        icon::draw(ui, icon, area.stick(Stick::Centre, [size::ICON; 2]).corners().0);
    }
    line(&theme::paint(), at, end, t::LINE);
}

/// The hero and the three starter levels have the same focus and fallback.
pub(super) fn shot(ui: &Ui, shot: &card::Shot<'_>, area: Area, caption: bool) -> Touch {
    let on = touch(ui, &label(shot.tip.name, shot.id), area.size(), &shot.tip);
    crate::ui::kit::focus::row(ui);
    let mut parts = Dock::new(ui, area);
    if caption {
        let ink = on.ease(t::LINK, t::ACCENT_HOVER, t::ACCENT_PRESS);
        parts.gap(space::ICON);
        write(ui, parts.cut(Edge::Bottom, Len::Is(LINE)), ink, shot.tip.name);
    }
    preview(ui, parts.rest(), shot.picture, shot.icon);
    on.ring(ui, &theme::paint(), false);
    on
}

const LEAD: [f32; 2] = size::HOME_LEAD;

#[cfg(not(feature = "native"))]
pub(super) fn lead<T: Default>(
    ui: &Ui,
    col: &mut Column<'_>,
    photo: &card::Shot<'_>,
    title: &str,
    about: &str,
    buttons: impl FnMut(&mut Column<'_>) -> T,
) -> (Touch, T) {
    lead_with(ui, col, photo, title, about, &[], &[], buttons)
}

/// Keep the actions at the picture's foot even for a single line of copy.
/// A narrow pane stacks the picture and the copy. Long warnings grow the row.
pub(super) fn lead_with<T: Default>(
    ui: &Ui,
    col: &mut Column<'_>,
    photo: &card::Shot<'_>,
    title: &str,
    about: &str,
    changes: &[(Icon, &str)],
    warnings: &[String],
    mut buttons: impl FnMut(&mut Column<'_>) -> T,
) -> (Touch, T) {
    let out = col.inset(Pad::all(INSET), |inner| {
        let wide = solve(&[Len::Is(size::LEFT.1[0]), Len::Is(LEAD[0])], inner.width(), LINE)[1].1;
        let beside = wide >= LEAD[0] / 2.0;
        let width = if beside { wide } else { inner.width().min(LEAD[0]) };
        let height = (width * LEAD[1] / LEAD[0]).round();
        let picture = |col: &mut Column<'_>| {
            col.band(height, |a| shot(ui, photo, a.stick(Stick::Left, [width, height]), false)).unwrap_or_default()
        };
        let mut words_and_actions = |copy: &mut Column<'_>| {
            let body = words::wrap_lines(ui, about, copy.width());
            let warnings: Vec<_> = warnings.iter().map(|warn| words::wrap_lines(ui, warn, copy.width())).collect();
            let tall = size::ROW
                + GAP
                + LINE * body.len() as f32
                + space::WORD
                + (size::ROW + GAP) * changes.len() as f32
                + warnings.iter().map(|lines| LINE * lines.len() as f32 + space::ICON).sum::<f32>();
            copy.band(size::ROW, |a| {
                let _title = words::push_title_at(ui, LINE);
                write(ui, a, t::TEXT, title);
            });
            copy.space(GAP);
            for line in body {
                copy.band(LINE, |a| write(ui, a, t::DIM, &line));
            }
            copy.space(space::WORD);
            for &(icon, line) in changes {
                copy.space(GAP);
                copy.band(size::ROW, |area| {
                    let side = size::ICON - GAP;
                    let cells = area.columns(&[Len::Is(side), Len::REST], space::WORD);
                    icon::draw_at(ui, icon, cells[0].stick(Stick::Left, [side; 2]).corners().0, side, 1.0);
                    write(ui, cells[1], t::TEXT, line);
                });
            }
            for warning in warnings {
                for line in warning {
                    copy.band(LINE, |a| write(ui, a, t::WARN, &line));
                }
                copy.space(space::ICON);
            }
            copy.space(if beside { (height - tall - size::BUTTON).max(GAP) } else { GAP });
            buttons(copy)
        };
        if !beside {
            let on = picture(inner);
            inner.space(INSET);
            return (on, words_and_actions(inner));
        }
        let mut response = (Touch::default(), T::default());
        inner.beside(&[Len::Is(width), Len::REST], LINE, |n, child| {
            if n == 0 {
                response.0 = picture(child);
            } else {
                response.1 = words_and_actions(child);
            }
        });
        response
    });
    col.space(BORDER);
    col.put(|w| start::rule(ui, w));
    out
}

pub(super) const CARD_H: f32 = LINE * 2.0 + CAPTION * 2.0 + space::ICON;
const CAPTION: f32 = size::HOME_TOPIC_CAPTION;
const PHOTO: [f32; 2] = size::HOME_TOPIC_PICTURE;

/// What of a card is not its words or its picture: the edges and the gaps.
const BESIDE_WORDS: f32 = 2.0 * BORDER + space::ICON + space::EDGE + space::WORD;

/// How many cards stand side by side, and how wide their pictures are: five
/// as drawn, or as many as leave each the room its words need, which `holds`
/// answers. A square picture goes before a card does.
pub(super) fn across_count(width: f32, holds: impl Fn(f32) -> bool) -> (usize, f32) {
    let beside = |n: usize| ((width - space::ICON * (n - 1) as f32) / n as f32).floor() - BESIDE_WORDS;
    let sizes = (2..=5).rev().flat_map(|n| PHOTO.map(|photo| (n, photo)));
    sizes.into_iter().find(|&(n, photo)| holds(beside(n) - photo)).unwrap_or((1, PHOTO[0]))
}

fn about(topic: &Topic) -> &'static str {
    if topic.id == "level" { "Ground, bases, starts" } else { topic.about }
}

/// Every card's name and line stand in two lines of `room` with no word cut.
fn words_fit(ui: &Ui, room: f32) -> bool {
    let fits = |body: &str| {
        let lines = words::wrap_lines(ui, body, room);
        lines.len() <= 2 && body.split(' ').all(|word| ui.calc_text_size(word)[0] <= room)
    };
    TOPICS.iter().all(|topic| fits(topic.name)) && {
        let _small = words::push_caption(ui);
        TOPICS.iter().all(|topic| fits(about(topic)))
    }
}

pub(super) fn topics(ui: &Ui, col: &mut Column<'_>, mut picture: impl FnMut(&str) -> Option<Shown>) -> Option<&'static Topic> {
    let mut hit = None;
    col.inset(Pad::all(space::EDGE), |inner| {
        inner.gap(space::ICON);
        let (count, photo_w) = across_count(inner.width(), |room| words_fit(ui, room));
        for row in TOPICS.chunks(count) {
            inner.put(|w| {
                // A last row with fewer keeps the width of those above it.
                across(ui, [w, CARD_H], &vec![Len::REST; count], space::ICON, |i, a| {
                    let Some(topic) = row.get(i) else { return };
                    let level = if topic.id == "game-type" { "midship" } else { topic.picture() };
                    let photo = (!level.is_empty()).then(|| picture(level)).flatten();
                    if topic_card(ui, a, topic, photo_w, photo) {
                        hit = Some(topic)
                    }
                })
            });
        }
    });
    hit
}

fn topic_card(ui: &Ui, area: Area, topic: &Topic, photo_w: f32, photo: Option<Shown>) -> bool {
    let id = format!("home-topic-{}", topic.id);
    let about = about(topic);
    let tip = Tip::new(topic.name, topic.line).note(about).key(Bound::Focused("Return"));
    let on = touch(ui, &label(topic.name, &id), area.size(), &tip);
    crate::ui::kit::focus::row(ui);
    area.paint(on.ease(t::PANE, t::WINDOW, t::BUTTON_PRESS));
    line(&theme::paint(), on.min, on.max, on.ease(t::LINE, t::BUTTON_LINE, t::ACCENT));
    let inside = area.pad(Pad { left: BORDER + space::ICON, right: BORDER + space::EDGE, ..Pad::default() });
    let cells = inside.columns(&[Len::Is(photo_w), Len::REST], space::WORD);
    let frame = cells[0].stick(Stick::Centre, [photo_w, PHOTO[1]]);
    let icon = guide::icon(topic.page);
    if matches!(topic.id, "model" | "sound" | "voice" | "hud") && !frame.is_empty() {
        start::picture(ui, &theme::paint(), frame.corners().0, frame.size(), photo, icon);
    } else {
        preview(ui, frame, photo, icon);
    }
    let room = cells[1].width();
    let name = words::wrap_lines(ui, topic.name, room);
    if let Some(first) = name.first() {
        crate::ui::kit::touch::cut_to(topic.name, first);
    }
    let detail = {
        let _small = words::push_caption(ui);
        words::wrap_lines(ui, about, room)
    };
    let tall = LINE * name.len().min(2) as f32 + CAPTION * detail.len().min(2) as f32;
    let mut copy = Dock::new(ui, cells[1].stick(Stick::Left, [room, tall]));
    for line in name.iter().take(2) {
        write(ui, copy.cut(Edge::Top, Len::Is(LINE)), t::TEXT, line);
    }
    let _small = words::push_caption(ui);
    for line in detail.iter().take(2) {
        write(ui, copy.cut(Edge::Top, Len::Is(CAPTION)), t::DIM, line);
    }
    on.ring(ui, &theme::paint(), false);
    on.clicked
}

pub(super) fn good_to_know(ui: &Ui, col: &mut Column<'_>, facts: &[&str]) {
    col.put(|w| start::section_note(ui, "Good to know", "", w));
    col.inset(Pad::sides(INSET, space::EDGE), |inner| {
        for (i, fact) in facts.iter().enumerate() {
            if i > 0 {
                inner.space(space::WORD)
            }
            lines(ui, inner, t::LABEL, fact);
        }
    });
}
