//! The rules of each deployable kind (docs/games/h3/equipment.md): what a
//! use deploys, and what a deployed item asks of the world each tick. Pure:
//! the numbers come from [`Params`], the world from the [`Near`] things the
//! host read, the answer is [`Action`]s.
//!
//! Where the tag has a number it is the tag's (duration, charges, a mine's
//! times and trigger speed, the flash and noise radii, the bubble's recharge
//! scales, the cover's spawn numbers). Where Halo 3 keeps the number in a
//! phantom volume or a damage effect the converter does not read, the rule
//! takes the constant below, marked D in the doc: this port's, chosen from
//! how the item plays and not read from the executable.

use sim_objects::equipment_steps::{Action, Body, Deploy, Item, Near, Refused, Surface, Use, Vec3};

use super::params::{Kind, NO_OBJECT, Params};
use super::state::{ItemState, NO_TRIGGER};

/// The simulation's ticks a second.
pub const TICKS_PER_SECOND: f32 = 30.0;

/// Seconds a kind lasts when the tag names no duration; 0 is until it is
/// destroyed (a mine) or until it has played out (a flare).
pub const DEFAULT_SECONDS: [(Kind, f32); 9] = [
    (Kind::BubbleShield, 15.0),
    (Kind::PowerDrain, 10.0),
    (Kind::Regenerator, 10.0),
    (Kind::TripMine, 0.0),
    (Kind::GravLift, 15.0),
    (Kind::Flare, 0.0),
    (Kind::Jammer, 15.0),
    (Kind::InstantCover, 20.0),
    (Kind::CustomPowerup, 0.0),
];

/// The reach of a kind when the tag names none, world units (a world unit is
/// ten feet).
pub const BUBBLE_RADIUS: f32 = 0.9;
pub const DRAIN_RADIUS: f32 = 1.5;
pub const REGENERATOR_RADIUS: f32 = 1.5;
pub const MINE_RADIUS: f32 = 0.4;
pub const LIFT_RADIUS: f32 = 0.5;
/// The column a grav lift pushes in, along its up.
pub const LIFT_HEIGHT: f32 = 2.5;
pub const FLARE_RADIUS: f32 = 5.0;
pub const JAMMER_RADIUS: f32 = 4.0;

/// A regenerator restores this fraction of the shield and body a second.
pub const REGEN_SHIELD_PER_SECOND: f32 = 1.0;
pub const REGEN_HEALTH_PER_SECOND: f32 = 0.2;
/// A power drain takes this fraction of an enemy's shield a second.
pub const DRAIN_PER_SECOND: f32 = 0.5;
/// A grav lift's acceleration along its up, world units a second a second,
/// and the speed along it the lift does not push past.
pub const LIFT_ACCELERATION: f32 = 12.0;
pub const LIFT_SPEED: f32 = 4.0;
/// A flare flashes this long after it lands, then the whiteness lasts
/// `FLARE_BLIND_SECONDS` at full strength; a unit sees it when its aim is
/// within `FLARE_FACING` (the cosine) of the flare.
pub const FLARE_FUSE_SECONDS: f32 = 1.0;
pub const FLARE_BLIND_SECONDS: f32 = 4.0;
pub const FLARE_FACING: f32 = -0.2;
/// How long a jammer's blank lasts on a unit it touched this tick; the jam
/// is renewed each tick the unit stays in the noise.
pub const JAM_TICKS: u32 = 15;
/// How far the host places an item in front of the unit when the tag names
/// no minimum deployment distance, and the reach of a mine's surface.
pub const PLACE_DISTANCE: f32 = 0.6;
/// A flare keeps its model this long after its flash when it has no duration.
pub const FLARE_AFTERGLOW_SECONDS: f32 = 3.0;

const UP: Vec3 = [0.0, 0.0, 1.0];

/// `seconds` as ticks, rounded up (a time of one tick or more waits at
/// least one tick).
pub fn ticks(seconds: f32) -> u32 {
    if seconds <= 0.0 { 0 } else { (seconds * TICKS_PER_SECOND).ceil() as u32 }
}

fn default_seconds(kind: Kind) -> f32 {
    DEFAULT_SECONDS.iter().find(|(k, _)| *k == kind).map_or(0.0, |(_, s)| *s)
}

fn pick(tag: f32, default: f32) -> f32 {
    if tag > 0.0 { tag } else { default }
}

/// The ticks a deployed item lasts: the tag's duration, else the kind's;
/// 0 for no limit.
pub fn lifetime(p: &Params) -> u32 {
    ticks(pick(p.duration, default_seconds(p.kind)))
}

/// The radius the item's effect reaches: the tag's, else the kind's.
pub fn radius(p: &Params) -> f32 {
    match p.kind {
        Kind::BubbleShield => pick(p.danger_radius, BUBBLE_RADIUS),
        Kind::PowerDrain => pick(p.danger_radius, DRAIN_RADIUS),
        Kind::Regenerator => pick(p.danger_radius, REGENERATOR_RADIUS),
        Kind::TripMine => pick(p.danger_radius, MINE_RADIUS),
        Kind::GravLift => pick(p.danger_radius, LIFT_RADIUS),
        Kind::Flare => pick(p.flash_radius, FLARE_RADIUS),
        Kind::Jammer => pick(p.noise_radius, JAMMER_RADIUS),
        Kind::InstantCover => pick(p.spawn_radius, 0.0),
        Kind::CustomPowerup => 0.0,
    }
}

/// The radius of the sphere the host reads the item's neighbours in: a grav
/// lift's column is read whole.
pub fn reach(p: &Params) -> f32 {
    match p.kind {
        Kind::GravLift => radius(p).hypot(LIFT_HEIGHT),
        _ => radius(p),
    }
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: Vec3, k: f32) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

/// What a use deploys: the item's place, up and lifetime, and the unit's
/// charges after it. A kind that sticks to a surface (the mine) needs the
/// aim to meet one; the rest land in front of the unit.
pub fn deploy(p: &Params, request: &Use) -> Result<Deploy, Refused> {
    if !p.kind.deployable() {
        return Err(Refused::NotDeployable);
    }
    if request.charges <= 0 {
        return Err(Refused::NoCharges);
    }
    let (position, up) = match (p.kind, request.surface) {
        (Kind::TripMine, Some(Surface { position, normal })) => (position, normal),
        (Kind::TripMine, None) => return Err(Refused::NoSurface),
        _ => {
            let away = pick(p.minimum_deployment_distance, PLACE_DISTANCE);
            (add(request.position, scale(request.forward, away)), UP)
        }
    };
    Ok(Deploy { position, up, lifetime: lifetime(p), charges: request.charges - 1 })
}

/// Whether the tag sets any of the shield recharge scales (a zero is unset).
fn recharge_set(p: &Params) -> bool {
    p.recharge.iter().any(|s| *s > 0.0)
}

fn near_enough(item: Vec3, n: &Near, radius: f32) -> bool {
    length(sub(n.position, item)) <= radius
}

/// One tick of a deployed item: its age and one-shots advance in `state`,
/// the answer is what the host applies. `near` is what the host read
/// within [`reach`] of the item.
pub fn tick(p: &Params, state: &mut ItemState, item: &Item, near: &[Near]) -> Vec<Action> {
    let mut out = Vec::new();
    // The item's own spawned object appears on its first tick and goes with it. The cover
    // spawns its own (a moving crate) from its rule.
    if state.age == 0 && p.kind.deployable() && p.kind != Kind::InstantCover && p.spawned_object != NO_OBJECT {
        out.push(Action::Attach { object: p.spawned_object });
    }
    out.extend(kind_tick(p, state, item, near));
    out
}

fn kind_tick(p: &Params, state: &mut ItemState, item: &Item, near: &[Near]) -> Vec<Action> {
    state.age = state.age.saturating_add(1);
    let dt = 1.0 / TICKS_PER_SECOND;
    let r = radius(p);
    let mut out = Vec::new();
    let end = lifetime(p);
    match p.kind {
        Kind::CustomPowerup => return out,
        Kind::TripMine => return mine(p, state, item, near, r),
        Kind::Flare => return flare(p, state, item, near, r),
        _ => {}
    }
    if end > 0 && state.age >= end {
        out.push(Action::Expire);
        return out;
    }
    match p.kind {
        Kind::BubbleShield => {
            for n in near.iter().filter(|n| near_enough(item.position, n, r)) {
                match n.body {
                    Body::Projectile if !n.allied => out.push(Action::Stop { projectile: n.handle, detonate: false }),
                    Body::Unit if n.allied && recharge_set(p) => out.push(Action::ScaleRecharge {
                        unit: n.handle,
                        delay: p.recharge[0],
                        rate: p.recharge[1],
                        ceiling: p.recharge[2],
                    }),
                    _ => {}
                }
            }
        }
        Kind::PowerDrain => {
            for n in near.iter().filter(|n| n.body == Body::Unit && !n.allied && n.shield > 0.0 && near_enough(item.position, n, r)) {
                out.push(Action::DrainShield { unit: n.handle, fraction: DRAIN_PER_SECOND * dt });
            }
        }
        Kind::Regenerator => {
            // The tag's recharge scales speed the shield's own recharge; with none the
            // regenerator restores the shield itself at this port's rate.
            let scaled = recharge_set(p);
            for n in near.iter().filter(|n| n.body == Body::Unit && n.allied && near_enough(item.position, n, r)) {
                let shield = if !scaled && n.shield < 1.0 { REGEN_SHIELD_PER_SECOND * dt } else { 0.0 };
                let health = if n.health < 1.0 { REGEN_HEALTH_PER_SECOND * dt } else { 0.0 };
                if scaled && n.shield < 1.0 {
                    out.push(Action::ScaleRecharge { unit: n.handle, delay: p.recharge[0], rate: p.recharge[1], ceiling: p.recharge[2] });
                }
                if shield > 0.0 || health > 0.0 {
                    out.push(Action::Heal { unit: n.handle, shield, health });
                }
            }
        }
        Kind::GravLift => {
            for n in near.iter().filter(|n| n.body == Body::Unit) {
                let from = sub(n.position, item.position);
                let along = dot(from, item.up);
                let across = length(sub(from, scale(item.up, along)));
                if across > r || !(0.0..=LIFT_HEIGHT).contains(&along) {
                    continue;
                }
                let room = LIFT_SPEED - dot(n.velocity, item.up);
                let gain = (LIFT_ACCELERATION * dt).min(room);
                if gain > 0.0 {
                    out.push(Action::Impulse { unit: n.handle, velocity: scale(item.up, gain) });
                }
            }
        }
        Kind::Jammer => {
            for n in near.iter().filter(|n| n.body == Body::Unit && !n.allied && near_enough(item.position, n, r)) {
                out.push(Action::Jam { unit: n.handle, ticks: JAM_TICKS });
            }
        }
        Kind::InstantCover => {
            if !state.fired {
                state.fired = true;
                out.push(Action::SpawnCover { object: p.spawned_object, radius: p.spawn_radius, velocity: p.spawn_velocity });
            }
        }
        Kind::TripMine | Kind::Flare | Kind::CustomPowerup => {}
    }
    out
}

/// A mine: armed after its arm time, tripped by an enemy unit in its radius
/// moving at least the trigger speed, blasting its trigger time later; a
/// mine with a self-destruct time blasts then regardless.
fn mine(p: &Params, state: &mut ItemState, item: &Item, near: &[Near], r: f32) -> Vec<Action> {
    let blast = || vec![Action::Detonate];
    let destruct = ticks(p.self_destruct_time);
    if destruct > 0 && state.age >= destruct {
        return blast();
    }
    if state.trigger != NO_TRIGGER {
        state.trigger -= 1;
        return if state.trigger <= 0 { blast() } else { Vec::new() };
    }
    if state.age < ticks(p.arm_time) {
        return Vec::new();
    }
    let tripped = near
        .iter()
        .any(|n| n.body == Body::Unit && !n.allied && near_enough(item.position, n, r) && length(n.velocity) >= p.trigger_velocity);
    if !tripped {
        return Vec::new();
    }
    let wait = ticks(p.trigger_time);
    if wait == 0 {
        return blast();
    }
    state.trigger = wait as i32;
    Vec::new()
}

/// A flare: flashes once its fuse is out, whitening each unit in the flash
/// radius whose aim has the flare in view by the nearness; it goes after its
/// duration (or an afterglow).
fn flare(p: &Params, state: &mut ItemState, item: &Item, near: &[Near], r: f32) -> Vec<Action> {
    let fuse = ticks(FLARE_FUSE_SECONDS);
    let mut out = Vec::new();
    if !state.fired && state.age >= fuse {
        state.fired = true;
        for n in near.iter().filter(|n| n.body == Body::Unit) {
            let to = sub(item.position, n.position);
            let d = length(to);
            if d > r {
                continue;
            }
            let facing = if d > 0.0 { dot(n.forward, scale(to, 1.0 / d)) } else { 1.0 };
            if facing < FLARE_FACING {
                continue;
            }
            let strength = (1.0 - d / r).clamp(0.0, 1.0);
            let blind = ticks(FLARE_BLIND_SECONDS * strength);
            if blind > 0 {
                out.push(Action::Blind { unit: n.handle, ticks: blind, strength });
            }
        }
    }
    let end = fuse + ticks(pick(p.duration, FLARE_AFTERGLOW_SECONDS));
    if state.fired && state.age >= end {
        out.push(Action::Expire);
    }
    out
}
