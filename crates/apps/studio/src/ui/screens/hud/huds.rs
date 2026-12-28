//! Every HUD there is to look at: those of the map shown, by who uses them,
//! then the other maps and the packages, whose HUDs the page opens beside the
//! level (docs/apps/studio/design/hud-ui.md, "Which HUD"). The browser has
//! one map open, and lists its HUDs.

use std::collections::BTreeMap;

use dear_imgui_rs::{StyleVar, Ui};
#[cfg(feature = "native")]
use editor_core::map_groups::MapGroup;
use map::FourCC;

#[cfg(feature = "native")]
use crate::app::assets::NewTagScope;
use crate::app::menus::{MenusAction, places};
use crate::app::pieces::Front;
use crate::app::{Action, App};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;

const HUD: FourCC = FourCC(*b"nhdt");
/// How far in they stand in the tree, under the HUDs.
const DEPTH: usize = 1;
/// The files of packages are read again after this many seconds.
const AGAIN: f64 = 3.0;
/// The group of one the saved map has none of.
const ADDED: &str = "Added since the save";

/// A HUD of the map shown.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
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
            Entry { name: h.name.clone(), group: h.category(), users: users(&owners), changed }
        })
        .collect();
    if own.is_none() {
        let group = if session.is_some() { ADDED } else { "HUDs" };
        let more = tags.tags().iter().filter(|t| t.group == HUD);
        let new: Vec<Entry> = more
            .filter(|t| all.iter().all(|e| e.name != t.name))
            .map(|t| Entry { name: t.name.clone(), group, users: t.name.clone(), changed: tags.is_changed(t.id) })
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
pub(in crate::ui::screens) struct Huds {
    /// What is searched for.
    pub typed: String,
    /// The groups folded or opened by hand, by their words.
    open: BTreeMap<&'static str, bool>,
    /// Those of packages, and when their files were last read.
    names: Option<(f64, Vec<(String, &'static str)>)>,
}

impl Huds {
    /// A group's row, and whether what is in it shows: while something is
    /// searched for, always.
    fn group(&mut self, ui: &Ui, words: &'static str, icon: Icon, count: usize, open: bool) -> bool {
        let seeks = !self.typed.trim().is_empty();
        let kept = self.open.entry(words).or_insert(open);
        let shows = seeks || *kept;
        let hit = Row::new(&format!("huds-{words}"), words).icon(icon).note(&count.to_string()).tree(DEPTH, Some(shows)).does("Folds and opens the group").show(ui);
        if !seeks && (hit.clicked || hit.fold.is_some_and(|to| to != shows)) {
            *kept = !shows;
        }
        shows
    }

    /// Every HUD there is: those of the map shown, or where it has none those
    /// of a map of the disc, then the other maps and those of packages. How
    /// many are listed.
    pub(in crate::ui::screens) fn rows(&mut self, cx: &mut Cx<'_, '_>) -> usize {
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let mut all = entries(cx.app);
        if all.is_empty() {
            let of = cx.app.menus_huds();
            if cx.app.menus_huds_reading() {
                crate::ui::screens::parts::words_in(cx.ui, "Reading the HUDs from the disc\u{2026}");
                return 1;
            }
            all = of.into_iter().map(|e| Entry { users: e.name.clone(), name: e.name, group: e.of, changed: false }).collect();
        }
        let mut shown = self.here(cx, &all);
        shown += self.packages(cx);
        shown + self.elsewhere(cx, all.is_empty())
    }

    /// The HUDs packages draw over the game's. How many are listed.
    fn packages(&mut self, cx: &mut Cx<'_, '_>) -> usize {
        let ui = cx.ui;
        let now = ui.time();
        if self.names.as_ref().is_none_or(|(at, _)| now - at > AGAIN) {
            self.names = Some((now, crate::app::hud_kit::names(cx.app)));
        }
        let mut rows = self.names.as_ref().map(|(_, names)| names.clone()).unwrap_or_default();
        rows.push(("superbounce".to_owned(), hud_kit::views::superbounce_all::NAME));
        rows.retain(|(package, name)| fits(&self.typed, name) || fits(&self.typed, package));
        if rows.is_empty() || !self.group(ui, "Of packages", Icon::Package, rows.len(), true) {
            return rows.len();
        }
        let on = cx.app.menus_picked();
        for (package, name) in &rows {
            let front = Front::Package((*name).to_owned());
            let id = format!("hud-package-{package}-{name}");
            let row = Row::new(&id, name).note(package).icon(Icon::Picture).tree(DEPTH + 1, None);
            let hit = row.selected(on.as_ref() == Some(&front), cx.focused).does("Drawn over the game's HUD by its package. A double press opens it").show(ui);
            press(cx, &front, hit.clicked, hit.opened);
        }
        rows.len()
    }

    /// The HUDs of the map shown. How many are listed.
    fn here(&mut self, cx: &mut Cx<'_, '_>, all: &[Entry]) -> usize {
        let ui = cx.ui;
        let on = cx.app.menus_picked();
        let mut groups: Vec<&'static str> = all.iter().map(|e| e.group).collect();
        groups.dedup();
        let mut shown = 0;
        for group in groups {
            let rows: Vec<&Entry> = all.iter().filter(|e| e.group == group && [&e.name, &e.users, &places::name_of(&Front::Hud(e.name.clone()))].into_iter().any(|words| fits(&self.typed, words))).collect();
            shown += rows.len();
            if rows.is_empty() || !self.group(ui, group, Icon::Layers, rows.len(), true) {
                continue;
            }
            for e in rows {
                let id = format!("huds-{}", e.name);
                let does = format!("{}. {}. A double press opens it", e.name, e.users);
                let front = Front::Hud(e.name.clone());
                let name = places::name_of(&front);
                let row = Row::new(&id, &name).icon(Icon::Picture).tree(DEPTH + 1, None).changed(e.changed);
                let hit = row.selected(on.as_ref() == Some(&front), cx.focused).does(&does).show(ui);
                press(cx, &front, hit.clicked, hit.opened);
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
            if Row::new("huds-level", &format!("Back to {level}")).icon(Icon::Back).tree(DEPTH, None).does(does).show(ui).clicked {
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
                if Row::new(&format!("huds-{}", o.id), &o.words).icon(Icon::Level).tree(DEPTH + 1, None).selected(o.on, cx.focused).does(does).show(ui).clicked && !o.on {
                    cx.actions.extend([o.open.clone(), Action::Go(crate::app::shell::Dest::Key("hud".into()))]);
                }
            }
        }
        shown
    }
}

/// What a press on a row does: the one picked stands large, or is open where
/// one was.
pub(in crate::ui::screens) fn press(cx: &mut Cx<'_, '_>, front: &Front, clicked: bool, opened: bool) {
    let open = cx.app.menus_open();
    if opened || clicked && open.is_some() {
        if open.as_ref() != Some(front) {
            cx.actions.push(Action::Menus(MenusAction::Design(front.clone())));
        }
    } else if clicked {
        cx.actions.push(Action::Menus(MenusAction::Pick(front.clone())));
    }
}

/// Copies the HUD shown to a tag of the visitor's own.
#[cfg(not(feature = "native"))]
pub(in crate::ui::screens) fn new_tag(cx: &mut Cx<'_, '_>) {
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
pub(in crate::ui::screens) fn new_tag(cx: &mut Cx<'_, '_>) {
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
