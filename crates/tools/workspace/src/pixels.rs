//! The pixels of a bitmap tag as paint: the document the Pixels bench and
//! `pixels.*` edit (docs/apps/studio/pixels.md).
//!
//! A [`Doc`] is a stack of RGBA layers of one size: layer 0 is the image as
//! the disc or an import has it, the layers above it are paint over it.
//! Every edit is one undo step. The document is flattened ([`Doc::composite`])
//! to the PNG a `raw` patch carries as its source (`sources/<name>.png`), and
//! the layers are kept beside it ([`Doc::files`], [`Doc::load`]) so a saved
//! document opens again as it was left.
//!
//! Colour is 8-bit sRGB with straight alpha; blends are the plain
//! source-over of the bytes, with no gamma, so a stroke's texels are the
//! arithmetic of [`over`] and nothing else.
use std::collections::BTreeMap;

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

/// One layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    pub name: String,
    pub visible: bool,
    pub rgba: Vec<u8>,
}

/// The document's whole state: what a structural step swaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<Layer>,
    /// The format the tag is written in (`argb8888`, `dxt1`, ...).
    pub format: String,
}

#[derive(Clone, Debug)]
enum Step {
    /// Pixels of one layer: (index, before, after).
    Pixels {
        layer: usize,
        changes: Vec<(u32, [u8; 4], [u8; 4])>,
    },
    /// Anything that changes more than texels: the state before.
    Whole(Box<State>),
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
    state: State,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Position in the current history, absent for a new PNG or if a
    /// different edit replaced the branch containing the saved state.
    saved: Option<usize>,
    /// Bumped by every change, so a view knows to draw again.
    rev: u64,
}

/// Source-over of one straight-alpha texel on another.
pub fn over(dst: [u8; 4], src: [u8; 4], cover: f32) -> [u8; 4] {
    let sa = f32::from(src[3]) / 255.0 * cover.clamp(0.0, 1.0);
    let da = f32::from(dst[3]) / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return [0, 0, 0, 0];
    }
    let mut out = [0u8; 4];
    for k in 0..3 {
        let c = (f32::from(src[k]) * sa + f32::from(dst[k]) * da * (1.0 - sa)) / oa;
        out[k] = (c + 0.5).clamp(0.0, 255.0) as u8;
    }
    out[3] = (oa * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    out
}

fn texel(rgba: &[u8], i: usize) -> [u8; 4] {
    [rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2], rgba[i * 4 + 3]]
}

fn put(rgba: &mut [u8], i: usize, c: [u8; 4]) {
    rgba[i * 4..i * 4 + 4].copy_from_slice(&c);
}

/// `rgba` as a PNG.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if rgba.len() != width as usize * height as usize * 4 {
        return Err("the pixels do not fill the image".into());
    }
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, width, height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// `rgba` resampled to `w` x `h`, bilinear at the pixel centres; the same
/// size is a copy.
pub fn resample(rgba: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    if (sw, sh) == (w, h) {
        return rgba.to_vec();
    }
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * sh as f32 / h as f32 - 0.5).clamp(0.0, sh as f32 - 1.0);
        let (y0, ty) = (fy.floor() as u32, fy.fract());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * sw as f32 / w as f32 - 0.5).clamp(0.0, sw as f32 - 1.0);
            let (x0, tx) = (fx.floor() as u32, fx.fract());
            let x1 = (x0 + 1).min(sw - 1);
            let at = |xx: u32, yy: u32| (yy * sw + xx) as usize;
            for k in 0..4 {
                let v = |xx: u32, yy: u32| f32::from(rgba[at(xx, yy) * 4 + k]);
                let top = v(x0, y0) * (1.0 - tx) + v(x1, y0) * tx;
                let bot = v(x0, y1) * (1.0 - tx) + v(x1, y1) * tx;
                out[((y * w + x) * 4) as usize + k] = (top * (1.0 - ty) + bot * ty + 0.5) as u8;
            }
        }
    }
    out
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
        if base.len() != width as usize * height as usize * 4 {
            return Err("the pixels do not fill the image".into());
        }
        Ok(Self {
            state: State {
                width,
                height,
                layers: vec![Layer {
                    name: "image".into(),
                    visible: true,
                    rgba: base,
                }],
                format: "argb8888".into(),
            },
            undo: Vec::new(),
            redo: Vec::new(),
            saved: Some(0),
            rev: 0,
        })
    }

    /// A document from a PNG (any colour type).
    pub fn from_png(png: &[u8]) -> Result<Self, String> {
        let p = decode(png)?;
        let mut imported = Self::new(u32::from(p.width), u32::from(p.height), p.rgba)?;
        imported.saved = None;
        Ok(imported)
    }

    pub fn width(&self) -> u32 {
        self.state.width
    }

    pub fn height(&self) -> u32 {
        self.state.height
    }

    pub fn format(&self) -> &str {
        &self.state.format
    }

    pub fn layers(&self) -> &[Layer] {
        &self.state.layers
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Whether the current state differs from the last save or open.
    pub fn is_edited(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    /// Record the save point without interrupting undo or redo.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.undo.len());
    }

    fn layer_mut(&mut self, layer: usize) -> Result<&mut Layer, String> {
        let n = self.state.layers.len();
        self.state
            .layers
            .get_mut(layer)
            .ok_or_else(|| format!("layer {layer}: the document has {n}"))
    }

    fn push(&mut self, step: Step) {
        if self.saved.is_some_and(|point| point > self.undo.len()) {
            self.saved = None;
        }
        self.undo.push(step);
        self.redo.clear();
        self.rev += 1;
    }

    fn whole(&mut self) {
        let before = Box::new(self.state.clone());
        self.push(Step::Whole(before));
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
        let (w, h) = (self.state.width as i64, self.state.height as i64);
        let r = brush.size / 2.0;
        let hard = brush.hardness.clamp(0.0, 1.0);
        let mut cover: BTreeMap<u32, f32> = BTreeMap::new();
        let mut stamp = |cx: f32, cy: f32| {
            let (x0, x1) = ((cx - r).floor() as i64 - 1, (cx + r).ceil() as i64 + 1);
            let (y0, y1) = ((cy - r).floor() as i64 - 1, (cy + r).ceil() as i64 + 1);
            for y in y0.max(0)..=y1.min(h - 1) {
                for x in x0.max(0)..=x1.min(w - 1) {
                    let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let d = (dx * dx + dy * dy).sqrt();
                    let c = if d <= r * hard {
                        1.0
                    } else if d >= r {
                        0.0
                    } else {
                        (r - d) / (r - r * hard)
                    };
                    if c > 0.0 {
                        let e = cover.entry((y * w + x) as u32).or_insert(0.0);
                        *e = e.max(c);
                    }
                }
            }
        };
        stamp(points[0][0], points[0][1]);
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let n = (len / 0.5).ceil().max(1.0) as u32;
            for k in 1..=n {
                let t = k as f32 / n as f32;
                stamp(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
            }
        }
        let color = brush.color;
        let l = self.layer_mut(layer)?;
        let mut changes = Vec::new();
        for (i, c) in cover {
            let before = texel(&l.rgba, i as usize);
            let after = match tool {
                Tool::Brush => over(before, color, c),
                Tool::Erase => {
                    let a = f32::from(before[3]) * (1.0 - c);
                    [before[0], before[1], before[2], (a + 0.5) as u8]
                }
            };
            if after != before {
                put(&mut l.rgba, i as usize, after);
                changes.push((i, before, after));
            }
        }
        let n = changes.len();
        if n > 0 {
            self.push(Step::Pixels { layer, changes });
        }
        Ok(n)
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
        let (w, h) = (self.state.width, self.state.height);
        if at[0] >= w || at[1] >= h {
            return Err(format!("({}, {}) is outside {w} x {h}", at[0], at[1]));
        }
        let l = self.layer_mut(layer)?;
        let seed = texel(&l.rgba, (at[1] * w + at[0]) as usize);
        let near = |c: [u8; 4]| (0..4).all(|k| c[k].abs_diff(seed[k]) <= tolerance);
        let mut seen = vec![false; w as usize * h as usize];
        let mut stack = vec![at];
        let mut changes = Vec::new();
        while let Some([x, y]) = stack.pop() {
            let i = (y * w + x) as usize;
            if seen[i] {
                continue;
            }
            seen[i] = true;
            let before = texel(&l.rgba, i);
            if !near(before) {
                continue;
            }
            if before != color {
                put(&mut l.rgba, i, color);
                changes.push((i as u32, before, color));
            }
            if x > 0 {
                stack.push([x - 1, y]);
            }
            if x + 1 < w {
                stack.push([x + 1, y]);
            }
            if y > 0 {
                stack.push([x, y - 1]);
            }
            if y + 1 < h {
                stack.push([x, y + 1]);
            }
        }
        let n = changes.len();
        if n > 0 {
            self.push(Step::Pixels { layer, changes });
        }
        Ok(n)
    }

    /// The texel the layers show at `at`.
    pub fn pick(&self, at: [u32; 2]) -> Result<[u8; 4], String> {
        let (w, h) = (self.state.width, self.state.height);
        if at[0] >= w || at[1] >= h {
            return Err(format!("({}, {}) is outside {w} x {h}", at[0], at[1]));
        }
        let i = (at[1] * w + at[0]) as usize;
        let mut c = [0u8; 4];
        for l in self.state.layers.iter().filter(|l| l.visible) {
            c = over(c, texel(&l.rgba, i), 1.0);
        }
        Ok(c)
    }

    // ---- layers ----------------------------------------------------------

    /// A clear layer on top; answers its index.
    pub fn add_layer(&mut self, name: &str) -> usize {
        self.whole();
        let rgba = vec![0; self.state.width as usize * self.state.height as usize * 4];
        self.state.layers.push(Layer {
            name: name.to_owned(),
            visible: true,
            rgba,
        });
        self.state.layers.len() - 1
    }

    /// Take a layer away; the image (layer 0) stays.
    pub fn remove_layer(&mut self, layer: usize) -> Result<(), String> {
        if layer == 0 {
            return Err("the image is layer 0: it cannot be removed".into());
        }
        self.layer_mut(layer)?;
        self.whole();
        self.state.layers.remove(layer);
        Ok(())
    }

    pub fn set_visible(&mut self, layer: usize, visible: bool) -> Result<(), String> {
        if self.layer_mut(layer)?.visible == visible {
            return Ok(());
        }
        self.whole();
        self.state.layers[layer].visible = visible;
        Ok(())
    }

    // ---- import, resize, format, mips -------------------------------------

    /// A PNG as a new layer on top, resampled to the document's size when it
    /// differs. Answers the layer's index.
    pub fn import_layer(&mut self, name: &str, png: &[u8]) -> Result<usize, String> {
        let p = decode(png)?;
        let rgba = resample(
            &p.rgba,
            u32::from(p.width),
            u32::from(p.height),
            self.state.width,
            self.state.height,
        );
        self.whole();
        self.state.layers.push(Layer {
            name: name.to_owned(),
            visible: true,
            rgba,
        });
        Ok(self.state.layers.len() - 1)
    }

    /// A PNG as the image: layer 0 is the PNG at its own size and the paint
    /// layers are resampled to it.
    pub fn import_base(&mut self, png: &[u8]) -> Result<(), String> {
        let p = decode(png)?;
        let (w, h) = (u32::from(p.width), u32::from(p.height));
        check_size(w, h)?;
        self.whole();
        let (ow, oh) = (self.state.width, self.state.height);
        for (i, l) in self.state.layers.iter_mut().enumerate() {
            l.rgba = if i == 0 {
                p.rgba.clone()
            } else {
                resample(&l.rgba, ow, oh, w, h)
            };
        }
        self.state.width = w;
        self.state.height = h;
        Ok(())
    }

    /// Every layer resampled to `w` x `h`.
    pub fn resize(&mut self, w: u32, h: u32) -> Result<(), String> {
        check_size(w, h)?;
        if (w, h) == (self.state.width, self.state.height) {
            return Ok(());
        }
        self.whole();
        let (ow, oh) = (self.state.width, self.state.height);
        for l in &mut self.state.layers {
            l.rgba = resample(&l.rgba, ow, oh, w, h);
        }
        self.state.width = w;
        self.state.height = h;
        Ok(())
    }

    pub fn set_format(&mut self, format: &str) -> Result<(), String> {
        let f = format.to_ascii_lowercase();
        if !FORMATS.contains(&f.as_str()) {
            return Err(format!("{format:?} is not a format: {}", FORMATS.join(", ")));
        }
        if f == self.state.format {
            return Ok(());
        }
        self.whole();
        self.state.format = f;
        Ok(())
    }

    /// The layers flattened over each other (the hidden ones left out).
    pub fn composite(&self) -> Vec<u8> {
        let n = self.state.width as usize * self.state.height as usize;
        let mut out = vec![0u8; n * 4];
        for l in self.state.layers.iter().filter(|l| l.visible) {
            for i in 0..n {
                let s = texel(&l.rgba, i);
                if s[3] == 0 {
                    continue;
                }
                let d = over(texel(&out, i), s, 1.0);
                put(&mut out, i, d);
            }
        }
        out
    }

    /// The mip chain of the composite, from the image to 1 x 1: each level
    /// the mean of the 2 x 2 texels above it (an edge texel counts twice
    /// where the side is odd).
    pub fn mips(&self) -> Vec<Mip> {
        let mut chain = vec![Mip {
            width: self.state.width,
            height: self.state.height,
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
        let step = self.undo.pop()?;
        let (redo, kind) = self.swap(step, true);
        self.redo.push(redo);
        self.rev += 1;
        Some(kind)
    }

    pub fn redo(&mut self) -> Option<&'static str> {
        let step = self.redo.pop()?;
        let (undo, kind) = self.swap(step, false);
        self.undo.push(undo);
        self.rev += 1;
        Some(kind)
    }

    /// Apply `step` backwards (`undoing`) or forwards, answering the step
    /// that reverses it.
    fn swap(&mut self, step: Step, undoing: bool) -> (Step, &'static str) {
        match step {
            Step::Pixels { layer, changes } => {
                if let Some(l) = self.state.layers.get_mut(layer) {
                    for (i, before, after) in &changes {
                        put(&mut l.rgba, *i as usize, if undoing { *before } else { *after });
                    }
                }
                (Step::Pixels { layer, changes }, "pixels")
            }
            Step::Whole(state) => {
                let now = std::mem::replace(&mut self.state, *state);
                (Step::Whole(Box::new(now)), "whole")
            }
        }
    }

    // ---- files -------------------------------------------------------------

    /// The composite as a PNG: the `raw` patch's source.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        encode_png(self.state.width, self.state.height, &self.composite())
    }

    /// What a save writes into a package for the document called `name`,
    /// as (path in the package, bytes): `sources/<name>.png` (the flattened
    /// image), and `sources/<name>.pixels.json` with one
    /// `sources/<name>.layer<n>.png` per layer, which [`Doc::load`] reads.
    pub fn files(&self, name: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut out = vec![(source_path(name), self.png()?)];
        let mut rows = Vec::new();
        for (i, l) in self.state.layers.iter().enumerate() {
            let file = format!("sources/{name}.layer{i}.png");
            out.push((file.clone(), encode_png(self.state.width, self.state.height, &l.rgba)?));
            rows.push(SidecarLayer {
                name: l.name.clone(),
                visible: l.visible,
                file,
            });
        }
        let side = Sidecar {
            format: self.state.format.clone(),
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
        let Some(text) = read(&sidecar_path(name)) else {
            return Ok(None);
        };
        let side: Sidecar = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", sidecar_path(name)))?;
        let mut doc: Option<Doc> = None;
        for (i, row) in side.layers.iter().enumerate() {
            let bytes = read(&row.file).ok_or_else(|| format!("{}: missing", row.file))?;
            let p = decode(&bytes)?;
            match doc.as_mut() {
                None => {
                    let mut d = Doc::new(u32::from(p.width), u32::from(p.height), p.rgba)?;
                    d.state.layers[0].name = row.name.clone();
                    d.state.layers[0].visible = row.visible;
                    doc = Some(d);
                }
                Some(d) => {
                    if (u32::from(p.width), u32::from(p.height)) != (d.state.width, d.state.height) {
                        return Err(format!("{}: layer {i} is not the size of layer 0", row.file));
                    }
                    d.state.layers.push(Layer {
                        name: row.name.clone(),
                        visible: row.visible,
                        rgba: p.rgba,
                    });
                }
            }
        }
        let Some(mut d) = doc else {
            return Err(format!("{}: no layers", sidecar_path(name)));
        };
        d.set_format(&side.format)?;
        d.undo.clear(); // Reading the format is part of loading the file.
        d.mark_saved();
        Ok(Some(d))
    }
}

/// The package path of a document's flattened PNG.
pub fn source_path(name: &str) -> String {
    format!("sources/{name}.png")
}

fn sidecar_path(name: &str) -> String {
    format!("sources/{name}.pixels.json")
}

#[derive(Serialize, Deserialize)]
struct Sidecar {
    format: String,
    layers: Vec<SidecarLayer>,
}

#[derive(Serialize, Deserialize)]
struct SidecarLayer {
    name: String,
    visible: bool,
    file: String,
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
