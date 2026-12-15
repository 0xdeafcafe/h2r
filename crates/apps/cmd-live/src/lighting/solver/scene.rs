//! Static casters and the selected BSP's lighting sky. All data lives for
//! one invocation, in the map's own coordinates.
mod bvh;
mod mask;

use super::{
    Raw,
    input::{Scenery, ScenerySection, placed_position},
};
use anyhow::{Context, Result, bail, ensure};
use assets::ResourceFiles;
use bvh::{Bvh, Triangle};
use level_geo::store::StructureSections;
use h1_assets::sky::h2::{LightParams, Sky};
use map::{Map, TagId};
use mask::{Coverage, Materials};
use scenario_edit::{
    BlockKind, Scenario,
    geometry::{Vec3, bsp_shaders, markers},
    scene::{model_to_world, skies_in},
};
use std::{
    collections::{BTreeSet, HashMap},
    io::{Read, Seek},
};
use tags::{
    geometry::{Section, TagView, Vertices},
    model::RenderModelGeometry,
    structure::StructureRender,
    wire::BinaryRecord,
};

pub(super) struct Light {
    pub direction: Vec3,
    pub cutoff: f32,
    pub description: String,
}

pub(super) struct Scene {
    pub light: Option<Light>,
    pub selected_clusters: Vec<bool>,
    pub objects: Vec<Scenery>,
    pub warnings: Vec<String>,
    pub world_triangles: usize,
    pub scenery_triangles: usize,
    world: Bvh,
    scenery: Bvh,
    coverage: Vec<Coverage>,
}

impl Scene {
    pub fn load<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        bsp: &StructureRender,
        bsp_index: usize,
        light: Option<usize>,
        palette: Option<&[u32; 256]>,
    ) -> Result<Self> {
        let (light, selected_clusters) = match light {
            Some(id) => {
                let (light, selected) = select_light(map, bsp, bsp_index, id)?;
                (Some(light), selected)
            }
            None => (None, vec![true; bsp.clusters.len()]),
        };
        let mut materials = Materials::new(map, palette)?;
        let world = world_geometry(map, files, bsp, &mut materials)?;
        let mut scenery = Vec::new();
        let objects = scenery_geometry(map, files, bsp_index, &mut materials, &mut scenery)?;
        Ok(Self {
            light,
            selected_clusters,
            objects,
            world_triangles: world.len(),
            scenery_triangles: scenery.len(),
            warnings: materials.warnings,
            coverage: materials.coverage,
            world: Bvh::new(world),
            scenery: Bvh::new(scenery),
        })
    }

    /// Shadow rays are two-sided. The endpoint is exclusive for finite lamps.
    pub fn visible_to(&self, origin: Vec3, dir: Vec3, max_distance: f32) -> [bool; 2] {
        if self
            .world
            .blocked(origin, dir, max_distance, &self.coverage)
        {
            return [false, false];
        }
        [
            true,
            !self
                .scenery
                .blocked(origin, dir, max_distance, &self.coverage),
        ]
    }
}

/// The object-light sky ray (docs/formats/tags/lighting.md, 0x000d1a30):
/// the signed spherical direction and a positive displacement. The sky
/// model's rotation belongs to the flare/display path.
pub(in crate::lighting) fn receiver_to_sky(yaw: f32, pitch: f32) -> Vec3 {
    scenario_edit::scene::to_sun(yaw, pitch)
}

/// A cluster's lighting sky (0x00130f60): its first sky field, else its
/// drawn sky, else the BSP's, with the BSP fallback permission. The one
/// selector for every lighting path: the receivers, the transport and the
/// fit (`bsp_sky_lights`). The camera's draw-sky fallback at 0x0014b360 is
/// a different selector.
pub(in crate::lighting) fn lighting_sky(
    first: i8,
    drawn: i8,
    bsp: Option<usize>,
    sky_flags: &[Option<u32>],
) -> Option<usize> {
    if first != -1
        && let Ok(i) = usize::try_from(first)
        && i < sky_flags.len()
    {
        return sky_flags[i].map(|_| i);
    }
    if first == -1
        && let Ok(i) = usize::try_from(drawn)
        && sky_flags
            .get(i)
            .copied()
            .flatten()
            .is_some_and(|flags| flags & 16 == 0)
    {
        return Some(i);
    }
    bsp.filter(|&i| sky_flags.get(i).is_some_and(Option::is_some))
}

/// One light of a sky some cluster of a BSP lights by.
pub(in crate::lighting) struct SkyRecord {
    /// The sky's index in the scenario's `skies`.
    pub sky_index: usize,
    /// The light's index within its sky.
    pub within: usize,
    pub name: String,
    pub yaw: f32,
    pub pitch: f32,
    pub params: Option<LightParams>,
}

/// The lights a BSP's clusters use, in scenario sky order, and each
/// cluster's lighting sky.
pub(in crate::lighting) struct BspSkies {
    pub lights: Vec<SkyRecord>,
    pub cluster_skies: Vec<Option<usize>>,
    /// Diffuse sky colour in scenario order.
    pub colours: Vec<[f32; 3]>,
}

pub(in crate::lighting) fn bsp_sky_lights<R: Read + Seek>(
    map: &mut Map<R>,
    bsp: &StructureRender,
    bsp_index: usize,
) -> Result<BspSkies> {
    let tag = map.scenario().context("no scenario")?.clone();
    let address = tag.location.context("no scenario payload")?.address;
    let bytes = map.read_tag_bytes(tag.id)?;
    let view = TagView::new(&bytes, address);
    let header = view.at(0, 0x218)?;
    let scenario_skies = skies_in(&bytes, address);
    let bsp_refs = view.block(header, 0x210, 0x44)?;
    let entry = bsp_refs.get(bsp_index).context("no BSP entry")?;
    let bsp_sky = usize::try_from(i16::from_le_bytes([entry[0x40], entry[0x41]]))
        .ok()
        .filter(|_| entry[0x3c] & 1 != 0);
    let mut skies = Vec::new();
    for &id in &scenario_skies {
        skies.push(if id == TagId::NULL {
            None
        } else {
            Some(Sky::read_from_map(map, id).with_context(|| format!("read sky {:#010x}", id.0))?)
        });
    }
    let sky_flags: Vec<_> = skies
        .iter()
        .map(|sky| sky.as_ref().map(|s| s.word_10))
        .collect();
    let cluster_skies: Vec<_> = bsp
        .clusters
        .iter()
        .map(|c| lighting_sky(c.raw[0x6c] as i8, c.raw[0x6e] as i8, bsp_sky, &sky_flags))
        .collect();
    let mut lights = Vec::new();
    for (sky_index, sky) in skies.iter().enumerate() {
        if !cluster_skies.contains(&Some(sky_index)) {
            continue;
        }
        let Some(sky) = sky else {
            continue;
        };
        let name = map
            .tag(scenario_skies[sky_index])?
            .name
            .clone()
            .unwrap_or_else(|| "unnamed sky".into());
        for (within, light) in sky.lights.iter().enumerate() {
            lights.push(SkyRecord {
                sky_index,
                within,
                name: name.clone(),
                yaw: light.yaw,
                pitch: light.pitch,
                params: light.params.clone(),
            });
        }
    }
    Ok(BspSkies {
        colours: skies.iter().map(|sky| sky.as_ref().map_or([0.0; 3], |s| s.fallback_rgb)).collect(),
        lights,
        cluster_skies,
    })
}

fn select_light<R: Read + Seek>(
    map: &mut Map<R>,
    bsp: &StructureRender,
    bsp_index: usize,
    index: usize,
) -> Result<(Light, Vec<bool>)> {
    let BspSkies {
        lights,
        cluster_skies,
        ..
    } = bsp_sky_lights(map, bsp, bsp_index)?;
    let count = lights.len();
    let Some(record) = lights.into_iter().nth(index) else {
        bail!("BSP {bsp_index} has {count} sky lights; requested zero-based ID {index}");
    };
    let params = record
        .params
        .as_ref()
        .context("sky light has no parameters")?;
    ensure!(
        record.yaw.is_finite() && record.pitch.is_finite() && params.cutoff_angle.is_finite(),
        "nonfinite sky light"
    );
    let direction = receiver_to_sky(record.yaw, record.pitch);
    // The tag's cutoff is not identified as the sun's disc size.
    let cutoff = 0.27f32.to_radians();
    let description = format!(
        "{}, sky {}, record {}, direction {direction:.4?} (lighting record), assumed disc radius 0.27°, authored cutoff {:.2}°",
        record.name,
        record.sky_index,
        record.within,
        params.cutoff_angle.to_degrees()
    );
    Ok((
        Light {
            direction,
            cutoff,
            description,
        },
        cluster_skies
            .iter()
            .map(|&s| s == Some(record.sky_index))
            .collect(),
    ))
}

/// The structure's sections as its map file holds them: its `wgeo` tag's
/// render block when it has one, in retail form, else the `sbsp`'s blocks
/// (docs/engine/wide-geometry.md, "What the guest keeps").
pub(in crate::lighting) fn structure_sections<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: &StructureRender,
) -> Result<StructureSections> {
    StructureSections::read(map, &mut Raw(files), bsp.tag).map_err(|e| anyhow::anyhow!("{e}"))
}

/// Instanced definition `index`'s opaque-vertex count (section info
/// `+0xc`), which sizes a placement's lightmap bucket run: the `sbsp`'s on
/// a retail structure, the `wgeo` render block's on a wide twin
/// (`StructureSections::opaque_vertices`). Refused when the render block
/// has no section for the definition.
pub(in crate::lighting) fn opaque_vertices(
    sections: &StructureSections,
    header: &tags::structure::GeometryHeader,
    index: usize,
) -> Result<usize> {
    sections.opaque_vertices(index, header).with_context(|| {
        format!(
            "instanced definition {index}: the wgeo render block has no section for it, so no opaque-vertex \
             count for a placement's lightmap bucket run"
        )
    })
}

fn world_geometry<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: &StructureRender,
    materials: &mut Materials,
) -> Result<Vec<Triangle>> {
    let shaders = bsp_shaders(map, bsp.tag)?;
    let mut world = Vec::new();
    let sections = structure_sections(map, files, bsp)?;
    for (ci, c) in bsp.clusters.iter().enumerate() {
        if let Some(section) = sections.cluster(ci, &c.geometry, &mut Raw(files), Some(shaders.len()))? {
            let v = section.vertices(None)?;
            add_section(
                map,
                files,
                materials,
                &section,
                &v,
                &shaders,
                false,
                &v.positions,
                &mut world,
            )?;
        }
    }
    let defs = bsp
        .instance_definitions
        .iter()
        .enumerate()
        .map(|(di, d)| {
            let Some(section) = sections.definition(di, &d.geometry, &mut Raw(files), Some(shaders.len()))? else {
                return Ok(None);
            };
            let v = section.vertices(None)?;
            Ok(Some((section, v)))
        })
        .collect::<Result<Vec<_>>>()?;
    for (i, instance) in bsp.instances.iter().enumerate() {
        let def = usize::try_from(instance.definition).context("negative placement definition")?;
        let Some((section, v)) = defs
            .get(def)
            .with_context(|| format!("placement {i} has no definition {def}"))?
        else {
            continue;
        };
        // Match native_render::load's displayed instance transform (no scale field).
        let positions = v
            .positions
            .iter()
            .map(|&p| placed_position(instance, p))
            .collect::<Vec<_>>();
        add_section(
            map, files, materials, section, v, &shaders, false, &positions, &mut world,
        )?;
    }
    Ok(world)
}

fn add_section<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    materials: &mut Materials,
    s: &Section,
    v: &Vertices,
    shaders: &[TagId],
    object: bool,
    positions: &[Vec3],
    out: &mut Vec<Triangle>,
) -> Result<()> {
    for part in s.parts.iter().filter(|p| p.is_drawn()) {
        let shader = shaders
            .get(usize::from(part.material))
            .copied()
            .unwrap_or(TagId::NULL);
        let material = materials.index(
            map,
            files,
            shader,
            object,
            part.kind == scenario_edit::geometry::PART_TRANSPARENT,
        );
        if materials.gi && materials.water[material] {
            // Water takes no part in the trace; its triangles are senders.
            for tri in s.part_triangles(part) {
                let indices = tri.map(usize::from);
                if indices.iter().all(|&i| i < positions.len()) {
                    materials.water_tris.push(Triangle {
                        positions: indices.map(|i| positions[i]),
                        uv: indices.map(|i| v.texcoords.get(i).copied().unwrap_or([0., 0.])),
                        material,
                    });
                }
            }
            continue;
        }
        match &materials.coverage[material] {
            Coverage::Empty => continue,
            Coverage::Mask(_) => ensure!(
                v.texcoords.len() == positions.len(),
                "masked part of {shader:?} has no material UV stream"
            ),
            Coverage::Solid => (),
        }
        for tri in s.part_triangles(part) {
            let indices = tri.map(usize::from);
            ensure!(
                indices.iter().all(|&i| i < positions.len()),
                "caster triangle has an out-of-bounds vertex"
            );
            out.push(Triangle {
                positions: indices.map(|i| positions[i]),
                uv: indices.map(|i| v.texcoords.get(i).copied().unwrap_or([0., 0.])),
                material,
            });
        }
    }
    Ok(())
}

// Select from the render model's regions by the object model variant's
// authored region and permutation names. The lightmap does not identify
// the outcome of a random permutation or a runtime animation.
fn caster_sections(
    model: &RenderModelGeometry,
    selection: &tags::object::ResolvedModel,
    warnings: &mut Vec<String>,
) -> BTreeSet<usize> {
    let name = model.name.as_deref().unwrap_or("unnamed scenery");
    if matches!(selection.variant, tags::object::VariantChoice::Missing(_)) {
        warnings.push(format!(
            "{name}: requested scenery variant missing, using default permutations."
        ));
    }
    if !selection.objects.is_empty() {
        warnings.push(format!("{name}: variant-attached child objects have no placement of their own and are absent from the scenery trace."));
    }
    if selection.animation.is_some() {
        warnings.push(format!(
            "{name}: scenery with an animation graph is traced in the mode's bind pose."
        ));
    }
    let mut out = BTreeSet::new();
    for region in &model.regions {
        let choices = selection
            .regions
            .iter()
            .find(|r| r.region.is_some() && r.region == region.name);
        let permutation = choices
            .and_then(|r| {
                if r.permutations.len() > 1 {
                    warnings.push(format!(
                        "{name}, region {:?}: using highest-probability scenery permutation.",
                        region.name
                    ));
                }
                let selected = r
                    .permutations
                    .iter()
                    .max_by(|a, b| a.probability.total_cmp(&b.probability))?;
                let name = selected.name.as_deref()?;
                let perm = region
                    .permutations
                    .iter()
                    .find(|p| p.name.as_deref() == Some(name));
                if perm.is_none() {
                    warnings.push(format!(
                        "{name}: missing scenery permutation in region {:?}.",
                        region.name
                    ));
                }
                perm
            })
            .or_else(|| region.permutations.first());
        if let Some(index) = permutation.and_then(|p| p.best_section()) {
            out.insert(index);
        }
    }
    out
}

fn scenery_geometry<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp_index: usize,
    materials: &mut Materials,
    tris: &mut Vec<Triangle>,
) -> Result<Vec<Scenery>> {
    let scenario = Scenario::read(map)?;
    let markers = markers(&scenario);
    let block = scenario.block(BlockKind::Scenery);
    let mut objects = Vec::new();
    if block.is_empty() {
        return Ok(objects);
    }
    let ctx = tags::object::Context::read(map)?;
    let mut models = HashMap::new();
    let mut modes = HashMap::new();
    for m in markers.iter().filter(|m| m.block == BlockKind::Scenery) {
        let row = block
            .entry(m.index)
            .context("scenery placement outside block")?;
        let id: [u8; 8] = row[0x28..0x30].try_into()?;
        let in_bsp = super::placement_in_bsp(row, bsp_index)
            .with_context(|| format!("scenery placement {}", m.index))?;
        if !in_bsp || row[4] & (1 << 6) != 0 {
            continue;
        }
        if row[0x24] & 1 != 0 {
            materials.warnings.push(format!("Scenery {} has a mirrored placement: excluded because its mirror axis is unverified.",m.index));
            continue;
        }
        let Some(tag) = m.object else {
            continue;
        };
        let variant = u32::from_le_bytes(row[0x34..0x38].try_into()?);
        let key = (tag, variant);
        if let std::collections::hash_map::Entry::Vacant(entry) = modes.entry(key) {
            let resolved = ctx
                .resolve_object(tag)
                .with_context(|| format!("scenery placement {}, object {tag:?}", m.index))?;
            let Some(mut selection) = resolved.model else {
                entry.insert(None);
                continue;
            };
            if variant != 0 {
                selection = ctx.resolve_model(selection.id, tags::wire::StringId(variant))?;
            }
            let Some(mode) = selection.render_model.as_ref().map(|m| m.id) else {
                entry.insert(None);
                continue;
            };
            if let std::collections::hash_map::Entry::Vacant(entry) = models.entry(mode) {
                entry.insert(
                    RenderModelGeometry::read_in(map, mode, &mut Raw(files), Some(&ctx.meta))
                        .with_context(|| {
                            format!("scenery placement {}, render model {mode:?}", m.index)
                        })?,
                );
            }
            let sections = caster_sections(&models[&mode], &selection, &mut materials.warnings);
            entry.insert(Some((mode, sections)));
        }
        let Some((mode, casters)) = &modes[&key] else {
            continue;
        };
        let model = &models[mode];
        let mut header = [0u8; tags::records::ModeGeometryHeader::SIZE];
        model.header.encode_into(&mut header)?;
        let checksum = u32::from_le_bytes(header[8..12].try_into()?);
        let shaders: Vec<_> = model.materials.iter().map(|m| m.shader.id).collect();
        let label = format!(
            "scenery {} ({})",
            m.index,
            model.name.as_deref().unwrap_or("unnamed")
        );
        let mut sections = Vec::new();
        for (index, s) in model.sections.iter().enumerate() {
            let position: Vec<_> = s
                .vertices
                .positions
                .iter()
                .map(|&p| model_to_world(m, p))
                .collect();
            if casters.contains(&index) {
                add_section(
                    map,
                    files,
                    materials,
                    &s.geometry,
                    &s.vertices,
                    &shaders,
                    true,
                    &position,
                    tris,
                )?;
            }
            let triangles = s
                .geometry
                .parts
                .iter()
                .filter(|p| p.is_drawn() && p.kind != scenario_edit::geometry::PART_TRANSPARENT)
                .flat_map(|p| s.geometry.part_triangles(p))
                .collect();
            let mut record = [0; tags::records::ModeSection::SIZE];
            s.wire.encode_into(&mut record)?;
            let opaque_count = usize::from(u16::from_le_bytes([record[0x10], record[0x11]]));
            sections.push(ScenerySection {
                index,
                position,
                triangles,
                opaque_count,
            });
        }
        objects.push(Scenery {
            id,
            label,
            sections,
            checksum,
        });
    }
    Ok(objects)
}

/// One render triangle for live GI's transport (`lighting::gi`): its
/// material index (see [`GiGeometry::shaders`]) and the cluster that draws
/// it (`None` for a placement, whose cluster the caller looks up).
pub(in crate::lighting) struct GiTri {
    pub positions: [Vec3; 3],
    pub uv: [[f32; 2]; 3],
    pub material: usize,
    pub cluster: Option<usize>,
}

/// The BSP's render geometry with each material's cutout, read as the
/// split's casters are (`world_geometry`), keeping each triangle's cluster.
pub(in crate::lighting) struct GiGeometry {
    pub tris: Vec<GiTri>,
    /// The triangles of the world's water materials, which take no part in
    /// `tris`' trace: the bake's water senders.
    pub water: Vec<GiTri>,
    /// The shader of each material index.
    pub shaders: Vec<TagId>,
    pub warnings: Vec<String>,
    coverage: Vec<Coverage>,
}

impl GiGeometry {
    pub fn covers(&self, material: usize, uv: [f32; 2]) -> bool {
        self.coverage.get(material).is_some_and(|c| c.covers(uv))
    }

    /// What [`GiGeometry::covers`] says for `material` at every point, or
    /// `None` where its cutout decides (`light_bake::Cutout::uniform`).
    pub fn uniform(&self, material: usize) -> Option<bool> {
        match self.coverage.get(material) {
            Some(Coverage::Solid) => Some(true),
            Some(Coverage::Mask(_)) => None,
            Some(Coverage::Empty) | None => Some(false),
        }
    }

    /// `material`'s coverage as the tracer's mask holds it: sampled on its
    /// cutout's grid (`mask::Mask::grid`, a texel of its image a cell).
    pub fn sampled(&self, material: usize) -> light_bake::mask::Coverage {
        let [w, h] = self.coverage.get(material).map_or([1, 1], Coverage::grid);
        light_bake::mask::Coverage::sample(w, h, |uv| self.covers(material, uv))
    }
}

/// `palette` is the disc executable's scene palette
/// (`tags::lighting::scene_palette`), which palettised cutouts read.
pub(in crate::lighting) fn gi_geometry<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: &StructureRender,
    palette: Option<&[u32; 256]>,
) -> Result<GiGeometry> {
    let shaders = bsp_shaders(map, bsp.tag)?;
    let mut materials = Materials::for_gi(map, palette)?;
    let sections = structure_sections(map, files, bsp)?;
    let mut tris = Vec::new();
    let mut water = Vec::new();
    let mut out = Vec::new();
    let take = |tris: &mut Vec<GiTri>, out: &mut Vec<Triangle>, cluster: Option<usize>| {
        tris.extend(out.drain(..).map(|t| GiTri { positions: t.positions, uv: t.uv, material: t.material, cluster }));
    };
    for (c, cluster) in bsp.clusters.iter().enumerate() {
        if let Some(section) = sections.cluster(c, &cluster.geometry, &mut Raw(files), Some(shaders.len()))? {
            let v = section.vertices(None)?;
            add_section(map, files, &mut materials, &section, &v, &shaders, false, &v.positions, &mut out)?;
            take(&mut tris, &mut out, Some(c));
            take(&mut water, &mut materials.water_tris, Some(c));
        }
    }
    for (i, instance) in bsp.instances.iter().enumerate() {
        let def = usize::try_from(instance.definition).context("negative placement definition")?;
        let d = bsp.instance_definitions.get(def).with_context(|| format!("placement {i} has no definition {def}"))?;
        let Some(section) = sections.definition(def, &d.geometry, &mut Raw(files), Some(shaders.len()))? else { continue };
        let v = section.vertices(None)?;
        let positions = v.positions.iter().map(|&p| placed_position(instance, p)).collect::<Vec<_>>();
        add_section(map, files, &mut materials, &section, &v, &shaders, false, &positions, &mut out)?;
        take(&mut tris, &mut out, None);
        take(&mut water, &mut materials.water_tris, None);
    }
    Ok(GiGeometry { tris, water, shaders: materials.shaders(), warnings: materials.warnings, coverage: materials.coverage })
}

/// The BSP's drawn triangles with their lightmap coordinates, vertex
/// normals and BSP material index (the index into [`bsp_shaders`], which
/// is returned beside them), as a converted level's bake reads them
/// (`light_bake::level`): every drawn part of each cluster's section, then
/// of each placement's definition (no cluster: the caller looks it up). A
/// section with no lightmap stream gives none.
pub(in crate::lighting) fn drawn_tris<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bsp: &StructureRender,
) -> Result<(Vec<light_bake::level::DrawnTri>, Vec<TagId>)> {
    let shaders = bsp_shaders(map, bsp.tag)?;
    let sections = structure_sections(map, files, bsp)?;
    let mut out = Vec::new();
    let mut take = |section: &Section, v: &Vertices, positions: &[Vec3], normals: Option<Vec<Vec3>>, cluster: Option<u32>| {
        if v.lightmap_texcoords.len() != positions.len() {
            return;
        }
        let normals = normals.filter(|n| n.len() == positions.len());
        for part in section.parts.iter().filter(|p| p.is_drawn()) {
            for tri in section.part_triangles(part) {
                let i = tri.map(usize::from);
                if i.iter().any(|&k| k >= positions.len()) {
                    continue;
                }
                out.push(light_bake::level::DrawnTri {
                    p: i.map(|k| positions[k]),
                    normal: normals.as_ref().map(|n| i.map(|k| n[k])),
                    lightmap_uv: i.map(|k| v.lightmap_texcoords[k]),
                    material: u32::from(part.material),
                    cluster,
                });
            }
        }
    };
    for (c, cluster) in bsp.clusters.iter().enumerate() {
        if let Some(section) = sections.cluster(c, &cluster.geometry, &mut Raw(files), Some(shaders.len()))? {
            let v = section.vertices(None)?;
            take(&section, &v, &v.positions, Some(v.normals.clone()), Some(c as u32));
        }
    }
    for (i, instance) in bsp.instances.iter().enumerate() {
        let def = usize::try_from(instance.definition).context("negative placement definition")?;
        let d = bsp.instance_definitions.get(def).with_context(|| format!("placement {i} has no definition {def}"))?;
        let Some(section) = sections.definition(def, &d.geometry, &mut Raw(files), Some(shaders.len()))? else { continue };
        let v = section.vertices(None)?;
        let positions: Vec<Vec3> = v.positions.iter().map(|&p| placed_position(instance, p)).collect();
        // A placement's normals turn with it.
        let normals = v.normals.iter().map(|&n| instance.rotate(n)).collect();
        take(&section, &v, &positions, Some(normals), None);
    }
    Ok((out, shaders))
}

#[cfg(test)]
/// Geometric shadow caster for the forward model's independent area fixture.
pub(super) fn test_roof(x_edge: f32, z: f32) -> impl Fn(Vec3, Vec3, f32) -> [bool; 2] {
    let corners = [
        [-10., -10., z],
        [x_edge, -10., z],
        [x_edge, 10., z],
        [-10., 10., z],
    ];
    let triangles = [[0, 1, 2], [2, 3, 0]].map(|indices| Triangle {
        positions: indices.map(|i| corners[i]),
        uv: [[0.; 2]; 3],
        material: 0,
    });
    let scene = Scene {
        world: Bvh::new(vec![]),
        scenery: Bvh::new(Vec::from(triangles)),
        coverage: vec![Coverage::Solid],
        light: None,
        selected_clusters: vec![],
        objects: vec![],
        warnings: vec![],
        world_triangles: 0,
        scenery_triangles: 2,
    };
    move |origin, dir, limit| scene.visible_to(origin, dir, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighting_skies_keep_the_signed_direction_and_use_only_permitted_fallbacks() {
        let d = receiver_to_sky(std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_4);
        assert!(d[0].abs() < 1e-6 && d[1] > 0.70 && d[2] < -0.70);
        // The solver's sky ray is the one conversion every sun uses, towards
        // the sun, and Delta Approach's light is the census's vector.
        let (yaw, pitch) = ((-50.0f32).to_radians(), 35.0f32.to_radians());
        assert_eq!(receiver_to_sky(yaw, pitch), scenario_edit::scene::to_sun(yaw, pitch));
        let delta = receiver_to_sky(yaw, pitch);
        assert!((delta[0] - 0.527).abs() < 1e-3 && (delta[1] + 0.628).abs() < 1e-3 && (delta[2] - 0.574).abs() < 1e-3, "{delta:?}");
        let flags = [Some(16), Some(0), None];
        assert_eq!(lighting_sky(0, 1, None, &flags), Some(0));
        assert_eq!(lighting_sky(-1, 0, Some(1), &flags), Some(1));
        assert_eq!(lighting_sky(-1, 0, None, &flags), None);
        assert_eq!(lighting_sky(-1, 1, None, &flags), Some(1));
        assert_eq!(lighting_sky(-1, -1, Some(1), &flags), Some(1));
        assert_eq!(lighting_sky(2, -1, Some(1), &flags), None);
    }

    #[test]
    fn shadow_rays_cross_cutouts_and_end_at_the_light() {
        let panel = |x: f32, z: f32, material| Triangle {
            positions: [[x, 0., z], [x + 1., 0., z], [x, 1., z]],
            uv: [[0., 0.], [1., 0.], [0., 1.]],
            material,
        };
        // More than one leaf. The first world triangle is a cutout.
        let world = Bvh::new(
            (0..12)
                .map(|i| panel(i as f32, 1., if i == 0 { 1 } else { 0 }))
                .collect(),
        );
        let scene = Scene {
            world,
            scenery: Bvh::new(vec![panel(0., 2., 0)]),
            coverage: vec![Coverage::Solid, mask::invented_cutout()],
            world_triangles: 12,
            scenery_triangles: 1,
            light: None,
            selected_clusters: vec![],
            objects: vec![],
            warnings: vec![],
        };
        let up = [0., 0., 1.];
        assert_eq!(
            scene.visible_to([0.1, 0.1, 0.], up, 2.),
            [true, true],
            "finite segment ends on the scenery"
        );
        assert_eq!(
            scene.visible_to([0.1, 0.1, 0.], up, 3.),
            [true, false],
            "only scenery blocks through the cutout"
        );
        assert_eq!(
            scene.visible_to([0.75, 0.1, 0.], up, 3.),
            [false, false],
            "opaque texel of the same triangle"
        );
        assert_eq!(
            scene.visible_to([11.1, 0.1, 0.], up, f32::INFINITY),
            [false, false],
            "far BVH leaf"
        );
        assert_eq!(
            scene.visible_to([11.1, 0.1, 2.], [0., 0., -1.], 3.),
            [false, false],
            "back face also occludes"
        );
    }
}

