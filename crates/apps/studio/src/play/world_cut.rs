//! When the World can show the game's first level frame
//! (docs/apps/studio/game-view.md, "No loading screens").
//!
//! A game reports its level's map as soon as the level's cache is read,
//! seconds before the level is drawn, and its picture ring carries
//! whatever the game presents meanwhile: black, a fade, a cache-copy
//! percentage, a lobby. The World shows a progress indicator until the game is in
//! the level ([`in_level`]) and a frame presented after that moment is in
//! the ring; then it cuts to the game.
//!
//! [`Cut`] is fed every `session.status` the link polls
//! ([`Cut::observe`]) and asked about the ring's newest frame
//! ([`Cut::shows`]). It starts over for every game Studio pairs with, for
//! every map reload Studio asks for and when the game names another map.
//! Once cut, it stays cut: a status that reads as a load on the same map
//! (an at-rest game whose thread reached no boundary for a while answers
//! `loading`) never takes the live picture back to the wait line.
use agent_proto::{At, Phase};

/// Whether `at` is a level's gameplay or cutscene, not a load, the main
/// menu or a lobby. A held or paused game reads as its level (the agent's
/// pause loop keeps the phase).
pub fn in_level(at: &At) -> bool {
    matches!(at.phase, Phase::Gameplay | Phase::Cinematic)
        && matches!(at.mode.as_deref(), Some("campaign" | "multiplayer"))
}

/// Whether `at` is the main menu's map on its menu: the level of a game
/// started on the main menu (`play::launch::is_main_menu`, a cinematic
/// preview of the menu's flythrough), never of one started on a level.
pub fn on_main_menu(at: &At) -> bool {
    matches!(at.phase, Phase::Menu)
        && at.mode.as_deref() == Some("main_menu")
        && at.map.as_deref().is_some_and(|m| m.eq_ignore_ascii_case(boot::level_boot::MAIN_MENU))
}

/// The World's cut to the game's picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    /// The game's present count at the first status of the current stretch
    /// in a level. `None` while the game is loading, in a menu or a lobby,
    /// or not yet polled.
    since: Option<u64>,
    /// The map the cut was made on.
    map: Option<String>,
    /// The game was started on the main menu: its menu is its level
    /// ([`on_main_menu`]). Kept over [`Cut::reset`]; set at each launch.
    menu: bool,
    /// A reload of a level Studio draws from the editor camera
    /// ([`Cut::reload`]): its first frames are drawn from the game's own
    /// camera (the load released `render.view`), so the cut also waits
    /// for the editor's eye to be placed again.
    eye: Option<Eye>,
}

/// Where a reload's editor eye is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Eye {
    /// The game answered a `render.view` placement after the level was up.
    placed: bool,
    /// The present count of the first status after that answer.
    since: Option<u64>,
}

/// How many frames past the level's first a reload's cut waits for the
/// editor eye before it shows the game's own view: a game that never
/// answers the placement is never hidden for good.
pub const EYE_WAIT_FRAMES: u64 = 90;

impl Cut {
    /// Take in a polled status. `reloading` is a map reload Studio asked
    /// for that has not finished: the old level's frames give way to the
    /// load, so the stretch starts again after it.
    pub fn observe(&mut self, at: &At, reloading: bool) {
        let other_map = at.map.is_some() && at.map != self.map;
        if reloading {
            self.since = None;
            self.map = None;
            if let Some(eye) = &mut self.eye {
                *eye = Eye::default();
            }
            return;
        }
        if other_map && self.since.is_some() {
            self.reset();
        }
        if self.since.is_none() && self.reached(at) {
            self.since = Some(at.present);
            self.map = at.map.clone();
        }
        if let Some(eye) = &mut self.eye
            && eye.placed
            && eye.since.is_none()
        {
            eye.since = Some(at.present);
        }
    }

    /// Whether the game being launched is the main menu ([`on_main_menu`]).
    pub fn expect_menu(&mut self, menu: bool) {
        self.menu = menu;
    }

    /// Whether `at` is the game in its level: [`in_level`], or the main
    /// menu for a game started on it.
    pub fn reached(&self, at: &At) -> bool {
        in_level(at) || (self.menu && on_main_menu(at))
    }

    /// A new game: wait for the level again.
    pub fn reset(&mut self) {
        self.since = None;
        self.map = None;
        self.eye = None;
    }

    /// A reload asked for: wait for the level again and, with `eye`
    /// (Studio places the game's view: the editor or free camera), for
    /// the editor's eye in it, so the reloaded level is first seen from
    /// where the camera was, never from the game's spawn
    /// (docs/apps/studio/game-view.md, "No loading screens").
    pub fn reload(&mut self, eye: bool) {
        self.reset();
        self.eye = eye.then(Eye::default);
    }

    /// Whether the cut waits for the editor's eye to be placed again: the
    /// level is up after a [`Cut::reload`] and no placement has answered.
    pub fn wants_eye(&self) -> bool {
        self.since.is_some() && self.eye.is_some_and(|e| !e.placed)
    }

    /// The game answered a `render.view` placement. One that answers
    /// before the reloaded level is up was the old level's.
    pub fn eye_placed(&mut self) {
        if self.since.is_some()
            && let Some(eye) = &mut self.eye
        {
            eye.placed = true;
        }
    }

    /// Whether the World shows a ring frame presented at `present`: one
    /// drawn after the game was seen in its level and, after a reload,
    /// after the editor's eye was placed in it.
    pub fn shows(&self, present: u64) -> bool {
        let Some(since) = self.since.filter(|&since| present > since) else {
            return false;
        };
        match self.eye {
            None => true,
            Some(Eye { since: Some(eye), .. }) => present > eye,
            Some(_) => present > since + EYE_WAIT_FRAMES,
        }
    }

    /// Whether the game is still on its way into the level.
    pub fn waiting(&self) -> bool {
        self.since.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::Boundary;

    fn at(phase: Phase, mode: Option<&str>, present: u64) -> At {
        At {
            tick: Some(1),
            ticks: 1,
            activation: 1,
            map_ticks: 1,
            present,
            map: Some("ascension".into()),
            mode: mode.map(str::to_owned),
            bsp: Some(0),
            phase,
            paused: false,
            boundary: Boundary::Tick,
        }
    }

    #[test]
    fn studios_frame_stays_until_a_frame_after_the_level_is_reached() {
        let mut cut = Cut::default();
        // Booting: no status yet, then the load with the level's map named.
        assert!(cut.waiting() && !cut.shows(1));
        cut.observe(&at(Phase::Loading, None, 40), false);
        assert!(cut.waiting());
        assert!(!cut.shows(41), "a loading frame never shows");
        // The level is up at present 90: frames up to it are the load's.
        cut.observe(&at(Phase::Gameplay, Some("multiplayer"), 90), false);
        assert!(!cut.waiting());
        assert!(!cut.shows(90), "the frame presented as the level came up may be the load's");
        assert!(cut.shows(91), "the next frame is the level's: cut to the game");
        // Later polls keep the first moment.
        cut.observe(&at(Phase::Gameplay, Some("multiplayer"), 200), false);
        assert!(cut.shows(91));
    }

    #[test]
    fn menus_lobbies_and_loads_are_never_the_level() {
        let mut cut = Cut::default();
        // The bots path hosts a lobby on the main menu before the level.
        cut.observe(&at(Phase::Menu, Some("main_menu"), 10), false);
        assert!(cut.waiting() && !cut.shows(11));
        // A mode the game does not name is not a level either.
        cut.observe(&at(Phase::Gameplay, None, 12), false);
        assert!(cut.waiting());
        // A campaign cutscene and a held level are the level.
        cut.observe(&at(Phase::Cinematic, Some("campaign"), 30), false);
        assert!(cut.shows(31));
        let mut held = Cut::default();
        let mut paused = at(Phase::Gameplay, Some("campaign"), 50);
        paused.paused = true;
        held.observe(&paused, false);
        assert!(held.shows(51), "ick's held start shows its first level frame");
    }

    #[test]
    fn the_main_menu_is_the_level_only_of_a_game_started_on_it() {
        let mut menu = at(Phase::Menu, Some("main_menu"), 20);
        menu.map = Some("mainmenu".into());
        // A level's game that fell back to the menu never cuts.
        let mut level = Cut::default();
        level.observe(&menu, false);
        assert!(level.waiting() && !level.reached(&menu));
        // The menu's own game cuts at its menu, held or not, and keeps it
        // over a reset.
        let mut cut = Cut::default();
        cut.expect_menu(true);
        cut.observe(&at(Phase::Loading, None, 10), false);
        assert!(cut.waiting());
        cut.observe(&menu, false);
        assert!(!cut.waiting() && cut.shows(21));
        cut.reset();
        menu.paused = true;
        cut.observe(&menu, false);
        assert!(cut.shows(21));
        // Another map's menu is not it.
        let mut other = menu.clone();
        other.map = Some("ascension".into());
        assert!(!on_main_menu(&other) && on_main_menu(&menu));
    }

    #[test]
    fn a_reload_or_a_new_game_goes_back_to_studios_frame() {
        let mut cut = Cut::default();
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 100), false);
        assert!(cut.shows(101));
        // Studio asked for a map reload: the old level is still up when
        // the status comes, but its next frames are the reload's.
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 120), true);
        assert!(!cut.shows(121));
        cut.observe(&at(Phase::Loading, Some("campaign"), 130), false);
        assert!(!cut.shows(131));
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 160), false);
        assert!(!cut.shows(160) && cut.shows(161));
        // A load of another map from elsewhere (game.load) starts over.
        let mut other = at(Phase::Loading, Some("campaign"), 170);
        other.map = Some("coagulation".into());
        cut.observe(&other, false);
        assert!(cut.waiting() && !cut.shows(171));
        // A new game: start over.
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 180), false);
        cut.reset();
        assert!(cut.waiting() && !cut.shows(500));
    }

    /// The owner's report: an edit reloads the level and the World jumps
    /// to the game's spawn view before the editor camera comes back. A
    /// reload of a level drawn from the editor camera shows no frame until
    /// the camera's placement has answered in the reloaded level.
    #[test]
    fn a_reload_is_first_seen_from_the_editor_camera() {
        let mut cut = Cut::default();
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 100), false);
        assert!(cut.shows(101));
        cut.reload(true);
        // The old level's placement answer does not count.
        cut.eye_placed();
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 110), true);
        cut.observe(&at(Phase::Loading, Some("campaign"), 130), false);
        assert!(cut.waiting() && !cut.wants_eye());
        // The level is up: the camera may go, the frames are the spawn's.
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 160), false);
        assert!(!cut.waiting() && cut.wants_eye());
        assert!(!cut.shows(161), "drawn from the game's own camera");
        cut.eye_placed();
        assert!(!cut.wants_eye());
        assert!(!cut.shows(165), "the status after the answer names the frame");
        cut.observe(&at(Phase::Gameplay, Some("campaign"), 170), false);
        assert!(!cut.shows(170) && cut.shows(171));
        // A placement that never answers hides the level for a moment only.
        let mut stuck = Cut::default();
        stuck.reload(true);
        stuck.observe(&at(Phase::Gameplay, Some("campaign"), 200), false);
        assert!(!stuck.shows(200 + EYE_WAIT_FRAMES));
        assert!(stuck.shows(201 + EYE_WAIT_FRAMES));
        // Playing as the Spartan, Studio places no view: the level's first
        // frame shows.
        let mut player = Cut::default();
        player.reload(false);
        player.observe(&at(Phase::Gameplay, Some("campaign"), 300), false);
        assert!(player.shows(301));
    }

    /// The owner's report: "Preparing the live view of coagulation…" over
    /// the live picture. A game at rest whose thread reached no boundary
    /// for a while answers its status as a load; the picture on show stays,
    /// and the wait line never comes back while the view is live.
    #[test]
    fn once_live_a_status_read_as_a_load_keeps_the_picture() {
        let mut cut = Cut::default();
        cut.observe(&at(Phase::Gameplay, Some("multiplayer"), 10), false);
        assert!(cut.shows(11));
        for present in [20, 30, 40] {
            cut.observe(&at(Phase::Loading, Some("multiplayer"), present), false);
            assert!(!cut.waiting() && cut.shows(present + 1), "still live at {present}");
            cut.observe(&at(Phase::Gameplay, Some("multiplayer"), present + 5), false);
            assert!(cut.shows(present + 6));
        }
    }
}
