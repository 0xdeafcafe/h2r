//! A picture sheet of building modules (docs/tools/building-kit/building-pieces.md,
//! "The disc report"), for a person to judge how a level was cut. Each
//! module is drawn from its real faces twice, both times from the same
//! side: alone with its joins coloured, and in orange where it stood among
//! the other modules.
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::Result;
use building_kit::geom::{Vec3, add, cross, length, scale, sub};
use building_kit::picture::{ANYWHERE, Paint, Pane, Rgb, View};
use building_kit::{Across, Library, MaterialKind, Module, Transform};
use font8x8::UnicodeFonts;

const COLUMNS: usize = 4;
/// One picture's side; a cell has two and its label.
const PANE: usize = 320;
const CELL: [usize; 2] = [2 * PANE, PANE + 56];
const HEADER: usize = 64;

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

    /// Copies a picture in.
    pub(super) fn paste(&mut self, at: [usize; 2], pane: &Pane) {
        let [width, height] = pane.size();
        for y in 0..height {
            for x in 0..width {
                let to = (at[1] + y) * self.width + at[0] + x;
                self.pixels[to] = pane.pixel(x, y);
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

/// A module's picture.
const SQUARE: [usize; 2] = [PANE; 2];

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
            within: ANYWHERE,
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

    /// Two units square, facing up at `z`.
    fn square(z: f32) -> [[Vec3; 3]; 2] {
        let [a, b, c, d] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        [[a, b, c], [a, c, d]].map(|t: [Vec2; 3]| t.map(|p| [p[0], p[1], z]))
    }

    #[test]
    fn a_picture_goes_where_it_is_told() {
        let mut sheet = Sheet::new(100, 40);
        sheet.fill([0, 0], [100, 40], INK);
        sheet.paste([5, 5], &Pane::new([90, 30], PAPER));
        assert_eq!([sheet.at(5, 5), sheet.at(94, 34)], [PAPER; 2]);
        let round = [sheet.at(4, 5), sheet.at(95, 34), sheet.at(94, 35)];
        assert_eq!(round, [INK; 3]);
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
