//! The screen fog: the haze a game view blends over its finished world, so
//! what is far away takes the colour of the sky's fog (`0x00025d50`,
//! docs/apps/studio/level-view.md, "The screen fog"). It is a layer of the
//! frame's scene, over the sky and under the glass, as the game draws it.
//!
//! ```text
//!  the sky tag's fogs, the executable ─> Haze ─┐
//!  the world's ramp bitmap ────────────────────┴─> Fog ─> SceneLayer
//! ```

use std::sync::{Arc, Mutex};

use frame_types::{RenderCamera, Slot};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use level_frame::SceneLayer;
use native_render::Stage;
use native_render::fog_screen::{ScreenFog, ScreenFogGpu};
use native_render::program::ViewInputs;
use native_render::stage::StageWork;
use scenario_edit::render::lock;
use scene_extract::fog_screen::{Image, ScreenFan, ScreenView, SkyScreen, screen_fog};

/// What the fog is placed with: the executable's constants, and the fogs of
/// the scenario's sky.
#[derive(Clone)]
pub struct Haze {
    pub image: Result<Arc<Image>, String>,
    /// None: the scenario names no sky, so there is no fog.
    pub sky: Option<SkyScreen>,
}

/// The pass's programs, and why its last frame has no fog.
#[derive(Default)]
struct Drawn {
    gpu: ScreenFogGpu,
    error: Option<String>,
}

/// The screen fog of the open level.
pub struct Fog {
    image: Arc<Image>,
    sky: Option<SkyScreen>,
    drawn: Arc<Mutex<Drawn>>,
}

impl Fog {
    /// `ramp` is the bitmap the pass reads its thickness from.
    pub fn load(
        ctx: &gfx::GfxContext,
        haze: &Haze,
        ramp: Result<&native_render::gpu::Image, String>,
    ) -> Result<Self, String> {
        let image = haze.image.clone()?;
        let mut drawn = Drawn::default();
        drawn.gpu.set_ramp(&ctx.device, &ctx.queue, ramp);
        Ok(Self {
            image,
            sky: haze.sky,
            drawn: Arc::new(Mutex::new(drawn)),
        })
    }

    /// Why the last frame has no fog, when it should.
    pub fn gaps(&self) -> Vec<String> {
        let drawn = lock(&self.drawn);
        let error = drawn.error.iter();
        error.map(|why| format!("screen fog: {why}")).collect()
    }
}

impl SceneLayer for Fog {
    fn name(&self) -> &'static str {
        "screen fog"
    }

    fn build(
        &mut self,
        _: &mut frame_scene::SceneBuilder,
        camera: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        let Some(sky) = self.sky else {
            return Vec::new();
        };
        let pass = Pass {
            image: Arc::clone(&self.image),
            sky,
            camera: *camera,
            drawn: Arc::clone(&self.drawn),
        };
        vec![(Slot::AfterLights, Box::new(pass))]
    }
}

/// The fog of `sky` over the whole of a `size` picture, as the game places
/// it for a camera with these clip planes.
fn placed(
    image: &Image,
    sky: SkyScreen,
    (near, far): (f32, f32),
    size: (u32, u32),
) -> Result<ScreenFog, String> {
    let view = ScreenView {
        sky,
        near,
        far,
        size,
    };
    let (_, fan) = screen_fog(image, &view)?;
    let fog = match fan {
        ScreenFan::Nothing(why) => Ok(ScreenFog::Nothing(why)),
        ScreenFan::Quad {
            combiner,
            positions,
        } => ScreenFog::quad(combiner, positions),
        ScreenFan::Other {
            combiner,
            positions,
            coordinates,
            depth_test,
            plate,
        } => ScreenFog::other(combiner, positions, coordinates, depth_test, plate),
    };
    fog.map_err(str::to_owned)
}

/// One frame's fog.
struct Pass {
    image: Arc<Image>,
    sky: SkyScreen,
    camera: RenderCamera,
    drawn: Arc<Mutex<Drawn>>,
}

impl Stage for Pass {
    fn name(&self) -> &'static str {
        "screen fog"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Fog)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let (camera, size) = (self.camera, view.guest_size);
        let fog = match placed(&self.image, self.sky, (camera.near, camera.far), size) {
            Ok(fog) => fog,
            Err(why) => {
                lock(&self.drawn).error = Some(why);
                return StageWork::Encoded(native_render::frame_graph::nothing());
            }
        };
        let drawn = Arc::clone(&self.drawn);
        let (device, queue, uploads) = (t.device.clone(), t.queue.clone(), t.uploads.clone());
        let (color, color_format, depth) = (t.color.clone(), t.color_format, t.depth.clone());
        StageWork::Encoded(ExternalEncoded {
            ranges: 1,
            draws: 1,
            passes: 1,
            commands: Box::new(move |encoder| {
                let mut drawn = lock(&drawn);
                let recorded = drawn.gpu.record(
                    &device,
                    &queue,
                    &uploads,
                    encoder,
                    &color,
                    color_format,
                    &depth,
                    &camera,
                    size,
                    &fog,
                );
                drawn.error = recorded.err();
            }),
        })
    }
}

#[cfg(all(test, feature = "process"))]
mod tests {
    use super::*;
    use frame_scene::SkyFog;
    use scene_extract::fog_screen::{SkyTint, fixture};

    const PLANES: (f32, f32) = (crate::level::NEAR, crate::level::FAR);
    const SIZE: (u32, u32) = (640, 480);

    fn placed(sky: SkyScreen) -> ScreenFog {
        super::placed(&fixture::image(), sky, PLANES, SIZE).unwrap()
    }

    /// A sky with one distance fog hazes by the depth through the weather
    /// plate, as most of the game's do, and one with two through the strip
    /// over the ramp. A tint alone hazes everything, and none of them
    /// nothing.
    #[test]
    fn a_skys_fogs_choose_the_haze() {
        let fog = SkyFog {
            colour: [0.6, 0.5, 0.5],
            density: 0.4,
            start: 10.0,
            opaque: 150.0,
        };
        let plate = |fog_b| {
            let far = placed(SkyScreen {
                fog_a: Some(fog),
                fog_b,
                ..Default::default()
            });
            match far {
                ScreenFog::Other(fan) => fan.plate,
                other => panic!("a distance fog hazes by the depth, not {other:?}"),
            }
        };
        assert!(plate(None), "one fog is the plate's");
        assert!(!plate(Some(fog)), "two fogs are the strip's");

        let tint = SkyTint {
            colour: [0.2, 0.3, 0.4],
            scalar: 0.5,
        };
        let even = placed(SkyScreen {
            tint: Some(tint),
            ..Default::default()
        });
        assert!(matches!(even, ScreenFog::Quad(_)), "{even:?}");
        let clear = placed(SkyScreen::default());
        assert!(matches!(clear, ScreenFog::Nothing(_)), "{clear:?}");
    }

    /// With no executable there is no fog, and the reason is the layer's.
    #[test]
    fn without_the_executable_there_is_no_fog() {
        let ctx = match gfx::GfxContext::headless() {
            Ok(ctx) => ctx,
            Err(why) => return eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}"),
        };
        let haze = Haze {
            image: Err("no disc was given".into()),
            sky: None,
        };
        let why = Fog::load(&ctx, &haze, Err("ramp_unread".into())).err();
        assert_eq!(why.as_deref(), Some("no disc was given"));
    }
}
