//! Control-flow instructions: 48 bits each, two to every three words.
//!
//! ```text
//! words  w0                w1                w2
//! cf     [ a.lo (32)      ][ b.lo | a.hi    ][ b.hi (32)        ]
//!                            16      16
//! a = w0, w1 & 0xffff;  b = (w1 >> 16) | (w2 << 16), w2 >> 16
//! ```
//!
//! In each 48-bit instruction the opcode is bits 44..48 (`hi` bits 12..16)
//! and the addressing mode bit 43.

use std::fmt;

use crate::bits;

/// One control-flow instruction as two words: `lo` (32 bits) and `hi` (the
/// upper 16 bits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raw {
    /// Bits 0..32.
    pub lo: u32,
    /// Bits 32..48.
    pub hi: u32,
}

/// Splits three words into their two control-flow instructions.
pub fn unpack(w: [u32; 3]) -> [Raw; 2] {
    [
        Raw {
            lo: w[0],
            hi: w[1] & 0xffff,
        },
        Raw {
            lo: (w[1] >> 16) | (w[2] << 16),
            hi: w[2] >> 16,
        },
    ]
}

/// Packs two control-flow instructions into three words.
pub fn pack(a: Raw, b: Raw) -> [u32; 3] {
    [
        a.lo,
        (a.hi & 0xffff) | (b.lo << 16),
        (b.lo >> 16) | (b.hi << 16),
    ]
}

/// How an `exec` clause is gated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// Always runs.
    Always,
    /// Runs if boolean constant `b{index}` equals `cond`.
    Bool {
        /// Boolean constant index.
        index: u32,
        /// The value that runs it.
        cond: bool,
    },
    /// Runs where the predicate `p0` equals `cond`.
    Predicate {
        /// The value that runs it.
        cond: bool,
    },
}

impl fmt::Display for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Gate::Always => Ok(()),
            Gate::Bool { index, cond } => write!(f, " {}b{index}", if cond { "" } else { "!" }),
            Gate::Predicate { cond } => write!(f, " {}p0", if cond { "" } else { "!" }),
        }
    }
}

/// An `exec` clause: `count` instruction slots from `address`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exec {
    /// First instruction slot (a slot is three words from the shader start).
    pub address: u32,
    /// Slots in the clause, 0 to 6.
    pub count: u32,
    /// Two bits per slot, slot 0 lowest: bit 0 fetch (else ALU), bit 1
    /// serialise.
    pub sequence: u32,
    /// Yield after the clause.
    pub is_yield: bool,
    /// The shader ends after this clause.
    pub end: bool,
    /// Gate.
    pub gate: Gate,
    /// For a predicated clause: the predicate is clean (no `setp` ran since
    /// it was last tested).
    pub predicate_clean: bool,
}

impl Exec {
    /// Whether slot `k` of the clause is a fetch.
    pub fn is_fetch(&self, k: u32) -> bool {
        (self.sequence >> (2 * k)) & 1 == 1
    }

    /// Whether slot `k` of the clause serialises (waits for earlier fetches).
    pub fn is_serialized(&self, k: u32) -> bool {
        (self.sequence >> (2 * k + 1)) & 1 == 1
    }
}

/// What an `alloc` reserves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllocKind {
    /// Nothing.
    None,
    /// The vertex position export.
    Position,
    /// Vertex interpolators, or pixel colour targets.
    InterpolatorsOrColors,
    /// Memory export.
    Memory,
}

/// One decoded control-flow instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cf {
    /// Does nothing.
    Nop,
    /// An `exec` clause.
    Exec(Exec),
    /// `loop i{id}`: start of a loop; `address` is the instruction after its
    /// end.
    LoopStart {
        /// Loop constant index.
        id: u32,
        /// Skip target (control-flow index).
        address: u32,
        /// Keep `aL` instead of resetting it.
        repeat: bool,
    },
    /// `endloop i{id}`: back to `address`.
    LoopEnd {
        /// Loop constant index.
        id: u32,
        /// Loop body (control-flow index).
        address: u32,
        /// Break on the predicate.
        predicated_break: bool,
        /// Predicate value that breaks.
        cond: bool,
    },
    /// A call (`call`, `ccall`).
    Call {
        /// Target (control-flow index).
        address: u32,
        /// Gate.
        gate: Gate,
    },
    /// Return from a call.
    Return,
    /// A jump (`jmp`, `cjmp`).
    Jump {
        /// Target (control-flow index).
        address: u32,
        /// Gate.
        gate: Gate,
        /// The direction bit (backwards when set).
        backward: bool,
    },
    /// `alloc`: reserves export space.
    Alloc {
        /// What is reserved.
        kind: AllocKind,
        /// The size field (memory export count).
        size: u32,
        /// The unserialised bit.
        unserialized: bool,
    },
    /// Marks the end of vertex fetches.
    MarkVsFetchDone,
}

/// Opcode numbers.
pub mod op {
    #![allow(missing_docs)]
    pub const NOP: u32 = 0;
    pub const EXEC: u32 = 1;
    pub const EXEC_END: u32 = 2;
    pub const COND_EXEC: u32 = 3;
    pub const COND_EXEC_END: u32 = 4;
    pub const COND_EXEC_PRED: u32 = 5;
    pub const COND_EXEC_PRED_END: u32 = 6;
    pub const LOOP_START: u32 = 7;
    pub const LOOP_END: u32 = 8;
    pub const COND_CALL: u32 = 9;
    pub const RETURN: u32 = 10;
    pub const COND_JMP: u32 = 11;
    pub const ALLOC: u32 = 12;
    pub const COND_EXEC_PRED_CLEAN: u32 = 13;
    pub const COND_EXEC_PRED_CLEAN_END: u32 = 14;
    pub const MARK_VS_FETCH_DONE: u32 = 15;
}

impl Raw {
    /// The opcode, bits 44..48.
    pub fn opcode(self) -> u32 {
        bits(self.hi, 12, 4)
    }

    /// Decodes the instruction. Every 4-bit opcode has a meaning.
    pub fn decode(self) -> Cf {
        let (lo, hi) = (self.lo, self.hi);
        let opc = self.opcode();
        let exec = |gate: Gate, end: bool, clean: bool| {
            Cf::Exec(Exec {
                address: bits(lo, 0, 12),
                count: bits(lo, 12, 3),
                is_yield: bits(lo, 15, 1) == 1,
                sequence: bits(lo, 16, 12),
                end,
                gate,
                predicate_clean: clean,
            })
        };
        let cond = bits(hi, 10, 1) == 1;
        let bool_gate = Gate::Bool {
            index: bits(hi, 2, 8),
            cond,
        };
        let branch_gate = || {
            if bits(lo, 13, 1) == 1 {
                Gate::Always
            } else if bits(lo, 14, 1) == 1 {
                Gate::Predicate { cond }
            } else {
                bool_gate
            }
        };
        match opc {
            op::NOP => Cf::Nop,
            op::EXEC | op::EXEC_END => exec(Gate::Always, opc == op::EXEC_END, bits(hi, 9, 1) == 1),
            op::COND_EXEC | op::COND_EXEC_END => exec(bool_gate, opc == op::COND_EXEC_END, false),
            op::COND_EXEC_PRED | op::COND_EXEC_PRED_END => exec(
                Gate::Predicate { cond },
                opc == op::COND_EXEC_PRED_END,
                bits(hi, 9, 1) == 1,
            ),
            op::COND_EXEC_PRED_CLEAN | op::COND_EXEC_PRED_CLEAN_END => {
                exec(bool_gate, opc == op::COND_EXEC_PRED_CLEAN_END, true)
            }
            op::LOOP_START => Cf::LoopStart {
                id: bits(lo, 16, 5),
                address: bits(lo, 0, 13),
                repeat: bits(lo, 13, 1) == 1,
            },
            op::LOOP_END => Cf::LoopEnd {
                id: bits(lo, 16, 5),
                address: bits(lo, 0, 13),
                predicated_break: bits(lo, 21, 1) == 1,
                cond,
            },
            op::COND_CALL => Cf::Call {
                address: bits(lo, 0, 13),
                gate: branch_gate(),
            },
            op::RETURN => Cf::Return,
            op::COND_JMP => Cf::Jump {
                address: bits(lo, 0, 13),
                gate: branch_gate(),
                backward: bits(hi, 1, 1) == 1,
            },
            op::ALLOC => Cf::Alloc {
                kind: match bits(hi, 9, 2) {
                    0 => AllocKind::None,
                    1 => AllocKind::Position,
                    2 => AllocKind::InterpolatorsOrColors,
                    _ => AllocKind::Memory,
                },
                size: bits(lo, 0, 3),
                unserialized: bits(hi, 8, 1) == 1,
            },
            _ => Cf::MarkVsFetchDone,
        }
    }
}

impl Cf {
    /// The `exec` clause, if this is one.
    pub fn exec(&self) -> Option<&Exec> {
        match self {
            Cf::Exec(e) => Some(e),
            _ => None,
        }
    }

    /// The control-flow index this branches to, if it branches.
    pub fn target(&self) -> Option<u32> {
        match *self {
            Cf::LoopStart { address, .. } | Cf::LoopEnd { address, .. } => Some(address),
            Cf::Call { address, .. } | Cf::Jump { address, .. } => Some(address),
            _ => None,
        }
    }

    /// Writes the instruction for a shader of `kind`.
    pub fn write(&self, f: &mut impl fmt::Write, kind: crate::ShaderKind) -> fmt::Result {
        match *self {
            Cf::Nop => f.write_str("nop"),
            Cf::Exec(e) => {
                f.write_str(if e.end { "exece" } else { "exec" })?;
                write!(f, "{} @{} x{}", e.gate, e.address, e.count)?;
                if e.is_yield {
                    f.write_str(" yield")?;
                }
                if matches!(e.gate, Gate::Predicate { .. }) && !e.predicate_clean {
                    f.write_str(" dirty")?;
                }
                Ok(())
            }
            Cf::LoopStart {
                id,
                address,
                repeat,
            } => {
                write!(
                    f,
                    "loop i{id}, L{address}{}",
                    if repeat { " repeat" } else { "" }
                )
            }
            Cf::LoopEnd {
                id,
                address,
                predicated_break,
                cond,
            } => {
                if predicated_break {
                    write!(f, "({}p0) ", if cond { "" } else { "!" })?;
                }
                write!(f, "endloop i{id}, L{address}")
            }
            Cf::Call { address, gate } => write!(f, "call{gate} L{address}"),
            Cf::Return => f.write_str("ret"),
            Cf::Jump {
                address,
                gate,
                backward,
            } => {
                write!(
                    f,
                    "jmp{gate} L{address}{}",
                    if backward { " back" } else { "" }
                )
            }
            Cf::Alloc {
                kind: k,
                size,
                unserialized,
            } => {
                f.write_str("alloc ")?;
                match (k, kind) {
                    (AllocKind::None, _) => f.write_str("none")?,
                    (AllocKind::Position, _) => f.write_str("position")?,
                    (AllocKind::InterpolatorsOrColors, crate::ShaderKind::Vertex) => {
                        f.write_str("interpolators")?
                    }
                    (AllocKind::InterpolatorsOrColors, crate::ShaderKind::Pixel) => {
                        f.write_str("colors")?
                    }
                    (AllocKind::Memory, _) => write!(f, "export={size}")?,
                }
                if unserialized {
                    f.write_str(" unserialized")?;
                }
                Ok(())
            }
            Cf::MarkVsFetchDone => f.write_str("vfetch_done"),
        }
    }
}
