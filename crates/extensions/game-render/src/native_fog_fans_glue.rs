//! The host of `render_bridge::native_fog_fans`: the second fog's fans as
//! stages where the guest's fan `0x00034420` would draw
//! (docs/graphics/retire-d3d-fog-fans.md). Each fan binds its own target
//! (`native_targets_glue::target_ref` of its header) and draws on it; a
//! fan that samples that target reads a copy of it. A bitmap stage's
//! texture is the image `0x000143c0` binds, decoded from the map
//! (`native_decals_glue::map_bitmap`).

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_types::{Slot, TargetRef};
use native_render::fog_fans::{FanTarget, FogFansGpu};
use native_render::frame_graph::targets::TARGET3_SLOT;
use native_render::glow::PostSurface;
use native_render::program::ViewInputs;
use native_render::{FrameOp, Stage, StageWork, frame_builder};
use render_bridge::native_fog_fans::{self, Fan, Host, Source};

use crate::native_decals_glue::{DecalBitmap, map_bitmap, texture_view};
use crate::native_targets_glue::{encoded, push, target_ref};

/// The fans' programs on the device last recorded with.
static GPU: Mutex<Option<(wgpu::Device, FogFansGpu)>> = Mutex::new(None);

/// What a stage reads on the GPU: the fan's own target, or a decoded image.
#[derive(Clone)]
enum Bound {
    Dest,
    /// Another target of the frame graph, sampled in place: the index
    /// into [`Stage::samples`]'s list, and its guest size (a fan's pixel
    /// coordinates are in the guest's).
    Target(usize, (u32, u32)),
    /// Target 3 (`[0x00509370]`): the guest's colour surface over the
    /// depth buffer's memory, so the view's depth as its `D24S8` words
    /// (`FogFansGpu::depth_words`). The index into [`Stage::samples`]'s
    /// list (the scene depth) and target 3's guest size.
    Depth(usize, (u32, u32)),
    Texture(Arc<DecalBitmap>),
}

struct FanPass {
    fan: Arc<Fan>,
    stages: [Option<Bound>; 4],
    /// The frame targets the [`Bound::Target`] stages sample, in order.
    sampled: Vec<TargetRef>,
}

impl Stage for FanPass {
    fn name(&self) -> &'static str {
        "fog fan"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::Fog) }

    fn samples(&self) -> Vec<TargetRef> {
        self.sampled.clone()
    }

    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> StageWork {
        let textures: [Option<(wgpu::TextureView, (u32, u32))>; 4] = self.stages.each_ref().map(|b| match b {
            Some(Bound::Texture(b)) => Some((texture_view(&t.device, &t.queue, b), b.size())),
            // A target the frame graph does not make samples nothing: the
            // fan names `fan_stage` once and draws nothing.
            Some(Bound::Target(n, size)) => t.sampled.get(*n).and_then(Option::as_ref).map(|l| (l.view.clone(), *size)),
            Some(Bound::Dest | Bound::Depth(..)) | None => None,
        });
        let dest_read = self.stages.each_ref().map(|b| matches!(b, Some(Bound::Dest)));
        // Target 3's stages: the scene depth sampled, made into words in
        // the encoder before the fan.
        let depth_read = self.stages.each_ref().map(|b| match b {
            Some(Bound::Depth(n, size)) => t.sampled.get(*n).and_then(Option::as_ref).map(|l| (l.view.clone(), *size)),
            _ => None,
        });
        let (fan, guest) = (Arc::clone(&self.fan), view.guest_size);
        let (device, queue, uploads, color, color_format) =
            (t.device.clone(), t.queue.clone(), t.uploads.clone(), t.color.clone(), t.color_format);
        encoded(move |encoder| {
            let mut gpu = GPU.lock().unwrap_or_else(|e| e.into_inner());
            if gpu.as_ref().is_none_or(|(d, _)| *d != device) {
                *gpu = Some((device.clone(), FogFansGpu::new()));
            }
            let Some((_, pass)) = gpu.as_mut() else { return };
            let mut views = textures.clone();
            for (n, depth) in depth_read.iter().enumerate() {
                let Some((depth, size)) = depth else { continue };
                match pass.depth_words(&device, encoder, depth) {
                    Ok(v) => views[n] = Some((v, *size)),
                    Err(why) => {
                        render_bridge::gap::once(format_args!("fog fans: {why}"));
                        return;
                    }
                }
            }
            for (n, dest) in dest_read.iter().enumerate() {
                if *dest {
                    // A fan that samples the target it draws into reads a copy.
                    match pass.snapshot(&device, encoder, &color) {
                        Ok(v) => views[n] = Some((v, guest)),
                        Err(why) => {
                            render_bridge::gap::once(format_args!("fog fans: {why}"));
                            return;
                        }
                    }
                }
            }
            let target = FanTarget {
                device: &device,
                queue: &queue,
                uploads: &uploads,
                dest: PostSurface { view: &color, guest_size: guest },
                dest_format: color_format,
                stages: views.each_ref().map(|v| v.as_ref().map(|(view, size)| (view, *size))),
            };
            if let Err(why) = pass.record(target, encoder, &fan.draw) {
                render_bridge::gap::once(format_args!("fog fans: {why}"));
            }
        })
    }
}

struct Draw;

impl Host for Draw {
    fn fan(&self, mem: &mut dyn GuestMemory, fan: &Fan) -> Result<(), &'static str> {
        let mut stages: [Option<Bound>; 4] = Default::default();
        let mut sampled = Vec::new();
        let dest = target_ref(&*mem, fan.dest, true);
        for (n, s) in fan.sources.iter().enumerate() {
            stages[n] = match *s {
                None => None,
                Some(Source::Surface(header)) if header == fan.dest => Some(Bound::Dest),
                Some(Source::Surface(header)) => {
                    // A surface that is the fan's own target by role reads a
                    // copy; another is the frame graph's target for it,
                    // sampled in place.
                    let r = target_ref(&*mem, header, true);
                    if r == dest {
                        Some(Bound::Dest)
                    } else if r == TargetRef::Slot(TARGET3_SLOT) {
                        // Target 3 aliases the depth buffer: its texels are
                        // the depth's words, not a colour target of the
                        // graph's (a fan that draws into it, `dl` clear,
                        // is the branch above and reads its own copy).
                        let size = native_render::frame_graph::targets::guest_target(r).map_or((0, 0), |t| t.size);
                        sampled.push(TargetRef::SceneDepth);
                        Some(Bound::Depth(sampled.len() - 1, size))
                    } else {
                        let size = native_render::frame_graph::targets::guest_target(r).map_or((0, 0), |t| t.size);
                        sampled.push(r);
                        Some(Bound::Target(sampled.len() - 1, size))
                    }
                }
                Some(Source::Bitmap { bitmap, image }) => Some(Bound::Texture(map_bitmap(&*mem, bitmap, image)?)),
            };
        }
        // The fan's setup selected its own target (`0x00014bc0`), so the fan
        // binds its target, colour only. `0x00025dc0` runs after the sorted
        // transparents (`0x0002c19a`): the transparents slot.
        frame_builder().push(FrameOp::Bind { colour: target_ref(&*mem, fan.dest, true), depth: TargetRef::None });
        push(&*mem, Slot::Transparents, FanPass { fan: Arc::new(fan.clone()), stages, sampled });
        Ok(())
    }
}

pub fn install() {
    native_fog_fans::set_host(Arc::new(Draw));
}
