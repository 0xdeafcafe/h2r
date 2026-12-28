//! One object, or a render model alone, drawn offscreen through the native
//! renderer the viewport draws placed objects with ([`NativeObjects`]),
//! with no level around it: Studio's `model.render`
//! (docs/apps/studio/agent-api/agent-api.md, "`model.*`") and its posed model
//! (`anim.pose`, the M1 slice of docs/apps/studio/rich-editors.md).
//!
//! - [`object`]: an object tag's model at a variant (a collection stands
//!   for its first entry, as the viewport draws it).
//! - [`render_model`]: a `mode` no `hlmt` names, such as a weapon's
//!   first-person model or the globals' first-person hands.
//! - [`Pickable`]: a `mode` read once, drawn with a permutation chosen
//!   (or the region hidden) per region, for Studio's Model tab.
//! - [`markers`]: a `mode`'s markers (`mode +0x58`), and [`marker_frame`]
//!   where one sits in the rest pose, so a weapon can be put in a hand.
//! - [`render`]: the pieces, each placed by a node matrix, into a picture.
//! - [`render_posed`]: the pieces with their own node matrices (a sampled
//!   animation's pose, built by [`super::posed_nodes`]), each piece
//!   carrying the skeleton it was posed on ([`Piece::skeleton`]) and
//!   [`posed_bounds`] framing the posed vertices.
//!
//! A material whose shader names no base map the renderer decodes is
//! drawn [`UNTEXTURED`] rather than left out, so a preview shows every
//! triangle the model has; the piece lists those materials.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Arc;

use assets::ResourceFiles;
use map::{Map, TagId};
use native_render::debug_mode::DebugMode;
use native_render::gpu::Image;
use native_render::load;
use native_render::model::{Model, ModelDraw, NodeMatrix};
use native_render::model_gpu::Lighting as Shade;
use native_render::model_load::{self, VariantRegion};
use tags::StringId;
use tags::geometry::{PART_FLAG_TRIANGLE_LIST, Part};
use tags::model::{RenderModelGeometry, Section};
use tags::object::{Context, PermutationChoice};

use super::{
    Clear, Files, Lighting, NativeLayers, NativeLoad, NativeModel, NativeModels, NativeObjects,
    NativeWorld, SkeletonNode, invert,
};
use native_render::layers_load;
use native_render::world::{LightmapKey, Owner, PartInput, Placement, SectionInput, WorldBuilder};

/// The node matrix a piece is placed by (the renderer's), so callers
/// need no dependency on the renderer crate.
pub use native_render::model::NodeMatrix as Matrix;
use crate::geometry::{Camera, Exact, Marker};
use crate::layout::BlockKind;

/// The grey a material with no decoded base map is drawn in.
pub const UNTEXTURED: [u8; 4] = [150, 150, 150, 255];

/// `mode +0x58`: the marker groups, 0xc bytes each (a name, then a block
/// of 0x24-byte instances: node at `+2`, translation at `+4`, rotation
/// quaternion at `+0x10`).
const MARKER_GROUPS: usize = 0x58;
const GROUP_SIZE: usize = 0xc;
const MARKER_SIZE: usize = 0x24;

/// A model ready to draw, with what the preview made of it.
#[derive(Clone, Debug)]
pub struct Piece {
    pub model: NativeModel,
    /// The render model drawn.
    pub mode: TagId,
    /// Materials drawn [`UNTEXTURED`]: no base map decoded.
    pub untextured: Vec<u16>,
    /// The permutation drawn per region of the variant, `(region,
    /// permutation)`; empty for a render model alone (each region's first).
    pub picked: Vec<(String, String)>,
    /// The regions that look hides, by name.
    pub left_off: Vec<String>,
    /// The render model's skeleton, model node order: what
    /// [`super::posed_nodes`] poses a graph's animation on.
    pub skeleton: Vec<SkeletonNode>,
    /// Model-node names used to bind first-person arms and weapon graphs.
    pub node_names: Vec<Option<String>>,
}

impl Piece {
    /// The model's rest-pose bounds in its own space.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        self.model.model.bounds.map(|b| (b.min, b.max))
    }

    /// Its points that stand out furthest at rest ([`reach`]).
    pub fn reach(&self) -> Vec<[f32; 3]> {
        reach(self.model.model.vertices.iter().map(|v| v.position))
    }

    /// Colour value of the original base maps, weighted by the world-space
    /// area of their opaque triangles at rest. The quick preview's texture
    /// lift and the camera play no part in this measurement.
    pub fn base_value(&self) -> Option<f32> {
        let native = &self.model;
        let model = &native.model;
        let (mut value, mut area) = (0.0, 0.0);
        for draw in &model.draws {
            let Some(&read) = native.base_value.get(&draw.material) else { continue };
            let first = draw.first_index as usize;
            let Some(indices) = model.indices.get(first..first + draw.index_count as usize) else { continue };
            for triangle in indices.as_chunks::<3>().0 {
                let [Some(a), Some(b), Some(c)] = triangle.map(|index| model.vertices.get(index as usize)) else { continue };
                use crate::geometry::{cross, dot, sub};
                let normal = cross(sub(b.position, a.position), sub(c.position, a.position));
                let twice_area = dot(normal, normal).sqrt();
                if twice_area.is_finite() {
                    area += twice_area;
                    value += twice_area * read;
                }
            }
        }
        (area > 0.0).then(|| value / area)
    }

    pub fn triangles(&self) -> usize {
        self.model.model.indices.len() / 3
    }
}

/// The string ID the map has for `name`.
pub fn string_id(ctx: &Context, name: &str) -> Option<StringId> {
    let index = ctx
        .catalog
        .strings
        .iter()
        .position(|s| s.as_deref() == Some(name))?;
    let len = u32::try_from(name.len()).ok().filter(|n| *n < 0x100)?;
    Some(StringId((len << 24) | (index as u32 & 0x00ff_ffff)))
}

/// The permutation drawn for a variant region: the likeliest (the first
/// of equals), so a region the game leaves to chance still draws one.
fn likeliest(perms: &[PermutationChoice]) -> Option<&PermutationChoice> {
    perms.iter().fold(None, |best: Option<&PermutationChoice>, p| match best {
        Some(b) if b.probability >= p.probability => Some(b),
        _ => Some(p),
    })
}

/// The model object tag `object` draws (a collection's first entry) at
/// the variant named `variant`, or the object's default variant.
pub fn object<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    files: &mut ResourceFiles,
    object: TagId,
    variant: Option<&str>,
) -> Result<Piece, String> {
    object_piece(map, ctx, files, object, variant, false)
}

/// Sound's inspection view only. Keep the actor's authored face, skin,
/// skeleton and variant. Do not strip a head that is itself a helmet.
pub fn portrait<R: Read + Seek>(
    map: &mut Map<R>, ctx: &Context, files: &mut ResourceFiles, object: TagId,
) -> Result<Piece, String> {
    object_piece(map, ctx, files, object, None, true)
}

fn headwear(name: Option<&str>) -> bool {
    name.is_some_and(|n| ["helmet", "hat", "headgear"].iter().any(|item| n.eq_ignore_ascii_case(item)))
}

fn object_piece<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    files: &mut ResourceFiles,
    object: TagId,
    variant: Option<&str>,
    portrait: bool,
) -> Result<Piece, String> {
    let (definition, resolved) = crate::object_collision::resolve(ctx, object)?;
    let resolved = match variant {
        None => resolved.ok_or("the object names no model (obje.model is null)")?,
        Some(name) => {
            let header = ctx
                .resolve_object(definition)
                .map_err(|e| e.to_string())?
                .header;
            let sid = string_id(ctx, name)
                .ok_or_else(|| format!("the model has no variant {name:?}"))?;
            let r = ctx
                .resolve_model(header.model.id, sid)
                .map_err(|e| e.to_string())?;
            if r.variant.index().is_none() {
                return Err(format!("the model has no variant {name:?}"));
            }
            r
        }
    };
    let mode = resolved
        .render_model
        .as_ref()
        .ok_or("the hlmt names no render model")?
        .id;
    let mut geo = RenderModelGeometry::read(map, mode, &mut Files(files)).map_err(|e| e.to_string())?;
    if resolved.node_count as usize != geo.nodes.len() {
        return Err(format!(
            "the hlmt has {} nodes, its render model {}",
            resolved.node_count,
            geo.nodes.len()
        ));
    }
    let mut picked = Vec::new();
    let mut left_off = Vec::new();
    let mut variant: Vec<VariantRegion<'_>> = resolved
        .regions
        .iter()
        .filter_map(|v| {
            let p = likeliest(&v.permutations)?;
            if p.hidden && v.region.is_some()
                && let Some(region) = geo.regions.iter_mut().find(|r| r.name == v.region)
            {
                // Omitting the pick alone would draw the first permutation.
                // Keep the region index but remove its choices from this preview.
                region.permutations.clear();
                left_off.extend(v.region.clone());
                return None;
            }
            picked.push((
                v.region.clone().unwrap_or_default(),
                p.name.clone().unwrap_or_default(),
            ));
            Some(VariantRegion {
                name: v.region.as_deref(),
                permutations: vec![p.name.as_deref()],
            })
        })
        .collect();
    // Only remove a separate accessory when the selected head has
    // geometry of its own. Honour regions hidden by the variant above.
    let separate_head = |r: &tags::model::Region| {
        if !r.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case("head")) {
            return false;
        }
        let pick = match variant.iter().find(|v| v.name == r.name.as_deref()) {
            Some(v) => r.permutations.iter().find(|p| v.permutations.contains(&p.name.as_deref())),
            None => r.permutations.first(),
        };
        pick.and_then(|p| p.best_section()).is_some()
    };
    if portrait && geo.regions.iter().any(separate_head) {
        for region in &mut geo.regions {
            if headwear(region.name.as_deref()) {
                region.permutations.clear();
                left_off.extend(region.name.clone());
            }
        }
        variant.retain(|r| !headwear(r.name));
        picked.retain(|(r, _)| !headwear(Some(r)));
    }
    let built = model_load::variant_model_any(&geo, &variant).map_err(|e| e.to_string())?;
    let mut piece = finish(map, files, definition, mode, built.model, &geo)?;
    piece.picked = picked;
    piece.left_off = left_off;
    Ok(piece)
}

/// The render model `mode` alone, each region's first permutation, keyed
/// by its own tag.
pub fn render_model<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    mode: TagId,
) -> Result<Piece, String> {
    let geo = RenderModelGeometry::read(map, mode, &mut Files(files)).map_err(|e| e.to_string())?;
    let built = model_load::variant_model_any(&geo, &[]).map_err(|e| e.to_string())?;
    finish(map, files, mode, mode, built.model, &geo)
}

/// The render model `mode` as it is drawn from furthest away, each region's
/// permutation of `picked` (its first without one). `None` when nothing of it
/// has a copy for far away.
pub fn from_far<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    mode: TagId,
    picked: &[(String, String)],
) -> Result<Option<Piece>, String> {
    let mut geo = RenderModelGeometry::read(map, mode, &mut Files(files)).map_err(|e| e.to_string())?;
    let mut other = false;
    for region in &mut geo.regions {
        let name = region.name.clone().unwrap_or_default();
        let pick = picked.iter().find(|(r, _)| *r == name).map(|(_, p)| p.clone());
        for (k, p) in region.permutations.iter_mut().enumerate() {
            let far = p.lod_sections.iter().flatten().next().copied();
            let Some((near, far)) = p.best_section().zip(far) else { continue };
            p.lod_sections = [None; 6];
            p.lod_sections[5] = Some(far);
            let drawn = pick.as_ref().map_or(k == 0, |pick| p.name.as_ref() == Some(pick));
            other |= drawn && near != far;
        }
    }
    if !other {
        return Ok(None);
    }
    let picks: Vec<_> = picked.iter().map(|(region, p)| (region.clone(), Some(p.clone()))).collect();
    let built = picked_model(&mut geo, &picks)?;
    finish(map, files, mode, mode, built.model, &geo).map(Some)
}

/// One region of a render model as Studio's Model tab lists it: its name
/// and its permutations' names, in the tag's order (an unnamed one reads
/// `region <n>` or `permutation <n>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRegion {
    pub name: String,
    pub permutations: Vec<String>,
}

/// One section's unsaved geometry, laid over what the map holds so
/// [`Pickable::piece`] draws an edit before it is saved. Per vertex:
/// `positions`, `uvs`, `normals` and `skins` (section-local node bytes and
/// weights summing to 255). Per triangle: `triangles`, `groups` (the source
/// part it came from) and `materials`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionEdit {
    pub section: usize,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub normals: Vec<[f32; 3]>,
    pub skins: Vec<Option<([u8; 4], [u8; 4])>>,
    /// The model's bones `skins` names by place, when an edit of the
    /// weights changed them. `None` is the section's own.
    pub node_map: Option<Vec<u8>>,
    pub triangles: Vec<[u32; 3]>,
    pub groups: Vec<u16>,
    pub materials: Vec<u16>,
}

/// `edit`'s index block and parts: one triangle list per source part and
/// material. A part keeps its source part's kind and flags (so a
/// transparent or undrawn part stays one); a new group takes the first
/// drawn part's.
fn edited_parts(source: &[Part], edit: &SectionEdit) -> Result<(Vec<u16>, Vec<Part>), String> {
    let vertices = edit.positions.len();
    if vertices > usize::from(u16::MAX) + 1 {
        return Err(format!("{vertices} vertices, more than a section's 65,536"));
    }
    let mut runs: Vec<((u16, u16), Vec<u16>)> = Vec::new();
    for (t, triangle) in edit.triangles.iter().enumerate() {
        let key = (
            edit.groups.get(t).copied().unwrap_or(0),
            edit.materials.get(t).copied().unwrap_or(u16::MAX),
        );
        let at = runs.iter().position(|r| r.0 == key).unwrap_or_else(|| {
            runs.push((key, Vec::new()));
            runs.len() - 1
        });
        for &v in triangle {
            if v as usize >= vertices {
                return Err(format!("a triangle names vertex {v} of {vertices}"));
            }
            runs[at].1.push(v as u16);
        }
    }
    let mut indices = Vec::new();
    let mut parts = Vec::with_capacity(runs.len());
    let long = || "more than 65,535 triangle indices".to_owned();
    for ((group, material), run) in runs {
        let template = source
            .get(usize::from(group))
            .or_else(|| source.iter().find(|p| p.is_drawn()))
            .ok_or("the section has no drawn part")?;
        parts.push(Part {
            flags: template.flags | PART_FLAG_TRIANGLE_LIST,
            material,
            first_index: u16::try_from(indices.len()).map_err(|_| long())?,
            index_count: u16::try_from(run.len()).map_err(|_| long())?,
            first_subpart: 0,
            subpart_count: 0,
            ..template.clone()
        });
        indices.extend(run);
    }
    Ok((indices, parts))
}

/// `original` with `edit`'s vertices and triangles. A stream the section
/// does not have stays absent.
fn edited_section(original: &Section, edit: &SectionEdit) -> Result<Section, String> {
    let (indices, parts) = edited_parts(&original.geometry.parts, edit)?;
    let mut out = original.clone();
    out.geometry.indices = indices;
    out.geometry.parts = parts;
    let had = &original.vertices;
    let v = &mut out.vertices;
    v.positions = edit.positions.clone();
    v.texcoords = if had.texcoords.is_empty() { Vec::new() } else { edit.uvs.clone() };
    v.normals = if had.normals.is_empty() { Vec::new() } else { edit.normals.clone() };
    v.binormals.clear();
    v.tangents.clear();
    v.lightmap_texcoords.clear();
    if let Some((nodes, weights)) = edited_skins(!had.node_indices.is_empty(), edit) {
        (v.node_indices, v.node_weights) = (nodes, weights);
    }
    if let Some(map) = &edit.node_map {
        out.node_map.clone_from(map);
    }
    Ok(out)
}

/// The bones and weights of `edit`'s vertices. `None` for a section that
/// follows one bone whole (`weighed` is false) and was given no weights.
fn edited_skins(weighed: bool, edit: &SectionEdit) -> Option<(Vec<[u8; 4]>, Vec<[f32; 4]>)> {
    let skin = |i: usize| edit.skins.get(i).copied().flatten();
    (weighed || edit.node_map.is_some()).then(|| {
        (0..edit.positions.len())
            .map(|i| skin(i).map_or(([0; 4], [1.0, 0.0, 0.0, 0.0]), |(nodes, w)| (nodes, w.map(|w| f32::from(w) / 255.0))))
            .unzip()
    })
}

/// A render model read once so its permutations can be swapped live
/// (docs/apps/studio/model-tab.md): the geometry, and the base maps
/// decoded so far by material.
pub struct Pickable {
    pub mode: TagId,
    geo: RenderModelGeometry,
    decoded: HashMap<u16, Option<(Image, f32)>>,
    /// The sections drawn in place of the map's ([`Self::set_edits`]).
    edited: Vec<(usize, Section)>,
}

impl Pickable {
    pub fn read<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, mode: TagId) -> Result<Self, String> {
        let geo = RenderModelGeometry::read(map, mode, &mut Files(files)).map_err(|e| e.to_string())?;
        Ok(Self {
            mode,
            geo,
            decoded: HashMap::new(),
            edited: Vec::new(),
        })
    }

    /// The render model's section count.
    pub fn sections(&self) -> usize {
        self.geo.sections.len()
    }

    /// Reads the pictures again from the next [`Self::piece`] on: the files
    /// they were read from were not all here.
    pub fn forget_decoded(&mut self) {
        self.decoded.clear();
    }

    /// Draw `edits` in place of the map's sections from the next
    /// [`Self::piece`] on; an empty list draws the map's again. A section
    /// that cannot be drawn edited keeps the map's, and its reason is
    /// returned. Decoded base maps are kept.
    pub fn set_edits(&mut self, edits: &[SectionEdit]) -> Vec<String> {
        self.edited.clear();
        let mut refused = Vec::new();
        for edit in edits {
            let made = match self.geo.sections.get(edit.section) {
                Some(s) => edited_section(s, edit),
                None => Err("the model has no such section".to_owned()),
            };
            match made {
                Ok(s) => self.edited.push((edit.section, s)),
                Err(why) => refused.push(format!("section {} shows the saved geometry: {why}", edit.section)),
            }
        }
        refused
    }

    /// The render model's regions and their permutations.
    pub fn regions(&self) -> Vec<ModelRegion> {
        self.geo
            .regions
            .iter()
            .enumerate()
            .map(|(i, r)| ModelRegion {
                name: r.name.clone().unwrap_or_else(|| format!("region {i}")),
                permutations: r
                    .permutations
                    .iter()
                    .enumerate()
                    .map(|(k, p)| p.name.clone().unwrap_or_else(|| format!("permutation {k}")))
                    .collect(),
            })
            .collect()
    }

    /// The render model's node count.
    pub fn nodes(&self) -> usize {
        self.geo.nodes.len()
    }

    /// The model with one permutation per region: `(region, Some(name))`
    /// draws that permutation, `(region, None)` leaves the region out, and
    /// a region `picks` does not name draws its first permutation, as the
    /// game draws a region its variant does not list
    /// ([`model_load::pick_permutations`]). `key` is the object the
    /// piece is drawn as. A name the model lacks is refused by name.
    pub fn piece<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        key: TagId,
        picks: &[(String, Option<String>)],
    ) -> Result<Piece, String> {
        for (i, section) in &mut self.edited {
            std::mem::swap(&mut self.geo.sections[*i], section);
        }
        let built = picked_model(&mut self.geo, picks);
        for (i, section) in &mut self.edited {
            std::mem::swap(&mut self.geo.sections[*i], section);
        }
        let built = built?;
        let mut piece = finish_cached(map, files, key, self.mode, built.model, &self.geo, &mut self.decoded)?;
        piece.picked = picks
            .iter()
            .filter_map(|(region, p)| Some((region.clone(), p.clone()?)))
            .collect();
        piece.left_off = picks.iter().filter(|(_, p)| p.is_none()).map(|(region, _)| region.clone()).collect();
        Ok(piece)
    }
}

/// The model `picks` choose of `geo`, as [`Pickable::piece`] reads them.
/// The geometry is as it was after.
pub fn picked_model(
    geo: &mut RenderModelGeometry,
    picks: &[(String, Option<String>)],
) -> Result<model_load::DefaultModel, String> {
    let named = |r: &tags::model::Region, i: usize, want: &str| {
        r.name.as_deref().map_or_else(|| format!("region {i}") == want, |n| n == want)
    };
    // A hidden region's permutations name no section while the model
    // builds, then get their sections back.
    let mut kept = Vec::new();
    for (i, r) in geo.regions.iter_mut().enumerate() {
        if picks.iter().any(|(region, p)| p.is_none() && named(&*r, i, region)) {
            for (k, p) in r.permutations.iter_mut().enumerate() {
                kept.push((i, k, std::mem::take(&mut p.lod_sections)));
            }
        }
    }
    let variant: Vec<VariantRegion<'_>> = picks
        .iter()
        .filter_map(|(region, p)| {
            Some(VariantRegion {
                name: Some(region.as_str()),
                permutations: vec![Some(p.as_deref()?)],
            })
        })
        .collect();
    let built = model_load::variant_model_any(geo, &variant).map_err(|e| e.to_string());
    for (i, k, lods) in kept {
        geo.regions[i].permutations[k].lod_sections = lods;
    }
    built
}

/// Base texels are encoded for display. Give saturated colours some credit
/// for their strongest channel. An opaque shader can use alpha for gloss.
fn base_value(image: &Image) -> f32 {
    let count = (image.rgba.len() / 4).max(1);
    let stride = (count / 2048).max(1);
    let (sum, samples) = image.rgba.as_chunks::<4>().0.iter().step_by(stride).fold((0.0, 0), |(sum, n), &[r, g, b, _]| {
        let peak = f32::from(r.max(g).max(b));
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        (sum + (0.55 * peak + 0.45 * luma) / 255.0, n + 1)
    });
    sum / samples.max(1) as f32
}

/// The least mean brightness (0..1) a preview's base map is lifted to. The
/// preview renderer is unlit (flat base maps), so a dark map (a black
/// rifle) would vanish on the dark well; this stands for the 0.40 ambient
/// the well's lighting asks for.
const LIFT_FLOOR: f32 = 0.40;
/// The most a base map is lifted by.
const LIFT_MAX: f32 = 4.0;

/// `image` with its colour scaled up when its mean brightness is under
/// [`LIFT_FLOOR`]; alpha is kept. Unchanged otherwise.
fn lift_dark(image: Image) -> Image {
    let rgba = &image.rgba;
    let (mut sum, mut n) = (0.0f64, 0u64);
    for p in rgba.chunks_exact(4).step_by(7) {
        if p[3] > 8 {
            sum += (0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])) / 255.0;
            n += 1;
        }
    }
    if n == 0 {
        return image;
    }
    let mean = (sum / n as f64) as f32;
    if mean >= LIFT_FLOOR {
        return image;
    }
    let gain = (LIFT_FLOOR / mean.max(1e-3)).min(LIFT_MAX);
    let scale = |bytes: &[u8]| -> Vec<u8> {
        bytes
            .chunks_exact(4)
            .flat_map(|p| {
                let c = |v: u8| (f32::from(v) * gain).round().min(255.0) as u8;
                [c(p[0]), c(p[1]), c(p[2]), p[3]]
            })
            .collect()
    };
    Image::from_rgba(image.width, image.height, scale(rgba), image.mips.iter().map(|m| scale(m)).collect())
}

/// What a model with nothing to draw says.
pub const NOTHING_TO_DRAW: &str = "This model has no parts the preview can draw.";

/// A surface whose diffuse map is named for a mask packed into its alpha
/// can have no diffuse candidate by name. Resolve the first LOD's stage
/// zero, ignoring engine defaults and palettised normal maps, as Live's
/// model exporter does in `live_basemap::base_map`.
fn bound_base_map<R: Read + Seek>(
    map: &mut Map<R>, library: &mut tags_material::ShaderLibrary, shader: TagId,
) -> Option<(TagId, usize)> {
    let material = library.material(shader, None).ok()?;
    material.layers.iter().filter(|l| l.lod == 0)
        .flat_map(|l| &l.passes)
        .filter_map(|p| p.implementations.first()?.textures[0])
        .find_map(|stage| {
            let tags_material::TextureSource::Bitmap { bitmap, image, .. } = stage.source else {
                return None;
            };
            let name = map.tag(bitmap).ok()?.name.as_deref()?;
            if name.split('\\').any(|p| p == "default_bitmaps" || p == "rasterizer") {
                return None;
            }
            let frame = image as usize;
            let surface = tags::Image::read(map, bitmap, frame).ok()?;
            (surface.format != tags::PixelFormat::P8Bump).then_some((bitmap, frame))
        })
}

/// The bitmap that gives the surface of shader `shader` its colour, and
/// which of its images: what a [`Piece`] is drawn with.
pub fn base_map_of<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Option<(TagId, usize)> {
    if let Some(id) = load::base_map(map, shader) {
        return Some((id, 0));
    }
    let mut library = tags_material::ShaderLibrary::read(map).ok()?;
    bound_base_map(map, &mut library, shader)
}

/// What the preview reads of a material's shader to judge whether its
/// surface is see-through: the template it is built from, and the first
/// pass of its first level of detail's `ALPHABLENDENABLE`, `SRCBLEND` and
/// `DESTBLEND` (Xbox `D3DBLEND` values).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShaderFacts {
    /// The shader template's (`stem`) tag path.
    pub template: Option<String>,
    /// The first pass's blend states, `None` when the material does not
    /// resolve or has no pass.
    pub first_pass: Option<FirstPass>,
    /// Why the material did not resolve.
    pub error: Option<String>,
}

/// One pass's blend states, each `None` when the pass does not set it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FirstPass {
    pub alpha_blend: Option<u32>,
    pub src: Option<u32>,
    pub dst: Option<u32>,
}

impl ShaderFacts {
    /// The facts of `shader` (a `shad` tag).
    fn read<R: Read + Seek>(map: &mut Map<R>, lib: &mut tags_material::ShaderLibrary, shader: TagId) -> Self {
        let template = lib.shader(shader).ok().map(|s| s.template.id).and_then(|t| map.tag(t).ok()?.name.clone());
        match lib.material(shader, None) {
            Ok(m) => Self { template, first_pass: first_pass(&m), error: None },
            Err(e) => Self { template, first_pass: None, error: Some(e.to_string()) },
        }
    }

    /// Whether the surface is laid down over what is behind it: its first
    /// pass blends it ([`blends`]), or its template is a transparent one
    /// ([`transparent_template`]) whatever its first pass does.
    pub fn see_through(&self) -> bool {
        self.first_pass.is_some_and(|p| blends(p.alpha_blend, p.src, p.dst))
            || self.template.as_deref().is_some_and(transparent_template)
    }
}

/// A resolved material's first pass of its first level of detail. An
/// opaque surface's first pass writes without blending; its later passes
/// (a self-illumination glow, a decal) blend over it and keep it opaque.
fn first_pass(material: &tags_material::Material) -> Option<FirstPass> {
    let imp = material
        .layers
        .iter()
        .filter(|l| l.lod == 0)
        .flat_map(|l| &l.passes)
        .find_map(|p| p.implementations.first())?;
    let state = |name: &str| {
        imp.render_states.iter().rev().find(|r| tags::shader::render_state_name(r.state) == Some(name)).map(|r| r.value)
    };
    Some(FirstPass { alpha_blend: state("ALPHABLENDENABLE"), src: state("SRCBLEND"), dst: state("DESTBLEND") })
}

/// Whether a shader template (`stem`) is one of the transparent kind:
/// filed under `shaders\shader_templates\transparent\` (a plasma shield,
/// a particle, glass), whatever its first pass does.
fn transparent_template(name: &str) -> bool {
    name.split(['\\', '/']).any(|part| part.eq_ignore_ascii_case("transparent"))
}

/// Whether one pass's `ALPHABLENDENABLE`, `SRCBLEND` and `DESTBLEND` lay
/// its surface over what is behind it: blending on, additive (`ONE` or
/// `SRCALPHA` onto `ONE`) or alpha (`SRCALPHA` onto `INVSRCALPHA`).
fn blends(enable: Option<u32>, src: Option<u32>, dst: Option<u32>) -> bool {
    const ONE: u32 = 1;
    const SRCALPHA: u32 = 0x302;
    const INVSRCALPHA: u32 = 0x303;
    enable == Some(1) && matches!((src, dst), (Some(ONE | SRCALPHA), Some(ONE)) | (Some(SRCALPHA), Some(INVSRCALPHA)))
}

/// An Xbox `D3DBLEND` value's name (`SRCALPHA`), `None` for one it does
/// not know.
pub fn blend_name(value: u32) -> Option<&'static str> {
    Some(match value {
        0 => "ZERO",
        1 => "ONE",
        0x300 => "SRCCOLOR",
        0x301 => "INVSRCCOLOR",
        0x302 => "SRCALPHA",
        0x303 => "INVSRCALPHA",
        0x304 => "DESTALPHA",
        0x305 => "INVDESTALPHA",
        0x306 => "DESTCOLOR",
        0x307 => "INVDESTCOLOR",
        0x308 => "SRCALPHASAT",
        0x8001 => "CONSTANTCOLOR",
        0x8002 => "INVCONSTANTCOLOR",
        0x8003 => "CONSTANTALPHA",
        0x8004 => "INVCONSTANTALPHA",
        _ => return None,
    })
}

/// How the preview draws a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartView {
    /// Drawn solid.
    Opaque,
    /// One the geometry marks transparent: left out.
    Transparent,
    /// One whose shader is see-through ([`ShaderFacts::see_through`]):
    /// left out.
    SeeThrough,
}

impl PartView {
    pub fn name(self) -> &'static str {
        match self {
            PartView::Opaque => "opaque",
            PartView::Transparent => "transparent",
            PartView::SeeThrough => "see_through",
        }
    }
}

/// One drawn part of a render model's section, with its material's shader
/// and what the preview makes of it (`model.parts`).
#[derive(Clone, Debug, PartialEq)]
pub struct PartRow {
    pub region: Option<String>,
    pub permutation: Option<String>,
    /// The permutation's highest-detail section, and the part in it.
    pub section: usize,
    pub part: usize,
    /// The part's kind (`tags::geometry::Part::kind`; 4 transparent).
    pub kind: u16,
    pub index_count: u16,
    /// The render model's material, and its shader's tag and path.
    pub material: u16,
    pub shader: Option<TagId>,
    pub shader_name: Option<String>,
    pub facts: ShaderFacts,
    pub view: PartView,
}

/// Every drawn part of the render model `mode`, each region's every
/// permutation (its highest-detail section), with its shader's facts and
/// how the preview draws it.
pub fn parts<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, mode: TagId) -> Result<Vec<PartRow>, String> {
    let geo = RenderModelGeometry::read(map, mode, &mut Files(files)).map_err(|e| e.to_string())?;
    let mut lib = tags_material::ShaderLibrary::read(map).map_err(|e| format!("the shaders do not read: {e}"));
    let mut facts: HashMap<u16, (Option<TagId>, Option<String>, ShaderFacts)> = HashMap::new();
    let mut out = Vec::new();
    for region in &geo.regions {
        for perm in &region.permutations {
            let Some(section) = perm.best_section() else { continue };
            let Some(s) = geo.sections.get(section) else { continue };
            for (i, part) in s.geometry.parts.iter().enumerate().filter(|(_, p)| p.is_drawn()) {
                let (shader, shader_name, f) = facts
                    .entry(part.material)
                    .or_insert_with(|| {
                        let Some(shader) = geo.materials.get(usize::from(part.material)).map(|m| m.shader.id) else {
                            return (None, None, ShaderFacts { error: Some("no such material".into()), ..ShaderFacts::default() });
                        };
                        let name = map.tag(shader).ok().and_then(|t| t.name.clone());
                        let f = match lib.as_mut() {
                            Ok(lib) => ShaderFacts::read(map, lib, shader),
                            Err(e) => ShaderFacts { error: Some(e.clone()), ..ShaderFacts::default() },
                        };
                        (Some(shader), name, f)
                    })
                    .clone();
                let view = if part.kind == load::PART_TRANSPARENT {
                    PartView::Transparent
                } else if f.see_through() {
                    PartView::SeeThrough
                } else {
                    PartView::Opaque
                };
                out.push(PartRow {
                    region: region.name.clone(),
                    permutation: perm.name.clone(),
                    section,
                    part: i,
                    kind: part.kind,
                    index_count: part.index_count,
                    material: part.material,
                    shader,
                    shader_name,
                    facts: f,
                    view,
                });
            }
        }
    }
    Ok(out)
}

fn finish<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    key: TagId,
    mode: TagId,
    model: Model,
    geo: &RenderModelGeometry,
) -> Result<Piece, String> {
    finish_cached(map, files, key, mode, model, geo, &mut HashMap::new())
}

/// [`finish`] with the base maps decoded so far by material (`None`: the
/// material has none the preview decodes), so a permutation swap
/// ([`Pickable::piece`]) decodes only the materials it adds.
fn finish_cached<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    key: TagId,
    mode: TagId,
    mut model: Model,
    geo: &RenderModelGeometry,
    decoded: &mut HashMap<u16, Option<(Image, f32)>>,
) -> Result<Piece, String> {
    if model.draws.is_empty() && model.transparents.is_empty() {
        return Err(NOTHING_TO_DRAW.into());
    }
    let mut library = None;
    // A part the geometry calls opaque whose shader blends its surface over
    // what is behind it (a shield, a glow, a light's lens), or whose
    // template is a transparent one, joins the transparents: drawn solid,
    // its texture's black or bright ground would stand as a slab.
    let mut blended: HashMap<u16, bool> = HashMap::new();
    let mut see_through = |m: u16| {
        *blended.entry(m).or_insert_with(|| {
            let Some(material) = geo.materials.get(usize::from(m)) else { return false };
            let shader = material.shader.id;
            let Some(lib) = library.get_or_insert_with(|| tags_material::ShaderLibrary::read(map).ok()).as_mut() else {
                return false;
            };
            ShaderFacts::read(map, lib, shader).see_through()
        })
    };
    let (kept, moved): (Vec<ModelDraw>, Vec<ModelDraw>) = model.draws.drain(..).partition(|d| !see_through(d.material));
    model.draws = kept;
    model.transparents.extend(moved);
    model.transparents.sort_by_key(|d| (d.material, d.first_index));
    // A model of transparent and alpha-tested sections only draws them as
    // its picture: its first draws are the opaque ones, none here.
    if model.draws.is_empty() {
        model.draws = std::mem::take(&mut model.transparents);
    }
    let mut base = HashMap::new();
    let mut values = HashMap::new();
    let mut untextured = Vec::new();
    for m in model.materials() {
        let picture = match decoded.get(&m) {
            Some(known) => known.clone(),
            None => {
                let picture = geo.materials.get(usize::from(m)).and_then(|material| {
                    let shader = material.shader.id;
                    let surface = load::base_map(map, shader).map(|id| (id, 0)).or_else(|| {
                        let lib = library.get_or_insert_with(|| tags_material::ShaderLibrary::read(map).ok());
                        bound_base_map(map, lib.as_mut()?, shader)
                    })?;
                    load::decode_image(map, files, surface.0, surface.1)
                });
                let picture = picture.map(|image| {
                    let value = base_value(&image);
                    (lift_dark(image), value)
                });
                decoded.insert(m, picture.clone());
                picture
            }
        };
        let image = match picture {
            Some((image, value)) => {
                values.insert(m, value);
                image
            }
            None => {
                untextured.push(m);
                Image::solid(UNTEXTURED)
            }
        };
        base.insert(m, image);
    }
    Ok(Piece {
        model: NativeModel {
            object: key,
            model,
            base,
            base_value: values,
        },
        mode,
        untextured,
        picked: Vec::new(),
        left_off: Vec::new(),
        node_names: geo.nodes.iter().map(|n| n.name.clone()).collect(),
        skeleton: geo
            .nodes
            .iter()
            .map(|n| SkeletonNode {
                parent: n.wire.parent_index,
                translation: n.wire.translation,
                rotation: n.wire.orientation,
                // The mode node stores no default scale (the words at
                // `+0x28` are its inverse rest frame), so the channel's
                // default is 1.
                scale: 1.0,
            })
            .collect(),
    })
}

/// The base maps of `piece`'s see-through parts, by material. [`object`]
/// leaves them out of what it draws solid; a picture that cuts leaves out by
/// their alpha asks for them here.
pub fn see_through_maps<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    piece: &Piece,
) -> Result<HashMap<u16, Image>, String> {
    let wanted = piece.model.model.transparent_materials();
    if wanted.is_empty() {
        return Ok(HashMap::new());
    }
    let geo = RenderModelGeometry::read(map, piece.mode, &mut Files(files)).map_err(|e| e.to_string())?;
    let mut maps = HashMap::new();
    for m in wanted {
        let Some(material) = geo.materials.get(usize::from(m)) else { continue };
        let base = load::base_map(map, material.shader.id);
        if let Some(image) = base.and_then(|id| load::decode_first(map, files, id)) {
            maps.insert(m, lift_dark(image));
        }
    }
    Ok(maps)
}

/// One marker of a render model.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelMarker {
    pub name: String,
    pub node: usize,
    pub translation: [f32; 3],
    /// A unit quaternion, `[i, j, k, w]`.
    pub rotation: [f32; 4],
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn float(b: &[u8], at: usize) -> f32 {
    f32::from_bits(word(b, at))
}

/// The elements of the block whose count and pointer are at `b[at..]`.
fn block<'a>(ctx: &'a Context, b: &[u8], at: usize, size: usize) -> Result<&'a [u8], String> {
    let count = word(b, at) as usize;
    if count == 0 {
        return Ok(&[]);
    }
    ctx.meta
        .slice(word(b, at + 4), (count * size) as u64)
        .map_err(|e| e.to_string())
}

/// The markers of render model `mode`, every instance of every group, in
/// the tag's order.
pub fn markers(ctx: &Context, mode: TagId) -> Result<Vec<ModelMarker>, String> {
    let (address, size) = ctx
        .catalog
        .get(mode)
        .and_then(|t| t.location)
        .ok_or("the render model has no tag data")?;
    if (size as usize) < MARKER_GROUPS + 8 {
        return Err("the render model is too short for its marker groups".into());
    }
    let root = ctx
        .meta
        .slice(address, u64::from(size))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for g in block(ctx, root, MARKER_GROUPS, GROUP_SIZE)?.chunks_exact(GROUP_SIZE) {
        let name = StringId(word(g, 0))
            .resolve(&ctx.catalog.strings)
            .ok()
            .flatten()
            .unwrap_or_default()
            .to_owned();
        for m in block(ctx, g, 4, MARKER_SIZE)?.chunks_exact(MARKER_SIZE) {
            out.push(ModelMarker {
                name: name.clone(),
                node: usize::from(m[2]),
                translation: [float(m, 4), float(m, 8), float(m, 12)],
                rotation: [float(m, 0x10), float(m, 0x14), float(m, 0x18), float(m, 0x1c)],
            });
        }
    }
    Ok(out)
}

/// A unit quaternion `[i, j, k, w]` as forward, left and up axes.
fn axes(q: [f32; 4]) -> [[f32; 3]; 3] {
    let [x, y, z, w] = q;
    let n = (x * x + y * y + z * z + w * w).sqrt();
    if !n.is_finite() || n < 1e-6 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let (x, y, z, w) = (x / n, y / n, z / n, w / n);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y)],
        [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)],
        [2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

/// Where `marker` sits in `piece`'s model space in the rest pose: its
/// node's rest frame, then the marker's own translation and rotation.
pub fn marker_frame(piece: &Piece, marker: &ModelMarker) -> NodeMatrix {
    let node = piece
        .model
        .model
        .inverse_binds
        .get(marker.node)
        .map_or(NodeMatrix::IDENTITY, invert);
    marker_at(&node, marker)
}

/// Where `marker` sits when its node is at `node`.
pub fn marker_at(node: &NodeMatrix, marker: &ModelMarker) -> NodeMatrix {
    let [forward, left, up] = axes(marker.rotation);
    node.compose(&NodeMatrix {
        scale: 1.0,
        forward,
        left,
        up,
        position: marker.translation,
    })
}

/// Where `marker` sits under a pose: its node's posed matrix (`nodes`, in
/// model node order, as [`super::posed_nodes`] gives them), then the
/// marker's own translation and rotation. With the rest pose's nodes
/// ([`super::rest_nodes`] at identity) it is [`marker_frame`].
pub fn posed_marker_frame(marker: &ModelMarker, nodes: &[NodeMatrix]) -> NodeMatrix {
    let node = nodes.get(marker.node).copied().unwrap_or(NodeMatrix::IDENTITY);
    let [forward, left, up] = axes(marker.rotation);
    node.compose(&NodeMatrix {
        scale: 1.0,
        forward,
        left,
        up,
        position: marker.translation,
    })
}

/// The bounds of the pieces as placed.
pub fn placed_bounds(pieces: &[(&Piece, NodeMatrix)]) -> Option<([f32; 3], [f32; 3])> {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    let mut any = false;
    for (piece, at) in pieces {
        let Some((min, max)) = piece.bounds() else {
            continue;
        };
        for corner in 0..8 {
            let c = [
                if corner & 1 == 0 { min[0] } else { max[0] },
                if corner & 2 == 0 { min[1] } else { max[1] },
                if corner & 4 == 0 { min[2] } else { max[2] },
            ];
            let p = at.point(c);
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
            any = true;
        }
    }
    any.then_some((lo, hi))
}

/// An orbit camera at `yaw` and `pitch` (radians) that fits `bounds` in
/// its view.
pub fn framing(bounds: ([f32; 3], [f32; 3]), yaw: f32, pitch: f32) -> Camera {
    let (lo, hi) = bounds;
    let target: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
    let radius = (0..3)
        .map(|k| (hi[k] - lo[k]).powi(2))
        .sum::<f32>()
        .sqrt()
        .max(1e-3)
        * 0.5;
    let fov_y = 40f32.to_radians();
    let distance = radius / (fov_y * 0.5).sin() * 1.1;
    Camera {
        target,
        yaw,
        pitch,
        distance,
        fov_y,
        exact: None,
        ortho: None,
    }
}

/// [`framing`], then drawn back or in until the bounds' corners reach
/// `fill` (0..1) of the picture's half-width or half-height at `size`,
/// whichever they reach first: a model fills 80 % of a wide well's height.
pub fn framing_fill(bounds: ([f32; 3], [f32; 3]), yaw: f32, pitch: f32, size: [u32; 2], fill: f32) -> Camera {
    let mut camera = framing(bounds, yaw, pitch);
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    let (lo, hi) = bounds;
    let corners: Vec<[f32; 3]> = (0..8)
        .map(|k| std::array::from_fn(|a| if k >> a & 1 == 1 { hi[a] } else { lo[a] }))
        .collect();
    for _ in 0..8 {
        let mut extent = 0.0f32;
        for &p in &corners {
            match camera.project(p, aspect) {
                Some([u, v]) => extent = extent.max((2.0 * u - 1.0).abs()).max((2.0 * v - 1.0).abs()),
                None => extent = extent.max(4.0),
            }
        }
        if extent <= 1e-4 {
            break;
        }
        camera.distance = (camera.distance * extent / fill).max(1e-3);
    }
    camera
}

/// Which ways [`reach`] looks for the points of a model that stand out.
const WAYS: usize = 128;

/// The points of a model that stand out furthest, each way: enough to know
/// how much of a picture it takes from anywhere, without all its points.
pub fn reach(points: impl IntoIterator<Item = [f32; 3]>) -> Vec<[f32; 3]> {
    // Ways spread evenly over a ball, a turn of the golden angle apart.
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let ways: Vec<[f32; 3]> = (0..WAYS)
        .map(|n| {
            let z = 1.0 - (2 * n + 1) as f32 / WAYS as f32;
            let (sin, cos) = (golden * n as f32).sin_cos();
            let round = (1.0 - z * z).sqrt();
            [round * cos, round * sin, z]
        })
        .collect();
    let mut furthest = vec![(f32::MIN, [0.0; 3]); WAYS];
    for p in points {
        if !p.iter().all(|v| v.is_finite()) {
            continue;
        }
        for (way, best) in ways.iter().zip(&mut furthest) {
            let far = way[0] * p[0] + way[1] * p[1] + way[2] * p[2];
            if far > best.0 {
                *best = (far, p);
            }
        }
    }
    let mut out: Vec<[f32; 3]> = furthest.into_iter().filter(|(far, _)| *far > f32::MIN).map(|(_, p)| p).collect();
    out.sort_by(|a, b| a.iter().zip(b).map(|(a, b)| a.total_cmp(b)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
    out.dedup();
    out
}

/// An orbit camera at `yaw` and `pitch` that puts what reaches to `points`
/// in the middle of a picture of `size` and fills `fill` (0..1) of its
/// width or its height, whichever is full first. [`framing_fill`] goes by
/// the corners of a box, which a model seldom reaches.
pub fn framing_reach(bounds: ([f32; 3], [f32; 3]), points: &[[f32; 3]], yaw: f32, pitch: f32, size: [u32; 2], fill: f32) -> Camera {
    let mut camera = framing(bounds, yaw, pitch);
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    let [_, right, up] = camera.basis();
    for _ in 0..12 {
        let mut lo = [f32::MAX; 2];
        let mut hi = [f32::MIN; 2];
        let mut behind = false;
        for &p in points {
            match camera.project(p, aspect) {
                Some(uv) => {
                    lo = [0, 1].map(|k| lo[k].min(uv[k]));
                    hi = [0, 1].map(|k| hi[k].max(uv[k]));
                }
                None => behind = true,
            }
        }
        if behind {
            camera.distance *= 2.0;
            continue;
        }
        let extent = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        if extent <= 1e-4 {
            break;
        }
        // How much of the model's space the picture is high there.
        let high = 2.0 * camera.distance * (camera.fov_y * 0.5).tan();
        let across = ((lo[0] + hi[0]) * 0.5 - 0.5) * high * aspect;
        let above = (0.5 - (lo[1] + hi[1]) * 0.5) * high;
        camera.target = std::array::from_fn(|k| camera.target[k] + right[k] * across + up[k] * above);
        camera.distance = (camera.distance * extent / fill).max(1e-3);
    }
    camera
}

/// The camera that shows the whole of `shape` (its box `bounds`) turned to
/// `[yaw, pitch]` in a picture of `size`, filling `fill` of the nearer side.
/// A ball is measured by its outline. Anything else is seen from as far as
/// its widest turn needs, so it keeps its size while it is turned.
pub fn framing_whole(shape: Shape, bounds: ([f32; 3], [f32; 3]), [yaw, pitch]: [f32; 2], size: [u32; 2], fill: f32) -> Camera {
    let mut camera = framing(bounds, yaw, pitch);
    if shape == Shape::Sphere {
        let radius = (bounds.1[2] - bounds.0[2]) * 0.5;
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        let half = ((camera.fov_y * 0.5).tan() * aspect.min(1.0) * fill).atan();
        camera.distance = (radius / half.sin().max(1e-3)).max(1e-3);
        return camera;
    }
    const TURNS: usize = 8;
    let level = shape.view().1;
    camera.distance = (0..TURNS)
        .map(|n| std::f32::consts::TAU * n as f32 / TURNS as f32)
        .map(|yaw| framing_fill(bounds, yaw, level, size, fill).distance)
        .fold(1e-3, f32::max);
    camera
}

/// The first-person camera: the eye at the first-person models' origin,
/// looking along their +x with +z up, at the game's default horizontal
/// field of view `fov_x` (radians) for a `size` picture.
pub fn first_person_camera(fov_x: f32, [width, height]: [u32; 2]) -> Camera {
    let aspect = width.max(1) as f32 / height.max(1) as f32;
    let fov_y = 2.0 * ((fov_x * 0.5).tan() / aspect).atan();
    Camera {
        target: [1.0, 0.0, 0.0],
        yaw: std::f32::consts::PI,
        pitch: 0.0,
        distance: 1.0,
        fov_y,
        exact: Some(Exact {
            eye: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            near: 0.01,
            far: 100.0,
        }),
        ortho: None,
    }
}

/// The clear of a preview shown in Studio's tag well, sRGB-encoded: the
/// well's own colour (`theme::INPUT`, 29 27 26), so the picture has no
/// band of another colour around it at any aspect.
pub const WELL_BACKGROUND: [f64; 3] = [29.0 / 255.0, 27.0 / 255.0, 26.0 / 255.0];

/// Draws `pieces`, each placed by its node matrix, seen by `camera`, over
/// `background` (sRGB-encoded), into a new `size` texture in the format
/// the viewport's native passes write (`render::UI_FORMAT`, RGBA8),
/// readable by a copy. `lit` false draws base colours alone
/// ([`DebugMode::Flat`]).
pub fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pieces: &[(&Piece, NodeMatrix)],
    camera: &Camera,
    size: [u32; 2],
    background: [f64; 3],
    lit: bool,
) -> wgpu::Texture {
    let models = models_of(pieces.iter().map(|(p, _)| *p));
    let markers: Vec<Marker> = pieces
        .iter()
        .enumerate()
        .map(|(index, (p, at))| Marker {
            block: BlockKind::Scenery,
            index,
            position: at.position,
            axes: [at.forward, at.left, at.up],
            scale: at.scale,
            object: Some(p.model.object),
        })
        .collect();
    let mut objects = NativeObjects::new(device, queue, &models);
    objects.gpu.debug_mode = Some(light_mode(lit));
    objects.place(&models, &markers, &[]);
    draw(device, queue, objects, camera, size, background).0
}

/// A posed model to draw: its piece, the node matrices in place of the
/// rest pose (as [`super::posed_nodes`] builds them), and the sphere the
/// posed vertices lie in, for culling.
pub struct Posed<'a> {
    pub piece: &'a Piece,
    pub nodes: &'a [NodeMatrix],
    pub sphere: ([f32; 3], f32),
}

/// Draws `posed` models with their own node matrices (a sampled pose in
/// place of the rest pose), as [`render`] draws pieces placed in theirs:
/// same camera, background, texture format, copy readability and `lit`.
pub fn render_posed(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    posed: &[Posed<'_>],
    camera: &Camera,
    size: [u32; 2],
    background: [f64; 3],
    lit: bool,
) -> wgpu::Texture {
    render_posed_targets(device, queue, posed, camera, size, background, lit).0
}

/// Colour and depth for callers that composite a stage behind the models.
pub fn render_posed_targets(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    posed: &[Posed<'_>],
    camera: &Camera,
    size: [u32; 2],
    background: [f64; 3],
    lit: bool,
) -> (wgpu::Texture, wgpu::Texture) {
    let models = models_of(posed.iter().map(|p| p.piece));
    let mut objects = NativeObjects::new(device, queue, &models);
    objects.gpu.debug_mode = Some(light_mode(lit));
    objects.place_posed(posed.iter().map(|p| (&p.piece.model.object, p.nodes, p.sphere)));
    draw(device, queue, objects, camera, size, background)
}

/// How a preview draws its models: with its light, or not lit. Its own, so
/// the debug view of a frame drawn beside it never reaches it.
fn light_mode(lit: bool) -> DebugMode {
    if lit { DebugMode::Lit } else { DebugMode::Flat }
}

/// The models of `pieces`, each one once, shared.
fn models_of<'a>(pieces: impl IntoIterator<Item = &'a Piece>) -> NativeModels {
    NativeModels {
        models: pieces
            .into_iter()
            .map(|p| (p.model.object, Arc::new(p.model.clone())))
            .collect(),
        errors: Vec::new(),
    }
}

/// One actor and one output surface. Keep both resident across mouth
/// samples so scrubbing never re-uploads a mesh or reads a frame back.
pub struct Portrait {
    objects: NativeObjects,
    actor: TagId,
    color: wgpu::Texture,
    depth: wgpu::Texture,
}

impl Portrait {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, piece: &Piece, size: [u32; 2]) -> Self {
        let models = models_of([piece]);
        let mut objects = NativeObjects::new(device, queue, &models);
        // World debug visualizations must not change Sound's inspection light.
        objects.gpu.debug_mode = Some(DebugMode::Lit);
        objects.gpu.lighting.ambient = [0.53; 3];
        objects.gpu.lighting.diffuse = 0.65;
        let (color, depth) = preview_targets(device, size);
        Self {
            objects,
            actor: piece.model.object,
            color,
            depth,
        }
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.color
    }

    pub fn depth(&self) -> &wgpu::Texture {
        &self.depth
    }

    /// Whether the next picture shows light: false is base colours alone.
    pub fn set_lit(&mut self, lit: bool) {
        self.objects.gpu.debug_mode = Some(light_mode(lit));
    }

    /// The key light follows the camera as the author orbits the face.
    pub fn render(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, nodes: &[NodeMatrix],
        sphere: ([f32; 3], f32), camera: &Camera, key: [f32; 3], background: [f64; 3],
    ) {
        self.objects.gpu.lighting.direction = key;
        self.objects.place_posed([(&self.actor, nodes, sphere)]);
        self.objects.render(
            device, queue, &self.color.create_view(&Default::default()), crate::render::UI_FORMAT,
            &self.depth.create_view(&Default::default()), crate::render::DEPTH_FORMAT, [self.color.width(), self.color.height()],
            camera, Clear::all(background),
        );
    }
}

/// Where one of a [`Ghost`]'s models stands: which of its pieces, and the
/// matrix that places it.
pub type Standing = (usize, NodeMatrix);

/// One of a [`Ghost`]'s models with its bones where a pose has them: which
/// of its pieces, a matrix for each bone in the level, and the sphere that
/// holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Acting {
    pub piece: usize,
    pub nodes: Vec<NodeMatrix>,
    pub sphere: ([f32; 3], f32),
}

/// The light on a [`Ghost`]'s models.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lit {
    /// From all round.
    pub ambient: [f32; 3],
    /// Towards the one with a direction, and how strong it is. It is white.
    pub towards: [f32; 3],
    pub strength: f32,
}

impl Lit {
    /// By which a thing is seen well wherever it is.
    pub const PLAIN: Self = Self { ambient: [0.53; 3], towards: Shade::DEFAULT.direction, strength: 0.65 };
}

/// Models drawn over another picture of the level, seen by that picture's
/// camera: how a thing looks where it would stand, before it is placed. The
/// rest of the picture is clear. The models and the targets stay resident,
/// so a pointer that moves uploads nothing.
pub struct Ghost {
    objects: NativeObjects,
    models: NativeModels,
    color: wgpu::Texture,
    depth: wgpu::TextureView,
}

impl Ghost {
    /// Holds `pieces`, which [`Self::render`] names by their place in the
    /// list: two of different maps may share a tag's number.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, pieces: &[&Piece], size: [u32; 2]) -> Self {
        let numbered = pieces.iter().enumerate().map(|(n, piece)| {
            let object = TagId(n as u32);
            (object, Arc::new(NativeModel { object, ..piece.model.clone() }))
        });
        let models = NativeModels { models: numbered.collect(), errors: Vec::new() };
        let mut objects = NativeObjects::new(device, queue, &models);
        objects.gpu.debug_mode = Some(DebugMode::Lit);
        let (color, depth) = preview_targets(device, size);
        let mut ghost = Self { objects, models, color, depth: depth.create_view(&Default::default()) };
        ghost.light(None);
        ghost
    }

    /// Lights the next picture by `lit`, or plainly.
    pub fn light(&mut self, lit: Option<Lit>) {
        let Lit { ambient, towards, strength } = lit.unwrap_or(Lit::PLAIN);
        self.objects.gpu.lighting = Shade { ambient, direction: towards, diffuse: strength };
    }

    /// A new picture `size` pixels large. The old one's texture goes.
    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        let (color, depth) = preview_targets(device, size);
        (self.color, self.depth) = (color, depth.create_view(&Default::default()));
    }

    /// The picture: the models opaque, the rest clear.
    pub fn texture(&self) -> &wgpu::Texture {
        &self.color
    }

    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, standing: &[Standing], camera: &Camera) {
        let markers: Vec<Marker> = standing
            .iter()
            .enumerate()
            .map(|(index, (piece, at))| Marker {
                block: BlockKind::Scenery,
                index,
                position: at.position,
                axes: [at.forward, at.left, at.up],
                scale: at.scale,
                object: Some(TagId(*piece as u32)),
            })
            .collect();
        self.objects.place(&self.models, &markers, &[]);
        self.draw(device, queue, camera);
    }

    /// The same of people, each with its bones where `acting` has them.
    pub fn render_acting(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, acting: &[Acting], camera: &Camera) {
        let numbers: Vec<TagId> = acting.iter().map(|a| TagId(a.piece as u32)).collect();
        self.objects.place_posed(numbers.iter().zip(acting).map(|(n, a)| (n, a.nodes.as_slice(), a.sphere)));
        self.draw(device, queue, camera);
    }

    fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, camera: &Camera) {
        let view = self.color.create_view(&Default::default());
        // The clear of [`Clear`] is opaque.
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ghost clear") });
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ghost clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        }));
        queue.submit([encoder.finish()]);
        let size = [self.color.width(), self.color.height()];
        let clear = Clear { color: None, depth: true };
        self.objects.render(device, queue, &view, crate::render::UI_FORMAT, &self.depth, crate::render::DEPTH_FORMAT, size, camera, clear);
    }
}

fn preview_targets(device: &wgpu::Device, size: [u32; 2]) -> (wgpu::Texture, wgpu::Texture) {
    let extent = wgpu::Extent3d {
        width: size[0].max(1),
        height: size[1].max(1),
        depth_or_array_layers: 1,
    };
    let color_format = crate::render::UI_FORMAT;
    let depth_format = crate::render::DEPTH_FORMAT;
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("model preview colour"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: color_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("model preview depth"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: depth_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    (color, depth)
}

/// The picture itself: `objects` drawn into a new `size` texture.
fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut objects: NativeObjects,
    camera: &Camera,
    size: [u32; 2],
    background: [f64; 3],
) -> (wgpu::Texture, wgpu::Texture) {
    let (color, depth) = preview_targets(device, size);
    let extent = color.size();
    let color_format = crate::render::UI_FORMAT;
    let depth_format = crate::render::DEPTH_FORMAT;
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    objects.render(
        device,
        queue,
        &color_view,
        color_format,
        &depth_view,
        depth_format,
        [extent.width, extent.height],
        camera,
        Clear::all(background),
    );
    (color, depth)
}

/// How many pixels of `rgba` differ from `background` (8-bit sRGB): what
/// the pieces cover.
pub fn covered(rgba: &[u8], background: [f64; 3]) -> usize {
    let bg: [u8; 3] = std::array::from_fn(|k| (background[k].clamp(0.0, 1.0) * 255.0).round() as u8);
    rgba.chunks_exact(4)
        .filter(|p| (0..3).any(|k| p[k].abs_diff(bg[k]) > 2))
        .count()
}

/// The posed model's bounds: every vertex skinned by the posed node
/// matrices (the vertex shader's arithmetic, on the CPU: `Model::skin`),
/// for the camera that frames it and the culling sphere. `None` when the
/// model has no finite vertex position.
pub fn posed_bounds(piece: &Piece, nodes: &[NodeMatrix]) -> Option<([f32; 3], [f32; 3])> {
    let model = &piece.model.model;
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    let mut any = false;
    for v in &model.vertices {
        let p = model.skin(v, nodes);
        for k in 0..3 {
            if p[k].is_finite() {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
                any = true;
            }
        }
    }
    any.then_some((lo, hi))
}

/// What a material preview is drawn on (`shader.preview`'s `shape`,
/// docs/apps/studio/rich-editors.md, "Shaders").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A unit sphere ([`sphere`]).
    #[default]
    Sphere,
    /// A flat two-unit square facing up ([`quad`]).
    Quad,
    /// An object tag's own model in its rest pose (a collection stands
    /// for its first entry, as the viewport draws it).
    Object(TagId),
}

impl Shape {
    /// The id `shader.preview` takes.
    pub fn id(self) -> &'static str {
        match self {
            Self::Sphere => "sphere",
            Self::Quad => "quad",
            Self::Object(_) => "object",
        }
    }

    /// The words the Shader tab's shape picker shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Sphere => "Sphere",
            Self::Quad => "Flat square",
            Self::Object(_) => "An object's model",
        }
    }

    /// The camera's turn and tilt (radians): the square is seen from
    /// above, the others from a little above.
    pub fn view(self) -> (f32, f32) {
        match self {
            Self::Quad => (0.6, 1.0),
            _ => (0.8, 0.35),
        }
    }
}

/// The preview sphere's rings (pole to pole) and segments (around).
pub const SPHERE_RINGS: usize = 24;
pub const SPHERE_SEGMENTS: usize = 48;

/// A unit sphere about the origin, +z up: positions, base-map
/// coordinates (`u` around, `v` from the top), the outward normal and
/// the tangent frame (tangent along `u`, binormal the normal crossed
/// with it), one part of material 0, its triangles counter-clockwise
/// seen from outside (as [`quad`]'s are seen from above).
pub fn sphere() -> SectionInput {
    let mut s = SectionInput::default();
    for r in 0..=SPHERE_RINGS {
        let theta = std::f32::consts::PI * r as f32 / SPHERE_RINGS as f32;
        for k in 0..=SPHERE_SEGMENTS {
            let phi = std::f32::consts::TAU * k as f32 / SPHERE_SEGMENTS as f32;
            let n = [theta.sin() * phi.cos(), theta.sin() * phi.sin(), theta.cos()];
            let t = [-phi.sin(), phi.cos(), 0.0];
            s.positions.push(n);
            s.normals.push(n);
            s.tangents.push(t);
            s.binormals.push(cross(n, t));
            s.uvs.push([
                k as f32 / SPHERE_SEGMENTS as f32,
                r as f32 / SPHERE_RINGS as f32,
            ]);
        }
    }
    let row = SPHERE_SEGMENTS + 1;
    let at = |r: usize, k: usize| (r * row + k) as u32;
    let mut triangles = Vec::new();
    for r in 0..SPHERE_RINGS {
        for k in 0..SPHERE_SEGMENTS {
            let (a, b, c, d) = (at(r, k), at(r, k + 1), at(r + 1, k), at(r + 1, k + 1));
            triangles.push([a, c, b]);
            triangles.push([b, c, d]);
        }
    }
    s.parts.push(PartInput {
        material: 0,
        transparent: false,
        triangles,
    });
    s
}

/// A two-unit square in the xy plane about the origin, facing +z, with
/// the base map once across it and the tangent frame along x and y.
pub fn quad() -> SectionInput {
    SectionInput {
        positions: vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [-1.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ],
        uvs: vec![[0.0, 1.0], [1.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        tangents: vec![[1.0, 0.0, 0.0]; 4],
        binormals: vec![[0.0, 1.0, 0.0]; 4],
        parts: vec![PartInput {
            material: 0,
            transparent: false,
            triangles: vec![[0, 1, 2], [1, 3, 2]],
        }],
        ..Default::default()
    }
}

/// Gives `section` the tangent frame its own passes read, from how its base
/// map lies on it: the tangent along `u`, the binormal against `v`, as
/// [`sphere`]'s are. A part without a frame is not drawn at all. Where the
/// map does not lie on a surface (every corner at one point of it) any
/// frame on the normal does.
fn put_frame(section: &mut SectionInput) {
    let n = section.positions.len();
    let mut along = vec![[[0.0f32; 3]; 2]; n];
    for t in section.parts.iter().flat_map(|p| &p.triangles) {
        let [a, b, c] = t.map(|i| i as usize);
        if a.max(b).max(c) >= n.min(section.uvs.len()) {
            continue;
        }
        let edge = |to: usize| -> [f32; 3] { std::array::from_fn(|k| section.positions[to][k] - section.positions[a][k]) };
        let turn = |to: usize| -> [f32; 2] { std::array::from_fn(|k| section.uvs[to][k] - section.uvs[a][k]) };
        let ([p, q], [s, t]) = ([edge(b), edge(c)], [turn(b), turn(c)]);
        // Only which way round the map lies counts, so a surface weighs by
        // its size and not by how often the map repeats on it.
        let side = (s[0] * t[1] - t[0] * s[1]).signum();
        let size = dot(cross(p, q), cross(p, q)).sqrt();
        let to = |w: [f32; 2]| -> [f32; 3] {
            let v: [f32; 3] = std::array::from_fn(|k| (w[0] * p[k] + w[1] * q[k]) * side);
            let length = dot(v, v).sqrt();
            if length > 0.0 { v.map(|x| x / length * size) } else { v }
        };
        let (u, v) = (to([t[1], -s[1]]), to([t[0], -s[0]]));
        for i in [a, b, c] {
            for k in 0..3 {
                along[i][0][k] += u[k];
                along[i][1][k] += v[k];
            }
        }
    }
    let unit = |v: [f32; 3]| {
        let length = dot(v, v).sqrt();
        (length > 1e-12).then(|| v.map(|x| x / length))
    };
    (section.tangents, section.binormals) = along
        .iter()
        .enumerate()
        .map(|(i, [u, against])| {
            let normal = section.normals.get(i).copied().and_then(unit).unwrap_or([0.0, 0.0, 1.0]);
            let on = |v: [f32; 3]| {
                let off = dot(v, normal);
                unit(std::array::from_fn(|k| v[k] - normal[k] * off))
            };
            let away = if normal[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            let tangent = on(*u).or_else(|| on(away)).unwrap_or([1.0, 0.0, 0.0]);
            let binormal = cross(normal, tangent);
            // A map laid on mirrored has its binormal the other way.
            let mirrored = dot(binormal, *against) < 0.0;
            (tangent, if mirrored { binormal.map(|v| -v) } else { binormal })
        })
        .unzip();
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Why an object's model cannot carry the preview: past this many
/// vertices a section's triangles cannot name them.
pub const OBJECT_TOO_BIG: &str = "the model has more than 65,536 vertices, which one section cannot index";

/// What of an object's model a preview on it draws with the shader
/// ([`MaterialPreview::coverage`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// The render model's materials whose shader reference is the shader
    /// (`mode` materials, the model's own bindings). Empty when none is:
    /// then the shader is laid over every face, a test shape.
    pub materials: Vec<u16>,
    /// The triangles drawn with the shader.
    pub painted: usize,
    /// The triangles the model's default variant draws in all.
    pub total: usize,
}

impl Coverage {
    /// The shader stands on the model's own materials, not on all of it.
    pub fn isolated(&self) -> bool {
        !self.materials.is_empty()
    }
}

/// The triangles (model vertex indices) of `draws` over `indices` whose
/// material's shader (`shaders`, by model-local material) is `shader`,
/// and the coverage. With no material of the shader, every triangle.
fn shader_triangles<'a>(
    indices: &[u32],
    draws: impl Iterator<Item = &'a ModelDraw>,
    shaders: &[TagId],
    shader: TagId,
) -> (Vec<[u32; 3]>, Coverage) {
    let materials: Vec<u16> = shaders
        .iter()
        .enumerate()
        .filter(|(_, s)| **s == shader)
        .filter_map(|(i, _)| u16::try_from(i).ok())
        .collect();
    let mut triangles = Vec::new();
    let mut total = 0;
    for d in draws {
        let start = d.first_index as usize;
        let end = start + d.index_count as usize;
        let tris = indices.get(start..end).unwrap_or(&[]).chunks_exact(3);
        total += tris.len();
        if materials.is_empty() || materials.contains(&d.material) {
            triangles.extend(tris.map(|t| [t[0], t[1], t[2]]));
        }
    }
    let coverage = Coverage {
        materials,
        painted: triangles.len(),
        total,
    };
    (triangles, coverage)
}

/// `triangles` over only the vertices they name, in first-use order: the
/// model vertices kept and the triangles renumbered over them. Past
/// 65,536 kept vertices, [`OBJECT_TOO_BIG`].
fn compact(triangles: &[[u32; 3]]) -> Result<(Vec<u32>, Vec<[u16; 3]>), String> {
    let mut kept = Vec::new();
    let mut at: HashMap<u32, u16> = HashMap::new();
    let mut out = Vec::with_capacity(triangles.len());
    for t in triangles {
        let mut n = [0u16; 3];
        for (k, v) in t.iter().enumerate() {
            n[k] = match at.get(v) {
                Some(&i) => i,
                None => {
                    let i = u16::try_from(kept.len()).map_err(|_| OBJECT_TOO_BIG.to_owned())?;
                    kept.push(*v);
                    at.insert(*v, i);
                    i
                }
            };
        }
        out.push(n);
    }
    Ok((kept, out))
}

/// Object tag `object`'s model in its rest pose as one section of
/// material 0, with its positions, base-map coordinates, normals and
/// tangent frame: the
/// draws (opaque and transparent) of its materials whose shader is
/// `shader`, or every draw when no material of it is (a test shape), and
/// what it covers. Only the vertices drawn are kept, so the camera frames
/// the surfaces the shader is on.
fn object_section<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    object: TagId,
    shader: TagId,
) -> Result<(SectionInput, Coverage), String> {
    let ctx = Context::read(map).map_err(|e| e.to_string())?;
    let (definition, _) = crate::object_collision::resolve(&ctx, object)?;
    let loaded = model_load::load_object_model(map, &ctx, &mut Files(files), definition)
        .map_err(|e| e.to_string())?;
    let m = loaded.model;
    let (triangles, coverage) =
        shader_triangles(&m.indices, m.draws.iter().chain(&m.transparents), &loaded.shaders, shader);
    if coverage.total == 0 {
        return Err("the model has no triangles".to_owned());
    }
    if triangles.is_empty() {
        let list: Vec<String> = coverage.materials.iter().map(u16::to_string).collect();
        return Err(format!(
            "the model's default variant draws none of its materials that are the shader ({})",
            list.join(", ")
        ));
    }
    let (kept, triangles) = compact(&triangles)?;
    let vertex = |i: &u32| m.vertices.get(*i as usize).copied().unwrap_or_default();
    let mut section = SectionInput {
        positions: kept.iter().map(|i| vertex(i).position).collect(),
        uvs: kept.iter().map(|i| vertex(i).uv).collect(),
        normals: kept.iter().map(|i| vertex(i).normal).collect(),
        parts: vec![PartInput {
            material: 0,
            transparent: false,
            triangles: triangles.into_iter().map(|t| t.map(u32::from)).collect(),
        }],
        ..Default::default()
    };
    put_frame(&mut section);
    Ok((section, coverage))
}

/// One light on a material drawn alone: its colour, and the way to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lamp {
    pub colour: [f32; 3],
    /// Unit length.
    pub toward: [f32; 3],
}

/// What lights a material drawn alone, in the units of a lightmap page:
/// 0.5 draws the base map whole.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapeLight {
    pub ambient: [f32; 3],
    pub lamps: [Lamp; 2],
}

/// The side of [`ShapeLight::page`], in texels.
const LIGHT_PAGE: u32 = 64;

impl ShapeLight {
    /// The light on a surface that faces the lamps by `facing` (the cosine
    /// for each; behind one it gives nothing).
    fn at(&self, facing: [f32; 2]) -> [f32; 3] {
        std::array::from_fn(|c| {
            let lamps = self.lamps.iter().zip(facing).map(|(l, f)| l.colour[c] * f.max(0.0));
            (self.ambient[c] + lamps.sum::<f32>()).clamp(0.0, 1.0)
        })
    }

    fn facing(&self, normal: [f32; 3]) -> [f32; 2] {
        self.lamps.map(|l| dot(normal, l.toward).clamp(-1.0, 1.0))
    }

    /// The light as a lightmap page: across it the first lamp's facing from
    /// -1 to 1, down it the second's. Any shape's vertices find theirs in
    /// it, and what lies between two of them is right too.
    fn page(&self) -> Image {
        let facing = |n: u32| n as f32 / (LIGHT_PAGE - 1) as f32 * 2.0 - 1.0;
        let mut rgba = Vec::with_capacity((LIGHT_PAGE * LIGHT_PAGE * 4) as usize);
        for y in 0..LIGHT_PAGE {
            for x in 0..LIGHT_PAGE {
                let light = self.at([facing(x), facing(y)]);
                rgba.extend(light.map(|v| (v * 255.0).round() as u8));
                rgba.push(255);
            }
        }
        Image::from_rgba(LIGHT_PAGE, LIGHT_PAGE, rgba, Vec::new())
    }

    /// Where a surface of `normal` finds its light in [`Self::page`].
    fn page_uv(&self, normal: [f32; 3]) -> [f32; 2] {
        let side = LIGHT_PAGE as f32;
        self.facing(normal).map(|f| (0.5 + (f + 1.0) * 0.5 * (side - 1.0)) / side)
    }

    /// The way most of the light on a surface of `normal` comes from, which
    /// a bump map is lit by. What comes from everywhere comes from straight
    /// ahead.
    fn way(&self, normal: [f32; 3]) -> [f32; 3] {
        let much = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let mut way = normal.map(|n| n * much(self.ambient).max(1e-3));
        for (lamp, facing) in self.lamps.iter().zip(self.facing(normal)) {
            let share = much(lamp.colour) * facing.max(0.0);
            way = std::array::from_fn(|a| way[a] + lamp.toward[a] * share);
        }
        let length = dot(way, way).sqrt().max(1e-6);
        way.map(|v| v / length)
    }

    /// Gives `section` the streams of a lit level surface.
    fn put_on(&self, section: &mut SectionInput) {
        section.lightmap_uvs = section.normals.iter().map(|n| self.page_uv(*n)).collect();
        section.lighting = section.normals.iter().map(|n| self.way(*n)).collect();
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// One material ready to draw alone: the shape as a one-section world
/// whose material 0 is the shader, loaded as the viewport loads a BSP
/// ([`NativeLoad::new`], [`NativeLayers::read`]), with a lightmap page of
/// its light when it has one, and the camera that frames it.
#[derive(Clone, Debug)]
pub struct MaterialPreview {
    pub shader: TagId,
    pub shape: Shape,
    pub load: NativeLoad,
    pub camera: Camera,
    /// The box of what is drawn.
    pub bounds: ([f32; 3], [f32; 3]),
    /// The material's lit pass draws in the setting's light. Without one,
    /// or with none given, it is drawn as in a level with no lightmap.
    pub lit: bool,
    /// How the surface is drawn: the viewport's Game look, or the neutral
    /// rig's Flat (the game renderer's flat view, `debug_mode` `flat`).
    pub lighting: Lighting,
    /// The base map's width and height in texels, when it decodes.
    pub base_texels: Option<[u32; 2]>,
    /// On an object, the materials and triangles the shader is drawn on.
    pub coverage: Option<Coverage>,
}

/// A named setup for a swatch that compares between cards
/// (`shader.preview {rig: "neutral"}`): the square seen square-on by an
/// orthographic camera filling the picture, lit by nothing (the base map at
/// full brightness: the game renderer's flat view, [`Lighting::Flat`]),
/// `tile` world units across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rig {
    Neutral { tile: f32 },
}

impl Rig {
    /// The id `shader.preview` takes.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Neutral { .. } => "neutral",
        }
    }
}

/// Which of its implementations a material's surface pass draws with: the
/// one for a level's lightmap when it is lit, else the one for a level that
/// has none (`layers_load::load_layer3`).
pub const fn surface_implementation(lit: bool) -> usize {
    if lit { 0 } else { native_render::look::UNLIT_BSP_IMPLEMENTATION }
}

/// Why a material's layer 3 does not draw in the Game look: its own
/// layer-3 pass did not compile or plan, and nothing stands in for it.
pub const NO_LAYER_3: &str =
    "layer 3 does not draw: the material's own layer-3 pass did not compile or plan, and nothing stands in for it";

/// `shader` drawn alone on `shape`, read from `map` (the map's own bytes,
/// or the editor's document laid over them): the game's material path
/// with no game (`layers_load::load_with`, `plan_without_game` at time
/// 0, `load_layer3` for an unlit BSP), as the viewport's Game mode draws
/// a level.
pub fn material<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    shader: TagId,
    shape: Shape,
) -> Result<MaterialPreview, String> {
    material_at(map, files, shader, shape, 0.0)
}

/// [`material`] with the layer plan's pixel and vertex constants sampled
/// at `time` seconds on the preview clock.
pub fn material_at<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    shader: TagId,
    shape: Shape,
    time: f64,
) -> Result<MaterialPreview, String> {
    material_rigged(map, files, shader, shape, time, None)
}

/// [`material_at`] on a `rig`: with [`Rig::Neutral`] the shape is the
/// square, `tile` world units across, seen square-on in an orthographic
/// view that fills the picture, drawn Flat.
pub fn material_rigged<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    shader: TagId,
    shape: Shape,
    time: f64,
    rig: Option<Rig>,
) -> Result<MaterialPreview, String> {
    material_rigged_with_palette(map, files, shader, shape, time, rig, None)
}

/// How a material is drawn alone ([`material_in`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Setting {
    pub shape: Shape,
    /// Seconds on the preview clock.
    pub time: f64,
    pub rig: Option<Rig>,
    /// What lights it, as a lightmap lights a level's surface.
    pub light: Option<ShapeLight>,
}

/// The rigged preview with the same stage palette as the open level.
pub fn material_rigged_with_palette<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    shader: TagId,
    shape: Shape,
    time: f64,
    rig: Option<Rig>,
    palette: Option<&super::ScenePalette>,
) -> Result<MaterialPreview, String> {
    material_in(map, files, shader, Setting { shape, time, rig, light: None }, palette)
}

/// `shader` drawn alone in `setting`. A material the light cannot be put on
/// (it has no pass for a lightmapped surface, or the shape lacks a stream
/// that pass reads) is drawn with none ([`MaterialPreview::lit`]).
pub fn material_in<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    shader: TagId,
    setting: Setting,
    palette: Option<&super::ScenePalette>,
) -> Result<MaterialPreview, String> {
    let Setting { shape, time, rig, light } = setting;
    if rig.is_some() && shape != Shape::Quad {
        return Err("the neutral rig draws the quad: shape quad".into());
    }
    let mut coverage = None;
    let mut section = match shape {
        Shape::Sphere => sphere(),
        Shape::Quad => {
            let mut q = quad();
            if let Some(Rig::Neutral { tile }) = rig {
                // The square is two units across and the base map is mapped
                // once over it, so `tile` is that map's width in world units.
                for p in &mut q.positions {
                    p[0] *= tile * 0.5;
                    p[1] *= tile * 0.5;
                }
            }
            q
        }
        Shape::Object(object) => {
            let (s, c) = object_section(map, files, object, shader)?;
            coverage = Some(c);
            s
        }
    };
    let mut base = HashMap::new();
    let mut base_texels = None;
    if let Some(image) =
        load::base_map(map, shader).and_then(|bitmap| load::decode_first(map, files, bitmap))
    {
        base_texels = Some([image.width, image.height]);
        base.insert(0u16, image);
    }
    if let Some(light) = &light {
        light.put_on(&mut section);
    }
    let mut read = |light: Option<&ShapeLight>| {
        let key = LightmapKey { page: 0, palette: None };
        let pages: HashMap<_, _> = light.map(|l| (key, l.page())).into_iter().collect();
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &section, &Placement::IDENTITY, light.map(|_| key));
        let world = b.finish();
        let layers = NativeLayers::read_for_scene(
            map,
            files,
            &[shader],
            &world,
            &pages,
            light.is_none(),
            &[],
            time,
            super::ScenePalette::decoder(palette),
            true,
        );
        (world, pages, layers)
    };
    let draws = |layers: &NativeLayers| layers.plans.get(&layers_load::LAYER_3).is_some_and(|p| p.drawn.contains(&0));
    let in_light = light.as_ref().map(|l| read(Some(l))).filter(|(_, _, layers)| draws(layers));
    let lit = in_light.is_some();
    let (world, pages, layers) = in_light.unwrap_or_else(|| read(None));
    let bounds = world
        .bounds
        .map(|a| (a.min, a.max))
        .ok_or("the shape has no triangles")?;
    let mut load = NativeLoad::new(shader, world, base, pages);
    load.layers = Some(Arc::new(layers));
    let (yaw, pitch) = shape.view();
    let (camera, lighting) = match rig {
        Some(Rig::Neutral { tile }) => {
            // Square-on from above: image up is +y, right is +x.
            let mut c = framing(bounds, -std::f32::consts::FRAC_PI_2, 1.57);
            c.distance = tile.max(1e-3);
            c.ortho = Some(crate::geometry::Ortho {
                span: tile,
                near: 0.01,
                far: c.distance * 2.0,
            });
            (c, Lighting::Flat)
        }
        None => (framing(bounds, yaw, pitch), Lighting::Game),
    };
    Ok(MaterialPreview {
        shader,
        shape,
        load,
        camera,
        bounds,
        lit,
        lighting,
        base_texels,
        coverage,
    })
}

/// What of one material a preview draws in the Game look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialDraws {
    /// Why layer 3 (the material's own layer-3 pass) does not draw, when
    /// it does not ([`NO_LAYER_3`]).
    pub base: Option<String>,
    /// The world layers the material has passes in that draw, in the
    /// game's layer order.
    pub drawn: Vec<u8>,
    /// The layers it has passes in that do not draw, each with why
    /// (the plan's causes, joined).
    pub refused: Vec<(u8, String)>,
    /// Why the material did not resolve, when it did not (then it has
    /// no layer passes at all).
    pub unresolved: Vec<String>,
}

/// [`MaterialDraws`] of `preview`.
pub fn material_draws(preview: &MaterialPreview) -> MaterialDraws {
    let load = &preview.load;
    let mut out = MaterialDraws::default();
    let Some(l) = load.layers() else {
        return out;
    };
    out.unresolved = l.unresolved().keys().cloned().collect();
    for (&layer, plan) in l.plans() {
        if plan.drawn.contains(&0) {
            out.drawn.push(layer);
        } else if !plan.refused.is_empty() {
            let why: Vec<&str> = plan.refused.keys().map(String::as_str).collect();
            out.refused.push((layer, why.join("; ")));
        }
    }
    out.base = (!out.drawn.contains(&layers_load::LAYER_3)).then(|| NO_LAYER_3.to_owned());
    out
}

/// Draws `preview` in the Game mode over `background` (sRGB-encoded)
/// into a new `size` texture in the viewport's native format
/// (`render::UI_FORMAT`, RGBA8), readable by a copy.
pub fn render_material(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    preview: &MaterialPreview,
    size: [u32; 2],
    background: [f64; 3],
) -> wgpu::Texture {
    let mut surface = MaterialSurface::new(device, queue, preview, size);
    surface.draw(device, queue, preview, background);
    surface.color
}

/// A preview's uploaded geometry, programs, stage images and render
/// targets. The Shader tab keeps them while the clock runs.
pub struct MaterialSurface {
    world: NativeWorld,
    color: wgpu::Texture,
    depth: wgpu::Texture,
}

impl MaterialSurface {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        preview: &MaterialPreview,
        size: [u32; 2],
    ) -> Self {
        let extent = wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        };
        let color_format = crate::render::UI_FORMAT;
        let depth_format = crate::render::DEPTH_FORMAT;
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("material preview colour"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("material preview depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: depth_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            world: NativeWorld::new(device, queue, &preview.load, preview.lighting),
            color,
            depth,
        }
    }

    pub fn color(&self) -> &wgpu::Texture {
        &self.color
    }

    pub fn depth(&self) -> &wgpu::Texture {
        &self.depth
    }

    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        preview: &MaterialPreview,
        background: [f64; 3],
    ) {
        self.world.render(
            device,
            queue,
            &self.color.create_view(&Default::default()),
            self.color.format(),
            &self.depth.create_view(&Default::default()),
            self.depth.format(),
            [self.color.width(), self.color.height()],
            &preview.camera,
            Clear::all(background),
        );
    }

    /// Redraws on the same targets when a clock sample changes a drawn
    /// layer's constants. A material preview contains only material 0.
    pub fn draw_at(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        preview: &MaterialPreview,
        background: [f64; 3],
        time: f64,
    ) {
        if !time.is_finite() {
            return;
        }
        let Some(layers) = preview.load.layers() else {
            return;
        };
        let mut changed = false;
        for layer in &mut self.world.layers {
            if layer.constants.is_empty() {
                continue;
            }
            let sampled = if let (layers_load::LAYER_3, Some(layer3)) = (layer.layer, &layers.layer3) {
                layers_load::plan_layer3(layer3, time)
            } else {
                layers_load::plan_without_game(&layers.view, &[preview.shader], layer.layer, time)
            };
            if layer.constants != sampled.constants {
                layer.constants = sampled.constants;
                changed = true;
            }
        }
        if changed {
            self.draw(device, queue, preview, background);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_additive_or_alpha_first_pass_is_see_through_and_an_unblended_one_opaque() {
        assert!(blends(Some(1), Some(1), Some(1)), "ONE onto ONE: a glow");
        assert!(blends(Some(1), Some(0x302), Some(1)), "SRCALPHA onto ONE: a shield");
        assert!(blends(Some(1), Some(0x302), Some(0x303)), "alpha blend");
        assert!(!blends(Some(0), Some(1), Some(1)), "blending off");
        assert!(!blends(None, None, None), "no states: opaque");
        assert!(!blends(Some(1), Some(0x306), Some(0x300)), "a double-multiply decal keeps the surface");
    }

    #[test]
    fn a_transparent_template_is_see_through_whatever_its_first_pass() {
        assert!(transparent_template("shaders\\shader_templates\\transparent\\plasma_mask_offset"));
        assert!(transparent_template("shaders\\shader_templates\\transparent\\lit\\transparent_lit_alpha_blend_two_change_color"));
        assert!(!transparent_template("shaders\\shader_templates\\opaque\\tex_bump_env"));
        assert!(!transparent_template("shaders\\shader_templates\\opaque\\transparent_looking_name"));
        let facts = |template: &str, pass: Option<FirstPass>| ShaderFacts { template: Some(template.into()), first_pass: pass, error: None };
        let unblended = Some(FirstPass { alpha_blend: Some(0), src: Some(1), dst: Some(0) });
        assert!(facts("shaders\\shader_templates\\transparent\\plasma_shield", unblended).see_through());
        assert!(!facts("shaders\\shader_templates\\opaque\\tex_bump", unblended).see_through());
        let additive = Some(FirstPass { alpha_blend: Some(1), src: Some(1), dst: Some(1) });
        assert!(facts("shaders\\shader_templates\\opaque\\illum", additive).see_through());
        assert_eq!((blend_name(0x302), blend_name(0x306), blend_name(7)), (Some("SRCALPHA"), Some("DESTCOLOR"), None));
    }

    #[test]
    fn portrait_accessories_never_match_the_head_itself() {
        for name in ["helmet", "Hat", "HEADGEAR"] {
            assert!(headwear(Some(name)));
        }
        for name in [None, Some("head"), Some("helmet_head"), Some("face"), Some("eyes")] {
            assert!(!headwear(name));
        }
    }

    fn part(kind: u16, material: u16) -> Part {
        Part {
            kind,
            flags: 0,
            material,
            first_index: 0,
            index_count: 3,
            first_subpart: 0,
            subpart_count: 1,
            raw: Vec::new(),
        }
    }

    /// On an object the shader covers only the draws of the model's
    /// materials that are it; a model with none of it is covered whole.
    #[test]
    fn an_object_preview_draws_only_the_shaders_materials() {
        let (tire, body) = (TagId(0xe000_0001), TagId(0xe000_0002));
        let indices: Vec<u32> = (0..12).collect();
        let draws = [
            ModelDraw { material: 0, first_index: 0, index_count: 6 },
            ModelDraw { material: 1, first_index: 6, index_count: 3 },
            ModelDraw { material: 2, first_index: 9, index_count: 3 },
        ];
        let shaders = [body, tire, tire];
        let (tris, c) = shader_triangles(&indices, draws.iter(), &shaders, tire);
        assert_eq!(tris, [[6, 7, 8], [9, 10, 11]]);
        assert_eq!(c, Coverage { materials: vec![1, 2], painted: 2, total: 4 });
        assert!(c.isolated());

        let other = TagId(0xe000_0009);
        let (tris, c) = shader_triangles(&indices, draws.iter(), &shaders, other);
        assert_eq!(tris.len(), 4, "no material is the shader: the whole model, a test shape");
        assert!(!c.isolated());
        assert_eq!((c.painted, c.total), (4, 4));

        // A draw past the index buffer counts nothing.
        let past = [ModelDraw { material: 1, first_index: 30, index_count: 3 }];
        let (tris, c) = shader_triangles(&indices, past.iter(), &shaders, tire);
        assert!(tris.is_empty());
        assert_eq!(c.total, 0);
    }

    /// The frame made for a model is the one the test shapes have, for every
    /// vertex, or the material's own pass leaves the part out.
    #[test]
    fn a_models_frame_is_the_test_shapes_own() {
        for (shape, mut made) in [(sphere(), sphere()), (quad(), quad())] {
            made.tangents.clear();
            made.binormals.clear();
            put_frame(&mut made);
            assert_eq!((made.tangents.len(), made.binormals.len()), (shape.positions.len(), shape.positions.len()));
            for (i, n) in shape.normals.iter().enumerate() {
                assert!(dot(made.tangents[i], *n).abs() < 1e-3);
                // The poles' map has no one way.
                if n[2].abs() < 0.98 || shape.positions.len() == 4 {
                    assert!(dot(made.tangents[i], shape.tangents[i]) > 0.95, "tangent {i}");
                    assert!(dot(made.binormals[i], shape.binormals[i]) > 0.95, "binormal {i}");
                }
            }
        }
        let mut mirrored = quad();
        mirrored.uvs.iter_mut().for_each(|uv| uv[0] = 1.0 - uv[0]);
        put_frame(&mut mirrored);
        assert!(mirrored.tangents.iter().all(|t| t[0] < -0.99));
        assert!(mirrored.binormals.iter().all(|b| b[1] > 0.99));
        // No map on it: still a frame, of unit length.
        let mut bare = quad();
        bare.uvs.fill([0.5; 2]);
        put_frame(&mut bare);
        assert!(bare.tangents.iter().chain(&bare.binormals).all(|v| (dot(*v, *v) - 1.0).abs() < 1e-3));
    }

    /// The kept triangles are renumbered over only the vertices they name,
    /// so a big model's small surface still fits one section.
    #[test]
    fn isolated_triangles_keep_only_their_vertices() {
        let (kept, tris) = compact(&[[70_000, 9, 70_001], [9, 70_001, 5]]).expect("fits");
        assert_eq!(kept, [70_000, 9, 70_001, 5]);
        assert_eq!(tris, [[0, 1, 2], [1, 2, 3]]);
        let many: Vec<[u32; 3]> = (0..30_000u32).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect();
        assert_eq!(compact(&many).expect_err("too many"), OBJECT_TOO_BIG);
    }

    /// An edit's triangles become one list per source part and material,
    /// each with its source part's kind.
    #[test]
    fn edited_triangles_keep_their_parts_kind() {
        let source = [part(0, 0), part(2, 1)];
        let edit = SectionEdit {
            positions: vec![[0.0; 3]; 4],
            triangles: vec![[0, 1, 2], [1, 2, 3], [2, 3, 0], [3, 0, 1]],
            groups: vec![1, 0, 1, 9],
            materials: vec![1, 0, 7, 1],
            ..SectionEdit::default()
        };
        let (indices, parts) = edited_parts(&source, &edit).expect("parts");
        assert_eq!(indices, [0, 1, 2, 1, 2, 3, 2, 3, 0, 3, 0, 1]);
        let seen: Vec<_> = parts.iter().map(|p| (p.kind, p.material, p.first_index, p.index_count)).collect();
        // A new group (9) takes the first drawn part's kind.
        assert_eq!(seen, [(2, 1, 0, 3), (0, 0, 3, 3), (2, 7, 6, 3), (2, 1, 9, 3)]);
        assert!(parts.iter().all(|p| p.is_triangle_list() && p.subpart_count == 0));
    }

    /// Weights painted on a section that followed one bone whole are drawn,
    /// and one nobody weighed still follows its bone.
    #[test]
    fn painted_weights_show_on_a_section_that_had_none() {
        let mut edit = SectionEdit { positions: vec![[0.0; 3]; 2], ..SectionEdit::default() };
        assert_eq!(edited_skins(false, &edit), None);
        assert_eq!(edited_skins(true, &edit).expect("weighed").0, [[0; 4]; 2]);
        edit.skins = vec![Some(([0, 1, 0, 0], [51, 204, 0, 0])), None];
        assert_eq!(edited_skins(false, &edit), None, "a copy laid over it at rest");
        edit.node_map = Some(vec![7, 9]);
        let (nodes, weights) = edited_skins(false, &edit).expect("weighed now");
        assert_eq!(nodes, [[0, 1, 0, 0], [0; 4]]);
        assert_eq!(weights, [[0.2, 0.8, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]]);
    }

    #[test]
    fn an_edit_a_section_cannot_hold_is_refused() {
        let mut edit = SectionEdit {
            positions: vec![[0.0; 3]; 3],
            triangles: vec![[0, 1, 3]],
            ..SectionEdit::default()
        };
        assert!(edited_parts(&[part(2, 0)], &edit).is_err());
        edit.positions = vec![[0.0; 3]; 70_000];
        assert!(edited_parts(&[part(2, 0)], &edit).expect_err("too big").contains("vertices"));
    }

    /// The identity quaternion is the identity frame; a half turn about z
    /// turns forward to back and left to right.
    #[test]
    fn a_quaternion_turns_the_axes() {
        assert_eq!(
            axes([0.0, 0.0, 0.0, 1.0]),
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        );
        let half = axes([0.0, 0.0, 1.0, 0.0]);
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6);
        assert!(close(half[0], [-1.0, 0.0, 0.0]), "{half:?}");
        assert!(close(half[1], [0.0, -1.0, 0.0]), "{half:?}");
        assert!(close(half[2], [0.0, 0.0, 1.0]), "{half:?}");
        // A zero quaternion is read as no turn.
        assert_eq!(axes([0.0; 4]), axes([0.0, 0.0, 0.0, 1.0]));
    }

    /// The likeliest permutation wins, the first of equals.
    #[test]
    fn the_likeliest_permutation_is_drawn() {
        let p = |name: &str, probability| PermutationChoice {
            name: Some(name.into()),
            probability,
            hidden: false,
            model_permutation: None,
        };
        let perms = [p("a", 0.2), p("b", 0.5), p("c", 0.5)];
        assert_eq!(likeliest(&perms).unwrap().name.as_deref(), Some("b"));
        assert!(likeliest(&[]).is_none());
    }

    /// The first-person camera looks along +x from the origin with +z up.
    #[test]
    fn the_first_person_camera_looks_along_x() {
        let c = first_person_camera(70f32.to_radians(), [160, 90]);
        assert_eq!(c.eye(), [0.0; 3]);
        assert_eq!(c.forward(), [1.0, 0.0, 0.0]);
        // A wide picture: the vertical angle is the narrower.
        assert!(c.fov_y < 70f32.to_radians());
    }

    fn over() -> ShapeLight {
        let lamp = |colour, toward| Lamp { colour, toward };
        ShapeLight { ambient: [0.1; 3], lamps: [lamp([0.4, 0.3, 0.2], [0.0, 0.0, 1.0]), lamp([0.0, 0.0, 0.2], [1.0, 0.0, 0.0])] }
    }

    /// The page holds, where a normal finds it, the light on that normal.
    #[test]
    fn a_normal_finds_its_light_in_the_page() {
        let light = over();
        let page = light.page();
        for n in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.6, 0.0, 0.8]] {
            let at = light.page_uv(n).map(|v| (v * LIGHT_PAGE as f32) as usize);
            let texel = &page.rgba[(at[1] * LIGHT_PAGE as usize + at[0]) * 4..][..4];
            for (c, want) in light.at(light.facing(n)).into_iter().enumerate() {
                assert!((f32::from(texel[c]) / 255.0 - want).abs() < 0.015, "{n:?}: {texel:?} for {want} in {c}");
            }
        }
    }

    /// The light a bump map takes comes from the lamp a surface faces, and
    /// from straight ahead of one that faces none.
    #[test]
    fn a_bump_is_lit_from_the_lamp_it_faces() {
        let light = over();
        assert_eq!(light.way([0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
        assert_eq!(light.way([0.0, 0.0, -1.0]), [0.0, 0.0, -1.0]);
        let side = light.way([0.8, 0.0, 0.6]);
        assert!(side[2] > 0.6 && side[0] > 0.0, "{side:?} leans up to the brighter one");
        assert!((dot(side, side) - 1.0).abs() < 1e-5);
    }

    /// A long thing with a mast fills the picture it opens in, whichever
    /// side is full first, and stands in the middle of it; its box alone
    /// leaves it small and low.
    #[test]
    fn a_model_fills_its_picture_by_what_it_reaches() {
        // A hull, and a thin mast over its back.
        let mut points = Vec::new();
        for n in 0..400 {
            let (sin, cos) = (n as f32 * 0.7).sin_cos();
            points.push([2.0 * cos, 0.8 * sin, 0.4 + 0.4 * (n as f32 * 1.3).sin()]);
            points.push([-1.0, 0.0, 0.8 + n as f32 / 400.0]);
        }
        let bounds = ([-2.0, -0.8, 0.0], [2.0, 0.8, 1.8]);
        let out = reach(points.iter().copied());
        assert!(!out.is_empty() && out.len() <= WAYS);
        for (yaw, size) in [(0.8, [900, 500]), (0.8, [160, 400]), (2.4, [300, 300])] {
            let camera = framing_reach(bounds, &out, yaw, 0.35, size, 0.86);
            let aspect = size[0] as f32 / size[1] as f32;
            let uv: Vec<[f32; 2]> = points.iter().map(|&p| camera.project(p, aspect).unwrap()).collect();
            let ends = [0, 1].map(|k| uv.iter().fold((1.0f32, 0.0f32), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k]))));
            let full = ends.map(|(lo, hi)| hi - lo);
            assert!((full[0].max(full[1]) - 0.86).abs() < 0.03, "{yaw} {size:?}: {full:?}");
            for (lo, hi) in ends {
                assert!(((lo + hi) * 0.5 - 0.5).abs() < 0.02, "{yaw} {size:?} is off the middle: {lo} to {hi}");
            }
            assert!(camera.distance < framing_fill(bounds, yaw, 0.35, size, 0.86).distance);
        }
        assert!(reach([[f32::NAN, 0.0, 0.0]]).is_empty());
    }

    /// A ball fits in a narrow picture and in a wide one, and a long thing
    /// is as far off from every side.
    #[test]
    fn the_whole_shape_is_in_the_picture() {
        let ball = ([-1.0; 3], [1.0; 3]);
        for size in [[120, 400], [400, 120], [300, 300]] {
            let camera = framing_whole(Shape::Sphere, ball, [0.8, 0.35], size, 0.9);
            let half = (1.0 / camera.distance).asin().tan() / (camera.fov_y * 0.5).tan();
            let across = half * size[1] as f32 / size[0] as f32;
            assert!((half.max(across) - 0.9).abs() < 1e-3, "{size:?}: {half} {across}");
        }
        let long = ([-3.0, -0.5, 0.0], [3.0, 0.5, 1.0]);
        let shape = Shape::Object(TagId(0xe000_0001));
        let far = |yaw| framing_whole(shape, long, [yaw, 0.35], [300, 200], 0.9).distance;
        assert_eq!(far(0.0), far(1.1));
        assert!(far(0.0) >= framing_fill(long, 1.6, 0.35, [300, 200], 0.9).distance * 0.99);
    }

    #[test]
    fn covered_counts_pixels_off_the_background() {
        let bg = [0.0, 0.0, 0.0];
        let rgba = [0, 0, 0, 255, 200, 10, 10, 255, 1, 1, 1, 255];
        assert_eq!(covered(&rgba, bg), 1);
    }
}
