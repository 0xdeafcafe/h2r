//! The animation manager's record initialisers `0x1cafc0` (one `0x84`-byte
//! block of four channel records and a tail) and `0x1caed0` (the same, with
//! its own earlier stores, then a tail jump to `0x1cafc0`). Not collision
//! code: `object_new` (`0x000b80e0`) builds the manager's block with them
//! (`docs/live/web/replay-fidelity.md`, "manager"); they live with the other
//! register-level leaf ports because the ABI layer is here.
//!
//! Both leave `ecx` all ones, `edx` zero, `xmm0` zero and `xmm1` the
//! constant at `0x45dbc0` (movss, so the upper lanes are clear), with the
//! flags of `xor edx, edx`.
use crate::glue::{Memory, Result, logic_flags, pop, push, ret};
use runtime::{CpuAbi, GuestFault};

type Fault<T> = std::result::Result<T, GuestFault>;

/// The dword the records' "none" fields take, and the constant `xmm1`.
const NONE: u32 = u32::MAX;
const CONSTANT: u32 = 0x0045_dbc0;

/// One store: offset from the record and the value, as `(width, value)`.
type Store = (u32, u8, u32);

fn put(g: &mut impl Memory, base: u32, stores: &[Store]) -> Fault<()> {
    for &(off, width, v) in stores {
        let at = base.wrapping_add(off);
        match width {
            1 => g.set_u8(at, v as u8)?,
            2 => g.set_u16(at, v as u16)?,
            _ => g.set_u32(at, v)?,
        }
    }
    Ok(())
}

/// `0x1cafc0`: `eax` the record, no arguments, `ret 0`.
pub mod record {
    use super::*;
    pub const ENTRY: u32 = 0x001c_afc0;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                body(c, g)?;
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: animation record: entered at {pc:#x}"),
        }
    }

    /// The stores and registers, up to the `ret`.
    pub(super) fn body(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<()> {
        let one = g.u32(CONSTANT)?;
        c.xmm[0] = [0; 16];
        c.xmm[1] = u128::from(one).to_le_bytes();
        c.ecx = NONE;
        c.edx = 0;
        logic_flags(c, 0);
        let n = NONE;
        // The order retail stores them in is kept.
        let stores: [Store; 56] = [
            (0x00, 4, n), (0x04, 2, n), (0x06, 2, n), (0x1c, 4, 0),
            (0x10, 1, 0), (0x11, 1, 0), (0x12, 2, 0), (0x18, 4, one),
            (0x14, 2, 0), (0x16, 2, 0), (0x08, 4, n), (0x0e, 2, n),
            (0x0c, 1, n), (0x0d, 1, n),
            (0x20, 4, n), (0x24, 2, n), (0x26, 2, n), (0x3c, 4, 0),
            (0x30, 1, 0), (0x31, 1, 0), (0x32, 2, 0), (0x38, 4, one),
            (0x34, 2, 0), (0x36, 2, 0), (0x28, 4, n), (0x2e, 2, n),
            (0x2c, 1, n), (0x2d, 1, n),
            (0x40, 4, n), (0x44, 2, n), (0x46, 2, n), (0x5c, 4, 0),
            (0x50, 1, 0), (0x51, 1, 0), (0x52, 2, 0), (0x58, 4, one),
            (0x54, 2, 0), (0x56, 2, 0), (0x48, 4, n), (0x4e, 2, n),
            (0x4c, 1, n), (0x4d, 1, n),
            (0x6c, 2, 0), (0x6e, 2, 0), (0x68, 4, n),
            (0x65, 1, 0), (0x64, 1, 0), (0x67, 1, 0), (0x61, 1, 0),
            (0x60, 1, 0), (0x63, 1, 0),
            (0x70, 4, n), (0x7c, 4, n), (0x74, 4, n), (0x78, 4, n),
            (0x80, 4, 0),
        ];
        put(g, c.eax, &stores)
    }
}

/// `0x1caed0`: `eax` the record, no arguments, `ret 0`.
pub mod records {
    use super::*;
    pub const ENTRY: u32 = 0x001c_aed0;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                let one = g.u32(CONSTANT)?;
                c.xmm[0] = [0; 16];
                c.xmm[1] = u128::from(one).to_le_bytes();
                c.edx = NONE;
                let n = NONE;
                let base = c.eax;
                put(g, base, &[
                    (0x04, 2, n), (0x06, 2, n), (0x00, 4, n), (0x04, 2, n), (0x06, 2, n),
                    (0x1c, 4, 0), (0x18, 4, one), (0x08, 4, n), (0x0e, 2, n),
                    (0x0c, 1, n), (0x0d, 1, n),
                ])?;
                push(c, g, c.ebx)?;
                c.ebx = 0;
                logic_flags(c, 0);
                put(g, base, &[
                    (0x10, 1, 0), (0x11, 1, 0), (0x12, 2, 0), (0x14, 2, 0), (0x16, 2, 0),
                    (0x24, 2, n), (0x26, 2, n), (0x20, 4, n), (0x24, 2, n), (0x26, 2, n),
                    (0x30, 1, 0), (0x31, 1, 0), (0x32, 2, 0), (0x34, 2, 0), (0x36, 2, 0),
                    (0x3c, 4, 0), (0x38, 4, one), (0x28, 4, n), (0x2e, 2, n),
                    (0x2c, 1, n), (0x2d, 1, n),
                    (0x44, 2, n), (0x46, 2, n), (0x40, 4, n), (0x44, 2, n), (0x46, 2, n),
                    (0x50, 1, 0), (0x51, 1, 0), (0x52, 2, 0), (0x54, 2, 0), (0x56, 2, 0),
                    (0x5c, 4, 0), (0x58, 4, one), (0x48, 4, n), (0x4e, 2, n),
                    (0x4c, 1, n), (0x4d, 1, n),
                    (0x60, 1, 0), (0x61, 1, 0), (0x62, 1, 0), (0x63, 1, 0),
                    (0x64, 1, 0), (0x65, 1, 0), (0x66, 1, 0), (0x67, 1, 0),
                ])?;
                c.ebx = pop(c, g)?;
                // `jmp 0x1cafc0`: its `ret` returns to this entry's caller.
                super::record::body(c, g)?;
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: animation records: entered at {pc:#x}"),
        }
    }
}
