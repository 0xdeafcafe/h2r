//! The Cinematic: shots, people, sound and titles over time, played in the
//! level (docs/apps/studio/design/cinematic.md). The picture is the
//! document ([`stage`]), its tracks stand under it ([`tracks`]), what is in
//! it at the left ([`tree`]) and what is picked at the right ([`side`]).
//!
//! A cinematic of the package changes through
//! [`Change`](::workspace::cinematic::Change)s; a level's own is a script,
//! shown on the same tracks, and changes what the script can hold.

mod drops;
mod menus;
mod side;
mod stage;
mod start;
mod tools;
mod tracks;
mod tree;

use dear_imgui_rs::{Key, MouseButton, PopupQueryFlags, Ui};

use ::workspace::cinematic::timeline::{Kind, Timeline};
use ::workspace::cinematic::{Change, Cinematic as Document};

use crate::app::cinematics::authored::{Edit, Pick};
use crate::app::cinematics::timeline::{self as script, TimeDisplay};
use crate::app::cinematics::words::{self, NextStep};
use crate::app::cinematics::{See, acts};
use crate::app::shell::Page;
use crate::app::{Action, App, CinematicAction, dock};
use crate::play::pair::Request;
use crate::ui::interact;
use crate::ui::kit::feedback::{self, Level, ToastHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::keys as kit_keys;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

pub(in crate::ui) use stage::away;
pub(crate) use stage::world_menu;

const TREE: &str = "cinematic";
const PROPERTIES: &str = "properties";
const TIMELINE: &str = "timeline";
const DRAFT: &str = "script-draft";

/// Ticks a second, the game's.
const RATE: f32 = hs::cinematic::TICKS_PER_SECOND as f32;

fn secs(ticks: u32) -> f32 {
    ticks as f32 / RATE
}

fn ticks(secs: f32) -> u32 {
    (secs * RATE).round().max(0.0) as u32
}

fn act(action: CinematicAction) -> Action {
    Action::Cinematic(action)
}

/// Changes to the shown document's timeline, one step of Undo.
fn change(changes: Vec<Change>) -> Action {
    act(CinematicAction::Line(changes))
}

/// The same as a frame of a drag. `AuthorEnd` closes the step.
fn drag(changes: Vec<Change>) -> Action {
    act(CinematicAction::AuthorDrag(Edit::Line(changes)))
}

/// The package's cinematic that is shown, and its timeline.
fn own(app: &App) -> Option<(&Document, Timeline)> {
    let doc = app.cinematics.authored.docs.get(app.cinematics.shown_authored()?)?;
    Some((doc, doc.to_timeline()))
}

/// Why the shown cinematic's tracks take no change.
fn fixed(app: &App) -> Option<&'static str> {
    if app.cinematics.shown_authored().is_some() {
        None
    } else if app.cinematics.row().is_some() {
        Some("This is the level's own. Make it mine to change it")
    } else {
        Some("Pick a cinematic or make one first")
    }
}

/// Whether the page is this screen's: any level but one of another game,
/// which has rows to read and nothing to play.
fn shows(app: &App) -> bool {
    app.front_page() == Page::Cinematics && app.loaded_halo1().is_none() && app.campaign_evolved_view().is_none()
}

/// Whether the keyboard is the Cinematic's: it is in front, and none of the
/// panes beside it with keys of their own has the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    use interact::Panel;
    shows(app) && app.surface().is_map() && !matches!(interact::focused(), Some(Panel::Outliner | Panel::TagData | Panel::Library))
}

#[derive(Default)]
pub(super) struct Cinematic {
    tree: tree::Tree,
    tracks: tracks::Tracks,
    stage: stage::Stage,
    side: side::Side,
    start: start::Start,
    /// A script draft was open last frame.
    draft: bool,
}

/// Whether the game plays a cinematic, or stands at a moment of one.
fn in_game(app: &App) -> bool {
    app.cinematics.playing.is_some() || app.cinematics.scrubbing
}

/// Play it in the game from the playhead: the whole of it at the start, and
/// from the middle by putting the game there first.
fn play_in_game(cx: &mut Cx<'_, '_>) {
    let Some(name) = cx.app.cinematics.row().map(|r| r.name.clone()) else {
        cx.app.info("Pick a cinematic or make one first");
        return;
    };
    if !cx.app.cinematic_can_look() {
        cx.studio.play.play.request(Request::Play);
        cx.app.info("The game is starting. Play it again once it is up");
    } else if cx.app.cinematics.playhead == 0 {
        cx.actions.push(act(CinematicAction::Play(name)));
    } else {
        cx.actions.push(act(CinematicAction::Preview(true)));
    }
}

fn see(cx: &mut Cx<'_, '_>, see: See) {
    cx.actions.push(act(CinematicAction::See(see)));
}

/// A title at the playhead.
fn title(cx: &mut Cx<'_, '_>) {
    let at = cx.app.cinematics.playhead;
    let made = own(cx.app).map(|(doc, line)| acts::title(doc, &line, at));
    match (made, fixed(cx.app)) {
        (Some(made), _) => cx.actions.push(change(vec![made])),
        (None, why) => cx.app.info(why.unwrap_or_default()),
    }
}

/// A shot from where the level is seen now, at the playhead.
fn shot_here(cx: &mut Cx<'_, '_>) {
    match fixed(cx.app) {
        Some(why) => cx.app.info(why),
        None => cx.actions.push(act(CinematicAction::ShotHere(cx.app.cinematics.playhead))),
    }
}

/// The mouth of the line or the face that is picked, by what is said.
fn mouth(cx: &mut Cx<'_, '_>) {
    if let Some(why) = fixed(cx.app) {
        cx.app.info(why);
        return;
    }
    let picked = own(cx.app).and_then(|(_, line)| {
        let Pick::Clip(id) = cx.app.cinematics.authored.picked? else { return None };
        let kind = line.main.clip(id).ok()?.what.kind();
        matches!(kind, Kind::Dialogue | Kind::Face).then_some(id)
    });
    match picked {
        Some(id) => cx.actions.push(act(CinematicAction::Mouth(id))),
        None => cx.app.info("Pick a line, or the bar of somebody's face, first"),
    }
}

/// Draw the thirds and the safe areas over the shot, or not.
fn guides(cx: &mut Cx<'_, '_>) {
    let view = cx.app.cinematics.view;
    cx.actions.push(act(CinematicAction::View(script::View { guides: !view.guides, ..view })));
}

/// Set one end of the part that repeats at the playhead.
fn range(cx: &mut Cx<'_, '_>, end: usize) {
    let tool = &cx.app.cinematics;
    let mut range = tool.view.range.unwrap_or((0, tool.length()));
    if end == 0 {
        range.0 = tool.playhead;
    } else {
        range.1 = tool.playhead;
    }
    let range = script::clamp_range(range, tool.length());
    cx.actions.push(act(CinematicAction::View(script::View { range, ..tool.view })));
}

fn pressed(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

impl Cinematic {
    /// The page's keys (`app::shortcuts`, "Cinematic"). The timeline answers
    /// its own while it has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let theirs = std::mem::take(&mut self.tracks.focused);
        let io = ui.io();
        let busy = io.want_text_input()
            || ui.is_any_item_active()
            || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
            || cx.app.pairing.input.captured()
            || cx.studio.viewport.modal.is_some()
            || cx.studio.viewport.looking();
        if busy || !has_keys(cx.app) || io.key_alt() {
            return;
        }
        if io.key_super() || io.key_ctrl() {
            if pressed(ui, Key::Enter) {
                play_in_game(cx);
            } else if pressed(ui, Key::B) {
                self.tracks.split(cx);
            } else if pressed(ui, Key::D) && !theirs {
                self.tracks.duplicate(cx);
            }
            return;
        }
        if io.key_shift() {
            if pressed(ui, Key::M) {
                tracks::mark(cx.app, cx.actions, cx.app.cinematics.playhead);
            } else if pressed(ui, Key::L) {
                mouth(cx);
            }
            return;
        }
        let head = cx.app.cinematics.playhead;
        if pressed(ui, Key::Escape) {
            if cx.app.cinematics.possessed.is_some() {
                cx.actions.push(act(CinematicAction::Release));
            } else if in_game(cx.app) {
                cx.actions.push(act(CinematicAction::Stop));
            }
        }
        for (key, to) in [(Key::Key1, See::Shot), (Key::Key2, See::Level), (Key::Key3, See::Both)] {
            if pressed(ui, key) {
                see(cx, to);
            }
        }
        if pressed(ui, Key::C) {
            shot_here(cx);
        }
        if pressed(ui, Key::T) {
            title(cx);
        }
        if pressed(ui, Key::M) {
            self.tracks.mute(cx);
        }
        if pressed(ui, Key::G) {
            guides(cx);
        }
        // To another shot, and to the next edge, key or mark.
        for (key, shots, back) in [(Key::PageUp, true, true), (Key::PageDown, true, false), (Key::J, false, true), (Key::L, false, false)] {
            if ui.is_key_pressed(key) {
                let stops = if shots { self.tracks.cuts(cx.app) } else { self.tracks.stops(cx.app) };
                let to = if back { script::prev_mark(&stops, head) } else { script::next_mark(&stops, head) };
                if let Some(to) = to {
                    tracks::to(cx.actions, to);
                }
            }
        }
        if theirs {
            return;
        }
        if pressed(ui, Key::Space) && !kit_keys::steering() {
            tracks::play(cx.app, cx.actions);
        }
        if pressed(ui, Key::Home) {
            tracks::to(cx.actions, 0);
        }
        if pressed(ui, Key::End) {
            tracks::to(cx.actions, cx.app.cinematics.length());
        }
        if pressed(ui, Key::I) {
            range(cx, 0);
        }
        if pressed(ui, Key::O) {
            range(cx, 1);
        }
        if pressed(ui, Key::F) {
            self.tracks.find(cx.app);
        }
        if pressed(ui, Key::K) {
            self.tracks.key(cx);
        }
        if pressed(ui, Key::Delete) || pressed(ui, Key::Backspace) {
            self.tracks.delete(cx);
        }
    }

    /// Close the step of Undo of a value that was dragged or typed in a
    /// field. The picture and the timeline close theirs.
    fn settle(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let down = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_down(b));
        if cx.app.cinematics.author_dragging() && !down && !ui.is_any_item_active() && !self.stage.steers() {
            cx.actions.push(act(CinematicAction::AuthorEnd));
        }
    }

    /// Bring a pane that something elsewhere asked for.
    fn asked(&mut self, cx: &mut Cx<'_, '_>) {
        if cx.app.frame.library.focus {
            cx.show_pane("library");
        }
        if std::mem::take(&mut cx.studio.more_asked.find) {
            interact::find(interact::Panel::Page);
        }
        if interact::find_requested(interact::Panel::Page) {
            cx.show_pane(TREE);
        }
        let draft = cx.app.cinematic_drafts.active.is_some();
        if draft && !self.draft {
            cx.show_pane(DRAFT);
        }
        self.draft = draft;
    }

    /// What the game could not do, over the picture, with the step that
    /// answers it.
    fn problem(cx: &mut Cx<'_, '_>, at: [f32; 2]) {
        let Some(Err(why)) = &cx.app.cinematics.game else { return };
        let (title, step) = words::game_problem(why);
        let does = words::sentence(why);
        let name = cx.app.cinematics.row().map(|r| r.name.clone());
        let (words, act_words) = match step {
            NextStep::SeekAgain => ("The game has to play it from the start", "Play from the start"),
            NextStep::StopAgain => (title, step.label()),
            NextStep::Dismiss => (title, "Read why"),
        };
        cx.ui.set_cursor_screen_pos(at);
        match feedback::toast(cx.ui, "cine-problem", Level::Warning, words, act_words, &does) {
            Some(ToastHit::Act) => match (step, name) {
                (NextStep::SeekAgain, Some(name)) => cx.actions.extend([act(CinematicAction::Dismiss), act(CinematicAction::Play(name))]),
                (NextStep::StopAgain, _) => cx.actions.push(act(CinematicAction::Stop)),
                _ => {
                    cx.app.info(does);
                    cx.actions.push(act(CinematicAction::Dismiss));
                }
            },
            Some(ToastHit::Close) => cx.actions.push(act(CinematicAction::Dismiss)),
            None => {}
        }
    }
}

impl Screen for Cinematic {
    fn id(&self) -> &'static str {
        "cinematic"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        page == Page::Cinematics && shows(app)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = cx.room;
        self.asked(cx);
        cx.app.sync_cinematics();
        // Playing here goes with the clock: `seek` moves the game along.
        if cx.app.cinematics.preview.is_some() {
            cx.actions.push(act(CinematicAction::Tick));
            crate::perf::keep_drawing("cinematic");
        }
        cx.app.frame.dock_seen.push((dock::Panel::Cinematics, dock::Area::new(x, y, w, h)));
        self.keys(cx);
        self.settle(cx);
        self.start.follow(cx.app);
        let start = self.start.shows(cx.app);
        self.stage.draw(cx, start);
        if start {
            ui.set_cursor_screen_pos([x, y]);
            self.start.draw(cx);
        }
        Self::problem(cx, [x + space::WORD, y + space::WORD]);
        crate::theme::settle_cursor(ui);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![
            Pane::new(TREE, "Cinematic", Icon::Film, Place::Left).size(size::LEFT.0),
            Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0),
            Pane::new(TIMELINE, "Timeline", Icon::Clock, Place::Foot).size(tracks::HIGH),
        ];
        if app.cinematic_drafts.active.is_some() {
            panes.push(Pane::new(DRAFT, "Script draft", Icon::Script, Place::Right).size(size::RIGHT.0));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Left).then_some(TREE)
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            TREE => self.tree.draw(cx),
            TIMELINE => self.tracks.draw(cx),
            DRAFT => {
                let room = cx.room;
                super::parts::old(cx.ui, "##cine-draft", room, || crate::ui::cinematic_drafts::draw(cx.ui, cx.app, cx.actions));
            }
            _ => self.side.draw(cx),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        tools::draw(cx);
    }

    fn status(&self, app: &App) -> Status {
        let tool = &app.cinematics;
        let mut cells = Vec::new();
        let hint = if let Some(Ok(said)) = &tool.game {
            words::sentence(said)
        } else if self.start.shows(app) || own(app).is_some_and(|(_, line)| line.main.content_end() == 0) {
            "Drag a character, a sound or a saved shot onto the timeline to begin.".to_owned()
        } else if fixed(app).is_some() {
            "This is the level's own. A bar that moves is one its script can hold; Make it mine changes everything.".to_owned()
        } else {
            "Space plays it here. \u{2318}Return plays it in the game from this moment.".to_owned()
        };
        if tool.length() == 0 {
            cells.push(Cell { id: "cine-time", words: "Nothing to play".into(), does: "There is no shot, line or sound in it yet", acts: false });
        } else {
            let tick = tool.shown_tick();
            let words = format!("{:.2} of {:.2} s", secs(tick), secs(tool.length()));
            cells.push(Cell { id: "cine-time", words, does: "Where the playhead is, and how long it all is. Press to go to the start", acts: true });
            cells.push(Cell { id: "cine-frame", words: format!("frame {tick}"), does: "The game's own count, 30 a second. Press to write times this way", acts: true });
        }
        if let Some((doc, _)) = own(app)
            && !doc.watching.bars
        {
            cells.push(Cell { id: "cine-bars", words: "No black bars".into(), does: "It plays over the whole picture. While it plays, at the right, changes this", acts: false });
        }
        let running = app.cinematic_can_look();
        let (words, does) = if running && in_game(app) {
            ("Stop it in the game", "The game plays this cinematic or stands at a moment of it. Press to put the game back (Esc)")
        } else if running {
            ("Game running", "The game is up: it shows a change at once")
        } else {
            ("Game not running", "Press to start the game on this level")
        };
        cells.push(Cell { id: "cine-game", words: words.into(), does, acts: !running || in_game(app) });
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "cine-time" => tracks::to(cx.actions, 0),
            "cine-frame" => {
                let view = cx.app.cinematics.view;
                let time = if view.time == TimeDisplay::Frames { TimeDisplay::Seconds } else { TimeDisplay::Frames };
                cx.actions.push(act(CinematicAction::View(script::View { time, ..view })));
            }
            "cine-game" if in_game(cx.app) && cx.app.cinematic_can_look() => cx.actions.push(act(CinematicAction::Stop)),
            "cine-game" => cx.studio.play.play.request(Request::Play),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
