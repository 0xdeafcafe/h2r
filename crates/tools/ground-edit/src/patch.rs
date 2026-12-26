//! A block as the running game takes it: the fields of one
//! `world.patch.set` patch (docs/extensions/agent/agent-api-edit.md, "Live
//! terrain patches").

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
}

impl Patch {
    /// The patch's name in the game. The same block always has the same one,
    /// so a new patch replaces the old.
    pub fn id(&self) -> String {
        format!("ground/{}/{}", self.at[0], self.at[1])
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
}

impl Ground {
    /// Block `[i, j]` as a patch. `None` past the sheet.
    pub fn patch(&self, block: BlockId) -> Option<Patch> {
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
                *row |= u64::from(self.hole(i * CELLS + c, j * CELLS + r)) << c;
            }
        }
        Some(Patch { at: [self.at()[0] + i as i32, self.at()[1] + j as i32], base, heights, holes })
    }
}
