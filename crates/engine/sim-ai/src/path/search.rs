//! Path search (lane 3): `2c0bf0` to `2c4e10`.
//!
//! # The region under `270930`
//!
//! `270930` is an actor's path request (its only caller is `1f8a70`, an actor's movement update):
//! from the actor at `ebx` (its goal at `+0x58`, the state byte `+0x54`) it asks the search
//! `2c41b0` for a route over the structure BSP's pathfinding block (`[0x4e0348]+0xc4` is a count,
//! `+0xc8` a pointer), smooths the route around the discs of the obstacles it passes (`2c2060`,
//! at most four 28-byte way points of a point, a sector and a flag), and leaves the answer in the
//! caller's block: a found byte (`+0`), the first way point (`+4`, `+0x14`), a cost (`+0x18`), the
//! way points (`+0x30`, counts `+0x2c`/`+0x2d`) and a retry counter (`+0xa8`, wrapping above 32).
//! Read from the disassembly. The 21 functions are:
//!
//! | Part | Functions | Here |
//! |---|---|---|
//! | the request and its set-up | `270930`, `270d90`, `26f3f0`, `270400` | [`super::head::path_state_build_path`], [`super::head::build_raw_path`], [`super::head::user_hint_get_maneuver_point`], [`super::head::ai_hint_find_root_entry_point`] |
//! | the route's smoothing | `2c2060`, `2c2a70`, `2c3030` | [`super::smooth::smooth`], [`super::smooth::prefers_first`], [`super::smooth::find_corner`] |
//! | tangent geometry over discs | `2c0c40`, `2c1c00`, `2c1d90`, `2c2740`, `2c2910` | [`tangent_frame`], [`first_disc_within`], [`tangent_directions`], [`tangent_point`], [`tangent_apex`] |
//! | the search's open list | `2c3550`, `2c35c0`, `2c3cc0` | [`OpenList::sift_up`], [`OpenList::sift_down`], [`Nodes::close_chain`] |
//! | the search block | `2c3680`, `2c3900`, `2c39f0`, `2c3d40`, `2c4030` | [`super::block::Search`]: `add_node`, `start`, `expand`, `step`, `run` |
//! | the route search | `2c41b0` | [`super::route::plan`] |
//!
//! The evidence for the name: every global the region reads is a float constant of geometry
//! (`1.0`, `0.0`, `-1.0`, `1e-4`, `4.0`) or the pathfinding block, the discs are 20-byte records
//! of a centre and a radius, and the open list is a binary min-heap of node numbers ordered by a
//! float cost, 64 slots in retail's search block; the Rust value here is a `Vec`, so the 64 is
//! not carried over (docs/engine/sim-rewrite.md, section 1 "Headroom").
//!
//! Retail's x87 sequences run at 53-bit precision, so a product or sum of two `f32` values is the
//! correctly rounded `f64` one; stores to memory round to `f32`. The SSE sequences are `f32`
//! operations in retail's operand order.

// A comparison written `!(a > b)` is retail's `comiss; jbe`: a NaN takes the branch.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::entry::Port;
use crate::fp;

/// Guest address to Rust path, one row per ported function of this module that the guest calls
/// across the AI's cut. The region's internals (`270d90`, `26f3f0`, `270400` and the functions of
/// [`super::block`], [`super::route`] and [`super::smooth`]) are reached only from `270930`: a hook per
/// function would import the whole AI per call, so the region has the one entry and they have no row.
pub const PORTS: &[Port] = &[(0x270930, "path::head::path_state_build_path")];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[crate::entry::Entry] =
    &[crate::entry::Entry::new(0x270930, crate::entry::Sig::new(&[crate::entry::Reg::Eax], 2, crate::entry::RetKind::Al), thunk_path_state_build_path)
        .replaces_guest()];

/// `270930`.
fn thunk_path_state_build_path<'a>(
    cx: &'a mut crate::cx::AiCx<'_>,
    args: &'a crate::entry::Args,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = crate::entry::Ret> + Send + 'a>> {
    Box::pin(async move { crate::entry::Ret::al(super::head::path_state_build_path(cx, args.eax(), args.stack(0), args.stack(1)).await) })
}

/// `[0x45dbdc]`: `1e-4`, the length under which a direction is taken as none.
pub(crate) const CLOSE_BITS: u32 = 0x38d1_b717;
/// `[0x45dfa0]`: `1/256`, added to a radius before the tangent is taken.
const RADIUS_EPSILON: f32 = 0.003_906_25;
/// `[0x45dc10]`: `4.0`.
const FOUR: f32 = 4.0;
/// `[[0x46877c]]`: the direction used when two points coincide, `(0, 1)`.
const DEFAULT_DIRECTION: [f32; 2] = [0.0, 1.0];

/// Whether `1e-4` is above `|root|`: `fld [0x45dbdc]; fcomip st, st(1); ja` after `fabs`, on the
/// unrounded x87 value.
pub(crate) fn is_close(root: f64) -> bool {
    f64::from(f32::from_bits(CLOSE_BITS)) > root.abs()
}

/// An obstacle disc of the route: retail's 20-byte element is a flag word (`+0`), the sector the disc
/// stands in (`+2`), a tag (`+4`), then the centre and the radius (`+8`, `+0xc`, `+0x10`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Disc {
    /// `+0`: bit 0 and bit 3 are counted in the set's header, bit 1 marks a disc near the goal
    /// (`2c3900`).
    pub flags: u16,
    /// `+2`: the sector, -1 for none.
    pub sector: i16,
    /// `+4`.
    pub tag: u32,
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

/// What [`tangent_frame`] and [`tangent_directions`] leave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tangents {
    /// The first direction (`edx` out).
    pub first: [f32; 2],
    /// The second direction (`ecx` out).
    pub second: [f32; 2],
    /// The tangent's length.
    pub length: f32,
}

/// `2c0c40` (`eax` a unit direction, `edx` and `ecx` two outputs, stack: the distance `a`, the
/// radius `b`, the length output): with `t = b / a` (1 when `a` is not above zero, at most 1), the
/// direction turned by the angle whose sine is `t`, to either side. `first` is
/// `(x*s - (0 - t)*y, x*(0 - t) + s*y)`, `second` is `(s*x - t*y, x*t + s*y)` (the first term on the x87) and the
/// length is `s * a`, with `s = sqrt(1 - t*t)` rounded to `f32`.
pub fn tangent_frame(p: [f32; 2], a: f32, b: f32) -> Tangents {
    let mut t = 1.0f32;
    if a > 0.0 {
        t = b / a;
        if t > 1.0 {
            t = 1.0;
        }
    }
    // `fld t; fmul t; fsubr 1.0; fsqrt; fstp`: through the x87 model, so a `t` above one in
    // magnitude gives retail's NaN.
    let x = fp::x87();
    let tt = fp::ld(&x, t);
    let s = f32::from_bits(x.store32(x.sqrt(x.sub(fp::ld(&x, 1.0), x.mul(tt, tt)))));
    let negative = 0.0f32 - t;
    let along = p[0] * negative;
    let across = negative * p[1];
    let first = [p[0] * s - across, along + s * p[1]];
    let second_x = (f64::from(s) * f64::from(p[0]) - f64::from(t) * f64::from(p[1])) as f32;
    let second = [second_x, p[0] * t + s * p[1]];
    let length = (f64::from(s) * f64::from(a)) as f32;
    Tangents { first, second, length }
}

/// `2c1c00` (`esi` the discs, `bx` a disc to skip, `edx` the point, `xmm3` the margin): the first
/// disc other than `skip` whose radius plus the margin reaches the point (`(r + m)^2 >= dx^2 +
/// dy^2`), or -1.
pub fn first_disc_within(discs: &[Disc], skip: i16, p: [f32; 2], margin: f32) -> i16 {
    for (i, d) in discs.iter().enumerate() {
        let i = i as i16;
        if i == skip {
            continue;
        }
        let dx = d.x - p[0];
        let dy = d.y - p[1];
        let squared = dx * dx + dy * dy;
        let reach = d.radius + margin;
        if reach * reach >= squared {
            return i;
        }
    }
    -1
}

/// The mixed length of `2c1d90` and `2c2910`'s second part: `dx` is stored as an `f32`, `dy` is
/// stored with `fst` and so multiplied as the unrounded `f64` by its `f32` copy, then the root. Gives
/// `dx`, `dy` as stored, the root as stored and whether it is under `1e-4`.
pub(crate) fn stored_length(a: [f32; 2], b: [f32; 2]) -> (f32, f32, f32, bool) {
    let dx = (f64::from(a[0]) - f64::from(b[0])) as f32;
    let dy_wide = f64::from(a[1]) - f64::from(b[1]);
    let dy = dy_wide as f32;
    let sum = dy_wide * f64::from(dy) + f64::from(dx) * f64::from(dx);
    let root = sum.sqrt();
    (dx, dy, root as f32, is_close(root))
}

/// `2c1d90` (stack: the discs and the disc's number, the margin; `esi` the point; `edx`, `ecx`
/// and `edi` the outputs): the tangents from the point to the disc, through [`tangent_frame`] with
/// the unit direction to its centre, the distance, and the radius plus the margin plus `1/256`.
/// A point on the centre (or a distance that is not above zero) gives the fixed answer `(0, -1)`,
/// `(0, 1)` and length 0.
pub fn tangent_directions(discs: &[Disc], index: i16, p: [f32; 2], margin: f32) -> Tangents {
    let disc = discs[index as usize];
    let (dx, dy, d, close) = stored_length([disc.x, disc.y], p);
    let none = Tangents { first: [0.0, -1.0], second: [0.0, 1.0], length: 0.0 };
    if close {
        return none;
    }
    let inverse = 1.0f32 / d;
    let unit = [inverse * dx, dy * inverse];
    if !(d > 0.0) {
        return none;
    }
    let radius = disc.radius + margin + RADIUS_EPSILON;
    tangent_frame(unit, d, radius)
}

/// The direction `(dx, dy) / d`, or the default one when `d` is zero (`ucomiss; lahf; test ah,
/// 0x44; jp`: only an ordered equal falls through).
fn direction_of(dx: f32, dy: f32, d: f32) -> [f32; 2] {
    let inverse = 1.0f32 / d;
    if d == 0.0 {
        DEFAULT_DIRECTION
    } else {
        [inverse * dx, dy * inverse]
    }
}

/// `2c2740` (`eax` a point `a`, `ecx` a point `b`, `edx` the output, `xmm6` the radius, stack the
/// side): the tangent point of the circle of `radius` about `b`, seen from `a`. With `d = a - b` and
/// `h = d.d - r*r` above zero, the two points are `b + (d*r -/+ perp(d)*s) * r/d.d`, with `s` the
/// root of `h` as an `f32`, and the side picks one by the sign of their cross product against `a`.
/// Otherwise the point is `b + r * unit(d)`, `unit` the default direction when `d` is zero.
pub fn tangent_point(a: [f32; 2], b: [f32; 2], radius: f32, side: u8) -> [f32; 2] {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let length_squared = dx * dx + dy * dy;
    let inverse = if length_squared > 0.0 { radius / length_squared } else { 0.0 };
    let h = length_squared - radius * radius;
    if h > 0.0 {
        let s = f64::from(h).sqrt() as f32;
        let dxr = dx * radius;
        let dyr = dy * radius;
        let dxs = dx * s;
        let dys = dy * s;
        let first = [(dxr - dys) * inverse + b[0], (dxs + dyr) * inverse + b[1]];
        let second = [(dxr + dys) * inverse + b[0], (dyr - dxs) * inverse + b[1]];
        let cross = (first[1] - a[1]) * (second[0] - a[0]) - (first[0] - a[0]) * (second[1] - a[1]);
        let positive = u32::from(cross > 0.0);
        return if positive != u32::from(side) { first } else { second };
    }
    let wide = f64::from(dy) * f64::from(dy) + f64::from(dx) * f64::from(dx);
    let root = wide.sqrt();
    let d = root as f32;
    let unit = if is_close(root) { DEFAULT_DIRECTION } else { direction_of(dx, dy, d) };
    [unit[0] * radius + b[0], unit[1] * radius + b[1]]
}

/// `2c2910` (`eax` a point `a`, `ecx` two points `p0` and `p1`, `esi` a fallback point `q`, `edx`
/// the output, `xmm7` the radius): the point `a + (r*r / cross) * (-(p0.y - p1.y), p0.x - p1.x)`
/// with `cross` the cross product of `p1 - a` and `p0 - a`, when `cross` is not under `1e-4` and the
/// point is within `2r` of `a`; otherwise `p0 + r * unit(p0 - q)` (the default direction when the two
/// coincide).
pub fn tangent_apex(a: [f32; 2], p0: [f32; 2], p1: [f32; 2], q: [f32; 2], radius: f32) -> [f32; 2] {
    let p0y = p0[1] - a[1];
    let p1y = p1[1] - a[1];
    let p0x = p0[0] - a[0];
    let p1x = p1[0] - a[0];
    let cross = p1y * p0x - p0y * p1x;
    if !is_close(f64::from(cross)) {
        let square = radius * radius;
        let four = square * FOUR;
        let scale = square / cross;
        let y = (p0x - p1x) * scale + a[1];
        let x = a[0] - (p0y - p1y) * scale;
        let dy = y - a[1];
        let dx = x - a[0];
        if !(dy * dy + dx * dx > four) {
            return [x, y];
        }
    }
    let (dx, dy, d, close) = stored_length(p0, q);
    let unit = if close { DEFAULT_DIRECTION } else { direction_of(dx, dy, d) };
    [unit[0] * radius + p0[0], unit[1] * radius + p0[1]]
}

/// One node of the search: retail's 52-byte element (`0x34`), made by `2c3680`
/// ([`crate::path::block::Search::add_node`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    /// `+0`, `+4`: where the node is.
    pub pos: [f32; 2],
    /// `+8`: the word the route's caller handed in with the point (a tag the sweeps pass on).
    pub aux: u32,
    /// `+0xc`, `+0x10`: the unit direction to the goal (the raw difference when the goal is closer than
    /// `1e-4`).
    pub dir: [f32; 2],
    /// `+0x14`: the distance to the goal (0 when closer than `1e-4`).
    pub to_goal: f32,
    /// `+0x18`: the sector the node's disc stands in, -1 for none.
    pub sector: i16,
    /// `+0x1a`: the disc the node hangs on, -1 for none.
    pub disc: i16,
    /// `+0x1c`: which tangent of the disc made it.
    pub side: bool,
    /// `+0x1e`, `+0x20`: the child a side of the node has, -1 for none.
    pub children: [i16; 2],
    /// `+0x24`: the cost the open list orders by: [`Node::to_goal`] plus the length travelled.
    pub cost: f32,
    /// `+0x28`: the parent node, -1 for the root.
    pub parent: i16,
    /// `+0x2a`: how many children must close before the parent does.
    pub limit: i16,
    /// `+0x2c`: how many have.
    pub closed_children: i16,
    /// `+0x2e`: the node's link (-1 for none).
    pub link: i16,
    /// `+0x30`: set when the node has closed.
    pub closed: bool,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            pos: [0.0; 2],
            aux: 0,
            dir: [0.0; 2],
            to_goal: 0.0,
            sector: -1,
            disc: -1,
            side: false,
            children: [-1; 2],
            cost: 0.0,
            parent: -1,
            limit: 0,
            closed_children: 0,
            link: -1,
            closed: false,
        }
    }
}

/// The search's nodes and the link its root ends with (`+0xdae` of the block).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nodes {
    pub nodes: Vec<Node>,
    pub result: i16,
}

impl Nodes {
    /// `2c3cc0` (`ax` a node, `esi` the block, stack `link`): marks `node` and every ancestor that
    /// has no child left to wait for as closed. A node with no link takes `link` unless that is
    /// -1; then the parent counts one more child closed, and the walk stops when the parent still
    /// waits for others. A node with no parent ends the walk, leaving its link in the result.
    pub fn close_chain(&mut self, node: i16, link: i16) {
        let mut at = node;
        while at != -1 {
            let n = &mut self.nodes[at as usize];
            n.closed = true;
            if n.link == -1 && link != -1 {
                n.link = link;
            }
            let parent = n.parent;
            if parent == -1 {
                self.result = n.link;
                return;
            }
            let p = &mut self.nodes[parent as usize];
            p.closed_children = p.closed_children.wrapping_add(1);
            if p.closed_children < p.limit {
                return;
            }
            at = parent;
        }
    }
}

/// The open list: node numbers in a binary min-heap ordered by [`Node::cost`] (retail's block holds
/// at most 64; a `Vec` holds as many as the map's pathfinding block has nodes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenList {
    pub open: Vec<i16>,
}

impl OpenList {
    /// `2c3550` (`ax` the slot, `ecx` the block): while the slot's node costs less than its parent's
    /// (`(slot - 1) / 2`), the two swap and the walk goes on from the parent.
    pub fn sift_up(&mut self, nodes: &[Node], slot: i16) {
        let mut at = slot;
        while at > 0 {
            let parent = (at - 1) >> 1;
            let a = nodes[self.open[parent as usize] as usize].cost;
            let b = nodes[self.open[at as usize] as usize].cost;
            if !(a > b) {
                return;
            }
            self.open.swap(parent as usize, at as usize);
            at = parent;
        }
    }

    /// `2c35c0` (`cx` the slot, `eax` the block): while a child of the slot (`2 * slot + 1`, then
    /// `2 * slot + 2`, each inside the list) costs less than the slot's node, the cheaper child
    /// (the first on a tie) and the slot swap and the walk goes on from the child.
    pub fn sift_down(&mut self, nodes: &[Node], slot: i16) {
        let count = self.open.len() as i16;
        if slot >= count {
            return;
        }
        let mut at = slot;
        loop {
            let cost = |list: &Self, i: i16| nodes[list.open[i as usize] as usize].cost;
            let mut best = at;
            let left = at.wrapping_mul(2).wrapping_add(1);
            if left < count && cost(self, at) > cost(self, left) {
                best = left;
            }
            let right = at.wrapping_mul(2).wrapping_add(2);
            if right < count && cost(self, best) > cost(self, right) {
                best = right;
            }
            if best == at {
                return;
            }
            self.open.swap(at as usize, best as usize);
            at = best;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(costs: &[f32]) -> Vec<Node> {
        costs.iter().map(|&cost| Node { cost, ..Node::default() }).collect()
    }

    #[test]
    fn sift_up_keeps_the_cheapest_first() {
        let nodes = nodes(&[5.0, 3.0, 4.0, 1.0, 2.0]);
        let mut list = OpenList::default();
        for n in 0..5i16 {
            list.open.push(n);
            list.sift_up(&nodes, n);
        }
        assert_eq!(list.open[0], 3);
    }

    #[test]
    fn sift_down_restores_the_root() {
        let nodes = nodes(&[9.0, 1.0, 2.0, 3.0]);
        let mut list = OpenList { open: vec![0, 1, 2, 3] };
        list.sift_down(&nodes, 0);
        assert_eq!(list.open, vec![1, 3, 2, 0]);
        let mut list = OpenList { open: vec![0, 1, 2, 3] };
        list.sift_down(&nodes, 4);
        assert_eq!(list.open, vec![0, 1, 2, 3]);
    }

    #[test]
    fn close_chain_stops_at_a_parent_that_still_waits() {
        let mut nodes = Nodes { nodes: vec![Node::default(); 3], result: -1 };
        nodes.nodes[1].parent = 0;
        nodes.nodes[2].parent = 1;
        nodes.nodes[0].limit = 2;
        nodes.nodes[1].limit = 1;
        nodes.close_chain(2, 7);
        assert!(nodes.nodes[2].closed && nodes.nodes[1].closed && !nodes.nodes[0].closed);
        assert_eq!(nodes.nodes[1].link, 7);
        assert_eq!(nodes.nodes[2].link, 7);
        assert_eq!(nodes.nodes[0].closed_children, 1);
        assert_eq!(nodes.result, -1);
    }

    #[test]
    fn a_tangent_at_the_disc_edge_has_no_length() {
        let t = tangent_frame([1.0, 0.0], 5.0, 5.0);
        assert_eq!(t.length, 0.0);
        assert_eq!(t.second, [0.0, 1.0]);
    }

    #[test]
    fn the_first_disc_that_reaches_the_point() {
        let discs = [
            Disc { x: 10.0, y: 0.0, radius: 1.0, ..Disc::default() },
            Disc { x: 0.5, y: 0.0, radius: 1.0, ..Disc::default() },
        ];
        assert_eq!(first_disc_within(&discs, -1, [0.0, 0.0], 0.0), 1);
        assert_eq!(first_disc_within(&discs, 1, [0.0, 0.0], 0.0), -1);
    }
}
