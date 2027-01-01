//! The host side of a registered movement step (docs/games/h3/bipeds.md,
//! "The engine host"): what a game's step reads of a biped and writes back,
//! and the move that carries the biped through the collision world.
//!
//! A step never sees guest memory ([`crate::steps`]): the engine fills its
//! [`Motion`] from the object, hands it the [`Contacts`] of the biped's pill
//! against the world, and after the step ran applies the new velocity as a
//! move. The tick is, for a biped that takes the registered step:
//!
//! | Order | Where | What |
//! |---|---|---|
//! | 1 | [`prepare`] | after the crouch request took up the crouch control: the biped's `bipd`, the pill built from it, the contacts at rest and support velocity if requested, the root motion and the world's gravity |
//! | 2 | [`motion`] | the [`Motion`] read from the body: velocity, forward, up, crouch, the control flags, the kept ground normal, the landing the last move left |
//! | 3 | the step | the game's maths on the motion and the contacts |
//! | 4 | [`finish`] | the new velocity, crouch and ground normal written back; the pill slid by one tick of the velocity; the position and the landing it left written |
//!
//! The move is a slide of a pill ([`sim_collision::pill`]) over two worlds:
//! the convex hulls the collision world holds ([`BipedHost::step_hulls`]),
//! swept exactly along their faces, and the level's structure and objects.
//! A host that can ([`BipedHost::step_sweeps`]) has each sphere swept
//! against them ([`sweep_sphere`], by conservative advancement on
//! [`BipedHost::step_surface_near`]), so an edge or a corner is met. A host
//! that cannot has rays only ([`BipedHost::step_ray`]): a ray from each
//! sphere's centre along the move, a ray down from the lower one for the
//! ground. A ray is not a sweep, so an edge or a corner the rays miss is
//! missed (a named loss, not a fall back to Halo 2's physics).
//!
//! Halo 2's character physics does not run for an object the step moved:
//! the post update asks [`take_stepped`] and leaves after its own steps
//! that do not move the object.

use std::sync::Arc;

use sim_collision::hulls::Hull;
use sim_collision::pill::{self, Hit, Pill};
use sim_tags::generated::Bipd;

use super::post::crouch_forced;
use super::{BipedHost, NONE, core, part, set_core, set_part, set_unit, unit};
use crate::kinds::biped::tail;
use crate::movement::{Kind, MovementModel};
use crate::player_traits::{PlayerInfo, PlayerTraits};
use crate::steps::{Contact, Contacts, Footing, GroundCarry, MeleeAction, Motion, MovementSteps, StepHost};
use crate::{BipedPart, ObjectCore, UnitPart};

/// The tick the step's numbers are per ([`Motion`]: 30 Hz).
pub const TICK: f32 = 1.0 / 30.0;

/// The most a fall lands on: a hit whose normal's part along the object's
/// up is at least this (cos 30°, the retail ground cone) is a floor the
/// move landed on; a steeper one is a wall.
pub const FLOOR: f32 = 0.866_025_4;

/// The control flags' crouch, while the stick or button is held (`e24f0`).
const CROUCH_CONTROL: u32 = 1 << 0;
/// The control flags' jump request (`e4680`).
const JUMP_REQUEST: u32 = 1 << 1;
/// `e0241` and `e055b` use control bit 3 to override the tag's idle turn threshold.
const PRECISE_FACING: u32 = 1 << 3;
/// The unit flags' crouch request (`dd7d0`).
const CROUCH_REQUEST: u32 = 1 << 23;

/// The captures that want each slide hit's source: [`Classifying`] holds one
/// for as long as it lives.
static CLASSIFYING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Held by a `probe.move` capture for its ticks: while any is alive the
/// step names the source of each surface a slide meets ([`Slide`]); with
/// none, it makes no ray call for it.
pub struct Classifying(());

impl Classifying {
    pub fn start() -> Self {
        CLASSIFYING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Classifying(())
    }
}

impl Drop for Classifying {
    fn drop(&mut self) {
        CLASSIFYING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn classifying() -> bool {
    CLASSIFYING.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// What a surface belongs to: the level's structure, or an object (its
/// handle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitSource {
    Structure,
    Object(u32),
}

/// A ray's nearest hit in the collision world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// Along the ray's delta, `0..=1`.
    pub fraction: f32,
    /// The surface's unit normal, facing the ray's start.
    pub normal: [f32; 3],
}

/// The speed, in world units a second, a full stick walks a biped when the
/// host reads no animation root motion. Close to a Halo 2 run; the animation's
/// own speed replaces it when a host reads one.
pub const WALK_SPEED: f32 = 3.0;

/// The length (world units a frame) under which a sampled root motion counts
/// as none.
const NO_ROOT_MOTION: f32 = 1e-6;

/// Whether a biped whose playing clip gives `root_motion` under the
/// stick `throttle` (forward, left) is held where it is by a step that
/// moves it by its root motion: the clip plays, carries none, and the
/// stick is held. [`run`] names it once, with the definition, only for a
/// step that moves this biped by its root motion
/// ([`crate::steps::MovementStep::moves_by_root_motion`]): Halo 1 moves
/// a player's biped by the globals' speeds, whatever its clip carries.
pub(crate) fn still_under_stick(root_motion: Option<[f32; 3]>, throttle: [f32; 3]) -> bool {
    root_motion.is_some_and(|m| length(m) <= NO_ROOT_MOTION) && (throttle[0] != 0.0 || throttle[1] != 0.0)
}

/// The note [`run`] logs once for a biped [`still_under_stick`].
const STILL_UNDER_STICK: &str = "its playing animation carries no root motion under a held stick, and its step moves it by its root motion, so it does not move (docs/games/h3/bipeds.md, \"The engine host\")";

/// The biped part's flag bit the unit's airborne state is (the animation
/// reads it; [`Motion::unit_airborne`]).
pub(super) const UNIT_AIRBORNE: u8 = 1 << 2;
/// The biped part's flag bit Halo 2 counts airborne ticks by. Halo 2's
/// ground mode clears it, which does not run for a biped a step moves.
const IN_THE_AIR: u8 = 1;

/// The phantom loop marks the biped at 1d2765 (def30, body +348 bit 7)
/// before applying its impulse to the rigid body at 1d30c0. Only an active
/// component can pass that motion back through bc5e0 (body +c0 bit 6).
pub(super) fn phantom_push(host: &impl BipedHost, object: u32) -> bool {
    part(host, object, BipedPart::FLAGS) & 0x80 != 0
        && core(host, object, ObjectCore::PHYSICS) != NONE
        && core(host, object, ObjectCore::PHYSICS_FLAGS) & 0x40 != 0
}

/// Discard the step's floor and history before the next tick can mistake
/// a purely vertical launch for depenetration (keep_velocity and undo_lift).
pub(super) fn accept_phantom(host: &mut impl BipedHost, object: u32) {
    forget_motion(object);
    set_part(host, object, BipedPart::CONTACT_NORMAL, [0; 3]);
    set_core(host, object, tail::SPEED, 0.0);
}

/// A controller replaced both pose and velocity. Discard only this biped's
/// step history so neither post-update nor the next step restores old motion.
pub fn forget_motion(object: u32) {
    mark_stepped(object, None);
    note_velocity(object, None);
    note_placed(object, None);
    forget_slide(object);
}

/// The manager's `+0x80`: the blend weight of the secondary channel against
/// the primary (0 the primary alone, 1 the secondary alone), the one the
/// manager's blend flags read (`update_blend_flags`).
const SECONDARY_WEIGHT: usize = 0x80;

/// `object`'s root motion for this tick, read from the animation Halo 2's
/// own update left playing: the primary and secondary channels of the
/// animation block that play ([`Channel::plays`]), each sampled by `1c6d00`
/// (the movement data at its current frame) and blended by the manager's secondary weight (the
/// primary `1 - w`, the secondary `w`), so a walk-to-run or strafe blend
/// moves the biped as the pose does. A lone playing channel carries the whole
/// motion, and so does a pair whose weights are both zero. The third channel
/// (the override) is not sampled. The answer is the displacement over the
/// last animation frame (forward, left, up), the unit [`Motion::root_motion`]
/// holds. `None` when no channel plays (or the host cannot sample), and the
/// caller falls back to [`WALK_SPEED`].
pub async fn animation_root_motion<H: BipedHost + ?Sized>(host: &mut H, object: u32) -> Option<[f32; 3]> {
    use crate::anim_channels::{Channel, block};
    let offset = usize::try_from(core(host, object, ObjectCore::ANIMATION_MANAGER)).ok()?;
    let secondary = {
        let w = f32::from_bits(host.rec(object).body_u32(offset + SECONDARY_WEIGHT));
        if w.is_nan() { 0.0 } else { w.clamp(0.0, 1.0) }
    };
    let manager = host.body_addr(object).wrapping_add(offset as u32);
    let mut total = 0.0f32;
    let mut sampled = Vec::with_capacity(2);
    for (index, weight) in [(0, 1.0 - secondary), (1, secondary)] {
        let channel = Channel(offset + block::CHANNELS[index]);
        if !channel.plays(host.rec(object)) {
            continue;
        }
        let address = manager.wrapping_add(block::CHANNELS[index] as u32);
        let Some(v) = host.root_sample(address).await else { continue };
        sampled.push((v.map(f32::from_bits), weight));
        total += weight;
    }
    if sampled.is_empty() {
        return None;
    }
    let mut sum = [0.0f32; 3];
    for (v, weight) in &sampled {
        // Weights of zero all round: the channels share the motion equally.
        let share = if total > 1e-6 { weight / total } else { 1.0 / sampled.len() as f32 };
        for i in 0..3 {
            sum[i] += v[i] * share;
        }
    }
    Some(sum)
}

/// Everything one tick of a step needs that is read asynchronously, read
/// before the step runs.
#[derive(Clone, Default)]
pub struct Prepared {
    /// The `bipd` of the object's definition.
    pub bipd: Option<Arc<Bipd>>,
    /// The numbers the step reads in place of the definition's: its own
    /// record with the match's movement table laid over it, for a biped
    /// lacking the model's data ([`crate::steps::MovementTable`]).
    pub numbers: Option<Arc<Bipd>>,
    /// The pill the biped stands as, with its feet at the object's origin.
    pub pill: Option<Pill>,
    /// The contacts of the pill where it stands.
    pub contacts: Option<Contacts>,
    /// The object under the feet, for a step that finds its ground in the
    /// structure alone ([`footing`]).
    pub footing: Option<Footing>,
    /// The playing animations' root motion (forward, left, up).
    pub root_motion: Option<[f32; 3]>,
    /// The world's gravity.
    pub gravity: Option<f32>,
    /// The velocity of the ground object under the feet; `None` on static
    /// ground.
    pub ground_velocity: Option<[f32; 3]>,
    /// The globals' player information ([`BipedHost::step_player_info`]).
    pub info: Option<PlayerInfo>,
    /// The player's traits ([`BipedHost::step_player_traits`]); neutral for
    /// an object without a player.
    pub traits: PlayerTraits,
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// The pill of a biped standing with its feet at `origin`: its height is
/// the standing height less the crouch fraction of the difference to the
/// crouching height.
pub fn pill_of(bipd: &Bipd, origin: [f32; 3], crouch: f32) -> Pill {
    let crouch = crouch.clamp(0.0, 1.0);
    let height = bipd.height_standing + (bipd.height_crouching - bipd.height_standing) * crouch;
    Pill::upright(origin, height, bipd.radius)
}

/// How far past a sphere's surface the sweep looks for the level, and so
/// the most it advances through open space in one round.
const LOOK: f32 = 0.25;
/// The gap at which a sphere counts as touching what it swept into.
const TOUCH: f32 = 2e-3;
/// How far inside a surface a sphere's centre may be for the surface to
/// stop it ([`sweep_sphere`]): a resting pill is [`pill::SKIN`] off its
/// faces; past this the sphere is in a body, not against a face.
const DEEP: f32 = 0.03;
/// How far under its feet the ground probe looks for a floor ([`prepare`]).
/// A sweep stops a pill up to [`TOUCH`] short of a surface and the slide
/// leaves [`pill::SKIN`], so a probe of only [`pill::TOUCH`] misses a pill
/// the sweep just rested (a slope, an edge): the step then finds no ground,
/// and with none kept answers unported to Halo 2's physics. Havok keeps
/// contact points within its collision tolerance, which is wider than this.
pub const GROUND_MARGIN: f32 = 0.02;
/// The least approach (the cosine of the move's direction against a
/// surface's normal) a sweep takes as a move into the surface.
const INTO: f32 = 1e-4;
/// The least a sweep advances along or away from a surface it touches.
const MIN_ADVANCE: f32 = 0.05;
/// The rounds a sweep takes before it stops advancing (a move of a metre
/// and a half along a surface it touches).
const ROUNDS: usize = 32;

/// A sphere of `radius` at `start` swept by `delta` against the level's
/// structure and objects: where its centre stops (`fraction` of `delta`) and
/// the unit normal of the surface it touches. It advances by the gap to the
/// nearest surface ([`BipedHost::step_surface_near`] up to `radius + LOOK`)
/// until the gap closes, so the surface a ray along the centre misses (an
/// edge, a corner) stops it. A sphere that touches a surface it is not
/// moving into goes on. `None` for a clear move.
pub async fn sweep_sphere<H: BipedHost>(host: &mut H, start: [f32; 3], delta: [f32; 3], radius: f32) -> Option<RayHit> {
    let len = length(delta);
    if len == 0.0 {
        return None;
    }
    let dir = scale(delta, 1.0 / len);
    let mut t = 0.0_f32;
    let mut approaching = None;
    for _ in 0..ROUNDS {
        let center = add(start, scale(dir, t));
        // In the remaining travel the sphere can close at most len - t
        // of a gap, including on a diagonal. Keep TOUCH at the endpoint
        // and a second TOUCH of slack so a tangent still gives the volume
        // query a nonzero push to cast against. Distant faces otherwise
        // enter the mean push and the BSP edge walk on every short step.
        let reach = radius + (len - t + 2.0 * TOUCH).min(LOOK);
        let Some(point) = host.step_surface_near(center, reach, radius + LOOK, dir).await else {
            approaching = None;
            if t >= len {
                return None;
            }
            t = (t + LOOK).min(len);
            continue;
        };
        let off = sub(center, point);
        let dist = length(off);
        if dist < 1e-6 {
            // The centre is inside what the query reads (the point it gives
            // is the centre itself): it has no side to stop the sphere on.
            // Taking the move's own reverse as the face stopped every move
            // of a biped whose pill started in a body, whatever the stick
            // asked; the sphere goes on and stops at the next face it meets.
            approaching = None;
            if t >= len {
                return None;
            }
            t = (t + MIN_ADVANCE).min(len);
            continue;
        }
        let normal = scale(off, 1.0 / dist);
        let gap = dist - radius;
        logging::trace!(target: "biped_sweep", "sweep {start:?} by {delta:?}: t {t} centre {center:?} point {point:?} gap {gap} normal {normal:?}");
        if gap < -DEEP && normal[2] < 0.0 {
            // Deep inside something above it already: the biped's own
            // attachments (a child past the held weapon the query ignores)
            // sit in its pill's head. Taken as a ceiling it stopped every
            // move, the head pinned to it and the feet to the floor. A face
            // the pill rests on is a skin away, not this deep, and a floor
            // or a wall it is deep in still holds it (it does not fall
            // through a slope it spawned into).
            approaching = None;
            if t >= len {
                return None;
            }
            t = (t + MIN_ADVANCE).min(len);
            continue;
        }
        // A move along a face is not into it: the slide's clip against a
        // normal a float off unit (0.99999994) leaves a downward hair, and
        // read as a move into the floor it stopped every walk at 0.
        let into = dot(dir, normal) < -INTO;
        if into && gap <= TOUCH {
            return Some(RayHit { fraction: t / len, normal });
        }
        approaching = into.then_some(normal);
        if t >= len {
            return None;
        }
        let step = if into { gap } else { gap.clamp(MIN_ADVANCE, LOOK) };
        t = (t + step).min(len);
    }
    // Out of rounds while closing on a surface at a graze: it stops there.
    approaching.map(|normal| RayHit { fraction: (t / len).min(1.0), normal })
}

/// The hulls' and the world's contacts of `pill` within `margin`: each hull
/// face the pill touches, and the surface a ray down from the lower
/// sphere's centre finds within the sphere's radius.
pub async fn contacts_of<H: BipedHost>(host: &mut H, pill: &Pill, margin: f32) -> Vec<pill::Contact> {
    let mut out = match host.step_hulls() {
        Some(hulls) => pill::contacts(&hulls, pill, margin),
        None => Vec::new(),
    };
    let reach = pill.radius + margin;
    if let Some(hit) = host.step_ray(pill.bottom, [0.0, 0.0, -reach]).await {
        let gap = hit.fraction * reach - pill.radius;
        if gap <= margin {
            let point = [pill.bottom[0], pill.bottom[1], pill.bottom[2] - hit.fraction * reach];
            out.push(pill::Contact { point, normal: hit.normal, gap });
        }
    }
    if out.is_empty() && host.step_sweeps() {
        // The ray under the foot missed: the sphere may still rest on an
        // edge or a corner.
        if let Some(point) = host.step_surface_near(pill.bottom, reach, reach, [0.0; 3]).await {
            let off = sub(pill.bottom, point);
            let dist = length(off);
            if dist > 1e-6 && dist - pill.radius <= margin {
                out.push(pill::Contact { point, normal: scale(off, 1.0 / dist), gap: dist - pill.radius });
            }
        }
    }
    out
}

/// The first thing `pill` meets moving by `left`: the nearest of the hulls'
/// faces and the rays' surfaces.
async fn nearest<H: BipedHost>(host: &mut H, hulls: Option<&[Hull]>, pill: &Pill, left: [f32; 3]) -> Option<Hit> {
    let mut best = hulls.and_then(|h| pill::sweep(h, pill, left, 1.0));
    let len = length(left);
    if len == 0.0 {
        return best;
    }
    let dir = scale(left, 1.0 / len);
    let reach = len + pill.radius;
    let from = std::iter::once(pill.bottom).chain((pill.bottom != pill.top).then_some(pill.top));
    let sweeps = host.step_sweeps();
    for start in from {
        if sweeps {
            // Each sphere swept, not only a ray from its centre.
            if let Some(hit) = sweep_sphere(host, start, left, pill.radius).await {
                if best.is_none_or(|b| hit.fraction < b.fraction) {
                    best = Some(Hit { fraction: hit.fraction, normal: hit.normal });
                    // Fractions are nonnegative and the first normal wins
                    // ties. No remaining sweep or ray can improve on zero.
                    if hit.fraction == 0.0 {
                        return best;
                    }
                }
            }
        }
        // The ray along the move: a sweep reads the sphere contact query
        // `0x16a8e0`, which does not see the level's instanced geometry
        // (the floors and walls of a converted Halo 3 map such as Guardian),
        // and the ray query `0x1697c0` does. Without it the sweep let the
        // pill through every instanced floor.
        let Some(hit) = host.step_ray(start, scale(dir, reach)).await else { continue };
        // A face the move runs into: the sphere's centre stops where its
        // surface touches the plane, `radius / cos` short of the ray's hit.
        let cos = -dot(hit.normal, dir);
        if cos <= 1e-3 {
            continue;
        }
        let travel = hit.fraction * reach - pill.radius / cos;
        let fraction = (travel / len).max(0.0);
        if fraction <= 1.0 && best.is_none_or(|b| fraction < b.fraction) {
            best = Some(Hit { fraction, normal: hit.normal });
            if fraction == 0.0 {
                return best;
            }
        }
    }
    best
}

/// The rounds [`depenetrate`] takes, and the most it moves a pill in a tick
/// (a radius of the pill, so a deep embed is walked out over ticks).
const DEPENETRATE_ROUNDS: usize = 6;

/// A pill that starts a move overlapping the level or an object is pushed out
/// of it before the sweep, as a character proxy pushes out of penetration:
/// each sphere that is nearer a surface than its radius is moved away from
/// the surface's nearest point by the overlap; the pushes of one surface (both
/// spheres overlapping a wall) count once, those of different surfaces add (a
/// floor and a wall push up and away; two opposite walls cancel). Without it
/// every direction that runs into a surface already touching it is blocked
/// and the pill is stuck where it was put. Only what the pill's own spheres
/// overlap: a centre on a surface (no side to push to) is left alone.
pub async fn depenetrate<H: BipedHost>(host: &mut H, pill: &Pill) -> Pill {
    if !host.step_sweeps() {
        return *pill;
    }
    let mut at = *pill;
    let mut moved = 0.0f32;
    for _ in 0..DEPENETRATE_ROUNDS {
        let centres = if at.bottom == at.top { vec![at.bottom] } else { vec![at.bottom, at.top] };
        let mut pushes: Vec<[f32; 3]> = Vec::new();
        for c in centres {
            let Some(point) = host.step_surface_near(c, at.radius, at.radius, [0.0; 3]).await else { continue };
            let off = sub(c, point);
            let d = length(off);
            if d <= 1e-6 || d >= at.radius - TOUCH {
                continue;
            }
            let push = scale(off, (at.radius - d) / d);
            // The same surface from the other sphere: the deeper push stands.
            match pushes.iter_mut().find(|q| dot(**q, push) > 0.98 * length(**q) * length(push)) {
                Some(q) if length(*q) < length(push) => *q = push,
                Some(_) => {}
                None => pushes.push(push),
            }
        }
        let total = pushes.iter().fold([0.0; 3], |a, p| add(a, *p));
        let l = length(total);
        let room = at.radius - moved;
        if l < 1e-4 || room <= 0.0 {
            break;
        }
        let step = l.min(room);
        at = at.moved(scale(total, step / l));
        moved += step;
    }
    at
}

/// A move of `pill` by `delta` over the hulls and the rays: it stops
/// [`pill::SKIN`] short of the first surface it meets, loses the part of the
/// rest of the move into it, and goes on along it, up to [`pill::SLIDES`]
/// surfaces.
pub async fn slide<H: BipedHost>(host: &mut H, pill: &Pill, delta: [f32; 3]) -> pill::Moved {
    let hulls = host.step_hulls();
    let start = depenetrate(host, pill).await;
    slide_over(host, hulls, &start, delta).await.0
}

/// What is left of the move `left` at a face of `normal`, having met the
/// faces `met` before it: the part along the face. Where that runs back into
/// one of those, the part along the crease between the two: in a notch
/// between two rocks a pill that took the faces by turns went nowhere.
fn past(left: [f32; 3], normal: [f32; 3], met: &[Hit]) -> [f32; 3] {
    let along = sub(left, scale(normal, dot(left, normal)));
    let into = |v: [f32; 3], n: [f32; 3]| dot(v, n) < -INTO * length(v);
    let Some(other) = met.iter().find(|h| into(along, h.normal)) else { return along };
    let crease = cross(other.normal, normal);
    let long = dot(crease, crease);
    if long < 1e-6 {
        return [0.0; 3];
    }
    let along = scale(crease, dot(left, crease) / long);
    if met.iter().any(|h| into(along, h.normal)) { [0.0; 3] } else { along }
}

/// Whether `pill`, over no floor, is held up all the same: the faces it is
/// caught between let it sink no further. The original's character body asks
/// the same way, so its player walks and jumps out of a notch.
async fn held<H: BipedHost>(host: &mut H, pill: &Pill) -> bool {
    let hulls = host.step_hulls();
    let (moved, _) = slide_over(host, hulls, pill, [0.0, 0.0, -GROUND_MARGIN]).await;
    moved.hits.len() > 1 && length(sub(moved.pill.bottom, pill.bottom)) < 0.25 * GROUND_MARGIN
}

/// [`slide`] over `hulls`, with the pill where each hit stopped it.
async fn slide_over<H: BipedHost>(
    host: &mut H,
    hulls: Option<Arc<Vec<Hull>>>,
    pill: &Pill,
    delta: [f32; 3],
) -> (pill::Moved, Vec<Pill>) {
    let mut at = *pill;
    let mut left = delta;
    let mut hits = Vec::new();
    let mut stops = Vec::new();
    for _ in 0..pill::SLIDES {
        // A remainder of float noise (a move all into a face) moves nothing,
        // and swept it meets the faces the pill rests on from any side.
        if length(left) < 1e-6 {
            break;
        }
        let Some(hit) = nearest(host, hulls.as_deref().map(Vec::as_slice), &at, left).await else {
            at = at.moved(left);
            break;
        };
        let len = length(left);
        let go = (hit.fraction - pill::SKIN / len).max(0.0);
        at = at.moved(scale(left, go));
        stops.push(at);
        let rest = 1.0 - hit.fraction;
        left = past(scale(left, rest), hit.normal, &hits);
        hits.push(hit);
    }
    (pill::Moved { pill: at, hits }, stops)
}

/// A move a step made through the structure, run again against the objects:
/// where the pill ends when `delta` from `pill` meets an object, `None`
/// when it meets none. The step's own move (Halo 1's, over the structure's
/// own geometry) already answers for the structure; what only the host can
/// see is the objects, whose bodies Halo 2's character physics would have
/// met and does not run for a placed biped. The slide is over the
/// level's rays and sweeps alone, and a hit counts when the surface a ray
/// from the pill at the hit finds is an object's ([`BipedHost::step_source`]).
pub async fn object_clip<H: BipedHost>(host: &mut H, pill: &Pill, delta: [f32; 3]) -> Option<pill::Moved> {
    if length(delta) < 1e-6 {
        return None;
    }
    host.step_solid_objects(true);
    let (moved, stops) = slide_over(host, None, pill, delta).await;
    let mut found = false;
    'hits: for (hit, stop) in moved.hits.iter().zip(&stops) {
        let reach = scale(hit.normal, -(pill.radius + 0.05));
        for centre in if stop.bottom == stop.top { vec![stop.bottom] } else { vec![stop.bottom, stop.top] } {
            if let Some(HitSource::Object(_)) = host.step_source(centre, reach).await {
                found = true;
                break 'hits;
            }
        }
    }
    host.step_solid_objects(false);
    found.then_some(moved)
}

/// The object `pill` stands on or falls onto this tick, moving by
/// `velocity`: what a step whose queries are of the structure alone
/// (Halo 1's) cannot see, and without which a biped on a crate or a lift
/// has no ground to walk on or jump from. `None` when the structure is
/// nearer, or the surface is steeper than [`FLOOR`].
pub async fn footing<H: BipedHost>(host: &mut H, pill: &Pill, velocity: [f32; 3]) -> Option<Footing> {
    let reach = pill.radius + GROUND_MARGIN + (-velocity[2] * TICK).max(0.0);
    let down = [0.0, 0.0, -reach];
    host.step_solid_objects(true);
    let mut under = None;
    if let Some(hit) = host.step_ray(pill.bottom, down).await {
        let point = [pill.bottom[0], pill.bottom[1], pill.bottom[2] - hit.fraction * reach];
        under = Some((point, hit.normal, down));
    } else if host.step_sweeps() {
        // The ray missed: the foot may still rest on an object's edge.
        let near = pill.radius + GROUND_MARGIN;
        if let Some(point) = host.step_surface_near(pill.bottom, near, near, [0.0; 3]).await {
            let off = sub(pill.bottom, point);
            let dist = length(off);
            if dist > 1e-6 && dist <= near {
                under = Some((point, scale(off, 1.0 / dist), scale(off, -(dist + GROUND_MARGIN) / dist)));
            }
        }
    }
    let mut found = None;
    if let Some((point, normal, to)) = under.filter(|(_, n, _)| n[2] >= FLOOR) {
        if let Some(HitSource::Object(object)) = host.step_source(pill.bottom, to).await {
            found = Some(Footing { object, point, normal });
        }
    }
    host.step_solid_objects(false);
    found
}

/// The most a rising machine lifts a biped in a tick.
const RAISE_LIMIT: f32 = 0.25;

/// The [`footing`] of a placed biped, which a machine under it first takes
/// along: with the ground's velocity ([`BipedHost::step_ground_velocity`]),
/// and up out of a surface that rose into the pill. Halo 1 fixes the biped to
/// a machine it rides (`0x4c707`), and Halo 2's character physics, which
/// moves its own bipeds with their ground, does not run for a placed one. The
/// level's structure stops the ride.
async fn stand_on<H: BipedHost>(host: &mut H, object: u32, pill: &mut Pill) -> Option<Footing> {
    let ground = scale(host.step_ground_velocity(object).await.unwrap_or([0.0; 3]), TICK);
    let mut velocity = core(host, object, ObjectCore::VELOCITY);
    // A machine moves before the bipeds: a sinking one is already lower.
    let sinks = ground[2].min(0.0);
    velocity[2] += sinks / TICK;
    let found = footing(host, pill, velocity).await?;
    if !host.step_is_machine(found.object) {
        return Some(found);
    }
    let depth = pill.radius - dot(sub(pill.bottom, found.point), found.normal);
    let rise = if depth > TOUCH { (depth / found.normal[2]).min(RAISE_LIMIT) } else { 0.0 };
    let ride = [ground[0], ground[1], sinks + rise];
    if length(ride) > 1e-6 {
        let (moved, _) = slide_over(host, None, pill, ride).await;
        let travelled = sub(moved.pill.bottom, pill.bottom);
        let position = core(host, object, ObjectCore::POSITION);
        set_core(host, object, ObjectCore::POSITION, add(position, travelled));
        *pill = moved.pill;
    }
    Some(found)
}

/// The kept ground normal: the object's contact normal word of the biped
/// part (Halo 2's post update writes the contact's second vector there,
/// normalised), when it is a unit vector.
fn kept_normal<H: BipedHost>(host: &H, object: u32) -> Option<[f32; 3]> {
    let n = host.rec(object).part_field(BipedPart::CONTACT_NORMAL).map(f32::from_bits);
    let l = dot(n, n);
    (0.9..=1.1).contains(&l).then_some(n)
}

/// Reads what the step needs asynchronously, for the object whose body the
/// host holds. `None` for a host that runs no move ([`BipedHost::step_collides`]).
pub async fn prepare<H: BipedHost>(host: &mut H, object: u32) -> Option<Prepared> {
    prepare_for_step(host, object, true).await
}

async fn prepare_for_step<H: BipedHost>(host: &mut H, object: u32, ground: bool) -> Option<Prepared> {
    if !host.step_collides() {
        return None;
    }
    let bipd = host.step_biped(object);
    let position = core(host, object, ObjectCore::POSITION);
    let crouch = unit(host, object, UnitPart::CROUCH);
    let mut pill = bipd.as_deref().map(|b| pill_of(b, position, crouch));
    // A placed move still needs the pill for object_clip even if the
    // step does all its ground fitting through the borrowed structure.
    let contacts = match pill.as_ref().filter(|_| ground) {
        Some(p) => {
            let mut found = contacts_of(host, p, GROUND_MARGIN).await;
            // Faces that stop a fall by turns leave it a little speed upwards.
            let falls = core(host, object, ObjectCore::VELOCITY)[2] * TICK < 0.5 * GROUND_MARGIN;
            let steep = !found.is_empty() && found.iter().all(|c| c.normal[2] < FLOOR);
            if falls && steep && held(host, p).await {
                let point = sub(p.bottom, [0.0, 0.0, p.radius]);
                found.push(pill::Contact { point, normal: [0.0, 0.0, 1.0], gap: 0.0 });
            }
            Some(Contacts {
                origin_z: position[2],
                reference: core(host, object, ObjectCore::UP),
                points: found.iter().map(|c| Contact { height: c.point[2], normal: c.normal, ignored: false }).collect(),
            })
        }
        None => None,
    };
    let footing = match pill.as_mut().filter(|_| !ground) {
        Some(p) => stand_on(host, object, p).await,
        None => None,
    };
    // A host that reads no animation walks the biped at `WALK_SPEED` times
    // the stick (the unit's throttle: forward, left).
    let info = host.step_player_info();
    let walk = info.map_or(WALK_SPEED, |i| i.run_forward).max(0.0);
    let walk = if walk > 0.0 { walk } else { WALK_SPEED };
    let throttle = unit(host, object, UnitPart::THROTTLE);
    let by_stick = Some([throttle[0] * walk / 30.0, throttle[1] * walk / 30.0, 0.0]);
    // A clip that plays but carries no motion is read as none; whether that
    // holds the biped is the step's ([`still_under_stick`], [`run`]).
    let root_motion = host.step_root_motion(object).await.or(by_stick);
    let handle = unit(host, object, UnitPart::PLAYER).raw();
    let traits = if handle != NONE { host.step_player_traits(handle) } else { PlayerTraits::default() };
    let gravity = host.step_gravity();
    // A biped standing on something that moves is carried with it: the step
    // adds the ground's velocity to the biped's.
    let ground_velocity = if ground {
        host.step_ground_velocity(object).await.filter(|v| *v != [0.0; 3])
    } else {
        None
    };
    Some(Prepared { bipd, numbers: None, pill, contacts, footing, root_motion, gravity, ground_velocity, info, traits })
}

/// The object's [`Motion`]: what the step reads of the body.
///
/// Filled from the body: the velocity, the forward and up vectors, the crouch
/// fraction and request, the jump request, whether a player drives it, the
/// kept ground normal, the landing the last move left (the speed word of the
/// body, which [`finish`] clears), the root motion and the gravity of
/// [`prepare`]; and, from the globals' player information and the player's
/// traits, the air acceleration, a player's stun and jump penalties, its
/// full-speed factor (the speed trait, the globals' multiplier, the ramp
/// taken as reached), its jump cooldown request and its gravity scale; and
/// the carry cap's start and carried positions with the game tick. The
/// ramp's timing is a stated gap ([`crate::steps`] names the fields).
pub fn motion<H: BipedHost>(host: &H, object: u32, prepared: &Prepared) -> Motion {
    let flags = unit(host, object, UnitPart::FLAGS);
    let control = unit(host, object, UnitPart::CONTROL_FLAGS);
    let crouch = unit(host, object, UnitPart::CROUCH);
    let player = unit(host, object, UnitPart::PLAYER).raw() != NONE;
    let landing = core(host, object, tail::SPEED);
    Motion {
        position: core(host, object, ObjectCore::POSITION),
        velocity: core(host, object, ObjectCore::VELOCITY),
        forward: core(host, object, ObjectCore::FORWARD),
        up: core(host, object, ObjectCore::UP),
        throttle: unit(host, object, UnitPart::THROTTLE),
        desired_facing: unit(host, object, UnitPart::DESIRED_FACING),
        precise_facing: control & PRECISE_FACING != 0,
        desired_aim: unit(host, object, UnitPart::DESIRED_AIM),
        aim: unit(host, object, UnitPart::AIM),
        ground_normal: kept_normal(host, object),
        root_motion: prepared.root_motion.unwrap_or([0.0; 3]),
        unit_airborne: part(host, object, BipedPart::FLAGS) & UNIT_AIRBORNE != 0,
        crouch,
        crouch_held: flags & CROUCH_REQUEST != 0,
        crouching: crouch > 0.0,
        player,
        jump_held: control & JUMP_REQUEST != 0,
        jump_hook: player,
        landing_speed: (landing > 0.0).then_some(landing),
        world_gravity: prepared.gravity,
        ground_velocity: prepared.ground_velocity.unwrap_or([0.0; 3]),
        // A player's numbers: the globals' player information and its traits.
        full_speed: prepared.traits.speed,
        player_gravity: player.then_some(prepared.traits.gravity),
        air_acceleration: prepared.info.map_or(0.0, |i| i.airborne_acceleration),
        stun_penalty: prepared.info.filter(|_| player).map_or(0.0, |i| i.stun_movement_penalty),
        jump_penalty: prepared.info.filter(|_| player).map(|i| i.stun_jumping_penalty),
        // A player has a jump cooldown (the step keeps its count). The
        // full-speed ramp is taken as reached (1): its timing, the globals'
        // seconds to start and to full speed and the decay rate, is a named
        // gap, so the factor is `(multiplier - 1) + speed`.
        jump_cooldown: player.then_some(0),
        full_speed_multiplier: prepared.info.map_or(1.0, |i| i.full_speed_multiplier),
        full_speed_ramp: 1.0,
        tick: host.step_tick().unwrap_or(0),
        difficulty: host.step_difficulty(),
        // The carry cap's input (`0x820e81e4`): the position the move starts
        // from, and where the ground carries the biped in the tick (its
        // velocity over the tick, since this step runs before the move). The
        // animation vector and the kept one are the step's to add.
        ground_carry: prepared.pill.map(|_| {
            let origin = core(host, object, ObjectCore::POSITION);
            let carried = scale(prepared.ground_velocity.unwrap_or([0.0; 3]), TICK);
            GroundCarry { origin, moved_to: add(origin, carried), ..GroundCarry::default() }
        }),
        melee: melee_action(host, object),
        ..Motion::default()
    }
}

/// Halo 2's melee action: action `0x1b` of the unit's action record
/// (`actions::actions_update`; its update is `ea090`).
pub const MELEE_ACTION: u32 = 0x1b;

/// The body offset of byte `at` of `object`'s action record (the unit
/// part's signed `record_offset`, body `+0x346`); `None` outside the body.
fn action_byte<H: BipedHost>(host: &H, object: u32, at: u32) -> Option<usize> {
    let record = i64::from(unit(host, object, UnitPart::RECORD_OFFSET));
    usize::try_from(record + i64::from(at)).ok().filter(|&b| b < host.rec(object).body.len())
}

/// `object`'s melee action while its bit is set in the action record's
/// bitmap (`+4`): the ticks run, the strike tick and the length (`+0x32`,
/// `+0x33`, `+0x35`, which `ea090` counts on).
pub fn melee_action<H: BipedHost>(host: &H, object: u32) -> Option<MeleeAction> {
    let word = action_byte(host, object, 4 + (MELEE_ACTION >> 5) * 4)?;
    action_byte(host, object, 0x35)?;
    let r = host.rec(object);
    if r.body_u32(word) & (1 << (MELEE_ACTION & 31)) == 0 {
        return None;
    }
    let byte = |at| action_byte(host, object, at).map_or(0, |b| r.body_u8(b));
    Some(MeleeAction { tick: byte(0x32), strike: byte(0x33), length: byte(0x35) })
}

/// Writes a melee action's strike tick and length back to `object`'s
/// action record, for `ea090` to count on.
fn set_melee_action<H: BipedHost>(host: &mut H, object: u32, a: MeleeAction) {
    for (at, v) in [(0x33, a.strike), (0x35, a.length)] {
        if let Some(b) = action_byte(host, object, at) {
            host.rec_mut(object).set_body_u8(b, v);
        }
    }
}

/// The step ran: writes `after` back and moves the biped one tick.
///
/// The velocity, the crouch fraction and the ground normal go to the body,
/// and the forward and up vectors when the step changed them (a game
/// whose step turns the biped itself, as Halo 1's orientation does).
/// The pill then slides by `velocity / 30` ([`slide`]); the object's
/// position moves by what the pill moved, and the velocity becomes what the
/// move achieved when it met a surface (a floor stops a fall, a wall a walk).
/// A move that met a floor while the velocity pointed down leaves the fall
/// speed in the body's speed word, which the next tick's [`motion`] reads as
/// the landing.
///
/// A step that moved the biped itself ([`Motion::placed`]) is placed at
/// its position with its velocity, and the pill does not slide.
pub async fn finish<H: BipedHost>(host: &mut H, object: u32, prepared: &Prepared, before: &Motion, after: &Motion) {
    set_unit(host, object, UnitPart::CROUCH, after.crouch);
    // A step that timed the melee leaves the action's strike tick and
    // length: the action's own strike is the one hit.
    match (before.melee, after.melee) {
        (Some(was), Some(melee)) if melee != was => set_melee_action(host, object, melee),
        _ => {}
    }
    let bits = |v: [f32; 3]| v.map(f32::to_bits);
    if bits(after.forward) != bits(before.forward) {
        set_core(host, object, ObjectCore::FORWARD, after.forward);
    }
    if bits(after.up) != bits(before.up) {
        set_core(host, object, ObjectCore::UP, after.up);
    }
    // Preserve the impulse for the world step and let Havok move the
    // component once. The registered step still owns facing, crouch,
    // action timing and requests.
    if phantom_push(host, object) {
        return;
    }
    set_part(host, object, BipedPart::CONTACT_NORMAL, after.ground_normal.unwrap_or([0.0; 3]).map(f32::to_bits));
    if before.landing_speed.is_some() {
        set_core(host, object, tail::SPEED, 0.0);
    }
    // Halo 2's animation plays its airborne state while the unit's airborne
    // bit is set: the biped is airborne when the step left it no ground.
    // Ground also ends the airborne ticks a seat's exit began.
    if prepared.pill.is_some() {
        let flags = part(host, object, BipedPart::FLAGS);
        let flags = if after.ground_normal.is_none() { flags | UNIT_AIRBORNE } else { flags & !(UNIT_AIRBORNE | IN_THE_AIR) };
        set_part(host, object, BipedPart::FLAGS, flags);
    }
    let mut velocity = after.velocity;
    if after.placed {
        forget_slide(object);
        // The step moved the biped through the structure itself: it is
        // placed where the step left it, and no pill slides.
        //
        // Halo 2's character physics, which met the objects, does not run
        // for it: an object the move runs into stops it here (a vehicle, a
        // crate, another biped).
        let mut position = after.position;
        if let Some(pill) = prepared.pill {
            let delta = sub(after.position, before.position);
            if let Some(moved) = object_clip(host, &pill, delta).await {
                position = add(before.position, sub(moved.pill.bottom, pill.bottom));
                for hit in &moved.hits {
                    let into = dot(velocity, hit.normal);
                    if into < 0.0 {
                        velocity = sub(velocity, scale(hit.normal, into));
                    }
                }
            }
        }
        set_core(host, object, ObjectCore::POSITION, position);
        let (forward, up) = (core(host, object, ObjectCore::FORWARD), core(host, object, ObjectCore::UP));
        host.step_place(object, position, forward, up).await;
    } else if let Some(pill) = prepared.pill {
        let delta = scale(velocity, TICK);
        let moved = slide(host, &pill, delta).await;
        let position = core(host, object, ObjectCore::POSITION);
        let travelled = sub(moved.pill.bottom, pill.bottom);
        let placed = add(position, travelled);
        set_core(host, object, ObjectCore::POSITION, placed);
        // Halo 2's character physics component follows the body, so its
        // position never disagrees with the step's.
        let (forward, up) = (core(host, object, ObjectCore::FORWARD), core(host, object, ObjectCore::UP));
        host.step_place(object, placed, forward, up).await;
        // What the move met takes the part of the velocity that runs into
        // it and leaves the rest, as a contact does: a biped pressed to the
        // ground that walks keeps its walk. (The distance travelled would
        // read zero whenever a surface touches at the start of the move.)
        for hit in &moved.hits {
            let into = dot(velocity, hit.normal);
            if into < 0.0 {
                velocity = sub(velocity, scale(hit.normal, into));
            }
        }
        // What each surface is (a diagnostic: a ray from a sphere's centre
        // toward the surface it met), for every hit: a move that is not cut
        // short met its ground too. Only while a `probe.move` capture runs
        // ([`Classifying`]): it costs guest ray calls.
        let classify = classifying();
        let mut hits = Vec::with_capacity(moved.hits.len());
        for hit in &moved.hits {
            let mut source = None;
            let reach = scale(hit.normal, -(pill.radius + 0.05));
            for centre in [pill.bottom, pill.top].into_iter().filter(|_| classify) {
                source = host.step_source(centre, reach).await;
                if source.is_some() {
                    break;
                }
            }
            hits.push(SlideHit { normal: hit.normal, fraction: hit.fraction, source });
        }
        note_slide(
            object,
            Slide { delta, travelled, hits, velocity_in: after.velocity, velocity_out: velocity },
        );
        let up = after.up;
        // A fall ends in a notch or a funnel of steep faces too ([`held`]):
        // left in the air there, a biped neither walks nor jumps out.
        let fall = -dot(after.velocity, up);
        let lands = fall > 0.0
            && (moved.hits.iter().any(|h| dot(h.normal, up) >= FLOOR)
                || (moved.hits.len() > 1 && held(host, &moved.pill).await));
        if lands {
            set_core(host, object, tail::SPEED, fall);
        }
    }
    set_core(host, object, ObjectCore::VELOCITY, velocity);
    // The step moved the biped: Halo 2's physics component is left at rest
    // where it was placed (the component sync `1c4b00` with a zero
    // velocity, as the jump `e4770` hands it a new one). Havok's world
    // step would otherwise carry the body on by the last velocity Halo 2's
    // character physics gave it (nothing pulls it down while that physics
    // does not run), and the component transform `bc5e0` would copy that
    // move and velocity over the step's. The post update puts the step's
    // velocity back ([`take_stepped`]).
    let still = host.frame(12);
    for i in 0..3 {
        host.write32(still.wrapping_add(4 * i), 0);
    }
    host.clamp_velocity(object, still).await;
    // The sync writes its zero to the object's velocity too: the step's goes
    // back, which `run` hands the post update ([`mark_stepped_at`]). Without
    // it each tick began at rest, and a walk never passed one tick's
    // acceleration (a crawl) and a jump never left the ground.
    set_core(host, object, ObjectCore::VELOCITY, velocity);
}

/// The step's view of the host for one tick: the object's motion read from
/// the body ([`motion`]), the contacts and the `bipd` of [`prepare`], the
/// store the host holds. It remembers the motion the step read and the one
/// it left, for [`finish`].
pub(crate) struct StepView<'a, H: BipedHost> {
    host: &'a mut H,
    prepared: &'a Prepared,
    before: Option<Motion>,
    after: Option<Motion>,
    /// The step's model and the biped's definition datum, for its named
    /// gaps ([`StepHost::note_gap`]) and [`StepHost::definition`].
    model: MovementModel,
    datum: u32,
    /// What the step asked the host to do, in order ([`StepHost::request`]).
    requests: Vec<crate::steps::Request>,
}

impl<'a, H: BipedHost> StepView<'a, H> {
    pub(crate) fn new(host: &'a mut H, prepared: &'a Prepared, model: MovementModel, datum: u32) -> Self {
        StepView { host, prepared, before: None, after: None, model, datum, requests: Vec::new() }
    }

    /// The motion the step read and the one it wrote back.
    pub(crate) fn motions(&self) -> Option<(Motion, Motion)> {
        Some((self.before?, self.after?))
    }
}

impl<H: BipedHost> StepHost for StepView<'_, H> {
    fn store(&mut self, kind: u16) -> Option<&mut dyn sim_world::Store> {
        self.host.step_store(kind)
    }
    fn motion(&mut self, object: u32) -> Option<Motion> {
        let m = motion(&*self.host, object, self.prepared);
        self.before = Some(m);
        Some(m)
    }
    fn set_motion(&mut self, _: u32, motion: &Motion) {
        self.after = Some(*motion);
    }
    fn biped(&mut self, _: u32) -> Option<Arc<Bipd>> {
        self.prepared.numbers.clone().or_else(|| self.prepared.bipd.clone())
    }
    fn contacts(&mut self, _: u32) -> Option<Contacts> {
        self.prepared.contacts.clone()
    }
    fn footing(&mut self, _: u32) -> Option<Footing> {
        self.prepared.footing
    }
    fn definition(&mut self, _: u32) -> Option<u32> {
        Some(self.datum)
    }
    fn with_tags(&mut self, f: &mut dyn FnMut(&dyn sim_tags::TagBytes)) -> bool {
        self.host.step_tags(f)
    }
    fn with_structure(&mut self, f: &mut dyn FnMut(&crate::steps::StructureView<'_>)) -> bool {
        self.host.step_structure(f)
    }
    fn note_gap(&mut self, why: &'static str) {
        crate::steps::note_unported(self.model, "biped", why);
        let (model, datum) = (self.model, self.datum);
        logging::gap!((), "{model} biped (definition {datum:#010x}): {why}")
    }
    fn request(&mut self, _: u32, request: crate::steps::Request) {
        self.requests.push(request);
    }
}

/// What a step left for the post update: the velocity and, when it placed
/// the biped, the position.
type Stepped = (u32, [f32; 3], Option<[f32; 3]>);

/// The objects whose registered step ran this tick, with the velocity (and
/// the position) the step left them, until the post update takes them
/// ([`take_stepped`]). Under test each thread holds its own.
#[cfg(not(test))]
static STEPPED: std::sync::Mutex<Vec<Stepped>> = std::sync::Mutex::new(Vec::new());

fn with_stepped<R>(f: impl FnOnce(&mut Vec<Stepped>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut STEPPED.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static LOCAL: std::cell::RefCell<Vec<Stepped>> = const { std::cell::RefCell::new(Vec::new()) });
        LOCAL.with(|s| f(&mut s.borrow_mut()))
    }
}

/// Marks `object` as moved by its step this tick with the velocity the
/// step left (`Some`), or not moved (`None`).
pub(crate) fn mark_stepped(object: u32, velocity: Option<[f32; 3]>) {
    mark_stepped_at(object, velocity, None);
}

/// [`mark_stepped`] with the position the step placed the biped at: the
/// post update puts the object back there after Havok's world step, whose
/// depenetration of the physics component would otherwise hop it
/// ([`take_stepped_at`]).
pub(crate) fn mark_stepped_at(object: u32, velocity: Option<[f32; 3]>, position: Option<[f32; 3]>) {
    with_stepped(|s| {
        s.retain(|(o, ..)| *o != object);
        if let Some(v) = velocity {
            s.push((object, v, position));
        }
    });
}

/// The velocity `object`'s registered step left it this tick, when the
/// step moved it (and forgets it); `None` when Halo 2's movement ran.
pub fn take_stepped(object: u32) -> Option<[f32; 3]> {
    take_stepped_at(object).map(|(v, _)| v)
}

/// [`take_stepped`] with the position the step placed the biped at.
pub fn take_stepped_at(object: u32) -> Option<([f32; 3], Option<[f32; 3]>)> {
    with_stepped(|s| {
        let had = s.iter().find(|(o, ..)| *o == object).map(|(_, v, p)| (*v, *p));
        s.retain(|(o, ..)| *o != object);
        had
    })
}

/// The move the pill made in a stepped biped's last tick: what the step
/// asked ([`Slide::delta`], `velocity / 30`), what the pill travelled, each
/// surface it met (its normal and the fraction of the move at which it met
/// it), and the velocity the step left and the one the move left of it. A
/// biped whose `travelled` is short of `delta` with a wall in `hits` was
/// stopped by that wall; one with no hits and no travel was not moved at
/// all. Read by `probe.move`.
#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    pub delta: [f32; 3],
    pub travelled: [f32; 3],
    pub hits: Vec<SlideHit>,
    pub velocity_in: [f32; 3],
    pub velocity_out: [f32; 3],
}

/// A surface a slide met: its normal, the fraction of the move, and what it
/// belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideHit {
    pub normal: [f32; 3],
    pub fraction: f32,
    pub source: Option<HitSource>,
}

#[cfg(not(test))]
static SLIDES: std::sync::Mutex<Vec<(u32, Slide)>> = std::sync::Mutex::new(Vec::new());

fn with_slides<R>(f: impl FnOnce(&mut Vec<(u32, Slide)>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut SLIDES.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static LOCAL: std::cell::RefCell<Vec<(u32, Slide)>> = const { std::cell::RefCell::new(Vec::new()) });
        LOCAL.with(|s| f(&mut s.borrow_mut()))
    }
}

fn note_slide(object: u32, slide: Slide) {
    with_slides(|s| {
        s.retain(|(o, _)| *o != object);
        s.push((object, slide));
    });
}

fn forget_slide(object: u32) {
    with_slides(|s| s.retain(|(o, _)| *o != object));
}

/// `object`'s last slide, when its registered step moved it by the pill.
pub fn last_slide(object: u32) -> Option<Slide> {
    with_slides(|s| s.iter().find(|(o, _)| *o == object).map(|(_, v)| v.clone()))
}

/// The most the world may lift a stepped biped between its ticks for the
/// step to take it back: Havok's depenetration of the physics component, a
/// few centimetres, not a platform or a teleport.
const LIFT_LIMIT: f32 = 0.05;

/// Where each stepped biped's last step left it.
#[cfg(not(test))]
static PLACED: std::sync::Mutex<Vec<(u32, [f32; 3])>> = std::sync::Mutex::new(Vec::new());

fn with_placed<R>(f: impl FnOnce(&mut Vec<(u32, [f32; 3])>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut PLACED.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static LOCAL: std::cell::RefCell<Vec<(u32, [f32; 3])>> = const { std::cell::RefCell::new(Vec::new()) });
        LOCAL.with(|s| f(&mut s.borrow_mut()))
    }
}

/// The velocity each stepped biped's last step left it with.
#[cfg(not(test))]
static KEPT: std::sync::Mutex<Vec<(u32, [f32; 3])>> = std::sync::Mutex::new(Vec::new());

fn with_kept<R>(f: impl FnOnce(&mut Vec<(u32, [f32; 3])>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut KEPT.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        thread_local!(static LOCAL: std::cell::RefCell<Vec<(u32, [f32; 3])>> = const { std::cell::RefCell::new(Vec::new()) });
        LOCAL.with(|s| f(&mut s.borrow_mut()))
    }
}

/// Object handles can repeat on the next map, even on a reload of the
/// same level. A fresh spawn at rest would otherwise take the old body's
/// last velocity before its first step. The probe capture guard outlives
/// the map, but its per-object slide records belong to this map.
pub(crate) fn clear_history() {
    with_stepped(Vec::clear);
    with_slides(Vec::clear);
    with_placed(Vec::clear);
    with_kept(Vec::clear);
}

/// Remembers the velocity `object`'s step left it with (`Some`) or forgets it.
fn note_velocity(object: u32, velocity: Option<[f32; 3]>) {
    with_kept(|s| {
        s.retain(|(o, _)| *o != object);
        if let Some(v) = velocity {
            s.push((object, v));
        }
    });
}

/// The most horizontal speed the world's step leaves a stepped biped with
/// for the step's own velocity to be taken back ([`keep_velocity`]).
const AT_REST: f32 = 0.01;

/// Gives a stepped biped back the velocity its last step left when the
/// world's step since left it at rest or popped it straight up. Halo 2's
/// character physics component sits still (the step syncs it at zero) and
/// Havok's world step copies its velocity, zero or a depenetration pop, over
/// the object's: each tick then began at rest, a walk never passed one
/// tick's acceleration and a jump never left the ground. A velocity
/// something else gave the biped (an explosion's push, a vehicle) has a
/// horizontal part and stands.
pub(crate) fn keep_velocity<H: BipedHost>(host: &mut H, object: u32) {
    let Some(kept) = with_kept(|s| s.iter().find(|(o, _)| *o == object).map(|(_, v)| *v)) else { return };
    let now = core(host, object, ObjectCore::VELOCITY);
    let up = core(host, object, ObjectCore::UP);
    let along = dot(now, up);
    let across = sub(now, scale(up, along));
    if length(across) <= AT_REST && along >= -AT_REST {
        set_core(host, object, ObjectCore::VELOCITY, kept);
    }
}

/// Remembers where `object`'s step left it (`Some`) or forgets it.
fn note_placed(object: u32, position: Option<[f32; 3]>) {
    with_placed(|s| {
        s.retain(|(o, _)| *o != object);
        if let Some(p) = position {
            s.push((object, p));
        }
    });
}

/// Puts a biped its step left resting on the ground back where it left it
/// when something lifted it a little since. The physics component is a shape
/// of its own that rests in the floor; Havok pushes it out and the component
/// transform copies that over the object (a hop of a centimetre or two every
/// other tick, whatever the order of the frame's updates). The step's
/// position is the surface plus the skin, so it stands there, not at the
/// probe's margin. Only an upward move within [`LIFT_LIMIT`] is undone.
async fn undo_lift<H: BipedHost>(host: &mut H, object: u32) {
    let Some(last) = with_placed(|s| s.iter().find(|(o, _)| *o == object).map(|(_, p)| *p)) else { return };
    let now = core(host, object, ObjectCore::POSITION);
    let up = core(host, object, ObjectCore::UP);
    let moved = sub(now, last);
    if dot(moved, up) > 0.0 && length(moved) <= LIFT_LIMIT {
        let forward = core(host, object, ObjectCore::FORWARD);
        set_core(host, object, ObjectCore::POSITION, last);
        host.step_place(object, last, forward, up).await;
    }
}

/// The unit's crouch request follows the crouch control, as the head of
/// Halo 2's movement (`e24f0`) has it, which a registered step replaces:
/// taken up at once, let go once the biped has room to stand. State 4 and a
/// forced crouch leave it alone. The body's shape is built again when it
/// changes.
async fn crouch_request<H: BipedHost>(host: &mut H, object: u32) {
    if part(host, object, BipedPart::STATE) == 4 || crouch_forced(host, object) {
        return;
    }
    let flags = unit(host, object, UnitPart::FLAGS);
    let wanted = unit(host, object, UnitPart::CONTROL_FLAGS) & CROUCH_CONTROL != 0;
    if wanted == (flags & CROUCH_REQUEST != 0) || !wanted && !can_stand(host, object).await {
        return;
    }
    set_unit(host, object, UnitPart::FLAGS, flags ^ CROUCH_REQUEST);
    host.step_shape_changed(object).await;
}

/// Whether nothing is in the way of the pill's top as the biped stands up
/// from the crouch it is in.
async fn can_stand<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let crouch = unit(host, object, UnitPart::CROUCH);
    let Some(bipd) = host.step_biped(object) else { return true };
    let position = core(host, object, ObjectCore::POSITION);
    let (from, to) = (pill_of(&bipd, position, crouch), pill_of(&bipd, position, 0.0));
    host.step_solid_objects(true);
    let met = sweep_sphere(host, from.top, sub(to.top, from.top), from.radius).await;
    host.step_solid_objects(false);
    met.is_none()
}

/// One tick of `object` through the registered step of `model`; `true` when
/// it ran (the object is moved and Halo 2's movement does not run), `false`
/// when the step is unported (a named gap, logged) and Halo 2's runs.
pub(crate) async fn run<H: BipedHost>(
    host: &mut H,
    steps: &MovementSteps,
    model: MovementModel,
    object: u32,
    datum: u32,
    table: Option<crate::steps::MovementTable>,
) -> bool {
    if !phantom_push(host, object) {
        undo_lift(host, object).await;
        keep_velocity(host, object);
    }
    crouch_request(host, object).await;
    let ground = steps.for_model(model).is_none_or(|step| step.needs_biped_ground());
    let mut prepared = prepare_for_step(host, object, ground).await;
    if let Some(p) = prepared.as_mut() {
        p.numbers = table.zip(p.bipd.as_deref()).map(|(t, b)| Arc::new(t.applied_to(b)));
    }
    let Some(prepared) = prepared else {
        // A host that runs no move gives the step no motion; the step names the gap.
        let ans = steps.step(model, Kind::Biped, object, &mut crate::steps::NoHost);
        mark_stepped(object, None);
        return crate::steps::ran(ans, model, "biped", datum);
    };
    let throttle = unit(host, object, UnitPart::THROTTLE);
    let player = unit(host, object, UnitPart::PLAYER).raw() != NONE;
    let mut view = StepView::new(host, &prepared, model, datum);
    if still_under_stick(prepared.root_motion, throttle)
        && steps.for_model(model).is_some_and(|s| s.moves_by_root_motion(object, player, &mut view))
    {
        // Retail's own outcome for such a clip, not a port gap: logged once, never a panic.
        logging::log_once!(warn, target: "sim", "{model} biped (definition {datum:#010x}): {STILL_UNDER_STICK}");
    }
    let ans = steps.step(model, Kind::Biped, object, &mut view);
    let motions = view.motions();
    let requests = std::mem::take(&mut view.requests);
    let ran = crate::steps::ran(ans, model, "biped", datum);
    if ran {
        if let Some((before, after)) = motions {
            finish(host, object, &prepared, &before, &after).await;
        }
        // In the order asked, once the move is placed: a removal or a seat
        // exit acts on the biped where the step left it.
        for r in requests {
            host.step_request(object, r).await;
        }
    }
    mark_stepped_at(
        object,
        ran.then(|| core(host, object, ObjectCore::VELOCITY)),
        ran.then(|| core(host, object, ObjectCore::POSITION)),
    );
    note_placed(object, ran.then(|| core(host, object, ObjectCore::POSITION)));
    note_velocity(object, ran.then(|| core(host, object, ObjectCore::VELOCITY)));
    ran
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use guest_layout::Datum;
    use sim_tags::{Decode, Fault, TagBytes, TagLoc};

    use super::super::fake::{Fake, block_on};
    use super::*;
    use crate::biped::part;
    use crate::steps::Step;

    /// Tag bytes of zeros: a `bipd` of zeros decodes from them.
    struct Zeros;

    impl TagBytes for Zeros {
        fn tag_count(&self) -> u32 {
            0
        }
        fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
            Ok(None)
        }
        fn read(&self, _: u32, buf: &mut [u8]) -> Result<(), Fault> {
            buf.fill(0);
            Ok(())
        }
    }

    const RADIUS: f32 = 0.3;

    /// A `bipd` 1.5 tall, 1.0 crouched, 0.3 wide.
    fn bipd() -> Arc<Bipd> {
        let mut b = Bipd::decode(&Zeros, 0).expect("a bipd of zeros decodes");
        b.radius = RADIUS;
        b.height_standing = 1.5;
        b.height_crouching = 1.0;
        Arc::new(b)
    }

    /// A biped (not a player's) with its feet at `z` over a floor at 0.
    fn standing(z: f32) -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        f.floor = Some(0.0);
        f.bipd = Some(bipd());
        f.gravity = Some(4.0);
        set_unit(&mut f, o, UnitPart::PLAYER, Datum::NONE);
        set_core(&mut f, o, ObjectCore::POSITION, [0.0, 0.0, z]);
        set_core(&mut f, o, ObjectCore::UP, [0.0, 0.0, 1.0]);
        set_core(&mut f, o, ObjectCore::FORWARD, [0.0, 1.0, 0.0]);
        (f, o)
    }

    fn near(a: f32, b: f32, eps: f32) {
        assert!((a - b).abs() <= eps, "{a} is not within {eps} of {b}");
    }

    #[test]
    fn the_step_reads_the_matchs_numbers_over_the_objects_own_and_keeps_its_shape() {
        use crate::steps::{MovementTable, StepHost};
        let (mut f, o) = standing(0.0);
        let own = bipd();
        let table = MovementTable::from_floats([1.0; 16]);
        let mut prepared = Prepared { bipd: Some(own.clone()), ..Prepared::default() };
        assert_eq!(StepView::new(&mut f, &prepared, MovementModel::Halo3, 0x1234).biped(o).unwrap().jump_velocity, own.jump_velocity, "its own, by default");
        prepared.numbers = Some(Arc::new(table.applied_to(&own)));
        let read = StepView::new(&mut f, &prepared, MovementModel::Halo3, 0x1234).biped(o).unwrap();
        assert_eq!((read.jump_velocity, read.gravity_scale, read.stun_duration), (1.0, 1.0, 1.0));
        assert_eq!((read.radius, read.height_standing), (own.radius, own.height_standing), "the object's shape stays");
    }

    #[test]
    fn precise_facing_follows_control_bit_three() {
        let (mut f, o) = standing(0.0);
        let prepared = Prepared::default();
        // A body turn with the other control flags left in place.
        set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, 0x0800_8008);
        assert!(motion(&f, o, &prepared).precise_facing);
        set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, 0x0800_8000);
        assert!(!motion(&f, o, &prepared).precise_facing);
    }

    #[test]
    fn the_motion_is_read_from_the_body() {
        let (mut f, o) = standing(0.0);
        set_core(&mut f, o, ObjectCore::VELOCITY, [1.0, 2.0, 3.0]);
        set_unit(&mut f, o, UnitPart::FLAGS, 1 << 23);
        set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, 1 << 1);
        set_unit(&mut f, o, UnitPart::CROUCH, 0.5);
        set_core(&mut f, o, tail::SPEED, 2.5);
        set_part(&mut f, o, BipedPart::CONTACT_NORMAL, [0.0, 0.0, 1.0].map(f32::to_bits));
        let prepared = Prepared { root_motion: Some([0.1, 0.0, 0.0]), gravity: Some(4.0), ..Prepared::default() };
        let m = motion(&f, o, &prepared);
        assert_eq!(m.velocity, [1.0, 2.0, 3.0]);
        assert_eq!((m.forward, m.up), ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
        assert_eq!(m.ground_normal, Some([0.0, 0.0, 1.0]));
        assert_eq!((m.crouch, m.crouch_held, m.crouching), (0.5, true, true));
        assert!(m.jump_held && !m.player && !m.jump_hook);
        assert_eq!(m.landing_speed, Some(2.5));
        assert_eq!(m.root_motion, [0.1, 0.0, 0.0]);
        assert_eq!(m.world_gravity, Some(4.0));

        // A word that is not a unit vector is no kept normal; a zero speed no landing.
        set_part(&mut f, o, BipedPart::CONTACT_NORMAL, [0.0, 0.0, 0.0].map(f32::to_bits));
        set_core(&mut f, o, tail::SPEED, 0.0);
        let m = motion(&f, o, &Prepared::default());
        assert_eq!((m.ground_normal, m.landing_speed, m.root_motion, m.world_gravity), (None, None, [0.0; 3], None));
    }

    const INFO: PlayerInfo =
        PlayerInfo {
            run_forward: 6.0,
            airborne_acceleration: 2.5,
            stun_movement_penalty: 0.4,
            stun_jumping_penalty: 0.7,
            full_speed_multiplier: 1.25,
        };

    #[test]
    fn a_players_motion_carries_its_traits_and_the_globals_player_information() {
        let (mut f, o) = standing(0.0);
        set_unit(&mut f, o, UnitPart::PLAYER, Datum(0xe100_0003));
        f.player_info = Some(INFO);
        f.player_traits = PlayerTraits { speed: 1.5, gravity: 0.5 };
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        assert!(m.player);
        assert_eq!((m.full_speed, m.player_gravity), (1.5, Some(0.5)));
        assert_eq!((m.air_acceleration, m.stun_penalty, m.jump_penalty), (2.5, 0.4, Some(0.7)));
    }

    #[test]
    fn a_player_has_a_jump_cooldown_and_the_globals_full_speed_multiplier_at_the_ramps_end() {
        let (mut f, o) = standing(0.0);
        set_unit(&mut f, o, UnitPart::PLAYER, Datum(0xe100_0003));
        f.player_info = Some(INFO);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        assert_eq!(m.jump_cooldown, Some(0));
        assert_eq!((m.full_speed_multiplier, m.full_speed_ramp), (1.25, 1.0));
        // Another biped has no cooldown; with no globals the multiplier is retail's 1.
        let (mut f, o) = standing(0.0);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        assert_eq!((m.jump_cooldown, m.full_speed_multiplier), (None, 1.0));
    }

    #[test]
    fn the_motion_asks_for_the_carry_cap_from_where_the_biped_starts_and_the_ground_carries_it() {
        let (mut f, o) = standing(0.0);
        f.ground = Some([3.0, 0.0, 0.0]);
        f.tick = Some(40);
        set_core(&mut f, o, ObjectCore::POSITION, [1.0, 2.0, 0.5]);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        assert_eq!(m.tick, 40);
        let c = m.ground_carry.expect("the host asks for the cap");
        assert_eq!(c.origin, [1.0, 2.0, 0.5]);
        near(c.moved_to[0], 1.0 + 3.0 / 30.0, 1e-6);
        assert_eq!((c.moved_to[1], c.moved_to[2]), (2.0, 0.5));
        // The step adds the animation vector and the kept one itself.
        assert_eq!((c.anchor, c.anchor_last), ([0.0; 3], [0.0; 3]));
        // On static ground the move ends where it starts; a host with no clock reads tick 0.
        let (mut f, o) = standing(0.0);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        let c = m.ground_carry.expect("asked on static ground too");
        assert_eq!((c.moved_to, m.tick), (c.origin, 0));
    }

    #[test]
    fn a_biped_without_a_player_takes_no_trait_and_no_penalty() {
        let (mut f, o) = standing(0.0);
        f.player_info = Some(INFO);
        f.player_traits = PlayerTraits { speed: 1.5, gravity: 0.5 };
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        assert!(!m.player);
        assert_eq!((m.full_speed, m.player_gravity), (1.0, None));
        // The air acceleration is the globals' for any biped; the penalties are a player's.
        assert_eq!((m.air_acceleration, m.stun_penalty, m.jump_penalty), (2.5, 0.0, None));
    }

    #[test]
    fn a_host_with_no_player_information_runs_neutral() {
        let (mut f, o) = standing(0.0);
        set_unit(&mut f, o, UnitPart::PLAYER, Datum(0xe100_0003));
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        assert_eq!((m.full_speed, m.player_gravity), (1.0, Some(1.0)));
        assert_eq!((m.air_acceleration, m.stun_penalty, m.jump_penalty), (0.0, 0.0, None));
    }

    #[test]
    fn the_globals_run_speed_walks_a_biped_that_plays_no_animation() {
        let (mut f, o) = standing(0.0);
        f.player_info = Some(INFO);
        set_unit(&mut f, o, UnitPart::THROTTLE, [1.0, 0.0, 0.0]);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        near(motion(&f, o, &p).root_motion[0], 6.0 / 30.0, 1e-6);
    }

    #[test]
    fn a_reused_handle_starts_the_map_without_the_last_bipeds_fall() {
        let (mut f, o) = standing(1.0);
        let falling = [0.0, 0.0, -10.35];
        // Within the lift tolerance, so stale placement would also move
        // the new body even though its spawn point is correct.
        let last = [0.0, 0.0, 0.98];
        note_velocity(o, Some(falling));
        note_placed(o, Some(last));
        mark_stepped_at(o, Some(falling), Some(last));
        note_slide(o, Slide {
            delta: scale(falling, TICK),
            travelled: scale(falling, TICK),
            hits: Vec::new(),
            velocity_in: falling,
            velocity_out: falling,
        });

        clear_history();
        set_core(&mut f, o, ObjectCore::VELOCITY, [0.0; 3]);
        block_on(undo_lift(&mut f, o));
        keep_velocity(&mut f, o);
        assert_eq!(core(&f, o, ObjectCore::POSITION), [0.0, 0.0, 1.0]);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [0.0; 3]);
        assert_eq!(take_stepped_at(o), None);
        assert_eq!(last_slide(o), None);
    }

    /// The world's step leaves a stepped biped at rest (the physics
    /// component's zero copied over it) or popped straight up: the next step
    /// begins from the velocity the last one left. A push with a horizontal
    /// part stands.
    #[test]
    fn a_stepped_biped_keeps_its_velocity_over_the_worlds_step() {
        let (mut f, o) = standing(0.0);
        note_velocity(o, Some([1.0, 0.5, -0.2]));
        set_core(&mut f, o, ObjectCore::VELOCITY, [0.0, 0.0, 0.0]);
        keep_velocity(&mut f, o);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [1.0, 0.5, -0.2]);
        set_core(&mut f, o, ObjectCore::VELOCITY, [0.0, 0.0, 1.4]);
        keep_velocity(&mut f, o);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [1.0, 0.5, -0.2], "a pop up is the depenetration's");
        set_core(&mut f, o, ObjectCore::VELOCITY, [3.0, 0.0, 1.0]);
        keep_velocity(&mut f, o);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [3.0, 0.0, 1.0], "a push stands");
        note_velocity(o, None);
        set_core(&mut f, o, ObjectCore::VELOCITY, [0.0; 3]);
        keep_velocity(&mut f, o);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [0.0; 3], "a biped no step moved is not touched");
    }

    #[test]
    fn a_guided_drop_discards_only_its_passengers_fall_speed_and_position() {
        let (mut f, o) = standing(0.0);
        let fall = [0.0, 0.0, -0.65];
        let last = [1.0, 2.0, 46.32];
        note_velocity(o, Some(fall));
        note_placed(o, Some(last));
        mark_stepped_at(o, Some(fall), Some(last));
        mark_stepped(o + 1, Some(fall));
        set_core(&mut f, o, ObjectCore::VELOCITY, [0.0; 3]);
        forget_motion(o);
        assert_eq!(take_stepped_at(o), None);
        assert_eq!(take_stepped(o + 1), Some(fall));
        keep_velocity(&mut f, o);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [0.0; 3]);
    }

    #[test]
    fn a_host_with_no_root_motion_walks_the_biped_by_the_stick() {
        let (mut f, o) = standing(0.0);
        set_unit(&mut f, o, UnitPart::THROTTLE, [1.0, 0.0, 0.0]);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let m = motion(&f, o, &p);
        near(m.root_motion[0], WALK_SPEED / 30.0, 1e-6);
        assert_eq!(m.root_motion[1], 0.0);
        // No stick, no drive.
        set_unit(&mut f, o, UnitPart::THROTTLE, [0.0, 0.0, 0.0]);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        assert_eq!(motion(&f, o, &p).root_motion, [0.0; 3]);
    }

    #[test]
    fn a_playing_clip_without_root_motion_under_a_held_stick_is_named_and_does_not_move_the_biped() {
        let (mut f, o) = standing(0.0);
        f.player_info = Some(INFO);
        f.root = Some([0.0; 3]);
        set_unit(&mut f, o, UnitPart::THROTTLE, [1.0, 0.0, 0.0]);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        assert_eq!(motion(&f, o, &p).root_motion, [0.0; 3]);
        // A clip with motion keeps its own.
        f.root = Some([0.05, 0.0, 0.0]);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        assert_eq!(motion(&f, o, &p).root_motion, [0.05, 0.0, 0.0]);
    }

    /// A biped whose first animation channel plays a clip at a frame.
    fn playing(frame: f32) -> (Fake, u32) {
        let (mut f, o) = standing(0.0);
        set_core(&mut f, o, ObjectCore::ANIMATION_MANAGER, 0x300);
        let r = f.rec_mut(o);
        r.set_body_u32(0x300, 0x1234_0001);
        r.set_body_u32(0x304, 0x0003_0002);
        r.set_body_u8(0x312, 1);
        r.set_body_u32(0x31c, frame.to_bits());
        (f, o)
    }

    #[test]
    fn the_root_motion_is_the_playing_animations_sample() {
        let (mut f, o) = playing(15.0);
        f.sample = Some([0.05f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()]);
        let m = block_on(animation_root_motion(&mut f, o)).expect("a clip plays");
        assert_eq!(m, [0.05, 0.0, 0.0]);
        let call = f.sampled[0];
        assert_eq!(call, [f.body_addr(o) + 0x300, 0x0003_0002]);
        // The tick's root motion is the sample, not the stick's walk.
        f.root = None;
        set_unit(&mut f, o, UnitPart::THROTTLE, [1.0, 0.0, 0.0]);
        let channel_idle = {
            f.rec_mut(o).set_body_u8(0x312, 0);
            block_on(animation_root_motion(&mut f, o))
        };
        assert_eq!(channel_idle, None, "a channel that does not play carries no motion");
    }

    /// A second channel playing `clip`, and the manager's secondary weight.
    fn play_secondary(f: &mut Fake, o: u32, clip: u32, weight: f32) {
        let r = f.rec_mut(o);
        r.set_body_u32(0x320, 0x1234_0002);
        r.set_body_u32(0x324, clip);
        r.set_body_u8(0x332, 1);
        r.set_body_u32(0x33c, 15.0f32.to_bits());
        r.set_body_u32(0x300 + SECONDARY_WEIGHT, weight.to_bits());
    }

    #[test]
    fn two_playing_channels_blend_by_the_secondary_weight() {
        let (mut f, o) = playing(15.0);
        play_secondary(&mut f, o, 0x0004_0002, 0.25);
        f.samples.insert(0x0003_0002, [0.08f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits()]);
        f.samples.insert(0x0004_0002, [0.0f32.to_bits(), 0.04f32.to_bits(), 0.0f32.to_bits()]);
        let m = block_on(animation_root_motion(&mut f, o)).expect("clips play");
        near(m[0], 0.06, 1e-6);
        near(m[1], 0.01, 1e-6);
        assert_eq!(f.sampled.len(), 2);
        // Weight 1: the secondary alone.
        play_secondary(&mut f, o, 0x0004_0002, 1.0);
        let m = block_on(animation_root_motion(&mut f, o)).expect("clips play");
        near(m[0], 0.0, 1e-6);
        near(m[1], 0.04, 1e-6);
    }

    #[test]
    fn a_lone_playing_channel_carries_all_the_motion_whatever_the_weight() {
        let (mut f, o) = playing(15.0);
        play_secondary(&mut f, o, 0x0004_0002, 0.75);
        f.rec_mut(o).set_body_u8(0x312, 0);
        f.samples.insert(0x0004_0002, [0.03f32.to_bits(), 0, 0]);
        let m = block_on(animation_root_motion(&mut f, o)).expect("the secondary plays");
        near(m[0], 0.03, 1e-6);
        // The primary alone, with the secondary silent.
        f.rec_mut(o).set_body_u8(0x312, 1);
        f.rec_mut(o).set_body_u8(0x332, 0);
        f.samples.insert(0x0003_0002, [0.05f32.to_bits(), 0, 0]);
        let m = block_on(animation_root_motion(&mut f, o)).expect("the primary plays");
        near(m[0], 0.05, 1e-6);
    }

    #[test]
    fn a_nan_weight_reads_as_zero_the_primary_alone() {
        let (mut f, o) = playing(15.0);
        play_secondary(&mut f, o, 0x0004_0002, f32::NAN);
        f.samples.insert(0x0003_0002, [0.1f32.to_bits(), 0, 0]);
        f.samples.insert(0x0004_0002, [0.0f32.to_bits(), 0, 0]);
        let m = block_on(animation_root_motion(&mut f, o)).expect("clips play");
        near(m[0], 0.1, 1e-6);
    }

    #[test]
    fn a_step_that_leaves_no_ground_sets_the_airborne_bit_and_landing_clears_it() {
        let (mut f, o) = standing(0.0);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let before = motion(&f, o, &p);
        let up = Motion { ground_normal: None, ..before };
        // As a biped leaves a seat.
        set_part(&mut f, o, BipedPart::FLAGS, IN_THE_AIR);
        block_on(finish(&mut f, o, &p, &before, &up));
        assert_eq!(part(&f, o, BipedPart::FLAGS), UNIT_AIRBORNE | IN_THE_AIR);
        assert!(motion(&f, o, &p).unit_airborne);
        let down = Motion { ground_normal: Some([0.0, 0.0, 1.0]), ..before };
        block_on(finish(&mut f, o, &p, &before, &down));
        assert_eq!(part(&f, o, BipedPart::FLAGS), 0);
    }

    #[test]
    fn the_motion_reads_the_units_aim_and_its_melee_action_and_a_step_retimes_the_action() {
        let (mut f, o) = standing(0.0);
        set_unit(&mut f, o, UnitPart::AIM, [0.0, 1.0, 0.0]);
        set_unit(&mut f, o, UnitPart::DESIRED_AIM, [1.0, 0.0, 0.0]);
        // The action record at body `+0x400`.
        set_unit(&mut f, o, UnitPart::RECORD_OFFSET, 0x400);
        let p = Prepared::default();
        let m = motion(&f, o, &p);
        assert_eq!((m.aim, m.desired_aim), ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]), "the unit's aim, not the desired one");
        assert_eq!(m.melee, None, "no melee action runs");

        f.rec_mut(o).set_body_u32(0x404, 1 << MELEE_ACTION);
        for (at, v) in [(0x432, 0u8), (0x433, 6), (0x435, 20)] {
            f.rec_mut(o).set_body_u8(at, v);
        }
        let before = motion(&f, o, &p);
        assert_eq!(before.melee, Some(MeleeAction { tick: 0, strike: 6, length: 20 }));
        let after = Motion { melee: Some(MeleeAction { tick: 0, strike: 6, length: 15 }), ..before };
        block_on(finish(&mut f, o, &p, &before, &after));
        assert_eq!((f.rec(o).body_u8(0x433), f.rec(o).body_u8(0x435)), (6, 15), "the action runs on the step's timing");
        assert_eq!(f.rec(o).body_u8(0x432), 0, "the action's own count stays its own");
    }

    #[test]
    fn a_host_with_no_world_prepares_nothing() {
        let mut f = Fake::default();
        let o = f.biped();
        assert!(block_on(prepare(&mut f, o)).is_none());
        assert!(f.rays.is_empty());
    }

    #[test]
    fn a_standing_pill_has_one_floor_contact_and_a_crouched_one_is_shorter() {
        let (mut f, o) = standing(0.0001);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let pill = p.pill.expect("a bipd gives a pill");
        assert_eq!((pill.bottom[2], pill.top[2], pill.radius), (0.0001 + RADIUS, 0.0001 + 1.2, RADIUS));
        let c = p.contacts.expect("contacts");
        assert_eq!((c.points.len(), c.origin_z, c.reference), (1, 0.0001, [0.0, 0.0, 1.0]));
        assert_eq!((c.points[0].normal, c.points[0].ignored), ([0.0, 0.0, 1.0], false));
        near(c.points[0].height, 0.0, 1e-6);

        let crouched = pill_of(&bipd(), [0.0; 3], 1.0);
        near(crouched.top[2], 0.7, 1e-6);
        let half = pill_of(&bipd(), [0.0; 3], 0.5);
        near(half.top[2], 0.95, 1e-6);
    }

    #[test]
    fn a_pill_the_sweep_rested_a_little_above_the_floor_still_has_its_ground_contact() {
        // The sweep stops a pill up to `TOUCH` short of a surface, more than
        // the contact tolerance of `pill::TOUCH`: it must still stand.
        assert!(GROUND_MARGIN > TOUCH + pill::SKIN, "the probe reaches past where a sweep rests");
        let (mut f, o) = standing(TOUCH);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        let c = p.contacts.expect("contacts");
        assert_eq!(c.points.len(), 1, "a pill {TOUCH} above the floor stands on it");
        assert_eq!(c.points[0].normal, [0.0, 0.0, 1.0]);
        // Well above the margin it is in the air.
        let (mut f, o) = standing(2.0 * GROUND_MARGIN);
        let p = block_on(prepare(&mut f, o)).expect("the fake runs a move");
        assert!(p.contacts.expect("contacts").points.is_empty());
    }

    #[test]
    fn a_fall_lands_on_the_floor_and_leaves_its_speed_for_the_next_tick() {
        let (mut f, o) = standing(0.1);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        let before = motion(&f, o, &prepared);
        let after = Motion { velocity: [0.0, 0.0, -6.0], ..before };
        block_on(finish(&mut f, o, &prepared, &before, &after));
        let z = core(&f, o, ObjectCore::POSITION)[2];
        near(z, 0.0, 2e-3);
        assert!(z > 0.0, "it stops short of the floor, not in it");
        assert_eq!(core(&f, o, tail::SPEED), 6.0, "the fall speed is the landing");
        let v = core(&f, o, ObjectCore::VELOCITY);
        assert!(v[2] > -6.0 && v[2] <= 0.0, "the move cut the fall: {v:?}");

        // The next tick reads it as the landing and clears it.
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        let before = motion(&f, o, &prepared);
        assert_eq!(before.landing_speed, Some(6.0));
        let after = Motion { velocity: [0.0; 3], ..before };
        block_on(finish(&mut f, o, &prepared, &before, &after));
        assert_eq!(core(&f, o, tail::SPEED), 0.0);
    }

    #[test]
    fn a_biped_standing_on_the_ground_stays_put_with_no_velocity_into_it() {
        // The ground step presses a standing biped into the ground each tick
        // (the adhesion push, 0.31 here): the move meets the floor, so it
        // stays and its velocity is what it travelled, none.
        let start = pill::SKIN;
        let (mut f, o) = standing(start);
        for tick in 0..60 {
            let prepared = block_on(prepare(&mut f, o)).unwrap();
            let before = motion(&f, o, &prepared);
            let after = Motion { velocity: [0.0, 0.0, -0.31], ground_normal: Some([0.0, 0.0, 1.0]), ..before };
            block_on(finish(&mut f, o, &prepared, &before, &after));
            let z = core(&f, o, ObjectCore::POSITION)[2];
            assert!((z - start).abs() < 1e-3, "tick {tick}: z {z}");
            let v = core(&f, o, ObjectCore::VELOCITY);
            assert!(v[2].abs() < 1e-3, "tick {tick}: vertical velocity {}", v[2]);
        }
    }

    #[test]
    fn a_walk_over_two_ticks_keeps_its_velocity_moves_the_position_and_is_reported_as_a_slide() {
        // The step accelerates 0.15 a tick toward a walk, as the Halo 3
        // ground step does from rest; tick 2 must read what tick 1 left.
        let (mut f, o) = standing(pill::SKIN);
        f.boxes = Some(vec![([-50.0, -50.0, -1.0], [50.0, 50.0, 0.0])]);
        let mut seen = Vec::new();
        for _ in 0..2 {
            let prepared = block_on(prepare(&mut f, o)).unwrap();
            let before = motion(&f, o, &prepared);
            seen.push(before.velocity);
            let velocity = [0.0, before.velocity[1] + 0.15, -0.24];
            let after = Motion { velocity, ground_normal: Some([0.0, 0.0, 1.0]), ..before };
            block_on(finish(&mut f, o, &prepared, &before, &after));
        }
        assert_eq!(seen[0], [0.0; 3]);
        near(seen[1][1], 0.15, 1e-3);
        let slide = last_slide(o).expect("the pill moved the biped");
        near(slide.velocity_in[1], 0.30, 1e-3);
        near(slide.velocity_out[1], 0.30, 1e-3);
        near(slide.delta[1], 0.01, 1e-4);
        assert!(slide.hits.iter().all(|h| h.normal[2] > 0.9), "only the floor was met: {:?}", slide.hits);
        let p = core(&f, o, ObjectCore::POSITION);
        near(p[1], 0.15 / 30.0 + 0.30 / 30.0, 1e-3);
    }

    #[test]
    fn a_slide_hits_source_is_read_only_while_a_capture_holds_classifying() {
        let walk = |f: &mut Fake, o: u32| {
            let prepared = block_on(prepare(f, o)).unwrap();
            let before = motion(f, o, &prepared);
            let after = Motion { velocity: [0.0, 1.0, -0.24], ground_normal: Some([0.0, 0.0, 1.0]), ..before };
            block_on(finish(f, o, &prepared, &before, &after));
        };
        let (mut f, o) = standing(pill::SKIN);
        f.boxes = Some(vec![([-50.0, -50.0, -1.0], [50.0, 50.0, 0.0])]);
        walk(&mut f, o);
        assert_eq!(f.sourced, 0, "no capture: no ray call for a source");
        assert!(last_slide(o).expect("slid").hits.iter().all(|h| h.source.is_none()));
        {
            let _capture = Classifying::start();
            walk(&mut f, o);
        }
        assert!(f.sourced > 0, "a capture: the hits are classified");
        let slide = last_slide(o).expect("slid");
        assert!(!slide.hits.is_empty() && slide.hits.iter().all(|h| h.source == Some(HitSource::Structure)));
        let asked = f.sourced;
        walk(&mut f, o);
        assert_eq!(f.sourced, asked, "the capture is over: no more ray calls");
    }

    #[test]
    fn a_pill_rests_on_a_floor_only_the_ray_query_sees() {
        // Guardian's floors are instanced geometry: the sphere contact query
        // (`boxes`, here empty) finds none, the ray query (`floor`) does.
        // The press into the floor each tick must stop at it, not pass it.
        let (mut f, o) = standing(pill::SKIN);
        f.boxes = Some(Vec::new());
        for tick in 0..60 {
            let prepared = block_on(prepare(&mut f, o)).unwrap();
            let before = motion(&f, o, &prepared);
            let after = Motion { velocity: [0.0, 0.0, -0.24], ground_normal: Some([0.0, 0.0, 1.0]), ..before };
            block_on(finish(&mut f, o, &prepared, &before, &after));
            let z = core(&f, o, ObjectCore::POSITION)[2];
            assert!(z > -1e-3, "tick {tick}: the pill went through the floor to {z}");
        }
    }

    #[test]
    fn a_pill_that_starts_overlapping_is_pushed_out_before_it_moves() {
        // A trough: a floor and two walls 0.5 apart, a pill 0.6 wide with
        // its feet 0.05 into the floor and 0.05 into each wall.
        let (mut f, _o) = standing(0.0);
        f.boxes = Some(vec![
            ([-5.0, -5.0, -1.0], [5.0, 5.0, 0.0]),
            ([-1.25, -5.0, -1.0], [-0.25, 5.0, 3.0]),
            ([0.25, -5.0, -1.0], [1.25, 5.0, 3.0]),
        ]);
        let pill = Pill::upright([0.0, 0.0, -0.05], 1.5, RADIUS);
        let out = block_on(depenetrate(&mut f, &pill));
        assert!(!f.ray_reaches.is_empty());
        assert!(f.ray_reaches.iter().all(|&reach| reach == pill.radius));
        near(out.bottom[2], RADIUS, 1e-2);
        assert!(out.bottom[0].abs() <= 0.06, "the walls' pushes cancel or nearly: {:?}", out.bottom);
        // A one-sided wall pushes it along the wall's normal.
        f.boxes = Some(vec![([-5.0, -5.0, -1.0], [5.0, 5.0, 0.0]), ([0.25, -5.0, -1.0], [1.25, 5.0, 3.0])]);
        let out = block_on(depenetrate(&mut f, &pill));
        near(out.bottom[0], -0.05, 1e-2);
        near(out.bottom[2], RADIUS, 1e-2);
        // The slide starts from the pushed-out pill, so a move away along the
        // floor is not blocked by what the pill started in.
        let moved = block_on(slide(&mut f, &pill, [-0.1, 0.0, 0.0]));
        assert!(moved.pill.bottom[0] < -0.1, "{:?}", moved.pill.bottom);
        // A pill clear of everything is left where it is (away from the
        // wall, which a pill at x 0 still overlaps by 0.05).
        let clear = Pill::upright([-1.0, 0.0, 0.5], 1.5, RADIUS);
        assert_eq!(block_on(depenetrate(&mut f, &clear)), clear);
    }

    #[test]
    fn a_pill_on_flat_ground_walks_at_its_speed_and_keeps_its_walk_through_the_ground_touch() {
        // The step walks 3 a second and presses 0.24 into the floor each
        // tick; the sweep meets the floor at the start of every move.
        let (mut f, o) = standing(pill::SKIN);
        f.boxes = Some(vec![([-50.0, -50.0, -1.0], [50.0, 50.0, 0.0])]);
        for tick in 0..30 {
            let prepared = block_on(prepare(&mut f, o)).unwrap();
            let before = motion(&f, o, &prepared);
            let after = Motion { velocity: [0.0, 3.0, -0.24], ground_normal: Some([0.0, 0.0, 1.0]), ..before };
            block_on(finish(&mut f, o, &prepared, &before, &after));
            let v = core(&f, o, ObjectCore::VELOCITY);
            near(v[1], 3.0, 1e-3);
            assert!(v[2].abs() < 1e-3, "tick {tick}: the press into the floor is cut: {v:?}");
        }
        let p = core(&f, o, ObjectCore::POSITION);
        near(p[1], 3.0, 5e-3);
        assert!((p[2] - pill::SKIN).abs() < 1e-3, "it stayed on the floor: {}", p[2]);
    }

    #[test]
    fn a_biped_the_world_lifted_a_centimetre_since_its_step_is_put_back_where_the_step_left_it() {
        let rest = [3.0, 4.0, 3.4089];
        let (mut f, o) = standing(0.0);
        note_placed(o, Some(rest));
        // Havok's depenetration of the component, copied over the object.
        for lift in [0.014f32, 0.017, 0.02] {
            set_core(&mut f, o, ObjectCore::POSITION, [rest[0] - 0.003, rest[1] + 0.001, rest[2] + lift]);
            block_on(undo_lift(&mut f, o));
            assert_eq!(core(&f, o, ObjectCore::POSITION), rest, "a lift of {lift}");
            assert_eq!(f.placed.last(), Some(&(o, rest)), "the component goes with it");
        }
        // Lower, or a long way up (a platform, a teleport): left alone.
        set_core(&mut f, o, ObjectCore::POSITION, [rest[0], rest[1], rest[2] - 0.01]);
        block_on(undo_lift(&mut f, o));
        assert_eq!(core(&f, o, ObjectCore::POSITION)[2], rest[2] - 0.01);
        set_core(&mut f, o, ObjectCore::POSITION, [rest[0], rest[1], rest[2] + 0.5]);
        block_on(undo_lift(&mut f, o));
        assert_eq!(core(&f, o, ObjectCore::POSITION)[2], rest[2] + 0.5);
        // A biped no step has placed is not touched.
        note_placed(o, None);
        set_core(&mut f, o, ObjectCore::POSITION, [rest[0], rest[1], rest[2] + 0.01]);
        block_on(undo_lift(&mut f, o));
        assert_eq!(core(&f, o, ObjectCore::POSITION)[2], rest[2] + 0.01);
    }

    #[test]
    fn a_free_fall_moves_by_a_tick_of_the_velocity() {
        let (mut f, o) = standing(5.0);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        assert!(prepared.contacts.as_ref().unwrap().points.is_empty(), "nothing under the feet");
        let before = motion(&f, o, &prepared);
        let after = Motion { velocity: [3.0, 0.0, -3.0], ..before };
        block_on(finish(&mut f, o, &prepared, &before, &after));
        let p = core(&f, o, ObjectCore::POSITION);
        near(p[0], 0.1, 1e-6);
        near(p[2], 5.0 - 0.1, 1e-6);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [3.0, 0.0, -3.0], "nothing met: the velocity stands");
        assert_eq!(core(&f, o, tail::SPEED), 0.0);
    }

    #[test]
    fn the_steps_crouch_and_ground_normal_are_written_back() {
        let (mut f, o) = standing(5.0);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        let before = motion(&f, o, &prepared);
        let after = Motion { crouch: 0.25, ground_normal: Some([0.0, 0.6, 0.8]), ..before };
        block_on(finish(&mut f, o, &prepared, &before, &after));
        assert_eq!(unit(&f, o, UnitPart::CROUCH), 0.25);
        assert_eq!(part(&f, o, BipedPart::CONTACT_NORMAL), [0.0, 0.6, 0.8].map(f32::to_bits));
        let after = Motion { ground_normal: None, ..before };
        block_on(finish(&mut f, o, &prepared, &before, &after));
        assert_eq!(part(&f, o, BipedPart::CONTACT_NORMAL), [0; 3]);
    }

    #[test]
    fn the_crouch_request_follows_the_control_and_waits_for_head_room() {
        let (mut f, o) = standing(0.0);
        let held = |f: &Fake| motion(f, o, &Prepared::default()).crouch_held;
        block_on(crouch_request(&mut f, o));
        assert_eq!((held(&f), f.reshaped), (false, 0));
        set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, CROUCH_CONTROL);
        block_on(crouch_request(&mut f, o));
        block_on(crouch_request(&mut f, o));
        assert_eq!((held(&f), f.reshaped), (true, 1), "the shape is built once");
        // Let go under a ceiling lower than the biped stands: it stays down.
        set_unit(&mut f, o, UnitPart::CROUCH, 1.0);
        set_unit(&mut f, o, UnitPart::CONTROL_FLAGS, 0);
        f.boxes = Some(vec![([-5.0, -5.0, 1.2], [5.0, 5.0, 3.0])]);
        block_on(crouch_request(&mut f, o));
        assert!(held(&f), "no room to stand");
        f.boxes = Some(Vec::new());
        block_on(crouch_request(&mut f, o));
        assert_eq!((held(&f), f.reshaped), (false, 2));
    }

    #[test]
    fn a_hull_stops_a_walk_exactly_and_slides_along_it() {
        let mut f = Fake::default();
        // A wall: the box from x = 1 to 2.
        let planes = vec![
            [1.0, 0.0, 0.0, 2.0],
            [-1.0, 0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0, 5.0],
            [0.0, -1.0, 0.0, 5.0],
            [0.0, 0.0, 1.0, 5.0],
            [0.0, 0.0, -1.0, 5.0],
        ];
        f.hulls = Some(Arc::new(vec![Hull { planes }]));
        let pill = Pill::upright([0.0, 0.0, 0.0], 1.5, RADIUS);
        let moved = block_on(slide(&mut f, &pill, [1.0, 0.5, 0.0]));
        assert_eq!(moved.hits.len(), 1);
        assert_eq!(moved.hits[0].normal, [-1.0, 0.0, 0.0]);
        near(moved.pill.bottom[0], 1.0 - RADIUS, 2e-3);
        assert!(moved.pill.bottom[1] > 0.4, "the move went on along the wall: y {}", moved.pill.bottom[1]);
    }

    /// Two slopes that meet in a valley along y, a pill resting on both.
    fn valley() -> Arc<Vec<Hull>> {
        let d = 0.6 * RADIUS - RADIUS - pill::SKIN;
        Arc::new([0.8, -0.8].map(|x| Hull { planes: vec![[x, 0.0, 0.6, d]] }).to_vec())
    }

    #[test]
    fn a_pill_in_a_valley_goes_on_along_it() {
        let mut f = Fake::default();
        f.hulls = Some(valley());
        let pill = Pill::upright([0.0; 3], 1.5, RADIUS);
        let moved = block_on(slide(&mut f, &pill, [0.05, 1.0, -0.5]));
        let went = sub(moved.pill.bottom, pill.bottom);
        near(went[0], 0.0, 1e-2);
        near(went[1], 1.0, 1e-2);
        near(went[2], 0.0, 1e-2);
    }

    #[test]
    fn a_pill_caught_between_two_slopes_stands() {
        let stands = |rising: f32, hulls: Vec<Hull>| {
            let (mut f, o) = standing(0.0);
            f.floor = Some(-100.0);
            f.hulls = Some(Arc::new(hulls));
            set_core(&mut f, o, ObjectCore::VELOCITY, [0.0, 0.0, rising]);
            let found = block_on(prepare(&mut f, o)).expect("prepared").contacts.expect("contacts");
            found.points.iter().any(|c| c.normal == [0.0, 0.0, 1.0])
        };
        assert!(stands(0.0, valley().to_vec()));
        assert!(stands(0.02, valley().to_vec()), "settling is no jump");
        assert!(!stands(1.0, valley().to_vec()), "it jumps out");
        assert!(!stands(0.0, valley()[..1].to_vec()), "one slope lets it down");
    }

    #[test]
    fn a_fall_ends_between_two_slopes() {
        let landed_at = |hulls: Vec<Hull>| {
            let (mut f, o) = standing(0.0);
            f.floor = Some(-100.0);
            f.hulls = Some(Arc::new(hulls));
            set_core(&mut f, o, ObjectCore::VELOCITY, [0.0, 0.0, -0.5]);
            let prepared = block_on(prepare(&mut f, o)).expect("prepared");
            let before = motion(&f, o, &prepared);
            let falling = Motion { ground_normal: None, velocity: [0.0, 0.0, -0.5], ..before };
            block_on(finish(&mut f, o, &prepared, &before, &falling));
            core(&f, o, tail::SPEED)
        };
        near(landed_at(valley().to_vec()), 0.5, 1e-6);
        assert_eq!(landed_at(valley()[..1].to_vec()), 0.0, "it slides down one");
    }

    #[test]
    fn a_ray_surface_stops_a_move_where_the_spheres_surface_meets_it() {
        // The floor at 0 as a ray world: a pill 0.1 above it, moving down 0.4.
        let (mut f, _) = standing(0.1);
        let pill = Pill::upright([0.0, 0.0, 0.1], 1.5, RADIUS);
        let moved = block_on(slide(&mut f, &pill, [0.0, 0.0, -0.4]));
        assert_eq!(moved.hits.len(), 1);
        near(moved.pill.bottom[2], RADIUS, 1e-3);
        assert!(f.rays.iter().all(|(_, d)| d[2] < 0.0), "every ray went down");
    }

    /// A pill (feet at `origin`, 1.5 tall) moved by `delta` over the fake's
    /// boxes, with the sphere sweep on or off.
    fn slid_over(boxes: Vec<([f32; 3], [f32; 3])>, sweeps: bool, origin: [f32; 3], delta: [f32; 3]) -> pill::Moved {
        let mut f = Fake::default();
        // A floor far below, so the rays run and miss.
        f.floor = Some(-100.0);
        f.boxes = sweeps.then_some(boxes);
        block_on(slide(&mut f, &Pill::upright(origin, 1.5, RADIUS), delta))
    }

    #[test]
    fn a_short_sweep_bounds_its_query_and_still_meets_an_endpoint_corner() {
        let mut f = Fake::default();
        let step = 0.035;
        // A centre ray misses the corner. At the endpoint it lies within
        // TOUCH of the pill, so the volume probe must still see it.
        let lateral = RADIUS * 0.6;
        let x = step + ((RADIUS + TOUCH * 0.5).powi(2) - lateral * lateral).sqrt();
        f.boxes = Some(vec![([x, lateral, -1.0], [2.0, 2.0, 1.0])]);
        let hit = block_on(sweep_sphere(&mut f, [0.0; 3], [step, 0.0, 0.0], RADIUS)).unwrap();
        assert!(hit.fraction > 0.9 && hit.fraction <= 1.0);
        assert!(hit.normal[0] < -0.7 && hit.normal[1] < -0.5);
        near(f.sphere_radii[0], RADIUS + step + 2.0 * TOUCH, 1e-6);
        assert!(f.ray_reaches.iter().all(|&reach| reach == RADIUS + LOOK));
        assert!(f.sphere_radii.windows(2).all(|pair| pair[0] >= pair[1]));
    }

    #[test]
    fn a_long_sweep_caps_the_search_and_checks_the_last_short_step() {
        let mut f = Fake::default();
        f.boxes = Some(Vec::new());
        let delta = [2.0 * LOOK + 0.01, 0.0, 0.0];
        assert!(block_on(sweep_sphere(&mut f, [0.0; 3], delta, RADIUS)).is_none());
        assert_eq!(f.sphere_radii.len(), 4);
        near(f.sphere_radii[0], RADIUS + LOOK, 1e-6);
        near(f.sphere_radii[2], RADIUS + 0.01 + 2.0 * TOUCH, 1e-6);
        near(f.sphere_radii[3], RADIUS + 2.0 * TOUCH, 1e-6);
    }

    #[test]
    fn a_sphere_already_touching_a_wall_stops_the_search_before_the_rays() {
        let mut f = Fake::default();
        f.boxes = Some(vec![([RADIUS, -5.0, -5.0], [2.0, 5.0, 5.0])]);
        let pill = Pill::upright([0.0; 3], 1.5, RADIUS);
        let hit = block_on(nearest(&mut f, None, &pill, [1.0, 0.0, 0.0])).unwrap();
        assert_eq!(hit.fraction, 0.0);
        near(hit.normal[0], -1.0, 1e-6);
        assert!(f.rays.is_empty());
    }

    #[test]
    fn a_sweep_stops_at_a_corner_the_rays_miss() {
        // A wall from x = 1, its face from y = 0.2 on: the rays from the
        // spheres' centres along +x (y = 0) pass it by; the sphere's
        // surface (radius 0.3) meets its corner edge.
        let wall = vec![([1.0, 0.2, -5.0], [2.0, 5.0, 5.0])];
        let rays = slid_over(wall.clone(), false, [0.0; 3], [1.5, 0.0, 0.0]);
        assert!(rays.hits.is_empty(), "the rays miss the corner");
        near(rays.pill.bottom[0], 1.5, 1e-5);

        let swept = slid_over(wall, true, [0.0; 3], [1.5, 0.0, 0.0]);
        assert!(!swept.hits.is_empty(), "the sphere meets the corner");
        let n = swept.hits[0].normal;
        assert!(n[0] < -0.5 && n[1] < 0.0, "pushed back and off the wall: {n:?}");
        // It slides round the edge: past the wall's plane only once clear of
        // its face (the centre a radius off the corner).
        let b = swept.pill.bottom;
        assert!(b[0] < 1.0 || b[1] < 0.2 - RADIUS + 1e-3, "it did not pass into the wall: {b:?}");
        let corner = ((b[0] - 1.0).max(0.0).powi(2) + (0.2 - b[1]).max(0.0).powi(2)).sqrt();
        assert!(b[0] < 1.0 - RADIUS + 0.01 || corner >= RADIUS - 1e-3, "kept a radius off the corner: {b:?}");
        assert!(b[0] > 0.6, "and not stopped far short: {b:?}");
    }

    #[test]
    fn a_sweep_lands_on_a_ledge_edge_the_ray_down_misses() {
        // A ledge whose top (z = 0) ends at x = 1; the pill is 0.1 past the
        // edge, over nothing the ray below its centre can find.
        let ledge = vec![([-5.0, -5.0, -1.0], [1.0, 5.0, 0.0])];
        let rays = slid_over(ledge.clone(), false, [1.1, 0.0, 0.1], [0.0, 0.0, -0.3]);
        assert!(rays.hits.is_empty());
        near(rays.pill.bottom[2], 0.1 + RADIUS - 0.3, 1e-5);

        let swept = slid_over(ledge, true, [1.1, 0.0, 0.1], [0.0, 0.0, -0.3]);
        assert!(!swept.hits.is_empty(), "the sphere lands on the edge");
        let n = swept.hits[0].normal;
        assert!(n[2] > 0.8 && n[0] > 0.1, "a normal up and out from the edge: {n:?}");
        assert!(swept.pill.bottom[2] > 0.2, "it did not fall through: {}", swept.pill.bottom[2]);
    }

    #[test]
    fn a_sweep_does_not_stop_a_pill_walking_along_a_floor_it_touches() {
        let floor = vec![([-5.0, -5.0, -1.0], [5.0, 5.0, 0.0])];
        let moved = slid_over(floor, true, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!(moved.hits.is_empty(), "{:?}", moved.hits);
        near(moved.pill.bottom[0], 1.0, 1e-5);
    }

    #[test]
    fn a_walk_down_into_a_floor_it_rests_on_goes_on_along_it() {
        // A walk with gravity's pull: the floor takes the downward part and
        // the rest goes on. Clipping against a normal a float off unit left a
        // downward hair the sweep read as a move into the floor, stopping
        // every slide at fraction 0 (riverworld's spawn under halo3).
        for z in [0.0, 0.001, 0.0137, 0.31] {
            let floor = vec![([-5.0, -5.0, -1.0], [5.0, 5.0, z])];
            let origin = [0.3, -0.7, z + pill::SKIN];
            let moved = slid_over(floor, true, origin, [0.0004, -0.075, -0.0156]);
            assert!(moved.pill.bottom[1] - (origin[1] + RADIUS * 0.0) < -0.07, "z {z}: it went on: {:?} {:?}", moved.pill.bottom, moved.hits);
        }
    }

    #[test]
    fn a_host_that_sweeps_finds_a_ground_contact_under_an_edge() {
        let mut f = Fake::default();
        f.floor = Some(-100.0);
        f.boxes = Some(vec![([-5.0, -5.0, -1.0], [1.0, 5.0, 0.0])]);
        let pill = Pill::upright([1.1, 0.0, 0.0], 1.5, RADIUS);
        let contacts = block_on(contacts_of(&mut f, &pill, 0.05));
        assert_eq!(contacts.len(), 1);
        assert!(contacts[0].normal[2] > 0.8, "{:?}", contacts[0].normal);
    }

    /// A step that reads the motion, walks forward at 1 a second and writes
    /// it back.
    struct Walker;

    impl crate::steps::MovementStep for Walker {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
            true
        }
        fn step(&self, _: Kind, object: u32, host: &mut dyn StepHost) -> Step {
            let Some(mut m) = host.motion(object) else { return Step::Unported("no motion") };
            assert!(host.biped(object).is_some() && host.contacts(object).is_some());
            m.velocity = [m.forward[0], m.forward[1], 0.0];
            host.set_motion(object, &m);
            Step::Ran
        }
    }

    #[test]
    fn a_ran_step_moves_the_object_and_marks_it_for_the_post_update_once() {
        let (mut f, o) = standing(5.0);
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Walker));
        assert!(block_on(run(&mut f, &steps, MovementModel::Halo3, o, 0x1234, None)));
        let p = core(&f, o, ObjectCore::POSITION);
        near(p[1], 1.0 / 30.0, 1e-6);
        near(p[2], 5.0, 1e-6);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [0.0, 1.0, 0.0]);
        assert_eq!(take_stepped(o), Some([0.0, 1.0, 0.0]), "the post update is told, with the step's velocity");
        assert_eq!(take_stepped(o), None, "and only once");
    }

    #[test]
    fn a_phantom_before_or_after_a_registered_step_keeps_the_component_move() {
        use guest_layout::{datum::layout::DATA, points};

        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Walker));
        for before in [true, false] {
            let (mut f, o) = standing(5.0);
            set_core(&mut f, o, ObjectCore::PHYSICS, 0xe300_0005);
            set_core(&mut f, o, ObjectCore::PHYSICS_FLAGS, 0x40);
            f.put(points::PHYSICS_COMPONENTS.base, 0x1800);
            f.put(0x1800 + DATA, 0x2000);
            note_placed(o, Some([0.0, 0.0, 4.99]));
            note_velocity(o, Some([0.0; 3]));
            if before {
                set_part(&mut f, o, BipedPart::FLAGS, 0x80);
            }
            assert!(block_on(run(&mut f, &steps, MovementModel::Halo3, o, 0x1234, None)));
            assert_eq!(f.log.iter().any(|s| s.starts_with("clamp_velocity")), !before);
            if before {
                assert!(f.placed.is_empty(), "no correction or slide over the component's push");
            } else {
                let flags = part(&f, o, BipedPart::FLAGS);
                set_part(&mut f, o, BipedPart::FLAGS, flags | 0x80);
            }
            // bc5e0 copied a short vertical move. Both depenetration
            // corrections would reject it without the phantom mark.
            let mut position = core(&f, o, ObjectCore::POSITION);
            position[2] += 0.03;
            let velocity = [0.0, 0.0, 0.9];
            set_core(&mut f, o, ObjectCore::POSITION, position);
            set_core(&mut f, o, ObjectCore::VELOCITY, velocity);
            set_part(&mut f, o, BipedPart::CONTACT_NORMAL, [0, 0, 1.0f32.to_bits()]);
            set_core(&mut f, o, tail::SPEED, 2.0);
            block_on(crate::biped::post::update::post_update(&mut f, o));
            assert_eq!(part(&f, o, BipedPart::FLAGS) & 0x80, 0);
            assert_eq!(part(&f, o, BipedPart::CONTACT_NORMAL), [0; 3]);
            assert_eq!(core(&f, o, tail::SPEED), 0.0);
            assert_eq!(take_stepped(o), None);
            assert!(f.log.iter().all(|s| !s.starts_with("physics_step")));
            block_on(undo_lift(&mut f, o));
            keep_velocity(&mut f, o);
            assert_eq!(core(&f, o, ObjectCore::POSITION), position);
            assert_eq!(core(&f, o, ObjectCore::VELOCITY), velocity);
            // A tick without a force uses the registered step again.
            f.log.clear();
            assert!(block_on(run(&mut f, &steps, MovementModel::Halo3, o, 0x1234, None)));
            assert!(f.log.iter().any(|s| s.starts_with("clamp_velocity")));
            assert_eq!(take_stepped(o), Some([0.0, 1.0, 0.0]));
            note_placed(o, None);
            note_velocity(o, None);
            forget_slide(o);
        }
    }

    /// A step that moves the biped through the structure itself: it places
    /// it two units up and asks for no slide, and reads the definition.
    struct Placer;

    impl crate::steps::MovementStep for Placer {
        fn model(&self) -> MovementModel {
            MovementModel::Halo1
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
            true
        }
        fn step(&self, _: Kind, object: u32, host: &mut dyn StepHost) -> Step {
            let Some(mut m) = host.motion(object) else { return Step::Unported("no motion") };
            assert_eq!(host.definition(object), Some(0x1234));
            m.position[2] += 2.0;
            m.velocity = [0.0, 0.0, 60.0];
            m.placed = true;
            host.set_motion(object, &m);
            Step::Ran
        }
    }

    #[test]
    fn a_step_that_places_the_biped_is_not_slid() {
        let (mut f, o) = standing(5.0);
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Placer));
        assert!(block_on(run(&mut f, &steps, MovementModel::Halo1, o, 0x1234, None)));
        let p = core(&f, o, ObjectCore::POSITION);
        near(p[2], 7.0, 1e-6);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [0.0, 0.0, 60.0]);
        take_stepped(o);
    }

    /// A step that records whether the host asked it if it moves the biped
    /// by its root motion, and for which driver; it answers `answer`.
    struct AsksRoot {
        answer: bool,
        asked: std::sync::Mutex<Vec<bool>>,
    }

    impl crate::steps::MovementStep for AsksRoot {
        fn model(&self) -> MovementModel {
            MovementModel::Halo1
        }
        fn serves(&self, _: Kind) -> bool {
            true
        }
        fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
            true
        }
        fn step(&self, _: Kind, _: u32, _: &mut dyn StepHost) -> Step {
            Step::Ran
        }
        fn moves_by_root_motion(&self, _: u32, player: bool, _: &mut dyn StepHost) -> bool {
            self.asked.lock().unwrap().push(player);
            self.answer
        }
    }

    #[test]
    fn a_clip_with_no_root_motion_under_a_held_stick_is_the_steps_to_judge() {
        assert!(still_under_stick(Some([0.0; 3]), [1.0, 0.0, 0.0]));
        assert!(still_under_stick(Some([0.0; 3]), [0.0, -0.5, 0.0]), "a sidestep is a held stick");
        assert!(!still_under_stick(Some([0.0; 3]), [0.0; 3]), "no stick: nothing to move");
        assert!(!still_under_stick(Some([0.05, 0.0, 0.0]), [1.0, 0.0, 0.0]), "the clip carries motion");
        assert!(!still_under_stick(None, [1.0, 0.0, 0.0]), "no clip plays: the stick walks it");

        // The host asks the step only for a biped whose clip carries none
        // under a held stick, and says whether a player drives it: Halo 1
        // answers no for a player's biped, which its speeds move.
        let ask = |root: Option<[f32; 3]>, throttle: [f32; 3]| {
            let (mut f, o) = standing(0.0);
            f.root = root;
            set_unit(&mut f, o, UnitPart::THROTTLE, throttle);
            let step = Arc::new(AsksRoot { answer: false, asked: Default::default() });
            let mut steps = MovementSteps::default();
            steps.register(step.clone());
            assert!(block_on(run(&mut f, &steps, MovementModel::Halo1, o, 0x1234, None)));
            take_stepped(o);
            let asked = step.asked.lock().unwrap().clone();
            asked
        };
        assert_eq!(ask(Some([0.0; 3]), [1.0, 0.0, 0.0]), [false], "an actor's biped held by its clip");
        assert_eq!(ask(Some([0.05, 0.0, 0.0]), [1.0, 0.0, 0.0]), Vec::<bool>::new());
        assert_eq!(ask(Some([0.0; 3]), [0.0; 3]), Vec::<bool>::new());
    }

    /// A step that walks the biped 1 along +y in a tick, placed.
    struct Walks;

    impl crate::steps::MovementStep for Walks {
        fn model(&self) -> MovementModel {
            MovementModel::Halo1
        }
        fn needs_biped_ground(&self) -> bool {
            false
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
            true
        }
        fn step(&self, _: Kind, object: u32, host: &mut dyn StepHost) -> Step {
            let Some(mut m) = host.motion(object) else { return Step::Unported("no motion") };
            assert!(host.contacts(object).is_none());
            assert_eq!(m.ground_velocity, [0.0; 3]);
            m.position[1] += 1.0;
            m.velocity = [0.0, 30.0, 0.0];
            m.placed = true;
            host.set_motion(object, &m);
            Step::Ran
        }
    }

    #[test]
    fn the_object_clip_holds_the_solid_objects_for_its_queries_only() {
        let (mut f, o) = standing(pill::SKIN);
        f.boxes = Some(vec![([-50.0, -50.0, -1.0], [50.0, 50.0, 0.0])]);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        block_on(object_clip(&mut f, &prepared.pill.unwrap(), [0.0, 1.0, 0.0]));
        assert_eq!(f.solid, [true, false], "on for the slide and its classification, off after");
    }

    fn walks_into_a_wall(objects: bool) -> ([f32; 3], [f32; 3]) {
        let (mut f, o) = standing(pill::SKIN);
        f.ground = Some([3.0, 0.0, 0.0]);
        f.boxes = Some(vec![([-50.0, -50.0, -1.0], [50.0, 50.0, 0.0]), ([-5.0, 0.5, 0.0], [5.0, 5.0, 3.0])]);
        f.objects = objects;
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Walks));
        assert!(block_on(run(&mut f, &steps, MovementModel::Halo1, o, 0x1234, None)));
        take_stepped(o);
        (core(&f, o, ObjectCore::POSITION), core(&f, o, ObjectCore::VELOCITY))
    }

    #[test]
    fn a_placed_move_into_an_object_stops_at_it_but_one_into_the_structure_is_the_steps() {
        // The step placed the biped 1 along +y with an object 0.5 ahead:
        // Halo 2's character physics does not run, so the host stops it.
        let (p, v) = walks_into_a_wall(true);
        assert!(p[1] > 0.0 && p[1] < 0.5, "stopped at the object: {p:?}");
        assert!(v[1].abs() < 1e-3, "the velocity into it is gone: {v:?}");
        // The same wall as structure is the step's to have stopped: it
        // placed the biped where it meant to.
        let (p, v) = walks_into_a_wall(false);
        near(p[1], 1.0, 1e-5);
        assert_eq!(v, [0.0, 30.0, 0.0]);
    }

    #[test]
    fn a_step_that_finds_its_own_ground_is_told_of_an_object_under_the_feet() {
        let on = |objects: bool, z: f32, velocity: [f32; 3]| {
            let (mut f, o) = standing(z);
            f.boxes = Some(vec![([-50.0, -50.0, -1.0], [50.0, 50.0, 0.0])]);
            f.objects = objects;
            set_core(&mut f, o, ObjectCore::VELOCITY, velocity);
            let prepared = block_on(prepare_for_step(&mut f, o, false)).unwrap();
            assert_eq!(f.solid, [true, false], "solid for the footing's queries only");
            prepared.footing
        };
        let foot = on(true, pill::SKIN, [0.0; 3]).expect("a crate under the feet");
        near(foot.point[2], 0.0, 1e-4);
        near(foot.normal[2], 1.0, 1e-4);
        assert_eq!(foot.object, 7);
        assert_eq!(on(false, pill::SKIN, [0.0; 3]), None, "the structure is the step's own to find");
        assert_eq!(on(true, 0.3, [0.0; 3]), None, "above it, not falling");
        assert!(on(true, 0.3, [0.0, 0.0, -15.0]).is_some(), "a fall that reaches it this tick");
    }

    #[test]
    fn a_placed_biped_rides_a_machine_and_not_a_crate() {
        let ride = |machine: bool, top: f32, ground: [f32; 3]| {
            let (mut f, o) = standing(0.0);
            f.boxes = Some(vec![([-50.0, -50.0, -1.0], [50.0, 50.0, top])]);
            (f.objects, f.machine, f.ground) = (true, machine, Some(ground));
            f.floor = Some(top);
            let prepared = block_on(prepare_for_step(&mut f, o, false)).unwrap();
            assert!(prepared.footing.is_some());
            let p = core(&f, o, ObjectCore::POSITION);
            near(prepared.pill.unwrap().bottom[2] - RADIUS, p[2], 1e-5);
            p
        };
        let p = ride(true, 0.04, [0.3, 0.0, 1.2]);
        near(p[0], 0.01, 1e-4);
        near(p[2], 0.04, 5e-3);
        // Going down it is already lower, and the biped goes with it.
        let p = ride(true, -0.04, [0.0, 0.0, -1.2]);
        near(p[2], -0.04, 5e-3);
        assert_eq!(ride(false, 0.04, [0.3, 0.0, 1.2]), [0.0; 3]);
    }

    #[test]
    fn a_moved_biped_leaves_halo_2s_component_at_rest_and_the_post_update_the_steps_velocity() {
        // Havok's world step runs between the step and the post update: a
        // component left with a velocity would carry the biped on by it, and
        // the component transform `bc5e0` copy that over the step's.
        let (mut f, o) = standing(5.0);
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Placer));
        assert!(block_on(run(&mut f, &steps, MovementModel::Halo1, o, 0x1234, None)));
        assert!(f.log.contains(&format!("clamp_velocity({o:#x})")), "the component is handed a velocity: {:?}", f.log);
        assert_eq!(take_stepped(o), Some([0.0, 0.0, 60.0]), "the step's velocity, for the post update");
    }

    /// A step that stands the biped still on its ground: its velocity is the
    /// ground's.
    struct Rider;

    impl crate::steps::MovementStep for Rider {
        fn model(&self) -> MovementModel {
            MovementModel::Halo3
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
            true
        }
        fn step(&self, _: Kind, object: u32, host: &mut dyn StepHost) -> Step {
            let Some(mut m) = host.motion(object) else { return Step::Unported("no motion") };
            m.velocity = m.ground_velocity;
            host.set_motion(object, &m);
            Step::Ran
        }
    }

    #[test]
    fn a_biped_on_a_moving_object_is_carried_by_its_velocity() {
        let (mut f, o) = standing(5.0);
        f.ground = Some([3.0, 0.0, 0.0]);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        assert_eq!(prepared.ground_velocity, Some([3.0, 0.0, 0.0]));
        assert_eq!(motion(&f, o, &prepared).ground_velocity, [3.0, 0.0, 0.0]);

        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Rider));
        assert!(block_on(run(&mut f, &steps, MovementModel::Halo3, o, 0x1234, None)));
        let p = core(&f, o, ObjectCore::POSITION);
        near(p[0], 3.0 / 30.0, 1e-6);
        near(p[2], 5.0, 1e-6);
        assert_eq!(core(&f, o, ObjectCore::VELOCITY), [3.0, 0.0, 0.0]);
        take_stepped(o);
    }

    #[test]
    fn static_ground_and_a_zero_velocity_carry_nothing() {
        let (mut f, o) = standing(5.0);
        assert_eq!(block_on(prepare(&mut f, o)).unwrap().ground_velocity, None);
        f.ground = Some([0.0; 3]);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        assert_eq!(prepared.ground_velocity, None);
        assert_eq!(motion(&f, o, &prepared).ground_velocity, [0.0; 3]);
    }

    /// A step that asks the host for three things, then answers `answer`.
    struct Asker {
        answer: Step,
    }

    const ASKED: [crate::steps::Request; 3] = [
        crate::steps::Request::FallingDamage { scale: 0.25 },
        crate::steps::Request::ContactEffect { effect: 5, contact: 1 },
        crate::steps::Request::Remove,
    ];

    impl crate::steps::MovementStep for Asker {
        fn model(&self) -> MovementModel {
            MovementModel::Halo1
        }
        fn serves(&self, kind: Kind) -> bool {
            kind == Kind::Biped
        }
        fn claims(&self, _: sim_tags::formats::TagFormat) -> bool {
            true
        }
        fn step(&self, _: Kind, object: u32, host: &mut dyn StepHost) -> Step {
            let Some(m) = host.motion(object) else { return Step::Unported("no motion") };
            for r in ASKED {
                host.request(object, r);
            }
            host.set_motion(object, &m);
            self.answer
        }
    }

    #[test]
    fn a_steps_requests_are_carried_out_in_order_after_the_move_is_placed() {
        let (mut f, o) = standing(5.0);
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Asker { answer: Step::Ran }));
        assert!(block_on(run(&mut f, &steps, MovementModel::Halo1, o, 0x1234, None)));
        assert_eq!(f.placed.len(), 1);
        let carried: Vec<_> = ASKED.iter().map(|r| (o, *r, 1)).collect();
        assert_eq!(f.requested, carried, "each once, in the order asked, after the one place");
        take_stepped(o);
    }

    #[test]
    fn an_unported_step_has_nothing_carried_out() {
        let (mut f, o) = standing(5.0);
        let mut steps = MovementSteps::default();
        steps.register(Arc::new(Asker { answer: Step::Unported("asked, then gave up") }));
        // A test run panics on every gap (`H2_GAPS=panic`); nothing is carried out first.
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| block_on(run(&mut f, &steps, MovementModel::Halo1, o, 0x1234, None))));
        assert!(!ran.unwrap_or(false));
        assert!(f.requested.is_empty() && f.placed.is_empty());
        assert_eq!(take_stepped(o), None);
    }

    #[test]
    fn halo_2s_physics_component_is_moved_to_where_the_step_left_the_biped() {
        let (mut f, o) = standing(5.0);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        let before = motion(&f, o, &prepared);
        let after = Motion { velocity: [3.0, 0.0, -3.0], ..before };
        block_on(finish(&mut f, o, &prepared, &before, &after));
        let p = core(&f, o, ObjectCore::POSITION);
        assert_eq!(f.placed, vec![(o, p)], "once, at the position the body now has");
        near(p[0], 0.1, 1e-6);
    }

    #[test]
    fn the_motion_carries_the_control_record_and_a_turned_biped_keeps_its_turn() {
        let (mut f, o) = standing(5.0);
        set_unit(&mut f, o, UnitPart::THROTTLE, [0.5, -0.25, 0.0]);
        set_unit(&mut f, o, UnitPart::DESIRED_FACING, [0.0, 1.0, 0.0]);
        let prepared = block_on(prepare(&mut f, o)).unwrap();
        let before = motion(&f, o, &prepared);
        assert_eq!(before.throttle, [0.5, -0.25, 0.0]);
        assert_eq!(before.desired_facing, [0.0, 1.0, 0.0]);
        assert_eq!(before.position, core(&f, o, ObjectCore::POSITION));
        // Unchanged vectors are not written; changed ones are.
        block_on(finish(&mut f, o, &prepared, &before, &before));
        assert_eq!(core(&f, o, ObjectCore::FORWARD), before.forward);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let after = Motion { forward: [0.0, 1.0, 0.0], up: [0.0, -s, s], ..before };
        block_on(finish(&mut f, o, &prepared, &before, &after));
        assert_eq!(core(&f, o, ObjectCore::FORWARD), [0.0, 1.0, 0.0]);
        assert_eq!(core(&f, o, ObjectCore::UP), [0.0, -s, s]);
    }
}
