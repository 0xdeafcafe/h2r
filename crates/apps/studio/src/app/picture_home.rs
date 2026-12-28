//! Where a package keeps a picture and its smaller copies, and where a save
//! puts them (docs/apps/studio/pixels.md, "Save"). The names are
//! `workspace::picture_names`'s, which keeps two pictures of one name apart.
//!
//! What is open remembers where it was read from, so that a save into
//! another package takes along what of it was never opened.

use std::path::PathBuf;

use ::workspace::picture_names::{Home, Names};
use ::workspace::pixels::{Doc, sidecar_path};
use ::workspace::stored_picture::{Stored, copy_file, settings_file};
use bitmap_edit::{LayerId, Place};
use content::package::Maps;
use hostfs::PathExt;

use super::App;
use super::into_package::package_dir;
use super::own_picture::OwnPicture;

/// The layer that a smaller copy whose layers are not there is in.
const PAINTED: &str = "Painted";

/// A picture's size and its RGBA.
pub(super) type Flat = (u32, u32, Vec<u8>);

/// Whether a picture in a package has layers there: which it is, the level,
/// how often the packages changed, and the answer.
pub(super) type KeptSeen = ((String, Option<String>, u64), bool);

/// Where a package keeps a picture.
#[derive(Clone, Debug)]
pub(super) struct PictureHome {
    pub package: String,
    pub dir: PathBuf,
    pub home: Home,
    /// The package adds the picture: it is no patch on a level's.
    pub item: bool,
}

impl PictureHome {
    fn read(&self, file: &str) -> Option<Vec<u8>> {
        hostfs::read(self.dir.join(file)).ok()
    }

    /// The layers it has there.
    pub fn layers(&self) -> Result<Option<Doc>, String> {
        if !self.home.ours {
            return Ok(None);
        }
        Doc::load(&self.home.name, &|file| self.read(file))
    }

    /// What its settings say of how it is kept, where they say it.
    pub fn stored(&self) -> Option<Stored> {
        let text = String::from_utf8(self.read(&settings_file(&self.home.png))?).ok()?;
        Stored::parse(&text).ok()
    }

    /// Its PNG.
    pub fn flat(&self) -> Option<Flat> {
        self.png(&self.home.png)
    }

    fn png(&self, file: &str) -> Option<Flat> {
        let p = ::workspace::decode_png(&self.read(file)?).ok()?;
        Some((u32::from(p.width), u32::from(p.height), p.rgba))
    }

    /// Smaller copy `copy` as it is there: its layers, else its PNG over
    /// what the full size makes, `made`.
    pub fn copy(&self, copy: u32, made: Option<&Flat>) -> Result<Option<Doc>, String> {
        if self.home.ours {
            let name = format!("{}.copy{copy}", self.home.name);
            let doc = Doc::load(&name, &|file| self.read(file))?;
            if doc.is_some() {
                return Ok(doc);
            }
        }
        let Some(made) = made else {
            return Ok(None);
        };
        let png = self.png(&copy_file(&self.home.png, copy));
        let Some((w, h, rgba)) = png.filter(|p| (p.0, p.1) == (made.0, made.1)) else {
            return Ok(None);
        };
        let mut doc = Doc::new(w, h, made.2.clone())?;
        let picture = doc.picture_mut();
        picture
            .add_pixels(PAINTED, w, h, &rgba, Place::Top)
            .map_err(|e| e.to_string())?;
        picture.forget_history();
        Ok(Some(doc))
    }

    /// Whether the files are the same as `other`'s.
    pub fn is_at(&self, other: &PictureHome) -> bool {
        self.dir == other.dir
            && (&self.home.name, &self.home.png) == (&other.home.name, &other.home.png)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where picture `at` of `tag` is kept: in `package`, else in the one
    /// that adds it, `own`, else in the one that takes the edits.
    pub(super) fn picture_home(
        &self,
        tag: &str,
        at: LayerId,
        package: Option<&str>,
        own: Option<&OwnPicture>,
    ) -> Option<PictureHome> {
        if (at.face, at.slice) != (0, 0) {
            return None;
        }
        let package = package
            .map(str::to_owned)
            .or_else(|| own.map(|own| own.package.clone()))
            .or_else(|| self.kept_bitmap_package(tag, at.image))
            .or_else(|| self.edit_target())?;
        let dir = package_dir(&self.data_root(), &package).ok()?;
        let names = Names::read(&dir).ok()?;
        let item = || Some((names.item(tag).filter(|_| at.image == 0)?, true));
        let patch = || Some((names.patch(tag, at.image, self.loaded_map())?, false));
        let is_own = own.is_some_and(|own| own.package == package);
        let (home, item) = if is_own {
            item().or_else(patch)
        } else {
            patch().or_else(item)
        }?;
        Some(PictureHome {
            package,
            dir,
            home,
            item,
        })
    }

    /// A bitmap source that replaces the map's own image can be read as
    /// soon as it is kept, without a map rebuild.
    fn kept_bitmap_package(&self, tag: &str, image: u32) -> Option<String> {
        let map = self.loaded_map()?;
        let path = tag.strip_prefix("bitm:").unwrap_or(tag);
        let set = self.package_set();
        set.on.iter().rev().filter(|entry| matches!(entry.origin, ::workspace::Origin::Local(_))).find_map(|entry| {
            let package = &entry.loaded.package;
            package.manifest.items.iter().any(|item| {
                item.kind == content::package::Kind::Bitmap
                    && item.like == Some(image)
                    && item.maps.takes(map)
                    && item.tag.as_deref().is_some_and(|tag| tag.eq_ignore_ascii_case(path))
            }).then(|| package.name().to_owned())
        })
    }

    /// The receipt beside the picture says whether a Halo picture helped make it.
    pub(crate) fn picture_made_from_halo(&self, bitmap: &str, image: u32, package: Option<&str>) -> bool {
        let path = bitmap.strip_prefix("bitm:").unwrap_or(bitmap);
        let set = self.package_set();
        let receipt = set.on.iter().rev()
            .filter(|entry| package.is_none_or(|pkg| entry.loaded.package.name() == pkg))
            .find_map(|entry| {
                let item = entry.loaded.package.manifest.items.iter().rev().find(|item| {
                    item.kind == content::package::Kind::Bitmap
                        && item.like.unwrap_or(0) == image
                        && item.tag.as_deref().is_some_and(|tag| tag.eq_ignore_ascii_case(path))
                        && self.loaded_map().is_none_or(|map| item.maps.takes(map))
                })?;
                let source = item.source.as_deref()?;
                let stem = source.strip_suffix(".png").unwrap_or(source);
                Some(entry.loaded.files.get(&format!("{stem}.provenance.json")))
            }).flatten();
        receipt.and_then(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok())
            .is_some_and(|receipt| receipt["made_from_halo_picture"] == true)
    }

    /// Where picture `at` of `tag`, which is open, was read from.
    pub(super) fn picture_home_of(&self, tag: &str, at: LayerId) -> Option<PictureHome> {
        let kept = self.pixels.homes.get(&(tag.to_owned(), at)).cloned();
        kept.or_else(|| self.picture_home(tag, at, None, self.own_picture_of(tag).as_ref()))
    }

    /// The package that picture `at` of `tag`, which is open, was read from.
    pub(super) fn picture_package(&self, tag: &str, at: LayerId) -> Option<String> {
        let home = self.pixels.homes.get(&(tag.to_owned(), at))?;
        Some(home.package.clone())
    }

    /// Where a save puts image `image` of `tag`, which a patch of `package`
    /// changes in `maps`, and where the package has it now.
    pub(super) fn picture_goes(
        &self,
        tag: &str,
        image: u32,
        package: &str,
        maps: &Maps,
    ) -> Result<(PictureHome, Option<PictureHome>), String> {
        let dir = package_dir(&self.data_root(), package).map_err(|e| format!("{e:?}"))?;
        let names = Names::read(&dir)?;
        let at = |home: Home| PictureHome {
            package: package.to_owned(),
            dir: dir.clone(),
            home,
            item: false,
        };
        let name = names.for_patch(tag, image, maps);
        let to = Home {
            png: ::workspace::pixels::source_path(&name),
            name,
            ours: true,
        };
        Ok((at(to), names.held(tag, image, maps).map(at)))
    }

    /// Where a save puts `own`.
    pub(super) fn own_picture_goes(&self, own: &OwnPicture) -> Result<PictureHome, String> {
        let dir = package_dir(&self.data_root(), &own.package)
            .map_err(|e| super::new_asset::keep_words(&e))?;
        let name = Names::read(&dir)?.for_item(&own.tag);
        let png = own.source.clone();
        let home = Home {
            name,
            png,
            ours: true,
        };
        Ok(PictureHome {
            package: own.package.clone(),
            dir,
            home,
            item: true,
        })
    }

    /// Whether the package that takes the edits has layers of `tag`'s
    /// picture.
    pub(super) fn picture_is_kept(&self, tag: &str) -> bool {
        let level = self.loaded_map().map(str::to_owned);
        let of = (tag.to_owned(), level, self.package_sets.rev());
        let mut seen = self.pixels.kept_seen.borrow_mut();
        if let Some((was, kept)) = &*seen
            && *was == of
        {
            return *kept;
        }
        let home = self.picture_home(tag, LayerId::default(), None, None);
        let kept = home.is_some_and(|h| {
            let list = h.dir.join(sidecar_path(&h.home.name));
            h.home.ours && list.fs_is_file()
        });
        *seen = Some((of, kept));
        kept
    }

    /// The PNG that the picture in front was saved to, and the list of its
    /// layers.
    pub(crate) fn picture_files(&self) -> Option<(String, String)> {
        let tag = self.pixels.tag.clone()?;
        let home = &self.pixels.homes.get(&(tag, self.pixels.at))?.home;
        Some((home.png.clone(), sidecar_path(&home.name)))
    }
}
