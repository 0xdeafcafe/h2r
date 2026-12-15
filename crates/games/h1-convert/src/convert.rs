//! Halo 1 multiplayer geometry, objects and placements
//! (docs/games/h1/multiplayer/multiplayer.md, "Converting a map").
//!
//! [`multiplayer::level_set`] writes the level trees for the store. The
//! cache comparison tests use [`halo1::prepare_halo1`] with a retail map.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek};

use content_hash::Sha256;
use h1_map::H1Map;
use map::build::TagSet;
use map::{Map, TagId};
use scenario_edit::Scenario;

use crate::apply::{Applied, apply};
use crate::structure::{Mesh, Section, Structure, Templates};
use crate::{Error, Result, collision, placements, slots, structure};

pub mod halo1;
pub mod multiplayer;

/// Size of a collection's (`itmc`, `vehc`) root.
pub const COLLECTION_ROOT: usize = 0xc;
/// Size of a collection entry.
pub const COLLECTION_ENTRY: usize = 0x10;

/// The structure's Havok MOPP code (`sbsp+0x1e0`), from
/// `mopp::build_structure`: the block's bytes, one byte per element. It
/// keys structure surfaces by a 16-bit index, so a structure with more
/// surfaces than that is refused rather than written with surfaces
/// physics can't hit.
pub fn structure_mopp(bsp: &tags::collision::Bsp) -> Result<Vec<u8>> {
    structure_mopp_in(bsp, None)
}

/// As [`structure_mopp`], with an optional play volume in structure bounds order.
pub fn structure_mopp_in(bsp: &tags::collision::Bsp, bounds: Option<[f32; 6]>) -> Result<Vec<u8>> {
    if bsp.surfaces.len() > 0x1_0000 {
        return Err(Error::TooManySurfaces(bsp.surfaces.len()));
    }
    let region = bounds.map(|[x0, x1, y0, y1, z0, z1]| mopp::Aabb {
        min: [x0, y0, z0],
        max: [x1, y1, z1],
    });
    Ok(mopp::build::build_structure_in(bsp, region))
}

/// Halo 1's multiplayer maps: internal name, display name, and the Halo 2
/// map used as the base when none is given. The base gives the sky, the
/// item and vehicle collections and the globals. Maps with vehicles take
/// Coagulation, which has most of Halo 2's vehicle collections (warthog,
/// ghost, banshee).
/// Waterworks would suit the snowy ones, but Sidewinder's placements grow
/// its metadata past the engine's tag memory. The rest keep Beaver Creek's
/// sky.
pub const MAPS: [(&str, &str, &str); 19] = [
    ("beavercreek", "Battle Creek", "beavercreek"),
    ("bloodgulch", "Blood Gulch", "coagulation"),
    ("boardingaction", "Boarding Action", "beavercreek"),
    ("carousel", "Derelict", "beavercreek"),
    ("chillout", "Chill Out", "beavercreek"),
    ("damnation", "Damnation", "beavercreek"),
    ("dangercanyon", "Danger Canyon", "coagulation"),
    ("deathisland", "Death Island", "coagulation"),
    ("gephyrophobia", "Gephyrophobia", "coagulation"),
    ("hangemhigh", "Hang 'Em High", "beavercreek"),
    ("icefields", "Ice Fields", "coagulation"),
    ("infinity", "Infinity", "coagulation"),
    ("longest", "Longest", "beavercreek"),
    ("prisoner", "Prisoner", "beavercreek"),
    ("putput", "Chiron TL-34", "beavercreek"),
    ("ratrace", "Rat Race", "beavercreek"),
    ("sidewinder", "Sidewinder", "coagulation"),
    ("timberland", "Timberland", "coagulation"),
    ("wizard", "Wizard", "beavercreek"),
];

/// The display name and default base of a Halo 1 map, if it is one of
/// [`MAPS`].
pub fn known(map: &str) -> Option<(&'static str, &'static str)> {
    MAPS.iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(map))
        .map(|&(_, d, b)| (d, b))
}

/// The converted map's name: `h1_<map>`.
pub fn map_name(h1: &str) -> String {
    format!("h1_{}", h1.to_ascii_lowercase())
}

/// The converted map's scenario path.
pub fn scenario_path(h1: &str) -> String {
    let n = map_name(h1);
    format!("scenarios\\multi\\{n}\\{n}")
}

/// The Halo 1 map's multiplayer placements, counted as the source holds
/// them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceCounts {
    /// Starting locations.
    pub spawns: usize,
    /// Netgame flags.
    pub flags: usize,
    /// Netgame equipment (item spawns).
    pub items: usize,
    /// Vehicle placements.
    pub vehicles: usize,
}

/// What [`prepare`] found and will write.
pub struct Prepared {
    /// The Halo 1 map's name.
    pub h1_name: String,
    /// The display name for the map list.
    pub display_name: String,
    /// SHA-256 of the Halo 1 map file.
    pub source_sha256: Sha256,
    /// The placements written into the scenario.
    pub applied: Applied,
    /// Placements with no Halo 2 equivalent.
    pub dropped: Vec<String>,
    /// What the Halo 1 map has, to compare with what was placed.
    pub source: SourceCounts,
    /// The collision BSP, converted.
    pub collision: tags::collision::Bsp,
    /// Collision materials written.
    pub collision_materials: usize,
    /// Render sections, one cluster each: on the wide render path, each
    /// cluster's part table.
    pub sections: Vec<Section>,
    /// On the wide render path, each cluster's run and why the level took
    /// it ([`crate::structure::wide::pack`]); `None` on the retail path.
    pub wide: Option<(Vec<crate::structure::wide::WideRun>, String)>,
    /// Halo 1 shader name of each structure material.
    pub materials: Vec<String>,
    /// Source material index and Halo 1 shader path, in geometry order.
    pub material_shaders: Vec<(usize, String)>,
    /// Halo 1's own textures on copies of those shaders
    /// ([`crate::textures`]), added when the map is built.
    pub textures: crate::textures::Retexture,
    /// The level's own skies ([`crate::sky`]), in place of the base's.
    pub skies: crate::sky::Skies,
    /// The level's own background sounds and sound environments
    /// ([`crate::ambience`]), in place of the base's.
    pub ambience: crate::ambience::Ambience,
    /// Per cluster, the background sound and sound environment it plays
    /// (indices into the scenario's palettes as written, -1 none), and
    /// per collision leaf its cluster ([`crate::clusters::sound_zones`]).
    pub sound_clusters: Vec<[i16; 2]>,
    pub sound_leaves: Vec<u16>,
    /// Halo 1's portals and each cluster's list of them
    /// ([`crate::clusters::portals`]).
    pub visibility: crate::clusters::Visibility,
    /// Whether triangles were flipped to Halo 2's winding.
    pub flipped: bool,
    /// The base's trigger volumes, moved out of the level when built.
    pub trigger_volumes: usize,
    /// World bounds.
    pub bounds: [f32; 6],
    /// The vehicle floor and ceiling (Halo 1's `sbsp+0x10`, `+0x14`).
    pub vehicle_limits: (f32, f32),
    /// The converted lightmap: one page per lit cluster, cut from Halo 1's
    /// lightmap bitmap ([`crate::clusters::lightmap_bitmap`]) and the slot it takes (the base's own
    /// lightmap bitmap's, free once the lightmap is replaced). `None` when
    /// the Halo 1 structure has no lightmap bitmap or the base none to
    /// replace: then every cluster is unlit.
    pub lightmap: Option<Lightmap>,
    /// The converted Halo 1 objects, added first when the set is built
    /// ([`halo1::prepare_halo1`]).
    pub objects: Option<halo1::ObjectTags>,
    /// The index slot the first of them takes.
    objects_first: usize,
    /// HUD event text for the items rebuilt by the sandbox converter.
    pickup_text: Option<h1_assets::text::multiplayer::PickupText>,
    /// Halo 1's scenery ([`halo1::plan_scenery`]), written into the
    /// scenario by the fresh build; `None` places none.
    pub scenery: Option<halo1::Scenery>,
    pub(crate) fixtures: halo1::Fixtures,
    /// The Halo 1 sandbox's player biped (one of the added objects), made
    /// the unit of a multiplayer profile that picks the Chief (element 2)
    /// when the map is built ([`crate::globals::set_player_unit`]); `None`
    /// keeps the base's. Element 3, the Elite, stays the base's `elite_mp`:
    /// its graph holds every Halo 1 weapon and seat
    /// (docs/games/h1/multiplayer/multiplayer-sandbox.md, "The Elite").
    pub player_biped: Option<TagId>,
    /// The Halo 1 sandbox's first-person arms (one of the added tags),
    /// made both multiplayer players' arms when the map is built
    /// ([`crate::globals::set_player_hands`]); `None` keeps the base's. A
    /// Halo 1 map carries no Elite arms, so the Elite draws these too; the
    /// store's sandbox, which levels are played from, names Elite arms.
    pub player_hands: Option<TagId>,
    /// The Halo 1 sandbox's grenade types (their equipment and projectile
    /// among the added objects), written over the globals' when the map
    /// is built ([`crate::globals::set_grenades`]); empty keeps the base's.
    pub grenades: Vec<crate::globals::Grenade<TagId>>,
    /// The scenario with the placements applied.
    scenario: Scenario,
    /// The structure BSP and lightmap slots.
    sbsp: TagId,
    ltmp: TagId,
    templates: Templates,
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared")
            .field("h1_name", &self.h1_name)
            .field("sections", &self.sections.len())
            .field("materials", &self.materials.len())
            .finish_non_exhaustive()
    }
}

/// The converted lightmap bitmap and where it goes.
#[derive(Debug, Clone)]
pub struct Lightmap {
    /// The Halo 1 bitmap's tag name.
    pub source: String,
    /// Pages (images).
    pub pages: usize,
    /// The converted tag.
    pub bitmap: h1_assets::models::Converted,
    /// The base tag whose slot it takes, and that tag's name.
    pub slot: TagId,
    /// The name of the tag in that slot before.
    pub replaces: String,
}

/// The scenario's first BSP descriptor: the sbsp and ltmp datums, and the
/// element's address.
fn bsp_descriptor(scnr: &[u8], address: u32) -> Result<(u32, TagId, TagId)> {
    let word = |at: usize| -> Result<u32> {
        scnr.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4")))
            .ok_or(Error::Invalid("scenario BSP descriptor outside the tag"))
    };
    if word(0x210)? == 0 {
        return Err(Error::Invalid("the base scenario has no structure BSP"));
    }
    let at = word(0x214)?;
    let off = at.wrapping_sub(address) as usize;
    Ok((at, TagId(word(off + 0x14)?), TagId(word(off + 0x1c)?)))
}

/// Base scenario blocks of things placed for the base's own level that no
/// converted map wants, emptied ([`clear_base_blocks`]): `(offset, what)`.
/// D (Coagulation, every element's references by group): `+0x378` 2
/// `DECR` (decorator sets: the base's grass and rocks, placed by its own
/// clusters); the converted clusters name no decorator. The background
/// sound and sound environment palettes (`+0x250`, `+0x258`) name Halo
/// 1's instead ([`crate::ambience`]). `+0xe8` (0x6c each, D: 21 on
/// Coagulation, 10 on Beaver Creek) places light fixtures: `+0x00` an
/// index into the `ligh` palette at `+0xf0` (0x28 each, the tag at `+0`;
/// 6 and 2 entries), `+0x02` the object name (-1 on all), `+0x08` the
/// position, inside the base's level on both. Neither base's scenario
/// names a `deca` from any block (their 51 decals are effects'), so there
/// are no placed decals to empty.
pub const BASE_BLOCKS: [(usize, &str); 2] = [(0xe8, "light fixtures"), (0x378, "decorators")];

/// Empties each of [`BASE_BLOCKS`] in a scenario payload: count and
/// pointer zero. Returns the elements dropped, per block.
pub fn clear_base_blocks(scnr: &mut [u8]) -> Result<[u32; 2]> {
    let mut dropped = [0; 2];
    for (k, (at, _)) in BASE_BLOCKS.iter().enumerate() {
        let field = scnr
            .get_mut(*at..*at + 8)
            .ok_or(Error::Invalid("scenario root too small"))?;
        dropped[k] = u32::from_le_bytes(field[..4].try_into().expect("4"));
        field.fill(0);
    }
    Ok(dropped)
}

/// Scenario trigger volumes: count at `scnr+0x108`, elements at `+0x10c`,
/// stride `0x44` (E `0x0011c383`..`0x0011c392`). The engine builds a
/// volume's frame from `+0x0c` and `+0x18` (directions) and `+0x24` (its
/// origin) (E `0x0011c40c`..`0x0011c417`).
pub const TRIGGER_VOLUMES: usize = 0x108;
/// Trigger volume element size.
pub const TRIGGER_VOLUME: usize = 0x44;
/// Where [`park_trigger_volumes`] moves each volume's origin: far below any
/// level, so nothing is ever inside it.
pub const PARKED: [f32; 3] = [0.0, 0.0, -1.0e6];

/// Moves every trigger volume of a scenario payload (loaded at `address`)
/// out of the level. The base's volumes (kill zones, script triggers) are
/// shaped for its own geometry; removing them would break the indices that
/// scripts and the kill list hold, so they stay, unreachable. Returns how
/// many moved; volumes outside `scnr` are an error.
pub fn park_trigger_volumes(scnr: &mut [u8], address: u32) -> Result<usize> {
    let word = |b: &[u8], at: usize| -> Result<u32> {
        b.get(at..at + 4)
            .map(|w| u32::from_le_bytes(w.try_into().expect("4")))
            .ok_or(Error::Invalid("scenario trigger volumes outside the tag"))
    };
    let count = word(scnr, TRIGGER_VOLUMES)? as usize;
    if count == 0 {
        return Ok(0);
    }
    let first = word(scnr, TRIGGER_VOLUMES + 4)?.wrapping_sub(address) as usize;
    let end = first
        .checked_add(count * TRIGGER_VOLUME)
        .filter(|&e| e <= scnr.len())
        .ok_or(Error::Invalid("scenario trigger volumes outside the tag"))?;
    for e in scnr[first..end].as_chunks_mut::<TRIGGER_VOLUME>().0 {
        for (k, v) in PARKED.iter().enumerate() {
            e[0x24 + 4 * k..0x28 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
    }
    Ok(count)
}

/// Everything short of writing: the spawns and flags of `plan` onto the
/// base's scenario, the collision BSP, the render geometry and the base's
/// templates. [`halo1::prepare_halo1`] adds the objects.
fn prepare_plan<R: Read + Seek>(
    h1: &H1Map,
    source_sha256: Sha256,
    base: &mut Map<R>,
    plan: placements::Plan,
) -> Result<Prepared> {
    let scenario = Scenario::read(base)?;
    let scnr = base
        .scenario()
        .ok_or(Error::Invalid("the base has no scenario"))?;
    let (scnr_id, scnr_at) = (
        scnr.id,
        scnr.location
            .ok_or(Error::Invalid("base scenario has no data"))?
            .address,
    );
    let scnr_bytes = base.read_tag_bytes(scnr_id)?;
    let (_, sbsp, ltmp) = bsp_descriptor(&scnr_bytes, scnr_at)?;
    let trigger_volumes = park_trigger_volumes(&mut scnr_bytes.clone(), scnr_at)?;
    // Ambient sound: the palettes go into the base's storage, as many as
    // it holds (`ambience::patch_scenario`); each cluster names its zone's.
    let ambience = crate::ambience::read(h1)?;
    let room = crate::ambience::room(&scnr_bytes)?;
    ambience.check_capacity(&h1.header().name, room)?;
    let lightmap = slots::lightmap_bitmap(base, ltmp)?
        .map(|id| Ok::<_, map::Error>((id, base.tag(id)?.name.clone().unwrap_or_default())))
        .transpose()?;
    let input = PlanInput {
        scenario,
        sbsp,
        ltmp,
        lightmap,
        trigger_volumes,
        ambience,
        sky: crate::sky_shaders::sky_templates(base),
    };
    prepare_with(h1, source_sha256, input, plan, |materials, collision| {
        crate::textures::plan_bsp(h1, base, materials, collision)
    })
}

/// Destination slots and resource bindings for the same Halo 1 geometry
/// and placement conversion, whether editing a cache or writing loose tags.
struct PlanInput {
    scenario: Scenario,
    sbsp: TagId,
    ltmp: TagId,
    lightmap: Option<(TagId, String)>,
    trigger_volumes: usize,
    ambience: crate::ambience::Ambience,
    sky: crate::sky_shaders::SkyTemplates,
}

fn prepare_with(
    h1: &H1Map,
    source_sha256: Sha256,
    input: PlanInput,
    plan: placements::Plan,
    textures: impl FnOnce(&[(usize, String)], &[h1_map::TagRef]) -> Result<crate::textures::Retexture>,
) -> Result<Prepared> {
    let PlanInput {
        mut scenario,
        sbsp,
        ltmp,
        lightmap: lightmap_slot,
        trigger_volumes,
        ambience,
        sky,
    } = input;
    let h1_name = h1.header().name.clone();
    let display_name = known(&h1_name).map_or_else(|| h1_name.clone(), |(d, _)| d.to_owned());

    let mp = h1.multiplayer()?;
    let source = SourceCounts {
        spawns: mp.starting_locations.len(),
        flags: mp.flags.len(),
        items: mp.equipment.len(),
        vehicles: mp.vehicles.len(),
    };

    let refs = h1.structure_bsps()?;
    let [bsp] = refs.as_slice() else {
        return Err(Error::Invalid(
            "a multiplayer map should have one structure BSP",
        ));
    };
    let src = h1.structure_bsp(bsp)?;
    let [col] = src
        .collision_bsps()?
        .try_into()
        .map_err(|_| Error::Invalid("a structure BSP should have one collision BSP"))?;
    let collision = collision::convert(&col).map_err(|e| collision::past_u16(&h1_name, &col, e))?;
    let largest = collision
        .surfaces
        .iter()
        .map(|s| s.material)
        .filter(|&m| m != u16::MAX)
        .max()
        .map_or(0, |m| usize::from(m) + 1);
    let collision_materials = src.collision_materials()?.len();
    if largest > collision_materials {
        return Err(Error::Invalid(
            "surface outside source collision material palette",
        ));
    }

    let name_of = |r: h1_map::TagRef| -> Result<String> {
        h1.tag(r.id).map(|t| t.name.clone()).map_err(|e| {
            Error::no_rebuild(&h1.header().name, "structure", format!("lightmap material shader: {e}"))
        })
    };
    let mut meshes: Vec<Mesh> = structure::meshes(&src, name_of)?;
    let flipped = structure::fix_winding(&mut meshes);
    let no_draw = crate::textures::drop_no_draw_meshes(h1, &mut meshes);
    let mut index: BTreeMap<String, u16> = BTreeMap::new();
    let mut materials = Vec::new();
    let material: Vec<u16> = meshes
        .iter()
        .map(|m| {
            *index.entry(m.shader.clone()).or_insert_with(|| {
                materials.push(m.shader.clone());
                (materials.len() - 1) as u16
            })
        })
        .collect();
    let laid = crate::clusters::lay_out(h1, &src, &mut meshes, &material, col.planes.len())?;
    let sections = laid.sections;
    let wide = laid.wide;

    let written = [ambience.backgrounds.len(), ambience.environments.len()];
    let (sound_clusters, sound_leaves) =
        crate::clusters::sound_zones(&src, collision.leaves.len(), |z| {
            ambience.index(0, z, written)
        })?;
    let templates = Templates::default();
    let material_shaders: Vec<_> = materials.iter().cloned().enumerate().collect();
    let mut textures =
        textures(&material_shaders, &src.collision_materials()?)?;
    textures
        .notes
        .extend(no_draw.iter().map(|n| crate::textures::no_draw_note(n)));
    // The render path the level takes, and why, either way.
    textures.notes.push(match &wide {
        None => "render: retail sections in the sbsp (every cluster fits one section's u16 indices)".to_owned(),
        Some((_, why)) => format!("render: wide sections in a wgeo render block, the sbsp keeping each cluster's part table ({why})"),
    });

    let lightmap = match (
        crate::clusters::lightmap_bitmap(h1, &src, &laid.pages)?,
        lightmap_slot,
    ) {
        (Some((source, bm, bitmap)), Some((slot, replaces))) => Some(Lightmap {
            source,
            pages: bm.images.len(),
            bitmap,
            slot,
            replaces,
        }),
        (Some((source, _, _)), None) => {
            return Err(Error::no_rebuild(
                &h1.header().name,
                source,
                "base structure has no lightmap bitmap slot",
            ));
        }
        (None, _) => None,
    };
    let applied = apply(&mut scenario, &plan)?;

    Ok(Prepared {
        h1_name,
        display_name,
        source_sha256,
        applied,
        dropped: plan.dropped,
        source,
        collision,
        collision_materials,
        sections,
        wide,
        materials,
        material_shaders,
        textures,
        skies: crate::sky::Skies {
            templates: sky,
            ..crate::sky::read(h1)?
        },
        ambience,
        sound_clusters,
        visibility: laid.visibility,
        sound_leaves,
        flipped,
        trigger_volumes,
        bounds: src.world_bounds(),
        vehicle_limits: src.vehicle_limits(),
        lightmap,
        objects: None,
        objects_first: 0,
        pickup_text: None,
        scenery: None,
        fixtures: halo1::Fixtures::default(),
        player_biped: None,
        player_hands: None,
        grenades: Vec::new(),
        scenario,
        sbsp,
        ltmp,
        templates,
    })
}

/// FNV-1a, for the structure checksum (any value the BSP and lightmap
/// agree on).
fn fnv(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

impl Prepared {
    /// Each cluster's bounds: its section's, or on the wide render path its
    /// run's.
    pub fn cluster_bounds(&self) -> Vec<[f32; 6]> {
        match &self.wide {
            Some((runs, _)) => runs.iter().map(|r| r.bounds()).collect(),
            None => self.sections.iter().map(Section::bounds).collect(),
        }
    }

    /// Each structure material's base material and Halo 1 shader name.
    pub fn texture_picks(&self) -> Vec<(usize, String)> {
        self.material_shaders
            .iter()
            .zip(&self.materials)
            .map(|((i, _), n)| (*i, n.clone()))
            .collect()
    }

    /// The HUD pairs of the Halo 1 objects (owner, Halo 1 HUD, Halo 2
    /// HUD), as the datums the pinned build gives them.
    pub fn hud_swaps(&self) -> Vec<[TagId; 3]> {
        self.objects.as_ref().map_or(Vec::new(), |o| {
            o.hud_swaps
                .iter()
                .map(|s| {
                    s.map(|t| match t {
                        halo1::HudTag::Added(k) => halo1::added_datum(self.objects_first + k),
                        halo1::HudTag::Base(id) => id,
                    })
                })
                .collect()
        })
    }

    /// Write the BSP and lightmap trees, returning their section and
    /// checksum, and on the wide render path the `wgeo` tag that holds the
    /// clusters' sections (written through `level_geo::entry`; the caller
    /// keeps it, as nothing names it).
    pub(crate) fn write_structure(
        &self,
        set: &mut TagSet,
        mopp: &[u8],
        ambience: &crate::ambience::Installed,
        room: [usize; 2],
    ) -> Result<(usize, u32, Option<TagId>)> {
        let lightmap_bitmap = match &self.lightmap {
            Some(l) => l.bitmap.clone().install_at(
                set,
                l.slot,
                &format!("{}_lightmap", scenario_path(&self.h1_name)),
            )?,
            None => TagId::NULL,
        };

        let mut geometry = Vec::new();
        for s in &self.sections {
            s.vertices.iter().for_each(|v| {
                v.position
                    .iter()
                    .for_each(|f| geometry.extend(f.to_le_bytes()))
            });
        }
        // A wide cluster's vertices are its run's.
        for r in self.wide.iter().flat_map(|(runs, _)| runs) {
            r.vertices.iter().for_each(|v| v.position.iter().for_each(|f| geometry.extend(f.to_le_bytes())));
        }
        // Halo 1's own textures: new bitmaps and shader copies, and the
        // material heads naming them.
        let (templates, materials) =
            self.textures
                .install(set, &self.templates, &self.texture_picks())?;
        let [backgrounds, environments] = ambience.palettes(room);
        let sound = structure::Sound {
            backgrounds: ambience.backgrounds[..backgrounds.len()].to_vec(),
            environments: ambience.environments[..environments.len()].to_vec(),
            clusters: self.sound_clusters.clone(),
            leaves: self.sound_leaves.clone(),
        };
        let structure = Structure {
            collision: &self.collision,
            collision_materials: self.collision_materials,
            sections: &self.sections,
            materials: &materials,
            bounds: self.bounds,
            vehicle_limits: self.vehicle_limits,
            mopp,
            checksum: fnv(&geometry),
            templates: &templates,
            lightmap_bitmap,
            sound: &sound,
            visibility: &self.visibility,
            // Every multiplayer cluster takes its sky's fog.
            atmosphere: &[],
        };
        let Some((runs, _)) = &self.wide else {
            let section = structure.write(set, self.sbsp, self.ltmp)?;
            return Ok((section, structure.checksum, None));
        };
        let (section, sections) = structure.write_wide(set, self.sbsp, self.ltmp, runs)?;
        let level = level_geo::entry::Level {
            limits: structure::wide::limits(&sections),
            slot: 0,
            sections,
            collision: None,
        };
        let wgeo = level_geo::entry::write(&level, None)
            .map_err(|e| Error::no_rebuild(&self.h1_name, "structure", format!("the wgeo tag: {e}")))?;
        set.add_group(map::FourCC(level_geo::wgeo::GROUP), None, None);
        // At the BSP's path: a build from the store reaches it as the
        // BSP's companion (`tags::repo::companion`), as no field names it.
        let path = set
            .slots
            .get(self.sbsp.index())
            .and_then(|s| s.name.clone())
            .ok_or_else(|| Error::no_rebuild(&self.h1_name, "structure", "the wgeo tag: the BSP has no name to share"))?;
        let id = wgeo
            .add_to(set, &path)
            .map_err(|e| Error::no_rebuild(&self.h1_name, "structure", format!("the wgeo tag: {e}")))?;
        Ok((section, structure.checksum, Some(id)))
    }

    /// The pinned map: the set it was built from (the base decomposed,
    /// with everything converted added, and the base's tags nothing
    /// reaches dropped: [`crate::fresh::prune_pinned`]), its bytes, the
    /// converted structure's BSP section, and what was dropped.
    /// An `intermediate` one (for [`Prepared::level_set`], which lays
    /// every tag out anew and takes the BSP from the set) may outgrow the
    /// base's BSP space: placed scenery merged into the level's collision
    /// ([`halo1::merge_scenery_collision`]) grows Boarding Action's region
    /// past Beaver Creek's, and the pinned metadata cannot move up to make
    /// room (`map::build::TagSet::check_bsp_space`). Its file size is no
    /// map's either ([`apply_intermediate_checks`]).
    pub(crate) fn assemble<R: Read + Seek>(
        &self,
        base: &mut Map<R>,
        mopp: &[u8],
        intermediate: bool,
    ) -> Result<(TagSet, Vec<u8>, usize, crate::fresh::Pruned)> {
        let (mut set, section, pruned) = self.pinned_set(base, mopp, intermediate)?;

        // The scenario stays pinned, so its BSP descriptor is patched with
        // the new region's place: build once to learn it (it doesn't
        // depend on the scenario's bytes), patch, build again.
        let (_, layout) = set.build()?;
        let (file_offset, size) = layout.bsps[section];
        let scenario = set.scenario;
        let tag = set.tag_mut(scenario).ok_or(Error::Invalid("no scenario"))?;
        let map::build::TagPayload::Pinned { address, bytes } = &mut tag.payload else {
            return Err(Error::Invalid("the base scenario should be pinned"));
        };
        let (at, _, _) = bsp_descriptor(bytes, *address)?;
        let off = at.wrapping_sub(*address) as usize;
        bytes[off..off + 4].copy_from_slice(&file_offset.to_le_bytes());
        bytes[off + 4..off + 8].copy_from_slice(&size.to_le_bytes());
        bytes[off + 8..off + 12].copy_from_slice(&layout.bsp_base.to_le_bytes());
        let (bytes, again) = set.build()?;
        if again.bsps[section] != (file_offset, size) {
            return Err(Error::Invalid("the BSP region moved between builds"));
        }
        Ok((set, bytes, section, pruned))
    }

    /// The pinned set [`Self::assemble`] builds, before it is built: the
    /// base decomposed with everything converted added and the base's
    /// tags nothing reaches dropped ([`crate::fresh::prune_pinned`]), the
    /// converted structure's BSP section, and what was dropped and why
    /// each kept tag stayed ([`crate::fresh::Pruned::why`]). For seeing
    /// what a map that doesn't fit its tag memory keeps.
    pub fn pinned_set<R: Read + Seek>(
        &self,
        base: &mut Map<R>,
        mopp: &[u8],
        intermediate: bool,
    ) -> Result<(TagSet, usize, crate::fresh::Pruned)> {
        let mut patched = Cursor::new(Vec::new());
        scenario_edit::save::write_patched(base, &self.scenario, &mut patched)?;
        let mut patched = Map::from_reader(Cursor::new(patched.into_inner()))?;
        if !intermediate && !self.fixtures.placements.is_empty() {
            patched = self.fixtures.patch_pinned(patched)?;
        }
        let mut set = TagSet::from_map(&mut patched)?;
        apply_intermediate_checks(&mut set, intermediate);
        set.name = map_name(&self.h1_name);
        set.scenario_path = scenario_path(&self.h1_name);
        let slot = (set.scenario.0 & 0xffff) as usize;
        set.slots[slot].name = Some(set.scenario_path.clone());

        // The converted objects first (their datums were picked from the
        // first added slot).
        if let Some(objects) = &self.objects {
            halo1::install(objects, self.objects_first, &mut set)?;
            if let Some(text) = &self.pickup_text {
                let slots = self.objects_first..self.objects_first + objects.count;
                text.install(&mut set, slots)
                    .map_err(|e| Error::Objects(format!("{} pickup text: {e}", self.h1_name)))?;
            }
        }
        if let Some(biped) = self.player_biped {
            crate::globals::set_player_unit(&mut set, biped, crate::globals::Players::MultiplayerChief)?;
            // The import's intermediate keeps retail templates. The store
            // build applies the selected sandbox once it knows the target.
            if !intermediate {
                crate::vitality::apply_halo1_elite(&mut set)?;
            }
        }
        if let Some(hands) = self.player_hands {
            crate::globals::set_player_hands(&mut set, hands, crate::globals::Players::Multiplayer)?;
        }
        if !self.grenades.is_empty() {
            crate::globals::set_grenades(&mut set, &self.grenades)?;
        }

        let skies = self.skies.install(&mut set)?;
        let ambience = self.ambience.install(&mut set)?;
        let room = {
            let tag = set.tag(set.scenario).ok_or(Error::Invalid("no scenario"))?;
            let map::build::TagPayload::Pinned { bytes, .. } = &tag.payload else {
                return Err(Error::Invalid("the base scenario should be pinned"));
            };
            crate::ambience::room(bytes)?
        };
        let (section, _, wgeo) = self.write_structure(&mut set, mopp, &ambience, room)?;

        // The scenario's own edits (none depends on the layout), before
        // the pruning below, so the base's sky, decorators and ambience
        // they replace are no longer named.
        crate::sky::install_scenario(&mut set, &skies)?;
        {
            let scenario = set.scenario;
            let tag = set.tag_mut(scenario).ok_or(Error::Invalid("no scenario"))?;
            let map::build::TagPayload::Pinned { address, bytes } = &mut tag.payload else {
                return Err(Error::Invalid("the base scenario should be pinned"));
            };
            park_trigger_volumes(bytes, *address)?;
            clear_base_blocks(bytes)?;
            crate::ambience::patch_scenario(bytes, *address, &ambience)?;
        }

        // The base's metadata stays where it is and the conversion's goes
        // after it, so the base's tags nothing reaches any more (the
        // placements the conversion removed, their weapons' effects...)
        // are dropped, their bytes free for the built tags, as the fresh
        // build drops them ([`crate::fresh::prune`]): the same roots, and
        // each owner's Halo 2 HUD, which no placement names
        // (`boot::hud_swap`).
        let mut keep: Vec<TagId> = self.hud_swaps().iter().map(|h| h[2]).collect();
        keep.extend(self.fixtures.palette.iter().copied());
        // The wide render path's wgeo tag, which no tag names.
        keep.extend(wgeo);
        let pruned = crate::fresh::prune_pinned(
            &mut set,
            base.index_slots() as usize,
            &crate::fresh::MULTIPLAYER,
            &keep,
        );
        Ok((set, section, pruned))
    }
}

/// The engine checks an `intermediate` pinned set skips. It is never played:
/// [`Prepared::level_set`] takes its tags and lays every one out anew, and
/// the map the game loads is built later from the store, which checks the tag
/// memory and the cache type's file size (`map::writer::cache_size_limit`;
/// multiplayer is slot 3's native `0x0c80_0000`, docs/runtime/cache-slots.md)
/// on that map. The pinned set keeps the base's whole file prefix (its raw data
/// and BSP regions) under the conversion's own, so its size is the base's
/// plus the level's, not the level's: Sidewinder's passes the limit.
pub(crate) fn apply_intermediate_checks(set: &mut TagSet, intermediate: bool) {
    set.check_bsp_space = !intermediate;
    set.check_file_size = !intermediate;
}

#[cfg(test)]
mod intermediate_checks_tests {
    use super::*;
    use map::CacheType;

    #[test]
    fn an_intermediate_set_skips_the_file_size_and_bsp_space_checks() {
        let mut set = TagSet::new(CacheType::Multiplayer, "m", "s");
        apply_intermediate_checks(&mut set, true);
        assert!(!set.check_file_size && !set.check_bsp_space);
        apply_intermediate_checks(&mut set, false);
        assert!(set.check_file_size && set.check_bsp_space);
    }
}
