//! A converted tag ([`Converted`], from `map::converted`) and the helpers
//! that build its block tree.

use map::build::Block;

pub use map::converted::{Converted, SELF_ID};

/// Little helpers for building blocks.
pub(crate) trait BlockExt {
    fn put_i16(&mut self, at: usize, v: i16) -> &mut Self;
    fn put_u8(&mut self, at: usize, v: u8) -> &mut Self;
    fn put_f32s(&mut self, at: usize, v: &[f32]) -> &mut Self;
}
impl BlockExt for Block {
    fn put_i16(&mut self, at: usize, v: i16) -> &mut Self {
        self.put_u16(at, v as u16)
    }
    fn put_u8(&mut self, at: usize, v: u8) -> &mut Self {
        self.bytes[at] = v;
        self
    }
    fn put_f32s(&mut self, at: usize, v: &[f32]) -> &mut Self {
        for (i, x) in v.iter().enumerate() {
            self.put_f32(at + 4 * i, *x);
        }
        self
    }
}

/// Concatenates fixed-size element blocks into one block-array child.
pub(crate) fn array(elements: Vec<Block>, stride: usize) -> Block {
    let mut out = Block::zeroed(elements.len() * stride);
    for (i, e) in elements.into_iter().enumerate() {
        assert_eq!(e.bytes.len(), stride);
        out.bytes[i * stride..(i + 1) * stride].copy_from_slice(&e.bytes);
        for mut f in e.fixups {
            f.offset += (i * stride) as u32;
            out.fixups.push(f);
        }
    }
    out
}
