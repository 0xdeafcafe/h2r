//! The typed broad-phase handler and its embedded null listener.

use crate::callback_abi::{Site, site};
use crate::shape_math::{M, Step, run};

#[cfg(test)]
mod tests;

const NULL_LISTENER_OFFSET: u32 = 0x100;

pub(crate) static SITES: [Site; 2] = [
    site(
        0x37_28b0,
        11,
        0x9944_6c89_9868_d76c,
        |pc, c, g| run(destroy, pc, c, g),
        &[],
    ),
    site(
        0x37_2a40,
        56,
        0x9aa0_83ea_ef79_3d11,
        |pc, c, g| run(construct, pc, c, g),
        &[],
    ),
];

fn destroy(m: &mut M, pc: u32) -> Step {
    m.w32(pc, m.c.ecx.wrapping_add(NULL_LISTENER_OFFSET), 0x41_387c)?;
    m.ret(0x37_28ba, 0)
}

/// All pairs of collision types initially use the embedded null listener.
fn construct(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.c.ecx;
    m.push(pc + 2, m.c.esi)?;
    m.c.esi = m.c.eax.wrapping_add(NULL_LISTENER_OFFSET);
    m.push(pc + 9, m.c.edi)?;
    m.w32(0x37_2a4a, m.c.esi, 0x43_e534)?;
    m.c.edx = m.c.eax.wrapping_add(8);
    m.c.edi = 8;
    let stores = [
        0x37_2a58, 0x37_2a5b, 0x37_2a5e, 0x37_2a60, 0x37_2a63, 0x37_2a66, 0x37_2a69, 0x37_2a6c,
    ];
    loop {
        let row = m.c.edx.wrapping_sub(8);
        for (index, store) in stores.into_iter().enumerate() {
            m.w32(store, row.wrapping_add(4 * index as u32), m.c.esi)?;
        }
        m.c.edx = m.add(m.c.edx, 0x20);
        m.c.edi = m.dec(m.c.edi);
        if m.zero_flag() {
            break;
        }
    }
    m.c.edi = m.pop(0x37_2a75)?;
    m.c.esi = m.pop(0x37_2a76)?;
    m.ret(0x37_2a77, 0)
}
