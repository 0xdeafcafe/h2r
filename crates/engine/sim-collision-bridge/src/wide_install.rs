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
use crate::bsp::{Read, consts};
use sim_collision::bsp::wide::GeoLimits;
use sim_collision::wide_level::{self, WideLevel};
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
/// it as well when they differ from the block's pointer.
pub fn level(g: &impl GuestRead, block: &[u8], limits: &GeoLimits) -> Result<WideLevel, String> {
    let consts = consts(g).map_err(|b| format!("the matcher constants cannot be read ({b:?})"))?;
    let names = names(g)?;
    let mut level = WideLevel::new();
    let first = level.add_block(block, limits, &consts, &names).map_err(|n| n.to_string())?;
    for copy in [layout::STRUCTURE_BSP, SEGMENT_BSP] {
        if let Ok(addr) = g.u32(copy)
            && addr != names[0]
        {
            level.alias(addr, first);
        }
    }
    Ok(level)
}

/// Installs the loaded structure's wide BSPs from its collision `block`,
/// replacing any level before, and returns how many there are. An error
/// leaves no level installed.
pub fn install(g: &runtime::Guest, block: &[u8], limits: &GeoLimits) -> Result<usize, String> {
    match level(&Read(g, (0, 0)), block, limits) {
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
        let n = install(&g, &block, &GeoLimits::RETAIL).unwrap();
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
    fn a_block_that_does_not_match_the_structure_installs_nothing() {
        let g = guest();
        // One BSP for a structure with an instance definition.
        let block = encode_collision(&[wall()]);
        let refused = install(&g, &block, &GeoLimits::RETAIL).unwrap_err();
        assert_eq!(refused, "geo: collision: names 2");
        assert!(!wide_level::installed());

        let mut unloaded = guest();
        unloaded.set_u16(layout::BSP_INDEX, u16::MAX).unwrap();
        let block = encode_collision(&[wall(), wall()]);
        assert_eq!(install(&unloaded, &block, &GeoLimits::RETAIL), Err("no structure is loaded".into()));
        assert!(!wide_level::installed());
    }
}
