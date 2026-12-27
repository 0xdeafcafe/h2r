//! Where the disc is: the question while there is none, how far its tags
//! are read once it is answered, and the same again for a disc whose tags
//! were never read.

use std::path::{Path, PathBuf};

use cmd_import::Kind;
use dear_imgui_rs::Key;

use super::Pen;
use super::levels::Levels;
use crate::app::content_sources::{opens, source_id};
use crate::app::frame::plural;
use crate::app::level_catalog::{ContentSummary, StartState};
use crate::app::workspace::disc_summary;
use crate::app::{Action, App};
use crate::ui::file_dialog::FileDialog;
use crate::ui::games_page;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::Shot;
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Column;
use crate::ui::kit::start;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::words::Words;
use crate::ui::shell::Cx;

/// The widest a line of the page is.
const WIDE: f32 = 712.0;
const PART: f32 = 32.0;

#[derive(Default)]
pub(super) struct Disc {
    /// It was asked for, not needed.
    asked: bool,
    /// The field takes the usual path on the next frame.
    fill: bool,
    /// The path in the field.
    path: String,
    /// What is at a path: its maps and its bytes, or why it cannot be read.
    look: Option<(String, Result<(Vec<String>, u64), String>)>,
    /// Why the reading did not start.
    note: Option<String>,
    reading: Option<Reading>,
}

/// The disc that is being read.
struct Reading {
    path: PathBuf,
    /// Nothing could be opened before it: a level opens at its end.
    first: bool,
}

impl Disc {
    /// Ask for the disc on the page's next frame.
    pub(super) fn ask(&mut self) {
        (self.asked, self.fill, self.note) = (true, self.path.is_empty(), None);
    }

    /// Whether the page is the disc's: there is none, it was asked for, or
    /// it is being read. With a session held the page leads with that, and
    /// says itself when its disc is gone.
    pub(super) fn shows(&self, app: &App, found: &ContentSummary) -> bool {
        let none = found.state() == StartState::Empty && !app.session.is_open() && app.continue_check().is_none();
        self.asked || self.reading.is_some() || none
    }

    /// What is at the path in the field, read once.
    fn looked(&mut self) -> Option<&Result<(Vec<String>, u64), String>> {
        let path = self.path.trim();
        if path.is_empty() {
            return None;
        }
        if self.look.as_ref().is_none_or(|(p, _)| p != path) {
            self.note = None;
            self.look = Some((path.to_owned(), disc_summary(Path::new(path))));
        }
        self.look.as_ref().map(|(_, look)| look)
    }

    /// Read the tags of the disc in the field, and open it.
    fn begin(&mut self, cx: &mut Cx<'_, '_>, first: bool) {
        if !self.looked().is_some_and(Result::is_ok) {
            return;
        }
        let path = PathBuf::from(self.path.trim());
        if cx.app.source().map(editor_core::MapSource::path) != Some(path.as_path()) {
            cx.actions.push(Action::OpenSource(path.clone()));
        }
        match cx.app.workspace_extract(Some(path.clone()), None, false, None) {
            Ok(_) => self.reading = Some(Reading { path, first }),
            // It is open all the same. The page stays to say why.
            Err(why) => (self.asked, self.note) = (true, Some(why.to_string())),
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, found: &ContentSummary) {
        cx.app.frame.disc_asked = true;
        pen.w = pen.w.min(WIDE);
        let first = found.state() == StartState::Empty;
        if let Some(path) = cx.app.frame.disc_dropped.take() {
            self.path = path.display().to_string();
            self.begin(cx, first);
        }
        let running = cx.app.workspace.extraction();
        if let Some(done) = self.reading.take_if(|_| running.is_none()) {
            self.asked = false;
            let idle = cx.app.loaded_map().is_none() && cx.app.front_doc().is_none();
            if let Some(level) = read.to_begin().filter(|_| done.first && idle) {
                level.go(cx);
            }
            return;
        }
        match running {
            Some(so_far) => self.reads(cx, pen, read, so_far),
            None => self.question(cx, pen, first),
        }
        if !first {
            pen.gap(PART);
            let back = Button::new("workspace-home-back", "Back to the levels", "Leaves the disc for now. What is being read goes on").tone(Tone::Link);
            if pen.put(cx.ui, |_| back.show(cx.ui)) {
                (self.asked, self.reading, self.note) = (false, None, None);
            }
        }
    }

    /// How far it is, in the place of the question.
    fn reads(&self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, (done, of, last): (usize, usize, Option<String>)) {
        let ui = cx.ui;
        let fonts = cx.studio.fonts;
        let file = self.reading.as_ref().and_then(|r| r.path.file_name()).map(|n| n.to_string_lossy().into_owned());
        pen.say(ui, &fonts, Words::Title, &format!("Reading {}", file.as_deref().unwrap_or("the disc")));
        pen.gap(space::ICON);
        pen.tell(ui, Words::Dim, "It is read once. A level can be opened while it goes on.");
        pen.gap(space::EDGE);
        let share = (of > 0).then(|| done as f32 / of as f32);
        let amount = if of > 0 { format!("{done} of {}", plural(of, "map", "maps")) } else { String::new() };
        pen.put(ui, |w| start::work(ui, "start-reading", "Reading the tags", &amount, share, None, w));
        if let Some(last) = last {
            pen.tell(ui, Words::Dim, &last);
        }
        let Some(level) = read.to_begin() else { return };
        pen.gap(PART);
        let picture = level.shown(cx);
        let tip = Tip::new(&level.title, "Opens the level now").key(Bound::Own("Return"));
        let shot = Shot { id: "start-first", tip, note: "Can be opened now", picture, icon: Icon::Level, selected: false, off: None };
        if pen.put(ui, |w| shot.show(ui, w.min(super::levels::SHOT))).clicked {
            level.go(cx);
        }
    }

    fn question(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, first: bool) {
        let ui = cx.ui;
        let fonts = cx.studio.fonts;
        if std::mem::take(&mut self.fill) {
            let open = cx.app.source().map(|s| s.path().to_owned());
            self.path = editor_core::default_disc(open).map(|p| p.display().to_string()).unwrap_or_default();
        }
        pen.say(ui, &fonts, Words::Title, "Where is your Halo 2 disc?");
        pen.gap(space::ICON);
        pen.tell(ui, Words::Dim, "ick reads levels, tags and sounds straight from a disc image or a folder of map files. It never changes them.");
        pen.gap(16.0);
        self.field(cx, pen, first);
        if let Some(why) = &self.note {
            pen.gap(space::WORD);
            pen.tell(ui, Words::Bad, &format!("The tags are not being read: {why}"));
        }
        pen.gap(PART);
        self.table(cx, pen, first);
        pen.gap(PART);
        pen.say(ui, &fonts, Words::Strong, "Then");
        pen.gap(space::ICON);
        let keeps = format!("Reads the tags of every level, once, and keeps them in {}", cx.app.tags_root().display());
        let begins = if self.has("coagulation") { "Opens Coagulation" } else { "Opens the first level" };
        let steps = [keeps.as_str(), begins];
        pen.put(ui, |w| start::steps(ui, &steps[..if first { 2 } else { 1 }], w));
    }

    /// Whether the disc in the field has `map`. True while it is not known.
    fn has(&self, map: &str) -> bool {
        !matches!(&self.look, Some((_, Ok((maps, _)))) if !maps.iter().any(|m| m.eq_ignore_ascii_case(map)))
    }

    /// The path, and the buttons beside it.
    fn field(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, first: bool) {
        let ui = cx.ui;
        let ready = self.looked().map(Result::is_ok);
        let no_dialogs = (!cx.studio.dialogs).then_some(games_page::NO_WINDOW);
        let read = Button::new("start-disc-use", "Use it", "Opens it and reads its tags")
            .tone(Tone::Primary)
            .key(Bound::Own("Return"))
            .off((ready != Some(true)).then_some("There is no Halo 2 at this path"));
        let file = Button::new("start-disc-file", "Choose\u{2026}", "Picks a disc image or a map file").off(no_dialogs);
        let folder = Button::new("start-disc-folder", "Folder\u{2026}", "Picks a folder of map files").off(no_dialogs);
        // With nothing in the field, choosing is the one thing to do.
        let all = if ready.is_some() { vec![read, file, folder] } else { vec![file.tone(Tone::Primary), folder] };
        let taken: f32 = all.iter().map(|b| b.natural(ui) + space::WORD).sum();
        let room = pen.w - taken;
        let y = pen.y;
        let tip = Tip::new("Halo 2 disc", "A disc image, a map file or a folder of map files");
        let entered = pen.put(ui, |_| {
            TextField::new("start-disc", tip, "Drop a file or a folder here", room).show(ui, &mut self.path);
            ui.is_item_deactivated() && ui.is_key_pressed(Key::Enter)
        });
        let mut x = pen.x + room + space::WORD;
        let mut hit = None;
        for (n, button) in all.iter().enumerate() {
            ui.set_cursor_screen_pos([x, y]);
            if button.beside_field().show(ui) {
                hit = Some(n);
            }
            x += button.natural(ui) + space::WORD;
        }
        pen.y = y + size::FIELD;
        let hit = hit.map(|n| if ready.is_some() { n } else { n + 1 });
        let picked = match hit {
            Some(1) => FileDialog::new().set_title("Choose the Halo 2 disc").add_filter("Disc image or map", &["iso", "xiso", "map"]).pick_file(),
            Some(2) => FileDialog::new().set_title("Choose a folder of maps").pick_folder(),
            _ => None,
        };
        let chosen = picked.is_some();
        if let Some(path) = picked {
            self.path = path.display().to_string();
        }
        self.says(cx, pen);
        // One that was picked is the answer, as one dropped is.
        if chosen || entered || hit == Some(0) {
            self.begin(cx, first);
        }
    }

    /// What is at the path.
    fn says(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen) {
        let path = PathBuf::from(self.path.trim());
        let Some(look) = self.looked() else { return };
        pen.gap(space::WORD);
        match look {
            Ok((maps, bytes)) => {
                let size = *bytes as f64 / 1_073_741_824.0;
                let mut words = format!("{}, {size:.1} GB to read.", plural(maps.len(), "map", "maps"));
                if let Some(pack) = pack_beside(&path) {
                    words.push_str(&format!(" {} is beside it, and is read too.", pack.file_name().unwrap_or_default().to_string_lossy()));
                }
                pen.tell(cx.ui, Words::Dim, &words);
            }
            Err(why) => pen.tell(cx.ui, Words::Bad, why),
        }
    }

    /// The games in the disc folder.
    fn table(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, first: bool) {
        let ui = cx.ui;
        let fonts = cx.studio.fonts;
        pen.say(ui, &fonts, Words::Strong, "Found in the disc folder");
        pen.gap(space::WORD);
        let rows = sources(cx.app);
        if rows.is_empty() {
            let words = match cx.app.content_folder() {
                _ if cx.app.content_scanning() => "Looking\u{2026}".to_owned(),
                Some(folder) => format!("Nothing yet. ick looks in {}", folder.display()),
                None => "There is no disc folder yet.".to_owned(),
            };
            pen.tell(ui, Words::Dim, &words);
            pen.gap(space::ICON);
            let off = (!cx.studio.dialogs).then_some(games_page::NO_WINDOW);
            let choose = Button::new("start-content-folder", "Choose the folder\u{2026}", "Picks the folder your discs and maps are in").tone(Tone::Link).off(off);
            if pen.put(ui, |_| choose.show(ui)) {
                games_page::choose_folder(cx.app);
            }
            return;
        }
        let columns = [("", 32.0), ("Game", 140.0), ("Where", 0.0), ("Has", 110.0), ("", 100.0)].map(|(title, width)| Column { title, width, right: false });
        let tall = size::BAND + rows.len() as f32 * size::ROW;
        let mut hit = None;
        pen.put(ui, |w| {
            scroll(ui, "##start-sources", [w, tall], || {
                start::sources_head(ui, &columns);
                for (n, row) in rows.iter().enumerate() {
                    let cells = [row.game.as_str(), row.place.as_str(), row.has.as_str()];
                    if start::source(ui, &format!("start-source-{n}"), row.icon, &columns, &cells, row.act, row.does, row.off) {
                        hit = Some(n);
                    }
                }
            });
        });
        let Some(row) = hit.and_then(|n| rows.get(n)) else { return };
        if row.kind == Kind::Halo2Xbox {
            self.path = row.path.display().to_string();
            self.begin(cx, first);
        } else {
            cx.studio.workspace.games.show_conversions(vec![row.id.clone()]);
            cx.app.dispatch(Action::OpenPage("games".into()));
        }
    }
}

/// A game in the disc folder, and the one thing to do about it.
struct Source {
    id: String,
    kind: Kind,
    path: PathBuf,
    icon: Icon,
    game: String,
    place: String,
    has: String,
    act: &'static str,
    does: &'static str,
    off: Option<&'static str>,
}

fn sources(app: &App) -> Vec<Source> {
    let Some(found) = app.content() else { return Vec::new() };
    let row = |s: &cmd_import::Source| {
        let own = s.kind == Kind::Halo2Xbox;
        let there = app.content_state(s) == "installed";
        let (act, does) = match (own, there) {
            (true, _) => ("Use this", "Opens it and reads its tags"),
            (false, true) => ("Show", "Opens Games on it"),
            (false, false) => ("Bring in", "Opens Games, where its levels are converted"),
        };
        Source {
            id: source_id(s),
            kind: s.kind,
            path: s.path.clone(),
            icon: if own || there { Icon::Done } else { Icon::Info },
            game: app.source_display_name(s),
            place: place(&found.folder, &s.path),
            has: plural(s.maps.len(), "map", "maps"),
            act,
            does,
            off: opens(s.kind).err(),
        }
    };
    found.scan.sources.iter().map(row).collect()
}

/// Where a source is, from the disc folder on: "disc / halo2.iso".
fn place(folder: &Path, path: &Path) -> String {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(inside) = path.strip_prefix(folder) else { return path.display().to_string() };
    let parts = std::iter::once(name).chain(inside.components().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    parts.filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" / ")
}

/// A Map Pack image beside the disc, if one is there.
fn pack_beside(disc: &Path) -> Option<PathBuf> {
    let files = std::fs::read_dir(disc.parent()?).ok()?;
    files.flatten().map(|e| e.path()).find(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_lowercase();
        p != disc && name.contains("mappack") && name.ends_with(".iso")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_placed_from_the_disc_folder_on() {
        let folder = Path::new("/games/disc");
        assert_eq!(place(folder, Path::new("/games/disc/halo2.iso")), "disc / halo2.iso");
        assert_eq!(place(folder, Path::new("/games/disc/ce/maps")), "disc / ce / maps");
        assert_eq!(place(folder, folder), "disc");
        assert_eq!(place(folder, Path::new("/elsewhere/halo2.iso")), "/elsewhere/halo2.iso");
    }

    #[test]
    fn a_map_pack_beside_the_disc_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let disc = dir.path().join("halo2.iso");
        std::fs::write(&disc, b"").unwrap();
        assert_eq!(pack_beside(&disc), None);
        let pack = dir.path().join("Halo2_MapPack.iso");
        std::fs::write(&pack, b"").unwrap();
        assert_eq!(pack_beside(&disc), Some(pack));
    }
}
