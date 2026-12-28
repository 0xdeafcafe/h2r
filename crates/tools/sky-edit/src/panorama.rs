//! A sky as one picture, twice as wide as high: every way one can look.
//!
//! Column `u` is azimuth `180 - 360u` and row `v` is `90 - 180v` up, as
//! Studio's content stage reads one. Colours are in linear light.

use serde::{Deserialize, Serialize};

use crate::{Now, Result, Vec3, angles, apart, bad, cross, dot, mix3, plus, scaled, smooth, unit, way, within};

/// The least and the most rows one has.
pub const MIN_HEIGHT: usize = 16;
pub const MAX_HEIGHT: usize = 8192;
/// The most places a brush stroke goes through.
pub const MAX_PLACES: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct Panorama {
    width: usize,
    height: usize,
    /// Rows from the top.
    pixels: Vec<Vec3>,
}

/// A brush drawn over the sky. Its size is an angle, so it is as wide by a
/// pole as at the horizon, and it goes over the picture's seam.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    /// The ways it went through, as unit vectors.
    pub path: Vec<Vec3>,
    /// Degrees across.
    pub size: f32,
    /// The share of it that fades out to its edge, 0 to 1.
    pub soft: f32,
    pub colour: Vec3,
    /// How much of what was there it covers, 0 to 1.
    pub strength: f32,
}

/// Part of a panorama as it was before an edit, for [`Panorama::put`].
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// Its first column; it may go on over the seam.
    column: usize,
    row: usize,
    width: usize,
    pixels: Vec<Vec3>,
}

/// Clouds to lay over the top half of a [`Panorama`] with none in it: as many
/// columns, from straight up to the horizon.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    pub width: usize,
    pub height: usize,
    /// 4 bytes a pixel, sRGB, and how much of the sky it hides.
    pub rgba: Vec<u8>,
}

/// The pixel of cloud that over the sky `under` is seen as `whole`. A cloud
/// may light or darken what is behind it more than its cover alone can, and
/// is then the denser for it.
fn laid(whole: [u8; 3], under: [u8; 3], cover: f32) -> [u8; 4] {
    let level = |v: u8| f32::from(v) / 255.0;
    let least = |(w, s): (f32, f32)| if w > s { (w - s) / (1.0 - s) } else { (s - w) / s.max(1e-6) };
    let pairs: [(f32, f32); 3] = std::array::from_fn(|i| (level(whole[i]), level(under[i])));
    let on = pairs.map(least).into_iter().fold(cover, f32::max).clamp(0.0, 1.0);
    let hides = (on * 255.0).ceil() as u8;
    if hides == 0 {
        // Sky on sky: what is between it and a cloud beside it is no darker.
        return [whole[0], whole[1], whole[2], 0];
    }
    let on = level(hides);
    let own = pairs.map(|(w, s)| (((w - s * (1.0 - on)) / on).clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    [own[0], own[1], own[2], hides]
}

/// The sun of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub way: Vec3,
    /// Degrees across.
    pub size: f32,
    /// Its colour, the largest part 1.
    pub colour: Vec3,
}

fn luma(c: Vec3) -> f32 {
    dot(c, [0.2126, 0.7152, 0.0722])
}

pub(crate) fn linear(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn coded(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

impl Panorama {
    /// Refuses a picture that is not twice as wide as high, or that has a
    /// pixel no light has.
    pub fn new(width: usize, height: usize, pixels: Vec<Vec3>) -> Result<Panorama> {
        if width != height * 2 {
            return Err(bad(
                "panorama",
                format!(
                    "{width} x {height}: it has to be twice as wide as high, all round and from straight up to straight down"
                ),
            ));
        }
        if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
            return Err(bad("panorama", format!("{height} rows; it takes {MIN_HEIGHT} to {MAX_HEIGHT}")));
        }
        if pixels.len() != width * height {
            return Err(bad("panorama", format!("{} pixels for {width} x {height}", pixels.len())));
        }
        if !pixels.iter().flatten().all(|v| v.is_finite() && *v >= 0.0) {
            return Err(bad("panorama", "a pixel is below 0 or no number"));
        }
        Ok(Panorama { width, height, pixels })
    }

    /// From a decoded picture: 4 bytes a pixel, sRGB, alpha ignored.
    pub fn from_rgba8(width: usize, height: usize, bytes: &[u8]) -> Result<Panorama> {
        if bytes.len() % 4 != 0 {
            return Err(bad("panorama", format!("{} bytes are no whole pixels", bytes.len())));
        }
        let known: Vec<f32> = (0..=255).map(linear).collect();
        let pixels = bytes.chunks_exact(4).map(|p| [p[0], p[1], p[2]].map(|v| known[usize::from(v)])).collect();
        Panorama::new(width, height, pixels)
    }

    /// 4 bytes a pixel, sRGB; what is brighter than white is white.
    pub fn to_rgba8(&self) -> Vec<u8> {
        self.pixels.iter().flat_map(|p| [coded(p[0]), coded(p[1]), coded(p[2]), 255]).collect()
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Rows from the top.
    pub fn pixels(&self) -> &[Vec3] {
        &self.pixels
    }

    /// Degrees a pixel at the horizon.
    fn step(&self) -> f32 {
        180.0 / self.height as f32
    }

    /// The way of a pixel's middle.
    pub fn way(&self, column: usize, row: usize) -> Vec3 {
        way(180.0 - (column as f32 + 0.5) * self.step(), 90.0 - (row as f32 + 0.5) * self.step())
    }

    /// The colour that way, smoothed between four pixels.
    pub fn sample(&self, to: Vec3) -> Vec3 {
        let [azimuth, up] = angles(to);
        let x = (180.0 - azimuth) / self.step() - 0.5;
        let y = ((90.0 - up) / self.step() - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (left, top) = (x.floor(), (y.floor() as usize).min(self.height - 2));
        let (tx, ty) = (x - left, y - top as f32);
        let column = |k: i64| (left as i64 + k).rem_euclid(self.width as i64) as usize;
        let row =
            |row: usize| mix3(self.pixels[row * self.width + column(0)], self.pixels[row * self.width + column(1)], tx);
        mix3(row(top), row(top + 1), ty)
    }

    /// Makes the first and the last column meet, over so many degrees either
    /// side. What sets the two sides apart is taken off evenly, so nothing
    /// is blurred or doubled.
    pub fn mend_seam(&mut self, degrees: f32) -> Result<Patch> {
        within("degrees each side of the seam", degrees, 1.0, 90.0)?;
        let was = self.rows(0, self.height);
        let wide = ((degrees / self.step()) as usize).clamp(2, self.width / 2);
        let near = wide.min(((1.5 / self.step()) as usize).max(2));
        let apart: Vec<Vec3> = (0..self.height)
            .map(|row| {
                let line = &self.pixels[row * self.width..][..self.width];
                std::array::from_fn(|i| line[0][i] - line[self.width - 1][i])
            })
            .collect();
        // A broad difference is spread wide. What single rows differ by on
        // top of it goes within a degree or two, or it would draw lines.
        let reach = (3.0 / self.step()).ceil() as usize;
        for row in 0..self.height {
            let some = &apart[row.saturating_sub(reach)..(row + reach + 1).min(self.height)];
            let broad = scaled(some.iter().fold([0.0; 3], |a, b| plus(a, *b)), 1.0 / some.len() as f32);
            for k in 0..wide {
                let by = |over: usize| if k < over { smooth(1.0 - k as f32 / over as f32) / 2.0 } else { 0.0 };
                let (far, close) = (by(wide), by(near));
                let part: Vec3 = std::array::from_fn(|i| broad[i] * far + (apart[row][i] - broad[i]) * close);
                let line = row * self.width;
                for (at, sign) in [(line + k, -1.0), (line + self.width - 1 - k, 1.0)] {
                    self.pixels[at] = plus(self.pixels[at], scaled(part, sign)).map(|v| v.max(0.0));
                }
            }
        }
        Ok(was)
    }

    /// Evens out the pinch at both poles, within so many degrees of them:
    /// each row there is blurred along itself, the more the nearer, until
    /// the last one is a single colour.
    pub fn mend_poles(&mut self, degrees: f32) -> Result<Patch> {
        within("degrees round a pole", degrees, 1.0, 60.0)?;
        let was = self.rows(0, self.height);
        let deep = ((degrees / self.step()) as usize).clamp(1, self.height / 2);
        for k in 0..deep {
            let half = (smooth(1.0 - k as f32 / deep as f32) * (self.width / 2) as f32) as usize;
            for row in [k, self.height - 1 - k] {
                self.blur(row, half);
            }
        }
        Ok(was)
    }

    /// Averages each pixel of a row with `half` either side, round and round.
    fn blur(&mut self, row: usize, half: usize) {
        let line = self.pixels[row * self.width..][..self.width].to_vec();
        // Sums in f64: they run over a whole row.
        let mut sum = vec![[0.0f64; 3]];
        for p in line.iter().chain(&line).chain(&line) {
            let last = sum[sum.len() - 1];
            sum.push(std::array::from_fn(|i| last[i] + f64::from(p[i])));
        }
        if 2 * half + 1 >= self.width {
            let mean = std::array::from_fn(|i| (sum[self.width][i] / self.width as f64) as f32);
            self.pixels[row * self.width..][..self.width].fill(mean);
            return;
        }
        let count = (2 * half + 1) as f64;
        for column in 0..self.width {
            let middle = self.width + column;
            let (a, b) = (sum[middle - half], sum[middle + half + 1]);
            self.pixels[row * self.width + column] = std::array::from_fn(|i| ((b[i] - a[i]) / count) as f32);
        }
    }

    /// Draws a stroke and gives what was there. It is as strong where it
    /// crosses itself as elsewhere.
    pub fn paint(&mut self, stroke: &Stroke) -> Result<Patch> {
        if stroke.path.is_empty() || stroke.path.len() > MAX_PLACES {
            return Err(bad("stroke", format!("{} places; it takes 1 to {MAX_PLACES}", stroke.path.len())));
        }
        within("brush size", stroke.size, 0.05, 180.0)?;
        within("brush softness", stroke.soft, 0.0, 1.0)?;
        within("brush strength", stroke.strength, 0.0, 1.0)?;
        stroke.colour.iter().try_for_each(|&v| within("brush colour", v, 0.0, 64.0))?;
        if !stroke.path.iter().all(|p| p.iter().all(|v| v.is_finite()) && dot(*p, *p) > 0.0) {
            return Err(bad("stroke", "a place on it is no way to look"));
        }
        let path: Vec<Vec3> = stroke.path.iter().map(|p| unit(*p)).collect();
        let half = stroke.size / 2.0;
        let (columns, rows) = self.reach(&path, half);
        let was = self.patch(columns.0, rows.0, columns.1, rows.1);
        for k in 0..rows.1 {
            for j in 0..columns.1 {
                let (row, column) = (rows.0 + k, (columns.0 + j) % self.width);
                let off = off_path(&path, self.way(column, row));
                let inner = half * (1.0 - stroke.soft);
                // A hard edge still takes a pixel to fade.
                let fade = (half - inner).max(self.step());
                let on = stroke.strength * smooth(1.0 - (off - inner) / fade);
                if on > 0.0 {
                    let p = &mut self.pixels[row * self.width + column];
                    *p = mix3(*p, stroke.colour, on);
                }
            }
        }
        Ok(was)
    }

    /// The columns and the rows, each a first and a count, that a brush of
    /// half a size reaches.
    fn reach(&self, path: &[Vec3], half: f32) -> ((usize, usize), (usize, usize)) {
        let half = half + self.step() * 1.5;
        // An arc between two places may bend nearer to a pole than either.
        let places: Vec<Vec3> = path
            .windows(2)
            .flat_map(|w| {
                let steps = (apart(w[0], w[1]) / 2.0).ceil().max(1.0) as usize;
                (0..steps).map(move |k| unit(mix3(w[0], w[1], k as f32 / steps as f32)))
            })
            .chain(path.last().copied())
            .collect();
        let half = if path.len() > 1 { half + 1.0 } else { half };
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut top, mut bottom) = (f32::NEG_INFINITY, f32::INFINITY);
        let mut round = false;
        let mut last = angles(places[0])[0];
        for place in &places {
            let [azimuth, up] = angles(*place);
            (top, bottom) = (top.max(up + half), bottom.min(up - half));
            if up.abs() + half >= 89.0 {
                round = true;
                continue;
            }
            let wide = (half.to_radians().sin() / up.to_radians().cos()).min(1.0).asin().to_degrees();
            // The nearest turn to the place before it.
            last += (azimuth - last + 180.0).rem_euclid(360.0) - 180.0;
            (lo, hi) = (lo.min(last - wide), hi.max(last + wide));
        }
        let row = |up: f32| ((90.0 - up) / self.step()).clamp(0.0, (self.height - 1) as f32) as usize;
        let rows = (row(top), row(bottom) - row(top) + 1);
        if round || hi - lo >= 358.0 {
            return ((0, self.width), rows);
        }
        let first = ((180.0 - hi) / self.step()).floor() as i64;
        let count = (((hi - lo) / self.step()).ceil() as usize + 1).min(self.width);
        ((first.rem_euclid(self.width as i64) as usize, count), rows)
    }

    fn rows(&self, row: usize, count: usize) -> Patch {
        self.patch(0, row, self.width, count)
    }

    fn patch(&self, column: usize, row: usize, width: usize, height: usize) -> Patch {
        let pixels = (0..height)
            .flat_map(|k| (0..width).map(move |j| (row + k, column + j)))
            .map(|(r, c)| self.pixels[r * self.width + c % self.width])
            .collect();
        Patch { column, row, width, pixels }
    }

    /// Puts back what an edit gave, and gives what that replaced: undo, and
    /// then redo.
    pub fn put(&mut self, patch: &Patch) -> Result<Patch> {
        let height = patch.pixels.len() / patch.width.max(1);
        if patch.column >= self.width || patch.width > self.width || patch.row + height > self.height {
            return Err(bad("panorama", "that part is of another picture"));
        }
        let was = self.patch(patch.column, patch.row, patch.width, height);
        for (i, p) in patch.pixels.iter().enumerate() {
            let column = (patch.column + i % patch.width) % self.width;
            self.pixels[(patch.row + i / patch.width) * self.width + column] = *p;
        }
        Ok(was)
    }

    /// The sun in the picture: its brightest patch over the horizon, when
    /// one stands out from the sky. `None` for an overcast sky or a night.
    pub fn sun(&self) -> Option<Found> {
        let above = self.height / 2;
        let (mut most, mut sum, mut weight) = ((0.0, 0), 0.0f64, 0.0f64);
        // Four pixels a time, so a single hot one is no sun.
        let block = |row: usize, column: usize| {
            let at = |r: usize, c: usize| luma(self.pixels[r.min(self.height - 1) * self.width + c % self.width]);
            (at(row, column) + at(row + 1, column) + at(row, column + 1) + at(row + 1, column + 1)) / 4.0
        };
        for row in 0..above {
            let up = f64::from(self.way(0, row)[2]);
            let solid = (1.0 - up * up).max(0.0).sqrt();
            for column in 0..self.width {
                let bright = block(row, column);
                if bright > most.0 {
                    most = (bright, row * self.width + column);
                }
                sum += f64::from(bright) * solid;
                weight += solid;
            }
        }
        let mean = (sum / weight.max(1e-9)) as f32;
        if most.0 < 0.2 || most.0 < mean * 2.5 {
            return None;
        }
        let peak = self.way(most.1 % self.width, most.1 / self.width);
        let ((first, columns), (top, rows)) = self.reach(&[peak], 12.0);
        let (mut middle, mut colour, mut size) = ([0.0; 3], [0.0; 3], 0.0f32);
        let pixel = self.step().to_radians().powi(2);
        for (r, c) in (top..top + rows).flat_map(|r| (first..first + columns).map(move |c| (r, c % self.width))) {
            let (to, p) = (self.way(c, r), self.pixels[r * self.width + c]);
            if apart(to, peak) > 12.0 || luma(p) < most.0 * 0.6 {
                continue;
            }
            // Rows are shorter the further up.
            let solid = pixel * (1.0 - to[2] * to[2]).max(0.0).sqrt();
            middle = plus(middle, scaled(to, solid));
            colour = plus(colour, scaled(p, solid));
            size += solid;
        }
        let largest = colour.into_iter().fold(0.0, f32::max);
        if size <= 0.0 || largest <= 0.0 {
            return None;
        }
        let across = 2.0 * (1.0 - size / std::f32::consts::TAU).clamp(-1.0, 1.0).acos().to_degrees();
        Some(Found { way: unit(middle), size: across, colour: scaled(colour, 1.0 / largest) })
    }
}

/// Degrees from a way to the nearest place on a path.
fn off_path(path: &[Vec3], to: Vec3) -> f32 {
    let ends = apart(path[0], to);
    path.windows(2).fold(ends, |best, w| {
        let (a, b) = (w[0], w[1]);
        let about = cross(a, b);
        let long = dot(about, about).sqrt();
        let mut off = apart(b, to);
        if long > 1e-6 {
            let about = scaled(about, 1.0 / long);
            let side = dot(to, about);
            let foot = plus(to, scaled(about, -side));
            if dot(cross(a, foot), about) >= 0.0 && dot(cross(foot, b), about) >= 0.0 {
                off = side.clamp(-1.0, 1.0).asin().abs().to_degrees();
            }
        }
        best.min(off)
    })
}

impl Now<'_> {
    /// The sky as a picture of so many rows, to look at or to paint on.
    /// Without its sun, for a picture that a sun is drawn over.
    pub fn panorama(&self, height: usize, with_sun: bool) -> Result<Panorama> {
        if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
            return Err(bad("panorama", format!("{height} rows; it takes {MIN_HEIGHT} to {MAX_HEIGHT}")));
        }
        let mut out = Panorama { width: height * 2, height, pixels: Vec::with_capacity(height * height * 2) };
        for row in 0..height {
            for column in 0..height * 2 {
                let to = out.way(column, row);
                out.pixels.push(if with_sun { self.colour(to) } else { self.colour_without_sun(to) });
            }
        }
        Ok(out)
    }

    /// The same picture with its sun as a game draws it: the sky with no cloud
    /// in it, and the clouds over that, where it has any. One on the other is
    /// [`Now::panorama`], to a level of colour.
    pub fn layered(&self, height: usize) -> Result<(Panorama, Option<Overlay>)> {
        if !self.has_clouds() {
            return Ok((self.panorama(height, true)?, None));
        }
        if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
            return Err(bad("panorama", format!("{height} rows; it takes {MIN_HEIGHT} to {MAX_HEIGHT}")));
        }
        let mut sky = Panorama { width: height * 2, height, pixels: Vec::with_capacity(height * height * 2) };
        let mut clouds = Overlay { width: height * 2, height: height / 2, rgba: Vec::with_capacity(height * height * 4) };
        for row in 0..height {
            for column in 0..height * 2 {
                let parts = self.parts(sky.way(column, row));
                sky.pixels.push(parts.clear);
                // Clouds are over a flat ground and end at its horizon.
                if row < height / 2 {
                    clouds.rgba.extend(laid(parts.whole.map(coded), parts.clear.map(coded), parts.clouds));
                }
            }
        }
        let any = clouds.rgba.chunks_exact(4).any(|p| p[3] > 0);
        Ok((sky, any.then_some(clouds)))
    }
}
