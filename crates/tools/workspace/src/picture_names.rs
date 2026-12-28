//! What the files of a package's pictures are called
//! (docs/apps/studio/pixels.md, "Save").
//!
//! A picture's layers are under `sources/<name>.*`, and so is the PNG of one
//! that a `raw` patch puts in a level. The name is the last part of the tag's
//! path. A second picture that would have the same one is `<name>-2`, the
//! next `<name>-3`: two bitmaps of one name in two folders, or one bitmap
//! changed another way in another level.
//!
//! Whose the files are is said twice: a patch names its PNG, and the file
//! that lists the layers names the tag. One that names none is the
//! package's only picture of that name; where there are more, it is the one
//! whose PNG the layers make.

use std::path::{Path, PathBuf};

use content::package::{Kind, MANIFEST_FILE, Manifest, Maps};
use hostfs::PathExt;

use crate::patches;
use crate::pixels::{Doc, name_of, named_tag, sidecar_path, source_path};

const SIDECAR: &str = ".pixels.json";
/// The most smaller copies a picture has.
pub const COPIES: u32 = 12;

/// Where a package keeps a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// Its layers are `sources/<name>.*`.
    pub name: String,
    /// Its PNG, in the package.
    pub png: String,
    /// The layers under `name` are its own, when there are any.
    pub ours: bool,
}

/// A picture that the package holds.
#[derive(Debug)]
struct Held {
    /// As [`plain`] has it.
    tag: String,
    image: u32,
    /// Where a patch changes it; `None` for one that the package adds.
    maps: Option<Maps>,
    png: String,
}

/// The pictures of a package, by the names of their files.
#[derive(Debug)]
pub struct Names {
    dir: PathBuf,
    held: Vec<Held>,
    /// Every file the package names.
    files: Vec<String>,
}

/// What the file that lists a name's layers says.
#[derive(Debug, PartialEq, Eq)]
enum Lists {
    /// There is none.
    Nothing,
    /// The layers of this tag, as [`plain`] has it.
    Of(String),
    /// Layers, and not whose.
    Someones,
}

/// The path of `tag` as it is compared.
fn plain(tag: &str) -> String {
    let path = tag.split_once(':').map_or(tag, |(_, p)| p);
    path.replace('/', "\\").to_ascii_lowercase()
}

/// The usual name of image `image` of `tag`.
pub fn usual(tag: &str, image: u32) -> String {
    nth(tag, image, 1)
}

/// The `n`th name for image `image` of `tag`, the usual one first.
fn nth(tag: &str, image: u32, n: u32) -> String {
    let mut name = name_of(tag);
    if n > 1 {
        name += &format!("-{n}");
    }
    if image > 0 {
        name += &format!(".image{image}");
    }
    name
}

/// The name that a patch's PNG has.
fn name_in(png: &str) -> Option<&str> {
    let name = png.strip_prefix("sources/")?.strip_suffix(".png")?;
    (!name.contains('/')).then_some(name)
}

/// The files under `sources/` of the package at `dir` that `name`'s layers
/// are in.
pub fn layer_files(dir: &Path, name: &str) -> Vec<String> {
    let own = in_sources(dir).into_iter().filter(|f| {
        let rest = f.strip_prefix(name);
        rest.is_some_and(|rest| {
            rest == SIDECAR || rest.starts_with(".layer") && rest.ends_with(".png")
        })
    });
    own.map(|f| format!("sources/{f}")).collect()
}

/// Every file that a picture named `name` has beside its PNG in the package
/// at `dir`: its layers, and those of its smaller copies.
pub fn all_layer_files(dir: &Path, name: &str) -> Vec<String> {
    let mut all = layer_files(dir, name);
    for copy in 1..=COPIES {
        all.extend(layer_files(dir, &format!("{name}.copy{copy}")));
    }
    all
}

/// The names of the files in `sources/`.
fn in_sources(dir: &Path) -> Vec<String> {
    let all = hostfs::read_dir(dir.join("sources")).into_iter().flatten();
    all.filter_map(|f| f.ok()?.file_name().into_string().ok())
        .collect()
}

impl Names {
    /// The pictures of the package at `dir`.
    pub fn read(dir: &Path) -> Result<Names, String> {
        let text = |file: &str| {
            let path = dir.join(file);
            if !path.fs_exists() {
                return Ok(None);
            }
            let text = hostfs::read_to_string(&path);
            text.map(Some)
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let (mut held, mut files) = (Vec::new(), Vec::new());
        let patches = text(patches::FILE)?
            .map(|text| patches::parse(&text))
            .transpose()?
            .unwrap_or_default();
        let manifest = text(MANIFEST_FILE)?
            .map(|text| Manifest::from_toml(&text).map_err(|e| e.to_string()))
            .transpose()?;
        if let Some(manifest) = &manifest {
            files.extend(manifest.files().map(str::to_owned));
            for item in &manifest.items {
                let own = item.kind == Kind::Bitmap && item.replaces.is_none();
                let own = own.then(|| crate::added_tag(item)).flatten();
                if let (Some(key), Some(png)) = (own, item.source.clone()) {
                    held.push(Held {
                        tag: plain(&key.path),
                        image: 0,
                        maps: None,
                        png,
                    });
                }
            }
        }
        for patch in &patches {
            if let Some(raw) = &patch.raw {
                files.push(raw.source.clone());
                files.extend(raw.inputs.iter().cloned());
                held.push(Held {
                    tag: plain(&patch.tag),
                    image: raw.image.unwrap_or(0),
                    maps: Some(patch.maps.clone()),
                    png: raw.source.clone(),
                });
            }
        }
        if let Some(manifest) = manifest {
            // Authored bitmap replacements also have a source that the
            // Picture page can open before the next map build.
            for item in &manifest.items {
                if item.kind == Kind::Bitmap
                    && !patches::is_lowered(&patches, item)
                    && let (Some(tag), Some(image), Some(png)) = (&item.tag, item.like, &item.source)
                {
                    held.push(Held {
                        tag: plain(tag),
                        image,
                        maps: Some(item.maps.clone()),
                        png: png.clone(),
                    });
                }
            }
        }
        Ok(Names {
            dir: dir.to_owned(),
            held,
            files,
        })
    }

    /// Where the picture that the package adds as `tag` is.
    pub fn item(&self, tag: &str) -> Option<Home> {
        self.home(self.item_of(tag)?)
    }

    /// Where image `image` of `tag` is, as `level` has it: the last patch
    /// that changes it there, or anywhere with no level. With none, the
    /// layers of a patch that is gone.
    pub fn patch(&self, tag: &str, image: u32, level: Option<&str>) -> Option<Home> {
        let tag = plain(tag);
        let here = |h: &Held| {
            let there = |m: &Maps| level.is_none_or(|level| m.takes(level));
            h.tag == tag && h.image == image && h.maps.as_ref().is_some_and(there)
        };
        if let Some(n) = self.held.iter().rposition(here) {
            return self.home(n);
        }
        let mut names = self.listed(&tag, image).into_iter();
        let name = names.find(|name| {
            let ours = match self.lists(name) {
                Lists::Nothing => false,
                Lists::Of(of) => of == tag,
                Lists::Someones => !self.is_shared(&tag, image),
            };
            ours && !self.claimed(name, None)
        })?;
        Some(Home {
            png: source_path(&name),
            name,
            ours: true,
        })
    }

    /// The name that a save gives the picture the package adds as `tag`: the
    /// one it has, unless another picture has it too.
    pub fn for_item(&self, tag: &str) -> String {
        let n = self.item_of(tag);
        let now = n.and_then(|n| self.home(n)).filter(|h| h.ours);
        self.free(tag, 0, n, now)
    }

    /// Where the patch that changes image `image` of `tag` in `maps` has it,
    /// or a patch that is gone had it.
    pub fn held(&self, tag: &str, image: u32, maps: &Maps) -> Option<Home> {
        match self.patch_of(tag, image, maps) {
            Some(n) => self.home(n),
            None => self.orphan(tag, image),
        }
    }

    /// The name that a save gives the picture that a patch puts in image
    /// `image` of `tag` in `maps`.
    pub fn for_patch(&self, tag: &str, image: u32, maps: &Maps) -> String {
        // One whose layers are another's leaves them the name.
        let now = self.held(tag, image, maps).filter(|h| h.ours);
        self.free(tag, image, self.patch_of(tag, image, maps), now)
    }

    /// A name that nothing in the package has yet, for `tag`.
    pub fn unused(&self, tag: &str) -> String {
        self.first(tag, 0, |name| {
            self.lists(name) == Lists::Nothing && !self.claimed(name, None) && !self.is_file(name)
        })
    }

    /// Whether another picture than the one the package adds as `tag` is
    /// kept under `name`.
    pub fn is_others(&self, name: &str, tag: &str) -> bool {
        self.claimed(name, self.item_of(tag))
    }

    fn patch_of(&self, tag: &str, image: u32, maps: &Maps) -> Option<usize> {
        let tag = plain(tag);
        let same = |h: &Held| h.tag == tag && h.image == image && h.maps.as_ref() == Some(maps);
        self.held.iter().position(same)
    }

    fn item_of(&self, tag: &str) -> Option<usize> {
        let tag = plain(tag);
        let own = |h: &Held| h.maps.is_none() && h.tag == tag;
        self.held.iter().position(own)
    }

    fn orphan(&self, tag: &str, image: u32) -> Option<Home> {
        let tag = plain(tag);
        let known = |h: &Held| h.maps.is_some() && h.image == image && h.tag == tag;
        if self.held.iter().any(known) {
            return None;
        }
        self.patch(&tag, image, None)
    }

    /// `now`'s name when `n` alone has it, else the first that is free.
    fn free(&self, tag: &str, image: u32, n: Option<usize>, now: Option<Home>) -> String {
        if let Some(now) = now.filter(|now| !self.claimed(&now.name, n)) {
            return now.name;
        }
        // An item's own PNG may be the one of that name.
        let is_item = n.is_some_and(|n| self.held[n].maps.is_none());
        self.first(tag, image, |name| {
            if self.claimed(name, n) || !is_item && self.is_file(name) {
                return false;
            }
            match self.lists(name) {
                // A flat PNG that nothing names is one a patch had.
                Lists::Nothing => {
                    name == usual(tag, image) || !self.dir.join(source_path(name)).fs_exists()
                }
                Lists::Of(_) => false,
                Lists::Someones => name == usual(tag, image) && !self.is_shared(&plain(tag), image),
            }
        })
    }

    fn first(&self, tag: &str, image: u32, free: impl Fn(&str) -> bool) -> String {
        // There are more names than files.
        let mut all = (1..).map(|n| nth(tag, image, n));
        all.find(|name| free(name))
            .unwrap_or_else(|| usual(tag, image))
    }

    /// Whether the package names the PNG of `name` for something else.
    fn is_file(&self, name: &str) -> bool {
        let png = source_path(name);
        self.files.iter().any(|f| f.eq_ignore_ascii_case(&png))
    }

    /// Whether a picture but `but` is kept under `name`.
    fn claimed(&self, name: &str, but: Option<usize>) -> bool {
        let mut others = self
            .held
            .iter()
            .enumerate()
            .filter(|(n, _)| Some(*n) != but);
        others.any(|(n, held)| {
            if let Some(theirs) = held.maps.as_ref().and_then(|_| name_in(&held.png)) {
                return theirs.eq_ignore_ascii_case(name);
            }
            let family = name_of(&held.tag);
            let may_be = name
                .get(..family.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(&family));
            let home = if may_be { self.home(n) } else { None };
            home.is_some_and(|h| h.ours && h.name.eq_ignore_ascii_case(name))
        })
    }

    /// Whether the package has more pictures with the usual name of `tag`'s
    /// image `image`: a list that names no tag may be any one's.
    fn is_shared(&self, tag: &str, image: u32) -> bool {
        let name = usual(tag, image);
        let mut same = self
            .held
            .iter()
            .filter(|h| h.tag != tag && usual(&h.tag, h.image).eq_ignore_ascii_case(&name));
        same.next().is_some()
    }

    fn home(&self, n: usize) -> Option<Home> {
        let held = &self.held[n];
        let of = |name: String, ours: bool| {
            let png = held.png.clone();
            Some(Home { name, png, ours })
        };
        if held.maps.is_some()
            && let Some(name) = name_in(&held.png)
        {
            return of(name.to_owned(), self.is_ours(held, name));
        }
        let mut names = self.listed(&held.tag, held.image).into_iter();
        match names.find(|name| self.is_ours(held, name)) {
            Some(name) => of(name, true),
            None => {
                let name = usual(&held.tag, held.image);
                let ours = self.lists(&name) == Lists::Nothing;
                of(name, ours && held.maps.is_some())
            }
        }
    }

    /// Whether the layers under `name`, or none, are `held`'s.
    fn is_ours(&self, held: &Held, name: &str) -> bool {
        match self.lists(name) {
            Lists::Nothing => true,
            Lists::Of(tag) if tag == held.tag => true,
            // Of one that has another tag now, or is gone.
            Lists::Of(tag) if self.held.iter().any(|h| h.tag == tag) => false,
            Lists::Of(_) => held.maps.is_some() || self.makes(name, &held.png),
            Lists::Someones => {
                // Two patches that name one PNG show the same layers.
                let own = |h: &Held| held.maps.is_none() || h.maps.is_none();
                let name_too = usual(&held.tag, held.image);
                let mut others = self.held.iter().filter(|h| {
                    h.tag != held.tag
                        && own(h)
                        && usual(&h.tag, h.image).eq_ignore_ascii_case(&name_too)
                });
                others.next().is_none() || self.makes(name, &held.png)
            }
        }
    }

    /// Whether the layers under `name` make the picture that is in `png`.
    fn makes(&self, name: &str, png: &str) -> bool {
        let read = |file: &str| hostfs::read(self.dir.join(file)).ok();
        let Ok(Some(doc)) = Doc::load(name, &read) else {
            return false;
        };
        let flat = read(png).and_then(|bytes| crate::bitmap::decode(&bytes).ok());
        flat.is_some_and(|flat| {
            (u32::from(flat.width), u32::from(flat.height)) == (doc.width(), doc.height())
                && flat.rgba == doc.picture().composite_kept()
        })
    }

    fn lists(&self, name: &str) -> Lists {
        match hostfs::read(self.dir.join(sidecar_path(name))) {
            Err(_) => Lists::Nothing,
            Ok(json) => named_tag(&json).map_or(Lists::Someones, |tag| Lists::Of(plain(&tag))),
        }
    }

    /// The names that image `image` of `tag` may have and that there is a
    /// list of layers under, the ones that say so first, then the usual one.
    fn listed(&self, tag: &str, image: u32) -> Vec<String> {
        let (first, name) = (usual(tag, image), name_of(tag));
        let end = if image > 0 {
            format!(".image{image}")
        } else {
            String::new()
        };
        let is_nth = |found: &str| {
            let n = found.get(name.len()..).and_then(|rest| {
                let n = rest.strip_prefix('-')?.strip_suffix(end.as_str())?;
                n.parse::<u32>().ok()
            });
            n.is_some_and(|n| n > 1 && found.eq_ignore_ascii_case(&nth(&name, image, n)))
        };
        let all = in_sources(&self.dir).into_iter();
        let names = all.filter_map(|f| Some(f.strip_suffix(SIDECAR)?.to_owned()));
        let mut said = Vec::new();
        let mut plain_one = None;
        for found in names {
            let is_first = found.eq_ignore_ascii_case(&first);
            if !is_first && !is_nth(&found) {
                continue;
            }
            if self.lists(&found) == Lists::Of(tag.to_owned()) {
                said.push(found);
            } else if is_first {
                plain_one = Some(found);
            }
        }
        said.sort_unstable();
        said.extend(plain_one);
        said
    }
}

#[cfg(test)]
#[path = "picture_names_tests.rs"]
mod tests;
