//! The host of `render_bridge::native_fog_quad`: the planar fog's screen
//! quad as a stage in the view's `AfterLights` slot, over the bound view
//! colour and depth, and the other setup's texture-shader fog (view modes
//! 1, 4 and 5) over the same targets with the rasterizer's ramp bitmap
//! (docs/engine/native-render/world/native-water-fog.md, "The fog layers").
//!
//! While the volume draws the level's own mist, what either lays of the same
//! mist's plane is left out and the sky's own air laid alone ([`air`],
//! [`PlaneAside`]).

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use native_render::flare_gpu::DepthTest;
use native_render::fog_quad::{FogOtherDraw, FogOtherTarget, FogQuadDraw, FogQuadGpu, FogQuadTarget};
use render_bridge::native_fog_quad::{self, Host};

use crate::native_decals_glue::{DecalBitmap, map_bitmap, texture_view};
use crate::native_targets_glue::{encoded, push};
use frame_types::Slot;
use native_render::program::ViewInputs;
use native_render::{Stage, StageWork};

mod air;
use air::Laid;

/// The quad's programs on the device last recorded with.
static GPU: Mutex<Option<(wgpu::Device, FogQuadGpu)>> = Mutex::new(None);

/// The W clip a W-buffered draw takes: the setup sets `ZEnable(2)`, so
/// the fans are W-buffered whatever was bound.
fn w_test(view: &ViewInputs) -> DepthTest {
    match view.w_clip {
        Some((range, clamp)) => DepthTest { w_buffered: true, range, clamp },
        None => DepthTest { w_buffered: true, range: [0.0, f32::MAX], clamp: false },
    }
}

/// The quad's programs for `device`, made again when the device changes.
fn programs(device: &wgpu::Device) -> std::sync::MutexGuard<'static, Option<(wgpu::Device, FogQuadGpu)>> {
    let mut gpu = GPU.lock().unwrap_or_else(|e| e.into_inner());
    if gpu.as_ref().is_none_or(|(d, _)| d != device) {
        *gpu = Some((device.clone(), FogQuadGpu::new()));
    }
    gpu
}

/// The fog's final combiner constant 0 (ARGB: the colour, its alpha the
/// share it covers) under the live sun: under the 3D sky the fog goes with
/// the dome and takes the air's hue at night ([`native_render::atmosphere::screen_fog`]),
/// so it does not veil the sky and its bodies.
fn live_fog(mut combiner: [u32; native_render::fog_quad::WORDS]) -> [u32; native_render::fog_quad::WORDS] {
    let c = combiner[43];
    let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
    let given = [ch(16), ch(8), ch(0)];
    let (rgb, alpha) = native_render::atmosphere::screen_fog(given, ch(24));
    native_render::sky_compose::note(|s| {
        s.sky_3d = Some(native_render::day_cycle::sky_3d());
        let tint = native_render::atmosphere::noted_tint();
        s.tint = Some(tint.is_some());
        s.dome = tint.map(|t| t.dome);
        s.fog_in = Some([given[0], given[1], given[2], ch(24)]);
        s.fog_out = Some([rgb[0], rgb[1], rgb[2], alpha]);
    });
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    combiner[43] = byte(alpha) << 24 | byte(rgb[0]) << 16 | byte(rgb[1]) << 8 | byte(rgb[2]);
    combiner
}

/// The other setup's fog ramp (the rasterizer's bitmap `[[0x00485a80] + 0x14]`
/// at stage 2 of the block `0x00025e50` applies; its sample is the final
/// combiner's colour (`REG_T2` as the A, B, C, D inputs) and its alpha the
/// fog's coverage, so no constant of the block carries the fog) under the
/// live sun: under the 3D sky, as the dome gives way, the same law as
/// [`live_fog`] ([`native_render::atmosphere::SkyTint::screen_fog_texels`]).
/// The map's own ramp under the original sky and by day.
fn live_ramp(ramp: &Arc<DecalBitmap>) -> Arc<DecalBitmap> {
    let seen = ramp.strongest();
    let Some(tint) = native_render::atmosphere::screen_fog_tint().filter(|t| t.dome < 1.0) else {
        native_render::sky_compose::note(|s| (s.fog_other_in, s.fog_other_drawn) = (Some(seen), Some(seen)));
        return Arc::clone(ramp);
    };
    // The dome's share, the hue and the haze in 64ths, so a dusk's views are
    // few and the bytes made are the bytes the key names.
    let tint = quantized(&tint);
    // The texels also take the model's low-sky hue and the haze (`screen_fog`),
    // so the view made for them is keyed by those too, not the dome's step alone.
    let live = ramp.changed(ramp_salt(&tint), |texels| tint.screen_fog_texels(texels));
    native_render::sky_compose::note(|s| (s.fog_other_in, s.fog_other_drawn) = (Some(seen), Some(live.strongest())));
    Arc::new(live)
}

/// `tint` with the values the ramp's texels depend on rounded to the 64ths
/// [`ramp_salt`] keys by, so the transform and the key see the same values:
/// two raw hues in one bucket make one view with one set of bytes.
fn quantized(tint: &native_render::atmosphere::SkyTint) -> native_render::atmosphere::SkyTint {
    let q = |v: f32| (v.clamp(-4.0, 4.0) * 64.0).round() / 64.0;
    native_render::atmosphere::SkyTint {
        dome: (tint.dome.clamp(0.0, 1.0) * 64.0).round() / 64.0,
        hue: tint.hue.map(q),
        haze: tint.haze.map(q),
        ..*tint
    }
}

/// What the fog ramp's transformed texels depend on, as the key of the GPU
/// view made for them: the dome's share in 64ths and the hue and the haze to
/// a 64th (`SkyTint::screen_fog_texels`), so a changed hour at the same dome
/// step (dusk's orange against dawn's) is its own texture, and a slow drift
/// makes few views.
fn ramp_salt(tint: &native_render::atmosphere::SkyTint) -> u64 {
    let q = |v: f32| (v.clamp(-4.0, 4.0) * 64.0).round() as i32 as u32 as u64;
    let step = (tint.dome.clamp(0.0, 1.0) * 64.0).round() as u64;
    tint.hue.iter().chain(&tint.haze).fold(step, |h, v| h.wrapping_mul(0x0000_0100_0000_01b3) ^ q(*v))
}

struct FogQuadPass {
    draw: Arc<FogQuadDraw>,
}

impl Stage for FogQuadPass {
    fn name(&self) -> &'static str {
        "fog quad"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::Fog) }

    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> StageWork {
        // Once: what the quad lays over the sky, the 3D sky's bodies
        // among it (`frame_graph::sky_stage`, which logs where they draw).
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // The final combiner's constant 0 (`PSFinalCombinerConstant0`),
            // ARGB: the colour, its alpha the share it covers.
            let c = self.draw.combiner[43];
            let ch = |shift: u32| (c >> shift) & 0xff;
            logging::info!(
                target: "sky_bodies",
                "fog quad: first draw lays rgb ({}, {}, {}) alpha {} over the sky (constant0 {c:#010x}), rect {:?}, z {} w {}",
                ch(16),
                ch(8),
                ch(0),
                ch(24),
                self.draw.rect,
                self.draw.z,
                self.draw.w
            );
        });
        let mut live = (*self.draw).clone();
        live.combiner = live_fog(live.combiner);
        let (draw, test, guest, z_scale) = (Arc::new(live), w_test(view), view.guest_size, view.z_scale);
        let (device, queue, uploads, color, color_format, depth) =
            (t.device.clone(), t.queue.clone(), t.uploads.clone(), t.color.clone(), t.color_format, t.depth.clone());
        encoded(move |encoder| {
            let mut gpu = programs(&device);
            let Some((_, pass)) = gpu.as_mut() else { return };
            let target = FogQuadTarget {
                device: &device,
                queue: &queue,
                uploads: &uploads,
                color: &color,
                color_format,
                depth: &depth,
                guest,
                z_scale,
            };
            if let Err(why) = pass.record(target, encoder, &draw, test) {
                render_bridge::gap::once(format_args!("fog quad: {why}"));
            }
        })
    }
}

struct FogOtherPass {
    draw: Arc<FogOtherDraw>,
    /// Image 0 of the rasterizer's ramp bitmap, decoded when issued;
    /// `None` for the weather plate's block, which samples stage 0 alone.
    ramp: Option<Arc<DecalBitmap>>,
}

impl Stage for FogOtherPass {
    fn name(&self) -> &'static str {
        "fog other"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::Fog) }

    /// The strips test depth only when `[0x0048575d]` is 0
    /// (`FogOtherDraw::depth_test`).
    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> StageWork {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            logging::info!(
                target: "sky_bodies",
                "fog other: first draw (ramp {}) {}",
                self.ramp.is_some(),
                if self.draw.depth_test { "is depth tested and leaves the sky" } else { "lies over the sky" }
            );
        });
        let test = self.draw.depth_test.then(|| w_test(view));
        if self.draw.plate {
            // The weather plate (`0x0003a5c0`): no ramp; its colour is the
            // block's constants'. Noted as the ramp's strongest texel is.
            let share = native_render::atmosphere::screen_fog_share();
            let c = self.draw.combiner[43];
            let ch = |shift: u32| ((c >> shift) & 0xff) as f32 / 255.0;
            let given = [ch(16), ch(8), ch(0), ch(24)];
            native_render::sky_compose::note(|s| {
                s.plate = Some(true);
                s.fog_other_in = Some(given);
                s.fog_other_drawn = Some([given[0] * share, given[1] * share, given[2] * share, given[3] * share]);
            });
        } else {
            native_render::sky_compose::note(|s| s.plate = Some(false));
        }
        let ramp = self.ramp.as_ref().map(live_ramp).map(|b| texture_view(&t.device, &t.queue, &b));
        let mut live = (*self.draw).clone();
        live.combiner = live_fog(live.combiner);
        let (draw, guest, z_scale) = (Arc::new(live), view.guest_size, view.z_scale);
        let (device, queue, uploads, color, color_format, depth) =
            (t.device.clone(), t.queue.clone(), t.uploads.clone(), t.color.clone(), t.color_format, t.depth.clone());
        encoded(move |encoder| {
            let mut gpu = programs(&device);
            let Some((_, pass)) = gpu.as_mut() else { return };
            let target = FogOtherTarget {
                device: &device,
                queue: &queue,
                uploads: &uploads,
                color: &color,
                color_format,
                depth: &depth,
                guest,
                z_scale,
                ramp: ramp.as_ref(),
            };
            if let Err(why) = pass.record_other(target, encoder, &draw, test) {
                render_bridge::gap::once(format_args!("fog quad: {why}"));
            }
        })
    }
}

/// The view's fog with a plane in it that may be the level's own mist's: as
/// the game lays it, or, while the volume stands in for the plane
/// ([`crate::level_mist::stands_in`]), without it. Which is known when the frame
/// is recorded.
struct PlaneAside {
    game: Option<Box<dyn Stage>>,
    alone: Option<Box<dyn Stage>>,
}

impl Stage for PlaneAside {
    fn name(&self) -> &'static str {
        "fog, plane aside"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::Fog) }

    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> StageWork {
        let stands_in = crate::level_mist::stands_in(t.lighting);
        if stands_in {
            static ONCE: std::sync::Once = std::sync::Once::new();
            let alone = self.alone.is_some();
            ONCE.call_once(|| logging::info!(target: "mist", "the plane of the level's mist is left out of the screen's fog, the sky's own air laid: {alone}"));
        }
        match if stands_in { &mut self.alone } else { &mut self.game } {
            Some(stage) => stage.record(t, view),
            None => crate::native_world_glue::skipped(),
        }
    }
}

/// Places `game` where the view has no plane of fog, and else what lets go of
/// the plane when the volume draws it.
fn place(mem: &dyn GuestMemory, game: impl Stage + 'static) {
    if !(crate::level_mist::has_level_mist() && air::plane(mem)) {
        return push(mem, Slot::AfterLights, game);
    }
    // In mode 3 the air is layer 16's to place ([`place_air`]), which draws
    // whether or not the plane has a share of the screen.
    let alone = if air::mode(mem) == 3 { None } else { air_alone(mem) };
    push(mem, Slot::AfterLights, PlaneAside { game: Some(Box::new(game)), alone });
}

/// The sky's own air for a view over the level's mist or near its top (mode
/// 3): there the game fogs the level at layer 16 by the plane and the air
/// together, which the volume leaves out.
pub(crate) fn place_air(mem: &dyn GuestMemory) {
    if !(crate::level_mist::has_level_mist() && air::plane(mem) && air::mode(mem) == 3) {
        return;
    }
    if let Some(alone) = air_alone(mem) {
        push(mem, Slot::AfterLights, PlaneAside { game: None, alone: Some(alone) });
    }
}

/// The stage of the view's fog with no plane in it; `None` for none.
fn air_alone(mem: &dyn GuestMemory) -> Option<Box<dyn Stage>> {
    use scene_extract::fog_screen::{MXCSR, X87_CONTROL};
    let made = || -> Result<Option<Box<dyn Stage>>, &'static str> {
        let rect = engine::planar_fog::fan_rect(mem).map_err(|_| "unread")?;
        Ok(match air::alone(mem, rect, (MXCSR, X87_CONTROL))? {
            None => None,
            Some(Laid::Quad(draw)) => Some(Box::new(FogQuadPass { draw: Arc::new(draw) })),
            Some(Laid::Other(draw)) if draw.plate => Some(Box::new(FogOtherPass { draw: Arc::new(draw), ramp: None })),
            Some(Laid::Other(draw)) => {
                let bitmap = native_render::fog_quad::ramp_bitmap(&|a| mem.u32(a).ok())?;
                let ramp = Some(map_bitmap(mem, bitmap, 0)?);
                Some(Box::new(FogOtherPass { draw: Arc::new(FogOtherDraw { ramp: Some(bitmap), ..draw }), ramp }))
            }
        })
    };
    made().unwrap_or_else(|why| {
        render_bridge::gap::once(format_args!("fog quad: the air alone: {why}"));
        None
    })
}

struct Draw;

impl Host for Draw {
    fn draw(&self, mem: &dyn GuestMemory, draw: &FogQuadDraw) {
        place(mem, FogQuadPass { draw: Arc::new(draw.clone()) });
    }

    fn draw_other(&self, mem: &dyn GuestMemory, draw: &FogOtherDraw) {
        // Stage 2's ramp bitmap (`FogOtherDraw::ramp`, image 0) from the
        // map; none for the plate.
        let ramp = draw.ramp.map(|bitmap| map_bitmap(mem, bitmap, 0).unwrap_or_else(|why| native_fog_quad::unported(why)));
        place(mem, FogOtherPass { draw: Arc::new(draw.clone()), ramp });
    }
}

pub fn install() {
    native_fog_quad::set_host(Arc::new(Draw));
}

#[cfg(test)]
mod ramp_tests {
    use super::*;
    use native_render::atmosphere::SkyTint;

    /// The ramp's view follows the hour at one dome step: another hue (dusk
    /// against dawn) or haze is another key; the same is the same.
    #[test]
    fn the_ramps_view_is_keyed_by_its_hue_and_haze_too() {
        let dusk = SkyTint { dome: 0.5, hue: [1.4, 0.8, 0.5], haze: [0.9, 0.8, 0.7], ..SkyTint::NONE };
        let dawn = SkyTint { hue: [0.6, 0.9, 1.4], ..dusk };
        let hazier = SkyTint { haze: [0.5, 0.5, 0.5], ..dusk };
        assert_eq!(ramp_salt(&dusk), ramp_salt(&dusk));
        assert_ne!(ramp_salt(&dusk), ramp_salt(&dawn), "another hue at the same dome step");
        assert_ne!(ramp_salt(&dusk), ramp_salt(&hazier), "another haze");
        let drift = SkyTint { hue: [1.401, 0.8, 0.5], ..dusk };
        assert_eq!(ramp_salt(&dusk), ramp_salt(&drift), "a drift under a 64th makes no new view");
        // The same key means the same bytes: the transform sees the rounded values.
        assert_eq!(quantized(&dusk).hue, quantized(&drift).hue, "one bucket, one set of applied values");
        assert_eq!(ramp_salt(&quantized(&dusk)), ramp_salt(&dusk), "rounding what the key rounds changes no key");
        let other_step = SkyTint { dome: 0.6, ..dusk };
        assert_ne!(ramp_salt(&dusk), ramp_salt(&other_step));
    }
}
