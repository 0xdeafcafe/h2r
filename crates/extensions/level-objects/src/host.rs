//! The game's sky stage for a host with no guest (Studio's Edit view;
//! docs/engine/native-render/objects/native-objects-sky-host.md): the
//! scenario's sky model loaded by the walk's own loader ([`sky::load`]),
//! planned by its own planner ([`sky::plan`]) into the objects' late run
//! ([`ObjectsPass`]), with the rows the guest's sky would have made from
//! the tags ([`TagPose`]) in place of guest memory.
//!
//! ```text
//!  map file + the executable's constants
//!        |  HostSky::load: the sky tag -> its render model -> sky::load
//!        v
//!  HostSky::stage(scene, camera): TagPose rows -> sky::plan -> ObjectsPass
//!        v
//!  the frame's AfterLights slot, as the game's ViewSlot::Late
//! ```
use super::*;
use scene_extract::layout::sky_rows::{self, Matrix, TagPose};
pub use scene_extract::layout::sky_rows::SkyConstants;
pub use map::{MapReader, NativeMap};
pub use engine::render::level_light::ObjectLight;
pub use crate::casters::ShadowGround;
pub use crate::object_light::{Cast, FloorTexels, HostLight, LightRules};
pub use engine::sim_objects::functions::library::{BodyEmblem, HostEmblem};

/// The `sky ` tag's placement (`0x0003ebd0`): its scale (`+0x14`), the
/// share of the camera's position it follows (`+0x18`) and its turn about
/// up (`+0x80`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub scale: f32,
    pub translation: f32,
    pub angle: f32,
}

/// One sky model, loaded and drawn as the game's walk draws it.
pub struct HostSky {
    pub models: Arc<Models>,
    pub mode: TagId,
    pub sections: Vec<sky::Section>,
    /// Each drawn section's rigid node (`section +0x2c`), by section index.
    pub nodes: HashMap<u16, i16>,
    /// The model's nodes and blend rows; [`TagPose::matrix`] is made per
    /// frame from the camera.
    pub pose: TagPose,
    pub placement: Placement,
    pub constants: SkyConstants,
    /// What of the sky does not draw here, each named.
    pub gaps: Vec<String>,
    /// The farthest the model's positions lie from its origin, in model
    /// units: its compression box's farthest corner (`mode +0x14`'s
    /// position bounds), `None` when the model keeps no box.
    pub extent: Option<f32>,
    /// The drawn parts' corners in model space, each with its section
    /// ([`HostSky::survey`]).
    pub points: Vec<(u16, [f32; 3])>,
    /// The sky's horizon colour ([`sky_horizon`]).
    pub horizon: Option<[f32; 3]>,
}

impl HostSky {
    /// Loads `sky` (a `sky ` tag of `map`) with the walk's loader on
    /// `device`: its render model's layer-15 parts, their programs and
    /// textures. `files` are the map's resource files, `palettes` the
    /// stage palettes the scene binds and `formats` the game's stream
    /// formats (both from the executable). `seams` is what the process
    /// answers for the load.
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>, sky: TagId,
        constants: SkyConstants, device: &wgpu::Device, queue: &wgpu::Queue, seams: Seams,
    ) -> Result<Self, String> {
        let mut o = opened(map, files, palettes, formats, false, seams).map_err(|e| e.to_string())?;
        let word = tag_word;
        let mode = TagId(word(&o, sky, 4)?);
        if mode == TagId::NULL {
            return Err("the sky names no render model".into());
        }
        let placement = Placement {
            scale: f32::from_bits(word(&o, sky, 0x14)?),
            translation: f32::from_bits(word(&o, sky, 0x18)?),
            angle: f32::from_bits(word(&o, sky, 0x80)?),
        };
        let horizon = sky_horizon(&o, sky);
        let one_matrix = word(&o, mode, 4)? & 0x4 != 0;
        let geo = RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta)).map_err(|e| e.to_string())?;
        let extent = geo.compression.as_ref().map(|c| {
            let b = c.position_bounds;
            let far = |lo: f32, hi: f32| lo.abs().max(hi.abs());
            (far(b[0], b[1]).powi(2) + far(b[2], b[3]).powi(2) + far(b[4], b[5]).powi(2)).sqrt()
        });
        let extent = extent.filter(|e| e.is_finite() && *e > 0.0);
        let inverse_binds = inverse_binds(&geo);
        let pose = TagPose {
            matrix: Matrix::IDENTITY,
            offset: constants.offset,
            // The default pose `0x0003ea60` makes is the one each node's
            // inverse bind undoes.
            rest: inverse_binds.iter().map(Matrix::inverse).collect(),
            inverse_binds,
            one_matrix,
            blends: geo.blend_group(4).map(|rows| rows.iter().map(|r| (r.indices, r.weights)).collect()),
        };
        let mut lit = None;
        let mut h3 = None;
        let sections = sky::load(&mut o, mode, None, device, queue, &mut lit, &mut h3, None)?;
        queue.submit([]);
        let nodes = sections.iter().filter_map(|s| Some((s.index, geo.sections.get(usize::from(s.index))?.wire.rigid_node))).collect();
        // The drawn parts' corners in model space, for the survey.
        let mut points = Vec::new();
        for s in &sections {
            let Some(loaded) = geo.sections.get(usize::from(s.index)) else { continue };
            let mut seen = HashSet::new();
            for (part, _) in s.drawn() {
                let Some(p) = loaded.geometry.parts.get(usize::from(part)) else { continue };
                for t in loaded.geometry.part_triangles(p) {
                    for i in t {
                        if seen.insert(i)
                            && let Some(&at) = loaded.vertices.positions.get(usize::from(i))
                        {
                            points.push((s.index, at));
                        }
                    }
                }
            }
        }
        let mut gaps = Vec::new();
        if sections.iter().any(|s| !s.h3.is_empty()) {
            gaps.push("sky model: its Halo 3 parts (the family's sky stage) are not drawn with no game".to_owned());
        }
        let mut models = Models::default();
        models.lit = Arc::new(Mutex::new(lit));
        models.seams = seams;
        let models = Arc::new(models);
        Ok(Self { models, mode, sections, nodes, pose, placement, constants, gaps, extent, points, horizon })
    }

    /// What the sky is drawn from: its tag's placement, its model's
    /// extent and the shaders of the parts its layer-15 pass draws, by
    /// section.
    pub fn facts(&self) -> SkyFacts {
        SkyFacts {
            model: self.mode.0,
            scale: self.placement.scale,
            camera_share: self.placement.translation,
            angle: self.placement.angle,
            extent: self.extent,
            offset: self.constants.offset,
            horizon: self.horizon,
            parts: self
                .sections
                .iter()
                .map(|s| (s.index, s.drawn()))
                .collect(),
        }
    }

    /// Where the drawn parts' corners stand for an eye at `eye` looking
    /// along `forward` (`up` the view's up, `fov_y` radians, `aspect`
    /// width over height), each corner put through the rows the stage
    /// gives its section (a palette section's first matrix): their box in
    /// the world, how many lie in the view's frustum, and how many by
    /// way around the eye (8 of 45 degrees, the first ahead, turning
    /// left) and height (below -10 degrees, to 20, above). It says
    /// whether the model has geometry where a view draws none.
    pub fn survey(&self, eye: [f32; 3], forward: [f32; 3], up: [f32; 3], fov_y: f32, aspect: f32) -> SkySurvey {
        let c = self.constants;
        let (world, unposed) = self.world_points(eye);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let right = cross(forward, up);
        let world_up = c.up;
        let flat = |v: [f32; 3]| {
            let h = dot(v, world_up);
            [v[0] - world_up[0] * h, v[1] - world_up[1] * h, v[2] - world_up[2] * h]
        };
        let (ahead, side) = (flat(forward), cross(world_up, flat(forward)));
        let (ty, tx) = ((fov_y * 0.5).tan(), (fov_y * 0.5).tan() * aspect);
        let mut out = SkySurvey { points: world.len(), unposed, min: [f32::MAX; 3], max: [f32::MIN; 3], in_view: 0, around: [[0; 3]; 8] };
        for w in world {
            for k in 0..3 {
                out.min[k] = out.min[k].min(w[k]);
                out.max[k] = out.max[k].max(w[k]);
            }
            let d = [w[0] - eye[0], w[1] - eye[1], w[2] - eye[2]];
            let z = dot(d, forward);
            if z > 0.0 && dot(d, right).abs() <= z * tx && dot(d, up).abs() <= z * ty {
                out.in_view += 1;
            }
            let len = dot(d, d).sqrt().max(1e-6);
            let height = (dot(d, world_up) / len).clamp(-1.0, 1.0).asin().to_degrees();
            let band = if height < -10.0 { 0 } else if height <= 20.0 { 1 } else { 2 };
            let turn = dot(d, side).atan2(dot(d, ahead)).to_degrees();
            let way = (((turn + 22.5).rem_euclid(360.0)) / 45.0) as usize % 8;
            out.around[way][band] += 1;
        }
        out
    }

    /// The drawn parts' corners in the world for an eye at `eye`, each put
    /// through the rows the stage gives its section (a palette section's
    /// first matrix), and how many have no rows.
    pub fn world_points(&self, eye: [f32; 3]) -> (Vec<[f32; 3]>, usize) {
        let p = self.placement;
        let c = self.constants;
        let pose = TagPose { matrix: sky_rows::sky_matrix(p.scale, p.translation, p.angle, c.elevation, c.up, eye), ..self.pose.clone() };
        let mut rows: HashMap<u16, Option<Vec<[f32; 4]>>> = HashMap::new();
        for s in &self.sections {
            let node = self.nodes.get(&s.index).copied().unwrap_or(-1);
            rows.insert(s.index, pose.rows(node, &s.node_map).ok().filter(|r| r.len() >= 3));
        }
        let mut world = Vec::with_capacity(self.points.len());
        let mut unposed = 0;
        for (section, at) in &self.points {
            match rows.get(section) {
                Some(Some(r)) => world.push(std::array::from_fn(|i| r[i][0] * at[0] + r[i][1] * at[1] + r[i][2] * at[2] + r[i][3])),
                _ => unposed += 1,
            }
        }
        (world, unposed)
    }

    /// The way about up (radians from +x toward +y) a level view from `eye`
    /// sees most of the sky: the drawn corners between 15 degrees below the
    /// horizon and 45 above, counted in 10-degree ways and summed over a
    /// view's width (80 degrees). `None` with no corner there.
    pub fn best_yaw(&self, eye: [f32; 3]) -> Option<f32> {
        let up = self.constants.up;
        let mut ways = [0usize; 36];
        for w in self.world_points(eye).0 {
            let d = [w[0] - eye[0], w[1] - eye[1], w[2] - eye[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
            let height = ((d[0] * up[0] + d[1] * up[1] + d[2] * up[2]) / len).clamp(-1.0, 1.0).asin().to_degrees();
            if (-15.0..=45.0).contains(&height) {
                let yaw = d[1].atan2(d[0]).to_degrees().rem_euclid(360.0);
                ways[(yaw / 10.0) as usize % 36] += 1;
            }
        }
        let score = |b: usize| (0..9).map(|k| ways[(b + 36 + k - 4) % 36]).sum::<usize>();
        let best = (0..36).max_by_key(|&b| (score(b), std::cmp::Reverse(b)))?;
        (score(best) > 0).then(|| ((best as f32 + 0.5) * 10.0).to_radians())
    }

    /// The colour the sky's tag gives its horizon ([`sky_horizon`]): the
    /// Pose stage fills with it where the sky has no surface.
    pub fn horizon(&self) -> Option<[f32; 3]> {
        self.horizon
    }

    /// The farthest the sky's geometry can lie from a camera at `camera`
    /// (world units): the model's extent at its scale, with its node
    /// offset, plus how far the camera stands from the sky's origin
    /// (`camera` less the share of it the sky follows, `0x0003ebd0`). A
    /// view of the sky alone that reaches past it cuts no part at its far
    /// plane. `None` when the model keeps no box to measure.
    pub fn reach(&self, camera: [f32; 3]) -> Option<f32> {
        let offset = self.constants.offset.iter().map(|c| c * c).sum::<f32>().sqrt();
        let apart = camera.iter().map(|c| (c * (1.0 - self.placement.translation)).powi(2)).sum::<f32>().sqrt();
        self.extent.map(|e| (e + offset) * self.placement.scale.abs() + apart)
    }

    /// The sky's render model.
    pub fn model(&self) -> u32 {
        self.mode.0
    }

    /// What of the sky does not draw here, each named.
    pub fn gaps(&self) -> &[String] {
        &self.gaps
    }

    /// Pushes the sky's layer-15 items into the open view of `scene` with
    /// the rows its tags make for a camera at `camera`, and returns the
    /// game's stage that draws them (the objects' late run, for the
    /// frame's `AfterLights` slot). `target` is the device and formats
    /// the pipelines are made for. An error names the gap.
    pub fn stage(
        &self, scene: &mut frame_scene::SceneBuilder, camera: [f32; 3], inputs: frame_scene::LayerInputs,
        target: Target,
    ) -> Result<HostStage, String> {
        let p = self.placement;
        let c = self.constants;
        let pose = TagPose { matrix: sky_rows::sky_matrix(p.scale, p.translation, p.angle, c.elevation, c.up, camera), ..self.pose.clone() };
        let rows = |section: &sky::Section| {
            let node = self.nodes.get(&section.index).copied().unwrap_or(-1);
            pose.rows(node, &section.node_map).map_err(str::to_owned)
        };
        Ok(match sky::plan(&self.models, self.mode, &self.sections, inputs, scene, target, 0, rows)? {
            sky::Planned::Pass(passes) => HostStage::Draw(passes.into_stages()),
            sky::Planned::Nothing => HostStage::Nothing,
            sky::Planned::Held => HostStage::Warming,
        })
    }
}

/// What a [`HostSky`] is drawn from ([`HostSky::facts`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SkyFacts {
    /// The render model's datum.
    pub model: u32,
    /// The tag's model scale (`+0x14`), camera share (`+0x18`) and turn
    /// about up (`+0x80`, radians).
    pub scale: f32,
    pub camera_share: f32,
    pub angle: f32,
    /// The model's extent in model units (`HostSky::reach`).
    pub extent: Option<f32>,
    /// The executable's per-node offset.
    pub offset: [f32; 3],
    /// The horizon colour its tag gives (`HostSky::horizon`).
    pub horizon: Option<[f32; 3]>,
    /// Each drawn section's index and its parts: index and shader name.
    pub parts: Vec<(u16, Vec<(u8, String)>)>,
}

/// Where a sky's drawn corners stand for a view ([`HostSky::survey`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SkySurvey {
    /// The corners put through their section's rows, and those whose
    /// section's rows did not make.
    pub points: usize,
    pub unposed: usize,
    /// Their box in the world.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// How many lie in the view's frustum.
    pub in_view: usize,
    /// How many by way around the eye (8 of 45 degrees, the first ahead,
    /// turning left) and by height (below -10 degrees, to 20, above).
    pub around: [[usize; 3]; 8],
}

/// What [`HostSky::stage`] gives a frame.
pub enum HostStage {
    /// The game's stages that draw the sky, in order: its runs of parts
    /// between the 3D sky's body parts (the bodies draw after the run
    /// before their part, `native_render::stage::Stage::bodies_after`).
    Draw(Vec<Box<dyn native_render::stage::Stage>>),
    /// No part has a layer-15 pass: the game draws nothing either.
    Nothing,
    /// A pipeline is still compiling (they publish at a frame's end): a
    /// later frame draws it.
    Warming,
}

/// Each node's inverse bind (`mode` node `+0x28`), in node order.
pub fn inverse_binds(geo: &RenderModelGeometry) -> Vec<Matrix> {
    geo.nodes.iter().map(|n| {
        let w = &n.wire.unknown_028;
        Matrix::from_words(&std::array::from_fn(|i| w[i]))
    }).collect()
}

/// A definition's default variant at rest, as a placement draws it
/// (docs/engine/native-render/objects/native-objects-host.md): the
/// sections its variant picks at their highest detail
/// (`native_render::model_load::default_model`, the sun caster model's)
/// and the pose their node rows are made from under the placement.
#[derive(Debug)]
pub struct RestModel {
    /// Each drawn section and its rigid node (`section +0x2c`; -1 for a
    /// palette section, whose node map the model's coverage holds).
    pub sections: Vec<(u16, i16)>,
    /// The nodes at rest (each the inverse of its inverse bind) and the
    /// drawn level's compound rows, under the identity.
    pub pose: TagPose,
    /// The model's bounding sphere in model space: its box's centre and
    /// half diagonal (none drawn: the origin, 0).
    pub sphere: ([f32; 3], f32),
    /// Half the model's bounding box along its x, y and z axes (none
    /// drawn: 0), what a far model's silhouette is fitted by.
    pub half: [f32; 3],
}

impl RestModel {
    /// The rest model of the definition whose default model `built` was
    /// made from render model `geo`.
    pub fn of(geo: &RenderModelGeometry, built: &native_render::model_load::DefaultModel) -> Self {
        let inverse_binds = inverse_binds(geo);
        let pose = TagPose {
            matrix: Matrix::IDENTITY,
            offset: [0.0; 3],
            rest: inverse_binds.iter().map(Matrix::inverse).collect(),
            inverse_binds,
            one_matrix: false,
            blends: built.lod.and_then(|lod| geo.blend_group(lod)).map(|rows| rows.iter().map(|r| (r.indices, r.weights)).collect()),
        };
        let sections = built
            .sections
            .iter()
            .filter_map(|&s| Some((u16::try_from(s).ok()?, geo.sections.get(s)?.wire.rigid_node)))
            .collect();
        let sphere = built.model.bounds.map_or(([0.0; 3], 0.0), |b| {
            let centre = std::array::from_fn(|k| (b.min[k] + b.max[k]) * 0.5);
            let radius = (0..3).map(|k| (b.max[k] - b.min[k]).powi(2)).sum::<f32>().sqrt() * 0.5;
            (centre, radius)
        });
        let half = built.model.bounds.map_or([0.0; 3], |b| std::array::from_fn(|k| (b.max[k] - b.min[k]) * 0.5));
        Self { sections, pose, sphere, half }
    }

    /// The world node matrices of the model at rest under `placement`:
    /// each node's the placement after its rest matrix.
    #[cfg(test)]
    pub fn nodes(&self, placement: &Matrix) -> Vec<frame_scene::NodeMatrix> {
        world_nodes(&self.pose, placement)
    }

    /// The model-space pose a placement draws in: its posed nodes
    /// ([`HostPlacement::nodes`]) in place of the rest matrices, so each
    /// node's rows are the placement after the posed node after its
    /// inverse bind, as the game's are after its animation; with none, the
    /// rest pose. `Err` names posed nodes that are not one per model node.
    pub fn posed(&self, nodes: Option<&[frame_scene::NodeMatrix]>) -> Result<TagPose, String> {
        let Some(nodes) = nodes else { return Ok(self.pose.clone()) };
        if nodes.len() != self.pose.rest.len() {
            return Err(format!("{} posed nodes for a model of {}", nodes.len(), self.pose.rest.len()));
        }
        Ok(TagPose { rest: nodes.iter().map(matrix).collect(), ..self.pose.clone() })
    }

    /// The bounding sphere under `placement`.
    pub fn placed_sphere(&self, placement: &Matrix) -> ([f32; 3], f32) {
        let (centre, radius) = self.sphere;
        let point = placement.times(&Matrix { position: centre, ..Matrix::IDENTITY }).position;
        (point, radius * placement.scale.abs())
    }
}

/// The colour the sky's tag gives its horizon: its first fog element's
/// colour (`sky +0x48`, the block the view's fog blends, `0x00131030`),
/// else its fallback object-lighting colour (`+0x34`), when either is
/// not black or near it (a channel over 0.05). `None` when neither reads.
pub fn sky_horizon(o: &Opened, sky: TagId) -> Option<[f32; 3]> {
    let colour = |address: u32| -> Option<[f32; 3]> {
        let bytes = o.ctx.meta.slice(address, 12).ok()?;
        let c: [f32; 3] = std::array::from_fn(|i| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().expect("four bytes")));
        c.iter().all(|v| v.is_finite()).then(|| c.map(|v| v.clamp(0.0, 1.0))).filter(|c| c.iter().any(|v| *v > 0.05))
    };
    let root = o.map.tags().iter().find(|t| t.id == sky).and_then(|t| t.location)?;
    let fog = (tag_word(o, sky, 0x48).ok()? > 0).then(|| tag_word(o, sky, 0x4c).ok()).flatten().and_then(colour);
    fog.or_else(|| colour(root.address + 0x34))
}

/// The word at `offset` of `tag`'s root in the map's metadata.
pub fn tag_word(o: &Opened, tag: TagId, offset: u32) -> Result<u32, String> {
    let root = o.map.tags().iter().find(|t| t.id == tag).and_then(|t| t.location).ok_or_else(|| format!("tag {:#010x} has no data", tag.0))?;
    let bytes = o.ctx.meta.slice(root.address + offset, 4).map_err(|e| format!("tag {:#010x} +{offset:#x}: {e}", tag.0))?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

/// What a definition's tags give its light and its object shadow. The
/// shadow list reads them of a live object
/// (`scene_extract::layout::nearby_casters`): the type (`obje +0`), the
/// shadow policy (`obje +0x18`, `0x0003d84c`) and its model's last LOD
/// distance (`hlmt +0x28`, the count at `+0x4c`, `0x0004baf0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowTags {
    pub object_type: u8,
    pub policy: i16,
    pub last_lod: f32,
    /// The middle of its bounding sphere from its root node (`obje +0x8`,
    /// `0x000bdef0`): what the level's light is sampled under.
    pub middle: [f32; 3],
}

impl ShadowTags {
    /// Those of a model shown by itself, which no object's tag says: a
    /// piece of scenery's that is lit at its root.
    const ALONE: Self = Self { object_type: 6, policy: 0, last_lod: f32::MAX, middle: [0.0; 3] };

    pub fn read(o: &Opened, definition: TagId) -> Result<Self, String> {
        let head = tag_word(o, definition, 0)?;
        let policy = tag_word(o, definition, 0x18)? as u16 as i16;
        let model = TagId(tag_word(o, definition, 0x38)?);
        // 0x0004baf0: no model reads detail 0; `4 - count` past the last
        // distance draws every LOD.
        let last_lod = if model == TagId::NULL {
            0.0
        } else {
            let range = 4 - (tag_word(o, model, 0x4c)? & 0xffff) as i32;
            if range <= 0 { f32::MAX } else { f32::from_bits(tag_word(o, model, 0x34 + range.min(4) as u32 * 4)?) }
        };
        let along = |axis: u32| Ok::<_, String>(f32::from_bits(tag_word(o, definition, 8 + axis * 4)?));
        let middle = [along(0)?, along(1)?, along(2)?];
        Ok(Self { object_type: head as u16 as u8, policy, last_lod, middle })
    }

    /// The facts the eligibility weighs for an object of these tags at
    /// rest: alive, unhidden, uncamouflaged (its detail is made at the
    /// camera's distance, `nearby_casters::host_casters`).
    pub fn facts(&self) -> scene_extract::layout::nearby_casters::Facts {
        scene_extract::layout::nearby_casters::Facts {
            policy: self.policy,
            body_kind: self.object_type as i8,
            header_kind: self.object_type,
            ..Default::default()
        }
    }
}

/// A placement's lighting sample as the shadow list reads it of a lit
/// object (`nearby_casters`, `0x00032493`): its light's `+0xc` negated
/// and made unit, towards the light, and the light's strength `+0x1c`
/// ([`host_lighting`]). With no light, the build's own fallback (a light
/// of nothing): straight down at strength 1.
pub fn shadow_sample(light: Option<&HostLight>) -> Option<([f32; 3], f32)> {
    let record = host_lighting(light);
    let word = |offset: u32| f32::from_bits(record.word(LIGHT_IN_LIGHTING + offset));
    let dir = [word(0xc), word(0x10), word(0x14)];
    let len = dir[0].hypot(dir[1]).hypot(dir[2]);
    let strength = word(0x1c);
    (len.is_finite() && len > 0.0 && strength.is_finite()).then(|| (dir.map(|x| -x / len), strength))
}

/// The light an object standing on a level takes, with no game to sample
/// it: `floor`'s, a colour and the way toward it as the lightmap under the
/// object has them (`NativeLoad::level_light`), else `sun`'s, the sky's own
/// sun. `None` with neither. A caller with the floor's stored texels takes
/// the game's own rule ([`HostObjects::light_over`]).
///
/// The key comes from the floor's way, at least 15 degrees up, or from
/// above and to one side with none; a way from below is taken as one from
/// above. The rest is the colour from everywhere, a little more from above.
/// The strengths go as the square root of the light: the floor's texel is
/// what reaches the ground, darker than what reaches a standing object by a
/// wall or under an overhang.
pub fn floor_light(floor: Option<([f32; 3], [f32; 3])>, sun: Option<([f32; 3], [f32; 3])>) -> Option<ObjectLight> {
    const UP: [f32; 3] = [0.0, 0.0, 1.0];
    let (light, mut way) = floor.or(sun)?;
    if way.iter().all(|v| v.abs() < 1e-3)
        && let Some((_, toward)) = sun
    {
        way = toward;
    }
    let peak = light.iter().copied().fold(0.0f32, f32::max).max(1e-3);
    let colour = light.map(|c| (c / peak).clamp(0.0, 1.0));
    let root = peak.sqrt();
    let length = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
    let (yaw, pitch) = if length > 1e-3 {
        let d = way.map(|v| v / length * if way[2] < 0.0 { -1.0 } else { 1.0 });
        ((-d[0]).atan2(d[1]), d[2].clamp(-1.0, 1.0).asin().max(15f32.to_radians()))
    } else {
        (300f32.to_radians(), 55f32.to_radians())
    };
    let toward = [-yaw.sin() * pitch.cos(), yaw.cos() * pitch.cos(), pitch.sin()];
    // In the record's units: a light alone draws the base map whole at 0.5.
    let key = colour.map(|c| c * (root * 0.6).clamp(0.0, 2.0) * 0.25);
    let around = (root * 0.7).clamp(0.2, 2.0) * 0.5;
    let above = colour.map(|c| c * around * 0.2);
    let brightness = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    // The record's first light is the brighter one.
    let ((primary, from), (secondary, second)) =
        if brightness(above) > brightness(key) { ((above, UP), (key, toward)) } else { ((key, toward), (above, UP)) };
    Some(ObjectLight {
        ambient: colour.map(|c| c * around * 0.8),
        primary,
        primary_direction: from.map(|c| -c),
        secondary,
        secondary_direction: second.map(|c| -c),
    })
}

/// A placement as a root of the shadow list: at rest under its placement
/// (`rest`'s nodes and sphere), its tags' facts, its light's sample.
pub fn host_root(p: &HostPlacement, rest: &RestModel, tags: &ShadowTags) -> scene_extract::layout::nearby_casters::HostRoot {
    let at = matrix(&p.placement);
    let pose = rest.posed(p.nodes.as_deref()).unwrap_or_else(|_| rest.pose.clone());
    scene_extract::layout::nearby_casters::HostRoot {
        handle: p.key,
        definition: p.definition.0,
        sphere: rest.placed_sphere(&at),
        facts: tags.facts(),
        last_lod: tags.last_lod,
        sample: shadow_sample(p.light.as_ref()),
        nodes: world_nodes(&pose, &at),
    }
}

/// The middle of an object's bounding sphere under `placement`, from its
/// root node.
fn middle_of(rest: &RestModel, tags: &ShadowTags, placement: &Matrix) -> [f32; 3] {
    let root = rest.pose.rest.first().map_or(*placement, |root| placement.times(root));
    root.times(&Matrix { position: tags.middle, ..Matrix::IDENTITY }).position
}

/// The world node matrices of `pose` under `placement`: each node's the
/// placement after its model-space matrix.
pub fn world_nodes(pose: &TagPose, placement: &Matrix) -> Vec<frame_scene::NodeMatrix> {
    pose.rest.iter().map(|node| node_matrix(placement.times(node))).collect()
}

pub fn node_matrix(m: Matrix) -> frame_scene::NodeMatrix {
    frame_scene::NodeMatrix { scale: m.scale, forward: m.forward, left: m.left, up: m.up, position: m.position }
}

pub fn matrix(m: &frame_scene::NodeMatrix) -> Matrix {
    Matrix { scale: m.scale, forward: m.forward, left: m.left, up: m.up, position: m.position }
}

/// The light record's offset in an object's lighting copy: the light
/// build's fields start at lighting `+0x10`
/// (`scene_extract::layout::object_lighting`).
pub const LIGHT_IN_LIGHTING: u32 = 0x10;

/// An object's lighting copy holding the level's light `light` as the
/// game's record would after `object_lighting::light::write_level`, no
/// change colour and no owner: the per-object lighting a host gives in
/// place of the sample the game makes under the object.
pub fn level_lighting(light: &engine::render::level_light::ObjectLight) -> frame_scene::Lighting {
    let mut words = [0u32; frame_scene::LIGHTING_WORDS];
    for (offset, value) in engine::render::object_lighting::light::level_words(light) {
        words[((LIGHT_IN_LIGHTING + offset) / 4) as usize] = value.to_bits();
    }
    frame_scene::Lighting { words, root: None, functions: Default::default() }
}

/// The lighting copy of a placement's light: [`level_lighting`], and how
/// its shadow falls where the light says. A light of nothing with none.
fn host_lighting(light: Option<&HostLight>) -> frame_scene::Lighting {
    let none = ObjectLight {
        ambient: [0.0; 3], primary: [0.0; 3], primary_direction: [0.0; 3], secondary: [0.0; 3], secondary_direction: [0.0; 3],
    };
    let mut record = level_lighting(light.map_or(&none, |l| &l.light));
    if let Some(cast) = light.and_then(|l| l.cast) {
        let mut set = |offset: u32, value: f32| record.words[((LIGHT_IN_LIGHTING + offset) / 4) as usize] = value.to_bits();
        for (axis, value) in (0..).zip(cast.direction) {
            set(0xc + axis * 4, value);
        }
        set(0x1c, cast.strength);
    }
    record
}

/// One placed object for [`HostObjects::place`].
#[derive(Clone, Debug)]
pub struct HostPlacement {
    /// Its key in the frame's scene (`InstanceKey`): unique in the frame.
    pub key: u32,
    /// Its object definition (a collection resolved to its entry).
    pub definition: TagId,
    /// Its placement: axes, scale and position.
    pub placement: frame_scene::NodeMatrix,
    /// Its light; `None` draws it with the game's default lighting (the
    /// inputs' defaults), as an object with no lighting record.
    pub light: Option<HostLight>,
    /// Its pose: one model-space matrix per render model node, each the
    /// node's world matrix under the identity placement (what an animation
    /// composes, `scenario_edit::native_view::posed_nodes`), drawn in place
    /// of the rest pose. `None` draws it at rest.
    pub nodes: Option<Vec<frame_scene::NodeMatrix>>,
    /// Its change colours (primary, secondary, tertiary, quaternary, 0 to
    /// 1), which its shaders read from its lighting's colour slots
    /// ([`lighting_record`]); `None` reads the default colour, as an object
    /// whose definition has none ([`HostObjects::change_colours`]).
    pub colours: Option<[[f32; 3]; 4]>,
}

/// The lighting copy a placement draws with (`frame_scene::Lighting`):
/// its light's words ([`host_lighting`]) and its change colours packed
/// into colour slots 0 to 3 at `+0x64`, their count at `+0x74`, as
/// `0x0003dd10` packs the body's (`engine::render::object_lighting::colours_at`,
/// each channel times 255 to a byte, `0x00RRGGBB`), and the function values
/// its shaders' animated properties read (`Lighting::functions`,
/// [`HostObjects::set_emblem`]). `None` with none of them: the inputs'
/// defaults, which a record with no light would put out. Name 0's 0 alone is
/// none.
pub fn lighting_record(
    light: Option<&HostLight>, colours: Option<&[[f32; 3]; 4]>, functions: frame_scene::FunctionValues,
) -> Option<frame_scene::Lighting> {
    let mut unnamed = frame_scene::FunctionValues::default();
    unnamed.insert(0, 0.0);
    if light.is_none() && colours.is_none() && (functions.is_empty() || functions == unnamed) {
        return None;
    }
    let mut record = host_lighting(light);
    if let Some(colours) = colours {
        let byte = |c: f32| if c.is_finite() { (c.clamp(0.0, 1.0) * 255.0).round() as u32 } else { 0 };
        for (slot, [r, g, b]) in colours.iter().enumerate() {
            record.words[0x64 / 4 + slot] = byte(*r) << 16 | byte(*g) << 8 | byte(*b);
        }
        record.words[0x74 / 4] = colours.len() as u32;
    }
    record.functions = functions;
    // Body `+0x2b0` of what carries it: how far a unit is camouflaged. One
    // that stands in the level is not. A windscreen's glass reads it.
    record.root = Some(0f32.to_bits());
    Some(record)
}

/// The names the animated properties of `shader` (a tag datum) read: each
/// property's input and range input (`shad +0x20`'s first element, its
/// properties block at `+0x3c`, `0x14` bytes each), the names `0x0001b230`
/// asks the lighting callback, as the frame's setup reads them
/// (`render_bridge::native_scene_lists::setup::functions::names`). A shader
/// whose blocks do not read names none.
pub fn shader_function_names(o: &Opened, shader: u32, out: &mut Vec<u32>) {
    for [input, range_input, _] in shader_properties(o, shader) {
        for name in [input, range_input] {
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
}

/// How long a property of `[input, range input, period]` takes to come round
/// by the clock, in seconds; `None` for one an object's function drives.
fn clock_period(&[input, _, period]: &[u32; 3]) -> Option<f64> {
    let period = f64::from(f32::from_bits(period));
    (input == 0 && period.is_finite() && period > 0.0).then_some(period)
}

/// The first three words of each animated property of `shader`: its input,
/// its range input and, with input 0, its period in seconds.
fn shader_properties(o: &Opened, shader: u32) -> Vec<[u32; 3]> {
    let mut out = Vec::new();
    let word = |address: u32| o.ctx.meta.slice(address, 4).ok().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut read = || -> Option<()> {
        let root = o.map.tags().iter().find(|t| t.id.0 == shader).and_then(|t| t.location)?.address;
        let (count, block) = (word(root + 0x20)?, word(root + 0x24)?);
        if count == 0 || block == 0 {
            return Some(());
        }
        let (count, block) = (word(block.wrapping_add(0x3c))?, word(block.wrapping_add(0x40))?);
        if count == 0 || block == 0 {
            return Some(());
        }
        for i in 0..count.min(0x1000) {
            let property = block.wrapping_add(i * 0x14);
            out.push([word(property)?, word(property.wrapping_add(4))?, word(property.wrapping_add(8))?]);
        }
        Some(())
    };
    let _ = read();
    out
}

/// The names `definition`'s functions block exports (`obje +0x64`, `0x20`
/// bytes each, the output name at `+8`): `bab40` evaluates these from the
/// definition before any level answers them.
pub fn export_names(o: &Opened, definition: TagId) -> Vec<u32> {
    let word = |address: u32| o.ctx.meta.slice(address, 4).ok().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (Ok(count), Ok(block)) = (tag_word(o, definition, 0x64), tag_word(o, definition, 0x68)) else { return Vec::new() };
    (0..(count as i32).clamp(0, 0x100) as u32).filter_map(|i| word(block.wrapping_add(i * 0x20 + 8))).filter(|&n| n != 0).collect()
}

/// The values of `definition`'s own functions (`obje +0x64`) a new object of
/// it has, by the name each exports. Only those that follow its variant are
/// known with no simulation (`variant`, [`variant_value`]): one with another
/// input, a gate, a scale or a time of its own is left out.
pub fn exports_at_rest(o: &Opened, definition: TagId, variant: f32) -> Vec<(u32, f32)> {
    let word = |address: u32| o.ctx.meta.slice(address, 4).ok().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (Ok(count), Ok(block)) = (tag_word(o, definition, 0x64), tag_word(o, definition, 0x68)) else { return Vec::new() };
    let read = |i: u32| -> Option<(u32, f32)> {
        let at = block.wrapping_add(i * 0x20);
        let [flags, input, name, gate, least, size, data, scale] = {
            let mut words = [0; 8];
            for (k, w) in words.iter_mut().enumerate() {
                *w = word(at.wrapping_add(k as u32 * 4))?;
            }
            words
        };
        let input = tags::StringId(input).resolve(o.map.strings()).ok().flatten()?;
        // Bit 3: it starts at a random time.
        if input != "variant" || name == 0 || gate != 0 || scale != 0 || flags & 8 != 0 {
            return None;
        }
        let function = tags::effects::function::Function::parse(o.ctx.meta.slice(data, u64::from(size)).ok()?).ok()?;
        let periodic = function.kind == tags::effects::function::FunctionType::Periodic;
        (!periodic).then(|| (name, export_value(flags, f32::from_bits(least), &function, variant)))
    };
    (0..(count as i32).clamp(0, 0x100) as u32).filter_map(read).collect()
}

/// One of an object's functions at `input` (`0x000bac20`): `flags` bit 0
/// inverts the input, bit 1 lets a value of 0 stand, bit 2 keeps it on; it
/// is 0 while off, and on only above `least`.
fn export_value(flags: u32, least: f32, function: &tags::effects::function::Function, input: f32) -> f32 {
    let x = if flags & 1 != 0 { 1.0 - input } else { input };
    let raw = function.evaluate_with(x, 1.0, tags::effects::function::Tables::engine());
    let value = if function.is_raw_output() {
        raw
    } else {
        let [low, high] = function.range;
        (high - low) * raw.clamp(0.0, 1.0) + low
    };
    let on = if flags & 2 == 0 { value > 0.0 } else { input > 0.0 };
    let on = flags & 4 != 0 || on && (least <= 0.0 || value > least);
    if on { value } else { 0.0 }
}

/// What the function name `variant` gives for an object whose model draws
/// variant `index` of `count`: its place among them, the last at 1; 0 with
/// no variant.
fn variant_value(index: Option<usize>, count: usize) -> f32 {
    match index {
        Some(index) if count > 0 => ((index + 1) as f32 / count as f32).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// `definition`'s change colours as a new object of it takes them: each of
/// the first four channels of its change colours block (`obje +0xac`, 16
/// bytes each) from an initial permutation (`+0`, 32 bytes each) halfway
/// between its lower (`+4`) and upper (`+0x10`) bounds. The permutation is
/// the one whose variant name (`+0x1c`) is the definition's default
/// variant (`obje +0x30`), else the first. A channel with no permutation
/// is white. `None` for a definition with no block.
///
/// The game packs a new object's colours into its record whatever the
/// definition's flags (`0x0003ddd0` calls `colours_at`); only the later
/// update tests `obje +0x1c` bit 0 (`0x0003dd10`). Chief's biped has the
/// bit clear and two channels: olive armour and a darker green. The game
/// picks a permutation by weight and a point between the bounds at random;
/// the stage takes the middle, so a picture is the same each time.
pub fn change_colours_of(o: &Opened, definition: TagId) -> Option<[[f32; 3]; 4]> {
    let word = |address: u32| o.ctx.meta.slice(address, 4).ok().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let count = tag_word(o, definition, 0xac).ok()? as i32;
    if count <= 0 {
        return None;
    }
    let block = tag_word(o, definition, 0xb0).ok()?;
    let variant = tag_word(o, definition, 0x30).unwrap_or(0);
    let mut out = [[1.0f32; 3]; 4];
    for (k, colour) in out.iter_mut().enumerate().take(count.min(4) as usize) {
        let channel = block.wrapping_add(k as u32 * 0x10);
        let permutations = word(channel).map_or(0, |n| (n as i32).clamp(0, 0x100) as u32);
        let Some(first) = word(channel + 4).filter(|_| permutations > 0) else { continue };
        let at = (0..permutations).map(|i| first.wrapping_add(i * 0x20)).find(|&p| word(p + 0x1c) == Some(variant)).unwrap_or(first);
        let read = |at: u32| -> Option<[f32; 3]> { Some([f32::from_bits(word(at)?), f32::from_bits(word(at + 4)?), f32::from_bits(word(at + 8)?)]) };
        let (Some(lower), Some(upper)) = (read(at.wrapping_add(4)), read(at.wrapping_add(0x10))) else { continue };
        *colour = std::array::from_fn(|c| (lower[c] + upper[c]) * 0.5);
    }
    Some(out)
}

/// What [`HostObjects::place`] put in the scene.
#[derive(Debug, Default)]
pub struct Placed {
    /// The scene's instances it pushed, by index.
    pub instances: std::ops::Range<u32>,
    /// The layer-3 parts it pushed.
    pub parts: usize,
    /// What it left out, each named (a definition that did not load, a
    /// part with no layer-3 program, the sorted layer's parts when the
    /// stage draws none of them).
    pub left_out: Vec<String>,
    /// The sorted layer's (layer 15) parts the stage drew
    /// ([`HostObjects::stage_sorted`]); 0 for [`HostObjects::stage`].
    pub sorted: usize,
    /// Layer 1's parts the stage drew (the depth and accumulation layer 3
    /// draws over, [`HostObjects::stage_sorted`]); 0 for
    /// [`HostObjects::stage`].
    pub first: usize,
    /// Layer 2's parts the stage drew (after the lights: an emblem,
    /// [`HostObjects::stage_sorted`]); 0 for [`HostObjects::stage`].
    pub overlay: usize,
    /// The parts the stage drew of the layers over layer 3 ([`OVER`]: a
    /// reflection, a material's own glow), each layer's counted by itself;
    /// 0 for [`HostObjects::stage`].
    pub over: usize,
    /// Each drawn section's parts by layer, for a reader of what drew:
    /// `model section: layer 3 [parts], layer 1 [parts], layer 2 [parts],
    /// layer 15 [parts], neither [parts]`, with a `layer n [parts]` before
    /// `neither` for each of [`OVER`] that has any.
    pub sections: Vec<String>,
}

/// A placed part a layer besides 3 draws (layer 1, the sorted layer 15):
/// its object, its section's rows under the placement's pose and how many
/// passes its shader has in the layer.
pub struct ItemPart {
    pub key: u32,
    pub model: u32,
    pub section: u16,
    pub part: u8,
    pub shader: u32,
    pub passes: u8,
    pub flags: PartFlags,
    pub rows: Vec<frame_scene::Row>,
    /// Its object's lighting copy, as its layer-3 parts' instance has it.
    pub lighting: Option<frame_scene::Lighting>,
}

/// The parts [`HostObjects::place_parts`] found for the layers besides 3.
#[derive(Default)]
pub struct Items {
    /// Layer 1's, in the placements' order.
    pub first: Vec<ItemPart>,
    /// Each of [`OVER`]'s, in the placements' order.
    pub over: [Vec<ItemPart>; OVER.len()],
    /// Layer 2's (drawn after the lights), in the placements' order.
    pub overlay: Vec<ItemPart>,
    /// The sorted layer's, in the placements' order.
    pub sorted: Vec<ItemPart>,
}

impl HostObjects {
    /// Pushes `placements` into the open view of `scene` as the game's
    /// frame step pushes its objects (`frame.rs`): each an instance under
    /// its placement in its pose ([`HostPlacement::nodes`], else at rest),
    /// with its lighting and `defaults` (the inputs' defaults, from the
    /// executable), and each layer-3 part of the sections its default
    /// variant draws, with the node rows its pose makes and the
    /// implementation the game picks for an object with no lightmap
    /// placement under an active lightmap (2, `records::light_class`).
    /// The sorted layer's parts are named in [`Placed::left_out`]: this
    /// stage does not draw them ([`Self::stage_sorted`] does).
    pub fn place(
        &self, scene: &mut frame_scene::SceneBuilder, placements: &[HostPlacement], defaults: Option<frame_scene::Defaults>,
    ) -> Placed {
        let (mut placed, items) = self.place_parts(scene, placements, defaults);
        let mut by_section: Vec<(u32, u16, usize)> = Vec::new();
        for s in &items.sorted {
            match by_section.iter_mut().find(|(m, section, _)| (*m, *section) == (s.model, s.section)) {
                Some((_, _, n)) => *n += 1,
                None => by_section.push((s.model, s.section, 1)),
            }
        }
        placed.left_out.extend(by_section.into_iter().map(|(model, section, n)| format!("model {model:#010x} section {section}: {n} sorted-layer parts")));
        placed
    }

    /// [`Self::place`]'s pushes, and the parts it found for layer 1 (each
    /// layer-3 part whose shader has a layer-1 pass in the model's
    /// programs) and the sorted layer, in the placements' order.
    pub fn place_parts(
        &self, scene: &mut frame_scene::SceneBuilder, placements: &[HostPlacement], defaults: Option<frame_scene::Defaults>,
    ) -> (Placed, Items) {
        let mut items = Items::default();
        let lit = self.models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let (_, first) = scene.open_at().unwrap_or((0, 0));
        let mut placed = Placed { instances: first..first, ..Placed::default() };
        let coverage = self.models.coverage.read().unwrap_or_else(|e| e.into_inner());
        // The parts of `section` whose shader has a pass in `layer`, one
        // with no layer 3 too, as a layer besides 3 and 15 draws them.
        let parts_in = |cover: &crate::models::ModelCoverage, model: u32, layer: u8, section: u16| -> Vec<(u8, u32, u8, PartFlags)> {
            let shaders = cover.part_shaders.get(&section).map(Vec::as_slice).unwrap_or(&[]);
            let passes = |part, shader| lit.as_ref()?.layer_pass_count(model, layer, 0, section, part, shader).and_then(|n| u8::try_from(n).ok());
            let list = |part| cover.triangle_lists.get(&(section, part)).copied().unwrap_or(false);
            shaders
                .iter()
                .filter_map(|&(part, shader)| Some((part, shader, passes(part, shader).filter(|&n| n > 0)?)))
                .map(|(part, shader, passes)| (part, shader, passes, if list(part) { PartFlags::NONE } else { PartFlags::STRIP }))
                .collect()
        };
        let mut slot = 0;
        for p in placements {
            if self.drawless.contains(&p.definition.0) {
                // No render model: the game draws nothing of it either
                // (a sound scenery, an item collection's empty entry).
                continue;
            }
            let Some((mode, rest)) = self.rest.get(&p.definition.0) else {
                placed.left_out.push(format!("definition {:#010x}: not loaded", p.definition.0));
                continue;
            };
            let Some(cover) = coverage.get(mode) else {
                placed.left_out.push(format!("render model {:#010x}: no coverage", mode.0));
                continue;
            };
            let at = matrix(&p.placement);
            let posed = match rest.posed(p.nodes.as_deref()) {
                Ok(posed) => posed,
                Err(why) => {
                    // The pose is not this model's: it draws at rest, named.
                    placed.left_out.push(format!("object {:#x}: its pose ({why}); drawn at rest", p.key));
                    rest.pose.clone()
                }
            };
            let nodes = world_nodes(&posed, &at);
            let lighting = lighting_record(p.light.as_ref(), p.colours.as_ref(), self.functions_of(p.definition.0));
            let instance = match scene.push_instance(frame_scene::InstanceInput {
                key: InstanceKey(p.key),
                definition: p.definition.0,
                model: mode.0,
                nodes: &nodes,
                sphere: rest.placed_sphere(&at),
                lighting,
                defaults,
            }) {
                Ok(instance) => instance,
                Err(why) => {
                    placed.left_out.push(format!("object {:#x}: instance {why:?}", p.key));
                    continue;
                }
            };
            let pose = TagPose { matrix: at, ..posed };
            for &(section, node) in &rest.sections {
                let Some(view) = cover.view_sections.get(&section) else { continue };
                let map = cover.node_maps.get(usize::from(section)).map(Vec::as_slice).unwrap_or(&[]);
                let rows = match pose.rows(node, map) {
                    Ok(rows) => rows,
                    Err(why) => {
                        placed.left_out.push(format!("model {:#010x} section {section}: its rows ({why})", mode.0));
                        continue;
                    }
                };
                let (mut first, mut drawn) = (Vec::new(), Vec::new());
                for &(part, shader) in &view.layer3 {
                    if !cover.ranges.contains_key(&(section, part)) {
                        placed.left_out.push(format!("model {:#010x} section {section} part {part}: no layer-3 program", mode.0));
                        continue;
                    }
                    let flags = if cover.triangle_lists.get(&(section, part)).copied().unwrap_or(false) {
                        PartFlags::NONE
                    } else {
                        PartFlags::STRIP
                    };
                    let key = frame_scene::ItemKey { record: 0, shader, section, part, implementation: IMPLEMENTATION };
                    if scene.push_part_at_level(instance, slot, key, 3, flags, None, None, 0, &rows).is_ok() {
                        slot += 1;
                        placed.parts += 1;
                        drawn.push(part);
                        // Layer 1 lays the depth (and the accumulation) this
                        // part's layer-3 passes test equal against.
                        let passes = lit.as_ref().and_then(|l| l.layer_pass_count(mode.0, 1, 0, section, part, shader));
                        if let Some(passes) = passes.and_then(|n| u8::try_from(n).ok()).filter(|&n| n > 0) {
                            first.push(part);
                            items.first.push(ItemPart { key: p.key, model: mode.0, section, part, shader, passes, flags, rows: rows.clone(), lighting });
                        }
                    }
                }
                for &(part, shader, passes) in &view.sorted {
                    let flags = if cover.triangle_lists.get(&(section, part)).copied().unwrap_or(false) {
                        PartFlags::NONE
                    } else {
                        PartFlags::STRIP
                    };
                    items.sorted.push(ItemPart { key: p.key, model: mode.0, section, part, shader, passes, flags, rows: rows.clone(), lighting });
                }
                let item = |(part, shader, passes, flags)| ItemPart { key: p.key, model: mode.0, section, part, shader, passes, flags, rows: rows.clone(), lighting };
                let numbers = |parts: &[(u8, u32, u8, PartFlags)]| parts.iter().map(|part| part.0).collect::<Vec<_>>();
                // The layers over layer 3, and layer 2 after the lights: over
                // any part whose shader has a pass in one, a part with no
                // layer 3 too (an emblem).
                let (mut over, mut named) = (Vec::new(), String::new());
                for (layer, items) in OVER.into_iter().zip(&mut items.over) {
                    let parts = parts_in(cover, mode.0, layer, section);
                    if parts.is_empty() {
                        continue;
                    }
                    let these = numbers(&parts);
                    if layer == native_render::object_program_gpu::PRT_LAYER && cover.prt.is_some() {
                        // The stream and the constants are the entry's, which
                        // the game makes per object (`engine::render::prt`).
                        placed.left_out.push(format!("model {:#010x} section {section} parts {these:?}: layer 5 reads the object's light transfer, which only the running game makes", mode.0));
                        continue;
                    }
                    named += &format!(", layer {layer} {these:?}");
                    over.extend(these);
                    items.extend(parts.into_iter().map(item));
                }
                let overlay = parts_in(cover, mode.0, OVERLAY, section);
                let overlaid = numbers(&overlay);
                items.overlay.extend(overlay.into_iter().map(item));
                let sorted: Vec<u8> = view.sorted.iter().map(|s| s.0).collect();
                let neither: Vec<String> = view
                    .neither
                    .iter()
                    .filter(|&&part| u8::try_from(part).map_or(true, |part| !overlaid.contains(&part) && !over.contains(&part)))
                    .map(|&part| match cover.unlayered.get(&(section, part)) {
                        Some(what) => format!("{part} ({what})"),
                        None => part.to_string(),
                    })
                    .collect();
                placed.sections.push(format!(
                    "model {:#010x} section {section}: layer 3 {drawn:?}, layer 1 {first:?}, layer 2 {overlaid:?}, layer 15 {sorted:?}{named}, neither [{}]",
                    mode.0,
                    neither.join(", ")
                ));
            }
            placed.instances.end = instance + 1;
        }
        (placed, items)
    }
}

impl HostObjects {
    /// The placements' object shadows for `camera`'s view, as the game's
    /// shadow list picks a view's from its live objects: each placement a
    /// root at rest with its tags' policy, type and LOD distance and its
    /// light's sample, ranked across frames (the view's history) by the
    /// list's own code (`nearby_casters::host_casters`).
    pub fn casters(&self, placements: &[HostPlacement], camera: &frame_scene::Camera) -> Vec<frame_scene::NearbyCaster> {
        let roots: Vec<_> = placements
            .iter()
            .filter_map(|p| Some(host_root(p, &self.rest.get(&p.definition.0)?.1, self.shadow.get(&p.definition.0)?)))
            .collect();
        let mut ranking = self.ranking.lock().unwrap_or_else(|e| e.into_inner());
        scene_extract::layout::nearby_casters::host_casters(&roots, camera, &mut ranking, 0)
    }

    /// `definition`'s nodes at rest in model space (each the inverse of its
    /// inverse bind): what [`HostPlacement::nodes`] replaces, for a host
    /// to check its pose against.
    pub fn rest_nodes(&self, definition: TagId) -> Option<Vec<frame_scene::NodeMatrix>> {
        let (_, rest) = self.rest.get(&definition.0)?;
        Some(rest.pose.rest.iter().copied().map(node_matrix).collect())
    }

    /// Offers the loaded definitions' sun caster models for scenes of map
    /// `map_epoch`, as the game's object load does for its map
    /// (`sun_casters::set_models`): the Dynamic cascades skin the scene's
    /// casters from them. With the ground they stand on
    /// ([`Self::stand_on`]), which the frame graph's object shadows fall on
    /// in the other lightings; with none, whatever ground another host's
    /// frame offered is withdrawn.
    pub fn offer_casters(&self, map_epoch: u64) {
        let models: native_render::sun_casters::SharedModels = Arc::clone(&self.casters) as _;
        native_render::sun_casters::set_models(map_epoch, Some(&models));
        native_render::sun_casters::set_world(map_epoch, self.ground.as_ref());
    }

    /// The model `build` makes of `definition`'s geometry, to draw it in
    /// ([`Self::wear`]) in place of its default variant's: another variant,
    /// or a region left off ([`Self::load_to_dress`]). `build` leaves the
    /// geometry as it found it. Its own tags still say how it is lit and
    /// what it casts.
    pub fn dress(
        &mut self, definition: TagId,
        build: impl FnOnce(&mut RenderModelGeometry) -> Result<native_render::model_load::DefaultModel, String>,
    ) -> Result<Dress, String> {
        let (mode, _) = self.rest.get(&definition.0).ok_or("the object did not load")?;
        let geometry = self.geometry.get_mut(mode).ok_or("the geometry of its model was not kept")?;
        let built = build(geometry)?;
        Ok(Dress { rest: Arc::new(RestModel::of(geometry, &built)), caster: Some(Arc::new(built.model)) })
    }

    /// Draws `definition` in `dress`, which was made for it. A host that
    /// goes from one to another keeps them: this only changes which is on.
    pub fn wear(&mut self, definition: TagId, dress: &Dress) {
        let Some((_, rest)) = self.rest.get_mut(&definition.0) else { return };
        let casters = &self.casters;
        self.own.entry(definition.0).or_insert_with(|| Dress { rest: Arc::clone(rest), caster: casters.of_definition(definition.0) });
        *rest = Arc::clone(&dress.rest);
        self.cast_by(definition, dress.caster.as_ref());
    }

    /// Draws `definition` as it was read again ([`Self::wear`]).
    pub fn undress(&mut self, definition: TagId) {
        let Some(own) = self.own.remove(&definition.0) else { return };
        if let Some((_, rest)) = self.rest.get_mut(&definition.0) {
            *rest = own.rest;
        }
        self.cast_by(definition, own.caster.as_ref());
    }

    fn cast_by(&mut self, definition: TagId, caster: Option<&Arc<native_render::model::Model>>) {
        if let Some(caster) = caster {
            self.casters = Arc::new(self.casters.dressed(definition.0, Arc::clone(caster)));
        }
    }

    /// Gives the objects the level their shadows fall on.
    pub fn stand_on(&mut self, ground: ShadowGround) {
        self.ground = Some(Arc::new(ground));
    }

    /// Places `placements` ([`Self::place`]) and plans their layer-3 draws
    /// with the game's own planner (`plan::opaque`, the render thread's
    /// for the game's objects), from the open view of `scene` and the plan
    /// inputs a host has: the material clock `time` and nothing guest-read
    /// (no `c[20]` row, no fade, no structure-lit streams). An object whose
    /// pipeline is still compiling is held whole, as in the game; the
    /// draws that are ready make the game's objects stage (`ObjectsPass`,
    /// the opaque slot), which lights the parts with the live sun and its
    /// cascades' shadow under Dynamic (`LitObjects::set_sun_live`).
    /// `target` is the device and formats the pipelines are made for.
    pub fn stage(
        &self, scene: &mut frame_scene::SceneBuilder, placements: &[HostPlacement], defaults: Option<frame_scene::Defaults>,
        time: Option<f64>, target: Target,
    ) -> Result<ObjectsDraw, String> {
        self.stage_as(scene, placements, defaults, time, target, false)
    }

    /// [`Self::stage`] for objects standing in the 3D sky (`sky`: the far
    /// models, `native_objects_glue/far.rs`): they cast no object shadow on
    /// the ground below and offer no caster models (the level's own are
    /// the game's), and the stage keeps its look in the world debug views
    /// as the sky's runs do ([`ObjectsPass::sky`]).
    pub fn stage_as(
        &self, scene: &mut frame_scene::SceneBuilder, placements: &[HostPlacement], defaults: Option<frame_scene::Defaults>,
        time: Option<f64>, target: Target, sky: bool,
    ) -> Result<ObjectsDraw, String> {
        let placed = self.place(scene, placements, defaults);
        self.stage_placed(scene, placements, placed, time, target, sky)
    }

    /// [`Self::stage`] for a stage of its own (Pose's character), with the
    /// layers around layer 3 drawn too, as the game's frame draws an
    /// object's (`plan.rs`):
    ///
    /// - before it, layer 1 ([`ObjectsDraw::before`]): each layer-3 part
    ///   whose shader has a layer-1 pass lays the depth its layer-3 passes
    ///   test equal against and fills the accumulation target they sample,
    ///   drawn into that target over the scene's depth
    ///   (`level_objects::layers::object_layer_ops`);
    /// - over it, the layers of [`OVER`] in their order
    ///   ([`ObjectsDraw::over`]): each part whose shader has a pass in one
    ///   (a reflection in 8, a material's own glow in 7), sampled at `time`;
    /// - after it and the lights, layer 2 ([`ObjectsDraw::after`]): each
    ///   part whose shader has a layer-2 pass, one with no layer 3 too (Chief's
    ///   emblem). `c[18]` is carried through all of them from layer 1;
    /// - then the sorted layer ([`ObjectsDraw::sorted`]):
    ///   each placement's layer-15 parts (glass, a shield's sheen)
    ///   as the sorted list draws an object's, the farthest placement first.
    ///
    /// A layer-1 or layer-3 pipeline still compiling holds the object whole
    /// (`plan::holds_object`). World and Pose use [`ObjectsDraw::into_ops`]
    /// to keep the target bindings around these stages.
    pub fn stage_sorted(
        &self, scene: &mut frame_scene::SceneBuilder, placements: &[HostPlacement], defaults: Option<frame_scene::Defaults>,
        time: Option<f64>, target: Target,
    ) -> Result<ObjectsDraw, String> {
        let (placed, mut items) = self.place_parts(scene, placements, defaults);
        let eye = scene.open().map_or([0.0; 3], |(_, view)| view.camera.position);
        // The sorted list's order across objects: back to front by each
        // placement's distance from the eye; a placement's parts keep
        // their order (section, then part), as the list keeps an object's.
        let far = |key: u32| {
            placements.iter().find(|p| p.key == key).map_or(0.0, |p| (0..3).map(|k| (p.placement.position[k] - eye[k]).powi(2)).sum::<f32>())
        };
        items.sorted.sort_by(|a, b| far(b.key).total_cmp(&far(a.key)));
        let inputs = frame_scene::LayerInputs { time, defaults, ..Default::default() };
        let frame = scene.scene().map_or(0, |s| s.id.frame);
        let token = view_token(frame, 0);
        let layer_models = || -> Arc<dyn LayerModels> { Arc::<Models>::clone(&self.models) };
        // No guest's material bank: `c[18]` starts at zero on the device and
        // in the bank, with no upload pending (layers 1 and 17 refuse a
        // pending one: `MaterialConstant18::apply`); each item layer carries
        // it on to the next, as the game's plan does (`plan.rs`, `layered`).
        let mut c18 = native_render::object_program_gpu::MaterialConstant18::new([0.; 4], Some([0; 4]), Some(false));
        let first = if items.first.is_empty() {
            None
        } else {
            Some(plan_items(&self.models, scene, ONE, &items.first, inputs, target.clone(), c18)?)
        };
        if let Some(first) = &first {
            c18 = first.c18;
        }
        let mut out = self.stage_from(scene, placements, placed, time, target.clone(), false, &mut c18)?;
        if let Some(first) = first {
            out.placed.left_out.extend(first.refused);
            out.placed.first = first.parts;
            if first.warming {
                // Layer 1 holds its object whole, as layer 3 does.
                out.warming = true;
                out.stage = None;
                out.issued[0] = 0;
                return Ok(out);
            }
            if !first.draws.is_empty() {
                let texaccum = frame_accumulation(&first.draws);
                out.before = layers::object_layer_ops(0, token, ONE, layer_models(), first.draws, texaccum);
            }
        }
        if !out.before.is_empty() || out.stage.is_some() {
            // The game's frame clears the accumulation target to zero before
            // layer 1 (`native_layers_glue::frame`), and layer 3 samples it
            // even where layer 1 drew nothing. The renderer's targets
            // outlive a frame: without the clear, layer 1 draws over what
            // the last frame left there.
            out.before.insert(0, accumulation_clear());
        }
        for (layer, parts) in OVER.into_iter().zip(&items.over).filter(|(_, parts)| !parts.is_empty()) {
            let planned = plan_layer(&self.models, scene, layer, parts, inputs, c18)?;
            c18 = planned.c18;
            out.placed.left_out.extend(planned.refused);
            out.placed.over += planned.parts;
            let states = {
                let mut lit = self.models.lit.lock().unwrap_or_else(|e| e.into_inner());
                let lit = lit.as_mut().ok_or("objects: the GPU geometry is not uploaded")?;
                lit.frame_pipeline_states(&target.0, target.1, target.2, &planned.draws)
            };
            // As the game issues them: a pipeline still compiling holds its
            // own draw, and an object layer 3 holds draws in none of these.
            let (draws, _, waits) = plan::issue(planned.draws, &states, &out.held, 0);
            out.warming |= waits;
            if draws.is_empty() {
                continue;
            }
            out.issued[1] += draws.len();
            let texaccum = frame_accumulation(&draws);
            out.over.extend(layers::object_layer_ops(0, token, layer, layer_models(), draws, texaccum));
        }
        if !items.overlay.is_empty() {
            // Layer 2, after the lights: a pipeline still compiling holds
            // only its own draws (`plan::issue`).
            let overlay = plan_items(&self.models, scene, OVERLAY, &items.overlay, inputs, target.clone(), c18)?;
            out.placed.left_out.extend(overlay.refused);
            out.placed.overlay = overlay.parts;
            out.warming |= overlay.warming;
            if !overlay.warming && !overlay.draws.is_empty() {
                out.issued[1] += overlay.draws.len();
                let texaccum = frame_accumulation(&overlay.draws);
                out.after = layers::object_layer_ops(0, token, OVERLAY, layer_models(), overlay.draws, texaccum);
            }
        }
        if items.sorted.is_empty() {
            return Ok(out);
        }
        // The sorted list binds no material row of its own: the sky's
        // entry (`sky::plan`).
        let none = native_render::object_program_gpu::MaterialConstant18::new([0.; 4], None, None);
        let sorted = plan_items(&self.models, scene, SORTED, &items.sorted, inputs, target, none)?;
        out.placed.left_out.extend(sorted.refused);
        out.placed.sorted = sorted.parts;
        out.warming |= sorted.warming;
        if !sorted.warming && !sorted.draws.is_empty() {
            out.issued[1] += sorted.draws.len();
            out.sorted = Some(Box::new(ObjectsPass {
                slot: ViewSlot::Late, view: 0, models: Arc::clone(&self.models), draws: sorted.draws, dynamic: None, mirror_extra: Vec::new(), mirror_bodies: Vec::new(), texaccum: None, spheres: Default::default(), bodies_after: 0, sky: false,
            }));
        }
        Ok(out)
    }

    /// The casters, the plan and the opaque stage of `placed`
    /// ([`Self::stage_as`]).
    pub fn stage_placed(
        &self, scene: &mut frame_scene::SceneBuilder, placements: &[HostPlacement], placed: Placed, time: Option<f64>,
        target: Target, sky: bool,
    ) -> Result<ObjectsDraw, String> {
        let mut c18 = native_render::object_program_gpu::MaterialConstant18::new([0.; 4], None, None);
        self.stage_from(scene, placements, placed, time, target, sky, &mut c18)
    }

    /// [`Self::stage_placed`] from the material bank's rows `c18`, left as
    /// the parts leave them for the layers over layer 3.
    #[allow(clippy::too_many_arguments)]
    fn stage_from(
        &self, scene: &mut frame_scene::SceneBuilder, placements: &[HostPlacement], placed: Placed, time: Option<f64>,
        target: Target, sky: bool, c18: &mut native_render::object_program_gpu::MaterialConstant18,
    ) -> Result<ObjectsDraw, String> {
        // The view's object shadows: the Dynamic cascades cast them
        // (`Stage::set_casters` hands them to the world's sun frame).
        let shadows = if sky { None } else { scene.open().map(|(built, view)| (self.casters(placements, &view.camera), built.id.map_epoch)) };
        if let Some((casters, epoch)) = shadows.filter(|(casters, _)| !casters.is_empty()) {
            self.offer_casters(epoch);
            scene.add_nearby_casters(casters).map_err(|why| format!("objects: casters {why:?}"))?;
        }
        let mut out = ObjectsDraw {
            before: Vec::new(), over: Vec::new(), after: Vec::new(), stage: None, sorted: None, warming: false, held: HashSet::new(), issued: [0, 0], placed,
        };
        if out.placed.parts == 0 {
            return Ok(out);
        }
        let index = scene
            .push_object_plan(frame_scene::ObjectPlanInputs { instances: out.placed.instances.clone(), time, ..Default::default() })
            .map_err(|why| format!("objects plan: {why:?}"))?;
        let built = scene.scene().ok_or("objects: no scene is open")?;
        let (view, instances, inputs) = built.object_plan(index).ok_or("objects: the plan is not in the scene")?;
        let again = target.clone();
        let (draws, mut states) = match plan::opaque_from(&self.models, built, view, instances, inputs, c18, || target) {
            plan::Opaque::Draws(draws, states) => (draws, states),
            plan::Opaque::Dropped => return Err("objects: the mounted geometry is unavailable".into()),
        };
        if sky && !draws.is_empty() {
            // A far model of the 3D sky is part of the level: its variants
            // are built (at the map's load, by [`Self::prewarm`], else here),
            // never left warming for a later frame.
            let mut lit = self.models.lit.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(lit) = lit.as_mut() {
                states = lit.built_pipeline_states(&again.0, again.1, again.2, &draws);
            }
        }
        let held = plan::held_objects(draws.iter().zip(&states).map(|((_, d), s)| (3, d.instance, s)));
        let (draws, _, waits) = plan::issue(draws, &states, &held, 0);
        out.warming = waits;
        out.held = held;
        out.issued[0] = draws.len();
        if !draws.is_empty() {
            let texaccum = frame_accumulation(&draws);
            out.stage = Some(Box::new(ObjectsPass {
                slot: ViewSlot::OpaqueBase, view: 0, models: Arc::clone(&self.models), draws, dynamic: None, mirror_extra: Vec::new(), mirror_bodies: Vec::new(), texaccum, spheres: Default::default(), bodies_after: 0, sky,
            }));
        }
        Ok(out)
    }
}

/// What [`HostObjects::stage`] gives a frame.
pub struct ObjectsDraw {
    /// The ops before the opaque stage, in the frame's `Opaque` slot:
    /// layer 1's ([`HostObjects::stage_sorted`]: the accumulation target
    /// cleared, then bound over the scene's depth, the layer's stage, the scene's colour
    /// bound again). Empty from [`HostObjects::stage`].
    pub before: Vec<native_render::stage::FrameOp>,
    /// The ops after the opaque stage, in the frame's `Opaque` slot: a stage
    /// for each layer of [`OVER`] that draws ([`HostObjects::stage_sorted`]).
    /// Empty from [`HostObjects::stage`].
    pub over: Vec<native_render::stage::FrameOp>,
    /// The ops after the lights, in the frame's `AfterLights` slot before
    /// [`Self::sorted`]: layer 2's stage ([`HostObjects::stage_sorted`]).
    /// Empty from [`HostObjects::stage`].
    pub after: Vec<native_render::stage::FrameOp>,
    /// The game's objects stage for the opaque slot; `None` when no draw
    /// is ready.
    pub stage: Option<Box<dyn native_render::stage::Stage>>,
    /// The sorted layer's stage for the `Transparents` slot
    /// ([`HostObjects::stage_sorted`]); `None` from [`HostObjects::stage`],
    /// and while a sorted pipeline compiles.
    pub sorted: Option<Box<dyn native_render::stage::Stage>>,
    /// An object's pipeline is still compiling (they publish at a frame's
    /// end): a later frame draws it.
    pub warming: bool,
    /// The objects held whole while a layer-3 pipeline of theirs compiles
    /// ([`plan::held_objects`]).
    pub held: HashSet<InstanceKey>,
    /// The draws the stages carry: the opaque stage's, and the ones over it
    /// (layers [`OVER`], 2 and 15), after the held objects are left out.
    pub issued: [usize; 2],
    /// What the placement pushed and left out.
    pub placed: Placed,
}

impl ObjectsDraw {
    /// The hosted view's operations in draw order. Layer 1 binds the
    /// accumulation target over scene depth before the opaque colour pass.
    /// The sorted layer is last, over the sky and the screen fog, as the
    /// game draws its sorted list.
    pub fn into_ops(self) -> Vec<(frame_types::Slot, native_render::FrameOp)> {
        use frame_types::{Slot, SlotAt};
        use native_render::FrameOp;
        let stage = |slot: Slot, stage| (slot, FrameOp::Stage { slot: SlotAt { slot, view: 0 }, stage });
        let mut ops: Vec<_> = self.before.into_iter().map(|op| (Slot::Opaque, op)).collect();
        ops.extend(self.stage.map(|s| stage(Slot::Opaque, s)));
        ops.extend(self.over.into_iter().map(|op| (Slot::Opaque, op)));
        ops.extend(self.after.into_iter().map(|op| (Slot::AfterLights, op)));
        ops.extend(self.sorted.map(|s| stage(Slot::Transparents, s)));
        ops
    }
}

/// What [`plan_items`] made of a layer's parts.
pub struct ItemsPlanned {
    pub draws: Vec<(u32, PlannedDraw)>,
    /// The parts planned.
    pub parts: usize,
    /// Each part pass the planner refused, named.
    pub refused: Vec<String>,
    /// A pipeline of the draws is still compiling: none is drawn. False
    /// from [`plan_layer`], which asks for no pipeline.
    pub warming: bool,
    /// The material bank's `c[18]` after the draws, for the next layer.
    pub c18: native_render::object_program_gpu::MaterialConstant18,
}

/// `layer`'s items of `parts` in the open view of `scene`, planned as the
/// game's plan plans an object's items of a layer besides 3 (`plan.rs`'s
/// `layered`) and the sky's walk its own ([`sky::plan`]): a layer pass
/// carrying `inputs`, one item per part and pass in the order given, each
/// planned through the part's program of the layer on the opaque pass's
/// device states with its own pass states over them
/// (`LayerState::GuestPrefix`), `c[18]` carried from item to item. Layer 1's
/// pass is the game's (the stencil off, the accumulation target its
/// colour); the sorted layer's is the sky's. A part pass that does not
/// plan is named and left out; a pipeline still compiling marks the whole
/// set warming.
pub fn plan_items(
    models: &Arc<Models>, scene: &mut frame_scene::SceneBuilder, layer: u8, parts: &[ItemPart], inputs: frame_scene::LayerInputs,
    target: Target, c18: native_render::object_program_gpu::MaterialConstant18,
) -> Result<ItemsPlanned, String> {
    let mut out = plan_layer(models, scene, layer, parts, inputs, c18)?;
    if out.draws.is_empty() {
        return Ok(out);
    }
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let lit = lit.as_mut().ok_or("objects: the GPU geometry is not uploaded")?;
    let (gpu, colour, depth) = target;
    out.warming = !lit.frame_pipelines_ready(&gpu, colour, depth, &out.draws).map_err(|why| format!("objects: a layer {layer} pipeline: {why}"))?;
    Ok(out)
}

/// [`plan_items`] without the pipelines its draws need.
fn plan_layer(
    models: &Arc<Models>, scene: &mut frame_scene::SceneBuilder, layer: u8, parts: &[ItemPart], inputs: frame_scene::LayerInputs,
    c18: native_render::object_program_gpu::MaterialConstant18,
) -> Result<ItemsPlanned, String> {
    use frame_scene::{ItemKey, LayerItem, LayerOwner, LayerPass};
    use native_render::object_program_gpu::{LayerPlanRefusal, ObjectLayerEntry};
    // An object's item layers (1, 2 and [`OVER`]) are the game's (`frame.rs`); the
    // sorted layer's are the sky's.
    let game = layer != SORTED;
    let index = scene
        .push_layer(LayerPass { layer, stencil_off: game, texaccum: game, items: 0..0, remainder: 0, inputs })
        .map_err(|why| format!("objects: layer {layer}'s pass {why:?}"))?;
    // An item layer draws the layer-3 implementation's class; the sorted
    // layer the template's level 0 passes, as the sky's.
    let implementation = if game { IMPLEMENTATION } else { 0 };
    let mut slot = 0;
    for p in parts {
        for pass in 0..p.passes {
            let item = LayerItem {
                slot, owner: LayerOwner::Object(InstanceKey(p.key)),
                key: ItemKey { record: 0, shader: p.shader, section: p.section, part: p.part, implementation },
                level: 0, pass, model: p.model, rows: 0..0, lighting: p.lighting, flags: p.flags, subparts: None, refusal: None, prt: None,
            };
            scene.push_layer_item(item, &p.rows).map_err(|why| format!("objects: a layer {layer} item {why:?}"))?;
            slot += 1;
        }
    }
    let (built, _) = scene.open().ok_or("objects: no scene is open")?;
    let pass = built.layer_passes.get(index as usize).ok_or("objects: the layer's pass is not in the scene")?;
    // `c18`: the bank's row at the layer's entry; a pass that writes it
    // leaves its row to the items after it, in this layer and the later
    // ones.
    let mut entry = ObjectLayerEntry { states: opaque_states(), c18 };
    let mut out = ItemsPlanned { draws: Vec::new(), parts: 0, refused: Vec::new(), warming: false, c18 };
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    let lit = lit.as_mut().ok_or("objects: the GPU geometry is not uploaded")?;
    for item in built.items_of(pass) {
        match lit.plan_layer_item(item.model, layer, built, pass, item, &entry) {
            Ok(planned) => {
                out.parts += usize::from(item.pass == 0);
                entry.c18 = lit.c18_after(item.model, entry.c18, &planned);
                out.draws.extend(planned.into_iter().map(|d| (item.model, d)));
            }
            // The game's draw returns before it draws: nothing to match.
            Err(LayerPlanRefusal::InputsUnsupplied(_)) => {}
            Err(why) => out.refused.push(format!(
                "model {:#010x} section {} part {} pass {} (layer {layer}): {why:?}",
                item.model, item.key.section, item.key.part, item.pass
            )),
        }
    }
    out.c18 = entry.c18;
    Ok(out)
}

/// The accumulation target (`Game(1)`) cleared to zero, as the game's frame
/// clears it before layer 1 (`native_layers_glue::frame`).
pub fn accumulation_clear() -> native_render::stage::FrameOp {
    native_render::stage::FrameOp::Clear {
        colour: frame_types::TargetRef::Game(1),
        depth: frame_types::TargetRef::None,
        clear: gfx::state::Clear { color: Some([0.0; 4]), depth: None, stencil: None, color_mask: None },
    }
}

/// Layer 1: the depth and the texture accumulation an object's layer 3
/// draws over (`frame.rs`'s `ITEM_LAYERS`, drawn before layer 3).
pub const ONE: u8 = 1;

/// The sorted layer ([`frame`]'s `SORTED_LAYER`).
pub const SORTED: u8 = 15;

/// Layer 2: an object's parts drawn after the lights (`level_objects::layers::layer_slot`).
pub const OVERLAY: u8 = native_render::layer_pass::OVERLAY_LAYER;

/// The layers an object draws over its layer 3, before the lights, in the
/// game's order (`frame.rs`'s `ITEM_LAYERS`): the precomputed light's 5, the
/// environment map's 8, 20, and the self-illumination's 7, which is what a
/// material shines with by itself.
pub const OVER: [u8; 4] = [5, 8, 20, 7];

/// The layer-3 implementation a placed object draws: the light class of
/// a record with no lightmap placement under an active lightmap group
/// (`render_bridge::native_scene_lists::records::light_class`).
pub const IMPLEMENTATION: usize = 2;

/// A look made of a definition's geometry ([`HostObjects::dress`]): the
/// parts it draws, and the model its shadows are cast by.
pub struct Dress {
    rest: Arc<RestModel>,
    caster: Option<Arc<native_render::model::Model>>,
}

/// Placed objects' definitions loaded by the game's loader for a host
/// with no game (Studio's Edit view;
/// docs/engine/native-render/objects/native-objects-host.md): each
/// definition's render model, its programs and textures
/// ([`load_definition`], as the map load makes them), its sun caster
/// model and its rest model.
pub struct HostObjects {
    pub models: Arc<Models>,
    /// Per definition datum, its render model and rest model.
    pub rest: HashMap<u32, (TagId, Arc<RestModel>)>,
    /// Per definition datum, what its tags give its object shadow.
    pub shadow: HashMap<u32, ShadowTags>,
    /// Per definition datum, the change colours a new object of it takes
    /// ([`change_colours_of`]); none for one with no change colours block.
    pub colours: HashMap<u32, [[f32; 3]; 4]>,
    /// Per definition datum, the names its model's shaders' animated
    /// properties read ([`shader_function_names`]) and the names it exports
    /// ([`export_names`]).
    pub names: HashMap<u32, (Vec<u32>, Vec<u32>)>,
    /// Per definition datum, the values of the names it exports that are
    /// known at rest ([`exports_at_rest`]).
    pub exported: HashMap<u32, Vec<(u32, f32)>>,
    /// Per definition datum whose materials move by the clock, how long the
    /// slowest of them takes to come round, in seconds ([`Self::swing`]).
    swings: HashMap<u32, f64>,
    /// The scenario is not a solo one (`[scenario + 0x10]` non-zero), what
    /// the emblem callout tests.
    pub multiplayer: bool,
    /// What the objects' emblem names answer ([`Self::set_emblem`]); `None`
    /// gives no function values.
    pub emblem: Option<HostEmblem>,
    /// The view's object-shadow history across frames.
    pub ranking: Mutex<scene_extract::layout::nearby_casters::Ranking>,
    /// Per definition datum, the definitions with no render model to
    /// draw ([`load_definition`]'s `None`): placed, they draw nothing, as
    /// in the game.
    pub drawless: HashSet<u32>,
    /// What lights the map's objects ([`Self::light_over`]).
    pub lights: LightRules,
    /// The level the objects' shadows fall on ([`Self::stand_on`]).
    pub ground: Option<native_render::sun_casters::SharedWorld>,
    /// Per render model, its geometry, for [`Self::dress`]; empty for a
    /// load that keeps none.
    geometry: HashMap<TagId, RenderModelGeometry>,
    /// Per definition that is dressed, what it wore as it was read
    /// ([`Self::undress`]).
    own: HashMap<u32, Dress>,
    /// The models the shadows are cast by, as they are dressed.
    casters: Arc<crate::SunModels>,
    /// What of the objects does not draw here, each named.
    pub gaps: Vec<String>,
}

impl HostObjects {
    /// Loads `definitions` (object tags of `map`) with the game's loader
    /// on `device`. `files`, `palettes`, `formats` and `seams` are as for
    /// [`HostSky::load`]. A definition that does not load is a named gap;
    /// the others draw.
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>,
        definitions: &[TagId], device: &wgpu::Device, queue: &wgpu::Queue, seams: Seams,
    ) -> Result<Self, String> {
        Self::load_with(map, files, palettes, formats, definitions, device, queue, seams, None, false)
    }

    /// [`Self::load`] that keeps the models' geometry, so that a definition
    /// can be drawn in another of its looks ([`Self::wear`]). A definition
    /// can also be a model or a render model that no object need have
    /// ([`resolve_shown`], [`load_bare`]).
    #[allow(clippy::too_many_arguments)]
    pub fn load_to_dress(
        map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>,
        definitions: &[TagId], device: &wgpu::Device, queue: &wgpu::Queue, seams: Seams,
    ) -> Result<Self, String> {
        Self::load_with(map, files, palettes, formats, definitions, device, queue, seams, None, true)
    }

    /// [`Self::load`] of a whole level's definitions: the models are read
    /// and their programs parsed on several threads, each of which opens the
    /// map with `again`, ahead of their upload.
    #[allow(clippy::too_many_arguments)]
    pub fn load_ahead(
        again: Reopen<'_>, palettes: StagePalettes, formats: Option<StreamFormats>,
        definitions: &[TagId], device: &wgpu::Device, queue: &wgpu::Queue, seams: Seams,
    ) -> Result<Self, String> {
        let (map, files) = again()?;
        Self::load_with(map, files, palettes, formats, definitions, device, queue, seams, Some(again), false)
    }

    #[allow(clippy::too_many_arguments)]
    fn load_with(
        map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>,
        definitions: &[TagId], device: &wgpu::Device, queue: &wgpu::Queue, seams: Seams, again: Option<Reopen<'_>>, keep: bool,
    ) -> Result<Self, String> {
        let mut o = opened(map, files, palettes, formats, false, seams).map_err(|e| e.to_string())?;
        let mut loaded = Loaded::default();
        loaded.casters.rest = Some(HashMap::new());
        let mut index = HashMap::new();
        let mut gaps = Vec::new();
        let mut seen = HashSet::new();
        let mut shadow = HashMap::new();
        let mut drawless = HashSet::new();
        let mut colours = HashMap::new();
        let mut exported = HashMap::new();
        let group = |o: &Opened, tag: TagId| o.map.tag(tag).map(|t| t.group).ok();
        let object = |o: &Opened, tag: TagId| group(o, tag).is_none_or(tags::object::is_object_group);
        let (bare, whole): (Vec<TagId>, Vec<TagId>) =
            definitions.iter().copied().filter(|d| seen.insert(*d)).partition(|&d| group(&o, d) == Some(MODE));
        let resolved: Vec<_> = whole.into_iter()
            .map(|definition| (definition, super::resolve_shown(&o, definition))).collect();
        let mut modes = HashSet::new();
        let modes = resolved.iter().filter_map(|(_, found)| Some(found.as_ref().ok()?.as_ref()?.mode))
            .filter(|&mode| modes.insert(mode)).collect();
        let shared = again.and_then(|_| read_ahead::Shared::new(modes, device));
        let used = std::thread::scope(|threads| {
            let mut ahead = again.zip(shared.as_ref())
                .map(|(again, shared)| read_ahead::ReadAhead::start(threads, shared, again, &o, (device, queue)));
            for (definition, mut resolved) in resolved {
                let mut read = None;
                if let Ok(Some(found)) = &mut resolved {
                    let variant = variant_value(found.model.variant.index(), found.model.variant_count);
                    if object(&o, definition) {
                        exported.insert(definition.0, exports_at_rest(&o, definition, variant));
                    }
                    if let Some((model, cutouts)) = ahead.as_mut().and_then(|ahead| ahead.take(found.mode)) {
                        read = Some(model);
                        found.cutouts = cutouts;
                    }
                }
                match load_definition(&mut o, &mut loaded, (device, queue), definition, resolved, &mut |_| read.take()) {
                    Ok(Some((mode, _))) if !object(&o, definition) => {
                        index.insert(definition.0, mode);
                        shadow.insert(definition.0, ShadowTags::ALONE);
                    }
                    Ok(Some((mode, _))) => {
                        index.insert(definition.0, mode);
                        if let Some(c) = change_colours_of(&o, definition) {
                            colours.insert(definition.0, c);
                        }
                        match ShadowTags::read(&o, definition) {
                            Ok(tags) => {
                                shadow.insert(definition.0, tags);
                            }
                            Err(why) => gaps.push(format!("object {:#010x}: its shadow's tags ({why})", definition.0)),
                        }
                    }
                    Ok(None) => {
                        drawless.insert(definition.0);
                    }
                    Err(why) => {
                        let name = o.map.tag(definition).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("{:#010x}", definition.0));
                        gaps.push(format!("object {name}: {why}"));
                    }
                }
            }
            for mode in bare {
                match load_bare(&mut o, &mut loaded, (device, queue), mode) {
                    Ok(()) => {
                        index.insert(mode.0, mode);
                        shadow.insert(mode.0, ShadowTags::ALONE);
                    }
                    Err(why) => gaps.push(format!("render model {:#010x}: {why}", mode.0)),
                }
            }
            let used = o.decoder.used().clone();
            match ahead {
                Some(ahead) => ahead.finish(used),
                None => used,
            }
        });
        // Flush queued texture writes before the models draw.
        queue.submit([]);
        let mut geometry = HashMap::new();
        for &mode in index.values().filter(|_| keep) {
            if !geometry.contains_key(&mode) {
                match RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta)) {
                    Ok(read) => {
                        geometry.insert(mode, read);
                    }
                    Err(why) => gaps.push(format!("render model {:#010x}: its geometry again ({why})", mode.0)),
                }
            }
        }
        let Loaded { coverage, lit, h1, h3, mut casters, .. } = loaded;
        let kept = casters.rest.take().unwrap_or_default();
        let rest = index.iter().filter_map(|(&d, &mode)| Some((d, (mode, Arc::clone(kept.get(&d)?))))).collect();
        let mut models = Models::default();
        models.seams = seams;
        models.lit = lit;
        models.h1 = h1;
        models.h3 = h3;
        models.coverage = coverage;
        models.index = index.iter().map(|(&d, &mode)| (d as u16, mode.0)).collect();
        models.palettes = used;
        let casters = Arc::new(casters.finish());
        models.sun_models = Some(Arc::clone(&casters) as _);
        // The names each definition's shaders read, from the shaders its
        // drawn parts name (every layer alike), and the names it exports;
        // and how long those that follow the clock take.
        let mut swings = HashMap::new();
        let names = {
            let coverage = models.coverage.read().unwrap_or_else(|e| e.into_inner());
            index
                .iter()
                .map(|(&d, mode)| {
                    let mut read = Vec::new();
                    if let Some(cover) = coverage.get(mode) {
                        let shaders = cover.part_shaders.values().flatten().map(|&(_, s)| s);
                        let sorted = cover.view_sections.values().flat_map(|v| &v.sorted).map(|&(_, s, _)| s);
                        let mut seen = HashSet::new();
                        for shader in shaders.chain(sorted).filter(|s| seen.insert(*s)) {
                            shader_function_names(&o, shader, &mut read);
                            for period in shader_properties(&o, shader).iter().filter_map(clock_period) {
                                let longest = swings.entry(d).or_insert(period);
                                *longest = longest.max(period);
                            }
                        }
                    }
                    (d, (read, if object(&o, TagId(d)) { export_names(&o, TagId(d)) } else { Vec::new() }))
                })
                .collect()
        };
        let lights = LightRules::read(&mut o).unwrap_or_else(|why| {
            gaps.push(why);
            LightRules::default()
        });
        let multiplayer = o.map.scenario().map(|s| s.id).is_some_and(|s| tag_word(&o, s, 0x10).is_ok_and(|w| w & 0xffff != 0));
        Ok(Self {
            models: Arc::new(models), rest, shadow, colours, names, exported, swings, multiplayer, emblem: None, ranking: Mutex::default(), drawless, lights, ground: None, gaps,
            geometry, own: HashMap::new(), casters,
        })
    }

    /// Answers the objects' emblem names with `emblem` (the executable's
    /// names and constants, `None` for none): each placement's lighting
    /// then carries the values its shaders' animated properties read
    /// (`Lighting::functions`) that `bab40` answers at the base level's
    /// emblem callout (`HostEmblem::answer`) for a body holding a new
    /// profile's emblem. A name the definition exports
    /// with no value at rest ([`exports_at_rest`]), or another level
    /// answers, is left out, and its draw is refused by name. The World
    /// viewport sets none.
    pub fn set_emblem(&mut self, emblem: Option<HostEmblem>) {
        self.emblem = emblem;
    }

    /// The function values a placement of `definition` draws with: of the
    /// names its shaders read, name 0's 0, what the definition itself
    /// exports at rest, and with an emblem ([`Self::set_emblem`]) what that
    /// answers.
    pub fn functions_of(&self, definition: u32) -> frame_scene::FunctionValues {
        let mut values = frame_scene::FunctionValues::default();
        let Some((names, exports)) = self.names.get(&definition) else { return values };
        let own = self.exported.get(&definition).map_or(&[][..], Vec::as_slice);
        for &name in names {
            let answer = if name == 0 {
                // No name: `bab40` answers false, the callback 0. It is the
                // range input of a property that has none.
                Some(0.0)
            } else if exports.contains(&name) {
                own.iter().find(|(exported, _)| *exported == name).map(|&(_, value)| value)
            } else {
                self.emblem.and_then(|emblem| emblem.answer(name, BodyEmblem::default(), self.multiplayer))
            };
            if let Some(value) = answer {
                values.insert(name, value);
            }
        }
        values
    }

    /// How long the materials of `definition` take to come round by the
    /// clock, the slowest of them, in seconds: a glow that swings, a texture
    /// that slides. `None` when none of them follows the clock.
    pub fn swing(&self, definition: TagId) -> Option<f64> {
        self.swings.get(&definition.0).copied()
    }

    /// The change colours a new object of `definition` takes, for
    /// [`HostPlacement::colours`]: `None` for a definition with no change
    /// colours block or that did not load.
    pub fn change_colours(&self, definition: TagId) -> Option<[[f32; 3]; 4]> {
        self.colours.get(&definition.0).copied()
    }

    /// Where the game samples the level's light for `definition` at
    /// `placement`: the middle of its bounding sphere (body `+0x30`,
    /// `0x000bdef0`), which its tag puts and not its model's box. `None`
    /// when it did not load.
    pub fn light_point(&self, definition: TagId, placement: &frame_scene::NodeMatrix) -> Option<[f32; 3]> {
        let (_, rest) = self.rest.get(&definition.0)?;
        let tags = self.shadow.get(&definition.0)?;
        Some(middle_of(rest, tags, &matrix(placement)))
    }

    /// The light the game gives `definition` over `floor`.
    pub fn light_over(&self, definition: TagId, floor: &FloorTexels) -> HostLight {
        self.lights.over(floor, self.shadow.get(&definition.0).map_or(u8::MAX, |tags| tags.object_type))
    }

    /// The render model of `definition` and its nodes at rest in its own
    /// space; `None` when it did not load.
    pub fn skeleton_of(&self, definition: TagId) -> Option<(TagId, Vec<frame_scene::NodeMatrix>)> {
        let (mode, rest) = self.rest.get(&definition.0)?;
        Some((*mode, world_nodes(&rest.pose, &Matrix::IDENTITY)))
    }

    /// How many definitions loaded, each with a rest model to place.
    pub fn loaded(&self) -> usize {
        self.rest.len()
    }

    /// The bounding sphere (centre, radius) in model space of the rest
    /// model of `definition`; `None` when it did not load.
    pub fn sphere_of(&self, definition: TagId) -> Option<([f32; 3], f32)> {
        self.rest.get(&definition.0).map(|(_, rest)| rest.sphere)
    }

    /// Half the bounding box along the model's x, y and z axes of the rest
    /// model of `definition`; `None` when it did not load.
    pub fn half_extent_of(&self, definition: TagId) -> Option<[f32; 3]> {
        self.rest.get(&definition.0).map(|(_, rest)| rest.half)
    }

    /// What of the objects does not draw here, each named.
    pub fn gaps(&self) -> &[String] {
        &self.gaps
    }

    /// Bytes the loaded models hold on the GPU as vertex and index
    /// buffers (what a cache charges them).
    pub fn geometry_bytes(&self) -> u64 {
        self.models.lit.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |lit| lit.geometry_bytes())
    }

    /// Builds every pipeline `definition` draws, for the device and
    /// formats of `target`, in a scene of its own that is thrown away: the
    /// definition is placed at rest and planned as a far model of the 3D
    /// sky is every frame ([`Self::stage_as`] with `sky`), with the
    /// inputs' `defaults` and the material clock `time`. A map's load calls
    /// it, so a frame's plan finds the variants built and the model never
    /// waits on the first frame. Pipelines need the device and formats,
    /// not the game's scene. `Err` names why nothing would draw.
    pub fn prewarm(
        &self, definition: TagId, defaults: frame_scene::Defaults, time: Option<f64>,
        target: Target,
    ) -> Result<usize, String> {
        let mut scene = scene_of_its_own().map_err(|why| format!("prewarm: {why}"))?;
        let placement = HostPlacement { key: 0, definition, placement: frame_scene::NodeMatrix::IDENTITY, light: None, nodes: None, colours: None };
        let drawn = self.stage_as(&mut scene, &[placement], Some(defaults), time, target, true)?;
        if drawn.stage.is_none() {
            return Err(if drawn.placed.left_out.is_empty() {
                "no part of it has a draw".to_owned()
            } else {
                drawn.placed.left_out.join("; ")
            });
        }
        Ok(drawn.placed.parts)
    }

    /// Builds every pipeline [`Self::stage_sorted`] draws `placement` with,
    /// in every layer of it, in a scene that is thrown away. For the thread
    /// that loads an object somebody waits to see: the compile workers run
    /// at the lowest priority there is (`background::lower_current`), so
    /// what they have not begun is built on this thread, at its own. How
    /// many draws there are.
    pub fn build_pipelines(
        &self, placement: &HostPlacement, defaults: Option<frame_scene::Defaults>, time: Option<f64>, target: Target,
    ) -> Result<usize, String> {
        let mut scene = scene_of_its_own().map_err(|why| format!("pipelines: {why}"))?;
        let placements = std::slice::from_ref(placement);
        let (placed, items) = self.place_parts(&mut scene, placements, defaults);
        let inputs = frame_scene::LayerInputs { time, defaults, ..Default::default() };
        // Every layer is asked for before the first is built here, so the
        // workers help with the later ones.
        let mut draws = Vec::new();
        let mut c18 = native_render::object_program_gpu::MaterialConstant18::new([0.; 4], Some([0; 4]), Some(false));
        let layers = std::iter::once((ONE, &items.first)).chain(OVER.into_iter().zip(&items.over)).chain([(OVERLAY, &items.overlay)]);
        for (layer, parts) in layers {
            if !parts.is_empty() {
                let planned = plan_items(&self.models, &mut scene, layer, parts, inputs, target.clone(), c18)?;
                c18 = planned.c18;
                draws.extend(planned.draws);
            }
        }
        if !items.sorted.is_empty() {
            let none = native_render::object_program_gpu::MaterialConstant18::new([0.; 4], None, None);
            draws.extend(plan_items(&self.models, &mut scene, SORTED, &items.sorted, inputs, target.clone(), none)?.draws);
        }
        // As a far model's, layer 3's are built as it is staged.
        let opaque = self.stage_placed(&mut scene, placements, placed, time, target.clone(), true)?;
        let (gpu, colour, depth) = target;
        if let Some(lit) = self.models.lit.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            lit.built_pipeline_states(&gpu, colour, depth, &draws);
        }
        Ok(opaque.issued[0] + draws.len())
    }
}

/// A scene with one view open, for a plan that is made and not drawn.
fn scene_of_its_own() -> Result<frame_scene::SceneBuilder, String> {
    let mut scene = frame_scene::SceneBuilder::default();
    scene.begin(frame_scene::SceneId { map_epoch: 0, frame: 0, tick: 0 });
    let camera = frame_scene::Camera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 70f32.to_radians(),
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.0625,
        far: 1024.0,
    };
    let key = frame_scene::ViewKey { kind: frame_scene::ViewKind::Game, player: 0, view: 0 };
    scene.open_view(key, camera).map_err(|why| format!("{why:?}"))?;
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_objects_keep_depth_before_colour_and_overlays_before_glass() {
        use frame_types::Slot::{AfterLights, Opaque, Transparents};
        use native_render::FrameOp;
        struct Pass(&'static str);
        impl native_render::Stage for Pass {
            fn name(&self) -> &'static str { self.0 }
            fn record(&mut self, _: &gfx::external::ExternalAttachments, _: &native_render::program::ViewInputs) -> native_render::stage::StageWork {
                unreachable!("only the order of the frame ops is under test")
            }
        }
        let draw = ObjectsDraw {
            before: vec![accumulation_clear(), FrameOp::Stage {
                slot: frame_types::SlotAt { slot: Opaque, view: 0 }, stage: Box::new(Pass("depth")),
            }],
            stage: Some(Box::new(Pass("colour"))),
            over: vec![FrameOp::Stage {
                slot: frame_types::SlotAt { slot: Opaque, view: 0 }, stage: Box::new(Pass("glow")),
            }],
            after: vec![FrameOp::Stage {
                slot: frame_types::SlotAt { slot: AfterLights, view: 0 }, stage: Box::new(Pass("overlay")),
            }],
            sorted: Some(Box::new(Pass("glass"))),
            warming: false, held: HashSet::new(), issued: [0; 2], placed: Placed::default(),
        };
        let order: Vec<_> = draw.into_ops().into_iter().map(|(slot, op)| match op {
            FrameOp::Clear { .. } => (slot, "clear"),
            FrameOp::Stage { slot: at, stage } => {
                assert_eq!(at.slot, slot);
                (slot, stage.name())
            }
            _ => panic!("unexpected frame operation"),
        }).collect();
        assert_eq!(order, [(Opaque, "clear"), (Opaque, "depth"), (Opaque, "colour"), (Opaque, "glow"), (AfterLights, "overlay"), (Transparents, "glass")]);
    }

    /// A material with a clock of its own puts out no light: an object with
    /// none stays in the inputs' defaults.
    #[test]
    fn a_range_input_with_no_name_makes_no_lighting() {
        let mut functions = frame_scene::FunctionValues::default();
        functions.insert(0, 0.0);
        assert!(lighting_record(None, None, functions).is_none());
        assert_eq!(lighting_record(None, Some(&[[1.0; 3]; 4]), functions).unwrap().functions.get(0), Some(0.0));
        functions.insert(0x0400_0a12, 0.5);
        assert!(lighting_record(None, None, functions).is_some());
    }

    /// Only a property with no input follows the clock, over its period.
    #[test]
    fn a_material_swings_by_the_properties_that_follow_the_clock() {
        let seconds = |s: f32| s.to_bits();
        assert_eq!(clock_period(&[0, 0, seconds(8.0)]), Some(8.0));
        assert_eq!(clock_period(&[0, 0x0400_0a12, seconds(2.5)]), Some(2.5), "its range input does not stop it");
        assert_eq!(clock_period(&[0x0400_0a12, 0, seconds(8.0)]), None, "an object's function drives it");
        for none in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(clock_period(&[0, 0, seconds(none)]), None);
        }
    }

    /// A model of a turned node and a palette: two nodes, the second
    /// moved up one, and one compound node halfway between.
    fn rest_model() -> RestModel {
        let bind = |z: f32| Matrix { position: [0.0, 0.0, -z], ..Matrix::IDENTITY };
        let inverse_binds = vec![bind(0.0), bind(1.0)];
        RestModel {
            sections: vec![(0, 1), (1, -1)],
            pose: TagPose {
                matrix: Matrix::IDENTITY,
                offset: [0.0; 3],
                rest: inverse_binds.iter().map(Matrix::inverse).collect(),
                inverse_binds,
                one_matrix: false,
                blends: Some(vec![([0, 1, 0xff, 0xff], [0.5, 0.5, 0.0])]),
            },
            sphere: ([0.0, 0.0, 0.5], 1.0),
            half: [0.5, 0.5, 0.5],
        }
    }

    /// At rest every node's rows, and every palette entry's, compound
    /// ones included, are the placement's own: the vertices land where
    /// the placement puts their model-space positions.
    #[test]
    fn a_placed_objects_rows_at_rest_are_its_placements() {
        let model = rest_model();
        let at = Matrix { scale: 2.0, forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], position: [5.0, 6.0, 7.0] };
        let pose = TagPose { matrix: at, ..model.pose.clone() };
        let close = |a: &[[f32; 4]], b: &[[f32; 4]]| a.len() == b.len() && a.iter().flatten().zip(b.iter().flatten()).all(|(x, y)| (x - y).abs() < 1e-5);
        let one = at.rows().to_vec();
        assert!(close(&pose.rows(1, &[]).unwrap(), &one));
        let palette: Vec<_> = [one.clone(), one.clone(), one].concat();
        assert!(close(&pose.rows(-1, &[0, 1, 2]).unwrap(), &palette));
        // Its nodes are the placement after each rest matrix; its sphere
        // is placed and scaled.
        let nodes = model.nodes(&at);
        assert_eq!(nodes[1].position, [5.0, 6.0, 9.0]);
        assert_eq!(model.placed_sphere(&at), ([5.0, 6.0, 8.0], 2.0));
    }

    /// Posed nodes take the rest matrices' place: a node turned a quarter
    /// about up moves the vertices bound to it (its rows are the placement
    /// after the posed node after its inverse bind), the node left at rest
    /// keeps the placement's rows, and the instance's nodes are the
    /// placement after the posed ones. A pose of the wrong length is
    /// refused, named.
    #[test]
    fn posed_nodes_replace_rest_matrices() {
        let model = rest_model();
        let at = Matrix { position: [5.0, 0.0, 0.0], ..Matrix::IDENTITY };
        // Node 1 sits one up at rest; posed, it is turned a quarter about
        // up and moved to two up.
        let turned = Matrix { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], position: [0.0, 0.0, 2.0], scale: 1.0 };
        let posed = [model.pose.rest[0], turned].map(node_matrix).to_vec();
        let pose = TagPose { matrix: at, ..model.posed(Some(&posed)).unwrap() };
        // A vertex bound to node 1 one forward of it at bind (model space
        // [1, 0, 1]) lands one along the turned node's forward, two up.
        let rows = pose.rows(1, &[]).unwrap();
        let apply = |r: &[[f32; 4]], p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2] + r[i][3]) };
        let moved = apply(&rows, [1.0, 0.0, 1.0]);
        assert!(moved.iter().zip([5.0, 1.0, 2.0]).all(|(a, b)| (a - b).abs() < 1e-5), "{moved:?}");
        // Node 0 is at rest: the placement's own rows.
        let still = apply(&pose.rows(0, &[0]).unwrap(), [1.0, 0.0, 0.0]);
        assert!(still.iter().zip([6.0, 0.0, 0.0]).all(|(a, b)| (a - b).abs() < 1e-5), "{still:?}");
        let nodes = world_nodes(&pose, &at);
        assert_eq!(nodes[1].position, [5.0, 0.0, 2.0]);
        assert_eq!(nodes[1].forward, [0.0, 1.0, 0.0]);
        // No pose is the rest pose; a short one is named.
        assert_eq!(model.posed(None).unwrap().rest, model.pose.rest);
        assert_eq!(model.posed(Some(&posed[..1])).unwrap_err(), "1 posed nodes for a model of 2");
    }

    /// A level's light lands in the lighting copy where the light build
    /// leaves it: ambient at `+0x10`, primary at `+0x30`, its direction at
    /// `+0x3c`, the sample length and strength 1.
    #[test]
    fn a_level_light_is_the_lighting_copys_light() {
        let light = engine::render::level_light::ObjectLight {
            ambient: [0.25, 0.5, 2.0],
            primary: [0.5; 3],
            primary_direction: [0.0, 0.0, -2.0],
            secondary: [0.125; 3],
            secondary_direction: [0.0, 0.0, 1.0],
        };
        let l = level_lighting(&light);
        let v = |o: u32| l.vector(o).map(f32::from_bits);
        assert_eq!(v(0x10), [0.25, 0.5, 1.0]);
        assert_eq!(v(0x30), [0.5; 3]);
        assert_eq!(v(0x3c), [0.0, 0.0, -1.0]);
        assert_eq!(v(0x48), [0.125; 3]);
        assert_eq!([0x28, 0x2c].map(|o| f32::from_bits(l.word(o))), [1.0, 1.0]);
        assert_eq!(l.colour_count(), 0);
    }

    /// An object is lit from the way its floor is, else by the sky's sun,
    /// and by nothing with neither.
    #[test]
    fn an_object_takes_its_floors_light_or_the_suns() {
        let sun = ([0.8, 0.5, 0.2], [0.6, 0.0, 0.8]);
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        let lit = floor_light(None, Some(sun)).unwrap();
        assert!(near(lit.primary_direction, [-0.6, 0.0, -0.8]), "{:?}", lit.primary_direction);
        assert!(lit.ambient[0] > lit.ambient[2] && lit.ambient[2] > 0.0);
        // The floor's colour, and the sun's way where the floor has none.
        let floor = floor_light(Some(([0.1, 0.4, 0.1], [0.0; 3])), Some(sun)).unwrap();
        assert!(floor.ambient[1] > floor.ambient[0] && near(floor.primary_direction, lit.primary_direction));
        // A way from below is one from above; a dark floor's first light is
        // the one from overhead.
        let below = floor_light(Some(([1.0; 3], [0.0, 1.0, -1.0])), None).unwrap();
        assert!(near(below.primary_direction, [0.0, 0.5f32.sqrt(), -(0.5f32.sqrt())]), "{:?}", below.primary_direction);
        let dark = floor_light(Some(([0.01; 3], [1.0, 0.0, 0.1])), None).unwrap();
        assert_eq!(dark.primary_direction, [0.0, 0.0, -1.0]);
        assert_eq!(floor_light(None, None), None);
    }

    /// A model's variants share out the function input `variant`, and an
    /// object's function is off where its curve is 0 unless its flags keep
    /// it on.
    #[test]
    fn an_objects_own_functions_follow_its_variant() {
        use tags::effects::function::Function;
        assert_eq!([0, 1, 2].map(|i| variant_value(Some(i), 3)), [1.0 / 3.0, 2.0 / 3.0, 1.0]);
        assert_eq!((variant_value(None, 3), variant_value(Some(0), 0)), (0.0, 0.0));

        // The identity, over the output range 0.2 to 0.6.
        let mut bytes = [0u8; 0x14];
        bytes[4..8].copy_from_slice(&0.2f32.to_le_bytes());
        bytes[8..12].copy_from_slice(&0.6f32.to_le_bytes());
        let ramp = Function::parse(&bytes).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        assert!(near(export_value(0, 0.0, &ramp, 0.5), 0.4));
        assert!(near(export_value(1, 0.0, &ramp, 0.25), 0.5), "bit 0 inverts the input");
        assert_eq!(export_value(0, 0.5, &ramp, 0.5), 0.0, "below its least value it is off");
        assert!(near(export_value(4, 0.5, &ramp, 0.5), 0.4), "bit 2 keeps it on");
        assert_eq!(export_value(2, 0.0, &ramp, 0.0), 0.0, "with bit 1 the input turns it off");
        assert!(near(export_value(0, 0.0, &ramp, 0.0), 0.2));
    }

    /// A placed scenery object above the ground casts: the shadow list
    /// keeps it (policy 2, at full strength, above the draw threshold)
    /// with its nodes at rest under its placement, and under a sun the
    /// cascade puts the ground below it along the sun in the same texel
    /// as its top, deeper: its shadow. A scenery object whose tags allow
    /// bipeds and vehicles only (policy 0) casts none, as in the game.
    #[test]
    fn a_placed_object_shadows_the_ground_below_it() {
        let rest = rest_model();
        let at = Matrix { position: [6.0, 0.0, 3.0], ..Matrix::IDENTITY };
        let placement = HostPlacement { key: 7, definition: TagId(0xe001_0002), placement: node_matrix(at), light: None, nodes: None, colours: None };
        let scenery = ShadowTags { object_type: 6, policy: 2, last_lod: f32::MAX, middle: [0.0; 3] };
        let camera = frame_scene::Camera {
            position: [0.0, 0.0, 2.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.2, projection_xy: None,
            viewport: [0, 0, 480, 640], near: 0.1, far: 500.0,
        };
        let ranking = &mut scene_extract::layout::nearby_casters::Ranking::default();
        let casters = scene_extract::layout::nearby_casters::host_casters(&[host_root(&placement, &rest, &scenery)], &camera, ranking, 0);
        assert_eq!(casters.len(), 1);
        let caster = &casters[0];
        assert_eq!((caster.handle, caster.definition), (7, 0xe001_0002));
        assert!(caster.strength > native_render::sun_casters::DRAW_THRESHOLD, "{}", caster.strength);
        assert_eq!(caster.towards_light, [0.0, 0.0, 1.0], "no light: the build's own, straight down");
        assert_eq!(caster.nodes, rest.nodes(&at));
        // The top of the object (its second node) and the ground below it
        // along the sun share the cascade's texel; the ground is deeper.
        let top = caster.nodes[1].position;
        assert_eq!(top, [6.0, 0.0, 4.0]);
        let to_sun = { let v = [0.3f32, -0.2, 1.0]; let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); v.map(|x| x / n) };
        let c = native_render::sun_world::fit(&camera, to_sun, 300.0)[0];
        let row = |r: [f32; 4], p: [f32; 3]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
        let k = top[2] / to_sun[2];
        let ground: [f32; 3] = std::array::from_fn(|i| top[i] - to_sun[i] * k);
        assert!(ground[2].abs() < 1e-4);
        for r in 0..2 {
            assert!((row(c.rows[r], ground) - row(c.rows[r], top)).abs() < 1e-3, "the shadow is in the top's texel");
        }
        assert!(row(c.rows[2], ground) > row(c.rows[2], top), "and deeper than the caster");
        let biped_only = ShadowTags { policy: 0, ..scenery };
        let fresh = &mut scene_extract::layout::nearby_casters::Ranking::default();
        let none = scene_extract::layout::nearby_casters::host_casters(&[host_root(&placement, &rest, &biped_only)], &camera, fresh, 0);
        assert!(none.is_empty(), "a policy-0 scenery object is not admitted");
    }

    /// The level's light is sampled under the middle the object's own tag
    /// puts from its root node, turned and scaled with it.
    #[test]
    fn an_objects_middle_goes_with_its_placement() {
        let tags = ShadowTags { object_type: 1, policy: 0, last_lod: 0.0, middle: [1.0, 0.0, 0.5] };
        let at = Matrix { scale: 2.0, forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], position: [5.0, 6.0, 7.0] };
        assert_eq!(middle_of(&rest_model(), &tags, &at), [5.0, 8.0, 8.0]);
    }

    /// The sample a placement's shadow takes: its level light's direction
    /// towards the light, strength 1, or what its light says of the shadow;
    /// with no light, straight up.
    #[test]
    fn a_placements_shadow_sample_is_its_lights() {
        assert_eq!(shadow_sample(None), Some(([0.0, 0.0, 1.0], 1.0)));
        let light = engine::render::level_light::ObjectLight {
            ambient: [0.0; 3], primary: [0.5; 3], primary_direction: [1.0, 0.0, 0.0], secondary: [0.0; 3], secondary_direction: [0.0; 3],
        };
        let mut light = HostLight::from(light);
        assert_eq!(shadow_sample(Some(&light)), Some(([-1.0, 0.0, 0.0], 1.0)));
        light.cast = Some(Cast { direction: [0.0, 0.0, -1.0], strength: 0.25 });
        assert_eq!(shadow_sample(Some(&light)), Some(([0.0, 0.0, 1.0], 0.25)));
    }
}
