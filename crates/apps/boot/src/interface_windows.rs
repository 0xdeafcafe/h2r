//! The interface's screen channels, text and bitmap widgets, pane setup and
//! small utilities. Retained calls stay guest calls, so every callee and
//! virtual method runs as the lift left it.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:interface_windows";
pub(crate) const NAME: &str = "UI window method";

type Outcome = Result<TransferAbi, GuestFault>;
/// One method: `pc` is its entry, or the call of its own it resumes after.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

// In address order. `0x235661` is left to the lift: it jumps to `0x2352d3`,
// a method vtables name that lies inside its own lifted function.
static SITES: &[Site] = &[
    site(
        0x22f4db,
        31,
        0x4ddeb312027e47d8,
        string_updated,
        &[0x22f4e2, 0x22f4e8],
    ),
    site(
        0x22f4fa,
        19,
        0x00dfc29584d98f41,
        narrow_text_construct,
        &[0x22f4ff],
    ),
    site(
        0x22f50d,
        33,
        0x2b07e2379714e674,
        set_narrow_string,
        &[0x22f521, 0x22f528],
    ),
    site(
        0x22f532,
        19,
        0x6f87d588f2b5b8ae,
        wide_text_construct,
        &[0x22f537],
    ),
    site(
        0x22f545,
        28,
        0x451adee93c9b04b7,
        set_wide_string,
        &[0x22f555, 0x22f55c],
    ),
    site(
        0x22f561,
        30,
        0xfce7f9940d96668c,
        narrow_block_construct,
        &[0x22f56c, 0x22f57a],
    ),
    site(
        0x22f583,
        30,
        0x0a2dc6b7a5787fec,
        wide_block_construct,
        &[0x22f58e, 0x22f59c],
    ),
    site(
        0x22f6ab,
        31,
        0xd3d4055bc227a670,
        list_item_should_render,
        &[0x22f6b2],
    ),
    site(
        0x22f6ca,
        423,
        0x9990046d00126e1b,
        setup_from_window_pane,
        &[
            0x22f6fa, 0x22f704, 0x22f753, 0x22f76c, 0x22f799, 0x22f7e6, 0x22f7ff, 0x22f818,
            0x22f82d, 0x22f866, 0x22f86c,
        ],
    ),
    site(
        0x22f899,
        46,
        0x7c2fb83afad327ed,
        pane_definition,
        &[0x22f8ae],
    ),
    site(
        0x22f8c7,
        24,
        0x294c1a256ec5b79f,
        primary_pane_definition,
        &[0x22f8cf],
    ),
    site(
        0x22fa5b,
        34,
        0xc94dd32d825a5da1,
        add_model_block,
        &[0x22fa62, 0x22fa6b],
    ),
    site(
        0x22fa7d,
        80,
        0xb633b0ed157bf1b1,
        add_player_block,
        &[0x22fa89, 0x22fa9a, 0x22fab3, 0x22fac4],
    ),
    site(
        0x22facd,
        220,
        0xdb8649b722878add,
        add_shape_group,
        &[0x22fadb, 0x22fafa, 0x22fb39, 0x22fb4f, 0x22fb77, 0x22fb90],
    ),
    site(
        0x22fba9,
        95,
        0x31f6a68c5303093a,
        remove_flavor_items,
        &[0x22fbe4, 0x22fbeb, 0x22fbf9, 0x22fbff],
    ),
    site(
        0x22fc08,
        414,
        0x072168a054d2dff5,
        add_flavor_items,
        &[
            0x22fc18, 0x22fc30, 0x22fc4a, 0x22fc63, 0x22fc8c, 0x22fca5, 0x22fce5, 0x22fcfe,
            0x22fd3b, 0x22fd51, 0x22fd78, 0x22fd8e,
        ],
    ),
    site(
        0x22ff53,
        380,
        0x6af432ca5cade921,
        setup_button_key_text,
        &[
            0x22ff64, 0x22ff73, 0x22ff7d, 0x22ffc2, 0x22ffef, 0x230079, 0x230080, 0x230087,
            0x230092, 0x2300a7, 0x2300ae, 0x2300bc,
        ],
    ),
    site(
        0x2300cf,
        27,
        0x20e214423df567a6,
        screen_animation_level,
        &[0x2300d4],
    ),
    site(
        0x230134,
        32,
        0xc2ee0845e5b35bd8,
        string_by_id,
        &[0x230145, 0x230152],
    ),
    site(0x230154, 30, 0xac6057004c41db06, set_screen_id, &[0x230165]),
    site(
        0x230172,
        35,
        0xb9db4dd29a603208,
        local_string_id,
        &[0x23017a, 0x23018d],
    ),
    site(
        0x230195,
        46,
        0x4221600026f9b84c,
        string_id_in_definition,
        &[],
    ),
    site(
        0x2301c3,
        91,
        0xc4f435ca6e1e3cda,
        serialize,
        &[0x2301cc, 0x2301ed],
    ),
    site(
        0x23021e,
        71,
        0xc5f293edab179be0,
        deserialize,
        &[0x230245, 0x23025b, 0x230261],
    ),
    site(
        0x230265,
        53,
        0x3e778ea3b9cf78af,
        has_overlays,
        &[0x230271, 0x23027c, 0x230289],
    ),
    site(
        0x23029a,
        218,
        0x3c5d6d4ae2e65b09,
        overlays_other_interface,
        &[
            0x2302a4, 0x2302ad, 0x2302b8, 0x2302e1, 0x2302f2, 0x230300, 0x23030e, 0x23031c,
            0x230330, 0x23033e, 0x23034c, 0x23035a, 0x230368,
        ],
    ),
    site(0x234e43, 33, 0x61131027aac2c621, channel_construct, &[]),
    site(0x234e64, 29, 0x518eab1901315e61, channel_initialize, &[]),
    site(
        0x234e81,
        59,
        0x8bd0f372615a5ed9,
        channel_dispose,
        &[0x234e91, 0x234ea1, 0x234eb1],
    ),
    site(
        0x234ebc,
        208,
        0xc78895847a56c82d,
        channel_update,
        &[
            0x234ed9, 0x234ee3, 0x234eec, 0x234ef4, 0x234f02, 0x234f0e, 0x234f17, 0x234f29,
            0x234f42, 0x234f53, 0x234f63, 0x234f6f, 0x234f7b,
        ],
    ),
    site(
        0x23515d,
        64,
        0x8daf5e475927793c,
        process_one_event,
        &[0x235165, 0x235193],
    ),
    site(0x23519d, 55, 0x2120ed0cec9c1f4f, go_forward, &[0x2351bb]),
    site(0x2351d4, 22, 0x1eeaf74ab79d5d55, go_backward, &[0x2351e9]),
    site(
        0x235246,
        48,
        0xc3169566be55e3cf,
        can_handle_events,
        &[0x235255],
    ),
    site(0x235276, 30, 0x041838e6453c8c66, responds_to, &[]),
    site(0x235294, 44, 0x9ecbb50e1180ff10, responds_to_only, &[]),
    site(
        0x2352c0,
        19,
        0xcb1d86668f0b295b,
        dispose_outgoing,
        &[0x2352cd],
    ),
    site(
        0x23531c,
        78,
        0x36052b94c8739ab5,
        recover_from_tag_load,
        &[0x235354, 0x23535b, 0x235367],
    ),
    site(
        0x23536a,
        33,
        0xd9c139bd919041f0,
        set_focused_widget,
        &[0x235373],
    ),
    site(
        0x23538b,
        26,
        0x85258d04ef0dd180,
        transition_out,
        &[0x2353a4],
    ),
    site(
        0x23546b,
        27,
        0x87901c40369082da,
        stacked_construct,
        &[0x235472],
    ),
    site(0x235486, 9, 0xb6802c1434a6a418, stacked_initialize, &[]),
    site(
        0x23548f,
        27,
        0x8b85dd596734fe7a,
        stacked_dispose,
        &[0x23549d, 0x2354a4],
    ),
    site(
        0x2354aa,
        141,
        0xd53f98df9c794196,
        stacked_go_forward,
        &[
            0x2354d3, 0x2354dd, 0x2354e7, 0x2354fd, 0x235508, 0x235516, 0x235525, 0x235530,
        ],
    ),
    site(
        0x235537,
        8,
        0x0c9e6e761b7c4516,
        stacked_go_backward,
        &[0x23553e],
    ),
    site(
        0x23553f,
        126,
        0xdae7b70b80213112,
        go_backward_multiple,
        &[0x23556c, 0x23557f, 0x23558a, 0x2355a2, 0x2355b6],
    ),
    site(
        0x2355bd,
        48,
        0xf406c33f27cb9e20,
        go_backward_to,
        &[0x2355e2],
    ),
    site(0x2355ed, 57, 0x6e4d00ce3c709025, push_widget, &[0x2355f4]),
    site(0x235626, 33, 0x94e72c707e3224c3, pop_widget, &[0x235642]),
    site(0x235647, 26, 0x0be7fdcce4b7890b, dispose_stack, &[0x235657]),
    site(
        0x23566a,
        110,
        0x7b0c37c0968c48d4,
        add_to_render_list,
        &[0x235678, 0x235693, 0x2356b6],
    ),
    site(
        0x23620d,
        40,
        0x6e0d41bdc8372217,
        global_string,
        &[0x23621e, 0x236233],
    ),
    site(
        0x236235,
        40,
        0x51e3cc79c87ba333,
        global_bitmap,
        &[0x23623d, 0x236255],
    ),
    site(
        0x23625d,
        60,
        0x7ae44a84d3c47ca5,
        precache_bitmaps,
        &[0x23628f],
    ),
    site(0x2363d4, 107, 0xbb17e39a1d38be4f, title_safe_offsets, &[]),
    site(0x2365e0, 23, 0x74efa76684be5dc2, player_model_string, &[]),
    site(
        0x2365f7,
        40,
        0xdfdd2587d94ffe0f,
        error_display_allowed,
        &[0x2365ff, 0x23660a],
    ),
    site(
        0x2b01eb,
        317,
        0x1720179ad3f76043,
        bitmap_construct,
        &[0x2b0201, 0x2b025d, 0x2b029c],
    ),
    site(
        0x2b0540,
        37,
        0x138d60558ce83c70,
        bitmap_render,
        &[0x2b054d, 0x2b055b, 0x2b0562],
    ),
    site(0x2b0a14, 52, 0xe0e81fcfda78a99a, set_sprite_frame, &[]),
    site(
        0x2b0a48,
        15,
        0x6a4c853b65670931,
        ignores_list_skin_size,
        &[],
    ),
    site(
        0x2b0a57,
        17,
        0x7af1142e6fd7f9e7,
        frame_follows_list_position,
        &[],
    ),
    site(0x2b0a68, 19, 0x10ea05bf6ea4d90c, is_progress_bar, &[]),
    site(0x2b0a7b, 88, 0x016b5d9176e69197, set_bitmap, &[0x2b0a98]),
    site(
        0x2b0ad3,
        70,
        0x31c3fac25776317e,
        set_local_bitmap,
        &[0x2b0adf, 0x2b0ae8, 0x2b0b0b, 0x2b0b15],
    ),
    site(0x2b0b19, 69, 0xdd8d8f2a86fda8da, current_bitmap, &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees outside this module that the lift must keep. Virtual calls
/// take their targets from guest memory.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

/// Each with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 47] = [
    (0x8cc20, 0),
    (0x12360, 0),
    (0x13cb40, 0),
    (0x137550, 0),
    (0x137610, 0),
    (0x138800, 0),
    (0x13fac0, 0),
    (0x148148, 0),
    (0x148350, 0),
    (0x1480ed, 4),
    (0x1490ec, 0),
    (0x149f49, 0x10),
    (0x1a0180, 4),
    (0x1a47fd, 4),
    (0x1a4826, 4),
    (0x22cc8e, 0),
    (0x22e27b, 4),
    (0x22e3b4, 0),
    (0x22e957, 4),
    (0x22e9aa, 0),
    (0x22eb18, 0),
    (0x22eb43, 0),
    (0x22ecb4, 4),
    (0x22ed7a, 0),
    (0x22ee64, 4),
    (0x22eeb5, 0),
    (0x22eeee, 0),
    (0x22f0ff, 0),
    (0x22f4cd, 0),
    (0x22f871, 0),
    (0x22f9bf, 8),
    (0x22fa30, 4),
    (0x24bc12, 4),
    (0x24c447, 0),
    (0x24c515, 4),
    (0x253746, 4),
    (0x2538a6, 0xc),
    (0x253bc9, 0),
    (0x253cff, 4),
    (0x2afd97, 8),
    (0x2afdbc, 4),
    (0x2b0565, 8),
    (0x2b07e2, 8),
    (0x2b0b5e, 0),
    (0x2baf38, 0),
    (0x320870, 0),
    (0x3207ed, 0),
];

// Channels: each holds a shown screen at +8, a pending one at +0xc and an
// outgoing one at +0x30.

fn channel_construct(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.ecx;
    cpu.ecx = logic(cpu, 0);
    let at = |offset: u32| cpu.eax.wrapping_add(offset);
    mem.set_u32(at(0), 0x45_99dc)?;
    mem.set_u32(at(4), 4)?;
    for offset in [8, 0xc, 0x1c, 0x30, 0x34] {
        mem.set_u32(at(offset), 0)?;
    }
    mem.ret(cpu, 0)
}

fn channel_initialize(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.ecx;
    let channel = cpu.edx;
    let at = |offset: u32| channel.wrapping_add(offset);
    for offset in [8, 0xc] {
        clear(cpu, mem, at(offset))?;
    }
    push(cpu, mem, 8)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = at(0x10);
    rep_stosd(cpu, mem)?;
    for offset in [0x30, 0x34] {
        clear(cpu, mem, at(offset))?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Disposes the screen ESI names from `[edi+offset]`, if any, resuming at
/// `resume`; false when the slot is empty.
fn dispose_slot(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    offset: u32,
    resume: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    cpu.esi = mem.u32(cpu.edi.wrapping_add(offset))?;
    if logic(cpu, cpu.esi) == 0 {
        return Ok(None);
    }
    mem.call(cpu, 0x14_8148, resume).map(Some)
}

fn channel_dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const SLOTS: [(u32, u32); 3] = [(8, 0x23_4e91), (0xc, 0x23_4ea1), (0x30, 0x23_4eb1)];
    let mut next = 0;
    if pc == 0x23_4e81 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
    } else {
        next = SLOTS
            .iter()
            .position(|&(_, at)| at == pc)
            .map_or(3, |i| i + 1);
        if let Some(&(offset, _)) = SLOTS.get(next.wrapping_sub(1)) {
            clear(cpu, mem, cpu.edi.wrapping_add(offset))?;
        }
    }
    for &(offset, resume) in &SLOTS[next..] {
        if let Some(call) = dispose_slot(cpu, mem, offset, resume)? {
            return Ok(call);
        }
    }
    clear(cpu, mem, cpu.edi.wrapping_add(0x34))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Promotes the pending screen and drops the outgoing one.
fn channel_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_4ebc => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
            if logic(cpu, cpu.ecx) == 0 {
                return tick_screens(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.edi.wrapping_add(0x10);
            cpu.ebx = set_low(cpu.ebx, mem.u8(cpu.esi)?);
            cpu.ebx = set_low(cpu.ebx, cpu.ebx as u8 & 1);
            logic8(cpu, cpu.ebx);
            virtual_call(cpu, mem, cpu.eax, 0x44, 0x23_4ed9)
        }
        0x23_4ed9 => {
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0xc))?;
            push(cpu, mem, 1)?;
            mem.call(cpu, 0x22_ecb4, 0x23_4ee3)
        }
        0x23_4ee3 => {
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            virtual_call(cpu, mem, cpu.eax, 0x48, 0x23_4eec)
        }
        0x23_4eec => {
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            virtual_call(cpu, mem, cpu.eax, 0x4c, 0x23_4ef4)
        }
        0x23_4ef4 => {
            let flagged = !zero8(cpu, cpu.ebx);
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
            push(cpu, mem, u32::from(flagged))?;
            let resume = if flagged { 0x23_4f02 } else { 0x23_4f17 };
            mem.call(cpu, 0x22_e957, resume)
        }
        0x23_4f02 => {
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            cpu.edx = cpu.edi.wrapping_add(0x20);
            push(cpu, mem, cpu.edx)?;
            virtual_call(cpu, mem, cpu.eax, 0x64, 0x23_4f0e)
        }
        0x23_4f0e | 0x23_4f17 => {
            let shown = mem.u32(cpu.edi.wrapping_add(8))?;
            cmp(cpu, shown, 0);
            if shown == 0 {
                return promote(cpu, mem);
            }
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x30))?;
            if logic(cpu, cpu.esi) != 0 {
                return mem.call(cpu, 0x14_8148, 0x23_4f29);
            }
            retire(cpu, mem)
        }
        0x23_4f29 => retire(cpu, mem),
        0x23_4f42 => promote(cpu, mem),
        0x23_4f53 => {
            let focused = !zero8(cpu, cpu.eax);
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            if focused {
                return tick_screens(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
            push(cpu, mem, 1)?;
            mem.call(cpu, 0x22_ecb4, 0x23_4f63)
        }
        0x23_4f63 => tick_screens(cpu, mem),
        0x23_4f6f => tick_shown(cpu, mem),
        _ => tick_outgoing(cpu, mem),
    }
}

fn retire(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(8))?;
    if logic(cpu, cpu.ecx) == 0 {
        return promote(cpu, mem);
    }
    let flagged = !zero8(cpu, cpu.ebx);
    mem.set_u32(cpu.edi.wrapping_add(0x30), cpu.ecx)?;
    push(cpu, mem, if flagged { 2 } else { 3 })?;
    mem.call(cpu, 0x22_e957, 0x23_4f42)
}

fn promote(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let pending = cpu.edi.wrapping_add(0xc);
    cpu.eax = mem.u32(pending)?;
    clear(cpu, mem, pending)?;
    cpu.esi = cpu.eax;
    mem.set_u32(cpu.edi.wrapping_add(8), cpu.eax)?;
    mem.call(cpu, 0x22_ed7a, 0x23_4f53)
}

fn tick_screens(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
    if logic(cpu, cpu.ecx) != 0 {
        cpu.eax = mem.u32(cpu.ecx)?;
        return virtual_call(cpu, mem, cpu.eax, 0xc, 0x23_4f6f);
    }
    tick_shown(cpu, mem)
}

fn tick_shown(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(8))?;
    if logic(cpu, cpu.ecx) != 0 {
        cpu.eax = mem.u32(cpu.ecx)?;
        return virtual_call(cpu, mem, cpu.eax, 0xc, 0x23_4f7b);
    }
    tick_outgoing(cpu, mem)
}

fn tick_outgoing(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(cpu.edi.wrapping_add(0x30))?;
    if logic(cpu, cpu.edi) != 0 {
        cpu.eax = mem.u32(cpu.edi)?;
        cpu.ecx = cpu.edi;
        cpu.edi = pop(cpu, mem)?;
        return Ok(TransferAbi::jump(mem.u32(cpu.eax.wrapping_add(0xc))?));
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX the channel, EDI the event: offers it up the focus chain.
fn process_one_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let done = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = pop(cpu, mem)?;
        mem.ret(cpu, 0)
    };
    match pc {
        0x23_515d => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x23_5246, 0x23_5165)
        }
        0x23_5165 => {
            if zero8(cpu, cpu.eax) {
                cpu.eax = set_low(cpu.eax, 1);
                return done(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x34))?;
            if logic(cpu, cpu.eax) != 0 {
                cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
                cpu.edx = logic(cpu, 0);
                cpu.edx = 1u32.wrapping_shl(cpu.ecx);
                loop {
                    cpu.ecx = read_word(mem, cpu.eax.wrapping_add(8))? as i16 as u32;
                    if logic(cpu, cpu.edx & cpu.ecx) != 0 {
                        break;
                    }
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
                    if logic(cpu, cpu.eax) == 0 {
                        break;
                    }
                }
                if logic(cpu, cpu.eax) != 0 {
                    cpu.edx = mem.u32(cpu.eax)?;
                    push(cpu, mem, cpu.edi)?;
                    cpu.ecx = cpu.eax;
                    return virtual_call(cpu, mem, cpu.edx, 0x28, 0x23_5193);
                }
            }
            logic(cpu, 0);
            cpu.eax = set_low(cpu.eax, 0);
            done(cpu, mem)
        }
        _ => done(cpu, mem),
    }
}

/// ECX the channel, `[esp+4]` a screen, `[esp+8]` its load request.
fn go_forward(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_519d {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = stack(cpu, mem, 8)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        let pending = cpu.edi.wrapping_add(0xc);
        let held = mem.u32(pending)?;
        cmp(cpu, held, cpu.ebx);
        if held == cpu.ebx {
            clear(cpu, mem, pending)?;
        }
        cpu.esi = mem.u32(pending)?;
        if logic(cpu, cpu.esi) != 0 {
            return mem.call(cpu, 0x14_8148, 0x23_51bb);
        }
    } else {
        clear(cpu, mem, cpu.edi.wrapping_add(0xc))?;
    }
    cpu.esi = stack(cpu, mem, 0x14)?;
    push(cpu, mem, 8)?;
    mem.set_u32(cpu.edi.wrapping_add(0xc), cpu.ebx)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = add(cpu, cpu.edi, 0x10);
    rep_movsd(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn go_backward(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_51d4 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
        return leave_screen(cpu, mem, 2, 0x23_51e9);
    }
    mem.ret(cpu, 0)
}

/// Starts the screen ECX names on transition `kind` unless it forbids it.
fn leave_screen(cpu: &mut CpuAbi, mem: &mut Guest, kind: u32, resume: u32) -> Outcome {
    cpu.eax = logic(cpu, 0);
    cpu.eax = u32::from(mem.u8(cpu.ecx.wrapping_add(0x42))?) >> 1;
    if zero8(cpu, cpu.eax & 1) {
        push(cpu, mem, kind)?;
        return mem.call(cpu, 0x22_e957, resume);
    }
    mem.ret(cpu, 0)
}

fn transition_out(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_538b {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
        if logic(cpu, cpu.ecx) != 0 {
            return leave_screen(cpu, mem, 3, 0x23_53a4);
        }
    }
    mem.ret(cpu, 0)
}

/// ESI the channel: AL whether its focused widget may take input.
fn can_handle_events(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_5246 {
        cpu.edx = mem.u32(cpu.esi.wrapping_add(0x34))?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = set_low(cpu.ebx, 0);
        logic(cpu, 0);
        if logic(cpu, cpu.edx) != 0 {
            return mem.call(cpu, 0x22_eeee, 0x23_5255);
        }
    } else if logic(cpu, cpu.eax) != 0 {
        let shown = mem.u32(cpu.esi.wrapping_add(8))?;
        cmp(cpu, cpu.eax, shown);
        if cpu.eax == shown {
            cpu.ecx = logic(cpu, 0);
            cpu.ecx = u32::from(mem.u8(cpu.eax.wrapping_add(0x42))?) >> 1;
            if zero8(cpu, cpu.ecx & 1) {
                let flags = mem.u8(cpu.eax.wrapping_add(0x42))?;
                if zero8(cpu, u32::from(flags & 1)) {
                    // `inc bl`, from zero.
                    cpu.ebx = set_low(cpu.ebx, 1);
                    set_flags(cpu, STATUS & !CF, 0, STATUS & !CF);
                }
            }
        }
    }
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `inc edx` from zero, shifted by the controller at `[esp+4]`.
fn controller_bit(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.ecx = stack(cpu, mem, 4)?;
    cpu.edx = logic(cpu, 0);
    cpu.edx = 1u32.wrapping_shl(cpu.ecx);
    Ok(())
}

fn responds_to(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x34))?;
    cpu.eax = set_low(cpu.eax, 0);
    logic(cpu, 0);
    if logic(cpu, cpu.ecx) != 0 {
        cpu.eax = read_word(mem, cpu.ecx.wrapping_add(8))? as i16 as u32;
        controller_bit(cpu, mem)?;
        let set = logic(cpu, cpu.edx & cpu.eax) != 0;
        cpu.eax = set_low(cpu.eax, set.into());
    }
    mem.ret(cpu, 4)
}

fn responds_to_only(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x34))?;
    cpu.eax = set_low(cpu.eax, 0);
    logic(cpu, 0);
    if logic(cpu, cpu.ecx) != 0 {
        let mask = read_word(mem, cpu.ecx.wrapping_add(8))?;
        cpu.eax = set_word(cpu.eax, mask);
        sub_flags(cpu, mask.into(), 0xffff, 16);
        if mask != 0xffff {
            controller_bit(cpu, mem)?;
            cpu.eax = mask as i16 as u32;
            if logic(cpu, cpu.eax & cpu.edx) != 0 {
                cpu.eax = set_low(cpu.eax, 1);
                return mem.ret(cpu, 4);
            }
        }
        cpu.eax = set_low(cpu.eax, 0);
        logic(cpu, 0);
    }
    mem.ret(cpu, 4)
}

fn dispose_outgoing(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let outgoing = |cpu: &CpuAbi| cpu.edi.wrapping_add(0x30);
    if pc == 0x23_52c0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(outgoing(cpu))?;
        if logic(cpu, cpu.esi) != 0 {
            return mem.call(cpu, 0x14_8148, 0x23_52cd);
        }
    } else {
        clear(cpu, mem, outgoing(cpu))?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Reloads the screen a failed tag load left half built.
fn recover_from_tag_load(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_531c => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let channel = cpu.esi;
            let at = |offset: u32| channel.wrapping_add(offset);
            let state = read_word(mem, at(0x10))?;
            sub_flags(cpu, state.into(), 0x7fff, 16);
            if state != 0x7fff {
                return recovered(cpu, mem);
            }
            let value = mem.u32(at(0x2c))?;
            push(cpu, mem, value)?;
            clear(cpu, mem, local(cpu, -0x14))?;
            let value = mem.u32(at(0x18))?;
            push(cpu, mem, value)?;
            mem.write(at(0x10), [0, 0])?;
            logic(cpu, 0);
            let value = mem.u32(at(0x14))?;
            push(cpu, mem, value)?;
            cpu.eax = logic(cpu, 0);
            cpu.eax = read_word(mem, at(0x12))?.into();
            cpu.edx = at(0x20);
            cpu.ecx = local(cpu, -0x20);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = set_word(cpu.eax, 0);
            logic(cpu, 0);
            mem.call(cpu, 0x14_9f49, 0x23_5354)
        }
        0x23_5354 => {
            cpu.eax = local(cpu, -0x20);
            push(cpu, mem, cpu.eax)?;
            virtual_call(cpu, mem, cpu.esi, 0x2c, 0x23_535b)
        }
        0x23_535b => {
            cpu.edx = mem.u32(cpu.esi)?;
            cpu.ecx = local(cpu, -0x20);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.edx, 0x18, 0x23_5367)
        }
        _ => recovered(cpu, mem),
    }
}

fn recovered(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EDX a widget, ESI the channel: focuses it if it belongs there.
fn set_focused_widget(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    // All three success paths join at 0x235387, including clearing focus.
    'focus: {
        if pc == 0x23_536a {
            if logic(cpu, cpu.edx) != 0 {
                return mem.call(cpu, 0x22_eeee, 0x23_5373);
            }
            break 'focus;
        }
        if logic(cpu, cpu.eax) != 0 {
            for offset in [8, 0xc] {
                let screen = mem.u32(cpu.esi.wrapping_add(offset))?;
                cmp(cpu, cpu.eax, screen);
                if cpu.eax == screen {
                    break 'focus;
                }
            }
        }
        let kind = mem.u32(cpu.edx.wrapping_add(4))?;
        cmp(cpu, kind, 0);
        if kind != 0 {
            return mem.ret(cpu, 0);
        }
    }
    mem.set_u32(cpu.esi.wrapping_add(0x34), cpu.edx)?;
    mem.ret(cpu, 0)
}

/// The channel with a history stack at +0x38.
fn stacked_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_546b {
        cpu.ecx = cpu.edx;
        return mem.call(cpu, 0x23_4e43, 0x23_5472);
    }
    cpu.eax = logic(cpu, 0);
    mem.set_u32(cpu.edx.wrapping_add(0x38), cpu.eax)?;
    mem.set_u8(cpu.edx.wrapping_add(0x3c), 0)?;
    mem.set_u8(cpu.edx.wrapping_add(0x3d), 0)?;
    mem.set_u32(cpu.edx, 0x45_99a8)?;
    cpu.eax = cpu.edx;
    mem.ret(cpu, 0)
}

fn stacked_initialize(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clear(cpu, mem, cpu.ecx.wrapping_add(0x38))?;
    Ok(TransferAbi::jump(0x23_4e64))
}

fn stacked_dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let keep = |cpu: &CpuAbi| cpu.esi.wrapping_add(0x3d);
    if pc == 0x23_548f {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        let kept = mem.u8(keep(cpu))?;
        cmp8(cpu, kept.into(), 0);
        if kept == 0 {
            return mem.call(cpu, 0x23_5647, 0x23_549d);
        }
    }
    if pc != 0x23_54a4 {
        cpu.ecx = cpu.esi;
        return mem.call(cpu, 0x23_4e81, 0x23_54a4);
    }
    mem.set_u8(keep(cpu), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX the channel, `[esp+4]` the next screen, `[esp+8]` its request:
/// records the shown screen on the history first.
fn stacked_go_forward(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_54aa => {
            frame(cpu, mem)?;
            reserve(cpu, 0x28);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.edi = cpu.ecx;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(8))?;
            if logic(cpu, cpu.esi) == 0 {
                return after_history(cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, 0xc))?;
            let request = mem.u8(cpu.eax)?;
            if !zero8(cpu, u32::from(request & 6)) {
                return after_history(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi)?;
            clear(cpu, mem, local(cpu, -0x1c))?;
            cpu.ebx = set_word(cpu.ebx, read_word(mem, cpu.esi.wrapping_add(8))?);
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x68, 0x23_54d3)
        }
        0x23_54d3 | 0x23_54dd => {
            let (at, slot, resume) = if pc == 0x23_54d3 {
                (-4, 0x54, 0x23_54dd)
            } else {
                (-8, 0x50, 0x23_54e7)
            };
            mem.set_u32(local(cpu, at), cpu.eax)?;
            method(cpu, mem, cpu.esi, slot, resume)
        }
        0x23_54e7 => {
            let value = mem.u32(local(cpu, -4))?;
            push(cpu, mem, value)?;
            cpu.edx = logic(cpu, 0);
            let value = mem.u32(local(cpu, -8))?;
            push(cpu, mem, value)?;
            cpu.ecx = local(cpu, -0x28);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = set_word(cpu.eax, 2);
            mem.call(cpu, 0x14_9f49, 0x23_54fd)
        }
        0x23_54fd => {
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = local(cpu, -0x18);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x60, 0x23_5508)
        }
        0x23_5508 => {
            let value = mem.u32(cpu.esi.wrapping_add(0x70))?;
            push(cpu, mem, value)?;
            cpu.eax = local(cpu, -0x28);
            push(cpu, mem, cpu.eax)?;
            cpu.ebx = cpu.edi;
            mem.call(cpu, 0x23_55ed, 0x23_5516)
        }
        0x23_5516 => after_history(cpu, mem),
        0x23_5525 => enter(cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 8)
        }
    }
}

fn after_history(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = mem.u32(local(cpu, 0xc))?;
    let request = mem.u8(cpu.ebx)?;
    if !zero8(cpu, u32::from(request & 4)) {
        cpu.esi = cpu.edi;
        return mem.call(cpu, 0x23_5647, 0x23_5525);
    }
    enter(cpu, mem)
}

fn enter(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    let screen = mem.u32(local(cpu, 8))?;
    push(cpu, mem, screen)?;
    cpu.ecx = cpu.edi;
    mem.call(cpu, 0x23_519d, 0x23_5530)
}

fn stacked_go_backward(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_5537 {
        cpu.eax = mem.u32(cpu.ecx)?;
        push(cpu, mem, 1)?;
        return virtual_call(cpu, mem, cpu.eax, 0x2c, 0x23_553e);
    }
    mem.ret(cpu, 0)
}

/// ECX the channel, `[esp+4]` how many history entries to step back.
fn go_backward_multiple(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_553f => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            cpu.eax = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = logic(cpu, 0);
            sub_flags(cpu, cpu.eax & 0xffff, 1, 16);
            push(cpu, mem, cpu.edi)?;
            let count = cpu.eax as u16 as i16;
            cpu.edi = cpu.ecx;
            mem.set_u32(local(cpu, -0x14), cpu.ebx)?;
            if count > 1 {
                cpu.eax = dec(cpu, cpu.eax);
                cpu.esi = cpu.eax & 0xffff;
                return drop_entry(cpu, mem);
            }
            take_entry(cpu, mem)
        }
        0x23_556c => {
            cpu.esi = dec(cpu, cpu.esi);
            if cpu.esi != 0 {
                drop_entry(cpu, mem)
            } else {
                take_entry(cpu, mem)
            }
        }
        0x23_557f => {
            let flags = local(cpu, -0x20);
            let value = mem.u8(flags)? | 3;
            mem.set_u8(flags, value)?;
            logic8(cpu, value.into());
            cpu.eax = flags;
            push(cpu, mem, cpu.eax)?;
            let loader = mem.u32(local(cpu, -4))?;
            mem.call(cpu, loader, 0x23_558a)
        }
        0x23_55a2 => {
            mem.set_u32(cpu.edi.wrapping_add(0x30), cpu.ebx)?;
            retire_shown(cpu, mem)
        }
        _ => stepped_back(cpu, mem),
    }
}

fn drop_entry(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let top = mem.u32(cpu.edi.wrapping_add(0x38))?;
    cmp(cpu, top, cpu.ebx);
    if top == cpu.ebx {
        return take_entry(cpu, mem);
    }
    cpu.eax = local(cpu, -0x20);
    push(cpu, mem, cpu.eax)?;
    cpu.edx = cpu.edi;
    mem.call(cpu, 0x23_5626, 0x23_556c)
}

fn take_entry(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let top = mem.u32(cpu.edi.wrapping_add(0x38))?;
    cmp(cpu, top, cpu.ebx);
    if top != cpu.ebx {
        cpu.eax = local(cpu, -0x20);
        push(cpu, mem, cpu.eax)?;
        cpu.edx = cpu.edi;
        return mem.call(cpu, 0x23_5626, 0x23_557f);
    }
    let empties = mem.u8(cpu.edi.wrapping_add(0x3c))?;
    cmp8(cpu, empties.into(), cpu.ebx);
    if empties == cpu.ebx as u8 {
        return stepped_back(cpu, mem);
    }
    let shown = mem.u32(cpu.edi.wrapping_add(8))?;
    cmp(cpu, shown, cpu.ebx);
    if shown == cpu.ebx {
        return stepped_back(cpu, mem);
    }
    cpu.esi = mem.u32(cpu.edi.wrapping_add(0x30))?;
    cmp(cpu, cpu.esi, cpu.ebx);
    if cpu.esi != cpu.ebx {
        return mem.call(cpu, 0x14_8148, 0x23_55a2);
    }
    retire_shown(cpu, mem)
}

fn retire_shown(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(8))?;
    cmp(cpu, cpu.ecx, cpu.ebx);
    if cpu.ecx == cpu.ebx {
        return stepped_back(cpu, mem);
    }
    push(cpu, mem, 2)?;
    mem.set_u32(cpu.edi.wrapping_add(0x30), cpu.ecx)?;
    mem.call(cpu, 0x22_e957, 0x23_55b6)
}

fn stepped_back(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Steps back to the history entry of screen `[esp+4]`.
fn go_backward_to(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_55bd {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x38))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        cpu.esi = inc(cpu, cpu.esi);
        if logic(cpu, cpu.eax) != 0 {
            loop {
                cpu.edx = mem.u32(cpu.eax.wrapping_add(0x24))?;
                let wanted = stack(cpu, mem, 8)?;
                cmp(cpu, cpu.edx, wanted);
                if cpu.edx == wanted {
                    break;
                }
                cpu.eax = mem.u32(cpu.eax)?;
                cpu.esi = inc(cpu, cpu.esi);
                if logic(cpu, cpu.eax) == 0 {
                    break;
                }
            }
            if logic(cpu, cpu.eax) != 0 {
                cpu.eax = mem.u32(cpu.ecx)?;
                push(cpu, mem, cpu.esi)?;
                return virtual_call(cpu, mem, cpu.eax, 0x2c, 0x23_55e2);
            }
        }
        cpu.esi = logic(cpu, 0);
    }
    cpu.eax = set_word(cpu.eax, cpu.esi as u16);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EBX the channel: pushes the 0x20-byte request at `[esp+4]` for screen
/// `[esp+8]`.
fn push_widget(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_55ed {
        push(cpu, mem, 0x28)?;
        return mem.call(cpu, 0x1a_47fd, 0x23_55f4);
    }
    if logic(cpu, cpu.eax) != 0 {
        clear(cpu, mem, cpu.eax.wrapping_add(0x10))?;
    } else {
        cpu.eax = logic(cpu, 0);
    }
    if logic(cpu, cpu.eax) != 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = stack(cpu, mem, 8)?;
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, 8)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.edi = cpu.eax.wrapping_add(4);
        rep_movsd(cpu, mem)?;
        cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x38))?;
        mem.set_u32(cpu.eax, cpu.ecx)?;
        cpu.ecx = stack(cpu, mem, 0x10)?;
        cpu.edi = pop(cpu, mem)?;
        mem.set_u32(cpu.eax.wrapping_add(0x24), cpu.ecx)?;
        mem.set_u32(cpu.ebx.wrapping_add(0x38), cpu.eax)?;
        cpu.esi = pop(cpu, mem)?;
    }
    mem.ret(cpu, 8)
}

/// EDX the channel: pops the top history request into `[esp+4]`.
fn pop_widget(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_5626 {
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x38))?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0xc)?;
        push(cpu, mem, 8)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.esi = cpu.eax.wrapping_add(4);
        rep_movsd(cpu, mem)?;
        cpu.ecx = mem.u32(cpu.eax)?;
        push(cpu, mem, cpu.eax)?;
        mem.set_u32(cpu.edx.wrapping_add(0x38), cpu.ecx)?;
        return mem.call(cpu, 0x1a_4826, 0x23_5642);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn dispose_stack(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_5647 {
        reserve(cpu, 0x20);
    }
    let top = mem.u32(cpu.esi.wrapping_add(0x38))?;
    cmp(cpu, top, 0);
    if top != 0 {
        cpu.eax = cpu.esp;
        push(cpu, mem, cpu.eax)?;
        cpu.edx = cpu.esi;
        return mem.call(cpu, 0x23_5626, 0x23_5657);
    }
    cpu.esp = add(cpu, cpu.esp, 0x20);
    mem.ret(cpu, 0)
}

/// Appends widget `[esp+4]` and its visible descendants to the list at
/// `[esp+8]`, counted at `[esp+0xc]`, of at most 256.
fn add_to_render_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_566a => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(local(cpu, 8))?;
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            virtual_call(cpu, mem, cpu.eax, 0x40, 0x23_5678)
        }
        0x23_5678 => {
            if zero8(cpu, cpu.eax) {
                return listed(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x14))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0x10))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(local(cpu, 0xc))?;
            next_listed(cpu, mem)
        }
        0x23_5693 => {
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x18))?;
            next_listed(cpu, mem)
        }
        _ => {
            cpu.eax = mem.u32(cpu.esi)?;
            let at = triple(cpu).wrapping_add(4);
            mem.set_u32(at, low_ss(cpu, 0))?;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = set_word(cpu.ecx, read_word(mem, cpu.ebx.wrapping_add(0x6a))?);
            let at = triple(cpu).wrapping_add(8);
            mem.write(at, (cpu.ecx as u16).to_le_bytes())?;
            let count = inc(cpu, mem.u32(cpu.esi)?);
            mem.set_u32(cpu.esi, count)?;
            listed_self(cpu, mem)
        }
    }
}

/// `lea eax, [eax+eax*2]`, then the 12-byte entry's address.
fn triple(cpu: &mut CpuAbi) -> u32 {
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.edi.wrapping_add(cpu.eax.wrapping_mul(4))
}

fn next_listed(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    logic(cpu, cpu.eax);
    mem.set_u32(local(cpu, 8), cpu.eax)?;
    if cpu.eax != 0 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        let widget = mem.u32(local(cpu, 8))?;
        push(cpu, mem, widget)?;
        return mem.call(cpu, 0x23_566a, 0x23_5693);
    }
    cpu.eax = mem.u32(cpu.esi)?;
    cmp(cpu, cpu.eax, 0x100);
    if cpu.eax as i32 >= 0x100 {
        return listed_self(cpu, mem);
    }
    let at = triple(cpu);
    mem.set_u32(at, cpu.ebx)?;
    cpu.eax = cpu.ebx;
    mem.call(cpu, 0x22_e9aa, 0x23_56b6)
}

fn listed_self(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    listed(cpu, mem)
}

fn listed(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

// Text widgets and screen text.

fn string_updated(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_f4db => method(cpu, mem, cpu.esi, 8, 0x22_f4e2),
        0x22_f4e2 => {
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x32_0870, 0x22_f4e8)
        }
        _ => {
            let shown = cpu.esi.wrapping_add(0x3c);
            let first = read_word(mem, shown)?;
            sub_flags(cpu, first.into(), 0, 16);
            cpu.ecx = pop(cpu, mem)?;
            mem.write(cpu.esi.wrapping_add(0x3e), (cpu.eax as u16).to_le_bytes())?;
            if first as i16 >= 0 {
                mem.write(shown, [0, 0])?;
                logic(cpu, 0);
            }
            mem.ret(cpu, 0)
        }
    }
}

fn narrow_text_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    text_construct(pc, cpu, mem, 0x22_f4fa, 0x45_88b0)
}

fn wide_text_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    text_construct(pc, cpu, mem, 0x22_f532, 0x45_8930)
}

fn text_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, table: u32) -> Outcome {
    if pc == entry {
        return mem.call(cpu, 0x22_cc8e, entry + 5);
    }
    mem.set_u32(cpu.ecx, table)?;
    mem.write(cpu.ecx.wrapping_add(0x44), [0, 0])?;
    logic(cpu, 0);
    cpu.eax = cpu.ecx;
    mem.ret(cpu, 0)
}

/// ECX the text widget, `[esp+4]` up to 32 characters to copy in.
fn set_narrow_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_f50d => {
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.ebx = cpu.ecx;
            cpu.ecx = stack(cpu, mem, 0x10)?;
            push(cpu, mem, 0x20)?;
            cpu.edi = cpu.ebx.wrapping_add(0x44);
            cpu.esi = pop(cpu, mem)?;
            mem.call(cpu, 0x13_fac0, 0x22_f521)
        }
        0x22_f521 => {
            cpu.esi = cpu.ebx;
            mem.call(cpu, 0x22_f4db, 0x22_f528)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn set_wide_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_f545 => {
            cpu.eax = stack(cpu, mem, 4)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.esi = cpu.edi.wrapping_add(0x44);
            mem.call(cpu, 0x8_cc20, 0x22_f555)
        }
        0x22_f555 => {
            cpu.esi = cpu.edi;
            mem.call(cpu, 0x22_f4db, 0x22_f55c)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn narrow_block_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    block_construct(pc, cpu, mem, [0x22_f561, 0x22_f56c, 0x22_f57a, 0x22_f4fa])
}

fn wide_block_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    block_construct(pc, cpu, mem, [0x22_f583, 0x22_f58e, 0x22_f59c, 0x22_f532])
}

/// ESI the text block widget, built over a text of one width.
fn block_construct(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    [entry, based, done, text]: [u32; 4],
) -> Outcome {
    if pc == entry {
        let argument = stack(cpu, mem, 4)?;
        push(cpu, mem, argument)?;
        cpu.eax = cpu.esi;
        return mem.call(cpu, 0x25_3746, based);
    }
    if pc == based {
        cpu.ecx = cpu.esi.wrapping_add(0x74);
        mem.set_u32(cpu.esi, 0x45_8940)?;
        return mem.call(cpu, text, done);
    }
    cpu.eax = cpu.esi;
    mem.ret(cpu, 4)
}

/// AL: a list row draws only while its list has it selected.
fn list_item_should_render(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22_f6ab {
        cpu.edx = cpu.ecx;
        return mem.call(cpu, 0x22_e3b4, 0x22_f6b2);
    }
    if !zero8(cpu, cpu.eax) {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x10))?;
        if logic(cpu, cpu.ecx) != 0 {
            let kind = mem.u32(cpu.ecx.wrapping_add(4))?;
            cmp(cpu, kind, 5);
            if kind == 5 {
                let chosen = mem.u32(cpu.ecx.wrapping_add(0x70))?;
                cmp(cpu, cpu.edx, chosen);
                cpu.eax = set_low(cpu.eax, u8::from(cpu.edx == chosen));
            }
        }
    }
    mem.ret(cpu, 0)
}

/// `movsx eax, word [edi+0x5f0]`: the screen's pane.
fn pane(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.eax = read_word(mem, cpu.edi.wrapping_add(0x5f0))? as i16 as u32;
    Ok(())
}

/// `shl eax, 4; mov reg, [eax+ebx+offset]` of the pane's 16-byte record.
fn record(cpu: &mut CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    cpu.eax = shl(cpu, cpu.eax, 4);
    mem.u32(cpu.eax.wrapping_add(cpu.ebx).wrapping_add(offset))
}

/// EDI the screen, EBX its window's pane records, `[esp+4]` whether this is
/// the screen's own setup: builds the current pane.
fn setup_from_window_pane(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_f6ca => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            let own = mem.u8(local(cpu, 8))?;
            cmp8(cpu, own.into(), 0);
            if own == 0 {
                let current = read_word(mem, cpu.edi.wrapping_add(0x5f0))?;
                cpu.eax = set_word(cpu.eax, current);
                zero16(cpu, current);
                if (current as i16) < 0 {
                    return pane_done(cpu, mem);
                }
                cpu.eax = current as i16 as u32;
                let count = mem.u32(cpu.ebx.wrapping_add(4))?;
                cmp(cpu, cpu.eax, count);
                if cpu.eax as i32 >= count as i32 {
                    return pane_done(cpu, mem);
                }
            }
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x22_f871, 0x22_f6fa)
        }
        0x22_f6fa => {
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x22_f899, 0x22_f704)
        }
        0x22_f704 => pane_found(cpu, mem),
        0x22_f753 | 0x22_f7e6 => {
            pane(cpu, mem)?;
            cpu.esi = mem.u32(local(cpu, -4))?;
            cpu.eax = record(cpu, mem, 0xc)?;
            let shape = mem.u32(cpu.eax.wrapping_add(cpu.esi.wrapping_mul(4)))?;
            push(cpu, mem, shape)?;
            let resume = if pc == 0x22_f753 {
                0x22_f76c
            } else {
                0x22_f7ff
            };
            mem.call(cpu, 0x25_3cff, resume)
        }
        0x22_f76c => {
            cpu.eax = mem.u32(local(cpu, -8))?;
            cpu.esi = inc(cpu, cpu.esi);
            let count = mem.u32(cpu.eax.wrapping_add(4))?;
            cmp(cpu, cpu.esi, count);
            mem.set_u32(local(cpu, -4), cpu.esi)?;
            cpu.edx = cpu.eax;
            if (cpu.esi as i32) < count as i32 {
                own_block(cpu, mem)
            } else {
                own_tail(cpu, mem)
            }
        }
        0x22_f799 => {
            let own = mem.u32(local(cpu, 8))?;
            push(cpu, mem, own)?;
            pane_data(cpu, mem)
        }
        0x22_f7ff => {
            cpu.esi = inc(cpu, cpu.esi);
            let count = mem.u32(local(cpu, 8))?;
            cmp(cpu, cpu.esi, count);
            mem.set_u32(local(cpu, -4), cpu.esi)?;
            if (cpu.esi as i32) < count as i32 {
                shared_block(cpu, mem)
            } else {
                flavor(cpu, mem)
            }
        }
        0x22_f818 => {
            push(cpu, mem, 0)?;
            pane_data(cpu, mem)
        }
        0x22_f82d => {
            cpu.eax = mem.u32(local(cpu, -0xc))?;
            let flags = mem.u8(cpu.eax)?;
            if zero8(cpu, u32::from(flags & 2)) {
                return flavor(cpu, mem);
            }
            pane(cpu, mem)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = record(cpu, mem, 0)?;
            mem.set_u8(cpu.eax.wrapping_add(0x7e), 1)?;
            pane(cpu, mem)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = record(cpu, mem, 0)?;
            cpu.ecx = add(cpu, cpu.ecx, 0x80);
            cpu.edx = cpu.edi.wrapping_add(0x5f8);
            mem.call(cpu, 0x22_f4cd, 0x22_f866)
        }
        0x22_f866 => flavor(cpu, mem),
        _ => pane_left(cpu, mem),
    }
}

fn pane_found(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = logic(cpu, 0);
    let screen = mem.u32(local(cpu, -0xc))?;
    cmp(cpu, screen, cpu.esi);
    cpu.edx = cpu.eax;
    mem.set_u32(local(cpu, -8), cpu.edx)?;
    if screen == cpu.esi {
        return pane_left(cpu, mem);
    }
    cmp(cpu, cpu.edx, cpu.esi);
    if cpu.edx == cpu.esi {
        return pane_left(cpu, mem);
    }
    let animation = read_word(mem, cpu.edx.wrapping_add(2))?;
    cpu.eax = set_word(cpu.eax, animation.wrapping_sub(1));
    let own = mem.u8(local(cpu, 8))?;
    cmp8(cpu, own.into(), 0);
    mem.write(cpu.edi.wrapping_add(0x68), (cpu.eax as u16).to_le_bytes())?;
    if own != 0 {
        let count = mem.u32(cpu.edx.wrapping_add(4))?;
        cmp(cpu, count, cpu.esi);
        mem.set_u32(local(cpu, -4), cpu.esi)?;
        if count as i32 <= cpu.esi as i32 {
            return own_tail(cpu, mem);
        }
        return own_block(cpu, mem);
    }
    pane(cpu, mem)?;
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.ecx = cpu.eax.wrapping_add(cpu.ebx);
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    cmp(cpu, cpu.eax, cpu.esi);
    if cpu.eax as i32 > cpu.esi as i32 {
        cpu.edx = mem.u32(cpu.edx.wrapping_add(4))?;
        cmp(cpu, cpu.edx, cpu.eax);
        mem.set_u32(local(cpu, 8), cpu.eax)?;
        if cpu.edx as i32 <= cpu.eax as i32 {
            mem.set_u32(local(cpu, 8), cpu.edx)?;
        }
        let count = mem.u32(local(cpu, 8))?;
        cmp(cpu, count, cpu.esi);
        mem.set_u32(local(cpu, -4), cpu.esi)?;
        if count as i32 <= cpu.esi as i32 {
            return flavor(cpu, mem);
        }
        return shared_block(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x10))?;
    cmp(cpu, cpu.eax, cpu.esi);
    if cpu.eax == cpu.esi {
        return flavor(cpu, mem);
    }
    cpu.esi = cpu.edi;
    mem.call(cpu, 0x22_eb18, 0x22_f818)
}

/// One of the screen's own shape blocks, from `[ebp-4]`.
fn own_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    pane(cpu, mem)?;
    cpu.ecx = mem.u32(local(cpu, -4))?;
    cpu.eax = record(cpu, mem, 0xc)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
    if logic(cpu, cpu.eax) == 0 {
        return own_tail(cpu, mem);
    }
    cpu.esi = cpu.edi;
    mem.call(cpu, 0x22_eb18, 0x22_f753)
}

fn own_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let count = mem.u32(cpu.edx.wrapping_add(0xc))?;
    cmp(cpu, count, 0);
    if count as i32 <= 0 {
        return flavor(cpu, mem);
    }
    pane(cpu, mem)?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.eax = record(cpu, mem, 0)?;
    cpu.esi = cpu.edi;
    mem.call(cpu, 0x22_eb18, 0x22_f799)
}

fn shared_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    pane(cpu, mem)?;
    cpu.ecx = mem.u32(local(cpu, -4))?;
    cpu.eax = record(cpu, mem, 0xc)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
    cpu.esi = cpu.edi;
    mem.call(cpu, 0x22_eb18, 0x22_f7e6)
}

/// `0x22f81a`: the pane's data source.
fn pane_data(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    pane(cpu, mem)?;
    cpu.eax = inc(cpu, cpu.eax);
    cpu.esi = record(cpu, mem, 0)?;
    mem.call(cpu, 0x24_bc12, 0x22_f82d)
}

fn flavor(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, 0x22_fc08, 0x22_f86c)
}

fn pane_left(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    pane_done(cpu, mem)
}

fn pane_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX the screen: its current pane's definition, or null.
fn pane_definition(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22_f899 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.esi = cpu.eax.wrapping_add(0x5f0);
        cpu.edi = logic(cpu, 0);
        let current = read_word(mem, cpu.esi)?;
        sub_flags(cpu, current.into(), 0xffff, 16);
        if current != 0xffff {
            return mem.call(cpu, 0x22_f871, 0x22_f8ae);
        }
    } else if logic(cpu, cpu.eax) != 0 {
        cpu.ecx = read_word(mem, cpu.esi)? as i16 as u32;
        let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
        cmp(cpu, cpu.ecx, count);
        if (cpu.ecx as i32) < count as i32 {
            cpu.ecx = imul(cpu, cpu.ecx, 0x4c);
            let panes = mem.u32(cpu.eax.wrapping_add(0x24))?;
            cpu.ecx = add(cpu, cpu.ecx, panes);
            cpu.edi = cpu.ecx;
        }
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn primary_pane_definition(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22_f8c7 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        return mem.call(cpu, 0x22_f871, 0x22_f8cf);
    }
    cmp(cpu, cpu.eax, cpu.esi);
    if cpu.eax != cpu.esi {
        let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
        cmp(cpu, count, cpu.esi);
        if count as i32 > cpu.esi as i32 {
            cpu.esi = mem.u32(cpu.eax.wrapping_add(0x24))?;
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn add_model_block(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_fa5b => {
            push(cpu, mem, 0x74)?;
            mem.call(cpu, 0x1a_47fd, 0x22_fa62)
        }
        0x22_fa62 if logic(cpu, cpu.eax) != 0 => mem.call(cpu, 0x2b_0b5e, 0x22_fa6b),
        _ => {
            if pc == 0x22_fa62 {
                cpu.eax = logic(cpu, 0);
            }
            if logic(cpu, cpu.eax) != 0 {
                mem.set_u8(cpu.eax.wrapping_add(0x6c), 1)?;
                return Ok(TransferAbi::jump(0x22_eb18));
            }
            mem.ret(cpu, 0)
        }
    }
}

/// `[esp+4]` the screen, `[esp+8]` the cell, `[esp+0xc]` its block.
fn add_player_block(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_fa7d => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, 0x78)?;
            mem.call(cpu, 0x1a_47fd, 0x22_fa89)
        }
        0x22_fa89 => {
            if logic(cpu, cpu.eax) != 0 {
                let block = mem.u32(local(cpu, 0x10))?;
                push(cpu, mem, block)?;
                cpu.esi = cpu.eax;
                let cell = mem.u32(local(cpu, 0xc))?;
                push(cpu, mem, cell)?;
                return mem.call(cpu, 0x2a_fd97, 0x22_fa9a);
            }
            cpu.ebx = logic(cpu, 0);
            player_added(cpu, mem)
        }
        0x22_fa9a => {
            cpu.ebx = cpu.eax;
            player_added(cpu, mem)
        }
        0x22_fab3 => {
            cpu.eax = logic(cpu, 0);
            cpu.edi = local(cpu, 0x10);
            stosd(cpu, mem)?;
            cpu.eax = local(cpu, 0x10);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.ebx;
            mem.call(cpu, 0x2a_fdbc, 0x22_fac4)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            player_return(cpu, mem)
        }
    }
}

fn player_added(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.ebx) == 0 {
        return player_return(cpu, mem);
    }
    cpu.esi = mem.u32(local(cpu, 8))?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = cpu.ebx;
    mem.set_u8(cpu.ebx.wrapping_add(0x6c), 1)?;
    mem.call(cpu, 0x22_eb18, 0x22_fab3)
}

fn player_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// Starts a new child's animation when the screen is animating: `push
/// [screen+0x34]; mov ecx, child; call 0x22e957`.
fn animate_child(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    screen: u32,
    child: u32,
    resume: u32,
) -> Outcome {
    let clock = mem.u32(screen.wrapping_add(0x34))?;
    push(cpu, mem, clock)?;
    cpu.ecx = child;
    mem.call(cpu, 0x22_e957, resume)
}

/// `cmp byte [ebp-1], 0`: whether the screen is animating.
fn animating(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let flag = mem.u8(local(cpu, -1))?;
    cmp8(cpu, flag.into(), 0);
    Ok(flag != 0)
}

/// `[esp+4]` the screen, `[esp+8]` a shape group of the shared globals.
fn add_shape_group(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_facd => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x22_f0ff, 0x22_fadb)
        }
        0x22_fadb => {
            cpu.edi = logic(cpu, 0);
            let group = read_word(mem, local(cpu, 0xc))?;
            sub_flags(cpu, group.into(), 0, 16);
            mem.set_u8(local(cpu, -1), cpu.eax as u8)?;
            if (group as i16) < 0 {
                return group_done(cpu, mem);
            }
            let group = read_word(mem, local(cpu, 0xc))?;
            sub_flags(cpu, group.into(), 0x20, 16);
            if group as i16 >= 0x20 {
                return group_done(cpu, mem);
            }
            mem.call(cpu, 0x14_8350, 0x22_fafa)
        }
        0x22_fafa => {
            cmp(cpu, cpu.eax, cpu.edi);
            if cpu.eax == cpu.edi {
                return group_done(cpu, mem);
            }
            cpu.ecx = read_word(mem, local(cpu, 0xc))? as i16 as u32;
            let count = mem.u32(cpu.eax.wrapping_add(0x128))?;
            cmp(cpu, cpu.ecx, count);
            if cpu.ecx as i32 >= count as i32 {
                return group_done(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x12c))?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ecx = cpu.ecx.wrapping_mul(3);
            cpu.ebx = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(8));
            let models = mem.u32(cpu.ebx.wrapping_add(8))?;
            cmp(cpu, models, cpu.edi);
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(local(cpu, -8), cpu.edi)?;
            if models as i32 <= cpu.edi as i32 {
                return group_texts(cpu, mem);
            }
            mem.set_u32(local(cpu, 0xc), cpu.edi)?;
            group_model(cpu, mem)
        }
        0x22_fb39 => {
            if logic(cpu, cpu.eax) != 0 && animating(cpu, mem)? {
                cpu.ecx = cpu.esi;
                let clock = mem.u32(cpu.ecx.wrapping_add(0x34))?;
                push(cpu, mem, clock)?;
                cpu.ecx = cpu.eax;
                return mem.call(cpu, 0x22_e957, 0x22_fb4f);
            }
            next_model(cpu, mem)
        }
        0x22_fb4f => next_model(cpu, mem),
        0x22_fb77 => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                return next_text(cpu, mem);
            }
            if animating(cpu, mem)? {
                cpu.eax = mem.u32(local(cpu, 8))?;
                return animate_child(cpu, mem, cpu.eax, cpu.esi, 0x22_fb90);
            }
            number_text(cpu, mem)
        }
        _ => number_text(cpu, mem),
    }
}

fn group_model(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0xc))?;
    let offset = mem.u32(local(cpu, 0xc))?;
    cpu.edi = add(cpu, cpu.edi, offset);
    cpu.esi = mem.u32(local(cpu, 8))?;
    mem.call(cpu, 0x22_fa5b, 0x22_fb39)
}

fn next_model(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let done = local(cpu, -8);
    let count = inc(cpu, mem.u32(done)?);
    mem.set_u32(done, count)?;
    cpu.eax = mem.u32(done)?;
    add_to(cpu, mem, local(cpu, 0xc), 0x4c)?;
    let models = mem.u32(cpu.ebx.wrapping_add(8))?;
    cmp(cpu, cpu.eax, models);
    if (cpu.eax as i32) < models as i32 {
        return group_model(cpu, mem);
    }
    cpu.edi = logic(cpu, 0);
    group_texts(cpu, mem)
}

fn group_texts(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let count = mem.u32(cpu.ebx.wrapping_add(0x10))?;
    cmp(cpu, count, cpu.edi);
    if count as i32 <= cpu.edi as i32 {
        return group_left(cpu, mem);
    }
    mem.set_u32(local(cpu, 0xc), cpu.edi)?;
    group_text(cpu, mem)
}

fn group_text(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x14))?;
    let offset = mem.u32(local(cpu, 0xc))?;
    cpu.eax = add(cpu, cpu.eax, offset);
    cpu.esi = mem.u32(local(cpu, 8))?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, 0x22_fa30, 0x22_fb77)
}

/// Text blocks are numbered downward from zero.
fn number_text(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    sub_flags(cpu, 0, cpu.eax, 32);
    cpu.eax = cpu.eax.wrapping_neg();
    mem.write(cpu.esi.wrapping_add(0xa), (cpu.eax as u16).to_le_bytes())?;
    next_text(cpu, mem)
}

fn next_text(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    add_to(cpu, mem, local(cpu, 0xc), 0x38)?;
    cpu.edi = inc(cpu, cpu.edi);
    let count = mem.u32(cpu.ebx.wrapping_add(0x10))?;
    cmp(cpu, cpu.edi, count);
    if (cpu.edi as i32) < count as i32 {
        group_text(cpu, mem)
    } else {
        group_left(cpu, mem)
    }
}

fn group_left(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    group_done(cpu, mem)
}

fn group_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EDI the screen: unlinks and frees the current pane's widgets.
fn remove_flavor_items(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_fba9 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x14))?;
            if logic(cpu, cpu.esi) == 0 {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, cpu.ebx)?;
            flavor_item(cpu, mem)
        }
        0x22_fbe4 => {
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 8, 0x22_fbeb)
        }
        0x22_fbeb => {
            let owned = mem.u8(cpu.esi.wrapping_add(0x6c))?;
            cmp8(cpu, owned.into(), 0);
            if owned == 0 {
                return next_flavor_item(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi)?;
            push(cpu, mem, 0)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0, 0x22_fbf9)
        }
        0x22_fbf9 => {
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x1a_4826, 0x22_fbff)
        }
        _ => next_flavor_item(cpu, mem),
    }
}

/// Keeps types 2 to 5 and the screen's two text blocks.
fn flavor_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
    cmp(cpu, cpu.eax, 1);
    cpu.ebx = mem.u32(cpu.esi.wrapping_add(0x18))?;
    if cpu.eax as i32 <= 1 {
        return next_flavor_item(cpu, mem);
    }
    cmp(cpu, cpu.eax, 5);
    if cpu.eax as i32 <= 5 {
        return next_flavor_item(cpu, mem);
    }
    cmp(cpu, cpu.eax, 6);
    if cpu.eax == 6 {
        for offset in [0x80, 0x338] {
            cpu.eax = cpu.edi.wrapping_add(offset);
            cmp(cpu, cpu.esi, cpu.eax);
            if cpu.esi == cpu.eax {
                return next_flavor_item(cpu, mem);
            }
        }
    }
    cpu.eax = cpu.esi;
    cpu.edx = cpu.edi;
    mem.call(cpu, 0x22_eb43, 0x22_fbe4)
}

fn next_flavor_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    logic(cpu, cpu.ebx);
    cpu.esi = cpu.ebx;
    if cpu.ebx != 0 {
        return flavor_item(cpu, mem);
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `[esp+4]` the screen: builds the current pane's blocks, one list of the
/// pane definition at a time.
fn add_flavor_items(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_fc08 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x14);
            cpu.eax = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x22_f899, 0x22_fc18)
        }
        0x22_fc18 => {
            cpu.edi = cpu.eax;
            cpu.ebx = logic(cpu, 0);
            cmp(cpu, cpu.edi, cpu.ebx);
            mem.set_u32(local(cpu, -0x14), cpu.edi)?;
            if cpu.edi == cpu.ebx {
                return flavors_done(cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x22_f0ff, 0x22_fc30)
        }
        0x22_fc30 => {
            let count = mem.u32(cpu.edi.wrapping_add(0x24))?;
            cmp(cpu, count, cpu.ebx);
            mem.set_u8(local(cpu, -1), cpu.eax as u8)?;
            if count as i32 <= cpu.ebx as i32 {
                return buttons(cpu, mem);
            }
            mem.set_u32(local(cpu, -0xc), cpu.ebx)?;
            text_item(cpu, mem)
        }
        0x22_fc4a => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                return next_text_item(cpu, mem);
            }
            if animating(cpu, mem)? {
                cpu.eax = mem.u32(local(cpu, 8))?;
                return animate_child(cpu, mem, cpu.eax, cpu.esi, 0x22_fc63);
            }
            number_text_item(cpu, mem)
        }
        0x22_fc63 => number_text_item(cpu, mem),
        0x22_fc8c => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                return next_button(cpu, mem);
            }
            if animating(cpu, mem)? {
                cpu.eax = mem.u32(local(cpu, 8))?;
                return animate_child(cpu, mem, cpu.eax, cpu.esi, 0x22_fca5);
            }
            number_button(cpu, mem)
        }
        0x22_fca5 => number_button(cpu, mem),
        0x22_fce5 => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                return next_player(cpu, mem);
            }
            if animating(cpu, mem)? {
                cpu.eax = mem.u32(local(cpu, 8))?;
                return animate_child(cpu, mem, cpu.eax, cpu.esi, 0x22_fcfe);
            }
            number_player(cpu, mem)
        }
        0x22_fcfe => number_player(cpu, mem),
        0x22_fd3b => {
            if logic(cpu, cpu.eax) != 0 && animating(cpu, mem)? {
                cpu.ecx = cpu.ebx;
                let clock = mem.u32(cpu.ecx.wrapping_add(0x34))?;
                push(cpu, mem, clock)?;
                cpu.ecx = cpu.eax;
                return mem.call(cpu, 0x22_e957, 0x22_fd51);
            }
            next_block(cpu, mem)
        }
        0x22_fd51 => next_block(cpu, mem),
        0x22_fd78 => {
            cpu.edi = cpu.eax;
            if logic(cpu, cpu.edi) == 0 {
                return next_model_item(cpu, mem);
            }
            if animating(cpu, mem)? {
                return animate_child(cpu, mem, cpu.esi, cpu.edi, 0x22_fd8e);
            }
            number_model_item(cpu, mem)
        }
        _ => number_model_item(cpu, mem),
    }
}

/// `inc [ebp-8]; mov eax, [ebp-8]; add [ebp+at], stride; cmp eax, [edi+n]`.
fn counted(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    (at, stride, total): (i32, u32, u32),
) -> Result<bool, GuestFault> {
    let done = local(cpu, -8);
    let count = inc(cpu, mem.u32(done)?);
    mem.set_u32(done, count)?;
    cpu.eax = mem.u32(done)?;
    add_to(cpu, mem, local(cpu, at), stride)?;
    let total = mem.u32(cpu.edi.wrapping_add(total))?;
    cmp(cpu, cpu.eax, total);
    Ok((cpu.eax as i32) < total as i32)
}

/// `xor eax, eax; cmp [edi+n], eax; mov [ebp-8], eax`: whether list `n` of
/// the pane has entries.
fn listed_at(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<bool, GuestFault> {
    cpu.eax = logic(cpu, 0);
    let count = mem.u32(cpu.edi.wrapping_add(at))?;
    cmp(cpu, count, cpu.eax);
    mem.set_u32(local(cpu, -8), cpu.eax)?;
    Ok(count as i32 > 0)
}

fn text_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x28))?;
    let offset = mem.u32(local(cpu, -0xc))?;
    cpu.eax = add(cpu, cpu.eax, offset);
    cpu.esi = mem.u32(local(cpu, 8))?;
    push(cpu, mem, cpu.eax)?;
    mem.call(cpu, 0x22_fa30, 0x22_fc4a)
}

fn number_text_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.write(cpu.esi.wrapping_add(0xa), (cpu.ebx as u16).to_le_bytes())?;
    next_text_item(cpu, mem)
}

fn next_text_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    add_to(cpu, mem, local(cpu, -0xc), 0x38)?;
    cpu.ebx = inc(cpu, cpu.ebx);
    let count = mem.u32(cpu.edi.wrapping_add(0x24))?;
    cmp(cpu, cpu.ebx, count);
    if (cpu.ebx as i32) < count as i32 {
        text_item(cpu, mem)
    } else {
        buttons(cpu, mem)
    }
}

fn buttons(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if !listed_at(cpu, mem, 0x3c)? {
        return players(cpu, mem);
    }
    mem.set_u32(local(cpu, -0xc), cpu.eax)?;
    button(cpu, mem)
}

fn button(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = mem.u32(cpu.edi.wrapping_add(0x40))?;
    let offset = mem.u32(local(cpu, -0xc))?;
    cpu.ebx = add(cpu, cpu.ebx, offset);
    cpu.esi = mem.u32(local(cpu, 8))?;
    mem.call(cpu, 0x2b_af38, 0x22_fc8c)
}

fn number_button(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_word(cpu.eax, read_word(mem, local(cpu, -8))?);
    mem.write(cpu.esi.wrapping_add(0xa), (cpu.eax as u16).to_le_bytes())?;
    next_button(cpu, mem)
}

fn next_button(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if counted(cpu, mem, (-0xc, 0x24, 0x3c))? {
        button(cpu, mem)
    } else {
        players(cpu, mem)
    }
}

fn players(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if !listed_at(cpu, mem, 0x44)? {
        return blocks(cpu, mem);
    }
    mem.set_u32(local(cpu, -0x10), cpu.eax)?;
    player_group(cpu, mem)
}

fn player_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = mem.u32(cpu.edi.wrapping_add(0x48))?;
    let offset = mem.u32(local(cpu, -0x10))?;
    cpu.ebx = add(cpu, cpu.ebx, offset);
    clear(cpu, mem, local(cpu, -0xc))?;
    let cells = mem.u8(cpu.ebx.wrapping_add(0x11))?;
    cmp8(cpu, cells.into(), 0);
    if cells as i8 <= 0 {
        return next_player_group(cpu, mem);
    }
    player(cpu, mem)
}

fn player(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    for at in [-0xc, 8] {
        let value = mem.u32(local(cpu, at))?;
        push(cpu, mem, value)?;
    }
    mem.call(cpu, 0x22_fa7d, 0x22_fce5)
}

fn number_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_word(cpu.eax, read_word(mem, local(cpu, -8))?);
    mem.write(cpu.esi.wrapping_add(0xa), (cpu.eax as u16).to_le_bytes())?;
    next_player(cpu, mem)
}

fn next_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u8(cpu.ebx.wrapping_add(0x11))? as i8 as u32;
    let done = local(cpu, -0xc);
    let count = inc(cpu, mem.u32(done)?);
    mem.set_u32(done, count)?;
    let count = mem.u32(done)?;
    cmp(cpu, count, cpu.eax);
    if (count as i32) < cpu.eax as i32 {
        player(cpu, mem)
    } else {
        next_player_group(cpu, mem)
    }
}

fn next_player_group(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if counted(cpu, mem, (-0x10, 0x18, 0x44))? {
        player_group(cpu, mem)
    } else {
        blocks(cpu, mem)
    }
}

fn blocks(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = logic(cpu, 0);
    let count = mem.u32(cpu.edi.wrapping_add(0x1c))?;
    cmp(cpu, count, cpu.esi);
    if count as i32 <= 0 {
        return models(cpu, mem);
    }
    clear(cpu, mem, local(cpu, -0x10))?;
    block(cpu, mem)
}

fn block(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x20))?;
    let offset = mem.u32(local(cpu, -0x10))?;
    cpu.eax = add(cpu, cpu.eax, offset);
    cpu.ebx = mem.u32(local(cpu, 8))?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, 0x22_f9bf, 0x22_fd3b)
}

fn next_block(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    add_to(cpu, mem, local(cpu, -0x10), 0x2c)?;
    cpu.esi = inc(cpu, cpu.esi);
    let count = mem.u32(cpu.edi.wrapping_add(0x1c))?;
    cmp(cpu, cpu.esi, count);
    if (cpu.esi as i32) < count as i32 {
        block(cpu, mem)
    } else {
        models(cpu, mem)
    }
}

fn models(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = logic(cpu, 0);
    let count = mem.u32(cpu.edi.wrapping_add(0x2c))?;
    cmp(cpu, count, cpu.ebx);
    if count as i32 <= 0 {
        return flavors_left(cpu, mem);
    }
    mem.set_u32(local(cpu, -0x10), cpu.ebx)?;
    model(cpu, mem)
}

fn model(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(cpu.edi.wrapping_add(0x30))?;
    let offset = mem.u32(local(cpu, -0x10))?;
    cpu.edi = add(cpu, cpu.edi, offset);
    cpu.esi = mem.u32(local(cpu, 8))?;
    mem.call(cpu, 0x22_fa5b, 0x22_fd78)
}

fn number_model_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.write(cpu.edi.wrapping_add(0xa), (cpu.ebx as u16).to_le_bytes())?;
    next_model_item(cpu, mem)
}

fn next_model_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, -0x14))?;
    add_to(cpu, mem, local(cpu, -0x10), 0x4c)?;
    cpu.ebx = inc(cpu, cpu.ebx);
    let count = mem.u32(cpu.eax.wrapping_add(0x2c))?;
    cmp(cpu, cpu.ebx, count);
    if (cpu.ebx as i32) < count as i32 {
        cpu.edi = mem.u32(local(cpu, -0x14))?;
        return model(cpu, mem);
    }
    flavors_left(cpu, mem)
}

fn flavors_left(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    flavors_done(cpu, mem)
}

fn flavors_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `movsd` four times: the 16-byte colour or bounds at ESI to EDI.
fn four_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    for _ in 0..4 {
        movsd(cpu, mem)?;
    }
    Ok(())
}

/// `[esp+4]` the screen: fills its button key legend.
fn setup_button_key_text(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22_ff53 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x224);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            mem.call(cpu, 0x14_8350, 0x22_ff64)
        }
        0x22_ff64 => {
            cpu.esi = mem.u32(local(cpu, 8))?;
            cpu.edi = cpu.eax;
            cpu.eax = cpu.esi;
            mem.set_u32(local(cpu, -0xc), cpu.edi)?;
            mem.call(cpu, 0x22_f871, 0x22_ff73)
        }
        0x22_ff73 => {
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x23_00cf, 0x22_ff7d)
        }
        0x22_ff7d => {
            let one = mem.u32(0x45_dbc0)?;
            load_ss(cpu, 0, one);
            mem.write(local(cpu, -0x224), [0, 0])?;
            logic(cpu, 0);
            push(cpu, mem, 0xff)?;
            store_ss(cpu, mem, 0, local(cpu, -0x24))?;
            let shade = mem.u32(0x45_dd1c)?;
            load_ss(cpu, 0, shade);
            mem.set_u32(local(cpu, -0x10), cpu.eax)?;
            cpu.eax = local(cpu, -0x224);
            push(cpu, mem, 0x45_0aac)?;
            push(cpu, mem, cpu.eax)?;
            for at in [-0x20, -0x1c, -0x18] {
                store_ss(cpu, mem, 0, local(cpu, at))?;
            }
            mem.call(cpu, 0x32_07ed, 0x22_ffc2)
        }
        0x22_ffc2 => {
            mem.write(local(cpu, -0x26), [0, 0])?;
            logic(cpu, 0);
            cpu.ebx = cpu.esi.wrapping_add(0x338);
            cpu.esp = add(cpu, cpu.esp, 0xc);
            cpu.eax = cpu.ebx;
            for (at, value) in [(-6, 0xff9c), (-2, 0x64), (-8, 0xff9c), (-4, 0xff88_u16)] {
                mem.write(local(cpu, at), value.to_le_bytes())?;
            }
            mem.call(cpu, 0x22_eb18, 0x22_ffef)
        }
        0x22_ffef => legend_style(cpu, mem),
        0x23_0079 => method(cpu, mem, cpu.ebx, 0x3c, 0x23_0080),
        0x23_0080 => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = cpu.eax;
            virtual_call(cpu, mem, cpu.edx, 8, 0x23_0087)
        }
        0x23_0087 => {
            cpu.esi = local(cpu, -0x224);
            mem.call(cpu, 0x8_cc20, 0x23_0092)
        }
        0x23_0092 => legend_place(cpu, mem),
        0x23_00a7 => method(cpu, mem, cpu.ebx, 0x3c, 0x23_00ae),
        0x23_00ae => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = local(cpu, -0x224);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            virtual_call(cpu, mem, cpu.edx, 4, 0x23_00bc)
        }
        _ => {
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.write(cpu.eax.wrapping_add(0x3a2), 0x7fff_u16.to_le_bytes())?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// The globals' legend colour, or the screen's, and the screen kind's
/// bounds.
fn legend_style(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.edi) == 0 {
        return legend_place(cpu, mem);
    }
    cpu.eax = mem.u32(local(cpu, -0x14))?;
    logic(cpu, cpu.eax);
    cpu.esi = cpu.edi.wrapping_add(0x168);
    cpu.edi = local(cpu, -0x24);
    four_movsd(cpu, mem)?;
    if cpu.eax == 0 {
        return legend_place(cpu, mem);
    }
    cpu.ecx = read_word(mem, cpu.eax.wrapping_add(6))? as i16 as u32;
    cpu.esi = cpu.eax.wrapping_add(8);
    cpu.eax = mem.u32(cpu.eax)?;
    let flags = cpu.eax as u8;
    zero8(cpu, u32::from(flags & 1));
    cpu.edi = local(cpu, -0x24);
    four_movsd(cpu, mem)?;
    let bounds = if flags & 1 != 0 {
        0x1b0
    } else if !zero8(cpu, u32::from(flags & 8)) {
        0x1a0
    } else if !zero8(cpu, u32::from(flags & 0x10)) {
        0x190
    } else {
        0x180
    };
    cpu.eax = mem.u32(local(cpu, -0xc))?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(bounds))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(bounds + 4))?;
    cpu.esi = cpu.ecx;
    cpu.edi = cpu.ebx;
    mem.set_u32(local(cpu, -8), cpu.edx)?;
    mem.set_u32(local(cpu, -4), cpu.eax)?;
    mem.call(cpu, 0x25_3bc9, 0x23_0079)
}

fn legend_place(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 1)?;
    let level = mem.u32(local(cpu, -0x10))?;
    push(cpu, mem, level)?;
    cpu.eax = local(cpu, -8);
    push(cpu, mem, cpu.ebx)?;
    cpu.edx = local(cpu, -0x24);
    cpu.ecx = set_word(cpu.ecx, 2);
    mem.call(cpu, 0x25_38a6, 0x23_00a7)
}

/// EAX the screen: its primary pane's animation level.
fn screen_animation_level(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_00cf {
        return mem.call(cpu, 0x22_f871, 0x23_00d4);
    }
    cpu.ecx = logic(cpu, 0);
    cmp(cpu, cpu.eax, cpu.ecx);
    if cpu.eax != 0 {
        let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
        cmp(cpu, count, cpu.ecx);
        if count as i32 > 0 {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
            cpu.ecx = set_word(cpu.ecx, read_word(mem, cpu.eax.wrapping_add(2))?);
        }
    }
    cpu.eax = set_word(cpu.eax, cpu.ecx as u16);
    mem.ret(cpu, 0)
}

/// ECX a string id, EAX the screen, ESI the output text.
fn string_by_id(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_0134 => {
            mem.write(cpu.esi, [0, 0])?;
            logic(cpu, 0);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                return mem.call(cpu, 0x22_f871, 0x23_0145);
            }
        }
        0x23_0145 if logic(cpu, cpu.eax) != 0 => {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1c))?;
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, 0x1a_0180, 0x23_0152);
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ESI the screen, EDI the new id: AL whether it was taken.
fn set_screen_id(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_0154 {
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = set_low(cpu.ebx, 0);
        logic(cpu, 0);
        let fixed = mem.u8(cpu.esi.wrapping_add(0x5f2))?;
        cmp8(cpu, fixed.into(), cpu.ebx);
        if fixed == cpu.ebx as u8 {
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, 0x14_80ed, 0x23_0165);
        }
    } else if !zero8(cpu, cpu.eax) {
        mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.edi)?;
        let old = cpu.ebx as u8;
        let new = old.wrapping_add(1);
        cpu.ebx = set_low(cpu.ebx, new);
        inc8_flags(cpu, old);
    }
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `[esp+4]` a block, `[esp+8]` a string: its id in the screen's lists.
fn local_string_id(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_0172 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = logic(cpu, 0);
            return mem.call(cpu, 0x22_f871, 0x23_017a);
        }
        0x23_017a => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.esi = stack(cpu, mem, 0xc)?;
                cpu.ecx = stack(cpu, mem, 8)?;
                cpu.edx = cpu.eax;
                return mem.call(cpu, 0x23_0195, 0x23_018d);
            }
        }
        _ => cpu.esi = cpu.eax,
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EDX a screen definition, ECX a block, ESI a string: its id, or zero.
fn string_id_in_definition(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, 0);
    if (logic(cpu, cpu.ecx) as i32) >= 0 {
        let count = mem.u32(cpu.edx.wrapping_add(0x30))?;
        cmp(cpu, cpu.ecx, count);
        if (cpu.ecx as i32) < count as i32 {
            cpu.edx = mem.u32(cpu.edx.wrapping_add(0x34))?;
            cpu.ecx = cpu.ecx.wrapping_mul(3);
            cpu.ecx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
            if logic(cpu, cpu.ecx) != 0 && (logic(cpu, cpu.esi) as i32) >= 0 {
                let count = mem.u32(cpu.ecx.wrapping_add(4))?;
                cmp(cpu, cpu.esi, count);
                if (cpu.esi as i32) < count as i32 {
                    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
                    cpu.ecx = cpu.ecx.wrapping_add(cpu.esi.wrapping_mul(4));
                    if logic(cpu, cpu.ecx) != 0 {
                        cpu.eax = mem.u32(cpu.ecx)?;
                    }
                }
            }
        }
    }
    mem.ret(cpu, 0)
}

/// ECX the screen, `[esp+4]` three dwords to fill: its id, focused widget
/// and that widget's list row.
fn serialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_01c3 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = cpu.ecx;
            mem.call(cpu, 0x22_eeb5, 0x23_01cc)
        }
        0x23_01cc => {
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
            cpu.edx = u32::MAX;
            logic(cpu, cpu.edx);
            if logic(cpu, cpu.eax) != 0 {
                cpu.esi = mem.u32(cpu.eax.wrapping_add(0x18))?;
            } else {
                cpu.esi = logic(cpu, 0);
            }
            find_row(cpu, mem)
        }
        _ => {
            cpu.edx = cpu.eax;
            following(cpu, mem)
        }
    }
}

fn following(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    logic(cpu, cpu.esi);
    cpu.eax = cpu.esi;
    if cpu.esi != 0 {
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
    } else {
        cpu.esi = logic(cpu, 0);
    }
    find_row(cpu, mem)
}

/// Walks the screen's children for the first list, until its row is known.
fn find_row(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    while logic(cpu, cpu.eax) != 0 {
        cmp(cpu, cpu.edx, u32::MAX);
        if cpu.edx != u32::MAX {
            break;
        }
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            return mem.call(cpu, 0x24_c447, 0x23_01ed);
        }
        logic(cpu, cpu.esi);
        cpu.eax = cpu.esi;
        if cpu.esi != 0 {
            cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
        } else {
            cpu.esi = logic(cpu, 0);
        }
    }
    cpu.eax = stack(cpu, mem, 0xc)?;
    clear(cpu, mem, cpu.eax)?;
    if logic(cpu, cpu.edi) != 0 {
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
    } else {
        cpu.ecx = u32::MAX;
        logic(cpu, cpu.ecx);
    }
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.ecx)?;
    mem.set_u32(cpu.eax.wrapping_add(8), cpu.edx)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX the screen, `[esp+4]` what [`serialize`] filled.
fn deserialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_021e => {
            cpu.eax = stack(cpu, mem, 4)?;
            cpu.edx = cpu.ecx;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx != u32::MAX {
                push(cpu, mem, cpu.edi)?;
                cpu.edi = mem.u32(cpu.edx.wrapping_add(0x14))?;
                while logic(cpu, cpu.edi) != 0 {
                    let kind = mem.u32(cpu.edi.wrapping_add(4))?;
                    cmp(cpu, kind, 1);
                    if kind == 1 {
                        break;
                    }
                    cpu.edi = mem.u32(cpu.edi.wrapping_add(0x18))?;
                }
                push(cpu, mem, cpu.ecx)?;
                return mem.call(cpu, 0x24_c515, 0x23_0245);
            }
            cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(cpu.edx)?;
                push(cpu, mem, cpu.eax)?;
                cpu.ecx = cpu.edx;
                return mem.call(cpu, 0x22_ee64, 0x23_025b);
            }
        }
        0x23_0245 => cpu.edi = pop(cpu, mem)?,
        0x23_025b => {
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.edx;
            return virtual_call(cpu, mem, cpu.esi, 0x1c, 0x23_0261);
        }
        _ => cpu.esi = pop(cpu, mem)?,
    }
    mem.ret(cpu, 4)
}

/// EAX the screen: AL whether any channel below its own is showing one.
fn has_overlays(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_0265 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x54, 0x23_0271)
        }
        0x23_0271 => {
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            virtual_call(cpu, mem, cpu.eax, 0x50, 0x23_027c)
        }
        _ => {
            let showing = pc == 0x23_0289 && !zero8(cpu, cpu.eax);
            if pc == 0x23_027c {
                cpu.esi = cpu.eax;
            }
            if showing {
                cpu.ebx = set_low(cpu.ebx, 1);
            } else {
                cpu.esi = dec(cpu, cpu.esi);
                if cpu.esi as i32 >= 0 {
                    cpu.eax = cpu.edi;
                    cpu.ecx = cpu.esi;
                    return mem.call(cpu, 0x14_90ec, 0x23_0289);
                }
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// The channels `0x23029a` asks about after `0x1490ec` returns at `pc`, by
/// the screen's own channel: each call's resume and the channel asked.
const OVERLAYS: [[(u32, u32); 5]; 4] = [
    [
        (0x23_0330, 1),
        (0x23_033e, 3),
        (0x23_034c, 2),
        (0x23_035a, 4),
        (0x23_0368, 5),
    ],
    [
        (0x23_02f2, 3),
        (0x23_0300, 2),
        (0x23_030e, 4),
        (0x23_031c, 5),
        (0, 0),
    ],
    [(0x23_030e, 4), (0x23_031c, 5), (0, 0), (0, 0), (0, 0)],
    [
        (0x23_0300, 2),
        (0x23_030e, 4),
        (0x23_031c, 5),
        (0, 0),
        (0, 0),
    ],
];

/// ESI the screen: AL whether a higher channel covers the other interface.
fn overlays_other_interface(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_029a => {
            cpu.eax = mem.u32(cpu.esi)?;
            for value in [cpu.ebx, cpu.ebp, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x54, 0x23_02a4)
        }
        0x23_02a4 => {
            cpu.edi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x50, 0x23_02ad)
        }
        0x23_02ad => {
            cpu.ebp = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            virtual_call(cpu, mem, cpu.eax, 0x6c, 0x23_02b8)
        }
        0x23_02b8 => {
            if !zero8(cpu, cpu.eax) {
                return overlaid(cpu, mem);
            }
            cpu.eax = cpu.ebp;
            sub_flags(cpu, cpu.eax, 0, 32);
            if cpu.eax == 0 {
                cpu.ebx = logic(cpu, 0);
                cpu.ebx = inc(cpu, cpu.ebx);
                cpu.eax = cpu.edi;
                cpu.ecx = cpu.ebx;
                return mem.call(cpu, 0x14_90ec, 0x23_0330);
            }
            let mut kind = 0;
            while kind < 3 {
                cpu.eax = dec(cpu, cpu.eax);
                kind += 1;
                if cpu.eax == 0 {
                    let (resume, channel) = OVERLAYS[kind][0];
                    return ask_channel(cpu, mem, channel, resume);
                }
            }
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax == 0 {
                return ask_channel(cpu, mem, 5, 0x23_02e1);
            }
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            overlaid(cpu, mem)
        }
        0x23_02e1 => {
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            overlaid(cpu, mem)
        }
        _ => next_overlay(pc, cpu, mem),
    }
}

/// `push n; mov eax, edi; pop ecx; call 0x1490ec`.
fn ask_channel(cpu: &mut CpuAbi, mem: &mut Guest, channel: u32, resume: u32) -> Outcome {
    push(cpu, mem, channel)?;
    cpu.eax = cpu.edi;
    cpu.ecx = pop(cpu, mem)?;
    mem.call(cpu, 0x14_90ec, resume)
}

fn next_overlay(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    // Kinds 1 to 3 share their later calls, so the first row holding `pc`
    // gives the same next channel as any other.
    let zeroth = cpu.ebp == 0;
    let rows = if zeroth {
        &OVERLAYS[..1]
    } else {
        &OVERLAYS[1..]
    };
    let next = rows.iter().find_map(|row| {
        let at = row.iter().position(|&(resume, _)| resume == pc)?;
        Some(row.get(at + 1).copied().filter(|&(resume, _)| resume != 0))
    });
    let covered = !zero8(cpu, cpu.eax);
    if covered {
        if !zeroth {
            cpu.ebx = set_low(cpu.ebx, 1);
        }
        return overlaid(cpu, mem);
    }
    match next.flatten() {
        Some((resume, channel)) => ask_channel(cpu, mem, channel, resume),
        None => {
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            overlaid(cpu, mem)
        }
    }
}

fn overlaid(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// Bitmap widgets: the tag block reference at +0x70, the sprite frame at
// +0x88 and an overriding image at +0x8c.

fn bitmap_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x2b_01eb => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.ebx = logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, 8)?;
            cpu.esi = cpu.eax;
            cpu.eax = pop(cpu, mem)?;
            mem.call(cpu, 0x22_e27b, 0x2b_0201)
        }
        0x2b_0201 => bitmap_fields(cpu, mem),
        0x2b_025d => bitmap_tag(cpu, mem),
        _ => bitmap_bounds(cpu, mem),
    }
}

fn bitmap_fields(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let widget = cpu.esi;
    let at = |offset: u32| widget.wrapping_add(offset);
    cpu.eax = mem.u32(local(cpu, 8))?;
    cpu.xmm[0] = [0; 16];
    mem.set_u32(at(0x70), cpu.eax)?;
    mem.set_u32(at(0), 0x45_ad60)?;
    cpu.eax = mem.u32(CLOCK)?;
    mem.set_u32(at(0x74), cpu.eax)?;
    cpu.ecx = at(0x7c);
    cpu.eax = logic(cpu, 0);
    mem.set_u32(at(0x78), cpu.ebx)?;
    cpu.edi = cpu.ecx;
    stosd(cpu, mem)?;
    stosd(cpu, mem)?;
    cpu.eax = mem.u32(at(0x70))?;
    store_ss(cpu, mem, 0, cpu.ecx)?;
    store_ss(cpu, mem, 0, at(0x84))?;
    mem.write(at(0x88), (cpu.ebx as u16).to_le_bytes())?;
    mem.set_u32(at(0x8c), cpu.ebx)?;
    store_ss(cpu, mem, 0, at(0x80))?;
    let animation = read_word(mem, cpu.eax.wrapping_add(4))?;
    cpu.ecx = set_word(cpu.ecx, animation);
    let previous = animation.wrapping_sub(1);
    cpu.ecx = set_word(cpu.ecx, previous);
    dec16_flags(cpu, animation);
    mem.write(at(0x68), previous.to_le_bytes())?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1c))?;
    mem.set_u32(local(cpu, -4), cpu.ebx)?;
    mem.call(cpu, 0x23_625d, 0x2b_025d)
}

fn bitmap_tag(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x70))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x1c))?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.edx = mem.u32(TAGS)?;
        cpu.eax = logic(cpu, cpu.eax & 0xffff);
        cpu.eax = shl(cpu, cpu.eax, 4);
        cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
        logic(cpu, cpu.eax);
        mem.set_u32(local(cpu, -4), cpu.eax)?;
        if cpu.eax != 0 {
            cpu.ebx = read_word(mem, cpu.esi.wrapping_add(0x88))? as i16 as u32;
            cpu.ebx = imul(cpu, cpu.ebx, 0x74);
            let images = mem.u32(cpu.eax.wrapping_add(0x48))?;
            cpu.ebx = add(cpu, cpu.ebx, images);
        }
    }
    cpu.eax = logic(cpu, 0);
    cpu.edi = local(cpu, -0xc);
    stosd(cpu, mem)?;
    stosd(cpu, mem)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, 0x2b_0a68, 0x2b_029c)
}

fn bitmap_bounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let block = cpu.ecx;
    let at = |offset: u32| block.wrapping_add(offset);
    if !zero8(cpu, cpu.eax) {
        let top = read_word(mem, at(0xc))?;
        cpu.eax = set_word(cpu.eax, top);
        put_word(cpu, mem, -6, top)?;
        put_word(cpu, mem, -0xa, top)?;
        cpu.eax = set_word(cpu.eax, read_word(mem, at(0xe))?);
        put_word(cpu, mem, -0xc, cpu.eax as u16)?;
        cpu.eax = set_word(cpu.eax, read_word(mem, at(0x2a))?);
        put_word(cpu, mem, -8, cpu.eax as u16)?;
    } else if logic(cpu, cpu.ebx) != 0 {
        let x = read_word(mem, at(0xc))?;
        cpu.edx = set_word(cpu.edx, x);
        let y = read_word(mem, at(0xe))?;
        cpu.eax = set_word(cpu.eax, y);
        let width = read_word(mem, cpu.ebx.wrapping_add(4))?;
        let right = width.wrapping_add(x);
        cpu.edi = set_word(cpu.edi, right);
        put_word(cpu, mem, -0xc, y)?;
        let height = read_word(mem, cpu.ebx.wrapping_add(6))?;
        cpu.eax = set_word(cpu.eax, y.wrapping_sub(height));
        sub_flags(cpu, y.into(), height.into(), 16);
        put_word(cpu, mem, -0xa, x)?;
        put_word(cpu, mem, -6, right)?;
        put_word(cpu, mem, -8, cpu.eax as u16)?;
    }
    cpu.eax = mem.u32(local(cpu, -0xc))?;
    let frame_at = cpu.esi.wrapping_add(0x88);
    mem.write(frame_at, [0, 0])?;
    logic(cpu, 0);
    mem.set_u32(cpu.esi.wrapping_add(0x20), cpu.eax)?;
    cpu.eax = mem.u32(local(cpu, -8))?;
    mem.set_u32(cpu.esi.wrapping_add(0x24), cpu.eax)?;
    cpu.eax = mem.u32(local(cpu, -4))?;
    if logic(cpu, cpu.eax) != 0 {
        let wanted = read_word(mem, cpu.ecx.wrapping_add(0xa))?;
        cpu.ecx = set_word(cpu.ecx, wanted);
        zero16(cpu, wanted);
        if wanted as i16 >= 0 {
            cpu.edx = wanted as i16 as u32;
            let count = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cmp(cpu, cpu.edx, count);
            if (cpu.edx as i32) < count as i32 {
                mem.write(frame_at, wanted.to_le_bytes())?;
            }
        }
    }
    cpu.eax = mem.u32(local(cpu, 8))?;
    cpu.eax = set_word(cpu.eax, read_word(mem, cpu.eax.wrapping_add(0x20))?);
    mem.write(cpu.esi.wrapping_add(0x6a), (cpu.eax as u16).to_le_bytes())?;
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn bitmap_render(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x2b_0540 => {
            let block = mem.u32(cpu.ecx.wrapping_add(0x70))?;
            cmp(cpu, block, 0);
            if block != 0 {
                cpu.eax = cpu.ecx;
                return mem.call(cpu, 0x2b_0a68, 0x2b_054d);
            }
        }
        0x2b_054d => {
            let bar = !zero8(cpu, cpu.eax);
            let argument = stack(cpu, mem, 4)?;
            push(cpu, mem, argument)?;
            push(cpu, mem, cpu.ecx)?;
            return if bar {
                mem.call(cpu, 0x2b_07e2, 0x2b_055b)
            } else {
                mem.call(cpu, 0x2b_0565, 0x2b_0562)
            };
        }
        _ => {}
    }
    mem.ret(cpu, 4)
}

/// ECX the widget, DX the frame.
fn set_sprite_frame(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x70))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1c))?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        let wanted = cpu.edx as u16;
        zero16(cpu, wanted);
        if wanted as i16 >= 0 {
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(TAGS)?;
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.esi).wrapping_add(8))?;
            cpu.esi = wanted as i16 as u32;
            let count = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cmp(cpu, cpu.esi, count);
            let fits = (cpu.esi as i32) < count as i32;
            cpu.esi = pop(cpu, mem)?;
            if fits {
                mem.write(cpu.ecx.wrapping_add(0x88), wanted.to_le_bytes())?;
            }
        }
    }
    mem.ret(cpu, 0)
}

/// `mov eax, [eax+0x70]; test eax, eax`: the widget's tag block.
fn bitmap_block(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x70))?;
    Ok(logic(cpu, cpu.eax) != 0)
}

fn ignores_list_skin_size(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if bitmap_block(cpu, mem)? {
        let flags = mem.u8(cpu.eax)?;
        cpu.eax = set_low(cpu.eax, flags & 1);
        logic8(cpu, cpu.eax);
    } else {
        cpu.eax = set_low(cpu.eax, 0);
        logic(cpu, 0);
    }
    mem.ret(cpu, 0)
}

fn frame_follows_list_position(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if bitmap_block(cpu, mem)? {
        cpu.eax = mem.u32(cpu.eax)? >> 1;
        cpu.eax = set_low(cpu.eax, cpu.eax as u8 & 1);
        logic8(cpu, cpu.eax);
    } else {
        cpu.eax = set_low(cpu.eax, 0);
        logic(cpu, 0);
    }
    mem.ret(cpu, 0)
}

fn is_progress_bar(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut bar = false;
    if bitmap_block(cpu, mem)? {
        let flags = mem.u8(cpu.eax)?;
        bar = !zero8(cpu, u32::from(flags & 4));
    }
    cpu.eax = logic(cpu, 0);
    if bar {
        cpu.eax = inc(cpu, cpu.eax);
    }
    mem.ret(cpu, 0)
}

/// ESI the widget, `[esp+4]` the image overriding its tag's.
fn set_bitmap(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x2b_0a7b {
        frame(cpu, mem)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.edi)?;
        cpu.eax = logic(cpu, 0);
        cpu.edi = local(cpu, -8);
        stosd(cpu, mem)?;
        stosd(cpu, mem)?;
        cpu.eax = mem.u32(local(cpu, 8))?;
        mem.set_u32(cpu.esi.wrapping_add(0x8c), cpu.eax)?;
        cpu.eax = cpu.esi;
        return mem.call(cpu, 0x2b_0b19, 0x2b_0a98);
    }
    if logic(cpu, cpu.eax) != 0 {
        cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x70))?;
        let x = read_word(mem, cpu.ecx.wrapping_add(0xc))?;
        cpu.edx = set_word(cpu.edx, x);
        let y = read_word(mem, cpu.ecx.wrapping_add(0xe))?;
        cpu.ecx = set_word(cpu.ecx, y);
        let width = read_word(mem, cpu.eax.wrapping_add(4))?;
        let right = width.wrapping_add(x);
        cpu.edi = set_word(cpu.edi, right);
        add16_flags(cpu, width, x);
        put_word(cpu, mem, -8, y)?;
        let height = read_word(mem, cpu.eax.wrapping_add(6))?;
        cpu.ecx = set_word(cpu.ecx, y.wrapping_sub(height));
        sub_flags(cpu, y.into(), height.into(), 16);
        put_word(cpu, mem, -6, x)?;
        put_word(cpu, mem, -2, right)?;
        put_word(cpu, mem, -4, cpu.ecx as u16)?;
    }
    for (from, to) in [(-8, 0x20), (-4, 0x24)] {
        cpu.eax = mem.u32(local(cpu, from))?;
        mem.set_u32(cpu.esi.wrapping_add(to), cpu.eax)?;
    }
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX the widget, `[esp+4]` an index into its screen's bitmaps, `[esp+8]`
/// the frame.
fn set_local_bitmap(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x2b_0ad3 => {
            cpu.edx = stack(cpu, mem, 4)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            return mem.call(cpu, 0x22_eeee, 0x2b_0adf);
        }
        0x2b_0adf if logic(cpu, cpu.eax) != 0 => return mem.call(cpu, 0x22_f871, 0x2b_0ae8),
        0x2b_0ae8 => {
            if logic(cpu, cpu.eax) != 0 && (logic(cpu, cpu.esi) as i32) >= 0 {
                let count = mem.u32(cpu.eax.wrapping_add(0x38))?;
                cmp(cpu, cpu.esi, count);
                if (cpu.esi as i32) < count as i32 {
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x3c))?;
                    cpu.eax = cpu.eax.wrapping_add(cpu.esi.wrapping_mul(8));
                    if logic(cpu, cpu.eax) != 0 {
                        cpu.ecx = stack(cpu, mem, 0xc)?;
                        cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                        return mem.call(cpu, 0x13_7550, 0x2b_0b0b);
                    }
                }
            }
        }
        0x2b_0b0b => {
            cpu.esi = stack(cpu, mem, 8)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, 0x2b_0a7b, 0x2b_0b15);
        }
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EAX the widget: the image it draws.
fn current_bitmap(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x8c))?;
    if logic(cpu, cpu.ecx) != 0 {
        cpu.eax = cpu.ecx;
        return mem.ret(cpu, 0);
    }
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x70))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x1c))?;
    let shown = read_word(mem, cpu.eax.wrapping_add(0x88))?;
    cpu.eax = set_word(cpu.eax, shown);
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    zero16(cpu, shown);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    if shown as i16 >= 0 {
        cpu.eax = shown as i16 as u32;
        let count = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cmp(cpu, cpu.eax, count);
        if (cpu.eax as i32) < count as i32 {
            cpu.eax = imul(cpu, cpu.eax, 0x74);
            let images = mem.u32(cpu.ecx.wrapping_add(0x48))?;
            cpu.eax = add(cpu, cpu.eax, images);
            return mem.ret(cpu, 0);
        }
    }
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x48))?;
    mem.ret(cpu, 0)
}

// Utilities.

/// EAX a string id, ESI the output text: the shared globals' string.
fn global_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_620d => {
            mem.write(cpu.esi, [0, 0])?;
            logic(cpu, 0);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                return mem.call(cpu, 0x14_8350, 0x23_621e);
            }
        }
        0x23_621e if logic(cpu, cpu.eax) != 0 => {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x11c))?;
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, 0x1a_0180, 0x23_6233);
            }
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `[esp+4]` a sequence of the shared globals' bitmap.
fn global_bitmap(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_6235 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = logic(cpu, 0);
            return mem.call(cpu, 0x14_8350, 0x23_623d);
        }
        0x23_623d if logic(cpu, cpu.eax) != 0 => {
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x114))?;
            cmp(cpu, cpu.ecx, u32::MAX);
            if cpu.ecx != u32::MAX {
                cpu.eax = stack(cpu, mem, 8)?;
                return mem.call(cpu, 0x13_7610, 0x23_6255);
            }
        }
        0x23_6255 => cpu.esi = cpu.eax,
        _ => {}
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX a bitmap tag: caches every one of its images.
fn precache_bitmaps(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x23_625d {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            return mem.ret(cpu, 0);
        }
        cpu.ecx = mem.u32(TAGS)?;
        cpu.eax = logic(cpu, cpu.eax & 0xffff);
        cpu.eax = shl(cpu, cpu.eax, 4);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x44))?;
        if (logic(cpu, cpu.eax) as i32) > 0 {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, 0);
            cpu.ebx = cpu.eax;
            return precache_one(cpu, mem);
        }
    } else {
        cpu.edi = add(cpu, cpu.edi, 0x74);
        cpu.ebx = dec(cpu, cpu.ebx);
        if cpu.ebx != 0 {
            return precache_one(cpu, mem);
        }
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn precache_one(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x48))?;
    cpu.xmm[2] = [0; 16];
    cpu.eax = add(cpu, cpu.eax, cpu.edi);
    mem.call(cpu, 0x1_2360, 0x23_628f)
}

/// EAX a viewport rectangle: the title-safe inset toward the screen's
/// middle, x to `[esi]` and y to `[edx]`.
fn title_safe_offsets(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = set_word(cpu.ecx, read_word(mem, cpu.eax.wrapping_add(4))?);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = set_word(cpu.ebx, read_word(mem, cpu.eax.wrapping_add(2))?);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = set_word(cpu.edi, read_word(mem, cpu.eax)?);
    let bottom = read_word(mem, cpu.eax.wrapping_add(6))?;
    let (top, left) = (cpu.ebx as u16, cpu.edi as u16);
    let height = bottom.wrapping_sub(top);
    cpu.eax = set_word(cpu.eax, height);
    let width = (cpu.ecx as u16).wrapping_sub(left);
    cpu.ecx = set_word(cpu.ecx, width);
    let set = |mem: &mut Guest, at: u32, value: u16| mem.write(at, value.to_le_bytes());
    // EDX takes this, when the x inset leaves it to.
    let y;
    sub_flags(cpu, height.into(), 0x140, 16);
    if height == 0x140 {
        zero16(cpu, left);
        if left == 0 {
            zero16(cpu, top);
            set(mem, cpu.esi, if top == 0 { 0x14 } else { 0xffec })?;
            y = Some(0xfff0);
        } else {
            zero16(cpu, top);
            set(mem, cpu.esi, if top == 0 { 0x14 } else { 0xffec })?;
            y = Some(0x10);
        }
    } else {
        set(mem, cpu.esi, 0)?;
        logic(cpu, 0);
        sub_flags(cpu, width.into(), 0xf0, 16);
        if width == 0xf0 {
            zero16(cpu, left);
            y = Some(if left == 0 { 0xfff0 } else { 0x10 });
        } else {
            y = None;
        }
    }
    match y {
        Some(y) => set(mem, cpu.edx, y)?,
        None => {
            set(mem, cpu.edx, 0)?;
            logic(cpu, 0);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// ECX the player model: its name's string id, or none.
fn player_model_string(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = u32::MAX;
    logic(cpu, cpu.eax);
    sub_flags(cpu, cpu.ecx, 0, 32);
    if cpu.ecx == 0 {
        cpu.eax = 0x0700_02ff;
    } else {
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            cpu.eax = 0x0800_0300;
        }
    }
    mem.ret(cpu, 0)
}

fn error_display_allowed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x23_65f7 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = set_low(cpu.ebx, 1);
            return mem.call(cpu, 0x13_cb40, 0x23_65ff);
        }
        0x23_65ff => {
            if !zero8(cpu, cpu.eax) {
                cpu.ebx = set_low(cpu.ebx, 0);
                logic(cpu, 0);
            }
            return mem.call(cpu, 0x13_8800, 0x23_660a);
        }
        _ => {}
    }
    if !zero8(cpu, cpu.eax) {
        cpu.eax = mem.u32(0x4e_6948)?;
        let mode = mem.u32(cpu.eax.wrapping_add(8))?;
        cmp(cpu, mode, 3);
        if mode == 3 {
            cpu.ebx = set_low(cpu.ebx, 1);
        }
    }
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// Instruction helpers. Each leaves the flags its x86 form leaves.

/// The interface clock, in milliseconds.
const CLOCK: u32 = 0x54_d5b8;
/// The tag instance table.
const TAGS: u32 = 0x4e_3b44;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn set_flags(cpu: &mut CpuAbi, mask: u32, value: u32, defined: u32) {
    cpu.eflags = (cpu.eflags & !mask) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !mask) | defined;
}

fn result_flags(result: u32, sign: u32) -> u32 {
    u32::from(result == 0) * ZF
        + u32::from(result & sign != 0) * SF
        + u32::from((result as u8).count_ones() % 2 == 0) * PF
}

/// `inc`/`dec` of any width: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, sign: u32, overflow: bool) {
    let flags = result_flags(result, sign) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x8000_0000);
    result
}

fn inc8_flags(cpu: &mut CpuAbi, a: u8) {
    let result = a.wrapping_add(1);
    step_flags(cpu, a.into(), result.into(), 0x80, a == 0x7f);
}

fn dec16_flags(cpu: &mut CpuAbi, a: u16) {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a.into(), result.into(), 0x8000, a == 0x8000);
}

/// `add r16, r16`.
fn add16_flags(cpu: &mut CpuAbi, a: u16, b: u16) {
    let (result, carry) = a.overflowing_add(b);
    let overflow = (a ^ result) & (b ^ result) & 0x8000 != 0;
    let flags = result_flags(result.into(), 0x8000)
        | u32::from((a ^ b ^ result) & 0x10)
        | u32::from(carry) * CF
        | u32::from(overflow) * OF;
    set_flags(cpu, STATUS, flags, STATUS);
}

/// `imul r, imm`: CF and OF say whether the signed product was cut; the
/// other status flags are undefined, and zero.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    set_flags(cpu, STATUS, u32::from(cut) * (CF | OF), CF | OF);
    product as u32
}

/// `shl r, count` by 2 to 31: OF and AF are undefined, and zero.
fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
    result
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// A byte logic result, sign from bit 7.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `cmp al, bl` and the like.
fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
}

/// `test r8, r8` of the low byte: whether it is zero, sign from bit 7.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic8(cpu, value);
    value as u8 == 0
}

/// `test r16, r16`.
fn zero16(cpu: &mut CpuAbi, value: u16) {
    logic_flags(cpu, value as i16 as u32);
}

fn set_low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

fn set_word(value: u32, word: u16) -> u32 {
    (value & !0xffff) | u32::from(word)
}

fn read_word(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

/// `mov [ebp+offset], r16`.
fn put_word(cpu: &CpuAbi, mem: &mut Guest, offset: i32, value: u16) -> Result<(), GuestFault> {
    mem.write(local(cpu, offset), value.to_le_bytes())
}

/// `and dword [at], 0`.
fn clear(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    mem.u32(at)?;
    mem.set_u32(at, logic(cpu, 0))
}

/// `add dword [at], value`.
fn add_to(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    let a = mem.u32(at)?;
    mem.set_u32(at, a.wrapping_add(value))?;
    add_flags(cpu, a, value);
    Ok(())
}

/// `push ebp; mov ebp, esp`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `sub esp, size`.
fn reserve(cpu: &mut CpuAbi, size: u32) {
    sub_flags(cpu, cpu.esp, size, 32);
    cpu.esp = cpu.esp.wrapping_sub(size);
}

fn leave(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

/// The stack slot `offset` bytes from EBP.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

/// The argument or other dword `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// `call [table + slot]`.
fn virtual_call(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Outcome {
    let target = mem.u32(table.wrapping_add(slot))?;
    mem.call(cpu, target, resume)
}

/// `mov eax, [object]; mov ecx, object; call [eax + slot]`.
fn method(cpu: &mut CpuAbi, mem: &mut Guest, object: u32, slot: u32, resume: u32) -> Outcome {
    cpu.eax = mem.u32(object)?;
    cpu.ecx = object;
    virtual_call(cpu, mem, cpu.eax, slot, resume)
}

/// The step the direction flag gives a dword string instruction.
fn direction(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(cpu.edi, cpu.eax)?;
    cpu.edi = cpu.edi.wrapping_add(direction(cpu));
    Ok(())
}

fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(direction(cpu));
    cpu.edi = cpu.edi.wrapping_add(direction(cpu));
    Ok(())
}

fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        stosd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        movsd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

fn low_ss(cpu: &CpuAbi, register: usize) -> u32 {
    let [a, b, c, d, ..] = cpu.xmm[register];
    u32::from_le_bytes([a, b, c, d])
}

/// `movss` from memory: the upper lanes are cleared.
fn load_ss(cpu: &mut CpuAbi, register: usize, value: u32) {
    cpu.xmm[register] = u128::from(value).to_le_bytes();
}

/// `movss` to memory.
fn store_ss(cpu: &CpuAbi, mem: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    mem.set_u32(at, low_ss(cpu, register))
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI window method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI window method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected UI window method at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
