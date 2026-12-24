//! Differential cases for world position (`b9dd0`), basis (`b9fc0`) and ultimate parent (`baf80`).
//! Each bool says whether the AI's object table answers the call without going to the guest.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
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

fn basis_scene(f: &mut Fixture, parent: u32, nodes: i16, node: i8) {
    scene(f, parent, nodes, node, 2.5, [3.0, -4.0, 5.0]);
    let child = f.objects.handle_at(1).unwrap();
    let axes = [0.3, -0.75, 0.625, -0.0, 0.125, 0.9375];
    for (i, v) in axes.into_iter().enumerate() {
        bits(f, child, 0x70 + 4 * i as u32, v);
    }
}

fn basis_case(name: &'static str, seed: fn(&mut Fixture), object: u32, outputs: &[Reg], typed: bool) -> (Case, bool) {
    let mut args = Args::none().with_reg(Reg::Eax, object);
    for &reg in outputs {
        args = args.with_mem(Slot::Reg(reg), &[0xdead_beef, 0xcafe_babe, 0x8000_0000]);
    }
    (sim_ai::case!(0xb9fc0, name, seed: seed, args: args, compare: [Cmp::Mem, Cmp::Objects]), typed)
}

pub fn basis_cases() -> Vec<(Case, bool)> {
    use Reg::{Edi, Esi};
    let local = |f: &mut Fixture| basis_scene(f, NONE, 0x200, 0);
    let rotated = |f: &mut Fixture| basis_scene(f, PARENT, 0x180, 3);
    vec![
        basis_case("local axes", local, CHILD, &[Esi, Edi], true),
        basis_case("local forward alone", local, CHILD, &[Esi], true),
        basis_case("local up alone preserves negative zero", local, CHILD, &[Edi], true),
        basis_case("no local output", local, CHILD, &[], true),
        basis_case("rotate both axes without scale or translation", rotated, CHILD, &[Esi, Edi], true),
        basis_case("rotate forward alone at node -1", |f| basis_scene(f, PARENT, 0x200, -1), CHILD, &[Esi], true),
        basis_case("rotate up alone with a negative array offset", |f| basis_scene(f, PARENT, -0x40, 12), CHILD, &[Edi], true),
        basis_case("ignore both salts", |f| basis_scene(f, PARENT ^ 0xaaaa_0000, 0x200, 1), CHILD ^ 0x1111_0000, &[Esi, Edi], true),
        basis_case("the rotation ends exactly at the parent body boundary", |f| {
            basis_scene(f, PARENT, 0x3d8, 0);
            let p = f.objects.handle_at(0).unwrap();
            for (i, &v) in MATRIX[..9].iter().enumerate() {
                bits(f, p, 0x3dc + 4 * i as u32, v);
            }
        }, CHILD, &[Esi, Edi], true),
        basis_case("null outputs do not read the matrix", |f| basis_scene(f, PARENT, 0x3f0, 0), CHILD, &[], true),
        basis_case("rotation past the parent body", |f| basis_scene(f, PARENT, 0x3f0, 0), CHILD, &[Edi], false),
        basis_case("rotation before the parent body", |f| basis_scene(f, PARENT, -0x40, 0), CHILD, &[Esi], false),
    ]
}

fn parent_case(name: &'static str, seed: fn(&mut Fixture), object: u32, typed: bool) -> (Case, bool) {
    let args = Args::none().with_reg(Reg::Ecx, object);
    (sim_ai::case!(0xbaf80, name, seed: seed, args: args, compare: [Cmp::Ret, Cmp::Objects, Cmp::Raw]), typed)
}

pub fn parent_cases() -> Vec<(Case, bool)> {
    vec![
        parent_case("none stays none", |_| {}, NONE, true),
        parent_case("a root retains the caller's salt", |f| {
            seed::object(f, 5, 0);
        }, PARENT ^ 0x1111_0000, true),
        parent_case("a child returns its parent", |f| scene(f, PARENT, 0x200, 0, 1.0, [0.0; 3]), CHILD, true),
        parent_case("follow stale salts and return the full last link", |f| {
            let root = seed::object(f, 5, 0);
            let middle = seed::object(f, 5, 0);
            let leaf = seed::object(f, 5, 0);
            seed::set_u32(f, middle, 0x14, root.raw() ^ 0xaaaa_0000);
            seed::set_u32(f, leaf, 0x14, middle.raw() ^ 0xbbbb_0000);
        }, 0x1234_0002, true),
        parent_case("only guest memory holds the final parent word", |f| {
            seed::object(f, 5, 0);
            let child = seed::object(f, 5, 0);
            let record = f.objects.get_mut(child).unwrap();
            record.body_addr = RAW_BASE;
            record.body_size = 0x14;
            record.body.truncate(0x14);
            f.raw.push((RAW_BASE + 0x14, PARENT.to_le_bytes().to_vec()));
        }, CHILD, false),
    ]
}
