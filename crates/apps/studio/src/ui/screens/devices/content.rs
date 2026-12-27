//! What goes on the device. The Content step has the four sources, each with
//! how it stands, and for Apple the one packaging choice. The pane at the
//! right has what the last look found on this Mac, in groups that fold (disc
//! images, imported levels, custom maps by mode, content packages): a press
//! on a disc image makes it the source of its game, and a press on a custom
//! map sends it or keeps it back.

use std::collections::BTreeMap;
use std::path::Path;

use dear_imgui_rs::Ui;

use super::plan::Choices;
use super::status::readable;
use super::{Devices, prop, said};
use crate::ui::screens::parts::{button, words_in};
use crate::app::commands::menu_bar::WindowItem;
use crate::device_build::{self, Action, Target};
use crate::device_discovery::{self, Found, Slot, size_words};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

/// Said when the last look found no custom map: what Install and Data can
/// send, and how to make one (`device_discovery::content`).
const NO_CUSTOM_MAPS: &str = "No custom map to send. One is a package in this data root's maps folder: make it with New scenario or a block-out build, then look again. A loose .map file does not go.";

/// How a source stands, in a few words.
pub(super) struct Chip {
    pub(super) words: String,
    pub(super) level: Option<Level>,
    /// The source is there (or deliberately left out).
    pub(super) ok: bool,
}

fn chip(words: impl Into<String>, level: Option<Level>, ok: bool) -> Chip {
    Chip { words: words.into(), level, ok }
}

/// The size of `path` (relative to the checkout `root`), when it is a file.
fn file_size(root: Option<&Path>, path: &str) -> Option<u64> {
    let path = Path::new(path.trim());
    let path = match root {
        Some(root) if path.is_relative() => root.join(path),
        _ => path.to_owned(),
    };
    std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// The chip of source `slot` with the value typed or picked.
pub(super) fn source_chip(slot: Slot, value: &str, root: Option<&Path>) -> Chip {
    let value = value.trim();
    match (slot, value) {
        (Slot::Halo2, "") => match file_size(root, "disc/halo2.iso") {
            Some(b) => chip(format!("The usual one, {}", size_words(b)), Some(Level::Done), true),
            None => chip("Missing", Some(Level::Error), false),
        },
        (Slot::MapPack, "off" | "false" | "no" | "0") => chip("Off", None, true),
        (Slot::MapPack, "") => match file_size(root, "disc/mappack.iso") {
            Some(b) => chip(format!("Found, {}", size_words(b)), Some(Level::Done), true),
            None => chip("None found", None, true),
        },
        (Slot::Halo1 | Slot::Halo3, "") => chip("Not included", None, true),
        (_, path) => match file_size(root, path) {
            Some(b) => chip(format!("Found, {}", size_words(b)), Some(Level::Done), true),
            None => chip("Missing", Some(Level::Error), false),
        },
    }
}

/// A group of what the last look found.
struct Group {
    key: String,
    title: String,
    icon: Icon,
    count: usize,
    bytes: u64,
    note: String,
    rows: Vec<Item>,
}

enum Item {
    /// A row of the look's content list.
    Content(usize),
    /// Level `.1` of the store row `.0`.
    Level(usize, usize),
}

/// The look's content as groups, in the order they first appear.
fn groups(found: &Found, root: Option<&Path>) -> Vec<Group> {
    let mut order: Vec<Group> = Vec::new();
    let mut at = BTreeMap::new();
    let mut group = |key: String, title: String, icon| -> usize {
        *at.entry(key.clone()).or_insert_with(|| {
            order.push(Group { key, title, icon, count: 0, bytes: 0, note: String::new(), rows: Vec::new() });
            order.len() - 1
        })
    };
    let mut adds = Vec::new();
    for (i, c) in found.content.iter().enumerate() {
        let g = match c.origin {
            "disc" => group("disc".into(), "Disc images".into(), Icon::Disc),
            "store" => group(format!("store-{}", c.game), format!("{} levels", c.game), Icon::Level),
            "map" => match c.custom.as_ref().and_then(|m| m.mode.as_deref()) {
                Some("firefight") => group("mode-firefight".into(), "Firefight kits".into(), Icon::Squad),
                Some(mode) => group(format!("mode-{mode}"), format!("{} variants", content::manifest::mode_label(mode)), Icon::Layers),
                None => group("maps".into(), "Custom maps".into(), Icon::Level),
            },
            _ => group("packages".into(), "Content packages".into(), Icon::Package),
        };
        adds.push((g, i));
    }
    for (g, i) in adds {
        let c = &found.content[i];
        let entry = &mut order[g];
        match c.origin {
            "store" => {
                entry.count += c.levels.len();
                entry.rows.extend((0..c.levels.len()).map(|j| Item::Level(i, j)));
                entry.note = match (&c.carry, &c.unavailable) {
                    (Some(carry), _) => format!(
                        "from {}",
                        carry.iso.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                    ),
                    (None, Some(_)) => "no disc for them".into(),
                    _ => String::new(),
                };
            }
            origin => {
                entry.count += 1;
                entry.rows.push(Item::Content(i));
                entry.bytes += match origin {
                    "disc" => file_size(root, &c.path).unwrap_or(0),
                    _ => c.custom.as_ref().map_or(0, |m| m.bytes()),
                };
                if origin == "package" {
                    entry.note = "stay here".into();
                }
            }
        }
    }
    order
}

/// A custom map's name as a row shows it: the manifest's title without the
/// package name after it, and without the mode its group already says.
fn map_title(label: &str, name: &str) -> String {
    let title = label.strip_suffix(&format!(" ({name})")).unwrap_or(label);
    match content::manifest::split_variant_name(title) {
        Some((_, map)) => map.to_owned(),
        None if title == name => readable(name).0,
        None => title.to_owned(),
    }
}

/// The first clause of a reason, for a row's dim detail.
fn short(why: &str) -> &str {
    why.split([':', ';']).next().unwrap_or(why).trim()
}

/// One source of the Content step: what it is, and what stands in its field
/// while that is blank.
struct Source {
    slot: Slot,
    id: &'static str,
    name: &'static str,
    does: &'static str,
    hint: &'static str,
}

const SOURCES: [Source; 4] = [
    Source {
        slot: Slot::Halo2,
        id: "device-iso",
        name: "Halo 2",
        does: "The disc image of the game, which every build needs",
        hint: "disc/halo2.iso",
    },
    Source {
        slot: Slot::MapPack,
        id: "device-mappack",
        name: "Map Pack",
        does: "The disc image of the Multiplayer Map Pack. Blank takes disc/mappack.iso when it is there, and off leaves it out",
        hint: "disc/mappack.iso, when it is there",
    },
    Source {
        slot: Slot::Halo1,
        id: "device-halo1",
        name: "Halo 1",
        does: "An Xbox disc image of Halo 1. Its levels are turned into ones this game plays, which takes a while and several GB",
        hint: "None",
    },
    Source {
        slot: Slot::Halo3,
        id: "device-halo3",
        name: "Halo 3",
        does: "A disc image of Halo 3. Its levels are turned into ones this game plays, which takes a while and several GB",
        hint: "None",
    },
];

/// A file the recipe reads: its field, a button that picks one, and a cross
/// that empties it. `after` says how it stands. True when it changed.
pub(super) fn file_row(ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, value: &mut String, after: &str, dialog: Option<FileDialog>) -> bool {
    let mut changed = false;
    let row = crate::ui::kit::form::Property { note: after, ..prop(id, tip) };
    row.form(ui, |w, _| {
        let browse_id = format!("{id}-browse");
        let clear_id = format!("{id}-clear");
        let browse = Button::new(&browse_id, "Choose…", "Picks the file").beside_field();
        let mut room = w;
        if dialog.is_some() {
            room -= browse.natural(ui) + space::ICON;
        }
        if !value.is_empty() {
            room -= size::FIELD + space::ICON;
        }
        let full = !value.is_empty();
        changed = TextField::new(id, tip, hint, room).show(ui, value);
        if let Some(dialog) = dialog {
            ui.same_line_with_spacing(0.0, space::ICON);
            if browse.show(ui)
                && let Some(path) = dialog.set_title(format!("Choose {}", tip.name)).pick_file()
            {
                *value = path.display().to_string();
                changed = true;
            }
        }
        if full {
            ui.same_line_with_spacing(0.0, space::ICON);
            if Tool::new(&clear_id, Icon::Close, "Clear", "Empties the field, which goes back to what it usually takes").side(size::FIELD).show(ui) {
                value.clear();
                changed = true;
            }
        }
    });
    changed
}

fn disc_dialog() -> FileDialog {
    FileDialog::new().add_filter("Disc image", &["iso", "xiso"])
}

impl Choices {
    /// The Content step's rows.
    pub(super) fn content_rows(&mut self, ui: &Ui, dialogs: bool) {
        let target = self.target();
        if !target.takes_iso(Action::Build) {
            return said(ui, None, "It shows what a game on this Mac sends, so no disc goes on the headset.");
        }
        let root = self.root();
        let external = target.apple() && self.external;
        for s in &SOURCES {
            let value = self.source(s.slot);
            let mut state = source_chip(s.slot, value, root.as_deref());
            if s.slot != Slot::Halo2 && external && !value.trim().is_empty() {
                state = chip("Goes with Data, after installing", None, true);
            }
            let dialog = dialogs.then(disc_dialog);
            let changed = file_row(ui, s.id, Tip::new(s.name, s.does), s.hint, value, &state.words, dialog);
            if let Some(level @ (Level::Error | Level::Warning)) = state.level {
                let words = match s.slot {
                    Slot::Halo2 if value.trim().is_empty() => "There is no disc/halo2.iso in the checkout. Choose the Halo 2 disc image.".to_owned(),
                    _ => format!("There is no file there for {}.", s.name),
                };
                said(ui, Some(level), &words);
            }
            if changed {
                self.error = None;
            }
        }
        if target.apple() {
            self.packaging(ui, target);
        }
    }

    fn packaging(&mut self, ui: &Ui, target: Target) {
        let separate = device_build::external_words(target);
        let inside = "Everything goes inside the app: the disc, the Map Pack, imported levels and the custom maps you picked. Data can't add to it later";
        let beside = "A smaller app with no maps in it. Data sends the disc and the maps once it is installed";
        let tip = Tip::new("Packaging", "Whether the game's files go inside the app or beside it");
        let mut to = None;
        prop("device-content", tip).form(ui, |_, _| {
            to = tabs::switch(ui, "device-content", &[("Bundled", inside), (separate, beside)], usize::from(self.external));
        });
        if let Some(to) = to {
            self.external = to == 1;
            self.error = None;
        }
        said(ui, None, if self.external { "The build still reads the Halo 2 disc, to make the game's code." } else { "One install, and a larger app." });
    }

    /// The custom map picks the last look does not offer, which the recipe
    /// refuses, and the way out. Drawn wherever they stop something.
    pub(super) fn missing_picks(&mut self, ui: &Ui, found: Option<&Found>, id: &str) {
        let missing = device_discovery::missing_picks(found, &self.custom);
        if missing.is_empty() {
            return;
        }
        let names = missing.join(", ");
        let words = if missing.len() == 1 { "Leave it out".to_owned() } else { format!("Leave out {}", missing.len()) };
        let mut out = false;
        prop(id, Tip::new("Not found", "Custom maps you picked that the last look did not find, or found changed").note(&names)).form(ui, |_, _| {
            out = Button::new(&format!("{id}-out"), &words, "Takes them off the list of what goes").icon(Icon::Remove).show(ui);
        });
        said(ui, Some(Level::Warning), &format!("{names} can't go: the last look did not offer it."));
        if out {
            self.custom.retain(|n| !missing.contains(n));
            self.error = None;
        }
    }

    /// The levels imported on this Mac fill a blank Halo 1 or Halo 3 source
    /// with the disc they came from.
    fn carry(&mut self, found: &Found) {
        let mut options = self.options(Action::Install);
        if options.carry(Action::Install, &found.carries()).is_ok() {
            self.halo1 = options.halo1;
            self.halo3 = options.halo3;
            self.error = None;
        }
    }
}

/// What a press on a row of the pane does.
enum Press {
    Fold(String),
    Use(Slot, String),
    Send(String, bool),
}

/// The file at the end of `path`, or the whole of it.
fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

impl Devices {
    /// What the last look found on this Mac.
    pub(super) fn found_pane(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let scan = &cx.app.device_build.scan;
        let Some(found) = scan.found.as_ref() else {
            let words = if scan.scanning() { "Looking on this Mac" } else { "Not looked for yet" };
            let act = (!scan.scanning()).then_some(("Look now", "Looks for devices, disc images and maps on this Mac"));
            if feedback::empty(ui, "devices-look", Icon::Disc, words, "Discs, levels and maps that can go", act, cx.room) {
                self.look(cx.app);
            }
            return;
        };
        let root = self.with.root();
        let groups = groups(found, root.as_deref());
        let mut press = None;
        let (mut new_map, mut carry, mut clear) = (false, false, false);
        scroll(ui, "##devices-found", cx.room, || {
            for g in &groups {
                let open = !self.folded.contains(&g.key);
                let note = match (g.bytes, g.note.is_empty()) {
                    (0, true) => g.count.to_string(),
                    (0, false) => format!("{}, {}", g.count, g.note),
                    (b, _) => format!("{}, {}", g.count, size_words(b)),
                };
                let id = format!("device-group-{}", g.key);
                let hit = Row::new(&id, &g.title).icon(g.icon).note(&note).tree(0, Some(open)).does("Folds and opens the group").show(ui);
                if hit.clicked || hit.fold.is_some() {
                    press = Some(Press::Fold(g.key.clone()));
                }
                if open {
                    for item in &g.rows {
                        press = self.with.found_row(ui, found, item, cx.focused).or(press.take());
                    }
                }
            }
            if !found.content.iter().any(|c| c.origin == "map") {
                words_in(ui, NO_CUSTOM_MAPS);
                new_map = button(ui, Button::new("device-new-scenario", "New scenario…", "Starts a map of your own. Saved, it can go on a device").icon(Icon::New));
            }
            if !found.carries().is_empty() {
                let off = self.with.options(Action::Install).carry(Action::Install, &found.carries()).err();
                let does = "Fills a blank Halo 1 or Halo 3 with the disc its levels here came from. The device gets a fresh import of them";
                carry = button(ui, Button::new("device-carry", "Take the imported levels", does).off(off.as_deref()));
            }
            if !self.with.custom.is_empty() {
                let words = format!("Send no custom map ({})", self.with.custom.len());
                clear = button(ui, Button::new("device-custom-clear", &words, "Takes every custom map off the list of what goes"));
            }
        });
        if carry {
            self.with.carry(found);
        }
        if clear {
            self.with.custom.clear();
        }
        match press {
            Some(Press::Fold(key)) => {
                if !self.folded.remove(&key) {
                    self.folded.insert(key);
                }
            }
            Some(Press::Use(slot, path)) => *self.with.source(slot) = path,
            Some(Press::Send(name, true)) => self.with.custom.push(name),
            Some(Press::Send(name, false)) => self.with.custom.retain(|n| *n != name),
            None => {}
        }
        if new_map {
            cx.app.window_menus.queued.push(WindowItem::NewMap);
        }
    }
}

impl Choices {
    /// One row under an open group: what a press on it asked for.
    fn found_row(&mut self, ui: &Ui, found: &Found, item: &Item, focused: bool) -> Option<Press> {
        let row = |id: &str, words: &str, icon: Icon, note: &str, does: &str, on: bool, dim: bool| {
            let row = Row::new(id, words).icon(if on { Icon::Done } else { icon }).note(note).does(does);
            row.tree(1, None).selected(on, focused).dim(dim).show(ui).clicked
        };
        let i = match *item {
            Item::Level(i, j) => {
                let c = &found.content[i];
                let does = match (&c.carry, &c.unavailable) {
                    (Some(carry), _) => format!("It came from {}. Take the imported levels sends it", carry.iso.display()),
                    (_, Some(why)) => why.clone(),
                    _ => "A level imported on this Mac".to_owned(),
                };
                row(&format!("device-found-{i}-{j}"), &c.levels[j], Icon::Level, "", &does, false, c.carry.is_none());
                return None;
            }
            Item::Content(i) => i,
        };
        let c = &found.content[i];
        if let Some(slot) = c.slot {
            let on = self.source(slot).trim() == c.path;
            let size = file_size(None, &c.path).map(size_words).unwrap_or_default();
            let does = format!("{} {}", if on { "It goes as" } else { "Makes it the disc of" }, c.path);
            let hit = row(&format!("device-found-{i}"), &c.label, Icon::Disc, &size, &does, on, false);
            return hit.then(|| Press::Use(slot, c.path.clone()));
        }
        if let Some(custom) = &c.custom {
            let on = self.custom.contains(&custom.name);
            let lights = match custom.lightmaps.len() {
                0 => "with no lightmap".to_owned(),
                1 => "with 1 lightmap".to_owned(),
                n => format!("with {n} lightmaps"),
            };
            let files = custom.files.len() + custom.lightmaps.len();
            let does = format!("{} {}: {files} files, {lights}", if on { "Keeps back" } else { "Sends" }, custom.name);
            let hit = row(&format!("device-custom-{i}"), &map_title(&c.label, &custom.name), Icon::Level, &size_words(custom.bytes()), &does, on, false);
            return hit.then(|| Press::Send(custom.name.clone(), !on));
        }
        let (title, _) = readable(&file_name(&c.path));
        let why = c.unavailable.as_deref().unwrap_or("It does not go on a device");
        let (icon, note) = if c.origin == "package" { (Icon::Package, "Stays here") } else { (Icon::Warning, short(why)) };
        row(&format!("device-found-{i}"), &title, icon, note, &format!("{why}. {}", c.path), false, true);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_map_titles_drop_the_package_name_and_the_mode() {
        assert_eq!(map_title("Firefight · Lockout (firefight-lockout)", "firefight-lockout"), "Lockout");
        assert_eq!(map_title("Spillway", "spillway"), "Spillway");
        assert_eq!(map_title("stage", "stage"), "stage");
        assert_eq!(short("Stale: manifest.toml changed"), "Stale");
    }

    #[test]
    fn a_missing_halo_2_disc_is_said_and_a_blank_map_pack_is_auto() {
        let none = Path::new("/nonexistent-checkout");
        assert!(!source_chip(Slot::Halo2, "", Some(none)).ok);
        assert!(!source_chip(Slot::Halo2, "/no/such.iso", Some(none)).ok);
        assert!(source_chip(Slot::MapPack, "", Some(none)).ok);
        assert_eq!(source_chip(Slot::MapPack, "off", Some(none)).words, "Off");
        assert_eq!(source_chip(Slot::Halo1, "", Some(none)).words, "Not included");
    }
}
