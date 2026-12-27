//! Convert cell paint to vertex colours. Each non-hole cell contributes
//! once to each corner, independent of the diagonal used to triangulate it.
use std::collections::HashMap;

use super::{CELLS, Painted, SAMPLES};

const BASE: [u8; 4] = [255, 0, 0, 0];

/// Give each cell equal influence even when its authored weights do not
/// sum to 255. Keep fractional bytes until all incident cells are present.
fn cell(p: Painted<'_>, c: usize, r: usize) -> [u32; 4] {
    const UNIT: u32 = 255 * 4096;
    let w = std::array::from_fn(|k| u32::from(p.weight(c, r, k)));
    let total: u32 = w.iter().sum();
    match total {
        0 => [UNIT, 0, 0, 0],
        255 => w.map(|v| v * 4096),
        _ => w.map(|v| (v * UNIT + total / 2) / total),
    }
}

/// Assign spare bytes to the largest remainders. Ties follow material
/// names so even a 50/50 edge rounds identically in a reordered palette.
fn pack(sum: [u32; 4], order: &[usize]) -> [u8; 4] {
    let total: u32 = sum.iter().sum();
    if total == 0 {
        return BASE;
    }
    let mut result = sum.map(|v| (v * 255 / total) as u8);
    let mut rem = sum.map(|v| v * 255 % total);
    for _ in result.iter().sum::<u8>()..255 {
        let mut best = order[0];
        for &k in &order[1..] {
            if rem[k] > rem[best] {
                best = k;
            }
        }
        result[best] += 1;
        rem[best] = 0;
    }
    result
}

fn order(p: Painted<'_>) -> [usize; 4] {
    let mut indices = [0, 1, 2, 3];
    indices[..p.materials.len()].sort_unstable_by_key(|&i| (&p.materials[i], i));
    indices
}

// Only the innermost strip of a neighbouring patch touches our samples.
fn cells(offset: i32) -> std::ops::Range<usize> {
    match offset {
        -1 => CELLS - 1..CELLS,
        1 => 0..1,
        _ => 0..CELLS,
    }
}

/// Row-major weights in this patch's palette. A shared vertex gets the
/// same votes on every tile at its height, including the diagonal tile.
pub fn weights(p: Painted<'_>, all: &HashMap<[i32; 2], Painted<'_>>) -> Vec<[u8; 4]> {
    let n = p.materials.len();
    if !(2..=4).contains(&n) {
        return vec![BASE; SAMPLES * SAMPLES];
    }
    let target = order(p);
    let [x, y] = p.grid.at;
    let mut sums = vec![[0u32; 4]; SAMPLES * SAMPLES];
    for dy in -1..=1 {
        for dx in -1..=1 {
            let local = dx == 0 && dy == 0;
            let source = if local {
                p
            } else {
                let (Some(x), Some(y)) = (x.checked_add(dx), y.checked_add(dy)) else {
                    continue;
                };
                let Some(&other) = all.get(&[x, y]) else {
                    continue;
                };
                if other.materials.len() != n {
                    continue;
                }
                other
            };
            let channels = order(source);
            if (0..n).any(|k| source.materials[channels[k]] != p.materials[target[k]]) {
                continue;
            }
            for r in cells(dy) {
                for c in cells(dx) {
                    if source.grid.hole(c, r) {
                        continue;
                    }
                    let paint = cell(source, c, r);
                    for sr in r..=r + 1 {
                        for sc in c..=c + 1 {
                            let col = (sc as i32 + dx * CELLS as i32) as usize;
                            let row = (sr as i32 + dy * CELLS as i32) as usize;
                            if col >= SAMPLES || row >= SAMPLES {
                                continue;
                            }
                            if !local && source.grid.z(sc, sr) != p.grid.z(col, row) {
                                continue;
                            }
                            let sum = &mut sums[row * SAMPLES + col];
                            for k in 0..n {
                                sum[target[k]] += paint[channels[k]];
                            }
                        }
                    }
                }
            }
        }
    }
    sums.into_iter().map(|s| pack(s, &target[..n])).collect()
}

#[cfg(test)]
mod tests {
    use super::super::Block;
    use super::*;
    use sim_collision::patches::Grid;
    use std::sync::Arc;

    fn patch(at: [i32; 2], paint: [u8; 4]) -> Block {
        Block {
            grid: Arc::new(Grid::new(at, 0, vec![0; SAMPLES * SAMPLES], [0; CELLS]).unwrap()),
            materials: ["a", "b", "c", "d"].map(String::from).to_vec(),
            weights: Some(paint.repeat(CELLS * CELLS)),
        }
    }

    fn weights(p: &Block, all: &HashMap<[i32; 2], &Block>) -> Vec<[u8; 4]> {
        let all = all.iter().map(|(at, b)| (*at, b.painted())).collect();
        super::weights(p.painted(), &all)
    }

    #[test]
    fn interior_normalizes_each_cell_and_omits_holes() {
        let mut p = patch([0, 0], [1, 0, 0, 0]);
        let bytes = p.weights.as_mut().unwrap();
        for r in 0..CELLS {
            let at = 4 * (r * CELLS + 1);
            bytes[at..at + 4].copy_from_slice(&[0, 255, 0, 0]);
        }
        let g = Arc::make_mut(&mut p.grid);
        g.holes[1] = 1 << 1;
        g.holes[2] = 1 << 1;
        let blended = weights(&p, &HashMap::new());
        assert_eq!(blended.len(), SAMPLES * SAMPLES);
        assert!(
            blended
                .iter()
                .all(|w| w.iter().copied().map(u16::from).sum::<u16>() == 255)
        );
        assert_eq!(blended[1], [128, 127, 0, 0]);
        assert_eq!(blended[SAMPLES + 1], [170, 85, 0, 0]);
        assert_eq!(blended[2 * SAMPLES + 1], BASE);
    }

    #[test]
    fn edge_rounding_follows_names_across_reordered_palettes() {
        let west = patch([-1, 0], BASE);
        let mut east = patch([0, 0], BASE);
        east.materials.swap(0, 1);
        east.weights = None;
        let all = HashMap::from([(west.grid.at, &west), (east.grid.at, &east)]);
        let a = weights(&west, &all);
        let b = weights(&east, &all);
        for r in 0..SAMPLES {
            assert_eq!(a[r * SAMPLES + CELLS], [128, 127, 0, 0]);
            assert_eq!(b[r * SAMPLES], [127, 128, 0, 0]);
        }
        assert_eq!(a[CELLS - 1], BASE);
        assert_eq!(b[1], BASE);
    }

    #[test]
    fn four_tiles_agree_at_shared_corner_including_diagonal() {
        let tiles = [
            patch([-1, -1], BASE),
            patch([0, -1], [0, 20, 0, 0]),
            patch([-1, 0], [0, 0, 70, 0]),
            patch([0, 0], [0, 0, 0, 255]),
        ];
        let all = tiles.iter().map(|p| (p.grid.at, p)).collect();
        for (p, vertex) in tiles
            .iter()
            .zip([SAMPLES * SAMPLES - 1, CELLS * SAMPLES, CELLS, 0])
        {
            assert_eq!(weights(p, &all)[vertex], [64, 64, 64, 63]);
        }
    }

    #[test]
    fn mismatched_height_hole_or_palette_cannot_paint_a_neighbour() {
        let p = patch([0, 0], BASE);
        let mut other = patch([0, 1], [0, 255, 0, 0]);
        let g = Arc::make_mut(&mut other.grid);
        g.heights[0] = 1;
        g.holes[0] = 1 << 1 | 1 << 2;
        let at = CELLS * SAMPLES;
        let edge = weights(&p, &HashMap::from([(other.grid.at, &other)]));
        assert_eq!(edge[at], BASE);
        assert_eq!(edge[at + 1], [170, 85, 0, 0]);
        assert_eq!(edge[at + 2], BASE);
        assert_eq!(edge[at + 4], [128, 127, 0, 0]);
        other.materials[1] = "unknown".into();
        assert_eq!(
            weights(&p, &HashMap::from([(other.grid.at, &other)]))[at + 4],
            BASE
        );
    }

    #[test]
    fn empty_paint_and_single_material_use_channel_zero() {
        let mut p = patch([0, 0], [0; 4]);
        for _ in 0..2 {
            assert!(weights(&p, &HashMap::new()).iter().all(|&w| w == BASE));
            p.materials.truncate(1);
            p.weights = None;
        }
    }
}
