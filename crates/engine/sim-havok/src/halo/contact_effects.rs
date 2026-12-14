//! The numbers Halo's contact response puts on a contact entry and the
//! impulse it applies (`0x001cf520` and what it calls). See [`super`].
//!
//! | Guest | Here |
//! |---|---|
//! | `0x001cf520` | [`contact_response`] |
//! | `0x001cf8b0` | [`response_scale`] |
//! | `0x00183dc0` | [`inverse_mass`] |
//! | `0x001d8ec0` | [`apply_impulse`] |
//! | `0x0030bc40` | [`body_active`] |
//! | `0x0030bc60` | [`wake_body`] |
//! | motion `vt[+0x60]` | [`motion_impulse`] (`0x00319b20`, `0x0031ae70`, and `0x0024dc50`'s `ret 8`) |
//! | `0x002055f0` | [`write_contact_record`] |
//! | `0x00205680` | [`append_handle`] |
//!
//! The virtual calls are transcribed for every target the motion vtables
//! hold: a motion's type (`vt[+0x18]`: `0x0009bec0`, `0x0009a280`,
//! `0x0009cd90`, `0x0031a860`, `0x0009ac70`, `0x0009b910`, constants that
//! write nothing), its point velocity (`vt[+0x58]`, `0x003198b0`) and its
//! impulse (`vt[+0x60]`). The contact object's two virtuals (`vt[+0x18]`,
//! `vt[+0x14]`, one stack argument each) go through [`ObjectCalls`]; a
//! target the model does not transcribe is [`Fallback::Virtual`] with the
//! slot's value. The pair pass keeps an impulse across an island wake
//! and the activation listeners. A standalone journal has no callbacks
//! for a destructor or a non-empty activation listener list.
//!
//! The x87 and SSE state is the caller's [`Fpu`]; both must have every
//! exception masked ([`Fpu::masked`]), else [`Fallback::Float`].
use super::*;
use crate::fp::{Arith, Exact};
use crate::jacobian::{Fx, Sse, lane, shuf, splat};
use crate::solver::load;
use x87::Mode;

/// `1.0`.
const ONE: u32 = 0x0045_dbc0;
/// The factor the entry's direction is scaled by when its second byte
/// argument is set.
const DIRECTION_SCALE: u32 = 0x0045_dbcc;
/// The scale above which an entry is marked.
const MARK_LIMIT: u32 = 0x0045_dd30;
/// Ticks per second scale for the mark's age test.
const AGE_SCALE: u32 = 0x0045_dd28;
/// The scale the entry's velocity is multiplied by.
const SPEED_SCALE: u32 = 0x0044_ae8c;
/// The squared speed under which no impulse is applied.
const SPEED_MIN: u32 = 0x0045_df1c;
/// The Newton step's `3.0` and `0.5`.
const THREE: u32 = 0x0045_dbd4;
const HALF: u32 = 0x0045_dbbc;
/// The factor the inverse mass is multiplied by (the x87 `fmul`).
const MASS_SCALE: u32 = 0x0045_dc5c;
/// The tag table (`[0x004e3b44]`, `0x10`-byte elements).
const TAGS: u32 = 0x004e_3b44;

/// A motion's `vt[+0x18]`: its type, a constant.
const MOTION_TYPES: [u32; 6] = [0x0009_bec0, 0x0009_a280, 0x0009_cd90, 0x0031_a860, 0x0009_ac70, 0x0009_b910];
/// A motion's `vt[+0x58]`: the point velocity.
const POINT_VELOCITY: u32 = 0x0031_98b0;
/// A motion's `vt[+0x60]`: the impulse at a point. The simple classes.
const IMPULSE_SIMPLE: u32 = 0x0031_9b20;
/// A fixed motion's `vt[+0x60]`: `ret 8`.
const IMPULSE_NONE: u32 = 0x0024_dc50;
/// The full classes'.
const IMPULSE_FULL: u32 = 0x0031_ae70;

/// The contact object's two virtuals, which take the entry's index as
/// their one stack argument (`ret 4`).
pub trait ObjectCalls {
    /// `vt[+0x18](index)`: the contact record, `eax`.
    fn record(&mut self, j: &mut Journal, object: u32, index: u32) -> Result<u32, Fallback>;
    /// `vt[+0x14](index)`: the record whose `+0` is the penetration and
    /// whose `+8` and `+0x0c` the response writes, `eax`.
    fn depth(&mut self, j: &mut Journal, object: u32, index: u32) -> Result<u32, Fallback>;
}

/// The guest's vtable, which the model does not transcribe: every call is
/// [`Fallback::Virtual`] with the slot's value.
pub struct Unresolved;

impl ObjectCalls for Unresolved {
    fn record(&mut self, j: &mut Journal, object: u32, _: u32) -> Result<u32, Fallback> {
        let vt = word(j, object)?;
        Err(Fallback::Virtual(word(j, vt.wrapping_add(0x18))?))
    }

    fn depth(&mut self, j: &mut Journal, object: u32, _: u32) -> Result<u32, Fallback> {
        let vt = word(j, object)?;
        Err(Fallback::Virtual(word(j, vt.wrapping_add(0x14))?))
    }
}

/// `comiss`: ZF, PF and CF as the compare sets them (unordered `0x45`,
/// less `1`, equal `0x40`, greater `0`).
fn comi(sse: &mut Sse, a: u32, b: u32) -> u32 {
    simd::comiss(&mut sse.e.mxcsr, a, b).unwrap_or_else(|simd::Xm| {
        sse.e.trapped = true;
        0x45
    })
}

/// `ucomiss`.
fn ucomi(sse: &mut Sse, a: u32, b: u32) -> u32 {
    simd::ucomiss(&mut sse.e.mxcsr, a, b).unwrap_or_else(|simd::Xm| {
        sse.e.trapped = true;
        0x45
    })
}

/// `shufps a, b, imm`: lanes 0 and 1 from `a`, 2 and 3 from `b`.
fn shufps(a: u128, b: u128, imm: u8) -> u128 {
    let pick = |v: u128, i: u8| u128::from(lane(v, usize::from(imm >> (2 * i) & 3)));
    pick(a, 0) | pick(a, 1) << 32 | pick(b, 2) << 64 | pick(b, 3) << 96
}

fn engine(fpu: Fpu) -> Result<(Fx, Sse), Fallback> {
    if !fpu.masked() {
        return Err(Fallback::Float);
    }
    Ok((Fx { mode: Mode::from_cw(fpu.control) }, Sse { e: Exact::new(fpu.mxcsr) }))
}

fn finished(sse: &Sse) -> Result<(), Fallback> {
    if sse.e.trapped { Err(Fallback::Float) } else { Ok(()) }
}

/// `0x001cf8b0`, `esi` `dest`, `edi` `entry`, `eax` the component handle:
/// the entry's scale (`+0x3c`) to `dest+8`, or `0.0` for an object of type
/// 1 whose definition has bit 19 of `+0x1ec` and either a held link
/// (`+0x248` not `-1`) or bit 1 of `+0x134`; `entry+0x40` to `dest+0x0c`.
/// Nothing is returned; `eax`, `ecx` and `edx` are clobbered.
pub fn response_scale(j: &mut Journal, dest: u32, entry: u32, handle: u32) -> Result<(), Fallback> {
    let component = datum(j, COMPONENTS, handle, 0xa0)?;
    let owner = word(j, component.wrapping_add(8))?;
    let header = datum(j, OBJECT_HEADERS, owner, 12)?;
    let kind = byte(j, header.wrapping_add(3))?;
    let mut special = false;
    if (1u32 << (kind & 31)) & 2 != 0 {
        let object = word(j, header.wrapping_add(8))?;
        let first = word(j, object)?;
        let tags = word(j, TAGS)?;
        let definition = word(j, tags.wrapping_add((first & 0xffff) << 4).wrapping_add(8))?;
        if (word(j, definition.wrapping_add(0x1ec))? >> 0x13) & 1 != 0 {
            special = word(j, object.wrapping_add(0x248))? != 0xffff_ffff || (word(j, object.wrapping_add(0x134))? >> 1) & 1 != 0;
        }
    }
    let scale = if special { 0 } else { word(j, entry.wrapping_add(0x3c))? };
    put_word(j, dest.wrapping_add(8), scale)?;
    let link = word(j, entry.wrapping_add(0x40))?;
    put_word(j, dest.wrapping_add(0x0c), link)
}

/// `0x00183dc0`, thiscall on a body: `0.0` when its motion's `+0x2c` is
/// zero, else `1.0 / it`, returned in `st0` as the binary32 the guest
/// spilled and reloaded (the bits are the return value; `st0` holds them
/// widened). `eax`, `ecx` clobbered.
pub fn inverse_mass(j: &mut Journal, fpu: Fpu, body: u32) -> Result<u32, Fallback> {
    let (_, mut sse) = engine(fpu)?;
    let bits = inverse_mass_with(j, &mut sse, body)?;
    finished(&sse)?;
    Ok(bits)
}

fn inverse_mass_with(j: &Journal, sse: &mut Sse, body: u32) -> Result<u32, Fallback> {
    let motion = word(j, body.wrapping_add(0x3c))?;
    let mass = word(j, motion.wrapping_add(0x2c))?;
    let mut inverse = 0;
    if ucomi(sse, mass, 0) & 0x44 != 0x40 {
        inverse = sse.e.div(word(j, ONE)?, mass);
    }
    Ok(inverse)
}

/// `0x0030bc40`, thiscall on a body with a byte out: the byte at `+0x29`
/// of the body's record (`+0x44`), `0` without one. Returns that byte (the
/// guest stores it through `out`, a stack slot).
pub fn body_active(j: &Journal, body: u32) -> Result<u8, Fallback> {
    let record = word(j, body.wrapping_add(0x44))?;
    if record == 0 {
        return Ok(0);
    }
    byte(j, record.wrapping_add(0x29))
}

/// The scan in `0x30c560` continues at the next index even after swapping
/// the last slot into the first matching slot. Destruction can change the
/// list, so the next iteration reloads its count and data.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wake {
    body: u32,
    world: u32,
    next: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum WakeAction {
    Destroy { body: u32, target: u32 },
    Activate { world: u32, island: u32 },
}

impl Wake {
    pub(super) fn new(j: &Journal, body: u32) -> Result<Self, Fallback> {
        Ok(Self { body, world: word(j, body.wrapping_add(8))?, next: 0 })
    }

    pub(super) fn advance(&mut self, j: &mut Journal) -> Result<Option<WakeAction>, Fallback> {
        if self.world == 0 {
            return Ok(None);
        }
        let count_at = self.world.wrapping_add(0x10c);
        let array = self.world.wrapping_add(0x108);
        let body = self.body;
        loop {
            let count = word(j, count_at)?;
            if self.next as i32 >= count as i32 {
                break;
            }
            let list = word(j, array)?;
            let slot = self.next;
            self.next += 1;
            if word(j, list.wrapping_add(slot.wrapping_mul(4)))? != body {
                continue;
            }
            let mut index = 0u32;
            while word(j, list.wrapping_add(index.wrapping_mul(4)))? != body {
                index += 1;
            }
            let last = count - 1;
            put_word(j, count_at, last)?;
            let data = word(j, array)?;
            let moved = word(j, data.wrapping_add(last.wrapping_mul(4)))?;
            put_word(j, data.wrapping_add(index.wrapping_mul(4)), moved)?;
            let refs = body.wrapping_add(6);
            let left = half(j, refs)?.wrapping_sub(1);
            put_half(j, refs, left)?;
            if left == 0 {
                if removal::reserved(j, body)? {
                    put_half(j, refs, 1)?;
                } else {
                    let target = word(j, word(j, body)?)?;
                    return Ok(Some(WakeAction::Destroy { body, target }));
                }
            }
        }
        let island = word(j, body.wrapping_add(0x44))?;
        if byte(j, island.wrapping_add(0x29))? != 0 || word(j, island.wrapping_add(0x24))? == u32::MAX {
            return Ok(None);
        }
        Ok(Some(WakeAction::Activate { world: word(j, body.wrapping_add(8))?, island }))
    }
}

/// `0x0030bc60` for a standalone journal. The pair pass instead resumes
/// [`Wake`] around its destructor and island activation stages.
pub fn wake_body(j: &mut Journal, body: u32) -> Result<(), Fallback> {
    match Wake::new(j, body)?.advance(j)? {
        None => Ok(()),
        Some(WakeAction::Destroy { target, .. }) => Err(Fallback::Virtual(target)),
        Some(WakeAction::Activate { world, island }) => {
            crate::commit::activate(j, world, island).map_err(|_| Fallback::Virtual(0x0030_ccd0))
        }
    }
}

/// A motion's `vt[+0x60]`, thiscall on the motion (`ecx`), stdcall
/// `(impulse, point)` with `ret 8`: the impulse is the 16-byte vector at
/// `impulse`, the point the one at `point`. The class's target (`vt[+0x60]`
/// read from the vtable) is `0x00319b20` (adds `m * J` to the velocity at
/// `+0x40` and `I * (r x J)` to the angular velocity at `+0x50`),
/// `0x0031ae70` (the angular part through the inertia tensor at
/// `+0x80..+0xe0`) or `0x0024dc50` (nothing); another is
/// [`Fallback::Virtual`].
pub fn motion_impulse(j: &mut Journal, fpu: Fpu, motion: u32, impulse: u32, point: u32) -> Result<(), Fallback> {
    let (_, mut sse) = engine(fpu)?;
    let impulse = vec(j, impulse)?;
    impulse_with(j, &mut sse, motion, impulse, point)?;
    finished(&sse)
}

fn impulse_with(j: &mut Journal, sse: &mut Sse, motion: u32, impulse: u128, point: u32) -> Result<(), Fallback> {
    let vt = word(j, motion)?;
    let target = word(j, vt.wrapping_add(0x60))?;
    match target {
        IMPULSE_NONE => Ok(()),
        IMPULSE_SIMPLE => {
            let mass = word(j, motion.wrapping_add(0x2c))?;
            let linear = sse.mul(splat(mass), impulse);
            let velocity = vec(j, motion.wrapping_add(0x40))?;
            let velocity = sse.add(velocity, linear);
            put_vec(j, motion.wrapping_add(0x40), velocity)?;
            let centre = vec(j, motion.wrapping_add(0x70))?;
            let p = vec(j, point)?;
            let r = sse.sub(p, centre);
            let spin = word(j, motion.wrapping_add(0x10))?;
            let right = sse.mul(shuf(r, 0xd2), shuf(impulse, 0xc9));
            let left = sse.mul(shuf(r, 0xc9), shuf(impulse, 0xd2));
            let cross = sse.sub(left, right);
            let turn = sse.mul(splat(spin), cross);
            let w = vec(j, motion.wrapping_add(0x50))?;
            let w = sse.add(w, turn);
            put_vec(j, motion.wrapping_add(0x50), w)
        }
        IMPULSE_FULL => {
            let mass = word(j, motion.wrapping_add(0x2c))?;
            let linear = sse.mul(splat(mass), impulse);
            let velocity = vec(j, motion.wrapping_add(0x40))?;
            let velocity = sse.add(velocity, linear);
            put_vec(j, motion.wrapping_add(0x40), velocity)?;
            let centre = vec(j, motion.wrapping_add(0x70))?;
            let p = vec(j, point)?;
            let r = sse.sub(p, centre);
            let x5 = vec(j, motion.wrapping_add(0x90))?;
            let right = sse.mul(shuf(r, 0xd2), shuf(impulse, 0xc9));
            let left = sse.mul(shuf(r, 0xc9), shuf(impulse, 0xd2));
            let t = sse.sub(left, right);
            let x2 = vec(j, motion.wrapping_add(0x80))?;
            let x3 = vec(j, motion.wrapping_add(0xa0))?;
            let x4 = shufps(x3, x3, 0x44);
            let x7 = shufps(x3, x3, 0xee);
            let x1 = shufps(x2, x5, 0x44);
            let x2 = shufps(x2, x5, 0xee);
            let x5 = x1;
            let t_y = shuf(t, 0x55);
            let x1 = shufps(x1, x4, 0x88);
            let t_z = shuf(t, 0xaa);
            let x5 = shufps(x5, x4, 0xdd);
            let x5 = sse.mul(x5, t_y);
            let t_x = shuf(t, 0);
            let x0 = vec(j, motion.wrapping_add(0xe0))?;
            let x1 = sse.mul(x1, t_x);
            let x3 = vec(j, motion.wrapping_add(0x90))?;
            let x1 = sse.add(x1, x5);
            let x2 = shufps(x2, x7, 0x88);
            let x2 = sse.mul(x2, t_z);
            let x1 = sse.add(x1, x2);
            let x2 = vec(j, motion.wrapping_add(0xa0))?;
            let x0 = sse.mul(x0, x1);
            let z = sse.mul(x2, shuf(x0, 0xaa));
            let y = sse.mul(x3, shuf(x0, 0x55));
            let x1 = shuf(x0, 0);
            let col = vec(j, motion.wrapping_add(0x80))?;
            let x = sse.mul(col, x1);
            let w = vec(j, motion.wrapping_add(0x50))?;
            let sum = sse.add(x, y);
            let sum = sse.add(sum, z);
            let w = sse.add(w, sum);
            put_vec(j, motion.wrapping_add(0x50), w)
        }
        other => Err(Fallback::Virtual(other)),
    }
}

/// `0x001d8ec0`, `esi` the body, stdcall `(impulse, point)` with `ret 8`:
/// when the body's record (`+0x44`) is set and its byte at `+0x29` is
/// zero, wakes it ([`wake_body`]); then its motion's `vt[+0x60]`
/// ([`motion_impulse`]) with the same two arguments.
pub fn apply_impulse(j: &mut Journal, fpu: Fpu, body: u32, impulse: u32, point: u32) -> Result<(), Fallback> {
    let (_, mut sse) = engine(fpu)?;
    let impulse = vec(j, impulse)?;
    apply_with(j, &mut sse, body, impulse, point)?;
    finished(&sse)
}

fn apply_with(j: &mut Journal, sse: &mut Sse, body: u32, impulse: u128, point: u32) -> Result<(), Fallback> {
    if body_active(j, body)? == 0 && word(j, body.wrapping_add(0x44))? != 0 {
        wake_body(j, body)?;
    }
    let motion = word(j, body.wrapping_add(0x3c))?;
    impulse_with(j, sse, motion, impulse, point)
}

/// A motion's `vt[+0x58]` `0x003198b0`: `w x (p - c) + v` for the point
/// `p`, the cross product's two halves as `mulps` gives them.
fn point_velocity(j: &Journal, sse: &mut Sse, motion: u32, point: u32) -> Result<u128, Fallback> {
    let vt = word(j, motion)?;
    let target = word(j, vt.wrapping_add(0x58))?;
    if target != POINT_VELOCITY {
        return Err(Fallback::Virtual(target));
    }
    let centre = vec(j, motion.wrapping_add(0x70))?;
    let p = vec(j, point)?;
    let d = sse.sub(p, centre);
    let w = vec(j, motion.wrapping_add(0x50))?;
    let right = sse.mul(shuf(w, 0xd2), shuf(d, 0xc9));
    let left = sse.mul(shuf(w, 0xc9), shuf(d, 0xd2));
    let cross = sse.sub(left, right);
    let v = vec(j, motion.wrapping_add(0x40))?;
    Ok(sse.add(cross, v))
}

/// `0x001cf520`: `push ebp` frame, `ecx` and `edi` the `0x48`-byte contact
/// `entry`, `eax` the contact `object`, stdcall stack arguments `arg0`
/// (byte), `arg1` (byte), `component` (the physics component's handle) and
/// `body_index` (the component's body array index, scaled by `0x60`), then
/// `ret 0x10`. Callee-saved registers are kept; `eax`, `ecx`, `edx` and
/// `st0` are not a result.
///
/// The entry takes the object's record (`vt[+0x18]`): its position, normal
/// and extras to `+0x1c..+0x34`. The penetration (`vt[+0x14]`'s `+0`,
/// made non-negative, zero for an infinity or NaN) over the motion's
/// inverse mass clamped to at least one goes to `+0x38`. With `arg1` set the
/// direction at `+0x28..+0x30` is scaled and with it clear
/// [`response_scale`] fills the depth record. An entry over the mark limit
/// or flagged (`+0x44` bit 3), or aged past the clock (`+0x10` of the
/// component, rate `[0x510c54]`), marks its object (`+0xc0` byte `+1` bit
/// 3). With `arg0` clear, a flagged-`0x20` entry whose body (`+0x45`) is
/// type 2 and whose component allows it (`+4` bit 18) and whose speed
/// squared passes the minimum then applies an impulse at the record
/// ([`apply_impulse`]) along its velocity.
pub fn contact_response(
    j: &mut Journal,
    fpu: Fpu,
    calls: &mut dyn ObjectCalls,
    entry: u32,
    object: u32,
    arg0: u8,
    arg1: u8,
    component: u32,
    body_index: u32,
) -> Result<(), Fallback> {
    if let Some(impulse) = response(j, fpu, calls, entry, object, arg0, arg1, component, body_index)? {
        let (_, mut sse) = engine(fpu)?;
        apply_with(j, &mut sse, impulse.body, impulse.vector, impulse.point)?;
        finished(&sse)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Impulse {
    pub body: u32,
    point: u32,
    vector: u128,
}

impl Impulse {
    /// The point is a live pointer. Read the motion again after activation.
    pub(super) fn apply(self, j: &mut Journal, fpu: Fpu) -> Result<(), Fallback> {
        let (_, mut sse) = engine(fpu)?;
        let motion = word(j, self.body.wrapping_add(0x3c))?;
        impulse_with(j, &mut sse, motion, self.vector, self.point)?;
        finished(&sse)
    }
}

pub(super) fn response(
    j: &mut Journal,
    fpu: Fpu,
    calls: &mut dyn ObjectCalls,
    entry: u32,
    object: u32,
    arg0: u8,
    arg1: u8,
    component: u32,
    body_index: u32,
) -> Result<Option<Impulse>, Fallback> {
    let (x, mut sse) = engine(fpu)?;
    let index = u32::from(half(j, entry)?);
    let record = calls.record(j, object, index)?;
    let index = u32::from(half(j, entry)?);
    let depth = calls.depth(j, object, index)?;
    let comp = datum(j, COMPONENTS, component, 0xa0)?;
    // The record to the entry.
    let w = word(j, record.wrapping_add(0x0c))?;
    put_word(j, entry.wrapping_add(0x34), w)?;
    let first = word(j, record)?;
    let r8 = word(j, record.wrapping_add(8))?;
    let r4 = word(j, record.wrapping_add(4))?;
    put_word(j, entry.wrapping_add(0x1c), first)?;
    put_word(j, entry.wrapping_add(0x20), r4)?;
    put_word(j, entry.wrapping_add(0x24), r8)?;
    let r10 = word(j, record.wrapping_add(0x10))?;
    let r18 = word(j, record.wrapping_add(0x18))?;
    let r14 = word(j, record.wrapping_add(0x14))?;
    put_word(j, entry.wrapping_add(0x28), r10)?;
    put_word(j, entry.wrapping_add(0x2c), r14)?;
    put_word(j, entry.wrapping_add(0x30), r18)?;
    // The body's motion type (a constant), then its inverse mass.
    let bodies = word(j, comp.wrapping_add(0x70))?;
    let slot = body_index.wrapping_mul(0x60);
    let body = word(j, bodies.wrapping_add(slot).wrapping_add(0x40))?;
    let motion = word(j, body.wrapping_add(0x3c))?;
    let vt = word(j, motion)?;
    let kind = word(j, vt.wrapping_add(0x18))?;
    if !MOTION_TYPES.contains(&kind) {
        return Err(Fallback::Virtual(kind));
    }
    let bodies = word(j, comp.wrapping_add(0x70))?;
    let body = word(j, bodies.wrapping_add(slot).wrapping_add(0x40))?;
    let motion = word(j, body.wrapping_add(0x3c))?;
    let mass = word(j, motion.wrapping_add(0x2c))?;
    let mut scale = word(j, ONE)?;
    if ucomi(&mut sse, mass, 0) & 0x44 != 0x40 {
        let one = scale;
        let inverse = sse.e.div(one, mass);
        if comi(&mut sse, one, inverse) != 0 {
            scale = sse.e.div(one, mass);
        }
    }
    // The penetration, made non-negative.
    let depth_bits = word(j, depth)?;
    let mut value = depth_bits;
    if comi(&mut sse, value, 0) & 1 != 0 {
        value = sse.e.sub(0, word(j, depth)?);
    }
    if value & 0x7f80_0000 == 0x7f80_0000 {
        value = 0;
    }
    let scaled = sse.e.div(value, scale);
    put_word(j, entry.wrapping_add(0x38), scaled)?;
    if arg1 != 0 {
        let factor = word(j, DIRECTION_SCALE)?;
        for off in [0x28, 0x2c, 0x30] {
            let v = word(j, entry.wrapping_add(off))?;
            put_word(j, entry.wrapping_add(off), sse.e.mul(v, factor))?;
        }
    } else {
        response_scale(j, depth, entry, component)?;
    }
    // Marking the object.
    let at = word(j, entry.wrapping_add(0x38))?;
    let mut mark = comi(&mut sse, at, word(j, MARK_LIMIT)?) == 0;
    if !mark {
        mark = byte(j, entry.wrapping_add(0x44))? & 8 != 0;
    }
    if !mark {
        let clock = word(j, CLOCK)?;
        let tick = word(j, clock.wrapping_add(8))?;
        let rate = half(j, clock.wrapping_add(2))? as i16 as i32 as u32;
        let rate = simd::cvtsi2ss(&mut sse.e.mxcsr, 0, rate).unwrap_or_else(|simd::Xm| {
            sse.e.trapped = true;
            0
        }) as u32;
        let age = sse.e.mul(rate, word(j, AGE_SCALE)?);
        let limit = load(age).to_i32(x.mode, false).0;
        let since = word(j, comp.wrapping_add(0x10))?;
        mark = (tick.wrapping_sub(since) as i32) < limit;
    }
    if mark {
        let owner = word(j, comp.wrapping_add(8))?;
        let header = datum(j, OBJECT_HEADERS, owner, 12)?;
        let target = word(j, header.wrapping_add(8))?.wrapping_add(0xc0).wrapping_add(1);
        let held = byte(j, target)?;
        put_byte(j, target, held | 8)?;
    }
    if arg0 != 0 || byte(j, entry.wrapping_add(0x44))? & 0x20 == 0 {
        return finished(&sse).map(|()| None);
    }
    // The impulse along the velocity.
    let select = byte(j, entry.wrapping_add(0x45))? as i8 as i32;
    let bodies = word(j, comp.wrapping_add(0x70))?;
    let at = bodies.wrapping_add((select.wrapping_mul(3) as u32) << 5);
    if byte(j, at.wrapping_add(0x44))? != 2 {
        return finished(&sse).map(|()| None);
    }
    if (word(j, comp.wrapping_add(4))? >> 0x12) & 1 != 0 {
        return finished(&sse).map(|()| None);
    }
    let vx = word(j, at.wrapping_add(0x30))?;
    let vy = word(j, at.wrapping_add(0x34))?;
    let body = word(j, at.wrapping_add(0x40))?;
    let vz = word(j, at.wrapping_add(0x38))?;
    let speed = word(j, SPEED_SCALE)?;
    let velocity = u128::from(vx) | u128::from(vy) << 32 | u128::from(vz) << 64;
    let along = sse.mul(splat(speed), velocity);
    let squared = sse.mul(along, along);
    let sum = sse.hsum(squared);
    if comi(&mut sse, sum, word(j, SPEED_MIN)?) != 0 {
        return finished(&sse).map(|()| None);
    }
    let motion = word(j, body.wrapping_add(0x3c))?;
    let speed_at = point_velocity(j, &mut sse, motion, record)?;
    let three = word(j, THREE)?;
    let t = sse.e.add(lane(squared, 1), lane(squared, 0));
    let total = sse.e.add(lane(squared, 2), t);
    let r = sse.e.rsqrt(total);
    let half_k = word(j, HALF)?;
    let sr = sse.e.mul(total, r);
    let srr = sse.e.mul(sr, r);
    let three = sse.e.sub(three, srr);
    let h = sse.e.mul(half_k, r);
    let k = sse.e.mul(h, three);
    let unit = sse.mul(splat(k), along);
    let dots = sse.mul(speed_at, unit);
    let dot = sse.hsum(dots);
    let cut = sse.mul(splat(dot), unit);
    let impulse = sse.sub(along, cut);
    let inverse = inverse_mass_with(j, &mut sse, body)?;
    let factor = word(j, MASS_SCALE)?;
    let by = x.st(x.mul(load(inverse), load(factor)));
    let impulse = sse.mul(splat(by), impulse);
    finished(&sse)?;
    Ok(Some(Impulse { body, vector: impulse, point: record }))
}

/// `0x002055f0`: `ecx` `source` (three words), `eax` `dest`, `dl` `flag`,
/// then nine stack arguments `a[0..9]` and `ret 0x24`. Plain stores:
/// `dest+0` the byte `flag`; `+4`, `+8` `a[0]`, `a[1]`; the halves `+0x0c`
/// and `+0x18` the low halves of `a[2]` and `a[5]`; `+0x10`, `+0x14` `a[3]`,
/// `a[4]`; `+0x1c` the three words at `a[6]`; `+0x28` the three words at
/// `source`; `+0x34` `a[7]`; the byte `+0x38` zero; and `+0x3a` the four
/// bytes at `a[8]` when it is not null, else `0xffff` at `+0x3a` and
/// `+0x3c`. `eax`, `ecx`, `edx` are clobbered.
pub fn write_contact_record(j: &mut Journal, source: u32, dest: u32, flag: u8, a: [u32; 9]) -> Result<(), Fallback> {
    put_byte(j, dest, flag)?;
    put_word(j, dest.wrapping_add(4), a[0])?;
    put_word(j, dest.wrapping_add(8), a[1])?;
    put_half(j, dest.wrapping_add(0x0c), a[2] as u16)?;
    put_word(j, dest.wrapping_add(0x10), a[3])?;
    put_word(j, dest.wrapping_add(0x14), a[4])?;
    put_half(j, dest.wrapping_add(0x18), a[5] as u16)?;
    for k in 0..3 {
        let v = word(j, a[6].wrapping_add(4 * k))?;
        put_word(j, dest.wrapping_add(0x1c + 4 * k), v)?;
    }
    for k in 0..3 {
        let v = word(j, source.wrapping_add(4 * k))?;
        put_word(j, dest.wrapping_add(0x28 + 4 * k), v)?;
    }
    put_word(j, dest.wrapping_add(0x34), a[7])?;
    put_byte(j, dest.wrapping_add(0x38), 0)?;
    let tail = if a[8] == 0 { 0xffff_ffff } else { word(j, a[8])? };
    put_half(j, dest.wrapping_add(0x3a), tail as u16)?;
    put_half(j, dest.wrapping_add(0x3c), (tail >> 16) as u16)
}

/// The global list datum (`[0x0051ec00]`, `0x40`-byte elements): `+2` a
/// signed count, `+4` the handles.
pub const LISTS: u32 = 0x0051_ec00;

/// `0x00205680`: `eax` the `object` (`+0x20` its list handle, `-1` for
/// none), stdcall `value` and `ret 4`: an object with no list takes one
/// (`datum_new` with `edx` the header, its count zeroed), then `value` is
/// appended to the list's handles and the count raised. `eax`, `ecx` and
/// `edx` are clobbered.
pub fn append_handle(j: &mut Journal, object: u32, value: u32) -> Result<(), Fallback> {
    let header = word(j, LISTS)?;
    if word(j, object.wrapping_add(0x20))? == 0xffff_ffff {
        let handle = datum::new(j, header)?;
        let data = word(j, header.wrapping_add(0x44))?;
        let list = data.wrapping_add((handle & 0xffff) << 6);
        put_half(j, list.wrapping_add(2), 0)?;
        put_word(j, object.wrapping_add(0x20), handle)?;
    }
    let handle = word(j, object.wrapping_add(0x20))?;
    let data = word(j, header.wrapping_add(0x44))?;
    let list = data.wrapping_add((handle & 0xffff) << 6);
    let count = half(j, list.wrapping_add(2))? as i16 as i32 as u32;
    put_word(j, list.wrapping_add(4).wrapping_add(count.wrapping_mul(4)), value)?;
    let count = half(j, list.wrapping_add(2))?;
    put_half(j, list.wrapping_add(2), count.wrapping_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::HashMap;

    struct Ram(HashMap<u32, u32>);

    impl Words for Ram {
        fn get(&self, addr: u32) -> Option<u32> {
            Some(*self.0.get(&addr).unwrap_or(&0))
        }
    }

    fn ram(words: &[(u32, u32)]) -> Ram {
        Ram(words.iter().copied().collect())
    }

    const FPU: Fpu = Fpu { mxcsr: 0x1f80, control: 0x037f };

    #[test]
    fn the_record_writer_stores_the_nine_arguments_and_the_sources() {
        let r = ram(&[(0x100, 1), (0x104, 2), (0x108, 3), (0x200, 4), (0x204, 5), (0x208, 6), (0x300, 0xabcd_1234)]);
        let mut j = Journal::new(&r);
        let a = [10, 11, 0x1_0002, 13, 14, 0x2_0005, 0x200, 17, 0x300];
        write_contact_record(&mut j, 0x100, 0x1000, 0x7f, a).unwrap();
        let w: HashMap<u32, u32> = j.finish().into_iter().collect();
        assert_eq!(w[&0x1000] & 0xff, 0x7f);
        assert_eq!(w[&0x1004], 10);
        assert_eq!(w[&0x1008], 11);
        assert_eq!(w[&0x100c] & 0xffff, 2);
        assert_eq!(w[&0x1018] & 0xffff, 5);
        assert_eq!([w[&0x101c], w[&0x1020], w[&0x1024]], [4, 5, 6]);
        assert_eq!([w[&0x1028], w[&0x102c], w[&0x1030]], [1, 2, 3]);
        assert_eq!(w[&0x1034], 17);
        assert_eq!((w[&0x1038] >> 0) & 0xff, 0);
        assert_eq!(w[&0x1038] >> 16, 0x1234);
        assert_eq!(w[&0x103c] & 0xffff, 0xabcd);
    }

    #[test]
    fn a_null_pointer_leaves_the_tail_all_ones() {
        let r = ram(&[]);
        let mut j = Journal::new(&r);
        write_contact_record(&mut j, 0x100, 0x1000, 0, [0, 0, 0, 0, 0, 0, 0x200, 0, 0]).unwrap();
        let w: HashMap<u32, u32> = j.finish().into_iter().collect();
        assert_eq!(w[&0x1038] >> 16, 0xffff);
        assert_eq!(w[&0x103c] & 0xffff, 0xffff);
    }

    #[test]
    fn the_inverse_mass_is_zero_for_a_zero_mass_and_the_reciprocal_otherwise() {
        let r = ram(&[(0x100 + 0x3c, 0x200), (0x200 + 0x2c, 0), (ONE, 1.0f32.to_bits())]);
        let mut j = Journal::new(&r);
        assert_eq!(inverse_mass(&mut j, FPU, 0x100).unwrap(), 0);
        let r = ram(&[(0x100 + 0x3c, 0x200), (0x200 + 0x2c, 4.0f32.to_bits()), (ONE, 1.0f32.to_bits())]);
        let mut j = Journal::new(&r);
        assert_eq!(inverse_mass(&mut j, FPU, 0x100).unwrap(), 0.25f32.to_bits());
    }

    #[test]
    fn an_unmasked_control_word_is_declined() {
        let r = ram(&[]);
        let mut j = Journal::new(&r);
        assert_eq!(inverse_mass(&mut j, Fpu { mxcsr: 0x1f80, control: 0x0000 }, 0x100), Err(Fallback::Float));
    }

    #[test]
    fn a_body_without_a_record_is_inactive_and_one_with_a_set_byte_is_active() {
        let r = ram(&[(0x100 + 0x44, 0x300), (0x300 + 0x28, 0x0000_0100)]);
        let j = Journal::new(&r);
        assert_eq!(body_active(&j, 0x100).unwrap(), 1);
        assert_eq!(body_active(&j, 0x200).unwrap(), 0);
    }

    #[test]
    fn wake_removes_the_world_reference_and_keeps_the_swapped_slot() {
        let r = ram(&[(0x108, 0x400), (0x104, 2 << 16), (0x50c, 3), (0x508, 0x700),
            (0x700, 0x100), (0x704, 0x180), (0x708, 0x100), (0x144, 0x600), (0x628, 0x100)]);
        let mut j = Journal::new(&r);
        wake_body(&mut j, 0x100).unwrap();
        assert_eq!(word(&j, 0x50c).unwrap(), 2);
        assert_eq!(word(&j, 0x700).unwrap(), 0x100);
        assert_eq!(half(&j, 0x106).unwrap(), 1);
    }

    #[test]
    fn a_wake_resumes_after_the_destructor_before_reading_the_island() {
        let r = ram(&[
            (0x100, 0x200), (0x200, 0x1234), (0x108, 0x400), (0x104, 1 << 16),
            (0x50c, 2), (0x508, 0x700), (0x700, 0x100), (0x704, 0x180), (0x144, 0x600),
        ]);
        let mut j = Journal::new(&r);
        let mut wake = Wake::new(&j, 0x100).unwrap();
        assert!(matches!(wake.advance(&mut j).unwrap(), Some(WakeAction::Destroy { body: 0x100, target: 0x1234 })));
        assert_eq!(word(&j, 0x50c).unwrap(), 1);
        assert_eq!(word(&j, 0x700).unwrap(), 0x180);
        assert_eq!(half(&j, 0x106).unwrap(), 0);
        put_word(&mut j, 0x144, 0x800).unwrap();
        assert!(matches!(wake.advance(&mut j).unwrap(), Some(WakeAction::Activate { world: 0x400, island: 0x800 })));
    }

    #[test]
    fn the_simple_impulse_adds_to_the_velocity_and_the_spin() {
        // Motion at 0x1000 (16-aligned), vt at 0x2000 with slot 0x60.
        let mut words = vec![(0x1000, 0x2000), (0x2000 + 0x60, IMPULSE_SIMPLE), (0x1000 + 0x2c, 2.0f32.to_bits()), (0x1000 + 0x10, 1.0f32.to_bits())];
        for (k, v) in [1.0f32, 2.0, 3.0, 0.0].into_iter().enumerate() {
            words.push((0x3000 + 4 * k as u32, v.to_bits()));
        }
        for (k, v) in [0.0f32, 0.0, 1.0, 0.0].into_iter().enumerate() {
            words.push((0x3010 + 4 * k as u32, v.to_bits()));
        }
        let r = ram(&words);
        let mut j = Journal::new(&r);
        motion_impulse(&mut j, FPU, 0x1000, 0x3000, 0x3010).unwrap();
        let w: HashMap<u32, u32> = j.finish().into_iter().collect();
        // v = 2 * (1, 2, 3).
        assert_eq!(f32::from_bits(w[&0x1040]), 2.0);
        assert_eq!(f32::from_bits(w[&0x1044]), 4.0);
        assert_eq!(f32::from_bits(w[&0x1048]), 6.0);
        // r = (0, 0, 1); r x J = (-2, 1, 0).
        assert_eq!(f32::from_bits(w[&0x1050]), -2.0);
        assert_eq!(f32::from_bits(w[&0x1054]), 1.0);
    }

    #[test]
    fn a_fixed_motion_takes_no_impulse_and_an_unknown_class_is_declined() {
        let r = ram(&[(0x1000, 0x2000), (0x2000 + 0x60, IMPULSE_NONE), (0x3000, 0)]);
        let mut j = Journal::new(&r);
        motion_impulse(&mut j, FPU, 0x1000, 0x3000, 0x3010).unwrap();
        assert_eq!(j.writes().count(), 0);
        let r = ram(&[(0x1000, 0x2000), (0x2000 + 0x60, 0x1234)]);
        let mut j = Journal::new(&r);
        assert_eq!(motion_impulse(&mut j, FPU, 0x1000, 0x3000, 0x3010), Err(Fallback::Virtual(0x1234)));
    }

    /// The component table, object table and tag table for `response_scale`.
    fn scale_world(kind: u8, flags: u32, link: u32, bits: u32) -> Ram {
        ram(&[
            (COMPONENTS, 0x10000),
            (0x10000 + 0x44, 0x11000),
            // Component 0: owner handle 0.
            (0x11000 + 8, 0),
            (OBJECT_HEADERS, 0x12000),
            (0x12000 + 0x44, 0x13000),
            // Header 0: type byte at +3, object at +8.
            (0x13000, u32::from(kind) << 24),
            (0x13000 + 8, 0x14000),
            (0x14000, 0x0000_0003),
            (0x14000 + 0x248, link),
            (0x14000 + 0x134, bits),
            (TAGS, 0x15000),
            (0x15000 + 0x30 + 8, 0x16000),
            (0x16000 + 0x1ec, flags),
            (0x20000 + 0x3c, 0x4000_0000),
            (0x20000 + 0x40, 0x77),
        ])
    }

    fn scaled(r: &Ram) -> (u32, u32) {
        let mut j = Journal::new(r);
        response_scale(&mut j, 0x30000, 0x20000, 0).unwrap();
        let w: HashMap<u32, u32> = j.finish().into_iter().collect();
        (w[&0x30008], w[&0x3000c])
    }

    #[test]
    fn the_response_scale_is_the_entrys_unless_the_object_is_a_held_special() {
        assert_eq!(scaled(&scale_world(0, 0, 0, 0)), (0x4000_0000, 0x77));
        assert_eq!(scaled(&scale_world(1, 0, 0, 0)), (0x4000_0000, 0x77));
        // Type 1, definition bit 19, link held.
        assert_eq!(scaled(&scale_world(1, 1 << 19, 5, 0)), (0, 0x77));
        // No link but bit 1 of +0x134.
        assert_eq!(scaled(&scale_world(1, 1 << 19, 0xffff_ffff, 2)), (0, 0x77));
        assert_eq!(scaled(&scale_world(1, 1 << 19, 0xffff_ffff, 0)), (0x4000_0000, 0x77));
    }

    #[test]
    fn the_unresolved_object_names_the_slot() {
        let r = ram(&[(0x100, 0x200), (0x200 + 0x18, 0x555), (0x200 + 0x14, 0x666)]);
        let mut j = Journal::new(&r);
        assert_eq!(Unresolved.record(&mut j, 0x100, 0), Err(Fallback::Virtual(0x555)));
        assert_eq!(Unresolved.depth(&mut j, 0x100, 0), Err(Fallback::Virtual(0x666)));
    }

    #[test]
    fn append_gives_the_object_a_list_and_appends() {
        // The list datum: header at 0x1000, data at 0x2000, 0x40-byte
        // elements, capacity 4.
        let r = ram(&[
            (LISTS, 0x1000),
            (0x1000 + 0x20, 4),
            (0x1000 + 0x24, 0x40),
            (0x1000 + 0x28, 0),
            (0x1000 + 0x40, 0x8001),
            (0x1000 + 0x44, 0x2000),
            (0x1000 + 0x48, 0x3000),
            (0x5000 + 0x20, 0xffff_ffff),
        ]);
        let mut j = Journal::new(&r);
        append_handle(&mut j, 0x5000, 0xdead).unwrap();
        let w: HashMap<u32, u32> = j.finish().into_iter().collect();
        assert_eq!(w[&0x5020], 0x8001_0000);
        assert_eq!(w[&(0x2000 + 4)], 0xdead);
        assert_eq!(w[&0x2000] >> 16, 1);
    }
}
