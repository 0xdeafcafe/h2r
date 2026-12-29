//! A page that says how something is done: of an editor, of keeping and
//! sharing, of something to make, or every key there is.

use dear_imgui_rs::Ui;

use super::{Guide, attempt, topic_on, tries};
use crate::app::guide::{self, KEYS, Line, Section, Text, Topic};
use crate::app::shortcuts::{self, Context};
use crate::ui::guide::{icon, show};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Column, Len, Pad};
use crate::ui::kit::prose;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;

/// What was pressed on a page.
enum Hit {
    Try(&'static Topic),
    Go(&'static str),
}

impl Guide {
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let fonts = cx.studio.fonts();
        let id = self.page;
        let sound = id == "sound";
        let topic = topic_on(id);
        let off = topic.and_then(|topic| cx.app.try_off(topic));
        let text = guide::read(id);
        let making = guide::topic_of(id);
        let lead = making
            .map(|t| t.lead)
            .or(text.map(|t| t.lead))
            .unwrap_or("Every key, and where it works. A place's keys work while it has the keyboard.");
        let mut hit = None;
        let jump = self.jump.take();
        let all = Area::here(ui, cx.room).pad(Pad::sides(space::EDGE, 0.0));
        let width = if sound { size::GUIDE_SOUND_ARTICLE } else { size::GUIDE_ARTICLE };
        all.scroll(ui, &format!("##guide-{id}"), |column| {
            // Keep the scrollbar at the pane edge, outside the article.
            let gutter = (column.width() - width).max(0.0) * 0.5;
            column.inset(Pad { left: gutter.floor(), right: gutter.ceil(), ..Pad::sides(0.0, prose::ARTICLE_INSET) }, |article| {
                let does = topic.map(tries).unwrap_or_default();
                let try_it = Button::new("guide-try", "Try it", &does)
                    .key(Bound::Own("Enter")).tone(Tone::Primary).off(off.as_deref()).wide(ui);
                let head = |words: &mut Column<'_>| {
                    if sound {
                        words.put(|w| prose::article_title(ui, guide::title(id), w));
                        words.space(space::MOVE_GAP);
                        words.put(|w| prose::article_intro(ui, fonts.regular, lead, w));
                    } else {
                        words.put(|w| prose::head(ui, guide::title(id), w));
                        words.space(space::WORD);
                        words.put(|w| prose::say(ui, t::LABEL, lead, w));
                    }
                    if let Some(text) = text.filter(|text| !text.opens.is_empty()) {
                        words.space(space::MOVE_GAP + space::GROUP);
                        words.put(|w| prose::sources(ui, &text.opens, w));
                    }
                };
                if let Some(topic) = topic {
                    let mut action = |body: &mut Column<'_>| {
                        if body.put(|w| try_it.width(w.min(try_it.natural(ui))).show(ui)) {
                            hit = Some(Hit::Try(topic));
                        }
                    };
                    let wide = try_it.natural(ui);
                    if article.width() >= size::DOC_MIN {
                        article.beside(&[Len::REST, Len::Is(wide)], prose::SECTION_GAP, |n, cell| {
                            if n == 0 { head(cell); } else { action(cell); }
                        });
                    } else {
                        head(article);
                        article.space(space::WORD);
                        action(article);
                    }
                } else {
                    head(article);
                }
                if let Some(topic) = topic && !sound {
                    article.space(space::WORD);
                    super::illustration::topic(cx, article, topic);
                }
                let next = match (making, text) {
                    (Some(topic), _) => made(ui, article, topic),
                    (_, Some(text)) => told(ui, article, text, jump, sound.then_some(&mut self.sound_mark)),
                    _ => { every_key(ui, article); None },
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

/// Two article columns, or one under the other when room runs out.
fn two_columns<R>(body: &mut Column<'_>, mut left: impl FnMut(&mut Column<'_>), mut right: impl FnMut(&mut Column<'_>) -> R) -> Option<R> {
    if body.width() >= size::DIALOG_CREATION {
        let mut result = None;
        body.beside(&[Len::REST; 2], space::GUIDE_COLUMNS, |i, column| {
            if i == 0 {
                left(column);
            } else {
                result = Some(right(column));
            }
        });
        return result;
    }
    left(body);
    Some(right(body))
}

fn heading(ui: &Ui, body: &mut Column<'_>, name: &str) {
    body.put(|w| prose::head(ui, name, w));
    body.space(space::WORD);
}

/// The pages to read next, each with why. The one pressed.
fn read_next(ui: &Ui, body: &mut Column<'_>, pages: &[(&'static str, &'static str)]) -> Option<&'static str> {
    if pages.is_empty() {
        return None;
    }
    heading(ui, body, "Read next");
    let mut hit = None;
    for (n, (id, why)) in pages.iter().enumerate() {
        if n > 0 {
            body.space(space::GROUP);
        }
        let key = format!("guide-next-{id}");
        let tip = Tip::new(guide::title(id), why);
        if body.put(|w| prose::next_link(ui, &key, icon(id), tip, w)) {
            hit = Some(*id);
        }
    }
    hit
}

/// A page of something to make: what is done, and what opens.
fn made(ui: &Ui, body: &mut Column<'_>, topic: &'static Topic) -> Option<&'static str> {
    body.space(prose::SECTION_GAP);
    two_columns(body, |left| {
        heading(ui, left, "What you will do");
        left.gap(space::WORD);
        for (n, said) in topic.steps.iter().enumerate() {
            left.put(|w| prose::step(ui, n, "", said, w));
        }
        left.space(prose::SECTION_GAP);
    }, |right| {
        heading(ui, right, "It opens");
        for o in topic.opens {
            right.put(|w| prose::thing(ui, icon(o.like), o.name, o.note, w));
        }
        if !topic.needs.is_empty() {
            right.space(prose::SECTION_GAP);
            heading(ui, right, "Needs");
            right.put(|w| prose::thing(ui, Icon::Info, topic.needs, "", w));
        }
        right.space(prose::SECTION_GAP);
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
    heading(ui, body, title);
    let rows: Vec<(Vec<String>, &str)> = rows.iter().map(|(keys, does)| (keys.clone(), does.as_str())).collect();
    body.put(|w| prose::keys(ui, &rows, w));
    body.space(prose::SECTION_GAP);
}

/// A page with a text of its own: what is where across it, then what is
/// done at the left, and the keys at the right. The section `jump` is
/// scrolled to.
fn told(ui: &Ui, body: &mut Column<'_>, text: &'static Text, jump: Option<usize>, mut sound_mark: Option<&mut Option<usize>>) -> Option<&'static str> {
    let named = |s: &&Section| s.title == "What is where";
    let asked = jump.and_then(|n| text.sections.get(n));
    let arrives = |column: &Column<'_>, section: &Section| {
        if asked.is_some_and(|asked| std::ptr::eq(asked, section)) {
            column.scroll_to_next();
        }
    };
    let mut diagram_y = None;
    for section in text.sections.iter().filter(named) {
        arrives(body, section);
        if body.width() >= size::DIALOG_CREATION && sound_mark.is_some() {
            body.space(size::ICON);
            body.band(size::GUIDE_DIAGRAM, |area| {
                diagram_y = Some(area.corners().0[1] - ui.window_pos()[1] + ui.scroll_y());
                super::illustration::sound(ui, area, sound_mark.as_deref().copied().flatten());
            });
            body.space(size::ICON);
        } else {
            body.space(prose::SECTION_GAP);
            heading(ui, body, section.title);
        }
        if !super::illustration::parts(ui, body, section) {
            section_lines(ui, body, section);
        }
    }
    body.space(prose::SECTION_GAP);
    two_columns(body, |left| {
        for section in text.sections.iter().filter(|s| !named(s)) {
            arrives(left, section);
            heading(ui, left, section.title);
            if let (Some(mark), Some(y), "Five things people do first") = (sound_mark.as_deref_mut(), diagram_y, section.title) {
                sound_steps(ui, left, section, mark, y);
            } else {
                section_lines(ui, left, section);
            }
            left.space(prose::SECTION_GAP);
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

fn sound_steps(ui: &Ui, body: &mut Column<'_>, section: &Section, mark: &mut Option<usize>, diagram_y: f32) {
    let parts = [0, 2, 0, 1, 4];
    for (n, line) in section.lines.iter().enumerate() {
        let Line::Step { name, about } = line else { continue };
        if n > 0 {
            body.space(space::WORD);
        }
        let id = format!("guide-sound-show-{n}");
        let button = Button::new(&id, "Show me", "Shows this part of the Sound editor above").tone(Tone::Link);
        if body.put(|w| prose::step_link(ui, n, name, about, button, w)) {
            *mark = parts.get(n).copied();
            ui.set_scroll_y((diagram_y - space::WORD).max(0.0));
        }
    }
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
    body.space(prose::SECTION_GAP);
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
    let _ = two_columns(body, |column| {
        for (place, rows) in &left {
            key_table(ui, column, place.title(), rows);
        }
    }, |column| {
        for (place, rows) in &right {
            key_table(ui, column, place.title(), rows);
        }
    });
}
