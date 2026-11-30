//! The billboard leaf `0x000480a0`'s two callers, in Rust
//! (docs/rewrites/native-render/objects/native-particles.md, "Billboards"): a light volume's
//! samples and a lens flare's reflections become billboards of the open
//! view's effects ([`frame_scene::effect::Billboard`]), drawn by the frame
//! graph's ribbon stage. The guest's material setups (`0x0004fe20`, the
//! reflection's bitmap and depth states) and the leaf never run.
//!
//! | Guest | Here |
//! |---|---|
//! | `0x0004f7e0(ecx bitmap, samples, count, image, cos, sin, chain, _, depth)` (`ret 0x20`), from the light volume `0x0004f010` and the lightning `0x000508d0` | [`sprites`]: one billboard a sample, its bitmap the call's, blend mode 3 |
//! | the reflection loop of `0x0002e9e0`, from `0x0002f023` to the billboard call's return `0x0002f24c` | [`reflection_billboard`]: one billboard, its bitmap the lens tag's (`+0x24`) image the reflection's (`+4`); the loop itself is `crate::flare_pass`, the hook at the site ([`reflection`]) reads the guest's frame |
//!
//! A call this cannot make a billboard of panics by name
//! (`light volume sprites: <cause>`, `flare reflection: <cause>`): the
//! chained sprites (`0x000501e0`, `0x00030830`), the depth-faded sprite
//! (`0x000484b0`), the default bitmap, a bitmap the host cannot register,
//! no open view.

use std::sync::Arc;

use frame_scene::effect::{Billboard, BillboardPass, EffectItem, EffectMaterial};
use guest_layout::memory::GuestMemory;
use guest_layout::points::scene_effects::{FLARE_REFLECTION_DRAW, FLARE_REFLECTION_NEXT};
use hooks::{Builder, Flow};

use crate::native_particles::HOST;

/// The blend mode both draws take (`0x000142f0`'s mode 3, `ONE`, `ONE`):
/// the light volume's `ONE`, `INVSRCALPHA` at alpha 0 and the flare pass's
/// `SRCALPHA`, `ONE` with the vertex alpha folded into the colour
/// (`ribbon_draw`'s mode 3 combiner) sum alike.
pub const BLEND: i16 = 3;

/// A light volume sample, as `0x0004f010` writes them (stride `0x18`):
/// the position, two sizes, the colour.
pub const SAMPLE: u32 = 0x18;

/// The sprites' arguments: stack words 0 to 7 of `0x0004f7e0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteCall {
    pub bitmap: u32,
    pub samples: u32,
    pub count: i32,
    pub image: i16,
    pub turn: [f32; 2],
    /// Word 5: the sprites turn along the chain of samples.
    pub chain: bool,
    /// Word 7: the depth-faded sprite (`0x000484b0`).
    pub depth: bool,
}

/// The call at `esp` (its return address's slot) with ECX `bitmap`.
pub fn sprite_call(mem: &dyn GuestMemory, esp: u32, bitmap: u32) -> Result<SpriteCall, &'static str> {
    let word = |k: u32| mem.u32(esp.wrapping_add(4 + 4 * k)).map_err(|_| "unread");
    Ok(SpriteCall {
        bitmap,
        samples: word(0)?,
        count: word(1)? as i32,
        image: word(2)? as u16 as i16,
        turn: [f32::from_bits(word(3)?), f32::from_bits(word(4)?)],
        chain: word(5)? as u8 != 0,
        depth: word(7)? as u8 != 0,
    })
}

/// The call's billboards. The leaf takes the larger size as its width and
/// the second as its height (`0x0004fd9f`..`0x0004fdd3`) and draws nothing
/// where either is not above zero.
pub fn sprites(mem: &dyn GuestMemory, call: &SpriteCall) -> Result<Vec<Billboard>, &'static str> {
    if call.chain {
        return Err("chain (0x000501e0, 0x00030830)");
    }
    if call.depth {
        return Err("depth_faded (0x000484b0)");
    }
    if call.bitmap == u32::MAX {
        return Err("default_bitmap");
    }
    let material = EffectMaterial { bitmap: call.bitmap, image: call.image, blend: BLEND, flags: 0, map_flags: 0 };
    let mut out = Vec::new();
    for i in 0..u32::try_from(call.count).unwrap_or(0) {
        let at = call.samples.wrapping_add(i * SAMPLE);
        let f = |o: u32| mem.u32(at.wrapping_add(o)).map(f32::from_bits).map_err(|_| "sample_unread");
        let (first, second) = (f(0xc)?, f(0x10)?);
        let width = if first > second { first } else { second };
        if !(width > 0.0 && second > 0.0) {
            continue;
        }
        out.push(Billboard {
            position: [f(0)?, f(4)?, f(8)?],
            extent: [width, second],
            turn: call.turn,
            colour: mem.u32(at.wrapping_add(0x14)).map_err(|_| "sample_unread")?,
            depth_tested: true,
            pass: BillboardPass::LightVolume,
            material,
        });
    }
    Ok(out)
}

/// `0x00131f40`: `alpha` and the three colour floats times 255, each
/// rounded to the nearest (even) integer as `fistp` does, red, green and
/// blue masked to a byte, packed as a `D3DCOLOR`.
pub fn pack(alpha: f32, rgb: [f32; 3]) -> u32 {
    let fistp = |v: f32| {
        let x = (f64::from(v) * 255.0).round_ties_even();
        if x.is_finite() && x >= f64::from(i32::MIN) && x <= f64::from(i32::MAX) { x as i32 as u32 } else { 0x8000_0000 }
    };
    let [r, g, b] = rgb.map(|c| fistp(c) & 0xff);
    b | g << 8 | r << 16 | fistp(alpha) << 24
}

/// What the reflection loop of `0x0002e9e0` has made when it reaches a
/// reflection's draw (`0x0002f023`): the guest's frame words, one value
/// each. Both the hook at the site ([`reflection`], from the stack) and
/// the Rust pass (`crate::flare_pass`, from its own arithmetic) fill it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReflectionFrame {
    /// The turn (`+0x10`), radians.
    pub angle: f32,
    /// The radius (`+0x14`).
    pub radius: f32,
    /// The tint (`+0x1c`).
    pub tint: [f32; 3],
    /// The scales (`+0x50`), the width's and the height's.
    pub scales: [f32; 2],
    /// The brightness (`+0x6c`).
    pub brightness: f32,
    /// The flare's axis (`+0x78`).
    pub axis: [f32; 3],
    /// The flare's point (`+0x44`).
    pub point: [f32; 3],
}

/// The loop's frame at the site: ESP the loop's frame. The frame holds the
/// turn (`+0x10`), the radius (`+0x14`), the tint (`+0x1c`), the scales
/// (`+0x50`), the brightness (`+0x6c`), the flare's axis (`+0x78`) and its
/// point (`+0x44`).
pub fn frame_at(mem: &dyn GuestMemory, esp: u32) -> Result<ReflectionFrame, &'static str> {
    let f = |o: u32| mem.u32(esp.wrapping_add(o)).map(f32::from_bits).map_err(|_| "unread");
    let three = |o: u32| Ok::<_, &'static str>([f(o)?, f(o + 4)?, f(o + 8)?]);
    Ok(ReflectionFrame {
        angle: f(0x10)?,
        radius: f(0x14)?,
        tint: three(0x1c)?,
        scales: [f(0x50)?, f(0x54)?],
        brightness: f(0x6c)?,
        axis: three(0x78)?,
        point: three(0x44)?,
    })
}

/// The reflection at the site: ESP the loop's frame, `lens` the lens tag
/// (EBX), `at` the reflection (EDI); see [`frame_at`] and
/// [`reflection_billboard`].
pub fn reflection(mem: &dyn GuestMemory, esp: u32, lens: u32, at: u32) -> Result<Billboard, &'static str> {
    reflection_billboard(mem, &frame_at(mem, esp)?, lens, at)
}

/// The billboard of the reflection `at` of the lens tag `lens` under
/// `frame`: the reflection holds its distance along the axis (`+8`), its
/// flags (`+0`, bit 3 depth tested), its image (`+4`) and `+0x20`.
pub fn reflection_billboard(mem: &dyn GuestMemory, frame: &ReflectionFrame, lens: u32, at: u32) -> Result<Billboard, &'static str> {
    let f = |a: u32| mem.u32(a).map(f32::from_bits).map_err(|_| "unread");
    let along = f(at.wrapping_add(8))?;
    let mut position = [0.0; 3];
    for (i, p) in position.iter_mut().enumerate() {
        *p = along * frame.axis[i] + frame.point[i];
    }
    let angle = frame.angle;
    let turn = if angle == 0.0 {
        [1.0, 0.0]
    } else {
        let a = f64::from(angle);
        [a.cos() as f32, a.sin() as f32]
    };
    let radius = frame.radius;
    let secondary = {
        let v = 1.0 - f(at.wrapping_add(0x20))?;
        if 0.0 > v {
            0.0
        } else if v > 1.0 {
            1.0
        } else {
            v
        }
    };
    let flags = mem.u16(at).map_err(|_| "unread")?;
    let material = EffectMaterial {
        bitmap: mem.u32(lens.wrapping_add(0x24)).map_err(|_| "unread")?,
        image: mem.u16(at.wrapping_add(4)).map_err(|_| "unread")? as i16,
        blend: BLEND,
        flags: 0,
        map_flags: 0,
    };
    Ok(Billboard {
        position,
        extent: [frame.scales[0] * radius, frame.scales[1] * radius],
        turn,
        colour: pack(frame.brightness, frame.tint),
        depth_tested: flags & 8 != 0,
        pass: BillboardPass::Reflection { secondary },
        material,
    })
}

/// Registers `billboards`' bitmap with the host and pushes each to the
/// open view; `Err` names the cause.
pub(crate) fn push(mem: &dyn GuestMemory, billboards: Vec<Billboard>) -> Result<(), &'static str> {
    let Some(first) = billboards.first() else { return Ok(()) };
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("no_host")?;
    host.register_bitmap(mem, first.material.bitmap, first.material.image)?;
    for b in billboards {
        crate::scene_step::push_effect(EffectItem::Billboard(b)).map_err(|_| "no_view")?;
    }
    Ok(())
}

fn sprites_call(cpu: &mut runtime::CpuAbi, ctx: &mut runtime::ExecCtx, _: u32) -> Result<runtime::TransferAbi, runtime::GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    {
        let mem = rt.memory();
        let made = sprite_call(&*mem, cpu.esp, cpu.ecx).and_then(|call| sprites(&*mem, &call)).and_then(|b| push(&*mem, b));
        if let Err(cause) = made {
            crate::gap::once(format_args!("light volume sprites: {cause}"));
        }
    }
    // AL: the bitmap bound (`0x0004fe06`..`0x0004fe0b`).
    cpu.eax = (cpu.eax & !0xff) | 1;
    ctx.memory().ret(cpu, 0x20)
}

pub(crate) fn build(b: &mut Builder) {
    b.raw()
        .implement(&guest_layout::points::LIGHT_VOLUME_SPRITES, "native_light_volume_sprites", sprites_call)
        .context_only().replaces_guest();
    b.raw()
        .before(&FLARE_REFLECTION_DRAW, "native_flare_reflection", |c| {
            let rt = Arc::clone(c.ctx.runtime());
            {
                let mem = rt.memory();
                let made = reflection(&*mem, c.cpu.esp, c.cpu.ebx, c.cpu.edi).and_then(|b| push(&*mem, vec![b]));
                if let Err(cause) = made {
                    crate::gap::once(format_args!("flare reflection: {cause}"));
                }
            }
            // As the guest leaves them past its state writes
            // (`0x0002f073`, `0x0002f17c`): EBP zero, ESI the device.
            c.cpu.ebp = 0;
            c.cpu.esi = 0;
            Ok(Flow::Return(runtime::TransferAbi::resume(FLARE_REFLECTION_NEXT)))
        })
        .generated_resumes(&[FLARE_REFLECTION_NEXT])
        .context_only();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const BASE: u32 = 0x0010_0000;
    const ESP: u32 = BASE + 0x100;
    const SAMPLES: u32 = BASE + 0x400;

    fn put(m: &mut FlatMemory, at: u32, v: f32) {
        m.set_u32(at, v.to_bits()).unwrap();
    }

    fn call_frame(m: &mut FlatMemory, count: u32, chain: u32, depth: u32) {
        for (k, w) in [SAMPLES, count, 0, 1f32.to_bits(), 0, chain, 0, depth].into_iter().enumerate() {
            m.set_u32(ESP + 4 + 4 * k as u32, w).unwrap();
        }
    }

    #[test]
    fn each_sample_is_a_billboard_of_its_larger_size_and_its_second() {
        let mut m = FlatMemory::new(BASE, 0x1000);
        call_frame(&mut m, 3, 0, 0);
        for (i, (a, b)) in [(4.0, 2.0), (1.0, 3.0), (5.0, 0.0)].into_iter().enumerate() {
            let at = SAMPLES + i as u32 * SAMPLE;
            put(&mut m, at, i as f32);
            put(&mut m, at + 0xc, a);
            put(&mut m, at + 0x10, b);
            m.set_u32(at + 0x14, 0x80ff_0000 + i as u32).unwrap();
        }
        let call = sprite_call(&m, ESP, 0xe001_0002).unwrap();
        assert_eq!((call.count, call.turn, call.chain, call.depth), (3, [1.0, 0.0], false, false));
        let b = sprites(&m, &call).unwrap();
        assert_eq!(b.len(), 2, "a sample of no height draws nothing");
        assert_eq!((b[0].extent, b[1].extent), ([4.0, 2.0], [3.0, 3.0]));
        assert_eq!((b[0].position, b[1].colour), ([0.0, 0.0, 0.0], 0x80ff_0001));
        assert_eq!((b[0].material.bitmap, b[0].material.blend, b[0].pass), (0xe001_0002, BLEND, BillboardPass::LightVolume));
    }

    #[test]
    fn the_unported_sprite_modes_are_named() {
        let mut m = FlatMemory::new(BASE, 0x1000);
        call_frame(&mut m, 1, 1, 0);
        assert_eq!(sprites(&m, &sprite_call(&m, ESP, 1).unwrap()), Err("chain (0x000501e0, 0x00030830)"));
        call_frame(&mut m, 1, 0, 1);
        assert_eq!(sprites(&m, &sprite_call(&m, ESP, 1).unwrap()), Err("depth_faded (0x000484b0)"));
        call_frame(&mut m, 1, 0, 0);
        assert_eq!(sprites(&m, &sprite_call(&m, ESP, u32::MAX).unwrap()), Err("default_bitmap"));
    }

    #[test]
    fn the_colour_packs_as_the_guests_fistp() {
        assert_eq!(pack(1.0, [1.0, 0.5, 0.0]), 0xffff_8000);
        assert_eq!(pack(0.5, [0.0, 0.0, 1.0]), 0x8000_00ff, "127.5 rounds to even");
        assert_eq!(pack(0.0, [2.0, -1.0, 0.0]), 0x00fe_0100, "red and green wrap at the byte");
    }

    #[test]
    fn a_reflection_sits_along_the_flares_axis() {
        const LENS: u32 = BASE + 0x800;
        const AT: u32 = BASE + 0x900;
        let mut m = FlatMemory::new(BASE, 0x1000);
        for (o, v) in [(0x10, 0.0), (0x14, 2.0), (0x1c, 1.0), (0x20, 1.0), (0x24, 1.0), (0x50, 1.0), (0x54, 0.5), (0x6c, 1.0)] {
            put(&mut m, ESP + o, v);
        }
        for (i, (axis, point)) in [(1.0, 10.0), (0.0, 20.0), (-1.0, 30.0)].into_iter().enumerate() {
            put(&mut m, ESP + 0x78 + 4 * i as u32, axis);
            put(&mut m, ESP + 0x44 + 4 * i as u32, point);
        }
        m.set_u32(LENS + 0x24, 0xe002_0003).unwrap();
        m.set_u32(AT, 8).unwrap();
        m.set_u32(AT + 4, 2).unwrap();
        put(&mut m, AT + 8, 0.5);
        put(&mut m, AT + 0x20, 0.25);
        let b = reflection(&m, ESP, LENS, AT).unwrap();
        assert_eq!(b.position, [10.5, 20.0, 29.5]);
        assert_eq!((b.extent, b.turn, b.colour, b.depth_tested), ([2.0, 1.0], [1.0, 0.0], u32::MAX, true));
        assert_eq!((b.material.bitmap, b.material.image), (0xe002_0003, 2));
        assert_eq!(b.pass, BillboardPass::Reflection { secondary: 0.75 });
    }
}
