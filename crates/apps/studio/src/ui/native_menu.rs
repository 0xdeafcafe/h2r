//! The menu bar as the system draws it (macOS; docs/apps/studio/native-menu.md).
//! [`menus`] lists the menus from the same commands the window's menu bar
//! runs (`menu_commands`, `app::commands`); `appkit` builds them as an
//! NSMenu, and a pick comes back as the index of its [`Entry`], run by the
//! code that runs the window's item. The model is plain data, so it is
//! tested on every host.

use dear_imgui_rs::Ui;

use super::{Studio, interact};
use crate::app::commands::MenuCommand;
use crate::app::commands::menu_bar::WindowItem;
use crate::app::dock::Panel;
use crate::app::rules_view::RulesViewCommand;
use crate::app::shortcuts::{self, Command as K};
use crate::app::{Action, App};

#[cfg(target_os = "macos")]
mod appkit;
#[cfg(not(target_os = "macos"))]
mod appkit {
    //! Other hosts draw the menus in the window.
    use super::{Menu, State};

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

/// What the system's own menu items do, with no help from Studio.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Std {
    About,
    Hide,
    HideOthers,
    ShowAll,
    Minimize,
    Zoom,
    BringAllToFront,
}

/// What a menu item runs: a window item or command (as the window's menu
/// bar does), or one of the system's own.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Window(WindowItem),
    Command(MenuCommand),
    /// Cut, copy and paste, for the panel that had the keys.
    Clip(K),
    #[cfg_attr(not(all(feature = "rules-web", target_os = "macos")), allow(dead_code))]
    RulesFind,
    #[cfg_attr(not(all(feature = "rules-web", target_os = "macos")), allow(dead_code))]
    RulesSelectAll,
    Home,
    Review,
    /// The Chat in the Console (`ui/console/chat.rs`).
    Chat,
    CheatSheet,
    Std(Std),
    /// The window's layout: reset it, show or hide a panel.
    Dock(DockItem),
}

/// What a Window menu row of the dock does (`app::dock`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DockItem {
    Reset,
    Panel(Panel),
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

/// Whether an item is on, and whether it shows a check.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct State {
    pub enabled: bool,
    pub checked: bool,
}

/// Entries whose keys stay with the window: what they do depends on the
/// panel or text field that has the keyboard, which the window's own
/// shortcut handling knows (`Studio::clip_command`, the Scene's list).
fn keeps_key_in_window(entry: Entry) -> bool {
    match entry {
        Entry::Clip(_) | Entry::Std(_) | Entry::RulesFind | Entry::RulesSelectAll => true,
        // The key reads the shown surface; the menu item is the map's.
        Entry::Window(WindowItem::ExportMap) => true,
        Entry::Command(c) => matches!(
            c,
            MenuCommand::Undo
                | MenuCommand::Redo
                | MenuCommand::Duplicate
                | MenuCommand::Delete
                | MenuCommand::SnapToGround
        ),
        _ => false,
    }
}

fn key_text(app: &App, entry: Entry) -> String {
    match entry {
        Entry::Window(item) => item.info().3.to_owned(),
        Entry::Command(c) => c.item(app).shortcut,
        Entry::Clip(c) => shortcuts::text(c),
        Entry::RulesSelectAll => "Cmd+A".into(),
        Entry::RulesFind => shortcuts::text(K::Find),
        Entry::Home => shortcuts::text(K::Home),
        Entry::CheatSheet => shortcuts::text(K::CheatSheet),
        Entry::Review | Entry::Chat | Entry::Std(_) | Entry::Dock(_) => String::new(),
    }
}

fn title(app: &App, entry: Entry) -> String {
    match entry {
        Entry::Window(item) => item.info().2.to_owned(),
        Entry::Command(c) => c.item(app).title(),
        Entry::RulesFind => "Find".to_owned(),
        Entry::RulesSelectAll => "Select All".to_owned(),
        Entry::Clip(K::Cut) => "Cut".to_owned(),
        Entry::Clip(K::Copy) => "Copy".to_owned(),
        Entry::Clip(_) => "Paste".to_owned(),
        Entry::Home => "Here".to_owned(),
        Entry::Review => "Review".to_owned(),
        Entry::Chat => "Chat".to_owned(),
        Entry::Dock(DockItem::Reset) => "Reset layout".to_owned(),
        Entry::Dock(DockItem::Panel(p)) => p.label().to_owned(),
        Entry::CheatSheet => "Keyboard shortcuts".to_owned(),
        Entry::Std(Std::About) => "About Studio".to_owned(),
        Entry::Std(Std::Hide) => "Hide Studio".to_owned(),
        Entry::Std(Std::HideOthers) => "Hide Others".to_owned(),
        Entry::Std(Std::ShowAll) => "Show All".to_owned(),
        Entry::Std(Std::Minimize) => "Minimize".to_owned(),
        Entry::Std(Std::Zoom) => "Zoom".to_owned(),
        Entry::Std(Std::BringAllToFront) => "Bring All to Front".to_owned(),
    }
}

/// The menus, in the bar's order: Studio, File, Edit, View, Game, Window,
/// Help.
pub(super) fn menus(app: &App) -> Vec<Menu> {
    use WindowItem as W;
    let item = |entry: Entry| {
        let key = if keeps_key_in_window(entry) {
            None
        } else {
            Key::parse(&key_text(app, entry))
        };
        Row::Item(Item { entry, title: title(app, entry), key })
    };
    let win = |w: WindowItem| item(Entry::Window(w));
    let cmd = |c: MenuCommand| item(Entry::Command(c));
    let sys = |s: Std| item(Entry::Std(s));
    let clip = |c: K| item(Entry::Clip(c));
    let sep = || Row::Separator;
    vec![
        Menu {
            title: "Studio",
            rows: vec![
                sys(Std::About),
                sep(),
                sys(Std::Hide),
                sys(Std::HideOthers),
                sys(Std::ShowAll),
                sep(),
                cmd(MenuCommand::Quit),
            ],
        },
        Menu {
            title: "File",
            rows: vec![
                win(W::NewMap),
                win(W::NewAsset),
                win(W::OpenSource),
                win(W::OpenFolder),
                win(W::OpenPackage),
                win(W::DeviceBuilds),
                sep(),
                cmd(MenuCommand::Save),
                win(W::ExportMap),
                win(W::ExportHud),
                win(W::CloseScenario),
                sep(),
                win(W::ImportMesh),
                win(W::ReplaceStructure),
                win(W::ExportStructure),
                sep(),
                win(W::ImportPng),
                win(W::ExportPng),
                win(W::OpenPlaylist),
                win(W::ExportPlaylist),
            ],
        },
        Menu {
            title: "Edit",
            rows: vec![
                cmd(MenuCommand::Undo),
                cmd(MenuCommand::Redo),
                sep(),
                clip(K::Cut),
                clip(K::Copy),
                clip(K::Paste),
                #[cfg(all(feature = "rules-web", target_os = "macos"))]
                item(Entry::RulesSelectAll),
                #[cfg(all(feature = "rules-web", target_os = "macos"))]
                item(Entry::RulesFind),
                sep(),
                cmd(MenuCommand::Duplicate),
                cmd(MenuCommand::Delete),
                cmd(MenuCommand::SnapToGround),
                sep(),
                win(W::CommandBar),
                win(W::QuickOpen),
                sep(),
                cmd(MenuCommand::AllowGrowth),
                cmd(MenuCommand::AllowUnverifiedGeometry),
            ],
        },
        Menu {
            title: "View",
            rows: vec![
                cmd(MenuCommand::FrameAll),
                cmd(MenuCommand::FocusSelected),
                sep(),
                win(W::Move),
                win(W::Rotate),
                win(W::Scale),
                win(W::Local),
                win(W::SnapGrid),
                win(W::SnapAngles),
                win(W::SlideGround),
                cmd(MenuCommand::Overlay),
                win(W::LightLens),
                sep(),
                item(Entry::Home),
                item(Entry::Review),
                item(Entry::Chat),
            ],
        },
        Menu {
            title: "Game",
            rows: vec![
                win(W::Play),
                win(W::Stop),
                sep(),
                win(W::PauseEditing),
                win(W::GameAudio),
                win(W::AimSelect),
                win(W::Pause),
                win(W::Resume),
                win(W::Step),
                win(W::Edit),
            ],
        },
        Menu {
            title: "Window",
            rows: [sys(Std::Minimize), sys(Std::Zoom), sep(), sys(Std::BringAllToFront), sep(), item(Entry::Dock(DockItem::Reset))]
                .into_iter()
                .chain([sep()])
                .chain(Panel::ALL.into_iter().filter(|p| p.closable()).map(|p| item(Entry::Dock(DockItem::Panel(p)))))
                .collect(),
        },
        Menu { title: "Help", rows: vec![item(Entry::CheatSheet)] },
    ]
}

/// Every item's entry, in order: the index is the item's tag in the system
/// menu and what a pick answers with.
pub(super) fn flat(menus: &[Menu]) -> Vec<Entry> {
    menus
        .iter()
        .flat_map(|m| m.rows.iter())
        .filter_map(|row| match row {
            Row::Item(item) => Some(item.entry),
            Row::Separator => None,
        })
        .collect()
}

impl Studio {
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

    fn native_state(&self, app: &App, entry: Entry) -> State {
        let (enabled, checked) = match entry {
            Entry::Window(item) => (self.item_enabled(item, app), self.item_checked(item, app)),
            Entry::Command(c) => {
                let checked = match c {
                    MenuCommand::AllowGrowth => app.session.allow_growth(),
                    MenuCommand::AllowUnverifiedGeometry => app.modeling.allow_unverified,
                    MenuCommand::Overlay => app.overlay_shown(),
                    _ => false,
                };
                (c.item(app).action.is_some(), checked)
            }
            Entry::RulesFind | Entry::RulesSelectAll => (false, false),
            Entry::Home => (true, app.frame.chain.cursor.is_none()),
            Entry::Review => (true, self.show_review),
            Entry::Chat => (true, self.console.chat_open()),
            Entry::Dock(DockItem::Panel(p)) => (p.closable(), app.panel_open(p)),
            Entry::Dock(_) => (true, false),
            Entry::Clip(_) | Entry::CheatSheet | Entry::Std(_) => (true, false),
        };
        State { enabled, checked }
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
                    let command = match entry {
                        Entry::Command(MenuCommand::Save) => RulesViewCommand::Save,
                        Entry::Command(MenuCommand::Undo) => RulesViewCommand::Undo,
                        Entry::Command(MenuCommand::Redo) => RulesViewCommand::Redo,
                        Entry::RulesFind => RulesViewCommand::Find,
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

    fn run_native(&mut self, ui: &Ui, app: &mut App, entry: Entry, actions: &mut Vec<Action>) {
        match entry {
            Entry::Window(item) => self.run_window_item(item, app, actions),
            Entry::Command(c) => actions.extend(c.item(app).action),
            Entry::Clip(command) => {
                let context = interact::context();
                actions.extend(self.clip_command(ui, app, command, context));
            }
            // Here: the chain back to its first link; nothing closes.
            Entry::Home => app.frame.chain.restore(None),
            Entry::Review => self.show_review = !self.show_review,
            Entry::Chat => self.toggle_chat(),
            Entry::CheatSheet => interact::toggle_sheet(),
            Entry::Dock(DockItem::Reset) => app.reset_layout(),
            Entry::Dock(DockItem::Panel(p)) => app.toggle_panel(p),
            // The system runs these itself.
            Entry::Std(_) | Entry::RulesFind | Entry::RulesSelectAll => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(menus: &[Menu]) -> Vec<(&'static str, &Item)> {
        menus
            .iter()
            .flat_map(|m| {
                m.rows.iter().filter_map(move |row| match row {
                    Row::Item(item) => Some((m.title, item)),
                    Row::Separator => None,
                })
            })
            .collect()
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

    #[test]
    fn every_window_command_is_in_exactly_one_menu_under_its_own_group() {
        let app = App::new();
        let menus = menus(&app);
        let all = items(&menus);
        for &window in WindowItem::ALL {
            let found: Vec<_> = all
                .iter()
                .filter(|(_, item)| matches!(item.entry, Entry::Window(w) if w == window))
                .collect();
            assert_eq!(found.len(), 1, "{}", window.info().0);
            let (menu, item) = found[0];
            assert_eq!(item.title, window.info().2);
            // The command table's own group names the menu; the Game
            // commands are the Game menu's.
            let expected = match window.info().1 {
                "View / Game" => "Game",
                other => other,
            };
            assert_eq!(*menu, expected, "{}", window.info().0);
        }
    }

    #[test]
    fn the_bar_has_the_app_edit_and_window_menus_and_quit_is_the_apps() {
        let app = App::new();
        let menus = menus(&app);
        let titles: Vec<_> = menus.iter().map(|m| m.title).collect();
        assert_eq!(titles, ["Studio", "File", "Edit", "View", "Game", "Window", "Help"]);
        let all = items(&menus);
        let quit = all
            .iter()
            .find(|(_, i)| matches!(i.entry, Entry::Command(MenuCommand::Quit)))
            .unwrap();
        assert_eq!(quit.0, "Studio");
        let clip: Vec<_> = all
            .iter()
            .filter(|(m, i)| *m == "Edit" && matches!(i.entry, Entry::Clip(_)))
            .map(|(_, i)| i.title.as_str())
            .collect();
        assert_eq!(clip, ["Cut", "Copy", "Paste"]);
        let window: Vec<_> = all.iter().filter(|(m, _)| *m == "Window").collect();
        let system = window.iter().filter(|(_, i)| matches!(i.entry, Entry::Std(_))).count();
        assert_eq!(system, 3);
        // The layout: Reset, and every panel that can hide (no presets).
        let dock: Vec<&str> = window
            .iter()
            .filter(|(_, i)| matches!(i.entry, Entry::Dock(_)))
            .map(|(_, i)| i.title.as_str())
            .collect();
        assert_eq!(dock.len(), 1 + Panel::ALL.iter().filter(|p| p.closable()).count());
        assert_eq!(dock[0], "Reset layout");
        assert!(!dock.contains(&"World") && !dock.iter().any(|t| t.ends_with(" layout") && *t != "Reset layout"));
        assert!(dock.contains(&"Scenario tags") && dock.contains(&"Outliner") && dock.contains(&"Console"));
    }

    #[test]
    fn commands_carry_their_shortcuts_and_the_text_keys_stay_in_the_window() {
        let app = App::new();
        let menus = menus(&app);
        let all = items(&menus);
        let key_of = |want: fn(&Entry) -> bool| {
            all.iter().find(|(_, i)| want(&i.entry)).and_then(|(_, i)| i.key.clone())
        };
        assert_eq!(
            key_of(|e| matches!(e, Entry::Window(WindowItem::OpenSource))),
            Some(Key { chars: "o".into(), mods: CMD })
        );
        assert_eq!(
            key_of(|e| matches!(e, Entry::Window(WindowItem::CommandBar))),
            Some(Key { chars: "k".into(), mods: CMD })
        );
        assert_eq!(
            key_of(|e| matches!(e, Entry::Window(WindowItem::Play))),
            Some(Key { chars: "\u{F708}".into(), mods: 0 })
        );
        assert!(key_of(|e| matches!(e, Entry::Command(MenuCommand::Save))).is_some());
        assert!(key_of(|e| matches!(e, Entry::Command(MenuCommand::Quit))).is_some());
        // The keys that read the focused panel are the window's.
        for (_, item) in &all {
            let owned_by_window = matches!(
                item.entry,
                Entry::Clip(_)
                    | Entry::Std(_)
                    | Entry::Window(WindowItem::ExportMap)
                    | Entry::Command(
                        MenuCommand::Undo
                            | MenuCommand::Redo
                            | MenuCommand::Duplicate
                            | MenuCommand::Delete
                            | MenuCommand::SnapToGround
                    )
            );
            assert!(!owned_by_window || item.key.is_none(), "{}", item.title);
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

    #[test]
    fn a_pick_is_the_index_of_the_item_in_menu_order() {
        let app = App::new();
        let menus = menus(&app);
        let flat = flat(&menus);
        assert_eq!(flat.len(), items(&menus).len());
        for (i, (_, item)) in items(&menus).into_iter().enumerate() {
            assert!(
                std::mem::discriminant(&flat[i]) == std::mem::discriminant(&item.entry),
                "{}",
                item.title
            );
            assert_eq!(title(&app, flat[i]), item.title);
        }
    }
}
