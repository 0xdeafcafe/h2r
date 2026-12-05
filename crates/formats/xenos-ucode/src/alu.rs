//! ALU instructions: one vector and one scalar operation issued together, in
//! three words.
//!
//! ```text
//! w0: vdst 0..6, vdst_rel 6, abs_consts 7, sdst 8..14, sdst_rel 14, export 15,
//!     vmask 16..20, smask 20..24, vsat 24, ssat 25, scalar_op 26..32
//! w1: src3_swz 0..8, src2_swz 8..16, src1_swz 16..24, neg3 24, neg2 25,
//!     neg1 26, pred_cond 27, predicated 28, const_a0 29, const1_rel 30,
//!     const0_rel 31
//! w2: src3 0..8, src2 8..16, src1 16..24, vector_op 24..29, sel3 29,
//!     sel2 30, sel1 31          (sel = 1: temporary register, 0: constant)
//! ```
//!
//! A source swizzle holds two bits per component, each relative to its own
//! component: component `i` reads `((swz >> 2i) + i) & 3`. A temporary
//! register byte is `index | 0x40 (aL-relative) | 0x80 (absolute value)`.

use std::fmt;

use crate::{ShaderKind, bits, comp};

/// Vector opcode names, by number. `None` is an encoding with no known
/// meaning.
pub const VECTOR_OPS: [Option<&str>; 32] = {
    let mut t = [None; 32];
    let names = [
        "add",
        "mul",
        "max",
        "min",
        "seq",
        "sgt",
        "sge",
        "sne",
        "frc",
        "trunc",
        "floor",
        "mad",
        "cndeq",
        "cndge",
        "cndgt",
        "dp4",
        "dp3",
        "dp2add",
        "cube",
        "max4",
        "setp_eq_push",
        "setp_ne_push",
        "setp_gt_push",
        "setp_ge_push",
        "kill_eq",
        "kill_gt",
        "kill_ge",
        "kill_ne",
        "dst",
        "maxa",
    ];
    let mut i = 0;
    while i < names.len() {
        t[i] = Some(names[i]);
        i += 1;
    }
    t
};

/// Source operands each vector opcode reads.
const VECTOR_ARGS: [u8; 32] = [
    2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 3, 3, 3, 3, 2, 2, 3, 2, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 0, 0,
];

/// Vector opcodes that change state (predicate, kill, address register), so
/// they matter with an empty write mask.
fn vector_changes_state(op: u32) -> bool {
    (20..=27).contains(&op) || op == 29
}

/// How a scalar opcode takes its operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarArgs {
    /// None.
    Zero,
    /// One component of source 3 (its `w` swizzle slot).
    One,
    /// Two components of source 3: `a` (the `w` slot) and `b` (the `x` slot).
    Two,
    /// A constant (source 3, `w` slot) and a temporary register (`x` slot)
    /// whose index is spread over the opcode, `sel3` and the swizzle.
    ConstTemp,
}

/// Scalar opcode names and operand forms, by number.
pub const SCALAR_OPS: [Option<(&str, ScalarArgs)>; 64] = {
    use ScalarArgs::*;
    let mut t = [None; 64];
    let table: [(usize, &str, ScalarArgs); 50] = [
        (0, "adds", Two),
        (1, "adds_prev", One),
        (2, "muls", Two),
        (3, "muls_prev", One),
        (4, "muls_prev2", Two),
        (5, "maxs", Two),
        (6, "mins", Two),
        (7, "seqs", One),
        (8, "sgts", One),
        (9, "sges", One),
        (10, "snes", One),
        (11, "frcs", One),
        (12, "truncs", One),
        (13, "floors", One),
        (14, "exp", One),
        (15, "logc", One),
        (16, "log", One),
        (17, "rcpc", One),
        (18, "rcpf", One),
        (19, "rcp", One),
        (20, "rsqc", One),
        (21, "rsqf", One),
        (22, "rsq", One),
        (23, "maxas", Two),
        (24, "maxasf", Two),
        (25, "subs", Two),
        (26, "subs_prev", One),
        (27, "setp_eq", One),
        (28, "setp_ne", One),
        (29, "setp_gt", One),
        (30, "setp_ge", One),
        (31, "setp_inv", One),
        (32, "setp_pop", One),
        (33, "setp_clr", Zero),
        (34, "setp_rstr", One),
        (35, "kills_eq", One),
        (36, "kills_gt", One),
        (37, "kills_ge", One),
        (38, "kills_ne", One),
        (39, "kills_one", One),
        (40, "sqrt", One),
        (42, "mulsc", ConstTemp),
        (43, "mulsc", ConstTemp),
        (44, "addsc", ConstTemp),
        (45, "addsc", ConstTemp),
        (46, "subsc", ConstTemp),
        (47, "subsc", ConstTemp),
        (48, "sin", One),
        (49, "cos", One),
        (50, "retain_prev", Zero),
    ];
    let mut i = 0;
    while i < table.len() {
        t[table[i].0] = Some((table[i].1, table[i].2));
        i += 1;
    }
    t
};

/// `retain_prev`: the scalar unit's "no operation".
pub const RETAIN_PREV: u32 = 50;

/// Scalar opcodes that change state (address register, predicate, kill).
fn scalar_changes_state(op: u32) -> bool {
    op == 23 || op == 24 || (27..=39).contains(&op)
}

/// One ALU instruction, as its three words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alu(pub [u32; 3]);

/// Where an ALU result goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dest {
    /// Temporary register `r{index}`, `aL`-relative if `rel`.
    Temp {
        /// Register.
        index: u32,
        /// Indexed by the loop counter.
        rel: bool,
    },
    /// An export register (by its raw number).
    Export(u32),
}

/// A source operand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Src {
    /// `r` or `c`.
    pub temp: bool,
    /// Register index.
    pub index: u32,
    /// Index addressing: `None`, or `Some("aL")` / `Some("a0")`.
    pub rel: Option<&'static str>,
    /// Absolute value.
    pub abs: bool,
    /// Negated.
    pub neg: bool,
    /// Components read, as indices 0 to 3.
    pub swizzle: Vec<u32>,
}

impl fmt::Display for Src {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.neg {
            f.write_str("-")?;
        }
        if self.abs {
            f.write_str("|")?;
        }
        f.write_str(if self.temp { "r" } else { "c" })?;
        match self.rel {
            Some(r) => write!(f, "[{}+{r}]", self.index)?,
            None => write!(f, "{}", self.index)?,
        }
        if self.abs {
            f.write_str("|")?;
        }
        let standard =
            self.swizzle.len() == 4 && self.swizzle.iter().enumerate().all(|(i, &c)| c == i as u32);
        if !standard {
            f.write_str(".")?;
            for &c in &self.swizzle {
                write!(f, "{}", comp(c))?;
            }
        }
        Ok(())
    }
}

/// Export register names for a shader of `kind`; `None` for a number with no
/// known meaning.
pub fn export_name(kind: ShaderKind, reg: u32) -> Option<String> {
    Some(match (kind, reg) {
        (_, 32) => "eA".into(),
        (_, 33..=37) => format!("eM{}", reg - 33),
        (ShaderKind::Vertex, 0..=15) => format!("o{reg}"),
        (ShaderKind::Vertex, 62) => "oPos".into(),
        (ShaderKind::Vertex, 63) => "oPts".into(),
        (ShaderKind::Pixel, 0..=3) => format!("oC{reg}"),
        (ShaderKind::Pixel, 61) => "oDepth".into(),
        _ => return None,
    })
}

impl Alu {
    /// Vector opcode, 0 to 31.
    pub fn vector_op(&self) -> u32 {
        bits(self.0[2], 24, 5)
    }

    /// Scalar opcode, 0 to 63.
    pub fn scalar_op(&self) -> u32 {
        bits(self.0[0], 26, 6)
    }

    /// Writes to an export register instead of temporaries.
    pub fn is_export(&self) -> bool {
        bits(self.0[0], 15, 1) == 1
    }

    /// Predicated on `p0`, and the value that runs it.
    pub fn predicate(&self) -> Option<bool> {
        (bits(self.0[1], 28, 1) == 1).then_some(bits(self.0[1], 27, 1) == 1)
    }

    /// The vector result's register.
    pub fn vector_dest(&self) -> Dest {
        let w = self.0[0];
        if self.is_export() {
            Dest::Export(bits(w, 0, 6))
        } else {
            Dest::Temp {
                index: bits(w, 0, 6),
                rel: bits(w, 6, 1) == 1,
            }
        }
    }

    /// The scalar result's register (an export goes to the vector's).
    pub fn scalar_dest(&self) -> Dest {
        let w = self.0[0];
        if self.is_export() {
            Dest::Export(bits(w, 0, 6))
        } else {
            Dest::Temp {
                index: bits(w, 8, 6),
                rel: bits(w, 14, 1) == 1,
            }
        }
    }

    fn vmask_raw(&self) -> u32 {
        bits(self.0[0], 16, 4)
    }

    fn smask_raw(&self) -> u32 {
        bits(self.0[0], 20, 4)
    }

    /// Components the vector result writes, one char each: `x y z w` for the
    /// result, `0` / `1` for a constant an export writes, `_` for none.
    pub fn vector_write(&self) -> [char; 4] {
        let (vm, sm) = (self.vmask_raw(), self.smask_raw());
        let export = self.is_export();
        // An export writes 1 where both masks are set, and 0 where neither
        // is, if the scalar destination's relative bit is set.
        let ones = if export { vm & sm } else { 0 };
        let zeros = if export && bits(self.0[0], 14, 1) == 1 {
            0xf & !(vm | sm)
        } else {
            0
        };
        let vec = if export { vm & !sm } else { vm };
        std::array::from_fn(|i| {
            let b = 1 << i;
            if ones & b != 0 {
                '1'
            } else if zeros & b != 0 {
                '0'
            } else if vec & b != 0 {
                comp(i as u32)
            } else {
                '_'
            }
        })
    }

    /// The scalar result's write mask (bit per component).
    pub fn scalar_mask(&self) -> u32 {
        let sm = self.smask_raw();
        if self.is_export() {
            sm & !self.vmask_raw()
        } else {
            sm
        }
    }

    /// Source `i` (1 to 3) read with `n` components (4 for a vector operand,
    /// 1 or 2 for a scalar one).
    pub fn src(&self, i: u32, n: u32) -> Src {
        let [_, w1, w2] = self.0;
        let reg = bits(w2, 16 - 8 * (i - 1), 8);
        let sel = |j: u32| bits(w2, 32 - j, 1) == 1;
        let temp = sel(i);
        let swz = bits(w1, 16 - 8 * (i - 1), 8);
        let neg = bits(w1, 27 - i, 1) == 1;
        let rel_word = |which: u32| bits(w1, 31 - which, 1) == 1; // 0: const0, 1: const1
        let addr = if bits(w1, 29, 1) == 1 { "a0" } else { "aL" };
        let at = |j: u32| ((swz >> (2 * j)) + j) & 3;
        let swizzle = match n {
            1 => vec![at(3)],
            2 => vec![at(3), at(0)],
            _ => (0..4).map(at).collect(),
        };
        if temp {
            Src {
                temp: true,
                index: reg & 0x3f,
                rel: (reg & 0x40 != 0).then_some("aL"),
                abs: reg & 0x80 != 0,
                neg,
                swizzle,
            }
        } else {
            // The first constant source uses the const0 bit, a later one the
            // const1 bit.
            let earlier_consts = (1..i).filter(|&j| !sel(j)).count() as u32;
            let addressed = rel_word(earlier_consts.min(1));
            Src {
                temp: false,
                index: reg,
                rel: addressed.then_some(addr),
                abs: bits(self.0[0], 7, 1) == 1,
                neg,
                swizzle,
            }
        }
    }

    /// The vector operation's operands.
    pub fn vector_srcs(&self) -> Vec<Src> {
        (1..=VECTOR_ARGS[self.vector_op() as usize] as u32)
            .map(|i| self.src(i, 4))
            .collect()
    }

    /// The scalar operation's operands.
    pub fn scalar_srcs(&self) -> Vec<Src> {
        let Some((_, args)) = SCALAR_OPS[self.scalar_op() as usize] else {
            return Vec::new();
        };
        match args {
            ScalarArgs::Zero => Vec::new(),
            ScalarArgs::One => vec![self.src(3, 1)],
            ScalarArgs::Two => vec![self.src(3, 2)],
            ScalarArgs::ConstTemp => {
                let [w0, w1, w2] = self.0;
                let swz = bits(w1, 0, 8);
                let neg = bits(w1, 24, 1) == 1;
                let abs = bits(w0, 7, 1) == 1;
                let c = Src {
                    temp: false,
                    index: bits(w2, 0, 8),
                    rel: self.const3_addressed().then_some(if bits(w1, 29, 1) == 1 {
                        "a0"
                    } else {
                        "aL"
                    }),
                    abs,
                    neg,
                    swizzle: vec![((swz >> 6) + 3) & 3],
                };
                let reg = (self.scalar_op() & 1) | (bits(w2, 29, 1) << 1) | (swz & 0x3c);
                let r = Src {
                    temp: true,
                    index: reg,
                    rel: None,
                    abs,
                    neg,
                    swizzle: vec![swz & 3],
                };
                vec![c, r]
            }
        }
    }

    /// Whether source 3, read as a constant, is index-addressed.
    fn const3_addressed(&self) -> bool {
        let [_, w1, w2] = self.0;
        let earlier_consts = (1..3).filter(|&j| bits(w2, 32 - j, 1) == 0).count();
        bits(w1, if earlier_consts == 0 { 31 } else { 30 }, 1) == 1
    }

    /// Whether the vector half does anything.
    pub fn vector_live(&self) -> bool {
        self.vector_write().iter().any(|&c| c != '_') || vector_changes_state(self.vector_op())
    }

    /// Whether the scalar half does anything.
    pub fn scalar_live(&self) -> bool {
        let op = self.scalar_op();
        self.scalar_mask() != 0
            || scalar_changes_state(op)
            || (op != RETAIN_PREV && SCALAR_OPS[op as usize].is_none())
    }

    /// Whether either opcode, or the export register, has no known meaning.
    pub fn unknown(&self, kind: ShaderKind) -> Option<String> {
        if VECTOR_OPS[self.vector_op() as usize].is_none() && self.vector_live() {
            return Some(format!("vector opcode {}", self.vector_op()));
        }
        if SCALAR_OPS[self.scalar_op() as usize].is_none() {
            return Some(format!("scalar opcode {}", self.scalar_op()));
        }
        if let Dest::Export(r) = self.vector_dest() {
            if export_name(kind, r).is_none() {
                return Some(format!("export register {r}"));
            }
        }
        None
    }

    fn dest_text(d: Dest, kind: ShaderKind) -> String {
        match d {
            Dest::Temp { index, rel: false } => format!("r{index}"),
            Dest::Temp { index, rel: true } => format!("r[{index}+aL]"),
            Dest::Export(r) => export_name(kind, r).unwrap_or_else(|| format!("export{r}")),
        }
    }

    /// Writes the instruction: the vector line, then the scalar one as
    /// `+ op` if both issue; `nop` if neither does anything.
    pub fn write(&self, f: &mut impl fmt::Write, kind: ShaderKind, indent: &str) -> fmt::Result {
        let pred = match self.predicate() {
            None => "",
            Some(true) => "(p0) ",
            Some(false) => "(!p0) ",
        };
        let (v, s) = (self.vector_live(), self.scalar_live());
        if !v && !s {
            return writeln!(f, "{indent}{pred}nop");
        }
        if v {
            let name = VECTOR_OPS[self.vector_op() as usize]
                .map(str::to_owned)
                .unwrap_or_else(|| format!("vop{}", self.vector_op()));
            let sat = if bits(self.0[0], 24, 1) == 1 {
                "_sat"
            } else {
                ""
            };
            let mask: String = self.vector_write().iter().collect();
            let mask = if mask == "xyzw" {
                String::new()
            } else {
                format!(".{mask}")
            };
            write!(
                f,
                "{indent}{pred}{name}{sat} {}{mask}",
                Self::dest_text(self.vector_dest(), kind)
            )?;
            for s in self.vector_srcs() {
                write!(f, ", {s}")?;
            }
            writeln!(f)?;
        }
        if s {
            let op = self.scalar_op();
            let name = SCALAR_OPS[op as usize]
                .map(|(n, _)| n.to_owned())
                .unwrap_or_else(|| format!("sop{op}"));
            let sat = if bits(self.0[0], 25, 1) == 1 {
                "_sat"
            } else {
                ""
            };
            let m = self.scalar_mask();
            let mask: String = (0..4)
                .map(|i| if m & (1 << i) != 0 { comp(i) } else { '_' })
                .collect();
            let lead = if v { "  + " } else { "" };
            write!(
                f,
                "{indent}{lead}{pred}{name}{sat} {}.{mask}",
                Self::dest_text(self.scalar_dest(), kind)
            )?;
            for s in self.scalar_srcs() {
                write!(f, ", {s}")?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}
