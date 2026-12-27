//! Every HUD there is to look at: those of the map shown, by who uses them,
//! then the other maps and the packages, whose HUDs the page opens beside the
//! level (docs/apps/studio/design/hud-ui.md, "Which HUD"). The browser has
//! one map open, and lists its HUDs.

use std::collections::BTreeMap;

use dear_imgui_rs::{StyleVar, Ui};
#[cfg(feature = "native")]
use editor_core::map_groups::MapGroup;
use map::{FourCC, TagId};

#[cfg(feature = "native")]
use crate::app::assets::NewTagScope;
use crate::app::{Action, App};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{leaf, open_tag};
use crate::ui::shell::Cx;

const HUD: FourCC = FourCC(*b"nhdt");
/// The group of one the saved map has none of.
const ADDED: &str = "Added since the save";

/// A HUD of the map shown.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: TagId,
    name: String,
    group: &'static str,
    /// Who uses it, in words.
    users: String,
    changed: bool,
}

/// What a press on a map or a package opens.
#[cfg(feature = "native")]
struct Other {
    id: String,
    words: String,
    group: MapGroup,
    on: bool,
    open: Action,
}

/// Who uses a HUD, by the names of their tags.
fn users(all: &[String]) -> String {
    match all {
        [] => "Nothing in the map names it".to_owned(),
        all => format!("Used by {}", all.join(", ")),
    }
}

/// The HUDs of the map shown: the page's own map's, or those of the level or
/// the map that is looked in, as its tags are now.
fn entries(app: &App) -> Vec<Entry> {
    let session = app.hud.session.as_ref();
    let listed = session.into_iter().flat_map(|s| &s.huds);
    let own = app.hud.own().map(|s| s.edited());
    let tags = app.shown_tags();
    let mut all: Vec<Entry> = listed
        .map(|h| {
            let owners: Vec<String> = h.owners.iter().map(|o| leaf(&o.name).to_owned()).collect();
            let changed = own.as_ref().map_or_else(|| tags.is_changed(h.id), |edited| edited.contains(&h.id));
            Entry { id: h.id, name: h.name.clone(), group: h.category(), users: users(&owners), changed }
        })
        .collect();
    if own.is_none() {
        let group = if session.is_some() { ADDED } else { "HUDs" };
        let more = tags.tags().iter().filter(|t| t.group == HUD);
        let new: Vec<Entry> = more
            .filter(|t| all.iter().all(|e| e.name != t.name))
            .map(|t| Entry { id: t.id, name: t.name.clone(), group, users: t.name.clone(), changed: tags.is_changed(t.id) })
            .collect();
        all.extend(new);
    }
    all
}

/// The maps of the disc and the packages, but for the level that is open.
#[cfg(feature = "native")]
fn others(app: &App) -> Vec<Other> {
    let own = app.hud.own().and(app.hud.opened.as_deref());
    let level = app.loaded_map();
    let maps = app.halo2_map_entries();
    let maps = maps.iter().filter(|m| level != Some(m.stem)).map(|m| Other {
        id: format!("map-{}", m.stem),
        words: m.label.to_string(),
        group: m.group,
        on: own == Some(m.stem),
        open: Action::HudOpenMap(m.stem.to_owned()),
    });
    let packages = app.packages().iter().map(|p| {
        let words = p.label();
        Other { id: format!("package-{}", p.key()), on: own == Some(words.as_str()), words, group: p.map_group(), open: Action::HudOpenPackage(p.key()) }
    });
    let mut all: Vec<Other> = maps.chain(packages).collect();
    all.sort_by_key(|o| o.group.sort_key(&o.words));
    all
}

fn fits(typed: &str, words: &str) -> bool {
    let typed = typed.trim().to_lowercase();
    typed.is_empty() || words.to_lowercase().contains(&typed)
}

#[derive(Default)]
pub(super) struct Huds {
    typed: String,
    /// The groups folded or opened by hand, by their words.
    open: BTreeMap<&'static str, bool>,
}

impl Huds {
    /// A group's row, and whether what is in it shows: while something is
    /// searched for, always.
    fn group(&mut self, ui: &Ui, words: &'static str, icon: Icon, count: usize, open: bool) -> bool {
        let seeks = !self.typed.trim().is_empty();
        let kept = self.open.entry(words).or_insert(open);
        let shows = seeks || *kept;
        let hit = Row::new(&format!("huds-{words}"), words).icon(icon).note(&count.to_string()).tree(0, Some(shows)).does("Folds and opens the group").show(ui);
        if !seeks && (hit.clicked || hit.fold.is_some_and(|to| to != shows)) {
            *kept = !shows;
        }
        shows
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let room = cx.room;
        let [x, y] = ui.cursor_screen_pos();
        search(ui, "huds-find", Tip::new("Search the HUDs", "Shows only the HUDs, the maps and the packages with these words"), "Search the HUDs", &mut self.typed, room[0] - size::TOOL);
        ui.set_cursor_screen_pos([x + room[0] - size::TOOL, y]);
        new_tag(cx);
        end_at(ui, [x, y + size::SEARCH + space::ICON]);
        let h = (room[1] - size::SEARCH - space::ICON).max(size::ROW);
        scroll(ui, "##huds", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let all = entries(cx.app);
            let mut shown = self.here(cx, &all);
            shown += self.elsewhere(cx, all.is_empty());
            if shown > 0 {
                return;
            }
            let area = [room[0], 5.0 * size::ROW];
            if self.typed.trim().is_empty() {
                let hint = if cfg!(feature = "native") { "Open a level, a disc or a folder of maps" } else { "Open a map on Home. A HUD of a package needs none" };
                feedback::empty(ui, "huds-none", Icon::Picture, "There is no HUD to show", hint, None, area);
            } else {
                let hint = if cfg!(feature = "native") { "Search for part of the name of a HUD, a map or a package" } else { "Search for part of the name of a HUD" };
                feedback::empty(ui, "huds-find-none", Icon::Search, "Nothing by that name", hint, None, area);
            }
        });
    }

    /// The HUDs of the map shown. How many are listed.
    fn here(&mut self, cx: &mut Cx<'_, '_>, all: &[Entry]) -> usize {
        let ui = cx.ui;
        let on = cx.app.hud.session.as_ref().and_then(|s| s.current);
        let own = cx.app.hud.own().is_some();
        let mut groups: Vec<&'static str> = all.iter().map(|e| e.group).collect();
        groups.dedup();
        let mut shown = 0;
        for group in groups {
            let rows: Vec<&Entry> = all.iter().filter(|e| e.group == group && (fits(&self.typed, &e.name) || fits(&self.typed, &e.users))).collect();
            shown += rows.len();
            if rows.is_empty() || !self.group(ui, group, Icon::Layers, rows.len(), true) {
                continue;
            }
            for e in rows {
                let id = format!("huds-{:x}", e.id.0);
                let does = format!("{}. {}. A press shows it", e.name, e.users);
                let hit = Row::new(&id, leaf(&e.name)).icon(Icon::Picture).tree(1, None).changed(e.changed).selected(on == Some(e.id), cx.focused).does(&does).show(ui);
                if hit.clicked && on != Some(e.id) {
                    if own {
                        cx.actions.push(Action::HudPick(e.id));
                    } else {
                        open_tag(cx.app, HUD, &e.name, cx.actions);
                    }
                }
            }
        }
        shown
    }

    /// The other maps and the packages, `first` when there is no HUD to list
    /// before them. How many are listed.
    #[cfg(feature = "native")]
    fn elsewhere(&mut self, cx: &mut Cx<'_, '_>, first: bool) -> usize {
        let ui = cx.ui;
        let mut shown = 0;
        if cx.app.hud.own().is_some()
            && let Some(level) = cx.app.loaded_map().map(|map| cx.app.name_of_map(map))
        {
            shown += 1;
            let does = "Closes the map shown here, and shows the HUD of the level that is open";
            if Row::new("huds-level", &format!("Back to {level}")).icon(Icon::Back).tree(0, None).does(does).show(ui).clicked {
                super::to_level(cx);
            }
        }
        let all = others(cx.app);
        let mut groups: Vec<MapGroup> = all.iter().map(|o| o.group).collect();
        groups.dedup();
        for group in groups {
            let rows: Vec<&Other> = all.iter().filter(|o| o.group == group && fits(&self.typed, &o.words)).collect();
            shown += rows.len();
            if rows.is_empty() || !self.group(ui, group.label(), Icon::FolderOpen, rows.len(), first) {
                continue;
            }
            for o in rows {
                let does = "Shows its HUDs on this page. The level that is open stays as it is";
                if Row::new(&format!("huds-{}", o.id), &o.words).icon(Icon::Level).tree(1, None).selected(o.on, cx.focused).does(does).show(ui).clicked && !o.on {
                    cx.actions.extend([o.open.clone(), Action::OpenPage("hud".into())]);
                }
            }
        }
        shown
    }
}

/// Copies the HUD shown to a tag of the visitor's own.
#[cfg(not(feature = "native"))]
fn new_tag(cx: &mut Cx<'_, '_>) {
    let shown = cx.app.hud.follows.as_ref().map(|f| f.name.clone());
    let off = shown.is_none().then_some("Pick a HUD first: a new one starts as a copy of it");
    if Tool::new("huds-new", Icon::Add, "New HUD tag", "Copies the HUD shown to a name of your own, in the package saves go to").off(off).show(cx.ui)
        && let Some(name) = shown
    {
        crate::ui::bring::open(cx.app, &format!("nhdt:{name}"), true);
    }
}

/// Starts a HUD tag of the user's own for the map shown.
#[cfg(feature = "native")]
fn new_tag(cx: &mut Cx<'_, '_>) {
    let own = cx.app.hud.own().is_some();
    let of_own = cx.app.hud.session.as_mut().filter(|_| own).map(|s| s.map_mut().header().name.clone());
    let map = of_own.filter(|name| !name.is_empty()).or_else(|| cx.app.browsing().or(cx.app.loaded_map()).map(str::to_owned));
    let off = map.is_none().then_some("Open a level first, or pick a map in the list");
    if Tool::new("huds-new", Icon::Add, "New HUD tag", "Starts a HUD tag in a package of yours, for the map shown").off(off).show(cx.ui)
        && let Some(map) = map
    {
        crate::ui::new_tag::open(cx.app, NewTagScope::Hud(map));
    }
}

/// Another map is opened in place of this one, not beside it.
#[cfg(not(feature = "native"))]
impl Huds {
    fn elsewhere(&mut self, cx: &mut Cx<'_, '_>, none: bool) -> usize {
        if !none && self.typed.trim().is_empty() {
            crate::ui::screens::parts::words_in(cx.ui, "The HUDs of another map show once it is open");
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hud_nothing_names_says_so() {
        assert_eq!(users(&[]), "Nothing in the map names it");
        assert_eq!(users(&["elite".into(), "ghost".into()]), "Used by elite, ghost");
    }

    #[test]
    fn a_search_takes_any_part_of_a_name() {
        assert!(fits("", "x") && fits(" Chief ", "ui\\hud\\masterchief"));
        assert!(!fits("elite", "ui\\hud\\masterchief"));
    }

    #[test]
    fn with_nothing_open_there_is_nothing_to_list() {
        let app = App::new();
        assert!(entries(&app).is_empty());
    }
}
