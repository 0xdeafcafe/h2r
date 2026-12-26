//! Writes a picture as a baseline JPEG, colours at full size.

/// The order a block's 64 waves are written in.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54,
    47, 55, 62, 63,
];
/// How coarse each wave is at quality 50.
const COARSE: [u32; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51,
    87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];
/// The standard codes: how many there are of each length, 1 to 16 bits, and
/// what they stand for. First those for a block's average, then for its
/// waves.
const FLAT_LENGTHS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const FLAT_MEANS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const WAVE_LENGTHS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const WAVE_MEANS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14,
    0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09,
    0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a,
    0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65,
    0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88,
    0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9,
    0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca,
    0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea,
    0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];
/// Red, green and blue to brightness and two colour differences.
const TURN: [[f64; 4]; 3] =
    [[0.299, 0.587, 0.114, -128.0], [-0.168736, -0.331264, 0.5, 0.0], [0.5, -0.418688, -0.081312, 0.0]];

/// Each meaning's code and its length.
fn codes(lengths: &[u8; 16], means: &[u8]) -> [(u32, u32); 256] {
    let mut out = [(0, 0); 256];
    let mut means = means.iter();
    let mut code = 0;
    for (n, &count) in lengths.iter().enumerate() {
        for &m in means.by_ref().take(usize::from(count)) {
            out[usize::from(m)] = (code, n as u32 + 1);
            code += 1;
        }
        code <<= 1;
    }
    out
}

/// A number's bits and how many: below 0, one less than its low bits.
fn number(v: i32) -> (u32, u32) {
    let n = 32 - v.unsigned_abs().leading_zeros();
    let low = if v < 0 { v + (1 << n) - 1 } else { v };
    (low as u32, n)
}

/// The picture's bits, and those not yet a whole byte.
struct Bits {
    out: Vec<u8>,
    hold: u32,
    held: u32,
}

impl Bits {
    fn put(&mut self, (code, n): (u32, u32)) {
        self.hold = self.hold << n | code;
        self.held += n;
        while self.held >= 8 {
            self.held -= 8;
            let byte = (self.hold >> self.held) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
        self.hold &= (1 << self.held) - 1;
    }

    /// A marked part of the file.
    fn part(&mut self, mark: u8, body: &[&[u8]]) {
        let len = (body.iter().map(|b| b.len()).sum::<usize>() + 2) as u16;
        self.out.extend([0xff, mark]);
        self.out.extend(len.to_be_bytes());
        body.iter().for_each(|b| self.out.extend(*b));
    }
}

/// `rgb` is rows of three bytes a pixel, from the top. `quality` is 1 to 100.
pub fn encode(rgb: &[u8], [w, h]: [usize; 2], quality: u32) -> Vec<u8> {
    let scale = if quality < 50 { 5_000 / quality.max(1) } else { 200 - 2 * quality.min(100) };
    let coarse = COARSE.map(|q| ((q * scale + 50) / 100).clamp(1, 255));
    let mut bits = Bits { out: vec![0xff, 0xd8], hold: 0, held: 0 };
    let ([wh, wl], [hh, hl]) = ((w as u16).to_be_bytes(), (h as u16).to_be_bytes());
    bits.part(0xe0, &[b"JFIF\0", &[1, 1, 0, 0, 1, 0, 1, 0, 0]]);
    bits.part(0xdb, &[&[0], &ZIGZAG.map(|i| coarse[i] as u8)]);
    bits.part(0xc0, &[&[8, hh, hl, wh, wl, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]]);
    bits.part(0xc4, &[&[0x00], &FLAT_LENGTHS, &FLAT_MEANS]);
    bits.part(0xc4, &[&[0x10], &WAVE_LENGTHS, &WAVE_MEANS]);
    bits.part(0xda, &[&[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]]);
    let (flat, wave) = (codes(&FLAT_LENGTHS, &FLAT_MEANS), codes(&WAVE_LENGTHS, &WAVE_MEANS));
    let mut cosine = [[0.0f64; 8]; 8];
    for (u, row) in cosine.iter_mut().enumerate() {
        let k = if u == 0 { 0.125f64.sqrt() } else { 0.5 };
        for (x, v) in row.iter_mut().enumerate() {
            *v = k * (((2 * x + 1) * u) as f64 * std::f64::consts::PI / 16.0).cos();
        }
    }
    let mut last = [0i32; 3];
    for by in (0..h).step_by(8) {
        for bx in (0..w).step_by(8) {
            for (turn, last) in TURN.iter().zip(&mut last) {
                let mut rows = [[0.0f64; 8]; 8];
                for (y, row) in rows.iter_mut().enumerate() {
                    for x in 0..8 {
                        let i = ((by + y).min(h - 1) * w + (bx + x).min(w - 1)) * 3;
                        let v = (0..3).map(|a| turn[a] * f64::from(rgb[i + a])).sum::<f64>() + turn[3];
                        for u in 0..8 {
                            row[u] += v * cosine[u][x];
                        }
                    }
                }
                let block: [i32; 64] = std::array::from_fn(|i| {
                    let (v, u) = (i / 8, i % 8);
                    let sum = (0..8).map(|y| rows[y][u] * cosine[v][y]).sum::<f64>();
                    (sum / f64::from(coarse[i])).round() as i32
                });
                let (low, n) = number(block[0] - *last);
                *last = block[0];
                bits.put(flat[n as usize]);
                bits.put((low, n));
                let mut zeros = 0;
                for &i in &ZIGZAG[1..] {
                    if block[i] == 0 {
                        zeros += 1;
                        continue;
                    }
                    while zeros > 15 {
                        bits.put(wave[0xf0]);
                        zeros -= 16;
                    }
                    let (low, n) = number(block[i]);
                    bits.put(wave[zeros << 4 | n as usize]);
                    bits.put((low, n));
                    zeros = 0;
                }
                if zeros > 0 {
                    bits.put(wave[0]);
                }
            }
        }
    }
    bits.put((0x7f, 7));
    bits.out.extend([0xff, 0xd9]);
    bits.out
}
