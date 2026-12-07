//! Halo 1's grenade release (docs/games/h1/physics.md, "Grenade throw"):
//! where a thrown grenade leaves the unit and the velocity it leaves with,
//! from `0x40320` (**E**), through `sim-objects`' launch seam
//! ([`sim_objects::grenade_steps::LaunchStep`]). The grenade itself, its
//! count and its projectile are Halo 2's.
//!
//! | Routine | Here |
//! |---|---|
//! | `0x44870`'s count byte (`dec byte [eax+ebx+0x2ce]` at `0x448f8`) | [`takes_count`] |
//! | `0x3e480`, a standing biped's head | [`head`] |
//! | `0x403b6..0x40506`, a player's grenade placed from the head | [`player_position`] |
//! | `0x4050f..0x4053d`, the launch velocity | [`velocity`] |
//! | `0x40541..0x40607`, a dropped grenade's share | [`dropped`] |
//! | `0x4060b..0x40648` with `0xc1ea0`, the velocity applied | [`applied`] |
//!
//! The release runs on the throw animation's key frame: Halo 1's unit
//! update (`0x41b40`) calls `0x40320` at `0x41d25`. The host plays the
//! converted animation and calls the step at that animation's release
//! event.

use std::sync::Arc;

use h1_contract::physics::biped::STANDING_CAMERA_HEIGHT;
use h1_contract::physics::entry::Read;
use h1_contract::physics::unit::GRENADE_VELOCITY;
use sim_objects::grenade_steps::{GrenadeStepHost, Launch, LaunchStep, Throwing, Unported};
use sim_objects::movement::MovementModel;
use sim_tags::formats::TagFormat;

use crate::H1Store;
use crate::biped::drive::TICK;
use crate::biped::orient::UP;
use crate::biped::vector::{cross, normalize};
use crate::physics::{ld, st};
use crate::store;

/// `0x1f0a78`, the `1.0` the head's crouch blend and the drop's share
/// subtract from.
pub const ONE: f32 = 1.0;

/// The host holds no `H1` store.
pub const NO_STORE: &str =
    "the host holds no H1 store for the grenade release (h1_sim::register registers it; docs/games/h1/physics.md, \"Grenade throw\")";
/// The thrower is not a Halo 1 object read in this map epoch.
pub const NO_ENTRY: &str =
    "the Halo 1 thrower's h1mv entry is not read (docs/games/h1/physics.md, \"Grenade throw\")";
/// The thrower's entry holds no words the release reads.
pub const NO_WORDS: &str = "the Halo 1 thrower's h1mv entry holds no biped part, unit grenade velocity or matg player information (docs/games/h1/physics.md, \"Grenade throw\")";
/// A player's unit that does not stand on its own: `0x3e480` reads the
/// head from a marker of its parent or its own (`0x3e515` on).
pub const NOT_STANDING: &str = "a Halo 1 player's grenade from a seated or limp unit: 0x3e480's marker head is not ported (docs/games/h1/physics.md, \"Grenade throw\")";

/// What the release reads of a unit's entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Words {
    /// Unit `+0x2c0`: the launch speed, world units a second.
    pub grenade_velocity: f32,
    /// Biped `+0x400`, `+0x404`: the standing and crouching camera heights.
    pub camera_heights: [f32; 2],
    /// `matg` player information `+0x68`: the grenade's offset from the
    /// head along the aim, the side and the up.
    pub origin: [f32; 3],
}

impl Words {
    /// The words of `read`; `None` without a biped part, the unit's word or
    /// the player information.
    pub fn of(read: &Read) -> Option<Words> {
        let b = read.biped.as_ref()?;
        Some(Words {
            grenade_velocity: read.unit.word(GRENADE_VELOCITY)?,
            camera_heights: [b.word(STANDING_CAMERA_HEIGHT)?, b.word(STANDING_CAMERA_HEIGHT + 4)?],
            origin: read.player.as_ref()?.grenade_origin,
        })
    }
}

/// `0x44870`: whether the throw takes one from the unit's count. A
/// player's unit with infinite grenades does not; an actor's never does
/// (its count byte is not touched when `+0x1a4` names one).
pub fn takes_count(player: bool, infinite: bool, actor: bool) -> bool {
    !(player && infinite) && !actor
}

/// `0x3e480`'s standing path (**E**, `0x3e4ea..0x3e50e`): a biped with no
/// parent, not limp, at `origin`: the head is the origin raised by the
/// camera height its crouch `c` blends, `((1 - c) hs + c hc) + z`.
pub fn head(origin: [f32; 3], crouch: f32, heights: [f32; 2]) -> [f32; 3] {
    let c = ld(crouch);
    let z = ((ld(ONE) - c) * ld(heights[0]) + c * ld(heights[1])) + ld(origin[2]);
    [origin[0], origin[1], st(z)]
}

/// `0x403b6..0x40506` (**E**): a player's grenade at `head` moved by the
/// player information's `origin` along the aim, the side and the up. The
/// side is `UP x aim` normalized (`0x11270`, `0x11120`), `UP` when that is
/// zero; the up is `aim x side`, written out at `0x40419` and normalized.
/// The register order is the routine's: x and y each keep one partial sum
/// on the stack across the three offsets, z is stored after each.
pub fn player_position(head: [f32; 3], aim: [f32; 3], origin: [f32; 3]) -> [f32; 3] {
    let mut side = cross(UP, aim);
    if normalize(&mut side) == 0.0 {
        side = UP;
    }
    let (a, s) = (aim.map(ld), side.map(ld));
    let mut up = [st(s[2] * a[1] - a[2] * s[1]), st(a[2] * s[0] - s[2] * a[0]), st(s[1] * a[0] - a[1] * s[0])];
    normalize(&mut up);
    let u = up.map(ld);
    let [kx, ky, kz] = origin.map(ld);
    // Along the aim: x stays on the stack, y and z are stored.
    let x = a[0] * kx + ld(head[0]);
    let y = st(a[1] * kx + ld(head[1]));
    let z = st(a[2] * kx + ld(head[2]));
    // Along the side: x and y stay on the stack, z is stored.
    let x = s[0] * ky + x;
    let y = s[1] * ky + ld(y);
    let z = st(s[2] * ky + ld(z));
    // Along the up.
    [st(u[0] * kz + x), st(u[1] * kz + y), st(u[2] * kz + ld(z))]
}

/// `0x4050f..0x4053d` (**E**): the launch velocity per tick, the unit's
/// grenade velocity times the tick (`0x1f0aac`, kept on the stack) along
/// the aim.
pub fn velocity(grenade_velocity: f32, aim: [f32; 3]) -> [f32; 3] {
    let s = ld(grenade_velocity) * ld(TICK);
    aim.map(|a| st(s * ld(a)))
}

/// `0x40541..0x40607` (**E**): a grenade released from a throw the unit
/// did not finish (the routine's second argument), at frame `frame` of
/// `frames` (unit `+0x23e`, `+0x240`). Under a full share the velocity
/// becomes `f v + (1 - f) r aim`, with `r` the random speed `0x11000`
/// draws between `0.02` and `0.0467` (`0x3ca3d70b`, `0x3d3f258c`), as the
/// register holds it; at a share of 1 or more `v` is kept.
pub fn dropped(v: [f32; 3], aim: [f32; 3], frame: i16, frames: i16, r: f64) -> [f32; 3] {
    // `fst` keeps the quotient on the stack: the test reads it unrounded.
    let q = f64::from(frame) / f64::from(frames);
    if q.partial_cmp(&ld(ONE)) != Some(std::cmp::Ordering::Less) {
        return v;
    }
    blend(v, aim, st(q), r)
}

/// `0x4058f..0x40607`: the drop's blend at share `f` (stored), `f v +
/// (1 - f) r aim`, the register order the routine's.
pub fn blend(v: [f32; 3], aim: [f32; 3], f: f32, r: f64) -> [f32; 3] {
    let ra = [r * ld(aim[0]), ld(st(r * ld(aim[1]))), ld(st(r * ld(aim[2])))];
    let fv = [ld(v[0]) * ld(f), ld(st(ld(v[1]) * ld(f))), ld(st(ld(v[2]) * ld(f)))];
    let g = ld(st(ld(ONE) - ld(f)));
    [st(ra[0] * g + fv[0]), st(ra[1] * g + fv[1]), st(ra[2] * g + fv[2])]
}

/// `0x11000`'s value for the drop: the draw `u` (0 to 1) scaled into
/// `0.02..0.0467`, `u (hi - lo) + lo` as the register holds it.
pub fn random_speed(u: f32) -> f64 {
    let (lo, hi) = (f32::from_bits(DROP_LOW), f32::from_bits(DROP_HIGH));
    ld(u) * (ld(hi) - ld(lo)) + ld(lo)
}

/// The drop's speed bounds `0x40580` pushes.
pub const DROP_LOW: u32 = 0x3ca3_d70b;
pub const DROP_HIGH: u32 = 0x3d3f_258c;

/// `0x4060b..0x40648` with `0xc1ea0` (**E**): the grenade's velocity
/// `current` moved to `v` by the stored difference, `current + (v -
/// current)`.
pub fn applied(current: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| st(ld(current[i]) + ld(st(ld(v[i]) - ld(current[i])))))
}

/// The release of a non-actor `thrower` with `words`: the player's grenade
/// placed from the head ([`None`] for a unit no player holds, which
/// `0x403a9` leaves where the hand put it), and the velocity applied over
/// the held one, per second; a release cut short blends the drop in with
/// the host's draw ([`random_speed`]). A player's unit that does not stand is
/// [`NOT_STANDING`].
pub fn release(words: &Words, thrower: &Throwing) -> Result<Launch, Unported> {
    let position = if thrower.player {
        if !thrower.standing {
            return Err(NOT_STANDING);
        }
        let h = head(thrower.origin, thrower.crouch, words.camera_heights);
        Some(player_position(h, thrower.aim, words.origin))
    } else {
        None
    };
    let mut v = velocity(words.grenade_velocity, thrower.aim);
    if let Some(d) = thrower.dropped.filter(|d| d.share < ONE) {
        v = blend(v, thrower.aim, d.share, random_speed(d.draw));
    }
    let held = thrower.held_velocity.map(|x| x * crate::host::TICK);
    let velocity = applied(held, v).map(|x| x / crate::host::TICK);
    Ok(Launch { position, velocity })
}

/// Halo 1's grenade release, for units whose definition is a converted
/// Halo 1 tag.
pub struct Halo1Launch;

impl LaunchStep for Halo1Launch {
    fn model(&self) -> MovementModel {
        MovementModel::Halo1
    }

    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo1
    }

    /// An actor's grenade keeps the host's release: its aim is the AI's
    /// (`0x162060`), and the live AI is Halo 2's.
    fn launch(&self, thrower: &Throwing, host: &mut dyn GrenadeStepHost) -> Result<Option<Launch>, Unported> {
        if thrower.actor {
            return Ok(None);
        }
        let read = entry(host, thrower.unit)?;
        let words = Words::of(&read).ok_or(NO_WORDS)?;
        release(&words, thrower).map(Some)
    }
}

/// `unit`'s entry from the host's `H1` store.
fn entry(host: &mut dyn GrenadeStepHost, unit: u32) -> Result<Arc<Read>, Unported> {
    let store = host.store(store::KIND).and_then(|s| s.as_any_mut()).and_then(|s| s.downcast_mut::<H1Store>());
    store.ok_or(NO_STORE)?.read_of(unit).ok_or(NO_ENTRY)
}

#[cfg(test)]
mod tests;
