//! The colour each of a level's materials has on the whole: its own
//! texture's average, and the picture it is drawn with
//! (docs/apps/studio/structure-pack.md, "Finding structures" and "The pack").
use std::collections::{BTreeMap, HashMap};
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use anyhow::{Context, Result};
use assets::{Region, ResourceFiles};
pub use building_kit::picture::Rgb;
use content::disc_mark;
use content::store::write_atomic;
use content_hash::Hasher;
use editor_core::MapSource;
use hostfs::{File, PathExt as _};
use map::{Map, ResourceFile, TagId};
use scenario_core::geometry::SHARED_CACHES;
use scenario_core::scene::{self, BitmapRole, Image};
use structure_import::Picture;
use structure_import::level::{shader_cuts_out, shader_picture};

use crate::elsewhere::{Paint, Painted, Stood};

/// Where a level's pictures and faces are: its own file and the shared ones.
pub fn files(source: &MapSource, level: &str) -> Result<ResourceFiles> {
    let mut files = ResourceFiles::new();
    let own = [(ResourceFile::Local, level)];
    for (file, name) in own.into_iter().chain(SHARED_CACHES) {
        // A folder of maps may have no shared ones.
        let Ok((path, region)) = source.location(name) else {
            continue;
        };
        let (base, length) = match region {
            Some(region) => region,
            None => (0, hostfs::metadata(&path)?.len()),
        };
        files.set(file, Region { path, base, length })?;
    }
    Ok(files)
}

/// A level open for its materials' textures.
pub struct Looks<R = BufReader<File>> {
    map: Map<R>,
    files: ResourceFiles,
    /// By shader: the structure BSPs of a level share most of theirs.
    read: BTreeMap<u32, Option<Rgb>>,
    /// By bitmap: shaders share them too.
    pictures: HashMap<TagId, Option<Picture>>,
    /// Reads the shaders that are not the game's own.
    paint: Option<Box<dyn Paint>>,
    /// Which structure the shaders asked for are of.
    on: Stood,
    painted: HashMap<(u32, TagId), Painted>,
}

impl Looks {
    pub fn open(source: &MapSource, level: &str) -> Result<Looks> {
        Ok(Looks::of(source.open_map(level)?, files(source, level)?, None))
    }
}

impl<R: Read + Seek> Looks<R> {
    /// Of a map that is open already.
    pub fn of(map: Map<R>, files: ResourceFiles, paint: Option<Box<dyn Paint>>) -> Looks<R> {
        Looks {
            map,
            files,
            read: BTreeMap::new(),
            pictures: HashMap::new(),
            paint,
            on: Stood::default(),
            painted: HashMap::new(),
        }
    }

    /// The shaders asked for from here on are of this structure BSP.
    pub fn stand_in(&mut self, on: Stood) {
        self.on = on;
    }

    /// A shader of another game. `None` for the game's own.
    fn painted(&mut self, shader: TagId) -> Option<&Painted> {
        let paint = self.paint.as_mut()?;
        let is_own = |t: &map::Tag| t.group.0 == *b"shad";
        if self.map.tag(shader).ok().is_none_or(is_own) {
            return None;
        }
        let on = self.on;
        let key = (on.bsp, shader);
        if !self.painted.contains_key(&key) {
            let bytes = self.map.read_tag_bytes(shader).ok();
            let painted = bytes.and_then(|b| paint.paint(&b, on)).unwrap_or_default();
            self.painted.insert(key, painted);
        }
        self.painted.get(&key)
    }

    /// The colour of each shader. `None` for one with no texture of its own
    /// that can be read.
    pub fn colours(&mut self, shaders: &[TagId]) -> Vec<Option<Rgb>> {
        let mut out = Vec::with_capacity(shaders.len());
        for shader in shaders {
            let colour = match self.read.get(&shader.0) {
                Some(colour) => *colour,
                None => self.colour(*shader),
            };
            self.read.insert(shader.0, colour);
            out.push(colour);
        }
        out
    }

    /// The shader of that path, if the level has it.
    pub fn shader(&self, name: &str) -> Option<TagId> {
        let is_it = |t: &&map::Tag| {
            t.group.0 == *b"shad"
                && (t.name.as_deref()).is_some_and(|n| n.eq_ignore_ascii_case(name))
        };
        self.map.tags().iter().find(is_it).map(|t| t.id)
    }

    /// The whole picture a shader is drawn with, if it has one that can be
    /// read.
    pub fn picture(&mut self, shader: TagId, name: &str) -> Option<Picture> {
        if let Some(painted) = self.painted(shader) {
            return painted.picture.clone();
        }
        let (map, files) = (&mut self.map, &mut self.files);
        shader_picture(
            map,
            files,
            shader,
            name,
            &mut self.pictures,
            &mut Vec::new(),
        )
    }

    /// Whether that picture's clear texels are holes in what it is on.
    pub fn cuts_out(&mut self, shader: TagId) -> bool {
        if let Some(painted) = self.painted(shader) {
            return painted.cut_out;
        }
        shader_cuts_out(&mut self.map, shader)
    }

    fn colour(&mut self, shader: TagId) -> Option<Rgb> {
        if let Some(painted) = self.painted(shader) {
            let picture = painted.picture.as_ref()?;
            return average(Image {
                width: picture.width,
                height: picture.height,
                rgba: picture.rgba.clone(),
            });
        }
        let (_, bitmaps) = scene::shader_bitmaps(&mut self.map, shader).ok()?;
        let base = bitmaps.into_iter().find(|id| {
            let tag = self.map.tag(*id).ok();
            tag.and_then(|t| t.name.as_deref())
                .is_some_and(|name| scene::bitmap_role(name) == BitmapRole::Diffuse)
        })?;
        average(scene::decode_bitmap(&mut self.map, &mut self.files, base)?)
    }
}

/// The folder of the materials' pictures in a pack.
pub const TEXTURES: &str = "textures";

/// Writes a material's picture under `dir`, sealed as from the player's
/// disc, and gives its name there. It is named by what is in it: levels
/// share most of theirs, and one that is there already is the same.
pub fn keep(dir: &Path, picture: &Picture) -> Result<String> {
    let mut hash = Hasher::default();
    hash.update(&picture.width.to_le_bytes());
    hash.update(&picture.height.to_le_bytes());
    hash.update(&picture.rgba);
    let name = format!("{TEXTURES}/{}.png", hash.finish());
    let file = dir.join(&name);
    if !file.fs_is_file() {
        let png = structure_import::picture::encode_png(picture)?;
        let png = disc_mark::seal_png(&png).context("a picture was not written as a PNG")?;
        write_atomic(&file, &png)?;
    }
    Ok(name)
}

/// A texture's average colour, as bright as Studio draws one with no
/// lightmap.
fn average(image: Image) -> Option<Rgb> {
    let lift = image.lift_factor();
    let last = image.mip_chain().pop()?;
    let [r, g, b, _] = *last.rgba.first_chunk::<4>()?;
    Some([r, g, b].map(|c| {
        let light = (f32::from(c) / 255.0).powf(2.2) * lift;
        (255.0 * light.powf(1.0 / 2.2)).min(255.0) as u8
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_textures_colour_is_its_average_and_a_dark_one_is_lifted() {
        let two = |a: [u8; 4], b: [u8; 4]| Image {
            width: 2,
            height: 1,
            rgba: [a, b].concat(),
        };
        let [r, g, b] = average(two([240, 200, 160, 255], [200, 200, 200, 0])).unwrap();
        for (is, want) in [(r, 220), (g, 200), (b, 180)] {
            assert!(i16::from(is).abs_diff(want) <= 1, "{is} {want}");
        }
        let [r, ..] = average(two([40, 30, 20, 255], [40, 30, 20, 255])).unwrap();
        assert!(r > 55, "{r}");
    }

    #[test]
    fn a_picture_is_written_once_and_marked() {
        let t = tempfile::tempdir().unwrap();
        let picture = Picture {
            name: "wall".into(),
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        let name = keep(t.path(), &picture).unwrap();
        let renamed = Picture {
            name: "other".into(),
            ..picture
        };
        assert_eq!(keep(t.path(), &renamed).unwrap(), name);
        let file = std::fs::read(t.path().join(&name)).unwrap();
        assert!(disc_mark::holds(&file));
        let read = structure_import::picture::decode(&file, "wall").unwrap();
        assert_eq!(read.rgba, renamed.rgba);
    }
}
