//! The About pane: the package's picture, its name and words, who made it,
//! its marks, and how much it changes.
//!
//! Leaving a field keeps the edit. Return keeps single-line fields and
//! Escape restores the original text.

use dear_imgui_rs::{InputTextMultilineFlags, Ui};
use serde_json::{Value, json};

use super::items::Pictures;
use super::command;
use crate::app::Action;
use crate::app::package_doc::method as m;
use crate::app::patch_store::SCRATCH;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Boxed, TextField};
use crate::ui::kit::form::{self, Property, band};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{Touch, scroll};
use crate::ui::screens::parts::{thumbnail, words_in};
use crate::ui::shell::Cx;

mod listing;

/// A line of the package's words.
#[derive(Clone, Copy)]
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

const DESCRIPTION: Line = Line {
    path: "description",
    name: "Description",
    does: "What it does, for whoever is choosing what to install",
    hint: "",
    rows: 5,
};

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

#[derive(Default)]
struct Fields {
    typed: Vec<Typed>,
    naming: Option<Draft<(String, String)>>,
}

pub(super) struct About {
    fields: Fields,
    listing_fields: Fields,
    listing_picture: Option<listing::PictureTarget>,
    listing_preview: bool,
    listing_credit: bool,
    #[cfg(feature = "native")]
    pub(super) repository: Option<String>,
    words: bool,
    credit: bool,
    changes: bool,
}

impl Default for About {
    fn default() -> Self {
        Self {
            fields: Fields::default(),
            listing_fields: Fields::default(),
            listing_picture: None,
            listing_preview: true,
            listing_credit: false,
            #[cfg(feature = "native")]
            repository: None,
            words: true,
            credit: true,
            changes: true,
        }
    }
}

const PICTURE: &str = "##package-picture-list";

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
    if cx.app.picture_is_here(&crate::app::packages::picture_for(id))
        && !cx.actions.iter().any(|action| matches!(action, Action::PackageCommand { method, params }
            if *method == m::PACKAGE_PICTURE && params["id"] == id && params["picked"] == true))
    {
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
    pub(super) fn listing(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, read: &Value) {
        let ui = cx.ui;
        let id = read["id"].as_str().unwrap_or_default();
        let off = (read["editable"] != true).then_some("It comes with the game");
        let focus_title = super::share::take_listing_focus(cx.app);
        self.listing_preview |= focus_title;
        self.listing_picture = None;
        form::page(ui, "package-listing", || {
            band(ui, "package-listing-preview", "What players will see", "", &mut self.listing_preview);
            if !self.listing_preview {
                return;
            }
            let fields_height = 3.0 * size::form_row() + size::PACKAGE_DESCRIPTION + 2.0 * size::form_field();
            let sections_height = 2.0 * size::BAND + 2.0 * space::GROUP;
            let room = Area::here(ui, [ui.content_region_avail()[0], cx.room[1]]);
            let cover = room.rows(&[Len::at_least(size::LEVEL_PICTURE), Len::Is(fields_height + sections_height)], 0.0)[0];
            self.listing_picture = cover.draw(ui, |area| listing::picture(cx, pictures, read, area)).flatten();
            let fields = &mut self.listing_fields;
            let name_off = off.or((id == SCRATCH).then_some("Unsorted keeps its name"));
            fields.name(cx, read, id, true, name_off, focus_title);
            fields.line(ui, read, id, &DESCRIPTION, off, true);
            for line in &CREDIT[..2] {
                fields.line(ui, read, id, line, off, true);
            }
            form::section(ui, "package-listing-credit", "More about this release", "", &mut self.listing_credit, || {
                for line in &CREDIT[2..] {
                    fields.line(ui, read, id, line, off, true);
                }
            });
        });
        self.listing_fields.settle(cx, read);
    }

    /// The host asks only while Sharing is the active document view.
    /// `point` is the drop position in ImGui points for this window.
    pub(super) fn listing_picture_at(&self, read: &Value, point: [f32; 2]) -> Option<&str> {
        self.listing_picture.as_ref()?.at(read, point)
    }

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
                self.fields.name(cx, read, id, false, kept, false);
                self.fields.line(ui, read, id, &DESCRIPTION, built_in, false);
                let fixed = Property { id: "package-id", tip: Tip::new("ID", "What other packages and the game call it. It never changes"), fixed: true, ..Property::default() };
                fixed.show(ui, |_, _| crate::ui::kit::bar::said(ui, id));
            }
            band(ui, "package-credit", "Who made it", "", &mut self.credit);
            if self.credit {
                for line in &CREDIT {
                    self.fields.line(ui, read, id, line, built_in, false);
                }
            }
            changes(cx, read, &mut self.changes);
            #[cfg(feature = "native")]
            if let Some(dir) = read["dir"].as_str()
                && Row::new("package-show-folder", "Show its folder")
                    .pitch(size::TABLE_ROW)
                    .icon(Icon::FolderOpen)
                    .does("Shows its files outside Studio")
                    .show(ui)
                    .clicked
            {
                cx.actions.push(Action::RevealPath(dir.to_owned()));
            }
            if read["editable"] == true
                && Row::new("package-saved-entries", "Saved entries")
                    .pitch(size::TABLE_ROW)
                    .icon(Icon::List)
                    .does("Lists each save, who made it and what it changed")
                    .show(ui)
                    .clicked
            {
                cx.app.open_package_saves(id);
            }
        });
        self.fields.settle(cx, read);
    }
}

impl Fields {
    fn name(&mut self, cx: &mut Cx<'_, '_>, read: &Value, id: &str, listing: bool, off: Option<&str>, focus: bool) {
        let ui = cx.ui;
        let old = shown(read, NAME.path);
        let key = (id.to_owned(), old.clone());
        let tip = Tip::new(if listing { "Title" } else { NAME.name }, NAME.does).note("Return keeps it. Escape puts it back");
        let property = Property { id: "package-name", tip, fixed: true, ..Property::default() };
        let draw = |w, _: &Touch| {
            if off.is_some() {
                let mut name = old;
                TextField::new("package-name", tip, NAME.hint, w).off(off).show(ui, &mut name);
                self.naming = None;
                return;
            }
            if self.naming.as_ref().is_none_or(|draft| draft.of != key) {
                self.naming = Some(Draft::new(key, &old).unfocused());
            }
            let draft = self.naming.as_mut().expect("package name is visible");
            if focus {
                draft.focus();
            }
            let field = Boxed { tip, width: w, ..Boxed::default() };
            if draft.boxed_checked(ui, "##package-name", field, NAME.hint, |name| cx.app.rename_package_document(name)).is_some() {
                self.naming = None;
            } else if rename::focused(ui) {
                draft.focus();
            }
        };
        if listing {
            property.form(ui, draw);
        } else {
            property.show(ui, draw);
        }
    }

    /// Leaving one field commits it even when the next is already active.
    fn settle(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        self.typed.retain_mut(|t| {
            if read["id"] != t.package.as_str() || read["editable"] != true {
                return false;
            }
            if std::mem::take(&mut t.active) {
                return true;
            }
            if let Some(value) = wrote(read, t.path, &t.words) {
                command(cx, m::PACKAGE_SET, json!({"id": t.package, "path": t.path, "value": value}));
            }
            false
        });
    }

    /// `off` is why it can't be typed in.
    fn line(&mut self, ui: &Ui, read: &Value, id: &str, line: &Line, off: Option<&str>, keep_on_return: bool) {
        let draft = self.typed.iter().position(|t| t.path == line.path && t.package == id);
        let mut words = draft.map_or_else(|| shown(read, line.path), |i| self.typed[i].words.clone());
        let tip = Tip::new(line.name, line.does);
        let description = line.path == DESCRIPTION.path;
        let tip = if keep_on_return {
            tip.note("Return keeps it. Escape puts it back")
        } else if description && off.is_none() {
            tip.note("Return starts a new line. Escape puts it back")
        } else {
            tip
        };
        let key = format!("package-{}", line.path.replace('.', "-"));
        let (mut changed, mut active, mut cancel) = (false, false, false);
        let property = Property { id: &key, tip, fixed: true, ..Property::default() };
        let draw = |w, _: &Touch| {
            changed = if line.rows > 1 && off.is_none() {
                let flags = if keep_on_return {
                    InputTextMultilineFlags::CTRL_ENTER_FOR_NEW_LINE | InputTextMultilineFlags::WORD_WRAP
                } else if description {
                    InputTextMultilineFlags::WORD_WRAP
                } else {
                    InputTextMultilineFlags::empty()
                };
                let height = match (description, keep_on_return) {
                    (true, true) => size::PACKAGE_DESCRIPTION,
                    (true, false) if draft.is_none() && words.trim().is_empty() => size::PROPERTY,
                    _ => line.rows as f32 * size::row(),
                };
                field::area_flags(ui, &key, tip, &mut words, [w, height], flags)
            } else {
                TextField::new(&key, tip, line.hint, w).off(off).show(ui, &mut words)
            };
            active = ui.is_item_active() && !field::returned(ui);
            cancel = crate::ui::interact::cancelled_edit(ui);
        };
        if keep_on_return {
            property.form(ui, draw);
        } else {
            property.show(ui, draw);
        }
        if let Some(i) = draft {
            self.typed.swap_remove(i);
        }
        if off.is_none() && !cancel && (changed || draft.is_some()) {
            self.typed.push(Typed { package: id.to_owned(), path: line.path, words, active });
        }
    }
}

impl About {
    fn picture(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures, read: &Value) {
        let ui = cx.ui;
        let (dir, image) = (read["dir"].as_str(), read["package"]["image"].as_str());
        let picture = dir.zip(image).and_then(|(dir, image)| pictures.file(cx, dir, image));
        let local = read["editable"] == true;
        let tip = Tip::new("Picture", "What players see it by. A press picks another").note(image.unwrap_or_default());
        let (id, sides) = picture.map_or((None, [1, 1]), |(p, s)| (Some(p), s));
        layout::column(ui, |column| column.inset(Pad::all(space::edge()), |column| {
            column.band(size::SCREEN_STRIP[0], |area| {
                if thumbnail(ui, "package-picture", &tip, id, sides, area.size()) {
                    if local {
                        menu::open_below(ui, PICTURE, false);
                    } else {
                        cx.app.info("It comes with the game, so its picture stays as it is");
                    }
                }
                picture_menu(cx, read);
            });
        }));
    }
}

fn picture_menu(cx: &mut Cx<'_, '_>, read: &Value) {
    let ui = cx.ui;
    let id = read["id"].as_str().unwrap_or_default();
    let image = read["package"]["image"].as_str();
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
    layout::column(ui, |column| column.inset(Pad::sides(space::edge(), 0.0), |column| {
        column.gap(space::icon());
        for (level, words) in said {
            column.put(|width| feedback::explain(ui, level, &words, width));
        }
    }));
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
    if Row::new("package-changes-open", "Its history")
        .pitch(size::TABLE_ROW)
        .icon(Icon::Clock)
        .does("Everything that was done to it, in History, and the way to undo each")
        .show(ui)
        .clicked
    {
        cx.app.changes_past(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_fields_keep_edits_on_return_or_focus_loss_and_cancel_on_escape() {
        use dear_imgui_rs::Key;

        use crate::app::changes_view::View;
        use crate::app::package_share::tests::{EDIT_ITEM, package};
        use crate::app::{Action, App};
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::play::testing::Temp;
        use crate::script::{Button, Step};

        const TITLE: &str = "##package-listing>##package-name";
        const DESCRIPTION: &str = "##package-listing>##package-description";
        const RELEASE: &str = "##package-listing>##package-credit-release";
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let temp = Temp::new("package-listing-words");
        let data = temp.0.join("data");
        package(&data, "", EDIT_ITEM);
        let mut app = App::new();
        app.set_data_root(data);
        app.dispatch(Action::OpenAsset { asset: "package:mine".into(), map: None });
        h.frames(&mut app, 4).unwrap();
        app.changes_page.view = View::Sharing;
        h.frames(&mut app, 3).unwrap();

        h.step(&mut app, &Step::Click(TITLE.into(), Button::Double)).unwrap();
        h.step(&mut app, &Step::Type("Harbour".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.package_document.name(), Some("Mine"));
        h.step(&mut app, &Step::Click(DESCRIPTION.into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.package_document.name(), Some("Harbour"));
        assert_eq!(app.package_document.id(), Some("mine"));

        h.step(&mut app, &Step::Type("Race around the harbour.".into())).unwrap();
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        let read = app.package_document.read.as_ref().unwrap();
        assert_eq!(shown(read, "description"), "Race around the harbour.");

        h.step(&mut app, &Step::Click(RELEASE.into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Type("1.2".into())).unwrap();
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        let read = app.package_document.read.as_ref().unwrap();
        assert_eq!(shown(read, "credit.release"), "");
        assert!(h.scene.find(TITLE).is_ok());
        assert!(h.scene.find(RELEASE).is_ok());
    }

    #[test]
    fn listing_picture_target_is_visible_and_belongs_to_the_editable_package() {
        use crate::ui::kit::popup_anchor::Rect;

        let about = About {
            listing_picture: Some(listing::PictureTarget {
                package: "mine".into(),
                rect: Rect { min: [12.0, 40.0], max: [240.0, 180.0] },
            }),
            ..About::default()
        };
        let read = json!({"id": "mine", "editable": true});
        assert_eq!(about.listing_picture_at(&read, [80.0, 50.0]), Some("mine"));
        assert_eq!(about.listing_picture_at(&read, [80.0, 180.0]), None);
        assert_eq!(about.listing_picture_at(&read, [11.0, 65.0]), None);
        for other in [json!({"id": "other", "editable": true}), json!({"id": "mine", "editable": false})] {
            assert_eq!(about.listing_picture_at(&other, [80.0, 50.0]), None);
        }
        assert_eq!(About::default().listing_picture_at(&read, [80.0, 50.0]), None);
    }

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
