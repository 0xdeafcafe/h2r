//! The XDK compiled-shader header: where a shader's literal constants and
//! microcode are, and which registers the literals load.
//!
//! ```text
//! +0x00 u32 magic        0x102a in the top half, a version below
//! +0x04 u32 size         this header's bytes
//! +0x08 u32 data size    literal constants + microcode, stored elsewhere
//! +0x0c u32 path         offset of the debug-database path (0: none)
//! +0x14 u32 literals     offset of the literal table (0: none)
//! +0x18 u32 code info    offset of: u32 literal bytes, u32 microcode bytes, ...
//! literal table: +0x10 u32 byte count of the entries, then entries
//!                u16 first register, u16 float count
//! ```
//!
//! The data the header describes is the literal constants (big-endian
//! `f32`, four a register) followed by the microcode. Offsets are from the
//! header's start; all words are big-endian.

use crate::{Error, Result, ShaderKind};

/// The top half of [`Container::magic`].
pub const MAGIC_HI: u32 = 0x102a;

/// A parsed header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    /// The magic word.
    pub magic: u32,
    /// The header's size in bytes.
    pub size: u32,
    /// Bytes of literal constants plus microcode.
    pub data_size: u32,
    /// Bytes of literal constants at the data's start.
    pub literal_bytes: u32,
    /// Bytes of microcode after them.
    pub code_bytes: u32,
    /// The debug-database path the compiler recorded, if any.
    pub path: Option<String>,
    /// The literal table's first entry when it has exactly one: the first
    /// register (in the unified file, pixel registers from 256) and the
    /// float count. `None` for no table or a form not read here.
    pub literals: Option<(u32, u32)>,
}

fn be32(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_be_bytes(s.try_into().unwrap()))
        .ok_or_else(|| Error::Container(format!("word at {o:#x} past {:#x} bytes", b.len())))
}

impl Container {
    /// Reads the size word of a header from its first 8 bytes, to know how
    /// much to read.
    pub fn peek_size(head: &[u8]) -> Result<u32> {
        let magic = be32(head, 0)?;
        if magic >> 16 != MAGIC_HI {
            return Err(Error::Container(format!("magic {magic:#010x}")));
        }
        be32(head, 4)
    }

    /// Parses a whole header.
    pub fn parse(b: &[u8]) -> Result<Self> {
        let size = Self::peek_size(b)?;
        if (size as usize) > b.len() || size < 0x1c {
            return Err(Error::Container(format!(
                "size {size:#x} with {:#x} bytes",
                b.len()
            )));
        }
        let b = &b[..size as usize];
        let data_size = be32(b, 8)?;
        let path = match be32(b, 0xc)? {
            0 => None,
            o => {
                let len = be32(b, o as usize + 4)? as usize;
                let at = o as usize + 8;
                let s = b
                    .get(at..at + len)
                    .ok_or_else(|| Error::Container("path past the header".into()))?;
                Some(String::from_utf8_lossy(s).into_owned())
            }
        };
        let (literal_bytes, code_bytes) = match be32(b, 0x18)? {
            0 => (0, data_size),
            o => (be32(b, o as usize)?, be32(b, o as usize + 4)?),
        };
        if literal_bytes.checked_add(code_bytes) != Some(data_size) {
            return Err(Error::Container(format!(
                "literals {literal_bytes:#x} + code {code_bytes:#x} != data {data_size:#x}"
            )));
        }
        let literals = match be32(b, 0x14)? {
            0 => None,
            o => {
                let o = o as usize;
                let n = be32(b, o + 0x10)?;
                let first = be32(b, o + 0x14)?;
                (n == 0x14 && (first & 0xffff) * 4 == literal_bytes)
                    .then_some((first >> 16, first & 0xffff))
            }
        };
        Ok(Self {
            magic: be32(b, 0)?,
            size,
            data_size,
            literal_bytes,
            code_bytes,
            path,
            literals,
        })
    }

    /// The literal constants as `(register, [x, y, z, w])`, registers
    /// numbered as the shader's own `c` operands, if the table was read.
    pub fn literal_registers(&self, data: &[u8], kind: ShaderKind) -> Option<Vec<(u32, [f32; 4])>> {
        let (first, floats) = self.literals?;
        let base = match kind {
            ShaderKind::Pixel => first.checked_sub(256)?,
            ShaderKind::Vertex => first,
        };
        let bytes = data.get(..floats as usize * 4)?;
        Some(
            bytes
                .chunks_exact(16)
                .enumerate()
                .map(|(i, c)| {
                    let f = |j: usize| f32::from_be_bytes(c[j * 4..j * 4 + 4].try_into().unwrap());
                    (base + i as u32, [f(0), f(1), f(2), f(3)])
                })
                .collect(),
        )
    }

    /// The microcode words from the data the header describes.
    pub fn microcode(&self, data: &[u8]) -> Result<Vec<u32>> {
        let at = self.literal_bytes as usize;
        let code = data.get(at..at + self.code_bytes as usize).ok_or_else(|| {
            Error::Container(format!(
                "data is {:#x} bytes, header wants {:#x}",
                data.len(),
                self.data_size
            ))
        })?;
        if code.len() % 4 != 0 {
            return Err(Error::Container(format!("code is {:#x} bytes", code.len())));
        }
        Ok(code
            .chunks_exact(4)
            .map(|c| u32::from_be_bytes(c.try_into().unwrap()))
            .collect())
    }
}
