//! The About pane: the package's picture, its name and words, who made it,
//! its marks, and how much it changes.
//!
//! Words go to the package once they are typed, when the field is left or
//! Return is pressed, and Escape leaves them as they were.

use dear_imgui_rs::Ui;
use serde_json::{Value, json};

use super::items::Pictures;
use super::command;
#[cfg(feature = "native")]
use crate::app::Action;
use crate::app::package_doc::method as m;
use crate::app::patch_store::SCRATCH;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{TextField, area};
use crate::ui::kit::form::{Property, band};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{thumbnail, words_in};
use crate::ui::shell::Cx;

/// A line of the package's words.
struct Line {
    /// What `package.set` calls it.
    path: &'static str,
    name: &'static str,
    does: &'static str,
    hint: &'static str,
    /// Lines of text it has room for.
    rows: usize,
}

const NAME: Line = Line { path: "name", name: "Name", does: "What players see it called. Its ID stays as it is", hint: "", rows: 1 };

const WORDS: [Line; 1] =
    [Line { path: "description", name: "Description", does: "What it does, for whoever is choosing what to install", hint: "", rows: 5 }];

const CREDIT: [Line; 5] = [
    Line { path: "credit.authors", name: "Made by", does: "Everyone who made it, with a comma between them", hint: "Names", rows: 1 },
    Line { path: "credit.release", name: "Release", does: "Its version, or the name it first came out under", hint: "2", rows: 1 },
    Line { path: "credit.released", name: "Released", does: "The day it first came out, as 2006-04-21, 2006-04 or 2006", hint: "2006-04-21", rows: 1 },
    Line { path: "credit.source_url", name: "From", does: "The page it came from", hint: "https://", rows: 1 },
    Line { path: "credit.notes", name: "Notes", does: "Anything else to say about who made it", hint: "", rows: 3 },
];

/// What the field of `path` shows of `read`.
fn shown(read: &Value, path: &str) -> String {
    let at = match path.split_once('.') {
        Some((table, key)) => &read[table][key],
        None => &read["package"][path],
    };
    match at {
        Value::Array(names) => names.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
        other => other.as_str().unwrap_or_default().to_owned(),
    }
}

/// What `package.set` is given for `typed` words; `None` when they are what
/// is there, or a name would be left empty.
fn wrote(read: &Value, path: &str, typed: &str) -> Option<Value> {
    let typed = typed.trim();
    if typed == shown(read, path).trim() || (path == NAME.path && typed.is_empty()) {
        return None;
    }
    Some(if path == "credit.authors" {
        json!(typed.split(',').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>())
    } else if typed.is_empty() {
        Value::Null
    } else {
        json!(typed)
    })
}

struct Typed {
    package: String,
    path: &'static str,
    words: String,
    active: bool,
}

pub(super) struct About {
    typed: Vec<Typed>,
    naming: Option<crate::ui::kit::rename::Draft<(String, String)>>,
    #[cfg(feature = "native")]
    pub(super) repository: Option<String>,
    words: bool,
    credit: bool,
    changes: bool,
}

impl Default for About {
    fn default() -> Self {
        Self { typed: Vec::new(), naming: None, #[cfg(feature = "native")] repository: None, words: true, credit: true, changes: true }
    }
}

const PICTURE: &str = "##package-picture-list";
const PICTURE_H: f32 = 160.0;

/// Asks for a PNG or a JPEG, which becomes the picture of package `id`.
#[cfg(feature = "native")]
fn pick(cx: &mut Cx<'_, '_>, id: &str) {
    let ask = FileDialog::new().set_title("A picture for the package").add_filter("Pictures", &["png", "jpg", "jpeg"]);
    if let Some(file) = ask.pick_file() {
        command(cx, m::PACKAGE_PICTURE, json!({"id": id, "file": file}));
    }
}

#[cfg(not(feature = "native"))]
fn pick(cx: &mut Cx<'_, '_>, id: &str) {
    cx.app.ask_picture(&crate::app::packages::picture_for(id));
}

/// The browser's picker answers in a later frame.
#[cfg(not(feature = "native"))]
fn picked(cx: &mut Cx<'_, '_>, id: &str) {
    if cx.app.picture_is_here(&crate::app::packages::picture_for(id)) {
        command(cx, m::PACKAGE_PICTURE, json!({"id": id, "picked": true}));
    }
}

/// Why the view's own picture, and the level's, can't be taken.
#[cfg(feature = "native")]
fn views_off(cx: &Cx<'_, '_>) -> [Option<&'static str>; 2] {
    [cx.app.loaded_map().is_none().then_some("Open a level first"), cx.app.picture_off()]
}

#[cfg(not(feature = "native"))]
fn views_off(_cx: &Cx<'_, '_>) -> [Option<&'static str>; 2] {
    let grey = "Not in the browser: the page draws a level in grey, without its art";
    [Some(grey), Some("Not in the browser: it is made from the game's own picture of the level")]
}

impl About {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, read: &Value) {
        let ui = cx.ui;
        let built_in = (read["editable"] != true).then_some("It comes with the game");
        let id = read["id"].as_str().unwrap_or_default();
        scroll(ui, "##package-about", cx.room, || {
            self.picture(cx, pictures, read);
            marks(ui, read);
            #[cfg(feature = "native")]
            if read["editable"] == true
                && id != SCRATCH
                && let Some(dir) = read["dir"].as_str()
            {
                let off = (read["from_disc"] == true).then_some("Built from your disc. Its files stay here");
                if Button::new("package-keep-in-git", "Keep in Git…", "Opens the package folder and its versions").off(off).show(ui) {
                    self.repository = Some(dir.to_owned());
                }
            }
            band(ui, "package-words", "Words", "", &mut self.words);
            if self.words {
                let kept = built_in.or((id == SCRATCH).then_some("Unsorted keeps its name"));
                self.name(cx, read, id, kept);
                for line in &WORDS {
                    self.line(ui, read, id, line, built_in);
                }
                let fixed = Property { id: "package-id", tip: Tip::new("ID", "What other packages and the game call it. It never changes"), fixed: true, ..Property::default() };
                fixed.show(ui, |_, _| crate::ui::kit::bar::said(ui, id));
            }
            band(ui, "package-credit", "Who made it", "", &mut self.credit);
            if self.credit {
                for line in &CREDIT {
                    self.line(ui, read, id, line, built_in);
                }
            }
            changes(cx, read, &mut self.changes);
            #[cfg(feature = "native")]
            if let Some(dir) = read["dir"].as_str()
                && Button::new("package-show-folder", "Show its folder", "Shows its files outside Studio").show(ui)
            {
                crate::ui::screens::changes::command::reveal(cx, std::path::Path::new(dir));
            }
            if read["editable"] == true
                && Button::new("package-saved-entries", "Saved entries", "Lists each save, who made it and what it changed").show(ui)
            {
                cx.app.open_package_saves(id);
            }
        });
        self.settle(cx, read);
    }

    fn name(&mut self, cx: &mut Cx<'_, '_>, read: &Value, id: &str, off: Option<&str>) {
        use crate::ui::kit::rename::{self, Draft};

        let ui = cx.ui;
        let old = shown(read, NAME.path);
        let key = (id.to_owned(), old.clone());
        let tip = Tip::new(NAME.name, NAME.does);
        let property = Property { id: "package-name", tip, fixed: true, ..Property::default() };
        property.show(ui, |w, _| {
            let field = TextField::new("package-name", tip, NAME.hint, w).off(off);
            if off.is_some() {
                let mut name = old;
                field.show(ui, &mut name);
                self.naming = None;
                return;
            }
            if self.naming.as_ref().is_none_or(|draft| draft.of != key) {
                self.naming = Some(Draft::new(key, &old).unfocused());
            }
            let draft = self.naming.as_mut().expect("package name is visible");
            if draft.show_checked(ui, field, |name| cx.app.rename_package_document(name)).is_some() {
                self.naming = None;
            } else if rename::focused(ui) {
                draft.focus();
            }
        });
    }

    /// Leaving one field commits it even when the next is already active.
    fn settle(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        self.typed.retain_mut(|t| {
            if read["id"] != t.package.as_str() || std::mem::take(&mut t.active) {
                return true;
            }
            if let Some(value) = wrote(read, t.path, &t.words) {
                command(cx, m::PACKAGE_SET, json!({"id": t.package, "path": t.path, "value": value}));
            }
            false
        });
    }

    /// `off` is why it can't be typed in.
    fn line(&mut self, ui: &Ui, read: &Value, id: &str, line: &Line, off: Option<&str>) {
        let draft = self.typed.iter().position(|t| t.path == line.path && t.package == id);
        let mut words = draft.map_or_else(|| shown(read, line.path), |i| self.typed[i].words.clone());
        let (tip, key) = (Tip::new(line.name, line.does), format!("package-{}", line.path.replace('.', "-")));
        let (mut changed, mut active, mut cancel) = (false, false, false);
        Property { id: &key, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            changed = if line.rows > 1 && off.is_none() {
                area(ui, &key, tip, &mut words, [w, line.rows as f32 * size::row()])
            } else {
                TextField::new(&key, tip, line.hint, w).off(off).show(ui, &mut words)
            };
            active = ui.is_item_active();
            cancel = crate::ui::interact::cancelled_edit(ui);
        });
        if let Some(i) = draft {
            self.typed.swap_remove(i);
        }
        if !cancel && (changed || draft.is_some()) {
            self.typed.push(Typed { package: id.to_owned(), path: line.path, words, active });
        }
    }

    fn picture(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, read: &Value) {
        let ui = cx.ui;
        let (dir, image) = (read["dir"].as_str(), read["package"]["image"].as_str());
        let picture = dir.zip(image).and_then(|(dir, image)| pictures.file(cx, dir, image));
        let local = read["editable"] == true;
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * space::edge();
        ui.set_cursor_screen_pos([x + space::edge(), y + space::edge()]);
        let tip = Tip::new("Picture", "What players see it by. A press picks another").note(image.unwrap_or_default());
        let (id, sides) = picture.map_or((None, [1, 1]), |(p, s)| (Some(p), s));
        if thumbnail(ui, "package-picture", &tip, id, sides, [w, PICTURE_H]) {
            if local {
                menu::open_below(ui, PICTURE, false);
            } else {
                cx.app.info("It comes with the game, so its picture stays as it is");
            }
        }
        let id = read["id"].as_str().unwrap_or_default();
        #[cfg(not(feature = "native"))]
        picked(cx, id);
        if let Some(_list) = menu::popup(ui, PICTURE) {
            let no_dialogs = (!cx.studio.dialogs).then_some("File pickers open in the window only");
            if MenuRow::new("package-picture-file", "From a file\u{2026}").does("A PNG or JPEG of up to 512 KB").off(no_dialogs).show(ui) {
                pick(cx, id);
            }
            let [no_view, no_level] = views_off(cx);
            if MenuRow::new("package-picture-view", "What the view shows").does("The open level as the World's view has it now").off(no_view).show(ui) {
                command(cx, m::PACKAGE_PICTURE, json!({"id": id, "view": true}));
            }
            if MenuRow::new("package-picture-level", "The open level's picture\u{2026}").does("Frames the one the game lists the level by, in the World").off(no_level).show(ui) {
                #[cfg(feature = "native")]
                cx.actions.push(Action::LevelPicture);
            }
            menu::rule(ui);
            let none = image.is_none().then_some("It has no picture");
            if MenuRow::new("package-picture-none", "No picture").does("Takes the picture off").off(none).show(ui) {
                command(cx, m::PACKAGE_PICTURE, json!({"id": id, "clear": true}));
            }
        }
        end_at(ui, [x, y + PICTURE_H + 2.0 * space::edge()]);
    }
}

/// What is always so of the package, each on a line of its own.
fn marks(ui: &Ui, read: &Value) {
    let mut said: Vec<(Level, String)> = Vec::new();
    if read["from_disc"] == true {
        let here = if host_shell::host() == host_shell::Host::Browser { "in this browser" } else { "on this Mac" };
        said.push((Level::Info, format!("Built from your disc. It stays {here}")));
    }
    if read["editable"] != true {
        said.push((Level::Info, "It comes with the game. Make a package of your own to change it".to_owned()));
    }
    if read["target"] == true {
        said.push((Level::Done, "What you save goes in it".to_owned()));
    }
    if read["on"] != true {
        said.push((Level::Warning, read["why"].as_str().map_or_else(|| "It is off: the game leaves it out".to_owned(), str::to_owned)));
    }
    for (level, words) in said {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * space::edge();
        ui.set_cursor_screen_pos([x + space::edge(), y]);
        feedback::explain(ui, level, &words, w);
        end_at(ui, [x, ui.cursor_screen_pos()[1] + space::icon()]);
    }
}

/// How much it changes, and the way to what was done to it.
fn changes(cx: &mut Cx<'_, '_>, read: &Value, open: &mut bool) {
    let ui = cx.ui;
    let id = read["id"].as_str().unwrap_or_default();
    let summaries = cx.app.package_summaries();
    let Some(summary) = summaries.iter().find(|s| s.id == id) else { return };
    band(ui, "package-changes", "Changes", &summary.changes.to_string(), open);
    if !*open {
        return;
    }
    let unsaved = if read["target"] == true { cx.app.unsaved_count() } else { 0 };
    let words = match unsaved {
        0 => format!("{}, all saved", summary.line()),
        n => format!("{}, and {n} not saved yet", summary.line()),
    };
    words_in(ui, &words);
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::edge(), y]);
    if Button::new("package-changes-open", "Its history", "Everything that was done to it, in History, and the way to undo each").show(ui) {
        cx.app.changes_past(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_that_changed_are_written() {
        let read = json!({"package": {"name": "Review", "description": "Old"}, "credit": {"authors": ["Ann", "Bo"]}});
        assert_eq!(shown(&read, "credit.authors"), "Ann, Bo");
        assert_eq!(wrote(&read, "name", "Review "), None);
        assert_eq!(wrote(&read, "name", "  "), None, "a package always has a name");
        assert_eq!(wrote(&read, "name", " ReviewUX"), Some(json!("ReviewUX")));
        assert_eq!(wrote(&read, "description", ""), Some(Value::Null));
        assert_eq!(wrote(&read, "credit.authors", "Ann, Bo,, Cy "), Some(json!(["Ann", "Bo", "Cy"])));
        assert_eq!(wrote(&read, "credit.notes", ""), None);
    }
}
