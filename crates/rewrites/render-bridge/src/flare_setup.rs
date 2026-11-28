//! The flares' pass setup `0x0002dd30` in Rust (docs/graphics/render-loop.md,
//! "After"), and the stage texture commits under it, `0x0001cf50` and
//! `0x0001cf80`, for every caller. `render_scene_passes` calls the setup
//! after `0x00040870`; no arguments, `ret`.
//!
//! The setup's body (Code, `0x0002dd30..0x0002defd`):
//!
//! 1. The shader-draw cache cleared ([`pass_setup::layer_setup`]), the
//!    target `[0x00485602]` bound with its depth
//!    ([`crate::target_bind::bind`]), the stencil mode `0x00015370` with
//!    EBX 0 (a guest call: its setters store their slots).
//! 2. The stipple put back to full ([`stipple_row`] of 1.0) when the
//!    cached factor `[0x004b8494]` is not within `[0x0045dbdc]` of 1.0.
//! 3. Cull off, three simple states 0, depth on (2), two more simple
//!    states, no bias, `SampleAlpha` 0 ([`states`]).
//! 4. The four requested stage textures cleared and committed
//!    ([`commit_textures`]); the combiner block [`pass_setup::COMBINER`]
//!    zeroed with its count word and set inline (the device's own pixel
//!    shader, here [`pass_setup::combiner`]).
//! 5. The context's vertex program `[[[0x00485a80] + 0x5c] + 0x54]` kind 0
//!    loaded and the block committed ([`pass_setup::load`],
//!    [`pass_setup::commit`]).
//! 6. Outside view kinds 4..7, the flare walk `0x00020bb0` (native,
//!    `native_flare_query`) with `([0x004b9ed4], 0x1f, 0, 0, 1, 0x0002e540)`.
//!
//! No guest body that reaches the device runs. A call this cannot make
//! panics, named `flare_setup: <cause>`, `stage_textures: <cause>`.
//! Counted `flare_setup_calls` and `stage_textures_calls`.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::native_targets::{self, Arm, Host, STAGE_COMMITTED, STAGE_REQUESTED, unhandled};
use crate::pass_setup::{self, device, put, word};

/// The setup's target id word.
pub const TARGET: u32 = 0x0048_5602;
/// The stipple's cached factor, the tolerance and 1.0.
pub const STIPPLE_FACTOR: u32 = 0x004b_8494;
pub const STIPPLE_EPSILON: u32 = 0x0045_dbdc;
pub const ONE: u32 = 0x0045_dbc0;
/// `0x0001c290`'s scale and its 17 stipple patterns (`0x80` bytes each).
pub const STIPPLE_SCALE: u32 = 0x0044_541c;
pub const STIPPLE_PATTERNS: u32 = 0x0048_7288;
/// The view kind and the flare walk's first argument.
pub const VIEW_KIND: u32 = 0x0048_5898;
pub const FLARES: u32 = 0x004b_9ed4;
pub const FLARE_CALLBACK: u32 = 0x0002_e540;

/// Image entries this module calls.
pub const GUEST_CALLS: &[u32] = &[
    guest_layout::points::RENDER_STENCIL_MODE.base,
    guest_layout::points::VISIBILITY_WALK.base,
    FLARE_CALLBACK,
    DRAW_CALLBACK,
];

pub static FLARE_SETUP: Arm = Arm::new("flare_setup");
pub static STAGE_TEXTURES: Arm = Arm::new("stage_textures");
pub static DRAW_SETUP: Arm = Arm::new("flare_draw_setup");

type Cause = &'static str;

/// `0x0001c290(xmm0 factor)`: the stipple pattern for `factor`, its
/// `fistp` of `factor * [0x0044541c]` (nearest, ties even) clamped to
/// `0..=16`.
pub fn stipple_row(mem: &dyn GuestMemory, factor: f32) -> Result<u32, Cause> {
    let x = factor * f32::from_bits(word(mem, STIPPLE_SCALE)?);
    let r = f64::from(x).round_ties_even();
    // Out of range or NaN is the integer indefinite, negative.
    let i = if r.is_nan() || r < f64::from(i32::MIN) || r > f64::from(i32::MAX) {
        i32::MIN
    } else {
        r as i32
    };
    Ok(STIPPLE_PATTERNS + ((i.clamp(0, 16) as u32) << 7))
}

/// `0x0001cf50` (`changed`: each stage whose request differs from its
/// commit) or `0x0001cf80` (every stage): the stage's texture set to its
/// request, the commit updated.
pub fn commit_textures(
    mem: &mut dyn GuestMemory,
    host: &dyn Host,
    changed: bool,
) -> Result<(), Cause> {
    for stage in 0..4 {
        let requested = word(mem, STAGE_REQUESTED + 4 * stage)?;
        if changed && word(mem, STAGE_COMMITTED + 4 * stage)? == requested {
            continue;
        }
        device(host.texture(mem, stage, requested))?;
        put(mem, STAGE_COMMITTED + 4 * stage, requested)?;
    }
    Ok(())
}

/// Step 1's first two parts (the stencil call follows), `esp` the entry's.
pub fn begin(mem: &mut dyn GuestMemory, host: &dyn Host, esp: u32) -> Result<(), Cause> {
    pass_setup::layer_setup(mem, host)?;
    let target = mem.u16(TARGET).map_err(|_: MemFault| "unread")? as i16 as i32;
    crate::target_bind::bind(
        mem,
        host,
        target,
        0,
        true,
        esp.wrapping_sub(crate::view_setup::SCRATCH),
    )
}

/// Steps 2 to 4.
pub fn states(mem: &mut dyn GuestMemory, host: &dyn Host) -> Result<(), Cause> {
    use crate::device_state::render_state as slot;
    full_stipple(mem, host)?;
    let halo = |state: u32| pass_setup::HALO_STATES + 4 * state;
    put(mem, halo(147), 0)?;
    pass_setup::setter(mem, host, 147, 0)?;
    pass_setup::simple(mem, host, halo(0x43), 0x0004_0358, slot(0x43), 0)?;
    pass_setup::simple(mem, host, halo(0x3b), 0x0004_0304, slot(0x3b), 0)?;
    pass_setup::simple(mem, host, halo(0x3c), 0x0004_0300, slot(0x3c), 0)?;
    put(mem, halo(143), 2)?;
    pass_setup::setter(mem, host, 143, 2)?;
    pass_setup::simple(mem, host, halo(0x39), 0x0004_0354, slot(0x39), 0x203)?;
    pass_setup::simple(mem, host, halo(0x40), 0x0004_035c, slot(0x40), 0)?;
    pass_setup::no_bias(mem, host)?;
    put(mem, halo(158), 0)?;
    pass_setup::setter(mem, host, 158, 0)?;
    for stage in 0..4 {
        put(mem, STAGE_REQUESTED + 4 * stage, 0)?;
    }
    commit_textures(mem, host, true)?;
    for i in 0..pass_setup::COMBINER_WORDS {
        put(mem, pass_setup::COMBINER + 4 * i, 0)?;
    }
    put(mem, pass_setup::COMBINER + 4 * 53, 0x11001)?;
    pass_setup::combiner(mem, host, pass_setup::COMBINER)
}

/// Step 5's load.
pub fn program(mem: &mut dyn GuestMemory, host: &dyn Host) -> Result<(), Cause> {
    let table = word(
        mem,
        word(mem, pass_setup::CONTEXT)?.wrapping_add(pass_setup::CONTEXT_PROGRAMS),
    )?;
    let program = word(mem, table.wrapping_add(0x54))?;
    pass_setup::load(mem, host, pass_setup::BLOCK, program, 0).map(drop)
}

async fn setup(cx: Cx) -> EntryResult {
    FLARE_SETUP.call();
    let call = "flare_setup";
    let host = native_targets::installed(call);
    let esp = cx.entry().esp;
    cx.write(|m| begin(m, &*host, esp))
        .unwrap_or_else(|c| unhandled(call, c));
    cx.call(GuestCall::new(guest_layout::points::RENDER_STENCIL_MODE.base).ebx(0))
        .await?;
    cx.write(|m| states(m, &*host))
        .unwrap_or_else(|c| unhandled(call, c));
    cx.write(|m| program(m, &*host))
        .unwrap_or_else(|c| unhandled(call, c));
    pass_setup::commit(&cx, &*host, pass_setup::BLOCK).await?;
    let kind = cx.read(|m| m.i32(VIEW_KIND))?;
    if !(4..=7).contains(&kind) {
        let flares = cx.read(|m| m.u32(FLARES))?;
        let walk = GuestCall::new(guest_layout::points::VISIBILITY_WALK.base)
            .eax(flares)
            .args([flares, 0x1f, 0, 0, 1, FLARE_CALLBACK]);
        cx.call(walk).await?;
    }
    Ok(Ret::new(cx.entry().eax, 0))
}

fn textures_call(
    changed: bool,
) -> impl Fn(
    &mut runtime::CpuAbi,
    &mut runtime::ExecCtx,
    u32,
) -> Result<runtime::TransferAbi, runtime::GuestFault>
+ Send
+ Sync
+ 'static {
    move |cpu, ctx, _addr| {
        STAGE_TEXTURES.call();
        let host = native_targets::installed("stage_textures");
        let rt = std::sync::Arc::clone(ctx.runtime());
        {
            let mut mem = rt.memory();
            commit_textures(&mut *mem, &*host, changed)
                .unwrap_or_else(|cause| unhandled("stage_textures", cause));
        }
        ctx.memory().ret(cpu, 0)
    }
}

/// The draw pass's list (`0x0002e9e0` fills it): a byte, the entries
/// (16 bytes: the datum, then the position) and their count.
pub const DRAW_BYTE: u32 = 0x004c_19c0;
pub const DRAW_LIST: u32 = 0x004c_19c4;
pub const DRAW_COUNT: u32 = 0x004c_1a04;
/// The draw pass's walk callback.
pub const DRAW_CALLBACK: u32 = 0x0002_e9e0;

/// The draw pass's combiner words over the zeroed block, by word index.
pub const DRAW_COMBINER: [(u32, u32); 8] = [
    (54, 1),
    (53, 0x11002),
    (34, 0x0808_1524),
    (45, 0xc5),
    (35, 0x0c0c_0408),
    (46, 0xd4),
    (8, 0x050f_0004),
    (9, 0x0c0d_1400),
];

/// The stipple put back to full (step 2 of both setups).
fn full_stipple(mem: &mut dyn GuestMemory, host: &dyn Host) -> Result<(), Cause> {
    let one = f32::from_bits(word(mem, ONE)?);
    let factor = f32::from_bits(word(mem, STIPPLE_FACTOR)?);
    let epsilon = f32::from_bits(word(mem, STIPPLE_EPSILON)?);
    // `fcomip` then `ja`: an unordered compare sets it too.
    if !(epsilon > (factor - one).abs()) {
        let row = stipple_row(mem, one)?;
        device(host.stipple(mem, row))?;
        put(mem, STIPPLE_FACTOR, one.to_bits())?;
    }
    Ok(())
}

/// The flare draw pass `0x0002df00`'s states (Code, `0x0002df2e..0x0002e16a`):
/// the stipple, cull off, blend on, depth off (the inline depth test and
/// depth clip pushes), no bias, `SampleAlpha` 0, the textures cleared and
/// committed, its combiner set.
pub fn draw_states(mem: &mut dyn GuestMemory, host: &dyn Host) -> Result<(), Cause> {
    use crate::device_state::render_state as slot;
    full_stipple(mem, host)?;
    let halo = |state: u32| pass_setup::HALO_STATES + 4 * state;
    put(mem, halo(147), 0)?;
    pass_setup::setter(mem, host, 147, 0)?;
    for (state, header, value) in [
        (0x43, 0x0004_0358, 0x0001_0101),
        (0x3b, 0x0004_0304, 1),
        (0x3e, 0x0004_0344, 0x302),
        (0x3f, 0x0004_0348, 1),
        (0x4a, 0x0004_0350, 0x8006),
        (0x3c, 0x0004_0300, 0),
    ] {
        pass_setup::simple(mem, host, halo(state), header, slot(state), value)?;
    }
    put(mem, halo(143), 0)?;
    // The inline depth off (the W-buffer viewport refresh D3D makes when
    // it was 2 has no native reader).
    device(host.simple_state(mem, pass_setup::DEPTH_TEST, 0))?;
    let clip = word(mem, pass_setup::DEPTH_CLIP_VALUE)?;
    device(host.simple_state(mem, crate::scene_begin::DEPTH_CLIP, clip))?;
    put(mem, slot(143), 0)?;
    pass_setup::simple(mem, host, halo(0x39), 0x0004_0354, slot(0x39), 0x203)?;
    pass_setup::simple(mem, host, halo(0x40), 0x0004_035c, slot(0x40), 0)?;
    pass_setup::no_bias(mem, host)?;
    put(mem, halo(158), 0)?;
    pass_setup::setter(mem, host, 158, 0)?;
    for stage in 0..4 {
        put(mem, STAGE_REQUESTED + 4 * stage, 0)?;
    }
    commit_textures(mem, host, true)?;
    for i in 0..pass_setup::COMBINER_WORDS {
        put(mem, pass_setup::COMBINER + 4 * i, 0)?;
    }
    for (i, value) in DRAW_COMBINER {
        put(mem, pass_setup::COMBINER + 4 * i, value)?;
    }
    pass_setup::combiner(mem, host, pass_setup::COMBINER)
}

/// `0x0002df00`: as the flares' setup to the stencil mode, [`draw_states`],
/// the program, the walk with [`DRAW_CALLBACK`] (`0x0002e9e0` fills the
/// list), then each listed glow through `native_flare_draw::late_glow`.
/// EAX the list's count.
async fn draw_setup(cx: Cx) -> EntryResult {
    DRAW_SETUP.call();
    let call = "flare_draw_setup";
    let host = native_targets::installed(call);
    let esp = cx.entry().esp;
    cx.write(|m| begin(m, &*host, esp))
        .unwrap_or_else(|c| unhandled(call, c));
    cx.call(GuestCall::new(guest_layout::points::RENDER_STENCIL_MODE.base).ebx(0))
        .await?;
    cx.write(|m| draw_states(m, &*host))
        .unwrap_or_else(|c| unhandled(call, c));
    cx.write(|m| program(m, &*host))
        .unwrap_or_else(|c| unhandled(call, c));
    pass_setup::commit(&cx, &*host, pass_setup::BLOCK).await?;
    let flares = cx.write(|m| -> Result<u32, MemFault> {
        m.set_u8(DRAW_BYTE, 0)?;
        m.set_u32(DRAW_COUNT, 0)?;
        m.u32(FLARES)
    })?;
    let walk = GuestCall::new(guest_layout::points::VISIBILITY_WALK.base)
        .edx(flares)
        .args([flares, 0xf, 0, 0, 0, DRAW_CALLBACK]);
    cx.call(walk).await?;
    let count = cx.write(|m| -> Result<u32, MemFault> {
        // The glows do not change the count.
        let count = m.u32(DRAW_COUNT)?;
        for i in 0..(count as i32).max(0) as u32 {
            let entry = DRAW_LIST + 16 * i;
            let datum = m.u32(entry)?;
            crate::native_flare_draw::late_glow(m, datum, entry + 4);
        }
        Ok(count)
    })?;
    Ok(Ret::new(count, 0))
}

/// The counters `render.scene` reports.
pub fn counters() -> Vec<(String, u64)> {
    FLARE_SETUP
        .counters()
        .into_iter()
        .chain(STAGE_TEXTURES.counters())
        .chain(DRAW_SETUP.counters())
        .collect()
}

/// Places the setup's and the two commits' implementations
/// (`native_targets`' build).
pub fn place(b: &mut hooks::Builder<'_>) {
    use guest_layout::points;
    b.raw()
        .implement_async(
            &points::FLARE_PASS_SETUP,
            "native_flare_setup",
            |cx| -> EntryFuture { Box::pin(setup(cx)) },
        )
        .replaces_guest();
    b.raw()
        .implement_async(
            &points::FLARE_DRAW_SETUP,
            "native_flare_draw_setup",
            |cx| -> EntryFuture { Box::pin(draw_setup(cx)) },
        )
        .replaces_guest();
    b.raw()
        .implement(
            &points::STAGE_TEXTURES_COMMIT,
            "native_stage_textures_commit",
            textures_call(true),
        )
        .context_only();
    b.raw()
        .implement(
            &points::STAGE_TEXTURES_REBIND,
            "native_stage_textures_rebind",
            textures_call(false),
        )
        .context_only();
    b.calls_guest_slice(GUEST_CALLS);
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use guest_layout::memory::FlatMemory;

    use super::*;
    use crate::native_targets::Bind;

    #[derive(Default)]
    struct Device {
        textures: Mutex<Vec<(u32, u32)>>,
        stipples: Mutex<Vec<u32>>,
    }

    impl Host for Device {
        fn bind(&self, _: &mut dyn GuestMemory, _: Bind, _: u32, _: u32) -> bool {
            true
        }
        fn clear(&self, _: &mut dyn GuestMemory, _: u32, _: u32, _: u32, _: u32) -> bool {
            true
        }
        fn bound(&self) -> Option<[u32; 8]> {
            Some([0; 8])
        }
        fn texture(&self, _: &mut dyn GuestMemory, stage: u32, texture: u32) -> bool {
            self.textures.lock().unwrap().push((stage, texture));
            true
        }
        fn pixel_shader(&self, _: &mut dyn GuestMemory, _: u32) -> bool {
            true
        }
        fn render_state(&self, _: &mut dyn GuestMemory, _: u32, _: u32) -> bool {
            true
        }
        fn simple_state(&self, _: &mut dyn GuestMemory, _: u32, _: u32) -> bool {
            true
        }
        fn stipple(&self, _: &mut dyn GuestMemory, pattern: u32) -> bool {
            self.stipples.lock().unwrap().push(pattern);
            true
        }
    }

    fn mem() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        m.set_u32(ONE, 1f32.to_bits()).unwrap();
        m.set_u32(STIPPLE_EPSILON, 0.001f32.to_bits()).unwrap();
        m.set_u32(STIPPLE_SCALE, 16f32.to_bits()).unwrap();
        m
    }

    #[test]
    fn the_changed_commit_sets_only_stages_that_differ() {
        let (mut m, d) = (mem(), Device::default());
        m.set_u32(STAGE_REQUESTED + 4, 0x10).unwrap();
        m.set_u32(STAGE_REQUESTED + 8, 0x20).unwrap();
        m.set_u32(STAGE_COMMITTED + 8, 0x20).unwrap();
        commit_textures(&mut m, &d, true).unwrap();
        assert_eq!(*d.textures.lock().unwrap(), vec![(1, 0x10)]);
        assert_eq!(m.u32(STAGE_COMMITTED + 4).unwrap(), 0x10);
        commit_textures(&mut m, &d, false).unwrap();
        assert_eq!(
            d.textures.lock().unwrap().len(),
            5,
            "the rebind sets all four"
        );
    }

    #[test]
    fn the_stipple_is_put_back_only_when_off_full() {
        let (mut m, d) = (mem(), Device::default());
        assert_eq!(stipple_row(&m, 1.0).unwrap(), STIPPLE_PATTERNS + (16 << 7));
        assert_eq!(stipple_row(&m, -1.0).unwrap(), STIPPLE_PATTERNS);
        m.set_u32(STIPPLE_FACTOR, 0.5f32.to_bits()).unwrap();
        states(&mut m, &d).unwrap();
        assert_eq!(
            *d.stipples.lock().unwrap(),
            vec![STIPPLE_PATTERNS + (16 << 7)]
        );
        assert_eq!(m.f32(STIPPLE_FACTOR).unwrap(), 1.0);
        states(&mut m, &d).unwrap();
        assert_eq!(d.stipples.lock().unwrap().len(), 1);
        assert_eq!(m.u32(pass_setup::COMBINER + 4 * 53).unwrap(), 0x11001);
        assert_eq!(m.u32(crate::device_state::render_state(143)).unwrap(), 2);
    }
}
