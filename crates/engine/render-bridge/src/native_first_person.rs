//! The first-person arms and weapon, drawn by the native GPU renderer from
//! the scene (docs/engine/native-render/objects/native-objects.md, "First person").
//!
//! `0x0003fdf0` is a cut producer ([`crate::cut`]): for both of its calls,
//! argument 0 (before the first-person lights `0x000404b0`) and argument 1
//! (after them), its body never runs, so nothing of it reaches the device,
//! and this feature answers the call. The answer is the scene's: the
//! first-person [`View`] holds the parts the arms and weapon draw, and
//! they draw in [`SLOT`] (slot 10), after the world's transparents
//! (slot 9) and with the first person's lights and sorted pass.
//!
//! There is no D3D fallback and no mask edit. A part that cannot be drawn
//! is a named drop ([`Dropped`]): counted under its cause here and as the
//! stage's `scene_dropped`, and nothing draws in its place.
//!
//! Which call draws a part is the guest's own split (`0x0003fdf0`, the
//! stack argument at `[esp+0x58]` tested at `0x0003ffa0`): argument 0 draws
//! layers 1, 3, 8, 20, 7 and then 2 (`0x00040284`, after `0x00044370` with
//! layer 2 chosen), argument 1 draws layer 16 only (`0x0003ffbf` sets it,
//! `0x00040010` jumps to the draw at `0x00040284`). Layer 16 is
//! [`LATE_LAYER`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use guest_layout::entry::{Cx, EntryError};
use engine::render::light_gather::{first_person_effects, first_person_items};
use scene_extract::layout::skip::{CURRENT_LAYER, CURRENT_LIST};
use frame_scene::{FrameScene, View, ViewKind, ViewSlot};
use timeline::native::{Metric, Stage};

use crate::native_objects::NativeSet;
use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-first-person";


pub use crate::cut::FIRST_PERSON as CUT;

/// The view slot the first person draws in: slot 10, after the world's
/// transparents (slot 9).
pub const SLOT: ViewSlot = ViewSlot::FirstPerson;

/// The one layer the second call draws; the first draws the others
/// (1, 3, 8, 20, 7 and 2).
pub const LATE_LAYER: u8 = 16;

pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// Why a part is not drawn. Each is a named count, never a D3D draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The scene holds no first-person view for the call.
    NoView,
    /// No host is installed to draw.
    NoHost,
    /// The part's rows, instance or range do not read in the scene.
    Unreadable,
    /// The part's model is not resident (it is asked for).
    Unresident,
    /// The model is resident but not this part, or its implementation.
    Unsupported,
    /// The host could not reserve what the draw needs.
    Reservation,
    /// The call's item build refused (a record or shader it does not
    /// read): the call adds no part.
    Items,
    /// The first-person effects (`0x00174220`) stopped at a system they
    /// do not read: the systems after it are not updated this call.
    Effects,
}

impl Dropped {
    pub const ALL: [Dropped; 8] = [
        Dropped::NoView,
        Dropped::NoHost,
        Dropped::Unreadable,
        Dropped::Unresident,
        Dropped::Unsupported,
        Dropped::Reservation,
        Dropped::Items,
        Dropped::Effects,
    ];

    /// The cause's name in `render.scene`.
    pub fn name(self) -> &'static str {
        match self {
            Dropped::NoView => "no_view",
            Dropped::NoHost => "no_host",
            Dropped::Unreadable => "unreadable",
            Dropped::Unresident => "unresident",
            Dropped::Unsupported => "unsupported",
            Dropped::Reservation => "reservation",
            Dropped::Items => "items",
            Dropped::Effects => "effects",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|c| *c == self).unwrap_or(0)
    }
}

/// Why a frame drew no first person at all though the guest posed one
/// (`render.scene`: `first_person_skipped_<cause>`). Each is a whole frame
/// without the arms and weapon, which [`Dropped`] (a part) does not show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skipped {
    /// A pipeline of the view's draws was still compiling. The frame is
    /// held (`crate::frame_wait::hold`), as the objects stage's is, so the
    /// arms are not missing from a presented frame.
    PipelinesWarming,
    /// The view's sections did not read (a gap, logged once).
    Sections,
    /// A model the view draws is not resident yet (asked for).
    Unresident,
    /// The model set is not the current map's, or its loader moved on.
    StaleSet,
}

impl Skipped {
    pub const ALL: [Skipped; 4] = [Skipped::PipelinesWarming, Skipped::Sections, Skipped::Unresident, Skipped::StaleSet];

    pub fn name(self) -> &'static str {
        match self {
            Skipped::PipelinesWarming => "pipelines_warming",
            Skipped::Sections => "sections",
            Skipped::Unresident => "unresident",
            Skipped::StaleSet => "stale_set",
        }
    }
}

/// Counts a frame that drew no first person, by cause. A compiling
/// pipeline also holds the frame.
pub fn skipped(why: Skipped) {
    let at = Skipped::ALL.iter().position(|c| *c == why).unwrap_or(0);
    SKIPS[at].fetch_add(1, Ordering::Relaxed);
    record(|last| last.outcome = why.name().to_owned());
    if why == Skipped::PipelinesWarming {
        crate::frame_wait::hold("first_person");
    }
}

/// The section-remapped transforms the part actually uploads, before
/// display interpolation. Their origins are not bounds of the mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct SeenPalette {
    pub matrices: u32,
    pub first: [frame_scene::Row; 3],
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub axis_lengths: [f32; 2],
}

fn palette(rows: &[frame_scene::Row]) -> Option<SeenPalette> {
    let (matrices, tail) = rows.as_chunks::<3>();
    let first = *matrices.first()?;
    if !tail.is_empty() {
        return None;
    }
    let mut min = first.map(|r| r[3]);
    let mut max = min;
    let mut lengths = [f32::INFINITY, 0.0f32];
    for matrix in matrices {
        for axis in 0..3 {
            let origin = matrix[axis][3];
            let [x, y, z] = matrix.map(|row| row[axis]);
            let length2 = x * x + y * y + z * z;
            if !origin.is_finite() || !length2.is_finite() {
                return None;
            }
            min[axis] = min[axis].min(origin);
            max[axis] = max[axis].max(origin);
            lengths = [lengths[0].min(length2), lengths[1].max(length2)];
        }
    }
    Some(SeenPalette { matrices: matrices.len() as u32, first, min, max, axis_lengths: lengths.map(f32::sqrt) })
}

/// The host's decision for a native family part, independent of any
/// translated part with the same model, section and part number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Pending,
    MissingModel,
    MissingPart,
    Submitted,
}

/// A translated layer-3 part or a native family's part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeenPart {
    pub section: u16,
    pub part: u8,
    pub layer: u8,
    pub shader: u32,
    pub auxiliary_depth: bool,
    pub palette: Option<SeenPalette>,
    pub change_colours: Option<[[f32; 3]; 4]>,
    pub admission: Option<Admission>,
}

/// One instance of the first-person view as the scene held it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeenInstance {
    pub family: &'static str,
    /// The object's datum handle.
    pub object: u32,
    pub definition: u32,
    pub model: u32,
    pub nodes: u32,
    pub parts: Vec<SeenPart>,
}

/// What the newest first-person frame held and did (`render.first_person`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Last {
    pub frame: u64,
    /// `drawn`, a [`Skipped`] name, `no_host`, `no_pose`, `unresident`,
    /// `sections`, `hidden` or `nothing_drawn`.
    pub outcome: String,
    pub detail: Option<String>,
    /// The model an `unresident` view waits on.
    pub missing: Option<u32>,
    pub instances: Vec<SeenInstance>,
    /// Each other layer of the view and its item count.
    pub layers: Vec<(u8, u32)>,
    /// The draws the host kept, as (model, section, part, layer)
    /// ([`note_drawn`]).
    pub drawn: Vec<(u32, u16, u8, u8)>,
    pub submitted: u32,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

fn record(f: impl FnOnce(&mut Last)) {
    if let Some(last) = LAST.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        f(last);
    }
}

fn begin_last(outcome: &str) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Last { frame: timeline::frames(), outcome: outcome.to_owned(), ..Last::default() });
}

/// The newest first-person frame's record; `None` before any ran.
pub fn last() -> Option<Last> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The host kept these draws, as (model, section, part, layer): called by
/// [`Host::draw_frame`] once its pipelines are admitted.
pub fn note_drawn(parts: Vec<(u32, u16, u8, u8)>) {
    record(|last| last.drawn = parts);
}

/// Keep source order, including repeated parts on distinct owners. A
/// skipped view still names the family parts awaiting admission.
pub fn note_family(family: &'static str, parts: &[crate::native_scene_lists::FirstPersonNative], auxiliary: bool) {
    if parts.is_empty() {
        return;
    }
    record(|last| {
        for p in parts {
            if !last.instances.last().is_some_and(|i| {
                (i.family, i.object, i.model) == (family, p.owner, p.model)
            }) {
                last.instances.push(SeenInstance {
                    family, object: p.owner, definition: p.definition, model: p.model, nodes: p.nodes,
                    parts: Vec::new(),
                });
            }
            let instance = last.instances.last_mut().expect("the part's owner");
            instance.parts.push(SeenPart {
                section: p.section, part: p.part, shader: p.shader, layer: 0,
                auxiliary_depth: auxiliary && p.flags.contains(frame_scene::PartFlags::AUX_DEPTH),
                palette: palette(&p.rows),
                change_colours: Some(p.change_colours),
                admission: Some(Admission::Pending),
            });
        }
    });
}

/// One decision per native part in the same order as [`note_family`].
pub fn note_admissions(family: &str, decisions: &[Admission]) {
    record(|last| {
        for (part, decision) in last.instances.iter_mut().filter(|i| i.family == family)
            .flat_map(|i| &mut i.parts).zip(decisions)
        {
            part.admission = Some(*decision);
        }
    });
}

/// The host's loader state for `model`; `None` with no host or no load.
pub fn model_load(model: u32) -> Option<native_render::hand_pose::body::ModelLoad> {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    host.model_load(model)
}

fn seen_instances(scene: &FrameScene, view: &View) -> Vec<SeenInstance> {
    scene
        .instances_of(view)
        .iter()
        .map(|instance| SeenInstance {
            family: "translated",
            object: instance.key.0,
            definition: instance.definition,
            model: instance.model,
            nodes: instance.nodes.len() as u32,
            parts: scene
                .parts_of(instance)
                .iter()
                .map(|p| SeenPart {
                    section: p.key.section, part: p.key.part, layer: p.layer, shader: p.key.shader,
                    auxiliary_depth: view.aux_depth.is_some() && p.flags.contains(frame_scene::PartFlags::AUX_DEPTH),
                    palette: palette(scene.rows_of(p)),
                    change_colours: None,
                    admission: None,
                })
                .collect(),
        })
        .collect()
}

/// Frames skipped, by cause.
pub fn skips()-> Vec<(&'static str, u64)> {
    Skipped::ALL.iter().enumerate().map(|(i, c)| (c.name(), SKIPS[i].load(Ordering::Relaxed))).collect()
}

/// What one call did: parts drawn, and parts dropped by cause.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub drawn: usize,
    pub dropped: Vec<(Dropped, usize)>,
}

impl Outcome {
    pub fn drop(&mut self, why: Dropped, n: usize) {
        if n > 0 {
            self.dropped.push((why, n));
        }
    }

    /// Every part the call dropped.
    pub fn dropped_total(&self) -> usize {
        self.dropped.iter().map(|(_, n)| n).sum()
    }
}

/// What draws the first person: boot's glue over the GPU models.
pub trait Host: Send + Sync {
    fn retire_map(&self) {}

    /// A local camera may retain its player's HUD while hiding the
    /// viewmodel. The pose still identifies the world object to exclude.
    fn hidden_reason(&self, _player: u8) -> Option<&'static str> {
        None
    }

    /// A third-person view still uses the player's HUD. Keep the unit
    /// and its attachments in the world pass instead of posing arms.
    fn show_world_body(&self, _player: u8) -> bool {
        false
    }

    /// The model set drawn natively now; starts the load on a first call.
    fn native(&self, mem: &mut dyn GuestMemory, prepare_draw: bool) -> Option<Arc<NativeSet>>;
    /// The current map's set as it stands, without starting or advancing
    /// a load: what the frame's first-person sections remap through.
    fn resident(&self) -> Option<Arc<NativeSet>>;
    /// Asks for a first-person model that is not resident (cheap to repeat).
    fn want(&self, model: u32);
    /// The loader's state for `model` (`vr.body`); `None` with no load.
    fn model_load(&self, _model: u32) -> Option<native_render::hand_pose::body::ModelLoad> {
        None
    }
    /// Draws `parts` (indices into `scene.parts`, in the view's order) of
    /// `view` in `slot` for call `mode`. Every part it does not draw is
    /// in the outcome's drops; it makes no guest draw.
    fn draw(
        &self,
        mem: &mut dyn GuestMemory,
        scene: &FrameScene,
        view: &View,
        slot: ViewSlot,
        mode: u32,
        parts: &[u32],
    ) -> Outcome;
    /// How many passes first-person model `model` holds of `layer` at
    /// `level` for a part (`section`, `part`, `shader`): one item each in
    /// the view's layer (`native_scene_lists::append_viewmodels`). `None`
    /// when the model is not resident or holds none.
    fn layer_pass_count(&self, _model: u32, _layer: u8, _level: u8, _section: u16, _part: u8, _shader: u32) -> Option<usize> {
        None
    }
    /// Submit the open first-person view to the native graph: the draws
    /// it submitted (layer 3's parts and the other layers' items), which
    /// `first_person_drawn` counts; 0 when the view was skipped.
    fn draw_frame(&self, _mem: &mut dyn GuestMemory, _scene: &FrameScene, _view: &View) -> usize {
        panic!("one_frame: first-person scene host unavailable");
    }

    /// Plans `parts` as [`Host::draw`] would, reserving and drawing
    /// nothing ([`probe`]): `drawn` the parts it would draw.
    fn plan(
        &self,
        _mem: &mut dyn GuestMemory,
        _scene: &FrameScene,
        _view: &View,
        parts: &[u32],
    ) -> Outcome {
        let mut out = Outcome::default();
        out.drop(Dropped::Reservation, parts.len());
        out
    }
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);
static CALLS: AtomicU64 = AtomicU64::new(0);
static DRAWN: AtomicU64 = AtomicU64::new(0);
static DROPS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static SKIPS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Views whose pose gather left the model count 0, by [`gather_gate`].
static GATES: Mutex<std::collections::BTreeMap<String, u64>> = Mutex::new(std::collections::BTreeMap::new());

pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

pub(crate) fn retire_map() {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = host {
        host.retire_map();
    }
}

/// Calls answered, and parts drawn.
pub fn counts() -> (u64, u64) {
    (CALLS.load(Ordering::Relaxed), DRAWN.load(Ordering::Relaxed))
}

/// The stage's counters for `render.scene`: calls answered, parts drawn
/// and parts dropped by cause.
pub fn counters() -> Vec<(String, u64)> {
    let (calls, drawn) = counts();
    let mut out = vec![
        ("first_person_calls".to_owned(), calls),
        ("first_person_drawn".to_owned(), drawn),
    ];
    out.extend(drops().into_iter().map(|(name, n)| (format!("first_person_dropped_{name}"), n)));
    out.extend(skips().into_iter().map(|(name, n)| (format!("first_person_skipped_{name}"), n)));
    out.extend(GATES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(why, &n)| (format!("first_person_gather_{why}"), n)));
    out
}

/// Parts dropped, by cause (`render.scene`: `first_person_dropped_<cause>`).
pub fn drops() -> Vec<(&'static str, u64)> {
    Dropped::ALL
        .iter()
        .map(|c| (c.name(), DROPS[c.index()].load(Ordering::Relaxed)))
        .collect()
}

/// Whether call `mode` draws a part of `layer`.
pub fn draws_layer(mode: u32, layer: u8) -> bool {
    (mode == 1) == (layer == LATE_LAYER)
}

/// One call, from the scene: the readable parts of `view` that `mode`
/// draws are offered to the host in the view's order; every other is
/// dropped under its cause.
pub fn offer(
    host: &dyn Host,
    mem: &mut dyn GuestMemory,
    scene: &FrameScene,
    view: &View,
    mode: u32,
) -> Outcome {
    offer_by(host, mem, scene, view, mode, &mut |host, mem, parts| host.draw(mem, scene, view, SLOT, mode, parts))
}

/// [`offer`] planning only ([`Host::plan`]): what the native path would
/// draw of the call's parts, and what it would drop.
pub fn probe(
    host: &dyn Host,
    mem: &mut dyn GuestMemory,
    scene: &FrameScene,
    view: &View,
    mode: u32,
) -> Outcome {
    offer_by(host, mem, scene, view, mode, &mut |host, mem, parts| host.plan(mem, scene, view, parts))
}

type Draw<'a> = dyn FnMut(&dyn Host, &mut dyn GuestMemory, &[u32]) -> Outcome + 'a;

fn offer_by(
    host: &dyn Host,
    mem: &mut dyn GuestMemory,
    scene: &FrameScene,
    view: &View,
    mode: u32,
    draw: &mut Draw<'_>,
) -> Outcome {
    let mut out = Outcome::default();
    let range = view.order.start as usize..view.order.end as usize;
    let Some(order) = scene.order.get(range) else {
        out.drop(Dropped::Unreadable, view.order.len());
        return out;
    };
    let set = host.native(mem, false);
    let mut offered = Vec::with_capacity(order.len());
    for &index in order {
        let Some(part) = scene.parts.get(index as usize) else {
            out.drop(Dropped::Unreadable, 1);
            continue;
        };
        if !draws_layer(mode, part.layer) {
            continue;
        }
        let rows = part.rows.start as usize..part.rows.end as usize;
        let (Some(instance), Some(_)) = (scene.instances.get(part.instance as usize), scene.rows.get(rows)) else {
            out.drop(Dropped::Unreadable, 1);
            continue;
        };
        let Some(set) = set.as_deref() else {
            out.drop(Dropped::Unresident, 1);
            continue;
        };
        if !set.definitions.contains_key(&(instance.model as u16)) {
            host.want(instance.model);
            out.drop(Dropped::Unresident, 1);
        } else if !set.accepts(instance.model, &part.key) {
            out.drop(Dropped::Unsupported, 1);
        } else {
            offered.push(index);
        }
    }
    if offered.is_empty() {
        return out;
    }
    let drawn = draw(host, mem, &offered);
    out.drawn += drawn.drawn;
    out.dropped.extend(drawn.dropped);
    out
}

/// The prologue of `0x0003fdf0` ([`first_person_items::prologue`]),
/// before the first-person effects: `false` when it does not read.
pub fn begin(mem: &mut dyn GuestMemory) -> bool {
    first_person_items::prologue(&*mem).is_ok_and(|w| w.apply(mem).is_ok())
}

/// The call's items into the scene, as `0x0003fdf0`'s body makes them
/// after its prologue and effects, up to its draws: the record loop's
/// writes ([`first_person_items::records`]), then each layer the call
/// draws, with the current layer and list the guest's layer draw reads,
/// into the first person's view, then the epilogue. `false` when the
/// build refuses or its writes fault: the view holds no part of this
/// call.
pub fn build(mem: &mut dyn GuestMemory, eax: u32, call: u32) -> bool {
    let Ok(items) = first_person_items::records(&*mem, eax) else {
        return false;
    };
    if items.writes.apply(mem).is_err() {
        return false;
    }
    for &(layer, gate) in first_person_items::layers(call) {
        let gated = gate.is_none_or(|at| mem.u8(at).is_ok_and(|g| g != 0));
        if items.layers & (1 << layer) != 0 && gated {
            let _ = mem.set_u32(CURRENT_LAYER, u32::from(layer));
            let _ = mem.set_u32(CURRENT_LAYER + 4, 0);
            let _ = mem.set_u32(CURRENT_LIST, first_person_items::LIST);
            crate::scene_step::first_person_layer(&*mem, layer);
        } else if gate.is_none() || layer != 2 {
            // `0x00044370` writes nothing for a layer it does not draw.
            let _ = mem.set_u32(CURRENT_LAYER, 0);
        }
    }
    first_person_items::restore(&*mem).is_ok_and(|w| w.apply(mem).is_ok())
}

/// Answers one call of `0x0003fdf0` (EAX `eax`, the stack argument
/// `call`) where the first-person effects change nothing: [`begin`],
/// then [`finish`].
pub fn answer(mem: &mut dyn GuestMemory, eax: u32, call: u32) -> Outcome {
    if !begin(mem) {
        let mut out = Outcome::default();
        out.drop(Dropped::Items, 1);
        count(&out);
    }
    finish(mem, eax, call)
}

/// The rest of a call after its prologue and effects: builds its items
/// into the first person's view ([`build`]), offers the view's parts, and
/// counts what was drawn and what was dropped. The view's camera is the
/// render camera the game view drew with: `0x0003fdf0` and its call site
/// set none of their own.
pub fn finish(mem: &mut dyn GuestMemory, eax: u32, call: u32) -> Outcome {
    CALLS.fetch_add(1, Ordering::Relaxed);
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let _ = crate::scene_step::open_kind(&*mem, ViewKind::FirstPerson);
    if !build(mem, eax, call) {
        let mut out = Outcome::default();
        out.drop(Dropped::Items, 1);
        count(&out);
    }
    let mode = call;
    let out = crate::scene_step::with_open(|open| match (host.as_deref(), open) {
        (None, Some((_, view))) => {
            let mut out = Outcome::default();
            out.drop(Dropped::NoHost, view.order.len());
            out
        }
        (Some(host), Some((scene, view))) if view.key.kind == ViewKind::FirstPerson => {
            offer(host, mem, scene, view, mode)
        }
        // No first-person view: the call has nothing to draw, which is
        // not a part dropped, but it is counted.
        _ => {
            let mut out = Outcome::default();
            out.drop(Dropped::NoView, 1);
            out
        }
    });
    count(&out);
    out
}

fn count(out: &Outcome) {
    DRAWN.fetch_add(out.drawn as u64, Ordering::Relaxed);
    for &(why, n) in &out.dropped {
        DROPS[why.index()].fetch_add(n as u64, Ordering::Relaxed);
        Stage::FirstPerson.count(Metric::SceneDropped, n as u64);
    }
}

// Select the camera unit and compose its posed arms and weapon models
// (0x165f16). The function writes model data only.
const POSE_GATHER: u32 = 0x0003_d2c0;

const GATHERED_UNIT: u32 = 0x004c_1bd0;
const GATHERED_COUNT: u32 = GATHERED_UNIT + 4;

fn prepare_world_body(m: &mut dyn GuestMemory, show: impl FnOnce(u8) -> bool)
    -> Result<bool, guest_layout::memory::MemFault>
{
    let user = m.u32(engine::render_loop::occlusion::guest::VIEW_PLAYER)?;
    if user >= 4 || !show(user as u8) {
        return Ok(false);
    }
    // The previous view can still own this table. An owner hides its
    // whole attachment tree even when the later arms pass is skipped.
    m.set_u32(GATHERED_UNIT, u32::MAX)?;
    m.set_u32(GATHERED_COUNT, 0)?;
    Ok(true)
}

pub(crate) async fn frame_prepare(cx: &Cx) -> Result<(), EntryError> {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(host) = &host
        && cx.write(|m| prepare_world_body(m, |user| host.show_world_body(user)))?
    {
        *GATES.lock().unwrap_or_else(|e| e.into_inner()).entry("third_person".into()).or_default() += 1;
        return Ok(());
    }
    cx.call(guest_layout::entry::GuestCall::new(POSE_GATHER)).await?;
    if cx.read(|m| m.u32(0x004c_1bd4))? == 0 {
        let why = cx.read(gather_gate);
        *GATES.lock().unwrap_or_else(|e| e.into_inner()).entry(why).or_default() += 1;
    } else if let Some(host) = host {
        cx.write(|m| prefetch(&*host, m));
    }
    Ok(())
}

/// Queue the entire pose before the world gather competes for the load
/// lane. The late section walk stops at its first missing node map.
fn prefetch(host: &dyn Host, m: &mut dyn GuestMemory) {
    let Some(set) = host.resident().or_else(|| host.native(m, false)) else { return };
    for model in crate::native_scene_lists::missing_viewmodels(m, &set) {
        // Only the demand path retries a lost answer or reports a failure.
        if host.model_load(model).is_some_and(|l| l.asked || l.pending || l.loaded || l.failed.is_some() || !l.worker) {
            continue;
        }
        host.want(model);
    }
}

/// The first person's effects (`0x00174220(1)`), when the pose gather found
/// models, after the view's visibility struct is published
/// (`one_frame::main_vis`): each system's update `0x00174420` reads the
/// cluster bits, the region rows and the windows of that struct, whose block
/// the game's physics heap borrows between frames.
pub(crate) async fn frame_effects(cx: &Cx) -> Result<(), EntryError> {
    if cx.read(|m| m.u32(0x004c_1bd4))? != 0 {
        match first_person_effects::run(cx, cx.entry().esp).await {
            Ok(_) => {}
            Err(first_person_effects::Stop::Entry(e)) => return Err(e),
            // A gap: the first-person effects draw as nothing.
            Err(first_person_effects::Stop::Refused(why)) => {
                crate::gap::once(format_args!("one_frame: first-person effects: {why:?}"));
            }
        }
    }
    Ok(())
}

/// Why the pose gather `0x0003d2c0` left the model count `0x004c1bd4` 0,
/// read from the gates it tests in order (`render.scene`:
/// `first_person_gather_<why>`):
///
/// | Gate | Guest | Name |
/// |---|---|---|
/// | the active mode-4 scripted camera selects a valid unit | `0x0003d2d9`..`0x0003d306` | `observer_unit` |
/// | the view word `[0x004b72c0]` is not -1 | `0x0003d308`..`0x0003d314` | `view_unit_word` |
/// | the view's user `[0x004b9ed8]` is -1 | `0x0003d316`..`0x0003d31f` | `no_user` |
/// | the user's camera is not the first person's with no blend (`0x00155760` not 0) | `0x0003d328`..`0x0003d32a` | `camera_blend`, `camera_kind_<kind>` |
/// | the user has no player (`[[0x004e8c20] + 0xc + 4 * user]` is -1) | `0x0003d32c`..`0x0003d338` | `no_player` |
/// | `0x00165f16` returns 0 | `0x0003d36a` | `pose_zero_<gate>`, see [`pose_gate`] |
fn gather_gate(m: &dyn GuestMemory) -> String {
    gate(m).unwrap_or_else(|_| "unreadable".to_owned())
}

fn gate(m: &dyn GuestMemory) -> Result<String, guest_layout::memory::MemFault> {
    const OBSERVER: u32 = 0x0051_0c6c;
    const VIEW_WORD: u32 = 0x004b_72c0;
    const USER: u32 = 0x004b_9ed8;
    const CAMERAS: u32 = 0x004e_8c44;
    const CAMERA_LEN: u32 = 0x140;
    const FIRST_PERSON_CAMERA: u32 = 0x0023_c110;
    const NO_BLEND: u32 = 0x0045_dbd8;
    const GLOBALS: u32 = 0x004e_8c20;
    const PLAYERS: u32 = 0x004e_8c24;
    let observer = m.u32(OBSERVER)?;
    // The gather copies the scripted camera's target only after 0xbadc0
    // validates it as a live unit. A stopped camera can retain its mode.
    if observer != 0 && m.u8(observer)? != 0 && m.u16(observer.wrapping_add(2))? == 4 {
        let target = m.u32(observer.wrapping_add(0x3c))?;
        if target != u32::MAX && m.u32(GATHERED_UNIT)? == target {
            return Ok("observer_unit".to_owned());
        }
    }
    if m.u32(VIEW_WORD)? != u32::MAX {
        return Ok("view_unit_word".to_owned());
    }
    let user = m.u32(USER)?;
    if user == u32::MAX {
        return Ok("no_user".to_owned());
    }
    let camera = CAMERAS.wrapping_add(user.wrapping_mul(CAMERA_LEN));
    let kind = m.u32(camera.wrapping_add(0xc))?;
    if kind != FIRST_PERSON_CAMERA {
        return Ok(format!("camera_kind_{kind:x}"));
    }
    if f32::from_bits(m.u32(camera.wrapping_add(4))?) != f32::from_bits(m.u32(NO_BLEND)?) {
        return Ok("camera_blend".to_owned());
    }
    let handle = m.u32(m.u32(GLOBALS)?.wrapping_add(0xc + 4 * user))?;
    if handle == u32::MAX {
        return Ok("no_player".to_owned());
    }
    let record = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?.wrapping_add((handle & 0xffff).wrapping_mul(0x21c));
    let unit = m.u32(record.wrapping_add(0x2c))?;
    pose_gate(m, user, unit).map(str::to_owned)
}

/// Which of `0x00165f16`'s gates returned 0 for `user` and `unit`, in its
/// order (`h2 disasm 0x00165f16`):
///
/// | Gate | Guest | Name |
/// |---|---|---|
/// | campaign (`[[0x004e6948] + 8]` 1) with the Blind skull's byte `[0x004f55e2]` | `0x00165f1f`..`0x00165f39` | `pose_zero_blind` |
/// | neither slot of the block (`+0xc`, `0x1010` each) has flag bit 0 | `0x00165f68`..`0x00165f84` | `pose_zero_no_slot_on` |
/// | neither slot holds a weapon (`+4` -1) | `0x00165f8a` | `pose_zero_no_slot_weapon` |
/// | the block's unit (`+4`) is not the player's, or is -1 | `0x00165f92`..`0x00165fa2` | `pose_zero_block_unit_differs`, `pose_zero_block_empty` |
/// | the block's selection (`+8`) is outside the globals' player representations (`[[0x004e034c] + 0x138]`) | `0x00165fa8`..`0x00165fbf` | `pose_zero_selection` |
///
/// Past them the function returns at least 1; `pose_zero_past_gates` says
/// the memory read here is not what the call saw.
fn pose_gate(m: &dyn GuestMemory, user: u32, unit: u32) -> Result<&'static str, guest_layout::memory::MemFault> {
    const ENGINE: u32 = 0x004e_6948;
    const BLIND: u32 = 0x004f_55e2;
    const BLOCKS: u32 = 0x004e_9bc8;
    const BLOCK_LEN: u32 = 0x20cc;
    const SLOTS: u32 = 0xc;
    const SLOT_LEN: u32 = 0x1010;
    const SESSION: u32 = 0x004e_034c;
    if m.u32(m.u32(ENGINE)?.wrapping_add(8))? == 1 && m.u8(BLIND)? != 0 {
        return Ok("pose_zero_blind");
    }
    let block = m.u32(BLOCKS)?.wrapping_add(user.wrapping_mul(BLOCK_LEN));
    let (mut on, mut weapon) = (false, false);
    for slot in 0..2 {
        let s = block.wrapping_add(SLOTS).wrapping_add(slot * SLOT_LEN);
        on |= m.u8(s)? & 1 != 0;
        weapon |= m.u32(s.wrapping_add(4))? != u32::MAX;
    }
    if !on {
        return Ok("pose_zero_no_slot_on");
    }
    if !weapon {
        return Ok("pose_zero_no_slot_weapon");
    }
    let held = m.u32(block.wrapping_add(4))?;
    if held == u32::MAX {
        return Ok("pose_zero_block_empty");
    }
    if held != unit {
        return Ok("pose_zero_block_unit_differs");
    }
    let selection = m.u32(block.wrapping_add(8))? as i32;
    if selection < 0 || selection >= m.u32(m.u32(SESSION)?.wrapping_add(0x138))? as i32 {
        return Ok("pose_zero_selection");
    }
    Ok("pose_zero_past_gates")
}

pub(crate) fn frame_draw(mem: &mut dyn GuestMemory, key: frame_scene::ViewKey, camera: frame_scene::Camera) {
    if mem.u32(0x004c_1bd4).expect("one_frame: unreadable first-person model count") == 0 {
        begin_last("no_pose");
        let why = gather_gate(&*mem);
        record(|last| last.detail = Some(why));
        return;
    }
    // No host when native rendering is off (headless): nothing draws.
    let Some(host) = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        begin_last("no_host");
        return;
    };
    if let Some(reason) = host.hidden_reason(key.player) {
        begin_last("hidden");
        record(|last| last.detail = Some(reason.to_owned()));
        return;
    }
    begin_last("posed");
    crate::scene_step::with_builder(|builder| {
        builder.open_view(frame_scene::ViewKey { kind: ViewKind::FirstPerson, ..key }, camera)
            .expect("one_frame: first-person view outside frame");
        // What the auxiliary state toggle `0x00012d50` sets: retail's first
        // person draws its records with bit 11 under it, which pulls the
        // arms' and weapon's depth in front of the world's
        // (`scene_extract::layout::aux_depth`).
        if let Some(aux) = scene_extract::layout::aux_depth::read(&crate::native_world::Mem(&mut *mem)) {
            builder.set_aux_depth(aux).expect("one_frame: first-person view outside frame");
        }
        // Advance the load started at pose gather. Demand a still-missing
        // model below so the host can retry a lost answer or report failure.
        let set = host.native(mem, false);
        let empty = Default::default();
        let parts = set.as_deref().map_or(&empty, |s| &s.section_parts);
        let missing = std::cell::Cell::new(None);
        let maps = |model: u32| {
            let found = set.as_deref().and_then(|s| s.node_maps.get(&model)).map(Vec::as_slice);
            if found.is_none() {
                missing.set(Some(model));
            }
            found
        };
        let mounted = crate::native_scene_lists::DisplayGeometry::Mounted(&maps);
        let passes = |model, layer, level, section, part, shader| host.layer_pass_count(model, layer, level, section, part, shader);
        // The owner and its weapon are the sim's objects (`crate::sim_view`).
        let appended = crate::sim_view::with_sim_owned(&*mem, |m| {
            crate::native_scene_lists::append_viewmodels(m, camera, mounted, parts, set.as_deref(), &passes, builder)
        });
        // The VR own body's model, asked for before its row is written
        // (`own_body::prepare`), so the view never waits on it.
        // A body model that failed to load is not asked again (`want`
        // panics on one): it is refused for the load, with the reason in
        // `vr.body`. Each frame's report carries the loader's state.
        if let Some(model) = crate::native_scene_lists::own_body_wanted() {
            match (host.model_load(model).and_then(|l| l.failed), set.as_deref()) {
                (Some(why), Some(set)) => crate::native_scene_lists::refuse_own_body_model(set.generation, model, &why),
                _ => host.want(model),
            }
        }
        if let Some(model) = native_render::hand_pose::body::report_model() {
            native_render::hand_pose::body::publish_load(host.model_load(model));
        }
        if let Some((scene, view)) = builder.open() {
            let (instances, layers) = (
                seen_instances(scene, view),
                scene.layers_of(view).iter().map(|p| (p.layer, scene.items_of(p).len() as u32)).collect(),
            );
            record(|last| {
                last.instances = instances;
                last.layers = layers;
            });
        }
        if let Err(why) = appended {
            record(|last| {
                last.missing = missing.get();
                last.detail = Some(why.clone());
            });
            let Some(model) = missing.get() else {
                // A gap: the arms and weapon draw as nothing. A VR own
                // body drawn in it is not drawn again this load.
                if let Some(set) = set.as_deref() {
                    crate::native_scene_lists::refuse_own_body(set.generation, &why);
                }
                crate::gap::once(format_args!("one_frame: first-person sections: {why}"));
                skipped(Skipped::Sections);
                return;
            };
            host.want(model);
            skipped(Skipped::Unresident);
            return;
        }
        let (scene, view) = builder.open().expect("one_frame: first-person view closed");
        // The frame path's draws count in `first_person_drawn` as the
        // guest-call path's parts do ([`count`]).
        let drawn = host.draw_frame(mem, scene, view);
        DRAWN.fetch_add(drawn as u64, Ordering::Relaxed);
        record(|last| {
            last.submitted = drawn as u32;
            if drawn > 0 {
                last.outcome = "drawn".to_owned();
            } else if last.outcome == "posed" {
                last.outcome = "nothing_drawn".to_owned();
            }
        });
    });
}

pub struct NativeFirstPerson;

impl Feature for NativeFirstPerson {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "First-person arms and weapon drawn from the scene by the native GPU renderer").always_on()
            .doc("docs/engine/native-render/objects/native-objects.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        if !on(b.switches()) {
            return Ok(());
        }
        b.calls_guest_slice(&[POSE_GATHER]);
        b.calls_guest_slice(first_person_effects::GUEST_CALLS);
        Ok(())
    }
}

#[cfg(test)]
mod prefetch_tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use native_render::hand_pose::body::ModelLoad;

    #[derive(Default)]
    struct Loader {
        set: NativeSet,
        asked: Mutex<Vec<u32>>,
    }

    impl Host for Loader {
        fn resident(&self) -> Option<Arc<NativeSet>> {
            None
        }
        fn native(&self, _: &mut dyn GuestMemory, prepare_draw: bool) -> Option<Arc<NativeSet>> {
            assert!(!prepare_draw);
            Some(Arc::new(self.set.clone()))
        }
        fn want(&self, model: u32) {
            self.asked.lock().unwrap().push(model);
        }
        fn model_load(&self, model: u32) -> Option<ModelLoad> {
            Some(ModelLoad {
                worker: true,
                asked: self.asked.lock().unwrap().contains(&model),
                pending: model == PENDING,
                ..Default::default()
            })
        }
        fn draw(&self, _: &mut dyn GuestMemory, _: &FrameScene, _: &View, _: ViewSlot, _: u32, _: &[u32]) -> Outcome {
            panic!("prefetch must not draw")
        }
    }

    const PENDING: u32 = 0x4141_0004;

    #[test]
    fn the_pose_queues_all_missing_models_once_before_sections_can_stop_at_the_first() {
        let mut host = Loader::default();
        let (arms, weapon, body) = (0x4141_0001, 0x4141_0002, 0x4141_0003);
        host.set.node_maps.insert(body, vec![]);
        let mut m = FakeGuest::new();
        let table = 0x60000;
        let rows = 0x004c_1bd8;
        m.map(guest_layout::tags::TAG_ENTRIES_GLOBAL, 4).map(table, 0x100).map(rows - 4, 0x4000)
            .put_u32(guest_layout::tags::TAG_ENTRIES_GLOBAL, table).put_u32(rows - 4, 5);
        for (i, model) in [arms, weapon, weapon, body, PENDING].into_iter().enumerate() {
            let entry = table + (model & 0xffff) * 16;
            m.put_u32(rows + i as u32 * 0xd0c, model)
                .put_u32(entry, u32::from_be_bytes(*b"mode")).put_u32(entry + 4, model).put_u32(entry + 8, 0x61000);
        }
        prefetch(&host, &mut m);
        assert_eq!(*host.asked.lock().unwrap(), [arms, weapon]);
        prefetch(&host, &mut m);
        assert_eq!(*host.asked.lock().unwrap(), [arms, weapon]);

        host.asked.lock().unwrap().clear();
        m.put_u32(rows - 4, 6);
        prefetch(&host, &mut m);
        assert!(host.asked.lock().unwrap().is_empty());
        m.put_u32(rows - 4, 3).put_u32(rows, arms ^ (1 << 16)).put_u32(rows + 0xd0c, u32::MAX);
        prefetch(&host, &mut m);
        assert_eq!(*host.asked.lock().unwrap(), [weapon], "a stale or absent row cannot hide a valid later one");
    }
}

#[cfg(test)]
mod gate_tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const USER: u32 = 0x004b_9ed8;
    const CAMERA: u32 = 0x004e_8c44;
    const SLOT: u32 = 0x0062_1000 + 0xc;

    /// A game with local user 0 on player 0, whose unit is `unit`, in the
    /// first-person camera, and a first-person block holding `held`.
    fn guest(held: u32, unit: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0x0051_0000, 0x1000).map(0x004b_7000, 0x3000).map(0x004e_8000, 0x2000).map(0x0045_d000, 0x1000);
        g.map(0x0060_0000, 0x1000).map(0x0061_0000, 0x1000).map(0x0062_0000, 0x3000);
        g.put_u32(0x004b_72c0, u32::MAX).put_u32(USER, 0);
        g.put_u32(CAMERA + 0xc, 0x0023_c110).put_u32(CAMERA + 4, 0).put_u32(0x0045_dbd8, 0);
        g.put_u32(0x004e_8c20, 0x0060_0000).put_u32(0x0060_0000 + 0xc, 0);
        g.put_u32(0x004e_8c24, 0x0061_0000).put_u32(0x0061_0000 + 0x44, 0x0062_0000);
        g.put_u32(0x0062_0000 + 0x2c, unit);
        g.put_u32(0x004e_9bc8, 0x0062_1000).put_u32(0x0062_1000 + 4, held);
        // Slot 0 on and holding weapon 3; slot 1 off and empty; selection 0
        // of 4 representations; multiplayer engine with the Blind byte clear.
        g.put_u8(SLOT, 1).put_u32(SLOT + 4, 3).put_u32(SLOT + 0x1010 + 4, u32::MAX).put_u32(0x0062_1000 + 8, 0);
        g.map(0x004e_0000, 0x1000).map(0x004e_6000, 0x1000).map(0x004f_5000, 0x1000).map(0x0063_0000, 0x1000);
        g.put_u32(0x004e_034c, 0x0063_0000).put_u32(0x0063_0000 + 0x138, 4);
        g.put_u32(0x004e_6948, 0x0063_0800).put_u32(0x0063_0800 + 8, 2);
        g
    }

    #[test]
    fn chase_releases_the_body_and_attachments_but_preserves_the_hud_user() {
        let mut g = guest(7, 7);
        g.map(GATHERED_UNIT, 8).put_u32(GATHERED_UNIT, 7).put_u32(GATHERED_COUNT, 2);
        assert!(!prepare_world_body(&mut g, |_| false).unwrap());
        assert_eq!(g.u32(GATHERED_UNIT).unwrap(), 7);
        assert_eq!(g.u32(GATHERED_COUNT).unwrap(), 2);
        assert!(prepare_world_body(&mut g, |user| user == 0).unwrap());
        assert_eq!(g.u32(USER).unwrap(), 0);
        assert_eq!(g.u32(GATHERED_UNIT).unwrap(), u32::MAX);
        assert_eq!(g.u32(GATHERED_COUNT).unwrap(), 0);
        g.put_u32(USER, u32::MAX);
        assert!(!prepare_world_body(&mut g, |_| panic!("playerless view")).unwrap());
    }

    #[test]
    fn only_the_active_scripted_unit_camera_preempts_the_pose() {
        let mut g = guest(7, 7);
        let observer = 0x0063_0400;
        g.put_u32(0x0051_0c6c, observer).put_u16(observer + 2, 1);
        g.put_u8(SLOT, 0);
        assert_eq!(gate(&g).unwrap(), "pose_zero_no_slot_on");
        g.map(0x004c_1000, 0x1000).put_u32(0x004c_1bd0, u32::MAX);
        g.put_u8(observer, 1).put_u16(observer + 2, 4).put_u32(observer + 0x3c, 7);
        assert_eq!(gate(&g).unwrap(), "pose_zero_no_slot_on");
        g.put_u32(0x004c_1bd0, 7);
        assert_eq!(gate(&g).unwrap(), "observer_unit");
        g.put_u8(observer, 0);
        assert_eq!(gate(&g).unwrap(), "pose_zero_no_slot_on");
    }

    #[test]
    fn a_zero_count_names_the_gate_that_closed() {
        assert_eq!(gate(&guest(7, 7)).unwrap(), "pose_zero_past_gates");
        assert_eq!(gate(&guest(u32::MAX, 7)).unwrap(), "pose_zero_block_empty");
        assert_eq!(gate(&guest(6, 7)).unwrap(), "pose_zero_block_unit_differs");
        // A weapon whose animation never bound leaves the slot's on bit clear.
        let mut g = guest(7, 7);
        g.put_u8(SLOT, 0);
        assert_eq!(gate(&g).unwrap(), "pose_zero_no_slot_on");
        let mut g = guest(7, 7);
        g.put_u32(SLOT + 4, u32::MAX);
        assert_eq!(gate(&g).unwrap(), "pose_zero_no_slot_weapon");
        let mut g = guest(7, 7);
        g.put_u32(0x0062_1000 + 8, 4);
        assert_eq!(gate(&g).unwrap(), "pose_zero_selection");
        let mut g = guest(7, 7);
        g.put_u32(0x0063_0800 + 8, 1).put_u8(0x004f_55e2, 1);
        assert_eq!(gate(&g).unwrap(), "pose_zero_blind");
        let mut g = guest(7, 7);
        g.put_u32(0x004b_72c0, 2);
        assert_eq!(gate(&g).unwrap(), "view_unit_word");
        let mut g = guest(7, 7);
        g.put_u32(USER, u32::MAX);
        assert_eq!(gate(&g).unwrap(), "no_user");
        let mut g = guest(7, 7);
        g.put_u32(CAMERA + 0xc, 0x0023_cbb0);
        assert_eq!(gate(&g).unwrap(), "camera_kind_23cbb0");
        let mut g = guest(7, 7);
        g.put_u32(CAMERA + 4, 1.0f32.to_bits());
        assert_eq!(gate(&g).unwrap(), "camera_blend");
        let mut g = guest(7, 7);
        g.put_u32(0x0060_0000 + 0xc, u32::MAX);
        assert_eq!(gate(&g).unwrap(), "no_player");
        assert_eq!(gather_gate(&FakeGuest::new()), "unreadable");
    }
}

#[cfg(test)]
mod skip_tests {
    use super::*;

    fn count(name: &str) -> u64 {
        skips().into_iter().find(|(n, _)| *n == name).map(|(_, n)| n).unwrap()
    }

    #[test]
    fn a_skipped_frame_is_counted_by_cause_and_warming_holds_the_frame() {
        let (a, b) = (count("sections"), count("pipelines_warming"));
        skipped(Skipped::Sections);
        assert_eq!((count("sections"), count("pipelines_warming")), (a + 1, b));
        skipped(Skipped::PipelinesWarming);
        assert_eq!(count("pipelines_warming"), b + 1);
        assert!(crate::frame_wait::held().is_some(), "a warming pipeline holds the frame");
        assert!(counters().iter().any(|(n, _)| n == "first_person_skipped_stale_set"));
    }

    #[test]
    fn palette_reports_origins_and_scale_across_all_matrix_columns() {
        let mut rows = [
            [1.0, 0.0, 0.0, 4.0], [0.0, 1.0, 0.0, 5.0], [0.0, 0.0, 1.0, 6.0],
            [0.0, -2.0, 0.0, -1.0], [0.5, 0.0, 0.0, 8.0], [0.0, 0.0, 1.0, 3.0],
        ];
        let p = palette(&rows).unwrap();
        assert_eq!(p.matrices, 2);
        assert_eq!(p.first, [rows[0], rows[1], rows[2]]);
        assert_eq!(p.min, [-1.0, 5.0, 3.0]);
        assert_eq!(p.max, [4.0, 8.0, 6.0]);
        assert_eq!(p.axis_lengths, [0.5, 2.0]);
        assert!(palette(&[]).is_none());
        assert!(palette(&rows[..5]).is_none());
        rows[5][1] = f32::NAN;
        assert!(palette(&rows).is_none());
    }

    #[test]
    fn the_newest_frames_record_names_its_outcome_and_the_parts_the_host_kept() {
        begin_last("posed");
        record(|l| l.instances = vec![SeenInstance { object: 7, model: 9, ..SeenInstance::default() }]);
        skipped(Skipped::StaleSet);
        note_drawn(vec![(9, 1, 0, 3)]);
        let last = last().expect("a frame began");
        assert_eq!(last.outcome, "stale_set");
        assert_eq!(last.instances[0].object, 7);
        assert_eq!(last.drawn, vec![(9, 1, 0, 3)]);
        begin_last("no_pose");
        assert!(self::last().unwrap().instances.is_empty(), "a new frame starts a new record");
    }
}
