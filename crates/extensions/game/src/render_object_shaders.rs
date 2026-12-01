//! What `render.object`'s `parts` stage says about each part's material
//! (docs/extensions/agent/agent-api-render-checks.md, "render.object"): the
//! shader and its template by name, and the layer-3 implementation the
//! part's record picked, with each texture stage's source and whether it
//! resolves to something the draw can bind. Read from the map's tags with
//! the same material resolver the native load uses; the GPU's own bind is
//! not consulted.

use serde_json::{Value, json};
use tags::material::{
    Material, ResolvedImplementation, ShaderLibrary, TextureSource, VectorTarget,
};

/// The layer whose pass is an object's lit pass.
const LIT_LAYER: usize = 3;

/// One part's material, as far as the tags say.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderFacts {
    pub shader: String,
    pub template: String,
    /// The layer-3 pass: its implementation count and the picked one.
    pub declared: usize,
    pub picked: Option<ImplFacts>,
    /// Why the material (or the picked implementation) did not resolve.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImplFacts {
    pub index: usize,
    pub vertex_shader: Option<String>,
    pub stages: Vec<StageFacts>,
    /// The engine inputs it reads and where they land.
    pub inputs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StageFacts {
    pub stage: usize,
    /// `bitmap`, `default` (the rasterizer's default texture), `lightmap`,
    /// `engine:N`, `unset` (the slot is not written) or `none`.
    pub source: String,
    pub bitmap: Option<String>,
    /// Whether the draw has a texture for it: a bitmap that is in the map,
    /// the default, the lightmap or an engine texture. `unset` and a
    /// bitmap the map does not hold are not.
    pub bound: bool,
}

impl ShaderFacts {
    /// Whether every stage the picked implementation samples has a texture.
    pub fn all_bound(&self) -> bool {
        self.picked
            .as_ref()
            .is_some_and(|i| i.stages.iter().all(|s| s.bound))
    }

    pub fn json(&self) -> Value {
        json!({
            "shader": self.shader, "template": self.template,
            "layer3_implementations": self.declared,
            "implementation": self.picked.as_ref().map(|i| json!({
                "index": i.index, "vertex_shader": i.vertex_shader,
                "stages": i.stages.iter().map(|s| json!({
                    "stage": s.stage, "source": s.source, "bitmap": s.bitmap, "bound": s.bound,
                })).collect::<Vec<_>>(),
                "inputs": i.inputs,
            })),
            "every_stage_bound": self.all_bound(),
            "error": self.error,
        })
    }
}

/// The facts of an already-resolved `material` (the part of [`read`] that
/// needs no map reader): `name` names a tag, `None` when the map holds none.
pub fn facts(
    material: &Material,
    implementation: usize,
    name: &dyn Fn(map::TagId) -> Option<String>,
) -> ShaderFacts {
    let label = |t: map::TagId| name(t).unwrap_or_else(|| format!("{:#010x}", t.0));
    let lit = material
        .layers
        .iter()
        .find(|l| l.layer == LIT_LAYER && l.lod == 0)
        .or_else(|| material.layers.iter().find(|l| l.layer == LIT_LAYER));
    let mut out = ShaderFacts {
        shader: label(material.shader),
        template: label(material.template),
        declared: 0,
        picked: None,
        error: None,
    };
    let Some(pass) = lit.and_then(|l| l.passes.first()) else {
        out.error = Some("the material has no layer-3 pass".to_owned());
        return out;
    };
    out.declared = pass.implementations.len();
    // A pass declaring one implementation draws it whatever the record
    // picks (`layer_pass::passes_of`).
    let imp = if pass.implementations.len() == 1 {
        pass.implementations.first()
    } else {
        pass.implementations
            .iter()
            .find(|i| i.index == implementation)
    };
    match imp {
        Some(imp) => out.picked = Some(impl_facts(imp, name)),
        None => {
            out.error = Some(format!(
                "the layer-3 pass has no implementation {implementation} ({} declared)",
                pass.implementations.len()
            ))
        }
    }
    out
}

fn impl_facts(
    imp: &ResolvedImplementation,
    name: &dyn Fn(map::TagId) -> Option<String>,
) -> ImplFacts {
    let stages = imp
        .textures
        .iter()
        .enumerate()
        .filter_map(|(stage, t)| Some((stage, t.as_ref()?)))
        .map(|(stage, t)| {
            let (source, bitmap, bound) = match t.source {
                TextureSource::Bitmap { bitmap, .. } => {
                    let n = name(bitmap);
                    (
                        "bitmap".to_owned(),
                        Some(n.clone().unwrap_or_else(|| format!("{:#010x}", bitmap.0))),
                        n.is_some(),
                    )
                }
                TextureSource::Default => ("default".to_owned(), None, true),
                TextureSource::Lightmap => ("lightmap".to_owned(), None, true),
                TextureSource::Engine(n) => (format!("engine:{n}"), None, true),
                TextureSource::UnsetSlot(_) => ("unset".to_owned(), None, false),
                TextureSource::None => ("none".to_owned(), None, true),
            };
            StageFacts {
                stage,
                source,
                bitmap,
                bound,
            }
        })
        .collect();
    let target = |t: &VectorTarget| match *t {
        VectorTarget::Vertex {
            bank,
            reg,
            components,
        } => format!("vertex bank {bank} reg {reg} lanes {components:#x}"),
        VectorTarget::Pixel {
            c1,
            slot,
            mask,
            half,
            ..
        } => {
            format!(
                "pixel c{} slot {slot} mask {mask:#010x}{}",
                u8::from(c1),
                if half { " half" } else { "" }
            )
        }
    };
    let inputs = imp
        .vector_bindings
        .iter()
        .map(|b| format!("vector {} -> {}", b.source, target(&b.target)))
        .chain(
            imp.scalar_bindings
                .iter()
                .map(|b| format!("scalar {} -> {}", b.source, target(&b.target))),
        )
        .collect();
    ImplFacts {
        index: imp.index,
        vertex_shader: imp.vertex_shader.and_then(name),
        stages,
        inputs,
    }
}

/// The shader at `shader` (a datum) of the loaded map `map`, resolved with
/// the load's default inputs.
pub fn resolve(map: &str, shader: u32, implementation: usize) -> Result<ShaderFacts, String> {
    let (mut map, _files) = crate::native_map::open(map).map_err(|e| e.to_string())?;
    let meta = tags::object::Metadata::read(&mut map)
        .map_err(|e| format!("the shader tags do not read ({e})"))?;
    let mut lib = ShaderLibrary::with_metadata(&map, meta.shader_view());
    let id = crate::native_map::tag_of(&map, shader)
        .ok_or_else(|| format!("shader {shader:#010x} is not a tag of the map"))?;
    let material = lib
        .material(id, None)
        .map_err(|e| format!("the material does not resolve: {e}"))?;
    let name = |t: map::TagId| map.tag(t).ok().and_then(|t| t.name.clone());
    Ok(facts(&material, implementation, &name))
}
