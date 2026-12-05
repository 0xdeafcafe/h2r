//! A whole shader: control flow, then each `exec` clause's instructions.

use std::collections::BTreeSet;
use std::fmt;

use crate::alu::Alu;
use crate::cf::{self, Cf};
use crate::fetch::Fetch;
use crate::{Error, Result, ShaderKind};

/// One ALU or fetch instruction slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instruction {
    /// An ALU pair (vector + scalar).
    Alu(Alu),
    /// A vertex or texture fetch.
    Fetch(Fetch),
}

/// An `exec` clause and the instructions it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    /// Control-flow index of the `exec`.
    pub cf: u32,
    /// The instructions, with their slot numbers and whether each
    /// serialises.
    pub instructions: Vec<(u32, bool, Instruction)>,
}

/// An encoding the decoder does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    /// Slot number (or control-flow index for control flow).
    pub at: u32,
    /// What was not known.
    pub what: String,
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.at, self.what)
    }
}

/// A decoded shader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Vertex or pixel.
    pub kind: ShaderKind,
    /// Every control-flow instruction up to the first `exec`'s first slot.
    pub cf: Vec<Cf>,
    /// The `exec` clauses, in control-flow order.
    pub clauses: Vec<Clause>,
    /// Instruction slots in the shader.
    pub slots: u32,
}

impl Program {
    /// Decodes `words` (big-endian words already read as `u32`). Control flow
    /// runs from slot 0 up to the lowest slot any `exec` names; each clause's
    /// slots are decoded by its sequence bits. Trailing words no clause
    /// reaches are ignored.
    pub fn decode(words: &[u32], kind: ShaderKind) -> Result<Self> {
        if words.is_empty() || words.len() % 3 != 0 {
            return Err(Error::Length(words.len()));
        }
        let slots = (words.len() / 3) as u32;
        let mut bound = slots;
        let mut cf = Vec::new();
        let mut i = 0;
        while i < bound {
            let w = &words[3 * i as usize..3 * i as usize + 3];
            for raw in cf::unpack([w[0], w[1], w[2]]) {
                let c = raw.decode();
                if let Some(e) = c.exec() {
                    bound = bound.min(e.address);
                }
                cf.push(c);
            }
            i += 1;
        }
        let mut clauses = Vec::new();
        for (n, c) in cf.iter().enumerate() {
            let Some(e) = c.exec() else { continue };
            let end = e.address + e.count;
            if end > slots {
                return Err(Error::ExecRange {
                    cf: n as u32,
                    end,
                    slots,
                });
            }
            let instructions = (0..e.count)
                .map(|k| {
                    let s = e.address + k;
                    let at = 3 * s as usize;
                    let w = [words[at], words[at + 1], words[at + 2]];
                    let ins = if e.is_fetch(k) {
                        Instruction::Fetch(Fetch(w))
                    } else {
                        Instruction::Alu(Alu(w))
                    };
                    (s, e.is_serialized(k), ins)
                })
                .collect();
            clauses.push(Clause {
                cf: n as u32,
                instructions,
            });
        }
        Ok(Self {
            kind,
            cf,
            clauses,
            slots,
        })
    }

    /// Every encoding with no known meaning: unknown opcodes and export
    /// registers.
    pub fn unknowns(&self) -> Vec<Unknown> {
        let mut out = Vec::new();
        for clause in &self.clauses {
            for &(at, _, ins) in &clause.instructions {
                let what = match ins {
                    Instruction::Alu(a) => a.unknown(self.kind),
                    Instruction::Fetch(f) => f
                        .name()
                        .is_none()
                        .then(|| format!("fetch opcode {}", f.opcode())),
                };
                if let Some(what) = what {
                    out.push(Unknown { at, what });
                }
            }
        }
        out
    }

    /// Texture fetch constants the shader samples, sorted.
    pub fn texture_constants(&self) -> BTreeSet<u32> {
        self.fetches()
            .filter(|f| !f.is_vertex() && f.name().is_some())
            .map(|f| f.constant())
            .collect()
    }

    /// Every fetch instruction.
    pub fn fetches(&self) -> impl Iterator<Item = &Fetch> {
        self.clauses
            .iter()
            .flat_map(|c| c.instructions.iter())
            .filter_map(|(_, _, i)| match i {
                Instruction::Fetch(f) => Some(f),
                _ => None,
            })
    }

    /// Every ALU instruction.
    pub fn alus(&self) -> impl Iterator<Item = &Alu> {
        self.clauses
            .iter()
            .flat_map(|c| c.instructions.iter())
            .filter_map(|(_, _, i)| match i {
                Instruction::Alu(a) => Some(a),
                _ => None,
            })
    }
}

/// The text: one control-flow instruction a line (`cf.half`), labels where a
/// branch lands, each `exec`'s slots indented below it (`slot` and a `|` for
/// a serialising slot).
impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            ShaderKind::Vertex => "vertex",
            ShaderKind::Pixel => "pixel",
        };
        writeln!(f, "; xenos {kind} shader, {} slots", self.slots)?;
        let labels: BTreeSet<u32> = self.cf.iter().filter_map(Cf::target).collect();
        let mut clauses = self.clauses.iter().peekable();
        for (n, c) in self.cf.iter().enumerate() {
            let n = n as u32;
            if labels.contains(&n) {
                writeln!(f, "L{n}:")?;
            }
            let mut line = String::new();
            c.write(&mut line, self.kind)?;
            writeln!(f, "{:>4}.{}  {line}", n / 2, n % 2)?;
            if let Some(cl) = clauses.next_if(|cl| cl.cf == n) {
                for &(slot, serial, ins) in &cl.instructions {
                    let indent = format!("{slot:>10}{} ", if serial { " |" } else { "  " });
                    match ins {
                        Instruction::Alu(a) => {
                            let mut s = String::new();
                            a.write(&mut s, self.kind, "")?;
                            // Continuation lines of a co-issued pair line up
                            // under the first.
                            for (i, l) in s.lines().enumerate() {
                                if i == 0 {
                                    writeln!(f, "{indent}{l}")?;
                                } else {
                                    writeln!(f, "{:w$}{l}", "", w = indent.len())?;
                                }
                            }
                        }
                        Instruction::Fetch(x) => x.write(f, &indent)?,
                    }
                }
            }
        }
        Ok(())
    }
}
