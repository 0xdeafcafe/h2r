//! The Bitmaps tab's editor beyond the paint tools
//! (docs/apps/studio/texture-editor.md): the clipboard of the rectangle
//! selection, the recent colours, the live preview of an adjustment, a PNG
//! dropped on the canvas, the save cost of a size and format, and the save
//! of a painted image into a package as a `raw` patch.
//!
//! Every pixel edit here is a [`bitmap_edit::BitmapOp`] performed through
//! [`super::textures::BitmapAction::Apply`], the step `bitmap.*` takes, so
//! the level view and a paired game follow it as they follow a stroke
//! (`viewport::paint`, `play::raw_sync`).

use std::path::Path;
use std::time::{Duration, Instant};

use ::workspace::patches::{self, Patch, RawOp};
use ::workspace::pixels as px;
use assets::write::Reshape;
use bitmap_edit::{BitmapOp, Channels, LayerId, Rect, encode_png, paste};
use map::TagId;
use serde_json::{Value, json};
use tags::{PixelFormat, TextureKind};

use super::App;
use super::pixels::tag_text;
use super::sound_import::package_dir;
use super::textures::{BitmapAction, Textures};

/// How many recent colours the swatches keep.
pub const RECENT: usize = 12;

/// How long after the canvas was last drawn a PNG dropped on the window
/// still goes into it.
const DROP_WINDOW: Duration = Duration::from_secs(1);

/// Pixels copied from a selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Textures {
    /// Puts `c` first among the recent colours (once), keeping [`RECENT`].
    pub fn remember(&mut self, c: [u8; 4]) {
        self.recent.retain(|r| *r != c);
        self.recent.insert(0, c);
        self.recent.truncate(RECENT);
    }

    /// What a PNG dropped on the window at `now` does here: an import
    /// into the layer on the canvas (the selection, else the whole layer)
    /// when the canvas was drawn within the last second, else nothing (the
    /// window's drop takes it).
    pub fn png_drop(&self, path: &Path, now: Instant) -> Option<BitmapAction> {
        let png = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"));
        let (seen, tag, layer) = self.canvas_seen?;
        if !png || now.saturating_duration_since(seen) > DROP_WINDOW {
            return None;
        }
        Some(BitmapAction::Import {
            tag,
            layer,
            rect: self.selection,
            path: path.to_path_buf(),
        })
    }
}

/// The bytes one image takes at `width` by `height` (`depth` slices,
/// `faces` faces) in `format` with `mips` levels below the first: a
/// texel's bytes, or a DXT block's per 4 x 4. The LOD chain's padding is
/// left out, so it is the picture's cost, near what a save appends.
pub fn image_bytes(
    width: u32,
    height: u32,
    depth: u32,
    faces: u32,
    format: PixelFormat,
    mips: u32,
) -> u64 {
    use PixelFormat as F;
    let (block, bytes) = match format {
        F::Dxt1 => (4, 8),
        F::Dxt3 | F::Dxt5 => (4, 16),
        F::A8 | F::Y8 | F::Ay8 | F::P8 | F::P8Bump => (1, 1),
        F::A8Y8 | F::Rgb565 | F::Argb1555 | F::Argb4444 | F::V8U8 | F::G8B8 | F::RgbF16 => (1, 2),
        F::ArgbF32 => (1, 16),
        F::RgbF32 => (1, 12),
        _ => (1, 4),
    };
    let mut total = 0u64;
    for l in 0..=mips.min(15) {
        let w = u64::from((width >> l).max(1));
        let h = u64::from((height >> l).max(1));
        let d = u64::from((depth >> l).max(1));
        total += w.div_ceil(block) * h.div_ceil(block) * bytes * d;
    }
    total * u64::from(faces.max(1))
}

/// What saving image `image` costs: its bytes as stored now, and at
/// `want` (the size and format asked), as [`image_bytes`] counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveCost {
    pub stored: u64,
    pub asked: u64,
    pub mips: u32,
}

/// A painted image saved into a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageSave {
    pub package: String,
    pub patch: String,
    pub source: String,
    pub width: u32,
    pub height: u32,
}

impl App {
    /// The cost of image `image` of bitmap `tag` at `want` (default: what
    /// a pending reshape asks, else as stored). Refused as the reshape
    /// itself would be.
    pub fn bitmap_save_cost(
        &mut self,
        tag: TagId,
        image: usize,
        want: Option<Reshape>,
    ) -> Result<SaveCost, String> {
        self.ensure_bitmap(tag)?;
        let asked = want.or_else(|| self.textures.reshape.get(&(tag, image)).copied());
        let open = &self.textures.open[&tag];
        let info = open
            .images
            .get(image)
            .ok_or_else(|| format!("the bitmap has no image {image}"))?;
        let src = info.source.as_ref().ok_or("the image has no record")?;
        let faces = if src.kind == TextureKind::Cube { 6 } else { 1 };
        let depth = if src.kind == TextureKind::D3 {
            u32::from(src.dimensions[2]).max(1)
        } else {
            1
        };
        let stored = image_bytes(
            u32::from(src.dimensions[0]),
            u32::from(src.dimensions[1]),
            depth,
            faces,
            src.format,
            u32::from(src.mip_count),
        );
        let (asked, mips) = match asked {
            None => (stored, u32::from(src.mip_count)),
            Some(r) => {
                let (img, _) = assets::write::reshaped(src, r).map_err(|e| e.to_string())?;
                let mips = u32::from(img.mip_count);
                (image_bytes(r.width, r.height, depth, faces, r.format, mips), mips)
            }
        };
        Ok(SaveCost {
            stored,
            asked,
            mips,
        })
    }

    /// Show `op` on the canvas as it would be, without editing (or stop
    /// showing one). Refused when the op itself would be.
    pub(super) fn bitmap_preview(&mut self, preview: Option<(TagId, BitmapOp)>) -> Result<(), String> {
        if let Some((tag, op)) = &preview {
            self.ensure_bitmap(*tag)?;
            let open = self
                .textures
                .open
                .get(tag)
                .ok_or_else(|| format!("{:#010x} is not open", tag.0))?;
            open.bitmap.preview(op).map_err(|e| e.to_string())?;
        }
        self.textures.preview = preview;
        Ok(())
    }

    /// The pixels of the selection (the whole layer without one) as the
    /// clipboard.
    pub(super) fn bitmap_copy(&mut self, tag: TagId, layer: LayerId) -> Result<Rect, String> {
        self.ensure_bitmap(tag)?;
        let sel = self.textures.selection;
        let open = &self.textures.open[&tag];
        let l = open
            .bitmap
            .layer(layer)
            .ok_or_else(|| format!("the bitmap has no layer {layer}"))?;
        let (r, rgba) = l.canvas.read_rect(sel.unwrap_or_else(|| l.canvas.bounds()));
        if r.is_empty() {
            return Err("the selection is off the layer: nothing to copy".to_owned());
        }
        self.textures.clipboard = Some(Clip {
            width: r.w,
            height: r.h,
            rgba,
        });
        Ok(r)
    }

    /// Copy, then clear the copied pixels to transparent black.
    pub(super) fn bitmap_cut(&mut self, tag: TagId, layer: LayerId) -> Result<(), String> {
        let r = self.bitmap_copy(tag, layer)?;
        self.bitmap_action(BitmapAction::Apply {
            tag,
            op: BitmapOp::Fill {
                layer,
                at: None,
                rect: Some(r),
                color: [0; 4],
                tolerance: 0.0,
                channels: Channels::ALL,
            },
        })
    }

    /// The clipboard at `at` (default the selection's top left, else the
    /// layer's), as it is: what hangs off the layer is cropped. The
    /// selection becomes what landed.
    pub(super) fn bitmap_paste(
        &mut self,
        tag: TagId,
        layer: LayerId,
        at: Option<[i64; 2]>,
    ) -> Result<(), String> {
        self.ensure_bitmap(tag)?;
        let clip = self
            .textures
            .clipboard
            .clone()
            .ok_or("nothing is copied: select pixels and copy them first")?;
        let at = at
            .or_else(|| self.textures.selection.map(|r| [i64::from(r.x), i64::from(r.y)]))
            .unwrap_or([0, 0]);
        let bounds = self.textures.open[&tag]
            .bitmap
            .layer(layer)
            .map(|l| l.canvas.bounds())
            .ok_or_else(|| format!("the bitmap has no layer {layer}"))?;
        let (dest, rgba) = paste(bounds, at[0], at[1], clip.width, clip.height, &clip.rgba)
            .ok_or("the paste lands off the layer")?;
        self.bitmap_action(BitmapAction::Apply {
            tag,
            op: BitmapOp::Import {
                layer,
                rect: Some(dest),
                width: dest.w,
                height: dest.h,
                rgba,
            },
        })?;
        self.textures.selection = Some(dest);
        Ok(())
    }

    /// Writes image `image` of bitmap `tag` (its first face and slice) as
    /// a PNG into `package` (the edit target, else `scratch`) and puts one
    /// `raw` patch for it in the package's list, in the edit strip's
    /// scope: `sources/<name>.png` for image 0, `sources/<name>.image<n>.png`
    /// for another. A second save rewrites the PNG and keeps the patch.
    pub fn save_bitmap_to_package(
        &mut self,
        tag: TagId,
        image: usize,
        package: Option<&str>,
    ) -> Result<PackageSave, String> {
        self.ensure_bitmap(tag)?;
        let open = &self.textures.open[&tag];
        let info = open
            .images
            .get(image)
            .ok_or_else(|| format!("the bitmap has no image {image}"))?;
        if info.kind != "D2" {
            return Err(format!(
                "image {image} is a {} image: a package patch holds one 2D picture; save the map instead",
                info.kind
            ));
        }
        let layer = LayerId::new(image as u32, 0, 0);
        let l = open
            .bitmap
            .layer(layer)
            .ok_or_else(|| format!("the bitmap has no layer {layer}"))?;
        let (w, h) = (l.canvas.width(), l.canvas.height());
        let png = encode_png(w, h, &l.canvas.to_rgba()).map_err(|e| e.to_string())?;
        let tag_key = tag_text(&open.name);
        let name = px::name_of(&tag_key);
        let source = if image == 0 {
            px::source_path(&name)
        } else {
            format!("sources/{name}.image{image}.png")
        };
        let pkg = self.patch_package(package);
        let data = self.data_root();
        if package_dir(&data, &pkg).is_err() && pkg == "scratch" {
            super::package_doc::new(&data, "scratch", "Scratch").map_err(|e| e.to_string())?;
        }
        let dir = package_dir(&data, &pkg).map_err(|e| format!("{e:?}"))?;
        let path = dir.join(&source);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        content::store::write_atomic(&path, &png).map_err(|e| format!("{}: {e}", path.display()))?;
        let maps = self.default_maps(&tag_key);
        let index = image as u32;
        let mut id = String::new();
        self.patches_edit(&pkg, |list| {
            let same = list.iter_mut().find(|p| {
                p.tag == tag_key
                    && p.maps == maps
                    && p.raw.as_ref().is_some_and(|r| r.image.unwrap_or(0) == index)
            });
            match same {
                Some(p) => {
                    id = p.id.clone();
                    if let Some(r) = p.raw.as_mut() {
                        r.source = source.clone();
                    }
                }
                None => {
                    id = patches::next_id(list);
                    list.push(Patch {
                        id: id.clone(),
                        label: Some(format!("{name} image {image} painted")),
                        tag: tag_key.clone(),
                        maps: maps.clone(),
                        on: true,
                        block: Vec::new(),
                        set: Vec::new(),
                        raw: Some(RawOp {
                            image: Some(index),
                            source: source.clone(),
                            was: None,
                        }),
                        new: None,
                        take: None,
                    });
                }
            }
            Ok(())
        })?;
        Ok(PackageSave {
            package: pkg,
            patch: id,
            source,
            width: w,
            height: h,
        })
    }
}

/// The before and after means of a preview, per channel (0 to 255), over
/// the pixels it changes: what `bitmap.adjust.preview` answers.
pub fn preview_means(before: &bitmap_edit::Canvas, after: &bitmap_edit::Canvas, r: Rect) -> Value {
    let mean = |c: &bitmap_edit::Canvas| {
        let (_, rgba) = c.read_rect(r);
        let n = (rgba.len() / 4).max(1) as f64;
        let mut sum = [0f64; 4];
        for p in rgba.chunks_exact(4) {
            for (s, v) in sum.iter_mut().zip(p) {
                *s += f64::from(*v);
            }
        }
        sum.map(|s| (s / n * 100.0).round() / 100.0)
    };
    json!({ "before": mean(before), "after": mean(after) })
}
