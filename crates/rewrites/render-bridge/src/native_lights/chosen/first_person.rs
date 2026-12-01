//! A first-person object part and what the first-person light draw takes
//! (docs/rewrites/native-render/lighting/vibey-lighting.md, "The flashlight and the first-person
//! pass"): each light's layers 12 and 13 over the first-person view's
//! object parts, posed by their node rows.

use frame_scene::{FrameScene, Light, View, ViewKey, ViewKind};

use super::{choice, ready};

/// How far past its radius a light's sphere may be from the first-person
/// camera and still light the view's parts, in world units.
pub const REACH: f32 = 0.5;

/// One object part of the first-person view: the model (the
/// first-person mode datum), its section and part, the shader its item
/// binds, and the node rows that pose it.
#[derive(Clone, Debug, PartialEq)]
pub struct FirstPersonPart {
    pub model: u32,
    pub section: u16,
    pub part: u8,
    pub shader: u32,
    /// The part's world-space palette in the sealed frame.
    pub rows: std::ops::Range<u32>,
    /// With visible subparts, the spans of source indices the emitter
    /// submits for them (`frame_scene::PartDraw::emissions`); `None` draws
    /// the whole part.
    pub emissions: Option<Vec<std::ops::Range<u32>>>,
    /// For a part toggling the auxiliary state (record bit 11), what the
    /// toggle sets: its view's (`frame_scene::View::aux_depth`).
    pub aux_depth: Option<frame_scene::AuxDepth>,
}


/// The indices into `scene.lights` of the first-person lights Vibey adds to
/// `view`, a first-person view: its game view's first-person set
/// ([`super::ViewChoice::first_person`]) less the lights retail's own pass
/// records (`recorded`, their datums), the host lights, and the lights
/// whose sphere does not come within [`REACH`] of the view's camera.
pub fn set(scene: &FrameScene, view: &View, previous: &[ViewKey], recorded: &[u32]) -> Vec<u32> {
    let game = ViewKey { kind: ViewKind::Game, ..view.key };
    let Some(game) = scene.views.iter().find(|v| v.key == game) else { return Vec::new() };
    let eye = view.camera.position;
    choice(scene, game, previous)
        .first_person
        .into_iter()
        .filter(|&i| {
            let Some(light) = scene.lights.get(i as usize) else { return false };
            let Some(c) = light.candidate.as_ref() else { return false };
            let (centre, radius) = c.bounds;
            let d2: f32 = (0..3).map(|k| (centre[k] - eye[k]).powi(2)).sum();
            light.host.is_none() && !recorded.contains(&light.handle) && d2 <= (radius + REACH).powi(2)
        })
        .collect()
}

/// The lights of [`set`] that can be drawn: each has the constants
/// extraction made for it without a shadow and no shader gel
/// ([`ready`]); one without is left out. Retail's first-person pass draws
/// no shadow, and these draw the candidate's own constants.
pub fn lights(scene: &FrameScene, view: &View, previous: &[ViewKey], recorded: &[u32]) -> Vec<Light> {
    set(scene, view, previous, recorded)
        .into_iter()
        .filter_map(|i| scene.lights.get(i as usize))
        .filter(|l| ready(l, false).is_some())
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{LightCandidate, RenderCamera, SceneBuilder, SceneId, Stamp};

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

    /// A light at `at` with `radius`, the guest's when `drawn`.
    fn light(index: u32, at: [f32; 3], radius: f32, drawn: bool) -> Light {
        Light {
            handle: 1 << 16 | index,
            candidate: Some(LightCandidate {
                position: at,
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                colour_a: [1.0; 3],
                colour_b: [1.0; 3],
                intensity: 1.0,
                bounds: (at, radius),
                owner: None,
                definition_kind: 0,
                volume: None,
                view_eligible: Some(true),
                priority: Some(1.0 + index as f32),
                weight: 1.0,
                gel_bitmap: None,
                gel_shader: None,
                constants: None,
            }),
            guest_selected: drawn,
            ..Default::default()
        }
    }

    fn scene(lights: Vec<Light>) -> FrameScene {
        let game = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(game, camera()).unwrap();
        b.add_light_candidates(lights).unwrap();
        b.open_view(ViewKey { kind: ViewKind::FirstPerson, ..game }, camera()).unwrap();
        (*b.seal(Stamp::default()).unwrap()).clone()
    }

    /// The first-person set is the view's eight best lit lights, less the
    /// lights retail's pass records, the far ones and the host's.
    #[test]
    fn the_first_person_set_the_guest_did_not_record_is_drawn_over_the_eye() {
        let mut lights: Vec<Light> = (0..10).map(|k| light(k, [0.2, 0.0, 0.0], 1.0, false)).collect();
        lights[9] = light(9, [30.0, 0.0, 0.0], 1.0, false);
        lights.push(Light::host_light(1, [1.0; 3], [0.0; 3], 4.0));
        let s = scene(lights);
        let fp = s.views.iter().find(|v| v.key.kind == ViewKind::FirstPerson).unwrap();
        let all = set(&s, fp, &[], &[]);
        // Highest scores first: 9 (far, left out), 8 ... 2 (the eight lit).
        let handles = |ix: &[u32]| ix.iter().map(|&i| s.lights[i as usize].handle & 0xffff).collect::<Vec<_>>();
        assert_eq!(handles(&all), [8, 7, 6, 5, 4, 3, 2], "the far light and the host light are left out");
        let recorded = [1 << 16 | 7, 1 << 16 | 2];
        assert_eq!(handles(&set(&s, fp, &[], &recorded)), [8, 6, 5, 4, 3], "the guest's recorded lights draw themselves");
        assert!(lights_without_constants_are_left_out(&s, fp));
    }

    fn lights_without_constants_are_left_out(s: &FrameScene, fp: &View) -> bool {
        lights(s, fp, &[], &[]).is_empty()
    }

    /// A light's sphere reaches the eye within its radius and REACH.
    #[test]
    fn a_light_reaches_the_eye_within_its_radius_and_the_reach() {
        let near = light(1, [1.4, 0.0, 0.0], 1.0, false);
        let far = light(2, [1.6, 0.0, 0.0], 1.0, false);
        let s = scene(vec![near, far]);
        let fp = s.views.iter().find(|v| v.key.kind == ViewKind::FirstPerson).unwrap();
        let got: Vec<u32> = set(&s, fp, &[], &[]).iter().map(|&i| s.lights[i as usize].handle & 0xffff).collect();
        assert_eq!(got, [1], "1.4 is within 1.5; 1.6 is not");
    }
}
