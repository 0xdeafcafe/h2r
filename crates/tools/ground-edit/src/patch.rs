//! A block as the running game takes it: the fields of one
//! `world.patch.set` patch (docs/extensions/agent/agent-api-edit.md, "Live
//! terrain patches").

use crate::cave::Cave;
use crate::join::{self, Join};
use crate::paint::FULL;
use crate::sheet::{BlockId, CELLS, Ground, SAMPLES, world};

/// One block, ready to send.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// The lattice cell: world x from `32 * at[0]`, y from `32 * at[1]`.
    pub at: [i32; 2],
    /// The block's lowest height, in height units; `heights` are above it.
    pub base: i32,
    /// `r * 65 + c`, `c` along +x and `r` along +y.
    pub heights: Vec<u16>,
    /// Row `r`, bit `c`: no ground in that cell.
    pub holes: [u64; CELLS],
    /// The names of the ground's materials. Every block has them all, in the
    /// same order, so the game blends their paint across its edges.
    pub materials: Vec<String>,
    /// Byte `(r * 64 + c) * 4 + k`: how much of cell `(c, r)` is material `k`.
    /// A cell's four add up to 255.
    pub weights: Vec<u8>,
}

impl Patch {
    /// The patch's name in the game. The same block always has the same one,
    /// so a new patch replaces the old.
    pub fn id(&self) -> String {
        Self::id_at(self.at)
    }

    /// The name of the patch at a lattice cell.
    pub fn id_at(at: [i32; 2]) -> String {
        format!("ground/{}/{}", at[0], at[1])
    }

    /// `z0`, in world units.
    pub fn z0(&self) -> f32 {
        world(self.base)
    }

    /// `heights`' bytes, before base64.
    pub fn height_bytes(&self) -> Vec<u8> {
        self.heights.iter().flat_map(|h| h.to_le_bytes()).collect()
    }

    /// `holes`' bytes, before base64; `None` when there are none.
    pub fn hole_bytes(&self) -> Option<Vec<u8>> {
        self.holes.iter().any(|&row| row != 0).then(|| self.holes.iter().flat_map(|row| row.to_le_bytes()).collect())
    }

    /// `weights`, before base64; `None` when it is all the first material,
    /// which is what the game takes a patch without weights for.
    pub fn weight_bytes(&self) -> Option<&[u8]> {
        self.weights.chunks_exact(4).any(|w| w[0] != FULL).then_some(&self.weights)
    }
}

impl Ground {
    /// Block `[i, j]` as a patch. `None` past the sheet.
    pub fn patch(&self, block: BlockId) -> Option<Patch> {
        self.patch_where(block, &|c, r| self.bare(c, r))
    }

    /// Every block's patch for a game whose map was built with the caves
    /// `there`: their rock is in it. The ground is closed over any other, or
    /// there would be nothing under its openings.
    pub fn patches_with(&self, blocks: impl IntoIterator<Item = BlockId>, there: &[Cave]) -> Vec<Patch> {
        let new = |id: &str| self.caves().iter().any(|c| c.owns(id) && !there.contains(&c.cave));
        let blocks = blocks.into_iter();
        if !self.joins().iter().any(|j| new(&j.id)) {
            return blocks.filter_map(|b| self.patch(b)).collect();
        }
        let joins: Vec<Join> = self.joins().iter().filter(|j| !new(&j.id)).cloned().collect();
        let covered = join::covered(self, &joins);
        let bare = |c: usize, r: usize| self.hole(c, r) || covered.get(self.cell_index(c, r));
        blocks.filter_map(|b| self.patch_where(b, &bare)).collect()
    }

    /// The rock of the caves that are not in a map built with `there`, and
    /// the ground at their mouths, which goes with it: three corners to a
    /// triangle, each its place, its normal, and how far along and across the
    /// rock it lies, in world units. With the material it is made of, and
    /// `None` when every cave is there.
    pub fn rock_beside(&self, there: &[Cave]) -> Option<(String, Vec<[f32; 8]>)> {
        let new: Vec<_> = self.caves().iter().filter(|c| !there.contains(&c.cave)).collect();
        if new.is_empty() {
            return None;
        }
        let corner = |[x, y, z]: [f32; 3], [i, j, k]: [f32; 3], [u, v]: [f32; 2]| [x, y, z, i, j, k, u, v];
        let mut out: Vec<[f32; 8]> = Vec::new();
        for dug in &new {
            out.extend(dug.lining.faces.iter().flatten().map(|(p, n, uv)| corner(*p, *n, *uv)));
        }
        // One that cannot be drawn is a gap in the picture, not in the ground.
        for strip in self.strips().unwrap_or_default().iter().filter(|s| new.iter().any(|c| c.owns(&s.id))) {
            for i in strip.triangles.iter().flatten().map(|i| usize::from(*i)) {
                let p = strip.positions[i];
                out.push(corner(p, strip.normals[i], [p[0], p[1]]));
            }
        }
        let material = self.paint().materials.get(self.rock()).map_or_else(|| "dev".to_owned(), crate::Material::drawn);
        Some((material, out))
    }

    fn patch_where(
&self, block: BlockId, bare: &dyn Fn(usize, usize) -> bool) -> Option<Patch> {
        let [i, j] = block;
        if i >= self.blocks()[0] || j >= self.blocks()[1] {
            return None;
        }
        let (base, _) = self.range(block);
        let mut heights = Vec::with_capacity(SAMPLES * SAMPLES);
        for r in j * CELLS..=(j + 1) * CELLS {
            for c in i * CELLS..=(i + 1) * CELLS {
                // Every op and constructor keeps a block's rise in 16 bits.
                heights.push((self.height(c, r) - base) as u16);
            }
        }
        let mut holes = [0u64; CELLS];
        for (r, row) in holes.iter_mut().enumerate() {
            for c in 0..CELLS {
                *row |= u64::from(bare(i * CELLS + c, j * CELLS + r)) << c;
            }
        }
        let mut weights = Vec::with_capacity(CELLS * CELLS * 4);
        for r in j * CELLS..(j + 1) * CELLS {
            let row = self.cell_index(i * CELLS, r);
            weights.extend(self.coat().mix[row..row + CELLS].iter().flatten());
        }
        Some(Patch {
            at: [self.at()[0] + i as i32, self.at()[1] + j as i32],
            base,
            heights,
            holes,
            materials: self.paint().materials.iter().map(crate::Material::drawn).collect(),
            weights,
        })
    }
}
