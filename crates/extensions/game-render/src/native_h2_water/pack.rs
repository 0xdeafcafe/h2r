//! The water pack and texture pack a Halo 2 BSP's water makes, and the
//! parts of the structure the water replaces.

use std::collections::HashSet;

use frame_scene::Owner;
use level_packs::texture_pack::{Curve, Format, Pack as Textures, Texture};
use level_packs::water_pack::{Look, Pack, Surface};

use super::Gap;
use super::look::FLAT_KEY;

/// What a loaded Halo 2 BSP's water stands in for, kept with its world:
/// the ocean's grid draw and the pool parts of the sorted list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Covers {
    /// The ocean's retail grid is not drawn.
    pub ocean: bool,
    /// The structure's transparent parts (owner, part) whose retail draw is
    /// not made.
    pub parts: HashSet<(Owner, u8)>,
}

impl Covers {
    pub fn is_empty(&self) -> bool {
        !self.ocean && self.parts.is_empty()
    }

    /// `parts` without the covered ones: the sorted list's structure parts
    /// as retail draws them.
    pub fn uncovered(covers: Option<&Self>, parts: Vec<(Owner, u8)>) -> Vec<(Owner, u8)> {
        match covers {
            Some(c) if !c.parts.is_empty() => parts.into_iter().filter(|p| !c.parts.contains(p)).collect(),
            _ => parts,
        }
    }
}

/// The two packs under assembly.
#[derive(Debug, Default)]
pub struct Assembly {
    pub water: Pack,
    pub textures: Textures,
}

impl Assembly {
    pub fn new(structure_checksum: u32) -> Self {
        let mut a = Self::default();
        a.water.structure_checksum = structure_checksum;
        a.textures.structure_checksum = structure_checksum;
        a.add_texture(flat_displacement());
        a
    }

    /// The look's index: an equal look already added is shared.
    pub fn add_look(&mut self, look: Look) -> u16 {
        if let Some(i) = self.water.looks.iter().position(|l| *l == look) {
            return i as u16;
        }
        self.water.looks.push(look);
        (self.water.looks.len() - 1) as u16
    }

    /// Adds `t` unless its key is already held.
    pub fn add_texture(&mut self, t: Texture) {
        if self.textures.get(t.key).is_none() {
            self.textures.textures.push(t);
        }
    }

    pub fn add_surface(&mut self, s: Surface) {
        self.water.surfaces.push(s);
    }

    pub fn is_empty(&self) -> bool {
        self.water.surfaces.is_empty()
    }
}

/// The one slice every look's displacement array is: the range's middle
/// (with the look's range 0 it moves nothing).
pub fn flat_displacement() -> Texture {
    Texture { key: FLAT_KEY, width: 1, height: 1, format: Format::Rgba8, curve: Curve::Linear, levels: vec![vec![128, 128, 128, 255]] }
}

/// `base` and its smaller levels `mips` as a pack texture's levels, the
/// chain cut at the first level whose bytes are not its size (`width` by
/// `height` halved, at least 1) or at 16 levels.
fn chain(width: u32, height: u32, base: Vec<u8>, mips: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut levels = vec![base];
    for (m, level) in mips.into_iter().enumerate() {
        let m = m as u32 + 1;
        let (w, h) = ((width >> m).max(1), (height >> m).max(1));
        if level.len() != (w * h * 4) as usize || levels.len() >= 16 {
            break;
        }
        levels.push(level);
    }
    levels
}

/// The ripple bump as the slope array's one slice: RGBA8 `width` by `width`
/// (a gap if the image is not square or its bytes are not its size).
pub fn ripple_texture(key: u64, width: u32, height: u32, rgba: Vec<u8>, mips: Vec<Vec<u8>>) -> Result<Texture, Gap> {
    if width == 0 || width != height {
        return Err(format!("ripple bitmap is {width}x{height}, not square"));
    }
    if rgba.len() != (width * height * 4) as usize {
        return Err(format!("ripple bitmap holds {} bytes for {width}x{height}", rgba.len()));
    }
    Ok(Texture { key, width, height, format: Format::Rgba8, curve: Curve::Linear, levels: chain(width, height, rgba, mips) })
}

/// A cube of six `width` square faces, stacked down one texture (+x, -x,
/// +y, -y, +z, -z), `rgba` the faces one after the other and each of
/// `mips` the next level's faces likewise.
pub fn cube_texture(key: u64, width: u32, height: u32, rgba: Vec<u8>, mips: Vec<Vec<u8>>) -> Result<Texture, Gap> {
    if width == 0 || width != height {
        return Err(format!("reflection cube's faces are {width}x{height}, not square"));
    }
    if rgba.len() != (6 * width * height * 4) as usize {
        return Err(format!("reflection cube holds {} bytes for six {width}x{height} faces", rgba.len()));
    }
    let tall = 6 * height;
    Ok(Texture { key, width, height: tall, format: Format::Rgba8, curve: Curve::Linear, levels: chain(width, tall, rgba, mips) })
}
