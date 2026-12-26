//! The menu bar (docs/apps/studio/native-menu.md): the system's on macOS,
//! drawn in the window elsewhere (`Studio::window_menu_bar`). [`menus`]
//! lists the menus from the command catalogue
//! (`app::commands::catalogue`): every command of a menu bar menu, under
//! its one label and key, in its group (a submenu or a section between
//! rules). `appkit` builds them as an NSMenu, and a pick comes back as
//! the index of its [`Entry`], run by the code the bar's popovers, the
//! command bar and `shell.menu` run. The model is plain data, so it is
//! tested on every host.

use dear_imgui_rs::Ui;

use super::{Studio, interact};
use crate::app::commands::MenuCommand;
use crate::app::commands::catalogue::{self, Def, Menu as Place, Run, SUBMENUS};
#[cfg(target_os = "macos")]
use crate::app::commands::catalogue::System as Std;
use crate::app::commands::menu_bar::WindowItem;
use crate::app::dock::Panel;
use crate::app::rules_view::RulesViewCommand;
use crate::app::shortcuts::{self, Command as K};
use crate::app::{Action, App};
use crate::theme;

#[cfg(target_os = "macos")]
mod appkit;
#[cfg(not(target_os = "macos"))]
mod appkit {
    //! Other hosts draw the menus in the window.
    use super::{Menu, State};

    pub(super) fn name_process() {}
    pub(super) fn install(_menus: &[Menu]) -> bool {
        false
    }
    pub(super) fn sync(_states: &[State], _rules_front: bool) {}
    pub(super) fn set_rules_focus(_focused: bool) {}
    pub(super) fn take_picks() -> Vec<(usize, bool)> {
        Vec::new()
    }
    pub(super) fn has_picks() -> bool {
        false
    }
}

/// What a menu item runs: a command of the catalogue, the Rules spike's
/// own Find and Select All, or a panel of the dock (View > Panels).
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Def(&'static Def),
    #[cfg_attr(not(all(feature = "rules-web", target_os = "macos")), allow(dead_code))]
    RulesFind,
    #[cfg_attr(not(all(feature = "rules-web", target_os = "macos")), allow(dead_code))]
    RulesSelectAll,
    /// Show a closed panel where it was, or close an open one.
    Panel(Panel),
}

impl Entry {
    /// The command's id (`shell.menus`), for a catalogue row.
    pub fn id(self) -> Option<&'static str> {
        match self {
            Entry::Def(d) => Some(d.id),
            _ => None,
        }
    }

    /// What the command runs, for a catalogue row.
    pub fn run(self) -> Option<Run> {
        match self {
            Entry::Def(d) => Some(d.run),
            _ => None,
        }
    }
}

/// Modifier bits of a [`Key`].
pub(super) const SHIFT: u8 = 1;
pub(super) const CTRL: u8 = 2;
pub(super) const ALT: u8 = 4;
pub(super) const CMD: u8 = 8;

/// A key equivalent: the characters AppKit matches and its modifiers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Key {
    pub chars: String,
    pub mods: u8,
}

impl Key {
    /// A chord as the shortcut table writes it (`Shift+Cmd+S`, `F5`). Only
    /// a chord the system can own is a key equivalent: one with Cmd or
    /// Ctrl, or a function key. A bare letter (`W`, `X`) would take the
    /// key from every text field, so it stays with the window.
    pub fn parse(text: &str) -> Option<Key> {
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = parts.pop().filter(|k| !k.is_empty())?;
        let mut mods = 0;
        for part in parts {
            mods |= match part {
                "Shift" => SHIFT,
                "Ctrl" => CTRL,
                "Alt" => ALT,
                "Cmd" => CMD,
                _ => return None,
            };
        }
        let function = key
            .strip_prefix('F')
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| (1..=12).contains(n));
        let chars = if let Some(n) = function {
            // NSF1FunctionKey is U+F704, one code point on for each key.
            char::from_u32(0xF704 + n - 1)?.to_string()
        } else if key == "Enter" {
            "\r".to_owned()
        } else if key.chars().count() == 1 {
            key.to_lowercase()
        } else {
            return None;
        };
        if function.is_none() && mods & (CMD | CTRL) == 0 {
            return None;
        }
        Some(Key { chars, mods })
    }

    /// NSEventModifierFlags.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn appkit_mask(&self) -> usize {
        let mut mask = 0;
        for (bit, flag) in [(SHIFT, 1 << 17), (CTRL, 1 << 18), (ALT, 1 << 19), (CMD, 1 << 20)] {
            if self.mods & bit != 0 {
                mask |= flag;
            }
        }
        mask
    }
}

/// A row of a menu.
pub(super) enum Row {
    Item(Item),
    Separator,
    /// A submenu: its title and rows.
    Submenu(&'static str, Vec<Row>),
}

pub(super) struct Item {
    pub entry: Entry,
    // Read by the AppKit menu (macOS) and the tests.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub title: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub key: Option<Key>,
}

pub(super) struct Menu {
    // Read by the AppKit menu (macOS) and the tests.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub title: &'static str,
    pub rows: Vec<Row>,
}

/// Whether an item is on, whether it shows a check, its words now, and
/// why it is off (its tooltip while greyed; every off item has one).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct State {
    pub enabled: bool,
    pub checked: bool,
    pub title: String,
    pub why: Option<String>,
}

/// Why Find and Select All are off: they are the rules editor's.
const RULES_ONLY: &str = "Click into the rules editor first: these are its keys";

/// Entries whose keys stay with the window: what they do depends on the
/// panel or text field that has the keyboard, which the window's own
/// shortcut handling knows (`Studio::clip_command`, the Scene's list), or
/// the key means something else while typing (Cmd+Enter in the command
/// bar opens a tag in a new tab).
fn keeps_key_in_window(entry: Entry) -> bool {
    match entry {
        Entry::RulesFind | Entry::RulesSelectAll => true,
        Entry::Panel(_) => false,
        Entry::Def(d) => matches!(
            d.run,
            Run::Clip(_)
                | Run::System(_)
                // The key reads the shown surface; the item is the map's.
                | Run::Window(WindowItem::ExportMap | WindowItem::Back | WindowItem::Forward)
                | Run::Command(
                    MenuCommand::Undo
                        | MenuCommand::Redo
                        | MenuCommand::Duplicate
                        | MenuCommand::Delete
                        | MenuCommand::SnapToGround
                )
        ) || d.id == "preview-in-game",
    }
}

/// An entry's key as the menus write it: its catalogue row's, from the
/// shortcut table.
fn key_text(entry: Entry) -> String {
    match entry {
        Entry::Def(d) => d.shortcut(),
        Entry::RulesSelectAll => "Cmd+A".into(),
        Entry::RulesFind => shortcuts::text(K::Find),
        Entry::Panel(_) => String::new(),
    }
}

fn title(entry: Entry) -> String {
    match entry {
        Entry::Def(d) => d.label.to_owned(),
        Entry::RulesFind => "Find".to_owned(),
        Entry::RulesSelectAll => "Select All".to_owned(),
        // The Inspector's row shows and hides the whole side panel.
        Entry::Panel(Panel::Bench) => "Side panel".to_owned(),
        Entry::Panel(p) => p.label().to_owned(),
    }
}

/// An item's words this frame: Undo and Redo name the owner they act on
/// while they can run (`MenuItem::title`), the rest are their label.
fn shown_title(app: &App, entry: Entry) -> String {
    match entry.run() {
        Some(Run::Command(c)) => c.item(app).title(),
        _ => title(entry),
    }
}

/// A View > Panels row's mark. The
/// side panel has one visibility check (the Inspector's row, **Side
/// panel**); a level tool is marked only while it is the tool the side
/// panel shows, one mark among them, and is off with no level open. A
/// drawer panel is checked while the drawer shows it.
fn panel_checked(app: &App, panel: Panel) -> bool {
    match panel.tool() {
        Some(tab) => app.panel_open(panel) && app.level_tab() == Some(tab),
        None => app.panel_open(panel),
    }
}

/// Why a View > Panels row cannot run now: a main-view panel never
/// closes, a level tool needs a level.
fn panel_off(app: &App, panel: Panel) -> Option<&'static str> {
    if !panel.closable() {
        return Some("The main view is always shown");
    }
    (panel.tool().is_some() && app.level_tab().is_none()).then_some("Open a scenario first: the side panel's tools are a level's")
}

/// An entry's [`State`]: `window` answers a window item's reason and mark.
/// An entry is off exactly when it has a reason, so an off row always
/// says why (`native_rows_say_why_when_off`).
fn state_of(app: &App, entry: Entry, window: impl Fn(WindowItem) -> (Option<&'static str>, bool)) -> State {
    let (why, checked) = match entry {
        Entry::Def(d) => match d.run {
            Run::Window(item) => {
                let (why, checked) = window(item);
                (why.map(str::to_owned), checked)
            }
            Run::Command(c) => {
                let checked = match c {
                    MenuCommand::AllowGrowth => app.session.allow_growth(),
                    MenuCommand::AllowUnverifiedGeometry => app.modeling.allow_unverified,
                    MenuCommand::Overlay => app.overlay_shown(),
                    _ => false,
                };
                (c.item(app).off.map(str::to_owned), checked)
            }
            Run::Clip(_) | Run::System(_) => (None, false),
            _ => (catalogue::off(app, d), catalogue::current(app, d)),
        },
        Entry::RulesFind | Entry::RulesSelectAll => (Some(RULES_ONLY.to_owned()), false),
        Entry::Panel(p) => (panel_off(app, p).map(str::to_owned), panel_checked(app, p)),
    };
    State { enabled: why.is_none(), checked, title: shown_title(app, entry), why }
}

/// Each menu's title and its submenus' titles, in the bar's order: what a
/// test opens to draw every menu (`headless::imgui_clean`).
#[cfg(test)]
pub(crate) fn titles(app: &App) -> Vec<(&'static str, Vec<&'static str>)> {
    fn subs(rows: &[Row], out: &mut Vec<&'static str>) {
        for row in rows {
            if let Row::Submenu(title, rows) = row {
                out.push(title);
                subs(rows, out);
            }
        }
    }
    menus(app)
        .into_iter()
        .map(|m| {
            let mut out = Vec::new();
            subs(&m.rows, &mut out);
            (m.title, out)
        })
        .collect()
}

/// The menus, in the bar's order: Studio, File, Edit, View, Go, Game,
/// Window, Help. Each is its catalogue rows, group by group: a group of
/// [`SUBMENUS`] is a submenu, any other a section between rules. View
/// ends with the dock's panels.
pub(super) fn menus(_app: &App) -> Vec<Menu> {
    let item = |entry: Entry| {
        let key = if keeps_key_in_window(entry) { None } else { Key::parse(&key_text(entry)) };
        Row::Item(Item { entry, title: title(entry), key })
    };
    Place::ALL
        .into_iter()
        .filter(|menu| menu.native())
        .map(|menu| {
            let mut rows: Vec<Row> = Vec::new();
            // Whether the last group drawn was a submenu: two submenus
            // sit together, anything else has a rule between.
            let mut last_sub: Option<bool> = None;
            let mut add = |rows: &mut Vec<Row>, sub: bool, group: Vec<Row>| {
                if last_sub.is_some_and(|last| !(last && sub)) {
                    rows.push(Row::Separator);
                }
                last_sub = Some(sub);
                rows.extend(group);
            };
            for (group, ids) in catalogue::groups(menu) {
                let mut group_rows = Vec::new();
                for id in ids {
                    let d = catalogue::get(id);
                    // The agent methods are dialog rows, not menu items.
                    if matches!(d.run, Run::Methods(_)) {
                        continue;
                    }
                    group_rows.push(item(Entry::Def(d)));
                    // The Rules spike's own Select All and Find.
                    if cfg!(all(feature = "rules-web", target_os = "macos")) && id == "paste" {
                        group_rows.push(item(Entry::RulesSelectAll));
                        group_rows.push(item(Entry::RulesFind));
                    }
                }
                if group_rows.is_empty() {
                    continue;
                }
                if SUBMENUS.contains(&(menu, group)) {
                    add(&mut rows, true, vec![Row::Submenu(group, group_rows)]);
                } else {
                    add(&mut rows, false, group_rows);
                }
            }
            if menu == Place::View {
                // The panels that can hide (`Panel::closable`); the main
                // region's page is always there.
                let panels = Panel::ALL.into_iter().filter(|p| p.closable()).map(|p| item(Entry::Panel(p))).collect();
                add(&mut rows, true, vec![Row::Submenu("Panels", panels)]);
            }
            Menu { title: menu.title(), rows }
        })
        .collect()
}

/// Every item's entry, submenus' included, in order: the index is the
/// item's tag in the system menu and what a pick answers with.
pub(super) fn flat(menus: &[Menu]) -> Vec<Entry> {
    fn walk(rows: &[Row], out: &mut Vec<Entry>) {
        for row in rows {
            match row {
                Row::Item(item) => out.push(item.entry),
                Row::Submenu(_, rows) => walk(rows, out),
                Row::Separator => {}
            }
        }
    }
    let mut out = Vec::new();
    for menu in menus {
        walk(&menu.rows, &mut out);
    }
    out
}

impl Studio {
    /// Give the process the product's name (`brand::PRODUCT`),
    /// which the macOS app menu and the Dock show. Call it before the
    /// event loop exists; other hosts do nothing.
    pub fn name_process() {
        appkit::name_process();
    }

    /// Put the menus in the system menu bar and stop drawing them in the
    /// window. Hosts with no system menu bar draw them in the window.
    pub fn install_native_menu(&mut self, app: &App) {
        let menus = menus(app);
        if appkit::install(&menus) {
            self.native_entries = flat(&menus);
            self.native_menu = true;
        }
    }

    /// The window can create the Rules child once AppKit owns its menu actions.
    pub fn has_native_menu(&self) -> bool {
        self.native_menu
    }

    /// The actual AppKit first responder changed. Switch the Edit equivalents
    /// immediately so native text fields keep their ordinary key handling.
    pub fn sync_rules_menu_focus(&self, focused: bool) {
        appkit::set_rules_focus(focused);
    }

    /// A menu pick is waiting for the next frame.
    pub fn native_menu_picked(&self) -> bool {
        self.native_menu && appkit::has_picks()
    }

    /// Whether an entry can run now, whether it shows a check (a toggle
    /// that is on, or the page in front), its words now, and why it is off.
    fn native_state(&self, app: &App, entry: Entry) -> State {
        state_of(app, entry, |item| (self.item_off(item, app), self.item_checked(item, app)))
    }

    /// What a row says on hover: why it is off, else what it does, for
    /// the panel that has the keyboard (Edit follows the focus).
    fn entry_line(&self, ui: &Ui, app: &App, entry: Entry) -> Option<String> {
        if let Entry::Panel(p) = entry {
            return panel_off(app, p).map(str::to_owned);
        }
        let Entry::Def(d) = entry else { return None };
        let off = match d.run {
            Run::Window(item) => self.item_off(item, app).map(str::to_owned),
            Run::Clip(command) => {
                let context = interact::context();
                self.clip_command(ui, app, command, context)
                    .is_none()
                    .then(|| "Nothing to do in the focused panel".to_owned())
            }
            Run::System(_) => None,
            _ => catalogue::off(app, d),
        };
        let focus = match d.run {
            Run::Clip(command) => shortcuts::label_in(interact::context(), command).map(str::to_owned),
            Run::Command(c) => c.item(app).detail,
            _ => None,
        };
        Some(off.or(focus).unwrap_or_else(|| d.explain.to_owned()))
    }

    /// The system menu's state for this frame, and what it was picked to
    /// do since the last one.
    pub(super) fn native_menu_frame(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let states: Vec<State> = self
            .native_entries
            .iter()
            .map(|entry| self.native_state(app, *entry))
            .collect();
        let rules_front = app.rules_view.enabled && app.front_doc() == Some(crate::app::Doc::Rules);
        appkit::sync(&states, rules_front);
        for (tag, rules_pick) in appkit::take_picks() {
            if let (Some(entry), Some(state)) = (self.native_entries.get(tag).copied(), states.get(tag)) {
                if rules_pick {
                    let command = match (entry, entry.id()) {
                        (_, Some("save")) => RulesViewCommand::Save,
                        (_, Some("undo")) => RulesViewCommand::Undo,
                        (_, Some("redo")) => RulesViewCommand::Redo,
                        (Entry::RulesFind, _) => RulesViewCommand::Find,
                        _ => continue,
                    };
                    if !app.rules_view.request(command) {
                        app.error("Rules spike command unavailable");
                    }
                } else if state.enabled {
                    self.run_native(ui, app, entry, actions);
                }
            }
        }
    }

    /// The menus drawn in the window, where the system has none (and in
    /// the headless screenshots): the same rows, keys and states.
    pub(super) fn window_menu_bar(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let Some(_bar) = ui.begin_main_menu_bar() else {
            return;
        };
        for menu in menus(app) {
            if let Some(_menu) = ui.begin_menu(menu.title) {
                self.window_rows(ui, app, &menu.rows, actions);
            }
        }
    }

    fn window_rows(&mut self, ui: &Ui, app: &mut App, rows: &[Row], actions: &mut Vec<Action>) {
        for row in rows {
            match row {
                Row::Separator => ui.separator(),
                Row::Submenu(title, rows) => {
                    if let Some(_menu) = ui.begin_menu(title) {
                        self.window_rows(ui, app, rows, actions);
                    }
                }
                Row::Item(item) => {
                    let state = self.native_state(app, item.entry);
                    // The words change (Undo names its owner); the id stays
                    // the row's label.
                    // An off row says why (`theme::menu_item`); one that can
                    // run says what it does.
                    let label = format!("{}###{}", state.title, item.title);
                    let key = key_text(item.entry);
                    if theme::menu_item(ui, label, Some(&key), state.checked, state.why.as_deref()) {
                        self.run_native(ui, app, item.entry, actions);
                    } else if state.enabled
                        && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::FOR_TOOLTIP)
                        && let Some(line) = self.entry_line(ui, app, item.entry)
                    {
                        ui.tooltip_text(line);
                    }
                }
            }
        }
    }

    fn run_native(&mut self, ui: &Ui, app: &mut App, entry: Entry, actions: &mut Vec<Action>) {
        match entry {
            Entry::Def(d) => match d.run {
                Run::Window(item) => self.run_window_item(item, app, actions),
                Run::Clip(command) => {
                    let context = interact::context();
                    actions.extend(self.clip_command(ui, app, command, context));
                }
                // The system runs its own; the rest are not menu items.
                Run::System(_) | Run::Methods(_) => {}
                Run::Command(_) | Run::Page(_) | Run::Row(_) | Run::Act(_) => {
                    actions.extend(catalogue::action(app, d));
                }
            },
            Entry::Panel(p) => app.toggle_panel(p),
            // The system runs these itself.
            Entry::RulesFind | Entry::RulesSelectAll => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn walk<'a>(menu: &'static str, rows: &'a [Row], out: &mut Vec<(&'static str, &'a Item)>) {
        for row in rows {
            match row {
                Row::Item(item) => out.push((menu, item)),
                Row::Submenu(_, rows) => walk(menu, rows, out),
                Row::Separator => {}
            }
        }
    }

    fn items(menus: &[Menu]) -> Vec<(&'static str, &Item)> {
        let mut out = Vec::new();
        for m in menus {
            walk(m.title, &m.rows, &mut out);
        }
        out
    }

    #[test]
    fn chords_become_key_equivalents_only_where_the_system_can_own_them() {
        assert_eq!(
            Key::parse("Cmd+O"),
            Some(Key { chars: "o".into(), mods: CMD })
        );
        assert_eq!(
            Key::parse("Shift+Cmd+S"),
            Some(Key { chars: "s".into(), mods: SHIFT | CMD })
        );
        // F5 is U+F708, the fifth function key.
        assert_eq!(Key::parse("F5"), Some(Key { chars: "\u{F708}".into(), mods: 0 }));
        assert_eq!(
            Key::parse("Shift+F5"),
            Some(Key { chars: "\u{F708}".into(), mods: SHIFT })
        );
        assert_eq!(Key::parse("Cmd+Enter"), Some(Key { chars: "\r".into(), mods: CMD }));
        // A bare letter would take the key from every text field.
        for bare in ["W", "E", "R", "X", "F", "Shift+W", "Alt+F", ""] {
            assert_eq!(Key::parse(bare), None, "{bare}");
        }
        assert_eq!(Key::parse("Cmd+Nonsense"), None);
        assert_eq!(Key::parse("Hyper+A"), None);
        assert_eq!(Key::parse("F13"), None);
    }

    #[test]
    fn modifiers_map_to_the_appkit_flags() {
        let all = Key { chars: "a".into(), mods: SHIFT | CTRL | ALT | CMD };
        assert_eq!(all.appkit_mask(), (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20));
        assert_eq!(Key { chars: "a".into(), mods: CMD }.appkit_mask(), 1 << 20);
        assert_eq!(Key { chars: "a".into(), mods: 0 }.appkit_mask(), 0);
    }

    /// Every command of a menu bar menu is in that menu once, under its
    /// one label; nothing of another menu is.
    #[test]
    fn every_menu_bar_command_is_in_its_menu_once() {
        let app = App::new();
        let menus = menus(&app);
        let all = items(&menus);
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (menu, item) in &all {
            let Entry::Def(d) = item.entry else { continue };
            assert_eq!(d.menu.title(), *menu, "{}", d.id);
            assert_eq!(item.title, d.label, "{}", d.id);
            *seen.entry(d.id).or_default() += 1;
        }
        for d in catalogue::CATALOGUE.iter().filter(|d| d.menu.native() && !matches!(d.run, Run::Methods(_))) {
            assert_eq!(seen.get(d.id), Some(&1), "{}", d.id);
        }
        for &window in WindowItem::ALL {
            let d = window.def();
            assert!(!d.menu.native() || seen.get(d.id) == Some(&1), "{}", d.id);
        }
    }

    #[test]
    fn the_bar_has_the_owners_menus_and_quit_is_the_apps() {
        let app = App::new();
        let menus = menus(&app);
        let titles: Vec<_> = menus.iter().map(|m| m.title).collect();
        assert_eq!(titles, [crate::brand::PRODUCT, "File", "Edit", "View", "Go", "Game", "Tools", "Window", "Help"]);
        let all = items(&menus);
        let menu_of = |id: &str| all.iter().find(|(_, i)| i.entry.id() == Some(id)).map(|(m, _)| *m);
        assert_eq!(menu_of("quit"), Some(crate::brand::PRODUCT));
        // About opens ick's own window (`ui::about`) on every host, not
        // AppKit's panel.
        assert_eq!(menu_of("about"), Some(crate::brand::PRODUCT));
        let about = all.iter().find(|(_, i)| i.entry.id() == Some("about")).unwrap();
        assert!(matches!(about.1.entry.run(), Some(Run::Window(WindowItem::About))));
        // File owns open, save, export and Close scenario.
        for id in ["open-source", "save", "export-map", "close-scenario"] {
            assert_eq!(menu_of(id), Some("File"), "{id}");
        }
        // File > Sources: Games and Imports, a section between rules.
        for id in ["games", "imports"] {
            assert_eq!(menu_of(id), Some("File"), "{id}");
        }
        // Game > Inspect: the running game's pages and VR.
        for id in ["engine-session", "engine-rendering", "engine-objects", "engine-vr"] {
            assert_eq!(menu_of(id), Some("Game"), "{id}");
        }
        // Go owns Home, the history and the tab moves.
        for id in ["home", "back", "forward", "next-tab", "previous-tab"] {
            assert_eq!(menu_of(id), Some("Go"), "{id}");
        }
        // The layout moved from the cut Workspace menu to View.
        for id in ["lock-layout", "side-panel", "dock-side", "reset-layout"] {
            assert_eq!(menu_of(id), Some("View"), "{id}");
        }
        let clip: Vec<_> = all
            .iter()
            .filter(|(m, i)| *m == "Edit" && matches!(i.entry.run(), Some(Run::Clip(_))))
            .map(|(_, i)| i.title.as_str())
            .collect();
        assert_eq!(clip, ["Cut", "Copy", "Paste"]);
        // Window keeps the system's three; the panels are View's.
        let window: Vec<_> = all.iter().filter(|(m, _)| *m == "Window").collect();
        assert_eq!(window.len(), 3);
        assert!(window.iter().all(|(_, i)| matches!(i.entry.run(), Some(Run::System(_)))));
        let panels = all.iter().filter(|(m, i)| *m == "View" && matches!(i.entry, Entry::Panel(_))).count();
        assert_eq!(panels, Panel::ALL.iter().filter(|p| p.closable()).count());
        // The submenus of File and View.
        let file = menus.iter().find(|m| m.title == "File").unwrap();
        let subs: Vec<&str> = file
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Submenu(t, _) => Some(*t),
                _ => None,
            })
            .collect();
        assert_eq!(subs, ["New", "Open", "Import", "Export"]);
    }

    #[test]
    fn commands_carry_their_shortcuts_and_the_text_keys_stay_in_the_window() {
        let app = App::new();
        let menus = menus(&app);
        let all = items(&menus);
        let key_of = |id: &str| all.iter().find(|(_, i)| i.entry.id() == Some(id)).and_then(|(_, i)| i.key.clone());
        assert_eq!(key_of("open-source"), Some(Key { chars: "o".into(), mods: CMD }));
        assert_eq!(key_of("command-bar"), Some(Key { chars: "k".into(), mods: CMD }));
        assert_eq!(key_of("play"), Some(Key { chars: "\u{F708}".into(), mods: 0 }));
        assert_eq!(key_of("light-lens"), Some(Key { chars: "l".into(), mods: SHIFT | CMD }));
        assert!(key_of("save").is_some() && key_of("quit").is_some() && key_of("home").is_some());
        // The keys that read the focused panel, or mean another thing
        // while typing, are the window's.
        for id in ["undo", "redo", "cut", "copy", "paste", "duplicate", "delete", "export-map", "back", "preview-in-game"] {
            assert_eq!(key_of(id), None, "{id}");
        }
        // No bare letter is ever a key equivalent.
        for (_, item) in &all {
            if let Some(key) = &item.key {
                let function = key.chars.chars().next().is_some_and(|c| ('\u{F704}'..='\u{F70F}').contains(&c));
                assert!(function || key.mods & (CMD | CTRL) != 0, "{}", item.title);
            }
        }
    }

    #[test]
    fn two_items_never_share_a_key_equivalent() {
        let app = App::new();
        let menus = menus(&app);
        let mut seen = Vec::new();
        for (_, item) in items(&menus) {
            if let Some(key) = &item.key {
                assert!(!seen.contains(key), "{} repeats a key", item.title);
                seen.push(key.clone());
            }
        }
    }

    /// Undo and Redo's words follow the owner they act on, as the Edit
    /// command reports it (`MenuItem::title`), frame by frame; every other
    /// item keeps its label.
    #[test]
    fn undo_and_redo_titles_follow_their_owner() {
        use scenario_edit::{BlockKind, Command, Value, fixture};
        let t = crate::app::shell_tests::Temp::new("menu-titles");
        let path = t.0.join("example.map");
        std::fs::write(&path, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(path));
        let flat = flat(&menus(&app));
        let entry = |id: &str| *flat.iter().find(|e| e.id() == Some(id)).unwrap();
        let (undo, redo) = (entry("undo"), entry("redo"));
        let titles = |app: &App| (shown_title(app, undo), shown_title(app, redo));
        let follows = |app: &App| {
            assert_eq!(shown_title(app, undo), MenuCommand::Undo.item(app).title());
            assert_eq!(shown_title(app, redo), MenuCommand::Redo.item(app).title());
            for &e in &flat {
                if !matches!(e.run(), Some(Run::Command(_))) {
                    assert_eq!(shown_title(app, e), title(e));
                }
            }
        };

        follows(&app);
        assert_eq!(titles(&app), ("Undo".to_owned(), "Redo".to_owned()));
        app.session
            .apply(Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([9.0, 3.0, 3.0])))
            .unwrap();
        follows(&app);
        assert_eq!(titles(&app), ("Undo in example".to_owned(), "Redo".to_owned()));
        app.dispatch(Action::Undo);
        follows(&app);
        assert_eq!(titles(&app), ("Undo".to_owned(), "Redo in example".to_owned()));
    }

    #[test]
    fn a_pick_is_the_index_of_the_item_in_menu_order() {
        let app = App::new();
        let menus = menus(&app);
        let flat = flat(&menus);
        assert_eq!(flat.len(), items(&menus).len());
        for (i, (_, item)) in items(&menus).into_iter().enumerate() {
            assert_eq!(flat[i].id(), item.entry.id(), "{}", item.title);
            assert_eq!(title(flat[i]), item.title);
        }
    }

    /// An off row always says why, in real words: every system menu row
    /// and every catalogue row (the menu bar's, the ribbons', the command
    /// bar's), with no scenario open and with one.
    #[test]
    fn native_rows_say_why_when_off() {
        let t = crate::app::shell_tests::Temp::new("menu-why");
        let path = t.0.join("example.map");
        std::fs::write(&path, scenario_edit::fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let says = |what: &str, why: Option<String>| {
            if let Some(why) = why {
                assert!(!why.trim().is_empty(), "{what} is off with an empty reason");
                assert!(!why.contains("Not available"), "{what} is off with no real reason: {why}");
            }
        };
        let mut seen_off = 0;
        for opened in [false, true] {
            if opened {
                app.dispatch(Action::OpenSource(path.clone()));
            }
            for entry in flat(&menus(&app)) {
                // A window item's reason is `Studio::item_off`'s, which
                // this state stands in for.
                let state = state_of(&app, entry, |_| (Some("Open an ick window to choose files"), false));
                assert_eq!(state.enabled, state.why.is_none(), "{}", title(entry));
                seen_off += usize::from(!state.enabled);
                says(&title(entry), state.why);
                if let Some(Run::Command(c)) = entry.run() {
                    let item = c.item(&app);
                    assert_eq!(item.action.is_none(), item.off.is_some(), "{} runs exactly when it has no reason", title(entry));
                }
            }
            for d in catalogue::CATALOGUE.iter() {
                says(d.id, catalogue::off(&app, d));
            }
        }
        assert!(seen_off > 0, "a fresh window has rows that are off");
        // The examples the owner named: Maps > Forge and Lightmaps.
        let fresh = App::new();
        for id in ["forge", "lightmaps"] {
            let d = catalogue::find(id).unwrap();
            assert!(catalogue::off(&fresh, d).is_some_and(|w| w.starts_with("Open a")), "{id} says why with no scenario");
        }
    }
}
