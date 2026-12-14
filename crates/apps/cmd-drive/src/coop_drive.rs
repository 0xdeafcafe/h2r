//! `h2 coop test --drive`: the menus pressed for every game, on what each
//! game says (docs/live/coop/live-coop.md section 12.6). Each game runs with
//! `H2_UI_WATCH=1`, so it prints `ui: screen 0x..` whenever the screen
//! player one's input goes to changes (`boot::ui_watch`); a [`Driver`] per
//! game reads those and the co-op lines of every game, and asks for one
//! press at a time, which the harness sends as `input.pad` on the game's
//! agent socket. Every press waits on a screen or a line, never on time
//! alone, and every wait has a timeout; each press is said as
//! `coop-drive: Alpha: press a on screen 0x09 (Xbox Live)`.
//!
//! The paths (screens as `boot::ui_watch` names them; the main menu
//! reads as no screen, so "the main menu" is no screen once the game has
//! said `coop-live: lobby mode`, which it does on reaching it):
//!
//! * Every game: no press until the main menu, which the coop-test data
//!   reaches by itself with a signed-in profile; without one, A on the
//!   title screen and the new profile's dialogs, DOWN, A on the account
//!   picker (at most [`BOOT_PRESSES`], from [`BOOT_WAIT_MS`] after the
//!   first chance to press); then DOWN, A for Xbox Live, which
//!   opens the players' screen (`0x1e`) in mode 3; A there opens the Xbox
//!   Live menu (`0xba`). A wrong main menu row shows in what it opened
//!   (the players' screen in mode 1 or 2, or the campaign's `0xee`), and
//!   is backed out of and corrected.
//! * The host: from the row the Live menu restores to Co-op Campaign (row
//!   4), A; once `coop-live: hosting`, it waits for every lobby guest's
//!   `coop-live: guest: joined`, then A on Start Game (the lobby's row 0,
//!   `0x250fb3`), again if the start isn't seen.
//! * A guest: B back to the main menu (through the players' screen),
//!   where the invitation reader runs (12.1), and a cursor move there once
//!   it has accepted (the reader runs on an event). A dialog or the
//!   players' screen in mode 4 after that gets A (that is the invitation
//!   being taken). If the game hasn't joined within [`INVITE_WAIT_MS`] of
//!   its acceptance, Xbox Live again, Custom Game Browser (row 5), and A on
//!   the first game once the browser has probed one.
//! * The late guest: the same, its fallback held until
//!   [`LATE_MS`] after the host invited it, so it joins in progress.
//! * An imported campaign's level ([`Driver::with_target`], the host only;
//!   docs/live/coop/live-coop-test.md 12.7): before Xbox Live, A on
//!   Campaign, then on what `ui.campaign` says ([`Driver::campaign`]; the
//!   pages read as no screen): New Campaign on its home page, the game's
//!   row in the picker, which sets the game (the lobby's level list shows
//!   the last game picked, docs/games/h1-runtime/campaign-picker.md); its
//!   levels page, then B three times back to the main menu. Once `coop-live: hosting`, in the lobby, by the rows
//!   `ui.audit` reads ([`Driver::rows`]): Game Setup, its Change Level, the
//!   level's row by its name, then B and up to Start Game.

use std::collections::BTreeSet;

use agent_proto::sim::menu::{Mode, inserted_rows};

use crate::coop_level::Target;

use crate::bots_drive::map::Rows;

/// Screen ids, the players' screen's modes and the menu rows, shared with
/// `h2 agent sim lobby` (`agent_proto::sim::menu`).
pub use agent_proto::sim::menu::{
    BROWSER, BROWSER_ROW, CAMPAIGN_SCREENS, COOP_ROW, JOIN_SCREEN, LIVE_MENU, MAIN_LIVE_ROW,
    MAIN_MENU, MODE_INVITE, MODE_LIVE, MODE_SPLIT, MODE_SYSTEM_LINK,
};

/// Between two presses: the menus take a press per frame at a few frames
/// a second with three games on one Mac.
pub const GAP_MS: u64 = 700;
/// A screen must hold this long before a press on it.
pub const SETTLE_MS: u64 = 1500;
/// A boot screen that holds this long, with no press for as long, gets
/// its press.
pub const BOOT_SETTLE_MS: u64 = 4000;
/// No boot presses until this long after the first chance to press: a
/// data folder with a signed-in profile reaches the main menu by itself
/// in about 19 s; one without stops on the title screen.
pub const BOOT_WAIT_MS: u64 = 25_000;
/// Boot presses before the driver gives up: the title screen, the new
/// profile's name and its dialogs, and the account picker take about six.
pub const BOOT_PRESSES: u32 = 12;
/// How long a press may take to show its screen or line, with two or
/// three games on the Mac; see [`step_ms`].
pub const STEP_MS: u64 = 15_000;

/// [`STEP_MS`] for a run of `games` games: one step per two games, since
/// sixteen games booting and menu-walking on one Mac take far longer per
/// press than two.
pub fn step_ms(games: usize) -> u64 {
    STEP_MS * (games / 2).max(1) as u64
}
/// A guest waits this long after its acceptance for the game to take the
/// invitation before it joins through the browser.
pub const INVITE_WAIT_MS: u64 = 20_000;
/// A guest that never accepted an invitation looks in the browser after
/// this long on the main menu.
pub const NO_INVITE_MS: u64 = 300_000;
/// The late guest joins this long after the host invited it.
pub const LATE_MS: u64 = 120_000;
/// How long the host waits for its guests before it starts anyway.
pub const LOBBY_WAIT_MS: u64 = 600_000;
/// Retries of one step before the driver gives up on that game.
pub const TRIES: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    /// Waits for these guests in the lobby.
    Host {
        lobby: Vec<String>,
    },
    Guest,
    Late,
}

/// One press to send now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Press {
    pub button: &'static str,
    pub why: String,
    /// The Live menu row the cursor was on, as far as the driver knows.
    pub row: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// To the main menu.
    Boot,
    /// DOWN, A sent on the main menu; waiting for the Live menu.
    ToLive {
        at: u64,
        tries: u32,
    },
    /// The host's row press sent; waiting for `coop-live: hosting`.
    Hosting {
        at: u64,
        tries: u32,
    },
    /// The host waits for its guests.
    Lobby {
        since: u64,
    },
    /// Start Game pressed; waiting for the start.
    Starting {
        at: u64,
        tries: u32,
    },
    /// A guest went back to the main menu; waiting for the invitation.
    Waiting {
        since: u64,
        nudged: bool,
    },
    /// The browser row pressed; waiting for the browser.
    ToBrowser {
        at: u64,
        tries: u32,
    },
    /// The browser is open: A on the first game once it has probed one.
    Browsing {
        since: u64,
        pressed: Option<u64>,
        tries: u32,
    },
    /// The game picker (an imported campaign), from the main menu.
    PickGame {
        at: u64,
        tries: u32,
        phase: PickPhase,
    },
    /// The lobby's Change Level, then its level list.
    PickLevel {
        at: u64,
        tries: u32,
        phase: LevelPhase,
    },
    Done,
    Stuck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickPhase {
    /// A on Campaign sent; waiting for its home page.
    Opened,
    /// New Campaign pressed; waiting for the game picker.
    Home,
    /// The game's row pressed; waiting for its levels page.
    Chosen,
    /// B presses sent; waiting for the main menu.
    Back,
}

/// What `ui.campaign` says (docs/extensions/agent/agent-api-host.md):
/// the page (`home`, `picker`, `levels`, ..., `other` off the campaign
/// menu), its rows, the focused row and the picked game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CampaignView {
    pub page: String,
    pub rows: Vec<String>,
    pub focused_row: Option<u32>,
    pub game: Option<String>,
}

impl CampaignView {
    /// From a `ui.campaign` result.
    pub fn from_json(v: &serde_json::Value) -> Self {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
        CampaignView {
            page: s("page").unwrap_or_default(),
            rows: v
                .get("rows")
                .and_then(|r| r.as_array())
                .map(|r| r.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            focused_row: v.get("focused_row").and_then(|x| x.as_u64()).map(|x| x as u32),
            game: s("game"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LevelPhase {
    /// In the lobby, before Change Level.
    Opening,
    /// Game Setup pressed; waiting for its Change Level.
    Setup,
    /// Change Level pressed; waiting for the level list.
    List,
    /// The level pressed; waiting for the lobby.
    Closing,
}

/// Whether the host still has to pick its game in the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picked {
    Todo,
    Doing,
    Done,
}

/// One game's driver (module docs). Time is milliseconds since the run
/// started, as the merged log counts it.
#[derive(Debug, Clone)]
pub struct Driver {
    pub tag: String,
    role: Role,
    step: Step,
    screen: Option<u32>,
    screen_since: u64,
    live_row: Option<u32>,
    /// The players' screen's mode.
    mode: Option<u32>,
    /// Rows of ours between Xbox Live and Split Screen on the main menu.
    main_menu_rows: u32,
    /// The game said `coop-live: lobby mode`: it has been at the main menu.
    menu_seen: bool,
    /// Presses on screens met while waiting for the invitation.
    dialog_presses: u32,
    /// The first poll (the harness polls once the agent socket is up).
    first_poll: Option<u64>,
    /// The screen appearance (its `screen_since`) a press was planned on.
    acted: Option<u64>,
    /// The Live menu's cursor: the restored row, then our moves.
    cursor: Option<u32>,
    /// Presses queued for this step, sent [`GAP_MS`] apart.
    queue: Vec<Press>,
    last_press: u64,
    /// Boot presses so far.
    boot_presses: u32,
    /// The last `ui: screen` line: when, and the dialog it names
    /// (`bots_drive::line_dialog`).
    ui_since: Option<u64>,
    dialog: Option<u32>,
    /// The account picker appearance (its `ui_since`) DOWN was sent on.
    picker_down: Option<u64>,
    /// When the game accepted the host's invitation, and when the host
    /// invited this game.
    accepted: Option<u64>,
    invited: Option<u64>,
    /// The game took the invitation (`coop-auto: joining`).
    took: Option<u64>,
    /// The browser probed a game.
    probed: Option<u64>,
    /// The lobby guests seen in the host's session.
    joined: BTreeSet<String>,
    /// Said once each, and what is still to say.
    said: BTreeSet<String>,
    out: Vec<String>,
    /// How long a press may take here ([`step_ms`] of the run's games).
    step_ms: u64,
    /// Signed in once: going back to the Live menu is the fallback.
    fallback: bool,
    /// The imported campaign's level this (host) game plays, when not
    /// Halo 2's default.
    target: Option<Target>,
    picked: Picked,
    /// Game-picker retries so far: kept across the trips back through
    /// [`Step::Boot`], so [`TRIES`] bounds them.
    pick_tries: u32,
    /// The campaign menu as `ui.campaign` last said, and since when.
    campaign: Option<CampaignView>,
    campaign_since: u64,
    /// The campaign view (its `campaign_since`) a press was planned on.
    campaign_acted: Option<u64>,
    /// The focused list `ui.audit` last read (the lobby's level pick),
    /// and when.
    rows: Option<crate::bots_drive::map::Rows>,
    rows_at: u64,
    /// The lobby mode the game last set (the main menu's is
    /// [`MAIN_MENU_MODE`]).
    lobby_mode: Option<u32>,
    /// The Live menu's screen address, learnt from the first window 5
    /// screen after A on the players' screen.
    live_screen: Option<u32>,
    learn_live: bool,
    /// The main menu's cursor row, from its list value's low 16 bits.
    main_row: Option<u32>,
}

/// The main menu's lobby mode (-1).
pub const MAIN_MENU_MODE: u32 = u32::MAX;

impl Driver {
    pub fn new(tag: &str, role: Role) -> Self {
        Driver {
            tag: tag.into(),
            role,
            step: Step::Boot,
            screen: None,
            screen_since: 0,
            live_row: None,
            mode: None,
            main_menu_rows: 0,
            menu_seen: false,
            first_poll: None,
            dialog_presses: 0,
            acted: None,
            cursor: None,
            queue: Vec::new(),
            last_press: 0,
            boot_presses: 0,
            ui_since: None,
            dialog: None,
            picker_down: None,
            accepted: None,
            invited: None,
            took: None,
            probed: None,
            joined: BTreeSet::new(),
            said: BTreeSet::new(),
            out: Vec::new(),
            step_ms: STEP_MS,
            fallback: false,
            target: None,
            picked: Picked::Todo,
            pick_tries: 0,
            campaign: None,
            campaign_since: 0,
            campaign_acted: None,
            rows: None,
            rows_at: 0,
            lobby_mode: None,
            live_screen: None,
            learn_live: false,
            main_row: None,
        }
    }

    /// Whether the harness should read `ui.campaign` for this game: the
    /// host picking its imported campaign's game.
    pub fn wants_campaign(&self) -> bool {
        matches!(self.step, Step::PickGame { .. })
    }

    /// Whether the driver reads the focused list (`ui.audit`): the lobby's
    /// Game Setup, Change Level and the level, found by their text.
    pub fn wants_rows(&self) -> bool {
        matches!(self.step, Step::PickLevel { .. })
    }

    /// The focused list the harness read at `now`.
    pub fn rows(&mut self, now: u64, rows: crate::bots_drive::map::Rows) {
        self.rows = Some(rows);
        self.rows_at = now;
    }

    /// What `ui.campaign` says now.
    pub fn campaign(&mut self, now: u64, view: CampaignView) {
        if self.campaign.as_ref() != Some(&view) {
            self.campaign = Some(view);
            self.campaign_since = now;
        }
    }

    /// The campaign view has held [`SETTLE_MS`] and nothing was planned
    /// on it yet; marks it planned.
    fn campaign_fresh(&mut self, now: u64) -> bool {
        if self.campaign.is_none()
            || now.saturating_sub(self.campaign_since) < SETTLE_MS
            || self.campaign_acted == Some(self.campaign_since)
        {
            return false;
        }
        self.campaign_acted = Some(self.campaign_since);
        true
    }

    /// This driver picks `target`'s game in the picker and its level in
    /// the lobby (the host's; a guest takes the host's lobby).
    pub fn with_target(mut self, target: Option<Target>) -> Self {
        self.target = target;
        self
    }

    /// This driver's step timeout for a run of `games` games ([`step_ms`]).
    pub fn for_games(mut self, games: usize) -> Self {
        self.step_ms = step_ms(games);
        self
    }

    pub fn done(&self) -> bool {
        matches!(self.step, Step::Done | Step::Stuck)
    }

    /// A line of game `from` (any game's: the host counts its guests).
    pub fn line(&mut self, now: u64, from: &str, text: &str) {
        let mine = from == self.tag;
        if mine {
            if text.starts_with("ui: screen ") {
                self.ui_since = Some(now);
                self.dialog = crate::bots_drive::line_dialog(text).and_then(|(_, id)| id);
                if let Some(n) = crate::bots_drive::none_line(text)
                    && self.learn_live
                    && n.window == 5
                    && n.pending.is_none_or(|p| p == 0)
                    && n.active.is_some()
                {
                    self.live_screen = n.active;
                    self.learn_live = false;
                }
            }
            if let Some((mut screen, mut row, mode)) = parse_screen(text) {
                if screen.is_none()
                    && self.menu_seen
                    && let Some(n) = crate::bots_drive::none_line(text)
                    && n.window == 5
                    && n.mask == Some(1)
                    && n.active.is_some()
                    && n.active != self.live_screen
                {
                    self.main_row = n.value.map(|v| v & 0xffff).filter(|r| *r <= 5);
                }
                // The Live menu reads as no screen (run 20261214-153656):
                // the window 5 screen learnt after A on the players' screen,
                // under the main menu's lobby mode (the lobby reuses its
                // address), its cursor in the list value's low 16 bits.
                if screen.is_none()
                    && self.lobby_mode == Some(MAIN_MENU_MODE)
                    && let Some(n) = crate::bots_drive::none_line(text)
                    && n.window == 5
                    && n.active.is_some()
                    && n.active == self.live_screen
                {
                    screen = Some(LIVE_MENU);
                    row = n.value.map(|v| v & 0xffff);
                }
                self.mode = mode;
                self.main_menu_rows = inserted_rows(text);
                if screen != self.screen {
                    self.screen = screen;
                    self.screen_since = now;
                    self.cursor = (screen == Some(LIVE_MENU))
                        .then(|| row.filter(|r| *r <= BROWSER_ROW).unwrap_or(0));
                }
                self.live_row = row;
                return;
            }
            if let Some(m) = text.strip_prefix("coop-live: lobby mode ") {
                self.menu_seen = true;
                self.lobby_mode = m.split(' ').next().and_then(|m| m.parse().ok());
            }
            if text.starts_with("coop-auto: accepting ") {
                self.accepted = Some(now);
            } else if text.starts_with("coop-auto: joining ")
                || text.starts_with("live: join: the game took")
            {
                self.took = Some(now);
            } else if text.starts_with("coop-live: guest: joined ") {
                self.finish(now, "joined the host's session");
            } else if text.starts_with("live: join: qos lookup: ")
                && text.contains(": contacted, ")
                && matches!(self.step, Step::Browsing { .. })
            {
                self.probed.get_or_insert(now);
            }
        }
        if let Role::Host { lobby } = &self.role {
            if !mine
                && lobby.iter().any(|g| g == from)
                && text.starts_with("coop-live: guest: joined ")
            {
                self.joined.insert(from.to_string());
            }
            if mine && text.starts_with("coop-auto: invited ") {
                self.invited.get_or_insert(now);
            }
        } else if !mine && text.starts_with("coop-auto: invited ") {
            // "coop-auto: invited Charlie to session ..."
            let who = text["coop-auto: invited ".len()..].split(' ').next();
            if who == Some(self.tag.as_str()) {
                self.invited.get_or_insert(now);
            }
        }
        if mine {
            match &self.step {
                Step::Hosting { .. } if text.starts_with("coop-live: hosting ") => {
                    self.step = if self.target.is_some() {
                        Step::PickLevel {
                            at: now,
                            tries: 0,
                            phase: LevelPhase::Opening,
                        }
                    } else {
                        Step::Lobby { since: now }
                    };
                }
                Step::Hosting { .. } if text.starts_with("custom games: opening the browser") => {
                    // The browser's row, not co-op's: back to the Live menu
                    // and again.
                    self.queue = vec![press("b", "back from the browser: that was row 5")];
                }
                Step::Starting { .. }
                    if text.contains("session start returned 1")
                        || text.contains("simulation mode sync-server") =>
                {
                    self.finish(now, "the game started");
                }
                Step::ToBrowser { .. } if text.starts_with("custom games: opening the browser") => {
                    self.step = Step::Browsing {
                        since: now,
                        pressed: None,
                        tries: 0,
                    };
                }
                _ => {}
            }
        }
    }

    fn finish(&mut self, _now: u64, why: &str) {
        self.queue.clear();
        self.step = Step::Done;
        self.say(format!("done: {why}"));
    }

    fn say(&mut self, what: String) {
        if self.said.insert(what.clone()) {
            self.out.push(what);
        }
    }

    /// What it has to say since last asked (`coop-drive: <tag>: ...`).
    pub fn take_said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.out)
            .into_iter()
            .map(|s| format!("coop-drive: {}: {s}", self.tag))
            .collect()
    }

    fn stuck(&mut self, why: String) {
        self.queue.clear();
        self.step = Step::Stuck;
        self.say(format!("stuck: {why}; press on its window"));
    }

    fn held(&self, now: u64, ms: u64) -> bool {
        now.saturating_sub(self.screen_since) >= ms
    }

    /// At the main menu: screen 9, or no screen once the game has said
    /// `coop-live: lobby mode`.
    fn at_main(&self) -> bool {
        self.screen == Some(MAIN_MENU) || (self.screen.is_none() && self.menu_seen)
    }

    /// The screen has held [`SETTLE_MS`] and nothing was planned on this
    /// appearance of it yet; marks it planned.
    fn fresh(&mut self, now: u64) -> bool {
        if !self.held(now, SETTLE_MS) || self.acted == Some(self.screen_since) {
            return false;
        }
        self.acted = Some(self.screen_since);
        true
    }

    /// On the way to the Live menu, what the screen shown asks for: the
    /// players' screen goes on in Xbox Live mode, a wrong main menu row is
    /// backed out of and corrected. Whether it planned anything.
    fn on_the_way(&mut self, now: u64) -> bool {
        let screen = self.screen;
        let campaign = screen.is_some_and(|s| CAMPAIGN_SCREENS.contains(&s));
        if screen != Some(JOIN_SCREEN) && !campaign {
            return false;
        }
        if !self.fresh(now) {
            return true;
        }
        self.queue = match (campaign, self.mode) {
            (true, _) => vec![
                press("b", "the campaign: that was Campaign"),
                press("down", "to Xbox Live"),
                press("a", "Xbox Live"),
            ],
            (false, Some(MODE_LIVE) | None) => {
                self.learn_live = true;
                vec![press(
                    "a",
                    "the players' screen for Xbox Live: on to the Live menu",
                )]
            }
            (false, Some(mode)) => back_to_live(mode, self.main_menu_rows),
        };
        true
    }

    /// The presses from the Live menu's restored row to `row`, then A.
    fn to_row(&self, row: u32, what: &str) -> Vec<Press> {
        let from = self.cursor.unwrap_or(0);
        let (button, n) = if from <= row {
            ("down", row - from)
        } else {
            ("up", from - row)
        };
        let mut v: Vec<Press> = (0..n)
            .map(|_| press(button, &format!("toward {what} (row {row}, from {from})")))
            .collect();
        v.push(press("a", what));
        v
    }

    /// The next press, if one is due at `now`.
    pub fn poll(&mut self, now: u64) -> Option<Press> {
        if self.done() {
            return None;
        }
        if self.queue.is_empty() {
            self.plan(now);
        }
        if self.queue.is_empty() || now.saturating_sub(self.last_press) < GAP_MS {
            return None;
        }
        self.last_press = now;
        let mut p = self.queue.remove(0);
        p.row = self.cursor;
        if let Some(c) = &mut self.cursor {
            match p.button {
                "down" => *c = (*c + 1).min(BROWSER_ROW),
                "up" => *c = c.saturating_sub(1),
                _ => {}
            }
        }
        Some(p)
    }

    /// Fills the queue for the step at `now`.
    fn plan(&mut self, now: u64) {
        let screen = self.screen;
        match self.step.clone() {
            Step::Boot => {
                let first = *self.first_poll.get_or_insert(now);
                if self.at_main() {
                    if self.held(now, SETTLE_MS) {
                        if self.target.is_some()
                            && self.picked == Picked::Todo
                            && matches!(self.role, Role::Host { .. })
                        {
                            self.start_pick(now);
                        } else {
                            self.go_live(now, 0);
                        }
                    }
                    return;
                }
                if screen == Some(LIVE_MENU) {
                    if self.held(now, SETTLE_MS) {
                        self.at_live_menu(now);
                    }
                    return;
                }
                // Signing in shows `0xb6` and `0xee` for a moment before
                // the main menu (run 20261214-145324): nothing was pressed
                // toward Xbox Live yet, so they say nothing of the cursor.
                if self.menu_seen && self.on_the_way(now) {
                    self.step = Step::ToLive { at: now, tries: 0 };
                    return;
                }
                // A signed-in profile reaches the main menu by itself; a
                // data folder without one stops on the title screen, then
                // the new profile's name, its dialogs and the account
                // picker, which all read as no screen and wait for A (the
                // picker for DOWN off its no-account row first; see
                // `bots_drive`'s module docs).
                let ui = self.ui_since.unwrap_or(0);
                if now.saturating_sub(first) < BOOT_WAIT_MS
                    || !self.held(now, BOOT_SETTLE_MS)
                    || now.saturating_sub(ui.max(self.last_press)) < BOOT_SETTLE_MS
                {
                    return;
                }
                if self.boot_presses >= BOOT_PRESSES {
                    self.stuck(format!(
                        "no main menu after {BOOT_PRESSES} boot presses; screen {}",
                        show(screen)
                    ));
                    return;
                }
                self.boot_presses += 1;
                let picker = self.dialog == Some(crate::bots_drive::ACCOUNT_PICKER);
                self.queue = if picker && self.picker_down != Some(ui) {
                    self.picker_down = Some(ui);
                    vec![
                        press("down", "the account picker: off the no-account row"),
                        press("a", "the account picker: sign in to the account"),
                    ]
                } else if picker {
                    vec![press("a", "the account picker: sign in to the account")]
                } else {
                    vec![press(
                        "a",
                        "no main menu yet: the title screen or a new profile's dialog",
                    )]
                };
            }
            Step::ToLive { at, tries } => {
                if screen == Some(LIVE_MENU) {
                    if self.held(now, SETTLE_MS) {
                        self.at_live_menu(now);
                    }
                } else if self.on_the_way(now) {
                    if !self.queue.is_empty() {
                        self.step = Step::ToLive { at: now, tries };
                    }
                } else if now.saturating_sub(at) > self.step_ms {
                    if tries + 1 >= TRIES {
                        self.stuck(format!(
                            "no Xbox Live menu after {TRIES} tries (on {})",
                            show(screen)
                        ));
                    } else if self.at_main() {
                        let mut q = self.main_to(MAIN_LIVE_ROW, "to Xbox Live");
                        q.push(press("a", "Xbox Live, again"));
                        self.queue = q;
                        self.step = Step::ToLive {
                            at: now,
                            tries: tries + 1,
                        };
                    } else {
                        self.queue = vec![press("b", "a screen on the way to Xbox Live")];
                        self.step = Step::ToLive {
                            at: now,
                            tries: tries + 1,
                        };
                    }
                }
            }
            Step::Hosting { at, tries } => {
                if now.saturating_sub(at) > self.step_ms {
                    if tries + 1 >= TRIES {
                        self.stuck("Co-op Campaign never said `coop-live: hosting`".into());
                    } else if screen == Some(LIVE_MENU) && self.held(now, SETTLE_MS) {
                        self.queue = self.to_row(COOP_ROW, "Co-op Campaign");
                        self.step = Step::Hosting {
                            at: now,
                            tries: tries + 1,
                        };
                    } else if screen != Some(LIVE_MENU) {
                        self.queue = vec![press("b", "back to the Xbox Live menu")];
                        self.step = Step::Hosting {
                            at: now,
                            tries: tries + 1,
                        };
                    }
                }
            }
            Step::Lobby { since } => {
                let Role::Host { lobby } = &self.role else {
                    return;
                };
                let all = lobby.iter().all(|g| self.joined.contains(g));
                let late = now.saturating_sub(since) > LOBBY_WAIT_MS;
                if (all || late) && self.held(now, SETTLE_MS) {
                    let why = if all {
                        format!("Start Game: {} in the lobby", lobby.len())
                    } else {
                        "Start Game: not every guest came; starting anyway".into()
                    };
                    self.queue = vec![press("a", &why)];
                    self.step = Step::Starting { at: now, tries: 0 };
                }
            }
            Step::Starting { at, tries } => {
                if now.saturating_sub(at) > self.step_ms {
                    if tries + 1 >= TRIES {
                        self.stuck("Start Game didn't start the game".into());
                    } else {
                        // Focus off Start Game: up to row 0, A.
                        self.queue =
                            vec![press("up", "to Start Game"), press("a", "Start Game again")];
                        self.step = Step::Starting {
                            at: now,
                            tries: tries + 1,
                        };
                    }
                }
            }
            Step::Waiting { since, nudged } => {
                if screen == Some(LIVE_MENU) && self.held(now, SETTLE_MS) {
                    // Still on the Live menu: back to the main menu.
                    self.queue = vec![press("b", "back to the main menu for the invitation")];
                    self.screen_since = now;
                    return;
                }
                let other = screen.is_some() && !self.at_main();
                if screen == Some(JOIN_SCREEN) || (self.accepted.is_some() && other) {
                    // The players' screen in mode 4 is the invitation being
                    // taken: A. Any other screen once accepted is the
                    // invitation dialog: A, its first button. The players'
                    // screen otherwise: B on to the main menu.
                    if self.dialog_presses < TRIES && self.fresh(now) {
                        self.dialog_presses += 1;
                        let join = self.accepted.is_some()
                            && (screen != Some(JOIN_SCREEN) || self.mode == Some(MODE_INVITE));
                        self.queue = if join {
                            vec![press("a", "the invitation: go on")]
                        } else {
                            vec![press("b", "back to the main menu for the invitation")]
                        };
                    }
                    return;
                }
                if !self.at_main() || !self.held(now, SETTLE_MS) {
                    return;
                }
                if !nudged && self.accepted.is_some() {
                    // The reader runs on an event: a cursor move.
                    self.queue = vec![
                        press("down", "a cursor move for the invitation reader"),
                        press("up", "a cursor move for the invitation reader"),
                    ];
                    self.step = Step::Waiting {
                        since,
                        nudged: true,
                    };
                    return;
                }
                let gate = match self.role {
                    Role::Late => self.invited.map(|i| i + LATE_MS),
                    _ => Some(since),
                };
                // Without an acceptance there is no lobby to look for yet,
                // unless none came for a long while.
                let waited = match self.accepted {
                    Some(a) => now.saturating_sub(a.max(since)) >= INVITE_WAIT_MS,
                    None => now.saturating_sub(since) >= NO_INVITE_MS,
                };
                let ready = gate.is_some_and(|g| now >= g)
                    && waited
                    && self
                        .took
                        .is_none_or(|t| now.saturating_sub(t) >= INVITE_WAIT_MS);
                if ready {
                    self.say(format!(
                        "the invitation wasn't taken; joining through the browser{}",
                        if self.accepted.is_none() {
                            " (never accepted)"
                        } else {
                            ""
                        }
                    ));
                    // From the main menu's row (the reader's nudge moves it).
                    let mut q = self.main_to(MAIN_LIVE_ROW, "to Xbox Live");
                    q.push(press("a", "Xbox Live, for the browser"));
                    self.queue = q;
                    self.step = Step::ToLive { at: now, tries: 0 };
                }
            }
            Step::ToBrowser { at, tries } => {
                if now.saturating_sub(at) > self.step_ms {
                    if tries + 1 >= TRIES {
                        self.stuck("the browser never opened".into());
                    } else if screen == Some(LIVE_MENU) && self.held(now, SETTLE_MS) {
                        self.queue = self.to_row(BROWSER_ROW, "Custom Game Browser");
                        self.step = Step::ToBrowser {
                            at: now,
                            tries: tries + 1,
                        };
                    } else if screen != Some(LIVE_MENU) {
                        self.queue = vec![press("b", "back to the Xbox Live menu")];
                        self.step = Step::ToBrowser {
                            at: now,
                            tries: tries + 1,
                        };
                    }
                }
            }
            Step::Browsing {
                since,
                pressed,
                tries,
            } => {
                let probed = self
                    .probed
                    .is_some_and(|p| now.saturating_sub(p) >= SETTLE_MS);
                match pressed {
                    // Row 0 is Create New Game; the first game is row 1.
                    None if probed => {
                        self.queue = vec![
                            press("down", "past Create New Game"),
                            press("a", "the first game in the browser"),
                        ];
                        self.step = Step::Browsing {
                            since,
                            pressed: Some(now),
                            tries,
                        };
                    }
                    // No host answered its lookup: a fresh list, not A on
                    // Create New Game.
                    None if now.saturating_sub(since) > self.step_ms => {
                        self.browse_again(now, tries, "no game in the browser answered");
                    }
                    Some(p) if now.saturating_sub(p) > self.step_ms => {
                        if tries + 1 >= TRIES {
                            self.stuck("the browser's game never let it join".into());
                        } else if screen == Some(BROWSER) || screen == Some(LIVE_MENU) {
                            self.browse_again(now, tries, "the join didn't take");
                        } else {
                            // A dialog (unable to join): close it.
                            self.queue = vec![press("a", "close a dialog")];
                            self.step = Step::Browsing {
                                since,
                                pressed: Some(now),
                                tries: tries + 1,
                            };
                        }
                    }
                    _ => {}
                }
            }
            Step::PickGame { at, tries, phase } => self.plan_pick_game(now, at, tries, phase),
            Step::PickLevel { at, tries, phase } => self.plan_pick_level(now, at, tries, phase),
            Step::Done | Step::Stuck => {}
        }
    }

    /// On the main menu with an imported campaign to pick: A on Campaign.
    /// The main menu remembers its row (runs 20261214-160933 and later
    /// came back on Xbox Live): the presses from the row its list value
    /// shows (row 0 when unknown) to `row`.
    fn main_to(&self, row: u32, what: &str) -> Vec<Press> {
        let from = self.main_row.unwrap_or(0);
        let (button, n) = if from <= row { ("down", row - from) } else { ("up", from - row) };
        (0..n).map(|_| press(button, what)).collect()
    }

    fn start_pick(&mut self, now: u64) {
        self.picked = Picked::Doing;
        let mut q = self.main_to(0, "to Campaign");
        q.push(press("a", "Campaign: the game picker"));
        self.queue = q;
        self.step = Step::PickGame {
            at: now,
            tries: self.pick_tries,
            phase: PickPhase::Opened,
        };
    }

    /// The game pick, on what `ui.campaign` says (the campaign menu's
    /// pages read as no screen): Campaign's home page, New Campaign, the
    /// game picker, the game's row; its levels page says the game is
    /// picked, so B until the main menu (page `other`).
    fn plan_pick_game(&mut self, now: u64, at: u64, tries: u32, phase: PickPhase) {
        let screen = self.screen;
        let Some(target) = self.target.clone() else {
            return;
        };
        let key = target.title.key();
        let view = self.campaign.clone().unwrap_or_default();
        let on = |page: &str| view.page == page;
        // Presses from the focused row to `want`'s row, then A.
        let to_row = |want: &str, what: &str| -> Option<Vec<Press>> {
            let row = view.rows.iter().position(|r| r == want)? as u32;
            let from = view.focused_row.unwrap_or(0);
            let (button, n) = if from <= row {
                ("down", row - from)
            } else {
                ("up", from - row)
            };
            let mut q: Vec<Press> = (0..n)
                .map(|_| press(button, &format!("to {what} (row {row})")))
                .collect();
            q.push(press("a", what));
            Some(q)
        };
        match phase {
            PickPhase::Opened if on("home") && self.campaign_fresh(now) => {
                if let Some(q) = to_row("new_campaign", "New Campaign: the game picker") {
                    self.queue = q;
                    self.step = Step::PickGame {
                        at: now,
                        tries,
                        phase: PickPhase::Home,
                    };
                    return;
                }
            }
            PickPhase::Home if on("picker") && self.campaign_fresh(now) => {
                match to_row(key, &format!("the game {key}")) {
                    Some(q) => {
                        self.queue = q;
                        self.step = Step::PickGame {
                            at: now,
                            tries,
                            phase: PickPhase::Chosen,
                        };
                    }
                    None => self.stuck(format!(
                        "the game picker lists no {key} (rows {:?})",
                        view.rows
                    )),
                }
                return;
            }
            PickPhase::Chosen
                if on("levels") && view.game.as_deref() == Some(key) && self.campaign_fresh(now) =>
            {
                self.queue = vec![
                    press("b", "game picked: back to the picker"),
                    press("b", "back to Campaign"),
                    press("b", "back to the main menu"),
                ];
                self.step = Step::PickGame {
                    at: now,
                    tries,
                    phase: PickPhase::Back,
                };
                return;
            }
            PickPhase::Back if on("other") && self.campaign_fresh(now) && self.at_main() => {
                self.picked = Picked::Done;
                self.say(format!("picked the game {key}"));
                self.go_live(now, 0);
                return;
            }
            _ => {}
        }
        if now.saturating_sub(at) > self.step_ms {
            if tries + 1 >= TRIES {
                self.stuck(format!(
                    "the game picker never reached {} (on {})",
                    target.title.key(),
                    show(screen)
                ));
            } else {
                // Back out of the campaign menu as deep as it is.
                let depth = match view.page.as_str() {
                    "home" => 1,
                    "picker" => 2,
                    "other" | "" => 0,
                    _ => 3,
                };
                self.queue = (0..depth)
                    .map(|_| press("b", "the game picker, again"))
                    .collect();
                self.picked = Picked::Todo;
                self.pick_tries = tries + 1;
                self.step = Step::Boot;
                self.screen_since = now;
            }
        }
    }

    /// The lobby's level, by the rows `ui.audit` reads (run 13, by hand):
    /// the lobby's START GAME and GAME SETUP sit side by side (RIGHT and
    /// LEFT move between them, DOWN does nothing); GAME SETUP opens dialog
    /// 0x17 (Change Level..., Change Difficulty...); Change Level opens
    /// dialog 0x0b, the campaign's levels, named only up to the host's
    /// progress (`Mission 02` after), so the row is the level's name, else
    /// its place; a locked level asks NOT UNLOCKED YET (Cancel, Continue);
    /// then B to the lobby and LEFT to START GAME. A lobby row is pressed
    /// only once its focus reads (none just after the lobby opens).
    fn plan_pick_level(&mut self, now: u64, at: u64, tries: u32, phase: LevelPhase) {
        let Some(target) = self.target.clone() else {
            return;
        };
        // Rows read after the last press settled, once each.
        let rows = if self.rows_at >= self.last_press + SETTLE_MS {
            self.rows.take()
        } else {
            None
        };
        let lobby = |r: &Rows| r.find("Start Game").is_some();
        let setup = |r: &Rows| r.find("Change Level").is_some();
        let confirm = |r: &Rows| r.find("Continue").is_some() && r.find("Cancel").is_some();
        // The lobby's row `i`: across, not down.
        let across = |r: &Rows, i: u32, label: &str| -> Vec<Press> {
            r.go_to(i, label)
                .into_iter()
                .map(|mut p| {
                    p.button = match p.button {
                        "down" => "right",
                        "up" => "left",
                        b => b,
                    };
                    p
                })
                .collect()
        };
|r: &Rows| r.find("Start Game").is_some();
        let setup = |r: &Rows| r.find("Change Level").is_some();
        let next = |phase| Step::PickLevel { at: now, tries, phase };
        if let Some(r) = &rows {
            match phase {
                LevelPhase::Opening if setup(r) || (lobby(r) && r.focus.is_some()) => {
                    if let Some(i) = r.find("Change Level") {
                        self.queue = r.go_to(i, "Change Level");
                        self.step = next(LevelPhase::List);
                    } else if let Some(i) = r.find("Game Setup") {
                        self.queue = across(r, i, "Game Setup");
                        self.step = next(LevelPhase::Setup);
                    } else {
                        self.stuck(format!(
                            "the lobby's list has no Game Setup or Change Level ({})",
                            r.said()
                        ));
                    }
                    return;
                }
                LevelPhase::Setup if setup(r) => {
                    let i = r.find("Change Level").expect("setup() found it");
                    self.queue = r.go_to(i, "Change Level");
                    self.step = next(LevelPhase::List);
                    return;
                }
                LevelPhase::List if !lobby(r) && !setup(r) && !confirm(r) && !r.rows.is_empty() => {
                    let row = r.find(&target.name).or_else(|| {
                        r.rows
                            .get(target.level_index as usize)
                            .map(|(i, _)| *i)
                    });
                    let Some(i) = row else {
                        self.stuck(format!(
                            "the level list has no {} ({}) ({})",
                            target.name,
                            target.map,
                            r.said()
                        ));
                        return;
                    };
                    self.queue =
                        r.go_to(i, &format!("the level {} ({})", target.map, target.name));
                    self.step = next(LevelPhase::Closing);
                    return;
                }
                LevelPhase::Closing if confirm(r) => {
                    let i = r.find("Continue").expect("confirm() found it");
                    self.queue = r.go_to(i, "Continue: play the locked level");
                    return;
                }
                LevelPhase::Closing if lobby(r) && r.focus.is_some() => {
                    let i = r.find("Start Game").expect("lobby() found it");
                    let mut q = across(r, i, "Start Game");
                    q.pop(); // The Lobby step presses A when the guests are in.
                    self.queue = q;
                    self.say(format!("picked the level {} ({})", target.map, target.name));
                    self.step = Step::Lobby { since: now };
                    return;
                }
                // Game Setup or the level list (or nothing read) still
                // open: back toward the lobby.
                LevelPhase::Closing if !lobby(r) => {
                    self.queue = vec![press("b", "back to the lobby")];
                    return;
                }
                _ => {}
            }
            self.rows = Some(r.clone());
        }
        if self.queue.is_empty() && now.saturating_sub(at) > self.step_ms {
            let seen = self.rows.as_ref().map_or("no rows read".into(), Rows::said);
            if tries + 1 >= TRIES {
                self.stuck(format!(
                    "the lobby's level list never took {} ({:?}; {seen})",
                    target.map, phase
                ));
            } else {
                // Back out to the lobby and again.
                let in_lobby = self.rows.as_ref().is_some_and(lobby);
                self.queue = if in_lobby {
                    Vec::new()
                } else {
                    vec![press("b", "back to the lobby, again")]
                };
                self.say(format!("level pick: {phase:?} timed out ({seen}); again"));
                self.step = Step::PickLevel {
                    at: now,
                    tries: tries + 1,
                    phase: LevelPhase::Opening,
                };
            }
        }
    }

    /// Out of the browser (B) and into it again, for a fresh list.
    fn browse_again(&mut self, now: u64, tries: u32, why: &str) {
        if tries + 1 >= TRIES {
            self.stuck(format!("the browser never joined a game: {why}"));
            return;
        }
        self.say(format!("browser: {why}; again"));
        self.probed = None;
        self.queue = vec![press("b", &format!("out of the browser: {why}"))];
        self.step = Step::ToBrowser {
            at: now,
            tries: tries + 1,
        };
    }

    /// On the main menu: DOWN to Xbox Live, A.
    fn go_live(&mut self, now: u64, tries: u32) {
        let mut q = self.main_to(MAIN_LIVE_ROW, "to Xbox Live");
        q.push(press("a", "Xbox Live (signs in)"));
        self.queue = q;
        self.step = Step::ToLive { at: now, tries };
    }

    /// On the Live menu: what this game does there.
    fn at_live_menu(&mut self, now: u64) {
        match self.role {
            Role::Host { .. } => {
                self.queue = self.to_row(COOP_ROW, "Co-op Campaign");
                self.step = Step::Hosting { at: now, tries: 0 };
            }
            Role::Guest | Role::Late if !self.fallback => {
                self.fallback = true;
                self.queue = vec![press(
                    "b",
                    "signed in; back to the main menu for the invitation",
                )];
                self.step = Step::Waiting {
                    since: now,
                    nudged: false,
                };
            }
            Role::Guest | Role::Late => {
                self.queue = self.to_row(BROWSER_ROW, "Custom Game Browser");
                self.step = Step::ToBrowser { at: now, tries: 0 };
            }
        }
    }

    /// The log line for `p`, sent on this game's current screen.
    pub fn press_line(&self, p: &Press) -> String {
        let mut s = format!(
            "coop-drive: {}: press {} on screen {}",
            self.tag,
            p.button,
            show(self.screen)
        );
        if self.screen == Some(LIVE_MENU)
            && let Some(r) = p.row
        {
            s.push_str(&format!(" row {r}"));
        }
        s.push_str(&format!(" ({})", p.why));
        s
    }
}

fn press(button: &'static str, why: &str) -> Press {
    Press {
        button,
        why: why.into(),
        row: None,
    }
}

/// Back from the players' screen to its main-menu row, then up to Xbox Live.
pub fn back_to_live(mode: u32, inserted_rows: u32) -> Vec<Press> {
    let (mode, label) = match mode {
        MODE_SPLIT => (Mode::SplitScreen, "Split Screen"),
        MODE_SYSTEM_LINK => (Mode::SystemLink, "System Link"),
        _ => return vec![press("b", &format!("the players' screen in mode {mode}"))],
    };
    let mut presses = vec![press("b", &format!("that was {label}"))];
    presses.extend((MAIN_LIVE_ROW..mode.row(inserted_rows)).map(|_| press("up", "to Xbox Live")));
    presses.push(press("a", "Xbox Live"));
    presses
}

fn show(screen: Option<u32>) -> String {
    screen.map_or_else(|| "none".into(), |s| format!("0x{s:02x}"))
}

/// A `ui: screen` line's screen, Live menu row and players' screen mode
/// (`boot::ui_watch::Read::line`).
pub fn parse_screen(text: &str) -> Option<(Option<u32>, Option<u32>, Option<u32>)> {
    let rest = text.strip_prefix("ui: screen ")?;
    if rest.starts_with("none") {
        return Some((None, None, None));
    }
    let hex = rest.strip_prefix("0x")?;
    let end = hex
        .find(|c: char| !c.is_ascii_hexdigit())
        .unwrap_or(hex.len());
    let id = u32::from_str_radix(&hex[..end], 16).ok()?;
    let after = |key: &str| {
        rest.split_once(key).and_then(|(_, r)| {
            r.split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|n| n.parse().ok())
        })
    };
    Some((Some(id), after("live menu row "), after(", mode ")))
}

/// The `input.pad` params for one press: held 150 ms and two reads, so a
/// slow frame still sees it.
pub fn pad_params(p: &Press) -> serde_json::Value {
    serde_json::json!({ "steps": [agent_proto::sim::menu::press_step(p.button)] })
}

#[cfg(test)]
mod tests;
