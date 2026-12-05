//! What the sim publishes for object extraction, by value, once a view's
//! lighting step has run (docs/rewrites/frame-scene/frame-scene.md, "6.1
//! Object planning on the render thread"): a record of the view's globals
//! ([`ViewRecord`]) and a record per visible object and attachment
//! ([`ObjectRecord`]), together [`ObjectRecords`]. Extraction reads these
//! in place of the arena's view globals and lighting cache. The guest
//! offsets live with the publisher (`render_bridge::object_records`), not
//! here.

use serde::Serialize;

/// The view globals the object projection reads: the eye the distance is
/// taken from, the projection's depth row and the pixel scales.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ViewProjection {
    /// The camera position (`0x004b9da0`).
    pub camera: [f32; 3],
    /// The camera distance scale (camera `+0x2c`).
    pub distance_scale: f32,
    /// The projection's depth row (`0x004b9e20`, `+0xc`, `+0x18`, `+0x24`).
    pub depth_row: [f32; 4],
    /// The pixel scale (`0x004b9ed0`).
    pub pixel_scale: f32,
    /// The object size scale (`0x004ba028`).
    pub object_size_scale: f32,
}

/// The camera the record writer projects an attachment's sphere with
/// (`0x0002d0e0`'s rectangle, `records::projected_rect`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct RectCamera {
    /// The camera position (`0x004b9da0`).
    pub position: [f32; 3],
    /// The projection's scale (`0x004b9e14`).
    pub scale: f32,
    /// The projection's rows (`0x004b9e14 + 4`, nine words: the x, y and
    /// z terms of rows 0 to 2, x terms first).
    pub rows: [f32; 9],
    /// The horizontal and vertical screen scales and biases
    /// (`0x004b9e14 + 0x78`, `+0x98`, `+0x8c`, `+0x9c`).
    pub x_scale: f32,
    pub x_bias: f32,
    pub y_scale: f32,
    pub y_bias: f32,
    /// The viewport's bounds (camera `+0x30`, `+0x32`, `+0x34`, `+0x36`:
    /// top, left, bottom, right).
    pub viewport: [i16; 4],
    /// The full- and empty-rectangle switches (`0x00509410`, `0x00509411`).
    pub full_rect: u8,
    pub empty_rect: u8,
}

/// The view globals the item build reads (`first_person_items`'s record
/// loop).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ItemView {
    /// The screen scale a part's pixel size takes (`0x004670e4`).
    pub screen_scale: f32,
    /// The position and forward vector the sorted depth is taken along
    /// (`0x00485618`, `0x00485624`).
    pub position: [f32; 3],
    pub forward: [f32; 3],
}

/// One view's globals as object extraction reads them, taken after the
/// view's lighting step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ViewRecord {
    /// The frame counter (`0x004ba034`).
    pub frame: u32,
    /// The view being drawn (`0x004ba050`), 0 to 3 for a player's view.
    pub index: i32,
    pub projection: ViewProjection,
    /// The full-LOD switch (`0x004ba019`).
    pub force_full_lod: u8,
    /// The render's tier limit (`0x004ba01c`): the finest tier the LOD
    /// chooser picks.
    pub lod_limit: i32,
    /// The record writer's camera.
    pub rect: RectCamera,
    /// The item build's view.
    pub items: ItemView,
    /// The main visibility's flags (`+0x2a60`).
    pub vis_flags: u32,
    /// The main visibility's eye (`+0x2a68`).
    pub eye: [f32; 3],
    /// The camera's forward vector (camera `+0xc`).
    pub forward: [f32; 3],
    /// The first person's owner (`0x004c1bd0`), `u32::MAX` for none.
    pub first_person_owner: u32,
    /// The view's category (`0x004b9ef0`), its sky (`0x004b9f8c`), the
    /// sky's fade fraction (`0x004b9ffc`) and flat-ambient byte
    /// (`0x004ba004`): the section flags' sky bits.
    pub category: u32,
    pub sky: u32,
    pub sky_fade_fraction: f32,
    pub sky_flat_ambient: u8,
    /// The render clock (`0x004858a0`, seconds); `None` when it does not
    /// read.
    pub time: Option<f64>,
}

/// Where an object's light comes from, as the setup's refresh picks it
/// (`0x0003db00`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum LightClass {
    /// Body `+7` bit 0: the scene lighting (`[0x004de2f4] + 0x1c`).
    Scene,
    /// Body `+0xd0`: the active structure's light at this index.
    Structure(u16),
    /// A root lit by its own record's sample.
    Own,
    /// An attachment: its root's sample and light.
    Child { root: u32 },
}

/// Bytes of the lighting record's sample (`+0x1c`).
pub const SAMPLE_BYTES: usize = 0x14;
/// Bytes of the lighting copy a record carries (`+0x44..+0xbc`), the
/// words [`crate::Lighting`] reads.
pub const RECORD_LIGHTING_BYTES: usize = crate::object::LIGHTING_BYTES as usize;

/// An object's lighting cache record (`[0x00509434]`), by value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct CacheRecord {
    /// The record's handle in the cache.
    pub handle: u32,
    /// Its owner (`+4`).
    pub owner: u32,
    /// The frame it was last sampled (`+8`) and last used (`+0xc`).
    pub sampled_at: u32,
    pub used_at: u32,
    /// Sample count (`+2`) and lit byte (`+3`).
    pub sampled: u8,
    pub lit: u8,
    /// The light sample (`+0x1c`).
    #[serde(skip)]
    pub sample: [u8; SAMPLE_BYTES],
    /// The lighting copy (`+0x44`): owner, callback, saved palette
    /// (`+0x4c`), palette token (`+0x50`), light (`+0x54`), colours.
    #[serde(skip)]
    pub lighting: [u8; RECORD_LIGHTING_BYTES],
    /// The LOD each view chose last (`+0xbc`), `u8::MAX` unset: the
    /// chooser's hysteresis.
    pub lod: [u8; 4],
    /// Each view's permutation history (`+0xc0`, `0x10` bytes a view).
    pub history: [[u8; 16]; 4],
}

impl CacheRecord {
    /// The lighting copy's word at byte `offset` from `+0x44`.
    pub fn lighting_word(&self, offset: usize) -> Option<u32> {
        let bytes = self.lighting.get(offset..offset + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    /// The saved palette (`+0x4c`).
    pub fn palette(&self) -> u32 {
        self.lighting_word(0x8).unwrap_or(u32::MAX)
    }

    /// The palette token (`+0x50`).
    pub fn palette_token(&self) -> u32 {
        self.lighting_word(0xc).unwrap_or(u32::MAX)
    }

    /// The LOD `view` chose last, `None` unset or outside the four views.
    pub fn lod_of(&self, view: i32) -> Option<u8> {
        let lod = *self.lod.get(usize::try_from(view).ok()?)?;
        (lod != u8::MAX).then_some(lod)
    }
}

/// One object's record: its light class and, when it has one, its cache
/// record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ObjectRecord {
    pub handle: u32,
    /// Its parent (`+0x14`), `u32::MAX` for a root.
    pub parent: u32,
    pub class: LightClass,
    /// The cache record its body names (`+0xcc`) when that record names it
    /// back; `None` when it has none yet.
    pub cache: Option<CacheRecord>,
    /// Its render model's extra geometry resource (model `+0x78`, `+0x34`),
    /// as the setup's lookup `0x0012de70` answers: `Some(true)` resident
    /// (the record's effect bit 6, which caps the tier at 4), `Some(false)`
    /// none or not resident, `None` when the lookup does not read.
    pub extra_resident: Option<bool>,
}

/// A view's records: its globals and each visible object's and
/// attachment's record, by handle.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ObjectRecords {
    pub view: ViewRecord,
    objects: Vec<ObjectRecord>,
}

impl ObjectRecords {
    /// The view's records; a handle given twice keeps its first record.
    pub fn new(view: ViewRecord, mut objects: Vec<ObjectRecord>) -> Self {
        objects.sort_by_key(|o| o.handle);
        objects.dedup_by_key(|o| o.handle);
        Self { view, objects }
    }

    /// `handle`'s record, when it was published.
    pub fn get(&self, handle: u32) -> Option<&ObjectRecord> {
        let at = self.objects.binary_search_by_key(&handle, |o| o.handle).ok()?;
        self.objects.get(at)
    }

    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &ObjectRecord> {
        self.objects.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(handle: u32, class: LightClass) -> ObjectRecord {
        ObjectRecord { handle, parent: u32::MAX, class, cache: None, extra_resident: Some(false) }
    }

    #[test]
    fn records_answer_by_handle_and_keep_the_first_of_a_repeat() {
        let records = ObjectRecords::new(
            ViewRecord::default(),
            vec![
                record(0x7100_0003, LightClass::Own),
                record(0x7100_0001, LightClass::Scene),
                record(0x7100_0003, LightClass::Scene),
                record(0x7100_0002, LightClass::Child { root: 0x7100_0001 }),
            ],
        );
        assert_eq!(records.len(), 3);
        assert_eq!(records.get(0x7100_0003).map(|r| r.class), Some(LightClass::Own));
        assert_eq!(records.get(0x7100_0002).map(|r| r.class), Some(LightClass::Child { root: 0x7100_0001 }));
        assert!(records.get(0x7100_0004).is_none());
        let handles: Vec<u32> = records.iter().map(|r| r.handle).collect();
        assert_eq!(handles, [0x7100_0001, 0x7100_0002, 0x7100_0003]);
    }

    #[test]
    fn a_cache_record_answers_its_palette_token_and_each_views_lod() {
        let mut lighting = [0u8; RECORD_LIGHTING_BYTES];
        lighting[8..12].copy_from_slice(&0x40u32.to_le_bytes());
        lighting[12..16].copy_from_slice(&0x4000_0017u32.to_le_bytes());
        let cache = CacheRecord {
            handle: 0x7a00_0000,
            owner: 0x7100_0000,
            sampled_at: 22,
            used_at: 23,
            sampled: 1,
            lit: 1,
            sample: [0; SAMPLE_BYTES],
            lighting,
            lod: [3, u8::MAX, 0, 5],
            history: [[0; 16]; 4],
        };
        assert_eq!(cache.palette(), 0x40);
        assert_eq!(cache.palette_token(), 0x4000_0017);
        assert_eq!(cache.lod_of(0), Some(3));
        assert_eq!(cache.lod_of(1), None);
        assert_eq!(cache.lod_of(3), Some(5));
        assert_eq!(cache.lod_of(4), None);
        assert_eq!(cache.lod_of(-1), None);
    }
}
