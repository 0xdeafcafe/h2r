//! What `bitmap.*` does beyond the paint tools
//! (docs/apps/studio/texture-editor.md): the clipboard of the rectangle
//! selection, the recent colours, the live preview of an adjustment, the
//! save cost of a size and format, and the save
//! of a painted image into a package as a `raw` patch.
//!
//! Every pixel edit here is a [`bitmap_edit::BitmapOp`] performed through
//! [`super::textures::BitmapAction::Apply`], the step `bitmap.*` takes, so
//! the level view and a paired game follow it as they follow a stroke
//! (`viewport::paint`, `play::raw_sync`).

use ::workspace::pixels as px;
use assets::write::Reshape;
use bitmap_edit::{BitmapOp, Channels, LayerId, Rect, encode_png, paste};
use map::TagId;
use serde_json::{Value, json};
use tags::{PixelFormat, TextureKind};

use super::App;
use super::picture_home::PictureHome;
use super::pixels::{ELSEWHERE, kept, tag_text};
use super::textures::{BitmapAction, Textures};

/// How many recent colours the swatches keep.
pub const RECENT: usize = 12;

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

#[cfg_attr(test, heard_macro::heard)]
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
        let asked = want.or_else(|| self.textures.wanted(tag, image));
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
    pub(super) fn bitmap_op_preview(&mut self, preview: Option<(TagId, BitmapOp)>) -> Result<(), String> {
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
    /// Layers that the package has of it stay, with this over them.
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
        if let Some(why) = &info.locked {
            return Err(format!("image {image} is not written: {why}"));
        }
        let layer = LayerId::new(image as u32, 0, 0);
        let l = open
            .bitmap
            .layer(layer)
            .ok_or_else(|| format!("the bitmap has no layer {layer}"))?;
        let canvas = self.textures.at_its_size(tag, image).unwrap_or(&l.canvas).clone();
        let asked = self.textures.wanted(tag, image).map(|r| (r.width, r.height));
        let (w, h) = asked.unwrap_or((canvas.width(), canvas.height()));
        let apart = self.alpha_apart(&open.name, tag, image);
        let (_, rgba) = bitmap_edit::resample_part(&canvas, canvas.bounds(), (w, h), apart).map_err(|e| e.to_string())?;
        let png = encode_png(w, h, &rgba).map_err(|e| e.to_string())?;
        let flat = bitmap_edit::Canvas::from_rgba(w, h, &rgba).map_err(|e| e.to_string())?;
        let tag_key = tag_text(&open.name);
        let pkg = self.picture_target(package)?;
        let maps = self.picture_maps(&tag_key, &pkg);
        let (to, there) = self.picture_goes(&tag_key, image as u32, &pkg, &maps)?;
        let source = to.home.png.clone();
        let mut files = vec![(source.clone(), png)];
        // The layers that are there are of the picture as it was: this goes
        // over them.
        if let Some(mut doc) = there.as_ref().map(PictureHome::layers).transpose()?.flatten() {
            let size = (canvas.width(), canvas.height());
            if (doc.width(), doc.height()) == size {
                let r = kept(&doc).map_or(canvas.bounds(), |was| canvas.changed_rect(&was));
                if !r.is_empty() {
                    let (r, now) = canvas.read_rect(r);
                    doc.picture_mut().take_in(ELSEWHERE, r, &now).map_err(|e| e.to_string())?;
                }
            } else {
                doc = px::Doc::new(w, h, rgba)?;
            }
            files.extend(doc.files_of(&to.home.name, &tag_key)?.into_iter().skip(1));
        }
        // The smaller copies painted before are made from this picture now.
        let from: Vec<PictureHome> = self.picture_home_of(&tag_key, layer).into_iter().chain(there).collect();
        let beside = self.patch_files(&tag_key, layer, &from, &to, &flat)?;
        let id = self.put_picture(&pkg, &tag_key, image as u32, &maps, &files, beside)?;
        if let Some(home) = self.pixels.homes.get_mut(&(tag_key, layer)) {
            *home = to;
        }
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
