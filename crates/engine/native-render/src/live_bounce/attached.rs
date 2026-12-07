//! Attached lights into the live solve (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Slice 3"): under Lighting Dynamic the first game view's chosen lights
//! (muzzle flashes, plasma, headlights, the flashlight: Vibey lighting's
//! choice, `light_choice::choose`) light the surfels too, so their bounce
//! reaches the pages. Their direct light on pixels stays the light passes'.
//!
//! | Step | Where |
//! |---|---|
//! | The frame's lights, at most [`MAX`], offered before the world stage | [`choose`], [`offer`] (`frame_graph`) |
//! | Each light keeps its slot while it lives; a slot owns six layers | [`Slots::plan`] |
//! | A cube (a cone: one face) of the static world, [`EDGE`] texels, drawn when its light came or moved; at most [`FACES_A_FRAME`] faces a frame | [`Slots::plan`], `LiveBounce::record` |
//! | The relight adds `colour * n.l * window * visibility` a light, at the place its cube was drawn | `live_bounce.wgsl`, `attached_light` |
//!
//! A light is lit from where its cube was drawn: a light whose cube waits
//! for its turn is a frame or two behind, never lit through a wall. The
//! meter leaves them out, so a plasma shot does not move the exposure.

use std::sync::Mutex;

use frame_scene::{FrameScene, Light, LightVolume, ViewKind};

use crate::cone_shadows::Cone;
use crate::local_shadows::{CUBE_FACES, Source, cube_face_at};

/// A lamp's window over its reach, the one the solve's relight
/// (`live_bounce.wgsl`, `attached_light`) and the froxel grid's lamps
/// (`volumes.wgsl`, `lamp`) share, so a lamp's volume and the wall it lights
/// agree: a sphere's at `t` its distance over its reach; a cone's at `edge`
/// (0 the axis, 1 the frustum's side, soft from 0.75) and `t` its depth over
/// its far depth.
pub const WINDOW_WGSL: &str = r#"
fn lamp_sphere_window(t: f32) -> f32 {
    let a = 1.0 - t * t;
    return a * a;
}

fn lamp_cone_window(edge: f32, t: f32) -> f32 {
    return (1.0 - smoothstep(0.75, 1.0, edge)) * (1.0 - t) * (1.0 - t);
}
"#;

/// Lights the solve takes.
pub const MAX: usize = 4;
/// A cube face's edge in texels.
pub const EDGE: u32 = 128;
/// The depth array's layers: six a slot.
pub const LAYERS: u32 = (MAX * CUBE_FACES) as u32;
/// Faces drawn at most a frame: two cubes.
pub const FACES_A_FRAME: usize = 2 * CUBE_FACES;
/// A light that moved less than this (world units) keeps its cube.
pub const STILL: f32 = 0.05;
/// The words a slot takes in the buffer: position and reach; first layer,
/// faces, edge, far; colour.
const SLOT_WORDS: usize = 3;
/// Where the faces start: the header, then every slot.
pub const FACES_AT: usize = 1 + MAX * SLOT_WORDS;
/// The words a face takes: four rows and its info.
const FACE_WORDS: usize = 5;
/// The buffer's words (`vec4f`s).
pub const WORDS: usize = FACES_AT + LAYERS as usize * FACE_WORDS;

/// A light the solve takes: where it is and its shape, its colour times
/// intensity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attached {
    pub handle: u32,
    pub source: Source,
    pub colour: [f32; 3],
}

impl Attached {
    /// `light` for the solve: a sphere by its volume, a frustum as Vibey
    /// lighting fits it; whether it casts a shadow on pixels is not asked
    /// (the solve's own cube is its visibility). `None` for no volume, no
    /// colour or a shape that is neither.
    pub fn of(light: &Light) -> Option<Self> {
        let c = light.candidate.as_ref()?;
        let colour = c.colour_a.map(|x| x * c.intensity.max(0.0));
        if !colour.iter().all(|x| x.is_finite()) || colour.iter().all(|&x| x <= 0.0) {
            return None;
        }
        let source = match c.volume.as_ref()? {
            &LightVolume::Sphere { origin, radius } => {
                (radius.is_finite() && radius > 0.0 && origin.iter().all(|v| v.is_finite())).then(|| Source::sphere(origin, radius))?
            }
            LightVolume::Projected { .. } => Source::frustum(Cone::of(light).ok()?),
        };
        Some(Self { handle: light.handle, source, colour })
    }
}

/// The first game view's chosen lights, in the choice's order, the first
/// [`MAX`] the solve can take.
pub fn choose(scene: &FrameScene) -> Vec<Attached> {
    let Some(index) = scene.views.iter().position(|v| v.key.kind == ViewKind::Game) else {
        return Vec::new();
    };
    let choice = crate::light_choice::choose(scene);
    let Some(view) = choice.views.iter().find(|c| c.view as usize == index) else {
        return Vec::new();
    };
    view.lit.iter().filter_map(|&i| scene.lights.get(i as usize)).filter_map(Attached::of).take(MAX).collect()
}

static OFFER: Mutex<Vec<Attached>> = Mutex::new(Vec::new());

/// The frame's lights for the solve (`frame_graph`, once a walk).
pub fn offer(lights: Vec<Attached>) {
    *OFFER.lock().unwrap_or_else(|e| e.into_inner()) = lights;
}

/// What [`offer`] last gave.
pub fn offered() -> Vec<Attached> {
    OFFER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    handle: u32,
    colour: [f32; 3],
    /// The source as last offered, and as its cube was drawn.
    now: Source,
    drawn: Option<Source>,
}

/// One frame's plan: the buffer's words and the faces to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// [`WORDS`] `vec4f`s: the header (lights lit, `gi.attached`), each
    /// slot's words, each layer's rows and info.
    pub words: Vec<[f32; 4]>,
    /// The faces to draw this frame: layer and rows.
    pub faces: Vec<(u32, [[f32; 4]; 4])>,
    /// Slots whose light is lit (its cube drawn).
    pub lit: usize,
    /// Something changed from the last plan: the solve trickles again.
    pub changed: bool,
}

/// The slots, kept across frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots {
    held: [Option<Held>; MAX],
    /// The last plan's `gi.attached`.
    scale: f32,
}

fn moved(a: &Source, b: &Source) -> bool {
    let d: f32 = (0..3).map(|i| (a.position[i] - b.position[i]).powi(2)).sum::<f32>().sqrt();
    d > STILL || (a.radius - b.radius).abs() > STILL || a.cone != b.cone
}

/// The face rows and info of `source`'s face `k` at [`EDGE`].
fn face(source: &Source, k: usize) -> ([[f32; 4]; 4], [f32; 4]) {
    let cone = source.cone.unwrap_or_else(|| cube_face_at(source.position, source.radius, k, EDGE));
    (cone.rows(), [cone.slopes[0].max(cone.slopes[1]), 0.0, 0.0, 0.0])
}

impl Slots {
    /// The plan for `lights` at strength `scale` (`gi.attached`): a light
    /// keeps its slot, a new one takes a free slot, a gone one frees its
    /// slot; the cubes never drawn go first, then the ones whose light
    /// moved most, until [`FACES_A_FRAME`].
    pub fn plan(&mut self, lights: &[Attached], scale: f32) -> Plan {
        let mut changed = self.scale != scale && self.held.iter().any(Option::is_some);
        self.scale = scale;
        for slot in &mut self.held {
            if slot.is_some_and(|h| !lights.iter().any(|l| l.handle == h.handle)) {
                *slot = None;
                changed = true;
            }
        }
        for l in lights.iter().take(MAX) {
            match self.held.iter_mut().flatten().find(|h| h.handle == l.handle) {
                Some(h) => {
                    changed |= h.colour != l.colour || h.now != l.source;
                    h.colour = l.colour;
                    h.now = l.source;
                }
                None => {
                    if let Some(free) = self.held.iter_mut().find(|s| s.is_none()) {
                        *free = Some(Held { handle: l.handle, colour: l.colour, now: l.source, drawn: None });
                        changed = true;
                    }
                }
            }
        }
        // Never drawn first, then the farthest moved.
        let mut due: Vec<(usize, f32)> = self
            .held
            .iter()
            .enumerate()
            .filter_map(|(s, h)| {
                let h = h.as_ref()?;
                match &h.drawn {
                    None => Some((s, f32::INFINITY)),
                    Some(d) if moved(d, &h.now) => {
                        Some((s, (0..3).map(|i| (d.position[i] - h.now.position[i]).powi(2)).sum::<f32>().sqrt().max(STILL)))
                    }
                    Some(_) => None,
                }
            })
            .collect();
        due.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut faces = Vec::new();
        for (s, _) in due {
            let Some(h) = self.held[s].as_mut() else { continue };
            let need = h.now.faces();
            if faces.len() + need > FACES_A_FRAME {
                continue;
            }
            for k in 0..need {
                faces.push(((s * CUBE_FACES + k) as u32, face(&h.now, k).0));
            }
            h.drawn = Some(h.now);
        }
        let mut words = vec![[0.0f32; 4]; WORDS];
        let mut lit = 0;
        for (s, h) in self.held.iter().enumerate() {
            let at = 1 + s * SLOT_WORDS;
            let Some((h, d)) = h.as_ref().and_then(|h| Some((h, h.drawn?))) else { continue };
            lit += 1;
            let far = d.cone.map_or(d.radius, |c| c.far);
            words[at] = [d.position[0], d.position[1], d.position[2], d.radius];
            words[at + 1] = [(s * CUBE_FACES) as f32, d.faces() as f32, EDGE as f32, far];
            words[at + 2] = [h.colour[0], h.colour[1], h.colour[2], 0.0];
            for k in 0..d.faces() {
                let (rows, info) = face(&d, k);
                let f = FACES_AT + (s * CUBE_FACES + k) * FACE_WORDS;
                words[f..f + 4].copy_from_slice(&rows);
                words[f + 4] = info;
            }
        }
        words[0] = [lit as f32, scale, 0.0, 0.0];
        Plan { words, faces, lit, changed }
    }

    /// Frees every slot: the solve does not take the lights (not Dynamic).
    pub fn clear(&mut self) -> bool {
        let had = self.held.iter().any(Option::is_some);
        self.held = Default::default();
        had
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere(handle: u32, x: f32) -> Attached {
        Attached { handle, source: Source::sphere([x, 0.0, 1.0], 4.0), colour: [1.0, 0.5, 0.25] }
    }

    #[test]
    fn the_buffer_is_the_shaders_size() {
        assert_eq!(FACES_AT, 13);
        assert_eq!(WORDS, 13 + 24 * 5);
        assert_eq!(Slots::default().plan(&[], 1.0).words.len(), WORDS);
    }

    /// Two new spheres take a frame's faces; the third waits a frame and
    /// is not lit until its cube is drawn.
    #[test]
    fn new_lights_take_their_cubes_in_turn() {
        let mut slots = Slots::default();
        let lights = [sphere(1, 0.0), sphere(2, 10.0), sphere(3, 20.0)];
        let p = slots.plan(&lights, 2.0);
        assert!(p.changed);
        assert_eq!(p.faces.len(), FACES_A_FRAME);
        assert_eq!(p.lit, 2);
        assert_eq!(p.words[0], [2.0, 2.0, 0.0, 0.0], "two lit, at gi.attached");
        assert_eq!(p.words[1], [0.0, 0.0, 1.0, 4.0]);
        assert_eq!(p.words[2], [0.0, 6.0, EDGE as f32, 4.0], "slot 0's six layers");
        assert_eq!(p.words[3], [1.0, 0.5, 0.25, 0.0]);
        assert_eq!(p.words[1 + 2 * SLOT_WORDS + 1][1], 0.0, "the third's cube waits: no faces, not lit");
        let p = slots.plan(&lights, 2.0);
        assert!(!p.changed);
        assert_eq!(p.faces.iter().map(|f| f.0).collect::<Vec<_>>(), (12..18).collect::<Vec<_>>(), "the third's layers");
        assert_eq!(p.lit, 3);
        assert!(slots.plan(&lights, 2.0).faces.is_empty(), "still lights keep their cubes");
    }

    /// A light that moves is redrawn where it is; one that goes frees its
    /// slot for the next.
    #[test]
    fn a_moved_light_is_redrawn_and_a_gone_one_frees_its_slot() {
        let mut slots = Slots::default();
        slots.plan(&[sphere(1, 0.0)], 1.0);
        let p = slots.plan(&[sphere(1, 0.01)], 1.0);
        assert!(p.faces.is_empty(), "under STILL it keeps its cube");
        assert!(p.changed, "but the solve hears of it");
        let p = slots.plan(&[sphere(1, 1.0)], 1.0);
        assert_eq!(p.faces.len(), CUBE_FACES);
        assert_eq!(p.words[1][0], 1.0, "lit from where it was drawn");
        let p = slots.plan(&[sphere(7, 5.0)], 1.0);
        assert!(p.changed);
        assert_eq!(p.words[1][0], 5.0, "the new light took slot 0");
        assert!(slots.clear());
        assert!(!slots.clear());
    }

    /// A cone takes one face, in its slot's first layer, its far depth the
    /// cone's.
    #[test]
    fn a_cone_takes_one_face() {
        let cone = Cone { apex: [0.0; 3], axis: [1.0, 0.0, 0.0], right: [0.0, -1.0, 0.0], up: [0.0, 0.0, 1.0], slopes: [0.5, 0.25], near: 0.1, far: 8.0 };
        let mut slots = Slots::default();
        let p = slots.plan(&[Attached { handle: 9, source: Source::frustum(cone), colour: [1.0; 3] }], 1.0);
        assert_eq!(p.faces.len(), 1);
        assert_eq!(p.faces[0].1, cone.rows());
        assert_eq!(p.words[2][1], 1.0);
        assert_eq!(p.words[2][3], 8.0);
        assert_eq!(p.words[FACES_AT + 4][0], 0.5);
    }
}
