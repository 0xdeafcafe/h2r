//! A unit's or script line's sound follows its object: the tick's update of
//! the owner callback `0x18c250` and its body `0x18c3b0`
//! (docs/engine/sim-sound/sound-instances.md, "Owners").
//!
//! Each tick, for each sound whose owner is an object, retail's walk calls
//! the callback with the object, the sound's tag, the marker payload the
//! start kept (`Attach`) and the sound's source. It re-places the source:
//!
//! | Source word | Written from |
//! |---|---|
//! | 3 to 5, position | the payload's position through the object's marker node (`0xb8bd0`, `0x142570`) |
//! | 6, forward | the payload's forward turned by the node, packed 11 bits an axis (`0x188dd0`) |
//! | 7 to 9, velocity | the object's root velocity (`0xba1d0`, `sim_objects::transforms::root_velocity`) |
//! | 10, 11, BSP location | the root object's location; a unit with a custom animation, or a machine's cell, re-find it |
//! | 0, byte 3 low nibble | the space (`0x18d4b0`): world 1 becomes 0 for a local player's own unit |
//!
//! It answers false, so the sound ends with reason 3, when the object is
//! gone or hidden (`0xbadc0`, `0xb9ce0`), the sound's class holds no
//! sounds for it, or the root's BSP location is empty. A class whose
//! playback row flags bit 0 is then placed at the environment's vector
//! turned about its axis (`0x18c284` on), for a script line with no
//! object as well.
//!
//! Left as guest calls: the root velocity's rigid body velocity
//! `0x1d09d0` (the physics world's), the BSP location `0x11bed0` (itself a
//! Rust hook), and the machine's cell lookups `0x125360`, `0x249e20`,
//! `0x249e60`. The arithmetic is `f32` in retail's
//! order; the sine and cosine run on [`X87`].
//!
//! The update runs before the table's step ([`run`] per sound, from the
//! sound phase); the step applies the answers in slot order through
//! `OwnerHost::place`, so a sound found gone ends at its turn.

use engine::sim_anim::facial::custom_state;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::points::OBJECTS;
use guest_layout::{GuestMemory, MemFault};
use sim_core::det::X87;
use sim_sound::instances::{Attach, FPU_CONTROL, SourceParams, TagIndex};

use super::guest_tags;
use super::levels::class_row;
use super::listeners::camera_mode;
use super::units::object_of_types;

const NONE: u32 = u32::MAX;

const BSP_LOCATION: u32 = 0x0011_bed0;
const LISTENER_ROW: u32 = 0x0012_5360;
const MACHINE_CELL: u32 = 0x0024_9e20;
const MACHINE_LINK: u32 = 0x0024_9e60;

/// With the root velocity's rigid body callees (`0x1d09d0`; `0x1d0ad0` is
/// never asked, the angular output being null).
pub const GUEST_CALLS: &[u32] =
    &[sim_objects::transforms::addr::RIGID_LINEAR, BSP_LOCATION, LISTENER_ROW, MACHINE_CELL, MACHINE_LINK];

/// Scratch below the entry `ESP`: the velocity, the location and the point.
const FRAME: u32 = 0x40;
const AT_VELOCITY: u32 = 0x00;
const AT_LOCATION: u32 = 0x10;
const AT_POINT: u32 = 0x20;

/// `[0x4e0348]`: the structure BSP.
const STRUCTURE: u32 = 0x004e_0348;
/// `[0x4e8c20] + 0xc`: the four local users' player handles.
const USERS: u32 = 0x004e_8c20;
/// `[0x4e8c24] + 0x44`: the player rows, `0x21c` bytes, the unit at `+0x2c`.
const PLAYERS: u32 = 0x004e_8c24;
/// `[0x51ebd4]`: the sound gestalt; `+4` the playback rows, `0x38` bytes.
const GESTALT: u32 = 0x0051_ebd4;
/// `0x45dbc0`, `0x45dbcc`, `0x45de28`, `0x45de2c`: 1, -1 and the packing
/// scales of the forward's axes.
const ONE: u32 = 0x0045_dbc0;
const MINUS_ONE: u32 = 0x0045_dbcc;
const PACK_Z: u32 = 0x0045_de28;
const PACK_XY: u32 = 0x0045_de2c;
/// `[0x4687a4]`, `[0x4687a8]`, `[0x4687b0]`: the environment's velocity,
/// position and axis vectors (each a pointer).
const ENV_VELOCITY: u32 = 0x0046_87a4;
const ENV_POSITION: u32 = 0x0046_87a8;
const ENV_AXIS: u32 = 0x0046_87b0;

/// What the update found for a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// The callback answered false.
    Gone,
    /// The sound's source after the callback.
    Moved(SourceParams),
}

/// The sound the update runs for.
#[derive(Clone, Copy, Debug)]
pub struct Job {
    pub tag: TagIndex,
    /// The owner's object; `None` for a script line with no speaker.
    pub object: Option<u32>,
    pub attach: Option<Attach>,
    pub source: SourceParams,
}

fn f(m: &dyn GuestMemory, at: u32) -> Result<f32, MemFault> {
    m.f32(at)
}

fn put_f(src: &mut SourceParams, word: usize, v: f32) {
    src.0[word] = v.to_bits();
}

/// `[[0x4e0300] + 0x44] + 12 * (object & 0xffff)`: the object's header.
fn header(m: &dyn GuestMemory, object: u32) -> Result<u32, MemFault> {
    let headers = m.u32(m.u32(OBJECTS.base)?.wrapping_add(0x44))?;
    Ok(headers.wrapping_add((object & 0xffff).wrapping_mul(12)))
}

/// The header's object data (`+8`).
fn data(m: &dyn GuestMemory, object: u32) -> Result<u32, MemFault> {
    m.u32(header(m, object)?.wrapping_add(8))
}

/// Parents are followed at most this far; retail loops until the chain ends.
const CHAIN: usize = 4096;

/// `0xb9ce0(object)`: the object or an ancestor is hidden (header `+2` bit
/// 4) or its data's `+4` bit 0 is set.
fn hidden(m: &dyn GuestMemory, object: u32) -> Result<bool, MemFault> {
    let mut at = object;
    for _ in 0..CHAIN {
        let h = header(m, at)?;
        let d = m.u32(h.wrapping_add(8))?;
        if m.u8(h.wrapping_add(2))? & 0x10 != 0 || m.u8(d.wrapping_add(4))? & 1 != 0 {
            return Ok(true);
        }
        at = m.u32(d.wrapping_add(0x14))?;
        if at == NONE {
            return Ok(false);
        }
    }
    Ok(false)
}

/// The last object of `object`'s parent chain (`0xba300`'s walk).
fn root(m: &dyn GuestMemory, object: u32) -> Result<u32, MemFault> {
    let mut at = object;
    for _ in 0..CHAIN {
        let parent = m.u32(data(m, at)?.wrapping_add(0x14))?;
        if parent == NONE {
            break;
        }
        at = parent;
    }
    Ok(at)
}

/// `0xbafb0(object, candidate)`: `candidate` is `object` or one of its
/// ancestors.
fn in_chain(m: &dyn GuestMemory, object: u32, candidate: u32) -> Result<bool, MemFault> {
    if candidate == NONE || object == NONE {
        return Ok(false);
    }
    let mut at = object;
    for _ in 0..CHAIN {
        if at == candidate {
            return Ok(true);
        }
        let parent = m.u32(data(m, at)?.wrapping_add(0x14))?;
        if parent == NONE {
            return Ok(false);
        }
        at = parent;
    }
    Ok(false)
}

/// `0x142570`: the point through the node's matrix: scaled when the node's
/// scale is not 1, turned by the rows, moved by the translation.
pub fn transform(p: [f32; 3], node: &[f32; 13], one: f32) -> [f32; 3] {
    let [mut x, mut y, mut z] = p;
    if node[0] != one {
        x *= node[0];
        y *= node[0];
        z *= node[0];
    }
    [
        ((node[7] * z + node[4] * y) + node[1] * x) + node[10],
        ((node[8] * z + node[5] * y) + node[2] * x) + node[11],
        ((node[9] * z + node[6] * y) + node[3] * x) + node[12],
    ]
}

/// The same without the scale and the translation: a direction.
pub fn turn(v: [f32; 3], node: &[f32; 13]) -> [f32; 3] {
    let [x, y, z] = v;
    [
        (node[7] * z + node[4] * y) + node[1] * x,
        (node[8] * z + node[5] * y) + node[2] * x,
        (node[9] * z + node[6] * y) + node[3] * x,
    ]
}

/// `fistp` under the game's control word: to nearest, ties to even; the
/// indefinite integer for a NaN or a value out of range.
fn fistp(x: f32) -> i32 {
    if x.is_nan() || x.abs() >= 2_147_483_648.0 {
        i32::MIN
    } else {
        x.round_ties_even() as i32
    }
}

/// `0x188dd0`: a unit vector in 11 bits an axis, z highest. `minus_one` and
/// `one` clamp each axis; `scale_z` and `scale_xy` are the image's.
pub fn pack(v: [f32; 3], minus_one: f32, one: f32, scale_z: f32, scale_xy: f32) -> u32 {
    let clamp = |a: f32| if minus_one > a { minus_one } else if a > one { one } else { a };
    let z = fistp((clamp(v[2]) - minus_one) * scale_z) as u32;
    let y = fistp((clamp(v[1]) - minus_one) * scale_xy) as u32;
    let x = fistp((clamp(v[0]) - minus_one) * scale_xy) as u32;
    (((z << 11) | y) << 11) | x
}

/// `0x18d4f0` on a world space of 1: the unit of a local player (a first or
/// third person camera) that is the object or holds it makes it 0.
fn local_space(m: &dyn GuestMemory, object: u32, space: u8) -> Result<u8, MemFault> {
    if space != 1 {
        return Ok(space);
    }
    let users = m.u32(USERS)?;
    for user in 0..4u32 {
        let handle = m.u32(users.wrapping_add(0xc + 4 * user))?;
        if handle == NONE || (1u32 << camera_mode(m, user)?) & 3 == 0 {
            continue;
        }
        let rows = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
        let unit = m.u32(rows.wrapping_add((handle & 0xffff).wrapping_mul(0x21c)).wrapping_add(0x2c))?;
        if unit == NONE {
            continue;
        }
        if in_chain(m, object, unit)? || in_chain(m, unit, object)? {
            return Ok(0);
        }
    }
    Ok(space)
}

/// `0x18d4b0(tag, space, object)`: a tag whose flags bit 2 is set keeps its
/// space; any other takes [`local_space`].
fn space_of(m: &dyn GuestMemory, tag: TagIndex, object: u32, space: u8) -> Result<u8, MemFault> {
    if m.u8(guest_tags::definition(m, tag.0)?)? & 4 != 0 {
        return Ok(space);
    }
    local_space(m, object, space)
}

/// What `0x18c3b0` finds before its guest calls.
struct First {
    /// The sound's object data's flags, the object's type byte.
    kind: u8,
    /// The root object's BSP location.
    location: [u32; 2],
    /// The unit's or machine's own cell, found by a guest call.
    machine: Option<u32>,
}

/// `0x18c3b0` to the point where it calls the guest: the checks that end
/// the sound, then the position, the forward and the space. `None` ends
/// the sound.
fn first(m: &dyn GuestMemory, job: &Job, object: u32, src: &mut SourceParams) -> Result<Option<First>, MemFault> {
    let body = object_of_types(m, object, u32::MAX)?;
    if body == 0 || hidden(m, object)? {
        return Ok(None);
    }
    if (m.u8(body.wrapping_add(0x10a))? >> 2) & 1 != 0 {
        let class = i32::from(m.u8(guest_tags::definition(m, job.tag.0)?.wrapping_add(2))? as i8);
        if (m.u16(class_row(m, class)?.wrapping_add(0xa))? >> 11) & 1 != 0 {
            return Ok(None);
        }
    }
    let top = data(m, root(m, object)?)?;
    let location = [m.u32(top.wrapping_add(0x28))?, m.u32(top.wrapping_add(0x2c))?];
    if location[1] as u16 == 0xffff {
        return Ok(None);
    }
    let kind = m.u8(header(m, object)?.wrapping_add(3))?;
    let mut machine = None;
    if let Some(attach) = job.attach {
        // `0xb8bd0(object, node)`: the node's matrix in the object's block.
        let node = if attach.node == 0xff { 0 } else { u32::from(attach.node) };
        let matrix = body.wrapping_add(i32::from(m.u16(body.wrapping_add(0x116))? as i16) as u32).wrapping_add(node.wrapping_mul(0x34));
        let mut node = [0f32; 13];
        for (i, v) in node.iter_mut().enumerate() {
            *v = f(m, matrix.wrapping_add(4 * i as u32))?;
        }
        let bits = |w: [u32; 3]| w.map(f32::from_bits);
        let position = transform(bits(attach.position), &node, f(m, ONE)?);
        for (i, v) in position.into_iter().enumerate() {
            put_f(src, 3 + i, v);
        }
        let forward = turn(bits(attach.forward), &node);
        src.0[6] = pack(forward, f(m, MINUS_ONE)?, f(m, ONE)?, f(m, PACK_Z)?, f(m, PACK_XY)?);
        if kind == 7 {
            machine = Some(body);
        }
    }
    Ok(Some(First { kind, location, machine }))
}

/// The sound's playback row (`[0x51ebd4] + 4`, `0x38` bytes a row, the
/// tag's word `+6`).
fn playback_row(m: &dyn GuestMemory, tag: TagIndex) -> Result<u32, MemFault> {
    let def = guest_tags::definition(m, tag.0)?;
    let row = i32::from(m.u16(def.wrapping_add(6))? as i16);
    Ok(m.u32(m.u32(GESTALT)?.wrapping_add(4))?.wrapping_add((row.wrapping_mul(0x38)) as u32))
}

/// `0x18c284` on: a class whose playback row flags (`+0x28`) bit 0 is
/// placed at the environment's position, its velocity the environment's,
/// the position turned about the axis by the row's angle (`+0x2c`).
fn environment(m: &dyn GuestMemory, tag: TagIndex, src: &mut SourceParams) -> Result<(), MemFault> {
    let row = playback_row(m, tag)?;
    if m.u8(row.wrapping_add(0x28))? & 1 == 0 {
        return Ok(());
    }
    src.0[0] |= 1;
    let (velocity, position) = (m.u32(ENV_VELOCITY)?, m.u32(ENV_POSITION)?);
    for i in 0..3u32 {
        src.0[7 + i as usize] = m.u32(velocity.wrapping_add(4 * i))?;
        src.0[3 + i as usize] = m.u32(position.wrapping_add(4 * i))?;
    }
    let angle = m.u32(row.wrapping_add(0x2c))?;
    let x = X87::new(FPU_CONTROL);
    let sin = f32::from_bits(x.store32(x.sin(x.load32(angle))));
    let cos = f32::from_bits(x.store32(x.cos(x.load32(angle))));
    let axis = m.u32(ENV_AXIS)?;
    let a = [f(m, axis)?, f(m, axis.wrapping_add(4))?, f(m, axis.wrapping_add(8))?];
    let p = [f32::from_bits(src.0[3]), f32::from_bits(src.0[4]), f32::from_bits(src.0[5])];
    let cx = (a[1] * p[2] - p[1] * a[2]) * sin;
    let cy = (p[0] * a[2] - a[0] * p[2]) * sin;
    let cz = (p[1] * a[0] - p[0] * a[1]) * sin;
    put_f(src, 3, p[0] * cos + cx);
    put_f(src, 4, p[1] * cos + cy);
    put_f(src, 5, cz + cos * p[2]);
    Ok(())
}

/// The sound placed for this tick: `0x18c250`.
pub async fn run(cx: &Cx, job: &Job) -> Result<Placed, EntryError> {
    let mut src = job.source;
    if let Some(object) = job.object {
        let found = cx.read(|m| first(m, job, object, &mut src))?;
        let Some(found) = found else { return Ok(Placed::Gone) };
        if job.attach.is_some() {
            let base = cx.entry().esp.wrapping_sub(FRAME);
            let (velocity, location, point) = (base.wrapping_add(AT_VELOCITY), base.wrapping_add(AT_LOCATION), base.wrapping_add(AT_POINT));
            cx.write(|m| -> Result<(), MemFault> {
                for i in 0..3u32 {
                    m.set_u32(velocity.wrapping_add(4 * i), src.0[7 + i as usize])?;
                    m.set_u32(point.wrapping_add(4 * i), src.0[3 + i as usize])?;
                }
                m.set_u32(location, found.location[0])?;
                m.set_u32(location.wrapping_add(4), found.location[1])
            })?;
            crate::sim_transforms::root_velocity_at(cx, FRAME, object, velocity, 0).await;
            let unit = (1u32 << (found.kind & 31)) & 3 != 0 && cx.read(|m| custom_state(m, object))?;
            if unit {
                cx.call(GuestCall::new(BSP_LOCATION).edx(point).esi(location).reserve(FRAME)).await?;
            } else if let Some(machine) = found.machine {
                machine_cell(cx, machine, location).await?;
            }
            cx.read(|m| -> Result<(), MemFault> {
                for i in 0..3u32 {
                    src.0[7 + i as usize] = m.u32(velocity.wrapping_add(4 * i))?;
                }
                src.0[10] = m.u32(location)?;
                src.0[11] = m.u32(location.wrapping_add(4))?;
                let space = space_of(m, job.tag, object, ((src.0[0] >> 24) as u8 as i8 >> 4) as u8)?;
                src.0[0] = (src.0[0] & !0x0f00_0000) | (u32::from(space & 0xf) << 24);
                Ok(())
            })?;
        }
    }
    cx.read(|m| environment(m, job.tag, &mut src))?;
    Ok(Placed::Moved(src))
}

/// A machine's cell (`0x18c557` on): the cluster of the cell the first
/// local user's listener row names, through the structure's portal bits.
async fn machine_cell(cx: &Cx, body: u32, location: u32) -> Result<(), EntryError> {
    let cell = cx.read(|m| m.u16(body.wrapping_add(0x1da)))?;
    if cell == 0xffff {
        return Ok(());
    }
    let row = cx.call(GuestCall::new(LISTENER_ROW).reserve(FRAME)).await?.eax;
    if row == 0 {
        return Ok(());
    }
    let (on, listener) = cx.read(|m| -> Result<(bool, u32), MemFault> {
        Ok((m.u8(row.wrapping_add(6))? != 0, i32::from(m.u16(row.wrapping_add(4))? as i16) as u32))
    })?;
    if !on || listener as u16 == 0xffff {
        return Ok(());
    }
    let structure = cx.read(|m| m.u32(STRUCTURE))?;
    let index = cx.call(GuestCall::new(MACHINE_CELL).ecx(structure).edi(i32::from(cell as i16) as u32).reserve(FRAME)).await?.eax;
    if index == NONE {
        return Ok(());
    }
    let link = cx.call(GuestCall::new(MACHINE_LINK).edx(structure).ecx(listener).args([index]).reserve(FRAME)).await?.eax;
    if link == NONE {
        return Ok(());
    }
    cx.write(|m| -> Result<(), MemFault> {
        let table = m.u32(m.u32(structure.wrapping_add(0x220))?.wrapping_add(0xc))?;
        let step = i32::from(m.u16(table.wrapping_add(2 * u32::from(cell)))? as i16);
        let at = link.wrapping_add(step.wrapping_mul(18) as u32);
        let cluster = m.u16(m.u32(structure.wrapping_add(0x60))?.wrapping_add(at.wrapping_mul(2)))?;
        m.set_u16(location.wrapping_add(4), cluster)
    })?;
    Ok(())
}

#[cfg(test)]
mod tests;
