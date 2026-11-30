//! `clip_polygon` `0x23a6f0` and `surface_plane_reach` `0x17d900`
//! (docs/rewrites/sim-effects/decal-builder-port.md, "The 18 functions"); lane C adds `clip_surface` here.

use std::cmp::Ordering;

use super::{Bsp, DecalWorld, Fpu, Tuning};

/// What `0x23a6f0` leaves besides the points it wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clipped {
    /// `ax`: the number of points written to the output, or -1 when the output reached its
    /// capacity (the input is then copied out whole).
    pub count: i16,
    /// The flag byte the caller may pass a pointer to: set when an edge crossed the plane and
    /// there was room to cut it.
    pub crossed: bool,
    /// The out mask: bit `i` is set for an output point that is a new point on the plane, or
    /// that kept its input mask bit. Meaningful when the caller passed a mask.
    pub mask: u32,
}

/// `0x23a6f0`: clips a 2D polygon by one half-plane.
///
/// `input` is the polygon (`n = input.len()` as an `s16`), `plane` the half-plane's `(a, b, d)`
/// (a point is inside when `a*x + b*y - d >= 0`), `capacity` the most points the output may
/// hold, `mask` the caller's per-point bit mask in and `eps` the distance a point may sit off
/// the plane before it counts as outside it (`0x20`).
///
/// Walks each point against its predecessor (the last point first). A crossing adds the point
/// where the edge meets the plane, with its parameter clamped to `[0, 1]`; an inside point is
/// copied. A point within `eps` of the first output point or of the one before it is dropped
/// again. With no point more than `eps` inside, nothing is output; with none more than `eps`
/// outside, the input is output whole. `out` is cleared and holds `count` points on return
/// (the input's, when the count is -1).
pub fn clip_polygon(
    fpu: &mut Fpu,
    t: &Tuning,
    input: &[[u32; 2]],
    plane: [u32; 3],
    capacity: u16,
    mask: Option<u32>,
    eps: u32,
    out: &mut Vec<[u32; 2]>,
) -> Clipped {
    let n = input.len() as u16 as i16;
    out.clear();
    let mut count: i16 = 0;
    let mut crossed = false;
    let mut out_mask = 0u32;
    let mut any_far = false;
    let mut any_near_negative = false;
    let mut overflow = false;

    // The distance of a point from the plane: `y*b + a*x - d`.
    fn side(fpu: &mut Fpu, plane: &[u32; 3], p: &[u32; 2]) -> u32 {
        let yb = fpu.mul(p[1], plane[1]);
        let ax = fpu.mul(plane[0], p[0]);
        let s = fpu.add(yb, ax);
        fpu.sub(s, plane[2])
    }
    fn put(out: &mut Vec<[u32; 2]>, at: usize, p: [u32; 2]) {
        if out.len() <= at {
            out.resize(at + 1, [0, 0]);
        }
        out[at] = p;
    }
    if n > 0 {
        let zero = t.zero;
        let mut previous = input[(n as usize) - 1];
        let d_previous = side(fpu, &plane, &previous);
        let mut previous_in = fpu.comiss(d_previous, zero).jae();
        for i in 0..n as usize {
            let p = input[i];
            let d = side(fpu, &plane, &p);
            let inside = fpu.comiss(d, zero).jae();
            if fpu.comiss(d, eps).ja() {
                any_far = true;
            } else {
                let neg_eps = fpu.sub(zero, eps);
                if fpu.comiss(neg_eps, d).ja() {
                    any_near_negative = true;
                }
            }
            if inside != previous_in {
                if count as u16 == capacity {
                    overflow = true;
                    break;
                }
                crossed = true;
                // The edge from `p` to its predecessor meets the plane at `s` along it.
                let dx = fpu.sub(previous[0], p[0]);
                let dy = fpu.sub(previous[1], p[1]);
                let a = fpu.mul(plane[0], dx);
                let b = fpu.mul(dy, plane[1]);
                let denom = fpu.add(a, b);
                // `ucomiss`, then `test ah, 0x44; jnp`: only an ordered equal is taken.
                let s = if fpu.ucomiss(denom, zero).0 == Some(Ordering::Equal) {
                    zero
                } else {
                    let yb = fpu.mul(p[1], plane[1]);
                    let ax = fpu.mul(plane[0], p[0]);
                    let q = fpu.add(yb, ax);
                    let q = fpu.sub(q, plane[2]);
                    let q = fpu.div(q, denom);
                    let neg = fpu.sub(zero, q);
                    if fpu.comiss(zero, neg).jbe() {
                        // 0 <= -q, or a NaN: the high clamp.
                        if fpu.comiss(neg, t.unit).jbe() {
                            neg
                        } else {
                            t.unit
                        }
                    } else {
                        zero
                    }
                };
                let x = fpu.mul(s, dx);
                let x = fpu.add(x, p[0]);
                let y = fpu.mul(dy, s);
                let y = fpu.add(y, p[1]);
                out_mask |= 1u32 << (count as i32 & 31);
                put(out, count as usize, [x, y]);
                count += 1;
                if count != 1 && is_duplicate(fpu, eps, out, count) {
                    count -= 1;
                }
            }
            if inside {
                if count as u16 == capacity {
                    overflow = true;
                    break;
                }
                put(out, count as usize, p);
                let bit = 1u32 << (count as i32 & 31);
                match mask {
                    Some(m) if m & (1u32 << (i as i32 & 31)) != 0 => out_mask |= bit,
                    _ => out_mask &= !bit,
                }
                count += 1;
                if count != 1 && is_duplicate(fpu, eps, out, count) {
                    count -= 1;
                }
            }
            previous = p;
            previous_in = inside;
        }
    }

    if overflow {
        out.clear();
        out.extend_from_slice(input);
        return Clipped {
            count: -1,
            crossed,
            mask: out_mask,
        };
    }
    // `0x23aa09`: under three points nothing was cut; then, with no point more than `eps`
    // inside the output is empty, and with none more than `eps` outside it is the input.
    let kept = if count < 3 { 0 } else { count };
    let count = if !any_far {
        0
    } else if any_near_negative {
        kept
    } else {
        out.clear();
        out.extend_from_slice(input);
        n
    };
    out.truncate(count.max(0) as usize);
    Clipped {
        count,
        crossed,
        mask: out_mask,
    }
}

/// `|a - b| < eps` for one coordinate, on the x87: `fld a; fsub b; fabs; fld eps; fcomip`.
fn nearer_than(fpu: &mut Fpu, eps: u32, a: u32, b: u32) -> bool {
    let d = fpu.x87.sub(fpu.x87.load32(a), fpu.x87.load32(b));
    let mag = fpu.x87.abs(d);
    let e = fpu.x87.load32(eps);
    fpu.fcomip(e, mag).ja()
}

/// The retail tail of an append: the point just written is dropped again when it is within
/// `eps` (both coordinates, strictly) of the first output point or of the one before it.
fn is_duplicate(fpu: &mut Fpu, eps: u32, out: &[[u32; 2]], count: i16) -> bool {
    let last = out[count as usize - 1];
    let first = out[0];
    if nearer_than(fpu, eps, last[0], first[0]) && nearer_than(fpu, eps, last[1], first[1]) {
        return true;
    }
    let before = out[count as usize - 2];
    nearer_than(fpu, eps, last[0], before[0]) && nearer_than(fpu, eps, last[1], before[1])
}

/// `0x17d900`: the least absolute distance from the vertices of surface `surface` to `plane`,
/// walking the surface's edge ring. Each distance is the x87 dot `z*c + y*b + x*a - d`, stored
/// as an `f32` of its magnitude; the answer starts at [`Tuning::far`] and takes each distance
/// not above it (so a NaN replaces it).
pub fn surface_plane_reach(
    fpu: &mut Fpu,
    t: &Tuning,
    world: &dyn DecalWorld,
    bsp: Bsp,
    surface: u32,
    plane: &[u32; 4],
) -> u32 {
    let first = world.bsp_surface(bsp, surface).first_edge;
    let mut best = t.far;
    let mut edge_index = first;
    loop {
        let edge = world.bsp_edge(bsp, edge_index);
        // The edge belongs to the surface on its right when `right_surface` names it: its
        // start vertex is the surface's, and the ring goes on by the reverse edge.
        let own = edge.right_surface == surface as i32;
        let vertex = world.bsp_vertex(
            bsp,
            if own {
                edge.start_vertex
            } else {
                edge.end_vertex
            },
        );
        let x = &fpu.x87;
        let ld = |b: u32| x.load32(b);
        let zc = x.mul(ld(vertex[2]), ld(plane[2]));
        let yb = x.mul(ld(vertex[1]), ld(plane[1]));
        let s = x.add(zc, yb);
        let xa = x.mul(ld(vertex[0]), ld(plane[0]));
        let s = x.add(s, xa);
        let dist = x.sub(s, ld(plane[3]));
        let cur = x.store32(x.abs(dist));
        // `fld best; fld cur; fcomip st, st(1)`: `ja` keeps best.
        let (c, b) = (x.load32(cur), x.load32(best));
        if !fpu.fcomip(c, b).ja() {
            best = cur;
        }
        edge_index = if own {
            edge.reverse_edge
        } else {
            edge.forward_edge
        };
        if edge_index == first {
            return best;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decal_build::{BspEdge, BspSurface, CallerWords, GameTime, TagData};

    fn b(v: f32) -> u32 {
        v.to_bits()
    }
    fn pts(p: &[[f32; 2]]) -> Vec<[u32; 2]> {
        p.iter().map(|q| [b(q[0]), b(q[1])]).collect()
    }
    fn back(p: &[[u32; 2]]) -> Vec<[f32; 2]> {
        p.iter()
            .map(|q| [f32::from_bits(q[0]), f32::from_bits(q[1])])
            .collect()
    }
    const EPS: f32 = 1e-4;

    fn clip(poly: &[[f32; 2]], plane: [f32; 3], mask: Option<u32>) -> (Clipped, Vec<[f32; 2]>) {
        let mut fpu = Fpu::retail();
        let mut out = Vec::new();
        let r = clip_polygon(
            &mut fpu,
            &Tuning::RETAIL,
            &pts(poly),
            plane.map(b),
            12,
            mask,
            b(EPS),
            &mut out,
        );
        assert!(fpu.exact());
        (r, back(&out))
    }

    const SQUARE: [[f32; 2]; 4] = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];

    #[test]
    fn a_square_clipped_by_a_vertical_line_keeps_the_half_inside() {
        // Inside is x >= 1: 1*x + 0*y - 1 >= 0.
        let (r, out) = clip(&SQUARE, [1.0, 0.0, 1.0], None);
        assert_eq!(r.count, 4);
        assert!(r.crossed);
        // Walks from the last point (0,2): out, (0,0): out, (2,0): in crossing from (0,0),
        // so the cut (1,0) comes first, then (2,0), (2,2), then the cut on the top edge.
        assert_eq!(out, vec![[1.0, 0.0], [2.0, 0.0], [2.0, 2.0], [1.0, 2.0]]);
    }

    #[test]
    fn the_out_mask_marks_new_points_and_carries_the_inputs_bits() {
        // Input bit 1 and 2 set; the cut points are new (set), the copied points keep theirs.
        let (r, _) = clip(&SQUARE, [1.0, 0.0, 1.0], Some(0b0110));
        // Output: cut(1,0) new, (2,0) from input 1, (2,2) from input 2, cut (1,2) new.
        assert_eq!(r.mask, 0b1111);
        let (r, _) = clip(&SQUARE, [1.0, 0.0, 1.0], Some(0b0000));
        assert_eq!(r.mask, 0b1001, "the two cuts only");
        // No mask: a copied point's bit is cleared, a new one's is set.
        let (r, _) = clip(&SQUARE, [1.0, 0.0, 1.0], None);
        assert_eq!(r.mask, 0b1001);
    }

    #[test]
    fn a_polygon_wholly_inside_is_copied_and_wholly_outside_is_dropped() {
        let (r, out) = clip(&SQUARE, [1.0, 0.0, -1.0], None);
        assert_eq!((r.count, r.crossed), (4, false));
        assert_eq!(out, SQUARE.to_vec());
        let (r, out) = clip(&SQUARE, [1.0, 0.0, 5.0], None);
        assert_eq!((r.count, r.crossed), (0, false));
        assert!(out.is_empty());
    }

    #[test]
    fn a_polygon_on_the_plane_has_nothing_more_than_eps_inside() {
        // Every point on x = 0: distance 0, not above eps: nothing is output.
        let (r, out) = clip(&[[0.0, 0.0], [0.0, 1.0], [0.0, 2.0]], [1.0, 0.0, 0.0], None);
        assert_eq!(r.count, 0);
        assert!(out.is_empty());
    }

    #[test]
    fn a_full_output_gives_up_and_hands_the_input_back() {
        let mut fpu = Fpu::retail();
        let mut out = Vec::new();
        let r = clip_polygon(
            &mut fpu,
            &Tuning::RETAIL,
            &pts(&SQUARE),
            [1.0, 0.0, 1.0].map(b),
            3,
            None,
            b(EPS),
            &mut out,
        );
        assert_eq!(r.count, -1);
        assert_eq!(back(&out), SQUARE.to_vec(), "the input, whole");
    }

    #[test]
    fn a_point_within_eps_of_the_first_or_the_last_output_is_dropped() {
        // A triangle whose cut lands on a corner twice: the clip of the triangle by the
        // line x = 1 through its apex (1, 1) gives the apex once.
        let tri = [[0.0, 0.0], [1.0, 1.0], [0.0, 2.0]];
        let (r, out) = clip(&tri, [-1.0, 0.0, -1.0], None);
        // Inside is -x + 1 >= 0 ... x <= 1: every point is inside; copied whole.
        assert_eq!(r.count, 3);
        assert_eq!(out, tri.to_vec());
        // Inside is x >= 1: only the apex sits on the line (distance 0): nothing is more than
        // eps inside.
        let (r, _) = clip(&tri, [1.0, 0.0, 1.0], None);
        assert_eq!(r.count, 0);
        // Two points 0.00005 apart on the inside: the second is dropped.
        let sliver = [
            [1.0, 0.0],
            [1.00005, 0.0],
            [3.0, 0.0],
            [3.0, 3.0],
            [-3.0, 3.0],
        ];
        let (r, out) = clip(&sliver, [1.0, 0.0, 0.0], None);
        assert!(
            out.windows(2)
                .all(|w| (w[0][0] - w[1][0]).abs() >= EPS || (w[0][1] - w[1][1]).abs() >= EPS),
            "{out:?}"
        );
        assert_eq!(r.count as usize, out.len());
    }

    #[test]
    fn nothing_to_clip_returns_nothing() {
        let (r, out) = clip(&[], [1.0, 0.0, 0.0], None);
        assert_eq!((r.count, r.crossed, r.mask), (0, false, 0));
        assert!(out.is_empty());
        let (r, _) = clip(&[[1.0, 1.0], [2.0, 2.0]], [1.0, 0.0, 0.0], None);
        assert_eq!(r.count, 2, "two points, both inside, are copied whole");
    }

    /// One triangle surface: its three vertices, a ring of three edges.
    struct Tri;
    impl DecalWorld for Tri {
        fn tag_data(&self, _: u32) -> Option<TagData> {
            None
        }
        fn read_u8(&self, _: u32) -> u8 {
            0
        }
        fn read_u16(&self, _: u32) -> u16 {
            0
        }
        fn read_u32(&self, _: u32) -> u32 {
            0
        }
        fn bsp_surface(&self, _: Bsp, _: u32) -> BspSurface {
            BspSurface {
                plane: 0,
                first_edge: 0,
            }
        }
        fn bsp_edge(&self, _: Bsp, i: u32) -> BspEdge {
            // Edge i runs vertex i to vertex i+1; the surface 7 is on its right; the ring
            // goes on by the reverse edge, i+1 (mod 3).
            BspEdge {
                start_vertex: i,
                end_vertex: (i + 1) % 3,
                forward_edge: 99,
                reverse_edge: (i + 1) % 3,
                left_surface: -1,
                right_surface: 7,
            }
        }
        fn bsp_vertex(&self, _: Bsp, i: u32) -> [u32; 3] {
            [[0.0f32, 0.0, 1.0], [1.0, 0.0, 3.0], [0.0, 1.0, 2.0]][i as usize].map(f32::to_bits)
        }
        fn plane(&self, _: Bsp, _: i32) -> [u32; 4] {
            [0; 4]
        }
        fn sphere_reaches(&self, _: Bsp, _: u32, _: [u32; 3], _: u32) -> bool {
            false
        }
        fn game_time(&self) -> GameTime {
            GameTime {
                tick: 0,
                seconds_per_tick: 0,
            }
        }
        fn caller_words(&self) -> CallerWords {
            CallerWords {
                hit: [0; 3],
                site: 0,
                stamp: 0,
            }
        }
        fn shade(&self, _: [u32; 3]) -> [u32; 3] {
            [0; 3]
        }
    }

    #[test]
    fn the_reach_is_the_nearest_vertex_distance_to_the_plane() {
        let mut fpu = Fpu::retail();
        // The plane z = 0.5 (0, 0, 1, 0.5): the vertices' distances are 0.5, 2.5 and 1.5.
        let r = surface_plane_reach(
            &mut fpu,
            &Tuning::RETAIL,
            &Tri,
            Bsp(0),
            7,
            &[0, 0, b(1.0), b(0.5)],
        );
        assert_eq!(f32::from_bits(r), 0.5);
        // The plane z = 3 passes through the second vertex.
        let r = surface_plane_reach(
            &mut fpu,
            &Tuning::RETAIL,
            &Tri,
            Bsp(0),
            7,
            &[0, 0, b(1.0), b(3.0)],
        );
        assert_eq!(f32::from_bits(r), 0.0, "the vertex at z = 3 is on it");
    }
}
