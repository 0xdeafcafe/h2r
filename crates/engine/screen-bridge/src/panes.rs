//! Friends, recent players and clan members share the active-pane test.
//! The two live lists refresh their rows when the source revision changes.
use crate::callback_abi::{
    Site, call, inc_flags, logic_flags, pop_at, push_at, read, ret, site, sub_flags, write,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

const FRIENDS: u32 = 0x46e7bc;
const CLAN: u32 = 0x46e7c0;
const SHOW: u32 = 0x24bb9c;
const UPDATE: u32 = 0x24bd61;
const REFRESH: u32 = 0x24c0c4;

pub(crate) const CALLEES: [(u32, u32); 3] = [(SHOW, 0), (UPDATE, 0), (REFRESH, 0)];
pub(crate) const REFERENCES: [u32; 0] = [];
pub(crate) const SITES: [Site; 7] = [
    site(0x2b2d81, 25, 0xbc64501f24836def, active::<0x688>, &[]),
    site(0x2b2e19, 24, 0x37bf040f878c33f3, init::<FRIENDS>, &[]),
    site(
        0x2b2e31,
        58,
        0xc1277d25b841de96,
        update::<FRIENDS, 0x2b2e31>,
        &[0x2b2e5a],
    ),
    site(0x2b3923, 25, 0x6859f98653e5e6a0, active::<0x29a8>, &[]),
    site(0x2b3efc, 25, 0xc46b33010b929271, active::<0x1818>, &[]),
    site(0x2b3f78, 24, 0xb531548d42cc941b, init::<CLAN>, &[]),
    site(
        0x2b3f90,
        58,
        0xf79ebd7db4678a26,
        update::<CLAN, 0x2b3f90>,
        &[0x2b3fb9],
    ),
];

type Exit = Result<TransferAbi, GuestFault>;

fn active<const OFFSET: u32>(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = c.ecx.wrapping_add(OFFSET);
    logic_flags(c, c.eax);
    let selected = c.eax != 0 && c.eax == read(c, m, pc + 10, c.ecx.wrapping_add(0x684))?;
    c.eax = u32::from(selected);
    logic_flags(c, 0);
    if selected {
        inc_flags(c, 0);
    }
    ret(c, m, pc + if selected { 21 } else { 24 }, 0)
}

/// OR with -1 still reads memory. Commit flags only after the store.
fn invalidate(pc: u32, c: &mut CpuAbi, m: &mut Guest, list: u32) -> Result<(), GuestFault> {
    let at = list.wrapping_add(0x4ac);
    read(c, m, pc, at)?;
    write(c, m, pc, at, u32::MAX)?;
    logic_flags(c, u32::MAX);
    Ok(())
}

fn init<const SOURCE: u32>(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = read(c, m, pc, SOURCE)?;
    invalidate(pc + 5, c, m, c.ecx)?;
    write(c, m, pc + 12, c.ecx.wrapping_add(0x70), c.eax)?;
    c.eip = pc + 15;
    m.set_u8(c.ecx.wrapping_add(0x7f), 0)?;
    Ok(TransferAbi::jump(SHOW))
}

fn update<const SOURCE: u32, const START: u32>(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == START {
        c.eax = read(c, m, pc, SOURCE)?;
        push_at(c, m, pc + 5, c.ebx)?;
        c.ebx = c.ecx;
        write(c, m, pc + 8, c.ebx.wrapping_add(0x70), c.eax)?;
        c.ecx = read(c, m, pc + 11, SOURCE)?;
        logic_flags(c, c.ecx);
        if c.ecx == 0 {
            invalidate(pc + 43, c, m, c.ebx)?;
        } else {
            c.ecx = read(c, m, pc + 21, c.ecx.wrapping_add(0x3c))?;
            c.eax = c.ebx.wrapping_add(0x4ac);
            let revision = read(c, m, pc + 30, c.eax)?;
            sub_flags(c, revision, c.ecx, 32);
            if revision != c.ecx {
                write(c, m, pc + 34, c.eax, c.ecx)?;
                return call(c, m, pc + 36, REFRESH, pc + 41);
            }
        }
    }
    c.ecx = c.ebx;
    c.ebx = pop_at(c, m, START + 52)?;
    Ok(TransferAbi::jump(UPDATE))
}

#[cfg(test)]
mod tests;
