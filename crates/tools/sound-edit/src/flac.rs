//! FLAC streams as 16-bit PCM, for importing a file as a permutation.
//!
//! The layout is the FLAC format spec, RFC 9639: the `fLaC` marker, the
//! metadata blocks (STREAMINFO first, the rest skipped by length), then
//! frames. Each frame header is checked against its CRC-8 and each frame
//! against its CRC-16. Decoded: fixed and variable block sizes, every
//! sample-rate and sample-size code, independent and left/side, right/side
//! and mid/side channels, CONSTANT, VERBATIM, FIXED (orders 0 to 4) and LPC
//! (orders 1 to 32) subframes with wasted bits, and partitioned Rice
//! residuals with 4- or 5-bit parameters and the escape code.
//!
//! Refused by name: more than two channels, a sample rate of 0, fewer than 4
//! bits per sample, reserved codes, an LPC shift below 0, a CRC mismatch, a
//! truncated stream, a stream with no samples and one over `MAX_FRAMES`
//! samples per channel. Samples deeper than 16 bits are rounded to 16; those
//! shallower are shifted up.

use crate::Wave;

/// The most samples per channel one stream decodes to.
const MAX_FRAMES: u64 = 64 * 1024 * 1024;

const TRUNCATED: &str = "the FLAC stream is truncated";

/// Whether `bytes` start like a FLAC stream (`fLaC`).
pub fn is_flac(bytes: &[u8]) -> bool {
    bytes.starts_with(b"fLaC")
}

/// A FLAC stream of one or two channels as 16-bit PCM, or why not.
pub fn decode(bytes: &[u8]) -> Result<Wave, String> {
    if !is_flac(bytes) {
        return Err("not a FLAC stream (no fLaC marker)".into());
    }
    let mut r = Bits {
        data: bytes,
        pos: 32,
    };
    let info = metadata(&mut r)?;
    let channels = usize::from(info.channels);
    let mut pcm = Vec::with_capacity(info.total.min(1 << 20) as usize * channels);
    let (mut frames, mut n) = (0u64, 0u64);
    while r.byte_pos() < bytes.len() && (info.total == 0 || frames < info.total) {
        frames += frame(&mut r, &info, frames, &mut pcm).map_err(|e| format!("frame {n}: {e}"))?;
        n += 1;
    }
    if info.total != 0 {
        if frames < info.total {
            return Err(format!("{TRUNCATED}: {frames} of {} samples", info.total));
        }
        pcm.truncate(info.total as usize * channels);
    }
    if pcm.is_empty() {
        return Err("the FLAC stream holds no samples".into());
    }
    Ok(Wave {
        channels: info.channels,
        rate: info.rate,
        pcm,
    })
}

/// What STREAMINFO says of the whole stream.
struct Info {
    rate: u32,
    channels: u16,
    bits: u32,
    /// Samples per channel; 0 is unknown.
    total: u64,
}

fn metadata(r: &mut Bits) -> Result<Info, String> {
    let mut info = None;
    loop {
        let last = r.bits(1)? == 1;
        let kind = r.bits(7)?;
        let len = r.bits(24)? as usize;
        match (kind, info.is_some()) {
            (0, false) if len == 34 => info = Some(stream_info(r)?),
            (0, false) => return Err(format!("a STREAMINFO block of {len} bytes, not 34")),
            (_, false) => return Err("STREAMINFO is not the first metadata block".into()),
            (0, true) => return Err("a second STREAMINFO block".into()),
            (127, _) => return Err("a metadata block of the forbidden type 127".into()),
            _ => r.skip_bytes(len)?,
        }
        if last {
            return info.ok_or_else(|| "no STREAMINFO block".into());
        }
    }
}

fn stream_info(r: &mut Bits) -> Result<Info, String> {
    // Minimum and maximum block size (16 bits each), frame size (24 each).
    r.skip_bytes(10)?;
    let rate = r.bits(20)? as u32;
    let channels = r.bits(3)? as u16 + 1;
    let bits = r.bits(5)? as u32 + 1;
    let total = r.bits(36)?;
    r.skip_bytes(16)?; // MD5 of the samples
    if rate == 0 {
        return Err("a sample rate of 0".into());
    }
    if channels > 2 {
        return Err(format!("{channels} channels: a sound is mono or stereo"));
    }
    if bits < 4 {
        return Err(format!("{bits} bits per sample: 4 to 32 are read"));
    }
    Ok(Info {
        rate,
        channels,
        bits,
        total,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stereo {
    Independent,
    LeftSide,
    RightSide,
    MidSide,
}

/// One frame appended to `pcm`; its samples per channel.
fn frame(r: &mut Bits, info: &Info, done: u64, pcm: &mut Vec<i16>) -> Result<u64, String> {
    let start = r.byte_pos();
    if r.bits(14)? != 0x3FFE {
        return Err("no frame sync".into());
    }
    if r.bits(1)? != 0 {
        return Err("the reserved bit after the sync is set".into());
    }
    // Blocking strategy: it only says whether the coded number counts frames
    // or samples, and neither is needed to decode.
    r.bits(1)?;
    let block_code = r.bits(4)?;
    let rate_code = r.bits(4)?;
    let channel_code = r.bits(4)?;
    let size_code = r.bits(3)?;
    if r.bits(1)? != 0 {
        return Err("the reserved bit after the sample size is set".into());
    }
    coded_number(r)?;
    let block = match block_code {
        0 => return Err("the reserved block size code 0".into()),
        1 => 192,
        2..=5 => 576 << (block_code - 2),
        6 => r.bits(8)? + 1,
        7 => r.bits(16)? + 1,
        _ => 256 << (block_code - 8),
    };
    let rate = match rate_code {
        0 => info.rate,
        1 => 88_200,
        2 => 176_400,
        3 => 192_000,
        4 => 8_000,
        5 => 16_000,
        6 => 22_050,
        7 => 24_000,
        8 => 32_000,
        9 => 44_100,
        10 => 48_000,
        11 => 96_000,
        12 => r.bits(8)? as u32 * 1000,
        13 => r.bits(16)? as u32,
        14 => r.bits(16)? as u32 * 10,
        _ => return Err("the forbidden sample rate code 15".into()),
    };
    let header = r.since(start)?;
    if r.bits(8)? != u64::from(crc8(header)) {
        return Err("header CRC-8 mismatch".into());
    }
    if rate != info.rate {
        return Err(format!("{rate} Hz in a {} Hz stream", info.rate));
    }
    let (count, stereo) = match channel_code {
        0..=7 => (channel_code as u16 + 1, Stereo::Independent),
        8 => (2, Stereo::LeftSide),
        9 => (2, Stereo::RightSide),
        10 => (2, Stereo::MidSide),
        _ => return Err(format!("the reserved channel assignment {channel_code}")),
    };
    if count != info.channels {
        return Err(format!(
            "{count} channels in a {}-channel stream",
            info.channels
        ));
    }
    let bits = match size_code {
        0 => info.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        7 => 32,
        _ => return Err("the reserved sample size code 3".into()),
    };
    if done + block > MAX_FRAMES {
        return Err(format!("over {MAX_FRAMES} samples per channel"));
    }
    let side = match stereo {
        Stereo::Independent => None,
        Stereo::RightSide => Some(0),
        Stereo::LeftSide | Stereo::MidSide => Some(1),
    };
    let block = block as usize;
    let mut chans = Vec::with_capacity(usize::from(count));
    for ch in 0..usize::from(count) {
        let extra = u32::from(side == Some(ch));
        chans.push(subframe(r, block, bits + extra).map_err(|e| format!("channel {ch}: {e}"))?);
    }
    r.align();
    let body = r.since(start)?;
    if r.bits(16)? != u64::from(crc16(body)) {
        return Err("frame CRC-16 mismatch".into());
    }
    if let [a, b] = chans.as_mut_slice() {
        let pairs = a.iter_mut().zip(b.iter_mut());
        match stereo {
            Stereo::Independent => {}
            Stereo::LeftSide => pairs.for_each(|(l, s)| *s = *l - *s),
            Stereo::RightSide => pairs.for_each(|(s, rr)| *s += *rr),
            Stereo::MidSide => pairs.for_each(|(m, s)| {
                let mid = (*m << 1) | (*s & 1);
                (*m, *s) = ((mid + *s) >> 1, (mid - *s) >> 1);
            }),
        }
    }
    for i in 0..block {
        for ch in &chans {
            let v = ch.get(i).ok_or("a subframe short of its block")?;
            pcm.push(to_i16(*v, bits));
        }
    }
    Ok(block as u64)
}

/// The UTF-8-style frame or sample number, up to 7 bytes (36 bits).
fn coded_number(r: &mut Bits) -> Result<u64, String> {
    let first = r.bits(8)? as u8;
    let ones = first.leading_ones();
    let (more, mut v) = match ones {
        0 => (0, u64::from(first)),
        2..=7 => (ones - 1, u64::from(first & (0x7F >> ones))),
        _ => return Err(format!("a bad coded frame number byte {first:#04x}")),
    };
    for _ in 0..more {
        let b = r.bits(8)?;
        if b & 0xC0 != 0x80 {
            return Err(format!("a bad coded frame number byte {b:#04x}"));
        }
        v = (v << 6) | (b & 0x3F);
    }
    Ok(v)
}

/// One channel's `block` samples of `bits` bits (one more for a side channel).
fn subframe(r: &mut Bits, block: usize, bits: u32) -> Result<Vec<i64>, String> {
    if r.bits(1)? != 0 {
        return Err("the subframe's zero bit is set".into());
    }
    let kind = r.bits(6)?;
    let wasted = if r.bits(1)? == 1 { r.unary()? + 1 } else { 0 };
    if wasted >= u64::from(bits) {
        return Err(format!("{wasted} wasted bits of {bits}"));
    }
    let wasted = wasted as u32;
    let bits = bits - wasted;
    let mut s = Vec::with_capacity(block);
    match kind {
        0 => s.resize(block, r.signed(bits)?),
        1 => {
            for _ in 0..block {
                s.push(r.signed(bits)?);
            }
        }
        8..=12 => {
            let order = kind as usize - 8;
            warm_up(r, &mut s, order, block, bits)?;
            residual(r, &mut s, order, block)?;
            restore(&mut s, order, bits, |past| match *past {
                [a] => a,
                [a, b] => 2 * b - a,
                [a, b, c] => 3 * c - 3 * b + a,
                [a, b, c, d] => 4 * d - 6 * c + 4 * b - a,
                _ => 0,
            })?;
        }
        32..=63 => {
            let order = kind as usize - 31;
            warm_up(r, &mut s, order, block, bits)?;
            let precision = r.bits(4)? as u32;
            if precision == 15 {
                return Err("the forbidden LPC precision code 15".into());
            }
            let shift = r.signed(5)?;
            if shift < 0 {
                return Err(format!("an LPC shift of {shift}"));
            }
            let coefs = (0..order)
                .map(|_| r.signed(precision + 1))
                .collect::<Result<Vec<_>, _>>()?;
            residual(r, &mut s, order, block)?;
            restore(&mut s, order, bits, |past| {
                let sum = coefs
                    .iter()
                    .zip(past.iter().rev())
                    .fold(0i64, |acc, (c, v)| acc.wrapping_add(c.wrapping_mul(*v)));
                sum >> shift
            })?;
        }
        _ => return Err(format!("the reserved subframe type {kind:#04x}")),
    }
    if wasted > 0 {
        s.iter_mut().for_each(|v| *v <<= wasted);
    }
    Ok(s)
}

fn warm_up(
    r: &mut Bits,
    s: &mut Vec<i64>,
    order: usize,
    block: usize,
    bits: u32,
) -> Result<(), String> {
    if order > block {
        return Err(format!(
            "a predictor of order {order} over a block of {block}"
        ));
    }
    for _ in 0..order {
        s.push(r.signed(bits)?);
    }
    Ok(())
}

/// The partitioned Rice residual after `order` warm-up samples.
fn residual(r: &mut Bits, s: &mut Vec<i64>, order: usize, block: usize) -> Result<(), String> {
    let (param_bits, escape) = match r.bits(2)? {
        0 => (4, 15),
        1 => (5, 31),
        m => return Err(format!("the reserved residual coding method {m}")),
    };
    let partition_order = r.bits(4)? as u32;
    let size = block >> partition_order;
    if size << partition_order != block || size < order {
        return Err(format!(
            "partition order {partition_order} over a block of {block}"
        ));
    }
    for p in 0..1usize << partition_order {
        let count = if p == 0 { size - order } else { size };
        let k = r.bits(param_bits)? as u32;
        if k == escape {
            let raw = r.bits(5)? as u32;
            for _ in 0..count {
                s.push(r.signed(raw)?);
            }
        } else {
            for _ in 0..count {
                s.push(r.rice(k)?);
            }
        }
    }
    Ok(())
}

/// Adds each prediction from the `order` samples before it to the residual
/// in `s`, refusing a sample that does not fit `bits`.
fn restore(
    s: &mut [i64],
    order: usize,
    bits: u32,
    predict: impl Fn(&[i64]) -> i64,
) -> Result<(), String> {
    let (lo, hi) = (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1);
    for i in order..s.len() {
        let p = predict(&s[i - order..i]);
        let v = s[i]
            .checked_add(p)
            .filter(|v| (lo..=hi).contains(v))
            .ok_or_else(|| format!("a predicted sample outside {bits} bits"))?;
        s[i] = v;
    }
    Ok(())
}

/// A sample of `bits` bits as 16: deeper ones rounded to nearest (halves up)
/// and clamped, shallower ones shifted up.
fn to_i16(v: i64, bits: u32) -> i16 {
    let v = if bits > 16 {
        let shift = bits - 16;
        (v + (1 << (shift - 1))) >> shift
    } else {
        v << (16 - bits)
    };
    v.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

const fn crc8_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u8;
        let mut b = 0;
        while b < 8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
            b += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

const fn crc16_table() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut b = 0;
        while b < 8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
            b += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static CRC8: [u8; 256] = crc8_table();
static CRC16: [u16; 256] = crc16_table();

/// CRC-8, polynomial 0x07, initial 0, of a frame header.
fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |c, &b| CRC8[usize::from(c ^ b)])
}

/// CRC-16, polynomial 0x8005, initial 0, of a frame before its footer.
fn crc16(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .fold(0, |c, &b| (c << 8) ^ CRC16[usize::from((c >> 8) as u8 ^ b)])
}

/// An MSB-first bit reader over the whole stream; every read is checked.
struct Bits<'a> {
    data: &'a [u8],
    /// In bits from the start of `data`.
    pos: usize,
}

impl<'a> Bits<'a> {
    /// The next `n` (at most 64) bits as an unsigned number.
    fn bits(&mut self, n: u32) -> Result<u64, String> {
        if n > 64 {
            return Err(format!("a {n}-bit field"));
        }
        let end = self.pos.checked_add(n as usize).ok_or(TRUNCATED)?;
        if end > self.data.len().saturating_mul(8) {
            return Err(TRUNCATED.into());
        }
        let (mut out, mut left) = (0u64, n);
        while left > 0 {
            let byte = u32::from(*self.data.get(self.pos / 8).ok_or(TRUNCATED)?);
            let avail = 8 - (self.pos % 8) as u32;
            let take = avail.min(left);
            let chunk = (byte >> (avail - take)) & ((1 << take) - 1);
            out = (out << take) | u64::from(chunk);
            left -= take;
            self.pos += take as usize;
        }
        Ok(out)
    }

    /// The next `n` bits as a two's-complement number; 0 bits read as 0.
    fn signed(&mut self, n: u32) -> Result<i64, String> {
        if n == 0 {
            return Ok(0);
        }
        let v = self.bits(n)?;
        let pad = 64 - n;
        Ok(((v << pad) as i64) >> pad)
    }

    /// The count of 0 bits before the next 1 bit, which is consumed.
    fn unary(&mut self) -> Result<u64, String> {
        let mut count = 0u64;
        loop {
            let byte = *self.data.get(self.pos / 8).ok_or(TRUNCATED)?;
            let used = self.pos % 8;
            let rest = byte << used;
            if rest == 0 {
                count += (8 - used) as u64;
                self.pos += 8 - used;
                continue;
            }
            let zeros = rest.leading_zeros() as usize;
            self.pos += zeros + 1;
            return Ok(count + zeros as u64);
        }
    }

    /// A Rice-coded signed number with parameter `k` (at most 31).
    fn rice(&mut self, k: u32) -> Result<i64, String> {
        let high = self.unary()?;
        let low = self.bits(k)?;
        let folded = high
            .checked_mul(1u64 << k)
            .ok_or("a Rice-coded residual over 64 bits")?
            | low;
        Ok(((folded >> 1) as i64) ^ -((folded & 1) as i64))
    }

    /// Skips to the next byte boundary.
    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }

    fn byte_pos(&self) -> usize {
        self.pos / 8
    }

    fn skip_bytes(&mut self, n: usize) -> Result<(), String> {
        let end = n
            .checked_mul(8)
            .and_then(|b| self.pos.checked_add(b))
            .ok_or(TRUNCATED)?;
        if end > self.data.len().saturating_mul(8) {
            return Err(TRUNCATED.into());
        }
        self.pos = end;
        Ok(())
    }

    /// The whole bytes from `start` to here, for a CRC.
    fn since(&self, start: usize) -> Result<&'a [u8], String> {
        self.data
            .get(start..self.byte_pos())
            .ok_or_else(|| TRUNCATED.into())
    }
}

#[cfg(test)]
#[path = "flac_tests.rs"]
mod tests;
