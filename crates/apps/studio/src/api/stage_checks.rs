//! The content stage's checks (docs/apps/studio/content-stage.md, "The agent
//! flow", the checks table; "Determinism and references") and the game
//! half of `stage.run`: shoot each bay, meter each cue, run the checks on
//! the pictures and levels, and answer one report.
//!
//! Each check is a pure function from pictures, levels or costs to a
//! [`Verdict`], so tests run it on invented images and levels. [`run`]
//! calls the game through [`Link`] (`play::testing::StageGame` in tests).
//! [`check`] is the stage as a `check.run` source (`api/checks.rs`): the
//! failed checks of the last `stage.run`, or why the stage is skipped.
//!
//! The references are local and keyed by the stage key and the tier:
//! accepted shots under [`golden_dir`], the empty stage's shots under
//! [`empty_dir`]. None goes in Git.

use std::path::{Path, PathBuf};

use content_kit::stage::fits::Fit;
use serde_json::{Value, json};

use super::checks::{Finding, Severity};
use crate::App;
use crate::app::subject::STAGE_BAY;
#[cfg(test)]
use crate::play::stage::LIGHTINGS;
use crate::play::stage::{self as play, Link, Plan};

/// The `first` shot: the player's own view with the HUD.
pub const FIRST: &str = play::FIRST_SHOT;

/// Two pixels differ when a channel differs by more than this.
pub const DIFF: u8 = 24;
/// `visible`: the least share of pixels that differ from the empty stage.
pub const VISIBLE_MIN: f64 = 0.001;
/// `lit`: the mean luminance band over the subject's pixels.
pub const LIT_MEAN: std::ops::RangeInclusive<f64> = 0.08..=0.92;
/// `lit`: the most of those pixels that may be black.
pub const LIT_DARK_MAX: f64 = 0.5;
/// `first-person`: the share that is "mostly black" or "mostly one colour".
pub const FIRST_MOSTLY: f64 = 0.9;
/// `not-clipped`: the most of the subject's pixels at full white.
pub const WHITE_MAX: f64 = 0.05;
/// `golden`: the most pixels that may differ from the reference.
pub const GOLDEN_MAX: f64 = 0.01;
/// `golden` compares a channel within this.
pub const GOLDEN_DIFF: u8 = 8;
/// `agrees`: the farthest the mean colours may be apart (0 to 1 a channel).
#[cfg(test)]
pub const AGREES_COLOUR: f64 = 0.2;
/// `agrees`: the least silhouette overlap (intersection over union).
#[cfg(test)]
pub const AGREES_OVERLAP: f64 = 0.5;
/// `scale`: the largest relative error of the bounds on any axis.
#[cfg(test)]
pub const SCALE_BAR: f32 = 0.1;
/// Fewer subject pixels than this and `lit` reads the whole frame.
const MIN_SUBJECT: usize = 64;
/// A pixel is black under this luminance.
const BLACK: f64 = 0.04;
/// A pixel is at full white when every channel is at least this.
const WHITE: u8 = 250;

/// An RGBA8 picture, rows top first.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// A picture of one colour.
    pub fn filled(w: u32, h: u32, colour: [u8; 4]) -> Self {
        let rgba = colour.repeat((w * h) as usize);
        Self { w, h, rgba }
    }

    /// Paint the rectangle `[x0, x1) x [y0, y1)` with `colour`.
    pub fn paint(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, colour: [u8; 4]) {
        for y in y0..y1.min(self.h) {
            for x in x0..x1.min(self.w) {
                let i = ((y * self.w + x) * 4) as usize;
                self.rgba[i..i + 4].copy_from_slice(&colour);
            }
        }
    }

    pub fn pixels(&self) -> usize {
        (self.w * self.h) as usize
    }

    fn px(&self, i: usize) -> &[u8] {
        &self.rgba[i * 4..i * 4 + 4]
    }

    /// Read a PNG of any 8-bit colour type as RGBA.
    pub fn read(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| format!("{}: too large to read", path.display()))?;
        let mut buf = vec![0; size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let bytes = &buf[..info.buffer_size()];
        let channels = match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => {
                return Err(format!("{}: an indexed PNG left unexpanded", path.display()));
            }
        };
        let mut rgba = Vec::with_capacity((info.width * info.height * 4) as usize);
        for px in bytes.chunks_exact(channels) {
            match channels {
                1 => rgba.extend_from_slice(&[px[0], px[0], px[0], 255]),
                2 => rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]),
                3 => rgba.extend_from_slice(&[px[0], px[1], px[2], 255]),
                _ => rgba.extend_from_slice(px),
            }
        }
        Ok(Self {
            w: info.width,
            h: info.height,
            rgba,
        })
    }

    /// Write as an RGBA PNG.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| at(&e))?;
        }
        let file = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| at(&e))?);
        let mut enc = png::Encoder::new(file, self.w, self.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| at(&e))?;
        writer.write_image_data(&self.rgba).map_err(|e| at(&e))
    }
}

fn luma(px: &[u8]) -> f64 {
    (0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])) / 255.0
}

fn same_size(a: &Picture, b: &Picture) -> Result<(), String> {
    if (a.w, a.h) == (b.w, b.h) {
        Ok(())
    } else {
        Err(format!("the pictures differ in size ({}x{} and {}x{})", a.w, a.h, b.w, b.h))
    }
}

/// Which pixels of `a` differ from `b` by more than `by` in a channel.
pub fn differs(a: &Picture, b: &Picture, by: u8) -> Result<Vec<bool>, String> {
    same_size(a, b)?;
    Ok((0..a.pixels())
        .map(|i| a.px(i)[..3].iter().zip(&b.px(i)[..3]).any(|(x, y)| x.abs_diff(*y) > by))
        .collect())
}

fn share(mask: &[bool]) -> f64 {
    if mask.is_empty() {
        return 0.0;
    }
    mask.iter().filter(|m| **m).count() as f64 / mask.len() as f64
}

/// What the checks read of a picture, over the pixels of `mask` (every
/// pixel when `None`).
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub pixels: usize,
    pub mean_luma: f64,
    /// The share that is black.
    pub dark: f64,
    /// The share at full white.
    pub white: f64,
    /// The share of the commonest colour (4 bits a channel).
    pub one_colour: f64,
}

pub fn stats(p: &Picture, mask: Option<&[bool]>) -> Stats {
    let mut n = 0usize;
    let mut sum = 0.0;
    let mut dark = 0usize;
    let mut white = 0usize;
    let mut bins = vec![0usize; 4096];
    for i in 0..p.pixels() {
        if mask.is_some_and(|m| !m[i]) {
            continue;
        }
        let px = p.px(i);
        let l = luma(px);
        n += 1;
        sum += l;
        dark += usize::from(l < BLACK);
        white += usize::from(px[..3].iter().all(|c| *c >= WHITE));
        let bin = (usize::from(px[0] >> 4) << 8) | (usize::from(px[1] >> 4) << 4) | usize::from(px[2] >> 4);
        bins[bin] += 1;
    }
    let of = |k: usize| if n == 0 { 0.0 } else { k as f64 / n as f64 };
    Stats {
        pixels: n,
        mean_luma: if n == 0 { 0.0 } else { sum / n as f64 },
        dark: of(dark),
        white: of(white),
        one_colour: of(bins.into_iter().max().unwrap_or(0)),
    }
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// One check's result: `stage.run`'s `checks` rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub name: &'static str,
    pub ok: bool,
    pub value: Value,
    /// The bar, in words.
    pub bar: String,
    /// The shot (`<bay>-<shot>-<lighting>`) or cue that set the value.
    pub shot: Option<String>,
    /// How many shots or cues it read, and how many failed.
    pub over: usize,
    pub failed: usize,
    /// It informs and does not fail the run.
    pub advisory: bool,
}

impl Verdict {
    fn new(name: &'static str, ok: bool, value: Value, bar: impl Into<String>) -> Self {
        Self {
            name,
            ok,
            value,
            bar: bar.into(),
            shot: None,
            over: 1,
            failed: usize::from(!ok),
            advisory: false,
        }
    }

    fn of(mut self, shot: &str) -> Self {
        self.shot = Some(shot.to_owned());
        self
    }

    pub fn json(&self) -> Value {
        let mut v = json!({
            "name": self.name,
            "ok": self.ok,
            "value": self.value,
            "bar": self.bar,
            "over": self.over,
            "failed": self.failed,
        });
        if let Some(s) = &self.shot {
            v["shot"] = json!(s);
        }
        if self.advisory {
            v["advisory"] = json!(true);
        }
        v
    }
}

/// One verdict for a check read over many shots: the first that failed
/// (else the first), with the counts.
pub fn worst(rows: Vec<Verdict>) -> Option<Verdict> {
    let over = rows.len();
    let failed = rows.iter().filter(|v| !v.ok).count();
    let pick = rows.iter().position(|v| !v.ok).unwrap_or(0);
    let mut v = rows.into_iter().nth(pick)?;
    v.over = over;
    v.failed = failed;
    v.ok = failed == 0;
    Some(v)
}

/// `visible`: the share of pixels that differ from the empty stage's shot.
pub fn visible(shot: &Picture, empty: &Picture) -> Result<Verdict, String> {
    let s = share(&differs(shot, empty, DIFF)?);
    Ok(Verdict::new(
        "visible",
        s >= VISIBLE_MIN,
        json!({"differs": round(s)}),
        format!("at least {VISIBLE_MIN} of the pixels differ from the empty stage's"),
    ))
}

/// The pixels `lit` and `not-clipped` read: those that differ from the
/// empty stage's shot, or the whole frame with no empty shot or too few.
fn subject(shot: &Picture, empty: Option<&Picture>) -> (Option<Vec<bool>>, &'static str) {
    match empty.map(|e| differs(shot, e, DIFF)) {
        Some(Ok(mask)) if mask.iter().filter(|m| **m).count() >= MIN_SUBJECT => (Some(mask), "subject"),
        _ => (None, "frame"),
    }
}

/// `lit`: the subject's mean luminance is in [`LIT_MEAN`] and at most
/// [`LIT_DARK_MAX`] of it is black.
pub fn lit(shot: &Picture, empty: Option<&Picture>) -> Verdict {
    let (mask, over) = subject(shot, empty);
    let s = stats(shot, mask.as_deref());
    Verdict::new(
        "lit",
        LIT_MEAN.contains(&s.mean_luma) && s.dark <= LIT_DARK_MAX,
        json!({"mean_luma": round(s.mean_luma), "dark": round(s.dark), "over": over}),
        format!(
            "mean luminance {}..{}, at most {LIT_DARK_MAX} black",
            LIT_MEAN.start(),
            LIT_MEAN.end()
        ),
    )
}

/// `not-clipped`: at most [`WHITE_MAX`] of the subject is at full white.
pub fn not_clipped(shot: &Picture, empty: Option<&Picture>) -> Verdict {
    let (mask, over) = subject(shot, empty);
    let s = stats(shot, mask.as_deref());
    Verdict::new(
        "not-clipped",
        s.white <= WHITE_MAX,
        json!({"white": round(s.white), "over": over}),
        format!("at most {WHITE_MAX} at full white"),
    )
}

/// `first-person`: the player's view is neither mostly black nor mostly
/// one colour.
pub fn first_person(shot: &Picture) -> Verdict {
    let s = stats(shot, None);
    Verdict::new(
        "first-person",
        s.dark < FIRST_MOSTLY && s.one_colour < FIRST_MOSTLY,
        json!({"dark": round(s.dark), "one_colour": round(s.one_colour)}),
        format!("under {FIRST_MOSTLY} black and under {FIRST_MOSTLY} one colour"),
    )
}

/// `golden`: at most [`GOLDEN_MAX`] of the pixels differ from the accepted
/// reference.
pub fn golden(shot: &Picture, reference: &Picture) -> Result<Verdict, String> {
    let s = share(&differs(shot, reference, GOLDEN_DIFF)?);
    Ok(Verdict::new(
        "golden",
        s <= GOLDEN_MAX,
        json!({"differs": round(s)}),
        format!("at most {GOLDEN_MAX} of the pixels differ from the reference"),
    ))
}

/// The pixels of `p` that differ from its top-left pixel: the silhouette
/// over a plain background.
#[cfg(test)]
fn silhouette(p: &Picture) -> Vec<bool> {
    let bg = p.px(0).to_vec();
    (0..p.pixels())
        .map(|i| p.px(i)[..3].iter().zip(&bg[..3]).any(|(x, y)| x.abs_diff(*y) > DIFF))
        .collect()
}

#[cfg(test)]
fn mean_colour(p: &Picture, mask: &[bool]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for (i, on) in mask.iter().enumerate() {
        if *on {
            for (c, s) in sum.iter_mut().enumerate() {
                *s += f64::from(p.px(i)[c]) / 255.0;
            }
            n += 1.0;
        }
    }
    if n > 0.0 {
        sum.map(|s| s / n)
    } else {
        sum
    }
}

/// `agrees`: Studio's render (`model.render`) and the game's shot from the
/// same camera, each over a plain background, overlap in silhouette and
/// are near in mean colour. Loose on purpose.
#[cfg(test)]
pub fn agrees(game: &Picture, studio: &Picture) -> Result<Verdict, String> {
    same_size(game, studio)?;
    let (a, b) = (silhouette(game), silhouette(studio));
    let both = a.iter().zip(&b).filter(|(x, y)| **x && **y).count();
    let either = a.iter().zip(&b).filter(|(x, y)| **x || **y).count();
    let overlap = if either == 0 { 1.0 } else { both as f64 / either as f64 };
    let (ca, cb) = (mean_colour(game, &a), mean_colour(studio, &b));
    let apart = ca.iter().zip(&cb).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
    Ok(Verdict::new(
        "agrees",
        overlap >= AGREES_OVERLAP && apart <= AGREES_COLOUR,
        json!({"overlap": round(overlap), "colour_apart": round(apart)}),
        format!("silhouettes overlap at least {AGREES_OVERLAP}, mean colours within {AGREES_COLOUR}"),
    ))
}

/// `spawned`: the item's object is in the world on its pad and, for a
/// weapon, the player holds it.
pub fn spawned(in_world: bool, held: Option<bool>) -> Verdict {
    Verdict::new(
        "spawned",
        in_world && held != Some(false),
        json!({"in_world": in_world, "held": held}),
        "the object is on its pad; a weapon is held",
    )
}

/// `scale`: the object's bounds against the size the kit declares, each
/// axis within [`SCALE_BAR`] of it.
#[cfg(test)]
pub fn scale(declared: [f32; 3], bounds: [f32; 3]) -> Verdict {
    let error = declared
        .iter()
        .zip(&bounds)
        .map(|(d, b)| if *d > 0.0 { (b - d).abs() / d } else { b.abs() })
        .fold(0.0f32, f32::max);
    Verdict::new(
        "scale",
        error <= SCALE_BAR,
        json!({"declared": declared, "bounds": bounds, "error": round(f64::from(error))}),
        format!("each axis within {SCALE_BAR} of the declared size"),
    )
}

/// A cue's level through the game's mixer (`audio.meter`).
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub cue: String,
    /// The distance from the listener, units; `None` for a host cue the
    /// mixer plays unplaced.
    pub at: Option<f64>,
    pub peak_db: f64,
    pub rms_db: f64,
    pub lufs: f64,
    pub clipped: u64,
}

impl Level {
    /// The level in an `audio.meter` answer.
    pub fn from_meter(cue: &str, at: Option<f64>, v: &Value) -> Result<Self, String> {
        let db = |k: &str| v[k].as_f64().ok_or_else(|| format!("audio.meter answered no {k}"));
        Ok(Self {
            cue: cue.to_owned(),
            at,
            peak_db: db("peak_dbfs")?,
            rms_db: db("rms_dbfs")?,
            lufs: db("lufs")?,
            clipped: v["clipped"].as_u64().unwrap_or(0),
        })
    }

    pub fn json(&self) -> Value {
        json!({
            "cue": self.cue, "at": self.at, "peak_db": self.peak_db,
            "rms_db": self.rms_db, "lufs": self.lufs, "clipped": self.clipped,
        })
    }
}

/// The loudness reference `loud` measures against: a loudness and a band
/// in dB about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub lufs: f64,
    /// How far above the reference a level may be, dB.
    pub above: f64,
    /// How far below.
    pub below: f64,
    /// Where it came from: `measured` (a kept file) or `stand-in`.
    pub source: String,
}

impl Reference {
    /// Until the base's own sounds can be metered (the game plays host
    /// cues only), a stand-in: a game sound effect's typical loudness.
    pub fn stand_in() -> Self {
        Self {
            lufs: -20.0,
            above: 6.0,
            below: 18.0,
            source: "stand-in".into(),
        }
    }

    /// The reference kept at `path` (`{lufs, above?, below?}`), or `None`.
    pub fn read(path: &Path) -> Option<Self> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let base = Self::stand_in();
        Some(Self {
            lufs: v["lufs"].as_f64()?,
            above: v["above"].as_f64().unwrap_or(base.above),
            below: v["below"].as_f64().unwrap_or(base.below),
            source: "measured".into(),
        })
    }

    pub fn json(&self) -> Value {
        json!({"lufs": self.lufs, "above": self.above, "below": self.below, "source": self.source})
    }
}

/// `loud`: the cue's loudness is within the band about the reference and
/// no sample is clipped.
pub fn loud(level: &Level, r: &Reference) -> Verdict {
    let low = r.lufs - r.below;
    let high = r.lufs + r.above;
    Verdict::new(
        "loud",
        (low..=high).contains(&level.lufs) && level.clipped == 0,
        json!({"lufs": level.lufs, "peak_db": level.peak_db, "clipped": level.clipped}),
        format!("{low}..{high} LUFS ({} {:+} / {:+} dB), nothing clipped", r.lufs, r.above, -r.below),
    )
    .of(&level.cue)
}

/// `fits`: every multiplayer map has room for the content's tag memory.
pub fn fits(rows: &[Fit]) -> Verdict {
    let tightest = rows.first();
    Verdict::new(
        "fits",
        content_kit::stage::fits::all_fit(rows),
        json!({
            "maps": rows.len(),
            "failed": rows.iter().filter(|r| !r.ok).count(),
            "tightest": tightest.map(|r| json!({"map": r.map, "left": r.left})),
        }),
        "the content's tag memory fits every multiplayer map on the disc",
    )
}

/// The tier references are kept for: the own game's module (`H2_TIER`),
/// clang's by default as `h2 play`'s.
pub fn tier() -> &'static str {
    match std::env::var("H2_TIER").as_deref() {
        Ok("fast") => "fast",
        _ => "clang",
    }
}

/// Where the accepted shots of `content` are kept for one stage key and
/// tier: `<data>/stage/goldens/<content>/<key>/<tier>/`.
pub fn golden_dir(data: &Path, content: &str, key: &str, tier: &str) -> PathBuf {
    data.join("stage").join("goldens").join(content).join(key).join(tier)
}

/// Where the empty stage's shots are kept for one stage version and tier:
/// `<cache>/stage/empty/v<version>/<tier>/`, with `empty.json` (the key
/// and the tag memory of the build they were shot on).
pub fn empty_dir(cache: &Path, version: u32, tier: &str) -> PathBuf {
    cache.join("stage").join("empty").join(format!("v{version}")).join(tier)
}

/// The references `golden` compares with.
#[derive(Clone, Debug, PartialEq)]
pub enum Goldens {
    /// None accepted for the content.
    None,
    /// Accepted for this key and tier, in that directory.
    Here(PathBuf),
    /// Accepted only for other keys or tiers: not compared, and why.
    Stale(String),
}

/// The references of `content` for `key` and `tier`.
pub fn goldens(data: &Path, content: &str, key: &str, tier: &str) -> Goldens {
    let here = golden_dir(data, content, key, tier);
    let has_png = |dir: &Path| {
        std::fs::read_dir(dir).is_ok_and(|rd| {
            rd.flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == "png"))
        })
    };
    if has_png(&here) {
        return Goldens::Here(here);
    }
    let root = data.join("stage").join("goldens").join(content);
    let mut other: Vec<String> = Vec::new();
    for k in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        for t in std::fs::read_dir(k.path()).into_iter().flatten().flatten() {
            if has_png(&t.path()) {
                other.push(format!(
                    "{}/{}",
                    k.file_name().to_string_lossy(),
                    t.file_name().to_string_lossy()
                ));
            }
        }
    }
    if other.is_empty() {
        return Goldens::None;
    }
    other.sort();
    Goldens::Stale(format!(
        "references for {content} were accepted on other stage keys or tiers ({}), not {key}/{tier}: they are not compared; stage.golden {{accept}} keeps this run's",
        other.join(", ")
    ))
}

/// The empty stage's shots, when the run has some to compare with.
#[derive(Clone, Debug, PartialEq)]
pub enum Empty {
    Here(PathBuf),
    /// None, and why.
    Missing(String),
}

/// What `stage.run`'s game half needs.
#[derive(Clone, Debug)]
pub struct RunPlan {
    /// The bays to shoot; the first is the one the player stands in, and
    /// the only one shot in first person.
    pub bays: Vec<String>,
    /// Where the shots go.
    pub out: PathBuf,
    /// The host cues the content declares.
    pub cues: Vec<String>,
    pub empty: Empty,
    pub goldens: Goldens,
    /// `golden` fails the run (`stage.run {golden: "strict"}`).
    pub strict: bool,
    pub reference: Reference,
    /// The `fits` rows, or why there are none.
    pub fits: Result<Vec<Fit>, String>,
    /// The content `stage.open` stood on the pad (`play::stage::place`);
    /// `spawned` runs over it.
    pub placed: Vec<play::Placed>,
    /// Checks that cannot run here, and why.
    pub skip: Vec<(&'static str, String)>,
}

/// The shot's file stem, `<bay>-<shot>-<lighting>`.
fn stem(shot: &Value) -> Option<String> {
    Path::new(shot["path"].as_str()?)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_owned)
}

/// `stage.run`'s game half: shoot each bay (the first also in first
/// person), meter each cue, and run the checks. The game must be on the
/// stage already (`play::stage::open`).
pub fn run(game: &mut dyn Link, plan: &RunPlan) -> Result<Value, String> {
    let layout = play::layout()?;
    let mut shots = Vec::new();
    for (i, bay) in plan.bays.iter().enumerate() {
        let shot = play::shoot(
            game,
            &Plan {
                bay: bay.clone(),
                cameras: play::cameras(&layout, bay, &[])?,
                out: plan.out.clone(),
                first: i == 0,
            },
        )?;
        shots.extend(shot["shots"].as_array().cloned().unwrap_or_default());
    }

    let mut checks: Vec<Verdict> = Vec::new();
    let mut skipped: Vec<Value> = plan
        .skip
        .iter()
        .map(|(c, why)| json!({"check": c, "why": why}))
        .collect();
    let empty_dir = match &plan.empty {
        Empty::Here(dir) => Some(dir.as_path()),
        Empty::Missing(why) => {
            skipped.push(json!({"check": "visible", "why": why}));
            None
        }
    };
    let (mut seen, mut lit_rows, mut white_rows, mut first_rows, mut gold_rows) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut unreferenced = 0usize;
    for s in &shots {
        let (Some(name), Some(file), Some(path)) = (s["name"].as_str(), stem(s), s["path"].as_str())
        else {
            continue;
        };
        let bay = file.split('-').next().unwrap_or_default();
        let picture = Picture::read(Path::new(path))?;
        if name == FIRST {
            first_rows.push(first_person(&picture).of(&file));
        } else if name == "ground" || name.starts_with("orbit-") {
            let empty = empty_dir
                .map(|d| d.join(format!("{file}.png")))
                .filter(|p| p.is_file())
                .map(|p| Picture::read(&p))
                .transpose()?;
            if let Some(e) = &empty {
                seen.push(visible(&picture, e)?.of(&file));
            }
            if bay == STAGE_BAY {
                lit_rows.push(lit(&picture, empty.as_ref()).of(&file));
                white_rows.push(not_clipped(&picture, empty.as_ref()).of(&file));
            }
        }
        if let Goldens::Here(dir) = &plan.goldens {
            let reference = dir.join(format!("{file}.png"));
            if reference.is_file() {
                gold_rows.push(golden(&picture, &Picture::read(&reference)?)?.of(&file));
            } else {
                unreferenced += 1;
            }
        }
    }
    for (name, rows) in [
        ("visible", seen),
        ("lit", lit_rows),
        ("not-clipped", white_rows),
        ("first-person", first_rows),
    ] {
        match worst(rows) {
            Some(v) => checks.push(v),
            None if name == "visible" && empty_dir.is_none() => {}
            None => skipped.push(json!({"check": name, "why": "no shot of the run reads it"})),
        }
    }

    // The item's object on its pad, and a weapon held, as read when
    // `stage.open` placed it.
    let rows: Vec<Verdict> = plan
        .placed
        .iter()
        .map(|p| spawned(p.in_world, p.held).of(&p.item.name()))
        .collect();
    match worst(rows) {
        Some(v) => checks.push(v),
        None => skipped.push(json!({"check": "spawned", "why": "no content given"})),
    }

    let mut levels = Vec::new();
    let mut loud_rows = Vec::new();
    for cue in &plan.cues {
        let level = Level::from_meter(cue, None, &play::listen(game, cue)?)?;
        loud_rows.push(loud(&level, &plan.reference));
        levels.push(level.json());
    }
    match worst(loud_rows) {
        Some(v) => checks.push(v),
        None => skipped.push(json!({"check": "loud", "why": "the content declares no sound"})),
    }

    let fit_rows = match &plan.fits {
        Ok(rows) => {
            checks.push(fits(rows));
            Some(rows)
        }
        Err(why) => {
            skipped.push(json!({"check": "fits", "why": why}));
            None
        }
    };

    match &plan.goldens {
        Goldens::Here(_) => {
            if let Some(mut v) = worst(gold_rows) {
                v.advisory = !plan.strict;
                v.value["unreferenced"] = json!(unreferenced);
                checks.push(v);
            } else {
                skipped.push(json!({"check": "golden", "why": "no shot of the run has an accepted reference"}));
            }
        }
        Goldens::None => skipped.push(json!({
            "check": "golden",
            "why": "no references accepted for this content: stage.golden {accept} keeps this run's",
        })),
        Goldens::Stale(why) => skipped.push(json!({"check": "golden", "why": why})),
    }

    let ok = checks.iter().all(|c| c.ok || c.advisory);
    Ok(json!({
        "ok": ok,
        "checks": checks.iter().map(Verdict::json).collect::<Vec<_>>(),
        "shots": shots,
        "levels": levels,
        "reference": plan.reference.json(),
        "fits": fit_rows.map(|rows| serde_json::to_value(rows).unwrap_or(Value::Null)),
        "skipped": skipped,
        "dir": plan.out,
    }))
}

/// Where the last `stage.run` is kept: `<data>/stage/last-run.json`.
pub fn last_run_path(data: &Path) -> PathBuf {
    data.join("stage").join("last-run.json")
}

/// The stage as a `check.run` source: the failed checks of the last
/// `stage.run` as findings, or why the stage is skipped (no disc, no image,
/// no own game, no run yet). It never starts or drives a game.
pub fn check(app: &mut App, target: Option<&str>) -> Result<Vec<Finding>, String> {
    crate::play::stage::Preflight::here(app, "")
        .check()
        .map_err(|r| format!("the stage cannot run here: {}", r.why()))?;
    let running = app
        .pairing
        .link
        .as_deref()
        .and_then(|l| l.own.as_ref())
        .is_some_and(|o| o.running);
    if !running {
        return Err("the own game is not running: stage.run starts it, shoots the stage and runs its checks".into());
    }
    let path = last_run_path(&app.data_root());
    let text = std::fs::read_to_string(&path)
        .map_err(|_| "no stage.run yet: run it to check content on the stage".to_owned())?;
    let last: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(findings(&last, target))
}

/// The findings of a kept run (`{content, report}`): one for each check
/// that failed, an advisory one as a warning.
pub fn findings(last: &Value, target: Option<&str>) -> Vec<Finding> {
    let content = last["content"].as_str().unwrap_or("empty").to_owned();
    if target.is_some_and(|t| t != content) {
        return Vec::new();
    }
    last["report"]["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["ok"] == false)
        .map(|c| {
            let name = c["name"].as_str().unwrap_or("check");
            let shot = c["shot"].as_str().map(|s| format!(" ({s})")).unwrap_or_default();
            Finding {
                area: "stage",
                code: format!("stage.{name}"),
                severity: if c["advisory"] == true { Severity::Warning } else { Severity::Error },
                message: format!("{name} fails{shot}: {} against {}", c["value"], c["bar"].as_str().unwrap_or("")),
                target: content.clone(),
                path: None,
            }
        })
        .collect()
}

/// The shots a bay's run takes, by file stem (`<bay>-<shot>-<lighting>`):
/// each camera of the layout, then `first`, in both lightings.
#[cfg(test)]
pub fn shot_stems(bay: &str, first: bool) -> Result<Vec<String>, String> {
    let layout = play::layout()?;
    let mut names: Vec<String> = play::cameras(&layout, bay, &[])?
        .into_iter()
        .map(|c| c.name)
        .collect();
    if first {
        names.push(FIRST.to_owned());
    }
    Ok(names
        .iter()
        .flat_map(|n| LIGHTINGS.iter().map(move |l| format!("{bay}-{n}-{}", l.name())))
        .collect())
}

#[cfg(test)]
mod tests;
