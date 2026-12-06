//! Retail scene list production, on with the native renderer. A builder reads under the
//! guest-memory guard and proposes all its writes before any output
//! becomes visible.
mod geometry;
mod lights;
mod objects;
mod object_lod;
mod object_rows;
mod records;
mod refusal;
mod setup;
#[cfg(test)]
mod sim_view_tests;
pub(crate) use setup::{append_viewmodels, own_body_wanted, refuse_own_body, refuse_own_body_model};
pub use setup::{FirstPersonNative, take_first_person_natives};
pub use setup::{
    DisplayGeometry, DisplayPart, DisplaySection, MountedSections, SAMPLE_FRAME_DEPTH, display_model, display_model_why, frame_models,
    section_parts, FrameModelsError, NoRecords, ObjectFacts, SCENE_LIGHT_WORDS, object_facts, scene_lights, why_no_records,
    sample_first_person, sample_roots, publish_records, view_record,
};
mod transparents;
pub(crate) mod visibility_setup;
pub(crate) use transparents::dispatch_order;

use refusal::{ObjectModelRefusal, UnsupportedRefusal};
use std::collections::HashMap;
use std::sync::Arc;

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{self, Point};
use runtime::guest::Access;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use timeline::native::SceneList;

use hooks::{BuildError, Builder, Feature, Manifest};

const ID: &str = "native-scene-lists";
const NONE: u32 = u32::MAX;
const TAGS: u32 = guest_layout::tags::TAG_ENTRIES_GLOBAL;
const FRAME: u32 = 0x004b_a034;
const OBJECTS: u32 = engine::render_loop::occlusion::guest::OBJECTS;

pub struct NativeSceneLists;

/// The view's requested geometry detail. The MODE tag numbers its tiers
/// from coarsest to finest, opposite the "LOD 0" convention in most tools.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LodDetail {
    Retail,
    Scaled(f32),
    Highest,
}

impl LodDetail {
    pub const fn pixel_multiplier(self) -> f32 {
        match self {
            Self::Scaled(value) => value,
            Self::Retail | Self::Highest => 1.0,
        }
    }

    pub const fn guest_word(self) -> u32 {
        match self {
            Self::Highest => 0x7fff_ffff,
            other => other.pixel_multiplier().to_bits(),
        }
    }

    fn from_guest_word(word: u32) -> Self {
        let scale = f32::from_bits(word);
        match word {
            0x7fff_ffff => Self::Highest,
            _ if scale.is_normal() && scale > 0.0 && scale != 1.0 => Self::Scaled(scale),
            _ => Self::Retail,
        }
    }
}

/// The renderer's two LOD selections, sampled at the same view boundary.
/// The first word serves the guest and exact reference. The display word
/// follows it, in the render context's private allocation.
#[derive(Clone, Copy)]
pub struct ViewLodScale(u32);

impl ViewLodScale {
    pub const MODEL_VIEW: u32 = 1 << 31;

    pub const fn new(guest_word: u32) -> Self {
        Self(guest_word)
    }

    pub fn read(self, m: &dyn GuestMemory) -> LodDetail {
        m.u32(self.0).map_or(LodDetail::Retail, LodDetail::from_guest_word)
    }

    pub fn display(self, m: &dyn GuestMemory) -> LodDetail {
        m.u32(self.0 + 4).map_or(LodDetail::Retail, |word| {
            LodDetail::from_guest_word(word & !Self::MODEL_VIEW)
        })
    }
}

impl NativeSceneLists {
    /// Configure the replacement object setup and record writer for this view.
    pub fn with_lod_scale(scale: ViewLodScale) -> impl Feature {
        ScaledSceneLists(Some(scale))
    }
}

struct ScaledSceneLists(Option<ViewLodScale>);

impl Feature for NativeSceneLists {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Rust scene list builders").always_on().doc("docs/rewrites/native-render/native-renderer.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        ScaledSceneLists(None).build(b)
    }
}

impl Feature for ScaledSceneLists {
    fn manifest(&self) -> Manifest {
        NativeSceneLists.manifest()
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        engine::light_frusta::arm::set_on(true);
        install(
            b,
            Seam::Function(&points::SCENE_CLUSTER_GATHER, 4),
            object_rows::gather,
        );
        install(
            b,
            Seam::Function(&points::SCENE_OBJECT_ORDER, 4),
            objects::order,
        );
        install(
            b,
            Seam::Function(&points::SCENE_GEOMETRY_GATHER, 4),
            geometry::gather,
        );
        let scale = self.0;
        // A call the setup cannot build panics ([`setup_call`]).
        install(
            b,
            Seam::Function(&points::OBJECT_RENDER_SETUP, 20),
            move |m, cpu| setup_call(m, cpu, scale.map_or(LodDetail::Retail, |scale| scale.read(m))),
        );
        install(
            b,
            Seam::CallSite(
                &points::OBJECT_RECORD_APPEND,
                points::OBJECT_RECORD_APPENDED,
                SceneList::ObjectRecord,
            ),
            move |m, cpu| records::build(m, cpu, scale.map_or(1.0, |scale| scale.read(m).pixel_multiplier())),
        );
        install(
            b,
            Seam::Function(&points::VISIBLE_LIGHT_LIST, 4),
            lights::visible,
        );
        install(
            b,
            Seam::Function(&points::LIGHT_GEOMETRY_FLAGS, 16),
            lights::geometry,
        );
        install(
            b,
            Seam::Function(&points::LIGHT_EXTRA_CASTER, 4),
            lights::extra_caster,
        );
        install(
            b,
            Seam::Function(&points::TRANSPARENT_EFFECT_ENTRY, 8),
            transparents::effect,
        );
        install(
            b,
            Seam::Function(&points::TRANSPARENT_POLYGON_ENTRY, 32),
            transparents::polygon,
        );
        install(
            b,
            Seam::Sites(
                &points::TRANSPARENT_GEOMETRY_ENTRY,
                &points::TRANSPARENT_GEOMETRY_QUEUED,
                SceneList::TransparentGeometry,
            ),
            transparents::geometry,
        );
        install(
            b,
            Seam::Sites(
                &points::TRANSPARENT_ORDER_BEGIN,
                &points::TRANSPARENT_ORDER_READY,
                SceneList::Transparents,
            ),
            transparents::build,
        );
        Ok(())
    }
}

/// The existing pre-trim checks, for FrameScene's read-only extraction.
pub(crate) fn light_candidate_eligible(
    m: &dyn GuestMemory,
    record: u32,
    definition: u32,
    flags: u32,
) -> Option<bool> {
    lights::candidate_eligible(m, record, definition, flags).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Memory,
    Layout,
    Unsupported(UnsupportedRefusal),
    Residency,
    Lighting(LightingRefusal),
    Palette(PaletteRefusal),
    ObjectModel(ObjectModelRefusal),
    /// The main view's part items (`0x00041040`, `setup::frame_models`)
    /// do not read for a record: a shader of a virtual group, a level
    /// table with no levels, or a record with no node matrices.
    PartItems,
}

/// Why the object setup cannot build an object's lighting: the source and
/// its values, as a refused call's counter cause and as the one_frame
/// panic names it (docs/rewrites/native-render/objects/native-objects.md, "Object setup").
#[derive(Clone, Copy, PartialEq, Eq)]
enum LightingRefusal {
    /// `0x0003ddd0` gives no record for `object`: the cache is full and no
    /// record is old enough to take over.
    CacheFull { object: u32 },
    /// The body's BSP lighting index `+0xd0` is past the active
    /// structure's `count` (`+0x22c`).
    BspLight { object: u32, index: u16, count: u32 },
    /// The root `object`'s record is due a sample: `0x0003db00` calls the
    /// sample `0x0003dfe0` at `0x0003db98`, which the frame's pass
    /// (`sample_roots`) runs before the setup, and `cause` says why it did
    /// not refresh this record. `last` is the record's sample frame `+8`
    /// (`-1`: never sampled), `frame` the render frame `0x004ba034`,
    /// `sampled` and `lit` the record's bytes `+2` and `+3`, `period` the
    /// frames a sample lasts at the object's `pixels`.
    SampleDue {
        object: u32,
        record: u32,
        last: u32,
        frame: u32,
        sampled: u8,
        lit: u8,
        period: u32,
        /// The object's projected size, as `f32` bits.
        pixels: u32,
        cause: SampleCause,
    },
    /// The child `object`'s record is owned by `owner` (`+4`) when it
    /// takes its root's sample.
    ChildOwner { object: u32, owner: u32 },
    /// After the lighting copies, the record of `object` is owned by
    /// `owner` (`+4`).
    RecordOwner { object: u32, owner: u32 },
    /// A view outside 0 to 3 has no permutation history (record `+0xc0`)
    /// for the third-person model of the body at `body`.
    History { body: u32 },
    /// Render record `record`'s lighting pointer (`+objects::RECORD_LIGHTING`)
    /// does not read.
    RenderRecordPointer { record: u32 },
    /// Render record `record`'s lighting at `lighting` names no readable
    /// owner.
    RenderRecordOwner { record: u32, lighting: u32 },
    /// The lighting at `lighting` (owner `owner`) does not read as
    /// `frame_scene::Lighting`.
    LightingRead { lighting: u32, owner: u32 },
    /// A first-person part's render record `record` has no object owner.
    FirstPersonOwner { record: u16 },
    /// The frame path reached `object`, whose record the sim did not
    /// publish (`publish_records`): its lighting record and geometry
    /// answer are not there to read.
    Unpublished { object: u32 },
    /// The frame path's record writer reached lightmap placement
    /// `placement`, whose row the sim did not publish
    /// (`ObjectRecords::lightmap`).
    Placement { placement: u32 },
}

/// Why the frame's `0x0003dfe0` pass left a root's record due.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SampleCause {
    /// The pass did not reach the root this frame: the guest's setup call
    /// (`OBJECT_RENDER_SETUP`) has no pass before it.
    NotRun,
    /// The lightmap store did not load (`engine::sim_lightmap::Gap`).
    Store,
    /// The port stopped: a memory fault, or a float exception or operation
    /// the x87 and SSE models stop on.
    Port(frame_scene::PassStop),
}

impl SampleCause {
    /// Why the pass left the root due; `None` when it refreshed it.
    fn of(pass: frame_scene::LightPass) -> Option<Self> {
        match pass {
            frame_scene::LightPass::Refreshed => None,
            frame_scene::LightPass::NotRun => Some(Self::NotRun),
            frame_scene::LightPass::NoStore => Some(Self::Store),
            frame_scene::LightPass::Stopped(stop) => Some(Self::Port(stop)),
        }
    }
}

impl std::fmt::Display for SampleCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRun => write!(f, "did not run for it this frame"),
            Self::Store => write!(f, "has no lightmap store to sample"),
            Self::Port(e) => write!(f, "stopped: {e:?}"),
        }
    }
}

/// The panic text: the source, then its values.
impl std::fmt::Debug for LightingRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::CacheFull { object } => {
                write!(
                    f,
                    "cache full: no record for {object:#010x} and none old enough to take over"
                )
            }
            Self::BspLight {
                object,
                index,
                count,
            } => {
                write!(
                    f,
                    "BSP light: {object:#010x}'s index {index} past the structure's {count}"
                )
            }
            Self::SampleDue {
                object,
                record,
                last,
                frame,
                sampled,
                lit,
                period,
                pixels,
                cause,
            } => write!(
                f,
                "sample due: {object:#010x}'s record {record:#x} last sampled at frame {} (now {frame}, \
                 sampled {sampled}, lit {lit}, a sample lasts {period} frames at {pixels} pixels): \
                 0x0003dfe0 {cause}",
                last as i32,
                pixels = f32::from_bits(pixels)
            ),
            Self::ChildOwner { object, owner } => {
                write!(
                    f,
                    "child owner: {object:#010x}'s record is owned by {owner:#010x}"
                )
            }
            Self::RecordOwner { object, owner } => {
                write!(
                    f,
                    "record owner: {object:#010x}'s record is owned by {owner:#010x}"
                )
            }
            Self::History { body } => {
                write!(
                    f,
                    "history: body {body:#x}'s model has no permutation history outside views 0 to 3"
                )
            }
            Self::RenderRecordPointer { record } => {
                write!(
                    f,
                    "render record: record at {record:#x}'s lighting pointer does not read"
                )
            }
            Self::RenderRecordOwner { record, lighting } => {
                write!(
                    f,
                    "render record: record at {record:#x}'s lighting {lighting:#x} names no owner"
                )
            }
            Self::LightingRead { lighting, owner } => {
                write!(
                    f,
                    "lighting read: {lighting:#x} (owner {owner:#010x}) does not read"
                )
            }
            Self::FirstPersonOwner { record } => {
                write!(
                    f,
                    "first person: render record {record} has no object owner"
                )
            }
            Self::Unpublished { object } => {
                write!(f, "unpublished: the sim published no record for object {object:#010x}")
            }
            Self::Placement { placement } => {
                write!(f, "unpublished: the sim published no lightmap row for placement {placement:#x}")
            }
        }
    }
}


/// Why the object setup cannot build a palette (`0x00487b1c`'s rows) or
/// the pose it composes: the source and its values, as a refused call's
/// counter cause and as the one_frame panic names it
/// (docs/rewrites/native-render/objects/native-objects.md, "Object setup").
#[derive(Clone, Copy, PartialEq, Eq)]
enum PaletteRefusal {
    /// `palette::size`: more than 127 nodes or 255 blend weights at `lod`.
    Size { nodes: u32, weights: u32, lod: u8 },
    /// `palette::size`: the rows total 0 or more than `u16::MAX`.
    Total { total: u32 },
    /// `palette::fill`: a node count of 0 or more than 127.
    Nodes { nodes: u32 },
    /// `palette::fill`: more than 255 blends, or blends with no table.
    Blends { blends: u32, table: u32 },
    /// A non-finite pose matrix, or (`rest`) inverse rest matrix, of `node`.
    Matrix { node: u32, rest: bool },
    /// Blend `blend`'s weight slot `slot` names a row past the `rows` built.
    BlendRow {
        blend: u32,
        slot: u32,
        index: u8,
        rows: u32,
    },
    /// Blend `blend`'s weight `slot` is not finite (`bits`).
    BlendWeight { blend: u32, slot: u32, bits: u32 },
    /// The pose is dirty and a drawn section (`section`) is in the model's
    /// pose-section set: `0x000bd7b2` would evaluate it at setup time.
    DirtyPose { section: u8 },
    /// A speaking unit's overlay (`setup::overlay`): the record block at
    /// body `+0x110` (`size` bytes, 32 a record) holds none, more than the
    /// node mask's 256, or fewer than the model's `nodes`, so retail would
    /// draw rows it never copied.
    OverlayRecords { size: i16, nodes: u32 },
    /// The overlay's clip (`clip`: inheritance index low, element high)
    /// names a graph or an element that does not exist (`0x001daea0`).
    OverlayClip { clip: u32 },
    /// The overlay clip's resource has no cache entry or its read is
    /// outstanding: `0x001237e0` would load it and block until it lands.
    OverlayUnresident { clip: u32 },
    /// The animation kernel declined the overlay's `0x002798a0` call for
    /// the graph element at `element`.
    OverlaySample {
        element: u32,
        decline: engine::sim_anim::Decline,
    },
    /// An overlay clip's flag arrays (`bytes` each) pass the 32-byte node
    /// mask `0x0020adf0` writes.
    OverlayMask { bytes: i32 },
    /// The overlay's rebuild (`0x000bd897`) names a parent outside the
    /// records, or its arithmetic raises an unmasked exception.
    OverlayRebuild,
    /// The unit pose tail's node adjustments (`0x000bd934`, `0x001132f0`;
    /// `setup::adjust`) raised an unmasked SSE exception, or the marker's
    /// group holds more groups or instances than the lookup gathers.
    UnitNodeAdjustments,
    /// A unit's state block offset at body `+field` is negative.
    StateOffset { field: u16, offset: i16 },
    /// The body's node matrix block (`+0x116` offset, `+0x114` bytes) does
    /// not hold the model's `nodes`.
    PoseBlock {
        position: i16,
        size: i16,
        nodes: u32,
    },
    /// A locked pose under the pose override or the sky override.
    LockedPose,
    /// A first-person model of more than 64 nodes.
    FirstPersonNodes { nodes: u32 },
    /// No mounted node map for `section` (the model has `maps`).
    NodeMap { section: u8, maps: u32 },
    /// The palette's rows (`rows` plus `remap`) pass the `reserved` count.
    Reserved {
        section: u8,
        rows: u32,
        remap: u32,
        reserved: u32,
    },
    /// `section`'s node map names `index`, past the `rows` it remaps from.
    RemapRow { section: u8, index: u8, rows: u32 },
    /// The composed row `row` is not finite.
    Row { row: u32 },
    /// The render record at `record` has no readable node rows.
    NodeRows { record: u32 },
}

/// The panic text: the source, then its values.
impl std::fmt::Debug for PaletteRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let float = |bits: u32| f32::from_bits(bits);
        match *self {
            Self::Size {
                nodes,
                weights,
                lod,
            } => {
                write!(
                    f,
                    "size: {nodes} nodes, {weights} weights at LOD {lod} (at most 127 and 255)"
                )
            }
            Self::Total { total } => write!(f, "size: {total} rows (1 to 65535)"),
            Self::Nodes { nodes } => write!(f, "fill: {nodes} nodes (1 to 127)"),
            Self::Blends { blends, table } => write!(f, "fill: {blends} blends, table {table:#x}"),
            Self::Matrix { node, rest } => {
                write!(
                    f,
                    "matrix: node {node}'s {} matrix is not finite",
                    if rest { "rest" } else { "pose" }
                )
            }
            Self::BlendRow {
                blend,
                slot,
                index,
                rows,
            } => {
                write!(f, "blend {blend} slot {slot}: row {index} of {rows}")
            }
            Self::BlendWeight { blend, slot, bits } => {
                write!(
                    f,
                    "blend {blend} slot {slot}: weight {} ({bits:#x})",
                    float(bits)
                )
            }
            Self::DirtyPose { section } => {
                write!(f, "dirty pose: section {section} is pose-dependent")
            }
            Self::OverlayRecords { size, nodes } => write!(
                f,
                "overlay records: {size} bytes for {nodes} nodes (1 to 256 records, at least the nodes)"
            ),
            Self::OverlayClip { clip } => {
                write!(f, "overlay clip {clip:#x}: no graph or element (0x1daea0)")
            }
            Self::OverlayUnresident { clip } => write!(
                f,
                "overlay clip {clip:#x}: not resident (0x1237e0 would load it and block)"
            ),
            Self::OverlaySample { element, decline } => {
                write!(f, "overlay sample: element {element:#x}: {decline}")
            }
            Self::OverlayMask { bytes } => {
                write!(f, "overlay mask: {bytes} bytes per flag array (at most 32)")
            }
            Self::OverlayRebuild => write!(
                f,
                "overlay rebuild (0xbd897): a parent outside the records or an unmasked exception"
            ),
            Self::UnitNodeAdjustments => write!(f, "unit node adjustments (0x1132f0)"),
            Self::StateOffset { field, offset } => write!(f, "body +{field:#x}: offset {offset}"),
            Self::PoseBlock {
                position,
                size,
                nodes,
            } => {
                write!(
                    f,
                    "pose block: offset {position}, {size} bytes for {nodes} nodes"
                )
            }
            Self::LockedPose => write!(f, "locked pose under an override"),
            Self::FirstPersonNodes { nodes } => {
                write!(f, "first person: {nodes} nodes (at most 64)")
            }
            Self::NodeMap { section, maps } => {
                write!(f, "node map: section {section} of {maps} mounted")
            }
            Self::Reserved {
                section,
                rows,
                remap,
                reserved,
            } => {
                write!(
                    f,
                    "reserve: section {section}, {rows} rows + {remap} remapped over {reserved}"
                )
            }
            Self::RemapRow {
                section,
                index,
                rows,
            } => {
                write!(f, "remap: section {section} names row {index} of {rows}")
            }
            Self::Row { row } => write!(f, "row {row} is not finite"),
            Self::NodeRows { record } => write!(f, "node rows: record {record:#x}"),
        }
    }
}
impl From<MemFault> for Refusal {
    fn from(_: MemFault) -> Self {
        Self::Memory
    }
}

type Result<T, E = Refusal> = std::result::Result<T, E>;

fn at(base: u32, offset: u32) -> Result<u32> {
    base.checked_add(offset).ok_or(Refusal::Layout)
}

fn ptr(m: &dyn GuestMemory, addr: u32) -> Result<u32> {
    match m.u32(addr)? {
        0 | NONE => Err(Refusal::Layout),
        value => Ok(value),
    }
}

fn stack(m: &dyn GuestMemory, cpu: &CpuAbi, offset: u32) -> Result<u32> {
    Ok(m.u32(at(cpu.esp, offset)?)?)
}

fn fp_supported(cpu: &CpuAbi) -> Result<()> {
    // All SSE exceptions masked, round to nearest, gradual underflow.
    if cpu.mxcsr & !0x3f != 0x1f80 {
        return Err(Refusal::Unsupported(UnsupportedRefusal::FloatState {
            mxcsr: cpu.mxcsr,
        }));
    }
    Ok(())
}

fn tag(m: &dyn GuestMemory, table: u32, datum: u32) -> Result<u32> {
    if datum == NONE {
        return Err(Refusal::Layout);
    }
    let entry = at(table, (datum & 0xffff) * 16)?;
    if m.u32(at(entry, 4)?)? != datum {
        return Err(Refusal::Layout);
    }
    ptr(m, at(entry, 8)?)
}

/// The tag group a tag instance names (`+0`, the group code as a `u32`).
const WEAP: u32 = u32::from_be_bytes(*b"weap");

/// The rounds in magazine 0 of weapon object `handle`, as Halo 2's
/// `primary_ammunition_ones` and `_tens` (`0x000ffb4d`, `0x000ffbbd`)
/// read them: body `+0x22c` (`i16`), when the object's `weap` definition
/// has a magazine (`+0x2c0`, the magazines' count). `None` for an object
/// that is no weapon or has no magazine. A Halo 3 material's map frame
/// follows them (docs/tools/h3/materials.md, "Map frames").
pub fn magazine_rounds(m: &dyn GuestMemory, handle: u32) -> Option<i32> {
    let objects = Pool::read(m, ptr(m, OBJECTS).ok()?, 12).ok()?;
    let body = objects.body(m, handle).ok()?;
    let datum = m.u32(body).ok()?;
    let tags = ptr(m, TAGS).ok()?;
    if datum == NONE || m.u32(at(tags, (datum & 0xffff) * 16).ok()?).ok()? != WEAP {
        return None;
    }
    let definition = tag(m, tags, datum).ok()?;
    if (m.u32(at(definition, 0x2c0).ok()?).ok()? as i32) <= 0 {
        return None;
    }
    Some(i32::from(m.u16(at(body, 0x22c).ok()?).ok()? as i16))
}

#[derive(Clone, Copy)]
struct Pool {
    data: u32,
    end: u32,
    stride: u32,
}

impl Pool {
    fn read(m: &dyn GuestMemory, header: u32, stride: u32) -> Result<Self> {
        let end = m.u32(at(header, 0x38)?)?;
        if !(1..=0x10000).contains(&stride) || end > 0x10000 || m.u32(at(header, 0x24)?)? != stride
        {
            return Err(Refusal::Layout);
        }
        Ok(Self {
            data: ptr(m, at(header, 0x44)?)?,
            end,
            stride,
        })
    }

    fn slot(self, m: &dyn GuestMemory, datum: u32) -> Result<u32> {
        let i = datum & 0xffff;
        if i >= self.end || datum == NONE || datum >> 16 == 0 {
            return Err(Refusal::Layout);
        }
        let slot = at(self.data, i * self.stride)?;
        if m.u16(slot)? != (datum >> 16) as u16 {
            return Err(Refusal::Layout);
        }
        Ok(slot)
    }

    fn body(self, m: &dyn GuestMemory, datum: u32) -> Result<u32> {
        ptr(m, at(self.slot(m, datum)?, 8)?)
    }
}

struct Write {
    addr: u32,
    bytes: Bytes,
}

enum Bytes {
    Byte([u8; 1]),
    Half([u8; 2]),
    Word([u8; 4]),
    Array(Vec<u8>),
}

impl Bytes {
    fn slice(&self) -> &[u8] {
        match self {
            Self::Byte(bytes) => bytes,
            Self::Half(bytes) => bytes,
            Self::Word(bytes) => bytes,
            Self::Array(bytes) => bytes,
        }
    }
}

#[derive(Default)]
struct Output {
    writes: Vec<Write>,
    eax: Option<u32>,
    ecx: Option<u32>,
    edx: Option<u32>,
    al: Option<u8>,
    pop: u32,
}

impl Output {
    fn add(&mut self, addr: u32, bytes: Bytes) {
        self.writes.push(Write { addr, bytes });
    }

    fn byte(&mut self, addr: u32, value: u8) {
        self.add(addr, Bytes::Byte([value]));
    }

    fn half(&mut self, addr: u32, value: u16) {
        self.add(addr, Bytes::Half(value.to_le_bytes()));
    }

    fn word(&mut self, addr: u32, value: u32) {
        self.add(addr, Bytes::Word(value.to_le_bytes()));
    }

    fn array(&mut self, addr: u32, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.add(addr, Bytes::Array(bytes));
        }
    }

    fn check_write(&self, mem: &Guest) -> Result<()> {
        for Write { addr, bytes } in &self.writes {
            mem.check(*addr, bytes.slice().len(), Access::Write, 1)
                .map_err(|_| Refusal::Memory)?;
        }
        Ok(())
    }

    fn publish(&self, mem: &mut Guest, pc: u32) -> Result<(), GuestFault> {
        for Write { addr, bytes } in &self.writes {
            mem.write_bytes_from(pc, *addr, bytes.slice(), 1)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Seam {
    Function(&'static Point, u32),
    Sites(&'static Point, &'static Point, SceneList),
    CallSite(&'static Point, u32, SceneList),
}

/// `OBJECT_RENDER_SETUP` (docs/rewrites/native-render/objects/native-objects.md, "Object setup").
/// A built call publishes its records, stamps and residency requests. A
/// call the setup cannot build panics with its cause ([`install`]); the
/// guest's setup never runs. The causes: a root object's due light sample
/// when no `sample_roots` pass ran before the call
/// (`LightingRefusal::SampleDue`), a locked pose (`Refusal::Palette`) and a
/// residency request that needs a new queue entry (`Refusal::Residency`).
/// Any view kind is built, the menus' model views among them.
fn setup_call(m: &dyn GuestMemory, cpu: &CpuAbi, lod: LodDetail) -> (SceneList, Result<Output>) {
    setup::build(m, cpu, lod)
}

/// What the object setup's residency step does for one geometry resource
/// (`0x0012de70`'s reproducible arms): the guest words it writes, in order.
#[derive(Debug, PartialEq, Eq)]
pub enum ResidencyRequest {
    /// The block is resident, or its request is already queued: the cache
    /// stamps and counters the guest would write.
    Made { resident: bool, writes: Vec<(u32, Vec<u8>)> },
    /// The request needs a new queue entry, a priority raise or a wait:
    /// the guest cache's own service, which the setup leaves to the guest.
    NeedsGuestService,
    /// The resource or the cache does not read.
    Unreadable,
}

/// The residency request the setup makes for `resource` (a geometry
/// resource record) with `request` as the guest's flags give it.
pub fn residency_request(m: &dyn GuestMemory, resource: u32, request: bool) -> ResidencyRequest {
    setup::residency_request(m, resource, request)
}

/// The stage can depend on the view kind, which is read by the builder.
fn install(
    b: &mut Builder,
    seam: Seam,
    build: impl Fn(&dyn GuestMemory, &CpuAbi) -> (SceneList, Result<Output>) + Send + Sync + 'static,
) {
    let point = match seam {
        Seam::Function(point, _) | Seam::Sites(point, _, _) | Seam::CallSite(point, _, _) => {
            point
        }
    };
    b.raw()
        .implement(point, "build scene list", move |cpu, ctx, addr| {
            if addr != point.base {
                unimplemented!("scene lists: hook at {addr:#x}, not {:#x}", point.base);
            }
            let runtime = Arc::clone(ctx.runtime());
            let missing = match seam {
                Seam::Function(_, _) => None,
                Seam::Sites(_, ready, stage) => {
                    (!runtime.read_dispatch(|d| d.has_generated(ready.base))).then_some(stage)
                }
                Seam::CallSite(_, ready, stage) => {
                    (!runtime.read_dispatch(|d| d.has_resume(ready))).then_some(stage)
                }
            };
            if let Some(stage) = missing {
                unimplemented!("scene lists: {stage:?} has no site to resume at");
            }
            let mut mem = runtime.memory();
            // The sim owns the object pool and the players: the builders
            // read them through its view, not the guest's stale copies.
            let (stage, output) = crate::sim_view::with_sim_owned(&*mem, |m| build(m, cpu));
            let output = match output.and_then(|output| output.check_write(&mem).map(|()| output)) {
                Ok(output) => output,
                Err(reason) => unimplemented!("scene lists: {stage:?} at {addr:#x}: {reason:?}"),
            };
            // Write preflight and publication share the same memory guard.
            // Read the return address before making any guest writes.
            let transfer = match seam {
                Seam::Function(_, pop) => match mem.ret(cpu, pop) {
                    Ok(transfer) => transfer,
                    Err(_) => unimplemented!("scene lists: {stage:?} at {addr:#x}: the return address does not read"),
                },
                Seam::Sites(_, ready, _) => TransferAbi::jump(ready.base),
                Seam::CallSite(_, ready, _) => TransferAbi::resume(ready),
            };
            output.publish(&mut mem, addr)?;
            if let Some(eax) = output.eax {
                cpu.eax = eax;
            }
            if let Some(ecx) = output.ecx {
                cpu.ecx = ecx;
            }
            if let Some(edx) = output.edx {
                cpu.edx = edx;
            }
            cpu.esp = cpu.esp.wrapping_add(output.pop);
            if let Some(al) = output.al {
                cpu.eax = (cpu.eax & !0xff) | u32::from(al);
            }
            stage.count_native();
            Ok(transfer)
        })
        .context_only()
        .replaces_guest()
        .last();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lod_scale_comes_from_the_supplied_view() {
        use guest_layout::memory::FlatMemory;
        let address = 0x10000;
        let scale = ViewLodScale::new(address);
        let mut live = FlatMemory::new(address, 4);
        assert_eq!(scale.read(&live), LodDetail::Retail);
        live.set_f32(address, 6.0).unwrap();
        let render_snapshot = live.clone();
        live.set_f32(address, 0.5).unwrap();
        assert_eq!(scale.read(&live), LodDetail::Scaled(0.5));
        assert_eq!(scale.read(&render_snapshot), LodDetail::Scaled(6.0));

        for invalid in [-1.0, f32::NAN, f32::INFINITY] {
            live.set_f32(address, invalid).unwrap();
            assert_eq!(scale.read(&live), LodDetail::Retail);
        }
        assert_eq!(scale.read(&FlatMemory::new(address + 4, 4)), LodDetail::Retail);
    }
}
