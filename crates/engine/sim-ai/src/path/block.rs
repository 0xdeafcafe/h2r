//! The search block of the route search (lane 3): `2c3680`, `2c3900`, `2c39f0`, `2c3d40` and
//! `2c4030` (docs/engine/sim-ai/ai-port-plan.md, "Lane 3"; the region is described in [`super::search`]).
//!
//! `2c41b0` ([`super::route::plan`]) keeps one search block per segment of a route. Retail's block is
//! `0xdb0` bytes: a header, 64 nodes of `0x34` bytes at `+0x2c`, the open list's count (`+0xd2c`) and
//! its 64 slots (`+0xd2e`), and the link the first node ends with (`+0xdae`). [`Search`] is that block
//! with named fields; the nodes and the open list are `Vec`s, and the two 64s are [`Limits`] a caller
//! sets, so a bigger map's search is not cut short (docs/engine/sim-rewrite.md, section 1 "Headroom").
//!
//! | Guest | Here | What it does |
//! |---|---|---|
//! | `2c3680` | [`Search::add_node`] | one node at a point: its direction and distance to the goal, a refusal when an ancestor on the same sector already covers it, the open list push |
//! | `2c3900` | [`Search::start`] | resets the block, marks the discs near the goal and adds the root |
//! | `2c39f0` | [`Search::expand`] | from a disc, a depth-first walk over the discs the tangents sweep, a node at the middle of every free sweep |
//! | `2c3d40` | [`Search::step`] | pops the cheapest node, sweeps it to the goal and expands or closes it |
//! | `2c4030` | [`Search::run`] | start, then steps to the end, then the best node's last leg |
//!
//! The calls that leave the island (`26ccb0` the sweep of a ray over a disc set, `26c590` the trace
//! to the sweep's middle) are the [`Cut`] trait. Their register and stack arguments are the fields of
//! [`Sweep`] and [`Trace`], read from the five callers' pushes; the region's entry implements the trait
//! over `x::` wrappers once its head is ported. A sweep always writes its whole [`SweepOut`] (its first
//! lines store the defaults of [`SweepOut::miss`]), so the port builds a fresh one per call.
//!
//! x87 sequences run at 53 bits and store to `f32` as [`super::search`] does; the SSE sequences are
//! `f32` operations in retail's operand order.

use super::search::{CLOSE_BITS, Disc, Node, Nodes, OpenList, first_disc_within, tangent_directions};
use crate::fp::{self, St, X87};

/// `[0x45dbbc]`: `0.5`.
const HALF: f32 = 0.5;
/// `[0x45dbc0]`: `1.0`.
const FULL: f32 = 1.0;
/// `[0x45dc5c]`: `0.2`, how near the goal a sweep's end may stop short of it and still reach it.
const NEAR_GOAL: f32 = 0.2;
/// `[0x45dbd8]`: `0.0`.
const ZERO: f32 = 0.0;
/// `[0x44aed4]`: the largest `f32`, the best cost before any node reaches the goal's sector.
pub(crate) const FAR: f32 = f32::MAX;

/// The two 64s of retail's block: how many nodes the search holds and how many the open list does.
/// A node past the limit is refused (`add_node` answers -1), a push past the open list's is dropped.
/// They come from the store's [`crate::Limits`] (`path_nodes`, `path_open`). A node's number is an
/// `i16` (its parent, children and open-list slot), so neither may pass `i16::MAX`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub nodes: usize,
    pub open: usize,
}

impl Limits {
    /// Retail's block (`cmp word [block+0x2a], 0x40` and `cmp word [block+0xd2c], 0x40`).
    pub const RETAIL: Self = Self { nodes: 64, open: 64 };

    /// The search's two counts of the store's limits, each at most `i16::MAX`.
    pub fn of(l: &crate::Limits) -> Self {
        let most = i16::MAX as usize;
        Self { nodes: l.path_nodes.min(most), open: l.path_open.min(most) }
    }
}

/// The arguments of `26ccb0`, the sweep of a ray over a disc set (fourteen stack words, read from
/// the pushes of `2c39f0`, `2c3d40` and `2c41b0`, top of the stack first): the ray starts at `origin`
/// along `dir` for `reach`, against `discs`, leaving the disc `from`.
#[derive(Clone, Copy, Debug)]
pub struct Sweep<'a> {
    /// Word 1: the first stack argument of `2c3d40`, `2c39f0` and `2c4030`, handed down from the
    /// route request's `+0x8c`.
    pub world: u32,
    /// Word 2: the discs.
    pub discs: &'a [Disc],
    /// Word 3: the disc the ray leaves (a zero-extended index), or -1.
    pub from: i32,
    /// Word 4: a node (its first two floats are read as the point) or a point.
    pub origin: [f32; 2],
    /// Word 5: the node's `+8` word.
    pub aux: u32,
    /// Word 6: -1, or the goal's tag (`block+0x18`).
    pub to: u32,
    /// Word 7: the direction.
    pub dir: [f32; 2],
    /// Word 8: the margin.
    pub margin: f32,
    /// Word 9: the length to sweep.
    pub reach: f32,
    /// Word 10 (low byte): 1 from `2c41b0` and from `2c3d40` on a root node, else 0.
    pub flag_a: bool,
    /// Word 11 (low byte): 1 from `2c3d40`, else 0.
    pub flag_b: bool,
    /// Word 12 (low byte): the block's `+0x29`.
    pub strict: u8,
}

/// What `26ccb0` leaves in its output record (16 bytes, the last argument).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepOut {
    /// `+0`: how far the ray got.
    pub cost: f32,
    /// `+4`: a tag word (the goal's tag when the ray reached it).
    pub tag: u32,
    /// `+8`: a word, `0xffff` for none.
    pub word8: u32,
    /// `+0xc`: the disc the ray ended on, -1 for none.
    pub hit: i16,
    /// `+0xe`: the sector it ended in, -1 for none.
    pub sector: i16,
}

impl SweepOut {
    /// The record a sweep starts from (`26ccb0`'s first stores): the whole `reach`, no tag, no hit.
    pub fn miss(reach: f32) -> Self {
        Self { cost: reach, tag: u32::MAX, word8: 0xffff, hit: -1, sector: -1 }
    }
}

/// The arguments of `26c590`, the trace from a point along a direction (`eax` the node's `+8` word,
/// six stack words: the first stack argument, a point and a direction as three floats with a zero
/// third, the length, and two constants -1 and 0).
#[derive(Clone, Copy, Debug)]
pub struct Trace {
    pub world: u32,
    pub aux: u32,
    pub origin: [f32; 2],
    pub dir: [f32; 2],
    pub length: f32,
}

/// What `26c590` leaves in the record `esi` names: the point it stopped at (`+4`, `+8`) and a word
/// (`+0x10`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceOut {
    pub point: [f32; 2],
    pub aux: u32,
}

/// The calls the search block makes outside the island.
///
/// Each call is a guest call, so the methods are `async`: the region's binding awaits the host.
#[allow(async_fn_in_trait)]
pub trait Cut {
    /// `26ccb0`.
    async fn sweep(&mut self, call: &Sweep<'_>) -> SweepOut;
    /// `26c590`.
    async fn trace(&mut self, call: &Trace) -> TraceOut;
}

/// `fld st,[ea]; fcomip` of `1e-4` against the magnitude of an unrounded root: whether the root is
/// under the distance below which a direction is taken as none.
fn is_close(x: &X87, root: St) -> bool {
    fp::above(x, fp::ld(x, f32::from_bits(CLOSE_BITS)), x.abs(root))
}

/// The `x87` length of `2c3680`: `dx = a.x - b.x` is stored as an `f32` (`fstp`), `dy = a.y - b.y` is
/// stored with `fst` and so is multiplied unrounded by its `f32` copy, and the root of the sum is
/// stored as an `f32`. Gives `dx`, `dy` as stored, the root as stored and whether it is under `1e-4`.
fn mixed_length(a: [f32; 2], b: [f32; 2]) -> (f32, f32, f32, bool) {
    let x = fp::x87();
    let dx = f32::from_bits(x.store32(x.sub(fp::ld(&x, a[0]), fp::ld(&x, b[0]))));
    let dy_wide = x.sub(fp::ld(&x, a[1]), fp::ld(&x, b[1]));
    let dy = f32::from_bits(x.store32(dy_wide));
    let sum = x.add(x.mul(dy_wide, fp::ld(&x, dy)), x.mul(fp::ld(&x, dx), fp::ld(&x, dx)));
    let root = x.sqrt(sum);
    (dx, dy, f32::from_bits(x.store32(root)), is_close(&x, root))
}

/// `sqrt(a*a + b*b)` of two stored `f32`s, unrounded: `fld a; fmul a; fld b; fmul b; faddp; fsqrt`.
pub(crate) fn root_of_squares(x: &X87, a: f32, b: f32) -> St {
    let (a, b) = (fp::ld(x, a), fp::ld(x, b));
    x.sqrt(x.add(x.mul(a, a), x.mul(b, b)))
}

/// What `2c3900` takes: the request's fixed words and the two points.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    /// `cl`: the route request's `+4` byte, kept at `block+4`.
    pub mode: u8,
    /// `eax`: the structure BSP (`[0x4e0348]`), kept at `block+0xc`.
    pub bsp: u32,
    /// Stack 1: the margin the discs are widened by.
    pub margin: f32,
    /// Stack 2: where the route starts.
    pub from: [f32; 2],
    /// Stack 3: the start's tag word, the root node's `+8`.
    pub from_tag: u32,
    /// Stack 4: the goal.
    pub goal: [f32; 2],
    /// Stack 5: the goal's tag, `block+0x18`.
    pub goal_tag: u32,
    /// Stack 6 (low byte): `block+0x29`, a sweep's strict flag.
    pub strict: u8,
}

/// What `2c4030` takes besides the discs (register arguments and eight stack words).
#[derive(Clone, Copy, Debug)]
pub struct Run {
    /// Stack 1: handed to every sweep.
    pub world: u32,
    /// Stack 2: the route request's float at `+0x6c`.
    pub limit: f32,
    /// Stack 3 (low byte): the route request's `+4` byte.
    pub mode: u8,
    /// Stack 5: the margin.
    pub margin: f32,
    /// Stack 6: where the route starts.
    pub from: [f32; 2],
    /// `edx`: the start's tag word.
    pub from_tag: u32,
    /// `esi`: the goal.
    pub goal: [f32; 2],
    /// `ecx`: the goal's tag.
    pub goal_tag: u32,
    /// Stack 7 (low byte): whether the search may end by projecting the best node to the goal.
    pub finishing: bool,
    /// Stack 8 (low byte): the strict flag.
    pub strict: u8,
    /// `[0x4e0348]`.
    pub bsp: u32,
}

/// Retail's search block, `0xdb0` bytes (`2c3680` to `2c4030`).
#[derive(Clone, Debug)]
pub struct Search {
    /// `+0`: the margin.
    pub margin: f32,
    /// `+4`.
    pub mode: u8,
    /// `+0xc`.
    pub bsp: u32,
    /// `+0x10`, `+0x14`: the goal.
    pub goal: [f32; 2],
    /// `+0x18`: the goal's tag.
    pub goal_tag: u32,
    /// `+0x1c`: the sector of the first disc that reaches the goal, -1 for none.
    pub goal_sector: i16,
    /// `+0x1e`: the node that reached the goal, -1 until one does.
    pub goal_node: i16,
    /// `+0x20`: the node nearest the goal inside the goal's sector, -1 for none.
    pub best_node: i16,
    /// `+0x24`: its distance to the goal.
    pub best_cost: f32,
    /// `+0x28`: set by [`Search::run`] when the search reached the goal itself.
    pub found: bool,
    /// `+0x29`.
    pub strict: u8,
    /// `+0x2a` (the count), `+0x2c` (the nodes) and `+0xdae`.
    pub nodes: Nodes,
    /// `+0xd2c` (the count) and `+0xd2e`.
    pub open: OpenList,
    pub limits: Limits,
    /// Not retail's: set when the block was full and refused a node since [`Search::start`].
    pub full_nodes: bool,
    /// Not retail's: set when the open list was full and dropped a node since [`Search::start`].
    pub full_open: bool,
    /// Not retail's: the most nodes the open list held at once since [`Search::start`].
    pub peak_open: usize,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            margin: 0.0,
            mode: 0,
            bsp: 0,
            goal: [0.0; 2],
            goal_tag: 0,
            goal_sector: -1,
            goal_node: -1,
            best_node: -1,
            best_cost: FAR,
            found: false,
            strict: 0,
            nodes: Nodes { nodes: Vec::new(), result: -1 },
            open: OpenList::default(),
            limits: Limits::RETAIL,
            full_nodes: false,
            full_open: false,
            peak_open: 0,
        }
    }
}

impl Search {
    /// A block with these limits.
    pub fn with_limits(limits: Limits) -> Self {
        Self { limits, ..Self::default() }
    }

    /// `2c3680` (`ecx` the block, `bl` the side, stack: the point, a word for the node's `+8`, the
    /// sector, a disc, the length travelled, the parent; the node's number in `ax`): adds a node at
    /// `point` and returns its number, or -1 when the block is full or an ancestor covers it.
    ///
    /// The node's direction is the unit vector to the goal and its `to_goal` the distance (a goal
    /// closer than `1e-4` gives the raw difference and 0). The ancestors from `parent` upwards are
    /// walked while they stand in the same `sector`: one of the other side refuses the node, and so
    /// does one nearer the goal when `sector` is the goal's. At the first ancestor of another sector,
    /// when `sector` is the goal's, the node refuses itself against that ancestor's child on the other
    /// side if the two directions turn the same way and the cross products of the three directions
    /// against the parent's have opposite signs, and takes the ancestor's child slot of its side
    /// when the slot is empty or the parent's. Then the node is made: cost `to_goal + travelled`, no
    /// children, and when the walk met such an ancestor and the node is nearer the goal than the best
    /// so far it becomes the best node. It joins the open list when that has room.
    pub fn add_node(
        &mut self,
        side: bool,
        point: [f32; 2],
        aux: u32,
        sector: i16,
        disc: i16,
        travelled: f32,
        parent: i16,
    ) -> i16 {
        if self.nodes.nodes.len() >= self.limits.nodes {
            self.full_nodes = true;
            return -1;
        }
        let (dx, dy, length, close) = mixed_length(self.goal, point);
        let (dir, to_goal) = if close {
            ([dx, dy], 0.0)
        } else {
            let inverse = FULL / length;
            ([inverse * dx, dy * inverse], length)
        };

        let mut met_goal_sector = false;
        let mut at = parent;
        while at != -1 {
            let n = self.nodes.nodes[at as usize];
            if n.sector == sector {
                if n.side != side {
                    return -1;
                }
                if sector == self.goal_sector && sector != -1 && to_goal > n.to_goal {
                    return -1;
                }
                at = n.parent;
                continue;
            }
            if sector == self.goal_sector && sector != -1 {
                met_goal_sector = true;
                let other = n.children[usize::from(!side)];
                if other != -1 {
                    let c = self.nodes.nodes[other as usize];
                    let dot = c.dir[1] * dir[1] + c.dir[0] * dir[0];
                    if dot > ZERO {
                        let p = self.nodes.nodes[parent as usize];
                        let against_parent = p.dir[1] * c.dir[0] - c.dir[1] * p.dir[0];
                        let against_node = dir[1] * c.dir[0] - c.dir[1] * dir[0];
                        if ZERO > against_parent * against_node {
                            return -1;
                        }
                    }
                }
                let next = self.nodes.nodes.len() as i16;
                let slot = &mut self.nodes.nodes[at as usize].children[usize::from(side)];
                if *slot == parent || *slot == -1 {
                    *slot = next;
                }
            }
            break;
        }

        let index = self.nodes.nodes.len() as i16;
        self.nodes.nodes.push(Node {
            pos: point,
            aux,
            dir,
            to_goal,
            sector,
            disc,
            side,
            children: [-1; 2],
            cost: to_goal + travelled,
            parent,
            limit: 0,
            closed_children: 0,
            link: -1,
            closed: false,
        });
        if met_goal_sector && self.best_cost > to_goal {
            self.best_cost = to_goal;
            self.best_node = index;
        }
        if self.open.open.len() < self.limits.open {
            let slot = self.open.open.len() as i16;
            self.open.open.push(index);
            self.open.sift_up(&self.nodes.nodes, slot);
            self.peak_open = self.peak_open.max(self.open.open.len());
        } else {
            self.full_open = true;
        }
        index
    }

    /// `2c3900` (`edi` the block, `cl` and `eax` the words kept at `+4` and `+0xc`, `edx` the discs,
    /// six stack words): sets the block up for a search from `s.from` to `s.goal`. The goal's sector
    /// is that of the first disc the goal is within the margin of, the nodes and the open list are
    /// emptied, the best cost is [`FAR`], the root node is added, and every disc whose radius plus the
    /// margin exceeds its distance from the goal (the x87 root of the squares) gets flag bit 1.
    pub fn start(&mut self, discs: &mut [Disc], s: &Start) {
        self.margin = s.margin;
        self.mode = s.mode;
        self.bsp = s.bsp;
        self.goal = s.goal;
        self.goal_tag = s.goal_tag;
        self.found = false;
        self.strict = s.strict;
        let near = first_disc_within(discs, -1, s.goal, s.margin);
        self.goal_sector = if near == -1 { -1 } else { discs[near as usize].sector };
        self.goal_node = -1;
        self.best_node = -1;
        self.best_cost = FAR;
        self.nodes.nodes.clear();
        self.nodes.result = -1;
        self.open.open.clear();
        self.full_nodes = false;
        self.full_open = false;
        self.peak_open = 0;
        self.add_node(false, s.from, s.from_tag, -1, -1, 0.0, -1);

        let x = fp::x87();
        for d in discs.iter_mut() {
            let dx = x.sub(fp::ld(&x, d.x), fp::ld(&x, s.goal[0]));
            let dy = x.sub(fp::ld(&x, d.y), fp::ld(&x, s.goal[1]));
            let dist = x.sqrt(x.add(x.mul(dx, dx), x.mul(dy, dy)));
            let reach = x.add(fp::ld(&x, s.margin), fp::ld(&x, d.radius));
            if fp::above(&x, reach, dist) {
                d.flags |= 2;
            }
        }
    }

    /// `2c39f0` (stack: the first sweep word, the block, a node, a disc; the number of nodes made in
    /// `ax`): from `disc`, a depth-first walk over the discs the sweeps of the tangents from `node`'s
    /// point end on. For each disc taken (a disc is taken once), the two tangents of
    /// [`tangent_directions`] are swept for `reach` = radius + margin + the tangent's length (the margin
    /// when that is longer), and a sweep that got further than the length and ended in another sector
    /// than the disc's gets a node at the middle of the two (the trace to there), on the side of the
    /// tangent. A sweep's end disc, not taken yet, is taken next. `reach` carries over to the second
    /// tangent as the middle when the first made a node.
    ///
    /// Retail marks the taken discs in a bit set on the stack and keeps the discs to take in a stack of
    /// words on it; both are `Vec`s here.
    pub async fn expand<C: Cut>(&mut self, cx: &mut C, discs: &[Disc], world: u32, node: i16, disc: i16) -> i16 {
        let n = self.nodes.nodes[node as usize];
        let mut taken = vec![false; discs.len()];
        taken[disc as usize] = true;
        let mut pending = vec![disc];
        let mut made = 0i16;
        while let Some(cur) = pending.pop() {
            let sector = if cur == -1 { -1 } else { discs[cur as usize].sector };
            let t = tangent_directions(discs, cur, n.pos, self.margin);
            let mut length = t.length;
            if self.margin > length {
                length = self.margin;
            }
            let mut reach = discs[cur as usize].radius + self.margin + length;
            for (i, dir) in [t.first, t.second].into_iter().enumerate() {
                let out = cx.sweep(&Sweep {
                    world,
                    discs,
                    from: i32::from(cur as u16),
                    origin: n.pos,
                    aux: n.aux,
                    to: u32::MAX,
                    dir,
                    margin: self.margin,
                    reach,
                    flag_a: false,
                    flag_b: false,
                    strict: self.strict,
                }).await;
                if out.hit != -1 && !taken[out.hit as usize] {
                    taken[out.hit as usize] = true;
                    pending.push(out.hit);
                }
                if out.cost > length && out.sector != sector {
                    let mid = (out.cost + length) * HALF;
                    reach = mid;
                    let end = cx.trace(&Trace { world, aux: n.aux, origin: n.pos, dir, length: mid }).await;
                    let travelled = (n.cost - n.to_goal) + mid;
                    let child = self.add_node(i > 0, end.point, end.aux, sector, disc, travelled, node);
                    if child != -1 {
                        made += 1;
                    }
                }
            }
        }
        made
    }

    /// `2c3d40` (`eax` the block, stack: the first sweep word, `finishing`; `al` whether to go on):
    /// takes the cheapest node off the open list (the last takes the root's slot and sifts down) and
    /// sweeps from it to the goal for its `to_goal`.
    ///
    /// * The sweep ended on a disc and left the word at `+8` other than `0xffff`: the node's own disc
    ///   is expanded (none if it has none) and the sweep's disc becomes that disc.
    /// * No disc, and the sweep's tag is the goal's or the node is within `0.2` of the goal: a node
    ///   at the end of the sweep, with the goal's tag, becomes the goal node.
    /// * A disc: when `finishing` and the sweep ended in the goal's sector, and the end point is
    ///   inside the goal's disc by more than half its radius (and the squared distances agree), a node
    ///   at that end point becomes the goal node. Otherwise a node in the goal's sector nearer the goal
    ///   than the best so far (and on a disc of that sector) becomes the best node, unless `finishing`
    ///   and the sector is not the goal's; and the disc is expanded.
    ///
    /// The node's `limit` is the number of nodes made; none made closes the chain with the link of the
    /// disc's sector. Gives whether the search should step again: no goal node and an open node left.
    pub async fn step<C: Cut>(&mut self, cx: &mut C, discs: &[Disc], world: u32, finishing: bool) -> bool {
        if self.open.open.is_empty() {
            return false;
        }
        let best = self.open.open[0];
        let last = self.open.open.len() - 1;
        self.open.open[0] = self.open.open[last];
        self.open.open.truncate(last);
        self.open.sift_down(&self.nodes.nodes, 0);
        if best != -1 {
            self.take(cx, discs, world, finishing, best).await;
        }
        self.goal_node == -1 && !self.open.open.is_empty()
    }

    /// The body of [`Search::step`] for a node taken off the open list.
    async fn take<C: Cut>(&mut self, cx: &mut C, discs: &[Disc], world: u32, finishing: bool, best: i16) {
        let n = self.nodes.nodes[best as usize];
        let out = cx.sweep(&Sweep {
            world,
            discs,
            from: -1,
            origin: n.pos,
            aux: n.aux,
            to: self.goal_tag,
            dir: n.dir,
            margin: self.margin,
            reach: n.to_goal,
            flag_a: n.parent == -1,
            flag_b: true,
            strict: self.strict,
        }).await;
        let mut hit = out.hit;
        let created: i16;
        if out.word8 != 0xffff {
            if n.disc == -1 {
                created = 0;
            } else {
                created = self.expand(cx, discs, world, best, n.disc).await;
                hit = n.disc;
            }
        } else if hit == -1 {
            if out.tag == self.goal_tag || NEAR_GOAL > n.to_goal {
                let end = [n.dir[0] * out.cost + n.pos[0], n.dir[1] * out.cost + n.pos[1]];
                let travelled = (n.cost - n.to_goal) + out.cost;
                self.goal_node = self.add_node(false, end, self.goal_tag, -1, -1, travelled, best);
                created = 1;
            } else {
                created = 0;
            }
        } else {
            let sector = out.sector;
            let mut reached = false;
            if finishing && sector == self.goal_sector {
                let disc = discs[hit as usize];
                let gx = self.goal[0] - disc.x;
                let gy = self.goal[1] - disc.y;
                let ex = n.pos[0] + out.cost * n.dir[0];
                let ey = n.pos[1] + n.dir[1] * out.cost;
                let dy = ey - self.goal[1];
                let dx = ex - self.goal[0];
                let squared = dy * dy + dx * dx;
                if disc.radius * disc.radius > squared {
                    let x = fp::x87();
                    let root = root_of_squares(&x, gy, gx);
                    let inside = x.sub(fp::ld(&x, disc.radius), root);
                    let half = x.mul(fp::ld(&x, disc.radius), fp::ld(&x, HALF));
                    if fp::above(&x, half, inside) {
                        self.goal_node = self.add_node(false, [ex, ey], self.goal_tag, -1, -1, n.cost, best);
                        reached = true;
                    }
                }
            }
            if reached {
                created = 1;
            } else {
                let skip_best = finishing && sector != self.goal_sector;
                if !skip_best
                    && sector == self.goal_sector
                    && self.best_cost > n.to_goal
                    && n.sector == sector
                {
                    self.best_cost = n.to_goal;
                    self.best_node = best;
                }
                created = self.expand(cx, discs, world, best, hit).await;
            }
        }
        self.nodes.nodes[best as usize].limit = created;
        if created == 0 {
            let link = if hit == -1 { -1 } else { discs[hit as usize].sector };
            self.nodes.close_chain(best, link);
        }
    }

    /// `2c4030` (`eax` the block, `ecx` `edx` `esi` the goal's tag, the start's tag and the goal, eight
    /// stack words, `al` whether the search reached the goal): [`Search::start`], then
    /// [`Search::step`] until it stops, then:
    ///
    /// * a goal node: the block's `found` is set and the answer is yes;
    /// * no best node: no;
    /// * a best node and not `finishing`: the best node becomes the goal node, yes;
    /// * a best node and `finishing`: the node is projected to the goal along its direction by its
    ///   `to_goal` (and becomes the goal node, answering whether that made one) when the request's
    ///   `limit` is above 0 and above the node's `to_goal`, or when the node's disc has a radius above
    ///   the node's `to_goal` and the goal is farther than half that radius inside it; otherwise no.
    ///
    /// Each run is counted in [`crate::stats::path_search`], with whether it filled the block or the
    /// open list.
    pub async fn run<C: Cut>(&mut self, cx: &mut C, discs: &mut [Disc], r: &Run) -> bool {
        let answer = self.run_steps(cx, discs, r).await;
        crate::stats::note_search(self);
        answer
    }

    /// The body of [`Search::run`].
    async fn run_steps<C: Cut>(&mut self, cx: &mut C, discs: &mut [Disc], r: &Run) -> bool {
        self.start(
            discs,
            &Start {
                mode: r.mode,
                bsp: r.bsp,
                margin: r.margin,
                from: r.from,
                from_tag: r.from_tag,
                goal: r.goal,
                goal_tag: r.goal_tag,
                strict: r.strict,
            },
        );
        while self.step(cx, discs, r.world, r.finishing).await {}
        if self.goal_node != -1 {
            self.found = true;
            return true;
        }
        if self.best_node == -1 {
            return false;
        }
        if !r.finishing {
            self.goal_node = self.best_node;
            return true;
        }
        let n = self.nodes.nodes[self.best_node as usize];
        if !(r.limit > ZERO && r.limit > n.to_goal) {
            let disc = discs[n.disc as usize];
            let gx = r.goal[0] - disc.x;
            let gy = r.goal[1] - disc.y;
            if !(disc.radius > n.to_goal) {
                return false;
            }
            let x = fp::x87();
            let root = root_of_squares(&x, gx, gy);
            let inside = x.sub(fp::ld(&x, disc.radius), root);
            let half = x.mul(fp::ld(&x, disc.radius), fp::ld(&x, HALF));
            if !fp::above(&x, half, inside) {
                return false;
            }
        }
        let end = [n.dir[0] * n.to_goal + n.pos[0], n.dir[1] * n.to_goal + n.pos[1]];
        self.goal_node = self.add_node(false, end, self.goal_tag, -1, -1, n.to_goal, self.best_node);
        self.goal_node != -1
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A corridor of discs along the x axis, each in a sector of its own: disc `k` stands at
    /// `x = 2k + 2` with radius 0.5 in sector `k`, and the goal is past the last. A sweep to the goal
    /// stops on the next disc ahead; of a disc's two tangents only the one with a positive `y` is
    /// free, and its trace lands one unit past the disc. So every disc adds one node to the shortest
    /// route: `n` discs need `n + 2` nodes (the root, one per disc, the goal's).
    pub(crate) struct Corridor;

    impl Corridor {
        pub(crate) fn discs(n: usize) -> Vec<Disc> {
            (0..n)
                .map(|k| Disc { x: 2.0 * k as f32 + 2.0, y: 0.0, radius: 0.5, sector: k as i16, ..Disc::default() })
                .collect()
        }

        /// Where the goal of a corridor of `n` discs is: two units past the last.
        pub(crate) fn goal(n: usize) -> [f32; 2] {
            [2.0 * n as f32 + 2.0, 0.0]
        }

        /// The first disc ahead of `x`.
        fn ahead(discs: &[Disc], x: f32) -> Option<usize> {
            discs.iter().position(|d| d.x > x + 0.001)
        }
    }

    impl Cut for Corridor {
        async fn sweep(&mut self, call: &Sweep<'_>) -> SweepOut {
            if call.from >= 0 {
                // A tangent of a disc: the side of positive `y` is free and ends in no sector.
                return if call.dir[1] > 0.0 { SweepOut::miss(call.reach) } else { SweepOut::miss(0.0) };
            }
            match Self::ahead(call.discs, call.origin[0]) {
                Some(k) => {
                    let d = call.discs[k];
                    SweepOut { cost: d.x - d.radius - call.origin[0], tag: 0, word8: 0xffff, hit: k as i16, sector: d.sector }
                }
                None => SweepOut { tag: call.to, ..SweepOut::miss(call.reach) },
            }
        }

        async fn trace(&mut self, call: &Trace) -> TraceOut {
            // The tangent's trace: one unit past the disc it went round (the first even `x` ahead of
            // the node), on the axis.
            let next = 2.0 * (call.origin[0] * 0.5).floor() + 2.0;
            TraceOut { point: [next + 1.0, 0.0], aux: call.aux }
        }
    }

    pub(crate) fn corridor_run(n: usize) -> Run {
        Run {
            world: 0,
            limit: 0.0,
            mode: 0,
            margin: 0.5,
            from: [0.0, 0.0],
            from_tag: 9,
            goal: Corridor::goal(n),
            goal_tag: 7,
            finishing: false,
            strict: 0,
            bsp: 0,
        }
    }

    #[test]
    fn a_corridor_longer_than_retails_block_fails_at_retail_and_is_found_at_raised_limits() {
        let n = 70;
        let mut discs = Corridor::discs(n);
        let mut retail = Search::with_limits(Limits::RETAIL);
        assert!(!crate::path::block_on(retail.run(&mut Corridor, &mut discs, &corridor_run(n))));
        assert!(retail.full_nodes, "the block filled");
        assert_eq!(retail.nodes.nodes.len(), 64);
        assert_eq!(retail.goal_node, -1);

        let mut discs = Corridor::discs(n);
        let mut raised = Search::with_limits(Limits { nodes: 256, open: 256 });
        assert!(crate::path::block_on(raised.run(&mut Corridor, &mut discs, &corridor_run(n))));
        assert!(raised.found && !raised.full_nodes && !raised.full_open);
        assert_eq!(raised.nodes.nodes.len(), n + 2);
        let goal = raised.nodes.nodes[raised.goal_node as usize];
        assert_eq!((goal.pos, goal.aux), (Corridor::goal(n), 7));
        // The chain from the goal back to the root passes every disc's node.
        let (mut at, mut chain) = (raised.goal_node, 0);
        while at != -1 {
            chain += 1;
            at = raised.nodes.nodes[at as usize].parent;
        }
        assert_eq!(chain, n + 2);
    }

    #[test]
    fn a_short_corridor_is_the_same_search_at_either_limits() {
        let n = 10;
        let run = |limits: Limits| {
            let mut discs = Corridor::discs(n);
            let mut s = Search::with_limits(limits);
            let found = crate::path::block_on(s.run(&mut Corridor, &mut discs, &corridor_run(n)));
            (found, s.goal_node, s.nodes.nodes)
        };
        assert_eq!(run(Limits::RETAIL), run(Limits { nodes: 256, open: 256 }));
    }

    #[test]
    fn a_full_open_list_drops_the_push_and_says_so() {
        let mut s = Search::with_limits(Limits { nodes: 4, open: 1 });
        s.goal = [10.0, 0.0];
        s.add_node(false, [0.0, 0.0], 0, -1, -1, 0.0, -1);
        assert!(!s.full_open);
        assert_eq!(s.add_node(false, [1.0, 0.0], 0, -1, -1, 1.0, 0), 1);
        assert!(s.full_open && !s.full_nodes);
        assert_eq!((s.open.open.len(), s.peak_open), (1, 1));
    }

    #[test]
    fn the_counters_take_each_search_and_each_full_block() {
        let n = 70;
        let before = crate::stats::path_search();
        let mut discs = Corridor::discs(n);
        let mut retail = Search::with_limits(Limits::RETAIL);
        crate::path::block_on(retail.run(&mut Corridor, &mut discs, &corridor_run(n)));
        let mut discs = Corridor::discs(n);
        let mut raised = Search::with_limits(Limits { nodes: 256, open: 256 });
        crate::path::block_on(raised.run(&mut Corridor, &mut discs, &corridor_run(n)));
        // Other tests search at the same time: the counts grow by at least these.
        let after = crate::stats::path_search();
        assert!(after.searches >= before.searches + 2);
        assert!(after.full_nodes > before.full_nodes);
        assert!(after.past_retail_nodes > before.past_retail_nodes);
    }

    /// A sweep that finds nothing to the end of its reach, and a trace that walks the whole way.
    struct Free;

    impl Cut for Free {
        async fn sweep(&mut self, call: &Sweep<'_>) -> SweepOut {
            SweepOut { tag: call.to, ..SweepOut::miss(call.reach) }
        }

        async fn trace(&mut self, call: &Trace) -> TraceOut {
            TraceOut {
                point: [
                    call.origin[0] + call.dir[0] * call.length,
                    call.origin[1] + call.dir[1] * call.length,
                ],
                aux: call.aux,
            }
        }
    }

    fn start(goal: [f32; 2]) -> Start {
        Start { mode: 0, bsp: 0, margin: 0.5, from: [0.0, 0.0], from_tag: 9, goal, goal_tag: 7, strict: 0 }
    }

    #[test]
    fn a_node_looks_at_the_goal() {
        let mut s = Search::default();
        s.goal = [10.0, 0.0];
        let n = s.add_node(false, [0.0, 0.0], 5, -1, -1, 2.0, -1);
        assert_eq!(n, 0);
        let node = s.nodes.nodes[0];
        assert_eq!((node.dir, node.to_goal, node.cost), ([1.0, 0.0], 10.0, 12.0));
        assert_eq!(s.open.open, vec![0]);
    }

    #[test]
    fn a_goal_under_the_close_distance_keeps_the_raw_difference() {
        let mut s = Search::default();
        s.goal = [0.00005, 0.0];
        s.add_node(false, [0.0, 0.0], 0, -1, -1, 0.0, -1);
        let node = s.nodes.nodes[0];
        assert_eq!((node.dir, node.to_goal), ([0.00005, 0.0], 0.0));
    }

    #[test]
    fn a_full_block_refuses_a_node() {
        let mut s = Search::with_limits(Limits { nodes: 1, open: 1 });
        assert_eq!(s.add_node(false, [0.0, 0.0], 0, -1, -1, 0.0, -1), 0);
        assert_eq!(s.add_node(false, [1.0, 0.0], 0, -1, -1, 0.0, 0), -1);
        assert_eq!(s.nodes.nodes.len(), 1);
    }

    #[test]
    fn an_ancestor_of_the_other_side_in_the_same_sector_refuses_a_node() {
        let mut s = Search::default();
        s.goal = [10.0, 0.0];
        s.add_node(false, [0.0, 0.0], 0, 3, -1, 0.0, -1);
        assert_eq!(s.add_node(true, [1.0, 0.0], 0, 3, -1, 1.0, 0), -1);
        assert_eq!(s.add_node(false, [1.0, 0.0], 0, 3, -1, 1.0, 0), 1);
    }

    #[test]
    fn a_node_farther_from_the_goal_than_an_ancestor_in_the_goal_sector_is_refused() {
        let mut s = Search::default();
        s.goal = [10.0, 0.0];
        s.goal_sector = 3;
        s.add_node(false, [5.0, 0.0], 0, 3, -1, 0.0, -1);
        assert_eq!(s.add_node(false, [0.0, 0.0], 0, 3, -1, 5.0, 0), -1);
        assert_eq!(s.add_node(false, [8.0, 0.0], 0, 3, -1, 3.0, 0), 1);
    }

    #[test]
    fn a_node_in_another_sector_than_its_parent_in_the_goal_sector_is_the_best_and_takes_the_slot() {
        let mut s = Search::default();
        s.goal = [10.0, 0.0];
        s.goal_sector = 3;
        s.add_node(false, [0.0, 0.0], 0, 2, -1, 0.0, -1);
        let n = s.add_node(true, [6.0, 0.0], 0, 3, -1, 6.0, 0);
        assert_eq!(n, 1);
        assert_eq!((s.best_node, s.best_cost), (1, 4.0));
        assert_eq!(s.nodes.nodes[0].children, [-1, 1]);
    }

    #[test]
    fn start_marks_the_discs_near_the_goal_and_adds_the_root() {
        let mut discs = [
            Disc { x: 20.0, y: 0.0, radius: 1.0, sector: 4, ..Disc::default() },
            Disc { x: 0.0, y: 50.0, radius: 1.0, sector: 5, ..Disc::default() },
        ];
        let mut s = Search::default();
        s.start(&mut discs, &start([20.5, 0.0]));
        assert_eq!(s.goal_sector, 4);
        assert_eq!((discs[0].flags & 2, discs[1].flags & 2), (2, 0));
        assert_eq!(s.nodes.nodes.len(), 1);
        assert_eq!((s.nodes.nodes[0].aux, s.best_cost), (9, FAR));
        assert_eq!(s.open.open, vec![0]);
    }

    #[test]
    fn expanding_a_disc_makes_a_node_per_tangent() {
        let mut discs = [Disc { x: 10.0, y: 0.0, radius: 1.0, sector: 3, ..Disc::default() }];
        let mut s = Search::default();
        s.start(&mut discs, &Start { margin: 0.0, ..start([20.0, 0.0]) });
        let made = crate::path::block_on(s.expand(&mut Free, &discs, 0, 0, 0));
        assert_eq!(made, 2);
        assert_eq!(s.nodes.nodes.len(), 3);
        let (a, b) = (s.nodes.nodes[1], s.nodes.nodes[2]);
        assert_eq!((a.side, b.side, a.parent, b.parent, a.sector, a.disc), (false, true, 0, 0, 3, 0));
        assert!(a.cost > 0.0 && a.pos[0] > 4.0);
    }

    #[test]
    fn a_free_sweep_to_the_goal_ends_the_search() {
        let mut discs: [Disc; 0] = [];
        let mut s = Search::default();
        let run = Run {
            world: 0,
            limit: 0.0,
            mode: 0,
            margin: 0.5,
            from: [0.0, 0.0],
            from_tag: 9,
            goal: [10.0, 0.0],
            goal_tag: 7,
            finishing: false,
            strict: 0,
            bsp: 0,
        };
        assert!(crate::path::block_on(s.run(&mut Free, &mut discs, &run)));
        assert!(s.found);
        let goal = s.nodes.nodes[s.goal_node as usize];
        assert_eq!((goal.pos, goal.parent, goal.aux), ([10.0, 0.0], 0, 7));
        assert_eq!(goal.cost, 10.0);
        assert_eq!(s.nodes.nodes[0].limit, 1);
    }

    #[test]
    fn an_empty_open_list_stops_the_steps() {
        let mut s = Search::default();
        assert!(!crate::path::block_on(s.step(&mut Free, &[], 0, false)));
    }

    #[test]
    fn with_no_goal_and_no_best_node_the_search_fails() {
        struct Blocked;
        impl Cut for Blocked {
            async fn sweep(&mut self, call: &Sweep<'_>) -> SweepOut {
                SweepOut { cost: 1.0, tag: 0, ..SweepOut::miss(call.reach) }
            }
            async fn trace(&mut self, call: &Trace) -> TraceOut {
                TraceOut { point: call.origin, aux: 0 }
            }
        }
        let mut discs: [Disc; 0] = [];
        let mut s = Search::default();
        let run = Run {
            world: 0,
            limit: 0.0,
            mode: 0,
            margin: 0.5,
            from: [0.0, 0.0],
            from_tag: 9,
            goal: [10.0, 0.0],
            goal_tag: 7,
            finishing: true,
            strict: 0,
            bsp: 0,
        };
        assert!(!crate::path::block_on(s.run(&mut Blocked, &mut discs, &run)));
        assert!(!s.found);
        assert!(s.nodes.nodes[0].closed);
    }
}
