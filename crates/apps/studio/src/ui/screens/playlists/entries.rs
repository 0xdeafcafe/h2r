//! What a playlist plays, as pictures: a row a map, with its game type, how
//! often it is drawn, and in the menu what can be done to it. A slot with
//! no playlist shows the kinds one can be made of.

use dear_imgui_rs::Key;
use hopper_edit::choices::variant_label;
use hopper_edit::map_variants::level_name;
use hopper_edit::model::{self, EditHopper, EditRecord, MAX_WEIGHT};
use hopper_edit::players;
use live_proto::hopper::{MAX_RECORDS, defaults};

use super::{FULL, GAP, LAST, Writing, edit, own};
use crate::app::playlist_edit::game_name;
use crate::app::{App, PlaylistEdit, playlist_variants};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{self, CARD, Card, Shown};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::weight::{Bar, Scale};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

const WEIGHT_W: f32 = 80.0;
const CHANCE_W: f32 = 56.0;
const ROTATION_ROW: f32 = 80.0;
const ROTATION_PICTURE: [f32; 2] = [140.0, 64.0];

struct Columns {
    name: f32,
    bar: f32,
    number: f32,
    end: f32,
}

impl Columns {
    fn new(x: f32, width: f32) -> Self {
        let end = x + width;
        let number = end - CHANCE_W - WEIGHT_W - space::WORD;
        let available = (number - x - space::WORD).max(0.0);
        let bar = if available > 170.0 { (available * 0.46).floor() } else { 0.0 };
        Self { name: (available - bar - space::WORD).max(1.0), bar, number, end }
    }

    fn header(&self, ui: &dear_imgui_rs::Ui) {
        let [x, y] = ui.cursor_screen_pos();
        if self.name > 130.0 {
            field::note(ui, "Level and game type");
        } else if self.name > 50.0 {
            field::note(ui, "Level");
        }
        ui.set_cursor_screen_pos([self.number - self.bar, y]);
        field::note(ui, "Weight");
        ui.set_cursor_screen_pos([self.end - CHANCE_W, y]);
        field::note(ui, "Chance");
        end_at(ui, [x, y + size::row()]);
    }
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
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        let left = x + space::EDGE;
        let columns = Columns::new(left, width);
        ui.set_cursor_screen_pos([left, y]);
        columns.header(ui);
        let step = ROTATION_ROW;
        let top = ui.cursor_screen_pos()[1];
        let source = format!("playlist-rotation-{}", h.index);
        for (i, &n) in shown.iter().enumerate() {
            ui.set_cursor_screen_pos([left, top + i as f32 * step]);
            self.row(cx, h, n, chances[n], writing, &columns, &source);
        }
        let foot = top + shown.len() as f32 * step;
        let dropped = drag::land_between(ui, [left, top], [left + width, foot], step, |c| match &c.what {
            Cargo::Entry { of, .. } if of == &source => Some(Ok("Move here without changing the chance".into())),
            _ => None,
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
        end_at(ui, [x, foot + space::EDGE]);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, n: usize, drawn: f64, writing: &mut Writing, c: &Columns, source: &str) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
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
        let percent = chance(drawn);
        let does = format!("{percent} chance in the full playlist. Pick to edit or drag to reorder.");
        let tip = Tip::new(&name, &does).note(&note).picture(picture.map(|p| p.0));
        let card = Card { id: &id, tip, note: &game, picture: picture.map(|p| p.0), icon: Icon::Level, selected: picked, off: None };
        ui.set_cursor_screen_pos([x, mid(y, ROTATION_ROW, card::CHOICE)]);
        let art_w = ROTATION_PICTURE[0].min(c.name * 0.55);
        let on = match picture.filter(|_| art_w >= size::row()) {
            Some(picture) => card.drawn(ui, c.name, art_w, |[x, y], _| {
                let half_w = art_w * 0.5;
                let half_h = ROTATION_PICTURE[1] * half_w / ROTATION_PICTURE[0];
                card::cover(ui, picture, [x - half_w, y - half_h], [x + half_w, y + half_h], [0.5; 2]);
            }),
            None => card.choice(ui, c.name),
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

        if c.bar > 0.0 {
            ui.set_cursor_screen_pos([x + c.name + space::WORD, mid(y, ROTATION_ROW, size::row())]);
            let bar = Bar {
                id: &format!("playlist-odds-{}", r.key), key: r.key, width: c.bar,
                value: r.weight(), limit: MAX_WEIGHT, selected: picked, off: None,
            };
            if let Some(next) = bar.show(ui, &mut self.scale) {
                self.picked = Some(r.key);
                weigh(cx, writing, n, r.key, next as f32);
            }
        }
        ui.set_cursor_screen_pos([c.number, mid(y, ROTATION_ROW, size::field())]);
        let mut weight = r.weight() as f32;
        let tip = Tip::new("Weight", "How often this match is drawn against the others, from 1 to 1,000");
        if Number::new(&format!("playlist-weight-{}", r.key), tip, WEIGHT_W).step(1.0, 0).ends([1.0, MAX_WEIGHT as f32]).show(ui, &mut weight) {
            self.picked = Some(r.key);
            weigh(cx, writing, n, r.key, weight);
        }
        ui.set_cursor_screen_pos([c.end - ui.calc_text_size(&percent)[0].ceil(), mid(y, ROTATION_ROW, size::field())]);
        field::note(ui, &percent);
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
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let mut at = y + space::EDGE;
    for why in all {
        ui.set_cursor_screen_pos([x + space::EDGE, at]);
        feedback::explain(ui, Level::Warning, &why, w);
        at = ui.cursor_screen_pos()[1] + space::ICON;
    }
    end_at(ui, [x, at]);
}

/// What an unused slot can be made: a card a kind.
fn kinds(cx: &mut Cx<'_, '_>, h: &EditHopper) {
    let ui = cx.ui;
    let playlist = h.index;
    if h.clear {
        words_in(ui, "This playlist is taken off when the file is saved.");
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let back = Button::new("playlist-restore", "Bring it back", "The playlist as it was, its maps too");
        if back.tone(Tone::Primary).show(ui) {
            edit(cx, PlaylistEdit::Restore { playlist });
        }
        end_at(ui, [x, y + size::BUTTON + space::WORD]);
        words_in(ui, "Or choose a replacement below.");
    } else {
        words_in(ui, "Choose a playlist to start with its player limits and first level.");
    }
    let [x, y] = ui.cursor_screen_pos();
    let across = (((ui.content_region_avail()[0] - GAP) / (CARD[0] + GAP)) as usize).max(1);
    let all = defaults::templates();
    for (n, t) in all.iter().enumerate() {
        let mut made = h.clone();
        model::create_playlist(&mut made, t.playlist_id);
        let size = players::of(&made).map(|p| p.words()).unwrap_or_default();
        let does = format!("{} {}, {size}", t.description, players::sort(&made));
        let cell = [(n % across) as f32, (n / across) as f32];
        ui.set_cursor_screen_pos([x + GAP + cell[0] * (CARD[0] + GAP), y + GAP + cell[1] * (CARD[1] + GAP)]);
        let picture = made.records.first().and_then(|r| picture(cx, r.id));
        let id = format!("playlist-kind-{}", t.playlist_id);
        let card = Card { id: &id, tip: Tip::new(t.title, &does), note: &size, picture, icon: Icon::Playlist, selected: false, off: None };
        if card.show(ui).clicked {
            edit(cx, PlaylistEdit::Kind { playlist, template: t.playlist_id });
        }
    }
    end_at(ui, [x, y + GAP + all.len().div_ceil(across) as f32 * (CARD[1] + GAP)]);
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
