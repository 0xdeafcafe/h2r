//! The native renderer's refresh queue for live edits
//! (docs/apps/studio/realtime-edits.md, "The native refresh").
//!
//! The hot-edit glue pushes one [`Edit`] per owner a batch changed, after
//! the batch applies: a raw owner's ([`Edit::Section`], [`Edit::Model`],
//! [`Edit::Image`]) and, from the tag-write notice, each tag whose
//! metadata changed ([`Edit::Tag`]; a shader's, template's, pass's or
//! vertex shader's is queued as [`Edit::Shader`], a render model's as
//! [`Edit::Model`]). Each native glue that
//! holds a copy of tag data (the world, the objects, first person, the
//! lights and the decorators) drains its own share ([`Consumer`]) at a
//! frame boundary,
//! once their map's copy is resident, and rebuild what the edit touched
//! from the map file as the raw overlay serves it. Plain integers keep
//! this crate free of the agent's types.
//!
//! An edit belongs to the map load it was pushed in: a new load
//! (`native_map_work::generation`) drops what is still queued, since the
//! new load reads the overlaid file whole.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

/// [`Edit::Section`]'s `kind`: a cluster, by index in `sbsp+0x9c`.
pub const KIND_CLUSTER: u8 = 0;
/// [`Edit::Section`]'s `kind`: an instanced-geometry definition, by index
/// in the BSP's definitions; every placement of it is refreshed.
pub const KIND_INSTANCE_DEF: u8 = 1;
/// [`Edit::Section`]'s `kind`: a `mode` section, with `bsp` the render
/// model's tag datum. Queued as [`Edit::Model`] of that tag, since the
/// native objects replace a model whole.
pub const KIND_MODE: u8 = 2;

/// One owner whose bytes a live edit changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edit {
    /// A render section of structure BSP `bsp` (its tag datum): `kind` one
    /// of [`KIND_CLUSTER`], [`KIND_INSTANCE_DEF`], [`KIND_MODE`]; `grown`
    /// when its vertex or index counts changed, which reloads the world.
    Section { bsp: u32, kind: u8, index: u32, grown: bool },
    /// A render model (`mode`), by tag datum.
    Model { tag: u32 },
    /// Image `image` of bitmap tag `bitmap`, same size and format.
    Image { bitmap: u32, image: u32 },
    /// Tag `tag`'s metadata, of group `group` (big-endian four-character
    /// code, `u32::from_be_bytes(*b"shad")`), written by a field edit or
    /// its revert. The lifted code and the D3D path read the field where
    /// it lies; this tells the native copies.
    Tag { group: u32, tag: u32 },
    /// A shader (`shad`), template (`stem`), pass (`spas`) or vertex
    /// shader (`vrtx`) tag, by datum: the native programs compiled from
    /// it are refreshed ([`SHADER_GROUPS`]).
    Shader { tag: u32 },
}

/// `mode`: a render model's [`Edit::Tag`] is queued as [`Edit::Model`], so
/// every copy of the model (objects, first person, light models,
/// decorators) loads that model again from the overlaid metadata.
pub const MODE: u32 = u32::from_be_bytes(*b"mode");
/// `sbsp`: a structure BSP's field write. The world's copy of the loaded
/// BSP rebuilds from the overlaid metadata unless the same drain carries
/// a section of it, whose in-place refresh recomputes what the write
/// changed (the section's bounds).
pub const SBSP: u32 = u32::from_be_bytes(*b"sbsp");
/// `ltmp`: the loaded BSP's lightmap tag; its field write rebuilds the
/// world's copy as [`SBSP`]'s does.
pub const LTMP: u32 = u32::from_be_bytes(*b"ltmp");

/// The groups whose [`Edit::Tag`] is queued as [`Edit::Shader`].
pub const SHADER_GROUPS: [u32; 4] = [
    u32::from_be_bytes(*b"shad"),
    u32::from_be_bytes(*b"stem"),
    u32::from_be_bytes(*b"spas"),
    u32::from_be_bytes(*b"vrtx"),
];

impl Edit {
    /// The edit as it is queued: a `mode` section is its model.
    fn normalized(self) -> Self {
        match self {
            Edit::Section { bsp, kind: KIND_MODE, .. } => Edit::Model { tag: bsp },
            Edit::Tag { group, tag } if SHADER_GROUPS.contains(&group) => Edit::Shader { tag },
            Edit::Tag { group: MODE, tag } => Edit::Model { tag },
            other => other,
        }
    }

    /// Who rebuilds from it. An image reaches every glue that holds a
    /// texture made from one (the world's glue covers the lightmap pages
    /// and the fog, water and layer stage images); a model reaches the
    /// objects, first person, the light models and the decorators; a
    /// section that is not a model's reaches the world and the decorators.
    /// A tag notice reaches the world and objects; a shader notice also
    /// reaches first person.
    pub fn consumers(self) -> &'static [Consumer] {
        match self.normalized() {
            Edit::Section { .. } => &[Consumer::World, Consumer::Decorators],
            Edit::Model { .. } => &[Consumer::Objects, Consumer::FirstPerson, Consumer::Lights, Consumer::Decorators],
            Edit::Image { .. } => &[
                Consumer::World,
                Consumer::Objects,
                Consumer::FirstPerson,
                Consumer::Lights,
                Consumer::Decorators,
            ],
            Edit::Tag { .. } => &[Consumer::World, Consumer::Objects],
            Edit::Shader { .. } => &[Consumer::World, Consumer::Objects, Consumer::FirstPerson],
        }
    }

    /// Two edits of the same owner merge; a grown section stays grown.
    fn same_owner(self, other: Self) -> bool {
        match (self, other) {
            (
                Edit::Section { bsp, kind, index, .. },
                Edit::Section { bsp: b, kind: k, index: i, .. },
            ) => (bsp, kind, index) == (b, k, i),
            (a, b) => a == b,
        }
    }
}

/// A drainer of the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consumer {
    /// `native_world_glue`: sections, and the world's material textures
    /// with the lightmap pages and the fog, water and layer stage images.
    World = 0,
    /// `native_objects_glue`: models and the objects' material textures.
    Objects = 1,
    /// `native_first_person_glue`: the first-person models and their
    /// textures.
    FirstPerson = 2,
    /// `native_lights_glue`: the light models, the light passes' stage
    /// textures and the gels.
    Lights = 3,
    /// `native_decorators_glue`: the decorator materials' geometry and
    /// stage textures.
    Decorators = 4,
}

/// How many [`Consumer`]s there are.
const CONSUMERS: usize = 5;

#[derive(Default)]
struct Queue {
    generation: u64,
    edits: [Vec<Edit>; CONSUMERS],
}

impl Queue {
    const fn new() -> Self {
        Self { generation: 0, edits: [const { Vec::new() }; CONSUMERS] }
    }

    fn renew(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.edits.iter_mut().for_each(Vec::clear);
        }
    }

    fn push(&mut self, generation: u64, edit: Edit) {
        self.renew(generation);
        let edit = edit.normalized();
        for &consumer in edit.consumers() {
            let list = &mut self.edits[consumer as usize];
            match list.iter_mut().find(|e| e.same_owner(edit)) {
                Some(Edit::Section { grown, .. }) => {
                    if let Edit::Section { grown: g, .. } = edit {
                        *grown |= g;
                    }
                }
                Some(_) => {}
                None => list.push(edit),
            }
        }
    }

    fn drain(&mut self, generation: u64, consumer: Consumer) -> Vec<Edit> {
        self.renew(generation);
        std::mem::take(&mut self.edits[consumer as usize])
    }

    fn mask(&self) -> u8 {
        self.edits.iter().enumerate().fold(0, |m, (n, l)| if l.is_empty() { m } else { m | 1 << n })
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
/// Bit `consumer` while its list is not empty: the per-frame check reads
/// only this.
static PENDING: AtomicU8 = AtomicU8::new(0);
/// The live writes to guest tag memory: one a [`push`].
static TAG_WRITES: AtomicU64 = AtomicU64::new(0);

/// Counts the live writes to guest tag memory: one for each edit [`push`]
/// queues, which the hot-edit glue calls once the bytes are written (a tag
/// whose `edit.set`, `edit.batch` or `edit.revert` changed its metadata, a
/// raw owner's write). With the map and BSP generations
/// (`native_map_work::generation`, `bsp_generation`) it keys host copies
/// of tag bytes that follow no edit of their own: the object setup's kept
/// tag reads (docs/engine/native-render/objects/native-objects.md, "Kept
/// tag reads").
pub fn tag_writes() -> u64 {
    TAG_WRITES.load(Ordering::Acquire)
}

/// The active map generation shared by queued edits and agent tag readers.
#[cfg(feature = "native-render")]
pub fn generation() -> u64 {
    crate::native_map_work::generation()
}

/// Without native map activation, edits and tag readers share epoch zero.
#[cfg(not(feature = "native-render"))]
pub fn generation() -> u64 {
    0
}

/// Queues `edit` for its consumers. Called by the hot-edit glue after a
/// batch applies, on the game thread. Each call moves [`tag_writes`].
pub fn push(edit: Edit) {
    TAG_WRITES.fetch_add(1, Ordering::AcqRel);
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    q.push(generation(), edit);
    PENDING.store(q.mask(), Ordering::Release);
}

/// Whether `consumer` has edits queued (a load of one atomic).
#[inline]
pub fn pending(consumer: Consumer) -> bool {
    PENDING.load(Ordering::Acquire) & 1 << consumer as u8 != 0
}

/// Takes `consumer`'s queued edits of the current map load, each owner
/// once, in the order first pushed.
pub fn drain(consumer: Consumer) -> Vec<Edit> {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let edits = q.drain(generation(), consumer);
    PENDING.store(q.mask(), Ordering::Release);
    edits
}

/// How a native copy took a live edit (docs/apps/studio/realtime-edits.md,
/// "Applied paths"), cheapest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Applied {
    /// Rewritten where it lies: uniform constants, texture pixels, a
    /// section's buffers. Nothing is built again.
    InPlace,
    /// Built again beside the old copy and put in its place: a material's
    /// program, a model.
    Refresh,
    /// The world loaded again, as a swap (`native_map_work::reload_bsp_swap`).
    Reload,
    /// Left out: the overlaid file does not hold it ([`unbacked`]).
    Skipped,
}

impl Applied {
    pub const ALL: [Self; 4] = [Self::InPlace, Self::Refresh, Self::Reload, Self::Skipped];

    /// The name `edit.paths` counts it under.
    pub fn id(self) -> &'static str {
        match self {
            Self::InPlace => "in_place",
            Self::Refresh => "refresh",
            Self::Reload => "reload",
            Self::Skipped => "skipped",
        }
    }
}

static APPLIED: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// `consumer` took `count` live edits of `what` by `path`: counted for
/// `edit.paths` ([`applied_counts`]) and logged at debug.
pub fn applied(consumer: &str, what: &str, path: Applied, count: usize) {
    if count == 0 {
        return;
    }
    APPLIED[path as usize].fetch_add(count as u64, Ordering::Relaxed);
    logging::debug!(target: "live_edits", "{consumer}: {count} {what}: {}", path.id());
}

/// Live edits taken since the process started, by [`Applied`] path.
pub fn applied_counts() -> [(Applied, u64); 4] {
    Applied::ALL.map(|p| (p, APPLIED[p as usize].load(Ordering::Relaxed)))
}

/// Why the map load's edits are not in the metadata overlay, keyed by the
/// load ([`generation`]): a map the hot-edit glue finds no file for (a
/// converted Halo 1 level). Its native copies read the file's bytes, so a
/// refresh or a reload from the file would not show the edit
/// ([`unbacked`]).
static UNBACKED: Mutex<Option<(u64, String)>> = Mutex::new(None);

/// The hot-edit glue could not put an edit of this map load in the
/// metadata overlay, for `why`.
pub fn set_unbacked(why: &str) {
    *UNBACKED.lock().unwrap_or_else(|e| e.into_inner()) = Some((generation(), why.to_owned()));
}

/// Why this map load's edits are not in the overlaid file, if they are
/// not ([`set_unbacked`]): a native copy refreshed or reloaded from the
/// file would show none of them.
pub fn unbacked() -> Option<String> {
    let now = generation();
    UNBACKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|(at, _)| *at == now)
        .map(|(_, why)| why.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applied_edits_are_counted_by_path_and_none_is_no_count() {
        let count = |p: Applied| applied_counts().into_iter().find(|(q, _)| *q == p).unwrap().1;
        let before = Applied::ALL.map(count);
        applied("world", "material(s)", Applied::InPlace, 2);
        applied("world", "program(s)", Applied::Refresh, 1);
        applied("world", "reload", Applied::Reload, 0);
        let after = Applied::ALL.map(count);
        // Other tests may count too: at least these.
        assert!(after[0] >= before[0] + 2 && after[1] > before[1]);
        assert_eq!(Applied::ALL.map(Applied::id), ["in_place", "refresh", "reload", "skipped"]);
    }

    #[test]
    fn an_unbacked_map_is_named_for_its_load_only() {
        set_unbacked("the loaded map's file is not found");
        assert_eq!(unbacked().as_deref(), Some("the loaded map's file is not found"));
        *UNBACKED.lock().unwrap() = Some((generation().wrapping_add(1), "another load".into()));
        assert_eq!(unbacked(), None, "another map load's file holds its own edits");
        *UNBACKED.lock().unwrap() = None;
    }

    #[test]
    fn edits_go_to_their_consumers_once_per_owner() {
        let mut q = Queue::new();
        let section = |grown| Edit::Section { bsp: 0xe1a0_0010, kind: KIND_CLUSTER, index: 3, grown };
        q.push(1, section(false));
        q.push(1, Edit::Image { bitmap: 7, image: 0 });
        q.push(1, section(true));
        q.push(1, section(false));
        q.push(1, Edit::Image { bitmap: 7, image: 0 });
        q.push(1, Edit::Section { bsp: 0x55, kind: KIND_MODE, index: 2, grown: false });
        assert_eq!(q.mask(), 0b11111);
        assert_eq!(q.drain(1, Consumer::World), vec![section(true), Edit::Image { bitmap: 7, image: 0 }]);
        assert_eq!(q.mask(), 0b11110);
        assert_eq!(
            q.drain(1, Consumer::Objects),
            vec![Edit::Image { bitmap: 7, image: 0 }, Edit::Model { tag: 0x55 }],
            "a mode section is its model's edit"
        );
        assert_eq!(q.mask(), 0b11100);
    }

    #[test]
    fn an_image_reaches_every_holder_and_a_model_the_glue_that_copies_models() {
        let mut q = Queue::new();
        q.push(1, Edit::Image { bitmap: 7, image: 2 });
        q.push(1, Edit::Model { tag: 9 });
        let image = Edit::Image { bitmap: 7, image: 2 };
        for consumer in [Consumer::World, Consumer::Objects, Consumer::FirstPerson, Consumer::Lights, Consumer::Decorators] {
            assert!(q.edits[consumer as usize].contains(&image), "{consumer:?} takes images");
        }
        let model = Edit::Model { tag: 9 };
        for (consumer, takes) in [
            (Consumer::World, false),
            (Consumer::Objects, true),
            (Consumer::FirstPerson, true),
            (Consumer::Lights, true),
            (Consumer::Decorators, true),
        ] {
            assert_eq!(q.edits[consumer as usize].contains(&model), takes, "{consumer:?} and models");
        }
    }

    #[test]
    fn a_section_of_a_bsp_reaches_the_world_and_the_decorators() {
        let mut q = Queue::new();
        let section = Edit::Section { bsp: 0xe1a0_0010, kind: KIND_INSTANCE_DEF, index: 1, grown: false };
        q.push(1, section);
        assert_eq!(q.drain(1, Consumer::World), vec![section]);
        assert_eq!(q.drain(1, Consumer::Decorators), vec![section]);
        assert!(q.drain(1, Consumer::FirstPerson).is_empty());
        assert!(q.drain(1, Consumer::Lights).is_empty());
    }

    #[test]
    fn a_tag_write_goes_to_both_once() {
        let mut q = Queue::new();
        let weap = Edit::Tag { group: u32::from_be_bytes(*b"weap"), tag: 0xe111_0001 };
        q.push(1, weap);
        q.push(1, weap);
        q.push(1, Edit::Tag { group: u32::from_be_bytes(*b"bitm"), tag: 0xe222_0002 });
        assert_eq!(q.drain(1, Consumer::World).len(), 2);
        assert_eq!(q.drain(1, Consumer::Objects)[0], weap);
        assert!(q.drain(1, Consumer::FirstPerson).is_empty());
    }

    #[test]
    fn a_shader_groups_write_is_a_shader_edit_for_its_native_consumers() {
        let mut q = Queue::new();
        for (n, group) in [b"shad", b"stem", b"spas", b"vrtx"].into_iter().enumerate() {
            q.push(1, Edit::Tag { group: u32::from_be_bytes(*group), tag: 0xe000_0000 + n as u32 });
        }
        q.push(1, Edit::Tag { group: u32::from_be_bytes(*b"shad"), tag: 0xe000_0000 });
        let want: Vec<Edit> = (0..4).map(|n| Edit::Shader { tag: 0xe000_0000 + n }).collect();
        assert_eq!(q.mask(), 0b111);
        for consumer in [Consumer::World, Consumer::Objects, Consumer::FirstPerson] {
            assert_eq!(q.drain(1, consumer), want, "{consumer:?}");
        }
    }

    #[test]
    fn a_render_models_field_write_is_a_model_edit() {
        let mut q = Queue::new();
        q.push(1, Edit::Tag { group: MODE, tag: 0xe000_0009 });
        let model = Edit::Model { tag: 0xe000_0009 };
        for consumer in [Consumer::Objects, Consumer::FirstPerson, Consumer::Lights, Consumer::Decorators] {
            assert_eq!(q.drain(1, consumer), vec![model], "{consumer:?}");
        }
        assert!(q.drain(1, Consumer::World).is_empty());
    }

    #[test]
    fn a_new_map_load_drops_what_is_queued() {
        let mut q = Queue::new();
        q.push(1, Edit::Model { tag: 9 });
        assert!(q.drain(2, Consumer::Objects).is_empty());
        q.push(2, Edit::Model { tag: 9 });
        q.push(3, Edit::Image { bitmap: 1, image: 1 });
        assert_eq!(q.drain(3, Consumer::Objects), vec![Edit::Image { bitmap: 1, image: 1 }]);
    }
}
