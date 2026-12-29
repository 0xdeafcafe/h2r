//! The Game panel and the controls shared with the bar and Game menu.

pub(in crate::ui) mod changes;
mod roster;
pub(in crate::ui) mod connect;
mod lab;
pub(super) mod launch_options;
mod level;
mod loading;
mod recovery;
pub(super) mod possession;
mod toasts;
mod waiting;

use crate::ui::kit::pane;
use crate::ui::kit::words::{self, paragraph};
use std::path::PathBuf;

use agent_proto::debug::View;
use dear_imgui_rs::{Key, Ui};

use crate::app::commands::menu_bar::WindowItem;
use crate::app::{Action, App};
use crate::app::world::Source;
use crate::play::pair::Request;
use crate::play::{self, LinkState, LinkView, Play, Spawn, launch, phase_label};
use crate::theme::{self, icon};
use crate::ui::kit::button::{Button, ButtonKind};
use crate::ui::kit::dialog::{Dialog, Foot};
use crate::ui::kit::layout::{Area, Len, column, solve};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::tips::{self, Bound};
use crate::viewport::{Gpu, ViewportView};

use super::game_view::GameViewUi;
use super::rebuild::{self, RebuildUi};

/// The shortcut table's row for the key of the cursor's spot (`walk_key`).
const PLAYER_HERE: &str = "Put the player under the cursor (a game running)";
const LINK_POPUP: &str = "##game-link-popup";
/// The footer's hint over the World with no tool armed.
const WORLD_HINT: &str = "RMB look and fly · Alt+LMB orbit · MMB drag pan, click for actions · Shift+A add · G R S transform";

/// How many bots a round to watch has where none were picked.
const WATCHED: u8 = 4;

/// **Launch**'s rows for `search` (by name, any case): every mode but the
/// map's default, which is no normal game of its own.
pub(crate) fn launch_entries(search: &str) -> Vec<crate::play::mode::Entry> {
    let needle = search.trim().to_lowercase();
    crate::play::mode::Mode::catalogue()
        .into_iter()
        .filter(|e| e.mode != crate::play::mode::Mode::Default)
        .filter(|e| needle.is_empty() || e.label.to_lowercase().contains(&needle) || e.group.to_lowercase().contains(&needle))
        .collect()
}

/// The World's line while the game asked for in Play is not
/// shown: why it ended or did not start, the restart under way, or the
/// level being prepared (`PlayUi::world_note`).
pub(crate) fn render_wait_line(app: &App, restarting: bool, level: &str) -> String {
    if let Some(why) = &app.pairing.start_failure {
        return why.clone();
    }
    match (&app.pairing.exited, restarting) {
        (Some(e), true) => format!("{}. Restarting\u{2026}", e.why.trim_end_matches('.')),
        _ => play::preparing(level),
    }
}

/// The World's card for a view with no level the game can run
/// (`PlayUi::world_note`): its glyph, words and the one action, as
/// (label, id, what it does).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoLevelCard {
    pub glyph: &'static str,
    pub title: String,
    pub hint: String,
    pub action: Option<(&'static str, &'static str, &'static str)>,
}

/// The card for an open Halo 1 map read from its source and the way to
/// its live view (`App::halo1_way`), or for a view with neither
/// (docs/apps/studio/frame-world.md, "A Halo 1 map read from its source").
pub(crate) fn no_level_card(app: &App, way: Option<&(String, crate::app::world::Halo1Way)>) -> NoLevelCard {
    use crate::app::world::Halo1Way;
    let Some((stem, way)) = way else {
        return NoLevelCard {
            glyph: icon::MAP,
            title: "No level to show".into(),
            hint: "This view holds no level the game can run. Open a level to see it here.".into(),
            action: None,
        };
    };
    let name = app.name_of_map(stem);
    let card = |title: String, hint: &str, action| NoLevelCard { glyph: icon::DISC, title, hint: hint.into(), action };
    match way {
        Halo1Way::Open => card(
            format!("{name}: read only"),
            "Halo 1 maps are read from the disc here. The live view plays the imported level, where the map edits too.",
            Some(("Open imported level", "world-h1-open", "Opens the level as it was imported, to play and to edit")),
        ),
        Halo1Way::Importing => card(
            format!("{name}: importing"),
            "The live view plays the imported level. Open it from here when the import ends.",
            Some(("Show Games", "world-h1-imports", "Shows how far the import has got")),
        ),
        Halo1Way::Import => card(
            format!("{name}: read only"),
            "Halo 1 maps are read from the disc here. Import Halo 1 to see this map in the live view and edit it.",
            Some(("Import Halo 1", "world-h1-import", "Starts the import, from the Halo 1 disc")),
        ),
        Halo1Way::NoSource => card(
            format!("{name}: read only"),
            "The live view plays imported Halo 1 levels. Put the Halo 1 disc in the content folder to import it.",
            None,
        ),
    }
}

/// The card's action for the open Halo 1 map: open its imported level,
/// show the import under way, or start the import.
fn follow_halo1_way(app: &mut App, stem: &str, way: &crate::app::world::Halo1Way) {
    use crate::app::world::Halo1Way;
    use h1_store::key::Game;
    match way {
        Halo1Way::Open => app.dispatch(crate::app::Action::OpenStoreLevel { game: Game::Halo1, map: stem.to_owned() }),
        Halo1Way::Importing => app.imports_show(true, Some(Game::Halo1)),
        Halo1Way::Import => match app.imports_convert(Game::Halo1, None, Some(stem), false) {
            Ok(_) => app.imports_show(true, Some(Game::Halo1)),
            Err(why) => app.error(why),
        },
        Halo1Way::NoSource => {}
    }
}

/// **You**: the player at this machine, from the sample the picture has.
/// Who you are in the running level, and who and what is near you to be or to
/// drive (docs/apps/studio/editor-play.md, "Get in or take over").
fn who_you_are(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    use crate::play::possession::{Op, off};
    use crate::ui::kit::{field::Combo, form::Property, tips::Tip};
    let state = &app.pairing.possession;
    let shown = state.label().unwrap_or("Yourself").to_owned();
    let why = off(app);
    let tip = Tip::new("You are", "The vehicles and characters near you, to drive one or be one. Escape gives it back");
    Property { id: "game-possess", tip, off: why.as_deref(), fixed: true, ..Default::default() }.show(ui, |width, _| {
        Combo::new("game-possess-who", tip, &shown, width).off(why.as_deref()).list(ui, || {
            if ui.is_window_appearing() && !app.pairing.possession.busy() {
                possession::send(app, Op::Refresh);
            }
            possession::rows(ui, app, actions);
        });
    });
}

fn you_details(ui: &Ui, you: &play::live_object::LiveObject) {
    use crate::ui::kit::{field::Shown, form::Property, tips::Tip, tokens};
    let fact = |id: &str, name: &str, help: &str, text: &str| {
        let tip = Tip::new(name, help);
        Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
            Shown { ink: tokens::TEXT, ..Shown::new(id, tip, text, width) }.show(ui);
        });
    };
    let leaf = |name: &Option<String>| name.as_deref().map_or("Nothing", |n| n.rsplit('\\').next().unwrap_or(n)).to_owned();
    let percent = |part: f32| format!("{:.0}%", part * 100.0);
    fact("you-health", "Health", "What is left of your health", &percent(you.body));
    fact("you-shield", "Shield", "What is left of your shield", &percent(you.shield));
    fact("you-holding", "Holding", "The weapon in your hands", &leaf(&you.holds));
    if let Some([x, y, z]) = you.position {
        fact("you-position", "Position", "Where you stand in the level", &format!("{x:.2}  {y:.2}  {z:.2}"));
    }
    fact("you-riding", "Riding", "The vehicle you are in", &leaf(&you.on));
    if you.stale {
        pane::inset(ui, ui.content_region_avail()[0], |w| paragraph(ui, "The game has stopped sending. This is the last it said.", t::DIM, w));
    }
}

/// **Try things**: what the game itself can be told while you play. A game
/// ick did not start keeps its own rules.
fn try_details(ui: &Ui, app: &mut App, own: bool) {
    use crate::play::inspect::{Ask, SPEEDS};
    use crate::ui::kit::{field::Combo, form::Property, tips::Tip};
    let state = &mut app.pairing.inspect;
    if state.tries.is_none() && !state.tries_asked && !state.asks.contains(&Ask::Tries) {
        state.asks.push(Ask::Tries);
    }
    let theirs = (!own).then_some("Only a game ick started can be changed");
    let tries = state.tries.clone();
    for (i, id, name, does) in [
        (0, "try-unhurt", "Can\u{2019}t be hurt", "Nothing takes your health or shield"),
        (1, "try-ammo", "Endless ammo", "Your weapons never run out"),
    ] {
        let tried = tries.as_ref().map(|t| &t[i]);
        let off = theirs
            .or_else(|| tried.is_none().then_some("Waiting for the game to say"))
            .or_else(|| tried.and_then(|t| t.refused.as_deref()));
        let mut on = tried.is_some_and(|t| t.on);
        if (Property { id, tip: Tip::new(name, does), off, ..Default::default() }).tick(ui, &mut on) {
            state.asks.push(Ask::Try(i, on));
        }
    }
    let tip = Tip::new("Speed", "How fast the game goes by");
    let speeds = SPEEDS.map(|(_, speed)| format!("{speed:.2}\u{d7}"));
    let speeds = speeds.each_ref().map(String::as_str);
    let now = state.speed.min(SPEEDS.len() - 1);
    let mut picked = None;
    Property { id: "try-speed", tip, off: theirs, ..Default::default() }.show(ui, |width, _| {
        picked = Combo::new("try-speeds", tip, speeds[now], width).off(theirs).choose(ui, &speeds, now);
    });
    if let Some(i) = picked.filter(|i| *i != now) {
        state.asks.push(Ask::Speed(i));
    }
    if let Some(why) = &state.tries_note {
        pane::inset(ui, ui.content_region_avail()[0], |w| paragraph(ui, why, t::DIM, w));
    }
}

/// How long the game has run at `tick`, of which it has 60 a second.
fn played(tick: u64) -> String {
    let seconds = tick / 60;
    format!("{}:{:02} in", seconds / 60, seconds % 60)
}

struct GameSections {
    playing: bool,
    you: bool,
    tries: bool,
    bots: bool,
    next: bool,
    during: bool,
    stop: bool,
    build: bool,
    player: bool,
    advanced: bool,
}

pub struct PlayUi {
    sections: GameSections,
    pub play: Play,
    step_ticks: i32,
    next_start: launch_options::Picker,
    pub game_view: GameViewUi,
    /// The renderer's own picture of the level (`play::level_view`).
    pub level_view: GameViewUi,
    /// The picture made for the half that rests is not what it will settle
    /// on ([`Self::resting_picture`]).
    rest_unfinished: bool,
    /// **Details** is open over it.
    level_details: bool,
    level_game: bool,
    preview_kind: Option<(u64, map::CacheType)>,
    /// The World source last taken up from or written to `App::frame`.
    world_seen: Source,

    /// **Pair over lab**'s fields.
    lab: lab::LabPair,
    /// Native file dialogs (**Locate h2...**). Off in
    /// headless renders and tests.
    pub dialogs: bool,
    /// Open the game link menu on the next frame: `Fix::PairGame`
    /// asks for it where no button was pressed (a key, the agent API).
    pub open_link_menu: bool,
    connection: connect::Connection,
    pub(super) director_requested: bool,
}

impl Default for PlayUi {
    fn default() -> Self {
        Self {
            sections: GameSections {
                playing: true, you: true, tries: true, bots: true, next: true, during: true, stop: true, build: true, player: false, advanced: false,
            },
            play: Play::discovering(),
            step_ticks: 1,
            next_start: Default::default(),
            game_view: GameViewUi::default(),
            level_view: GameViewUi::default(),
            rest_unfinished: false,
            level_details: false,
            level_game: false,
            preview_kind: None,
            world_seen: Source::Draft,

            lab: Default::default(),
            dialogs: true,
            open_link_menu: false,
            connection: Default::default(),
            director_requested: false,
        }
    }
}

/// The keyboard state the game's keys read (`PlayUi::shortcuts`).
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    /// A text field has the keys.
    typing: bool,
    /// A menu or a dialog is open.
    popup: bool,
    shift: bool,
    alt: bool,
    /// Cmd or Ctrl.
    cmd: bool,
}

/// What a press of the game's keys asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayKey {
    /// Switch Edit and Play; `here` puts the Spartan at the camera.
    Mode { here: bool },
    Play,
    Stop,
}

/// The row of the shortcut table that pauses and goes on.
pub(super) const PAUSE: &str = "Pause or resume the game";

/// The row that stops the game.
pub(super) const STOP: &str = "Stop the game";

/// How the game stands for F6 and every Pause and Resume.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Clock {
    /// It is ick's own game, and its simulation can be stopped in place,
    /// is stopped so, or is held at rest on the open level.
    own: bool,
    playing: bool,
    /// The game's own session is what can be paused or run on, and is
    /// paused.
    session: bool,
    paused: bool,
}

/// The one request F6 and every Pause and Resume makes, or none where the
/// game cannot do it. `here` puts the player's character at the camera,
/// which only ick's own game does.
fn pause_request(clock: Clock, here: bool) -> Option<Request> {
    if clock.own {
        return Some(Request::Mode { play: !clock.playing, here: here && !clock.playing });
    }
    (clock.session && !here).then_some(if clock.paused { Request::Resume } else { Request::Pause })
}

/// The one request a press of F6 or F5 makes, or none. With Shift, F6
/// resumes with the Spartan at the camera.
fn play_key(held: Held, f6: bool, f5: bool) -> Option<PlayKey> {
    if held.typing || held.popup || held.cmd || held.alt {
        return None;
    }
    if f6 {
        return Some(PlayKey::Mode { here: held.shift });
    }
    if f5 {
        return Some(if held.shift { PlayKey::Stop } else { PlayKey::Play });
    }
    None
}

/// Camera and input controls for the detached picture.
pub(super) fn play_picture_controls(ui: &Ui, app: &mut App, cameras: bool) {
    use crate::play::camera::Mode;
    use crate::ui::kit::{bar, tabs};
    let captured = app.pairing.input.captured();
    if cameras {
        let current = app.pairing.view.mode();
        let on = Mode::PLAY.iter().position(|&mode| mode == current).unwrap_or(1);
        let labels = Mode::PLAY.map(Mode::label);
        let tips = Mode::PLAY.map(Mode::does);
        let off = captured.then_some(super::game_view::CAPTURED_REASON);
        if let Some(choice) = tabs::segmented_all(ui, &labels, &tips, &[off; 2], "play-camera", on) {
            super::game_view::choose_play_camera(app, Mode::PLAY[choice]);
        }
        bar::next(ui);
    }
    let ways = [
        Button::new("play-picture-capture", "Take controls", "Plays the game through the Spartan's camera"),
        Button::new("play-picture-capture", "Release controls", "Gives the keyboard, mouse and controller back to ick"),
    ];
    // As wide for either word.
    let width = ways[0].natural(ui).max(ways[1].natural(ui));
    let [take, release] = ways;
    if (if captured { release } else { take }).width(width).show(ui) {
        if captured {
            app.pairing.input.request_release();
        } else {
            if cameras {
                super::game_view::choose_play_camera(app, Mode::Player);
            }
            app.pairing.input.request_capture();
        }
    }
}

/// The round's settings belong beside the picture.
pub(super) fn game_pane(cx: &mut crate::ui::shell::Cx<'_, '_>) {
    use crate::ui::kit::{button, tips::Tip};
    let ui = cx.ui;
    Area::here(ui, cx.room).scroll(ui, "##round-game", |pane| {
        let play = &mut cx.studio.play;
        let view = play.play.displayed_link(cx.app);
        pane.put(|_| play.game_details(ui, cx.app, &view, cx.actions, &mut cx.studio.rebuild));
        if play.sections.advanced && let Some(game) = crate::pads::shared(cx.app) {
            for (id, name, on) in [
                ("view-pad-camera", "Controller flies the camera", !game),
                ("view-pad-game", "Controller plays the game", game),
            ] {
                pane.put(|_| {
                    if button::radio(ui, id, &Tip::new(name, "Menu or Options switches the controller between Studio and the game"), on, false, None) {
                        cx.actions.push(crate::app::Action::HandOverController);
                    }
                });
            }
        }
    });
}

impl PlayUi {
    pub fn update(&mut self, app: &mut App) {
        self.play.update(app);
        app.follow_play();
        app.poll_simulation();
        app.apart_tick(std::time::Instant::now());
    }

    /// The game's keys (`app::shortcuts`, the Play rows): F5 does what the
    /// Play button says, Shift+F5 stops the game or calls off what is on its
    /// way, F6 switches Edit and Play (`play::mode_switch`) and Shift+F6
    /// resumes with the Spartan at the camera. None runs while a text field has the keys or a menu
    /// or a dialog is open: the dialog owns the keyboard, as it does for
    /// the shell's level rows.
    pub fn shortcuts(&mut self, ui: &Ui, app: &mut App) {
        if app.pairing.input.captured() {
            return;
        }
        let io = ui.io();
        let held = Held {
            typing: io.want_text_input(),
            popup: ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP),
            shift: io.key_shift(),
            alt: io.key_alt(),
            cmd: io.key_ctrl() || io.key_super(),
        };
        let f6 = ui.is_key_pressed_with_repeat(Key::F6, false);
        let f5 = ui.is_key_pressed_with_repeat(Key::F5, false);
        match play_key(held, f6, f5) {
            Some(PlayKey::Mode { here }) => self.pause_or_resume(app, here),
            // With a script held on the Scripts page, F5 lets it carry on.
            Some(PlayKey::Play) if app.front_page() == crate::app::shell::Page::Scripts && app.scripts.live.threads.iter().any(|t| t.held) => {}
            // As the button: the way that was picked, where Play goes.
            Some(PlayKey::Play) => app.window_menus.queued.push(WindowItem::Play),
            Some(PlayKey::Stop) if app.devices.target_busy() => app.window_menus.queued.push(WindowItem::Stop),
            Some(PlayKey::Stop) => self.play.request(Request::Stop),
            None => {}
        }
    }

    /// What F6, the Game window's button and the menus' Pause and Resume ask
    /// for now. None where the game cannot do it: `view.controls` says why.
    pub(super) fn pause_ask(&self, app: &App, view: &LinkView, here: bool) -> Option<Request> {
        let at_rest = app.pairing.held
            && view.paired
            && view.own.is_some()
            && matches!(app.game_at(), crate::app::world::GameAt::Here);
        let clock = Clock {
            own: self.play.can_pause_sim(app) || self.play.sim_paused() || at_rest,
            playing: self.play.is_playing(app),
            session: view.paired && view.controls.can_toggle_pause(view.paused),
            paused: view.paused,
        };
        pause_request(clock, here)
    }

    pub(super) fn pause_or_resume(&mut self, app: &App, here: bool) {
        let view = self.play.displayed_link(app);
        if let Some(request) = self.pause_ask(app, &view, here) {
            self.play.request(request);
        }
    }

    /// The game's menu, over the status bar with its lower right corner at
    /// `anchor`, and the question a playtest asks.
    pub(super) fn session_menu(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool, anchor: [f32; 2]) {
        let clicked = clicked || std::mem::take(&mut self.open_link_menu);
        self.link_popup(ui, app, view, clicked, anchor);
        self.connection_menu(ui, app, view);
        self.lab_dialog(ui, app, view);
        const ASK: &str = "Playtest";
        let mut want = app.pairing.prompt.is_some();
        Dialog::new(ASK).show(ui, &mut want, |d| {
            let Some(prompt) = app.pairing.prompt.clone() else { return true };
            let (message, yes, no, alternative, [yes_does, no_does]) = match prompt.ask {
                play::playtest::Ask::Send => (
                    "Send your edits to the live view?", "Send edits".into(), "Cancel".into(), "cancel",
                    ["Puts what you changed here into the running game", "Leaves the game as it is. Your edits stay here"],
                ),
                play::playtest::Ask::Load => (
                    "The engine is running another map.",
                    format!("Load {} in the live view", app.loaded_map().unwrap_or("map")),
                    format!("Open {} here", self.play.map().unwrap_or("map")),
                    "open",
                    ["Moves the running game to the map that is open here", "Opens the map the game is on, in place of this one"],
                ),
            };
            d.body(|| d.ask(message, ""));
            let confirm = Button::new("play-confirm", &yes, yes_does).tone(crate::ui::kit::button::Tone::Primary);
            let other = Button::new("play-other", &no, no_does);
            let cancel = Button::new("play-cancel", "Cancel", "Leaves both maps as they are");
            let answer = if alternative == "cancel" {
                d.buttons(&[(Foot::Does, confirm), (Foot::Leaves, other)])
            } else {
                d.buttons(&[(Foot::Does, confirm), (Foot::Other, other), (Foot::Leaves, cancel)])
            };
            let choice = match answer {
                Some(Foot::Does) => prompt.ask.name(),
                Some(Foot::Other) => alternative,
                Some(Foot::Leaves) => "cancel",
                None => return false,
            };
            self.play.request(Request::PlayAnswer(prompt, choice.into()));
            true
        });
    }

    fn link_popup(&mut self, ui: &Ui, app: &mut App, view: &LinkView, clicked: bool, anchor: [f32; 2]) {
        if clicked {
            ui.open_popup(LINK_POPUP);
        }
        if ui.is_popup_open(LINK_POPUP) {
            crate::ui::kit::popup_anchor::next_over_right(anchor);
        }
        let Some(_popup) = crate::ui::kit::popup_anchor::begin_placed(ui, LINK_POPUP) else {
            return;
        };
        use crate::ui::kit::menu::rich::MenuItem;
        use crate::ui::kit::menu::rich::MenuRow;
        #[derive(Clone, Copy)]
        enum Session {
            Director,
            Stop,
            Pause,
            Step,
            Aim,
            MovePicture,
        }
        let held = app.pairing.held;
        let mut rows: Vec<MenuRow<Session>> = Vec::new();
        // The session's own controls first: End and Pause or Resume.
        if view.can_stop {
            let (title, explain) = if held {
                ("Stop preview", "Let go of the held preview and close the live view")
            } else {
                ("End", "Stop the game and go back to editing")
            };
            rows.push(MenuItem::new(Session::Stop, "session-stop", icon::STOP, title, explain).row());
        }
        if !held && view.controls.can_toggle_pause(view.paused) {
            rows.push(if view.paused {
                MenuItem::new(Session::Pause, "session-resume", icon::PLAY, "Resume", "Let the game run on from here").row()
            } else {
                MenuItem::new(Session::Pause, "session-pause", icon::FOCUS, "Pause", "Freeze the game to look around and edit").row()
            });
        }
        let first_others = rows.len();
        rows.push(MenuItem::new(Session::Director, "session-director", icon::CROSSHAIR, "Director",
            "Open manual controls. Incursion starts automatically in the game.").row());
        // Offer the move once World has a frame. A detached window can
        // always be brought back, including during a reconnect.
        if app.game_window.hosted() && (app.game_window.popped() || self.show_engine_picture(app)) {
            let (glyph, label, hint) = if app.game_window.popped() {
                (icon::UNDO, "Snap back", "Return the game picture to World")
            } else {
                (icon::MAXIMIZE, "Move game to window", "Keep the game in view while you edit another tab")
            };
            rows.push(MenuItem::new(Session::MovePicture, "session-window", glyph, label, hint).row());
        }
        if view.step.refusal().is_none() {
            rows.push(
                MenuItem::new(Session::Step, "session-step", icon::SKIP_FORWARD, "Step simulation", "Run a few ticks, then pause again").row(),
            );
        }
        // An engine build that cannot stream live objects has no aim row to grey.
        if view.paired && view.can_sample {
            let can_aim = crate::play::Play::can_aim_select(app);
            rows.push(
                MenuItem::new(Session::Aim, "session-aim", icon::CROSSHAIR, "Select what the player aims at", "A click in the live view picks what the crosshair is on")
                    .checked(app.pairing.selection.enabled)
                    .off((!can_aim).then_some("Waits for the live view of this scenario"))
                    .row(),
            );
        }
        // A rule between the session's controls and the other items.
        if first_others > 0 && first_others < rows.len() {
            rows.insert(first_others, MenuRow::Rule);
        }
        match crate::ui::kit::menu::rich::rich_rows(ui, &rows, false) {
            Some(Session::Director) => {
                self.director_requested = true;
                ui.close_current_popup();
            }
            Some(Session::Stop) => {
                app.pairing.input.request_release();
                self.play.request(Request::Stop);
            }
            Some(Session::Pause) => self.pause_or_resume(app, false),
            Some(Session::Step) => self.step_by(app.pairing.inspect.step_ticks()),
            Some(Session::MovePicture) => {
                if let Err(why) = app.game_window.toggle() {
                    app.error(why);
                }
            }
            Some(Session::Aim) => {
                let enabled = app.pairing.selection.enabled;
                if let Err(why) = crate::play::Play::set_aim_select(app, !enabled) {
                    app.error(why);
                }
            }
            None => {}
        }
        if view.paired {
            self.edit_switch(ui, view);
        }

        match &view.state {
            LinkState::Connecting | LinkState::Reconnecting { .. } | LinkState::Waiting { .. } if tips::told(ui, Button::from_label("Cancel", ButtonKind::Ghost).show(ui), "Stops looking for the game") => {
                self.play.request(Request::Unpair);
                ui.close_current_popup();
            }
            LinkState::OtherMap { game, .. } if Button::from_label(&format!("Open {game}"), ButtonKind::Secondary).show(ui) => {
                self.play.open_game_map(app);
                ui.close_current_popup();
            }
            _ => {}
        }
        self.game_pairing(ui, view);

        for note in view.notes.iter() {
            words::wrapped(ui, &note.line);
            if let Some(tip) = &note.tip {
                tips::says(ui, tip);
            }
            if note.kind == play::notes::NoteKind::Timeout && tips::told(ui, Button::from_label("Retry", ButtonKind::Secondary).show(ui), "Asks the game again") {
                self.play.retry_presence();
            }
        }
    }

    pub fn edit_switch(&mut self, ui: &Ui, view: &LinkView) {
        let _disabled = crate::ui::kit::touch::disabled::off_if(ui, !view.state.can_edit(), "Needs a game running with the level ready");
        let on = self.play.live_edits;
        if crate::ui::kit::button::switch(ui, "Send edits to game", "edit-switch", on) {
            self.play.request(Request::Edit(!on));
        }
        tips::says(ui, if on {
            "Stops sending. The game keeps what it has"
        } else {
            "Puts each edit into the running game as you make it"
        });
    }

    pub fn step(&mut self) {
        self.play.request(Request::Step(self.step_ticks as u64));
    }

    /// Step the strip's size of ticks (`play::inspect::STEPS`).
    pub fn step_by(&mut self, ticks: u64) {
        self.play.request(Request::Step(ticks));
    }

    /// The World draws the game's picture (`World`'s Game source asked).
    /// Popped out, the Game window comes to the front instead: F5 and
    /// Play go to the surface showing the picture.
    pub(super) fn focus_level_game(&mut self, app: &mut App) {
        self.level_game = true;
        app.frame.world.asked = Source::Game;
        self.world_seen = Source::Game;
        app.game_window.raise();
    }

    /// **Walk here**: the Spartan at `at` (else the camera's position)
    /// in the game at rest, its simulation mounted; the World shows his view.
    pub(super) fn walk_here(&mut self, app: &mut App, at: Option<scenario_edit::geometry::Vec3>) {
        use crate::app::bsp_areas::{AreaAction, AreaMode};
        if app.areas.mode == AreaMode::Geometry {
            app.dispatch(crate::app::Action::Area(AreaAction::Mode(AreaMode::Objects)));
        }
        self.focus_level_game(app);
        app.pairing.start_failure = None;
        self.play.request(Request::WalkHere(at));
    }

    /// Why nobody can be put where the camera is.
    pub(super) fn walk_off(&self, app: &App) -> Option<&'static str> {
        let view = self.play.displayed_link(app);
        let held = app.pairing.held && view.paired && matches!(app.game_at(), crate::app::world::GameAt::Here);
        if app.session.map_name().is_none() {
            Some("Open a level first")
        } else if view.game_never {
            Some(play::pair::GAME_NEVER)
        } else {
            (!held && !view.play_waits).then_some("Wait until the live view of the level is ready")
        }
    }

    /// **Launch**: a fresh start of the level as a normal game in
    /// `variant` (a multiplayer game type's text; none for a campaign
    /// mission from its start), on the Spartan's camera.
    fn launch(&mut self, app: &mut App, variant: Option<String>) {
        self.launch_as(app, Request::Launch(variant));
    }

    /// Whether the open level is a campaign mission.
    pub(super) fn campaign(&mut self, app: &App) -> bool {
        let revision = app.session.world_rev();
        if self.preview_kind.is_none_or(|(seen, _)| seen != revision) {
            let kind = app.session.source().and_then(|source| source.open().ok())
                .map_or(map::CacheType::Unknown(u32::MAX), |source| source.header().cache_type);
            self.preview_kind = Some((revision, kind));
        }
        self.preview_kind.is_some_and(|(_, kind)| kind == map::CacheType::Campaign)
    }

    /// **Play a round**: a mission from its start, any other level in the
    /// game type picked beside Play. Whether it was asked for.
    pub(super) fn launch_chosen(&mut self, app: &mut App) -> bool {
        let Some(document) = app.session.map_name().map(str::to_owned) else { return false };
        if self.campaign(app) {
            self.launch(app, None);
            return true;
        }
        match app.pairing.modes.launch_mode(&document).variant_text() {
            Ok(text) => self.launch(app, text),
            Err(why) => {
                app.error(format!("Launch: {why}"));
                return false;
            }
        }
        true
    }

    /// **Watch the bots**: the same round, seen with the free camera. It has
    /// bots, for there is nothing to watch without.
    pub(super) fn launch_watched(&mut self, app: &mut App) {
        if self.play.bots.is_none_or(|bots| bots.count == 0) {
            self.play.bots = boot::editor_bots::Request::new(WATCHED, Default::default()).ok();
        }
        app.pairing.watch_next = self.launch_chosen(app);
    }

    /// Start the level in Forge, with the open map variant of it.
    pub(super) fn launch_forge(&mut self, app: &mut App) {
        self.launch_as(app, Request::StartOwnForge);
    }

    /// The World shows the level's game, and `start` is asked for.
    fn launch_as(&mut self, app: &mut App, start: Request) {
        use crate::app::bsp_areas::{AreaAction, AreaMode};
        if app.areas.mode == AreaMode::Geometry {
            app.dispatch(crate::app::Action::Area(AreaAction::Mode(AreaMode::Objects)));
        }
        self.focus_level_game(app);
        app.pairing.watch_next = false;
        self.play.request(start);
    }

    /// **Walk here** as F5 and the button do it: into the game at rest on
    /// the level or on its way there, else into one that is started.
    pub(super) fn play_shortcut(&mut self, app: &mut App) {
        let view = self.play.displayed_link(app);
        let held = app.pairing.held && view.paired && matches!(app.game_at(), crate::app::world::GameAt::Here);
        if held || view.play_waits {
            self.walk_here(app, None);
        } else {
            app.pairing.hold_next = false;
            self.play.request(Request::Play);
        }
    }

    #[cfg(test)]
    pub(super) fn level_game_visible(&self) -> bool {
        self.level_game
    }

    /// Keep a menu, a different level, a load or a stale frame out of the
    /// scenario canvas: the game's picture shows only while somebody plays
    /// (`Play::game_has_the_world`), and only from its first frame in the
    /// level (`play::world_cut`); until then the canvas keeps ick's own
    /// picture or its waiting line (docs/apps/studio/game-view.md, "No
    /// loading screens").
    pub(super) fn show_engine_picture(&self, app: &App) -> bool {
        self.level_game
            && !app.game_window.popped()
            && matches!(app.game_at(), crate::app::world::GameAt::Here)
            && self.play.displayed_link(app).paired
            && app
                .pairing
                .picture
                .as_ref()
                .and_then(|p| p.frame())
                .is_some_and(|f| self.play.world_cut.shows(f.present))
            && self.play.game_has_the_world(app)
            // ick's follows the colours as they are changed.
            && !(app.level_colours_open() && app.colours_no_picture().is_none())
    }

    /// The World's picture as it was last drawn, the game's or ick's own.
    /// Nothing is asked of either.
    pub(super) fn last_picture(&self, app: &App) -> Option<(dear_imgui_rs::TextureId, [u32; 2])> {
        let (game, level) = (self.game_view.last_picture(), self.level_view.last_picture());
        if self.show_engine_picture(app) { game.or(level) } else { level.or(game) }
    }

    /// [`Self::last_picture`] for the half that rests, `room` large. With
    /// none yet, or one drawn here that the level is still being read for,
    /// ick draws it now from the World's camera: nobody has to go to the
    /// level first to see it beside another page.
    pub(super) fn resting_picture(
        &mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, room: [f32; 2],
    ) -> Option<(dear_imgui_rs::TextureId, [u32; 2])> {
        if !self.rest_unfinished && let Some(last) = self.last_picture(app) {
            return Some(last);
        }
        if app.frame.world.asked == Source::Draft || app.session.map_name().is_none() {
            return self.last_picture(app);
        }
        self.size_world(ui, app);
        let (now, world) = (std::time::Instant::now(), app.session.world_rev());
        if let Some(picture) = app.pairing.level_view.place(now) {
            picture.poll(now);
        }
        if app.pairing.level_view.shows(world) {
            let scale = ui.io().display_framebuffer_scale();
            let px = std::array::from_fn(|i| (room[i] * scale[i]).round().max(1.0) as u32);
            let camera = *app.session.camera();
            app.pairing.level_view.draw_from(&camera, px, now);
            if let Some(picture) = app.pairing.level_view.picture().filter(|_| app.pairing.level_view.by_camera()) {
                self.level_view.upload(picture, gpu);
            }
        }
        self.rest_unfinished = app.pairing.level_view.catching_up(world);
        self.last_picture(app)
    }

    /// Both World and the cinematic stage show the same editor game.
    pub(super) fn prepare_world(&mut self, app: &mut App) {
        let asked = app.frame.world.asked;
        if asked != self.world_seen {
            self.world_seen = asked;
            self.level_game = asked == Source::Game;
            // Popped out, the Game window holds the input, not the dock.
            if !self.level_game && !app.game_window.popped() {
                app.pairing.input.request_release();
            }
        }
    }

    /// The strip may wrap. Measure below it, even before we have a frame.
    pub(super) fn size_world(&mut self, ui: &Ui, app: &App) {
        let (_, px) = super::game_view::pane(ui);
        self.play.world_size = Some(px.map(|side| side.clamp(64, 8192)));
    }

    pub(super) fn level_game(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        viewport: &mut ViewportView,
        hint: &mut Option<String>,
        cancel: bool,
        actions: &mut Vec<crate::app::Action>,
    ) {
        // One home per control (docs/apps/studio/frame.md, "One World"):
        // Shading and Lighting are in View, the camera in Camera, and the
        // game’s controls in the Game pane (`PlayUi::game_details`).
        // Every way to play is on the toolbar; a click on the Spartan's
        // picture takes control and Escape gives it back.
        let (room, _) = super::game_view::pane(ui);
        Area::here(ui, room).draw(ui, |picture| {
            let ([x, y], _) = picture.corners();
            let [w, h] = picture.size();
            let rect = [x, y, w, h];
            self.game_view.draw(ui, app, gpu, viewport, &self.play, cancel, actions);
            let captured = app.pairing.input.captured();
            if let Some(busy) = &app.pairing.busy {
                recovery::busy(ui, rect, &busy.line());
            } else {
                super::game_view::notice(ui, rect, &self.game_view.line, captured);
            }
            toasts::draw(ui, &self.play, rect);
        });
        self.walk_key(ui, app, ui.is_window_hovered());
        if app.pairing.input.captured() && let Some(keys) = app.pairing.possession.input_hint() {
            *hint = Some(keys);
        } else if viewport.hovered() || viewport.looking() {
            *hint = Some(viewport.tool_hint().unwrap_or_else(|| WORLD_HINT.into()));
        } else if let Some(armed) = viewport.tool_hint() && ui.is_window_hovered() {
            *hint = Some(armed);
        }
    }

    /// The round is separate from the choices for the next start.
    fn game_details(&mut self, ui: &Ui, app: &mut App, view: &LinkView, actions: &mut Vec<Action>, rebuild: &mut RebuildUi) {
        use crate::ui::kit::form::band;
        column(ui, |pane| {
            pane.put(|_| {
                band(ui, "Playing", "Playing", self.play.map().unwrap_or_default(), &mut self.sections.playing);
                if self.sections.playing {
                    self.playing_details(ui, app, view);
                }
            });
            let you = play::live_object::yours(app).filter(|_| view.paired);
            if let Some(you) = you {
                pane.put(|_| {
                    band(ui, "You", "You", "", &mut self.sections.you);
                    if self.sections.you {
                        you_details(ui, &you);
                    }
                });
            }
            if view.paired {
                pane.put(|_| {
                    band(ui, "Try things", "Try things", "", &mut self.sections.tries);
                    if self.sections.tries {
                        who_you_are(ui, app, actions);
                        try_details(ui, app, self.play.own_game());
                    }
                });
            }
            pane.put(|_| roster::show(ui, &mut self.play, &mut self.sections.bots));
            pane.put(|width| {
                band(ui, "Next start", "Next start", "", &mut self.sections.next);
                if self.sections.next {
                    let mode = app.session.map_name().map(|doc| app.pairing.modes.launch_mode(doc).label()).unwrap_or_default();
                    let shown = crate::app::play_way::setup_words(&mode, self.play.bots.map_or(0, |bots| bots.count));
                    let mission = self.campaign(app);
                    self.next_start.show(ui, app, &mut self.play, &shown, width, false, mission);
                }
            });
            pane.put(|width| {
                band(ui, "While playing", "While playing", "", &mut self.sections.during);
                if self.sections.during {
                    self.during_rows(ui, view);
                    pane::inset(ui, width, |width| {
                        self.edit_switch(ui, view);
                        if view.own.as_ref().is_some_and(|own| own.editor) {
                            overlay_menu(ui, app, width);
                        }
                    });
                }
            });
            if view.own.is_some() {
                pane.put(|_| {
                    band(ui, "When you stop", "When you stop", "", &mut self.sections.stop);
                    if self.sections.stop {
                        self.stop_details(ui, app, view);
                    }
                });
            }
            let offers = rebuild::offers(app);
            if !offers.is_empty() {
                pane.put(|_| {
                    band(ui, "Your build", "Your build", "", &mut self.sections.build);
                    if self.sections.build {
                        pane::inset(ui, ui.content_region_avail()[0], |_| {
                            for offer in offers {
                                if Button::new(offer.id, offer.words, &offer.does).off(offer.off).show(ui) {
                                    rebuild::press(app, rebuild, offer.id);
                                }
                            }
                        });
                    }
                });
            }
            pane.put(|_| {
                band(ui, "Player", "Player", "", &mut self.sections.player);
                if self.sections.player {
                    self.player(ui, app, view);
                }
            });
            pane.put(|_| {
                band(ui, "Advanced", "Advanced", "", &mut self.sections.advanced);
                if self.sections.advanced {
                    pane::inset(ui, ui.content_region_avail()[0], |w| self.session(ui, app, view, w));
                    self.advanced(ui, app);
                }
            });
        });
    }

    fn playing_details(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        use crate::ui::kit::{field::Shown, form::Property, icon::Icon, tips::Tip, tokens};
        let wide = ui.content_region_avail()[0];
        let fact = |id: &str, name: &str, help: &str, text: &str| {
            let tip = Tip::new(name, help);
            Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
                Shown { ink: tokens::TEXT, ..Shown::new(id, tip, text, width) }.show(ui);
            });
        };
        if let Some(mode) = self.play.status.as_ref().and_then(|s| s.at.mode.as_deref()) {
            let kind = match mode {
                "campaign" => "Campaign",
                "multiplayer" => "Multiplayer",
                "main_menu" => "Main menu",
                _ => mode,
            };
            fact("play-game-type", "Game type", "The mode reported by the running game", kind);
        }
        // For as long as a game is connected: a late capture has the last
        // count that was good, and a game nobody has joined yet has 0.
        if view.paired {
            let players = self.play.roster.counted(app.pairing.players.unwrap_or(0));
            fact("play-players", "Players", "Players in the running game, including bots", &players);
        }
        let keys = if app.pairing.input.captured() { "With the game" } else { "With ick" };
        fact("play-controls", "Controls", super::game_view::picture_tip(app, true).does, keys);
        if let Some(report) = &app.preview.report {
            crate::ui::kit::words::section(ui, "Preview");
            let state = report["state"].as_str().unwrap_or("running");
            let what = report["what"].as_str().unwrap_or("Preview");
            let warnings = report["warnings"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str);
            pane::inset(ui, wide, |w| {
                paragraph(ui, &format!("{what}, {state}"), t::TEXT, w);
                for words in report["why"].as_str().into_iter().chain(warnings) {
                    paragraph(ui, words, t::DIM, w);
                }
            });
        }
        pane::inset(ui, wide, |_| crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
            let ask = self.pause_ask(app, view, false);
            let pause = if view.paused { "Resume" } else { "Pause" };
            let off = ask.as_ref().map_or_else(
                || if view.paused { view.controls.resume } else { view.controls.pause },
                |request| request.refusal(view),
            );
            if row.show(Button::new("play-pane-pause", pause, "Stops the game where it is, or lets it run on").icon(if view.paused { Icon::Play } else { Icon::Pause }).off(off).key(Bound::Panel(PAUSE))) {
                self.pause_or_resume(app, false);
            }
            if row.show(Button::new("play-pane-stop", "Stop", "Returns to editing the level").icon(Icon::Stop).off((!view.can_stop).then_some("This game cannot be stopped here")).key(Bound::Panel(STOP))) {
                app.pairing.input.request_release();
                self.play.request(Request::Stop);
            }
        }));
    }

    /// What a change made now comes to in the running game.
    fn during_rows(&self, ui: &Ui, view: &LinkView) {
        use crate::ui::kit::{icon::Icon, row::Row, tokens as k};
        // With sending off the game is told of none of it.
        let sent = !view.paired || self.play.live_edits;
        let starts = [scenario_edit::BlockKind::StartingLocations, scenario_edit::BlockKind::NetgameFlags].into_iter().all(play::placed_live);
        let live = ("Live", k::OK);
        let rows = [
            ("play-during-lights", Icon::Light, "Lights and sky", live, "A change to a light, the sky or the air shows at once. A light that is new waits for the level to load again"),
            ("play-during-move", Icon::Move, "Move objects", ("Free cam", k::DIM), "Things are moved from the free camera, with the round running"),
            (
                "play-during-starts",
                Icon::Players,
                "Starts and goals",
                if starts { live } else { ("Next load", k::DIM) },
                if starts { "The game has a moved start or goal at once, and uses it the next time one is needed" } else { "The game reads these as the level loads" },
            ),
        ];
        for (id, icon, name, (word, ink), does) in rows {
            let row = Row::new(id, name).list().icon(icon);
            if sent {
                row.state(word, ink).does(does).show(ui);
            } else {
                row.note("Not sent").does("Sending edits to the game is off").show(ui);
            }
        }
    }

    fn stop_details(&self, ui: &Ui, app: &mut App, view: &LinkView) {
        let tip = tips::Tip::new("Keep level open", "Keeps a ready game loaded for the next Play when the game supports it");
        crate::ui::kit::form::Property { id: "game-keep", tip, ..Default::default() }.tick(ui, &mut app.pairing.keep_game_loaded);
        let close = view.stop_ends || !app.pairing.keep_game_loaded || !view.paired
            || app.pairing.play_state == play::warm::PlayState::Booting;
        let line = if close {
            "Stop closes this game. The level stays open here."
        } else if app.pairing.sim_speed != 1 {
            "Stop closes this game, and the level is made ready again at its normal speed."
        } else if self.play.rests() {
            "The level stays open. Your Spartan and his weapon stay where they were until you play again."
        } else if view.controls.pause.is_none() {
            "The game stays loaded and paused for the next Play."
        } else {
            "This game can't stay paused, so Stop closes it."
        };
        pane::inset(ui, ui.content_region_avail()[0], |w| {
            paragraph(ui, line, t::TEXT, w);
            paragraph(ui, "The round isn't kept. Save keeps your edits.", t::DIM, w);
        });
    }

    fn session(&mut self, ui: &Ui, app: &mut App, view: &LinkView, w: f32) {
        if tips::told(ui, crate::ui::kit::button::ghost(ui, "Director", "session-director-panel"), "Opens the controls that send in enemies and change the fight by hand") {
            self.director_requested = true;
        }
        let p = &self.play;
        if view.paired {
            if let Some(at) = p.status.as_ref().map(|s| &s.at) {
                let kind = p
                    .session
                    .map_or("the kind of game isn't known yet", play::session_label);
                paragraph(ui, &format!(
                    "{}, {}, {}, {kind}",
                    at.map.as_deref().unwrap_or("No map yet"),
                    phase_label(at.phase, at.paused),
                    played(at.tick.unwrap_or(at.ticks)),
                ), t::TEXT, w);
            }
            if let Some(stream) = &app.pairing.mirror {
                let meta = stream.status(app.pairing.latest || view.paused);
                if let (Some(fps), Some(ms)) = (meta["fps"].as_f64(), meta["delay_ms"].as_f64()) {
                    let counts = app.pairing.counters.as_ref().map_or_else(String::new, |c| {
                        format!(". {} did not arrive, {} were passed over", c["dropped"], c["skipped"])
                    });
                    paragraph(ui, &format!("The game says where things are {fps:.0} times a second, {ms:.0} ms late{counts}"), t::DIM, w);
                }
                if let Some(error) = stream.error() {
                    paragraph(ui, &error, t::WARN, w);
                } else if !view.paused && app.pairing.shown.as_ref().is_some_and(|s| s.stale) {
                    paragraph(ui, "Waiting for the game to say more", t::DIM, w);
                }
            }
            self.grip(ui, app);
        }
        // The script editor's last reload into this game (ui::rules).
        if let Some((tone, line)) = app.rules.reload_line() {
            words::coloured(ui, theme::reload_colour(tone), line);
        }
    }

    /// The grip inspector: the equipped weapon's contact, root-local
    /// centimetres, drawn in the game as it is dragged
    /// (docs/apps/studio/game-view.md, "The grip edit").
    fn grip(&mut self, ui: &Ui, app: &mut App) {
        use play::grip::{CM_PER_UNIT, Outcome};
        ui.separator();
        words::body(ui, "Grip");
        if !self.play.grip.is_open() {
            if tips::told(ui, Button::from_label("Open the shotgun grip", ButtonKind::Secondary).show(ui), "Shows the numbers that say where the shotgun sits in a VR hand") {
                self.play.request(Request::Grip(play::pair::GripOp::Open(None)));
            }
            return;
        }
        words::muted(ui, self.play.grip.weapon().unwrap_or_default());
        let mut cm = self.play.grip.contact_cm();
        let (mut changed, mut active, mut done) = (false, false, false);
        column(ui, |fields| {
            fields.gap(space::icon());
            for (i, axis) in ["Forward", "Left", "Up"].into_iter().enumerate() {
                fields.put(|width| {
                    let tip = crate::ui::kit::tips::Tip::new(axis, "How far the hand sits from the gun's own grip, -80 to 80 cm");
                    let label = format!("{axis} (cm)");
                    let reserve = ui.calc_text_size(&label)[0] + space::word();
                    let room = solve(&[Len::Is(reserve), Len::REST], width, 0.0)[1].1.min(size::SCREEN_STRIP[1]);
                    if room < 1.0 {
                        return;
                    }
                    changed |= crate::ui::kit::field::Slider::typed(ui, &format!("{label}##grip-{i}"), tip, &mut cm[i], room,
                        [-80.0, 80.0], dear_imgui_rs::NumericFormat::new("%.3f").expect("a valid float format"), dear_imgui_rs::SliderFlags::empty());
                    active |= ui.is_item_active();
                    done |= ui.is_item_deactivated_after_edit();
                });
            }
        });
        if active {
            self.play.grip_begin_drag();
        }
        if changed {
            self.play.grip_drag(app, cm.map(|c| c / CM_PER_UNIT));
        }
        if done {
            self.play.grip_end_drag(app);
        }
        crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
            let undo = Button::from_label("Undo##grip", ButtonKind::Secondary)
                .off((!self.play.grip.can_undo()).then_some("Nothing to undo"))
                .does("Takes back the last change to the grip");
            if row.show(undo) {
                self.play.grip_undo(app);
            }
            let save = Button::from_label("Save##grip", ButtonKind::Primary)
                .off((!self.play.grip.dirty()).then_some("No change to save"))
                .does("Keeps the grip for the next time the game runs");
            if row.show(save) {
                self.play.request(Request::Grip(play::pair::GripOp::Save));
            }
        });
        match self.play.grip.outcome() {
            Outcome::Local(why) => words::muted(ui, format!("Not sent: {}", crate::plain::said(why))),
            Outcome::Sent => words::muted(ui, "Sent"),
            Outcome::Applied(_) => words::body(ui, "In the game"),
            Outcome::Refused(why) => words::warning(ui, crate::plain::shown(why)),
        }
    }

    fn player(&mut self, ui: &Ui, app: &mut App, view: &LinkView) {
        if view.paired {
            let go_label = format!("{} Go to player", icon::CROSSHAIR);
            let teleport_label = format!("{} Teleport player here", icon::MOVE);
            let teleport_tip = format!("Moves the player to the ground the camera looks at. {} puts them under the cursor", Bound::Panel(PLAYER_HERE).chord());
            let go = Button::from_label(&go_label, ButtonKind::Secondary).does("Moves the view to where the player is");
            let teleport = Button::from_label(&teleport_label, ButtonKind::Secondary).does(&teleport_tip);
            pane::inset(ui, ui.content_region_avail()[0], |_| crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
                if row.item(go.natural(ui), |ui| go.show(ui)) {
                    self.play.go_to_player(app);
                }
                if row.item(teleport.natural(ui), |ui| teleport.show(ui)) {
                    self.play.teleport_to_camera(app);
                }
            }));
        }
        let tip = tips::Tip::new("Spawn", "Where the player starts when Play begins");
        let current = self.play.spawn_choice(app);
        crate::ui::kit::form::Property { id: "play-spawn", tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
            crate::ui::kit::field::Combo::new("play-spawn-choices", tip, current.label(), width).list(ui, || {
                for spawn in Spawn::ALL {
                    if crate::ui::kit::menu::MenuRow::from_label(spawn.label()).radio(spawn == current).show(ui) {
                        app.pairing.spawn = Some(spawn);
                    }
                }
            });
        });
    }

    fn advanced(&mut self, ui: &Ui, app: &mut App) {
        let p = &mut self.play;
        let found = launch::find_h2(Some(PathBuf::from(p.h2_path.trim())).as_deref());
        let hint = found.map_or_else(|| "Not found".into(), |path| path.display().to_string());
        let tip = crate::ui::kit::tips::Tip::new("The game", "The program Play runs. Left empty, it is the one beside ick, or the one this computer finds by its name, h2");
        crate::ui::kit::form::Property { id: "play-binary", tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
            if crate::ui::kit::field::TextField::new("h2-binary", tip, &hint, width).show(ui, &mut p.h2_path) {
                app.rebuild.use_found();
            }
        });
        if let Some(log) = &p.log_path {
            pane::inset(ui, ui.content_region_avail()[0], |w| {
                paragraph(ui, &format!("What the game wrote: {}", log.display()), t::DIM, w);
                if let Some(cmd) = &p.last_command {
                    tips::says(ui, cmd);
                }
            });
        }
        let tip = crate::ui::kit::tips::Tip::new("Show each moment as it arrives", "Off, movement is smoothed between two moments of the game. On, things may jerk");
        crate::ui::kit::form::Property { id: "play-latest", tip, ..Default::default() }.tick(ui, &mut app.pairing.latest);
        let tip = crate::ui::kit::tips::Tip::new("One step", "How far Step moves the game on, 1 to 600 ticks. There are 60 in a second");
        crate::ui::kit::form::Property { id: "play-step", tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
            crate::ui::kit::field::input_i32(ui, "##Step ticks", tip, &mut self.step_ticks, width);
            self.step_ticks = self.step_ticks.clamp(1, 600);
        });
    }

    /// The World and the cinematic stage share one launch status and
    /// one way to resume. The settings API and this command both enable
    /// the regular at-rest launch path (`Play::drive_rest`).
    fn world_note(&mut self, ui: &Ui, app: &mut App, [x, y, w, h]: [f32; 4]) {
        use crate::ui::kit::feedback::EmptyAction;
        use crate::ui::kit::feedback::empty_card;

        // Every state draws a card, a loading line or the game's picture:
        // the World is never blank (docs/apps/studio/frame-world.md, "One World").
        let picture = Area::new([x, y], [w, h]);
        let card = |glyph: &str, title: &str, hint: &str, cmd: Option<EmptyAction<'_>>| {
            picture.draw(ui, |area| empty_card(ui, area.size(), glyph, title, hint, cmd)).unwrap_or(false)
        };
        if app.frame.world.asked == Source::Draft {
            // `world.source draft` (tests): no picture, said so.
            let cmd = EmptyAction { label: "Show the game", id: "world-show-game", does: "Shows the running game's picture of the level", off: None };
            if card(icon::EYE, "The World is set to draft", "world.source asked for no picture of the level.", Some(cmd)) {
                app.frame.world.asked = Source::Game;
            }
            return;
        }
        if self.show_engine_picture(app) {
            // A still picture says why when the game stops answering.
            if let Some(busy) = &app.pairing.busy {
                recovery::busy(ui, [x, y, w, h], &busy.line());
            }
            return;
        }
        let Some(level) = app.session.map_name() else {
            // A Halo 1 map read from its source: the game cannot run it, so
            // the card names the level it can, or its import.
            let way = app.halo1_way();
            let shown = no_level_card(app, way.as_ref());
            let cmd = shown.action.map(|(label, id, does)| EmptyAction { label, id, does, off: None });
            if card(shown.glyph, &shown.title, &shown.hint, cmd)
                && let Some((stem, way)) = way
            {
                follow_halo1_way(app, &stem, &way);
            }
            return;
        };
        let link = self.play.displayed_link(app);
        let failed = app.pairing.start_failure.is_some();
        if !failed && link.paired && app.game_window.popped() {
            let cmd = EmptyAction { label: "Snap back", id: "world-snap-back", does: "Puts the game's picture back in this pane", off: None };
            if card(icon::EYE, "Live World is in another window", "Bring the picture back into this pane.", Some(cmd))
                && let Err(why) = app.game_window.request(crate::app::game_window::Placement::Docked)
            {
                app.error(why);
            }
            return;
        }
        if !failed && self.play.game_load().is_none() && let LinkState::OtherMap { game, .. } = &link.state {
            // Follow the same path as Open in the session menu. Opening
            // the paired level in Studio leaves the running game alone.
            let cmd = EmptyAction { label: "Open in ick", id: "world-open-game-map", does: "Opens the level the game is running, and leaves the game alone", off: None };
            let title = format!("Live view of {game}");
            if card(icon::MAP, &title, "Open the running game's level to see its picture and edit it.", Some(cmd)) {
                self.play.open_game_map(app);
            }
            return;
        }
        // The renderer's picture of the level is moments away: a game
        // starting behind it has nothing to say yet.
        if app.pairing.level_view.coming(app.session.world_rev())
            && matches!(app.pairing.recovery, play::recovery::Recovery::None | play::recovery::Recovery::Building(_) | play::recovery::Recovery::Starting(_))
        {
            loading::draw(ui, [x, y, w, h], &format!("Drawing {level}\u{2026}"));
            return;
        }
        // Starting, lost, restarting or gone: the loading and recovery
        // screen (`play::recovery`), set by `Play::publish` this frame.
        if !matches!(app.pairing.recovery, play::recovery::Recovery::None) {
            self.recovery_card(ui, app, &link, [x, y, w, h]);
            return;
        }
        let idle = !app.pairing.wants_game(app.session.world_rev()) && app.pairing.play_state == play::warm::PlayState::Idle
            && !link.paired && !link.can_stop && !self.play.restarting();
        if !failed && !idle {
            // The game starting, loading or about to present: one quiet
            // line, and why when it ended or stopped answering.
            let line = match &link.state {
                LinkState::Reconnecting { .. } | LinkState::Waiting { .. } if app.pairing.exited.is_none() => link.text.clone(),
                _ => render_wait_line(app, self.play.restarting(), level),
            };
            loading::draw(ui, [x, y, w, h], &line);
            return;
        }
        // No h2, or one older than Studio: locating one is the one way out.
        let failure = app.pairing.start_failure.as_deref();
        let older = failure.filter(|why| why.contains(play::h2_settings::OLDER_MARK)).map(recovery::older_sentence);
        let missing = older.is_some() || failure.is_some_and(|why| why.contains(play::launch::NO_H2_MARK));
        let (glyph, title, hint, label, id, does) = if missing {
            (
                theme::icon::ALERT,
                "Live World couldn't start",
                older.unwrap_or("ick can't find the game (h2). Locate it to start the live view."),
                "Locate h2\u{2026}",
                "world-locate-h2",
                "Picks the game's program on this Mac",
            )
        } else if let Some(why) = app.pairing.start_failure.as_deref() {
            (theme::icon::ALERT, "Live World couldn't start", why, "Restart", "render-retry", "Starts the live view again")
        } else {
            // Nothing draws the level: the renderer's process says why.
            let hint = app.pairing.level_view.failure().unwrap_or("The renderer is not running. The game can draw the level in its place.");
            (theme::icon::MAP, "Nothing draws this level", hint, "Draw it with the game", "enable-live-world", "Starts the game at rest on this level, for its picture")
        };
        // Asked for by hand: "never" does not refuse it, and is over.
        let off = Some(&Request::StartOwn)
            .filter(|_| !link.game_never)
            .and_then(|start| start.refusal(&link))
            .or_else(|| app.pairing.resolver.may_replace_map().err())
            .or_else(|| (link.paired || link.can_stop).then_some("Stop the running game first"));
        if card(glyph, title, hint, Some(EmptyAction { label, id, does, off })) {
            if missing && !self.locate_h2(app) {
                return;
            }
            if link.game_never {
                app.pairing.set_game_start(play::pair::GameStart::Auto);
            }
            self.play.retry_world(app, std::time::Instant::now());
        }
    }

    /// The recovery screen over `rect`, and what is asked of it.
    fn recovery_card(&mut self, ui: &Ui, app: &mut App, link: &LinkView, rect: [f32; 4]) {
        let shown = app.pairing.recovery.clone();
        let run = app.pairing.run.clone();
        let busy = app.pairing.busy.as_ref().map(play::recovery::Busy::short);
        let screen = recovery::Screen {
            recovery: &shown,
            phase: app.pairing.phase,
            run: &run,
            map: app.session.map_name(),
            retry_off: self.retry_off(app, link),
            reload_off: app.pairing.resolver.may_replace_map().err(),
            own_game: link.can_stop,
            busy: busy.as_deref(),
        };
        if let Some(act) = recovery::draw(ui, rect, &screen) {
            self.recover(app, act);
        }
    }

    fn retry_off(&self, app: &App, link: &LinkView) -> Option<&'static str> {
        recovery::retry_off(
            app.pairing.phase,
            Request::StartOwn.refusal(link),
            app.pairing.resolver.may_replace_map().err(),
            link.paired || link.can_stop,
        )
    }

    /// Why `act` cannot run now.
    fn recover_off(&self, app: &App, link: &LinkView, act: recovery::Act) -> Option<&'static str> {
        recovery::phase_off(app.pairing.phase, act).or_else(|| match act {
            recovery::Act::Retry => self.retry_off(app, link),
            recovery::Act::Reload => app.pairing.resolver.may_replace_map().err(),
            recovery::Act::Reconnect | recovery::Act::Stop | recovery::Act::LocateH2 => None,
        })
    }

    fn recover(&mut self, app: &mut App, act: recovery::Act) {
        let now = std::time::Instant::now();
        match act {
            recovery::Act::Retry => self.play.retry_world(app, now),
            recovery::Act::Reconnect => self.play.reconnect_now(app, now),
            recovery::Act::Reload => self.play.reload_world(app, now),
            // Shift+F5's own request (`Play::stop_request`).
            recovery::Act::Stop => self.play.request(Request::Stop),
            // The Game panel's h2 path (Advanced), then the start again.
            recovery::Act::LocateH2 => {
                if self.locate_h2(app) {
                    self.play.retry_world(app, now);
                }
            }
        }
    }

    /// **Locate h2...**: the `h2` picked in the system's open
    /// window becomes the one Play runs (the Game panel's Advanced field).
    /// Answers whether one was picked. Without native dialogs the field is
    /// named instead.
    fn locate_h2(&mut self, app: &mut App) -> bool {
        if !self.dialogs {
            app.error("name the h2 binary under Advanced in the Game panel");
            return false;
        }
        let Some(path) = crate::ui::file_dialog::FileDialog::new().set_title("Locate h2").pick_file() else {
            return false;
        };
        self.play.h2_path = path.display().to_string();
        app.rebuild.use_found();
        true
    }

    pub fn overlay(&mut self, ui: &Ui, app: &mut App, rect: Option<[f32; 4]>) {
        let Some([x, y, w, h]) = rect else { return };
        if app.loads.busy() {
            return;
        }
        self.world_note(ui, app, [x, y, w, h]);
        toasts::draw(ui, &self.play, [x, y, w, h]);
        let m = ui.io().mouse_pos();
        let inside = m[0] >= x && m[0] < x + w && m[1] >= y && m[1] < y + h;
        self.walk_key(ui, app, inside && ui.is_window_hovered());
    }

    /// Shift+T over the World: **Walk here** at the point under the cursor (else
    /// the camera's spot), while the level's game is at rest or on its way
    /// there. In a running one the key moves the player to that point.
    fn walk_key(&mut self, ui: &Ui, app: &mut App, over: bool) {
        let held = app.pairing.held && matches!(app.game_at(), crate::app::world::GameAt::Here);
        let editing_mesh = app.modeling.session.active.is_some();
        if over
            && !editing_mesh
            && !app.pairing.input.captured()
            && !ui.io().want_text_input()
            && !ui.io().key_ctrl()
            && !ui.io().key_super()
            && ui.io().key_shift()
            && ui.is_key_pressed_with_repeat(Key::T, false)
        {
            let at = Play::cursor_destination(app);
            if held || self.play.displayed_link(app).play_waits {
                self.walk_here(app, at);
            } else if self.play.is_paired() {
                match at {
                    Some(at) => self.play.player_here(app, at, false),
                    None => self.play.game_refusal(app, "no ground under the cursor to teleport to"),
                }
            }
        }
    }
}

/// The panel toolbar's overlays on the editor-mode game's picture: each
/// `debug.view` kind and the selection (`play::overlays`).
fn overlay_menu(ui: &Ui, app: &mut App, width: f32) {
    let overlays = &mut app.pairing.overlays;
    let count = overlays.on().count() + usize::from(overlays.selection());
    if let Some(_combo) = tips::told(ui, crate::ui::kit::field::combo(ui, "##Game overlays", &format!("Overlays ({count})"), size::FACT_LABEL[1].min(width)), "Overlays: what the running game draws over its picture to show how it works") {
        let mut selection = overlays.selection();
        if tips::told(ui, crate::ui::kit::button::inline::checkbox(ui, "Selection##overlay-selection", &mut selection), "Marks what is picked here in the running game's picture") {
            overlays.set_selection(selection);
        }
        ui.separator();
        for view in View::ALL {
            let mut on = overlays.is_on(view);
            if crate::ui::kit::button::inline::checkbox(ui, &format!("{}##overlay-{}", view.label(), view.name()), &mut on) {
                overlays.set(view, on);
            }
        }
    }
    tips::says(ui, "What the game draws over its picture: volumes, spawn points, flags, nav, selection");
}

#[cfg(test)]
mod walk_split_tests {
    use super::*;

    /// A walk leaves the Superbounces switch as it is. A round to watch has
    /// bots, and is told from one to play.
    #[test]
    fn a_walk_a_round_and_a_round_to_watch_ask_for_their_own() {
        let t = crate::play::testing::Temp::new("walk-round-watch");
        let mut app = crate::play::testing::editor(&t);
        let mut ui = PlayUi::default();
        app.pairing.superbounce = true;
        ui.walk_here(&mut app, Some([1.0, 2.0, 3.0]));
        assert!(app.pairing.superbounce);
        assert!(matches!(ui.play.queued_last(), Some(Request::WalkHere(Some([1.0, 2.0, 3.0])))));

        assert!(ui.play.bots.is_none());
        ui.launch_watched(&mut app);
        assert!(matches!(ui.play.queued_last(), Some(Request::Launch(_))));
        assert!(app.pairing.watch_next);
        assert_eq!(ui.play.bots.map(|bots| bots.count), Some(WATCHED));
        assert!(ui.launch_chosen(&mut app));
        assert!(!app.pairing.watch_next, "a round to play has the player's camera");
    }

    /// The rows of the shortcut table the panel's tooltips name are there.
    #[test]
    fn the_keys_the_tooltips_name_are_in_the_table() {
        for row in [PLAYER_HERE, PAUSE, STOP] {
            assert!(!Bound::Panel(row).chord().is_empty(), "{row}");
        }
    }

    /// F6 and every Pause and Resume make one request: ick's own game
    /// switches Edit and Play, another's session is paused and run on.
    #[test]
    fn pause_and_resume_make_one_request_whoever_asks() {
        let own = Clock { own: true, playing: true, session: true, paused: false };
        assert!(matches!(pause_request(own, false), Some(Request::Mode { play: false, here: false })));
        assert!(matches!(pause_request(own, true), Some(Request::Mode { play: false, here: false })), "a pause moves nobody");
        let stopped = Clock { playing: false, paused: true, ..own };
        assert!(matches!(pause_request(stopped, false), Some(Request::Mode { play: true, here: false })));
        assert!(matches!(pause_request(stopped, true), Some(Request::Mode { play: true, here: true })));

        let other = Clock { own: false, playing: false, session: true, paused: false };
        assert!(matches!(pause_request(other, false), Some(Request::Pause)));
        assert!(matches!(pause_request(Clock { paused: true, ..other }, false), Some(Request::Resume)));
        assert!(pause_request(other, true).is_none(), "nobody in it is ick's to move");
        assert!(pause_request(Clock { session: false, ..other }, false).is_none());

        // With no game the key asks for nothing.
        let mut ui = PlayUi::default();
        ui.pause_or_resume(&App::new(), false);
        assert!(ui.play.queued_last().is_none());
    }

}

#[cfg(test)]
mod play_key_tests {
    use super::{Held, PlayKey, play_key};

    /// No game key runs under a dialog or while a field has the keys.
    #[test]
    fn each_press_makes_one_request_and_none_under_a_dialog() {
        let plain = Held::default();
        let shift = Held { shift: true, ..plain };
        assert_eq!(play_key(plain, true, false), Some(PlayKey::Mode { here: false }));
        assert_eq!(play_key(shift, true, false), Some(PlayKey::Mode { here: true }));
        assert_eq!(play_key(Held { alt: true, ..plain }, true, false), None);
        assert_eq!(play_key(plain, false, true), Some(PlayKey::Play));
        assert_eq!(play_key(shift, false, true), Some(PlayKey::Stop));
        for blocked in [Held { popup: true, ..plain }, Held { typing: true, ..plain }, Held { cmd: true, ..plain }] {
            assert_eq!(play_key(blocked, true, false), None, "{blocked:?}");
            assert_eq!(play_key(blocked, false, true), None, "{blocked:?}");
            assert_eq!(play_key(Held { shift: true, ..blocked }, false, true), None, "{blocked:?}");
        }
    }
}
