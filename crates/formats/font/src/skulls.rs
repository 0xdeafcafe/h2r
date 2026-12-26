//! The Firefight HUD's pictures (docs/formats/firefight/firefight.md, "The HUD"), at
//! spare private-use code points, so a gauge of the HUD kit
//! (`hud_kit_core::model::Glyphs`) draws one in the HUD's own text colour
//! as it draws a letter. Three runs, one after the other from [`FIRST`]:
//!
//! - **the skulls**: a plate alone, then one picture a slot, the slot's
//!   skull's glyph lit on the plate. The glyph is the strokes of
//!   [`crate::strokes`] (`game::skull_glyphs`), a little bolder than the
//!   model picture's groove; the plate is a rounded square, a faint fill
//!   inside a brighter rim, so a row of skulls reads as a row of badges
//!   over any ground;
//! - **the pips** ([`Pip`]): a round's circle and a wave's slanted bar,
//!   each in three steps ([`Step`]): still to come (a ring, a thin
//!   slash), done (filled, at part strength) and the one that is on
//!   (filled, larger, at full strength);
//! - **the lives' mark**: a head and shoulders, hollow with no lives left
//!   and filled with any.
//!
//! All are shapes of ours in the HUD's text colour. What they show and in
//! what order is Halo 3: ODST's Firefight HUD (a lives count beside its
//! mark, three circles and five bars filling from the left, the skulls on
//! in a row); none of its art is copied, nor any disc bitmap.
//!
//! [`replacements`] gives the pictures a font lacks to
//! [`crate::patch::apply`], each with its top-left corner at the text's
//! point, as the charge ring's are.
use crate::Font;
use crate::patch::Replacement;
use crate::ring::{self, Picture};
use crate::strokes;

/// The slots: Ghost, Catch, Black Eye, Thunderstorm, Famine, Mythic, Iron.
/// The HUD packs the ones that are on in this order, from the right.
pub const SLOTS: usize = 7;
/// The skull (an index into [`strokes::GLYPHS`], the game's session skull
/// index) each slot shows.
pub const SLOT_SKULLS: [usize; SLOTS] = [7, 9, 8, 3, 4, 12, 11];
/// A skull picture's size, wide and tall: the plate and a clear pixel
/// round it, so two side by side stand two pixels apart.
pub const PICTURE: u16 = 20;
/// The plate's size inside the picture.
pub const PLATE: u16 = 18;
/// U+E620: the plate alone. Slot `s`'s picture is at `FIRST + 1 + s`, to
/// U+E627: a gauge of [`SLOTS`] steps over the run shows the plate at step
/// 0 and slot `s` at step `s + 1`. After the charge ring's
/// U+E2C0..U+E2FE ([`crate::ring`]); clear of the button icons
/// (U+E100..), the lobby's marks (U+E4xx) and the weapon glyphs (U+E700..).
pub const FIRST: u16 = 0xe620;
/// How many skull pictures: 8.
pub const COUNT: u16 = SLOTS as u16 + 1;

/// The plate's corner radius, its rim's width and how far inside the
/// plate's edge the glyph's box stops, in pixels.
const CORNER: f32 = 3.0;
const RIM_WIDTH: f32 = 1.0;
const INSET: f32 = 1.0;
/// The plate's fill and its rim, of the glyph's 1: alpha 4 and 8 of 15.
pub const PLATE_FILL: f32 = ring::TRACK;
pub const PLATE_RIM: f32 = 8.0 / 15.0;
/// How much wider than [`strokes::HALF_WIDTH`] a stroke is drawn each
/// side, in glyph units: a stroke is a pixel and a half wide on the plate,
/// so its middle is lit fully.
const GROW: f32 = 0.02;

/// The code unit of slot `slot`'s picture.
pub const fn unit(slot: usize) -> u16 {
    FIRST + 1 + (slot % SLOTS) as u16
}

/// What a code unit of the skulls' run draws: `Some(None)` the plate
/// alone, `Some(Some(slot))` a slot's skull, `None` a unit outside the run.
pub fn parts(unit: u16) -> Option<Option<usize>> {
    let n = unit.checked_sub(FIRST).filter(|n| *n < COUNT)?;
    Some(n.checked_sub(1).map(usize::from))
}

/// The share, 0 to 1, of each pixel of a `width` by `height` picture
/// inside the shape whose signed distance is `distance` (negative inside),
/// row 0 at the top. The shape's point is in units of `scale` pixels from
/// the picture's centre, x to the right and y up; the edge is anti-aliased
/// over one pixel.
fn coverage(width: u16, height: u16, scale: f32, distance: impl Fn([f32; 2]) -> f32) -> Vec<f32> {
    let (cx, cy) = (f32::from(width) / 2.0, f32::from(height) / 2.0);
    let mut out = Vec::with_capacity(usize::from(width) * usize::from(height));
    for row in 0..height {
        let y = (cy - (f32::from(row) + 0.5)) / scale;
        for col in 0..width {
            let x = (f32::from(col) + 0.5 - cx) / scale;
            out.push((0.5 - distance([x, y]) * scale).clamp(0.0, 1.0));
        }
    }
    out
}

/// A white ARGB4444 pixel at `alpha`, 0 to 1.
fn pixel(alpha: f32) -> u16 {
    let a = (alpha.clamp(0.0, 1.0) * 15.0).round() as u16;
    (a << 12) | 0x0fff
}

/// The signed distance from `p` to a square `half` from its centre to an
/// edge with corners of radius `corner`.
fn rounded_square(p: [f32; 2], half: f32, corner: f32) -> f32 {
    let q = [p[0].abs() - (half - corner), p[1].abs() - (half - corner)];
    q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - corner
}

/// The share of each pixel of a [`PICTURE`] square that skull `skull`'s
/// glyph covers on the plate, row 0 at the top. All clear for a skull with
/// no glyph.
fn mark(skull: usize) -> Vec<f32> {
    let lines = strokes::glyph(skull).unwrap_or(&[]);
    coverage(PICTURE, PICTURE, f32::from(PLATE) / 2.0 - INSET, |p| {
        strokes::signed_distance(lines, p) - GROW
    })
}

/// A skull picture in white, [`PICTURE`] pixels square, ARGB4444: the
/// plate, and on it slot `slot`'s skull's glyph, lit; `None` is the plate
/// alone.
pub fn draw(slot: Option<usize>) -> Vec<u16> {
    let half = f32::from(PLATE) / 2.0;
    let outer = coverage(PICTURE, PICTURE, 1.0, |p| rounded_square(p, half, CORNER));
    let inner = coverage(PICTURE, PICTURE, 1.0, |p| {
        rounded_square(p, half - RIM_WIDTH, CORNER - RIM_WIDTH)
    });
    let glyph = slot.map(|s| mark(SLOT_SKULLS[s % SLOTS]));
    outer
        .iter()
        .zip(&inner)
        .enumerate()
        .map(|(i, (outer, inner))| {
            let back = inner * PLATE_FILL + (outer - inner).max(0.0) * PLATE_RIM;
            let lit = glyph.as_ref().map_or(0.0, |g| g[i]);
            pixel(back + (1.0 - back) * lit)
        })
        .collect()
}

/// A progress pip of the Firefight HUD: one round of the set, or one wave
/// of the round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pip {
    /// A round: a circle.
    Round = 0,
    /// A wave: a bar slanted to the right.
    Wave = 1,
}

/// What a pip says of its round or wave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    /// Still to come: a ring, a thin slash.
    ToCome = 0,
    /// Done: filled, at part strength.
    Done = 1,
    /// The one that is on: filled, larger, at full strength.
    Current = 2,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::ToCome, Step::Done, Step::Current];

    /// The step of a code (its place in a pip's run).
    pub fn from_code(code: u8) -> Option<Step> {
        Step::ALL.into_iter().find(|s| *s as u8 == code)
    }

    /// The picture's strength, of 1.
    const fn level(self) -> f32 {
        match self {
            Step::ToCome => TO_COME,
            Step::Done => DONE,
            Step::Current => 1.0,
        }
    }
}

/// The pips' height, and the square their shapes are drawn in.
pub const PIP: u16 = 10;
/// U+E628: the round pip still to come. `FIRST_PIP + 3 pip + step`, to
/// U+E62D, after the skulls' pictures.
pub const FIRST_PIP: u16 = FIRST + COUNT;
/// The pictures a pip has, one a [`Step`].
pub const PIP_STEPS: u16 = 3;
/// How many pip pictures: 6.
pub const PIPS: u16 = 2 * PIP_STEPS;
/// A done pip's strength and one still to come's, of 1: alpha 8 and 11
/// of 15. The thin shape is given more than the filled one, and still
/// reads as the fainter.
pub const DONE: f32 = 8.0 / 15.0;
pub const TO_COME: f32 = 11.0 / 15.0;

/// The round pip's ring (its radius, and half its width), its disc when
/// done and its disc when on, in glyph units of five pixels.
const RING: f32 = 0.5;
const RING_HALF: f32 = 0.1;
const DISC: f32 = 0.6;
const DISC_ON: f32 = 0.76;
/// The wave pip's line, leaning 0.4 of the box to the right, and half its
/// width as a slash, as a bar when done and as a bar when on.
const BAR: strokes::Stroke = strokes::l(-0.2, -0.5, 0.2, 0.5);
const SLASH_HALF: f32 = 0.1;
const BAR_HALF: f32 = 0.25;
const BAR_HALF_ON: f32 = 0.3;

impl Pip {
    pub const ALL: [Pip; 2] = [Pip::Round, Pip::Wave];

    /// The picture's width: the shape and a clear pixel each side.
    pub const fn width(self) -> u16 {
        match self {
            Pip::Round => 10,
            Pip::Wave => 8,
        }
    }

    /// The code unit of the pip's picture at `step`.
    pub const fn unit(self, step: Step) -> u16 {
        FIRST_PIP + self as u16 * PIP_STEPS + step as u16
    }

    /// The pip and step a code unit draws, if it is a pip's.
    pub fn parts(unit: u16) -> Option<(Pip, Step)> {
        let n = unit.checked_sub(FIRST_PIP).filter(|n| *n < PIPS)?;
        let step = Step::from_code((n % PIP_STEPS) as u8)?;
        Some((Pip::ALL[usize::from(n / PIP_STEPS)], step))
    }

    /// The signed distance from `p` to the pip's shape at `step`.
    fn distance(self, step: Step, p: [f32; 2]) -> f32 {
        match self {
            Pip::Round => {
                let r = p[0].hypot(p[1]);
                match step {
                    Step::ToCome => (r - RING).abs() - RING_HALF,
                    Step::Done => r - DISC,
                    Step::Current => r - DISC_ON,
                }
            }
            Pip::Wave => {
                let from_line = BAR.signed_distance(p) + strokes::HALF_WIDTH;
                from_line
                    - match step {
                        Step::ToCome => SLASH_HALF,
                        Step::Done => BAR_HALF,
                        Step::Current => BAR_HALF_ON,
                    }
            }
        }
    }

    /// The pip's picture at `step` in white, [`Pip::width`] by [`PIP`]
    /// pixels, ARGB4444.
    pub fn draw(self, step: Step) -> Vec<u16> {
        let level = step.level();
        coverage(self.width(), PIP, f32::from(PIP) / 2.0, |p| self.distance(step, p))
            .into_iter()
            .map(|c| pixel(c * level))
            .collect()
    }
}

/// The lives' mark's size, wide and tall: a capital's height in the HUD
/// font.
pub const LIFE: u16 = 12;
/// U+E62E: the mark with no lives left, hollow; the next unit, U+E62F, is
/// the mark with lives, filled. After the pips' pictures.
pub const FIRST_LIFE: u16 = FIRST_PIP + PIPS;
/// How many pictures the mark has: 2.
pub const LIVES: u16 = 2;

/// The mark's head (its centre and radius), its shoulders (a disc's
/// centre and radius, kept above the centre's height) and half the hollow
/// mark's line, in glyph units of six pixels.
const HEAD: [f32; 2] = [0.0, 0.48];
const HEAD_R: f32 = 0.3;
const BODY: [f32; 2] = [0.0, -0.75];
const BODY_R: f32 = 0.72;
const OUTLINE: f32 = 0.09;

/// The code unit of the lives' mark: with lives `left`, or with none.
pub const fn life_unit(left: bool) -> u16 {
    FIRST_LIFE + left as u16
}

/// Whether a code unit is the lives' mark, and which: `Some(true)` with
/// lives left.
pub fn life_parts(unit: u16) -> Option<bool> {
    let n = unit.checked_sub(FIRST_LIFE).filter(|n| *n < LIVES)?;
    Some(n == 1)
}

/// The signed distance from `p` to the mark: a head over the upper half
/// of a disc.
fn bust(p: [f32; 2]) -> f32 {
    let head = (p[0] - HEAD[0]).hypot(p[1] - HEAD[1]) - HEAD_R;
    let dome = (p[0] - BODY[0]).hypot(p[1] - BODY[1]) - BODY_R;
    head.min(dome.max(BODY[1] - p[1]))
}

/// The lives' mark in white, [`LIFE`] pixels square, ARGB4444: filled
/// with lives `left`, its outline with none.
pub fn draw_life(left: bool) -> Vec<u16> {
    coverage(LIFE, LIFE, f32::from(LIFE) / 2.0, |p| {
        let d = bust(p);
        if left { d } else { (d + OUTLINE).abs() - OUTLINE }
    })
    .into_iter()
    .map(pixel)
    .collect()
}

/// Every picture's code unit, in order: the skulls', the pips', the
/// lives' mark's.
pub fn units() -> std::ops::Range<u16> {
    FIRST..FIRST_LIFE + LIVES
}

/// The picture code unit `unit` draws ([`draw`], [`Pip::draw`],
/// [`draw_life`]); `None` for a unit that is not one of these.
pub fn picture(unit: u16) -> Option<Picture> {
    if let Some(slot) = parts(unit) {
        return Some(Picture {
            width: PICTURE,
            height: PICTURE,
            pixels: draw(slot),
        });
    }
    if let Some((pip, step)) = Pip::parts(unit) {
        return Some(Picture {
            width: pip.width(),
            height: PIP,
            pixels: pip.draw(step),
        });
    }
    let left = life_parts(unit)?;
    Some(Picture {
        width: LIFE,
        height: LIFE,
        pixels: draw_life(left),
    })
}

/// The pictures `font` lacks, each with its top-left corner at the text's
/// point: no offset across, and as far above the baseline as the font's
/// ascent.
pub fn replacements(font: &Font<'_>) -> Vec<Replacement> {
    units()
        .filter(|unit| !ring::has_glyph(font, *unit))
        .filter_map(|unit| picture(unit).map(|p| (unit, p)))
        .map(|(unit, p)| Replacement {
            unit,
            width: p.width,
            height: p.height,
            advance: p.width as i16,
            x_offset: 0,
            y_offset: Some(font.header.ascent),
            pixels: p.pixels,
        })
        .collect()
}

/// The font file `data` with the pictures it lacks added; `None` when it
/// is not a font, has them all, or the patch fails. For tools that read
/// the disc's fonts as the game's font rewrite serves them.
pub fn patch(data: &[u8]) -> Option<Vec<u8>> {
    let add = replacements(&Font::parse(data).ok()?);
    if add.is_empty() {
        return None;
    }
    crate::patch::apply(data, &add).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pixel's alpha, 0 to 15.
    fn alpha(p: u16) -> u16 {
        p >> 12
    }

    /// The three runs follow one another from [`FIRST`], each unit reads
    /// back, and every unit has a picture.
    #[test]
    fn the_units_are_three_runs() {
        assert_eq!(FIRST, 0xe620);
        assert_eq!(parts(FIRST), Some(None));
        assert_eq!(unit(0), 0xe621);
        assert_eq!(unit(SLOTS - 1), 0xe627);
        for s in 0..SLOTS {
            assert_eq!(parts(unit(s)), Some(Some(s)));
        }
        assert_eq!(parts(FIRST - 1), None);
        assert_eq!(parts(FIRST + COUNT), None);
        assert_eq!(Pip::Round.unit(Step::ToCome), 0xe628);
        assert_eq!(Pip::Wave.unit(Step::Current), 0xe62d);
        assert_eq!(Pip::parts(FIRST_PIP - 1), None);
        assert_eq!(Pip::parts(FIRST_PIP + PIPS), None);
        for pip in Pip::ALL {
            for step in Step::ALL {
                assert_eq!(Pip::parts(pip.unit(step)), Some((pip, step)));
                assert_eq!(Step::from_code(step as u8), Some(step));
            }
        }
        assert_eq!(Step::from_code(3), None);
        assert_eq!((life_unit(false), life_unit(true)), (0xe62e, 0xe62f));
        assert_eq!(life_parts(life_unit(true)), Some(true));
        assert_eq!(life_parts(life_unit(false)), Some(false));
        assert_eq!(life_parts(FIRST_LIFE + LIVES), None);
        assert_eq!(units().len(), usize::from(COUNT + PIPS + LIVES));
        for unit in units() {
            assert!(picture(unit).is_some(), "U+{unit:04X}");
        }
        assert!(picture(units().end).is_none());
        // Clear of the ring's units.
        assert!(FIRST > ring::FIRST + ring::COUNT);
    }

    /// The plate is a rounded square a pixel inside the picture: a clear
    /// edge, a rim, a fainter fill, and no corner.
    #[test]
    fn the_plate_is_a_rimmed_square_inside_a_clear_edge() {
        let n = usize::from(PICTURE);
        let plate = draw(None);
        assert_eq!(plate.len(), n * n);
        let at = |row: usize, col: usize| alpha(plate[row * n + col]);
        for k in 0..n {
            for (row, col) in [(0, k), (n - 1, k), (k, 0), (k, n - 1)] {
                assert_eq!(at(row, col), 0, "the edge at {row}, {col}");
            }
        }
        let mid = n / 2;
        for (row, col) in [(mid, 1), (mid, n - 2), (1, mid), (n - 2, mid)] {
            assert_eq!(at(row, col), 8, "the rim at {row}, {col}");
        }
        for (row, col) in [(mid, mid), (mid, 2), (2, mid), (n - 3, mid), (mid, n - 3)] {
            assert_eq!(at(row, col), 4, "the fill at {row}, {col}");
        }
        // The plate's own corners are rounded off.
        for (row, col) in [(1, 1), (1, n - 2), (n - 2, 1), (n - 2, n - 2)] {
            assert!(at(row, col) < 4, "the corner at {row}, {col}");
        }
        for p in &plate {
            assert_eq!(p & 0x0fff, 0x0fff);
        }
    }

    /// A slot's picture is its skull's strokes lit on the plate: never
    /// under the plate's own strength, bright where a stroke runs, clear
    /// of the rim, and no two slots alike.
    #[test]
    fn a_skull_is_its_strokes_lit_on_the_plate() {
        let n = usize::from(PICTURE);
        let plate = draw(None);
        for slot in 0..SLOTS {
            let on = draw(Some(slot));
            assert_eq!(on.len(), n * n);
            let mut lit = 0;
            for (i, (p, back)) in on.iter().zip(&plate).enumerate() {
                assert_eq!(p & 0x0fff, 0x0fff);
                assert!(alpha(*p) >= alpha(*back), "slot {slot} texel {i}");
                if alpha(*p) > alpha(*back) {
                    lit += 1;
                    // A stroke stays inside the rim.
                    let (row, col) = (i / n, i % n);
                    assert!((2..n - 2).contains(&row) && (2..n - 2).contains(&col), "slot {slot} texel {i}");
                }
            }
            assert!(lit >= 12, "slot {slot} has {lit} lit texels");
            let brightest = on.iter().map(|p| alpha(*p)).max().unwrap_or(0);
            assert!(brightest >= 11, "slot {slot} is lit to {brightest}");
            let p = picture(unit(slot)).unwrap();
            assert_eq!((p.width, p.height, p.pixels), (PICTURE, PICTURE, on));
        }
        for a in 0..SLOTS {
            for b in a + 1..SLOTS {
                assert_ne!(draw(Some(a)), draw(Some(b)), "slots {a} and {b}");
            }
        }
        let bare = picture(FIRST).unwrap();
        assert_eq!((bare.width, bare.height, bare.pixels), (PICTURE, PICTURE, plate));
    }

    /// How many texels a side the clear spaces are looked for in.
    const FINE: usize = 256;

    /// The clear spaces `skull`'s strokes close off: each one's texels, as
    /// indices into a [`FINE`] square, row 0 at the top. Slivers under 64
    /// texels, where two strokes only just meet, are left out.
    fn holes(skull: usize) -> Vec<Vec<usize>> {
        let field = strokes::distance_field(strokes::glyph(skull).unwrap(), FINE as u32);
        let mut seen: Vec<bool> = field.iter().map(|d| *d < 0.0).collect();
        let mut out = Vec::new();
        while let Some(start) = seen.iter().position(|s| !s) {
            seen[start] = true;
            let (mut space, mut next, mut open) = (vec![start], 0, false);
            while let Some(&at) = space.get(next) {
                next += 1;
                let (row, col) = (at / FINE, at % FINE);
                if row == 0 || col == 0 || row == FINE - 1 || col == FINE - 1 {
                    open = true;
                    continue;
                }
                for to in [at - 1, at + 1, at - FINE, at + FINE] {
                    if !std::mem::replace(&mut seen[to], true) {
                        space.push(to);
                    }
                }
            }
            if !open && space.len() >= 64 {
                out.push(space);
            }
        }
        out
    }

    /// Every skull's glyph, not only the slots' seven, still reads at the
    /// HUD's 20 pixels: enough ink and not too much, every space it closes
    /// off with a pixel more clear than not, and no two alike.
    #[test]
    fn every_glyph_reads_at_twenty_pixels() {
        let n = usize::from(PICTURE);
        let marks: Vec<Vec<f32>> = (0..strokes::TOTAL).map(mark).collect();
        for (skull, m) in marks.iter().enumerate() {
            let inked = m.iter().filter(|c| **c > 0.5).count();
            assert!((36..=100).contains(&inked), "skull {skull} inks {inked} pixels");
            for hole in holes(skull) {
                // The glyph's box is centred on the picture, half the
                // plate less the inset each way.
                let scale = 2.0 * (f32::from(PLATE) / 2.0 - INSET) / FINE as f32;
                let to = |t: usize| ((t as f32 + 0.5 - FINE as f32 / 2.0) * scale + n as f32 / 2.0) as usize;
                let clearest = hole
                    .iter()
                    .map(|t| m[to(t / FINE) * n + to(t % FINE)])
                    .fold(1.0, f32::min);
                assert!(clearest < 0.5, "skull {skull}: a space has closed up ({clearest})");
            }
            for (other, o) in marks.iter().enumerate().skip(skull + 1) {
                let differ = m.iter().zip(o).filter(|(a, b)| (*a - *b).abs() > 0.5).count();
                assert!(differ >= 20, "skulls {skull} and {other} look alike ({differ})");
            }
        }
        assert!(mark(strokes::TOTAL).iter().all(|c| *c == 0.0));
    }

    /// A pip is its width by [`PIP`] with clear first and last columns and
    /// rows; the one that is on is lit fully at its centre and has the
    /// most ink, a done one is filled at part strength, one to come is
    /// hollow or thin.
    #[test]
    fn a_pip_is_to_come_done_or_on() {
        let h = usize::from(PIP);
        for pip in Pip::ALL {
            let w = usize::from(pip.width());
            let ink = |p: &[u16]| p.iter().map(|p| u32::from(alpha(*p))).sum::<u32>();
            let [to_come, done, on] = Step::ALL.map(|s| pip.draw(s));
            for (step, p) in Step::ALL.into_iter().zip([&to_come, &done, &on]) {
                assert_eq!(p.len(), w * h, "{pip:?} {step:?}");
                for k in 0..w {
                    assert_eq!(alpha(p[k]), 0, "{pip:?} {step:?}: the top row");
                    assert_eq!(alpha(p[(h - 1) * w + k]), 0, "{pip:?} {step:?}: the bottom row");
                }
                for k in 0..h {
                    assert_eq!(alpha(p[k * w]), 0, "{pip:?} {step:?}: the first column");
                    assert_eq!(alpha(p[k * w + w - 1]), 0, "{pip:?} {step:?}: the last column");
                }
                let shown = picture(pip.unit(step)).unwrap();
                assert_eq!((shown.width, shown.height), (pip.width(), PIP));
                assert_eq!(&shown.pixels, p);
            }
            let centre = (h / 2) * w + w / 2;
            assert_eq!(alpha(on[centre]), 15, "{pip:?}");
            assert_eq!(alpha(done[centre]), 8, "{pip:?}");
            assert!(on.iter().all(|p| alpha(*p) <= 15));
            assert!(done.iter().all(|p| alpha(*p) <= 8), "{pip:?}");
            assert!(to_come.iter().all(|p| alpha(*p) <= 11), "{pip:?}");
            assert!(ink(&on) > ink(&done) && ink(&done) > ink(&to_come), "{pip:?}");
        }
        // A round still to come is hollow at its centre.
        let ring = Pip::Round.draw(Step::ToCome);
        let (w, h) = (usize::from(Pip::Round.width()), usize::from(PIP));
        assert_eq!(alpha(ring[(h / 2) * w + w / 2]), 0);
        // The wave's bar leans right: its upper rows' ink is right of its
        // lower rows'.
        let bar = Pip::Wave.draw(Step::Current);
        let (w, h) = (usize::from(Pip::Wave.width()), usize::from(PIP));
        let middle = |row: usize| {
            let lit: Vec<usize> = (0..w).filter(|c| alpha(bar[row * w + c]) >= 8).collect();
            assert!(!lit.is_empty(), "row {row}");
            lit.iter().sum::<usize>() as f32 / lit.len() as f32
        };
        assert!(middle(2) > middle(h - 3), "{} {}", middle(2), middle(h - 3));
    }

    /// The lives' mark is a head over shoulders with a clear edge, filled
    /// with lives left and its outline with none.
    #[test]
    fn the_lives_mark_is_filled_or_hollow() {
        let n = usize::from(LIFE);
        let (full, hollow) = (draw_life(true), draw_life(false));
        assert_eq!((full.len(), hollow.len()), (n * n, n * n));
        for k in 0..n {
            for t in [k, (n - 1) * n + k, k * n, k * n + n - 1] {
                assert_eq!((alpha(full[t]), alpha(hollow[t])), (0, 0), "the edge at {t}");
            }
        }
        let ink = |p: &[u16]| p.iter().map(|p| u32::from(alpha(*p))).sum::<u32>();
        assert!(ink(&full) > ink(&hollow) && ink(&hollow) > 0);
        // The head's middle and the shoulders' are filled, and hollow
        // without lives; between the two the mark is clear.
        let at = |p: &[u16], row: usize, col: usize| alpha(p[row * n + col]);
        assert_eq!(at(&full, 3, n / 2), 15, "the head");
        assert_eq!(at(&full, n - 4, n / 2), 15, "the shoulders");
        assert!(at(&hollow, n - 4, n / 2) < 8, "the shoulders, hollow");
        assert_eq!(at(&full, 5, 1), 0, "beside the head");
        let p = picture(life_unit(true)).unwrap();
        assert_eq!((p.width, p.height, p.pixels), (LIFE, LIFE, full));
    }
}
