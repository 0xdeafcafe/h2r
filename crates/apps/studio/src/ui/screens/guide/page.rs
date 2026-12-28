//! A page that says how something is done: of an editor, of keeping and
//! sharing, of something to make, or every key there is.

use dear_imgui_rs::{StyleVar, TableColumnWidth, Ui};

use super::{Guide, attempt, topic_on, tries};
use crate::app::guide::{self, KEYS, Line, Section, Text, Topic};
use crate::app::shortcuts::{self, Context};
use crate::ui::guide::{icon, show};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Column, Dock, Edge, Len, Pad, Stick, column};
use crate::ui::kit::prose;
use crate::ui::kit::row::Table;
use crate::ui::kit::start::Link;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::{self, Words};
use crate::ui::shell::Cx;

const PAGE_WIDTH: f32 = 2.0 * size::DIALOG_WIDTH;
const PAGE_INSET: f32 = space::LEVEL_CARD_INSET + space::EDGE;
const SECTION_GAP: f32 = PAGE_INSET;

impl Guide {
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let id = self.page;
        let topic = topic_on(id);
        let off = topic.and_then(|topic| cx.app.try_off(topic));
        let lead = guide::topic_of(id)
            .map(|t| t.lead)
            .or(guide::read(id).map(|t| t.lead))
            .unwrap_or("Every key, and where it works. A place's keys work while it has the keyboard.");
        let mut try_it = false;
        let mut next = None;
        let room = Area::here(ui, cx.room).pad(Pad::sides(PAGE_INSET, 0.0));
        let article = room.stick(Stick::Top, [PAGE_WIDTH, room.height()]);
        article.scroll(ui, &format!("##guide-{id}"), |body| {
            body.inset(Pad::sides(0.0, PAGE_INSET), |body| {
                let does = topic.map(tries);
                let action = does.as_deref().map(|does| {
                    Button::new("guide-try", "Try it", does).key(Bound::Own("Enter")).tone(Tone::Primary).off(off.as_deref())
                });
                try_it = head(cx, body, guide::title(id), lead, action);
                if let Some(topic) = topic && id != "sound" {
                    super::illustration::topic(cx, body, topic);
                }
                next = match (guide::topic_of(id), guide::read(id)) {
                    (Some(topic), _) => made(ui, body, topic),
                    (_, Some(text)) => told(cx, body, text),
                    _ => {
                        every_key(ui, body);
                        None
                    }
                };
            });
        });
        if let Some(page) = next {
            show(cx.app, page);
        } else if try_it && let Some(topic) = topic {
            attempt(cx, topic);
        }
    }
}

fn head(cx: &Cx<'_, '_>, body: &mut Column<'_>, title: &str, lead: &str, action: Option<Button<'_>>) -> bool {
    let ui = cx.ui;
    let fonts = cx.studio.fonts();
    let mut pressed = false;
    let action = action.map(|button| button.wide(ui));
    let beside = action.filter(|button| button.natural(ui) + PAGE_INSET + size::LABEL_W <= body.width());
    let mut lead_inset = Pad::default();
    if let Some(button) = beside {
        let width = button.natural(ui);
        lead_inset.right = width + PAGE_INSET;
        body.band(size::TITLE.max(size::dialog_button_height()), |area| {
            let mut dock = Dock::new(ui, area);
            dock.gap(PAGE_INSET);
            let button_area = dock.cut(Edge::Right, Len::Is(width));
            dock.fill(|title_area| {
                let title = {
                    let _font = ui.push_font(fonts.title);
                    words::fit(ui, title, title_area.width())
                };
                Words::Title.show(ui, &fonts, &title);
            });
            button_area.draw(ui, |_| pressed = button.show(ui));
        });
    } else {
        body.put(|width| {
            let title = {
                let _font = ui.push_font(fonts.title);
                words::fit(ui, title, width)
            };
            Words::Title.show(ui, &fonts, &title);
        });
    }
    body.space(space::WORD);
    body.inset(lead_inset, |body| body.put(|w| prose::say(ui, t::LABEL, lead, w)));
    if let Some(button) = action && beside.is_none() {
        body.space(space::WORD);
        pressed = crate::ui::screens::parts::buttons(ui, body, &[button]).is_some();
    }
    body.space(space::WORD);
    pressed
}

/// The plain table keeps each column at its natural height.
fn two_columns<R>(ui: &Ui, body: &mut Column<'_>, id: &str, left: impl FnOnce(&mut Column<'_>), right: impl FnOnce(&mut Column<'_>) -> R) -> Option<R> {
    if body.width() >= size::DIALOG_CREATION {
        return body.put(|width| {
            let _padding = ui.push_style_var(StyleVar::CellPadding([size::DIALOG_INSET, 0.0]));
            let table = Table::plain(ui, id, 2, [width, 0.0])?;
            table.column("Left", Some(TableColumnWidth::Stretch(1.0)));
            table.column("Right", Some(TableColumnWidth::Stretch(1.0)));
            table.row(0.0);
            table.cell(0);
            column(ui, left);
            table.cell(1);
            Some(column(ui, right))
        });
    }
    left(body);
    body.space(SECTION_GAP);
    Some(right(body))
}

/// The pages to read next, each with why. The one pressed.
fn read_next(ui: &Ui, body: &mut Column<'_>, pages: &[(&'static str, &'static str)]) -> Option<&'static str> {
    body.put(|w| prose::head(ui, "Read next", w));
    let mut hit = None;
    for (id, why) in pages {
        let key = format!("guide-next-{id}");
        let tip = Tip::new(guide::title(id), why);
        if body.put(|w| Link::new(&key, icon(id), tip).show(ui, w)) {
            hit = Some(*id);
        }
        let pad = Pad { left: size::ICON + space::WORD, bottom: space::ICON, ..Pad::default() };
        body.inset(pad, |under| under.put(|w| prose::say(ui, t::DIM, why, w)));
    }
    hit
}

/// A page of something to make: what is done, and what opens.
fn made(ui: &Ui, body: &mut Column<'_>, topic: &'static Topic) -> Option<&'static str> {
    body.space(SECTION_GAP);
    two_columns(ui, body, "##guide-make-columns", |left| {
        left.put(|w| prose::head(ui, "What you will do", w));
        left.gap(space::WORD);
        for (n, said) in topic.steps.iter().enumerate() {
            left.put(|w| prose::step(ui, n, "", said, w));
        }
    }, |right| {
        right.put(|w| prose::head(ui, "It opens", w));
        for o in topic.opens {
            right.put(|w| prose::thing(ui, icon(o.like), o.name, o.note, w));
        }
        if !topic.needs.is_empty() {
            right.space(SECTION_GAP);
            right.put(|w| prose::head(ui, "Needs", w));
            right.put(|w| prose::thing(ui, Icon::Info, topic.needs, "", w));
        }
        right.space(SECTION_GAP);
        read_next(ui, right, &[(topic.editor, "every part of the editor it is made in"), ("packages", "where it is kept, and sharing it")])
    }).flatten()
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

fn key_table(ui: &Ui, body: &mut Column<'_>, title: &str, rows: &Keys) {
    if rows.is_empty() {
        return;
    }
    body.put(|w| prose::head(ui, title, w));
    let rows: Vec<(Vec<String>, &str)> = rows.iter().map(|(keys, does)| (keys.clone(), does.as_str())).collect();
    body.put(|w| prose::keys(ui, &rows, w));
    body.space(SECTION_GAP);
}

/// A page with a text of its own: what is where across it, then what is
/// done at the left, and the keys at the right.
fn told(cx: &Cx<'_, '_>, body: &mut Column<'_>, text: &'static Text) -> Option<&'static str> {
    let ui = cx.ui;
    let opens = text.opens.join(", ");
    body.put(|w| prose::say(ui, t::DIM, &format!("Opens from {opens}"), w));
    body.space(SECTION_GAP);
    let named = |s: &&Section| s.title == "What is where";
    for section in text.sections.iter().filter(named) {
        if cx.app.guide_page() != "sound" || !super::illustration::sound(ui, body, section) {
            body.put(|w| prose::head(ui, section.title, w));
        }
        if !super::illustration::parts(ui, body, section) {
            section_lines(ui, body, section);
        }
        body.space(SECTION_GAP);
    }
    two_columns(ui, body, "##guide-article-columns", |left| {
        for section in text.sections.iter().filter(|s| !named(s)) {
            left.put(|w| prose::head(ui, section.title, w));
            section_lines(ui, left, section);
            left.space(SECTION_GAP);
        }
    }, |right| {
        let current = places();
        for place in &text.keys {
            let title = if text.keys.len() == 1 { "Every key".to_owned() } else { format!("Keys: {}", place.title()) };
            // The keys that work everywhere have a page of their own.
            if *place != Context::Global && let Some((_, rows)) = current.iter().find(|(p, _)| p == place) {
                key_table(ui, right, &title, rows);
            }
        }
        let mut next = text.next.clone();
        if text.keys.contains(&Context::Global) && !next.iter().any(|(id, _)| *id == KEYS) {
            next.push((KEYS, "the keys that work everywhere"));
        }
        read_next(ui, right, &next)
    }).flatten()
}

/// The lines of a section, those of one kind together.
fn section_lines(ui: &Ui, body: &mut Column<'_>, section: &'static Section) {
    let kind = |line: &Line| std::mem::discriminant(line);
    let mut n = 0;
    for run in section.lines.chunk_by(|a, b| kind(a) == kind(b)) {
        match run[0] {
            Line::Words(_) => {
                for line in run {
                    if let Line::Words(said) = line {
                        body.put(|w| prose::say(ui, t::LABEL, said, w));
                    }
                }
            }
            Line::Point(_) => {
                let all: Vec<&str> = run.iter().filter_map(|l| if let Line::Point(said) = l { Some(*said) } else { None }).collect();
                body.put(|w| prose::notes(ui, &all, w));
            }
            Line::Named { .. } => {
                let all: Vec<(&str, &str)> = run.iter().filter_map(|l| if let Line::Named { name, about } = l { Some((*name, *about)) } else { None }).collect();
                body.space(space::ICON);
                body.put(|w| prose::names(ui, &all, w));
            }
            Line::Step { .. } => {
                for line in run {
                    if let Line::Step { name, about } = line {
                        body.space(space::ICON);
                        body.put(|w| prose::step(ui, n, name, about, w));
                        body.space(space::ICON);
                        n += 1;
                    }
                }
            }
        }
    }
}

/// Every key, a table for each place.
fn every_key(ui: &Ui, body: &mut Column<'_>) {
    body.space(SECTION_GAP);
    let places = places();
    if body.width() < size::DIALOG_CREATION {
        for (place, rows) in &places {
            key_table(ui, body, place.title(), rows);
        }
        return;
    }
    let mut columns = [Vec::new(), Vec::new()];
    let mut lengths = [0, 0];
    for (place, rows) in &places {
        if !rows.is_empty() {
            let n = usize::from(lengths[1] < lengths[0]);
            columns[n].push((place, rows));
            lengths[n] += 1 + rows.len();
        }
    }
    let [left, right] = columns;
    let _ = two_columns(ui, body, "##guide-key-columns", |column| {
        for (place, rows) in left {
            key_table(ui, column, place.title(), rows);
        }
    }, |column| {
        for (place, rows) in right {
            key_table(ui, column, place.title(), rows);
        }
    });
}
