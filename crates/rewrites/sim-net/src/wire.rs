//! The layer's packet: an envelope that carries the tick, the sender's
//! newest input number and acknowledgements from the start, then the
//! streams in one bit stream. The retail profile fills the acknowledgement
//! fields as retail's channel does (`0x95e40`, `0x96360`: sequence and mask)
//! and ignores the tick and input number; rewind, reconciliation and delta
//! compression read them when a host setting turns them on.
//!
//! Widths come from [`NetLimits`], never a literal: a wider lobby or entity
//! table is a wider field, not a new wire.

use crate::limits::NetLimits;

/// Bits written least significant first, into bytes in order.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

impl BitWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The low `width` bits of `value`.
    pub fn uint(&mut self, value: u64, width: u32) {
        assert!(width <= 64, "sim-net: a {width}-bit field");
        assert!(width == 64 || value >> width == 0, "sim-net: {value} does not fit {width} bits");
        for i in 0..width {
            if self.bits % 8 == 0 {
                self.bytes.push(0);
            }
            if value >> i & 1 != 0 {
                *self.bytes.last_mut().expect("a byte was pushed") |= 1 << (self.bits % 8);
            }
            self.bits += 1;
        }
    }

    pub fn bool(&mut self, v: bool) {
        self.uint(u64::from(v), 1);
    }

    pub fn f32(&mut self, v: f32) {
        self.uint(u64::from(v.to_bits()), 32);
    }

    pub fn len_bits(&self) -> usize {
        self.bits
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// A read past the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Truncated;

/// [`BitWriter`]'s reader.
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn uint(&mut self, width: u32) -> Result<u64, Truncated> {
        assert!(width <= 64, "sim-net: a {width}-bit field");
        if self.at + width as usize > self.bytes.len() * 8 {
            return Err(Truncated);
        }
        let mut v = 0u64;
        for i in 0..width {
            let bit = self.bytes[self.at / 8] >> (self.at % 8) & 1;
            v |= u64::from(bit) << i;
            self.at += 1;
        }
        Ok(v)
    }

    pub fn bool(&mut self) -> Result<bool, Truncated> {
        Ok(self.uint(1)? != 0)
    }

    pub fn f32(&mut self) -> Result<f32, Truncated> {
        Ok(f32::from_bits(self.uint(32)? as u32))
    }
}

/// The bits a field naming one of `n` things takes.
pub const fn index_bits(n: usize) -> u32 {
    if n <= 1 { 1 } else { usize::BITS - (n - 1).leading_zeros() }
}

/// The envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    /// The sender's sequence number for this packet.
    pub sequence: u16,
    /// The newest sequence received from the other end, and the 32 before it.
    pub ack: u16,
    pub ack_mask: u32,
    /// The sender's simulation tick. Unused by the retail profile.
    pub tick: u32,
    /// The sender's newest input number. Unused by the retail profile.
    pub input: u32,
}

impl Header {
    pub const BITS: u32 = 16 + 16 + 32 + 32 + 32;

    pub fn write(&self, w: &mut BitWriter) {
        w.uint(u64::from(self.sequence), 16);
        w.uint(u64::from(self.ack), 16);
        w.uint(u64::from(self.ack_mask), 32);
        w.uint(u64::from(self.tick), 32);
        w.uint(u64::from(self.input), 32);
    }

    pub fn read(r: &mut BitReader<'_>) -> Result<Self, Truncated> {
        Ok(Self {
            sequence: r.uint(16)? as u16,
            ack: r.uint(16)? as u16,
            ack_mask: r.uint(32)? as u32,
            tick: r.uint(32)? as u32,
            input: r.uint(32)? as u32,
        })
    }

    /// Whether `sequence` is acknowledged by this header.
    pub fn acks(&self, sequence: u16) -> bool {
        let back = self.ack.wrapping_sub(sequence);
        back == 0 || (1..=32).contains(&back) && self.ack_mask >> (back - 1) & 1 != 0
    }
}

/// An entity slot on the wire, at the width the limits give.
pub fn write_slot(w: &mut BitWriter, limits: &NetLimits, slot: usize) {
    assert!(slot < limits.entities, "sim-net: entity slot {slot} past {}", limits.entities);
    w.uint(slot as u64, index_bits(limits.entities));
}

pub fn read_slot(r: &mut BitReader<'_>, limits: &NetLimits) -> Result<usize, Truncated> {
    Ok(r.uint(index_bits(limits.entities))? as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_round_trip_least_significant_first() {
        let mut w = BitWriter::new();
        w.uint(0b101, 3);
        w.bool(true);
        w.uint(0xabcd, 16);
        w.f32(-2.5);
        assert_eq!(w.len_bits(), 52);
        let bytes = w.finish();
        assert_eq!(bytes[0] & 0xf, 0b1101);
        let mut r = BitReader::new(&bytes);
        assert_eq!(r.uint(3), Ok(0b101));
        assert_eq!(r.bool(), Ok(true));
        assert_eq!(r.uint(16), Ok(0xabcd));
        assert_eq!(r.f32(), Ok(-2.5));
        assert_eq!(r.uint(5), Err(Truncated));
    }

    #[test]
    fn the_header_carries_tick_input_and_acks() {
        let h = Header { sequence: 9, ack: 40, ack_mask: 0b101, tick: 1234, input: 77 };
        let mut w = BitWriter::new();
        h.write(&mut w);
        assert_eq!(w.len_bits() as u32, Header::BITS);
        assert_eq!(Header::read(&mut BitReader::new(&w.finish())), Ok(h));
        assert!(h.acks(40) && h.acks(39) && !h.acks(38) && h.acks(37) && !h.acks(41));
    }

    #[test]
    fn slot_width_follows_the_limits() {
        assert_eq!(index_bits(NetLimits::RETAIL.entities), 10);
        assert_eq!(index_bits(4096), 12);
        assert_eq!(index_bits(1), 1);
        let wide = NetLimits { entities: 4096, ..NetLimits::RETAIL };
        let mut w = BitWriter::new();
        write_slot(&mut w, &wide, 4095);
        assert_eq!(read_slot(&mut BitReader::new(&w.finish()), &wide), Ok(4095));
    }
}
