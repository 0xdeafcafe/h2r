//! What a playlist plays, as pictures: a row a map, with its game type, how
//! often it is drawn, and in the menu what can be done to it. A slot with
//! no playlist shows the kinds one can be made of.

use dear_imgui_rs::{Key, TextureId};
use hopper_edit::choices::variant_label;
use hopper_edit::map_variants::level_name;
use hopper_edit::model::{self, EditHopper, EditRecord, MAX_WEIGHT};
use hopper_edit::players;
use live_proto::hopper::{MAX_RECORDS, defaults};

use super::{FULL, GAP, LAST, Writing, edit};
use crate::app::playlist_live::game_name;
use crate::app::{App, PlaylistEdit, playlist_variants};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{CARD, Card, PICTURE_ROW};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

const WEIGHT_W: f32 = 96.0;
/// The weight and the chance at a row's right.
const RIGHT: f32 = WEIGHT_W + 72.0;

/// The picture of the level with map id `map`.
pub(super) fn picture(cx: &mut Cx<'_, '_>, map: u32) -> Option<TextureId> {
    let file = defaults::map_file(map)?;
    let picture = cx.app.halo2_card(file)?.picture.clone()?;
    cx.studio.map_list.picture(cx.gpu, &format!("playlist:{file}"), &picture)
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
    format!("{:.1}%", c * 100.0)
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
        if model::is_unused(h) || self.on(h).is_none() {
            self.picked = None;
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

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, writing: &mut Writing) {
        let ui = cx.ui;
        problems(cx, h);
        if model::is_unused(h) {
            return kinds(cx, h);
        }
        words_in(ui, "The game draws one of these for every match, the ones with more weight more often. Players don't vote.");
        let chances = model::chances(h);
        for (n, r) in h.records.iter().enumerate() {
            self.row(cx, h, n, r, chances[n], writing);
        }
    }

    fn row(&mut self, cx: &mut Cx<'_, '_>, h: &EditHopper, n: usize, r: &EditRecord, drawn: f64, writing: &mut Writing) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        let id = format!("playlist-entry-{}", r.key);
        let (game, kind) = plays(cx.app, r);
        let name = format!("{game} on {}", level_name(r.id));
        let note = match r.map_variant {
            Some(_) => format!("{kind}, as {}", playlist_variants::label(cx.app.hoppers.map_variants(), r.map_variant)),
            None => kind,
        };
        let picture = picture(cx, r.id);
        let picked = self.picked == Some(r.key);
        let does = format!("Drawn for {} of the matches. Pick it to change it", chance(drawn));
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let tip = Tip::new(&name, &does).note(&note);
        let card = Card { id: &id, tip, note: &note, picture, icon: Icon::Level, selected: picked, off: None };
        let on = card.row(ui, (w - RIGHT).max(PICTURE_ROW));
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

        let right = x + space::EDGE + w - RIGHT + space::WORD;
        ui.set_cursor_screen_pos([right, mid(y, PICTURE_ROW, size::FIELD)]);
        let mut weight = r.weight() as f32;
        let tip = Tip::new("Weight", "How often it is drawn against the others, 1 to 1,000");
        if Number::new(&format!("playlist-weight-{}", r.key), tip, WEIGHT_W).step(1.0, 0).ends([1.0, MAX_WEIGHT as f32]).show(ui, &mut weight) {
            weigh(cx, writing, n, r.key, weight);
        }
        ui.set_cursor_screen_pos([right + WEIGHT_W + space::WORD, mid(y, PICTURE_ROW, size::FIELD)]);
        field::note(ui, &chance(drawn));
        end_at(ui, [x, y + PICTURE_ROW + 2.0]);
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
        words_in(ui, "Or make another in its place:");
    } else {
        words_in(ui, "There is no playlist here. Make one: it starts with that kind's sizes and one map.");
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
