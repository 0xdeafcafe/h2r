//! A scene light as a sphere the light pass draws (docs/graphics/e3-lighting.md,
//! "Lights: which, and how many"): its datum, the sphere its passes light,
//! the constants extraction made for it without a shadow
//! (`LightCandidate::constants`, `unshadowed`) or with one
//! ([`SHADOW_FLAGS`]), by [`ready`]. A light with no constants, or whose gel
//! a shader draws into target 13, is not ready.

pub mod first_person;

use engine::light_passes::flag;
use frame_scene::SceneLight;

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

/// What the host is asked to draw: each light's layers 12 and 13, in the
/// order given, in the view whose target is `view_target`, as scene
/// stages of E3 alone.
pub struct ChosenDraw<'a> {
    pub lights: &'a [ChosenLight],
    pub view_target: [u32; 8],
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
