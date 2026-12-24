//! The network session interface's leaves: the squad session getters, the
//! local user table, the membership view, and the queries that first pick the
//! life cycle's session. Each method keeps retail's registers, flags and
//! stack residue. See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::fnv32 as fnv1a;
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:session_interface";
pub(crate) const NAME: &str = "Session interface";

/// Set once the life cycle is up.
const LIVE: u32 = 0x52_7330;
/// The life cycle's state, which picks between the two sessions.
const LIFE_CYCLE: u32 = 0x52_7334;
const SQUAD: u32 = 0x52_7364;
const TARGET: u32 = 0x52_736c;
/// A session's own state: 3 to 8 are active.
const STATE: u32 = 0x741c;

/// The interface's globals: initialised flag, session list, local names.
const INTERFACE: u32 = 0x4c_d868;
const INTERFACE_WORDS: u32 = 0x1f6;
const SESSIONS: u32 = 0x4c_e03c;
const PRECACHE: u32 = 0x4c_d8f8;
const PRECACHE_PROGRESS: u32 = 0x4c_d8fc;
/// Four local users: an in-use byte, identifier, team and properties.
const USERS: u32 = 0x4c_d904;
const USER: u32 = 0xd0;
const PROPERTY_WORDS: u32 = 0x24;

type Run = fn(&mut CpuAbi, &mut Guest) -> Result<u32, GuestFault>;

struct Method {
    entry: u32,
    /// The retail body this replaces: its length and FNV-1a.
    len: usize,
    hash: u32,
    /// Answers the argument bytes its return pops.
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u32, run: Run) -> Method {
    Method {
        entry,
        len,
        hash,
        run,
    }
}

// In address order.
#[rustfmt::skip]
const METHODS: &[Method] = &[
    method(0x063d00, 70, 0x76ce_6dba, users_identical),
    method(0x063d50, 45, 0xf967_4a05, initialize),
    method(0x063dc0, 58, 0x2cb2_1808, reset),
    method(0x063f00, 76, 0x4ca6_a816, can_set_game_settings),
    method(0x064160, 55, 0x5edd_4a16, start_mode),
    method(0x0641f0, 59, 0xf21e_93e9, hopper),
    method(0x064260, 55, 0x577e_04ae, privacy_mode),
    method(0x0642d0, 55, 0xfd9d_e07b, ui_state),
    method(0x064690, 26, 0xd00a_9f30, remove_local_user),
    method(0x0647a0, 45, 0xddba_79b2, local_user_identifier),
    method(0x0647d0, 70, 0x9cfd_5702, local_user_properties),
    method(0x064840, 42, 0x2dad_b3b4, set_local_user_properties),
    method(0x0649c0, 70, 0x5d7b_5899, game_variant),
    method(0x064a10, 78, 0xc197_ad3c, campaign_difficulty),
    method(0x064ab0, 65, 0x0142_f2d8, countdown_delayed_reason),
    method(0x064c40, 43, 0x2a26_f484, session_class),
    method(0x064c70, 128, 0x036a_fbf6, is_player_in_session),
    method(0x065280, 18, 0x437d_55f5, local_precache_status),
    method(0x0652a0, 158, 0xad28_157f, global_precache_status),
    method(0x0656e0, 142, 0xc833_9df7, membership),
];

// Flag effects. CMP and SUB share theirs.

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// Logical instructions undefine AF.
fn test(cpu: &mut CpuAbi, result: u32) {
    logic_flags(cpu, result);
}

fn test8(cpu: &mut CpuAbi, result: u8) {
    logic_flags(cpu, result as i8 as u32);
}

/// DEC leaves CF's value and validity alone.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    cmp(cpu, value, 1);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    value.wrapping_sub(1)
}

/// `imul r, r, 0xd0`: CF and OF say whether the signed product was cut; the
/// other status flags are undefined, and zero.
fn user_offset(cpu: &mut CpuAbi, index: u32) -> u32 {
    const STATUS: u32 = 0x8d5;
    const CUT: u32 = 0x801;
    let product = i64::from(index as i32) * i64::from(USER);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = cpu.eflags & !STATUS | if cut { CUT } else { 0 };
    cpu.eflags_defined = cpu.eflags_defined & !STATUS | CUT;
    product as u32
}

fn set_al(cpu: &mut CpuAbi, value: u8) {
    cpu.eax = cpu.eax & !0xff | u32::from(value);
}

fn set_cl(cpu: &mut CpuAbi, value: u8) {
    cpu.ecx = cpu.ecx & !0xff | u32::from(value);
}

fn clear_al(cpu: &mut CpuAbi) {
    test8(cpu, 0);
    set_al(cpu, 0);
}

/// The `n`th stack argument.
fn arg(cpu: &CpuAbi, m: &Guest, n: u32) -> Result<u32, GuestFault> {
    m.u32(cpu.esp.wrapping_add(4 * n))
}

/// The `n`th word below the entry stack pointer: what a method pushes there
/// stays behind its POP.
fn slot(cpu: &CpuAbi, n: u32) -> u32 {
    cpu.esp.wrapping_sub(4 * n)
}

/// How far a string instruction moves, by the direction flag.
fn stride(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

/// REP STOSD.
fn stos(cpu: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        m.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(stride(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

/// REP MOVSD.
fn movs(cpu: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        let word = m.u32(cpu.esi)?;
        m.set_u32(cpu.edi, word)?;
        cpu.esi = cpu.esi.wrapping_add(stride(cpu));
        cpu.edi = cpu.edi.wrapping_add(stride(cpu));
        cpu.ecx -= 1;
    }
    Ok(())
}

/// The two signed gates every session query makes: states 3 to 8.
fn active(cpu: &mut CpuAbi, state: u32) -> bool {
    cmp(cpu, state, 2);
    if state as i32 <= 2 {
        return false;
    }
    cmp(cpu, state, 8);
    state as i32 <= 8
}

// Squad session getters. Each loads its default, then answers from the squad
// session in EDX when the life cycle is up and the session is active.

fn squad(cpu: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    let live = cpu.ecx as u8;
    test8(cpu, live);
    if live == 0 {
        return Ok(false);
    }
    cpu.edx = m.u32(SQUAD)?;
    cpu.ecx = m.u32(cpu.edx.wrapping_add(STATE))?;
    test(cpu, cpu.ecx);
    Ok(cpu.ecx != 0 && active(cpu, cpu.ecx))
}

/// MOV CL from the life cycle flag, then the getter's default in EAX.
fn defaults(cpu: &mut CpuAbi, m: &Guest, value: u32) -> Result<(), GuestFault> {
    set_cl(cpu, m.u8(LIVE)?);
    test(cpu, value);
    cpu.eax = value;
    Ok(())
}

/// A getter of one squad session word.
fn squad_word(
    cpu: &mut CpuAbi,
    m: &mut Guest,
    default: u32,
    offset: u32,
) -> Result<u32, GuestFault> {
    defaults(cpu, m, default)?;
    if squad(cpu, m)? {
        cpu.eax = m.u32(cpu.edx.wrapping_add(offset))?;
    }
    Ok(0)
}

fn start_mode(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    squad_word(cpu, m, 0, 0x49a4)
}

fn hopper(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    squad_word(cpu, m, u32::MAX, 0x49c8)
}

fn privacy_mode(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    squad_word(cpu, m, 0, 0x498c)
}

fn session_class(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    squad_word(cpu, m, u32::MAX, 0x18)
}

fn ui_state(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    defaults(cpu, m, 0)?;
    if squad(cpu, m)? {
        cpu.eax = cpu.edx.wrapping_add(0x49a1);
    }
    Ok(0)
}

fn countdown_delayed_reason(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    defaults(cpu, m, 0)?;
    if squad(cpu, m)? {
        let delayed = m.u8(cpu.edx.wrapping_add(0x49a8))?;
        set_cl(cpu, delayed);
        test8(cpu, delayed);
        if delayed != 0 {
            cpu.eax = m.u32(cpu.edx.wrapping_add(0x49b0))?;
        }
    }
    Ok(0)
}

/// AL: this console leads the squad session and its settings are open.
fn can_set_game_settings(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    set_cl(cpu, m.u8(LIVE)?);
    clear_al(cpu);
    if squad(cpu, m)? {
        cpu.ecx = m.u32(cpu.edx.wrapping_add(0x72d8))?;
        let host = m.u32(cpu.edx.wrapping_add(0x50))?;
        cmp(cpu, cpu.ecx, host);
        let leads = cpu.ecx == host;
        set_cl(cpu, leads.into());
        test8(cpu, leads.into());
        if leads {
            let settings = m.u32(cpu.edx.wrapping_add(0x4980))?;
            cmp(cpu, settings, 1);
            if settings == 1 {
                set_al(cpu, 1);
            }
        }
    }
    Ok(0)
}

// The life cycle's session.

/// The call to 0x597d0, which returns to `back`: stores the life cycle's
/// session through ESI and sets AL, when that session has a state.
fn current_session(cpu: &mut CpuAbi, m: &mut Guest, back: u32) -> Result<(), GuestFault> {
    m.set_u32(cpu.esp.wrapping_sub(4), back)?;
    let live = m.u8(LIVE)?;
    set_cl(cpu, live);
    test(cpu, 0);
    cpu.edx = 0;
    set_al(cpu, 0);
    test8(cpu, live);
    let life_cycle = m.u32(LIFE_CYCLE)?;
    if live != 0 {
        cpu.edx = life_cycle;
    }
    cpu.edx = dec(cpu, cpu.edx);
    cmp(cpu, cpu.edx, 8);
    if cpu.edx > 8 {
        return Ok(());
    }
    // States 1 to 6 are the squad's, 7 to 9 the target's.
    cpu.edx = u32::from(cpu.edx >= 6);
    let session = if cpu.edx == 0 { SQUAD } else { TARGET };
    clear_al(cpu);
    test8(cpu, live);
    if live == 0 {
        return Ok(());
    }
    cpu.ecx = m.u32(session)?;
    cpu.edx = m.u32(cpu.ecx.wrapping_add(STATE))?;
    test(cpu, cpu.edx);
    if cpu.edx == 0 {
        return Ok(());
    }
    test(cpu, cpu.esi);
    if cpu.esi != 0 {
        m.set_u32(cpu.esi, cpu.ecx)?;
    }
    set_al(cpu, 1);
    Ok(())
}

/// The call from inside a method that has moved ESP down `words`, with ESI
/// pointing at the slot its session goes to.
fn find(cpu: &mut CpuAbi, m: &mut Guest, words: u32, back: u32) -> Result<bool, GuestFault> {
    let entry = cpu.esp;
    cpu.esp = slot(cpu, words);
    let found = current_session(cpu, m, back);
    cpu.esp = entry;
    found?;
    let al = cpu.eax as u8;
    test8(cpu, al);
    Ok(al != 0)
}

/// PUSH ECX (the session's slot), PUSH ESI, PUSH EDI around the call.
fn find_session(cpu: &mut CpuAbi, m: &mut Guest, edi: u32, back: u32) -> Result<bool, GuestFault> {
    let out = slot(cpu, 1);
    m.set_u32(out, cpu.ecx)?;
    m.set_u32(slot(cpu, 2), cpu.esi)?;
    m.set_u32(slot(cpu, 3), cpu.edi)?;
    cpu.edi = edi;
    cpu.esi = out;
    m.set_u32(out, 0)?;
    find(cpu, m, 3, back)
}

/// POP EDI, POP ESI, POP ECX.
fn leave_session(cpu: &mut CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    cpu.edi = m.u32(slot(cpu, 3))?;
    cpu.esi = m.u32(slot(cpu, 2))?;
    cpu.ecx = m.u32(slot(cpu, 1))?;
    Ok(0)
}

fn game_variant(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    test(cpu, 0);
    if find_session(cpu, m, 0, 0x649d2)? {
        cpu.edx = m.u32(slot(cpu, 1))?;
        cpu.ecx = m.u32(cpu.edx.wrapping_add(STATE))?;
        if active(cpu, cpu.ecx) {
            cpu.eax = cpu.edx.wrapping_add(0x4db0);
            return leave_session(cpu, m);
        }
    }
    cpu.eax = cpu.edi;
    leave_session(cpu, m)
}

fn campaign_difficulty(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let found = find_session(cpu, m, u32::MAX, 0x64a27)?;
    if found {
        cpu.edx = m.u32(slot(cpu, 1))?;
        cpu.ecx = m.u32(cpu.edx.wrapping_add(STATE))?;
    }
    if found && active(cpu, cpu.ecx) {
        let difficulty = u16::from_le_bytes(m.read(cpu.edx.wrapping_add(0x5dd0))?);
        cpu.eax = 0xffff_0000 | u32::from(difficulty);
    } else {
        cpu.eax = cpu.eax & !0xffff | cpu.edi & 0xffff;
    }
    leave_session(cpu, m)
}

/// AL: a member of the life cycle's session has the identifier at EDI.
fn is_player_in_session(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let out = slot(cpu, 1);
    m.set_u32(out, cpu.ecx)?;
    m.set_u32(slot(cpu, 2), cpu.ebx)?;
    m.set_u32(slot(cpu, 3), cpu.esi)?;
    test(cpu, 0);
    cpu.ebx = 0;
    cpu.esi = out;
    m.set_u32(out, 0)?;
    let mut found = false;
    if find(cpu, m, 3, 0x64c82)? {
        cpu.eax = m.u32(out)?;
        cpu.ecx = m.u32(cpu.eax.wrapping_add(STATE))?;
        if active(cpu, cpu.ecx) {
            found = search_players(cpu, m)?;
        }
    }
    set_al(cpu, found.into());
    cpu.esi = m.u32(slot(cpu, 3))?;
    cpu.ebx = m.u32(slot(cpu, 2))?;
    cpu.ecx = m.u32(out)?;
    Ok(0)
}

/// The sixteen player slots, `0x13c` apart, under the mask at `+0x111c`.
fn search_players(cpu: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    cpu.esi = m.u32(cpu.eax.wrapping_add(0x111c))?;
    test(cpu, 0);
    cpu.ecx = 0;
    cpu.eax = cpu.eax.wrapping_add(0x1120);
    while cpu.ecx < 16 {
        cpu.edx = 1 << cpu.ecx;
        if cpu.esi & cpu.edx != 0 && cpu.eax != 0 && cpu.edi != 0 && same_player(cpu, m)? {
            return Ok(true);
        }
        cpu.ecx += 1;
        cpu.eax = cpu.eax.wrapping_add(0x13c);
        cmp(cpu, cpu.ecx, 16);
    }
    Ok(false)
}

/// The identifiers at EAX and EDI: two words, then two bits of the third.
fn same_player(cpu: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    for at in [0, 4] {
        cpu.edx = m.u32(cpu.eax.wrapping_add(at))?;
        let other = m.u32(cpu.edi.wrapping_add(at))?;
        cmp(cpu, cpu.edx, other);
        if cpu.edx != other {
            return Ok(false);
        }
    }
    cpu.edx = m.u32(cpu.eax.wrapping_add(8))? ^ m.u32(cpu.edi.wrapping_add(8))?;
    test(cpu, cpu.edx);
    test8(cpu, cpu.edx as u8 & 3);
    Ok(cpu.edx & 3 == 0)
}

/// EAX: the whole session's map status, the lowest percentage through the
/// argument.
fn global_precache_status(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    let out = cpu.esp.wrapping_add(4);
    m.set_u32(slot(cpu, 1), cpu.ebx)?;
    m.set_u32(slot(cpu, 2), cpu.ebp)?;
    cpu.ebp = m.u32(out)?;
    m.set_u32(slot(cpu, 3), cpu.esi)?;
    m.set_u32(slot(cpu, 4), cpu.edi)?;
    test(cpu, 0);
    cpu.ebx = 0;
    cpu.esi = out;
    m.set_u32(out, 0)?;
    cpu.edi = 0;
    if find(cpu, m, 4, 0x652b9)? {
        cpu.eax = m.u32(out)?;
        cpu.ecx = m.u32(cpu.eax.wrapping_add(STATE))?;
        if active(cpu, cpu.ecx) {
            peer_statuses(cpu, m)?;
        }
    }
    test(cpu, cpu.ebp);
    cpu.eax = cpu.edi;
    if cpu.ebp != 0 {
        m.set_u32(cpu.ebp, cpu.ebx)?;
    }
    cpu.edi = m.u32(slot(cpu, 4))?;
    cpu.esi = m.u32(slot(cpu, 3))?;
    cpu.ebp = m.u32(slot(cpu, 2))?;
    cpu.ebx = m.u32(slot(cpu, 1))?;
    Ok(4)
}

/// Each peer's status at `+0xe0`, `0x10c` apart: EDI takes a failure (1) at
/// once, else a load (2, lowest percentage in EBX) over a wait (3) over
/// ready (4).
fn peer_statuses(cpu: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    cpu.esi = m.u32(cpu.eax.wrapping_add(0x54))?;
    cpu.edx = 0;
    cpu.edi = 4;
    cpu.ebx = 100;
    if cpu.esi as i32 <= 0 {
        return Ok(());
    }
    cpu.ecx = cpu.eax.wrapping_add(0xe0);
    loop {
        cpu.eax = m.u32(cpu.ecx)?;
        match cpu.eax {
            1 => {
                cpu.edi = 1;
                cpu.ebx = 0;
                return Ok(());
            }
            3 if cpu.edi == 4 => cpu.edi = 3,
            2 => {
                cpu.edi = 2;
                cpu.eax = m.u32(cpu.ecx.wrapping_add(4))?;
                if cpu.ebx as i32 > cpu.eax as i32 {
                    cpu.ebx = cpu.eax;
                }
            }
            _ => {}
        }
        cpu.edx += 1;
        cpu.ecx = cpu.ecx.wrapping_add(0x10c);
        if cpu.edx as i32 >= cpu.esi as i32 {
            return Ok(());
        }
    }
}

/// AL: copies out whichever membership fields have somewhere to go.
fn membership(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = m.u32(cpu.edx.wrapping_add(STATE))?;
    clear_al(cpu);
    if !active(cpu, cpu.ecx) {
        return Ok(0x18);
    }
    test(cpu, cpu.esi);
    cpu.eax = m.u32(cpu.edx.wrapping_add(0x72d8))?;
    cpu.ecx = m.u32(cpu.edx.wrapping_add(0x40))?;
    if cpu.esi != 0 {
        m.set_u32(slot(cpu, 1), cpu.ebp)?;
        let first = m.u32(cpu.edx.wrapping_add(0x4c))?;
        m.set_u32(cpu.esi, first)?;
    }
    for (out, value) in [(cpu.edi, cpu.eax), (cpu.ebx, cpu.ecx)] {
        test(cpu, out);
        if out != 0 {
            m.set_u32(out, value)?;
        }
    }
    for (n, field) in [(1, 0x50), (2, 0x54)] {
        cpu.eax = arg(cpu, m, n)?;
        test(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.ecx = m.u32(cpu.edx.wrapping_add(field))?;
            m.set_u32(cpu.eax, cpu.ecx)?;
        }
    }
    cpu.eax = arg(cpu, m, 3)?;
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.ecx = cpu.edx.wrapping_add(0x58);
        m.set_u32(cpu.eax, cpu.ecx)?;
    }
    for (n, field) in [(4, 0x1118), (5, 0x111c)] {
        cpu.eax = arg(cpu, m, n)?;
        test(cpu, cpu.eax);
        if cpu.eax != 0 {
            cpu.ecx = m.u32(cpu.edx.wrapping_add(field))?;
            m.set_u32(cpu.eax, cpu.ecx)?;
        }
    }
    cpu.eax = arg(cpu, m, 6)?;
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        add_flags(cpu, cpu.edx, 0x1120);
        cpu.edx = cpu.edx.wrapping_add(0x1120);
        m.set_u32(cpu.eax, cpu.edx)?;
    }
    set_al(cpu, 1);
    Ok(0x18)
}

// The interface and its local users.

/// AL: the identifiers at ECX and EDX name one user, or with a zero argument
/// share their first two words.
fn users_identical(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    clear_al(cpu);
    test(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        return Ok(4);
    }
    test(cpu, cpu.edx);
    if cpu.edx == 0 {
        return Ok(4);
    }
    let [exact] = m.read(cpu.esp.wrapping_add(4))?;
    set_al(cpu, exact);
    m.set_u32(slot(cpu, 1), cpu.esi)?;
    cpu.esi = m.u32(cpu.edx)?;
    test8(cpu, exact);
    cpu.eax = m.u32(cpu.ecx)?;
    cmp(cpu, cpu.eax, cpu.esi);
    let mut same = cpu.eax == cpu.esi;
    if same && exact != 0 {
        cpu.eax = m.u32(cpu.ecx.wrapping_add(4))?;
        let other = m.u32(cpu.edx.wrapping_add(4))?;
        cmp(cpu, cpu.eax, other);
        same = cpu.eax == other;
        if same {
            cpu.ecx = m.u32(cpu.ecx.wrapping_add(8))? ^ m.u32(cpu.edx.wrapping_add(8))?;
            test(cpu, cpu.ecx);
            test8(cpu, cpu.ecx as u8 & 3);
            same = cpu.ecx & 3 == 0;
        }
    } else if same {
        cpu.ecx = m.u32(cpu.ecx.wrapping_add(4))?;
        let other = m.u32(cpu.edx.wrapping_add(4))?;
        cmp(cpu, cpu.ecx, other);
        same = cpu.ecx == other;
    }
    if same {
        set_al(cpu, 1);
    } else {
        clear_al(cpu);
    }
    cpu.esi = m.u32(slot(cpu, 1))?;
    Ok(4)
}

fn initialize(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    m.set_u32(slot(cpu, 1), cpu.edi)?;
    test(cpu, 0);
    cpu.eax = 0;
    cpu.ecx = INTERFACE_WORDS;
    cpu.edi = INTERFACE;
    stos(cpu, m)?;
    cpu.eax = arg(cpu, m, 1)?;
    m.set_u32(SESSIONS, cpu.eax)?;
    set_al(cpu, 1);
    m.set_u8(INTERFACE, 1)?;
    m.set_u32(0x4c_d900, u32::MAX)?;
    cpu.edi = m.u32(slot(cpu, 1))?;
    Ok(4)
}

fn reset(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    m.set_u32(slot(cpu, 1), cpu.ebx)?;
    test(cpu, 0);
    cpu.ebx = 0;
    let user = cpu.eax;
    m.set_u32(user.wrapping_mul(4).wrapping_add(0x4c_dc50), 0)?;
    cpu.ecx = user.wrapping_add(0x4c_d9d0);
    cpu.eax = user.wrapping_mul(4).wrapping_add(0x4c_d9b8);
    for _ in 0..4 {
        m.set_u32(cpu.eax.wrapping_sub(0xc), 0)?;
        m.set_u32(cpu.eax, 0)?;
        m.set_u32(cpu.eax.wrapping_add(0xc), 0)?;
        m.set_u8(cpu.ecx, 0)?;
        cpu.eax = cpu.eax.wrapping_add(USER);
        add_flags(cpu, cpu.ecx, USER);
        cpu.ecx = cpu.ecx.wrapping_add(USER);
    }
    cpu.edx = dec(cpu, 1);
    cpu.ebx = m.u32(slot(cpu, 1))?;
    Ok(0)
}

fn remove_local_user(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    m.set_u32(slot(cpu, 1), cpu.edi)?;
    cpu.edi = user_offset(cpu, cpu.edx);
    add_flags(cpu, cpu.edi, USERS);
    cpu.edi = cpu.edi.wrapping_add(USERS);
    cpu.ecx = USER / 4;
    test(cpu, 0);
    cpu.eax = 0;
    stos(cpu, m)?;
    cpu.edi = m.u32(slot(cpu, 1))?;
    Ok(0)
}

/// AL: copies the identifier of local user ECX to EDX, if it is in use.
fn local_user_identifier(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.ecx = user_offset(cpu, cpu.ecx);
    m.set_u32(slot(cpu, 1), cpu.ebx)?;
    let [used] = m.read(cpu.ecx.wrapping_add(USERS))?;
    clear_al(cpu);
    test8(cpu, used);
    if used != 0 {
        cpu.eax = cpu.ecx.wrapping_add(USERS + 1);
        for at in [0, 4] {
            cpu.ecx = m.u32(cpu.eax.wrapping_add(at))?;
            m.set_u32(cpu.edx.wrapping_add(at), cpu.ecx)?;
        }
        cpu.eax = m.u32(cpu.eax.wrapping_add(8))?;
        m.set_u32(cpu.edx.wrapping_add(8), cpu.eax)?;
        set_al(cpu, 1);
    }
    Ok(0)
}

/// AL: copies local user EDX's team to ECX, properties to the argument and
/// last word to EBX, each where given.
fn local_user_properties(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.edx = user_offset(cpu, cpu.edx);
    clear_al(cpu);
    let [used] = m.read(cpu.edx.wrapping_add(USERS))?;
    sub_flags(cpu, used.into(), 0, 8);
    m.set_u32(slot(cpu, 1), cpu.edi)?;
    cpu.edi = arg(cpu, m, 1)?;
    if used != 0 {
        test(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            cpu.eax = m.u32(cpu.edx.wrapping_add(USERS + 0x10))?;
            m.set_u32(cpu.ecx, cpu.eax)?;
        }
        test(cpu, cpu.edi);
        if cpu.edi != 0 {
            m.set_u32(slot(cpu, 2), cpu.esi)?;
            cpu.esi = cpu.edx.wrapping_add(USERS + 0x14);
            cpu.ecx = PROPERTY_WORDS;
            movs(cpu, m)?;
            cpu.esi = m.u32(slot(cpu, 2))?;
        }
        test(cpu, cpu.ebx);
        if cpu.ebx != 0 {
            cpu.ecx = m.u32(cpu.edx.wrapping_add(USERS + 0xa4))?;
            m.set_u32(cpu.ebx, cpu.ecx)?;
        }
        set_al(cpu, 1);
    }
    cpu.edi = m.u32(slot(cpu, 1))?;
    Ok(4)
}

fn set_local_user_properties(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    cpu.eax = user_offset(cpu, cpu.eax);
    m.set_u32(slot(cpu, 1), cpu.esi)?;
    let source = arg(cpu, m, 1)?;
    m.set_u32(slot(cpu, 2), cpu.edi)?;
    cpu.esi = source;
    m.set_u32(cpu.eax.wrapping_add(USERS + 0x10), cpu.ecx)?;
    cpu.edi = cpu.eax.wrapping_add(USERS + 0x14);
    cpu.ecx = PROPERTY_WORDS;
    movs(cpu, m)?;
    cpu.edi = m.u32(slot(cpu, 2))?;
    m.set_u32(cpu.eax.wrapping_add(USERS + 0xa4), cpu.edx)?;
    cpu.esi = m.u32(slot(cpu, 1))?;
    Ok(4)
}

/// EAX: this console's map status, its percentage through EAX.
fn local_precache_status(cpu: &mut CpuAbi, m: &mut Guest) -> Result<u32, GuestFault> {
    test(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.ecx = m.u32(PRECACHE_PROGRESS)?;
        m.set_u32(cpu.eax, cpu.ecx)?;
    }
    cpu.eax = m.u32(PRECACHE)?;
    Ok(0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|method| method.entry)
}

/// The one call these make, to the session picker, is done here.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

fn invoke(run: Run, cpu: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let pop = run(cpu, m)?;
    m.ret(cpu, pop)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|method| method.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown session interface method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate session interface method at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected session interface method at {entry:#x}"
        );
        let run = method.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            invoke(run, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
