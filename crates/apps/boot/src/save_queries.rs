//! Saved game file metadata: the entry cache and tracked list, content type
//! maps, built-in names and the wide string length under them. Run natively
//! with retail's registers, flags and stack bytes.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:save_query";
pub(crate) const NAME: &str = "Saved game query";

/// `[0x51ea14]`: the enumerated save cache, null before it is built.
const CACHE: u32 = 0x0051_ea14;
/// The tracked saves: `[0x55c160]` rows of an id and 64 bytes of metadata.
const TRACKED_COUNT: u32 = 0x0055_c160;
const TRACKED: u32 = 0x0055_c164;
const TRACKED_SIZE: u32 = 0x44;
const NONE: u32 = u32::MAX;

type Body = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

#[derive(Clone, Copy)]
enum Port {
    Body(Body),
    /// A jump table of `len` arms that each load EAX and return.
    Table {
        table: u32,
        len: u32,
        index: Index,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Index {
    /// `jmp [table + eax * 4]`.
    Direct,
    /// `dec eax` first.
    Decrement,
    /// `dec eax; cmp eax, 7; ja default` first: the label by language.
    Bounded,
}

const fn label(table: u32) -> Port {
    Port::Table {
        table,
        len: 8,
        index: Index::Bounded,
    }
}

/// Entry, retail length, FNV-1a of those bytes, port.
#[rustfmt::skip]
const PORTS: &[(u32, usize, u32, Port)] = &[
    (0x0021_6800, 175, 0x66c7_fa0e, Port::Body(cached_entry)),
    (0x0021_6ab0,   7, 0xa107_441e, Port::Table { table: 0x0021_6ae4, len: 7, index: Index::Direct }),
    (0x0021_6b00,   8, 0x2ed6_b89f, Port::Table { table: 0x0021_6b30, len: 9, index: Index::Decrement }),
    (0x0021_6b60, 111, 0x20f5_2181, Port::Body(file_name)),
    (0x0021_6bd0, 108, 0xade3_7843, Port::Body(display_id)),
    (0x0021_72a0,  91, 0x0f4b_0c74, Port::Body(remove_tracked)),
    (0x0021_7620,  13, 0xbeee_e560, label(0x0021_7658)),
    (0x0021_7680,  13, 0xdf42_67fa, label(0x0021_76b4)),
    (0x0021_76e0,  13, 0xdb01_9be1, label(0x0021_7714)),
    (0x0021_7740,  13, 0x0378_2e01, label(0x0021_7774)),
    (0x0021_77a0,  13, 0x170f_f017, label(0x0021_77cc)),
    (0x0021_77f0,  13, 0xcb20_2f04, label(0x0021_7818)),
    (0x0021_7840,  13, 0x788c_85e4, label(0x0021_7874)),
    (0x0021_78a0,  13, 0xa240_4c84, label(0x0021_78d4)),
    (0x0021_7900,  13, 0x84b2_cb6b, label(0x0021_7934)),
    (0x0021_7960,  13, 0xc676_128b, label(0x0021_7994)),
    (0x0021_79c0,  13, 0xdf6e_06ee, label(0x0021_7a00)),
    (0x0021_7a20,  13, 0x42b5_7df4, label(0x0021_7a58)),
    (0x0021_7b70,  67, 0xb518_7005, Port::Body(wide_length)),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.0)
}

/// A table arm runs inline, so no port needs another body lifted.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

/// What one jump table target does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arm {
    /// `mov eax, imm32; ret`.
    Load(u32),
    /// `xor eax, eax; ret`.
    Zero,
    /// A hole in the table: retail jumps to address zero.
    Hole,
}

impl Arm {
    fn bind(bytes: &[u8]) -> Option<Self> {
        match *bytes {
            [0xb8, a, b, c, d, 0xc3, ..] => Some(Self::Load(u32::from_le_bytes([a, b, c, d]))),
            [0x33, 0xc0, 0xc3, ..] => Some(Self::Zero),
            _ => None,
        }
    }
}

struct Table {
    address: u32,
    index: Index,
    arms: Vec<Arm>,
    default: Option<Arm>,
}

impl Table {
    fn bind(x: &Xbe<'_>, entry: u32, address: u32, len: u32, index: Index) -> Result<Self> {
        let arm = |at: u32| -> Result<Arm> {
            Arm::bind(x.bytes_at(at, 6)?).ok_or_else(|| anyhow::anyhow!("unexpected table arm at {at:#x}"))
        };
        let arms = (0..len)
            .map(|i| {
                let target = u32::from_le_bytes(x.bytes_at(address + 4 * i, 4)?.try_into()?);
                if target == 0 { Ok(Arm::Hole) } else { arm(target) }
            })
            .collect::<Result<_>>()?;
        let default = if index == Index::Bounded {
            // `ja rel8` ends at entry + 6.
            let rel = x.bytes_at(entry + 5, 1)?[0] as i8;
            Some(arm((entry + 6).wrapping_add_signed(rel.into()))?)
        } else {
            None
        };
        Ok(Self {
            address,
            index,
            arms,
            default,
        })
    }

    fn run(&self, c: &mut CpuAbi, m: &Guest) -> Result<TransferAbi, GuestFault> {
        if self.index != Index::Direct {
            // `dec` keeps CF.
            let carry = c.eflags & 1;
            sub_flags(c, c.eax, 1, 32);
            c.eflags = (c.eflags & !1) | carry;
            c.eax = c.eax.wrapping_sub(1);
        }
        let mut arm = None;
        if let Some(default) = self.default {
            sub_flags(c, c.eax, 7, 32);
            if c.eax > 7 {
                arm = Some(default);
            }
        }
        match arm.or_else(|| self.arms.get(c.eax as usize).copied()) {
            Some(Arm::Load(value)) => c.eax = value,
            Some(Arm::Zero) => {
                c.eax = 0;
                logic_flags(c, 0);
            }
            Some(Arm::Hole) => return Ok(TransferAbi::jump(0)),
            // Past the table retail still jumps through whatever follows it.
            None => {
                let target = m.u32(self.address.wrapping_add(c.eax.wrapping_mul(4)))?;
                return Ok(TransferAbi::jump(target));
            }
        }
        m.ret(c, 0)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let &(_, len, hash, port) = PORTS
            .iter()
            .find(|port| port.0 == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown saved game query at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate saved game query at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, len)?) == hash,
            "unexpected saved game query at {entry:#x}"
        );
        match port {
            Port::Body(body) => {
                dispatch.register_override(entry, NAME, move |cpu, ctx, _| body(cpu, &mut ctx.memory()));
            }
            Port::Table { table, len, index } => {
                let table = Table::bind(x, entry, table, len, index)?;
                dispatch.register_override(entry, NAME, move |cpu, ctx, _| table.run(cpu, &ctx.memory()));
            }
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn set_al(c: &mut CpuAbi, v: u8) {
    c.eax = (c.eax & !0xff) | u32::from(v);
}

/// The dword string step: down with DF set.
fn step(c: &CpuAbi) -> u32 {
    if c.eflags & 0x400 != 0 { 4_u32.wrapping_neg() } else { 4 }
}

/// `rep movsd`, `count` dwords from ESI to EDI.
fn copy(c: &mut CpuAbi, m: &mut Guest, count: u32) -> Result<(), GuestFault> {
    let step = step(c);
    c.ecx = count;
    while c.ecx != 0 {
        let value = m.u32(c.esi)?;
        m.set_u32(c.edi, value)?;
        (c.esi, c.edi, c.ecx) = (c.esi.wrapping_add(step), c.edi.wrapping_add(step), c.ecx - 1);
    }
    Ok(())
}

/// The id in EDX against the built cache: its block, then its row.
fn from_cache(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let id = c.edx;
    c.ecx = id >> 21;
    let outside = c.ecx as u8 & 1;
    logic_flags(c, u32::from(outside));
    if outside != 0 {
        return Ok(());
    }
    c.ecx = ((id as i32) >> 8) as u32 & 0x1fff;
    let block = ((id as i32) >> 4) as u32 & 0xf;
    c.edx = (block * 0x0004_0004).wrapping_add(c.esi).wrapping_add(0xbef8);
    // The block's last index. Retail's `jge` here tests the index, which is
    // never negative.
    c.esi = m.u32(c.edx)?.wrapping_sub(1);
    sub_flags(c, c.ecx, c.esi, 32);
    if c.ecx as i32 > c.esi as i32 {
        sub_flags(c, c.esi, c.ecx, 32);
        return Ok(());
    }
    c.ecx <<= 6;
    // `shl ecx, 6`: no bit is carried out, and OF is undefined.
    logic_flags(c, c.ecx);
    c.eflags_defined &= !(1 << 11);
    c.esi = c.ecx.wrapping_add(c.edx).wrapping_add(4);
    copy(c, m, 0x10)?;
    set_al(c, 1);
    Ok(())
}

/// The id in EDX against the tracked list, while the cache is not built.
fn from_tracked(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let enabled = m.u8(0x0055_c14f)?;
    c.ecx = (c.ecx & !0xff) | u32::from(enabled);
    logic_flags(c, enabled as i8 as u32);
    if enabled == 0 {
        return Ok(());
    }
    let saved = c.ebp;
    push(c, m, saved)?;
    c.ebp = m.u32(TRACKED_COUNT)?;
    c.esi = 0;
    logic_flags(c, c.ebp);
    if c.ebp as i32 > 0 {
        let saved = c.ebx;
        push(c, m, saved)?;
        c.ebx = TRACKED;
        loop {
            c.ecx = m.u32(c.ebx)?;
            sub_flags(c, c.ecx, NONE, 32);
            if c.ecx != NONE {
                sub_flags(c, c.ecx, c.edx, 32);
                if c.ecx == c.edx {
                    let offset = c.esi.wrapping_mul(TRACKED_SIZE);
                    add_flags(c, offset, TRACKED + 4);
                    c.esi = offset.wrapping_add(TRACKED + 4);
                    copy(c, m, 0x10)?;
                    set_al(c, 1);
                    break;
                }
            }
            // The `inc` and `add` flags give way to the `cmp`.
            c.esi = c.esi.wrapping_add(1);
            c.ebx = c.ebx.wrapping_add(TRACKED_SIZE);
            sub_flags(c, c.esi, c.ebp, 32);
            if c.esi as i32 >= c.ebp as i32 {
                break;
            }
        }
        c.ebx = pop(c, m)?;
    }
    c.ebp = pop(c, m)?;
    Ok(())
}

/// `0x216800(eax = out, edx = id) -> al`: copies the save's 64 bytes.
fn cached_entry(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.esi;
    push(c, m, saved)?;
    c.esi = m.u32(CACHE)?;
    let saved = c.edi;
    push(c, m, saved)?;
    c.edi = c.eax;
    set_al(c, 0);
    logic_flags(c, c.esi);
    if c.esi != 0 {
        from_cache(c, m)?;
    } else {
        from_tracked(c, m)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// An eleven entry table built on the stack, indexed by the content type in
/// ECX. `xor eax, eax` or a load of the default precedes it in retail.
fn by_content_type(c: &mut CpuAbi, m: &mut Guest, values: [u32; 11]) -> Result<TransferAbi, GuestFault> {
    let entry_esp = c.esp;
    let base = entry_esp.wrapping_sub(0x2c);
    for (i, value) in (0..).zip(values) {
        m.set_u32(base.wrapping_add(4 * i), value)?;
    }
    if c.ecx < 11 {
        c.eax = m.u32(base.wrapping_add(4 * c.ecx))?;
    }
    add_flags(c, base, 0x2c);
    c.esp = entry_esp;
    m.ret(c, 0)
}

/// `0x216b60(ecx = content type) -> eax`: its file name.
fn file_name(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = 0x0045_0c8c;
    by_content_type(
        c,
        m,
        [
            0x0045_6f98,
            0x0045_6f90,
            0x0045_6f88,
            0x0045_6f80,
            0x0045_6f78,
            0x0045_6540,
            0x0045_6f6c,
            0x0045_6f68,
            0x0045_6f60,
            0x0045_2a48,
            0x0045_6f54,
        ],
    )
}

/// `0x216bd0(ecx = content type) -> eax`: its label's string id.
fn display_id(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = 0;
    by_content_type(
        c,
        m,
        [
            0x1b00_06e9,
            0x1300_06ea,
            0x1100_06eb,
            0x1100_06ec,
            0x1400_06ed,
            0x1700_06ee,
            0x1700_06ef,
            0x1000_06f0,
            0x1400_06f1,
            0x1800_06f2,
            0x1500_06f3,
        ],
    )
}

/// `0x2172a0(eax = id)`: drops the tracked save, moving the last row over it.
fn remove_tracked(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.edx = m.u32(TRACKED_COUNT)?;
    let (esi, edi) = (c.esi, c.edi);
    push(c, m, esi)?;
    push(c, m, edi)?;
    c.edi = 0;
    logic_flags(c, c.edx);
    c.esi = c.eax;
    if c.edx as i32 > 0 {
        c.ecx = TRACKED;
        loop {
            c.eax = m.u32(c.ecx)?;
            sub_flags(c, c.eax, NONE, 32);
            if c.eax != NONE {
                sub_flags(c, c.eax, c.esi, 32);
                if c.eax == c.esi {
                    remove_row(c, m)?;
                    break;
                }
            }
            c.edi = c.edi.wrapping_add(1);
            c.ecx = c.ecx.wrapping_add(TRACKED_SIZE);
            sub_flags(c, c.edi, c.edx, 32);
            if c.edi as i32 >= c.edx as i32 {
                break;
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Removes row EDI of the EDX tracked rows.
fn remove_row(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.esi = c.edx.wrapping_sub(1);
    sub_flags(c, c.edi, c.esi, 32);
    if c.edi != c.esi {
        c.esi = c.esi.wrapping_mul(TRACKED_SIZE).wrapping_add(TRACKED);
        let offset = c.edi.wrapping_mul(TRACKED_SIZE);
        add_flags(c, offset, TRACKED);
        c.edi = offset.wrapping_add(TRACKED);
        copy(c, m, 0x11)?;
        c.edx = m.u32(TRACKED_COUNT)?;
    }
    // `dec` keeps CF.
    let carry = c.eflags & 1;
    sub_flags(c, c.edx, 1, 32);
    c.eflags = (c.eflags & !1) | carry;
    c.edx = c.edx.wrapping_sub(1);
    m.set_u32(TRACKED_COUNT, c.edx)
}

/// `0x217b70(ecx = string) -> eax`: its UTF-16 length, to at most 255.
fn wide_length(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = 0;
    c.ecx = c.ecx.wrapping_add(4);
    'scan: loop {
        // Five characters a round.
        for step in 0..5_u32 {
            let unit = m.u16(c.ecx.wrapping_add(2 * step).wrapping_sub(4))?;
            sub_flags(c, u32::from(unit), 0, 16);
            if unit == 0 {
                // `inc` or `add`; the first character returns on the `cmp`.
                if step != 0 {
                    add_flags(c, c.eax, step);
                    c.eax += step;
                }
                break 'scan;
            }
        }
        c.eax += 5;
        c.ecx = c.ecx.wrapping_add(10);
        sub_flags(c, c.eax, 0xff, 32);
        if c.eax >= 0xff {
            break;
        }
    }
    m.ret(c, 0)
}

#[cfg(test)]
mod tests;
