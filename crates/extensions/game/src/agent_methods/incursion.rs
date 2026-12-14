//! The private Incursion host owns the fight and the objective. Studio
//! supplies destinations but never reports player progress, bot positions,
//! kills or success. The encounter advances even with no connected client.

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

const METHOD: &str = "incursion.encounter";
const CUE: u64 = 90;
const ARRIVAL_TIMEOUT: u64 = 450;
const HOLD: u32 = 60;
type Point = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Zone {
    Yard,
    Deck,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    epoch: u64,
    index: u32,
    yard: Point,
    deck: Point,
    exit: Point,
    arrivals: Vec<Point>,
    #[serde(default)]
    to_deck: Vec<Point>,
    squad_size: u8,
    target: Zone,
    objective: Zone,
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
    },
}

fn invalid(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, msg)
}
fn unavailable(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, msg)
}
fn within(a: Point, b: Point, r: f32) -> bool {
    (a[2] - b[2]).abs() <= 1.5 && (a[0] - b[0]).hypot(a[1] - b[1]) <= r
}

fn distance2(a: Point, b: Point) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum()
}

impl Plan {
    fn point(&self, zone: Zone) -> Point {
        match zone {
            Zone::Yard => self.yard,
            Zone::Deck => self.deck,
        }
    }

    fn check(&self) -> Result<(), RpcError> {
        if !(1..=4).contains(&self.squad_size)
            || !(usize::from(self.squad_size)..=4).contains(&self.arrivals.len())
        {
            return Err(invalid(
                "squad_size must be 1..4 with one arrival per defender, at most four",
            ));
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
                || !(-224.0..=224.0).contains(&y)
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
        for &p in self.arrivals.iter().take(self.squad_size.into()) {
            route(p, self.yard).map_err(unavailable)?;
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

    fn tick(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        team: i8,
        plan: &Plan,
        player: Option<Point>,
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
        let to = plan.point(plan.target);
        self.reached |= within(b.at, to, 2.5);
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
            Order::Hold(to, 2.5)
        } else {
            Order::GoUntilCleared(next)
        };
        if self.order != Some((order, engage))
            && phantom::global().direct(self.handle, order, engage)
        {
            self.order = Some((order, engage));
        }
        Ok(())
    }

    fn view(&self) -> Value {
        json!({"handle":self.handle.0,"name":self.name,"alive":self.live.is_some(),
            "player":self.live.map(|b|b.player & 0xffff), "unit":self.live.map(|b|format!("{:08x}",b.unit)),
            "team":self.live.map(|b|b.team),"position":self.live.map(|b|b.at),
            "arrived":self.reached, "retired":self.retired, "waypoint":self.path.front(),
            "engage":self.order.is_some_and(|(_,engage)|engage) && !self.retired})
    }
}

struct Encounter {
    plan: Plan,
    start: u64,
    defenders: Vec<Defender>,
    team: i8,
    held: u32,
    stopped: bool,
    error: Option<String>,
    arrival_error: Option<String>,
}

impl Encounter {
    fn new(plan: Plan, start: u64, team: i8) -> Self {
        Self {
            plan,
            start,
            team,
            defenders: Vec::new(),
            held: 0,
            stopped: false,
            error: None,
            arrival_error: None,
        }
    }

    fn complete(&self) -> bool {
        self.held == HOLD
    }

    fn stop(&mut self) {
        for d in &mut self.defenders {
            d.retire()
        }
        self.stopped = true;
        #[cfg(feature = "rules")]
        crate::objective_hud::clear();
    }

    fn redirect(&mut self, target: Zone, tick: u64) {
        if self.plan.target == target {
            return;
        }
        self.plan.target = target;
        for d in &mut self.defenders {
            d.order = None;
            d.reached = false;
            d.advanced = tick;
            d.best = f32::INFINITY;
            if let Some(b) = d.live {
                d.path = self.plan.approach(b.at)
            }
        }
        hud_kit::notify(
            0,
            match target {
                Zone::Yard => "Patrol moving to the yard",
                Zone::Deck => "Patrol moving to the upper deck",
            },
        );
    }

    fn seat(&mut self) -> Result<(), String> {
        for &arrival in self.plan.arrivals.iter().take(self.plan.squad_size.into()) {
            let mut seats = editor_bots::global().add(
                1,
                editor_bots::Difficulty::Normal,
                Some(self.team as u8),
            )?;
            let seat = seats.pop().ok_or("no defender seated")?;
            let handle = PhantomHandle(seat.handle);
            self.defenders.push(Defender {
                handle,
                name: seat.name,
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
            });
            // Hold neutral input until the guest confirms the landing.
            if !phantom::global().hold_pad(handle, Some(Default::default())) {
                return Err("defender unavailable for arrival".into());
            }
        }
        Ok(())
    }

    fn progress(&mut self, pos: Option<Point>) -> bool {
        if self.complete() {
            return false;
        }
        let goal = self.plan.point(self.plan.objective);
        self.held = if pos.is_some_and(|p| within(p, goal, 3.0)) {
            self.held + 1
        } else {
            0
        };
        self.complete()
    }

    fn tick(&mut self, m: &mut dyn GuestMemory, calls: &Shared, tick: u64) -> Result<(), String> {
        let local = body(m, None);
        let pos = local.map(|b| b.at);
        if self.progress(pos) {
            let player = local.expect("only a living player can finish");
            if player.body.set_shield(m, state::SHIELD_MAX as f32).is_err() {
                self.held = HOLD - 1;
                return Err("could not grant overshield".into());
            }
            hud_kit::notify(0, "Control secured. Overshield online.");
        }
        #[cfg(feature = "rules")]
        {
            let (text, at) = if self.complete() {
                ("Proceed to the exit", self.plan.exit)
            } else {
                match self.plan.objective {
                    Zone::Yard => ("Hold the yard control", self.plan.yard),
                    Zone::Deck => ("Hold the upper deck control", self.plan.deck),
                }
            };
            let metres = pos.map(|p| (distance2(p, at).sqrt() * 3.048).round() as u16);
            crate::objective_hud::incursion(
                text,
                at,
                metres,
                (!self.complete()).then_some((self.held as i32, HOLD as i32)),
            );
        }
        if self.arrival_error.is_none()
            && let Err(error) = self.advance_defenders(m, calls, pos, tick)
        {
            for d in &mut self.defenders {
                d.retire()
            }
            self.arrival_error = Some(error);
            hud_kit::notify(0, "Patrol withdrawn. Secure the control.");
        }
        Ok(())
    }

    fn advance_defenders(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        player: Option<Point>,
        tick: u64,
    ) -> Result<(), String> {
        let elapsed = tick.saturating_sub(self.start);
        if elapsed >= CUE && self.defenders.is_empty() && !self.complete() {
            if player.is_some_and(|p| {
                self.plan
                    .arrivals
                    .iter()
                    .take(self.plan.squad_size.into())
                    .any(|&at| within(p, at, 3.0))
            }) {
                return Err("a landing is occupied by the player".into());
            }
            self.seat()?;
        }
        for d in &mut self.defenders {
            d.tick(m, calls, self.team, &self.plan, player, tick)?;
            if !d.retired && d.live.is_none() && elapsed > CUE + ARRIVAL_TIMEOUT {
                return Err(format!("{} never arrived", d.name));
            }
        }
        Ok(())
    }

    fn view(&self) -> Value {
        let alive = self.defenders.iter().filter(|d| d.live.is_some()).count();
        let phase = if self.error.is_some() {
            "failed"
        } else if self.stopped {
            "stopped"
        } else if self.defenders.is_empty() && !self.complete() && self.arrival_error.is_none() {
            "cue"
        } else if self
            .defenders
            .iter()
            .any(|d| !d.retired && d.live.is_none())
        {
            "arriving"
        } else if alive == 0 {
            "cleared"
        } else {
            "active"
        };
        json!({"epoch":self.plan.epoch,"index":self.plan.index,"phase":phase,
            "error":self.error.as_ref().or(self.arrival_error.as_ref()),"target":self.plan.target,"objective":self.plan.objective,
            "objective_complete":self.complete(),"progress":self.held as f32/HOLD as f32,
            "reward":self.complete().then_some("exit"),"overshield_awarded":self.complete(),
            "alive":alive,"enemies":self.defenders.iter().map(Defender::view).collect::<Vec<_>>()})
    }
}

fn authority(m: &dyn GuestMemory) -> Result<i8, RpcError> {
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
    ctx: &mut GameCtx<'_>,
) -> Result<Value, RpcError> {
    let (epoch, index) = match &req {
        Request::Start(p) => (p.epoch, p.index),
        Request::Status { epoch, index }
        | Request::Stop { epoch, index }
        | Request::Redirect { epoch, index, .. } => (*epoch, *index),
    };
    if ctx.edit_epoch() != epoch || !is_incursion(ctx.at.map.as_deref()) {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "the Incursion map or epoch changed",
        ));
    }
    if let Request::Status { .. } = req {
        let mut status=current
            .as_ref()
            .filter(|e| e.plan.epoch == epoch && e.plan.index == index)
            .map(Encounter::view)
            .unwrap_or_else(
                || json!({"epoch":epoch,"index":index,"phase":"inactive","alive":0,"objective_complete":false}),
            );
        let ready = ctx.read_guest(authority)?;
        status["ready"] = json!(ready.is_ok());
        status["refusal"] = json!(ready.err().map(|e| e.message));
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
            if let Some(e) = current.as_ref().filter(|e| e.plan.epoch == epoch)
                && (index <= e.plan.index || (!e.complete() && !e.stopped))
            {
                return Err(invalid("encounter already started or stale index"));
            }
            plan.validate_routes()?;
            if let Some(e) = current.as_mut() {
                e.stop()
            }
            hud_kit::notify(
                0,
                match plan.target {
                    Zone::Yard => "Patrol inbound to the yard",
                    Zone::Deck => "Patrol inbound to the upper deck",
                },
            );
            *current = Some(Encounter::new(plan, tick, team));
        }
        Request::Stop { .. } | Request::Redirect { .. } => {
            let e = current
                .as_mut()
                .filter(|e| e.plan.epoch == epoch && e.plan.index == index)
                .ok_or_else(|| invalid("no matching encounter"))?;
            if let Request::Redirect { target, .. } = req {
                if e.stopped || e.complete() {
                    return Err(invalid("encounter is over"));
                }
                e.redirect(target, tick);
            } else {
                e.stop()
            }
        }
        Request::Status { .. } => unreachable!(),
    }
    Ok(current.as_ref().unwrap().view())
}

pub(super) fn install(agent: &Agent, calls: Shared) {
    let slot = Arc::new(Mutex::new(None::<Encounter>));
    let status = Arc::clone(&slot);
    agent.add_game_method("incursion.status", Access::Read, move |p, ctx| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Query {
            epoch: u64,
            index: u32,
        }
        let Query { epoch, index } =
            serde_json::from_value(p).map_err(|e| invalid(format!("incursion.status: {e}")))?;
        apply(
            &mut status.lock().unwrap_or_else(|e| e.into_inner()),
            Request::Status { epoch, index },
            ctx,
        )
    });
    let request = Arc::clone(&slot);
    agent.refuse_while_loading(METHOD);
    agent.add_game_method(METHOD, Access::Act, move |params, ctx| {
        let req = serde_json::from_value(params).map_err(|e| invalid(format!("{METHOD}: {e}")))?;
        apply(
            &mut request.lock().unwrap_or_else(|e| e.into_inner()),
            req,
            ctx,
        )
    });
    agent.add_ticker(METHOD, move |ctx| {
        let mut current = slot.lock().unwrap_or_else(|e| e.into_inner());
        let Some(e) = current.as_mut() else { return };
        if e.plan.epoch != ctx.edit_epoch() || !is_incursion(ctx.at.map.as_deref()) {
            e.stop();
            *current = None;
            return;
        }
        if e.stopped {
            return;
        }
        let tick = ctx.at.ticks;
        let result = ctx.with_guest(|m| {
            if authority(m)? != e.team {
                return Err(unavailable("the host team changed"));
            }
            e.tick(m, &calls, tick).map_err(unavailable)
        });
        if let Err(err) = result {
            e.stop();
            e.error = Some(err.message);
            hud_kit::notify(0, "Patrol cancelled. Route released.");
        }
    });
}

#[cfg(test)]
mod tests;
