//! `0x0003dfe0`: a root object's lighting record refreshed for the frame,
//! as the object setup's `0x0003db00` calls it at `0x0003db98`
//! (docs/engine/native-render/objects/native-objects.md, "Object setup").
//!
//! ```text
//! +8 == frame ─────────────────────────────────────────────▶ done
//! lit and sampled, body holds its sample (+0xc1 bit 0) ────▶ done
//! due (never sampled, or older than its period by pixels)
//!   and moved (or never sampled) ─▶ +8 = frame, 0x000d1850 into +0x30
//! no sample (+2 clear) ────────────────────────────────────▶ done
//! lit, [0x00467464] set, used last frame (+0xc) ─▶ blend +0x30 into +0x1c
//! otherwise ─────────────────────────────────────▶ copy +0x30 to +0x1c
//! 0x000d4080 builds the light +0x54 from +0x1c; +3 = 1
//! ```
//!
//! Not retail: on a level whose source answers
//! ([`crate::render::level_light`]), that source's light for the body's
//! sphere is written over the built one (`light::write_level`); a record
//! with no sample takes it too, and is lit (`+3 = 1`) where retail stops.
//!
//! The blend's functions are in `super::blend`, the light build's in
//! `super::light`; the centre sample is
//! [`crate::sim_lightmap::object::sample`].
use super::{CACHE, FRAME, NONE, RECORD_SHIFT, TAGS, blend, light};
use crate::light_constants::{Error, Fpu, X87};
use crate::sim_lightmap::object::{self, Collide, Run};
use crate::sim_native::Memory;
use guest_layout::memory::{GuestMemory, MemFault};
use x87::abi::arith_op::{MUL, SUB};

/// Where `0x0003db00`'s call returns.
pub const RETURN: u32 = 0x0003_db9d;
/// Where the centre sample's call returns (`0x0003e146`).
const SAMPLE_RETURN: u32 = 0x0003_e14b;
/// The blend's switch byte.
const BLEND: u32 = 0x0046_7464;
/// A squared move below this keeps the sample (`0x0003e121`).
const MOVED: u32 = 0x0045_e178;
/// The sample's period in frames above each size in pixels, else 60.
const PERIODS: [(u32, i32); 5] = [
    (0x0045_e17c, 3),
    (0x0045_e314, 6),
    (0x0044_5420, 9),
    (0x0045_dc94, 15),
    (0x0045_dc00, 45),
];
const SLOWEST: i32 = 60;
/// The speed's offset and scale into the blend's share.
const SPEED_FLOOR: u32 = 0x0044_07b8;
const SPEED_SCALE: u32 = 0x0045_e4d8;
const LOW: u32 = 0x0045_dbd8;
/// Further than this from the sample, a moving object blends.
const NEAR: u32 = 0x0045_dc1c;
const COLOUR_STEP: u32 = 0x0045_dbbc;
const DIRECTION_STEP: u32 = 0x0045_dc7c;
/// `0x000badc0`'s mask at `0x0003e229`: type 7 always blends.
const ALWAYS_BLENDS: u32 = 0x80;

/// What the call did with the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// Already refreshed this frame (`+8` is the frame).
    Current,
    /// A lit, sampled record of a body that holds its sample.
    Held,
    /// No sample yet, and none taken now.
    Unsampled,
    /// The light `+0x54` built; `sampled` when a sample was taken.
    Lit { sampled: bool },
}

/// Guest memory as `GuestMemory`, for the ports written over it.
struct Guest<'a, M: Memory>(&'a mut M);

impl<M: Memory> GuestMemory for Guest<'_, M> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let len = buf.len() as u32;
        Memory::read_bytes(&*self.0, addr, buf, 1).map_err(|f| MemFault {
            addr: f.addr,
            len,
            write: false,
        })
    }
    fn write(&mut self, addr: u32, buf: &[u8]) -> Result<(), MemFault> {
        let len = buf.len() as u32;
        Memory::write_bytes(&mut *self.0, addr, buf, 1).map_err(|f| MemFault {
            addr: f.addr,
            len,
            write: true,
        })
    }
}

fn fault(f: runtime::GuestFault) -> Error {
    Error::Memory(MemFault {
        addr: f.addr,
        len: f.len as u32,
        write: f.access == runtime::guest::Access::Write,
    })
}

fn body(m: &dyn GuestMemory, object: u32) -> Result<u32, Error> {
    super::body(m, object)
}

/// Forgets the sample of record `record` (its handle) when it was taken
/// before frame `epoch`: the record reads as never sampled (`+2` clear,
/// `+8` -1), so the next [`refresh`] samples it as retail's first sample
/// and copies that whole. Not retail: the render's pass calls it when the
/// light its samples read changes (`crate::sim_lightmap::bundle::Epoch`),
/// since a still object never samples again. True when it forgot one.
pub fn forget_before<M: Memory>(g: &mut M, record: u32, epoch: u32) -> Result<bool, Error> {
    let mut m = Guest(g);
    let data = m.u32(m.u32(CACHE)?.wrapping_add(0x44))?;
    let rec = data.wrapping_add((record & 0xffff) << RECORD_SHIFT);
    let last = m.u32(rec.wrapping_add(8))?;
    if last == NONE || m.u8(rec.wrapping_add(2))? == 0 || last.wrapping_sub(epoch) as i32 >= 0 {
        return Ok(false);
    }
    m.set_u8(rec.wrapping_add(2), 0)?;
    m.set_u32(rec.wrapping_add(8), NONE)?;
    Ok(true)
}

/// `0x0003dfe0` entered at `entry` (its return address there), with the
/// record handle and the object pushed and `pixels` (f32 bits) in XMM0,
/// under `r`'s float state. The centre sample's frame sits below `entry`
/// as the guest's would.
pub fn refresh<M: Memory, J: Collide<M>>(
    r: &mut Run<'_, M, J>,
    entry: u32,
    [record, object]: [u32; 2],
    pixels: u32,
) -> Result<Refresh, Error> {
    let fpu = Fpu {
        mxcsr: r.sse.mxcsr,
        x87_control: r.control,
    };
    let (rec, b, unlit, force, take) = {
        let m = Guest(&mut *r.g);
        let data = m.u32(m.u32(CACHE)?.wrapping_add(0x44))?;
        let rec = data.wrapping_add((record & 0xffff) << RECORD_SHIFT);
        let frame = m.u32(FRAME)?;
        let last = m.u32(rec.wrapping_add(8))?;
        let age = frame.wrapping_sub(last) as i32;
        if age == 0 {
            return Ok(Refresh::Current);
        }
        let b = body(&m, object)?;
        let unlit = !(m.u8(rec.wrapping_add(3))? != 0 && m.u8(rec.wrapping_add(2))? != 0);
        let used = m.u32(rec.wrapping_add(0xc))?;
        let since_used = frame.wrapping_sub(used) as i32;
        let age = if age < 0 { 1 } else { age };
        if !unlit && m.u8(b.wrapping_add(0xc1))? & 1 != 0 {
            return Ok(Refresh::Held);
        }
        let mut due = true;
        if last != NONE {
            let mut period = SLOWEST;
            for (threshold, frames) in PERIODS {
                if r.sse.above(pixels, m.u32(threshold)?)? {
                    period = frames;
                    break;
                }
            }
            due = age > period;
        }
        let force = unlit || used == NONE || since_used > 1;
        let mut take = due;
        if due && m.u8(rec.wrapping_add(2))? != 0 {
            // 0x0003e0e6: the squared move since the last sample.
            let s = &mut r.sse;
            let dz = s.sub(m.u32(b.wrapping_add(0x38))?, m.u32(rec.wrapping_add(0x18))?)?;
            let dx = s.sub(m.u32(b.wrapping_add(0x30))?, m.u32(rec.wrapping_add(0x10))?)?;
            let dy = s.sub(m.u32(b.wrapping_add(0x34))?, m.u32(rec.wrapping_add(0x14))?)?;
            let zz = s.mul(dz, dz)?;
            let xx = s.mul(dx, dx)?;
            let yy = s.mul(dy, dy)?;
            let d = s.add(zz, xx)?;
            let d = s.add(d, yy)?;
            take = !s.above(m.u32(MOVED)?, d)?;
        }
        if take {
            Guest(&mut *r.g).set_u32(rec.wrapping_add(8), frame)?;
        }
        (rec, b, unlit, force, take)
    };
    let mut sampled = false;
    if take {
        // 0x0003e13f..0x0003e146: below the four saved registers and the
        // 0x14 bytes of locals, the byte and the output, then the call.
        let at = entry.wrapping_sub(0x30);
        let out = rec.wrapping_add(0x30);
        let byte = u32::from(unlit);
        object::push_args(r, at, SAMPLE_RETURN, &[byte, out]).map_err(fault)?;
        // The render's sample: our lightmap bundle where it is drawn
        // (`crate::sim_lightmap::bundle`).
        let sampled_now = {
            let _render = crate::sim_lightmap::bundle::render_scope();
            // Only objects that keep their lighting can pay for a wider
            // footprint once. A moving object's update stays one sample.
            let offsets = if r.u8(b.wrapping_add(0xc1)).map_err(fault)? & 1 != 0 {
                let definition = r.tag(r.u32(b).map_err(fault)?).map_err(fault)?;
                let kind = r.u16(definition).map_err(fault)?;
                crate::render::level_light::footprint(&Guest(&mut *r.g), kind)
            } else {
                &[]
            };
            object::sample_with_offsets(r, at, object, [byte, out], offsets).map_err(fault)?
        };
        if sampled_now {
            sampled = true;
            let mut m = Guest(&mut *r.g);
            m.set_u8(rec.wrapping_add(2), 1)?;
            let centre = m.bytes(b.wrapping_add(0x30), 12)?;
            m.write(rec.wrapping_add(0x10), &centre)?;
        }
    }
    let mut m = Guest(&mut *r.g);
    // Not retail: a level that lights its objects itself
    // (`crate::render::level_light`) gives the light for the body's
    // bounding sphere (`+0x30`, `+0x3c`), sampled or not.
    let level = {
        let centre = vec3(&m, b.wrapping_add(0x30))?.map(f32::from_bits);
        let radius = f32::from_bits(m.u32(b.wrapping_add(0x3c))?);
        crate::render::level_light::answer(centre, radius)
    };
    let s = &mut r.sse;
    if m.u8(rec.wrapping_add(2))? == 0 {
        let Some(level) = level else {
            return Ok(Refresh::Unsampled);
        };
        light::write_level(&mut m, rec.wrapping_add(0x54), &level)?;
        m.set_u8(rec.wrapping_add(3), 1)?;
        return Ok(Refresh::Lit { sampled });
    }
    if m.u8(rec.wrapping_add(3))? != 0 && m.u8(BLEND)? != 0 && !force {
        // 0x0003e19e: the root's speed into the blend's share.
        let v = blend::velocity(&m, object)?;
        let mut x = X87::new(fpu.x87_control);
        blend::length(&mut x, v)?;
        x.arith_m(SUB, m.u32(SPEED_FLOOR)?)?;
        x.arith_m(MUL, m.u32(SPEED_SCALE)?)?;
        let mut share = x.fst_m32()?;
        let low = m.u32(LOW)?;
        x.fld(low)?;
        let below = blend::above(x.fcomip(1)?);
        x.fstp_st(0)?;
        let one = m.u32(blend::ONE)?;
        let mut step = None;
        if below {
            share = 0;
        } else if s.above(share, one)? {
            step = Some(one);
        } else if s.above(share, low)? {
            step = Some(share);
        }
        if step.is_none() {
            // 0x0003e1fd: far from the sample and moving, or always.
            let centre = vec3(&m, b.wrapping_add(0x30))?;
            let at = vec3(&m, rec.wrapping_add(0x10))?;
            blend::distance(&mut x, centre, at)?;
            x.fld(m.u32(NEAR)?)?;
            x.fxch(1)?;
            let far = blend::above(x.fcomip(1)?);
            x.fstp_st(0)?;
            if far && s.above(share, low)? || blend::typed_body(&m, object, ALWAYS_BLENDS)? != 0 {
                step = Some(share);
            }
        }
        if let Some(v) = step {
            let colour_step = s.mul(v, m.u32(COLOUR_STEP)?)?;
            let direction_step = s.mul(v, m.u32(DIRECTION_STEP)?)?;
            let (current, target) = (rec.wrapping_add(0x1c), rec.wrapping_add(0x30));
            blend::direction(&mut m, s, fpu.x87_control, current, target, direction_step)?;
            for o in [0x10, 0xc] {
                blend::colour(
                    &mut m,
                    s,
                    fpu,
                    current.wrapping_add(o),
                    target.wrapping_add(o),
                    colour_step,
                )?;
            }
        }
    } else {
        // 0x0003e28a: the fresh sample whole.
        let fresh = m.bytes(rec.wrapping_add(0x30), 0x14)?;
        m.write(rec.wrapping_add(0x1c), &fresh)?;
    }
    // 0x0003e2ae: the owner's kind and flags for the light build.
    let owner = m.u32(rec.wrapping_add(4))?;
    let (mut kind, mut flags) = (NONE, 0);
    if owner != NONE {
        let ob = body(&m, owner)?;
        let datum = m.u32(ob)?;
        let tags = m.u32(TAGS)?;
        let definition = m.u32(tags.wrapping_add(((datum & 0xffff) << 4) + 8))?;
        kind = i32::from(m.u16(definition)? as i16) as u32;
        if m.u32(ob.wrapping_add(4))? >> 13 & 1 != 0 {
            flags = 1;
        }
        if m.u8(definition.wrapping_add(2))? >> 1 & 1 != 0 {
            flags |= 1;
        }
    }
    light::build(
        &mut m,
        fpu,
        rec.wrapping_add(0x54),
        rec.wrapping_add(0x1c),
        kind,
        flags,
    )?;
    if let Some(level) = level {
        light::write_level(&mut m, rec.wrapping_add(0x54), &level)?;
    }
    m.set_u8(rec.wrapping_add(3), 1)?;
    Ok(Refresh::Lit { sampled })
}

fn vec3(m: &dyn GuestMemory, a: u32) -> Result<[u32; 3], Error> {
    Ok([
        m.u32(a)?,
        m.u32(a.wrapping_add(4))?,
        m.u32(a.wrapping_add(8))?,
    ])
}

#[cfg(test)]
mod tests;
