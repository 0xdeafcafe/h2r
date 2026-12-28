//! A game type (docs/apps/studio/design/game-types.md): its script over the
//! whole document, what it declares and needs in the panes at the right,
//! and what is wrong with it, how its scenarios came out and what the game
//! says of it along the foot. Its presets and what it needs of the map are
//! the other two lenses of the page.

mod arena;
mod check;
mod clock;
mod levels;
mod events;
mod files;
#[cfg(feature = "native")]
mod game;
#[cfg(not(feature = "native"))]
#[path = "game_browser.rs"]
mod game;
mod map;
mod options;
mod outline;
mod pick;
mod presets;
mod problems;
mod scenarios;
mod side;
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
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, menu, steps, tabs};
use crate::ui::screens::parts::level_list;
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
const COMMANDS: &str = "##rules-commands";
const PUTS: &str = "Drag it to a step, or press Return to put it in";

/// The things of the level a game type can name.
struct Things(level_list::Things);

impl Default for Things {
    fn default() -> Self {
        Self(level_list::Things::new(level_list::OF_RULES))
    }
}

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
    events: events::Events,
    side: side::Side,
    things: Things,
    /// The second view of the text while the page is split, and whether it
    /// is the left one.
    other: Option<crate::ui::kit::code::Editor>,
    right: bool,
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
        game::strip(cx, &mut dock);
        let halves = match &self.other {
            None => vec![dock.rest()],
            Some(_) => dock.rest().columns(&[Len::Rest { weight: 1.0, least: 0.0 }; 2], space::ICON),
        };
        let front = usize::from(self.right && self.other.is_some());
        if let Some((area, other)) = halves.get(1 - front).copied().zip(self.other.as_mut())
            && area.draw(ui, |area| text::beside(ui, &mut cx.app.rules, &fonts, area.size(), other)) == Some(true)
        {
            // The keyboard went to the other half: it is worked in.
            cx.app.rules.code_editor.trade(other);
            cx.app.rules.cursor = cx.app.rules.code_editor.buffer.primary().head;
            self.right = !self.right;
        }
        let focused = cx.focused;
        let said = halves[front].draw(ui, |area| {
            let mut dock = Dock::new(ui, area);
            if self.events.on {
                steps::over(ui, &mut dock, |area| self.events.draw(ui, &mut cx.app.rules, focused, area));
            }
            dock.fill(|area| text::text(ui, cx.app, &fonts, area.size(), &mut self.outline, fix.as_ref()))
        }).flatten();
        if let Some(said) = said {
            if said.lens == Some(LensAction::Check) {
                cx.show_pane("check");
            }
            if said.apply_score && let Some(fix) = &fix {
                Self::mend(cx, fix);
            }
        }
    }

    fn mend(cx: &mut Cx<'_, '_>, fix: &rules_edit::cases::ScoreFix) {
        if cx.app.rules.use_score_option(fix).is_err() {
            cx.app.info("Run the scenario again to check the current script".to_owned());
        }
        cx.show_pane("scenarios");
    }

    /// The left of the bar: the text or its steps, the handler the cursor is
    /// in, and the steps past a stop.
    fn views(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(steps) = steps::views(ui, "rules-view", self.events.on, None) {
            self.events.on = steps;
        }
        bar::gap(ui);
        let app = &mut *cx.app;
        let on = side::here(&app.rules).map_or_else(|| "Find a name".to_owned(), |item| item.name.clone());
        let names = Button::new("rules-names", &on, "Every event, option and function the script declares, to go to one")
            .icon(Icon::Event).key(Bound::Panel("Find a name the script declares"));
        let pressed = bar::centred(ui, size::button(), || names.show(ui));
        self.names.show(ui, app, pressed);
        if app.rules.dirty() {
            bar::next(ui);
            bar::said(ui, "Edited");
        }
        game::steps(ui, app);
    }

    /// The commands that are not needed all the time.
    fn commands(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, dialogs) = (cx.ui, cx.studio.dialogs);
        if Tool::new("rules-source", Icon::More, "Script commands", "Start, open, export, check and lay out a script, and the rest").show(ui) {
            menu::open_below(ui, COMMANDS, false);
        }
        let Some(_list) = menu::popup(ui, COMMANDS) else { return };
        if MenuRow::new("rules-new", "New game type…").icon(Icon::Add).does("Starts from a blank script or a game type").show(ui) {
            self.new.open();
        }
        files::open(ui, cx.app, dialogs);
        menu::group(ui, "Export");
        files::export(ui, cx.app, dialogs);
        menu::group(ui, "Script");
        let built = cx.app.rules.analysis.check.as_ref().map(|report| report.ok);
        let (words, icon) = match built {
            Some(true) => ("Check: it builds", Icon::Done),
            Some(false) => ("Check: it does not build", Icon::Error),
            None => ("Check", Icon::Done),
        };
        if MenuRow::new("rules-build-state", words).icon(icon).does("Shows what it costs, or what stops it from building").show(ui) {
            cx.app.rules.refresh();
            cx.show_pane("check");
        }
        let off = cx.app.rules.cases_listed().is_empty().then_some("Keep a match in Scenarios first");
        if MenuRow::new("rules-scenarios", "Run scenarios").icon(Icon::Play).key(Bound::Panel("Run the script's scenarios"))
            .does("Simulates each scenario and checks the result").off(off).show(ui)
        {
            scenarios::run(cx.app, &mut self.scenarios, None);
            cx.show_pane("scenarios");
        }
        if MenuRow::new("rules-format", "Format").key(Bound::Panel("Format")).does("Lays the script out the standard way").show(ui)
            && let Err(why) = cx.app.rules.format()
        {
            cx.app.error(why);
        }
        if MenuRow::new("rules-rename-start", "Rename…").key(Bound::Panel("Rename")).does("Changes the name at the cursor and every use of it").show(ui)
            && let Err(why) = cx.app.rules.start_rename()
        {
            cx.app.info(why);
        }
        let nowhere = (!cx.app.rules.can_jump_back()).then_some("Nothing was jumped from yet");
        if MenuRow::new("rules-back", "Back").icon(Icon::Back).does("Returns to where the last jump left").off(nowhere).show(ui) {
            cx.app.rules.jump_back();
        }
        game::rows(ui, cx.app);
        menu::group(ui, "Open in");
        #[cfg(feature = "native")]
        files::open_in(ui, cx.app);
        #[cfg(not(feature = "native"))]
        MenuRow::new("rules-open-in", "An editor of yours").off(Some("A browser cannot start another program")).show(ui);
    }

    /// The right of the bar: the match again, and what shows the text.
    fn shows_text(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        game::restart(ui, cx.app);
        let find = Tool::new("rules-find", Icon::Search, "Find", "Looks through the script, and replaces").key(Bound::Own("Cmd+F"));
        if find.switch(cx.app.rules.code_editor.finds()).show(ui) {
            cx.app.rules.code_editor.toggle_find();
        }
        bar::next(ui);
        if Tool::new("rules-split", Icon::Split, "Split", "Shows another place of the script beside this one").switch(self.other.is_some()).show(ui) {
            self.other = if self.other.is_some() { None } else { Some(Default::default()) };
            self.right = false;
        }
        bar::next(ui);
        self.commands(cx);
    }

    /// A thing picked in the Level pane goes in the step in hand, or in the
    /// text at the cursor.
    fn put(&mut self, app: &mut App, name: &script_names::Name) {
        if self.events.on {
            if let Err(why) = self.events.take(&mut app.rules, name) {
                app.info(why);
            }
            return;
        }
        let r = &mut app.rules;
        let words = events::in_text(r, name);
        let at = r.cursor;
        let text = format!("{}{words}{}", &r.text[..at], &r.text[at..]);
        r.apply(rules_edit::Edit::to(text, at + words.len()));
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
        let mut all = vec![
            Pane::new("outline", "Outline", Icon::List, Place::Left),
            Pane::new("help", "Help", Icon::Help, Place::Right),
        ];
        all.extend(game::pane());
        all.extend([
            Pane::new("level", "Level", Icon::Level, Place::Right),
            Pane::new("about", "Properties", Icon::Info, Place::Right),
            Pane::new("options", "Options", Icon::Settings, Place::Right),
            Pane::new("check", "Check", Icon::Done, Place::Right),
            Pane::new("history", "History", Icon::Clock, Place::Right),
            Pane::new("scenarios", "Scenarios", Icon::Play, Place::Foot).size(size::SCENARIOS_PANE),
            Pane::new("problems", "Script problems", Icon::Warning, Place::Foot),
        ]);
        all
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
            "game" => game::draw(cx, &mut self.options),
            "help" => self.side.help(cx),
            "about" => self.side.properties(cx, &self.saves),
            "level" => {
                cx.app.sync_rules_names();
                let used = events::named(&cx.app.rules.text);
                let index = cx.app.rules.level_names.clone().unwrap_or_default();
                if let Some(name) = self.things.0.draw(cx, &index, &used, PUTS, true) {
                    self.put(cx.app, &name);
                }
            }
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
        let shows_w = if script { game::restart_width(ui, cx.app) + 3.0 * size::TOOL + 2.0 * bar::next_width() } else { 0.0 };
        bar::tools(ui, "rules-more", cx.room[0], shows_w, |end, _| match end {
            bar::End::Left => {
                let at = VIEWS.iter().position(|l| *l == on).unwrap_or(0);
                if let Some(n) = tabs::named_choices(ui, "game-type-lens", &LENS_IDS, &LENSES, &[None, None, no_setup], at, None) {
                    cx.actions.push(Action::GameSetup(SetupAction::Lens(VIEWS[n])));
                }
                if script {
                    bar::gap(ui);
                    self.views(cx);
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
            bar::End::Right if script => self.shows_text(cx),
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
        let hint = hint.unwrap_or_else(|| match r.live.runs() && !r.typing {
            true => "Drag an option in Running to change the match".to_owned(),
            false => declarations::path(&r.analysis.outline, r.cursor).join(" \u{203a} "),
        });
        let step = self.events.status();
        let gaps = step.as_ref().map_or(0, |(_, gaps)| *gaps);
        let (errors, others) = wrong(r);
        let problems = match (errors, others) {
            _ if gaps == 1 => "1 gap to fill".to_owned(),
            _ if gaps > 1 => format!("{gaps} gaps to fill"),
            (0, 0) => "No problems".to_owned(),
            (0, n) => count(n, "warning"),
            (n, _) => count(n, "error"),
        };
        let mut cells = vec![
            Cell { id: "at", words: format!("Ln {}, Col {}", at.line + 1, at.character + 1), does: "Where the cursor is", acts: false },
            Cell { id: "problems", words: problems, does: "Goes to the next problem", acts: errors + others > 0 },
            saves,
        ];
        if let Some((words, _)) = step {
            cells.insert(1, Cell { id: "step", words, does: "The step in hand", acts: false });
        }
        if let Some(words) = game::restarted(r) {
            cells.push(Cell { id: "restart", words, does: "When a change last started the match again, and which", acts: false });
        }
        if r.live.runs() {
            cells.push(Cell { id: "match", words: "Match running".to_owned(), does: "The running match has this script. Shows it", acts: true });
        }
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "problems" => {
                problems::step(cx.app, false);
                cx.show_pane("problems");
            }
            "game" | "match" => cx.show_pane("game"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
