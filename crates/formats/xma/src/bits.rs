//! MSB-first bit reader over a byte slice, bounded to a bit length.

use crate::{Error, Result};

#[derive(Clone)]
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> BitReader<'a> {
    /// Reads `bits` bits of `data` (at most `data.len() * 8`).
    pub fn new(data: &'a [u8], bits: usize) -> Self {
        Self { data, pos: 0, end: bits.min(data.len() * 8) }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.end - self.pos
    }

    /// The next `n` (at most 32) bits without consuming them; bits past the
    /// end read as zero.
    pub fn peek(&self, n: u32) -> u32 {
        debug_assert!(n <= 32);
        if n == 0 {
            return 0;
        }
        let byte = self.pos / 8;
        let mut word = 0u64;
        for i in 0..5 {
            word <<= 8;
            if let Some(&b) = self.data.get(byte + i) {
                word |= u64::from(b);
            }
        }
        let shift = 40 - (self.pos % 8) as u32 - n;
        let v = ((word >> shift) & ((1u64 << n) - 1)) as u32;
        // Zero any bits that fall past `end` inside the last byte.
        let past = (self.pos + n as usize).saturating_sub(self.end) as u32;
        if past >= n { 0 } else { (v >> past) << past }
    }

    pub fn read(&mut self, n: u32) -> Result<u32> {
        if n as usize > self.remaining() {
            return Err(Error::Truncated { bit: self.pos });
        }
        let v = self.peek(n);
        self.pos += n as usize;
        Ok(v)
    }

    pub fn bit(&mut self) -> Result<bool> {
        Ok(self.read(1)? == 1)
    }

    /// `n`-bit two's complement value.
    pub fn read_signed(&mut self, n: u32) -> Result<i32> {
        let v = self.read(n)?;
        Ok(((v << (32 - n)) as i32) >> (32 - n))
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        if n > self.remaining() {
            return Err(Error::Truncated { bit: self.pos });
        }
        self.pos += n;
        Ok(())
    }
}

/// Appends bit runs to a byte buffer, MSB first.
#[derive(Default, Clone)]
pub(crate) struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

impl BitWriter {
    pub fn len(&self) -> usize {
        self.bits
    }

    /// Appends `count` bits of `src` starting at bit `start`.
    pub fn push(&mut self, src: &[u8], start: usize, count: usize) {
        let mut r = BitReader::new(src, start + count);
        r.pos = start;
        let mut left = count;
        while left > 0 {
            let n = left.min(24) as u32;
            let v = r.peek(n);
            r.pos += n as usize;
            self.push_value(v, n);
            left -= n as usize;
        }
    }

    /// Appends the low `n` (at most 24) bits of `v`, MSB first.
    pub fn push_value(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            if self.bits % 8 == 0 {
                self.bytes.push(0);
            }
            if (v >> i) & 1 != 0 {
                *self.bytes.last_mut().unwrap() |= 0x80 >> (self.bits % 8);
            }
            self.bits += 1;
        }
    }

    pub fn into_parts(self) -> (Vec<u8>, usize) {
        (self.bytes, self.bits)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_msb_first_across_bytes() {
        let data = [0b1010_1100, 0b0101_0011, 0xFF];
        let mut r = BitReader::new(&data, 24);
        assert_eq!(r.read(1).unwrap(), 1);
        assert_eq!(r.read(3).unwrap(), 0b010);
        assert_eq!(r.read(8).unwrap(), 0b1100_0101);
        assert_eq!(r.position(), 12);
        assert_eq!(r.read(12).unwrap(), 0b0011_1111_1111);
        assert!(r.read(1).is_err());
    }

    #[test]
    fn reads_32_bits_at_odd_offsets() {
        let data = [0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC];
        let mut r = BitReader::new(&data, 48);
        r.skip(4).unwrap();
        assert_eq!(r.read(32).unwrap(), 0x2345_6789);
        assert_eq!(r.remaining(), 12);
    }

    #[test]
    fn honours_bit_length_and_zero_fills_peek() {
        let data = [0xFF, 0xFF];
        let mut r = BitReader::new(&data, 10);
        assert_eq!(r.peek(12), 0b1111_1111_1100);
        assert_eq!(r.read(10).unwrap(), 0x3FF);
        assert!(matches!(r.read(1), Err(Error::Truncated { bit: 10 })));
    }

    #[test]
    fn signed_values() {
        let data = [0b1000_0001, 0b1111_1100];
        let mut r = BitReader::new(&data, 16);
        assert_eq!(r.read_signed(6).unwrap(), -32);
        assert_eq!(r.read_signed(6).unwrap(), 31);
    }

    #[test]
    fn writer_round_trips_unaligned_runs() {
        let src = [0b1011_0110, 0b0101_1100];
        let mut w = BitWriter::default();
        w.push(&src, 3, 9);
        w.push(&src, 0, 2);
        let (bytes, bits) = w.into_parts();
        assert_eq!(bits, 11);
        let mut r = BitReader::new(&bytes, bits);
        assert_eq!(r.read(9).unwrap(), 0b1_0110_0101);
        assert_eq!(r.read(2).unwrap(), 0b10);
    }
}
