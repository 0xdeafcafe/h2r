//! The game Studio starts and ends on its own under `GameStart::Auto`
//! (docs/apps/studio/level-view.md, "What needs the game"): it warms up
//! behind the renderer's picture when the machine is quiet, and goes when
//! nothing has needed it for a while.
//!
//! ```text
//!  renderer alone ──quiet, with room (play::room)──> warm: the renderer's
//!    ^    │                                          picture stays
//!    │    └──a need (play::need)──> the game's picture <──a need──┘
//!    │                                   │ nothing needed it for minutes
//!    └── the game ends <── the renderer's picture, once it is up to date
//! ```

use std::time::{Duration, Instant};

use super::pair::GameStart;
use super::possession;
use super::warm::{Event as WarmEvent, PlayState};
use super::{Play, Waiting, room};
use crate::App;
use crate::app::world::GameAt;
use scenario_edit::BlockKind;

/// The renderer's picture is on show this long before the game ends.
const SHOWN: Duration = Duration::from_millis(250);
/// How long the renderer may take to draw what the World looks at. A camera
/// that never rests is tried again after another wait.
const CATCH_UP: Duration = Duration::from_secs(60);
/// How long after the running game was last read it counts as being read.
const READ: Duration = Duration::from_secs(5);
/// How long a vehicle of the level may take to be there to get into.
const GET_IN: Duration = Duration::from_secs(20);

/// Whose picture the World shows while a game of Studio's own is there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Behind {
    /// The game's, once it is whole (`level_view::handover`).
    #[default]
    No,
    /// The renderer's: the game was started unasked on the level that opened
    /// at this `world_rev`.
    Warm(u64),
    /// The game is about to end. The renderer catches up out of sight since
    /// then, and is on show since `shown`.
    Going { since: Instant, shown: Option<Instant> },
}

#[derive(Debug, Default)]
pub(super) struct Upkeep {
    behind: Behind,
    /// The level a game was started for unasked: once a level.
    warmed: Option<u64>,
    /// Since when the renderer's whole picture of the level has been there.
    whole: Option<(u64, Instant)>,
    /// When something last needed the game.
    used: Option<Instant>,
    /// The vehicle to get into once somebody plays, on the level that opened
    /// then, and how long it is waited for.
    getting_in: Option<(u64, (BlockKind, usize), Instant)>,
}

impl Upkeep {
    /// The renderer's picture stays in the World though there is a game.
    pub(super) fn renderer_stays(&self) -> bool {
        matches!(self.behind, Behind::Warm(_) | Behind::Going { shown: Some(_), .. })
    }

    /// The game runs and nobody has needed it.
    pub(super) fn is_warm(&self) -> bool {
        matches!(self.behind, Behind::Warm(_))
    }

    /// Something needs the game now.
    pub(super) fn needed(&mut self, now: Instant) {
        self.behind = Behind::No;
        self.used = Some(now);
    }
}

impl Play {
    /// Once a frame.
    pub(super) fn drive_upkeep(&mut self, app: &mut App, now: Instant) {
        self.drive_getting_in(app, now);
        self.drive_cost(app, now);
        let world = app.session.world_rev();
        let auto = app.pairing.game_start() == GameStart::Auto;
        if !auto || matches!(self.upkeep.behind, Behind::Warm(on) if on != world) {
            self.upkeep.behind = Behind::No;
        }
        self.warm_failed(app);
        let whole = app.pairing.level_view.whole(world);
        self.upkeep.whole = whole.then(|| self.upkeep.whole.filter(|(on, _)| *on == world).unwrap_or((world, now)));

        let machine = host_shell::machine();
        let warm_off = self.warm_off(app, &machine, now);
        if warm_off.is_none() {
            app.log_debug("the game is started behind the picture: the machine is quiet");
            self.upkeep.warmed = Some(world);
            self.upkeep.behind = Behind::Warm(world);
            self.rest_tried = None;
            app.pairing.game_wanted = Some(world);
        }

        let kept = self.kept_by(app, now);
        if !auto || self.child.is_none() || kept.is_some() {
            self.upkeep.used = Some(now);
            if matches!(self.upkeep.behind, Behind::Going { .. }) {
                self.upkeep.behind = Behind::No;
            }
        }
        let unused = now.saturating_duration_since(*self.upkeep.used.get_or_insert(now));
        if unused >= room::lets_go_after(&machine) {
            self.go(app, now);
        }
        app.pairing.game_own = super::need::Told {
            warm_off,
            warmed: self.upkeep.is_warm(),
            unused: self.child.is_some().then_some(unused),
            kept: kept.filter(|_| self.child.is_some()),
            going: matches!(self.upkeep.behind, Behind::Going { .. }),
        };
    }

    /// One more step of a game that is no longer needed: the renderer draws
    /// what the World looks at, then the World shows it, then the game ends.
    fn go(&mut self, app: &mut App, now: Instant) {
        let world = app.session.world_rev();
        let (since, shown) = match self.upkeep.behind {
            // The renderer's picture is the one on show.
            Behind::Warm(_) => return self.end_unused(app, now),
            Behind::Going { since, shown } => (since, shown),
            Behind::No => (now, None),
        };
        if now.saturating_duration_since(since) >= CATCH_UP {
            self.upkeep.needed(now);
            return;
        }
        if let Some(picture) = app.pairing.level_view.place(now) {
            picture.poll(now);
        }
        let shown = if app.pairing.level_view.rests(world) { Some(shown.unwrap_or(now)) } else { None };
        self.upkeep.behind = Behind::Going { since, shown };
        if shown.is_some_and(|at| now.saturating_duration_since(at) >= SHOWN) {
            self.end_unused(app, now);
        }
    }

    fn end_unused(&mut self, app: &mut App, now: Instant) {
        app.log_debug("the game was ended: nothing has needed it for a while");
        self.let_go(app, WarmEvent::Release);
        app.pairing.game_wanted = None;
        self.handover = Default::default();
        self.upkeep.needed(now);
    }

    /// A game started unasked that did not come up is nobody's failure: the
    /// level is drawn as before, and the next need starts one again.
    fn warm_failed(&mut self, app: &mut App) {
        if !self.upkeep.is_warm() || app.pairing.start_failure.is_none() {
            return;
        }
        let why = app.pairing.start_failure.take().unwrap_or_default();
        app.log_only(format!("The game did not start behind the picture: {why}"));
        self.let_go(app, WarmEvent::Release);
        app.pairing.exited = None;
        app.pairing.game_wanted = None;
        self.upkeep.behind = Behind::No;
    }

    /// Why the game does not warm up now.
    fn warm_off(&self, app: &App, machine: &host_shell::Machine, now: Instant) -> Option<&'static str> {
        let world = app.session.world_rev();
        let p = &app.pairing;
        if p.game_start() != GameStart::Auto {
            return Some("The game does not start by itself: see Start the game");
        }
        if !p.game_warms {
            return Some("Getting the game ready early is switched off");
        }
        if self.child.is_some() || self.is_paired() || self.link_open() {
            return Some("A game runs already");
        }
        if self.upkeep.warmed == Some(world) {
            return Some("It was started for this level already");
        }
        if !app.session.is_open() || p.wants_game(world) || p.run.is_stopped(app.session.map_name()) || self.waiting != Waiting::Idle {
            return Some("The level is not at rest");
        }
        if app.loads.busy() || app.rebuild.busy() || self.builds_package() {
            return Some("ick is working");
        }
        let whole = self.upkeep.whole.map(|(_, at)| now.saturating_duration_since(at));
        room::warm_up(machine, &p.hand, whole, now)
    }

    /// Why Studio's game stays though nobody plays, or none when it can go.
    fn kept_by(&self, app: &App, now: Instant) -> Option<&'static str> {
        let p = &app.pairing;
        let on_level = self.own_document.as_deref().zip(app.session.map_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        let rests = p.play_state == PlayState::Warm || (p.play_state == PlayState::Idle && p.held);
        let why = [
            (!self.own_game() || !self.is_paired(), "It is starting, or ick did not start it"),
            (!on_level || !rests || self.waiting != Waiting::Idle, "It is being played"),
            (p.play_due.is_some() || self.upkeep.getting_in.is_some(), "Something waits for it"),
            (p.trying.on.is_some() || p.possession.label().is_some() || p.input.captured(), "Something is tried in it"),
            (self.own_forge || self.film.is_some() || self.package_preview.is_some(), "It was started for something else"),
            (!p.pending.is_empty() || self.edit_in_flight(), "It has yet to take the last edits"),
            (app.cinematics.possessed.is_some() || app.cinematics.take.is_some() || app.cinematics.seek.busy(), "A scene is played in it"),
            (app.profiler.recording(now).is_some() || p.level_view.compares(), "It is being measured"),
            (app.rebuild.busy(), "It is being rebuilt"),
            (app.game_window.popped(), "The Game window shows it"),
            (p.game_read.is_some_and(|at| now.saturating_duration_since(at) < READ), "Its values are being read"),
            (p.level_view.unwatched, "An agent may be using it"),
            (p.level_view.failure().is_some() || !p.level_view.runs(), "Nothing else draws the level"),
        ];
        why.into_iter().find(|(is, _)| *is).map(|(_, why)| why)
    }

    fn drive_cost(&self, app: &mut App, now: Instant) {
        let world = app.session.world_rev();
        let view = &app.pairing.level_view;
        let (pid, since) = (view.pid(), view.asked_at(world));
        let (first, whole) = (view.shows(world), view.whole(world));
        let up = self.child.is_some() && self.picture_shown(app);
        let cost = &mut app.pairing.cost;
        cost.renderer.is(pid);
        cost.renderer.clock.from(since);
        cost.renderer.clock.see(now, first, whole);
        cost.game.is(self.child.as_ref().map(|c| c.id()));
        cost.game.clock.from(self.child.as_ref().and(self.spawned_at));
        cost.game.clock.see(now, up, up && self.handover.is_done());
    }

    /// **Get in** a vehicle of the level where nobody plays yet: the player
    /// is put beside it, and in it once the game has both.
    pub(super) fn get_in(&mut self, app: &mut App, entry: (BlockKind, usize), now: Instant) {
        if let Ok(unit) = possession::placed(app, entry) {
            if let Err(why) = possession::take_over(app, Some(unit)) {
                app.error(why);
            }
            return;
        }
        let Some(beside) = possession::beside(app, entry) else {
            app.error("Get in: the level no longer has it");
            return;
        };
        self.upkeep.getting_in = Some((app.session.world_rev(), entry, now + GET_IN));
        self.walk_here(app, Some(beside));
    }

    fn drive_getting_in(&mut self, app: &mut App, now: Instant) {
        let Some((world, entry, until)) = self.upkeep.getting_in else { return };
        // Stop, or another level, calls it off.
        let gone = world != app.session.world_rev() || !matches!(app.game_at(), GameAt::Here) || app.pairing.start_failure.is_some();
        if gone {
            self.upkeep.getting_in = None;
            return;
        }
        match possession::placed(app, entry) {
            // Who is near is being read: it is asked for after that.
            Ok(_) if app.pairing.possession.busy() => {}
            Ok(unit) => {
                self.upkeep.getting_in = None;
                if let Err(why) = possession::take_over(app, Some(unit)) {
                    app.error(why);
                }
            }
            Err(why) if now >= until => {
                self.upkeep.getting_in = None;
                app.error(format!("Get in: {why}"));
            }
            Err(_) => {}
        }
    }

    /// What calls a Get in off besides its time: Stop, or anything else
    /// asked of the player.
    pub(super) fn drop_getting_in(&mut self) {
        self.upkeep.getting_in = None;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::play::pair::Request;
    use crate::play::testing::{Temp, fake::Game};
    use crate::play::tests::{editor, paired};
    use agent_proto::sim::SessionKind;

    /// The level as it is until something needs the game: the reasons not to
    /// start one early, the setting's first.
    #[test]
    fn a_game_warms_up_once_a_level_and_only_when_it_may() {
        let t = Temp::new("upkeep-warm");
        let mut app = editor(&t);
        let mut play = Play::default();
        let now = Instant::now();
        let quiet = room::tests::quiet();
        app.pairing.set_game_start(GameStart::Play);
        assert!(play.warm_off(&app, &quiet, now).unwrap().starts_with("The game does not start by itself"));
        app.pairing.set_game_start(GameStart::Auto);
        app.pairing.game_warms = false;
        assert_eq!(play.warm_off(&app, &quiet, now), Some("Getting the game ready early is switched off"));
        app.pairing.game_warms = true;
        play.upkeep.warmed = Some(app.session.world_rev());
        assert_eq!(play.warm_off(&app, &quiet, now), Some("It was started for this level already"));
        play.upkeep.warmed = None;
        assert!(play.warm_off(&app, &quiet, now).is_some(), "no picture of the level is whole yet");
    }

    /// Studio's own game at rest on the open level, with the renderer's
    /// picture of it beside.
    fn at_rest(tag: &str) -> (Temp, Game, App, Play, Instant) {
        let (t, game, mut app, mut play) = paired(tag, "example", SessionKind::Local);
        play.child = Some(std::process::Command::new("sleep").arg("60").spawn().unwrap().into());
        play.child_endpoint = Some(crate::play::Endpoint::Unix(game.path.clone()));
        play.own_document = Some("example".into());
        app.pairing.set_game_start(GameStart::Auto);
        app.pairing.play_state = PlayState::Warm;
        let now = Instant::now();
        crate::play::level_view::tests::on_show(&t, &mut app, now);
        play.drive_upkeep(&mut app, now);
        (t, game, app, play, now)
    }

    /// Nothing needed it for minutes: the renderer's picture is put on show,
    /// and then the game ends.
    #[test]
    fn a_game_nothing_needs_ends_behind_the_renderers_picture() {
        let (_t, _game, mut app, mut play, t0) = at_rest("upkeep-ends");
        let late = t0 + Duration::from_secs(301);
        assert_eq!(play.kept_by(&app, t0), None);
        assert!(!play.upkeep.renderer_stays());
        play.drive_upkeep(&mut app, late);
        assert!(play.upkeep.renderer_stays() && play.is_paired(), "the picture first");
        assert!(app.pairing.game_own.going);
        play.drive_upkeep(&mut app, late + SHOWN);
        assert!(!play.is_paired());
        assert_eq!(play.upkeep.behind, Behind::No);
        assert!(!app.pairing.wants_game(app.session.world_rev()), "and no other starts");
    }

    /// What uses the game keeps it, however long.
    #[test]
    fn a_game_that_is_used_stays() {
        let (_t, _game, mut app, mut play, t0) = at_rest("upkeep-kept");
        let late = t0 + Duration::from_secs(301);
        let world = app.session.world_rev();
        app.pairing.play_state = PlayState::Playing;
        assert_eq!(play.kept_by(&app, late), Some("It is being played"));
        app.pairing.play_state = PlayState::Warm;
        app.pairing.play_due = Some((world, Request::Play));
        assert_eq!(play.kept_by(&app, late), Some("Something waits for it"));
        app.pairing.play_due = None;
        app.pairing.level_view.unwatched = true;
        assert_eq!(play.kept_by(&app, late), Some("An agent may be using it"));
        app.pairing.level_view.unwatched = false;
        app.pairing.reads_game(late);
        assert_eq!(play.kept_by(&app, late), Some("Its values are being read"));
        play.drive_upkeep(&mut app, late);
        assert!(play.is_paired() && !play.upkeep.renderer_stays());
        assert_eq!(play.kept_by(&app, late + READ), None, "read no longer");
        // A game paired by hand is not ick's to end.
        play.child_endpoint = None;
        assert!(play.kept_by(&app, late + READ).is_some());
    }

    /// The game that warms up stays behind the renderer's picture until
    /// something needs it.
    #[test]
    fn a_warm_game_is_shown_once_it_is_needed() {
        let now = Instant::now();
        let mut upkeep = Upkeep { behind: Behind::Warm(1), ..Upkeep::default() };
        assert!(upkeep.is_warm() && upkeep.renderer_stays());
        upkeep.needed(now);
        assert!(!upkeep.is_warm() && !upkeep.renderer_stays());
    }
}
