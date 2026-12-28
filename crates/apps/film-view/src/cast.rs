//! The people and the props as a layer of the frame, in the game's own
//! materials.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use film_stage::light::{OnBody, bright};
use film_stage::math::{Frame, Vec3, add, scale};
use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_objects::host::{HostLight, HostPlacement, ObjectLight};
use level_view::scene::{self, Lit};
use native_render::{FrameOp, Stage};
use scenario_edit::render::lock;

use crate::pose::{Standing, matrix};
use crate::wardrobe::Thing;

/// Their keys in the frame's scene begin here, clear of a level's own.
const KEYS: u32 = 0x4100_0000;
/// A light of 1 draws a material as its own maps have it, which the game's
/// record calls a half.
const WHOLE: f32 = 0.5;

/// All that stands of one model.
struct Same {
    thing: Arc<Thing>,
    placements: Vec<HostPlacement>,
}

/// The film's things in a frame's scene.
pub struct CastLayer {
    device: wgpu::Device,
    same: Vec<Same>,
    seconds: f64,
    warming: bool,
    lacks: BTreeSet<String>,
}

fn record(on: &OnBody) -> ObjectLight {
    // The record has the way the light goes, not the way to it.
    let way = |v: Vec3| if v == [0.0; 3] { [0.0, 0.0, -1.0] } else { scale(v, -1.0) };
    ObjectLight {
        ambient: scale(on.ambient, WHOLE),
        primary: scale(on.main.colour, WHOLE),
        primary_direction: way(on.main.way),
        secondary: scale(on.second.colour, WHOLE),
        secondary_direction: way(on.second.way),
    }
}

/// The level's light on a body with the film's over it: the two strongest
/// lights of both, and the rest from all round.
fn over(level: HostLight, film: &ObjectLight) -> HostLight {
    let l = level.light;
    let mut all = [
        (l.primary, l.primary_direction),
        (l.secondary, l.secondary_direction),
        (film.primary, film.primary_direction),
        (film.secondary, film.secondary_direction),
    ];
    all.sort_by(|a, b| bright(b.0).total_cmp(&bright(a.0)));
    let [first, second, rest @ ..] = all;
    let ambient = rest.iter().fold(l.ambient, |sum, (c, _)| add(sum, scale(*c, 0.25)));
    let light = ObjectLight { ambient, primary: first.0, primary_direction: first.1, secondary: second.0, secondary_direction: second.1 };
    // Its shadow falls as the level's light has it.
    HostLight { light, cast: level.cast }
}

impl CastLayer {
    pub fn new(device: wgpu::Device) -> Self {
        Self { device, same: Vec::new(), seconds: 0.0, warming: false, lacks: BTreeSet::new() }
    }

    /// Puts everything where it stands on a stage at `stage` of `lit`'s
    /// level, or of nothing.
    pub fn set(&mut self, standing: &[Standing], lights: &[OnBody], stage: &Frame, lit: Option<&Lit>, seconds: f64) {
        self.seconds = seconds;
        self.same.clear();
        for (n, (one, on)) in standing.iter().zip(lights).enumerate() {
            let definition = one.thing.definition;
            let placement = matrix(&stage.with(&one.place));
            let turned = OnBody {
                main: film_stage::light::Given { way: film_stage::math::along(&stage.axes, on.main.way), ..on.main },
                second: film_stage::light::Given { way: film_stage::math::along(&stage.axes, on.second.way), ..on.second },
                ..*on
            };
            let film = record(&turned);
            let mut objects = lock(&one.thing.objects);
            let light = match lit {
                Some(lit) => {
                    lit.lend_ground(&mut objects);
                    lit.light_of(&objects, definition, &placement).map_or_else(|| film.into(), |level| over(level, &film))
                }
                None => film.into(),
            };
            let placed = HostPlacement {
                key: KEYS + n as u32,
                definition,
                placement,
                light: Some(light),
                nodes: one.own_nodes(),
                colours: objects.change_colours(definition),
            };
            drop(objects);
            match self.same.iter_mut().find(|s| Arc::ptr_eq(&s.thing, &one.thing)) {
                Some(same) => same.placements.push(placed),
                None => self.same.push(Same { thing: Arc::clone(&one.thing), placements: vec![placed] }),
            }
        }
    }

    /// The last frame left something out for a program still compiling.
    pub fn is_warming(&self) -> bool {
        self.warming
    }

    /// What of them the last frame could not draw.
    pub fn lacks(&self) -> impl Iterator<Item = &String> {
        self.lacks.iter()
    }
}

pub type SharedCast = Arc<Mutex<CastLayer>>;

impl SceneLayer for CastLayer {
    fn name(&self) -> &'static str {
        "a film's people and props"
    }

    fn build(&mut self, scene: &mut frame_scene::SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
        let stage = |(slot, op)| match op {
            FrameOp::Stage { stage, .. } => Some((slot, stage)),
            _ => None,
        };
        self.build_ops(scene, camera).into_iter().filter_map(stage).collect()
    }

    fn build_ops(&mut self, scene: &mut frame_scene::SceneBuilder, _: &RenderCamera) -> Vec<(Slot, FrameOp)> {
        let mut ops = Vec::new();
        self.warming = false;
        self.lacks.clear();
        for Same { thing, placements } in &self.same {
            let objects = lock(&thing.objects);
            let target = scene::target(&self.device);
            match objects.stage_sorted(scene, placements, thing.defaults, Some(self.seconds), target) {
                Ok(mut drawn) => {
                    self.warming |= drawn.warming;
                    self.lacks.extend(drawn.placed.take_lines());
                    ops.extend(drawn.into_ops());
                }
                Err(why) => {
                    self.lacks.insert(why);
                }
            }
        }
        ops
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use film_stage::light::Given;

    #[test]
    fn a_film_light_stronger_than_the_level_s_takes_its_place() {
        let film = record(&OnBody { main: Given { way: [0.0, 0.0, 1.0], colour: [1.0; 3] }, ..OnBody::default() });
        assert_eq!((film.primary, film.primary_direction), ([0.5; 3], [0.0, 0.0, -1.0].map(|v: f32| v + 0.0)));
        let level = ObjectLight {
            ambient: [0.1; 3],
            primary: [0.3; 3],
            primary_direction: [1.0, 0.0, 0.0],
            secondary: [0.2; 3],
            secondary_direction: [0.0, 1.0, 0.0],
        };
        let both = over(level.into(), &film).light;
        assert_eq!((both.primary, both.secondary), ([0.5; 3], [0.3; 3]));
        assert!((both.ambient[0] - 0.15).abs() < 1e-6);
    }
}
