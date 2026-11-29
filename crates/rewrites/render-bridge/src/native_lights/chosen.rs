//! A scene light as a sphere the light pass draws (docs/graphics/e3-lighting.md,
//! "Lights: which, and how many"): its datum, the sphere its passes light,
//! the constants extraction made for it without a shadow
//! (`LightCandidate::constants`, `unshadowed`) or with one
//! ([`SHADOW_FLAGS`]), by [`ready`]. A light with no constants, or whose gel
//! a shader draws into target 13, is not ready.

pub mod first_person;

use engine::light_passes::flag;
use frame_scene::{FrameScene, SceneLight, View, ViewKey, ViewKind};
use native_render::light_choice::{self, ViewChoice};

use super::LightConstants;

/// The flags a shadowed chosen light's constants carry: the shadow bit
/// and the bit the flag code sets with it (`engine::light_passes::flag`).
pub const SHADOW_FLAGS: u32 = flag::SHADOW | flag::SHADOW_B;

/// One chosen light ready to draw: its datum, the sphere its passes
/// light, its constants, and whether the renderer shadows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChosenLight {
    pub handle: u32,
    pub origin: [f32; 3],
    pub radius: f32,
    pub constants: LightConstants,
    /// Drawn with the shadowed implementations over the renderer's cone
    /// shadow; `constants` are the shadowed set with [`SHADOW_FLAGS`].
    pub shadowed: bool,
}

/// `light`'s draw, `shadowed` when the renderer shadows it, or `None`
/// when its constants are missing or its gel needs the guest's target-13
/// producer.
pub fn ready(light: &SceneLight, shadowed: bool) -> Option<ChosenLight> {
    let c = light.candidate.as_ref()?;
    let variants = c.constants.as_ref()?;
    let constants = if shadowed {
        LightConstants {
            flags: variants.shadowed.flags | SHADOW_FLAGS,
            ..variants.shadowed
        }
    } else {
        variants.unshadowed
    };
    let (origin, radius) = c.bounds;
    if constants.animated_gel || !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    Some(ChosenLight {
        handle: light.handle,
        origin,
        radius,
        constants,
        shadowed,
    })
}

/// The choice E3 makes for `view`, a game view of `scene` (the one open
/// during the frame step, or a sealed one): the render thread's own
/// ([`light_choice::choose_view`]) with the view's share of
/// [`light_choice::LIT_CAP`]. The share counts the views the scene has so
/// far, then those of the scene before (`previous`, 
/// `SceneBuilder::previous_views`) that it has not reached.
pub fn choice(scene: &FrameScene, view: &View, previous: &[ViewKey]) -> ViewChoice {
    let mut keys: Vec<ViewKey> = scene.views.iter().map(|v| v.key).filter(|k| k.kind == ViewKind::Game).collect();
    keys.extend(previous.iter().copied().filter(|k| k.kind == ViewKind::Game));
    let cap = light_choice::share_of(&keys, view.key);
    light_choice::choose_view(scene.lights_of(view), view.lights.start, cap)
}

/// The lit game lights of `view` the guest did not draw
/// ([`ViewChoice::beyond_guest`]), in draw order: E3's own light passes.
pub fn beyond_guest(scene: &FrameScene, view: &View, previous: &[ViewKey]) -> Vec<SceneLight> {
    choice(scene, view, previous)
        .beyond_guest
        .iter()
        .filter_map(|&i| scene.lights.get(i as usize).cloned())
        .collect()
}
