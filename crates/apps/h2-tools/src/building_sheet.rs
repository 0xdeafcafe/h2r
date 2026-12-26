//! A picture sheet of building modules (docs/apps/studio/building-tool.md,
//! "The disc report"), for a person to judge how a level was cut. Each
//! module is drawn from its real faces twice, both times from the same
//! side: alone with its joins coloured, and in orange where it stood among
//! the other modules.
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::Result;
use building_kit::geom::{Vec3, add, cross, dot, length, normalize, scale, sub};
use building_kit::{Across, Library, MaterialKind, Module, Transform};
use font8x8::UnicodeFonts;

const COLUMNS: usize = 4;
/// One picture's side; a cell has two and its label.
const PANE: usize = 320;
const CELL: [usize; 2] = [2 * PANE, PANE + 56];
const HEADER: usize = 64;
/// Samples a pixel, each way.
pub(super) const FINE: usize = 2;
/// Nothing nearer than this is drawn in a view from where someone stands.
const NEAREST: f32 = 0.05;

pub(super) use level_read::looks::Rgb;
const PAPER: Rgb = [30, 32, 36];
const PAPER_AMONG: Rgb = [22, 24, 27];
const INK: Rgb = [236, 236, 232];
const FAINT: Rgb = [160, 164, 170];
const STONE: Rgb = [206, 202, 192];
const METAL: Rgb = [150, 172, 196];
const ROCK: Rgb = [150, 168, 124];
const LAMP: Rgb = [250, 232, 130];
const BACK: Rgb = [92, 82, 88];
const FOUND: Rgb = [242, 150, 40];
const KNOWN: Rgb = [70, 150, 255];
const LEFT_OUT: Rgb = [170, 110, 220];
const OPEN: Rgb = [255, 70, 60];

/// What the colours mean, for the header.
const LEGEND: [(Rgb, &str); 5] = [
    (KNOWN, "joins another module"),
    (LEFT_OUT, "joins ground or what was left out"),
    (OPEN, "open"),
    (METAL, "metal"),
    (FOUND, "right: the module where it stood"),
];

pub(super) struct Sheet {
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
}

impl Sheet {
    pub(super) fn new(width: usize, height: usize) -> Sheet {
        Sheet {
            width,
            height,
            pixels: vec![PAPER; width * height],
        }
    }

    pub(super) fn fill(&mut self, at: [usize; 2], size: [usize; 2], colour: Rgb) {
        for y in at[1]..(at[1] + size[1]).min(self.height) {
            for x in at[0]..(at[0] + size[0]).min(self.width) {
                self.pixels[y * self.width + x] = colour;
            }
        }
    }

    /// Eight pixels a letter, times `big`; what does not fit in `width` is
    /// left off.
    pub(super) fn text(
        &mut self,
        at: [usize; 2],
        width: usize,
        big: usize,
        colour: Rgb,
        text: &str,
    ) {
        for (i, c) in text.chars().take(width / (8 * big)).enumerate() {
            let glyph = font8x8::BASIC_FONTS.get(c).unwrap_or([0; 8]);
            for (row, bits) in glyph.iter().enumerate() {
                for column in (0..8).filter(|c| bits >> c & 1 == 1) {
                    let dot = [at[0] + (8 * i + column) * big, at[1] + row * big];
                    self.fill(dot, [big, big], colour);
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn at(&self, x: usize, y: usize) -> Rgb {
        self.pixels[y * self.width + x]
    }

    /// Copies a pane in, averaging its samples.
    pub(super) fn paste(&mut self, at: [usize; 2], pane: &Pane) {
        let [width, height] = pane.size.map(|side| side / FINE);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0usize; 3];
                for s in 0..FINE * FINE {
                    let (fx, fy) = (FINE * x + s % FINE, FINE * y + s / FINE);
                    let p = pane.pixels[fy * pane.size[0] + fx];
                    for k in 0..3 {
                        sum[k] += usize::from(p[k]);
                    }
                }
                let to = (at[1] + y) * self.width + at[0] + x;
                self.pixels[to] = sum.map(|s| (s / (FINE * FINE)) as u8);
            }
        }
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        self.encode(BufWriter::new(std::fs::File::create(path)?))
    }

    pub fn png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.encode(&mut out)?;
        Ok(out)
    }

    fn encode(&self, to: impl Write) -> Result<()> {
        let mut encoder = png::Encoder::new(to, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(self.pixels.as_flattened())?;
        writer.finish()?;
        Ok(())
    }
}

/// Where a picture is taken from: far off along `eye`, with no
/// perspective, or where someone stands.
#[derive(Copy, Clone)]
pub(super) struct View {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    /// The middle of the picture, or where someone stands.
    centre: Vec3,
    /// Samples a unit; for someone standing, at one unit off.
    zoom: f32,
    /// Samples across and down.
    size: [usize; 2],
    standing: bool,
}

impl View {
    /// All of `bounds`, seen from `eye`, in a picture of `size` pixels.
    pub(super) fn new(eye: Vec3, bounds: [Vec3; 2], size: [usize; 2]) -> View {
        let size = size.map(|side| side * FINE);
        let eye = normalize(eye);
        let right = normalize(cross([0.0, 0.0, 1.0], eye));
        let up = cross(eye, right);
        let half = scale(sub(bounds[1], bounds[0]), 0.5);
        let reach = |way: Vec3| (0..3).map(|k| (half[k] * way[k]).abs()).sum::<f32>();
        let fits = |side: usize, reach: f32| 0.46 * side as f32 / reach.max(0.05);
        View {
            eye,
            right,
            up,
            centre: add(bounds[0], half),
            zoom: fits(size[0], reach(right)).min(fits(size[1], reach(up))),
            size,
            standing: false,
        }
    }

    /// All of `bounds` as someone sees it who stands off along `eye`, their
    /// eyes at `height`.
    pub(super) fn standing(eye: Vec3, height: f32, bounds: [Vec3; 2], size: [usize; 2]) -> View {
        let size = size.map(|side| side * FINE);
        let way = normalize([eye[0], eye[1], 0.0]);
        let half = scale(sub(bounds[1], bounds[0]), 0.5);
        let centre = add(bounds[0], half);
        // As wide a view as a game has.
        let zoom = 0.8 * size[0] as f32;
        let mut far = (half[0] * way[0]).abs() + (half[1] * way[1]).abs() + 0.5;
        loop {
            let from = [centre[0] + far * way[0], centre[1] + far * way[1], height];
            let eye = normalize(sub(from, centre));
            let right = normalize(cross([0.0, 0.0, 1.0], eye));
            let view = View {
                eye,
                right,
                up: cross(eye, right),
                centre: from,
                zoom,
                size,
                standing: true,
            };
            let fits = (0..8).all(|i| {
                let corner: Vec3 = std::array::from_fn(|k| bounds[i >> k & 1][k]);
                let p = view.seen(corner);
                view.before(corner)
                    && (0..2).all(|k| {
                        let side = size[k] as f32;
                        (p[k] - 0.5 * side).abs() < 0.47 * side
                    })
            });
            if fits || far > 1e5 {
                return view;
            }
            far *= 1.04;
        }
    }

    /// Whether a point is in front of whoever looks.
    fn before(&self, p: Vec3) -> bool {
        !self.standing || dot(sub(self.centre, p), self.eye) >= NEAREST
    }

    /// The part of a triangle in front of whoever looks, as triangles.
    fn in_front(&self, p: [Vec3; 3]) -> Vec<[Vec3; 3]> {
        if p.iter().all(|p| self.before(*p)) {
            return vec![p];
        }
        let mut left: Vec<Vec3> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = (p[i], p[(i + 1) % 3]);
            let [da, db] = [a, b].map(|p| dot(sub(self.centre, p), self.eye) - NEAREST);
            if da >= 0.0 {
                left.push(a);
            }
            if da * db < 0.0 {
                left.push(add(a, scale(sub(b, a), da / (da - db))));
            }
        }
        (2..left.len())
            .map(|i| [left[0], left[i - 1], left[i]])
            .collect()
    }

    /// Samples across and down, and how near.
    pub(super) fn seen(&self, p: Vec3) -> Vec3 {
        let p = sub(p, self.centre);
        let middle = self.size.map(|side| 0.5 * side as f32);
        if self.standing {
            // One over how far off runs evenly over the picture.
            let near = -1.0 / dot(p, self.eye);
            return [
                middle[0] + self.zoom * near * dot(p, self.right),
                middle[1] - self.zoom * near * dot(p, self.up),
                near,
            ];
        }
        [
            middle[0] + self.zoom * dot(p, self.right),
            middle[1] - self.zoom * dot(p, self.up),
            dot(p, self.eye),
        ]
    }
}

/// How a face is drawn.
pub(super) struct Paint {
    pub colour: Rgb,
    /// From behind; `None` leaves it out.
    pub back: Option<Rgb>,
    /// Lines a unit apart, to judge size by.
    pub lines: bool,
    /// Nothing outside is drawn.
    pub within: [Vec3; 2],
}

/// A module's picture.
const SQUARE: [usize; 2] = [PANE; 2];

/// One picture, in samples.
pub(super) struct Pane {
    size: [usize; 2],
    pixels: Vec<Rgb>,
    near: Vec<f32>,
}

impl Pane {
    /// An empty picture of `size` pixels.
    pub(super) fn new(size: [usize; 2], paper: Rgb) -> Pane {
        let size = size.map(|side| side * FINE);
        Pane {
            size,
            pixels: vec![paper; size[0] * size[1]],
            near: vec![f32::NEG_INFINITY; size[0] * size[1]],
        }
    }

    /// Draws a triangle, counter-clockwise from the side it shows.
    pub(super) fn face(&mut self, view: &View, p: [Vec3; 3], paint: &Paint) {
        let normal = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let to_eye = if view.standing {
            dot(normal, sub(view.centre, p[0]))
        } else {
            dot(normal, view.eye)
        };
        let Some(colour) = (if to_eye > 0.0 {
            Some(paint.colour)
        } else {
            paint.back
        }) else {
            return;
        };
        let sun = normalize(add(view.eye, [0.3, -0.2, 0.7]));
        let shade = 0.45 + 0.55 * dot(normal, sun).abs();
        for p in view.in_front(p) {
            self.triangle(view, p, normal, (colour, shade), paint);
        }
    }

    /// Draws a triangle in front of whoever looks, in a colour and how
    /// much light is on it.
    fn triangle(
        &mut self,
        view: &View,
        p: [Vec3; 3],
        normal: Vec3,
        (colour, shade): (Rgb, f32),
        paint: &Paint,
    ) {
        let s = p.map(|p| view.seen(p));
        let turn = |a: Vec3, b: Vec3, x: f32, y: f32| {
            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
        };
        let whole = turn(s[0], s[1], s[2][0], s[2][1]);
        if !(whole.abs() > 1e-6) {
            return;
        }
        let span = |k: usize| {
            let low = s.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            let high = s.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
            low.max(0.0) as usize..(high.max(0.0) as usize + 1).min(self.size[k])
        };
        // The lines show on the two ways a face runs.
        let runs = normal.map(|n| n.abs() < 0.7);
        let thin = 0.75 / view.zoom;
        for y in span(1) {
            for x in span(0) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let a = turn(s[1], s[2], fx, fy) / whole;
                let b = turn(s[2], s[0], fx, fy) / whole;
                let c = 1.0 - a - b;
                if a < 0.0 || b < 0.0 || c < 0.0 {
                    continue;
                }
                let near = a * s[0][2] + b * s[1][2] + c * s[2][2];
                let i = y * self.size[0] + x;
                if near <= self.near[i] {
                    continue;
                }
                // What is further off takes less of a standing view.
                let ([a, b, c], thin) = if view.standing {
                    let of = [a * s[0][2], b * s[1][2], c * s[2][2]];
                    (of.map(|x| x / near), thin / near)
                } else {
                    ([a, b, c], thin)
                };
                let at: Vec3 = std::array::from_fn(|k| a * p[0][k] + b * p[1][k] + c * p[2][k]);
                let [low, high] = paint.within;
                if (0..3).any(|k| at[k] < low[k] || at[k] > high[k]) {
                    continue;
                }
                let line =
                    paint.lines && (0..3).any(|k| runs[k] && (at[k] - at[k].round()).abs() < thin);
                let light = if line { 0.72 * shade } else { shade };
                self.near[i] = near;
                self.pixels[i] = colour.map(|c| (f32::from(c) * light) as u8);
            }
        }
    }

    /// Draws a thick line over what is no more than a little nearer.
    pub(super) fn line(&mut self, view: &View, from: Vec3, to: Vec3, colour: Rgb) {
        if !view.before(from) || !view.before(to) {
            return;
        }
        let (a, b) = (view.seen(from), view.seen(to));
        let long = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
        let steps = (long.min(4.0 * self.size[0].max(self.size[1]) as f32) as usize).max(1);
        let slack = 8.0 / view.zoom;
        for k in 0..=steps {
            let p = add(a, scale(sub(b, a), k as f32 / steps as f32));
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (x, y) = (p[0] as i32 + dx, p[1] as i32 + dy);
                    let [wide, high] = self.size.map(|side| side as i32);
                    if !(0..wide).contains(&x) || !(0..high).contains(&y) {
                        continue;
                    }
                    let i = y as usize * self.size[0] + x as usize;
                    let nearer = if view.standing {
                        p[2] * (1.0 + slack)
                    } else {
                        p[2] + slack
                    };
                    if nearer >= self.near[i] {
                        self.pixels[i] = colour;
                    }
                }
            }
        }
    }
}

/// The way to look at a module from: the side it shows, a little off
/// centre.
fn eye(module: &Module) -> Vec3 {
    let mut shows = [0.0; 3];
    let mut whole = 0.0;
    for f in &module.faces {
        let p = f.corners.map(|c| c.position);
        let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        shows = add(shows, n);
        whole += length(n);
    }
    let level = (shows[0] * shows[0] + shows[1] * shows[1]).sqrt();
    if length(shows) < 0.2 * whole {
        [-0.6, -0.7, 0.5]
    } else if shows[2].abs() > level {
        [-0.5, -0.6, shows[2].signum()]
    } else {
        let out = [shows[0] / level, shows[1] / level, 0.0];
        [out[0] - 0.45 * out[1], out[1] + 0.45 * out[0], 0.35]
    }
}

/// A point of the level in the space of a module that stands at `placed`,
/// which is never mirrored.
fn inside(placed: &Transform, p: Vec3) -> Vec3 {
    let d = sub(p, placed.offset);
    let [c, s] = placed.turn;
    [c * d[0] + s * d[1], c * d[1] - s * d[0], d[2]]
}

/// The module on its own.
fn alone(module: &Module) -> Pane {
    let mut pane = Pane::new(SQUARE, PAPER);
    let view = View::new(eye(module), module.bounds, SQUARE);
    for (i, f) in module.faces.iter().enumerate() {
        // As it is built: a glowing strip unlit.
        let colour = match module.material(i, false).kind {
            MaterialKind::Natural => ROCK,
            MaterialKind::Light => LAMP,
            MaterialKind::Metal => METAL,
            MaterialKind::Built | MaterialKind::Dressing | MaterialKind::Clear => STONE,
        };
        let paint = Paint {
            colour,
            back: Some(BACK),
            lines: true,
            within: [[f32::NEG_INFINITY; 3], [f32::INFINITY; 3]],
        };
        pane.face(&view, f.corners.map(|c| c.position), &paint);
    }
    for join in &module.joins {
        let colour = match join.across {
            Across::Module { .. } => KNOWN,
            Across::Ground | Across::LeftOut => LEFT_OUT,
            Across::Open => OPEN,
        };
        for s in &join.segments {
            pane.line(&view, s.ends[0], s.ends[1], colour);
        }
    }
    pane
}

/// The module where it stood, and what stood round it.
fn among(library: &Library, index: usize) -> Pane {
    let module = &library.modules[index];
    let mut pane = Pane::new(SQUARE, PAPER_AMONG);
    let round = (0.4 * length(module.size())).clamp(1.0, 8.0);
    let [low, high] = module.bounds;
    let within = [low.map(|x| x - round), high.map(|x| x + round)];
    let view = View::new(eye(module), within, SQUARE);
    for (i, other) in library.modules.iter().enumerate() {
        if (&other.level, other.bsp) != (&module.level, module.bsp) {
            continue;
        }
        let here = |p: Vec3| inside(&module.placed, other.placed.point(p));
        // Its middle and half its diagonal are enough to leave far ones
        // out.
        let middle = here(scale(add(other.bounds[0], other.bounds[1]), 0.5));
        let far = 0.5 * length(other.size());
        if (0..3).any(|k| middle[k] + far < within[0][k] || middle[k] - far > within[1][k]) {
            continue;
        }
        let colour = if i == index {
            FOUND
        } else {
            // Neighbours in the list differ.
            let tone = |step: usize| 84 + (i * step % 7 * 9) as u8;
            [tone(3), tone(5), 12 + tone(2)]
        };
        let paint = Paint {
            colour,
            back: None,
            lines: false,
            within,
        };
        for f in &other.faces {
            pane.face(&view, f.corners.map(|c| here(c.position)), &paint);
        }
    }
    pane
}

/// The modules `shown`, by their place in the library. `how` says in which
/// order.
pub(super) fn draw(library: &Library, shown: &[usize], how: &str) -> Sheet {
    let rows = shown.len().div_ceil(COLUMNS);
    let mut sheet = Sheet::new(COLUMNS * CELL[0], HEADER + rows * CELL[1]);
    let width = sheet.width - 16;
    let title = format!(
        "{}: {} of {} modules, {how}",
        library.style.name,
        shown.len(),
        library.modules.len()
    );
    sheet.text([8, 8], width, 2, INK, &title);
    let mut x = 8;
    for (colour, what) in LEGEND {
        sheet.fill([x, 36], [16, 16], colour);
        sheet.text([x + 22, 40], width, 1, INK, what);
        x += 22 + 8 * what.len() + 28;
    }
    let lines = "lines: 1 unit apart, about 3 m   dull purple: a face's back   dark: terrain and what was left out";
    sheet.text([x, 40], width.saturating_sub(x), 1, FAINT, lines);

    for (k, &index) in shown.iter().enumerate() {
        let module = &library.modules[index];
        let x = k % COLUMNS * CELL[0];
        let y = HEADER + k / COLUMNS * CELL[1];
        sheet.paste([x, y], &alone(module));
        sheet.paste([x + PANE, y], &among(library, index));
        let [w, d, h] = module.size();
        let times = library.kinds[module.kind].times;
        let what = format!("{} {w:.1}x{d:.1}x{h:.1}, {times} times", module.role.name());
        let counts = format!(
            "{} surfaces, {} faces, {} joins, {}",
            module.surfaces.len(),
            module.faces.len(),
            module.joins.len(),
            module.solid.name()
        );
        let material = &module.materials[0].name;
        let short = material.rsplit('\\').next().unwrap_or(material);
        let more = match module.materials.len() {
            1 => short.to_string(),
            n => format!("{short} and {} more", n - 1),
        };
        let (x, room) = (x + 6, CELL[0] - 12);
        sheet.text([x, y + PANE + 3], room, 2, INK, &what);
        sheet.text([x, y + PANE + 22], room, 1, FAINT, &counts);
        sheet.text([x, y + PANE + 32], room, 1, FAINT, &more);
        sheet.text([x, y + PANE + 42], room, 1, FAINT, &module.id.0);
    }
    sheet
}

#[cfg(test)]
mod tests {
    use building_kit::geom::Vec2;
    use building_kit::{Corner, Face, Material, Part, Settings, Structure, Style};

    use super::*;

    const ANYWHERE: [Vec3; 2] = [[f32::NEG_INFINITY; 3], [f32::INFINITY; 3]];

    fn paint(colour: Rgb) -> Paint {
        Paint {
            colour,
            back: None,
            lines: false,
            within: ANYWHERE,
        }
    }

    /// Two units square, facing up at `z`.
    fn square(z: f32) -> [[Vec3; 3]; 2] {
        let [a, b, c, d] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        [[a, b, c], [a, c, d]].map(|t: [Vec2; 3]| t.map(|p| [p[0], p[1], z]))
    }

    fn middle(pane: &Pane) -> Rgb {
        let [width, height] = pane.size;
        pane.pixels[height / 2 * width + width / 2]
    }

    #[test]
    fn the_nearer_face_hides_the_other_whichever_comes_first() {
        let view = View::new([0.1, 0.1, 1.0], [[-1.0; 3], [1.0; 3]], SQUARE);
        let (red, green) = ([200, 0, 0], [0, 200, 0]);
        for order in [[(0.0, green), (0.5, red)], [(0.5, red), (0.0, green)]] {
            let mut pane = Pane::new(SQUARE, PAPER);
            for (z, colour) in order {
                for t in square(z) {
                    pane.face(&view, t, &paint(colour));
                }
            }
            let [r, g, _] = middle(&pane);
            assert!(r > 100 && g == 0);
        }
    }

    #[test]
    fn a_back_and_what_is_outside_are_not_drawn() {
        let mut pane = Pane::new(SQUARE, PAPER);
        let below = View::new([0.1, 0.1, -1.0], [[-1.0; 3], [1.0; 3]], SQUARE);
        let above = View::new([0.1, 0.1, 1.0], [[-1.0; 3], [1.0; 3]], SQUARE);
        let small = Paint {
            within: [[-1.0, -1.0, 0.5], [1.0; 3]],
            ..paint(STONE)
        };
        for t in square(0.0) {
            pane.face(&below, t, &paint(STONE));
            pane.face(&above, t, &small);
        }
        assert_eq!(middle(&pane), PAPER);
    }

    #[test]
    fn a_picture_need_not_be_square() {
        let size = [90, 30];
        let mut pane = Pane::new(size, PAPER);
        let view = View::new([0.1, 0.1, 1.0], [[-1.0; 3], [1.0; 3]], size);
        for t in square(0.0) {
            pane.face(&view, t, &paint(STONE));
        }
        assert_ne!(middle(&pane), PAPER);
        // It fits the short side, so the long one has room to spare.
        assert_eq!(pane.pixels[size[1] * pane.size[0]], PAPER);
        let mut sheet = Sheet::new(100, 40);
        sheet.fill([0, 0], [100, 40], INK);
        sheet.paste([5, 5], &pane);
        let at = |x: usize, y: usize| sheet.pixels[y * sheet.width + x];
        assert_eq!([at(5, 5), at(94, 34)], [PAPER; 2]);
        assert_eq!([at(4, 5), at(95, 34), at(94, 35)], [INK; 3]);
    }

    /// Upright, two units square, facing +x at `x`.
    fn upright(x: f32) -> [[Vec3; 3]; 2] {
        let [a, b, c, d] = [[-1.0, 0.0], [1.0, 0.0], [1.0, 2.0], [-1.0, 2.0]];
        [[a, b, c], [a, c, d]].map(|t: [Vec2; 3]| t.map(|p| [x, p[0], p[1]]))
    }

    #[test]
    fn someone_standing_sees_what_is_further_off_smaller() {
        let bounds = [[-8.0, -1.0, 0.0], [0.0, 1.0, 2.0]];
        let view = View::standing([1.0, 0.0, 0.0], 0.6, bounds, SQUARE);
        let wide = |x: f32| {
            let [a, b] = [[x, -1.0, 0.0], [x, 1.0, 0.0]].map(|p| view.seen(p));
            (a[0] - b[0]).abs()
        };
        assert!(wide(0.0) > 1.5 * wide(-8.0));
        // All of it is in the picture.
        for y in [-1.0, 1.0] {
            for z in [0.0, 2.0] {
                let p = view.seen([0.0, y, z]);
                assert!((0..2).all(|k| p[k] > 0.0 && p[k] < view.size[k] as f32));
            }
        }
        let (red, green) = ([200, 0, 0], [0, 200, 0]);
        for order in [[(-8.0, green), (0.0, red)], [(0.0, red), (-8.0, green)]] {
            let mut pane = Pane::new(SQUARE, PAPER);
            for (x, colour) in order {
                for t in upright(x) {
                    pane.face(&view, t, &paint(colour));
                }
            }
            let [r, g, _] = middle(&pane);
            assert!(r > 80 && g == 0, "the near one hides the far one");
        }
    }

    #[test]
    fn what_is_behind_someone_is_not_drawn() {
        let bounds = [[0.0, -1.0, 0.0], [1.0, 1.0, 2.0]];
        let view = View::standing([1.0, 0.0, 0.0], 0.6, bounds, SQUARE);
        // Ground that runs on far past them.
        let t = [[-9.0, -90.0, 0.0], [900.0, 0.0, 0.0], [-9.0, 90.0, 0.0]];
        let left = view.in_front(t);
        assert_eq!(left.len(), 2);
        for p in left.as_flattened() {
            assert!(p[0] < view.centre[0], "{p:?}");
        }
    }

    #[test]
    fn a_sheet_has_a_cell_for_each_module() {
        // Six floors apart from each other: two rows.
        let mut faces = Vec::new();
        for i in 0..6 {
            for t in square(0.0) {
                let corners = t.map(|p| Corner {
                    position: [p[0] + 10.0 * i as f32, p[1], p[2]],
                    normal: [0.0, 0.0, 1.0],
                    uv: [0.0; 2],
                });
                faces.push(Face {
                    corners,
                    material: 0,
                    part: Part::Room(0),
                });
            }
        }
        let structure = Structure {
            level: "invented".into(),
            materials: vec![Material::new(r"shaders\stone_floor", false)],
            faces,
            ..Structure::default()
        };
        let style = Style::of_level("invented");
        let library = Library::read(&style, &[structure], &Settings::default()).unwrap();
        assert_eq!(library.modules.len(), 6);
        let sheet = draw(&library, &[0, 1, 2, 3, 4, 5], "in order");
        assert_eq!([sheet.width, sheet.height], [2560, HEADER + 2 * CELL[1]]);
        let at = |x: usize, y: usize| sheet.pixels[y * sheet.width + x];
        // The first cell's right picture has the module in orange; the
        // second row's third cell is empty.
        let [r, g, b] = at(PANE + PANE / 2, HEADER + PANE / 2);
        assert!(r > g && g > b);
        assert_eq!(
            at(2 * CELL[0] + PANE / 2, HEADER + CELL[1] + PANE / 2),
            PAPER
        );
        let label = (0..200).any(|x| at(x, HEADER + PANE + 8) == INK);
        assert!(label);
        // The first cell's left picture has open edges.
        let picture = (0..PANE).flat_map(|y| (0..PANE).map(move |x| (x, HEADER + y)));
        assert!(picture.into_iter().any(|(x, y)| at(x, y) == OPEN));
    }
}
