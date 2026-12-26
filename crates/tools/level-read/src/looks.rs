//! The colour each of a level's materials has on the whole: its own
//! texture's average, and the picture it is drawn with
//! (docs/apps/studio/structure-pack.md, "Finding structures" and "The pack").
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::BufReader;

use anyhow::Result;
use assets::{Region, ResourceFiles};
use editor_core::MapSource;
use map::{Map, ResourceFile, TagId};
use scenario_core::geometry::SHARED_CACHES;
use scenario_core::scene::{self, BitmapRole, Image};
use structure_import::Picture;
use structure_import::level::shader_picture;

/// Red, green and blue.
pub type Rgb = [u8; 3];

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
            None => (0, std::fs::metadata(&path)?.len()),
        };
        files.set(file, Region { path, base, length })?;
    }
    Ok(files)
}

/// A level open for its materials' textures.
pub struct Looks {
    map: Map<BufReader<File>>,
    files: ResourceFiles,
    /// By shader: the structure BSPs of a level share most of theirs.
    read: BTreeMap<u32, Option<Rgb>>,
    /// By bitmap: shaders share them too.
    pictures: HashMap<TagId, Option<Picture>>,
}

impl Looks {
    pub fn open(source: &MapSource, level: &str) -> Result<Looks> {
        Ok(Looks {
            map: source.open_map(level)?,
            files: files(source, level)?,
            read: BTreeMap::new(),
            pictures: HashMap::new(),
        })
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

    /// The whole picture a shader is drawn with, if it has one that can be
    /// read.
    pub fn picture(&mut self, shader: TagId, name: &str) -> Option<Picture> {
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

    fn colour(&mut self, shader: TagId) -> Option<Rgb> {
        let (_, bitmaps) = scene::shader_bitmaps(&mut self.map, shader).ok()?;
        let base = bitmaps.into_iter().find(|id| {
            let tag = self.map.tag(*id).ok();
            tag.and_then(|t| t.name.as_deref())
                .is_some_and(|name| scene::bitmap_role(name) == BitmapRole::Diffuse)
        })?;
        average(scene::decode_bitmap(&mut self.map, &mut self.files, base)?)
    }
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
}
