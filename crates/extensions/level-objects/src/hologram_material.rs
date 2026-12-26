//! The retail layer-21 override for multiplayer maps whose shader table
//! lacks it. Shader, vertex programs and texture datums belong to the
//! introduction cache. The mesh streams, formats and view belong to the
//! map in which Forge draws the projection.

use super::*;
use native_render::object_program_gpu::HOLOGRAM_LAYER;

pub const MAP: &str = "00a_introduction";
pub const SHADER: &str = r"objects\characters\prophet\shaders\regret_holo";

pub type VertexProgram = (Vec<u8>, Vec<u16>);

pub struct Source {
    pub material: HashMap<u16, LitMaterial>,
    pub programs: HashMap<TagId, Vec<Option<VertexProgram>>>,
    pub map: NativeMap,
    pub files: assets::ResourceFiles,
    pub decoder: StageDecoder,
    pub images: StageImages,
    /// Cube and volume stage bitmaps, decoded whole
    /// (`native_render::stage_images::MapStageSource`).
    pub layered: LayeredImages,
}

impl Source {
    pub fn read(palettes: StagePalettes, seams: &Seams) -> Result<Self, load::Error> {
        // Never resolved here: the main menu asks for it ahead
        // (`native_map::ask`), and a load that comes first draws without it.
        let (mut map, files) = (seams.ready_map)(MAP)?.ok_or(
            "its level is not resolved yet (asked for, off the VFS lock); this load draws Forge projections without it",
        )?;
        let shader = map.tag(map::TagQuery::NameInGroup(SHADER, SHAD))?.id;
        let mut lib = tags_material::ShaderLibrary::read(&mut map)?;
        let mut material = lib.material(shader, None)?;
        material
            .layers
            .retain(|layer| layer.layer == usize::from(HOLOGRAM_LAYER) && !layer.passes.is_empty());
        if material.layers.is_empty() {
            return Err(format!("{SHADER} has no layer {HOLOGRAM_LAYER}").into());
        }

        let mut programs = HashMap::new();
        let passes = material.layers.iter().flat_map(|layer| &layer.passes);
        for vs in passes
            .flat_map(|pass| &pass.implementations)
            .filter_map(|imp| imp.vertex_shader)
        {
            if programs.contains_key(&vs) {
                continue;
            }
            let address = map
                .tag(vs)?
                .location
                .ok_or("hologram vertex shader has no address")?
                .address;
            let meta = lib.metadata();
            // A section selects 0, 1, 2 or two plus its u8 influence count.
            let count = look::classification_count(meta, address)
                .ok_or("hologram vertex classifications do not read")?
                .min(u32::from(u8::MAX) + 3);
            let classes = (0..count)
                .map(|index| {
                    Some((
                        look::vertex_program(meta, address, index)?,
                        look::vertex_semantics(meta, address, index)?,
                    ))
                })
                .collect();
            programs.insert(vs, classes);
        }
        let material = shader_material(&map, &lib, material)?;
        Ok(Self {
            material: HashMap::from([(OVERRIDE_MATERIAL, material)]),
            programs,
            map,
            files,
            decoder: StageDecoder::new(palettes),
            images: StageImages::new(),
            layered: LayeredImages::new(),
        })
    }

    pub fn compile(
        &mut self,
        sections: &[LitSection<'_>],
        formats: &StreamFormats,
        engine: &EngineStages,
    ) -> LitBuild {
        let mut vertex = |vs, geometry, influences| {
            let classes = self
                .programs
                .get(&vs)
                .ok_or("hologram vertex shader missing")?;
            let index = object_streams::classification(geometry, influences, classes.len() as u32)
                .ok_or("unsupported hologram vertex classification")?;
            classes
                .get(index as usize)
                .and_then(Clone::clone)
                .ok_or_else(|| format!("hologram vertex classification {index} has no program"))
        };
        let mut image = MapStageSource {
            map: &mut self.map,
            files: &mut self.files,
            decoder: &mut self.decoder,
            images: &mut self.images,
            layered: &mut self.layered,
        };
        let mut build = lit_model(
            sections,
            &self.material,
            formats,
            engine,
            &mut vertex,
            &mut image,
        );
        for program in &mut build.input.programs {
            program.source_map = Some(MAP);
        }
        for (_, layer, why) in &build.layer_refused {
            log_override_refusal(
                self.material[&OVERRIDE_MATERIAL].material.shader.0,
                *layer,
                why,
            );
        }
        build
    }
}
