//! `player.bot`: hand `player.0`, the local human seat, to a Clanker brain
//! for benchmarks and spectating, and back (docs/extensions/agent/agent-api-sim.md,
//! "`player.bot`: a Clanker plays the player's seat").
//!
//! The brain is the one phantoms run ([`bots::Brain`]), with the
//! personality hashed from the seat's own name, as a phantom's is from its
//! gamertag. It is not a bot seat: nothing signs in, no bot account is
//! made, and the player and the game record stay the player's. The brain
//! only holds the pad.
//!
//! It plays through the pad tap ([`crate::superbounce_assist::AssistTap`],
//! the one `player.goto` drives): at each read of the first controller
//! the tap calls [`pad_read`], which finds the seat on that port in a
//! multiplayer game, samples the brain once per game tick (its view read
//! from guest memory by the seat's machine id, as a phantom's is) and
//! gives the game the brain's pad in place of the one held. In a
//! campaign level the brain fights the level's AI (`bots::coop`'s actor
//! read, the seat played alone: [`bots::coop::set_solo`]) and, with a
//! route, walks its waypoints between fights ([`route`]). Outside a
//! multiplayer or campaign game the real pad goes through. A real press while the
//! brain plays hands the seat back at once; so does `on: false`, or the
//! `player.bot` setting turned off. The map's nav mesh is asked for as
//! `player.goto` asks for it ([`crate::player_goto::nav_for`]), so the
//! brain has it with no phantom in the game.

use std::sync::atomic::{AtomicBool, Ordering};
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

/// The controller port whose pad the brain holds: the first local player.
pub const PORT: u32 = crate::superbounce_assist::PORT;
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
    /// The seat's machine id, which the brain finds its player by.
    pub machine: [u8; 6],
    /// The seat's name, which its personality is hashed from.
    pub name: String,
    /// The loaded map, for its nav mesh.
    pub map: Option<String>,
    /// A campaign game (else a multiplayer one).
    pub campaign: bool,
    /// The seat's unit's position; `None` with no living unit.
    pub position: Option<route::Position>,
}

/// The name a seat with none plays under.
pub const NO_NAME: &str = "Player";

/// The seat on [`PORT`] in a multiplayer or campaign game: `Ok(None)`
/// with no such game or seat (menus, a load), `Err` when the brain can't
/// play it: another listed player shares its machine (split screen), and
/// the brain, which finds itself by machine, can't tell them apart.
pub fn view(m: &dyn GuestMemory) -> Result<Option<View>, String> {
    let campaign = match bots::guest::game_mode(m) {
        Some(bots::guest::MODE_MULTIPLAYER) => false,
        Some(bots::guest::MODE_CAMPAIGN) => true,
        _ => return Ok(None),
    };
    let Some(tick) = bots::guest::game_tick(m) else {
        return Ok(None);
    };
    let read = || -> Result<Option<([u8; 6], String, usize, players::Player)>, guest_layout::memory::MemFault> {
        let Some(array) = players::array(m)? else {
            return Ok(None);
        };
        let mut seat = None;
        let mut machines = Vec::new();
        for entry in array.live_iter(m, 16)? {
            let (_, p) = entry?;
            if !p.listed(m)? {
                continue;
            }
            let machine = p.machine(m)?;
            if p.local_user(m)? == PORT as i16 && seat.is_none() {
                seat = Some((machine, p.name(m).unwrap_or_default(), p));
            }
            machines.push(machine);
        }
        Ok(seat.map(|(machine, name, player)| {
            let sharing = machines.iter().filter(|x| **x == machine).count();
            (machine, name, sharing, player)
        }))
    };
    match read() {
        Ok(Some((machine, name, sharing, player))) => {
            if sharing > 1 {
                return Err(format!(
                    "player.0 shares its machine with {} other local player(s) (split screen)",
                    sharing - 1
                ));
            }
            let name = if name.trim().is_empty() {
                NO_NAME.to_owned()
            } else {
                name
            };
            let map = crate::health::loaded_map_name(m)
                .ok()
                .filter(|n| !n.is_empty());
            let position = agent::sim::state::unit(m, player)
                .ok()
                .flatten()
                .and_then(|body| {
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
    view: fn(&dyn GuestMemory) -> Result<Option<View>, String>,
}

const GAME: Hooks = Hooks { make: brain, view };

struct Seat {
    ask: Ask,
    hooks: Hooks,
    source: Option<Box<dyn PadSource>>,
    /// The waypoints to walk between fights.
    route: Option<route::Route>,
    /// The goal last given the brain as an order.
    issued: Option<[f32; 3]>,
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
    fn new(ask: Ask, hooks: Hooks) -> Seat {
        Seat {
            ask,
            hooks,
            source: None,
            route: None,
            issued: None,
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
        solo(None);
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
        solo(v.campaign.then_some(v.machine));
        let (ask, make) = (self.ask, self.hooks.make);
        if self.source.is_none() {
            // A new brain has no order yet.
            self.issued = None;
        }
        let source = self.source.get_or_insert_with(|| make(ask, &v.name));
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
        let host = source.pad(&Frame {
            frame: self.frame,
            tick: v.tick,
            machine: v.machine,
            guest: m,
        });
        self.pad = host.to_gamepad(&Default::default(), false);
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
    /// The last ask, for the status once off.
    last: Ask,
    /// The route as it stood when the seat was handed back.
    last_route: Option<wire::RouteStatus>,
    /// A waiting call must not report a replacement route as its result.
    generation: u64,
}

static BOOKS: Mutex<Books> = Mutex::new(Books {
    seat: None,
    ticks: 0,
    off: None,
    last_route: None,
    generation: 0,
    last: Ask {
        skill: Skill::Normal,
        style: Style::Normal,
        engage: true,
    },
});
/// The brain has the seat: the tap's one check when it hasn't.
static ON: AtomicBool = AtomicBool::new(false);
/// A cutscene holds the player (`cinematic_start` to `cinematic_stop`,
/// `engine::hs_runtime::on_cinematic`): the route counts no stall.
static CINEMATIC: AtomicBool = AtomicBool::new(false);

/// Whether the brain has `player.0`'s pad.
pub fn active() -> bool {
    ON.load(Ordering::Relaxed)
}

fn turn_on_with(ask: Ask, hooks: Hooks, route: Option<route::Route>) {
    let mut b = lock(&BOOKS);
    let same = b.seat.as_ref().is_some_and(|s| s.ask == ask);
    if !same || route.is_some() {
        b.generation = b.generation.wrapping_add(1);
    }
    if !same {
        b.seat = Some(Seat::new(ask, hooks));
        b.ticks = 0;
    }
    if let (Some(r), Some(seat)) = (route, b.seat.as_mut()) {
        seat.route = Some(r);
        // The new route's first goal is given at the next sample.
        seat.issued = None;
        if let Some(s) = &mut seat.source {
            s.reset_input();
            s.order(None);
        }
    }
    b.last = ask;
    b.off = None;
    b.last_route = None;
    ON.store(true, Ordering::Relaxed);
}

/// Hands the seat to the brain (a new ask starts a new brain).
pub fn turn_on(ask: Ask) {
    turn_on_with(ask, GAME, None);
}

/// Hands the seat to the brain with a route to walk (it replaces the
/// one it walks, if any).
pub fn turn_on_route(ask: Ask, route: route::Route) {
    turn_on_with(ask, GAME, Some(route));
}

/// Tells the bots which campaign seat a brain plays alone, when that
/// changes.
fn solo(machine: Option<[u8; 6]>) {
    if bots::coop::solo() != machine {
        bots::coop::set_solo(machine);
    }
}

/// Hands the seat back, saying why.
pub fn turn_off(why: &str) {
    let mut b = lock(&BOOKS);
    off(&mut b, why);
}

fn off(b: &mut Books, why: &str) {
    if let Some(seat) = b.seat.take() {
        b.off = Some(why.to_owned());
        b.last_route = seat.route.as_ref().map(route::Route::status);
    }
    solo(None);
    ON.store(false, Ordering::Relaxed);
}

/// Where the seat stands.
pub fn status() -> BotStatus {
    snapshot(&lock(&BOOKS))
}

fn snapshot(b: &Books) -> BotStatus {
    let ask = b.seat.as_ref().map_or(b.last, |s| s.ask);
    BotStatus {
        on: b.seat.is_some(),
        driving: b.seat.as_ref().is_some_and(|s| s.driving),
        difficulty: skill_name(ask.skill).into(),
        style: ask.style.name().into(),
        engage: (b.seat.is_some() || b.last_route.is_some()).then_some(ask.engage),
        name: b.seat.as_ref().and_then(|s| s.name.clone()),
        ticks: b.ticks,
        off: b.off.clone(),
        game: b.seat.as_ref().and_then(|s| s.game).map(str::to_owned),
        route: match &b.seat {
            Some(s) => s.route.as_ref().map(route::Route::status),
            None => b.last_route.clone(),
        },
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

/// At a read of [`PORT`]'s pad (the tap): `real` is what the player
/// holds. The pad to give the game in its place, or `None` to let the
/// real one through: the brain is off, there is no multiplayer or
/// campaign game, or the press in `real` has just handed the seat back.
pub fn pad_read(real: &Gamepad, m: &dyn GuestMemory) -> Option<Gamepad> {
    if !active() {
        return None;
    }
    let mut b = lock(&BOOKS);
    let seat = b.seat.as_mut()?;
    let v = match (seat.hooks.view)(m) {
        Ok(Some(v)) => v,
        Ok(None) => {
            seat.idle();
            return None;
        }
        Err(why) => {
            off(&mut b, &why);
            return None;
        }
    };
    if pressed(real) {
        off(&mut b, "pad");
        return None;
    }
    if seat.route.as_ref().is_some_and(|r| r.direct)
        && let (Some(old), Some(new)) = (&seat.map, &v.map)
        && old != new
    {
        off(&mut b, "map_changed");
        return None;
    }
    let fresh = seat.tick != Some(v.tick);
    let pad = seat.sample(&v, m);
    if let Some(why) = seat
        .route
        .as_ref()
        .and_then(|r| r.handback(seat.ask.engage))
    {
        off(&mut b, why);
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
        turn_on(Ask::default());
    }
    store.on_change(key, |v| match v {
        settings::Value::Bool(true) => turn_on(Ask::default()),
        _ if active() => turn_off("setting"),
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
    match want(&p).map_err(|e| invalid(format!("{}: {e}", wire::BOT)))? {
        Want::Read => {}
        Want::Off => {
            if active() {
                turn_off("agent");
            }
        }
        Want::On(ask, route_ask) => {
            if !crate::superbounce_assist::tapped() {
                return Err(unavailable(
                    "the pad tap is not in place (the superbounce-assist feature is off), so \
                     player.0 can't be driven",
                ));
            }
            if crate::player_goto::running() {
                return Err(invalid(
                    "a player.goto drive holds player.0; player.goto_cancel stops it",
                ));
            }
            if crate::superbounce_verify::drives_pad() {
                return Err(invalid(
                    "a superbounce.verify batch is driving player.0; superbounce.verify_cancel stops it",
                ));
            }
            ctx.read_guest(view)?.map_err(unavailable)?;
            match route_ask {
                None => turn_on(ask),
                Some(r) => {
                    let legs = ctx
                        .read_guest(|m| agent::campaign_route::resolve(m, &r.ways))?
                        .map_err(|e| invalid(format!("{}: {e}", wire::BOT)))?;
                    let legs = legs.into_iter().map(route::Leg::from_resolved).collect();
                    let mut route = route::Route::new(legs, r.looped, r.within, r.window);
                    route.direct = p.to.is_some();
                    turn_on_route(ask, route);
                }
            }
        }
    }
    let reply = || serde_json::to_value(status()).expect("player.bot serialises");
    let wait = p.wait_ticks.unwrap_or(0);
    if wait == 0 {
        return Ok(reply());
    }
    let Some((generation, started)) = pending_route() else {
        return Ok(reply());
    };
    // Read only the host's route book. In an accelerated game the seat
    // can play many hundreds of ticks inside the normal RPC deadline.
    let since = timeline::host_clock::Instant::now();
    ctx.defer_host_wall(std::time::Duration::from_secs(60), move || {
        let result = {
            let b = lock(&BOOKS);
            if b.generation != generation {
                return Some(Err(unavailable("another drive replaced this route")));
            }
            if b.ticks.saturating_sub(started) < wait
                && since.elapsed().as_secs() < 55
                && running_route(&b)
            {
                return None;
            }
            snapshot(&b)
        };
        Some(Ok(
            serde_json::to_value(result).expect("player.bot serialises")
        ))
    });
    Ok(Value::Null)
}

fn pending_route() -> Option<(u64, u64)> {
    let b = lock(&BOOKS);
    running_route(&b).then_some((b.generation, b.ticks))
}

fn running_route(b: &Books) -> bool {
    b.seat
        .as_ref()
        .and_then(|s| s.route.as_ref())
        .is_some_and(|r| !r.done())
}

pub mod route;

/// Adds the method to `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_game_method(wire::BOT, Access::Act, bot);
    engine::hs_runtime::on_cinematic(
        "player.bot",
        std::sync::Arc::new(|on| CINEMATIC.store(on, Ordering::Relaxed)),
    );
}

#[cfg(test)]
mod tests;
