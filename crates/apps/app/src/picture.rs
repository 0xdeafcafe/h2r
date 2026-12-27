//! `render.picture`'s frame source (docs/extensions/agent/agent-api.md, "Picture
//! feed"): the newest frame of the handoff, read back on the asking thread
//! (the agent's picture worker), attached at [`agent_proto::picture::hub`]
//! for as long as the window or the headless host lives.
//!
//! On a Mac the same frame can instead be copied on the GPU into a pair of
//! shared surfaces ([`SurfacePair`], `render.picture.open {transport:
//! "surface"}`; docs/apps/studio/game-view.md, "Frames"): no readback and
//! no CPU copy.

use std::sync::{Arc, Mutex};

use agent_proto::picture::Grabbed;
use gfx::GfxContext;

use crate::frame::FrameSource;

#[cfg(any(target_vendor = "apple", windows, target_os = "android"))]
mod small;

/// What the readback needs, once the handoff is up (the window fills it
/// in at init; a headless host has it at once).
pub(crate) type Parts = Arc<Mutex<Option<(GfxContext, FrameSource)>>>;

/// Detaches the source when dropped.
pub(crate) struct Attached;

impl Drop for Attached {
    fn drop(&mut self) {
        agent_proto::picture::hub().detach();
    }
}

/// Attaches `parts` as the process's picture source.
pub(crate) fn attach(parts: Parts) -> Attached {
    #[cfg(any(target_os = "macos", windows))]
    {
        let parts = Arc::clone(&parts);
        agent_proto::picture::hub().attach_surfaces(Box::new(move || {
            // A device that cannot wrap the surfaces refuses at the open,
            // so the client opens a ring at once.
            if let Some((ctx, _)) = parts.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                gfx::surface::SharedSurface::supported(&ctx.device)?;
            }
            Ok(Box::new(SurfacePair::new(Arc::clone(&parts))) as Box<dyn agent_proto::picture_surface::SurfaceWriter>)
        }));
    }
    let counted = Arc::clone(&parts);
    agent_proto::picture::hub().attach_handoff(Box::new(move || {
        let parts = counted.lock().unwrap_or_else(|e| e.into_inner());
        let s = parts.as_ref()?.1.stats();
        Some(agent_proto::picture::Handoff { published: s.published, made: s.made, shown: s.shown, dropped: s.dropped })
    }));
    agent_proto::picture::hub().attach(Box::new(move |after, _| grab(&parts, after, |frame| (frame.texture.clone(), frame.size))));
    Attached
}

/// Attaches a device's frames as the process's picture source: each is made
/// smaller on the GPU before it is read back ([`small`]).
#[cfg(any(target_vendor = "apple", windows, target_os = "android"))]
pub(crate) fn attach_small(ctx: GfxContext, source: FrameSource) -> Attached {
    let halves = Mutex::new(small::Small::new(&ctx));
    let parts: Parts = Arc::new(Mutex::new(Some((crate::share_context(&ctx), source))));
    agent_proto::picture::hub().attach(Box::new(move |after, width| {
        let mut halves = halves.lock().unwrap_or_else(|e| e.into_inner());
        grab(&parts, after, |frame| halves.of(&ctx, frame, width))
    }));
    Attached
}

/// The newest published frame (or the loading picture) unless it is
/// `after`, read back from what `reads` makes of it. A source still
/// starting, or with no frame yet, has none.
fn grab(
    parts: &Parts,
    after: Option<u64>,
    reads: impl FnOnce(&crate::ShownFrame) -> (wgpu::Texture, (u32, u32)),
) -> Result<Option<Grabbed>, String> {
    let Some((ctx, source)) = parts.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return Ok(None);
    };
    let Some(frame) = source.peek() else {
        return Ok(None);
    };
    if after == Some(frame.seq) {
        return Ok(None);
    }
    let (texture, size) = reads(&frame);
    let (rgba, t) = gfx::readback::try_read_texture_timed(&ctx, &texture, wgpu::TextureAspect::All, 4, size)?;
    Ok(Some(Grabbed {
        seq: frame.seq,
        camera: frame.camera.map(picture_camera),
        size,
        rgba,
        read_us: [t.submit_us, t.wait_us, t.copy_us],
    }))
}

fn picture_camera(camera: gfx::present_camera::Camera) -> agent_proto::picture::PictureCamera {
    // Use the projection's vertical scale when the scene extracted it.
    let fov = match camera.projection_xy {
        Some([_, y, _, _]) if y.is_finite() && y.abs() > 0.0 => 2.0 * y.abs().recip().atan(),
        _ => camera.fov,
    };
    agent_proto::picture::PictureCamera {
        position: camera.position, forward: camera.forward, up: camera.up,
        fov, near: camera.near, far: camera.far,
    }
}

/// A surface picture's GPU side: the frame copied into one of three shared
/// surfaces, made again at the frame's size when it changes.
#[cfg(any(target_os = "macos", windows))]
pub(crate) struct SurfacePair {
    parts: Parts,
    pair: Option<Made>,
    generation: u64,
}

#[cfg(any(target_os = "macos", windows))]
struct Made {
    generation: u64,
    size: (u32, u32),
    surfaces: [gfx::surface::SharedSurface; SURFACES],
    textures: [wgpu::Texture; SURFACES],
}

#[cfg(any(target_os = "macos", windows))]
use agent_proto::picture_surface::SURFACES;

/// How long the copy may take on the GPU before the frame is given up.
#[cfg(any(target_os = "macos", windows))]
const COPY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(any(target_os = "macos", windows))]
impl SurfacePair {
    fn new(parts: Parts) -> SurfacePair {
        SurfacePair { parts, pair: None, generation: 0 }
    }

    fn make(&mut self, ctx: &GfxContext, size: (u32, u32)) -> Result<(), String> {
        use gfx::surface::SharedSurface;
        let surfaces = [SharedSurface::create(size)?, SharedSurface::create(size)?, SharedSurface::create(size)?];
        let usage = wgpu::TextureUsages::COPY_DST;
        let textures = [
            surfaces[0].texture(&ctx.device, "picture surface 0", usage)?,
            surfaces[1].texture(&ctx.device, "picture surface 1", usage)?,
            surfaces[2].texture(&ctx.device, "picture surface 2", usage)?,
        ];
        self.generation += 1;
        self.pair = Some(Made { generation: self.generation, size, surfaces, textures });
        Ok(())
    }
}

#[cfg(any(target_os = "macos", windows))]
impl agent_proto::picture_surface::SurfaceWriter for SurfacePair {
    fn write(&mut self, after: Option<u64>, slot: usize) -> Result<Option<agent_proto::picture_surface::Written>, String> {
        use agent_proto::picture_surface::{Pair, Written};
        let Some((ctx, source)) = self.parts.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
            return Ok(None);
        };
        let Some(frame) = source.peek() else {
            return Ok(None);
        };
        if after == Some(frame.seq) {
            return Ok(None);
        }
        if self.pair.as_ref().is_none_or(|p| p.size != frame.size) {
            self.make(&ctx, frame.size)?;
        }
        let made = self.pair.as_ref().expect("made above");
        let (w, h) = frame.size;
        let mut enc = ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("picture surface copy") });
        enc.copy_texture_to_texture(
            frame.texture.as_image_copy(),
            made.textures[slot].as_image_copy(),
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        ctx.queue.submit([enc.finish()]);
        // The frame is published only once the GPU has written it. The
        // wait is on the copy's callback, not inside `device.poll`: a wait
        // there holds wgpu's device lock until the GPU drains, and the
        // render thread's present would wait on it with every frame
        // (`gfx::readback::wait_for_callback`).
        let (tx, copied) = std::sync::mpsc::channel();
        ctx.queue.on_submitted_work_done(move || {
            let _ = tx.send(());
        });
        gfx::readback::wait_for_callback(&ctx.device, &copied, Some(COPY_TIMEOUT))
            .map_err(|e| format!("the picture surface copy: {e}"))?;
        Ok(Some(Written {
            seq: frame.seq,
            camera: frame.camera.map(picture_camera),
            pair: Pair {
                generation: made.generation,
                ids: [made.surfaces[0].id(), made.surfaces[1].id(), made.surfaces[2].id()],
                size: made.size,
            },
        }))
    }
}
