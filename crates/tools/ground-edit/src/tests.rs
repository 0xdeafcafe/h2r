//! The crate's tests, a file a part, and the grounds they share.

use forge_shapes::noise::fbm;

use crate::sheet::CELLS;
use crate::{BlockId, Change, Ground, Op};

mod climbing;
mod copies;
mod cuts;
mod joins;
mod meshes;
mod strokes;
mod undo;
mod water;
mod work;

/// Level ground of `n` x `n` blocks from the world's origin.
fn level(n: usize) -> Ground {
    Ground::flat([0, 0], [n, n], 0.0).expect("level ground")
}

/// Hills up to 6 units either way, of `n` x `n` blocks from lattice cell
/// `(-1, 2)`, so nothing passes by leaning on the world's origin.
fn hills(n: usize) -> Ground {
    let side = n * CELLS + 1;
    let z: Vec<f32> = (0..side * side)
        .map(|i| 6.0 * fbm(11, [(i % side) as f32 / 40.0, (i / side) as f32 / 40.0, 0.0], 4))
        .collect();
    Ground::from_samples([-1, 2], [n, n], &z).expect("hills")
}

/// The middle of `hills(n)`, in world units.
fn middle(g: &Ground) -> [f32; 2] {
    let s = g.size();
    [g.at()[0] as f32 * 32.0 + s[0] / 2.0, g.at()[1] as f32 * 32.0 + s[1] / 2.0]
}

/// The blocks whose patch differs between two states of one ground.
fn differing(a: &Ground, b: &Ground) -> Vec<BlockId> {
    a.block_ids().filter(|&id| a.patch(id) != b.patch(id)).collect()
}

/// Does `op` and checks what every op owes: the blocks it names are exactly
/// those whose patch differs, its edit undoes and repeats it to the bit, and
/// it does the same again on the same ground.
fn checked(g: &mut Ground, op: &Op) -> Change {
    let before = g.clone();
    let change = g.apply(op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    assert_eq!(change.blocks, differing(&before, g), "the blocks named are those that differ: {op:?}");
    let after = g.clone();
    let back = g.replay(&change.edit.inverse()).expect("undo");
    assert_eq!(*g, before, "undo gives back the ground: {op:?}");
    assert_eq!(back.blocks, change.blocks);
    g.replay(&change.edit).expect("redo");
    assert_eq!(*g, after, "redo repeats it: {op:?}");
    let mut again = before;
    assert_eq!(again.apply(op).expect("again"), change, "the same op does the same: {op:?}");
    change
}
