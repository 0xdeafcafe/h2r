//! What goes on a device beside the level that is played: a folder, the
//! discs that are in it and a tick for each that goes along, and for Apple's
//! whether they go inside the app or beside it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use dear_imgui_rs::Ui;

use super::{prop, said};
use crate::device_build;
use crate::device_discovery::{Slot, size_words};
use crate::devices::{Kind, Sends};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::TextField;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::layout::{self, Len, Stick};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;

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
fn source_chip(slot: Slot, value: &str, root: Option<&Path>, open: Option<&Path>) -> Chip {
    let value = value.trim();
    match (slot, value) {
        (Slot::Halo2, "") => match file_size(root, "disc/halo2.iso") {
            Some(b) => chip(format!("The usual one, {}", size_words(b)), Some(Level::Done), true),
            None => match open.and_then(|disc| file_size(None, &disc.display().to_string())) {
                Some(b) => chip(format!("The open one, {}", size_words(b)), Some(Level::Done), true),
                None => chip("Missing", Some(Level::Error), false),
            },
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

/// One disc image and what it brings.
struct Source {
    slot: Slot,
    id: &'static str,
    name: &'static str,
    does: &'static str,
}

const SOURCES: [Source; 4] = [
    Source { slot: Slot::Halo2, id: "device-iso", name: "Halo 2", does: "The game itself, which every build needs" },
    Source { slot: Slot::MapPack, id: "device-mappack", name: "Map Pack", does: "The Multiplayer Map Pack's levels" },
    Source {
        slot: Slot::Halo1,
        id: "device-halo1",
        name: "Halo 1",
        does: "Its levels, turned into ones this game plays. That takes a while the first time, and several GB",
    },
    Source {
        slot: Slot::Halo3,
        id: "device-halo3",
        name: "Halo 3",
        does: "Its levels, turned into ones this game plays. That takes a while the first time, and several GB",
    },
];

/// The discs of a folder, found by what is in them and not by their names.
#[derive(Default)]
pub(super) struct Discs {
    /// The folder as it is typed or picked; the usual one until then.
    typed: Option<String>,
    /// The folder that was looked in last, or is now.
    of: Option<PathBuf>,
    rx: Option<Receiver<Vec<(Slot, PathBuf, u64)>>>,
    found: Vec<(Slot, PathBuf, u64)>,
    /// A folder was picked by the person: what is in it is taken up.
    take: bool,
}

/// The Xbox discs among what the installer's finder sees in `folder`.
fn discs_in(folder: &Path) -> Vec<(Slot, PathBuf, u64)> {
    use cmd_import::Kind as Of;
    let scan = ark_install::discovery::Snapshot::gather(folder, None).scan;
    let mut out: Vec<_> = scan
        .sources
        .into_iter()
        .filter(|source| source.path.is_file())
        .filter_map(|source| {
            let slot = match source.kind {
                Of::Halo2Xbox => Slot::Halo2,
                Of::MapPack => Slot::MapPack,
                Of::Halo1Xbox => Slot::Halo1,
                Of::Halo3Xbox => Slot::Halo3,
                _ => return None,
            };
            let bytes = std::fs::metadata(&source.path).map_or(source.bytes, |m| m.len());
            Some((slot, source.path, bytes))
        })
        .collect();
    out.sort_by(|a, b| (a.0 as u8, &a.1).cmp(&(b.0 as u8, &b.1)));
    out
}

impl Discs {
    /// Looks in `folder` when that is another than the last, on a thread of
    /// its own, and takes what a look found.
    fn turn(&mut self, folder: &Path) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(found) => (self.found, self.rx) = (found, None),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.rx = None,
            }
        }
        if self.of.as_deref() == Some(folder) || !folder.is_dir() {
            return;
        }
        self.of = Some(folder.to_owned());
        self.found.clear();
        let (to, rx) = mpsc::channel();
        self.rx = Some(rx);
        let folder = folder.to_owned();
        std::thread::spawn(move || {
            let _ = to.send(discs_in(&folder));
        });
    }

    fn looks(&self) -> bool {
        self.rx.is_some()
    }

    /// The person picked a folder: its Halo 2 disc and Map Pack go along, and
    /// each other game's disc when that game went along before.
    fn take_up(&self, sends: &mut Sends) {
        for slot in [Slot::Halo2, Slot::MapPack, Slot::Halo1, Slot::Halo3] {
            let here = self.found.iter().find(|(of, ..)| *of == slot).map(|(_, path, _)| path.display().to_string());
            let value = of(sends, slot);
            match (slot, here) {
                (Slot::Halo2 | Slot::MapPack, Some(path)) => *value = path,
                (_, Some(path)) if !value.trim().is_empty() => *value = path,
                _ => {}
            }
        }
    }
}

/// The disc of `slot` that goes along now, as a whole path. With no Halo 2
/// disc chosen or in the checkout, that is `open`, the one that is open here.
fn goes(slot: Slot, value: &str, root: Option<&Path>, open: Option<&Path>) -> Option<PathBuf> {
    let usual = match slot {
        Slot::Halo2 => Some("disc/halo2.iso"),
        Slot::MapPack => Some("disc/mappack.iso"),
        Slot::Halo1 | Slot::Halo3 => None,
    };
    let path = match (slot, value.trim()) {
        (Slot::MapPack, "off" | "false" | "no" | "0") => return None,
        (_, "") => Path::new(usual?),
        (_, path) => Path::new(path),
    };
    let whole = match root {
        Some(root) if path.is_relative() => root.join(path),
        _ => path.to_owned(),
    };
    if !value.trim().is_empty() || whole.is_file() {
        return Some(whole);
    }
    open.filter(|disc| slot == Slot::Halo2 && disc.is_file()).map(Path::to_owned)
}

/// Leaves the disc of `slot` out.
fn leave_out(slot: Slot) -> String {
    if slot == Slot::MapPack { "off".to_owned() } else { String::new() }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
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
pub(super) fn defaults(ui: &Ui, mut sends: Sends, root: Option<&Path>, open: Option<&Path>) {
    for s in &SOURCES {
        let state = source_chip(s.slot, of(&mut sends, s.slot), root, open);
        super::list::edge_fact(ui, s.name, &state.words);
    }
}

/// The folder the discs are in: the one that was picked, else that of the
/// Halo 2 disc that goes along, else of the open one, else the checkout's.
fn folder_of(sends: &Sends, root: Option<&Path>, open: Option<&Path>) -> Option<PathBuf> {
    if !sends.discs.trim().is_empty() {
        return Some(PathBuf::from(sends.discs.trim()));
    }
    let halo2 = goes(Slot::Halo2, &sends.iso, root, open).and_then(|p| p.parent().map(Path::to_owned));
    halo2.filter(|p| p.is_dir()).or_else(|| open.and_then(Path::parent).map(Path::to_owned)).or_else(|| root.map(|r| r.join("disc")))
}

/// The rows of what goes to a device of `kind`: the folder, and a tick for
/// each disc that is in it.
pub(super) fn rows(ui: &Ui, kind: Kind, sends: &mut Sends, discs: &mut Discs, root: Option<&Path>, open: Option<&Path>, dialogs: bool) {
    let folder = folder_of(sends, root, open);
    if let Some(folder) = &folder {
        let looked = discs.looks();
        discs.turn(folder);
        if (looked || discs.take) && !discs.looks() && discs.of.as_ref() == Some(folder) && std::mem::take(&mut discs.take) {
            discs.take_up(sends);
        }
    }
    folder_row(ui, sends, discs, folder.as_deref(), dialogs);
    let external = kind.apple() && sends.external;
    for s in &SOURCES {
        let now = goes(s.slot, of(sends, s.slot), root, open);
        let mut files: Vec<(PathBuf, Option<u64>)> =
            discs.found.iter().filter(|(slot, ..)| *slot == s.slot).map(|(_, path, bytes)| (path.clone(), Some(*bytes))).collect();
        // One from elsewhere, or one that is gone, still says that it goes.
        if let Some(now) = &now
            && !files.iter().any(|(path, _)| path == now)
        {
            files.push((now.clone(), std::fs::metadata(now).ok().filter(|m| m.is_file()).map(|m| m.len())));
        }
        if files.is_empty() {
            missing(ui, s, sends, discs.looks(), dialogs);
            continue;
        }
        let only = files.len() == 1;
        for (n, (path, bytes)) in files.iter().enumerate() {
            let id = if n == 0 { s.id.to_owned() } else { format!("{}-{n}", s.id) };
            let mut on = now.as_ref() == Some(path);
            let label = match bytes {
                Some(bytes) => format!("{}, {}", file_name(path), size_words(*bytes)),
                None => format!("{} is not there", file_name(path)),
            };
            let about = format!("{}. {}", s.does, path.display());
            let off = (s.slot == Slot::Halo2 && only && on && bytes.is_some()).then_some("Every build needs the game's own disc");
            let note = if on && external && s.slot != Slot::Halo2 { "Goes beside the app" } else { "" };
            let row = crate::ui::kit::form::Property { note, ..prop(&id, Tip::new(s.name, s.does)) };
            row.form(ui, |_, _| {
                if button::check(ui, &id, &Tip::new(&label, &about), &mut on, false, off) {
                    *of(sends, s.slot) = if on { path.display().to_string() } else { leave_out(s.slot) };
                }
            });
            if bytes.is_none() {
                said(ui, Some(Level::Error), &format!("There is no file there for {}.", s.name));
            }
        }
    }
    if kind.apple() {
        packaging(ui, kind, &mut sends.external);
    }
}

/// The folder with the discs, and how the look in it stands.
fn folder_row(ui: &Ui, sends: &mut Sends, discs: &mut Discs, folder: Option<&Path>, dialogs: bool) {
    let after = match discs.found.len() {
        _ if discs.looks() => "Looking".to_owned(),
        0 => "No discs in it".to_owned(),
        1 => "1 disc".to_owned(),
        n => format!("{n} discs"),
    };
    let tip = Tip::new("Folder", "Where your disc images are. ick finds the ones in it, whatever they are called");
    let row = crate::ui::kit::form::Property { note: &after, ..prop("device-discs", tip) };
    row.form(ui, |w, _| {
        let browse = Button::new("device-discs-browse", "Choose…", "Picks the folder").beside_field();
        let room = if dialogs { w - browse.natural(ui) - space::icon() } else { w };
        let mut shown = discs.typed.clone().or_else(|| folder.map(|f| f.display().to_string())).unwrap_or_default();
        bar::action_group_spaced(ui, space::icon(), |row| {
            let changed = row.item(room, |ui| TextField::new("device-discs", tip, "The folder with your discs", room).show(ui, &mut shown));
            if changed {
                if Path::new(shown.trim()).is_dir() {
                    (sends.discs, discs.take) = (shown.trim().to_owned(), true);
                }
                discs.typed = Some(shown);
            } else if !ui.is_any_item_active() {
                discs.typed = None;
            }
            if dialogs
                && row.show(browse)
                && let Some(path) = FileDialog::new().set_title("The folder with your disc images").pick_folder()
            {
                (sends.discs, discs.take, discs.typed) = (path.display().to_string(), true, None);
                discs.of = None;
            }
        });
    });
}

/// A game with no disc in the folder: it can be picked from somewhere else.
fn missing(ui: &Ui, s: &Source, sends: &mut Sends, looks: bool, dialogs: bool) {
    prop(s.id, Tip::new(s.name, s.does)).form(ui, |w, _| {
        let browse_id = format!("{}-browse", s.id);
        let browse = Button::new(&browse_id, "Pick a file…", "Takes a disc image from another folder").beside_field();
        let browse_w = if dialogs { browse.natural(ui) } else { 0.0 };
        let state = if looks { "Looking" } else { "Not in this folder" };
        layout::across(ui, [w, size::field()], &[Len::REST, Len::Is(browse_w)], space::icon(), |n, cell| {
            if n == 0 {
                cell.stick(Stick::Left, [cell.width(), ui.text_line_height()]).draw(ui, |area| {
                    words::coloured(ui, t::DIM, words::fit(ui, state, area.width()));
                });
            } else if dialogs
                && browse.show(ui)
                && let Some(path) = disc_dialog().set_title(format!("The {} disc", s.name)).pick_file()
            {
                *of(sends, s.slot) = path.display().to_string();
            }
        });
    });
    if s.slot == Slot::Halo2 && !looks {
        said(ui, Some(Level::Error), "No Halo 2 disc is in this folder. Pick the folder that has it.");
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
    fn a_picked_folder_brings_the_game_and_its_maps_and_the_rest_waits_for_a_tick() {
        let found = [(Slot::Halo2, "/d/a.iso"), (Slot::MapPack, "/d/b.iso"), (Slot::Halo1, "/d/c.iso")];
        let discs = Discs { found: found.map(|(slot, path)| (slot, PathBuf::from(path), 1)).to_vec(), ..Discs::default() };
        let mut sends = Sends::default();
        discs.take_up(&mut sends);
        assert_eq!((sends.iso.as_str(), sends.mappack.as_str(), sends.halo1.as_str()), ("/d/a.iso", "/d/b.iso", ""));
        sends.halo1 = "/old/halo1.iso".into();
        discs.take_up(&mut sends);
        assert_eq!(sends.halo1, "/d/c.iso", "one that went along goes on from the new folder");
    }

    #[test]
    fn what_goes_is_the_usual_disc_until_another_is_ticked_or_it_is_left_out() {
        let t = crate::app::map_cards_tests::Temp::new("device-discs");
        std::fs::create_dir_all(t.0.join("disc")).unwrap();
        std::fs::write(t.0.join("disc/mappack.iso"), b"x").unwrap();
        let root = Some(t.0.as_path());
        assert_eq!(goes(Slot::MapPack, "", root, None), Some(t.0.join("disc/mappack.iso")));
        assert_eq!(goes(Slot::MapPack, &leave_out(Slot::MapPack), root, None), None);
        assert_eq!(goes(Slot::Halo2, "", root, None), None, "there is none");
        let gone = t.0.join("elsewhere/gone.iso");
        assert_eq!(goes(Slot::Halo2, gone.to_str().unwrap(), root, None), Some(gone), "one that is gone is still said");
        assert_eq!(goes(Slot::Halo1, &leave_out(Slot::Halo1), root, None), None);
        let disc = t.0.join("mine.iso");
        std::fs::write(&disc, b"x").unwrap();
        assert_eq!(goes(Slot::Halo2, "", root, Some(&disc)), Some(disc.clone()), "Play sends the open one");
        assert!(source_chip(Slot::Halo2, "", root, Some(&disc)).ok);
        assert_eq!(goes(Slot::Halo1, "", root, Some(&disc)), None, "and it is no other game");
        assert_eq!(folder_of(&Sends { iso: "/x/halo2.iso".into(), ..Sends::default() }, root, None), Some(t.0.join("disc")));
    }

    #[test]
    fn a_missing_halo_2_disc_is_said_and_a_blank_map_pack_is_auto() {
        let none = Path::new("/nonexistent-checkout");
        assert!(!source_chip(Slot::Halo2, "", Some(none), None).ok);
        assert!(!source_chip(Slot::Halo2, "/no/such.iso", Some(none), None).ok);
        assert!(source_chip(Slot::MapPack, "", Some(none), None).ok);
        assert_eq!(source_chip(Slot::MapPack, "off", Some(none), None).words, "Off");
        assert_eq!(source_chip(Slot::Halo1, "", Some(none), None).words, "Not included");
    }
}
