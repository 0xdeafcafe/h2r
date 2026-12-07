//! The retail hill strip's geometry against the traced constants
//! (docs/formats/game-markers/gametype-marker-forms.md, "The retail hill
//! strip").
use super::*;

const C: [f32; 3] = [0.2, 0.4, 0.6];

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn area(shape: Shape) -> Area {
    Area { shape, below: 0.5, above: 1.5 }
}

/// A 4 by 3 box round the origin, counter-clockwise: edges of 4, 3, 4, 3.
fn box_ring() -> Ring {
    Ring::of(&area(Shape::Box { half: [2.0, 1.5] }), &Place::facing([0.0, 0.0, 0.0], 0.0)).unwrap()
}

#[test]
fn the_traced_constants_hold() {
    assert_eq!(HEIGHT, f32::from_bits(0x3f4c_cccd));
    assert_eq!(TILE_ASPECT, f32::from_bits(0x3f99_999a));
    assert_eq!(FADE_REACH, f32::from_bits(0x3fc0_0000));
    assert_eq!(NEAR_REACH, f32::from_bits(0x4000_0000));
    assert_eq!(EDGE, f32::from_bits(0x38d1_b717));
    assert_eq!(MIN_TILES, 2);
    assert_eq!(SCROLL_PERIOD, 2.0);
}

#[test]
fn a_ring_has_its_mean_centre_farthest_radius_and_closed_perimeter() {
    let ring = Ring::of(&area(Shape::Radius(5.0)), &Place::facing([10.0, -4.0, 2.5], 0.0)).unwrap();
    assert_eq!(ring.points.len(), crate::area::SEGMENTS);
    assert!(close(ring.centre[0], 10.0) && close(ring.centre[1], -4.0), "{:?}", ring.centre);
    assert!(close(ring.radius, 5.0));
    assert_eq!(ring.base, 2.5);
    let b = box_ring();
    assert!(close(b.perimeter, 14.0));
    assert!(close(b.radius, 2.5));
}

#[test]
fn a_ball_or_a_degenerate_outline_has_no_ring() {
    assert!(Ring::of(&area(Shape::Sphere(3.0)), &Place::facing([0.0; 3], 0.0)).is_none());
    assert!(Ring::new(vec![[0.0, 0.0], [1.0, 0.0]], 0.0).is_none());
    assert!(Ring::new(vec![[1.0, 1.0]; 3], 0.0).is_none());
    assert!(Ring::new(vec![[0.0, 0.0], [f32::NAN, 0.0], [0.0, 1.0]], 0.0).is_none());
}

#[test]
fn tiles_round_the_perimeter_over_a_tile_width_with_at_least_two() {
    // One tile is 0.8 * 1.2 = 0.96 wide.
    assert_eq!(tiles(14.0), 15, "14 / 0.96 = 14.58");
    assert_eq!(tiles(9.7), 10, "9.7 / 0.96 = 10.10");
    assert_eq!(tiles(0.5), MIN_TILES);
    assert_eq!(tiles(0.0), MIN_TILES);
}

#[test]
fn the_scroll_is_the_phase_of_a_two_second_period() {
    assert_eq!(scroll(0.0), 0.0);
    assert!(close(scroll(1.0), 0.5));
    assert!(close(scroll(2.5), 0.25));
    assert!(close(scroll(7.0), 0.5));
}

#[test]
fn a_strip_has_a_floor_and_top_vertex_a_column_and_closes_on_its_first_point() {
    let ring = box_ring();
    let s = strip(&ring, None, C, 1.0);
    assert_eq!(s.len(), 2 * (ring.points.len() + 1));
    for pair in s.chunks_exact(2) {
        assert_eq!(pair[0].position[2], ring.base);
        assert!(close(pair[1].position[2], ring.base + HEIGHT));
        assert_eq!(pair[0].uv[1], 1.0, "v is 1 at the floor");
        assert_eq!(pair[1].uv[1], 0.0, "v is 0 at the top");
        assert_eq!(pair[0].uv[0], pair[1].uv[0]);
        assert_eq!(pair[0].colour, [C[0], C[1], C[2], 1.0]);
    }
    let last = &s[s.len() - 2];
    assert_eq!(last.position[..2], s[0].position[..2]);
}

#[test]
fn u_steps_by_the_edge_before_each_column_and_ends_on_whole_tiles() {
    let ring = box_ring();
    let per_unit = tiles(ring.perimeter) as f32 / ring.perimeter;
    let s = strip(&ring, None, C, 1.0);
    let u: Vec<f32> = s.chunks_exact(2).map(|p| p[0].uv[0]).collect();
    assert_eq!(u[0], 0.0);
    // Column 1 is behind column 0 by the closing edge (point 3 to point
    // 0, 3 long), not by the edge from point 0 to point 1 (4 long).
    assert!(close(u[1], -3.0 * per_unit), "{}", u[1]);
    assert!(close(u[2], -(3.0 + 4.0) * per_unit), "{}", u[2]);
    assert!(close(u[4], -(tiles(ring.perimeter) as f32)), "{}", u[4]);
}

#[test]
fn the_eye_fades_the_strip_over_one_and_a_half_radii_past_the_ring() {
    let ring = Ring::of(&area(Shape::Radius(4.0)), &Place::facing([0.0; 3], 0.0)).unwrap();
    assert_eq!(eye_fade(&ring, [0.0, 0.0]), 1.0);
    assert_eq!(eye_fade(&ring, [3.9, 0.0]), 1.0);
    assert!(close(eye_fade(&ring, [4.0 + 3.0, 0.0]), 0.5));
    assert_eq!(eye_fade(&ring, [12.0, 0.0]), 0.0, "past the reach the fade is held at 0");
    assert!(strip(&ring, Some([20.0, 0.0]), C, 1.0).is_empty(), "faded out: nothing drawn");
}

#[test]
fn a_column_is_whole_near_the_eye_and_falls_off_over_one_radius() {
    let ring = Ring::of(&area(Shape::Radius(4.0)), &Place::facing([0.0; 3], 0.0)).unwrap();
    // Fade 0.5: whole to 2 * 4 * 0.5 = 4 from the eye, then falling to
    // nothing over one radius less EDGE, at 8 - EDGE.
    let eye = [0.0, 0.0];
    assert_eq!(column_alpha(&ring, 0.5, eye, [3.0, 0.0]), 1.0);
    assert!(close(column_alpha(&ring, 0.5, eye, [4.0, 0.0]), 1.0));
    let half = column_alpha(&ring, 0.5, eye, [6.0, 0.0]);
    assert!(close(half, 0.5), "{half}");
    assert_eq!(column_alpha(&ring, 0.5, eye, [9.0, 0.0]), 0.0);
    // From inside the ring every column is whole.
    let s = strip(&ring, Some([0.0, 0.0]), C, 1.0);
    assert!(s.iter().all(|v| v.colour[3] == 1.0));
}

#[test]
fn each_state_scales_the_strip_and_live_is_the_retail_strip() {
    let order: Vec<f32> = AreaState::ALL.iter().map(|&s| intensity(s)).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    assert_eq!(intensity(AreaState::Active), 1.0);
    let ring = box_ring();
    let rest = strip(&ring, None, C, intensity(AreaState::Rest));
    assert!(rest.iter().all(|v| close(v.colour[3], crate::look::HILL_STRIP_REST)));
}

#[test]
fn a_strip_of_k_columns_is_two_k_minus_two_triangles() {
    let ring = box_ring();
    let s = strip(&ring, None, C, 1.0);
    let t = triangles(&s);
    assert_eq!(t.len(), 3 * (s.len() - 2));
    assert_eq!(t[3..6], [s[1], s[2], s[3]]);
}
