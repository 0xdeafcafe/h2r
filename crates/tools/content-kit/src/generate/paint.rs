//! What the atlas painters share: the hash noise, the colour helpers, the
//! xorshift generator and a canvas of float RGB pixels over a region table.
//! The arithmetic follows the Python these were ported from, operation for
//! operation, so the pixels are the same.

pub type Rgb = [f64; 3];

/// A hash of two integers and a seed, 0..1.
pub fn h32(x: i64, y: i64, seed: i64) -> f64 {
    let n = x
        .wrapping_mul(374_761_393)
        .wrapping_add(y.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(2_246_822_519)) as u32;
    let mut n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    f64::from(n) / 4_294_967_295.0
}

/// Value noise, smooth over `scale` pixels.
pub fn vnoise(x: f64, y: f64, scale: f64, seed: i64) -> f64 {
    let (fx, fy) = (x / scale, y / scale);
    let (ix, iy) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - ix, fy - iy);
    let (tx, ty) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let (ix, iy) = (ix as i64, iy as i64);
    let (a, b) = (h32(ix, iy, seed), h32(ix + 1, iy, seed));
    let (c, d) = (h32(ix, iy + 1, seed), h32(ix + 1, iy + 1, seed));
    (a + (b - a) * tx) * (1.0 - ty) + (c + (d - c) * tx) * ty
}

pub fn fbm(x: f64, y: f64, scale: f64, seed: i64) -> f64 {
    vnoise(x, y, scale, seed) * 0.55
        + vnoise(x, y, scale / 2.0, seed + 1) * 0.3
        + vnoise(x, y, scale / 4.0, seed + 2) * 0.15
}

pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.max(0.0).min(1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn scale(c: Rgb, k: f64) -> Rgb {
    c.map(|v| v * k)
}

/// `x ** 2`.
pub fn sq(x: f64) -> f64 {
    x * x
}

/// A small fixed generator (xorshift32), so the walks do not depend on a
/// library.
pub struct Rng {
    s: u32,
}

impl Rng {
    pub fn new(seed: i64) -> Self {
        let s = seed as u32;
        Self {
            s: if s == 0 { 1 } else { s },
        }
    }

    pub fn next(&mut self) -> f64 {
        self.s ^= self.s << 13;
        self.s ^= self.s >> 17;
        self.s ^= self.s << 5;
        f64::from(self.s) / 4_294_967_295.0
    }

    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }

    pub fn pick(&mut self, n: i64) -> i64 {
        (n - 1).min((self.next() * n as f64) as i64)
    }
}

/// A region's pixel box (x0, y0, x1, y1).
pub type Region = (&'static str, [i64; 4]);

pub struct Canvas {
    pub w: i64,
    pub h: i64,
    regions: &'static [Region],
    px: Vec<Rgb>,
}

impl Canvas {
    pub fn new(w: i64, h: i64, regions: &'static [Region]) -> Self {
        Self {
            w,
            h,
            regions,
            px: vec![[0.0; 3]; (w * h) as usize],
        }
    }

    pub fn region(&self, name: &str) -> [i64; 4] {
        self.regions
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no region {name}"))
            .1
    }

    /// `f(x, y, w, h)` (region-local pixels) gives each pixel's colour.
    pub fn paint(&mut self, region: &str, f: impl Fn(i64, i64, i64, i64) -> Rgb) {
        let [x0, y0, x1, y1] = self.region(region);
        let (w, h) = (x1 - x0, y1 - y0);
        for y in 0..h {
            let row = (y0 + y) * self.w + x0;
            for x in 0..w {
                self.px[(row + x) as usize] = f(x, y, w, h);
            }
        }
    }

    pub fn blend(&mut self, region: &str, x: i64, y: i64, colour: Rgb, alpha: f64) {
        let [x0, y0, x1, y1] = self.region(region);
        if 0 <= x && x < x1 - x0 && 0 <= y && y < y1 - y0 && alpha > 0.0 {
            let i = ((y0 + y) * self.w + x0 + x) as usize;
            self.px[i] = mix(self.px[i], colour, alpha);
        }
    }

    pub fn line(&mut self, region: &str, a: (f64, f64), b: (f64, f64), colour: Rgb, alpha: f64, width: i64) {
        let ((ax, ay), (bx, by)) = (a, b);
        let n = ((bx - ax).abs().max((by - ay).abs()) as i64 + 1) as f64;
        for i in 0..=(n as i64) {
            let t = i as f64 / n;
            let (x, y) = (ax + (bx - ax) * t, ay + (by - ay) * t);
            for dx in 0..width {
                for dy in 0..width {
                    self.blend(region, x as i64 + dx, y as i64 + dy, colour, alpha);
                }
            }
        }
    }

    pub fn disc(&mut self, region: &str, cx: f64, cy: f64, r: f64, colour: Rgb, alpha: f64) {
        for y in (cy - r - 1.0) as i64..(cy + r + 2.0) as i64 {
            for x in (cx - r - 1.0) as i64..(cx + r + 2.0) as i64 {
                let d = (x as f64 - cx).hypot(y as f64 - cy);
                self.blend(region, x, y, colour, alpha * (r - d + 0.5).min(1.0).max(0.0));
            }
        }
    }

    /// The pixels as opaque RGBA bytes, rows top to bottom.
    pub fn rgba(&self) -> Vec<u8> {
        let q = |v: f64| (v + 0.5) as i64;
        let mut out = Vec::with_capacity(self.px.len() * 4);
        for p in &self.px {
            for &v in p {
                out.push(q(v).clamp(0, 255) as u8);
            }
            out.push(255);
        }
        out
    }
}

/// The repository root, from this crate's place in it.
pub fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("content-kit sits three levels below the repository root")
        .to_path_buf()
}
