//! World position, basis and parent reads over complete and partial object bodies.

use sim_objects::ObjectRecord;
use sim_world::Handle;

use super::*;

const BODY: usize = 0x400;
/// Where the parent's node matrices start in its body.
const NODES: i16 = 0x300;

fn put(body: &mut [u8], at: usize, bytes: &[u8]) {
    body[at..at + bytes.len()].copy_from_slice(bytes);
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// An object whose parent is `parent` (`NONE` for none) at node `node`, at local `position`.
fn child(objects: &mut Objects, parent: u32, node: i8, position: [f32; 3]) -> Handle {
    let mut body = vec![0u8; BODY];
    put(&mut body, 0x14, &parent.to_le_bytes());
    put(&mut body, 0x18, &[node as u8]);
    put(&mut body, 0x64, &floats(&position));
    objects.alloc(ObjectRecord { body_size: BODY as u16, body, ..ObjectRecord::default() }).expect("room")
}

/// An object with node matrix `node` at `NODES + node * 0x34`: scale, forward, left, up, translation.
fn parent(objects: &mut Objects, node: usize, scale: f32) -> Handle {
    let mut body = vec![0u8; BODY];
    put(&mut body, 0x14, &NONE.to_le_bytes());
    put(&mut body, 0x116, &NODES.to_le_bytes());
    let at = NODES as usize + node * 0x34;
    let words: Vec<f32> = std::iter::once(scale).chain((1..=12).map(|i| i as f32)).collect();
    put(&mut body, at, &floats(&words));
    objects.alloc(ObjectRecord { body_size: BODY as u16, body, ..ObjectRecord::default() }).expect("room")
}

fn bits(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

fn axes(t: &mut Objects, o: Handle, forward: [f32; 3], up: [f32; 3]) {
    let body = &mut t.get_mut(o).unwrap().body;
    put(body, 0x70, &floats(&forward));
    put(body, 0x7c, &floats(&up));
}

fn truncate(t: &mut Objects, o: Handle, len: u16) {
    let record = t.get_mut(o).unwrap();
    record.body_size = len;
    record.body.truncate(usize::from(len));
}

#[test]
fn an_object_with_no_parent_answers_its_local_position() {
    let mut t = Objects::default();
    let o = child(&mut t, NONE, 0, [1.0, 2.0, 3.0]);
    assert_eq!(object_origin(&t, o.raw()), Some(bits([1.0, 2.0, 3.0])));
}

#[test]
fn a_child_goes_through_its_parents_node_matrix() {
    let mut t = Objects::default();
    let p = parent(&mut t, 0, 1.0);
    let o = child(&mut t, p.raw(), 0, [1.0, 2.0, 3.0]);
    // x: (7*3 + 4*2) + 1*1 + 10, y: (8*3 + 5*2) + 2*1 + 11, z: (9*3 + 6*2) + 3*1 + 12.
    assert_eq!(object_origin(&t, o.raw()), Some(bits([40.0, 47.0, 54.0])));
}

#[test]
fn a_scale_other_than_one_multiplies_the_local_position_first() {
    let mut t = Objects::default();
    let p = parent(&mut t, 2, 2.0);
    let o = child(&mut t, p.raw(), 2, [1.0, 2.0, 3.0]);
    // The local position is (2, 4, 6).
    let at = |r: [f32; 3], t: f32| (r[2] * 6.0 + r[1] * 4.0) + r[0] * 2.0 + t;
    assert_eq!(object_origin(&t, o.raw()), Some(bits([at([1.0, 4.0, 7.0], 10.0), at([2.0, 5.0, 8.0], 11.0), at([3.0, 6.0, 9.0], 12.0)])));
}

#[test]
fn a_slot_is_found_whatever_its_salt() {
    let mut t = Objects::default();
    let p = parent(&mut t, 0, 1.0);
    let o = child(&mut t, p.raw() ^ 0xffff_0000, 0, [1.0, 2.0, 3.0]);
    assert_eq!(object_origin(&t, o.raw() ^ 0x00ff_0000), Some(bits([40.0, 47.0, 54.0])));
}

#[test]
fn what_the_held_bytes_do_not_settle_is_left_to_the_guest() {
    let mut t = Objects::default();
    let p = parent(&mut t, 0, 1.0);
    // A slot the table holds nothing live in, as the object or as the parent.
    assert_eq!(object_origin(&t, 0xe000_0009), None);
    let orphan = child(&mut t, 0xe000_0009, 0, [1.0, 2.0, 3.0]);
    assert_eq!(object_origin(&t, orphan.raw()), None);
    // A node whose matrix is not wholly inside the parent's body: past the end, and before its start.
    let past = child(&mut t, p.raw(), 127, [1.0, 2.0, 3.0]);
    assert_eq!(object_origin(&t, past.raw()), None);
    let before = child(&mut t, p.raw(), -128, [1.0, 2.0, 3.0]);
    assert_eq!(object_origin(&t, before.raw()), None);
    // A body too short for the position, and a parent too short to hold its nodes offset.
    let mut short = ObjectRecord { body_size: 0x60, body: vec![0; 0x60], ..ObjectRecord::default() };
    short.body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
    let short = t.alloc(short).expect("room");
    assert_eq!(object_origin(&t, short.raw()), None);
    let stub = t.alloc(ObjectRecord { body_size: 0x100, body: vec![0; 0x100], ..ObjectRecord::default() }).expect("room");
    let on_stub = child(&mut t, stub.raw(), 0, [1.0, 2.0, 3.0]);
    assert_eq!(object_origin(&t, on_stub.raw()), None);
}

#[test]
fn local_axes_preserve_the_words_and_only_requested_axes_must_fit() {
    let mut t = Objects::default();
    let o = child(&mut t, NONE, 0, [0.0; 3]);
    let local = [-0.0, f32::from_bits(0x7fc0_4321), f32::from_bits(1)];
    axes(&mut t, o, local, [1.0, 2.0, 3.0]);
    let mut f = [4.0; 3];
    let mut u = [5.0; 3];
    assert_eq!(object_basis(&t, o.raw(), None, Some(&mut u)), Some(()));
    assert_eq!(bits(u), bits([1.0, 2.0, 3.0]));
    truncate(&mut t, o, 0x7c);
    assert_eq!(object_basis(&t, o.raw(), Some(&mut f), Some(&mut u)), None);
    assert_eq!(bits(f), bits([4.0; 3]));
    assert_eq!(bits(u), bits([1.0, 2.0, 3.0]));
    assert_eq!(object_basis(&t, o.raw(), Some(&mut f), None), Some(()));
    assert_eq!(bits(f), bits(local));
    truncate(&mut t, o, 0x18);
    assert_eq!(object_basis(&t, o.raw(), None, None), Some(()));
    assert_eq!(object_basis(&t, o.raw(), Some(&mut f), None), None);
}

#[test]
fn basis_uses_signed_node_and_array_offsets_and_only_the_rotation() {
    for (offset, node) in [(NODES + 0x34, -1), (-12, 15)] {
        let mut t = Objects::default();
        let p = parent(&mut t, 0, 2.5);
        put(&mut t.get_mut(p).unwrap().body, 0x116, &offset.to_le_bytes());
        let o = child(&mut t, p.raw() ^ 0x55aa_0000, node, [1.0, 2.0, 3.0]);
        axes(&mut t, o, [1.0, 2.0, 3.0], [-1.0, 2.0, 0.0]);
        let mut f = [0.0; 3];
        let mut u = [0.0; 3];
        // The last rotation word fits exactly, while the origin would need the translation too.
        truncate(&mut t, p, NODES as u16 + 0x28);
        assert_eq!(object_origin(&t, o.raw()), None);
        assert_eq!(object_basis(&t, o.raw() ^ 0x1234_0000, Some(&mut f), Some(&mut u)), Some(()));
        assert_eq!(bits(f), bits([30.0, 36.0, 42.0]));
        assert_eq!(bits(u), bits([7.0, 8.0, 9.0]));
        truncate(&mut t, p, NODES as u16 + 0x27);
        assert_eq!(object_basis(&t, o.raw(), None, Some(&mut u)), None);
        assert_eq!(object_basis(&t, o.raw(), None, None), Some(()));
        truncate(&mut t, p, 0x117);
        assert_eq!(object_basis(&t, o.raw(), None, None), None);
    }
}

#[test]
fn basis_sums_z_and_y_before_x() {
    let mut t = Objects::default();
    let p = parent(&mut t, 0, 3.0);
    let o = child(&mut t, p.raw(), 0, [0.0; 3]);
    axes(&mut t, o, [16_777_216.0, 0.25, 0.125], [0.0; 3]);
    let mut f = [0.0; 3];
    assert_eq!(object_basis(&t, o.raw(), Some(&mut f), None), Some(()));
    assert_eq!(bits(f), bits([16_777_218.0, 33_554_436.0, 50_331_652.0]));
}

#[test]
fn ultimate_parent_keeps_the_last_raw_link_and_handles_none() {
    let mut t = Objects::default();
    assert_eq!(object_ultimate_parent(&t, NONE), Some(NONE));
    let root = child(&mut t, NONE, 0, [0.0; 3]).raw() ^ 0x1234_0000;
    let middle = child(&mut t, root, 0, [0.0; 3]);
    let leaf = child(&mut t, middle.raw() ^ 0x2222_0000, 0, [0.0; 3]);
    assert_eq!(object_ultimate_parent(&t, root), Some(root));
    assert_eq!(object_ultimate_parent(&t, leaf.raw()), Some(root));
}

#[test]
fn unresolved_links_and_cycles_have_no_typed_root() {
    let mut t = Objects::default();
    let missing = 0xe000_0009;
    let a = child(&mut t, missing, 0, [0.0; 3]);
    let b = child(&mut t, a.raw(), 0, [0.0; 3]);
    assert_eq!(object_basis(&t, missing, None, None), None);
    assert_eq!(object_basis(&t, a.raw(), None, None), None);
    assert_eq!(object_ultimate_parent(&t, missing), None);
    assert_eq!(object_ultimate_parent(&t, b.raw()), None);
    put(&mut t.get_mut(a).unwrap().body, 0x14, &b.raw().to_le_bytes());
    assert_eq!(object_ultimate_parent(&t, b.raw()), None);
    truncate(&mut t, a, 0x17);
    assert_eq!(object_ultimate_parent(&t, b.raw()), None);
    assert_eq!(object_basis(&t, a.raw(), None, None), None);
}
