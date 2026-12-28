//! Picture AI. Editing the request is independent of the last finished run.
//! The stage, the strip and Keep all follow the same picked result.

mod picker;
mod stage;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::{Key, ListClipper, Ui};
use serde_json::Value;

use super::{GO_KEY, KEEP_KEY};
use crate::app::map_pack::Picture;
use crate::app::{App, picture_files};
use crate::asset_maker::references::{Draft, MAX_REFERENCES, Target};
use crate::assistant::connect::Standing;
use crate::assistant::conversation::Choice;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Combo, Number, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::{bar, tabs};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::screens::parts::leaf;
use crate::ui::shell::{Cx, Status};

pub(super) const PASTE_KEY: &str = "Paste a reference picture";
const EXAMPLE: &str = "Try “Paint the casing safety orange with two white bands.”";
const MORE: &str = "Use the picked result as a reference";
const STOP: &str = "Stop making pictures";

#[derive(Default)]
pub(super) struct References {
    pick: picker::Picker,
    stage: stage::Stage,
    result: Value,
    previewed: Option<PathBuf>,
    destination: bool,
    focus_prompt: bool,
    find_part: String,
}

fn remember(app: &mut App, result: Result<(), String>) {
    app.maker.ui.said = result.err().map(Err);
}

impl References {
    pub(super) fn focus(&mut self, pictures: bool) {
        self.focus_prompt = !pictures;
        self.pick.focus(pictures);
    }

    fn collect(&mut self, app: &mut App) {
        let run = app.maker.ui.picture.as_ref().and_then(|d| d.run);
        self.result = match run {
            Some(id) => app.make_picture_result(id).unwrap_or_else(|_| serde_json::json!({"state":"failed"})),
            None => Value::Null,
        };
    }

    fn running(&self) -> bool {
        self.result["state"] == "running"
    }

    fn done(&self) -> bool {
        self.result["state"] == "done"
    }

    pub(super) fn go(&mut self, app: &mut App) {
        self.collect(app);
        if self.running() || app.imagegen.busy() { return }
        let Some(d) = app.maker.ui.picture.as_ref() else { return };
        if d.notes.trim().is_empty() && d.references.is_empty() {
            self.focus_prompt = true;
            return;
        }
        if self.connection(app).is_some() { return }
        // A shortcut goes through the same remedies as the button.
        let Some(d) = app.maker.ui.picture.as_ref() else { return };
        if d.references.iter().any(|r| r.send_pixels && (r.words_only && !r.picked || app.make_picture_source() == "claude"))
            || app.maker.ui.said.as_ref().is_some_and(Result::is_err)
            || matches!(self.result["error"].as_str(), Some("unauthenticated" | "missing"))
        {
            return;
        }
        let quote = app.make_picture_quote();
        if quote.as_ref().is_err() || quote.as_ref().is_ok_and(|v| !v["limitation"].is_null()) {
            return;
        }
        let result = app.make_picture_start_window();
        app.maker.ui.said = result.err().map(Err);
        self.previewed = None;
        self.collect(app);
    }

    pub(super) fn paste(&self, app: &mut App) {
        let result = app.make_picture_paste();
        remember(app, result);
    }

    fn keep_off(&self, app: &App) -> Option<&'static str> {
        if !self.done() { return Some("Wait for the picture") }
        if !self.result["kept"].is_null() { return Some("This result is kept") }
        let d = app.maker.ui.picture.as_ref()?;
        if d.before { return Some("Choose a result first") }
        if self.previewed.is_none() || self.previewed != self.preview(app) {
            return Some("Wait for the selected preview");
        }
        if d.control.is_none() && !d.update && d.tag.trim().is_empty() { return Some("Name the new picture under its destination") }
        None
    }

    pub(super) fn keep(&mut self, app: &mut App) {
        self.collect(app);
        if self.keep_off(app).is_some() { return }
        let Some(id) = self.result["id"].as_u64() else { return };
        let used = app.make_picture_quote().ok().and_then(|v| v["used_by"].as_u64()).map(|n| n as usize);
        let result = app.make_picture_keep(id, used).map(|_| ());
        remember(app, result);
        self.collect(app);
    }

    pub(super) fn preview(&self, app: &App) -> Option<PathBuf> {
        let draft = app.maker.ui.picture.as_ref()?;
        if draft.run != self.result["id"].as_u64() || draft.before { return None }
        self.result["preview"].as_str().map(PathBuf::from)
    }

    fn pick(&mut self, app: &mut App, index: Option<usize>) {
        if !self.done() || !self.result["kept"].is_null() { return }
        let Some(id) = self.result["id"].as_u64() else { return };
        if let Some(index) = index {
            let result = app.make_picture_pick(id, index);
            remember(app, result);
        } else if let Some(d) = &mut app.maker.ui.picture {
            d.before = d.original.is_some();
        }
        self.previewed = None;
        self.collect(app);
    }

    fn more(&mut self, app: &mut App) {
        if self.done() && self.result["kept"].is_null()
            && self.result["alternatives"].as_array().is_some_and(|a| !a.is_empty())
            && app.maker.ui.picture.as_ref().is_some_and(|d| !d.before && d.references.len() < MAX_REFERENCES)
            && let Some(id) = self.result["id"].as_u64()
        {
            let result = app.make_picture_more(id);
            remember(app, result);
        }
    }

    fn stop(&mut self, app: &mut App) {
        if self.running() && let Some(id) = self.result["id"].as_u64() {
            let result = app.make_picture_stop(id);
            remember(app, result);
            self.collect(app);
        }
    }

    fn part(&mut self, app: &mut App, part: Option<usize>) {
        let result = app.make_picture_part(part);
        remember(app, result);
        self.previewed = None;
        self.collect(app);
    }

    pub(super) fn keys(&mut self, cx: &mut Cx<'_, '_>, by: isize) -> bool {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let key = |k| ui.is_key_pressed_with_repeat(k, false);
        if key(Key::Escape) {
            self.part(app, None);
        } else if key(Key::F) && self.has_model(app) {
            if let Some(d) = &mut app.maker.ui.picture { d.flat = !d.flat }
        } else if key(Key::M) {
            self.more(app);
        } else if key(Key::X) {
            self.stop(app);
        } else if by != 0 && self.done() {
            let n = self.result["alternatives"].as_array().map_or(0, Vec::len);
            let d = app.maker.ui.picture.as_ref().expect("picture draft");
            let first = usize::from(d.original.is_some());
            if n > 0 {
                let current = if d.before { 0 } else { first + self.result["picked"].as_u64().unwrap_or(0) as usize };
                let next = (current as isize + by).rem_euclid((n + first) as isize) as usize;
                self.pick(app, next.checked_sub(first));
            }
        } else {
            return false;
        }
        true
    }

    fn has_model(&self, app: &App) -> bool {
        app.maker.ui.picture.as_ref().is_some_and(|d| self.stage.available(d))
            && app.make_picture_model_target().is_some()
    }

    pub(super) fn status(&self, app: &App) -> Status {
        let hint = if self.running() {
            "Keep working anywhere. The tab will show when your pictures are ready."
        } else if !self.result["kept"].is_null() {
            "Saved. Undo the change in History."
        } else if self.done() && app.maker.ui.picture.as_ref().is_some_and(|d| d.original.is_some()) {
            "Left and Right try a finish. Hold Space to see the original."
        } else if self.done() {
            "Left and Right try a finish. K keeps it."
        } else if self.has_model(app) {
            "Click a part to change just that part. Escape returns to the whole picture."
        } else {
            "Make sends your words and the pictures you pick."
        };
        Status { hint: hint.into(), cells: Vec::new() }
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        if !self.has_model(cx.app) {
            return;
        }
        let Some(d) = &mut cx.app.maker.ui.picture else { return };
        let modes = [
            ("On the model", "Turn the model or pick the part to change"),
            ("Flat picture", "Inspect the picture at its own size"),
        ];
        if let Some(n) = bar::centred(cx.ui, size::field(), || tabs::switch(cx.ui, "maker-view-mode", &modes, usize::from(d.flat))) {
            d.flat = n == 1;
        }
    }

    pub(super) fn rows(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        self.collect(cx.app);
        Area::here(ui, cx.room).scroll(ui, "##picture-request", |column| {
            column.inset(Pad::all(2.0 * space::edge()), |inset| {
                inset.gap(space::word());
                let title = "What do you want?";
                inset.put(|_| words::section(ui, title));
                let Some(d) = cx.app.maker.ui.picture.as_mut() else { return };
                let tip = Tip::new(title, "Describe the picture or the change you want").key(Bound::Panel(GO_KEY));
                let height = size::AI_PROMPT;
                if inset.put(|width| {
                    if std::mem::take(&mut self.focus_prompt) {
                        ui.set_keyboard_focus_here();
                    }
                    field::area_hint(ui, "maker-picture-notes", tip, &mut d.notes, [width, height], EXAMPLE)
                }) {
                    cx.app.maker.ui.said = None;
                }
                inset.space(space::LEVEL_CARD_GAP);
                inset.put(|width| self.pick.draw(cx, width));
                inset.space(2.0 * space::edge());
                let report = cx.app.make_picture_quote();
                self.scope(cx, inset, &report);
                if !self.running() {
                    inset.put(|width| self.action(cx, width, &report));
                }
                inset.put(|width| self.provider(cx, width));
            });
        });
    }

    fn scope(&mut self, cx: &mut Cx<'_, '_>, column: &mut Column<'_>, report: &Result<Value, String>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let target = app.make_picture_model_target();
        let parts = target.as_ref().and_then(|(tag, size)| app.maker_part_count(tag, *size).ok()).unwrap_or(0);
        let Some(d) = app.maker.ui.picture.as_ref() else { return };
        let part = d.part;
        let name = match &d.target {
            Some(Target::Bitmap { bitmap, .. }) => leaf(bitmap),
            Some(Target::Material { material }) => leaf(material),
            None => "",
        };
        let label = if let Some(n) = part { format!("Changes: part {} of {name}", n + 1) }
            else if d.update { format!("Changes: all of {name}") }
            else if let Some(to) = &d.control { format!("Keeps in {}", to.label()) }
            else if matches!(&d.target, Some(Target::Material { .. })) { "Makes a new material".into() }
            else { "Makes a new picture".into() };
        let new = !d.update && d.control.is_none();
        if parts == 0 && !new && part.is_none() {
            column.put(|width| words::paragraph(ui, &label, t::LABEL, width));
            return;
        }
        column.put(|width| {
            let caption = layout::solve(&[Len::REST, Len::Is(size::TOOL)], width, 2.0 * space::edge())[0].1;
            let shown = words::fit_middle(ui, &label, caption.max(1.0));
            let button = Button::new("maker-picture-scope", &shown, &label).tone(Tone::Ghost).icon(Icon::Down);
            if button.width(button.natural(ui).min(width)).show(ui) {
                self.find_part.clear();
                menu::open_below(ui, "maker-parts", false);
            }
            self.parts_menu(ui, app, new, parts, part);
        });
        if self.destination && new {
            column.put(|_| destination(ui, app, report.as_ref().is_ok_and(|r| r["map_available"] == true)));
            if let Some(d) = app.maker.ui.picture.as_mut().filter(|d| d.target.is_none())
                && let Ok(v) = report && !self.running()
            {
                column.put(|_| dimensions_row(ui, d, v));
            }
        }
    }

    fn parts_menu(&mut self, ui: &Ui, app: &mut App, new: bool, parts: usize, part: Option<usize>) {
        if let Some(_popup) = menu::popup(ui, "maker-parts") {
            if new && MenuRow::new("maker-picture-destination", "Name and destination").does("Choose where Keep puts this picture").mark(self.destination).show(ui) {
                self.destination = !self.destination;
            }
            let mut select = None;
            if parts > 0 || part.is_some() {
                let width = size::LEVEL_CARD;
                if MenuRow::new("maker-picture-all", "Whole picture").radio(part.is_none()).does("Clear the part outline").show(ui) {
                    select = Some(None);
                }
                if parts > 12 {
                    field::search(ui, "maker-part-search", Tip::new("Find a part", "Search by number"), "Find a part", &mut self.find_part, width);
                }
                let list = (0..parts).filter(|n| (n + 1).to_string().contains(&self.find_part)).collect::<Vec<_>>();
                let height = (list.len().clamp(1, 12) as f32) * size::dialog_row();
                Area::here(ui, [width, height]).scroll(ui, "##maker-parts-list", |column| column.put(|_| {
                    for i in ListClipper::new(list.len()).begin(ui).iter() {
                        let n = list[i];
                        if MenuRow::new(&format!("maker-picture-part-{n}"), &format!("Part {}", n + 1))
                            .does("Outline this part and leave the rest unchanged").radio(part == Some(n)).show(ui)
                        {
                            select = Some(Some(n));
                        }
                    }
                }));
            }
            if let Some(n) = select {
                self.part(app, n);
                ui.close_current_popup();
            }
        }
    }

    fn provider(&self, cx: &mut Cx<'_, '_>, width: f32) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let default = app.imagegen.source_name();
        let mut makers = vec![("codex", "Codex"), ("claude", "Claude")];
        if !makers.iter().any(|m| m.0 == default) {
            makers.push((default, if default == "openai" { "OpenAI" } else { default }));
        }
        let source = app.make_picture_source();
        let at = makers.iter().position(|m| m.0 == source).unwrap_or(0);
        let names = makers.iter().map(|m| m.1).collect::<Vec<_>>();
        let w = (ui.calc_text_size(names[at])[0] + size::TOOL + 2.0 * space::word()).min(width);
        let slot = Area::here(ui, [width, size::row()]).stick(Stick::Top, [w, size::row()]);
        let tip = Tip::new("Made by", "Choose the program for the next Make. Claude takes words and measurements only.");
        if let Some(i) = slot.draw(ui, |area| {
            Combo::new("maker-picture-program", tip, names[at], area.width()).cell().choose(ui, &names, at)
        }).flatten().filter(|i| *i != at) {
            if let Some(d) = app.maker.ui.picture.as_mut() {
                d.provider = (makers[i].0 != default).then_some(makers[i].0);
                if self.result["state"] == "failed" { d.run = None }
            }
            app.maker.ui.said = None;
        }
    }

    fn connection(&self, app: &mut App) -> Option<&'static str> {
        match app.make_picture_source() {
            "codex" => {
                app.codex_settings();
                app.codex.refresh_if_stale();
                let (state, _) = app.codex.status_cached()?;
                if !state.installed { Some("Codex is not installed.") }
                else if !state.ready() { Some("Sign in to Codex to make pictures.") }
                else { None }
            }
            "claude" => match app.assistant_standing(Choice::ALL[0]) {
                Standing::Missing => Some("Claude is not installed."),
                Standing::SignedOut => Some("Sign in to Claude to make pictures."),
                _ => None,
            },
            _ => None,
        }
    }

    fn action(&mut self, cx: &mut Cx<'_, '_>, w: f32, report: &Result<Value, String>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let explain = |reason: &str| {
            layout::column_wide(ui, w, |column| {
                column.put(|width| feedback::explain(ui, Level::Warning, reason, width));
                column.space(space::word());
            });
        };
        let failed = self.result["state"] == "failed";
        let error = self.result["error"].as_str();
        let needs_login = failed && matches!(error, Some("unauthenticated" | "missing"));
        let issue = self.connection(app);
        if issue.is_some() || needs_login {
            explain(issue.unwrap_or("The program could not connect. Check its sign-in."));
            if Button::new("maker-picture-connect", "Connections", "Set up the program in Assistant")
                .big().width(w).show(ui)
            {
                app.assistant_open();
                app.frame.assistant.out = true;
                app.frame.assistant.front = true;
                app.assistant.connect = true;
                if needs_login && let Some(d) = &mut app.maker.ui.picture { d.run = None }
            }
            return;
        }
        let Some(d) = &app.maker.ui.picture else { return };
        if let Some(i) = d.references.iter().position(|r| r.words_only && r.send_pixels && !r.picked) {
            let name = leaf(&d.references[i].name);
            explain(&format!("Pick {name} yourself before Make can send it."));
            if Button::new("maker-picture-pick-reference", "Use this picture", "Pick the named reference. Only Make sends it.")
                .width(w).show(ui)
            {
                app.maker.ui.picture.as_mut().unwrap().references[i].picked = true;
                app.maker.ui.said = None;
            }
            return;
        }
        if app.make_picture_source() == "claude" && d.references.iter().any(|r| r.send_pixels) {
            explain("Claude can use words and measurements only.");
            if Button::new("maker-picture-words", "Use measurements", "Leave all the pictures on this computer").width(w).show(ui) {
                for r in &mut app.maker.ui.picture.as_mut().unwrap().references { r.send_pixels = false }
                app.maker.ui.said = None;
            }
            return;
        }
        if let Some(Err(why)) = app.maker.ui.said.as_ref() {
            let message = if why.contains("map changed") {
                "The level changed. Open the picture again in its own level."
            } else if why.contains("keychain") || why.contains("sign in") {
                "Check the program in Assistant connections."
            } else if why.contains("pack") || why.contains("Upscaled") {
                "Local packs cannot be used as references."
            } else if why.contains("part") {
                "Choose a part that uses this picture."
            } else {
                "The picture could not be used. Check the selection and destination."
            };
            explain(message);
            if Button::new("maker-picture-edit", "Edit request", "Return to the request without sending it").width(w).show(ui) {
                self.focus_prompt = true;
                app.maker.ui.said = None;
            }
            return;
        }
        if report.as_ref().is_err() || report.as_ref().is_ok_and(|v| !v["limitation"].is_null()) {
            explain("This target cannot be updated here.");
            if Button::new("maker-picture-new", "Make a new picture instead", "Change the destination without sending anything").width(w).show(ui) {
                let d = app.maker.ui.picture.as_mut().unwrap();
                d.update = false;
                d.tag.clear();
                self.destination = true;
            }
            return;
        }
        if failed {
            explain(match error {
                Some("quota") => "This program has reached its limit. Choose another program or try later.",
                Some("no_image") => "No picture came back. Change the request or try again.",
                _ => "The program could not finish this picture.",
            });
        }
        if let Some(cost) = report.as_ref().ok().and_then(|v| v["cost"].as_f64()).filter(|v| *v > 0.0) {
            layout::column_wide(ui, w, |column| {
                column.put(|width| words::paragraph(ui, &format!("Estimated cost US${cost:.2}"), t::LABEL, width));
                column.space(space::word());
            });
        }
        let again = self.done();
        let label = if failed { "Try again" } else if again { "Make again" } else { "Make" };
        let id = if failed { "maker-picture-retry" } else { "maker-picture-go" };
        let off = app.imagegen.busy().then_some("Another picture is being made")
            .or_else(|| (d.notes.trim().is_empty() && d.references.is_empty()).then_some("Describe a picture or add a reference"));
        if Button::new(id, label, "Send this request and the pictures you picked to the program below")
            .big().width(w).key(Bound::Panel(GO_KEY)).off(off)
            .tone(if again { Tone::Plain } else { Tone::Primary }).show(ui)
        {
            self.go(app);
        }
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
        choices.push("This level only");
    }
    let at = if draft.map_only {
        if map_available { choices.len() - 1 } else { choices.len() }
    } else {
        locals.iter().position(|(id, _)| id == &draft.package).map_or(0, |n| n + 1)
    };
    let shown = choices.get(at).copied().unwrap_or("This level is closed");
    let tip = Tip::new("Keep in", "The package or the open level that gets the new tag");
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
        draft.before = false;
        draft.ready = false;
    }
}
