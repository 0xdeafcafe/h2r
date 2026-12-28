//! What the package changes, as cards: one for each thing, with its picture,
//! under the sort of thing it is. Before and after of the one in front stand
//! in a pane of their own ([`super::compare`]).

use std::collections::{BTreeSet, HashSet};

use dear_imgui_rs::{Key as K, MouseButton, Ui};

use super::command::{self, Ask, Picked};
use super::parts::{Pack, Ring, Sight};
use super::rows;
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::Held;
use crate::app::past::{Hold, Kind};
use crate::ui::kit::card::Shot;
use crate::ui::kit::{form, tabs};
use crate::ui::kit::field::Combo;
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{Touch, end_at, scroll};
use crate::ui::map_list::MapListUi;
use crate::ui::screens::history::{icon, upload};
use crate::ui::screens::package::kinds;
use crate::ui::shell::Cx;

/// A card, and the room between two of them.
const CARD: f32 = 136.0;
const GAP: f32 = space::WORD;
/// Before the key of an uploaded picture.
const FACES: &str = "changes-face/";

/// The sorts of things, what is seen of a level first.
const KINDS: [Kind; 11] = [
    Kind::Level, Kind::Sky, Kind::Object, Kind::Model, Kind::Texture, Kind::Menu, Kind::Sound, Kind::Script, Kind::Words, Kind::Values, Kind::Package,
];

/// What the groups were made of: the things, the search, and how many
/// changes wait for a reload.
type Of = (String, u64, String, usize);

#[derive(Default)]
pub(super) struct Cards {
    of: Option<Of>,
    /// The things that show, by their place in the package.
    groups: Vec<(Kind, Vec<usize>)>,
    shut: HashSet<Kind>,
    /// The package document has one continuous shelf, filtered by kind.
    shelf: bool,
    kind: Option<Kind>,
    unsaved_shut: bool,
    ring: Ring,
    across: usize,
    /// The one in front is to be brought in sight.
    go: bool,
    /// The things whose cards were in sight last frame.
    seen: Vec<String>,
}

/// What a group is called.
fn heading(kind: Kind) -> &'static str {
    match kind {
        Kind::Package => "Other files",
        kind => kind.words(),
    }
}

/// How the changes of a thing stand, for the corner of its card; nothing
/// where the game gets them all.
fn tag(held: &Held, hold: &Hold, waits: impl Fn(&RowKey) -> bool) -> String {
    let saved: Vec<_> = hold.keys.iter().filter_map(|k| held.saved(k)).map(|(_, s)| s).collect();
    let off = saved.iter().filter(|s| !s.row.on).count();
    if off > 0 {
        return if off == saved.len() { rows::OFF.into() } else { "Partly off".into() };
    }
    let mut states = saved.iter().map(|s| rows::state(s, waits(&s.key())));
    states.find(|words| words != rows::ON).unwrap_or_default()
}

/// What stands under a thing's name.
fn note(held: &Held, hold: &Hold) -> String {
    match &hold.item {
        None => hold.thing.note.clone(),
        Some(kind) => {
            let (words, _) = kinds::words_of(kind);
            let maps = hold.keys.first().and_then(|k| held.item(k)).map_or("", |i| i.maps.as_str());
            if maps.is_empty() || maps == "all" { words.to_owned() } else { format!("{words}, {maps}") }
        }
    }
}

/// The things `find` leaves, by their sort. A thing whose own name has the
/// words stays whatever its values say.
fn groups(things: &[std::sync::Arc<Hold>], held: &Held, find: &str) -> Vec<(Kind, Vec<usize>)> {
    let needle = find.trim().to_lowercase();
    let there: BTreeSet<RowKey> = held.found(find).keys().into_iter().collect();
    let has = |h: &Hold| {
        needle.is_empty()
            || h.thing.name.to_lowercase().contains(&needle)
            || heading(h.thing.kind).to_lowercase().contains(&needle)
            || h.keys.iter().any(|k| there.contains(k))
    };
    let of = |kind: Kind| (0..things.len()).filter(|n| things[*n].thing.kind == kind && has(&things[*n])).collect::<Vec<_>>();
    KINDS.into_iter().map(|kind| (kind, of(kind))).filter(|(_, all)| !all.is_empty()).collect()
}

impl Cards {
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>, shelf: bool) {
        self.shelf = shelf;
        cx.app.holds_follow();
        let front = cx.app.changes_front().map(|n| cx.app.past.holds.things()[n].thing.id.clone());
        let seen = std::mem::take(&mut self.seen);
        cx.app.holds_look(front.as_deref(), &seen);
        let held = cx.app.changes_held();
        let of = (cx.app.changes_package(), cx.app.past.holds.rev(), cx.app.changes_page.find.clone(), cx.app.patch_state.waiting.len());
        if self.of.as_ref() == Some(&of) {
            return;
        }
        self.groups = groups(cx.app.past.holds.things(), &held, &of.2);
        if self.of.as_ref().is_none_or(|old| old.0 != of.0) || !self.groups.iter().any(|(k, _)| Some(*k) == self.kind) {
            self.kind = None;
        }
        self.of = Some(of);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub(super) fn kind(&self) -> Option<Kind> {
        self.kind
    }

    fn filter(&mut self, n: usize) {
        self.kind = n.checked_sub(1).and_then(|i| self.groups.get(i)).map(|(k, _)| *k);
        self.go();
    }

    fn active(&self) -> usize {
        self.groups.iter().position(|(k, _)| self.kind == Some(*k)).map_or(0, |i| i + 1)
    }

    pub(super) fn next(&mut self) {
        self.filter((self.active() + 1) % (self.groups.len() + 1));
    }

    pub(super) fn filters(&mut self, ui: &Ui, width: f32) {
        let mut labels = vec![format!("All  {}", self.count())];
        labels.extend(self.groups.iter().map(|(kind, all)| format!("{}  {}", heading(*kind), all.len())));
        let words: Vec<_> = labels.iter().map(|s| (s.as_str(), "Show only these changes. G cycles through the kinds")).collect();
        let on = self.active();
        let hit = if tabs::switch_width(ui, &words) <= width {
            tabs::switch(ui, "changes-kind", &words, on)
        } else {
            let tip = Tip::new("Kind", "Choose which changes appear below. G cycles through the kinds");
            let options: Vec<_> = labels.iter().map(String::as_str).collect();
            Combo::new("changes-kind", tip, &labels[on], width.min(200.0)).bar().choose(ui, &options, on)
        };
        if let Some(n) = hit {
            self.filter(n);
        }
    }

    /// The things of the groups that are open, in their order.
    fn open(&self) -> Vec<usize> {
        self.groups.iter().filter(|(kind, _)| self.kind.is_none_or(|k| k == *kind) && !self.shut.contains(kind)).flat_map(|(_, all)| all.iter().copied()).collect()
    }

    pub(super) fn count(&self) -> usize {
        self.groups.iter().map(|(_, all)| all.len()).sum()
    }

    /// The changes of the cards that show, each once.
    pub(super) fn keys(&self, app: &App) -> Vec<RowKey> {
        let mut seen = BTreeSet::new();
        let things = app.past.holds.things();
        let all = self.open().into_iter().filter_map(|n| things.get(n)).flat_map(|h| &h.keys);
        all.filter(|k| seen.insert(*k)).cloned().collect()
    }

    /// Bring the one in front in sight, its group open for it.
    pub(super) fn go(&mut self) {
        self.go = true;
    }

    /// The arrows go from card to card, and from row to row of them.
    pub(super) fn step(&mut self, ui: &Ui, app: &mut App) {
        let by = |on: K, back: K| isize::from(ui.is_key_pressed(on)) - isize::from(ui.is_key_pressed(back));
        let (down, along) = (by(K::DownArrow, K::UpArrow), by(K::RightArrow, K::LeftArrow));
        let front = app.changes_front();
        let to = match (down, along) {
            (0, 0) => return,
            (0, _) => super::parts::beside(&self.open(), front.as_ref(), along).copied(),
            _ => self.under(front, down),
        };
        let Some(to) = to else { return };
        self.pick(app, to, ui.io().key_shift(), false);
        self.go();
    }

    /// The card `down` rows from that of `front`, as near under it as there
    /// is one. A group begins a row of its own.
    fn under(&self, front: Option<usize>, down: isize) -> Option<usize> {
        if self.shelf {
            let open = self.open();
            let Some(i) = front.and_then(|n| open.iter().position(|v| *v == n)) else { return open.first().copied() };
            let stride = if open.len() <= self.across { 1 } else { self.across.max(1) };
            return open.get(i.saturating_add_signed(down * stride as isize).min(open.len() - 1)).copied();
        }
        let open = self.groups.iter().filter(|(kind, _)| !self.shut.contains(kind));
        let rows: Vec<&[usize]> = open.flat_map(|(_, all)| all.chunks(self.across.max(1))).collect();
        let at = front.and_then(|n| rows.iter().enumerate().find_map(|(row, cards)| Some((row, cards.iter().position(|c| *c == n)?))));
        let Some((row, along)) = at else { return rows.first()?.first().copied() };
        let cards = rows[row.saturating_add_signed(down).min(rows.len() - 1)];
        cards.get(along.min(cards.len() - 1)).copied()
    }

    /// Pick the changes of thing `n`: alone, up to it, or as well.
    fn pick(&self, app: &mut App, n: usize, to: bool, also: bool) {
        let Some(hold) = app.past.holds.things().get(n).cloned() else { return };
        let all = self.keys(app);
        let page = &mut app.changes_page;
        page.thing = Some(hold.thing.id.clone());
        match hold.keys.last() {
            Some(last) if to => page.pick_to(last.clone(), &all),
            _ if also => page.pick_set_also(&hold.keys),
            _ => page.pick_set(&hold.keys),
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut MapListUi, pack: &Pack, room: [f32; 2]) -> Option<Ask> {
        let ui = cx.ui;
        let unsaved = if pack.working { cx.app.unsaved_rows() } else { Vec::new() };
        if self.groups.is_empty() && unsaved.is_empty() {
            return rows::nothing(cx, pack, room);
        }
        let front = cx.app.changes_front();
        if self.go
            && let Some((kind, _)) = self.groups.iter().find(|(_, all)| front.is_some_and(|n| all.contains(&n)))
        {
            self.shut.remove(kind);
        }
        let held = cx.app.changes_held();
        let groups = if self.shelf { Vec::new() } else { self.groups.clone() };
        let mut ask = None;
        scroll(ui, "##changes-cards", room, || {
            ask = rows::unsaved_band(ui, &unsaved, &mut self.unsaved_shut);
            let sight = Sight::of(ui);
            if self.shelf {
                ask = self.grid(cx, pictures, &held, &self.open(), front, sight).or(ask.take());
            }
            for (kind, all) in &groups {
                let mut open = !self.shut.contains(kind);
                if form::band(ui, &format!("changes-kind-{}", heading(*kind)), heading(*kind), &all.len().to_string(), &mut open) {
                    if open { self.shut.remove(kind) } else { self.shut.insert(*kind) };
                }
                if open {
                    ask = self.grid(cx, pictures, &held, all, front, sight).or(ask.take());
                }
            }
        });
        self.go = false;
        ask
    }

    fn grid(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut MapListUi, held: &Held, all: &[usize], front: Option<usize>, sight: Sight) -> Option<Ask> {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let tall = Shot::pick_height(CARD);
        self.across = (((ui.content_region_avail()[0] - GAP) / (CARD + GAP)) as usize).max(1);
        let mut ask = None;
        for (at, n) in all.iter().enumerate() {
            let cell = [(at % self.across) as f32, (at / self.across) as f32];
            ui.set_cursor_screen_pos([x + GAP + cell[0] * (CARD + GAP), y + GAP + cell[1] * (tall + GAP)]);
            if self.go && front == Some(*n) {
                sight.bring(ui, tall);
            }
            // The next ones each way are drawn too, for the keyboard.
            if sight.has(ui, tall) {
                ask = self.card(cx, pictures, held, *n).or(ask);
            }
        }
        end_at(ui, [x, y + GAP + all.len().div_ceil(self.across) as f32 * (tall + GAP)]);
        ask
    }

    fn card(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut MapListUi, held: &Held, n: usize) -> Option<Ask> {
        let ui = cx.ui;
        let hold = cx.app.past.holds.things().get(n)?.clone();
        let thing = &hold.thing;
        self.seen.push(thing.id.clone());
        let picture = cx.app.past.holds.face(&thing.id).cloned().and_then(|art| upload(pictures, cx.gpu, &format!("{FACES}{}", thing.id), &art));
        let pkg = cx.app.changes_package();
        let tag = tag(held, &hold, |key| cx.app.changes_waits(&pkg, key));
        let note = note(held, &hold);
        let own = thing.id.strip_prefix("item:").unwrap_or(&thing.id);
        let tip = Tip::new(&thing.name, "Shows before and after. Double-click to edit. Drag to a package to move it").note(own);
        let icon = hold.item.as_deref().map_or_else(|| icon(thing.kind), |kind| kinds::words_of(kind).1);
        let picked = hold.keys.iter().any(|k| cx.app.changes_page.is_picked(k));
        let id = format!("changes-card-{n}");
        let on = Shot { id: &id, tip, note: &note, picture, icon, off: None }.pick(ui, CARD, picked, &tag);
        if command::carry_rows(cx, &on, &hold.keys, &thing.name, icon, picture.map(|(texture, _)| texture)) {
            return None;
        }
        self.act(cx, &on, &id, n, picked)
    }

    /// What a press, a menu or a key on card `id`, of thing `n`, asks.
    fn act(&mut self, cx: &mut Cx<'_, '_>, on: &Touch, id: &str, n: usize, picked: bool) -> Option<Ask> {
        let ui = cx.ui;
        let io = ui.io();
        if self.ring.came(on, id) {
            self.pick(cx.app, n, io.key_shift(), on.clicked && (io.key_super() || io.key_ctrl()));
        }
        if on.asks_menu(ui) && !picked {
            self.pick(cx.app, n, false, false);
        }
        let mut ask = None;
        if let Some(_menu) = menu::context(ui, id, on) {
            ask = command::menu(cx);
        }
        if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) || on.key(ui, K::Enter) {
            ask = cx.app.changes_page.lead().cloned().map(Ask::Open);
        }
        if on.key(ui, K::Delete) {
            ask = Some(Ask::TakeOut(Picked::of(cx).keys));
        }
        ask
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::app::changes_rows::ItemRow;
    use crate::app::past::Thing;

    fn hold(name: &str, kind: Kind, key: &str) -> Arc<Hold> {
        Arc::new(Hold { thing: Thing { id: name.into(), name: name.into(), kind, ..Thing::default() }, keys: vec![RowKey::Item(key.into())], item: Some("rules".into()) })
    }

    #[test]
    fn things_stand_by_their_sort_and_a_search_reads_their_names_and_their_sort() {
        let things = [hold("Slayer pro", Kind::Script, "a"), hold("Coast", Kind::Level, "b"), hold("Icon", Kind::Texture, "c"), hold("Night", Kind::Level, "d")];
        let item = |key: &str, name: &str| ItemRow { key: RowKey::Item(key.into()), kind: "rules".into(), name: name.into(), maps: "lockout".into() };
        let held = Held { items: vec![item("a", "slayer"), item("b", "coast"), item("c", "icon"), item("d", "night")], ..Held::default() };
        let shown = |find: &str| groups(&things, &held, find);
        assert_eq!(shown(""), [(Kind::Level, vec![1, 3]), (Kind::Texture, vec![2]), (Kind::Script, vec![0])]);
        assert_eq!(shown("PRO"), [(Kind::Script, vec![0])]);
        assert_eq!(shown("textures"), [(Kind::Texture, vec![2])]);
        assert!(shown("banshee").is_empty());
        let mut cards = Cards { groups: shown(""), ..Cards::default() };
        assert_eq!((cards.count(), cards.open()), (4, vec![1, 3, 2, 0]));
        cards.across = 5;
        assert_eq!((cards.under(Some(3), 1), cards.under(Some(2), -1), cards.under(None, 1)), (Some(2), Some(1), Some(1)), "a row at a time");
        assert_eq!((cards.under(Some(0), 1), cards.under(Some(2), 1)), (Some(0), Some(0)));
        cards.shut.insert(Kind::Level);
        assert_eq!((cards.count(), cards.open()), (4, vec![2, 0]), "the arrows pass what is folded");
        assert_eq!(note(&held, &things[0]), "Game type script, lockout");
    }

    #[test]
    fn every_sort_of_thing_has_its_group() {
        for kind in Kind::ALL {
            assert_eq!(KINDS.iter().filter(|k| **k == kind).count(), 1, "{kind:?}");
        }
    }
}
