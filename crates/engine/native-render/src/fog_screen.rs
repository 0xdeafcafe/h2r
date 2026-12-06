//! The planar fog's screen pass (`0x00025d50`) recorded for a host with no
//! game (docs/apps/studio/editor-scenario.md, "The screen fog"): the
//! draws `scene_extract::fog_screen` places, as [`fog_quad`]'s, over the
//! host's colour and W-buffered depth after its world and objects.

use crate::fog_quad::{self, FogOtherDraw, FogQuadDraw};

/// What the pass draws this view.
#[derive(Clone, Debug, PartialEq)]
pub enum ScreenFog {
    /// No fan: the setup `skipped` or `none`, or the quad's gate
    /// (`quad_gate`) closed.
    Nothing(&'static str),
    /// Modes 2 and 3: the quad (`fog_quad::FogQuadGpu::record`).
    Quad(FogQuadDraw),
    /// Modes 1, 4 and 5: the weather plate's fan ([`FogOtherDraw::plate`])
    /// or the strip over the depth's words and the ramp
    /// (`fog_quad::FogQuadGpu::record_other`).
    Other(FogOtherDraw),
}

impl ScreenFog {
    /// The quad of a fan's block and corners in push order; `Err` names a
    /// fan that is not one quad (`fog_quad::Shape::cause`).
    pub fn quad(combiner: [u32; fog_quad::WORDS], positions: [[f32; 4]; 4]) -> Result<Self, &'static str> {
        FogQuadDraw::from_fan(combiner, positions).map(Self::Quad).map_err(|s| s.cause())
    }

    /// The other setup's fan: the plate's (`plate`, stage 0 alone) or the
    /// strip's, which samples the host's ramp at stage 2.
    pub fn other(
        combiner: [u32; fog_quad::WORDS],
        positions: [[f32; 4]; 4],
        coordinates: [[[f32; 4]; 4]; 4],
        depth_test: bool,
        plate: bool,
    ) -> Result<Self, &'static str> {
        FogOtherDraw::from_fan(combiner, positions, coordinates, depth_test)
            .map(|d| Self::Other(FogOtherDraw { plate, ramp: None, ..d }))
            .map_err(|s| s.cause())
    }
}

#[cfg(feature = "gpu")]
pub use gpu::ScreenFogGpu;

#[cfg(feature = "gpu")]
mod gpu {
    use super::ScreenFog;
    use crate::camera::RenderCamera;
    use crate::flare_gpu::DepthTest;
    use crate::fog_quad::{FogOtherTarget, FogQuadGpu, FogQuadTarget};

    /// The pass's programs and the ramp's texture on one device.
    #[derive(Default)]
    pub struct ScreenFogGpu {
        pass: FogQuadGpu,
        ramp: Option<Result<wgpu::TextureView, String>>,
    }

    impl ScreenFogGpu {
        pub fn new() -> Self {
            Self::default()
        }

        /// The strip's stage 2: image 0 of the rasterizer's ramp bitmap
        /// (`layers_load::LayersView::fog_ramp`), or why there is none.
        pub fn set_ramp(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, ramp: Result<&crate::gpu::Image, String>) {
            self.ramp = Some(ramp.map(|image| crate::gpu::texture(device, queue, image, "screen fog ramp")));
        }

        /// Records `draw` over `color` and `depth`: a `size` target whose
        /// depth is W-buffered as [`crate::program::ViewInputs::from_camera`]
        /// clips it for `camera` (view depth over far, D24's scale) and is
        /// bindable as a texture. `Ok(false)`: nothing drawn (no fan, or one
        /// the W clip culls); `Err` names why nothing could be.
        #[allow(clippy::too_many_arguments)]
        pub fn record(
            &mut self,
            device: &wgpu::Device,
            queue: &wgpu::Queue,
            uploads: &gfx::ring::SubmissionUploads,
            encoder: &mut wgpu::CommandEncoder,
            color: &wgpu::TextureView,
            color_format: wgpu::TextureFormat,
            depth: &wgpu::TextureView,
            camera: &RenderCamera,
            size: (u32, u32),
            draw: &ScreenFog,
        ) -> Result<bool, String> {
            let view = crate::program::ViewInputs::from_camera(camera, size);
            let test = match view.w_clip {
                Some((range, clamp)) => DepthTest { w_buffered: true, range, clamp },
                None => DepthTest { w_buffered: true, range: [0.0, f32::MAX], clamp: false },
            };
            match draw {
                ScreenFog::Nothing(_) => Ok(false),
                ScreenFog::Quad(q) => {
                    let t = FogQuadTarget { device, queue, uploads, color, color_format, depth, guest: size, z_scale: view.z_scale };
                    self.pass.record(t, encoder, q, test).map_err(str::to_owned)
                }
                ScreenFog::Other(d) => {
                    let ramp = match (&self.ramp, d.plate) {
                        (_, true) => None,
                        (Some(Ok(r)), false) => Some(r),
                        (Some(Err(why)), false) => return Err(why.clone()),
                        (None, false) => return Err("ramp_unread".into()),
                    };
                    let t = FogOtherTarget {
                        device,
                        queue,
                        uploads,
                        color,
                        color_format,
                        depth,
                        guest: size,
                        z_scale: view.z_scale,
                        ramp,
                    };
                    self.pass.record_other(t, encoder, d, d.depth_test.then_some(test)).map_err(str::to_owned)
                }
            }
        }
    }
}
