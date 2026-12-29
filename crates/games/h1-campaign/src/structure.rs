//! Each Halo 1 structure BSP of a level, in Halo 1's order, converted into
//! newly allocated `sbsp`/`ltmp` tags under its source name. Each pair
//! holds the converted collision, render geometry, materials, MOPP
//! and lightmap (docs/games/h1/multiplayer/multiplayer.md, "The converted structure
//! BSP"), plus AI pathfinding generated from the collision
//! (`pathfind::generate`, docs/formats/tags/pathfinding.md) at `sbsp+0xc4`.

mod scenery;

use std::collections::BTreeMap;

use h1_convert::structure::{self, Mesh, Section, Structure, Templates};
use h1_convert::structure::wide::WideRun;
use h1_map::H1Map;
use h1_objects::base::Base;
use map::build::{TagPayload, TagSet};
use map::TagId;
use tags::collision::Bsp;
use tags::pathfinding::PathfindingData;

use crate::{Report, Result, invalid};

/// `sbsp+0xc4`: the pathfinding data block (one `0x74` element).
pub const PATHFINDING: u32 = 0xc4;

/// One converted BSP, ready to write.
pub struct Prepared {
    /// Halo 1 BSP index.
    pub index: usize,
    /// Halo 1 BSP tag name.
    pub name: String,
    pub collision: Bsp,
    /// Collision-only instances for this BSP's permanent scenery.
    pub instances: h1_convert::instances::Instances<Bsp>,
    /// Source scenery placement index to the matching visual shape.
    pub scenery_variants: std::collections::HashMap<usize, String>,
    pub collision_materials: usize,
    pub sections: Vec<Section>,
    /// On the wide render path, each cluster's run and why the level took
    /// the path (`h1_convert::structure::wide::pack`); `sections` then holds
    /// each run's part table. `None` on the retail path.
    pub wide: Option<(Vec<WideRun>, String)>,
    /// Per structure material, the base material it draws with.
    pub materials: Vec<usize>,
    /// Per structure material, its base material and Halo 1 shader name.
    pub picks: Vec<(usize, String)>,
    /// Halo 1's own textures on copies of the picked shaders
    /// (`h1_convert::textures`).
    pub textures: h1_convert::textures::Retexture,
    pub bounds: [f32; 6],
    /// The vehicle floor and ceiling (Halo 1's `sbsp+0x10`, `+0x14`).
    pub vehicle_limits: (f32, f32),
    pub mopp: Vec<u8>,
    pub checksum: u32,
    pub templates: Templates,
    /// The cluster lightmap pages cut from Halo 1's lightmap bitmap
    /// (`h1_convert::clusters::lightmap_bitmap`), and its tag name.
    pub lightmap: Option<(String, h1_assets::models::Converted)>,
    pub pathfinding: PathfindingData,
    /// Per cluster, its background sound and sound environment (indices
    /// into the level's palettes, -1 none), and per collision leaf its
    /// cluster (`h1_convert::clusters::sound_zones`).
    pub sound_clusters: Vec<[i16; 2]>,
    pub sound_leaves: Vec<u16>,
    /// Halo 1's portals and each cluster's list of them
    /// (`h1_convert::clusters::portals`).
    pub visibility: h1_convert::clusters::Visibility,
    /// Per cluster, whether it names no sky: Halo 1 fogs those with the
    /// level's indoor fog (`h1_convert::clusters::skyless`).
    pub skyless: Vec<bool>,
}

/// Counts for one BSP.
#[derive(Debug, Clone, Default)]
pub struct BspReport {
    pub index: usize,
    pub clusters: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub materials: usize,
    pub surfaces: usize,
    pub lightmap_pages: usize,
    pub sectors: usize,
    pub links: usize,
    pub flipped: bool,
    /// Shader copies drawing Halo 1's textures, Halo 1 bitmaps converted
    /// for them, and notes from shader conversion.
    pub textures: (usize, usize, Vec<String>),
    /// Halo 1's portals, kept (`h1_convert::clusters::portals`).
    pub portals: usize,
}

impl std::fmt::Display for BspReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "bsp {}: {} cluster(s), {} vertices, {} triangles, {} materials, {} collision surfaces, \
             {} lightmap pages, pathfinding {} sectors / {} links, Halo 1 textures on {} shader \
             copies ({} bitmaps, {} notes), {} portals{}",
            self.index,
            self.clusters,
            self.vertices,
            self.triangles,
            self.materials,
            self.surfaces,
            self.lightmap_pages,
            self.sectors,
            self.links,
            self.textures.0,
            self.textures.1,
            self.textures.2.len(),
            self.portals,
            if self.flipped {
                ", winding flipped"
            } else {
                ""
            }
        )
    }
}

/// FNV-1a over the render positions: the structure checksum the BSP, its
/// lightmap and its pathfinding agree on.
/// On the wide render path the positions are the runs' (`runs`), the
/// sections being part tables with none.
fn fnv(sections: &[Section], runs: &[WideRun]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for vertices in sections.iter().map(|s| &s.vertices).chain(runs.iter().map(|r| &r.vertices)) {
        for v in vertices {
            for f in v.position {
                for b in f.to_le_bytes() {
                    h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
                }
            }
        }
    }
    h
}

/// Prepares every Halo 1 BSP, in Halo 1's order, so `switch_bsp`, zone
/// and placement BSP indices keep their meaning.
pub fn prepare_all(
    h1: &H1Map,
    base: &Base,
    ambience: &h1_convert::ambience::Ambience,
    report: &mut Report,
) -> Result<Vec<Prepared>> {
    let refs = h1.structure_bsps()?;
    let parents = scenery::attachment_parents(h1);
    let mut out = Vec::new();
    for (i, r) in refs.iter().enumerate() {
        let p = prepare(h1, r, i, base, ambience, &parents)?;
        report.bsps.push(BspReport {
            index: i,
            clusters: p.sections.len().max(1),
            vertices: p.sections.iter().map(|s| s.vertices.len()).sum::<usize>() + p.runs().iter().map(|r| r.vertices.len()).sum::<usize>(),
            triangles: p.sections.iter().map(|s| s.indices.len() / 3).sum::<usize>() + p.runs().iter().map(|r| r.indices.len() / 3).sum::<usize>(),
            materials: p.materials.len(),
            surfaces: p.collision.surfaces.len(),
            lightmap_pages: p.lightmap.as_ref().map_or(0, |_| {
                p.sections.iter().filter(|s| s.page.is_some()).count()
            }),
            sectors: p.pathfinding.sectors.len(),
            links: p.pathfinding.links.len(),
            flipped: false,
            portals: p.visibility.portals.len(),
            textures: (
                p.textures.copies.len(),
                p.textures.bitmaps.len(),
                p.textures.notes.clone(),
            ),
        });
        out.push(p);
    }
    Ok(out)
}

fn prepare(
    h1: &H1Map,
    r: &h1_map::BspRef,
    index: usize,
    base: &Base,
    ambience: &h1_convert::ambience::Ambience,
    parents: &std::collections::HashSet<i16>,
) -> Result<Prepared> {
    let src = h1.structure_bsp(r)?;
    let [col] = src
        .collision_bsps()?
        .try_into()
        .map_err(|_| invalid(format!("bsp {index}: not one collision BSP")))?;
    let collision = h1_convert::collision::convert(&col)
        .map_err(|e| h1_convert::collision::past_u16(&h1.header().name, &col, e))?;
    let largest = collision
        .surfaces
        .iter()
        .map(|s| s.material)
        .filter(|&m| m != u16::MAX)
        .max()
        .map_or(0, |m| usize::from(m) + 1);
    let collision_materials = src.collision_materials()?.len();
    if largest > collision_materials {
        return Err(invalid("surface outside source collision material palette"));
    }

    let name_of = |r: h1_map::TagRef| -> h1_convert::Result<String> {
        h1.tag(r.id).map(|t| t.name.clone()).map_err(|e| {
            h1_convert::Error::no_rebuild(&h1.header().name, "structure", format!("lightmap material shader: {e}"))
        })
    };
    let mut meshes: Vec<Mesh> = structure::meshes(&src, name_of)?;
    structure::fix_winding(&mut meshes);
    let no_draw = h1_convert::textures::drop_no_draw_meshes(h1, &mut meshes);
    let mut index_of: BTreeMap<String, u16> = BTreeMap::new();
    let mut names = Vec::new();
    let material: Vec<u16> = meshes
        .iter()
        .map(|m| {
            *index_of.entry(m.shader.clone()).or_insert_with(|| {
                names.push(m.shader.clone());
                (names.len() - 1) as u16
            })
        })
        .collect();
    let laid = h1_convert::clusters::lay_out(h1, &src, &mut meshes, &material, col.planes.len())?;
    let sections = laid.sections;
    let wide = laid.wide;
    // Ambient sound: the scenario's palettes are rebuilt, so every entry
    // up to the engine's bound is written (`scenario::write`).
    let written = h1_convert::ambience::written(ambience);
    let (sound_clusters, sound_leaves) =
        h1_convert::clusters::sound_zones(&src, collision.leaves.len(), |z| {
            ambience.index(index, z, written)
        })?;

    let templates = Templates::default();
    let picks: Vec<_> = names.into_iter().enumerate().collect();
    let materials = (0..picks.len()).collect();
    let mut textures = h1_convert::textures::stored_bsp(
        h1,
        &base.materials,
        &base.model_shader.library,
        &picks,
        &src.collision_materials()?,
    )?;
    textures
        .notes
        .extend(no_draw.iter().map(|n| h1_convert::textures::no_draw_note(n)));
    // The render path the BSP takes, and why, either way.
    textures.notes.push(structure::wide::note(wide.as_ref()));

    let skyless = h1_convert::clusters::skyless(&src)?;
    let lightmap = h1_convert::clusters::lightmap_bitmap(h1, &src, &laid.pages)?
        .map(|(name, _, bitmap)| (name, bitmap));
    let (instances, scenery_variants) = scenery::instances(
        h1, src.world_bounds(), parents, &base.materials, &mut textures.collision,
    )?;
    let collision_materials = textures.collision.len();
    let mopp = instances.level_mopp(&collision).map_err(h1_convert::Error::from)?;
    let checksum = fnv(&sections, wide.as_ref().map_or(&[][..], |(runs, _)| runs.as_slice()));
    let pathfinding = pathfind::generate::generate(
        &collision, instances.placements.len(), checksum, &Default::default(),
    )
        .map_err(|e| invalid(format!("bsp {index} pathfinding: {e:?}")))?;
    Ok(Prepared {
        index,
        name: r.name.clone(),
        collision,
        instances,
        scenery_variants,
        collision_materials,
        sections,
        wide,
        materials,
        picks,
        textures,
        bounds: src.world_bounds(),
        vehicle_limits: src.vehicle_limits(),
        mopp,
        checksum,
        templates,
        lightmap,
        pathfinding,
        sound_clusters,
        visibility: laid.visibility,
        sound_leaves,
        skyless,
    })
}

impl Prepared {
    /// The wide render path's runs, one per cluster; none on the retail
    /// path.
    pub fn runs(&self) -> &[WideRun] {
        self.wide.as_ref().map_or(&[][..], |(runs, _)| runs.as_slice())
    }

    /// Each cluster's bounds: its section's, or on the wide render path its
    /// run's.
    pub fn cluster_bounds(&self) -> Vec<[f32; 6]> {
        structure::wide::cluster_bounds(&self.sections, self.wide.as_ref().map(|(runs, _)| runs.as_slice()))
    }

    /// Each cluster's centroid (the middle of its vertices' bounds), for
    /// the scenario's per-cluster data; one at the origin with none.
    pub fn centroids(&self) -> Vec<[f32; 3]> {
        if self.sections.is_empty() {
            return vec![[0.0; 3]];
        }
        self.cluster_bounds()
            .into_iter()
            .map(|b| {
                [
                    (b[0] + b[1]) / 2.0,
                    (b[2] + b[3]) / 2.0,
                    (b[4] + b[5]) / 2.0,
                ]
            })
            .collect()
    }

    /// Each cluster's atmosphere (`+0x6f`): `indoor` on the skyless ones,
    /// none (`0xff`) on the rest.
    pub fn atmosphere(&self, indoor: Option<u8>) -> Vec<u8> {
        self.skyless
            .iter()
            .map(|&s| indoor.filter(|_| s).unwrap_or(0xff))
            .collect()
    }

    /// Writes the BSP and lightmap into new `sbsp`/`ltmp` slots,
    /// the lightmap bitmap as a new tag, and the pathfinding into the BSP.
    /// `indoor` is the scenario's atmosphere element holding the level's
    /// indoor fog, which every skyless cluster names (`None`: there is
    /// none, and every cluster takes its sky's fog). Returns the BSP
    /// section's index.
    pub fn write(
        &self,
        set: &mut TagSet,
        sbsp: TagId,
        ltmp: TagId,
        sounds: &h1_convert::ambience::Installed,
        indoor: Option<u8>,
    ) -> Result<usize> {
        let lightmap_bitmap = match &self.lightmap {
            Some((name, bm)) => bm
                .clone()
                .install(set, &format!("{name}_h2_{}", self.index))?,
            None => TagId::NULL,
        };
        // Halo 1's own textures: new bitmaps and shader copies (shared with
        // the level's other BSPs by name), and the material heads naming
        // them.
        let (templates, materials) = self.textures.install(set, &self.templates, &self.picks)?;
        let sound = h1_convert::structure::Sound {
            backgrounds: sounds.backgrounds.clone(),
            environments: sounds.environments.clone(),
            clusters: self.sound_clusters.clone(),
            leaves: self.sound_leaves.clone(),
        };
        let s = Structure {
            collision: &self.collision,
            collision_materials: self.collision_materials,
            sections: &self.sections,
            materials: &materials,
            bounds: self.bounds,
            vehicle_limits: self.vehicle_limits,
            mopp: &self.mopp,
            checksum: self.checksum,
            templates: &templates,
            lightmap_bitmap,
            sound: &sound,
            visibility: &self.visibility,
            atmosphere: &self.atmosphere(indoor),
        };
        let section = match &self.wide {
            None => s.write(set, sbsp, ltmp)?,
            Some((runs, _)) => self.write_wide(set, &s, sbsp, ltmp, runs)?,
        };
        let element = pathfind::build::element(&self.pathfinding)
            .map_err(|e| invalid(format!("bsp {} pathfinding: {e}", self.index)))?;
        let tag = set
            .tag_mut(sbsp)
            .ok_or_else(|| invalid("no sbsp in its slot"))?;
        let TagPayload::Built(root) = &mut tag.payload else {
            return Err(invalid("the converted sbsp should be built"));
        };
        let clusters = scenery::clusters(&self.instances.placements, self.cluster_bounds().into_iter())?;
        self.instances
            .write_instances(root, TagId::NULL, &clusters)
            .map_err(h1_convert::Error::from)?;
        root.fixups.retain(|f| f.offset != PATHFINDING);
        root.block(PATHFINDING, 1, element);
        Ok(section)
    }

    /// The wide render path's write (docs/engine/wide-geometry.md, "The
    /// neutral entry"): the `sbsp` with each cluster's part table
    /// (`Structure::write_wide`), and the BSP's render-only `wgeo` tag
    /// through `level_geo::entry`, for scenario structure slot
    /// [`Self::index`], at the `sbsp`'s path, where a build from the store
    /// finds it (`tags::repo::companion`).
    fn write_wide(&self, set: &mut TagSet, s: &Structure<'_>, sbsp: TagId, ltmp: TagId, runs: &[WideRun]) -> Result<usize> {
        let (section, sections) = s.write_wide(set, sbsp, ltmp, runs)?;
        structure::wide::write_wgeo(set, sbsp, self.index as u32, sections, None)
            .map_err(|e| invalid(format!("bsp {} ({}): {e}", self.index, self.name)))?;
        Ok(section)
    }
}
