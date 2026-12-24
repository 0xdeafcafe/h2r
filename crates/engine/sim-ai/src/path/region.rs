//! The region's binding (lane 3): the cut traits of the route search and its smoothing over the
//! `x::path` wrappers, and the views of the guest's pathfinding element, path state and actor the ports
//! take (docs/engine/sim-ai/ai-port-plan.md, "Lane 3").
//!
//! [`Region`] is the one value that implements [`Gate`], [`Cut`], [`RouteCut`] and [`SmoothCut`]: every
//! method is one guest call, bound by the wrapper that names its address.

use super::block::{Cut, Sweep, SweepOut, Trace, TraceOut};
use super::gm::{actor_at, r16, r32, rf, rv3};
use super::hints::MarkerSource;
use super::obstacles::{self, Scene};
use super::discs;
use super::net::{Gate, Net, NetHint, NetLink, NetSector};
use super::route::{Actor, BuildDiscs, Context, DiscSet, Extra, Globals, Request, RouteCut, RouteLimits};
use super::smooth::{SmoothCut, TraceHit, TraceTo};
use crate::cx::AiCx;
use crate::fp;
use crate::x::obj::{self as xo, Marker};
use crate::x::path as xp;
use crate::x;
use sim_world::Handle;

/// The path state's cache pointer, `+0x50`: a request that has one keeps the route search's discs and blocks in
/// it between calls (a named gap).
pub const STATE_CACHE: u32 = 0x50;

pub struct Region<'c, 'a> {
    pub cx: &'c mut AiCx<'a>,
    /// The pathfinding element `P`: what every sweep and trace is handed.
    pub net: u32,
}

impl Gate for Region<'_, '_> {
    async fn sector_closed(&mut self, sector: u16) -> bool {
        xp::sector_broken(self.cx, self.net, sector).await
    }
}

impl Cut for Region<'_, '_> {
    async fn sweep(&mut self, call: &Sweep<'_>) -> SweepOut {
        xp::pathfinding_test_pill2d(self.cx, call, 0).await.1
    }

    async fn trace(&mut self, call: &Trace) -> TraceOut {
        xp::pathfinding_test_ray2d(self.cx, call).await
    }
}

impl RouteCut for Region<'_, '_> {
    async fn project(&mut self, sector: i16, from: [f32; 3]) -> Option<[f32; 3]> {
        xp::ai_reference_frame_transform_point(self.cx, sector, from).await
    }

    async fn transform(&mut self, sector: i16, src: [f32; 3], dst: [f32; 3]) -> [f32; 3] {
        xp::ai_reference_frame_inverse_transform_point(self.cx, sector, src, dst).await
    }

    async fn build_discs(&mut self, call: &mut BuildDiscs<'_>) {
        obstacles::build_discs(self, call).await;
    }

    async fn refine(&mut self, discs: &mut DiscSet, margin: f32) {
        discs::refine(discs, margin);
    }
}

/// What `2c0d60` reaches: the guest's memory where it is, and the object calls it makes outside the AI.
impl Scene for Region<'_, '_> {
    fn read(&mut self, at: u32, out: &mut [u8]) {
        self.cx.mem_read(at, out);
    }

    async fn visit(&mut self, location: [u32; 2], centre: [f32; 3], radius: f32) -> Vec<u32> {
        xo::objects_in_sphere(self.cx, 1, 0x8c3, location, centre, radius).await
    }

    async fn location(&mut self, point: [f32; 3]) -> [u32; 2] {
        let l = x::coll::scenario_location_from_point(self.cx, point).await;
        [l.leaf, u32::from(l.cluster as u16) | u32::from(l.bsp as u16) << 16]
    }

    async fn position(&mut self, object: u32) -> [f32; 3] {
        xo::object_get_origin(self.cx, object).await
    }

    async fn matrix(&mut self, object: u32) -> [u32; 13] {
        xo::object_get_world_matrix(self.cx, object).await
    }

    async fn prop_reference(&mut self, object: u32, actor: u32) -> u32 {
        x::ai::prop_ref_get_by_object_index(self.cx, object, Handle::from_raw(actor), 0).await
    }

    async fn apart(&mut self, a: i16, b: i16) -> bool {
        x::game::game_team_is_enemy(self.cx, a, b).await
    }
}

/// The hint markers `2c0d60` gathers come from `b8d30` on the guest.
impl MarkerSource for Region<'_, '_> {
    async fn markers(&mut self, object: u32, name: u32, capacity: u32) -> Vec<Marker> {
        self.cx.markers(object, name, capacity).await
    }
}

impl SmoothCut for Region<'_, '_> {
    fn acos(&mut self, x: f32) -> f32 {
        let x87 = fp::x87();
        f32::from_bits(x87.store32(fp::acos(&x87, x)))
    }

    async fn project(&mut self, sector: i16, from: [f32; 3]) -> Option<[f32; 3]> {
        xp::ai_reference_frame_transform_point(self.cx, sector, from).await
    }

    async fn sweep_blocked(&mut self, call: &Sweep<'_>, filter: u32) -> (bool, SweepOut) {
        xp::pathfinding_test_pill2d(self.cx, call, filter).await
    }

    async fn trace_to(&mut self, call: &TraceTo) -> TraceHit {
        xp::pathfinding_test_line_segment2d(self.cx, call).await
    }
}

/// The element's arrays, read from the guest: sectors (+0/+4, 8 bytes), links (+8/+0xc, 16), vertices
/// (+0x28/+0x2c, 12) and hints (+0x38/+0x3c, 20). The records are plain data, so [`Net`] borrows them.
pub struct NetData {
    pub sectors: Vec<NetSector>,
    pub links: Vec<NetLink>,
    pub vertices: Vec<[f32; 3]>,
    pub hints: Vec<NetHint>,
}

impl NetData {
    pub fn read(cx: &mut AiCx<'_>, net: u32) -> Self {
        // One read per array: the element holds thousands of records.
        let block = |cx: &mut AiCx<'_>, count_at: u32, ptr_at: u32, size: usize| -> Vec<u8> {
            let n = r32(cx, count_at) as usize;
            let at = r32(cx, ptr_at);
            let mut b = vec![0u8; n * size];
            if n > 0 {
                cx.mem_read(at, &mut b);
            }
            b
        };
        let u16_ = |b: &[u8], o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let u32_ = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let sectors = block(cx, net, net + 4, 8)
            .chunks_exact(8)
            .map(|c| NetSector { flags: u16_(c, 0), hint: u16_(c, 2) as i16, first_link: u32_(c, 4) })
            .collect();
        let links = block(cx, net + 8, net + 0xc, 16)
            .chunks_exact(16)
            .map(|c| NetLink {
                v1: u16_(c, 0),
                v2: u16_(c, 2),
                flags: u16_(c, 4),
                hint: u16_(c, 6),
                forward: u16_(c, 8),
                reverse: u16_(c, 0xa),
                left: u16_(c, 0xc),
                right: u16_(c, 0xe),
            })
            .collect();
        let vertices = block(cx, net + 0x28, net + 0x2c, 12)
            .chunks_exact(12)
            .map(|c| [f32::from_bits(u32_(c, 0)), f32::from_bits(u32_(c, 4)), f32::from_bits(u32_(c, 8))])
            .collect();
        let hints = block(cx, net + 0x38, net + 0x3c, 20)
            .chunks_exact(20)
            .map(|c| NetHint {
                kind: u16_(c, 0),
                next: u16_(c, 2) as i16,
                link: u32_(c, 4),
                partner: u32_(c, 8),
                ends: [u32_(c, 0xc), u32_(c, 0x10)],
            })
            .collect();
        Self { sectors, links, vertices, hints }
    }

    pub fn net(&self) -> Net<'_> {
        Net { sectors: &self.sectors, links: &self.links, vertices: &self.vertices, hints: &self.hints }
    }
}

/// The request `2c41b0` reads, from the path state `b`. The state's cache (`+0x50`) is a named gap: a request
/// that has one is planned as if it had none.
pub fn request_of(cx: &mut AiCx<'_>, b: u32) -> Request {
    if r32(cx, b + STATE_CACHE) != 0 {
        crate::gap!((), "path request cache", 0x2c41b0u32);
    }
    let extra = (super::gm::r8(cx, b + 0x28) != 0 && super::gm::r8(cx, b + 0x44) != 0)
        .then(|| Extra { centre: rv3(cx, b + 0x2c), tag: r32(cx, b + 0x38), radius: rf(cx, b + 0x3c) });
    Request {
        clearance: rf(cx, b),
        mode: super::gm::r8(cx, b + 4),
        args: [r32(cx, b + 8), r32(cx, b + 0xc)],
        start: rv3(cx, b + 0x14),
        start_tag: r32(cx, b + 0x24),
        extra,
        limit: rf(cx, b + 0x6c),
        env: r32(cx, b + 0x8c),
        movement: [r32(cx, b + 0x140b8), r32(cx, b + 0x140bc)],
        movement_at: b + 0x140b8,
        scratch: None,
    }
}

/// The actor `2c41b0` reads (none for the handle -1) and the arguments that do not change from segment to segment.
pub fn context_of(cx: &mut AiCx<'_>, handle: u32, by_link: bool) -> Context {
    let actor = (handle != u32::MAX).then(|| {
        let a = actor_at(cx, handle);
        Actor { field_26c: r32(cx, a + 0x26c), word_86: r16(cx, a + 0x86) as i16, vector_290: rv3(cx, a + 0x290), vector_at: a + 0x290 }
    });
    let p = r32(cx, 0x0046_eedc);
    let globals = Globals {
        g46eedc_4: r32(cx, p + 4),
        g46eedc_8: r32(cx, p + 8),
        g46f348: r32(cx, 0x0046_f348),
        g4ee4ec: r32(cx, 0x004e_e4ec),
        g557c40: r32(cx, 0x0055_7c40),
    };
    Context { handle, actor, by_link, bsp: r32(cx, 0x004e_0348), globals, limits: RouteLimits::RETAIL }
}
