//! A picture that a package adds itself
//! (docs/apps/studio/design/picture.md, "A picture of a package"): a
//! `bitmap` item with a PNG for its source, open as a document of its own
//! with no map. It is painted as any other picture is (`super::pixels`), and
//! its save writes the PNG the item names, with its layers beside it.

use std::path::Path;

use ::workspace::added_tag;
use ::workspace::importer::{Options, PngImporter};
use ::workspace::rename::{names, rename_picture};
use ::workspace::stored_picture::keep;
use bitmap_edit::{LayerId, encode_png};
use content::package::Kind as ItemKind;

use super::into_package::{import_bytes, package_dir};
use super::new_asset::{keep_tag, keep_words};
use super::pixels::{kept, tag_text};
use super::source_asset::{SourceView, source_asset};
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

impl OwnPicture {
    /// Which of its package's items it is.
    pub(super) fn index(&self) -> Result<usize, String> {
        let n = self.item.rsplit(':').next().and_then(|n| n.parse().ok());
        n.ok_or_else(|| "this picture is no item of a package".to_owned())
    }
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
        crate::perf::reads_files("a picture of a package");
        let bytes = hostfs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let p = ::workspace::decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some((u32::from(p.width), u32::from(p.height), p.rgba)))
    }

    /// Has the picture of document `doc` in front, for its page.
    pub(crate) fn own_picture_show(&mut self, doc: Doc) -> Result<(), String> {
        let own = self.own_picture(doc).ok_or("this picture is closed")?;
        // A smaller copy of it stays.
        if !self.copy_in_front(&own.tag, LayerId::default()) {
            self.picture_open(&own.tag, LayerId::default(), Some(&own.package))?;
        }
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

    /// Calls the picture of document `doc` `name`, in the folder it is in or
    /// by its whole path. What of its own package names it follows, and what
    /// is painted and not saved stays so. Answers what was done, in words.
    pub(crate) fn own_picture_rename(&mut self, doc: Doc, name: &str) -> Result<String, String> {
        let own = self.own_picture(doc).ok_or("this picture is closed")?;
        if self.picture_painting() {
            return Err("a stroke is being painted: finish it first".into());
        }
        let from = own.tag.split_once(':').map_or(own.tag.as_str(), |(_, p)| p);
        let to = if name.contains(['\\', '/']) {
            self.own_path(Some(&own.package), name.trim())?
        } else if name.trim().is_empty() {
            return Err("a picture needs a name".into());
        } else {
            keep_tag(from, name)?
        };
        if to == from {
            return Ok(String::new());
        }
        let index = own.index()?;
        let dir = package_dir(&self.data_root(), &own.package).map_err(|e| keep_words(&e))?;
        let done = rename_picture(&dir, index, &to).map_err(|e| e.to_string())?;
        self.pixels.called(&own.tag, &tag_text(&done.tag));
        self.packages_changed();
        self.refresh_package_document();
        if let (Doc::SourceAsset(n), Some(asset)) =
            (doc, source_asset(&self.data_root(), &own.package, index))
        {
            self.source_assets[n] = Some(asset);
        }
        let mut words = format!("It is {} now", content::package::short_path(&done.tag));
        if !done.named.is_empty() {
            words += &format!(
                ", and {} that named it follow",
                count(done.named.len(), "file")
            );
        }
        let left = self.packages_naming(from, &own.package);
        if !left.is_empty() {
            words += &format!(
                ". {} still names it as it was: {}",
                count(left.len(), "other package"),
                left.join(", ")
            );
        }
        Ok(words)
    }

    /// Calls the picture that a package adds as `tag` `name`
    /// ([`App::own_picture_rename`]). Answers it as it is then.
    pub(crate) fn own_picture_called(
        &mut self,
        tag: &str,
        name: &str,
    ) -> Result<(OwnPicture, String), String> {
        let own = self
            .own_picture_of(tag)
            .ok_or_else(|| format!("{tag} is not a picture a package adds"))?;
        let at = |app: &App| {
            app.source_assets
                .iter()
                .position(|s| s.as_ref().is_some_and(|s| s.id == own.item))
        };
        if at(self).is_none() && !self.open_source_asset(&own.item, false) {
            return Err(format!("{} did not open", own.item));
        }
        let doc = Doc::SourceAsset(at(self).ok_or("this picture is closed")?);
        let said = self.own_picture_rename(doc, name)?;
        let own = self.own_picture(doc).ok_or("this picture is closed")?;
        Ok((own, said))
    }

    /// The other packages that are on and name the bitmap at `path`.
    fn packages_naming(&self, path: &str, but: &str) -> Vec<String> {
        let set = self.package_set();
        let packages = set.on.iter().map(|entry| &entry.loaded);
        packages
            .filter(|loaded| loaded.package.name() != but)
            .filter(|loaded| {
                let texts = loaded
                    .files
                    .values()
                    .filter_map(|b| std::str::from_utf8(b).ok());
                texts.into_iter().any(|text| names(text, path))
            })
            .map(|loaded| loaded.package.name().to_owned())
            .collect()
    }

    /// [`super::Action::SavePicture`]: writes the picture of document `doc`
    /// into its package.
    pub(super) fn save_own_picture(&mut self, doc: Doc) {
        let Some(own) = self.own_picture(doc) else {
            return;
        };
        match self.save_picture(&own.tag, LayerId::default(), Some(&own.package), None) {
            Ok(_) => self.info(format!("Saved {} in {}", own.source, own.package)),
            Err(why) => self.error(why),
        }
    }

    /// Writes what the layers show to the PNG of `own`, the layers under
    /// `sources/`, and its smaller copies that are painted.
    pub(super) fn write_own_picture(&mut self, own: &OwnPicture) -> Result<(), String> {
        let at = LayerId::default();
        let to = self.own_picture_goes(own)?;
        let (doc, _) = self
            .pixels
            .find(&own.tag, at, 0)
            .ok_or("no picture is open")?;
        let mut files = doc.files_of(&to.home.name, &own.tag)?;
        let flat = kept(doc).ok_or("the picture could not be drawn")?;
        files
            .first_mut()
            .ok_or("no picture to save")?
            .0
            .clone_from(&own.source);
        let mut beside = self.own_files(own, &to, &flat)?;
        beside.write.extend(files);
        keep(&to.dir, own.index()?, beside).map_err(|e| e.to_string())?;
        self.copies_saved(&own.tag, at);
        self.pixels.homes.insert((own.tag.clone(), at), to);
        self.packages_changed();
        self.refresh_package_document();
        Ok(())
    }
}

/// `n` of `what`, in words.
fn count(n: usize, what: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {what}{s}")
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
        let manifest = "[package]\nformat = 1\nid = \"mine\"\nname = \"mine\"\nspace = \"mine-00000001\"\n";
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
            Some(r"bitm:halo2\user\mine-00000001\textures\temple_moss")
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
    fn a_picture_is_renamed_with_its_layers_and_what_is_not_saved() {
        let (t, mut app) = app("rename");
        let doc = app
            .own_picture_new("mine", r"textures\moss", (4, 4), &[9; 64])
            .unwrap();
        app.own_picture_show(doc).unwrap();
        let red = [255, 0, 0, 255];
        let put = |app: &mut App, name: &str| {
            app.picture_edit(None, |d| {
                d.add_pixels(name, 4, 4, &red.repeat(16), Place::Top)
            })
            .unwrap();
        };
        put(&mut app, "One");
        app.save_own_picture(doc);
        put(&mut app, "Two");

        assert!(app.own_picture_rename(doc, " ").is_err());
        assert!(app.own_picture_rename(doc, "a b").is_err());
        let said = app.own_picture_rename(doc, "lichen").unwrap();
        assert!(said.contains(r"textures\lichen"), "{said}");
        let own = app.own_picture(doc).unwrap();
        assert_eq!(own.tag, r"bitm:halo2\user\mine-00000001\textures\lichen");
        assert_eq!(own.source, "bitmaps/lichen.png");
        assert_eq!(app.doc_title(doc), "lichen");
        // The page has the same picture in front, with what was painted.
        app.own_picture_show(doc).unwrap();
        let layers = app.pixels.doc.as_ref().unwrap().layers().len();
        assert!(app.doc_dirty(doc) && layers == 3);
        // What was saved is under the new name alone.
        app.pixels.forget(&own.tag);
        app.own_picture_show(doc).unwrap();
        assert_eq!(app.pixels.doc.as_ref().unwrap().layers().len(), 2);
        let there = |file: &str| t.0.join("data/packages/mine").join(file).exists();
        assert!(there("bitmaps/lichen.png") && !there("bitmaps/moss.png"));
        assert!(!there("sources/moss.pixels.json"));
        // Its old name is free again, and the new one is taken.
        let next = app
            .own_picture_new("mine", r"textures\moss", (4, 4), &[0; 64])
            .unwrap();
        assert!(app.own_picture_rename(next, "lichen").is_err());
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
