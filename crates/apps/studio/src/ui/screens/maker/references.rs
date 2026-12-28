//! References and the result of a picture or material job, on the Make page.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, Ui};
use map::FourCC;
use serde_json::Value;

use super::{GO_KEY, KEEP_KEY, keep};
use crate::app::map_pack::Picture;
use crate::app::{App, picture_files};
use crate::asset_maker::references::{Draft, MAX_REFERENCES, Origin, Role, Target};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Combo, Number, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::kit::words;
use crate::ui::screens::parts::leaf;
use crate::ui::screens::picture::sign_in;
use crate::ui::shell::Cx;

const PICK: &str = "maker-reference-library";
const BITMAP: FourCC = FourCC(*b"bitm");
const THUMB: f32 = 52.0;
const ROLES: [Role; 3] = [Role::Style, Role::Shape, Role::Colours];
const SEND: [&str; 2] = ["Send the picture", "Words and measurements only"];
pub(super) const PASTE_KEY: &str = "Paste a reference picture";

#[derive(Default)]
pub(super) struct References {
    pick: Picker,
    pictures: HashMap<PathBuf, Option<Arc<Picture>>>,
    expanded: Option<PathBuf>,
    result: Option<(u64, Value)>,
    previewed: Option<u64>,
    confirmed: Option<(u64, usize)>,
}

impl References {
    pub(super) fn go(&mut self, app: &mut App) {
        let report = app.make_picture_quote();
        if make_off(app, &report).is_some() {
            return;
        }
        let started = app.make_picture_start_window();
        app.maker.ui.said = started.err().map(Err);
        self.confirmed = None;
    }

    pub(super) fn paste(&self, app: &mut App) {
        app.maker.ui.said = app.make_picture_paste().err().map(Err);
    }

    pub(super) fn keep(&mut self, app: &mut App) {
        let Some(id) = app.maker.ui.picture.as_ref().and_then(|d| d.run) else {
            return;
        };
        let report = app.make_picture_quote().unwrap_or_default();
        let used = report["used_by"].as_u64().map(|n| n as usize);
        if self.keep_off(app, used).is_some() {
            return;
        }
        match app.make_picture_keep(id, used) {
            Ok(_) => {
                self.result = None;
                app.maker.ui.said = Some(Ok("Kept".to_owned()));
            }
            Err(why) => app.maker.ui.said = Some(Err(why)),
        }
        self.confirmed = None;
    }

    pub(super) fn preview(&self, app: &App) -> Option<PathBuf> {
        let result = self.current(app)?;
        result["preview"].as_str().map(PathBuf::from).or_else(|| result["outputs"].as_array()?.first()?["path"].as_str().map(PathBuf::from))
    }

    fn current(&self, app: &App) -> Option<&Value> {
        let run = app.maker.ui.picture.as_ref()?.run?;
        let (id, value) = self.result.as_ref()?;
        (*id == run).then_some(value)
    }

    fn collect(&mut self, app: &mut App) {
        let Some(id) = app.maker.ui.picture.as_ref().and_then(|d| d.run) else {
            self.result = None;
            self.confirmed = None;
            return;
        };
        if self.current(app).is_none_or(|r| r["state"] == "running") {
            let got = app.make_picture_result(id).unwrap_or_else(|why| serde_json::json!({"state": "failed", "why": why}));
            self.result = Some((id, got));
        }
    }

    pub(super) fn status(&self, app: &App) -> String {
        match self.current(app).and_then(|v| v["state"].as_str()) {
            Some("running") => "Making pictures",
            Some("done") if self.current(app).is_some_and(|v| !v["kept"].is_null()) => "Kept",
            Some("done") => "Ready to preview",
            Some("failed") => "Make failed",
            _ => "None made yet",
        }
        .to_owned()
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        self.collect(cx.app);
        let ui = cx.ui;
        scroll(ui, "##maker-references", room, || {
            let [x, y] = ui.cursor_screen_pos();
            let w = (room[0] - 4.0 * space::EDGE).clamp(1.0, 660.0);
            let left = x + ((room[0] - w) * 0.5).max(0.0).floor();
            ui.set_cursor_screen_pos([left, y + 2.0 * space::EDGE]);
            if cx.app.imagegen.source_name() == "codex"
                && let Some(why) = sign_in(cx, left, w)
            {
                cx.app.maker.ui.said = Some(Err(why));
            }
            let Some(draft) = cx.app.maker.ui.picture.as_mut() else {
                return;
            };
            let (title, name) = match (&draft.target, draft.update) {
                (Some(Target::Material { material }), false) => ("Make a new material", Some(material)),
                (Some(Target::Material { material }), true) => ("Update material", Some(material)),
                (Some(Target::Bitmap { bitmap, .. }), false) => ("Make a new picture", Some(bitmap)),
                (Some(Target::Bitmap { bitmap, .. }), true) => ("Update picture", Some(bitmap)),
                (None, _) => ("Make a picture", None),
            };
            words::paragraph(ui, title, t::TEXT, w);
            if let Some(name) = name {
                end_at(ui, [left, ui.item_rect_max()[1]]);
                words::paragraph(ui, name, t::DIM, w);
            }
            end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
            let prompt = "What to make";
            words::paragraph(ui, prompt, t::LABEL, w);
            end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
            let tip = Tip::new(prompt, "Describe the picture or the change you want");
            if field::area(ui, "maker-picture-notes", tip, &mut draft.notes, [w, 54.0]) {
                draft.run = None;
            }

            end_at(ui, [left, ui.item_rect_max()[1] + 2.0 * space::ICON]);
            words::paragraph(ui, "References", t::TEXT, w);
            end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
            self.add_controls(cx, w);
            end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
            self.refs(cx, w);
            self.make(cx, left, w);
            self.result(cx, left, w);
        });
    }

    fn add_controls(&mut self, cx: &mut Cx<'_, '_>, w: f32) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let current = on_show(app);
        let full = app.maker.ui.picture.as_ref().is_some_and(|d| d.references.len() >= MAX_REFERENCES);
        let limit = format!("A picture can have {MAX_REFERENCES} references");
        let off = full.then_some(limit.as_str());
        let files_off = off
            .or(host_shell::can(host_shell::Offer::Dialogs).err())
            .or((!cx.studio.dialogs).then_some("The file picker needs the window"));
        let paste_off =
            off.or_else(|| host_shell::can(host_shell::Offer::CopyPicture).err().map(|_| "This system does not offer a picture clipboard"));
        let file =
            Button::new("maker-reference-file", "Add file", "Choose a picture to use as a reference").icon(Icon::Open).off(files_off);
        let paste = Button::new("maker-reference-paste", "Paste", "Add a picture copied from another app")
            .icon(Icon::Paste)
            .key(Bound::Panel(PASTE_KEY))
            .off(paste_off);
        let library_off = off.or_else(|| {
            let has_map_bitmaps = app.tags.tags().iter().any(|tag| tag.group == BITMAP);
            let has_package_bitmaps = app.package_set().listed.iter().any(|l| l.dir.is_some() && l.items.contains_key("bitmap"));
            (!has_map_bitmaps && !has_package_bitmaps && app.source().is_none()).then_some("Open a map source or add a package picture")
        });
        let library = Button::new("maker-reference-pick", "From Library", "Find a picture in the Library")
            .icon(Icon::List)
            .off(library_off);
        let shown = Button::new("maker-reference-shown", "Use open picture", "Add the bitmap image open in the Picture tab")
            .icon(Icon::Picture)
            .off(off.or(current.is_none().then_some("Open a picture first")));
        let [left, _] = ui.cursor_screen_pos();
        if file.show(ui)
            && let Some(path) =
                FileDialog::new().set_title("Choose a reference picture").add_filter("Pictures", &picture_files::KINDS).pick_file()
        {
            app.maker.ui.said = app.make_picture_add_file(&path, Role::Style).err().map(Err);
        }
        let mut used = file.natural(ui);
        let mut next = |button: &Button<'_>| {
            let wide = button.natural(ui);
            if used + space::WORD + wide <= w {
                ui.same_line_with_spacing(0.0, space::WORD);
                used += space::WORD + wide;
            } else {
                end_at(ui, [left, ui.item_rect_max()[1] + space::WORD]);
                used = wide;
            }
            button.show(ui)
        };
        if next(&paste) {
            self.paste(app);
        }
        if next(&library) {
            self.pick.open(ui, app);
        }
        if let Some(picked) = self.pick.show(ui, app) {
            app.maker.ui.said = app.make_picture_add(picked, Role::Style).err().map(Err);
        }
        if next(&shown)
            && let Some(current) = current
        {
            app.maker.ui.said = app.make_picture_add(current, Role::Style).err().map(Err);
        }
        end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
        words::paragraph(ui, "Drop picture files here to add them.", t::DIM, w);
    }

    fn refs(&mut self, cx: &mut Cx<'_, '_>, w: f32) {
        let ui = cx.ui;
        let draft = cx.app.maker.ui.picture.as_mut().expect("references draft");
        let labels = ROLES.map(Role::label);
        let [left, _] = ui.cursor_screen_pos();
        let mut remove = None;
        let mut edited = false;
        for (i, reference) in draft.references.iter_mut().enumerate() {
            let [_, y] = ui.cursor_screen_pos();
            let picture = read(&mut self.pictures, &reference.path);
            let thumb = picture.as_ref().and_then(|pic| cx.studio.map_list.picture(cx.gpu, &format!("maker-reference-{i}"), pic));
            let expands = self.expanded.as_ref() == Some(&reference.path);
            let tip = Tip::new(&reference.name, "Press to show or hide a larger copy");
            let id = format!("maker-reference-thumb-{i}");
            if (Small { id: &id, tip, picture: thumb, size: dimensions(picture.as_deref()), on: expands }).show(ui, THUMB).clicked {
                self.expanded = if expands { None } else { Some(reference.path.clone()) };
            }

            let room = w - THUMB - 2.0 * space::WORD - size::TOOL;
            if room > 0.0 {
                let x = left + THUMB + space::WORD;
                ui.set_cursor_screen_pos([x, y]);
                words::paragraph(ui, &reference.name, t::TEXT, room);
                let mut field_y = ui.item_rect_max()[1];
                if reference.words_only {
                    ui.set_cursor_screen_pos([x, field_y]);
                    let origin = if reference.origin == Origin::Disc { "Disc picture" } else { "Unknown source" };
                    words::paragraph(ui, origin, t::DIM, room);
                    field_y = ui.item_rect_max()[1];
                }
                ui.set_cursor_screen_pos([x, field_y + space::ICON]);
                let tip = Tip::new("Use for", "What the source takes from this reference");
                let on = ROLES.iter().position(|role| *role == reference.role).unwrap_or_default();
                let role_w = room.min(100.0);
                if let Some(n) = Combo::new(&format!("maker-reference-role-{i}"), tip, labels[on], role_w).choose(ui, &labels, on) {
                    reference.role = ROLES[n];
                    edited = true;
                }
                let send_w = 220.0;
                let width = if room >= role_w + space::WORD + send_w {
                    ui.same_line_with_spacing(0.0, space::WORD);
                    send_w
                } else {
                    end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
                    send_w.min(room)
                };
                let send = usize::from(!reference.send_pixels);
                let tip = Tip::new("Share with source", "Choose what the source receives when you press Make").note(SEND[send]);
                if let Some(n) = Combo::new(&format!("maker-reference-send-{i}"), tip, SEND[send], width).choose(ui, &SEND, send) {
                    reference.send_pixels = n == 0;
                    edited = true;
                }
            }
            let bottom = ui.item_rect_max()[1].max(y + THUMB);
            ui.set_cursor_screen_pos([left + (w - size::TOOL).max(0.0), mid(y, THUMB, size::TOOL)]);
            if Tool::new(&format!("maker-reference-remove-{i}"), Icon::Close, "Remove", "Leave this picture out of the references").show(ui)
            {
                remove = Some(i);
            }
            end_at(ui, [left, bottom + space::ICON]);
            if self.expanded.as_ref() == Some(&reference.path) {
                let id = format!("maker-reference-large-{i}");
                let tip = Tip::new(&reference.name, "Press to close this view");
                if (Small { id: &id, tip, picture: thumb, size: dimensions(picture.as_deref()), on: false }).show(ui, w.min(200.0)).clicked
                {
                    self.expanded = None;
                }
                end_at(ui, [left, ui.item_rect_max()[1] + space::WORD]);
            }
        }
        if let Some(i) = remove {
            draft.references.remove(i);
            edited = true;
        }
        if edited {
            draft.run = None;
        }
    }

    fn make(&mut self, cx: &mut Cx<'_, '_>, left: f32, w: f32) {
        let ui = cx.ui;
        let report = cx.app.make_picture_quote();
        if let Ok(v) = &report {
            let source = v["source"].as_str().unwrap_or("Image source");
            let account = v["account"].as_str().filter(|s| !s.is_empty()).map_or_else(String::new, |s| format!(" · {s}"));
            let count = v["count"].as_u64().unwrap_or(0);
            let cost = v["cost"].as_f64().map_or_else(String::new, |n| format!(", estimated US${n:.2}"));
            let unit = if count == 1 { "picture" } else { "pictures" };
            words::paragraph(ui, &format!("{source}{account} · {count} {unit}{cost}"), t::DIM, w);
            end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
        }
        let why = make_off(cx.app, &report);
        if let Some(why) = why {
            words::paragraph(ui, why, t::DIM, w);
            end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
        }
        if Button::new("maker-picture-go", "Make", "Start the picture jobs listed above")
            .icon(Icon::Star)
            .key(Bound::Panel(GO_KEY))
            .tone(Tone::Primary)
            .off(why)
            .show(ui)
        {
            self.go(cx.app);
        }
        end_at(ui, [left, ui.item_rect_max()[1] + 2.0 * space::ICON]);
    }

    fn result(&mut self, cx: &mut Cx<'_, '_>, left: f32, w: f32) {
        let ui = cx.ui;
        let mut used = Vec::new();
        if let Some(d) = &cx.app.maker.ui.picture {
            used.extend(d.references.iter().map(|reference| reference.path.clone()));
        }
        if let Some(result) = self.current(cx.app).cloned() {
            match result["state"].as_str() {
                Some("running") => {
                    crate::perf::keep_drawing("maker-picture");
                    feedback::message(ui, Level::Info, "Making pictures", w);
                    feedback::progress(ui, w, None);
                }
                Some("done") => {
                    let material =
                        cx.app.maker.ui.picture.as_ref().is_some_and(|d| matches!(d.target.as_ref(), Some(Target::Material { .. })));
                    if material && let Some(path) = result["preview"].as_str().map(PathBuf::from) {
                        if self.output(cx, "material", "On the material", &path, w.min(280.0)) {
                            self.previewed = result["id"].as_u64();
                        }
                        end_at(ui, [left, ui.item_rect_max()[1] + space::ICON]);
                        used.push(path);
                    }
                    if let Some(outputs) = result["outputs"].as_array() {
                        let side = w.min(if outputs.len() == 1 { 240.0 } else { 128.0 });
                        let across = (((w + space::WORD) / (side + space::WORD)).floor() as usize).max(1);
                        let y = ui.cursor_screen_pos()[1];
                        let step = side + size::ROW + space::ICON;
                        for (i, output) in outputs.iter().enumerate() {
                            let [col, row] = [i % across, i / across].map(|n| n as f32);
                            ui.set_cursor_screen_pos([left + col * (side + space::WORD), y + row * step]);
                            if let Some(path) = output["path"].as_str().map(PathBuf::from) {
                                let role = output["role"].as_str().unwrap_or("Picture");
                                if self.output(cx, &format!("output-{i}"), role, &path, side) && !material {
                                    self.previewed = result["id"].as_u64();
                                }
                                used.push(path);
                            }
                        }
                        end_at(ui, [left, y + (outputs.len().div_ceil(across) as f32) * step]);
                    }
                }
                Some("failed") => feedback::explain(ui, Level::Error, result["why"].as_str().unwrap_or("The picture could not be made"), w),
                _ => {}
            }
        }
        self.pictures.retain(|path, _| used.contains(path));
    }

    fn output(&mut self, cx: &mut Cx<'_, '_>, id: &str, role: &str, path: &Path, side: f32) -> bool {
        let image = read(&mut self.pictures, path);
        let key = format!("maker-picture-{id}");
        let texture = image.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, &key, p));
        let tip = Tip::new(role, "Open the picture in its own app");
        let small = Small { id: &key, tip, picture: texture, size: dimensions(image.as_deref()), on: false };
        let hit = small.show(cx.ui, side);
        if hit.clicked {
            super::open(path);
        }
        words::paragraph(cx.ui, role, t::LABEL, side);
        texture.is_some() && cx.ui.is_rect_visible_ex(hit.min, hit.max)
    }

    fn keep_off(&self, app: &App, used: Option<usize>) -> Option<&'static str> {
        let Some(result) = self.current(app) else {
            return Some("Make and preview the picture first");
        };
        if result["state"] != "done" {
            return Some("Wait for the finished preview");
        }
        if !result["kept"].is_null() {
            return Some("This result is kept");
        }
        let draft = app.maker.ui.picture.as_ref()?;
        if draft.run != self.previewed {
            return Some("Scroll to the preview to see what will be kept");
        }
        if draft.update && used.is_none() {
            return Some("Studio could not count its uses");
        }
        if draft.update
            && let Some(used) = used.filter(|&n| n > 1)
            && draft.run.map(|id| (id, used)) != self.confirmed
        {
            return Some("Confirm how many things use this before replacing it");
        }
        if !draft.update && draft.tag.trim().is_empty() {
            return Some("Name the new tag first");
        }
        None
    }

    pub(super) fn rows(&mut self, cx: &mut Cx<'_, '_>) {
        self.collect(cx.app);
        let report = cx.app.make_picture_quote();
        let used = report.as_ref().ok().and_then(|v| v["used_by"].as_u64()).map(|n| n as usize);
        let ui = cx.ui;
        let Some(draft) = &cx.app.maker.ui.picture else {
            return;
        };
        let (update, run) = (draft.update, draft.run);
        if update {
            if let Some(n) = used {
                keep::words(cx, Level::Info, &format!("Used by {n}"));
            }
            if let Some(pair) = run.zip(used.filter(|&n| n > 1)) {
                let mut ok = self.confirmed == Some(pair);
                let tip = Tip::new("Replace for all uses", "Every tag that uses this will see the replacement");
                if button::check(ui, "maker-picture-acknowledge", &tip, &mut ok, false, None) {
                    self.confirmed = ok.then_some(pair);
                }
            }
        } else {
            let map_available = report.as_ref().is_ok_and(|v| v["map_available"] == true);
            destination(ui, cx.app, map_available);
            if let Ok(quote) = &report
                && let Some(draft) = cx.app.maker.ui.picture.as_mut().filter(|d| d.target.is_none())
            {
                dimensions_row(ui, draft, quote);
            }
        }
        if let Ok(v) = &report
            && let Some((w, h)) = quoted_size(v)
        {
            keep::words(cx, Level::Info, &format!("{w} × {h} pixels"));
        }
        let why = self.keep_off(cx.app, used);
        let tag = if update { "Replace" } else { "Keep" };
        if Button::new("maker-picture-keep", tag, "Import the preview as one edit")
            .key(Bound::Panel(KEEP_KEY))
            .tone(Tone::Primary)
            .off(why)
            .show(ui)
        {
            self.keep(cx.app);
        }
    }
}

fn make_off<'a>(app: &App, report: &'a Result<Value, String>) -> Option<&'a str> {
    if app.imagegen.busy() {
        return Some("Pictures are being made");
    }
    if app.maker.ui.picture.as_ref().is_some_and(|d| d.references.is_empty() && d.notes.trim().is_empty()) {
        return Some("Describe a picture or add a reference");
    }
    match report {
        Ok(v) => v["limitation"].as_str(),
        Err(why) => Some(why),
    }
}

fn read(pictures: &mut HashMap<PathBuf, Option<Arc<Picture>>>, path: &Path) -> Option<Arc<Picture>> {
    pictures
        .entry(path.to_owned())
        .or_insert_with(|| {
            let (_, clip) = picture_files::open(path).ok()?;
            Some(Arc::new(Picture { width: clip.width, height: clip.height, rgba: clip.rgba }))
        })
        .clone()
}

fn dimensions(image: Option<&Picture>) -> [u32; 2] {
    image.map_or([1, 1], |p| [p.width, p.height])
}

fn quoted_size(quote: &Value) -> Option<(u32, u32)> {
    let size = quote["size"].as_array()?;
    Some((size.first()?.as_u64()? as u32, size.get(1)?.as_u64()? as u32))
}

fn destination(ui: &Ui, app: &mut App, map_available: bool) {
    let locals = app.local_packages();
    let default = app.write_target_name();
    let Some(draft) = &mut app.maker.ui.picture else {
        return;
    };
    let mut choices = vec![default.as_str()];
    choices.extend(locals.iter().map(|(_, label)| label.as_str()));
    if map_available {
        choices.push("This map only");
    }
    let at = if draft.map_only {
        if map_available { choices.len() - 1 } else { choices.len() }
    } else {
        locals.iter().position(|(id, _)| id == &draft.package).map_or(0, |n| n + 1)
    };
    let shown = choices.get(at).copied().unwrap_or("This map is closed");
    let tip = Tip::new("Keep in", "The package or the open map that gets the new tag");
    Property { id: "maker-picture-to-row", tip, value: shown, ..Property::default() }.show(ui, |w, _| {
        if let Some(n) = Combo::new("maker-picture-to", tip, shown, w).choose(ui, &choices, at) {
            draft.map_only = n > locals.len();
            draft.package = n.checked_sub(1).and_then(|i| locals.get(i)).map_or_else(String::new, |p| p.0.clone());
        }
    });
    let tip = Tip::new("Tag", "The folders and name of the new tag");
    Property { id: "maker-picture-tag-row", tip, ..Property::default() }.show(ui, |w, _| {
        TextField::new("maker-picture-tag", tip, "ui\\icons\\badge", w).show(ui, &mut draft.tag);
    });
}

fn dimensions_row(ui: &Ui, draft: &mut Draft, quote: &Value) {
    let mut size = draft.size.or_else(|| quoted_size(quote)).unwrap_or((512, 512));
    let before = draft.size;
    let mut set = before.is_some();
    let tip = Tip::new("Set picture size", "Choose the output size instead of using a reference");
    if button::check(ui, "maker-picture-size", &tip, &mut set, false, None) {
        draft.size = set.then_some(size);
    }
    if set {
        for ((id, label), n) in [("wide", "Width"), ("high", "Height")].into_iter().zip([&mut size.0, &mut size.1]) {
            let mut value = *n as f32;
            let tip = Tip::new(label, "The size of the picture in pixels");
            let row = format!("maker-picture-{id}-row");
            Property { id: &row, tip, ..Property::default() }.show(ui, |w, _| {
                if Number::new(&format!("maker-picture-{id}"), tip, w).step(1.0, 0).ends([1.0, 4096.0]).show(ui, &mut value) {
                    *n = value.round() as u32;
                }
            });
        }
        draft.size = Some(size);
    }
    if draft.size != before {
        draft.run = None;
    }
}

fn on_show(app: &App) -> Option<Target> {
    if let Some(picture) = app.front_doc().and_then(|doc| app.own_picture(doc)) {
        return Some(Target::Bitmap { bitmap: picture.tag, image: 0, package: Some(picture.package) });
    }
    if let Some(bitmap) = app.pixels.tag.as_deref().and_then(|tag| tag.strip_prefix("bitm:")) {
        return Some(app.bitmap_maker_target(bitmap, app.pixels.at.image as usize));
    }
    app.maker_like().map(|(bitmap, image)| app.bitmap_maker_target(&bitmap, image))
}

#[derive(Default)]
struct Picker {
    words: String,
    pictures: Vec<(String, Option<String>)>,
    chosen: Option<(String, usize)>,
}

impl Picker {
    fn open(&mut self, ui: &Ui, app: &mut App) {
        self.words.clear();
        self.pictures = app.tags.tags().iter().filter(|tag| tag.group == BITMAP).map(|tag| (tag.name.clone(), None)).collect();
        if let Ok(index) = app.index() {
            self.pictures.extend(index.library().into_iter()
                .filter(|row| row.key.group == BITMAP)
                .map(|row| (row.key.path, None)));
        }
        for row in &app.package_set().listed {
            let Some(dir) = row.dir.as_ref().filter(|_| row.items.contains_key("bitmap")) else {
                continue;
            };
            let Ok(text) = hostfs::read_to_string(Path::new(dir).join(content::package::MANIFEST_FILE)) else {
                continue;
            };
            let Ok(manifest) = content::package::Manifest::from_toml(&text) else {
                continue;
            };
            self.pictures.extend(manifest.items.iter().filter_map(|item| {
                (item.kind == content::package::Kind::Bitmap)
                    .then(|| ::workspace::added_tag(item))
                    .flatten()
                    .map(|key| (key.path, Some(row.id.clone())))
            }));
        }
        self.pictures.sort_unstable_by(|a, b| leaf(&a.0).to_ascii_lowercase().cmp(&leaf(&b.0).to_ascii_lowercase()).then_with(|| a.cmp(b)));
        self.pictures.dedup();
        self.chosen = None;
        menu::open_below(ui, PICK, false);
    }

    fn show(&mut self, ui: &Ui, app: &mut App) -> Option<Target> {
        let _menu = menu::popup(ui, PICK)?;
        let w = 360.0;
        if let Some((bitmap, images)) = self.chosen.as_ref() {
            let mut result = None;
            if MenuRow::new("maker-pick-back", "Back").does("Find another bitmap").show(ui) {
                self.chosen = None;
                return None;
            }
            scroll(ui, "##maker-pick-images", [w, ((*images).min(12) as f32) * size::MENU_ROW], || {
                for i in ListClipper::new(*images).begin(ui).iter() {
                    let words = format!("Image {i}");
                    if MenuRow::new(&format!("maker-pick-image-{i}"), &words)
                        .icon(Icon::Picture)
                        .does("Add this image as a reference")
                        .show(ui)
                    {
                        result = Some(Target::Bitmap { bitmap: bitmap.clone(), image: i, package: None });
                    }
                }
            });
            if result.is_some() {
                ui.close_current_popup();
            }
            return result;
        }
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        field::search(
            ui,
            "maker-pick-find",
            Tip::new("Find a picture", "Searches Library pictures by name"),
            "Find a picture",
            &mut self.words,
            w,
        );
        let query = self.words.to_ascii_lowercase();
        let found: Vec<_> = self
            .pictures
            .iter()
            .enumerate()
            .filter(|(_, (bitmap, package))| {
                let path = bitmap.to_ascii_lowercase();
                query.split_whitespace().all(|word| path.contains(word) || package.as_ref().is_some_and(|p| p.contains(word)))
            })
            .collect();
        let mut hit = None;
        scroll(ui, "##maker-pick-pictures", [w, (found.len().clamp(1, 12) as f32) * size::MENU_ROW], || {
            if found.is_empty() {
                menu::group(ui, "No pictures match");
            }
            for row in ListClipper::new(found.len()).begin(ui).iter() {
                let (i, (bitmap, package)) = found[row];
                let info = format!("{} · {bitmap}", package.as_deref().unwrap_or("Map picture"));
                if MenuRow::new(&format!("maker-pick-bitmap-{i}"), leaf(bitmap)).icon(Icon::Picture).does(&info).show(ui) {
                    hit = Some((bitmap.clone(), package.clone()));
                }
            }
        });
        let (bitmap, package) = hit?;
        if package.is_none() && let Ok(count) = app.make_bitmap_images(&bitmap) && count > 1 {
            self.chosen = Some((bitmap, count));
            return None;
        }
        ui.close_current_popup();
        Some(Target::Bitmap { bitmap, image: 0, package })
    }
}
