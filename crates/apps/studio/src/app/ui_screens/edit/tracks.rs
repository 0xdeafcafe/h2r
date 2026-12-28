//! How the game's menus move, changed in the map's tag document: the period
//! and the keys of the tracks in the shared UI globals (`wigl`) and in the
//! list skins (docs/formats/tags/ui.md, "Animations and transitions"). A
//! track is played by every piece that names it, on every screen. Its keys
//! are evenly spaced over its period, so a key has no time of its own.

use std::collections::BTreeMap;

use map::TagId;
use tags::ui::{Animation, Keyframe, SHARED_GLOBALS, SKIN};

use super::retail::merge_key;
use crate::App;
use crate::app::TagWrite;
use crate::app::screen_kit::ui_kit::preview::motion::{Place, Track};

/// A number of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// How long it takes, in milliseconds.
    Period,
    /// How much shows at key `n`, 0 to 1.
    Alpha(usize),
    /// How far right of its place a piece is at key `n`, and how far over it.
    Right(usize),
    Up(usize),
}

/// The most a track takes.
const LONGEST: f32 = 60_000.0;
/// The most a piece is moved from its place.
const FARTHEST: f32 = 2000.0;
/// The sizes in the tag: an element of `wigl`'s animations, one of a skin's
/// item animations, and a key.
const SHARED: u32 = 0x2c;
const ITEM: u32 = 0x10;
const KEY: u32 = 0x14;

/// Where a track is in the tag document.
struct At {
    tag: TagId,
    period: u32,
    /// Its keys: how many, and where the first is.
    count: u32,
    first: u32,
}

/// Where the period and the pair of the keys are in an element.
fn fields(place: Place) -> (u32, u32) {
    match place {
        Place::Shared { track: Track::Primary, .. } | Place::Skin { .. } => (0x4, 0x8),
        Place::Shared { track: Track::Secondary, .. } => (0x10, 0x14),
        Place::Shared { track: Track::Ambient, .. } => (0x1c, 0x24),
    }
}

/// `part` set to `to`: where in the track it is written (nothing: at the
/// period; else that many bytes after the first key), and as what.
fn value(part: Part, to: f32) -> Result<(Option<u32>, [u8; 4]), String> {
    if !to.is_finite() {
        return Err("it takes a number".to_owned());
    }
    let key = |n: usize, field: u32| Some(n as u32 * KEY + field);
    let moved = to.clamp(-FARTHEST, FARTHEST).to_le_bytes();
    Ok(match part {
        Part::Period => (None, (to.clamp(1.0, LONGEST).round() as u32).to_le_bytes()),
        Part::Alpha(n) => (key(n, 0x4), to.clamp(0.0, 1.0).to_le_bytes()),
        Part::Right(n) => (key(n, 0x8), moved),
        Part::Up(n) => (key(n, 0xc), moved),
    })
}

/// What `to` is called where it is undone.
fn label(part: Part, to: f32) -> String {
    match part {
        Part::Period => format!("a movement takes {to:.0} ms"),
        Part::Alpha(n) => format!("key {} of a movement shows {:.0}%", n + 1, to * 100.0),
        Part::Right(n) => format!("key {} of a movement is {to:.1} right", n + 1),
        Part::Up(n) => format!("key {} of a movement is {to:.1} up", n + 1),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn ui_track_tag(&mut self, place: Place) -> Result<TagId, String> {
        let name = match place {
            Place::Shared { .. } => None,
            Place::Skin { skin, .. } => Some(self.ui_screens.skin_name(skin).ok_or_else(|| format!("the map has no list skin {skin}"))?),
        };
        let found = self.tags.tags().iter().find(|t| match &name {
            None => t.group == SHARED_GLOBALS,
            Some(name) => t.group == SKIN && t.name.eq_ignore_ascii_case(name),
        });
        found.map(|t| t.id).ok_or_else(|| "the open map does not have the tag it is in".to_owned())
    }

    fn ui_track_at(&self, tag: TagId, place: Place) -> Result<At, String> {
        let (block, index, size) = match place {
            Place::Shared { index, .. } => ("animations", index, SHARED),
            Place::Skin { item, .. } => ("item_animations", item, ITEM),
        };
        let of = self.ui_retail_block_at(tag, block)?;
        let n = u32::try_from(index).ok().filter(|n| *n < of.count).ok_or("the tag has no such track")?;
        let (period, pair) = fields(place);
        let element = of.start + n * size;
        let pair = self.tags.read(tag, element + pair, 8).ok_or("its keys can't be read")?;
        let word = |at: usize| u32::from_le_bytes([pair[at], pair[at + 1], pair[at + 2], pair[at + 3]]);
        Ok(At { tag, period: element + period, count: word(0), first: word(4) })
    }

    fn ui_track_read(&self, at: &At) -> Option<Animation> {
        let period = self.tags.read(at.tag, at.period, 4)?;
        let keys = if at.count == 0 { Vec::new() } else { self.tags.read(at.tag, at.first, at.count.checked_mul(KEY)?)? };
        let word = |b: &[u8], at: usize| [b[at], b[at + 1], b[at + 2], b[at + 3]];
        let number = |b: &[u8], at: usize| f32::from_le_bytes(word(b, at));
        let key = |k: &[u8]| Keyframe { unknown_00: u32::from_le_bytes(word(k, 0)), alpha: number(k, 4), offset: [number(k, 8), number(k, 12), number(k, 16)] };
        Some(Animation { period_ms: u32::from_le_bytes(word(&period, 0)), keyframes: keys.chunks_exact(KEY as usize).map(key).collect() })
    }

    /// Reads the tracks back from the map's tag document. With the map of
    /// screen `tag` not open, they are the disc's.
    pub(super) fn ui_retail_read_tracks(&mut self, tag: &str) {
        let mut all = BTreeMap::new();
        if self.ui_retail_tag(tag).is_ok() {
            let skins = self.ui_screens.skin_count();
            let mut places: Vec<Place> = Vec::new();
            if let Ok(id) = self.ui_track_tag(Place::Shared { index: 0, track: Track::Primary })
                && let Ok(of) = self.ui_retail_block_at(id, "animations")
            {
                let tracks = [Track::Primary, Track::Secondary, Track::Ambient];
                places.extend((0..of.count as usize).flat_map(|index| tracks.map(|track| Place::Shared { index, track })));
            }
            // The list code reads the first and the third.
            places.extend((0..skins).flat_map(|skin| [0, 2].map(|item| Place::Skin { skin, item })));
            for place in places {
                let Ok(id) = self.ui_track_tag(place) else { continue };
                if let Some(track) = self.ui_track_at(id, place).ok().and_then(|at| self.ui_track_read(&at)) {
                    all.insert(place, track);
                }
            }
        }
        self.ui_screens.edit.tracks = all;
    }

    /// Why the tracks of the screen shown can't be changed, if they can't.
    pub fn ui_tracks_off(&mut self) -> Option<String> {
        match self.ui_screens.pick.clone() {
            Some(super::Pick::Retail { tag, .. }) => self.ui_retail_tag(&tag).err(),
            _ => Some("A screen of ours moves as the kit does".to_owned()),
        }
    }

    /// Sets `part` of the track at `place` to `to`, as one step of the map's
    /// tag document.
    pub(super) fn ui_set_track(&mut self, tag: &str, place: Place, part: Part, to: f32, merge: bool) -> Result<String, String> {
        self.ui_retail_tag(tag)?;
        let id = self.ui_track_tag(place)?;
        let at = self.ui_track_at(id, place)?;
        if let Part::Alpha(n) | Part::Right(n) | Part::Up(n) = part
            && n as u32 >= at.count
        {
            return Err(format!("the movement has {} keys, and no key {}", at.count, n + 1));
        }
        let (after, bytes) = value(part, to)?;
        let label = label(part, to);
        self.tags.write(TagWrite {
            tag: id,
            address: after.map_or(at.period, |by| at.first + by),
            bytes: bytes.to_vec(),
            label: label.clone(),
            merge: merge.then(|| merge_key("track", &format!("{place:?} {part:?}"))),
        })?;
        if !merge {
            self.tags.seal();
        }
        self.push_tag_patches();
        self.ui_retail_refresh(tag);
        Ok(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_written_where_the_tag_has_it() {
        assert_eq!(value(Part::Period, 250.4), Ok((None, 250u32.to_le_bytes())));
        assert_eq!(value(Part::Period, -5.0), Ok((None, 1u32.to_le_bytes())), "a movement takes some time");
        assert_eq!(value(Part::Alpha(0), 0.5), Ok((Some(0x4), 0.5f32.to_le_bytes())));
        assert_eq!(value(Part::Alpha(1), 3.0), Ok((Some(0x18), 1.0f32.to_le_bytes())));
        assert_eq!(value(Part::Up(2), -8.0), Ok((Some(0x34), (-8.0f32).to_le_bytes())));
        assert!(value(Part::Right(0), f32::NAN).is_err());
    }

    #[test]
    fn every_track_has_a_place_of_its_own_in_its_element() {
        let of = |track| fields(Place::Shared { index: 0, track });
        assert_eq!([of(Track::Primary), of(Track::Secondary), of(Track::Ambient)], [(0x4, 0x8), (0x10, 0x14), (0x1c, 0x24)]);
        assert_eq!(fields(Place::Skin { skin: 3, item: 2 }), (0x4, 0x8));
    }
}
