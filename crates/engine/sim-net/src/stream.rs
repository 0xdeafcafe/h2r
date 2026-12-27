//! Retail's bit stream: one fixed-size buffer read and written least
//! significant bit first, with a position that moves even when the buffer
//! is full. Every field codec in retail sits on it.
//!
//! | Retail | Here |
//! |---|---|
//! | `0x1957d0` read one bit | [`Stream::read_bit`] |
//! | `0x1959c0` read up to 32 bits | [`Stream::read_bits`] |
//! | `0x195820` read a run of bits into a buffer | [`Stream::read_raw`] |
//! | `0x194830` write one bit | [`Stream::write_bit`] |
//! | `0x195720` write up to 32 bits | [`Stream::write_bits`] |
//! | `0x1955d0` write a run of bits from a buffer | [`Stream::write_raw`] |
//! | `0x194710` end a marked span, keeping or rolling it back | [`Stream::rollback`], [`Stream::pop_marker`] |
//!
//! Past the end nothing is read or written but the position still moves by
//! the width asked for, so a decoder that runs off the end sees zeros and a
//! caller can tell from [`Stream::overrun`]. The buffer is written into
//! zeroed (retail's callers zero it), so a write ORs. Retail keeps its
//! markers in a four-deep array; here the depth is not limited, which only
//! differs where retail would overwrite its own counters.

/// The stream's mode word (`stream + 0xc`): 1 writes, 3 reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Write,
    Read,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    /// `size` bytes, plus slack: a one-bit read at exactly the end looks at
    /// the byte after the buffer (`0x1957d0` compares `pos > size * 8`), which
    /// retail leaves to whatever follows; the slack is zero here.
    data: Vec<u8>,
    size: usize,
    pub mode: Mode,
    /// Bits read or written so far (`stream + 0x10`).
    pub pos: i32,
    markers: Vec<i32>,
    /// Bits the last rollback cleared (`stream + 0x2c`).
    pub last_rollback_bits: i32,
    /// Rollbacks that cleared something (`stream + 0x30`).
    pub rollbacks: i32,
    /// A read met a face code past retail's table, where retail reads the
    /// words that follow it in the image (`quantize::BadFace`): its result
    /// from there is not reproducible, and a differential skips the case.
    pub bad_face: bool,
}

impl Stream {
    const SLACK: usize = 8;

    /// An empty buffer of `size` bytes to write into.
    pub fn writer(size: usize) -> Self {
        Self::new(vec![0; size], Mode::Write)
    }

    /// A buffer to read.
    pub fn reader(bytes: &[u8]) -> Self {
        Self::new(bytes.to_vec(), Mode::Read)
    }

    fn new(mut data: Vec<u8>, mode: Mode) -> Self {
        let size = data.len();
        data.resize(size + Self::SLACK, 0);
        Self { data, size, mode, pos: 0, markers: Vec::new(), last_rollback_bits: 0, rollbacks: 0, bad_face: false }
    }

    pub fn size_bytes(&self) -> usize {
        self.size
    }

    /// The buffer (`size` bytes).
    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.size]
    }

    /// Bits left (`size * 8 - pos`); negative once the position is past the end.
    pub fn remaining(&self) -> i32 {
        self.size as i32 * 8 - self.pos
    }

    /// The position is past the end: something was asked for that did not fit.
    pub fn overrun(&self) -> bool {
        self.remaining() < 0
    }

    fn bit_at(&self, at: i32) -> bool {
        let byte = (at >> 3) as usize;
        self.data.get(byte).is_some_and(|b| b >> (at & 7) & 1 != 0)
    }

    fn set_bit(&mut self, at: i32) {
        self.data[(at >> 3) as usize] |= 1 << (at & 7);
    }

    /// `0x1957d0`.
    pub fn read_bit(&mut self) -> bool {
        let bit = self.pos <= self.size as i32 * 8 && self.pos >= 0 && self.bit_at(self.pos);
        self.pos += 1;
        bit
    }

    /// `0x1959c0`: the next `n` bits (at most 32), as many as are left; the
    /// position moves by `n`.
    pub fn read_bits(&mut self, n: u32) -> u32 {
        assert!(n <= 32, "sim-net: read_bits of {n} bits");
        let k = self.remaining().min(n as i32);
        let mut v = 0u32;
        for i in 0..k.max(0) {
            if self.bit_at(self.pos + i) {
                v |= 1 << i;
            }
        }
        self.pos += n as i32;
        v
    }

    /// `0x195820`: `n` bits into `out`. Only the bytes that hold what was
    /// left of the stream are written (`ceil(min(n, left) / 8)` of them, the
    /// bits past it in the last one zero); retail leaves the rest of `out`
    /// as it was.
    pub fn read_raw(&mut self, n: u32, out: &mut [u8]) {
        assert!(out.len() * 8 >= n as usize, "sim-net: read_raw of {n} bits into {} bytes", out.len());
        let k = self.remaining().min(n as i32);
        for b in out.iter_mut().take((k.max(0) as usize).div_ceil(8)) {
            *b = 0;
        }
        for i in 0..k.max(0) {
            if self.bit_at(self.pos + i) {
                out[(i >> 3) as usize] |= 1 << (i & 7);
            }
        }
        self.pos += n as i32;
    }

    /// Advance the write cursor by one bit. This alone writes a zero
    /// terminator in a pre-cleared buffer, even past the end.
    pub fn advance_one_bit(position: i32) -> i32 {
        position.wrapping_add(1)
    }

    /// `0x194830`.
    pub fn write_bit(&mut self, bit: bool) {
        if self.remaining() >= 1 && bit {
            self.set_bit(self.pos);
        }
        self.pos = Self::advance_one_bit(self.pos);
    }

    /// `0x195720`: the low `n` bits of `value` (at most 32); what does not
    /// fit is dropped, the position still moves by `n`.
    pub fn write_bits(&mut self, value: u32, n: u32) {
        assert!(n <= 32, "sim-net: write_bits of {n} bits");
        let k = self.remaining().min(n as i32);
        for i in 0..k.max(0) {
            if value >> i & 1 != 0 {
                self.set_bit(self.pos + i);
            }
        }
        self.pos += n as i32;
    }

    /// `0x1955d0`: the first `n` bits of `src`.
    pub fn write_raw(&mut self, src: &[u8], n: u32) {
        assert!(src.len() * 8 >= n as usize, "sim-net: write_raw of {n} bits from {} bytes", src.len());
        let k = self.remaining().min(n as i32);
        for i in 0..k.max(0) {
            if src[(i >> 3) as usize] >> (i & 7) & 1 != 0 {
                self.set_bit(self.pos + i);
            }
        }
        self.pos += n as i32;
    }

    /// Opens a span at the position (`stream + 0x1c + 4 * count`).
    pub fn push_marker(&mut self) {
        self.markers.push(self.pos);
    }

    /// `0x194710(0)`: closes the newest span and keeps what it wrote.
    pub fn pop_marker(&mut self) {
        self.markers.pop().expect("sim-net: a span was closed that was never opened");
    }

    /// `0x194710(1)`: closes the newest span and, on a writer, clears
    /// everything from its start to the end of the buffer and moves the
    /// position back; on a reader only the position moves back.
    pub fn rollback(&mut self) {
        let m = self.markers.pop().expect("sim-net: a span was rolled back that was never opened");
        if self.mode == Mode::Write && m < self.pos {
            self.last_rollback_bits = self.pos - m;
            self.rollbacks += 1;
            let at = (m >> 3) as usize;
            if at < self.size {
                self.data[at] &= ((1u16 << (m & 7)) - 1) as u8;
                self.data[at + 1..self.size].fill(0);
            }
        }
        self.pos = m;
    }

    /// Spans still open.
    pub fn open_spans(&self) -> usize {
        self.markers.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_go_in_least_significant_first_and_come_back() {
        let mut w = Stream::writer(8);
        w.write_bits(0b101, 3);
        w.write_bit(true);
        w.write_bits(0xabcd, 16);
        assert_eq!(w.pos, 20);
        let mut r = Stream::reader(w.bytes());
        assert_eq!(r.read_bits(3), 0b101);
        assert!(r.read_bit());
        assert_eq!(r.read_bits(16), 0xabcd);
    }

    #[test]
    fn a_full_stream_drops_bits_but_the_position_moves() {
        let mut w = Stream::writer(1);
        w.write_bits(0xffff, 16);
        assert_eq!((w.bytes(), w.pos, w.overrun()), (&[0xff][..], 16, true));
        w.write_bit(true);
        assert_eq!((w.bytes(), w.pos, w.overrun()), (&[0xff][..], 17, true));
        // A stream filled to its last bit is not past the end.
        let mut exact = Stream::writer(1);
        exact.write_bits(0xff, 8);
        assert_eq!((exact.pos, exact.overrun()), (8, false));
        let mut r = Stream::reader(&[0xff]);
        assert_eq!(r.read_bits(12), 0xff);
        assert_eq!(r.pos, 12);
    }

    #[test]
    fn a_rollback_clears_to_the_end_and_returns_the_position() {
        let mut w = Stream::writer(4);
        w.write_bits(0x7, 3);
        w.push_marker();
        w.write_bits(0xffff, 16);
        w.rollback();
        assert_eq!((w.pos, w.bytes()), (3, &[7, 0, 0, 0][..]));
        assert_eq!((w.last_rollback_bits, w.rollbacks), (16, 1));
        w.push_marker();
        w.write_bit(true);
        w.pop_marker();
        assert_eq!(w.pos, 4);
    }

    #[test]
    fn raw_runs_copy_bits() {
        let mut w = Stream::writer(16);
        w.write_bit(true);
        w.write_raw(&[0xf0, 0x0f, 0xaa], 20);
        let mut r = Stream::reader(w.bytes());
        assert!(r.read_bit());
        let mut out = [0xee; 3];
        r.read_raw(20, &mut out);
        assert_eq!(out, [0xf0, 0x0f, 0x0a]);
    }
}
