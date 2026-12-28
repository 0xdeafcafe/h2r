//! The destination's authored bitmap items and their saved PNGs.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::workspace::{GameSet, added_tag};
use content::package::{Item, Kind, MANIFEST_FILE, Manifest};
use hostfs::PathExt;

use crate::app::map_pack::Picture;
use crate::app::new_asset::{AssetKind, KINDS, keep_tag, name_from};
use crate::app::pixels::tag_text;
use crate::app::{App, tag_api};
use crate::ui::kit::card::{PICTURE_ROW, SMALL_PICTURE};
use crate::ui::kit::tokens::space;
use crate::ui::screens::parts::leaf;
use crate::ui::screens::picture::kind_of;

pub(super) struct Destination {
    pub name: String,
    pub dir: PathBuf,
    pub pictures: Option<Vec<PackagePicture>>,
}

impl Destination {
    pub(super) fn read(set: &GameSet, package: &str) -> Option<Self> {
        let local = set.listed.iter().find(|row| row.id == package && row.dir.is_some())?;
        let dir = PathBuf::from(local.dir.as_deref()?);
        let pictures = match set.on.iter().find(|entry| entry.loaded.package.name() == package) {
            Some(entry) => Some(pictures_in(&dir, &entry.loaded.package.manifest)),
            // A destination can be switched off and still hold pictures.
            None => manifest(&dir).ok().map(|manifest| pictures_in(&dir, &manifest)),
        };
        Some(Self { name: local.name.clone(), dir, pictures })
    }
}

pub(super) struct PackagePicture {
    pub index: usize,
    pub tag: String,
    source: PathBuf,
    cached: OnceCell<Option<Preview>>,
}

pub(super) struct Preview {
    pub size: [u32; 2],
    pub thumbnail: Arc<Picture>,
}

fn manifest(dir: &Path) -> Result<Manifest, String> {
    let file = dir.join(MANIFEST_FILE);
    let text = hostfs::read_to_string(&file).map_err(|why| format!("{}: {why}", file.display()))?;
    Manifest::from_toml(&text).map_err(|why| format!("{}: {why}", file.display()))
}

/// The same bitmap items as the maker's reference picker: pictures a
/// package adds and can open on their own, without a level.
fn authored(item: &Item) -> Option<(String, &str)> {
    if item.kind != Kind::Bitmap {
        return None;
    }
    Some((added_tag(item)?.path, item.source.as_deref()?))
}

fn pictures_in(dir: &Path, manifest: &Manifest) -> Vec<PackagePicture> {
    let mut pictures: Vec<_> = manifest.items.iter().enumerate().filter_map(|(index, item)| {
        let (tag, source) = authored(item)?;
        Some(PackagePicture { index, tag, source: dir.join(source), cached: OnceCell::new() })
    }).collect();
    pictures.sort_by_cached_key(|picture| (leaf(&picture.tag).to_ascii_lowercase(), picture.tag.clone()));
    pictures
}

impl PackagePicture {
    pub(super) fn read_preview(&self) {
        self.cached.get_or_init(|| {
            let bytes = hostfs::read(&self.source).ok()?;
            let png = ::workspace::decode_png(&bytes).ok()?;
            let size = [u32::from(png.width), u32::from(png.height)];
            let image = image::RgbaImage::from_raw(size[0], size[1], png.rgba)?;
            // The kit's card stretches its texture to fill the well. Fit
            // into a transparent backing at the well's aspect ratio first.
            let [width, height] = [SMALL_PICTURE[0] + space::ICON, PICTURE_ROW - 2.0 * space::ICON]
                .map(|side| (2.0 * side) as u32);
            let fitted = image::imageops::thumbnail(&image, width, height);
            let mut backing = image::RgbaImage::new(width, height);
            let x = i64::from((width - fitted.width()) / 2);
            let y = i64::from((height - fitted.height()) / 2);
            image::imageops::replace(&mut backing, &fitted, x, y);
            let thumbnail = Arc::new(Picture { width, height, rgba: backing.into_raw() });
            Some(Preview { size, thumbnail })
        });
    }

    pub(super) fn preview(&self) -> Option<&Preview> {
        self.cached.get()?.as_ref()
    }

    pub(super) fn preview_failed(&self) -> bool {
        self.cached.get().is_some_and(Option::is_none)
    }

    pub(super) fn kind(&self) -> &'static AssetKind {
        &KINDS[kind_of(&self.tag)]
    }

    /// Look up the tag and its file again. A manifest can change while a
    /// menu is open, including the item numbers used to open pictures.
    fn current(&self, dir: &Path) -> Result<(Manifest, usize), String> {
        let manifest = manifest(dir)?;
        let index = manifest.items.iter().position(|item| {
            authored(item).is_some_and(|(tag, source)| tag == self.tag && dir.join(source) == self.source)
        }).ok_or_else(|| format!("The package no longer holds {}", self.tag))?;
        Ok((manifest, index))
    }

    pub(super) fn open(&self, app: &mut App, package: &str, dir: &Path) -> Result<(), String> {
        let (_, index) = self.current(dir)?;
        if !app.open_source_asset(&format!("item:{package}:{index}"), true) {
            return Err(format!("The picture {} did not open", self.source.display()));
        }
        Ok(())
    }

    pub(super) fn blank(&self, app: &mut App, package: &str, dir: &Path) -> Result<(), String> {
        let [w, h] = self.preview().ok_or("The package's picture file could not be read")?.size;
        bitmap_edit::check_size(w, h).map_err(|why| why.to_string())?;
        let (manifest, _) = self.current(dir)?;
        let kind = kind_of(&self.tag);
        let tag = free_name(app, &manifest, dir, &self.tag, &KINDS[kind])?;
        app.own_picture_new(package, &tag, (w, h), &vec![0; w as usize * h as usize * 4])?;
        Ok(())
    }
}

fn free_name(app: &App, manifest: &Manifest, dir: &Path, from: &str, kind: &AssetKind) -> Result<String, String> {
    let base = format!("{}_blank", name_from(leaf(from)));
    let example = format!("{}\\picture", kind.folder);
    for number in 1..=50 {
        let name = if number == 1 { base.clone() } else { format!("{base}_{number}") };
        let tag = keep_tag(&example, &name)?;
        let file = format!("bitmaps/{name}.png");
        let occupied = manifest.items.iter().any(|item| {
            item.source.as_deref().is_some_and(|source| source.eq_ignore_ascii_case(&file))
                || added_tag(item).is_some_and(|key| key.group.0 == *b"bitm" && key.path.eq_ignore_ascii_case(&tag))
        });
        if !occupied
            && !dir.join(file).fs_exists()
            && tag_api::find_tag(app.shown_tags(), &tag_text(&tag)).is_none()
        {
            return Ok(tag);
        }
    }
    Err("There is no free name for the blank picture".to_owned())
}
