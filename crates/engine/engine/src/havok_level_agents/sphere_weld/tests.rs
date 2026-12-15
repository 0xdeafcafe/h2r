use super::*;
use guest_layout::testing::FakeGuest;

fn put4(g: &mut FakeGuest, at: u32, v: [f32; 4]) {
    for (i, x) in v.into_iter().enumerate() {
        g.put_f32(at + 4 * i as u32, x);
    }
}

fn get4(g: &FakeGuest, at: u32) -> [f32; 4] {
    std::array::from_fn(|i| g.f32(at + 4 * i as u32).unwrap())
}

/// The nearest candidate is picked first; a later one its plane hides
/// (offset 0.1 along its normal, the limit 0.5) gets kind 0 and leaves
/// the active ones; one 5 along it stays.
#[test]
fn the_nearest_candidate_hides_those_behind_its_plane() {
    let mut g = FakeGuest::new();
    let (data, input) = (0x1000, 0x2000);
    g.put_f32(NEAR, -1.0).put_u32(input + 0xc, 0x3000).put_f32(0x300c, 0.5);
    for (i, (z, distance)) in [(5.0, 3.0), (0.0, 1.0), (0.1, 2.0)].into_iter().enumerate() {
        let c = data + CANDIDATE * i as u32;
        put4(&mut g, c, [0.0, 0.0, z, distance]);
        put4(&mut g, c + C_NORMAL, [0.0, 0.0, 1.0, 0.0]);
        g.put_u32(c + C_AGENT, 0x100 + i as u32).put_u32(c + C_KIND, 2);
    }
    assert_eq!(order(&mut g, data, 3, input, 0x1f80).unwrap().0, 2);
    let agents: Vec<u32> = (0..3).map(|i| g.u32(data + CANDIDATE * i + C_AGENT).unwrap()).collect();
    let kinds: Vec<u32> = (0..3).map(|i| g.u32(data + CANDIDATE * i + C_KIND).unwrap()).collect();
    assert_eq!(agents, [0x101, 0x100, 0x102]);
    assert_eq!(kinds, [2, 2, 0]);
}

/// In reach: the candidate sits on the sphere's surface toward the
/// polygon, its fourth lane the gap, kind 2 for a non-zero answer. Out of
/// reach: kind 0 and nothing written.
#[test]
fn a_candidate_in_reach_is_placed_and_one_out_of_reach_is_not() {
    let mut g = FakeGuest::new();
    let (out, centre, candidate) = (0x1000, 0x1100, 0x1200);
    put4(&mut g, out, [0.0, 0.0, 1.0, 0.0]);
    g.put_f32(out + 0x10, 0.5);
    put4(&mut g, centre, [1.0, 2.0, 3.0, 0.0]);
    g.map(candidate, CANDIDATE);
    let bits = f32::to_bits;
    assert_eq!(reach(&mut g, out, centre, candidate, bits(0.4), bits(0.2), bits(0.1), 7, 0x1f80).unwrap().kind, 2);
    let depth = (f64::from(0.2f32) - 0.5) as f32;
    let gap = (0.5 - (f64::from(0.4f32) + f64::from(0.2f32))) as f32;
    assert_eq!(get4(&g, candidate), [1.0, 2.0, 3.0 + depth, gap]);
    assert_eq!(get4(&g, candidate + C_NORMAL), [0.0, 0.0, 1.0, 0.0]);
    let mut far = FakeGuest::new();
    put4(&mut far, out, [0.0, 0.0, 1.0, 0.0]);
    far.put_f32(out + 0x10, 0.8);
    put4(&mut far, centre, [1.0, 2.0, 3.0, 0.0]);
    far.map(candidate, CANDIDATE);
    assert_eq!(reach(&mut far, out, centre, candidate, bits(0.4), bits(0.2), bits(0.1), 0, 0x1f80).unwrap().kind, 0);
    assert_eq!(get4(&far, candidate), [0.0; 4]);
}

#[test]
fn the_vertices_move_into_the_tree_space() {
    let mut g = FakeGuest::new();
    let (polygon, t, out) = (0x1000, 0x1100, 0x1200);
    for (i, v) in [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [10.0, 0.0, 0.0, 1.0]].into_iter().enumerate() {
        put4(&mut g, t + 0x10 * i as u32, v);
    }
    for (i, v) in [[1.0, 2.0, 3.0, 0.0], [4.0, 5.0, 6.0, 0.0], [7.0, 8.0, 9.0, 0.0]].into_iter().enumerate() {
        put4(&mut g, polygon + 0x10 + 0x10 * i as u32, v);
    }
    g.map(out, 0x30);
    assert_eq!(vertices(&mut g, polygon, t, out, 0x1f80).unwrap(), 0x1f80, "exact sums raise nothing");
    assert_eq!(get4(&g, out), [11.0, 2.0, 3.0, 1.0]);
    assert_eq!(get4(&g, out + 0x20), [17.0, 8.0, 9.0, 1.0]);
}

/// The x87 the hide test leaves: its last compare's condition codes (the
/// offset 0.1 against the limit 0.5: below, C0) and the stack balanced.
#[test]
fn the_order_leaves_the_last_compare_in_the_status_word() {
    let mut g = FakeGuest::new();
    let (data, input) = (0x1000, 0x2000);
    g.put_f32(NEAR, -1.0).put_u32(input + 0xc, 0x3000).put_f32(0x300c, 0.5);
    for (i, (z, distance)) in [(0.0, 1.0), (0.1, 2.0)].into_iter().enumerate() {
        let c = data + CANDIDATE * i as u32;
        put4(&mut g, c, [0.0, 0.0, z, distance]);
        put4(&mut g, c + C_NORMAL, [0.0, 0.0, 1.0, 0.0]);
        g.put_u32(c + C_KIND, 2);
    }
    let (active, x87, _) = order(&mut g, data, 2, input, 0x1f80).unwrap();
    assert_eq!(active, 1);
    let (and, or) = x87.exit();
    assert_eq!(and, !(SW_C0 | SW_C2 | SW_C3 | 0x0200));
    assert_eq!(or & (SW_C0 | SW_C2 | SW_C3), SW_C0);
    assert_eq!(or & 0x3800, 0, "TOP back where it was");
}
