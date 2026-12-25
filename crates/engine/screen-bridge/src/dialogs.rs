//! The error, saved game, campaign options and multiple choice dialogs: their
//! openers, loaders, constructors and small handlers. Calls stay guest calls.
//! See docs/recompiler/emit/lift-pruning.md.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, add_flags, byte, call, dec, inc_flags, leave, logic_flags, pop_at, push_at, read, ret,
    set_al, set_byte, set_word, site, stack, sub_flags, word, write, zero,
};

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;

const BIND_LOADER: u32 = 0x14_9f49;
const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const COPY_REQUEST: u32 = 0x23_661f;
const SET_ERROR: u32 = 0x19_b72a;
const FOCUS_ITEM: u32 = 0x23_0154;
const OPEN_OK_CANCEL: u32 = 0x19_b5af;
const DIALOG_CTOR: u32 = 0x22_f5ca;
const ERROR_CTOR: u32 = 0x19_b62e;
const OK_CTOR: u32 = 0x19_b83c;
const CONFIRM_CTOR: u32 = 0x19_bba8;
const ERROR_LIST_CTOR: u32 = 0x19_b9ac;
const BASE_EVENT: u32 = 0x19_b70b;
const ERROR_SELECTED: u32 = 0x19_bb1e;
const DISPOSE_LIST: u32 = 0x19_b8b1;
const DIALOG_DTOR: u32 = 0x14_73d0;
const CLOSE_SCREEN: u32 = 0x22_e957;
const LIST_OWNER: u32 = 0x22_eeee;
const FIND_CHILD: u32 = 0x22_edb8;
const SET_TEXT: u32 = 0x25_3b1a;
const UPDATE_WIDGET: u32 = 0x22_e391;
const POST_INITIALIZE: u32 = 0x22_f672;
const SAVE_SETUP: u32 = 0x2a_cba0;
const SAVE_CTOR: u32 = 0x2a_caf3;
const CAMPAIGN_BASE_CTOR: u32 = 0x23_0451;
const CAMPAIGN_DATA: u32 = 0x2c_4ea0;
const COOP_CTOR: u32 = 0x2b_13b3;
const DIFFICULTY_CTOR: u32 = 0x2b_14a3;
const HIGHLIGHTED: u32 = 0x2b_18b7;
const CHOICE_CTOR: u32 = 0x2b_8b71;
const SET_CHOICES: u32 = 0x2b_8bd6;
const FILL_CHOICES: u32 = 0x2b_8d50;
const LIST_CTOR: u32 = 0x24_bb00;
const BUILD_ITEMS: u32 = 0x2_0670;
const ADD_HANDLER: u32 = 0x22_f4cd;
const NEW_DATUMS: u32 = 0x1a_480d;
const DATUMS_VALID: u32 = 0x16_b790;
const NEW_DATUM: u32 = 0x16_b840;
const LIST_ITEM_CTOR: u32 = 0x24_abae;

/// Every callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 51] = [
    (BIND_LOADER, 16),
    (ALLOCATE, 4),
    (SHOW_SCREEN, 0),
    (COPY_REQUEST, 4),
    (SET_ERROR, 4),
    (FOCUS_ITEM, 0),
    (OPEN_OK_CANCEL, 28),
    (DIALOG_CTOR, 16),
    (ERROR_CTOR, 16),
    (OK_CTOR, 12),
    (CONFIRM_CTOR, 12),
    (ERROR_LIST_CTOR, 4),
    (BASE_EVENT, 4),
    (ERROR_SELECTED, 8),
    (DISPOSE_LIST, 0),
    (DIALOG_DTOR, 0),
    (CLOSE_SCREEN, 4),
    (LIST_OWNER, 0),
    (FIND_CHILD, 12),
    (SET_TEXT, 4),
    (UPDATE_WIDGET, 0),
    (POST_INITIALIZE, 0),
    (SAVE_SETUP, 12),
    (SAVE_CTOR, 12),
    (CAMPAIGN_BASE_CTOR, 20),
    (CAMPAIGN_DATA, 8),
    (COOP_CTOR, 16),
    (DIFFICULTY_CTOR, 12),
    (HIGHLIGHTED, 0),
    (CHOICE_CTOR, 12),
    (SET_CHOICES, 8),
    (FILL_CHOICES, 8),
    (LIST_CTOR, 4),
    (BUILD_ITEMS, 16),
    (ADD_HANDLER, 0),
    (NEW_DATUMS, 8),
    (DATUMS_VALID, 0),
    (NEW_DATUM, 0),
    (0x25_3c8b, 8),
    (0x22_f0a5, 0),
    (0x22_e34b, 0),
    (0x22_f092, 0),
    (0x14_80ff, 0),
    (0x22_f8df, 0),
    (0x22_e315, 0),
    (0x24_c591, 4),
    (0x24_bbd0, 0),
    (0x12_0d50, 0),
    (0x16_bae0, 0),
    (0x24_c447, 0),
    (0x24_c75c, 12),
];

/// The list item constructor, handed to the item builder.
pub(crate) const REFERENCES: [u32; 1] = [LIST_ITEM_CTOR];

// In address order.
pub(crate) const SITES: [Site; 42] = [
    site(
        0x19_b527,
        105,
        0x1a6c7d1ff60b20b2,
        open_ok,
        &[0x19_b54d, 0x19_b553, 0x19_b565, 0x19_b56f],
    ),
    site(
        0x19_b590,
        31,
        0x0ae57afc36f5e504,
        open_confirmation,
        &[0x19_b5ab],
    ),
    site(
        0x19_b5af,
        127,
        0x68f5a82943ec32e0,
        open_ok_cancel,
        &[0x19_b5d5, 0x19_b5db, 0x19_b5ee, 0x19_b5f8, 0x19_b627],
    ),
    site(
        0x19_b62e,
        84,
        0x28e274eaee79c09d,
        error_screen,
        &[0x19_b646],
    ),
    site(0x19_b70b, 31, 0x3462656a16c61c0c, error_event, &[]),
    site(
        0x19_b7f8,
        68,
        0x45b9899556292f18,
        load_ok,
        &[0x19_b804, 0x19_b821, 0x19_b835],
    ),
    site(
        0x19_b83c,
        89,
        0x7604578b302fb167,
        ok_screen,
        &[0x19_b852, 0x19_b86a],
    ),
    site(
        0x19_b8b1,
        31,
        0xdbdb32558d98db54,
        dispose_list,
        &[0x19_b8bc],
    ),
    site(
        0x19_b8d0,
        41,
        0x108a0bf3b58ea6ed,
        dispose_ok,
        &[0x19_b8e5, 0x19_b8f0, 0x19_b8f7],
    ),
    site(
        0x19_b97a,
        45,
        0xd36677895b33fdb8,
        ok_chosen,
        &[0x19_b992, 0x19_b9a3],
    ),
    site(
        0x19_bb1e,
        72,
        0xb2a21aee02f18b95,
        error_chosen,
        &[0x19_bb4a, 0x19_bb55, 0x19_bb62],
    ),
    site(
        0x19_bb66,
        66,
        0xf1de35f97d75ffe0,
        load_confirm,
        &[0x19_bb72, 0x19_bb8e, 0x19_bba1],
    ),
    site(
        0x19_bba8,
        49,
        0x660dc9736648939a,
        confirm_screen,
        &[0x19_bbbe, 0x19_bbd3],
    ),
    site(
        0x19_bc0c,
        84,
        0x10cd4ac0d51ce73e,
        initialize_confirm,
        &[0x19_bc1f, 0x19_bc52, 0x19_bc59],
    ),
    site(
        0x19_bc60,
        46,
        0x373d652fe3ae038e,
        post_initialize,
        &[0x19_bc86],
    ),
    site(
        0x19_bc8e,
        63,
        0xfbb9df2fb3e86293,
        confirm_event,
        &[0x19_bcbf, 0x19_bcc9],
    ),
    site(
        0x2a_cab4,
        63,
        0xcb5fa27b0067cc4f,
        open_save,
        &[0x2a_cad8, 0x2a_cae7, 0x2a_caef],
    ),
    site(0x2a_caf3, 85, 0x96f74bf39000cc8c, save_screen, &[0x2a_cb0c]),
    site(
        0x2a_cb64,
        60,
        0xebd7d8ecd20a138e,
        load_save,
        &[0x2a_cb70, 0x2a_cb8a, 0x2a_cb99],
    ),
    site(0x2a_cba0, 39, 0x9039771ace5f68b8, setup_save, &[]),
    site(0x2a_cc8c, 16, 0x2f1801acc6b58b8c, save_event, &[]),
    site(
        0x2a_cc9c,
        43,
        0x3aec09f7520080a7,
        dispose_save,
        &[0x2a_ccc0, 0x2a_ccc5],
    ),
    site(
        0x2b_130a,
        99,
        0x8122dac006435bb6,
        load_solo,
        &[0x2b_1317, 0x2b_133e, 0x2b_1352, 0x2b_1365],
    ),
    site(
        0x2b_136d,
        70,
        0x6b986626b8711d74,
        load_coop,
        &[0x2b_1379, 0x2b_1398, 0x2b_13ac],
    ),
    site(
        0x2b_13b3,
        55,
        0x9f322b821a5e8fa0,
        campaign_screen,
        &[0x2b_13d0, 0x2b_13e3],
    ),
    site(0x2b_13ea, 20, 0xea329dc19d946b34, campaign_loader, &[]),
    site(
        0x2b_1467,
        60,
        0x4fdedd72429be10a,
        load_difficulty,
        &[0x2b_1473, 0x2b_148d, 0x2b_149c],
    ),
    site(
        0x2b_14a3,
        51,
        0xef3fa572b007e74d,
        difficulty_screen,
        &[0x2b_14bc],
    ),
    site(0x2b_160c, 7, 0xa5193b64fc702e9d, campaign_count, &[]),
    site(
        0x2b_1613,
        90,
        0x010af1cd4e3b9be5,
        format_campaign_item,
        &[0x2b_1669],
    ),
    site(
        0x2b_1845,
        41,
        0x60911744a2ef0e65,
        dispose_campaign,
        &[0x2b_184d, 0x2b_186b],
    ),
    site(
        0x2b_18b7,
        30,
        0xc1ebb943e8b6f8e2,
        highlighted_option,
        &[0x2b_18bf, 0x2b_18c7],
    ),
    site(
        0x2b_18d5,
        109,
        0x657dcdf7daf8fe7b,
        update_difficulty,
        &[0x2b_18e4, 0x2b_18f3, 0x2b_1938],
    ),
    site(0x2b_8b1a, 19, 0xa2ee44b9f8f0aee4, choice_count, &[]),
    site(
        0x2b_8b2d,
        62,
        0x9b4ee36608f09984,
        load_choice,
        &[0x2b_8b39, 0x2b_8b55, 0x2b_8b64],
    ),
    site(
        0x2b_8bad,
        41,
        0x66bd03cb258b48c1,
        choice_post_initialize,
        &[0x2b_8bbb, 0x2b_8bcd],
    ),
    site(0x2b_8bd6, 26, 0xb84d4c1cc3ec1837, set_choices, &[0x2b_8bec]),
    site(
        0x2b_8c05,
        76,
        0x3ee91a9dfc129664,
        open_choice,
        &[0x2b_8c2a, 0x2b_8c30, 0x2b_8c4d],
    ),
    site(
        0x2b_8c51,
        96,
        0xe113f980ad9513f3,
        choice_list,
        &[0x2b_8c5c, 0x2b_8c7a, 0x2b_8cac],
    ),
    site(
        0x2b_8ccf,
        56,
        0x3a1ad3f4723dba11,
        format_choice,
        &[0x2b_8ce4, 0x2b_8d02],
    ),
    site(
        0x2b_8d07,
        73,
        0xd321ff16c2aeca23,
        choice_chosen,
        &[0x2b_8d38, 0x2b_8d45, 0x2b_8d4c],
    ),
    site(
        0x2b_8d50,
        80,
        0x1ee3356d19140790,
        fill_choices,
        &[0x2b_8d61, 0x2b_8d69, 0x2b_8d79],
    ),
];

fn test_al(cpu: &mut CpuAbi) -> bool {
    logic_flags(cpu, cpu.eax as u8 as i8 as u32);
    cpu.eax as u8 != 0
}

/// `push dword ptr [address]`.
fn push_from(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, address: u32) -> Fault {
    let value = read(cpu, mem, pc, address)?;
    push_at(cpu, mem, pc, value)
}

fn jump(cpu: &mut CpuAbi, pc: u32, target: u32) -> Step {
    cpu.eip = pc;
    Ok(TransferAbi::jump(target))
}

/// `push ebp; mov ebp, esp`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Fault {
    push_at(cpu, mem, entry, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

fn unframe(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Step {
    cpu.eip = pc;
    leave(cpu, mem)?;
    ret(cpu, mem, pc + 1, pops)
}

/// The openers' frame: a load request below EBP, its loader slot at `EBP-4`.
fn request_frame(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32, size: u32) -> Fault {
    frame(cpu, mem, entry)?;
    sub_flags(cpu, cpu.esp, size, 32);
    cpu.esp = cpu.esp.wrapping_sub(size);
    write(cpu, mem, entry + 6, cpu.ebp.wrapping_sub(0x14), 0)?;
    logic_flags(cpu, 0);
    Ok(())
}

/// `xor ax, ax`.
fn clear_ax(cpu: &mut CpuAbi) {
    cpu.eax &= !0xffff;
    logic_flags(cpu, 0);
}

/// `0x19b527(channel, error, window, users, ok, update)`.
fn open_ok(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_b54d => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, 0x19_b54f, cpu.eax)?;
            let loader = read(cpu, mem, 0x19_b550, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x19_b550, loader, 0x19_b553)
        }
        0x19_b553 => {
            cpu.ebx = cpu.eax;
            logic_flags(cpu, cpu.ebx);
            if cpu.ebx == 0 {
                cpu.ebx = pop_at(cpu, mem, 0x19_b58b)?;
                return unframe(cpu, mem, 0x19_b58c, 0x18);
            }
            push_at(cpu, mem, 0x19_b559, cpu.esi)?;
            push_from(cpu, mem, 0x19_b55a, cpu.ebp.wrapping_add(0xc))?;
            cpu.esi = cpu.ebp.wrapping_sub(0x40);
            call(cpu, mem, 0x19_b560, COPY_REQUEST, 0x19_b565)
        }
        0x19_b565 => {
            cpu.eax = read(cpu, mem, pc, cpu.ebp.wrapping_add(0xc))?;
            push_at(cpu, mem, 0x19_b568, 0)?;
            call(cpu, mem, 0x19_b56a, SET_ERROR, 0x19_b56f)
        }
        0x19_b56f => {
            for (at, argument, field) in [(0x19_b56f, 0x18, 0xf34), (0x19_b578, 0x1c, 0xe18)] {
                cpu.eax = read(cpu, mem, at, cpu.ebp.wrapping_add(argument))?;
                write(cpu, mem, at + 3, cpu.ebx.wrapping_add(field), cpu.eax)?;
            }
            let window = byte(cpu, mem, 0x19_b581, cpu.ebp.wrapping_sub(0x3a))?;
            set_al(cpu, window);
            set_byte(cpu, mem, 0x19_b584, cpu.ebx.wrapping_add(0xe14), window)?;
            cpu.esi = pop_at(cpu, mem, 0x19_b58a)?;
            cpu.ebx = pop_at(cpu, mem, 0x19_b58b)?;
            unframe(cpu, mem, 0x19_b58c, 0x18)
        }
        _ => {
            request_frame(cpu, mem, 0x19_b527, 0x40)?;
            push_at(cpu, mem, 0x19_b531, cpu.ebx)?;
            push_at(cpu, mem, 0x19_b532, 0x19_b7f8)?;
            push_from(cpu, mem, 0x19_b537, cpu.ebp.wrapping_add(0x10))?;
            cpu.edx = zero(cpu);
            push_from(cpu, mem, 0x19_b53c, cpu.ebp.wrapping_add(8))?;
            clear_ax(cpu);
            push_from(cpu, mem, 0x19_b542, cpu.ebp.wrapping_add(0x14))?;
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            call(cpu, mem, 0x19_b548, BIND_LOADER, 0x19_b54d)
        }
    }
}

/// `0x19b590`: the confirmation dialog, an OK/cancel dialog with no extras.
fn open_confirmation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x19_b5ab {
        cpu.ebp = pop_at(cpu, mem, pc)?;
        return ret(cpu, mem, 0x19_b5ac, 0x14);
    }
    frame(cpu, mem, 0x19_b590)?;
    push_at(cpu, mem, 0x19_b593, 0)?;
    push_at(cpu, mem, 0x19_b595, 0)?;
    for (at, argument) in [
        (0x19_b597, 0x14),
        (0x19_b59a, 0x10),
        (0x19_b59d, 0xc),
        (0x19_b5a0, 0x18),
        (0x19_b5a3, 8),
    ] {
        push_from(cpu, mem, at, cpu.ebp.wrapping_add(argument))?;
    }
    call(cpu, mem, 0x19_b5a6, OPEN_OK_CANCEL, 0x19_b5ab)
}

/// `0x19b5af(channel, error, window, users, ok, cancel, update)`.
fn open_ok_cancel(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_b5d5 => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, 0x19_b5d7, cpu.eax)?;
            let loader = read(cpu, mem, 0x19_b5d8, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x19_b5d8, loader, 0x19_b5db)
        }
        0x19_b5db => {
            cpu.ebx = cpu.eax;
            logic_flags(cpu, cpu.ebx);
            if cpu.ebx == 0 {
                cpu.ebx = pop_at(cpu, mem, 0x19_b629)?;
                return unframe(cpu, mem, 0x19_b62a, 0x1c);
            }
            push_at(cpu, mem, 0x19_b5e1, cpu.esi)?;
            push_at(cpu, mem, 0x19_b5e2, cpu.edi)?;
            push_from(cpu, mem, 0x19_b5e3, cpu.ebp.wrapping_add(0xc))?;
            cpu.esi = cpu.ebp.wrapping_sub(0x40);
            call(cpu, mem, 0x19_b5e9, COPY_REQUEST, 0x19_b5ee)
        }
        0x19_b5ee => {
            cpu.eax = read(cpu, mem, pc, cpu.ebp.wrapping_add(0xc))?;
            push_at(cpu, mem, 0x19_b5f1, 1)?;
            call(cpu, mem, 0x19_b5f3, SET_ERROR, 0x19_b5f8)
        }
        0x19_b5f8 => {
            for (at, argument, field) in [
                (0x19_b5f8, 0x18, 0xfa4),
                (0x19_b601, 0x1c, 0xfa8),
                (0x19_b60a, 0x20, 0xe18),
            ] {
                cpu.eax = read(cpu, mem, at, cpu.ebp.wrapping_add(argument))?;
                write(cpu, mem, at + 3, cpu.ebx.wrapping_add(field), cpu.eax)?;
            }
            let window = byte(cpu, mem, 0x19_b613, cpu.ebp.wrapping_sub(0x3a))?;
            set_al(cpu, window);
            set_byte(cpu, mem, 0x19_b616, cpu.ebx.wrapping_add(0xe14), window)?;
            cpu.edi = word(cpu, mem, 0x19_b61c, cpu.ebp.wrapping_sub(0x24))? as i16 as u32;
            cpu.esi = cpu.ebx;
            call(cpu, mem, 0x19_b622, FOCUS_ITEM, 0x19_b627)
        }
        0x19_b627 => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            cpu.esi = pop_at(cpu, mem, 0x19_b628)?;
            cpu.ebx = pop_at(cpu, mem, 0x19_b629)?;
            unframe(cpu, mem, 0x19_b62a, 0x1c)
        }
        _ => {
            request_frame(cpu, mem, 0x19_b5af, 0x40)?;
            push_at(cpu, mem, 0x19_b5b9, cpu.ebx)?;
            push_at(cpu, mem, 0x19_b5ba, 0x19_bb66)?;
            push_from(cpu, mem, 0x19_b5bf, cpu.ebp.wrapping_add(0x10))?;
            cpu.edx = zero(cpu);
            push_from(cpu, mem, 0x19_b5c4, cpu.ebp.wrapping_add(8))?;
            clear_ax(cpu);
            push_from(cpu, mem, 0x19_b5ca, cpu.ebp.wrapping_add(0x14))?;
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            call(cpu, mem, 0x19_b5d0, BIND_LOADER, 0x19_b5d5)
        }
    }
}

/// Pushes a screen constructor's three stack arguments, each read at
/// `ESP+0x10`, after `push edi`. Retail moves the object register after the
/// first push.
fn forward_arguments(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pcs: [u32; 3],
    after_first: impl FnOnce(&mut CpuAbi),
) -> Fault {
    let value = stack(cpu, mem, pcs[0], 0x10)?;
    push_at(cpu, mem, pcs[0], value)?;
    after_first(cpu);
    for pc in [pcs[1], pcs[2]] {
        let value = stack(cpu, mem, pc, 0x10)?;
        push_at(cpu, mem, pc, value)?;
    }
    Ok(())
}

fn error_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x19_b646 {
        cpu.eax = zero(cpu);
        write(cpu, mem, 0x19_b648, cpu.edi.wrapping_add(0x610), 0)?;
        write(cpu, mem, 0x19_b64e, cpu.edi, 0x45_4640)?;
        for (at, field) in [
            (0x19_b654, 0x614),
            (0x19_b65b, 0x814),
            (0x19_b662, 0xa14),
            (0x19_b669, 0xc14),
        ] {
            set_word(cpu, mem, at, cpu.edi.wrapping_add(field), 0)?;
        }
        write(cpu, mem, 0x19_b670, cpu.edi.wrapping_add(0xe18), 0)?;
        set_byte(cpu, mem, 0x19_b676, cpu.edi.wrapping_add(0xe14), 0)?;
        cpu.eax = cpu.edi;
        cpu.edi = pop_at(cpu, mem, 0x19_b67e)?;
        return ret(cpu, mem, 0x19_b67f, 0x10);
    }
    push_at(cpu, mem, 0x19_b62e, cpu.edi)?;
    let value = stack(cpu, mem, 0x19_b62f, 0x14)?;
    push_at(cpu, mem, 0x19_b62f, value)?;
    cpu.edi = cpu.eax;
    for at in [0x19_b635, 0x19_b639, 0x19_b63d] {
        let value = stack(cpu, mem, at, 0x14)?;
        push_at(cpu, mem, at, value)?;
    }
    call(cpu, mem, 0x19_b641, DIALOG_CTOR, 0x19_b646)
}

/// `0x19b70b(event)`: whether the dialog takes the event.
fn error_event(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 0x19_b70b, 4)?;
    cpu.eax &= !0xff;
    logic_flags(cpu, 0);
    let kind = read(cpu, mem, 0x19_b711, cpu.ecx)?;
    sub_flags(cpu, kind, 5, 32);
    if kind == 5 {
        cpu.ecx = read(cpu, mem, 0x19_b716, cpu.ecx.wrapping_add(8))?;
        let mut taken = false;
        for decrements in [1, 2] {
            for _ in 0..decrements {
                cpu.ecx = dec(cpu, cpu.ecx);
            }
            if cpu.ecx == 0 {
                taken = true;
                break;
            }
        }
        if !taken {
            sub_flags(cpu, cpu.ecx, 0xa, 32);
            cpu.ecx = cpu.ecx.wrapping_sub(0xa);
            taken = cpu.ecx == 0;
        }
        if taken {
            set_al(cpu, 1);
        }
    }
    ret(cpu, mem, 0x19_b727, 4)
}

/// What a loader does with the allocation before the constructor's pushes.
#[derive(Clone, Copy, PartialEq)]
enum Object {
    Eax,
    Edi,
    Esi,
    Coop,
}

/// A loader: allocate, construct from the load request, show.
struct Loader {
    entry: u32,
    size: u32,
    constructor: u32,
    object: Object,
    /// Whether it skips showing a screen it did not allocate.
    checked: bool,
    allocated: u32,
    constructed: u32,
    shown: u32,
}

impl Loader {
    fn run(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        if pc == self.entry {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, pc + 1, cpu.edi)?;
            push_at(cpu, mem, pc + 2, self.size)?;
            return call(cpu, mem, self.allocated - 5, ALLOCATE, self.allocated);
        }
        if pc == self.shown {
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, pc + 2)?;
            cpu.ebx = pop_at(cpu, mem, pc + 3)?;
            return ret(cpu, mem, pc + 4, 4);
        }
        if pc == self.allocated {
            logic_flags(cpu, cpu.eax);
            cpu.ebx = stack(cpu, mem, pc + 2, 0xc)?;
            if cpu.eax != 0 {
                return self.construct(cpu, mem);
            }
            cpu.edi = zero(cpu);
        } else {
            cpu.edi = cpu.eax;
            if self.object == Object::Esi || self.object == Object::Coop {
                cpu.esi = pop_at(cpu, mem, pc + 2)?;
            }
        }
        if self.checked {
            logic_flags(cpu, cpu.edi);
            if cpu.edi == 0 {
                cpu.eax = cpu.edi;
                cpu.edi = pop_at(cpu, mem, self.shown + 2)?;
                cpu.ebx = pop_at(cpu, mem, self.shown + 3)?;
                return ret(cpu, mem, self.shown + 4, 4);
            }
        }
        set_byte(cpu, mem, self.shown - 9, cpu.edi.wrapping_add(0x6c), 1)?;
        call(cpu, mem, self.shown - 5, SHOW_SCREEN, self.shown)
    }

    fn construct(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        let at = self.constructed - 5;
        cpu.ecx = zero(cpu);
        cpu.ecx = word(cpu, mem, self.allocated + 0xa, cpu.ebx.wrapping_add(2))?.into();
        match self.object {
            Object::Eax => {}
            Object::Edi => cpu.edi = cpu.eax,
            Object::Esi => {
                push_at(cpu, mem, at - 10, cpu.esi)?;
                cpu.esi = cpu.eax;
            }
            Object::Coop => {
                push_at(cpu, mem, at - 12, cpu.esi)?;
                push_at(cpu, mem, at - 11, 1)?;
                cpu.esi = cpu.eax;
            }
        }
        push_at(cpu, mem, at - 7, cpu.ecx)?;
        push_from(cpu, mem, at - 6, cpu.ebx.wrapping_add(8))?;
        push_from(cpu, mem, at - 3, cpu.ebx.wrapping_add(4))?;
        call(cpu, mem, at, self.constructor, self.constructed)
    }
}

fn load_ok(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Loader {
        entry: 0x19_b7f8,
        size: 0xf38,
        constructor: OK_CTOR,
        object: Object::Esi,
        checked: true,
        allocated: 0x19_b804,
        constructed: 0x19_b821,
        shown: 0x19_b835,
    }
    .run(pc, cpu, mem)
}

fn load_confirm(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Loader {
        entry: 0x19_bb66,
        size: 0xfc4,
        constructor: CONFIRM_CTOR,
        object: Object::Edi,
        checked: true,
        allocated: 0x19_bb72,
        constructed: 0x19_bb8e,
        shown: 0x19_bba1,
    }
    .run(pc, cpu, mem)
}

fn load_save(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Loader {
        entry: 0x2a_cb64,
        size: 0x62c,
        constructor: SAVE_CTOR,
        object: Object::Eax,
        checked: false,
        allocated: 0x2a_cb70,
        constructed: 0x2a_cb8a,
        shown: 0x2a_cb99,
    }
    .run(pc, cpu, mem)
}

fn load_coop(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Loader {
        entry: 0x2b_136d,
        size: 0xe3c,
        constructor: COOP_CTOR,
        object: Object::Coop,
        checked: true,
        allocated: 0x2b_1379,
        constructed: 0x2b_1398,
        shown: 0x2b_13ac,
    }
    .run(pc, cpu, mem)
}

fn load_difficulty(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Loader {
        entry: 0x2b_1467,
        size: 0x618,
        constructor: DIFFICULTY_CTOR,
        object: Object::Eax,
        checked: false,
        allocated: 0x2b_1473,
        constructed: 0x2b_148d,
        shown: 0x2b_149c,
    }
    .run(pc, cpu, mem)
}

fn load_choice(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    Loader {
        entry: 0x2b_8b2d,
        size: 0x8bc,
        constructor: CHOICE_CTOR,
        object: Object::Edi,
        checked: false,
        allocated: 0x2b_8b39,
        constructed: 0x2b_8b55,
        shown: 0x2b_8b64,
    }
    .run(pc, cpu, mem)
}

fn ok_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_b852 => {
            let value = stack(cpu, mem, pc, 0x10)?;
            push_at(cpu, mem, pc, value)?;
            cpu.edi = zero(cpu);
            push_at(cpu, mem, 0x19_b858, cpu.edi)?;
            cpu.eax = cpu.esi.wrapping_add(0xe1c);
            write(cpu, mem, 0x19_b85f, cpu.esi, 0x45_45d0)?;
            call(cpu, mem, 0x19_b865, 0x25_3c8b, 0x19_b86a)
        }
        0x19_b86a => {
            cpu.eax = cpu.esi.wrapping_add(0xf1c);
            for (at, field, value) in [
                (0x19_b870, 8, cpu.edi),
                (0x19_b873, 4, cpu.edi),
                (0x19_b876, 0xc, cpu.edi),
                (0x19_b879, 0, 0x45_bdb0),
                (0x19_b87f, 0x10, cpu.esi),
                (0x19_b882, 0x14, 0x19_b97a),
            ] {
                write(cpu, mem, at, cpu.eax.wrapping_add(field), value)?;
            }
            write(cpu, mem, 0x19_b889, cpu.esi.wrapping_add(0xf34), cpu.edi)?;
            cpu.eax = cpu.esi;
            cpu.edi = pop_at(cpu, mem, 0x19_b891)?;
            ret(cpu, mem, 0x19_b892, 0xc)
        }
        _ => {
            push_at(cpu, mem, 0x19_b83c, cpu.edi)?;
            forward_arguments(cpu, mem, [0x19_b83d, 0x19_b843, 0x19_b847], |cpu| {
                cpu.eax = cpu.esi;
            })?;
            push_at(cpu, mem, 0x19_b84b, 8)?;
            call(cpu, mem, 0x19_b84d, ERROR_CTOR, 0x19_b852)
        }
    }
}

fn confirm_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_bbbe => {
            let value = stack(cpu, mem, pc, 0x10)?;
            push_at(cpu, mem, pc, value)?;
            cpu.esi = cpu.edi.wrapping_add(0xe1c);
            write(cpu, mem, 0x19_bbc8, cpu.edi, 0x45_4560)?;
            call(cpu, mem, 0x19_bbce, ERROR_LIST_CTOR, 0x19_bbd3)
        }
        0x19_bbd3 => {
            cpu.eax = cpu.edi;
            cpu.esi = pop_at(cpu, mem, 0x19_bbd5)?;
            ret(cpu, mem, 0x19_bbd6, 0xc)
        }
        _ => {
            push_at(cpu, mem, 0x19_bba8, cpu.esi)?;
            forward_arguments(cpu, mem, [0x19_bba9, 0x19_bbaf, 0x19_bbb3], |cpu| {
                cpu.eax = cpu.edi;
            })?;
            push_at(cpu, mem, 0x19_bbb7, 7)?;
            call(cpu, mem, 0x19_bbb9, ERROR_CTOR, 0x19_bbbe)
        }
    }
}

fn dispose_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x19_b8bc {
        write(cpu, mem, pc, cpu.esi.wrapping_add(0x70), 0x45_76d0)?;
        write(cpu, mem, 0x19_b8c3, cpu.esi, 0x45_8788)?;
        cpu.ecx = cpu.esi;
        return jump(cpu, 0x19_b8cb, 0x22_e34b);
    }
    cpu.eax = cpu.esi.wrapping_add(0xfc);
    call(cpu, mem, 0x19_b8b7, 0x22_f0a5, 0x19_b8bc)
}

fn dispose_ok(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_b8e5 => {
            cpu.esi = cpu.edi.wrapping_add(0xe1c);
            call(cpu, mem, 0x19_b8eb, DISPOSE_LIST, 0x19_b8f0)
        }
        0x19_b8f0 => {
            cpu.esi = cpu.edi;
            call(cpu, mem, 0x19_b8f2, DIALOG_DTOR, 0x19_b8f7)
        }
        0x19_b8f7 => {
            cpu.esi = pop_at(cpu, mem, pc)?;
            ret(cpu, mem, 0x19_b8f8, 0)
        }
        _ => {
            cpu.eax = cpu.edi.wrapping_add(0xf1c);
            cpu.ecx = cpu.eax.wrapping_add(4);
            sub_flags(cpu, 0, cpu.eax, 32);
            let carry = u32::from(cpu.eax != 0);
            sub_flags(cpu, 0, carry, 32);
            cpu.eax = 0u32.wrapping_sub(carry);
            push_at(cpu, mem, 0x19_b8dd, cpu.esi)?;
            cpu.eax &= cpu.ecx;
            logic_flags(cpu, cpu.eax);
            call(cpu, mem, 0x19_b8e0, 0x22_f092, 0x19_b8e5)
        }
    }
}

/// `0x19b97a(controller, item)`: runs the OK callback, then closes.
fn ok_chosen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_b992 => {}
        0x19_b9a3 => return ok_leave(cpu, mem),
        _ => {
            push_at(cpu, mem, 0x19_b97a, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = read(cpu, mem, 0x19_b97d, cpu.esi.wrapping_add(0xf34))?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.ecx = stack(cpu, mem, 0x19_b987, 8)?;
                cpu.ecx = read(cpu, mem, 0x19_b98b, cpu.ecx)?;
                push_from(cpu, mem, 0x19_b98d, cpu.ecx.wrapping_add(4))?;
                return call(cpu, mem, 0x19_b990, cpu.eax, 0x19_b992);
            }
            set_al(cpu, 1);
        }
    }
    if test_al(cpu) {
        push_at(cpu, mem, 0x19_b99a, 3)?;
        cpu.ecx = cpu.esi;
        return call(cpu, mem, 0x19_b99e, CLOSE_SCREEN, 0x19_b9a3);
    }
    ok_leave(cpu, mem)
}

fn ok_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop_at(cpu, mem, 0x19_b9a3)?;
    ret(cpu, mem, 0x19_b9a4, 8)
}

/// `0x19bb1e(controller, item)`: runs the row's callback, then closes.
fn error_chosen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_bb4a => {
            if !test_al(cpu) {
                return chosen_leave(cpu, mem);
            }
        }
        0x19_bb55 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                return chosen_leave(cpu, mem);
            }
            push_at(cpu, mem, 0x19_bb59, 3)?;
            cpu.ecx = cpu.eax;
            return call(cpu, mem, 0x19_bb5d, CLOSE_SCREEN, 0x19_bb62);
        }
        0x19_bb62 => return chosen_leave(cpu, mem),
        _ => {
            cpu.eax = stack(cpu, mem, 0x19_bb1e, 8)?;
            cpu.eax = word(cpu, mem, 0x19_bb22, cpu.eax)? as i16 as u32;
            let row = cpu.eax;
            sub_flags(cpu, row, 0, 32);
            push_at(cpu, mem, 0x19_bb28, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let (at, field) = if row == 0 {
                (0x19_bb35, 0x188)
            } else {
                (0x19_bb2d, 0x18c)
            };
            cpu.eax = read(cpu, mem, at, cpu.esi.wrapping_add(field))?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.ecx = stack(cpu, mem, 0x19_bb3f, 8)?;
                cpu.ecx = read(cpu, mem, 0x19_bb43, cpu.ecx)?;
                push_from(cpu, mem, 0x19_bb45, cpu.ecx.wrapping_add(4))?;
                return call(cpu, mem, 0x19_bb48, cpu.eax, 0x19_bb4a);
            }
        }
    }
    cpu.edx = cpu.esi;
    call(cpu, mem, 0x19_bb50, LIST_OWNER, 0x19_bb55)
}

fn chosen_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop_at(cpu, mem, 0x19_bb62)?;
    ret(cpu, mem, 0x19_bb63, 8)
}

fn initialize_confirm(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_bc1f => {
            let slot = |offset: u32| cpu.ebp.wrapping_sub(offset);
            let (s4, s5c, s54) = (slot(4), slot(0x5c), slot(0x54));
            let locals = [
                (0x19_bc2f, slot(0x6c)),
                (0x19_bc32, slot(0x64)),
                (0x19_bc35, slot(0x60)),
                (0x19_bc38, slot(0x58)),
            ];
            let s68 = slot(0x68);
            write(cpu, mem, pc, s4, cpu.eax)?;
            cpu.eax = zero(cpu);
            cpu.ecx = cpu.ebx.wrapping_add(0xe1c);
            write(cpu, mem, 0x19_bc2a, s5c, cpu.ecx)?;
            push_at(cpu, mem, 0x19_bc2d, 0x14)?;
            for (at, address) in locals {
                write(cpu, mem, at, address, 0)?;
            }
            cpu.ecx = pop_at(cpu, mem, 0x19_bc3b)?;
            write(cpu, mem, 0x19_bc3c, s68, 1)?;
            cpu.edi = s54;
            let step = if cpu.eflags & 0x400 == 0 {
                4
            } else {
                4u32.wrapping_neg()
            };
            while cpu.ecx != 0 {
                write(cpu, mem, 0x19_bc46, cpu.edi, cpu.eax)?;
                cpu.edi = cpu.edi.wrapping_add(step);
                cpu.ecx -= 1;
            }
            cpu.eax = cpu.ebp.wrapping_sub(0x6c);
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x19_bc4d, 0x22_f8df, 0x19_bc52)
        }
        0x19_bc52 => {
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x19_bc54, 0x22_e315, 0x19_bc59)
        }
        0x19_bc59 => {
            cpu.edi = pop_at(cpu, mem, pc)?;
            cpu.esi = pop_at(cpu, mem, 0x19_bc5a)?;
            cpu.ebx = pop_at(cpu, mem, 0x19_bc5b)?;
            unframe(cpu, mem, 0x19_bc5c, 4)
        }
        _ => {
            frame(cpu, mem, 0x19_bc0c)?;
            sub_flags(cpu, cpu.esp, 0x6c, 32);
            cpu.esp = cpu.esp.wrapping_sub(0x6c);
            push_at(cpu, mem, 0x19_bc12, cpu.ebx)?;
            push_at(cpu, mem, 0x19_bc13, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.esi = read(cpu, mem, 0x19_bc16, cpu.ebx.wrapping_add(0x70))?;
            push_at(cpu, mem, 0x19_bc19, cpu.edi)?;
            call(cpu, mem, 0x19_bc1a, 0x14_80ff, 0x19_bc1f)
        }
    }
}

fn post_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc != 0x19_bc86 {
        push_at(cpu, mem, 0x19_bc60, cpu.esi)?;
        cpu.esi = cpu.ecx;
        let window = byte(cpu, mem, 0x19_bc63, cpu.esi.wrapping_add(0xe14))?;
        set_al(cpu, window);
        logic_flags(cpu, window as i8 as u32);
        let mut side = None;
        if window != 0 {
            sub_flags(cpu, window.into(), 1, 8);
            if window == 1 {
                side = Some((0x19_bc71, 0));
            } else {
                sub_flags(cpu, window.into(), 2, 8);
                if window == 2 {
                    side = Some((0x19_bc79, 1));
                }
            }
        }
        if let Some((at, value)) = side {
            push_at(cpu, mem, at, value)?;
            cpu.eax = cpu.esi.wrapping_add(0xe1c);
            return call(cpu, mem, 0x19_bc81, 0x24_c591, 0x19_bc86);
        }
    }
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x19_bc88)?;
    jump(cpu, 0x19_bc89, POST_INITIALIZE)
}

fn confirm_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x19_bcbf => set_al(cpu, 1),
        0x19_bcc9 => {}
        _ => {
            frame(cpu, mem, 0x19_bc8e)?;
            push_at(cpu, mem, 0x19_bc91, cpu.ecx)?;
            cpu.eax = read(cpu, mem, 0x19_bc92, cpu.ebp.wrapping_add(8))?;
            let kind = read(cpu, mem, 0x19_bc95, cpu.eax)?;
            sub_flags(cpu, kind, 5, 32);
            let mut selects = false;
            if kind == 5 {
                cpu.edx = read(cpu, mem, 0x19_bc9a, cpu.eax.wrapping_add(8))?;
                cpu.edx = dec(cpu, cpu.edx);
                selects = cpu.edx == 0;
                if !selects {
                    sub_flags(cpu, cpu.edx, 0xc, 32);
                    cpu.edx = cpu.edx.wrapping_sub(0xc);
                    selects = cpu.edx == 0;
                }
            }
            if !selects {
                push_at(cpu, mem, 0x19_bcc3, cpu.eax)?;
                return call(cpu, mem, 0x19_bcc4, BASE_EVENT, 0x19_bcc9);
            }
            cpu.eax = cpu.ebp.wrapping_sub(4);
            push_at(cpu, mem, 0x19_bca8, cpu.eax)?;
            cpu.eax = cpu.ebp.wrapping_add(8);
            push_at(cpu, mem, 0x19_bcac, cpu.eax)?;
            add_flags(cpu, cpu.ecx, 0xe1c);
            cpu.ecx = cpu.ecx.wrapping_add(0xe1c);
            write(cpu, mem, 0x19_bcb3, cpu.ebp.wrapping_sub(4), 1)?;
            return call(cpu, mem, 0x19_bcba, ERROR_SELECTED, 0x19_bcbf);
        }
    }
    unframe(cpu, mem, 0x19_bcc9, 4)
}

/// `0x2acab4(channel, users, kind, state, confirm, save)`.
fn open_save(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2a_cad8 => {
            push_from(cpu, mem, pc, cpu.ebp.wrapping_add(0x1c))?;
            cpu.eax = cpu.ecx;
            push_from(cpu, mem, 0x2a_cadd, cpu.ebp.wrapping_add(0x18))?;
            push_from(cpu, mem, 0x2a_cae0, cpu.ebp.wrapping_add(0x14))?;
            push_at(cpu, mem, 0x2a_cae3, cpu.eax)?;
            let loader = read(cpu, mem, 0x2a_cae4, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x2a_cae4, loader, 0x2a_cae7)
        }
        0x2a_cae7 => {
            cpu.ecx = read(cpu, mem, pc, cpu.ebp.wrapping_add(0x10))?;
            call(cpu, mem, 0x2a_caea, SAVE_SETUP, 0x2a_caef)
        }
        0x2a_caef => unframe(cpu, mem, pc, 0x18),
        _ => {
            request_frame(cpu, mem, 0x2a_cab4, 0x20)?;
            push_at(cpu, mem, 0x2a_cabe, 0x2a_cb64)?;
            push_from(cpu, mem, 0x2a_cac3, cpu.ebp.wrapping_add(8))?;
            cpu.edx = zero(cpu);
            push_at(cpu, mem, 0x2a_cac8, 1)?;
            push_from(cpu, mem, 0x2a_caca, cpu.ebp.wrapping_add(0xc))?;
            clear_ax(cpu);
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            call(cpu, mem, 0x2a_cad3, BIND_LOADER, 0x2a_cad8)
        }
    }
}

fn save_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2a_cb0c {
        cpu.xmm[0] = u128::from(read(cpu, mem, pc, 0x45_dbcc)?).to_le_bytes();
        cpu.eax = zero(cpu);
        set_byte(cpu, mem, 0x2a_cb16, cpu.edi.wrapping_add(0x618), 0)?;
        for (at, field) in [
            (0x2a_cb1c, 0x61c),
            (0x2a_cb22, 0x620),
            (0x2a_cb28, 0x624),
            (0x2a_cb2e, 0x628),
        ] {
            write(cpu, mem, at, cpu.edi.wrapping_add(field), 0)?;
        }
        write(cpu, mem, 0x2a_cb34, cpu.edi, 0x45_ac80)?;
        let value = u128::from_le_bytes(cpu.xmm[0]) as u32;
        write(cpu, mem, 0x2a_cb3a, cpu.edi.wrapping_add(0x614), value)?;
        cpu.eax = cpu.edi;
        cpu.edi = pop_at(cpu, mem, 0x2a_cb44)?;
        return ret(cpu, mem, 0x2a_cb45, 0xc);
    }
    push_at(cpu, mem, 0x2a_caf3, cpu.edi)?;
    forward_arguments(cpu, mem, [0x2a_caf4, 0x2a_cafa, 0x2a_cafe], |cpu| {
        cpu.edi = cpu.eax;
    })?;
    push_at(cpu, mem, 0x2a_cb02, 0xee)?;
    call(cpu, mem, 0x2a_cb07, DIALOG_CTOR, 0x2a_cb0c)
}

/// `0x2acba0(confirm, save, state)`: the dialog at EAX takes its callbacks.
fn setup_save(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    write(cpu, mem, 0x2a_cba0, cpu.eax.wrapping_add(0x624), cpu.ecx)?;
    for (at, argument, field) in [
        (0x2a_cba6, 4, 0x61c),
        (0x2a_cbb0, 8, 0x620),
        (0x2a_cbba, 0xc, 0x610),
    ] {
        cpu.ecx = stack(cpu, mem, at, argument)?;
        write(cpu, mem, at + 4, cpu.eax.wrapping_add(field), cpu.ecx)?;
    }
    ret(cpu, mem, 0x2a_cbc4, 0xc)
}

fn save_event(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = stack(cpu, mem, 0x2a_cc8c, 4)?;
    cpu.eax &= !0xff;
    logic_flags(cpu, 0);
    let kind = read(cpu, mem, 0x2a_cc92, cpu.ecx)?;
    sub_flags(cpu, kind, 5, 32);
    if kind == 5 {
        inc_flags(cpu, 0);
        set_al(cpu, 1);
    }
    ret(cpu, mem, 0x2a_cc99, 4)
}

fn dispose_save(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2a_ccc0 => {}
        0x2a_ccc5 => {
            cpu.esi = pop_at(cpu, mem, pc)?;
            return ret(cpu, mem, 0x2a_ccc6, 0);
        }
        _ => {
            push_at(cpu, mem, 0x2a_cc9c, cpu.esi)?;
            cpu.esi = cpu.ecx;
            let done = byte(cpu, mem, 0x2a_cc9f, cpu.esi.wrapping_add(0x618))?;
            sub_flags(cpu, done.into(), 0, 8);
            write(cpu, mem, 0x2a_cca6, cpu.esi, 0x45_ac80)?;
            if done == 0 {
                cpu.eax = read(cpu, mem, 0x2a_ccae, cpu.esi.wrapping_add(0x620))?;
                logic_flags(cpu, cpu.eax);
                if cpu.eax != 0 {
                    push_from(cpu, mem, 0x2a_ccb8, cpu.esi.wrapping_add(0x610))?;
                    return call(cpu, mem, 0x2a_ccbe, cpu.eax, 0x2a_ccc0);
                }
            }
        }
    }
    call(cpu, mem, 0x2a_ccc0, DIALOG_DTOR, 0x2a_ccc5)
}

/// `0x2b130a(request)`: the solo campaign options, built in line.
fn load_solo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_1317 => {
            cpu.ebx = stack(cpu, mem, pc, 0x10)?;
            cpu.esi = cpu.eax;
            logic_flags(cpu, cpu.esi);
            if cpu.esi != 0 {
                cpu.edi = zero(cpu);
                cpu.edi = word(cpu, mem, 0x2b_1323, cpu.ebx.wrapping_add(2))?.into();
                cpu.eax = cpu.esi.wrapping_add(0x614);
                push_at(cpu, mem, 0x2b_132d, cpu.eax)?;
                cpu.eax = cpu.esi;
                push_at(cpu, mem, 0x2b_1330, cpu.edi)?;
                push_from(cpu, mem, 0x2b_1331, cpu.ebx.wrapping_add(8))?;
                push_from(cpu, mem, 0x2b_1334, cpu.ebx.wrapping_add(4))?;
                push_at(cpu, mem, 0x2b_1337, 0xb)?;
                return call(cpu, mem, 0x2b_1339, CAMPAIGN_BASE_CTOR, 0x2b_133e);
            }
            cpu.esi = zero(cpu);
        }
        0x2b_133e => {
            push_at(cpu, mem, pc, 0)?;
            push_at(cpu, mem, 0x2b_1340, cpu.edi)?;
            cpu.ecx = cpu.esi.wrapping_add(0x614);
            write(cpu, mem, 0x2b_1347, cpu.esi, 0x45_ae38)?;
            return call(cpu, mem, 0x2b_134d, CAMPAIGN_DATA, 0x2b_1352);
        }
        0x2b_1352 => {}
        0x2b_1365 => return solo_leave(cpu, mem),
        _ => {
            push_at(cpu, mem, 0x2b_130a, cpu.ebx)?;
            push_at(cpu, mem, 0x2b_130b, cpu.esi)?;
            push_at(cpu, mem, 0x2b_130c, cpu.edi)?;
            push_at(cpu, mem, 0x2b_130d, 0xe3c)?;
            return call(cpu, mem, 0x2b_1312, ALLOCATE, 0x2b_1317);
        }
    }
    logic_flags(cpu, cpu.esi);
    if cpu.esi != 0 {
        cpu.edi = cpu.esi;
        set_byte(cpu, mem, 0x2b_135c, cpu.esi.wrapping_add(0x6c), 1)?;
        return call(cpu, mem, 0x2b_1360, SHOW_SCREEN, 0x2b_1365);
    }
    solo_leave(cpu, mem)
}

fn solo_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop_at(cpu, mem, 0x2b_1365)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2b_1368)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_1369)?;
    ret(cpu, mem, 0x2b_136a, 4)
}

fn campaign_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_13d0 => {
            push_from(cpu, mem, pc, cpu.ebp.wrapping_add(0x14))?;
            cpu.ecx = cpu.edi;
            push_from(cpu, mem, 0x2b_13d5, cpu.ebp.wrapping_add(0x10))?;
            write(cpu, mem, 0x2b_13d8, cpu.esi, 0x45_ae38)?;
            call(cpu, mem, 0x2b_13de, CAMPAIGN_DATA, 0x2b_13e3)
        }
        0x2b_13e3 => {
            cpu.eax = cpu.esi;
            cpu.edi = pop_at(cpu, mem, 0x2b_13e5)?;
            cpu.ebp = pop_at(cpu, mem, 0x2b_13e6)?;
            ret(cpu, mem, 0x2b_13e7, 0x10)
        }
        _ => {
            frame(cpu, mem, 0x2b_13b3)?;
            push_at(cpu, mem, 0x2b_13b6, cpu.edi)?;
            cpu.edi = cpu.esi.wrapping_add(0x614);
            push_at(cpu, mem, 0x2b_13bd, cpu.edi)?;
            push_from(cpu, mem, 0x2b_13be, cpu.ebp.wrapping_add(0x10))?;
            cpu.eax = cpu.esi;
            push_from(cpu, mem, 0x2b_13c3, cpu.ebp.wrapping_add(0xc))?;
            push_from(cpu, mem, 0x2b_13c6, cpu.ebp.wrapping_add(8))?;
            push_at(cpu, mem, 0x2b_13c9, 0xb)?;
            call(cpu, mem, 0x2b_13cb, CAMPAIGN_BASE_CTOR, 0x2b_13d0)
        }
    }
}

/// `0x2b13ea`: the loader for the dialog at ECX, co-op or solo.
fn campaign_loader(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let coop = byte(cpu, mem, 0x2b_13ea, cpu.ecx.wrapping_add(0xe34))?;
    sub_flags(cpu, coop.into(), 0, 8);
    cpu.eax = if coop != 0 { 0x2b_136d } else { 0x2b_130a };
    ret(cpu, mem, 0x2b_13fd, 0)
}

fn difficulty_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2b_14bc {
        write(cpu, mem, pc, cpu.edi.wrapping_add(0x610), 0)?;
        logic_flags(cpu, 0);
        write(cpu, mem, 0x2b_14c3, cpu.edi, 0x45_aea8)?;
        set_byte(cpu, mem, 0x2b_14c9, cpu.edi.wrapping_add(0x614), 0)?;
        cpu.eax = cpu.edi;
        cpu.edi = pop_at(cpu, mem, 0x2b_14d2)?;
        return ret(cpu, mem, 0x2b_14d3, 0xc);
    }
    push_at(cpu, mem, 0x2b_14a3, cpu.edi)?;
    forward_arguments(cpu, mem, [0x2b_14a4, 0x2b_14aa, 0x2b_14ae], |cpu| {
        cpu.edi = cpu.eax;
    })?;
    push_at(cpu, mem, 0x2b_14b2, 0xd1)?;
    call(cpu, mem, 0x2b_14b7, DIALOG_CTOR, 0x2b_14bc)
}

fn campaign_count(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x2b_160c, cpu.ecx.wrapping_add(0x70))?;
    cpu.eax = read(cpu, mem, 0x2b_160f, cpu.eax.wrapping_add(0x3c))?;
    ret(cpu, mem, 0x2b_1612, 0)
}

/// `0x2b1613(item, skin)`: the campaign row texts, on the stack.
fn format_campaign_item(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2b_1669 {
        return unframe(cpu, mem, pc, 8);
    }
    frame(cpu, mem, 0x2b_1613)?;
    sub_flags(cpu, cpu.esp, 0x28, 32);
    cpu.esp = cpu.esp.wrapping_sub(0x28);
    let base = cpu.ebp.wrapping_sub(0x28);
    word(cpu, mem, 0x2b_1619, base)?;
    set_word(cpu, mem, 0x2b_1619, base, 0)?;
    logic_flags(cpu, 0);
    push_at(cpu, mem, 0x2b_161e, 5)?;
    push_at(cpu, mem, 0x2b_1620, 0)?;
    push_at(cpu, mem, 0x2b_1622, cpu.ecx)?;
    cpu.ecx = read(cpu, mem, 0x2b_1623, cpu.ebp.wrapping_add(8))?;
    cpu.eax = base;
    write(cpu, mem, 0x2b_1629, base.wrapping_add(4), 0x1400_0425)?;
    set_word(cpu, mem, 0x2b_1630, base.wrapping_add(8), 1)?;
    for (at, row, text) in [
        (0x2b_1636, 2, 0x1500_0426),
        (0x2b_1643, 3, 0x1500_0427),
        (0x2b_1650, 4, 0x0400_0424),
    ] {
        let text_at = base.wrapping_add(8 * row - 4);
        write(cpu, mem, at, text_at, text)?;
        set_word(cpu, mem, at + 7, text_at.wrapping_add(4), row as u16)?;
    }
    write(cpu, mem, 0x2b_165d, base.wrapping_add(0x24), 0x0400_0423)?;
    call(cpu, mem, 0x2b_1664, 0x24_c75c, 0x2b_1669)
}

fn dispose_campaign(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_184d => {
            let open = byte(cpu, mem, pc, cpu.esi.wrapping_add(0x220))?;
            sub_flags(cpu, open.into(), 0, 8);
            if open != 0 {
                push_at(cpu, mem, 0x2b_1856, cpu.ebx)?;
                set_byte(cpu, mem, 0x2b_1857, cpu.esi.wrapping_add(0x225), 1)?;
                add_flags(cpu, cpu.esi, 0x224);
                cpu.esi = cpu.esi.wrapping_add(0x224);
                cpu.ebx = cpu.ebx & !0xff | 1;
                return call(cpu, mem, 0x2b_1866, 0x12_0d50, 0x2b_186b);
            }
        }
        0x2b_186b => cpu.ebx = pop_at(cpu, mem, pc)?,
        _ => {
            push_at(cpu, mem, 0x2b_1845, cpu.esi)?;
            cpu.esi = cpu.ecx;
            return call(cpu, mem, 0x2b_1848, 0x24_bbd0, 0x2b_184d);
        }
    }
    cpu.esi = pop_at(cpu, mem, 0x2b_186c)?;
    ret(cpu, mem, 0x2b_186d, 0)
}

fn highlighted_option(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_18bf => {
            cpu.esi = read(cpu, mem, pc, cpu.esi.wrapping_add(0x70))?;
            call(cpu, mem, 0x2b_18c2, 0x16_bae0, 0x2b_18c7)
        }
        0x2b_18c7 => {
            logic_flags(cpu, cpu.eax);
            cpu.esi = pop_at(cpu, mem, 0x2b_18c9)?;
            if cpu.eax != 0 {
                let option = word(cpu, mem, 0x2b_18cc, cpu.eax.wrapping_add(2))?;
                cpu.eax = cpu.eax & !0xffff | u32::from(option);
                return ret(cpu, mem, 0x2b_18d0, 0);
            }
            cpu.eax = u32::MAX;
            logic_flags(cpu, cpu.eax);
            ret(cpu, mem, 0x2b_18d4, 0)
        }
        _ => {
            push_at(cpu, mem, 0x2b_18b7, cpu.esi)?;
            cpu.esi = cpu.eax;
            call(cpu, mem, 0x2b_18ba, 0x24_c447, 0x2b_18bf)
        }
    }
}

fn update_difficulty(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_18e4 => {
            push_at(cpu, mem, pc, 0)?;
            push_at(cpu, mem, 0x2b_18e6, 2)?;
            push_at(cpu, mem, 0x2b_18e8, 6)?;
            cpu.ecx = cpu.esi;
            cpu.ebx = cpu.eax;
            return call(cpu, mem, 0x2b_18ee, FIND_CHILD, 0x2b_18f3);
        }
        0x2b_18f3 => {
            cpu.ecx = cpu.ebx as u16 as i16 as u32;
            sub_flags(cpu, cpu.ecx, 0, 32);
            let mut text = None;
            if cpu.ecx == 0 {
                text = Some(0x1000_0779);
            }
            for row in [0x1100_077a, 0x0900_077b, 0x0900_077c, 0x0900_077b] {
                if text.is_some() {
                    break;
                }
                cpu.ecx = dec(cpu, cpu.ecx);
                if cpu.ecx == 0 {
                    text = Some(row);
                }
            }
            cpu.ecx = text.unwrap_or_else(|| {
                logic_flags(cpu, u32::MAX);
                u32::MAX
            });
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                sub_flags(cpu, cpu.ecx, u32::MAX, 32);
                if cpu.ecx != u32::MAX {
                    push_at(cpu, mem, 0x2b_192f, cpu.edi)?;
                    push_at(cpu, mem, 0x2b_1930, cpu.ecx)?;
                    cpu.edi = cpu.eax;
                    return call(cpu, mem, 0x2b_1933, SET_TEXT, 0x2b_1938);
                }
            }
        }
        0x2b_1938 => cpu.edi = pop_at(cpu, mem, pc)?,
        _ => {
            push_at(cpu, mem, 0x2b_18d5, cpu.ebx)?;
            push_at(cpu, mem, 0x2b_18d6, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.eax = cpu.esi.wrapping_add(0x614);
            return call(cpu, mem, 0x2b_18df, HIGHLIGHTED, 0x2b_18e4);
        }
    }
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2b_193b)?;
    cpu.ebx = pop_at(cpu, mem, 0x2b_193c)?;
    jump(cpu, 0x2b_193d, UPDATE_WIDGET)
}

/// `0x2b8b1a`: the number of choices, at most four.
fn choice_count(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = read(cpu, mem, 0x2b_8b1a, cpu.ecx.wrapping_add(0x70))?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.eax = read(cpu, mem, 0x2b_8b21, cpu.eax.wrapping_add(0x3c))?;
        sub_flags(cpu, cpu.eax, 4, 32);
        if cpu.eax <= 4 {
            return ret(cpu, mem, 0x2b_8b2c, 0);
        }
    }
    push_at(cpu, mem, 0x2b_8b29, 4)?;
    cpu.eax = pop_at(cpu, mem, 0x2b_8b2b)?;
    ret(cpu, mem, 0x2b_8b2c, 0)
}

fn choice_post_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8bbb => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                push_at(cpu, mem, 0x2b_8bbf, cpu.edi)?;
                push_from(cpu, mem, 0x2b_8bc0, cpu.esi.wrapping_add(0x8b8))?;
                cpu.edi = cpu.eax;
                return call(cpu, mem, 0x2b_8bc8, SET_TEXT, 0x2b_8bcd);
            }
        }
        0x2b_8bcd => cpu.edi = pop_at(cpu, mem, pc)?,
        _ => {
            push_at(cpu, mem, 0x2b_8bad, cpu.esi)?;
            push_at(cpu, mem, 0x2b_8bae, 0)?;
            push_at(cpu, mem, 0x2b_8bb0, 2)?;
            push_at(cpu, mem, 0x2b_8bb2, 6)?;
            cpu.esi = cpu.ecx;
            return call(cpu, mem, 0x2b_8bb6, FIND_CHILD, 0x2b_8bbb);
        }
    }
    cpu.ecx = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x2b_8bd0)?;
    jump(cpu, 0x2b_8bd1, POST_INITIALIZE)
}

fn set_choices(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x2b_8bec {
        cpu.edi = pop_at(cpu, mem, pc)?;
        return ret(cpu, mem, 0x2b_8bed, 8);
    }
    push_at(cpu, mem, 0x2b_8bd6, cpu.edi)?;
    let value = stack(cpu, mem, 0x2b_8bd7, 0xc)?;
    push_at(cpu, mem, 0x2b_8bd7, value)?;
    cpu.edi = cpu.eax;
    let value = stack(cpu, mem, 0x2b_8bdd, 0xc)?;
    push_at(cpu, mem, 0x2b_8bdd, value)?;
    add_flags(cpu, cpu.edi, 0x614);
    cpu.edi = cpu.edi.wrapping_add(0x614);
    call(cpu, mem, 0x2b_8be7, FILL_CHOICES, 0x2b_8bec)
}

/// `0x2b8c05(channel, window, users, chosen, title, count, labels)`.
fn open_choice(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8c2a => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, 0x2b_8c2c, cpu.eax)?;
            let loader = read(cpu, mem, 0x2b_8c2d, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x2b_8c2d, loader, 0x2b_8c30)
        }
        0x2b_8c30 => {
            cpu.ecx = read(cpu, mem, pc, cpu.ebp.wrapping_add(0x18))?;
            push_from(cpu, mem, 0x2b_8c33, cpu.ebp.wrapping_add(0x20))?;
            write(cpu, mem, 0x2b_8c36, cpu.eax.wrapping_add(0x8b8), cpu.ecx)?;
            cpu.ecx = read(cpu, mem, 0x2b_8c3c, cpu.ebp.wrapping_add(0x14))?;
            push_from(cpu, mem, 0x2b_8c3f, cpu.ebp.wrapping_add(0x1c))?;
            write(cpu, mem, 0x2b_8c42, cpu.eax.wrapping_add(0x89c), cpu.ecx)?;
            call(cpu, mem, 0x2b_8c48, SET_CHOICES, 0x2b_8c4d)
        }
        0x2b_8c4d => unframe(cpu, mem, pc, 0x1c),
        _ => {
            request_frame(cpu, mem, 0x2b_8c05, 0x20)?;
            push_at(cpu, mem, 0x2b_8c0f, 0x2b_8b2d)?;
            push_from(cpu, mem, 0x2b_8c14, cpu.ebp.wrapping_add(0xc))?;
            cpu.edx = zero(cpu);
            push_from(cpu, mem, 0x2b_8c19, cpu.ebp.wrapping_add(8))?;
            clear_ax(cpu);
            push_from(cpu, mem, 0x2b_8c1f, cpu.ebp.wrapping_add(0x10))?;
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            call(cpu, mem, 0x2b_8c25, BIND_LOADER, 0x2b_8c2a)
        }
    }
}

fn choice_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8c5c => {
            push_at(cpu, mem, pc, LIST_ITEM_CTOR)?;
            push_at(cpu, mem, 0x2b_8c61, 4)?;
            push_at(cpu, mem, 0x2b_8c63, 0x80)?;
            cpu.eax = cpu.esi.wrapping_add(0x88);
            push_at(cpu, mem, 0x2b_8c6e, cpu.eax)?;
            write(cpu, mem, 0x2b_8c6f, cpu.esi, 0x45_c318)?;
            call(cpu, mem, 0x2b_8c75, BUILD_ITEMS, 0x2b_8c7a)
        }
        0x2b_8c7a => {
            cpu.edx = cpu.esi.wrapping_add(0x28c);
            cpu.eax = zero(cpu);
            for (at, address, value) in [
                (0x2b_8c82, cpu.esi.wrapping_add(0x288), 0),
                (0x2b_8c88, cpu.edx.wrapping_add(8), 0),
                (0x2b_8c8b, cpu.edx.wrapping_add(4), 0),
                (0x2b_8c8e, cpu.edx.wrapping_add(0xc), 0),
            ] {
                write(cpu, mem, at, address, value)?;
            }
            cpu.ecx = cpu.esi.wrapping_add(0x84);
            write(cpu, mem, 0x2b_8c97, cpu.edx, 0x45_bdb0)?;
            write(cpu, mem, 0x2b_8c9d, cpu.edx.wrapping_add(0x10), cpu.esi)?;
            write(cpu, mem, 0x2b_8ca0, cpu.edx.wrapping_add(0x14), 0x2b_8d07)?;
            call(cpu, mem, 0x2b_8ca7, ADD_HANDLER, 0x2b_8cac)
        }
        0x2b_8cac => {
            cpu.eax = cpu.esi;
            ret(cpu, mem, 0x2b_8cae, 4)
        }
        _ => {
            let value = stack(cpu, mem, 0x2b_8c51, 4)?;
            push_at(cpu, mem, 0x2b_8c51, value)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2b_8c57, LIST_CTOR, 0x2b_8c5c)
        }
    }
}

fn format_choice(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8ce4 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.ecx = read(cpu, mem, 0x2b_8ce8, cpu.edi.wrapping_add(0x70))?;
                cpu.edx = read(cpu, mem, 0x2b_8ceb, cpu.esi.wrapping_add(0x70))?;
                cpu.edx = read(cpu, mem, 0x2b_8cee, cpu.edx.wrapping_add(0x44))?;
                cpu.ecx &= 0xffff;
                logic_flags(cpu, cpu.ecx);
                let label = cpu.edx.wrapping_add(cpu.ecx * 8).wrapping_add(4);
                push_from(cpu, mem, 0x2b_8cf7, label)?;
                cpu.edi = cpu.eax;
                return call(cpu, mem, 0x2b_8cfd, SET_TEXT, 0x2b_8d02);
            }
        }
        0x2b_8d02 => {}
        _ => {
            push_at(cpu, mem, 0x2b_8ccf, cpu.esi)?;
            push_at(cpu, mem, 0x2b_8cd0, cpu.edi)?;
            cpu.edi = stack(cpu, mem, 0x2b_8cd1, 0xc)?;
            push_at(cpu, mem, 0x2b_8cd5, 0)?;
            push_at(cpu, mem, 0x2b_8cd7, 0)?;
            cpu.esi = cpu.ecx;
            push_at(cpu, mem, 0x2b_8cdb, 6)?;
            cpu.ecx = cpu.edi;
            return call(cpu, mem, 0x2b_8cdf, FIND_CHILD, 0x2b_8ce4);
        }
    }
    cpu.edi = pop_at(cpu, mem, 0x2b_8d02)?;
    cpu.esi = pop_at(cpu, mem, 0x2b_8d03)?;
    ret(cpu, mem, 0x2b_8d04, 8)
}

/// `0x2b8d07(controller, item)`: runs the choice callback, then closes.
fn choice_chosen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8d38 => {
            if test_al(cpu) {
                push_at(cpu, mem, 0x2b_8d3c, 3)?;
                cpu.edx = cpu.esi;
                return call(cpu, mem, 0x2b_8d40, LIST_OWNER, 0x2b_8d45);
            }
        }
        0x2b_8d45 => {
            cpu.ecx = cpu.eax;
            return call(cpu, mem, 0x2b_8d47, CLOSE_SCREEN, 0x2b_8d4c);
        }
        0x2b_8d4c => {}
        _ => {
            push_at(cpu, mem, 0x2b_8d07, cpu.esi)?;
            cpu.esi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x2b_8d0a, cpu.esi.wrapping_add(0x288))?;
            logic_flags(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                cpu.eax = stack(cpu, mem, 0x2b_8d14, 0xc)?;
                cpu.eax = read(cpu, mem, 0x2b_8d18, cpu.eax)?;
                cpu.edx = read(cpu, mem, 0x2b_8d1a, cpu.esi.wrapping_add(0x70))?;
                cpu.edx = read(cpu, mem, 0x2b_8d1d, cpu.edx.wrapping_add(0x44))?;
                cpu.eax &= 0xffff;
                logic_flags(cpu, cpu.eax);
                cpu.eax = cpu.edx.wrapping_add(cpu.eax * 8);
                let index = word(cpu, mem, 0x2b_8d28, cpu.eax.wrapping_add(2))?;
                cpu.eax = index as i16 as u32;
                push_at(cpu, mem, 0x2b_8d2c, cpu.eax)?;
                cpu.eax = stack(cpu, mem, 0x2b_8d2d, 0xc)?;
                cpu.eax = read(cpu, mem, 0x2b_8d31, cpu.eax)?;
                push_from(cpu, mem, 0x2b_8d33, cpu.eax.wrapping_add(4))?;
                return call(cpu, mem, 0x2b_8d36, cpu.ecx, 0x2b_8d38);
            }
        }
    }
    cpu.esi = pop_at(cpu, mem, 0x2b_8d4c)?;
    ret(cpu, mem, 0x2b_8d4d, 8)
}

/// `0x2b8d50(count, labels)`: fills the choice list at EDI.
fn fill_choices(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x2b_8d61 => {
            write(cpu, mem, pc, cpu.edi.wrapping_add(0x70), cpu.eax)?;
            return call(cpu, mem, 0x2b_8d64, DATUMS_VALID, 0x2b_8d69);
        }
        0x2b_8d69 => {
            cpu.esi = zero(cpu);
            let count = stack(cpu, mem, 0x2b_8d6b, 8)?;
            sub_flags(cpu, count, cpu.esi, 32);
            if count as i32 <= 0 {
                return fill_leave(cpu, mem);
            }
        }
        0x2b_8d79 => {
            cpu.ecx = read(cpu, mem, pc, cpu.edi.wrapping_add(0x70))?;
            cpu.ecx = read(cpu, mem, 0x2b_8d7c, cpu.ecx.wrapping_add(0x44))?;
            cpu.eax &= 0xffff;
            logic_flags(cpu, cpu.eax);
            cpu.eax = cpu.ecx.wrapping_add(cpu.eax * 8);
            cpu.ecx = stack(cpu, mem, 0x2b_8d87, 0xc)?;
            set_word(cpu, mem, 0x2b_8d8b, cpu.eax.wrapping_add(2), cpu.esi as u16)?;
            let label = cpu.ecx.wrapping_add(cpu.esi.wrapping_mul(4));
            cpu.ecx = read(cpu, mem, 0x2b_8d8f, label)?;
            inc_flags(cpu, cpu.esi);
            cpu.esi = cpu.esi.wrapping_add(1);
            let count = stack(cpu, mem, 0x2b_8d93, 8)?;
            sub_flags(cpu, cpu.esi, count, 32);
            write(cpu, mem, 0x2b_8d97, cpu.eax.wrapping_add(4), cpu.ecx)?;
            if cpu.esi as i32 >= count as i32 {
                return fill_leave(cpu, mem);
            }
        }
        _ => {
            cpu.eax = stack(cpu, mem, 0x2b_8d50, 4)?;
            push_at(cpu, mem, 0x2b_8d54, cpu.esi)?;
            push_at(cpu, mem, 0x2b_8d55, 8)?;
            push_at(cpu, mem, 0x2b_8d57, 0x45_c370)?;
            return call(cpu, mem, 0x2b_8d5c, NEW_DATUMS, 0x2b_8d61);
        }
    }
    cpu.edx = read(cpu, mem, 0x2b_8d71, cpu.edi.wrapping_add(0x70))?;
    call(cpu, mem, 0x2b_8d74, NEW_DATUM, 0x2b_8d79)
}

fn fill_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop_at(cpu, mem, 0x2b_8d9c)?;
    ret(cpu, mem, 0x2b_8d9d, 8)
}

#[cfg(test)]
mod tests;
