//! The game's sky stage for a host with no guest (Studio's Edit view;
//! docs/engine/native-render/objects/native-objects-sky-host.md): the
//! scenario's sky model loaded by the walk's own loader ([`sky::load`]),
//! planned by its own planner ([`sky::plan`]) into the objects' late run
//! ([`ObjectsPass`]), with the rows the guest's sky would have made from
//! the tags ([`TagSky`]) in place of guest memory.
//!
//! ```text
//!  map file + the executable's constants
//!        |  HostSky::load: the sky tag -> its render model -> sky::load
//!        v
//!  HostSky::stage(scene, camera): TagSky rows -> sky::plan -> ObjectsPass
//!        v
//!  the frame's AfterLights slot, as the game's ViewSlot::Late
//! ```
use super::*;
use scene_extract::layout::sky_rows::{self, Matrix, SkyConstants, TagSky};
pub use crate::native_map::{MapReader, NativeMap};

/// The `sky ` tag's placement (`0x0003ebd0`): its scale (`+0x14`), the
/// share of the camera's position it follows (`+0x18`) and its turn about
/// up (`+0x80`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Placement {
    scale: f32,
    translation: f32,
    angle: f32,
}

/// One sky model, loaded and drawn as the game's walk draws it.
pub struct HostSky {
    models: Arc<Models>,
    mode: TagId,
    sections: Vec<sky::Section>,
    /// Each drawn section's rigid node (`section +0x2c`), by section index.
    nodes: HashMap<u16, i16>,
    /// The model's nodes and blend rows; [`TagSky::matrix`] is made per
    /// frame from the camera.
    pose: TagSky,
    placement: Placement,
    constants: SkyConstants,
    /// What of the sky does not draw here, each named.
    gaps: Vec<String>,
}

impl HostSky {
    /// Loads `sky` (a `sky ` tag of `map`) with the walk's loader on
    /// `device`: its render model's layer-15 parts, their programs and
    /// textures. `files` are the map's resource files, `palettes` the
    /// stage palettes the scene binds and `formats` the game's stream
    /// formats (both from the executable).
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>, sky: TagId,
        constants: SkyConstants, device: &wgpu::Device, queue: &wgpu::Queue,
    ) -> Result<Self, String> {
        let mut o = opened(map, files, palettes, formats, false).map_err(|e| e.to_string())?;
        let word = |o: &Opened, tag: TagId, offset: u32| -> Result<u32, String> {
            let root = o.map.tags().iter().find(|t| t.id == tag).and_then(|t| t.location).ok_or_else(|| format!("tag {:#010x} has no data", tag.0))?;
            let bytes = o.ctx.meta.slice(root.address + offset, 4).map_err(|e| format!("tag {:#010x} +{offset:#x}: {e}", tag.0))?;
            Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
        };
        let mode = TagId(word(&o, sky, 4)?);
        if mode == TagId::NULL {
            return Err("the sky names no render model".into());
        }
        let placement = Placement {
            scale: f32::from_bits(word(&o, sky, 0x14)?),
            translation: f32::from_bits(word(&o, sky, 0x18)?),
            angle: f32::from_bits(word(&o, sky, 0x80)?),
        };
        let one_matrix = word(&o, mode, 4)? & 0x4 != 0;
        let geo = RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta)).map_err(|e| e.to_string())?;
        let inverse_binds: Vec<Matrix> = geo.nodes.iter().map(|n| {
            let w = &n.wire.unknown_028;
            Matrix::from_words(&std::array::from_fn(|i| w[i]))
        }).collect();
        let pose = TagSky {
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
        let sections = sky::load(&mut o, mode, device, queue, &mut lit, &mut h3)?;
        queue.submit([]);
        let nodes = sections.iter().filter_map(|s| Some((s.index, geo.sections.get(usize::from(s.index))?.wire.rigid_node))).collect();
        let mut gaps = Vec::new();
        if sections.iter().any(|s| !s.h3.is_empty()) {
            gaps.push("sky model: its Halo 3 parts (the family's sky stage) are not drawn with no game".to_owned());
        }
        let mut models = Models::default();
        models.lit = Mutex::new(lit);
        let models = Arc::new(models);
        Ok(Self { models, mode, sections, nodes, pose, placement, constants, gaps })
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
        target: (wgpu::Device, wgpu::TextureFormat, wgpu::TextureFormat),
    ) -> Result<SkyStage, String> {
        let p = self.placement;
        let c = self.constants;
        let pose = TagSky { matrix: sky_rows::sky_matrix(p.scale, p.translation, p.angle, c.elevation, c.up, camera), ..self.pose.clone() };
        let rows = |section: &sky::Section| {
            let node = self.nodes.get(&section.index).copied().unwrap_or(-1);
            pose.rows(node, &section.node_map).map_err(str::to_owned)
        };
        Ok(match sky::plan(&self.models, self.mode, &self.sections, inputs, scene, target, rows)? {
            sky::Planned::Pass(pass) => SkyStage::Draw(Box::new(pass)),
            sky::Planned::Nothing => SkyStage::Nothing,
            sky::Planned::Held => SkyStage::Warming,
        })
    }
}

/// What [`HostSky::stage`] gives a frame.
pub enum SkyStage {
    /// The game's stage that draws the sky.
    Draw(Box<dyn native_render::stage::Stage>),
    /// No part has a layer-15 pass: the game draws nothing either.
    Nothing,
    /// A pipeline is still compiling (they publish at a frame's end): a
    /// later frame draws it.
    Warming,
}
