//! The route search of an actor's path request (lane 3): `2c41b0`
//! (docs/engine/sim-ai/ai-port-plan.md, "Lane 3"; the region is described in [`super::search`]).
//!
//! `2c41b0` turns a list of segments (retail's 28-byte records of a point, a tag and a sector) into
//! the waypoints of a route. A segment that is already a waypoint (its first word is not -1) is copied.
//! A segment marked -1 is planned from the point the previous one ended at:
//!
//! ```text
//! the request ──> the discs around the way (2c0d60), moved into the segment's sector (210690)
//!                 plus the request's own disc, then refined (2c1fb0)
//!             ──> the search block of super::block over them (2c4030), and when it fails
//!                 either a strict retry or one from the previous segment's point (by_link)
//!             ──> the goal node's chain of parents, copied in start-to-goal order
//!             ──> a report of the first disc the new legs cross (26ccb0): the disc's tag and a code
//! ```
//!
//! Retail keeps the discs and the search block of each segment either on its stack or, when the request
//! has a cache (`+0x50`), in the cache's slot for the segment (`+0x147b4` and `+0x15be4`, four slots).
//! [`Scratch`] is that cache. The numbers retail fixes (4 waypoints out, 64 in a chain, 64 discs) are
//! [`RouteLimits`] (docs/engine/sim-rewrite.md, section 1 "Headroom").
//!
//! The calls to `2104b0`, `210690`, `2c0d60` and `2c1fb0` are the [`RouteCut`] trait; `26ccb0` and
//! `26c590` are [`Cut`]; the normalise `30bf0` is [`fp::normalise3`].
//!
//! A buffer retail leaves unwritten on a path (a transform's destination when the callee refuses, a
//! waypoint's two pad words) is zero here.

use super::block::{Cut, Limits, Run, Search, Sweep, root_of_squares};
use super::search::{CLOSE_BITS, Disc};
use crate::fp::{self, X87};

/// `[0x45dc10]`: `4.0`, the reach `2c0d60` builds discs for.
const REACH: f32 = 4.0;
/// `[0x45dc08]`: `20.0`, the reach when the actor has an order (`+0x26c` is not -1).
const REACH_ORDERED: f32 = 20.0;
/// `[0x45dc5c]`: `0.2`, the least clearance.
const LEAST_CLEARANCE: f32 = 0.2;
/// `[0x45dc20]`: `0.25`, how much the last leg of the last segment is shortened before it is swept.
const LAST_LEG_TRIM: f32 = 0.25;
/// `[0x45dbc0]`: `1.0`.
const FULL: f32 = 1.0;

/// A waypoint, and a segment of the input: retail's 28-byte record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Waypoint {
    /// `+0`: -1 for a segment that is yet to be planned, and for the waypoints it makes.
    pub flags: i16,
    /// `+2`.
    pub kind: i16,
    /// `+4`: the tag word the sweeps carry.
    pub tag: u32,
    /// `+8`.
    pub extra: i16,
    /// `+0xc`, `+0x10`, `+0x14`.
    pub point: [f32; 3],
    /// `+0x18`: the sector.
    pub sector: i16,
}

/// A set of discs with its header: retail's `0xc` bytes and up to 64 elements of 20.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscSet {
    /// `+0` (cleared by `2c1fb0`).
    pub kind: u16,
    /// `+4`: how many discs have flag bit 0.
    pub counted_a: i16,
    /// `+6`: how many have flag bit 3.
    pub counted_b: i16,
    /// `+2` is the length.
    pub items: Vec<Disc>,
}

impl DiscSet {
    /// The five header words zeroed, as `2c41b0` does before `2c0d60` fills a set.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// One segment's slot of the request's cache.
#[derive(Clone, Debug, Default)]
pub struct Slot {
    pub discs: DiscSet,
    pub search: Search,
}

/// The request's cache (`+0x50`): a frozen flag (`+0x147b0`), a count of searches (`+0x147b2`, cleared
/// at the start of a route and counted per planned segment while not frozen) and one slot per segment.
#[derive(Clone, Debug, Default)]
pub struct Scratch {
    pub frozen: bool,
    pub searches: u16,
    pub slots: Vec<Slot>,
}

/// The request's disc: a centre, a tag and a radius (`+0x2c`, `+0x38`, `+0x3c`), used when its two flag
/// bytes (`+0x28`, `+0x44`) are set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extra {
    pub centre: [f32; 3],
    pub tag: u32,
    pub radius: f32,
}

/// The fields of the actor's path request (the `a2` of `2c41b0`) the route search reads.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// `+0`: the clearance (at least `0.2` is used).
    pub clearance: f32,
    /// `+4`: a byte kept in every search block.
    pub mode: u8,
    /// `+8`, `+0xc`: two words given to `2c0d60`.
    pub args: [u32; 2],
    /// `+0x14`: where the route starts.
    pub start: [f32; 3],
    /// `+0x24`: the start's tag.
    pub start_tag: u32,
    pub extra: Option<Extra>,
    /// `+0x6c`: how far a search may project its best node to the goal.
    pub limit: f32,
    /// `+0x8c`: the word every sweep gets.
    pub env: u32,
    /// `+0x140b8`, `+0x140bc`: the actor's movement flags.
    pub movement: [u32; 2],
    /// The guest address of `+0x140b8`, which `2c0d60` takes by pointer (0 when the request is not in guest memory).
    pub movement_at: u32,
    pub scratch: Option<Scratch>,
}

/// The fields of the actor (`[ACTORS+0x44] + index * 0x888`) the route search reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Actor {
    /// `+0x26c`: -1 for none.
    pub field_26c: u32,
    /// `+0x86`.
    pub word_86: i16,
    /// `+0x290`: a vector `2c0d60` gets.
    pub vector_290: [f32; 3],
    /// The guest address of `+0x290`, which `2c0d60` takes by pointer in `ecx`.
    pub vector_at: u32,
}

/// The globals the movement flags read: `[0x46eedc]`'s words at `+4` and `+8`, `[0x46f348]`,
/// `[0x4ee4ec]` and `[0x557c40]`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Globals {
    pub g46eedc_4: u32,
    pub g46eedc_8: u32,
    pub g46f348: u32,
    pub g4ee4ec: u32,
    pub g557c40: u32,
}

/// What retail fixes in `2c41b0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteLimits {
    /// How many waypoints the caller's buffer holds (`cmp word [a6], 4`).
    pub waypoints: usize,
    /// How many nodes of a chain are collected on the stack (`cmp dx, 0x40`).
    pub chain: usize,
    /// How many discs a set holds (`cmp cx, 0x40`).
    pub discs: usize,
    /// The search blocks'.
    pub search: Limits,
}

impl RouteLimits {
    pub const RETAIL: Self = Self { waypoints: 4, chain: 64, discs: 64, search: Limits::RETAIL };

    /// The route search's counts of the store's limits: the waypoints are `path_waypoints`, the
    /// search block's are [`Limits::of`], and the chain holds as many as the block (a chain is the
    /// goal node's ancestors, so at retail's 64 it never fills). The discs stay retail's 64.
    pub fn of(l: &crate::Limits) -> Self {
        let search = Limits::of(l);
        Self { waypoints: l.path_waypoints, chain: search.nodes, discs: Self::RETAIL.discs, search }
    }
}

/// The arguments of `2c41b0` other than the request, the segments and the outputs.
#[derive(Clone, Copy, Debug)]
pub struct Context {
    /// Stack 1: the actor's handle, -1 for none (given to `2c0d60`).
    pub handle: u32,
    /// The actor the handle names.
    pub actor: Option<Actor>,
    /// Stack 5 (byte): when set a failed search is retried from the previous segment's point, with the
    /// discs of the sector it ended in marked; when clear it is retried strictly.
    pub by_link: bool,
    /// `[0x4e0348]`.
    pub bsp: u32,
    pub globals: Globals,
    pub limits: RouteLimits,
}

/// The outputs of `2c41b0`.
#[derive(Clone, Debug)]
pub struct Route {
    /// Stack 6 and 7: the count and the buffer.
    pub waypoints: Vec<Waypoint>,
    /// Stack 8: the byte that is read at the start and cleared when the route is full.
    pub keep: bool,
    /// Stack 9: the tag of the first disc a new leg crosses; `None` is a null pointer, and a pointer is
    /// set to -1 first.
    pub blocker: Option<u32>,
    /// Stack 10: the code of that disc's flags (1 to 7), left alone when it has none.
    pub code: u16,
    /// Stack 11: set to 0 first, and to 1 when the last segment's search fails with a disc near the goal.
    pub near: Option<bool>,
}

/// What `2c0d60` takes (ten stack words and `ecx`), in the order of its callers' pushes.
pub struct BuildDiscs<'a> {
    /// Word 1: the actor's handle.
    pub handle: u32,
    /// Word 2: the movement flags built from the actor and the request.
    pub flags: u32,
    /// Word 3: the request's movement words, and where they are in guest memory (the pointer).
    pub movement: [u32; 2],
    pub movement_at: u32,
    /// Word 4: the set the search uses (header zeroed).
    pub discs: &'a mut DiscSet,
    /// Word 5: the set the report uses (header zeroed).
    pub report: &'a mut DiscSet,
    /// Word 6: the start, moved to the segment's sector by `2104b0` when that finds one.
    pub point: [f32; 3],
    /// Word 7: the reach, 4.0 or 20.0.
    pub reach: f32,
    /// Word 8: the unit vector from the start to the segment's point.
    pub aim: [f32; 3],
    /// Words 9 and 10: the request's `+8` and `+0xc`.
    pub args: [u32; 2],
    /// `ecx`: the actor's vector, or none.
    pub actor: Option<[f32; 3]>,
    /// Where `actor`'s vector is in guest memory.
    pub actor_at: u32,
}

/// The calls `2c41b0` makes outside the island besides [`Cut`]'s.
#[allow(async_fn_in_trait)]
pub trait RouteCut: Cut {
    /// `2104b0` (`eax` a sector, `edi` a vector out, stack: a point): the point moved into the sector,
    /// or none.
    async fn project(&mut self, sector: i16, from: [f32; 3]) -> Option<[f32; 3]>;
    /// `210690` (`eax` a sector, `ecx` the vector, `ebx` the output; `dst` is what the output held):
    /// the vector in the sector's frame.
    async fn transform(&mut self, sector: i16, src: [f32; 3], dst: [f32; 3]) -> [f32; 3];
    /// `2c0d60`.
    async fn build_discs(&mut self, call: &mut BuildDiscs<'_>);
    /// `2c1fb0` (`esi` the set, stack: the margin).
    async fn refine(&mut self, discs: &mut DiscSet, margin: f32);
}

/// The movement flags `2c0d60` gets: 0 without an actor, 1 when its `+0x26c` is set, else 3, or the
/// bits of its movement words when its `+0x86` is at least 3 or `by_link` is set.
fn movement_flags(ctx: &Context, req: &Request) -> u32 {
    let Some(actor) = ctx.actor else {
        return 0;
    };
    if actor.field_26c != u32::MAX {
        return 1;
    }
    if !(actor.word_86 >= 3) && !ctx.by_link {
        return 3;
    }
    let (word, more) = (req.movement[0], req.movement[1]);
    let mut flags = 7;
    if word & 8 != 0 && more & 3 != 0 {
        flags = 0xf;
    }
    if word & 0x10 != 0 && more & 0xe0 != 0 {
        flags |= 0x10;
    }
    if word & 0x20 != 0 && (more >> 8) & 0x18 != 0 {
        flags |= 0x20;
    }
    if ctx.by_link {
        let g = &ctx.globals;
        if g.g46eedc_8 != g.g46f348 && (g.g46eedc_4 & g.g4ee4ec) == g.g4ee4ec && (g.g557c40 >> 9) & 1 != 0 {
            flags |= 0x40;
        }
    }
    flags
}

/// The code `2c41b0` leaves for the flags of the disc a leg crosses: the first of bit 4 (2), bit 6 (3),
/// bit 5 (1), bit 8 (4), bit 7 (5), bit 3 (6), bit 9 (7).
pub fn blocker_code(flags: u16) -> Option<u16> {
    [(0x10, 2), (0x40, 3), (0x20, 1), (0x100, 4), (0x80, 5), (0x8, 6), (0x200, 7)]
        .into_iter()
        .find(|&(bit, _)| flags & bit != 0)
        .map(|(_, code)| code)
}

/// What the loop over the segments carries from one to the next.
struct Walk {
    /// `[esp+0x5c]`: where the last segment ended.
    cursor: [f32; 3],
    /// `[esp+0x18]`: its tag.
    tag: u32,
    /// `[esp+0x68]`: how many waypoints there were before the segment.
    before: usize,
    /// Whether the segment built its discs (the cache counts them).
    built: bool,
}

/// What a segment leaves the loop to do.
enum Flow {
    Next,
    Return(bool),
}

/// The values of a call that do not change from one segment to the next.
struct Plan<'a> {
    ctx: &'a Context,
    req: &'a Request,
    segments: &'a [Waypoint],
    clearance: f32,
    reach: f32,
    flags: u32,
    keep: bool,
}

/// `2c41b0` (stack: the actor's handle, the request, the number of segments, the segments, the
/// `by_link` byte, the waypoint count, the waypoints, the `keep` byte, the blocker, its code and the
/// near flag; the answer in `al`): plans the segments one after the other. Gives false when a segment
/// cannot be planned (and sets `near` when that is the last one and a disc by the goal was marked), true
/// when the segments are done or the waypoint buffer is full (then `keep` is cleared).
///
/// The clearance is the request's, at least `0.2`; the reach is 20 when the actor's `+0x26c` is set,
/// else 4. A segment is planned by a [`Search`] over its discs, which is retried and chained as
/// described above; the waypoints of its chain are marked -1 and carry the node's tag and the
/// segment's `z` and sector. When the caller asked for the blocker (the first segment to leave it at -1)
/// the discs of the sector the search ended in are copied to the report set, and the new legs are swept
/// against it, shortened by `0.25` on the last waypoint of the last segment when `keep` is set, until
/// one crosses a disc.
pub async fn plan<C: RouteCut>(
    cx: &mut C,
    ctx: &Context,
    req: &mut Request,
    segments: &[Waypoint],
    route: &mut Route,
) -> bool {
    let mut scratch = req.scratch.take();
    let result = plan_with(cx, ctx, req, segments, route, &mut scratch).await;
    req.scratch = scratch;
    result
}

async fn plan_with<C: RouteCut>(
    cx: &mut C,
    ctx: &Context,
    req: &Request,
    segments: &[Waypoint],
    route: &mut Route,
    scratch: &mut Option<Scratch>,
) -> bool {
    let reach = match ctx.actor {
        Some(a) if a.field_26c != u32::MAX => REACH_ORDERED,
        _ => REACH,
    };
    if let Some(blocker) = route.blocker.as_mut() {
        *blocker = u32::MAX;
    }
    if let Some(s) = scratch.as_mut() {
        if !s.frozen {
            s.searches = 0;
        }
    }
    if let Some(near) = route.near.as_mut() {
        *near = false;
    }
    let p = Plan {
        ctx,
        req,
        segments,
        clearance: if req.clearance > LEAST_CLEARANCE { req.clearance } else { LEAST_CLEARANCE },
        reach,
        flags: movement_flags(ctx, req),
        keep: route.keep,
    };
    let mut walk = Walk { cursor: [0.0; 3], tag: 0, before: 0, built: false };
    for i in 0..segments.len() {
        walk.built = false;
        // The segment's cached discs and search block, or fresh ones.
        let (mut discs, mut search) = match scratch.as_mut() {
            Some(s) if segments[i].flags == -1 => {
                while s.slots.len() <= i {
                    s.slots.push(Slot {
                        discs: DiscSet::default(),
                        search: Search::with_limits(ctx.limits.search),
                    });
                }
                (std::mem::take(&mut s.slots[i].discs), std::mem::take(&mut s.slots[i].search))
            }
            _ => (DiscSet::default(), Search::with_limits(ctx.limits.search)),
        };
        let flow = leg(cx, &p, i, route, &mut walk, &mut discs, &mut search).await;
        if let Some(s) = scratch.as_mut() {
            if segments[i].flags == -1 {
                s.slots[i] = Slot { discs, search };
            }
            if walk.built && !s.frozen {
                s.searches = s.searches.wrapping_add(1);
            }
        }
        match flow {
            Flow::Next => {}
            Flow::Return(answer) => return answer,
        }
    }
    true
}

/// The `x87` rounding of a stored difference: `fld a; fsub b; fstp dword`.
fn stored_difference(x: &X87, a: f32, b: f32) -> f32 {
    f32::from_bits(x.store32(x.sub(fp::ld(x, a), fp::ld(x, b))))
}

/// One pass of `2c41b0`'s loop, for segment `i`.
async fn leg<C: RouteCut>(
    cx: &mut C,
    p: &Plan<'_>,
    i: usize,
    route: &mut Route,
    walk: &mut Walk,
    discs: &mut DiscSet,
    search: &mut Search,
) -> Flow {
    let (ctx, req) = (p.ctx, p.req);
    let seg = p.segments[i];
    let last = i + 1 == p.segments.len();
    let finishing = last && p.keep;
    if route.waypoints.len() >= ctx.limits.waypoints {
        route.keep = false;
        return Flow::Return(true);
    }
    let (cursor, cursor_tag) = if i > 0 { (walk.cursor, walk.tag) } else { (req.start, req.start_tag) };
    let mut tag = seg.tag;
    let mut link = -1i32;
    let mut report = DiscSet::default();
    let mut from = cursor;
    let mut from_tag = cursor_tag;

    if seg.flags == -1 {
        walk.built = true;
        let sector = seg.sector;
        let mut aim = [seg.point[0] - cursor[0], seg.point[1] - cursor[1], seg.point[2] - cursor[2]];
        fp::normalise3(&mut aim);
        let point = cx.project(sector, cursor).await.unwrap_or(cursor);
        discs.clear();
        report.clear();
        cx.build_discs(&mut BuildDiscs {
            handle: ctx.handle,
            flags: p.flags,
            movement: req.movement,
            movement_at: req.movement_at,
            discs: &mut *discs,
            report: &mut report,
            point,
            reach: p.reach,
            aim,
            args: req.args,
            actor: ctx.actor.map(|a| a.vector_290),
            actor_at: ctx.actor.map_or(0, |a| a.vector_at),
        })
        .await;
        for set in [&mut *discs, &mut report] {
            for d in set.items.iter_mut() {
                let moved = cx.transform(sector, [d.x, d.y, 0.0], [d.x, d.y, 0.0]).await;
                d.x = moved[0];
                d.y = moved[1];
            }
        }
        if let Some(extra) = req.extra {
            let moved = cx.transform(sector, extra.centre, [0.0; 3]).await;
            if discs.items.len() != ctx.limits.discs {
                discs.items.push(Disc {
                    flags: 1,
                    sector: -1,
                    tag: extra.tag,
                    x: moved[0],
                    y: moved[1],
                    radius: extra.radius,
                });
                discs.counted_a += 1;
            }
        }
        cx.refine(discs, p.clearance).await;
    }

    if seg.flags != -1 || discs.items.is_empty() {
        // The segment is a waypoint already, or has no disc to plan around: it is copied.
        route.waypoints.push(seg);
        walk.cursor = seg.point;
        tag = seg.tag;
    } else {
        let goal = [seg.point[0], seg.point[1]];
        let run = |strict: u8, from: [f32; 3], from_tag: u32| Run {
            world: req.env,
            limit: req.limit,
            mode: req.mode,
            margin: p.clearance,
            from: [from[0], from[1]],
            from_tag,
            goal,
            goal_tag: seg.tag,
            finishing,
            strict,
            bsp: ctx.bsp,
        };
        let mut found = search.run(cx, &mut discs.items, &run(0, from, from_tag)).await;
        if !found {
            if !ctx.by_link {
                if !(discs.counted_a > 0) {
                    return fail(route, discs, last);
                }
                found = search.run(cx, &mut discs.items, &run(1, from, from_tag)).await;
            } else {
                let result = search.nodes.result;
                let linked = discs.counted_b > 0 && result != -1;
                if !linked && !(discs.counted_a > 0) {
                    return fail(route, discs, last);
                }
                for d in discs.items.iter_mut() {
                    if d.sector == result && d.flags & 8 != 0 {
                        d.flags |= 1;
                    } else {
                        d.flags &= !1;
                    }
                }
                link = i32::from(result);
                if i > 0 {
                    from = p.segments[i - 1].point;
                    from_tag = p.segments[i - 1].tag;
                }
                found = search.run(cx, &mut discs.items, &run(1, from, from_tag)).await;
            }
            if !found {
                return fail(route, discs, last);
            }
        }

        // The goal node's chain of parents, from the goal back to the root's child.
        if search.found {
            walk.cursor = seg.point;
        } else {
            let g = search.nodes.nodes[search.goal_node as usize];
            walk.cursor = [g.pos[0], g.pos[1], seg.point[2]];
            tag = g.aux;
        }
        let mut chain: Vec<Waypoint> = Vec::new();
        let mut overflow = false;
        if search.goal_node != 0 {
            let mut at = search.goal_node;
            loop {
                let n = search.nodes.nodes[at as usize];
                chain.push(Waypoint {
                    flags: -1,
                    kind: 0,
                    tag: n.aux,
                    extra: -1,
                    point: [n.pos[0], n.pos[1], seg.point[2]],
                    sector: seg.sector,
                });
                if chain.len() >= ctx.limits.chain {
                    overflow = true;
                    break;
                }
                if n.parent == 0 {
                    break;
                }
                at = n.parent;
            }
        }
        for w in chain.iter().rev() {
            if route.waypoints.len() >= ctx.limits.waypoints {
                overflow = true;
                break;
            }
            route.waypoints.push(*w);
        }
        if overflow {
            route.keep = false;
            return Flow::Return(true);
        }
    }
    walk.tag = tag;

    if seg.flags == -1 && route.blocker == Some(u32::MAX) {
        report_blocker(cx, p, route, discs, &mut report, link, finishing, walk.before).await;
    }
    walk.before = route.waypoints.len();
    Flow::Next
}

/// `4d14`: the segment cannot be planned. The last one tells the caller whether a disc by its goal was
/// marked.
fn fail(route: &mut Route, discs: &DiscSet, last: bool) -> Flow {
    if last {
        for d in &discs.items {
            if d.flags & 2 != 0 {
                if let Some(near) = route.near.as_mut() {
                    *near = true;
                }
            }
        }
    }
    Flow::Return(false)
}

/// `49de` to `4cc5`: copies the discs of the sector the search ended in to `report` (when it ended
/// in one), then sweeps each new leg (from waypoint `before` on) against `report`; the first disc
/// a leg crosses gives the route's blocker and code.
async fn report_blocker<C: RouteCut>(
    cx: &mut C,
    p: &Plan<'_>,
    route: &mut Route,
    discs: &DiscSet,
    report: &mut DiscSet,
    link: i32,
    finishing: bool,
    before: usize,
) {
    let (ctx, req) = (p.ctx, p.req);
    if report.items.is_empty() && link == -1 {
        return;
    }
    if link != -1 {
        for d in &discs.items {
            if i32::from(d.sector) == link && report.items.len() != ctx.limits.discs {
                report.items.push(Disc { sector: -1, ..*d });
                if d.flags & 1 != 0 {
                    report.counted_a += 1;
                }
                if d.flags & 8 != 0 {
                    report.counted_b += 1;
                }
            }
        }
    }
    let mut j = before;
    while j < route.waypoints.len() {
        let x = fp::x87();
        let w = route.waypoints[j];
        if w.flags == -1 {
            let (c, c_tag) = if j == 0 {
                (req.start, req.start_tag)
            } else {
                (route.waypoints[j - 1].point, route.waypoints[j - 1].tag)
            };
            let dx = stored_difference(&x, w.point[0], c[0]);
            let dy = stored_difference(&x, w.point[1], c[1]);
            let root = root_of_squares(&x, dx, dy);
            let length = f32::from_bits(x.store32(root));
            let close = fp::above(&x, fp::ld(&x, f32::from_bits(CLOSE_BITS)), x.abs(root));
            let (dir, mut reach) = if close {
                ([dx, dy], 0.0f32)
            } else {
                let inverse = FULL / length;
                ([dx * inverse, dy * inverse], length)
            };
            if finishing && j + 1 == route.waypoints.len() {
                reach -= LAST_LEG_TRIM;
            }
            if reach > 0.0 {
                let out = cx.sweep(&Sweep {
                    world: req.env,
                    discs: &report.items,
                    from: -1,
                    origin: [c[0], c[1]],
                    aux: c_tag,
                    to: u32::MAX,
                    dir,
                    margin: p.clearance,
                    reach,
                    flag_a: true,
                    flag_b: false,
                    strict: 0,
                })
                .await;
                if out.hit >= 0 && (out.hit as usize) < report.items.len() {
                    let d = report.items[out.hit as usize];
                    route.blocker = Some(d.tag);
                    if let Some(code) = blocker_code(d.flags) {
                        route.code = code;
                    }
                    return;
                }
            }
        }
        j += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::super::block::{SweepOut, Trace, TraceOut};
    use super::*;

    /// Discs far from the way; a sweep that finds nothing; a trace that walks the whole way.
    #[derive(Default)]
    struct World {
        discs: Vec<Disc>,
    }

    impl Cut for World {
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

    impl RouteCut for World {
        async fn project(&mut self, _sector: i16, _from: [f32; 3]) -> Option<[f32; 3]> {
            None
        }

        async fn transform(&mut self, _sector: i16, src: [f32; 3], _dst: [f32; 3]) -> [f32; 3] {
            src
        }

        async fn build_discs(&mut self, call: &mut BuildDiscs<'_>) {
            call.discs.items = self.discs.clone();
        }

        async fn refine(&mut self, _discs: &mut DiscSet, _margin: f32) {}
    }

    fn ctx() -> Context {
        Context {
            handle: u32::MAX,
            actor: None,
            by_link: false,
            bsp: 0,
            globals: Globals::default(),
            limits: RouteLimits::RETAIL,
        }
    }

    fn route() -> Route {
        Route { waypoints: Vec::new(), keep: false, blocker: None, code: 0, near: None }
    }

    fn planned(tag: u32, point: [f32; 3]) -> Waypoint {
        Waypoint { flags: -1, kind: 0, tag, extra: 0, point, sector: 3 }
    }

    #[test]
    fn the_codes_of_a_disc_s_flags_are_taken_in_retail_s_order() {
        assert_eq!(blocker_code(0x10 | 0x40), Some(2));
        assert_eq!(blocker_code(0x40 | 0x20), Some(3));
        assert_eq!(blocker_code(0x20), Some(1));
        assert_eq!(blocker_code(0x100), Some(4));
        assert_eq!(blocker_code(0x80), Some(5));
        assert_eq!(blocker_code(0x8), Some(6));
        assert_eq!(blocker_code(0x200), Some(7));
        assert_eq!(blocker_code(0x1), None);
    }

    #[test]
    fn the_movement_flags_follow_the_actor() {
        let mut req = Request::default();
        let mut c = ctx();
        assert_eq!(movement_flags(&c, &req), 0);
        c.actor = Some(Actor { field_26c: 5, ..Actor::default() });
        assert_eq!(movement_flags(&c, &req), 1);
        c.actor = Some(Actor { field_26c: u32::MAX, word_86: 2, ..Actor::default() });
        assert_eq!(movement_flags(&c, &req), 3);
        c.actor = Some(Actor { field_26c: u32::MAX, word_86: 3, ..Actor::default() });
        req.movement = [0x8 | 0x10 | 0x20, 0x1 | 0x20 | 0x0800];
        assert_eq!(movement_flags(&c, &req), 0xf | 0x10 | 0x20);
        req.movement = [0x8, 0x4];
        assert_eq!(movement_flags(&c, &req), 7);
    }

    #[test]
    fn no_segments_is_a_route() {
        let mut req = Request::default();
        let mut r = route();
        assert!(crate::path::block_on(plan(&mut World::default(), &ctx(), &mut req, &[], &mut r)));
        assert!(r.waypoints.is_empty());
    }

    #[test]
    fn a_waypoint_segment_is_copied_and_a_full_buffer_ends_the_route() {
        let mut req = Request::default();
        let mut r = Route { keep: true, ..route() };
        let mut c = ctx();
        c.limits.waypoints = 1;
        let segments = [
            Waypoint { flags: 0, tag: 4, point: [1.0, 2.0, 3.0], ..Waypoint::default() },
            planned(5, [9.0, 0.0, 0.0]),
        ];
        assert!(crate::path::block_on(plan(&mut World::default(), &c, &mut req, &segments, &mut r)));
        assert_eq!(r.waypoints, vec![segments[0]]);
        assert!(!r.keep);
    }

    #[test]
    fn a_segment_with_no_disc_is_copied_as_it_is() {
        let mut req = Request::default();
        let mut r = route();
        let segments = [planned(5, [9.0, 0.0, 0.0])];
        assert!(crate::path::block_on(plan(&mut World::default(), &ctx(), &mut req, &segments, &mut r)));
        assert_eq!(r.waypoints, segments.to_vec());
    }

    #[test]
    fn a_free_way_is_one_waypoint_at_the_goal() {
        let mut req = Request { clearance: 1.0, ..Request::default() };
        req.scratch = Some(Scratch::default());
        let mut world =
            World { discs: vec![Disc { x: 100.0, y: 100.0, radius: 1.0, sector: 8, ..Disc::default() }] };
        let mut r = route();
        let segments = [planned(5, [10.0, 0.0, 2.0])];
        assert!(crate::path::block_on(plan(&mut world, &ctx(), &mut req, &segments, &mut r)));
        assert_eq!(
            r.waypoints,
            vec![Waypoint { flags: -1, kind: 0, tag: 5, extra: -1, point: [10.0, 0.0, 2.0], sector: 3 }]
        );
        let scratch = req.scratch.expect("the cache is given back");
        assert_eq!((scratch.searches, scratch.slots.len()), (1, 1));
        assert!(scratch.slots[0].search.found);
    }

    impl RouteCut for super::super::block::tests::Corridor {
        async fn project(&mut self, _sector: i16, _from: [f32; 3]) -> Option<[f32; 3]> {
            None
        }

        async fn transform(&mut self, _sector: i16, src: [f32; 3], _dst: [f32; 3]) -> [f32; 3] {
            src
        }

        async fn build_discs(&mut self, call: &mut BuildDiscs<'_>) {
            call.discs.items = Self::discs(70);
        }

        async fn refine(&mut self, _discs: &mut DiscSet, _margin: f32) {}
    }

    #[test]
    fn the_store_limits_give_the_route_its_counts() {
        assert_eq!(RouteLimits::of(&crate::Limits::RETAIL), RouteLimits::RETAIL);
        // The differentials' store is retail's; the game's is the raised one.
        assert_eq!(crate::Ai::new().limits, crate::Limits::RETAIL);
        assert_eq!(crate::Ai::default().limits, crate::Limits::GAME);
        assert_eq!(
            crate::Limits::GAME,
            crate::Limits {
                player_slots: sim_players::PLAYER_CAPACITY,
                perception_per_tick: u32::MAX,
                path_nodes: 512,
                path_open: 512,
                ..crate::Limits::RETAIL
            }
        );
        let game = RouteLimits::of(&crate::Limits::GAME);
        assert_eq!((game.waypoints, game.discs), (4, 64));
        assert_eq!(game.chain, game.search.nodes);
        assert!(game.search.nodes > 64 && game.search.open > 64);
    }

    #[test]
    fn a_route_past_retails_block_fails_at_retail_and_is_found_at_the_games_limits() {
        use super::super::block::tests::Corridor;
        let goal = Corridor::goal(70);
        let segments = [planned(5, [goal[0], goal[1], 0.0])];
        let request = || Request { clearance: 0.5, ..Request::default() };

        let mut r = route();
        let c = Context { limits: RouteLimits::of(&crate::Limits::RETAIL), ..ctx() };
        assert!(!crate::path::block_on(plan(&mut Corridor, &c, &mut request(), &segments, &mut r)));
        assert!(r.waypoints.is_empty());

        let mut r = Route { keep: true, ..route() };
        let c = Context { limits: RouteLimits::of(&crate::Limits::GAME), ..ctx() };
        assert!(crate::path::block_on(plan(&mut Corridor, &c, &mut request(), &segments, &mut r)));
        // The route's first four nodes from the start; the rest is the next request's.
        let xs: Vec<f32> = r.waypoints.iter().map(|w| w.point[0]).collect();
        assert_eq!(xs, vec![3.0, 5.0, 7.0, 9.0]);
        assert!(!r.keep);
    }

    #[test]
    fn the_blocker_is_the_first_disc_a_new_leg_crosses() {
        struct Crossing(World);
        impl Cut for Crossing {
            async fn sweep(&mut self, call: &Sweep<'_>) -> SweepOut {
                if call.flag_a && call.to == u32::MAX && !call.discs.is_empty() {
                    SweepOut { hit: 0, ..SweepOut::miss(call.reach) }
                } else {
                    self.0.sweep(call).await
                }
            }
            async fn trace(&mut self, call: &Trace) -> TraceOut {
                self.0.trace(call).await
            }
        }
        impl RouteCut for Crossing {
            async fn project(&mut self, s: i16, f: [f32; 3]) -> Option<[f32; 3]> {
                self.0.project(s, f).await
            }
            async fn transform(&mut self, s: i16, a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
                self.0.transform(s, a, b).await
            }
            async fn build_discs(&mut self, call: &mut BuildDiscs<'_>) {
                self.0.build_discs(call).await;
                call.report.items = vec![Disc { flags: 0x20, tag: 77, ..Disc::default() }];
            }
            async fn refine(&mut self, d: &mut DiscSet, m: f32) {
                self.0.refine(d, m).await;
            }
        }
        let mut req = Request { clearance: 1.0, ..Request::default() };
        let mut world =
            Crossing(World { discs: vec![Disc { x: 100.0, y: 100.0, radius: 1.0, ..Disc::default() }] });
        let mut r = Route { blocker: Some(0), ..route() };
        let segments = [planned(5, [10.0, 0.0, 2.0])];
        assert!(crate::path::block_on(plan(&mut world, &ctx(), &mut req, &segments, &mut r)));
        assert_eq!((r.blocker, r.code), (Some(77), 1));
    }
}
