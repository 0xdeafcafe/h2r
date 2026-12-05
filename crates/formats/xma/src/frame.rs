//! One XMA stream's frame decoder: the WMA Pro frame layout with XMA's
//! fixed parameters (512-sample frames, 128 to 512-sample subframes, 15-bit
//! frame length, one or two channels).
//!
//! Order inside a frame: length, tiling (subframe sizes per channel), frame
//! header extras, then each subframe: channel grouping, quantiser, scale
//! factors, coefficients, inverse transform, overlap.

use std::sync::OnceLock;

use crate::bits::BitReader;
use crate::huffman::Book;
use crate::tables::*;
use crate::transform::{HalfImdct, overlap, sine_window};
use crate::{Error, Result};

pub const FRAME_SAMPLES: usize = 512;
const MIN_SUBFRAME: usize = 128;
/// Block sizes 512, 256, 128 (`size = FRAME_SAMPLES >> index`).
const BLOCK_SIZES: usize = 3;
const MAX_SUBFRAMES: usize = FRAME_SAMPLES / MIN_SUBFRAME;
const MAX_BANDS: usize = 29;
pub const FRAME_LENGTH_BITS: u32 = 15;
const MAX_CHANNELS: usize = 2;

struct Books {
    scale: Book,
    scale_rl: Book,
    coef: [Book; 2],
    vec4: Book,
    vec2: Book,
    vec1: Book,
}

fn books() -> &'static Books {
    static BOOKS: OnceLock<Books> = OnceLock::new();
    BOOKS.get_or_init(|| Books {
        scale: Book::new(&SCALE_CODES),
        scale_rl: Book::new(&SCALE_RL_CODES),
        coef: [Book::new(&COEF0_CODES), Book::new(&COEF1_CODES)],
        vec4: Book::new(&VEC4_CODES),
        vec2: Book::new(&VEC2_CODES),
        vec1: Book::new(&VEC1_CODES),
    })
}

/// Scale-factor band edges for each block size, and the map that finds a
/// band of one block size inside the bands of another.
struct Bands {
    /// `edges[size][b]..edges[size][b + 1]` is band `b`.
    edges: [Vec<usize>; BLOCK_SIZES],
    /// `map[cur][saved][b]`: the band of block size `saved` that holds the
    /// middle of band `b` of block size `cur`.
    map: [[Vec<usize>; BLOCK_SIZES]; BLOCK_SIZES],
}

impl Bands {
    fn new(sample_rate: u32) -> Self {
        // Band edges follow a nominal rate, the next of 24, 32, 44.1 or
        // 48 kHz at or above the stream's rate.
        let rate = match sample_rate {
            r if r > 44_100 => 48_000,
            r if r > 32_000 => 44_100,
            r if r > 24_000 => 32_000,
            _ => 24_000,
        };
        let edges: [Vec<usize>; BLOCK_SIZES] = std::array::from_fn(|size| {
            let len = FRAME_SAMPLES >> size;
            let mut e = vec![0usize];
            for &freq in CRITICAL_FREQ.iter().take(MAX_BANDS - 1) {
                if *e.last().unwrap() >= len {
                    break;
                }
                let edge = ((len * 2 * usize::from(freq)) / rate as usize + 2) & !3;
                if edge > *e.last().unwrap() {
                    e.push(edge);
                }
                if edge >= len {
                    break;
                }
            }
            *e.last_mut().unwrap() = len;
            e
        });
        let map = std::array::from_fn(|cur| {
            std::array::from_fn(|saved| {
                (0..edges[cur].len() - 1)
                    .map(|b| {
                        let mid = ((edges[cur][b] + edges[cur][b + 1] - 1) << cur) >> 1;
                        let mut v = 0;
                        while v + 2 < edges[saved].len() && edges[saved][v + 1] << saved < mid {
                            v += 1;
                        }
                        v
                    })
                    .collect()
            })
        });
        Self { edges, map }
    }

    fn count(&self, size: usize) -> usize {
        self.edges[size].len() - 1
    }
}

#[derive(Clone)]
struct Channel {
    /// Overlap history and this frame's output: `[0, 512)` is final after
    /// the frame, `[512, 768)` carries into the next one.
    out: [f32; FRAME_SAMPLES * 3 / 2],
    prev_block: usize,

    subframes: [usize; MAX_SUBFRAMES],
    num_subframes: usize,
    cur_subframe: usize,
    decoded: usize,

    /// Scale factors in use for this subframe.
    sf: [i32; MAX_BANDS],
    /// The last transmitted scale factors and their block size.
    saved_sf: [i32; MAX_BANDS],
    saved_size: usize,
    reuse_sf: bool,
    sf_step: i32,
    max_sf: i32,

    quant_step: i32,
    transmit: bool,
    num_vec: usize,
    grouped: bool,
    coeffs: [f32; FRAME_SAMPLES],
}

impl Channel {
    fn new() -> Self {
        Self {
            out: [0.0; FRAME_SAMPLES * 3 / 2],
            prev_block: FRAME_SAMPLES,
            subframes: [0; MAX_SUBFRAMES],
            num_subframes: 0,
            cur_subframe: 0,
            decoded: 0,
            sf: [0; MAX_BANDS],
            saved_sf: [0; MAX_BANDS],
            saved_size: 0,
            reuse_sf: false,
            sf_step: 1,
            max_sf: 0,
            quant_step: 0,
            transmit: false,
            num_vec: 0,
            grouped: false,
            coeffs: [0.0; FRAME_SAMPLES],
        }
    }
}

/// A set of channels coded together in one subframe.
struct Group {
    channels: [usize; MAX_CHANNELS],
    len: usize,
    /// Mid/side style rotation on; `bands[b]` says which bands it covers.
    transform: bool,
    bands: [bool; MAX_BANDS],
}

/// What a frame's header says about trimming the stream's ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trim {
    pub start: u16,
    pub end: u16,
}

pub(crate) struct FrameDecoder {
    channels: usize,
    bands: Bands,
    ch: Vec<Channel>,
    imdct: [HalfImdct; BLOCK_SIZES],
    windows: [Vec<f32>; BLOCK_SIZES],
    tmp: [f32; FRAME_SAMPLES],
}

impl FrameDecoder {
    pub fn new(channels: usize, sample_rate: u32) -> Result<Self> {
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(Error::Channels(channels as u16));
        }
        Ok(Self {
            channels,
            bands: Bands::new(sample_rate),
            ch: vec![Channel::new(); channels],
            // Output in [-1, 1] for 16-bit-scale coefficients. The format's
            // coefficients carry the opposite sign to `HalfImdct`'s
            // textbook transform.
            imdct: std::array::from_fn(|i| {
                let n = FRAME_SAMPLES >> i;
                HalfImdct::new(n, -2.0 / n as f32 / 32768.0)
            }),
            windows: std::array::from_fn(|i| sine_window(FRAME_SAMPLES >> i)),
            tmp: [0.0; FRAME_SAMPLES],
        })
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Decodes one frame (its bits, starting at the length field) and
    /// appends 512 samples per channel, interleaved, to `pcm`.
    pub fn decode(&mut self, frame: &[u8], bits: usize, pcm: &mut Vec<f32>) -> Result<Trim> {
        let mut r = BitReader::new(frame, bits);
        let len = r.read(FRAME_LENGTH_BITS)? as usize;
        if len != bits {
            return Err(Error::FrameLength { declared: len, available: bits });
        }
        self.read_tiling(&mut r)?;

        // Post-processing matrix (ignored), dynamic range gain (ignored).
        if self.channels > 1 && r.bit()? && r.bit()? {
            r.skip(4 * self.channels * self.channels)?;
        }
        r.skip(8)?;
        let mut trim = Trim::default();
        let trim_bits = (FRAME_SAMPLES * 2).trailing_zeros();
        if r.bit()? {
            if r.bit()? {
                trim.start = r.read(trim_bits)? as u16;
            }
            if r.bit()? {
                trim.end = r.read(trim_bits)? as u16;
            }
        }

        for c in &mut self.ch {
            c.decoded = 0;
            c.cur_subframe = 0;
            c.reuse_sf = false;
        }
        while self.ch.iter().any(|c| c.decoded < FRAME_SAMPLES) {
            self.decode_subframe(&mut r, bits)?;
        }

        for i in 0..FRAME_SAMPLES {
            for c in &self.ch {
                pcm.push(c.out[i]);
            }
        }
        for c in &mut self.ch {
            c.out.copy_within(FRAME_SAMPLES.., 0);
            c.out[FRAME_SAMPLES / 2..].fill(0.0);
        }

        // One spare bit and the "more frames" bit close the frame.
        let used = r.position();
        if used + 2 != len {
            return Err(Error::FrameLength { declared: len, available: used + 2 });
        }
        Ok(trim)
    }

    /// The subframe sizes of every channel. With a shared layout every
    /// channel takes each subframe; otherwise a flag per channel says which
    /// channels the next subframe covers.
    fn read_tiling(&mut self, r: &mut BitReader<'_>) -> Result<()> {
        let n = self.channels;
        let mut filled = [0usize; MAX_CHANNELS];
        let mut takes = [false; MAX_CHANNELS];
        let mut sharing = n;
        let mut min_len = 0usize;
        for c in &mut self.ch {
            c.num_subframes = 0;
        }
        let shared_layout = r.bit()?;
        loop {
            for c in 0..n {
                takes[c] = if filled[c] == min_len {
                    shared_layout
                        || sharing == 1
                        || min_len == FRAME_SAMPLES - MIN_SUBFRAME
                        || r.bit()?
                } else {
                    false
                };
            }
            let len = read_subframe_len(r, min_len)?;
            min_len += len;
            for c in 0..n {
                if takes[c] {
                    let ch = &mut self.ch[c];
                    if ch.num_subframes == MAX_SUBFRAMES {
                        return Err(Error::Tiling);
                    }
                    ch.subframes[ch.num_subframes] = len;
                    ch.num_subframes += 1;
                    filled[c] += len;
                    if filled[c] > FRAME_SAMPLES {
                        return Err(Error::Tiling);
                    }
                } else if filled[c] <= min_len {
                    if filled[c] < min_len {
                        sharing = 0;
                        min_len = filled[c];
                    }
                    sharing += 1;
                }
            }
            if min_len >= FRAME_SAMPLES {
                break;
            }
        }
        Ok(())
    }

    fn decode_subframe(&mut self, r: &mut BitReader<'_>, frame_bits: usize) -> Result<()> {
        // The next block: the earliest undecoded subframe of any channel,
        // and every channel whose next subframe matches it.
        let mut offset = FRAME_SAMPLES;
        let mut len = FRAME_SAMPLES;
        for c in &mut self.ch {
            c.grouped = false;
            if c.decoded < offset {
                if c.cur_subframe >= c.num_subframes {
                    return Err(Error::Tiling);
                }
                offset = c.decoded;
                len = c.subframes[c.cur_subframe];
            }
        }
        let mut members = [0usize; MAX_CHANNELS];
        let mut count = 0;
        for (i, c) in self.ch.iter_mut().enumerate() {
            if c.cur_subframe < c.num_subframes
                && c.decoded == offset
                && c.subframes[c.cur_subframe] == len
            {
                c.decoded += len;
                members[count] = i;
                count += 1;
            }
        }
        let members = &members[..count];
        let size = (FRAME_SAMPLES / len).trailing_zeros() as usize;
        let num_bands = self.bands.count(size);

        // Fill bits.
        if r.bit()? {
            let mut fill = r.read(2)? as usize;
            if fill == 0 {
                let width = r.read(4)?;
                fill = r.read(width)? as usize + 1;
            }
            r.skip(fill)?;
        }
        if r.bit()? {
            return Err(Error::Unsupported("reserved subframe bit"));
        }

        let groups = self.read_channel_groups(r, members, num_bands)?;

        let mut any_transmit = false;
        for &c in members {
            let t = r.bit()?;
            self.ch[c].transmit = t;
            any_transmit |= t;
        }

        let mut vec_counts_sent = false;
        if any_transmit {
            vec_counts_sent = r.bit()?;
            if vec_counts_sent {
                let width = ((len + 3) / 4).ilog2() + 1;
                for &c in members {
                    let v = (r.read(width)? as usize) << 2;
                    if v > len {
                        return Err(Error::Coefficients);
                    }
                    self.ch[c].num_vec = v;
                }
            } else {
                for &c in members {
                    self.ch[c].num_vec = len;
                }
            }

            // Quantiser step, then per-channel modifiers.
            let mut quant = 90i32;
            let step = r.read_signed(6)?;
            quant += step;
            if step == -32 || step == 31 {
                let mut extra = 0i32;
                let mut last;
                loop {
                    last = r.read(5)? as i32;
                    if last != 31 {
                        break;
                    }
                    extra += 31;
                }
                let mag = extra + last;
                quant += if step == 31 { mag } else { -mag };
            }
            if members.len() == 1 {
                self.ch[members[0]].quant_step = quant;
            } else {
                let width = r.read(3)?;
                for &c in members {
                    self.ch[c].quant_step = quant;
                    if r.bit()? {
                        self.ch[c].quant_step +=
                            if width > 0 { r.read(width)? as i32 + 1 } else { 1 };
                    }
                }
            }

            self.read_scale_factors(r, members, size, num_bands)?;
        }

        for &c in members {
            if self.ch[c].transmit && r.position() < frame_bits {
                self.read_coefficients(r, c, len, vec_counts_sent)?;
            } else {
                self.ch[c].coeffs[..len].fill(0.0);
            }
        }

        let base = offset + FRAME_SAMPLES / 2;
        if any_transmit {
            self.undo_channel_transform(&groups, size, len);
            let edges = &self.bands.edges[size];
            for &c in members {
                let ch = &self.ch[c];
                for b in 0..num_bands {
                    let exp = ch.quant_step - (ch.max_sf - ch.sf[b]) * ch.sf_step;
                    let gain = 10f64.powf(f64::from(exp) / 20.0) as f32;
                    let end = edges[b + 1].min(len);
                    for i in edges[b]..end {
                        self.tmp[i] = ch.coeffs[i] * gain;
                    }
                }
                let ch = &mut self.ch[c];
                self.imdct[size].run(&self.tmp[..len], &mut ch.out[base..base + len]);
            }
        } else {
            for &c in members {
                self.ch[c].out[base..base + len].fill(0.0);
            }
        }

        // Overlap with the previous block over the shorter of the two.
        for &c in members {
            let ch = &mut self.ch[c];
            let w = ch.prev_block.min(len);
            let wsize = (FRAME_SAMPLES / w).trailing_zeros() as usize;
            overlap(&mut ch.out[base - w / 2..base + w / 2], &self.windows[wsize]);
            ch.prev_block = len;
            ch.cur_subframe += 1;
        }
        Ok(())
    }

    fn read_channel_groups(
        &mut self,
        r: &mut BitReader<'_>,
        members: &[usize],
        num_bands: usize,
    ) -> Result<Vec<Group>> {
        let mut groups = Vec::new();
        if self.channels == 1 {
            return Ok(groups);
        }
        if r.bit()? {
            return Err(Error::Unsupported("channel transform bit"));
        }
        let mut left = members.len();
        while left > 0 && groups.len() < members.len() {
            let mut g = Group {
                channels: [0; MAX_CHANNELS],
                len: 0,
                transform: false,
                bands: [false; MAX_BANDS],
            };
            // With two or fewer channels left they form the group.
            for &c in members {
                if !self.ch[c].grouped {
                    g.channels[g.len] = c;
                    g.len += 1;
                }
                self.ch[c].grouped = true;
            }
            if g.len == 2 {
                if r.bit()? {
                    if r.bit()? {
                        return Err(Error::Unsupported("channel transform type"));
                    }
                } else {
                    g.transform = true;
                }
            }
            if g.transform {
                if r.bit()? {
                    g.bands[..num_bands].fill(true);
                } else {
                    for b in 0..num_bands {
                        g.bands[b] = r.bit()?;
                    }
                }
            }
            left -= g.len;
            groups.push(g);
        }
        Ok(groups)
    }

    /// Stereo groups: transformed bands are `(m - s, m + s)`; bands left
    /// alone are scaled by 181/128 to match their level.
    fn undo_channel_transform(&mut self, groups: &[Group], size: usize, len: usize) {
        let edges = &self.bands.edges[size];
        for g in groups.iter().filter(|g| g.transform && g.len == 2) {
            let (a, b) = (g.channels[0], g.channels[1]);
            for band in 0..edges.len() - 1 {
                let range = edges[band]..edges[band + 1].min(len);
                for i in range {
                    let x = self.ch[a].coeffs[i];
                    let y = self.ch[b].coeffs[i];
                    if g.bands[band] {
                        self.ch[a].coeffs[i] = x - y;
                        self.ch[b].coeffs[i] = x + y;
                    } else {
                        self.ch[a].coeffs[i] = x * (181.0 / 128.0);
                        self.ch[b].coeffs[i] = y * (181.0 / 128.0);
                    }
                }
            }
        }
    }

    fn read_scale_factors(
        &mut self,
        r: &mut BitReader<'_>,
        members: &[usize],
        size: usize,
        num_bands: usize,
    ) -> Result<()> {
        let books = books();
        for &c in members {
            let ch = &mut self.ch[c];
            if ch.reuse_sf {
                let map = &self.bands.map[size][ch.saved_size];
                for b in 0..num_bands {
                    ch.sf[b] = ch.saved_sf[map[b]];
                }
            }
            if ch.cur_subframe == 0 || r.bit()? {
                if !ch.reuse_sf {
                    // Differences from a start value.
                    ch.sf_step = r.read(2)? as i32 + 1;
                    let mut v = 45 / ch.sf_step;
                    for b in 0..num_bands {
                        v += books.scale.decode(r)? as i32 - 60;
                        ch.sf[b] = v;
                    }
                } else {
                    // Run-level corrections to the carried-over factors.
                    let mut b = 0usize;
                    while b < num_bands {
                        let sym = books.scale_rl.decode(r)? as usize;
                        let (skip, level, negative) = match sym {
                            0 => {
                                let code = r.read(14)?;
                                ((code & 0x3F) as usize >> 1, (code >> 6) as i32, code & 1 == 0)
                            }
                            1 => break,
                            _ => (
                                usize::from(SCALE_RL_RUN[sym]),
                                i32::from(SCALE_RL_LEVEL[sym]),
                                !r.bit()?,
                            ),
                        };
                        b += skip;
                        if b >= num_bands {
                            return Err(Error::ScaleFactors);
                        }
                        ch.sf[b] += if negative { -level } else { level };
                        b += 1;
                    }
                }
                ch.saved_sf[..num_bands].copy_from_slice(&ch.sf[..num_bands]);
                ch.saved_size = size;
                ch.reuse_sf = true;
            }
            ch.max_sf = ch.sf[..num_bands].iter().copied().max().unwrap_or(0);
        }
        Ok(())
    }

    /// Vector-coded magnitudes first (four, then two, then one at a time),
    /// then run-level pairs once long zero runs appear.
    fn read_coefficients(
        &mut self,
        r: &mut BitReader<'_>,
        c: usize,
        len: usize,
        vec_counts_sent: bool,
    ) -> Result<()> {
        let books = books();
        let table = usize::from(r.bit()?);
        let (book, runs, levels): (&Book, &[u16], &[u16]) = if table == 1 {
            (&books.coef[1], &COEF1_RUN, &COEF1_LEVEL)
        } else {
            (&books.coef[0], &COEF0_RUN, &COEF0_LEVEL)
        };
        let ch = &mut self.ch[c];
        let coeffs = &mut ch.coeffs[..len];
        coeffs.fill(0.0);
        let mut pos = 0usize;
        let mut zeros = 0usize;
        let mut run_level = false;
        while (vec_counts_sent || !run_level) && pos + 3 < ch.num_vec {
            let mut mags = [0u32; 4];
            let sym = books.vec4.decode(r)?;
            if sym == 0 {
                for pair in 0..2 {
                    let sym = books.vec2.decode(r)?;
                    if sym == 0 {
                        for k in 0..2 {
                            let mut v = books.vec1.decode(r)?;
                            if v == 100 {
                                v += read_large(r)?;
                            }
                            mags[pair * 2 + k] = v;
                        }
                    } else {
                        let v = sym - 1;
                        mags[pair * 2] = v >> 4;
                        mags[pair * 2 + 1] = v & 0xF;
                    }
                }
            } else {
                let v = sym - 1;
                mags = [v >> 12, (v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF];
            }
            for m in mags {
                if m != 0 {
                    let positive = r.bit()?;
                    coeffs[pos] = if positive { m as f32 } else { -(m as f32) };
                    zeros = 0;
                } else {
                    zeros += 1;
                    if zeros > len >> 8 {
                        run_level = true;
                    }
                }
                pos += 1;
            }
        }

        if pos < len {
            let esc_bits = (len - 1).ilog2() + 1;
            while pos < len {
                let sym = book.decode(r)? as usize;
                match sym {
                    1 => break,
                    0 => {
                        let level = read_large(r)?;
                        if r.bit()? {
                            if r.bit()? {
                                if r.bit()? {
                                    return Err(Error::Coefficients);
                                }
                                pos += r.read(esc_bits)? as usize + 4;
                            } else {
                                pos += r.read(2)? as usize + 1;
                            }
                        }
                        let positive = r.bit()?;
                        let v = level as f32;
                        coeffs[pos & (len - 1)] = if positive { v } else { -v };
                    }
                    _ => {
                        pos += usize::from(runs[sym]);
                        let positive = r.bit()?;
                        let v = f32::from(levels[sym]);
                        coeffs[pos & (len - 1)] = if positive { v } else { -v };
                    }
                }
                pos += 1;
            }
            if pos > len {
                return Err(Error::Coefficients);
            }
        }
        Ok(())
    }
}

/// Subframe length: 1 bit "full frame", else 1 bit picks half or quarter.
/// Only one length fits the last 128 samples, so nothing is read there.
fn read_subframe_len(r: &mut BitReader<'_>, offset: usize) -> Result<usize> {
    if offset == FRAME_SAMPLES - MIN_SUBFRAME {
        return Ok(MIN_SUBFRAME);
    }
    let shift = if r.bit()? { 1 + r.read(1)? } else { 0 };
    Ok(FRAME_SAMPLES >> shift)
}

/// 8, 16, 24 or 31-bit value, the width given by up to three leading flags.
fn read_large(r: &mut BitReader<'_>) -> Result<u32> {
    let mut width = 8;
    if r.bit()? {
        width += 8;
        if r.bit()? {
            width += 8;
            if r.bit()? {
                width += 7;
            }
        }
    }
    r.read(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_edges_cover_each_block_size() {
        for rate in [22_050, 32_000, 44_100, 48_000] {
            let bands = Bands::new(rate);
            for size in 0..BLOCK_SIZES {
                let e = &bands.edges[size];
                assert_eq!(e[0], 0);
                assert_eq!(*e.last().unwrap(), FRAME_SAMPLES >> size);
                assert!(e.windows(2).all(|w| w[0] < w[1]), "{rate} {size} {e:?}");
                assert!(e.iter().all(|&x| x % 4 == 0));
                assert!(e.len() - 1 <= MAX_BANDS);
                for saved in 0..BLOCK_SIZES {
                    assert_eq!(bands.map[size][saved].len(), e.len() - 1);
                    assert!(bands.map[size][saved].iter().all(|&v| v < bands.count(saved)));
                }
            }
            // A band maps onto itself at the same block size.
            for size in 0..BLOCK_SIZES {
                let m = &bands.map[size][size];
                assert!(m.iter().enumerate().all(|(b, &v)| b == v), "{rate} {size} {m:?}");
            }
        }
    }

    #[test]
    fn subframe_lengths() {
        // "0" -> 512, "10" -> 256, "11" -> 128; nothing read at offset 384.
        let data = [0b0101_1000];
        let mut r = BitReader::new(&data, 8);
        assert_eq!(read_subframe_len(&mut r, 0).unwrap(), 512);
        assert_eq!(read_subframe_len(&mut r, 0).unwrap(), 256);
        assert_eq!(read_subframe_len(&mut r, 256).unwrap(), 128);
        assert_eq!(read_subframe_len(&mut r, 384).unwrap(), 128);
        assert_eq!(r.position(), 5);
    }

    #[test]
    fn large_values() {
        use crate::bits::BitWriter;
        let mut w = BitWriter::default();
        w.push_value(0, 1);
        w.push_value(0xAA, 8);
        w.push_value(0b10, 2);
        w.push_value(0x0002, 16);
        w.push_value(0b110, 3);
        w.push_value(0x12_3456, 24);
        w.push_value(0b111, 3);
        w.push_value(0x7F, 7);
        w.push_value(0xFF_FFFF, 24);
        let (data, bits) = w.into_parts();
        let mut r = BitReader::new(&data, bits);
        assert_eq!(read_large(&mut r).unwrap(), 0xAA);
        assert_eq!(read_large(&mut r).unwrap(), 0x0002);
        assert_eq!(read_large(&mut r).unwrap(), 0x12_3456);
        assert_eq!(read_large(&mut r).unwrap(), 0x7FFF_FFFF);
        assert_eq!(r.remaining(), 0);
    }
}
