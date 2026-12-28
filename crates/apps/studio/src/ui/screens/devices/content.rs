//! What goes on a device beside the level that is played: the disc images,
//! each with how it stands, and for Apple's whether they go inside the app
//! or beside it.

use std::path::Path;

use dear_imgui_rs::Ui;

use super::{prop, said};
use crate::device_build;
use crate::device_discovery::{Slot, size_words};
use crate::devices::{Kind, Sends};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};

/// How a source stands, in a few words.
struct Chip {
    words: String,
    level: Option<Level>,
    /// The source is there (or deliberately left out).
    ok: bool,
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
fn source_chip(slot: Slot, value: &str, root: Option<&Path>) -> Chip {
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

/// One disc image: what it is, and what stands in its field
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
fn file_row(ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, value: &mut String, after: &str, dialog: Option<FileDialog>) -> bool {
    let mut changed = false;
    let row = crate::ui::kit::form::Property { note: after, ..prop(id, tip) };
    row.form(ui, |w, _| {
        let browse_id = format!("{id}-browse");
        let clear_id = format!("{id}-clear");
        let browse = Button::new(&browse_id, "Choose…", "Picks the file").beside_field();
        let mut room = w;
        if dialog.is_some() {
            room -= browse.natural(ui) + space::icon();
        }
        if !value.is_empty() {
            room -= size::field() + space::icon();
        }
        let full = !value.is_empty();
        bar::action_group_spaced(ui, space::icon(), |row| {
            changed = row.item(room, |ui| TextField::new(id, tip, hint, room).show(ui, value));
            if let Some(dialog) = dialog {
                if row.show(browse)
                    && let Some(path) = dialog.set_title(format!("Choose {}", tip.name)).pick_file()
                {
                    *value = path.display().to_string();
                    changed = true;
                }
            }
            if full {
                if row.item(size::field(), |ui| Tool::new(&clear_id, Icon::Close, "Clear", "Empties the field, which goes back to what it usually takes").side(size::field()).show(ui)) {
                    value.clear();
                    changed = true;
                }
            }
        });
    });
    changed
}

pub(super) fn disc_dialog() -> FileDialog {
    FileDialog::new().add_filter("Disc image", &["iso", "xiso"])
}

/// The field of `sends` that `slot` is.
fn of(sends: &mut Sends, slot: Slot) -> &mut String {
    match slot {
        Slot::Halo2 => &mut sends.iso,
        Slot::MapPack => &mut sends.mappack,
        Slot::Halo1 => &mut sends.halo1,
        Slot::Halo3 => &mut sends.halo3,
    }
}

/// The same sources as Details, without editable paths or signing information.
pub(super) fn defaults(ui: &Ui, mut sends: Sends, root: Option<&Path>) {
    for s in &SOURCES {
        let state = source_chip(s.slot, of(&mut sends, s.slot), root);
        crate::ui::kit::row::facts::kv(ui, s.name, &state.words);
    }
}

/// The rows of what goes to a device of `kind`.
pub(super) fn rows(ui: &Ui, kind: Kind, sends: &mut Sends, root: Option<&Path>, dialogs: bool) {
    let external = kind.apple() && sends.external;
    for s in &SOURCES {
        let value = of(sends, s.slot);
        let mut state = source_chip(s.slot, value, root);
        if s.slot != Slot::Halo2 && external && !value.trim().is_empty() {
            state = chip("Goes beside the app", None, true);
        }
        file_row(ui, s.id, Tip::new(s.name, s.does), s.hint, value, &state.words, dialogs.then(disc_dialog));
        if let Some(level @ (Level::Error | Level::Warning)) = state.level {
            let words = match s.slot {
                Slot::Halo2 if value.trim().is_empty() => "There is no disc/halo2.iso in the checkout. Choose the Halo 2 disc image.".to_owned(),
                _ => format!("There is no file there for {}.", s.name),
            };
            said(ui, Some(level), &words);
        }
    }
    if kind.apple() {
        packaging(ui, kind, &mut sends.external);
    }
}

fn packaging(ui: &Ui, kind: Kind, external: &mut bool) {
    let beside = device_build::external_words(super::target_of(kind));
    let inside = "Everything goes inside the app: the disc, the Map Pack and imported levels. The app is larger, and is one thing to send";
    let apart = "A smaller app with no maps in it. The disc and the maps are sent once it is there, and stay when the app is sent again";
    let tip = Tip::new("Packaging", "Whether the game's files go inside the app or beside it");
    prop("device-content", tip).form(ui, |_, _| {
        if let Some(to) = tabs::switch(ui, "device-content", &[("Inside", inside), (beside, apart)], usize::from(*external)) {
            *external = to == 1;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
