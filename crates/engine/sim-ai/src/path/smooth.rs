//! The route's smoothing (lane 3): `2c2060`, `2c2a70` and `2c3030`
//! (docs/engine/sim-ai/ai-port-plan.md, "Lane 3"; the region is described in [`super::search`]).
//!
//! `2c2060` is the last call of an actor's path request `270930`: it turns the route `2c41b0`
//! ([`super::route::plan`]) made into at most four waypoints. The route is a list of 28-byte
//! segments; one that is not marked -1 is an ordinary waypoint and is passed on, a run of segments
//! marked -1 is a stretch of discs the search went around. For a run the smoothing sweeps from where
//! the last waypoint ended to the run's far end and back (`26ccb0`), and the first sweep that is not
//! blocked names how far the actor can walk straight, so that segment becomes the next waypoint. When
//! the sweep that failed was stopped by a link of the pathfinding graph, the corner of the link is
//! found (`2c3030`) on each side, which side is shorter is decided (`2c2a70`), and the route is
//! pulled round that corner by a tangent point (`2c2740`, `2c2910`) when two traces over the new
//! legs (`26c4e0`) are clear.
//!
//! ```text
//! 2c2060  per segment:  ordinary ──────────────────────────────> a waypoint
//!                       run of -1: sweep far end..near end (26ccb0)
//!                                  clear ─────────────────────> the segment before the first block
//!                                  blocked by a link: 2c3030 x2 (corners), 2c2a70 (which first)
//!                                                     2c2740 x2 + 2c2910 (the apex), 26c4e0 x2
//!                                                     clear ──> the apex, blocked ──> the other side
//! ```
//!
//! | Guest | Here |
//! |---|---|
//! | `2c2060` | [`smooth`] |
//! | `2c2a70` | [`prefers_first`] |
//! | `2c3030` | [`find_corner`] |
//!
//! The calls that leave the island are the [`Gate`] and [`SmoothCut`] traits: `1fa6b0` (a sector's
//! gate), `322bd8` (the CRT's `acos`), `2104b0` (a point into a sector's frame), `26ccb0` (the sweep,
//! here with its found flag, [`SmoothCut::sweep_blocked`]) and `26c4e0` (the trace between two points,
//! [`SmoothCut::trace_to`]). `2b400` (a 2D normalise) is [`normalise2`]. The numbers retail fixes (four
//! waypoints out, 20 units of reach, 50 links around a vertex) are [`SmoothLimits`] values
//! (docs/engine/sim-rewrite.md, section 1 "Headroom").
//!
//! x87 sequences run at 53 bits and store to `f32` as [`super::search`] does; the SSE sequences are
//! `f32` operations in retail's operand order.

use super::block::{Sweep, SweepOut};
use super::net::{Gate, Net};
use super::route::Waypoint;
use super::search::{is_close, stored_length, tangent_apex, tangent_point};

/// `[0x45dbc0]`: `1.0`.
const FULL: f32 = 1.0;
/// `[0x45e358]`: the double `0.05`, added to the clearance to make the radius of the corners' circles.
const RADIUS_PAD: f64 = 0.05;
/// `[0x440be0]`: the double `0.001`, under which a cross product counts as zero.
const SMALL: f64 = 0.001;
/// `[0x43f17c]`: `2 pi`.
const TAU_BITS: u32 = 0x40c9_0fdb;

/// What retail fixes in the three functions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothLimits {
    /// How many waypoints the caller's buffer holds (`cmp bx, 4`).
    pub waypoints: usize,
    /// The squared distance from the request's start past which no more waypoints are made
    /// (`[0x45e17c]`, `400.0`).
    pub reach_squared: f32,
    /// How many links the corner search walks around a vertex (`cmp ax, 0x32`).
    pub ring: u32,
}

impl SmoothLimits {
    pub const RETAIL: Self = Self {
        waypoints: 4,
        reach_squared: 400.0,
        ring: 50,
    };

    /// The smoothing's counts of the store's limits: `path_waypoints`, and `path_reach` squared (20
    /// gives retail's `400.0` exactly). The ring stays retail's 50.
    pub fn of(l: &crate::Limits) -> Self {
        let reach = l.path_reach as f32;
        Self { waypoints: l.path_waypoints, reach_squared: reach * reach, ring: Self::RETAIL.ring }
    }
}

/// The structure BSP's pathfinding element: its address (what the sweeps and traces are handed,
/// `[[0x4e0348]+0xc8]`) and its data. The request's own `+0x8c` is taken to name the same element.
#[derive(Clone, Copy, Debug)]
pub struct World<'a> {
    pub handle: u32,
    pub net: Net<'a>,
}

/// The fields of the actor's path request (the first argument of `2c2060`) it reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothRequest {
    /// `+0`: the clearance.
    pub clearance: f32,
    /// `+0x14`: where the route starts.
    pub start: [f32; 3],
    /// `+0x20`: the start's sector, -1 for none.
    pub start_sector: i16,
    /// The address `request + 0x70` (the path state's refused edges: a mask word, a count word and
    /// 8-byte entries; `2c2060`: `add edx, 0x70`): handed to every sweep and trace as their last
    /// word, where `270600` reads the set it names (0 in the route search).
    pub filter: u32,
}

/// The outputs of `2c2060`: the count and the buffer (stack 4 and 5) and the byte (stack 6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Smoothed {
    pub waypoints: Vec<Waypoint>,
    /// Stack 6: read by nobody, cleared unless the last segment of the route was reached (a one-segment
    /// route leaves it as it was).
    pub reached: bool,
}

/// The arguments of `26c4e0`, the trace from a point to a point, in the order of its pushes.
#[derive(Clone, Copy, Debug)]
pub struct TraceTo {
    /// Stack 1.
    pub world: u32,
    /// Stack 2: the sector the trace starts in.
    pub sector: u32,
    /// Stack 3: -1, or the tag of the end.
    pub to: u32,
    /// Stack 4: the request's `+0x70`.
    pub filter: u32,
    /// `eax`: the start (a vector with a zero third float).
    pub from: [f32; 2],
    /// `ecx`: the end.
    pub target: [f32; 2],
}

/// What `26c4e0` leaves in the record `esi` names, and in `al`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceHit {
    /// `+0`: the trace was stopped (the first trace of a corner tests this byte).
    pub hit: bool,
    /// `al`: the trace was stopped (the second trace tests this; `26c590` can answer true without
    /// writing the record's `+0`).
    pub stopped: bool,
    /// `+0x10`: the sector the trace ended in.
    pub sector: u32,
}

/// The calls the smoothing makes outside the island.
#[allow(async_fn_in_trait)]
pub trait SmoothCut: Gate {
    /// `322bd8`: the CRT's `acos` of an `f32`, stored as an `f32` by the caller.
    fn acos(&mut self, x: f32) -> f32;
    /// `2104b0` (`eax` a sector, `edi` a vector out, stack: a point): the point moved into the
    /// sector's frame, or none ([`super::route::RouteCut::project`]).
    async fn project(&mut self, sector: i16, from: [f32; 3]) -> Option<[f32; 3]>;
    /// `26ccb0` as `2c2060` calls it: [`super::block::Cut::sweep`]'s sweep with the word `filter` as
    /// its 13th stack word, and `al`, which is set when the ray was stopped (a ray with no start sector
    /// answers true).
    async fn sweep_blocked(&mut self, call: &Sweep<'_>, filter: u32) -> (bool, SweepOut);
    /// `26c4e0`.
    async fn trace_to(&mut self, call: &TraceTo) -> TraceHit;
}

/// `2b400` (`eax` a 2D vector, normalised in place): the vector over its length, left as it is when
/// the length is under `1e-4`. The root is the x87's, the division the SSE's.
pub fn normalise2(v: [f32; 2]) -> [f32; 2] {
    let (x, y) = (f64::from(v[0]), f64::from(v[1]));
    let root = (y * y + x * x).sqrt();
    if is_close(root) {
        return v;
    }
    let inverse = FULL / (root as f32);
    [v[0] * inverse, inverse * v[1]]
}

/// `f32` of `fld a; fsub b; fstp dword`.
fn stored_difference(a: f32, b: f32) -> f32 {
    (f64::from(a) - f64::from(b)) as f32
}

/// `-1`, or `1` and the value, or the value: the clamp `2c2a70` makes before every `acos`.
fn clamp_unit(v: f32) -> f32 {
    if -1.0f32 > v {
        -1.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// The signed angle `2c2a70` makes from a dot and a cross product: the `acos` of the clamped dot,
/// negated when the cross is below zero.
fn signed_angle<C: SmoothCut>(cx: &mut C, dot: f32, cross: f32) -> f32 {
    let angle = cx.acos(clamp_unit(dot));
    if 0.0f32 > cross {
        0.0f32 - angle
    } else {
        angle
    }
}

/// `2c2a70` (`eax` the point `a`, `esi` the point `b`, `ebx` the point `c`, `edi` the point `d`, stack:
/// the point `e`; the answer in `al`): whether the way round the corner `c` is the one to try first
/// rather than round the corner `d`. `a` to `b` is the leg the corners are seen from, and `e` is where
/// the actor is.
///
/// A leg shorter than `1e-4` answers true. Otherwise the two corners' directions from `a` are crossed
/// with the leg's; when they lie on the same side (their product, each under `0.001` taken as zero, is
/// not negative) the four turning angles `e` and `b` make at `c` and `d` are summed, the pair at `d`
/// shifted by a turn, and the answer is whether the sum at `d` negated is above the sum at `c`.
/// When they lie on opposite sides the answer is whether `|d - b| + |d - e|` is above
/// `|c - b| + |c - e|`.
pub fn prefers_first<C: SmoothCut>(
    cx: &mut C,
    a: [f32; 2],
    b: [f32; 2],
    c: [f32; 2],
    d: [f32; 2],
    e: [f32; 2],
) -> bool {
    // The leg, both differences stored.
    let leg = [stored_difference(b[0], a[0]), stored_difference(b[1], a[1])];
    let root =
        (f64::from(leg[0]) * f64::from(leg[0]) + f64::from(leg[1]) * f64::from(leg[1])).sqrt();
    let length = root as f32;
    if is_close(root) || length <= 0.0 {
        return true;
    }
    let inverse = FULL / length;
    let u = [inverse * leg[0], leg[1] * inverse];
    let negative_uy = 0.0f32 - u[1];

    // The unit directions from the corners to `a`.
    let unit = |p: [f32; 2]| {
        let (dx, dy, length, close) = stored_length(a, p);
        if close {
            [dx, dy]
        } else {
            let inverse = FULL / length;
            [inverse * dx, dy * inverse]
        }
    };
    let e1 = unit(c);
    let e2 = unit(d);

    let cross1 = e1[1] * u[0] + e1[0] * negative_uy;
    let cross2 =
        (f64::from(e2[1]) * f64::from(u[0]) + f64::from(e2[0]) * f64::from(negative_uy)) as f32;
    let cross1 = if SMALL > f64::from(cross1).abs() {
        0.0
    } else {
        cross1
    };
    let cross2 = if SMALL > f64::from(cross2).abs() {
        0.0
    } else {
        cross2
    };
    let product = cross1 * cross2;

    if !(product >= 0.0) {
        // Opposite sides: the shorter way round, on the x87 at 53 bits.
        let wide = |p: [f32; 2], q: [f32; 2]| {
            (
                f64::from(p[0]) - f64::from(q[0]),
                f64::from(p[1]) - f64::from(q[1]),
            )
        };
        let (ax, ay) = wide(c, e);
        let (bx, by) = wide(c, b);
        let first = (bx * bx + by * by).sqrt() + (ax * ax + ay * ay).sqrt();
        let de = [stored_difference(d[0], e[0]), stored_difference(d[1], e[1])];
        let db = [stored_difference(d[0], b[0]), stored_difference(d[1], b[1])];
        let root_b =
            (f64::from(db[1]) * f64::from(db[1]) + f64::from(db[0]) * f64::from(db[0])).sqrt();
        let root_e =
            (f64::from(de[1]) * f64::from(de[1]) + f64::from(de[0]) * f64::from(de[0])).sqrt();
        return root_b + root_e > first;
    }

    // The same side: the angles at `c` (`w1` from `e`, `w3` from `b`) and at `d` (`w2`, `w4`).
    let w1 = normalise2([e[0] - c[0], e[1] - c[1]]);
    let w2 = normalise2([e[0] - d[0], e[1] - d[1]]);
    let w3 = normalise2([b[0] - c[0], b[1] - c[1]]);
    let w4 = normalise2([b[0] - d[0], b[1] - d[1]]);
    let theta1 = signed_angle(
        cx,
        w1[1] * e1[1] + w1[0] * e1[0],
        e1[1] * w1[0] - w1[1] * e1[0],
    );
    let theta3 = signed_angle(
        cx,
        w3[1] * e1[1] + w3[0] * e1[0],
        w3[1] * e1[0] - e1[1] * w3[0],
    );
    let theta2 = signed_angle(
        cx,
        w2[1] * e2[1] + w2[0] * e2[0],
        e2[1] * w2[0] - w2[1] * e2[0],
    );
    let theta4 = signed_angle(
        cx,
        w4[1] * e2[1] + w4[0] * e2[0],
        w4[1] * e2[0] - e2[1] * w4[0],
    );
    let tau = f32::from_bits(TAU_BITS);
    let theta4 = if theta4 > 0.0 { theta4 - tau } else { theta4 };
    let theta3 = if 0.0f32 > theta3 {
        theta3 + tau
    } else {
        theta3
    };
    let at_c = theta1 + theta3;
    let at_d = theta2 + theta4;
    0.0f32 - at_d > at_c
}

/// `2c3030` (stack: the pathfinding element, a pointer to the point `point`, the margin, the link
/// `link`, the byte `want`, a pointer to the two floats out; the answer in `al`): from the link, the
/// vertex of the sector mesh the route has to turn round, as its `x` and `y`, or none.
///
/// The link's two ends are taken in the order the usable side (the left sector when it is passable,
/// else the right) sees them, and the perpendicular to the edge is pushed `margin` towards the point
/// and away from it. Whether the point lies beyond the edge's end, and which side `want` asks for,
/// choose one of the link's two vertices; the first one chosen becomes the search's second candidate
/// (`v14`), the one chosen after that the answer. A vertex the walk reached by a hint (a jump that
/// leads to a passable sector) or by turning round the ring of links at a vertex (at most `ring` links,
/// stopping when it is back at the link it began on) becomes the new `v10` and the search starts over
/// from the link the walk ended on. The first call has no `v10`; a link whose hint leads to a passable
/// sector answers the current `v10`.
pub async fn find_corner<G: Gate>(
    gate: &mut G,
    net: &Net<'_>,
    point: [f32; 2],
    margin: f32,
    link: u32,
    want: bool,
    ring: u32,
) -> Option<[f32; 2]> {
    let mut cur = link;
    // `[esp+0x10]` and `[esp+0x14]`: the vertex the walk is at and the first vertex it chose.
    let mut v10: i32 = -1;
    let mut v14: i32 = -1;
    'restart: loop {
        let l = net.links[cur as usize];
        let left_ok = net.passable(gate, l.left).await;
        let side_sector = if left_ok { l.left } else { l.right };
        if !net.passable(gate, side_sector).await {
            return None;
        }

        // A hint on this link whose other side is passable ends the search at the vertex it is at.
        if v10 != -1 && l.hint != 0xffff && !net.hints.is_empty() {
            let h = net.hints[l.hint as usize];
            let partner = net.links[h.link as usize];
            let other = if partner.right != side_sector {
                partner.right
            } else {
                partner.left
            };
            if net.passable(gate, other).await {
                return Some(net.point(v10 as u32));
            }
        }

        // The edge from `a` to `b`, `a` the end the usable side leaves from.
        let (a, b) = if left_ok { (l.v2, l.v1) } else { (l.v1, l.v2) };
        let va = net.vertices[a as usize];
        let vb = net.vertices[b as usize];
        let dx = vb[0] - va[0];
        let dy = vb[1] - va[1];
        let negative_dx = 0.0f32 - dx;
        let root = (f64::from(negative_dx) * f64::from(negative_dx)
            + f64::from(dy) * f64::from(dy))
        .sqrt();
        let length = root as f32;
        let (nx, ny) = if is_close(root) {
            (negative_dx, dy)
        } else {
            let inverse = FULL / length;
            (inverse * negative_dx, inverse * dy)
        };
        let negative_margin = 0.0f32 - margin;
        let ahead = [ny * margin + point[0], nx * margin + point[1]];
        let behind = [
            negative_margin * ny + point[0],
            negative_margin * nx + point[1],
        ];
        let a1 = [va[0] - ahead[0], va[1] - ahead[1]];
        let a2 = [va[0] - behind[0], va[1] - behind[1]];
        let beyond = 0.0f32 > a1[1] * dy + a1[0] * dx;
        let mut blocked = false;
        if beyond == want && 0.0f32 > a1[0] * dy - a1[1] * dx {
            blocked = true;
        }
        if 0.0f32 > a2[0] * dy - a2[1] * dx {
            blocked = true;
        }
        if v14 == -1 {
            blocked = true;
        }
        let c = if (blocked != left_ok) == want {
            l.v2
        } else {
            l.v1
        };
        let c32 = i32::from(c);
        if c32 == v10 {
            return Some(net.point(u32::from(c)));
        }
        if c32 == v14 {
            return None;
        }
        if v14 == -1 {
            if l.flags & 0x40 != 0 {
                return Some(net.point(u32::from(c)));
            }
            v14 = c32;
        }

        // The sector's hints: one of kind 0 that applies to this link and leads to a passable sector
        // moves the walk to its partner link.
        let sector = net.sectors[side_sector as usize];
        if sector.flags & 8 == 0 && sector.hint != -1 {
            let mut at = sector.hint;
            while !net.hints.is_empty() {
                let h = net.hints[at as usize];
                if h.kind == 0 && h.ends[usize::from(!want)] == cur {
                    let target = net.links[h.partner as usize];
                    if net.passable(gate, target.left).await || net.passable(gate, target.right).await {
                        let from = net.links[h.link as usize];
                        cur = h.partner;
                        v10 = i32::from(if want { from.v1 } else { from.v2 });
                        v14 = -1;
                        continue 'restart;
                    }
                }
                if h.next == -1 {
                    break;
                }
                at = h.next;
            }
        }

        // Turn round the vertex `c` through the ring of links until the sector on the far side is
        // passable exactly when `want` asks.
        let origin = cur;
        let mut ring_link = l;
        let mut steps = 0u32;
        loop {
            let side = usize::from(c != ring_link.v2);
            let across = if side == 0 {
                ring_link.left
            } else {
                ring_link.right
            };
            if net.passable(gate, across).await == want {
                v10 = c32;
                continue 'restart;
            }
            let next = if side == 0 {
                ring_link.forward
            } else {
                ring_link.reverse
            };
            if next == 0xffff {
                return None;
            }
            cur = u32::from(next);
            ring_link = net.links[cur as usize];
            if cur == origin {
                return None;
            }
            steps += 1;
            if steps > ring {
                return None;
            }
        }
    }
}

/// What one pass of `2c2060`'s loop leaves.
enum Step {
    /// The last segment of the route is the end (`26ba`).
    Last,
    /// A waypoint at a point, with its tag and sector; the loop goes on from segment `next`.
    Emit {
        at: [f32; 2],
        tag: u32,
        sector: i16,
        next: i32,
    },
}

/// `213a`: the waypoint after a run's sweeps are over, `ax` the segment the last blocked sweep ended
/// at: that segment when it is the run's first (or the route's), else the one before it, which the
/// next sweep found clear.
fn after_sweeps(segments: &[Waypoint], i0: i32, ax: i32) -> Step {
    if ax == 0 || ax == i0 {
        let s = &segments[ax as usize];
        Step::Emit {
            at: [s.point[0], s.point[1]],
            tag: s.tag,
            sector: s.sector,
            next: i0 + 1,
        }
    } else {
        let s = &segments[(ax - 1) as usize];
        Step::Emit {
            at: [s.point[0], s.point[1]],
            tag: s.tag,
            sector: s.sector,
            next: ax,
        }
    }
}

/// The part of one pass that handles a run of segments marked -1 from `i0` (`217d` to `24ef`).
/// `at` and `tag` are where the last waypoint ended.
async fn run_step<C: SmoothCut>(
    cx: &mut C,
    world: &World<'_>,
    req: &SmoothRequest,
    segments: &[Waypoint],
    limits: &SmoothLimits,
    radius: f32,
    at: [f32; 2],
    tag: u32,
    i0: i32,
) -> Step {
    let n = segments.len() as i32;
    // `[esp+0xe]`: a segment follows the run, or a sweep was blocked; `[esp+0x18]`: the segment the
    // last blocked sweep ended at (the one after the run before any); `ebx`: that sweep's word.
    let mut have = false;
    let mut hit_k: i32 = -1;
    let mut link_word: u32 = 0xffff;
    let mut j = i0;
    if i0 < n {
        loop {
            if segments[j as usize].flags != -1 {
                hit_k = j;
                have = true;
                break;
            }
            j += 1;
            if j >= n {
                break;
            }
        }
    }

    // From the run's far end to its near end: the first sweep that is not blocked stops the walk.
    let mut k = j - 1;
    while k >= i0 {
        let seg = &segments[k as usize];
        let (dx, dy, length, close) = stored_length([seg.point[0], seg.point[1]], at);
        if close || !(length > 0.0) {
            break;
        }
        let inverse = FULL / length;
        let dir = [inverse * dx, dy * inverse];
        let (blocked, out) = cx.sweep_blocked(
            &Sweep {
                world: world.handle,
                discs: &[],
                from: -1,
                origin: at,
                aux: tag,
                to: seg.tag,
                dir,
                margin: req.clearance,
                reach: length,
                flag_a: false,
                flag_b: k == n - 1,
                strict: 0,
            },
            req.filter,
        )
        .await;
        if !blocked {
            break;
        }
        link_word = out.word8;
        hit_k = k;
        have = true;
        k -= 1;
    }

    if !have {
        return Step::Last;
    }
    if link_word == 0xffff {
        return after_sweeps(segments, i0, hit_k);
    }
    let hit = &segments[hit_k as usize];
    if hit.flags != -1 {
        return after_sweeps(segments, i0, hit_k);
    }

    // A link stopped the ray: the corners on both sides of it.
    let net = &world.net;
    let first = find_corner(cx, net, at, req.clearance, link_word, true, limits.ring).await;
    let second = find_corner(cx, net, at, req.clearance, link_word, false, limits.ring).await;
    let (Some(first), Some(second)) = (first, second) else {
        return after_sweeps(segments, i0, hit_k);
    };
    let before = if hit_k > 0 {
        let s = &segments[(hit_k - 1) as usize];
        [s.point[0], s.point[1]]
    } else {
        [req.start[0], req.start[1]]
    };
    let end = [hit.point[0], hit.point[1]];
    let mut side = prefers_first(cx, before, end, first, second, at);
    for _ in 0..2 {
        let corner = if side { first } else { second };
        let near = tangent_point(at, corner, radius, u8::from(side));
        let far = tangent_point(end, corner, radius, u8::from(!side));
        let apex = tangent_apex(corner, near, far, at, radius);
        let to_apex = cx.trace_to(&TraceTo {
            world: world.handle,
            sector: tag,
            to: u32::MAX,
            filter: req.filter,
            from: at,
            target: apex,
        })
        .await;
        if !to_apex.hit {
            let onward = cx.trace_to(&TraceTo {
                world: world.handle,
                sector: to_apex.sector,
                to: hit.tag,
                filter: req.filter,
                from: apex,
                target: end,
            })
            .await;
            if !onward.stopped {
                return Step::Emit {
                    at: apex,
                    tag: to_apex.sector,
                    sector: hit.sector,
                    next: hit_k,
                };
            }
        }
        side = !side;
    }
    after_sweeps(segments, i0, hit_k)
}

/// The squared distance from the request's start to a new waypoint: both points moved into their
/// sector's frame by `2104b0` when the sectors differ.
async fn distance_squared<C: SmoothCut>(cx: &mut C, req: &SmoothRequest, waypoint: &Waypoint) -> f32 {
    let (end, start) = if req.start_sector == waypoint.sector {
        (waypoint.point, req.start)
    } else {
        let start = if req.start_sector == -1 {
            req.start
        } else {
            cx.project(req.start_sector, req.start).await.unwrap_or(req.start)
        };
        let end = if waypoint.sector == -1 {
            waypoint.point
        } else {
            cx.project(waypoint.sector, waypoint.point)
                .await
                .unwrap_or(waypoint.point)
        };
        (end, start)
    };
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let dz = end[2] - start[2];
    (dz * dz + dy * dy) + dx * dx
}

/// `2c2060` (stack: the request, the segment count, the segments, a pointer to the count out, the
/// waypoints out, a pointer to the byte `reached`): the route's smoothed waypoints.
///
/// Without a pathfinding element (`world` is none: `[[0x4e0348]+0xc4]` is not above zero, or its
/// pointer is null) the answer is no waypoints and `reached` cleared; a route of at most one segment is
/// that segment. Otherwise it walks the segments from the first, the point where the last waypoint
/// ended starting at the request's start and the tag at the first segment's:
///
/// - an ordinary segment (flags not -1) is a waypoint of its own;
/// - a run of segments marked -1 is swept (see the module) and gives a waypoint at the segment before
///   the first blocked one, at the run's first segment when all are blocked, or round a corner; a run
///   no sweep blocks, at the end of the route, gives the route's last segment and sets `reached`.
///
/// The walk ends when `limits.waypoints` have been made, when a waypoint is further than
/// `limits.reach_squared` from the start, or when the segments are done; `reached` is cleared unless it
/// ended on the last segment. A waypoint carries the flags and extra word of the ordinary segment it
/// came from (-1 for a run's), the kind and the `z` of the segment the pass began on, and the sector of
/// the segment it stands on.
pub async fn smooth<C: SmoothCut>(
    cx: &mut C,
    world: Option<&World<'_>>,
    req: &SmoothRequest,
    segments: &[Waypoint],
    limits: &SmoothLimits,
    out: &mut Smoothed,
) {
    out.waypoints.clear();
    let Some(world) = world else {
        out.reached = false;
        return;
    };
    // Retail reads the first segment whatever the count: a route of none is a fault.
    if segments.len() <= 1 {
        out.waypoints.push(segments[0]);
        return;
    }
    // `fld clearance; fadd [0.05]; fstp dword`.
    let radius = (f64::from(req.clearance) + RADIUS_PAD) as f32;
    let n = segments.len() as i32;
    let mut at = [req.start[0], req.start[1]];
    let mut tag = segments[0].tag;
    let mut i0: i32 = 0;
    let mut last = false;
    loop {
        let cur = &segments[i0 as usize];
        let ordinary = cur.flags != -1;
        let step = if ordinary {
            Step::Emit {
                at: [cur.point[0], cur.point[1]],
                tag: cur.tag,
                sector: cur.sector,
                next: i0 + 1,
            }
        } else {
            run_step(cx, world, req, segments, limits, radius, at, tag, i0).await
        };
        match step {
            Step::Last => {
                out.waypoints.push(segments[(n - 1) as usize]);
                last = true;
                break;
            }
            Step::Emit {
                at: point,
                tag: t,
                sector,
                next,
            } => {
                let waypoint = Waypoint {
                    flags: if ordinary { cur.flags } else { -1 },
                    kind: cur.kind,
                    tag: t,
                    extra: if ordinary { cur.extra } else { -1 },
                    point: [point[0], point[1], cur.point[2]],
                    sector,
                };
                out.waypoints.push(waypoint);
                at = point;
                tag = t;
                if out.waypoints.len() >= limits.waypoints {
                    break;
                }
                if distance_squared(cx, req, &waypoint).await > limits.reach_squared {
                    break;
                }
                if next >= n {
                    break;
                }
                i0 = next;
            }
        }
    }
    if !last {
        out.reached = false;
    }
}

#[cfg(test)]
mod tests {
    use super::super::net::{NetLink, NetSector};
    use super::*;

    fn smooth<C: SmoothCut>(
        cx: &mut C,
        world: Option<&World<'_>>,
        req: &SmoothRequest,
        segments: &[Waypoint],
        limits: &SmoothLimits,
        out: &mut Smoothed,
    ) {
        crate::path::block_on(super::smooth(cx, world, req, segments, limits, out))
    }

    fn find_corner<G: Gate>(
        gate: &mut G,
        net: &Net<'_>,
        point: [f32; 2],
        margin: f32,
        link: u32,
        want: bool,
        ring: u32,
    ) -> Option<[f32; 2]> {
        crate::path::block_on(super::find_corner(gate, net, point, margin, link, want, ring))
    }

    /// A cut with a list of shut sectors and of sweep targets that are blocked.
    #[derive(Default)]
    struct Stub {
        closed: Vec<u16>,
        blocked_to: Vec<u32>,
        sweeps: Vec<u32>,
    }

    impl Gate for Stub {
        async fn sector_closed(&mut self, sector: u16) -> bool {
            self.closed.contains(&sector)
        }
    }

    impl SmoothCut for Stub {
        fn acos(&mut self, x: f32) -> f32 {
            f64::from(x).acos() as f32
        }
        async fn project(&mut self, _sector: i16, _from: [f32; 3]) -> Option<[f32; 3]> {
            None
        }
        async fn sweep_blocked(&mut self, call: &Sweep<'_>, _filter: u32) -> (bool, SweepOut) {
            self.sweeps.push(call.to);
            (
                self.blocked_to.contains(&call.to),
                SweepOut::miss(call.reach),
            )
        }
        async fn trace_to(&mut self, _call: &TraceTo) -> TraceHit {
            TraceHit {
                hit: false,
                stopped: false,
                sector: 0,
            }
        }
    }

    fn empty_net() -> Net<'static> {
        Net {
            sectors: &[],
            links: &[],
            vertices: &[],
            hints: &[],
        }
    }

    fn segment(flags: i16, tag: u32, x: f32, z: f32) -> Waypoint {
        Waypoint {
            flags,
            kind: 1,
            tag,
            extra: 9,
            point: [x, 0.0, z],
            sector: 0,
        }
    }

    fn request() -> SmoothRequest {
        SmoothRequest {
            clearance: 0.5,
            start: [0.0; 3],
            start_sector: 0,
            filter: 0,
        }
    }

    #[test]
    fn the_store_limits_give_the_smoothing_retails_counts() {
        assert_eq!(SmoothLimits::of(&crate::Limits::RETAIL), SmoothLimits::RETAIL);
        assert_eq!(SmoothLimits::of(&crate::Limits::GAME), SmoothLimits::RETAIL);
        assert_eq!(SmoothLimits::of(&crate::Limits { path_reach: 30, ..crate::Limits::RETAIL }).reach_squared, 900.0);
    }

    #[test]
    fn no_pathfinding_gives_no_waypoints_and_clears_the_byte() {
        let mut out = Smoothed {
            waypoints: vec![Waypoint::default()],
            reached: true,
        };
        smooth(
            &mut Stub::default(),
            None,
            &request(),
            &[segment(-1, 1, 1.0, 0.0); 3],
            &SmoothLimits::RETAIL,
            &mut out,
        );
        assert!(out.waypoints.is_empty());
        assert!(!out.reached);
    }

    #[test]
    fn one_segment_is_passed_on_and_the_byte_left() {
        let world = World {
            handle: 7,
            net: empty_net(),
        };
        let mut out = Smoothed {
            waypoints: Vec::new(),
            reached: true,
        };
        let one = [segment(-1, 4, 1.0, 2.0)];
        smooth(
            &mut Stub::default(),
            Some(&world),
            &request(),
            &one,
            &SmoothLimits::RETAIL,
            &mut out,
        );
        assert_eq!(out.waypoints, vec![one[0]]);
        assert!(out.reached);
    }

    #[test]
    fn a_run_nothing_blocks_ends_on_the_last_segment() {
        let world = World {
            handle: 7,
            net: empty_net(),
        };
        let segs = [
            segment(-1, 10, 1.0, 0.0),
            segment(-1, 11, 2.0, 0.0),
            segment(-1, 12, 3.0, 0.0),
        ];
        let mut out = Smoothed {
            waypoints: Vec::new(),
            reached: true,
        };
        let mut cx = Stub::default();
        smooth(
            &mut cx,
            Some(&world),
            &request(),
            &segs,
            &SmoothLimits::RETAIL,
            &mut out,
        );
        assert_eq!(out.waypoints, vec![segs[2]]);
        assert!(out.reached);
        // One sweep, to the far end, which is the route's last segment.
        assert_eq!(cx.sweeps, vec![12]);
    }

    #[test]
    fn a_blocked_far_end_gives_the_segment_before_it() {
        let world = World {
            handle: 7,
            net: empty_net(),
        };
        let segs = [
            segment(-1, 10, 1.0, 5.0),
            segment(-1, 11, 2.0, 6.0),
            segment(-1, 12, 3.0, 7.0),
        ];
        let mut out = Smoothed {
            waypoints: Vec::new(),
            reached: true,
        };
        let mut cx = Stub {
            blocked_to: vec![12],
            ..Stub::default()
        };
        smooth(
            &mut cx,
            Some(&world),
            &request(),
            &segs,
            &SmoothLimits::RETAIL,
            &mut out,
        );
        // The first pass (on segment 0, so z 5) finds 12 blocked and 11 clear; the second starts at
        // 11 and finds 12 blocked all the way down, so it ends at its own first segment (z 7).
        let first = Waypoint {
            flags: -1,
            kind: 1,
            tag: 11,
            extra: -1,
            point: [2.0, 0.0, 5.0],
            sector: 0,
        };
        let second = Waypoint {
            flags: -1,
            kind: 1,
            tag: 12,
            extra: -1,
            point: [3.0, 0.0, 7.0],
            sector: 0,
        };
        assert_eq!(out.waypoints, vec![first, second]);
        assert!(!out.reached);
    }

    #[test]
    fn an_ordinary_segment_keeps_its_flags_and_extra() {
        let world = World {
            handle: 7,
            net: empty_net(),
        };
        let segs = [segment(3, 10, 1.0, 0.0), segment(4, 11, 2.0, 0.0)];
        let mut out = Smoothed {
            waypoints: Vec::new(),
            reached: true,
        };
        smooth(
            &mut Stub::default(),
            Some(&world),
            &request(),
            &segs,
            &SmoothLimits::RETAIL,
            &mut out,
        );
        assert_eq!(out.waypoints, vec![segs[0], segs[1]]);
        assert!(!out.reached);
    }

    #[test]
    fn the_waypoint_limit_ends_the_walk() {
        let world = World {
            handle: 7,
            net: empty_net(),
        };
        let segs = [
            segment(3, 10, 1.0, 0.0),
            segment(4, 11, 2.0, 0.0),
            segment(5, 12, 3.0, 0.0),
        ];
        let mut out = Smoothed::default();
        let limits = SmoothLimits {
            waypoints: 2,
            ..SmoothLimits::RETAIL
        };
        smooth(
            &mut Stub::default(),
            Some(&world),
            &request(),
            &segs,
            &limits,
            &mut out,
        );
        assert_eq!(out.waypoints.len(), 2);
    }

    #[test]
    fn a_far_waypoint_ends_the_walk() {
        let world = World {
            handle: 7,
            net: empty_net(),
        };
        let segs = [segment(3, 10, 30.0, 0.0), segment(4, 11, 31.0, 0.0)];
        let mut out = Smoothed::default();
        smooth(
            &mut Stub::default(),
            Some(&world),
            &request(),
            &segs,
            &SmoothLimits::RETAIL,
            &mut out,
        );
        assert_eq!(out.waypoints, vec![segs[0]]);
    }

    /// A two-sector mesh: one link from vertex 0 to vertex 1 with the sector 0 to its left and
    /// the sector 1 to its right.
    fn mesh(
        link_flags: u16,
        sector_flags: [u16; 2],
    ) -> (Vec<NetSector>, Vec<NetLink>, Vec<[f32; 3]>) {
        let sectors = sector_flags
            .iter()
            .map(|&flags| NetSector {
                flags,
                hint: -1,
                first_link: 0,
            })
            .collect();
        let links = vec![NetLink {
            v1: 0,
            v2: 1,
            flags: link_flags,
            left: 0,
            right: 1,
            ..NetLink::default()
        }];
        (sectors, links, vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]])
    }

    #[test]
    fn a_link_with_no_passable_side_has_no_corner() {
        let (sectors, links, vertices) = mesh(0, [0, 0]);
        let net = Net {
            sectors: &sectors,
            links: &links,
            vertices: &vertices,
            hints: &[],
        };
        assert_eq!(
            find_corner(&mut Stub::default(), &net, [2.0, -3.0], 1.0, 0, true, 50),
            None
        );
    }

    #[test]
    fn a_shut_gate_has_no_corner() {
        let (sectors, links, vertices) = mesh(0, [3, 3]);
        let net = Net {
            sectors: &sectors,
            links: &links,
            vertices: &vertices,
            hints: &[],
        };
        let mut cx = Stub {
            closed: vec![0, 1],
            ..Stub::default()
        };
        assert_eq!(
            find_corner(&mut cx, &net, [2.0, -3.0], 1.0, 0, true, 50),
            None
        );
    }

    #[test]
    fn a_link_that_ends_the_search_gives_its_first_vertex() {
        // The edge runs from (4, 0) to (0, 0); `want` picks the vertex 0, and flag bit 6 ends the search.
        let (sectors, links, vertices) = mesh(0x40, [1, 1]);
        let net = Net {
            sectors: &sectors,
            links: &links,
            vertices: &vertices,
            hints: &[],
        };
        assert_eq!(
            find_corner(&mut Stub::default(), &net, [2.0, -3.0], 1.0, 0, true, 50),
            Some([0.0, 0.0])
        );
    }

    #[test]
    fn the_ring_walk_restarts_until_the_vertex_repeats() {
        // Sector flags bit 3 keeps the hints out of it: the walk turns round vertices 0 then 1 and
        // answers vertex 1 when it chooses it a second time.
        let (sectors, links, vertices) = mesh(0, [9, 9]);
        let net = Net {
            sectors: &sectors,
            links: &links,
            vertices: &vertices,
            hints: &[],
        };
        assert_eq!(
            find_corner(&mut Stub::default(), &net, [2.0, -3.0], 1.0, 0, true, 50),
            Some([4.0, 0.0])
        );
    }

    #[test]
    fn a_leg_that_is_a_point_prefers_the_first_corner() {
        let mut cx = Stub::default();
        assert!(prefers_first(
            &mut cx,
            [1.0, 1.0],
            [1.0, 1.0],
            [0.0, 0.0],
            [2.0, 0.0],
            [1.0, 5.0]
        ));
    }

    #[test]
    fn corners_on_opposite_sides_prefer_the_shorter_way() {
        // The leg runs from (0, 0) to (0, 10); the corners are at (-3, 0) and (3, 0).
        let mut cx = Stub::default();
        let (a, b, c, d) = ([0.0, 0.0], [0.0, 10.0], [-3.0, 0.0], [3.0, 0.0]);
        // From the left, the first corner is shorter.
        assert!(prefers_first(&mut cx, a, b, c, d, [-3.0, 5.0]));
        // From the right, the second is.
        assert!(!prefers_first(&mut cx, a, b, c, d, [3.0, 5.0]));
    }

    #[test]
    fn corners_on_one_side_sum_their_turning_angles() {
        let mut cx = Stub::default();
        let (a, b, c, d) = ([0.0, 0.0], [0.0, 10.0], [-3.0, 0.0], [-5.0, 0.0]);
        assert!(prefers_first(&mut cx, a, b, c, d, [0.0, -5.0]));
    }

    #[test]
    fn normalise2_leaves_a_short_vector_alone() {
        assert_eq!(normalise2([0.00001, 0.0]), [0.00001, 0.0]);
        assert_eq!(normalise2([3.0, 4.0]), [0.6, 0.8]);
    }
}
