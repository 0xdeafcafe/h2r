//! The healing brush's tone: what to add to copied pixels so they meet the
//! ones around them without a seam.
//!
//! Just outside the stroke the picture and the copy differ by a known
//! amount. Inside, the difference is the smoothest surface that joins those
//! up (Laplace's equation): solved on halved grids first, so a wide stroke
//! costs little more than a thin one, then relaxed at each size a fixed
//! number of times, so the answer is the same in every run.

/// What a pixel is to the solve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
    /// Not part of it.
    Out,
    /// Its value is known.
    Known,
    /// Its value is wanted.
    Open,
}

/// Rounds of relaxation at each size.
const ROUNDS: usize = 48;

/// Fills `v` at the open cells of a `w` by `h` grid from the known ones. An
/// open cell that no known one is joined to keeps the value it has.
pub(crate) fn membrane(w: usize, h: usize, cells: &[Cell], v: &mut [[f32; 3]]) {
    if w.max(h) > 4 {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let mut half = vec![Cell::Out; cw * ch];
        let mut hv = vec![[0.0f32; 3]; cw * ch];
        for cy in 0..ch {
            for cx in 0..cw {
                let (mut sum, mut known, mut open) = ([0.0f32; 3], 0u8, false);
                for y in 2 * cy..(2 * cy + 2).min(h) {
                    for x in 2 * cx..(2 * cx + 2).min(w) {
                        match cells[y * w + x] {
                            Cell::Known => {
                                known += 1;
                                for c in 0..3 {
                                    sum[c] += v[y * w + x][c];
                                }
                            }
                            Cell::Open => open = true,
                            Cell::Out => {}
                        }
                    }
                }
                let i = cy * cw + cx;
                if known > 0 {
                    half[i] = Cell::Known;
                    hv[i] = sum.map(|s| s / f32::from(known));
                } else if open {
                    half[i] = Cell::Open;
                }
            }
        }
        membrane(cw, ch, &half, &mut hv);
        for y in 0..h {
            for x in 0..w {
                if cells[y * w + x] == Cell::Open {
                    v[y * w + x] = hv[(y / 2) * cw + x / 2];
                }
            }
        }
    }
    // The open cells of each colour of a chessboard: a cell is relaxed from
    // the other colour alone, so the order within one does not matter.
    let mut board = [Vec::new(), Vec::new()];
    for y in 0..h {
        for x in 0..w {
            if cells[y * w + x] == Cell::Open {
                board[(x + y) % 2].push((x, y));
            }
        }
    }
    for _ in 0..ROUNDS {
        for side in &board {
            for &(x, y) in side {
                let i = y * w + x;
                let around = [
                    (x > 0).then(|| i - 1),
                    (x + 1 < w).then_some(i + 1),
                    (y > 0).then(|| i - w),
                    (y + 1 < h).then_some(i + w),
                ];
                let (mut sum, mut n) = ([0.0f32; 3], 0.0);
                for j in around.into_iter().flatten() {
                    if cells[j] != Cell::Out {
                        n += 1.0;
                        for c in 0..3 {
                            sum[c] += v[j][c];
                        }
                    }
                }
                if n > 0.0 {
                    v[i] = sum.map(|s| s / n);
                }
            }
        }
    }
}
