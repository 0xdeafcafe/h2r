//! Actual source components, rigs and material bindings assembled for staging.
//! Source identities and typed bindings select assets. Unsupported records
//! refuse the conversion; this module has no donor-visual fallback.

use std::collections::{BTreeMap, BTreeSet};

use campaign_evolved_convert::{markers, rig, rig_attachment, rig_compact, visual};
use campaign_evolved_map::{
    bindings::{self, ComponentKind, ObjectTarget, ParameterIdentity, UvSpace, Value},
    mesh_materials::{self, MaterialSlot},
    nanite::ResolvedCluster,
    reference_skeleton::{self, Bone},
    skeletal_mesh::{self, Influence, Section, Streams},
    texture::{CookedTexture, TextureStorage},
};
use campaign_evolved_tags::{Tag, TagRef};
use h1_convert::shad::{self, Extras, Layout, Role, StoreTemplates};
use tags::repo::TagKey;

use crate::{
    assets::{Assets, Package},
    visual_build::{
        Bounds, Builder, MarkerInput, ModelHealth, ModelLinks, ModelOutput, TextureMap,
    },
    visual_source::{
        self, Animation, Component, Metadata, PlayerHands, ResolvedObject, Transform,
        VisualSourcePlan,
    },
};

const MAX_COMPONENTS: usize = 256;
const MAX_VERTICES: usize = 1_000_000;
const MAX_INDICES: usize = 6_000_000;

/// A proven material parameter interpretation supplied by the source profile.
/// Texture names, suffixes and import-list positions do not assign these roles.
#[derive(Clone, Debug)]
pub struct ParameterRule {
    pub parameter: ParameterIdentity,
    pub role: Role,
    pub uv_channel: usize,
    pub uv_space: UvSpace,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
    pub first_mip: u32,
    pub layer: usize,
    /// False permits a named host-neutral role when the exact source format
    /// has no canonical writer. A missing source base picture always refuses.
    pub required: bool,
}

/// Explicit host/owed recipe and source parameter meanings.
#[derive(Clone, Debug)]
pub struct MaterialProfile {
    /// Optional target upload budget; select an original source mip, never
    /// resample pixels or change the source UDIM grid.
    pub max_texture_edge: Option<u32>,
    pub recipe: &'static Layout,
    pub parameters: Vec<ParameterRule>,
    pub extras: Extras,
    pub templates: StoreTemplates,
}

/// Source LOD selection is an explicit importer input, never a material-index
/// or vertex-count heuristic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkeletalLod {
    /// Refuse discovery of more than one complete source stream record.
    #[default]
    RequireUnique,
    /// Select the first completely framed stream in source serialization
    /// order, and report that the outer stripped LOD table is not interpreted.
    FirstSerialized,
}

/// Policies are shared by all source objects in this import profile.
#[derive(Clone, Debug)]
pub struct Options {
    /// Reconstruct only explicitly declared source uniform emissive inputs.
    pub uniform_emissive: bool,
    /// Explicit host approximation: source weapon mechanics are held in
    /// their authored rest pose and attached to the source FP animation rig.
    /// World models always retain their own strict source skinning.
    pub fp_weapon_rest_attachment: bool,
    pub fp_weapon_socket: Option<String>,
    pub fp_player_gun_marker: Option<String>,
    /// Actual selected hands/armor dependency closure shared by FP graphs.
    pub fp_required_nodes: Vec<String>,
    /// Omit only sections whose typed source blend mode proves a translucent
    /// effect. Opaque, masked and unknown material failures still refuse.
    pub omit_unsupported_translucency: bool,
    pub visual: visual::Options,
    pub rig_tolerance: rig::Tolerances,
    pub skeletal_lod: SkeletalLod,
    pub material: MaterialProfile,
    pub marker_direction: markers::UnsupportedPolicy,
    pub marker_scale: markers::UnsupportedPolicy,
    pub player_health: Option<ModelHealth>,
    /// Source representation indices required by the active player profile.
    pub required_first_person: BTreeSet<usize>,
}

impl Options {
    /// Strict conversion until the source profile explicitly opts into a
    /// representational approximation or host capability.
    pub fn strict(material: MaterialProfile) -> Self {
        Self {
            uniform_emissive: false,
            fp_weapon_rest_attachment: false,
            fp_weapon_socket: None,
            fp_player_gun_marker: None,
            fp_required_nodes: Vec::new(),
            omit_unsupported_translucency: false,
            visual: visual::Options::default(),
            rig_tolerance: rig::Tolerances::default(),
            skeletal_lod: SkeletalLod::RequireUnique,
            material,
            marker_direction: markers::UnsupportedPolicy::Refuse,
            marker_scale: markers::UnsupportedPolicy::Refuse,
            player_health: None,
            required_first_person: BTreeSet::new(),
        }
    }
}

/// Resource loader must return only the source resource's selected LOD leaves,
/// after resolving all cross-page vertices. It cannot fabricate triangles.
/// This seam keeps resource decoding separate from actor/material assembly.
pub trait StaticReader {
    fn geometry(
        &mut self,
        package: &Package,
        export: usize,
        bulk: &[u8],
        bone: u16,
    ) -> Result<(Streams, Vec<Section>), String> {
        static_streams(&self.clusters(package, export, bulk)?, bone)
    }
    /// Ask the validated source resource whether a separate stream is needed.
    /// Readers without an inline-storage contract conservatively require it.
    fn requires_external_bulk(
        &mut self,
        _package: &Package,
        _export: usize,
    ) -> Result<bool, String> {
        Ok(true)
    }
    fn clusters(
        &mut self,
        package: &Package,
        export: usize,
        bulk: &[u8],
    ) -> Result<Vec<ResolvedCluster>, String>;
}

/// Production static source reader: checked Nanite resources, resolved source
/// page dependencies and full-detail leaf clusters only.
#[derive(Default)]
pub struct NaniteReader;

impl StaticReader for NaniteReader {
    fn requires_external_bulk(&mut self, package: &Package, export: usize) -> Result<bool, String> {
        let resource = campaign_evolved_map::nanite_resource::CookedNanite::read(
            &package.zen,
            &package.bytes,
            export,
        );
        match resource {
            Ok(resource) => Ok(resource.requires_external_bulk()),
            Err(nanite) => {
                campaign_evolved_map::static_mesh::read(&package.zen, &package.bytes, export)
                    .map(|_| false)
                    .map_err(|native| {
                        format!(
                            "source StaticMesh {}: Nanite: {nanite}; native LOD: {native}",
                            package.name
                        )
                    })
            }
        }
    }
    fn geometry(
        &mut self,
        package: &Package,
        export: usize,
        bulk: &[u8],
        bone: u16,
    ) -> Result<(Streams, Vec<Section>), String> {
        match campaign_evolved_map::nanite_resource::CookedNanite::read(
            &package.zen,
            &package.bytes,
            export,
        ) {
            Ok(resource) => {
                let decoded = resource
                    .decode(bulk)
                    .map_err(|error| format!("source StaticMesh {}: {error}", package.name))?;
                static_streams(
                    &decoded
                        .clusters
                        .into_iter()
                        .map(|cluster| cluster.geometry)
                        .collect::<Vec<_>>(),
                    bone,
                )
            }
            Err(nanite) => {
                let native =
                    campaign_evolved_map::static_mesh::read(&package.zen, &package.bytes, export)
                        .map_err(|native| {
                        format!(
                            "source StaticMesh {}: Nanite: {nanite}; native LOD: {native}",
                            package.name
                        )
                    })?;
                native_static_streams(native, bone)
            }
        }
    }
    fn clusters(
        &mut self,
        package: &Package,
        export: usize,
        bulk: &[u8],
    ) -> Result<Vec<ResolvedCluster>, String> {
        let resource = campaign_evolved_map::nanite_resource::CookedNanite::read(
            &package.zen,
            &package.bytes,
            export,
        )
        .map_err(|error| format!("source StaticMesh {}: {error}", package.name))?;
        let decoded = resource
            .decode(bulk)
            .map_err(|error| format!("source StaticMesh {}: {error}", package.name))?;
        Ok(decoded
            .clusters
            .into_iter()
            .map(|cluster| cluster.geometry)
            .collect())
    }
}

/// Source component evidence retained with the canonical assembly.
#[derive(Clone, Debug)]
pub struct ComponentReport {
    pub omitted_materials: usize,
    pub omitted_sections: usize,
    pub omitted_triangles: usize,
    pub package: String,
    pub export: usize,
    pub kind: ComponentKind,
    pub triangles: usize,
    pub vertices: usize,
    pub source_slots: Vec<String>,
    pub gaps: Vec<String>,
}

/// One first-person source actor, with every selected component assembled.
#[derive(Clone, Debug)]
pub struct FirstPersonOutput {
    pub source_index: usize,
    pub model: ModelOutput,
    pub graph: Option<TagKey>,
    pub components: Vec<ComponentReport>,
    pub gaps: Vec<String>,
}

/// Staged source keys; publishing and canonical object relocation belong to
/// the coordinating importer. No package or game choice is activated here.
#[derive(Clone, Debug)]
pub struct AssembleResult {
    pub model: TagKey,
    pub render: TagKey,
    pub source_graph: Option<TagKey>,
    /// Filled only by separately assembling a verified PlayerHands plan.
    pub source_hands: Option<TagKey>,
    pub bounds: Bounds,
    pub world: ModelOutput,
    pub reports: Vec<ComponentReport>,
    pub first_person: Vec<FirstPersonOutput>,
    pub gaps: Vec<String>,
}

#[derive(Clone)]
struct MaterialUse {
    shader: TagKey,
    uv_channel: usize,
    space: UvSpace,
    blocks: [u32; 2],
    scale: [f32; 2],
    offset: [f32; 2],
    gaps: Vec<String>,
}

#[derive(Clone)]
struct Parameter {
    identity: ParameterIdentity,
    owner: ResolvedObject,
    target: Option<ObjectTarget>,
}

fn identity(value: &ParameterIdentity) -> (String, u8, i32) {
    (
        value.name.to_ascii_lowercase(),
        value.association,
        value.index,
    )
}
fn short_class(path: &str) -> Result<&str, String> {
    path.rsplit_once('.')
        .map(|(_, name)| name)
        .ok_or_else(|| format!("unqualified source class {path}"))
}
fn class_of(package: &Package, export: usize, metadata: &Metadata) -> Result<String, String> {
    let entry = package
        .zen
        .exports
        .get(export)
        .ok_or("source export index out of range")?;
    Ok(short_class(&metadata.scripts.class_path(entry.class)?)?.to_owned())
}

fn material_parameters(
    assets: &mut Assets,
    metadata: &Metadata,
    current: &Package,
    target: &ObjectTarget,
) -> Result<(ResolvedObject, Vec<Parameter>, Vec<String>), String> {
    let (mut package, root) = visual_source::resolve_object(assets, current, target)?;
    let mut object = root.clone();
    let mut seen = BTreeSet::new();
    let mut values = BTreeMap::new();
    let mut gaps = Vec::new();
    for _ in 0..64 {
        if !seen.insert((package.name.clone(), object.export)) {
            return Err("source material inheritance cycle".into());
        }
        let class = class_of(&package, object.export, metadata)?;
        if class == "Material" {
            gaps.push(format!("source root material {}: expressions/default texture graph are not compiled by the host recipe",package.name));
            return Ok((root, values.into_values().collect(), gaps));
        }
        if !matches!(
            class.as_str(),
            "MaterialInstanceConstant" | "MaterialInstance"
        ) {
            return Err(format!(
                "unsupported source material class {class} at {}",
                package.name
            ));
        }
        let decoded = bindings::decode(
            &package.zen,
            &package.bytes,
            object.export,
            &class,
            &metadata.schemas,
        )
        .map_err(|e| format!("source material {}: {e}", package.name))?;
        for binding in bindings::material_textures(&decoded.fields)? {
            values
                .entry(identity(&binding.parameter))
                .or_insert(Parameter {
                    identity: binding.parameter,
                    owner: object.clone(),
                    target: binding.texture,
                });
        }
        let parent = match decoded.fields.get("Parent") {
            Some(Value::Object(Some(parent))) => parent,
            Some(Value::Object(None)) | None => {
                gaps.push(format!("source material {} has no declared parent; only its explicit texture overrides are available",package.name));
                return Ok((root, values.into_values().collect(), gaps));
            }
            _ => return Err("source material Parent is not a typed object reference".into()),
        };
        let (next, resolved) = visual_source::resolve_object(assets, &package, parent)?;
        package = next;
        object = resolved;
    }
    Err("source material inheritance exceeds 64 declarations".into())
}

fn blocks(texture: &CookedTexture) -> [u32; 2] {
    match &texture.storage {
        TextureStorage::Virtual(v) => v.blocks,
        _ => [1, 1],
    }
}
fn denominator(space: UvSpace, blocks: [u32; 2]) -> [f32; 2] {
    match space {
        UvSpace::Atlas => [1., 1.],
        UvSpace::Udim => blocks.map(|v| v as f32),
    }
}

fn bind_material(
    builder: &mut Builder,
    assets: &mut Assets,
    metadata: &Metadata,
    current: &Package,
    target: &ObjectTarget,
    profile: &MaterialProfile,
    uniform_emissive: bool,
    context: &[u8],
) -> Result<MaterialUse, String> {
    let (material, parameters, mut gaps) = material_parameters(assets, metadata, current, target)?;
    if uniform_emissive
        && !parameters.iter().any(|parameter| {
            profile.parameters.iter().any(|rule| {
                rule.role == Role::Base
                    && identity(&rule.parameter) == identity(&parameter.identity)
            })
        })
    {
        if let Some(mut uniform) =
            bind_uniform_emissive(builder, assets, metadata, &material, profile, context)?
        {
            uniform.gaps.extend(gaps);
            return Ok(uniform);
        }
    }
    let mut rules = BTreeMap::new();
    for rule in &profile.parameters {
        if rule
            .scale
            .iter()
            .chain(&rule.offset)
            .any(|v| !v.is_finite())
        {
            return Err("source material profile UV transform is non-finite".into());
        }
        if rules.insert(identity(&rule.parameter), rule).is_some() {
            return Err("source material profile repeats a parameter identity".into());
        }
    }
    let mut selected = Vec::new();
    let mut seen_roles = BTreeSet::new();
    for parameter in &parameters {
        let Some(rule) = rules.get(&identity(&parameter.identity)).copied() else {
            gaps.push(format!(
                "source texture parameter {:?} ({},{}) has no declared host role",
                parameter.identity.name, parameter.identity.association, parameter.identity.index
            ));
            continue;
        };
        if !seen_roles.insert(rule.role) {
            return Err(format!(
                "source material supplies multiple parameters for {:?}",
                rule.role
            ));
        }
        let Some(target) = &parameter.target else {
            if rule.required || rule.role == Role::Base {
                return Err(format!(
                    "source material parameter {:?} is explicitly null",
                    parameter.identity.name
                ));
            }
            gaps.push(format!(
                "source optional parameter {:?} is explicitly null",
                parameter.identity.name
            ));
            continue;
        };
        let owner = assets.package(&parameter.owner.package)?;
        let (package, resolved) = visual_source::resolve_object(assets, &owner, target)?;
        if class_of(&package, resolved.export, metadata)? != "Texture2D" {
            return Err(format!(
                "source material parameter {:?} is not a Texture2D",
                parameter.identity.name
            ));
        }
        let texture = CookedTexture::read(&package.zen, &package.bytes, resolved.export)
            .map_err(|e| format!("source texture {}: {e}", package.name))?;
        let (first_mip, selected_size) = select_texture_mip(
            texture.size,
            texture.mip_count,
            rule.first_mip,
            profile.max_texture_edge,
        )?;
        if let Some(limit) = profile.max_texture_edge {
            gaps.push(format!("source texture {} selects original mip {first_mip}, size {}x{}, max edge {limit}; source UDIM block grid and UV mapping retained", package.name, selected_size[0], selected_size[1]));
        }
        let bitmap = match builder.bitmap_from_assets(
            assets,
            &package.name,
            context,
            resolved.export,
            first_mip,
            rule.layer,
        ) {
            Ok(bitmap) => bitmap,
            Err(error) if !rule.required && rule.role != Role::Base => {
                gaps.push(format!(
                    "source optional {:?} texture {} is not bound: {error}",
                    rule.role, package.name
                ));
                continue;
            }
            Err(error) => return Err(error),
        };
        selected.push((rule, bitmap, blocks(&texture), selected_size));
    }
    for rule in &profile.parameters {
        if rule.required
            && !parameters
                .iter()
                .any(|p| identity(&p.identity) == identity(&rule.parameter))
        {
            return Err(format!(
                "source material {} lacks required declared parameter {:?}",
                material.package, rule.parameter.name
            ));
        }
    }
    let (base, _, base_blocks, _) = selected
        .iter()
        .find(|(rule, _, _, _)| rule.role == Role::Base)
        .ok_or_else(|| {
            format!(
                "source material {} has no explicitly resolved base texture",
                material.package
            )
        })?;
    let base = *base;
    let base_blocks = *base_blocks;
    let base_denom = denominator(base.uv_space, base_blocks);
    let mut maps = Vec::new();
    for (rule, bitmap, source_blocks, size) in selected {
        let denom = denominator(rule.uv_space, source_blocks);
        let mut scale = [1.; 2];
        let compatible = rule.uv_channel == base.uv_channel
            && (0..2).all(|axis| {
                let from = base.scale[axis] / base_denom[axis];
                let to = rule.scale[axis] / denom[axis];
                if from == 0. {
                    if to != 0. {
                        return false;
                    }
                    scale[axis] = 1.;
                } else {
                    scale[axis] = to / from;
                }
                (rule.offset[axis] / denom[axis]
                    - scale[axis] * base.offset[axis] / base_denom[axis])
                    .abs()
                    <= 1e-6
            });
        if !compatible {
            if rule.required || rule.role == Role::Base {
                return Err(format!(
                    "source {:?} requires an independent UV stream/offset absent from the canonical recipe",
                    rule.role
                ));
            }
            gaps.push(format!(
                "source {:?} uses an independent UV stream/offset and is not bound",
                rule.role
            ));
            continue;
        }
        maps.push(TextureMap {
            role: rule.role,
            bitmap,
            scale,
            lod_offset: shad::lod_offset(
                u16::try_from(size[0])
                    .map_err(|_| "source texture side exceeds canonical LOD input")?,
                u16::try_from(size[1])
                    .map_err(|_| "source texture side exceeds canonical LOD input")?,
            ),
        });
    }
    let material_context = format!(
        "{:?}:{:?}",
        profile.parameters,
        parameters
            .iter()
            .map(|p| (&p.identity, &p.target))
            .collect::<Vec<_>>()
    );
    let mut request = context.to_vec();
    request.extend_from_slice(material_context.as_bytes());
    let shader = builder.shader(
        &material.package,
        &request,
        profile.recipe,
        &maps,
        &profile.extras,
        &profile.templates,
    )?;
    gaps.extend(shader.gaps);
    Ok(MaterialUse {
        shader: shader.shader,
        uv_channel: base.uv_channel,
        space: base.uv_space,
        blocks: base_blocks,
        scale: base.scale,
        offset: base.offset,
        gaps,
    })
}

fn slots_with_overrides(
    slots: &[MaterialSlot],
    component: &Component,
) -> Result<Vec<(MaterialSlot, Option<ObjectTarget>, bool)>, String> {
    let mut names = BTreeMap::new();
    for (index, slot) in slots.iter().enumerate() {
        if names
            .insert(slot.name.to_ascii_lowercase(), index)
            .is_some()
        {
            return Err("source mesh material slot names are ambiguous".into());
        }
    }
    let mut overrides = BTreeMap::new();
    for binding in &component.binding.materials {
        let name = binding.slot.to_ascii_lowercase();
        if !names.contains_key(&name) {
            return Err(format!(
                "source override names absent material slot {:?}",
                binding.slot
            ));
        }
        if overrides.insert(name, binding.material.clone()).is_some() {
            return Err("source component repeats a material override".into());
        }
    }
    Ok(slots
        .iter()
        .map(|slot| {
            let overridden = overrides.get(&slot.name.to_ascii_lowercase());
            (
                slot.clone(),
                overridden.cloned().unwrap_or_else(|| slot.material.clone()),
                overridden.is_some(),
            )
        })
        .collect())
}

fn export_offset(package: &Package, export: usize) -> Result<usize, String> {
    let entry = package
        .zen
        .exports
        .get(export)
        .ok_or("source mesh export absent")?;
    usize::try_from(
        u64::from(package.zen.header_size)
            .checked_add(entry.serial_offset)
            .ok_or("source export offset overflow")?,
    )
    .map_err(|_| "source export offset exceeds address space".into())
}

fn select_lod(
    frames: Vec<skeletal_mesh::Located>,
    policy: SkeletalLod,
    gaps: &mut Vec<String>,
) -> Result<skeletal_mesh::Located, String> {
    if frames.is_empty() {
        return Err("source skeletal export has no completely validated stream".into());
    }
    if frames.len() > 1 && policy == SkeletalLod::RequireUnique {
        return Err(format!(
            "source skeletal export contains {} LOD streams; importer must declare a selection policy",
            frames.len()
        ));
    }
    if frames.len() > 1 {
        gaps.push(format!("selected first of {} complete source streams in serialized order; stripped outer LOD identity table is not interpreted",frames.len()));
    }
    frames
        .into_iter()
        .min_by_key(|frame| frame.offset)
        .ok_or("source skeletal LOD absent".into())
}

fn required_slots(sections: &[Section]) -> Result<usize, String> {
    sections
        .iter()
        .map(|section| usize::from(section.material) + 1)
        .max()
        .ok_or("source mesh has no sections".into())
}

fn read_skeletal(
    package: &Package,
    export: usize,
    skel: &Tag,
    options: &Options,
    gaps: &mut Vec<String>,
    assets: &mut Assets,
    metadata: &Metadata,
    owner: &Package,
    component: &Component,
) -> Result<(Streams, Vec<Section>, Vec<MaterialSlot>), String> {
    let payload = package
        .zen
        .export_payload(&package.bytes, export)
        .map_err(|e| e.to_string())?;
    let (reference_offset, bones) = reference_skeleton::discover(payload, &package.zen.names, 255)?;
    let frame = select_lod(
        skeletal_mesh::discover_streams(payload, skeletal_mesh::Limits::default())?,
        options.skeletal_lod,
        gaps,
    )?;
    let sections =
        skeletal_mesh::discover_sections(payload, &frame, skeletal_mesh::Limits::default())?
            .sections;
    let materials = mesh_materials::skeletal_discover(
        &package.zen,
        &package.bytes,
        export,
        export_offset(package, export)? + reference_offset,
        required_slots(&sections)?,
    )?;
    // Effects can carry their own unrelated skeleton. Prove that every
    // selected section is excluded before requesting any skin/rig mapping.
    // The ordinary material pass below records each exact exclusion.
    if options.omit_unsupported_translucency {
        let slots = slots_with_overrides(&materials.slots, component)?;
        let used: BTreeSet<_> = sections
            .iter()
            .map(|section| usize::from(section.material))
            .collect();
        let mut all_translucent = !used.is_empty();
        for index in used {
            let (_, target, overridden) = slots
                .get(index)
                .ok_or("source section material slot missing")?;
            let target = target
                .as_ref()
                .ok_or("source section material is explicitly null")?;
            let current = if *overridden { owner } else { package };
            if source_translucency(assets, metadata, current, target)?.is_none() {
                all_translucent = false;
                break;
            }
        }
        if all_translucent {
            gaps.push("all selected source skeletal sections have typed translucent blend modes; rig bridge is unnecessary because no geometry is retained".into());
            return Ok((frame.streams, sections, materials.slots));
        }
    }
    let mapped = rig::bridge_used(
        skel,
        &bones,
        &frame.streams,
        &sections,
        options.visual.transform,
        options.rig_tolerance,
    )?;
    gaps.extend(mapped.rig.gaps);
    Ok((mapped.streams, mapped.rig.sections, materials.slots))
}

fn static_streams(
    clusters: &[ResolvedCluster],
    bone: u16,
) -> Result<(Streams, Vec<Section>), String> {
    let mut triangles: BTreeMap<u16, Vec<(usize, &ResolvedCluster, [u16; 3])>> = BTreeMap::new();
    for (cluster_index, cluster) in clusters.iter().enumerate() {
        if cluster.triangles.len() != cluster.triangle_materials.len() {
            return Err("source cluster material and triangle counts disagree".into());
        }
        for (triangle, material) in cluster.triangles.iter().zip(&cluster.triangle_materials) {
            triangles
                .entry(*material)
                .or_default()
                .push((cluster_index, cluster, *triangle));
        }
    }
    let mut streams = empty_streams();
    let mut sections = Vec::new();
    for (material, triangles) in triangles {
        let first_vertex = streams.positions.len() as u32;
        let first_index = streams.indices.len() as u32;
        // Identity, not position welding: separate clusters, source UV seams
        // and material-section ownership remain distinct.
        let mut vertices = BTreeMap::new();
        for (cluster_index, cluster, triangle) in triangles {
            for index in triangle {
                if streams.indices.len() >= MAX_INDICES {
                    return Err(
                        "selected source static geometry exceeds assembly index budget".into(),
                    );
                }
                if let Some(output) = vertices.get(&(cluster_index, index)) {
                    streams.indices.push(*output);
                    continue;
                }
                let vertex = cluster
                    .vertices
                    .get(usize::from(index))
                    .ok_or("source cluster triangle vertex absent")?;
                let channel = vertex
                    .uvs
                    .first()
                    .ok_or("source static vertex has no UV channels")?;
                let channels = vertex.uvs.len();
                if streams.uvs.is_empty() {
                    streams.uvs.resize_with(channels, Vec::new);
                }
                if streams.uvs.len() != channels {
                    return Err("source static vertex UV channel counts differ".into());
                }
                let _ = channel;
                if streams.positions.len() >= MAX_VERTICES {
                    return Err("selected source static geometry exceeds assembly budget".into());
                }
                let output = u32::try_from(streams.positions.len())
                    .map_err(|_| "source merged vertex index overflow")?;
                vertices.insert((cluster_index, index), output);
                streams.indices.push(output);
                streams.positions.push(vertex.position);
                streams.normals.push(vertex.normal);
                for (out, uv) in streams.uvs.iter_mut().zip(&vertex.uvs) {
                    out.push(*uv);
                }
                streams.bone_weights.push(vec![Influence {
                    bone: 0,
                    weight: 1.,
                }]);
            }
        }
        sections.push(Section {
            material,
            first_index,
            index_count: streams.indices.len() as u32 - first_index,
            first_vertex,
            vertex_count: streams.positions.len() as u32 - first_vertex,
            bone_map: vec![bone],
        });
    }
    if sections.is_empty() {
        return Err("source static resource has no selected triangles".into());
    }
    Ok((streams, sections))
}

fn empty_streams() -> Streams {
    Streams {
        indices: Vec::new(),
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        bone_weights: Vec::new(),
        consumed: 0,
    }
}

fn rotate(q: [f64; 4], p: [f64; 3]) -> [f64; 3] {
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let a = cross([q[0], q[1], q[2]], p).map(|v| 2. * v);
    let b = cross([q[0], q[1], q[2]], a);
    std::array::from_fn(|axis| p[axis] + q[3] * a[axis] + b[axis])
}
fn multiply(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
fn bone_world(bones: &[Bone]) -> Result<Vec<([f64; 4], [f64; 3])>, String> {
    let mut out: Vec<([f64; 4], [f64; 3])> = Vec::with_capacity(bones.len());
    for (index, bone) in bones.iter().enumerate() {
        if (index == 0 && bone.parent != -1)
            || (index > 0 && (bone.parent < 0 || bone.parent as usize >= index))
        {
            return Err("source static attachment rig hierarchy invalid".into());
        }
        let q = bone.rotation.map(f64::from);
        let t = bone.translation.map(f64::from);
        out.push(if bone.parent < 0 {
            (q, t)
        } else {
            let (pq, pt) = out[bone.parent as usize];
            let transformed = rotate(pq, t);
            (
                multiply(pq, q),
                std::array::from_fn(|axis| pt[axis] + transformed[axis]),
            )
        });
    }
    Ok(out)
}

fn rigid_attachment(component: &Component, bones: &[Bone]) -> Result<(u16, Transform), String> {
    let name = component
        .parent_bone
        .as_deref()
        .ok_or("source static component omits ParentBoneName; attachment default is unproven")?;
    let matches: Vec<_> = bones
        .iter()
        .enumerate()
        .filter(|(_, bone)| bone.name.eq_ignore_ascii_case(name))
        .map(|(index, _)| index)
        .collect();
    let bone = match matches.as_slice() {
        [index] => *index,
        _ => {
            return Err(format!(
                "source static attachment bone {name:?} is missing or ambiguous"
            ));
        }
    };
    let transform = component
        .transform
        .clone()
        .ok_or("source static component omits its transform")?;
    Ok((
        u16::try_from(bone).map_err(|_| "source static attachment bone exceeds width")?,
        transform,
    ))
}

fn apply_static_transform(
    streams: &mut Streams,
    bone: usize,
    local: &Transform,
    world: &[([f64; 4], [f64; 3])],
) -> Result<(), String> {
    if local
        .scale
        .iter()
        .any(|value| !value.is_finite() || value.abs() < 1e-12)
    {
        return Err("source static component has zero or invalid scale".into());
    }
    let (q, t) = *world
        .get(bone)
        .ok_or("source static parent world transform absent")?;
    let float = |value: f64| -> Result<f32, String> {
        if !value.is_finite() || value.abs() > f32::MAX as f64 {
            Err("source component transform exceeds finite geometry".into())
        } else {
            Ok(value as f32)
        }
    };
    for position in &mut streams.positions {
        let p = std::array::from_fn(|axis| f64::from(position[axis]) * local.scale[axis]);
        let p = rotate(local.rotation, p);
        let p = std::array::from_fn(|axis| p[axis] + local.translation[axis]);
        let p = rotate(q, p);
        *position = [
            float(p[0] + t[0])?,
            float(p[1] + t[1])?,
            float(p[2] + t[2])?,
        ];
    }
    for normal in &mut streams.normals {
        let n = std::array::from_fn(|axis| f64::from(normal[axis]) / local.scale[axis]);
        let n = rotate(q, rotate(local.rotation, n));
        let length = n.iter().map(|v| v * v).sum::<f64>().sqrt();
        if !length.is_finite() || length < 1e-12 {
            return Err("source component transformed normal is invalid".into());
        }
        *normal = [
            float(n[0] / length)?,
            float(n[1] / length)?,
            float(n[2] / length)?,
        ];
    }
    if local.scale.iter().product::<f64>() < 0. {
        for triangle in streams.indices.chunks_exact_mut(3) {
            triangle.swap(1, 2);
        }
    }
    Ok(())
}

fn append_section(
    merged: &mut Streams,
    sections: &mut Vec<Section>,
    source: &Streams,
    section: &Section,
    material: &MaterialUse,
    shader: u16,
) -> Result<(), String> {
    let channel = source.uvs.get(material.uv_channel).ok_or_else(|| {
        format!(
            "source mesh lacks declared UV channel {}",
            material.uv_channel
        )
    })?;
    let first_vertex =
        u32::try_from(merged.positions.len()).map_err(|_| "source merged vertices exceed width")?;
    let first_index =
        u32::try_from(merged.indices.len()).map_err(|_| "source merged indices exceed width")?;
    let end = section
        .first_index
        .checked_add(section.index_count)
        .ok_or("source section index range overflow")?;
    let vertex_end = section
        .first_vertex
        .checked_add(section.vertex_count)
        .ok_or("source section vertex range overflow")?;
    let indices = source
        .indices
        .get(section.first_index as usize..end as usize)
        .ok_or("source section indices are outside stream")?;
    let mut local = BTreeMap::new();
    if merged.uvs.is_empty() {
        merged.uvs.push(Vec::new());
    }
    for &index in indices {
        let output = if let Some(&output) = local.get(&index) {
            output
        } else {
            if index < section.first_vertex || index >= vertex_end {
                return Err("source section references another section's vertex ownership".into());
            }
            let at = index as usize;
            let uv = *channel.get(at).ok_or("source UV vertex absent")?;
            let uv = bindings::atlas_uv(
                std::array::from_fn(|axis| uv[axis] * material.scale[axis] + material.offset[axis]),
                material.blocks,
                material.space,
            )?;
            let output = u32::try_from(merged.positions.len())
                .map_err(|_| "source merged vertex count exceeds width")?;
            if merged.positions.len() >= MAX_VERTICES {
                return Err("selected source geometry exceeds merged vertex budget".into());
            }
            merged
                .positions
                .push(*source.positions.get(at).ok_or("source position absent")?);
            merged
                .normals
                .push(*source.normals.get(at).ok_or("source normal absent")?);
            merged.uvs[0].push(uv);
            merged.bone_weights.push(
                source
                    .bone_weights
                    .get(at)
                    .ok_or("source weights absent")?
                    .clone(),
            );
            local.insert(index, output);
            output
        };
        if merged.indices.len() >= MAX_INDICES {
            return Err("selected source geometry exceeds merged index budget".into());
        }
        merged.indices.push(output);
    }
    sections.push(Section {
        material: shader,
        first_index,
        index_count: merged.indices.len() as u32 - first_index,
        first_vertex,
        vertex_count: merged.positions.len() as u32 - first_vertex,
        bone_map: section.bone_map.clone(),
    });
    Ok(())
}

fn selected_markers(
    skel: &Tag,
    selections: &[(String, String)],
    direction: markers::UnsupportedPolicy,
    scale: markers::UnsupportedPolicy,
) -> Result<(markers::SourceMarkers, markers::Options, Vec<String>), String> {
    let mut source = markers::read(skel)?;
    // Runtime component selections do not necessarily name Blam SKEL
    // regions. Unfiltered source markers require no cosmetic mapping at all.
    if source
        .groups
        .iter()
        .flat_map(|group| &group.instances)
        .all(|marker| marker.region.is_none() && marker.permutation.is_none())
    {
        return Ok((source, markers::Options { direction, scale, regions: Vec::new() },
            vec!["source marker instances are unrestricted; runtime component selections require no SKEL region binding".into()]));
    }
    let regions = skel
        .root
        .block("regions")
        .ok_or("source marker region table missing")?;
    let mut selected = BTreeMap::new();
    for (region, permutation) in selections {
        if permutation.eq_ignore_ascii_case("None") {
            continue;
        }
        let matching: Vec<_> = regions
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.string_id_text("name")
                    .is_some_and(|name| name.eq_ignore_ascii_case(region))
            })
            .collect();
        let [(ri, row)] = matching.as_slice() else {
            return Err(format!(
                "source marker selection region {region:?} is missing or ambiguous"
            ));
        };
        let permutations = row
            .block("permutations")
            .ok_or("source marker region permutations missing")?;
        let matching: Vec<_> = permutations
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.string_id_text("name")
                    .is_some_and(|name| name.eq_ignore_ascii_case(permutation))
            })
            .map(|(i, _)| i)
            .collect();
        let [pi] = matching.as_slice() else {
            return Err(format!(
                "source marker selection permutation {region}/{permutation} is missing or ambiguous"
            ));
        };
        let ri = u8::try_from(*ri)
            .ok()
            .filter(|v| *v < 255)
            .ok_or("source marker region exceeds canonical byte")?;
        let pi = u8::try_from(*pi)
            .ok()
            .filter(|v| *v < 255)
            .ok_or("source marker permutation exceeds canonical byte")?;
        if selected.insert(ri, pi).is_some() {
            return Err("source marker selection repeats a region".into());
        }
    }
    let mut gaps = Vec::new();
    for group in &mut source.groups {
        let mut keep = Vec::new();
        for mut marker in group.instances.drain(..) {
            match (marker.region,marker.permutation) {
                (None,None)=>keep.push(marker),
                (Some(region),permutation) if selected.get(&region).is_some_and(|selected|permutation.is_none_or(|p|p==*selected))=>{marker.permutation=selected.get(&region).copied();keep.push(marker);}
                (region,permutation)=>gaps.push(format!("source marker {:?} filter {region:?}/{permutation:?} is outside the explicitly selected variant and is excluded",group.name)),
            }
        }
        group.instances = keep;
    }
    source.groups.retain(|group| !group.instances.is_empty());
    let options = markers::Options {
        direction,
        scale,
        regions: selected
            .into_iter()
            .map(|(r, p)| markers::RegionBinding {
                source: (r, p),
                target: (0, 0),
            })
            .collect(),
    };
    Ok((source, options, gaps))
}

fn assemble_selected(
    builder: &mut Builder,
    assets: &mut Assets,
    metadata: &Metadata,
    static_reader: &mut dyn StaticReader,
    model_source: &str,
    skel_ref: &TagRef,
    attachment: Option<(&TagRef, rig_attachment::Anchor<'_>, &str)>,
    first_person: bool,
    animation: Option<&Animation>,
    components: &[Component],
    selections: &[(String, String)],
    health: Option<ModelHealth>,
    options: &Options,
    asset_context: &[u8],
    context: &[u8],
) -> Result<
    (
        ModelOutput,
        Option<TagKey>,
        Vec<ComponentReport>,
        Vec<String>,
    ),
    String,
> {
    if components.len() > MAX_COMPONENTS {
        return Err("selected source component count exceeds assembly budget".into());
    }
    let skel = assets.tag(skel_ref)?;
    let mut bones = rig::source_bones(&skel, options.visual.transform)?;
    let geometry_skel = if let Some((source, _, _)) = attachment {
        assets.tag(source)?
    } else {
        skel.clone()
    };
    let geometry_bones = rig::source_bones(&geometry_skel, options.visual.transform)?;
    let world = bone_world(&geometry_bones)?;

    let mut merged = empty_streams();
    let mut sections = Vec::new();
    let mut shaders = Vec::new();
    let mut reports = Vec::new();
    let mut gaps = Vec::new();
    for component in components {
        let owner = assets.package(&component.owner.package)?;
        let (package, target) =
            visual_source::resolve_object(assets, &owner, &component.binding.asset)?;
        let expected = match component.binding.kind {
            ComponentKind::Skeletal => "SkeletalMesh",
            ComponentKind::Static => "StaticMesh",
        };
        let class = class_of(&package, target.export, metadata)?;
        if class != expected {
            return Err(format!(
                "selected {expected} component names source class {class}"
            ));
        }
        let mut component_gaps = Vec::new();
        let (mut stream, source_sections, slots) = match component.binding.kind {
            ComponentKind::Skeletal => read_skeletal(
                &package,
                target.export,
                &geometry_skel,
                options,
                &mut component_gaps,
                assets,
                metadata,
                &owner,
                component,
            )
            .map_err(|why| {
                format!(
                    "source SkeletalMesh {} against source rig {}: {why}",
                    package.name, skel_ref.path
                )
            })?,
            ComponentKind::Static => {
                let stem = package
                    .name
                    .strip_suffix(".uasset")
                    .ok_or("source StaticMesh package extension missing")?;
                let bulk = if static_reader.requires_external_bulk(&package, target.export)? {
                    Some(assets.bytes(&format!("{stem}.ubulk"))?)
                } else {
                    None
                };
                let (bone, transform) = rigid_attachment(component, &geometry_bones)?;
                let (mut stream, sections) = static_reader.geometry(
                    &package,
                    target.export,
                    bulk.as_ref()
                        .map(|bytes| bytes.as_slice())
                        .unwrap_or_default(),
                    bone,
                )?;
                apply_static_transform(&mut stream, usize::from(bone), &transform, &world)?;
                let materials = mesh_materials::static_discover(
                    &package.zen,
                    &package.bytes,
                    target.export,
                    required_slots(&sections)?,
                )?;
                component_gaps.push("source static colour/tangent attributes remain in the resource reader; canonical assembly uses explicit UV-derived tangents and no vertex-colour stream".into());
                (stream, sections, materials.slots)
            }
        };
        let resolved = slots_with_overrides(&slots, component)?;
        let used: BTreeSet<_> = source_sections
            .iter()
            .map(|s| usize::from(s.material))
            .collect();
        let mut materials = BTreeMap::new();
        let mut omitted = BTreeSet::new();
        for index in used {
            let (_, material, overridden) = resolved
                .get(index)
                .ok_or("source section material slot missing")?;
            let material = material.as_ref().ok_or_else(|| {
                format!(
                    "source material slot {:?} is explicitly null",
                    slots[index].name
                )
            })?;
            let current = if *overridden { &owner } else { &package };
            if options.omit_unsupported_translucency {
                if let Some(evidence) = source_translucency(assets, metadata, current, material)? {
                    omitted.insert(index);
                    component_gaps.push(format!("host/owed omitted source translucent material slot {:?}: {evidence}; canonical opaque recipe cannot represent its blend/effect", slots[index].name));
                    continue;
                }
            }
            materials.insert(
                index,
                bind_material(
                    builder,
                    assets,
                    metadata,
                    current,
                    material,
                    &options.material,
                    options.uniform_emissive,
                    asset_context,
                )?,
            );
        }
        for section in &source_sections {
            if omitted.contains(&usize::from(section.material)) {
                continue;
            }
            let material = &materials[&usize::from(section.material)];
            let shader = if let Some(index) = shaders.iter().position(|key| key == &material.shader)
            {
                index
            } else {
                shaders.push(material.shader.clone());
                shaders.len() - 1
            };
            append_section(
                &mut merged,
                &mut sections,
                &stream,
                section,
                material,
                u16::try_from(shader).map_err(|_| "source merged shader count exceeds width")?,
            )?;
            component_gaps.extend(material.gaps.clone());
        }
        if stream.uvs.len() > 1 {
            component_gaps.push(format!("source component carries {} UV channels; the declared material channel is normalized into canonical channel zero",stream.uvs.len()));
        }
        let _ = &mut stream;
        component_gaps.sort();
        component_gaps.dedup();
        gaps.extend(component_gaps.clone());
        reports.push(ComponentReport {
            omitted_materials: omitted.len(),
            omitted_sections: source_sections
                .iter()
                .filter(|section| omitted.contains(&usize::from(section.material)))
                .count(),
            omitted_triangles: source_sections
                .iter()
                .filter(|section| omitted.contains(&usize::from(section.material)))
                .map(|section| section.index_count as usize / 3)
                .sum(),
            package: package.name,
            export: target.export,
            kind: component.binding.kind,
            triangles: source_sections
                .iter()
                .filter(|section| !omitted.contains(&usize::from(section.material)))
                .map(|section| section.index_count as usize / 3)
                .sum(),
            vertices: stream.positions.len(),
            source_slots: slots.into_iter().map(|slot| slot.name).collect(),
            gaps: component_gaps,
        });
    }
    if sections.is_empty() {
        return Err("selected source actor has no assembled triangles".into());
    }
    let mut attached_markers = None;
    if let Some((_, handle, socket)) = attachment {
        let (source_markers, _, _) = selected_markers(
            &geometry_skel,
            selections,
            options.marker_direction,
            options.marker_scale,
        )?;
        let arm_markers = markers::read(&skel)?;
        let attached = rig_attachment::attach(
            &merged,
            &sections,
            &geometry_bones,
            &source_markers,
            handle,
            &bones,
            &arm_markers,
            socket,
            rig_attachment::Options {
                transform: options.visual.transform,
                policy: rig_attachment::Policy::FrozenMechanicalPose,
                marker_semantics: markers::UnsupportedPolicy::ReportOnly,
            },
        )?;
        merged = attached.streams;
        sections = attached.sections;
        gaps.extend(attached.report.gaps);
        attached_markers = Some(attached.weapon_markers);
    }
    let (mut markers, marker_options, marker_gaps) = selected_markers(
        &geometry_skel,
        selections,
        options.marker_direction,
        options.marker_scale,
    )?;
    gaps.extend(marker_gaps);
    if let Some(mut rebased) = attached_markers {
        let (_, _, socket) = attachment.ok_or("missing FP attachment context")?;
        let arms = markers::read(&skel)?;
        let socket_group = arms
            .groups
            .iter()
            .find(|group| group.name.eq_ignore_ascii_case(socket))
            .ok_or("source FP socket marker group missing")?;
        if socket_group
            .instances
            .iter()
            .any(|marker| marker.region.is_some() || marker.permutation.is_some())
        {
            return Err(
                "source FP socket carries cosmetic filters requiring an explicit region adapter"
                    .into(),
            );
        }
        if let Some(existing) = rebased
            .groups
            .iter()
            .find(|group| group.name.eq_ignore_ascii_case(socket))
        {
            if existing != socket_group {
                return Err("source weapon/FP socket marker group collision".into());
            }
        } else {
            rebased.groups.push(socket_group.clone());
        }
        markers = rebased;
        gaps.push("FP model installs rebased source weapon markers and the exact source pawn socket; other arm marker groups remain with the separately installed hands model".into());
    }
    if first_person {
        if attachment.is_some() && options.fp_required_nodes.is_empty() {
            return Err(
                "FP weapon compaction requires the actual selected source hands/armor node closure"
                    .into(),
            );
        }
        let mut required = options.fp_required_nodes.clone();
        if let Some(animation) = animation {
            let source_graph = assets.tag(&animation.graph)?;
            let semantic = campaign_evolved_convert::animation::semantic_nodes(&source_graph)?;
            gaps.push(format!("source graph declared node-usage dependencies retained: {semantic:?}; source node usage role metadata has no canonical native adapter and remains host/owed; no camera/aim alias is inferred from node spelling"));
            required.extend(semantic);
        }
        let compact = rig_compact::compact(
            &merged,
            &sections,
            &bones,
            &markers,
            &required,
            tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT,
        )?;
        gaps.push(format!("lossless first-person rig census: source_nodes={} required_nodes={} native_limit={} removed_unreferenced={:?}; positive-weight vertices, marker nodes and all ancestors retained without local transform changes",bones.len(),compact.bones.len(),tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT,compact.removed));
        bones = compact.bones;
        sections = compact.sections;
        markers = compact.markers;
    }
    let names = bones
        .iter()
        .map(|bone| bone.name.clone())
        .collect::<Vec<_>>();
    let graph = animation
        .map(|animation| builder.graph_from_assets(assets, &animation.graph, asset_context, &names))
        .transpose()?;
    if let Some(graph) = &graph {
        gaps.extend(graph.gaps.clone());
    }
    let links = ModelLinks {
        animation: graph.as_ref().map(|g| g.graph.clone()),
        health,
        ..Default::default()
    };
    let mut model = builder.model_with_markers(
        model_source,
        context,
        &merged,
        &sections,
        &bones,
        &shaders,
        options.visual,
        &links,
        Some(MarkerInput {
            source: &markers,
            options: &marker_options,
        }),
    )?;
    if graph.is_some() {
        // graph_from_assets validates this exact named rig before staging.
        model.report.gaps.retain(|gap| gap != "animation requires name-validated source graph binding; a donor graph is not bound by node ordinal");
    }
    gaps.extend(model.report.gaps.clone());
    if let Some(report) = &model.marker_report {
        gaps.extend(report.gaps.clone());
    }
    gaps.push("source coll/phmo records and source indexed hit responses are not installed with the visual model; the caller must declare its physical/health route".into());
    gaps.sort();
    gaps.dedup();
    Ok((model, graph.map(|g| g.graph), reports, gaps))
}

/// Assemble every selected source world component and requested FP actor. All
/// dependencies are staged in the caller's Builder; none are published here.
pub fn assemble(
    builder: &mut Builder,
    assets: &mut Assets,
    metadata: &Metadata,
    static_reader: &mut dyn StaticReader,
    plan: &VisualSourcePlan,
    options: &Options,
    context: &[u8],
) -> Result<AssembleResult, String> {
    let source = assets.tag_package_name(&plan.model)?;
    let mut request = context.to_vec();
    request.extend_from_slice(format!("variant:{}:{:?}", plan.variant, plan.selections).as_bytes());
    let health = (plan.object.group == "bipd")
        .then(|| options.player_health.clone())
        .flatten();
    if plan.object.group == "bipd" && health.is_none() {
        return Err(
            "source player visual assembly requires an explicit positive host health profile"
                .into(),
        );
    }
    let (world, graph, reports, mut gaps) = assemble_selected(
        builder,
        assets,
        metadata,
        static_reader,
        &source,
        &plan.skeleton,
        None,
        false,
        plan.animation.as_ref(),
        &plan.components,
        &plan.selections,
        health,
        options,
        context,
        &request,
    )?;
    gaps.extend(plan.gaps.clone());
    let mut first_person = Vec::new();
    for fp in &plan.first_person {
        let (Some(skeleton), Some(animation)) = (&fp.skeleton, &fp.animation) else {
            if options.required_first_person.contains(&fp.index) {
                return Err(format!(
                    "required source first-person {} lacks skeleton or graph",
                    fp.index
                ));
            }
            gaps.push(format!(
                "source first-person {} lacks proven skeleton/graph selection and is not assembled",
                fp.index
            ));
            continue;
        };
        if fp.components.is_empty() {
            if options.required_first_person.contains(&fp.index) {
                return Err(format!(
                    "required source first-person {} has no selected components",
                    fp.index
                ));
            }
            gaps.extend(fp.gaps.clone());
            continue;
        }
        let source = assets.tag_package_name(skeleton)?;
        let mut request = context.to_vec();
        request.extend_from_slice(format!("fp:{}:{:?}", plan.variant, fp.selections).as_bytes());
        let (model, graph, components, mut fp_gaps) = assemble_selected(
            builder,
            assets,
            metadata,
            static_reader,
            &source,
            skeleton,
            if options.fp_weapon_rest_attachment && plan.object.group == "weap" {
                Some((
                    &plan.skeleton,
                    if let Some(marker) = options.fp_player_gun_marker.as_deref() {
                        rig_attachment::Anchor::PreferredMarker {
                            marker,
                            fallback_node: plan.weapon_handle_node.as_deref(),
                        }
                    } else {
                        rig_attachment::Anchor::Node(plan.weapon_handle_node.as_deref().ok_or("source weapon has no handle node and source player declares no preferred gun marker")?)
                    },
                    options
                        .fp_weapon_socket
                        .as_deref()
                        .ok_or("FP rest attachment requires typed source pawn weapon socket")?,
                ))
            } else {
                None
            },
            true,
            Some(animation),
            &fp.components,
            &fp.selections,
            None,
            options,
            context,
            &request,
        )?;
        fp_gaps.extend(fp.gaps.clone());
        first_person.push(FirstPersonOutput {
            source_index: fp.index,
            model,
            graph,
            components,
            gaps: fp_gaps,
        });
    }
    for required in &options.required_first_person {
        if !first_person.iter().any(|fp| fp.source_index == *required) {
            return Err(format!(
                "required source first-person representation {required} was not assembled"
            ));
        }
    }
    Ok(AssembleResult {
        model: world.model.clone(),
        render: world.render.clone(),
        source_graph: graph,
        source_hands: None,
        bounds: world.bounds,
        world,
        reports,
        first_person,
        gaps,
    })
}

/// Stage source world and FP visuals using the checked production decoder.
pub fn assemble_native(
    builder: &mut Builder,
    assets: &mut Assets,
    metadata: &Metadata,
    plan: &VisualSourcePlan,
    options: &Options,
    context: &[u8],
) -> Result<AssembleResult, String> {
    assemble(
        builder,
        assets,
        metadata,
        &mut NaniteReader,
        plan,
        options,
        context,
    )
}

/// Assemble source hands selected by globals and pawn metadata.
pub fn assemble_hands(
    builder: &mut Builder,
    assets: &mut Assets,
    metadata: &Metadata,
    static_reader: &mut dyn StaticReader,
    plan: &PlayerHands,
    options: &Options,
    context: &[u8],
) -> Result<(ModelOutput, Vec<ComponentReport>, Vec<String>), String> {
    let source = assets.tag_package_name(&plan.model)?;
    let mut request = context.to_vec();
    request.extend_from_slice(format!("hands:{}:{:?}", plan.variant, plan.selections).as_bytes());
    request.extend_from_slice(
        format!(
            "appearance:{}:{}:{:?}",
            plan.appearance_model.path, plan.appearance_variant, plan.appearance_selections
        )
        .as_bytes(),
    );
    let (model, _, reports, mut gaps) = assemble_selected(
        builder,
        assets,
        metadata,
        static_reader,
        &source,
        &plan.skeleton,
        None,
        true,
        plan.animation.as_ref(),
        &plan.components,
        &plan.selections,
        None,
        options,
        context,
        &request,
    )?;
    gaps.extend(plan.gaps.clone());
    Ok((model, reports, gaps))
}

/// Stage source hands using the checked production resource reader.
pub fn assemble_hands_native(
    builder: &mut Builder,
    assets: &mut Assets,
    metadata: &Metadata,
    plan: &PlayerHands,
    options: &Options,
    context: &[u8],
) -> Result<(ModelOutput, Vec<ComponentReport>, Vec<String>), String> {
    assemble_hands(
        builder,
        assets,
        metadata,
        &mut NaniteReader,
        plan,
        options,
        context,
    )
}

#[cfg(test)]
#[path = "visual_assemble_tests.rs"]
mod tests;

// EBlendMode's serialized source discriminants. Opaque/masked/unknown refuse.
fn translucent_blend(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Unsigned(2..=6) | Value::Signed(2..=6)))
}
fn source_translucency(
    assets: &mut Assets,
    metadata: &Metadata,
    current: &Package,
    target: &ObjectTarget,
) -> Result<Option<String>, String> {
    let (mut package, mut object) = visual_source::resolve_object(assets, current, target)?;
    let mut seen = BTreeSet::new();
    let mut override_mode = None;
    for _ in 0..64 {
        if !seen.insert((package.name.clone(), object.export)) {
            return Err("source blend inheritance cycle".into());
        }
        let class = class_of(&package, object.export, metadata)?;
        if !matches!(
            class.as_str(),
            "Material" | "MaterialInstanceConstant" | "MaterialInstance"
        ) {
            return Err(format!("unsupported source material class {class}"));
        }
        let decoded = bindings::decode(
            &package.zen,
            &package.bytes,
            object.export,
            &class,
            &metadata.schemas,
        )
        .map_err(|error| format!("source blend mode {}: {error}", package.name))?;
        if class == "Material" {
            let mode = override_mode
                .as_ref()
                .or_else(|| decoded.fields.get("BlendMode"));
            return Ok(translucent_blend(mode).then(|| {
                format!(
                    "{} export {} typed BlendMode {:?}",
                    package.name, object.export, mode
                )
            }));
        }
        if override_mode.is_none() {
            if let Some(Value::Fields(fields)) = decoded.fields.get("BasePropertyOverrides") {
                if matches!(fields.get("bOverride_BlendMode"), Some(Value::Bool(true))) {
                    override_mode = Some(
                        fields
                            .get("BlendMode")
                            .cloned()
                            .ok_or("source blend override enabled without BlendMode")?,
                    );
                }
            }
        }
        let Some(Value::Object(Some(parent))) = decoded.fields.get("Parent") else {
            return Ok(None);
        };
        (package, object) = visual_source::resolve_object(assets, &package, parent)?;
    }
    Err("source blend inheritance exceeds 64 declarations".into())
}

fn uniform_parameter<'a>(
    fields: &'a BTreeMap<String, Value>,
    array: &str,
    name: &str,
) -> Result<Option<&'a BTreeMap<String, Value>>, String> {
    let Some(Value::Array(rows)) = fields.get(array) else {
        return Ok(None);
    };
    let mut found = None;
    for row in rows {
        let Value::Fields(row) = row else {
            return Err("source uniform parameter row is not typed fields".into());
        };
        let Some(Value::Fields(info)) = row.get("ParameterInfo") else {
            continue;
        };
        if matches!(info.get("Name"),Some(Value::Text(actual)) if actual==name)
            && matches!(
                info.get("Association"),
                Some(Value::Unsigned(0) | Value::Signed(0))
            )
            && matches!(
                info.get("Index"),
                Some(Value::Signed(0) | Value::Unsigned(0))
            )
        {
            if found.replace(row).is_some() {
                return Err(format!("ambiguous source uniform parameter {name}"));
            }
        }
    }
    Ok(found)
}

fn uniform_emissive_fields(
    fields: &BTreeMap<String, Value>,
) -> Result<Option<([f32; 4], f32)>, String> {
    let Some(Value::Fields(runtime)) = fields.get("StaticParametersRuntime") else {
        return Ok(None);
    };
    let Some(switch) = uniform_parameter(runtime, "StaticSwitchParameters", "Base - Use Emissive")?
    else {
        return Ok(None);
    };
    if !matches!(switch.get("bOverride"), Some(Value::Bool(true)))
        || !matches!(switch.get("Value"), Some(Value::Bool(true)))
    {
        return Ok(None);
    }
    let Some(vector) = uniform_parameter(
        fields,
        "VectorParameterValues",
        "Base - Color - Emissive Color",
    )?
    else {
        return Ok(None);
    };
    let Some(Value::Bytes(bytes)) = vector.get("ParameterValue") else {
        return Err("source emissive colour is not typed native LinearColor".into());
    };
    if bytes.len() != 16 {
        return Err("source emissive LinearColor must contain four f32 channels".into());
    }
    let rgba = std::array::from_fn(|axis| {
        f32::from_le_bytes(bytes[axis * 4..axis * 4 + 4].try_into().unwrap())
    });
    let Some(scalar) =
        uniform_parameter(fields, "ScalarParameterValues", "Base - Emissive Intensity")?
    else {
        return Ok(None);
    };
    let Some(Value::Number(intensity)) = scalar.get("ParameterValue") else {
        return Err("source emissive intensity is not a typed scalar".into());
    };
    if rgba
        .iter()
        .any(|channel| !channel.is_finite() || *channel < 0.)
        || !(0. ..=1.).contains(&rgba[3])
        || !intensity.is_finite()
        || *intensity < 0.
        || *intensity > f32::MAX as f64
    {
        return Err("source uniform emissive colour/intensity invalid".into());
    }
    Ok(Some((rgba, *intensity as f32)))
}

fn bind_uniform_emissive(
    builder: &mut Builder,
    assets: &mut Assets,
    metadata: &Metadata,
    material: &ResolvedObject,
    profile: &MaterialProfile,
    context: &[u8],
) -> Result<Option<MaterialUse>, String> {
    let package = assets.package(&material.package)?;
    let class = class_of(&package, material.export, metadata)?;
    let decoded = bindings::decode(
        &package.zen,
        &package.bytes,
        material.export,
        &class,
        &metadata.schemas,
    )
    .map_err(|error| error.to_string())?;
    let Some((rgba, intensity)) = uniform_emissive_fields(&decoded.fields)? else {
        return Ok(None);
    };
    let gain = rgba[..3].iter().copied().fold(1., f32::max);
    let colour = [rgba[0] / gain, rgba[1] / gain, rgba[2] / gain, rgba[3]];
    let bitmap = builder.uniform_bitmap(
        &format!(
            "{}/derived/uniform-emissive",
            material.package.trim_end_matches(".uasset")
        ),
        context,
        colour,
    )?;
    let mut extras = Extras::default();
    extras.emission = Some(shad::Emission {
        colour: rgba[..3].try_into().unwrap(),
        power: intensity,
    });
    let shader = builder.shader(
        &material.package,
        context,
        &shad::ILLUM,
        &[TextureMap {
            role: Role::Base,
            bitmap,
            scale: [1.; 2],
            lod_offset: 0.,
        }],
        &extras,
        &profile.templates,
    )?;
    let mut gaps = shader.gaps;
    gaps.push(format!("host/owed uniform emissive reconstruction from typed Base - Use Emissive(0,0)=true override, Base - Color - Emissive Color(0,0)={rgba:?}, Base - Emissive Intensity(0,0)={intensity}; 1x1 UNORM8 picture stores hue divided by {gain}; source HDR colour/intensity preserved in emission metadata, physical gain, UE shader layers and exposure equivalence owed"));
    Ok(Some(MaterialUse {
        shader: shader.shader,
        uv_channel: 0,
        space: UvSpace::Atlas,
        blocks: [1, 1],
        scale: [1.; 2],
        offset: [0.; 2],
        gaps,
    }))
}

fn native_static_streams(
    mesh: campaign_evolved_map::static_mesh::Mesh,
    bone: u16,
) -> Result<(Streams, Vec<Section>), String> {
    let vertices = mesh.positions.len();
    if vertices == 0
        || vertices > MAX_VERTICES
        || mesh.indices.len() > MAX_INDICES
        || mesh.normals.len() != vertices
        || mesh.uvs.is_empty()
        || mesh.uvs.iter().any(|channel| channel.len() != vertices)
    {
        return Err("source native StaticMesh attribute counts exceed canonical assembly limits or disagree".into());
    }
    let mut sections = Vec::new();
    for section in mesh.sections {
        let count = section
            .max_vertex
            .checked_sub(section.min_vertex)
            .and_then(|count| count.checked_add(1))
            .ok_or("source native StaticMesh section vertex extent invalid")?;
        let end = section
            .first_index
            .checked_add(section.index_count)
            .ok_or("source native StaticMesh section index overflow")?;
        let indices = mesh
            .indices
            .get(section.first_index as usize..end as usize)
            .ok_or("source native StaticMesh section index extent absent")?;
        if indices.iter().any(|index| {
            *index < section.min_vertex
                || *index > section.max_vertex
                || *index as usize >= vertices
        }) {
            return Err("source native StaticMesh section index outside source ownership".into());
        }
        sections.push(Section {
            material: section.material,
            first_index: section.first_index,
            index_count: section.index_count,
            first_vertex: section.min_vertex,
            vertex_count: count,
            bone_map: vec![bone],
        });
    }
    if sections.is_empty() {
        return Err("source native StaticMesh has no sections".into());
    }
    Ok((
        Streams {
            positions: mesh.positions,
            normals: mesh.normals,
            uvs: mesh.uvs,
            indices: mesh.indices,
            bone_weights: vec![
                vec![Influence {
                    bone: 0,
                    weight: 1.
                }];
                vertices
            ],
            consumed: mesh.consumed,
        },
        sections,
    ))
}

fn select_texture_mip(
    size: [u32; 2],
    mips: u32,
    requested: u32,
    max_edge: Option<u32>,
) -> Result<(u32, [u32; 2]), String> {
    if requested >= mips || requested >= 32 || size.contains(&0) {
        return Err("source requested texture mip/dimensions invalid".into());
    }
    if max_edge == Some(0) {
        return Err("material texture edge limit must be positive".into());
    }
    let mut mip = requested;
    loop {
        let selected = size.map(|side| (side >> mip).max(1));
        if max_edge.is_none_or(|limit| selected.into_iter().all(|side| side <= limit)) {
            return Ok((mip, selected));
        }
        mip += 1;
        if mip >= mips || mip >= 32 {
            return Err("no original source texture mip fits declared edge limit".into());
        }
    }
}
