//! A retail structure's collision as its wide twin carries it
//! (docs/engine/wide-geometry.md, "The twin"): the `wgeo` collision block
//! and the `sbsp`'s MOPP over the collidables keyed type 7.
//!
//! [`collision`] reads the source `sbsp`'s payload as the guest would hold
//! it (its bytes at its own address) and:
//!
//! - decodes the structure's collision BSP (the one element of `sbsp+0x14`)
//!   and each instanced definition's (`+0x13c`, `0xc8` bytes each, the
//!   header at `+0x70`) as a retail map's are decoded (`Bsp::decode`), each
//!   in the form the block holds (`Bsp::wide`), with the breakable flag
//!   cleared: a wide BSP holds no breakable surface (`Bsp::from_wide`), so
//!   a breakable surface becomes solid and is counted;
//! - encodes them as one collision block (`encode_collision`);
//! - builds the collidables from that block exactly as the install does
//!   ([`crate::wide_install::structure_geo`] over the block's level, with
//!   the `sbsp`'s placements), so the keys the program emits are the keys
//!   the installed level answers;
//! - compiles the MOPP over every collidable with a polygon
//!   (`StructureGeo::keyed_polygons` through `mopp::build`) and returns its
//!   `sbsp+0x1e0` block.
//!
//! The block's reference rows and pick flags are rebuilt by `Bsp::from_wide`
//! under the image's constants when the level installs, so the decode here
//! takes [`TWIN_CONSTS`], which touch nothing else the block holds. The
//! map surgery (where the block and the program go) is
//! `level_geo::twin::write`'s; this crate has the codec it lacks.

use sim_collision::bsp::wide::GeoLimits;
use sim_collision::bsp::{NONE, SURFACE_BREAKABLE, WideBsp, encode_collision};
use sim_collision::wide_level::WideLevel;
use sim_collision::{Bsp, Consts, Fault, GuestRead};

use crate::wide_install::{INSTANCE_BSP, INSTANCE_COUNT, INSTANCE_DEFINITIONS, INSTANCE_STRIDE, STRUCTURE_BSP_BLOCK, structure_geo};

/// The `sbsp`'s collision BSP block's count (the pointer is
/// [`STRUCTURE_BSP_BLOCK`]).
pub const STRUCTURE_BSP_COUNT: u32 = 0x14;
/// Instance definitions a structure may name.
const MAX_DEFINITIONS: u32 = 1 << 16;

/// The matcher constants the twin's decode runs under: any table serves,
/// since the only columns they shape (a reference's row and pick flags) are
/// rebuilt at install under the image's.
pub const TWIN_CONSTS: Consts = Consts {
    zero: 0,
    projection: [[1, 2, 0], [2, 1, 0], [2, 0, 0], [0, 2, 0], [0, 1, 0], [1, 0, 0]],
};

/// One structure's collision for its twin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwinCollision {
    /// The `wgeo` collision block: the structure BSP, then each instanced
    /// definition's in index order.
    pub block: Vec<u8>,
    /// The `sbsp+0x1e0` block: the MOPP code object over the collidables,
    /// keyed type 7.
    pub mopp: Vec<u8>,
    /// Surfaces of the structure BSP.
    pub surfaces: u32,
    /// Collidables in key order (`level_geo::physics::order`), and those
    /// with a polygon, which the program keys.
    pub collidables: u32,
    pub keyed: u32,
    /// Surfaces whose breakable flag was cleared.
    pub breakable: u32,
    /// Surfaces whose ring the guest decode could not read: in the block
    /// with no ring and keyed by no polygon.
    pub ringless: u32,
}

/// A tag payload at its guest address, read as guest memory.
pub struct Payload<'a> {
    pub address: u32,
    pub bytes: &'a [u8],
}

impl GuestRead for Payload<'_> {
    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        let at = addr
            .checked_sub(self.address)
            .map(|o| o as usize)
            .filter(|&o| o.checked_add(dst.len()).is_some_and(|end| end <= self.bytes.len()))
            .ok_or(Fault { addr })?;
        dst.copy_from_slice(&self.bytes[at..at + dst.len()]);
        Ok(())
    }
}

/// The guest addresses of the structure's collision BSP headers, in the
/// block's order: the structure's, then each instanced definition's.
pub fn headers(g: &impl GuestRead, structure: u32) -> Result<Vec<u32>, String> {
    let read = |at: u32, what: &str| g.u32(at).map_err(|f| format!("{what} at {:#x} is outside the sbsp", f.addr));
    let count = read(structure.wrapping_add(STRUCTURE_BSP_COUNT), "the collision BSP count")?;
    if count != 1 {
        return Err(format!("the sbsp has {count} structure collision BSPs; a twin's collision block holds one"));
    }
    let mut out = vec![read(structure.wrapping_add(STRUCTURE_BSP_BLOCK), "the collision BSP pointer")?];
    let definitions = read(structure.wrapping_add(INSTANCE_COUNT), "the instance definition count")?;
    if definitions > MAX_DEFINITIONS {
        return Err(format!("the sbsp claims {definitions} instance definitions"));
    }
    if definitions > 0 {
        let base = read(structure.wrapping_add(INSTANCE_DEFINITIONS), "the instance definitions' pointer")?;
        out.extend((0..definitions).map(|i| base.wrapping_add(INSTANCE_STRIDE * i).wrapping_add(INSTANCE_BSP)));
    }
    Ok(out)
}

/// The collision of the structure whose `sbsp` payload is `sbsp`, starting
/// at guest address `address` (module docs), under the twin's `limits`.
/// Refused by name: a BSP the guest decode refuses, a block that does not
/// read back under `limits`, or collidables that do not build.
pub fn collision(sbsp: &[u8], address: u32, limits: &GeoLimits) -> Result<TwinCollision, String> {
    let g = Payload { address, bytes: sbsp };
    let headers = headers(&g, address)?;
    let mut wides: Vec<WideBsp> = Vec::with_capacity(headers.len());
    let (mut breakable, mut ringless) = (0u32, 0u32);
    for (i, &at) in headers.iter().enumerate() {
        let name = match i {
            0 => "the structure collision BSP".to_owned(),
            d => format!("instanced definition {}'s collision BSP", d - 1),
        };
        let bsp = Bsp::read_header(&g, at)
            .and_then(|h| Bsp::decode(&g, at, h, &TWIN_CONSTS))
            .map_err(|b| format!("{name} at {at:#x}: the guest decode refuses it ({b:?})"))?;
        let mut wide = bsp.wide(&g).map_err(|b| format!("{name} at {at:#x}: its edges and vertices do not read ({b:?})"))?;
        for s in &mut wide.surfaces {
            if s.flags & SURFACE_BREAKABLE != 0 {
                s.flags &= !SURFACE_BREAKABLE;
                breakable += 1;
            }
            ringless += u32::from(s.ring == NONE);
        }
        wides.push(wide);
    }
    let surfaces = wides[0].surfaces.len() as u32;
    let block = encode_collision(&wides);
    let mut level = WideLevel::new();
    let first = level
        .add_block(&block, limits, &TWIN_CONSTS, &[])
        .map_err(|n| format!("the collision block does not read back: {n}"))?;
    let geo = structure_geo(&g, address, &level, first).map_err(|e| format!("the collidables: {e}"))?;
    let polygons: Vec<::mopp::Surface> = geo
        .keyed_polygons()
        .map(|(key, ring)| ::mopp::Surface {
            key,
            vertices: ring.iter().map(|p| p.map(f32::from_bits)).collect(),
        })
        .collect();
    let keyed = polygons.len() as u32;
    let mopp = ::mopp::build(&polygons).to_block();
    Ok(TwinCollision {
        block,
        mopp,
        surfaces,
        collidables: geo.len() as u32,
        keyed,
        breakable,
        ringless,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_collision::bsp::decode_collision;
    use sim_collision::synth::{self, CONSTS, Image};
    use sim_collision::wide_level::physics;

    /// Where the invented structure's payload starts.
    const BASE: u32 = 0x0080_0000;
    /// The wall's BSP header, inside the payload.
    const WALL: u32 = BASE + 0x1000;

    /// An invented `sbsp` payload: one structure collision BSP (a synthetic
    /// wall) and no instance definition or placement.
    fn sbsp() -> (Vec<u8>, WideBsp) {
        let b = synth::wall(0);
        let mut img = Image::new(BASE, 0x1000 + b.size() as usize);
        b.write(WALL, |a, d| img.put(a, d));
        img.put(BASE + STRUCTURE_BSP_COUNT, &1u32.to_le_bytes());
        img.put(BASE + STRUCTURE_BSP_BLOCK, &WALL.to_le_bytes());
        let header = Bsp::read_header(&img, WALL).unwrap();
        let wide = Bsp::decode(&img, WALL, header, &CONSTS).unwrap().wide(&img).unwrap();
        (img.bytes, wide)
    }

    #[test]
    fn the_twin_s_block_is_the_guest_decode_and_its_program_keys_every_collidable_once() {
        let (bytes, want) = sbsp();
        let c = collision(&bytes, BASE, &GeoLimits::RETAIL).unwrap();
        let back = decode_collision(&c.block, &GeoLimits::RETAIL).unwrap();
        assert_eq!(back.len(), 1);
        // Equal less the reference rows and pick flags, which the install
        // rebuilds under the image's constants.
        let rows = |w: &WideBsp| w.refs.iter().map(|r| (r.plane, r.node, r.flip)).collect::<Vec<_>>();
        assert_eq!(rows(&back[0]), rows(&want));
        assert_eq!((&back[0].surfaces, &back[0].rings, &back[0].edges, &back[0].vertices), (&want.surfaces, &want.rings, &want.edges, &want.vertices));
        assert_eq!((&back[0].nodes, &back[0].planes, &back[0].leaves), (&want.nodes, &want.planes, &want.leaves));
        let n = want.surfaces.len() as u32;
        assert_eq!((c.surfaces, c.collidables, c.breakable), (n, n, 0));
        assert_eq!(c.keyed + c.ringless, n);

        // The program: every keyed collidable comes back once from a box
        // over the whole level, and nothing else.
        let code = ::mopp::Code::parse(&c.mopp).unwrap();
        let mut all = ::mopp::Aabb { min: [f32::INFINITY; 3], max: [f32::NEG_INFINITY; 3] };
        for v in &want.vertices {
            for a in 0..3 {
                let x = f32::from_bits(v.point[a]);
                all.min[a] = all.min[a].min(x - 1.0);
                all.max[a] = all.max[a].max(x + 1.0);
            }
        }
        let mut keys = ::mopp::query_box(&code, &all).unwrap();
        keys.sort_unstable();
        let want_keys: Vec<u32> = (0..n)
            .filter(|&s| want.surfaces[s as usize].ring != NONE)
            .map(|s| physics::pack(s).unwrap())
            .collect();
        assert_eq!(keys, want_keys);
        assert!(keys.iter().all(|&k| physics::unpack(k).is_some()), "every key is type 7");
    }

    #[test]
    fn a_structure_the_twin_cannot_carry_is_refused_by_name() {
        let (mut bytes, _) = sbsp();
        bytes[STRUCTURE_BSP_COUNT as usize..][..4].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(
            collision(&bytes, BASE, &GeoLimits::RETAIL).unwrap_err(),
            "the sbsp has 2 structure collision BSPs; a twin's collision block holds one"
        );
        let (mut bytes, _) = sbsp();
        let far = BASE + bytes.len() as u32 + 0x100;
        bytes[STRUCTURE_BSP_BLOCK as usize..][..4].copy_from_slice(&far.to_le_bytes());
        let e = collision(&bytes, BASE, &GeoLimits::RETAIL).unwrap_err();
        assert!(e.starts_with(&format!("the structure collision BSP at {far:#x}: the guest decode refuses it")), "{e}");
        // Past the twin's limits, the block does not read back.
        let (bytes, want) = sbsp();
        let tight = GeoLimits { surfaces: want.surfaces.len() as u32 - 1, ..GeoLimits::RETAIL };
        let e = collision(&bytes, BASE, &tight).unwrap_err();
        assert!(e.starts_with("the collision block does not read back: geo: bsp: surfaces"), "{e}");
    }
}
