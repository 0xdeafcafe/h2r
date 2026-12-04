//! The native shadows' filter pass (an object shadow's filter quads, pushed
//! as a stage) and the filter targets' headers.

use crate::native_shadow_chain::Chain;
use guest_layout::memory::GuestMemory;
use gfx::external::{ExternalAttachments, ExternalEncoded};
use native_render::{
    program::ViewInputs,
    stage::{Stage, StageWork},
};
use std::sync::{Arc, Mutex};

/// The level-0 header of one filter target.
pub(crate) fn target_header(mem: &dyn GuestMemory, index: u32) -> Option<u32> {
    let descriptor = engine::shadow_constants::global::TARGETS
        .checked_add(index.checked_mul(engine::shadow_constants::global::TARGET_STRIDE)?)?;
    if mem.u32(descriptor + 0x88).ok()? == 0
        || mem.u8(descriptor + 0x95).ok()? != 0
        || mem.i32(descriptor + 0x78).ok()? <= 0
    {
        return None;
    }
    Some(descriptor + 0x18)
}

/// Where a filter pass's quad programs live.
pub(crate) enum FilterDrawer {
    /// One drawer per device, for an object shadow drawn from the scene
    /// (`native_lights_glue::scene`).
    Scene,
}

impl FilterDrawer {
    fn with<R>(
        &self,
        device: &wgpu::Device,
        f: impl FnOnce(&mut native_render::glow::QuadDrawer) -> R,
    ) -> Result<R, &'static str> {
        type Drawers = Vec<(wgpu::Device, Arc<Mutex<native_render::glow::QuadDrawer>>)>;
        static SCENE: Mutex<Drawers> = Mutex::new(Vec::new());
        match self {
            Self::Scene => {
                let drawer = {
                    let mut all = SCENE.lock().unwrap_or_else(|e| e.into_inner());
                    match all.iter().find(|(d, _)| d == device) {
                        Some((_, drawer)) => Arc::clone(drawer),
                        None => {
                            let drawer = Arc::new(Mutex::new(native_render::glow::QuadDrawer::new()));
                            all.push((device.clone(), Arc::clone(&drawer)));
                            drawer
                        }
                    }
                };
                let mut drawer = drawer.lock().map_err(|_| "shadow filter drawer poisoned")?;
                Ok(f(&mut drawer))
            }
        }
    }
}

/// An object shadow's filter quads (`0x000222a0`) between targets 10 and
/// 11, or a private chain's pair.
pub(crate) struct ShadowFilterPass {
    pub filter: frame_scene::ShadowFilter,
    pub drawer: FilterDrawer,
    /// A private chain's pair stands in for targets 10 and 11.
    pub chain: Option<Arc<Chain>>,
}

/// Targets 10 and 11 as the frame graph's levels the stage names in
/// `samples` (in that order): the filter's two slots at their guest size.
fn frame_slots(t: &ExternalAttachments) -> Result<[native_render::glow::PostSurface<'_>; 2], &'static str> {
    fn slot(t: &ExternalAttachments, at: usize, n: u8) -> Result<native_render::glow::PostSurface<'_>, &'static str> {
        let level = t.sampled.get(at).and_then(Option::as_ref).ok_or("shadow filter: no frame target")?;
        let size = native_render::frame_graph::targets::guest_target(frame_types::TargetRef::Game(n))
            .map(|g| g.size)
            .ok_or("shadow filter: no guest size")?;
        Ok(native_render::glow::PostSurface { view: &level.view, guest_size: size })
    }
    Ok([slot(t, 0, 10)?, slot(t, 1, 11)?])
}

impl ShadowFilterPass {
    fn prepare(&self, t: &ExternalAttachments) -> Result<ExternalEncoded, &'static str> {
        let Some(chain) = &self.chain else {
            // The frame graph's targets 10 and 11: the casters' mask and
            // the filter's other target, which the filter draws on and
            // copies back to 10.
            let slots = frame_slots(t)?;
            return self.drawer.with(&t.device, |drawer| {
                native_render::shadow_filter_gpu::prepare(&t.device, &t.queue, &t.uploads, drawer, &self.filter, slots)
            })?;
        };
        let pair = chain.pair_for(t.size).ok_or("private shadow pair missing")?;
        let encoded = self.drawer.with(&t.device, |drawer| {
            native_render::shadow_filter_gpu::prepare(
                &t.device,
                &t.queue,
                &t.uploads,
                drawer,
                &self.filter,
                pair.filter_slots(),
            )
        })??;
        chain.publish(&pair);
        Ok(encoded)
    }
}

impl Stage for ShadowFilterPass {
    fn name(&self) -> &'static str {
        "shadow_filter"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Shadows)
    }

    /// With no private chain the filter draws on the graph's targets 10
    /// and 11, which it names rather than binds.
    fn samples(&self) -> Vec<frame_types::TargetRef> {
        match self.chain {
            Some(_) => Vec::new(),
            None => vec![frame_types::TargetRef::Game(10), frame_types::TargetRef::Game(11)],
        }
    }

    fn record(&mut self, t: &ExternalAttachments, _view: &ViewInputs) -> StageWork {
        match self.prepare(t) {
            Ok(encoded) => StageWork::Encoded(encoded),
            Err(why) => panic!("shadows: filter pass: {why}"),
        }
    }
}
