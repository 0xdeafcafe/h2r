//! Actor behaviour dispatch. Layers and pending impulses live in the world's actor.
//! Only the individual descriptor callbacks still need the guest layout of the
//! current selection, including the two stamp words the callbacks test and set.

use sim_objects::ObjectCore;
use sim_world::Handle;

use crate::entry::{Args, Entry, Mem, Port, Reg, Ret, RetKind, Sig, Slot};
use crate::l2::{self, NONE, rd16, rd32, wr16, wr32};
use crate::{AiCx, actor_tail, perception, x};

const SLOTS: i16 = 131;
const LAYERS: i16 = 4;
const TABLE: u32 = 0x46eeb8;
const UPDATE_STAMP: u32 = 0x46f348;
const STACK_STAMP: u32 = 0x46f34c;
const ALWAYS_TRUE: u32 = 0xa5750; // mov al,1 / ret 8
const RETURN: u32 = 0x24dc50; // ret 8
const ACTION: i16 = 2;
const SELECTOR: i16 = 1;
const KEEP_CHILD: i16 = -2;
const STOP: i16 = -1;

pub const PORTS: &[Port] = &[
    (0x1a6f70, "behaviour::table::mark_executing_behaviors"),
    (0x1a6fe0, "behaviour::table::actor_executing_layer"),
    (0x1a7ad0, "behaviour::table::behavior_build_condition_flags"),
    (0x1a7b30, "behaviour::table::generate_style_vector"),
    (0x1a7cc0, "behaviour::table::action_selection"),
    (0x1a8080, "behaviour::table::behavior_find_layer"),
    (0x1a80e0, "behaviour::table::behavior_change"),
    (0x1a8220, "behaviour::table::behavior_stimulus_register"),
    (0x1a82d0, "behaviour::table::behavior_update"),
    (0x1a8320, "behaviour::table::behavior_control"),
];

// 1a7b30 and 1a8080 are private to 1a7cc0.
pub const ENTRIES: &[Entry] = &[
    Entry::new(
        0x1a6f70,
        Sig::new(&[Reg::Eax], 0, RetKind::None),
        |cx, a| {
            Box::pin(async move {
                mark_executing_behaviors(cx, Handle::from_raw(a.eax()));
                Ret::none()
            })
        },
    )
    .replaces_guest(),
    Entry::new(
        0x1a6fe0,
        Sig::new(&[Reg::Ecx, Reg::Edi], 0, RetKind::Eax),
        |cx, a| {
            Box::pin(async move {
                Ret::eax(
                    0xffff0000 | u32::from(actor_executing_layer(cx, Handle::from_raw(a.ecx()), a.edi() as i16)),
                )
            })
        },
    )
    .replaces_guest(),
    Entry::new(0x1a7ad0, Sig::new(&[Reg::Eax], 0, RetKind::Eax), |cx, a| {
        Box::pin(async move { Ret::eax(behavior_build_condition_flags(cx, Handle::from_raw(a.eax()))) })
    })
    .replaces_guest(),
    Entry::new(0x1a7cc0, Sig::new(&[], 1, RetKind::None), |cx, a| {
        Box::pin(async move {
            action_selection(cx, Handle::from_raw(a.stack(0))).await;
            Ret::none()
        })
    })
    .replaces_guest(),
    Entry::new(
        0x1a80e0,
        Sig::new(&[Reg::Ebx], 3, RetKind::Al),
        install_entry,
    )
    .replaces_guest(),
    Entry::new(0x1a8220, Sig::new(&[Reg::Ecx], 6, RetKind::Al), |cx, a| {
        Box::pin(async move {
            Ret::al(behavior_stimulus_register(
                cx,
                Handle::from_raw(a.ecx()),
                std::array::from_fn(|i| a.stack(i)),
            ))
        })
    })
    .replaces_guest(),
    Entry::new(
        0x1a82d0,
        Sig::new(&[Reg::Edx], 0, RetKind::None),
        |cx, a| {
            Box::pin(async move {
                behavior_update(cx, Handle::from_raw(a.edx())).await;
                Ret::none()
            })
        },
    )
    .replaces_guest(),
    Entry::new(
        0x1a8320,
        Sig::new(&[Reg::Edx], 0, RetKind::None),
        |cx, a| {
            Box::pin(async move {
                behavior_control(cx, Handle::from_raw(a.edx())).await;
                Ret::none()
            })
        },
    )
    .replaces_guest(),
];

fn descriptor(cx: &mut AiCx, id: i16) -> u32 {
    cx.mem_u32(TABLE.wrapping_add((i32::from(id) * 4) as u32))
}

/// 1a6f70 (eax actor). Refresh membership even when the stack is empty.
pub fn mark_executing_behaviors(cx: &mut AiCx, actor: Handle) {
    let stamp = cx.mem_u32(STACK_STAMP).wrapping_add(1);
    cx.set_mem_u32(STACK_STAMP, stamp);
    for layer in 0..=cx.actor(actor).stack_top() {
        let id = cx.actor(actor).layer_behaviour(layer);
        if (0..SLOTS).contains(&id) {
            let at = descriptor(cx, id);
            cx.set_mem_u32(at + 12, stamp);
        }
    }
}

/// 1a6fe0 (ecx actor, di behaviour). Return the first matching layer.
pub fn actor_executing_layer(cx: &AiCx, actor: Handle, id: i16) -> u16 {
    let a = cx.actor(actor);
    (0..=a.stack_top())
        .find(|&i| a.layer_behaviour(i) == id)
        .unwrap_or(-1) as u16
}

/// 1a7ad0 (eax actor). The descriptor must allow both the level and the target state.
pub fn behavior_build_condition_flags(cx: &AiCx, actor: Handle) -> u32 {
    let a = cx.actor(actor);
    let target = if a.o267() != 0 {
        2
    } else {
        u32::from(a.o266() != 0)
    };
    1u32.wrapping_shl(a.level2() as u32) | (1 << (10 + target))
}

type Mask = [u32; 5];

fn read_mask(cx: &mut AiCx, at: u32) -> Mask {
    let mut bytes = [0; 20];
    cx.mem_read(at, &mut bytes);
    std::array::from_fn(|i| rd32(&bytes, i * 4))
}

fn write_mask(cx: &mut AiCx, at: u32, mask: Mask) {
    let mut bytes = [0; 20];
    for (i, bits) in mask.into_iter().enumerate() {
        wr32(&mut bytes, i * 4, bits);
    }
    cx.mem_write(at, &bytes);
}

/// 1a7b30 (ecx actor, edi output). Command style overrides the squad's live
/// bits. An object-specific character style supersedes the character default.
pub fn generate_style_vector(cx: &mut AiCx, actor: Handle) -> Mask {
    let a = cx.actor(actor);
    let (script, squad, target, held, character) = (
        a.command_script(),
        a.squad(),
        a.o26c(),
        a.o269(),
        a.character(),
    );
    let command = (script != NONE)
        .then(|| l2::command_script(cx.ai, script))
        .filter(|s| s.style_set() != 0);
    let mut enabled = if let Some(s) = command {
        cx.tags.style(s.style_tag()).behaviours
    } else if squad != NONE {
        l2::squad(cx.ai, squad).behaviours()
    } else {
        read_mask(cx, 0x557c74)
    };
    let mut style = NONE;
    if target != NONE && held == 0 {
        let key = cx.obj(target).field(ObjectCore::DEFINITION).0;
        if let Some(block) = actor_tail::character_vehicle_properties_get(cx, actor, key) {
            style = rd32(&block, 0xc);
        }
    }
    if style == NONE {
        style = cx.tags.character_style(character);
    }
    if style != NONE {
        for (word, allow) in enabled.iter_mut().zip(cx.tags.style(style).behaviours) {
            *word &= allow;
        }
    }
    enabled
}

/// 1a8220 (ecx actor, six stack words). An empty slot wins, otherwise
/// displace the first minimum only if its signed priority is strictly lower.
pub fn behavior_stimulus_register(cx: &mut AiCx, actor: Handle, words: [u32; 6]) -> bool {
    let [kind, ticks, priority, owner, child, index] = words.map(|v| v as u16);
    let impulses = &mut cx.actor_mut(actor).bytes[0x1c4..0x1e8];
    let mut lowest = priority as i16;
    let mut chosen = None;
    for record in impulses.chunks_exact_mut(12) {
        if rd16(record, 0) == u16::MAX {
            chosen = Some(record);
            break;
        }
        let p = rd16(record, 10) as i16;
        if p < lowest {
            lowest = p;
            chosen = Some(record);
        }
    }
    let Some(record) = chosen else { return false };
    for (i, word) in [kind, index, owner, child, ticks, priority]
        .into_iter()
        .enumerate()
    {
        wr16(record, i * 2, word);
    }
    true
}

/// 1a7d12..1a7dea. Group the three pending requests by owner. Selector
/// callbacks (1a7030 and 1a73c0) consume these columns, 131 records apart.
/// The bitset invalidates old counts. Padding and unused records survive.
fn publish_impulses(cx: &mut AiCx, actor: Handle) {
    let mut present = [0; 5];
    let mut counts = [0u8; SLOTS as usize];
    for i in 0..3 {
        let at = 0x1c4 + i * 12;
        let r = &cx.actor(actor).bytes[at..at + 12];
        if rd16(r, 0) == u16::MAX {
            continue;
        }
        let id = usize::from(rd16(r, 4));
        present[id / 32] |= 1 << (id % 32);
        let slot = usize::from(counts[id]) * SLOTS as usize + id;
        counts[id] += 1;
        let mut head = [0; 7];
        wr16(&mut head, 0, rd16(r, 2));
        wr16(&mut head, 2, rd16(r, 6));
        wr16(&mut head, 4, rd16(r, 0));
        head[6] = 1;
        let out = 0x4ee4f0 + 24 * slot as u32;
        cx.mem_write(out, &head);
        cx.mem_write(out + 8, &u16::MAX.to_le_bytes());
        cx.mem_write(out + 12, &[0; 8]);
        cx.mem_write(0x4f09c8 + id as u32, &[counts[id]]);
    }
    write_mask(cx, 0x4f0a4c, present);
}

/// State local to one traversal. The generation is shared with selector
/// callbacks which can themselves reject a descriptor at +8.
struct Pass {
    stamp: u32,
    enabled: Mask,
    required: u32,
}

impl Pass {
    fn start(cx: &mut AiCx, actor: Handle) -> Self {
        let stamp = cx.mem_u32(UPDATE_STAMP).wrapping_add(1);
        cx.set_mem_u32(UPDATE_STAMP, stamp);
        let enabled = generate_style_vector(cx, actor);
        let required = behavior_build_condition_flags(cx, actor);
        write_mask(cx, 0x557c40, enabled);
        cx.set_mem_u32(0x4ee4ec, required);
        publish_impulses(cx, actor);
        if cx.actor(actor).o222() != 0 {
            let excluded = descriptor(cx, 56);
            cx.set_mem_u32(excluded + 8, stamp);
        }
        Self {
            stamp,
            enabled,
            required,
        }
    }

    fn allows(&self, cx: &mut AiCx, id: i16, at: u32) -> bool {
        let i = id as usize;
        let mut words = [0; 8];
        cx.mem_read(at + 4, &mut words);
        rd32(&words, 4) != self.stamp
            && rd32(&words, 0) & self.required == self.required
            && self.enabled[i / 32] & (1 << (i % 32)) != 0
    }
}

/// 1a7cc0 (stack 0 actor). Walk down selectors and back up rejected
/// branches. Only an accepted action consumes a tick of the actor's impulses.
pub async fn action_selection(cx: &mut AiCx<'_>, actor: Handle) {
    if cx.host.behaviour_held(actor.raw()) {
        return;
    }
    let pass = Pass::start(cx, actor);
    let mut layer = 0;
    while layer >= 0 {
        let mut id = cx.actor(actor).layer_behaviour(layer);
        if !(0..SLOTS).contains(&id) {
            id = if cx.actor(actor).o7() == 0 { 1 } else { 0x72 };
            if !behavior_change(cx, actor, 0, id, None).await {
                layer -= 1;
                continue;
            }
        }
        let current = descriptor(cx, id);
        if !pass.allows(cx, id, current) {
            layer -= 1;
            continue;
        }
        if cx.actor(actor).layer_state(layer) == 1 {
            cx.set_mem_u32(current + 8, pass.stamp);
            layer -= 1;
            continue;
        }
        let update = cx.mem_u32(current + 0x40);
        if cx.mem_i16(current + 2) == ACTION {
            if layer_callback(cx, actor, layer, update).await {
                perception::actor_stimulus_clear(cx, actor);
                mark_executing_behaviors(cx, actor);
                return;
            }
            cx.set_mem_u32(current + 8, pass.stamp);
            cx.actor_mut(actor).fail_layer(layer);
            layer -= 1;
            continue;
        }

        let mut request = [0; 16];
        let choice = request_callback(cx, update, &[actor.raw(), layer as u32, 0], &mut request)
            .await as i16;
        if choice == STOP {
            cx.set_mem_u32(current + 8, pass.stamp);
            layer -= 1;
            continue;
        }
        let child = if choice == KEEP_CHILD {
            cx.actor(actor).layer_behaviour(layer + 1)
        } else {
            choice
        };
        let next = descriptor(cx, child);
        if !pass.allows(cx, child, next) {
            cx.set_mem_u32(current + 8, pass.stamp);
            layer -= 1;
            continue;
        }
        if choice == KEEP_CHILD {
            layer += 1;
            continue;
        }
        let destination = behavior_find_layer(cx, actor, layer, next);
        if destination != -1 && behavior_change(cx, actor, destination, child, Some(&mut request)).await {
            layer = destination;
        } else {
            cx.set_mem_u32(next + 8, pass.stamp);
            cx.actor_mut(actor).fail_layer(destination);
        }
    }
}

/// 1a8080 (edi actor, cx layer, dx proposed behaviour). A specified parent
/// can rewind the stack. Behaviour 4 is a wildcard. No parent match uses 1.
fn behavior_find_layer(cx: &mut AiCx, actor: Handle, layer: i16, descriptor: u32) -> i16 {
    let parent = cx.mem_i16(descriptor + 0x20);
    let mut base = layer;
    if parent != -1 {
        base = (0..=layer)
            .rev()
            .find(|&i| {
                let id = cx.actor(actor).layer_behaviour(i);
                id == parent || id == 4
            })
            .unwrap_or(0);
    }
    if base < LAYERS - 1 { base + 1 } else { -1 }
}

type Request = [u32; 16];

async fn request_callback(
    cx: &mut AiCx<'_>,
    function: u32,
    stack: &[u32],
    request: &mut Request,
) -> u32 {
    let slot = Slot::Stack((stack.len() - 1) as u8);
    let mut blocks = [Some(Mem::new(slot, request))];
    let result = x::call_mem(cx, function, &[], stack, &mut blocks).await;
    request.copy_from_slice(&blocks[0].as_ref().unwrap().words);
    result.eax
}

async fn layer_callback(cx: &mut AiCx<'_>, actor: Handle, layer: i16, function: u32) -> bool {
    if matches!(function, 0 | ALWAYS_TRUE | RETURN) {
        return true;
    }
    let tick = cx.tick.tick;
    if super::callbacks::event(function, cx, actor, layer, 0, tick) {
        return true;
    }
    let address = x::ai::layer_address(cx, actor, layer);
    x::call(cx, function, &[], &[actor.raw(), address])
        .await
        .eax as u8
        != 0
}

/// 1a80e0 (bx destination, stack actor, id, optional request). The enter
/// callback runs before any old layer leaves, so a refusal is atomic.
pub async fn behavior_change(
    cx: &mut AiCx<'_>,
    actor: Handle,
    layer: i16,
    id: i16,
    mut request: Option<&mut Request>,
) -> bool {
    let at = descriptor(cx, id);
    if let Some(r) = request.as_deref_mut() {
        r[0] = r[0] & 0xffff0000 | u32::from(id as u16);
    }
    let enter = cx.mem_u32(at + 0x18);
    if !matches!(enter, 0 | ALWAYS_TRUE) {
        let accepted = match super::callbacks::initialise(enter, cx, actor, request.as_deref_mut())
        {
            Some(accepted) => accepted,
            None => {
                let value = match request.as_deref_mut() {
                    Some(r) => request_callback(cx, enter, &[actor.raw(), 0], r).await,
                    None => x::call(cx, enter, &[], &[actor.raw(), 0]).await.eax,
                };
                value as u8 != 0
            }
        };
        if !accepted {
            return false;
        }
    }
    for i in (layer..=cx.actor(actor).stack_top()).rev() {
        let previous = cx.actor(actor).layer_behaviour(i);
        let prior = descriptor(cx, previous);
        let leave = cx.mem_u32(prior + 0x1c);
        layer_callback(cx, actor, i, leave).await;
        let old = cx.actor_mut(actor).layer_mut(i);
        wr16(old, 0, u16::MAX);
        wr16(old, 2, 1);
    }
    cx.actor_mut(actor).set_stack_top(layer);
    if layer < LAYERS {
        let tick = cx.tick.tick;
        if let Some(r) = request {
            if cx.mem_i16(at + 2) == SELECTOR {
                r[1] |= 0xffff;
            }
            let dst = cx.actor_mut(actor).layer_mut(layer);
            for (i, word) in r.iter().enumerate() {
                wr32(dst, i * 4, *word);
            }
        } else {
            wr16(cx.actor_mut(actor).layer_mut(layer), 0, id as u16);
        }
        let dst = cx.actor_mut(actor).layer_mut(layer);
        wr16(dst, 2, 0);
        wr32(dst, 8, tick);
    }
    true
}

fn install_entry<'a>(
    cx: &'a mut AiCx<'_>,
    args: &'a Args,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move {
        let ptr = args.stack(2);
        let mut request = [0; 16];
        if ptr != 0 {
            let mut bytes = [0; 64];
            cx.mem_read(ptr, &mut bytes);
            request = std::array::from_fn(|i| rd32(&bytes, 4 * i));
        }
        let ok = behavior_change(
            cx,
            Handle::from_raw(args.stack(0)),
            args.ebx() as i16,
            args.stack(1) as i16,
            (ptr != 0).then_some(&mut request),
        )
        .await;
        if ptr != 0 {
            let mut bytes = [0; 64];
            for (i, word) in request.into_iter().enumerate() {
                wr32(&mut bytes, i * 4, word);
            }
            cx.mem_write(ptr, &bytes);
        }
        Ret::al(ok)
    })
}

async fn action(cx: &mut AiCx<'_>, actor: Handle, offset: u32) {
    let layer = cx.actor(actor).stack_top();
    let id = cx.actor(actor).layer_behaviour(layer);
    let at = descriptor(cx, id);
    if cx.mem_i16(at + 2) == ACTION {
        let function = cx.mem_u32(at + offset);
        layer_callback(cx, actor, layer, function).await;
    }
}

/// 1a82d0 (edx actor). First action callback.
pub async fn behavior_update(cx: &mut AiCx<'_>, actor: Handle) {
    action(cx, actor, 0x44).await
}

/// 1a8320 (edx actor). Second action callback, after 1e3860.
pub async fn behavior_control(cx: &mut AiCx<'_>, actor: Handle) {
    action(cx, actor, 0x48).await
}
