//! Node matrices at tick end (docs/rewrites/sim-bridge/sim-render-split.md, "2. Node
//! matrices", slice 4). After the tick's phases, every object whose body
//! still carries the dirty-pose bit (flags bit 30) without the hold bit
//! (bit 29) has its shared node matrices built by `0x000bd090`, the tick's
//! own build (`sim_objects/pose.rs` when the native walk holds it), which
//! clears bit 30, then, if that build set bit 30 again for a model with
//! render-only nodes, the setup's own evaluation of them ([`render_only`]).
//! The object setup then finds no dirty pose, so its pose
//! request (`0x000bd610`) never evaluates at `0x000bd7b2`, and marker
//! lookup (`sim_native/marker.rs`) reads the same matrices on a host, in a
//! 640x480 window and in a 32:9 one.
//!
//! Order: object index order, an object's parent chain (body `+0x14`)
//! before the object, so an attached object composes with a parent built
//! this tick. Contract D (docs/rewrites/sim-rewrite.md,
//! section 3): retail has no camera-free order to match.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use guest_layout::datum::layout;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;

/// Object body flags (`body + 4`).
pub const BODY_FLAGS: u32 = 4;
/// Set when the node matrices are stale; `0x000bd090` clears it.
pub const DIRTY: u32 = 1 << 30;
/// Set when the pose is not to be evaluated (`palette::object_pose`).
pub const HOLD: u32 = 1 << 29;
/// The parent's handle (`body + 0x14`), `u32::MAX` for none.
pub const PARENT: u32 = 0x14;
/// Bytes per object-pool slot: salt `+0`, type `+3`, body `+8`.
pub const SLOT: u32 = 12;
/// The most slots a pool walk reads.
const MAX_SLOTS: u32 = 0x1_0000;
/// The longest parent chain followed; a longer one is a loop.
const MAX_DEPTH: usize = 32;

/// The animate (`0x000bdb60`) the render-only evaluation calls, as
/// `0x000bd7b5` does.
const ANIMATE: u32 = 0x000b_db60;

/// The graph preload `0x001dd9d0(edx graph definition; clip)`, `ret 4`: a
/// cache request for the clip's resource, which never waits.
const GRAPH_PRELOAD: u32 = 0x001d_d9d0;

pub const GUEST_CALLS: &[u32] = &[
    points::OBJECT_NODE_MATRICES.base,
    ANIMATE,
    points::OBJECT_POSE_MATRIX.base,
    points::OBJECT_TRANSFORM_COMPOSE.base,
    GRAPH_PRELOAD,
];

static PHASES: AtomicU64 = AtomicU64::new(0);
static BUILT: AtomicU64 = AtomicU64::new(0);
static LEFT_DIRTY: AtomicU64 = AtomicU64::new(0);
static RENDER_ONLY: AtomicU64 = AtomicU64::new(0);

/// The phase's counters since start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Phases that found a loaded pool.
    pub phases: u64,
    /// `0x000bd090` calls made.
    pub built: u64,
    /// Of those, objects whose bit 30 was still set after the call and
    /// after the render-only evaluation ([`render_only`]).
    pub left_dirty: u64,
    /// Render-only evaluations made: `0x000bd090` set bit 30 again for
    /// a model with render-only nodes.
    pub render_only: u64,
}

pub fn stats() -> Stats {
    Stats {
        phases: PHASES.load(Relaxed),
        built: BUILT.load(Relaxed),
        left_dirty: LEFT_DIRTY.load(Relaxed),
        render_only: RENDER_ONLY.load(Relaxed),
    }
}

/// A body's flags say its matrices are to be built.
pub fn pending(flags: u32) -> bool {
    flags & DIRTY != 0 && flags & HOLD == 0
}

/// The live body of `handle`, `None` for a dead slot or a stale salt.
fn body(m: &dyn GuestMemory, header: u32, handle: u32) -> Result<Option<u32>, MemFault> {
    let index = handle & 0xffff;
    if handle == u32::MAX || index >= m.u32(header.wrapping_add(layout::HIGH_WATER))?.min(MAX_SLOTS) {
        return Ok(None);
    }
    let slot = m.u32(header.wrapping_add(layout::DATA))?.wrapping_add(index * SLOT);
    let salt = m.u16(slot)?;
    if salt == 0 || u32::from(salt) != handle >> 16 {
        return Ok(None);
    }
    let body = m.u32(slot.wrapping_add(8))?;
    Ok((body != 0).then_some(body))
}

/// The handles to build, in build order: index order, each object's
/// pending ancestors first, each handle once. `None` before a map is
/// loaded (no pool).
pub fn plan(m: &dyn GuestMemory) -> Option<Vec<u32>> {
    let header = m.u32(points::OBJECTS.base).ok().filter(|&h| h != 0)?;
    let end = m.u32(header.wrapping_add(layout::HIGH_WATER)).ok()?.min(MAX_SLOTS);
    let data = m.u32(header.wrapping_add(layout::DATA)).ok().filter(|&d| d != 0)?;
    let mut order = Vec::new();
    let mut queued = vec![false; end as usize];
    let mut chain = Vec::new();
    for index in 0..end {
        let Ok(salt) = m.u16(data.wrapping_add(index * SLOT)) else { continue };
        if salt == 0 {
            continue;
        }
        // The object, then its parents, while each is live and pending.
        let mut at = u32::from(salt) << 16 | index;
        chain.clear();
        while chain.len() < MAX_DEPTH {
            let Ok(Some(b)) = body(m, header, at) else { break };
            let Ok(flags) = m.u32(b.wrapping_add(BODY_FLAGS)) else { break };
            if !pending(flags) || queued[(at & 0xffff) as usize] || chain.contains(&at) {
                break;
            }
            chain.push(at);
            let Ok(parent) = m.u32(b.wrapping_add(PARENT)) else { break };
            at = parent;
        }
        for &h in chain.iter().rev() {
            queued[(h & 0xffff) as usize] = true;
            order.push(h);
        }
    }
    Some(order)
}

/// The phase. `reserve` is the stack kept below the entry; each build goes
/// below it. Returns the objects built.
pub async fn run(cx: &Cx, reserve: u32) -> Result<usize, EntryError> {
    let Some(order) = cx.read(|m| plan(m)) else { return Ok(0) };
    PHASES.fetch_add(1, Relaxed);
    let mut built = 0;
    for handle in order {
        // An earlier build can have moved or cleared it.
        let flags_at = |m: &dyn GuestMemory| -> Option<u32> {
            let header = m.u32(points::OBJECTS.base).ok()?;
            let b = body(m, header, handle).ok()??;
            Some(b.wrapping_add(BODY_FLAGS))
        };
        let Some(at) = cx.read(|m| flags_at(m)) else { continue };
        if !pending(cx.read(|m| m.u32(at))?) {
            continue;
        }
        cx.call(GuestCall::new(points::OBJECT_NODE_MATRICES.base).reserve(reserve).args([handle])).await?;
        built += 1;
        BUILT.fetch_add(1, Relaxed);
        // `0x000bd090` sets bit 30 again (`0x000bd365`) when its node
        // mask left the model's render-only nodes out; retail's setup
        // builds those at `0x000bd7b2`. Build them here, as it does.
        if let Some(eval) = cx.read(|m| render_only(m, handle)) {
            eval.run(cx, reserve).await?;
            RENDER_ONLY.fetch_add(1, Relaxed);
        }
        let still = cx.read(|m| flags_at(m).and_then(|at| m.u32(at).ok()));
        if still.is_some_and(|f| f & DIRTY != 0) {
            LEFT_DIRTY.fetch_add(1, Relaxed);
        }
    }
    Ok(built)
}

/// A speaking unit's overlay clips to request: `(graph definition, clip)`
/// for each of the facial clip (state `+0x30`), track clip (`+0x34`) and
/// channel clip (`+0x5c`) whose index half (`+0x32`, `+0x36`, `+0x5e`) is
/// set, for every biped or vehicle (slot type
/// 0 or 1) with an orientation block and a graph on its manager. An index
/// half of `0xffff` names no clip.
///
/// Retail's setup requests these (`0x0010e7b3`, `0x0010e7e3`) and then
/// samples them with the blocking get `0x001237e0`. The native setup never
/// loads (docs/rewrites/sim-bridge/sim-render-split.md, "6. Render
/// scratch and stamps"), so the tick end requests them and the get finds
/// them resident by the time the unit speaks. The guest cache is outside
/// the simulation's state.
pub fn overlay_preloads(m: &dyn GuestMemory) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let Ok(header) = m.u32(points::OBJECTS.base) else { return out };
    if header == 0 {
        return out;
    }
    let Ok(end) = m.u32(header.wrapping_add(layout::HIGH_WATER)) else { return out };
    let Ok(data) = m.u32(header.wrapping_add(layout::DATA)) else { return out };
    for index in 0..end.min(MAX_SLOTS) {
        let slot = data.wrapping_add(index * SLOT);
        let (Ok(salt), Ok(kind), Ok(body)) = (m.u16(slot), m.u8(slot.wrapping_add(3)), m.u32(slot.wrapping_add(8))) else {
            continue;
        };
        if salt == 0 || kind > 1 || body == 0 {
            continue;
        }
        if let Some(found) = unit_preloads(m, body) {
            out.extend(found);
        }
    }
    out
}

/// One unit's [`overlay_preloads`].
fn unit_preloads(m: &dyn GuestMemory, body: u32) -> Option<Vec<(u32, u32)>> {
    if m.u16(body.wrapping_add(0x112)).ok()? == 0xffff || m.u8(body.wrapping_add(0xb3)).ok()? != 0 {
        return None;
    }
    let block = |field: u32| -> Option<u32> {
        let offset = signed(m, body.wrapping_add(field)).ok()? as i32;
        (offset >= 0).then(|| body.wrapping_add(offset as u32))
    };
    let state = block(0x33e)?;
    let manager = block(0x12a)?;
    let graph = m.u32(manager.wrapping_add(0x68)).ok().filter(|&g| g != u32::MAX)?;
    let definition = tag_data(m, graph).ok().filter(|&d| d != 0)?;
    let mut clips = Vec::new();
    for field in [0x30, 0x34, 0x5c] {
        let clip = m.u32(state.wrapping_add(field)).ok()?;
        if clip >> 16 != 0xffff {
            clips.push((definition, clip));
        }
    }
    Some(clips)
}

/// Request every [`overlay_preloads`] clip (`0x001dd9d0`).
pub async fn preload_overlays(cx: &Cx, reserve: u32) -> Result<usize, EntryError> {
    let wanted = cx.read(|m| overlay_preloads(m));
    for &(definition, clip) in &wanted {
        cx.call(GuestCall::new(GRAPH_PRELOAD).reserve(reserve).edx(definition).args([clip])).await?;
    }
    Ok(wanted.len())
}

/// Tag data of `handle` (`[TAG_ENTRIES] + index * 16 + 8`).
fn tag_data(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let tags = m.u32(points::TAG_ENTRIES.base)?;
    m.u32(tags.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))
}

fn signed(m: &dyn GuestMemory, at: u32) -> Result<u32, MemFault> {
    Ok(m.u16(at)? as i16 as i32 as u32)
}

/// The setup's pose evaluation (`0x000bd610`, `0x000bd790`..`0x000bd907`)
/// for one object: animate the model's render-only nodes (the node mask
/// at the model definition's `+0xa4`, the nodes `0x000bd090` left out)
/// into the object's orientation block, then build each of those nodes'
/// matrices and compose it with its parent's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderOnly {
    handle: u32,
    body: u32,
    /// The model definition's render-only node mask (`+0xa4`, 8 words).
    mask: u32,
    /// The render model's tag data (pushed `[esp+0x18]`).
    render_model: u32,
    /// The manager (`body + [body+0x12a]`).
    manager: u32,
    /// The orientation block (`body + [body+0x112]`), `0x20` bytes a node.
    orientations: u32,
    /// The shared node matrices (`body + [body+0x116]`), `0x34` a node.
    matrices: u32,
    /// Nodes in the orientation block (`[body+0x110] >> 5`).
    count: u32,
}

/// What `0x000bd610` checks before its evaluation, for an object whose
/// build left bit 30 set: an orientation block (`0x000bd635`), `+0xb3`
/// clear (`0x000bd654`), a model (`0x000bd682`), bit 30 set and bit 29
/// clear (`0x000bd6f1`, `0x000bd711`), and not a biped holding `+0x34b`
/// (`0x000bd72d`). The section test (`0x000bd750`) is the view's; every
/// such object is built, as a setup that drew a render-only section would.
/// `None` for anything that does not read.
pub fn render_only(m: &dyn GuestMemory, handle: u32) -> Option<RenderOnly> {
    let header = m.u32(points::OBJECTS.base).ok()?;
    let body = body(m, header, handle).ok()??;
    let flags = m.u32(body.wrapping_add(BODY_FLAGS)).ok()?;
    if !pending(flags) || m.u16(body.wrapping_add(0x112)).ok()? == 0xffff || m.u8(body.wrapping_add(0xb3)).ok()? != 0 {
        return None;
    }
    let definition = tag_data(m, m.u32(body).ok()?).ok()?;
    let model = m.u32(definition.wrapping_add(0x38)).ok()?;
    if model == u32::MAX {
        return None;
    }
    let model = tag_data(m, model).ok()?;
    let render_model = tag_data(m, m.u32(model.wrapping_add(4)).ok()?).ok()?;
    let kind = u32::from(m.u8(definition).ok()?);
    if 1u32.wrapping_shl(kind) & 1 != 0 && m.u8(body.wrapping_add(0x34b)).ok()? != 0 {
        return None;
    }
    let at = |field: u32| signed(m, body.wrapping_add(field)).map(|o| body.wrapping_add(o)).ok();
    Some(RenderOnly {
        handle,
        body,
        mask: model.wrapping_add(0xa4),
        render_model,
        manager: at(0x12a)?,
        orientations: at(0x112)?,
        matrices: at(0x116)?,
        count: signed(m, body.wrapping_add(0x110)).ok()? >> 5,
    })
}

impl RenderOnly {
    /// `0x000bd7a5`..`0x000bd907`. The speaking path (`0x000bd7e1`) builds
    /// into a static copy instead; the display overlay
    /// (`native_scene_lists/setup/overlay.rs`) makes that copy from these
    /// matrices, so they are always built here.
    pub async fn run(self, cx: &Cx, reserve: u32) -> Result<(), EntryError> {
        let flags = self.body.wrapping_add(BODY_FLAGS);
        cx.write(|m| -> Result<(), MemFault> { m.set_u32(flags, m.u32(flags)? & !DIRTY) })?;
        cx.call(
            GuestCall::new(ANIMATE)
                .reserve(reserve)
                .eax(self.count)
                .ecx(self.mask)
                .edx(self.handle)
                .args([self.render_model, self.manager, self.orientations]),
        )
        .await?;
        let (mask, nodes) = cx.read(|m| -> Result<_, MemFault> {
            let mut mask = [0u32; 8];
            for (i, w) in mask.iter_mut().enumerate() {
                *w = m.u32(self.mask.wrapping_add(i as u32 * 4))?;
            }
            Ok((mask, m.u32(self.render_model.wrapping_add(0x4c))?))
        })?;
        for node in 1..self.count.min(256) {
            if mask[(node >> 5) as usize] & 1 << (node & 31) == 0 {
                continue;
            }
            let out = self.matrices.wrapping_add(node * 0x34);
            let def = nodes.wrapping_add(node * 0x60);
            let orientation = self.orientations.wrapping_add(node * 0x20);
            cx.call(
                GuestCall::new(points::OBJECT_POSE_MATRIX.base)
                    .reserve(reserve)
                    .esi(def)
                    .edx(out)
                    .args([out, orientation]),
            )
            .await?;
            let parent = cx.read(|m| signed(m, def.wrapping_add(4)))?;
            cx.call(
                GuestCall::new(points::OBJECT_TRANSFORM_COMPOSE.base)
                    .reserve(reserve)
                    .ecx(self.matrices.wrapping_add(parent.wrapping_mul(0x34)))
                    .edx(out)
                    .args([out]),
            )
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
