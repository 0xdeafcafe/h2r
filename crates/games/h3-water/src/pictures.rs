//! Halo 3's own maps, read from what the player imported of their disc
//! (`<data>/materials/<map>-bsp0/textures.h2tp`), and a map made in code for
//! each that is not there.

use std::io::ErrorKind;
use std::path::Path;

use h3_tags::shader::map_key;
use level_packs::texture_pack::{Index, PackError, Texture, path_for};
use level_packs::water_pack::{Layout, map};

use crate::{Named, looks, stand_in};

/// Where the maps come from, and what was made in their place.
#[derive(Default)]
pub struct Pictures {
    packs: Vec<Index>,
    /// What did not read, in plain words.
    faults: Vec<String>,
    /// What was made, by what it is to a player.
    made: Vec<&'static str>,
    /// Nothing is drawn: a single texel stands for every map but the waves.
    waves_alone: bool,
}

impl Pictures {
    /// No Halo 3: every map is made.
    pub fn none() -> Self {
        Self::default()
    }

    /// The waves alone, for a simulation that draws nothing.
    pub fn waves() -> Self {
        Self { waves_alone: true, ..Self::default() }
    }

    /// The maps imported with any level of [`looks::ALL`] under `data_root`.
    pub fn imported(data_root: &Path) -> Self {
        let mut out = Self::default();
        for look in looks::ALL {
            match Index::open(&path_for(data_root, look.level, 0)) {
                Ok(index) => out.packs.push(index),
                Err(PackError::Io(e)) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => out.faults.push(format!("{}'s pictures do not read: {e}", look.name)),
            }
        }
        out
    }

    /// What was made in code, in the order it was asked for.
    pub fn made(&self) -> &[&'static str] {
        &self.made
    }

    /// What was made in code and why, to show. `None` when every map asked
    /// for is Halo 3's.
    pub fn why(&self) -> Option<String> {
        if self.made.is_empty() {
            return None;
        }
        let made = self.made.join(", ");
        let why = if !self.faults.is_empty() {
            self.faults.join("; ")
        } else if self.packs.is_empty() {
            "import Last Resort from your Halo 3 disc to use the game's own".to_owned()
        } else {
            "the Halo 3 levels you imported do not have them: import Last Resort".to_owned()
        };
        Some(format!("Halo 3's water has its real settings, with stand-ins for its {made}: {why}"))
    }

    /// The map `named` under `key`. The waves are never a player's own:
    /// what floats on them has to be in one place for everyone in the game,
    /// whether or not they imported Halo 3.
    pub(crate) fn take(&mut self, key: u64, named: &Named) -> Texture {
        if named.slot == map::DISPLACEMENT {
            return stand_in::displacement().texture(key);
        }
        if self.waves_alone {
            return stand_in::open_shape().texture(key);
        }
        if let Some(texture) = self.find(named) {
            return Texture { key, ..texture };
        }
        let (what, made) = match named.slot {
            map::SLOPE => ("ripples on the waves", stand_in::slopes()),
            map::ENVIRONMENT => ("reflected sky", stand_in::sky()),
            _ => ("foam", stand_in::foam()),
        };
        self.stood_in(what);
        made.texture(key)
    }

    /// The array of ripple shapes under `key`, as RGBA8.
    pub(crate) fn ripples(&mut self, key: u64) -> Texture {
        if self.waves_alone {
            return stand_in::open_shape().texture(key);
        }
        let named = Named { slot: map::DISPLACEMENT, path: crate::ripple::PATTERN, layout: Layout::Array, clamp: true };
        let Some(texture) = self.find(&named) else {
            self.stood_in("splash rings");
            return stand_in::ripples().texture(key);
        };
        let levels = texture.rgba_levels();
        Texture { key, format: level_packs::texture_pack::Format::Rgba8, levels, ..texture }
    }

    fn stood_in(&mut self, what: &'static str) {
        if !self.made.contains(&what) {
            self.made.push(what);
        }
    }

    fn find(&mut self, named: &Named) -> Option<Texture> {
        let key = map_key(named.path);
        for pack in &mut self.packs {
            let texture = match pack.read(key) {
                Ok(Some(texture)) => texture,
                Ok(None) => continue,
                Err(e) => {
                    let fault = format!("{} does not read: {e}", named.path);
                    if !self.faults.contains(&fault) {
                        self.faults.push(fault);
                    }
                    continue;
                }
            };
            if fits(&texture, named.layout) {
                return Some(texture);
            }
            self.faults.push(format!("{} is {}x{}, not what a water takes", named.path, texture.width, texture.height));
        }
        None
    }
}

/// Whether `texture` is stacked as `layout` says.
fn fits(texture: &Texture, layout: Layout) -> bool {
    match layout {
        Layout::None => false,
        Layout::Flat => true,
        Layout::Array => texture.height > texture.width && texture.height.is_multiple_of(texture.width),
        Layout::Cube => texture.height == texture.width * 6,
    }
}
