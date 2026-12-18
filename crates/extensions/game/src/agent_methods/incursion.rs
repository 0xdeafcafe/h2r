//! The private Incursion host owns capture and rewards. Studio
//! proposes named goals, never progress. Traversal runs the same objective
//! without the historical opposing-bot pilot. Native play uses the open kit.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use agent::hot::region::{is_incursion, solo};
use agent::sim::{
    calls::{self, Call, PendingCall, Shared},
    state,
};
use agent::{Access, Agent, GameCtx};
use agent_proto::{Boundary, Phase, RpcError, code};
use bots::{
    brain::Order,
    phantom::{self, PhantomHandle, session},
};
use guest_layout::{
    GuestMemory,
    view::{objects, players},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{agent_glue, editor_bots, hud_kit};

mod activity;
mod adviser;
mod ford;
#[cfg(any(feature = "gpu", test))]
mod headlights;
mod native;
mod objective;
mod score;
use objective::{Objective, Sequence};

const METHOD: &str = "incursion.encounter";
const CUE: u64 = 90;
const ARRIVAL_TIMEOUT: u64 = 450;
const HOLD: u32 = 60;
const CAPTURE_RADIUS: f32 = 3.0;
const HEIGHT_TOLERANCE: f32 = 1.5;
type Point = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Zone {
    Yard,
    Deck,
}

impl Zone {
    fn other(self) -> Self {
        match self {
            Self::Yard => Self::Deck,
            Self::Deck => Self::Yard,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum FlyoverRole {
    None,
    Support,
    Pressure,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    epoch: u64,
    index: u32,
    yard: Point,
    deck: Point,
    exit: Point,
    #[serde(default)]
    arrivals: Vec<Point>,
    #[serde(default)]
    to_deck: Vec<Point>,
    squad_size: u8,
    target: Zone,
    objective: Zone,
    #[serde(default)]
    sequence: Sequence,
    #[serde(default)]
    activity: Option<activity::Activity>,
    #[serde(default)]
    traversal: bool,
    #[serde(default)]
    native: Option<native::Intent>,
    #[serde(default)]
    convoy: Vec<Point>,
    #[serde(default)]
    outpost: Option<native::Outpost>,
    #[serde(default)]
    carrier: bool,
    #[serde(default)]
    flyover: i8,
    #[serde(default)]
    flyover_role: Option<FlyoverRole>,
    #[serde(default)]
    flyover_variant: u8,
    #[serde(default)]
    reward_room: bool,
    /// Garrison a 96 or 128 wu island's camp, its second encounter area,
    /// once the walk binds it.
    #[serde(default)]
    island_camp: bool,
    #[serde(default)]
    intel: Option<Point>,
    #[serde(default)]
    guide_walk: Option<Vec<Point>>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Start(Plan),
    Status {
        epoch: u64,
        index: u32,
    },
    Redirect {
        epoch: u64,
        index: u32,
        target: Zone,
    },
    Stop {
        epoch: u64,
        index: u32,
        #[serde(default)]
        commit: Option<u64>,
    },
}

fn invalid(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, msg)
}
fn unavailable(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, msg)
}
fn within(a: Point, b: Point, r: f32) -> bool {
    (a[2] - b[2]).abs() <= HEIGHT_TOLERANCE && (a[0] - b[0]).hypot(a[1] - b[1]) <= r
}

fn distance2(a: Point, b: Point) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum()
}

impl Plan {
    // The rolling environments leave the road open to players who pass by.
    fn optional_challenge(&self) -> bool {
        self.native.is_some() && [48., 56., 62.].contains(&self.deck[1].abs())
    }

    fn start_cue(&self) -> Option<&'static str> {
        if self.optional_challenge() {
            // Wait for the roster and the actual flag or intel pickup.
            None
        } else if self.native.is_some() {
            Some("Incursion. Securing the crossing.")
        } else if self.traversal {
            Some("Incursion traversal. No patrols.")
        } else {
            Some(match self.target {
                Zone::Yard => "Patrol inbound to the yard",
                Zone::Deck => "Patrol inbound to the upper deck",
            })
        }
    }

    // A region can host several visits without a new terrain commit.
    // A delayed Start or Stop must still name this precise encounter.
    fn matches_receipt(&self, epoch: u64, index: u32, commit: Option<u64>) -> bool {
        self.epoch == epoch && self.index == index && self.native.map(|n| n.commit) == commit
    }

    fn can_return_after(
        &self,
        previous: &Plan,
        stop_requested: bool,
        retirement: &native::Retirement,
    ) -> bool {
        let (Some(next), Some(last)) = (self.native, previous.native) else {
            return false;
        };
        stop_requested
            && matches!(retirement, native::Retirement::Confirmed)
            && self.epoch == previous.epoch
            && previous.index >= 4
            && previous.index.checked_add(1) == Some(self.index)
            && self.optional_challenge()
            && matches!(
                (next.site_for(self.index), last.site_for(previous.index)),
                (Ok(a), Ok(b)) if a != b
            )
    }

    // Studio can continue the checked ramp through the control to a nearby
    // dispatch window. Only the patrol goes there. Capture stays at deck.
    fn patrol_post(&self) -> (Point, f32) {
        if self.target == Zone::Deck
            && let [.., control, post] = self.to_deck.as_slice()
            && *control == self.deck
            && *post
                == [
                    self.deck[0] - 3.,
                    self.deck[1] - self.deck[1].signum() * 6.,
                    self.deck[2],
                ]
        {
            return (*post, 0.32);
        }
        (self.point(self.target), 2.5)
    }

    fn point(&self, zone: Zone) -> Point {
        match zone {
            Zone::Yard => self.yard,
            Zone::Deck => self.deck,
        }
    }

    fn check(&self) -> Result<(), RpcError> {
        if !self.convoy.is_empty() {
            native::check_drive(self)?;
        }
        if self.carrier && (self.outpost.is_none() || self.deck[1].abs() != 56.
            || self.flyover_role != Some(FlyoverRole::Pressure) || self.flyover_variant < 128)
        {
            return Err(invalid("carrier needs a first island visit with a pressure transport"));
        }
        if self.outpost.is_some_and(|o| self.convoy.is_empty() || !o.valid(self.deck)) {
            return Err(invalid("outpost needs checked positions beside this site's drive"));
        }
        if self.activity.is_some_and(|task| !cfg!(feature = "rules") || !task.compatible(self)) {
            return Err(invalid("activity needs a compatible native sequence, rules and at least six defenders"));
        }
        if self.index > 4 && !self.optional_challenge() {
            return Err(invalid("returns require a native environment challenge"));
        }
        if self.reward_room && self.native.is_none() {
            return Err(invalid("a reward room requires native crews"));
        }
        if self.island_camp && (self.native.is_none() || self.deck[1].abs() != 56.) {
            return Err(invalid("an island camp requires native crews on an island visit"));
        }
        if self.intel.is_some() && (self.native.is_none() || self.sequence != Sequence::Relay) {
            return Err(invalid("intel must be at the native relay stores"));
        }
        if !(-1..=1).contains(&self.flyover) || (self.flyover != 0 && self.native.is_none()) {
            return Err(invalid("flyover needs native crews and direction -1, 0 or 1"));
        }
        if self
            .flyover_role
            .is_some_and(|role| (role == FlyoverRole::None) != (self.flyover == 0))
        {
            return Err(invalid("flyover role and direction disagree"));
        }
        if let Some(intent) = self.native {
            intent.check(self)?;
        } else if self.guide_walk.is_some() {
            return Err(invalid("guide_walk requires native crews"));
        }
        if (self.native.is_none() && !(1..=4).contains(&self.squad_size)) || self.arrivals.len() > 4 {
            return Err(invalid(
                "squad_size must be 1..4 with at most four arrivals",
            ));
        }
        if !self.traversal && self.arrivals.len() < usize::from(self.squad_size) {
            return Err(invalid("the bot pilot needs an arrival per defender"));
        }
        if self.traversal && !self.arrivals.is_empty() {
            return Err(invalid("omit patrol arrivals in traversal"));
        }
        if self.sequence != Sequence::Single
            && (self.yard[2] - self.deck[2]).abs() <= 2.0 * HEIGHT_TOLERANCE
            && (self.yard[0] - self.deck[0]).hypot(self.yard[1] - self.deck[1])
                <= 2.0 * CAPTURE_RADIUS
        {
            return Err(invalid("yard and deck capture volumes overlap"));
        }
        if self.to_deck.len() > 24 {
            return Err(invalid("at most 24 walking waypoints"));
        }
        for &[x, y, z] in self
            .arrivals
            .iter()
            .chain(&self.to_deck)
            .chain([&self.yard, &self.deck, &self.exit])
        {
            if !(-32.0..=1312.0).contains(&x)
                || !(-480.0..=480.0).contains(&y)
                || !(-32.0..=160.0).contains(&z)
            {
                return Err(invalid("encounter point outside the Incursion play volume"));
            }
        }
        for (i, &p) in self.arrivals.iter().enumerate() {
            if self.arrivals[..i]
                .iter()
                .any(|&other| within(p, other, 1.5))
            {
                return Err(invalid("arrival positions overlap"));
            }
        }
        Ok(())
    }

    fn validate_routes(&self) -> Result<(), RpcError> {
        use bots::mind::live::route;
        let mut from = self.yard;
        for to in self.to_deck.iter().copied().chain([self.deck]) {
            if from != to {
                route(from, to).map_err(unavailable)?;
            }
            from = to;
        }
        if !self.traversal {
            for &p in self.arrivals.iter().take(self.squad_size.into()) {
                route(p, self.yard).map_err(unavailable)?;
            }
        }
        Ok(())
    }

    /// Rejoin the checked ramp at the nearest waypoint, including when
    /// a redirect reverses a patrol halfway up it.
    fn approach(&self, at: Point) -> VecDeque<Point> {
        let mut path = VecDeque::new();
        if let Some((nearest, _)) = self
            .to_deck
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance2(**a, at).total_cmp(&distance2(**b, at)))
        {
            match self.target {
                Zone::Yard => path.extend(self.to_deck[..=nearest].iter().rev().copied()),
                Zone::Deck => path.extend(self.to_deck[nearest..].iter().copied()),
            }
        }
        path
    }
}

/// Resolve salted handles on this tick. A rider uses the vehicle position
/// for the capture ring, but earns the reward on their own living unit.
#[derive(Clone, Copy)]
struct Body {
    player: u32,
    team: i8,
    unit: u32,
    body: objects::Body,
    at: Point,
}

// A slung weapon can have no parent. Compare full salted object handles,
// never just tags (a spare on the ground can be the same model).
fn weapon_slots(m: &dyn GuestMemory, unit: objects::Body) -> Result<[u32; 4], String> {
    guest_layout::Unit::at(unit.addr)
        .weapons(m)
        .map(|slots| slots.map(|slot| slot.raw()))
        .map_err(|e| format!("weapon slots: {e:?}"))
}

// Cleanup must also protect a rider's weapons and must not interpret a
// failed player or unit read as permission to delete a pickup.
fn local_weapon_slots(m: &dyn GuestMemory) -> Result<[u32; 4], String> {
    let read = |e| format!("weapon owner: {e:?}");
    let seats = players::array(m).map_err(read)?.ok_or("missing players")?;
    for (_, player) in seats.live(m, 16).map_err(read)? {
        if !player.listed(m).map_err(read)? || player.local_user(m).map_err(read)? != 0 {
            continue;
        }
        let Some(id) = player.unit(m).map_err(read)? else { break };
        let Some((objects::BIPED, unit)) = objects::get(m, id).map_err(read)? else {
            return Err("missing weapon owner".into());
        };
        return weapon_slots(m, unit);
    }
    Ok([u32::MAX; 4])
}

fn body(m: &dyn GuestMemory, bot: Option<PhantomHandle>) -> Option<Body> {
    let seats = players::array(m).ok()??;
    for (handle, p) in seats.live(m, 16).ok()? {
        if !p.listed(m).ok()? {
            continue;
        }
        match bot {
            None if p.local_user(m).ok()? != 0 => continue,
            Some(h) if bots::guest::player_machine(m, p.addr).ok()? != phantom::machine_id(h) => {
                continue;
            }
            _ => {}
        }
        let unit = p.unit(m).ok()??;
        let (_, body) = objects::get(m, unit).ok()??;
        if body.damage_flags(m).ok()? & guest_layout::object::DEPLETED != 0 {
            return None;
        }
        let at = match body.parent(m).ok()? {
            Some(parent) => objects::get(m, parent).ok()??.1.position(m).ok()?,
            None => body.position(m).ok()?,
        };
        return Some(Body {
            player: handle.raw(),
            team: p.team(m).ok()?,
            unit: unit.raw(),
            body,
            at,
        });
    }
    None
}

struct Defender {
    handle: PhantomHandle,
    name: String,
    arrival: Point,
    move_call: Option<PendingCall>,
    first: Option<u32>,
    live: Option<Body>,
    order: Option<(Order, bool)>,
    retired: bool,
    reached: bool,
    path: VecDeque<Point>,
    best: f32,
    advanced: u64,
}

impl Defender {
    fn new(handle: PhantomHandle, name: String, arrival: Point) -> Self {
        Self {
            handle,
            name,
            arrival,
            first: None,
            live: None,
            move_call: None,
            order: None,
            retired: false,
            reached: false,
            path: VecDeque::new(),
            best: f32::INFINITY,
            advanced: 0,
        }
    }

    fn retire(&mut self) {
        self.move_call = None;
        self.live = None;
        if !self.retired {
            // Handles are unique. Never take a player's seat or any other
            // phantom with this one. The seater forgets delisted handles.
            let _ = phantom::remove(self.handle);
            self.retired = true;
        }
    }

    fn refresh(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        team: i8,
        plan: &Plan,
        tick: u64,
    ) -> Result<(), String> {
        if self.retired {
            return Ok(());
        }
        let current = body(m, Some(self.handle));
        if let Some(first) = self.first {
            if !current.is_some_and(|b| b.unit == first) {
                // A dead defender cannot re-enter on the player's spawn pad.
                self.retire();
                return Ok(());
            }
        }
        let Some(b) = current else { return Ok(()) };
        if b.team != team {
            return Err(format!(
                "{} joined team {} instead of {team}",
                self.name, b.team
            ));
        }
        if self.first.is_none() {
            let mut pos = self.arrival;
            pos[2] += 0.10;
            self.move_call = Some(calls::submit(
                calls,
                Call::Teleport {
                    player: b.player,
                    pos: Some(pos),
                    facing: None,
                    exact: true,
                },
            )?);
            self.first = Some(b.unit);
            return Ok(());
        }
        if let Some(ticket) = &self.move_call {
            let Some(response) = ticket.outcome() else {
                return Ok(());
            };
            response.map_err(|e| e.message)?;
            self.move_call = None;
            if !within(b.at, self.arrival, 1.5) {
                return Err(format!(
                    "{} did not arrive at the checked landing",
                    self.name
                ));
            }
            self.advanced = tick;
            self.path = plan.approach(b.at);
        }
        self.live = Some(b);
        Ok(())
    }

    fn direct(&mut self, m: &dyn GuestMemory, plan: &Plan, player: Option<Point>, tick: u64) {
        let Some(b) = self.live else { return };
        let (to, radius) = plan.patrol_post();
        self.reached |= within(b.at, to, radius);
        while self.path.front().is_some_and(|&p| within(b.at, p, 1.25)) {
            self.path.pop_front();
            self.best = f32::INFINITY;
        }
        let next = self.path.front().copied().unwrap_or(to);
        let remaining = distance2(b.at, next).sqrt();
        if remaining + 0.25 < self.best {
            self.best = remaining;
            self.advanced = tick;
        }
        // A patrol can return fire and fight a nearby player en route.
        // Keep the waypoint order so it can resume walking after combat.
        let damaged =
            b.body.shield(m).is_ok_and(|v| v < 0.99) || b.body.health(m).is_ok_and(|v| v < 0.99);
        let engage = self.reached
            || tick.saturating_sub(self.advanced) >= 450
            || damaged
            || player.is_some_and(|p| distance2(b.at, p) <= 18. * 18.);
        let order = if self.reached {
            Order::Hold(to, radius)
        } else {
            Order::GoUntilCleared(next)
        };
        if self.order != Some((order, engage))
            && phantom::global().direct(self.handle, order, engage)
        {
            self.order = Some((order, engage));
        }
    }

    fn view(&self) -> Value {
        json!({"handle":self.handle.0,"name":self.name,"alive":self.live.is_some(),
            "player":self.live.map(|b|b.player & 0xffff), "unit":self.live.map(|b|format!("{:08x}",b.unit)),
            "team":self.live.map(|b|b.team),"position":self.live.map(|b|b.at),
            "arrived":self.reached, "retired":self.retired, "waypoint":self.path.front(),
            "engage":self.order.is_some_and(|(_,engage)|engage) && !self.retired})
    }
}

/// Historical multiplayer bot pilot only. Traversal never constructs one.
/// A native squad would need its own admission, navigation and orders.
struct Pilot {
    start: u64,
    defenders: Vec<Defender>,
    arrival_error: Option<String>,
    pending: Option<Redirect>,
}

struct Redirect {
    target: Zone,
    warned_at: u64,
    player: u32,
    patrol: Vec<u32>,
}

impl Pilot {
    fn withdraw(&mut self) {
        self.pending = None;
        for d in &mut self.defenders {
            d.retire()
        }
    }

    fn cleared(&self) -> bool {
        self.arrival_error.is_some()
            || (!self.defenders.is_empty() && self.defenders.iter().all(|d| d.retired))
    }

    fn warn(
        &mut self,
        m: &dyn GuestMemory,
        current: Zone,
        target: Zone,
        tick: u64,
    ) -> Result<(), RpcError> {
        // RPCs run before the ticker. Re-read the salted bodies even when
        // last tick's status says the patrol was alive. An unconfirmed
        // landing or a respawn cannot stand in for a deployed defender.
        let Some(player) = body(m, None) else {
            self.pending = None;
            return Err(invalid("no living player to warn"));
        };
        let patrol: Vec<_> = self
            .defenders
            .iter()
            .filter_map(|d| {
                let live = d.live?;
                let now = body(m, Some(d.handle))?;
                (now.unit == live.unit && now.team == live.team).then_some(now.unit)
            })
            .collect();
        if self.cleared() || patrol.is_empty() {
            self.pending = None;
            return Err(invalid("no live patrol to redirect"));
        }
        // A retry cannot postpone a warning or cancel it by repeating the
        // still-active destination. There are only two legal destinations.
        if current == target || self.pending.is_some() {
            return Ok(());
        }
        let warning = match target {
            Zone::Yard => "Patrol turns toward the yard in 3 seconds",
            Zone::Deck => "Patrol turns toward the upper deck in 3 seconds",
        };
        if !hud_kit::notify(0, warning) {
            return Err(unavailable("could not warn the player"));
        }
        self.pending = Some(Redirect {
            target,
            warned_at: tick,
            player: player.unit,
            patrol,
        });
        Ok(())
    }

    fn release(&mut self, plan: &mut Plan, player: Option<u32>, tick: u64) {
        let Some(order) = &self.pending else { return };
        if player != Some(order.player)
            || !self
                .defenders
                .iter()
                .any(|d| d.live.is_some_and(|b| order.patrol.contains(&b.unit)))
        {
            self.pending = None;
            return;
        }
        if tick.saturating_sub(order.warned_at) < CUE {
            return;
        }
        plan.target = order.target;
        self.pending = None;
        for d in &mut self.defenders {
            d.order = None;
            d.reached = false;
            d.advanced = tick;
            d.best = f32::INFINITY;
            if let Some(b) = d.live {
                d.path = plan.approach(b.at)
            }
        }
    }

    fn seat(&mut self, plan: &Plan, team: i8) -> Result<(), String> {
        for &arrival in plan.arrivals.iter().take(plan.squad_size.into()) {
            let mut seats =
                editor_bots::global().add(1, editor_bots::Difficulty::Normal, Some(team as u8))?;
            let seat = seats.pop().ok_or("no defender seated")?;
            let handle = PhantomHandle(seat.handle);
            self.defenders
                .push(Defender::new(handle, seat.name, arrival));
            // Hold neutral input until the guest confirms the landing.
            if !phantom::global().hold_pad(handle, Some(Default::default())) {
                return Err("defender unavailable for arrival".into());
            }
        }
        Ok(())
    }

    fn advance(
        &mut self,
        plan: &mut Plan,
        team: i8,
        m: &dyn GuestMemory,
        calls: &Shared,
        player: Option<Body>,
        tick: u64,
    ) -> Result<(), String> {
        let elapsed = tick.saturating_sub(self.start);
        if elapsed >= CUE && self.defenders.is_empty() {
            if player.is_some_and(|p| {
                plan.arrivals
                    .iter()
                    .take(plan.squad_size.into())
                    .any(|&at| within(p.at, at, 3.0))
            }) {
                return Err("a landing is occupied by the player".into());
            }
            self.seat(plan, team)?;
        }
        // Check every arrival and loss before issuing even one new order.
        for d in &mut self.defenders {
            d.refresh(m, calls, team, plan, tick)?;
            if !d.retired && d.live.is_none() && elapsed > CUE + ARRIVAL_TIMEOUT {
                return Err(format!("{} never arrived", d.name));
            }
        }
        self.release(plan, player.map(|b| b.unit), tick);
        for d in &mut self.defenders {
            d.direct(m, plan, player.map(|b| b.at), tick);
        }
        Ok(())
    }
}

struct Encounter {
    challenge: activity::State,
    advice: Option<adviser::Cue>,
    merit: score::Expedition,
    plan: Plan,
    #[cfg(feature = "gpu")]
    music: crate::sound_feed::incursion::Score,
    objective: Objective,
    pilot: Option<Pilot>,
    native: Option<native::Native>,
    team: i8,
    stopped: bool,
    // An automatic stop after an error is not an acknowledged handoff.
    stop_requested: bool,
    error: Option<String>,
}

impl Encounter {
    fn new(plan: Plan, start: u64, team: i8) -> Self {
        Self {
            challenge: Default::default(),
            advice: None,
            merit: Default::default(),
            objective: Objective::new(if plan.native.is_some() && plan.sequence == Sequence::Single {
                Zone::Deck
            } else {
                plan.objective
            }),
            #[cfg(feature = "gpu")]
            music: Default::default(),
            native: None,
            pilot: (!plan.traversal && plan.native.is_none()).then(|| Pilot {
                start,
                defenders: Vec::new(),
                arrival_error: None,
                pending: None,
            }),
            plan,
            team,
            stopped: false,
            stop_requested: false,
            error: None,
        }
    }

    fn complete(&self) -> bool {
        self.objective.complete()
    }

    fn matches_receipt(&self, epoch: u64, index: u32, commit: Option<u64>) -> bool {
        self.plan.matches_receipt(epoch, index, commit)
            && self.native.as_ref().map(native::Native::commit) == commit
    }

    fn stop(&mut self) {
        self.challenge.clear();
        if let Some(n) = &self.native {
            n.cancel();
        }
        if let Some(pilot) = &mut self.pilot {
            pilot.withdraw();
        }
        self.stopped = true;
        #[cfg(feature = "gpu")]
        self.music.stop();
        #[cfg(feature = "rules")]
        hud_kit::set_incursion(None);
    }

    fn redirect(&mut self, m: &dyn GuestMemory, target: Zone, tick: u64) -> Result<(), RpcError> {
        if self.stopped || self.complete() {
            return Err(invalid("encounter is over"));
        }
        self.pilot
            .as_mut()
            .ok_or_else(|| invalid("traversal has no patrol to redirect"))?
            .warn(m, self.plan.target, target, tick)
    }

    fn tick(&mut self, m: &mut dyn GuestMemory, calls: &Shared, tick: u64) -> Result<(), String> {
        if self.plan.traversal && !phantom::global().is_empty() {
            return Err("traversal requires a host without Clankers".into());
        }
        let native_started = if let Some(n) = &mut self.native {
            let was_active = n.activated;
            n.advance(m, calls, tick)?;
            if self.stopped || !n.activated {
                return Ok(());
            }
            !was_active
        } else {
            false
        };
        let local = body(m, None);
        let defenders = self.native.as_ref().map(native::Native::defenders);
        let player = local.map(|b| (b.unit, b.at));
        let flag = match &self.native {
            Some(n) if !self.complete() && self.plan.sequence == Sequence::Relay => n.flag(m)?,
            _ => None,
        };
        #[cfg(feature = "rules")]
        let action = local.filter(|&b| {
            matches!(self.plan.activity, Some(activity::Activity::Controls | activity::Activity::Relic))
                && activity::action_held(m, b)
        }).map(|b| (b.unit, tick));
        let award = || {
            local.expect("only a living player can finish").body
                .set_shield(m, state::SHIELD_MAX as f32)
                .map_err(|_| "could not grant overshield".to_owned())
        };
        let carrying = !self.objective.secured.is_empty() && !self.complete();
        let secured = match (&self.native, &defenders, self.plan.activity, flag) {
            _ if self.complete() => Ok(None),
            (Some(n), _, _, Some((carrier, at))) => {
                let yard = self.challenge.show_flag(&self.plan, n.home(), at, true);
                let ours = local.is_some_and(|b| Some(b.player as u8) == carrier);
                self.objective.advance_flag(player, ours, yard, award)
            }
            #[cfg(feature = "rules")]
            (Some(n), Some(alive), Some(activity::Activity::Relic), None) => {
                let at = self.plan.intel.expect("verified relic site");
                let yard = self.challenge.show_flag(&self.plan, n.home(), at, false);
                self.challenge.contested = alive.iter().any(|&p| within(p, at, CAPTURE_RADIUS));
                let ours = self.objective.relic_carrier(&self.plan, player, action.is_some(), self.challenge.contested);
                self.objective.advance_flag(player, ours, yard, award)
            }
            #[cfg(feature = "rules")]
            (Some(n), Some(alive), Some(task), _) => {
                if self.challenge.sample(task, &self.plan, n, local.map(|b| b.at), alive, action) {
                    self.objective.finish(Zone::Deck, award)
                } else {
                    Ok(None)
                }
            }
            (_, _, Some(_), _) => Err("activity missing its verified native roster".into()),
            (_, Some(alive), _, _) => self.objective.advance_native(&self.plan, player, alive, award),
            _ => self.objective.advance(&self.plan, player, award),
        }?;
        let complete = self.complete();
        if self.plan.activity == Some(activity::Activity::Relic)
            && let Some(n) = self.native.as_mut()
            && self.challenge.relic(&self.objective.secured, self.plan.yard)
        {
            n.pursue();
        }
        if complete && secured.is_some() {
            self.challenge.clear();
            if let Some(n) = self.native.as_mut() {
                n.completed();
                if flag.is_some() {
                    n.finish_flag(calls)?;
                }
            }
        }
        if let Some(alive) = &defenders {
            self.advise(tick, native_started, alive.is_empty(), carrying, secured.is_some());
        }
        #[cfg(feature = "gpu")]
        if self.native.is_some() || self.pilot.is_some() {
            self.music.update(m, local.map(|b| b.at),
                defenders.as_deref().unwrap_or(&[self.plan.point(self.plan.target)]),
                !self.objective.secured.is_empty() && defenders.as_ref().is_none_or(Vec::is_empty),
                complete, local.and_then(|b| Some((b.unit, b.body.shield(m).ok()? + b.body.health(m).ok()?))));
        }
        if let Some(zone) = secured {
            if let (Some(n), true, Some(body)) = (&self.native, complete, local) {
                let delta = self.merit.finish(self.plan.index, self.plan.sequence,
                    n.assigned(), n.marine_alive());
                #[cfg(feature = "rules")]
                crate::rules::feature::bank_merit(body.player as u8, delta);
                let title = if self.plan.activity == Some(activity::Activity::Controls) {
                    "Controls activated"
                } else if self.plan.activity == Some(activity::Activity::Protect) {
                    "Marine protected"
                } else if self.plan.activity == Some(activity::Activity::Relic) {
                    "Relic extracted"
                } else if self.plan.optional_challenge() {
                    "Challenge complete"
                } else if self.plan.index == 4 {
                    "Incursion complete"
                } else {
                    "Site secured"
                };
                hud_kit::notify(
                    0,
                    &format!("{title} +{delta}  Total {} Merit", self.merit.total),
                );
            } else if self.plan.activity == Some(activity::Activity::Relic) {
                hud_kit::notify(0, "Relic recovered. Extract at the yard.");
            } else if flag.is_some() {
                hud_kit::notify(0, "Flag taken. Return it to the yard.");
            } else if self.plan.optional_challenge() {
                hud_kit::notify(0, "Intel recovered. Deliver it for Merit.");
            } else if defenders.as_ref().is_some_and(|alive| !alive.is_empty()) {
                hud_kit::notify(0, "Intel recovered. Clear the defenders to deliver.");
            } else {
                hud_kit::notify(0, self.objective.notification(defenders.is_some(), zone));
            }
        } else if let Some(cue) = self.challenge_cue(native_started, flag.is_some()) {
            hud_kit::notify(0, cue);
        }
        #[cfg(feature = "rules")]
        {
            use crate::cheats::{HUD_GLOBALS, HUD_SHOWN};
            let hidden = m.u32(HUD_GLOBALS).ok()
                .filter(|&ptr| ptr != 0)
                .and_then(|ptr| m.u8(ptr.checked_add(HUD_SHOWN)?).ok()) == Some(0);
            let pos = local.map(|b| b.at);
            hud_kit::set_incursion((!hidden).then(|| match &defenders {
                Some(alive) => {
                    let detour = self.native.as_mut().zip(local).filter(|_| {
                        self.plan.optional_challenge() && !carrying
                            && !flag.is_some_and(|(holder, _)| holder.is_some())
                    });
                    let mainland = || {
                        let challenge = if complete { None } else {
                            self.challenge.guidance(&self.plan, pos, !self.objective.secured.is_empty())
                        };
                        challenge.unwrap_or_else(|| self.objective.native_guidance(&self.plan, pos, alive))
                    };
                    let mut cue = match detour {
                        Some((n, p)) => n.detour_guidance(m, p, tick, mainland),
                        None => mainland(),
                    };
                    cue.merit = Some(self.merit.total);
                    cue
                }
                None => self.objective.guidance(&self.plan, pos),
            }));
        }

        if let Some(pilot) = &mut self.pilot {
            // A capture on the release tick wins. Already deployed defenders
            // retain their last order until the host hands off this place.
            if complete {
                pilot.pending = None;
                if pilot.defenders.is_empty() {
                    return Ok(());
                }
            }
            if pilot.cleared() {
                return Ok(());
            }
            if let Err(error) = pilot.advance(&mut self.plan, self.team, m, calls, local, tick) {
                pilot.withdraw();
                pilot.arrival_error = Some(error);
                hud_kit::notify(0, "Patrol withdrawn.");
            }
        }
        Ok(())
    }

    fn view(&self) -> Value {
        let pilot = self.pilot.as_ref();
        let defenders = pilot.map_or(&[][..], |p| p.defenders.as_slice());
        let alive = defenders.iter().filter(|d| d.live.is_some()).count();
        let arrival_error = pilot.and_then(|p| p.arrival_error.as_ref());
        let phase = if self.error.is_some() {
            "failed"
        } else if self.stopped {
            "stopped"
        } else if self.plan.traversal {
            "traversal"
        } else if defenders.is_empty() && !self.complete() && arrival_error.is_none() {
            "cue"
        } else if defenders.iter().any(|d| !d.retired && d.live.is_none()) {
            "arriving"
        } else if alive == 0 {
            "cleared"
        } else {
            "active"
        };
        let reward = if self.plan.optional_challenge() {
            "overshield"
        } else {
            "exit"
        };
        let mut status = json!({
            "epoch":self.plan.epoch, "index":self.plan.index, "phase":phase,
            "mode":if self.plan.traversal { "traversal" } else { "opposing_bot_pilot" },
            "traversal":self.plan.traversal, "error":self.error.as_ref().or(arrival_error),
            "target":self.plan.target, "pending_target":pilot.and_then(|p| p.pending.as_ref()).map(|r| r.target),
            "objective":self.objective.current, "sequence":self.plan.sequence, "secured":self.objective.secured,
            "objective_complete":self.complete(), "progress":self.objective.held as f32/HOLD as f32,
            "reward":self.complete().then_some(reward), "overshield_awarded":self.complete(),
            "alive":alive, "enemies":defenders.iter().map(Defender::view).collect::<Vec<_>>()
        });
        if let Some(n) = &self.native {
            let native = n.view();
            if self.plan.activity.is_some() || self.challenge.flag {
                status["activity"] = if self.challenge.flag && self.plan.activity.is_none() {
                    json!("flag")
                } else {
                    json!(self.plan.activity)
                };
                status["challenge"] = json!(self.challenge);
                if !self.complete() && self.challenge.goal > 0 {
                    status["progress"] = json!(self.challenge.progress as f32 / self.challenge.goal as f32);
                }
            }
            status["mode"] = json!("native");
            status["adviser"] = json!(self.advice);
            status["merit"] = json!({"total": self.merit.total, "last": self.merit.last,
                "marine_streak": self.merit.streak});
            status["traversal"] = json!(false);
            status["phase"] = native["phase"].clone();
            status["error"] = native["error"].clone();
            status["alive"] = native["alive"].clone();
            status["native"] = native;
        }
        status
    }
}

fn authority(m: &dyn GuestMemory) -> Result<i8, RpcError> {
    if editor_bots::requested().is_none() {
        let team = editor_bots::local_incursion_team(m)
            .ok_or_else(|| unavailable("no owned solo Incursion round on this console"))?;
        return Ok(if team == 0 { 1 } else { 0 });
    }
    if !editor_bots::requested().is_some_and(|r| r.count == 0) || agent_glue::remote_live_game(m) {
        return Err(unavailable(
            "start a private Incursion host with h2 play --level incursion",
        ));
    }
    let view = agent_glue::session_view(m).settle();
    let s = session::host_session(m).map_err(|_| unavailable("no running Incursion host"))?;
    if !view.writes || !solo(m, &view) || !session::team_game(m, s).unwrap_or(false) {
        return Err(unavailable(
            "Incursion needs a solo team game on this console",
        ));
    }
    let team = session::host_team(m)
        .ok()
        .flatten()
        .filter(|t| *t < 8)
        .ok_or_else(|| unavailable("no local team"))?;
    Ok(if team == 0 { 1 } else { 0 })
}

fn apply(
    current: &mut Option<Encounter>,
    req: Request,
    calls: &Shared,
    ctx: &mut GameCtx<'_>,
) -> Result<Value, RpcError> {
    let (epoch, index) = match &req {
        Request::Start(p) => (p.epoch, p.index),
        Request::Status { epoch, index }
        | Request::Stop { epoch, index, .. }
        | Request::Redirect { epoch, index, .. } => (*epoch, *index),
    };
    if ctx.edit_epoch() != epoch || !is_incursion(ctx.at.map.as_deref()) {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "the Incursion map or epoch changed",
        ));
    }
    if let Request::Status { .. } = req {
        let mut status = current
            .as_ref()
            .filter(|e| e.plan.epoch == epoch && e.plan.index == index)
            .map(Encounter::view)
            .unwrap_or_else(|| {
                json!({
                    "epoch":epoch, "index":index, "phase":"inactive", "alive":0,
                    "objective_complete":false, "secured":[], "pending_target":null
                })
            });
        let ready = ctx.read_guest(authority)?;
        status["ready"] = json!(ready.is_ok());
        status["traversal_ready"] = json!(ready.is_ok() && phantom::global().is_empty());
        status["refusal"] = json!(ready.err().map(|e| e.message));
        let native = ctx.read_guest(native::ready)?;
        status["native_ready"] = json!(native.is_ok());
        status["native_refusal"] = json!(native.err());
        return Ok(status);
    }
    if ctx.at.boundary != Boundary::Tick || ctx.at.phase != Phase::Gameplay {
        return Err(unavailable("requires a gameplay tick"));
    }
    let team = ctx.read_guest(authority)??;
    let tick = ctx.at.ticks;
    match req {
        Request::Start(plan) => {
            plan.check()?;
            if editor_bots::requested().is_none() && plan.native.is_none() {
                return Err(unavailable("local Incursion requires native squads"));
            }
            if index > 4
                && !current.as_ref().is_some_and(|e| {
                    e.native.as_ref().is_some_and(|n| {
                        plan.can_return_after(&e.plan, e.stop_requested, &n.retirement)
                    })
                })
            {
                return Err(invalid(
                    "return requires the next encounter after stopping and retiring a different site",
                ));
            }
            if let Some(e) = current.as_ref().filter(|e| e.plan.epoch == epoch)
                && (index <= e.plan.index
                    || (!e.complete() && !e.stopped)
                    || e.native.as_ref().is_some_and(|n| !n.retired()))
            {
                return Err(invalid("encounter already started or stale index"));
            }
            if plan.traversal && !phantom::global().is_empty() {
                return Err(unavailable("traversal requires a host without Clankers"));
            }
            plan.validate_routes()?;
            let native = plan
                .native
                .map(|intent| native::Native::start(ctx, &plan, intent, calls))
                .transpose()?;
            if let Some(e) = current.as_mut() {
                e.stop()
            }
            if let Some(cue) = plan.start_cue() {
                hud_kit::notify(0, cue);
            }
            let mut next = Encounter::new(plan, tick, team);
            if native.is_some()
                && let Some(prev) = current.as_ref()
                && prev.plan.epoch == epoch
                && prev.native.is_some()
            {
                next.merit = if index > 4 {
                    prev.merit.revisit()
                } else {
                    prev.merit
                };
            }
            next.native = native;
            *current = Some(next);
        }
        Request::Stop { .. } | Request::Redirect { .. } => {
            let e = current
                .as_mut()
                .filter(|e| e.plan.epoch == epoch && e.plan.index == index)
                .ok_or_else(|| invalid("no matching encounter"))?;
            if let Request::Redirect { target, .. } = req {
                ctx.read_guest(|m| e.redirect(m, target, tick))??;
            } else if let Request::Stop { commit, .. } = req {
                if !e.matches_receipt(epoch, index, commit) {
                    return Err(invalid("wrong Incursion encounter commit"));
                }
                if let Some(n) = &mut e.native {
                    ctx.read_guest(|m| n.retry_cleanup(m))?
                        .map_err(unavailable)?;
                }
                e.stop_requested = true;
                e.stop()
            }
        }
        Request::Status { .. } => unreachable!(),
    }
    Ok(current.as_ref().unwrap().view())
}

pub(super) fn install(agent: &Agent, calls: Shared) {
    #[cfg(feature = "rules")]
    native::arrival::install(agent, calls.clone());
    #[cfg(feature = "rules")]
    native::extraction::install(agent, calls.clone());
    #[cfg(feature = "gpu")]
    headlights::install(agent);
    let ford = ford::install(agent, calls.clone());
    let slot = Arc::new(Mutex::new(None::<Encounter>));
    let status = Arc::clone(&slot);
    let status_calls = calls.clone();
    agent.add_game_method("incursion.status", Access::Read, move |p, ctx| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Query {
            epoch: u64,
            index: u32,
        }
        let Query { epoch, index } =
            serde_json::from_value(p).map_err(|e| invalid(format!("incursion.status: {e}")))?;
        if ford::matches(&ctx.at) {
            return ford.lock().unwrap_or_else(|e| e.into_inner()).status(epoch, index);
        }
        apply(
            &mut status.lock().unwrap_or_else(|e| e.into_inner()),
            Request::Status { epoch, index },
            &status_calls,
            ctx,
        )
    });
    let request = Arc::clone(&slot);
    let jobs = calls.clone();
    agent.refuse_while_loading(METHOD);
    agent.add_game_method(METHOD, Access::Act, move |params, ctx| {
        let req = serde_json::from_value(params).map_err(|e| invalid(format!("{METHOD}: {e}")))?;
        let stop = matches!(&req, Request::Stop { .. });
        let changing = match &req {
            Request::Start(p) => Some(p.index),
            Request::Stop { index, .. } => Some(*index),
            _ => None,
        };
        let reply = apply(
            &mut request.lock().unwrap_or_else(|e| e.into_inner()),
            req,
            &jobs,
            ctx,
        )?;
        // Native starts and stops acknowledge a checked actor roster, including
        // removal. The ticker owns the job even if the caller disconnects.
        if let Some(index) = changing
            && let Some(commit) = reply["native"]["commit"].as_u64()
        {
            let state = request.clone();
            let epoch = ctx.edit_epoch();
            ctx.defer(
                90,
                Box::new(move |ctx| {
                    let current = state.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(e) = current.as_ref().filter(|e| {
                        ctx.edit_epoch() == epoch
                            && e.matches_receipt(epoch, index, Some(commit))
                    }) else {
                        return Some(Err(unavailable("native encounter superseded")));
                    };
                    let n = e.native.as_ref()?;
                    let error = if stop {
                        n.retirement.error()
                    } else {
                        n.failure.as_ref()
                    };
                    if let Some(why) = error {
                        return Some(Err(unavailable(why.clone())));
                    }
                    if stop && n.retired() || !stop && n.activated && !e.stopped {
                        return Some(Ok(e.view()));
                    }
                    if !stop && e.stopped {
                        return Some(Err(unavailable("native start cancelled")));
                    }
                    None
                }),
            );
        }
        Ok(reply)
    });
    agent.add_ticker(METHOD, move |ctx| {
        let mut current = slot.lock().unwrap_or_else(|e| e.into_inner());
        let Some(e) = current.as_mut() else { return };
        if e.plan.epoch != ctx.edit_epoch() || !is_incursion(ctx.at.map.as_deref()) {
            e.stop();
            *current = None;
            return;
        }
        if e.stopped
            && e.native
                .as_ref()
                .is_none_or(|n| !matches!(n.retirement, native::Retirement::Open))
        {
            return;
        }
        let tick = ctx.at.ticks;
        let result = ctx.with_guest(|m| {
            if e.stopped {
                if let Some(n) = &mut e.native {
                    n.advance(m, &calls, tick).map_err(unavailable)?;
                }
                return Ok(());
            }
            if authority(m)? != e.team {
                return Err(unavailable("the host team changed"));
            }
            e.tick(m, &calls, tick).map_err(unavailable)
        });
        if let Err(err) = result {
            if let Some(n) = &mut e.native {
                if e.stopped {
                    n.retirement = native::Retirement::Failed(err.message);
                    hud_kit::notify(0, "Native cleanup failed. Check Incursion status.");
                    return;
                }
                n.failure = Some(err.message.clone());
            }
            e.stop();
            e.error = Some(err.message);
            let notice = if e.native.is_some() {
                "Native encounter failed. Check Incursion status."
            } else if e.plan.traversal {
                "Traversal cancelled. Reload Incursion."
            } else {
                "Encounter cancelled. Route released."
            };
            hud_kit::notify(0, notice);
        }
    });
}

#[test]
fn dispatch_continuation_moves_only_the_patrol_post() {
    let Request::Start(mut plan) = serde_json::from_value(json!({
        "action":"start","epoch":1,"index":1,"target":"deck","objective":"deck",
        "yard":[320,0,4],"deck":[340,23,7.5],"exit":[480,0,4],
        "squad_size":1,"arrivals":[[312,-8,4]],"to_deck":[[320,0,4],[340,23,7.5]]
    }))
    .unwrap() else {
        unreachable!()
    };
    assert_eq!(plan.patrol_post().0, plan.deck);
    let window = [337., 17., 7.5];
    plan.to_deck.push(window);
    assert_eq!(plan.patrol_post().0, window);
    assert_eq!(plan.point(plan.objective), plan.deck);
    plan.target = Zone::Yard;
    assert_eq!(plan.patrol_post().0, plan.yard);
    assert_eq!(
        plan.approach(window),
        VecDeque::from([window, plan.deck, plan.yard])
    );
}

#[cfg(test)]
mod tests;
