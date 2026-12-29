//! The menu bar (docs/apps/studio/native-menu.md): the window's own row
//! (`Studio::menu_row`), and the system's too on macOS. [`menus`]
//! lists the menus from the command catalogue
//! (`app::commands::catalogue`): every command of a menu bar menu, under
//! its one label and key, in its group (a submenu or a section between
//! rules). `appkit` builds them as an NSMenu, and a pick comes back as
//! the index of its [`Entry`], run by the code the window's rows, the
//! command pane and `shell.menu` run. The model is plain data, so it is
//! tested on every host.

use dear_imgui_rs::{Io, Ui};

use self::choice::{Choice, Live};
use super::kit::icon::Icon;
use super::kit::menu::MenuRow;
use super::kit::tips::Bound;
use super::play::launch_options::{SKILL, bot_choices, run_bots};
use super::{Studio, interact, kit, play_on};
use crate::app::commands::MenuCommand;
use crate::app::commands::catalogue::{self, Bind, Def, Menu as Place, Run, SUBMENUS};
#[cfg(target_os = "macos")]
use crate::app::commands::catalogue::System as Std;
use crate::app::commands::menu_bar::{ACCOUNT, WindowItem};
use crate::app::rules_view::RulesViewCommand;
use crate::app::shortcuts::{self, Chord, Command as K, Context, Typing};
use crate::app::{Action, App};

pub(super) mod choice;
#[cfg(target_os = "macos")]
mod appkit;
#[cfg(not(target_os = "macos"))]
mod appkit {
    //! Other hosts draw the menus in the window.
    use super::{Menu, Pick, State};

    pub(super) fn name_process() {}
    pub(super) fn appearance(_: crate::theme::Theme) {}
    pub(super) fn install(_menus: &[Menu]) -> bool {
        false
    }
    pub(super) fn sync(_states: &[State], _rules_front: bool) {}
    pub(super) fn set_rules_focus(_focused: bool) {}
    pub(super) fn take_picks() -> Vec<Pick> {
        Vec::new()
    }
    pub(super) fn has_picks() -> bool {
        false
    }
}

/// What a menu item runs: a command of the catalogue, the Rules spike's
/// own Find and Select All, a pane of the current page, or a row of Play on
/// or Bots by its place in [`choice::Live`].
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Def(&'static Def),
    RulesFind,
    RulesSelectAll,
    Pane { id: &'static str, words: &'static str },
    Live(usize),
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

/// The command Play on and Bots stand before.
const AFTER_LIVE: &str = "play-headset";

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

/// How an item of the system's menu was picked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) enum By {
    /// The item itself: with the mouse, or with Return in the open menu.
    Item,
    /// Its key equivalent; `again` while it is held.
    Key { again: bool },
}

impl By {
    /// What a key pressed as the item was picked says. `held` and `wants`
    /// are the modifiers held and the item's own, as NSEventModifierFlags,
    /// and `code` is the key's virtual key code. In an open menu Return,
    /// Enter and Space pick the row that is lit.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn pressed(held: usize, wants: usize, code: u16, again: bool) -> By {
        const CMD_OR_CTRL: usize = (1 << 20) | (1 << 18);
        const RETURN: u16 = 36;
        const SPACE: u16 = 49;
        const ENTER: u16 = 76;
        let lit = matches!(code, RETURN | SPACE | ENTER) && held & CMD_OR_CTRL == 0;
        if lit || held & wants != wants { By::Item } else { By::Key { again } }
    }
}

/// An item of the system's menu, picked since the last frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Pick {
    pub tag: usize,
    /// The Rules editor had the keys: its model answers.
    pub rules: bool,
    pub by: By,
}

/// Who a pick is handed to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Handed {
    Item,
    /// The page in front, as the chord it has its own row for.
    Page(Chord),
    /// No one: the page's key is held, and it has had the press.
    Nobody,
}

/// Who `entry`, picked `by`, is handed to with the page's keys at `front`
/// and what is typed in there. `None` is the game, the Rules editor or
/// another window having them: the menu keeps its own.
fn handed(entry: Entry, by: By, front: Option<(Context, Typing)>) -> Handed {
    let (By::Key { again }, Some((front, typing)), Entry::Def(d)) = (by, front, entry) else {
        return Handed::Item;
    };
    let row = match d.key {
        Bind::None => None,
        Bind::Shell(k) => shortcuts::shell_row(k),
        Bind::Panel(label) => shortcuts::panel_row(label),
    };
    if interact::recording() && let Some(row) = row {
        return if again { Handed::Nobody } else { Handed::Page(row.chord) };
    }
    match row.filter(|row| shortcuts::claims(front, typing, row)) {
        None => Handed::Item,
        Some(_) if again => Handed::Nobody,
        Some(row) => Handed::Page(row.chord),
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

/// A row whose device was taken away since the menu was made.
const GONE: &str = "It is not there any more";
const SOURCE_ONLY: &str = "Click into a script to use this command";

/// Entries whose keys stay with the window: what they do depends on the
/// panel or text field that has the keyboard, which the window's own
/// shortcut handling knows (`Studio::clip_command`, the Scene's list), or
/// the key means something else while typing (Cmd+Enter in the command
/// bar opens a tag in a new tab).
fn keeps_key_in_window(entry: Entry) -> bool {
    match entry {
        Entry::RulesFind | Entry::RulesSelectAll => true,
        Entry::Pane { .. } | Entry::Live(_) => false,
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
        ) || matches!(d.id, "preview-in-game" | "rebuild-game"),
    }
}

/// An entry's key as the menus write it: its catalogue row's, from the
/// shortcut table.
fn key_text(entry: Entry) -> String {
    match entry {
        Entry::Def(d) => d.shortcut(),
        Entry::RulesSelectAll => "Cmd+A".into(),
        Entry::RulesFind => shortcuts::text(K::Find),
        Entry::Pane { .. } | Entry::Live(_) => String::new(),
    }
}

/// The keys a command's row shows.
pub(super) fn bound(d: &Def) -> Bound {
    match d.key {
        Bind::None => Bound::None,
        Bind::Shell(k) => Bound::Shell(k),
        Bind::Panel(label) => Bound::Panel(label),
    }
}

/// A command's one icon, shared by its menu and the command pane.
pub(super) fn picture(id: &str) -> Option<Icon> {
    catalogue::find(id).and_then(|d| d.icon)
}

/// Dynamic rows have no catalogue definition.
fn entry_icon(entry: Entry) -> Option<Icon> {
    match entry {
        Entry::Def(d) => picture(d.id),
        Entry::RulesSelectAll => Some(Icon::Marquee),
        // The command pane has the glass, and one pane is like another.
        Entry::RulesFind | Entry::Pane { .. } | Entry::Live(_) => None,
    }
}

/// Pictures for group rows in the window's menus. A gear is Settings and
/// nothing else, and a group no icon says plainly has none.
fn group_icon(title: &str) -> Option<Icon> {
    Some(match title {
        "New" => Icon::New,
        "Open" => Icon::Open,
        "Import" => Icon::Download,
        "Export" => Icon::Upload,
        "Snapping" => Icon::Snap,
        "Layout" => Icon::Split,
        "Materials" => Icon::Material,
        "Theme" => Icon::Colour,
        "Land" => Icon::Ground,
        "People and events" => Icon::Squad,
        "Control" => Icon::Controller,
        "Live editing" => Icon::Paint,
        "Running game" => Icon::Level,
        "Game types" => Icon::Rules,
        "Inspect" => Icon::Search,
        _ => return None,
    })
}

fn title(entry: Entry) -> String {
    match entry {
        Entry::Def(d) => d.label.to_owned(),
        Entry::RulesFind => "Find".to_owned(),
        Entry::RulesSelectAll => "Select All".to_owned(),
        Entry::Pane { words, .. } => words.to_owned(),
        // Its words are its choice's ([`live_state`]).
        Entry::Live(_) => String::new(),
    }
}

fn code_command(entry: Entry) -> Option<kit::code::Command> {
    use kit::code::Command as Code;
    Some(match entry.run() {
        Some(Run::Command(MenuCommand::Undo)) => Code::Undo,
        Some(Run::Command(MenuCommand::Redo)) => Code::Redo,
        Some(Run::Clip(K::Cut)) => Code::Cut,
        Some(Run::Clip(K::Copy)) => Code::Copy,
        Some(Run::Clip(K::Paste)) => Code::Paste,
        _ if matches!(entry, Entry::RulesFind) => Code::Find,
        _ if matches!(entry, Entry::RulesSelectAll) => Code::SelectAll,
        _ => return None,
    })
}

/// An item's words this frame: Undo and Redo name the owner they act on
/// while they can run (`MenuItem::title`), the rest are their label.
fn shown_title(app: &App, entry: Entry) -> String {
    if let Entry::Def(d) = entry && let Some(view) = catalogue::reference_view(app, d) {
        return view.words().0.to_owned();
    }
    match entry.run() {
        Some(Run::Command(c)) => c.item(app).title(),
        _ => title(entry),
    }
}

/// The rows of Play on and Bots as they are now. The bots are off altogether
/// where the next start has none to choose, and `bots_off` says why.
fn live_of(app: &App, play: &crate::play::Play, bots_off: Option<&'static str>) -> Live {
    let mut bots = bot_choices(play);
    if bots_off.is_some() {
        for c in bots.iter_mut().flatten() {
            c.off = bots_off.map(str::to_owned);
        }
    }
    Live { play_on: play_on::choices(app), bots }
}

/// How a row of Play on or Bots is now.
fn live_state(choice: Option<&Choice>) -> State {
    choice.map_or_else(
        || State { why: Some(GONE.to_owned()), ..State::default() },
        |c| State { enabled: c.off.is_none(), checked: c.on == Some(true), title: c.title(), why: c.off.clone() },
    )
}

/// An entry's [`State`]: `window` answers a window item's reason and mark.
/// An entry is off exactly when it has a reason, so an off row always
/// says why (`native_rows_say_why_when_off`).
fn state_of(app: &App, entry: Entry, window: impl Fn(WindowItem) -> (Option<&'static str>, bool)) -> State {
    let (why, checked) = match entry {
        Entry::Def(d) => match d.run {
            Run::Window(item) => {
                let (why, checked) = window(item);
                (catalogue::reference_off(app, d).or(why).map(str::to_owned), checked)
            }
            Run::Command(c) => {
                (c.item(app).off.map(str::to_owned), catalogue::on(app, d).unwrap_or(false))
            }
            Run::Clip(_) | Run::System(_) => (None, false),
            _ => (catalogue::off(app, d), catalogue::current(app, d)),
        },
        Entry::RulesFind | Entry::RulesSelectAll => (Some(SOURCE_ONLY.to_owned()), false),
        Entry::Pane { id, .. } => {
            let pane = app.frame.panes.seen.iter().find(|pane| pane.id == id);
            let why = pane.is_none().then(|| "This pane belongs to another page".to_owned());
            (why, pane.is_some_and(|pane| pane.rect.is_some()))
        }
        Entry::Live(_) => (Some(GONE.to_owned()), false),
        // The game link and the choice of campaign or round belong to the window.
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
    menus(app, &Live::default())
        .into_iter()
        .map(|m| {
            let mut out = Vec::new();
            subs(&m.rows, &mut out);
            (m.title, out)
        })
        .collect()
}

/// An entry's row, with its label and key.
fn item(entry: Entry) -> Row {
    let key = if keeps_key_in_window(entry) { None } else { Key::parse(&key_text(entry)) };
    Row::Item(Item { entry, title: title(entry), key })
}

/// The menus, in the bar's order (`catalogue::Menu::ALL`), each its
/// [`rows`], with `live` in Game.
pub(super) fn menus(app: &App, live: &Live) -> Vec<Menu> {
    Place::ALL.into_iter().map(|menu| {
        let mut rows = rows(menu, live);
        if menu == Place::Window && !app.frame.panes.seen.is_empty() {
            rows.push(Row::Separator);
            rows.extend(app.frame.panes.seen.iter().map(|p| item(Entry::Pane { id: p.id, words: p.words })));
        }
        Menu { title: menu.title(), rows }
    }).collect()
}

/// Only a change of panes needs a new NSMenu. Changing which pane is
/// visible only changes the checks, which sync updates in place.
fn same_panes(entries: &[Entry], app: &App) -> bool {
    let installed = entries.iter().filter_map(|e| match *e {
        Entry::Pane { id, words } => Some((id, words)),
        _ => None,
    });
    installed.eq(app.frame.panes.seen.iter().map(|p| (p.id, p.words)))
}

/// Play on and Bots as the system's bar has them. A [`choice::Live`] with no
/// rows has neither.
fn live_rows(live: &Live) -> Vec<Row> {
    let mut at = 0;
    let mut section = |choices: &[Choice]| -> Vec<Row> {
        let rows = choices.iter().enumerate();
        let rows = rows.map(|(i, c)| Row::Item(Item { entry: Entry::Live(at + i), title: c.title(), key: None })).collect();
        at += choices.len();
        rows
    };
    let [mut places, ways] = live.play_on.each_ref().map(|c| section(c));
    let [mut bots, skills] = live.bots.each_ref().map(|c| section(c));
    if places.is_empty() || bots.is_empty() {
        return Vec::new();
    }
    places.push(Row::Separator);
    places.extend(ways);
    bots.extend([Row::Separator, Row::Submenu(SKILL, skills)]);
    vec![Row::Submenu("Play on", places), Row::Submenu("Bots", bots)]
}

/// A menu's catalogue rows, group by group: a group of [`SUBMENUS`] is a
/// submenu, any other a section between rules. `live` stands before
/// [`AFTER_LIVE`].
fn rows(menu: Place, live: &Live) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    // Whether the last group drawn was a submenu: two submenus sit
    // together, anything else has a rule between.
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
            // The agent methods are dialog rows, not menu items. The Live
            // account's row opens its fields.
            if matches!(d.run, Run::Methods(_)) && id != ACCOUNT {
                continue;
            }
            if id == AFTER_LIVE {
                group_rows.extend(live_rows(live));
            }
            group_rows.push(item(Entry::Def(d)));
            if id == "paste" {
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
    rows
}

/// The menus of the window's own row. The product's menu is the system's:
/// here About is in Help, and Restart and Quit are in File.
fn window_heads() -> impl Iterator<Item = Place> {
    Place::ALL.into_iter().filter(|m| *m != Place::Studio)
}

/// Whether Alt with the letter marked in `head` is a key of `context`'s own,
/// which then has it before the menu.
fn letter_taken(head: &str, context: Context) -> bool {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let marked = head.split_once('&').and_then(|(_, rest)| rest.chars().next());
    let Some(at) = marked.and_then(|c| LETTERS.find(c.to_ascii_uppercase())) else { return false };
    let chord = Chord { key: &LETTERS[at..=at], cmd: false, ctrl: false, shift: false, alt: true };
    shortcuts::resolve(context, chord).is_some()
}

/// The window's menus in a row, their titles in lower case.
pub(crate) fn menu_titles() -> Vec<String> {
    window_heads().map(|m| m.title().to_lowercase()).collect()
}

/// The menu of the window's row a word names, in any case.
pub(crate) fn menu_titled(word: &str) -> Option<&'static str> {
    window_heads().map(|m| m.title()).find(|t| t.eq_ignore_ascii_case(word))
}

/// A menu's [`rows`] as the window draws them: without the system's own
/// items and without what this editor is not shown.
fn window_rows(app: &App, menu: Place) -> Vec<Row> {
    fn kept(app: &App, rows: Vec<Row>) -> Vec<Row> {
        let mut out: Vec<Row> = Vec::new();
        for row in rows {
            match row {
                Row::Item(Item { entry: Entry::Def(d), .. }) if matches!(d.run, Run::System(_)) || !(d.shown)(app) => {}
                Row::Separator if matches!(out.last(), None | Some(Row::Separator)) => {}
                Row::Submenu(title, rows) => {
                    let rows = kept(app, rows);
                    if !rows.is_empty() {
                        out.push(Row::Submenu(title, rows));
                    }
                }
                row => out.push(row),
            }
        }
        if matches!(out.last(), Some(Row::Separator)) {
            out.pop();
        }
        out
    }
    // The window draws Play on and Bots itself, where they come in.
    let mut out = kept(app, rows(menu, &Live::default()));
    let last = match menu {
        Place::File => &["restart", "quit"][..],
        Place::Help => &["about"][..],
        _ => return out,
    };
    out.push(Row::Separator);
    out.extend(last.iter().map(|id| item(Entry::Def(catalogue::get(id)))));
    out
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

    /// Put the menus in the system menu bar too, where there is one.
    pub fn install_native_menu(&mut self, app: &App) {
        self.sync_native_theme();
        self.native_live = self.live(app);
        let menus = menus(app, &self.native_live);
        if appkit::install(&menus) {
            self.native_entries = flat(&menus);
            self.native_menu = true;
        }
    }

    /// The rows of Play on and Bots as they are now.
    fn live(&mut self, app: &App) -> Live {
        let off = self.bots_off(app);
        live_of(app, &self.play.play, off)
    }

    /// Runs row `at` of the menu that was made last, as it is now.
    fn run_live(&mut self, app: &mut App, at: usize) {
        let Some(id) = self.native_live.all().nth(at).map(|c| c.id.clone()) else { return };
        let now = self.live(app);
        match now.all().find(|c| c.id == id) {
            None => app.error(GONE),
            Some(Choice { off: Some(why), .. }) => app.error(why.clone()),
            Some(c) => {
                play_on::run(app, &c.does);
                run_bots(&mut self.play.play, &c.does);
            }
        }
    }

    /// Clear a forced appearance before asking the host for its system theme.
    pub fn sync_native_theme(&self) {
        appkit::appearance(crate::theme::choice());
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

    /// Take what the system's menu was picked to do since the last frame,
    /// before the next one: a key the page in front has its own row for is
    /// pressed there, and the rest wait for `native_menu_frame`. `front` is
    /// whether this window has the keyboard.
    pub fn take_menu_picks(&mut self, app: &App, io: &mut Io, front: bool) {
        for pick in appkit::take_picks() {
            self.hand_pick(app, io, front, pick);
        }
    }

    fn hand_pick(&mut self, app: &App, io: &mut Io, front: bool, pick: Pick) {
        let Some(entry) = self.native_entries.get(pick.tag) else { return };
        let elsewhere =
            !front || pick.rules || app.pairing.input.captured() || app.rules_view.focus_owner == "editor";
        let keys = (!elsewhere).then(|| (interact::context(), interact::typing(io.want_text_input())));
        match handed(*entry, pick.by, keys) {
            Handed::Item => self.native_picks.push(pick),
            Handed::Page(chord) => interact::press(io, chord),
            Handed::Nobody => {}
        }
    }

    /// Pick the menu item `id` as the system's menu does, with its key or
    /// with a click.
    #[cfg(test)]
    pub(crate) fn pick_menu_item(&mut self, app: &App, io: &mut Io, id: &str, key: bool) {
        self.native_live = self.live(app);
        self.native_entries = flat(&menus(app, &self.native_live));
        self.native_menu = true;
        let tag = self.native_entries.iter().position(|e| e.id() == Some(id)).unwrap();
        let by = if key { By::Key { again: false } } else { By::Item };
        self.hand_pick(app, io, true, Pick { tag, rules: false, by });
    }

    /// Whether the menu bar has the item `id` now.
    #[cfg(test)]
    pub(crate) fn has_menu_item(&mut self, app: &App, id: &str) -> bool {
        self.native_live = self.live(app);
        flat(&menus(app, &self.native_live)).iter().any(|e| e.id() == Some(id))
    }

    /// Whether an entry can run now, whether it shows a check (a toggle
    /// that is on, or the page in front), its words now, and why it is off.
    fn native_state(&mut self, app: &App, entry: Entry) -> State {
        if let Entry::Live(at) = entry {
            return live_state(self.native_live.all().nth(at));
        }
        if let Some(command) = code_command(entry) && let Some(edit) = kit::code::menu_edit(command, false) {
            return State { enabled: edit.off.is_none(), checked: false, title: title(entry), why: edit.off.map(str::to_owned) };
        }
        state_of(app, entry, |item| (self.item_off(item, app), self.item_checked(item, app)))
    }

    /// Why Cut, Copy or Paste does nothing for the panel that has the keyboard.
    fn clip_off(&self, ui: &Ui, app: &App, command: K) -> Option<&'static str> {
        let context = interact::context();
        // Resolving a group paste opens its review. An open menu only
        // inspects the target, it must never start that operation.
        let available = if context == Context::TagData && command == K::Paste {
            interact::picked_field().is_some()
        } else {
            interact::model_edit(command, false) || self.clip_command(ui, app, command, context).is_some()
        };
        if available {
            return None;
        }
        Some(if command == K::Paste { "Nothing copied that goes here" } else { "Pick something first" })
    }

    /// What a row says on hover: why it is off, else what it does, for
    /// the panel that has the keyboard (Edit follows the focus).
    fn entry_line(&self, ui: &Ui, app: &App, entry: Entry) -> Option<String> {
        if let Some(command) = code_command(entry) && let Some(edit) = kit::code::menu_edit(command, false) {
            use kit::code::Command as Code;
            let does = match command {
                Code::Undo => "Undo the last source edit",
                Code::Redo => "Redo the last source edit",
                Code::Cut => "Move the selected source to the clipboard",
                Code::Copy => "Copy the selected source to the clipboard",
                Code::Paste => "Insert text from the clipboard",
                Code::SelectAll => "Select the whole script",
                Code::Find => "Find text in the script",
            };
            return Some(edit.off.unwrap_or(does).to_owned());
        }
        let Entry::Def(d) = entry else { return None };
        if let Some(view) = catalogue::reference_view(app, d) {
            return Some(view.words().1.to_owned());
        }
        let off = match d.run {
            Run::Window(item) => catalogue::reference_off(app, d).or_else(|| self.item_off(item, app)).map(str::to_owned),
            Run::Clip(command) => self.clip_off(ui, app, command).map(str::to_owned),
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
        // Tags are indices into the menu that was on screen at the time
        // of the pick. Resolve them before replacing a page's pane rows.
        for pick in std::mem::take(&mut self.native_picks) {
            if let Some(entry) = self.native_entries.get(pick.tag).copied() {
                if pick.rules {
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
                } else if matches!(pick.by, By::Key { again: true }) && matches!(entry.id(), Some("new-map" | "open-source")) {
                    continue;
                } else if matches!(pick.by, By::Key { .. }) && entry.id() == Some("open-source") {
                    self.level_picker.ask(0);
                } else if self.native_state(app, entry).enabled {
                    self.run_native(ui, app, entry, actions);
                }
            }
        }
        let rules_front = app.rules_view.enabled && app.front_doc() == Some(crate::app::Doc::Rules);
        let focus = rules_front && app.rules_view.focus_owner == "editor";
        if !same_panes(&self.native_entries, app) {
            self.install_native_menu(app);
            appkit::set_rules_focus(focus);
        }
        // Every command's state is a good part of a frame, so the system's bar
        // follows at the pace of an idle window. A pick from it asks again
        // whether its command is on.
        let (now, tick) = (ui.time(), crate::perf::TICK.as_secs_f64());
        if (0.0..tick).contains(&(now - self.native_synced)) {
            return;
        }
        self.native_synced = now;
        if self.native_menu {
            let live = self.live(app);
            if live.same_rows(&self.native_live) {
                self.native_live = live;
            } else {
                self.install_native_menu(app);
                appkit::set_rules_focus(focus);
            }
        }
        let states: Vec<State> = (0..self.native_entries.len())
            .map(|i| {
                let entry = self.native_entries[i];
                self.native_state(app, entry)
            })
            .collect();
        appkit::sync(&states, rules_front);
    }

    /// The menus in the window (docs/apps/studio/frame.md, "Menus"): the
    /// same rows, keys and states as the system's. `ask` opens one, by its
    /// title in lower case.
    pub(super) fn menu_row(&mut self, ui: &Ui, app: &mut App, ask: Option<&str>, actions: &mut Vec<Action>) {
        let places: Vec<Place> = window_heads().collect();
        // Over the level Alt+V, T, G and L are its own keys, not View, Tag,
        // Game and Level.
        let heads: Vec<&str> = places.iter().map(|m| if letter_taken(m.marked(), interact::context()) { m.title() } else { m.marked() }).collect();
        let ask = ask.and_then(|word| places.iter().position(|m| m.title().eq_ignore_ascii_case(word)));
        kit::menu::bar(ui, "menus", &heads, ask, |ui, n| {
            let rows = window_rows(app, places[n]);
            self.draw_rows(ui, app, &rows, actions);
            if places[n] == Place::Window && !app.frame.panes.seen.is_empty() {
                kit::menu::rule(ui);
                self.shell.pane_rows(ui, app);
            }
        });
    }

    /// File and the toolbar offer the same choices, including the same
    /// reasons why a source or a kind cannot be opened.
    fn file_rows(&mut self, ui: &Ui, app: &mut App, group: &str, actions: &mut Vec<Action>) {
        for row in window_rows(app, Place::File) {
            if let Row::Submenu(title, rows) = row && title == group {
                self.draw_rows(ui, app, &rows, actions);
                break;
            }
        }
    }

    pub(super) fn new_rows(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        self.file_rows(ui, app, "New", actions);
    }

    pub(super) fn open_rows(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        self.file_rows(ui, app, "Open", actions);
    }

    fn draw_rows(&mut self, ui: &Ui, app: &mut App, rows: &[Row], actions: &mut Vec<Action>) {
        for row in rows {
            match row {
                Row::Separator => kit::menu::rule(ui),
                Row::Submenu(title, rows) => {
                    let id = format!("group-{}", title.to_lowercase().replace(' ', "-"));
                    kit::menu::sub_with_icon(ui, &id, title, "Opens its menu", None, group_icon(title), || {
                        self.draw_rows(ui, app, rows, actions);
                    });
                }
                Row::Item(item) => {
                    if item.entry.id() == Some(AFTER_LIVE) {
                        play_on::submenu(ui, app);
                        self.bots_row(ui, app);
                    }
                    let mut state = self.native_state(app, item.entry);
                    if let Some(Run::Clip(command)) = item.entry.run() {
                        state.why = self.clip_off(ui, app, command).map(str::to_owned);
                    }
                    let does = self.entry_line(ui, app, item.entry).unwrap_or_default();
                    let (id, key) = match item.entry {
                        Entry::Def(d) => (d.id.to_owned(), bound(d)),
                        Entry::Pane { id, .. } => (format!("pane-{id}"), Bound::None),
                        Entry::RulesFind => ("rules-find".to_owned(), Bound::Shell(K::Find)),
                        Entry::RulesSelectAll => ("rules-select-all".to_owned(), Bound::Own("Cmd+A")),
                        // The system's bar alone has them as rows of the menu.
                        Entry::Live(_) => continue,
                    };
                    // The words change (Undo names its owner); the id stays.
                    let row = MenuRow::new(&id, &state.title).does(&does).key(key).off(state.why.as_deref());
                    let mut row = row.mark(state.checked);
                    if let Some(icon) = entry_icon(item.entry) {
                        row = row.icon(icon);
                    }
                    if row.show(ui) {
                        self.run_native(ui, app, item.entry, actions);
                    }
                }
            }
        }
    }

    /// Run the command `id` as its menu row does.
    pub(super) fn run_command(&mut self, ui: &Ui, app: &mut App, id: &str, actions: &mut Vec<Action>) {
        self.run_native(ui, app, Entry::Def(catalogue::get(id)), actions);
    }

    fn run_native(&mut self, ui: &Ui, app: &mut App, entry: Entry, actions: &mut Vec<Action>) {
        if let Some(command) = code_command(entry) && kit::code::menu_edit(command, true).is_some() {
            return;
        }
        match entry {
            Entry::Def(d) => match d.run {
                Run::Window(item) => self.run_window_item(item, app, actions),
                Run::Clip(command) => {
                    let context = interact::context();
                    if !interact::model_edit(command, true) {
                        actions.extend(self.clip_command(ui, app, command, context));
                    }
                }
                // Its row opens the sign-in fields (`shell::account`).
                Run::Methods(_) if d.id == ACCOUNT => app.live_account.open_menu = true,
                // The system runs its own; the rest are not menu items.
                Run::System(_) | Run::Methods(_) => {}
                Run::Command(_) | Run::Page(_) | Run::Row(_) | Run::Act(_) | Run::Tool(_) => {
                    actions.extend(catalogue::action(app, d));
                }
            },
            Entry::Pane { id, .. } => self.shell.pick(id),
            Entry::Live(at) => self.run_live(app, at),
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

    /// Would fail if a menu took Alt and its letter from the level, or gave
    /// it up on a page that has no use for it.
    #[test]
    fn a_menu_leaves_its_letter_to_a_key_of_the_level() {
        assert!(letter_taken(Place::Tag.marked(), Context::Viewport));
        assert!(!letter_taken(Place::Tag.marked(), Context::Global));
        assert!(!letter_taken(Place::File.marked(), Context::Viewport));
        assert!(!letter_taken("Studio", Context::Viewport));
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
        let menus = menus(&app, &Live::default());
        let all = items(&menus);
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (menu, item) in &all {
            let Entry::Def(d) = item.entry else { continue };
            assert_eq!(d.menu.title(), *menu, "{}", d.id);
            assert_eq!(item.title, d.label, "{}", d.id);
            *seen.entry(d.id).or_default() += 1;
        }
        for d in catalogue::CATALOGUE.iter().filter(|d| d.id == ACCOUNT || !matches!(d.run, Run::Methods(_))) {
            assert_eq!(seen.get(d.id), Some(&1), "{}", d.id);
        }
    }

    /// The window's row has every command the system's menus have, but the
    /// system's own and a Live admin's: About is in Help, Restart and Quit in File.
    #[test]
    fn the_windows_menus_hold_every_command() {
        let app = App::new();
        let menus: Vec<Menu> = window_heads().map(|m| Menu { title: m.title(), rows: window_rows(&app, m) }).collect();
        let shown: Vec<&str> = items(&menus).iter().filter_map(|(_, i)| i.entry.id()).collect();
        for d in catalogue::CATALOGUE {
            let here = !matches!(d.run, Run::System(_) | Run::Methods(_)) || d.id == ACCOUNT;
            assert_eq!(shown.iter().filter(|id| **id == d.id).count(), usize::from(here && (d.shown)(&app)), "{}", d.id);
        }
        for m in &menus {
            assert!(!matches!(m.rows.first(), None | Some(Row::Separator)), "{}", m.title);
            assert!(!matches!(m.rows.last(), Some(Row::Separator)), "{}", m.title);
        }
    }

    #[test]
    fn window_lists_the_live_panes_and_a_pick_hides_and_restores_the_same_pane() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button, Step};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1400.0, 900.0], 1.0) else { return };
        let mut app = App::new();
        app.dispatch(Action::OpenPage("shortcuts".into()));
        h.frames(&mut app, 5).unwrap();
        let entries = flat(&menus(&app, &Live::default()));
        assert!(same_panes(&entries, &app));
        let places = entries.iter().copied().find(|e| matches!(e, Entry::Pane { id: "places", .. })).unwrap();
        for shown in [true, false] {
            assert_eq!(h.scene.find("win:###pane-shortcuts-places").is_ok(), shown);
            assert_eq!(state_of(&app, places, |_| unreachable!()).checked, shown);
            let click = |at: &str| Step::Click(at.into(), Button::Left);
            h.step(&mut app, &click("##menu-row>###menus-head-8")).unwrap();
            h.frames(&mut app, 3).unwrap();
            h.step(&mut app, &click("###menu-pane-places")).unwrap();
            h.frames(&mut app, 5).unwrap();
            assert!(same_panes(&entries, &app));
        }
        assert!(h.scene.find("win:###pane-shortcuts-places").is_ok());
        app.dispatch(Action::ShowHome);
        h.frames(&mut app, 5).unwrap();
        assert!(!same_panes(&entries, &app));
        assert!(!state_of(&app, places, |_| unreachable!()).enabled);
    }

    #[test]
    fn submenu_rows_and_commands_use_the_kit_icons() {
        for &(_, title) in SUBMENUS {
            let bare = matches!(title, "Switches" | "Write rules" | "Start the game");
            assert_eq!(group_icon(title).is_none(), bare, "{title}");
        }
        for d in catalogue::CATALOGUE {
            assert_eq!(picture(d.id), d.icon, "{}", d.id);
        }
    }

    /// In one menu an icon stands for one thing: no two rows that are up
    /// together share one, and only Settings has the gear.
    #[test]
    fn no_menu_shows_one_icon_twice() {
        fn walk(name: &str, rows: &[Row], also: &[Icon], out: &mut Vec<String>) {
            let mut seen: Vec<(Icon, String)> = also.iter().map(|icon| (*icon, "a row of its own".to_owned())).collect();
            for row in rows {
                let (icon, words) = match row {
                    Row::Separator => continue,
                    Row::Submenu(title, rows) => {
                        walk(&format!("{name} > {title}"), rows, &[], out);
                        (group_icon(title), (*title).to_owned())
                    }
                    Row::Item(item) => (entry_icon(item.entry), item.title.clone()),
                };
                let Some(icon) = icon else { continue };
                if let Some((_, other)) = seen.iter().find(|(shown, _)| *shown == icon) {
                    out.push(format!("{name}: {words} has the icon of {other}"));
                }
                if icon == Icon::Settings && !matches!(words.as_str(), "Settings" | "Codex") {
                    out.push(format!("{name}: {words} has the gear of Settings"));
                }
                seen.push((icon, words));
            }
        }
        let mut twice = Vec::new();
        for menu in Place::ALL {
            // Play on and Bots are drawn by `play_on::submenu` and `bots_row`.
            let also: &[Icon] = if menu == Place::Game { &[Icon::Device, Icon::Bot] } else { &[] };
            walk(menu.title(), &rows(menu, &Live::default()), also, &mut twice);
        }
        assert!(twice.is_empty(), "{twice:#?}");
    }

    #[test]
    fn the_bar_has_the_owners_menus_and_quit_is_the_apps() {
        let app = App::new();
        let menus = menus(&app, &Live::default());
        let titles: Vec<_> = menus.iter().map(|m| m.title).collect();
        assert_eq!(titles, [crate::brand::PRODUCT, "File", "Edit", "View", "Level", "Tag", "Game", "Animate", "Tools", "Window", "Help"]);
        let all = items(&menus);
        let menu_of = |id: &str| all.iter().find(|(_, i)| i.entry.id() == Some(id)).map(|(m, _)| *m);
        assert_eq!(menu_of("quit"), Some(crate::brand::PRODUCT));
        // About opens ick's own window (`ui::about`) on every host, not
        // AppKit's panel.
        assert_eq!(menu_of("about"), Some(crate::brand::PRODUCT));
        let about = all.iter().find(|(_, i)| i.entry.id() == Some("about")).unwrap();
        assert!(matches!(about.1.entry.run(), Some(Run::Window(WindowItem::About))));
        // File owns open, save, export and Close level.
        for id in ["open-source", "save", "export-map", "close-scenario"] {
            assert_eq!(menu_of(id), Some("File"), "{id}");
        }
        // File > Sources: Games, a section between rules.
        assert_eq!(menu_of("games"), Some("File"));
        // Game > Running game and Inspect.
        for id in ["engine-session", "engine-rendering", "engine-objects", "engine-physics", "profiler", "engine-vr"] {
            assert_eq!(menu_of(id), Some("Game"), "{id}");
        }
        // View owns Home, the history and the layout; the tabs are Window's.
        for id in ["home", "back", "forward", "fold-panes", "lock-layout", "reset-layout"] {
            assert_eq!(menu_of(id), Some("View"), "{id}");
        }
        for id in ["next-tab", "previous-tab", "close-page"] {
            assert_eq!(menu_of(id), Some("Window"), "{id}");
        }
        let clip: Vec<_> = all
            .iter()
            .filter(|(m, i)| *m == "Edit" && matches!(i.entry.run(), Some(Run::Clip(_))))
            .map(|(_, i)| i.title.as_str())
            .collect();
        assert_eq!(clip, ["Cut", "Copy", "Paste"]);
        // Window keeps the system's three beside the tabs.
        let system = all.iter().filter(|(m, i)| *m == "Window" && matches!(i.entry.run(), Some(Run::System(_)))).count();
        assert_eq!(system, 3);
        assert!(menu_of("side-panel").is_none() && menu_of("dock-side").is_none());
        assert_eq!(menu_of("maps"), Some("File"));
        assert!(!menus.iter().flat_map(|m| &m.rows).any(|r| matches!(r, Row::Submenu("Panels", _))));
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
        let menus = menus(&app, &Live::default());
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

    /// A key the page in front has its own row for is the page's; the item
    /// clicked is always the item, and so is every key while a text field
    /// has the keyboard, but for the page's own text.
    #[test]
    fn a_menu_key_goes_to_the_page_that_has_its_own_row() {
        let app = App::new();
        let menus = menus(&app, &Live::default());
        let all = items(&menus);
        let entry = |id: &str| all.iter().find(|(_, i)| i.entry.id() == Some(id)).unwrap().1.entry;
        let key = By::Key { again: false };
        for id in ["new-map", "open-source"] {
            let Handed::Page(chord) = handed(entry(id), key, Some((Context::Home, Typing::No))) else {
                panic!("{id} is not Home's");
            };
            assert_eq!(Key::parse(&chord.label()), Key::parse(&key_text(entry(id))), "{id}");
            let held = handed(entry(id), By::Key { again: true }, Some((Context::Home, Typing::No)));
            assert_eq!(held, Handed::Nobody, "{id}");
            assert_eq!(handed(entry(id), key, Some((Context::Viewport, Typing::No))), Handed::Item, "{id}");
        }
        // The script's own keys, with the caret in it.
        for id in ["save", "maps"] {
            let written = handed(entry(id), key, Some((Context::Script, Typing::Document)));
            assert!(matches!(written, Handed::Page(_)), "{id}");
        }
        for (_, item) in &all {
            for context in Context::ALL {
                assert_eq!(handed(item.entry, By::Item, Some((context, Typing::No))), Handed::Item, "{}", item.title);
                assert_eq!(handed(item.entry, key, Some((context, Typing::Field))), Handed::Item, "{}", item.title);
            }
            assert_eq!(handed(item.entry, key, Some((Context::Global, Typing::No))), Handed::Item, "{}", item.title);
            assert_eq!(handed(item.entry, key, None), Handed::Item, "{}", item.title);
        }
    }

    #[test]
    fn a_key_equivalent_is_told_from_a_pick_in_the_open_menu() {
        let (cmd, shift, function) = (1 << 20, 1 << 17, 1 << 23);
        let (n, f5, enter) = (45, 96, 36);
        let key = By::Key { again: false };
        assert_eq!(By::pressed(cmd, cmd, n, false), key);
        assert_eq!(By::pressed(cmd, cmd, n, true), By::Key { again: true });
        assert_eq!(By::pressed(function, 0, f5, false), key);
        // Return on the row that is lit, with a key of its own or not.
        assert_eq!(By::pressed(0, cmd, enter, false), By::Item);
        assert_eq!(By::pressed(0, 0, enter, false), By::Item);
        assert_eq!(By::pressed(shift, cmd | shift, n, false), By::Item);
    }

    #[test]
    fn two_items_never_share_a_key_equivalent() {
        let app = App::new();
        let menus = menus(&app, &Live::default());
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
        let flat = flat(&menus(&app, &Live::default()));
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
        assert_eq!(titles(&app), ("Undo Set position".to_owned(), "Redo".to_owned()));
        app.dispatch(Action::Undo);
        follows(&app);
        assert_eq!(titles(&app), ("Undo".to_owned(), "Redo Set position".to_owned()));
    }

    /// Play on and Bots are in the system's Game menu before the headset, a
    /// row for each choice, and off with their reason where ick's are.
    #[test]
    fn the_systems_game_menu_has_play_on_and_bots() {
        let app = App::new();
        let live = live_of(&app, &crate::ui::play::PlayUi::default().play, Some("Open a level first"));
        let menus = menus(&app, &live);
        let game = menus.iter().find(|m| m.title == Place::Game.title()).unwrap();
        let at = |title: &str| game.rows.iter().position(|r| matches!(r, Row::Submenu(t, _) if *t == title)).unwrap();
        let headset = game.rows.iter().position(|r| matches!(r, Row::Item(i) if i.entry.id() == Some(AFTER_LIVE))).unwrap();
        assert_eq!([at("Play on"), at("Bots")], [headset - 2, headset - 1]);
        let entries = flat(&menus);
        let shown: Vec<_> = entries.iter().filter_map(|e| if let Entry::Live(n) = e { live.all().nth(*n) } else { None }).collect();
        assert!(shown.iter().copied().eq(live.all()), "each once, in order");
        let state = |id: &str| live_state(live.all().find(|c| c.id == id));
        assert!(state("play-on-here").checked && state("play-on-add").enabled);
        assert_eq!(state("bots-4").why.as_deref(), Some("Open a level first"));
        assert_eq!(live_state(None).why.as_deref(), Some(GONE));
    }

    #[test]
    fn a_pick_is_the_index_of_the_item_in_menu_order() {
        let app = App::new();
        let menus = menus(&app, &Live::default());
        let flat = flat(&menus);
        assert_eq!(flat.len(), items(&menus).len());
        for (i, (_, item)) in items(&menus).into_iter().enumerate() {
            assert_eq!(flat[i].id(), item.entry.id(), "{}", item.title);
            assert_eq!(title(flat[i]), item.title);
        }
    }

    /// An off row always says why, in real words: every system menu row
    /// and every catalogue row, with no scenario open and with one.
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
            for entry in flat(&menus(&app, &Live::default())) {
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
        // The examples the owner named: Level > Forge and Lightmaps.
        let fresh = App::new();
        for id in ["forge", "lightmaps"] {
            let d = catalogue::find(id).unwrap();
            assert!(catalogue::off(&fresh, d).is_some_and(|w| w.starts_with("Open a")), "{id} says why with no scenario");
        }
    }
}
