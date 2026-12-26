//! The game type script window (docs/apps/studio/guide/editor-guide.md, "Game type
//! scripts"): a `.rules` file in a text widget coloured by the language's
//! semantic tokens, with completion as you type, hover, signature help,
//! underlined problems and their quick fixes, rename, go to definition,
//! the uses of the name at the cursor, the hints and lenses after a line
//! (parameter names, settings values read out, Check and Run in game on
//! the header, each handler's worst-case ops), the check report, and the
//! reload into the paired game. **Symbols** (Cmd+Shift+O) searches the outline and
//! jumps, **Back** returns from a jump, F8 and Shift+F8 step through the
//! problems, and the line under the toolbar says what is saved and
//! reloaded where. "Open in VS Code", "Open in Zed" and "Open in
//! editor" hand the script's file to an outside editor; [`poll`]
//! (`App::poll_external`) brings its saves back and sends edits here to
//! the file.
//!
//! The state and every pure helper live in `app::rules_edit`; this file
//! only draws. The text widget draws its glyphs and its frame transparent
//! (`theme::HIDDEN_TEXT`), and the window draws the frame, the highlights,
//! the coloured text and the underlines on its own draw list, which Dear
//! ImGui renders under the widget's child window. The widget keeps its
//! own cursor, selection and undo, drawn over them.
//!
//! The order matters: a multiline text widget is a child window whose
//! background is `FrameBg`, rendered after its parent's draw list. With
//! an opaque `FrameBg` that background covers anything the parent draws
//! under it, so the text widget's `FrameBg` is cleared here and
//! [`frame`] paints `theme::SCRIPT_FRAME` itself.

use crate::ui::controls;
use std::path::PathBuf;
use std::time::Instant;

use dear_imgui_rs::{
    FocusedFlags, InputTextCallback, InputTextCallbackHandler, InputTextMultilineFlags,
    Key, MouseButton, StyleColor, TextCallbackData, Ui, WindowFlags, sys,
};

use agent_proto::rules::ReloadMode;

use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_type::Lens;
use crate::app::rules_edit::{self, Edit, HoverBlock, Mark, MenuKind, Pane, Replacement, Resolve, RulesEditor, Span, outline};
use crate::app::{Action, App};
use crate::theme::{self, Fonts, icon};

/// The most rows the list at the caret shows before it scrolls.
const MENU_ROWS: usize = 10;

/// A hover's and a list's documentation wrap at about this many
/// characters.
const POPUP_COLUMNS: f32 = 60.0;

/// The text widget's callback: hands it the editor's pending edit or
/// cursor move, takes the list's selected row on Enter or Tab, keeps the
/// cursor still while Up and Down move the list, and reports the cursor
/// and the last character typed.
pub(super) struct Caret<'a> {
    pub(super) want: &'a mut Option<usize>,
    pub(super) edit: &'a mut Option<Edit>,
    pub(super) cursor: &'a mut usize,
    /// The edit the list's selected row makes, taken on Enter or Tab.
    pub(super) accept: Option<Edit>,
    pub(super) accepted: &'a mut bool,
    /// Where to keep the cursor this frame (Up or Down moved the list).
    pub(super) hold: Option<usize>,
    /// A character a shortcut used this frame, not to be typed.
    pub(super) swallow: Option<char>,
    pub(super) typed: &'a mut Option<char>,
}

impl InputTextCallbackHandler for Caret<'_> {
    fn char_filter(&mut self, c: char) -> Option<char> {
        if (c == '\n' || c == '\t') && self.accept.is_some() && !*self.accepted {
            *self.accepted = true;
            return None;
        }
        if self.swallow == Some(c) {
            self.swallow = None;
            return None;
        }
        *self.typed = Some(c);
        Some(c)
    }

    fn on_always(&mut self, mut data: TextCallbackData<'_>) {
        let accepted = if *self.accepted { self.accept.take() } else { None };
        if let Some(edit) = accepted.or_else(|| self.edit.take()) {
            take(&mut data, &edit);
        } else if let Some(at) = self.hold.take() {
            let at = boundary(data.str(), at);
            data.set_cursor_pos(at);
            data.clear_selection();
        }
        if let Some(want) = self.want.take() {
            let at = boundary(data.str(), want);
            data.set_cursor_pos(at);
            data.clear_selection();
        }
        *self.cursor = data.cursor_pos();
    }
}

/// `at`, clamped to the text and moved back to a character's start.
fn boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Puts an edit into the widget's buffer: the whole text when it
/// differs, then the cursor or the selection.
fn take(data: &mut TextCallbackData<'_>, edit: &Edit) {
    if data.str() != edit.text {
        let len = data.str().len();
        data.remove_chars(0, len);
        data.insert_chars(0, &edit.text);
    }
    match edit.select {
        Some((a, b)) if a < b && b <= edit.text.len() => {
            data.set_selection_start(a);
            data.set_selection_end(b);
            data.set_cursor_pos(b);
        }
        _ => {
            let at = boundary(data.str(), edit.cursor);
            data.set_cursor_pos(at);
            data.clear_selection();
        }
    }
}

/// The game type page (docs/apps/studio/game-setup.md, "Game type page"):
/// the lens switch, then the Rules lens (this file's [`window`]), the
/// Presets lens or the Map setup lens. Rules and Presets are one file and
/// save together; Map setup saves the map's own. The switch marks a lens
/// with unsaved edits. The question a replacement of a changed script
/// waits on is drawn here, over whichever lens shows.
pub fn game_type_page(
    ui: &Ui,
    app: &mut App,
    fonts: &Fonts,
    dialogs: bool,
    st: &mut crate::ui::game_setup::GameSetupUi,
    actions: &mut Vec<Action>,
) {
    replace_dialog(ui, app);
    let lens = app.game_setup.game_type.lens;
    head(ui, app, lens, actions);
    match lens {
        Lens::Rules => window(ui, app, fonts, dialogs),
        Lens::Presets => {
            app.rules.show = false;
            crate::ui::game_presets::lens(ui, app, fonts, &mut st.presets, dialogs, actions);
        }
        Lens::MapSetup => {
            app.rules.show = false;
            crate::ui::game_setup::map_setup_lens(ui, app, st, actions);
        }
    }
}

/// A starter's label as its title and the kind it is: `Slayer (built in)`
/// is **Slayer**, a built-in game type.
fn title_and_kind(name: &str) -> (&str, &'static str) {
    if let Some(t) = name.strip_suffix(" (built in)") {
        (t, "Built-in game type")
    } else if let Some(t) = name.strip_suffix(" (example)") {
        (t, "Example game type")
    } else {
        (name, "Game type")
    }
}

/// The lenses the page offers: all three on every view, so the tabs never
/// move; a game type with no map setup says so on Map setup, with the way
/// to Forge.
fn lenses() -> Vec<Lens> {
    Lens::ALL.to_vec()
}

/// The page head: the game type's name and kind, the lenses and Save at
/// its right; then, under it, one quiet line for every lens: whether it
/// has unsaved changes and where Save writes (the one place
/// `App::save_rules_item` writes). A clean file says no state of its own. Rules and Presets are one file and save
/// together; Map setup saves the map's own.
fn head(ui: &Ui, app: &mut App, lens: Lens, actions: &mut Vec<Action>) {
    use controls::drawer::{Act, Segment};
    use controls::page_head::{GAP, acts_width, filter_width};
    let file = matches!(lens, Lens::Rules | Lens::Presets);
    let save = if file && app.rules.is_starter() { "Save a copy" } else { "Save" };
    let save = format!("{} {save}", icon::SAVE);
    let refusal = app.game_type_save_refusal(lens);
    let tip = match lens {
        Lens::Rules | Lens::Presets if app.rules.is_starter() => {
            "Save your own copy of this built-in game type, its rules and presets together (Cmd+S)"
        }
        Lens::Rules | Lens::Presets => "Save the game type: its rules and presets together (Cmd+S)",
        Lens::MapSetup => "Save the map setup with the open map (Cmd+S)",
    };
    // The primary face only while there is something to save.
    let kind = if app.game_type_dirty(lens) { theme::ButtonKind::Primary } else { theme::ButtonKind::Secondary };
    let acts = [Act::button(&save, "game-type-save", kind).off(refusal.as_deref()).tip(tip)];
    let shown = lenses();
    let options: Vec<Segment<'_>> = shown.iter().map(|l| (l.label(), None)).collect();
    let at = shown.iter().position(|l| *l == lens).unwrap_or(0);
    let right = filter_width(ui, &options) + GAP + acts_width(ui, &acts);
    let name = app.rules.display_name();
    let (title, kind) = title_and_kind(&name);
    let mut band = controls::page_head(ui, (icon::SWORDS, theme::DIM), title, kind, right);
    let picked = band.filter("game-type-lens", &options, at);
    let pressed = band.acts(&acts);
    band.end();
    if let Some(i) = picked {
        actions.push(Action::GameSetup(SetupAction::Lens(shown[i])));
    }
    if pressed == Some(0) {
        actions.push(match lens {
            Lens::Rules | Lens::Presets => Action::SaveRules,
            Lens::MapSetup => Action::GameSetup(SetupAction::SaveLens(Lens::MapSetup)),
        });
    }
    let mut parts = Vec::new();
    match lens {
        // A game type with no map setup has nothing to say here.
        Lens::MapSetup if app.game_type_info().map_mode.is_none() => {}
        Lens::MapSetup if app.game_type_dirty(Lens::MapSetup) => parts.push(("Map setup has unsaved changes".to_owned(), theme::WARN)),
        Lens::MapSetup => {}
        _ if app.game_type_dirty(Lens::Presets) => parts.push(("Unsaved changes".to_owned(), theme::WARN)),
        _ => {}
    }
    if file {
        let p = app.rules_save_place();
        let in_package = crate::app::patch_store::package_label(&p.package);
        let place = if p.copy {
            format!("Saves a copy to {} in {in_package}", p.file)
        } else {
            format!("Saves to {} in {in_package}", p.file)
        };
        parts.push((place, theme::DIM));
    }
    controls::stat_line(ui, &parts);
}

const REPLACE_POPUP: &str = "Unsaved script###rules-replace";

/// The question New, Open, a starter pick or Game content waits on when
/// the script has unsaved edits ([`App::rules_replace`]): Save, Discard or
/// Cancel. Closing it is Cancel; a failed Save keeps the script and asks
/// again.
pub(in crate::ui) fn replace_dialog(ui: &Ui, app: &mut App) {
    let mut want = app.rules.replacing.is_some();
    if !want && !ui.is_popup_open(REPLACE_POPUP) {
        return;
    }
    let next = app.rules.replacing.as_ref().map(Replacement::label).unwrap_or_default();
    let title = app.rules.title.clone();
    let mut answer = None;
    controls::dialog(ui, REPLACE_POPUP, &mut want, [400.0, 140.0], [560.0, 280.0], || {
        ui.text_wrapped(format!("{title} has unsaved changes. Save them to the edit target before opening {next}?"));
        ui.spacing();
        controls::action_group(ui, |row| {
            if row.button("Save###rules-replace-save", theme::ButtonKind::Primary) {
                answer = Some(Resolve::Save);
            }
            if row.button("Discard###rules-replace-discard", theme::ButtonKind::Danger) {
                answer = Some(Resolve::Discard);
            }
            if row.button("Cancel###rules-replace-cancel", theme::ButtonKind::Secondary) {
                answer = Some(Resolve::Cancel);
            }
        });
        answer.is_some()
    });
    if answer.is_none() && !want && app.rules.replacing.is_some() {
        answer = Some(Resolve::Cancel);
    }
    if let Some(answer) = answer
        && let Err(why) = app.rules_resolve(answer)
    {
        app.error(why);
    }
}

/// The window's body: the toolbar, the text with its line numbers, the
/// pane under it (Problems, Check, Settings) and the status row.
pub fn window(ui: &Ui, app: &mut App, fonts: &Fonts, dialogs: bool) {
    // Drawn: its tab is the one showing.
    app.rules.show = false;
    #[cfg(all(target_os = "macos", feature = "rules-web"))]
    if app.rules_view.enabled {
        app.rules.typing = false;
        spike(ui, app, fonts);
        return;
    }
    sync_tags(app);
    toolbar(ui, app, fonts, dialogs);
    conflict_row(ui, app);
    rename_row(ui, app);
    let status = ui.frame_height_with_spacing();
    // A clean script shows its issues as the status row's one line: the
    // pane keeps its tabs (Check stays a click away) and the code takes
    // the rest.
    let pane_h = if clean_issues(&app.rules) {
        ui.frame_height_with_spacing() + 2.0
    } else {
        (ui.content_region_avail()[1] * 0.3).clamp(ui.text_line_height_with_spacing() * 7.0, 320.0)
    };
    let mut notes = Vec::new();
    let mut clicked = None;
    let body = (ui.content_region_avail()[1] - pane_h - status).max(ui.text_line_height_with_spacing() * 4.0);
    crate::theme::code_pane(ui, "##rules-body", body, || {
        let (said, lens) = editor(ui, &mut app.rules, fonts);
        notes.extend(said);
        clicked = lens;
    });
    match clicked {
        Some(rules_edit::LensAction::Check) => app.rules.pane = Pane::Check,
        Some(rules_edit::LensAction::Run) => reload(app),
        None => {}
    }
    pane(ui, app, fonts, pane_h);
    status_row(ui, app);
    for note in notes {
        app.info(note);
    }
}

/// The script's text alone, `height` tall, for the World's Events pane: the
/// same text, cursor and undo as this window's.
pub(in crate::ui) fn text(ui: &Ui, app: &mut App, fonts: &Fonts, height: f32) {
    sync_tags(app);
    let mut said = (Vec::new(), None);
    crate::theme::code_pane(ui, "##rules-body", height, || said = editor(ui, &mut app.rules, fonts));
    match said.1 {
        Some(rules_edit::LensAction::Check) => {
            app.rules.pane = Pane::Check;
            app.dispatch(Action::FocusDoc(crate::app::Doc::Rules));
        }
        Some(rules_edit::LensAction::Run) => reload(app),
        None => {}
    }
    for note in said.0 {
        app.info(note);
    }
}

/// The tag paths a string completes with: the open map's weapons, objects,
/// sounds and music with the stock list, else the stock list alone. Rebuilt when
/// the map's tag list changes.
fn sync_tags(app: &mut App) {
    let entries = if app.session.is_open() { app.tags.tags() } else { &[] };
    let key = entries.len() as u64 ^ entries.first().map_or(0, |e| e.name.len() as u64) << 32;
    if app.rules.tags.as_ref().is_some_and(|(k, _)| *k == key) {
        return;
    }
    let mut catalog = ::rules::ide::TagCatalog::stock();
    for e in entries {
        let group = tags::defs::fourcc_text(e.group);
        let path = e.name.replace('\\', "/");
        match group.as_str() {
            "weap" => catalog.weapons.push(path.clone()),
            "snd!" => {
                catalog.sounds.push(path);
                continue;
            }
            "lsnd" => {
                catalog.music.push(path);
                continue;
            }
            _ => {}
        }
        if OBJECT_GROUPS.contains(&group.as_str()) {
            catalog.objects.push((path, group));
        }
    }
    catalog.weapons.sort();
    catalog.weapons.dedup();
    catalog.objects.sort();
    catalog.objects.dedup_by(|a, b| a.0 == b.0);
    catalog.sounds.sort();
    catalog.sounds.dedup();
    catalog.music.sort();
    catalog.music.dedup();
    app.rules.tags = Some((key, std::sync::Arc::new(catalog)));
}

/// The tag groups of object definitions a `tag` place takes.
const OBJECT_GROUPS: &[&str] = &["weap", "vehi", "eqip", "scen", "bloc", "mach", "ctrl", "bipd", "crea", "proj", "ssce", "garb"];

/// The spike has a separate, disposable model. Only its last confirmed text is
/// painted here. The native script's file watcher never sees these edits.
#[cfg(all(target_os = "macos", feature = "rules-web"))]
fn spike(ui: &Ui, app: &mut App, fonts: &Fonts) {
    let save = {
        let _disabled = theme::off_if(ui, !app.rules_view.model_ready(), "The script model is not ready yet");
        crate::theme::ButtonKind::Primary.draw(ui, "Save")
    };
    if save {
        app.dispatch(crate::app::Action::SaveRules);
    }
    if ui.is_item_hovered() {
        ui.tooltip_text("Record the disposable model's version");
    }
    ui.same_line();
    ui.text_disabled("Disposable Rules script");
    let view = &mut app.rules_view;
    if let Some(error) = &view.error {
        crate::ui::message::line(ui, "game_script-1", &error, theme::ERROR);
        if crate::theme::ButtonKind::Ghost.draw(ui, "Retry editor") {
            view.retry_requested = true;
        }
    }
    ui.separator();
    let size = ui.content_region_avail();
    if size[0] < 1.0 || size[1] < 1.0 {
        return;
    }
    ui.dummy(size);
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    super::rules_slot::reserve(ui, min, max);
    frame(ui, min, max);
    if view.painter_valid {
        let _font = ui.push_font(fonts.code);
        let _clip = ui.push_clip_rect(min, max, true);
        let line_height = view.line_height.max(1.0);
        let origin = [
            min[0] + view.content_left - view.scroll_left as f32,
            min[1] + view.first_line_top,
        ];
        // Only submit the visible lines. Scroll and line height are in CSS
        // pixels, which map to the host's logical points at page zoom 1.
        let first = view.first_line.saturating_sub(1) as usize;
        let count = (size[1] / line_height).ceil() as usize + 2;
        let mut lines = view.text.split('\n').skip(first);
        for n in 0..count {
            let Some(line) = lines.next() else { break };
            paint(ui, line, &[], [origin[0], origin[1] + n as f32 * line_height], line_height);
        }
    }
}

/// The controls in groups: the file (New, Open; Save is the page head's), the text (Symbols,
/// Back, Format, Rename), where it goes (Export, Open in) and the game (the
/// reload mode, Reload in game, Reload on save). The toolbar keeps to one line: a window too narrow for every verb
/// beside the game group puts Format, Rename, Export and Open in under
/// **More**, and only a window too narrow even then puts the game group on
/// the next line.
fn toolbar(ui: &Ui, app: &mut App, fonts: &Fonts, dialogs: bool) {
    const MODES: [ReloadMode; 3] = [ReloadMode::Auto, ReloadMode::InPlace, ReloadMode::Restart];
    let labels = MODES.map(mode_label);
    let go = format!("{} Reload in game", icon::PLAY);
    let spacing = ui.clone_style().item_spacing()[0];
    let modes_w: f32 = labels.iter().map(|l| controls::button_width(ui, l)).sum::<f32>();
    let group = modes_w + controls::button_width(ui, &go) + controls::switch_width(ui, "Reload on save") + 2.0 * spacing;
    // What each verb takes, its menu chevron with it.
    let verb = |label: &str, chevron: bool| theme::action_width(ui, label, theme::ButtonKind::Ghost) + spacing + if chevron { 16.0 } else { 0.0 };
    let rule = controls::strip_rule_width() + spacing;
    let common = verb(&format!("{} New\u{2026}", icon::PLUS), false)
        + verb(&format!("{} Open\u{2026}", icon::FOLDER_OPEN), false)
        + rule
        + verb("Symbols\u{2026}", false)
        + if app.rules.can_jump_back() { verb("Back", false) } else { 0.0 };
    let every = verb("Format", false) + verb("Rename", false) + rule + verb("Export", true) + verb("Open in", true);
    let narrow = common + every + group + rule > ui.content_region_avail()[0];
    new_picker(ui, app, fonts);
    ui.same_line();
    if controls::picker(ui, &format!("{} Open", icon::FOLDER_OPEN), "rules-open")
        && let Some(path) = open_dialog(dialogs)
    {
        open(app, &path);
    }
    ui.set_item_tooltip("Open a .rules file");
    // Save is the page head's: a built-in or example script, untouched or
    // not, is no file of the user's, and its Save writes a copy.

    controls::strip_rule(ui);
    symbols_picker(ui, app);
    if app.rules.can_jump_back() {
        ui.same_line();
        if controls::ghost(ui, "Back", "rules-back") {
            app.rules.jump_back();
        }
        ui.set_item_tooltip("Return to where the last jump left");
    }
    if narrow {
        ui.same_line();
        more_menu(ui, app, dialogs);
    } else {
        ui.same_line();
        if controls::ghost(ui, "Format", "rules-format") {
            format_script(app);
        }
        ui.set_item_tooltip("Lay the script out the standard way (Shift+Alt+F)");
        ui.same_line();
        if controls::ghost(ui, "Rename", "rules-rename") {
            rename_at_cursor(app);
        }
        ui.set_item_tooltip("Rename the name at the cursor and every use of it (F2)");

        controls::strip_rule(ui);
        export_menu(ui, app, dialogs);
        ui.same_line();
        open_in_menu(ui, app);
    }

    // The game group, right-aligned when it fits.
    ui.same_line();
    let x = ui.cursor_pos()[0];
    let right = x + ui.content_region_avail()[0];
    if right - group > x + controls::strip_rule_width() {
        ui.set_cursor_pos([right - group, ui.cursor_pos()[1]]);
    } else {
        ui.new_line();
    }
    let at = MODES.iter().position(|m| *m == app.rules.mode).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &labels, "rules-mode", at) {
        app.rules.mode = MODES[i];
    }
    ui.set_item_tooltip("Auto: in place when it can, else restart. In place: never restart. Restart: always");
    ui.same_line();
    let off = match &app.rules.analysis.check {
        Some(c) if !c.ok => Some("The script does not build: see Problems and Check"),
        _ => None,
    };
    if controls::primary_action_off(ui, &go, "rules-reload", off) {
        reload(app);
    }
    if off.is_none() {
        ui.set_item_tooltip("Compile the script and reload it into ick's game");
    }
    ui.same_line();
    controls::toggle(ui, "Reload on save", "rules-reload-on-save", &mut app.rules.reload_on_save);
    ui.set_item_tooltip("Each save also reloads the script into the game");

    // The shortcuts, while the text has the keyboard (the menu's own
    // Cmd+S stands down then).
    let io = ui.io();
    let cmd = io.key_ctrl() || io.key_super();
    if app.rules.typing && ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) && cmd {
        if ui.is_key_pressed(Key::S) && !io.key_shift() {
            app.dispatch(crate::app::Action::SaveRules);
        }
    }
    if ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) && ui.is_key_pressed(Key::F8) {
        step_problem(app, io.key_shift());
    }
}

fn format_script(app: &mut App) {
    if let Err(why) = app.rules.format() {
        app.error(why);
    }
}

fn rename_at_cursor(app: &mut App) {
    if let Err(why) = app.rules.start_rename() {
        app.info(why);
    }
}

/// The verbs a narrow toolbar has no room for.
fn more_menu(ui: &Ui, app: &mut App, dialogs: bool) {
    let Some(_list) = controls::menu(ui, "More", "rules-more", "Format, rename, export and outside editors") else {
        return;
    };
    if ui.selectable("Format") {
        format_script(app);
    }
    if ui.selectable("Rename") {
        rename_at_cursor(app);
    }
    ui.separator();
    export_items(ui, app, dialogs);
    ui.separator();
    open_in_items(ui, app);
}

/// The cursor on the next (or previous) problem, with the pane showing it.
fn step_problem(app: &mut App, back: bool) {
    let r = &mut app.rules;
    let rows = rules_edit::problems(&r.text, &r.analysis.diagnostics);
    if let Some(at) = outline::next_problem(&rows, r.cursor, back) {
        r.pane = Pane::Problems;
        r.jump(at);
    }
}

/// The symbol list's state: the search and the row picked.
#[derive(Default)]
struct SymbolPick {
    query: String,
    picked: usize,
    focus: bool,
}

thread_local! {
    static SYMBOL_PICK: std::cell::RefCell<SymbolPick> = std::cell::RefCell::new(SymbolPick::default());
}

const SYMBOLS: &str = "##rules-symbols";

/// **Symbols**: a search over everything the script declares; Up, Down and
/// Enter or a click jump there.
fn symbols_picker(ui: &Ui, app: &mut App) {
    let pressed = controls::picker(ui, "Symbols", "rules-symbols");
    ui.set_item_tooltip("Find a name the script declares and go to it (Cmd+Shift+O)");
    let io = ui.io();
    let shortcut = (io.key_ctrl() || io.key_super())
        && io.key_shift()
        && ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS)
        && ui.is_key_pressed(Key::O);
    if pressed || shortcut {
        SYMBOL_PICK.with_borrow_mut(|p| {
            *p = SymbolPick { focus: true, ..SymbolPick::default() };
        });
        crate::ui::controls::open_popup_below(ui, SYMBOLS);
    }
    let Some(_popup) = crate::ui::controls::begin_popup_below(ui, SYMBOLS) else {
        return;
    };
    let items = &app.rules.analysis.outline;
    let width = 420.0f32.min(ui.main_viewport().work_size()[0] * 0.8);
    let mut go = None;
    SYMBOL_PICK.with_borrow_mut(|st| {
        if std::mem::take(&mut st.focus) {
            ui.set_keyboard_focus_here();
        }
        ui.set_next_item_width(width);
        let typed = ui
            .input_text("##rules-symbols-search", &mut st.query)
            .hint(format!("{} Search symbols", icon::SEARCH))
            .build();
        let shown = outline::matching(items, &st.query);
        if typed {
            st.picked = outline::best(items, &st.query).unwrap_or(0);
        }
        let mut moved = typed;
        let at = shown.iter().position(|&i| i == st.picked).unwrap_or(0);
        if ui.is_key_pressed(Key::DownArrow) {
            st.picked = shown.get(at + 1).or(shown.last()).copied().unwrap_or(0);
            moved = true;
        }
        if ui.is_key_pressed(Key::UpArrow) {
            st.picked = shown.get(at.saturating_sub(1)).copied().unwrap_or(0);
            moved = true;
        }
        if shown.is_empty() {
            ui.text_disabled("Nothing matches.");
            return;
        }
        let row = ui.text_line_height_with_spacing();
        theme::bounded_list(ui, "##rules-symbols-list", width, row, shown.len(), 16, || {
            for &i in &shown {
                let s = &items[i];
                let indent = "    ".repeat(s.depth);
                if controls::option_row(ui, format!("{indent}{}##symbol{i}", s.name), i == st.picked) {
                    go = Some(s.at);
                }
                if moved && i == st.picked {
                    ui.set_scroll_here_y(0.5);
                }
                if !s.detail.is_empty() {
                    ui.same_line();
                    ui.text_disabled(&s.detail);
                }
            }
        });
        if ui.is_key_pressed(Key::Enter) && shown.contains(&st.picked) {
            go = Some(items[st.picked].at);
        }
    });
    if let Some(at) = go {
        app.rules.jump(at);
        ui.close_current_popup();
    }
}

/// The New picker's state: the search and the row picked.
#[derive(Default)]
struct NewPick {
    query: String,
    /// The picked row's label; `None` is the blank script.
    pick: Option<String>,
    focus: bool,
}

thread_local! {
    static NEW_PICK: std::cell::RefCell<NewPick> = std::cell::RefCell::new(NewPick::default());
}

const NEW_TITLE: &str = "New game type script###rules-new-dialog";

/// New…: a dialog, not a list: a search over the blank script, the
/// built-in game types and the examples, grouped, with the picked one's
/// source beside it.
fn new_picker(ui: &Ui, app: &mut App, fonts: &Fonts) {
    if controls::picker(ui, &format!("{} New", icon::PLUS), "rules-new") {
        NEW_PICK.with_borrow_mut(|p| {
            p.query.clear();
            p.focus = true;
        });
        ui.open_popup(NEW_TITLE);
    }
    ui.set_item_tooltip("Start a script: blank, or from a built-in game type or an example");
    let size = ui.main_viewport().work_size();
    let dialog = [760.0f32.min(size[0] * 0.9), 520.0f32.min(size[1] * 0.85)];
    controls::next_popup_size(dialog, dialog);
    let mut open = true;
    let Some(_modal) = theme::dialog_surface(ui, NEW_TITLE, Some(&mut open), WindowFlags::NO_SAVED_SETTINGS) else {
        return;
    };
    let mut starters = rules_edit::starters();
    let mut seen = std::collections::HashSet::new();
    starters.retain(|(_, src)| seen.insert(*src));
    starters.sort_by_cached_key(|(label, _)| (label.ends_with("(example)"), label.to_lowercase()));
    let mut create: Option<Option<String>> = None;
    NEW_PICK.with_borrow_mut(|st| {
        ui.set_next_item_width(-1.0);
        if std::mem::take(&mut st.focus) {
            ui.set_keyboard_focus_here();
        }
        ui.input_text("##rules-new-search", &mut st.query).hint(format!("{} Search rules and examples", icon::SEARCH)).build();
        let q = st.query.trim().to_lowercase();
        let shown: Vec<&(String, &str)> = starters.iter().filter(|(l, _)| q.is_empty() || l.to_lowercase().contains(&q)).collect();
        if !q.is_empty() && st.pick.as_ref().is_none_or(|p| !shown.iter().any(|(l, _)| l == p)) {
            st.pick = shown.first().map(|(l, _)| l.clone());
        }
        let footer = ui.frame_height_with_spacing() + ui.clone_style().item_spacing()[1];
        let height = (ui.content_region_avail()[1] - footer).max(120.0);
        theme::fixed_pane(ui, "##rules-new-list", [260.0, height], || {
            if q.is_empty() || "blank script".contains(&q) {
                if controls::option_row(ui, "Blank script", st.pick.is_none()) {
                    st.pick = None;
                }
                if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
                    create = Some(None);
                }
            }
            let mut heading = "";
            for (label, _) in &shown {
                let (name, kind) = starter_parts(label);
                let group = if kind == "example" { "Examples" } else { "Built-in rules" };
                if group != heading {
                    theme::section(ui, group);
                    heading = group;
                }
                let on = st.pick.as_deref() == Some(label.as_str());
                if controls::option_row(ui, format!("{name}##new-{label}"), on) {
                    st.pick = Some(label.clone());
                }
                if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
                    create = Some(Some(label.clone()));
                }
            }
            if shown.is_empty() && !q.is_empty() {
                ui.text_disabled("Nothing matches.");
            }
        });
        ui.same_line();
        theme::fixed_pane(ui, "##rules-new-source", [0.0, height], || {
            let (name, kind, src) = match &st.pick {
                None => ("Blank script", "A slayer type with one option", rules_edit::BLANK),
                Some(l) => {
                    let (name, kind) = starter_parts(l);
                    let src = starters.iter().find(|(x, _)| x == l).map_or("", |(_, s)| *s);
                    (name, if kind == "example" { "Example" } else { "Built-in game type" }, src)
                }
            };
            {
                let _bold = ui.push_font(fonts.bold);
                ui.text(name);
            }
            ui.text_disabled(kind);
            ui.separator();
            let _code = ui.push_font(fonts.code);
            let preview: String = src.lines().take(80).collect::<Vec<_>>().join("\n");
            ui.text_colored(theme::DIM, preview);
        });
        if ui.is_key_pressed(Key::Enter) && !ui.is_any_item_active() {
            create = Some(st.pick.clone());
        }
    });
    if controls::ghost(ui, "Cancel", "rules-new-cancel") || ui.is_key_pressed(Key::Escape) {
        ui.close_current_popup();
    }
    ui.same_line();
    if controls::primary_action_off(ui, "Create", "rules-new-create", None) {
        create = Some(NEW_PICK.with_borrow(|p| p.pick.clone()));
    }
    // The editor's one dirty check: a changed script waits on Save,
    // Discard or Cancel ([`replace_dialog`]).
    if let Some(pick) = create {
        let next = pick.map_or(Replacement::Blank, Replacement::Starter);
        if let Err(why) = app.rules_replace(next) {
            app.error(why);
        }
        ui.close_current_popup();
    }
}

/// A starter's label as its name and kind: `Slayer (built in)` is
/// `("Slayer", "built in")`.
fn starter_parts(label: &str) -> (&str, &str) {
    match label.rsplit_once(" (") {
        Some((name, kind)) => (name, kind.trim_end_matches(')')),
        None => (label, ""),
    }
}

/// Export: the script as a `.rules` file, or its own variant as a
/// `.h2variant`.
fn export_menu(ui: &Ui, app: &mut App, dialogs: bool) {
    let Some(_list) = controls::menu(ui, "Export", "rules-export", "Write the script or its game variant to a file") else {
        return;
    };
    export_items(ui, app, dialogs);
}

fn export_items(ui: &Ui, app: &mut App, dialogs: bool) {
    if ui.selectable("Script file\u{2026}")
        && let Some(path) = save_dialog(dialogs, &app.rules)
    {
        match std::fs::write(&path, &app.rules.text) {
            Ok(()) => app.info(format!("Exported {}", path.display())),
            Err(why) => app.error(format!("{}: {why}", path.display())),
        }
    }
    let variant_off = app.rules.analysis.check.as_ref().is_some_and(|c| !c.ok);
    if ui.selectable_config("Game variant\u{2026}").disabled(variant_off).build() {
        save_game_variant(app, dialogs);
    }
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.set_item_tooltip(if variant_off {
            "The script does not build"
        } else {
            "The script's own variant as a .h2variant file, every option at its default"
        });
    }
}

/// Open in: VS Code, Zed or the system's editor, each at the cursor's
/// line; their saves come back here.
fn open_in_menu(ui: &Ui, app: &mut App) {
    let Some(_list) = controls::menu(ui, "Open in", "rules-open-in", "Edit the script in an outside editor") else {
        return;
    };
    open_in_items(ui, app);
}

fn open_in_items(ui: &Ui, app: &mut App) {
    if ui.selectable("VS Code") {
        open_in_editor(app, Some("code"));
    }
    if ui.selectable("Zed") {
        open_in_editor(app, Some("zed"));
    }
    if ui.selectable("Default editor") {
        open_in_editor(app, None);
    }
    if app.rules.watch.is_some() {
        ui.separator();
        theme::checkbox(ui, "Write edits here to the file", &mut app.rules.sync_to_file);
    }
    ui.separator();
    {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + 300.0);
        ui.text_disabled(
            "Each save there comes back here, and into the game while Reload on save is on. \
             For checks and completion there, run h2 rules editors install.",
        );
    }
}

/// The question when the file changed on disk while the buffer has
/// unsaved edits: keep mine, or take the file's.
fn conflict_row(ui: &Ui, app: &mut App) {
    if app.rules.conflict.is_none() {
        return;
    }
    ui.text_colored(theme::WARN, "The file changed on disk, and this script has unsaved changes.");
    ui.same_line();
    if crate::theme::ButtonKind::Secondary.draw(ui, "Keep mine##rules-keep") {
        app.rules.keep_mine();
    }
    ui.same_line();
    if crate::theme::ButtonKind::Danger.draw(ui, "Take the file's##rules-take") && app.rules.take_conflict() {
        app.rules_took_from_disk();
    }
}

/// Saves the script to a file (its own, or a new one under the data
/// root) and opens it in `only` (`code`, `zed`) or any editor at the
/// cursor's line; [`poll`] watches the file.
fn open_in_editor(app: &mut App, only: Option<&'static str>) {
    let root = app.data_root();
    match app.rules.external_launches(&root, only, None) {
        Ok((_, _, launches)) if launches.is_empty() => app.error(rules_edit::no_editor(only)),
        Ok((path, _, launches)) => {
            app.rules.launched = Some(rules_edit::launch(launches));
            let extension = match only {
                Some(e) => rules_edit::extension_installed_here(e),
                None => ["code", "zed"].into_iter().any(rules_edit::extension_installed_here),
            };
            if extension {
                app.info(format!("Opening {}", path.display()));
            } else {
                app.info(format!(
                    "Opening {}. For checks, completion and the ick commands there, run h2 rules editors install",
                    path.display()
                ));
            }
        }
        Err(why) => app.error(format!("Not opened in an editor: {why}")),
    }
}

/// Once a frame, drawn or not: the outside editors and the files they
/// edit (`App::poll_external`; docs/apps/studio/guide/editor-guide.md, "Scripts in
/// VS Code and Zed").
pub fn poll(app: &mut App) {
    app.poll_external(Instant::now());
}

/// The rename field (F2), over the text while it is open.
fn rename_row(ui: &Ui, app: &mut App) {
    let typing = app.rules.typing;
    let Some(ren) = &mut app.rules.renaming else {
        return;
    };
    ui.text(format!("Rename {} to", ren.old));
    ui.same_line();
    ui.set_next_item_width(220.0);
    if std::mem::take(&mut ren.focus) {
        ui.set_keyboard_focus_here();
    }
    let entered = ui
        .input_text("##rules-rename", &mut ren.name)
        .enter_returns_true(true)
        .build();
    ui.same_line();
    let cancel = crate::theme::ButtonKind::Ghost.draw(ui, "Cancel##rules-rename-cancel") || (!typing && ui.is_key_pressed(Key::Escape));
    ui.same_line();
    let go = crate::theme::ButtonKind::Primary.draw(ui, "Rename##rules-rename-go");
    if cancel {
        app.rules.renaming = None;
        app.rules.want_cursor = Some(app.rules.cursor);
    } else if (entered || go)
        && let Err(why) = app.rules.finish_rename()
    {
        app.error(format!("Not renamed: {why}"));
    }
}

fn mode_label(m: ReloadMode) -> &'static str {
    match m {
        ReloadMode::Auto => "Auto",
        ReloadMode::InPlace => "In place",
        ReloadMode::Restart => "Restart",
    }
}

/// Open: through the editor's one dirty check, keeping the script until
/// the file reads.
fn open(app: &mut App, path: &std::path::Path) {
    match app.rules_replace(Replacement::Path(path.to_path_buf())) {
        Ok(false) => {}
        Ok(true) => app.info(format!("Opened {}", path.display())),
        Err(why) => app.error(why),
    }
}

/// Writes the script's own variant to a `.h2variant` file the user picks.
fn save_game_variant(app: &mut App, dialogs: bool) {
    let (name, _) = match rules_edit::game_variant_file(&app.rules.text) {
        Ok(f) => f,
        Err(why) => return app.error(format!("Not saved as a game variant: {why}")),
    };
    if !dialogs {
        return;
    }
    let Some(path) = crate::ui::file_dialog::FileDialog::new()
        .set_title("Save the script as a game variant")
        .add_filter("Game variant", &[variants::portable::EXTENSION])
        .set_file_name(name)
        .save_file()
    else {
        return;
    };
    match app.rules.save_game_variant(&path) {
        Ok(path) => app.info(format!("Saved {}", path.display())),
        Err(why) => app.error(why),
    }
}

/// Compiles the script and queues its reload into Studio's own game.
fn reload(app: &mut App) {
    if let Err(why) = app.rules.queue_reload() {
        app.error(format!("Script not reloaded: {why}"));
    }
}

fn open_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Open a game type script")
        .add_filter("Game type script", &[rules_edit::EXTENSION])
        .pick_file()
}

fn save_dialog(dialogs: bool, r: &RulesEditor) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    let name = rules_edit::script_file_name(&r.title);
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Export the game type script")
        .add_filter("Game type script", &[rules_edit::EXTENSION])
        .set_file_name(name)
        .save_file()
}


/// The text widget, what is drawn under it, its shortcuts, its hover and
/// the list at the caret. Returns notes for the status line (no quick
/// fix here, no declaration found) and the lens link clicked.
fn editor(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts) -> (Vec<String>, Option<rules_edit::LensAction>) {
    let mut notes = Vec::new();
    // The text, its measures and the hit tests are in the code font; the
    // popups (the list, the hover) are drawn after it is popped.
    let code_font = ui.push_font_with_size(Some(fonts.code), theme::EDITOR_CODE_SIZE);
    let lh = ui.text_line_height();
    let pad = ui.clone_style().frame_padding();
    let lines = r.text.split('\n').count().max(1);
    // The widest line, with its note after it (last frame's analysis: the
    // width is wanted before the text is read again).
    let widest = {
        let rows: Vec<&str> = r.text.split('\n').collect();
        let noted = rules_edit::line_notes(&r.analysis.hints, &r.analysis.lenses)
            .iter()
            .filter_map(|n| Some(ui.calc_text_size(rows.get(n.line)?)[0] + note_width(ui, n)))
            .fold(0.0f32, f32::max);
        rows.iter().map(|l| ui.calc_text_size(l)[0]).fold(noted, f32::max)
    };
    let gutter = gutter_width(ui, lines, pad[0]);
    let width = code_width(ui, gutter, widest, pad[0]);
    // At least the panel's height, and one line more than the text, so the
    // widget never scrolls itself: the panel scrolls, and the colouring
    // stays where the glyphs are.
    let height = ((lines + 1) as f32 * lh + 2.0 * pad[1]).max(ui.content_region_avail()[1] - 1.0);

    // Shortcuts that act before the widget sees the keys.
    let io = ui.io();
    let cmd = io.key_ctrl() || io.key_super();
    let mut swallow = None;
    let mut hold = None;
    let escape = r.typing && ui.is_key_pressed(Key::Escape);
    let keep = escape.then(|| r.text.clone());
    let menu_was_open = r.menu.is_some();
    if r.typing {
        if io.key_ctrl() && ui.is_key_pressed(Key::Space) {
            swallow = Some(' ');
            if r.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Completions) {
                r.menu = None;
            } else {
                r.open_completions(true);
                if r.menu.is_none() {
                    notes.push("Nothing to complete here.".to_string());
                }
            }
        }
        if cmd && ui.is_key_pressed(Key::Period) {
            swallow = Some('.');
            if let Err(why) = r.open_fixes() {
                notes.push(why);
            }
        }
        if r.menu.is_some() {
            if ui.is_key_pressed(Key::UpArrow) {
                r.menu_move(-1);
                hold = Some(r.cursor);
            }
            if ui.is_key_pressed(Key::DownArrow) {
                r.menu_move(1);
                hold = Some(r.cursor);
            }
        }
        if ui.is_key_pressed(Key::F2)
            && let Err(why) = r.start_rename()
        {
            notes.push(why);
        }
        if ui.is_key_pressed(Key::F12)
            && let Err(why) = r.go_to_definition(r.cursor)
        {
            notes.push(why);
        }
        if io.key_shift()
            && io.key_alt()
            && ui.is_key_pressed(Key::F)
            && let Err(why) = r.format()
        {
            notes.push(why);
        }
    }

    // A cursor put somewhere from outside the text (a problem, a symbol, a
    // definition) is brought into view.
    let reveal = std::mem::take(&mut r.reveal) || r.want_cursor.is_some();
    let pending = r.want_cursor.is_some() || r.edit.is_some();
    if pending && !r.typing && r.renaming.is_none() {
        ui.set_keyboard_focus_here();
    }
    let before_text = r.text.clone();
    let before_cursor = r.cursor;
    let accept = if r.typing { r.menu_edit() } else { None };
    let mut accepted = false;
    let mut typed = None;
    {
        let _text = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
        let _frame = ui.push_style_color(StyleColor::FrameBg, theme::HIDDEN_TEXT);
        let _frame_hovered = ui.push_style_color(StyleColor::FrameBgHovered, theme::HIDDEN_TEXT);
        let _frame_active = ui.push_style_color(StyleColor::FrameBgActive, theme::HIDDEN_TEXT);
        let _caret = ui.push_style_color(StyleColor::InputTextCursor, theme::TEXT);
        let caret = Caret {
            want: &mut r.want_cursor,
            edit: &mut r.edit,
            cursor: &mut r.cursor,
            accept,
            accepted: &mut accepted,
            hold,
            swallow,
            typed: &mut typed,
        };
        let [x, y] = ui.cursor_pos();
        ui.set_cursor_pos([x + gutter, y]);
        ui.input_text_multiline("##rules-text", &mut r.text, [width, height])
            .flags(InputTextMultilineFlags::ALLOW_TAB_INPUT | InputTextMultilineFlags::NO_HORIZONTAL_SCROLL)
            .callback(InputTextCallback::ALWAYS | InputTextCallback::CHAR_FILTER, caret)
            .build();
    }
    r.typing = ui.is_item_active();
    let hovered = ui.is_item_hovered();
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    r.drawn = Some([min[0], min[1], max[0] - min[0], max[1] - min[1]]);
    let origin = [min[0] + pad[0], min[1] + pad[1]];
    r.cursor = r.cursor.min(r.text.len());

    // Escape closes the list, or leaves the text; it never throws the
    // typing away (Dear ImGui's Escape reverts a text widget).
    if let Some(kept) = keep {
        if r.text != kept {
            r.text = kept;
        }
        r.cursor = r.cursor.min(r.text.len());
        if menu_was_open {
            r.menu = None;
            r.want_cursor = Some(r.cursor);
        }
    } else if accepted {
        r.menu = None;
    } else if r.text != before_text || r.cursor != before_cursor || typed.is_some() {
        r.after_typing(typed);
    }

    r.refresh();
    frame(ui, [min[0] - gutter, min[1]], max);
    current_line(ui, &r.text, r.cursor, [min[0] - gutter, origin[1]], max[0], lh);
    let marked: Vec<(usize, &str)> = r
        .analysis
        .diagnostics
        .iter()
        .map(|d| (d.range.start.line as usize, rules_edit::severity_name(d.severity)))
        .collect();
    line_numbers(ui, &r.text, r.cursor, &marked, [min[0] - gutter, origin[1]], gutter, pad[0], lh);
    let marks = if r.typing { r.marks().to_vec() } else { Vec::new() };
    highlight(ui, &r.text, &marks, origin, lh);
    let spans = rules_edit::spans(&r.text, &r.analysis.tokens);
    paint(ui, &r.text, &spans, origin, lh);
    let under_lines: Vec<(usize, usize, &str)> = r
        .analysis
        .diagnostics
        .iter()
        .map(|d| {
            let at = rules_edit::byte_at(&r.text, d.range.start);
            let end = rules_edit::byte_at(&r.text, d.range.end);
            (at, end, rules_edit::severity_name(d.severity))
        })
        .collect();
    underline(ui, &r.text, &under_lines, origin, lh);
    let notes_now = rules_edit::line_notes(&r.analysis.hints, &r.analysis.lenses);
    let lens = draw_notes(ui, &r.text, &notes_now, origin, lh, hovered);

    // Keep the cursor in view when it moves (the panel scrolls, not the
    // widget).
    if reveal || (r.typing && r.cursor != before_cursor) {
        follow_caret(ui, &r.text, r.cursor, origin, lh, reveal);
    }

    // Cmd+click goes to the declaration.
    if hovered && cmd && ui.is_mouse_clicked(MouseButton::Left) {
        let byte = byte_under(ui, &r.text, origin, lh, ui.io().mouse_pos());
        if let Err(why) = r.go_to_definition(byte) {
            notes.push(why);
        }
    }

    let caret = caret_point(ui, &r.text, r.cursor, origin, lh);
    let under = (hovered && !ui.is_mouse_down(MouseButton::Left))
        .then(|| byte_under(ui, &r.text, origin, lh, ui.io().mouse_pos()));
    drop(code_font);
    if r.menu.is_some() {
        // The list scrolls to its selection when it opens or the selection
        // moves; the wheel scrolls it otherwise.
        let follow = hold.is_some() || !menu_was_open;
        menu(ui, r, fonts, caret, follow);
    } else if let Some(byte) = under {
        hover(ui, r, fonts, byte);
    }
    (notes, lens)
}

/// The width of the line numbers' column: the last line's digits (two at
/// least), padded.
pub(super) fn gutter_width(ui: &Ui, lines: usize, pad: f32) -> f32 {
    let digits = lines.to_string().len().max(2);
    ui.calc_text_size("0")[0] * digits as f32 + 3.0 * pad + 4.0
}

/// How wide the text widget is in a body that scrolls sideways: the body,
/// or the widest line when that is wider.
pub(super) fn code_width(ui: &Ui, gutter: f32, widest: f32, pad: f32) -> f32 {
    let style = ui.clone_style();
    let body = ui.window_size()[0] - 2.0 * style.window_padding()[0] - style.scrollbar_size();
    (body - gutter).max(widest + 2.0 * pad + ui.calc_text_size("MMMM")[0])
}

/// Scrolls the body so the cursor shows, both ways. A jump (`reveal`)
/// lands a third of the way down.
pub(super) fn follow_caret(ui: &Ui, text: &str, cursor: usize, origin: [f32; 2], lh: f32, reveal: bool) {
    let [x, below] = caret_point(ui, text, cursor, origin, lh);
    let y = below - lh - 2.0;
    let [left, top] = ui.window_pos();
    let [w, h] = ui.window_size();
    let (bottom, right) = (top + h, left + w);
    if reveal && (y < top || y + lh > bottom) {
        ui.set_scroll_y((ui.scroll_y() + (y - top) - (bottom - top) / 3.0).max(0.0));
    } else if y < top {
        ui.set_scroll_y(ui.scroll_y() - (top - y) - lh);
    } else if y + lh > bottom {
        ui.set_scroll_y(ui.scroll_y() + (y + lh - bottom) + lh);
    }
    let margin = ui.calc_text_size("MMMM")[0];
    if x > right - margin {
        ui.set_scroll_x(ui.scroll_x() + x - (right - margin));
    } else if x < left + margin && ui.scroll_x() > 0.0 {
        ui.set_scroll_x((ui.scroll_x() - (left + margin - x)).max(0.0));
    }
}

/// A faint band across the cursor's line.
pub(super) fn current_line(ui: &Ui, text: &str, cursor: usize, left: [f32; 2], right: f32, lh: f32) {
    let line = rules_edit::position_at(text, cursor).line as f32;
    let y = left[1] + line * lh;
    ui.get_window_draw_list()
        .add_rect([left[0], y], [right, y + lh], theme::SCRIPT_LINE)
        .filled(true)
        .build();
}

/// The line numbers, right-aligned in the column left of the text, the
/// cursor's line brighter and a dot in its severity's colour beside a
/// line with a problem (`marked`: the 0-based line and the severity).
/// Only the lines in view are drawn.
#[allow(clippy::too_many_arguments)]
pub(super) fn line_numbers(
    ui: &Ui,
    source: &str,
    cursor: usize,
    marked: &[(usize, &str)],
    left: [f32; 2],
    gutter: f32,
    pad: f32,
    lh: f32,
) {
    let lines = source.split('\n').count().max(1);
    let list = ui.get_window_draw_list();
    let edge = left[0] + gutter - pad;
    list.add_line([left[0] + gutter - 1.0, left[1] - pad], [left[0] + gutter - 1.0, left[1] + lines as f32 * lh + pad], theme::RULE)
        .build();
    let top = ui.window_pos()[1];
    let bottom = top + ui.window_size()[1];
    let first = ((top - left[1]) / lh).floor().max(0.0) as usize;
    let last = (((bottom - left[1]) / lh).ceil().max(0.0) as usize).min(lines);
    let current = rules_edit::position_at(source, cursor).line as usize;
    let mut worst: Vec<Option<&str>> = vec![None; lines];
    for &(l, s) in marked {
        if let Some(w) = worst.get_mut(l)
            && (w.is_none() || s == "error")
        {
            *w = Some(s);
        }
    }
    for n in first..last {
        let text = (n + 1).to_string();
        let y = left[1] + n as f32 * lh;
        let x = edge - ui.calc_text_size(&text)[0];
        let colour = if n == current { theme::TEXT } else { theme::FAINT };
        list.add_text([x, y], colour, &text);
        if let Some(s) = worst[n] {
            list.add_circle([left[0] + pad, y + lh * 0.5], 2.5, theme::severity_colour(s))
                .filled(true)
                .build();
        }
    }
}

/// The text area's frame, under the widget.
pub(super) fn frame(ui: &Ui, min: [f32; 2], max: [f32; 2]) {
    let rounding = ui.clone_style().frame_rounding();
    ui.get_window_draw_list()
        .add_rect(min, max, theme::SCRIPT_FRAME)
        .rounding(rounding)
        .filled(true)
        .build();
}

/// A soft box behind each use of the name at the cursor.
fn highlight(ui: &Ui, text: &str, marks: &[Mark], origin: [f32; 2], lh: f32) {
    if marks.len() < 2 {
        return;
    }
    let list = ui.get_window_draw_list();
    let lines: Vec<&str> = text.split('\n').collect();
    for m in marks {
        let Some(line) = lines.get(m.line) else {
            continue;
        };
        if m.end > line.len() || !line.is_char_boundary(m.start) || !line.is_char_boundary(m.end) {
            continue;
        }
        let x0 = origin[0] + ui.calc_text_size(&line[..m.start])[0];
        let x1 = origin[0] + ui.calc_text_size(&line[..m.end])[0];
        let y = origin[1] + m.line as f32 * lh;
        list.add_rect([x0, y], [x1, y + lh], theme::SCRIPT_MARK)
            .filled(true)
            .build();
    }
}

/// Draws the text again in the token colours: each line's runs between
/// tokens in plain text, each token in its kind's colour.
pub(super) fn paint(ui: &Ui, text: &str, spans: &[Span], origin: [f32; 2], lh: f32) {
    let list = ui.get_window_draw_list();
    if spans.is_empty() {
        for (row, line) in text.split('\n').enumerate() {
            list.add_text([origin[0], origin[1] + row as f32 * lh], theme::TEXT, line);
        }
        return;
    }
    let mut by_line: Vec<Vec<&Span>> = vec![Vec::new(); text.split('\n').count()];
    for s in spans {
        if let Some(l) = by_line.get_mut(s.line) {
            l.push(s);
        }
    }
    for (n, line) in text.split('\n').enumerate() {
        let y = origin[1] + n as f32 * lh;
        let mut runs = by_line[n].clone();
        runs.sort_by_key(|s| s.start);
        let mut at = 0;
        let draw = |from: usize, to: usize, colour: [f32; 4]| {
            if from >= to || to > line.len() || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
                return;
            }
            let x = origin[0] + ui.calc_text_size(&line[..from])[0];
            list.add_text([x, y], colour, &line[from..to]);
        };
        for s in runs {
            if s.start < at {
                continue;
            }
            draw(at, s.start, theme::TEXT);
            draw(s.start, s.end, theme::token_colour(s.kind));
            at = s.end;
        }
        draw(at, line.len(), theme::TEXT);
    }
}

/// A line under each problem's bytes (start, end, severity), to the end
/// of the line it starts on.
pub(super) fn underline(ui: &Ui, text: &str, problems: &[(usize, usize, &str)], origin: [f32; 2], lh: f32) {
    let list = ui.get_window_draw_list();
    for &(at, end, severity) in problems {
        let at = boundary(text, at);
        let line = rules_edit::position_at(text, at).line as f32;
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let end = boundary(text, end.min(line_end)).max(at);
        let x0 = origin[0] + ui.calc_text_size(&text[start..at])[0];
        // An empty range still marks a character's width.
        let x1 = if end > at {
            origin[0] + ui.calc_text_size(&text[start..end])[0]
        } else {
            x0 + ui.calc_text_size("M")[0]
        };
        let y = origin[1] + (line + 1.0) * lh - 1.0;
        list.add_line([x0, y], [x1, y], theme::severity_colour(severity)).thickness(1.5).build();
    }
}

/// The room between a line's text and its note, and between a note's parts.
const NOTE_GAP: &str = "  ";
const LINK_GAP: &str = "  \u{b7}  ";

/// How wide a line's note is, its gap before it included.
fn note_width(ui: &Ui, note: &rules_edit::LineNote) -> f32 {
    let w = |s: &str| ui.calc_text_size(s)[0];
    let mut width = w(NOTE_GAP) + w(&note.text);
    for (i, (title, _)) in note.links.iter().enumerate() {
        if i > 0 || !note.text.is_empty() {
            width += w(LINK_GAP);
        }
        width += w(title);
    }
    width
}

/// Each line's note after its text (`rules_edit::line_notes`): the hints
/// and facts faint, then the lens links in the accent, brighter under the
/// pointer while the text widget (`hovered`) is. Only the lines in view are
/// drawn. The link clicked.
fn draw_notes(ui: &Ui, text: &str, notes: &[rules_edit::LineNote], origin: [f32; 2], lh: f32, hovered: bool) -> Option<rules_edit::LensAction> {
    let list = ui.get_window_draw_list();
    let rows: Vec<&str> = text.split('\n').collect();
    let top = ui.window_pos()[1];
    let bottom = top + ui.window_size()[1];
    let mouse = ui.io().mouse_pos();
    let over_window = hovered;
    let mut clicked = None;
    for note in notes {
        let Some(row) = rows.get(note.line) else { continue };
        let y = origin[1] + note.line as f32 * lh;
        if y + lh < top || y > bottom {
            continue;
        }
        let mut x = origin[0] + ui.calc_text_size(row)[0] + ui.calc_text_size(NOTE_GAP)[0];
        if !note.text.is_empty() {
            list.add_text([x, y], theme::FAINT, &note.text);
            x += ui.calc_text_size(&note.text)[0];
        }
        for (i, (title, action)) in note.links.iter().enumerate() {
            if i > 0 || !note.text.is_empty() {
                list.add_text([x, y], theme::FAINT, LINK_GAP);
                x += ui.calc_text_size(LINK_GAP)[0];
            }
            let w = ui.calc_text_size(title)[0];
            let over = over_window && mouse[0] >= x && mouse[0] < x + w && mouse[1] >= y && mouse[1] < y + lh;
            list.add_text([x, y], if over { theme::TEXT } else { theme::ACCENT }, title);
            if over {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::Hand));
                if ui.is_mouse_clicked(MouseButton::Left) {
                    clicked = Some(*action);
                }
            }
            x += w;
        }
    }
    clicked
}

/// The byte of the text under a screen point.
pub(super) fn byte_under(ui: &Ui, text: &str, origin: [f32; 2], lh: f32, at: [f32; 2]) -> usize {
    let line = ((at[1] - origin[1]) / lh).floor().max(0.0) as usize;
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let row = &text[start..end];
    let x = at[0] - origin[0];
    for (i, c) in row.char_indices() {
        if ui.calc_text_size(&row[..i + c.len_utf8()])[0] > x {
            return start + i;
        }
    }
    end
}

/// The screen point under the cursor's line, where the list opens.
pub(super) fn caret_point(ui: &Ui, text: &str, cursor: usize, origin: [f32; 2], lh: f32) -> [f32; 2] {
    let at = boundary(text, cursor);
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..at].matches('\n').count();
    let x = origin[0] + ui.calc_text_size(&text[line_start..at])[0];
    [x, origin[1] + (line as f32 + 1.0) * lh + 2.0]
}

/// The list at the caret: a window of its own that never takes the
/// keyboard from the text, kept in front. `rows` are labels and details,
/// `doc` the selected row's markdown. Returns the row clicked.
#[allow(clippy::too_many_arguments)]
pub(super) fn caret_menu(
    ui: &Ui,
    fonts: &Fonts,
    id: &str,
    at: [f32; 2],
    title: Option<&str>,
    rows: &[(&str, &str)],
    selected: usize,
    follow: bool,
    doc: &str,
) -> Option<usize> {
    let row = ui.text_line_height_with_spacing();
    let gap = ui.calc_text_size("MM")[0];
    let width = rows
        .iter()
        .map(|(label, detail)| ui.calc_text_size(label)[0] + gap + ui.calc_text_size(detail)[0])
        .fold(ui.calc_text_size("Nothing to complete")[0], f32::max)
        .min(ui.calc_text_size("M")[0] * 60.0)
        + gap;
    let doc = rules_edit::hover_blocks(doc);
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV
        | WindowFlags::ALWAYS_AUTO_RESIZE;
    let mut chosen = None;
    controls::anchored_window(ui, id, controls::Host::point(at), controls::Anchor::TopLeft, [0.0, 0.0], flags)
        .build(|| {
            // In front of the script's window, which a click on the text
            // brings forward.
            unsafe { sys::igBringWindowToDisplayFront(sys::igGetCurrentWindow()) };
            if let Some(title) = title {
                ui.text_disabled(title);
            }
            theme::bounded_list(ui, &format!("{id}-rows"), width, row, rows.len(), MENU_ROWS, || {
                for (i, (label, detail)) in rows.iter().enumerate() {
                    if ui
                        .selectable_config(format!("{label}##choice{i}"))
                        .selected(i == selected)
                        .build()
                    {
                        chosen = Some(i);
                    }
                    if follow && i == selected {
                        ui.set_scroll_here_y(0.5);
                    }
                    if !detail.is_empty() {
                        ui.same_line();
                        ui.text_disabled(detail);
                    }
                }
            });
            if let Some(first) = doc.iter().find(|b| !b.code).or(doc.first()) {
                ui.separator();
                doc_blocks(ui, fonts, std::slice::from_ref(first), width.max(popup_width(ui)));
            }
        });
    chosen
}

/// The rules editor's list: Up and Down move it, Enter or Tab takes the
/// row (`Caret`), a click takes one, Escape closes it.
fn menu(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, at: [f32; 2], follow: bool) {
    let Some(m) = &r.menu else {
        return;
    };
    let rows: Vec<(&str, &str)> = m.choices.iter().map(|c| (c.label.as_str(), c.detail.as_str())).collect();
    let title = match m.kind {
        MenuKind::Completions => None,
        MenuKind::Fixes => Some("Quick fixes"),
    };
    let doc = m.choices.get(m.selected).map_or("", |c| c.doc.as_str());
    if let Some(i) = caret_menu(ui, fonts, "##rules-menu", at, title, &rows, m.selected, follow, doc) {
        r.choose(i);
    }
}

/// The hover at a byte: the problems there, then what the language says
/// the token is.
fn hover(ui: &Ui, r: &mut RulesEditor, fonts: &Fonts, byte: usize) {
    let problems: Vec<(String, [f32; 4], bool)> = r
        .diagnostics_at(byte)
        .into_iter()
        .map(|d| {
            let severity = rules_edit::severity_name(d.severity);
            (format!("{severity}: {}", d.message), theme::severity_colour(severity), !d.fixes.is_empty())
        })
        .collect();
    let blocks = r.hover_cached(byte).map(rules_edit::hover_blocks).unwrap_or_default();
    if problems.is_empty() && blocks.is_empty() {
        return;
    }
    ui.tooltip(|| {
        let width = popup_width(ui);
        {
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
            for (text, colour, _) in &problems {
                ui.text_colored(*colour, text);
            }
            if problems.iter().any(|p| p.2) {
                ui.text_disabled("Cmd+. for quick fixes");
            }
        }
        if !problems.is_empty() && !blocks.is_empty() {
            ui.separator();
        }
        doc_blocks(ui, fonts, &blocks, width);
    });
}

/// The width a popup's text wraps at: [`POPUP_COLUMNS`] characters of
/// the current font, an average letter's width each.
pub(super) fn popup_width(ui: &Ui) -> f32 {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    ui.calc_text_size(LETTERS)[0] / LETTERS.len() as f32 * POPUP_COLUMNS
}

/// A hover's blocks, each wrapped at `width` from where it starts: code
/// in the monospace font and a function's colour, prose in the UI font.
/// The wrap is pushed here rather than through `Ui::text_wrapped`, which
/// wraps at the window's edge: in a tooltip that sizes itself to its
/// contents that edge is the text's own width, a word per line.
pub(super) fn doc_blocks(ui: &Ui, fonts: &Fonts, blocks: &[HoverBlock], width: f32) {
    for b in blocks {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        if b.code {
            let _font = ui.push_font(fonts.code);
            ui.text_colored(theme::token_colour(::rules::ide::TokenKind::Function), &b.text);
        } else {
            ui.text(&b.text);
        }
    }
}

/// The pane under the text: Problems, the Check report, and the
/// variant's Settings and Quick Options when the script names any.
fn pane(ui: &Ui, app: &mut App, fonts: &Fonts, height: f32) {
    let r = &mut app.rules;
    let count = r.analysis.diagnostics.len();
    let section = r.analysis.check.as_ref().and_then(rules_edit::script_section);
    let mut panes = vec![(Pane::Problems, if count == 0 { "Issues".to_string() } else { format!("Issues ({count})") }), (Pane::Check, "Check".to_string())];
    if section.is_some() {
        panes.push((Pane::Settings, "Settings".to_string()));
    }
    if !panes.iter().any(|(p, _)| *p == r.pane) {
        r.pane = Pane::Problems;
    }
    let labels: Vec<&str> = panes.iter().map(|(_, l)| l.as_str()).collect();
    let at = panes.iter().position(|(p, _)| *p == r.pane).unwrap_or(0);
    ui.dummy([0.0, 2.0]);
    if let Some(i) = controls::segmented(ui, &labels, "rules-pane", at) {
        r.pane = panes[i].0;
    }
    if clean_issues(r) {
        return;
    }
    let body = (height - ui.frame_height_with_spacing() - 2.0).max(ui.text_line_height_with_spacing() * 3.0);
    theme::fixed_pane(ui, "##rules-pane", [0.0, body], || match r.pane {
        Pane::Problems => problems(ui, r),
        Pane::Check => report(ui, fonts, r),
        Pane::Settings => settings(ui, section.as_ref()),
    });
}

/// Whether the pane shows Issues and there are none: it folds to its tabs,
/// and the status row's **No problems** says it once.
fn clean_issues(r: &RulesEditor) -> bool {
    r.pane == Pane::Problems && r.analysis.diagnostics.is_empty()
}

/// One row under everything: where the cursor is and in what, the problem
/// count (a press goes to the next), and the signature of the call around
/// the cursor while typing or the reload's outcome.
fn status_row(ui: &Ui, app: &mut App) {
    let r = &app.rules;
    let pos = r.cursor_position();
    let rule = || {
        ui.same_line();
        ui.text_colored(theme::RULE, "|");
        ui.same_line();
    };
    let (errors, warnings) = r.analysis.diagnostics.iter().fold((0, 0), |(e, w), d| match rules_edit::severity_name(d.severity) {
        "error" => (e + 1, w),
        _ => (e, w + 1),
    });
    controls::readout(ui, &format!("Ln {}, Col {}", pos.line + 1, pos.character + 1), None);
    rule();
    let mut step = false;
    match (errors, warnings) {
        (0, 0) => controls::readout(ui, &format!("{} No problems", icon::CHECK), Some(theme::OK)),
        (e, w) => {
            let (glyph, n, what, colour) = if e == 0 {
                (icon::ALERT_TRIANGLE, w, "warning", theme::WARN)
            } else {
                (icon::ALERT, e, "error", theme::ERROR)
            };
            let _c = ui.push_style_color(StyleColor::Text, colour);
            step = controls::ghost(ui, &format!("{glyph} {n} {what}{}", plural(n)), "rules-next-problem");
            ui.set_item_tooltip("Go to the next problem (F8, Shift+F8 back)");
        }
    }
    let path = outline::path(&r.analysis.outline, r.cursor);
    if !path.is_empty() {
        rule();
        controls::readout(ui, &path.join(" \u{203a} "), Some(theme::DIM));
    }
    if let Some(sig) = r.typing.then(|| r.signature()).flatten() {
        rule();
        controls::readout(ui, &sig, Some(theme::ACCENT));
    } else if let Some((tone, line)) = r.reload_line() {
        rule();
        controls::readout(ui, &line, Some(theme::reload_colour(tone)));
    }
    if step {
        step_problem(app, false);
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Every error and warning, errors first, one table row each: where it
/// is, what it says, and each fix the language offers as a button. A
/// click on the row puts the cursor on it.
fn problems(ui: &Ui, r: &mut RulesEditor) {
    let rows = rules_edit::problems(&r.text, &r.analysis.diagnostics);
    if rows.is_empty() {
        ui.dummy([0.0, 4.0]);
        ui.text_colored(theme::OK, format!("{} No problems.", icon::CHECK));
        return;
    }
    let mut fix = None;
    let mut go = None;
    // A narrow pane shows the fixes under the message, not beside it.
    let beside = ui.content_region_avail()[0] >= 520.0;
    let flags = dear_imgui_rs::TableFlags::ROW_BG | dear_imgui_rs::TableFlags::PAD_OUTER_X;
    if let Some(_t) = ui.begin_table_with_flags("##rules-problems", if beside { 3 } else { 2 }, flags) {
        use dear_imgui_rs::{TableColumnFlags, TableColumnWidth};
        ui.table_setup_column("Where", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(84.0)));
        ui.table_setup_column("Problem", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        if beside {
            ui.table_setup_column("Fix", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(220.0)));
        }
        for (i, p) in rows.iter().enumerate() {
            ui.table_next_row();
            ui.table_next_column();
            let colour = theme::severity_colour(p.severity);
            let glyph = if p.severity == "error" { icon::ALERT } else { icon::ALERT_TRIANGLE };
            let clicked = {
                let _c = ui.push_style_color(StyleColor::Text, colour);
                ui.selectable_config(format!("{glyph} {}:{}##p{i}", p.line, p.col))
                    .flags(dear_imgui_rs::SelectableFlags::SPAN_ALL_COLUMNS | dear_imgui_rs::SelectableFlags::ALLOW_OVERLAP)
                    .build()
            };
            if ui.is_item_hovered() && !p.code.is_empty() {
                ui.set_item_tooltip(p.code);
            }
            if clicked {
                go = Some(p.at);
            }
            ui.table_next_column();
            ui.text_wrapped(&p.message);
            if beside {
                ui.table_next_column();
            }
            for (k, f) in p.fixes.iter().take(2).enumerate() {
                if k > 0 {
                    ui.same_line();
                }
                if controls::ghost(ui, &f.title, &format!("fix{i}_{k}")) {
                    fix = Some(f.clone());
                }
            }
        }
    }
    if let Some(f) = fix {
        r.apply_fix(&f);
    } else if let Some(at) = go {
        r.jump(at);
    }
}

/// The variant the script makes: the settings a new variant starts with
/// and the Quick Options rows.
fn settings(ui: &Ui, section: Option<&rules_edit::ScriptSection>) {
    let Some(section) = section else {
        return;
    };
    if !section.settings.is_empty() {
        theme::section(ui, "Settings a new variant starts with");
        for line in &section.settings {
            match line.split_once(": ") {
                Some((k, v)) => theme::kv(ui, k, v),
                None => ui.bullet_text(line),
            }
        }
    }
    if !section.quick.is_empty() {
        theme::section(ui, "Quick Options, in order");
        for line in &section.quick {
            ui.bullet_text(line);
        }
    }
}

/// A labelled bar: `used` of `limit`, red when over.
fn meter(ui: &Ui, label: &str, used: u64, limit: u64, unit: &str) {
    let fraction = if limit == 0 { 0.0 } else { used as f32 / limit as f32 };
    ui.text_disabled(label);
    ui.same_line_with_pos(120.0);
    let colour = if used > limit { theme::ERROR } else if fraction > 0.8 { theme::WARN } else { theme::OK };
    let _bar = ui.push_style_color(StyleColor::PlotHistogram, colour);
    ui.progress_bar(fraction.clamp(0.0, 1.0))
        .size([ui.content_region_avail()[0].min(360.0), 0.0])
        .overlay_text(format!("{used} of {limit} {unit}"))
        .build();
}

/// The check report: what the script is, whether it ships, its cost
/// against the budget, its variables and size, and what it requires.
fn report(ui: &Ui, fonts: &Fonts, r: &RulesEditor) {
    let Some(check) = &r.analysis.check else {
        return;
    };
    ui.dummy([0.0, 2.0]);
    {
        let _bold = ui.push_font(fonts.bold);
        match (&check.name, check.version) {
            (Some(name), Some(v)) => ui.text(format!("{name}  v{v}")),
            (Some(name), None) => ui.text(name),
            _ => ui.text("Untitled game type"),
        }
    }
    ui.same_line();
    if check.ok {
        ui.text_colored(theme::OK, format!("{} Builds, verifies and fits the budget", icon::CHECK));
    } else {
        ui.text_colored(theme::ERROR, format!("{} Does not ship", icon::ALERT));
    }
    for e in check.errors.iter().filter(|e| e.line == 0) {
        crate::ui::message::line(ui, "game_script-3", &e.message, theme::ERROR);
    }
    let Some(rep) = &check.report else {
        return;
    };
    ui.dummy([0.0, 4.0]);
    meter(ui, "Worst tick", rep.worst_tick_ops, rep.budget, "ops");
    if let Some(h) = &rep.costliest {
        ui.same_line();
        ui.text_disabled(format!("most in {h}"));
    }
    meter(ui, "Size", rep.ir_bytes as u64, rep.ir_limit as u64, "bytes");
    if !rep.handlers.is_empty() {
        ui.text_disabled("Handlers");
        ui.same_line_with_pos(120.0);
        let list: Vec<String> = rep.handlers.iter().map(|h| format!("{} {}", h.event, h.worst_ops)).collect();
        ui.text(list.join("  \u{b7}  "));
    }
    ui.text_disabled("Variables");
    ui.same_line_with_pos(120.0);
    let slots: Vec<String> = rep.slots.iter().map(|s| format!("{} {}/{}", s.scope, s.used, s.limit)).collect();
    ui.text(slots.join("  \u{b7}  "));
    ui.text_disabled("Requires");
    ui.same_line_with_pos(120.0);
    if rep.capabilities.is_empty() {
        ui.text("no capabilities");
    }
    for (i, c) in rep.capabilities.iter().enumerate() {
        if i > 0 {
            ui.set_cursor_pos([120.0 + ui.clone_style().window_padding()[0], ui.cursor_pos()[1]]);
        }
        match (c.known, c.grantable) {
            (false, _) => crate::ui::message::line(ui, "game_script-4", &format!("{}: not in this API", c.name), theme::ERROR),
            (true, false) => ui.text_colored(theme::WARN, format!("{}: {} (not granted)", c.name, c.words)),
            (true, true) => ui.text(format!("{}: {}", c.name, c.words)),
        }
    }
    if !rep.unhostable.is_empty() {
        ui.text_colored(theme::WARN, format!("No host runs these yet: {}", rep.unhostable.join(", ")));
    }
    if let Some(hash) = &check.hash {
        ui.text_disabled("SHA-256");
        ui.same_line_with_pos(120.0);
        {
            let _code = ui.push_font(fonts.code);
            ui.text_disabled(hash);
        }
        ui.same_line();
        if controls::ghost(ui, &format!("{} Copy", icon::COPY), "rules-copy-hash") {
            super::interact::set_system_text(ui, hash);
        }
    }
}
