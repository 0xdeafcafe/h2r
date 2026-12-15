//! Installing the loaded structure's wide collision BSPs
//! (docs/engine/wide-geometry.md, "Loading and naming").
//!
//! The loader hands over the structure's `wgeo` collision block and the
//! level's limits; this decodes it under the image's matcher constants
//! ([`crate::bsp::consts`]), names each BSP by the guest pointer the
//! engine passes for it, and installs the level
//! ([`sim_collision::wide_level::install`]). The names come from the
//! loaded structure (`[0x4e0348]`), in the block's order:
//!
//! | BSP | Name | Where the engine reads it |
//! |---|---|---|
//! | the structure's | `[structure + 0x18]`, the first element of the `sbsp`'s collision-BSP block | `[0x4e033c]` and `[0x4e0340]`, which the BSP switch copies from it |
//! | instance definition `i` | `[structure + 0x13c] + 0xc8 * i + 0x70` | the instance test `0x16a0a0` (`ebx + 0x70`) and the instance trace |
//!
//! On a map whose `sbsp` keeps zero collision counts the elements are
//! still there: each is an empty header, so its address names the BSP and
//! no guest byte behind it is read.
//!
//! The level carries the structure's collidables ([`structure_geo`]): its
//! own surfaces, then each placement's definition surfaces under the
//! placement's transform, which answer Havok's type 7 keys
//! ([`crate::mopp::wide_keys`]).
use crate::bsp::{Read, consts};
use sim_collision::bsp::SURFACE_BREAKABLE;
use sim_collision::bsp::wide::GeoLimits;
use sim_collision::bsp::wide::source::{self, WidePlacement};
use sim_collision::wide_level::{self, Lit, StructureGeo, WideLevel, physics};
use sim_havok::structure::{self, Transform};
use sim_collision::{GuestRead, layout};

/// The loaded structure's collision-BSP block pointer.
pub const STRUCTURE_BSP_BLOCK: u32 = 0x18;
/// The loaded structure's instanced geometry definitions: count, pointer,
/// stride, and the offset of each definition's collision BSP.
pub const INSTANCE_COUNT: u32 = 0x138;
pub const INSTANCE_DEFINITIONS: u32 = 0x13c;
pub const INSTANCE_STRIDE: u32 = 0xc8;
pub const INSTANCE_BSP: u32 = 0x70;
/// The volume query's copy of the structure BSP's name.
pub const SEGMENT_BSP: u32 = 0x004e_0340;
/// Instance definitions a structure may name: a count past it is not a
/// loaded structure.
const MAX_INSTANCES: u32 = 1 << 16;

/// The structure the engine has loaded (`[0x4e0348]`) and its index
/// (`[0x4686c4]`), or none.
pub fn active(g: &impl GuestRead) -> Option<(u16, u32)> {
    let index = g.u16(layout::BSP_INDEX).ok()?;
    let structure = g.u32(layout::ACTIVE_STRUCTURE).ok()?;
    (index as i16 >= 0 && structure != 0).then_some((index, structure))
}

/// [`active`] in the runtime's guest memory.
pub fn loaded_structure(g: &runtime::Guest) -> Option<(u16, u32)> {
    active(&Read(g, (0, 0)))
}

/// The names of the loaded structure's BSPs, in the collision block's
/// order: the structure BSP, then each instance definition's.
pub fn names(g: &impl GuestRead) -> Result<Vec<u32>, String> {
    let (_, structure) = active(g).ok_or("no structure is loaded")?;
    let read = |at: u32| g.u32(at).map_err(|f| format!("structure read at {:#x} faulted", f.addr));
    let first = read(structure.wrapping_add(STRUCTURE_BSP_BLOCK))?;
    if first == 0 {
        return Err("the structure names no collision BSP".into());
    }
    let count = read(structure.wrapping_add(INSTANCE_COUNT))?;
    if count > MAX_INSTANCES {
        return Err(format!("the structure claims {count} instance definitions"));
    }
    let defs = read(structure.wrapping_add(INSTANCE_DEFINITIONS))?;
    let mut out = vec![first];
    out.extend((0..count).map(|i| defs.wrapping_add(INSTANCE_STRIDE * i).wrapping_add(INSTANCE_BSP)));
    Ok(out)
}

/// The level of the loaded structure's collision `block`, decoded under
/// `limits` and named from guest memory ([`names`]); the engine's two
/// copies of the structure BSP's name (`[0x4e033c]`, `[0x4e0340]`) name
/// it as well when they differ from the block's pointer. The level holds
/// the structure's collidables ([`structure_geo`]), which answer its
/// physics keys, and `path_refs`, the `wgeo` path refs block's ref of each
/// structure surface (`level_geo::paths`), which answer a wide structure
/// hit's sector, one per surface of the structure BSP; and `lit`, the
/// `wgeo` lit block (`level_geo::lit`), which answers the leaf runs of
/// lightmap triangles under a wide hit, one owner per BSP of the block. A
/// count that disagrees refuses the level by name.
pub fn level(
    g: &impl GuestRead,
    block: &[u8],
    limits: &GeoLimits,
    path_refs: Option<&[u32]>,
    lit: Option<Lit>,
) -> Result<WideLevel, String> {
    let consts = consts(g).map_err(|b| format!("the matcher constants cannot be read ({b:?})"))?;
    let names = names(g)?;
    let (_, structure) = active(g).ok_or("no structure is loaded")?;
    let mut level = WideLevel::new();
    let first = level.add_block(block, limits, &consts, &names).map_err(|n| n.to_string())?;
    for copy in [layout::STRUCTURE_BSP, SEGMENT_BSP] {
        if let Ok(addr) = g.u32(copy)
            && addr != names[0]
        {
            level.alias(addr, first);
        }
    }
    let geo = structure_geo(g, structure, &level, first)?;
    level.set_physics(geo);
    if let Some(refs) = path_refs {
        level.set_path_refs(first, refs.to_vec()).map_err(|n| n.to_string())?;
    }
    if let Some(lit) = lit {
        level.set_lit(first, lit).map_err(|n| n.to_string())?;
    }
    Ok(level)
}

/// The loaded structure's instanced geometry placements: count, pointer,
/// stride, and each one's definition (`i16`). The transform the polygon
/// builder reads (`Transform::read`: the scale, the basis by input axis,
/// the translation) is the placement's first 13 words.
pub const PLACEMENT_COUNT: u32 = 0x140;
pub const PLACEMENTS: u32 = 0x144;
pub const PLACEMENT_STRIDE: u32 = 0x58;
pub const PLACEMENT_DEFINITION: u32 = 0x34;
/// Placements a structure may hold: a count past it is not a loaded
/// structure.
const MAX_PLACEMENTS: u32 = 1 << 16;
/// `1.0`, the scale the builder skips (`[0x45dbc0]`, `structure::ONE`).
const ONE: u32 = 0x3f80_0000;

/// The collidables of `structure`, whose BSPs `level` holds from id
/// `first` (the structure's, then each definition's), in key order
/// (`physics::order`): every surface of the structure BSP, then each
/// placement's definition surfaces under its transform. Each polygon is
/// the ring the polygon builder `0x001edd00` walks (the edge's end vertex
/// when its right surface is this one, else its start, from the surface's
/// first edge), a placement's transformed as the builder transforms a
/// type 5 child (`structure::polygon`, under the default MXCSR). A surface
/// whose ring does not read keeps its index with no polygon; a placement
/// whose definition has no BSP keys nothing.
pub fn structure_geo(
    g: &impl GuestRead,
    structure: u32,
    level: &WideLevel,
    first: u32,
) -> Result<StructureGeo, String> {
    let read = |at: u32| g.u32(at).map_err(|f| format!("structure read at {:#x} faulted", f.addr));
    let bsp = |id: u32| level.bsp(first.wrapping_add(id));
    bsp(0).ok_or("the level holds no structure BSP")?;
    let definitions = read(structure.wrapping_add(INSTANCE_COUNT))?;
    let count = read(structure.wrapping_add(PLACEMENT_COUNT))?;
    if count > MAX_PLACEMENTS {
        return Err(format!("the structure claims {count} placements"));
    }
    let records = if count == 0 { 0 } else { read(structure.wrapping_add(PLACEMENTS))? };
    let mut placements = Vec::with_capacity(count as usize);
    for p in 0..count {
        let at = records.wrapping_add(PLACEMENT_STRIDE.wrapping_mul(p));
        let definition = g
            .u16(at.wrapping_add(PLACEMENT_DEFINITION))
            .map_err(|f| format!("placement {p} read at {:#x} faulted", f.addr))? as i16;
        let mut placement = WidePlacement {
            definition: u32::try_from(definition).unwrap_or(source::NONE),
            ..WidePlacement::default()
        };
        // The transform is read only for a placement that keys something.
        if placement.definition < definitions && bsp(placement.definition + 1).is_some() {
            let w = |k: u32| read(at.wrapping_add(4 * k));
            for (r, row) in placement.basis.iter_mut().enumerate() {
                for (i, v) in row.iter_mut().enumerate() {
                    *v = w(1 + 3 * r as u32 + i as u32)?;
                }
            }
            placement.scale = w(0)?;
            placement.translation = [w(10)?, w(11)?, w(12)?];
        }
        placements.push(placement);
    }
    placed_geo(&placements, definitions, level, first)
}

/// The collidables of a structure whose BSPs `level` holds from id
/// `first` (the structure's, then each of its `definitions`'), placed by
/// `placements` (the neutral form, `level_geo::wide_bsp`), as
/// [`structure_geo`] reads them from guest memory: a placement whose
/// definition is none or past `definitions`, or has no BSP, keys nothing.
pub fn placed_geo(
    placements: &[WidePlacement],
    definitions: u32,
    level: &WideLevel,
    first: u32,
) -> Result<StructureGeo, String> {
    let bsp = |id: u32| level.bsp(first.wrapping_add(id));
    let own = bsp(0).ok_or("the level holds no structure BSP")?;
    let mut keyed = Vec::with_capacity(placements.len());
    let mut transforms = Vec::with_capacity(placements.len());
    for p in placements {
        let id = Some(p.definition).filter(|&d| d < definitions).map(|d| d + 1);
        match id.and_then(|id| Some((id, bsp(id)?))) {
            Some((id, b)) => {
                keyed.push((id, b.surfaces.len() as u32));
                transforms.push(Some(Transform {
                    scale: p.scale,
                    basis: p.basis,
                    translation: p.translation,
                }));
            }
            None => {
                keyed.push((0, 0));
                transforms.push(None);
            }
        }
    }
    let mut geo = StructureGeo::new();
    let own_surfaces = own.surfaces.len() as u32;
    for c in physics::order(own_surfaces, &keyed) {
        let Some(b) = bsp(c.bsp) else {
            return Err(format!("the level holds no BSP {}", c.bsp));
        };
        let surface = b.surfaces[c.surface.get() as usize];
        let ring: Vec<[u32; 3]> = b.surface_ring(&surface).map(|r| r.iter().map(|e| e.a).collect()).unwrap_or_default();
        let ring = match transforms.get(c.placement.get() as usize).copied().flatten() {
            Some(t) if !c.placement.is_none() => {
                let mut mxcsr = simd::MXCSR_DEFAULT;
                structure::polygon(ring.into_iter(), Some(&t), ONE, 0, &mut mxcsr)
                    .map(|v| v.into_iter().map(|[x, y, z, _]| [x, y, z]).collect())
                    .unwrap_or_default()
            }
            _ => ring,
        };
        let pane = (surface.flags & SURFACE_BREAKABLE != 0).then_some(surface.breakable);
        geo.push_pane(c, &ring, surface.material, pane).map_err(|n| n.to_string())?;
    }
    Ok(geo)
}

/// Installs the loaded structure's wide BSPs from its collision `block`,
/// with its `path_refs` block's refs and its `lit` block when it has
/// them ([`level`]),
/// replacing any level before, and returns how many BSPs there are. An
/// error leaves no level installed.
pub fn install(
    g: &runtime::Guest,
    block: &[u8],
    limits: &GeoLimits,
    path_refs: Option<&[u32]>,
    lit: Option<Lit>,
) -> Result<usize, String> {
    match level(&Read(g, (0, 0)), block, limits, path_refs, lit) {
        Ok(level) => {
            let n = level.len();
            wide_level::install(level);
            Ok(n)
        }
        Err(e) => {
            uninstall();
            Err(e)
        }
    }
}

/// Uninstalls the wide level: the level unloads, or the structure it was
/// built for is switched out.
pub fn uninstall() {
    if wide_level::installed() {
        wide_level::install(WideLevel::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::Guest;
    use runtime::guest::Permissions;
    use sim_collision::bsp::{Bsp, encode_collision};
    use sim_collision::synth::{self, CONSTS};

    const STRUCTURE: u32 = 0x0078_0000;
    /// The structure BSP's empty header, and the instance definitions.
    const HEADER: u32 = STRUCTURE + 0x400;
    const DEFS: u32 = STRUCTURE + 0x800;

    fn guest() -> Guest {
        let mut g = Guest::new();
        g.map(STRUCTURE, 0x1000, 0, Permissions::RW).unwrap();
        g.map(layout::BSP_INDEX & !0xfff, 0x1000, 0x1000, Permissions::RW).unwrap();
        g.map(layout::STRUCTURE_BSP & !0xfff, 0x1000, 0x2000, Permissions::RW).unwrap();
        g.map(layout::PROJECTION & !0xfff, 0x1000, 0x3000, Permissions::RW).unwrap();
        g.map(layout::ZERO & !0xfff, 0x1000, 0x4000, Permissions::RW).unwrap();
        for (i, axis) in CONSTS.projection.into_iter().flatten().enumerate() {
            g.set_u16(layout::PROJECTION + 2 * i as u32, axis as u16).unwrap();
        }
        g.set_u32(layout::ZERO, CONSTS.zero).unwrap();
        g.set_u16(layout::BSP_INDEX, 0).unwrap();
        g.set_u32(layout::ACTIVE_STRUCTURE, STRUCTURE).unwrap();
        g.set_u32(STRUCTURE + STRUCTURE_BSP_BLOCK, HEADER).unwrap();
        g.set_u32(STRUCTURE + INSTANCE_COUNT, 1).unwrap();
        g.set_u32(STRUCTURE + INSTANCE_DEFINITIONS, DEFS).unwrap();
        g.set_u32(layout::STRUCTURE_BSP, HEADER).unwrap();
        g.set_u32(SEGMENT_BSP, HEADER).unwrap();
        g
    }

    /// A wall, as the guest decode of its synthetic bytes gives it.
    fn wall() -> sim_collision::bsp::WideBsp {
        let b = synth::wall(0);
        let mut img = synth::Image::new(0, 0x1000 + b.size() as usize);
        b.write(0x1000, |a, d| img.put(a, d));
        let header = Bsp::read_header(&img, 0x1000).unwrap();
        Bsp::decode(&img, 0x1000, header, &CONSTS).unwrap().wide(&img).unwrap()
    }

    #[test]
    fn the_loaded_structure_names_its_bsps_and_installs_them() {
        let g = guest();
        let mem = Read(&g, (0, 0));
        assert_eq!(active(&mem), Some((0, STRUCTURE)));
        assert_eq!(names(&mem), Ok(vec![HEADER, DEFS + INSTANCE_BSP]));

        let block = encode_collision(&[wall(), wall()]);
        let n = install(&g, &block, &GeoLimits::RETAIL, None, None).unwrap();
        assert_eq!(n, 2);
        let (id, bsp) = wide_level::named(HEADER).unwrap();
        assert_eq!((id, bsp.is_wide()), (0, true));
        assert_eq!(wide_level::named(DEFS + INSTANCE_BSP).map(|(id, _)| id), Some(1));
        let (_, topology) = wide_level::named_edges(HEADER).unwrap();
        assert_eq!(topology.edges, wall().edges);

        uninstall();
        assert!(!wide_level::installed());
        assert!(wide_level::named(HEADER).is_none());
    }

    #[test]
    fn the_level_keys_the_structure_then_each_placement_under_its_transform() {
        const PLACED: u32 = STRUCTURE + 0xc00;
        let mut g = guest();
        // Placement 0 of definition 0, moved 10 along x; placement 1 names
        // a definition the structure does not have and keys nothing.
        g.set_u32(STRUCTURE + PLACEMENT_COUNT, 2).unwrap();
        g.set_u32(STRUCTURE + PLACEMENTS, PLACED).unwrap();
        let one = 1.0f32.to_bits();
        for (k, w) in [one, one, 0, 0, 0, one, 0, 0, 0, one, 10.0f32.to_bits(), 0, 0].into_iter().enumerate() {
            g.set_u32(PLACED + 4 * k as u32, w).unwrap();
        }
        g.set_u16(PLACED + PLACEMENT_DEFINITION, 0).unwrap();
        g.set_u16(PLACED + PLACEMENT_STRIDE + PLACEMENT_DEFINITION, 7).unwrap();

        let block = encode_collision(&[wall(), wall()]);
        let level = level(&Read(&g, (0, 0)), &block, &GeoLimits::RETAIL, None, None).unwrap();
        let geo = level.physics().unwrap();
        let n = wall().surfaces.len() as u32;
        assert_eq!(geo.len() as u32, 2 * n, "the structure's, then placement 0's");
        let wall = wall();
        for s in 0..n {
            let own = geo.collidable(s).unwrap();
            assert_eq!((own.bsp, own.placement.is_none(), own.surface.get()), (0, true, s));
            let placed = geo.collidable(n + s).unwrap();
            assert_eq!((placed.bsp, placed.placement.get(), placed.surface.get()), (1, 0, s));
            let surface = wall.surfaces[s as usize];
            assert_ne!(surface.ring, sim_collision::bsp::NONE, "the wall's rings all read");
            let want: Vec<[u32; 3]> = wall.rings[surface.ring as usize..][..surface.ring_len as usize]
                .iter()
                .map(|e| e.a)
                .collect();
            assert_eq!(geo.ring(s).unwrap(), &want[..], "surface {s}: the builder's ring");
            assert_eq!(geo.material(s), Some(surface.material));
            let moved = geo.ring(n + s).unwrap();
            assert_eq!(moved.len(), want.len());
            for (m, w) in moved.iter().zip(&want) {
                let f = |b: u32| f32::from_bits(b);
                assert_eq!(f(m[0]), f(w[0]) + 10.0, "surface {s}");
                assert_eq!((f(m[1]), f(m[2])), (f(w[1]), f(w[2])), "surface {s}");
            }
            let key = physics::pack(n + s).unwrap();
            assert_eq!(geo.polygon(key).map(|(r, _)| r.len()), Some(want.len()));
        }
    }

    #[test]
    fn the_level_takes_one_path_ref_per_structure_surface() {
        let g = guest();
        let block = encode_collision(&[wall(), wall()]);
        let n = wall().surfaces.len();
        let refs: Vec<u32> = (0..n as u32).map(|s| 0x8000_0000 | s).collect();
        let l = level(&Read(&g, (0, 0)), &block, &GeoLimits::RETAIL, Some(&refs), None).unwrap();
        for (s, &r) in refs.iter().enumerate() {
            assert_eq!(l.path_ref(0, s as u32), Some(r));
        }
        assert_eq!(l.path_ref(1, 0), None, "the definition's BSP has none");
        let none = level(&Read(&g, (0, 0)), &block, &GeoLimits::RETAIL, None, None).unwrap();
        assert_eq!(none.path_ref(0, 0), None);
        let e = level(&Read(&g, (0, 0)), &block, &GeoLimits::RETAIL, Some(&refs[1..]), None).unwrap_err();
        assert_eq!(e, format!("geo: path refs: surfaces {}", n - 1));
    }

    #[test]
    fn the_level_takes_one_lit_owner_per_bsp() {
        let g = guest();
        let block = encode_collision(&[wall(), wall()]);
        let lit = |n: usize| Lit { owners: vec![Default::default(); n] };
        let l = level(&Read(&g, (0, 0)), &block, &GeoLimits::RETAIL, None, Some(lit(2))).unwrap();
        assert_eq!(l.lit().map(|(first, lit)| (first, lit.owners.len())), Some((0, 2)));
        assert!(level(&Read(&g, (0, 0)), &block, &GeoLimits::RETAIL, None, None).unwrap().lit().is_none());
        let e = level(&Read(&g, (0, 0)), &block, &GeoLimits::RETAIL, None, Some(lit(3))).unwrap_err();
        assert_eq!(e, "geo: lit: owners 3");
    }

    #[test]
    fn a_block_that_does_not_match_the_structure_installs_nothing() {
        let g = guest();
        // One BSP for a structure with an instance definition.
        let block = encode_collision(&[wall()]);
        let refused = install(&g, &block, &GeoLimits::RETAIL, None, None).unwrap_err();
        assert_eq!(refused, "geo: collision: names 2");
        assert!(!wide_level::installed());

        let mut unloaded = guest();
        unloaded.set_u16(layout::BSP_INDEX, u16::MAX).unwrap();
        let block = encode_collision(&[wall(), wall()]);
        assert_eq!(install(&unloaded, &block, &GeoLimits::RETAIL, None, None), Err("no structure is loaded".into()));
        assert!(!wide_level::installed());
    }
}
