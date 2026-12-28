//! A page that says how something is done: of an editor, of keeping and
//! sharing, of something to make, or every key there is.

use super::{Guide, attempt, topic_on, tries};
use crate::app::guide::{self, KEYS, Line, Section, Text, Topic};
use crate::app::shortcuts::{self, Context};
use crate::ui::guide::{icon, show};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::prose;
use crate::ui::kit::start::{INSET, Link};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::words::{Words, push_title_at};
use crate::ui::screens::home::Pen;
use crate::ui::shell::Cx;

/// The widest a page gets, and the least that has two columns.
const TWO: f32 = size::DIALOG_CREATION;
/// Round a page, and between its parts.
const APART: f32 = INSET + space::EDGE;

/// What was pressed on a page.
enum Hit {
    Try(&'static Topic),
    Go(&'static str),
}

/// Two pens for two columns under `pen`, or the same one twice.
fn columns(ui: &dear_imgui_rs::Ui, pen: &mut Pen) -> Option<[Pen; 2]> {
    if pen.w < TWO {
        return None;
    }
    pen.put(ui, |width| {
        let line = Area::here(ui, [width, size::ROW]);
        let [left, right] = <[Area; 2]>::try_from(line.columns(&[Len::REST; 2], 2.0 * INSET)).ok()?;
        Some([left, right].map(|area| {
            let [x, y] = area.corners().0;
            Pen { x, y, w: area.width() }
        }))
    })
}

impl Guide {
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let fonts = cx.studio.fonts();
        let id = self.page;
        let sound = id == "sound";
        let topic = topic_on(id);
        let off = topic.and_then(|topic| cx.app.try_off(topic));
        let lead = guide::topic_of(id)
            .map(|t| t.lead)
            .or(guide::read(id).map(|t| t.lead))
            .unwrap_or("Every key, and where it works. A place's keys work while it has the keyboard.");
        let mut hit = None;
        let all = Area::here(ui, cx.room).pad(Pad::sides(space::EDGE, 0.0));
        let width = if sound { size::DIALOG_WIDE } else { 2.0 * size::RIGHT.1[1] };
        all.stick(Stick::Top, [width, all.height()]).scroll(ui, &format!("##guide-{id}"), |column| {
            column.inset(Pad::sides(0.0, APART), |article| {
                let does = topic.map(tries).unwrap_or_default();
                let try_it = topic.map(|topic| {
                    let button = Button::new("guide-try", "Try it", &does).key(Bound::Own("Enter")).tone(Tone::Primary).off(off.as_deref()).wide(ui);
                    (topic, button)
                });
                let try_width = try_it.map_or(0.0, |(_, button)| button.natural(ui));
                let cells = [Len::REST, Len::Is(try_width)];
                let lengths = &cells[..if try_it.is_some() { 2 } else { 1 }];
                article.put(|width| {
                    layout::across(ui, [width, size::TITLE], lengths, space::EDGE, |cell, area| {
                        if let Some((topic, button)) = try_it.filter(|_| cell == 1) {
                            area.stick(Stick::Right, [try_width, size::dialog_button_height()]).draw(ui, |area| {
                                if button.width(area.width()).show(ui) {
                                    hit = Some(Hit::Try(topic));
                                }
                            });
                        } else {
                            let title = crate::ui::kit::words::fit(ui, guide::title(id), area.width());
                            if sound {
                                let _title = push_title_at(ui, size::PANE_TITLE);
                                ui.text(title);
                            } else {
                                Words::Title.show(ui, &fonts, &title);
                            }
                        }
                    });
                });
                article.space(space::ICON);
                article.put(|w| prose::say(ui, t::LABEL, lead, w));
                article.space(space::WORD);
                if let Some(topic) = topic && !sound {
                    super::illustration::topic(cx, article, topic);
                }
                let next = match (guide::topic_of(id), guide::read(id)) {
                    (Some(topic), _) => guide_columns(ui, article, |pen| made(cx, pen, topic)),
                    (_, Some(text)) => told(cx, article, text, sound),
                    _ => guide_columns(ui, article, |pen| { every_key(cx, pen); None }),
                };
                hit = next.map(Hit::Go).or(hit.take());
            });
        });
        match hit {
            Some(Hit::Try(topic)) => attempt(cx, topic),
            Some(Hit::Go(page)) => show(cx.app, page),
            None => {}
        }
    }
}

/// Article columns must be able to end at different heights inside a
/// single scroll area. The existing guide columns do that for the body.
fn guide_columns<T>(ui: &dear_imgui_rs::Ui, column: &mut Column<'_>, draw: impl FnOnce(&mut Pen) -> T) -> T {
    column.put(|width| {
        let mut pen = Pen { w: width, ..Pen::here(ui) };
        let hit = draw(&mut pen);
        end_at(ui, [pen.x, pen.y]);
        hit
    })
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
        pen.put(ui, |width| {
            layout::column_wide(ui, width, |column| {
                column.inset(Pad { left: size::ICON + space::WORD, bottom: space::ICON, ..Pad::default() }, |under| {
                    under.put(|width| prose::say(ui, t::DIM, why, width));
                });
            });
        });
    }
    hit
}

/// A page of something to make: what is done, and what opens.
fn made(cx: &Cx<'_, '_>, pen: &mut Pen, topic: &'static Topic) -> Option<&'static str> {
    let ui = cx.ui;
    pen.gap(APART);
    let two = columns(ui, pen);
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
fn told(cx: &mut Cx<'_, '_>, column: &mut Column<'_>, text: &'static Text, sound: bool) -> Option<&'static str> {
    let ui = cx.ui;
    let opens = text.opens.join(", ");
    column.put(|w| prose::say(ui, t::DIM, &format!("Opens from {opens}"), w));
    column.space(APART);
    // Numbered parts run across the page, above the two columns.
    let named = |s: &&Section| s.title == "What is where";
    for section in text.sections.iter().filter(named) {
        if !sound || !super::illustration::sound(ui, column, section) {
            column.put(|w| prose::head(ui, section.title, w));
        }
        guide_columns(ui, column, |pen| {
            if !super::illustration::parts(cx, pen, section) {
                section_lines(cx, pen, section);
            }
        });
        column.space(APART);
    }
    guide_columns(ui, column, |pen| article_sections(cx, pen, text, named))
}

fn article_sections(
    cx: &Cx<'_, '_>, pen: &mut Pen, text: &'static Text, is_diagram: impl Fn(&&Section) -> bool,
) -> Option<&'static str> {
    let ui = cx.ui;
    let two = columns(ui, pen);
    let [mut left, right] = two.unwrap_or([*pen; 2]);
    for section in text.sections.iter().filter(|s| !is_diagram(s)) {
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
    let Some(mut both) = columns(cx.ui, pen) else {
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
