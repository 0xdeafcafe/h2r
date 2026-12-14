//! Map annotations and localized text: the strings searched through
//! `strings.list` and edited through `strings.set` and `strings.reset`
//! (docs/apps/studio/frame.md, "Content" > "Text").
//!
//! A row is selected to edit its text in the language shown. The field holds
//! the game's icons as `‹E123›` tokens (its font has no glyph for them), and
//! the line under it shows the text as the game draws it, icons as the game
//! font's own glyph pictures. **Icons…** opens every private-use glyph of
//! the game font; a click inserts it at the field's cursor. The table draws
//! the same pictures. The icons are `app::glyph_set`'s.

use dear_imgui_rs::{
    InputTextCallback, InputTextCallbackHandler, ListClipper, TableColumnFlags, TableColumnWidth,
    TableFlags, TextCallbackData, TextureId, Ui,
};
use serde_json::{Value, json};
use studio_proto::method;
use tags::localization::Language;

use super::controls;
use super::map_list::MapListUi;
use crate::app::font_edit::Origin;
use crate::app::glyph_set::{self, GameGlyphs, Run};
use crate::app::string_drafts::{DraftFilter, DraftKey};
use crate::theme;
use crate::viewport::Gpu;
use crate::{App, api::Api};

const PAGE: usize = 200;
/// The row's height, and the room the editor under the table takes.
const ROW_H: f32 = 24.0;
const EDITOR_H: f32 = 250.0;
const ICONS_POPUP: &str = "##text-icons-popup";
/// An icon in the picker: its cell's side in points, and the cells across.
const ICON_CELL: f32 = 28.0;
const ICON_COLS: usize = 12;

/// The row being edited: what the table showed of it when it was picked,
/// kept up to date from the listing, and the field's text.
struct Editing {
    /// The string's key as `strings.list` gives it: what `strings.set` takes.
    id: String,
    name: String,
    tag: String,
    language: Language,
    /// What the game will show: the package's text when it has one.
    shown: String,
    /// The map's own text, when the package overrides it.
    original: Option<String>,
    /// The field, icons as `‹E123›` tokens.
    edit: String,
    /// The field's cursor as a byte offset, as of the last frame it was active.
    cursor: usize,
    /// The app's draft of this string as this pane last saw it: a draft
    /// that differs was staged or dropped elsewhere (`strings.draft.*`).
    drafted: Option<String>,
}

impl Editing {
    fn overridden(&self) -> bool {
        self.original.is_some()
    }

    /// The text the field says, icons as characters.
    fn text(&self) -> String {
        glyph_set::from_tokens(&self.edit)
    }

    fn dirty(&self) -> bool {
        self.text() != self.shown
    }

    /// Put the icon `unit` in the field at its cursor.
    fn insert(&mut self, unit: u16) {
        let token = format!("‹{unit:X}›");
        let mut at = self.cursor.min(self.edit.len());
        while !self.edit.is_char_boundary(at) {
            at -= 1;
        }
        self.edit.insert_str(at, &token);
        self.cursor = at + token.len();
    }
}

/// The icon glyphs of the font of the open source's fonts folder, read once
/// for each origin.
#[derive(Default)]
struct Icons {
    read: Option<(Option<Origin>, Result<GameGlyphs, String>)>,
}

impl Icons {
    fn sync(&mut self, app: &App) {
        let origin = app.font_origin();
        if self.read.as_ref().is_some_and(|(o, _)| *o == origin) {
            return;
        }
        let glyphs = match &origin {
            Some(o) => GameGlyphs::load(o),
            None => Err("open a disc image or a maps folder to see the game's icons".to_owned()),
        };
        self.read = Some((origin, glyphs));
    }

    fn glyphs(&self) -> Option<&GameGlyphs> {
        self.read.as_ref().and_then(|(_, g)| g.as_ref().ok())
    }

    fn why(&self) -> Option<&str> {
        self.read.as_ref().and_then(|(_, g)| g.as_ref().err()).map(String::as_str)
    }
}

/// The glyph sheet on the GPU with the glyphs it holds, for drawing.
#[derive(Clone, Copy)]
struct Sheet<'a> {
    glyphs: &'a GameGlyphs,
    tex: TextureId,
}

#[derive(Default)]
pub(super) struct TextUi {
    annotations: bool,
    annotation_filter: String,
    input: String,
    query: String,
    language: Option<Language>,
    source: Option<String>,
    page: usize,
    result: Option<Result<Value, String>>,
    icons: Icons,
    editing: Option<Editing>,
    /// The write target the shown listing is for.
    package: String,
    /// A switch waiting on the owner's answer about unsaved text.
    prompt: Option<Prompt>,
    /// What the last save or reset said.
    note: Option<Result<String, String>>,
}

/// Unsaved text a switch would leave behind: the drafts it covers, and the
/// language to show once they are saved or discarded.
struct Prompt {
    scope: DraftFilter,
    then: Option<Language>,
}

/// Ask what to do with the drafts of `scope` before a switch leaves them, when
/// there are some and no question is open.
fn ask(prompt: &mut Option<Prompt>, app: &App, scope: DraftFilter, then: Option<Language>) {
    if prompt.is_none() && scope.map.is_some() && app.string_drafts.count(&scope) > 0 {
        *prompt = Some(Prompt { scope, then });
    }
}

/// `scope` as the params of `strings.draft.save` and `strings.draft.discard`.
fn scope_params(scope: &DraftFilter) -> Value {
    let mut v = json!({});
    for (key, field) in [
        ("map", &scope.map),
        ("language", &scope.language),
        ("id", &scope.id),
        ("package", &scope.package),
    ] {
        if let Some(f) = field {
            v[key] = json!(f);
        }
    }
    v
}

/// The field's cursor, read each frame it is active.
struct Caret<'a>(&'a mut usize);

impl InputTextCallbackHandler for Caret<'_> {
    fn on_always(&mut self, data: TextCallbackData<'_>) {
        *self.0 = data.cursor_pos();
    }
}

/// `text` as the game draws it from `pos`: words, and each icon as its glyph
/// picture (as its token where the font has none), cut to `width`.
fn draw_runs(ui: &Ui, sheet: Option<Sheet<'_>>, pos: [f32; 2], text: &str, width: f32, colour: [f32; 4]) {
    let dl = ui.get_window_draw_list();
    let h = ui.text_line_height();
    let mut x = 0.0;
    for run in glyph_set::runs(text) {
        match run {
            Run::Text(t) => {
                if x + ui.calc_text_size(t)[0] > width {
                    dl.add_text([pos[0] + x, pos[1]], colour, theme::fit(ui, t, (width - x).max(0.0)));
                    return;
                }
                dl.add_text([pos[0] + x, pos[1]], colour, t);
                x += ui.calc_text_size(t)[0];
            }
            Run::Icon(unit) => match sheet.and_then(|s| s.glyphs.uv(unit).map(|uv| (s.tex, uv))) {
                Some((tex, (a, b))) => {
                    if x + h > width {
                        return;
                    }
                    dl.add_image(tex, [pos[0] + x, pos[1]], [pos[0] + x + h, pos[1] + h], a, b, theme::IMAGE);
                    x += h + 1.0;
                }
                None => {
                    let token = format!("‹{unit:X}›");
                    if x + ui.calc_text_size(&token)[0] > width {
                        return;
                    }
                    dl.add_text([pos[0] + x, pos[1]], colour, &token);
                    x += ui.calc_text_size(&token)[0];
                }
            },
        }
    }
}

impl TextUi {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        app.sync_map_text();
        let reveal = std::mem::take(&mut app.map_text.reveal);
        if reveal {
            self.annotations = true;
        }
        let mut view = usize::from(self.annotations);
        if crate::theme::segmented(ui, "text-view", &["Localized strings", "Map annotations"], &mut view) {
            self.annotations = view == 1;
        }
        if self.annotations {
            self.draw_annotations(ui, app, reveal);
        } else {
            self.draw_strings(ui, app, gpu, pictures);
        }
    }

    fn draw_annotations(&mut self, ui: &Ui, app: &mut App, reveal: bool) {
        let Some(map) = app.session.map_name() else {
            ui.text_wrapped("Open a scenario to see its annotations.");
            return;
        };
        ui.text_disabled(format!("{map} · Editor annotations"));
        if let Some(draft) = app.map_text.draft.as_mut() {
            let [x, y, z] = draft.at;
            ui.text_disabled(format!("Position {x:.2}, {y:.2}, {z:.2}"));
            if reveal {
                ui.set_keyboard_focus_here();
            }
            ui.input_text_multiline("##map-annotation-text", &mut draft.text, [-1.0, 90.0]).build();
            let missing = draft.text.trim().is_empty().then_some("Enter annotation text");
            if super::controls::action_off(ui, "Save text", "map-annotation-save", missing)
                && let Err(why) = app.map_text.save()
            {
                app.map_text.error = Some(why);
            }
            ui.same_line();
            if super::controls::action(ui, "Cancel", "map-annotation-cancel") {
                app.map_text.draft = None;
            }
        }
        if let Some(why) = app.map_text.error.as_deref() {
            super::states::failed(ui, "Map text could not be read or saved", why);
        }
        if app.map_text.labels().is_empty() && app.map_text.draft.is_none() {
            ui.text_wrapped("Choose Add map text in the viewport’s More menu and click the map.");
        }
        if app.map_text.labels().is_empty() {
            return;
        }
        ui.set_next_item_width(-1.0);
        ui.input_text("##map-annotation-filter", &mut self.annotation_filter)
            .hint("Find map annotations")
            .build();
        let query = self.annotation_filter.trim().to_lowercase();
        let rows = app.map_text.labels();
        let selected = app.map_text.draft.as_ref().map(|label| label.id);
        let mut pick = None;
        for label in rows.iter().filter(|label| label.text.to_lowercase().contains(&query)) {
            let first = label.text.lines().next().unwrap_or_default();
            let name = super::controls::fit_text(ui, first, ui.content_region_avail()[0]);
            let _disabled = ui.begin_disabled_with_cond(selected.is_some() && selected != Some(label.id));
            if ui.selectable_config(format!("{name}###map-annotation-{}", label.id))
                .selected(selected == Some(label.id))
                .build()
                && selected != Some(label.id)
            {
                pick = Some(label.clone());
            }
            ui.set_item_tooltip(&label.text);
        }
        if let Some(label) = pick {
            app.map_text.draft = Some(label);
            app.map_text.reveal = true;
        }
    }

    fn draw_strings(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        let map = app.shown_map_name().map(str::to_owned);
        if self.source != map {
            // The drafts of the map being left stay; ask what to do with them.
            let scope = DraftFilter {
                map: self.source.clone(),
                package: Some(self.package.clone()),
                ..Default::default()
            };
            ask(&mut self.prompt, app, scope, None);
            self.source = map;
            self.result = None;
            self.page = 0;
            self.editing = None;
            self.note = None;
        }
        self.draw_prompt(ui, app);
        let Some(map) = self.source.as_deref() else {
            ui.text_wrapped("Open a scenario or browse a map from Content to search its text.");
            return;
        };
        let current = self.language.unwrap_or(Language::English);
        // Unsaved text outside what the pane shows: kept, and offered.
        let here = DraftFilter {
            map: Some(map.to_owned()),
            language: Some(current.code().to_owned()),
            package: Some(self.package.clone()),
            id: None,
        };
        let elsewhere = app.string_drafts.len() - app.string_drafts.count(&here);
        if elsewhere > 0 {
            ui.align_text_to_frame_padding();
            ui.text_disabled(format!(
                "{elsewhere} unsaved edit{} in other maps, languages or packages",
                if elsewhere == 1 { "" } else { "s" }
            ));
            let all = DraftFilter::default();
            let (save, discard) = controls::action_group(ui, |row| {
                (row.ghost("Save all", "text-drafts-save"), row.ghost("Discard all", "text-drafts-discard"))
            });
            if save {
                let all_params = json!({"all": true});
                self.note = Some(match Api::new().call(app, method::STRINGS_DRAFT_SAVE, all_params) {
                    Ok(done) => match done["failed"].as_array().and_then(|f| f.first()) {
                        Some(f) => Err(f["error"].as_str().unwrap_or("a draft did not save").to_owned()),
                        None => Ok("Saved the unsaved text: the game shows it after a reload".to_owned()),
                    },
                    Err(why) => Err(why.message),
                });
                self.result = None;
            }
            if discard {
                app.string_drafts.discard(&all);
                self.editing = None;
            }
        }
        // The search row: the query, then the language at the right. The row
        // is the width the pane has, so the combo never runs under a scrollbar.
        let combo_w = 96.0;
        let spacing = ui.clone_style().item_spacing()[0];
        let changed = crate::theme::search(
            ui,
            "##text-query",
            "Find words or a string name",
            &mut self.input,
            (ui.content_region_avail()[0] - combo_w - spacing).max(64.0),
        );
        // A query runs on Enter or when the box loses focus after an edit, and
        // when it is cleared.
        let entered = ui.is_item_deactivated_after_edit() || (changed && self.input.is_empty());
        let mut refresh = entered;
        if refresh {
            self.query = self.input.trim().to_owned();
            self.page = 0;
        }
        ui.same_line();
        if let Some(_list) = crate::theme::combo(ui, "##text-language", current.code(), combo_w) {
            for language in Language::ALL {
                if ui
                    .selectable_config(language.code())
                    .selected(language == current)
                    .build()
                {
                    if language != current && app.string_drafts.count(&here) > 0 {
                        // Unsaved text in this language: ask before leaving it.
                        ask(&mut self.prompt, app, here.clone(), Some(language));
                    } else {
                        self.language = Some(language);
                        self.page = 0;
                        self.editing = None;
                        refresh = true;
                    }
                }
            }
        }
        // One caption row: the count and the scope, the pager at its right.
        let total = self
            .result
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(|r| r["total"].as_u64());
        let scope = if map.eq_ignore_ascii_case("mainmenu") { "shared strings (mainmenu)".to_owned() } else { map.to_owned() };
        let caption = match total {
            Some(n) => format!("{} matches · {scope}", super::library::grouped(n as usize)),
            None => scope,
        };
        ui.align_text_to_frame_padding();
        ui.text_disabled(&caption);
        if let Some(total) = total.map(|n| n as usize).filter(|n| *n > PAGE) {
            let first = self.page * PAGE + 1;
            let last = ((self.page + 1) * PAGE).min(total);
            let position = format!("{}-{} of {}", super::library::grouped(first), super::library::grouped(last), super::library::grouped(total));
            let word = crate::theme::caption_width(ui, &position);
            let width = word + 8.0 + 2.0 * crate::theme::control_h() + spacing;
            let right = ui.cursor_pos()[0] + ui.content_region_avail()[0];
            ui.same_line_with_pos((right - width).max(0.0));
            ui.align_text_to_frame_padding();
            crate::theme::caption_label(ui, &position);
            ui.same_line_with_spacing(0.0, 8.0);
            let _off = ui.begin_disabled_with_cond(self.page == 0);
            if crate::theme::chevron_button(ui, "text-prev", "Previous page", crate::theme::Chevron::Left) && self.page > 0 {
                self.page -= 1;
                refresh = true;
            }
            drop(_off);
            ui.same_line();
            let _off = ui.begin_disabled_with_cond(last >= total);
            if crate::theme::chevron_button(ui, "text-next", "Next page", crate::theme::Chevron::Right) && last < total {
                self.page += 1;
                refresh = true;
            }
        }
        if refresh || self.result.is_none() {
            let language = self.language.unwrap_or(Language::English).code();
            self.result = Some(
                Api::new()
                    .call(
                        app,
                        method::STRINGS_LIST,
                        json!({
                            "language": language,
                            "query": self.query,
                            "limit": PAGE,
                            "offset": self.page * PAGE,
                        }),
                    )
                    .map_err(|why| why.message),
            );
        }
        let Some(Ok(ref result)) = self.result else {
            if let Some(Err(ref why)) = self.result {
                super::states::failed(ui, "Text is unavailable", why);
            }
            return;
        };
        if let Some(why) = result["unavailable"].as_str() {
            super::states::failed(ui, "Text is unavailable", why);
            return;
        }
        let Some(rows) = result["strings"].as_array() else {
            return;
        };
        let language = self.language.unwrap_or(Language::English);
        let lang = language.code();
        let package = result["package"].as_str().unwrap_or_default();
        if self.package != package {
            // A new write target: the drafts for the old one stay, and are asked about.
            if !self.package.is_empty() {
                let scope = DraftFilter {
                    map: Some(map.to_owned()),
                    package: Some(self.package.clone()),
                    ..Default::default()
                };
                ask(&mut self.prompt, app, scope, None);
                self.editing = None;
            }
            self.package = package.to_owned();
        }
        self.icons.sync(app);
        // The game font's glyphs on the GPU, when it has any.
        let sheet = self
            .icons
            .glyphs()
            .and_then(|g| pictures.picture(gpu, "text-glyphs", &g.sheet).map(|tex| Sheet { glyphs: g, tex }));
        // What the listing says of the row being edited now.
        if let Some(e) = self.editing.as_mut()
            && let Some(row) = rows.iter().find(|r| r["id"].as_str() == Some(e.id.as_str()))
        {
            e.shown = row["texts"][lang].as_str().unwrap_or_default().to_owned();
            e.original = row["originals"][lang].as_str().map(str::to_owned);
        }
        let selected = self.editing.as_ref().map(|e| e.id.as_str());
        let reserve = if self.editing.is_some() { EDITOR_H } else { 0.0 };
        let height = (ui.content_region_avail()[1] - reserve).max(96.0);
        let mut picked: Option<Editing> = None;
        // A string table: Name, Text; a row is 24 pt and its text fits, whole
        // on hover. A click selects the row to edit; an overridden row is in
        // the accent colour with **edited** at its right.
        let flags = theme::table_flags()
            .flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X | TableFlags::SCROLL_Y);
        if let Some(_table) = ui.begin_table_with_sizing("##text-table", 2, flags, [0.0, height], 0.0) {
            let name_w = (ui.content_region_avail()[0] * 0.3).clamp(120.0, 260.0);
            ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(name_w)));
            ui.table_setup_column("Text", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
            let head = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
            theme::table_head(ui, &[]);
            drop(head);
            for i in ListClipper::new(rows.len()).begin(ui).iter() {
                let row = &rows[i];
                let id = row["id"].as_str().unwrap_or_default();
                let text = row["texts"][lang].as_str().unwrap_or_default();
                let own = row["overridden"]
                    .as_array()
                    .is_some_and(|l| l.iter().any(|c| c.as_str() == Some(lang)));
                let name = row["name"].as_str().or(Some(id)).unwrap_or_default();
                let tag = row["tag_name"].as_str().unwrap_or_default();
                ui.table_next_row_with_flags(dear_imgui_rs::TableRowFlags::NONE, ROW_H);
                ui.table_next_column();
                ui.text_disabled(controls::fit_text(ui, name, name_w - 12.0));
                ui.table_next_column();
                let (pos, room) = (ui.cursor_screen_pos(), ui.content_region_avail()[0]);
                let on = selected == Some(id);
                if ui
                    .selectable_config(format!("##string-{i}"))
                    .selected(on)
                    .size([0.0, 18.0])
                    .build()
                {
                    picked = Some(Editing {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        tag: tag.to_owned(),
                        language,
                        shown: text.to_owned(),
                        original: row["originals"][lang].as_str().map(str::to_owned),
                        edit: glyph_set::to_tokens(text),
                        cursor: text.len(),
                        drafted: None,
                    });
                }
                let tip = if own {
                    format!("{name} · {tag}\nEdited in {package}; the game's text is {:?}", row["originals"][lang].as_str().unwrap_or_default())
                } else {
                    format!("{name} · {tag}")
                };
                ui.set_item_tooltip(tip);
                let mark = if own { ui.calc_text_size("edited")[0] + 8.0 } else { 0.0 };
                let at = [pos[0], pos[1] + (18.0 - ui.text_line_height()) / 2.0];
                let colour = if own { theme::ACCENT } else { theme::TEXT };
                draw_runs(ui, sheet, at, text.lines().next().unwrap_or_default(), room - mark, colour);
                if own {
                    let x = pos[0] + room - mark + 8.0;
                    ui.get_window_draw_list().add_text([x, at[1]], theme::FAINT, "edited");
                }
            }
        }
        if let Some(mut p) = picked {
            // A row with a draft opens on it.
            let key = DraftKey {
                map: self.source.clone().unwrap_or_default(),
                language: p.language.code().to_owned(),
                id: p.id.clone(),
                package: self.package.clone(),
            };
            p.drafted = app.string_drafts.get(&key).map(str::to_owned);
            if let Some(draft) = &p.drafted {
                p.edit = glyph_set::to_tokens(draft);
            }
            self.editing = Some(p);
            self.note = None;
        }
        self.draw_editor(ui, app, gpu, pictures);
    }

    /// The question a switch asks when it would leave unsaved text: Save
    /// writes the drafts to their packages, Discard drops them, Cancel
    /// keeps them (the pane still offers them) and stays.
    fn draw_prompt(&mut self, ui: &Ui, app: &mut App) {
        const ASK: &str = "Unsaved text###text-unsaved";
        let Some(prompt) = self.prompt.as_ref() else {
            return;
        };
        let (scope, then) = (prompt.scope.clone(), prompt.then);
        let held = app.string_drafts.count(&scope);
        if held == 0 {
            self.prompt = None;
            return;
        }
        if !ui.is_popup_open(ASK) {
            ui.open_popup(ASK);
        }
        let Some(_modal) = controls::auto_dialog(ui, ASK, None) else {
            return;
        };
        let width = controls::dialog_width(ui, 380.0);
        let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        let where_ = match (&scope.map, &scope.package) {
            (Some(m), Some(p)) => format!("{m} in {p}"),
            (Some(m), None) => m.clone(),
            _ => "the maps".to_owned(),
        };
        ui.text(format!(
            "{held} string edit{} of {where_} {} not saved. Save {} first?",
            if held == 1 { "" } else { "s" },
            if held == 1 { "is" } else { "are" },
            if held == 1 { "it" } else { "them" },
        ));
        drop(wrap);
        let (cancel, discard, save) = controls::action_group(ui, |row| {
            (
                row.ghost("Cancel", "text-unsaved-cancel"),
                row.button("Discard", theme::ButtonKind::Danger),
                row.primary_action_off("Save", "text-unsaved-save", None),
            )
        });
        if cancel || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
            self.prompt = None;
            ui.close_current_popup();
        } else if discard || save {
            let mut moved = true;
            if save {
                let done = Api::new().call(app, method::STRINGS_DRAFT_SAVE, scope_params(&scope));
                self.note = Some(match done {
                    Ok(done) => match done["failed"].as_array().and_then(|f| f.first()) {
                        Some(f) => {
                            moved = false;
                            Err(f["error"].as_str().unwrap_or("a draft did not save").to_owned())
                        }
                        None => Ok("Saved: the game shows it after a reload".to_owned()),
                    },
                    Err(why) => {
                        moved = false;
                        Err(why.message)
                    }
                });
            } else {
                app.string_drafts.discard(&scope);
            }
            self.prompt = None;
            ui.close_current_popup();
            if moved {
                self.editing = None;
                self.result = None;
                if let Some(language) = then {
                    self.language = Some(language);
                    self.page = 0;
                }
            }
        }
    }

    /// The edit field under the table for the selected row: the text, how
    /// the game draws it, then Save, Revert, Reset and the icons.
    fn draw_editor(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if self.editing.is_none() {
            return;
        }
        let sheet = self
            .icons
            .glyphs()
            .and_then(|g| pictures.picture(gpu, "text-glyphs", &g.sheet).map(|tex| Sheet { glyphs: g, tex }));
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        ui.separator();
        ui.align_text_to_frame_padding();
        let mut head = format!("{} · {}", e.name, e.tag);
        if e.overridden() {
            head.push_str(" · edited");
        }
        ui.text_disabled(controls::fit_text(ui, &head, ui.content_region_avail()[0]));
        // The field and the app's draft of the string follow each other: a
        // draft staged or dropped elsewhere shows here, and what is typed
        // here is drafted, so no switch loses it.
        let key = DraftKey {
            map: self.source.clone().unwrap_or_default(),
            language: e.language.code().to_owned(),
            id: e.id.clone(),
            package: self.package.clone(),
        };
        let held = app.string_drafts.get(&key).map(str::to_owned);
        if held != e.drafted {
            e.edit = glyph_set::to_tokens(held.as_deref().unwrap_or(&e.shown));
            e.drafted = held;
        }
        let Editing { edit, cursor, .. } = &mut *e;
        ui.input_text_multiline("##text-edit", edit, [-1.0, 64.0])
            .callback(InputTextCallback::ALWAYS, Caret(cursor))
            .build();
        // The text as the game draws it: icons as its glyph pictures.
        let shown = e.text();
        let line = ui.text_line_height();
        let width = ui.content_region_avail()[0];
        for (n, text) in shown.split('\n').take(4).enumerate() {
            let at = ui.cursor_screen_pos();
            ui.dummy([width, line + 2.0]);
            if n == 0 && text.is_empty() {
                ui.get_window_draw_list().add_text(at, theme::FAINT, "Preview");
            }
            draw_runs(ui, sheet, at, text, width, theme::TEXT);
        }
        let dirty = e.dirty();
        let (id, language, text) = (e.id.clone(), e.language, e.text());
        if dirty {
            app.string_drafts.set(key.clone(), text.clone());
            e.drafted = Some(text.clone());
        } else if e.drafted.take().is_some() {
            app.string_drafts.remove(&key);
        }
        let mut save = false;
        let mut reset = false;
        let mut insert: Option<u16> = None;
        let idle = (!dirty).then_some("Nothing changed");
        save |= controls::action_off(ui, "Save", "text-save", idle);
        ui.same_line();
        if controls::action_off(ui, "Revert", "text-revert", idle) {
            e.edit = glyph_set::to_tokens(&e.shown);
        }
        if e.overridden() {
            ui.same_line();
            reset = controls::action(ui, "Use game text", "text-reset");
            ui.set_item_tooltip("Take the package's text out: the map's own shows again");
        }
        ui.same_line();
        if controls::picker(ui, "Icons", "text-icons") {
            ui.open_popup(ICONS_POPUP);
        }
        ui.same_line();
        if controls::action(ui, "Copy", "text-copy") {
            super::interact::set_system_text(ui, &text);
        }
        if let Some(_open) = ui.begin_popup(ICONS_POPUP) {
            insert = icon_grid(ui, sheet, self.icons.why());
        }
        if let Some(unit) = insert {
            e.insert(unit);
        }
        match &self.note {
            Some(Ok(done)) => ui.text_disabled(done),
            Some(Err(why)) => crate::ui::message::line(ui, "text-1", &why, theme::ERROR),
            None => {}
        }
        if save || reset {
            let call = if save {
                (method::STRINGS_SET, json!({"id": id, "language": language.code(), "text": text, "package": self.package}))
            } else {
                (method::STRINGS_RESET, json!({"id": id, "language": language.code(), "package": self.package}))
            };
            self.note = Some(match Api::new().call(app, call.0, call.1) {
                Ok(done) => {
                    let package = done["package"].as_str().unwrap_or("the write target");
                    if reset {
                        if let Some(e) = self.editing.as_mut() {
                            e.edit = glyph_set::to_tokens(e.original.as_deref().unwrap_or(&e.shown));
                        }
                        Ok(format!("Took the text out of {package}: the game's own shows after a reload"))
                    } else {
                        Ok(format!("Saved to {package}: the game shows it after a reload"))
                    }
                }
                Err(why) => Err(why.message),
            });
            self.result = None;
        }
    }
}

/// The popup of every icon glyph of the game font, each drawn as the game
/// does; hover says its code and name. The unit clicked, if any.
fn icon_grid(ui: &Ui, sheet: Option<Sheet<'_>>, why: Option<&str>) -> Option<u16> {
    let Some(s) = sheet else {
        ui.text_disabled(why.unwrap_or("The game font's icons did not load."));
        return None;
    };
    ui.text_disabled(format!("{} icons · {}", s.glyphs.units.len(), s.glyphs.font));
    let mut clicked = None;
    let rows = s.glyphs.units.len().div_ceil(ICON_COLS);
    let width = ICON_COLS as f32 * (ICON_CELL + 2.0);
    let height = (rows as f32 * (ICON_CELL + 2.0)).min(300.0);
    theme::fixed_pane(ui, "##text-icons-grid", [width, height], || {
        let dl = ui.get_window_draw_list();
        for (n, unit) in s.glyphs.units.iter().enumerate() {
            if n % ICON_COLS != 0 {
                ui.same_line_with_spacing(0.0, 2.0);
            }
            let p = ui.cursor_screen_pos();
            let q = [p[0] + ICON_CELL, p[1] + ICON_CELL];
            if ui.invisible_button(format!("##icon-{unit:04x}"), [ICON_CELL, ICON_CELL]) {
                clicked = Some(*unit);
            }
            let fill = if ui.is_item_hovered() { theme::RULE_STRONG } else { theme::INPUT };
            dl.add_rect(p, q, fill).filled(true).build();
            if let Some((a, b)) = s.glyphs.uv(*unit) {
                dl.add_image(s.tex, p, q, a, b, theme::IMAGE);
            }
            if ui.is_item_hovered() {
                ui.tooltip_text(glyph_set::describe(*unit));
            }
        }
    });
    clicked
}
