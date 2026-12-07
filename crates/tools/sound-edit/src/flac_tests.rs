//! Streams from a small test-only FLAC encoder (its own bit writer and
//! bitwise CRCs, not the decoder's tables), decoded back exactly.
use super::*;

/// An MSB-first bit writer.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    /// Bits used in the last byte; 0 when aligned.
    used: u32,
}

fn mask(n: u32) -> u64 {
    if n >= 64 { u64::MAX } else { (1 << n) - 1 }
}

impl Writer {
    fn put(&mut self, n: u32, v: u64) {
        for i in (0..n).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            let bit = ((v >> i) & 1) as u8;
            *self.bytes.last_mut().expect("a byte was pushed") |= bit << (7 - self.used);
            self.used = (self.used + 1) % 8;
        }
    }

    fn signed(&mut self, n: u32, v: i64) {
        assert!(
            n == 64 || (-(1i64 << (n - 1))..1i64 << (n - 1)).contains(&v),
            "{v} in {n} bits"
        );
        self.put(n, v as u64 & mask(n));
    }

    fn unary(&mut self, zeros: u64) {
        for _ in 0..zeros {
            self.put(1, 0);
        }
        self.put(1, 1);
    }

    fn rice(&mut self, k: u32, v: i64) {
        let folded = if v >= 0 {
            (v as u64) << 1
        } else {
            ((-v as u64) << 1) - 1
        };
        self.unary(folded >> k);
        self.put(k, folded & mask(k));
    }

    fn align(&mut self) {
        self.used = 0;
    }
}

fn crc8_bitwise(bytes: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
        }
    }
    c
}

fn crc16_bitwise(bytes: &[u8]) -> u16 {
    let mut c = 0u16;
    for &b in bytes {
        c ^= u16::from(b) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
        }
    }
    c
}

/// `fLaC`, STREAMINFO (48 kHz) and a padding block, then the frames.
fn stream(channels: u64, bits: u64, total: u64, frames: &[Vec<u8>]) -> Vec<u8> {
    stream_at(48_000, channels, bits, total, frames)
}

fn stream_at(rate: u64, channels: u64, bits: u64, total: u64, frames: &[Vec<u8>]) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes.extend_from_slice(b"fLaC");
    w.put(1, 0);
    w.put(7, 0);
    w.put(24, 34);
    w.put(16, 16);
    w.put(16, 4096);
    w.put(24, 0);
    w.put(24, 0);
    w.put(20, rate);
    w.put(3, channels - 1);
    w.put(5, bits - 1);
    w.put(36, total);
    w.put(64, 0);
    w.put(64, 0);
    // A padding block the decoder skips by length.
    w.put(1, 1);
    w.put(7, 1);
    w.put(24, 4);
    w.put(32, 0);
    for f in frames {
        w.bytes.extend_from_slice(f);
    }
    w.bytes
}

enum Kind {
    Constant,
    Verbatim,
    Fixed {
        order: usize,
        partition_order: u32,
        method: u64,
        escape: bool,
    },
    Lpc {
        coefs: Vec<i64>,
        precision: u32,
        shift: u32,
    },
}

struct Sub {
    samples: Vec<i64>,
    kind: Kind,
    wasted: u32,
}

fn sub(kind: Kind, samples: &[i64]) -> Sub {
    Sub {
        samples: samples.to_vec(),
        kind,
        wasted: 0,
    }
}

fn fixed_prediction(order: usize, past: &[i64]) -> i64 {
    let n = past.len();
    let s = |back: usize| past[n - back];
    match order {
        0 => 0,
        1 => s(1),
        2 => 2 * s(1) - s(2),
        3 => 3 * s(1) - 3 * s(2) + s(3),
        _ => 4 * s(1) - 6 * s(2) + 4 * s(3) - s(4),
    }
}

fn lpc_prediction(coefs: &[i64], shift: u32, past: &[i64]) -> i64 {
    let n = past.len();
    let sum: i64 = coefs
        .iter()
        .enumerate()
        .map(|(j, c)| c * past[n - 1 - j])
        .sum();
    sum >> shift
}

/// The residual after `order` warm-up samples, split into partitions.
fn write_residual(
    w: &mut Writer,
    res: &[i64],
    block: usize,
    order: usize,
    partition_order: u32,
    method: u64,
    escape: bool,
) {
    w.put(2, method);
    w.put(4, u64::from(partition_order));
    let (param_bits, escape_code) = if method == 0 { (4, 15) } else { (5, 31) };
    let size = block >> partition_order;
    let mut at = 0;
    for p in 0..1usize << partition_order {
        let count = if p == 0 { size - order } else { size };
        let part = &res[at..at + count];
        at += count;
        if escape {
            let raw = 1 + part
                .iter()
                .map(|v| 64 - (v ^ (v >> 63)).leading_zeros())
                .max()
                .unwrap_or(0);
            w.put(param_bits, escape_code);
            w.put(5, u64::from(raw));
            for &v in part {
                w.signed(raw, v);
            }
        } else {
            let mean = part.iter().map(|v| v.unsigned_abs()).sum::<u64>() / count.max(1) as u64;
            let k = mean.max(1).ilog2().min(escape_code as u32 - 1);
            w.put(param_bits, u64::from(k));
            for &v in part {
                w.rice(k, v);
            }
        }
    }
    assert_eq!(at, res.len());
}

fn write_subframe(w: &mut Writer, bits: u32, s: &Sub) {
    w.put(1, 0);
    let code = match &s.kind {
        Kind::Constant => 0,
        Kind::Verbatim => 1,
        Kind::Fixed { order, .. } => 8 + *order as u64,
        Kind::Lpc { coefs, .. } => 31 + coefs.len() as u64,
    };
    w.put(6, code);
    if s.wasted > 0 {
        w.put(1, 1);
        w.unary(u64::from(s.wasted - 1));
    } else {
        w.put(1, 0);
    }
    let bits = bits - s.wasted;
    let v: Vec<i64> = s.samples.iter().map(|x| x >> s.wasted).collect();
    let block = v.len();
    match &s.kind {
        Kind::Constant => w.signed(bits, v[0]),
        Kind::Verbatim => v.iter().for_each(|&x| w.signed(bits, x)),
        Kind::Fixed {
            order,
            partition_order,
            method,
            escape,
        } => {
            v[..*order].iter().for_each(|&x| w.signed(bits, x));
            let res: Vec<i64> = (*order..block)
                .map(|i| v[i] - fixed_prediction(*order, &v[..i]))
                .collect();
            write_residual(w, &res, block, *order, *partition_order, *method, *escape);
        }
        Kind::Lpc {
            coefs,
            precision,
            shift,
        } => {
            let order = coefs.len();
            v[..order].iter().for_each(|&x| w.signed(bits, x));
            w.put(4, u64::from(precision - 1));
            w.signed(5, i64::from(*shift));
            coefs.iter().for_each(|&c| w.signed(*precision, c));
            let res: Vec<i64> = (order..block)
                .map(|i| v[i] - lpc_prediction(coefs, *shift, &v[..i]))
                .collect();
            write_residual(w, &res, block, order, 0, 0, false);
        }
    }
}

struct Frame {
    number: u64,
    /// 0..=7 independent, 8 left/side, 9 right/side, 10 mid/side.
    assignment: u64,
    /// 0 from STREAMINFO, 10 for 48 kHz, 12..=14 with a tail.
    rate_code: u64,
    /// 0 from STREAMINFO, else the code for `bits`.
    size_code: u64,
    bits: u32,
    subs: Vec<Sub>,
}

fn frame(f: &Frame) -> Vec<u8> {
    let block = f.subs[0].samples.len();
    let mut w = Writer::default();
    w.put(14, 0x3FFE);
    w.put(1, 0);
    w.put(1, 0);
    let block_code = match block {
        192 => 1,
        4096 => 12,
        b if b <= 256 => 6,
        _ => 7,
    };
    w.put(4, block_code);
    w.put(4, f.rate_code);
    w.put(4, f.assignment);
    w.put(3, f.size_code);
    w.put(1, 0);
    assert!(f.number < 0x800);
    if f.number < 0x80 {
        w.put(8, f.number);
    } else {
        w.put(8, 0xC0 | f.number >> 6);
        w.put(8, 0x80 | (f.number & 0x3F));
    }
    match block_code {
        6 => w.put(8, block as u64 - 1),
        7 => w.put(16, block as u64 - 1),
        _ => {}
    }
    match f.rate_code {
        12 => w.put(8, 48),
        13 => w.put(16, 48_000),
        14 => w.put(16, 4_800),
        _ => {}
    }
    let crc = crc8_bitwise(&w.bytes);
    w.put(8, u64::from(crc));
    let side = match f.assignment {
        9 => Some(0),
        8 | 10 => Some(1),
        _ => None,
    };
    for (ch, s) in f.subs.iter().enumerate() {
        write_subframe(&mut w, f.bits + u32::from(side == Some(ch)), s);
    }
    w.align();
    let crc = crc16_bitwise(&w.bytes);
    w.put(16, u64::from(crc));
    w.bytes
}

fn mono(number: u64, bits: u32, sub: Sub) -> Vec<u8> {
    frame(&Frame {
        number,
        assignment: 0,
        rate_code: 0,
        size_code: 0,
        bits,
        subs: vec![sub],
    })
}

fn as_i16(v: &[i64]) -> Vec<i16> {
    v.iter()
        .map(|&x| i16::try_from(x).expect("a 16-bit sample"))
        .collect()
}

fn interleave(l: &[i64], r: &[i64]) -> Vec<i16> {
    l.iter()
        .zip(r)
        .flat_map(|(&a, &b)| [a, b])
        .map(|x| i16::try_from(x).expect("a 16-bit sample"))
        .collect()
}

/// A deterministic tone with a little wobble, in 16 bits.
fn tone(n: usize, phase: f64) -> Vec<i64> {
    (0..n)
        .map(|i| {
            let t = i as f64;
            ((t * 0.3 + phase).sin() * 9000.0 + (t * 1.7).cos() * 300.0).round() as i64
        })
        .collect()
}

fn decoded(bytes: &[u8]) -> Wave {
    match decode(bytes) {
        Ok(w) => w,
        Err(e) => panic!("decode failed: {e}"),
    }
}

fn refusal(bytes: &[u8]) -> String {
    match decode(bytes) {
        Ok(_) => panic!("decoded what should be refused"),
        Err(e) => e,
    }
}

#[test]
fn is_flac_reads_the_marker() {
    assert!(is_flac(b"fLaC\0\0\0\x22"));
    assert!(!is_flac(b"RIFF....WAVE"));
    assert!(!is_flac(b"fLa"));
}

#[test]
fn a_riff_file_is_not_flac() {
    assert!(refusal(b"RIFF....").contains("not a FLAC"));
}

#[test]
fn constant_and_verbatim_subframes() {
    let samples: [i64; 8] = [5, -7, 32767, -32768, 0, 12, 13, 14];
    let bytes = stream(
        1,
        16,
        16,
        &[
            mono(0, 16, sub(Kind::Constant, &[-1234i64; 8])),
            mono(1, 16, sub(Kind::Verbatim, &samples)),
        ],
    );
    let w = decoded(&bytes);
    assert_eq!((w.channels, w.rate), (1, 48_000));
    let mut want = vec![-1234; 8];
    want.extend(as_i16(&samples));
    assert_eq!(w.pcm, want);
}

#[test]
fn fixed_order_2_with_rice_partitions_of_order_0_and_1() {
    let a = tone(64, 0.0);
    let b = tone(64, 1.0);
    let fixed = |partition_order| Kind::Fixed {
        order: 2,
        partition_order,
        method: 0,
        escape: false,
    };
    let bytes = stream(
        1,
        16,
        128,
        &[
            mono(0, 16, sub(fixed(0), &a)),
            mono(1, 16, sub(fixed(1), &b)),
        ],
    );
    let mut want = as_i16(&a);
    want.extend(as_i16(&b));
    assert_eq!(decoded(&bytes).pcm, want);
}

#[test]
fn every_fixed_order_with_5_bit_parameters_and_escapes() {
    let mut frames = Vec::new();
    let mut want = Vec::new();
    for order in 0..=4 {
        let s = tone(32, order as f64);
        frames.push(mono(
            order as u64,
            16,
            sub(
                Kind::Fixed {
                    order,
                    partition_order: 2,
                    method: 1,
                    escape: order % 2 == 1,
                },
                &s,
            ),
        ));
        want.extend(as_i16(&s));
    }
    assert_eq!(decoded(&stream(1, 16, 160, &frames)).pcm, want);
}

#[test]
fn lpc_order_2() {
    // 2 cos(0.3) and -1 at a shift of 12.
    let s = tone(100, 0.5);
    let lpc = Kind::Lpc {
        coefs: vec![7826, -4096],
        precision: 15,
        shift: 12,
    };
    let bytes = stream(1, 16, 100, &[mono(0, 16, sub(lpc, &s))]);
    assert_eq!(decoded(&bytes).pcm, as_i16(&s));
}

fn stereo_frame(assignment: u64, l: &[i64], r: &[i64]) -> Vec<u8> {
    let (c0, c1): (Vec<i64>, Vec<i64>) = match assignment {
        8 => (l.to_vec(), l.iter().zip(r).map(|(a, b)| a - b).collect()),
        9 => (l.iter().zip(r).map(|(a, b)| a - b).collect(), r.to_vec()),
        10 => (
            l.iter().zip(r).map(|(a, b)| (a + b) >> 1).collect(),
            l.iter().zip(r).map(|(a, b)| a - b).collect(),
        ),
        _ => (l.to_vec(), r.to_vec()),
    };
    let fixed = || Kind::Fixed {
        order: 1,
        partition_order: 0,
        method: 0,
        escape: false,
    };
    frame(&Frame {
        number: assignment,
        assignment,
        rate_code: 10,
        size_code: 4,
        bits: 16,
        subs: vec![
            sub(fixed(), &c0),
            Sub {
                samples: c1,
                kind: Kind::Verbatim,
                wasted: 0,
            },
        ],
    })
}

#[test]
fn stereo_left_side_right_side_and_mid_side() {
    // Loud, opposite channels so the side channel needs its 17th bit.
    let l: Vec<i64> = tone(48, 0.0).iter().map(|v| v * 3).collect();
    let r: Vec<i64> = l.iter().map(|v| -v - 1).collect();
    for assignment in [1, 8, 9, 10] {
        let bytes = stream(2, 16, 48, &[stereo_frame(assignment, &l, &r)]);
        let w = decoded(&bytes);
        assert_eq!(w.channels, 2);
        assert_eq!(w.pcm, interleave(&l, &r), "assignment {assignment}");
    }
}

#[test]
fn a_24_bit_stream_rounds_to_16() {
    let s: [i64; 8] = [
        0x12_3456, 0x12_3480, -1, -129, -128, 0x7F_FFFF, -0x80_0000, 0x7F,
    ];
    let want: [i16; 8] = [0x1234, 0x1235, 0, -1, 0, i16::MAX, i16::MIN, 0];
    let f = frame(&Frame {
        number: 0,
        assignment: 0,
        rate_code: 12,
        size_code: 6,
        bits: 24,
        subs: vec![sub(Kind::Verbatim, &s)],
    });
    assert_eq!(decoded(&stream(1, 24, 8, &[f])).pcm, want);
}

#[test]
fn an_8_bit_stream_shifts_up() {
    let s: [i64; 4] = [1, -1, 127, -128];
    let f = frame(&Frame {
        number: 0,
        assignment: 0,
        rate_code: 13,
        size_code: 1,
        bits: 8,
        subs: vec![sub(Kind::Verbatim, &s)],
    });
    assert_eq!(
        decoded(&stream(1, 8, 4, &[f])).pcm,
        [256i16, -256, 32512, i16::MIN]
    );
}

#[test]
fn wasted_bits_shift_back_up() {
    let s: Vec<i64> = tone(40, 2.0).iter().map(|v| v & !7).collect();
    let fixed = Sub {
        samples: s.clone(),
        kind: Kind::Fixed {
            order: 1,
            partition_order: 0,
            method: 0,
            escape: false,
        },
        wasted: 3,
    };
    let verbatim = Sub {
        samples: s.clone(),
        kind: Kind::Verbatim,
        wasted: 3,
    };
    let rate14 = frame(&Frame {
        number: 1,
        assignment: 0,
        rate_code: 14,
        size_code: 4,
        bits: 16,
        subs: vec![verbatim],
    });
    let bytes = stream(1, 16, 80, &[mono(0, 16, fixed), rate14]);
    let mut want = as_i16(&s);
    want.extend(as_i16(&s));
    assert_eq!(decoded(&bytes).pcm, want);
}

#[test]
fn a_192_sample_block_uses_its_own_code() {
    let s = tone(192, 0.2);
    let bytes = stream(1, 16, 0, &[mono(0, 16, sub(Kind::Verbatim, &s))]);
    assert_eq!(decoded(&bytes).pcm, as_i16(&s));
}

#[test]
fn three_channels_are_refused() {
    assert!(refusal(&stream(3, 16, 0, &[])).contains("3 channels: a sound is mono or stereo"));
}

#[test]
fn a_rate_of_0_is_refused() {
    assert!(refusal(&stream_at(0, 1, 16, 0, &[])).contains("a sample rate of 0"));
}

#[test]
fn no_frames_is_refused() {
    assert_eq!(
        refusal(&stream(1, 16, 0, &[])),
        "the FLAC stream holds no samples"
    );
}

fn verbatim_stream() -> (Vec<u8>, usize) {
    let s = tone(32, 0.7);
    let head = stream(1, 16, 32, &[]).len();
    (
        stream(1, 16, 32, &[mono(0, 16, sub(Kind::Verbatim, &s))]),
        head,
    )
}

#[test]
fn a_flipped_sample_byte_fails_the_frame_crc() {
    let (mut bytes, _) = verbatim_stream();
    let at = bytes.len() - 4;
    bytes[at] ^= 1;
    assert_eq!(refusal(&bytes), "frame 0: frame CRC-16 mismatch");
}

#[test]
fn a_flipped_header_byte_fails_the_header_crc() {
    let (mut bytes, head) = verbatim_stream();
    // The coded frame number: 0 becomes 1, still well formed.
    bytes[head + 4] ^= 1;
    assert_eq!(refusal(&bytes), "frame 0: header CRC-8 mismatch");
}

#[test]
fn a_truncated_stream_is_refused() {
    let (bytes, head) = verbatim_stream();
    assert!(refusal(&bytes[..bytes.len() - 5]).contains("truncated"));
    // Cut on the frame boundary: STREAMINFO's total says what is missing.
    assert!(refusal(&bytes[..head]).contains("truncated: 0 of 32 samples"));
    assert!(refusal(&bytes[..20]).contains("truncated"));
}

#[test]
fn garbage_never_panics() {
    let (bytes, _) = verbatim_stream();
    for at in 0..bytes.len() {
        for flip in [0x01, 0x80, 0xFF] {
            let mut b = bytes.clone();
            b[at] ^= flip;
            let _ = decode(&b);
            let _ = decode(&b[..at]);
        }
    }
}

#[test]
fn the_encoder_crcs_match_the_decoder_tables() {
    let data = b"123456789";
    assert_eq!(crc8_bitwise(data), crc8(data));
    assert_eq!(crc16_bitwise(data), crc16(data));
    // The published check values of CRC-8/SMBUS and CRC-16/UMTS.
    assert_eq!(crc8(data), 0xF4);
    assert_eq!(crc16(data), 0xFEE8);
}
