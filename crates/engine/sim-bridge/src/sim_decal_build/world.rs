//! The builder's traits over guest memory: [`GuestWorld`] reads the level,
//! the tags and the clock as retail's island does and answers the shade
//! and the flood; [`GuestPool`] is the vertex pool at `[0x509448]` (a page
//! pool, `sim_effects::page_pool`) as a store step reaches it.
//!
//! Neither can call guest code: one host thread drives the guest, so a
//! guest call is an `await` of the entry (docs/hooking/hooks/feature-engine.md
//! "Calling code that is still recompiled"). The entry makes the calls
//! that may reach guest code around the Rust steps instead:
//!
//! | Trait call | Retail | Here |
//! |---|---|---|
//! | `image_resident` | `0x12ccf0`, `0x12ce00` from setup | answered yes and noted; the entry asks the texture cache after setup and refuses as retail does |
//! | `allocate` | `0x13d370` from emit | the allocation the entry made before emit with `page_pool::allocate`, for the bytes emit asks |
//! | `release` | `0x13d830` | `page_pool::unlink` in the step: the store ran its half of the owner callback first (`Decals::release`) |
//! | `next_stamp` | `0x43990` | `page_pool::next_stamp`, with the renumber `0x13d230` at the stamp's ceiling |
//! | `allocations` | `0x13d2b0`'s walk | `PagePool::live`, in index order |
//! | `flood_clusters` | `0x14a5b0` from the spread | the collision kernel's Rust body, run on the guest's frame |
//! | `shade` | `0x0d47d0` from emit | `engine::sim_lightmap::decal::surface_shade` |
//!
//! On a wide map the BSP the call names is an empty guest header: [`Wide`]
//! answers the surfaces, edges, vertices and planes from the installed
//! wide level (`sim_collision::wide_level`), and the seed surface is the
//! `WideHit` J kept for the placement's record (docs/engine/wide-geometry.md,
//! "Decals").

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use guest_layout::Off;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::tag_data_raw;
use sim_effects::decal_build::emit::{DecalShade, Shade};
use sim_effects::decal_build::{
    Bitmap, CallerWords, ClusterId, DecalTag, DecalWorld, EdgeId, EdgeInfo, GameTime, Image, PlaneId, Placement, Sequence,
    Sprite, SurfaceId, SurfaceInfo, VertexId,
};
use sim_effects::decals::{Allocator, NONE};
use sim_collision::Bsp;
use sim_collision::wide_level::{self, WideEdges};
use sim_effects::page_pool::{self, PagePool, layout};
use sim_tags::generated::layout::{Bitm, BitmImages, BitmSequences, BitmSequencesSprites, Deca};

use super::{ALLOCATION_RELEASED, FLOOD_ACTIVE, FLOOD_EPOCH, FLOOD_RETURN, GEOMETRY, HIT_WORDS, SITE, STAMP, TIME};

/// The guest's memory for one step, shared by the world and the pool.
pub(crate) type Shared<'c, 'm> = &'c RefCell<&'m mut dyn GuestMemory>;

/// `0xffff` is none, any other word its index.
pub(crate) fn widen(v: u16) -> u32 {
    if v == u16::MAX { u32::MAX } else { u32::from(v) }
}

/// The builder takes float bits one word at a time. Reading an entire
/// array at once would move the fault when a later word is unmapped.
fn float_words<const N: usize>(m: &dyn GuestMemory, base: u32, field: Off<[f32; N]>) -> Result<[u32; N], MemFault> {
    let mut words = [0; N];
    for (i, word) in words.iter_mut().enumerate() {
        *word = m.u32(field.at(base).wrapping_add(4 * i as u32))?;
    }
    Ok(words)
}

/// The `deca` fields the builder reads, from the tag's data.
pub(crate) fn read_decal_tag(m: &dyn GuestMemory, datum: u32) -> Result<Option<DecalTag>, MemFault> {
    if datum == NONE {
        return Ok(None);
    }
    let d = tag_data_raw(m, datum)?;
    if d == 0 {
        return Ok(None);
    }
    let tag = Deca::at(d);
    Ok(Some(DecalTag {
        flags: tag.flags(m)?,
        kind: tag.kind(m)?,
        layer: tag.layer(m)?,
        max_overlapping: tag.max_overlapping(m)?,
        next: tag.next_decal(m)?.raw(),
        radius: float_words(m, d, Deca::RADIUS)?,
        overlap_scale: tag.radius_overlapping_rejection(m)?.to_bits(),
        colour: [float_words(m, d, Deca::COLOUR_LOWER)?, float_words(m, d, Deca::COLOUR_UPPER)?],
        lifetime: float_words(m, d, Deca::LIFETIME_BOUNDS)?,
        decay: float_words(m, d, Deca::DECAY_TIME_BOUNDS)?,
        bitmap: tag.bitmap(m)?.raw(),
        maximum_sprite_extent: tag.maximum_sprite_extent(m)?.to_bits(),
    }))
}

/// A tag block's elements: `(count, first)`, a negative count none.
fn block(m: &dyn GuestMemory, at: u32) -> Result<(u32, u32), MemFault> {
    let count = m.i32(at)?.max(0) as u32;
    Ok((count, m.u32(at + 4)?))
}

/// The `bitm` fields setup reads, from the tag's data.
pub(crate) fn read_bitmap(m: &dyn GuestMemory, datum: u32) -> Result<Option<Bitmap>, MemFault> {
    if datum == NONE {
        return Ok(None);
    }
    let d = tag_data_raw(m, datum)?;
    if d == 0 {
        return Ok(None);
    }
    let (n, first) = block(m, Bitm::SEQUENCES_COUNT.at(d))?;
    let mut sequences = Vec::with_capacity(n as usize);
    for i in 0..n {
        let s = first + i * BitmSequences::SIZE;
        let (k, sprites_at) = block(m, BitmSequences::SPRITES_COUNT.at(s))?;
        let mut sprites = Vec::with_capacity(k as usize);
        for j in 0..k {
            let p = BitmSequencesSprites::at(sprites_at + j * BitmSequencesSprites::SIZE);
            sprites.push(Sprite {
                image: p.image_index(m)?,
                rect: [
                    p.left_edge(m)?.to_bits(),
                    p.right_edge(m)?.to_bits(),
                    p.top_edge(m)?.to_bits(),
                    p.bottom_edge(m)?.to_bits(),
                ],
                registration: float_words(m, p.addr, BitmSequencesSprites::REGISTRATION_POINT)?,
            });
        }
        sequences.push(Sequence { sprites });
    }
    let (n, first) = block(m, Bitm::IMAGES_COUNT.at(d))?;
    let mut images = Vec::with_capacity(n as usize);
    for i in 0..n {
        let p = BitmImages::at(first + i * BitmImages::SIZE);
        images.push(Image { width: p.width(m)? as i16, height: p.height(m)? as i16 });
    }
    Ok(Some(Bitmap { layout: Bitm::TEXTURE_LAYOUT.read(m, d)?, sequences, images }))
}

/// `[0x510c54]`, `None` when the pointer is null.
pub(crate) fn read_time(m: &dyn GuestMemory) -> Result<Option<GameTime>, MemFault> {
    let t = m.u32(TIME)?;
    if t == 0 {
        return Ok(None);
    }
    Ok(Some(GameTime { valid: m.u8(t)? != 0, seconds_per_tick: m.u32(t + 4)?, tick: m.i32(t + 8)? }))
}

/// The flood's call as the spread (`0x180b60`) makes it: the callee's ESP
/// at entry (the return address `0x180bbd` there) and its five arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloodCall {
    pub esp: u32,
    /// The home cluster's word (the low half of `ecx`), the centre's
    /// pointer (`placement + 8`), the radius, the capacity `0x200` and the
    /// out list (`u16` clusters in the spread's frame).
    pub args: [u32; 5],
    /// The entry's MXCSR and x87 control word, which the kernel reads.
    pub mxcsr: u32,
    pub x87_control: u16,
}

/// Answers the flood with its arguments and return address written on
/// the guest stack: the clusters reached, in the flood's order, or `None`
/// when it declined (a gap, logged by the answer).
pub type FloodFn = fn(&mut dyn GuestMemory, &FloodCall) -> Option<Vec<ClusterId>>;

/// Answers the shade (`0x0d47d0`) for a placement at its guest address,
/// with the shade's ESP at entry.
pub type ShadeFn = fn(&mut dyn GuestMemory, &ShadeCall) -> Shade;

/// What the shade is asked: retail's call at `0x180fca`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadeCall {
    pub esp: u32,
    pub placement: u32,
    pub mxcsr: u32,
    pub x87_control: u16,
}

/// How the bridge answers the two callouts it runs in Rust: the game's
/// kernels, or a test's.
#[derive(Clone, Copy)]
pub struct Services {
    pub flood: FloodFn,
    pub shade: ShadeFn,
}

/// The level, the tags and the clock as the island reads them, for one
/// link of one call.
pub(crate) struct GuestWorld<'c, 'm> {
    pub mem: Shared<'c, 'm>,
    /// The BSP the call names (stack 0): blocks of `(count, first)`.
    pub bsp: u32,
    pub bitmaps: HashMap<u32, Bitmap>,
    /// The image setup asked about, for the entry's residency call.
    pub asked: Cell<Option<(u32, i16)>>,
    pub services: Services,
    /// Retail's ESP at the spread's flood call and the placement's
    /// address.
    pub flood_esp: u32,
    pub shade_esp: u32,
    pub placement_at: u32,
    pub mxcsr: u32,
    pub x87_control: u16,
    /// The flood declined: the decal is dropped after emit.
    pub flood_declined: Cell<bool>,
    /// The wide BSP the call names, on a wide map: the level's reads come
    /// from it and not from the guest header.
    pub wide: Option<Wide>,
}

impl GuestWorld<'_, '_> {
    /// Element `index` of the BSP block at `+off`, `stride` bytes each.
    fn element(&self, off: u32, stride: u32, index: u32) -> Option<u32> {
        let m = self.mem.borrow();
        let (count, first) = block(&**m, self.bsp + off).ok()?;
        (index < count).then(|| first + index * stride)
    }

    fn words<const N: usize>(&self, at: u32) -> Option<[u32; N]> {
        let m = self.mem.borrow();
        let mut out = [0; N];
        for (i, w) in out.iter_mut().enumerate() {
            *w = m.u32(at + 4 * i as u32).ok()?;
        }
        Some(out)
    }
}

/// A wide BSP of the installed level, as the builder reads it: the
/// surfaces and planes of its [`Bsp`], the edges and vertices of its
/// collision block, every id 32 bits.
#[derive(Clone)]
pub(crate) struct Wide {
    /// Its id in the installed level.
    pub id: u32,
    pub bsp: Arc<Bsp>,
    pub edges: Arc<WideEdges>,
}

impl Wide {
    /// The wide BSP the guest names by `addr` (the pointer of its empty
    /// header); none with no wide level installed, or for a guest BSP.
    pub(crate) fn named(addr: u32) -> Option<Wide> {
        if addr == 0 {
            return None;
        }
        let level = wide_level::level()?;
        let (id, bsp) = level.named(addr)?;
        Some(Wide { id, bsp: bsp.clone(), edges: level.edges(id)?.clone() })
    }

    /// The surface gather starts from. The hit J kept for the placement's
    /// record in `tick` when it is on this BSP: the placement is J's own
    /// record on three of `DECAL_CREATE`'s four routes. Otherwise the
    /// placement is a copy (the effect part's record, or the instance
    /// route's copy moved into the definition's space), which keeps the
    /// hit's position and plane: the surface is the one a short segment
    /// along the plane's normal through the position meets
    /// ([`Wide::probe`]). None (a gap, once) when that meets nothing: the
    /// decal is not built.
    pub(crate) fn seed(&self, record: u32, tick: u32, placement: &Placement) -> Option<SurfaceId> {
        if let Some((bsp, surface)) = wide_level::surface_of(record, tick) {
            if bsp == self.id {
                return Some(SurfaceId::new(surface.get()));
            }
        }
        match self.probe(placement) {
            Some(surface) => Some(surface),
            None => logging::gap!(
                None,
                "decal setup: the placement at {record:#x} holds no hit on wide BSP {} and no surface lies under its position; no decal",
                self.id
            ),
        }
    }

    /// The surface a segment from `PROBE` units in front of the
    /// placement's position to `PROBE` behind it, along its plane's
    /// normal, meets first, front or back face.
    pub(crate) fn probe(&self, placement: &Placement) -> Option<SurfaceId> {
        use sim_collision::bsp::segment::Segment;
        let p = placement.position.map(f32::from_bits);
        let n = [0, 1, 2].map(|i| f32::from_bits(placement.plane[i]));
        let start: [f32; 3] = std::array::from_fn(|i| p[i] + n[i] * PROBE);
        let delta: [f32; 3] = std::array::from_fn(|i| -2.0 * n[i] * PROBE);
        let q = Segment {
            flags: 3,
            breakable_count: 0,
            mask: 0,
            start: start.map(f32::to_bits),
            delta: delta.map(f32::to_bits),
            fraction: 1.0f32.to_bits(),
            listed: 0,
            prev_leaf: NONE,
            prev_kind: 0,
            plane: NONE,
        };
        let out = self.bsp.vector_test(&NoGuest, &q, 0, 0, 1.0f32.to_bits()).ok()?;
        out.hit.map(|h| SurfaceId::new(h.surface))
    }

    fn surface(&self, surface: SurfaceId) -> Option<SurfaceInfo> {
        let s = self.bsp.surfaces.get(surface.get() as usize)?;
        Some(SurfaceInfo {
            plane: PlaneId::new(s.plane),
            flipped: s.flipped(),
            first_edge: EdgeId::new(s.first_edge),
            flags: s.flags,
            material: u32::from(s.material),
            cluster: ClusterId::NONE,
        })
    }

    fn edge(&self, edge: EdgeId) -> Option<EdgeInfo> {
        let e = self.edges.edges.get(edge.get() as usize)?;
        Some(EdgeInfo {
            start: VertexId::new(e.vertex[0]),
            end: VertexId::new(e.vertex[1]),
            forward: EdgeId::new(e.edge[0]),
            reverse: EdgeId::new(e.edge[1]),
            left: SurfaceId::new(e.surface[0]),
            right: SurfaceId::new(e.surface[1]),
        })
    }

    fn vertex(&self, vertex: VertexId) -> Option<[u32; 3]> {
        self.edges.vertices.get(vertex.get() as usize).map(|v| v.point)
    }

    fn plane(&self, plane: PlaneId) -> Option<[u32; 4]> {
        self.bsp.planes.get(plane.get() as usize).copied()
    }

    fn edge_count(&self) -> usize {
        self.edges.edges.len()
    }
}

/// The BSP's blocks the builder reads.
const PLANES: u32 = 0x08;
const SURFACES: u32 = 0x28;
const EDGES: u32 = 0x30;
const VERTICES: u32 = 0x38;

impl DecalWorld for GuestWorld<'_, '_> {
    fn surface(&self, surface: SurfaceId) -> Option<SurfaceInfo> {
        if let Some(w) = &self.wide {
            return w.surface(surface);
        }
        let at = self.element(SURFACES, 8, surface.get())?;
        let m = self.mem.borrow();
        let plane = m.u16(at).ok()?;
        Some(SurfaceInfo {
            plane: PlaneId::new(u32::from(plane & 0x7fff)),
            flipped: plane & 0x8000 != 0,
            first_edge: EdgeId::new(widen(m.u16(at + 2).ok()?)),
            flags: m.u8(at + 4).ok()?,
            material: u32::from(m.u16(at + 6).ok()?),
            cluster: ClusterId::NONE,
        })
    }

    fn edge(&self, edge: EdgeId) -> Option<EdgeInfo> {
        if let Some(w) = &self.wide {
            return w.edge(edge);
        }
        let at = self.element(EDGES, 12, edge.get())?;
        let m = self.mem.borrow();
        let h = |o: u32| m.u16(at + o).ok().map(widen);
        Some(EdgeInfo {
            start: VertexId::new(h(0)?),
            end: VertexId::new(h(2)?),
            forward: EdgeId::new(h(4)?),
            reverse: EdgeId::new(h(6)?),
            left: SurfaceId::new(h(8)?),
            right: SurfaceId::new(h(10)?),
        })
    }

    fn vertex(&self, vertex: VertexId) -> Option<[u32; 3]> {
        if let Some(w) = &self.wide {
            return w.vertex(vertex);
        }
        let at = self.element(VERTICES, 16, vertex.get())?;
        self.words(at)
    }

    fn plane(&self, plane: PlaneId) -> Option<[u32; 4]> {
        if let Some(w) = &self.wide {
            return w.plane(plane);
        }
        let at = self.element(PLANES, 16, plane.get())?;
        self.words(at)
    }

    fn edge_count(&self) -> usize {
        if let Some(w) = &self.wide {
            return w.edge_count();
        }
        let m = self.mem.borrow();
        block(&**m, self.bsp + EDGES).map_or(0, |(n, _)| n as usize)
    }

    fn flood_clusters(&self, home: ClusterId, _centre: [u32; 3], radius: u32, limit: usize, out: &mut Vec<ClusterId>) {
        let mut m = self.mem.borrow_mut();
        let m: &mut dyn GuestMemory = &mut **m;
        // `0x180b97..0x180bb8`: the epoch stepped, the five pushes, the
        // active byte set; cleared after the call.
        let frame = self.flood_esp;
        let list = frame + 0x1c;
        let call = FloodCall {
            esp: frame,
            args: [home.get() & 0xffff, self.placement_at + 8, radius, limit as u32, list],
            mxcsr: self.mxcsr,
            x87_control: self.x87_control,
        };
        let wrote = (|| -> Result<(), MemFault> {
            let epoch = m.u32(FLOOD_EPOCH)?;
            m.set_u32(FLOOD_EPOCH, epoch.wrapping_add(1))?;
            m.set_u32(frame, FLOOD_RETURN)?;
            for (i, a) in call.args.iter().enumerate() {
                m.set_u32(frame + 4 + 4 * i as u32, *a)?;
            }
            m.set_u8(FLOOD_ACTIVE, 1)
        })();
        let answer = match wrote {
            Ok(()) => (self.services.flood)(m, &call),
            Err(f) => logging::gap!(None, "decal spread: the flood's frame at {frame:#x} is unwritable ({f:?})"),
        };
        let _ = m.set_u8(FLOOD_ACTIVE, 0);
        match answer {
            Some(list) => out.extend(list.into_iter().take(limit)),
            None => self.flood_declined.set(true),
        }
    }

    fn decal_tag(&self, tag: u32) -> Option<DecalTag> {
        let m = self.mem.borrow();
        read_decal_tag(&**m, tag).ok().flatten()
    }

    fn bitmap(&self, tag: u32) -> Option<&Bitmap> {
        self.bitmaps.get(&tag)
    }

    fn image_resident(&self, bitmap: u32, image: i16) -> bool {
        self.asked.set(Some((bitmap, image)));
        true
    }

    fn time(&self) -> Option<GameTime> {
        let m = self.mem.borrow();
        read_time(&**m).ok().flatten()
    }

    fn caller_words(&self) -> CallerWords {
        let m = self.mem.borrow();
        let w = |a: u32| m.u32(a).unwrap_or_else(|f| logging::gap!(0, "decal setup: the caller word at {a:#x} is unreadable ({f:?})"));
        CallerWords { hit: [w(HIT_WORDS), w(HIT_WORDS + 4), w(HIT_WORDS + 8)], site: w(SITE), stamp: w(STAMP) }
    }
}

impl DecalShade for GuestWorld<'_, '_> {
    fn shade(&self, _: &Placement) -> Shade {
        let mut m = self.mem.borrow_mut();
        let call = ShadeCall { esp: self.shade_esp, placement: self.placement_at, mxcsr: self.mxcsr, x87_control: self.x87_control };
        (self.services.shade)(&mut **m, &call)
    }
}

/// The vertex pool at `[0x509448]` for one step.
pub(crate) struct GuestPool<'c, 'm> {
    pub mem: Shared<'c, 'm>,
    /// The allocation the entry made with `page_pool::allocate`, and its
    /// bytes.
    pub made: Option<(u32, u32)>,
    /// Allocations the entry made that emit did not take: the entry
    /// releases each through the store after emit (`Decals::release`).
    pub orphans: Vec<u32>,
}

impl GuestPool<'_, '_> {
    fn record(m: &dyn GuestMemory, allocation: u32) -> Result<(u32, u32), MemFault> {
        let g = m.u32(GEOMETRY)?;
        Ok((g, PagePool::at(g).block_at(m, allocation)?))
    }
}

/// The offset of an allocation's vertices, `+8` shifted by `[g+0x34]`
/// (`shl` takes the count modulo 32), with nothing written.
pub(crate) fn offset_of(m: &dyn GuestMemory, allocation: u32) -> Result<Option<usize>, MemFault> {
    if m.u32(GEOMETRY)? == 0 || super::arena::pool_base(m)?.is_none() {
        return Ok(None);
    }
    let (g, rec) = GuestPool::record(m, allocation)?;
    Ok(Some((m.u32(rec + 8)? << (m.u32(g + 0x34)? & 0x1f)) as usize))
}

impl Allocator for GuestPool<'_, '_> {
    fn allocate(&mut self, bytes: u32) -> u32 {
        match self.made.take() {
            Some((allocation, made)) if made == bytes => allocation,
            Some((allocation, made)) => {
                self.orphans.push(allocation);
                logging::gap!(NONE, "decal emit: asked {bytes:#x} bytes of the pool, and the entry allocated {made:#x}; the decal is dropped")
            }
            None => logging::gap!(NONE, "decal emit: asked {bytes:#x} bytes of the pool the entry did not allocate; the decal is dropped"),
        }
    }

    fn vertex_space(&mut self, allocation: u32) -> Option<usize> {
        let mut m = self.mem.borrow_mut();
        let m: &mut dyn GuestMemory = &mut **m;
        let r = (|| -> Result<Option<usize>, MemFault> {
            let Some(offset) = offset_of(m, allocation)? else { return Ok(None) };
            let (g, rec) = Self::record(m, allocation)?;
            let stamp = m.u32(g + 0x38)?;
            m.set_u32(rec + 0x14, stamp)?;
            Ok(Some(offset))
        })();
        r.unwrap_or_else(|f| logging::gap!(None, "decal emit: allocation {allocation:#x}'s record is unreadable ({f:?})"))
    }

    fn offset(&self, allocation: u32) -> Option<usize> {
        let m = self.mem.borrow();
        offset_of(&**m, allocation).unwrap_or_else(|f| logging::gap!(None, "decals: allocation {allocation:#x}'s record is unreadable ({f:?})"))
    }

    /// `0x13d830` for an allocation whose owner the store released: the
    /// store's half of the callback `0x43820` is done, so only the pool's
    /// unlink runs. A pool whose callback is not the store's logs a gap
    /// (no guest code runs inside a step) and still unlinks.
    fn release(&mut self, allocation: u32) {
        let mut m = self.mem.borrow_mut();
        let m: &mut dyn GuestMemory = &mut **m;
        let r = (|| -> Result<(), MemFault> {
            let g = m.u32(GEOMETRY)?;
            let callback = m.u32(g + layout::RELEASED)?;
            if callback != 0 && callback != ALLOCATION_RELEASED.base {
                logging::gap!((), "decals: the vertex pool's released callback is {callback:#x}, not the store's; it is not called");
            }
            page_pool::unlink(m, g, allocation).map(|_| ())
        })();
        if let Err(f) = r {
            logging::gap!((), "decals: allocation {allocation:#x} is not released: its block is unreadable ({f:?})");
        }
    }

    /// `0x13d2b0`'s order: the live blocks by index.
    fn allocations(&self) -> Vec<u32> {
        let m = self.mem.borrow();
        let m: &dyn GuestMemory = &**m;
        let r = (|| -> Result<Vec<u32>, MemFault> { PagePool::at(m.u32(GEOMETRY)?).live(m) })();
        r.unwrap_or_else(|f| logging::gap!(Vec::new(), "decals: the vertex pool's blocks are unreadable ({f:?})"))
    }

    /// `0x43990`.
    fn next_stamp(&mut self) {
        let mut m = self.mem.borrow_mut();
        let m: &mut dyn GuestMemory = &mut **m;
        let r = (|| -> Result<(), MemFault> {
            let g = m.u32(GEOMETRY)?;
            page_pool::next_stamp(m, g)
        })();
        if let Err(f) = r {
            logging::gap!((), "decals: the pool's stamp is unwritable ({f:?})");
        }
    }
}

/// The draw's allocator: each live record's allocation placed where the
/// last step found it.
pub(crate) struct Placed(pub Arc<HashMap<u32, usize>>);

impl Allocator for Placed {
    fn allocate(&mut self, _: u32) -> u32 {
        logging::gap!(NONE, "decal draw: the draw allocates nothing")
    }
    fn vertex_space(&mut self, _: u32) -> Option<usize> {
        logging::gap!(None, "decal draw: the draw stamps nothing")
    }
    fn offset(&self, allocation: u32) -> Option<usize> {
        self.0.get(&(allocation & 0xffff)).copied()
    }
    fn release(&mut self, _: u32) {
        logging::gap!((), "decal draw: the draw releases nothing")
    }
    fn allocations(&self) -> Vec<u32> {
        self.0.keys().copied().collect()
    }
    fn next_stamp(&mut self) {
        logging::gap!((), "decal draw: the draw stamps nothing")
    }
}

/// How far in front of and behind a copied placement [`Wide::probe`]
/// looks for its surface.
const PROBE: f32 = 1.0 / 64.0;

/// The guest memory a wide BSP's walk is given: it reads none (no
/// breakable mask, its rings in the block), so any read faults.
struct NoGuest;

impl sim_collision::GuestRead for NoGuest {
    fn read(&self, addr: u32, _: &mut [u8]) -> Result<(), sim_collision::Fault> {
        Err(sim_collision::Fault { addr })
    }
}
