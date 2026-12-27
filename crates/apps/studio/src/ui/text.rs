//! Map annotations and localized text: the strings searched through
//! `strings.list` and edited through `strings.set` and `strings.reset`
//! (docs/apps/studio/frame-content.md, "Content").
//!
//! The Strings page is a list and a detail, built from the data-view kit
//! (`controls::page_header`, `page_section`, the rows and `view_state`;
//! docs/apps/studio/design-standards.md, "Data views"). The list is the
//! paged search, clipped. The detail is the selected string: its header
//! with the write chip, Save, **Revert draft** and **Use game text…**
//! (which asks before it removes the package's line); the
//! game's text, the package's, the field, how the game draws it, the
//! language and the length against the game's buffer; then the other
//! `unic` tags its key is in, which a write changes too.
//!
//! The field holds the game's icons as `‹E123›` tokens (its font has no
//! glyph for them), and the preview under it shows the text as the game
//! draws it, icons as the game font's own glyph pictures. **Icons…** opens
//! every private-use glyph of the game font; a click inserts it at the
//! field's cursor. The list draws the same pictures. The icons are
//! `app::glyph_set`'s. What is typed is a draft of the app
//! (`app/string_drafts.rs`), the same drafts `strings.set {stage: true}`
//! and `strings.draft.*` read and settle.

use dear_imgui_rs::{
    InputTextCallback, InputTextCallbackHandler, ListClipper, TableColumnFlags, TableColumnWidth,
    TableFlags, TextCallbackData, TextureId, Ui, WindowFlags,
};
use map::FourCC;
use serde_json::{Value, json};
use studio_proto::method;
use tags::localization::Language;

use super::controls::{self, HeadAction, PageHead, ViewState, WriteChip};
use super::map_list::MapListUi;
use crate::app::Action;
use crate::app::font_edit::Origin;
use crate::app::glyph_set::{self, GameGlyphs, Run};
use crate::app::string_drafts::{DraftFilter, DraftGroup, DraftKey};
use crate::theme::{self, ButtonKind};
use crate::viewport::Gpu;
use crate::{App, api::Api};

const PAGE: usize = 200;
/// The row's height.
const ROW_H: f32 = 24.0;
/// The room the detail takes under the list when they stack.
const DETAIL_H: f32 = 320.0;
/// The width from which the list and the detail sit side by side, and the
/// list's width there.
const SPLIT_W: f32 = 720.0;
const LIST_MIN_W: f32 = 300.0;
const LIST_MAX_W: f32 = 560.0;
/// The widest the list grows while no row is picked.
const LIST_IDLE_MAX_W: f32 = 820.0;
/// The lines of the preview.
const PREVIEW_LINES: usize = 4;
const ICONS_POPUP: &str = "##text-icons-popup";
/// What **Use game text…** asks before it takes the package's line out.
const RESET_ASK: &str = "Use game text?###text-reset-ask";
/// An icon in the picker: its cell's side in points, and the cells across.
const ICON_CELL: f32 = 28.0;
const ICON_COLS: usize = 12;
/// The most UTF-16 units a string holds: the game's UI buffer, which
/// `strings.set` and `strings.draft.save` hold a text to
/// (docs/formats/tags/localization.md).
const MAX_UNITS: usize = 255;

/// Why Save and Use game text wait while the listing is another map's or
/// package's than the open one.
const STALE: &str = "The open map or write target changed: the list reads again";
const OVER: &str = "Over the game's 255 UTF-16 units: shorten it to save";

/// The selected string: what the listing says of it, kept up to date from
/// each listing, and the field's text.
struct Editing {
    /// The string's key as `strings.list` gives it: what `strings.set` takes.
    id: String,
    /// The `unic` tag of the row picked (`strings.list`'s `tag`): with the
    /// id, which row is selected.
    tag_id: String,
    name: String,
    /// The tag's name.
    tag: String,
    language: Language,
    /// What the game will show: the package's text when it has one.
    shown: String,
    /// The map's own text, when the package overrides it.
    original: Option<String>,
    /// The other `unic` tags that hold the key: a write changes it there too.
    shared: Vec<String>,
    /// The field, icons as `‹E123›` tokens.
    edit: String,
    /// The field's cursor as a byte offset, as of the last frame it was active.
    cursor: usize,
    /// The app's draft of this string as this pane last saw it: a draft
    /// that differs was staged or dropped elsewhere (`strings.draft.*`).
    drafted: Option<String>,
}

/// What the field asks of the app's drafts after an edit.
#[derive(Debug, PartialEq, Eq)]
enum DraftStep {
    Keep,
    /// The field differs from what the game shows: this is the draft.
    Set(String),
    /// The field is back to what the game shows: no draft.
    Remove,
}

impl Editing {
    /// The row of `strings.list` picked, in `language`, opening on the
    /// app's draft of it when there is one.
    fn from_row(row: &Value, language: Language, draft: Option<&str>) -> Self {
        let id = row["id"].as_str().unwrap_or_default();
        let mut e = Editing {
            id: id.to_owned(),
            tag_id: row["tag"].as_str().unwrap_or_default().to_owned(),
            name: row["name"].as_str().unwrap_or(id).to_owned(),
            tag: row["tag_name"].as_str().unwrap_or_default().to_owned(),
            language,
            shown: String::new(),
            original: None,
            shared: Vec::new(),
            edit: String::new(),
            cursor: 0,
            drafted: draft.map(str::to_owned),
        };
        e.refresh(row);
        e.edit = glyph_set::to_tokens(draft.unwrap_or(&e.shown));
        e.cursor = e.edit.len();
        e
    }

    /// What a new listing says of the row. A field that held what the
    /// game showed, with no draft, follows the new text.
    fn refresh(&mut self, row: &Value) {
        let lang = self.language.code();
        let clean = self.drafted.is_none() && self.text() == self.shown;
        self.shown = row["texts"][lang].as_str().unwrap_or_default().to_owned();
        self.original = row["originals"][lang].as_str().map(str::to_owned);
        self.shared = row["shared"]
            .as_array()
            .map(|tags| {
                tags.iter()
                    .map(|t| t["tag_name"].as_str().or(t["tag"].as_str()).unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if clean {
            self.set_field(&self.shown.clone());
        }
    }

    fn is(&self, row: &Value) -> bool {
        row["id"].as_str() == Some(self.id.as_str()) && row["tag"].as_str() == Some(self.tag_id.as_str())
    }

    fn overridden(&self) -> bool {
        self.original.is_some()
    }

    /// The map's own text.
    fn game_text(&self) -> &str {
        self.original.as_deref().unwrap_or(&self.shown)
    }

    /// The package's text, when it overrides the map's.
    fn package_text(&self) -> Option<&str> {
        self.overridden().then_some(self.shown.as_str())
    }

    /// The text the field says, icons as characters.
    fn text(&self) -> String {
        glyph_set::from_tokens(&self.edit)
    }

    fn dirty(&self) -> bool {
        self.text() != self.shown
    }

    fn set_field(&mut self, text: &str) {
        self.edit = glyph_set::to_tokens(text);
        self.cursor = self.edit.len();
    }

    /// Follow the app's draft: one staged (`strings.set {stage: true}`) or
    /// dropped (`strings.draft.discard`, the banner, a save) elsewhere
    /// shows in the field.
    fn follow(&mut self, held: Option<&str>) {
        if held != self.drafted.as_deref() {
            let text = held.unwrap_or(&self.shown).to_owned();
            self.set_field(&text);
            self.drafted = held.map(str::to_owned);
        }
    }

    /// After the field's edit: what the draft becomes, so no switch loses
    /// what was typed.
    fn settle(&mut self) -> DraftStep {
        let text = self.text();
        if text != self.shown {
            if self.drafted.as_deref() == Some(text.as_str()) {
                return DraftStep::Keep;
            }
            self.drafted = Some(text.clone());
            DraftStep::Set(text)
        } else if self.drafted.take().is_some() {
            DraftStep::Remove
        } else {
            DraftStep::Keep
        }
    }

    /// **Revert draft**: the field goes back to what the game shows (the
    /// package's text, or the map's). Whether there was a draft to drop.
    fn revert_draft(&mut self) -> bool {
        let shown = self.shown.clone();
        self.set_field(&shown);
        self.drafted.take().is_some()
    }

    /// Save wrote `text` to the package: it is what the game shows, and
    /// the draft is spent.
    fn saved(&mut self, text: String) {
        if self.original.is_none() {
            self.original = Some(std::mem::take(&mut self.shown));
        }
        self.shown = text;
        let shown = self.shown.clone();
        self.set_field(&shown);
        self.drafted = None;
    }

    /// **Use game text** took the package's line out: the map's own text
    /// shows again, and the draft went with it.
    fn used_game_text(&mut self) {
        if let Some(own) = self.original.take() {
            self.shown = own;
        }
        let shown = self.shown.clone();
        self.set_field(&shown);
        self.drafted = None;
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

/// The length of `text` as the game holds it, in UTF-16 units: an icon is
/// one, a character past U+FFFF two.
fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The length row: "12 of 255".
fn length_line(units: usize) -> String {
    format!("{units} of {MAX_UNITS}")
}

/// Why a length cannot be saved, when it cannot.
fn length_over(units: usize) -> Option<String> {
    (units > MAX_UNITS).then(|| {
        let over = units - MAX_UNITS;
        format!("{over} unit{} over: the game's UI buffer holds {MAX_UNITS}, and Save refuses more", plural(over))
    })
}

/// Why Save is off, if it is.
fn save_off(dirty: bool, units: usize, stale: Option<&'static str>) -> Option<&'static str> {
    if units > MAX_UNITS {
        Some(OVER)
    } else if !dirty {
        Some("Nothing changed")
    } else {
        stale
    }
}

/// Why **Revert draft** is off, if it is.
fn revert_off(drafted: bool) -> Option<&'static str> {
    (!drafted).then_some("No draft: the field shows what the game shows")
}

/// The params a row's **Save** (`strings.set`, with `text` added) and
/// **Remove package text** (`strings.reset`) send: the row's key, and the
/// map its listing read, which the API refuses once another map is open.
pub(crate) fn row_params(id: &str, language: Language, package: &str, listed: Option<&str>) -> Value {
    json!({"id": id, "language": language.code(), "package": package, "map": listed})
}

/// Why **Use game text** is off, if it is.
fn reset_off(overridden: bool, stale: Option<&'static str>) -> Option<&'static str> {
    if !overridden { Some("The package holds no text for it: the game's own shows") } else { stale }
}

/// What **Use game text…** asks before it takes the package's line out:
/// the package and language, the other tags the key changes in too, and
/// the unsaved edit it drops. Nothing is removed until it is answered.
fn reset_question(name: &str, package: &str, language: Language, shared: usize, drafted: bool) -> String {
    let mut q = format!(
        "Remove the {} text of {name} from {package}? The game's own text shows again.",
        language_name(language)
    );
    if shared > 0 {
        let one = shared == 1;
        q.push_str(&format!(
            " {shared} other tag{} hold{} the key and change{} too.",
            plural(shared),
            if one { "s" } else { "" },
            if one { "s" } else { "" },
        ));
    }
    if drafted {
        q.push_str(" The unsaved edit in the field is lost.");
    }
    q
}

/// The icons `text` holds, each once, in order.
fn icons_in(text: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for run in glyph_set::runs(text) {
        if let Run::Icon(unit) = run
            && !out.contains(&unit)
        {
            out.push(unit);
        }
    }
    out
}

/// The duplicate-ids line: which other tags a write changes.
fn shared_line(n: usize, language: Language) -> String {
    match n {
        0 => format!("Only this tag holds the key in {}: a write changes this row alone.", language_name(language)),
        _ => format!(
            "{n} other tag{} hold{} the key in {}: Save and Use game text change {} too.",
            plural(n),
            if n == 1 { "s" } else { "" },
            language_name(language),
            if n == 1 { "it" } else { "them" },
        ),
    }
}

fn language_name(language: Language) -> &'static str {
    match language {
        Language::English => "English",
        Language::Japanese => "Japanese",
        Language::German => "German",
        Language::French => "French",
        Language::Spanish => "Spanish",
        Language::Italian => "Italian",
        Language::Korean => "Korean",
        Language::Chinese => "Chinese",
        Language::Portuguese => "Portuguese",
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
    /// The map the shown listing read (`strings.list`'s `map`): what its
    /// drafts, Save and Reset are keyed on.
    listed: Option<String>,
    /// Why the banner's or Review's last Save did not write.
    banner_note: Option<String>,
    /// The group of drafts Review asks about before discarding it.
    discarding: Option<DraftGroup>,
    /// Why the detail's last Save or Use game text did not write.
    note: Option<String>,
    /// The string writes (`StringDrafts::revision`) the shown listing
    /// has seen: a write from File > Save or the agent API lists again.
    revision: u64,
}

/// Unsaved text a switch would leave behind: the drafts it covers, and the
/// language to show once they are saved or discarded.
struct Prompt {
    scope: DraftFilter,
    then: Option<Language>,
    /// Why the last Save did not write them.
    error: Option<String>,
}

/// Ask what to do with the drafts of `scope` before a switch leaves them, when
/// there are some and no question is open.
fn ask(prompt: &mut Option<Prompt>, app: &App, scope: DraftFilter, then: Option<Language>) {
    if prompt.is_none() && scope.map.is_some() && app.string_drafts.count(&scope) > 0 {
        *prompt = Some(Prompt { scope, then, error: None });
    }
}

/// The map a listing reads now and the package it shows: the open map and
/// the write target (`strings.list`'s `map` and `package`).
fn live_identity(app: &App) -> (Option<String>, String) {
    (app.loaded_map().or_else(|| app.session.map_name()).map(str::to_owned), app.patch_package(None))
}

/// Save the drafts of `scope` (every draft when it names nothing), or why
/// the first that did not write failed, naming it (it stays a draft).
fn save_drafts(app: &mut App, scope: &DraftFilter) -> Result<(), String> {
    let mut params = scope_params(scope);
    if scope.is_empty() {
        params["all"] = json!(true);
    }
    match Api::new().call(app, method::STRINGS_DRAFT_SAVE, params) {
        Ok(done) => match done["failed"].as_array().and_then(|f| f.first()) {
            Some(f) => Err(format!(
                "{}: {}",
                f["id"].as_str().unwrap_or("a string"),
                f["error"].as_str().unwrap_or("it did not save")
            )),
            None => Ok(()),
        },
        Err(why) => Err(why.message),
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// The banner's count and scope: "2 unsaved strings · 1 here, 1 elsewhere".
fn banner_line(total: usize, here: usize) -> String {
    let elsewhere = total.saturating_sub(here);
    format!("{total} unsaved string{} · {here} here, {elsewhere} elsewhere", plural(total))
}

/// What the banner says after **Save all**, by the drafts left: none
/// when every group wrote.
fn save_all_note(left: usize) -> Option<String> {
    (left > 0).then(|| format!("{left} string{} did not write: the Log names each group and why", plural(left)))
}

/// The banner's Review: "Review 2 edits".
fn review_label(total: usize) -> String {
    format!("Review {total} edit{}", plural(total))
}

/// A group of drafts in Review and in Discard's question.
fn group_label(group: &DraftGroup, n: usize) -> String {
    format!("{} · {} · {} · {n} edit{}", group.map, group.language, group.package, plural(n))
}

/// What Review asks before it discards a group: the whole group and count.
fn discard_question(group: &DraftGroup, n: usize) -> String {
    format!(
        "Discard {n} unsaved edit{} of {} in {} for {}? {} text is lost.",
        plural(n),
        group.map,
        group.language,
        group.package,
        if n == 1 { "Its" } else { "Their" },
    )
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
/// picture (an outlined box, its code on hover, where the font has none),
/// cut to `width`.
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
                // No picture for it: an outlined box the size of a glyph,
                // so it reads as a missing icon, not as words of the
                // string; its code is on hover (the field keeps its token).
                None => {
                    if x + h > width {
                        return;
                    }
                    let (a, b) = ([pos[0] + x + 1.5, pos[1] + 1.5], [pos[0] + x + h - 1.5, pos[1] + h - 1.5]);
                    dl.add_rect(a, b, theme::FAINT).rounding(2.0).build();
                    let q = ui.calc_text_size("?");
                    dl.add_text([(a[0] + b[0] - q[0]) * 0.5, pos[1] + (h - q[1]) * 0.5], theme::FAINT, "?");
                    if ui.is_window_hovered() && ui.is_mouse_hovering_rect(a, b) {
                        ui.tooltip_text(format!("Missing icon ‹{unit:X}›: the game font has no picture for it"));
                    }
                    x += h + 1.0;
                }
            },
        }
    }
}

/// What the list needs of the page to draw its rows.
struct ListCtx<'a> {
    language: Language,
    /// The map and package the listing read: its drafts' keys.
    listed: &'a str,
    package: &'a str,
    /// The selected row's id and tag.
    selected: Option<(&'a str, &'a str)>,
    query: &'a str,
}

/// What the list was asked this frame.
#[derive(Default)]
struct ListPick {
    row: Option<usize>,
    clear_search: bool,
}

/// The string list, `height` high: Name and Text, a row 24 pt with its
/// text fitted (whole on hover), clipped to the rows in view. An
/// overridden row is in the accent colour with **edited** at its right, a
/// drafted one says **unsaved**. With no rows, the state says why.
fn draw_list(ui: &Ui, app: &App, rows: &[Value], ctx: &ListCtx<'_>, sheet: Option<Sheet<'_>>, height: f32) -> ListPick {
    let mut pick = ListPick::default();
    if rows.is_empty() {
        if ctx.query.is_empty() {
            controls::view_state_marked(
                ui,
                ViewState::Empty,
                theme::type_glyph::strings_page().0,
                &format!("No strings in {}", language_name(ctx.language)),
                "This map's unic tags hold no text in this language. Pick another language.",
                None,
            );
        } else {
            pick.clear_search = controls::view_state(
                ui,
                ViewState::NoMatches,
                &format!("No strings match \u{201c}{}\u{201d}", ctx.query),
                "Search finds names, ids and text in the language shown.",
                Some(("Clear search", "text-clear-search")),
            );
        }
        return pick;
    }
    let lang = ctx.language.code();
    let flags = theme::table_flags()
        .flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X | TableFlags::SCROLL_Y | TableFlags::RESIZABLE);
    let Some(_table) = ui.begin_table_with_sizing("##text-table", 2, flags, [0.0, height.max(96.0)], 0.0) else {
        return pick;
    };
    let name_w = (ui.content_region_avail()[0] * 0.3).clamp(120.0, 260.0);
    ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(name_w)));
    ui.table_setup_column("Text", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
    let head = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
    theme::table_head(ui, &[]);
    drop(head);
    for i in ListClipper::new(rows.len()).begin(ui).iter() {
        let row = &rows[i];
        let id = row["id"].as_str().unwrap_or_default();
        let tag_id = row["tag"].as_str().unwrap_or_default();
        let text = row["texts"][lang].as_str().unwrap_or_default();
        let own = row["overridden"]
            .as_array()
            .is_some_and(|l| l.iter().any(|c| c.as_str() == Some(lang)));
        let name = row["name"].as_str().unwrap_or(id);
        let tag = row["tag_name"].as_str().unwrap_or_default();
        // A row with a draft says so, whichever row is selected.
        let drafted = app
            .string_drafts
            .get(&DraftKey {
                map: ctx.listed.to_owned(),
                language: lang.to_owned(),
                id: id.to_owned(),
                package: ctx.package.to_owned(),
            })
            .is_some();
        ui.table_next_row_with_flags(dear_imgui_rs::TableRowFlags::NONE, ROW_H);
        ui.table_next_column();
        // Cut before the key's last component, so keys that differ at
        // their end stay apart; the divider moves for more.
        let name_room = ui.content_region_avail()[0].max(1.0);
        ui.text_disabled(theme::fit_key(ui, name, name_room));
        ui.table_next_column();
        let (pos, room) = (ui.cursor_screen_pos(), ui.content_region_avail()[0]);
        let on = ctx.selected == Some((id, tag_id));
        if ui
            .selectable_config(format!("##string-{i}"))
            .selected(on)
            .size([0.0, 18.0])
            .build()
        {
            pick.row = Some(i);
        }
        let tip = if own {
            format!("{name} · {tag}\nEdited in {}; the game's text is {:?}", ctx.package, row["originals"][lang].as_str().unwrap_or_default())
        } else {
            format!("{name} · {tag}")
        };
        let tip = if drafted { format!("{tip}\nUnsaved draft: select the row to see it") } else { tip };
        ui.set_item_tooltip(tip);
        let badge = match (drafted, own) {
            (true, _) => Some(("unsaved", theme::WARN)),
            (false, true) => Some(("edited", theme::FAINT)),
            _ => None,
        };
        let mark = badge.map_or(0.0, |(word, _)| ui.calc_text_size(word)[0] + 8.0);
        let at = [pos[0], pos[1] + (18.0 - ui.text_line_height()) / 2.0];
        let colour = if own { theme::ACCENT } else { theme::TEXT };
        draw_runs(ui, sheet, at, text.lines().next().unwrap_or_default(), room - mark, colour);
        if let Some((word, tint)) = badge {
            let x = pos[0] + room - mark + 8.0;
            ui.get_window_draw_list().add_text([x, at[1]], tint, word);
        }
    }
    pick
}

impl TextUi {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        app.sync_map_text();
        // Set again below while the strings list draws: what Cmd+S saves.
        app.string_drafts.listed = None;
        let reveal = std::mem::take(&mut app.map_text.reveal);
        if reveal {
            self.annotations = true;
        }
        // The page owns its one title, as Fonts does: the bench above it
        // has no head of its own.
        controls::page_header(ui, &PageHead {
            glyph: theme::type_glyph::strings_page(),
            title: "Strings",
            kind: "",
            path: "",
            write: None,
            actions: &[],
        });
        let mut view = usize::from(self.annotations);
        if crate::theme::segmented(ui, "text-view", &["Localized strings", "Map annotations"], &[], &mut view) {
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
            let _disabled = crate::theme::off_if(ui, selected.is_some() && selected != Some(label.id), "Another annotation is open: save or close it first");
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
                map: self.listed.clone(),
                package: Some(self.package.clone()),
                ..Default::default()
            };
            ask(&mut self.prompt, app, scope, None);
            self.source = map;
            self.listed = None;
            self.result = None;
            self.page = 0;
            self.editing = None;
            self.note = None;
        }
        // Review in the unsaved-edits list: that group's language, listed
        // afresh (the app checked its map and package are the ones shown).
        if let Some(group) = app.string_drafts.show.take()
            && let Ok(language) = group.language.parse::<Language>()
        {
            self.language = Some(language);
            self.page = 0;
            self.editing = None;
            self.result = None;
        }
        // The listing's identity is the map it read and the package it
        // shows: once the open map or the write target is another, it lists
        // again before anything is drafted or written.
        let (live_map, live_package) = live_identity(app);
        if let Some(Ok(r)) = &self.result
            && (r["map"].as_str() != live_map.as_deref() || r["package"].as_str() != Some(live_package.as_str()))
        {
            self.result = None;
        }
        self.draw_prompt(ui, app);
        if self.source.is_none() {
            controls::view_state_marked(
                ui,
                ViewState::NoSource,
                theme::type_glyph::strings_page().0,
                "No map open",
                "Open a scenario, or browse a map from Content, to search its text.",
                None,
            );
            return;
        }
        let current = self.language.unwrap_or(Language::English);
        // Every unsaved string, here and elsewhere: kept, and offered.
        let here = DraftFilter {
            map: self.listed.clone().or_else(|| live_map.clone()),
            language: Some(current.code().to_owned()),
            package: Some(self.package.clone()),
            id: None,
        };
        // The group in view: File > Save and Cmd+S write its drafts alone.
        app.string_drafts.listed = here.map.clone().map(|map| DraftGroup {
            map,
            language: current.code().to_owned(),
            package: self.package.clone(),
        });
        self.draw_banner(ui, app, &here);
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
        let map = here.map.clone().unwrap_or_default();
        let scope = if map.eq_ignore_ascii_case("mainmenu") { "shared strings (mainmenu)".to_owned() } else { map.clone() };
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
            let _off = crate::theme::off_if(ui, self.page == 0, "Already on the first page");
            if crate::theme::chevron_button(ui, "text-prev", "Previous page", crate::theme::Chevron::Left) && self.page > 0 {
                self.page -= 1;
                refresh = true;
            }
            drop(_off);
            ui.same_line();
            let _off = crate::theme::off_if(ui, last >= total, "Already on the last page");
            if crate::theme::chevron_button(ui, "text-next", "Next page", crate::theme::Chevron::Right) && last < total {
                self.page += 1;
                refresh = true;
            }
        }
        // A string written from File > Save or the agent API lists again:
        // the field then shows what the package holds, not the old text.
        let revision = app.string_drafts.revision();
        if refresh || self.result.is_none() || self.revision != revision {
            self.revision = revision;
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
            if let Some(Err(why)) = &self.result
                && controls::view_state(ui, ViewState::Failed, "Text is unavailable", why, Some(("Try again", "text-retry")))
            {
                self.result = None;
            }
            return;
        };
        if let Some(why) = result["unavailable"].as_str() {
            if controls::view_state(ui, ViewState::Failed, "Text is unavailable", why, Some(("Try again", "text-retry"))) {
                self.result = None;
            }
            return;
        }
        let Some(rows) = result["strings"].as_array() else {
            return;
        };
        let language = self.language.unwrap_or(Language::English);
        let lang = language.code();
        let package = result["package"].as_str().unwrap_or_default();
        let listed = result["map"].as_str().map(str::to_owned);
        if self.listed != listed {
            self.listed = listed;
            self.editing = None;
        }
        if self.package != package {
            // A new write target: the drafts for the old one stay, and are asked about.
            if !self.package.is_empty() {
                let scope = DraftFilter {
                    map: self.listed.clone(),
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
        // What the listing says of the selected row now.
        if let Some(e) = self.editing.as_mut()
            && let Some(row) = rows.iter().find(|r| e.is(r))
        {
            e.refresh(row);
        }
        // The list and the detail side by side where the page is wide, the
        // detail under the list where it is not.
        let wide = ui.content_region_avail()[0] >= SPLIT_W;
        let pick = {
            let ctx = ListCtx {
                language,
                listed: self.listed.as_deref().unwrap_or_default(),
                package: &self.package,
                selected: self.editing.as_ref().map(|e| (e.id.as_str(), e.tag_id.as_str())),
                query: &self.query,
            };
            if wide {
                // Before a row is picked the list has the room: its keys are what
                // tells the rows apart.
                let (share, most) = if self.editing.is_some() { (0.45, LIST_MAX_W) } else { (0.65, LIST_IDLE_MAX_W) };
                let list_w = (ui.content_region_avail()[0] * share).clamp(LIST_MIN_W, most).round();
                let mut pick = ListPick::default();
                theme::panel_pane(ui, "##text-list", list_w, WindowFlags::empty(), || {
                    pick = draw_list(ui, &*app, rows, &ctx, sheet, ui.content_region_avail()[1]);
                });
                pick
            } else {
                let reserve = if self.editing.is_some() { DETAIL_H } else { 0.0 };
                draw_list(ui, app, rows, &ctx, sheet, ui.content_region_avail()[1] - reserve)
            }
        };
        let picked = pick.row.and_then(|i| rows.get(i)).cloned();
        if pick.clear_search {
            self.input.clear();
            self.query.clear();
            self.page = 0;
            self.result = None;
        }
        if let Some(row) = picked {
            // A row with a draft opens on it.
            let key = DraftKey {
                map: self.listed.clone().unwrap_or_default(),
                language: lang.to_owned(),
                id: row["id"].as_str().unwrap_or_default().to_owned(),
                package: self.package.clone(),
            };
            self.editing = Some(Editing::from_row(&row, language, app.string_drafts.get(&key)));
            self.note = None;
        }
        if wide {
            ui.same_line();
            theme::panel_pane(ui, "##text-detail", 0.0, WindowFlags::empty(), || {
                self.draw_detail(ui, app, gpu, pictures);
            });
        } else if self.editing.is_some() {
            theme::panel_body(ui, "##text-detail", || self.draw_detail(ui, app, gpu, pictures));
        }
    }

    /// The question a switch asks when it would leave unsaved text: Save
    /// writes the drafts to their packages, Discard drops them, Cancel
    /// keeps them (the pane still offers them) and stays. A save that fails
    /// keeps the question open with why, and the drafts.
    fn draw_prompt(&mut self, ui: &Ui, app: &mut App) {
        const ASK: &str = "Unsaved text###text-unsaved";
        let Some(prompt) = self.prompt.as_ref() else {
            return;
        };
        let (scope, then, failed) = (prompt.scope.clone(), prompt.then, prompt.error.clone());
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
            plural(held),
            if held == 1 { "is" } else { "are" },
            if held == 1 { "it" } else { "them" },
        ));
        drop(wrap);
        if let Some(why) = &failed {
            crate::ui::message::line(ui, "text-unsaved-failed", &format!("Not saved: {why}"), theme::ERROR);
        }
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
            return;
        }
        if !(discard || save) {
            return;
        }
        if save {
            match save_drafts(app, &scope) {
                Ok(()) => {}
                Err(why) => {
                    // The drafts stay, and so does the question.
                    if let Some(p) = self.prompt.as_mut() {
                        p.error = Some(why);
                    }
                    return;
                }
            }
        } else {
            app.string_drafts.discard(&scope);
        }
        self.prompt = None;
        ui.close_current_popup();
        self.editing = None;
        self.result = None;
        if let Some(language) = then {
            self.language = Some(language);
            self.page = 0;
        }
    }

    /// Every unsaved string, here and elsewhere: the count and its scope,
    /// Review (each group shown, saved or discarded on its own), Save all,
    /// and Discard all apart from them, which names the groups it clears
    /// and asks first.
    fn draw_banner(&mut self, ui: &Ui, app: &mut App, here: &DraftFilter) {
        const REVIEW: &str = "Unsaved strings###text-drafts-review";
        const DISCARD: &str = "Discard unsaved strings?###text-drafts-discard";
        let total = app.string_drafts.len();
        if total > 0 {
            ui.align_text_to_frame_padding();
            ui.text_colored(theme::WARN, banner_line(total, app.string_drafts.count(here)));
            let review = controls::ghost(ui, &review_label(total), "text-drafts-review");
            ui.set_item_tooltip("Each map, language and package with unsaved strings");
            ui.same_line();
            let save = controls::action(ui, "Save all", "text-drafts-save");
            // Discard stands apart from Save, and asks before it clears.
            ui.same_line_with_spacing(0.0, 24.0);
            let discard = controls::ghost(ui, "Discard all…", "text-drafts-discard");
            ui.set_item_tooltip("Names the edits it would drop, then asks");
            if review {
                self.discarding = None;
                ui.open_popup(REVIEW);
            }
            if discard {
                ui.open_popup(DISCARD);
            }
            if save {
                // Every group, through the one unsaved-edits save; the Log
                // names each group that did not write.
                app.dispatch(Action::SaveAllStrings);
                self.banner_note = save_all_note(app.string_drafts.len());
                self.result = None;
            }
            if let Some(why) = &self.banner_note {
                crate::ui::message::line(ui, "text-drafts-note", &format!("Not saved: {why}"), theme::ERROR);
            }
        }
        if let Some(_m) = controls::auto_dialog(ui, REVIEW, None) {
            self.draw_review(ui, app);
        }
        if let Some(_m) = controls::auto_dialog(ui, DISCARD, None) {
            let groups = app.string_drafts.groups();
            let total = app.string_drafts.len();
            let width = controls::dialog_width(ui, 420.0);
            let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
            ui.text(format!("Discard {total} unsaved string{}? These lose their edits:", plural(total)));
            drop(wrap);
            for (group, n) in &groups {
                controls::note(ui, &group_label(group, *n), Some(theme::TEXT));
            }
            let (cancel, go) = controls::action_group(ui, |row| {
                (
                    row.ghost("Cancel", "text-discard-cancel"),
                    row.button(&format!("Discard {total}"), ButtonKind::Danger),
                )
            });
            if cancel || total == 0 || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
                ui.close_current_popup();
            } else if go {
                app.string_drafts.discard(&DraftFilter::default());
                self.banner_note = None;
                ui.close_current_popup();
            }
        }
    }

    /// Review's body: each group whole (map, language, package and count,
    /// wrapped, never cut to make room), then Show, Save and Discard….
    /// Discard asks first, naming the group and its count again, as
    /// Discard all does.
    fn draw_review(&mut self, ui: &Ui, app: &mut App) {
        let groups = app.string_drafts.groups();
        let width = controls::dialog_width(ui, 460.0);
        let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        if groups.is_empty() {
            ui.text_disabled("No unsaved strings.");
        }
        // A group asked about that is gone (saved or discarded elsewhere) asks no more.
        if self.discarding.as_ref().is_some_and(|d| !groups.iter().any(|(g, _)| g == d)) {
            self.discarding = None;
        }
        for (i, (group, n)) in groups.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            ui.text_wrapped(group_label(group, *n));
            if self.discarding.as_ref() == Some(group) {
                ui.text_colored(theme::WARN, discard_question(group, *n));
                let (keep, go) = controls::action_group(ui, |row| {
                    (
                        row.ghost("Keep", &format!("text-group-keep-{i}")),
                        row.button(&format!("Discard {n} edit{}###text-group-discard-go-{i}", plural(*n)), ButtonKind::Danger),
                    )
                });
                if keep {
                    self.discarding = None;
                } else if go {
                    app.string_drafts.discard(&group.filter());
                    self.discarding = None;
                }
                continue;
            }
            // A group of the map and package listed can be shown here.
            let showable = self.listed.as_deref() == Some(group.map.as_str()) && self.package == group.package;
            let (show, save, discard) = controls::action_group(ui, |row| {
                (
                    row.action_off("Show", &format!("text-group-show-{i}"), (!showable).then_some("Another map or package")),
                    row.ghost("Save", &format!("text-group-save-{i}")),
                    row.ghost("Discard…", &format!("text-group-discard-{i}")),
                )
            });
            if show && let Ok(language) = group.language.parse::<Language>() {
                self.language = Some(language);
                self.page = 0;
                self.editing = None;
                self.result = None;
                ui.close_current_popup();
            }
            if save {
                self.banner_note = save_drafts(app, &group.filter()).err();
                self.result = None;
            }
            if discard {
                self.discarding = Some(group.clone());
            }
        }
        drop(wrap);
        if let Some(why) = &self.banner_note {
            crate::ui::message::line(ui, "text-review-note", &format!("Not saved: {why}"), theme::ERROR);
        }
        if controls::ghost(ui, "Close", "text-review-close") || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
            self.discarding = None;
            ui.close_current_popup();
        }
    }

    /// The selected string's detail: its header (the write chip, Save,
    /// **Revert draft** and **Use game text…**, which asks first), the Text section (language,
    /// the game's text, the package's, the field, the preview, its icons
    /// and the length against the game's buffer, then Icons… and Copy),
    /// and the Duplicate ids section (the other tags a write changes).
    fn draw_detail(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        let sheet = self
            .icons
            .glyphs()
            .and_then(|g| pictures.picture(gpu, "text-glyphs", &g.sheet).map(|tex| Sheet { glyphs: g, tex }));
        let Some(e) = self.editing.as_mut() else {
            controls::view_state(
                ui,
                ViewState::Empty,
                "No string selected",
                "Select a row to see its game text, the package's text and its icons, and to edit it.",
                None,
            );
            return;
        };
        // The field and the app's draft of the string follow each other: a
        // draft staged or dropped elsewhere shows here, and what is typed
        // here is drafted, so no switch loses it.
        let key = DraftKey {
            map: self.listed.clone().unwrap_or_default(),
            language: e.language.code().to_owned(),
            id: e.id.clone(),
            package: self.package.clone(),
        };
        e.follow(app.string_drafts.get(&key));
        // A listing of another map or package than the open one writes nothing.
        let (live_map, live_package) = live_identity(app);
        let stale = (self.listed != live_map || self.package != live_package).then_some(STALE);
        let here = DraftFilter { map: self.listed.clone(), package: Some(self.package.clone()), ..Default::default() };
        let scope = self.listed.clone().unwrap_or_default();
        let path = if e.tag.is_empty() { e.id.clone() } else { format!("{} · {}", e.tag, e.id) };
        let actions = [
            HeadAction { text: "Save", id: "text-save", kind: ButtonKind::Primary, off: save_off(e.dirty(), units(&e.text()), stale) },
            HeadAction { text: "Revert draft", id: "text-revert", kind: ButtonKind::Secondary, off: revert_off(e.drafted.is_some()) },
            HeadAction { text: "Use game text…", id: "text-reset", kind: ButtonKind::Secondary, off: reset_off(e.overridden(), stale) },
        ];
        let clicked = controls::page_header(ui, &PageHead {
            glyph: theme::type_glyph::tag(FourCC(*b"unic")),
            title: &e.name,
            kind: "string",
            path: &path,
            write: Some(WriteChip::To {
                package: crate::app::patch_store::package_label(&self.package),
                scope: &scope,
                unsaved: app.string_drafts.count(&here),
            }),
            actions: &actions,
        });
        let mut shown = e.text();
        if controls::page_section(ui, "text-sec-text", "Text", None, true) {
            let column = controls::section_column(ui, &[
                ("Language", ""),
                ("Game text", ""),
                ("Package text", ""),
                ("Edit", ""),
                ("Preview", ""),
                ("Icons", ""),
                ("Length", "UTF-16"),
            ]);
            let language = format!("{} ({})", language_name(e.language), e.language.code());
            controls::fact_row(ui, "Language", "", &language, column, None);
            match e.game_text() {
                "" => controls::fact_row(ui, "Game text", "", "Empty", column, Some(theme::FAINT)),
                own => controls::fact_row(ui, "Game text", "", &glyph_set::to_tokens(own), column, None),
            }
            match e.package_text() {
                Some(text) => controls::fact_row(ui, "Package text", "", &glyph_set::to_tokens(text), column, Some(theme::ACCENT)),
                None => controls::fact_row(ui, "Package text", "", "None: the game's own text shows", column, Some(theme::FAINT)),
            }
            {
                let Editing { edit, cursor, .. } = &mut *e;
                controls::field_row(ui, "Edit", "", column, |width| {
                    ui.input_text_multiline("##text-edit", edit, [width, 64.0])
                        .callback(InputTextCallback::ALWAYS, Caret(cursor))
                        .build()
                });
            }
            // The text as the game draws it: icons as its glyph pictures.
            shown = e.text();
            let line = ui.text_line_height() + 2.0;
            controls::field_row(ui, "Preview", "", column, |width| {
                let lines: Vec<&str> = shown.split('\n').take(PREVIEW_LINES).collect();
                let at = ui.cursor_screen_pos();
                ui.dummy([width, lines.len().max(1) as f32 * line]);
                if shown.is_empty() {
                    ui.get_window_draw_list().add_text(at, theme::FAINT, "Empty");
                }
                for (n, text) in lines.iter().enumerate() {
                    draw_runs(ui, sheet, [at[0], at[1] + n as f32 * line], text, width, theme::TEXT);
                }
            });
            let icons = icons_in(&shown);
            if !icons.is_empty() {
                let names: Vec<String> = icons.iter().map(|u| glyph_set::describe(*u)).collect();
                controls::fact_row(ui, "Icons", "", &names.join(", "), column, None);
            }
            let n = units(&shown);
            controls::fact_row(ui, "Length", "UTF-16", &length_line(n), column, (n > MAX_UNITS).then_some(theme::ERROR));
            if let Some(over) = length_over(n) {
                controls::field_note(ui, &over, column, Some(theme::ERROR));
            }
            if let Some(why) = &self.note {
                controls::field_note(ui, &format!("Not saved: {why}"), column, Some(theme::ERROR));
            }
            let (icons_open, copy) = controls::action_row(ui, column, |row| {
                let w = controls::action_width(row.ui(), &format!("Icons{}", controls::ELLIPSIS), ButtonKind::Ghost);
                (row.item(w, |ui| controls::picker(ui, "Icons", "text-icons") && { controls::popup_anchor::remember(ui, ICONS_POPUP); true }), row.ghost("Copy", "text-copy"))
            });
            if icons_open {
                ui.open_popup(ICONS_POPUP);
            }
            if copy {
                super::interact::set_system_text(ui, &shown);
            }
            if let Some(_open) = crate::ui::controls::begin_popup_below(ui, ICONS_POPUP)
                && let Some(unit) = icon_grid(ui, sheet, self.icons.why())
            {
                e.insert(unit);
                shown = e.text();
            }
        }
        match e.settle() {
            DraftStep::Set(text) => app.string_drafts.set(key.clone(), text),
            DraftStep::Remove => {
                app.string_drafts.remove(&key);
            }
            DraftStep::Keep => {}
        }
        if controls::page_section(ui, "text-sec-shared", "Duplicate ids", Some(e.shared.len()), true) {
            controls::note(ui, &shared_line(e.shared.len(), e.language), None);
            for tag in &e.shared {
                controls::note(ui, tag, Some(theme::TEXT));
            }
        }
        let params = row_params(&e.id, e.language, &self.package, self.listed.as_deref());
        let mut call = match clicked {
            Some(0) => {
                let mut p = params.clone();
                p["text"] = json!(shown);
                Some((method::STRINGS_SET, p))
            }
            Some(1) => {
                if e.revert_draft() {
                    app.string_drafts.remove(&key);
                }
                self.note = None;
                None
            }
            // Use game text… asks first: it removes the package's saved
            // line (in every tag that holds the key) and drops the draft.
            Some(2) => {
                ui.open_popup(RESET_ASK);
                None
            }
            _ => None,
        };
        if let Some(_ask) = controls::auto_dialog(ui, RESET_ASK, None) {
            let width = controls::dialog_width(ui, 400.0);
            let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
            let package = crate::app::patch_store::package_label(&self.package);
            ui.text(reset_question(&e.name, package, e.language, e.shared.len(), e.drafted.is_some()));
            drop(wrap);
            let (cancel, go) = controls::action_group(ui, |row| {
                (
                    row.ghost("Cancel", "text-reset-cancel"),
                    row.button("Remove package text###text-reset-go", ButtonKind::Danger),
                )
            });
            // Still overridden and still the open map's: else nothing to ask.
            let off = reset_off(e.overridden(), stale).is_some();
            if cancel || off || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
                ui.close_current_popup();
            } else if go {
                ui.close_current_popup();
                call = Some((method::STRINGS_RESET, params));
            }
        }
        if let Some((name, params)) = call {
            match Api::new().call(app, name, params) {
                Ok(_) if name == method::STRINGS_SET => {
                    e.saved(shown);
                    self.note = None;
                }
                Ok(_) => {
                    e.used_game_text();
                    self.note = None;
                }
                Err(why) => self.note = Some(why.message),
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_save_and_remove_carry_the_listed_map_and_change_that_row_alone() {
        use ::workspace::strings::{self as overrides, Override};
        use content::package::{Kind, Maps};
        use studio_proto::code;
        use tags::localization::StringId;

        use crate::app::package_doc as doc;
        use crate::app::patch_store::SCRATCH;

        let data = std::env::temp_dir().join(format!("h2s-text-row-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let mut app = App::new();
        app.set_data_root(data.clone());
        app.set_loaded_map("tiny");
        let file = overrides::file_for("tiny");
        let line = |id: u32, language: Language, text: &str| Override { id: StringId(id), language, text: text.into() };
        let saved = || {
            let text = doc::item_file(&data, SCRATCH, Kind::Strings, &file).unwrap().unwrap();
            overrides::parse(&text).unwrap().into_iter().map(|o| (o.id.0, o.language, o.text)).collect::<Vec<_>>()
        };
        doc::new(&data, SCRATCH, "Scratch").unwrap();
        let three = [
            line(0x0800_0001, Language::English, "Hi"),
            line(0x0800_0001, Language::German, "Hallo"),
            line(0x0800_0002, Language::English, "Bye"),
        ];
        let text = overrides::write(&three).unwrap();
        doc::put_item_file(&data, SCRATCH, Kind::Strings, &file, Maps::Names(vec!["tiny".into()]), &text).unwrap();
        let before = saved();
        let mut api = Api::new();
        // A row listed while another map was open: both actions are refused
        // for the stale listing, and nothing changes.
        let stale = row_params("0x08000001", Language::English, SCRATCH, Some("beta"));
        let got = api.call(&mut app, method::STRINGS_RESET, stale.clone()).unwrap_err();
        assert_eq!(got.code, code::REFUSED, "{}", got.message);
        let mut set = stale;
        set["text"] = json!("Hey");
        let got = api.call(&mut app, method::STRINGS_SET, set).unwrap_err();
        assert_eq!(got.code, code::REFUSED, "{}", got.message);
        assert!(got.message.contains("beta"), "{}", got.message);
        assert_eq!(saved(), before);
        // The open map's listing: the map param is the method's own, and
        // Remove takes the chosen row's line alone.
        let here = row_params("0x08000001", Language::English, SCRATCH, Some("tiny"));
        let mut set = here.clone();
        set["text"] = json!("Hey");
        if let Err(got) = api.call(&mut app, method::STRINGS_SET, set) {
            // No map is read here, so the key look-up fails; the params passed.
            assert_ne!(got.code, code::INVALID_PARAMS, "{}", got.message);
            assert!(!got.message.contains("beta"), "{}", got.message);
        }
        let done = api.call(&mut app, method::STRINGS_RESET, here).unwrap();
        assert_eq!(done["removed"], true);
        assert_eq!(done["map"], "tiny");
        // The file keeps language, then key order (`strings::write`).
        assert_eq!(
            saved(),
            [(0x0800_0002, Language::English, "Bye".to_owned()), (0x0800_0001, Language::German, "Hallo".to_owned())]
        );
        // A listing with no map named writes the open one.
        let unnamed = row_params("0x08000002", Language::English, SCRATCH, None);
        assert_eq!(api.call(&mut app, method::STRINGS_RESET, unnamed).unwrap()["removed"], true);
        assert_eq!(saved(), [(0x0800_0001, Language::German, "Hallo".to_owned())]);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_banner_states_the_full_count_and_where_the_edits_are() {
        assert_eq!(banner_line(2, 1), "2 unsaved strings · 1 here, 1 elsewhere");
        assert_eq!(banner_line(1, 0), "1 unsaved string · 0 here, 1 elsewhere");
        assert_eq!(banner_line(3, 3), "3 unsaved strings · 3 here, 0 elsewhere");
        assert_eq!(review_label(2), "Review 2 edits");
        assert_eq!(review_label(1), "Review 1 edit");
    }

    #[test]
    fn a_group_names_its_map_language_package_and_count() {
        let g = DraftGroup { map: "ascension".into(), language: "fr".into(), package: "scratch".into() };
        assert_eq!(group_label(&g, 2), "ascension · fr · scratch · 2 edits");
    }

    #[test]
    fn discarding_a_group_names_the_whole_group_and_its_count_first() {
        let g = DraftGroup { map: "ascension".into(), language: "fr".into(), package: "scratch".into() };
        assert_eq!(discard_question(&g, 2), "Discard 2 unsaved edits of ascension in fr for scratch? Their text is lost.");
        assert_eq!(discard_question(&g, 1), "Discard 1 unsaved edit of ascension in fr for scratch? Its text is lost.");
    }

    #[test]
    fn save_all_names_every_draft_and_a_group_names_its_own() {
        let all = scope_params(&DraftFilter::default());
        assert_eq!(all, json!({}));
        let g = DraftGroup { map: "a".into(), language: "en".into(), package: "mine".into() };
        assert_eq!(scope_params(&g.filter()), json!({"map": "a", "language": "en", "package": "mine"}));
    }

    /// A row as `strings.list` gives it, overridden in English when
    /// `package` is some, with the key also in `shared`.
    fn row(shown: &str, package: Option<&str>, shared: &[&str]) -> Value {
        let mut r = json!({
            "tag": "0xe0000001",
            "tag_name": "ui\\mp_messages",
            "id": "0x08000001",
            "name": "flag_taken",
            "texts": {"en": package.unwrap_or(shown)},
            "overridden": [],
            "originals": {},
            "shared": shared.iter().map(|t| json!({"tag": "0xe0000009", "tag_name": t})).collect::<Vec<_>>(),
        });
        if package.is_some() {
            r["overridden"] = json!(["en"]);
            r["originals"] = json!({"en": shown});
        }
        r
    }

    fn open(r: &Value, draft: Option<&str>) -> Editing {
        Editing::from_row(r, Language::English, draft)
    }

    /// The field typed to `text`, icons as tokens.
    fn typed(e: &mut Editing, text: &str) {
        e.edit = glyph_set::to_tokens(text);
    }

    #[test]
    fn a_row_opens_on_what_the_game_shows_or_on_its_draft() {
        let r = row("Taken", Some("Grabbed"), &[]);
        let e = open(&r, None);
        assert_eq!((e.game_text(), e.package_text()), ("Taken", Some("Grabbed")));
        assert_eq!(e.edit, "Grabbed");
        assert_eq!(e.cursor, e.edit.len());
        assert!(e.drafted.is_none() && !e.dirty());
        // Opening on a draft: the field holds it, and it is dirty.
        let e = open(&r, Some("Stolen \u{e100}"));
        assert_eq!(e.edit, "Stolen ‹E100›");
        assert_eq!(e.drafted.as_deref(), Some("Stolen \u{e100}"));
        assert!(e.dirty());
        // A row with no override: the game's text is what shows.
        let e = open(&row("Taken", None, &[]), None);
        assert_eq!((e.game_text(), e.package_text()), ("Taken", None));
        assert!(e.is(&r) && !e.is(&json!({"id": "0x08000001", "tag": "0xe0000009"})));
    }

    #[test]
    fn typing_drafts_and_typing_back_drops_the_draft() {
        let mut e = open(&row("Taken", None, &[]), None);
        assert_eq!(e.settle(), DraftStep::Keep);
        typed(&mut e, "Taken!");
        assert_eq!(e.settle(), DraftStep::Set("Taken!".into()));
        // The same text again asks nothing more.
        assert_eq!(e.settle(), DraftStep::Keep);
        typed(&mut e, "Taken!!");
        assert_eq!(e.settle(), DraftStep::Set("Taken!!".into()));
        typed(&mut e, "Taken");
        assert_eq!(e.settle(), DraftStep::Remove);
        assert!(e.drafted.is_none());
        assert_eq!(e.settle(), DraftStep::Keep);
    }

    #[test]
    fn a_draft_staged_or_dropped_elsewhere_shows_in_the_field() {
        let mut e = open(&row("Taken", None, &[]), None);
        // strings.set {stage: true} from the agent API.
        e.follow(Some("Staged \u{e101}"));
        assert_eq!(e.edit, "Staged ‹E101›");
        assert_eq!(e.settle(), DraftStep::Keep, "the staged draft is already the app's");
        // The same draft again changes nothing, even with the field typed on.
        typed(&mut e, "Staged and typed");
        e.follow(Some("Staged \u{e101}"));
        assert_eq!(e.edit, "Staged and typed");
        assert_eq!(e.settle(), DraftStep::Set("Staged and typed".into()));
        // strings.draft.discard, the banner or Review: back to what shows.
        e.follow(None);
        assert_eq!(e.edit, "Taken");
        assert!(e.drafted.is_none());
        assert_eq!(e.settle(), DraftStep::Keep);
    }

    #[test]
    fn revert_draft_goes_back_to_what_the_game_shows_and_says_if_there_was_one() {
        let mut e = open(&row("Taken", Some("Grabbed"), &[]), Some("Stolen"));
        assert_eq!(revert_off(e.drafted.is_some()), None);
        assert!(e.revert_draft());
        // Back to the package's text, not the game's: Use game text does that.
        assert_eq!(e.edit, "Grabbed");
        assert!(e.overridden());
        assert_eq!(e.settle(), DraftStep::Keep);
        assert!(!e.revert_draft());
        assert!(revert_off(e.drafted.is_some()).is_some());
    }

    #[test]
    fn use_game_text_takes_the_package_line_and_the_draft_out() {
        let mut e = open(&row("Taken", Some("Grabbed"), &[]), Some("Stolen"));
        assert_eq!(reset_off(e.overridden(), None), None);
        assert_eq!(reset_off(e.overridden(), Some(STALE)), Some(STALE));
        e.used_game_text();
        assert_eq!((e.shown.as_str(), e.edit.as_str()), ("Taken", "Taken"));
        assert!(!e.overridden() && e.drafted.is_none());
        assert!(reset_off(e.overridden(), None).is_some(), "nothing left to take out");
        assert_eq!(e.settle(), DraftStep::Keep);
    }

    #[test]
    fn use_game_text_asks_naming_the_package_language_shared_tags_and_draft() {
        assert_eq!(
            reset_question("flag_taken", "mine", Language::French, 0, false),
            "Remove the French text of flag_taken from mine? The game's own text shows again."
        );
        let q = reset_question("flag_taken", "mine", Language::English, 1, true);
        assert!(q.contains(" 1 other tag holds the key and changes too."), "{q}");
        assert!(q.ends_with(" The unsaved edit in the field is lost."), "{q}");
        let q = reset_question("flag_taken", "mine", Language::English, 3, false);
        assert!(q.contains(" 3 other tags hold the key and change too."), "{q}");
        assert!(!q.contains("lost"));
    }

    #[test]
    fn save_all_says_how_many_did_not_write() {
        assert_eq!(save_all_note(0), None);
        assert_eq!(save_all_note(1).as_deref(), Some("1 string did not write: the Log names each group and why"));
        assert!(save_all_note(2).unwrap().starts_with("2 strings did not write"));
    }

    #[test]
    fn a_save_from_the_menu_shows_the_new_text_once_the_page_lists_again() {
        // A draft over the package's text, then File > Save wrote it: the
        // page lists again (the revision moved) before it follows the draft
        // away, so the field shows the saved text, not the old one.
        let mut e = open(&row("Taken", Some("Grabbed"), &[]), Some("Stolen"));
        e.refresh(&row("Taken", Some("Stolen"), &[]));
        assert_eq!(e.edit, "Stolen", "the draft is kept until the app drops it");
        e.follow(None);
        assert_eq!(e.edit, "Stolen");
        assert!(!e.dirty() && e.drafted.is_none());
        assert_eq!(e.settle(), DraftStep::Keep);
    }

    #[test]
    fn a_save_makes_the_text_the_packages_and_spends_the_draft() {
        let mut e = open(&row("Taken", None, &[]), None);
        typed(&mut e, "Grabbed");
        assert_eq!(e.settle(), DraftStep::Set("Grabbed".into()));
        e.saved("Grabbed".into());
        assert_eq!((e.game_text(), e.package_text()), ("Taken", Some("Grabbed")));
        assert!(e.drafted.is_none() && !e.dirty());
        // strings.set spent the app's draft: following it changes nothing.
        e.follow(None);
        assert_eq!(e.edit, "Grabbed");
        assert_eq!(e.settle(), DraftStep::Keep);
        // A second save keeps the game's text as the original.
        e.saved("Seized".into());
        assert_eq!((e.game_text(), e.package_text()), ("Taken", Some("Seized")));
    }

    #[test]
    fn a_new_listing_moves_a_clean_field_and_leaves_a_typed_one() {
        let mut e = open(&row("Taken", None, &[]), None);
        e.refresh(&row("Taken", Some("Grabbed"), &["ui\\title"]));
        assert_eq!(e.edit, "Grabbed", "nothing typed: the field shows the new text");
        assert_eq!(e.shared, ["ui\\title"]);
        typed(&mut e, "Mine");
        assert_eq!(e.settle(), DraftStep::Set("Mine".into()));
        e.refresh(&row("Taken", Some("Other"), &[]));
        assert_eq!(e.edit, "Mine", "a draft is never overwritten");
        assert!(e.shared.is_empty());
    }

    #[test]
    fn save_is_off_with_the_reason_that_matters_most() {
        assert_eq!(save_off(true, 10, None), None);
        assert_eq!(save_off(false, 10, None), Some("Nothing changed"));
        assert_eq!(save_off(true, 10, Some(STALE)), Some(STALE));
        assert_eq!(save_off(true, MAX_UNITS + 1, Some(STALE)), Some(OVER));
        assert_eq!(save_off(true, MAX_UNITS, None), None);
    }

    #[test]
    fn the_length_counts_utf16_units_against_the_games_buffer() {
        assert_eq!(length_line(12), "12 of 255");
        assert_eq!(length_over(MAX_UNITS - 1), None);
        assert_eq!(length_over(MAX_UNITS), None);
        assert_eq!(length_over(MAX_UNITS + 1).as_deref(), Some("1 unit over: the game's UI buffer holds 255, and Save refuses more"));
        assert!(length_over(MAX_UNITS + 3).unwrap().starts_with("3 units over"));
        // An icon is one unit; a character past U+FFFF is two; a token in
        // the field counts as the icon it stands for.
        assert_eq!(units("abc"), 3);
        assert_eq!(units("\u{e100}"), 1);
        assert_eq!(units("\u{1f600}"), 2);
        assert_eq!(units(&glyph_set::from_tokens("Press ‹E100› to go")), 13);
        // The boundary, typed: 254 letters and an icon fit; one more does not.
        let mut e = open(&row("Taken", None, &[]), None);
        typed(&mut e, &format!("{}\u{e100}", "x".repeat(MAX_UNITS - 1)));
        assert_eq!(units(&e.text()), MAX_UNITS);
        assert_eq!(save_off(e.dirty(), units(&e.text()), None), None);
        e.cursor = 0;
        e.insert(0xe101);
        assert_eq!(units(&e.text()), MAX_UNITS + 1);
        assert_eq!(save_off(e.dirty(), units(&e.text()), None), Some(OVER));
        // Over the limit is still drafted: nothing typed is lost.
        assert!(matches!(e.settle(), DraftStep::Set(_)));
    }

    #[test]
    fn an_icon_goes_in_at_the_cursor_as_a_token() {
        let mut e = open(&row("Press  to go", None, &[]), None);
        e.cursor = "Press ".len();
        e.insert(0xe100);
        assert_eq!(e.edit, "Press ‹E100› to go");
        assert_eq!(e.cursor, "Press ‹E100›".len());
        assert_eq!(e.text(), "Press \u{e100} to go");
        // A cursor inside a character steps back to its start.
        let mut e = open(&row("é", None, &[]), None);
        e.cursor = 1;
        e.insert(0xe101);
        assert_eq!(e.edit, "‹E101›é");
        // A cursor past the end goes at the end.
        e.cursor = 99;
        e.insert(0xe102);
        assert!(e.edit.ends_with("é‹E102›"));
        // The icons a text holds, each once, in order; tokens that are not icons stay text.
        assert_eq!(icons_in("\u{e101}a\u{e100}\u{e101}"), [0xe101, 0xe100]);
        assert_eq!(icons_in(&glyph_set::from_tokens("‹E100› ‹ZZZZ›")), [0xe100]);
        assert!(icons_in("plain").is_empty());
    }

    #[test]
    fn duplicate_ids_say_which_other_tags_a_write_changes() {
        let e = open(&row("Taken", None, &["ui\\title", "ui\\credits"]), None);
        assert_eq!(e.shared, ["ui\\title", "ui\\credits"]);
        assert_eq!(shared_line(2, Language::English), "2 other tags hold the key in English: Save and Use game text change them too.");
        assert_eq!(shared_line(1, Language::French), "1 other tag holds the key in French: Save and Use game text change it too.");
        assert_eq!(shared_line(0, Language::English), "Only this tag holds the key in English: a write changes this row alone.");
        // A shared tag with no name is named by its id.
        let mut r = row("Taken", None, &[]);
        r["shared"] = json!([{"tag": "0xe0000009", "tag_name": null}]);
        assert_eq!(open(&r, None).shared, ["0xe0000009"]);
    }
}
