//! Collision-only Halo 2 structure instances. Scenery may remain an object
//! for rendering and AI avoidance, or its mesh may already be in a cluster.
//! In both cases the level's MOPP and the cluster queries must agree on
//! the placement index, transform and definition.

use std::borrow::Borrow;

use map::TagId;
use map::build::{Block, FixupKind};
use tags::collision::{BSP_BLOCKS_SIZE, BSP_STRIDES, Bsp};

use crate::{Error, Result};

/// Halo 2 instanced geometry definition size (`sbsp+0x138`).
pub const DEFINITION: usize = 0xc8;
/// Offset of a definition's collision BSP.
pub const DEFINITION_COLLISION: usize = 0x70;
/// Offset of a definition's BSP physics block: one `0x70` slot
/// (`tags::collision::BSP_PHYSICS_SIZE`), the engine's instance shape
/// (`[definition + 0xb4]`, docs/engine/sim-collision/collision-queries-entries.md,
/// entry J).
pub const DEFINITION_PHYSICS: usize = 0xb0;
/// Halo 2 placement size (`sbsp+0x140`).
pub const PLACEMENT: usize = 0x58;
/// Cluster field: the instance MOPP code block.
pub const CLUSTER_INSTANCE_MOPP: usize = 0xa8;

/// One reusable collision BSP and its local bounds.
pub struct Definition<T> {
    pub checksum: u32,
    pub centre: [f32; 3],
    pub radius: f32,
    pub collision: T,
}

/// The basis stores the world forward, left and up vectors in that order.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub scale: f32,
    pub basis: [[f32; 3]; 3],
    pub position: [f32; 3],
    pub definition: i16,
    pub collidable: bool,
    pub sphere: ([f32; 3], f32),
}

impl Placement {
    /// `p` (definition space) in the world:
    /// `position + scale * (x forward + y left + z up)`.
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        let [f, l, u] = self.basis;
        std::array::from_fn(|a| {
            self.position[a] + self.scale * (p[0] * f[a] + p[1] * l[a] + p[2] * u[a])
        })
    }
}

/// Owned BSPs for a fresh structure, or borrowed BSPs from a mesh converter.
pub struct Instances<T> {
    pub definitions: Vec<Definition<T>>,
    pub placements: Vec<Placement>,
}

impl<T: Borrow<Bsp>> Instances<T> {
    /// The level's Havok MOPP code block (`sbsp+0x1e0`): every structure
    /// surface (key type 1) and every collidable placement (key type 2,
    /// [`mopp::geom::instance_key`]) over the world box of its definition's
    /// collision. Havok finds instanced geometry only through this program:
    /// the structure shape's box query (`0x001eea50`) takes each type 2 key
    /// to the placement's definition surfaces, so a body (a biped's ground
    /// contacts) collides with an instance only when the level's program
    /// keys it (docs/games/h3/geometry.md, "Instance physics").
    pub fn level_mopp(&self, collision: &Bsp) -> Result<Vec<u8>> {
        if collision.surfaces.len() > 0x1_0000 {
            return Err(Error::TooManySurfaces(collision.surfaces.len()));
        }
        let mut surfaces = mopp::geom::structure_surfaces(collision);
        for (i, p) in self.placements.iter().enumerate() {
            let Some(d) = self.definitions.get(p.definition as usize) else {
                continue;
            };
            let shape: &Bsp = d.collision.borrow();
            if !p.collidable || shape.surfaces.is_empty() {
                continue;
            }
            if i > 0xffff {
                return Err(Error::Invalid("over 65535 placements"));
            }
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for v in &shape.vertices {
                let w = p.point(v.point);
                for a in 0..3 {
                    lo[a] = lo[a].min(w[a]);
                    hi[a] = hi[a].max(w[a]);
                }
            }
            surfaces.push(mopp::Surface {
                key: mopp::geom::instance_key(i),
                vertices: vec![lo, hi],
            });
        }
        Ok(mopp::build(&surfaces).to_block())
    }

    /// Adds the instanced geometry definitions (each with its BSP physics
    /// slot), placements and each cluster's instance MOPP to the written
    /// `sbsp` root. A null material owner selects the structure palette.
    /// A non-null owner must be a collision model, never the structure tag
    /// (0x1ee410 reads the model's material table at +0x5c).
    pub fn write_instances(
        &self,
        root: &mut Block,
        material_owner: TagId,
        cluster_placements: &[Vec<u16>],
    ) -> Result<()> {
        if self.placements.is_empty() {
            return Ok(());
        }
        let mut defs = Block::zeroed(DEFINITION * self.definitions.len());
        for (k, d) in self.definitions.iter().enumerate() {
            let at = DEFINITION * k;
            let shape: &Bsp = d.collision.borrow();
            // No render geometry: subpart count (+0x24) 0, no raw block
            // (pointer, owner and cache handle none).
            defs.put_u32(at + 0x28, u32::MAX)
                .put_u32(at + 0x40, u32::MAX)
                .put_u32(at + 0x48, u32::MAX);
            defs.put_u32(at + 0x54, d.checksum);
            // The BSP physics slot, one per definition as a `coll`
            // permutation has one per BSP: the engine's instance shape is
            // the slot (`[definition + 0xb4]`, its MOPP wrapper at `+0x40`).
            let (slot, _) = crate::bsp_physics::slot(shape, material_owner);
            defs.block((at + DEFINITION_PHYSICS) as u32, 1, slot.aligned(16));
            for (a, v) in d.centre.iter().enumerate() {
                defs.put_f32(at + 0x58 + 4 * a, *v);
            }
            defs.put_f32(at + 0x64, d.radius);
            let bytes = shape.encode_blocks(0);
            let mut from = BSP_BLOCKS_SIZE;
            for (i, stride) in BSP_STRIDES.iter().enumerate() {
                let count = u32::from_le_bytes(bytes[8 * i..8 * i + 4].try_into().expect("4"));
                let len = count as usize * stride;
                if count > 0 {
                    defs.block(
                        (at + DEFINITION_COLLISION + 8 * i) as u32,
                        count,
                        Block::new(bytes[from..from + len].to_vec()),
                    );
                }
                from += len;
            }
        }
        let mut places = Block::zeroed(PLACEMENT * self.placements.len());
        for (k, p) in self.placements.iter().enumerate() {
            let at = PLACEMENT * k;
            places.put_f32(at, p.scale);
            for (r, row) in p.basis.iter().enumerate() {
                for (a, v) in row.iter().enumerate() {
                    places.put_f32(at + 4 + 12 * r + 4 * a, *v);
                }
            }
            for (a, v) in p.position.iter().enumerate() {
                places.put_f32(at + 0x28 + 4 * a, *v);
            }
            places.put_u16(at + 0x34, p.definition as u16);
            for (a, v) in p.sphere.0.iter().enumerate() {
                places.put_f32(at + 0x3c + 4 * a, *v);
            }
            places.put_f32(at + 0x48, p.sphere.1);
        }
        root.block(0x138, self.definitions.len() as u32, defs);
        root.block(0x140, self.placements.len() as u32, places);
        let clusters = root
            .fixups
            .iter_mut()
            .find_map(|f| match &mut f.kind {
                FixupKind::Block { child, .. } if f.offset == 0x9c => Some(child),
                _ => None,
            })
            .ok_or_else(|| Error::Invalid("the written sbsp has no cluster block"))?;
        for (c, list) in cluster_placements.iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            let surfaces: Vec<mopp::Surface> = list
                .iter()
                .map(|&i| {
                    let (c, r) = self.placements[usize::from(i)].sphere;
                    mopp::Surface {
                        key: u32::from(i),
                        vertices: vec![c.map(|v| v - r), c.map(|v| v + r)],
                    }
                })
                .collect();
            let code = mopp::build(&surfaces).to_block();
            clusters.block(
                (crate::structure::CLUSTER * c + CLUSTER_INSTANCE_MOPP) as u32,
                code.len() as u32,
                Block::new(code).aligned(16),
            );
        }
        Ok(())
    }
}
