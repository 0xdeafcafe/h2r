//! The walk as it read before [`super::walk`] read once (its "Read once"):
//! every word read where the guest reads it, field by field, and the
//! block's mask and records read word by word. Tests hold [`super::walk`]
//! to it, result for result.

use super::*;

fn evaluate(p: &mut Properties, x: &mut Model<'_>, e: u32, state: u32, once: bool, scale: u32) -> Result<(), Refused> {
    let per = |x: &Model<'_>, bit: u32| -> Result<bool, Refused> { Ok((x.u32(e.wrapping_add(0xb0))? & bit != 0) == once) };
    if per(&*x, 1)? {
        p.alpha = x.property(state, e.wrapping_add(0x68))?;
    }
    if per(&*x, 2)? {
        p.rgb = x.colour(state, e.wrapping_add(0x58))?;
    }
    if per(&*x, 4)? {
        let v = x.property(state, e.wrapping_add(0x48))?;
        p.size = x.mul(v, scale)?;
    }
    Ok(())
}

fn cache(x: &mut Model<'_>, state: u32, wanted: u32) -> Result<(), Refused> {
    let cached = x.u32(state + 0x44)?;
    let (s, l, p) = (x.u32(state + 0x48)?, x.u32(state + 0x4c)?, x.u32(state + 0x50)?);
    let mut bits = wanted & !cached;
    while bits != 0 {
        let i = bits.trailing_zeros();
        bits &= !(1 << i);
        let v = x.input(i, s, l, p)?;
        x.m.set_u32(state + 4 * i, v)?;
    }
    x.m.set_u32(state + 0x44, cached | wanted)?;
    Ok(())
}

pub(super) fn walk(m: &dyn GuestMemory, call: Call, mxcsr: u32, fcw: u16) -> Result<Walk, Refused> {
    let mut x = Model::new(m, mxcsr, fcw)?;
    let Call { system, location, callback, draw, state } = call;
    let def = definition(&mut x, system, 0)?;
    if system != x.u32(state + 0x48)? {
        let c = x.u32(state + 0x44)?;
        x.m.set_u32(state + 0x48, system)?;
        x.m.set_u32(state + 0x44, c & 0xffff_f98f)?;
    }
    if location != x.u32(state + 0x4c)? {
        let c = x.u32(state + 0x44)?;
        x.m.set_u32(state + 0x4c, location)?;
        x.m.set_u32(state + 0x44, c & 0xfffe_cf7f)?;
    }
    let mut emitted = Vec::new();
    let mut emitter = x.u32(location.wrapping_add(4))?;
    let mut k = 0u32;
    let mut steps = 0usize;
    while emitter != u32::MAX {
        steps += 1;
        let base = x.u32(x.u32(EMITTERS)?.wrapping_add(0x44))?;
        let instance = base.wrapping_add((emitter & 0xffff).wrapping_mul(0x4c));
        let mut particle = x.u32(instance.wrapping_add(4))?;
        let e = x.u32(def.wrapping_add(0x34))?.wrapping_add(k);
        if particle != u32::MAX {
            let one = x.u32(ONE)?;
            let mut props = Properties { alpha: 0, rgb: [0; 3], size: one };
            let scale = if (x.u16(system.wrapping_add(0xc))? >> 10) & 1 != 0 { local_size_scale(&x)? } else { one };
            let mask = x.u32(e.wrapping_add(0xb4))?;
            let local = x.u16(def.wrapping_add(0xc))? != 0;
            let frame = if local { Some(Frame::of(&mut x, instance, location)?) } else { None };
            let wanted_at = match callback {
                pe::ENTRY => 0x98,
                MODEL_ENTRY => 0xd8,
                _ => return Err(Refused::Callback(callback)),
            };
            cache(&mut x, state, mask & EMITTER_INPUTS)?;
            evaluate(&mut props, &mut x, e, state, true, scale)?;
            while particle != u32::MAX {
                steps += 1;
                if steps > LIMIT {
                    return Err(Refused::Unbounded);
                }
                let records = x.u32(x.u32(PARTICLES)?.wrapping_add(0x44))?;
                let p = records.wrapping_add((particle & 0xffff) << 6);
                let v3 = |x: &Model<'_>, at: u32| -> Result<[u32; 3], Refused> {
                    Ok([x.u32(at)?, x.u32(at.wrapping_add(4))?, x.u32(at.wrapping_add(8))?])
                };
                let mut position = v3(&x, p.wrapping_add(0x1c))?;
                let mut axis = v3(&x, p.wrapping_add(0x28))?;
                if let Some(f) = &frame {
                    position = f.point(&mut x, position)?;
                    axis = f.vector(&mut x, axis)?;
                }
                if p != x.u32(state + 0x50)? {
                    let c = x.u32(state + 0x44)?;
                    x.m.set_u32(state + 0x50, p)?;
                    x.m.set_u32(state + 0x44, c & 0xffff_07f0)?;
                }
                cache(&mut x, state, mask & CALLBACK_INPUTS)?;
                particle = x.u32(p.wrapping_add(4))?;
                evaluate(&mut props, &mut x, e, state, false, scale)?;
                let wanted = x.u32(x.u32(draw)?.wrapping_add(wanted_at))? & CALLBACK_INPUTS;
                cache(&mut x, state, wanted)?;
                let mut inputs = [0; 16];
                for (i, v) in inputs.iter_mut().enumerate() {
                    *v = x.u32(state + 4 * i as u32)?;
                }
                emitted.push(Emitted {
                    particle: p,
                    position,
                    axis,
                    size: props.size,
                    tint: [props.alpha, props.rgb[0], props.rgb[1], props.rgb[2]],
                    inputs,
                    cached: x.u32(state + 0x44)?,
                    words: x.u32(p.wrapping_add(0x14))?,
                    packed: x.u32(p.wrapping_add(0x3c))?,
                    lane: x.u16(p.wrapping_add(0x1a))?,
                });
            }
        }
        if steps > LIMIT {
            return Err(Refused::Unbounded);
        }
        emitter = x.u32(instance.wrapping_add(8))?;
        k = k.wrapping_add(0xb8);
    }
    Ok(Walk { emitted, writes: x.m.writes.into_map() })
}
