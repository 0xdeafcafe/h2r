//! The crate's tests, a file a part, and the grounds they share.

use forge_shapes::noise::fbm;

use crate::rules::Stale;
use crate::sheet::CELLS;
use crate::{BlockId, Change, Ground, Op, Paint, Repaint, Rule};

mod built;
mod caves;
mod climbing;
mod copies;
mod cuts;
mod erosion;
mod joins;
mod looks;
mod meshes;
mod paint;
mod regeneration;
mod resizing;
mod roaming;
mod rules;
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

/// Gives a ground materials called by these names, and rules.
fn painted(g: &mut Ground, names: &[&str], rules: Vec<Rule>) -> Change {
    checked(g, &Op::Paint(Repaint { paint: Paint { rules, ..Paint::new(names.iter().copied()) }, swap: vec![] }))
}

/// Checks the weights are what the whole ground worked out anew gives, always
/// add up, and weigh only materials that are there.
fn sound(g: &Ground) {
    let [w, h] = g.cells();
    let mut anew = vec![[0; 4]; w * h];
    Stale::all().repaint(g, &mut anew, &mut vec![false; g.block_ids().count()]);
    let there = g.paint().materials.len();
    for (i, anew) in anew.into_iter().enumerate() {
        let (cell, now) = ([i % w, i / w], g.weights(i % w, i / w));
        assert_eq!(now, anew, "the weights of {cell:?} follow the ground");
        assert_eq!(now.iter().map(|&v| u32::from(v)).sum::<u32>(), 255, "{cell:?}");
        let hand = g.hand_paint(cell[0], cell[1]);
        assert!(hand.iter().map(|&v| u32::from(v)).sum::<u32>() <= 255, "{cell:?}");
        assert!(now[there..].iter().chain(&hand[there..]).all(|&v| v == 0), "{cell:?}");
    }
}

/// Does `op` and checks what every op owes: the blocks it names are exactly
/// those whose patch differs, its edit undoes and repeats it to the bit, it
/// does the same again on the same ground, and the paint is [`sound`].
fn checked(g: &mut Ground, op: &Op) -> Change {
    let before = g.clone();
    let change = g.apply(op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
    assert_eq!(change.blocks, differing(&before, g), "the blocks named are those that differ: {op:?}");
    sound(g);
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
