//! What an object draws with, by value: its lighting copy, the inputs'
//! defaults, the item key the guest picked, and its pose. Read from guest
//! memory by `scene_extract::layout` (`objects`, `object_lighting`); the
//! offsets live there, not here.

use serde::Serialize;

use crate::node::NodeMatrix;

/// The `vrtx` classification `0x0001cb20` picks for a section of geometry
/// classification `geometry` (the section's u16 at `+0x18`) and node
/// influences `influences` (its byte `+0x14`), of a tag with `count`
/// classifications: 0 and 1 and 2 as they are, 3 (weighted nodes) the
/// influences plus 2 when that is below `count`, else 0; `None` past 3
/// (the jump table has four entries). The layer-3 draw reads `+0x14`; the
/// draw modes 4 and 5 read `+0x15` instead (`0x0001cabd`), not taken here.
pub fn classification(geometry: u16, influences: u8, count: u32) -> Option<u32> {
    Some(match geometry {
        0..=2 => u32::from(geometry),
        3 => {
            let c = u32::from(influences) + 2;
            if c < count { c } else { 0 }
        }
        _ => return None,
    })
}

/// Bytes of an object's lighting the inputs read (`0x78`).
pub const LIGHTING_BYTES: u32 = 0x78;
/// Its words.
pub const LIGHTING_WORDS: usize = (LIGHTING_BYTES / 4) as usize;

/// One object's lighting: a copy of the `0x78` bytes the inputs read,
/// taken when the hook meets the object (the cache record is relit and
/// reused after the frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Lighting {
    pub words: [u32; LIGHTING_WORDS],
    /// The root value (`scene_extract::layout::object_lighting::root_value`)
    /// of the object `+0` names, read with the words; `None` when the walk
    /// did not finish (unreadable memory, a cycle): inputs 40 and 37 are
    /// then not given.
    pub root: Option<u32>,
    /// The object's function values a shader's animated properties name
    /// (`0x0001b230` asks the lighting's callback `+4` with the lighting
    /// `+0`'s object); empty where none were evaluated.
    pub functions: FunctionValues,
}

/// Most names one lighting carries: the distinct function inputs of the
/// shaders its object's parts draw with.
pub const FUNCTION_NAMES: usize = 24;

/// Function values by name, as the object's lighting callback answers
/// them (`0x000be8b0`: `0x000bab40`'s value, or 0 when it answers false).
/// A fixed table so [`Lighting`] stays a plain copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FunctionValues {
    len: u8,
    /// (name, f32 bits), the first `len` in use.
    entries: [(u32, u32); FUNCTION_NAMES],
}

/// Halo 2's string IDs of the weapon functions a Halo 3 material's inputs
/// name, the immediates the weapon import handler `ff5f0` compares the
/// name with (`crates/engine/engine/src/sim_objects/functions/weapon.rs`):
/// a digit of magazine 0's rounds times 0.1 (`0x000ffb4d`, `0x000ffbbd`).
pub const PRIMARY_AMMUNITION_ONES: u32 = 0x1700_056b;
/// See [`PRIMARY_AMMUNITION_ONES`].
pub const PRIMARY_AMMUNITION_TENS: u32 = 0x1700_056c;
/// The weapon's heat, body `+0x180` clamped (`0x000ff7d6`).
pub const HEAT: u32 = 0x0400_0567;
/// Magazine 0's rounds over its loaded maximum (`0x000ffab3`).
pub const PRIMARY_AMMUNITION: u32 = 0x1200_056a;
/// The weapon functions a Halo 3 material reads, evaluated for a weapon.
pub const WEAPON_INPUTS: [u32; 4] = [PRIMARY_AMMUNITION_ONES, PRIMARY_AMMUNITION_TENS, HEAT, PRIMARY_AMMUNITION];

/// The keys of the two values read from the object's body for Halo 3
/// materials, which are not Halo 2 string ids (a string id's top byte is
/// its text's length, never `0xff`): the body vitality (body `+0xec`) and
/// the shield vitality (`+0xf0`), each clamped to 0 to 1
/// (`render_bridge::native_scene_lists::setup::view::object_functions`).
pub const BODY_VITALITY: u32 = 0xff00_0001;
/// See [`BODY_VITALITY`].
pub const SHIELD_VITALITY: u32 = 0xff00_0002;
/// A value 0 to 1 every object keeps, from its handle (Halo 3's
/// `random_glow`, random per object).
pub const RANDOM_GLOW: u32 = 0xff00_0003;
/// 1 while a unit speaks a line (its dialogue block's line word is
/// positive), else 0 (Halo 3's `talking`).
pub const TALKING: u32 = 0xff00_0004;
/// A unit's driver's seat's power, 0 to 1 (`UnitPart::SEAT_POWER`, seat 0;
/// Halo 3's `driver_seat_power`).
pub const DRIVER_SEAT_POWER: u32 = 0xff00_0005;
/// The driver's seat's power again (Halo 3's `occupied_boost`, which rises
/// with the seat occupied).
pub const OCCUPIED_BOOST: u32 = 0xff00_0006;

impl FunctionValues {
    /// Adds `name`'s value; `false` when the table is full (the name is
    /// then not given). A name already held keeps its first value.
    pub fn insert(&mut self, name: u32, value: f32) -> bool {
        if self.get(name).is_some() {
            return true;
        }
        let at = usize::from(self.len);
        if at == FUNCTION_NAMES {
            return false;
        }
        self.entries[at] = (name, value.to_bits());
        self.len += 1;
        true
    }

    /// `name`'s value, when it was evaluated.
    pub fn get(&self, name: u32) -> Option<f32> {
        self.entries[..usize::from(self.len)].iter().find(|e| e.0 == name).map(|e| f32::from_bits(e.1))
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Lighting {
    /// The word at byte `offset`.
    pub fn word(&self, offset: u32) -> u32 {
        self.words[(offset / 4) as usize]
    }

    /// Three words from byte `offset`.
    pub fn vector(&self, offset: u32) -> [u32; 3] {
        [self.word(offset), self.word(offset + 4), self.word(offset + 8)]
    }

    /// The colour slots in use (`+0x74`).
    pub fn colour_count(&self) -> u8 {
        self.word(0x74) as u8
    }

    /// The byte `+0x76` the build picks the implementation by.
    pub fn implementation_byte(&self) -> u8 {
        (self.word(0x74) >> 16) as u8
    }
}

/// What the inputs fall back on without a lighting (or past the colour
/// count), read from the globals at the same time as the lighting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Defaults {
    pub vector: [u32; 3],
    pub colour: [u32; 3],
}

/// What one layer-3 item draws, as the guest picked it: its render record,
/// the shader the item names (`+8`), the record key's section (bits 9..17)
/// and part (bits 0..3, the index into the section's parts), and the
/// layer-3 implementation the record's `+0` picks
/// (`scene_extract::layout::object_nodes::record_implementation`). A
/// world layer's item ([`crate::LayerItem`]) takes its part from its
/// argument's low byte instead, the index its draw takes. The
/// native pass draws exactly this part with exactly this implementation,
/// or the item keeps its D3D draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct ItemKey {
    pub record: u16,
    pub shader: u32,
    pub section: u16,
    pub part: u8,
    pub implementation: usize,
}

/// One object as the native pass draws it this view.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ObjectFrame {
    pub handle: u32,
    /// The definition tag datum.
    pub definition: u32,
    /// World-space node matrices, in model node order.
    pub nodes: Vec<NodeMatrix>,
    /// World bounding sphere: centre, radius.
    pub sphere: ([f32; 3], f32),
    /// Its lighting, copied from its render-state cache record; `None`
    /// without one.
    pub lighting: Option<Lighting>,
    /// The inputs' defaults, read with it; `None` when they do not read.
    pub defaults: Option<Defaults>,
}

/// What the render thread's planning of one view's layer-3 objects reads
/// beyond the scene's instances, parts and rows, taken by value on the
/// game thread when the objects are extracted
/// (docs/engine/frame-scene/frame-scene.md, "6.1 Object planning on the
/// render thread"). With it the planner names no guest memory.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ObjectPlanInputs {
    /// The view, by index in [`crate::FrameScene::views`] (a key can be
    /// recorded twice).
    pub view: u32,
    /// The instances the objects stage pushed, by index in
    /// [`crate::FrameScene::instances`]: the planner draws these and no
    /// others of the view (the first person's are its own stage's).
    pub instances: std::ops::Range<u32>,
    /// The render clock in seconds (`layer_pass::render_time`); `None`
    /// when it did not read.
    pub time: Option<f64>,
    /// The cinematic's reflection tint, while a script sets it.
    pub tint: Option<[f32; 4]>,
    /// The material bank's register 2 at the layer's entry (`c[20]`);
    /// `None` when it did not read.
    pub row20: Option<[u32; 4]>,
    /// The stipple rows of each faded record that masks anything, by
    /// instance and section (layer 3 draws under the stipple).
    pub fades: Vec<SectionFade>,
    /// Each section lit by the structure's lightmap placement, with the
    /// streams the placement gives it.
    pub structure_lit: Vec<StructureLitSection>,
    /// The stream format table's bytes (`object_streams::StreamFormats`);
    /// `None` when it did not read, or no part needs it.
    pub stream_formats: Option<Vec<u8>>,
    /// The bytes of each structure stream a draw gathers, by its guest
    /// address and length.
    pub stream_bytes: Vec<StreamBytes>,
}

impl ObjectPlanInputs {
    /// The stipple rows `instance`'s `section` draws with, when faded.
    pub fn fade(&self, instance: u32, section: u16) -> Option<[u32; 32]> {
        self.fades.iter().find(|f| f.instance == instance && f.section == section).map(|f| f.rows)
    }

    /// The lightmap placement of `instance`'s `section`, and its streams.
    pub fn structure_lit(&self, instance: u32, section: u16) -> Option<&StructureLitSection> {
        self.structure_lit.iter().find(|s| s.instance == instance && s.section == section)
    }

    /// The `len` bytes at `data` the game thread took, exactly.
    pub fn bytes(&self, data: u32, len: usize) -> Option<&[u8]> {
        self.stream_bytes.iter().find(|b| b.data == data && b.bytes.len() == len).map(|b| b.bytes.as_slice())
    }
}

/// A faded record's stipple rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct SectionFade {
    /// The instance's handle ([`crate::InstanceKey`]'s value).
    pub instance: u32,
    pub section: u16,
    pub rows: [u32; 32],
}

/// A section whose record names a lightmap placement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StructureLitSection {
    pub instance: u32,
    pub section: u16,
    pub placement: u16,
    /// The streams the placement gives the section, or why they did not
    /// read (`scene_extract::layout::structure_lit::streams`).
    pub streams: Result<StructureStreams, String>,
}

/// The streams a structure-lit draw adds: each `None` where the block
/// leaves it out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StructureStreams {
    pub colour: Option<StructureStream>,
    pub lighting: Option<StructureStream>,
}

/// One added stream: its declared type, its stride and the guest address
/// of the section's first vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct StructureStream {
    pub kind: u8,
    pub stride: u8,
    pub data: u32,
}

/// Bytes of guest memory taken by value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StreamBytes {
    pub data: u32,
    pub bytes: Vec<u8>,
}

/// What a draw belongs to in the BSP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Owner {
    /// A cluster, by index in `sbsp+0x9c`.
    Cluster(u32),
    /// An instanced-geometry placement, by index in `sbsp+0x140`.
    Instance(u32),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_values_are_found_by_name_and_the_first_value_stays() {
        let mut f = FunctionValues::default();
        assert!(f.is_empty() && f.get(7).is_none());
        assert!(f.insert(7, 0.5) && f.insert(9, 2.0) && f.insert(7, 3.0));
        assert_eq!((f.get(7), f.get(9), f.get(8)), (Some(0.5), Some(2.0), None));
    }

    #[test]
    fn plan_inputs_answer_by_instance_section_and_exact_bytes() {
        let inputs = ObjectPlanInputs {
            fades: vec![SectionFade { instance: 7, section: 1, rows: [3; 32] }],
            structure_lit: vec![StructureLitSection {
                instance: 7,
                section: 2,
                placement: 5,
                streams: Ok(StructureStreams::default()),
            }],
            stream_bytes: vec![StreamBytes { data: 0x8000_1000, bytes: vec![1, 2, 3, 4] }],
            ..Default::default()
        };
        assert_eq!(inputs.fade(7, 1), Some([3; 32]));
        assert_eq!(inputs.fade(7, 2), None);
        assert_eq!(inputs.structure_lit(7, 2).map(|s| s.placement), Some(5));
        assert!(inputs.structure_lit(8, 2).is_none());
        assert_eq!(inputs.bytes(0x8000_1000, 4), Some(&[1, 2, 3, 4][..]));
        assert_eq!(inputs.bytes(0x8000_1000, 8), None, "only the length taken");
    }

    #[test]
    fn a_full_table_does_not_take_another_name() {
        let mut f = FunctionValues::default();
        for name in 0..FUNCTION_NAMES as u32 {
            assert!(f.insert(name + 1, 1.0));
        }
        assert!(!f.insert(1000, 1.0) && f.get(1000).is_none());
        assert!(f.insert(1, 9.0), "a name already held is still taken");
    }
}
