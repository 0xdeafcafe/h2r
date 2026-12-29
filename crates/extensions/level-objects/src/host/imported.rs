//! The parts of placed objects and of a sky whose materials are Halo 1's or
//! Halo 3's: no layer has them, and each game's crate draws them by a stage of
//! its own, as the running game's frame has it
//! (`game_render::native_objects_glue`).
//!
//! ```text
//!  a drawn section's parts ─> resident in H3Objects ─> ObjectStage   Opaque
//!                         └─> resident in H1Objects ─┬> ObjectStage   Opaque
//!                                                    └> plasma        Transparents
//!  a sky's sections ────────> Section::h3 ─────────────> SkyStage     AfterLights
//! ```

use std::sync::{Arc, PoisonError};

use engine::render::level_light::LevelObjectLight;
use frame_scene::{FunctionValues, Row};
use frame_types::Slot;
use h3_render::reference::{ChangeColours, WHITE_CHANGE_COLOURS};
use map::TagId;
use native_render::passes::Pass;
use native_render::stage::Stage;

use super::HostLight;
use crate::models::Models;
use crate::sky::Section;

/// The object a part is on, as its other parts have it.
pub(super) struct Object<'a> {
    pub sphere: ([f32; 3], f32),
    pub lighting: Option<&'a frame_scene::Lighting>,
    pub colours: Option<ChangeColours>,
    pub functions: &'a FunctionValues,
    pub eye: [f32; 3],
    pub time: Option<f64>,
}

/// The parts of a frame's objects that other games' crates draw.
#[derive(Default)]
pub(super) struct Parts {
    h3: Vec<h3_render::objects::Draw>,
    h1: Vec<h1_render::objects::Draw>,
    /// Halo 1's that are seen through, each with the middle of its object.
    h1_sorted: Vec<([f32; 3], h1_render::objects::Draw)>,
}

/// What [`Parts::take`] made of a section's parts, by their index.
#[derive(Default)]
pub(super) struct Taken {
    pub h1: Vec<u8>,
    pub h3: Vec<u8>,
    pub left_out: Vec<(u8, &'static str)>,
}

impl Taken {
    pub fn has(&self, part: u8) -> bool {
        self.h1.contains(&part) || self.h3.contains(&part) || self.left_out.iter().any(|(p, _)| *p == part)
    }
}

impl Parts {
    pub fn len(&self) -> usize {
        self.h3.len() + self.h1.len() + self.h1_sorted.len()
    }

    /// Takes those of `parts`, the drawn parts of a section of a model, that
    /// another game's crate has in `models`, under the section's `rows`.
    pub fn take(&mut self, models: &Models, (model, section): (u32, u16), parts: &[(u8, u32)], rows: &[Row], object: &Object<'_>) -> Taken {
        let mut taken = Taken::default();
        let h3 = models.h3.lock().unwrap_or_else(PoisonError::into_inner);
        let h1 = models.h1.lock().unwrap_or_else(PoisonError::into_inner);
        if h3.is_none() && h1.is_none() {
            return taken;
        }
        for &(part, _) in parts {
            let key = (model, section, part);
            if h3.as_ref().is_some_and(|h3| h3.unsupported(key)) {
                taken.left_out.push((part, "a halo 3 part its family does not draw on an object"));
                continue;
            }
            if h3.as_ref().is_some_and(|h3| h3.look(key).is_some()) {
                self.h3.push(object.h3(key, rows));
                taken.h3.push(part);
                continue;
            }
            let Some(look) = h1.as_ref().and_then(|h1| h1.look(key)) else { continue };
            let time = object.time.unwrap_or_default() as f32;
            // Its functions A to D and its change colours are not read.
            let draw = h1_render::objects::Draw { key, palette: rows.to_vec(), object: None, time, eye: object.eye };
            match look.transparent_entry() {
                Some(_) => self.h1_sorted.push((object.sphere.0, draw)),
                None => self.h1.push(draw),
            }
            taken.h1.push(part);
        }
        taken
    }

    /// The stages that draw them for an eye at `eye`, each with its slot.
    pub fn into_stages(self, models: &Models, eye: [f32; 3]) -> Vec<(Slot, Box<dyn Stage>)> {
        let Self { h3, h1, mut h1_sorted } = self;
        let mut stages: Vec<(Slot, Box<dyn Stage>)> = Vec::new();
        if !h3.is_empty() {
            let stage = h3_render::objects::ObjectStage::new(Arc::clone(&models.h3), h3, Pass::Objects, None);
            stages.push((Slot::Opaque, Box::new(stage)));
        }
        let h1_stage = |draws, pass| Box::new(h1_render::objects::ObjectStage { objects: Arc::clone(&models.h1), draws, pass });
        if !h1.is_empty() {
            stages.push((Slot::Opaque, h1_stage(h1, Pass::Objects)));
        }
        if !h1_sorted.is_empty() {
            let far = |at: &[f32; 3]| (0..3).map(|k| (at[k] - eye[k]).powi(2)).sum::<f32>();
            h1_sorted.sort_by(|(a, _), (b, _)| far(b).total_cmp(&far(a)));
            let draws = h1_sorted.into_iter().map(|(_, draw)| draw).collect();
            stages.push((Slot::Transparents, h1_stage(draws, Pass::TransparentObjects)));
        }
        stages
    }
}

impl Object<'_> {
    /// The draw of Halo 3 part `key`: lit by the level's probe where the object
    /// stands, and in a level of another game by the object's own light.
    fn h3(&self, key: h3_render::objects::PartKey, rows: &[Row]) -> h3_render::objects::Draw {
        let probe = h3_render::objects::level().map_or_else(
            || h3_render::object_light::record_probe(self.lighting),
            |level| level.probes().at_sphere(self.sphere.0, self.sphere.1),
        );
        h3_render::objects::Draw {
            key,
            sphere: Some(self.sphere),
            palette: rows.to_vec(),
            probe,
            change_colours: self.colours.unwrap_or(WHITE_CHANGE_COLOURS),
            functions: *self.functions,
            scene_rows: None,
        }
    }
}

/// The light on an object whose bounding sphere is `sphere` in the Halo 3 level
/// that is drawn; none in any other level, whose floors light it.
pub(super) fn level_light((centre, radius): ([f32; 3], f32)) -> Option<HostLight> {
    h3_render::object_light::ProbeLight.light(centre, radius).map(HostLight::from)
}

/// The stage of the Halo 3 parts of sky model `mode`, each section under the
/// rows `rows` makes of it. None when it has no such part.
pub(super) fn sky(
    models: &Models, mode: TagId, sections: &[Section], rows: impl Fn(&Section) -> Result<Vec<Row>, String>,
) -> Result<Option<Box<dyn Stage>>, String> {
    let mut draws = Vec::new();
    for section in sections.iter().filter(|s| !s.h3.is_empty()) {
        let rows = rows(section).map_err(|why| format!("sky section {}: {why}", section.index))?;
        // The probe where the sky stands lights a part with no colour of its own.
        let origin = match rows.get(..3) {
            Some([a, b, c]) => [a[3], b[3], c[3]],
            _ => [0.0; 3],
        };
        let probe = h3_render::objects::probe_at(origin);
        draws.extend(section.h3.iter().map(|&part| h3_render::objects::Draw {
            sphere: None,
            key: (mode.0, section.index, part),
            palette: rows.clone(),
            probe,
            change_colours: WHITE_CHANGE_COLOURS,
            functions: FunctionValues::default(),
            scene_rows: None,
        }));
    }
    let stage = h3_render::objects::SkyStage { objects: Arc::clone(&models.h3), draws };
    Ok((!stage.draws.is_empty()).then(|| Box::new(stage) as Box<dyn Stage>))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sections, one of them all Halo 3's and one that has none.
    #[test]
    fn a_skys_halo_3_parts_draw_under_their_sections_rows() {
        let section = |index, h3: &[u8]| Section { index, h3: h3.to_vec(), ..Section::default() };
        let rows = |s: &Section| Ok(vec![[f32::from(s.index), 0.0, 0.0, 7.0]; 3]);
        let models = Models::default();
        let sky = |sections: &[Section]| super::sky(&models, TagId(9), sections, rows).unwrap();
        assert!(sky(&[section(0, &[])]).is_none(), "the Halo 2 sky alone");
        assert!(sky(&[section(0, &[]), section(1, &[2, 3])]).is_some_and(|s| s.name() == "h3 sky"));

        let broken = |_: &Section| Err("no such node".to_owned());
        assert_eq!(super::sky(&models, TagId(9), &[section(4, &[1])], broken).err().unwrap(), "sky section 4: no such node");
    }

    /// With no Halo 3 level on show an object keeps the light of its floor, and
    /// a model with no foreign part has nothing taken from it.
    #[test]
    fn an_object_of_halo_2_is_left_as_it_is() {
        let functions = FunctionValues::default();
        let object = Object { sphere: ([0.0; 3], 1.0), lighting: None, colours: None, functions: &functions, eye: [0.0; 3], time: None };
        let mut parts = Parts::default();
        let taken = parts.take(&Models::default(), (1, 0), &[(0, 5), (1, 6)], &[], &object);
        assert!(!taken.has(0) && !taken.has(1));
        assert!(parts.into_stages(&Models::default(), [0.0; 3]).is_empty());
    }
}
