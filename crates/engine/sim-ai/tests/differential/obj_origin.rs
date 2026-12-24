//! Differential cases for `b9dd0`, the object's world position, which the AI reads from its own object table
//! (`sim_ai::x::obj::object_origin`) and from the guest when the table does not settle it. Each case seeds a
//! parent and a child and runs the lifted original against `x::obj::object_get_origin`; the bool names whether the typed read
//! answers it (no callout) or the guest call does. Run by `oracle::origin_matches_the_lifted_original`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_world::Handle;

use crate::seed::{self, NONE};

/// The first two objects of the table: the parent, then the child.
const PARENT: u32 = 0xe26f_0000;
const CHILD: u32 = 0xe26f_0001;

/// A matrix's 12 words after its scale: forward, left, up, translation, none of them round.
const MATRIX: [f32; 12] = [0.8, -0.35, 0.125, 0.6, 0.71, -0.0625, 0.04, 0.707, 0.9, 13.25, -7.5, 3.3];

fn bits(f: &mut Fixture, object: Handle, at: u32, v: f32) {
    seed::set_u32(f, object, at, v.to_bits());
}

/// A parent whose node matrices start at body `+nodes`, with `scale` and `MATRIX` at node `node`, and a child at
/// `position` that rides that node of `parent` (the word it holds).
fn scene(f: &mut Fixture, parent: u32, nodes: i16, node: i8, scale: f32, position: [f32; 3]) {
    let p = seed::object(f, 5, 0);
    let c = seed::object(f, 5, 0);
    seed::set_i16(f, p, 0x116, nodes);
    // A matrix that does not lie in the body is left as the memory around it holds it.
    let at = i32::from(nodes) + i32::from(node) * 0x34;
    if (0..=0x400 - 0x34).contains(&at) {
        let at = at as u32;
        bits(f, p, at, scale);
        for (i, v) in MATRIX.iter().enumerate() {
            bits(f, p, at + 4 + 4 * i as u32, *v);
        }
    }
    seed::set_u32(f, c, 0x14, parent);
    seed::set_u8(f, c, 0x18, node as u8);
    for (i, v) in position.iter().enumerate() {
        bits(f, c, 0x64 + 4 * i as u32, *v);
    }
}

fn args() -> Args {
    Args::none().with_reg(Reg::Eax, CHILD).with_mem(Slot::Reg(Reg::Esi), &[0; 3])
}

fn case(name: &'static str, seed: fn(&mut Fixture), typed: bool) -> (Case, bool) {
    (sim_ai::case!(0xb9dd0, name, seed: seed, args: args(), compare: [Cmp::Mem, Cmp::Objects]), typed)
}

pub fn cases() -> Vec<(Case, bool)> {
    vec![
        case("no parent: the local position", |f| scene(f, NONE, 0x200, 0, 1.0, [1.5, -2.25, 3.125]), true),
        case("a parent's node 0 at scale one", |f| scene(f, PARENT, 0x200, 0, 1.0, [1.5, -2.25, 3.125]), true),
        case("scale two and a half at node 3", |f| scene(f, PARENT, 0x180, 3, 2.5, [0.3, 17.0, -4.75]), true),
        case("node -1 below the nodes offset", |f| scene(f, PARENT, 0x200, -1, 1.0, [9.1, 0.2, -0.3]), true),
        case("a scale a bit above one is still a scale", |f| scene(f, PARENT, 0x200, 1, f32::from_bits(0x3f80_0001), [100.5, 2.0, 0.25]), true),
        case("a scale that overflows", |f| scene(f, PARENT, 0x200, 0, 4.0, [3.0e38, 0.0, 1.0]), true),
        case("the parent's word with another salt", |f| scene(f, PARENT ^ 0x00ff_0000, 0x200, 0, 1.0, [1.5, -2.25, 3.125]), true),
        case("a matrix past the end of the parent's body is the guest's", |f| scene(f, PARENT, 0x3f0, 0, 1.0, [1.5, -2.25, 3.125]), false),
        case("a matrix before the parent's body is the guest's", |f| scene(f, PARENT, -0x40, 0, 1.0, [1.5, -2.25, 3.125]), false),
    ]
}
