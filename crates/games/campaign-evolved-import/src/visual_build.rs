//! Stage source visual assets in the central tag repository's canonical form.
//!
//! This builder never publishes or activates content. The importer resolves
//! source variants, components, rigs and material parameters first, stages
//! every dependency here, then publishes the resulting [`Built`] records as
//! one conversion. A source identity is converted once per declared context;
//! conflicting contexts fail instead of silently choosing a body or skin.

use std::collections::{BTreeMap, HashMap};

use campaign_evolved_convert::{animation, markers, texture, visual};
use campaign_evolved_map::{
    reference_skeleton::Bone,
    skeletal_mesh::{Section, Streams},
    texture::CookedTexture,
};
use campaign_evolved_tags::{Tag, TagRef};
use h1_convert::shad::{Bm, Bound, Extras, Layout, Library, Role, StoreTemplates};
use h1_objects::rebuild;
use h1_store::{Built, Refs};
use map::{
    FourCC, TagId,
    converted::{Converted, SELF_ID},
};
use tags::repo::TagKey;

use crate::assets::Assets;

/// A canonical key for one explicit UE package identity. No map name enters
/// the key. Tag references and package paths must not contain parent segments.
pub fn source_key(group: FourCC, source: &str) -> Result<TagKey, String> {
    let path = source.replace('\\', "/").to_ascii_lowercase();
    let path = path
        .strip_prefix("/game/")
        .or_else(|| path.strip_prefix("meteorite/content/"))
        .unwrap_or(&path);
    let path = path.strip_suffix(".uasset").unwrap_or(path);
    if path.is_empty()
        || path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(format!("invalid visual source identity {source:?}"));
    }
    Ok(TagKey::new(
        group,
        format!("{}ue\\{}", crate::game().prefix(), path.replace('/', "\\")),
    ))
}

/// One source texture explicitly bound to a meaning-named canonical role.
/// The caller resolves the source material parameter; this builder never
/// chooses a texture by its file name or its array index.
#[derive(Clone, Debug)]
pub struct TextureMap {
    pub role: Role,
    pub bitmap: TagKey,
    pub scale: [f32; 2],
    pub lod_offset: f32,
}

/// Declared physical links and global material identities for a visual model.
/// A missing link stays absent. No collision, physics or material is borrowed
/// merely because another game's model happened to have one.
#[derive(Clone, Debug, Default)]
pub struct ModelLinks {
    pub animation: Option<TagKey>,
    pub collision: Option<TagKey>,
    pub physics: Option<TagKey>,
    pub materials: Vec<rebuild::ModelMaterial>,
    /// Declared host vitality magnitudes/times for a source player model.
    /// Indexed hit sections, damage responses and donor rig links are excluded.
    pub health: Option<ModelHealth>,
}

/// Explicit scalar-only host health profile. The source visual model keeps
/// its own rig; vitality simulation is a declared borrowed host capability.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelHealth {
    /// Source of these host meanings, e.g. the canonical donor model key.
    pub origin: String,
    pub maximum_vitality: f32,
    pub minimum_stun_damage: f32,
    pub stun_time: f32,
    pub recharge_time: f32,
    pub recharge_fraction: f32,
    pub maximum_shield_vitality: f32,
    pub shield_minimum_stun_damage: f32,
    pub shield_stun_time: f32,
    pub shield_recharge_time: f32,
    pub shield_damaged_threshold: f32,
    /// Host cached rates, retained as scalar meanings rather than guessed
    /// from source recharge curves or an unrelated game version's formula.
    pub shield_recharge_velocity: f32,
    pub health_recharge_velocity: f32,
}

impl ModelHealth {
    /// Read only the whitelisted scalar meanings from a canonical host model.
    /// A missing/singular-invalid damage profile is an error, not zero health.
    pub fn from_host_model(
        origin: impl Into<String>,
        model: &map::build::Block,
    ) -> Result<Self, String> {
        use tags::defs::{self, Defs, Val};
        let definition = Defs::builtin()
            .group(FourCC(*b"hlmt"))
            .ok_or("canonical model definition missing")?;
        let record = defs::from_built(definition, model).map_err(|e| e.to_string())?;
        let Some(Val::Block(rows)) = record.at("new_damage_info") else {
            return Err("host model has no canonical damage profile".into());
        };
        if rows.len() != 1 {
            return Err("host model must declare exactly one damage profile".into());
        }
        let scalar = |name| match rows[0].at(name) {
            Some(Val::Float(value)) => Ok(*value),
            _ => Err(format!("host model vitality scalar {name} is missing")),
        };
        let result = Self {
            origin: origin.into(),
            maximum_vitality: scalar("maximum_vitality")?,
            minimum_stun_damage: scalar("minimum_stun_damage")?,
            stun_time: scalar("stun_time")?,
            recharge_time: scalar("recharge_time")?,
            recharge_fraction: scalar("recharge_fraction")?,
            maximum_shield_vitality: scalar("maximum_shield_vitality")?,
            shield_minimum_stun_damage: scalar("shield_minimum_stun_damage")?,
            shield_stun_time: scalar("shield_stun_time")?,
            shield_recharge_time: scalar("shield_recharge_time")?,
            shield_damaged_threshold: scalar("shield_damaged_threshold")?,
            shield_recharge_velocity: scalar("shield_recharge_velocity")?,
            health_recharge_velocity: scalar("health_recharge_velocity")?,
        };
        result.validate()?;
        Ok(result)
    }

    fn scalars(&self) -> [(&'static str, f32); 12] {
        [
            ("maximum_vitality", self.maximum_vitality),
            ("minimum_stun_damage", self.minimum_stun_damage),
            ("stun_time", self.stun_time),
            ("recharge_time", self.recharge_time),
            ("recharge_fraction", self.recharge_fraction),
            ("maximum_shield_vitality", self.maximum_shield_vitality),
            (
                "shield_minimum_stun_damage",
                self.shield_minimum_stun_damage,
            ),
            ("shield_stun_time", self.shield_stun_time),
            ("shield_recharge_time", self.shield_recharge_time),
            ("shield_damaged_threshold", self.shield_damaged_threshold),
            ("shield_recharge_velocity", self.shield_recharge_velocity),
            ("health_recharge_velocity", self.health_recharge_velocity),
        ]
    }

    fn validate(&self) -> Result<(), String> {
        if self.origin.is_empty() || self.origin.contains('\0') {
            return Err("host vitality profile requires a declared origin".into());
        }
        for (name, value) in self.scalars() {
            if !value.is_finite() || value < 0. {
                return Err(format!(
                    "host vitality scalar {name} must be finite and nonnegative"
                ));
            }
        }
        if self.maximum_vitality <= 0. {
            return Err("host maximum_vitality must be positive so the player spawns alive".into());
        }
        if self.recharge_fraction > 1. {
            return Err("host recharge_fraction is outside [0,1]".into());
        }
        Ok(())
    }
}

/// Source model and render-model keys plus the writer's explicit derivations.
#[derive(Clone, Debug)]
pub struct ModelOutput {
    pub render: TagKey,
    pub model: TagKey,
    pub report: visual::Report,
    /// Source attachment/muzzle marker installation and semantic gaps.
    /// None means this call did not request source markers.
    pub marker_report: Option<markers::Report>,
    /// Culling bounds derived from actual canonical source vertices.
    pub bounds: Bounds,
    /// Exact canonical node order after any lossless FP compaction.
    pub node_names: Vec<String>,
}

/// AABB and enclosing sphere in canonical model/world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// Minimum canonical vertex coordinate on each axis.
    pub min: [f32; 3],
    /// Maximum canonical vertex coordinate on each axis.
    pub max: [f32; 3],
    /// AABB centre, used as the canonical object bounding offset.
    pub center: [f32; 3],
    /// Greatest actual vertex distance from centre, not a donor radius.
    pub radius: f32,
}

/// A caller-selected source marker set and explicit host compatibility policy.
/// Region/permutation selection comes from source identities before staging;
/// this builder neither chooses a cosmetic variant nor drops other markers.
#[derive(Clone, Copy, Debug)]
pub struct MarkerInput<'a> {
    pub source: &'a markers::SourceMarkers,
    pub options: &'a markers::Options,
}

/// Source graph key, actual node identities and explicit unsupported features.
#[derive(Clone, Debug)]
pub struct GraphOutput {
    pub graph: TagKey,
    pub nodes: Vec<String>,
    pub gaps: Vec<String>,
}

/// A host/owed material recipe using source bitmap references.
#[derive(Clone, Debug)]
pub struct ShaderOutput {
    pub shader: TagKey,
    pub gaps: Vec<String>,
}

struct Memo {
    context: Vec<u8>,
    index: usize,
}

/// Staged visual dependencies and their shared key-to-datum relocations.
#[derive(Default)]
pub struct Builder {
    refs: Refs,
    staged: Vec<Built>,
    memo: BTreeMap<TagKey, Memo>,
    models: BTreeMap<TagKey, ModelOutput>,
    graphs: BTreeMap<TagKey, GraphOutput>,
    shaders: BTreeMap<TagKey, ShaderOutput>,
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bind an explicitly resolved dependency, including host shader templates.
    pub fn reference(&mut self, key: &TagKey) -> TagId {
        self.refs.id(key)
    }

    /// Number of unique canonical records staged, independent of reference use.
    pub fn len(&self) -> usize {
        self.staged.len()
    }
    pub fn is_empty(&self) -> bool {
        self.staged.is_empty()
    }

    fn existing(&self, key: &TagKey, context: &[u8]) -> Result<bool, String> {
        let Some(memo) = self.memo.get(key) else {
            return Ok(false);
        };
        if memo.context != context {
            return Err(format!("conflicting visual conversion context for {key}"));
        }
        Ok(true)
    }

    /// Stage a canonical writer's output. SELF_ID and every raw relocation
    /// are resolved through the ordinary shared tag writer, not a local map.
    pub fn stage(
        &mut self,
        key: TagKey,
        context: &[u8],
        converted: Converted,
    ) -> Result<TagKey, String> {
        if !crate::game().owns(&key) {
            return Err(format!(
                "visual output must use the source namespace: {key}"
            ));
        }
        if converted.group != key.group {
            return Err(format!("visual output group differs from {key}"));
        }
        let built = Built::new_in(
            crate::game(),
            key.clone(),
            &converted.root,
            &converted.raw,
            Some(SELF_ID),
            &self.refs,
            None,
        )
        .map_err(|e| format!("stage {key}: {e}"))?;
        if self.existing(&key, context)? {
            let before = &self.staged[self.memo[&key].index];
            if before.tag != built.tag || before.raws != built.raws {
                return Err(format!(
                    "conflicting visual output for {key} under the same context"
                ));
            }
            return Ok(key);
        }
        self.memo.insert(
            key.clone(),
            Memo {
                context: context.to_vec(),
                index: self.staged.len(),
            },
        );
        self.staged.push(built);
        Ok(key)
    }

    /// Convert one already decoded source texture layer. Source package bytes
    /// and bulk are cached by [`Assets`] when using [`Self::bitmap_from_assets`].
    pub fn bitmap(
        &mut self,
        source: &str,
        context: &[u8],
        texture: &CookedTexture,
        bulk: &[u8],
        first_mip: u32,
        layer: usize,
    ) -> Result<TagKey, String> {
        let key = source_key(FourCC(*b"bitm"), source)?;
        let request = scoped(context, format!("bitmap:{first_mip}:{layer}").as_bytes());
        if self.existing(&key, &request)? {
            return Ok(key);
        }
        let converted = texture::bitmap(texture, bulk, first_mip, layer)?;
        self.stage(key, &request, converted)
    }

    /// Derived source uniform, never a donor bitmap or an absent-input fallback.
    pub fn uniform_bitmap(
        &mut self,
        source: &str,
        context: &[u8],
        rgba: [f32; 4],
    ) -> Result<TagKey, String> {
        let key = source_key(FourCC(*b"bitm"), source)?;
        let request = scoped(context, format!("uniform-source:{rgba:?}").as_bytes());
        if self.existing(&key, &request)? {
            return Ok(key);
        }
        self.stage(key, &request, texture::uniform_color(rgba)?)
    }

    /// Read and convert the selected source export and its actual bulk once.
    /// No source files are extracted and no bitmap role is inferred here.
    pub fn bitmap_from_assets(
        &mut self,
        assets: &mut Assets,
        source: &str,
        context: &[u8],
        export: usize,
        first_mip: u32,
        layer: usize,
    ) -> Result<TagKey, String> {
        let key = source_key(FourCC(*b"bitm"), source)?;
        let context = scoped(context, format!("export:{export}").as_bytes());
        let request = scoped(&context, format!("bitmap:{first_mip}:{layer}").as_bytes());
        if self.existing(&key, &request)? {
            return Ok(key);
        }
        let package = assets.package(source)?;
        let texture =
            CookedTexture::read(&package.zen, &package.bytes, export).map_err(|e| e.to_string())?;
        texture::validate(&texture, first_mip, layer)?;
        let stem = package
            .name
            .strip_suffix(".uasset")
            .ok_or("source texture is not a cooked asset")?;
        let bulk = assets.bytes(&format!("{stem}.ubulk"))?;
        self.bitmap(source, &context, &texture, &bulk, first_mip, layer)
    }

    /// Stage actual source clips and action routes against the caller's
    /// verified source rig. Event data must be the graph's resolved dependency.
    pub fn graph(
        &mut self,
        source: &str,
        context: &[u8],
        graph: &Tag,
        rig: &[String],
        events: Option<&Tag>,
    ) -> Result<GraphOutput, String> {
        let key = source_key(FourCC(*b"jmad"), source)?;
        let request = scoped(
            context,
            &serde_json::to_vec(rig).map_err(|e| e.to_string())?,
        );
        if self.existing(&key, &request)? {
            return self
                .graphs
                .get(&key)
                .cloned()
                .ok_or("visual graph cache record has another kind".into());
        }
        let converted = animation::write_with_events(graph, &key.path, rig, events)?;
        let output = GraphOutput {
            graph: key.clone(),
            nodes: converted.nodes,
            gaps: converted.gaps,
        };
        self.stage(
            key.clone(),
            &request,
            Converted {
                group: FourCC(*b"jmad"),
                root: converted.root,
                raw: converted.raw,
            },
        )?;
        self.graphs.insert(key, output.clone());
        Ok(output)
    }

    /// Resolve a source graph and its declared event list through the shared
    /// source cache, then stage them without a per-map extraction directory.
    pub fn graph_from_assets(
        &mut self,
        assets: &mut Assets,
        source: &TagRef,
        context: &[u8],
        rig: &[String],
    ) -> Result<GraphOutput, String> {
        let graph = assets.tag(source)?;
        let events = graph
            .root
            .structure("definitions")
            .and_then(|d| d.reference("imported events"))
            .filter(|r| !r.path.is_empty())
            .map(|r| assets.tag(r))
            .transpose()?;
        self.graph(
            &format!("Tags/{}-model_animation_graph", source.path),
            context,
            &graph,
            rig,
            events.as_deref(),
        )
    }

    /// Translate explicit source parameter bindings into a selected canonical
    /// host shader recipe. This is host/owed shading, not a UE material compiler.
    /// Neutral host defaults are named in gaps; the base map must be source art.
    pub fn shader(
        &mut self,
        source: &str,
        context: &[u8],
        recipe: &'static Layout,
        maps: &[TextureMap],
        extras: &Extras,
        templates: &StoreTemplates,
    ) -> Result<ShaderOutput, String> {
        let key = source_key(FourCC(*b"shad"), source)?;
        let mut signature = format!("shader:{recipe:?}:{extras:?}:{maps:?}").into_bytes();
        for fixed in h1_convert::shad::Fixed::ALL {
            signature.extend_from_slice(
                &templates
                    .fixed_lod
                    .get(&fixed)
                    .copied()
                    .unwrap_or(0.)
                    .to_bits()
                    .to_le_bytes(),
            );
        }
        signature.extend_from_slice(context);
        if self.existing(&key, &signature)? {
            return self
                .shaders
                .get(&key)
                .cloned()
                .ok_or("visual shader cache record has another kind".into());
        }
        let mut bindings = HashMap::new();
        for map in maps {
            if !recipe
                .bitmaps
                .iter()
                .any(|b| matches!(b,Bm::Role(role,_) if *role == map.role))
            {
                return Err(format!(
                    "canonical recipe does not consume source role {:?}",
                    map.role
                ));
            }
            if map.bitmap.group != FourCC(*b"bitm") || !crate::game().owns(&map.bitmap) {
                return Err(format!(
                    "source shader {:?} requires source bitmap references, got {}",
                    map.role, map.bitmap
                ));
            }
            if map.scale.iter().any(|v| !v.is_finite()) || !map.lod_offset.is_finite() {
                return Err("source shader has a non-finite UV or LOD transform".into());
            }
            if bindings
                .insert(
                    map.role,
                    Bound {
                        id: self.refs.id(&map.bitmap),
                        scale: map.scale,
                        lod_offset: map.lod_offset,
                    },
                )
                .is_some()
            {
                return Err(format!(
                    "source shader repeats canonical role {:?}",
                    map.role
                ));
            }
        }
        if !bindings.contains_key(&Role::Base) {
            return Err("source shader requires an explicitly resolved source base map".into());
        }
        let library = Library::for_store(&mut self.refs, templates);
        let root = library
            .build_with(recipe, &bindings, extras)
            .map_err(|e| e.to_string())?;
        let mut gaps = vec![format!(
            "host/owed material recipe {}; source UE shader expressions are not compiled",
            recipe.stem
        )];
        for input in recipe.bitmaps {
            if let Bm::Role(role, default) = input {
                if !bindings.contains_key(role) {
                    gaps.push(format!(
                        "host neutral default for {role:?}: {}",
                        default.path()
                    ));
                }
            }
        }
        let output = ShaderOutput {
            shader: key.clone(),
            gaps,
        };
        self.stage(
            key.clone(),
            &signature,
            Converted {
                group: FourCC(*b"shad"),
                root,
                raw: Vec::new(),
            },
        )?;
        self.shaders.insert(key, output.clone());
        Ok(output)
    }

    /// Stage actual source triangles/skins and an `hlmt` referencing the source
    /// render and graph keys. Source selection is already resolved by the caller.
    pub fn model(
        &mut self,
        source: &str,
        context: &[u8],
        streams: &Streams,
        sections: &[Section],
        bones: &[Bone],
        shaders: &[TagKey],
        options: visual::Options,
        links: &ModelLinks,
    ) -> Result<ModelOutput, String> {
        self.model_with_markers(
            source, context, streams, sections, bones, shaders, options, links, None,
        )
    }

    /// As [`Self::model`], installing caller-selected source marker groups in
    /// the exact source Blam rig. Filtered markers bind only to the assembled
    /// canonical region/permutation zero; every missing source binding fails.
    /// Non-unit scale or source direction requires an explicit marker policy.
    pub fn model_with_markers(
        &mut self,
        source: &str,
        context: &[u8],
        streams: &Streams,
        sections: &[Section],
        bones: &[Bone],
        shaders: &[TagKey],
        options: visual::Options,
        links: &ModelLinks,
        marker_input: Option<MarkerInput<'_>>,
    ) -> Result<ModelOutput, String> {
        let model_key = source_key(FourCC(*b"hlmt"), source)?;
        let render_key = source_key(FourCC(*b"mode"), source)?;
        let request = scoped(
            context,
            format!("model:{options:?}:{shaders:?}:{links:?}:markers:{marker_input:?}").as_bytes(),
        );
        if self.existing(&model_key, &request)? {
            return self
                .models
                .get(&model_key)
                .cloned()
                .ok_or("visual model cache record has another kind".into());
        }
        if let Some(input) = marker_input {
            let mut selected = BTreeMap::new();
            for binding in &input.options.regions {
                if binding.target != (0, 0) {
                    return Err("source marker filters must bind to assembled canonical region/permutation (0,0)".into());
                }
                if let Some(previous) = selected.insert(binding.source.0, binding.source.1) {
                    if previous != binding.source.1 {
                        return Err(format!(
                            "source marker region {} selects multiple cosmetic permutations",
                            binding.source.0
                        ));
                    }
                }
            }
        }
        let mut shader_ids = Vec::new();
        for shader in shaders {
            if shader.group != FourCC(*b"shad") || !crate::game().owns(shader) {
                return Err(format!(
                    "source model requires source material keys: {shader}"
                ));
            }
            shader_ids.push(self.refs.id(shader));
        }
        let mut visual = visual::convert(
            &render_key.path,
            streams,
            sections,
            bones,
            &shader_ids,
            options,
        )?;
        let node_names = visual
            .model
            .nodes
            .iter()
            .map(|node| node.name.clone())
            .collect::<Vec<_>>();
        let marker_report = marker_input
            .map(|input| {
                markers::install(
                    &mut visual.mode.root,
                    input.source,
                    &node_names,
                    input.options,
                )
            })
            .transpose()?;
        let bounds = source_bounds(
            visual
                .model
                .geometries
                .iter()
                .flat_map(|geometry| &geometry.parts)
                .flat_map(|part| part.vertices.iter().map(|vertex| vertex.position)),
        )?;
        if links
            .animation
            .as_ref()
            .is_some_and(|key| !crate::game().owns(key))
        {
            return Err("source visual model requires a source animation graph".into());
        }
        let graph = typed_link(&mut self.refs, &links.animation, FourCC(*b"jmad"))?;
        let collision = typed_link(&mut self.refs, &links.collision, FourCC(*b"coll"))?;
        let physics = typed_link(&mut self.refs, &links.physics, FourCC(*b"phmo"))?;
        let mut model = rebuild::model(&rebuild::Model {
            render: self.refs.id(&render_key),
            collision,
            animation: graph,
            physics,
            nodes: visual.hlmt_nodes,
            regions: visual
                .model
                .regions
                .iter()
                .map(|r| rebuild::Region {
                    name: r.name.clone(),
                    collision: -1,
                    physics: -1,
                    permutations: r
                        .permutations
                        .iter()
                        .map(|p| rebuild::Permutation {
                            name: p.name.clone(),
                            collision: -1,
                            physics: -1,
                            not_random: false,
                        })
                        .collect(),
                })
                .collect(),
            materials: links.materials.clone(),
        })
        .map_err(|e| e.to_string())?;
        if let Some(health) = &links.health {
            install_health(&mut model, health)?;
            visual.report.gaps.push(format!("host/owed vitality profile {}: scalar body/shield/recharge meanings retained; source vitality curves and indexed hit responses are not converted",health.origin));
        }
        let output = ModelOutput {
            render: render_key.clone(),
            model: model_key.clone(),
            report: visual.report,
            marker_report,
            bounds,
            node_names: visual.model.nodes.iter().map(|n| n.name.clone()).collect(),
        };
        // Build both records before mutating staged state, so a failed hlmt
        // layout cannot leave half this source model in the staged collection.
        let mode = Built::new_in(
            crate::game(),
            render_key.clone(),
            &visual.mode.root,
            &visual.mode.raw,
            Some(SELF_ID),
            &self.refs,
            None,
        )
        .map_err(|e| e.to_string())?;
        let hlmt = Built::new_in(
            crate::game(),
            model_key.clone(),
            &model,
            &[],
            None,
            &self.refs,
            None,
        )
        .map_err(|e| e.to_string())?;
        self.stage_built_pair(mode, hlmt, &request)?;
        self.models.insert(model_key, output.clone());
        Ok(output)
    }

    fn stage_built_pair(&mut self, mode: Built, hlmt: Built, context: &[u8]) -> Result<(), String> {
        for item in [&mode, &hlmt] {
            if self.existing(&item.tag.key, context)? {
                let old = &self.staged[self.memo[&item.tag.key].index];
                if old.tag != item.tag || old.raws != item.raws {
                    return Err(format!("conflicting visual output for {}", item.tag.key));
                }
            }
        }
        for item in [mode, hlmt] {
            if self.memo.contains_key(&item.tag.key) {
                continue;
            }
            self.memo.insert(
                item.tag.key.clone(),
                Memo {
                    context: context.to_vec(),
                    index: self.staged.len(),
                },
            );
            self.staged.push(item);
        }
        Ok(())
    }

    /// Transfer all unique canonical outputs to the importer's single publish
    /// transaction. This method does not write, commit or activate anything.
    pub fn finish(self) -> Vec<Built> {
        self.staged
    }
}

fn source_bounds(vertices: impl Iterator<Item = [f32; 3]> + Clone) -> Result<Bounds, String> {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut count = 0;
    for vertex in vertices.clone() {
        if vertex.iter().any(|v| !v.is_finite()) {
            return Err("source visual bounds contain a non-finite vertex".into());
        }
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
        count += 1;
    }
    if count == 0 {
        return Err("source visual bounds require actual vertices".into());
    }
    let center = std::array::from_fn(|axis| min[axis] * 0.5 + max[axis] * 0.5);
    let radius = vertices
        .map(|vertex| {
            vertex
                .iter()
                .zip(center)
                .map(|(value, center)| (*value - center).powi(2))
                .sum::<f32>()
                .sqrt()
        })
        .fold(0., f32::max);
    if !radius.is_finite() {
        return Err("source visual radius exceeds finite canonical bounds".into());
    }
    Ok(Bounds {
        min,
        max,
        center,
        radius,
    })
}

fn install_health(model: &mut map::build::Block, health: &ModelHealth) -> Result<(), String> {
    use tags::defs::{self, Defs, Val};
    health.validate()?;
    let definition = Defs::builtin()
        .group(FourCC(*b"hlmt"))
        .and_then(|d| d.child("new_damage_info"))
        .ok_or("canonical damage profile definition missing")?;
    let mut damage = defs::default_record(definition);
    for (name, value) in health.scalars() {
        damage
            .set(name, Val::Float(value))
            .map_err(|e| e.to_string())?;
    }
    // Nothing here grants invulnerability or carries old rig/section indices.
    damage
        .set("flags", Val::Flags(0))
        .map_err(|e| e.to_string())?;
    damage
        .set("indirect_damage_section_index", Val::Int(-1))
        .map_err(|e| e.to_string())?;
    damage
        .set("shield_global_material_index", Val::Int(-1))
        .map_err(|e| e.to_string())?;
    damage
        .set("indirect_global_material_index", Val::Int(-1))
        .map_err(|e| e.to_string())?;
    let block = defs::to_built(definition, &damage, &mut |_| None).map_err(|e| e.to_string())?;
    model.share = None;
    model.fixups.retain(|fixup| fixup.offset != 0x60);
    model.block(0x60, 1, block);
    Ok(())
}

fn scoped(context: &[u8], request: &[u8]) -> Vec<u8> {
    let mut scoped = Vec::with_capacity(context.len() + request.len() + 8);
    scoped.extend_from_slice(&(context.len() as u64).to_le_bytes());
    scoped.extend_from_slice(context);
    scoped.extend_from_slice(request);
    scoped
}

fn typed_link(
    refs: &mut Refs,
    key: &Option<TagKey>,
    group: FourCC,
) -> Result<Option<TagId>, String> {
    key.as_ref()
        .map(|key| {
            if key.group != group {
                return Err(format!("model dependency {key} requires group {group}"));
            }
            Ok(refs.id(key))
        })
        .transpose()
}

#[cfg(test)]
#[path = "visual_build_tests.rs"]
mod tests;
