//! Path references (lane 11): `210020` to `210d60`, and the path state's heap `271e50` to `271fd0`
//! (docs/engine/sim-ai/ai-boundary.md, "Lanes for B"; docs/engine/sim-ai/ai-port-plan.md, "Lane 3").
//!
//! A path reference ([`PathRefs`], `[0x4f93a0]`) names an object that carries a frame of reference: a moving
//! piece of the level (a kind 6 or 7 object) whose own frames place the points of the paths on it. A point
//! with a sector word (the 16 bytes of [`Located`]: three floats and the reference, none when it is in the
//! world's own frame) is carried into the world by the frame its reference names.
//!
//! ```text
//! the level's areas (net +0x34, 0x1c bytes each)   an object's body (kind 6: +0x130, kind 7: +0x1d4 names its area)
//!   each area lists 4-byte items: (reference, axis a, axis b)
//!        │  2101d0 (per object, 210280 for all)             ▲
//!        ▼                                                  │ the object, the frame's index, the axes
//!   PathRefs entry ──────────────────────────────────── frame of the object (body +0x116, 0x34 bytes each)
//!        │
//!        ├─ 2104b0 2105b0   a point or a direction out of the frame   (210d60 permutes the axes, 142570 142640 carry it)
//!        ├─ 210690 210770   a point or a direction into the frame     (142700 1427f0 undo it, 210d10 permutes the axes)
//!        └─ 210850 and the distances 210970 210a30 210ac0 210b60, the differences 210be0 210c90
//! ```
//!
//! The three float functions are all SSE sums of squares, each in the order its code has (the names of the
//! components in the docs below are the sums' order, not the memory's). The distances that end in `fsqrt`
//! (`210970`, `210ac0`) take the root on the x87 and give it as the `f32` the callers store.
//!
//! The path state's heap (`271e50`, `271ef0`, `271fd0`) is the open list of the sector-graph search: up to `0x3ff`
//! entries of a node and its key from `state + 0x110b2` (four bytes each, entry 1 the root), the count at
//! `+0x110b0`, and in each node's record (`0x44` bytes from `+0xf0`) the entry that holds it. These are retail's
//! bodies over the guest block; [`super::state`] calls them at retail's limits and keeps its own list past them.
//! `271ef0` and `271fd0` are entries that replace the guest's bodies, through [`super::state`]; their only callers,
//! `271630` and `2713f0`, are ports, so no lifted code calls them. `271e50` is not an entry: its callers are
//! `271630` and `271fd0`.
//!
//! The ports read and write the pathfinding element, the path state and the guest's own words where they are,
//! as the path island does ([`super::gm`]); the object bodies, the references and the vocalisations are the
//! stores'.

use guest_layout::Off;
use sim_world::Handle;

use super::gm::{r8, r16, r32, w16};
use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::fp;
use crate::foreign;
use crate::l2::NONE;
use crate::records::{DialogueGlobals, PathRefs, Vocalisation};
use crate::store::Ai;
use crate::x;
use crate::x::obj::Frame;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x210020, "path::refs::ai_dialogue_queue_handle_object_deleted"),
    (0x210130, "path::refs::ai_dialogue_queue_flush"),
    (0x210180, "path::refs::ai_dialogue_queue_obsess"),
    (0x2101d0, "path::refs::environment_object_refresh_reference_frame"),
    (0x210280, "path::refs::ai_refresh_reference_frames"),
    (0x210310, "path::refs::ai_reference_frame_get"),
    (0x2103d0, "path::refs::ai_reference_frame_handle_deleted_object"),
    (0x210420, "path::refs::ai_point3d_new"),
    (0x2104b0, "path::refs::ai_reference_frame_transform_point"),
    (0x2105b0, "path::refs::ai_reference_frame_transform_vector"),
    (0x210690, "path::refs::ai_reference_frame_inverse_transform_point"),
    (0x210770, "path::refs::ai_reference_frame_inverse_transform_vector"),
    (0x210850, "path::refs::ai_point_get_position"),
    (0x2108a0, "path::refs::sector_find_reference_frame"),
    (0x210970, "path::refs::ai_distance3d"),
    (0x210a30, "path::refs::ai_distance_squared3d"),
    (0x210ac0, "path::refs::f210ac0"),
    (0x210b60, "path::refs::f210b60"),
    (0x210be0, "path::refs::ai_vector_from_points3d"),
    (0x210c90, "path::refs::f210c90"),
    (0x210d10, "path::refs::f210d10"),
    (0x210d60, "path::refs::inverse_project_point3d"),
    (0x271e50, "path::refs::path_heap_bubble_up"),
    (0x271ef0, "path::refs::path_heap_bubble_down"),
    (0x271fd0, "path::refs::path_heap_insert"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x271ef0, Sig::new(&[Reg::Eax, Reg::Ecx], 0, RetKind::None), thunk_path_heap_bubble_down).replaces_guest().reads_no_tags(),
    Entry::new(0x271fd0, Sig::new(&[Reg::Eax], 2, RetKind::None), thunk_path_heap_insert).replaces_guest().reads_no_tags(),
];

type EntryFuture<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `271ef0`'s entry: the position is `bx`, sign extended (retail's `movsx ecx, bx` of the `ecx` it was given).
fn thunk_path_heap_bubble_down<'a>(cx: &'a mut AiCx<'_>, a: &'a Args) -> EntryFuture<'a> {
    Box::pin(async move {
        super::state::sift_down(cx, a.eax(), i32::from(a.ecx() as u16 as i16));
        Ret::none()
    })
}

/// `271fd0`.
fn thunk_path_heap_insert<'a>(cx: &'a mut AiCx<'_>, a: &'a Args) -> EntryFuture<'a> {
    Box::pin(async move {
        let node = super::state::index_of_word(a.stack(0) as u16);
        super::state::push(cx, a.eax(), node, i32::from(a.stack(1) as u16 as i16));
        Ret::none()
    })
}

/// `[0x4e0348]`: the structure bsp; `+0xc4` is a count and `+0xc8` the pathfinding element.
const BSP: u32 = 0x004e_0348;
/// `[0x4e0350]`: the word `2960e0` lists the AI points' objects from.
const AI_POINTS: u32 = 0x004e_0350;
/// `[0x4e6948]`: the engine's state; the byte at `+0x1121` gates `210180`.
const ENGINE: u32 = 0x004e_6948;
/// `[0x4f939c]`: the dialogue globals.
const DIALOGUE: u32 = 0x004f_939c;
/// The static tables `210d10` and `210d60` index: six rows of three words.
const AXES_TABLE: u32 = 0x0044_0b94;
const AXES_TABLE_B: u32 = 0x0044_0bb8;

/// The words of an object's body these functions read.
const BODY_AREA_KIND_6: Off<i16> = Off::new(0x130);
const BODY_AREA_KIND_7: Off<i16> = Off::new(0x1d4);
/// The size in bytes of the frames block (`/ 0x34` is how many frames), and the signed offset of its first.
const BODY_FRAMES_SIZE: Off<i16> = Off::new(0x114);
const BODY_FRAMES_AT: Off<i16> = Off::new(0x116);
/// The signed offset of the block whose word `+0x1c` holds an object's vocalisation.
const BODY_VOCALISATION_AT: Off<i16> = Off::new(0x342);
const FRAME_BYTES: i32 = 0x34;

/// The path state's heap: the count word, the first entry (a node word, then a key word), and a node's record.
const HEAP_COUNT: u32 = 0x110b0;
const HEAP_ENTRIES: u32 = 0x110b2;
const HEAP_NODES: u32 = 0xf0;
const NODE_BYTES: i32 = 0x44;
/// The count the heap stops taking entries at.
const HEAP_LIMIT: i16 = 0x400;

/// A point and the path reference whose frame it is in: retail's 16 bytes (three floats, the reference's word at
/// `+0xc`). A `sector` of -1 is the world's own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Located {
    pub point: [f32; 3],
    pub sector: i16,
}

impl Located {
    /// A point in the world's own frame.
    pub const fn world(point: [f32; 3]) -> Self {
        Self { point, sector: -1 }
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `d.x*d.x + d.z*d.z + d.y*d.y`, the sum the same-frame distances make (`x` first, `y` last).
fn sum_xzy(d: [f32; 3]) -> f32 {
    (d[0] * d[0] + d[2] * d[2]) + d[1] * d[1]
}

/// `d.z*d.z + d.y*d.y + d.x*d.x`, the sum the two-frame distances make.
fn sum_zyx(d: [f32; 3]) -> f32 {
    (d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]
}

/// `d.z*d.z + d.x*d.x + d.y*d.y`, the sum `210ac0` makes when its first point is carried into the world.
fn sum_zxy(d: [f32; 3]) -> f32 {
    (d[2] * d[2] + d[0] * d[0]) + d[1] * d[1]
}

/// The root the x87 takes of a sum the SSE unit stored: `fld dword`, `fsqrt`, as the `f32` the callers store.
fn root(sum: f32) -> f32 {
    let x = fp::x87();
    f32::from_bits(x.store32(x.sqrt(fp::ld(&x, sum))))
}

/// The vocalisation `raw` names, taken as retail takes it: by the handle's low word with no salt compare. A free
/// slot is a gap at the caller and the guest's stale element ([`crate::slots`]).
#[track_caller]
fn vocalisation(ai: &Ai, raw: u32) -> &Vocalisation {
    crate::slot!(ai, vocalisations, raw)
}

#[track_caller]
fn vocalisation_mut(ai: &mut Ai, raw: u32) -> &mut Vocalisation {
    crate::slot_mut!(ai, vocalisations, raw)
}

/// The address of the dialogue globals' entry `entry` in the guest, which the callees are passed.
fn entry_at(cx: &mut AiCx<'_>, entry: usize) -> u32 {
    cx.mem_u32(DIALOGUE).wrapping_add((entry * DialogueGlobals::ENTRY) as u32)
}

/// `210020` (stack 0 an object): when the object's kind is 0, 1, 5 or 12 (mask `0x1023`), every vocalisation of
/// the dialogue globals' two lists that it speaks or is spoken to is taken out of its list (`20f8b0`); each one
/// taken out is let go of by its speaker (the speaker's block at body `+0x342` forgets it) and deleted. The walk
/// carries on from the link read before the call.
pub async fn ai_dialogue_queue_handle_object_deleted(cx: &mut AiCx<'_>, object: u32) {
    let kind = cx.obj(object).kind;
    if (1u32 << (u32::from(kind) & 31)) & 0x1023 == 0 {
        return;
    }
    for entry in 0..DialogueGlobals::ENTRIES {
        let mut at = cx.ai.dialogue.head(entry);
        while at != NONE {
            let (speaker, listener, next) = {
                let v = vocalisation(cx.ai, at);
                (v.speaker(), v.listener(), v.next())
            };
            if (speaker == object || listener == object)
                && x::ai::queue_remove_record(cx.ai, entry, Handle::from_raw(at))
            {
                let speaker = vocalisation(cx.ai, at).speaker();
                if speaker != NONE {
                    let block = i32::from(cx.obj(speaker).field(BODY_VOCALISATION_AT));
                    let held = foreign::block_word(block as u32, 0x1c);
                    if cx.obj(speaker).field(held) == at {
                        cx.obj_mut(speaker).set_field(held, NONE);
                    }
                }
                crate::slots::delete(&mut cx.ai.vocalisations, "vocalisation", at);
            }
            at = next;
        }
    }
}

/// The index of the dialogue entry a word names: `imul 0x7dc` of its sign-extension, with no bound in retail.
fn entry_index(entry: i16) -> usize {
    assert!(
        (0..DialogueGlobals::ENTRIES as i16).contains(&entry),
        "sim-ai: dialogue entry {entry} is past the block"
    );
    entry as usize
}

/// `210130` (`cx` a dialogue entry, 0 or 1): marks (byte `+0x48` to 1) every vocalisation of the entry's list,
/// then `20fe20` drops the marked.
pub async fn ai_dialogue_queue_flush(cx: &mut AiCx<'_>, entry: i16) {
    let entry = entry_index(entry);
    let mut at = cx.ai.dialogue.head(entry);
    while at != NONE {
        let v = vocalisation_mut(cx.ai, at);
        v.set_o48(1);
        at = v.next();
    }
    let list = entry_at(cx, entry);
    x::ai::multi_deletion_remove_marked(cx, list).await;
}

/// `210180` (stack 0 a word): `210130` for both dialogue entries; and when the engine's byte `[[0x4e6948] + 0x1121]`
/// is set (read first), each entry's word `+0x7d8` is set to the argument after its list is dropped.
pub async fn ai_dialogue_queue_obsess(cx: &mut AiCx<'_>, value: u32) {
    let engine = cx.mem_u32(ENGINE);
    let gate = r8(cx, engine.wrapping_add(0x1121)) != 0;
    for entry in 0..DialogueGlobals::ENTRIES {
        ai_dialogue_queue_flush(cx, entry as i16).await;
        if gate {
            cx.ai.dialogue.set_o7d8(entry, value);
        }
    }
}

/// The pathfinding element of the structure bsp, when the bsp has any (`+0xc4` above zero) and the pointer at
/// `+0xc8` is set.
fn element(cx: &mut AiCx<'_>) -> Option<u32> {
    let bsp = r32(cx, BSP);
    if (r32(cx, bsp.wrapping_add(0xc4)) as i32) <= 0 {
        return None;
    }
    let net = r32(cx, bsp.wrapping_add(0xc8));
    (net != 0).then_some(net)
}

/// The area of the element an object (kind 6 or 7) carries: body `+0x130` or `+0x1d4`; none for any other kind
/// and for a negative word.
fn area_of(cx: &AiCx<'_>, object: u32) -> Option<i16> {
    let body = cx.obj(object);
    let word = match body.field(foreign::OBJECT_AA) {
        6 => body.field(BODY_AREA_KIND_6),
        7 => body.field(BODY_AREA_KIND_7),
        _ => return None,
    };
    (word >= 0).then_some(word)
}

/// The record of area `index` of the element `net` (`+0x34`, `0x1c` bytes each, `+0x30` of them) when the index is
/// in range and the area's flag bit 0 is set.
fn area_record(cx: &mut AiCx<'_>, net: u32, index: i16) -> Option<u32> {
    if i32::from(index) >= r32(cx, net.wrapping_add(0x30)) as i32 {
        return None;
    }
    let record = r32(cx, net.wrapping_add(0x34)).wrapping_add((i32::from(index) * 0x1c) as u32);
    (r8(cx, record) & 1 != 0).then_some(record)
}

/// `2101d0` (`eax` the element `net`, `edx` an object; `al` is 0 on every path): for an object of kind 6 or 7 whose
/// area is in the element and in use, each of the area's items (a word naming a path reference, then its two axis
/// bytes) fills its reference: the item's index in the area, the object and the two bytes.
pub async fn environment_object_refresh_reference_frame(cx: &mut AiCx<'_>, net: u32, object: u32) {
    let Some(area) = area_of(cx, object) else { return };
    let Some(record) = area_record(cx, net, area) else { return };
    let count = r32(cx, record.wrapping_add(0x14)) as i32;
    if count <= 0 {
        return;
    }
    let mut i: i16 = 0;
    loop {
        let items = r32(cx, record.wrapping_add(0x18));
        let item = items.wrapping_add((i32::from(i) * 4) as u32);
        let entry = i32::from(r16(cx, item) as i16);
        let (a, b) = (r8(cx, item.wrapping_add(2)), r8(cx, item.wrapping_add(3)));
        cx.ai.path_refs.set_frame(entry, i);
        cx.ai.path_refs.set_object(entry, object);
        cx.ai.path_refs.set_axis_a(entry, a as i8);
        cx.ai.path_refs.set_axis_b(entry, b);
        i = i.wrapping_add(1);
        if i32::from(i) >= r32(cx, record.wrapping_add(0x14)) as i32 {
            break;
        }
    }
}

/// `210280` (no arguments): the path references are rebuilt for the loaded bsp. `2960e0` lists the objects of the
/// scenario's AI points (up to `0x7d0`); every reference is freed (object none); and, when the bsp has an element,
/// each listed object fills its references (`2101d0`).
pub async fn ai_refresh_reference_frames(cx: &mut AiCx<'_>) {
    let source = cx.mem_u32(AI_POINTS);
    let (count, objects) = x::obj::find_runtime_environment_objects(cx, source, 0x7d0).await;
    let net = element(cx);
    for entry in 0..PathRefs::COUNT as i32 {
        cx.ai.path_refs.set_object(entry, NONE);
    }
    let Some(net) = net else { return };
    if count <= 0 {
        return;
    }
    let mut i: i16 = 0;
    loop {
        let object = objects[usize::from(i as u16)];
        if object != NONE {
            environment_object_refresh_reference_frame(cx, net, object).await;
        }
        i = i.wrapping_add(1);
        if i32::from(i) >= count {
            break;
        }
    }
}

/// `210310` (`eax` an item number, `ecx` an object; `ax`): the reference word of the object's area's item whose
/// number is the argument's low byte; `0xffff` when there is none: no element, an object that is not kind 6 or 7,
/// an area that is out of range or not in use, an item number of all ones, an object `1efb40` has no frame for, or
/// a byte past the area's items.
pub async fn ai_reference_frame_get(cx: &mut AiCx<'_>, index: u32, object: u32) -> u16 {
    const NONE_WORD: u16 = 0xffff;
    let Some(net) = element(cx) else { return NONE_WORD };
    let Some(area) = area_of(cx, object) else { return NONE_WORD };
    let Some(record) = area_record(cx, net, area) else { return NONE_WORD };
    if index == NONE || !x::obj::collision_model_instance_new(cx, object).await {
        return NONE_WORD;
    }
    let item = (index & 0xff) as i32;
    if item >= r32(cx, record.wrapping_add(0x14)) as i32 {
        return NONE_WORD;
    }
    let items = r32(cx, record.wrapping_add(0x18));
    r16(cx, items.wrapping_add((item * 4) as u32))
}

/// `2103d0` (`edx` an object): an object of kind 7 is let go of by every path reference that holds it (object to
/// none).
pub fn ai_reference_frame_handle_deleted_object(cx: &mut AiCx<'_>, object: u32) {
    if cx.obj(object).field(foreign::OBJECT_AA) != 7 {
        return;
    }
    for entry in 0..PathRefs::COUNT as i32 {
        if cx.ai.path_refs.object(entry) == object {
            cx.ai.path_refs.set_object(entry, NONE);
        }
    }
}

/// `210420` (`ecx` an object or none, `esi` a point, stack 0 an item number; `al` is 1): the point as a
/// [`Located`]. With no object, or no reference for the item (`210310`), it is the point in the world's frame. Else
/// it is the point as the reference's frame sees it (`210690`), carrying the reference; when the frame refuses, it is
/// the point in the world's frame again.
pub async fn ai_point3d_new(cx: &mut AiCx<'_>, object: u32, index: u32, point: [f32; 3]) -> Located {
    if object == NONE {
        return Located::world(point);
    }
    let reference = ai_reference_frame_get(cx, index, object).await;
    if reference == 0xffff {
        return Located::world(point);
    }
    match ai_reference_frame_inverse_transform_point(cx, reference as i16, point).await {
        (true, inside) => Located { point: inside, sector: reference as i16 },
        (false, _) => Located::world(point),
    }
}

/// A reference's frame: the object's frame the reference names, and the reference's two axis bytes (`a` sign
/// extended).
struct Found {
    frame: Frame,
    a: i16,
    b: u8,
}

/// The frame of the reference `sector`, or the `al` the frame functions answer when it has none: 1 for the none
/// reference, 0 for a free reference and for a frame outside the object's frames.
fn frame_of(cx: &AiCx<'_>, sector: i16) -> Result<Found, bool> {
    if sector == -1 {
        return Err(true);
    }
    let entry = i32::from(sector);
    let object = cx.ai.path_refs.object(entry);
    if object == NONE {
        return Err(false);
    }
    let body = cx.obj(object);
    let index = cx.ai.path_refs.frame(entry);
    if index < 0 {
        return Err(false);
    }
    // `size / 0x34` as the compiler wrote it: the high word of `size * 0x4ec4ec4f`, shifted four more.
    let size = i32::from(body.field(BODY_FRAMES_SIZE)) as u32;
    let frames = ((u64::from(size) * 0x4ec4_ec4f) >> 32) as u32 >> 4;
    if i32::from(index) >= frames as i32 {
        return Err(false);
    }
    let at = i32::from(body.field(BODY_FRAMES_AT)) + i32::from(index) * FRAME_BYTES;
    Ok(Found {
        frame: body.field(Off::<Frame>::new(at as u32)),
        a: i16::from(cx.ai.path_refs.axis_a(entry)),
        b: cx.ai.path_refs.axis_b(entry),
    })
}

/// `2104b0` (`ax` a reference, `edi` the vector out, stack 0 the point): the point carried out of the reference's
/// frame: its axes permuted by the reference's two bytes (`210d60`) and carried by the frame (`142570`). The vector
/// is the point itself when the frame is none or refuses; `al` is 1 for the none reference and when it carried,
/// else 0.
pub async fn ai_reference_frame_transform_point(cx: &mut AiCx<'_>, sector: i16, point: [f32; 3]) -> (bool, [f32; 3]) {
    match frame_of(cx, sector) {
        Err(al) => (al, point),
        Ok(f) => {
            let permuted = inverse_project_point3d(cx, f.a, f.b, point);
            (true, x::obj::matrix4x3_transform_point(cx, permuted, &f.frame).await)
        }
    }
}

/// `2105b0` (`ax` a reference, `edi` the vector, `esi` the vector out): `2104b0` with the frame carried by `142640`
/// (the vector in `edi`, out in `esi`).
pub async fn ai_reference_frame_transform_vector(cx: &mut AiCx<'_>, sector: i16, point: [f32; 3]) -> (bool, [f32; 3]) {
    match frame_of(cx, sector) {
        Err(al) => (al, point),
        Ok(f) => {
            let permuted = inverse_project_point3d(cx, f.a, f.b, point);
            (true, x::obj::matrix4x3_transform_vector(cx, permuted, &f.frame).await)
        }
    }
}

/// `210690` (`ax` a reference, `esi` the point, `ebx` the vector out): the point as the reference's frame sees it:
/// the frame undoes it (`142700`) and the axes are permuted (`210d10`). The vector is the point itself when the
/// frame is none or refuses; `al` as `2104b0`.
pub async fn ai_reference_frame_inverse_transform_point(cx: &mut AiCx<'_>, sector: i16, point: [f32; 3]) -> (bool, [f32; 3]) {
    match frame_of(cx, sector) {
        Err(al) => (al, point),
        Ok(f) => {
            let seen = x::obj::matrix4x3_inverse_transform_point(cx, point, &f.frame).await;
            (true, f210d10(cx, f.a, f.b, seen))
        }
    }
}

/// `210770` (`ax` a reference, `ebx` the direction, `edi` the vector out): `210690` for a direction: the frame undoes
/// it without the translation (`1427f0`) and the axes are permuted (`210d10`).
pub async fn ai_reference_frame_inverse_transform_vector(cx: &mut AiCx<'_>, sector: i16, direction: [f32; 3]) -> (bool, [f32; 3]) {
    match frame_of(cx, sector) {
        Err(al) => (al, direction),
        Ok(f) => {
            let seen = x::obj::matrix4x3_inverse_transform_vector(cx, direction, &f.frame).await;
            (true, f210d10(cx, f.a, f.b, seen))
        }
    }
}

/// `210850` (`esi` a [`Located`], `eax` the vector out): the point in the world: itself when its reference is none,
/// else carried out of the reference's frame (`2104b0`), or itself again when the frame refuses.
pub async fn ai_point_get_position(cx: &mut AiCx<'_>, at: Located) -> [f32; 3] {
    if at.sector == -1 {
        return at.point;
    }
    ai_reference_frame_transform_point(cx, at.sector, at.point).await.1
}

/// `2108a0` (stack 0 a sector number; `eax`, whose low word is the answer): the item number of the element's sector
/// in the first in-use area whose range holds it, then in the first of that area's 16-byte ranges that holds it:
/// the item's word. All ones (`eax`) when the element has none, the sector is outside it or is not marked (bit 2 of
/// its first byte), or the range names no item; otherwise `0xffff0000` with the word in `ax`.
pub fn sector_find_reference_frame(cx: &mut AiCx<'_>, sector: i32) -> u32 {
    let Some(net) = element(cx) else { return NONE };
    if sector < 0 || sector >= r32(cx, net) as i32 {
        return NONE;
    }
    let sectors = r32(cx, net.wrapping_add(4));
    if r8(cx, sectors.wrapping_add((sector * 8) as u32)) & 4 == 0 {
        return NONE;
    }
    let areas = r32(cx, net.wrapping_add(0x30)) as i32;
    if areas <= 0 {
        return NONE;
    }
    let first = r32(cx, net.wrapping_add(0x34));
    let mut i: i16 = 0;
    let area = loop {
        let record = first.wrapping_add((i32::from(i) * 0x1c) as u32);
        if r8(cx, record) & 1 != 0
            && sector >= r32(cx, record.wrapping_add(4)) as i32
            && sector <= r32(cx, record.wrapping_add(8)) as i32
        {
            break record;
        }
        i = i.wrapping_add(1);
        if i32::from(i) >= areas {
            return NONE;
        }
    };
    let ranges = r32(cx, area.wrapping_add(0xc)) as i32;
    if ranges <= 0 {
        return NONE;
    }
    let first = r32(cx, area.wrapping_add(0x10));
    let mut i: i16 = 0;
    let range = loop {
        let range = first.wrapping_add((i32::from(i) << 4) as u32);
        if sector >= r32(cx, range.wrapping_add(4)) as i32 && sector <= r32(cx, range.wrapping_add(8)) as i32 {
            break range;
        }
        i = i.wrapping_add(1);
        if i32::from(i) >= ranges {
            return NONE;
        }
    };
    let item = r16(cx, range.wrapping_add(0xc)) as i16;
    if item < 0 || i32::from(item) >= r32(cx, area.wrapping_add(0x14)) as i32 {
        return NONE;
    }
    let items = r32(cx, area.wrapping_add(0x18));
    0xffff_0000 | u32::from(r16(cx, items.wrapping_add((i32::from(item) * 4) as u32)))
}

/// `210970` (`eax` the point `a`, `edi` the point `b`; the distance in `st0`): when the two have the same
/// reference, the distance between the points, summed `x`, `z`, `y`; else the distance between the two carried into
/// the world (`210850`), summed `z`, `y`, `x`. The root is the x87's, given as the `f32` the callers store.
pub async fn ai_distance3d(cx: &mut AiCx<'_>, a: Located, b: Located) -> f32 {
    if a.sector == b.sector {
        return root(sum_xzy(sub(b.point, a.point)));
    }
    let from = ai_point_get_position(cx, a).await;
    let to = ai_point_get_position(cx, b).await;
    root(sum_zyx(sub(to, from)))
}

/// `210a30` (`eax` the point `a`, `edi` the point `b`; `xmm0`): `210970`'s squared distance.
pub async fn ai_distance_squared3d(cx: &mut AiCx<'_>, a: Located, b: Located) -> f32 {
    if a.sector == b.sector {
        return sum_xzy(sub(b.point, a.point));
    }
    let from = ai_point_get_position(cx, a).await;
    let to = ai_point_get_position(cx, b).await;
    sum_zyx(sub(to, from))
}

/// `210ac0` (`eax` the point `a`, `edi` a point `b` in the world; the distance in `st0`): the distance from `a`
/// (carried into the world unless its reference is none) to `b`. Summed `x`, `z`, `y` for a world `a`, else `z`,
/// `x`, `y`.
pub async fn f210ac0(cx: &mut AiCx<'_>, a: Located, b: [f32; 3]) -> f32 {
    if a.sector == -1 {
        return root(sum_xzy(sub(b, a.point)));
    }
    let from = ai_point_get_position(cx, a).await;
    root(sum_zxy(sub(b, from)))
}

/// `210b60` (`eax` the point `a`, `edi` a point `b` in the world; `xmm0`): `210ac0`'s squared distance, summed `x`,
/// `z`, `y` for a world `a`, else `z`, `y`, `x`.
pub async fn f210b60(cx: &mut AiCx<'_>, a: Located, b: [f32; 3]) -> f32 {
    if a.sector == -1 {
        return sum_xzy(sub(b, a.point));
    }
    let from = ai_point_get_position(cx, a).await;
    sum_zyx(sub(b, from))
}

/// `210be0` (`ecx` the point `a`, `ebx` the point `b`, `eax` the vector out; `al` is not an answer): from `a` to
/// `b`. With the same reference it is the difference of the points, carried as a direction by the reference's
/// frame (`2105b0`) unless the reference is none; else the difference of the two carried into the world.
pub async fn ai_vector_from_points3d(cx: &mut AiCx<'_>, a: Located, b: Located) -> [f32; 3] {
    if a.sector == b.sector {
        let d = sub(b.point, a.point);
        if a.sector == -1 {
            return d;
        }
        return ai_reference_frame_transform_vector(cx, a.sector, d).await.1;
    }
    let from = ai_point_get_position(cx, a).await;
    let to = ai_point_get_position(cx, b).await;
    sub(to, from)
}

/// `210c90` (`eax` the point `a`, `ebx` a point `b` in the world, `edi` the vector out): from `b` to `a` carried into
/// the world unless its reference is none.
pub async fn f210c90(cx: &mut AiCx<'_>, a: Located, b: [f32; 3]) -> [f32; 3] {
    if a.sector == -1 {
        return sub(a.point, b);
    }
    let from = ai_point_get_position(cx, a).await;
    sub(from, b)
}

/// The vector the axes row `(b + 2a)` of the table at `table` names: component `k` is the input's component the
/// row's word `k` says (a row is three words, six bytes). A word outside 0 to 2 is where retail reads past the
/// vector on its stack: a gap, read as zero.
fn permute(cx: &mut AiCx<'_>, table: u32, a: i16, b: u8, v: [f32; 3]) -> [f32; 3] {
    let row = (i32::from(b) + i32::from(a) * 2).wrapping_mul(6) as u32;
    let at = table.wrapping_add(row);
    let pick = |cx: &mut AiCx<'_>, k: u32| {
        let word = i32::from(r16(cx, at.wrapping_add(k)) as i16);
        match usize::try_from(word) {
            Ok(i) if i < 3 => v[i],
            // Retail reads the float `word` places from the vector on its stack: a local the port
            // does not have, read as zero.
            _ => crate::gap!(0.0, "210d10: the axes table names component past the vector; read as zero", 0x210d10u32),
        }
    };
    [pick(cx, 0), pick(cx, 2), pick(cx, 4)]
}

/// `210d10` (`eax` the vector out, `edx` the vector, `cx` a signed byte, stack 0 a byte; `ret 4`): the vector with its
/// axes permuted by the row of the table at `0x440b94` that the two bytes name: row `b + 2 * a`.
pub fn f210d10(cx: &mut AiCx<'_>, a: i16, b: u8, v: [f32; 3]) -> [f32; 3] {
    permute(cx, AXES_TABLE, a, b, v)
}

/// `210d60` (as `210d10`): the same with the table at `0x440bb8`.
pub fn inverse_project_point3d(cx: &mut AiCx<'_>, a: i16, b: u8, v: [f32; 3]) -> [f32; 3] {
    permute(cx, AXES_TABLE_B, a, b, v)
}

/// The word `slot` of the heap's entries: entry `at` is four bytes from `+0x110b2`, the node, then the key.
fn entry_word(state: u32, at: i16, offset: u32) -> u32 {
    state.wrapping_add((i32::from(at) * 4) as u32).wrapping_add(HEAP_ENTRIES + offset)
}

fn node_at(cx: &mut AiCx<'_>, state: u32, at: i16) -> u16 {
    r16(cx, entry_word(state, at, 0))
}

fn key_at(cx: &mut AiCx<'_>, state: u32, at: i16) -> i16 {
    r16(cx, entry_word(state, at, 2)) as i16
}

fn put(cx: &mut AiCx<'_>, state: u32, at: i16, node: u16, key: i16) {
    w16(cx, entry_word(state, at, 0), node);
    w16(cx, entry_word(state, at, 2), key as u16);
}

/// The node's record remembers the entry that holds it: its word at `+0xf0` (`0x44` bytes a record).
fn hold(cx: &mut AiCx<'_>, state: u32, node: u16, at: i16) {
    let record = state.wrapping_add((i32::from(node as i16) * NODE_BYTES) as u32).wrapping_add(HEAP_NODES);
    w16(cx, record, at as u16);
}

/// `271e50` (`eax` the path state, `dx` an entry): the entry moves up the heap while its key (signed word) is below
/// its parent's (entry `/ 2`), each parent moving down to where it was. The entry's node and key end where it
/// stopped, and the node's record is told.
pub fn path_heap_bubble_up(cx: &mut AiCx<'_>, state: u32, start: i16) {
    let node = node_at(cx, state, start);
    let key = key_at(cx, state, start);
    let mut at = start;
    if at > 1 {
        loop {
            let parent = at >> 1;
            let parent_key = key_at(cx, state, parent);
            if key >= parent_key {
                break;
            }
            let parent_node = node_at(cx, state, parent);
            put(cx, state, at, parent_node, parent_key);
            hold(cx, state, parent_node, at);
            at = parent;
            if at <= 1 {
                break;
            }
        }
    }
    put(cx, state, at, node, key);
    hold(cx, state, node, at);
}

/// `271ef0` (`eax` the path state, `cx` an entry): the entry moves down the heap while one of its two children (entries
/// `2 * at` and `2 * at + 1` below the count) has a key (signed word) below its own, taking the lower, the first of
/// two equal; each child moves up to where the entry was. The entry's node and key end where it stopped, and the
/// node's record is told.
pub fn path_heap_bubble_down(cx: &mut AiCx<'_>, state: u32, start: i16) {
    let node = node_at(cx, state, start);
    let key = key_at(cx, state, start);
    let mut at = start;
    loop {
        let (mut best, mut best_node, mut best_key) = (at, node, key);
        let mut child = at.wrapping_mul(2);
        for _ in 0..2 {
            if child >= r16(cx, state.wrapping_add(HEAP_COUNT)) as i16 {
                break;
            }
            let child_key = key_at(cx, state, child);
            if child_key < best_key {
                best_node = node_at(cx, state, child);
                best = child;
                best_key = child_key;
            }
            child = child.wrapping_add(1);
        }
        if best == at {
            break;
        }
        put(cx, state, at, best_node, best_key);
        hold(cx, state, best_node, at);
        at = best;
    }
    put(cx, state, at, node, key);
    hold(cx, state, node, at);
}

/// `271fd0` (`eax` the path state, stack 0 a node word, stack 1 a key word; `ret 8`): the node and key become a new
/// entry at the end of the heap (the count word, which then rises by one), and move up (`271e50`). Nothing happens
/// at a count of `0x400` or more.
pub fn path_heap_insert(cx: &mut AiCx<'_>, state: u32, node: u16, key: i16) {
    let count = r16(cx, state.wrapping_add(HEAP_COUNT)) as i16;
    if count >= HEAP_LIMIT {
        return;
    }
    w16(cx, state.wrapping_add(HEAP_COUNT), count.wrapping_add(1) as u16);
    put(cx, state, count, node, key);
    path_heap_bubble_up(cx, state, count);
}

#[cfg(test)]
mod tests;
