//! The Grunt carry's game side (docs/extensions/game/vr-grunt-carry.md):
//! the right hand catches a living hostile Grunt by its harness, carries it
//! and throws it. The pure parts are `input_hands::hand_command` (who holds
//! what, from the admitted inputs) and `sim_objects::biped::carry` (where
//! the body goes); this module asks the sim and applies the answers.
//!
//! Each game tick, at its start (a `before` row that answers the tick, as
//! the noclip hold does):
//!
//! 1. hand aim's row of the previous tick admitted seat 0's inputs and
//!    handed them here with the rig heading and the retail camera
//!    ([`admit`]);
//! 2. the nearest eligible Grunt whose harness is within [`GRAB_RADIUS`]
//!    of the left grip is the command's proposed target; the authority
//!    resolves the command against [`SimWorld`] (generation, legality,
//!    reach, the eye-to-harness sweep);
//! 3. an accepted grab starts a carry, a release throws or drops it, a
//!    frozen hand holds the body, a cleared seat drops it;
//! 4. the carry steps against the sim ([`SimSpace`]: life, the swept
//!    body, ground) and its places are made with the game's own move
//!    (`object_set_position`, `0xb75a0`) and the body's velocity, then the
//!    tick runs.
//!
//! A row after the AI update (`after_row("ai")`) holds a suspended unit's
//! throttle at zero and its weapon requests clear, so a carried Grunt
//! neither walks nor starts an attack; its health, scripts, damage and a
//! grenade throw already started are untouched.
//!
//! The authority, the command source and the carries are host state: the
//! snapshot section saves them together.

use std::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "gpu")]
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use guest_layout::{DatumHandle, GuestMemory};
#[cfg(feature = "gpu")]
use guest_layout::MemFault;
use hooks::{Builder, Feature, Manifest, Registry};
use input_hands::hand_admit::Admitted;
#[cfg(feature = "gpu")]
use input_hands::grip_role::{Hand, Source};
use input_hands::hand_command::{Authority, Commands, Owner, Reach, Side, Target, World};
#[cfg(any(feature = "gpu", test))]
use input_hands::hand_command::{Cause, Outcome};
use ::vr_tuning::GruntThrow;
use sim_objects::biped::carry::{self, Carries, Effect, Throw, V};
#[cfg(any(feature = "gpu", test))]
use sim_objects::biped::carry::{Contact, Life, Space};

/// The feature's name (`H2_FEATURES=-grunt-carry` turns it off).
pub const FEATURE: &str = "grunt-carry";

/// How near the grip must be to a harness, world units (18 cm).
pub const GRAB_RADIUS: f32 = 0.18 / carry::METRES_PER_UNIT;
/// The body's half width for the sweep, world units (25 cm).
pub const BODY_RADIUS: f32 = 0.25 / carry::METRES_PER_UNIT;
/// Heights above the origin the body is swept at: the feet and the chest.
pub const SWEEP_HEIGHTS: [f32; 2] = [0.03, 0.3];

/// The harness point of each supported biped, by tag path: the offset
/// from the body's origin, world units. A biped not listed offers no grab.
/// The Grunt's is provisional until the live check in
/// docs/extensions/game/vr-grunt-carry.md ("Not verified") reads the
/// model's back marker.
pub const ANCHORS: &[(&str, V)] = &[("objects\\characters\\grunt\\grunt", [-0.06, 0.0, 0.32])];

/// A hostile's aim point above its origin, world units (about 0.6 m): the
/// chest the throw assist leans toward.
pub const CHEST: V = [0.0, 0.0, 0.2];

/// The carry machine's [`Throw`] from the tuning item's numbers.
pub fn throw_of(t: &GruntThrow) -> Throw {
    Throw {
        cap_mps: t.cap_mps,
        gain: t.gain,
        spin_gain: t.spin_gain,
        spin_cap: t.spin_cap,
        assist_cone_deg: t.assist_cone_deg,
        assist_strength: t.assist_strength,
        assist_max_deg: t.assist_max_deg,
        assist_range_m: t.assist_range_m,
    }
}

/// The unit part's fields the suspension writes (body offsets).
#[cfg(feature = "gpu")]
const UNIT_TEAM: u32 = 0x12c + 0x0c;
#[cfg(feature = "gpu")]
const UNIT_ACTOR: u32 = 0x12c;
const UNIT_CONTROL_FLAGS: u32 = 0x12c + 0x1c;
const UNIT_THROTTLE: u32 = 0x12c + 0x84;
/// Control flag bits 16..=25, 30, 31: the held weapons' requests.
const WEAPON_REQUESTS: u32 = 0x03ff_0000 | 1 << 30 | 1 << 31;
/// The object's velocity, world units a second.
#[cfg(feature = "gpu")]
const VELOCITY: u32 = 0x88;
/// The biped's movement state byte; 1 and 3 are airborne.
#[cfg(feature = "gpu")]
const MOVEMENT_STATE: u32 = 0x3dc;
/// Damage flags bit 2: the body is depleted (dead).
#[cfg(feature = "gpu")]
const DEAD: u16 = 1 << 2;

/// What hand aim handed over for one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Admit {
    pub tick: u64,
    pub adm: Admitted,
    /// The rig heading; `None` while hand aim is off (the hands are not
    /// placed in the world).
    pub rig: Option<f32>,
    /// The retail camera, the rig's origin in the world.
    pub camera: Option<V>,
}

/// The feature's host state.
#[derive(Default)]
struct State {
    admit: Option<Admit>,
    commands: Commands,
    authority: Authority,
    carries: Carries,
    /// Bipeds whose actor is held: no locomotion, no new attack.
    suspended: BTreeSet<u32>,
    /// The tick the row last ran on.
    ran: Option<u64>,
    /// The loaded map's tag paths by tag index.
    #[cfg(feature = "gpu")]
    names: Option<(String, HashMap<u32, String>)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

/// Hand aim's row hands over the tick's admitted inputs for seat 0.
pub fn admit(mut a: Admit) {
    // The right grip is a carry's only for a squeeze that began in reach of
    // a Grunt; one that began away is fire (`input_hands::grip_role`).
    let grabs = input_hands::headset::Headset::global().grabs(input_hands::grip_role::Hand::Right);
    a.adm.right_grip &= grabs;
    a.adm.right_tap &= grabs;
    with(|s| s.admit = Some(a));
}

/// A LOCAL point (recentred metres) in the world: the camera plus the
/// rig-turned offset at the gameplay scale.
pub fn hand_world(rig: f32, camera: V, local: [f32; 3]) -> V {
    let w = input_hands::hand_aim::to_world(rig, local);
    [0, 1, 2].map(|i| camera[i] + w[i] / carry::METRES_PER_UNIT)
}

/// The harness offset of the biped whose definition has tag path `name`.
pub fn anchor_of(name: &str) -> Option<V> {
    ANCHORS
        .iter()
        .find(|(n, _)| name.eq_ignore_ascii_case(n))
        .map(|(_, a)| *a)
}

/// One candidate biped as the sim holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub datum: u32,
    pub generation: u16,
    pub at: V,
    pub anchor: Option<V>,
    pub team: i16,
    pub alive: bool,
    /// Seated or otherwise attached.
    pub parented: bool,
    /// Driven by an actor (not a cinematic puppet or a player).
    pub actor: bool,
}

impl Candidate {
    /// Whether the player on `team` may grab it.
    pub fn eligible(&self, team: i16) -> bool {
        self.anchor.is_some()
            && self.alive
            && !self.parented
            && self.actor
            && self.team != team
            && self.team >= 0
    }

    pub fn harness(&self) -> Option<V> {
        self.anchor.map(|a| [0, 1, 2].map(|i| self.at[i] + a[i]))
    }
}

fn distance(a: V, b: V) -> f32 {
    (0..3)
        .map(|i| (a[i] - b[i]) * (a[i] - b[i]))
        .sum::<f32>()
        .sqrt()
}

/// The nearest eligible candidate whose harness is within
/// [`GRAB_RADIUS`] of `hand`; ties go to the lower datum.
pub fn propose(candidates: &[Candidate], team: i16, hand: V) -> Option<Target> {
    candidates
        .iter()
        .filter(|c| c.eligible(team))
        .filter_map(|c| Some((distance(c.harness()?, hand), c)))
        .filter(|(d, _)| *d <= GRAB_RADIUS)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.datum.cmp(&b.1.datum)))
        .map(|(_, c)| Target {
            datum: c.datum,
            generation: c.generation,
        })
}

/// The authority's view of the sim for one tick: the candidates read
/// before it resolves and the eye-to-harness sweep's answers.
pub struct SimWorld<'a> {
    pub campaign: bool,
    pub team: i16,
    pub rig: f32,
    pub camera: V,
    pub candidates: &'a [Candidate],
    /// Whether the line from the player's eye to a point is clear.
    pub clear: &'a dyn Fn(V) -> bool,
}

impl World for SimWorld<'_> {
    fn generation(&self, datum: u32) -> Option<u16> {
        self.candidates
            .iter()
            .find(|c| c.datum == datum)
            .map(|c| c.generation)
    }
    fn legal(&self, _: u8, side: Side, target: Target) -> Option<Owner> {
        let c = self.candidates.iter().find(|c| c.datum == target.datum)?;
        (self.campaign && side == Side::Right && c.eligible(self.team)).then_some(Owner::Biped)
    }
    fn reach(&self, _: u8, hand: [f32; 3], target: Target) -> Reach {
        let Some(h) = self
            .candidates
            .iter()
            .find(|c| c.datum == target.datum)
            .and_then(Candidate::harness)
        else {
            return Reach::TooFar;
        };
        if distance(hand_world(self.rig, self.camera, hand), h) > GRAB_RADIUS {
            return Reach::TooFar;
        }
        if (self.clear)(h) {
            Reach::Clear
        } else {
            Reach::Obstructed
        }
    }
}

/// What one tick decided, for the guest: the moves to make before the tick
/// and the actors to hold after the AI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub places: Vec<(u32, V, V)>,
    pub suspended: BTreeSet<u32>,
    pub effects: Vec<Effect>,
    /// Turns to make to a thrown body's facing, a rotation vector (radians,
    /// world frame), after the tick's places.
    pub tumbles: Vec<(u32, V)>,
    /// Bodies to stand upright (a tumble's landing).
    pub uprights: Vec<u32>,
    /// A haptic pulse on the right hand: the level (0 to 1) and its game
    /// ticks.
    pub pulse: Option<(f32, u32)>,
    #[cfg(any(feature = "gpu", test))]
    grunt_grip: bool,
    #[cfg(any(feature = "gpu", test))]
    grunt_held: bool,
}

/// One tick of the authority and the carries for seat 0: `admit` is what
/// hand aim admitted, `world` the sim's answers, `carrier` the player
/// unit's velocity (world units a second), `alive_on_foot` whether the
/// player can hold anything at all.
#[cfg(any(feature = "gpu", test))]
fn tick_once(
    s: &mut State,
    admit: &Admit,
    world: &SimWorld,
    space: &dyn Space,
    carrier: V,
    alive_on_foot: bool,
    tune: &GruntThrow,
) -> Plan {
    let mut effects = Vec::new();
    let mut pulse = None;
    if s.authority.expire_for(&[Owner::Biped], admit.tick, 0, Side::Left).is_some() {
        s.carries.drop_seat(0);
    }
    let hand_pos = crate::hand_aim_glue::right_hand_usable(admit.adm.hands).map(|h| h.grip.p);
    let proposed = hand_pos.filter(|_| alive_on_foot).and_then(|p| {
        propose(
            world.candidates,
            world.team,
            hand_world(world.rig, world.camera, p),
        )
    });
    if !alive_on_foot {
        s.authority.clear_seat(admit.tick, 0, Cause::Death);
        s.carries.drop_seat(0);
    }
    let cmd = s.commands.make_side(Side::Right, 0, admit.tick, &admit.adm, proposed);
    let mut frozen = !cmd.valid;
    for rec in s.authority.resolve_for(&[Owner::Biped], &[cmd], world) {
        match rec.outcome {
            Outcome::Accepted {
                owner: Owner::Biped,
                target: Some(t),
            } => {
                if let Some(c) = world.candidates.iter().find(|c| c.datum == t.datum)
                    && let Some(anchor) = c.anchor
                {
                    pulse = Some((tune.pulse_grab, tune.pulse_ticks));
                    effects.extend(s.carries.grab(
                        admit.tick,
                        0,
                        t.datum,
                        t.generation,
                        anchor,
                        c.at,
                    ));
                }
            }
            Outcome::Released {
                velocity,
                spin,
                gentle,
                target,
            } => {
                let hand = input_hands::hand_aim::to_world(world.rig, velocity);
                let spin = input_hands::hand_aim::to_world(world.rig, spin);
                let held = target.map(|t| t.datum);
                // Hostile bodies the assist may lean toward, in datum order.
                let mut aims: Vec<(u32, V)> = world
                    .candidates
                    .iter()
                    .filter(|c| {
                        c.alive
                            && c.actor
                            && !c.parented
                            && c.team >= 0
                            && c.team != world.team
                            && Some(c.datum) != held
                    })
                    .map(|c| (c.datum, [0, 1, 2].map(|i| c.at[i] + CHEST[i])))
                    .collect();
                aims.sort_by_key(|(d, _)| *d);
                let aims: Vec<V> = aims.into_iter().map(|(_, p)| p).collect();
                if s.carries
                    .release_with(0, hand, spin, carrier, gentle, &throw_of(tune), &aims)
                    .is_some()
                    && !gentle
                {
                    pulse = Some((tune.pulse_release, tune.pulse_ticks));
                }
            }
            Outcome::Frozen => frozen = true,
            Outcome::Cleared(_) => {
                s.carries.drop_seat(0);
            }
            _ => {}
        }
    }
    let grip = (!frozen)
        .then(|| cmd.pose.metres())
        .map(|p| hand_world(world.rig, world.camera, p));
    effects.extend(
        s.carries
            .step(space, &|seat| if seat == 0 { grip } else { None }),
    );
    let mut plan = Plan::default();
    for e in &effects {
        match *e {
            Effect::Suspend { biped } => {
                s.suspended.insert(biped);
            }
            Effect::Place {
                biped,
                at,
                velocity,
            }
            | Effect::Land {
                biped,
                at,
                velocity,
            } => {
                plan.places.push((biped, at, velocity));
            }
            Effect::Tumble { biped, turn } => plan.tumbles.push((biped, turn)),
            Effect::Upright { biped } => plan.uprights.push(biped),
            Effect::Resume { biped } | Effect::Corpse { biped } | Effect::Gone { biped } => {
                s.suspended.remove(&biped);
            }
        }
    }
    plan.suspended = s.suspended.clone();
    plan.effects = effects;
    plan.pulse = pulse;
    let owner = s.authority.owner(0, Side::Right);
    plan.grunt_held = s.carries.held_by(0).is_some();
    plan.grunt_grip = owner == Owner::Free
        && cmd.valid
        && proposed.is_some_and(|target| {
            world.legal(0, Side::Right, target) == Some(Owner::Biped)
                && world.reach(0, cmd.pose.metres(), target) == Reach::Clear
        });
    plan
}

/// The snapshot section: the command source, the authority, the
/// suspended actors and the carries, together.
#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    commands: Commands,
    authority: Authority,
    suspended: Vec<u32>,
    carries: Vec<u8>,
}

fn save() -> Vec<u8> {
    with(|s| {
        let saved = Saved {
            commands: s.commands,
            authority: s.authority.clone(),
            suspended: s.suspended.iter().copied().collect(),
            carries: s.carries.save(),
        };
        serde_json::to_vec(&saved).unwrap_or_default()
    })
}

fn load(bytes: &[u8]) -> Result<(), String> {
    let saved: Saved = serde_json::from_slice(bytes).map_err(|e| format!("grunt carry: {e}"))?;
    let carries = Carries::load(&saved.carries).ok_or("grunt carry: the carries do not read")?;
    with(|s| {
        s.commands = saved.commands;
        s.authority = saved.authority;
        s.suspended = saved.suspended.into_iter().collect();
        s.carries = carries;
        s.ran = None;
        s.admit = None;
    });
    Ok(())
}

// The guest side.

/// The live object `handle`'s header salt, kind and body address.
fn object(m: &dyn GuestMemory, handle: u32) -> Option<(u16, u8, u32)> {
    let h = guest_layout::view::objects::array(m)
        .ok()??
        .get(m, DatumHandle::from_raw(handle)?)
        .ok()??;
    let body = h.body(m).ok().filter(|b| *b != 0)?;
    Some((h.salt(m).ok()?, h.kind(m).ok()?, body))
}

#[cfg(feature = "gpu")]
fn vec3(m: &dyn GuestMemory, at: u32) -> Result<V, MemFault> {
    Ok([m.f32(at)?, m.f32(at + 4)?, m.f32(at + 8)?])
}

#[cfg(feature = "gpu")]
fn dead(m: &dyn GuestMemory, body: u32) -> bool {
    let health = m
        .f32(body + guest_layout::object::Object::HEALTH.offset)
        .unwrap_or(0.0);
    let flags = m
        .u16(body + guest_layout::object::Object::DAMAGE_FLAGS.offset)
        .unwrap_or(DEAD);
    flags & DEAD != 0 || !(health > 0.0)
}

/// The tag path of definition `def` on the loaded map.
#[cfg(feature = "gpu")]
pub(crate) fn tag_name<'a>(
    names: &'a mut Option<(String, HashMap<u32, String>)>,
    m: &dyn GuestMemory,
    def: u32,
) -> Option<&'a str> {
    let map = crate::health::loaded_map_name(m).ok()?;
    if names.as_ref().is_none_or(|(n, _)| *n != map) {
        let table = crate::native_map::open(&map)
            .map(|(map, _)| {
                map.tags()
                    .iter()
                    .filter_map(|t| Some((t.id.0 & 0xffff, t.name.clone()?)))
                    .collect()
            })
            .unwrap_or_default();
        *names = Some((map, table));
    }
    names.as_ref()?.1.get(&(def & 0xffff)).map(String::as_str)
}

/// The bipeds near `around` (within `radius_m`) as candidates: the grab
/// reads the ones in reach, the throw assist the hostile ones farther out.
#[cfg(feature = "gpu")]
fn candidates(
    m: &dyn GuestMemory,
    names: &mut Option<(String, HashMap<u32, String>)>,
    around: V,
    radius_m: f32,
    keep: &BTreeSet<u32>,
) -> Vec<Candidate> {
    let Ok(Some(objects)) = guest_layout::view::objects::array(m) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Ok(live) = objects.live(m, 2048) else {
        return out;
    };
    for (handle, h) in live {
        if h.kind(m).ok() != Some(guest_layout::view::objects::BIPED) {
            continue;
        }
        let Ok(body) = h.body(m) else { continue };
        if body == 0 {
            continue;
        }
        let Ok(at) = vec3(m, body + guest_layout::object::Object::POSITION.offset) else {
            continue;
        };
        if distance(at, around) > radius_m / carry::METRES_PER_UNIT && !keep.contains(&handle.0) {
            continue;
        }
        let def = m
            .u32(body + guest_layout::object::Object::DEFINITION.offset)
            .unwrap_or(u32::MAX);
        let anchor = tag_name(names, m, def).and_then(anchor_of);
        out.push(Candidate {
            datum: handle.0,
            generation: handle.salt(),
            at,
            anchor,
            team: m.u16(body + UNIT_TEAM).map(|t| t as i16).unwrap_or(-1),
            alive: !dead(m, body),
            parented: m
                .u32(body + guest_layout::object::Object::PARENT.offset)
                .is_ok_and(|p| p != u32::MAX),
            actor: m.u32(body + UNIT_ACTOR).is_ok_and(|a| a != u32::MAX),
        });
    }
    out
}

/// The sim's answers to the carry, from guest memory and the collision
/// queries.
#[cfg(feature = "gpu")]
struct SimSpace<'a, 'm> {
    m: std::cell::RefCell<&'a mut runtime::ffi::MemoryGuard<'m>>,
    gravity: f32,
    player: u32,
}

#[cfg(feature = "gpu")]
impl SimSpace<'_, '_> {
    /// The cast from `from` to `to` ignoring the biped and the player:
    /// the fraction and the plane's normal.
    fn cast(&self, biped: u32, from: V, to: V) -> Option<(f32, Option<V>)> {
        use sim_collision_bridge::queries::query;
        use sim_collision::{CollisionWorld, EPOCH};
        static WORLD: std::sync::OnceLock<CollisionWorld> = std::sync::OnceLock::new();
        let mut m = self.m.borrow_mut();
        if m.has_trap() {
            return None;
        }
        let world = WORLD.get_or_init(|| CollisionWorld::new(&EPOCH));
        let flags = m.u32(crate::aim_hit::RAY_MASK).ok()?;
        let delta = [0, 1, 2].map(|i| to[i] - from[i]);
        let hit = query::trace(
            &mut ***m,
            world,
            from.map(f32::to_bits),
            delta.map(f32::to_bits),
            flags,
            [biped & 0xffff, self.player & 0xffff],
        )
        .ok()?;
        if hit.hit_type == 0 {
            return Some((1.0, None));
        }
        let normal = hit.plane.map(|p| {
            [
                f32::from_bits(p[0]),
                f32::from_bits(p[1]),
                f32::from_bits(p[2]),
            ]
        });
        Some((f32::from_bits(hit.fraction).clamp(0.0, 1.0), normal))
    }
}

#[cfg(feature = "gpu")]
impl Space for SimSpace<'_, '_> {
    fn life(&self, biped: u32) -> Life {
        let m = self.m.borrow();
        match object(&***m, biped) {
            None => Life::Gone,
            Some((_, _, body)) if dead(&***m, body) => Life::Dead,
            Some(_) => Life::Alive,
        }
    }
    fn sweep(&self, biped: u32, from: V, to: V) -> Contact {
        let d = [0, 1, 2].map(|i| to[i] - from[i]);
        let len = d.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !(len > 1e-6) {
            return Contact {
                at: from,
                normal: None,
            };
        }
        // Lead the rays by the body's radius so it stops short of the
        // surface; a declined cast holds the body where it is.
        let lead = [0, 1, 2].map(|i| d[i] / len * BODY_RADIUS);
        let mut best = (1.0f32, None);
        for h in SWEEP_HEIGHTS {
            let a = [from[0], from[1], from[2] + h];
            let b = [to[0] + lead[0], to[1] + lead[1], to[2] + h + lead[2]];
            let Some((f, n)) = self.cast(biped, a, b) else {
                return Contact {
                    at: from,
                    normal: None,
                };
            };
            let f = (f * (len + BODY_RADIUS) - BODY_RADIUS).max(0.0) / len;
            if f < best.0 || (n.is_some() && best.1.is_none() && f <= best.0) {
                best = (f.min(1.0), n.filter(|_| f < 1.0));
            }
        }
        Contact {
            at: [0, 1, 2].map(|i| from[i] + d[i] * best.0),
            normal: best.1,
        }
    }
    fn grounded(&self, biped: u32) -> bool {
        let m = self.m.borrow();
        object(&***m, biped)
            .is_some_and(|(_, _, body)| !matches!(m.u8(body + MOVEMENT_STATE), Ok(1 | 3) | Err(_)))
    }
    fn gravity(&self) -> f32 {
        self.gravity
    }
}

/// `[51e9c4]` points at the physics constants; gravity is their first
/// (the projectile step's host reads it the same way).
#[cfg(feature = "gpu")]
const GRAVITY_OWNER: u32 = 0x0051_e9c4;
const OBJECT_SET_POSITION: u32 = 0x000b_75a0;
/// The guest functions the row's answer calls.
const GUEST_CALLS: &[u32] = &[OBJECT_SET_POSITION, guest_layout::points::GAME_TICK.base];

/// The row's body before the tick: what to move. `None` when nothing is
/// carried and nothing was admitted.
#[cfg(feature = "gpu")]
fn before_tick(m: &mut runtime::ffi::MemoryGuard<'_>) -> Option<Plan> {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(State::default);
    let pad = input_hands::headset::Headset::global();
    let Some(tick) = crate::coop_players::game_tick(&**m).map(u64::from) else {
        pad.set_near(Source::Grunt, Hand::Right, false);
        if !s.carries.is_empty() || s.ran.is_some() {
            let names = s.names.take();
            *s = State {
                names,
                ..State::default()
            };
        }
        return None;
    };
    if s.ran.is_some_and(|t| tick < t) {
        // A restored tick: holds go, the next grab needs a fresh press.
        crate::hand_authority::lend(s, |s| (&mut s.commands, &mut s.authority), |s| {
            s.authority.clear_all(tick, Cause::Level);
            s.commands.clear();
        });
        s.carries.clear();
        s.suspended.clear();
    }
    if s.ran == Some(tick) {
        return None;
    }
    s.ran = Some(tick);
    let admit = s
        .admit
        .take()
        .filter(|a| a.rig.is_some() && a.camera.is_some());
    if admit.is_none() && s.carries.is_empty() {
        pad.set_near(Source::Grunt, Hand::Right, false);
        return None;
    }
    let pc = crate::touch_glue::record(&**m, 0);
    let player = pc
        .and_then(|pc| m.u32(pc + crate::touch_glue::PC_UNIT).ok())
        .unwrap_or(u32::MAX);
    let player_body = object(&**m, player).map(|(_, _, b)| b);
    let on_foot = pc.is_some()
        && crate::touch_glue::context(&**m, 0).seat == input::touch_layout::Seat::OnFoot
        && player_body.is_some_and(|b| !dead(&**m, b));
    let team = player_body
        .and_then(|b| m.u16(b + UNIT_TEAM).ok())
        .map_or(-1, |t| t as i16);
    let carrier = player_body
        .and_then(|b| vec3(&**m, b + VELOCITY).ok())
        .unwrap_or([0.0; 3]);
    let eye = crate::weapon_origin::eye(&**m, DatumHandle(player))
        .ok()
        .flatten();
    let gravity = m
        .u32(GRAVITY_OWNER)
        .and_then(|a| m.f32(a))
        .ok()
        .filter(|g| g.is_finite())
        .unwrap_or(0.0);
    let campaign = crate::coop_players::is_campaign(&**m);
    // With no admitted input (the headset gone, hand aim off) the carry
    // still runs: the hand is frozen, then released gently.
    let admit = admit.unwrap_or(Admit {
        tick,
        ..Admit::default()
    });
    let (rig, camera) = (admit.rig.unwrap_or(0.0), admit.camera.unwrap_or([0.0; 3]));
    let keep: BTreeSet<u32> = s.carries.iter().map(|c| c.biped).collect();
    let tune = vr_tuning::get().grunt_throw;
    let radius = tune.assist_range_m.max(2.0);
    let cands = candidates(&**m, &mut s.names, camera, radius, &keep);
    let space = SimSpace {
        m: std::cell::RefCell::new(m),
        gravity,
        player,
    };
    let clear = |to: V| {
        let Some(from) = eye else { return false };
        // The harness itself is not an obstruction: stop just short of it.
        let d = [0, 1, 2].map(|i| to[i] - from[i]);
        let short = [0, 1, 2].map(|i| from[i] + d[i] * 0.95);
        space
            .cast(u32::MAX, from, short)
            .is_some_and(|(f, _)| f >= 1.0)
    };
    let world = SimWorld {
        campaign,
        team,
        rig,
        camera,
        candidates: &cands,
        clear: &clear,
    };
    let admit = Admit { tick, ..admit };
    let plan = crate::hand_authority::lend(s, |s| (&mut s.commands, &mut s.authority), |s| {
        tick_once(s, &admit, &world, &space, carrier, on_foot, &tune)
    });
    pad.set_near(Source::Grunt, Hand::Right, plan.grunt_grip || plan.grunt_held);
    if let Some((level, ticks)) = plan.pulse {
        pad.pulse_right(level, ticks, timeline::host_clock::Instant::now());
    }
    Some(plan)
}

/// The places made before the tick, then the tick.
#[cfg(feature = "gpu")]
async fn place_and_tick(
    cx: guest_layout::entry::Cx,
    places: Vec<(u32, V, V)>,
    tumbles: Vec<(u32, V)>,
    uprights: Vec<u32>,
    scratch: u32,
    reentry: Arc<std::sync::atomic::AtomicBool>,
) -> Result<guest_layout::entry::Ret, guest_layout::entry::EntryError> {
    use guest_layout::entry::{GuestCall, Ret};
    use std::sync::atomic::Ordering;
    for (biped, at, velocity) in places {
        cx.write(|m| {
            for (i, c) in at.iter().enumerate() {
                m.set_f32(scratch + 4 * i as u32, *c)?;
            }
            Ok::<_, MemFault>(())
        })?;
        cx.call(
            GuestCall::new(OBJECT_SET_POSITION)
                .eax(scratch)
                .ecx(0)
                .edx(0)
                .args([biped, 0, 0]),
        )
        .await?;
        cx.write(|m| {
            let Some((_, _, body)) = object(m, biped) else {
                return Ok(());
            };
            for (i, c) in velocity.iter().enumerate() {
                m.set_f32(body + VELOCITY + 4 * i as u32, *c)?;
            }
            Ok::<_, MemFault>(())
        })?;
    }
    cx.write(|m| {
        for &(biped, turn) in &tumbles {
            if let Some((_, _, body)) = object(m, biped) {
                tumble(m, body, turn)?;
            }
        }
        for &biped in &uprights {
            if let Some((_, _, body)) = object(m, biped) {
                upright(m, body)?;
            }
        }
        Ok::<_, MemFault>(())
    })?;
    reentry.store(true, Ordering::SeqCst);
    let r = cx
        .call(GuestCall::new(guest_layout::points::GAME_TICK.base))
        .await;
    reentry.store(false, Ordering::SeqCst);
    r?;
    Ok(Ret::new(0, 0))
}

/// Turns the body's facing (forward and up vectors) by `turn`, a rotation
/// vector in the world frame, and keeps both unit length.
#[cfg(feature = "gpu")]
fn tumble(m: &mut dyn GuestMemory, body: u32, turn: V) -> Result<(), MemFault> {
    let at = |field: u32| body + field;
    let (f, u) = (
        guest_layout::object::Object::FORWARD.offset,
        guest_layout::object::Object::UP.offset,
    );
    let forward = renormalised(carry::rotate(vec3(m, at(f))?, turn));
    let up = renormalised(carry::rotate(vec3(m, at(u))?, turn));
    write_vec3(m, at(f), forward)?;
    write_vec3(m, at(u), up)
}

/// Stands the body up: up is world up, forward its old heading flattened
/// (a body upside down keeps the heading it last had along the floor).
#[cfg(feature = "gpu")]
fn upright(m: &mut dyn GuestMemory, body: u32) -> Result<(), MemFault> {
    let (f, u) = (
        guest_layout::object::Object::FORWARD.offset,
        guest_layout::object::Object::UP.offset,
    );
    let forward = vec3(m, body + f)?;
    let flat = [forward[0], forward[1], 0.0];
    let flat = if flat[0] * flat[0] + flat[1] * flat[1] > 1e-6 {
        renormalised(flat)
    } else {
        [1.0, 0.0, 0.0]
    };
    write_vec3(m, body + f, flat)?;
    write_vec3(m, body + u, [0.0, 0.0, 1.0])
}

#[cfg(feature = "gpu")]
fn renormalised(v: V) -> V {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-9 { v.map(|c| c / l) } else { [0.0, 0.0, 1.0] }
}

#[cfg(feature = "gpu")]
fn write_vec3(m: &mut dyn GuestMemory, at: u32, v: V) -> Result<(), MemFault> {
    for (i, c) in v.iter().enumerate() {
        m.set_f32(at + 4 * i as u32, *c)?;
    }
    Ok(())
}

/// After the AI update: the suspended units walk nowhere and request no
/// weapon.
fn hold_actors(m: &mut dyn GuestMemory, suspended: &BTreeSet<u32>) {
    for &biped in suspended {
        let Some((_, _, body)) = object(m, biped) else {
            continue;
        };
        for i in 0..3 {
            let _ = m.set_f32(body + UNIT_THROTTLE + 4 * i, 0.0);
        }
        if let Ok(f) = m.u32(body + UNIT_CONTROL_FLAGS)
            && f & WEAPON_REQUESTS != 0
        {
            let _ = m.set_u32(body + UNIT_CONTROL_FLAGS, f & !WEAPON_REQUESTS);
        }
    }
}

/// The carries' state for `vr.rig`-style reads and tests: datum to the
/// body's origin.
pub fn carried() -> BTreeMap<u32, V> {
    with(|s| s.carries.iter().map(|c| (c.biped, c.at)).collect())
}

/// The tick hooks.
pub struct GruntCarryGlue;

impl Feature for GruntCarryGlue {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "Catch and throw a living Grunt with the right hand in the headset",
        )
        .doc("docs/extensions/game/vr-grunt-carry.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        let scratch = b.guest_alloc(0x10, runtime::guest::Permissions::RW)?;
        let reentry = Arc::new(std::sync::atomic::AtomicBool::new(false));
        b.tick()
            .before("carry a grunt: the hand's moves", move |call| {
                #[cfg(feature = "gpu")]
                {
                    use std::sync::atomic::Ordering;
                    if reentry.load(Ordering::SeqCst) {
                        return Ok(hooks::TickFlow::Continue);
                    }
                    let plan = {
                        let mut m = call.ctx.memory();
                        before_tick(&mut m)
                    };
                    let Some(plan) = plan.filter(|p| !p.places.is_empty()) else {
                        return Ok(hooks::TickFlow::Continue);
                    };
                    let reentry = Arc::clone(&reentry);
                    call.answer_async(move |cx| -> guest_layout::entry::EntryFuture {
                        Box::pin(place_and_tick(cx, plan.places, plan.tumbles, plan.uprights, scratch, reentry))
                    })
                }
                #[cfg(not(feature = "gpu"))]
                {
                    let _ = (&call, &reentry, scratch);
                    Ok(hooks::TickFlow::Continue)
                }
            })
            // Last, inside the noclip hold, the Forge body's park and the
            // editor bots' host: their moves land first and the carry's
            // place is what the tick starts from. Inside sim-metrics too: its
            // seed and drill words are written before the carry's re-entered
            // tick, and its tally sees the tick as the harness gave it.
            .last()
            .after_feature(crate::sim_glue::FEATURE)
            .after_feature(crate::cheats::FEATURE)
            .after_feature(crate::feature_ids::FORGE)
            .after_feature(crate::editor_bots::host::FEATURE);
        b.tick()
            .after("carry a grunt: hold the carried actors", move |call| {
                let suspended = with(|s| s.suspended.clone());
                if suspended.is_empty() {
                    return Ok(());
                }
                let rt = Arc::clone(call.ctx.runtime());
                let mut m = rt.memory();
                hold_actors(&mut *m, &suspended);
                Ok(())
            })
            .after_row("ai");
        b.snapshot(hooks::SnapshotPolicy::section(save, |bytes, _| load(bytes)));
        Ok(())
    }
}

/// Adds the Grunt carry to `registry`.
pub fn install(registry: &mut Registry) -> anyhow::Result<bool> {
    let added = registry
        .add(&GruntCarryGlue)
        .map_err(|e| anyhow::anyhow!("grunt carry: {e}"))?;
    if !added {
        logging::info!(target: "grunt_carry", "off (H2_FEATURES)");
    }
    Ok(added)
}

#[cfg(test)]
mod tests;
