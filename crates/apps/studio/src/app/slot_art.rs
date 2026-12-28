//! A material slot as the picker reads it, from the open map: the
//! shader's bitmap slot, the bitmap it names and that bitmap's images, and
//! the slot's image as pixels (`import.slot`, `slot.preview`;
//! `workspace::slot_art`, docs/tools/workspace/tag-workspace.md, "Art into a
//! material slot").
use ::workspace::Picture;
use ::workspace::slot_art::{BitmapFacts, SlotFacts};
use bitmap_edit::LayerId;
use map::TagId;

use super::App;
use super::shader::{SlotKind, SlotValue};
use super::textures::BitmapAction;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The facts of bitmap slot `slot` of shader `shader`, read with the
    /// document's edits.
    pub fn slot_facts(&mut self, shader: TagId, slot: usize) -> Result<SlotFacts, String> {
        let read = self.shader_read(shader)?;
        let name = |app: &App, id: TagId| -> Result<String, String> {
            app.shown_tags()
                .tag(id)
                .map(|t| t.name.clone())
                .ok_or_else(|| format!("tag {id:?} is not in the open scenario"))
        };
        let shader_path = name(self, shader)?;
        let slots = read.slots(SlotKind::Bitmap);
        let (bitmap, image) = match slots.get(slot).map(|s| s.value) {
            Some(SlotValue::Bitmap { bitmap, image }) => {
                (Some(bitmap).filter(|b| *b != TagId::NULL), image)
            }
            _ => (None, 0),
        };
        let count = slots.len();
        let bitmap = bitmap
            .map(|id| name(self, id).and_then(|path| self.bitmap_facts(&path)))
            .transpose()?;
        Ok(SlotFacts {
            shader: shader_path,
            slot,
            slots: count,
            bitmap,
            image,
        })
    }

    /// The facts of a bitmap that is a slot of its own, not a shader's: a
    /// HUD or interface picture, image `image` of it, drawn at native size.
    pub fn slot_bitmap_facts(&mut self, bitmap: &str, image: usize) -> Result<SlotFacts, String> {
        let tag = self.resolve_bitmap(bitmap)?;
        let path = self
            .shown_tags()
            .tag(tag)
            .map(|t| t.name.clone())
            .ok_or_else(|| format!("{bitmap}: not in the open scenario"))?;
        Ok(SlotFacts {
            shader: String::new(),
            slot: 0,
            slots: 1,
            bitmap: Some(self.bitmap_facts(&path)?),
            image: i32::try_from(image).map_err(|_| "image: too large".to_owned())?,
        })
    }

    /// A bitmap's images as the picker reads them. A bitmap with an image
    /// added in Studio and not saved is refused: the package's indices
    /// count from the saved map.
    fn bitmap_facts(&mut self, path: &str) -> Result<BitmapFacts, String> {
        self.sync_textures();
        let tag = self.resolve_bitmap(path)?;
        self.ensure_bitmap(tag)?;
        let open = &self.textures.open[&tag];
        let mut images = Vec::new();
        for info in &open.images {
            if info.added.is_some() {
                return Err(format!(
                    "{path} has images added in ick that are not saved: save the map first, so the package's indices count from the saved images"
                ));
            }
            if let Some(why) = &info.error {
                return Err(format!(
                    "image {} of {path} did not decode: {why}",
                    info.index
                ));
            }
            images.push(
                info.source
                    .clone()
                    .ok_or_else(|| format!("image {} of {path} has no record", info.index))?,
            );
        }
        Ok(BitmapFacts {
            path: path.to_owned(),
            images,
        })
    }

    /// Image `image` of bitmap `bitmap` of the open map at its own size, by
    /// the Textures tool's own export (to `scratch`, a PNG outside Git).
    pub fn slot_picture(
        &mut self,
        bitmap: &str,
        image: usize,
        scratch: &std::path::Path,
    ) -> Result<Picture, String> {
        let tag = self.resolve_bitmap(bitmap)?;
        self.ensure_bitmap(tag)?;
        self.bitmap_action(BitmapAction::Select { tag, image })?;
        self.bitmap_action(BitmapAction::Export {
            tag,
            layer: LayerId::new(image as u32, 0, 0),
            mip: 0,
            path: scratch.to_owned(),
        })?;
        let bytes = std::fs::read(scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
        ::workspace::decode_png(&bytes).map_err(|e| format!("{}: {e}", scratch.display()))
    }
}
