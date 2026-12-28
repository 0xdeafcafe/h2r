//! A page that says how something is done: of an editor, of keeping and
//! sharing, of something to make, or every key there is.

use super::{Guide, attempt, topic_on, tries};
use crate::app::guide::{self, KEYS, Line, Section, Text, Topic};
use crate::app::shortcuts::{self, Context};
use crate::ui::guide::{icon, show};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::prose;
use crate::ui::kit::start::{INSET, Link};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::words::{Words, push_title_at};
use crate::ui::screens::home::Pen;
use crate::ui::shell::Cx;

/// The widest a page gets, and the least that has two columns.
const WIDE: f32 = 1080.0;
const TWO: f32 = 680.0;
/// Round a page, and between its parts.
const ROUND: f32 = 24.0;
const APART: f32 = 20.0;
const SOUND_WIDTH: f32 = 936.0;
const SOUND_GAP: f32 = 32.0;

/// What was pressed on a page.
enum Hit {
    Try(&'static Topic),
    Go(&'static str),
}

/// Two pens for two columns under `pen`, or the same one twice.
fn columns(pen: &Pen, gap: f32) -> Option<[Pen; 2]> {
    if pen.w < TWO {
        return None;
    }
    let left = ((pen.w - gap) * 0.5).floor();
    Some([Pen { w: left, ..*pen }, Pen { x: pen.x + left + gap, w: pen.w - left - gap, ..*pen }])
}

impl Guide {
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let fonts = cx.studio.fonts();
        let id = self.page;
        let sound = id == "sound";
        let (round, wide) = if sound { (APART, SOUND_WIDTH) } else { (ROUND, WIDE) };
        let topic = topic_on(id);
        let off = topic.and_then(|topic| cx.app.try_off(topic));
        let lead = guide::topic_of(id)
            .map(|t| t.lead)
            .or(guide::read(id).map(|t| t.lead))
            .unwrap_or("Every key, and where it works. A place's keys work while it has the keyboard.");
        let mut hit = None;
        scroll(ui, &format!("##guide-{id}"), cx.room, || {
            let all = Pen::here(ui);
            let width = (all.w - 2.0 * round).clamp(1.0, wide);
            let mut pen = Pen { x: all.x + ((all.w - width) * 0.5).floor(), y: all.y + round, w: width };

            // Try it stands beside the title, where it is first seen.
            let top = pen;
            let mut head = pen;
            if let Some(topic) = topic {
                let does = tries(topic);
                let button = Button::new("guide-try", "Try it", &does).key(Bound::Own("Enter")).tone(Tone::Primary).off(off.as_deref());
                let wide = button.wide(ui).natural(ui).max(size::DIALOG_BUTTON[0]);
                let mut at = Pen { x: top.x + top.w - wide, w: wide, ..top };
                if at.put(ui, |_| button.wide(ui).show(ui)) {
                    hit = Some(Hit::Try(topic));
                }
                head.w -= wide + round;
            }
            head.put(ui, |_| {
                if sound {
                    let _title = push_title_at(ui, 24.0);
                    ui.text(guide::title(id));
                } else {
                    Words::Title.show(ui, &fonts, guide::title(id));
                }
            });
            head.gap(space::WORD);
            head.put(ui, |w| prose::say(ui, t::LABEL, lead, w));
            pen.y = head.y + space::WORD;
            if let Some(topic) = topic && !sound {
                super::illustration::topic(cx, &mut pen, topic);
            }
            let next = match (guide::topic_of(id), guide::read(id)) {
                (Some(topic), _) => made(cx, &mut pen, topic),
                (_, Some(text)) => told(cx, &mut pen, text, sound),
                _ => {
                    every_key(cx, &mut pen);
                    None
                }
            };
            hit = next.map(Hit::Go).or(hit.take());
            end_at(ui, [all.x, pen.y + round]);
        });
        match hit {
            Some(Hit::Try(topic)) => attempt(cx, topic),
            Some(Hit::Go(page)) => show(cx.app, page),
            None => {}
        }
    }
}

/// The pages to read next, each with why. The one pressed.
fn read_next(cx: &Cx<'_, '_>, pen: &mut Pen, pages: &[(&'static str, &'static str)]) -> Option<&'static str> {
    let ui = cx.ui;
    pen.put(ui, |w| prose::head(ui, "Read next", w));
    let mut hit = None;
    for (id, why) in pages {
        let key = format!("guide-next-{id}");
        let tip = Tip::new(guide::title(id), why);
        if pen.put(ui, |w| Link::new(&key, icon(id), tip).show(ui, w)) {
            hit = Some(*id);
        }
        let mut under = Pen { x: pen.x + size::ICON + space::WORD, w: pen.w - size::ICON - space::WORD, ..*pen };
        under.put(ui, |w| prose::say(ui, t::DIM, why, w));
        pen.y = under.y + space::ICON;
    }
    hit
}

/// A page of something to make: what is done, and what opens.
fn made(cx: &Cx<'_, '_>, pen: &mut Pen, topic: &'static Topic) -> Option<&'static str> {
    let ui = cx.ui;
    pen.gap(APART);
    let two = columns(pen, 2.0 * INSET);
    let [mut left, right] = two.unwrap_or([*pen; 2]);
    left.put(ui, |w| prose::head(ui, "What you will do", w));
    for (n, said) in topic.steps.iter().enumerate() {
        left.gap(space::ICON);
        left.put(ui, |w| prose::step(ui, n, "", said, w));
        left.gap(space::ICON);
    }
    let mut right = if two.is_some() { right } else { Pen { y: left.y + APART, ..left } };
    right.put(ui, |w| prose::head(ui, "It opens", w));
    for o in topic.opens {
        right.put(ui, |w| prose::thing(ui, icon(o.like), o.name, o.note, w));
    }
    if !topic.needs.is_empty() {
        right.gap(APART);
        right.put(ui, |w| prose::head(ui, "Needs", w));
        right.put(ui, |w| prose::thing(ui, Icon::Info, topic.needs, "", w));
    }
    right.gap(APART);
    let hit = read_next(cx, &mut right, &[(topic.editor, "every part of the editor it is made in"), ("packages", "where it is kept, and sharing it")]);
    pen.y = left.y.max(right.y);
    hit
}

type Keys = Vec<(Vec<String>, String)>;

/// The keys of each place, those that do the same on one row.
fn places() -> Vec<(Context, Keys)> {
    shortcuts::cheat_sheet().into_iter().map(|(place, lines)| (place, together(lines))).collect()
}

fn together(lines: Vec<(String, String)>) -> Keys {
    let mut rows: Keys = Vec::new();
    for (key, does) in lines {
        let key = host_shell::words::keys(&key);
        match rows.iter_mut().find(|(_, said)| *said == does) {
            Some((keys, _)) => keys.push(key),
            None => rows.push((vec![key], does)),
        }
    }
    rows
}

fn key_table(cx: &Cx<'_, '_>, pen: &mut Pen, title: &str, rows: &Keys) {
    if rows.is_empty() {
        return;
    }
    let ui = cx.ui;
    pen.put(ui, |w| prose::head(ui, title, w));
    let rows: Vec<(Vec<String>, &str)> = rows.iter().map(|(keys, does)| (keys.clone(), does.as_str())).collect();
    pen.put(ui, |w| prose::keys(ui, &rows, w));
    pen.gap(APART);
}

/// A page with a text of its own: what is where across it, then what is
/// done at the left, and the keys at the right.
fn told(cx: &mut Cx<'_, '_>, pen: &mut Pen, text: &'static Text, sound: bool) -> Option<&'static str> {
    let ui = cx.ui;
    let opens = text.opens.join(", ");
    pen.put(ui, |w| prose::say(ui, t::DIM, &format!("Opens from {opens}"), w));
    pen.gap(APART);
    // Numbered parts run across the page, above the two columns.
    let named = |s: &&Section| s.title == "What is where";
    for section in text.sections.iter().filter(named) {
        if !sound || !super::illustration::sound(ui, pen, section) {
            pen.put(ui, |w| prose::head(ui, section.title, w));
        }
        if !super::illustration::parts(cx, pen, section) {
            section_lines(cx, pen, section);
        }
        pen.gap(APART);
    }
    let two = columns(pen, if sound { SOUND_GAP } else { 2.0 * INSET });
    let [mut left, right] = two.unwrap_or([*pen; 2]);
    for section in text.sections.iter().filter(|s| !named(s)) {
        left.put(ui, |w| prose::head(ui, section.title, w));
        section_lines(cx, &mut left, section);
        left.gap(APART);
    }
    let mut right = if two.is_some() { right } else { left };
    let current = places();
    for place in &text.keys {
        let title = if text.keys.len() == 1 { "Every key".to_owned() } else { format!("Keys: {}", place.title()) };
        // The keys that work everywhere have a page of their own.
        if *place != Context::Global && let Some((_, rows)) = current.iter().find(|(p, _)| p == place) {
            key_table(cx, &mut right, &title, rows);
        }
    }
    let mut next = text.next.clone();
    if text.keys.contains(&Context::Global) && !next.iter().any(|(id, _)| *id == KEYS) {
        next.push((KEYS, "the keys that work everywhere"));
    }
    let hit = read_next(cx, &mut right, &next);
    pen.y = if two.is_some() { left.y.max(right.y) } else { right.y };
    hit
}

/// The lines of a section, those of one kind together.
fn section_lines(cx: &Cx<'_, '_>, pen: &mut Pen, section: &'static Section) {
    let ui = cx.ui;
    let kind = |line: &Line| std::mem::discriminant(line);
    let mut n = 0;
    for run in section.lines.chunk_by(|a, b| kind(a) == kind(b)) {
        match run[0] {
            Line::Words(_) => {
                for line in run {
                    if let Line::Words(said) = line {
                        pen.put(ui, |w| prose::say(ui, t::LABEL, said, w));
                    }
                }
            }
            Line::Point(_) => {
                let all: Vec<&str> = run.iter().filter_map(|l| if let Line::Point(said) = l { Some(*said) } else { None }).collect();
                pen.put(ui, |w| prose::notes(ui, &all, w));
            }
            Line::Named { .. } => {
                let all: Vec<(&str, &str)> = run.iter().filter_map(|l| if let Line::Named { name, about } = l { Some((*name, *about)) } else { None }).collect();
                pen.gap(space::ICON);
                pen.put(ui, |w| prose::names(ui, &all, w));
            }
            Line::Step { .. } => {
                for line in run {
                    if let Line::Step { name, about } = line {
                        pen.gap(space::ICON);
                        pen.put(ui, |w| prose::step(ui, n, name, about, w));
                        pen.gap(space::ICON);
                        n += 1;
                    }
                }
            }
        }
    }
}

/// Every key, a table for each place.
fn every_key(cx: &Cx<'_, '_>, pen: &mut Pen) {
    pen.gap(APART);
    let places = places();
    let Some(mut both) = columns(pen, 2.0 * INSET) else {
        for (place, rows) in places {
            key_table(cx, pen, place.title(), &rows);
        }
        return;
    };
    for (place, rows) in places {
        // Under whichever column is shorter.
        let n = usize::from(both[1].y < both[0].y);
        key_table(cx, &mut both[n], place.title(), &rows);
    }
    pen.y = both[0].y.max(both[1].y);
}
