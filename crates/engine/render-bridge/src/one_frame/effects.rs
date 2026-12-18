//! The main view's effects (docs/engine/native-render/objects/native-particles.md, "The
//! per-view update" and "From the update to the walk"): what the guest's
//! visibility pass `0x00040e90` does for the effects at
//! `0x00040ec0`..`0x00040ed8` (the list resets) and `0x00040f18`..`0x00040f2a`
//! (the update), which the native views no longer run, the view's
//! contrail walk (`0x00042b20` at `0x0002c18d`) and the effect entries of
//! the sorted dispatch `0x0001e370` (particles, contrails, light volumes
//! and lightning), which the native views do not run either.
//!
//! Contrails: the walk queues each drawn channel through `0x00043740`,
//! whose polygon entry's handler `0x00035b00` the dispatch here replaces
//! ([`draw_contrail`]): the setup's material, then the dynamic upload
//! `0x0004b220`, whose publish the host makes a ribbon of. Light volumes
//! (`0x0004f010`) and lightning (`0x000508d0`) run their own handler, which
//! reaches the sprite leaf `0x0004f7e0` (`crate::native_billboards`).
//!
//! A system's per-view update `0x00174420` draws nothing itself: for each
//! location it keeps, it queues the location. A definition whose shader
//! has layer 15 (bit `0x8000`) takes a sorted entry (`0x0001e4e0` at
//! `0x001748cc`, handler `0x00173c90`, payload the system and the
//! location); any other layer, an item of scene list 0 (`0x00040e30` at
//! `0x00174902`, draw `0x00173d80`). The sorted dispatch calls the handler,
//! which draws the location through `0x00174f80` and its definition's
//! singleton (`[vtable + 0x2c]`, `prt3` `0x002242b0` to `0x002243c0`), the
//! only caller of the particle walk `0x00175610`. Without [`draw`] no walk
//! runs and no particle is published. A `PRTM` singleton's draw
//! (`0x00224d90`) is made in Rust, its particles drawn by the particle
//! model stage in the dispatch's order ([`draw_model`]).
//!
//! A stop (a system the selection does not read) is a gap, logged once;
//! the systems after it are not updated this view.

use std::sync::atomic::{AtomicU64, Ordering};

use engine::render::light_gather::first_person_effects::{self as fx, Stop};
use engine::light_constants::Fpu;
use engine::render::light_gather::first_person_items as lists;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

static VIEWS: AtomicU64 = AtomicU64::new(0);
static UPDATES: AtomicU64 = AtomicU64::new(0);
static STOPPED: AtomicU64 = AtomicU64::new(0);
static SYSTEMS: AtomicU64 = AtomicU64::new(0);
static UNSEEN: AtomicU64 = AtomicU64::new(0);
static SORTED_DRAWS: AtomicU64 = AtomicU64::new(0);
static LAYER_ITEMS: AtomicU64 = AtomicU64::new(0);
static CONTRAILS_QUEUED: AtomicU64 = AtomicU64::new(0);
static CONTRAIL_DRAWS: AtomicU64 = AtomicU64::new(0);
static LIGHT_VOLUMES: AtomicU64 = AtomicU64::new(0);
static LIGHTNING: AtomicU64 = AtomicU64::new(0);
static MODEL_PARTICLES: AtomicU64 = AtomicU64::new(0);

/// The sorted handler `0x00174420` queues a location under (`0x001748be`).
pub const SORTED_PARTICLES: u32 = 0x0017_3c90;
/// The scene-list-0 draw it queues one under otherwise (`0x001748ec`).
pub const LAYER_PARTICLES: u32 = 0x0017_3d80;
/// `0x00137bd0` (EDX a `prt3` or `PRTM` tag): the group's singleton
/// definition object, the tag set in it (`[vtable + 0x50]`); 0 for another
/// group.
pub const DEFINITION_OBJECT: u32 = 0x0013_7bd0;
/// The `prt3` singleton's draw at `[vtable + 0x2c]` (`0x00174fc6`),
/// thiscall `(system, location, layer, 0)`, `ret 0x10`: to `0x002243c0`,
/// the walk with callback `0x00224550`.
pub const DRAW: u32 = 0x0022_42b0;
/// The `PRTM` singleton's draw (to `0x00224db0`, the walk with callback
/// `0x00224fd0`), thiscall like [`DRAW`]. Not called: its device setup
/// (the shader begin, the vertex program and stream) has no native
/// answer. Its prologue and walk are made in Rust and the particle model
/// stage draws the particles ([`draw_model`]).
pub const MODEL_DRAW: u32 = 0x0022_4d90;
/// The layer `0x00173c90` draws in (`0x00173c9c`).
const LAYER: u32 = 0xf;
/// A scene list's item (`0x0003ba44`..`0x0003ba53`): the draw at `+4`.
const ITEM: u32 = 0x18;

/// The contrail polygon handler `0x0003_5b00`, the sorted handler of the
/// entries the contrail queue [`CONTRAIL_QUEUE`] makes through `0x0001e5e0`.
pub const CONTRAIL_ROWS: u32 = 0x0003_5b00;
/// The light volume's (`MGS2`) sorted handler, stdcall `(data)`, `ret 4`,
/// queued by `0x00042850`.
pub const LIGHT_VOLUME_ROWS: u32 = 0x0004_f010;
/// The lightning's (`tdtl`) sorted handler, stdcall `(data)`, `ret 4`,
/// queued by `0x000429a0`.
pub const LIGHTNING_ROWS: u32 = 0x0005_08d0;
/// An effect's beam (`0x00156e10`), queued by `0x00157020`.
pub const BEAM_ROWS: u32 = 0x0015_6e10;
/// `0x00043740` (ESI the contrail, EBX its definition, the channel on the
/// stack, `ret 4`): queues the channel's polygon entry (`0x0001e5e0`, the
/// handler [`CONTRAIL_ROWS`], the builder `0x00042cf0`, the setup
/// `0x00043720`).
pub const CONTRAIL_QUEUE: u32 = 0x0004_3740;
/// The contrail setup the queue gives its entries.
pub const CONTRAIL_SETUP: u32 = 0x0004_3720;
/// The ribbon builder the queue gives its entries (`0x00042cf0`, stdcall
/// `(stream, bytes, context)`, `ret 0xc`).
pub const CONTRAIL_BUILD: u32 = native_render::effect_geometry::CONTRAIL_BUILD;
/// Where the contrail handler's call of the dynamic upload returns to.
const CONTRAIL_RETURN: u32 = 0x0003_5b81;
/// The dynamic upload's push words for a draw, its five header words
/// included, are fewer than this (`0x0004b23e`).
const PUSH_WORDS: u32 = 0x800;
/// The staged upload's frame: its return address and five arguments,
/// padded.
const STAGE_FRAME: u32 = 0x20;
/// Bytes [`stage_contrail`] stages below the frame's reserve: the frame,
/// then the largest stream the upload draws.
const STAGE: u32 = STAGE_FRAME + PUSH_WORDS * 4;
/// The contrail walk `0x00042b20`'s mask at `0x0002c18b` (`push -13`):
/// every channel layer but 2 and 3.
pub const CONTRAIL_MASK: u32 = 0xffff_fff3;
/// The contrail data array (`[0x004ea944]`): `+0x38` its count, `+0x44`
/// its records, `+0x48` its used bits.
const CONTRAILS: u32 = 0x004e_a944;
/// The tag instances (`[0x004e3b44]`, 16 bytes a tag, the definition at
/// `+8`).
const TAG_INSTANCES: u32 = 0x004e_3b44;
/// A contrail record's size (`lea eax, [ebp + ebp*8]` times 8).
const CONTRAIL: u32 = 0x48;

/// Image entries [`draw`] calls, besides the definition `0x001751d0`
/// ([`fx::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    DEFINITION_OBJECT,
    DRAW,
    CONTRAIL_QUEUE,
    CONTRAIL_BUILD,
    LIGHT_VOLUME_ROWS,
    LIGHTNING_ROWS,
];

/// The main view's list resets (`0x00040ec0`..`0x00040ed8`, the view kind
/// `[vis + 0x2a78]` 0): scene list 0's count, layers and first item, and
/// the sorted list's end and mark. The frame makes them before the first
/// person's effects, which in the game queue after them (`0x0003fdf0`
/// runs after the main view's pass).
pub(super) fn reset_lists(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for at in [
        lists::LIST + 4,
        lists::LIST + 0xc,
        lists::LIST + 8,
        lists::SORTED_COUNT,
        lists::SORTED_MARK,
    ] {
        m.set_u32(at, 0)?;
    }
    Ok(())
}

/// The sorted list's end (`[0x004b6280]`): after the first person's
/// effects, where the main view's rows start.
pub(super) fn sorted_end(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    m.u32(lists::SORTED_COUNT)
}

/// Updates the effects for the view being drawn, after its visibility has
/// marked the clusters.
pub(super) async fn update(cx: &Cx) -> Result<(), EntryError> {
    VIEWS.fetch_add(1, Ordering::Relaxed);
    match fx::main_view(cx, cx.entry().esp).await {
        Ok(walked) => {
            SYSTEMS.fetch_add(u64::from(walked.systems), Ordering::Relaxed);
            UNSEEN.fetch_add(u64::from(walked.unseen), Ordering::Relaxed);
            UPDATES.fetch_add(u64::from(walked.updates), Ordering::Relaxed);
            Ok(())
        }
        Err(Stop::Entry(e)) => Err(e),
        Err(Stop::Refused(why)) => {
            STOPPED.fetch_add(1, Ordering::Relaxed);
            crate::gap::once(format_args!("one_frame: effects update: {why:?}"));
            Ok(())
        }
    }
}

/// The view's contrails queued ([`queue_contrails`], `0x00042b20` at
/// `0x0002c18d`), then the sorted dispatch's effect entries (`0x0001e370`,
/// its loop `0x0001e3d0`..`0x0001e404`): the main view's rows
/// (`first_person..end`, the dispatch at `0x0002c19a`), then the first
/// person's (`0..first_person`, at `0x00040870`), each range in the
/// comparator's order. A row is drawn by its handler ([`draw_row`]):
/// particles, contrails, light volumes and lightning; the geometry rows
/// are not this pass's. Scene list 0's particle items are counted: no
/// layer draw takes them, a gap.
pub(super) async fn draw(cx: &Cx, view: u8, first_person: u32, fpu: Fpu) -> Result<(), EntryError> {
    queue_contrails(cx).await?;
    let end = cx.read(sorted_end)?.min(lists::SORTED_CAPACITY);
    let first_person = first_person.min(end);
    let mut drawn = 0;
    for (first, end, owner) in [(first_person, end, None), (0, first_person, Some(view))] {
        // The first person's rows are the weapon's own effects: their
        // particles are placed from this view's camera and ride with the gun.
        // The main view's rows are the world's (projectiles' contrails and
        // light volumes): they go to the game view, though the first
        // person has opened its view by now (`crate::scene_step::push_effect`).
        crate::native_particle_walk::set_origin(owner);
        crate::scene_step::set_world_effects(owner.is_none());
        let rows = draw_rows(cx, first, end, view, fpu).await;
        crate::scene_step::set_world_effects(false);
        crate::native_particle_walk::set_origin(None);
        drawn += rows?;
    }
    SORTED_DRAWS.fetch_add(drawn, Ordering::Relaxed);
    let items = cx.read(layer_items)?;
    if items != 0 {
        LAYER_ITEMS.fetch_add(items, Ordering::Relaxed);
        crate::gap::once(
            "one_frame: particle items of scene list 0 (draw 0x00173d80) have no layer draw",
        );
    }
    Ok(())
}

async fn draw_rows(cx: &Cx, first: u32, end: u32, view: u8, fpu: Fpu) -> Result<u64, EntryError> {
    if first >= end {
        return Ok(0);
    }
    let Some(order) = cx.read(|m| crate::native_scene_lists::dispatch_order(m, first, end)) else {
        crate::gap::once(format_args!(
            "one_frame: sorted particle rows {first}..{end} do not sort"
        ));
        return Ok(0);
    };
    let mut drawn = 0;
    for (position, row) in order.into_iter().enumerate() {
        drawn += u64::from(draw_row(cx, position as u32, u32::from(row), view, fpu).await?);
    }
    Ok(drawn)
}

/// Row `row` as the dispatch calls its handler (`0x0001e3e3`, `call ecx`
/// with the entry's `+0x24`, the payload): whether it drew a particle
/// location.
async fn draw_row(cx: &Cx, position: u32, row: u32, view: u8, fpu: Fpu) -> Result<bool, EntryError> {
    let (entries, handler, data) = cx.read(|m| -> Result<_, MemFault> {
        let entries = m.u32(lists::SORTED_ENTRIES)?;
        let entry = entries.wrapping_add(row * lists::SORTED_ENTRY);
        Ok((entries, m.u32(entry.wrapping_add(0x20))?, entry.wrapping_add(0x24)))
    })?;
    match handler {
        SORTED_PARTICLES => {
            let (system, location) =
                cx.read(|m| Ok::<_, MemFault>((m.u32(data)?, m.u32(data.wrapping_add(4))?)))?;
            draw_location(cx, system, location, view, fpu).await
        }
        CONTRAIL_ROWS => {
            draw_contrail(cx, data).await?;
            Ok(false)
        }
        LIGHT_VOLUME_ROWS | LIGHTNING_ROWS => {
            // Each draws its samples through the sprite leaf `0x0004f7e0`
            // (`native_billboards`), which makes them billboards.
            let counter = if handler == LIGHT_VOLUME_ROWS { &LIGHT_VOLUMES } else { &LIGHTNING };
            counter.fetch_add(1, Ordering::Relaxed);
            // The dispatch's registers at `call ecx` (0x0001e3f1): EBX the
            // entries (`mov ebx,[4B6288h]` 0x1e3da), ESI the loop position,
            // EDI 0 (`xor edi,edi` 0x1e3c2).
            cx.call(GuestCall::new(handler).ebx(entries).esi(position).edi(0).args([data]).reserve(fx::RESERVE))
                .await?;
            Ok(false)
        }
        BEAM_ROWS => {
            crate::gap::once("one_frame: sorted effect beams (0x00156e10) have no stage");
            Ok(false)
        }
        _ => Ok(false),
    }
}

/// The contrail walk `0x00042b20` with [`CONTRAIL_MASK`]: every used
/// record of the contrail array, in index order, and of each its four
/// channels (the words at `+0x30`) every one with two points or more
/// whose definition's layer (`+0x18`) is in the mask, queued by
/// [`CONTRAIL_QUEUE`]. The guest's walk runs in the view's slot 9, which
/// the native views do not run. Returns the channels queued.
pub(super) async fn queue_contrails(cx: &Cx) -> Result<u32, EntryError> {
    let mut queued = 0;
    let mut next = cx.read(|m| next_contrail(m, 0))?;
    while let Some(index) = next {
        let (record, definition) = cx.read(|m| contrail(m, index))?;
        for channel in 0..4 {
            if cx.read(|m| channel_queued(m, record, definition, channel, CONTRAIL_MASK))? {
                let call = GuestCall::new(CONTRAIL_QUEUE)
                    .esi(record)
                    .ebx(definition)
                    // The walk's channel counter (`xor edi,edi` 0x42b9d,
                    // `push edi` 0x42bbf, `inc edi` 0x42bc9).
                    .edi(channel)
                    .args([channel])
                    .reserve(fx::RESERVE);
                cx.call(call).await?;
                queued += 1;
            }
        }
        next = cx.read(|m| next_contrail(m, index + 1))?;
    }
    CONTRAILS_QUEUED.fetch_add(u64::from(queued), Ordering::Relaxed);
    Ok(queued)
}

/// The first used contrail at or after `from` (`0x0016bc00`, the array's
/// bits at `+0x48` up to its count `+0x38`).
fn next_contrail(m: &dyn GuestMemory, from: u32) -> Result<Option<u32>, MemFault> {
    let array = m.u32(CONTRAILS)?;
    let count = m.u32(array.wrapping_add(0x38))? as i32;
    let bits = m.u32(array.wrapping_add(0x48))?;
    for index in from..u32::try_from(count).unwrap_or(0) {
        if m.u32(bits.wrapping_add(index / 32 * 4))? & (1 << (index % 32)) != 0 {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

/// Contrail `index`'s record and its definition (the tag instance of the
/// record's `+4`).
fn contrail(m: &dyn GuestMemory, index: u32) -> Result<(u32, u32), MemFault> {
    let array = m.u32(CONTRAILS)?;
    let record = m
        .u32(array.wrapping_add(0x44))?
        .wrapping_add((index & 0xffff) * CONTRAIL);
    let tag = m.u32(record.wrapping_add(4))? & 0xffff;
    let definition = m.u32(m.u32(TAG_INSTANCES)?.wrapping_add(tag * 16 + 8))?;
    Ok((record, definition))
}

/// Whether the walk queues `channel` of the contrail `record`
/// (`0x00042ba3`..`0x00042bbd`): the definition's layer in `mask` (`shl`
/// by its low five bits), and the channel's point count (signed) 2 or
/// more.
fn channel_queued(m: &dyn GuestMemory, record: u32, definition: u32, channel: u32, mask: u32) -> Result<bool, MemFault> {
    let layer = u32::from(m.u8(definition.wrapping_add(0x18))?) & 31;
    if mask & (1 << layer) == 0 {
        return Ok(false);
    }
    Ok(m.u16(record.wrapping_add(0x30 + 2 * channel))? as i16 >= 2)
}

/// The contrail polygon handler `0x00035b00` for the entry data `data`
/// (the entry's `+0x24`): the setup `[data]` with the vertex context
/// `data + 0x1c` (`0x00043720`, whose material the host makes,
/// `crate::effect_materials::contrail_setup`), then what the dynamic
/// upload `0x0004b220` does with it (ECX the stride `[data + 0x14]`; `0`,
/// the primitive `[data + 0xc]`, the count `[data + 0x18]`, the builder
/// `[data + 4]`, the context), made here: [`stage_contrail`]. The handler's
/// device setup (`0x00016b10`, the declaration of `[data + 0x10]`,
/// `0x0001c6b0`, `0x0001c710`, `0x0001cf50`) is not made: the ribbon takes
/// its material from the setup's inputs and its format from the builder,
/// not the device. A setup, a builder or a post (`[data + 8]`) the queue
/// does not give is a gap and the row is not drawn.
async fn draw_contrail(cx: &Cx, data: u32) -> Result<(), EntryError> {
    let words = cx.read(|m| -> Result<[u32; 7], MemFault> {
        let mut w = [0; 7];
        for (k, v) in w.iter_mut().enumerate() {
            *v = m.u32(data.wrapping_add(4 * k as u32))?;
        }
        Ok(w)
    })?;
    let [setup, builder, post, primitive, _declaration, stride, count] = words;
    if (setup != 0 && setup != CONTRAIL_SETUP) || post != 0 || builder != CONTRAIL_BUILD {
        crate::gap::once(format_args!(
            "one_frame: contrail row setup {setup:#x} builder {builder:#x} post {post:#x} not the queue's"
        ));
        return Ok(());
    }
    let context = data.wrapping_add(0x1c);
    if setup != 0 {
        cx.write(|m| crate::effect_materials::contrail_setup(m, context));
    }
    if stage_contrail(cx, Upload { stride, primitive, count, builder, context }).await? {
        CONTRAIL_DRAWS.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

/// The contrail polygon handler's call of the dynamic upload (`0x00035b7c`).
#[derive(Clone, Copy)]
struct Upload {
    stride: u32,
    primitive: u32,
    count: u32,
    builder: u32,
    context: u32,
}

/// The dynamic upload `0x0004b220` for the contrail handler's call, without
/// the push buffer. The guest reserves its words in the device's push
/// buffer first (`0x0001cf50`, then `0x003fae10`, which reaches
/// `D3D_MakeRequestedSpace`), and only then reaches the sites the host
/// draws at (`EFFECT_QUAD_READY`, `EFFECT_PUBLISH`); the native views have
/// no push buffer, so the reserve is a gap there. This stages the call
/// below the frame's reserve instead ([`STAGE`]): the helper's frame (the
/// return address `0x00035b81`, its five stack arguments) and a stream of
/// the words its builder writes. A stream of `0x800` words or more with
/// its five header words is drawn by neither (`0x0004b23e`). The builder
/// (stdcall `(stream, bytes, context)`, `ret 0xc`) fills the stream, and
/// the host draws it as `EFFECT_PUBLISH` would
/// (`crate::native_particles::draw_staged`). Whether it was drawn.
async fn stage_contrail(cx: &Cx, up: Upload) -> Result<bool, EntryError> {
    let bytes = up.stride.wrapping_mul(up.count);
    if (bytes >> 2) + 5 >= PUSH_WORDS {
        return Ok(false);
    }
    let frame = cx.entry().esp.wrapping_sub(fx::RESERVE + STAGE);
    let stream = frame.wrapping_add(STAGE_FRAME);
    cx.write(|m| -> Result<(), MemFault> {
        for (k, w) in [CONTRAIL_RETURN, 0, up.primitive, up.count, up.builder, up.context].into_iter().enumerate() {
            m.set_u32(frame.wrapping_add(4 * k as u32), w)?;
        }
        Ok(())
    })?;
    let build = GuestCall::new(up.builder)
        .args([stream, bytes, up.context])
        .reserve(fx::RESERVE + STAGE);
    cx.call(build).await?;
    let drawn = cx.write(|m| crate::native_particles::draw_staged(m, frame, stream));
    if !drawn {
        crate::gap::once("one_frame: no host draws the contrail's stream");
    }
    Ok(drawn)
}

/// `0x00173c90` for `system` and `location`: `0x00174f80` (ESI the system)
/// with the location, layer 15 and 0. The definition (`0x001751d0`), its
/// singleton (`0x00137bd0` of the definition's `+4`), and the singleton's
/// draw. The draw's `c[15]` around it (`0x0016e210`, `0x00025ca0`,
/// `0x00175056`) is device state no stage reads
/// (docs/engine/native-render/world/native-world.md, "Per-view constants"), so it is not made.
/// A `PRTM` singleton's draw is made in Rust ([`draw_model`]).
/// Whether the draw was made; a singleton or draw not known is a gap.
async fn draw_location(cx: &Cx, system: u32, location: u32, view: u8, fpu: Fpu) -> Result<bool, EntryError> {
    let definition = cx
        .call(
            GuestCall::new(fx::DEFINITION)
                .ecx(system)
                .reserve(fx::RESERVE),
        )
        .await?
        .eax;
    let tag = cx.read(|m| m.u32(definition.wrapping_add(4)))?;
    let object = cx
        .call(
            GuestCall::new(DEFINITION_OBJECT)
                .edx(tag)
                .reserve(fx::RESERVE),
        )
        .await?
        .eax;
    if object == 0 {
        crate::gap::once(format_args!(
            "one_frame: sorted particle tag {tag:#x} has no singleton"
        ));
        return Ok(false);
    }
    let draw = cx.read(|m| m.u32(m.u32(object)?.wrapping_add(0x2c)))?;
    if draw == MODEL_DRAW {
        draw_model(cx, object, system, location, view, fpu)?;
        return Ok(true);
    }
    if draw != DRAW {
        crate::gap::once(format_args!(
            "one_frame: sorted particle draw {draw:#x} not known"
        ));
        return Ok(false);
    }
    let call = GuestCall::new(draw)
        .ecx(object)
        .args([system, location, LAYER, 0])
        .reserve(fx::RESERVE);
    cx.call(call).await?;
    Ok(true)
}

/// The `PRTM` singleton `object`'s draw ([`MODEL_DRAW`]) for `system` at
/// `location`, made in Rust: `0x00224d90` takes the model's data
/// (`mov eax, [ecx + 8]`) into `0x00224db0`, whose prologue and walk
/// `native_particle_walk::walk_model` makes over [`MODEL_SCRATCH`] bytes
/// below the frame's reserve (no guest code runs; the guest draw's device
/// setup, `0x0001c590`..`0x0001bbf0`, is the stage's). The walk's particles
/// go to the particle model stage for game view `view`, in the sorted
/// dispatch's order (`native_particle_models::draw`), under `fpu`.
///
/// [`MODEL_SCRATCH`]: crate::native_particle_walk::MODEL_SCRATCH
fn draw_model(cx: &Cx, object: u32, system: u32, location: u32, view: u8, fpu: Fpu) -> Result<(), EntryError> {
    use crate::native_particle_walk::{MODEL_SCRATCH, walk_model};
    let model = cx.read(|m| m.u32(object.wrapping_add(8)))?;
    let scratch = cx.entry().esp.wrapping_sub(fx::RESERVE + MODEL_SCRATCH);
    let particles = cx.write(|m| walk_model(m, scratch, system, location, model, fpu.mxcsr, fpu.x87_control));
    MODEL_PARTICLES.fetch_add(particles.len() as u64, Ordering::Relaxed);
    if !particles.is_empty() {
        let instances = crate::native_particle_models::instances(&particles);
        cx.read(|m| crate::native_particle_models::draw(m, view, &instances));
    }
    Ok(())
}

/// Scene list 0's particle items (`[0x004c1a48]`, from its first `+0xc`
/// to its count `+4`, the draw [`LAYER_PARTICLES`]).
fn layer_items(m: &dyn GuestMemory) -> Result<u64, MemFault> {
    let (count, first, items) = (
        m.u32(lists::LIST + 4)?,
        m.u32(lists::LIST + 0xc)?,
        m.u32(lists::LIST + 0x14)?,
    );
    let mut n = 0;
    for i in first..count {
        if m.u32(items.wrapping_add(i * ITEM + 4))? == LAYER_PARTICLES {
            n += 1;
        }
    }
    Ok(n)
}

/// `render.scene`: views whose effects were updated
/// (`scene_effect_views`), the active particle systems their selection
/// walked (`scene_effect_systems`) and of those the ones its cluster test
/// passed by (`scene_effect_unseen`), particle systems given their per-view
/// update (`scene_effect_system_updates`), views that stopped at a
/// system they do not read (`scene_effect_stopped`), sorted particle
/// locations drawn through their definition's draw
/// (`scene_effect_sorted_draws`), scene list 0's particle items left
/// undrawn (`scene_effect_layer_items`), contrail channels queued
/// (`scene_effect_contrails_queued`) and drawn
/// (`scene_effect_contrail_draws`), and light volume and lightning rows
/// whose handler ran (`scene_effect_light_volumes`,
/// `scene_effect_lightning`), then the sprite leaf's own: sprites pushed
/// and calls refused by cause (`crate::native_billboards::counters`).
pub fn counters() -> Vec<(String, u64)> {
    [
        ("scene_effect_contrails_queued", &CONTRAILS_QUEUED),
        ("scene_effect_contrail_draws", &CONTRAIL_DRAWS),
        ("scene_effect_light_volumes", &LIGHT_VOLUMES),
        ("scene_effect_lightning", &LIGHTNING),
        ("scene_effect_views", &VIEWS),
        ("scene_effect_systems", &SYSTEMS),
        ("scene_effect_unseen", &UNSEEN),
        ("scene_effect_system_updates", &UPDATES),
        ("scene_effect_stopped", &STOPPED),
        ("scene_effect_sorted_draws", &SORTED_DRAWS),
        ("scene_effect_layer_items", &LAYER_ITEMS),
        ("scene_effect_model_particles", &MODEL_PARTICLES),
    ]
    .into_iter()
    .map(|(name, n)| (name.to_owned(), n.load(Ordering::Relaxed)))
    .chain(crate::native_billboards::counters())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;
    /// The dynamic upload the contrail handler calls (`0x0004b220`).
    use native_render::effect_geometry::DYNAMIC_DRAW;

    const STACK: u32 = 0x0030_0000;
    const ROWS: u32 = 0x0060_0000;
    const ITEMS: u32 = 0x0061_0000;
    const DEFINITION: u32 = 0x0062_0000;
    const OBJECT: u32 = 0x0063_0000;
    const VTABLE: u32 = 0x0063_0100;
    const TAG: u32 = 0xe123_0007;
    const CAMERA: u32 = 0x004b_9da0;
    /// The game's floating-point state.
    const FPU: Fpu = Fpu { mxcsr: 0x1f80, x87_control: 0x027f };

    /// Four rows: 0 a geometry entry, 1 and 3 the main view's particles
    /// (row 3 farther), 2 the first person's (the first person's rows are
    /// `0..1`, so row 0 is its, not drawn).
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x2000)
            .map(0x004b_0000, 0x0002_0000)
            .map(ROWS, 0x1000)
            .map(ITEMS, 0x100);
        g.map(DEFINITION, 0x100).map(OBJECT, 0x200);
        g.put_u32(lists::SORTED_ENTRIES, ROWS)
            .put_u32(lists::SORTED_COUNT, 4);
        let row = |g: &mut FakeGuest, i: u32, handler: u32, depth: f32| {
            let e = ROWS + i * lists::SORTED_ENTRY;
            g.put_u32(e, 3)
                .put_f32(e + 4, depth)
                .put_u32(e + 0x20, handler);
            g.put_u32(e + 0x24, 0x0070_0000 + i)
                .put_u32(e + 0x28, 0x0080_0000 + i);
        };
        row(&mut g, 0, SORTED_PARTICLES, 1.0);
        row(&mut g, 1, SORTED_PARTICLES, -1.0);
        row(&mut g, 2, 0x0004_1020, -3.0);
        row(&mut g, 3, SORTED_PARTICLES, -2.0);
        g.put_f32(CAMERA, 0.0);
        g.put_u32(DEFINITION + 4, TAG)
            .put_u32(OBJECT, VTABLE)
            .put_u32(VTABLE + 0x2c, DRAW);
        // Scene list 0: one particle item among two.
        g.put_u32(lists::LIST + 4, 2)
            .put_u32(lists::LIST + 0xc, 0)
            .put_u32(lists::LIST + 0x14, ITEMS);
        g.put_u32(ITEMS + 4, 0x0004_d0b0)
            .put_u32(ITEMS + ITEM + 4, LAYER_PARTICLES);
        // An empty contrail array.
        g.map(0x004e_0000, 0x0001_0000).map(ARRAY, 0x1000);
        g.put_u32(CONTRAILS, ARRAY)
            .put_u32(ARRAY + 0x44, ARRAY + 0x100)
            .put_u32(ARRAY + 0x48, ARRAY + 0x80);
        g
    }

    const ARRAY: u32 = 0x0064_0000;
    const TAGS: u32 = 0x0065_0000;
    const SHOWN: u32 = 0x0066_0000;
    const HIDDEN: u32 = 0x0066_0100;

    /// Three contrails, the second unused: the first's definition is on
    /// layer 0 (in the mask), its channels 2, 1, 3 and -1 points; the
    /// third's on layer 2 (masked out), with points.
    fn contrails(g: &mut FakeGuest) {
        g.map(TAGS, 0x100).map(SHOWN, 0x200);
        g.put_u32(ARRAY + 0x38, 3).put_u32(ARRAY + 0x80, 0b101);
        g.put_u32(TAG_INSTANCES, TAGS)
            .put_u32(TAGS + 5 * 16 + 8, SHOWN)
            .put_u32(TAGS + 6 * 16 + 8, HIDDEN);
        g.put_u32(SHOWN + 0x18, 0).put_u32(HIDDEN + 0x18, 2);
        let record = |i: u32| ARRAY + 0x100 + i * CONTRAIL;
        g.put_u32(record(0) + 4, 0xe000_0005)
            .put_u32(record(0) + 0x30, 0x0001_0002)
            .put_u32(record(0) + 0x34, 0xffff_0003);
        g.put_u32(record(2) + 4, 0xe000_0006)
            .put_u32(record(2) + 0x30, 0x0005_0005);
    }

    /// The walk queues each used contrail's channels of two points or
    /// more whose definition's layer is in the mask, in order, as
    /// `0x00042b20` calls `0x00043740`.
    #[test]
    fn the_contrail_walk_queues_the_masked_channels_of_two_points_or_more() {
        let mut g = guest();
        contrails(&mut g);
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                let queued = queue_contrails(&cx).await?;
                Ok(Ret::new(queued, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(run.result, Ok(Ret::new(2, 0)));
        let queued: Vec<_> = run
            .calls
            .iter()
            .filter(|c| c.target == CONTRAIL_QUEUE)
            .map(|c| (c.esi, c.ebx, c.args.clone()))
            .collect();
        let first = Some(ARRAY + 0x100);
        assert_eq!(queued, [(first, Some(SHOWN), vec![0]), (first, Some(SHOWN), vec![2])]);
        let mut g = guest();
        contrails(&mut g);
        assert!(!channel_queued(&g, ARRAY + 0x100, SHOWN, 0, 1 << 3).unwrap(), "a layer out of the mask");
        g.put_u8(SHOWN + 0x18, 0x23);
        assert!(channel_queued(&g, ARRAY + 0x100, SHOWN, 0, 1 << 3).unwrap(), "the shift takes five bits");
    }

    /// A staged upload the host was handed: its frame's six words and its
    /// stream.
    type Staged = ([u32; 6], Vec<u32>);

    #[derive(Default)]
    struct Host {
        cuts: std::sync::atomic::AtomicU32,
        staged: std::sync::Mutex<Vec<Staged>>,
    }
    impl crate::native_particles::Host for Host {
        fn try_dynamic(&self, mem: &mut dyn GuestMemory, esp: u32, data: Option<u32>) -> bool {
            let data = data.expect("a staged upload is a publish");
            let frame: [u32; 6] = std::array::from_fn(|k| mem.u32(esp + 4 * k as u32).unwrap());
            let words = frame[3] * 0x18 / 4;
            let stream = (0..words).map(|k| mem.u32(data + 4 * k).unwrap()).collect();
            self.staged.lock().unwrap().push((frame, stream));
            true
        }
        fn material_cut(&self, _: &mut dyn GuestMemory, kind: crate::effect_materials::Kind) -> Result<(), &'static str> {
            assert_eq!(kind, crate::effect_materials::Kind::Contrail);
            self.cuts.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn publish(&self, _: &mut dyn GuestMemory, _: crate::native_particles::Producer, _: u32) {}
        fn finish(&self, _: &mut dyn GuestMemory, _: crate::native_particles::Producer) {}
    }

    /// The push-buffer reserve `0x0004b220` runs before its builder
    /// (`0x0001cf50`, `0x003fae10`): in the native views it reaches
    /// `D3D_MakeRequestedSpace`, which has no device, so any of them faults.
    /// The builder writes its word index plus the context, for each word.
    fn contrail_callee(c: &GuestCall, m: &mut dyn GuestMemory) -> Regs {
        assert!(
            ![DYNAMIC_DRAW, 0x0001_cf50, 0x003f_ae10, 0x003f_aae0].contains(&c.target),
            "the push reserve {:#x} ran: D3D_MakeRequestedSpace has no device in the native views",
            c.target
        );
        if c.target == CONTRAIL_BUILD {
            let [stream, bytes, context] = c.args[..] else { panic!("builder args {:?}", c.args) };
            for k in 0..bytes / 4 {
                m.set_u32(stream + 4 * k, context + k).unwrap();
            }
        }
        callee(c, m)
    }

    /// The rows are drawn by their handler in the dispatch's order: a
    /// contrail through its setup's material and its builder into a stream
    /// the host draws (the dynamic upload's push reserve never runs), a
    /// light volume and a lightning by their own handler with the payload;
    /// a beam is a gap.
    #[test]
    fn contrail_light_volume_and_lightning_rows_are_drawn_by_their_handler() {
        let host = std::sync::Arc::new(Host::default());
        crate::native_particles::set_host(host.clone());
        let mut g = guest();
        g.map(STACK - 0x4000, 0x3000);
        g.put_u32(lists::SORTED_COUNT, 5);
        let handlers = [(0, LIGHTNING_ROWS, -4.0), (1, CONTRAIL_ROWS, -5.0), (2, BEAM_ROWS, -3.0), (3, LIGHT_VOLUME_ROWS, -2.0), (4, CONTRAIL_ROWS, -1.0)];
        for (i, handler, depth) in handlers {
            let e = ROWS + i * lists::SORTED_ENTRY;
            g.put_u32(e, 3).put_f32(e + 4, depth).put_u32(e + 0x20, handler);
        }
        // Two contrail entries as `0x0001e5e0` builds them: the setup, the
        // builder, no post, the primitive, the declaration, the stride and
        // the count; the second has no setup.
        for (i, setup, count) in [(1, CONTRAIL_SETUP, 8), (4, 0, 6)] {
            let data = ROWS + i * lists::SORTED_ENTRY + 0x24;
            for (k, w) in [setup, 0x0004_2cf0, 0, 4, 0x28, 0x18, count].into_iter().enumerate() {
                g.put_u32(data + 4 * k as u32, w);
            }
        }
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                draw(&cx, 0, 0, FPU).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, contrail_callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        let data = |i: u32| ROWS + i * lists::SORTED_ENTRY + 0x24;
        let stream = STACK - fx::RESERVE - STAGE + STAGE_FRAME;
        let drawn: Vec<_> = run
            .calls
            .iter()
            .filter(|c| [CONTRAIL_BUILD, LIGHT_VOLUME_ROWS, LIGHTNING_ROWS, BEAM_ROWS].contains(&c.target))
            .map(|c| (c.target, c.args.clone()))
            .collect();
        assert_eq!(
            drawn,
            [
                (CONTRAIL_BUILD, vec![stream, 8 * 0x18, data(1) + 0x1c]),
                (LIGHTNING_ROWS, vec![data(0)]),
                (LIGHT_VOLUME_ROWS, vec![data(3)]),
                (CONTRAIL_BUILD, vec![stream, 6 * 0x18, data(4) + 0x1c]),
            ],
            "farthest first; the beam is not called"
        );
        let build = run.calls.iter().find(|c| c.target == CONTRAIL_BUILD).unwrap();
        assert!(build.esp(STACK) < stream - STAGE_FRAME, "the builder's frame is below the staged upload");
        let staged = host.staged.lock().unwrap().clone();
        let expected = |i: u32, count: u32| {
            let context = data(i) + 0x1c;
            ([CONTRAIL_RETURN, 0, 4, count, CONTRAIL_BUILD, context], (0..count * 6).map(|k| context + k).collect::<Vec<_>>())
        };
        assert_eq!(staged, [expected(1, 8), expected(4, 6)], "the helper's frame and the builder's stream, as EFFECT_PUBLISH hands them");
        assert_eq!(host.cuts.load(Ordering::Relaxed), 1, "the material of the one setup");
    }

    /// A stream of `0x800` push words or more with its header is drawn by
    /// neither the guest's upload nor here: the builder is not called.
    #[test]
    fn a_contrail_stream_past_the_push_limit_is_not_built() {
        let host = std::sync::Arc::new(Host::default());
        crate::native_particles::set_host(host.clone());
        let mut g = guest();
        g.map(STACK - 0x4000, 0x3000);
        g.put_u32(lists::SORTED_COUNT, 1).put_u32(ROWS + 0x20, CONTRAIL_ROWS);
        // 0x154 vertices of 0x18 bytes: 0x7f8 words, 0x7fd with the header.
        let data = ROWS + 0x24;
        for (k, w) in [0, CONTRAIL_BUILD, 0, 4, 0x28, 0x18, 0x154].into_iter().enumerate() {
            g.put_u32(data + 4 * k as u32, w);
        }
        let run = entry::testing::run(&body0, g, Regs { esp: STACK, ..Default::default() }, contrail_callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(run.calls.iter().filter(|c| c.target == CONTRAIL_BUILD).count(), 1, "0x7fd words are drawn");
        let mut g = run.guest;
        g.put_u32(data + 0x18, 0x155);
        let run = entry::testing::run(&body0, g, Regs { esp: STACK, ..Default::default() }, contrail_callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert!(run.calls.iter().all(|c| c.target != CONTRAIL_BUILD), "0x800 words are not");
        assert_eq!(host.staged.lock().unwrap().len(), 1);
    }

    fn body0(cx: Cx) -> EntryFuture {
        Box::pin(async move {
            draw(&cx, 0, 0, FPU).await?;
            Ok(Ret::new(0, 0))
        })
    }

    /// A contrail row whose setup or post is not the queue's is a gap and
    /// not drawn.
    #[test]
    fn a_contrail_row_not_the_queues_is_not_drawn() {
        let mut g = guest();
        g.put_u32(lists::SORTED_COUNT, 1);
        g.put_u32(ROWS + 0x20, CONTRAIL_ROWS).put_u32(ROWS + 0x24, 0x0012_3456);
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                draw(&cx, 0, 0, FPU).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert!(run.calls.iter().all(|c| c.target != DYNAMIC_DRAW && c.target != 0x0012_3456));
    }

    fn body(cx: Cx) -> EntryFuture {
        Box::pin(async move {
            draw(&cx, 0, 1, FPU).await?;
            Ok(Ret::new(0, 0))
        })
    }

    thread_local! {
        /// The walk origin at each particle draw.
        static ORIGINS: std::cell::RefCell<Vec<Option<u8>>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn callee(c: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
        if c.target == DRAW {
            ORIGINS.with(|o| o.borrow_mut().push(crate::native_particle_walk::origin()));
        }
        let eax = match c.target {
            fx::DEFINITION => DEFINITION,
            DEFINITION_OBJECT => OBJECT,
            _ => 0,
        };
        Regs {
            eax,
            ..Default::default()
        }
    }

    /// The first person's rows are its weapon's effects: their walks are
    /// answered under the view's origin, the main view's under none, and the
    /// origin is cleared after.
    #[test]
    fn the_first_persons_particle_walks_are_marked_with_their_view() {
        ORIGINS.with(|o| o.borrow_mut().clear());
        let regs = Regs { esp: STACK, ..Default::default() };
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                draw(&cx, 3, 1, FPU).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, guest(), regs, callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(ORIGINS.with(|o| o.borrow().clone()), [None, None, Some(3)]);
        assert_eq!(crate::native_particle_walk::origin(), None);
    }

    #[test]
    fn the_main_views_sorted_particles_draw_in_order_before_the_first_persons() {
        let run = entry::testing::run(
            &body,
            guest(),
            Regs {
                esp: STACK,
                ..Default::default()
            },
            callee,
        );
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        let draws: Vec<_> = run
            .calls
            .iter()
            .filter(|c| c.target == DRAW)
            .map(|c| (c.ecx, c.args.clone()))
            .collect();
        assert_eq!(
            draws,
            [
                (Some(OBJECT), vec![0x0070_0003, 0x0080_0003, LAYER, 0]),
                (Some(OBJECT), vec![0x0070_0001, 0x0080_0001, LAYER, 0]),
                (Some(OBJECT), vec![0x0070_0000, 0x0080_0000, LAYER, 0]),
            ],
            "the main view's rows farthest first, then the first person's; the geometry row is not this pass's"
        );
        let first = &run.calls[..2];
        assert_eq!(
            (first[0].target, first[0].ecx),
            (fx::DEFINITION, Some(0x0070_0003))
        );
        assert_eq!(
            (first[1].target, first[1].edx),
            (DEFINITION_OBJECT, Some(TAG))
        );
        assert_eq!(
            run.guest.u32(lists::SORTED_COUNT).unwrap(),
            4,
            "the dispatch leaves the list"
        );
    }

    #[test]
    fn a_singleton_draw_not_known_is_not_called() {
        let mut g = guest();
        g.put_u32(VTABLE + 0x2c, 0x0012_3456);
        let run = entry::testing::run(
            &body,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            callee,
        );
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert!(run.calls.iter().all(|c| c.target != 0x0012_3456));
    }

    /// The `PRTM` draw is never called (its device setup is the stage's):
    /// its prologue and walk are made here, over the scratch below the
    /// frame's reserve, for the model `0x00224d90` reads at the singleton's
    /// `+8`.
    #[test]
    fn a_particle_models_draw_is_walked_here_and_not_called() {
        use crate::native_particle_walk::MODEL_SCRATCH;
        const SYSTEM: u32 = 0x0052_0000;
        const LOCATION: u32 = 0x0052_1000;
        const MODEL: u32 = 0x0052_2000;
        const TAG_TABLE: u32 = 0x0052_3000;
        let mut g = guest();
        // What the walk reads, as `native_particle_walk`'s tests give it:
        // the globals, tag 0 of no group, a location with no emitter.
        g.map(0x0045_0000, 0x0010_0000);
        g.put_u32(engine::function_eval::constant::ONE, 1.0f32.to_bits())
            .put_u32(engine::particle_walk::TAGS, TAG_TABLE)
            .put_u32(LOCATION + 4, u32::MAX);
        g.put_u32(VTABLE + 0x2c, MODEL_DRAW).put_u32(OBJECT + 8, MODEL);
        // Row 0 alone draws, the model's location.
        for i in [1, 3] {
            g.put_u32(ROWS + i * lists::SORTED_ENTRY + 0x20, 0);
        }
        g.put_u32(ROWS + 0x24, SYSTEM).put_u32(ROWS + 0x28, LOCATION);
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, callee);
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert!(run.calls.iter().all(|c| c.target != MODEL_DRAW && c.target != DRAW));
        // The prologue's block and the draw record, in the scratch.
        let scratch = STACK - fx::RESERVE - MODEL_SCRATCH;
        let at = |o: u32| run.guest.u32(scratch + o).unwrap();
        assert_eq!((at(0x48), at(0x4c)), (SYSTEM, LOCATION));
        assert_eq!((at(0x60), at(0x64)), (MODEL, u32::MAX));
    }

    #[test]
    fn scene_list_zeros_particle_items_are_counted() {
        assert_eq!(layer_items(&guest()).unwrap(), 1);
    }

    #[test]
    fn the_views_list_resets_clear_both_lists() {
        let mut g = guest();
        g.put_u32(lists::SORTED_MARK, 2)
            .put_u32(lists::LIST + 8, 0x8000);
        reset_lists(&mut g).unwrap();
        for at in [
            lists::LIST + 4,
            lists::LIST + 8,
            lists::LIST + 0xc,
            lists::SORTED_COUNT,
            lists::SORTED_MARK,
        ] {
            assert_eq!(g.u32(at).unwrap(), 0, "{at:#x}");
        }
        assert_eq!(g.u32(lists::LIST + 0x14).unwrap(), ITEMS, "the items stay");
    }
}
