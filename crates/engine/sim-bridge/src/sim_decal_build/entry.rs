//! The async entries: `add_chain` (`0x17ee20`) and the lifecycle functions
//! that reach the vertex pool or the level (docs/engine/sim-effects/decal-builder-port.md,
//! "The entry and its hooks").
//!
//! Each runs the store's Rust between guest calls. A step gathers the store
//! from the arena, runs, and scatters it back ([`super::arena`]). The pool
//! is `sim_effects::page_pool` over its guest record: its releases run
//! inside a step ([`GuestPool`]), and `add_chain`'s allocation runs before
//! emit's step with the store's callbacks answered in Rust
//! ([`super::NATIVES`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_collision::layout::{STRUCTURE_LEAF_COUNT, STRUCTURE_LEAVES};
use sim_effects::decal_build::emit::{EmitArgs, emit};
use sim_effects::decal_build::frame::frame_build_own;
use sim_effects::decal_build::gather::{GatherArgs, gather};
use sim_effects::decal_build::setup::{SetupArgs, setup};
use sim_effects::decal_build::{
    Basis, ClipScratch, ClusterId, DecalRng, DecalWorld, DrawCache, Fpu, Frame, Placement, Refusal, SurfaceId, WorkList,
    flags,
};
use sim_effects::decals::{DecalLimits, Decals, NONE};
use sim_effects::page_pool;

use super::arena::{self, Arena};
use super::world::{GuestPool, GuestWorld, Services, Wide, read_bitmap, read_decal_tag, read_time, tag_data, widen};
use super::{
    BSP_INDEX, GEOMETRY, NATIVES, RNG, STRUCTURE, STRUCTURE_BSP, TEXTURE_GET,
    TEXTURE_REQUEST, TEXTURE_STAMP, publish,
};

/// The float state at the entry: the MXCSR and the x87 control word the
/// Rust arithmetic runs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Env {
    pub mxcsr: u32,
    pub x87_control: u16,
}

impl Env {
    fn fpu(&self) -> Fpu {
        Fpu::new(self.mxcsr, self.x87_control)
    }
}

/// `add_chain`'s argument bytes (`ret 0x1c`).
const ADD_CHAIN_POP: u16 = 0x1c;

/// Retail's frame under `add_chain`, below `A`, its ESP after `push ebp;
/// mov ebp,esp; and esp,-8` (`A = (E - 4) & !7` for the entry ESP `E`):
/// where each callee's caller holds ESP before its pushes.
mod depth {
    /// Setup's residency calls (`0x17fc87`, `0x17fc96`).
    pub const RESIDENCY: u32 = 0x59d8;
    /// Emit's body (`0x180f1f` and its release `0x1817d7`).
    pub const EMIT: u32 = 0x99ac;
    /// The shade's ESP at its entry (`0x180fca`): emit's body less the
    /// placement pushed and the return address.
    pub const SHADE: u32 = 0x99b4;
    /// The flood's ESP at its entry (`0x180bb8`), its return address there.
    pub const FLOOD: u32 = 0x9dd8;
}

fn aligned(entry: u32) -> u32 {
    entry.wrapping_sub(4) & !7
}

/// The reserve that puts a callee's arguments where retail's caller pushed
/// them: `entry - x` for the caller's ESP `x` before its pushes.
fn reserve(entry: u32, x: u32) -> u32 {
    entry.wrapping_sub(x)
}

fn word(cx: &Cx, at: u32) -> Result<u32, MemFault> {
    cx.read(|m: &dyn GuestMemory| m.u32(at))
}

fn read_placement(m: &dyn GuestMemory, at: u32) -> Result<Placement, MemFault> {
    let w = |o: u32| m.u32(at + o);
    Ok(Placement {
        position: [w(8)?, w(0xc)?, w(0x10)?],
        cluster: ClusterId::new(widen(m.u16(at + 0x20)?)),
        plane: [w(0x28)?, w(0x2c)?, w(0x30)?, w(0x34)?],
        surface: SurfaceId::new(w(0x50)?),
    })
}

fn read_basis(m: &dyn GuestMemory, at: u32) -> Result<Basis, MemFault> {
    let w = |i: u32| m.u32(at + 4 * i);
    Ok(Basis {
        scale: w(0)?,
        forward: [w(1)?, w(2)?, w(3)?],
        left: [w(4)?, w(5)?, w(6)?],
        up: [w(7)?, w(8)?, w(9)?],
        position: [w(10)?, w(11)?, w(12)?],
    })
}

fn read_rng(m: &dyn GuestMemory) -> Result<(u32, DecalRng), MemFault> {
    let at = m.u32(RNG)?.wrapping_add(4);
    Ok((at, DecalRng::new(m.u32(at)?)))
}

/// The arguments one call holds for all its links.
struct Call {
    tag: u32,
    placement_at: u32,
    bsp: u32,
    matrix: Option<Basis>,
    direction_at: u32,
    radius_scale: u32,
    scenario: bool,
    sequence: Option<u16>,
    skip_overlap: bool,
    a: u32,
    entry: u32,
    /// On a wide map, the wide BSP `bsp` names.
    wide: Option<Wide>,
}

/// One link's setup, with the store: the history, the draws, and the image
/// setup asked about.
enum SetupStep {
    Refused,
    Built { asked: Option<(u32, i16)> },
}

/// The bytes emit will ask of the pool for this work list, or `None` when
/// emit refuses before it allocates (`0x180d92..0x180f1f`).
fn emit_bytes(world: &dyn DecalWorld, tag: u32, placement: &Placement, work: &WorkList) -> Option<u32> {
    if work.polygons.is_empty() || work.vertices.is_empty() || placement.cluster.is_none() {
        return None;
    }
    world.decal_tag(tag)?;
    let mut quads: i32 = 0;
    let mut covered = 0usize;
    for &n in &work.polygons {
        let n = i32::from(n as i16);
        quads = quads.wrapping_add((n - 1) / 2);
        covered += n.max(0) as usize;
    }
    (covered <= work.vertices.len()).then(|| (i32::from(quads as i16) << 6) as u32)
}

impl Call {
    fn world<'c, 'm>(&self, mem: &'c RefCell<&'m mut dyn GuestMemory>, services: Services, env: Env) -> GuestWorld<'c, 'm> {
        GuestWorld {
            mem,
            bsp: self.bsp,
            bitmaps: HashMap::new(),
            asked: Cell::new(None),
            services,
            flood_esp: self.a.wrapping_sub(depth::FLOOD),
            shade_esp: self.a.wrapping_sub(depth::SHADE),
            placement_at: self.placement_at,
            mxcsr: env.mxcsr,
            x87_control: env.x87_control,
            flood_declined: Cell::new(false),
            wide: self.wide.clone(),
        }
    }
}

/// `DECAL_ADD_CHAIN` (`0x17ee20`): `ecx` the first `deca` tag, `ebx` the
/// placement; seven stack arguments. For each link of the tag's chain:
/// setup, `frame_build`, the polygon count zeroed, gather, emit. AL is 1
/// when a link's gather left a polygon.
pub(crate) async fn add_chain(cx: Cx, env: Env, services: Services) -> EntryResult {
    let e = cx.entry();
    let args: Vec<u32> = (0..7).map(|n| cx.arg(n)).collect::<Result<_, _>>()?;
    if e.ecx == NONE {
        return Ok(Ret::new(0, ADD_CHAIN_POP));
    }
    let matrix = match args[1] {
        0 => None,
        at => Some(cx.read(|m: &dyn GuestMemory| read_basis(m, at))?),
    };
    let call = Call {
        tag: e.ecx,
        placement_at: e.ebx,
        bsp: args[0],
        matrix,
        direction_at: args[2],
        radius_scale: args[3],
        scenario: args[4] as u8 != 0,
        sequence: match args[5] as u16 {
            u16::MAX => None,
            s => Some(s),
        },
        skip_overlap: args[6] != 0,
        a: aligned(e.esp),
        entry: e.esp,
        wide: Wide::named(args[0]),
    };
    let limits = DecalLimits::RETAIL;
    let mut fpu = env.fpu();
    let mut cache = DrawCache::default();
    let mut built = false;
    let mut tag = call.tag;
    loop {
        let mut placement = cx.read(|m: &dyn GuestMemory| read_placement(m, call.placement_at))?;
        if placement.cluster.is_none() {
            break;
        }
        if let Some(w) = &call.wide {
            // The record holds no surface word: the seed is the hit J kept
            // for it, keyed by the game tick as J keys it.
            let tick = cx.read(|m: &dyn GuestMemory| read_time(m))?.map_or(0, |t| t.tick as u32);
            let Some(seed) = w.seed(call.placement_at, tick, &placement) else { break };
            placement.surface = seed;
        }
        let mut frame = Frame::default();

        // Setup, over the store.
        let step = cx.write(|m: &mut dyn GuestMemory| -> Result<Option<SetupStep>, MemFault> {
            let Some((arena, mut decals)) = arena::gather(m, false)? else { return Ok(None) };
            let direction = direction(m, call.direction_at, tag)?;
            let Some(direction) = direction else { return Ok(None) };
            let (rng_at, mut rng) = read_rng(m)?;
            let bitmap = read_decal_tag(m, tag)?.map(|t| t.bitmap);
            let cell = RefCell::new(m);
            let mut world = call.world(&cell, services, env);
            if let Some(b) = bitmap {
                let parsed = read_bitmap(&**cell.borrow(), b)?;
                if let Some(parsed) = parsed {
                    world.bitmaps.insert(b, parsed);
                }
            }
            let args = SetupArgs {
                tag,
                placement: &placement,
                matrix: call.matrix.as_ref(),
                direction,
                radius_scale: call.radius_scale,
                scenario: call.scenario,
                sequence: call.sequence,
                skip_overlap: call.skip_overlap,
            };
            let r = setup(&world, &mut decals, &mut rng, &mut fpu, &args, &mut frame, &mut cache);
            let asked = world.asked.get();
            drop(world);
            let m = cell.into_inner();
            m.set_u32(rng_at, rng.seed())?;
            arena::scatter(m, &arena, &decals)?;
            Ok(Some(match r {
                Ok(()) => SetupStep::Built { asked },
                Err(_) => SetupStep::Refused,
            }))
        })?;
        let Some(SetupStep::Built { asked }) = step else { break };

        // `0x17fc34..0x17fca2`: the residency refusal, with the texture
        // cache's two calls when the image's stamp is old.
        if let Some((bitmap, image)) = asked.filter(|_| !call.scenario) {
            if !resident(&cx, &call, tag, bitmap, image).await? {
                break;
            }
        }
        frame_build_own(&mut fpu, &mut frame);

        // Gather, and the bytes emit will allocate.
        let mut soup = WorkList::new(&limits);
        let mut scratch = ClipScratch::new(&limits);
        let bytes = cx.write(|m: &mut dyn GuestMemory| -> Result<Option<u32>, MemFault> {
            let cell = RefCell::new(m);
            let world = call.world(&cell, services, env);
            let Some(t) = world.decal_tag(tag) else {
                return Ok(logging::gap!(None, "decal gather: tag {tag:#010x} does not resolve (0x17fd20 reads it)"));
            };
            soup.polygons.clear();
            let gargs = GatherArgs { tag: &t, seed: placement.surface };
            gather(&world, &mut fpu, &gargs, &mut frame, &mut soup, &mut scratch, &limits);
            Ok(emit_bytes(&world, tag, &placement, &soup))
        })?;
        // `0x17eee9`: a link whose gather left a polygon answers 1, whatever
        // emit does with it.
        if !soup.polygons.is_empty() {
            built = true;
        }

        // `0x180f12..0x180f1f`: the allocation (`0x13d370`, its three
        // arguments pushed at emit's depth), its callbacks the store's in
        // Rust.
        let emit_reserve = reserve(call.entry, call.a.wrapping_sub(depth::EMIT));
        let made = match bytes {
            Some(bytes) => {
                let g = word(&cx, GEOMETRY)?;
                let a = page_pool::allocate(&cx, NATIVES, g, bytes, 1, emit_reserve + 16).await?;
                Some((a, bytes))
            }
            None => None,
        };

        // Emit, over the store. An allocation emit did not take goes back
        // through the store (`0x1817d7`'s release). `None`: the store did
        // not gather.
        let out = cx.write(|m: &mut dyn GuestMemory| -> Result<Option<Result<u32, Refusal>>, MemFault> {
            let Some((arena, mut decals)) = arena::gather(m, true)? else { return Ok(None) };
            let (rng_at, mut rng) = read_rng(m)?;
            let cell = RefCell::new(m);
            let world = call.world(&cell, services, env);
            let mut pool = GuestPool { mem: &cell, made, orphans: Vec::new() };
            let eargs = EmitArgs { tag, placement: &placement, matrix: call.matrix.as_ref(), forced: call.scenario };
            let r = emit(&world, &mut decals, &mut pool, &mut rng, &mut fpu, &eargs, &frame, &soup, &mut cache);
            if r.is_ok() && world.flood_declined.get() {
                // The flood's gap is logged: the decal goes.
                if let Some((allocation, _)) = made.filter(|&(a, _)| a != NONE) {
                    decals.release(&mut pool, allocation);
                }
            }
            if let Some((allocation, _)) = pool.made.take() {
                // Emit refused before it took the allocation.
                pool.orphans.push(allocation);
            }
            for allocation in std::mem::take(&mut pool.orphans) {
                if allocation != NONE {
                    decals.release(&mut pool, allocation);
                }
            }
            drop(pool);
            drop(world);
            let m = cell.into_inner();
            m.set_u32(rng_at, rng.seed())?;
            arena::scatter(m, &arena, &decals)?;
            publish(m, decals);
            Ok(Some(r))
        })?;
        let r = match out {
            Some(r) => r,
            None => {
                // The arena's gap is logged: the allocation goes back through
                // the pool alone, at emit's depth.
                if let Some((allocation, _)) = made.filter(|&(a, _)| a != NONE) {
                    let g = word(&cx, GEOMETRY)?;
                    page_pool::release(&cx, NATIVES, g, allocation, emit_reserve + 4).await?;
                }
                Err(Refusal::Unresolved)
            }
        };
        match r {
            Ok(next) if next != NONE => tag = next,
            _ => break,
        }
    }
    Ok(Ret::new(u32::from(built), ADD_CHAIN_POP))
}

/// The caller's direction (stack 2), read only for a tag that turns to it
/// (`0x17f322`); zeros for any other. `None` (a gap, once) when the tag
/// needs it and it does not read.
fn direction(m: &dyn GuestMemory, at: u32, tag: u32) -> Result<Option<[u32; 3]>, MemFault> {
    let Some(t) = read_decal_tag(m, tag)? else { return Ok(Some([0; 3])) };
    if t.flags & flags::NO_RANDOM_ROTATION == 0 {
        return Ok(Some([0; 3]));
    }
    let r = (|| Ok::<_, MemFault>([m.u32(at)?, m.u32(at + 4)?, m.u32(at + 8)?]))();
    Ok(match r {
        Ok(d) => Some(d),
        Err(f) => logging::gap!(None, "decal setup: tag {tag:#010x} turns to the caller's direction at {at:#x}, which does not read ({f:?})"),
    })
}

/// Setup's residency test (`0x17fc3f..0x17fca2`): the image is resident
/// when its stamp (`+0x70`) is past `[0x4e6488]` and its texture (`+0x50`)
/// is set; otherwise the texture cache's get `0x12ccf0` and, when that
/// fails, its request `0x12ce00`.
async fn resident(cx: &Cx, call: &Call, tag: u32, bitmap: u32, image: i16) -> Result<bool, EntryError> {
    let (base, img, texture, fresh) = cx.read(|m: &dyn GuestMemory| -> Result<_, MemFault> {
        let data = tag_data(m, bitmap)?;
        let base = m.u32(data + 0x48)?;
        let img = base.wrapping_add((i32::from(image) * 0x74) as u32);
        let texture = m.u32(img + 0x50)?;
        Ok((base, img, texture, m.i32(img + 0x70)? > m.i32(TEXTURE_STAMP)?))
    })?;
    if fresh && texture != 0 {
        return Ok(true);
    }
    let r = reserve(call.entry, call.a.wrapping_sub(depth::RESIDENCY));
    // 17fc69 loads eax even when the stamp is stale and the texture is null.
    let got = cx.call(GuestCall::new(TEXTURE_GET).eax(texture).esi(img).edx(2).xmm1(0).reserve(r)).await?;
    if got.eax != 0 {
        return Ok(true);
    }
    // 17ef26 loads this link's decal definition. 17fc4f..5c keeps the
    // bitmap's image array in edi and the selected image in esi.
    let decal = cx.read(|m: &dyn GuestMemory| tag_data(m, tag))?;
    let request = GuestCall::new(TEXTURE_REQUEST).ebx(decal).esi(img).edi(base).args([img, 2]);
    let asked = cx.call(request.xmm1(0).reserve(r)).await?;
    Ok(asked.eax != 0)
}

/// Runs `f` on the store gathered from the arena and scatters it back.
/// `None` when the arena is not made (a gap).
pub(super) fn with_store<T>(
    m: &mut dyn GuestMemory,
    vertices: bool,
    f: impl FnOnce(&mut Decals, &RefCell<&mut dyn GuestMemory>, &Arena) -> T,
) -> Result<Option<T>, MemFault> {
    let Some((arena, mut decals)) = arena::gather(m, vertices)? else { return Ok(None) };
    let cell = RefCell::new(m);
    let out = f(&mut decals, &cell, &arena);
    let m = cell.into_inner();
    arena::scatter(m, &arena, &decals)?;
    if vertices {
        publish(m, decals);
    } else {
        super::invalidate();
    }
    Ok(Some(out))
}

/// The store's step over the pool: `f` with a [`GuestPool`], whose
/// releases and stamp step write the pool's record as they go.
fn pool_step(m: &mut dyn GuestMemory, vertices: bool, f: impl FnOnce(&mut Decals, &mut GuestPool<'_, '_>)) -> Result<(), MemFault> {
    with_store(m, vertices, |decals, cell, _| {
        let mut pool = GuestPool { mem: cell, made: None, orphans: Vec::new() };
        f(decals, &mut pool);
    })?;
    Ok(())
}

fn valid(cx: &Cx) -> Result<bool, MemFault> {
    cx.read(|m: &dyn GuestMemory| -> Result<bool, MemFault> {
        let h = m.u32(super::DECALS)?;
        Ok(h != 0 && m.u8(h + 0x29)? != 0)
    })
}

/// `DECALS_UPDATE` (`0x17d690`), each tick: the stamp (`0x43990`, its
/// renumber at the ceiling), each live root's lifetime, and the releases
/// of the roots that end.
pub(crate) async fn update(cx: Cx, env: Env) -> EntryResult {
    if !valid(&cx)? {
        return Ok(Ret::new(0, 0));
    }
    let Some(time) = cx.read(read_time)? else {
        return Ok(logging::gap!(Ret::new(0, 0), "decals: the tick update has no game time ([0x510c54] is null)"));
    };
    let mut fpu = env.fpu();
    cx.write(|m: &mut dyn GuestMemory| pool_step(m, true, |d, pool| d.update(pool, &time, &mut fpu)))?;
    Ok(Ret::new(0, 0))
}

/// `0x17d520`: the kept flags dropped, the stamp bumped (inline, its
/// renumber at `0x17d53f`), every root not permanent released.
pub(crate) async fn flush(cx: Cx) -> EntryResult {
    cx.write(|m: &mut dyn GuestMemory| pool_step(m, false, |d, pool| d.flush(pool)))?;
    Ok(Ret::new(0, 0))
}

/// `0x17d710` (`ret 4`, the cluster a `u16` on the stack): a cluster's
/// permanent roots released.
pub(crate) async fn release_permanent(cx: Cx) -> EntryResult {
    let cluster = ClusterId::new(widen(cx.arg(0)? as u16));
    cx.write(|m: &mut dyn GuestMemory| pool_step(m, false, |d, pool| d.release_permanent(pool, cluster)))?;
    Ok(Ret::new(0, 4))
}

/// `DECALS_DISPOSE_FROM_OLD_MAP` (`0x17d330`): both flags dropped
/// (`0x17d5f0(1)`), every allocation released in the pool's index order
/// (`0x13d2b0`, whose owner callback `0x43820` deletes each chain: the
/// store's half and the unlink, as `Decals::release`), the array no
/// longer valid.
pub(crate) async fn dispose_map(cx: Cx) -> EntryResult {
    cx.write(|m: &mut dyn GuestMemory| pool_step(m, false, |d, pool| d.dispose_map(pool)))?;
    Ok(Ret::new(0, 0))
}

/// `0x17d350`: each unclustered record placed by the structure's leaf
/// (entry A, `0x14a280` with `eax` 0, `ecx` `[0x4e033c]`, `edx` the
/// record's position) and the leaf's cluster (`[[0x4e0348]+0x30] + leaf *
/// 8`), when the structure is loaded (`[0x4686c4]` not `0xffff`). The walk
/// is entry A's Rust ([`runtime_leaf`]).
pub(crate) async fn place_unclustered(cx: Cx, env: Env) -> EntryResult {
    place_unclustered_with(cx, env, runtime_leaf).await
}

/// How [`place_clusters`] walks a point to its leaf: the guest memory,
/// the BSP's pointer, the point's address and the MXCSR; the leaf, `NONE`
/// for the solid sentinel, or why the walk declined.
pub(crate) type LeafFn = fn(&mut dyn GuestMemory, u32, u32, u32) -> Result<u32, &'static str>;

/// Entry A's Rust walk (`sim_collision_bridge::bsp::leaf_at`) over the
/// runtime's guest and the process's collision world.
fn runtime_leaf(m: &mut dyn GuestMemory, bsp: u32, at: u32, mxcsr: u32) -> Result<u32, &'static str> {
    let Some(g) = m.machine_mut() else { return Err("no runtime guest memory") };
    sim_collision_bridge::bsp::leaf_at(g, &sim_collision::WORLD, bsp, at, mxcsr).map_err(sim_collision::Bail::name)
}

/// [`place_unclustered`] with `leaf` for the walk: the differential's
/// over a fake guest.
pub(crate) async fn place_unclustered_with(cx: Cx, env: Env, leaf: LeafFn) -> EntryResult {
    if !valid(&cx)? {
        return Ok(Ret::new(0, 0));
    }
    // The positions to place, in list order, and their records' addresses.
    let list = cx.read(|m: &dyn GuestMemory| -> Result<Option<Vec<([u32; 3], u32)>>, MemFault> {
        let Some((arena, decals)) = arena::gather(m, false)? else { return Ok(None) };
        let mut out = Vec::new();
        let mut h = unclustered_head(&decals);
        let mut walked = 0;
        while h != NONE && walked < decals.records().len() {
            walked += 1;
            if (h & 0xffff) as usize >= decals.records().len() {
                logging::gap!((), "decals: 0x17d350: handle {h:#010x} names a slot past the record array");
                break;
            }
            let r = decals.record(h);
            out.push((r.position, arena.record_at(h) + 0xc));
            h = r.next;
        }
        Ok(Some(out))
    })?;
    let Some(list) = list else { return Ok(Ret::new(0, 0)) };
    let placed = cx.write(|m: &mut dyn GuestMemory| place_clusters(m, &list, &mut |m, bsp, at| leaf(m, bsp, at, env.mxcsr)))?;
    cx.write(|m: &mut dyn GuestMemory| {
        with_store(m, false, |d, _, _| d.place_unclustered(|p| placed.get(p).copied().unwrap_or(ClusterId::NONE)))
    })?;
    Ok(Ret::new(0, 0))
}

/// Each listed record's cluster by its position, the first record at a
/// position deciding it, as `0x17d350`'s loop reads them: none while no
/// structure is loaded; the leaf from `leaf`'s walk of the BSP
/// `[0x4e033c]` names (in the game entry A's Rust,
/// `sim_collision_bridge::bsp::leaf_at`: on a wide map the installed wide
/// BSP's leaf), then the leaf's cluster word in the
/// structure's leaf table, which a wide map's structure keeps
/// (docs/engine/wide-geometry.md, "What the guest keeps"). A walk that
/// declines, or a leaf past the table, logs a gap and leaves its record
/// unclustered; the solid sentinel leaves it unclustered as retail does.
/// Retail has no bound: past the count it reads the bytes after the table
/// as a cluster word and places by them (`0x17d3c6`), unless they are
/// `0xffff`.
pub(crate) fn place_clusters(
    m: &mut dyn GuestMemory,
    list: &[([u32; 3], u32)],
    leaf: &mut dyn FnMut(&mut dyn GuestMemory, u32, u32) -> Result<u32, &'static str>,
) -> Result<HashMap<[u32; 3], ClusterId>, MemFault> {
    let mut placed = HashMap::new();
    if list.is_empty() || m.u16(BSP_INDEX)? == u16::MAX {
        return Ok(placed);
    }
    let bsp = m.u32(STRUCTURE_BSP)?;
    let mut leaves = Vec::with_capacity(list.len());
    for &(position, at) in list {
        match leaf(&mut *m, bsp, at) {
            Ok(l) if l != NONE => leaves.push((position, l)),
            Ok(_) => {}
            Err(why) => {
                logging::gap!((), "decals: 0x17d350: the leaf walk of the bsp at {bsp:#x} declined ({why}); the record stays unclustered");
            }
        }
    }
    let structure = m.u32(STRUCTURE)?;
    let count = m.u32(structure.wrapping_add(STRUCTURE_LEAF_COUNT))?;
    let table = m.u32(structure.wrapping_add(STRUCTURE_LEAVES))?;
    for (position, leaf) in leaves {
        if leaf >= count {
            logging::gap!((), "decals: 0x17d350: leaf {leaf} is past the structure's {count} leaves; the record stays unclustered");
            continue;
        }
        let cluster = m.u16(table.wrapping_add(leaf.wrapping_mul(8)))?;
        placed.entry(position).or_insert(ClusterId::new(widen(cluster)));
    }
    Ok(placed)
}

/// The unclustered list's head (`+0x3800`).
fn unclustered_head(d: &Decals) -> u32 {
    d.head(0, ClusterId::NONE)
}

/// `0x17d440`: the scenario's clusters released (`0x23aa70`, after `sub
/// esp,0x10; push ebx`: [`scenario_clusters`], each cluster's permanent
/// roots released as `0x17d710` releases them), then every bucket moved
/// to the unclustered list. One store step does both, in that order.
pub(crate) async fn unplace_all(cx: Cx) -> EntryResult {
    let clusters = cx.read(scenario_clusters)?;
    cx.write(|m: &mut dyn GuestMemory| {
        pool_step(m, false, |d, pool| {
            for &c in &clusters {
                d.release_permanent(pool, c);
            }
            d.unplace_all();
        })
    })?;
    Ok(Ret::new(0, 0))
}

/// `0x23aa70`, whose one caller is `0x17d440`: with the structure's
/// `+0xf4` word set, each of its `[+0x9c]` clusters (the `0xb0`-byte
/// records at `[+0xa0]`, the index a signed `u16` as retail's `movsx`)
/// whose `+0x7c` word is not `0xffff` and whose `+0x7e` count is above
/// zero, in index order: the clusters `0x17d710` is called with. A count
/// past `0x7fff`, which retail's index never reaches, stops at the last
/// index with a gap.
pub(crate) fn scenario_clusters(m: &dyn GuestMemory) -> Result<Vec<ClusterId>, MemFault> {
    let s = m.u32(STRUCTURE)?;
    let mut out = Vec::new();
    if m.u32(s.wrapping_add(0xf4))? == 0 {
        return Ok(out);
    }
    let count = m.u32(s.wrapping_add(0x9c))? as i32;
    if count > 0x7fff {
        logging::gap!((), "decals: 0x23aa70: the structure's {count} clusters are past a signed u16 index; the first 0x8000 are released");
    }
    for i in 0..count.clamp(0, 0x8000) as u32 {
        let c = m.u32(s.wrapping_add(0xa0))?.wrapping_add(i.wrapping_mul(0xb0));
        if m.u16(c.wrapping_add(0x7c))? != u16::MAX && m.u16(c.wrapping_add(0x7e))? > 0 {
            out.push(ClusterId::new(widen(i as u16)));
        }
    }
    Ok(out)
}
