//! Fetch instructions: vertex fetch and the texture fetch family, in three
//! words.
//!
//! ```text
//! common  w0: opcode 0..5, src 5..11, src_rel 11, dst 12..18, dst_rel 18
//!         w1: dst_swz 0..12 (3 bits a component), predicated 31
//!         w2: pred_cond 31
//! vfetch  w0: must_be_one 19, const 20..25, const_sel 25..27, prefetch 27..30,
//!             src_swz 30..32
//!         w1: signed 12, integer 13, signed_rf 14, round_index 15,
//!             format 16..22, exp_adjust 24..30 (signed), mini 30
//!         w2: stride 0..8, offset 8..31 (signed)
//! tfetch  w0: valid_only 19, const 20..25, unnormalised 25, src_swz 26..32
//!         w1: mag 12..14, min 14..16, mip 16..18, aniso 18..21, arbitrary 21..24,
//!             vol_mag 24..26, vol_min 26..28, computed_lod 28, reg_lod 29
//!         w2: reg_gradients 0, sample_location 1, lod_bias 2..9 (signed, /16),
//!             dimension 14..16, offset x/y/z 16..21/21..26/26..31 (signed, /2)
//! ```

use std::fmt;

use crate::{bits, comp, sext};

/// Opcode numbers.
pub mod op {
    #![allow(missing_docs)]
    pub const VERTEX_FETCH: u32 = 0;
    pub const TEXTURE_FETCH: u32 = 1;
    pub const GET_BORDER_COLOR_FRAC: u32 = 16;
    pub const GET_COMPUTED_LOD: u32 = 17;
    pub const GET_GRADIENTS: u32 = 18;
    pub const GET_WEIGHTS: u32 = 19;
    pub const SET_LOD: u32 = 24;
    pub const SET_GRADIENTS_H: u32 = 25;
    pub const SET_GRADIENTS_V: u32 = 26;
}

/// One fetch instruction, as its three words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fetch(pub [u32; 3]);

/// Vertex data format names, by number; `None` where the number has none.
pub fn vertex_format(n: u32) -> Option<&'static str> {
    Some(match n {
        6 => "8_8_8_8",
        7 => "2_10_10_10",
        16 => "10_11_11",
        17 => "11_11_10",
        25 => "16_16",
        26 => "16_16_16_16",
        31 => "16_16_float",
        32 => "16_16_16_16_float",
        33 => "32",
        34 => "32_32",
        35 => "32_32_32_32",
        36 => "32_float",
        37 => "32_32_float",
        38 => "32_32_32_32_float",
        57 => "32_32_32_float",
        _ => return None,
    })
}

const FILTERS: [&str; 4] = ["point", "linear", "basemap", "keep"];
const ANISO: [&str; 8] = [
    "disabled", "1to1", "2to1", "4to1", "8to1", "16to1", "aniso6", "keep",
];

impl Fetch {
    /// The opcode, 0 to 31.
    pub fn opcode(&self) -> u32 {
        bits(self.0[0], 0, 5)
    }

    /// The mnemonic; `None` for an opcode with no known meaning.
    pub fn name(&self) -> Option<&'static str> {
        let dim = self.dimension() as usize;
        Some(match self.opcode() {
            op::VERTEX_FETCH => {
                if self.is_mini() {
                    "vfetch_mini"
                } else {
                    "vfetch"
                }
            }
            op::TEXTURE_FETCH => ["tfetch1D", "tfetch2D", "tfetch3D", "tfetchCube"][dim],
            op::GET_BORDER_COLOR_FRAC => ["getBCF1D", "getBCF2D", "getBCF3D", "getBCFCube"][dim],
            op::GET_COMPUTED_LOD => [
                "getCompTexLOD1D",
                "getCompTexLOD2D",
                "getCompTexLOD3D",
                "getCompTexLODCube",
            ][dim],
            op::GET_GRADIENTS => "getGradients",
            op::GET_WEIGHTS => [
                "getWeights1D",
                "getWeights2D",
                "getWeights3D",
                "getWeightsCube",
            ][dim],
            op::SET_LOD => "setTexLOD",
            op::SET_GRADIENTS_H => "setGradientH",
            op::SET_GRADIENTS_V => "setGradientV",
            _ => return None,
        })
    }

    /// Whether this is a vertex fetch.
    pub fn is_vertex(&self) -> bool {
        self.opcode() == op::VERTEX_FETCH
    }

    /// A vertex fetch that reuses the previous full fetch's source and
    /// constant.
    pub fn is_mini(&self) -> bool {
        self.is_vertex() && bits(self.0[1], 30, 1) == 1
    }

    /// Texture dimension: 0 1D, 1 2D, 2 3D or stacked, 3 cube.
    pub fn dimension(&self) -> u32 {
        bits(self.0[2], 14, 2)
    }

    /// The fetch constant: `tf0..31` for a texture, `0..95` for a vertex
    /// fetch.
    pub fn constant(&self) -> u32 {
        let w0 = self.0[0];
        if self.is_vertex() {
            bits(w0, 20, 5) * 3 + bits(w0, 25, 2)
        } else {
            bits(w0, 20, 5)
        }
    }

    /// Predicated on `p0`, and the value that runs it.
    pub fn predicate(&self) -> Option<bool> {
        (bits(self.0[1], 31, 1) == 1).then_some(bits(self.0[2], 31, 1) == 1)
    }

    /// Destination register.
    pub fn dest(&self) -> u32 {
        bits(self.0[0], 12, 6)
    }

    /// Source register.
    pub fn src(&self) -> u32 {
        bits(self.0[0], 5, 6)
    }

    /// The destination swizzle as four chars: `x y z w`, `0`, `1`, or `_`
    /// (keep).
    pub fn dest_swizzle(&self) -> [char; 4] {
        let s = bits(self.0[1], 0, 12);
        std::array::from_fn(|i| match (s >> (3 * i)) & 7 {
            c @ 0..=3 => comp(c),
            4 => '0',
            5 => '1',
            6 => '?',
            _ => '_',
        })
    }

    fn has_dest(&self) -> bool {
        !matches!(
            self.opcode(),
            op::SET_LOD | op::SET_GRADIENTS_H | op::SET_GRADIENTS_V
        )
    }

    fn src_components(&self) -> u32 {
        match self.opcode() {
            op::VERTEX_FETCH | op::SET_LOD => 1,
            op::GET_GRADIENTS => 2,
            op::SET_GRADIENTS_H | op::SET_GRADIENTS_V => 3,
            _ => [1, 2, 3, 3][self.dimension() as usize],
        }
    }

    fn reg(index: u32, rel: bool) -> String {
        if rel {
            format!("r[{index}+aL]")
        } else {
            format!("r{index}")
        }
    }

    /// Writes the instruction as one line. A mini vertex fetch prints no
    /// source or constant: it reuses the previous full fetch's.
    pub fn write(&self, f: &mut impl fmt::Write, indent: &str) -> fmt::Result {
        let [w0, w1, w2] = self.0;
        let pred = match self.predicate() {
            None => "",
            Some(true) => "(p0) ",
            Some(false) => "(!p0) ",
        };
        let name = self
            .name()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("fop{}", self.opcode()));
        write!(f, "{indent}{pred}{name}")?;
        let mut args = Vec::new();
        if self.has_dest() {
            let sw: String = self.dest_swizzle().iter().collect();
            let sw = if sw == "xyzw" {
                String::new()
            } else {
                format!(".{sw}")
            };
            args.push(format!(
                "{}{sw}",
                Self::reg(self.dest(), bits(w0, 18, 1) == 1)
            ));
        }
        if self.is_vertex() {
            if !self.is_mini() {
                args.push(format!(
                    "{}.{}",
                    Self::reg(self.src(), bits(w0, 11, 1) == 1),
                    comp(bits(w0, 30, 2))
                ));
                args.push(format!("vf{}", self.constant()));
            }
            let fmt = bits(w1, 16, 6);
            args.push(
                vertex_format(fmt)
                    .map(|s| format!("format={s}"))
                    .unwrap_or_else(|| format!("format={fmt}")),
            );
            let (stride, offset) = (bits(w2, 0, 8), sext(bits(w2, 8, 23), 23));
            if !self.is_mini() && stride != 0 {
                args.push(format!("stride={stride}"));
            }
            if offset != 0 {
                args.push(format!("offset={offset}"));
            }
            if bits(w1, 12, 1) == 1 {
                args.push("signed".into());
            }
            if bits(w1, 13, 1) == 1 {
                args.push("integer".into());
            }
            let exp = sext(bits(w1, 24, 6), 6);
            if exp != 0 {
                args.push(format!("exp_adjust={exp}"));
            }
            if bits(w0, 27, 3) != 0 {
                args.push(format!("prefetch={}", bits(w0, 27, 3) + 1));
            }
            if bits(w1, 15, 1) == 1 {
                args.push("round_index".into());
            }
        } else {
            let mut src = Self::reg(self.src(), bits(w0, 11, 1) == 1);
            src.push('.');
            let sw = bits(w0, 26, 6);
            for j in 0..self.src_components() {
                src.push(comp((sw >> (2 * j)) & 3));
            }
            args.push(src);
            let texture = matches!(
                self.opcode(),
                op::TEXTURE_FETCH
                    | op::GET_BORDER_COLOR_FRAC
                    | op::GET_COMPUTED_LOD
                    | op::GET_GRADIENTS
                    | op::GET_WEIGHTS
            );
            if texture {
                args.push(format!("tf{}", self.constant()));
                if bits(w0, 19, 1) == 0 {
                    args.push("valid_only=false".into());
                }
                if bits(w0, 25, 1) == 1 {
                    args.push("unnormalized".into());
                }
                for (label, lo) in [
                    ("mag", 12),
                    ("min", 14),
                    ("mip", 16),
                    ("vol_mag", 24),
                    ("vol_min", 26),
                ] {
                    let v = bits(w1, lo, 2);
                    if v != 3 {
                        args.push(format!("{label}={}", FILTERS[v as usize]));
                    }
                }
                let aniso = bits(w1, 18, 3);
                if aniso != 7 {
                    args.push(format!("aniso={}", ANISO[aniso as usize]));
                }
                if bits(w1, 28, 1) == 0 {
                    args.push("no_computed_lod".into());
                }
                if bits(w1, 29, 1) == 1 {
                    args.push("register_lod".into());
                }
                if bits(w2, 0, 1) == 1 {
                    args.push("register_gradients".into());
                }
                if bits(w2, 1, 1) == 1 {
                    args.push("sample_at_centroid".into());
                }
                let bias = sext(bits(w2, 2, 7), 7);
                if bias != 0 {
                    args.push(format!("lod_bias={}", bias as f32 / 16.0));
                }
                let n = self.src_components();
                for (j, (label, lo)) in [("offset_x", 16), ("offset_y", 21), ("offset_z", 26)]
                    .into_iter()
                    .enumerate()
                {
                    let o = sext(bits(w2, lo, 5), 5);
                    if (j as u32) < n && o != 0 {
                        args.push(format!("{label}={}", o as f32 / 2.0));
                    }
                }
            }
        }
        let mut line = String::new();
        for (i, a) in args.iter().enumerate() {
            line.push_str(if i == 0 { " " } else { ", " });
            line.push_str(a);
        }
        writeln!(f, "{line}")
    }
}
