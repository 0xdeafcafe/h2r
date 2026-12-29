//! The Halo 2 BSP physics slot over a collision BSP (docs/formats/tags/collision.md,
//! "BSP physics"): a Havok shape over the BSP inside a MOPP tree whose code
//! keys the BSP's surfaces by index. A `coll` permutation carries one per BSP;
//! a structure BSP's instanced geometry definition carries one at
//! `+0xb0` ([`crate::instances`], docs/games/h3/geometry.md, "Instance
//! physics"). The engine fills in every vtable and pointer at load.

use map::TagId;
use map::build::Block;
use tags::collision::{BSP_PHYSICS_SIZE, Bsp};

/// The bounding box of a BSP's vertices: (centre, half extents).
pub fn bsp_box(bsp: &Bsp) -> ([f32; 3], [f32; 3]) {
    if bsp.vertices.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for v in &bsp.vertices {
        for a in 0..3 {
            lo[a] = lo[a].min(v.point[a]);
            hi[a] = hi[a].max(v.point[a]);
        }
    }
    (
        std::array::from_fn(|a| (lo[a] + hi[a]) / 2.0),
        std::array::from_fn(|a| (hi[a] - lo[a]) / 2.0),
    )
}

/// The MOPP code object over a BSP's surfaces, keyed by surface index
/// (V: every retail slot's code emits keys `0..surfaces`, each once).
pub fn bsp_mopp(bsp: &Bsp) -> Vec<u8> {
    let surfaces: Vec<mopp::Surface> = (0..bsp.surfaces.len())
        .map(|i| mopp::Surface {
            key: i as u32,
            vertices: bsp
                .surface_ring(i)
                .into_iter()
                .map(|v| bsp.vertices[v].point)
                .collect(),
        })
        .collect();
    mopp::build(&surfaces).to_block()
}

/// Sharing key for a MOPP code block: placed once however many slots hold
/// the same bytes. The words
/// before the code stay as they are: changing them changes the maps built.
fn share_key(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b"h1_convert bsp physics code".hash(&mut h);
    bytes.hash(&mut h);
    h.finish()
}

/// One BSP physics slot (`0x70`) and the size of its MOPP code: the box at
/// `+0x10`/`+0x20`, the material owner at `+0x30` (a collision tag for an
/// object, null for structure surfaces), the MOPP code at `+0x64`. The words
/// at `+0x06`, `+0x46` and `+0x56` are retail's (`0x81`, `0x80`, `0x81`).
pub fn slot(bsp: &Bsp, own: TagId) -> (Block, usize) {
    let (center, half) = bsp_box(bsp);
    let mut e = Block::zeroed(BSP_PHYSICS_SIZE);
    for a in 0..3 {
        e.put_f32(0x10 + 4 * a, center[a]);
        e.put_f32(0x20 + 4 * a, half[a]);
    }
    e.put_u16(0x06, 0x81)
        .put_u16(0x46, 0x80)
        .put_u16(0x56, 0x81);
    e.tag_id(0x30, own);
    let code = bsp_mopp(bsp);
    let len = code.len();
    if len > 0 {
        let key = share_key(&code);
        e.block(0x64, len as u32, Block::new(code).aligned(16).shared(key));
    }
    (e, len)
}
