//! The tags of the map in front that can be written, by kind. A press picks
//! one or lets it go; with Shift, all from the last one pressed.

use std::collections::{BTreeSet, HashMap, HashSet};

use map::TagId;

use crate::app::App;
use crate::app::extract::{Item, Kind, filter};
use crate::ui::kit::bar;
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Combo, search, seeking};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::selection::{self, Drag, Sweep};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::screens::changes::parts::Sight;
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;

const KIND_W: f32 = 112.0;
const FIND: &str = "Find a tag or a folder";

pub(super) fn icon(kind: Kind) -> Icon {
    match kind {
        Kind::Sound => Icon::Sound,
        Kind::Model => Icon::Crate,
        Kind::Bitmap => Icon::Picture,
        Kind::Structure => Icon::Mesh,
        Kind::Strings => Icon::Text,
        Kind::Scenario => Icon::Level,
    }
}

/// The folder of a tag's path.
fn folder(name: &str) -> &str {
    name.rsplit_once('\\').map_or("", |(folder, _)| folder)
}

/// What the list was made from: the map, its tags' revision and how many
/// they are.
#[derive(Debug, PartialEq)]
struct Of {
    map: Option<String>,
    rev: u64,
    count: usize,
}

#[derive(Default)]
pub(super) struct List {
    of: Option<Of>,
    all: Vec<Item>,
    /// Where each tag is in `all`.
    at: HashMap<TagId, usize>,
    /// What `shown` was made with.
    words: String,
    kinds: Vec<Kind>,
    shown: Vec<Item>,
    folded: Vec<Kind>,
    /// The tag pressed last: where Shift starts.
    last: Option<TagId>,
    sweep: Option<Drag<BTreeSet<TagId>>>,
}

/// What a press or a menu asks of the picks.
enum Pick {
    One(TagId),
    To(TagId),
    Kind(Kind),
    Drop(Kind),
}

impl List {
    /// The tags of the map in front, read again when it changed.
    pub(super) fn read(&mut self, app: &mut App) {
        let tags = app.shown_tags();
        let (rev, count) = (tags.rev(), tags.tags().len());
        let map = app.shown_map_name();
        let same = self.of.as_ref().is_some_and(|of| of.map.as_deref() == map && (of.rev, of.count) == (rev, count));
        if !same {
            let now = Of { map: map.map(str::to_owned), rev, count };
            self.all = app.extract_candidates();
            self.at = self.all.iter().enumerate().map(|(n, i)| (i.tag, n)).collect();
            // A tag's number is another tag's in another map.
            if self.of.as_ref().is_some_and(|was| was.map != now.map) {
                app.extract.picked.clear();
            }
            app.extract.picked.retain(|t| self.at.contains_key(t));
            self.of = Some(now);
        }
        let now = &app.extract;
        if !same || self.words != now.query || self.kinds != now.kinds {
            self.sweep = None;
            self.words.clone_from(&now.query);
            self.kinds.clone_from(&now.kinds);
            self.shown = filter(self.all.clone(), &self.words, &self.kinds);
        }
    }

    pub(super) fn all(&self) -> &[Item] {
        &self.all
    }

    pub(super) fn shown(&self) -> &[Item] {
        &self.shown
    }

    pub(super) fn get(&self, tag: TagId) -> Option<&Item> {
        self.at.get(&tag).map(|n| &self.all[*n])
    }

    /// How many tags of each kind are picked, in the order of [`Kind::ALL`].
    pub(super) fn picked(&self, app: &App) -> [usize; Kind::ALL.len()] {
        let mut out = [0; Kind::ALL.len()];
        for item in app.extract.picked.iter().filter_map(|t| self.get(*t)) {
            out[item.kind as usize] += 1;
        }
        out
    }

    pub(super) fn pick_shown(&self, app: &mut App) {
        pick(app, self.shown.iter().map(|i| i.tag));
    }

    /// The tags in the order they are listed, without those folded away.
    fn listed(&self) -> Vec<TagId> {
        Kind::ALL
            .into_iter()
            .filter(|k| !self.folded.contains(k))
            .flat_map(|k| self.shown.iter().filter(move |i| i.kind == k).map(|i| i.tag))
            .collect()
    }

    fn take(&mut self, app: &mut App, what: Pick) {
        let shown = &self.shown;
        let of = |kind: Kind| shown.iter().filter(move |i| i.kind == kind).map(|i| i.tag);
        match what {
            Pick::One(tag) => {
                let picked = &mut app.extract.picked;
                match picked.iter().position(|t| *t == tag) {
                    Some(n) => {
                        picked.remove(n);
                    }
                    None => picked.push(tag),
                }
                self.last = Some(tag);
            }
            Pick::To(tag) => {
                let all = self.listed();
                let place = |t: Option<TagId>| t.and_then(|t| all.iter().position(|x| *x == t));
                if let Some(to) = place(Some(tag)) {
                    let from = place(self.last).unwrap_or(to);
                    pick(app, all[from.min(to)..=from.max(to)].iter().copied());
                }
                self.last = Some(tag);
            }
            Pick::Kind(kind) => pick(app, of(kind)),
            Pick::Drop(kind) => {
                let gone: HashSet<TagId> = of(kind).collect();
                app.extract.picked.retain(|t| !gone.contains(t));
            }
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, find: bool, view: super::View) {
        let ui = cx.ui;
        let [w, h] = cx.room;
        bar::pane_tools(ui, w, KIND_W, |end| match end {
            bar::End::Left => bar::centred(ui, size::SEARCH, || {
                let tip = Tip::new(FIND, "By words of its path, so a folder is its words: weapons rifle")
                    .key(Bound::Own("F"));
                let room = (w - KIND_W - 2.0 * space::ICON - space::WORD).max(40.0);
                let mut draw = || {
                    search(ui, "extract-find", tip, FIND, &mut cx.app.extract.query, room);
                };
                if find {
                    seeking(draw);
                } else {
                    draw();
                }
            }),
            bar::End::Right => {
                let words: Vec<&str> = std::iter::once("Every kind").chain(Kind::ALL.map(Kind::label)).collect();
                let kinds = &mut cx.app.extract.kinds;
                let on = match kinds.as_slice() {
                    [k] => *k as usize + 1,
                    _ => 0,
                };
                let tip = Tip::new("Kind", "Lists one kind alone").key(Bound::Own("K"));
                if let Some(n) = Combo::new("extract-kind", tip, words[on], KIND_W).bar().choose(ui, &words, on) {
                    *kinds = n.checked_sub(1).map(|n| Kind::ALL[n]).into_iter().collect();
                }
            }
        });
        let room = [w, (h - size::PANE_TOOLS).max(1.0)];
        if self.all.is_empty() {
            // Picked already gives the reason and the Choose a level action.
            if view == super::View::Written {
                let hint = "Choose a level in Picked to see its tags.";
                feedback::empty(ui, "extract-empty", Icon::Package, "No tags to list", hint, None, room);
            }
            return;
        }
        if self.shown.is_empty() {
            let act = Some(("Show them all", "Empties the search and lists every kind"));
            let hint = "Its words are looked for in the tags' paths";
            if feedback::empty(ui, "extract-none", Icon::Search, "No tag by that name", hint, act, room) {
                cx.app.extract.query.clear();
                cx.app.extract.kinds.clear();
            }
            return;
        }
        let counts = self.picked(cx.app);
        let mut take = None;
        let mut boxed = None;
        scroll(ui, "##extract-tags", room, || {
            let sight = Sight::of(ui);
            let origin = ui.cursor_screen_pos();
            let view = selection::window(ui);
            let sweep = selection::sweep(ui, &mut self.sweep, origin, view);
            let square = match &sweep {
                Some(Sweep::Box(square)) => Some(square),
                _ => None,
            };
            let mut inside = Vec::new();
            for kind in Kind::ALL {
                let of = self.shown.iter().filter(|i| i.kind == kind);
                let count = of.clone().count();
                if count == 0 {
                    continue;
                }
                let note = match counts[kind as usize] {
                    0 => count.to_string(),
                    n => format!("{n} picked, {count}"),
                };
                let mut open = !self.folded.contains(&kind);
                if band(ui, &format!("extract-kind-{}", kind.id()), kind.label(), &note, &mut open) {
                    match open {
                        true => self.folded.retain(|k| *k != kind),
                        false => self.folded.push(kind),
                    }
                }
                if !open {
                    continue;
                }
                for item in of {
                    let [x, y] = ui.cursor_screen_pos();
                    let rect = [[x, y], [view[1][0], y + size::ROW]];
                    if sweep.is_none() && self.sweep.is_none() && selection::pressed(ui, rect) {
                        let [mx, my] = ui.io().mouse_pos();
                        let before = cx.app.extract.picked.iter().copied().collect();
                        self.sweep = Some(Drag::new(ui, [mx - origin[0], my - origin[1]], before));
                    }
                    let hit = square.is_some_and(|square| selection::overlaps(square.rect, rect));
                    if hit {
                        inside.push(item.tag);
                    }
                    if !sight.has(ui, size::ROW) {
                        continue;
                    }
                    let picked = square.map_or_else(|| cx.app.extract.picked.contains(&item.tag), |square| square.holds(&item.tag, hit));
                    let id = format!("extract-tag-{:x}", item.tag.0);
                    let hit = Row::new(&id, leaf(&item.name))
                        .list()
                        .icon(if picked { Icon::Done } else { icon(kind) })
                        .of(folder(&item.name))
                        .note(&item.group)
                        .selected(picked, cx.focused)
                        .does(&item.name)
                        .show(ui);
                    if hit.clicked && sweep.is_none() {
                        take = Some(if ui.io().key_shift() { Pick::To(item.tag) } else { Pick::One(item.tag) });
                    }
                    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                        let words = if picked { "Let it go" } else { "Pick it" };
                        let does = "What a press on it does";
                        if MenuRow::new("extract-one", words).does(does).icon(Icon::Done).show(ui) {
                            take = Some(Pick::One(item.tag));
                        }
                        let kinds = kind.label().to_lowercase();
                        let words = format!("Pick these {kinds}");
                        let does = "Picks every one of the kind that the list shows";
                        if MenuRow::new("extract-these", &words).does(does).icon(icon(kind)).show(ui) {
                            take = Some(Pick::Kind(kind));
                        }
                        let words = format!("Let go of these {kinds}");
                        let does = "Lets go of every one of the kind that the list shows";
                        if MenuRow::new("extract-drop", &words).does(does).icon(Icon::Remove).show(ui) {
                            take = Some(Pick::Drop(kind));
                        }
                        menu::rule(ui);
                        let does = "Copies its group and its path";
                        if MenuRow::new("extract-copy", "Copy its path").does(does).icon(Icon::Copy).show(ui) {
                            crate::ui::console::copy_text(ui, &item.id);
                            crate::ui::toast::push("Copied");
                        }
                    }
                }
            }
            if let Some(square) = square {
                if square.done {
                    boxed = Some(square.picks(inside));
                } else {
                    selection::paint(view, square.rect);
                }
            }
        });
        if let Some(boxed) = boxed {
            cx.app.extract.picked.retain(|tag| boxed.contains(tag));
            pick(cx.app, self.listed().into_iter().filter(|tag| boxed.contains(tag)));
        } else if let Some(what) = take {
            self.take(cx.app, what);
        }
    }
}

/// Picks `tags` with those that are picked, each once.
fn pick(app: &mut App, tags: impl Iterator<Item = TagId>) {
    let mut had: HashSet<TagId> = app.extract.picked.iter().copied().collect();
    app.extract.picked.extend(tags.filter(|t| had.insert(*t)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(n: u32, kind: Kind, name: &str) -> Item {
        Item { tag: TagId(n), id: format!("{}:{name}", kind.id()), name: name.into(), group: kind.id().into(), kind }
    }

    #[test]
    fn a_press_picks_and_lets_go_and_shift_picks_the_run() {
        let mut app = App::new();
        let all = vec![
            item(1, Kind::Bitmap, "b\\one"),
            item(2, Kind::Sound, "a\\two"),
            item(3, Kind::Sound, "a\\three"),
            item(4, Kind::Bitmap, "b\\four"),
        ];
        let at = all.iter().enumerate().map(|(n, i)| (i.tag, n)).collect();
        let mut list = List { shown: all.clone(), all, at, ..List::default() };
        list.take(&mut app, Pick::One(TagId(3)));
        list.take(&mut app, Pick::To(TagId(1)));
        assert_eq!(app.extract.picked, [TagId(3), TagId(1)], "the sounds stand before the pictures");
        assert_eq!(list.picked(&app)[Kind::Sound as usize], 1);
        list.take(&mut app, Pick::One(TagId(3)));
        assert_eq!(app.extract.picked, [TagId(1)]);
        list.take(&mut app, Pick::Kind(Kind::Bitmap));
        assert_eq!(app.extract.picked, [TagId(1), TagId(4)], "one that was picked is picked once");
        list.take(&mut app, Pick::Drop(Kind::Bitmap));
        assert!(app.extract.picked.is_empty());
        list.pick_shown(&mut app);
        assert_eq!(app.extract.picked.len(), 4);
        assert_eq!((folder("a\\b\\c"), folder("c")), ("a\\b", ""));
    }
}
