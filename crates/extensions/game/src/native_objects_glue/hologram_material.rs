//! The retail layer-21 override for multiplayer maps whose shader table
//! lacks it. Shader, vertex programs and texture datums belong to the
//! introduction cache. The mesh streams, formats and view belong to the
//! map in which Forge draws the projection.

use super::*;
use native_render::object_program_gpu::HOLOGRAM_LAYER;

pub(super) const MAP: &str = "00a_introduction";
const SHADER: &str = r"objects\characters\prophet\shaders\regret_holo";

type VertexProgram = (Vec<u8>, Vec<u16>);

pub(super) struct Source {
    material: HashMap<u16, LitMaterial>,
    programs: HashMap<TagId, Vec<Option<VertexProgram>>>,
    map: NativeMap,
    files: assets::ResourceFiles,
    decoder: StageDecoder,
    images: StageImages,
}

impl Source {
    pub(super) fn read(palettes: StagePalettes) -> Result<Self, load::Error> {
        let (mut map, files) = native_map::open(MAP)?;
        let shader = map.tag(map::TagQuery::NameInGroup(SHADER, SHAD))?.id;
        let mut lib = tags::material::ShaderLibrary::read(&mut map)?;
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
        })
    }

    pub(super) fn compile(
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
        let mut image = |stage, bitmap, index| {
            self.decoder
                .decode(
                    &mut self.map,
                    &mut self.files,
                    &mut self.images,
                    bitmap,
                    index,
                    stage,
                    true,
                )
                .ok()?;
            self.images.get(&self.decoder.stage_key((bitmap, index), stage)).cloned()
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
