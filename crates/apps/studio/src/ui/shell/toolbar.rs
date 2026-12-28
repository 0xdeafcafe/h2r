//! The window's one toolbar (docs/apps/studio/frame.md, "The toolbar"):
//! history, files, undo, the game and what it is played as, then at the
//! right what waits on you and the package saves go to. Its commands are
//! the catalogue's (`app::commands::catalogue`), so a tool, its menu row
//! and its key are one command and are off for one reason.

use std::path::PathBuf;

use boot::editor_bots::{Difficulty, Request as Bots};
use dear_imgui_rs::{Key, Ui};

use super::row;
use crate::app::commands::catalogue;
use crate::app::step_names::LISTED;
use crate::app::{Action, App, crumbs, frame as chain};
use crate::play::Play;
use crate::play::mode::Mode;
use crate::play::possession::{self, Op};
use crate::play::{Apply, pair::Request};
use crate::ui::frame::Rect;
use crate::ui::kit::button::{self, Button, Split, Tool, ToolHit};
use crate::ui::kit::field::{self, Combo};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, touch};
use crate::ui::native_menu::bound;
use crate::ui::play::PAUSE;
use crate::ui::{Studio, package_bar, package_dialogs, play_on, rebuild};

/// The setup's and the package's combos, and the setup's in a narrow window.
const SETUP: f32 = 132.0;
const SETUP_NARROW: f32 = 90.0;
const PACKAGE: f32 = 168.0;
const PACKAGE_LEAST: f32 = 60.0;
/// The window's width under which the setup's combo is narrow.
const NARROW: f32 = 1100.0;
/// Below this width the game tools open together, leaving room for Saves to.
const GAME_FLYOUT: f32 = 620.0;
/// The width of the device choice when it sits beside Play.
const PLACE: f32 = 132.0;
/// The setup's game types: how wide they are, and how many show at once.
/// The rest scroll, so the rows under them are always in reach.
const TYPES: f32 = 240.0;
const TYPES_SHOWN: usize = 12;

const HISTORY: usize = 15;

/// What the toolbar keeps between frames.
#[derive(Default)]
pub(crate) struct State {
    /// The setup's list while it is open.
    setup: Setup,
}

#[derive(Default)]
struct Setup {
    /// The words typed to find a game type.
    find: String,
    /// The variants saved on disk, read when the list opens.
    saved: Option<Vec<(String, PathBuf)>>,
}

/// Something that waits on you, as a button at the toolbar's right.
struct Notice {
    id: String,
    words: String,
    does: String,
    off: Option<&'static str>,
    act: Act,
}

#[derive(Clone, Copy)]
enum Act {
    Reload,
    /// It only says how far something is.
    None,
}

impl Studio {
    pub(super) fn toolbar(&mut self, ui: &Ui, app: &mut App, r: Rect, actions: &mut Vec<Action>) {
        row(ui, "##studio-bar", r, || {
            let x = r.pos[0];
            let w = r.size[0];
            bar::top(ui, bar::Top::Tools, w);
            bar::grip(ui);
            let folded = w < 420.0;
            if !folded {
                self.history(ui, app, actions);
                bar::gap(ui);
            }
            self.files(ui, app, actions);
            bar::gap(ui);
            if !folded {
                self.steps(ui, app, actions);
                bar::gap(ui);
            }
            if w < GAME_FLYOUT {
                let tip = if folded { "History, undo, redo and game controls" } else { "Play, game setup and game controls" };
                let open = Tool::new("bar-tools", Icon::More, "More tools", tip).show(ui);
                button::fly_out(ui, "bar-tools", open, || {
                    if folded {
                        self.history(ui, app, actions);
                        bar::gap(ui);
                        self.steps(ui, app, actions);
                    }
                    self.game(ui, app, w, actions);
                });
                crate::ui::play_setup::popup(ui, app);
            } else {
                self.game(ui, app, w, actions);
            }
            bar::gap(ui);
            self.right(ui, app, x + w - space::edge(), actions);
            super::account::show(ui, app, actions);
            package_dialogs::import_dialog(ui, app);
        });
    }

    /// The tool of catalogue command `id`.
    fn command(&mut self, ui: &Ui, app: &mut App, id: &'static str, icon: Icon, actions: &mut Vec<Action>) {
        let d = catalogue::get(id);
        let why = catalogue::off(app, d);
        // The catalogue shows a key on one command alone, and Pause has it.
        let key = if id == "resume" { Bound::Panel(PAUSE) } else { bound(d) };
        if Tool::new(&format!("bar-{id}"), icon, d.label, d.explain).key(key).off(why.as_deref()).show(ui) {
            self.run_command(ui, app, id, actions);
        }
    }

    fn steps(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        self.step(ui, app, true, actions);
        bar::next(ui);
        self.step(ui, app, false, actions);
    }

    /// Undo (`undo`) or Redo, with the steps it would take behind it.
    fn step(&mut self, ui: &Ui, app: &mut App, undo: bool, actions: &mut Vec<Action>) {
        let (id, icon, list) = if undo { ("undo", Icon::Undo, "bar-undo-steps") } else { ("redo", Icon::Redo, "bar-redo-steps") };
        let d = catalogue::get(id);
        let why = catalogue::off(app, d);
        let does = app.edit_menu_text(undo);
        let mut tool = Tool::new(if undo { "bar-undo" } else { "bar-redo" }, icon, d.label, &does).key(bound(d)).off(why.as_deref());
        if why.is_none() {
            tool = tool.more();
        }
        let hit = tool.answer(ui);
        if hit == Some(ToolHit::Run) {
            self.run_command(ui, app, id, actions);
        }
        button::fly_out(ui, list, hit == Some(ToolHit::More), || {
            if let Some(count) = step_rows(ui, app, undo) {
                actions.push(Action::Steps { undo, count });
            }
        });
    }

    /// Back and Forward, with the last places behind them.
    fn history(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        for (id, icon, list) in [("back", Icon::Back, "bar-history"), ("forward", Icon::Forward, "bar-forward-history")] {
            if id == "forward" {
                bar::next(ui);
            }
            let d = catalogue::get(id);
            let why = catalogue::off(app, d);
            let tool_id = format!("bar-{id}");
            let mut tool = Tool::new(&tool_id, icon, d.label, d.explain).key(bound(d)).off(why.as_deref());
            if app.frame.chain.links.len() > 1 {
                tool = tool.more();
            }
            let hit = tool.answer(ui);
            if hit == Some(ToolHit::Run) {
                self.run_command(ui, app, id, actions);
            }
            button::fly_out(ui, list, hit == Some(ToolHit::More), || history_rows(ui, app));
        }
    }

    /// Main buttons open the dialogs. Their arrows share the File menu groups.
    fn files(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let d = catalogue::get("new-map");
        let hit = Tool::new("bar-new", Icon::New, d.label, d.explain).key(bound(d)).more().answer(ui);
        if hit == Some(ToolHit::Run) {
            self.run_command(ui, app, "new-map", actions);
        }
        button::fly_out(ui, "bar-new-kinds", hit == Some(ToolHit::More), || self.new_rows(ui, app, actions));
        bar::next(ui);
        let hit = Tool::new("bar-maps", Icon::Open, "Open", "Choose a level, tag, package or recent level")
            .key(bound(catalogue::get("open-source"))).more().answer(ui);
        if hit == Some(ToolHit::Run) {
            self.level_picker.ask(0);
        }
        button::fly_out(ui, "bar-open-kinds", hit == Some(ToolHit::More), || {
            self.open_rows(ui, app, actions);
            menu::rule(ui);
            if MenuRow::new("open-recent", "Recent levels...").does("Shows recent levels in Open").show(ui) {
                self.level_picker.ask(3);
            }
        });
        bar::next(ui);
        self.command(ui, app, "save", Icon::Save, actions);
        bar::next(ui);
        self.command(ui, app, "save-all", Icon::SaveAll, actions);
    }

    /// Play and the other ways to start, where it goes and what it is played
    /// as, then Pause, Stop, Restart, who you are in it and the build of the
    /// game's own source. Pause and Stop are the device's while Play goes to
    /// one that runs the game.
    fn game(&mut self, ui: &Ui, app: &mut App, width: f32, actions: &mut Vec<Action>) {
        let d = catalogue::get("play");
        let why = catalogue::off(app, d);
        let playing = app.pairing.input.captured();
        let on = app.devices.target_name().map(|name| format!("Play on {name}"));
        let named = on.or_else(|| app.play_with().map(|with| format!("Play with {}", with.name)));
        let name = if playing { "Playing" } else { named.as_deref().unwrap_or("Play") };
        let compact = width < NARROW || (app.saved_sound_is_silent() && width < NARROW + 160.0);
        let short = if playing { "Playing" } else { "Play" };
        let shown = if compact || ui.calc_text_size(name)[0] > SETUP { short } else { name };
        let tip = Tip::new(shown, d.explain).key(bound(d)).note(if name == shown { "" } else { name });
        let hit = button::split(ui, "bar-play", Icon::Play, &tip, playing, why.as_deref());
        if hit == Some(Split::Main) {
            self.run_command(ui, app, "play", actions);
        }
        button::fly_out(ui, "bar-play-ways", hit == Some(Split::Menu), || self.play_rows(ui, app, actions));
        if !compact {
            if app.saved_sound_is_silent() {
                bar::next(ui);
                self.silent(ui);
            }
            bar::next(ui);
            self.place(ui, app);
        }
        bar::next(ui);
        self.setup(ui, app, if compact { SETUP_NARROW } else { SETUP });
        if width >= GAME_FLYOUT {
            crate::ui::play_setup::popup(ui, app);
        }
        bar::next(ui);
        let view = self.play.play.displayed_link(app);
        if app.devices.target_live().map_or(view.paused, |live| live.paused) {
            self.command(ui, app, "resume", Icon::Play, actions);
        } else {
            self.command(ui, app, "pause", Icon::Pause, actions);
        }
        bar::next(ui);
        self.command(ui, app, "stop", Icon::Stop, actions);
        if width < GAME_FLYOUT {
            self.more_game_tools(ui, app, view.can_stop, actions);
            return;
        }
        bar::next(ui);
        if compact {
            let silent = app.saved_sound_is_silent();
            let icon = if silent { Icon::Warning } else { Icon::More };
            let name = if silent { "Game audio is off" } else { "More game tools" };
            let open = Tool::new("bar-more-game", icon, name, "Choose a device, restart, take over or rebuild").show(ui);
            button::fly_out(ui, "bar-more-game", open, || self.more_game_tools(ui, app, view.can_stop, actions));
        } else {
            self.game_tools(ui, app, view.can_stop, actions);
        }
    }

    fn more_game_tools(&mut self, ui: &Ui, app: &mut App, can_stop: bool, actions: &mut Vec<Action>) {
        self.place(ui, app);
        bar::next(ui);
        self.game_tools(ui, app, can_stop, actions);
        if app.saved_sound_is_silent() {
            self.silent(ui);
        }
    }

    fn game_tools(&mut self, ui: &Ui, app: &mut App, can_stop: bool, actions: &mut Vec<Action>) {
        let off = (!can_stop).then_some("No game is running");
        if Tool::new("bar-restart", Icon::Repeat, "Restart the game", "Stops the game and starts it again on this level").off(off).show(ui) {
            self.restart_game();
        }
        bar::next(ui);
        self.body(ui, app, actions);
        // None where the running game is no build of a source here.
        for offer in rebuild::offers(app) {
            let builds = offer.id == "rebuild-game";
            let (icon, key) = if builds { (Icon::Refresh, bound(catalogue::get(offer.id))) } else { (Icon::Split, Bound::None) };
            bar::next(ui);
            if Tool::new(offer.id, icon, offer.words, &offer.does).key(key).on(builds && app.rebuild.busy()).off(offer.off).show(ui) {
                rebuild::press(app, &mut self.rebuild, offer.id);
            }
        }
    }

    /// Where Play goes: this computer, or a device or a headset.
    fn place(&mut self, ui: &Ui, app: &mut App) {
        let shown = play_on::shown(app);
        let tip = Tip::new("Play on", "Where Play starts the game: here, or on a device or a headset of yours").note(&shown);
        if play_on::picture(ui, app, &self.fonts) {
            bar::next(ui);
        }
        Combo::new("bar-play-on", tip, &shown, PLACE).bar().list(ui, || play_on::rows(ui, app, &self.fonts));
    }

    /// Who you are in the running level: the vehicles and the characters
    /// near you to get into or take over, what one can do, and the way back.
    fn body(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let state = &app.pairing.possession;
        let (seated, name) = (state.seated(), state.label().map(str::to_owned));
        let words = match &name {
            None => "Get in or take over".to_owned(),
            Some(name) if seated => format!("You are in: {name}"),
            Some(name) => format!("You are: {name}"),
        };
        let does = "Lists the vehicles and characters near you, to drive one or be one. Escape gives it back";
        let off = possession::off(app);
        let hit = Tool::new("bar-possess", if seated { Icon::Vehicle } else { Icon::Players }, &words, does)
            .switch(name.is_some())
            .more()
            .off(off.as_deref())
            .answer(ui);
        if hit.is_some() && !app.pairing.possession.busy() {
            crate::ui::play::possession::send(app, Op::Refresh);
        }
        button::fly_out(ui, "bar-possess", hit.is_some(), || crate::ui::play::possession::rows(ui, app, actions));
    }

    /// Beside Play once a sound was saved: the game is silent, and the way
    /// out of that.
    fn silent(&mut self, ui: &Ui) {
        const WORDS: &str = "Game audio is off";
        bar::said(ui, WORDS);
        bar::next(ui);
        let button = Button::new("bar-game-audio", "Turn on", "The game plays its sounds, so you hear the one you saved. A game at rest starts again");
        if bar::centred(ui, size::BUTTON, || button.show(ui)) {
            self.play.play.request(Request::GameAudio(true));
        }
    }

    pub(in crate::ui) fn restart_game(&mut self) {
        self.play.play.request(Request::EndGame);
        self.play.play.request(Request::StartOwn);
    }

    /// What the open level is played as: "Slayer, 4 bots".
    pub(in crate::ui) fn played_as(&mut self, app: &App) -> String {
        match app.session.map_name() {
            Some(_) if self.play.campaign(app) => "Mission".to_owned(),
            Some(doc) => setup_words(&app.pairing.modes.launch_mode(doc).label(), self.play.play.bots.map_or(0, |b| b.count)),
            None => String::new(),
        }
    }

    /// What the level is played as: its game type, its bots, how well they
    /// play. It counts from the next start.
    fn setup(&mut self, ui: &Ui, app: &mut App, width: f32) {
        let doc = app.session.map_name().map(str::to_owned);
        let mission = self.play.campaign(app);
        let why = match &doc {
            None => Some("Open a level first"),
            Some(_) if mission => Some("A mission plays as itself"),
            Some(_) => None,
        };
        let shown = self.played_as(app);
        let tip = Tip::new("Played as", "The game type, the bots and how well they play").note("From the next start");
        let (play, kept) = (&mut self.play.play, &mut self.chrome.toolbar.setup);
        let mut open = false;
        Combo::new("bar-setup", tip, &shown, width).bar().off(why).list(ui, || {
            open = true;
            if let Some(doc) = &doc {
                setup_rows(ui, app, play, kept, doc);
            }
        });
        if !open {
            *kept = Setup::default();
        }
    }

    /// What waits on you, then the package saves go to, against `edge`.
    fn right(&mut self, ui: &Ui, app: &mut App, edge: f32, actions: &mut Vec<Action>) {
        const LABEL: &str = "Saves to";
        let [left, top] = ui.cursor_screen_pos();
        let room = (edge - left).max(0.0);
        let notices = self.notices(app);
        let buttons: Vec<Button<'_>> = notices.iter().map(|n| Button::new(&n.id, &n.words, &n.does).off(n.off)).collect();
        let inline_width = buttons.iter().map(|b| b.natural(ui)).sum::<f32>() + bar::NEXT * buttons.len().saturating_sub(1) as f32;

        let reserve = if notices.is_empty() { 0.0 } else { size::TOOL + bar::NEXT };
        let package_room = (room - reserve).max(0.0);
        let label_width = ui.calc_text_size(LABEL)[0].ceil() + bar::NEXT;
        let worded = package_room >= PACKAGE + label_width;
        let label_width = if worded { label_width } else { 0.0 };
        let package = (package_room - label_width).min(PACKAGE);
        let package_width = if package >= PACKAGE_LEAST { package + label_width } else { 0.0 };

        let notice_room = if package_width > 0.0 { room - package_width - bar::NEXT } else { room };
        let inline = inline_width <= notice_room;
        let notice_width = if inline { inline_width } else if notice_room >= size::TOOL { size::TOOL } else { 0.0 };
        if notice_width == 0.0 && package_width == 0.0 {
            return;
        }
        let both = notice_width > 0.0 && package_width > 0.0;
        let gap = if both { bar::NEXT } else { 0.0 };
        ui.set_cursor_screen_pos([edge - package_width - gap - notice_width, top]);

        let mut pressed = None;
        if inline {
            for (i, (notice, button)) in notices.iter().zip(&buttons).enumerate() {
                if i > 0 {
                    bar::next(ui);
                }
                if bar::centred(ui, size::BUTTON, || button.show(ui)) {
                    pressed = Some(notice.act);
                }
            }
        } else if notice_width > 0.0 {
            let open = Tool::new("bar-notices", Icon::More, "What waits on you", "Lists what there is no room for here").show(ui);
            button::fly_out(ui, "bar-notices-list", open, || {
                for n in &notices {
                    if MenuRow::new(&n.id, &n.words).does(&n.does).off(n.off).show(ui) {
                        pressed = Some(n.act);
                    }
                }
            });
        }
        if package_width > 0.0 {
            if both {
                bar::next(ui);
            }
            if worded {
                bar::said(ui, LABEL);
                bar::next(ui);
            }
            package_bar::saves_to(ui, app, package, actions);
        }
        match pressed {
            Some(Act::Reload) => {
                self.play.play.request(Request::Apply(Apply::Reload));
            }
            Some(Act::None) | None => {}
        }
    }

    fn notices(&self, app: &App) -> Vec<Notice> {
        let mut out = Vec::new();
        if let Some(build) = &app.pairing.package_build {
            let does = if build.asked { "The game starts with it when it is done" } else { "Play starts at once when it is done" };
            out.push(Notice {
                id: "bar-package-build".into(),
                words: build.line(),
                does: does.into(),
                off: Some("It is under way. Stop calls it off"),
                act: Act::None,
            });
        }
        let waiting = app.waiting_count();
        if waiting > 0 {
            out.push(Notice {
                id: "bar-reload".into(),
                words: format!("Reload map ({waiting})"),
                does: format!("{}: the game keeps the old map until then", package_bar::waiting_text(waiting)),
                off: (!self.play.play.displayed_link(app).paired).then_some("Needs a game running"),
                act: Act::Reload,
            });
        }
        out
    }
}

/// The last fifteen places, newest first. Keep the chain indices for jumps.
fn history_rows(ui: &Ui, app: &mut App) {
    let here = app.loaded_map().map(str::to_owned);
    let mut go = None;
    for (i, link) in app.frame.chain.links.iter().enumerate().rev().take(HISTORY) {
        let name = crumbs::own_name(link, here.as_deref()).map_or_else(|| chain::display_name(&link.address, here.as_deref()), str::to_owned);
        let row = MenuRow::new(&format!("history-{i}"), &name)
            .note(crate::ui::tags::history_view(link))
            .does(crumbs::kind_word(&link.address))
            .radio(app.frame.chain.cursor == Some(i))
            .show(ui);
        if row {
            go = Some(i);
        }
    }
    if let Some(i) = go {
        app.frame.chain.restore(Some(i));
    }
    menu::rule(ui);
    let only = app.frame.chain.links.len() < 2;
    if MenuRow::new("history-clear", "Clear history").does("Forgets every place but this one").off(only.then_some("There is only this one")).show(ui) {
        app.frame.chain.clear();
    }
}

/// The steps Undo (`undo`) or Redo takes, the next one first. How many to
/// take to get to the one picked.
fn step_rows(ui: &Ui, app: &App, undo: bool) -> Option<usize> {
    let mut count = None;
    let steps = app.edit_steps(undo, LISTED + 1);
    for (i, name) in steps.iter().take(LISTED).enumerate() {
        let does = match (undo, i) {
            (true, 0) => "Takes this step back".to_owned(),
            (false, 0) => "Does this step again".to_owned(),
            (true, _) => format!("Takes back {} steps, up to and with this one", i + 1),
            (false, _) => format!("Does {} steps again, up to and with this one", i + 1),
        };
        if MenuRow::new(&format!("step-{i}"), &shown(name)).does(&does).show(ui) {
            count = Some(i + 1);
        }
    }
    if steps.is_empty() {
        field::note(ui, if undo { "Nothing to undo" } else { "Nothing to redo" });
    } else if steps.len() > LISTED {
        field::note(ui, "Older steps come once these are taken");
    }
    count
}

/// A name as a row's words, which mark a letter with `&`.
fn shown(name: &str) -> String {
    name.replacen('&', "&&", 1)
}

/// The setup in the toolbar's words: `Slayer, 4 bots`.
fn setup_words(mode: &str, bots: u8) -> String {
    match bots {
        0 => mode.to_owned(),
        1 => format!("{mode}, 1 bot"),
        n => format!("{mode}, {n} bots"),
    }
}

fn setup_rows(ui: &Ui, app: &mut App, play: &mut Play, kept: &mut Setup, doc: &str) {
    let on = app.pairing.modes.launch_mode(doc);
    let mut picked = None;
    let opening = ui.is_window_appearing();
    let tip = Tip::new("Find a game type", "Shows only the game types with these words");
    field::search(ui, "bar-setup-find", tip, "Find a game type", &mut kept.find, TYPES);
    let typed = !kept.find.trim().is_empty();
    let enter = typed && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
    let types = crate::ui::play::launch_entries(&kept.find);
    let tall = types.len().clamp(1, TYPES_SHOWN) as f32 * size::dialog_row();
    touch::scroll(ui, "##bar-setup-types", [TYPES, tall], || {
        if types.is_empty() {
            field::note(ui, "None by that name");
        }
        for (at, entry) in types.into_iter().enumerate() {
            let now = entry.mode == on;
            let hit = MenuRow::new(&entry.mode.id(), &entry.label).does("Plays the level as this").radio(now).show(ui);
            if opening && now {
                ui.set_scroll_here_y(0.5);
            }
            if hit || (enter && at == 0) {
                picked = Some(entry.mode);
            }
        }
    });
    if enter && picked.is_some() {
        ui.close_current_popup();
    }
    menu::rule(ui);
    let files = kept.saved.get_or_insert_with(|| app.variants_files_typed().into_iter().map(|(name, path, _)| (name, path)).collect());
    let none = files.is_empty().then_some("No variant is saved yet: save one in Game types");
    menu::sub(ui, "bar-variants", "Saved variants", "The variants in your game-variants folder", none, || {
        for (name, path) in files.iter() {
            let mode = Mode::Variant(path.clone());
            if MenuRow::new(&path.to_string_lossy(), name).does("Plays the level as this variant").radio(mode == on).show(ui) {
                picked = Some(mode);
            }
        }
    });
    if let Some(mode) = picked {
        app.pairing.modes.set(doc, mode);
    }
    let count = play.bots.map_or(0, |b| b.count);
    let skill = play.bots.map_or(Difficulty::default(), |b| b.difficulty);
    menu::sub(ui, "bar-bots", "Bots", "How many bots play, hosted on this Mac only", None, || {
        for n in 0..=15u8 {
            let words = if n == 0 { "None".to_owned() } else { n.to_string() };
            if MenuRow::new(&format!("bots-{n}"), &words).does("Bots in the game from its next start").radio(n == count).show(ui) {
                play.bots = Bots::new(n, skill).ok();
            }
        }
    });
    menu::sub(ui, "bar-skill", "How well they play", "The bots' skill", (count == 0).then_some("Add a bot first"), || {
        for d in Difficulty::ALL {
            if MenuRow::new(d.label(), d.label()).does("Mixed is Normal, Heroic and Easy in turn").radio(d == skill).show(ui) {
                play.bots = Bots::new(count, d).ok();
            }
        }
    });
    menu::rule(ui);
    if MenuRow::new("bar-loadout", "Sandbox and loadout").does("The rules and weapons it plays with, and what each player starts with").show(ui) {
        let _ = app.dialog_set("play-setup", true, &serde_json::Value::Null, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::game_setup::{SetupAction, skulls::SkullsEdit};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Press, Step};

    /// Held, Undo lists its steps; the second one takes two back. Redo has
    /// them after that, and Open its levels.
    #[test]
    fn undo_redo_and_open_hold_their_lists() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1400.0, 900.0], 1.0) else { return };
        let mut app = App::new();
        app.open_page("skulls").unwrap();
        for index in [10, 11, 12] {
            app.dispatch(Action::GameSetup(SetupAction::Skulls(SkullsEdit::Switch { index, on: true })));
        }
        h.frames(&mut app, 4).unwrap();
        let click = |h: &mut Headless, app: &mut App, at: &str, with| {
            h.step(app, &Step::Click(at.into(), with)).unwrap();
            h.frames(app, 4).unwrap();
        };
        click(&mut h, &mut app, "##studio-bar>##bar-undo", Press::Right);
        assert!(h.scene.find("###menu-step-2").is_ok() && h.scene.find("###menu-step-3").is_err());
        click(&mut h, &mut app, "###menu-step-1", Press::Left);
        assert_eq!(app.game_setup.skulls.set.on.len(), 1);
        assert!(h.scene.find("###menu-step-0").is_err(), "a pick closes the list");
        click(&mut h, &mut app, "##studio-bar>##bar-redo", Press::Right);
        click(&mut h, &mut app, "###menu-step-0", Press::Left);
        assert_eq!(app.game_setup.skulls.set.on.len(), 2);
        assert_eq!((app.edit_steps(true, 9).len(), app.edit_steps(false, 9).len()), (2, 1));
        let front = app.front_page();
        click(&mut h, &mut app, "##studio-bar>##bar-maps", Press::Right);
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        assert_eq!(app.front_page(), front);
    }

    #[test]
    fn new_and_open_offer_the_file_menu_and_keep_the_document() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 600.0], 1.0) else { return };
        let mut app = App::new();
        h.frames(&mut app, 4).unwrap();
        let front = app.front_page();
        h.scene.find("###bar-writes").expect("the save destination stays in reach");
        h.step(&mut app, &Step::Click("##bar-more-game".into(), Press::Left)).unwrap();
        h.scene.find("###bar-play-on").expect("device picker in the compact toolbar");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        let click = |h: &mut Headless, app: &mut App, id: &str, press| {
            h.step(app, &Step::Click(id.into(), press)).unwrap();
            h.frames(app, 3).unwrap();
        };
        let close = |h: &mut Headless, app: &mut App| {
            h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
            h.frames(app, 3).unwrap();
            assert_eq!(app.front_page(), front);
        };
        let new = "##studio-bar>##bar-new";
        let open = "##studio-bar>##bar-maps";
        click(&mut h, &mut app, new, Press::Left);
        h.scene.find("##new-map-name").expect("New opens the level form directly");
        close(&mut h, &mut app);
        click(&mut h, &mut app, new, Press::Right);
        h.scene.find("###menu-new-map").unwrap();
        assert!(app.dialogs.new_map.is_none());
        click(&mut h, &mut app, "###menu-new-asset", Press::Left);
        assert_eq!(app.dialogs.new_map.as_ref().unwrap().route, 2);
        h.scene.find("###new-kind-2").expect("Picture in the same dialog");
        close(&mut h, &mut app);
        click(&mut h, &mut app, open, Press::Left);
        h.scene.find("###open-browse").expect("Open goes straight to the picker");
        close(&mut h, &mut app);
        click(&mut h, &mut app, open, Press::Right);
        for id in ["maps", "open-source", "open-folder", "open-package"] {
            h.scene.find(&format!("###menu-{id}")).unwrap();
        }
        click(&mut h, &mut app, "###menu-maps", Press::Left);
        h.scene.find("###open-browse").expect("File > Open a level uses the same picker");
        assert!(app.dialog_open("scenarios"));
        assert_eq!(app.front_page(), front);
    }

    #[test]
    fn the_setup_reads_as_the_toolbar_says_it() {
        assert_eq!(setup_words("Slayer", 0), "Slayer");
        assert_eq!(setup_words("Slayer", 1), "Slayer, 1 bot");
        assert_eq!(setup_words("Slayer", 4), "Slayer, 4 bots");
    }

    /// Clearing keeps the place in front, so nothing on screen changes.
    #[test]
    fn a_cleared_history_keeps_the_place_in_front() {
        let mut app = App::new();
        for page in ["games", "strings", "fonts", "controls"] {
            app.open_page(page).unwrap();
        }
        let front = app.front_page();
        app.frame.chain.clear();
        assert_eq!(app.front_page(), front);
        assert!(app.frame.chain.links.len() <= 1);
    }
}
