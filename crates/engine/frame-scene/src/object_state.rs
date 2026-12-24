//! What the sim publishes for object extraction, by value, once a view's
//! lighting step has run (docs/engine/frame-scene/frame-scene.md, "6.1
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
    /// The camouflage handler's state, which a camouflage group's items
    /// take their second layer mask from.
    pub camo: CamoState,
    /// What the parts' shader LODs are chosen under.
    pub lod: LodScales,
}

/// The camouflage handler's state (`0x00041cc0`..`0x00041d02`): whether
/// the second camouflage layer lifts in for a camouflage group's items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct CamoState {
    /// The sample index (`0x004b9f5c`), `u32::MAX` for none.
    pub index: u32,
    /// The off byte (`0x004b9f88`).
    pub off: u8,
    /// The two strengths (`0x004b9f78`, `0x004b9f7c`).
    pub strengths: [f32; 2],
}

/// The object walk's image constants. Each optional group is read together
/// by the same branch. An unreadable group refuses only a walk using it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ObjectConstants {
    /// Minimum depth and pixel size multiplier.
    pub projection: Option<[f32; 2]>,
    /// Fade span scale, minimum and byte scale.
    pub fade: Option<[f32; 3]>,
    pub default_distance: Option<f32>,
    pub one: Option<f32>,
    pub epsilon: Option<f32>,
    pub camo_alpha: Option<f32>,
    /// Distance multipliers for full detail and the object's scale flag.
    pub local_scale: Option<f32>,
    pub object_scale: Option<f32>,
    /// Cuts for a model without usable thresholds, farthest first.
    pub default_cuts: Option<[f32; 5]>,
    pub fraction_max: Option<f32>,
    /// Keep-coarser and keep-finer fractions.
    pub hysteresis: Option<[f32; 2]>,
    /// Record writer scales for pixel size and attachment alpha.
    pub pixel_quantize: Option<f32>,
    pub shade_quantize: Option<f32>,
    /// Group rectangle lower bound. The upper bound shares `default_distance`.
    pub rect_min: Option<f32>,
    /// Half, depth multiplier and near plane, only for projected bounds.
    pub rect_projection: Option<[f32; 3]>,
    /// Tangent threshold, only for a sphere reaching past the near plane.
    pub rect_tiny: Option<f32>,
}

/// A camouflage shader lookup can fail before any object asks for it.
/// Preserve the reason for the overlay and omit it from the shader list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum CamoShader {
    Datum(u32),
    InvalidPointer,
    #[default]
    Unreadable,
}

/// The shader LOD chooser's view inputs (`0x0001bf50`). `None` does not
/// read; a chooser that uses it refuses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LodScales {
    /// The full-LOD byte (`0x004ba019`), which scales the pixel size.
    pub double: Option<u8>,
    /// What it scales by, an image constant.
    pub two: Option<f32>,
    /// The view's pixel scale per shader LOD bias, none to `lowest`
    /// (`0x00485b28`).
    pub scales: [Option<f32>; 8],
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
    /// Projection, visibility, model tier and overlay constants.
    pub constants: ObjectConstants,
    /// The overlay shader shared by the function evaluator and the walk.
    pub camo_shader: CamoShader,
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

/// What the view's lighting step (`0x0003dfe0` over a root's record) did
/// with a root lit by its own record this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum LightPass {
    /// Refreshed, or its palette reused this frame so the step skipped it
    /// as retail's setup does.
    Refreshed,
    /// The step did not reach it.
    NotRun,
    /// The lightmap store did not load.
    NoStore,
    /// The port stopped.
    Stopped(PassStop),
}

/// Why the lighting step's port stopped on a root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PassStop {
    /// A memory fault at `addr`.
    Memory { addr: u32 },
    /// An unmasked SSE exception.
    Simd,
    /// An unmasked x87 exception or an operation the x87 model stops on.
    X87(u32),
    /// An integer division by zero.
    Divide,
    /// A loop past the port's budget.
    Unbounded,
    /// Tag data the port cannot read.
    Data,
    /// A typed shadow would unbind a live texture.
    BoundTexture,
}

/// Bytes of the light the refresh copies into a record (`+0x54`).
pub const LIGHT_BYTES: usize = 0x54;

/// The light the setup's refresh (`0x0003db00`) copies into the record of
/// an object of class [`LightClass::Scene`] or [`LightClass::Structure`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceLight {
    /// The light's bytes: the scene lighting's `+0x1c` or the active
    /// structure's light `+8`.
    Light([u8; LIGHT_BYTES]),
    /// The structure light index is not below the structure's light count
    /// (`+0x22c`).
    OutOfRange { index: u16, count: u32 },
}

impl SourceLight {
    /// The light's bytes; `None` for an index out of range.
    pub fn bytes(&self) -> Option<&[u8; LIGHT_BYTES]> {
        match self {
            Self::Light(bytes) => Some(bytes),
            Self::OutOfRange { .. } => None,
        }
    }
}

/// One lightmap placement row (`0x0002d000`'s placed arm), as the record
/// writer's light class reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Placement {
    /// The placement (body `+0x134`, `& 0x7ff`).
    pub index: u16,
    /// The tag identity the row lights (row `+8`); `None` when the row
    /// does not read.
    pub identity: Option<u32>,
    /// Whether the block it maps to is resident (`0x0012de70(block + 0xc,
    /// 3)` without a queue entry); `None` when the block does not read.
    pub resident: Option<bool>,
}

/// The active structure's lightmap group as the record writer's light
/// class (`0x0002d000`) reads it: whether its placed arm runs and the rows
/// of the placements the published objects name.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StructureLightmap {
    /// The lightmap (`[0x004e0344]`) has a group (`+0x80` above 0), there
    /// is an active structure (`[0x004e0348]`), and the group is that
    /// structure's (`+4` is structure `+8`) with a set `+0x1c`.
    pub active: bool,
    placements: Vec<Placement>,
}

impl StructureLightmap {
    /// The group; a placement given twice keeps its first row.
    pub fn new(active: bool, mut placements: Vec<Placement>) -> Self {
        placements.sort_by_key(|p| p.index);
        placements.dedup_by_key(|p| p.index);
        Self { active, placements }
    }

    /// `index`'s row, when it was published.
    pub fn get(&self, index: u16) -> Option<&Placement> {
        let at = self.placements.binary_search_by_key(&index, |p| p.index).ok()?;
        self.placements.get(at)
    }

    pub fn len(&self) -> usize {
        self.placements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.placements.is_empty()
    }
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
    /// For a root of class [`LightClass::Own`], what the view's lighting
    /// step did with its record; `None` for any other class.
    pub pass: Option<LightPass>,
    /// For class [`LightClass::Scene`] or [`LightClass::Structure`], the
    /// light the refresh copies; `None` for any other class or when the
    /// source does not read.
    #[serde(skip)]
    pub light: Option<SourceLight>,
    /// The object function values a Halo 3 material's inputs read when
    /// the object is a weapon (Halo 2's object functions of the same
    /// names, `render_bridge::native_scene_lists::setup::functions::weapon`);
    /// empty for any other object.
    pub functions: crate::FunctionValues,
}

/// What the object function evaluator (`0x000bab40`, scripted override
/// first) answered for one name of an object at publish.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum FunctionAnswer {
    /// The value the lighting callback `0x000be8b0` hands a property: the
    /// evaluator's value, or 0 when it answers false.
    Value(f32),
    /// The evaluator declined the name, and why.
    Declined(&'static str),
}

/// An object's function values at publish, by name: name 0 and every
/// function input a shader its records can draw with names (its render
/// model's materials, its camouflage, variant and function overlays), and
/// the function overlay's own name. The walk takes the names its parts'
/// shaders read from here, never from the evaluator.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ObjectFunctions {
    answers: Vec<(u32, FunctionAnswer)>,
}

impl ObjectFunctions {
    /// The answers; a name given twice keeps its first.
    pub fn new(mut answers: Vec<(u32, FunctionAnswer)>) -> Self {
        let mut seen = std::collections::HashSet::new();
        answers.retain(|(name, _)| seen.insert(*name));
        answers.sort_by_key(|(name, _)| *name);
        Self { answers }
    }

    /// `name`'s answer, when it was evaluated.
    pub fn get(&self, name: u32) -> Option<FunctionAnswer> {
        let at = self.answers.binary_search_by_key(&name, |(n, _)| *n).ok()?;
        Some(self.answers[at].1)
    }

    pub fn len(&self) -> usize {
        self.answers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }
}

/// The pose a unit draws when it is not the sim's: a speaking unit's
/// blended copy (`0x000bd7ca`..`0x000bd907`) and the look adjust's turned
/// nodes (`0x000bd934`), made at publish from the arena's animation cache
/// and the observers, and drawn by the walk in place of the sim's pose.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum DrawnPose {
    /// The model's node matrices (`0x34` bytes each), as the setup draws
    /// them.
    Matrices(Vec<u8>),
    /// The pose did not build, and why: the object draws nothing.
    Refused(String),
}

/// A view's records: its globals and each visible object's and
/// attachment's record, by handle.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ObjectRecords {
    pub view: ViewRecord,
    /// The active structure's lightmap group.
    pub lightmap: StructureLightmap,
    objects: Vec<ObjectRecord>,
    /// Each object's function values, by handle.
    functions: Vec<(u32, ObjectFunctions)>,
    /// The drawn pose of each unit that does not draw the sim's, by handle.
    poses: Vec<(u32, DrawnPose)>,
}

/// Sorted by handle, the first of a repeat kept.
fn by_handle<T>(mut entries: Vec<(u32, T)>) -> Vec<(u32, T)> {
    let mut seen = std::collections::HashSet::new();
    entries.retain(|(handle, _)| seen.insert(*handle));
    entries.sort_by_key(|(handle, _)| *handle);
    entries
}

fn find<T>(entries: &[(u32, T)], handle: u32) -> Option<&T> {
    let at = entries.binary_search_by_key(&handle, |(h, _)| *h).ok()?;
    Some(&entries[at].1)
}

impl ObjectRecords {
    /// The view's records; a handle given twice keeps its first record.
    pub fn new(view: ViewRecord, mut objects: Vec<ObjectRecord>) -> Self {
        objects.sort_by_key(|o| o.handle);
        objects.dedup_by_key(|o| o.handle);
        Self { view, lightmap: StructureLightmap::default(), objects, functions: Vec::new(), poses: Vec::new() }
    }

    /// The records with the active structure's lightmap group.
    pub fn with_lightmap(mut self, lightmap: StructureLightmap) -> Self {
        self.lightmap = lightmap;
        self
    }

    /// The records with each object's function values; a handle given
    /// twice keeps its first.
    pub fn with_functions(mut self, functions: Vec<(u32, ObjectFunctions)>) -> Self {
        self.functions = by_handle(functions);
        self
    }

    /// The records with the drawn poses; a handle given twice keeps its
    /// first.
    pub fn with_poses(mut self, poses: Vec<(u32, DrawnPose)>) -> Self {
        self.poses = by_handle(poses);
        self
    }

    /// `handle`'s function values, when it was published.
    pub fn functions(&self, handle: u32) -> Option<&ObjectFunctions> {
        find(&self.functions, handle)
    }

    /// `handle`'s drawn pose: `None` when it draws the sim's.
    pub fn pose(&self, handle: u32) -> Option<&DrawnPose> {
        find(&self.poses, handle)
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
        ObjectRecord {
            handle,
            parent: u32::MAX,
            class,
            cache: None,
            extra_resident: Some(false),
            pass: None,
            light: None,
            functions: Default::default(),
        }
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

    #[test]
    fn a_lightmap_answers_each_placement_and_keeps_the_first_of_a_repeat() {
        let row = |index, identity| Placement { index, identity: Some(identity), resident: Some(true) };
        let lightmap = StructureLightmap::new(true, vec![row(9, 0xe0), row(2, 0xe1), row(9, 0xe2)]);
        assert_eq!(lightmap.len(), 2);
        assert_eq!(lightmap.get(9).and_then(|p| p.identity), Some(0xe0));
        assert_eq!(lightmap.get(2).and_then(|p| p.identity), Some(0xe1));
        assert!(lightmap.get(3).is_none());
        let records = ObjectRecords::new(ViewRecord::default(), Vec::new()).with_lightmap(lightmap.clone());
        assert_eq!(records.lightmap, lightmap);
        assert!(!ObjectRecords::new(ViewRecord::default(), Vec::new()).lightmap.active);
    }

    #[test]
    fn function_values_answer_by_handle_and_name_and_keep_the_first_of_a_repeat() {
        let one = ObjectFunctions::new(vec![
            (9, FunctionAnswer::Value(0.5)),
            (0, FunctionAnswer::Value(1.0)),
            (9, FunctionAnswer::Value(0.25)),
            (7, FunctionAnswer::Declined("script")),
        ]);
        assert_eq!(one.len(), 3);
        assert_eq!(one.get(9), Some(FunctionAnswer::Value(0.5)));
        assert_eq!(one.get(7), Some(FunctionAnswer::Declined("script")));
        assert_eq!(one.get(8), None);
        let records = ObjectRecords::new(ViewRecord::default(), Vec::new()).with_functions(vec![
            (0x7100_0002, one.clone()),
            (0x7100_0001, ObjectFunctions::default()),
            (0x7100_0002, ObjectFunctions::default()),
        ]);
        assert_eq!(records.functions(0x7100_0002), Some(&one));
        assert!(records.functions(0x7100_0001).is_some_and(ObjectFunctions::is_empty));
        assert!(records.functions(0x7100_0003).is_none());
    }

    #[test]
    fn a_drawn_pose_answers_by_handle_and_none_draws_the_sims() {
        let records = ObjectRecords::new(ViewRecord::default(), Vec::new()).with_poses(vec![
            (0x7100_0004, DrawnPose::Matrices(vec![1; 0x34])),
            (0x7100_0001, DrawnPose::Refused("clip".to_owned())),
            (0x7100_0004, DrawnPose::Refused("repeat".to_owned())),
        ]);
        assert_eq!(records.pose(0x7100_0004), Some(&DrawnPose::Matrices(vec![1; 0x34])));
        assert_eq!(records.pose(0x7100_0001), Some(&DrawnPose::Refused("clip".to_owned())));
        assert_eq!(records.pose(0x7100_0002), None);
    }

    #[test]
    fn a_source_light_gives_its_bytes_and_none_out_of_range() {
        let mut bytes = [0u8; LIGHT_BYTES];
        bytes[LIGHT_BYTES - 1] = 7;
        assert_eq!(SourceLight::Light(bytes).bytes().map(|b| b[LIGHT_BYTES - 1]), Some(7));
        assert_eq!(SourceLight::OutOfRange { index: 4, count: 4 }.bytes(), None);
    }
}
