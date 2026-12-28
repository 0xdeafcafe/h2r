//! The Plan bench's draft (docs/apps/studio/concepts.md, "Flow 1: sketch to
//! block-out"): one package's sketch, calibrated to world units, and the
//! marks staged over it, before any of it is in the package.
//!
//! A draft is local scratch: setting its underlay, staging marks, making the
//! gridded sheet and approving a read write no package file. Its picture is
//! decoded into a bounded buffer (PNG or JPEG, at most
//! [`sketch::MAX_SIDE`] pixels a side, its EXIF orientation applied) and
//! staged as a PNG under `<data>/workspace/plan/<map>/`.
//!
//! **Lineage and approval.** A draft the socket has touched is an agent's
//! read ([`Lineage::Agent`]); it generates only once the owner has approved
//! its [`Draft::digest`] (picture, calibration and marks together) through a
//! `plan_read` review in the window. Any edit clears the approval, and an
//! approval given to another digest is refused. A draft only the window has
//! edited is hand-drawn and needs none. The lineage only ever goes from hand
//! to agent: removing anything from a draft cannot waive the review.
//!
//! **Undo.** Each staging of marks (`plan.draft`, `plan.place`, a Plan tool
//! gesture, `app::plan_marks`) keeps the marks it replaced, so the draft's
//! own Undo and Redo step back through them. A step is an edit like any
//! other: it takes the approval away.
//!
//! Generation and Accept are `app::blockout_plan`'s; Accept writes the draft
//! with the block-out as one undo step.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_proto::RpcError;
use hostfs as fs;
use plan_gen::Plan;
use plan_gen::sketch::{self, Calibration, Transform};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::App;
use super::blockout_plan::Plans;
#[cfg(feature = "native")]
use super::review::Target;
use super::plan_refused::{code, err};

/// The sketch's picture beside the package's `blockout.yaml`.
pub const SKETCH_PNG: &str = "sketch.png";
/// Its calibration and the read's digests.
pub const SKETCH_FILE: &str = "sketch.yaml";
/// The receipt of the proposal last accepted.
pub const RECEIPT_FILE: &str = "plan.receipt.json";
/// The largest picture file read, bytes.
pub const MAX_FILE_BYTES: u64 = 64 << 20;
/// The most grid lines a sheet draws along either axis.
pub const MAX_GRID_LINES: usize = 400;
/// The most steps a draft's Undo keeps.
pub const MAX_UNDO: usize = 200;

/// Who made a draft's marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lineage {
    /// Drawn in the window only: no read to approve.
    Hand,
    /// Staged over the socket: the owner approves the read.
    Agent,
}

impl Lineage {
    pub fn name(self) -> &'static str {
        match self {
            Lineage::Hand => "hand",
            Lineage::Agent => "agent",
        }
    }
}

/// The calibrated picture under a draft.
#[derive(Clone, Debug)]
pub struct Underlay {
    /// The staged PNG's bytes: what Accept writes as `sketch.png`.
    pub png: Vec<u8>,
    /// Its pixels, RGBA, for the World's Plan layer.
    pub rgba: Arc<Vec<u8>>,
    /// SHA-256 of `png`, hex.
    pub digest: String,
    pub calibration: Calibration,
    pub transform: Transform,
    /// Where the PNG is staged.
    pub staged: PathBuf,
}

/// The owner's approval of a read: the review that gave it and the digest
/// it was given to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub review: u64,
    pub digest: String,
}

/// One package's draft.
#[derive(Clone, Debug)]
pub struct Draft {
    pub id: u64,
    pub map: String,
    pub underlay: Option<Underlay>,
    pub plan: Option<Plan>,
    pub lineage: Lineage,
    pub approved: Option<Approval>,
    /// The last gridded sheet made of it, and its grid.
    pub sheet: Option<(PathBuf, f64)>,
    /// The marks before each staging, newest last, and the ones undone.
    pub undo: Vec<Option<Plan>>,
    pub redo: Vec<Option<Plan>>,
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Draft {
    fn new(id: u64, map: &str) -> Draft {
        Draft {
            id,
            map: map.to_owned(),
            underlay: None,
            plan: None,
            lineage: Lineage::Hand,
            approved: None,
            sheet: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The draft's digest: its picture, calibration, marks and lineage
    /// together. An approval holds for this value only.
    pub fn digest(&self) -> String {
        let mut text = String::new();
        if let Some(u) = &self.underlay {
            text += &format!("image {}\n", u.digest);
            text += &format!("calibration {}\n", serde_json::to_string(&u.calibration).unwrap_or_default());
        }
        if let Some(p) = &self.plan {
            text += "plan\n";
            text += &p.to_yaml();
        }
        text += &format!("lineage {}\n", self.lineage.name());
        sha256(text.as_bytes())
    }

    /// Whether the draft may generate: hand-drawn, or its read approved at
    /// the digest it has now.
    pub fn cleared(&self) -> bool {
        self.lineage == Lineage::Hand || self.approved.as_ref().is_some_and(|a| a.digest == self.digest())
    }

    /// An edit by `by`: the lineage takes it and any approval is gone.
    fn edited(&mut self, by: Lineage) {
        if by == Lineage::Agent {
            self.lineage = Lineage::Agent;
        }
        self.approved = None;
    }

    /// Stages `plan` as the marks, keeping the ones it replaces for Undo.
    fn stage(&mut self, plan: Plan) {
        if self.plan.as_ref() == Some(&plan) {
            return;
        }
        self.undo.push(self.plan.replace(plan));
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// One step of the marks' Undo (`undo`) or Redo: whether there was one.
    fn step(&mut self, undo: bool) -> bool {
        let (from, to) = if undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(marks) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.plan, marks));
        true
    }

    /// The draft as `plan.draft` answers it.
    pub fn json(&self) -> Value {
        let marks = |f: &dyn Fn(Status) -> bool| -> Vec<String> {
            self.plan
                .as_ref()
                .map(|p| p.marks().filter(|(s, m)| f(status(*s, &m.tip))).map(|(_, m)| m.id.clone()).collect())
                .unwrap_or_default()
        };
        json!({
            "draft": self.id,
            "map": self.map,
            "digest": self.digest(),
            "lineage": self.lineage.name(),
            "needs_approval": self.lineage == Lineage::Agent,
            "approved": self.cleared() && self.lineage == Lineage::Agent,
            "review": self.approved.as_ref().map(|a| a.review),
            "underlay": self.underlay.as_ref().map(|u| json!({
                "staged": u.staged.display().to_string(),
                "digest": u.digest,
                "size": u.transform.size,
                "units_per_pixel": u.transform.units_per_pixel,
                "origin": u.transform.origin,
                "turn": u.transform.turn,
                "corners": u.transform.corners(),
            })),
            "sheet": self.sheet.as_ref().map(|(p, _)| p.display().to_string()),
            "plan": self.plan,
            "marks": self.plan.as_ref().map_or(0, |p| p.marks().count()),
            "makes": marks(&|s| s == Status::Makes),
            "unsupported": marks(&|s| s == Status::Unsupported),
            "unread": marks(&|s| s == Status::Unread),
            "undo": self.undo.len(),
            "redo": self.redo.len(),
        })
    }
}

/// What the generator does with a mark, by its list and tip alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// A supported tip in its own list: it makes brushes.
    Makes,
    /// A tip of the vocabulary not generated yet, or in another list.
    Unsupported,
    /// A tip outside the vocabulary.
    Unread,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Makes => "makes",
            Status::Unsupported => "unsupported",
            Status::Unread => "unread",
        }
    }
}

/// The status of a mark with `tip` in list `section`.
pub fn status(section: plan_gen::Section, tip: &str) -> Status {
    if !plan_gen::plan::known(tip) {
        Status::Unread
    } else if plan_gen::plan::SUPPORTED.contains(&tip) && section.vocabulary().contains(&tip) {
        Status::Makes
    } else {
        Status::Unsupported
    }
}

/// A PNG or JPEG's pixels as RGBA, its orientation applied: refused past
/// [`sketch::MAX_SIDE`] pixels a side, or when it does not decode.
pub fn decode(bytes: &[u8]) -> Result<([u32; 2], Vec<u8>), String> {
    use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits};
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("image: {e}"))?;
    match reader.format() {
        Some(ImageFormat::Png | ImageFormat::Jpeg) => {}
        _ => return Err("image: not a PNG or a JPEG".to_owned()),
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(sketch::MAX_SIDE);
    limits.max_image_height = Some(sketch::MAX_SIDE);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let why = |e: ImageError| match e {
        ImageError::Limits(_) => format!("image: larger than {} pixels on a side", sketch::MAX_SIDE),
        other => format!("image: {other}"),
    };
    let mut decoder = reader.into_decoder().map_err(why)?;
    let orientation = decoder.orientation().map_err(why)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(why)?;
    picture.apply_orientation(orientation);
    let rgba = picture.to_rgba8();
    let size = [rgba.width(), rgba.height()];
    sketch::check_size(size).map_err(|e| e.to_string())?;
    Ok((size, rgba.into_raw()))
}

/// RGBA pixels as PNG bytes.
pub fn encode_png(rgba: &[u8], size: [u32; 2]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, size[0], size[1]);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(rgba).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// The picture with the plan's grid every `grid` world units, each line
/// labelled with its world coordinate: the sheet an agent reads.
pub fn sheet(rgba: &[u8], t: &Transform, grid: f64) -> Result<Vec<u8>, String> {
    if !(grid.is_finite() && grid > 0.0) {
        return Err(format!("grid: {grid}: a positive length in world units"));
    }
    let corners = t.corners();
    let lo = |a: usize| corners.iter().map(|c| c[a]).fold(f64::INFINITY, f64::min);
    let hi = |a: usize| corners.iter().map(|c| c[a]).fold(f64::NEG_INFINITY, f64::max);
    let lines = |a: usize| -> Result<Vec<f64>, String> {
        let (first, last) = ((lo(a) / grid).ceil(), (hi(a) / grid).floor());
        let count = (last - first + 1.0).max(0.0);
        if count > MAX_GRID_LINES as f64 {
            return Err(format!(
                "grid: {grid} draws {count} lines across the sketch; at most {MAX_GRID_LINES}: give a larger grid"
            ));
        }
        Ok((first as i64..=last as i64).map(|k| k as f64 * grid).collect())
    };
    let (xs, ys) = (lines(0)?, lines(1)?);
    let [w, h] = t.size;
    let mut out = rgba.to_vec();
    let half = t.units_per_pixel * 0.5;
    const LINE: [u8; 3] = [0, 140, 255];
    for row in 0..h {
        for col in 0..w {
            let p = t.to_world([f64::from(col) + 0.5, f64::from(row) + 0.5]);
            let on = |v: f64| {
                let k = (v / grid).round() * grid;
                (v - k).abs() <= half
            };
            if on(p[0]) || on(p[1]) {
                let i = 4 * (row as usize * w as usize + col as usize);
                for (dst, src) in out[i..i + 3].iter_mut().zip(LINE) {
                    *dst = ((u16::from(*dst) + u16::from(src) * 3) / 4) as u8;
                }
                out[i + 3] = 255;
            }
        }
    }
    // Each line's label where it meets the sketch's lowest (for x) or
    // westmost (for y) edge, kept inside the picture.
    let mut text = Text { rgba: &mut out, size: t.size };
    let (south, west) = (lo(1), lo(0));
    for x in &xs {
        let p = t.to_pixel([*x, south + half * 2.0]);
        text.label(p, &format!("x {}", short(*x)));
    }
    for y in &ys {
        let p = t.to_pixel([west + half * 2.0, *y]);
        text.label(p, &format!("y {}", short(*y)));
    }
    encode_png(&out, t.size)
}

/// A world coordinate without trailing zeros.
fn short(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// Text stamped on the sheet with the window's font, dark on a light halo.
struct Text<'a> {
    rgba: &'a mut [u8],
    size: [u32; 2],
}

impl Text<'_> {
    fn pixel(&mut self, x: i32, y: i32, colour: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x as u32 >= self.size[0] || y as u32 >= self.size[1] {
            return;
        }
        let i = 4 * (y as usize * self.size[0] as usize + x as usize);
        for (dst, src) in self.rgba[i..i + 3].iter_mut().zip(colour) {
            *dst = (f32::from(*dst) * (1.0 - alpha) + f32::from(src) * alpha).round() as u8;
        }
        self.rgba[i + 3] = 255;
    }

    fn draw(&mut self, at: [f32; 2], text: &str, colour: [u8; 3]) {
        use ab_glyph::{Font, FontRef, ScaleFont, point};
        let font = FontRef::try_from_slice(crate::theme::INTER_REGULAR).expect("bundled Inter font");
        let scaled = font.as_scaled(crate::theme::FONT_SIZE);
        let mut x = at[0];
        let mut previous = None;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(prev) = previous {
                x += scaled.kern(prev, id);
            }
            let glyph = id.with_scale_and_position(scaled.scale(), point(x, at[1] + scaled.ascent()));
            if let Some(outline) = font.outline_glyph(glyph) {
                let b = outline.px_bounds();
                outline.draw(|dx, dy, c| self.pixel(b.min.x as i32 + dx as i32, b.min.y as i32 + dy as i32, colour, c));
            }
            x += scaled.h_advance(id);
            previous = Some(id);
        }
    }

    /// `text` near pixel point `p`, moved inside the picture.
    fn label(&mut self, p: [f64; 2], text: &str) {
        let width = 7.5 * text.len() as f32;
        let x = (p[0] as f32 + 3.0).clamp(1.0, (self.size[0] as f32 - width - 1.0).max(1.0));
        let y = (p[1] as f32 - 18.0).clamp(1.0, (self.size[1] as f32 - 18.0).max(1.0));
        for d in [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]] {
            self.draw([x + d[0], y + d[1]], text, [255, 255, 255]);
        }
        self.draw([x, y], text, [20, 20, 30]);
    }
}

fn refused(e: impl Into<String>) -> RpcError {
    err(code::REFUSED, e)
}

fn invalid(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

impl Plans {
    /// The draft of `map`, the package the block-out follows: `id` when
    /// given (it must be this package's), else the package's own, made when
    /// it has none.
    pub fn draft_index(&mut self, map: Option<&str>, id: Option<u64>) -> Result<usize, RpcError> {
        let map = map.ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        if let Some(id) = id {
            let i = self
                .drafts
                .iter()
                .position(|d| d.id == id)
                .ok_or_else(|| invalid(format!("no draft {id} (plan.draft makes one)")))?;
            if self.drafts[i].map != map {
                return Err(refused(format!("draft {id} is {}'s; the block-out open is {map}", self.drafts[i].map)));
            }
            return Ok(i);
        }
        if let Some(i) = self.drafts.iter().position(|d| d.map == map) {
            return Ok(i);
        }
        self.next_draft += 1;
        let d = Draft::new(self.next_draft, map);
        self.drafts.push(d);
        Ok(self.drafts.len() - 1)
    }

    /// Draft `id`, whatever its package.
    pub fn draft(&self, id: u64) -> Option<&Draft> {
        self.drafts.iter().find(|d| d.id == id)
    }

    /// The draft of `map`, if it has one.
    pub fn draft_of(&self, map: &str) -> Option<&Draft> {
        self.drafts.iter().find(|d| d.map == map)
    }

    /// Stages `plan` as draft `index`'s marks. An edit by `by`. The plan
    /// must be for the draft's package.
    pub fn draft_set(&mut self, index: usize, plan: Plan, by: Lineage) -> Result<(), RpcError> {
        let d = &mut self.drafts[index];
        if plan.map != d.map {
            return Err(invalid(format!("plan: its map is {:?}; the draft is {}'s", plan.map, d.map)));
        }
        d.stage(plan);
        d.edited(by);
        self.show = true;
        Ok(())
    }

    /// One step of draft `index`'s marks back (`undo`) or forward: an edit
    /// by `by`. Whether there was one.
    pub fn draft_step(&mut self, index: usize, undo: bool, by: Lineage) -> bool {
        let d = &mut self.drafts[index];
        if !d.step(undo) {
            return false;
        }
        d.edited(by);
        true
    }
}

// The App's side.

impl App {
    /// Where the drafts of `map` stage their files.
    fn plan_scratch(&self, map: &str) -> PathBuf {
        self.data_root().join("workspace").join("plan").join(map)
    }

    /// [`Plans::draft_index`] of the package the open block-out is.
    pub fn plan_draft_index(&mut self, id: Option<u64>) -> Result<usize, RpcError> {
        self.plan.draft_index(self.blockout.map(), id)
    }

    /// Sets draft `index`'s underlay: the picture at `image` (or, without
    /// one, the picture it has) under `calibration`. An edit by `by`.
    pub fn plan_underlay(
        &mut self,
        index: usize,
        image: Option<&Path>,
        calibration: Calibration,
        by: Lineage,
    ) -> Result<(), RpcError> {
        let (png, rgba, size, digest, staged) = match image {
            Some(path) => {
                let meta = fs::metadata(path).map_err(|e| invalid(format!("image: {}: {e}", path.display())))?;
                if meta.len() > MAX_FILE_BYTES {
                    return Err(invalid(format!("image: {} is {} bytes; at most {MAX_FILE_BYTES}", path.display(), meta.len())));
                }
                let bytes = fs::read(path).map_err(|e| invalid(format!("image: {}: {e}", path.display())))?;
                let (size, rgba) = decode(&bytes).map_err(invalid)?;
                // A calibration that does not hold stages nothing.
                calibration.transform(size).map_err(|e| invalid(e.to_string()))?;
                let png =encode_png(&rgba, size).map_err(|e| err(code::FAILED, e))?;
                let digest = sha256(&png);
                let d = &self.plan.drafts[index];
                let staged = self.plan_scratch(&d.map).join(format!("draft-{}-{}.png", d.id, &digest[..12]));
                if let Some(dir) = staged.parent() {
                    fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
                }
                fs::write(&staged, &png).map_err(|e| err(code::FAILED, format!("{}: {e}", staged.display())))?;
                (png, Arc::new(rgba), size, digest, staged)
            }
            None => {
                let u = self.plan.drafts[index]
                    .underlay
                    .as_ref()
                    .ok_or_else(|| invalid("image: required (the draft has no sketch yet)"))?;
                (u.png.clone(), u.rgba.clone(), u.transform.size, u.digest.clone(), u.staged.clone())
            }
        };
        let transform = calibration.transform(size).map_err(|e| invalid(e.to_string()))?;
        let d = &mut self.plan.drafts[index];
        d.underlay = Some(Underlay { png, rgba, digest, calibration, transform, staged });
        d.sheet = None;
        d.edited(by);
        self.plan.show = true;
        Ok(())
    }

    /// Draws draft `index`'s gridded sheet every `grid` world units and
    /// stages it: what an agent reads.
    pub fn plan_sheet(&mut self, index: usize, grid: f64) -> Result<Value, RpcError> {
        let d = &self.plan.drafts[index];
        let u = d
            .underlay
            .as_ref()
            .ok_or_else(|| err(code::NO_DOCUMENT, format!("draft {} has no sketch; plan.underlay gives one", d.id)))?;
        let png = sheet(&u.rgba, &u.transform, grid).map_err(invalid)?;
        let path = self.plan_scratch(&d.map).join(format!("draft-{}-sheet-{}.png", d.id, &u.digest[..12]));
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
        }
        fs::write(&path, &png).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
        let out = json!({
            "draft": d.id,
            "sheet": path.display().to_string(),
            "sheet_digest": sha256(&png),
            "image_digest": u.digest,
            "grid": grid,
            "transform": u.transform,
            "corners": u.transform.corners(),
        });
        self.plan.drafts[index].sheet = Some((path, grid));
        Ok(out)
    }

    /// A `plan_read` review's target from its params, `{draft, digest?}`:
    /// the draft's package and its digest now, pinned. A digest given must
    /// be the draft's now.
    #[cfg(feature = "native")]
    pub fn plan_read_target(&self, target: Option<&Value>) -> Result<Target, String> {
        let t = target.ok_or("target is required: {draft, digest?}")?;
        let id = t.get("draft").and_then(Value::as_u64).ok_or("target: draft is the draft's id (plan.draft answers it)")?;
        let d = self.plan.draft(id).ok_or_else(|| format!("target: no draft {id}"))?;
        let digest = d.digest();
        if let Some(given) = t.get("digest").and_then(Value::as_str)
            && given != digest
        {
            return Err(format!("target: draft {id} has changed since digest {given}; it is {digest} now"));
        }
        if d.plan.is_none() {
            return Err(format!("target: draft {id} has no marks to read; plan.draft stages them"));
        }
        Ok(Target::PlanRead { map: d.map.clone(), draft: id, digest })
    }

    /// The owner approves review `review`'s read of draft `draft` at
    /// `digest`: refused when the draft has changed since.
    pub fn plan_approve(&mut self, draft: u64, digest: &str, review: u64) -> Result<String, String> {
        let d = self
            .plan
            .drafts
            .iter_mut()
            .find(|d| d.id == draft)
            .ok_or_else(|| format!("draft {draft} is gone (another session's): the agent asks again"))?;
        if d.digest() != digest {
            return Err(format!(
                "draft {draft} has changed since review {review} was asked: the agent asks again for the read as it is now"
            ));
        }
        d.approved = Some(Approval { review, digest: digest.to_owned() });
        Ok(format!("draft {draft}'s read is approved: plan.generate {{draft: {draft}}} may run"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        encode_png(&vec![200; (w * h * 4) as usize], [w, h]).unwrap()
    }

    #[test]
    fn a_picture_decodes_within_bounds_and_nothing_else_does() {
        let (size, rgba) = decode(&png(5, 3)).unwrap();
        assert_eq!((size, rgba.len()), ([5, 3], 60));
        assert!(decode(b"not a picture").unwrap_err().starts_with("image:"));
        let e = decode(&png(sketch::MAX_SIDE + 1, 1)).unwrap_err();
        assert!(e.contains("4096"), "{e}");
        assert!(decode(&png(sketch::MAX_SIDE, 1)).is_ok());
    }

    #[test]
    fn any_edit_clears_an_approval_and_the_lineage_only_rises() {
        let mut d = Draft::new(1, "yard");
        assert!(d.cleared(), "a hand-drawn draft needs no approval");
        d.plan = Some(Plan::parse("map: yard\nsize: [20, 20]\n").unwrap());
        d.edited(Lineage::Agent);
        assert!(!d.cleared());
        d.approved = Some(Approval { review: 3, digest: d.digest() });
        assert!(d.cleared());
        d.edited(Lineage::Hand);
        assert_eq!((d.lineage, d.approved.clone()), (Lineage::Agent, None));
        assert!(!d.cleared());
    }

    #[test]
    fn the_sheet_draws_the_grid_and_refuses_too_fine_a_one() {
        let rgba = vec![255u8; 200 * 130 * 4];
        let cal = Calibration {
            scale: sketch::Scale { from: [0, 129], to: [199, 129], is: 19.9 },
            origin: [-10.0, -6.5],
            turn: 0,
        };
        let t = cal.transform([200, 130]).unwrap();
        let png = sheet(&rgba, &t, 1.0).unwrap();
        let (size, out) = decode(&png).unwrap();
        assert_eq!(size, [200, 130]);
        // World x = 0 runs down column 100; world x = 0.5 (column 105) is
        // not a line.
        let at = |c: usize, r: usize| out[4 * (r * 200 + c)];
        assert_ne!(at(100, 60), 255);
        assert_eq!(at(105, 60), 255);
        assert!(sheet(&rgba, &t, 0.01).unwrap_err().starts_with("grid:"));
        assert!(sheet(&rgba, &t, 0.0).unwrap_err().starts_with("grid:"));
    }
}
