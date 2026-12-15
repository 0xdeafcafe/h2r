//! The async entries: `add_chain` (`0x17ee20`) and the lifecycle functions
//! that call the pool's allocator or the level (docs/engine/sim-effects/decal-builder-port.md,
//! "The entry and its hooks").
//!
//! Each runs the store's Rust between guest calls. A step gathers the store
//! from the arena, runs, and scatters it back ([`super::arena`]); the
//! allocator's calls it could not make wait in [`GuestPool`] and are made
//! after it, at retail's stack depth.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_effects::decal_build::emit::{EmitArgs, emit};
use sim_effects::decal_build::frame::frame_build_own;
use sim_effects::decal_build::gather::{GatherArgs, gather};
use sim_effects::decal_build::setup::{SetupArgs, setup};
use sim_effects::decal_build::{
    Basis, ClipScratch, ClusterId, DecalRng, DecalWorld, DrawCache, Fpu, Frame, Placement, Refusal, SurfaceId, WorkList,
    flags,
};
use sim_effects::decals::{DecalLimits, Decals, NONE};

use super::arena::{self, Arena};
use super::world::{GuestPool, GuestWorld, Services, STAMP_WRAP, read_bitmap, read_decal_tag, read_time, tag_data, widen};
use super::{
    ALLOCATE, BSP_INDEX, GEOMETRY, POINT_LEAF, RELEASE, RELEASE_ALL, RENUMBER, RNG, SCENARIO_CLUSTERS, STRUCTURE,
    STRUCTURE_BSP, TEXTURE_GET, TEXTURE_REQUEST, TEXTURE_STAMP, publish,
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
}

/// What a step that ended with the pool's calls waiting returns.
struct Released {
    allocations: Vec<u32>,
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
    };
    let limits = DecalLimits::RETAIL;
    let mut fpu = env.fpu();
    let mut cache = DrawCache::default();
    let mut built = false;
    let mut tag = call.tag;
    loop {
        let placement = cx.read(|m: &dyn GuestMemory| read_placement(m, call.placement_at))?;
        if placement.cluster.is_none() {
            break;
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
            if !resident(&cx, &call, bitmap, image).await? {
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

        // `0x180f12..0x180f1f`: the allocation, at emit's depth.
        let emit_reserve = reserve(call.entry, call.a.wrapping_sub(depth::EMIT));
        let made = match bytes {
            Some(bytes) => {
                let g = word(&cx, GEOMETRY)?;
                let r = cx.call(GuestCall::new(ALLOCATE).args([g, bytes, 1]).reserve(emit_reserve)).await?;
                Some((r.eax, bytes))
            }
            None => None,
        };

        // Emit, over the store.
        let out = cx.write(|m: &mut dyn GuestMemory| -> Result<(Result<u32, Refusal>, Released), MemFault> {
            let Some((arena, mut decals)) = arena::gather(m, true)? else {
                let allocations = made.map(|(a, _)| a).into_iter().collect();
                return Ok((Err(Refusal::Unresolved), Released { allocations }));
            };
            let (rng_at, mut rng) = read_rng(m)?;
            let cell = RefCell::new(m);
            let world = call.world(&cell, services, env);
            let mut pool = GuestPool { mem: &cell, made, released: Vec::new(), renumbered: false };
            let eargs = EmitArgs { tag, placement: &placement, matrix: call.matrix.as_ref(), forced: call.scenario };
            let r = emit(&world, &mut decals, &mut pool, &mut rng, &mut fpu, &eargs, &frame, &soup, &mut cache);
            if r.is_ok() && world.flood_declined.get() {
                // The flood's gap is logged: the decal goes.
                if let Some((allocation, _)) = made {
                    decals.release(&mut pool, allocation);
                }
            }
            if let Some((allocation, _)) = pool.made.take() {
                // Emit refused before it took the allocation.
                pool.released.push(allocation);
            }
            let released = std::mem::take(&mut pool.released);
            drop(pool);
            drop(world);
            let m = cell.into_inner();
            m.set_u32(rng_at, rng.seed())?;
            arena::scatter(m, &arena, &decals)?;
            publish(m, decals);
            Ok((r, Released { allocations: released }))
        })?;
        let (r, released) = out;
        give_back(&cx, &released, emit_reserve).await?;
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
async fn resident(cx: &Cx, call: &Call, bitmap: u32, image: i16) -> Result<bool, EntryError> {
    let img = cx.read(|m: &dyn GuestMemory| -> Result<u32, MemFault> {
        let data = tag_data(m, bitmap)?;
        Ok(m.u32(data + 0x48)?.wrapping_add((i32::from(image) * 0x74) as u32))
    })?;
    let fresh = cx.read(|m: &dyn GuestMemory| -> Result<bool, MemFault> {
        Ok(m.i32(img + 0x70)? > m.i32(TEXTURE_STAMP)? && m.u32(img + 0x50)? != 0)
    })?;
    if fresh {
        return Ok(true);
    }
    let r = reserve(call.entry, call.a.wrapping_sub(depth::RESIDENCY));
    let got = cx.call(GuestCall::new(TEXTURE_GET).esi(img).edx(2).xmm1(0).reserve(r)).await?;
    if got.eax != 0 {
        return Ok(true);
    }
    let asked = cx.call(GuestCall::new(TEXTURE_REQUEST).args([img, 2]).xmm1(0).reserve(r)).await?;
    Ok(asked.eax != 0)
}

/// `0x13d830` for each allocation the step released, in order (`ebx` the
/// allocation, `edi` the allocator).
async fn give_back(cx: &Cx, released: &Released, reserve: u32) -> Result<(), EntryError> {
    for &allocation in &released.allocations {
        let g = word(cx, GEOMETRY)?;
        cx.call(GuestCall::new(RELEASE).ebx(allocation).edi(g).reserve(reserve)).await?;
    }
    Ok(())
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

/// The store's step over the pool: `f` with a [`GuestPool`], then the
/// releases it queued.
fn pool_step(
    m: &mut dyn GuestMemory,
    vertices: bool,
    renumbered: bool,
    f: impl FnOnce(&mut Decals, &mut GuestPool<'_, '_>),
) -> Result<Released, MemFault> {
    let out = with_store(m, vertices, |decals, cell, _| {
        let mut pool = GuestPool { mem: cell, made: None, released: Vec::new(), renumbered };
        f(decals, &mut pool);
        std::mem::take(&mut pool.released)
    })?;
    Ok(Released { allocations: out.unwrap_or_default() })
}

/// `0x43990`'s first half, for a step that bumps the stamp: the renumber
/// `0x13d230` (`eax` the allocator) when the stamp is at its wrap.
async fn renumber_at_wrap(cx: &Cx, reserve: u32) -> Result<bool, EntryError> {
    let g = word(cx, GEOMETRY)?;
    if word(cx, g + 0x38)? != STAMP_WRAP {
        return Ok(false);
    }
    cx.call(GuestCall::new(RENUMBER).eax(g).reserve(reserve)).await?;
    Ok(true)
}

fn valid(cx: &Cx) -> Result<bool, MemFault> {
    cx.read(|m: &dyn GuestMemory| -> Result<bool, MemFault> {
        let h = m.u32(super::DECALS)?;
        Ok(h != 0 && m.u8(h + 0x29)? != 0)
    })
}

/// `DECALS_UPDATE` (`0x17d690`), each tick: the stamp (`0x43990`, its
/// renumber at `0x17d69f`'s depth), each live root's lifetime, and the
/// releases at `0x17cd76`'s depth.
pub(crate) async fn update(cx: Cx, env: Env) -> EntryResult {
    if !valid(&cx)? {
        return Ok(Ret::new(0, 0));
    }
    let Some(time) = cx.read(read_time)? else {
        return Ok(logging::gap!(Ret::new(0, 0), "decals: the tick update has no game time ([0x510c54] is null)"));
    };
    // `push edi; push esi; call 0x43990; push esi; push edi`.
    let renumbered = renumber_at_wrap(&cx, 0x14).await?;
    let mut fpu = env.fpu();
    let released = cx.write(|m: &mut dyn GuestMemory| pool_step(m, true, renumbered, |d, pool| d.update(pool, &time, &mut fpu)))?;
    // `0x17d690` (4 pushes), `0x17cc60` (2), `0x17ccd0` (4), three returns.
    give_back(&cx, &released, 0x30).await?;
    Ok(Ret::new(0, 0))
}

/// `0x17d520`: the kept flags dropped, the stamp bumped (inline, its
/// renumber at `0x17d53f`), every root not permanent released.
pub(crate) async fn flush(cx: Cx) -> EntryResult {
    let renumbered = renumber_at_wrap(&cx, 0x10).await?;
    let released = cx.write(|m: &mut dyn GuestMemory| pool_step(m, false, renumbered, |d, pool| d.flush(pool)))?;
    give_back(&cx, &released, 0x10).await?;
    Ok(Ret::new(0, 0))
}

/// `0x17d710` (`ret 4`, the cluster a `u16` on the stack): a cluster's
/// permanent roots released.
pub(crate) async fn release_permanent(cx: Cx) -> EntryResult {
    let cluster = ClusterId::new(widen(cx.arg(0)? as u16));
    let released = cx.write(|m: &mut dyn GuestMemory| pool_step(m, false, false, |d, pool| d.release_permanent(pool, cluster)))?;
    give_back(&cx, &released, 0x14).await?;
    Ok(Ret::new(0, 4))
}

/// `DECALS_DISPOSE_FROM_OLD_MAP` (`0x17d330`): both flags dropped
/// (`0x17d5f0(1)`), every allocation released by the allocator
/// (`0x13d2b0`, whose owner callback `0x43820` deletes each chain), the
/// array no longer valid.
pub(crate) async fn dispose_map(cx: Cx) -> EntryResult {
    cx.write(|m: &mut dyn GuestMemory| with_store(m, false, |d, _, _| d.drop_flags(true)))?;
    let g = word(&cx, GEOMETRY)?;
    cx.call(GuestCall::new(RELEASE_ALL).eax(g)).await?;
    cx.write(|m: &mut dyn GuestMemory| -> Result<(), MemFault> {
        let h = m.u32(super::DECALS)?;
        m.set_u8(h + 0x29, 0)
    })?;
    super::invalidate();
    Ok(Ret::new(0, 0))
}

/// `0x17d350`: each unclustered record placed by the structure's leaf
/// (`0x14a280`, `eax` 0, `ecx` `[0x4e033c]`, `edx` the record's position)
/// and the leaf's cluster (`[[0x4e0348]+0x30] + leaf * 8`), when the
/// structure is loaded (`[0x4686c4]` not `0xffff`).
pub(crate) async fn place_unclustered(cx: Cx) -> EntryResult {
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
    let mut placed: HashMap<[u32; 3], ClusterId> = HashMap::new();
    for (position, at) in list {
        if cx.read(|m: &dyn GuestMemory| m.u16(BSP_INDEX))? == u16::MAX {
            continue;
        }
        let bsp = word(&cx, STRUCTURE_BSP)?;
        // `sub esp,8; push edi; push ebx; push ebp; push esi`.
        let r = cx.call(GuestCall::new(POINT_LEAF).eax(0).ecx(bsp).edx(at).reserve(0x18)).await?;
        if r.eax == NONE {
            continue;
        }
        let cluster = cx.read(|m: &dyn GuestMemory| -> Result<u16, MemFault> {
            let leaves = m.u32(m.u32(STRUCTURE)? + 0x30)?;
            m.u16(leaves.wrapping_add(r.eax.wrapping_mul(8)))
        })?;
        placed.entry(position).or_insert(ClusterId::new(widen(cluster)));
    }
    cx.write(|m: &mut dyn GuestMemory| {
        with_store(m, false, |d, _, _| d.place_unclustered(|p| placed.get(p).copied().unwrap_or(ClusterId::NONE)))
    })?;
    Ok(Ret::new(0, 0))
}

/// The unclustered list's head (`+0x3800`).
fn unclustered_head(d: &Decals) -> u32 {
    d.head(0, ClusterId::NONE)
}

/// `0x17d440`: the scenario's clusters released (`0x23aa70`, after `sub
/// esp,0x10; push ebx`), then every bucket moved to the unclustered list.
pub(crate) async fn unplace_all(cx: Cx) -> EntryResult {
    cx.call(GuestCall::new(SCENARIO_CLUSTERS).reserve(0x14)).await?;
    cx.write(|m: &mut dyn GuestMemory| with_store(m, false, |d, _, _| d.unplace_all()))?;
    Ok(Ret::new(0, 0))
}
