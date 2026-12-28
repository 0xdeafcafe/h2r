//! What a playlist plays, as pictures: a row a map, with its game type, how
//! often it is drawn, and in the menu what can be done to it. A slot with
//! no playlist shows the kinds one can be made of.

use dear_imgui_rs::Key;
use hopper_edit::choices::variant_label;
use hopper_edit::map_variants::level_name;
use hopper_edit::model::{self, EditHopper, EditRecord, MAX_WEIGHT};
use hopper_edit::players;
use live_proto::hopper::{MAX_RECORDS, defaults};

use super::{FULL, LAST, Writing, edit, own};
use crate::app::playlist_edit::game_name;
use crate::app::{App, PlaylistEdit, playlist_variants};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{self, CARD, Card, Shown};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::weight::{Bar, Scale};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

fn columns(width: f32) -> [Len; 4] {
    let weights = size::VALUE_ROW_NUMBER + size::VALUE_ROW_INLINE;
    let bar = if width >= weights + size::LIST_SIDE_MIN {
        Len::Rest { weight: 0.85, least: 0.0 }
    } else {
        Len::Is(0.0)
    };
    [
        Len::REST,
        bar,
        Len::Part { share: 0.25, least: 0.0, most: size::VALUE_ROW_NUMBER },
        Len::Part { share: 0.25, least: 0.0, most: size::VALUE_ROW_INLINE },
    ]
}

fn heading(ui: &dear_imgui_rs::Ui, area: Area, parts: &[Len; 4]) {
    layout::across(ui, area.size(), parts, space::WORD, |n, cell| {
        let title = match n {
            0 => "Level and game type",
            1 => "Weight",
            2 if parts[1] == Len::Is(0.0) => "Weight",
            3 => "Chance",
            _ => return,
        };
        let text = words::fit(ui, title, cell.width());
        let stick = if n == 3 { Stick::Right } else { Stick::Left };
        cell.stick(stick, [ui.calc_text_size(&text)[0].ceil(), size::field()])
            .draw(ui, |_| field::note(ui, &text));
    });
}

/// The picture of the level with map id `map`.
pub(super) fn shot(cx: &mut Cx<'_, '_>, map: u32) -> Option<Shown> {
    let (key, picture) = own::picture(cx.app, map)?;
    let texture = cx.studio.map_list.picture(cx.gpu, &key, &picture)?;
    Some((texture, [picture.width, picture.height]))
}

/// What an entry plays: the game type's name, and its kind in words.
pub(super) fn plays(app: &App, r: &EditRecord) -> (String, String) {
    match app.hoppers.base().and_then(|base| model::entry_variant(base, r)) {
        Some(v) => (game_name(&v), kind(&variant_label(&v))),
        None => ("A game type that can't be read".to_owned(), String::new()),
    }
}

/// "Slayer, teams" of "Team Slayer - Slayer - teams".
pub(super) fn kind(label: &str) -> String {
    label.split_once(" - ").map_or(String::new(), |(_, kind)| kind.replace(" - ", ", "))
}

/// How often an entry with this chance is drawn.
pub(super) fn chance(c: f64) -> String {
    let words = format!("{:.1}", c * 100.0);
    format!("{}%", words.trim_end_matches(".0"))
}

#[derive(Default)]
pub(super) struct Entries {
    /// The entry picked, by its key: it stays picked when it moves.
    picked: Option<u64>,
    /// The entry with the keyboard's ring, which picks it when it comes.
    ringed: Option<u64>,
    /// Pick the entry at `.1` once there are not `.0` of them.
    next: Option<(usize, usize)>,
    reveal: bool,
    scale: Scale,
}

impl Entries {
    /// The row of the entry picked.
    pub(super) fn on(&self, h: &EditHopper) -> Option<usize> {
        h.records.iter().position(|r| Some(r.key) == self.picked)
    }

    /// Pick entry `to` of `h` once an entry was added or taken out.
    pub(super) fn next(&mut self, h: &EditHopper, to: usize) {
        self.next = Some((h.records.len(), to));
    }

    pub(super) fn fit(&mut self, h: &EditHopper) {
        if let Some((_, to)) = self.next.take_if(|(count, _)| *count != h.records.len()) {
            self.picked = h.records.get(to).map(|r| r.key);
            self.reveal = true;
        }
        if model::is_unused(h) {
            self.picked = None;
        } else if self.on(h).is_none() {
            self.picked = h.records.first().map(|r| r.key);
        }
    }

    pub(super) fn shift(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, by: isize) {
        let Some(entry) = self.on(h) else { return };
        if let Some(to) = entry.checked_add_signed(by).filter(|to| *to < h.records.len()) {
            edit(cx, PlaylistEdit::Move { playlist: h.index, entry, to });
            self.reveal = true;
        }
    }

    pub(super) fn copy(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        let Some(entry) = self.on(h) else { return };
        if h.records.len() >= MAX_RECORDS {
            return cx.app.info(FULL);
        }
        self.next(h, entry + 1);
        edit(cx, PlaylistEdit::Duplicate { playlist: h.index, entry });
    }

    pub(super) fn take_out(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper) {
        let Some(entry) = self.on(h) else { return };
        if h.records.len() <= 1 {
            return cx.app.info(LAST);
        }
        self.next(h, entry.min(h.records.len() - 2));
        edit(cx, PlaylistEdit::Remove { playlist: h.index, entry });
    }

    pub(super) fn jump(&mut self, key: u64) {
        self.picked = Some(key);
        self.reveal = true;
    }

    /// Keep a keyboard edit from affecting a record hidden by the search.
    pub(super) fn filter(&mut self, app: &App, h: &EditHopper, query: &str) {
        if query.trim().is_empty() || model::is_unused(h) {
            return;
        }
        let query = query.trim().to_lowercase();
        let mut shown = h.records.iter().filter(|r| matches(app, r, &query));
        let first = shown.next().map(|r| r.key);
        if self.picked != first && !shown.any(|r| Some(r.key) == self.picked) {
            self.picked = first;
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, writing: &mut Writing, filter: &mut String, add: &mut bool) {
        let ui = cx.ui;
        problems(cx, h);
        if model::is_unused(h) {
            return kinds(cx, h);
        }
        let query = filter.trim().to_lowercase();
        let shown: Vec<usize> = h.records.iter().enumerate()
            .filter_map(|(n, r)| matches(cx.app, r, &query).then_some(n)).collect();
        if shown.is_empty() {
            let empty = query.is_empty();
            let (title, action) = if empty {
                ("Choose the first match", ("Add level", "Choose a level to add to the rotation"))
            } else {
                ("No matching entries", ("Show all entries", "Clear the rotation search"))
            };
            if feedback::empty(ui, "playlist-empty", Icon::Playlist, title, "", Some(action), ui.content_region_avail()) {
                if empty {
                    *add = true;
                } else {
                    filter.clear();
                }
            }
            return;
        }
        let chances = model::chances(h);
        let largest = h.records.iter().map(EditRecord::weight).max().unwrap_or(1);
        self.scale.begin(ui, largest, MAX_WEIGHT);
        let source = format!("playlist-rotation-{}", h.index);
        let step = card::SMALL[1];
        let dropped = layout::column(ui, |column| {
            column.inset(Pad::sides(space::EDGE, 0.0), |column| {
                let parts = columns(column.width());
                column.band(size::row(), |head| heading(ui, head, &parts));
                let dropped = column.band(shown.len() as f32 * step, |list| {
                    let rows = list.rows(&vec![Len::Is(step); shown.len()], 0.0);
                    for (&n, row) in shown.iter().zip(rows) {
                        row.draw(ui, |row| self.row(cx, h, n, chances[n], writing, row, &parts, &source));
                    }
                    let (min, max) = list.corners();
                    drag::land_between(ui, min, max, step, |c| match &c.what {
                        Cargo::Entry { of, .. } if of == &source => Some(Ok("Move here without changing the chance".into())),
                        _ => None,
                    })
                }).flatten();
                column.space(space::EDGE);
                dropped
            })
        });
        if let Some((slot, Carried { what: Cargo::Entry { key, .. }, .. })) = dropped
            && let Ok(key) = key.parse::<u64>()
            && let Some(from) = h.records.iter().position(|r| r.key == key)
            && let Some(to) = drop_at(&shown, from, slot)
        {
            self.jump(key);
            edit(cx, PlaylistEdit::Move { playlist: h.index, entry: from, to });
        }
        drag::scroll_near_edge(ui);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, n: usize, drawn: f64, writing: &mut Writing, area: Area, parts: &[Len; 4], source: &str) {
        let ui = cx.ui;
        let r = &h.records[n];
        let picked = self.picked == Some(r.key);
        let percent = chance(drawn);
        layout::across(ui, area.size(), parts, space::WORD, |column, cell| match column {
            0 => {
                cell.stick(Stick::Centre, [cell.width(), card::CHOICE]).draw(ui, |card| {
                    self.level(cx, h, n, card.width(), &percent, source);
                });
            }
            1 => {
                cell.stick(Stick::Centre, [cell.width(), size::row()]).draw(ui, |bar| {
                    let weight = Bar {
                        id: &format!("playlist-odds-{}", r.key), key: r.key, width: bar.width(),
                        value: r.weight(), limit: MAX_WEIGHT, selected: picked, off: None,
                    };
                    if bar.width() >= space::FIELD && let Some(next) = weight.show(ui, &mut self.scale) {
                        self.picked = Some(r.key);
                        weigh(cx, writing, n, r.key, next as f32);
                    }
                });
            }
            2 => {
                cell.stick(Stick::Centre, [cell.width(), size::field()]).draw(ui, |field| {
                    let mut weight = r.weight() as f32;
                    let tip = Tip::new("Weight", "How often this match is drawn against the others, from 1 to 1,000");
                    if Number::new(&format!("playlist-weight-{}", r.key), tip, field.width()).step(1.0, 0)
                        .ends([1.0, MAX_WEIGHT as f32]).show(ui, &mut weight)
                    {
                        self.picked = Some(r.key);
                        weigh(cx, writing, n, r.key, weight);
                    }
                });
            }
            3 => {
                let words = words::fit(ui, &percent, cell.width());
                cell.stick(Stick::Right, [ui.calc_text_size(&words)[0].ceil(), size::field()])
                    .draw(ui, |_| field::note(ui, &words));
            }
            _ => {}
        });
    }

    fn level(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, n: usize, width: f32, percent: &str, source: &str) {
        let ui = cx.ui;
        let r = &h.records[n];
        let id = format!("playlist-entry-{}", r.key);
        let (game, kind) = plays(cx.app, r);
        let name = level_name(r.id);
        let note = match r.map_variant {
            Some(_) => format!("{kind}, as {}", playlist_variants::label(cx.app.hoppers.map_variants(), r.map_variant)),
            None => kind,
        };
        let picture = shot(cx, r.id);
        let picked = self.picked == Some(r.key);
        let does = format!("{percent} chance in the full playlist. Pick to edit or drag to reorder.");
        let tip = Tip::new(&name, &does).note(&note).picture(picture.map(|p| p.0));
        let card = Card { id: &id, tip, note: &game, picture: picture.map(|p| p.0), icon: Icon::Level, selected: picked, off: None };
        let art_w = size::SCREEN_THUMB[1].min(width * 0.55);
        let on = match picture.filter(|_| art_w >= size::row()) {
            Some(picture) => card.drawn(ui, width, art_w, |[x, y], _| {
                let half_w = art_w * 0.5;
                let half_h = card::SMALL_PICTURE[1] * (art_w / size::SCREEN_THUMB[1]) * 0.5;
                card::cover(ui, picture, [x - half_w, y - half_h], [x + half_w, y + half_h], [0.5; 2]);
            }),
            None => card.choice(ui, width),
        };
        drag::carry(ui, &on, || Carried {
            what: Cargo::Entry { of: source.into(), key: r.key.to_string() },
            name: name.to_string(), icon: Icon::Level, picture: picture.map(|p| p.0), count: 1,
        });
        if picked && std::mem::take(&mut self.reveal) {
            ui.set_scroll_here_y(0.5);
        }
        // The ring picks what it comes to; what is picked by a key while it
        // stays put is left alone.
        if on.clicked || (on.focused && self.ringed != Some(r.key)) {
            self.picked = Some(r.key);
        }
        if on.focused {
            self.ringed = Some(r.key);
            // With Option held the arrows move the entry, not the ring.
            if ui.io().key_alt() {
                on.key(ui, Key::UpArrow);
                on.key(ui, Key::DownArrow);
            }
        } else if self.ringed == Some(r.key) {
            self.ringed = None;
        }
        if let Some(_menu) = menu::context(ui, &id, &on) {
            self.picked = Some(r.key);
            self.menu(cx, h, n);
        }

    }

    fn menu(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, n: usize) {
        let ui = cx.ui;
        let count = h.records.len();
        let full = (count >= MAX_RECORDS).then_some(FULL);
        let last = (count <= 1).then_some(LAST);
        let copy = MenuRow::new("playlist-entry-copy", "Duplicate").icon(Icon::Duplicate).does("The same again after it, to give another game type");
        if copy.key(Bound::Panel("Copy the map after itself")).off(full).show(ui) {
            self.copy(cx, h);
        }
        let up = MenuRow::new("playlist-entry-up", "Move up").does("The order is only for you: it is drawn as often anywhere");
        if up.key(Bound::Panel("Move the map up")).off((n == 0).then_some("It is the first")).show(ui) {
            self.shift(cx, h, -1);
        }
        let down = MenuRow::new("playlist-entry-down", "Move down").does("The order is only for you: it is drawn as often anywhere");
        if down.key(Bound::Panel("Move the map down")).off((n + 1 >= count).then_some("It is the last")).show(ui) {
            self.shift(cx, h, 1);
        }
        menu::rule(ui);
        let out = MenuRow::new("playlist-entry-out", "Take out").icon(Icon::Remove).does("Takes it out of the playlist");
        if out.key(Bound::Panel("Take the map out")).danger().off(last).show(ui) {
            self.take_out(cx, h);
        }
    }
}

/// Give the entry with key `key`, which is at `n`, a weight.
pub(super) fn weigh(cx: &mut Cx<'_, '_>, writing: &mut Writing, n: usize, key: u64, weight: f32) {
    let weight = (weight.round() as u32).clamp(1, MAX_WEIGHT);
    writing.write(cx.app, ("weight", key), |h| {
        if let Some(r) = h.records.get_mut(n) {
            r.dwords[0] = weight;
        }
    });
}

/// What Save and Live would refuse of this playlist.
fn problems(cx: &Cx<'_, '_>, h: &EditHopper) {
    let ui = cx.ui;
    let start = format!("Playlist {}: ", h.index + 1);
    let all: Vec<String> = cx.app.hoppers.errors().iter().filter_map(|e| e.strip_prefix(&start).map(str::to_owned)).collect();
    if all.is_empty() {
        return;
    }
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::ICON), |column| {
            column.gap(space::ICON);
            for why in all {
                column.put(|width| feedback::explain(ui, Level::Warning, &why, width));
            }
        });
    });
}

/// What an unused slot can be made: a card a kind.
fn kinds(cx: &mut Cx<'_, '_>, h: &EditHopper) {
    let ui = cx.ui;
    let playlist = h.index;
    if h.clear {
        words_in(ui, "This playlist is taken off when the file is saved.");
        let back = Button::new("playlist-restore", "Bring it back", "The playlist as it was, its maps too");
        if super::super::parts::button(ui, back.tone(Tone::Primary)) {
            edit(cx, PlaylistEdit::Restore { playlist });
        }
        words_in(ui, "Or choose a replacement below.");
    } else {
        words_in(ui, "Choose a playlist to start with its player limits and first level.");
    }
    let all = defaults::templates();
    layout::column(ui, |column| {
        column.inset(Pad::all(space::WORD), |column| {
            column.put(|width| layout::tiles(ui, width, CARD, space::WORD, all.len(), |n, cell| {
                let t = &all[n];
                let mut made = h.clone();
                model::create_playlist(&mut made, t.playlist_id);
                let size = players::of(&made).map(|p| p.words()).unwrap_or_default();
                let does = format!("{} {}, {size}", t.description, players::sort(&made));
                let picture = made.records.first().and_then(|r| shot(cx, r.id)).map(|p| p.0);
                let id = format!("playlist-kind-{}", t.playlist_id);
                let card = Card { id: &id, tip: Tip::new(t.title, &does), note: &size, picture, icon: Icon::Playlist, selected: false, off: None };
                let hit = if cell.width() >= CARD[0] {
                    cell.stick(Stick::Top, CARD).draw(ui, |_| card.show(ui))
                } else {
                    cell.draw(ui, |cell| card.choice(ui, cell.width()))
                };
                if hit.is_some_and(|on| on.clicked) {
                    edit(cx, PlaylistEdit::Kind { playlist, template: t.playlist_id });
                }
            }));
        });
    });
}

fn matches(app: &App, r: &EditRecord, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let (game, kind) = plays(app, r);
    let text = format!("{} {game} {kind}", level_name(r.id)).to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}

/// Translate gaps in the filtered list back to the full record order.
/// Dropping beside the same visible row never hops over hidden neighbours.
fn drop_at(shown: &[usize], from: usize, slot: usize) -> Option<usize> {
    let at = shown.iter().position(|&n| n == from)?;
    if slot == at || slot == at + 1 {
        return None;
    }
    if slot < at {
        shown.get(slot).copied()
    } else {
        shown.get(slot - 1).copied()
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::*;

    #[test]
    fn reordering_a_filtered_rotation_leaves_hidden_neighbours_alone_on_a_no_op() {
        let shown = [1, 4, 7];
        assert_eq!(drop_at(&shown, 4, 0), Some(1));
        assert_eq!(drop_at(&shown, 4, 1), None);
        assert_eq!(drop_at(&shown, 4, 2), None);
        assert_eq!(drop_at(&shown, 4, 3), Some(7));
    }
}
