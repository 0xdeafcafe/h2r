//! The billboard leaf `0x000480a0`'s two callers, in Rust
//! (docs/rewrites/native-render/objects/native-particles.md, "Billboards"): a light volume's
//! samples and a lens flare's reflections become billboards of the open
//! view's effects ([`frame_scene::effect::Billboard`]), drawn by the frame
//! graph's ribbon stage. The guest's material setups (`0x0004fe20`, the
//! reflection's bitmap and depth states) and the leaf never run.
//!
//! | Guest | Here |
//! |---|---|
//! | `0x0004f7e0(ecx bitmap, samples, count, image, cos, sin, chain, option, depth)` (`ret 0x20`), from the light volume `0x0004f010` and the lightning `0x000508d0` | [`sprites`]: one billboard a sample, its bitmap the call's, blend mode 3; a chain (the lightning's) [`chained`]: one billboard a pair of samples, each turned along its pair |
//! | the reflection loop of `0x0002e9e0`, from `0x0002f023` to the billboard call's return `0x0002f24c` | [`reflection_billboard`]: one billboard, its bitmap the lens tag's (`+0x24`) image the reflection's (`+4`); the loop itself is `crate::flare_pass`, the hook at the site ([`reflection`]) reads the guest's frame |
//!
//! A call this cannot make a billboard of is a gap, logged once by name
//! (`light volume sprites: <cause>`, `flare reflection: <cause>`): the
//! depth-faded sprite (`0x000484b0`), a binding [`material`] cannot make
//! (no rasterizer glow for a layer with no bitmap, a bitmap with no
//! images), a chain longer than the leaf's frame holds, a bitmap the host
//! cannot register, no open view. A layer with no bitmap draws the
//! rasterizer data's glow, as the leaf binds it. `render.scene` counts
//! the sprites pushed and the refusals by cause ([`counters`]).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use frame_scene::effect::{Billboard, BillboardPass, EffectItem, EffectMaterial};
use guest_layout::entry::{Cx, EntryError, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::scene_effects::{FLARE_REFLECTION_DRAW, FLARE_REFLECTION_NEXT};
use hooks::Builder;

use crate::native_particles::HOST;

/// The blend mode both draws take (`0x000142f0`'s mode 3, `ONE`, `ONE`):
/// the light volume's `ONE`, `INVSRCALPHA` at alpha 0 and the flare pass's
/// `SRCALPHA`, `ONE` with the vertex alpha folded into the colour
/// (`ribbon_draw`'s mode 3 combiner) sum alike.
pub const BLEND: i16 = 3;

/// A light volume sample, as `0x0004f010` writes them (stride `0x18`):
/// the position, two sizes, the colour.
pub const SAMPLE: u32 = 0x18;

/// The chain's sample maker `0x000501e0` (ECX a sample, ESI the sample it
/// makes, DL word 6; `ret`), called for each pair of samples
/// (`0x0004f8c3`).
pub const CHAIN_SAMPLE: u32 = 0x0005_01e0;
/// The direction's projection `0x00030830` (ECX the view `0x004b9e14`,
/// EDX the made sample, ESI the direction, EBX the result's two floats;
/// the matrix `0x004b9ecc`, 1, 1 on the stack; AL whether it projects),
/// called at `0x0004f969`.
pub const CHAIN_PROJECT: u32 = 0x0003_0830;
const CHAIN_VIEW: u32 = 0x004b_9e14;
const CHAIN_MATRIX: u32 = 0x004b_9ecc;
/// The image's 1.0 (`0x0045dbc0`) and the shortest direction it
/// normalises (`0x0045dbdc`).
const ONE: u32 = 0x0045_dbc0;
const SHORTEST: u32 = 0x0045_dbdc;
/// The samples a chain has room for: the leaf's frame holds 256 turns
/// (`+0xc8`) and 255 made samples (`+0x8c8`).
pub const CHAIN_MAX: i32 = 256;
/// The leaf's frame (`0x20b8` and its four saves), which the chain's
/// scratch takes below the call's return address: the direction at `+0`,
/// the projection at `+0x10`, the made samples at `+0x100`.
const CHAIN_FRAME: u32 = 0x20c8;

/// Image entries the chain ([`chained`]) calls.
pub const GUEST_CALLS: &[u32] = &[CHAIN_SAMPLE, CHAIN_PROJECT];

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
    /// Word 6: the chain's sample maker's DL.
    pub chain_option: bool,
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
        chain_option: word(6)? as u8 != 0,
        depth: word(7)? as u8 != 0,
    })
}

/// The call's billboards when it is not a chain ([`chained`] makes a
/// chain's). The leaf takes the larger size as its width and the second
/// as its height (`0x0004fd9f`..`0x0004fdd3`) and draws nothing where
/// either is not above zero; each turns by the call's words 3 and 4.
pub fn sprites(mem: &dyn GuestMemory, call: &SpriteCall) -> Result<Vec<Billboard>, &'static str> {
    if call.chain {
        return Err("chain (0x000501e0, 0x00030830)");
    }
    let material = material(mem, call)?;
    billboards(mem, &material, call.samples, call.count, |_| call.turn)
}

/// `[0x00485a80]`: the globals' first rasterizer data element (zero when
/// the block is empty), whose glow bitmap
/// ([`tags::material::RASTERIZER_GLOW`]) the leaf binds for a call with
/// no bitmap.
pub const RASTERIZER: u32 = 0x0048_5a80;

/// The material the call's sprites draw with: the bitmap and image the
/// leaf binds (`0x0004f831`..`0x0004f857`), blend mode 3.
///
/// A call's bitmap (ECX, the layer's `+8`, passed at `0x0004f787`) of -1
/// binds the rasterizer data's glow (`mov ecx, [0x00485a80]`,
/// `mov eax, [ecx + 0x34]`, then `0x00014480`); any other binds through
/// `0x00014560`. Both wrap the image (word 2) by the bitmap's image count
/// (`bitm +0x44`, `idiv`: the remainder takes the image's sign) before
/// `0x00137550` finds it.
///
/// Refused by name: the depth-faded sprite (`0x000484b0`); a call with no
/// bitmap when the globals have no rasterizer data
/// (`default_bitmap_no_rasterizer`: `[0x00485a80]` zero, where retail's
/// read faults) or its glow is unset (`default_bitmap_unset`:
/// `0x00014480` binds nothing and the guest draws with the texture the
/// stage held); a bitmap with no images (`bitmap_no_images`) or an image
/// that wraps below zero (`image_negative`: `0x00137550` finds none and
/// the stage keeps its texture).
pub fn material(mem: &dyn GuestMemory, call: &SpriteCall) -> Result<EffectMaterial, &'static str> {
    if call.depth {
        return Err("depth_faded (0x000484b0)");
    }
    let bitmap = if call.bitmap == u32::MAX {
        let element = mem.u32(RASTERIZER).map_err(|_| "rasterizer_unread")?;
        if element == 0 {
            return Err("default_bitmap_no_rasterizer");
        }
        let glow = mem
            .u32(element.wrapping_add(tags::material::RASTERIZER_GLOW))
            .map_err(|_| "rasterizer_unread")?;
        if glow == u32::MAX {
            return Err("default_bitmap_unset");
        }
        glow
    } else {
        call.bitmap
    };
    // `mov ecx, [0x004e3b44]`; `mov eax, [(datum & 0xffff) * 16 + ecx + 8]`.
    let instances = mem.u32(engine::particle_walk::TAGS).map_err(|_| "bitmap_unread")?;
    let data = mem
        .u32(instances.wrapping_add((bitmap & 0xffff) << 4).wrapping_add(8))
        .map_err(|_| "bitmap_unread")?;
    let count = mem.u32(data.wrapping_add(0x44)).map_err(|_| "bitmap_unread")? as i32;
    if count <= 0 {
        return Err("bitmap_no_images");
    }
    let image = i32::from(call.image) % count;
    if image < 0 {
        return Err("image_negative");
    }
    Ok(EffectMaterial { bitmap, image: image as i16, blend: BLEND, flags: 0, map_flags: 0 })
}

/// The direction from the chain's sample at `sample` to the next
/// (`0x0004f8c8`..`0x0004f94b`): the difference, normalised by `one`
/// over its length unless the length is below `shortest`. The length is
/// the x87's (`fsqrt` of the squares summed x, z, y, at the game's 53-bit
/// precision: an `f64`), stored to an `f32` before the SSE divide.
pub fn chain_direction(mem: &dyn GuestMemory, sample: u32, one: f32, shortest: f32) -> Result<[f32; 3], &'static str> {
    let f = |o: u32| mem.u32(sample.wrapping_add(o)).map(f32::from_bits).map_err(|_| "sample_unread");
    let d = [f(SAMPLE)? - f(0)?, f(SAMPLE + 4)? - f(4)?, f(SAMPLE + 8)? - f(8)?];
    let square = |c: f32| f64::from(c) * f64::from(c);
    let length = (square(d[0]) + square(d[2]) + square(d[1])).sqrt();
    if f64::from(shortest) > length.abs() {
        return Ok(d);
    }
    let scale = one / length as f32;
    Ok(d.map(|c| scale * c))
}

/// The turn a projected direction gives (`0x0004f976`..`0x0004f9a7`):
/// the cosine and sine of `atan2(y, x)` (x87, here in `f64`), or none
/// (1, 0) when the projection failed.
pub fn chain_turn(projected: Option<[f32; 2]>) -> [f32; 2] {
    match projected {
        Some([x, y]) => {
            let angle = f64::from(y).atan2(f64::from(x));
            [angle.cos() as f32, angle.sin() as f32]
        }
        None => [1.0, 0.0],
    }
}

/// A chain's billboards (`0x0004f87b`..`0x0004f9e5`): for each pair of
/// samples the sample maker makes a sample from the first ([`CHAIN_SAMPLE`])
/// and the leaf turns it along the pair ([`chain_direction`] projected by
/// [`CHAIN_PROJECT`], [`chain_turn`]); the made samples, one fewer than
/// the call's, are the sprites. The made samples, the direction and the
/// projection are in the leaf's frame below the call's return address, as
/// the guest's.
pub async fn chained(cx: &Cx, call: &SpriteCall) -> Result<Result<Vec<Billboard>, &'static str>, EntryError> {
    if call.count > CHAIN_MAX {
        return Ok(Err("chain_count"));
    }
    let material = match cx.read(|m| material(m, call)) {
        Ok(material) => material,
        Err(cause) => return Ok(Err(cause)),
    };
    let pairs = call.count.saturating_sub(1).max(0);
    let frame = cx.entry().esp.wrapping_sub(CHAIN_FRAME);
    let (direction, projected, made) = (frame, frame + 0x10, frame + 0x100);
    let (one, shortest) = cx.read(|m| Ok::<_, MemFault>((m.f32(ONE)?, m.f32(SHORTEST)?)))?;
    let mut turns = Vec::with_capacity(pairs as usize);
    for i in 0..pairs as u32 {
        let (sample, out) = (call.samples.wrapping_add(i * SAMPLE), made + i * SAMPLE);
        let make = GuestCall::new(CHAIN_SAMPLE)
            .ecx(sample)
            .esi(out)
            .edx(u32::from(call.chain_option))
            .reserve(CHAIN_FRAME);
        cx.call(make).await?;
        let d = match cx.read(|m| chain_direction(m, sample, one, shortest)) {
            Ok(d) => d,
            Err(cause) => return Ok(Err(cause)),
        };
        cx.write(|m| -> Result<(), MemFault> {
            for (k, c) in d.into_iter().enumerate() {
                m.set_u32(direction + 4 * k as u32, c.to_bits())?;
            }
            Ok(())
        })?;
        let project = GuestCall::new(CHAIN_PROJECT)
            .ecx(CHAIN_VIEW)
            .edx(out)
            .esi(direction)
            .ebx(projected)
            .args([CHAIN_MATRIX, 1, 1])
            .reserve(CHAIN_FRAME);
        let al = cx.call(project).await?.eax as u8;
        let result = if al != 0 {
            Some(cx.read(|m| Ok::<_, MemFault>([m.f32(projected)?, m.f32(projected + 4)?]))?)
        } else {
            None
        };
        turns.push(chain_turn(result));
    }
    Ok(cx.read(|m| billboards(m, &material, made, pairs, |i| turns[i as usize])))
}

/// The billboards of `count` samples at `samples` drawn with `material`,
/// the sample `i`'s turn `turn(i)`.
fn billboards(
    mem: &dyn GuestMemory,
    material: &EffectMaterial,
    samples: u32,
    count: i32,
    turn: impl Fn(u32) -> [f32; 2],
) -> Result<Vec<Billboard>, &'static str> {
    let material = *material;
    let mut out = Vec::new();
    for i in 0..u32::try_from(count).unwrap_or(0) {
        let at = samples.wrapping_add(i * SAMPLE);
        let f = |o: u32| mem.u32(at.wrapping_add(o)).map(f32::from_bits).map_err(|_| "sample_unread");
        let (first, second) = (f(0xc)?, f(0x10)?);
        let width = if first > second { first } else { second };
        if !(width > 0.0 && second > 0.0) {
            continue;
        }
        out.push(Billboard {
            position: [f(0)?, f(4)?, f(8)?],
            extent: [width, second],
            turn: turn(i),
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

/// The sprite leaf `0x0004f7e0`: its billboards pushed, a chain's made
/// through the guest's sample maker and projection ([`chained`]). AL 1,
/// the bitmap bound (`0x0004fe06`..`0x0004fe0b`); `ret 0x20`.
fn sprites_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let call = cx.read(|m| sprite_call(m, e.esp, e.ecx));
        let made = match call {
            Ok(call) if call.chain => chained(&cx, &call).await?,
            Ok(call) => cx.read(|m| sprites(m, &call)),
            Err(cause) => Err(cause),
        };
        let pushed = made.and_then(|b| {
            let n = b.len() as u64;
            cx.read(|m| push(m, b)).map(|()| n)
        });
        match pushed {
            Ok(n) => {
                SPRITES_PUSHED.fetch_add(n, Ordering::Relaxed);
                if call.is_ok_and(|c| c.bitmap == u32::MAX) {
                    SPRITES_GLOW.fetch_add(n, Ordering::Relaxed);
                }
            }
            Err(cause) => {
                refuse(cause);
                crate::gap::once(format_args!("light volume sprites: {cause}"));
            }
        }
        Ok(Ret::new((e.eax & !0xff) | 1, 0x20))
    })
}

/// Sprites the leaf pushed to the open view, and of those the ones that
/// bound the rasterizer's glow (a call with no bitmap, [`material`]).
static SPRITES_PUSHED: AtomicU64 = AtomicU64::new(0);
static SPRITES_GLOW: AtomicU64 = AtomicU64::new(0);
/// Leaf calls that drew nothing, by cause (its first word).
static SPRITES_REFUSED: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

fn refuse(cause: &'static str) {
    let name = cause.split(' ').next().unwrap_or(cause);
    *SPRITES_REFUSED.lock().unwrap_or_else(|e| e.into_inner()).entry(name).or_default() += 1;
}

/// `render.scene`: the sprite leaf's billboards pushed to the open view
/// (`scene_effect_sprites_pushed`), of those the ones drawn with the
/// rasterizer's glow (`scene_effect_sprites_glow`), and its calls that
/// drew nothing by cause (`scene_effect_sprites_refused_<cause>`, the
/// cause's first word: `depth_faded`, `chain_count`,
/// `default_bitmap_unset`, `bitmap_decode`, `no_view`, ...).
pub fn counters() -> Vec<(String, u64)> {
    let mut out = vec![
        ("scene_effect_sprites_pushed".to_owned(), SPRITES_PUSHED.load(Ordering::Relaxed)),
        ("scene_effect_sprites_glow".to_owned(), SPRITES_GLOW.load(Ordering::Relaxed)),
    ];
    let refused = SPRITES_REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    out.extend(refused.iter().map(|(cause, n)| (format!("scene_effect_sprites_refused_{cause}"), *n)));
    out
}

pub(crate) fn build(b: &mut Builder) {
    b.raw()
        .implement_async(&guest_layout::points::LIGHT_VOLUME_SPRITES, "native_light_volume_sprites", sprites_entry)
        .context_only()
        .replaces_guest();
    b.calls_guest_slice(GUEST_CALLS);
    b.raw()
        .implement(&FLARE_REFLECTION_DRAW, "native_flare_reflection", |cpu, ctx, _| {
            let rt = Arc::clone(ctx.runtime());
            {
                let mem = rt.memory();
                let made = reflection(&*mem, cpu.esp, cpu.ebx, cpu.edi).and_then(|b| push(&*mem, vec![b]));
                if let Err(cause) = made {
                    crate::gap::once(format_args!("flare reflection: {cause}"));
                }
            }
            // As the guest leaves them past its state writes
            // (`0x0002f073`, `0x0002f17c`): EBP zero, ESI the device.
            cpu.ebp = 0;
            cpu.esi = 0;
            Ok(runtime::TransferAbi::resume(FLARE_REFLECTION_NEXT))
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

    /// The tag instances (`[0x004e3b44]`) and the rasterizer data element
    /// (`[0x00485a80]`) the leaf's binding reads.
    const TABLE: u32 = BASE + 0x800;
    const ELEMENT: u32 = BASE + 0xa00;
    /// The layer's bitmap (index 2) and the rasterizer's glow (index 5).
    const LAYER: u32 = 0xe001_0002;
    const GLOW: u32 = 0xe005_0005;

    /// Memory that reaches the two globals, the layer's bitmap holding
    /// `layer` images and the glow `glow`.
    fn memory(layer: u32, glow: u32) -> FlatMemory {
        let mut m = FlatMemory::new(BASE, 0x0040_0000);
        m.set_u32(engine::particle_walk::TAGS, TABLE).unwrap();
        m.set_u32(RASTERIZER, ELEMENT).unwrap();
        m.set_u32(ELEMENT + tags::material::RASTERIZER_GLOW, GLOW).unwrap();
        for (index, data, count) in [(2, BASE + 0xb00, layer), (5, BASE + 0xc00, glow)] {
            m.set_u32(TABLE + index * 16 + 8, data).unwrap();
            m.set_u32(data + 0x44, count).unwrap();
        }
        m
    }

    #[test]
    fn each_sample_is_a_billboard_of_its_larger_size_and_its_second() {
        let mut m = memory(1, 1);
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
    }

    /// A layer with no bitmap (-1) draws with the rasterizer data's glow
    /// (`[[0x00485a80] + 0x34]`, `0x0004f848`), its image wrapped by the
    /// glow's image count as `0x00014480` does; a layer's own bitmap wraps
    /// the same way (`0x00014560`).
    #[test]
    fn a_layer_with_no_bitmap_draws_the_rasterizers_glow() {
        let mut m = memory(3, 4);
        call_frame(&mut m, 1, 0, 0);
        m.set_u32(SAMPLES + 0xc, 2f32.to_bits()).unwrap();
        m.set_u32(SAMPLES + 0x10, 2f32.to_bits()).unwrap();
        m.set_u32(ESP + 4 + 8, 6).unwrap();
        let glow = sprites(&m, &sprite_call(&m, ESP, u32::MAX).unwrap()).unwrap();
        assert_eq!(glow.len(), 1);
        assert_eq!((glow[0].material.bitmap, glow[0].material.image, glow[0].material.blend), (GLOW, 2, BLEND));
        let layer = sprites(&m, &sprite_call(&m, ESP, LAYER).unwrap()).unwrap();
        assert_eq!((layer[0].material.bitmap, layer[0].material.image), (LAYER, 0), "6 wraps by 3 images");
    }

    /// What the binding cannot draw is named: no rasterizer data, an unset
    /// glow, a bitmap with no images, an image that wraps below zero.
    #[test]
    fn a_binding_the_leaf_cannot_make_is_named() {
        let mut m = memory(0, 4);
        call_frame(&mut m, 1, 0, 0);
        let call = |m: &FlatMemory, bitmap| material(m, &sprite_call(m, ESP, bitmap).unwrap());
        assert_eq!(call(&m, LAYER), Err("bitmap_no_images"));
        m.set_u32(ESP + 4 + 8, 0xffff).unwrap();
        assert_eq!(call(&m, u32::MAX), Err("image_negative"), "-1 % 4 is -1");
        m.set_u32(ELEMENT + tags::material::RASTERIZER_GLOW, u32::MAX).unwrap();
        assert_eq!(call(&m, u32::MAX), Err("default_bitmap_unset"));
        m.set_u32(RASTERIZER, 0).unwrap();
        assert_eq!(call(&m, u32::MAX), Err("default_bitmap_no_rasterizer"));
    }

    #[test]
    fn a_chains_direction_is_normalised_unless_shorter_than_the_least() {
        let mut m = FlatMemory::new(BASE, 0x1000);
        for (i, p) in [[1.0, 2.0, 3.0], [4.0, 6.0, 3.0]].into_iter().enumerate() {
            for (k, c) in p.into_iter().enumerate() {
                put(&mut m, SAMPLES + i as u32 * SAMPLE + 4 * k as u32, c);
            }
        }
        assert_eq!(chain_direction(&m, SAMPLES, 1.0, 1e-4), Ok([0.6, 0.8, 0.0]));
        assert_eq!(chain_direction(&m, SAMPLES, 1.0, 6.0), Ok([3.0, 4.0, 0.0]), "shorter than the least: as it is");
        assert_eq!(chain_turn(None), [1.0, 0.0]);
        let [c, s] = chain_turn(Some([0.0, 2.0]));
        assert!(c.abs() < 1e-7 && s == 1.0, "{c} {s}");
    }

    /// A chain of three samples is two sprites: each pair's sample made by
    /// the guest's sample maker into the leaf's frame, turned by its
    /// projected direction, or not turned when the projection fails.
    #[test]
    fn a_chain_makes_a_sprite_of_each_pair_turned_along_it() {
        use guest_layout::entry::{self, Regs};
        use guest_layout::testing::FakeGuest;
        const STACK: u32 = 0x0030_0000;
        let mut g = FakeGuest::new();
        g.map(STACK - 0x3000, 0x4000).map(BASE, 0x1000).map(0x0045_d000, 0x1000);
        g.put_f32(ONE, 1.0).put_f32(SHORTEST, 1e-4);
        // The layer's bitmap, one image: the call's image 2 wraps to 0.
        g.map(0x004e_3000, 0x1000).put_u32(engine::particle_walk::TAGS, TABLE);
        g.put_u32(TABLE + 2 * 16 + 8, BASE + 0xb00).put_u32(BASE + 0xb00 + 0x44, 1);
        for (k, w) in [SAMPLES, 3, 2, 0, 0, 1, 1, 0].into_iter().enumerate() {
            g.put_u32(STACK + 4 + 4 * k as u32, w);
        }
        for i in 0..3 {
            g.put_f32(SAMPLES + i * SAMPLE, i as f32);
        }
        thread_local! {
            static PROJECTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        }
        PROJECTS.with(|p| p.set(0));
        let callee = |c: &GuestCall, m: &mut dyn GuestMemory| -> Regs {
            let mut eax = 0;
            match c.target {
                CHAIN_SAMPLE => {
                    // The made sample: the first's x plus 10, sizes 2 and 1.
                    let x = m.u32(c.ecx.unwrap()).map(f32::from_bits).unwrap();
                    let out = c.esi.unwrap();
                    for (o, v) in [(0, x + 10.0), (0xc, 2.0), (0x10, 1.0)] {
                        m.set_u32(out + o, f32::to_bits(v)).unwrap();
                    }
                    m.set_u32(out + 0x14, 0xff00_00ff).unwrap();
                    assert_eq!(c.edx, Some(1), "word 6 in DL");
                }
                CHAIN_PROJECT => {
                    assert_eq!((c.ecx, c.args.as_slice()), (Some(CHAIN_VIEW), &[CHAIN_MATRIX, 1, 1][..]));
                    let d = c.esi.unwrap();
                    assert_eq!(m.u32(d).map(f32::from_bits), Ok(1.0), "the unit direction");
                    let at = c.ebx.unwrap();
                    m.set_u32(at, 0).unwrap();
                    m.set_u32(at + 4, f32::to_bits(3.0)).unwrap();
                    eax = u32::from(PROJECTS.with(|p| p.replace(p.get() + 1)) == 0);
                }
                _ => {}
            }
            Regs { eax, ..Default::default() }
        };
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                let call = cx.read(|m| sprite_call(m, STACK, 0xe001_0002)).unwrap();
                let b = chained(&cx, &call).await?.unwrap();
                assert_eq!(b.len(), 2);
                assert_eq!(b.iter().map(|b| b.position[0]).collect::<Vec<_>>(), [10.0, 11.0]);
                assert!(b[0].turn[0].abs() < 1e-7 && b[0].turn[1] == 1.0, "turned up: {:?}", b[0].turn);
                assert_eq!(b[1].turn, [1.0, 0.0], "no projection: not turned");
                assert_eq!((b[0].extent, b[0].colour), ([2.0, 1.0], 0xff00_00ff));
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        let made: Vec<_> = run.calls.iter().filter(|c| c.target == CHAIN_SAMPLE).map(|c| (c.ecx, c.esi)).collect();
        let frame = STACK - CHAIN_FRAME;
        assert_eq!(
            made,
            [(Some(SAMPLES), Some(frame + 0x100)), (Some(SAMPLES + SAMPLE), Some(frame + 0x100 + SAMPLE))]
        );
    }

    #[test]
    fn a_chain_longer_than_the_frame_is_refused() {
        let call = SpriteCall { bitmap: 1, samples: 0, count: CHAIN_MAX + 1, image: 0, turn: [1.0, 0.0], chain: true, chain_option: false, depth: false };
        let fut = move |cx: Cx| -> EntryFuture {
            Box::pin(async move { Ok(Ret::new(u32::from(chained(&cx, &call).await? == Err("chain_count")), 0)) })
        };
        let g = guest_layout::testing::FakeGuest::new();
        let run = guest_layout::entry::testing::run(&fut, g, guest_layout::entry::Regs::default(), |_, _| Default::default());
        assert_eq!(run.result, Ok(Ret::new(1, 0)));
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
