//! The tags of the map in front that can be written, by kind. A press picks
//! one or lets it go; with Shift, all from the last one pressed.

use std::collections::{BTreeSet, HashMap, HashSet};

use map::TagId;

use crate::app::extract::{Item, Kind, filter};
use crate::app::{App, kinds};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Combo, search, seeking};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::selection::{self, Drag, Sweep};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, focus, keys, words};
use crate::ui::screens::changes::parts::Sight;
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;

const FIND: &str = "Find tags";

fn kind_name(kind: Kind) -> &'static str {
    if kind == Kind::Bitmap { "Pictures" } else { kind.label() }
}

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

/// Only a repeated name of the same type needs its folder in the row.
/// The full path is always available on hover.
fn repeated(items: &[Item]) -> HashSet<TagId> {
    let mut first = HashMap::new();
    let mut repeated = HashSet::new();
    for item in items {
        if let Some(other) = first.insert((&item.group, leaf(&item.name)), item.tag) {
            repeated.extend([other, item.tag]);
        }
    }
    repeated
}

fn folder(name: &str) -> &str {
    name.rsplit_once('\\').map_or("", |(folder, _)| leaf(folder))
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
    repeated: HashSet<TagId>,
    folded: Vec<Kind>,
    /// The tag pressed last: where Shift starts.
    last: Option<TagId>,
    /// The row to focus on the next draw after a navigation key.
    focus: Option<TagId>,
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
                self.last = None;
            }
            app.extract.picked.retain(|t| self.at.contains_key(t));
            self.of = Some(now);
        }
        self.filter(app, !same);
    }

    fn filter(&mut self, app: &App, reload: bool) {
        let now = &app.extract;
        if reload || self.words != now.query || self.kinds != now.kinds {
            self.sweep = None;
            self.focus = None;
            self.words.clone_from(&now.query);
            self.kinds.clone_from(&now.kinds);
            self.shown = filter(self.all.clone(), &self.words, &self.kinds);
            self.shown.sort_by_cached_key(|item| {
                let model = match item.group.as_str() {
                    "hlmt" => 1,
                    "mode" => 2,
                    _ => 0,
                };
                (leaf(&item.name).to_ascii_lowercase(), model, item.name.to_ascii_lowercase())
            });
            self.repeated = repeated(&self.shown);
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
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |area| filters(cx, area.width(), find));
        self.filter(cx.app, false);
        let picked: HashSet<_> = cx.app.extract.picked.iter().copied().collect();
        if !picked.is_empty() && self.shown.len() < self.all.len() {
            let hidden = picked.len().saturating_sub(self.shown.iter().filter(|item| picked.contains(&item.tag)).count());
            if hidden > 0 {
                pane.top(size::row(), |_| words::readout(ui, &format!("{hidden} picked outside this filter"), None));
            }
        }
        pane.fill(|area| {
            if self.all.is_empty() {
                // Picked already gives the reason and the Choose a level action.
                if view == super::View::Written {
                    let hint = "Choose a level in Picked to see its tags.";
                    feedback::empty(ui, "extract-empty", Icon::Package, "No tags to list", hint, None, area.size());
                }
            } else if self.shown.is_empty() {
                let act = Some(("Clear filters", "Empties the search and lists every kind"));
                let hint = "Try a different name or kind";
                if feedback::empty(ui, "extract-none", Icon::Search, "No matching tags", hint, act, area.size()) {
                    cx.app.extract.query.clear();
                    cx.app.extract.kinds.clear();
                    self.filter(cx.app, false);
                }
            } else {
                self.entries(cx, area, &picked);
            }
        });
    }

    fn entries(&mut self, cx: &mut Cx<'_, '_>, area: Area, picked: &HashSet<TagId>) {
        let ui = cx.ui;
        let mut take = None;
        let mut boxed = None;
        let mut focused_tag = None;
        let focus_on = self.focus.take();
        let row_h = size::TABLE_ROW;
        Rows::default().scroll(ui, "##extract-tags", area.size(), || {
            let sight = Sight::of(ui);
            let origin = Area::here(ui, area.size()).corners().0;
            let view = selection::window(ui);
            let sweep = selection::sweep(ui, &mut self.sweep, origin, view);
            let square = match &sweep {
                Some(Sweep::Box(square)) => Some(square),
                _ => None,
            };
            let mut inside = Vec::new();
            for kind in Kind::ALL {
                let of = self.shown.iter().filter(|i| i.kind == kind);
                let (count, checked) = of.clone().fold((0, 0), |(count, checked), item| {
                    (count + 1, checked + usize::from(picked.contains(&item.tag)))
                });
                if count == 0 {
                    continue;
                }
                let note = format!("{checked} of {count} picked");
                let mut open = !self.folded.contains(&kind);
                if band(ui, &format!("extract-kind-{}", kind.id()), kind_name(kind), &note, &mut open) {
                    match open {
                        true => self.folded.retain(|k| *k != kind),
                        false => self.folded.push(kind),
                    }
                }
                if !open {
                    continue;
                }
                for item in of {
                    let bounds = Area::here(ui, [ui.content_region_avail()[0], row_h]);
                    let (min, max) = bounds.corners();
                    let rect = [min, max];
                    if sweep.is_none() && self.sweep.is_none() && selection::pressed(ui, rect) {
                        let [mx, my] = ui.io().mouse_pos();
                        let before = cx.app.extract.picked.iter().copied().collect();
                        self.sweep = Some(Drag::new(ui, [mx - origin[0], my - origin[1]], before));
                    }
                    let hit = square.is_some_and(|square| selection::overlaps(square.rect, rect));
                    if hit {
                        inside.push(item.tag);
                    }
                    if cx.focused && focus_on == Some(item.tag) {
                        sight.bring(ui, row_h);
                        ui.set_keyboard_focus_here();
                    } else if !sight.has(ui, row_h) {
                        continue;
                    }
                    let checked = square.map_or_else(|| picked.contains(&item.tag), |square| square.holds(&item.tag, hit));
                    let id = format!("extract-tag-{:x}", item.tag.0);
                    let does = format!("Space toggles this pick. Shift+Space picks a range.\n{}", item.name);
                    let group = cx.app.shown_tags().tag(item.tag)
                        .and_then(|tag| kinds::group_word(tag.group))
                        .unwrap_or(&item.group)
                        .to_lowercase();
                    let place = if self.repeated.contains(&item.tag) { folder(&item.name) } else { "" };
                    let hit = Row::new(&id, leaf(&item.name))
                        .list()
                        .pitch(row_h)
                        .tick(checked)
                        .icon(icon(kind))
                        .of(place)
                        .note(&group)
                        .selected(checked, false)
                        .does(&does)
                        .show_width(ui, bounds.width());
                    let has_focus = cx.focused && focus::owns(ui, hit.at.id);
                    if has_focus {
                        focused_tag = Some(item.tag);
                    }
                    let space = has_focus && !crate::ui::interact::text_active(ui)
                        && ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::Space, false);
                    if (hit.clicked || space) && sweep.is_none() {
                        take = Some(if ui.io().key_shift() { Pick::To(item.tag) } else { Pick::One(item.tag) });
                    }
                    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                        take = row_menu(ui, item, kind, checked).or(take.take());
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
        } else if self.sweep.is_none() && let Some(tag) = focused_tag {
            let listed = self.listed();
            let at = listed.iter().position(|&id| id == tag);
            let page = (area.height() / row_h) as usize;
            if let Some(to) = crate::ui::interact::list_step(ui, at, listed.len(), page).filter(|&n| Some(n) != at) {
                self.focus = Some(listed[to]);
                keys::take();
                crate::perf::keep_drawing("focus the extract tag");
            }
        }
    }
}

fn filters(cx: &mut Cx<'_, '_>, width: f32, find: bool) {
    let ui = cx.ui;
    bar::pane_bar(ui, "extract-filters", width, size::EXTRACT_KIND, |end, room| match end {
        bar::End::Left => {
            bar::centred(ui, size::SEARCH, || {
                let tip = Tip::new(FIND, "Searches tag and folder names").key(Bound::Own("F"));
                let mut draw = || {
                    search(ui, "extract-find", tip, FIND, &mut cx.app.extract.query, room.max(1.0));
                };
                if find {
                    seeking(draw);
                } else {
                    draw();
                }
            });
        }
        bar::End::Right => {
            let words: Vec<&str> = std::iter::once("Every kind").chain(Kind::ALL.map(kind_name)).collect();
            let kinds = &mut cx.app.extract.kinds;
            let on = match kinds.as_slice() {
                [] => 0,
                [k] => *k as usize + 1,
                _ => words.len(),
            };
            let shown = words.get(on).copied().unwrap_or("Selected kinds");
            let tip = Tip::new("Kind", "Choose a kind, or cycle through the kinds with K").key(Bound::Own("K"));
            if let Some(n) = Combo::new("extract-kind", tip, shown, size::EXTRACT_KIND).bar().choose(ui, &words, on) {
                *kinds = n.checked_sub(1).map(|n| Kind::ALL[n]).into_iter().collect();
            }
        }
    });
}

fn row_menu(ui: &dear_imgui_rs::Ui, item: &Item, kind: Kind, checked: bool) -> Option<Pick> {
    let mut picked = None;
    let words = if checked { "Clear pick" } else { "Pick" };
    let does = "Changes the selection for this tag";
    if MenuRow::new("extract-one", words).does(does).icon(Icon::Done).show(ui) {
        picked = Some(Pick::One(item.tag));
    }
    let kinds = kind_name(kind).to_lowercase();
    let words = format!("Pick these {kinds}");
    let does = "Picks every one of the kind that the list shows";
    if MenuRow::new("extract-these", &words).does(does).icon(icon(kind)).show(ui) {
        picked = Some(Pick::Kind(kind));
    }
    let words = format!("Clear these {kinds}");
    let does = "Clears the visible picks of this kind";
    if MenuRow::new("extract-drop", &words).does(does).icon(Icon::Remove).show(ui) {
        picked = Some(Pick::Drop(kind));
    }
    menu::rule(ui);
    let does = "Copies its group and its path";
    if MenuRow::new("extract-copy", "Copy its path").does(does).icon(Icon::Copy).show(ui) {
        crate::ui::console::copy_text(ui, &item.id);
        crate::ui::toast::push("Copied");
    }
    picked
}

/// Picks `tags` with those that are picked, each once.
fn pick(app: &mut App, tags: impl Iterator<Item = TagId>) {
    let mut had: HashSet<TagId> = app.extract.picked.iter().copied().collect();
    app.extract.picked.extend(tags.filter(|t| had.insert(*t)));
}

#[cfg(test)]
mod tests;
