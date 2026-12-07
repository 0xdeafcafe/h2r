//! A scene light as a sphere the light pass draws (docs/engine/native-render/lighting/vibey-lighting.md,
//! "Lights: which, and how many"): its datum, the sphere its passes light,
//! the constants extraction made for it without a shadow
//! (`LightCandidate::constants`, `unshadowed`) or with one
//! ([`SHADOW_FLAGS`]), by [`ready`]. A light with no constants, or whose gel
//! a shader draws into target 13, is not ready.

pub mod first_person;

use engine::light_passes::flag;
use frame_scene::{FrameScene, SceneLight, View, ViewKey, ViewKind};
use native_render::cone_shadows;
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

/// The game views' keys of `scene`, then those of the scene before
/// (`previous`) it has not reached: the views a share of a cap is among.
fn game_keys(scene: &FrameScene, previous: &[ViewKey]) -> Vec<ViewKey> {
    let mut keys: Vec<ViewKey> = scene.views.iter().map(|v| v.key).filter(|k| k.kind == ViewKind::Game).collect();
    keys.extend(previous.iter().copied().filter(|k| k.kind == ViewKind::Game));
    keys
}

/// The choice Vibey makes for `view`, a game view of `scene` (the one open
/// during the frame step, or a sealed one): the render thread's own
/// ([`light_choice::choose_view`]) with the view's share of
/// [`light_choice::LIT_CAP`]. The share counts the views the scene has so
/// far, then those of the scene before (`previous`,
/// `SceneBuilder::previous_views`) that it has not reached.
pub fn choice(scene: &FrameScene, view: &View, previous: &[ViewKey]) -> ViewChoice {
    let cap = light_choice::share_of(&game_keys(scene, previous), view.key);
    light_choice::choose_view(scene.lights_of(view), view.lights.start, cap, view.eyes.as_ref())
}

/// The shadow byte's bit in a light's flags (`Light::shadowed`).
const SHADOW_BYTE: u32 = 4;

/// The lights of `view` the renderer shadows under Shadows Ultra, as
/// indices into `scene.lights` in slot order
/// ([`cone_shadows::view_shadows`]).
fn view_casts(scene: &FrameScene, view: &View, previous: &[ViewKey], lit: &ViewChoice) -> Vec<u32> {
    let slots = cone_shadows::slot_share_of(&game_keys(scene, previous), view.key);
    cone_shadows::view_shadows(scene.lights_of(view), view.lights.start, &lit.lit, slots)
}

/// The handles of the cones the guest drew unshadowed that the renderer
/// shadows under Shadows Ultra, the view's flashlight first
/// ([`view_casts`]): the frame graph draws their shadowed sequence and drops
/// the guest's unshadowed pass. A light the guest shadowed keeps its own
/// tile and is not among them.
pub fn guest_casts(scene: &FrameScene, view: &View, previous: &[ViewKey]) -> Vec<u32> {
    let lit = choice(scene, view, previous);
    view_casts(scene, view, previous, &lit)
        .into_iter()
        .filter_map(|i| scene.lights.get(i as usize))
        .filter(|l| l.guest_selected && !l.shadowed())
        .map(|l| l.handle)
        .collect()
}

/// The lit game lights of `view` the guest did not draw
/// ([`ViewChoice::beyond_guest`]), in draw order: Vibey's own light passes.
/// The ones the renderer shadows under Shadows Ultra
/// ([`native_render::cone_shadows::view_shadows`]: cones only, four a
/// frame, the flashlight first, the view's share of the slots) come with
/// the shadow byte set, as the guest's shadowed lights have it
/// ([`SceneLight::shadowed`]); the frame graph takes the shadowed passes
/// in Ultra alone.
pub fn beyond_guest(scene: &FrameScene, view: &View, previous: &[ViewKey]) -> Vec<SceneLight> {
    let lit = choice(scene, view, previous);
    let casts = view_casts(scene, view, previous, &lit);
    lit.beyond_guest
        .iter()
        .filter_map(|&i| {
            let mut light = scene.lights.get(i as usize).cloned()?;
            if casts.contains(&i) {
                light.flags |= SHADOW_BYTE;
            }
            Some(light)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{LightCandidate, LightVolume, RenderCamera, SceneBuilder, SceneId, Stamp};

    const NO_SHADOW: u32 = 1 << 3;

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.5,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        }
    }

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

    fn scene(lights: Vec<SceneLight>) -> FrameScene {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera()).unwrap();
        b.add_light_candidates(lights).unwrap();
        (*b.seal(Stamp::default()).unwrap()).clone()
    }

    /// A cone the content flagged no-shadow is chosen to cast, four a
    /// frame by score; a sphere never casts, however high its score.
    #[test]
    fn a_no_shadow_cone_beyond_the_guest_casts_and_a_sphere_never_does() {
        let mut lights = vec![light(0, 100.0, false)];
        lights.extend((1..=5).map(|k| light(k, k as f32, true)));
        let s = scene(lights);
        let got = beyond_guest(&s, &s.views[0], &[]);
        assert_eq!(got.len(), 6, "all six are lit and beyond the guest");
        let casts: Vec<u32> = got.iter().filter(|l| l.shadowed()).map(|l| l.handle & 0xffff).collect();
        assert!(!got.iter().find(|l| l.handle & 0xffff == 0).unwrap().shadowed(), "a sphere does not cast");
        assert_eq!(casts.len(), cone_shadows::SHADOW_CAP, "four of the five cones");
        assert!(!casts.contains(&1), "the lowest score is the one over the cap");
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

    /// The scene's own lights are untouched: the byte is on the copies Vibey
    /// draws.
    #[test]
    fn the_scene_keeps_its_lights_unshadowed() {
        let s = scene(vec![light(1, 1.0, true)]);
        assert!(beyond_guest(&s, &s.views[0], &[])[0].shadowed());
        assert!(s.lights.iter().all(|l| !l.shadowed()));
    }

    /// The guest's unshadowed cones are the renderer's to shadow, the
    /// flashlight first; one the guest shadowed keeps its own tile, and a
    /// sphere never casts.
    #[test]
    fn the_guests_unshadowed_cones_are_shadowed_flashlight_first() {
        let mut lights: Vec<SceneLight> = (1..=3).map(|k| light(k, k as f32, true)).collect();
        lights.push(light(4, 50.0, false));
        for l in &mut lights {
            l.guest_selected = true;
        }
        lights[0].definition_flags |= light_choice::FIRST_PERSON_LIGHT;
        lights[2].flags |= SHADOW_BYTE;
        let s = scene(lights);
        let got: Vec<u32> = guest_casts(&s, &s.views[0], &[]).iter().map(|h| h & 0xffff).collect();
        assert_eq!(got, [1, 2], "the flashlight, then the other unshadowed cone");
    }
}
