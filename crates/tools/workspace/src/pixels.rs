//! The pixels of a bitmap tag as paint: the document the Pixels bench and
//! `pixels.*` edit (docs/apps/studio/pixels.md).
//!
//! A [`Doc`] is a [`bitmap_edit::Document`] kept to a flat stack of layers
//! of pixels: layer 0 is the image as the disc or an import has it, the
//! layers above it are paint over it, each known by its place. The layers,
//! the strokes, the fills, the undo steps and the composite are the
//! document's. What is here is what a bitmap tag and a package add: the
//! formats, the size limit, the mips the preview shows, and the files.
//! Every edit is one undo step. The document is flattened
//! ([`Doc::composite`]) to the PNG a `raw` patch carries as its source
//! (`sources/<name>.png`), and the layers are kept beside it ([`Doc::files`],
//! [`Doc::load`]) so a saved document opens again as it was left.
//!
//! Colour is 8-bit sRGB with straight alpha, blended source-over on the
//! encoded values with no gamma ([`over`]).
use std::sync::Arc;

use bitmap_edit::{
    BlendMode, Bucket, Build, Canvas, Change, Document, Falloff, Ink, Mask, Node, NodeId, Paint,
    PaintBrush, Place, Sample, StepKind, Stripe, Target, Text,
};
use serde::{Deserialize, Serialize};

use crate::bitmap::decode;

/// The longest side a document holds.
pub const MAX_SIDE: u32 = 4096;

/// What a stroke does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Brush,
    Erase,
}

/// A round brush: `size` is its diameter in pixels, `hardness` the share of
/// the radius that is fully covered (0 to 1), `color` straight RGBA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub size: f32,
    pub hardness: f32,
    pub color: [u8; 4],
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            size: 8.0,
            hardness: 0.8,
            color: [255, 255, 255, 255],
        }
    }
}

impl Brush {
    /// The document's brush: a stamp at each point and from each to the next
    /// half a pixel apart, a pixel taking the greatest cover of the stamps.
    fn paint(&self) -> PaintBrush {
        PaintBrush {
            size: self.size,
            hardness: self.hardness.clamp(0.0, 1.0),
            spacing: (0.5 / self.size).min(10.0),
            falloff: Falloff::Linear,
            build: Build::Greatest,
            colour: self.color,
            ..PaintBrush::default()
        }
    }
}

/// One level of the mip chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mip {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The formats a bitmap can be given.
pub const FORMATS: [&str; 6] = ["argb8888", "dxt1", "dxt3", "dxt5", "a8", "y8"];

/// A document.
#[derive(Clone, Debug)]
pub struct Doc {
    doc: Document,
}

/// Source-over of one straight-alpha texel on another.
pub fn over(dst: [u8; 4], src: [u8; 4], cover: f32) -> [u8; 4] {
    let part = |p: [u8; 4]| p.map(|v| f32::from(v) / 255.0);
    let out = bitmap_edit::composite_pixel(BlendMode::Normal, part(dst), part(src), cover, (0, 0));
    if out[3] <= 0.0 {
        return [0, 0, 0, 0];
    }
    out.map(|v| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8)
}

fn texel(rgba: &[u8], i: usize) -> [u8; 4] {
    [rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2], rgba[i * 4 + 3]]
}

fn put(rgba: &mut [u8], i: usize, c: [u8; 4]) {
    rgba[i * 4..i * 4 + 4].copy_from_slice(&c);
}

/// `rgba` as a PNG.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    bitmap_edit::encode_png(width, height, rgba).map_err(text)
}

fn text(e: bitmap_edit::Error) -> String {
    e.to_string()
}

fn check_size(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("{w} x {h}: a side is 1 to {MAX_SIDE} pixels"));
    }
    Ok(())
}

impl Doc {
    /// A document of one layer, `base`, named for what it is.
    pub fn new(width: u32, height: u32, base: Vec<u8>) -> Result<Self, String> {
        check_size(width, height)?;
        let mut doc = Document::open("image", Canvas::from_rgba(width, height, &base).map_err(text)?);
        doc.open_format("argb8888");
        Ok(Self { doc })
    }

    /// A document from a PNG (any colour type).
    pub fn from_png(png: &[u8]) -> Result<Self, String> {
        let p = decode(png)?;
        let mut imported = Self::new(u32::from(p.width), u32::from(p.height), p.rgba)?;
        imported.doc.mark_unsaved();
        Ok(imported)
    }

    /// The picture itself, for what [`Doc`] has no call for.
    pub fn picture(&self) -> &Document {
        &self.doc
    }

    /// As [`Doc::picture`], to change. Its layers stay a flat stack of
    /// pixels, the image under the others.
    pub fn picture_mut(&mut self) -> &mut Document {
        &mut self.doc
    }

    pub fn width(&self) -> u32 {
        self.doc.width()
    }

    pub fn height(&self) -> u32 {
        self.doc.height()
    }

    pub fn format(&self) -> &str {
        self.doc.format()
    }

    /// The layers from the image up. A layer's pixels are
    /// [`Node::rgba`], its name and whether it shows are fields.
    pub fn layers(&self) -> &[Arc<Node>] {
        self.doc.nodes()
    }

    pub fn rev(&self) -> u64 {
        self.doc.rev()
    }

    pub fn undo_len(&self) -> usize {
        self.doc.undo_len()
    }

    pub fn redo_len(&self) -> usize {
        self.doc.redo_len()
    }

    /// Whether the current state differs from the last save or open.
    pub fn is_edited(&self) -> bool {
        self.doc.is_edited()
    }

    /// Record the save point without interrupting undo or redo.
    pub fn mark_saved(&mut self) {
        self.doc.mark_saved();
    }

    fn id(&self, layer: usize) -> Result<NodeId, String> {
        let layers = self.layers();
        layers
            .get(layer)
            .map(|l| l.id)
            .ok_or_else(|| format!("layer {layer}: the document has {}", layers.len()))
    }

    /// Where `id` is in the stack: a layer just added.
    fn place_of(&self, id: NodeId) -> usize {
        self.layers().iter().position(|l| l.id == id).unwrap_or(0)
    }

    // ---- paint -----------------------------------------------------------

    /// One stroke through `points` (pixel coordinates, a pixel's centre at
    /// `x + 0.5`) on `layer`: a stamp at each point and from each to the next
    /// at most half a pixel apart. A pixel takes the greatest cover of the
    /// stamps, so a stroke never builds up where it crosses itself. Answers
    /// the pixels changed; none is no undo step.
    pub fn stroke(
        &mut self,
        layer: usize,
        tool: Tool,
        brush: &Brush,
        points: &[[f32; 2]],
    ) -> Result<usize, String> {
        if points.is_empty() {
            return Err("a stroke needs a point".into());
        }
        if points.iter().flatten().any(|v| !v.is_finite()) || !brush.size.is_finite() || brush.size <= 0.0 {
            return Err("a stroke is finite points and a size above 0".into());
        }
        let paint = Paint {
            layer: self.id(layer)?,
            target: Target::Pixels,
            ink: match tool {
                Tool::Brush => Ink::Colour,
                Tool::Erase => Ink::Erase,
            },
            brush: brush.paint(),
        };
        let points: Vec<Sample> = points.iter().map(|p| Sample::from(*p)).collect();
        self.doc.stroke(&paint, &points).map_err(text)
    }

    /// Flood `color` (replacing, not blending) from `at` over the 4-connected
    /// texels of `layer` within `tolerance` (the largest channel difference)
    /// of the texel at `at`. Answers the pixels changed.
    pub fn fill(
        &mut self,
        layer: usize,
        at: [u32; 2],
        color: [u8; 4],
        tolerance: u8,
    ) -> Result<usize, String> {
        let bucket = Bucket {
            at,
            colour: color,
            tolerance,
            contiguous: true,
            all_layers: false,
            replace: true,
            blend: BlendMode::Normal,
            opacity: 1.0,
        };
        self.doc.bucket(self.id(layer)?, &bucket).map_err(text)
    }

    /// The texel the layers show at `at`.
    pub fn pick(&self, at: [u32; 2]) -> Result<[u8; 4], String> {
        let (w, h) = (self.width(), self.height());
        self.doc
            .pick(at[0], at[1])
            .ok_or_else(|| format!("({}, {}) is outside {w} x {h}", at[0], at[1]))
    }

    // ---- layers ----------------------------------------------------------

    /// A clear layer on top; answers its index.
    pub fn add_layer(&mut self, name: &str) -> usize {
        // A clear layer of the document's own size is never refused.
        let id = self.doc.add_layer(name, Place::Top);
        id.map_or(0, |id| self.place_of(id))
    }

    /// Take a layer away; the image (layer 0) stays.
    pub fn remove_layer(&mut self, layer: usize) -> Result<(), String> {
        if layer == 0 {
            return Err("the image is layer 0: it cannot be removed".into());
        }
        self.doc.remove(self.id(layer)?).map_err(text)
    }

    pub fn set_visible(&mut self, layer: usize, visible: bool) -> Result<(), String> {
        self.doc
            .set(self.id(layer)?, Change::Visible(visible))
            .map_err(text)
    }

    // ---- import, resize, format, mips -------------------------------------

    /// A PNG as a new layer on top, resampled to the document's size when it
    /// differs. Answers the layer's index.
    pub fn import_layer(&mut self, name: &str, png: &[u8]) -> Result<usize, String> {
        let p = decode(png)?;
        let id = self
            .doc
            .add_pixels(name, u32::from(p.width), u32::from(p.height), &p.rgba, Place::Top)
            .map_err(text)?;
        Ok(self.place_of(id))
    }

    /// A PNG as the image: layer 0 is the PNG at its own size and the paint
    /// layers are resampled to it.
    pub fn import_base(&mut self, png: &[u8]) -> Result<(), String> {
        let p = decode(png)?;
        let (w, h) = (u32::from(p.width), u32::from(p.height));
        check_size(w, h)?;
        self.doc
            .replace_and_resize(self.id(0)?, w, h, &p.rgba)
            .map_err(text)
    }

    /// Every layer resampled to `w` x `h`.
    pub fn resize(&mut self, w: u32, h: u32) -> Result<(), String> {
        check_size(w, h)?;
        self.doc.resize(w, h).map_err(text)
    }

    pub fn set_format(&mut self, format: &str) -> Result<(), String> {
        self.doc.set_format(&known_format(format)?);
        Ok(())
    }

    /// The layers flattened over each other (the hidden ones left out).
    pub fn composite(&self) -> Vec<u8> {
        self.doc.composite()
    }

    /// The mip chain of the composite, from the image to 1 x 1: each level
    /// the mean of the 2 x 2 texels above it (an edge texel counts twice
    /// where the side is odd).
    pub fn mips(&self) -> Vec<Mip> {
        let mut chain = vec![Mip {
            width: self.width(),
            height: self.height(),
            rgba: self.composite(),
        }];
        while chain.last().is_some_and(|m| m.width > 1 || m.height > 1) {
            let up = chain.last().expect("a level");
            let (w, h) = ((up.width / 2).max(1), (up.height / 2).max(1));
            let mut rgba = vec![0u8; w as usize * h as usize * 4];
            for y in 0..h {
                for x in 0..w {
                    let at = |xx: u32, yy: u32| {
                        let (xx, yy) = (xx.min(up.width - 1), yy.min(up.height - 1));
                        texel(&up.rgba, (yy * up.width + xx) as usize)
                    };
                    let t = [at(2 * x, 2 * y), at(2 * x + 1, 2 * y), at(2 * x, 2 * y + 1), at(2 * x + 1, 2 * y + 1)];
                    let mut m = [0u8; 4];
                    for k in 0..4 {
                        let s: u32 = t.iter().map(|c| u32::from(c[k])).sum();
                        m[k] = ((s + 2) / 4) as u8;
                    }
                    put(&mut rgba, (y * w + x) as usize, m);
                }
            }
            chain.push(Mip {
                width: w,
                height: h,
                rgba,
            });
        }
        chain
    }

    // ---- history -----------------------------------------------------------

    /// Undo one step; answers its kind, `None` with nothing to undo.
    pub fn undo(&mut self) -> Option<&'static str> {
        self.doc.undo().map(kind_name)
    }

    pub fn redo(&mut self) -> Option<&'static str> {
        self.doc.redo().map(kind_name)
    }

    // ---- files -------------------------------------------------------------

    /// The composite as a PNG: the `raw` patch's source. A clear pixel keeps
    /// the colour the image has under it.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        encode_png(self.width(), self.height(), &self.doc.composite_kept())
    }

    /// What a save writes into a package for the document called `name`,
    /// as (path in the package, bytes): `sources/<name>.png` (the flattened
    /// image), and `sources/<name>.pixels.json` with one
    /// `sources/<name>.layer<n>.png` per layer, which [`Doc::load`] reads.
    pub fn files(&self, name: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        self.write(name, None)
    }

    /// [`Doc::files`] of the picture of `tag`, whose layers say so: another
    /// tag's may have the same last name ([`crate::picture_names`]).
    pub fn files_of(&self, name: &str, tag: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        self.write(name, Some(tag))
    }

    fn write(&self, name: &str, tag: Option<&str>) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut out = vec![(source_path(name), self.png()?)];
        let mut rows = Vec::new();
        for (i, l) in self.layers().iter().enumerate() {
            let file = format!("sources/{name}.layer{i}.png");
            out.push((file.clone(), encode_png(self.width(), self.height(), &l.rgba())?));
            let mask = match &l.mask {
                Some(m) => {
                    let file = format!("sources/{name}.layer{i}.mask.png");
                    let grey: Vec<u8> = m.cover.to_bytes().iter().flat_map(|v| [*v, *v, *v, 255]).collect();
                    out.push((file.clone(), encode_png(self.width(), self.height(), &grey)?));
                    Some(SidecarMask { file, enabled: m.enabled })
                }
                None => None,
            };
            rows.push(SidecarLayer {
                name: l.name.clone(),
                visible: l.visible,
                file,
                opacity: l.opacity,
                blend: l.blend,
                lock: l.lock_alpha,
                fourth: l.fourth,
                relief: l.relief,
                mask,
                text: l.text.clone(),
                stripe: l.stripe.clone(),
            });
        }
        let side = Sidecar {
            tag: tag.map(str::to_owned),
            format: self.format().to_owned(),
            apart: self.doc.is_apart(),
            layers: rows,
        };
        out.push((
            sidecar_path(name),
            serde_json::to_vec_pretty(&side).map_err(|e| e.to_string())?,
        ));
        Ok(out)
    }

    /// A document as [`Doc::files`] wrote it; `read` gives a package file's
    /// bytes. `None` when the package holds no sidecar for `name`.
    pub fn load(name: &str, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Option<Self>, String> {
        let Some(json) = read(&sidecar_path(name)) else {
            return Ok(None);
        };
        let side: Sidecar = serde_json::from_slice(&json).map_err(|e| format!("{}: {e}", sidecar_path(name)))?;
        let mut doc: Option<Doc> = None;
        for (i, row) in side.layers.iter().enumerate() {
            let bytes = read(&row.file).ok_or_else(|| format!("{}: missing", row.file))?;
            let p = decode(&bytes)?;
            let size = (u32::from(p.width), u32::from(p.height));
            let mut d = match doc.take() {
                None => Doc::new(size.0, size.1, p.rgba)?,
                Some(mut d) => {
                    if size != (d.width(), d.height()) {
                        return Err(format!("{}: layer {i} is not the size of layer 0", row.file));
                    }
                    d.doc
                        .add_pixels(&row.name, size.0, size.1, &p.rgba, Place::Top)
                        .map_err(text)?;
                    d
                }
            };
            let id = d.id(i)?;
            let changes = [
                Change::Name(row.name.clone()),
                Change::Visible(row.visible),
                Change::Opacity(row.opacity),
                Change::Blend(row.blend),
                Change::LockAlpha(row.lock),
                Change::Fourth(row.fourth),
                Change::Relief(row.relief),
            ];
            for change in changes {
                d.doc.set(id, change).map_err(text)?;
            }
            if let Some(mask) = &row.mask {
                let bytes = read(&mask.file).ok_or_else(|| format!("{}: missing", mask.file))?;
                let p = decode(&bytes)?;
                let grey: Vec<u8> = p.rgba.chunks_exact(4).map(|p| p[0]).collect();
                let cover = Mask::from_bytes(u32::from(p.width), u32::from(p.height), &grey).map_err(text)?;
                d.doc.set_mask(id, Some(cover)).map_err(text)?;
                d.doc.enable_mask(id, mask.enabled).map_err(text)?;
            }
            if let Some(words) = &row.text {
                d.doc.say(id, words.clone()).map_err(text)?;
            }
            if let Some(stripe) = &row.stripe {
                d.doc.say_stripe(id, stripe.clone()).map_err(text)?;
            }
            doc = Some(d);
        }
        let Some(mut d) = doc else {
            return Err(format!("{}: no layers", sidecar_path(name)));
        };
        d.doc.open_format(&known_format(&side.format)?);
        d.doc.open_apart(side.apart);
        // Reading the layers is part of loading the file.
        d.doc.forget_history();
        Ok(Some(d))
    }
}

/// `format` as [`FORMATS`] has it.
fn known_format(format: &str) -> Result<String, String> {
    let f = format.to_ascii_lowercase();
    if !FORMATS.contains(&f.as_str()) {
        return Err(format!("{format:?} is not a format: {}", FORMATS.join(", ")));
    }
    Ok(f)
}

fn kind_name(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Pixels => "pixels",
        StepKind::Structure | StepKind::Selection => "whole",
    }
}

/// The package path of a document's flattened PNG.
pub fn source_path(name: &str) -> String {
    format!("sources/{name}.png")
}

/// The package path of what says which layers a document has.
pub fn sidecar_path(name: &str) -> String {
    format!("sources/{name}.pixels.json")
}

/// The tag that the file at a [`sidecar_path`] says its layers are of.
pub(crate) fn named_tag(json: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Named {
        tag: Option<String>,
    }
    serde_json::from_slice::<Named>(json).ok()?.tag
}

#[derive(Serialize, Deserialize)]
struct Sidecar {
    /// The bitmap they are the layers of, as `bitm:<path>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tag: Option<String>,
    format: String,
    /// The alpha is a channel of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    apart: bool,
    layers: Vec<SidecarLayer>,
}

#[derive(Serialize, Deserialize)]
struct SidecarLayer {
    name: String,
    visible: bool,
    file: String,
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    opacity: f32,
    #[serde(default, skip_serializing_if = "is_normal")]
    blend: BlendMode,
    /// Its clear pixels stay clear.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lock: bool,
    /// It paints the alpha.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fourth: bool,
    /// It is pressed into a picture of bumps.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    relief: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask: Option<SidecarMask>,
    /// What a layer of text says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<Text>,
    /// What a stripe laid on a model is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stripe: Option<Stripe>,
}

#[derive(Serialize, Deserialize)]
struct SidecarMask {
    file: String,
    enabled: bool,
}

fn whole() -> f32 {
    1.0
}

fn is_whole(v: &f32) -> bool {
    *v == 1.0
}

fn is_normal(v: &BlendMode) -> bool {
    *v == BlendMode::Normal
}

/// The file stem a tag's document is saved under: the last part of its path.
pub fn name_of(tag: &str) -> String {
    let path = tag.split_once(':').map_or(tag, |(_, p)| p);
    let last = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let clean: String = last
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if clean.is_empty() { "bitmap".into() } else { clean }
}

#[cfg(test)]
#[path = "pixels_tests.rs"]
mod tests;
