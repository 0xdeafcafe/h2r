//! Stored methods that only move constants or one field into memory and
//! return nothing, all reached through data pointers. They leave EFLAGS alone.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:field_setter";
pub(crate) const NAME: &str = "Field setter";

// Grouped by the body's length in bytes.
#[rustfmt::skip]
const GROUPS: &[(usize, &[u32])] = &[
    // Zero one global.
    (11, &[0x109350, 0x10a9d0, 0x134dd0, 0x1eb5e0, 0x1ec470, 0x2218f0, 0x3764e0, 0x378880]),
    // Zero one byte of the datum array a global points to.
    (10, &[0x0c3aa0, 0x106500, 0x115d70, 0x116a70]),
    // Havok callbacks that answer through a bool out-argument.
    (10, &[0x1efae0, 0x2fe820, 0x30d200, 0x30d210, 0x30d220, 0x3192a0, 0x31bc80]),
    // AI behaviour state resets.
    (11, &[0x1ae350]),
    (14, &[0x1b4480, 0x1be9d0]),
    // Havok shapes describing their vertex buffers.
    (24, &[0x2ddca0, 0x2decd0, 0x2fcb50, 0x2fe330]),
    (23, &[0x2fc650]),
    (26, &[0x2fd210]),
    // Havok constraints describing their solver rows.
    (34, &[0x313520, 0x313c90, 0x3141f0, 0x3149b0, 0x314dd0]),
];

/// Where a shape's vertex count comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Count {
    Fixed(u32),
    /// `mov ecx, [ecx + offset]`.
    Field(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setter {
    /// `[at] = 0`.
    Global { at: u32 },
    /// `eax = [global]; byte [eax + offset] = 0`.
    Through { global: u32, offset: u32 },
    /// `eax = arg 1; byte [eax] = value`.
    Out { value: u8, pop: u32 },
    /// `eax = arg 2; byte [eax + offset] = value`.
    ArgByte { offset: u32, value: u8 },
    /// `eax = arg 2; [eax + offset] = value`.
    ArgWord { offset: u32, value: u32 },
    /// `eax = arg 1`, then the count at `+0`, the stride at `+8` and a
    /// byte at `+4`.
    Shape { count: Count, stride: u32, flag: u8 },
    /// `eax = arg 1`, then the words at `+0`, `+8`, `+4` and `+0xc`.
    Constraint { words: [u32; 4] },
}

fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn signed(byte: u8) -> u32 {
    byte as i8 as u32
}

impl Setter {
    /// The setter whose whole body is `bytes`.
    fn bind(bytes: &[u8]) -> Option<Self> {
        Some(match *bytes {
            [0xc7, 0x05, a, b, c, d, 0, 0, 0, 0, 0xc3] => Self::Global { at: word(&[a, b, c, d]) },
            [0xa1, a, b, c, d, 0xc6, 0x40, offset, 0, 0xc3] => {
                Self::Through { global: word(&[a, b, c, d]), offset: signed(offset) }
            }
            [0x8b, 0x44, 0x24, 4, 0xc6, 0x00, value, 0xc2, pop, 0] => {
                Self::Out { value, pop: pop.into() }
            }
            [0x8b, 0x44, 0x24, 8, 0xc6, 0x40, offset, value, 0xc2, 8, 0] => {
                Self::ArgByte { offset: signed(offset), value }
            }
            [0x8b, 0x44, 0x24, 8, 0xc7, 0x40, offset, a, b, c, d, 0xc2, 8, 0] => {
                Self::ArgWord { offset: signed(offset), value: word(&[a, b, c, d]) }
            }
            [0x8b, 0x44, 0x24, 4, 0xc7, 0x00, a, b, c, d, ref rest @ ..] => {
                match *rest {
                    [0xc7, 0x40, 8, e, f, g, h, 0xc6, 0x40, 4, flag, 0xc2, 4, 0] => Self::Shape {
                        count: Count::Fixed(word(&[a, b, c, d])),
                        stride: word(&[e, f, g, h]),
                        flag,
                    },
                    [
                        0xc7, 0x40, 8, e, f, g, h, //
                        0xc7, 0x40, 4, i, j, k, l, //
                        0xc7, 0x40, 0xc, m, n, o, p, //
                        0xc2, 4, 0,
                    ] => Self::Constraint {
                        words: [
                            word(&[a, b, c, d]),
                            word(&[e, f, g, h]),
                            word(&[i, j, k, l]),
                            word(&[m, n, o, p]),
                        ],
                    },
                    _ => return None,
                }
            }
            [0x8b, 0x49, offset, ref rest @ ..] => Self::field_shape(signed(offset), rest)?,
            [0x8b, 0x89, a, b, c, d, ref rest @ ..] => {
                Self::field_shape(word(&[a, b, c, d]), rest)?
            }
            _ => return None,
        })
    }

    /// What follows a shape's load of its count into ECX.
    fn field_shape(offset: u32, rest: &[u8]) -> Option<Self> {
        let [
            0x8b, 0x44, 0x24, 4, //
            0x89, 0x08, //
            0xc7, 0x40, 8, a, b, c, d, //
            0xc6, 0x40, 4, flag, //
            0xc2, 4, 0,
        ] = *rest
        else {
            return None;
        };
        Some(Self::Shape { count: Count::Field(offset), stride: word(&[a, b, c, d]), flag })
    }

    // Loads and stores keep retail's order, so a fault leaves what retail's
    // would.
    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        let arg = |cpu: &CpuAbi, mem: &Guest, n: u32| mem.u32(cpu.esp.wrapping_add(4 * n));
        let pop = match self {
            Self::Global { at } => {
                mem.set_u32(at, 0)?;
                0
            }
            Self::Through { global, offset } => {
                cpu.eax = mem.u32(global)?;
                mem.set_u8(cpu.eax.wrapping_add(offset), 0)?;
                0
            }
            Self::Out { value, pop } => {
                cpu.eax = arg(cpu, mem, 1)?;
                mem.set_u8(cpu.eax, value)?;
                pop
            }
            Self::ArgByte { offset, value } => {
                cpu.eax = arg(cpu, mem, 2)?;
                mem.set_u8(cpu.eax.wrapping_add(offset), value)?;
                8
            }
            Self::ArgWord { offset, value } => {
                cpu.eax = arg(cpu, mem, 2)?;
                mem.set_u32(cpu.eax.wrapping_add(offset), value)?;
                8
            }
            Self::Shape { count, stride, flag } => {
                if let Count::Field(offset) = count {
                    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(offset))?;
                }
                cpu.eax = arg(cpu, mem, 1)?;
                let count = match count {
                    Count::Fixed(count) => count,
                    Count::Field(_) => cpu.ecx,
                };
                mem.set_u32(cpu.eax, count)?;
                mem.set_u32(cpu.eax.wrapping_add(8), stride)?;
                mem.set_u8(cpu.eax.wrapping_add(4), flag)?;
                4
            }
            Self::Constraint { words } => {
                cpu.eax = arg(cpu, mem, 1)?;
                for (offset, value) in [0, 8, 4, 0xc].into_iter().zip(words) {
                    mem.set_u32(cpu.eax.wrapping_add(offset), value)?;
                }
                4
            }
        };
        mem.ret(cpu, pop)
    }
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    GROUPS.iter().flat_map(|&(_, entries)| entries.iter().copied())
}

/// A setter transfers nowhere but its return.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

fn length(entry: u32) -> Option<usize> {
    GROUPS.iter().find(|(_, entries)| entries.contains(&entry)).map(|&(len, _)| len)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let len = length(entry)
            .ok_or_else(|| anyhow::anyhow!("unknown field setter at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate field setter at {entry:#x}"
        );
        let setter = Setter::bind(x.bytes_at(entry, len)?)
            .ok_or_else(|| anyhow::anyhow!("unexpected field setter at {entry:#x}"))?;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            setter.run(cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
