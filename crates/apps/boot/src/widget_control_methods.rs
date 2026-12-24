//! The widget tree's recursive lifecycle, screen and button setup, and the
//! list widget's items, focus and data cursor. Retained calls stay guest
//! calls, so every callee and virtual method runs as the lift left it.
//! See docs/recompiler/emit/lift-pruning.md.
//!
//! A body runs from its entry (step 0) or from the continuation after one of
//! its calls, numbered in address order. Retail addresses name the labels.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:widget_control_methods";
pub(crate) const NAME: &str = "UI widget control method";

type Outcome = Result<TransferAbi, GuestFault>;
type Run = fn(At, &mut CpuAbi, &mut Guest) -> Outcome;

/// Detect a cyclic parent or sibling chain without reading ahead of retail.
/// Only walks that cannot yield to the dispatcher need a checkpoint.
#[derive(Default)]
struct Links {
    checkpoint: u32,
    count: u64,
}

impl Links {
    fn visit(&mut self, field: u32) -> Result<(), GuestFault> {
        if self.count != 0 && self.checkpoint == field {
            return Err(GuestFault {
                addr: field,
                len: 4,
                access: runtime::guest::Access::Read,
                reason: runtime::guest::FaultReason::InvalidOperation,
            });
        }
        self.count += 1;
        if self.count.is_power_of_two() {
            self.checkpoint = field;
        }
        Ok(())
    }
}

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

/// Where a body runs from.
#[derive(Clone, Copy)]
struct At {
    site: &'static Site,
    step: usize,
}

impl At {
    /// Calls `target`, continuing at `step`.
    fn call(self, cpu: &mut CpuAbi, mem: &mut Guest, target: u32, step: usize) -> Outcome {
        mem.call(cpu, target, self.site.resumes[step - 1])
    }

    /// `call dword ptr [eax + slot]`.
    fn virtual_eax(self, cpu: &mut CpuAbi, mem: &mut Guest, slot: u32, step: usize) -> Outcome {
        let target = mem.u32(cpu.eax.wrapping_add(slot))?;
        self.call(cpu, mem, target, step)
    }

    /// `call dword ptr [edx + slot]`.
    fn virtual_edx(self, cpu: &mut CpuAbi, mem: &mut Guest, slot: u32, step: usize) -> Outcome {
        let target = mem.u32(cpu.edx.wrapping_add(slot))?;
        self.call(cpu, mem, target, step)
    }
}

// In address order.
static SITES: [Site; 60] = [
    site(
        0x22_e315,
        32,
        0x3f6a_1a89_f692_e12e,
        initialize_widget,
        &[0x22_e31d, 0x22_e32c],
    ),
    site(
        0x22_e335,
        22,
        0x8d76_520a_06f7_469d,
        dispose_widget,
        &[0x22_e342],
    ),
    site(
        0x22_e34b,
        52,
        0x1a26_7da1_875e_9719,
        delete_all_children,
        &[0x22_e362, 0x22_e370, 0x22_e376],
    ),
    site(
        0x22_e391,
        35,
        0x5c9b_1e1f_ef7c_312d,
        update_widget,
        &[0x22_e39f, 0x22_e3ab],
    ),
    site(
        0x22_e957,
        83,
        0x102b_1238_1a32_f8ea,
        animate_from_tag,
        &[0x22_e975, 0x22_e985, 0x22_e98e, 0x22_e99d],
    ),
    site(
        0x22_e9c6,
        57,
        0x1212_cbf6_97ba_d74f,
        unprojected_bounds,
        &[],
    ),
    site(
        0x22_eb18,
        43,
        0xfcc1_f393_801e_3411,
        add_child,
        &[0x22_eb24],
    ),
    site(0x22_ec73, 17, 0x43c2_90ae_e3e7_311d, parent_event, &[]),
    site(
        0x22_ee92,
        35,
        0xdc50_ac5f_aa13_448c,
        set_controllers,
        &[0x22_eea9],
    ),
    site(0x22_eeee, 33, 0x919e_3888_f438_8b3a, parent_screen, &[]),
    site(
        0x22_f5ca,
        168,
        0x10cf_02bd_13a5_9fc6,
        construct_screen,
        &[0x22_f5d9, 0x22_f606, 0x22_f612],
    ),
    site(
        0x22_f672,
        57,
        0x3150_bf09_0349_f24e,
        post_initialize_screen,
        &[0x22_f682, 0x22_f6a2],
    ),
    site(
        0x22_f871,
        40,
        0x01e6_6670_efbb_0353,
        screen_definition,
        &[0x22_f87d],
    ),
    site(
        0x22_f8df,
        224,
        0xd6f2_b700_7c76_6003,
        setup_screen,
        &[
            0x22_f8f3, 0x22_f8fe, 0x22_f904, 0x22_f958, 0x22_f978, 0x22_f9a8, 0x22_f9ba,
        ],
    ),
    site(
        0x22_f9bf,
        113,
        0x8a94_7ed1_b17b_b595,
        add_text_block,
        &[
            0x22_f9d4, 0x22_f9e6, 0x22_f9f2, 0x22_fa04, 0x22_fa1b, 0x22_fa29,
        ],
    ),
    site(
        0x22_fda6,
        429,
        0xd513_086c_2728_fc59,
        setup_header,
        &[
            0x22_fdb7, 0x22_fdc6, 0x22_fdda, 0x22_fe49, 0x22_fef1, 0x22_fef8, 0x22_feff, 0x22_ff0a,
            0x22_ff20, 0x22_ff27, 0x22_ff32, 0x22_ff40,
        ],
    ),
    site(
        0x23_0427,
        42,
        0x3639_46e8_e8fc_30ad,
        update_flavor_items,
        &[0x23_043f, 0x23_044c],
    ),
    site(
        0x23_0451,
        45,
        0xa559_d1b4_081c_d38b,
        construct_menu_screen,
        &[0x23_0468],
    ),
    site(
        0x24_bae6,
        26,
        0xeaef_a7ff_a3a3_e99a,
        focused_child,
        &[0x24_baf1],
    ),
    site(
        0x24_bb00,
        68,
        0xd30b_2c73_ebdd_4a75,
        construct_list,
        &[0x24_bb0f],
    ),
    site(
        0x24_bb60,
        60,
        0x36e8_8718_0047_d760,
        pre_initialize_list,
        &[0x24_bb6a, 0x24_bb73, 0x24_bb8b, 0x24_bb90],
    ),
    site(
        0x24_bb9c,
        52,
        0xa083_97da_dc6c_f102,
        initialize_list,
        &[0x24_bba5, 0x24_bbac, 0x24_bbb1, 0x24_bbc4, 0x24_bbcd],
    ),
    site(
        0x24_bbd0,
        35,
        0x4396_c243_9f45_59a7,
        dispose_list,
        &[0x24_bbe6],
    ),
    site(
        0x24_bbf3,
        31,
        0xd764_6260_4695_909b,
        list_definition,
        &[0x24_bc02],
    ),
    site(
        0x24_bd3b,
        38,
        0x0d3d_2d21_660b_89ec,
        list_item_animation,
        &[0x24_bd40, 0x24_bd52],
    ),
    site(
        0x24_bd61,
        65,
        0x2ef0_02e6_72be_746f,
        update_list,
        &[0x24_bd6b, 0x24_bd86],
    ),
    site(
        0x24_c024,
        121,
        0x7d9d_bd2e_fe86_e268,
        list_event,
        &[0x24_c04e, 0x24_c059, 0x24_c07c, 0x24_c085, 0x24_c098],
    ),
    site(
        0x24_c09d,
        22,
        0xce90_638f_9374_1b74,
        received_focus,
        &[0x24_c0a8, 0x24_c0b1],
    ),
    site(
        0x24_c0b3,
        17,
        0x6343_8b9f_f867_7a90,
        list_skin,
        &[0x24_c0b8],
    ),
    site(
        0x24_c0c4,
        62,
        0xc521_ad68_f915_6b68,
        reset_item_indices,
        &[0x24_c0d6, 0x24_c0f2],
    ),
    site(
        0x24_c102,
        100,
        0x5758_ce95_8fc3_206b,
        remove_item,
        &[
            0x24_c11f, 0x24_c124, 0x24_c129, 0x24_c139, 0x24_c141, 0x24_c153, 0x24_c161,
        ],
    ),
    site(
        0x24_c166,
        17,
        0x5f92_cb10_3d9f_0c30,
        remove_all_items,
        &[0x24_c16f],
    ),
    site(0x24_c177, 16, 0xf733_9468_0118_3105, item_count, &[]),
    site(0x24_c187, 29, 0x7c68_cca9_3c24_cf00, valid_item_count, &[]),
    site(0x24_c1a4, 33, 0xe8aa_32da_9c79_a433, nth_item, &[]),
    site(
        0x24_c1c5,
        563,
        0x50d1_8741_b405_8021,
        advance_list,
        &[
            0x24_c1d3, 0x24_c1e5, 0x24_c21f, 0x24_c233, 0x24_c241, 0x24_c254, 0x24_c261, 0x24_c26e,
            0x24_c287, 0x24_c28e, 0x24_c2b7, 0x24_c2cf, 0x24_c2d8, 0x24_c2e7, 0x24_c2f9, 0x24_c306,
            0x24_c313, 0x24_c31b, 0x24_c33c, 0x24_c3a5, 0x24_c3c3, 0x24_c3d4, 0x24_c3da, 0x24_c3e1,
            0x24_c3f3,
        ],
    ),
    site(
        0x24_c3f8,
        19,
        0x52a6_bff5_47fd_f671,
        is_focused_item,
        &[0x24_c3ff],
    ),
    site(
        0x24_c40b,
        60,
        0x6021_9607_d490_d13f,
        precedes_focused,
        &[0x24_c419, 0x24_c428],
    ),
    site(
        0x24_c447,
        26,
        0xfc16_2318_df7a_fb75,
        focused_item_index,
        &[0x24_c44d],
    ),
    site(
        0x24_c461,
        180,
        0x4de3_3d11_5aa4_b274,
        set_focused_index,
        &[
            0x24_c46f, 0x24_c4bf, 0x24_c4de, 0x24_c4ef, 0x24_c4fc, 0x24_c50f,
        ],
    ),
    site(
        0x24_c515,
        124,
        0x7362_c529_93d9_2866,
        restore_by_datum,
        &[
            0x24_c525, 0x24_c530, 0x24_c54e, 0x24_c55c, 0x24_c575, 0x24_c581, 0x24_c58b,
        ],
    ),
    site(
        0x24_c591,
        63,
        0xb64f_ad6b_cef7_9584,
        restore_by_index,
        &[0x24_c5a0, 0x24_c5bb, 0x24_c5cb],
    ),
    site(0x24_c5d0, 34, 0x1b20_aef7_ee6c_cccb, item_for_row, &[]),
    site(0x24_c5f2, 30, 0x5f0b_34b7_29fd_eb7b, item_datum, &[]),
    site(
        0x24_c610,
        46,
        0x8736_7855_3697_06b2,
        signal_highlighted,
        &[0x24_c63a],
    ),
    site(
        0x24_c63e,
        56,
        0x7fb2_69f9_e8e1_baa9,
        has_more_up,
        &[0x24_c666],
    ),
    site(
        0x24_c676,
        65,
        0xc461_238a_d862_a74a,
        has_more_down,
        &[0x24_c6a7],
    ),
    site(
        0x24_c6b7,
        43,
        0x892e_2f8a_43fe_8dcc,
        circular_next,
        &[0x24_c6c9, 0x24_c6d5],
    ),
    site(
        0x24_c6e2,
        60,
        0x914f_6071_3a22_d832,
        circular_previous,
        &[0x24_c6f7, 0x24_c709],
    ),
    site(
        0x24_c71e,
        32,
        0x126c_04cd_3f45_802c,
        linear_next,
        &[0x24_c735],
    ),
    site(
        0x24_c73e,
        30,
        0x639d_4011_750b_58c1,
        linear_previous,
        &[0x24_c759],
    ),
    site(
        0x24_c75c,
        101,
        0xe8b5_d357_b726_e5b9,
        format_text_item,
        &[0x24_c777, 0x24_c78b, 0x24_c7b3],
    ),
    site(
        0x25_3c8b,
        61,
        0x444f_61d8_d65c_8876,
        construct_button,
        &[0x25_3c9a, 0x25_3ca8],
    ),
    site(
        0x25_3cc8,
        55,
        0x22e6_7174_f9c9_5ac2,
        button_definition,
        &[0x25_3cd2, 0x25_3cdb],
    ),
    site(
        0x25_3cff,
        293,
        0xd085_065f_11ab_541c,
        setup_button,
        &[0x25_3d13, 0x25_3d51, 0x25_3dc5, 0x25_3dda, 0x25_3e1d],
    ),
    site(
        0x25_3e24,
        132,
        0x0cf5_1d8f_5e59_aaeb,
        update_button,
        &[0x25_3e36, 0x25_3e3f, 0x25_3e6a, 0x25_3e91, 0x25_3ea3],
    ),
    site(
        0x25_40d3,
        21,
        0x4b68_8cf6_35e1_db16,
        intro_delay,
        &[0x25_40db],
    ),
    site(
        0x25_40e8,
        139,
        0xa03b_f9eb_a5bf_1674,
        button_event,
        &[0x25_4117, 0x25_414a, 0x25_4151, 0x25_4167, 0x25_416f],
    ),
    site(
        0x25_4173,
        63,
        0xd80e_47d4_3138_778e,
        sprite_index,
        &[0x25_417c, 0x25_41a2],
    ),
    site(
        0x25_41b2,
        69,
        0x3744_ff52_e2fe_6a85,
        set_string_from_id,
        &[0x25_41c2, 0x25_41dd, 0x25_41e4, 0x25_41f2],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.into_iter().map(|(target, _)| target)
}

/// Every fixed callee outside this module and the bytes of arguments it pops.
const CALLEES: [(u32, u32); 40] = [
    (0x8_cc20, 0),
    (0x14_80ff, 0),
    (0x14_8350, 0),
    (0x14_837a, 4),
    (0x16_b5d0, 0),
    (0x16_bae0, 0),
    (0x16_bbc0, 0),
    (0x16_bc40, 4),
    (0x16_bcc0, 0),
    (0x1a_47fd, 4),
    (0x1a_4826, 4),
    (0x22_cd0a, 28),
    (0x22_e27b, 4),
    (0x22_e3cd, 4),
    (0x22_e65e, 8),
    (0x22_e89c, 0),
    (0x22_eb43, 0),
    (0x22_ed7a, 0),
    (0x22_ee17, 4),
    (0x22_ef0f, 0),
    (0x22_ef1b, 0),
    (0x22_f4fa, 0),
    (0x22_f561, 4),
    (0x22_f583, 4),
    (0x22_f6ca, 4),
    (0x22_f899, 0),
    (0x22_f8c7, 0),
    (0x22_facd, 8),
    (0x22_fba9, 0),
    (0x22_fc08, 4),
    (0x22_ff53, 4),
    (0x23_00cf, 0),
    (0x23_0134, 0),
    (0x23_625d, 0),
    (0x23_6299, 0),
    (0x24_c7c1, 4),
    (0x24_c7e4, 8),
    (0x25_3765, 12),
    (0x25_38a6, 12),
    (SET_TEXT_ID, 4),
];

const SET_TEXT_ID: u32 = 0x25_3b1a;

/// The engine's millisecond clock.
const CLOCK: u32 = 0x54_d5b8;
/// The loaded tags' instance table.
const TAGS: u32 = 0x4e_3b44;

/// The definition of the tag `handle` names.
fn tag_data(mem: &Guest, cpu: &mut CpuAbi, table: u32) -> Result<u32, GuestFault> {
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax = shl(cpu, cpu.eax, 4);
    mem.u32(cpu.eax.wrapping_add(table).wrapping_add(8))
}

/// Calls `slot` of each widget from ESI along the sibling links.
fn walk(at: At, cpu: &mut CpuAbi, mem: &mut Guest, slot: u32, step: usize) -> Outcome {
    if logic(cpu, cpu.esi) == 0 {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = cpu.esi;
    at.virtual_eax(cpu, mem, slot, step)
}

/// The next sibling of the widget in ESI, then the rest of the walk.
fn walk_on(at: At, cpu: &mut CpuAbi, mem: &mut Guest, slot: u32, step: usize) -> Outcome {
    cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
    walk(at, cpu, mem, slot, step)
}

fn initialize_widget(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.edx = cpu.ecx;
            at.call(cpu, mem, 0x22_ef0f, 1)
        }
        1 => {
            cpu.esi = mem.u32(cpu.edx.wrapping_add(0x14))?;
            mem.set_u32(cpu.edx.wrapping_add(0xc), cpu.eax)?;
            walk(at, cpu, mem, 4, 2)
        }
        _ => walk_on(at, cpu, mem, 4, 2),
    }
}

fn dispose_widget(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x14))?;
        walk(at, cpu, mem, 8, 1)
    } else {
        walk_on(at, cpu, mem, 8, 1)
    }
}

fn update_widget(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, CLOCK)?;
            cpu.esi = cpu.ecx;
            at.call(cpu, mem, 0x22_e3cd, 1)
        }
        1 => {
            cpu.esi = mem.u32(cpu.esi.wrapping_add(0x14))?;
            walk(at, cpu, mem, 0xc, 2)
        }
        _ => walk_on(at, cpu, mem, 0xc, 2),
    }
}

/// Deletes every child, depth first, freeing the ones the pool owns.
fn delete_all_children(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let entry = at.site.entry;
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x14))?;
            clear_dword(cpu, mem, cpu.ecx.wrapping_add(0x14))?;
            if logic(cpu, cpu.esi) == 0 {
                cpu.esi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, cpu.edi)?;
        }
        1 => {
            let owned = mem.u8(cpu.esi.wrapping_add(0x6c))?;
            cmp8(cpu, owned.into(), 0);
            if owned != 0 {
                cpu.eax = mem.u32(cpu.esi)?;
                push(cpu, mem, 0)?;
                cpu.ecx = cpu.esi;
                return at.virtual_eax(cpu, mem, 0, 2);
            }
        }
        2 => {
            push(cpu, mem, cpu.esi)?;
            return at.call(cpu, mem, 0x1a_4826, 3);
        }
        _ => {}
    }
    if at.step != 0 {
        logic(cpu, cpu.edi);
        cpu.esi = cpu.edi;
        if cpu.edi == 0 {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    cpu.edi = mem.u32(cpu.esi.wrapping_add(0x18))?;
    cpu.ecx = cpu.esi;
    at.call(cpu, mem, entry, 1)
}

/// Starts an animation state on the widget and every child.
fn animate_from_tag(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let entry = at.site.entry;
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x34);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, local(cpu, 8))?;
            cpu.esi = cpu.ecx;
            cpu.eax = logic(cpu, 0);
            cpu.eax = read_word(mem, cpu.esi.wrapping_add(0x68))?.into();
            cpu.ebx = local(cpu, -0x34);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x22_e65e, 1)
        }
        1 => {
            let kind = mem.u32(cpu.esi.wrapping_add(4))?;
            cmp(cpu, kind, 2);
            cpu.ecx = cpu.ebx;
            if kind == 2 {
                cpu.eax = mem.u32(cpu.esi)?;
                push(cpu, mem, cpu.ecx)?;
                cpu.ecx = cpu.esi;
                at.virtual_eax(cpu, mem, 0x14, 2)
            } else {
                cpu.eax = cpu.esi;
                at.call(cpu, mem, 0x22_e89c, 3)
            }
        }
        step => {
            if step != 2 {
                cpu.esi = mem.u32(cpu.esi.wrapping_add(if step == 3 { 0x14 } else { 0x18 }))?;
                if logic(cpu, cpu.esi) != 0 {
                    push_memory(cpu, mem, local(cpu, 8))?;
                    cpu.ecx = cpu.esi;
                    return at.call(cpu, mem, entry, 4);
                }
            }
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// Offsets the rectangle at EAX by the widget's position.
fn unprojected_bounds(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    frame(cpu, mem)?;
    reserve(cpu, 0xc);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x20))?;
    push(cpu, mem, cpu.esi)?;
    mem.set_u32(cpu.eax, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x24))?;
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
    cpu.esi = cpu.ecx.wrapping_add(0x58);
    cpu.edi = local(cpu, -0xc);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    for (pc, offset) in [(0x22_e9e2, -8), (0x22_e9e7, -0xc)] {
        let args = [u128::from(mem.u32(local(cpu, offset))?)];
        let Ok(result) = ir::interp::sse_op(&mut cpu.mxcsr, SseOp::Cvttss2si, &args) else {
            cpu.eip = pc;
            return Ok(TransferAbi::fault(0));
        };
        if offset == -8 {
            cpu.ecx = result as u32;
        } else {
            cpu.edx = result as u32;
        }
    }
    for (offset, word) in [(2, cpu.edx), (6, cpu.edx), (0, cpu.ecx), (4, cpu.ecx)] {
        add16(cpu, mem, cpu.eax.wrapping_add(offset), word as u16)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Appends the widget in EAX to the children of the one in ESI.
fn add_child(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        cpu.edx = mem.u32(cpu.eax.wrapping_add(0x10))?;
        if logic(cpu, cpu.edx) != 0 {
            return at.call(cpu, mem, 0x22_eb43, 1);
        }
    }
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x14))?;
    if logic(cpu, cpu.ecx) == 0 {
        mem.set_u32(cpu.esi.wrapping_add(0x14), cpu.eax)?;
    } else {
        let mut links = Links::default();
        loop {
            links.visit(cpu.ecx.wrapping_add(0x18))?;
            let next = mem.u32(cpu.ecx.wrapping_add(0x18))?;
            cmp(cpu, next, 0);
            if next == 0 {
                break;
            }
            cpu.ecx = next;
        }
        mem.set_u32(cpu.ecx.wrapping_add(0x18), cpu.eax)?;
        mem.set_u32(cpu.eax.wrapping_add(0x1c), cpu.ecx)?;
    }
    mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.esi)?;
    mem.ret(cpu, 0)
}

/// Passes an event to the parent's handler.
fn parent_event(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
    cpu.eax = set_low(cpu.eax, 0);
    logic(cpu, 0);
    if logic(cpu, cpu.ecx) == 0 {
        return mem.ret(cpu, 4);
    }
    cpu.eax = mem.u32(cpu.ecx)?;
    let target = mem.u32(cpu.eax.wrapping_add(0x28))?;
    Ok(TransferAbi::jump(target))
}

fn set_controllers(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x14))?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 0xc)?;
        mem.write(cpu.ecx.wrapping_add(8), (cpu.edi as u16).to_le_bytes())?;
    } else {
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
    }
    if logic(cpu, cpu.esi) != 0 {
        push(cpu, mem, cpu.edi)?;
        cpu.ecx = cpu.esi;
        return at.call(cpu, mem, at.site.entry, 1);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The outermost ancestor of the widget in EDX below the tree's root.
fn parent_screen(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x10))?;
    if logic(cpu, cpu.eax) != 0 {
        let mut links = Links::default();
        loop {
            links.visit(cpu.eax.wrapping_add(0x10))?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x10))?;
            if logic(cpu, cpu.ecx) == 0 {
                break;
            }
            cpu.eax = cpu.ecx;
            if logic(cpu, cpu.eax) == 0 {
                break;
            }
        }
    }
    if logic(cpu, cpu.eax) == 0 {
        let kind = mem.u32(cpu.edx.wrapping_add(4))?;
        cmp(cpu, kind, 0);
        if kind == 0 {
            cpu.eax = cpu.edx;
        }
    }
    mem.ret(cpu, 0)
}

/// The base constructor of a screen, on the object in EDI.
fn construct_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let screen = cpu.edi;
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x18))?;
            cpu.eax = logic(cpu, 0);
            cpu.esi = screen;
            at.call(cpu, mem, 0x22_e27b, 1)
        }
        1 => {
            cpu.eax = stack(cpu, mem, 0xc)?;
            or_word(cpu, mem, screen.wrapping_add(0x7c), u32::MAX)?;
            mem.set_u32(screen.wrapping_add(0x70), cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x10)?;
            mem.set_u32(screen.wrapping_add(0x74), cpu.eax)?;
            cpu.eax = stack(cpu, mem, 0x14)?;
            cpu.ebx = logic(cpu, 0);
            push(cpu, mem, cpu.ebx)?;
            cpu.esi = screen.wrapping_add(0x80);
            mem.set_u32(screen, 0x45_8840)?;
            mem.set_u32(screen.wrapping_add(0x78), cpu.eax)?;
            at.call(cpu, mem, 0x22_f583, 2)
        }
        2 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.esi = screen.wrapping_add(0x338);
            at.call(cpu, mem, 0x22_f583, 3)
        }
        _ => {
            let flags = screen.wrapping_add(0x5f0);
            read_word(mem, flags)?;
            mem.write(flags, u16::MAX.to_le_bytes())?;
            logic_flags(cpu, u32::MAX);
            for offset in [0x5f2, 0x5f3, 0x5f4] {
                mem.set_u8(screen.wrapping_add(offset), cpu.ebx as u8)?;
            }
            cpu.eax = screen.wrapping_add(0x5f8);
            for offset in [8, 4, 0xc] {
                mem.set_u32(cpu.eax.wrapping_add(offset), cpu.ebx)?;
            }
            mem.set_u32(cpu.eax, 0x45_bdb0)?;
            mem.set_u32(cpu.eax.wrapping_add(0x10), screen)?;
            mem.set_u32(cpu.eax.wrapping_add(0x14), 0x23_0427)?;
            let serial = screen.wrapping_add(0x7c);
            let old = mem.u32(serial)?;
            mem.set_u32(serial, old.wrapping_add(1))?;
            inc(cpu, old);
            cpu.eax = mem.u32(serial)?;
            mem.set_u32(screen.wrapping_add(4), cpu.ebx)?;
            mem.set_u32(screen.wrapping_add(0xc), cpu.eax)?;
            mem.set_u8(screen.wrapping_add(0x6d), 1)?;
            cpu.eax = mem.u32(0x48_5a92)?;
            mem.set_u32(screen.wrapping_add(0x20), cpu.eax)?;
            cpu.eax = mem.u32(0x48_5a96)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(screen.wrapping_add(0x24), cpu.eax)?;
            cpu.eax = screen;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
    }
}

/// Plays each of the screen definition's post-initialization sounds.
fn post_initialize_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.ecx;
            push(cpu, mem, cpu.edi)?;
            mem.set_u8(cpu.eax.wrapping_add(0x5f2), 1)?;
            return at.call(cpu, mem, 0x22_f871, 1);
        }
        1 => {
            cpu.esi = cpu.eax;
            cpu.edi = logic(cpu, 0);
            cmp(cpu, cpu.esi, 0);
            if cpu.esi == 0 {
                return finish_two(cpu, mem);
            }
            let count = mem.u32(cpu.esi.wrapping_add(0x38))?;
            cmp(cpu, count, 0);
            if count as i32 <= 0 {
                return finish_two(cpu, mem);
            }
        }
        _ => {
            cpu.edi = inc(cpu, cpu.edi);
            let count = mem.u32(cpu.esi.wrapping_add(0x38))?;
            cmp(cpu, cpu.edi, count);
            if cpu.edi as i32 >= count as i32 {
                return finish_two(cpu, mem);
            }
        }
    }
    loop {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x3c))?;
        cpu.eax = cpu.eax.wrapping_add(cpu.edi.wrapping_mul(8));
        cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            return at.call(cpu, mem, 0x23_625d, 2);
        }
        cpu.edi = inc(cpu, cpu.edi);
        let count = mem.u32(cpu.esi.wrapping_add(0x38))?;
        cmp(cpu, cpu.edi, count);
        if cpu.edi as i32 >= count as i32 {
            return finish_two(cpu, mem);
        }
    }
}

/// `pop edi; pop esi; ret`.
fn finish_two(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn screen_definition(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x70))?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = logic(cpu, 0);
        return at.call(cpu, mem, 0x14_80ff, 1);
    }
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax != u32::MAX {
        cpu.ecx = mem.u32(TAGS)?;
        let table = cpu.ecx;
        cpu.edi = tag_data(mem, cpu, table)?;
    }
    cpu.eax = cpu.edi;
    finish_two(cpu, mem)
}

/// Builds a screen's panes and shapes from its definition; EAX is the
/// load request.
fn setup_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ebx = cpu.eax;
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x22_f871, 1)
        }
        1 => {
            cpu.edi = cpu.eax;
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(local(cpu, -4), cpu.edi)?;
            at.call(cpu, mem, 0x22_fda6, 2)
        }
        2 => {
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x22_ff53, 3)
        }
        3 => {
            if logic(cpu, cpu.edi) == 0 {
                return finish_setup(cpu, mem);
            }
            let pane = mem.u32(cpu.ebx.wrapping_add(4))?;
            cmp(cpu, pane, u32::MAX);
            cpu.eax = set_low(cpu.eax, u8::from(pane == u32::MAX));
            mem.set_u8(local(cpu, -0xc), cpu.eax as u8)?;
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.eax = shr(cpu, cpu.eax, 5);
            cpu.eax = set_low(cpu.eax, cpu.eax as u8 & 1);
            logic8(cpu, cpu.eax);
            mem.set_u8(cpu.esi.wrapping_add(0x5f4), cpu.eax as u8)?;
            cpu.edx = mem.u32(cpu.edi.wrapping_add(0x20))?;
            if logic(cpu, cpu.edx) as i32 <= 0 {
                return finish_setup(cpu, mem);
            }
            cmp(cpu, cpu.edx, 1);
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x24))?;
            if cpu.edx as i32 > 1 {
                cpu.eax = mem.u32(cpu.ebx)?;
                if logic(cpu, cpu.eax) != 0 {
                    cpu.edi = mem.u32(cpu.eax.wrapping_add(0x14))?;
                    clear_word(cpu, mem, cpu.esi.wrapping_add(0x5f0))?;
                    cpu.eax = set_word(cpu.eax, read_word(mem, cpu.ecx.wrapping_add(2))?);
                    let less = dec16(cpu, cpu.eax as u16);
                    cpu.eax = set_word(cpu.eax, less);
                    mem.write(cpu.esi.wrapping_add(0x68), less.to_le_bytes())?;
                    cpu.eax = mem.u32(cpu.ebx)?;
                    return at.call(cpu, mem, 0x22_eb18, 4);
                }
            }
            // 22f98c
            cmp(cpu, cpu.edx, 1);
            if cpu.edx != 1 {
                let flags = mem.u8(cpu.edi)?;
                logic8(cpu, u32::from(flags & 2));
                if flags & 2 == 0 {
                    return add_shapes(at, cpu, mem);
                }
            }
            push_memory(cpu, mem, local(cpu, -0xc))?;
            clear_word(cpu, mem, cpu.esi.wrapping_add(0x5f0))?;
            cpu.edi = cpu.esi;
            at.call(cpu, mem, 0x22_f6ca, 6)
        }
        4 => {
            cpu.eax = mem.u32(local(cpu, -4))?;
            clear_dword(cpu, mem, local(cpu, -8))?;
            let count = mem.u32(cpu.eax.wrapping_add(0x20))?;
            cmp(cpu, count, 0);
            if count as i32 <= 0 {
                cpu.edi = mem.u32(local(cpu, -4))?;
                return add_shapes(at, cpu, mem);
            }
            add_pane(at, cpu, mem)
        }
        5 => {
            let index = local(cpu, -8);
            let old = mem.u32(index)?;
            mem.set_u32(index, old.wrapping_add(1))?;
            inc(cpu, old);
            cpu.eax = read_word(mem, index)? as i16 as u32;
            cpu.ecx = mem.u32(local(cpu, -4))?;
            let count = mem.u32(cpu.ecx.wrapping_add(0x20))?;
            cmp(cpu, cpu.eax, count);
            cpu.edi = mem.u32(cpu.edi.wrapping_add(0x18))?;
            if (cpu.eax as i32) < count as i32 {
                return add_pane(at, cpu, mem);
            }
            cpu.edi = mem.u32(local(cpu, -4))?;
            add_shapes(at, cpu, mem)
        }
        6 => {
            cpu.edi = mem.u32(local(cpu, -4))?;
            add_shapes(at, cpu, mem)
        }
        _ => finish_setup(cpu, mem),
    }
}

/// 22f965: builds one pane into the list item in EDI.
fn add_pane(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_word(cpu.eax, read_word(mem, local(cpu, -8))?);
    push_memory(cpu, mem, local(cpu, -0xc))?;
    mem.write(cpu.edi.wrapping_add(0x5f0), (cpu.eax as u16).to_le_bytes())?;
    at.call(cpu, mem, 0x22_f6ca, 5)
}

/// 22f9ab.
fn add_shapes(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, 0);
    cpu.eax = read_word(mem, cpu.edi.wrapping_add(0x28))?.into();
    let group = dec16(cpu, cpu.eax as u16);
    cpu.eax = set_word(cpu.eax, group);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    at.call(cpu, mem, 0x22_facd, 7)
}

/// 22f9ba.
fn finish_setup(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Makes a text widget from a text block definition, a child of the screen
/// in EBX.
fn add_text_block(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            cpu.eax = stack(cpu, mem, 8)?;
            let wide = mem.u8(cpu.eax)? & 0x10;
            logic8(cpu, wide.into());
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            let (size, step) = if wide != 0 { (0xf8, 1) } else { (0x2b8, 3) };
            push(cpu, mem, size)?;
            at.call(cpu, mem, 0x1a_47fd, step)
        }
        step @ (1 | 3) => {
            if logic(cpu, cpu.eax) == 0 {
                cpu.edi = logic(cpu, 0);
                return place_text(at, cpu, mem);
            }
            logic(cpu, 0);
            cpu.ecx = read_word(mem, cpu.ebx.wrapping_add(8))?.into();
            cpu.esi = cpu.eax;
            push(cpu, mem, cpu.ecx)?;
            let target = if step == 1 { 0x22_f561 } else { 0x22_f583 };
            at.call(cpu, mem, target, step + 1)
        }
        2 | 4 => {
            cpu.edi = cpu.eax;
            place_text(at, cpu, mem)
        }
        5 => {
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x10))?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0x10))?;
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x25_3765, 6)
        }
        _ => finish_text(cpu, mem),
    }
}

/// 22fa0a.
fn place_text(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.edi) == 0 {
        return finish_text(cpu, mem);
    }
    cpu.eax = cpu.edi;
    cpu.esi = cpu.ebx;
    mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
    at.call(cpu, mem, 0x22_eb18, 5)
}

fn finish_text(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// Adds the screen's header text widget and styles it from the globals.
fn setup_header(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x228);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x14_8350, 1)
        }
        1 => {
            cpu.ebx = mem.u32(local(cpu, 8))?;
            cpu.edi = cpu.eax;
            cpu.eax = cpu.ebx;
            mem.set_u32(local(cpu, -0x10), cpu.edi)?;
            at.call(cpu, mem, 0x22_f871, 2)
        }
        2 => {
            clear_word(cpu, mem, local(cpu, -0x228))?;
            cpu.esi = cpu.eax;
            cpu.eax = cpu.ebx;
            mem.set_u32(local(cpu, -0x18), cpu.esi)?;
            at.call(cpu, mem, 0x23_00cf, 3)
        }
        3 => {
            logic(cpu, cpu.esi);
            load_ss(cpu, mem, 0, 0x45_dbc0)?;
            store_ss(cpu, mem, 0, local(cpu, -0x28))?;
            load_ss(cpu, mem, 0, 0x45_dd1c)?;
            store_ss(cpu, mem, 0, local(cpu, -0x24))?;
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            store_ss(cpu, mem, 0, local(cpu, -0x20))?;
            store_ss(cpu, mem, 0, local(cpu, -0x1c))?;
            mem.set_u32(local(cpu, -0xc), 1)?;
            if cpu.esi == 0 {
                cpu.eax = set_low(cpu.eax, 1);
            } else {
                cpu.eax = mem.u32(cpu.esi)?;
                cpu.eax = shr(cpu, cpu.eax, 2);
                cpu.eax = set_low(cpu.eax, !(cpu.eax as u8) & 1);
                logic8(cpu, cpu.eax);
            }
            if zero8(cpu, cpu.eax) {
                return finish_header(cpu, mem);
            }
            cpu.esi = mem.u32(local(cpu, 8))?;
            add_flags(cpu, cpu.ebx, 0x80);
            cpu.ebx = cpu.ebx.wrapping_add(0x80);
            cpu.eax = cpu.ebx;
            for (offset, value) in [(-6, 0xff9c_u16), (-2, 0x64), (-8, 0x64), (-4, 0x50)] {
                mem.write(local(cpu, offset), value.to_le_bytes())?;
            }
            at.call(cpu, mem, 0x22_eb18, 4)
        }
        4 => {
            if logic(cpu, cpu.edi) == 0 {
                return draw_header(at, cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, -0x18))?;
            logic(cpu, cpu.eax);
            cpu.esi = cpu.edi.wrapping_add(0x168);
            cpu.edi = local(cpu, -0x28);
            for _ in 0..4 {
                movsd(cpu, mem)?;
            }
            if cpu.eax == 0 {
                return draw_header(at, cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.eax)?;
            let style = if test8(cpu, cpu.ecx, 1) {
                (0x166, 0x1a8)
            } else if test8(cpu, cpu.ecx, 8) {
                (0x164, 0x198)
            } else if test8(cpu, cpu.ecx, 0x10) {
                (0x162, 0x188)
            } else {
                (0x160, 0x178)
            };
            cpu.ecx = mem.u32(local(cpu, -0x10))?;
            cpu.edx = read_word(mem, cpu.ecx.wrapping_add(style.0))? as i16 as u32;
            mem.set_u32(local(cpu, -0xc), cpu.edx)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(style.1))?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(style.1 + 4))?;
            push_memory(cpu, mem, cpu.eax.wrapping_add(0x2c))?;
            cpu.edi = cpu.ebx;
            mem.set_u32(local(cpu, -8), cpu.edx)?;
            mem.set_u32(local(cpu, -4), cpu.ecx)?;
            at.call(cpu, mem, SET_TEXT_ID, 5)
        }
        5 => {
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            at.virtual_eax(cpu, mem, 0x3c, 6)
        }
        6 => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = cpu.eax;
            at.virtual_edx(cpu, mem, 8, 7)
        }
        7 => {
            cpu.esi = local(cpu, -0x228);
            at.call(cpu, mem, 0x8_cc20, 8)
        }
        8 => draw_header(at, cpu, mem),
        9 => {
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            at.virtual_eax(cpu, mem, 0x3c, 10)
        }
        10 => {
            let flags = cpu.eax.wrapping_add(0x14);
            let value = mem.u8(flags)? | 2;
            mem.set_u8(flags, value)?;
            logic8(cpu, value.into());
            cpu.eax = mem.u32(cpu.ebx)?;
            cpu.ecx = cpu.ebx;
            at.virtual_eax(cpu, mem, 0x3c, 11)
        }
        11 => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = local(cpu, -0x228);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            at.virtual_edx(cpu, mem, 4, 12)
        }
        _ => {
            cpu.eax = mem.u32(local(cpu, 8))?;
            mem.write(cpu.eax.wrapping_add(0xea), 0x7fff_u16.to_le_bytes())?;
            finish_header(cpu, mem)
        }
    }
}

/// 22ff0a.
fn draw_header(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push_memory(cpu, mem, local(cpu, -0xc))?;
    cpu.eax = local(cpu, -8);
    push_memory(cpu, mem, local(cpu, -0x14))?;
    cpu.edx = local(cpu, -0x28);
    push(cpu, mem, cpu.ebx)?;
    cpu.ecx = set_word(cpu.ecx, 1);
    at.call(cpu, mem, 0x25_38a6, 9)
}

/// 22ff4c.
fn finish_header(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn update_flavor_items(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            cpu.eax = stack(cpu, mem, 4)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            let row = mem.u8(cpu.edi.wrapping_add(0x5f3))? as i8 as u16;
            let index = add16_value(cpu, row, read_word(mem, cpu.eax)?);
            cpu.esi = set_word(cpu.esi, index);
            at.call(cpu, mem, 0x22_fba9, 1)
        }
        1 => {
            push(cpu, mem, cpu.edi)?;
            mem.write(cpu.edi.wrapping_add(0x5f0), (cpu.esi as u16).to_le_bytes())?;
            at.call(cpu, mem, 0x22_fc08, 2)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn construct_menu_screen(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem)?;
        push(cpu, mem, cpu.edi)?;
        push_memory(cpu, mem, local(cpu, 0x14))?;
        cpu.edi = cpu.eax;
        for offset in [0x10, 0xc, 8] {
            push_memory(cpu, mem, local(cpu, offset))?;
        }
        return at.call(cpu, mem, 0x22_f5ca, 1);
    }
    cpu.eax = mem.u32(local(cpu, 0x18))?;
    mem.set_u32(cpu.edi.wrapping_add(0x610), cpu.eax)?;
    mem.set_u32(cpu.edi, 0x45_88c0)?;
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x14)
}

/// The first child of the list in EAX that has focus, or 0.
fn focused_child(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x14))?;
    } else if zero8(cpu, cpu.eax) {
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
    } else {
        cpu.eax = cpu.esi;
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    if logic(cpu, cpu.esi) != 0 {
        return at.call(cpu, mem, 0x22_ed7a, 1);
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn construct_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        push_memory(cpu, mem, cpu.esp.wrapping_add(8))?;
        cpu.esi = cpu.eax;
        cpu.eax = logic(cpu, 0);
        cpu.eax = inc(cpu, cpu.eax);
        return at.call(cpu, mem, 0x22_e27b, 1);
    }
    let list = cpu.esi;
    cpu.eax = logic(cpu, 0);
    mem.set_u32(list.wrapping_add(0x70), 0)?;
    mem.write(list.wrapping_add(0x74), [0; 2])?;
    mem.write(list.wrapping_add(0x76), [0; 2])?;
    mem.set_u32(list.wrapping_add(0x78), 0)?;
    for offset in [0x7c, 0x7d, 0x7e] {
        mem.set_u8(list.wrapping_add(offset), 0)?;
    }
    mem.set_u32(list, 0x45_a030)?;
    mem.set_u8(list.wrapping_add(0x7f), 1)?;
    mem.set_u32(list.wrapping_add(0x80), 0)?;
    mem.set_u32(list.wrapping_add(0x84), 0)?;
    cpu.eax = list;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Links as many of the handler's embedded items as it says it has.
fn pre_initialize_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            at.virtual_eax(cpu, mem, 0x48, 1)
        }
        1 => {
            cpu.ebx = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            at.virtual_eax(cpu, mem, 0x4c, 2)
        }
        2 => {
            cpu.ecx = cpu.eax;
            cpu.edi = logic(cpu, 0);
            logic(cpu, cpu.ecx);
            cpu.edi = read_word(mem, cpu.esi.wrapping_add(8))?.into();
            if cpu.ecx as i32 <= 0 {
                return finish_three(cpu, mem);
            }
            cpu.eax = cpu.ebx;
            cpu.ebx = cpu.ecx;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.eax;
            at.call(cpu, mem, 0x22_ee92, 3)
        }
        3 => at.call(cpu, mem, 0x22_eb18, 4),
        _ => {
            add_flags(cpu, cpu.eax, 0x80);
            cpu.eax = cpu.eax.wrapping_add(0x80);
            cpu.ebx = dec(cpu, cpu.ebx);
            if cpu.ebx == 0 {
                return finish_three(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.eax;
            at.call(cpu, mem, 0x22_ee92, 3)
        }
    }
}

/// `pop edi; pop esi; pop ebx; ret`.
fn finish_three(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn initialize_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            at.call(cpu, mem, 0x22_e315, 1)
        }
        1 => {
            cpu.ebx = cpu.esi;
            at.call(cpu, mem, 0x24_c0c4, 2)
        }
        2 => at.call(cpu, mem, 0x22_ed7a, 3),
        3 => {
            if zero8(cpu, cpu.eax) {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
                if logic(cpu, cpu.eax) != 0 {
                    cpu.edx = mem.u32(cpu.esi)?;
                    push(cpu, mem, cpu.eax)?;
                    cpu.ecx = cpu.esi;
                    return at.virtual_edx(cpu, mem, 0x1c, 4);
                }
            }
            finish_list(cpu, mem)
        }
        4 => {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x24_c610, 5)
        }
        _ => finish_list(cpu, mem),
    }
}

/// `pop esi; pop ebx; ret`.
fn finish_list(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn dispose_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.ecx;
        let owns = mem.u8(cpu.edi.wrapping_add(0x7f))?;
        cmp8(cpu, owns.into(), 0);
        if owns != 0 {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
            if logic(cpu, cpu.esi) != 0 {
                return at.call(cpu, mem, 0x16_b5d0, 1);
            }
            cpu.esi = pop(cpu, mem)?;
        }
    } else {
        clear_dword(cpu, mem, cpu.edi.wrapping_add(0x70))?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.ecx = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(0x22_e335))
}

/// The list's definition block in its pane, or 0.
fn list_definition(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        cmp(cpu, cpu.eax, 0);
        if cpu.eax != 0 {
            return at.call(cpu, mem, 0x22_f899, 1);
        }
    } else {
        cmp(cpu, cpu.eax, 0);
        if cpu.eax != 0 {
            let count = mem.u32(cpu.eax.wrapping_add(0xc))?;
            cmp(cpu, count, 0);
            if count as i32 > 0 {
                cpu.esi = mem.u32(cpu.eax.wrapping_add(0x10))?;
            }
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The skin's animation block for the argument's state.
fn list_item_animation(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => at.call(cpu, mem, 0x24_bbf3, 1),
        1 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.eax = read_word(mem, cpu.eax.wrapping_add(4))? as i16 as u32;
                push(cpu, mem, cpu.eax)?;
            } else {
                push(cpu, mem, 0)?;
            }
            at.call(cpu, mem, 0x14_837a, 2)
        }
        _ => {
            cpu.ecx = cpu.eax;
            cpu.eax = stack(cpu, mem, 4)?;
            cpu.eax = shl(cpu, cpu.eax, 4);
            let base = mem.u32(cpu.ecx.wrapping_add(0x18))?;
            add_flags(cpu, cpu.eax, base);
            cpu.eax = cpu.eax.wrapping_add(base);
            mem.ret(cpu, 4)
        }
    }
}

/// Ticks down the arrows' flash counters before the widget update.
fn update_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let offset = match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.edx = cpu.esi;
            return at.call(cpu, mem, 0x24_c63e, 1);
        }
        1 => 0x74,
        _ => 0x76,
    };
    if !zero8(cpu, cpu.eax) {
        cpu.eax = logic(cpu, 0);
        let counter = cpu.esi.wrapping_add(offset);
        cpu.eax = read_word(mem, counter)?.into();
        logic16(cpu, cpu.eax as u16);
        if cpu.eax as u16 != 0 {
            cpu.eax = dec(cpu, cpu.eax);
            mem.write(counter, (cpu.eax as u16).to_le_bytes())?;
        }
    }
    cpu.ecx = cpu.esi;
    if at.step == 1 {
        return at.call(cpu, mem, 0x24_c676, 2);
    }
    cpu.esi = pop(cpu, mem)?;
    Ok(TransferAbi::jump(0x22_e391))
}

/// The list handler's event: A presses the focused row, up and down move.
fn list_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.ecx = mem.u32(local(cpu, 8))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = dec(cpu, cpu.eax);
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax == 0 {
                    push(cpu, mem, 1)?;
                    return at.call(cpu, mem, 0x24_c1c5, 4);
                }
                cpu.eax = dec(cpu, cpu.eax);
                cpu.eax = dec(cpu, cpu.eax);
                if cpu.eax != 0 {
                    return forward_list_event(at, cpu, mem);
                }
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
                if logic(cpu, cpu.eax) != 0 {
                    cmp(cpu, cpu.eax, 0xc);
                    if cpu.eax != 0xc {
                        return forward_list_event(at, cpu, mem);
                    }
                }
                cpu.edx = cpu.edi;
                return at.call(cpu, mem, 0x22_ef1b, 1);
            }
            push(cpu, mem, u32::MAX)?;
            at.call(cpu, mem, 0x24_c1c5, 4)
        }
        1 => {
            if !zero8(cpu, cpu.eax) {
                cpu.ecx = mem.u32(local(cpu, 8))?;
                return forward_list_event(at, cpu, mem);
            }
            cpu.eax = cpu.edi;
            at.call(cpu, mem, 0x24_bae6, 2)
        }
        2 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x70))?;
                mem.set_u32(local(cpu, -4), cpu.ecx)?;
                mem.set_u32(local(cpu, -4), cpu.eax)?;
                cpu.eax = local(cpu, -4);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = local(cpu, 8);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = cpu.edi.wrapping_add(0x84);
                return at.call(cpu, mem, 0x24_c7e4, 3);
            }
            pressed(cpu, mem)
        }
        3 | 4 => pressed(cpu, mem),
        _ => finish_list_event(cpu, mem),
    }
}

/// 24c085.
fn pressed(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, 1);
    finish_list_event(cpu, mem)
}

fn forward_list_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = cpu.edi;
    at.call(cpu, mem, 0x22_ec73, 5)
}

fn finish_list_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn received_focus(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            push_memory(cpu, mem, cpu.esi.wrapping_add(0x14))?;
            cpu.eax = mem.u32(cpu.esi)?;
            at.virtual_eax(cpu, mem, 0x1c, 1)
        }
        1 => {
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
            push(cpu, mem, cpu.esi)?;
            at.call(cpu, mem, 0x24_c610, 2)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn list_skin(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        return at.call(cpu, mem, 0x24_bbf3, 1);
    }
    if logic(cpu, cpu.eax) != 0 {
        cpu.eax = read_word(mem, cpu.eax.wrapping_add(4))? as i16 as u32;
    } else {
        cpu.eax = logic(cpu, 0);
    }
    mem.ret(cpu, 0)
}

/// Deals each item widget the next row of the list's data.
fn reset_item_indices(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            if logic(cpu, cpu.esi) == 0 {
                return finish_indices(cpu, mem);
            }
            push(cpu, mem, cpu.edi)?;
            cpu.eax = logic(cpu, u32::MAX);
            at.call(cpu, mem, 0x16_bbc0, 1)
        }
        1 => {
            cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x14))?;
            deal(at, cpu, mem)
        }
        _ => {
            cpu.edi = mem.u32(cpu.edi.wrapping_add(0x18))?;
            deal(at, cpu, mem)
        }
    }
}

/// 24c0fa: writes the cursor's row into the item in EDI and advances.
fn deal(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut links = Links::default();
    while logic(cpu, cpu.edi) != 0 {
        links.visit(cpu.edi.wrapping_add(0x18))?;
        cmp(cpu, cpu.eax, u32::MAX);
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
        mem.set_u32(cpu.esp.wrapping_add(8), cpu.ecx)?;
        mem.set_u32(cpu.edi.wrapping_add(0x70), cpu.eax)?;
        if cpu.eax != u32::MAX {
            cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x70))?;
            return at.call(cpu, mem, 0x16_bbc0, 2);
        }
        cpu.eax = logic(cpu, u32::MAX);
        cpu.edi = mem.u32(cpu.edi.wrapping_add(0x18))?;
    }
    cpu.edi = pop(cpu, mem)?;
    finish_indices(cpu, mem)
}

fn finish_indices(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Unlinks the item in EAX and moves focus to a neighbour or the parent.
fn remove_item(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x1c))?;
            cpu.ebx = cpu.ecx;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esi.wrapping_add(0x18))?;
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            cpu.eax = cpu.esi;
            cpu.edx = cpu.ebx;
            at.call(cpu, mem, 0x22_eb43, 1)
        }
        1 => at.call(cpu, mem, 0x24_c0c4, 2),
        2 => at.call(cpu, mem, 0x22_ed7a, 3),
        3 => {
            if zero8(cpu, cpu.eax) {
                return finish_remove(cpu, mem);
            }
            if logic(cpu, cpu.edi) != 0 {
                cpu.eax = mem.u32(cpu.ebx)?;
                push(cpu, mem, cpu.edi)?;
                cpu.ecx = cpu.ebx;
                return at.virtual_eax(cpu, mem, 0x1c, 4);
            }
            let previous = mem.u32(local(cpu, -4))?;
            cmp(cpu, previous, 0);
            if previous != 0 {
                push_memory(cpu, mem, local(cpu, -4))?;
                cpu.eax = mem.u32(cpu.ebx)?;
                cpu.ecx = cpu.ebx;
                return at.virtual_eax(cpu, mem, 0x1c, 6);
            }
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x10))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            at.virtual_eax(cpu, mem, 0x1c, 7)
        }
        step @ (4 | 6) => {
            cpu.eax = if step == 4 {
                cpu.edi
            } else {
                mem.u32(local(cpu, -4))?
            };
            push(cpu, mem, cpu.ebx)?;
            at.call(cpu, mem, 0x24_c610, 5)
        }
        _ => finish_remove(cpu, mem),
    }
}

fn finish_remove(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn remove_all_items(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x14))?;
    if logic(cpu, cpu.eax) != 0 {
        cpu.ecx = cpu.esi;
        return at.call(cpu, mem, 0x24_c102, 1);
    }
    mem.ret(cpu, 0)
}

fn item_count(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    cpu.eax = logic(cpu, 0);
    let mut links = Links::default();
    while logic(cpu, cpu.ecx) != 0 {
        links.visit(cpu.ecx.wrapping_add(0x18))?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
        cpu.eax = inc(cpu, cpu.eax);
    }
    mem.ret(cpu, 0)
}

/// Count every child except a kind-2 item with no row.
fn valid_item_count(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    cpu.eax = logic(cpu, 0);
    let mut links = Links::default();
    while logic(cpu, cpu.ecx) != 0 {
        links.visit(cpu.ecx.wrapping_add(0x18))?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
        cpu.edx = dec(cpu, cpu.edx);
        cpu.edx = dec(cpu, cpu.edx);
        let count = if cpu.edx == 0 {
            let row = mem.u32(cpu.ecx.wrapping_add(0x70))?;
            cmp(cpu, row, u32::MAX);
            row != u32::MAX
        } else {
            true
        };
        if count {
            cpu.eax = inc(cpu, cpu.eax);
        }
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    }
    mem.ret(cpu, 0)
}

fn nth_item(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    cpu.eax = logic(cpu, 0);
    while logic(cpu, cpu.ecx) != 0 {
        cpu.edx = stack(cpu, mem, 4)?;
        let left = cpu.esp.wrapping_add(4);
        let old = mem.u32(left)?;
        mem.set_u32(left, old.wrapping_sub(1))?;
        dec(cpu, old);
        if logic(cpu, cpu.edx) == 0 {
            cpu.eax = cpu.ecx;
            break;
        }
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    }
    mem.ret(cpu, 4)
}

/// Moves focus one row, scrolling the data when the items run out; the
/// list is in EDI and the direction's sign is the argument.
fn advance_list(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let list = cpu.edi;
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = list;
            at.call(cpu, mem, 0x24_bae6, 1)
        }
        1 => {
            cpu.ebx = cpu.eax;
            if logic(cpu, cpu.ebx) == 0 {
                return finish_advance(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.eax = list;
            at.call(cpu, mem, 0x24_c447, 2)
        }
        2 => {
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            let way = mem.u8(local(cpu, 8))?;
            cpu.eax = set_low(cpu.eax, way);
            cpu.ecx = logic(cpu, 0);
            logic8(cpu, way.into());
            cpu.ecx = u32::from(way < 0x80);
            sub_flags(cpu, 0, way.into(), 8);
            cpu.eax = set_low(cpu.eax, way.wrapping_neg());
            mem.set_u8(local(cpu, -1), 0)?;
            mem.set_u8(local(cpu, -2), 0)?;
            cpu.ecx = cpu.ecx.wrapping_mul(2).wrapping_sub(1);
            cpu.eax = borrow(cpu);
            cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            if (cpu.eax as i32) < 0 {
                // 24c2a5
                cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x1c))?;
                if logic(cpu, cpu.ecx) == 0 {
                    cpu.eax = list;
                    return at.call(cpu, mem, 0x24_c447, 13);
                }
                let kind = mem.u32(cpu.ecx.wrapping_add(4))?;
                cmp(cpu, kind, 2);
                if kind == 2 {
                    cpu.eax = mem.u32(cpu.ecx)?;
                    return at.virtual_eax(cpu, mem, 0x44, 11);
                }
                return focus_previous(at, cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x18))?;
            if logic(cpu, cpu.ecx) == 0 {
                cpu.eax = list;
                return at.call(cpu, mem, 0x24_c447, 7);
            }
            let kind = mem.u32(cpu.ecx.wrapping_add(4))?;
            cmp(cpu, kind, 2);
            if kind == 2 {
                cpu.eax = mem.u32(cpu.ecx)?;
                return at.virtual_eax(cpu, mem, 0x44, 3);
            }
            focus_next(at, cpu, mem)
        }
        3 => {
            if !zero8(cpu, cpu.eax) {
                return focus_next(at, cpu, mem);
            }
            let wraps = mem.u8(list.wrapping_add(0x7c))?;
            cmp8(cpu, wraps.into(), cpu.eax);
            if wraps == cpu.eax as u8 {
                mem.set_u8(local(cpu, -2), 1)?;
                return reset_flash(at, cpu, mem);
            }
            cpu.ecx = mem.u32(list.wrapping_add(0x14))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            mem.set_u32(local(cpu, 8), cpu.ecx)?;
            at.virtual_eax(cpu, mem, 0x44, 4)
        }
        4 => {
            if zero8(cpu, cpu.eax) {
                cpu.ebx = mem.u32(local(cpu, 8))?;
                return reset_flash(at, cpu, mem);
            }
            push_memory(cpu, mem, local(cpu, 8))?;
            cpu.eax = mem.u32(list)?;
            cpu.ecx = list;
            at.virtual_eax(cpu, mem, 0x1c, 5)
        }
        5 | 10 => {
            mem.set_u8(local(cpu, -1), 1)?;
            cpu.ebx = mem.u32(local(cpu, 8))?;
            reset_flash(at, cpu, mem)
        }
        6 => {
            mem.set_u8(local(cpu, -1), 1)?;
            reset_flash(at, cpu, mem)
        }
        7 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return reset_flash(at, cpu, mem);
            }
            cpu.esi = mem.u32(list.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_bbc0, 8)
        }
        8 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return reset_flash(at, cpu, mem);
            }
            let wraps = mem.u8(list.wrapping_add(0x7c))?;
            cmp8(cpu, wraps.into(), 0);
            if wraps == 0 {
                return reset_flash(at, cpu, mem);
            }
            cpu.eax = mem.u32(list.wrapping_add(0x14))?;
            cpu.edx = mem.u32(list)?;
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = list;
            mem.set_u32(local(cpu, 8), cpu.eax)?;
            at.virtual_edx(cpu, mem, 0x1c, 9)
        }
        9 => {
            cpu.ebx = list;
            at.call(cpu, mem, 0x24_c0c4, 10)
        }
        11 => {
            if !zero8(cpu, cpu.eax) {
                return focus_previous(at, cpu, mem);
            }
            mem.set_u8(local(cpu, -2), 1)?;
            scrolled_back(at, cpu, mem)
        }
        12 | 19 => {
            if at.step == 19 {
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.esi = mem.u32(local(cpu, 8))?;
                    return scroll_up(at, cpu, mem);
                }
                cpu.ebx = mem.u32(local(cpu, 8))?;
            }
            mem.set_u8(local(cpu, -1), 1)?;
            scrolled_back(at, cpu, mem)
        }
        13 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return scrolled_back(at, cpu, mem);
            }
            cpu.edx = cpu.eax;
            cpu.eax = mem.u32(list.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_bcc0, 14)
        }
        14 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return scrolled_back(at, cpu, mem);
            }
            let wraps = mem.u8(list.wrapping_add(0x7c))?;
            cmp8(cpu, wraps.into(), 0);
            if wraps == 0 {
                return scrolled_back(at, cpu, mem);
            }
            cpu.ecx = list;
            at.call(cpu, mem, 0x24_c187, 15)
        }
        15 => {
            if logic(cpu, cpu.eax) as i32 <= 0 {
                return scrolled_back(at, cpu, mem);
            }
            cpu.eax = dec(cpu, cpu.eax);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = list;
            at.call(cpu, mem, 0x24_c1a4, 16)
        }
        16 => {
            cpu.esi = cpu.eax;
            cpu.eax = mem.u32(list)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = list;
            mem.set_u32(local(cpu, 8), cpu.esi)?;
            at.virtual_eax(cpu, mem, 0x1c, 17)
        }
        17 => {
            push_memory(cpu, mem, list.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_bc40, 18)
        }
        18 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                cpu.ebx = mem.u32(local(cpu, 8))?;
                mem.set_u8(local(cpu, -1), 1)?;
                return scrolled_back(at, cpu, mem);
            }
            scroll_up(at, cpu, mem)
        }
        20 => {
            cmp(cpu, cpu.eax, u32::MAX);
            cpu.eax = set_low(cpu.eax, u8::from(cpu.eax == u32::MAX));
            if !zero8(cpu, cpu.eax) {
                return refocus(at, cpu, mem);
            }
            cpu.esi = mem.u32(list.wrapping_add(0x14))?;
            scroll_items(at, cpu, mem)
        }
        21 => {
            mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
            cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
            scroll_items(at, cpu, mem)
        }
        22 => {
            push(cpu, mem, list)?;
            at.call(cpu, mem, 0x24_c610, 23)
        }
        23 => {
            cpu.eax = list;
            at.call(cpu, mem, 0x24_c447, 24)
        }
        24 => {
            cmp(cpu, cpu.eax, u32::MAX);
            let none = cpu.eax == u32::MAX;
            cpu.esi = pop(cpu, mem)?;
            if !none {
                let before = mem.u32(local(cpu, -0xc))?;
                cmp(cpu, cpu.eax, before);
                if cpu.eax != before {
                    cpu.eax = logic(cpu, 0);
                    return at.call(cpu, mem, 0x23_6299, 25);
                }
            }
            finish_advance(cpu, mem)
        }
        _ => finish_advance(cpu, mem),
    }
}

/// 24c249.
fn focus_next(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x18))?;
    cpu.edx = mem.u32(cpu.edi)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.edi;
    at.virtual_edx(cpu, mem, 0x1c, 6)
}

/// 24c2c4.
fn focus_previous(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x1c))?;
    cpu.edx = mem.u32(cpu.edi)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.edi;
    at.virtual_edx(cpu, mem, 0x1c, 12)
}

/// 24c295: the up arrow's counter clears and the down arrow flashes.
fn reset_flash(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clear_word(cpu, mem, cpu.edi.wrapping_add(0x74))?;
    mem.write(cpu.edi.wrapping_add(0x76), 5_u16.to_le_bytes())?;
    settle(at, cpu, mem)
}

/// 24c325: walks back over the items, dealing each an earlier row.
fn scroll_up(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.esi) == 0 {
        cpu.ebx = mem.u32(local(cpu, 8))?;
        mem.set_u8(local(cpu, -1), 1)?;
        return scrolled_back(at, cpu, mem);
    }
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x1c))?;
    mem.set_u32(cpu.esi.wrapping_add(0x70), cpu.eax)?;
    cpu.edx = cpu.eax;
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x70))?;
    mem.set_u32(local(cpu, 8), cpu.ecx)?;
    at.call(cpu, mem, 0x16_bcc0, 19)
}

/// 24c348.
fn scrolled_back(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clear_word(cpu, mem, cpu.edi.wrapping_add(0x76))?;
    mem.write(cpu.edi.wrapping_add(0x74), 5_u16.to_le_bytes())?;
    settle(at, cpu, mem)
}

/// 24c353: scrolls the data when focus did not move between items.
fn settle(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    for offset in [-1, -2] {
        let moved = mem.u8(local(cpu, offset))?;
        cmp8(cpu, moved.into(), 0);
        if moved != 0 {
            return refocus(at, cpu, mem);
        }
    }
    let circular = mem.u8(cpu.edi.wrapping_add(0x7d))?;
    cpu.eax = set_low(cpu.eax, circular);
    logic8(cpu, circular.into());
    let way = mem.u32(local(cpu, -8))?;
    let step = if circular != 0 {
        cmp(cpu, way, 0);
        if (way as i32) < 0 {
            0x24_c6e2
        } else {
            0x24_c6b7
        }
    } else {
        cmp(cpu, way, 0);
        if (way as i32) < 0 {
            0x24_c73e
        } else {
            0x24_c71e
        }
    };
    mem.set_u32(local(cpu, 8), step)?;
    if zero8(cpu, cpu.eax) {
        push_memory(cpu, mem, cpu.ebx.wrapping_add(0x70))?;
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
        push_memory(cpu, mem, cpu.edi.wrapping_add(0x70))?;
        mem.set_u32(local(cpu, -8), cpu.eax)?;
        let target = mem.u32(local(cpu, 8))?;
        return at.call(cpu, mem, target, 20);
    }
    cpu.esi = mem.u32(cpu.edi.wrapping_add(0x14))?;
    scroll_items(at, cpu, mem)
}

/// 24c3c9: moves every item's row one step.
fn scroll_items(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.esi) == 0 {
        return refocus(at, cpu, mem);
    }
    push_memory(cpu, mem, cpu.esi.wrapping_add(0x70))?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
    push_memory(cpu, mem, cpu.edi.wrapping_add(0x70))?;
    mem.set_u32(local(cpu, -8), cpu.eax)?;
    let target = mem.u32(local(cpu, 8))?;
    at.call(cpu, mem, target, 21)
}

/// 24c3cd.
fn refocus(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    at.call(cpu, mem, 0x24_bae6, 22)
}

/// 24c3f3.
fn finish_advance(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn is_focused_item(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        cpu.eax = cpu.ecx;
        return at.call(cpu, mem, 0x24_bae6, 1);
    }
    let item = stack(cpu, mem, 4)?;
    sub_flags(cpu, cpu.eax, item, 32);
    cpu.eax = neg(cpu, cpu.eax.wrapping_sub(item));
    cpu.eax = borrow(cpu);
    cpu.eax = inc(cpu, cpu.eax);
    mem.ret(cpu, 4)
}

/// Whether the argument item comes before the focused one.
fn precedes_focused(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            cpu.eax = mem.u32(cpu.edi)?;
            push(cpu, mem, cpu.ebx)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(8))?;
            cpu.ecx = cpu.edi;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic8(cpu, 0);
            at.virtual_eax(cpu, mem, 0x54, 1)
        }
        1 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
                cpu.ebx = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x14))?;
            cpu.eax = cpu.edi;
            at.call(cpu, mem, 0x24_bae6, 2)
        }
        _ => {
            let mut links = Links::default();
            while logic(cpu, cpu.esi) != 0 {
                links.visit(cpu.esi.wrapping_add(0x18))?;
                cmp(cpu, cpu.esi, cpu.eax);
                if cpu.esi == cpu.eax {
                    break;
                }
                let item = stack(cpu, mem, 0xc)?;
                cmp(cpu, cpu.esi, item);
                cpu.ebx = set_low(cpu.ebx, u8::from(cpu.esi == item));
                if !zero8(cpu, cpu.ebx) {
                    break;
                }
                cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
            }
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// The focused item's row, or -1.
fn focused_item_index(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.ecx)?;
        return at.call(cpu, mem, 0x24_bae6, 1);
    }
    cpu.ecx = logic(cpu, u32::MAX);
    if logic(cpu, cpu.eax) != 0 {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
        mem.set_u32(cpu.esp, cpu.ecx)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x70))?;
    }
    cpu.eax = cpu.ecx;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Gives the focused item a row and renumbers its neighbours from it.
fn set_focused_index(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let list = cpu.esi;
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = list;
            at.call(cpu, mem, 0x24_bae6, 1)
        }
        1 => {
            cpu.ebx = cpu.eax;
            let circular = mem.u8(list.wrapping_add(0x7d))?;
            cpu.eax = set_low(cpu.eax, circular);
            logic8(cpu, circular.into());
            let (next, previous) = if circular != 0 {
                (0x24_c6b7, 0x24_c6e2)
            } else {
                (0x24_c71e, 0x24_c73e)
            };
            mem.set_u32(local(cpu, -4), next)?;
            mem.set_u32(local(cpu, -8), previous)?;
            if logic(cpu, cpu.ebx) == 0 {
                cpu.ebx = pop(cpu, mem)?;
                leave(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            cpu.eax = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x18))?;
            mem.set_u32(cpu.ebx.wrapping_add(0x70), cpu.eax)?;
            next_row(at, cpu, mem)
        }
        2 => after_next(at, cpu, mem),
        3 => after_previous(at, cpu, mem),
        4 => {
            cpu.edi = cpu.eax;
            if logic(cpu, cpu.edi) == 0 {
                return finish_index(cpu, mem);
            }
            cpu.eax = list;
            at.call(cpu, mem, 0x24_c447, 5)
        }
        5 => {
            cmp(cpu, cpu.eax, u32::MAX);
            mem.set_u32(local(cpu, 8), cpu.eax)?;
            if cpu.eax == u32::MAX {
                return finish_index(cpu, mem);
            }
            cpu.eax = local(cpu, 8);
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = cpu.edi;
            at.call(cpu, mem, 0x23_0427, 6)
        }
        _ => finish_index(cpu, mem),
    }
}

/// 24c4b8.
fn next_row(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.eax)?;
    push_memory(cpu, mem, cpu.esi.wrapping_add(0x70))?;
    let target = mem.u32(local(cpu, -4))?;
    at.call(cpu, mem, target, 2)
}

/// 24c4bf: rows forward from the focused item, then backward.
fn after_next(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.edi) != 0 {
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
        mem.set_u32(cpu.edi.wrapping_add(0x70), cpu.eax)?;
        cpu.edi = mem.u32(cpu.edi.wrapping_add(0x18))?;
        mem.set_u32(local(cpu, -0xc), cpu.ecx)?;
        return next_row(at, cpu, mem);
    }
    cpu.edi = mem.u32(cpu.ebx.wrapping_add(0x1c))?;
    push_memory(cpu, mem, local(cpu, 8))?;
    previous_row(at, cpu, mem)
}

/// 24c4d8.
fn previous_row(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push_memory(cpu, mem, cpu.esi.wrapping_add(0x70))?;
    let target = mem.u32(local(cpu, -8))?;
    at.call(cpu, mem, target, 3)
}

/// 24c4de.
fn after_previous(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.edi) != 0 {
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
        mem.set_u32(cpu.edi.wrapping_add(0x70), cpu.eax)?;
        cpu.edi = mem.u32(cpu.edi.wrapping_add(0x1c))?;
        mem.set_u32(local(cpu, 8), cpu.ecx)?;
        push(cpu, mem, cpu.eax)?;
        return previous_row(at, cpu, mem);
    }
    let notifies = mem.u8(cpu.esi.wrapping_add(0x7e))?;
    cmp8(cpu, notifies.into(), 0);
    if notifies == 0 {
        return finish_index(cpu, mem);
    }
    cpu.edx = cpu.esi;
    at.call(cpu, mem, 0x22_eeee, 4)
}

fn finish_index(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Focuses the item holding a row, scrolling the data to it if needed.
fn restore_by_datum(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let list = cpu.edi;
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, local(cpu, 8))?;
            cpu.eax = list;
            at.call(cpu, mem, 0x24_c5d0, 1)
        }
        1 => {
            if logic(cpu, cpu.eax) != 0 {
                return focus_item(at, cpu, mem);
            }
            cpu.ecx = list;
            at.call(cpu, mem, 0x24_c177, 2)
        }
        2 => {
            cpu.esi = mem.u32(list.wrapping_add(0x70))?;
            logic(cpu, cpu.esi);
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            cpu.eax = if cpu.esi != 0 {
                mem.u32(cpu.esi.wrapping_add(0x3c))?
            } else {
                logic(cpu, 0)
            };
            let shown = mem.u32(local(cpu, -4))?;
            cmp(cpu, cpu.eax, shown);
            if cpu.eax as i32 <= shown as i32 {
                return finish_restore(cpu, mem);
            }
            cpu.eax = logic(cpu, u32::MAX);
            at.call(cpu, mem, 0x16_bbc0, 3)
        }
        step @ (3 | 4) => {
            cpu.ebx = if step == 3 {
                logic(cpu, 0)
            } else {
                inc(cpu, cpu.ebx)
            };
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return finish_restore(cpu, mem);
            }
            let wanted = mem.u32(local(cpu, 8))?;
            cmp(cpu, cpu.eax, wanted);
            if cpu.eax != wanted {
                return at.call(cpu, mem, 0x16_bbc0, 4);
            }
            cpu.eax = mem.u32(local(cpu, -4))?;
            cpu.eax = dec(cpu, cpu.eax);
            cmp(cpu, cpu.ebx, cpu.eax);
            if cpu.ebx as i32 <= cpu.eax as i32 {
                cpu.eax = cpu.ebx;
            }
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = list;
            at.call(cpu, mem, 0x24_c1a4, 5)
        }
        5 => {
            if logic(cpu, cpu.eax) == 0 {
                return finish_restore(cpu, mem);
            }
            focus_item(at, cpu, mem)
        }
        6 => {
            push_memory(cpu, mem, local(cpu, 8))?;
            cpu.esi = list;
            at.call(cpu, mem, 0x24_c461, 7)
        }
        _ => finish_restore(cpu, mem),
    }
}

/// 24c579.
fn focus_item(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(cpu.edi)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.edi;
    at.virtual_edx(cpu, mem, 0x1c, 6)
}

fn finish_restore(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Focuses the row whose absolute index is the argument.
fn restore_by_index(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(0x70))?;
            cpu.eax = logic(cpu, u32::MAX);
            at.call(cpu, mem, 0x16_bbc0, 1)
        }
        1 | 2 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.ecx = read_word(mem, cpu.esp.wrapping_add(0xc))? as i16 as u32;
                cpu.edx = logic(cpu, cpu.eax & 0xffff);
                cmp(cpu, cpu.edx, cpu.ecx);
                if cpu.edx != cpu.ecx {
                    return at.call(cpu, mem, 0x16_bbc0, 2);
                }
                cmp(cpu, cpu.eax, u32::MAX);
                push(cpu, mem, cpu.eax)?;
                return at.call(cpu, mem, 0x24_c515, 3);
            }
            finish_index_search(cpu, mem)
        }
        _ => finish_index_search(cpu, mem),
    }
}

fn finish_index_search(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The item of the list in EAX holding the row, or 0.
fn item_for_row(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    frame(cpu, mem)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x14))?;
    let mut links = Links::default();
    while logic(cpu, cpu.eax) != 0 {
        links.visit(cpu.eax.wrapping_add(0x18))?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
        mem.set_u32(local(cpu, -4), cpu.ecx)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x70))?;
        let row = mem.u32(local(cpu, 8))?;
        cmp(cpu, cpu.ecx, row);
        if cpu.ecx == row {
            break;
        }
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x18))?;
    }
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The address of the row EAX in the list's data, or 0.
fn item_datum(_: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let data = mem.u32(cpu.ecx.wrapping_add(0x70))?;
    cmp(cpu, data, 0);
    if data != 0 {
        cmp(cpu, cpu.eax, u32::MAX);
    }
    if data == 0 || cpu.eax == u32::MAX {
        cpu.eax = logic(cpu, 0);
        return mem.ret(cpu, 0);
    }
    cpu.ecx = data;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    let size = mem.u32(cpu.ecx.wrapping_add(0x24))?;
    cpu.eax = imul(cpu, cpu.eax, size);
    let base = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    add_flags(cpu, cpu.eax, base);
    cpu.eax = cpu.eax.wrapping_add(base);
    mem.ret(cpu, 0)
}

fn signal_highlighted(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        frame(cpu, mem)?;
        push(cpu, mem, cpu.ecx)?;
        if logic(cpu, cpu.eax) != 0 {
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x70))?;
            cmp(cpu, cpu.eax, u32::MAX);
            mem.set_u32(local(cpu, -4), cpu.ecx)?;
            mem.set_u32(local(cpu, -4), cpu.eax)?;
            if cpu.eax != u32::MAX {
                cpu.eax = local(cpu, -4);
                push(cpu, mem, cpu.eax)?;
                cpu.eax = mem.u32(local(cpu, 8))?;
                add_flags(cpu, cpu.eax, 0x80);
                cpu.eax = cpu.eax.wrapping_add(0x80);
                return at.call(cpu, mem, 0x24_c7c1, 1);
            }
        }
    }
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Whether the data has a row before the first item's.
fn has_more_up(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.ecx)?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x14))?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = set_low(cpu.ebx, 0);
        logic8(cpu, 0);
        if logic(cpu, cpu.ecx) != 0 {
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x70))?;
            if logic(cpu, cpu.eax) != 0 {
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x70))?;
                cmp(cpu, cpu.ecx, u32::MAX);
                mem.set_u32(cpu.esp.wrapping_add(4), cpu.edx)?;
                if cpu.ecx != u32::MAX {
                    cpu.edx = cpu.ecx;
                    return at.call(cpu, mem, 0x16_bcc0, 1);
                }
                cpu.ebx = set_low(cpu.ebx, 0);
                logic8(cpu, 0);
            }
        }
    } else {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            let found = inc8(cpu, cpu.ebx as u8);
            cpu.ebx = set_low(cpu.ebx, found);
        } else {
            cpu.ebx = set_low(cpu.ebx, 0);
            logic8(cpu, 0);
        }
    }
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Whether the data has a row after the last item's.
fn has_more_down(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.ecx)?;
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x14))?;
        cpu.edx = set_low(cpu.edx, 0);
        logic8(cpu, 0);
        if logic(cpu, cpu.eax) != 0 {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x70))?;
            if logic(cpu, cpu.esi) != 0 {
                let mut links = Links::default();
                loop {
                    links.visit(cpu.eax.wrapping_add(0x18))?;
                    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x18))?;
                    if logic(cpu, cpu.ecx) == 0 {
                        break;
                    }
                    cpu.eax = cpu.ecx;
                }
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x70))?;
                cmp(cpu, cpu.eax, u32::MAX);
                mem.set_u32(cpu.esp.wrapping_add(4), cpu.ecx)?;
                if cpu.eax != u32::MAX {
                    return at.call(cpu, mem, 0x16_bbc0, 1);
                }
                cpu.edx = set_low(cpu.edx, 0);
                logic8(cpu, 0);
            }
            cpu.esi = pop(cpu, mem)?;
        }
    } else {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.edx = set_low(cpu.edx, 1);
        } else {
            cpu.edx = set_low(cpu.edx, 0);
            logic8(cpu, 0);
        }
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.eax = set_low(cpu.eax, cpu.edx as u8);
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The data cursor's next row, wrapping to the first.
fn circular_next(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            if logic(cpu, cpu.esi) == 0 {
                return none_found(cpu, mem);
            }
            cpu.eax = stack(cpu, mem, 0xc)?;
            at.call(cpu, mem, 0x16_bbc0, 1)
        }
        1 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return finish_cursor(cpu, mem);
            }
            cpu.eax = logic(cpu, cpu.eax);
            at.call(cpu, mem, 0x16_bbc0, 2)
        }
        _ => {
            let from = stack(cpu, mem, 0xc)?;
            cmp(cpu, cpu.eax, from);
            if cpu.eax != from {
                return finish_cursor(cpu, mem);
            }
            none_found(cpu, mem)
        }
    }
}

fn none_found(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, u32::MAX);
    finish_cursor(cpu, mem)
}

fn finish_cursor(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// The data cursor's previous row, wrapping to the last.
fn circular_previous(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            logic(cpu, cpu.esi);
            push(cpu, mem, cpu.edi)?;
            if cpu.esi == 0 {
                return last_found(cpu, mem, None);
            }
            cpu.edx = stack(cpu, mem, 0x10)?;
            cpu.eax = cpu.esi;
            at.call(cpu, mem, 0x16_bcc0, 1)
        }
        1 => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                return last_found(cpu, mem, Some(cpu.edi));
            }
            cpu.eax = logic(cpu, cpu.eax);
            at.call(cpu, mem, 0x16_bbc0, 2)
        }
        _ => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.edi = cpu.eax;
                return at.call(cpu, mem, 0x16_bbc0, 2);
            }
            let from = stack(cpu, mem, 0x10)?;
            cmp(cpu, cpu.edi, from);
            let found = (cpu.edi != from).then_some(cpu.edi);
            last_found(cpu, mem, found)
        }
    }
}

/// 24c714.
fn last_found(cpu: &mut CpuAbi, mem: &mut Guest, found: Option<u32>) -> Outcome {
    if found.is_none() {
        cpu.edi = logic(cpu, u32::MAX);
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn linear_next(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step != 0 {
        return finish_cursor(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 8)?;
    if logic(cpu, cpu.esi) == 0 {
        return none_found(cpu, mem);
    }
    cpu.eax = stack(cpu, mem, 0xc)?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return none_found(cpu, mem);
    }
    at.call(cpu, mem, 0x16_bbc0, 1)
}

fn linear_previous(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        cpu.eax = logic(cpu, u32::MAX);
        let data = stack(cpu, mem, 4)?;
        cmp(cpu, data, 0);
        if data != 0 {
            cpu.edx = stack(cpu, mem, 8)?;
            cmp(cpu, cpu.edx, cpu.eax);
            if cpu.edx != cpu.eax {
                cpu.eax = data;
                return at.call(cpu, mem, 0x16_bcc0, 1);
            }
        }
    }
    mem.ret(cpu, 8)
}

/// Sets the text of the item's `[ebp+0xc]`-th text widget from the table in
/// EDI, keyed by the row's short name.
fn format_text_item(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.ecx;
            logic(cpu, cpu.esi);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            mem.set_u8(local(cpu, -1), 0)?;
            if cpu.esi == 0 {
                return finish_format(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push_memory(cpu, mem, local(cpu, 0xc))?;
            at.call(cpu, mem, 0x22_ee17, 1)
        }
        1 => {
            cpu.ebx = cpu.eax;
            if logic(cpu, cpu.ebx) == 0 {
                return finish_text_item(cpu, mem);
            }
            cpu.ecx = mem.u32(local(cpu, 8))?;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x70))?;
            at.call(cpu, mem, 0x16_bae0, 2)
        }
        2 => {
            if logic(cpu, cpu.eax) == 0 {
                return finish_text_item(cpu, mem);
            }
            cpu.ecx = set_word(cpu.ecx, read_word(mem, cpu.eax.wrapping_add(2))?);
            cpu.eax = logic(cpu, 0);
            let count = mem.u32(local(cpu, 0x10))?;
            cmp(cpu, count, 0);
            if count as i32 <= 0 {
                return finish_text_item(cpu, mem);
            }
            loop {
                let key = read_word(mem, cpu.edi.wrapping_add(cpu.eax.wrapping_mul(8)))?;
                sub_flags(cpu, key.into(), cpu.ecx & 0xffff, 16);
                if key == cpu.ecx as u16 {
                    break;
                }
                cpu.eax = inc(cpu, cpu.eax);
                cmp(cpu, cpu.eax, count);
                if cpu.eax as i32 >= count as i32 {
                    return finish_text_item(cpu, mem);
                }
            }
            let row = cpu.edi.wrapping_add(cpu.eax.wrapping_mul(8));
            push_memory(cpu, mem, row.wrapping_add(4))?;
            cpu.edi = cpu.ebx;
            at.call(cpu, mem, SET_TEXT_ID, 3)
        }
        _ => {
            mem.set_u8(local(cpu, -1), 1)?;
            finish_text_item(cpu, mem)
        }
    }
}

/// 24c7b7.
fn finish_text_item(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = pop(cpu, mem)?;
    finish_format(cpu, mem)
}

fn finish_format(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, mem.u8(local(cpu, -1))?);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn construct_button(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push_memory(cpu, mem, cpu.esp.wrapping_add(0xc))?;
            cpu.esi = cpu.eax;
            push(cpu, mem, 3)?;
            cpu.eax = pop(cpu, mem)?;
            at.call(cpu, mem, 0x22_e27b, 1)
        }
        1 => {
            cpu.ecx = cpu.esi.wrapping_add(0x70);
            mem.set_u32(cpu.esi, 0x45_a628)?;
            at.call(cpu, mem, 0x22_f4fa, 2)
        }
        _ => {
            cpu.eax = set_word(cpu.eax, read_word(mem, cpu.esp.wrapping_add(8))?);
            clear_dword(cpu, mem, cpu.esi.wrapping_add(0xf4))?;
            mem.write(cpu.esi.wrapping_add(0xf8), (cpu.eax as u16).to_le_bytes())?;
            clear_dword(cpu, mem, cpu.esi.wrapping_add(0xfc))?;
            cpu.eax = cpu.esi;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 8)
        }
    }
}

/// The button's definition block in its pane, or 0.
fn button_definition(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.edi)?;
            cpu.edx = cpu.esi;
            cpu.edi = logic(cpu, 0);
            return at.call(cpu, mem, 0x22_eeee, 1);
        }
        1 => {
            if logic(cpu, cpu.eax) != 0 {
                return at.call(cpu, mem, 0x22_f8c7, 2);
            }
        }
        _ => {
            if logic(cpu, cpu.eax) != 0 {
                let index = read_word(mem, cpu.esi.wrapping_add(0xf8))?;
                cpu.ecx = set_word(cpu.ecx, index);
                logic16(cpu, index);
                if (index as i16) >= 0 {
                    cpu.ecx = index as i16 as u32;
                    let count = mem.u32(cpu.eax.wrapping_add(4))?;
                    cmp(cpu, cpu.ecx, count);
                    if (cpu.ecx as i32) < count as i32 {
                        cpu.ecx = imul(cpu, cpu.ecx, 0x3c);
                        let base = mem.u32(cpu.eax.wrapping_add(8))?;
                        add_flags(cpu, cpu.ecx, base);
                        cpu.ecx = cpu.ecx.wrapping_add(base);
                        cpu.edi = cpu.ecx;
                    }
                }
            }
        }
    }
    cpu.eax = cpu.edi;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Copies the button definition's placement, flags and text into the widget.
fn setup_button(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x218);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 8))?;
            push(cpu, mem, cpu.edi)?;
            at.call(cpu, mem, 0x25_3cc8, 1)
        }
        1 => {
            load_ss(cpu, mem, 0, 0x45_dbc0)?;
            clear_dword(cpu, mem, local(cpu, -8))?;
            clear_word(cpu, mem, local(cpu, -0x218))?;
            cpu.edi = logic(cpu, 0);
            cpu.ebx = cpu.eax;
            cpu.edi = inc(cpu, cpu.edi);
            logic(cpu, cpu.ebx);
            mem.set_u32(local(cpu, -4), 2)?;
            for offset in [-0x18, -0x14, -0x10] {
                store_ss(cpu, mem, 0, local(cpu, offset))?;
            }
            if cpu.ebx == 0 {
                return button_text(at, cpu, mem);
            }
            cpu.edx = cpu.esi;
            at.call(cpu, mem, 0x22_eeee, 2)
        }
        2 => {
            mem.set_u32(local(cpu, -0xc), cpu.eax)?;
            cpu.eax = mem.u32(cpu.ebx)?;
            if test8(cpu, cpu.eax, 1) {
                clear_dword(cpu, mem, local(cpu, -4))?;
            } else {
                cpu.ecx = set_low(cpu.ecx, cpu.eax as u8 & 2);
                logic8(cpu, cpu.ecx);
                sub_flags(cpu, 0, cpu.ecx & 0xff, 8);
                cpu.ecx = set_low(cpu.ecx, (cpu.ecx as u8).wrapping_neg());
                cpu.ecx = borrow(cpu);
                cpu.ecx = inc(cpu, cpu.ecx);
                cpu.ecx = inc(cpu, cpu.ecx);
                mem.set_u32(local(cpu, -4), cpu.ecx)?;
            }
            if test8(cpu, cpu.eax, 4) {
                mem.set_u32(local(cpu, -8), cpu.edi)?;
            }
            let flags = mem.u8(cpu.ebx.wrapping_add(0x38))?;
            logic8(cpu, u32::from(flags & 1));
            cpu.eax = cpu.esi.wrapping_add(0xf4);
            let value = mem.u32(cpu.eax)?;
            let value = if flags & 1 != 0 {
                value | cpu.edi
            } else {
                value & !1
            };
            mem.set_u32(cpu.eax, value)?;
            logic(cpu, value);
            let flags = mem.u8(cpu.ebx.wrapping_add(0x38))?;
            logic8(cpu, u32::from(flags & 2));
            let value = mem.u32(cpu.eax)?;
            let value = if flags & 2 != 0 {
                value | 2
            } else {
                value & !2
            };
            mem.set_u32(cpu.eax, value)?;
            logic(cpu, value);
            for (from, to) in [(0x1c, 0x20), (0x20, 0x24)] {
                cpu.eax = mem.u32(cpu.ebx.wrapping_add(from))?;
                mem.set_u32(cpu.esi.wrapping_add(to), cpu.eax)?;
            }
            cpu.eax = set_word(cpu.eax, read_word(mem, cpu.ebx.wrapping_add(4))?);
            let animation = dec16(cpu, cpu.eax as u16);
            cpu.eax = set_word(cpu.eax, animation);
            mem.write(cpu.esi.wrapping_add(0x68), animation.to_le_bytes())?;
            cpu.eax = set_word(cpu.eax, read_word(mem, cpu.ebx.wrapping_add(0x34))?);
            mem.write(cpu.esi.wrapping_add(0x6a), (cpu.eax as u16).to_le_bytes())?;
            cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x30))?;
            cpu.eax = mem.u32(local(cpu, -0xc))?;
            cpu.esi = local(cpu, -0x218);
            at.call(cpu, mem, 0x23_0134, 3)
        }
        3 => {
            cpu.eax = mem.u32(local(cpu, -0xc))?;
            cpu.esi = cpu.ebx.wrapping_add(0x10);
            cpu.edi = local(cpu, -0x18);
            for _ in 0..3 {
                movsd(cpu, mem)?;
            }
            cpu.edi = read_word(mem, cpu.ebx.wrapping_add(0xa))? as i16 as u32;
            at.call(cpu, mem, 0x22_f8c7, 4)
        }
        4 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.ecx = mem.u32(local(cpu, 8))?;
                let index = read_word(mem, cpu.ecx.wrapping_add(0xf8))?;
                cpu.ecx = set_word(cpu.ecx, index);
                logic16(cpu, index);
                if (index as i16) >= 0 {
                    cpu.edx = index as i16 as u32;
                    let count = mem.u32(cpu.eax.wrapping_add(4))?;
                    cmp(cpu, cpu.edx, count);
                    if (cpu.edx as i32) < count as i32 {
                        cpu.eax = mem.u32(local(cpu, 8))?;
                        mem.write(cpu.eax.wrapping_add(0xa), index.to_le_bytes())?;
                    }
                }
            }
            button_text(at, cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

/// 253dff.
fn button_text(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = mem.u32(local(cpu, 8))?;
    push(cpu, mem, u32::MAX)?;
    push_memory(cpu, mem, local(cpu, -4))?;
    cpu.eax = local(cpu, -0x18);
    push(cpu, mem, u32::MAX)?;
    push_memory(cpu, mem, local(cpu, -8))?;
    cpu.ebx = cpu.esi.wrapping_add(0x70);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.edi)?;
    cpu.eax = local(cpu, -0x218);
    push(cpu, mem, cpu.eax)?;
    at.call(cpu, mem, 0x22_cd0a, 5)
}

/// Gives the button's text the color of its focus state, then updates it.
fn update_button(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = cpu.ebx;
            at.call(cpu, mem, 0x22_ed7a, 1)
        }
        1 => {
            if zero8(cpu, cpu.eax) {
                cpu.esi = cpu.ebx;
                at.call(cpu, mem, 0x25_3cc8, 3)
            } else {
                at.call(cpu, mem, 0x14_8350, 2)
            }
        }
        2 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.esi = cpu.eax.wrapping_add(0x16c);
                copy_color(at, cpu, mem)
            } else {
                load_ss(cpu, mem, 0, 0x45_dbc0)?;
                store_ss(cpu, mem, 0, local(cpu, -0xc))?;
                cpu.xmm[0] = [0; 16];
                fill_color(at, cpu, mem)
            }
        }
        3 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.esi = cpu.eax.wrapping_add(0x10);
                copy_color(at, cpu, mem)
            } else {
                load_ss(cpu, mem, 0, 0x45_dbc0)?;
                store_ss(cpu, mem, 0, local(cpu, -0xc))?;
                fill_color(at, cpu, mem)
            }
        }
        4 => {
            cpu.edi = cpu.eax;
            add_flags(cpu, cpu.edi, 8);
            cpu.edi = cpu.edi.wrapping_add(8);
            cpu.esi = local(cpu, -0xc);
            movsd(cpu, mem)?;
            movsd(cpu, mem)?;
            cpu.ecx = cpu.ebx;
            movsd(cpu, mem)?;
            at.call(cpu, mem, 0x22_e391, 5)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// 253e80.
fn fill_color(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    store_ss(cpu, mem, 0, local(cpu, -4))?;
    store_ss(cpu, mem, 0, local(cpu, -8))?;
    text_widget(at, cpu, mem)
}

/// 253e49.
fn copy_color(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = local(cpu, -0xc);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    text_widget(at, cpu, mem)
}

/// 253e8a.
fn text_widget(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx)?;
    cpu.ecx = cpu.ebx;
    at.virtual_eax(cpu, mem, 0x3c, 4)
}

fn intro_delay(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if at.step == 0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        return at.call(cpu, mem, 0x25_3cc8, 1);
    }
    logic(cpu, cpu.eax);
    cpu.esi = pop(cpu, mem)?;
    if cpu.eax != 0 {
        cpu.eax = read_word(mem, cpu.eax.wrapping_add(6))? as i16 as u32;
    } else {
        cpu.eax = logic(cpu, 0);
    }
    mem.ret(cpu, 0)
}

/// The button's event: A presses it; left and right step it when allowed.
fn button_event(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            cpu.eax = mem.u32(cpu.esi)?;
            cmp(cpu, cpu.eax, 5);
            if cpu.eax == 5 {
                cpu.edx = mem.u32(cpu.esi.wrapping_add(8))?;
                let mut press = logic(cpu, cpu.edx) == 0;
                if !press {
                    cmp(cpu, cpu.edx, 0xc);
                    press = cpu.edx == 0xc;
                }
                if press {
                    cpu.eax = cpu.ecx.wrapping_add(0xf8);
                    push(cpu, mem, cpu.eax)?;
                    cpu.eax = cpu.esp.wrapping_add(0xc);
                    push(cpu, mem, cpu.eax)?;
                    cpu.eax = cpu.ecx.wrapping_add(0xfc);
                    return at.call(cpu, mem, 0x24_c7e4, 1);
                }
            }
            // 25411c
            cmp(cpu, cpu.eax, 3);
            if cpu.eax == 3 {
                if bit(cpu, mem, cpu.ecx.wrapping_add(0xf4), 1)? {
                    return pass_on(at, cpu, mem);
                }
                return step_back(at, cpu, mem);
            }
            cmp(cpu, cpu.eax, 1);
            if cpu.eax == 1 {
                if bit(cpu, mem, cpu.ecx.wrapping_add(0xf4), cpu.eax as u8)? {
                    return pass_on(at, cpu, mem);
                }
                return step_forward(at, cpu, mem);
            }
            cmp(cpu, cpu.eax, 4);
            if cpu.eax == 4 {
                if bit(cpu, mem, cpu.ecx.wrapping_add(0xf4), 2)? {
                    return pass_on(at, cpu, mem);
                }
                return step_back(at, cpu, mem);
            }
            cmp(cpu, cpu.eax, 2);
            if cpu.eax != 2 || bit(cpu, mem, cpu.ecx.wrapping_add(0xf4), cpu.eax as u8)? {
                return pass_on(at, cpu, mem);
            }
            step_forward(at, cpu, mem)
        }
        1 => {
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            at.call(cpu, mem, 0x23_6299, 3)
        }
        2 | 4 => {
            cpu.eax = logic(cpu, 0);
            at.call(cpu, mem, 0x23_6299, 3)
        }
        3 => take_event(cpu, mem),
        _ => finish_cursor_event(cpu, mem),
    }
}

/// 254145 calls the method at vtable offset 0x20.
fn step_back(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ecx)?;
    at.virtual_eax(cpu, mem, 0x20, 2)
}

/// 254160: `call [vtable + 0x24]`.
fn step_forward(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ecx)?;
    at.virtual_eax(cpu, mem, 0x24, 4)
}

/// 254169.
fn pass_on(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    at.call(cpu, mem, 0x22_ec73, 5)
}

/// 254151.
fn take_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, 1);
    finish_cursor_event(cpu, mem)
}

fn finish_cursor_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// 1 when the button's second bitmap sprite shows focus, else 0.
fn sprite_index(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = cpu.ecx;
            at.call(cpu, mem, 0x25_3cc8, 1)
        }
        1 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x28))?;
                cmp(cpu, cpu.eax, u32::MAX);
                if cpu.eax != u32::MAX {
                    cpu.ecx = mem.u32(TAGS)?;
                    let table = cpu.ecx;
                    cpu.eax = tag_data(mem, cpu, table)?;
                    cpu.edi = mem.u32(cpu.eax.wrapping_add(0x44))?;
                    return at.call(cpu, mem, 0x22_ed7a, 2);
                }
            }
            cpu.eax = logic(cpu, 0);
            finish_two(cpu, mem)
        }
        _ => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = logic(cpu, 0);
                cpu.eax = inc(cpu, cpu.eax);
                cmp(cpu, cpu.edi, cpu.eax);
                if cpu.edi as i32 > cpu.eax as i32 {
                    return finish_two(cpu, mem);
                }
            }
            cpu.eax = logic(cpu, 0);
            finish_two(cpu, mem)
        }
    }
}

/// Puts the string `[ebp+8]` of the screen's list into the text widget in EDI.
fn set_string_from_id(at: At, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match at.step {
        0 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x200);
            cpu.edx = cpu.edi;
            at.call(cpu, mem, 0x22_eeee, 1)
        }
        1 => {
            if logic(cpu, cpu.eax) == 0 {
                leave(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            cpu.ecx = mem.u32(local(cpu, 8))?;
            clear_word(cpu, mem, local(cpu, -0x200))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = local(cpu, -0x200);
            at.call(cpu, mem, 0x23_0134, 2)
        }
        2 => {
            cpu.eax = mem.u32(cpu.edi)?;
            cpu.ecx = cpu.edi;
            at.virtual_eax(cpu, mem, 0x3c, 3)
        }
        3 => {
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = local(cpu, -0x200);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = cpu.eax;
            at.virtual_edx(cpu, mem, 4, 4)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// A byte logic result, sign from bit 7.
fn logic8(cpu: &mut CpuAbi, value: u32) {
    logic_flags(cpu, value as u8 as i8 as u32);
}

fn logic16(cpu: &mut CpuAbi, value: u16) {
    logic_flags(cpu, value as i16 as u32);
}

/// `test r8, r8` of the low byte: whether it is zero.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic8(cpu, value);
    value as u8 == 0
}

/// `test r8, mask`: whether any bit of the mask is set.
fn test8(cpu: &mut CpuAbi, value: u32, mask: u8) -> bool {
    let both = value as u8 & mask;
    logic8(cpu, both.into());
    both != 0
}

/// `test byte ptr [at], mask`.
fn bit(cpu: &mut CpuAbi, mem: &Guest, at: u32, mask: u8) -> Result<bool, GuestFault> {
    let value = mem.u8(at)?;
    Ok(test8(cpu, value.into(), mask))
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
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

/// `and word ptr [at], 0`.
fn clear_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    read_word(mem, at)?;
    mem.write(at, [0; 2])?;
    logic_flags(cpu, 0);
    Ok(())
}

/// `and dword ptr [at], 0` reads before writing and commits flags last.
fn clear_dword(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    mem.u32(at)?;
    mem.set_u32(at, 0)?;
    logic_flags(cpu, 0);
    Ok(())
}

/// `or dword ptr [at], value`.
fn or_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    let result = mem.u32(at)? | value;
    mem.set_u32(at, result)?;
    logic_flags(cpu, result);
    Ok(())
}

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

/// `inc`/`dec`: every status flag but CF, which keeps its value.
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

fn inc8(cpu: &mut CpuAbi, a: u8) -> u8 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a.into(), result.into(), 1 << 7, a == 0x7f);
    result
}

fn dec16(cpu: &mut CpuAbi, a: u16) -> u16 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a.into(), result.into(), 1 << 15, a == 0x8000);
    result
}

/// `add r16, r16`.
fn add16_value(cpu: &mut CpuAbi, a: u16, b: u16) -> u16 {
    let (result, carry) = a.overflowing_add(b);
    let overflow = !(a ^ b) & (a ^ result) & 0x8000 != 0;
    let flags = result_flags(result.into(), 1 << 15)
        | (u32::from(a ^ b ^ result) & AF)
        | u32::from(carry) * CF
        | u32::from(overflow) * OF;
    set_flags(cpu, STATUS, flags, STATUS);
    result
}

/// `add word ptr [at], value`.
fn add16(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    let old = read_word(mem, at)?;
    mem.write(at, old.wrapping_add(value).to_le_bytes())?;
    add16_value(cpu, old, value);
    Ok(())
}

/// `neg r`.
fn neg(cpu: &mut CpuAbi, value: u32) -> u32 {
    sub_flags(cpu, 0, value, 32);
    value.wrapping_neg()
}

/// `sbb r, r`.
fn borrow(cpu: &mut CpuAbi) -> u32 {
    let carry = cpu.eflags & CF;
    sub_flags(cpu, 0, carry, 32);
    0u32.wrapping_sub(carry)
}

/// `imul r, r/imm`: CF and OF say whether the signed product was cut; the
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

/// `shr r, count` by 2 to 31: OF and AF are undefined, and zero.
fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a >> count;
    let carry = (a >> (count - 1)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
    result
}

/// `movsd`: one dword from `[esi]` to `[edi]`, stepping by the direction
/// flag.
fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    let step = if cpu.eflags & (1 << 10) != 0 {
        4_u32.wrapping_neg()
    } else {
        4
    };
    cpu.esi = cpu.esi.wrapping_add(step);
    cpu.edi = cpu.edi.wrapping_add(step);
    Ok(())
}

/// A `movss` load clears the upper lanes.
fn load_ss(cpu: &mut CpuAbi, mem: &Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(at)?).to_le_bytes();
    Ok(())
}

fn store_ss(cpu: &CpuAbi, mem: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    mem.set_u32(at, u128::from_le_bytes(cpu.xmm[register]) as u32)
}

/// `push dword ptr [at]`.
fn push_memory(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let value = mem.u32(at)?;
    push(cpu, mem, value)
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

/// Runs the body holding `pc`, its entry or one of its continuations.
fn run(site: &'static Site, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let step = site
        .resumes
        .iter()
        .position(|&r| r == pc)
        .map_or(0, |i| i + 1);
    (site.run)(At { site, step }, cpu, mem)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown widget control method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate widget control method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected widget control method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = run(site, entry, cpu, &mut ctx.memory())?;
            Ok(crate::callback_abi::finish_simd(cpu, ctx, transfer))
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(site, pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
