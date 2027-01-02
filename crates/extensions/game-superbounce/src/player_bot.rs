//! `player.bot`: hand a local human seat (`player.0` by default, any seat
//! of a split-screen game) to a Clanker brain for benchmarks, spectating
//! and split-screen tests, and back (docs/extensions/agent/agent-api-sim.md,
//! "`player.bot`: a Clanker plays the player's seat").
//!
//! The brain is the one phantoms run ([`bots::Brain`]), with the
//! personality hashed from the seat's own name, as a phantom's is from its
//! gamertag. It is not a bot seat: nothing signs in, no bot account is
//! made, and the player and the game record stay the player's. The brain
//! only holds the pad.
//!
//! It plays through the pad tap ([`crate::superbounce_assist::AssistTap`],
//! the one `player.goto` drives): at each read of a driven seat's
//! controller the tap calls [`pad_read`], which finds the seat on that
//! port in a multiplayer game, samples the brain once per game tick (its
//! view read from guest memory by the seat's key,
//! [`bots::guest::local_seat_key`]: split screen's seats share one machine
//! id, so the brain can't find itself by machine as a phantom does) and
//! gives the game the brain's pad in place of the one held. In a
//! campaign level the brain fights the level's AI (`bots::coop`'s actor
//! read, the seat played alone: [`bots::coop::set_solo`]) and, with a
//! route, walks its waypoints between fights ([`route`]), or, asked to
//! play the campaign, works the level out for itself ([`journey`]). Outside a
//! multiplayer or campaign game the real pad goes through. A real press while the
//! brain plays hands the seat back at once; so does `on: false`, or the
//! `player.bot` setting turned off. The map's nav mesh is asked for as
//! `player.goto` asks for it ([`crate::player_goto::nav_for`]), so the
//! brain has it with no phantom in the game.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard};

use agent::{Access, GameCtx};
use agent_proto::player_bot::{self as wire, BotParams, BotStatus, Waypoint};
use agent_proto::{RpcError, code};
use bots::brain::Order;
use bots::mind::Skill;
use bots::pad_source::{Frame, PadSource};
use guest_layout::memory::GuestMemory;
use guest_layout::view::players;
use input::gamepad::Gamepad;
use serde_json::Value;

/// The controller port `player.bot` drives by default: the first local
/// player.
pub const PORT: u32 = crate::superbounce_assist::PORT;
/// The local seats (controller ports) a brain can hold.
pub const SEATS: usize = 4;
/// A real stick this far from centre (either way, either axis) is a press.
pub const STICK_PRESS: i16 = i16::MAX / 2;
/// A real face button or trigger this far down is a press.
pub const BUTTON_PRESS: u8 = crate::superbounce_assist::PRESSED;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- what is asked for ----

/// The Clankers page's Aggression.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    Calm,
    #[default]
    Normal,
    Wild,
}

impl Style {
    pub fn parse(s: &str) -> Option<Style> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "calm" => Style::Calm,
            "normal" => Style::Normal,
            "wild" => Style::Wild,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Style::Calm => "calm",
            Style::Normal => "normal",
            Style::Wild => "wild",
        }
    }

    /// The push bias a Clanker of this Aggression plays with
    /// (`clankers::Clanker::follow_page`).
    pub fn push_bias(self) -> f32 {
        match self {
            Style::Calm => -0.35,
            Style::Normal => 0.0,
            Style::Wild => 0.35,
        }
    }
}

fn skill_name(s: Skill) -> &'static str {
    match s {
        Skill::Easy => "easy",
        Skill::Normal => "normal",
        Skill::Heroic => "heroic",
        Skill::Legendary => "legendary",
    }
}

/// How the brain plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub skill: Skill,
    pub style: Style,
    pub engage: bool,
}

impl Default for Ask {
    fn default() -> Self {
        Self {
            skill: Skill::Normal,
            style: Style::Normal,
            engage: true,
        }
    }
}

/// The ask `p` makes.
pub fn ask_for(p: &BotParams) -> Result<Ask, String> {
    let skill = match p.difficulty.as_deref() {
        None => Skill::Normal,
        Some(d) => Skill::parse(d)
            .ok_or_else(|| format!("difficulty {d:?}: easy, normal, heroic or legendary"))?,
    };
    let style = match p.style.as_deref() {
        None => Style::Normal,
        Some(s) => Style::parse(s).ok_or_else(|| format!("style {s:?}: calm, normal or wild"))?,
    };
    Ok(Ask {
        skill,
        style,
        engage: p.engage.unwrap_or(true),
    })
}

// ---- the seat ----

/// What the brain sees of its seat at a pad read.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The game's tick.
    pub tick: u32,
    /// The seat's key ([`bots::guest::local_seat_key`]), which the brain
    /// finds its player by.
    pub machine: [u8; 6],
    /// The seat's name, which its personality is hashed from.
    pub name: String,
    /// The loaded map, for its nav mesh.
    pub map: Option<String>,
    /// A campaign game (else a multiplayer one).
    pub campaign: bool,
    /// The seat's unit's position; `None` with no living unit.
    pub position: Option<route::Position>,
    /// The way it aims.
    pub aim: Option<[f32; 3]>,
}

/// The name a seat with none plays under.
pub const NO_NAME: &str = "Player";

/// The seat on controller `port` in a multiplayer or campaign game:
/// `Ok(None)` with no such game or seat (menus, a load). The brain finds
/// it by its seat's key, which every local player keys as while a seat
/// is driven ([`bots::guest::set_local_seat_keys`]), so a split-screen
/// seat, whose machine the others share, is played like any other.
pub fn view(m: &dyn GuestMemory, port: u32) -> Result<Option<View>, String> {
    let campaign = match bots::guest::game_mode(m) {
        Some(bots::guest::MODE_MULTIPLAYER) => false,
        Some(bots::guest::MODE_CAMPAIGN) => true,
        _ => return Ok(None),
    };
    let Some(tick) = bots::guest::game_tick(m) else {
        return Ok(None);
    };
    let read = || -> Result<Option<(String, players::Player)>, guest_layout::memory::MemFault> {
        let Some(array) = players::array(m)? else {
            return Ok(None);
        };
        for entry in array.live_iter(m, 16)? {
            let (_, p) = entry?;
            if p.listed(m)? && p.local_user(m)? == port as i16 {
                return Ok(Some((p.name(m).unwrap_or_default(), p)));
            }
        }
        Ok(None)
    };
    let machine = bots::guest::local_seat_key(port as u8);
    match read() {
        Ok(Some((name, player))) => {
            let name = if name.trim().is_empty() {
                NO_NAME.to_owned()
            } else {
                name
            };
            let map = crate::health::loaded_nav_key(m)
                .ok()
                .filter(|n| !n.is_empty());
            let body = agent::sim::state::unit(m, player).ok().flatten();
            let aim = body.as_ref().and_then(|b| guest_layout::Unit::at(b.addr).desired_aim(m).ok());
            let position = body.and_then(|body| {
                    let origin = body.position(m).ok()?;
                    let centre = guest_layout::Object::at(body.addr).bound_center(m).ok()?;
                    origin
                        .iter()
                        .chain(&centre)
                        .all(|v| v.is_finite())
                        .then_some(route::Position { origin, centre })
                });
            Ok(Some(View {
                tick,
                machine,
                name,
                map,
                campaign,
                position,
                aim: aim.filter(|a| a.iter().all(|v| v.is_finite())),
            }))
        }
        Ok(None) | Err(_) => Ok(None),
    }
}

/// Whether `pad`, what the player holds, has a press in it: a button, a
/// trigger or a stick well off centre.
pub fn pressed(pad: &Gamepad) -> bool {
    pad.buttons.0 != 0
        || pad.analog.iter().any(|&a| a >= BUTTON_PRESS)
        || [pad.thumb_lx, pad.thumb_ly, pad.thumb_rx, pad.thumb_ry]
            .iter()
            .any(|&v| v.unsigned_abs() >= STICK_PRESS as u16)
}

/// What press `pad` holds, for the status of a seat it handed back
/// (`a`, `right_trigger`, `left_stick`, ...; the first found, buttons
/// first); `None` with no press.
pub fn press_of(pad: &Gamepad) -> Option<String> {
    const BUTTONS: [(u16, &str); 8] = [
        (0x0001, "dpad_up"),
        (0x0002, "dpad_down"),
        (0x0004, "dpad_left"),
        (0x0008, "dpad_right"),
        (0x0010, "start"),
        (0x0020, "back"),
        (0x0040, "left_thumb"),
        (0x0080, "right_thumb"),
    ];
    const ANALOG: [&str; 8] = ["a", "b", "x", "y", "black", "white", "left_trigger", "right_trigger"];
    let stick = |x: i16, y: i16| x.unsigned_abs().max(y.unsigned_abs()) >= STICK_PRESS as u16;
    BUTTONS
        .iter()
        .find(|(bit, _)| pad.buttons.0 & bit != 0)
        .map(|(_, name)| *name)
        .or_else(|| (0..8).find(|&i| pad.analog[i] >= BUTTON_PRESS).map(|i| ANALOG[i]))
        .or_else(|| stick(pad.thumb_lx, pad.thumb_ly).then_some("left_stick"))
        .or_else(|| stick(pad.thumb_rx, pad.thumb_ry).then_some("right_stick"))
        .map(str::to_owned)
}

/// The brain for a seat named `name`: a phantom's, its personality from
/// the name ([`bots::name_profile::NameProfile::for_name`], seeded by it
/// too, so the same name plays the same way).
pub fn brain(ask: Ask, name: &str) -> Box<dyn PadSource> {
    let seed = bots::name_profile::NameProfile::for_name(name).seed;
    let mut b = bots::Brain::new(ask.skill, seed).with_name_profile(name);
    b.set_clanker_style(ask.style.push_bias(), false);
    b.set_engage(ask.engage);
    Box::new(b)
}

/// Where the pad comes from and how the seat is read: the brain and the
/// guest in a game, stand-ins in tests.
#[derive(Clone, Copy)]
struct Hooks {
    make: fn(Ask, &str) -> Box<dyn PadSource>,
    view: fn(&dyn GuestMemory, u32) -> Result<Option<View>, String>,
}

const GAME: Hooks = Hooks { make: brain, view };

struct Seat {
    /// The controller port it plays.
    port: u32,
    ask: Ask,
    hooks: Hooks,
    source: Option<Box<dyn PadSource>>,
    /// The waypoints to walk between fights.
    route: Option<route::Route>,
    /// It plays the level by itself.
    journey: Option<journey::Play>,
    /// The goal last given the brain as an order.
    issued: Option<[f32; 3]>,
    /// The journey's order, as last given the brain.
    ordered: Option<Order>,
    /// The game at the last read: `campaign` or `multiplayer`.
    game: Option<&'static str>,
    name: Option<String>,
    map: Option<String>,
    /// The map's nav mesh as last asked for ([`nav_status`]); asked again
    /// each sample until it is ready.
    nav: Option<wire::NavStatus>,
    /// Samples taken: the brain's frame number.
    frame: u64,
    tick: Option<u32>,
    /// The pad given at the last sample, again for every read in its tick.
    pad: Gamepad,
    driving: bool,
}

impl Seat {
    fn new(port: u32, ask: Ask, hooks: Hooks) -> Seat {
        Seat {
            port,
            ask,
            hooks,
            source: None,
            route: None,
            journey: None,
            issued: None,
            ordered: None,
            game: None,
            name: None,
            map: None,
            nav: None,
            frame: 0,
            tick: None,
            pad: Gamepad::default(),
            driving: false,
        }
    }

    /// Out of a game: the brain's input stream ends.
    fn idle(&mut self) {
        solo(self.port, None);
        if std::mem::take(&mut self.driving)
            && let Some(s) = &mut self.source
        {
            s.reset_input();
        }
        self.tick = None;
    }

    /// The pad for a read at `v`.
    fn sample(&mut self, v: &View, m: &dyn GuestMemory) -> Gamepad {
        if self.tick == Some(v.tick) {
            return self.pad;
        }
        self.tick = Some(v.tick);
        self.frame += 1;
        if self.map != v.map {
            self.map.clone_from(&v.map);
            self.nav = None;
        }
        crate::bot_glue::follow_structure(m.u16(journey::BSP_INDEX).ok());
        if self.nav.as_ref().is_none_or(|n| n.state != NAV_READY)
            && let Some(map) = &self.map
        {
            let file = crate::map_slots::active_file(&crate::layout_glue::ReadGm(m));
            let nav = crate::player_goto::nav_for(map, file);
            self.nav = Some(nav_status(crate::player_goto::nav_name(map), &nav));
        }
        if self.name.as_deref() != Some(v.name.as_str()) {
            self.name = Some(v.name.clone());
            self.source = None;
        }
        self.game = Some(if v.campaign {
            "campaign"
        } else {
            "multiplayer"
        });
        solo(self.port, v.campaign.then_some(v.machine));
        let (ask, make) = (self.ask, self.hooks.make);
        if self.source.is_none() {
            // A new brain has no order yet.
            self.issued = None;
            self.ordered = None;
        }
        let personality = personality(&v.name, self.port);
        let source = self.source.get_or_insert_with(|| make(ask, &personality));
        if let Some(r) = &mut self.route {
            let firing =
                self.pad.analog(input::gamepad::AnalogButton::RightTrigger) >= BUTTON_PRESS;
            let cinematic = CINEMATIC.load(Ordering::Relaxed);
            let cmd = r.step(v.tick, v.position, firing, cinematic);
            if r.handback(ask.engage).is_some() {
                // Never sample a free-play frame after the destination.
                return Gamepad::default();
            }
            if cmd.goal != self.issued {
                let order = if r.direct {
                    Order::GoUntilCleared
                } else {
                    Order::Go
                };
                source.order(cmd.goal.map(order));
                self.issued = cmd.goal;
            }
            if cmd.replan {
                source.replan();
            }
        }
        let mut press = false;
        let mut look = None;
        let mut hands = None;
        if v.campaign
            && let Some(play) = &mut self.journey
        {
            let firing =
                self.pad.analog(input::gamepad::AnalogButton::RightTrigger) >= BUTTON_PRESS;
            let mesh = || {
                let map = v.map.as_deref()?;
                let file = crate::map_slots::active_file(&crate::layout_glue::ReadGm(m));
                match crate::player_goto::nav_for(map, file) {
                    crate::player_goto::Nav::Ready(data) => Some(data),
                    _ => None,
                }
            };
            let (order, act) = play.step(v, m, mesh, firing, CINEMATIC.load(Ordering::Relaxed));
            if order != self.ordered {
                source.order(order);
                self.ordered = order;
            }
            if act.replan {
                source.replan();
            }
            press = act.press;
            look = act.look;
            hands = Some(play);
            if CINEMATIC.load(Ordering::Relaxed) {
                // A button skips a film: it watches with its hands off.
                self.pad = Gamepad::default();
                self.driving = true;
                return self.pad;
            }
        }
        let host = source.pad(&Frame {
            frame: self.frame,
            tick: v.tick,
            machine: v.machine,
            guest: m,
        });
        self.pad = host.to_gamepad(&Default::default(), false);
        if press {
            self.pad.analog[input::gamepad::AnalogButton::X as usize] = u8::MAX;
        }
        if let Some(play) = hands {
            if let Some(to) = look {
                play.face(v, to, &mut self.pad);
            }
            play.hands(v, m, &mut self.pad);
        }
        self.driving = true;
        self.pad
    }
}

/// [`wire::NavStatus::state`] for a mesh the brain has.
pub const NAV_READY: &str = "ready";

/// `nav` as the status says it, kept under the name `map`.
pub fn nav_status(map: String, nav: &crate::player_goto::Nav) -> wire::NavStatus {
    use crate::player_goto::Nav;
    let (state, why) = match nav {
        Nav::Ready(_) => (NAV_READY, None),
        Nav::Loading => ("loading", None),
        Nav::Failed(why) => ("failed", Some(why.clone())),
    };
    wire::NavStatus {
        map,
        state: state.into(),
        why,
    }
}

#[derive(Default)]
struct Books {
    seat: Option<Seat>,
    /// Ticks played since it was turned on.
    ticks: u64,
    off: Option<String>,
    /// The press that handed the seat back (`off: "pad"`), as [`press_of`]
    /// says it.
    press: Option<String>,
    /// The last ask, for the status once off.
    last: Ask,
    /// The route as it stood when the seat was handed back.
    last_route: Option<wire::RouteStatus>,
    /// A waiting call must not report a replacement route as its result.
    generation: u64,
}

impl Books {
    const EMPTY: Books = Books {
        seat: None,
        ticks: 0,
        off: None,
        press: None,
        last_route: None,
        generation: 0,
        last: Ask {
            skill: Skill::Normal,
            style: Style::Normal,
            engage: true,
        },
    };
}

/// Each local seat's books, by controller port.
static BOOKS: [Mutex<Books>; SEATS] = [const { Mutex::new(Books::EMPTY) }; SEATS];
/// The seats a brain has, a bit a port: the tap's one check when none.
static ON: AtomicU8 = AtomicU8::new(0);
/// A cutscene holds the player (`cinematic_start` to `cinematic_stop`,
/// `engine::hs_runtime::on_cinematic`): the route counts no stall.
static CINEMATIC: AtomicBool = AtomicBool::new(false);

/// Whether a brain has any local seat's pad.
pub fn active() -> bool {
    ON.load(Ordering::Relaxed) != 0
}

/// Whether a brain has controller `port`'s pad.
pub fn active_on(port: u32) -> bool {
    (port as usize) < SEATS && ON.load(Ordering::Relaxed) & (1 << port) != 0
}

/// The books of controller `port` (a port past the seats has none).
fn books(port: u32) -> Option<MutexGuard<'static, Books>> {
    BOOKS.get(port as usize).map(lock)
}

/// The name the brain on `port`'s personality is hashed from: the seat's
/// own, told apart by seat past the first, as split screen's seats can
/// share one.
pub fn personality(name: &str, port: u32) -> String {
    match port {
        0 => name.to_owned(),
        p => format!("{name} ({})", p + 1),
    }
}

fn turn_on_with(port: u32, ask: Ask, hooks: Hooks, route: Option<route::Route>) {
    let Some(mut b) = books(port) else { return };
    let same = b.seat.as_ref().is_some_and(|s| s.ask == ask);
    if !same || route.is_some() {
        b.generation = b.generation.wrapping_add(1);
    }
    if !same {
        b.seat = Some(Seat::new(port, ask, hooks));
        b.ticks = 0;
    }
    if let (Some(r), Some(seat)) = (route, b.seat.as_mut()) {
        seat.route = Some(r);
        seat.journey = None;
        // The new route's first goal is given at the next sample.
        seat.issued = None;
        if let Some(s) = &mut seat.source {
            s.reset_input();
            s.order(None);
        }
    }
    b.last = ask;
    b.off = None;
    b.press = None;
    b.last_route = None;
    bots::guest::set_local_seat_keys(true);
    ON.fetch_or(1 << port, Ordering::Relaxed);
}

/// Hands seat `port` to the brain (a new ask starts a new brain).
pub fn turn_on(port: u32, ask: Ask) {
    turn_on_with(port, ask, GAME, None);
}

/// Hands the seat to the brain with a route to walk (it replaces the
/// one it walks, if any).
pub fn turn_on_route(port: u32, ask: Ask, route: route::Route) {
    turn_on_with(port, ask, GAME, Some(route));
}

/// Hands the seat to the brain to play the campaign by itself. `hints`:
/// it may weigh where the scripts wait for the player.
pub fn turn_on_campaign(port: u32, ask: Ask, hints: bool) {
    turn_on_with(port, ask, GAME, None);
    let Some(mut b) = books(port) else { return };
    if let Some(seat) = &mut b.seat {
        seat.route = None;
        seat.issued = None;
        seat.ordered = None;
        seat.journey = Some(journey::Play::new(hints));
        if let Some(s) = &mut seat.source {
            s.order(None);
        }
    }
}

/// Each seat's key while a brain plays it alone in a campaign.
static SOLO: Mutex<[Option<[u8; 6]>; SEATS]> = Mutex::new([None; SEATS]);

/// Tells the bots which campaign seats brains play alone, when seat
/// `port`'s changes.
fn solo(port: u32, key: Option<[u8; 6]>) {
    let mut s = lock(&SOLO);
    let Some(slot) = s.get_mut(port as usize) else { return };
    if *slot != key {
        *slot = key;
        let seats: Vec<[u8; 6]> = s.iter().flatten().copied().collect();
        bots::coop::set_solo(&seats);
    }
}

/// Hands seat `port` back, saying why.
pub fn turn_off(port: u32, why: &str) {
    if let Some(mut b) = books(port) {
        off(&mut b, port, why);
    }
}

/// Hands every seat back, saying why.
pub fn turn_off_all(why: &str) {
    for port in 0..SEATS as u32 {
        if active_on(port) {
            turn_off(port, why);
        }
    }
}

fn off(b: &mut Books, port: u32, why: &str) {
    if let Some(seat) = b.seat.take() {
        b.off = Some(why.to_owned());
        b.last_route = seat.route.as_ref().map(route::Route::status);
    }
    solo(port, None);
    if ON.fetch_and(!(1 << port), Ordering::Relaxed) & !(1 << port) == 0 {
        bots::guest::set_local_seat_keys(false);
    }
}

/// Where seat `port` stands.
pub fn status(port: u32) -> BotStatus {
    books(port).map_or_else(BotStatus::default, |b| snapshot(&b, port))
}

fn snapshot(b: &Books, port: u32) -> BotStatus {
    let ask = b.seat.as_ref().map_or(b.last, |s| s.ask);
    BotStatus {
        player: port,
        on: b.seat.is_some(),
        driving: b.seat.as_ref().is_some_and(|s| s.driving),
        difficulty: skill_name(ask.skill).into(),
        style: ask.style.name().into(),
        engage: (b.seat.is_some() || b.last_route.is_some()).then_some(ask.engage),
        name: b.seat.as_ref().and_then(|s| s.name.clone()),
        ticks: b.ticks,
        off: b.off.clone(),
        press: b.press.clone(),
        game: b.seat.as_ref().and_then(|s| s.game).map(str::to_owned),
        route: match &b.seat {
            Some(s) => s.route.as_ref().map(route::Route::status),
            None => b.last_route.clone(),
        },
        campaign: b.seat.as_ref().and_then(|s| Some(s.journey.as_ref()?.status())),
        nav: b.seat.as_ref().and_then(|s| s.nav.clone()),
        brain: b
            .seat
            .as_ref()
            .and_then(|s| s.source.as_ref()?.combat_stats())
            .map(|stats| serde_json::json!(stats)),
        firefight: b
            .seat
            .as_ref()
            .and_then(|s| s.source.as_ref()?.firefight_view())
            .map(|view| serde_json::json!(view)),
    }
}

/// At a read of controller `port`'s pad (the tap): `real` is what the
/// player holds. The pad to give the game in its place, or `None` to let the
/// real one through: the brain is off, there is no multiplayer or
/// campaign game, or the press in `real` has just handed the seat back.
pub fn pad_read(port: u32, real: &Gamepad, m: &dyn GuestMemory) -> Option<Gamepad> {
    if !active_on(port) {
        return None;
    }
    let mut b = books(port)?;
    let seat = b.seat.as_mut()?;
    let v = match (seat.hooks.view)(m, port) {
        Ok(Some(v)) => v,
        Ok(None) => {
            seat.idle();
            return None;
        }
        Err(why) => {
            off(&mut b, port, &why);
            return None;
        }
    };
    if pressed(real) {
        b.press = press_of(real);
        off(&mut b, port, "pad");
        return None;
    }
    if seat.route.as_ref().is_some_and(|r| r.direct)
        && let (Some(old), Some(new)) = (&seat.map, &v.map)
        && old != new
    {
        off(&mut b, port, "map_changed");
        return None;
    }
    let fresh = seat.tick != Some(v.tick);
    let pad = seat.sample(&v, m);
    if let Some(why) = seat
        .route
        .as_ref()
        .and_then(|r| r.handback(seat.ask.engage))
    {
        off(&mut b, port, why);
    }
    if fresh {
        b.ticks += 1;
    }
    Some(pad)
}

// ---- the setting ----

/// Makes the brain follow the `player.bot` setting in `store`
/// ([`crate::setting_defs::PLAYER_BOT`]): on now if it is, then on or off
/// at each change. A real press still hands the seat back.
pub fn follow_setting(store: &settings::Store) {
    let key = crate::setting_defs::PLAYER_BOT.key;
    if store.handle::<bool>(key).get() {
        turn_on(PORT, Ask::default());
    }
    store.on_change(key, |v| match v {
        settings::Value::Bool(true) => turn_on(PORT, Ask::default()),
        _ if active_on(PORT) => turn_off(PORT, "setting"),
        _ => {}
    });
}

// ---- the method ----

fn invalid(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, msg)
}

fn unavailable(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, msg)
}

/// What a call asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// No `on`: the state only.
    Read,
    Off,
    On(Ask, Option<RouteAsk>),
    /// Play the campaign, with the scripts' hints or without.
    Campaign(Ask, bool),
}

/// A route as asked for, its waypoints not yet found in the scenario.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteAsk {
    pub ways: Vec<Waypoint>,
    pub looped: bool,
    pub within: f32,
    /// Ticks without progress before a replan.
    pub window: u32,
}

/// Game ticks a second.
const TICKS_PER_SECOND: u32 = 30;

fn route_ask(p: &BotParams) -> Result<Option<RouteAsk>, String> {
    let ways = match (&p.to, &p.route) {
        (Some(_), Some(_)) => return Err("choose to or route".into()),
        (Some(_), _) if p.looped == Some(true) => return Err("to cannot loop".into()),
        (Some(goal), None) => std::slice::from_ref(goal),
        (None, Some(ways)) => ways.as_slice(),
        (None, None) => {
            if p.looped.is_some()
                || p.within.is_some()
                || p.stuck_seconds.is_some()
                || p.engage.is_some()
            {
                return Err(
                    "loop, within, engage and stuck_seconds need a route or destination".into(),
                );
            }
            return Ok(None);
        }
    };
    if ways.is_empty() {
        return Err("route is empty".into());
    }
    let within = p
        .within
        .unwrap_or(if p.to.is_some() { 0.5 } else { wire::WITHIN });
    if !(within.is_finite() && within > 0.0) {
        return Err(format!("within {within}: a distance over 0"));
    }
    let secs = p.stuck_seconds.unwrap_or(wire::STUCK_SECONDS);
    if secs == 0 || secs > 3_600 {
        return Err(format!("stuck_seconds {secs}: 1 to 3600"));
    }
    Ok(Some(RouteAsk {
        ways: ways.to_vec(),
        looped: p.looped.unwrap_or(false),
        within,
        window: secs * TICKS_PER_SECOND,
    }))
}

/// What `p` asks for.
pub fn want(p: &BotParams) -> Result<Want, String> {
    if p.on == Some(false) && (p.to.is_some() || p.wait_ticks.is_some()) {
        return Err("on: false cancels the drive".into());
    }
    if let Some(goal) = &p.goal {
        if goal != wire::CAMPAIGN {
            return Err(format!("goal {goal:?}: campaign"));
        }
        if p.on == Some(false) || p.to.is_some() || p.route.is_some() {
            return Err("goal goes without to, route and on: false".into());
        }
        return Ok(Want::Campaign(ask_for(p)?, p.hints.unwrap_or(true)));
    }
    if p.hints.is_some() {
        return Err("hints goes with goal".into());
    }
    match p.on.or_else(|| p.to.as_ref().map(|_| true)) {
        Some(true) => Ok(Want::On(ask_for(p)?, route_ask(p)?)),
        _ if p.difficulty.is_some() || p.style.is_some() => {
            Err("difficulty and style go with on: true".into())
        }
        _ if p.route.is_some()
            || p.engage.is_some()
            || p.looped.is_some()
            || p.within.is_some()
            || p.stuck_seconds.is_some() =>
        {
            Err("a route and its options go with on: true".into())
        }
        Some(false) => Ok(Want::Off),
        None => Ok(Want::Read),
    }
}

/// `player.bot` starts a drive, returns control or waits for a route result.
fn bot(v: Value, ctx: &mut GameCtx<'_>) -> Result<Value, RpcError> {
    let p: BotParams = if v.is_null() {
        BotParams::default()
    } else {
        serde_json::from_value(v).map_err(|e| invalid(format!("{}: {e}", wire::BOT)))?
    };
    let port = p.player.unwrap_or(PORT);
    if port as usize >= SEATS {
        return Err(invalid(format!("{}: player {port}: a local seat, 0 to 3", wire::BOT)));
    }
    let wanted = want(&p).map_err(|e| invalid(format!("{}: {e}", wire::BOT)))?;
    match wanted {
        Want::Read => {}
        Want::Off => {
            if active_on(port) {
                turn_off(port, "agent");
            }
        }
        Want::On(ask, _) | Want::Campaign(ask, _) => {
            if !crate::superbounce_assist::tapped() {
                return Err(unavailable(
                    "the pad tap is not in place (the superbounce-assist feature is off), so \
                     no seat can be driven",
                ));
            }
            if port == PORT && crate::player_goto::running() {
                return Err(invalid(
                    "a player.goto drive holds player.0; player.goto_cancel stops it",
                ));
            }
            if port == PORT && crate::superbounce_verify::drives_pad() {
                return Err(invalid(
                    "a superbounce.verify batch is driving player.0; superbounce.verify_cancel stops it",
                ));
            }
            ctx.read_guest(|m| view(m, port))?.map_err(unavailable)?;
            match wanted {
                Want::Campaign(_, hints) => turn_on_campaign(port, ask, hints),
                Want::On(_, Some(r)) => {
                    let legs = ctx
                        .read_guest(|m| agent::campaign_route::resolve(m, &r.ways))?
                        .map_err(|e| invalid(format!("{}: {e}", wire::BOT)))?;
                    let legs = legs.into_iter().map(route::Leg::from_resolved).collect();
                    let mut route = route::Route::new(legs, r.looped, r.within, r.window);
                    route.direct = p.to.is_some();
                    turn_on_route(port, ask, route);
                }
                _ => turn_on(port, ask),
            }
        }
    }
    let reply = || serde_json::to_value(status(port)).expect("player.bot serialises");
    let wait = p.wait_ticks.unwrap_or(0);
    if wait == 0 {
        return Ok(reply());
    }
    let Some((generation, started)) = pending_route(port) else {
        return Ok(reply());
    };
    // Read only the host's route book. In an accelerated game the seat
    // can play many hundreds of ticks inside the normal RPC deadline.
    let since = timeline::host_clock::Instant::now();
    ctx.defer_host_wall(std::time::Duration::from_secs(60), move || {
        let result = {
            let Some(b) = books(port) else {
                return Some(Err(unavailable("no such seat")));
            };
            if b.generation != generation {
                return Some(Err(unavailable("another drive replaced this route")));
            }
            if b.ticks.saturating_sub(started) < wait
                && since.elapsed().as_secs() < 55
                && running_route(&b)
            {
                return None;
            }
            snapshot(&b, port)
        };
        Some(Ok(
            serde_json::to_value(result).expect("player.bot serialises")
        ))
    });
    Ok(Value::Null)
}

/// `player.bot_status`.
fn bot_status(v: Value, _: &mut GameCtx<'_>) -> Result<Value, RpcError> {
    let p: wire::BotStatusParams = if v.is_null() {
        Default::default()
    } else {
        serde_json::from_value(v).map_err(|e| invalid(format!("{}: {e}", wire::BOT_STATUS)))?
    };
    let port = p.player.unwrap_or(PORT);
    if port as usize >= SEATS {
        return Err(invalid(format!("{}: player {port}: a local seat, 0 to 3", wire::BOT_STATUS)));
    }
    Ok(serde_json::to_value(status(port)).expect("player.bot_status serialises"))
}

fn pending_route(port: u32) -> Option<(u64, u64)> {
    let b = books(port)?;
    running_route(&b).then_some((b.generation, b.ticks))
}

fn running_route(b: &Books) -> bool {
    b.seat
        .as_ref()
        .and_then(|s| s.route.as_ref())
        .is_some_and(|r| !r.done())
}

mod asks;
pub(crate) mod journey;
pub mod route;

/// Adds the method to `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_game_method(wire::BOT, Access::Act, bot);
    agent.add_game_method(wire::BOT_STATUS, Access::Read, bot_status);
    engine::hs_runtime::on_cinematic(
        "player.bot",
        std::sync::Arc::new(|on| CINEMATIC.store(on, Ordering::Relaxed)),
    );
}

#[cfg(test)]
mod tests;
