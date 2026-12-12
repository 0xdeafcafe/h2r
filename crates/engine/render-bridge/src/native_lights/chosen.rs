//! A scene light as a sphere the light pass draws (docs/engine/native-render/lighting/vibey-lighting.md,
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

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{LightCandidate, LightVolume};

    const NO_SHADOW: u32 = 1 << 3;

    /// A lit light the guest did not draw: a frustum looking down, or a
    /// sphere, of the given score.
    fn light(index: u32, priority: f32, cone: bool) -> SceneLight {
        let volume = if cone {
            LightVolume::Projected {
                kind: 2,
                origin: [0.0, 0.0, 11.0],
                axis: [0.0, 0.0, -1.0],
                near: 0.0,
                far: 10.0,
                far_extent: [5.0, 5.0],
            }
        } else {
            LightVolume::Sphere { origin: [0.0; 3], radius: 4.0 }
        };
        SceneLight {
            handle: 0x7000 << 16 | index,
            definition_flags: NO_SHADOW,
            candidate: Some(LightCandidate {
                position: [0.0, 0.0, 10.0],
                forward: [0.0, 0.0, -1.0],
                up: [1.0, 0.0, 0.0],
                colour_a: [1.0; 3],
                colour_b: [1.0; 3],
                intensity: 1.0,
                bounds: ([0.0, 0.0, 5.0], 8.0),
                owner: None,
                definition_kind: if cone { 2 } else { 0 },
                volume: Some(volume),
                view_eligible: Some(true),
                priority: Some(priority),
                weight: 1.0,
                gel_bitmap: None,
                gel_shader: None,
                constants: None,
            }),
            ..Default::default()
        }
    }

    fn constants(colour_a: [f32; 3], colour_b: [f32; 3], animated_gel: bool) -> LightConstants {
        LightConstants {
            frame: [0; 36],
            flags: 3,
            colour_a: colour_a.map(f32::to_bits),
            colour_b: colour_b.map(f32::to_bits),
            mode: 0,
            definition_flags: NO_SHADOW,
            definition_8a: 0,
            definition_80: 0,
            falloff_0: 0,
            default_colour: [0; 3],
            gel: None,
            animated_gel,
        }
    }

    fn with_constants(c: LightConstants) -> SceneLight {
        let mut l = light(1, 1.0, false);
        let candidate = l.candidate.as_mut().unwrap();
        candidate.constants = Some(frame_scene::LightVariants { unshadowed: c, shadowed: c, projection: None });
        l.guest_selected = true;
        l
    }

    /// A ranked light the view hands the host draws as its sphere with
    /// the colours its constants carry (the record's `+0xd4`, `+0xe0`
    /// through the light's globals): a blue light stays blue, not white.
    #[test]
    fn a_ranked_light_draws_its_sphere_in_its_own_colour() {
        let blue = constants([0.1, 0.2, 0.9], [0.05, 0.1, 0.45], false);
        let draw = ready(&with_constants(blue), false).expect("a light with constants draws");
        assert_eq!((draw.origin, draw.radius), ([0.0, 0.0, 5.0], 8.0));
        assert_eq!(draw.constants.colour_a.map(f32::from_bits), [0.1, 0.2, 0.9]);
        assert_eq!(draw.constants.colour_b.map(f32::from_bits), [0.05, 0.1, 0.45]);
        assert!(!draw.shadowed);
    }

    /// A light whose gel a shader draws into target 13 has no native
    /// producer for the gel: it is not ready (the host counts and names
    /// it), and neither is a light without constants.
    #[test]
    fn a_shader_gel_or_missing_constants_is_not_ready() {
        let gelled = constants([1.0; 3], [1.0; 3], true);
        assert!(ready(&with_constants(gelled), false).is_none());
        assert!(ready(&light(1, 1.0, false), false).is_none(), "no constants");
    }
}
