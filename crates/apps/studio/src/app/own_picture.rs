//! A picture that a package adds itself
//! (docs/apps/studio/design/picture.md, "New"): a `bitmap` item with a PNG
//! for its source, open as a document of its own with no map. It is painted
//! as any other picture is (`super::pixels`), and its save writes the PNG
//! the item names, with its layers beside it.

use std::path::Path;

use ::workspace::added_tag;
use ::workspace::importer::{Options, PngImporter};
use bitmap_edit::{LayerId, encode_png};
use content::package::Kind as ItemKind;

use super::assets::SourceView;
use super::new_asset::keep_words;
use super::package_doc::relock;
use super::pixels::{file_name, tag_text};
use super::sound_import::{import_bytes, package_dir};
use super::{App, Doc};

/// The item of a package that a picture is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnPicture {
    pub package: String,
    /// Its tag as `bitm:<path>`.
    pub tag: String,
    /// Its PNG in the package.
    pub source: String,
    /// `item:<package>:<number>`.
    pub item: String,
}

impl App {
    /// The picture document `doc` is, when it is one that a package adds.
    pub(crate) fn own_picture(&self, doc: Doc) -> Option<OwnPicture> {
        let asset = self.source_asset(doc)?;
        let SourceView::Picture(source) = &asset.view else {
            return None;
        };
        Some(OwnPicture {
            package: asset.package.clone(),
            tag: tag_text(&asset.key.as_ref()?.path),
            source: source.clone(),
            item: asset.id.clone(),
        })
    }

    /// The item that adds `tag`: the one open, else one of a package that is
    /// on, where the open map has no such bitmap.
    pub(super) fn own_picture_of(&self, tag: &str) -> Option<OwnPicture> {
        let mut open =
            (0..self.source_assets.len()).filter_map(|n| self.own_picture(Doc::SourceAsset(n)));
        if let Some(own) = open.find(|own| own.tag.eq_ignore_ascii_case(tag)) {
            return Some(own);
        }
        if self.pixels.live.is_some() && self.pixels.tag.as_deref() == Some(tag) {
            return None;
        }
        let set = self.package_set();
        set.on.iter().find_map(|entry| {
            let package = &entry.loaded.package;
            let n = package.manifest.items.iter().position(|item| {
                item.kind == ItemKind::Bitmap
                    && added_tag(item)
                        .is_some_and(|key| tag_text(&key.path).eq_ignore_ascii_case(tag))
            })?;
            Some(OwnPicture {
                package: package.name().to_owned(),
                tag: tag.to_owned(),
                source: package.manifest.items[n].source.clone()?,
                item: format!("item:{}:{n}", package.name()),
            })
        })
    }

    /// The pixels of the PNG that adds `tag`: its size and its RGBA.
    pub(super) fn own_pixels(&self, tag: &str) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        let Some(own) = self.own_picture_of(tag) else {
            return Ok(None);
        };
        // A package that is built in has no files to read.
        let Ok(dir) = package_dir(&self.data_root(), &own.package) else {
            return Ok(None);
        };
        let path = dir.join(&own.source);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let p = ::workspace::decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some((u32::from(p.width), u32::from(p.height), p.rgba)))
    }

    /// Has the picture of document `doc` in front, for its page.
    pub(crate) fn own_picture_show(&mut self, doc: Doc) -> Result<(), String> {
        let own = self.own_picture(doc).ok_or("this picture is closed")?;
        self.picture_open(&own.tag, LayerId::default(), Some(&own.package))?;
        if self.pixels.doc.is_none() {
            return Err("its file did not read".into());
        }
        self.pixels_follow();
        Ok(())
    }

    /// The PNG that a save of `tag` wrote, when what it went to, `id`, is an
    /// item of its own and no patch.
    pub(crate) fn own_picture_saved(&self, tag: &str, id: &str) -> Option<String> {
        self.own_picture_of(tag)
            .filter(|own| own.item == id)
            .map(|own| own.source)
    }

    /// Whether the picture of document `doc` has a step to undo, and one to
    /// make again.
    pub(super) fn own_picture_can(&self, doc: Doc) -> (bool, bool) {
        let front = self.pixels.tag.as_deref();
        match (self.own_picture(doc), &self.pixels.doc) {
            (Some(own), Some(d)) if front == Some(own.tag.as_str()) => {
                (d.undo_len() > 0, d.redo_len() > 0)
            }
            _ => (false, false),
        }
    }

    /// Adds a picture to the local package `package` as the bitmap at
    /// `path`, and opens it.
    pub(crate) fn own_picture_new(
        &mut self,
        package: &str,
        path: &str,
        (width, height): (u32, u32),
        rgba: &[u8],
    ) -> Result<Doc, String> {
        let png = encode_png(width, height, rgba).map_err(|e| e.to_string())?;
        let options = Options {
            tag: path.to_owned(),
            class: None,
        };
        let file = Path::new("picture.png");
        let made = import_bytes(
            &PngImporter,
            &self.data_root(),
            file,
            &png,
            package,
            &options,
        )
        .map_err(|e| keep_words(&e))?;
        let item = made["item"]
            .as_u64()
            .ok_or("the package did not say where it went")?;
        self.own_picture_go(package, item)
    }

    /// Opens item `item` of `package`, a picture that was just added.
    pub(crate) fn own_picture_go(&mut self, package: &str, item: u64) -> Result<Doc, String> {
        self.packages_changed();
        self.refresh_package_document();
        let id = format!("item:{package}:{item}");
        let opened = self.open_source_asset(&id, true);
        let at = self
            .source_assets
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.id == id));
        match at {
            Some(n) if opened => Ok(Doc::SourceAsset(n)),
            _ => Err(format!("{id} was written and did not open")),
        }
    }

    /// [`super::Action::SavePicture`]: writes the picture of document `doc`
    /// into its package.
    pub(super) fn save_own_picture(&mut self, doc: Doc) {
        let Some(own) = self.own_picture(doc) else {
            return;
        };
        match self.write_own_picture(&own) {
            Ok(()) => self.info(format!("Saved {} in {}", own.source, own.package)),
            Err(why) => self.error(why),
        }
    }

    /// Writes what the layers show to the PNG of `own`, and the layers under
    /// `sources/`.
    pub(super) fn write_own_picture(&mut self, own: &OwnPicture) -> Result<(), String> {
        let at = LayerId::default();
        let (doc, _) = self.pixels.find(&own.tag, at).ok_or("no picture is open")?;
        let mut files = doc.files(&file_name(&own.tag, at.image))?;
        files
            .first_mut()
            .ok_or("no picture to save")?
            .0
            .clone_from(&own.source);
        let dir = package_dir(&self.data_root(), &own.package).map_err(|e| keep_words(&e))?;
        super::pixels::write_files(&dir, &files)?;
        relock(&dir).map_err(|e| e.to_string())?;
        if let Some((doc, _)) = self.pixels.find(&own.tag, at) {
            doc.mark_saved();
        }
        self.packages_changed();
        self.refresh_package_document();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bitmap_edit::Place;

    use super::*;

    struct Temp(std::path::PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn app(name: &str) -> (Temp, App) {
        let t = Temp(
            std::env::temp_dir().join(format!("h2s-own-picture-{name}-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&t.0);
        let dir = t.0.join("data/packages/mine");
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\n";
        std::fs::write(dir.join("package.toml"), manifest).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        (t, app)
    }

    #[test]
    fn a_new_picture_is_painted_saved_and_read_again_with_no_map() {
        let (t, mut app) = app("paints");
        let doc = app
            .own_picture_new("mine", r"textures\temple_moss", (8, 4), &[9; 8 * 4 * 4])
            .unwrap();
        assert_eq!(app.doc_title(doc), "temple_moss");
        app.own_picture_show(doc).unwrap();
        assert_eq!(
            app.pixels.tag.as_deref(),
            Some(r"bitm:textures\temple_moss")
        );
        assert!(!app.doc_dirty(doc) && app.pixels.live.is_none());
        let red = [255, 0, 0, 255];
        app.picture_edit(None, |d| {
            d.add_pixels("Red", 8, 4, &red.repeat(8 * 4), Place::Top)
        })
        .unwrap();
        assert!(app.doc_dirty(doc) && app.doc_can(doc).0);
        app.undo_redo_doc(doc, true);
        assert_eq!(app.pixels.canvas().unwrap().pixel(1, 1), [9; 4]);
        app.undo_redo_doc(doc, false);
        assert_eq!(app.pixels.canvas().unwrap().pixel(1, 1), red);
        app.save_own_picture(doc);
        assert!(!app.doc_dirty(doc));
        let own = app.own_picture(doc).unwrap();
        let png = std::fs::read(t.0.join("data/packages/mine").join(&own.source)).unwrap();
        assert_eq!(::workspace::decode_png(&png).unwrap().rgba[..4], red);
        // Closed and opened from the Library, it is the same picture.
        app.pixels.forget(&own.tag);
        app.close_doc(doc);
        assert!(app.open_source_asset(&own.item, false));
        let again = app.visible_doc().unwrap();
        app.own_picture_show(again).unwrap();
        assert_eq!(app.pixels.canvas().unwrap().pixel(1, 1), red);
    }

    #[test]
    fn two_pictures_do_not_take_one_name() {
        let (_t, mut app) = app("names");
        app.own_picture_new("mine", r"textures\moss", (4, 4), &[0; 64])
            .unwrap();
        assert!(
            app.own_picture_new("mine", r"textures\moss", (4, 4), &[0; 64])
                .is_err()
        );
        assert!(
            app.own_picture_new("gone", r"textures\moss", (4, 4), &[0; 64])
                .is_err()
        );
    }
}
