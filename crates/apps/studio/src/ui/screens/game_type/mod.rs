//! A game type (docs/apps/studio/design/game-types.md): its script over the
//! whole document, what it declares and needs in the panes at the right,
//! and what is wrong with it, how its scenarios came out and what the game
//! says of it along the foot. Its presets and what it needs of the map are
//! the other two lenses of the page.

mod arena;
mod check;
mod clock;
mod levels;
mod files;
mod game;
mod map;
mod options;
mod outline;
mod pick;
mod presets;
mod problems;
mod scenarios;
mod text;
#[cfg(all(target_os = "macos", feature = "rules-web"))]
mod web;

use dear_imgui_rs::{FocusedFlags, Key, Ui};

#[cfg(feature = "native")]
pub(in crate::ui) use self::files::poll;
pub(in crate::ui::screens) use self::pick::New;
pub(super) use self::pick::conflict_controls;
pub(in crate::ui) use self::pick::replace_dialog;
pub(in crate::ui) use self::text::text_alone;

use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_type::Lens;
use crate::app::rules_edit::{self, LensAction, RulesEditor, outline as declarations};
use crate::app::shell::Page;
use crate::app::{Action, App, Doc};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, menu, tabs};
use crate::ui::screens::world::mode::Setup;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// The match comes first. The saved lens names remain stable.
const VIEWS: [Lens; 3] = [Lens::Presets, Lens::Rules, Lens::MapSetup];
const LENSES: [(&str, &str); 3] = [
    ("Match", "Set up a preset and try it on a level"),
    ("Script", "Edit the rules of this game type"),
    ("Map setup", "What a map has for it. Saved with the map"),
];
const LENS_IDS: [&str; 3] = ["game-type-lens-0", "game-type-lens-1", "game-type-lens-2"];
const EXPORT: &str = "##rules-export-list";
#[cfg(feature = "native")]
const OPEN_IN: &str = "##rules-open-in-list";

#[derive(Default)]
pub(in crate::ui) struct GameType {
    new: New,
    outline: outline::Outline,
    names: pick::Names,
    options: options::Side,
    check: check::Side,
    scenarios: scenarios::Side,
    presets: presets::Presets,
    levels: levels::Levels,
    arena: arena::Arena,
    map: Setup,
    /// Where Save writes, as the last frame worked it out.
    saves: String,
}

fn lens(app: &App) -> Lens {
    app.game_setup.game_type.lens
}

/// The script is in front, as this screen draws it.
fn scripting(app: &App) -> bool {
    #[cfg(feature = "native")]
    let web = app.rules_view.enabled;
    #[cfg(not(feature = "native"))]
    let web = false;
    lens(app) == Lens::Rules && !web
}

/// Errors, then the rest of what is wrong with the script.
fn wrong(r: &RulesEditor) -> (usize, usize) {
    let errors = r.analysis.diagnostics.iter().filter(|d| rules_edit::severity_name(d.severity) == "error").count();
    let whole = r.analysis.check.as_ref().map_or(0, |c| c.errors.iter().filter(|e| e.line == 0).count());
    (errors + whole, r.analysis.diagnostics.len() - errors)
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Where Save writes, in words.
fn saves(app: &mut App) -> String {
    let place = app.rules_save_place();
    let package = crate::app::patch_store::package_label(&place.package);
    let does = if place.copy { "Saves a copy to" } else { "Saves to" };
    format!("{does} {} in {package}", place.file)
}

impl GameType {
    /// The keys of the script, wherever the keyboard is on the screen.
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) {
            return;
        }
        if ui.is_key_pressed(Key::F8) {
            problems::step(cx.app, ui.io().key_shift());
        }
        if ui.is_key_pressed_with_repeat(Key::F9, false) {
            scenarios::run(cx.app, &mut self.scenarios, None);
            cx.show_pane("scenarios");
        }
    }

    /// The keys the window has too, which stand down while the script has
    /// the keyboard.
    fn own_keys(&mut self, ui: &Ui, app: &mut App) {
        let io = ui.io();
        if !(io.key_ctrl() || io.key_super()) || !ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        match io.key_shift() {
            // The browser's window saves what is in front (`web/shell.rs`).
            false if cfg!(feature = "native") && pressed(Key::S) => app.dispatch(Action::SaveRules),
            true if pressed(Key::O) => self.names.want = true,
            false if pressed(Key::Enter) || pressed(Key::KeypadEnter) => {
                game::reload(app);
                // The key also ends the text's edit: take it up again.
                app.rules.want_cursor = Some(app.rules.cursor);
            }
            _ => {}
        }
    }

    fn script(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::GameType);
        let fonts = cx.studio.fonts();
        #[cfg(all(target_os = "macos", feature = "rules-web"))]
        if cx.app.rules_view.enabled {
            cx.app.rules.typing = false;
            return web::draw(ui, cx.app, &fonts);
        }
        self.keys(cx);
        self.own_keys(ui, cx.app);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        if cx.app.rules.conflict.is_some() {
            dock.top(size::PANE_TOOLS, |area| pick::conflict_band(cx, area));
        }
        if cx.app.rules.renaming.is_some() {
            dock.top(size::PANE_TOOLS, |area| pick::rename_band(cx, area));
        }
        let fix = self.scenarios.picked.as_deref().and_then(|name| cx.app.rules.score_fix(name));
        let apply = fix.is_some() && ui.io().key_alt() && !ui.io().key_ctrl() && !ui.io().key_super()
            && ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) && ui.is_key_pressed_with_repeat(Key::Enter, false);
        if apply {
            if let Some(fix) = &fix { Self::mend(cx, fix); }
            return;
        }
        let repair = fix.as_ref().map(|_| dock.cut(Edge::Bottom, Len::Is(size::PANE_TOOLS)));
        if dock.fill(|area| text::text(ui, cx.app, &fonts, area.height(), &mut self.outline, fix.as_ref())).flatten() == Some(LensAction::Check) {
            cx.show_pane("check");
        }
        if let Some((fix, repair)) = fix.zip(repair) {
            let note = format!("Line {} · Player {} scored {}, expected {}", fix.line, fix.player, fix.got, fix.expected);
            let edit = format!("{} → {}", fix.before, fix.after);
            let mut use_it = false;
            let apply = Button::new("score-use-option", "Use option", "Checks the replacement, changes the award and runs the scenario again")
                .tone(Tone::Primary).key(Bound::Panel("Use the option and rerun the scenario"));
            repair.draw(ui, |area| bar::pane_bar(ui, "score-miss", area.width(), apply.natural(ui), |end, _| match end {
                bar::End::Left => {
                    if Button::new("score-call", &note, "Go to the score call which caused the miss").icon(Icon::Error).tone(Tone::Ghost).show(ui) {
                        cx.app.rules.jump(fix.byte);
                    }
                    bar::gap(ui);
                    bar::word(ui, &edit);
                }
                bar::End::Right => use_it = bar::centred(ui, size::button(), || apply.show(ui)),
            }));
            if use_it { Self::mend(cx, &fix); }
        }
    }

    fn mend(cx: &mut Cx<'_, '_>, fix: &rules_edit::cases::ScoreFix) {
        if cx.app.rules.use_score_option(fix).is_err() {
            cx.app.info("Run the scenario again to check the current script".to_owned());
        }
        cx.show_pane("scenarios");
    }

    /// The script's own tools, left to right.
    fn verbs(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, dialogs) = (cx.ui, cx.studio.dialogs);
        let app = &mut *cx.app;
        if Tool::new("rules-source", Icon::FolderOpen, "Source", "Start a game type, read a rules file or export a copy").more().show(ui) {
            menu::open_below(ui, EXPORT, false);
        }
        if let Some(_list) = menu::popup(ui, EXPORT) {
            if menu::MenuRow::new("rules-new", "New game type…").icon(Icon::Add).does("Starts from a blank script or a game type").show(ui) {
                self.new.open();
            }
            files::open(ui, app, dialogs);
            menu::rule(ui);
            menu::group(ui, "Export");
            files::export(ui, app, dialogs);
        }
        bar::gap(ui);
        let names = Tool::new("rules-names", Icon::List, "Find a name", "Every event, option and function the script declares");
        let pressed = names.key(Bound::Panel("Find a name the script declares")).more().show(ui);
        self.names.show(ui, app, pressed);
        bar::next(ui);
        let nowhere = (!app.rules.can_jump_back()).then_some("Nothing was jumped from yet");
        if Tool::new("rules-back", Icon::Back, "Back", "Returns to where the last jump left").off(nowhere).show(ui) {
            app.rules.jump_back();
        }
        bar::gap(ui);
        let format = Button::new("rules-format", "Format", "Lays the script out the standard way").key(Bound::Panel("Format"));
        if bar::centred(ui, size::button(), || format.show(ui))
            && let Err(why) = app.rules.format()
        {
            app.error(why);
        }
        bar::next(ui);
        let rename = Button::new("rules-rename-start", "Rename…", "Changes the name at the cursor and every use of it").key(Bound::Panel("Rename"));
        if bar::centred(ui, size::button(), || rename.show(ui))
            && let Err(why) = app.rules.start_rename()
        {
            app.info(why);
        }
        bar::gap(ui);
        let edits = Button::new("rules-open-in", "Open in…", "Edits the script in an outside editor. What is saved there comes back here");
        #[cfg(feature = "native")]
        {
            if bar::centred(ui, size::button(), || edits.show(ui)) {
                menu::open_below(ui, OPEN_IN, false);
            }
            if let Some(_list) = menu::popup(ui, OPEN_IN) {
                files::open_in(ui, app);
            }
        }
        #[cfg(not(feature = "native"))]
        bar::centred(ui, size::button(), || edits.off(Some("A browser cannot start another program")).show(ui));
        bar::gap(ui);
        let why = game::off(app);
        let go = Button::new("rules-reload", "Reload in game", "Puts the script in the running game or starts a test game with it")
            .icon(Icon::Refresh).key(Bound::Panel("Reload the script into the game")).off(why.as_deref());
        if bar::centred(ui, size::button(), || go.show(ui)) {
            game::reload(app);
        }
    }
}

impl Screen for GameType {
    fn id(&self) -> &'static str {
        "game-type"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Rules)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.rules.show = false;
        replace_dialog(cx.ui, cx.app);
        self.saves = saves(cx.app);
        if let Some(pane) = cx.app.rules.ask_pane.take() {
            cx.show_pane(pane);
        }
        match lens(cx.app) {
            Lens::Rules => self.script(cx),
            Lens::Presets => {
                self.presets.turn(cx.ui, cx.app);
                clock::draw(cx, &mut self.arena);
            }
            Lens::MapSetup => map::draw(cx, &mut self.map),
        }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if lens(app) == Lens::Presets {
            return vec![
                Pane::new("presets", "Presets", Icon::List, Place::Left),
                Pane::new("options", "Options", Icon::Settings, Place::Right),
                Pane::new("preset-changes", "Changes", Icon::Undo, Place::Right),
                Pane::new("history", "History", Icon::Clock, Place::Right),
            ];
        }
        if !scripting(app) {
            return Vec::new();
        }
        vec![
            Pane::new("outline", "Outline", Icon::List, Place::Left),
            Pane::new("options", "Options", Icon::Settings, Place::Right),
            Pane::new("check", "Check", Icon::Done, Place::Right),
            Pane::new("history", "History", Icon::Clock, Place::Right),
            Pane::new("scenarios", "Scenarios", Icon::Play, Place::Foot).size(size::SCENARIOS_PANE),
            Pane::new("problems", "Script problems", Icon::Warning, Place::Foot),
            Pane::new("game", "In the game", Icon::Console, Place::Foot),
        ]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("outline"),
            Place::Right => Some("options"),
            Place::Foot => Some("scenarios"),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let r = &app.rules;
        match id {
            "problems" => {
                let (errors, others) = wrong(r);
                (errors + others > 0).then(|| (errors + others).to_string())
            }
            "scenarios" => (r.cases.failed() > 0).then(|| format!("{} failed", r.cases.failed())),
            "check" => r.analysis.check.as_ref().is_some_and(|c| !c.ok).then(|| "does not ship".to_owned()),
            "game" => matches!(r.reload, rules_edit::ReloadState::Refused(_)).then(|| "refused".to_owned()),
            _ => None,
        }
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "presets" {
            let ui = cx.ui;
            let mut dock = Dock::new(ui, Area::here(ui, cx.room));
            let presets = dock.gap(size::PANE_GAP).cut(Edge::Top, Len::Part {
                share: 0.6, least: 0.0, most: size::FORM_W - size::PANE_TITLE,
            });
            presets.draw(ui, |area| self.presets.list(cx, area));
            dock.fill(|area| self.levels.draw(cx, area));
            return;
        }
        if id == "options" && lens(cx.app) == Lens::Presets {
            return self.presets.draw(cx);
        }
        if scripting(cx.app) {
            self.keys(cx);
        }
        match id {
            "outline" => self.outline.draw(cx),
            "options" => options::draw(cx, &mut self.options),
            "check" => check::draw(cx, &mut self.check),
            "preset-changes" => self.presets.changes(cx),
            "history" => options::history(cx),
            "problems" => problems::draw(cx),
            "scenarios" => scenarios::draw(cx, &mut self.scenarios),
            "game" => game::draw(cx),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let on = lens(cx.app);
        let placement = on == Lens::MapSetup || cx.app.game_type_info().map_mode.is_some() || !cx.app.session.is_open();
        let no_setup = (!placement).then_some("This game type needs nothing of the map");
        let script = scripting(cx.app);
        let run = Button::new("rules-scenarios", "Run scenarios", "Simulates each scenario and checks the result")
            .icon(Icon::Play).key(Bound::Panel("Run the script's scenarios"));
        let built = cx.app.rules.analysis.check.as_ref().map(|report| report.ok);
        let build = match built {
            Some(true) => Button::new("rules-build-state", "Builds", "Show the script's build report").icon(Icon::Done),
            Some(false) => Button::new("rules-build-state", "Does not build", "Show what stops the script from building").icon(Icon::Error),
            None => Button::new("rules-build-state", "Check", "Check the script and show its build report").icon(Icon::Done),
        }.tone(Tone::Ghost);
        let run_w = if script { run.natural(ui) + build.natural(ui) + 2.0 * space::WORD } else { 0.0 };
        bar::tools(ui, "rules-more", cx.room[0], run_w, |end, _| match end {
            bar::End::Left => {
                let at = VIEWS.iter().position(|l| *l == on).unwrap_or(0);
                if let Some(n) = tabs::named_choices(ui, "game-type-lens", &LENS_IDS, &LENSES, &[None, None, no_setup], at, None) {
                    cx.actions.push(Action::GameSetup(SetupAction::Lens(VIEWS[n])));
                }
                if script {
                    bar::gap(ui);
                    self.verbs(cx);
                } else if on == Lens::Presets {
                    bar::gap(ui);
                    self.arena.flags(ui);
                    bar::gap(ui);
                    self.arena.views(ui);
                    bar::gap(ui);
                    self.presets.tools(cx);
                    if !placement {
                        bar::gap(ui);
                        let off = cx.app.match_forge_off();
                        let forge = Button::new("match-forge", "Edit in Forge…", "Edit the open level's spawns and objectives").off(off);
                        if bar::centred(ui, size::button(), || forge.show(ui)) {
                            map::open_forge(cx);
                        }
                    }
                } else if on == Lens::MapSetup {
                    bar::next(ui);
                    map::tools(cx);
                }
            }
            bar::End::Right if script => {
                if bar::centred(ui, size::button(), || build.show(ui)) {
                    cx.app.rules.refresh();
                    cx.show_pane("check");
                }
                bar::gap(ui);
                let off = cx.app.rules.cases_listed().is_empty().then_some("Keep a match in Scenarios first");
                if bar::centred(ui, size::button(), || run.off(off).show(ui)) {
                    scenarios::run(cx.app, &mut self.scenarios, None);
                    cx.show_pane("scenarios");
                }
            }
            bar::End::Right => {}
        });
        self.new.show(cx);
    }

    fn status(&self, app: &App) -> Status {
        let saves = Cell { id: "saves", words: self.saves.clone(), does: "Where Save writes this game type", acts: false };
        match lens(app) {
            Lens::Rules if scripting(app) => {}
            Lens::MapSetup => return Status { hint: "Saved with the map that is open".to_owned(), cells: Vec::new() },
            Lens::Presets => return Status { hint: presets::hint(app).to_owned(), cells: vec![saves] },
            Lens::Rules => return Status { hint: String::new(), cells: vec![saves] },
        }
        let r = &app.rules;
        let at = r.cursor_position();
        let hint = r.typing.then(|| r.signature()).flatten();
        let hint = hint.unwrap_or_else(|| declarations::path(&r.analysis.outline, r.cursor).join(" \u{203a} "));
        let (errors, others) = wrong(r);
        let problems = match (errors, others) {
            (0, 0) => "No problems".to_owned(),
            (0, n) => count(n, "warning"),
            (n, _) => count(n, "error"),
        };
        let mut cells = vec![
            Cell { id: "at", words: format!("Ln {}, Col {}", at.line + 1, at.character + 1), does: "Where the cursor is", acts: false },
            Cell { id: "problems", words: problems, does: "Goes to the next problem", acts: errors + others > 0 },
            saves,
        ];
        if let Some((_, words, _)) = game::went(&r.reload) {
            cells.insert(2, Cell { id: "game", words, does: "Shows how the last reload went and what the game says", acts: true });
        }
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "problems" => {
                problems::step(cx.app, false);
                cx.show_pane("problems");
            }
            "game" => cx.show_pane("game"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
