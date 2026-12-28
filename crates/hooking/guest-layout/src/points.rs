//! Named guest locations: the one table of hook points and globals.
//!
//! Every guest function a feature hooks and every global more than one
//! module reads is named here once, keyed by its address in the base (1.0)
//! image, with the page that records the evidence. Code elsewhere refers to
//! the name (`points::GAME_TICK.base`), never to a second copy of the
//! number. This is the anchor list docs/formats/map/title-updates.md section 3.3 asks
//! for; a title update maps these through `ImageAddrs` (docs/hooking/hooks/feature-engine.md
//! "Version key").
//!
//! No game data here: addresses and argument locations are research notes,
//! and each carries a doc reference.
//!
//! ```text
//! points! {
//!     /// The game tick.
//!     GAME_TICK @ 0x0013_7fe0: [fn() ret 0], hot; "docs/retail/engine-map/README.md";
//!     /// Not read yet.
//!     SOMETHING @ 0x0012_3450: [opaque]; "docs/x.md";
//! }
//! ```

pub mod ai_gates;
pub mod cache_wait;
pub mod game_types;
pub mod hit_sites;
pub mod lobby_sites;
pub mod render_aspect;
pub mod scene_effects;
pub mod skull_gates;

/// Vertical pixels per projection unit in the current retail view.
pub const PIXEL_SCALE: u32 = 0x004b_9ed0;

/// Where one argument or the result lives at the function's entry or exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loc {
    Eax,
    Al,
    Ecx,
    Edx,
    Ebx,
    Esi,
    Edi,
    Xmm0,
    /// The low word of EAX.
    Ax,
    /// XMM5's low float.
    Xmm5,
    /// The n-th dword argument on the stack, 0-based: `[esp + 4 + 4n]` at
    /// entry (the return address is at `[esp]`).
    Stack(u8),
}

/// A point's calling convention, as far as it has been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sig {
    /// Not read: observers and after-hooks only, never typed arguments.
    Opaque,
    /// An instruction boundary inside a function (a researched resume
    /// point), not a call: no arguments, and a before-hook may only
    /// continue or resume a researched transfer, never return a value.
    Site,
    Fn {
        args: &'static [(&'static str, Loc)],
        ret: Option<Loc>,
        /// Bytes the callee pops (`ret n`).
        pop: u16,
    },
}

impl Sig {
    pub fn is_opaque(&self) -> bool {
        matches!(self, Sig::Opaque)
    }
    /// The location of the named argument.
    pub fn arg(&self, name: &str) -> Option<Loc> {
        match self {
            Sig::Opaque | Sig::Site => None,
            Sig::Fn { args, .. } => args.iter().find(|(n, _)| *n == name).map(|(_, l)| *l),
        }
    }
}

/// Whether an image without this point can still run the features on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// A hook on it is required: missing, its feature is turned off.
    Required,
    /// A hook on it is dropped with a note when missing.
    Optional,
}

/// Flags the `points!` macro takes after the signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// Called thousands of times a frame: a hook leaves the direct-call fast
    /// path, and the plan warns.
    Hot,
    /// [`Class::Optional`].
    Optional,
}

/// A named guest function.
#[derive(Debug, PartialEq, Eq)]
pub struct Point {
    pub name: &'static str,
    /// Address in the base (1.0) image.
    pub base: u32,
    pub sig: Sig,
    pub class: Class,
    pub hot: bool,
    /// The page that records the evidence.
    pub doc: &'static str,
}

impl Point {
    pub const fn new(name: &'static str, base: u32, sig: Sig, doc: &'static str) -> Self {
        Point {
            name,
            base,
            sig,
            class: Class::Required,
            hot: false,
            doc,
        }
    }
    pub const fn with_flags(mut self, flags: &[Flag]) -> Self {
        let mut i = 0;
        while i < flags.len() {
            match flags[i] {
                Flag::Hot => self.hot = true,
                Flag::Optional => self.class = Class::Optional,
            }
            i += 1;
        }
        self
    }
}

/// The shell has built its root-screen request and is about to call its loader.
pub const SHELL_ROOT_REQUEST: Point =
    Point::new("SHELL_ROOT_REQUEST", 0x0014_84df, Sig::Site, "docs/apps/app/level-boot.md");

/// The melee hit test (`0xcf3d0`, a unit's `kind` strike) has found its
/// target and chosen the damage effect: `ebp` is the effect, `[esp+0x1c]` its
/// response, `ecx` the target object (`-1` none), `[esp+0x190]` the unit and
/// `[esp+0x194]` the kind. A hook swaps in a registered step's blow or
/// cancels the hit (docs/games/h3/weapon-sim.md, "Melee").
pub const UNIT_MELEE_TARGET: Point =
    Point::new("UNIT_MELEE_TARGET", 0x000c_f954, Sig::Site, "docs/games/h3/weapon-sim.md");

/// File error callbacks passed by the interface and the storage menu.
/// Both start at PUSH ESI just past another path's POP ESI. Entering
/// at the enclosing gap discovery would consume the caller's return.
pub const FILE_ERROR_CALLBACKS: [u32; 2] = [0x0023_6973, 0x0023_6989];

/// Every interior site the lift exposes as an instruction entry, in
/// order: the render sites, the scene effects, the script index's, the
/// skulls' and the AI's gates, the cache wait, the shell's root request,
/// the melee hit test's target point and the readers of a wide hit's
/// surface ([`hit_sites`]), then the file error callbacks.
/// What `boot::register_image_entries` hands the image builder
/// (`recomp::register_retail_entries`) and the browser's lifter passes as
/// `wasmgen::LiftOptions::expose`.
pub fn image_entries() -> impl Iterator<Item = u32> {
    render_aspect::instruction_entries()
        .chain(scene_effects::instruction_entries())
        .chain(game_types::instruction_entries())
        .chain(skull_gates::instruction_entries())
        .chain(ai_gates::instruction_entries())
        .chain(cache_wait::instruction_entries())
        .chain(lobby_sites::instruction_entries())
        .chain([SHELL_ROOT_REQUEST.base, UNIT_MELEE_TARGET.base])
        .chain(hit_sites::instruction_entries())
        .chain(FILE_ERROR_CALLBACKS)
}

/// Beginning and end of the index build within the sorted dispatcher.
pub const TRANSPARENT_ORDER_BEGIN: Point = Point::new(
    "TRANSPARENT_ORDER_BEGIN",
    0x0001_e381,
    Sig::Site,
    "docs/engine/native-render/native-renderer.md",
);
pub const TRANSPARENT_ORDER_READY: Point = Point::new(
    "TRANSPARENT_ORDER_READY",
    0x0001_e3bc,
    Sig::Site,
    "docs/engine/native-render/native-renderer.md",
);

/// Return sites on the retail depleting damage report's kill-credit path.
/// Used to identify that caller's stack layout at PLAYER_KILLED entry.
pub mod kill_credit {
    pub const RETURN_TO_ATTRIBUTION: u32 = 0x001e_a465;
    pub const RETURN_TO_DAMAGE_REPORT: u32 = 0x000d_9acf;
}

/// The game's announcer queue (docs/platform/audio/audio.md, "The announcer
/// queue"): up to five 12-byte lines from `QUEUE`,
/// each a sound tag (`+0`), the playing sound (`+4`), a playing byte
/// (`+8`) and an i16 delay in ticks (`+0xa`); the head is the line playing
/// or next. `0x0023_ef80` queues a game event's sound through
/// `0x0023_f140`, which drops a line when five wait.
pub mod announcer_queue {
    /// The head line; the others follow it, 12 bytes apart.
    pub const QUEUE: u32 = 0x0050_2350;
    /// The head's playing byte: set when its sound starts, cleared by the
    /// sound's end callback (`0x0023_f120`).
    pub const HEAD_PLAYING: u32 = 0x0050_2358;
    /// The head's delay, i16 ticks: counted down to -1, which plays it.
    pub const HEAD_DELAY: u32 = 0x0050_235a;
    /// The lines queued, the head included (i32).
    pub const COUNT: u32 = 0x0050_23ec;
}

/// Return addresses for the retail lobby leave and party leader queries.
pub mod party_leave {
    pub const LOBBY_BACK_COUNT: u32 = 0x0025_11c5;
    pub const PAUSE_LEAVE_COUNT: u32 = 0x0023_29c8;
    pub const LEADER_ROW_LABEL: u32 = 0x002b_8415;
    pub const LEADER_ROW_BUILD: u32 = 0x002b_8459;
    pub const LEADER_ROW_PRESS: u32 = 0x002b_84c0;
    pub const LEADER_AUTO_SELECT: u32 = 0x0019_b4f2;
    pub const LEADER_APPOINT: u32 = 0x0019_a1a0;
}

/// The object section loop's call to the shared record writer.
pub const OBJECT_RECORD_APPEND: Point = Point::new(
    "OBJECT_RECORD_APPEND",
    0x0013_41d0,
    Sig::Site,
    "docs/engine/native-render/native-renderer.md",
);
/// Return from that call, routed through the generated resume table.
pub const OBJECT_RECORD_APPENDED: u32 = 0x0013_41d5;

/// The geometry submitter's transparent-only append branch and epilogue.
pub const TRANSPARENT_GEOMETRY_ENTRY: Point = Point::new(
    "TRANSPARENT_GEOMETRY_ENTRY",
    0x0004_1381,
    Sig::Site,
    "docs/engine/native-render/native-renderer.md",
);
pub const TRANSPARENT_GEOMETRY_QUEUED: Point = Point::new(
    "TRANSPARENT_GEOMETRY_QUEUED",
    0x0004_1477,
    Sig::Site,
    "docs/engine/native-render/native-renderer.md",
);

/// The Quick Options formatter after loading the variant's engine index
/// into EAX. EDI holds the variant, [EBP+4] the caller.
pub const MATCH_QUICK_OPTIONS_ENGINE: Point = Point::new(
    "MATCH_QUICK_OPTIONS_ENGINE",
    0x0025_094e,
    Sig::Site,
    "docs/engine/native-render/ui/native-menus-overlay.md",
);

/// Entry points of the UI render walk. The feature asks image analysis
/// to expose the interior sites before lifting.
pub mod ui_render {
    use super::{Point, Sig};
    pub use super::{
        UI_FADE_DRAW as FADE_DRAW, UI_LOADING_DRAW as LOADING_DRAW,
        UI_OVERLAY_RECT_DRAW as OVERLAY_RECT_DRAW,
    };

    const DOC: &str = "docs/engine/native-render/native-renderer.md";
    pub const MODEL_WIDGET_DRAW: u32 = 0x002b_0baa;
    pub const MODEL_VIEW_CALL: Point =
        Point::new("UI_MODEL_VIEW_CALL", 0x002b_0e12, Sig::Site, DOC);
    pub const MODEL_VIEW_CONTINUATION: u32 = 0x002b_0e17;
    pub const MODEL_VIEW_RETURN: Point =
        Point::new("UI_MODEL_VIEW_RETURN", 0x002b_0e1b, Sig::Site, DOC);
    pub const MODEL_GEOMETRY_CALL: Point =
        Point::new("UI_MODEL_GEOMETRY_CALL", 0x0004_d621, Sig::Site, DOC);
    pub const MODEL_GEOMETRY_RETURN: u32 = 0x0004_d626;
    pub const MODEL_GEOMETRY_EMITTER: u32 = 0x0004_daa0;
    pub const MODEL_TEXTURE_COMMIT: u32 = 0x0001_cf50;
    pub const ITEM_CONTINUATION: u32 = 0x0023_5448;
    /// `0x002353a5` with its widget list sorted, the screen's pre-draw
    /// callback run and the depth window at `[ebp-8]`, `[ebp-0xc]`:
    /// before its first widget draw. Reached only with widgets listed.
    pub const LIST_READY: Point = Point::new("UI_LIST_READY", 0x0023_5428, Sig::Site, DOC);
    /// `0x002353a5`'s draws done, before its post-draw callback: the
    /// empty list and the end of the loop join here.
    pub const LIST_DONE: Point = Point::new("UI_LIST_DONE", 0x0023_545c, Sig::Site, DOC);
    pub const OUTLINE_VERTICES: Point =
        Point::new("UI_OUTLINE_VERTICES", 0x0001_ed98, Sig::Site, DOC);
    pub const OUTLINE_VERTICES_TAIL: u32 = 0x0001_ee3a;
    pub const OUTLINE_SUBMIT_RETURN: u32 = 0x0023_5e55;
    pub const LAYERS_RETURN: Point = Point::new("UI_LAYERS_RETURN", 0x0014_7cb9, Sig::Site, DOC);
    pub const ITEM_CALL: Point = Point::new("UI_ITEM_CALL", 0x0023_5445, Sig::Site, DOC);
    pub const ITEM_RETURN: Point = Point::new("UI_ITEM_RETURN", 0x0023_544d, Sig::Site, DOC);
    // The frame tail calls both helpers with two stack arguments. Each
    // return site is before RET 8, with ESP back at its entry value.
    pub const TAIL_COPY: Point = Point::new("TAIL_COPY", 0x0003_51a0, Sig::Site, DOC);
    pub const TAIL_COPY_END: Point = Point::new("TAIL_COPY_END", 0x0003_52da, Sig::Site, DOC);
    pub const TAIL_COMPOSITE: Point = Point::new("TAIL_COMPOSITE", 0x0002_2070, Sig::Site, DOC);
    pub const TAIL_COMPOSITE_END: Point = Point::new("TAIL_COMPOSITE_END", 0x0002_229d, Sig::Site, DOC);
    pub const TAIL_COPY_CALLER: u32 = 0x0001_3bf7;
    pub const TAIL_COMPOSITE_CALLER: u32 = 0x0001_3c16;
    pub const FADE_RETURN: Point = Point::new("UI_FADE_RETURN", 0x0004_0dbf, Sig::Site, DOC);
    pub const OVERLAY_RECT_RETURN: Point =
        Point::new("UI_OVERLAY_RECT_RETURN", 0x0013_c1db, Sig::Site, DOC);
    /// Return from the common inline quad uploader to the overlay/bitmap helper.
    pub const RECT_SUBMIT_RETURN: u32 = 0x0005_2ce7;
    pub const SCREEN_QUAD_READY: Point =
        Point::new("UI_SCREEN_QUAD_READY", 0x0003_63c4, Sig::Site, DOC);
}

/// The named guest globals live in `guest_layout::global` with the
/// structure layouts; they are re-exported here, so `points::GAME_GLOBALS`
/// and `points::GLOBALS` are unchanged.
pub use guest_layout::global::*;

#[doc(hidden)]
#[macro_export]
macro_rules! point_loc {
    (eax) => {
        $crate::points::Loc::Eax
    };
    (al) => {
        $crate::points::Loc::Al
    };
    (ecx) => {
        $crate::points::Loc::Ecx
    };
    (edx) => {
        $crate::points::Loc::Edx
    };
    (ebx) => {
        $crate::points::Loc::Ebx
    };
    (esi) => {
        $crate::points::Loc::Esi
    };
    (edi) => {
        $crate::points::Loc::Edi
    };
    (xmm0) => {
        $crate::points::Loc::Xmm0
    };
    (ax) => {
        $crate::points::Loc::Ax
    };
    (xmm5) => {
        $crate::points::Loc::Xmm5
    };
    (stack $n:literal) => {
        $crate::points::Loc::Stack($n)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! point_sig {
    (opaque) => {
        $crate::points::Sig::Opaque
    };
    (fn ( $($arg:ident : $loc:ident $($n:literal)?),* ) $(-> $ret:ident)? ret $pop:literal) => {
        $crate::points::Sig::Fn {
            args: &[$((stringify!($arg), $crate::point_loc!($loc $($n)?))),*],
            ret: $crate::point_ret!($($ret)?),
            pop: $pop,
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! point_ret {
    () => {
        None
    };
    ($r:ident) => {
        Some($crate::point_loc!($r))
    };
}

/// Declares named [`Point`]s (see the module docs for the grammar) and adds
/// them to a slice named by the first token (`points! { ALL; ... }`).
#[macro_export]
macro_rules! points {
    ($all:ident; $( $(#[doc = $d:literal])* $name:ident @ $addr:literal : [$($sig:tt)*] $(, $flag:ident)* ; $doc:literal ; )*) => {
        $(
            $(#[doc = $d])*
            pub static $name: $crate::points::Point = $crate::points::Point::new(
                stringify!($name),
                $addr,
                $crate::point_sig!($($sig)*),
                $doc,
            )
            .with_flags(&[$($crate::points::Flag::$flag),*]);
        )*
        /// Every point declared in this table.
        pub static $all: &[&$crate::points::Point] = &[$(&$name),*];
    };
}

points! { ALL;
    /// Length of the vector at EAX. The original returns the float in x87 ST(0).
    VECTOR_LENGTH_3D @ 0x0002_4590: [fn(vector: eax) ret 0], Hot; "docs/games/h1/objects/objects.md";
    /// Initialize the damage packet at EDX from the damage effect datum on the stack.
    DAMAGE_DATA_INIT @ 0x000d_6660: [fn(packet: edx, effect: stack 0) ret 4]; "docs/games/h1/objects/objects.md";
    SIM_UNIT_POSE @ 0x0011_2070: [fn(unit: stack 0, nodes: stack 1, source: stack 2, target: stack 3) ret 16], Hot; "docs/live/sim-bench/sim-budget.md";
    SIM_ANIMATION_STREAM @ 0x0027_98a0: [opaque], Hot; "docs/live/sim-bench/sim-budget.md";
    SIM_GRAPH_RESOLVE @ 0x001d_d9d0: [fn(graph: edx, clip: stack 0) ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    SIM_MARKER_TRANSFORMS @ 0x000b_8d30: [fn(out: ebx, object: stack 0, name: stack 1, capacity: stack 2) -> eax ret 12], Hot; "docs/live/sim-bench/sim-budget.md";
    /// The marker group scan: the first group of `name` in the render model `handle` names, or -1.
    SIM_MARKER_GROUP @ 0x001d_8f00: [fn(handle: ecx, name: edi) -> eax ret 0], Hot; "docs/engine/engine/markers.md";
    /// The marker scan and fill behind one call: `esi` the model handle, `edi` the group name; `eax` the count of `0x70`-byte records written to `out`. Its argument `1` and `3` are unread.
    SIM_MARKER_FILL @ 0x001d_90b0: [fn(handle: esi, name: edi, filter: stack 0, remap: stack 2, matrices: stack 4, mirror: stack 5, out: stack 6, capacity: stack 7) -> eax ret 32], Hot; "docs/engine/engine/markers.md";
    COLLISION_BSP_SEGMENT @ 0x001d_e6d0: [fn(query: stack 0, node: stack 1, lo: stack 2, hi: stack 3) -> al ret 16], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// BSP vector test. The parity observers gather at entry and compare AL and the result record at return.
    COLLISION_VECTOR_TEST @ 0x001d_e630: [fn(out: eax, flags: ecx, bsp: edx, limit: xmm0, breakable_count: stack 0, breakable_mask: stack 1, start: stack 2, delta: stack 3) -> al ret 16], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// The instanced-geometry trace in one cluster.
    COLLISION_INSTANCE_TRACE @ 0x0024_4980: [fn(cluster: eax, start: esi, delta: edi, flags: stack 0, filter: stack 1, out: stack 2) -> al ret 12], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// Sphere cluster flood: the clusters a sphere reaches through portals from `cluster`, written to `out` while `capacity` lasts; returns the count in AX.
    COLLISION_CLUSTER_FLOOD @ 0x0014_a5b0: [fn(cluster: stack 0, center: stack 1, radius: stack 2, capacity: stack 3, out: stack 4) -> eax ret 20], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// Location of a point in the structure BSP: leaf, cluster, BSP index.
    COLLISION_LOCATION @ 0x0011_bed0: [fn(point: edx, out: esi) ret 0], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// Clears the structure BSP's published pointers and the active index after `0x122af0`.
    STRUCTURE_BSP_RESET @ 0x0011_be50: [fn() ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Fills the location record `out` from a leaf: the leaf, its cluster word and the BSP index.
    COLLISION_LOCATION_FROM_LEAF @ 0x0011_be90: [fn(out: eax, leaf: ecx) ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Bit 0 of the first byte of the tag a location's cluster references (0 when it has none).
    LOCATION_CLUSTER_TAG_BIT @ 0x0011_bf30: [fn(location: eax) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Walks the structure BSP from the point in EDX, raising its z by a step per miss up to 150 times; AL is 1 when the first walk hit a leaf.
    COLLISION_POINT_RAISE_TO_LEAF @ 0x0011_bf90: [fn(point: edx) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The cluster word of a leaf (`-1` stays `-1`).
    COLLISION_LEAF_CLUSTER @ 0x0011_bff0: [fn(leaf: eax) -> eax ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// One bit of the structure's cluster bit matrix: row `row`, column CX.
    COLLISION_CLUSTER_MATRIX_BIT @ 0x0011_c010: [fn(column: ecx, row: stack 0) -> al ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Whether the location's cluster is set in the game globals' first cluster bit set.
    LOCATION_CLUSTER_BIT_A @ 0x0011_c050: [fn(location: eax) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Whether the location's cluster is set in the game globals' second cluster bit set.
    LOCATION_CLUSTER_BIT_B @ 0x0011_c080: [fn(location: eax) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The index of the 36-byte record whose name equals the string, or `-1`.
    COLLISION_NAME_INDEX @ 0x0011_c0b0: [fn(block: ecx, name: stack 0) -> eax ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Whether the point lies behind the plane the location's cluster names; stores the plane's second word to `out` when it does.
    LOCATION_PLANE_TEST @ 0x0011_c120: [fn(location: ecx, point: edi, out: stack 0) -> al ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Applies a structure placement record's frame to an object's marker, composing the transform into EBX's destination.
    STRUCTURE_PLACEMENT_APPLY @ 0x0011_c380: [fn(index: eax, transform: ebx) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Adds a light to the clusters a cluster set (or, when the set is null, a sphere) reaches: up to 256 element and cell pairs, and the overflow byte.
    LIGHT_LIST_ADD @ 0x001c_ac60: [fn(clusters: eax, lists: stack 0, light: stack 1, head: stack 2, centre: stack 3, radius: stack 4, sphere: stack 5, length: stack 6, record: stack 7, overflow: stack 8) ret 36], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Calls the list visitor for each element of a light's chain.
    LIGHT_LIST_WALK @ 0x001c_adf0: [fn(lists: edi, first: eax, a: stack 0, b: stack 1) ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Frees a light's elements and their cluster cells, then clears its head.
    LIGHT_LIST_REMOVE @ 0x001c_ae40: [fn(lists: edi, light: stack 0, head: stack 1) ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Initialises the animation manager's block (four channels and the tail), then runs the tail initialiser.
    ANIMATION_RECORDS_INIT @ 0x001c_aed0: [fn(block: eax) ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Initialises the animation manager block's channel records and tail.
    ANIMATION_RECORD_INIT @ 0x001c_afc0: [fn(block: eax) ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    SIM_COLLISION_QUERY @ 0x0016_97c0: [fn(flags: stack 0, start: stack 1, delta: stack 2, ignore_a: stack 3, ignore_b: stack 4, out: stack 5) -> al ret 24], Hot; "docs/live/sim-bench/sim-budget.md";
    BASE_OBJECT_IMPORT @ 0x000b_cc20: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/live/sim-bench/sim-budget.md";
    /// The integer MOPP box query: setup, then the interpreter below.
    COLLISION_MOPP_BOX @ 0x0030_0150: [fn(vm: ecx, code: stack 0, aabb: stack 1, array: stack 2) ret 12], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// The general MOPP ray: setup, then the float interpreter below; the result goes through the collector.
    COLLISION_MOPP_RAY @ 0x0030_1800: [fn(vm: ecx, collection: stack 0, code: stack 1, input: stack 2, parent: stack 3, collector: stack 4) ret 20], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// The instanced-geometry collection's child method, called once per accepted MOPP key.
    COLLISION_INSTANCE_CHILD @ 0x0024_4bb0: [fn(collection: ecx, key: stack 0, buffer: stack 1) -> eax ret 8], Hot; "docs/engine/sim-collision/collision-queries.md";
    SIM_MOPP_BOX @ 0x002f_f8b0: [fn(query: ecx, state: stack 0, program: stack 1) ret 8], Hot; "docs/live/sim-bench/sim-budget.md";
    SIM_MOPP_RAY @ 0x0030_09e0: [fn(query: ecx, state: stack 0, program: stack 1, segment: stack 2) ret 12], Hot; "docs/live/sim-bench/sim-budget.md";
    OBJECT_TRANSFORM_COMPOSE @ 0x0014_2a60: [fn(parent: ecx, child: edx, out: stack 0) -> eax ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    OBJECT_POSE_MATRIX @ 0x0014_21f0: [fn(out: stack 0, pose: stack 1) ret 8], Hot; "docs/live/sim-bench/sim-budget.md";
    /// A 13-word matrix's inverse into `out` (`engine::light_frusta::inverse_words`).
    MATRIX_INVERSE @ 0x0014_1590: [fn(out: eax, matrix: ecx) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A quaternion to the nine basis words at `out` (`sim_anim::markers::basis`).
    QUATERNION_BASIS @ 0x0014_1e10: [fn(out: eax, quaternion: ecx) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A matrix to an orientation (rotation, translation, scale) at `out`.
    MATRIX_ORIENTATION @ 0x0014_2360: [fn(out: eax, matrix: esi) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The animation graph's node walk: every node reached from node 0
    /// through the child and sibling links posed and composed with its
    /// parent's matrix (`root` for node 0) into `matrices`.
    ANIM_GRAPH_MATRICES @ 0x001d_d1c0: [fn(graph: stack 0, matrices: stack 1, records: stack 2, root: stack 3) ret 16], Hot; "docs/engine/engine/skeleton-walk.md";
    /// Root node transform from two axes, scale and an optional parent.
    OBJECT_ROOT_TRANSFORM @ 0x000b_dc40: [fn(forward: eax, up: ecx, position: stack 0, scale: stack 1, mirror: stack 2, parent: stack 3, out: stack 4) ret 20], Hot; "docs/live/sim-bench/sim-budget.md";
    ANIM_ROTATION_CODEC @ 0x0028_c530: [fn() ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    /// Animation channel codecs the node evaluators call per node.
    ANIM_STATIC_ROTATION @ 0x0028_c470: [fn() ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    ANIM_FRAME_ROTATION @ 0x0028_c960: [fn() ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    ANIM_BLEND_ROTATION @ 0x0028_c790: [fn() ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    ANIM_KEYED_TRANSLATION @ 0x0028_cb70: [fn() ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    /// Additive-layer node evaluator: blends two samples per channel into the pose.
    ANIM_ADDITIVE_NODES @ 0x0028_0ac0: [fn() ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    COLLISION_POINT_TO_LEAF @ 0x0014_a280: [fn(node: eax, bsp: ecx, point: edx) -> eax ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    COLLISION_GEOMETRY_TEST @ 0x0011_e5e0: [fn(origin: eax, center: ecx, direction: edx, radius: stack 0) -> al ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    /// The weapon selection the block keeps: mode 2 maps 0 to 2 and 1 to 3.
    WEAPON_SELECTION_MAP @ 0x0016_896f: [fn(selected: eax) -> eax ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The inverse of [`WEAPON_SELECTION_MAP`]: the weapon-entry index of a selection.
    WEAPON_SELECTION_INDEX @ 0x0016_898b: [fn(selection: eax) -> eax ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Refresh one weapon slot of a user's block for a slot kind.
    WEAPON_SLOT_UPDATE @ 0x0016_8896: [fn(kind: ebx, block: stack 0, flag: stack 1, slot: stack 2) ret 12], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The collision filter flags of an object, from its type data.
    OBJECT_COLLISION_FLAGS @ 0x0016_b430: [fn(object: eax) -> eax ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The segment query from `start` to `end`: the delta is built on the stack.
    COLLISION_SEGMENT_QUERY @ 0x0016_a040: [fn(start: eax, end: ecx, ignore_b: edx, flags: stack 0, ignore_a: stack 1, out: stack 2) -> al ret 12], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The segment query from `start` to `end` with the end clipped back to the hit.
    COLLISION_SEGMENT_CLIP @ 0x0016_a7c0: [fn(start: esi, end: edi, ignore_a: edx, ignore_b: ecx, out: stack 0) -> al ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// One instance placement's result record: reset, placement test, location.
    COLLISION_INSTANCE_QUERY @ 0x0016_9430: [fn(flags: eax, record: edi, key: stack 0, start: stack 1, delta: stack 2) -> al ret 12], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// One instance placement's hit test: the definition filter, the sphere pretest, the segment in the definition frame and its BSP vector test.
    COLLISION_PLACEMENT_TEST @ 0x0016_91a0: [fn(key: eax, result: ebx, flags: stack 0, filter: stack 1, start: stack 2, delta: stack 3) -> al ret 16], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Whether a point is blocked: the structure leaf's cluster test, its object lists and the object walk.
    COLLISION_POINT_TEST @ 0x0016_8f40: [fn(flags: stack 0, point: stack 1, ignore_a: stack 2, ignore_b: stack 3) -> al ret 16], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The volume query over the structure clusters a sphere reaches and the instances and objects in them; AL (EAX) says whether the result block was set.
    COLLISION_VOLUME_QUERY @ 0x0016_a440: [fn(flags: stack 0, center: stack 1, radius: stack 2, a3: stack 3, a4: stack 4, a5: stack 5, a6: stack 6, out: stack 7) -> eax ret 32], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The sphere contact query: the volume query's records walked for the contact points of a sphere, their average into the point out and the nearest distance into the distance out; AL says whether a contact was found.
    COLLISION_SPHERE_CONTACT @ 0x0016_a8e0: [fn(flags: stack 0, center: stack 1, radius: stack 2, a3: stack 3, a4: stack 4, point_out: stack 5, distance_out: stack 6) -> al ret 28], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The alternate entry into the record loop uses the sphere query's existing frame.
    COLLISION_SPHERE_RECORDS @ 0x0016_a9de: [opaque], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Sweep a segment through the contact block and fill the nearest hit.
    COLLISION_CONTACT_SWEEP @ 0x0024_69b0: [fn(block: stack 0, start: stack 1, delta: stack 2, out: stack 3) -> al ret 16], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// An object's result record: reset, object test, location.
    COLLISION_OBJECT_QUERY @ 0x0016_96d0: [fn(flags: eax, record: edi, object: stack 0, start: stack 1, delta: stack 2, ignore_a: stack 3, ignore_b: stack 4) -> al ret 20], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// A collision-BSP plane by index (bit 15 flips it) copied to a 16-byte buffer.
    COLLISION_PLANE_FETCH @ 0x0014_a300: [fn(out: eax, plane: edx, bsp: stack 0) ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The item impulse: applies the vector at EAX to a resting item, snapping it onto the plane of
    /// the surface its rest record names (`+0x132` instance, `+0x134` surface) first; `flag` is a byte.
    ITEM_IMPULSE @ 0x0010_cf80: [fn(vector: eax, object: stack 0, flag: stack 1) ret 8], Hot; "docs/engine/wide-geometry.md";
    /// The pathfinding sector under a hit: an object's, an instance's or a structure surface's
    /// (its ref, then the pathfinding 2D BSP at the projected point); -1 none.
    PATH_SECTOR_OF_HIT @ 0x001f_a3a0: [fn(instance: eax, object: ecx, surface: stack 0, key: stack 1, point: stack 2) -> eax ret 12], Hot; "docs/engine/wide-geometry.md";
    /// The parameter where a segment first meets a sphere, on the x87 stack.
    COLLISION_SPHERE_ROOT @ 0x0011_e6f0: [fn(center: eax, start: ecx, direction: edx, radius: stack 0) ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Whether a point lies on a triangle, and its two weights.
    COLLISION_RAY_TRIANGLE @ 0x0011_e800: [fn(point: esi, v0: eax, v1: ecx, v2: edx, weight_a: stack 0, weight_b: stack 1) -> al ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The cluster flood for a cone: listed clusters up to the capacity, the count in `ax`.
    COLLISION_CONE_FLOOD @ 0x0014_a6d0: [fn(cluster: edx, scale: xmm5, point: stack 0, direction: stack 1, range: stack 2, width: stack 3, capacity: stack 4, out: stack 5, count: stack 6) -> ax ret 28], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// An object's hit on a lit render model resolved to the triangle under it.
    COLLISION_MODEL_HIT @ 0x0014_a8e0: [fn(record: stack 0, render: stack 1, hit: stack 2) -> al ret 12], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The HaloScript evaluator shared by argument-evaluating discarded builtins.
    HS_DISCARDED_EVALUATE @ 0x002a_b6c0: [fn(opcode: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/ai-control.md";
    /// How strongly the observing actor prioritizes one candidate.
    AI_TARGET_SCORE @ 0x0026_5d30: [fn(actor: stack 0, interest: stack 1) -> xmm0 ret 8], Hot; "docs/games/h1-runtime/ai-control.md";
    /// Finalizes the actor's current interest after examining perception records.
    AI_SELECT_INTEREST @ 0x0026_6640: [fn(actor: stack 0) ret 4], Hot; "docs/games/h1-runtime/ai-control.md";
    /// The actor's contribution to outgoing damage calculation.
    AI_DAMAGE_MODIFIER @ 0x001c_8440: [fn(actor: ecx, multiplier: edx, packet: stack 0) -> al ret 4]; "docs/games/h1-runtime/ai-control.md";
    /// Selects the uncover behavior from presearch when a tracked target is available.
    AI_PRESEARCH_UNCOVER @ 0x001b_44d0: [fn(actor: stack 0, state: stack 1) -> eax ret 8], Hot; "docs/games/h1-runtime/ai-control.md";
    /// Ranks uncover from its own behavior descriptor.
    AI_UNCOVER_RANK @ 0x001b_84a0: [fn(actor: stack 0) -> eax ret 4], Hot; "docs/games/h1-runtime/ai-control.md";
    AI_UNCOVER_ENTER @ 0x001b_8540: [fn(actor: stack 0, record: stack 1) -> al ret 8]; "docs/games/h1-runtime/ai-control.md";
    AI_UNCOVER_BEGIN @ 0x001b_85a0: [fn(actor: stack 0, record: stack 1) -> al ret 8]; "docs/games/h1-runtime/ai-control.md";
    AI_UNCOVER_UPDATE @ 0x001b_89d0: [fn(actor: stack 0, record: stack 1) ret 8]; "docs/games/h1-runtime/ai-control.md";
    AI_UNCOVER_CONTROL @ 0x001b_8ae0: [fn(actor: stack 0, record: stack 1) ret 8]; "docs/games/h1-runtime/ai-control.md";
    /// Starts a firing burst, setting the actor timer and angular spread.
    AI_FIRE_BURST @ 0x001f_e620: [fn(actor: eax, firing: ebx, weapon: stack 0) ret 4], Hot; "docs/games/h1-runtime/ai-control.md";
    /// Chooses the pause between bursts and saves it in the actor timer.
    AI_FIRE_PAUSE @ 0x001f_ed70: [fn(actor: eax, firing: ecx) ret 0], Hot; "docs/games/h1-runtime/ai-control.md";
    /// Stages the actor's movement, aim and trigger commands for its unit.
    AI_SUBMIT_UNIT_CONTROL @ 0x001e_4390: [fn(actor: eax) ret 0], Hot; "docs/games/h1-runtime/ai-control.md";
    AI_BEHAVIOUR_MARK_STACK @ 0x001a_6f70: [fn(actor: eax) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    AI_BEHAVIOUR_FIND @ 0x001a_6fe0: [fn(actor: ecx, behaviour: edi) -> eax ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    AI_BEHAVIOUR_FLAGS @ 0x001a_7ad0: [fn(actor: eax) -> eax ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    AI_BEHAVIOUR_INSTALL @ 0x001a_80e0: [fn(layer: ebx, actor: stack 0, behaviour: stack 1, request: stack 2) -> al ret 12]; "docs/engine/sim-ai/ai-port-plan.md";
    AI_BEHAVIOUR_IMPULSE @ 0x001a_8220: [fn(actor: ecx, kind: stack 0, ticks: stack 1, priority: stack 2, owner: stack 3, child: stack 4, index: stack 5) -> al ret 24]; "docs/engine/sim-ai/ai-port-plan.md";
    AI_BEHAVIOUR_ACTION @ 0x001a_82d0: [fn(actor: edx) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    AI_BEHAVIOUR_MOVEMENT @ 0x001a_8320: [fn(actor: edx) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// One actor's queued behaviors update: walks the 0x40-stride records
    /// at actor +0x90 through the dispatch table at 0x46eeb8.
    AI_UPDATE_BEHAVIORS @ 0x001a_7cc0: [fn(actor: stack 0) ret 4], Hot; "docs/games/h1-runtime/ai-control.md";
    /// Walk an actor's active squad areas to build its position candidates.
    AI_ORDER_AREAS @ 0x0026_1ec0: [fn(actor: stack 0, squad: stack 1, list: stack 2, count: stack 3, capacity: stack 4, query: stack 5) -> al ret 24], Hot; "docs/games/h1-runtime/ai-control.md";
    /// Test whether a held position belongs to an actor's current order.
    AI_ORDER_CONTAINS @ 0x0026_2590: [fn(actor: eax, position: stack 0, goal: stack 1) -> al ret 8], Hot; "docs/games/h1-runtime/ai-control.md";
    /// Lifecycle slot 55: allocates the recorded-animation array (`[0x4f5724]`, one `0xa0` slot) from the game-state allocator `[0x510c2c]`.
    RECORDINGS_ALLOCATE @ 0x001f_b2f0: [fn() ret 0]; "docs/games/h1-runtime/ai-control.md";
    /// Behaviour 91 (descriptor `0x47ea3c`): a passenger in a vehicle with
    /// no one in charge counts `actor+0x2f4` down and asks to leave
    /// (`0xe68c0`, action 0x1d, at `0x1bc288`). Returns the word at
    /// `0x46fbe4` in AX on every path.
    AI_PASSENGER_DISMOUNT @ 0x001b_bf40: [fn(actor: stack 0, record: stack 1) -> eax ret 8], Hot; "docs/games/h1-runtime/ai-control.md";
    HS_UNIT_GRENADE_COUNT @ 0x002a_4310: [fn(opcode: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/ai-control.md";
    /// Scripted vehicle hold. The boolean is passed in CL.
    VEHICLE_HOVER @ 0x000f_0fd0: [fn(vehicle: eax, on: ecx) ret 0], Optional; "docs/extensions/game/notes/2026-11-24-vehicle-actions.md";
    /// Request exit from occupied seats matching the mapping (-1 for all).
    /// The accepted action count occupies the low word of EAX.
    VEHICLE_UNLOAD @ 0x0011_b2b0: [fn(vehicle: edx, mapping: ecx) -> eax ret 0], Optional; "docs/extensions/game/notes/2026-11-24-vehicle-actions.md";
    /// Seat the units of an HS object list in the vehicle's empty compatible
    /// seats (`vehicle_load_magic`'s body). The vehicle is in EDX; the seat
    /// mapping (-1 for all) and the object list datum are on the stack. The
    /// accepted count occupies the low word of EAX. The stack layout and
    /// the pop are read from the call at `0x2a411c`, not yet confirmed by a run.
    VEHICLE_LOAD @ 0x0011_b0c0: [fn(vehicle: edx, mapping: stack 0, list: stack 1) -> eax ret 8], Optional; "docs/extensions/game/notes/2026-11-24-vehicle-actions.md";
    /// `unit_enter_vehicle`'s body: the unit enters the seat of the vehicle
    /// whose label (a string ID) matches. The vehicle is in EBX; the unit
    /// datum and the seat label are on the stack. A unit already in another
    /// vehicle leaves it first (action `0x1e` of `0xe68c0`). Read from the
    /// disassembly of the caller at `0x2a3ad0`, not yet confirmed by a run.
    UNIT_ENTER_VEHICLE @ 0x0011_ade0: [fn(vehicle: ebx, unit: stack 0, label: stack 1) ret 8], Optional; "docs/extensions/game/notes/2026-11-24-vehicle-actions.md";
    /// The HS cast of an AI reference to an object list of its actors: the
    /// reference (a plain squad's index) on the stack, the list datum
    /// returned in EAX. The HS caller at `0x2a5b5b` pushes the reference
    /// and does not pop it; the body reads it at `0x272ea4` and writes the
    /// new list datum over that same stack slot at `0x272ebf`, so a call
    /// that passes no stack argument loses its caller's return address.
    OBJECT_LIST_FROM_AI @ 0x0027_2ea0: [fn(ai: stack 0) -> eax ret 4], Optional; "docs/formats/hs/hs_vm.md";
    /// HaloScript's object awareness evaluator, index 305.
    HS_AI_SEE_OBJECT @ 0x002a_53b0: [fn(opcode: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/ai-control.md";
    /// HaloScript's two-argument `ai_place` evaluator (291): a squad and a
    /// count. It places a plain squad (the top two bits of the `ai` value
    /// clear) through [`AI_SQUAD_PLACE`] with any start, not forced, spawn
    /// flag 1, and stores the `ai` value at AI globals `+0x364`.
    HS_AI_PLACE_COUNTED @ 0x002a_5010: [fn(opcode: stack 0, thread: stack 1, first: stack 2) ret 12], Optional; "docs/formats/firefight/firefight.md";
    /// HaloScript's `ai_set_team` evaluator (322): calls [`AI_SET_TEAM`].
    HS_AI_SET_TEAM @ 0x002a_5850: [fn(opcode: stack 0, thread: stack 1, first: stack 2) ret 12], Optional; "docs/formats/firefight/firefight.md";
    /// HaloScript's `ai_erase` evaluator (297): calls [`AI_ERASE`].
    HS_AI_ERASE @ 0x002a_5210: [fn(opcode: stack 0, thread: stack 1, first: stack 2) ret 12], Optional; "docs/formats/firefight/firefight.md";
    /// HaloScript's `ai_set_orders` evaluator (333): calls [`AI_SET_ORDERS`].
    HS_AI_SET_ORDERS @ 0x002a_5c10: [fn(opcode: stack 0, thread: stack 1, first: stack 2) ret 12], Optional; "docs/formats/firefight/firefight.md";
    /// Place `count` actors of a scenario squad. The character is read per
    /// actor at placement, from the start's character or else the squad's
    /// (`+0x36`). `location` -1 lets [`AI_CHOOSE_SQUAD_START`] pick each
    /// start; a given location places one actor. `force` (a byte) skips the
    /// location's availability check and the emitter's deferred placement action;
    /// `spawn_flags` goes to [`AI_SPAWN_AT_SQUAD_START`]. Returns at once
    /// while the AI globals' initialised byte is clear.
    AI_SQUAD_PLACE @ 0x0020_1520: [fn(count: eax, squad: stack 0, location: stack 1, force: stack 2, spawn_flags: stack 3) ret 16]; "docs/formats/firefight/firefight.md";
    /// Delete every actor of an `ai` value (a squad, or a group as
    /// `0x4000_0000 | index`) with its unit, then the objects the squad
    /// placed (runtime squad `+0x70`) that nothing else keeps.
    AI_ERASE @ 0x0027_36c0: [fn(ai: stack 0) ret 4], Optional; "docs/formats/firefight/firefight.md";
    /// Set the team of a squad or group: runtime squad `+0x76`, each
    /// actor's `+0x24` and its unit's `+0x138`.
    AI_SET_TEAM @ 0x0027_5b60: [fn(ai: eax, team: ebx) ret 0], Optional; "docs/formats/firefight/firefight.md";
    /// Give a squad or group a scenario order (the order block at scenario
    /// `+0x240`); an index outside the block is ignored.
    AI_SET_ORDERS @ 0x0027_5cb0: [fn(ai: eax, order: ecx) ret 0], Optional; "docs/formats/firefight/firefight.md";
    /// The AI's clear-line test between two points: the collision query
    /// with flags `0x0180_8c2d` (structure, instanced geometry and
    /// objects). True when nothing is hit, or the hit is within about a
    /// third of a world unit of `to`.
    AI_LINE_OF_SIGHT @ 0x0029_dd50: [fn(from: esi, to: edi, ignore_a: edx, ignore_b: ecx) -> al ret 0], Optional; "docs/formats/firefight/firefight.md";
    HS_CONVERSATION_UNIT_NEW @ 0x000c_4410: [fn(unit: stack 0) ret 12]; "docs/games/h1/ai/ai.md";
    /// Initializes the unit's speech block from its model and variant name.
    UNIT_DIALOGUE_SET_VARIANT @ 0x0011_4ec0: [fn(unit: eax, variant: stack 0) ret 4]; "docs/games/h1/ai/ai.md";
    /// Enqueue the selected candidate in the AI dialogue scheduler. Its first
    /// word is the vocabulary index and its dword at +4 is the speaking unit.
    /// AL is nonzero when the immediate speech or queue insertion succeeds.
    AI_DIALOGUE_ENQUEUE @ 0x0020_d0c0: [fn(vocabulary: stack 0, time: stack 1, stimulus: stack 2, candidate: stack 3, context: stack 4, parent: stack 5, queued: stack 6) -> al ret 28]; "docs/games/h1/ai/ai.md";
    /// Check whether a unit can play a line and resolve its sound.
    UNIT_DIALOGUE_CHECK @ 0x0011_4520: [fn(unit: eax, vocalization: edx, priority: stack 0, speech_time: stack 1, sound: stack 2) -> al ret 12]; "docs/games/h1/ai/ai.md";
    /// Installs the prepared utterance into the per-unit speech block.
    UNIT_DIALOGUE_SET_LINE @ 0x0011_4680: [fn(unit: eax, line: ebx) ret 0]; "docs/games/h1/ai/ai.md";
    /// Update the unit's playing and queued speech.
    UNIT_DIALOGUE_UPDATE @ 0x0011_4c60: [fn(unit: eax) ret 0], Hot; "docs/games/h1/ai/ai.md";
    /// Clears body depletion and restores a reanimating unit.
    UNIT_REANIMATE @ 0x000c_af00: [fn(unit: eax) ret 0]; "docs/games/h1/ai/ai.md";
    /// Reports a nonlethal hit to the victim's and aggressor's AI.
    AI_INJURY_NOTICE @ 0x001c_9c80: [fn(victim: eax, owner: edx, category: stack 0, amount: stack 1, direction: stack 2, deferred: stack 3) ret 16]; "docs/games/h1/ai/ai.md";
    /// Reports a depleted unit body and the player or unit responsible.
    AI_KILL_NOTICE @ 0x001c_95d0: [fn(victim: stack 0, owner: stack 1, category: stack 2, amount: stack 3) ret 16]; "docs/games/h1/ai/ai.md";
    /// Announces a vocalization event from an actor and its perceived object.
    AI_ACTOR_VOCALIZE @ 0x001f_b7e0: [fn(event: eax, actor: ecx, context: edx, object: stack 0, other: stack 1) -> al ret 8]; "docs/games/h1/ai/ai.md";
    /// Notifies the AI when native dismount action 29 has been accepted.
    AI_DISMOUNT_NOTICE @ 0x001b_ba20: [fn(actor: eax) ret 0]; "docs/games/h1/ai/ai.md";
    /// Enters the leaping variant of the native melee charge.
    AI_MELEE_LEAP_ENTER @ 0x001a_b380: [fn(actor: stack 0, state: stack 1) -> al ret 8]; "docs/games/h1/ai/ai.md";
    /// Dispatches the global vocalization stimulus and its two participants.
    AI_DIALOGUE_STIMULUS @ 0x0020_ba60: [fn(event: stack 0, speaker: stack 1, object: stack 2, relation: stack 3, other: stack 4, context: stack 5) -> al ret 24]; "docs/games/h1/ai/ai.md";
    // The AI's functions the guest calls from outside the AI, ported in `sim-ai`
    // (`sim_bridge::sim_ai_entries` installs them).
    /// Whether `1ca2d0` with the flag finds an actor.
    AI_ACTOR_FOUND @ 0x001c_a670: [fn() -> al ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Whether the actor's command script has a positive timer in state 0 or 1; the float goes to `out`.
    AI_SCRIPT_TIMER @ 0x0025_aad0: [fn(actor: eax, out: stack 0) -> al ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The actor reports its target to the unit and the player slot.
    AI_TARGET_REPORT @ 0x0025_c050: [fn(player: eax, actor: ecx) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The actor's prop reference to an object, none when there is none.
    AI_PROP_REF_OF @ 0x0025_d770: [fn(actor: eax, object: stack 0) -> eax ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The clump's prop of an object, none when it has none.
    AI_CLUMP_PROP @ 0x0026_b230: [fn(clump: ecx, object: edi) -> eax ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The player-notice walk: finds the actor that noticed, with a flag choosing whether it counts.
    AI_PLAYER_NOTICE @ 0x001c_a2d0: [fn(flag: stack 0) -> eax ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// `1ca2d0` without the flag; the actor found goes to `out`.
    AI_PLAYER_NOTICE_ACTOR @ 0x001c_a630: [fn(out: stack 0) -> al ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Resets an actor: its layers, swarm, references and target are let go; false when it stays idle.
    AI_ACTOR_RESET @ 0x001e_1500: [fn(actor: stack 0) -> al ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Clears an actor's prop references and their tracks.
    AI_ACTOR_CLEAR_REFS @ 0x001e_23c0: [fn(actor: stack 0) ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Notes damage on an actor: its kind, the carrier and the amount.
    AI_ACTOR_DAMAGE_NOTE @ 0x001e_2570: [fn(actor: stack 0, kind: stack 1, carrier: stack 2, amount: stack 3, vector: stack 4) ret 20]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The first dword of a character tag's first `+0x34` element, 0 for none.
    AI_CHARACTER_FLAGS @ 0x001e_4990: [fn(character: ecx) -> eax ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Takes a free prop-reference slot for an object and starts its track.
    AI_PROP_REF_TAKE @ 0x0025_c570: [fn(actor: eax, object: stack 0, kind: stack 1) -> eax ret 8]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The prop-reference sweep: stale actors' references and tracks are let go.
    AI_PROP_REFS_SWEEP @ 0x0025_db60: [fn() -> al ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Drops an object's swarm block from its actor.
    AI_SWARM_OBJECT_DROP @ 0x0028_fc50: [fn(object: eax, swarm: edi, flag: stack 0) ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Sets every swarm object's `+0x20` word to none.
    AI_SWARM_OBJECTS_CLEAR @ 0x0028_fdf0: [fn(swarm: eax) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The swarm table's entry: the first free spawner spawns a swarm (`0x2902b0`); its answer, or the spawner count when none is free.
    AI_SWARM_SPAWN @ 0x0029_0250: [fn(character: stack 0, ticks: stack 1, object: stack 2, node: stack 3, part_a: stack 4, part_b: stack 5, location: stack 6) -> eax ret 28]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Every swarm spawner whose first handle is the object lets go of it.
    AI_SWARM_SPAWNERS_RELEASE @ 0x0029_0b90: [fn(object: stack 0) ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// An actor's path request: the legs, their smoothing and the route search, into the caller's answer block.
    AI_PATH_REQUEST @ 0x0027_0930: [fn(path: eax, actor: stack 0, out: stack 1) -> al ret 8]; "docs/engine/sim-ai/ai-port-plan.md";
    // The sector-graph search over the path state and its readers: the records, open list and hash are
    // Rust-owned past retail's limits, so every function that reads them is a port.
    /// One request's sector-graph search: the first record, the search loop and the retry counter.
    AI_PATH_SEARCH @ 0x0027_15a0: [fn(path: eax) -> al ret 0]; "docs/engine/sim-ai/path-state.md";
    /// The sector-graph search loop: the cheapest open record, its edges and the records they make.
    AI_PATH_SEARCH_LOOP @ 0x0027_1630: [fn(path: stack 0) -> al ret 4]; "docs/engine/sim-ai/path-state.md";
    /// The path state's record for a key: its cost, the distance to the extra goal and the direction to take.
    AI_PATH_RECORD_COST @ 0x0027_0750: [fn(point: eax, key: edx, path: ecx, cost: stack 0, near: stack 1, direction: stack 2) -> al ret 12]; "docs/engine/sim-ai/path-state.md";
    /// Walks the path state's records from a sector's while they stay walkable from a point.
    AI_PATH_RECORD_WALK @ 0x0027_0640: [fn(path: eax, point: stack 0, sector: stack 1, reached: stack 2, out: stack 3) -> al ret 16]; "docs/engine/sim-ai/path-state.md";
    /// The path state's record at a sector, from its hash; `0xffff` for none.
    AI_PATH_RECORD_AT @ 0x0027_2700: [fn(path: edx, sector: esi) -> eax ret 0]; "docs/engine/sim-ai/path-state.md";
    /// Moves an entry of the path state's open list down.
    AI_PATH_OPEN_SIFT_DOWN @ 0x0027_1ef0: [fn(path: eax, position: ecx) ret 0]; "docs/engine/sim-ai/path-state.md";
    /// Puts a record and its cost on the path state's open list.
    AI_PATH_OPEN_PUSH @ 0x0027_1fd0: [fn(path: eax, record: stack 0, cost: stack 1) ret 8]; "docs/engine/sim-ai/path-state.md";
    /// Whether a ray from `origin` along `direction` misses the friendlies in an actor's way; the friendly's prop reference goes to `out` when it is not null.
    AI_FRIENDLY_RAY @ 0x001c_8d20: [fn(direction: eax, actor: ecx, leave_out: stack 0, origin: stack 1, out: stack 2) -> al ret 12]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Whether a thrown arc is clear of the level, the objects and the friendlies in an actor's way.
    AI_FRIENDLY_ARC @ 0x001c_9290: [fn(velocity: eax, actor: ecx, start: edx, time: stack 0, gravity: stack 1, pass: stack 2, flag: stack 3) -> al ret 16]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Whether an object is a unit driven by an actor of another team; with the flag that actor is told of the actor.
    AI_UNIT_OF_OTHER_TEAM @ 0x001c_9500: [fn(object: ecx, actor: stack 0, flag: stack 1) -> al ret 8]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Each active actor refreshes the props it holds references to.
    AI_PROPS_REFRESH @ 0x001c_9a00: [fn() ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Whether two teams stand in the game's relation (`cx` and `si`, words).
    AI_TEAM_RELATION @ 0x001d_f5d0: [fn(a: ecx, b: esi) -> al ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    // The functions that walk the AI's player slots for a lifted caller: the store holds a slot for
    // every player, the guest's block two.
    /// The AI's level defaults: the globals reset, every player slot emptied and each player given one.
    AI_LEVEL_PLAYER_SLOTS @ 0x001c_8010: [fn() ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// In the campaign, a player takes the first empty AI player slot.
    AI_PLAYER_SLOT_ADD @ 0x001c_80f0: [fn(player: esi) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Every AI player slot holds no player and nothing near.
    AI_PLAYER_SLOTS_EMPTY @ 0x001c_7fe0: [fn() ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Every AI player slot near a deleted object forgets it.
    AI_PLAYER_SLOTS_FORGET_OBJECT @ 0x001c_8390: [fn(object: edi) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Whether a vehicle seat is held against an actor: by the vehicle's seat bits, a player slot that
    /// noticed the player there, or the actor itself.
    AI_SEAT_HELD @ 0x001b_8d80: [fn(actor: eax, seat: ebx, object: stack 0, flag: stack 1) -> al ret 8]; "docs/engine/sim-ai/ai-port-plan.md";
    /// A player took a vehicle seat: the player's AI slot notes it, and the actors of the units the vehicle
    /// carries face the player.
    AI_PLAYER_SEAT_NOTICE @ 0x001b_bcc0: [fn(object: eax, player: ecx, seat: stack 0) ret 4]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The index of a player's AI slot; `0x0000ffff` (AX -1) when it has none.
    AI_PLAYER_SLOT_INDEX @ 0x001c_8150: [fn(player: edx) -> eax ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The guest address of a player's AI slot; 0 when it has none.
    AI_PLAYER_SLOT_OF @ 0x001c_8180: [fn(player: ebx) -> eax ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The players' delete (EAX the salted player datum): in the campaign the AI's player slots that
    /// hold it are emptied first (`0x14c554`), then the player's records and its datum go.
    PLAYERS_DELETE @ 0x0014_c540: [fn(player: eax) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// The game engine's players-swapped notice (EAX the new datum, EBX the old), which only the
    /// players' swap `0x14c320` calls, once a side, just before it empties the AI player slots that
    /// hold the old datum (`0x14c4ca`, `0x14c50f`) and gives the new one a slot (`0x1c80f0`).
    ENGINE_PLAYERS_SWAPPED @ 0x0015_8000: [fn(new: eax, old: ebx) ret 0]; "docs/engine/sim-ai/ai-port-plan.md";
    /// Row 58's dispose map: the AI's arrays stop being valid and the AI is disabled.
    AI_MAP_DISPOSE @ 0x001c_7b20: [fn() ret 0]; "docs/engine/engine/world-teardown.md";
    /// Row 55's new map: the recorded animation's array is made valid and emptied.
    AI_RECORDED_NEW_MAP @ 0x001f_b330: [fn() ret 0]; "docs/engine/engine/world-teardown.md";
    /// Row 55's dispose map: the recorded animation's array stops being valid.
    AI_RECORDED_DISPOSE_MAP @ 0x001f_b350: [fn() ret 0]; "docs/engine/engine/world-teardown.md";
    /// Enters native postcombat behavior.
    AI_POSTCOMBAT_ENTER @ 0x001b_4240: [fn(actor: stack 0, state: stack 1) -> al ret 8]; "docs/games/h1/ai/ai.md";
    HS_CONVERSATION_MAP_DISPOSE @ 0x0020_9290: [fn() ret 0]; "docs/games/h1/ai/ai.md";
    /// Whether the cluster pair is deafened: the pair's bit in the structure bsp's audibility element.
    AI_SENSE_CLUSTERS_DEAF @ 0x0024_9c20: [fn(a: eax, b: ecx, bsp: edx) -> al ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// The sound distance of a cluster pair, in `xmm0`.
    AI_SENSE_CLUSTERS_DISTANCE @ 0x0024_9d60: [fn(a: eax, b: ecx, bsp: edx) -> xmm0 ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// The direction a command-script record's kind names, from an object's facing, into the record.
    AI_SENSE_RECORD_DIRECTION @ 0x0025_a130: [fn(actor: eax, record: ecx, object: edx) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// Every command script in an actor's chain lets go of an object.
    AI_SENSE_SCRIPTS_RELEASE @ 0x0025_aa10: [fn(actor: eax, object: stack 0) ret 4]; "docs/engine/sim-ai/ai-boundary.md";
    /// An actor's three impulse records age.
    AI_SENSE_IMPULSES_AGE @ 0x0025_aba0: [fn(actor: eax) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// An actor with a unit takes notice of a prop that is not yet watched.
    AI_SENSE_PROP_NOTICE @ 0x0025_ac00: [fn(reference: eax, actor: ebx) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// An actor takes state 1 for a second and a half with a word.
    AI_SENSE_STATE_ONE @ 0x0025_bba0: [fn(actor: eax, word: stack 0) ret 4]; "docs/engine/sim-ai/ai-boundary.md";
    /// An actor takes state 6 for four seconds with a word.
    AI_SENSE_STATE_SIX @ 0x0025_bc20: [fn(actor: eax, word: stack 0) ret 4]; "docs/engine/sim-ai/ai-boundary.md";
    /// An actor takes notice of an object at mode 2.
    AI_SENSE_OBJECT_NOTICE @ 0x0025_bcb0: [fn(object: eax, actor: ecx) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// An actor takes notice of a reference's object or its driver's.
    AI_SENSE_REFERENCE_NOTICE @ 0x0025_bcf0: [fn(reference: ecx, other: edx, actor: stack 0) ret 4]; "docs/engine/sim-ai/ai-boundary.md";
    /// Tells another actor of a non-hostile pair.
    AI_SENSE_PAIR_TELL @ 0x0025_bf10: [fn(actor: eax, reference: edx, other: stack 0) ret 4]; "docs/engine/sim-ai/ai-boundary.md";
    /// The empty observation block (`0x6a` bytes).
    AI_SENSE_OBSERVATION_EMPTY @ 0x0025_c3e0: [fn(block: eax) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// The empty track block (`0xb4` bytes).
    AI_SENSE_TRACK_EMPTY @ 0x0025_c440: [fn(block: eax) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// Whether an actor looks at a reference's point.
    AI_SENSE_LOOK @ 0x0025_c9d0: [fn(reference: eax, flag: ebx, actor: stack 0, mode: stack 1, point: stack 2, view: stack 3, word: stack 4) -> eax ret 20]; "docs/engine/sim-ai/ai-boundary.md";
    /// Whether an actor takes notice of an object's point.
    AI_SENSE_OBJECT_POINT @ 0x0025_cb60: [fn(object: eax, kind: edx, actor: stack 0, view: stack 1, point: stack 2, location: stack 3, mode: stack 4) -> ax ret 20]; "docs/engine/sim-ai/ai-boundary.md";
    /// 3 when a reference's word `+0x1c` is 3, else 0.
    AI_SENSE_REFERENCE_LEVEL @ 0x0025_cca0: [fn(reference: ecx) -> eax ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// Tells an actor's unit of a reference by kind.
    AI_SENSE_REFERENCE_TELL @ 0x0025_d420: [fn(reference: ecx, kind: ebx, actor: stack 0) ret 4]; "docs/engine/sim-ai/ai-boundary.md";
    /// Whether a reference's prop counts.
    AI_SENSE_REFERENCE_COUNTS @ 0x0025_d610: [fn(reference: ecx) -> al ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// Whether a reference's track block's byte `+0x88` is clear.
    AI_SENSE_TRACK_CLEAR @ 0x0025_d970: [fn(reference: eax) -> al ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// A reference's track block's byte `+0x88`.
    AI_SENSE_TRACK_BYTE @ 0x0025_da00: [fn(reference: eax) -> al ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// Whether an actor takes notice of a point: 0 not, 2 within reach, 3 within reach and seen.
    AI_SENSE_POINT_NOTICE @ 0x0026_3ed0: [fn(actor: eax, point: ecx, view: edx, location: stack 0, kind: stack 1, mode: stack 2) -> ax ret 12]; "docs/engine/sim-ai/ai-boundary.md";
    /// The actor takes a firing set and the set counts one more taker.
    AI_SENSE_FIRING_SET_TAKE @ 0x0026_dbd0: [fn(actor: ecx, set: edx) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// The actor's firing position becomes a word and the set it held is let go.
    AI_SENSE_FIRING_POSITION_SET @ 0x0026_def0: [fn(actor: eax, word: edi) ret 0]; "docs/engine/sim-ai/ai-boundary.md";
    /// Evaluates one AI dialogue pattern against an event: the pattern's keys, cause and subject
    /// types, AI type names and spatial relation, then its speaker type's search; a match with a
    /// speaker appends a 20-byte candidate and counts it.
    AI_DIALOGUE_EVALUATE_PATTERN @ 0x0020_c440: [fn(pattern: edi, vocalizations: stack 0, subject: stack 1, cause: stack 2, parent: stack 3, ai: stack 4, hostility: stack 5, subject_actor_type: stack 6, cause_actor_type: stack 7, damage_type: stack 8, candidates: stack 9, count: stack 10) ret 44]; "docs/engine/sim-ai/ai-boundary.md";
    /// `game_tick`: the per-tick phases, then the tick count. Called once per
    /// simulated tick by `game_update_ticks`.
    GAME_TICK @ 0x0013_7fe0: [fn() ret 0]; "docs/retail/engine-map/README.md";
    /// Choose and reserve an available actor starting location.
    AI_CHOOSE_SQUAD_START @ 0x0020_39d0: [fn(squad: eax, available: stack 0, excluded: stack 1) -> eax ret 8]; "docs/games/h1-runtime/ai-control.md";
    /// Spawn an actor using the chosen starting location index.
    AI_SPAWN_AT_SQUAD_START @ 0x0020_3780: [fn(context: eax, start: ecx, squad: stack 0, flags: stack 1) -> eax ret 8]; "docs/games/h1-runtime/ai-control.md";
    AI_SQUADS_ALLOCATE @ 0x0020_0930: [fn() ret 0]; "docs/games/h1-runtime/ai-control.md";
    AI_SQUADS_INITIALIZE @ 0x0020_0b30: [fn() ret 0]; "docs/games/h1/ai/ai.md";
    /// The game-state allocator's `+0` (vtable `0x453498`): stdcall `(bytes)`, the block's
    /// bump cursor `[0x4e6084]` moved by the bytes rounded up to 4 and the size CRC fed.
    GAME_STATE_ALLOCATE @ 0x0012_4700: [fn(bytes: stack 0) -> eax ret 4]; "docs/engine/sim-ai/ai-pools.md";
    /// `data_initialize_contiguous`: EBX the count, EDX the element size, ECX the alignment,
    /// the stack the buffer, the name and the allocator (`ret 0xc`). An ABI override.
    DATUM_ARRAY_INITIALIZE_CONTIGUOUS @ 0x0016_b5f0: [fn(count: ebx, size: edx, alignment: ecx, buffer: stack 0, name: stack 1, allocator: stack 2) -> eax ret 12]; "docs/engine/sim-ai/ai-pools.md";
    /// The frame's local tick batch and its elapsed seconds output.
    GAME_UPDATE_TICKS @ 0x0013_7f70: [fn(ticks: eax, elapsed: ebx) ret 0]; "docs/games/h1-runtime/script-builtins.md";
    /// Per-frame gameplay updates after the local simulation batch.
    GAME_UPDATE_FRAME @ 0x0013_7ed0: [fn(elapsed: stack 0) ret 4]; "docs/games/h1-runtime/script-builtins.md";
    /// The shared HaloScript evaluator for discarded retail commands.
    OBJECT_FUNCTION_IMPORT @ 0x0010_8d90: [fn(object: stack 0, name: stack 1, value: ebx, active: edi) -> al ret 8]; "docs/games/h1-runtime/script-builtins.md";
    HS_UNIT_FLAG_SET @ 0x002a_3200: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    HS_UNIT_FLAG_GET @ 0x002a_3a10: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    HS_AI_LIST_FLAG_SET @ 0x002a_55f0: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    OBJECT_FUNCTION_VALUE @ 0x000b_ab40: [fn(object: stack 0, name: stack 1, value: stack 2) -> al ret 12]; "docs/games/h1-runtime/script-builtins.md";
    HS_SHORT_TO_LONG_EVALUATOR @ 0x002a_b760: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    /// The shared HaloScript evaluator for discarded retail commands.
    HS_UNUSED_EVALUATOR @ 0x002a_b130: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    HS_LOOK_ANY_DIRECTION @ 0x002a_9340: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    HS_MOVE_ANY_DIRECTION @ 0x002a_9370: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    HS_FALSE_EVALUATOR @ 0x002a_5d50: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    HS_CONSTANT_LONG_EVALUATOR @ 0x002a_c600: [fn(index: stack 0, thread: stack 1, first: stack 2) ret 12]; "docs/games/h1-runtime/script-builtins.md";
    /// Game activation after the scenario's cache is loaded: options in EAX,
    /// AL 1 once the map and its first BSP are in.
    GAME_ACTIVATE @ 0x0018_f000: [fn(options: eax) -> al ret 0]; "docs/apps/app/level-boot.md";
    CACHE_TAGS_LOAD @ 0x0012_28f0: [opaque], Optional; "docs/retail/engine-map/README.md";
    /// The first resource cache's flush: its pending completions run,
    /// its allocator emptied, every entry deleted (`engine::native_cache_flush`).
    CACHE_FLUSH @ 0x0012_d0a0: [fn() ret 0]; "docs/graphics/d3d-nv2a.md";
    /// The second resource cache's flush: its allocator emptied, every
    /// entry deleted.
    CACHE_FLUSH_SECOND @ 0x0012_e0c0: [fn() ret 0]; "docs/graphics/d3d-nv2a.md";
    /// The caches' unload of one owner's resources (the owner in EBX).
    CACHE_UNLOAD_OWNER @ 0x0012_e150: [fn(owner: ebx) ret 0]; "docs/graphics/d3d-nv2a.md";
    /// The four palette stages cleared and the scene's palette slots filled from its shaders' palettes (`engine::native_cache_flush`).
    SCENE_PALETTES_RESET @ 0x0001_5b70: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// Palette slot `index` recorded as bound to `stage`, once per change.
    PALETTE_BIND @ 0x0001_5c90: [fn(index: esi, stage: edi) ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// Whether the first cache's entry for a handle is still in use (`al`).
    CACHE_ENTRY_BLOCKED @ 0x0012_d1a0: [fn(handle: stack 0) -> al ret 4]; "docs/engine/render-bridge/guest-entries.md";
    /// The first cache's entry for a handle released once nothing uses it, then deleted.
    CACHE_ENTRY_RELEASE @ 0x0012_d200: [fn(handle: stack 0) ret 4]; "docs/engine/render-bridge/guest-entries.md";
    /// Whether any resource of the list in `esi` is still in use (`al`).
    RESOURCE_LIST_BUSY @ 0x0022_3d80: [fn(this: esi, base: stack 0) -> al ret 4]; "docs/engine/render-bridge/guest-entries.md";
    /// Every resource of the list in `esi` waited for (`eax` the base).
    RESOURCE_LIST_BLOCK @ 0x0022_3e00: [fn(base: eax, this: esi) ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// Decal dispose (lifecycle slot 37): the vertex pool's stream `[0x509444]`
    /// released, the record array `[0x4ea950]` cleared, the pool's record
    /// `[0x509448]` freed through its heap (`engine::native_cache_flush`).
    TARGET_HOLD_RELEASE @ 0x0017_d2a0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A target cache slot's resources waited out and its fields cleared.
    TARGET_SLOT_FREE @ 0x0001_db90: [fn(unused: stack 0, slot: stack 1) -> eax ret 8]; "docs/engine/render-bridge/guest-entries.md";
    /// The resource `0x1cfb0` returns, locked with `0x3fdbc0` (no wait for the GPU first): the locked bits (`flags` is their slot) returned, and the lock's fifth argument stored through `out`; 0 when `0x1cfb0` names none.
    RESOURCE_LOCK @ 0x0001_d5e0: [fn(flags: stack 0, out: stack 1) -> eax ret 8]; "docs/engine/render-bridge/guest-entries.md";
    /// Reserve the physical arena the tag cache loads into and set its
    /// cursors (once, at startup); the `tag-arena` feature grows it.
    PHYSICAL_ARENA_INITIALIZE @ 0x0012_b400: [opaque]; "docs/formats/map/map-format.md";
    /// XAPI `XPhysicalAlloc`: MmAllocateContiguousMemoryEx over
    /// `[address, address + size)`, or anywhere for address -1.
    XPHYSICAL_ALLOC @ 0x002d_156a: [fn(size: stack 0, address: stack 1, alignment: stack 2, protect: stack 3) -> eax ret 16]; "docs/formats/map/map-format.md";
    CACHE_BSP_FIXUP @ 0x0012_2b40: [opaque], Optional; "docs/retail/engine-map/README.md";
    TAG_LOOKUP @ 0x0012_2c10: [opaque], Optional; "docs/hooking/guest-layout/tag_get_checked.md";
    OBJECTS_PRE_PHYSICS @ 0x000b_6f10: [opaque], Optional; "docs/retail/engine-map/README.md";
    WORLD_PHYSICS @ 0x001c_3d30: [opaque], Optional; "docs/retail/engine-map/README.md";
    OBJECTS_POST_PHYSICS @ 0x000b_7060: [opaque], Optional; "docs/retail/engine-map/README.md";
    FIRST_PERSON_POSE_UPDATE @ 0x0016_760c: [opaque], Hot; "docs/live/sim-bench/sim-budget.md";
    FIRST_PERSON_FILTER_UPDATE @ 0x0016_6d75: [opaque], Hot; "docs/live/sim-bench/sim-budget.md";
    LIGHT_RECORD_UPDATE @ 0x000c_0c80: [fn(light: stack 0) ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    /// The welding agents' process call, a structural port
    /// (`engine::sim_physics::weld`, docs/engine/sim-havok/havok-collide.md, "The weld pass").
    HAVOK_WELD_CONTACTS @ 0x002f_a2f0: [fn(agent: ecx, a: stack 0, b: stack 1, input: stack 2, out: stack 3) ret 16], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_SOLVER @ 0x0031_c940: [opaque], Hot; "docs/live/sim-bench/sim-budget.md";
    /// The physics checkpoint bracket: takes every object's body out of the
    /// world and steps it once, for a save, a revert or a rebuild. An async
    /// entry (`engine::havok_bracket`); the step wrapper `0x311100` and the
    /// collide phase `0x30fcb0` it replaces have no hooks and are pruned.
    HAVOK_CHECKPOINT_BRACKET @ 0x001c_2b10: [fn() ret 0]; "docs/engine/sim-havok/havok-step.md";
    /// Halo's island deactivation pass after a rebuild: every island whose
    /// entities all belong to marked objects is deactivated. An async entry
    /// (`engine::havok_rebuild`); the deactivation `0x0030cc60` it called
    /// is the shell's, so the lifted function is pruned.
    HAVOK_ISLAND_REBUILD @ 0x001c_50c0: [fn() ret 0]; "docs/engine/sim-havok/havok-step.md";
    /// Halo's registration of every Havok agent group on the collision
    /// dispatcher, once at world build (`engine::sim_physics::havok_registration`,
    /// an async entry). The functions it stores stay lifted.
    HAVOK_AGENT_REGISTRATION @ 0x001c_3a40: [fn(table: esi) ret 0]; "docs/engine/engine/world-teardown.md";
    /// The BV-tree agent's reversed process call (`vt[+0x10]` of
    /// `0x412adc` and `0x412b28`): the direct call `0x2ea410` with A and B
    /// swapped, then the appended normals sign-flipped. An async entry
    /// (`engine::havok_level_agents::reversed`).
    HAVOK_TREE_REVERSED @ 0x002e_b990: [fn(this: ecx, a: stack 0, b: stack 1, input: stack 2, collector: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-level-agents.md";
    /// The welding agent's reversed process call (`0x412f7c`), over
    /// `0x2fa2f0`. The same body.
    HAVOK_WELD_REVERSED @ 0x002f_aa60: [fn(this: ecx, a: stack 0, b: stack 1, input: stack 2, collector: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-level-agents.md";
    /// The sphere welding agent's reversed process call (`0x412fd0`), over
    /// `0x2fb150`. The same body.
    HAVOK_SPHERE_WELD_REVERSED @ 0x002f_b910: [fn(this: ecx, a: stack 0, b: stack 1, input: stack 2, collector: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-level-agents.md";
    /// The BV-tree and sphere welding agents' child-list update: the
    /// tree queried with A's AABB, one child agent kept per overlapping
    /// key. An async entry (`engine::havok_level_agents::children`).
    HAVOK_TREE_CHILDREN @ 0x002e_96a0: [fn(this: ecx, a: stack 0, b: stack 1, input: stack 2, create: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-level-agents.md";
    /// The BV-tree agent's process call (`vt[+0x10]` of `0x412a98` and
    /// `0x412b08`): the child-list update, then each child's shape and
    /// agent. An async entry (`engine::havok_level_agents::tree`); the pair
    /// pass runs it inline.
    HAVOK_TREE_PROCESS @ 0x002e_a410: [fn(this: ecx, a: stack 0, b: stack 1, input: stack 2, collector: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-level-agents.md";
    /// The sphere welding agent's process call (`vt[+0x10]` of `0x412fb0`):
    /// the child-list update, one candidate per sphere-against-polygon child,
    /// ordered and culled, then the points and their contact ids. An async
    /// entry (`engine::havok_level_agents::sphere_weld`).
    HAVOK_SPHERE_WELD_PROCESS @ 0x002f_b150: [fn(this: ecx, a: stack 0, b: stack 1, input: stack 2, collector: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-level-agents.md";
    /// The physics component array (`[0x51e9b8]`, `0xa0` bytes, 512 in
    /// retail) from the system allocator `[0x468758]`, called by the
    /// physics initialiser `0x1c25a0` (`sim_objects::physics_components`).
    PHYSICS_COMPONENTS_INITIALIZE @ 0x001c_ec30: [fn() ret 0]; "docs/engine/sim-havok/havok-runtime.md";
    /// The Havok heap's reservation (`0x106470` bytes in retail), its base
    /// at `[0x479888]`, called by `0x1c25a0` after the component array
    /// (`sim_bridge::sim_physics_components`).
    HAVOK_HEAP_RESERVE @ 0x0014_6b30: [fn() -> eax ret 0]; "docs/engine/sim-havok/havok-step.md";
    /// `VirtualAlloc` over `NtAllocateVirtualMemory`: the block or 0.
    VIRTUAL_ALLOC @ 0x0033_12cc: [fn(addr: stack 0, size: stack 1, kind: stack 2, protect: stack 3) -> eax ret 16]; "docs/engine/sim-havok/havok-step.md";
    /// Wake every body of a physics component (`0x30bc60` on each body
    /// row), so a sleeping island re-collides. Retail pairs it with
    /// `OBJECT_WAKE` in the wake at `0x1ed340`.
    HAVOK_COMPONENT_WAKE @ 0x001d_1c60: [fn(component: esi) ret 0], Hot; "docs/engine/sim-havok/havok-structure.md";
    /// The collide phase's world passes: the pending merges, the entity
    /// and constraint removals, the island and step listener walks
    /// (docs/engine/sim-havok/havok-collide.md).
    HAVOK_PENDING_MERGES @ 0x0030_f6b0: [fn(world: ecx) ret 0], Hot; "docs/engine/sim-havok/havok-collide.md";
    /// Halo's contact listener: thiscall on the listener, the contact
    /// event on the stack; returns at once when the event's `+0x20` is 1.
    HAVOK_CONTACT_LISTENER @ 0x0027_7a00: [fn(listener: ecx, event: stack 0) ret 4], Hot; "docs/engine/sim-havok/havok-runtime.md";
    HAVOK_ENTITY_REMOVALS @ 0x0030_fc30: [fn(world: ecx) ret 0], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_CONSTRAINT_REMOVALS @ 0x0030_cda0: [fn(world: ecx) ret 0], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_ISLAND_INTEGRATE @ 0x0031_6a20: [fn(island: ecx, input: stack 0) ret 4], Hot; "docs/engine/sim-havok/sim-rewrite-havok.md";
    /// The structure polygon builder every child-shape getter of the
    /// structure's containers calls (docs/engine/sim-havok/havok-structure.md).
    /// The level collection's child-shape getter (vtable `0x004560f8` slot
    /// `+0x34`): the child for a key in the caller's buffer
    /// (docs/engine/sim-havok/havok-structure.md). A type 6 key is a live
    /// hull face's.
    HAVOK_LEVEL_CHILD @ 0x001e_f950: [fn(this: ecx, key: stack 0, buffer: stack 1) -> eax ret 8], Hot; "docs/engine/sim-havok/havok-structure.md";
    /// The lighting's structure hit: the lightmap triangle under a structure
    /// or instance hit of the collision record. Called by the decal builder's
    /// vertex shade (`0x000d47d0`, return `0x000d4808`) and the object
    /// lighting ray (`0x0014af40`, return `0x0014b212`). A live hull's hit
    /// (a structure hit with no leaf run) resolves nothing
    /// (docs/engine/sim-collision/collision-queries.md, "Extra hulls").
    LIGHTING_STRUCTURE_HIT @ 0x0014_ac60: [fn(record: stack 0, hit: stack 1) -> al ret 8], Hot; "docs/engine/sim-collision/collision-queries.md";
    /// The level shape's key filter pass: every key of the array run through
    /// the filter `0x001ef3e0`, the ones it rejects removed. Called by the
    /// box query `0x001eea50` (return `0x001eea78`) and the oriented query
    /// `0x001ee820` (return `0x001ee852`). With a live hull face the pass
    /// also appends the face keys the query box meets
    /// (docs/engine/sim-havok/havok-structure.md).
    HAVOK_LEVEL_KEYS @ 0x001e_ece0: [fn(array: esi, shape: stack 0) ret 4], Hot; "docs/engine/sim-havok/havok-structure.md";
    /// The pane break: pane `breakable` of instance `instance` (`-1` the
    /// structure) takes `packet`'s damage, the seed surface naming its
    /// material; a break clears the pane's bit of the glass mask
    /// `[0x4ed280]`, floods its surfaces with shards (`0x00184440`) and
    /// tells peers. Called by the projectile (`0xfb2b9`), melee
    /// (`0xcfe25`), area damage (`0x184397`) and Havok contacts
    /// (`0x1da4f5`). Typed in Rust (`sim_bridge::sim_glass`), the shatter
    /// with it; on a wide map both read the wide BSP
    /// (docs/engine/wide-geometry.md, "Glass").
    PANE_BREAK @ 0x0018_4060: [fn(instance: eax, breakable: stack 0, packet: stack 1, seed: stack 2) ret 12], Optional; "docs/engine/wide-geometry.md";
    /// Area damage on glass: each pane the packet's sphere (centre
    /// `packet + 0x30`, the damage tag's radius) meets, by the structure's
    /// second collision shape `[0x4f55b0]` and its key rows, takes the pane
    /// break. Called by the area damage applier after its objects. Typed in
    /// Rust (`sim_bridge::sim_glass`); on a wide map, which has no such
    /// shape, the panes are found on the wide BSPs
    /// (docs/engine/wide-geometry.md, "Glass").
    PANE_AREA @ 0x0018_4250: [fn(packet: stack 0) ret 4], Optional; "docs/engine/wide-geometry.md";
    /// The panes' sync numbering: at game start (`0x6af30`) and from
    /// `0x183ee0`, numbers each breakable pane of the structure and of each
    /// cluster's instances into groups of 32 for peers. Typed in Rust
    /// (`sim_bridge::sim_glass::numbers`); on a wide map the surfaces are
    /// the wide BSPs' (docs/engine/wide-geometry.md, "Glass").
    PANE_NUMBERS @ 0x0018_5630: [fn() ret 0], Optional; "docs/engine/wide-geometry.md";
    HAVOK_STRUCTURE_POLYGON @ 0x001e_dd00: [fn(shape: ecx, transform: edi, bsp: stack 0, flag: stack 1, owner: stack 2, surface: stack 3, tail: stack 4) -> eax ret 20], Hot; "docs/engine/sim-havok/havok-structure.md";
    /// The convex agent's process call, which the convex agent
    /// `0x00412c48` and the biped wrapper's agent call
    /// (docs/engine/sim-havok/havok-convex.md).
    HAVOK_CONVEX_PROCESS @ 0x002e_eb40: [fn(agent: ecx, a: stack 0, b: stack 1, input: stack 2, output: stack 3) ret 16], Hot; "docs/engine/sim-havok/havok-convex.md";
    /// The convex agents' closest-feature query (docs/engine/sim-havok/havok-convex.md).
    /// The convex agents' add-point call, cdecl (docs/engine/sim-havok/havok-convex.md).
    HAVOK_ADD_POINT @ 0x0030_2c70: [fn(a: stack 0, b: stack 1, input: stack 2, point: stack 3, manager: stack 4, slots: stack 5, count: stack 6) -> eax ret 0], Hot; "docs/engine/sim-havok/havok-convex.md";
    /// The contact manager's add (vtable `0x00415074` slot 1), which the
    /// add-point call makes for a new slot (docs/engine/sim-havok/havok-convex.md).
    HAVOK_CONTACT_COMMIT @ 0x0031_8c10: [fn(manager: ecx, a: stack 0, b: stack 1, input: stack 2, contact: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-convex.md";
    /// The world's contact listener walk, cdecl (docs/engine/sim-havok/havok-convex.md).
    HAVOK_CONTACT_WALK @ 0x0031_8320: [fn(world: stack 0, event: stack 1) ret 0], Hot; "docs/engine/sim-havok/havok-convex.md";
    HAVOK_CLOSEST_QUERY @ 0x0030_48a0: [fn(state: ecx, a: stack 0, b: stack 1, transform: stack 2, cache: stack 3, out: stack 4) -> eax ret 20], Hot; "docs/engine/sim-havok/havok-convex.md";
    HAVOK_DEACTIVATION_TEST @ 0x0031_6b30: [fn(island: ecx, out: stack 0, step: stack 1) -> eax ret 8], Hot; "docs/engine/sim-havok/havok-integrate.md";
    /// The island solve, cdecl (docs/engine/sim-havok/havok-step.md, "The island solve").
    HAVOK_ISLAND_SOLVE @ 0x0031_c100: [fn(step: stack 0, info: stack 1, pairs: stack 2, gravity: stack 3, island: stack 4, entities: stack 5, entity_count: stack 6, constraints: stack 7, constraint_count: stack 8) -> eax ret 0], Hot; "docs/engine/sim-havok/havok-step.md";
    /// The memory system's virtuals (vtable `0x004576a4`, docs/engine/sim-havok/havok-step.md,
    /// "Allocator"): the directory pool's allocate and free, and the LIFO
    /// push and pop on any pool's descriptor.
    HAVOK_ALLOC @ 0x0022_c300: [fn(pool: ecx, size: stack 0, tag: stack 1) -> eax ret 8], Hot; "docs/engine/sim-havok/havok-step.md";
    HAVOK_FREE @ 0x0022_c320: [fn(pool: ecx, block: stack 0, size: stack 1, tag: stack 2) ret 12], Hot; "docs/engine/sim-havok/havok-step.md";
    /// The class pool's allocate (vtable `0x00457620` slot `+0x10`): a
    /// typed entry at the heap's page limit
    /// (`sim_bridge::sim_havok_heap`; havok-step.md, "Page limit").
    HAVOK_CLASS_ALLOC @ 0x0022_c830: [fn(pool: ecx, size: stack 0, tag: stack 1) -> eax ret 8], Hot; "docs/engine/sim-havok/havok-step.md";
    /// The dispatcher's free (vtable `0x0045378c`): routes a block by
    /// address to its pool's free, `vt[+0x14]` (`sim_bridge::sim_havok_heap`).
    HAVOK_DISPATCH_FREE @ 0x0014_7320: [fn(dispatcher: ecx, block: stack 0, size: stack 1, tag: stack 2) -> eax ret 12], Hot; "docs/engine/sim-havok/havok-step.md";
    /// The dispatcher's free of a block with its size in a header (vtable
    /// `0x0045378c` slot `+4`): routes by address to its pool's `vt[+4]`.
    HAVOK_DISPATCH_FREE_HEADED @ 0x0014_7160: [fn(dispatcher: ecx, block: stack 0) -> eax ret 4], Hot; "docs/engine/sim-havok/havok-step.md";
    /// The dispatcher's free of an aligned block (vtable `0x0045378c` slot
    /// `+0xc`): routes by address to its pool's `vt[+0xc]`.
    HAVOK_DISPATCH_FREE_ALIGNED @ 0x0014_7240: [fn(dispatcher: ecx, block: stack 0) -> eax ret 4], Hot; "docs/engine/sim-havok/havok-step.md";
    /// The physics memory pressure level, 0 to 3 (`engine::havok_pressure::level`).
    HAVOK_PRESSURE_LEVEL @ 0x0014_6fd0: [fn() -> eax ret 0]; "docs/engine/sim-havok/havok-step.md";
    /// The class pool's report (`0x1c4590`'s level 3 report): sizes, counts
    /// and usage at the heap's limit (`sim_bridge::sim_havok_heap`).
    HAVOK_CLASS_REPORT @ 0x0022_cb00: [fn(pool: eax, report: edx) -> eax ret 0]; "docs/engine/sim-havok/havok-step.md";
    /// The overflow pool, built on first use (`[0x004798a0]`).
    HAVOK_OVERFLOW_POOL @ 0x0014_6e30: [fn() -> eax ret 0]; "docs/engine/sim-havok/havok-step.md";
    HAVOK_LIFO_ALLOC @ 0x002d_7020: [fn(pool: ecx, request: stack 0) -> eax ret 4], Hot; "docs/engine/sim-havok/havok-step.md";
    HAVOK_LIFO_FREE @ 0x002d_7090: [fn(pool: ecx, block: stack 0, request: stack 1) ret 8], Hot; "docs/engine/sim-havok/havok-step.md";
    /// The weld pass's leaves, Rust kernels with typed entries
    /// (`engine::sim_physics::weld_leaves`, docs/engine/sim-havok/havok-collide.md,
    /// "The weld pass"): a 3x3 rotation of a vector by a matrix's three
    /// columns, the candidate record copy, the candidate array's setup,
    /// release and push, the weld test and the weld.
    HAVOK_ROTATE @ 0x002d_a730: [fn(out: ecx, matrix: stack 0, vector: stack 1) -> eax ret 8], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_WELD_TEST @ 0x002f_97e0: [fn(out: stack 0, query: stack 1, candidate: stack 2, tolerances: stack 3) -> eax ret 16], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_WELD_ASSIGN @ 0x002f_9b40: [fn(dst: ecx, src: stack 0) -> eax ret 4], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_WELD_ARRAY_NEW @ 0x002f_9c10: [fn(array: ecx, capacity: stack 0) -> eax ret 4], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_WELD_ARRAY_FREE @ 0x002f_9ca0: [fn(array: ecx) ret 0], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_WELD_PUSH @ 0x002f_9e80: [fn(array: ecx) -> eax ret 0], Hot; "docs/engine/sim-havok/havok-collide.md";
    HAVOK_WELD @ 0x002f_a0d0: [fn(agent: ecx, query: stack 0, array: stack 1, from: stack 2, count: stack 3, tolerances: stack 4) -> eax ret 20], Hot; "docs/engine/sim-havok/havok-collide.md";
    /// The world broadphase's batch update, the sweep's virtual at slot
    /// `+0x14` of the broadphase behind `W+0xc4`.
    HAVOK_BROADPHASE_BATCH @ 0x002e_0350: [opaque], Hot; "docs/engine/sim-havok/sim-rewrite-havok.md";
    /// The two unconstrained-motion methods types 4 and 5 share: the pose,
    /// vtable slot `+0x04` (step; `ret 4`), and the forces, slot `+0x08`
    /// (step, gravity; `ret 8`).
    HAVOK_MOTION_POSE @ 0x0031_b060: [opaque], Hot; "docs/engine/sim-havok/sim-rewrite-havok.md";
    HAVOK_MOTION_FORCES @ 0x0031_b1c0: [opaque], Hot; "docs/engine/sim-havok/sim-rewrite-havok.md";
    OBJECT_SPATIAL_VISIT @ 0x000b_b050: [fn(lists: stack 0, types: stack 1, location: stack 2, center: stack 3, radius: stack 4, out: stack 5, capacity: stack 6) ret 28], Hot; "docs/live/sim-bench/sim-budget.md";
    OBSERVER_RESULT @ 0x0017_1d90: [fn(observer: esi) ret 0], Hot; "docs/live/sim-bench/sim-budget.md";
    OBJECT_SPATIAL_PORTAL @ 0x0014_a370: [fn(portal: eax, center: ecx, bsp: edx, radius: stack 0) -> al ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    OBJECT_CHANGE_COLORS @ 0x000b_e8e0: [fn(object: stack 0) -> al ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    OBJECT_PRE_UPDATE @ 0x000b_c470: [fn(object: stack 0) -> al ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    OBJECT_POST_UPDATE @ 0x000b_c820: [fn(object: stack 0) ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    /// Per-object node matrices: orientation block, root transform, skeleton walk.
    OBJECT_NODE_MATRICES @ 0x000b_d090: [fn(object: stack 0) ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    UNIT_AIM_UPDATE @ 0x000c_7840: [opaque], Hot; "docs/live/sim-bench/sim-budget.md";
    UNIT_UPDATE @ 0x000c_6b30: [fn(unit: stack 0) -> al ret 4], Hot; "docs/live/sim-bench/sim-budget.md";
    OBJECTS_FINALIZE @ 0x000b_7150: [opaque], Optional; "docs/retail/engine-map/README.md";
    /// Type update dispatch: slot `+40` of every ancestry level; `al` is the OR of the results.
    OBJECT_TYPE_UPDATE @ 0x0010_8c60: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Type post-physics dispatch: slot `+44` of every ancestry level.
    OBJECT_TYPE_POST_UPDATE @ 0x0010_8cd0: [fn(object: edi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Type pose dispatch: slot `+6c` of every ancestry level.
    OBJECT_TYPE_POSE @ 0x0010_9050: [fn(object: ebx, a: stack 0, b: stack 1, c: stack 2) ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// Type after-root dispatch: slot `+70`, called with the root node matrix.
    OBJECT_TYPE_AFTER_ROOT @ 0x0010_90d0: [fn(object: ebx, matrix: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Unit after-root: slot `+70` of `unit`; composes the matrix with the parent's root node matrix.
    UNIT_AFTER_ROOT @ 0x0011_2dc0: [fn(object: stack 0, matrix: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Scenery after-root: slot `+70` of `scen`; composes the matrix with the parent's root node matrix.
    SCENERY_AFTER_ROOT @ 0x0010_a390: [fn(object: stack 0, matrix: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Set AWAKE on an object and its parent chain.
    OBJECT_WAKE @ 0x000b_7360: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The root ancestor of an object.
    OBJECT_ROOT @ 0x000b_af80: [fn(object: ecx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Wake an object (its root ancestor) for the post-physics walk.
    OBJECT_WAKE_FOR_POST @ 0x000b_ba20: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Wake the bipeds, vehicles and creatures in an object's subtree.
    OBJECT_WAKE_CHILDREN @ 0x000b_c7b0: [fn(object: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The node matrix record of an object's model: `+116` of its render model plus `0x34` per node.
    OBJECT_NODE_MATRIX @ 0x000b_8bd0: [fn(object: eax, node: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the object's render model names an animation graph (`+12a` not none).
    OBJECT_HAS_ANIMATION @ 0x000b_f5a0: [fn(object: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the object is attached to something (`+b3` nonzero on its body).
    OBJECT_ATTACHED @ 0x000b_fc90: [fn(object: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The body of a live object whose type bit is set in `types`, else 0 (the handle none, out of range or stale).
    OBJECT_GET_TYPED @ 0x000b_adc0: [fn(object: eax, types: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether all eight words of a node mask are zero.
    NODE_MASK_EMPTY @ 0x000b_ff10: [fn(mask: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Invert a node mask (eight words; the last keeps its low byte).
    NODE_MASK_INVERT @ 0x000b_fe80: [fn(mask: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Clear a node mask's words and bits past `count` bits; the mask is in `esi`.
    NODE_MASK_TRIM @ 0x000b_fed0: [fn(count: eax, mask: esi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Set or clear one bit of a node mask word (`cl` the bit, `dl` set or clear).
    NODE_MASK_SET @ 0x000b_fe20: [fn(word: eax, bit: ecx, on: edx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether an animation record is set: dword `+68`, dword `+0` and word `+6` are all not none.
    ANIMATION_VALID @ 0x000b_6780: [fn(record: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Wake what an early mover's sphere touches.
    OBJECT_EARLY_MOVER_WAKE @ 0x0010_9580: [fn(mover: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    // The walks' callouts in Rust (docs/engine/sim-objects/object-update-entries.md, "Walk callouts").
    /// The type new dispatch: each ancestry slot `+2c` of the object's descriptor, `(object, a, b)`, the AND of the results.
    OBJECT_TYPE_NEW @ 0x0010_8a90: [fn(object: ebx, a: stack 0, b: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Delete an object and its children: `OBJECT_DELETE`, the eight delete callbacks at `468664`, then each child.
    OBJECT_DELETE_TREE @ 0x000b_83b0: [fn(object: stack 0, top: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Free a deleted object and its children: detach, unlink, the subsystems' frees, then the datum.
    OBJECT_FREE_TREE @ 0x000b_8460: [fn(object: stack 0, top: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Detach an object from its parent: cut it from the parent's child list (`be650`), clear header flag bit 7, parent `+14` and byte `+18`.
    OBJECT_DETACH @ 0x000b_9890: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Deactivate an object (header flag bit 0); for a biped, vehicle, machine, crate or creature it removes the Havok body. The free tree's second call with `top`.
    OBJECT_DEACTIVATE @ 0x000b_7300: [fn(object: edx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Keep a biped or vehicle child of an object the delete tree deletes in network mode 4: the child has an owner (`+d4`) and is attached (`+14`).
    OBJECT_DELETE_KEEP_UNIT @ 0x000c_c590: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Free an object's body from the object memory pool and delete its datum.
    OBJECT_BODY_FREE @ 0x000b_c300: [fn(object: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Allocate an object's datum and its zeroed body from the object memory pool; the handle, or none when either is full.
    OBJECT_BODY_ALLOC @ 0x000b_c280: [fn(size: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Compact the object memory pool: slide each block down in address order, rewriting each owner's body pointer.
    OBJECT_POOL_COMPACT @ 0x0018_e470: [fn(pool: edi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapons' deferred fire: each weapon with body `+16c` bit 0 through `fd980`.
    WEAPONS_DEFERRED_FIRE @ 0x000f_d910: [fn() ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Object memory collection, finalize's tail.
    OBJECTS_COLLECT @ 0x000b_f380: [fn() ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The early-mover record of list index `index` for `mover`.
    OBJECT_EARLY_MOVER_RECORD @ 0x0010_9660: [fn(index: ecx, mover: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Apply a pending replicated transform (body `+d8` bit 0).
    OBJECT_REPLICATED_TRANSFORM @ 0x000a_9570: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 3 of docs/engine/sim-objects/sim-rewrite-objects.md: function values and change colours.
    /// Evaluate one function export of an object's definition.
    OBJECT_FUNCTION_EVALUATE @ 0x000b_a8c0: [fn(record: eax, object: stack 0, value: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// A function value's scripted override (body `+c0` bit 9): the script
    /// variable table's answer for `name`, stored at `value`.
    OBJECT_FUNCTION_OVERRIDE @ 0x0010_aac0: [fn(object: ebx, name: stack 0, value: stack 1, out: stack 2) -> al ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// A tag function's value at `input`, then its output range.
    TAG_FUNCTION_SOURCE @ 0x0013_bb90: [fn(function: eax, input: stack 0, range: stack 1) -> xmm0 ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// The colour between the RGBs at `a` and `b` at `weight`, stored at `out`.
    COLOR_INTERPOLATE @ 0x0013_1c20: [fn(function: eax, a: ecx, b: esi, out: edi, weight: xmm5) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The `unit` level's function import (slot `+4c`).
    UNIT_FUNCTION_IMPORT @ 0x000c_6b90: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// A unit import helper: a fraction from the unit's body `+334`/`+338`.
    UNIT_IMPORT_FRACTION @ 0x000d_1210: [fn(unit: eax) -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A unit import helper: a value from the unit's animation state.
    UNIT_IMPORT_ANIMATION @ 0x000d_1410: [fn(unit: eax) -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The `bipd` level's function import (slot `+4c`).
    BIPED_FUNCTION_IMPORT @ 0x000d_e3b0: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// The base import's angle wrap: `angle - reference`, folded by a turn (`[547634]`, `[547638]`).
    OBJECT_IMPORT_ANGLE_WRAP @ 0x000b_ff60: [fn(angle: xmm0, reference: stack 0) -> xmm0 ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// A base import fraction from the world's tick count `[[4de2f4]+14]` and the time globals.
    OBJECT_IMPORT_WORLD_FRACTION @ 0x000b_ca70: [fn() -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A base import value from `139090`'s case 1 to 4.
    OBJECT_IMPORT_CLOCK_CASE @ 0x000b_cbb0: [fn() -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The base import's clock hour (`139030`'s, 1 to 24 mod 12) as a fraction.
    OBJECT_IMPORT_CLOCK_HOUR @ 0x000b_cad0: [fn() -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The base import's clock minute (0 to 59) as a fraction.
    OBJECT_IMPORT_CLOCK_MINUTE @ 0x000b_cb10: [fn() -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The base import's clock second (0 to 59) as a fraction.
    OBJECT_IMPORT_CLOCK_SECOND @ 0x000b_cb60: [fn() -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A base import fraction of the time since `[[5107e8]+4]`, through the curve `17ca10`.
    OBJECT_IMPORT_TIMED_CURVE @ 0x000c_18e0: [fn() -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The base import's component names: a byte of the body's `+24`..`+26` as a value, `al` 1 when answered.
    OBJECT_IMPORT_COMPONENT @ 0x000b_c970: [fn(name: eax, object: ecx, value: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// A player's scale for the base import's shield name, by game type and the player's `+c1`.
    PLAYER_IMPORT_SHIELD_SCALE @ 0x0015_88b0: [fn(player: ecx, kind: stack 0) -> xmm0 ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The animation record's ratio for the unit import `d1410`: its `+1c` over the animation's frame count.
    UNIT_IMPORT_ANIMATION_RATIO @ 0x001c_6e30: [fn(record: esi) -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The `vehi` level's function import (slot `+4c`).
    VEHICLE_FUNCTION_IMPORT @ 0x000f_6d10: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// A vehicle import helper: 0 while body `+384` is zero; else 1 when that count of ticks is under `[45dbbc]` seconds or body `+148` bit 1 is set.
    VEHICLE_IMPORT_HOLD @ 0x000f_5d70: [fn(vehicle: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the unit's state `state` is set: 0 or 1.
    UNIT_STATE_TEST @ 0x000e_6fe0: [fn(unit: eax, state: ecx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The vehicle import's ratio: `x / y` when `|y|` is above `[45dc70]`, else zero. Leaves `eax`, `ecx` and `xmm1`..`xmm3`.
    VEHICLE_IMPORT_RATIO @ 0x000f_78b0: [fn(x: stack 0, y: stack 1) -> xmm0 ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// A limit of the object's definition by index (0 `|+1f4|`, 2 the larger of `|+1f4|` and `|+1f8|`, ...: a jump table).
    VEHICLE_IMPORT_LIMIT @ 0x000f_78e0: [fn(object: eax, index: stack 0) -> xmm0 ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// A bit of the flag word at `word` (the vehicle import asks bit 7 of body `+348`).
    VEHICLE_IMPORT_FLAG @ 0x000f_8070: [fn(bit: ecx, word: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The part of the vector at `vector` across the unit vector at `axis` (`vector - axis * (vector . axis)`), written to `out`.
    VECTOR_ACROSS_AXIS @ 0x0011_d580: [fn(out: esi, vector: edx, axis: ecx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The `weap` level's function import (slot `+4c`).
    WEAPON_FUNCTION_IMPORT @ 0x000f_f5f0: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// The `proj` level's function import (slot `+4c`).
    PROJECTILE_FUNCTION_IMPORT @ 0x000f_be70: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// The `devi` level's function import (slot `+4c`).
    DEVICE_FUNCTION_IMPORT @ 0x0010_6d70: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// The `mach` and `bloc` levels' function import (slot `+4c`).
    MACHINE_FUNCTION_IMPORT @ 0x0011_bd60: [fn(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    AI_UPDATE @ 0x001c_83c0: [opaque], Optional; "docs/retail/engine-map/README.md";
    /// Queue one replication event in a distributed game (world mode 4 or
    /// 5; a no-op otherwise): the event type, the number of entities it
    /// refers to, their object handles, the payload's size and bytes, and
    /// a context word. A sixth register argument (EAX) is not read here.
    SIM_EVENT_GENERATE @ 0x000b_5a70: [fn(kind: stack 0, references: stack 1, objects: stack 2, size: stack 3, payload: stack 4, context: stack 5) ret 24], Optional; "docs/live/actor-net/notes/ai-networking.md";
    /// Populate the simulation registry and return the two occupied counts.
    SIM_REGISTER_REPLICATION_TYPES @ 0x0008_2240: [fn(registry: eax, event_count: ecx, entity_count: stack 0) ret 4], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Choose an entity type for an object's loaded definition tag.
    SIM_OBJECT_ENTITY_TYPE @ 0x000b_5990: [fn(definition: eax, root: edx) -> eax ret 0], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Enroll a host object and bind its new entity to it.
    SIM_ENROLL_OBJECT @ 0x000a_7870: [fn(object: stack 0) ret 4], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Collect and distribute the entity database's pending dirty masks.
    SIM_ENTITY_COLLECT_UPDATES @ 0x0008_a090: [fn(database: stack 0) ret 4], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Compute an entity creation's priority and payload size for a view.
    SIM_ENTITY_CREATION_RELEVANCE @ 0x0008_a460: [fn(database: ecx, entity: stack 0, mask: stack 1, view: stack 2, priority: stack 3, bits: stack 4) ret 20], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Compute update priority with optional distance and period outputs.
    SIM_ENTITY_UPDATE_RELEVANCE @ 0x000a_bac0: [fn(distance: eax, record: stack 0, context: stack 1, period: stack 2) -> xmm0 ret 12], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Append one entity update operation to a peer view's replication batch.
    SIM_VIEW_WRITE_ENTITY_UPDATE @ 0x0009_89f0: [fn(stream: eax, slot: ecx, view: stack 0, context: stack 1, reserve: stack 2) -> al ret 12], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// The object entity adapter that creates and binds a local replica.
    SIM_OBJECT_CREATE_REPLICA @ 0x000a_5a60: [fn(definition: ecx, record: stack 0, creation_size: stack 1, creation: stack 2, mask: stack 3, state_size: stack 4, state: stack 5) -> al ret 24], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Initialize an object placement record from a local definition datum.
    CREATURE_PROBE_PLACEMENT_NEW @ 0x000b_7930: [fn(placement: esi, definition: stack 0, owner: stack 1, source: stack 2) ret 12], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Allocate and place an object from a placement record.
    CREATURE_PROBE_OBJECT_NEW @ 0x000b_7b40: [fn(placement: stack 0) -> eax ret 4], Optional; "docs/live/actor-net/notes/creature-entity.md";
    // Object creation's callees (docs/engine/sim-bridge/object-callouts.md, "Object creation").
    /// The placement's fixup before creation, when its `+18` bit 4 is clear.
    OBJECT_PLACEMENT_FIXUP @ 0x0010_8a40: [fn(placement: ebx) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The preparation `b7b40` runs for types 0, 1, 7, 11 and 12 (type in `ecx`, its bit in `edx`, the descriptor in `esi`).
    OBJECT_NEW_KIND_PREPARE @ 0x0014_6bf0: [opaque]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The query whose answer is body `+4` bit 31 of a new object; it takes two out pointers in `b7b40`'s frame.
    OBJECT_NEW_FLAG_QUERY @ 0x000b_f9a0: [fn(object: ecx, a: stack 0, b: stack 1) -> al ret 8]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The notice an object's change of state sends (object in `esi`).
    OBJECT_ANNOUNCE @ 0x000b_8b70: [fn(object: esi) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Look an animation graph up into a record: the model tag in `edx`, the record in `esi`, the graph in `edi`.
    ANIMATION_GRAPH_FIND @ 0x001c_b0d0: [fn(tag: edx, record: esi, graph: edi, flag: stack 0) -> al ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Release the animation record `ANIMATION_RECORDS_INIT` built.
    ANIMATION_RECORDS_RELEASE @ 0x001c_b0a0: [fn(record: eax) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Size one block of an object's body: the field's offset, the size and the alignment.
    OBJECT_BLOCK_RESERVE @ 0x000b_c380: [fn(object: eax, field: stack 0, size: stack 1, align: stack 2) -> al ret 12]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The check of a placement's tag that ends `b7b40`'s block sizing; zero fails the creation.
    OBJECT_NEW_TAG_READY @ 0x001c_3930: [fn(tag: ecx) -> al ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The type delete dispatch `b7b40` runs when the type new refuses.
    OBJECT_TYPE_DELETE @ 0x0010_8bf0: [fn(object: ebx) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Apply the placement's word `+c` to a new object.
    OBJECT_PLACEMENT_C_APPLY @ 0x000b_a540: [fn(object: eax, word: ecx) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Apply the placement's word `+ac` to a new object.
    OBJECT_PLACEMENT_AC_APPLY @ 0x000b_a590: [fn(object: stack 0, word: stack 1) ret 8]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Apply the placement's word `+74` and its block `+78` to a new object.
    OBJECT_PLACEMENT_74_APPLY @ 0x000b_e240: [fn(block: ecx, word: edx, object: stack 0, word2: stack 1, block2: stack 2) ret 12]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Start a new object's animation, when its body names a graph (`+12a`).
    OBJECT_ANIMATION_NEW @ 0x000b_a3d0: [fn(object: eax) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Refresh an object (`b7b40`, the transforms, the machine).
    OBJECT_REFRESH @ 0x000b_d020: [fn(object: stack 0) ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Find an object's location into the record at `edi`; `al` whether one was found.
    OBJECT_LOCATE @ 0x000b_f510: [fn(object: stack 0, location: edi) -> al ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Connect an object at a location record (none: find one).
    OBJECT_CONNECT @ 0x000b_8600: [fn(object: stack 0, location: stack 1) ret 8]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A notice `b7b40` sends a new object after its wake.
    OBJECT_NEW_NOTIFY_A @ 0x000b_8890: [fn(object: stack 0) ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The notice after `OBJECT_NEW_NOTIFY_A` (object in `esi`).
    OBJECT_NEW_NOTIFY_B @ 0x000b_e690: [fn(object: esi) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The type dispatch `b7b40` runs once the new object is set up.
    OBJECT_TYPE_NEW_NOTIFY @ 0x0010_8b80: [fn(object: ebx) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Start an effect on an object: the object in `edx`, the point in `ebx`, the effect tag and three words on the stack.
    EFFECT_AT_OBJECT @ 0x0017_6780: [fn(object: edx, at: ebx, effect: stack 0, a: stack 1, b: stack 2, c: stack 3) ret 16]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Free the rasterizer entries a new object's index owns.
    OBJECT_RASTER_ENTRIES_FREE @ 0x0002_e1e0: [fn(object: eax) ret 0]; "docs/engine/sim-bridge/sim-render-split.md";
    /// The last notice of `b7b40` (object in `edx`).
    OBJECT_NEW_NOTIFY_C @ 0x0010_9390: [fn(object: edx) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether a new object that keeps body `+4` bit 17 is deleted again.
    OBJECT_NEW_DELETE_GATE @ 0x000b_8820: [fn() -> al ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Apply an object transform and update its placement in the world.
    CREATURE_PROBE_OBJECT_POSITION @ 0x000b_75a0: [fn(position: eax, forward: ecx, up: edx, object: stack 0, a: stack 1, b: stack 2) ret 12], Optional; "docs/live/actor-net/notes/creature-entity.md";
    /// Select replica physics for an object at its initial placement.
    CREATURE_PROBE_REPLICA_PHYSICS @ 0x000b_9b90: [fn(replica: edx, object: stack 0) ret 4], Optional; "docs/live/actor-net/notes/creature-entity.md";
    HS_THREAD_EXECUTE @ 0x0020_9850: [fn(thread: edi) ret 0], Optional; "docs/formats/hs/hs_vm.md";
    HS_EVALUATE @ 0x0020_99f0: [fn(thread: edx, expr: stack 0, dest: ebx) ret 4], Optional; "docs/formats/hs/hs_vm.md";
    HS_GLOBAL_READ @ 0x0020_9bc0: [fn(index: esi) -> eax ret 0], Optional; "docs/formats/hs/hs_vm.md";
    HS_EVALUATE_ARGUMENTS @ 0x0020_9d50: [fn(thread: stack 0, count: stack 1, parameters: stack 2, first: stack 3) -> eax ret 16], Optional; "docs/formats/hs/hs_vm.md";
    SCRIPT_UPDATE @ 0x0020_9310: [opaque], Optional; "docs/retail/engine-map/README.md";
    /// The effect part switch: EAX and ECX name the part's source (EDI
    /// reads through EAX at `0x17aba2`, ECX `+2` and `+8` at `0x17a8fb`),
    /// the stack the effect (`+0x48`, `+0x64`), the part record (`+8` its
    /// group, `+0x10` its tag), and three more words (`0x17a91f`, `0x17a9d1`).
    EFFECT_PART_CREATE @ 0x0017_a8a0: [fn(source: eax, location: ecx, effect: stack 0, part: stack 1, a: stack 2, b: stack 3, c: stack 4) ret 20], Optional; "docs/retail/engine-map/README.md";
    /// Area damage from a damage record (`0xd6660`'s `0x88` bytes) and an
    /// object it excepts (`-1` for none). The effect part switch's `jpt!`
    /// arm calls it from `0x17aa4f` (docs/engine/sim-effects/effects-parts.md). The
    /// victim pass: the radius, the sphere query, the proximity table's
    /// ring, each victim looked up and applied (`sim_objects::damage::area`);
    /// `eax` the first live victim's handle, else the last applied.
    DAMAGE_AREA_APPLY @ 0x000d_6c80: [fn(record: stack 0, except: stack 1) -> eax ret 8], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The effect part switch's `obje` arm places its object (`0x17abe2`):
    /// the shared random stream, the direction, two outputs and five part
    /// words. It draws from the stream.
    EFFECT_PART_PLACE @ 0x0017_7d10: [fn(effect: eax, rng: stack 0, direction: stack 1, out: stack 2, placed: stack 3, a: stack 4, b: stack 5, c: stack 6, d: stack 7, e: stack 8) ret 36], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The `obje` arm's velocity (`0x17ac3a`): the stream, the output and
    /// two part words. It draws from the stream.
    EFFECT_PART_VELOCITY @ 0x0017_7f60: [fn(rng: stack 0, out: stack 1, a: stack 2, b: stack 3) ret 16], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The `snd!` arm's sound on an object (`0x17ad24`): EAX and ECX the
    /// location's `+0xc` and `+0x30`, EBX the sound tag, the object, its
    /// node and the scale on the stack.
    SOUND_START_ON_OBJECT @ 0x0018_9060: [fn(at: eax, axes: ecx, tag: ebx, object: stack 0, node: stack 1, scale: stack 2) ret 12], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The `snd!` arm's sound at a point (`0x17ad9a`): EDX a `0x24`-byte
    /// record, XMM0 the scale, the tag on the stack.
    SOUND_START_AT_POINT @ 0x0018_95f0: [fn(record: edx, scale: xmm0, tag: stack 0) ret 4], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The `char` arm's character effect (`0x17a93d`): the ticks, the
    /// effect's object, its node, two part words and location `+8`; ESI the
    /// part's tag.
    EFFECT_PART_CHARACTER @ 0x001c_a290: [fn(tag: esi, ticks: stack 0, object: stack 1, node: stack 2, a: stack 3, b: stack 4, location: stack 5) ret 24], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The decal system's create (`0x17ab0b`, the `deca` arm): ECX
    /// `[0x510c78]`, the tag, the placement, a drawn `f32` and `0, -1, 0`.
    DECAL_CREATE @ 0x0017_e670: [fn(decals: ecx, tag: stack 0, placement: stack 1, value: stack 2, a: stack 3, b: stack 4, c: stack 5) ret 24], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The light creator (`0x17acab` and `0x17acdd`, the `ligh` arm): the
    /// tag, an object and node or -1, -1, and a location or source; XMM0 the
    /// scale.
    LIGHT_CREATE @ 0x000c_0350: [fn(scale: xmm0, tag: stack 0, object: stack 1, node: stack 2, at: stack 3) ret 16], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The lights initialiser (a lifecycle slot): the lights array
    /// (`[0x4e030c]`, `0x110` bytes, 350 in retail) from the game-state
    /// allocator `[0x510c2c]`, the lights globals (`[0x5107e8]`, `0xc`
    /// arena bytes) and the cluster table `0x1cabc0`
    /// (`sim_objects::lights::setup`).
    LIGHTS_INITIALIZE @ 0x000b_ffa0: [fn() ret 0]; "docs/engine/sim-effects/effects-parts.md";
    /// Decal init (lifecycle slot 37): the record array (`[0x4ea950]`, `0x400`
    /// records of `0x40`) from the game-state allocator `[0x510c2c]`, the
    /// group block (`[0x4ea94c]`, `0x3c2c` arena bytes) and the vertex pool
    /// `0x00043890` (`sim_bridge::sim_decal_build::init`).
    DECALS_INITIALIZE @ 0x0017_d220: [fn() -> eax ret 0]; "docs/engine/sim-effects/decal-builder-port.md";
    /// The effects initialiser (lifecycle slot 40): the effects
    /// (`[0x4ea93c]`, `0x190` bytes, 256) and effect locations (`[0x4ea938]`,
    /// `0x3c`, 512) from the game-state allocator, then a tail jump to
    /// [`PARTICLES_INITIALIZE`] (`sim_effects::setup::effects`).
    EFFECTS_INITIALIZE @ 0x0017_5b50: [fn() ret 0]; "docs/engine/sim-effects/effects-parts.md";
    /// The particle arrays: systems (`[0x510c74]`, `0x54`, 128), particles
    /// (`[0x51ec84]`, `0x40`, 1024), emitters (`[0x51ec88]`, `0x4c`, 256)
    /// and locations (`[0x51ec8c]`, `0x34`, 256), from the game-state
    /// allocator (`sim_effects::setup::particles`).
    PARTICLES_INITIALIZE @ 0x0017_3de0: [fn() ret 0]; "docs/engine/sim-effects/effects-parts.md";
    /// The effect walk's first per-effect call: the effect's object
    /// bookkeeping; true when the effect is gone (a Rust kernel,
    /// `sim_effects::bodies::alive`, over `engine::effects_seam`).
    EFFECT_ALIVE @ 0x0017_94e0: [fn(effect: stack 0) -> al ret 4], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The effect walk's cull: true when the walk skips the effect.
    EFFECT_CULLED @ 0x0017_9730: [fn(effect: ebx) -> al ret 0], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// Asks an effect to end: true when the handle names no live effect or
    /// the effect was deleted, false when it was left to run out
    /// (`sim_effects::bodies::retire`).
    EFFECT_RETIRE @ 0x0017_7610: [fn(effect: eax) -> al ret 0], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// Restarts an effect: releases its attachment and looping sounds, then marks a looping effect stopped (ending when asked) or asks it to end (`sim_effects::bodies::restart`).
    EFFECT_RESTART @ 0x0017_7260: [fn(effect: edi, ending: stack 0) ret 4], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// Frees an effect's location chains and marks each head none
    /// (`sim_effects::bodies::unlink`); `178360` opens with it, on an effect
    /// whose heads `datum_new` zeroed.
    EFFECT_UNLINK @ 0x0017_73a0: [fn(effect: eax) ret 0], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// Free an effect's datum and its links.
    EFFECT_DELETE @ 0x0017_74f0: [fn(effect: eax) ret 0], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// One effect's event clock for `dt` seconds; true when it retired.
    EFFECT_UPDATE @ 0x0017_92b0: [fn(effect: stack 0, dt: stack 1) -> al ret 8], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// The event after an effect's current one (`0x179190`, argument the
    /// effect's datum): the loop target at the last event, then each event
    /// whose chance beats a draw from the effect's stream is skipped. `eax`
    /// the index, at or past the event count when there is none.
    EFFECT_NEXT_EVENT @ 0x0017_9190: [fn(effect: stack 0) -> eax ret 4], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// Starts an event of an effect (`0x1782a0`): `edx` the effect's handle,
    /// `di` the event index. Sets the clock, draws the duration and ends in
    /// [`EFFECT_EVENT_BEAMS`].
    EFFECT_START_EVENT @ 0x0017_82a0: [fn(effect: edx, event: edi) ret 0], Optional; "docs/engine/sim-effects/effects-parts.md";
    /// An event's particle systems follow the clock (`0x17add0`): `edx` the
    /// effect's datum.
    EFFECT_EVENT_BEAMS @ 0x0017_add0: [fn(effect: edx) ret 0], Optional; "docs/engine/sim-effects/effects-parts.md";
    PARTICLE_SYSTEM_UPDATE @ 0x0024_7140: [opaque], Optional; "docs/retail/engine-map/README.md";
    /// `animation_resource_get`: EAX a graph's resource record; loads it
    /// through the animation cache when needed and stamps the cache entry's
    /// use (`+0x14`). The tick requests (`0x001236f0`), the render gets.
    ANIMATION_RESOURCE_GET @ 0x0012_37e0: [opaque], Optional, Hot; "docs/retail/engine-map/README.md";
    /// The animation cache's request for a graph's resource record (`eax`, `cl` 1), from the clip preload `0x1dd9d0` and its `0x1dd840`.
    ANIMATION_RESOURCE_REQUEST @ 0x0012_36f0: [fn(resource: eax, request: ecx) ret 0], Hot; "docs/engine/engine/pose-callees.md";
    /// The animation cache turned on for a new map (`0x18ec60`, after the
    /// map's tags load and before `0x12c1e0` hands the arena's free pages
    /// to the pool); the cache is sized to the map after it.
    ANIMATION_CACHE_MAP_START @ 0x0012_33a0: [fn() ret 0], Optional; "docs/engine/sim-anim/animation-cache.md";
    /// The particle systems' per-view update the render reaches from the
    /// object and effect draw paths: their visibility and location stamps.
    PARTICLE_VIEW_UPDATE @ 0x0017_4420: [fn(a0: stack 0, a1: stack 1, a2: stack 2, a3: stack 3) ret 16], Optional; "docs/engine/native-render/objects/native-particles.md";
    /// The lightmap sample at a collision result: four stack arguments,
    /// EAX 0 when sampled, `ret 0x10`. It reads the BSP's lightmap through
    /// the geometry and texture caches; under `impl.sim.lightmap-store`
    /// the lightmap store and a Rust port answer it.
    LIGHTMAP_SAMPLE @ 0x000d_1e10: [fn(a0: stack 0, a1: stack 1, a2: stack 2, a3: stack 3) ret 16], Optional; "docs/engine/sim-bridge/sim-render-split.md";
    /// The render-state record of an object: one stack argument (its
    /// render-state handle); EAX the record's handle or -1, `ret 4`.
    RENDER_STATE_RECORD @ 0x0003_ddd0: [fn(handle: stack 0) ret 4], Optional; "docs/engine/sim-bridge/sim-render-split.md";
    /// A particle location's per-frame move (EBX the location), from the
    /// director's particle update (`0x00176f60` -> `0x00174990` ->
    /// `0x00174a30`): its emitters follow it when its stamp `+0x30` is the
    /// last frame's (`0x00248870`).
    PARTICLE_LOCATION_MOVE @ 0x0024_8750: [opaque], Optional; "docs/engine/sim-bridge/sim-render-split.md";
    /// One particle's emission: the particle draw's per-particle callback
    /// (`ret 0x1c`), which evaluates its properties and calls the emitter.
    PARTICLE_EVALUATE @ 0x0022_4550: [fn(a0: stack 0, a1: stack 1, a2: stack 2, a3: stack 3, a4: stack 4, a5: stack 5, a6: stack 6) ret 28], Optional; "docs/engine/native-render/objects/native-particles.md";
    /// The particle emitter: eight words on the stack, EBX the corners.
    PARTICLE_EMIT @ 0x0023_ed30: [opaque], Optional; "docs/engine/native-render/objects/native-particles.md";
    /// A contrail's ribbon: the vertex builder the dynamic draw calls
    /// (`ret 0xc`), two vertices of 24 bytes a point.
    CONTRAIL_RIBBON @ 0x0004_2cf0: [fn(out: stack 0, bytes: stack 1, ribbon: stack 2) -> al ret 12], Optional; "docs/engine/native-render/objects/native-particles.md";
    CAMERA_DIRECTOR @ 0x0015_54b0: [opaque], Optional; "docs/retail/engine-map/README.md";
    CAMERA_OBSERVER @ 0x0016_f280: [opaque], Optional; "docs/retail/engine-map/README.md";
    CAMERA_FIRST_PERSON @ 0x0023_c110: [opaque], Optional; "docs/retail/engine-map/README.md";
    /// The per-frame UI update: one float argument, the elapsed time.
    UI_UPDATE @ 0x0014_79c3: [fn(elapsed: stack 0) ret 4], Optional; "docs/retail/engine-map/README.md";
    /// Updates the menu music gate and returns true when the attract movie is due.
    UI_ATTRACT_TIMER @ 0x0022_3976: [fn() -> al ret 0]; "docs/platform/bink-hle/bink-hle.md";
    /// Starts the attract movie through the retail Bink wrapper.
    UI_ATTRACT_START @ 0x0022_3a21: [fn() ret 0]; "docs/platform/bink-hle/bink-hle.md";
    /// Closes the finished or dismissed movie and resets the idle clock.
    UI_MOVIE_RETURN @ 0x0015_65a0: [fn() ret 0]; "docs/platform/bink-hle/bink-hle.md";
    UI_RENDER_LAYERS @ 0x0014_7af1: [fn(user: eax, fallback_user: stack 0, bounds: stack 1) ret 8], Optional; "docs/retail/engine-map/README.md";
    UI_HUD_DRAW @ 0x0019_17eb: [fn() ret 0], Optional; "docs/engine/native-render/native-renderer.md";
    UI_FADE_DRAW @ 0x0004_0890: [fn() ret 0], Optional; "docs/engine/native-render/native-renderer.md";
    UI_OVERLAY_RECT_DRAW @ 0x0013_c050: [fn(bounds: ecx, color: eax) ret 0], Optional; "docs/engine/native-render/native-renderer.md";
    /// A widget's debug outline (`0x00235d69`): EAX the widget's rectangle
    /// (`i16` top, left, bottom, right), ESI its view's, XMM0 the depth,
    /// stack 0 the colour (four floats, alpha first); `ret 4`. It projects
    /// the four corners, packs the colour (`0x00131e50`) and draws the closed
    /// strip of five points.
    UI_WIDGET_OUTLINE @ 0x0023_5d69: [fn(rect: eax, view: esi, depth: xmm0, colour: stack 0) ret 4], Optional; "docs/engine/native-render/native-renderer.md";
    UI_LOADING_WIDGET_UPDATE @ 0x002c_542b: [fn(screen: ecx) ret 0]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_ERROR_ACK @ 0x002c_55c4: [fn(event: stack 0) -> al ret 4]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_MUSIC @ 0x0023_5c4a: [fn(music: edi) ret 0]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_PROGRESS @ 0x002c_52e7: [fn(path: stack 0) -> xmm0 ret 4]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_START @ 0x0002_8980: [fn(progress: ecx) ret 0]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_CLOSE @ 0x0002_8950: [fn() ret 0]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_DRAW @ 0x0002_89e0: [fn() -> al ret 0], Optional; "docs/engine/native-render/native-renderer.md";
    /// The main loop's items that no feature otherwise names
    /// (`docs/extensions/game/high-framerate.md`, "In the guest"): the map
    /// and state transitions, the input poll and its decode, the frame
    /// timing, the tick budget, the player-control preparation and the
    /// controller feedback. The frame ledger times them
    /// (`frame_items`), one row each.
    LOOP_TRANSITION_MAP @ 0x0018_f1c0: [opaque], Optional; "docs/extensions/game/high-framerate.md";
    LOOP_TRANSITION_STATE @ 0x0018_e810: [opaque], Optional; "docs/extensions/game/high-framerate.md";
    LOOP_INPUT_POLL @ 0x0012_4950: [opaque], Optional; "docs/extensions/game/high-framerate.md";
    LOOP_INPUT_DECODE @ 0x0021_7c40: [opaque], Optional; "docs/extensions/game/high-framerate.md";
    LOOP_FRAME_TIMING @ 0x0012_b0e0: [opaque], Optional; "docs/extensions/game/high-framerate.md";
    LOOP_TICK_BUDGET @ 0x0014_6660: [opaque], Optional; "docs/extensions/game/high-framerate.md";
    LOOP_RUMBLE @ 0x0022_2a70: [opaque], Optional; "docs/extensions/game/high-framerate.md";
    NETWORK_PRE_UPDATE @ 0x0008_df50: [opaque], Optional; "docs/retail/engine-map/README.md";
    NETWORK_POST_UPDATE @ 0x0008_dfc0: [opaque], Optional; "docs/retail/engine-map/README.md";
    /// The game-end path; the end latch is game globals `+0x1128`. Sets
    /// the latch once, the end delay at `+0x112c` from the tick rate, and
    /// clears `+0x1129`; a second call does nothing.
    GAME_END @ 0x0013_89c0: [fn() ret 0]; "docs/retail/live-gamestate.md";
    /// Add `delta` (its low 16 bits, signed) to a player's statborg score
    /// (`+0x308 + 0x1c * slot` in the game engine globals), clamped to
    /// ±30,000, then the team score and the score limit. True when it
    /// wrote: a game engine, its state `+0x6c` 1, and the engine's
    /// authority (`+0xc04` 1, or game globals `+0x0c` 4).
    SCORE_ADD @ 0x0015_b7c0: [fn(delta: eax, player: stack 0) -> al ret 4], Optional; "docs/formats/firefight/firefight.md";
    /// The gate [`SCORE_ADD`] opens with: true when that machine's engine
    /// keeps scores and lives.
    GAME_ENGINE_AUTHORITATIVE @ 0x0015_b2f0: [fn() -> al ret 0], Optional; "docs/formats/firefight/firefight.md";
    /// Mark fields of the player's game-engine player entity for
    /// replication; bit `0x20` is lives remaining (player `+0x1ac`).
    PLAYER_ENTITY_DIRTY @ 0x000a_7840: [fn(player: stack 0, mask: stack 1) ret 8], Optional; "docs/formats/firefight/firefight.md";
    /// True when the variant's lives setting (game globals `+0x1b8`) is
    /// positive and the unitless player has no lives left (`+0x1ac` 0).
    PLAYER_OUT_OF_LIVES @ 0x0015_db30: [fn(player: ecx) -> al ret 0], Optional; "docs/formats/firefight/firefight.md";
    /// Whether a waiting player respawns this tick: counts its respawn
    /// delay (`+0x164`) down, and refuses a player out of lives.
    PLAYER_RESPAWN_READY @ 0x0015_dd40: [fn(player: eax) -> al ret 0], Optional; "docs/formats/firefight/firefight.md";
    /// A player was killed: `(attacker player, victim player, flag, packed
    /// damage)` on the stack. The flag is not a betrayal flag (it is set in
    /// free-for-all too). The low byte of the fourth argument is the
    /// credited damage reporting type and modifier.
    PLAYER_KILLED @ 0x0015_ce70: [opaque]; "docs/retail/live-gamestate.md";
    /// The game awards a medal: medal index EAX (its row in the medal
    /// table at `0x0046e120`) to the player in absolute slot ECX, EBX
    /// times (always 1). Every award the game makes is a call here: the
    /// kill medals from `PLAYER_KILLED` (`0x15d45f` to `0x15d524`), Carjack
    /// (`0x15e8d2`) and the flag and bomb medals (`0x240f59` on). It adds
    /// to the post-game statistics when they are on (`[0x510ca0]` set and
    /// `[0x510ca1]` clear).
    GAME_MEDAL @ 0x0019_70a0: [fn(medal: eax, player: ecx, count: ebx) ret 0], Optional; "docs/retail/live-gamestate.md";
    /// The game engine's per-tick update, from `GAME_TICK` at `0x13803c`.
    /// With an engine object it runs each player's engine work with the
    /// engine's per-player slot `+0x3c`, then its per-tick slot `+0x48`,
    /// then the engine's shared steps (`0x15c000` and on). No engine
    /// object, nothing.
    ENGINE_UPDATE @ 0x0015_c150: [fn() ret 0], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// The per-player movement-speed step (`0x15c000`, called from
    /// `ENGINE_UPDATE` and from `0x162060`): for each player it asks the
    /// engine's slot `+0x4c` for a target multiplier, then ramps the
    /// player's `+0x19c` toward it (up by a fixed step a tick, snapping
    /// down, never below 0 or above the target). `+0x19c` is what the
    /// player's replicated state carries into the unit's movement.
    ENGINE_PLAYER_SPEEDS @ 0x0015_c000: [fn() ret 0], Optional; "docs/extensions/game/game-options.md";
    /// Slayer's kill callback, vtable `0x45c6d8` slot `+0x78`, which
    /// `PLAYER_KILLED` calls last (`0x15d6a4`): thiscall with the engine
    /// object, then that routine's attacker, victim and flag, and a kill
    /// kind it works out. It is all of Slayer's kill scoring, through
    /// `SCORE_ADD`: +1 to the attacker, or -1 when the flag is set (a
    /// suicide only with type-area flag bit 1); -1 to the victim with bit
    /// 2; a bonus to the attacker with bit 0. Nothing in a distributed
    /// client (`[0x4e6948]+0xc` 4).
    SLAYER_KILL @ 0x002b_c000: [fn(engine: ecx, attacker: stack 0, victim: stack 1, flag: stack 2, kind: stack 3) ret 16], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// Juggernaut's kill callback, slot `+0x78` of vtable `0x453d38`, as
    /// [`SLAYER_KILL`]: moves the Juggernaut role and scores through
    /// `SCORE_ADD` (`0x19238c`, `0x1923db`).
    JUGGERNAUT_KILL @ 0x0019_22a0: [fn(engine: ecx, attacker: stack 0, victim: stack 1, flag: stack 2, kind: stack 3) ret 16], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// Oddball's per-tick slot `+0x48`: each ball's carrier scores through
    /// `0x2bc990` and `0x2bce70`, which calls `SCORE_ADD`.
    ODDBALL_TICK @ 0x002b_cbb0: [fn(engine: ecx) ret 0], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// King of the Hill's per-tick slot `+0x48`; its hill scoring
    /// `0x2beee0` (from `0x2bd729`) calls `SCORE_ADD`.
    KOTH_TICK @ 0x002b_d680: [fn(engine: ecx) ret 0], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// Territories' per-tick slot `+0x48`; it ends in a tail jump to its
    /// scoring `0x2c0a90`, which calls `SCORE_ADD`.
    TERRITORIES_TICK @ 0x002c_0230: [fn(engine: ecx) ret 0], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// Juggernaut's per-tick slot `+0x48`.
    JUGGERNAUT_TICK @ 0x0019_2530: [fn(engine: ecx) ret 0], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// A starting location's weight for the spawn chooser: the influence
    /// sum `0x23b060` over the context at its position, plus the random
    /// term (the game seed's top 16 bits / 65535, times the multiplayer
    /// globals' `+0x530` element's first float). Its one caller is
    /// `PLAYER_SPAWN_LOCATION` (`0x14efb1`); EAX is the location
    /// (`scnr+0x104` + `0x34` × index), ESI the seed.
    SPAWN_LOCATION_WEIGHT @ 0x0023_ba90: [fn(location: eax, player: stack 0, flag: stack 1, context: stack 2) -> xmm0 ret 12], Optional; "docs/extensions/forge/notes/2026-11-27-forge-spawner-rows.md";
    /// The netgame item spawner: makes entry `index`'s object
    /// (`scnr+0x120`, stride `0x90`), stores its handle at the entry's
    /// state (`state + 8 * index`) and the index at the object's `+0xaf`.
    /// Its one caller is the per-tick update `0x15ae70` (`0x15b1aa`), on
    /// the authority only.
    NETGAME_ITEM_SPAWN @ 0x0015_aad0: [fn(state: stack 0, index: stack 1) ret 8], Optional; "docs/extensions/forge/notes/2026-11-27-forge-spawner-rows.md";
    /// The item game-type matcher: EDI the entry's game-type slots (`i16`
    /// each), EDX the running game's code, the slot count on the stack; EAX
    /// the first slot that matches, or -1. Its two callers are the
    /// per-tick update `0x15ae70` (`0x15af32`) and the starting equipment
    /// pass `0x19ef40` (`0x19ef91`); each loads EDX from the engine
    /// object's slot `+0x00` just before and reads nothing of it after.
    ITEM_GAME_TYPE_MATCH @ 0x0015_a090: [fn(slots: edi, code: edx, count: stack 0) -> eax ret 4], Optional; "docs/formats/rules/notes/2026-11-23-item-game-types.md";
    /// The game engine globals' allocation, the game engine row's
    /// initialize slot (the lifecycle table at `0x0043cbd0`): `0xc9c` bytes
    /// of the game-state arena (`[0x4e6080]`, cursor `[0x4e6084]`), its size
    /// fed to the arena's CRC `[0x4e608c]`, zeroed, with `0x27` dwords at
    /// `0x502258`; stored at `[0x4e9ae8]` with `+0xc14` -1.
    GAME_ENGINE_INITIALIZE @ 0x0015_7450: [fn() ret 0]; "docs/engine/engine/netgame-equipment.md";
    /// The netgame equipment state's set-up: outside a client (`[0x4e6948]
    /// +0xc` not 4) zeroes 100 entries of 8 bytes at `esi` and sets the
    /// handle of each scenario entry (`scnr+0x120`) to -1. From the game
    /// engine's new map (`0x1575a8`, `esi = G+0x7dc`) and the rebind
    /// `0x15adb0`.
    NETGAME_STATE_CLEAR @ 0x0015_ace0: [fn(state: esi) ret 0]; "docs/engine/engine/netgame-equipment.md";
    /// The netgame equipment state's round reset: outside a client, when
    /// `[0x4e6948]+0x184` bit 3 is set or `G+0x6e` is 0, deletes each
    /// entry's object (`0xb8540`) and leaves its handle -1, its countdown 1
    /// and its abandon count 0. From `ENGINE_ROUND_RESET` (`0x157b44`,
    /// `edi = G+0x7dc`).
    NETGAME_STATE_RESET @ 0x0015_ad30: [fn(state: edi) ret 0]; "docs/engine/engine/netgame-equipment.md";
    /// The netgame equipment state rebuilt from the objects: the set-up,
    /// then each vehicle, weapon, equipment and garbage object (`0xbaeb0`,
    /// mask `0x1e`) whose `+0xaf` names an entry takes it (`movsx`, `jl`:
    /// retail reads the byte signed). From `0x162071` (`eax = G+0x7dc`),
    /// which the network's `0x68028` and `0x6af4c` call.
    NETGAME_STATE_REBIND @ 0x0015_adb0: [fn(state: eax) ret 0]; "docs/engine/engine/netgame-equipment.md";
    /// An object's netgame equipment entry handed back: outside a client
    /// the entry's handle at `[0x4e9ae8]+0x7dc+8*index` is -1; the object's
    /// `+0xaf` is `0xff`. From the object delete (`0x000b85d3`, the index
    /// `movsx` of the object's `+0xaf`).
    NETGAME_ITEM_RELEASE @ 0x0015_b220: [fn(object: eax, index: stack 0) ret 4]; "docs/engine/engine/netgame-equipment.md";
    /// The game engine's round reset: clears the engine globals' round
    /// block (`E+0x74`, 27 dwords), resets each player's round bytes
    /// (`0x157a80`) and ends in a tail jump to the engine's slot `+0x0c`.
    /// No engine, nothing. Called once from the game's start inside
    /// `GAME_ACTIVATE` (`0x18f05e` → `0x158530` → `0x158556`) and from
    /// the round state machine `0x15c550` as each later round begins
    /// (`0x15c5de`); neither call runs in a distributed client.
    ENGINE_ROUND_RESET @ 0x0015_7ae0: [fn() ret 0], Optional; "docs/formats/rules/notes/2026-11-23-round-start-and-player-quit.md";
    /// The game engine's round end, the game going on: outside a
    /// distributed client it asks the round state machine for state 2
    /// (`E+0xc04`, `0x15b997`), and with the end latch clear and `quiet`
    /// zero it posts the round-over event (kind `0x1f`). The machine then
    /// runs the round's end and the gap between rounds and starts the next
    /// one through [`ENGINE_ROUND_RESET`]. Its one caller is the round
    /// resolution `0x15b3a0`, when the variant's rounds go on.
    ROUND_END @ 0x0015_b980: [fn(quiet: stack 0) ret 4], Optional; "docs/formats/rules/notes/2026-11-27-next-round.md";
    /// The game engine's player-left notice: ESI the salted player datum
    /// of a player `0x152df0` has just taken out of the game (its unit
    /// detached, player `+2` bit 1 set, bit 0 cleared). It calls the
    /// engine's slot `+0x1c` with the player (Juggernaut's `0x1921f0`
    /// clears the player's role bit) and posts an engine event
    /// (`0x19eb30`). No engine, nothing.
    ENGINE_PLAYER_LEFT @ 0x0015_7de0: [fn(player: esi) ret 0], Optional; "docs/formats/rules/notes/2026-11-23-round-start-and-player-quit.md";
    /// Initialize an untargeted game-engine event in the caller's record.
    GAME_EVENT_NEW @ 0x0019_ebb0: [fn(event: eax, kind: ecx, index: edx) ret 0]; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    /// Posts an event to the simulation's remote machines and shows it locally.
    GAME_EVENT_POST @ 0x0019_eb90: [fn(event: eax) ret 0]; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    /// Network and local delivery of a game-engine event.
    GAME_EVENT_SEND @ 0x000a_7c50: [fn(event: edx) ret 0]; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    GAME_EVENT_SHOW @ 0x0019_eb30: [fn(event: edi) ret 0]; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    /// A local player's announcement of an event: the row's HUD text and
    /// the announcer sound. `GAME_EVENT_SHOW` reaches it for the event's
    /// player.
    /// The event's player's announcement row, by the event's subjects in
    /// order, announced through `GAME_EVENT_ANNOUNCE`.
    GAME_EVENT_SUBJECTS @ 0x0019_de80: [fn(event: eax, player: esi) ret 0]; "docs/engine/sim-rewrite-sketches.md";
    /// The first announcement row of the event type's block that matches
    /// the event, the kind and the player, or 0.
    GAME_EVENT_ROW @ 0x0019_df10: [fn(player: eax, event: edi, kind: stack 0) -> eax ret 4]; "docs/engine/sim-rewrite-sketches.md";
    GAME_EVENT_ANNOUNCE @ 0x0019_e890: [fn(player: eax, row: ecx, event: stack 0) ret 4]; "docs/engine/sim-rewrite-sketches.md";
    /// The per-tick slot `+0x48` that CTF and Assault share (vtable
    /// `0x459d18`). Their capture scoring `0x242e00` runs from the
    /// per-player slot `+0x3c` and from `0x242741`, not from here.
    CTF_TICK @ 0x0024_0d70: [fn(engine: ecx) ret 0], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// The base trait query: Slayer's slot `+0x8c`, and where every other
    /// engine's `+0x8c` ends for the traits it does not answer itself
    /// (Juggernaut `0x19273c`, CTF and Assault `0x242084`, Oddball
    /// `0x2bcd03`, KotH `0x2bda4e`, Territories' `0x2c02e0` is a jump).
    /// True when the variant gives `player` the trait: 1 active camo
    /// (record flag bit 2), 2 extra damage (bit 12), 3 damage resistance
    /// (bit 13). The slot is called at `0x15b28e`, `0x2404ad`, `0x2bc967`.
    ENGINE_TRAIT_QUERY @ 0x0024_dda0: [fn(engine: ecx, player: stack 0, trait: stack 1) -> al ret 8], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    // Retail overrides of the same slot. CTF and Assault share their body.
    CTF_TRAIT_QUERY @ 0x0024_2010: [fn(engine: ecx, player: stack 0, trait: stack 1) -> al ret 8], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    ODDBALL_TRAIT_QUERY @ 0x002b_cc90: [fn(engine: ecx, player: stack 0, trait: stack 1) -> al ret 8], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    KING_TRAIT_QUERY @ 0x002b_d9d0: [fn(engine: ecx, player: stack 0, trait: stack 1) -> al ret 8], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    JUGGERNAUT_TRAIT_QUERY @ 0x0019_26c0: [fn(engine: ecx, player: stack 0, trait: stack 1) -> al ret 8], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    TERRITORIES_TRAIT_QUERY @ 0x002c_02e0: [fn(engine: ecx, player: stack 0, trait: stack 1) -> al ret 8], Optional; "docs/engine/notes/2026-11-21-engine-vtables.md";
    /// The game variant record clean-up: EBX the `0x130`-byte record.
    /// Clamps every field, the engine index (`+0x44`) to 1..9 and the type
    /// area by engine (`0x19de54`; 5 and 6 always fail), then compares the
    /// record with its copy from entry: unchanged, AL 1 (EAX 1, ECX and EDX
    /// 0, `0x19de4b`); changed, the whole record becomes a default Slayer
    /// record and AL 0. Called by the codec's decode (`0x7d9b7`), the
    /// options copy at game start (`0x137e05`) and the content reads.
    VARIANT_CLEAN_UP @ 0x0019_d650: [fn(record: ebx) -> al ret 0], Optional; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    /// The variant record's wire encode: the bit stream (`+0` words, `+4`
    /// size in bytes, `+0x10` bit position) and the record on the stack.
    /// Writes the index (4 bits), then for a nonzero one the common fields
    /// and the type area through a jump table with no bounds check
    /// (`0x7d151`, table `0x7d4f8`): 5, 6 and anything out of 1..9 jump
    /// through a zero or a stray entry.
    VARIANT_ENCODE @ 0x0007_cc50: [fn(writer: stack 0, record: stack 1) ret 8], Optional; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    /// The variant record's wire decode: EAX the record out, ECX the bit
    /// stream. Reads the fields the encode writes, refuses 5, 6 and
    /// anything out of 1..9 at the type area (`0x7d82a`), zeroes the
    /// record for index 0 (AL 1), and otherwise answers the clean-up's AL
    /// on a copy (`0x7d9b7`).
    VARIANT_DECODE @ 0x0007_d520: [fn(record: eax, reader: ecx) -> al ret 0], Optional; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    /// The lobby protocol map: ECX the variant record; EAX 2 (distributed)
    /// for `+0x44` 1..4 and 7..9, 1 (synchronous) for 5, 6 and anything out
    /// of range, through a byte table (`0x161cbc`). Called from the
    /// protocol choice `0x64060` (`0x640a7`) and `0x71480` (`0x7155d`).
    VARIANT_PROTOCOL @ 0x0016_1c90: [fn(record: ecx) -> eax ret 0], Optional; "docs/live/coop/live-coop.md";
    /// The content category a saved or listed variant is filed under: EAX
    /// the record; EAX 7 CTF, 8 Assault, 1 Slayer, 4 Oddball, 2 KotH, 9
    /// Territories, 5 Juggernaut, through a jump on `+0x44` with no bounds
    /// check (table `0x216a88`, zero for 5 and 6). Called from `0x2170af`,
    /// `0x2baa29`, `0x2ca45d` and `0x2ca49b`.
    VARIANT_CATEGORY @ 0x0021_6a50: [fn(record: eax) -> eax ret 0], Optional; "docs/formats/rules/notes/2026-11-24-game-type-engine-reads.md";
    /// Juggernaut's role setter: sets (ECX's low byte nonzero) or clears
    /// the player's bit of the role mask `[JUGGERNAUT_GLOBALS]+0` (`u16`;
    /// EAX the salted player datum, its index the bit). Setting posts the
    /// engine event that announces the Juggernaut (`0xa7c50`, `0x19eb30`),
    /// except in a distributed client; either way it marks the
    /// engine-globals entity (`E+0x24`, bit `0x20`) and rebuilds the teams'
    /// mask at `+2` (`0x192b20`). Juggernaut's trait query `0x1926c0`
    /// answers the role's traits from the mask. [`JUGGERNAUT_KILL`] and the
    /// role pick `0x192a30` call it.
    JUGGERNAUT_ROLE_SET @ 0x0019_2970: [fn(player: eax, on: ecx) ret 0], Optional; "docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md";
    /// Oddball's ball return: ball `n` (EAX; its objective record's team,
    /// `+4`) back to its spawn flag (`[ODDBALL_GLOBALS]+0xc+4n`, a netgame
    /// flag's position) through [`OBJECTIVE_RETURN`]. Its idle timer
    /// (`0x2bc990`) calls it; the caller checks the ball has a spawn.
    ODDBALL_BALL_RETURN @ 0x002b_c340: [fn(ball: eax) ret 0], Optional; "docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md";
    /// The objective return the engines share (Oddball `0x2bc361`, CTF
    /// `0x242b41`, `0x242c7e`): drops the objective object (ESI) from the
    /// unit carrying it, moves it to the position (a pointer to three
    /// floats) with the default orientation, and clears its `+0x14c` and
    /// `+0x150`. No engine, nothing.
    OBJECTIVE_RETURN @ 0x0015_e360: [fn(object: esi, position: stack 0) ret 4], Optional; "docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md";
    /// Registers an objective object with a team (a ball's number in
    /// Oddball): with an engine and fewer than 8 records it sets the
    /// object's `+0x16c` bit 6, writes the team to `+0x17e`, appends the
    /// record `E+0xc1c` (object, team, -1, -1), calls the engine's slot
    /// `+0x54` and, for an object already held, [`OBJECTIVE_PICKUP`]. It
    /// does not look for the object among the records. The CTF flag spawn
    /// (`0x2423d9`) and Oddball's ball spawn (`0x2bc26c`) call it.
    OBJECTIVE_REGISTER @ 0x0015_e050: [fn(object: stack 0, team: stack 1) ret 8], Optional; "docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md";
    /// Unregisters the objective in EAX: [`OBJECTIVE_DROP`] when its record
    /// has a carrier, the engine's slot `+0x58`, the object's bit 6 and
    /// `+0x17e` cleared, the record removed. An object with no record
    /// reads through a null record (`0x15e18b`): callers check first. The
    /// CTF round respawn (`0x2424c6`) calls it before deleting each flag.
    OBJECTIVE_UNREGISTER @ 0x0015_e130: [fn(object: eax) ret 0], Optional; "docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md";
    /// An objective picked up: the record of `object` takes the unit and
    /// the unit's player (`unit+0x13c`), the object's `+0x16c` bit 7 is
    /// set, and the engine's slot `+0x5c` is called with both.
    OBJECTIVE_PICKUP @ 0x0015_e250: [fn(object: stack 0, unit: stack 1) ret 8], Optional; "docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md";
    /// An objective dropped: the record of `object` (EDI) loses its unit
    /// and player, the object's bit 7 clears, and the engine's slot `+0x60`
    /// is called with the object and the unit that held it.
    OBJECTIVE_DROP @ 0x0015_e460: [fn(object: edi, unit: stack 0) ret 4], Optional; "docs/formats/rules/notes/2026-11-22-script-scoring-and-roles.md";
    /// One weapon barrel fires: stdcall `(weapon object datum, barrel
    /// index)`. One call is one shot (likely).
    WEAPON_FIRE @ 0x0010_4150: [fn(weapon: stack 0, barrel: stack 1) ret 8], Optional; "docs/retail/live-gamestate.md";
    /// Map a packed reporting code to its multiplayer weapon statistics bucket.
    WEAPON_STAT_BUCKET @ 0x0019_6ef0: [fn(code: ecx) -> eax ret 0], Optional; "docs/live/sim-bench/sim.md";
    /// Object deletion before the salted header and body are freed.
    OBJECT_DELETE @ 0x000b_8540: [fn(object: stack 0) ret 4], Optional; "docs/extensions/game/skulls.md";
    /// Retail calls this after object_new succeeds for a barrel projectile.
    BARREL_PROJECTILE @ 0x000f_a100: [fn(projectile: ecx) ret 0]; "docs/extensions/agent/agent-api.md";
    /// Projectile update passes the completed collision result before resolving damage.
    PROJECTILE_IMPACT @ 0x000f_aa60: [fn(velocity: eax, object: stack 0, record: stack 1, position: stack 2, velocity_arg: stack 3, count: stack 4) ret 20], Hot; "docs/extensions/agent/agent-api.md";
    /// Attach a weapon to a unit, or detach when the unit is -1.
    ITEM_SET_UNIT @ 0x0010_ca80: [fn(item: eax, unit: stack 0) ret 4], Optional; "docs/live/bots/bots.md";
    /// Successful power-up application before the consumed equipment is deleted.
    POWERUP_TAKEN @ 0x000a_89c0: [fn(unit: ecx, definition: edx) ret 0], Optional; "docs/live/bots/bots.md";
    /// A damage report is applied to its victim: the report in EDI, the
    /// victim object datum on the stack. Called once per damage instance:
    /// the heals, the source's bonus, the impulse by type, the event, the
    /// contact and the destruction (`sim_objects::damage::report`); `eax`
    /// from the last callee.
    DAMAGE_REPORT @ 0x000d_9640: [fn(report: edi, victim: stack 0) -> eax ret 4], Optional; "docs/retail/live-gamestate.md";
    /// A local user's feedback from a damage effect (the unit contact
    /// `0xca0b0` calls it at `0xca2e0`): the screen flash from the
    /// effect's player responses, the rumble, the camera impulse and
    /// shake. Stdcall, seven words: the local user, the `jpt!` datum, two
    /// pointers, the scale (a float), one more word and a flag byte.
    DAMAGE_FLASH @ 0x0015_3d10: [fn(user: stack 0, effect: stack 1, scale: stack 4) ret 28], Optional; "docs/engine/sim-objects/damage-flash.md";
    /// A damage instance's shield step (`0xd7b80` calls it once, at
    /// `0xd80de`): stdcall `(object datum, ?, damage data, record)`. It
    /// takes the shield's share of the amount at `record+0x1c` (divided by
    /// the object's shield vitality) and leaves what is left there. A typed
    /// entry (`sim_objects::damage::shield_damage`); the hooks run around it.
    SHIELD_DAMAGE @ 0x000d_9110: [fn(object: stack 0, record: stack 3) ret 16], Optional; "docs/extensions/game/game-options.md";
    /// A damage instance's body step (`0xd7b80` calls it once, at
    /// `0xd8184`): the record in EDI, stdcall `(object datum, ?, damage
    /// data)`. Reads the amount at `record+0x1c` through `0xd9020`. A typed
    /// entry (`sim_objects::damage::body`); the hooks run around it.
    BODY_DAMAGE @ 0x000d_8cb0: [fn(record: edi, object: stack 0) ret 12], Optional; "docs/extensions/game/game-options.md";
    /// Wheel and tread controllers after the driver inputs have been read.
    VEHICLE_TREAD_UPDATE @ 0x000f_1cd0: [fn(object: ebx, contacts: stack 0) ret 4]; "docs/games/h1/objects/role-audit.md";
    UNIT_CONTROL_REFRESH @ 0x000c_e0c0: [fn(object: edi) ret 0]; "docs/games/h1/objects/role-audit.md";
    VEHICLE_GRAVITY_DELTA @ 0x000f_7ed0: [fn(object: eax, delta: esi) ret 0]; "docs/games/h1/objects/role-audit.md";
    VEHICLE_CONTACT_FORCES @ 0x0020_6090: [fn(contacts: stack 0, force: stack 1, torque: stack 2) -> al ret 12]; "docs/games/h1/objects/role-audit.md";
    VEHICLE_CONTACT_SOLVE @ 0x0020_56e0: [fn(object: stack 0, contacts: stack 1, fraction: stack 2, force: stack 3, torque: stack 4) ret 20]; "docs/games/h1/objects/role-audit.md";
    VEHICLE_WHEEL_UPDATE @ 0x000f_1f80: [fn(object: stack 0, contacts: stack 1) ret 8]; "docs/games/h1/objects/role-audit.md";
    /// An object's damage update: stdcall `(object datum)`, AL whether
    /// anything changed. Called once per object per tick by
    /// `object_update` (`0xbc470`, its only caller): stun timers, shield
    /// recharge, and the body's regeneration (`0xd63de`..`0xd64b5`).
    OBJECT_DAMAGE_UPDATE @ 0x000d_5de0: [fn(object: stack 0) -> al ret 4]; "docs/games/h1-runtime/health.md";
    /// Update one effect's native particle systems for this event step.
    EFFECT_STEP_EMITTERS @ 0x0017_9020: [fn(effect: stack 0, elapsed: stack 1, dt: stack 2) ret 12]; "docs/games/h1/objects/objects.md";
    /// Dispatch one native movement operator over an emitter's particle list.
    PARTICLE_MOVEMENT_STAGE @ 0x002b_8da0: [fn(stage: eax, head: esi, dt: stack 1) ret 12]; "docs/games/h1/objects/objects.md";
    /// Cloth geometry update, per-node integration and material lookup.
    CLOTH_UPDATE @ 0x0011_68a0: [fn() ret 0]; "docs/games/h1/objects/objects.md";
    CLOTH_INTEGRATE @ 0x0011_8140: [fn(cloth: eax) ret 0]; "docs/games/h1/objects/objects.md";
    CLOTH_SHADER @ 0x0011_6ac0: [fn(cloth: stack 0) -> eax ret 4]; "docs/games/h1/objects/objects.md";
    /// Queue an attachment endpoint with its animated marker transform (0x41bb3).
    LIGHTNING_QUEUE @ 0x0004_29a0: [fn(owner: stack 0, tag: stack 1) ret 24]; "docs/games/h1/objects/objects.md";
    /// Submit 0x18-byte light-volume samples (0x4f792).
    LIGHT_VOLUME_SPRITES @ 0x0004_f7e0: [fn(bitmap: ecx, samples: stack 0, count: stack 1) -> al ret 32]; "docs/games/h1/objects/objects.md";
    /// Initialise a particle's local position and velocity at birth.
    PARTICLE_INITIALISE @ 0x0024_9170: [fn(emitter: stack 0, particle: edi) ret 8]; "docs/games/h1/objects/objects.md";
    /// Begin, update and remove a command on the Halo 2 AI scheduler.
    AI_COMMAND_BEGIN @ 0x0025_8cf0: [fn(actor: stack 0, unit: stack 1, state: stack 2, command: stack 3) -> eax ret 16]; "docs/games/h1/ai/ai.md";
    AI_COMMAND_UPDATE @ 0x0025_9430: [fn(actor: stack 0, unit: stack 1, state: stack 2, command: stack 3) -> eax ret 16]; "docs/games/h1/ai/ai.md";
    AI_COMMAND_REMOVE @ 0x0025_8540: [fn(actor: ecx, command: stack 0) ret 4]; "docs/games/h1/ai/ai.md";
    OBJECT_ANIMATION_BLEND @ 0x000b_a350: [fn(unit: esi, duration: stack 0) ret 4]; "docs/games/h1/ai/ai.md";
    /// Finish the character physics mode's velocity calculation.
    CHARACTER_MOTION_STATE @ 0x001e_5b50: [fn(input: eax, state: ecx, output: esi) ret 0]; "docs/games/h1/ai/ai.md";
    AI_COMMAND_TARGETS @ 0x0025_a380: [fn(actor: stack 0) ret 4]; "docs/games/h1/ai/ai.md";
    /// Clear HS threads and instantiate scenario globals and persistent scripts.
    HS_NEW_MAP @ 0x0020_90a0: [fn() ret 0]; "docs/games/h1/campaign/scripts.md";
    /// Evaluate an expression as the console does (a category 2 thread).
    HS_EVALUATE_CONSOLE @ 0x0020_93d0: [fn(expr: stack 0, inspect: stack 1) -> eax ret 8]; "docs/formats/hs/hs_vm.md";
    /// Evaluate an expression for its value (a category 3 thread).
    HS_EVALUATE_IMMEDIATE @ 0x0020_9490: [fn(expr: stack 0) -> eax ret 4]; "docs/formats/hs/hs_vm.md";
    /// A command script's thread (category 4), or -1.
    HS_COMMAND_THREAD_NEW @ 0x0020_9520: [fn(script: eax) -> eax ret 0]; "docs/formats/hs/hs_vm.md";
    /// Run a command thread if it is due: 0 finished, 1 released, 2 going.
    HS_COMMAND_THREAD_RUN @ 0x0020_9580: [fn(thread: eax) -> eax ret 0]; "docs/formats/hs/hs_vm.md";
    /// Attach the new scenario's syntax nodes (`0x16b6b0`) and strings,
    /// then tail-jump to `HS_NEW_MAP`.
    HS_MAP_ATTACH @ 0x0020_a750: [fn() ret 0]; "docs/games/h1/campaign/scripts.md";

    /// HS global write-back notification (EAX is the variable index).
    HS_GLOBAL_STORED @ 0x0020_a490: [fn(index: eax) ret 0]; "docs/games/h1/ai/ai.md";
    /// Restore an object's body to full (EAX the object datum), AL 1 when
    /// it did (refused when full or depleted). Its only caller is the
    /// powerup pickup's health case (`0x151f73`).
    BODY_RESTORE @ 0x000d_6790: [fn(object: eax) -> al ret 0]; "docs/games/h1-runtime/health.md";
    /// `locale_string_id_find`: the string for the packed id in EDI, its
    /// address in EAX.
    LOCALE_FIND @ 0x001a_02d0: [fn(id: edi) -> eax ret 0], Hot; "docs/hooking/guest-layout/locale_string_id_find.md";
    /// `locale_string_id_exists`: whether the packed id has a string (AL).
    LOCALE_EXISTS @ 0x001a_0310: [opaque]; "docs/hooking/guest-layout/locale_string_id_find.md";
    /// `ice_cream_flavor_stock`'s worker: turns skull ESI on (byte ESI of
    /// the 15-byte array at `0x4f55dc`, only when it was 0), then the HUD
    /// message and sound.
    SKULL_STOCK @ 0x001d_f3e0: [fn(index: esi) ret 0]; "docs/extensions/game/skulls.md";
    /// Queue new game options (EAX = the options; `+0` the mode, 1 a
    /// campaign). The menu's campaign start and level boot both end here.
    OPTIONS_QUEUE @ 0x0018_e790: [fn(options: eax) ret 0]; "docs/extensions/game/skulls.md";
    /// `render_frame_and_present`: renders the game views (or the fallback
    /// screen) and presents. Once a frame, from the main loop.
    RENDER_FRAME @ 0x0022_3240: [fn() ret 0]; "docs/retail/engine-map/README.md";
    /// `render_game_views`: builds the per-player view records and cameras,
    /// then calls `render_views` (from `0x00223714`). No arguments; it
    /// keeps one local and four saved registers, `ret`.
    /// `render_bridge::one_frame` implements it.
    RENDER_GAME_VIEWS @ 0x0022_34e0: [fn() ret 0]; "docs/engine/native-render/world/native-visibility.md";
    /// `render_views`: begin-frame setup, the loop over view records, end of
    /// drawing.
    RENDER_VIEWS @ 0x0002_b5d0: [fn(count: eax, context: ecx, arg0: stack 0, arg1: stack 1, views: stack 2) ret 12]; "docs/retail/engine-map/README.md";
    /// `render_game_view`: one game view (camera, render state, scene
    /// passes, UI composition).
    RENDER_GAME_VIEW @ 0x0002_b790: [fn(view: stack 0, flags: stack 1) ret 8]; "docs/retail/engine-map/README.md";
    /// The alternate view path selected by the render view record.
    RENDER_ALTERNATE_VIEW @ 0x0002_c790: [opaque]; "docs/engine/engine/render-loop.md";
    /// The pixel combiner set: EDX a `D3DPIXELSHADERDEF` (0: none), AL 1.
    /// `render_bridge::pass_setup` implements it.
    PIXEL_COMBINER_SET @ 0x0001_ccf0: [fn(definition: edx) -> al ret 0]; "docs/engine/engine/render-loop.md";
    /// The vertex program block's load: EAX the program (a tag index, or
    /// -1 for the built-in table), ESI the block, the stack its kind.
    /// `render_bridge::pass_setup` implements it.
    VERTEX_PROGRAM_LOAD @ 0x0001_c590: [fn(program: eax, block: esi, kind: stack 0) ret 4]; "docs/engine/engine/render-loop.md";
    /// The vertex program block's commit: its declaration, input streams
    /// and program selected. `render_bridge::pass_setup` implements it.
    VERTEX_PROGRAM_COMMIT @ 0x0001_c710: [fn(block: stack 0) ret 4]; "docs/engine/engine/render-loop.md";
    /// The vertex program block's declaration build (memory only), which
    /// the commit calls.
    VERTEX_DECLARATION_BUILD @ 0x0001_c330: [fn(block: stack 0, out: stack 1) ret 8]; "docs/engine/engine/render-loop.md";
    /// The stage textures' commit: each stage whose request differs from
    /// its commit. `render_bridge::flare_setup` implements it.
    STAGE_TEXTURES_COMMIT @ 0x0001_cf50: [fn() ret 0]; "docs/engine/engine/render-loop.md";
    /// The stage textures' rebind: every stage's request. `render_bridge::flare_setup`
    /// implements it.
    STAGE_TEXTURES_REBIND @ 0x0001_cf80: [fn() ret 0]; "docs/engine/engine/render-loop.md";
    /// The depth range push: the viewport's depth set to `[0x00485adc]` and
    /// `[0x00485ae0]`. Two stack words it does not read, `ret 8`.
    /// `render_bridge::scene_begin` implements it.
    DEPTH_RANGE_PUSH @ 0x0001_5720: [fn(a: stack 0, b: stack 1) ret 8]; "docs/engine/engine/render-loop.md";
    /// The frame outside a game view: the menus, the loading screen and
    /// the movie, through `0x0002c8a0`. No arguments, `ret`. Called by the
    /// frame step and the map load's two frame loops (`0x00163a1a`,
    /// `0x00163acd`). `render_bridge::one_frame` implements it.
    RENDER_OUTSIDE_VIEW @ 0x0022_32a0: [fn() ret 0]; "docs/engine/render-bridge/display.md";
    /// The view begin (`render_views` `0x0002b5d0` and the outside-view
    /// frames `0x0002c8a0`, `0x0002ca00`): copies the 0x18-byte record at EAX
    /// to `0x00485898`, sets the clip range, steps the lightmap cycle and the
    /// resource upkeep, and loads the brightness gamma ramp. `ret`.
    /// `render_bridge::display` implements it.
    RENDER_VIEW_BEGIN @ 0x0001_2a50: [fn(record: eax) ret 0]; "docs/graphics/d3d-device.md";
    /// The vblank install (from `game_main` through `0x0012b690`): the
    /// frame wait's state zeroed and the vblank callback `0x0012b2a0` set.
    /// No arguments, `ret`. `render_bridge::display` implements it.
    VBLANK_INSTALL @ 0x0012_b070: [fn() ret 0]; "docs/graphics/d3d-device.md";
    /// The display persist (from the vblank install's caller `0x12b450`):
    /// the loading state `0x12bf40`, then `0x6cb60` unless the argument is 4,
    /// then `D3DDevice_PersistDisplay`; `ret 4`. `render_bridge::display`
    /// implements it without the device call.
    DISPLAY_PERSIST @ 0x0022_376b: [fn(mode: stack 0) ret 4]; "docs/graphics/d3d-device.md";
    /// The present: the optional readback (`readback` 0 asks none), the
    /// border `0x00013d80`, the swap, the display latch and the present
    /// counter; `ret 8`. Callers: the frame step (`0x00223296`) and three
    /// frame loops outside it (`0x0012b784`, `0x00163a28`, `0x00163adb`).
    RENDER_PRESENT @ 0x0001_3f10: [fn(readback: stack 0, flags: stack 1) ret 8]; "docs/engine/render-bridge/display.md";
    /// The present's back-buffer blit (the disc-error picture): with the
    /// image `[0x005093c8]` set, a CPU write of it into the back buffer.
    /// Its only caller is the present (`0x000140e6`); `render_frame::publish`
    /// places the picture natively, so no profile runs the body.
    RENDER_PRESENT_BLIT @ 0x0001_3d80: [opaque]; "docs/engine/render-bridge/display.md";
    /// A frame loop outside `0x00223240`: one view through `0x0002ca00`
    /// with the callback `0x002233a0`, the frame wait and the present.
    /// One stack argument, `ret 4`.
    RENDER_FRAME_LOOP @ 0x0012_b6f0: [opaque]; "docs/engine/render-bridge/display.md";
    /// The frame loop's view, from `0x0012b6f0` (`0x0012b77b`): the view
    /// setup, its draw callback `0x002233a0` and the view end.
    /// `render_bridge::one_frame` implements it.
    RENDER_LOOP_VIEW @ 0x0002_ca00: [opaque]; "docs/engine/engine/render-loop.md";
    /// The blocking cache-copy loop's localized label and percentage callback.
    CACHE_PROGRESS_DRAW @ 0x0022_33a0: [fn(progress: stack 0) ret 4]; "docs/engine/native-render/ui/native-menus-overlay.md";
    /// A view with its own `render_scene_passes`, from `0x002b0e12`.
    /// `render_bridge::one_frame` implements it.
    RENDER_SIDE_VIEW @ 0x0002_c560: [opaque]; "docs/engine/engine/render-loop.md";
    /// `render_scene_passes`: the scene pass sequence of one view.
    RENDER_SCENE_PASSES @ 0x0002_bcd0: [opaque]; "docs/engine/native-render/lighting/vibey-lighting.md";
    /// The water end after the scene's layer 6 (`0x0002c132`): the ocean
    /// of the active BSP's first water definition, drawn when the first
    /// argument's byte is set, the bound target's alpha cleared before it
    /// when the second's is. Two stack arguments, `ret 8`, AL 1.
    WATER_TEARDOWN @ 0x0003_c3c0: [opaque]; "docs/engine/render-bridge/display.md";
    /// Selects the current view's sky and draws its model. Reads no
    /// arguments and returns with `ret` (`h2 disasm 0x3ede0`).
    RENDER_SKY @ 0x0003_ede0: [fn() ret 0]; "docs/engine/native-render/native-renderer.md";
    /// Builds the viewport clear flags and issues the device clear.
    SCENE_CLEAR @ 0x0001_4b60: [opaque]; "docs/engine/native-render/native-renderer.md";
    /// The clear's prelude: the 640 x 480 screen's colour cleared to black
    /// under its own viewport, the viewport put back. No arguments, `ret`.
    /// `render_bridge::target_bind` implements it.
    SCENE_CLEAR_PRELUDE @ 0x0001_4ac0: [fn() ret 0]; "docs/engine/native-render/native-renderer.md";
    /// Selects the colour and depth targets, including cached selections.
    SCENE_TARGET_SELECT @ 0x0001_cd30: [opaque]; "docs/engine/native-render/native-renderer.md";
    /// The flare array's walker: for each entry of a view and class mask,
    /// polls, draws and ends its visibility test (the query pass's call),
    /// or draws it (the draw pass's). Six stack arguments, `ret 0x18`.
    VISIBILITY_WALK @ 0x0002_0bb0: [opaque]; "docs/graphics/d3d-visibility.md";
    /// The flare array's reader: each entry's byte from its test two
    /// frames back. No arguments, `ret`.
    VISIBILITY_READ @ 0x0002_0770: [opaque]; "docs/graphics/d3d-visibility.md";
    /// One late-list glow of the flare draw pass (`eax` the lens datum,
    /// `ecx` its position), called from `0x0002e1c5`. `ret`.
    FLARE_GLOW @ 0x0004_6ea0: [opaque]; "docs/graphics/d3d-visibility.md";
    /// The planar fog's screen quad, called between the sky and layer 16
    /// (`0x0002c0d1`): its setup by view mode, the fan `0x00034420`, then
    /// the depth clip control set to 0. No arguments, `ret`.
    PLANAR_FOG @ 0x0002_5d50: [fn() ret 0]; "docs/graphics/retire-d3d-fog-quad.md";
    /// The second fog's screen fans, called after the transparents
    /// (`0x0002c19a`, view kind not 2): with the datum `[0x004857b8]` set
    /// and `[0x004857d8]` above 0, the fans `0x00034420` of the setups
    /// `0x00026880` and `0x00026e50` (`cl` set) or `0x000276d0` (`dl`).
    /// `ret`.
    FOG_FANS @ 0x0002_5dc0: [opaque]; "docs/graphics/retire-d3d-fog-fans.md";
    /// The texel swizzle's two parts, written to `out` (render front end).
    SWIZZLE_PAIR @ 0x0003_58d0: [fn(width: eax, y: ecx, x: edx, height: stack 0, out: stack 1) ret 8]; "docs/engine/native-render/native-renderer.md";
    /// The second fog's composite setup (`dl` alone), which the fan
    /// `0x00034420` calls through EDI (return `0x0003452e`): one stack
    /// argument, `ret 4`, AL whether the fan draws.
    FOG_COMPOSITE_SETUP @ 0x0002_76d0: [opaque]; "docs/graphics/retire-d3d-fog-fans.md";
    /// The second fog's layers setup (`cl`) and their composite's, which
    /// the fan `0x00034420` calls through EDI (return `0x0003452e`): one
    /// stack argument, `ret 4`, AL whether the fan draws.
    FOG_LAYERS_SETUP @ 0x0002_6880: [opaque]; "docs/graphics/retire-d3d-fog-fans.md";
    FOG_LAYERS_COMPOSITE_SETUP @ 0x0002_6e50: [opaque]; "docs/graphics/retire-d3d-fog-fans.md";
    /// The planar fog quad's setup for view modes 2 and 3, which the fan
    /// `0x00034420` calls through EDI (return `0x0003452e`): one stack
    /// argument, `ret 4`, AL whether the fan draws.
    PLANAR_FOG_SETUP @ 0x0002_6520: [opaque]; "docs/graphics/retire-d3d-fog-quad.md";
    /// The planar fog quad's setup for view modes 1, 4 and 5, which the
    /// fan `0x00034420` calls through EDI (return `0x0003452e`): one stack
    /// argument, `ret 4`, AL whether the fan draws.
    PLANAR_FOG_OTHER_SETUP @ 0x0002_5e50: [opaque]; "docs/graphics/retire-d3d-fog-quad.md";
    /// Resets the record counters immediately before the two structure walks.
    RESET_SCENE_RECORDS @ 0x0002_cb30: [fn() ret 0]; "docs/engine/engine/occlusion-culling.md";
    /// Main view's visible structure cluster and placement record walks.
    WORLD_CLUSTER_RECORDS @ 0x0013_3390: [fn(visibility: ebx) ret 0]; "docs/engine/native-render/native-renderer.md";
    /// One visible row entering the gather. A cold neighbour can require
    /// the surrounding walk to stay in the guest.
    WORLD_VISIBILITY_FLAGS @ 0x0013_32f0: [fn(visibility: stack 0) -> eax ret 4]; "docs/engine/native-render/native-renderer.md";
    WORLD_PLACEMENT_RECORDS @ 0x0013_3520: [fn(visibility: stack 0) ret 4]; "docs/engine/native-render/native-renderer.md";
    /// Sets the render stencil mode, including after the scene passes return.
    RENDER_STENCIL_MODE @ 0x0001_5370: [opaque]; "docs/engine/native-render/native-renderer.md";
    /// The additional shadow-caster pass (layer 10/11 pair after the main lights).
    ADDITIONAL_SHADOW_CASTERS @ 0x0003_0ed0: [opaque]; "docs/engine/native-render/lighting/native-shadows.md";
    /// Target selection helper (by index, AL the depth's keep, `ret 8`). The
    /// light tail restores its view target here after the last geometry,
    /// including on a light with no active layer. `render_bridge::target_bind`
    /// implements it.
    LIGHT_RESTORE_TARGET @ 0x0001_4bc0: [opaque]; "docs/engine/native-render/native-renderer.md";
    /// The scene call that walks the object shadow list.
    OBJECT_SHADOW_LIST @ 0x0003_35e0: [fn(mode: stack 0) ret 4]; "docs/engine/native-render/lighting/native-shadows.md";
    /// Gathers the object shadow candidates.
    GATHER_OBJECT_SHADOWS @ 0x0003_3400: [fn(list: ebx, rows: stack 0, mode: stack 1) -> eax ret 8]; "docs/engine/native-render/lighting/native-shadows.md";
    /// One object's shadow (caster and receiver layers).
    OBJECT_SHADOW @ 0x0003_2350: [fn(caster: stack 0, fade: stack 1) -> al ret 8]; "docs/engine/native-render/lighting/native-shadows.md";
    /// The colour-mask filter between an object shadow's layers 10 and 11.
    OBJECT_SHADOW_FILTER @ 0x0002_22a0: [fn() ret 0]; "docs/engine/native-render/lighting/native-shadow-layers.md";
    /// One dynamic decal callback: `0x00163cd0` calls it in stored list order
    /// after `0x00043a40` selects the mode and its state. Stack `(list, unused)`,
    /// `ret 8`; the only native decal replacement point.
    DECAL_RENDER @ 0x0004_4040: [fn(list: stack 0, unused: stack 1) ret 8]; "docs/engine/native-render/objects/native-decals.md";
    /// A new decal's vertex space (`0x00180d80` calls it at `0x00180f87`):
    /// EAX the pool allocation, EAX back the address its quads are written
    /// to. Retail also pushes a vertex-cache break to the device;
    /// `render_bridge::decal_pool` answers it with no device.
    DECAL_VERTEX_SPACE @ 0x0004_39d0: [fn(allocation: eax) -> eax ret 0]; "docs/engine/native-render/objects/native-decals.md";
    /// The draw of decal decorators (types 1 and 2): one layer-15 pass of
    /// one placement, called by the sorted walk `0x00040f60` after the
    /// build `0x0004dfa0`. Stack `(shader, 0, 0, layer, pass, argument,
    /// entry)`, `ret 0x1c`; the native stage's cut point.
    DECAL_DECORATOR_DRAW @ 0x0004_ebd0: [fn(shader: stack 0, zero: stack 1, zero2: stack 2, layer: stack 3, pass: stack 4, argument: stack 5, entry: stack 6) ret 28]; "docs/graphics/retire-d3d-decal-decorators.md";
    /// `render_decal_mode` (`0x0002c370`): one mode of the dynamic decals,
    /// EAX the mode 0 to 6: the mode's state (`0x00043a40`), then
    /// `DECAL_RENDER` per entry of `[0x00547f94]`. `render_scene_passes`
    /// calls it seven times for view kinds 1 and 2; mode 1 (return
    /// `0x0002c04d`) is the next call after `RENDER_DYNAMIC_LIGHTS`
    /// returns, with no test between them.
    RENDER_DECAL_MODE @ 0x0002_c370: [opaque]; "docs/engine/native-render/objects/native-decals.md";
    /// `render_dynamic_lights`: the visible lights, each gathered and drawn
    /// with `RENDER_LIGHT_PASSES` (`render_scene_passes` calls it after
    /// layer 7).
    RENDER_DYNAMIC_LIGHTS @ 0x0003_1c80: [opaque]; "docs/engine/native-render/native-renderer.md";
    /// The first-person draw of a game view: `eax` the view, the call (0 or
    /// 1) on the stack, `ret 4`. The native first person cuts it
    /// (`render_bridge::cut::FIRST_PERSON`) and render-timing times it.
    FIRST_PERSON_DRAW @ 0x0003_fdf0: [opaque]; "docs/engine/native-render/objects/native-objects.md";
    /// `render_light_passes`: draws one dynamic light's passes (layers 10,
    /// 11, 14, 12, 13 on the light's list). EAX the `ligh` datum, ECX a
    /// context, stack `(light datum, &position, shadow byte, weight)`,
    /// `ret 0x10`; its only caller is `RENDER_DYNAMIC_LIGHTS`.
    RENDER_LIGHT_PASSES @ 0x0003_1170: [fn(definition: eax, context: ecx, light: stack 0, position: stack 1, shadow: stack 2, weight: stack 3) ret 16]; "docs/engine/native-render/lighting/vibey-lighting.md";
    /// `0x00040e90`: the item lists of the visibility struct the records
    /// were written for (`[0x004c0b80]`); EAX the mode (0: every record).
    /// In the main view's kind (`[vis+0x2a78]` 0) list 0; in a light's,
    /// lists 1 and 2 and the first-person table. `RENDER_LIGHT_PASSES`
    /// calls it first, with EAX 0.
    SCENE_ITEMS @ 0x0004_0e90: [fn(mode: eax) ret 0]; "docs/engine/native-render/lighting/native-light-gather.md";
    /// `0x000404b0`: the first-person lights, from `0x0002c2b9` between
    /// the two first-person draws. Per slot of the first-person table with
    /// records: the light volume, the slot's lists
    /// (`FIRST_PERSON_LIGHT_RECORDS`), the constants, the flags, layers
    /// 11, 14, 12 and 13 on the light's list and the passes' tail. Stack
    /// `(mode)`, `ret 4`.
    FIRST_PERSON_LIGHTS @ 0x0004_04b0: [fn(mode: stack 0) ret 4]; "docs/engine/native-render/lighting/native-light-gather.md";
    /// `0x000402b0`: one first-person light's lists 1 and 2 from its
    /// slot's records, copied after the main view's records. EDX the slot,
    /// stack `(mode)`, `ret 4`; its only caller is `FIRST_PERSON_LIGHTS`.
    FIRST_PERSON_LIGHT_RECORDS @ 0x0004_02b0: [fn(slot: edx, mode: stack 0) ret 4]; "docs/engine/native-render/lighting/native-light-gather.md";
    /// `0x0004a1e0`: one light's constants (`engine::light_constants`).
    /// EAX the frame block, ECX the volume, EDX the light datum, stack
    /// `(definition, unused, shadow, weight)`, `ret 0x10`.
    /// `RENDER_LIGHT_PASSES` calls it from `0x000311c3` and
    /// `FIRST_PERSON_LIGHTS` from `0x0004057e`. The typed light passes put
    /// `before` hooks on it, each acting only when the return word is its
    /// own caller's site, so several features share the point.
    LIGHT_CONSTANTS @ 0x0004_a1e0: [fn(frame: eax, context: ecx, light: edx, definition: stack 0, unused: stack 1, shadow: stack 2, weight: stack 3) ret 16]; "docs/engine/native-render/lighting/native-light-gather.md";
    /// `render_screen_effects`: the view's post passes, the last call of
    /// `render_scene_passes` (`0x0002c322`, after layer 17 and
    /// `0x00020770`): the colour pass over the view's target (`0x000214f0`,
    /// when `colour` is set), the scenario's screen effects (`0x0002d140`
    /// per entry) and `0x0002df00` (when `late` is set). Stack `(late byte,
    /// colour byte)`, `ret 8`.
    RENDER_SCREEN_EFFECTS @ 0x0001_3870: [fn(late: stack 0, colour: stack 1) ret 8]; "docs/engine/native-render/native-renderer.md";
    /// `render_screen_effects`' colour pass, a glow (`0x000214f0`): the
    /// view's target down-sampled into target 7, blurred between 7 and 8
    /// (`0x000211a0`) and blended back. Stack: the seven words
    /// `0x000138b3`..`0x000139b5` push (`engine::colour_pass::Arguments`),
    /// `ret 0x1c`.
    COLOUR_PASS @ 0x0002_14f0: [fn(a0: stack 0, a1: stack 1, a2: stack 2, a3: stack 3, a4: stack 4, a5: stack 5, a6: stack 6) ret 28]; "docs/engine/native-render/native-renderer.md";
    /// One of the scenario's screen effects (`0x0002d140`, from the loop of
    /// `render_screen_effects`): EAX the `egor` datum, stack `(&values,
    /// columns, rows, &corners)` (`engine::screen_effect::plan`), `ret
    /// 0x10`.
    SCREEN_EFFECT @ 0x0002_d140: [fn(datum: eax, values: stack 0, columns: stack 1, rows: stack 2, corners: stack 3) ret 16]; "docs/engine/native-render/native-renderer.md";
    /// Screen convolution blur, also called by the colour pass. From
    /// 0x0002da96, stack arguments 0 and 1 are the steps and tap spread.
    SCREEN_CONVOLUTION_BLUR @ 0x0002_11a0: [fn(source: eax, steps: stack 0, spread: stack 1, growth: stack 2, dest: stack 3, other: stack 4, last: stack 5, combine: stack 6, arg7: stack 7, arg8: stack 8, arg9: stack 9) -> eax ret 40]; "docs/engine/native-render/native-renderer.md";
    /// The blur under a dialog: XMM0 the screen's transition fraction,
    /// times `[0x0045de14]` as the steps of one call of
    /// [`SCREEN_CONVOLUTION_BLUR`] (returning to `0x00235794`), then a
    /// bare RET. Called from the window stack's render at `0x00235128`.
    UI_MODAL_BLUR @ 0x0023_5756: [fn(fraction: xmm0) ret 0]; "docs/engine/native-render/post/native-post-hud.md";
    /// A unit's integrated-light update, called at the end of its tick.
    UNIT_LIGHT_UPDATE @ 0x000c_50a0: [fn(unit: eax) ret 0]; "docs/games/h1-runtime/hud.md";
    /// A shader template's pass set up (`0x00016610`, called by
    /// `0x0002d140` at `0x0002d4b7` per pass): stack `(shader, layer,
    /// implementation, selector, target, 0)`, AL whether the pass draws
    /// (`engine::screen_effect::template_draws`; `0x0002d4be` skips the
    /// pass when it does not), `ret 0x18`. Post trace and native gels hook it.
    TEMPLATE_PASS @ 0x0001_6610: [fn(shader: stack 0, layer: stack 1, implementation: stack 2, selector: stack 3, target: stack 4, flags: stack 5) -> al ret 24], Optional; "docs/engine/native-render/native-renderer.md";
    /// Full-target template quad; its gel caller returns to 0x1675a.
    TEMPLATE_QUAD @ 0x0001_5ec0: [fn(target: stack 0) ret 4], Optional; "docs/engine/native-render/objects/native-gels.md";
    /// A batch of screen quads begins (`0x00035b90`): stdcall `(record)`,
    /// `ret 4`. The record (`native_render::hud::Record`) names the
    /// bitmaps, address modes, filter, blend mode and colours; the begin
    /// sets that state and the combiner. Its callers, the string draw
    /// (`0x0001f070`, one quad per glyph) and the movie's draw
    /// (`0x00156960`), are Rust's, so the batch is `render_bridge`'s
    /// named panic.
    SCREEN_QUADS_BEGIN @ 0x0003_5b90: [fn(record: stack 0) ret 4]; "docs/engine/native-render/native-renderer.md";
    /// One screen quad (`0x000363a0`): stdcall `(&corners)`, four corners
    /// of `0x14` bytes (x, y, u, v, colour), pushed as one inline
    /// `Begin(7)`/`End` with no D3D entry. `ret 4`.
    SCREEN_QUAD @ 0x0003_63a0: [fn(corners: stack 0) ret 4], Hot; "docs/engine/native-render/native-renderer.md";
    /// The batch's end (`0x00036560`): no arguments, `ret`. With
    /// `[0x004c1a18]` set it calls [`SCREEN_STATE_RESET`] with 1.
    SCREEN_QUADS_END @ 0x0003_6560: [fn() ret 0]; "docs/engine/native-render/native-renderer.md";
    /// The screen rectangles' state (`0x00036580`): alpha blending, no
    /// texture; no arguments, `ret`. Called before [`SCREEN_RECT`] by the
    /// HUD's black overlay (`0x00159880`) and its respawn text
    /// (`0x00161420`). `render_bridge` makes it a `ret`: the fill carries
    /// its blend.
    SCREEN_RECTS_BEGIN @ 0x0003_6580: [fn() ret 0]; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// One screen rectangle (`0x00036880`): EAX four `f32` (alpha, red,
    /// green, blue), stack `(&rect)`, four `i16` (top, left, bottom,
    /// right) in the view's window, `ret 4`. `render_bridge` lists it as
    /// one fill of the scene's overlay.
    SCREEN_RECT @ 0x0003_6880: [fn(colour: eax, rect: stack 0) ret 4]; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// The device state's reset after a screen-quad batch (`0x0001e930`):
    /// clears the combiner block at `0x00484f68` and sets the render
    /// states back. Stdcall `(flag)`, `ret 4`. Its only callers are
    /// [`SCREEN_QUADS_END`] and the movie's draw `0x00156960`.
    SCREEN_STATE_RESET @ 0x0001_e930: [fn(flag: stack 0) ret 4]; "docs/engine/native-render/ui/native-ui-producers.md";
    /// One HUD shader quad (`0x0022a664`): ECX the four corners, EAX the
    /// coordinate rectangle, stack `(bitmap datum, bitmap index, shader)`,
    /// `ret 0xc`. A shader draw (`0x0001bbf0`) and one
    /// `D3DDevice_Begin(7)`..`End`.
    HUD_SHADER_QUAD @ 0x0022_a664: [fn(corners: ecx, rect: eax, bitmap: stack 0, index: stack 1, shader: stack 2) ret 12], Hot; "docs/engine/native-render/native-renderer.md";
    /// Draws the current layer (`[0x00467130]`) of the current list: layer
    /// setup, then `LAYER_ENTRIES` for the layers in its mask.
    LAYER_DRAW @ 0x0004_4550: [opaque]; "docs/engine/engine/layer-draw.md";
    /// Fill the ordered decorator grid cell table from the BSP and the game-view camera.
    DECORATOR_GRID @ 0x0003_f830: [fn(grid: stack 0, camera: stack 1) ret 8]; "docs/engine/native-render/objects/native-decorators.md";
    /// The layer's end: every `LAYER_DRAW` call in `RENDER_LIGHT_PASSES`
    /// is followed by one; it ends the layer's state and sets the current
    /// layer (`[0x00467130]`) to 0.
    LAYER_END @ 0x0004_45d0: [opaque]; "docs/engine/native-render/native-renderer.md";
    /// Resolve one material for the record-to-scene-item walk. The main
    /// caller tests AL before advancing its part cursor in EDI.
    WORLD_PART_MATERIAL @ 0x0004_5ce0: [fn(record: ecx, scratch: eax, part: stack 0, region: stack 1) -> al ret 8], Hot; "docs/engine/native-render/native-renderer.md";
    /// The standard geometry item's build callback. AL admits its sort slot.
    WORLD_GEOMETRY_BUILD @ 0x0004_cbf0: [fn(shader: stack 0, arg: stack 1, lod: stack 2, layer: stack 3, selector: stack 4, part: stack 5, entry: stack 6) -> al ret 28], Hot; "docs/engine/engine/layer-draw.md";
    /// BSP geometry emitter. AL selects masked subparts, CL selects strips.
    WORLD_PART_EMIT @ 0x0004_daa0: [fn(section: stack 0, part: stack 1, bitmap: stack 2) ret 12], Hot; "docs/engine/native-render/native-renderer.md";
    /// LAYER_ENTRIES calls the item's geometry handler with seven stack words.
    /// Its continuation reloads EAX from the loop counter before using it.
    LIGHT_GEOMETRY_DRAW @ 0x0004_d0b0: [fn(shader: stack 0, arg: stack 1, variant: stack 2, layer: stack 3, selector: stack 4, part: stack 5, entry: stack 6) ret 28], Hot; "docs/engine/engine/layer-draw.md";
    /// The layer draw's setup call (ESI = `0x00485b48`).
    LAYER_SETUP @ 0x0001_6b10: [opaque]; "docs/engine/engine/layer-draw.md";
    /// Draws a list's entries for a layer: builds them, then calls each
    /// entry type's handler. EDI the list, EBX the layer, stack 0 an
    /// argument (`[0x00467134]`), `ret 4`.
    LAYER_ENTRIES @ 0x0003_bc30: [fn(list: edi, layer: ebx, arg: stack 0) ret 4]; "docs/engine/engine/layer-draw.md";
    /// Builds a layer's entries (0x18 bytes each) into the caller's buffer;
    /// the count in EAX. Stdcall `(list, arg, layer, buffer)`.
    LAYER_BUILD @ 0x0003_bab0: [fn(list: stack 0, arg: stack 1, layer: stack 2, buffer: stack 3) -> eax ret 16]; "docs/engine/engine/layer-draw.md";
    /// The page pool's constructor (`sim_effects::page_pool::create`):
    /// the record, its name, units, unit shift, blocks, the released and
    /// locked callbacks, a context word and a heap word, `ret 0x24`. The
    /// decal pool's maker `0x00043890` calls it with `0x500` units of 64
    /// bytes and `0x400` blocks.
    PAGE_POOL_NEW @ 0x0013_d170: [fn(pool: stack 0, name: stack 1, units: stack 2, shift: stack 3, blocks: stack 4, released: stack 5, locked: stack 6, context: stack 7, heap: stack 8) -> eax ret 0x24]; "docs/engine/sim-effects/page-pool.md";
    /// The page pool's renumber at its stamp's ceiling: EAX the record.
    PAGE_POOL_RENUMBER @ 0x0013_d230: [fn(pool: eax) -> eax ret 0]; "docs/engine/sim-effects/page-pool.md";
    /// Every block of a page pool released, each through
    /// `PAGE_POOL_RELEASE`: EAX the record.
    PAGE_POOL_RELEASE_ALL @ 0x0013_d2b0: [fn(pool: eax) -> eax ret 0]; "docs/engine/sim-effects/page-pool.md";
    /// A page pool's allocation: stdcall `(record, bytes, priority)`, the
    /// block's handle or -1 in EAX.
    PAGE_POOL_ALLOCATE @ 0x0013_d370: [fn(pool: stack 0, bytes: stack 1, priority: stack 2) -> eax ret 0xc]; "docs/engine/sim-effects/page-pool.md";
    /// A page pool block released, its owner's released callback first:
    /// EBX the handle, EDI the record.
    PAGE_POOL_RELEASE @ 0x0013_d830: [fn(handle: ebx, pool: edi) -> eax ret 0]; "docs/engine/sim-effects/page-pool.md";
    /// A page pool's units set, each block past the new end released
    /// through `PAGE_POOL_RELEASE`: EAX the record, stack the units, `ret 4`.
    /// The resource cache's carve `0x00123230` tail-jumps to it.
    PAGE_POOL_RESIZE @ 0x0013_d8b0: [fn(pool: eax, units: stack 0) -> eax ret 4]; "docs/engine/sim-effects/page-pool.md";
    /// The engine's qsort: ECX the count, EAX the base, stack `(size,
    /// compare, context)`, `ret 0xc`. The layer build sorts its entries
    /// with it (comparators `0x0003bb80`, `0x0003bbd0` for layer 5).
    LAYER_SORT @ 0x0013_da70: [opaque]; "docs/engine/engine/layer-draw.md";
    /// The engine's index sort (u16 elements): EAX the count, ECX the base,
    /// stack `(unused, compare, context)`, `ret 0xc`. The transparents'
    /// draw order sorts with it (comparator `0x0001e700`).
    TRANSPARENT_SORT @ 0x0013_df80: [opaque]; "docs/engine/engine/render-loop.md";
    /// Build a potentially visible set's region records for a single frustum.
    VIEW_PVS_REGIONS @ 0x0017_33e0: [fn(start: eax, output: ebx, camera: stack 0) ret 4]; "docs/engine/native-render/world/native-visibility.md";
    /// Materialize one merged tangent-space portal window.
    VIEW_WINDOW_BUILD @ 0x0016_3db0: [fn(rect: ecx, output: edi, frustum: stack 0, ordinal: stack 1) -> al ret 8]; "docs/engine/native-render/world/native-visibility.md";
    /// The shader draw's render-state list: EBX the draw context, stack 0
    /// the list word's address (`count << 9 | first`), `ret 4`. Applies
    /// each entry through `SetRenderState_Simple`, the D3D shadow and
    /// dirty bits, or a per-state setter.
    RENDER_STATES @ 0x0001_a170: [fn(context: ebx, list: stack 0) ret 4]; "docs/engine/engine/render-loop.md";
    /// Flood a single frustum into the caller's portal-node and cluster scratch.
    PORTAL_WINDOW_WALK @ 0x0017_2840: [fn(view: stack 0, nodes: stack 1, clusters: stack 2, queue: stack 3, projection: stack 4) -> al ret 20]; "docs/engine/native-render/world/native-visibility.md";
    /// Merge portal windows by cluster in the current flood's node pool.
    PORTAL_WINDOW_MERGE @ 0x0017_2c70: [fn(chains: esi, pool: stack 0) ret 4]; "docs/engine/native-render/world/native-visibility.md";
    /// Materialize regions and frusta from the merged node pool. The
    /// single caller passes its lookup, camera and output tables, with a
    /// zero word it leaves unused.
    PORTAL_WINDOW_REGIONS @ 0x0017_30a0: [fn(lookup: stack 0, camera: stack 1, unused: stack 2, output: stack 3) ret 16]; "docs/engine/native-render/world/native-visibility.md";
    /// Publish sphere-mode region records and update visited-cluster stamps.
    VIEW_SPHERE_REGIONS @ 0x0013_2d60: [fn(vis: eax) ret 0]; "docs/engine/native-render/world/native-visibility.md";
    /// The gather's setup: the view's fields of the visibility struct,
    /// its frusta, start cluster and mode. Its one caller is the gather
    /// `0x001320f0` (`0x00132129`).
    VISIBILITY_SETUP @ 0x0013_2b80: [fn(flags: ecx, count: ebx, vis: stack 0, kind: stack 1, frusta: stack 2, start: stack 3, source: stack 4, centre: stack 5, radius: stack 6, clip: stack 7, clip_offset: stack 8) -> eax ret 36]; "docs/engine/native-render/world/native-visibility.md";
    /// The frusta mode's producer: per frustum the walk, the merge and the
    /// region writer, then the ordinal sort. Called by the gather at
    /// `0x0013216c`.
    VIEW_FRUSTA_REGIONS @ 0x0017_3130: [fn(count: stack 0, view: stack 1, start: stack 2, output: stack 3) ret 16]; "docs/engine/native-render/world/native-visibility.md";
    /// Build a view's projection terms from its render camera: ECX the
    /// camera, EDX the tangent extents or null, EAX the 0x40-byte output.
    /// Its one caller is `0x0002fd90`.
    VIEW_PROJECTION_BUILD @ 0x0002_fb70: [fn(camera: ecx, extents: edx, output: eax) ret 0]; "docs/engine/native-render/world/native-visibility.md";
    /// Populate visibility lists from the current view's cluster references.
    SCENE_CLUSTER_GATHER @ 0x0013_2220: [fn(vis: stack 0) ret 4]; "docs/engine/native-render/native-renderer.md";
    /// Publish clusters and their instanced geometry in visibility order.
    SCENE_GEOMETRY_GATHER @ 0x0013_4390: [fn(vis: stack 0) ret 4]; "docs/engine/native-render/native-renderer.md";
    /// Move objects with the model-link property to the front of the list.
    SCENE_OBJECT_ORDER @ 0x0013_4240: [fn(vis: stack 0) ret 4]; "docs/engine/native-render/native-renderer.md";
    /// Collect, rank and fade the current view's dynamic lights.
    VISIBLE_LIGHT_LIST @ 0x0003_1910: [fn(output: stack 0) -> eax ret 4]; "docs/engine/native-render/native-renderer.md";
    /// Mark caster and receiver flags on a light's visibility lists.
    LIGHT_GEOMETRY_FLAGS @ 0x0003_1660: [fn(light: eax, definition: ecx, vis: esi, owner: stack 0, root: stack 1, point: stack 2, shadow: stack 3) ret 16]; "docs/engine/native-render/native-renderer.md";
    /// Append the optional owner or owning unit as a dynamic light caster.
    LIGHT_EXTRA_CASTER @ 0x0003_1c20: [fn(shadow: al, owner: ecx, vis: stack 0) ret 4]; "docs/engine/native-render/native-renderer.md";
    /// Select a model detail tier. The scaled camera distance is in the low
    /// float of XMM4. The return value and fraction drive the per-view hysteresis.
    MODEL_LOD @ 0x0004_c450: [fn(distances: ecx, fraction: ebx, object: stack 0) -> al ret 4]; "docs/engine/engine/occlusion-culling.md";
    /// Write one BSP or model render record, with its associated cache state.
    SCENE_RECORD_WRITER @ 0x0002_cbf0: [fn(section: eax, selector: ecx, node_count: edx, pixels: stack 9) -> eax ret 84]; "docs/engine/native-render/native-renderer.md";
    /// The object render records for a visibility struct: EAX the struct
    /// (`0x00547f88` the main view's), stack 0 an argument passed on,
    /// `ret 4`. Reorders the struct's object list (`0x00134240`), then
    /// calls `OBJECT_RENDER_SETUP` per listed object.
    OBJECT_RENDER_RECORDS @ 0x0013_3720: [fn(vis: eax, arg: stack 0) ret 4]; "docs/engine/engine/occlusion-culling.md";
    /// One listed object's render setup (view depth, LOD, nodes, children,
    /// the `0x004ba138` records): ESI the visibility struct, stack
    /// `(list index, byte, byte*, -1, arg)`, AL a retry flag, `ret 0x14`.
    OBJECT_RENDER_SETUP @ 0x0013_3790: [fn(vis: esi, index: stack 0) -> al ret 20]; "docs/engine/engine/occlusion-culling.md";
    /// The sorted transparents of a scene pass (`render_scene_passes`
    /// calls it after the opaque layers and before the first-person
    /// chain).
    SCENE_TRANSPARENTS @ 0x0001_e370: [opaque]; "docs/engine/engine/occlusion-culling.md";
    /// Queue an effect callback with inline payload and view depth.
    TRANSPARENT_EFFECT_ENTRY @ 0x0001_e4e0: [fn(size: ecx, position: edx, handler: stack 0, payload: stack 1) -> al ret 8]; "docs/engine/native-render/native-renderer.md";
    /// Queue the polygon effect callback with seven extra words.
    TRANSPARENT_POLYGON_ENTRY @ 0x0001_e5e0: [fn(size: ecx, position: edx) -> al ret 32]; "docs/engine/native-render/native-renderer.md";
    /// A sorted transparent geometry entry's handler: the transparents call
    /// it through the entry's `+0x20` with the entry's `+0x24` (shader
    /// datum, then the render record argument), stdcall, `ret 4`. Runs the
    /// opaque path's build and draw over the template's layer-15 passes.
    TRANSPARENT_GEOMETRY @ 0x0004_1020: [fn(data: stack 0) ret 4]; "docs/engine/native-render/native-renderer.md";
    /// Shader draw begin: per draw.
    SHADER_DRAW_BEGIN @ 0x0001_bbf0: [fn(shader: edi, mode: stack 0, pass: stack 1, flags: stack 2, index: stack 3, scale: stack 4) ret 20], Hot; "docs/formats/tags/shader-instances.md";
    /// `submit_structure_or_model_geometry`: per draw.
    GEOMETRY_SUBMIT @ 0x0004_1040: [opaque], Hot; "docs/formats/tags/structure-bsp.md";
    /// A shader parameter's value for this draw: its sources through
    /// `[0x00485a58]`, the CRT `fmod`, then `FUNCTION_EVALUATE`.
    SHADER_PARAMETER @ 0x0001_b230: [opaque], Hot; "docs/engine/engine/layer-draw.md";
    /// A texture binding's source by type (a jump table).
    TEXTURE_SOURCE @ 0x0001_9530: [opaque], Hot; "docs/engine/engine/layer-draw.md";
    /// An animated bitmap's frame for a texture binding.
    BITMAP_FRAME @ 0x0001_43c0: [opaque], Hot; "docs/engine/engine/layer-draw.md";
    /// A tag function's value (two inputs on the stack).
    FUNCTION_EVALUATE @ 0x0013_b390: [opaque], Hot; "docs/engine/engine/layer-draw.md";
    /// The CRT's x87 `fmod` (`_CIfmod`: ST1 mod ST0), through the CRT's
    /// transcendental dispatcher.
    CRT_FMOD @ 0x0037_3b6a: [opaque], Hot; "docs/engine/engine/layer-draw.md";
    /// The top-level Settings list's row text (thiscall on the list, the
    /// item and a word).
    SETTINGS_ROW_TEXT @ 0x002b_1d6e: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The top-level Settings list's row chosen (thiscall on the list, the
    /// player chain and a pointer to the row).
    SETTINGS_ROW_CHOSEN @ 0x002b_1da9: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The campaign pause menu's row text (screen 18, `dialog_pause`):
    /// switches on the item's row, 0 to 4; any other row gets the null id.
    PAUSE_ROW_TEXT @ 0x0023_1f6c: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The campaign pause menu's row chosen: rows 0 to 3 have their own
    /// press, and every other row runs row 4's.
    PAUSE_ROW_CHOSEN @ 0x0023_1fe3: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The in-game Controller Settings loader (screen 200).
    PAUSE_CONTROLS_LOADER @ 0x0023_1db5: [fn(request: stack 0) -> eax ret 4]; "docs/formats/settings/settings-menu.md";
    /// The multiplayer pause menu's list handler constructor (screen 195,
    /// `mp_menu`): ESI the handler, one stack argument. Makes the rows'
    /// datum array (room for six) and adds a datum per row it shows, the
    /// row's action word at datum `+2`.
    MP_MENU_LIST_CTOR @ 0x0023_2708: [fn(list: esi, a: stack 0) ret 4]; "docs/formats/settings/settings-menu.md";
    /// The multiplayer pause menu's row text: looks the row's action up in
    /// a table of six.
    MP_MENU_ROW_TEXT @ 0x0023_284e: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The multiplayer pause menu's row chosen: actions 0 to 4 have their
    /// own press, and every other action runs action 5's.
    MP_MENU_ROW_CHOSEN @ 0x0023_28b5: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The Controls list's row text: the label and value of rows 0 to 5.
    CONTROLS_ROW_TEXT @ 0x002c_8548: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The Controls list's row chosen (rows past 4 open the vibration
    /// dialog).
    CONTROLS_ROW_CHOSEN @ 0x002c_8719: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/formats/settings/settings-menu.md";
    /// The campaign difficulty list's row text.
    DIFFICULTY_ROW_TEXT @ 0x002c_9ce7: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/extensions/game/skulls.md";
    /// The campaign difficulty list's row chosen: clamps the row to 0..3,
    /// stores the difficulty and starts the campaign.
    DIFFICULTY_ROW_CHOSEN @ 0x002c_9d38: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/extensions/game/skulls.md";
    /// The variant editor's category list (screen 178,
    /// `variant_editing_options`) row text: looks the row's word up in a
    /// table of six; an unknown word leaves the text as it was.
    VARIANT_OPTIONS_ROW_TEXT @ 0x002b_7581: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/extensions/game/skulls.md";
    /// The variant editor's category list row chosen: words 0 to 5 open a
    /// category's screen; any other word returns having done nothing.
    VARIANT_OPTIONS_ROW_CHOSEN @ 0x002b_75e8: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/extensions/game/skulls.md";
    /// The setting setter the variant editor and the built-in loader both
    /// use: looks the setting up in the descriptor table (`0x470828`, 0x70
    /// entries; any other number does nothing) and stores `value` in the
    /// 0x130-byte record. Returns nothing; ESI, EDI and EBX are as given.
    SETTING_SET @ 0x0023_73be: [fn(setting: eax, value: ebx, record: esi) ret 0]; "docs/extensions/game/adding-ui.md";
    /// The setting getter, the setter's pair: the value of `setting` in
    /// the record (EDI), 0 for a number with no descriptor. ESI is kept.
    SETTING_GET @ 0x0023_74f0: [fn(setting: eax, record: edi) -> eax ret 0]; "docs/extensions/game/adding-ui.md";
    /// The game type list's screen constructor (screens 207 and 60, "SELECT
    /// GAME"; vtable `0x45aff0`): EDI the screen, then the request's
    /// window, slot and player, the screen id and three mode flags it
    /// keeps at `+0xb38..+0xb3a` (settings, create, pick). Builds the list
    /// at `+0x614` (`0x2c55f8`): a datum array "game engine variant
    /// category list" of nine, one datum per game type, its word at `+2`
    /// (0 Slayer, 1 King of the Hill, 3 Oddball, 4 Juggernaut, 6 CTF, 7
    /// Assault, 8 Territories).
    VARIANT_CATEGORY_SCREEN_CTOR @ 0x002b_1ab3: [fn(screen: edi, window: stack 0, slot: stack 1, player: stack 2, id: stack 3, settings: stack 4, create: stack 5, pick: stack 6) -> eax ret 28]; "docs/formats/variants/community-gametypes.md";
    /// The game type list's row text: looks the row's word up in a table
    /// of seven; an unknown word leaves the text as it was.
    VARIANT_CATEGORY_ROW_TEXT @ 0x002c_5823: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/formats/variants/community-gametypes.md";
    /// The game type list's row chosen: by the row's word, opens that game
    /// type's variant list (the create flag: a new variant of it); any
    /// word past the table runs Territories'.
    VARIANT_CATEGORY_ROW_CHOSEN @ 0x002c_5897: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/formats/variants/community-gametypes.md";
    /// The variant list's screen constructor (screens 208 and 15, vtable
    /// `0x45d6f8`, `0x4fe0` bytes): EDI the screen, then the screen id and
    /// the request's window, slot and player. Its 21 loaders (seven game
    /// types, three modes) then store the content category at `+0x4fd8`.
    VARIANT_LIST_SCREEN_CTOR @ 0x002c_9ddb: [fn(screen: edi, id: stack 0, window: stack 1, slot: stack 2, player: stack 3) -> eax ret 16]; "docs/formats/variants/community-gametypes.md";
    /// The variant list's per-frame update (screen vtable slot 3): sets
    /// its title (text 5) and description (text 2) and the picture
    /// (bitmap 4) by the category at `+0x4fd8`, then the base update
    /// (`0x22e391`, which updates the children).
    VARIANT_LIST_UPDATE @ 0x002c_ad45: [fn(screen: ecx) ret 0]; "docs/formats/variants/community-gametypes.md";
    /// The variant list's own loader (screen vtable slot 26), by the
    /// category at `+0x4fd8` and the mode bytes at `+0x4fdc`, `+0x4fdd`:
    /// what a screen stack reopens it with.
    VARIANT_LIST_LOADER @ 0x002c_ac1a: [fn(screen: ecx) -> eax ret 0]; "docs/formats/variants/community-gametypes.md";
    /// The variants of a content category for a player: up to `*count`
    /// (a `u16`, written back) content handles into `handles`, saved ones
    /// and, with `builtins`, the built-in ones. The variant list's fill
    /// (`0x2ca0d9`, the list handler in EBX) calls it from `0x2ca10e`.
    VARIANTS_ENUMERATE @ 0x0021_5900: [fn(player: stack 0, category: stack 1, count: stack 2, handles: stack 3, builtins: stack 4) ret 20]; "docs/formats/variants/community-gametypes.md";
    /// The Game Setup dialog's list handler constructor (screen 23,
    /// `squad_settings_dialog`): ESI the handler, one stack argument. Fills
    /// the "squad setting list" rows (action word at datum `+2`) for the
    /// lobby's kind.
    SQUAD_SETTINGS_LIST_CTOR @ 0x002b_b4d2: [fn(list: esi, a: stack 0) ret 4]; "docs/games/h1/multiplayer/multiplayer.md";
    /// The Game Setup list's row text: looks the row's action up in a table
    /// of nine; an unknown action leaves the text as it was.
    SQUAD_SETTINGS_ROW_TEXT @ 0x002b_b74f: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/games/h1/multiplayer/multiplayer.md";
    /// The Game Setup list's row chosen: jumps through a ten-entry table by
    /// the row's action with no bounds check.
    SQUAD_SETTINGS_ROW_CHOSEN @ 0x002b_b801: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/games/h1/multiplayer/multiplayer.md";
    /// The Game Setup dialog's update (vtable `0x45c524`): sets the
    /// description, the "current" label and value, and the picture for
    /// the focused row's action (a jump table of ten at `0x2bbea8`; any
    /// other action gets none of them and image 0), then the base update.
    SQUAD_SETTINGS_UPDATE @ 0x002b_bbf6: [fn(screen: ecx) ret 0]; "docs/extensions/game/ui-builder.md";
    /// Whether the OptiMatch playlist list shows hopper `index` (0..16):
    /// the range, two gates and the descriptor's validity (tail `jmp` to
    /// `0x001934f0`). Its one caller is the list's item builder
    /// `0x002b1ff4` (return address `0x002b2069`), which stores the index
    /// in each row's datum at `+4`, so a skipped hopper leaves no hole.
    HOPPER_LISTED @ 0x0019_2db0: [fn(index: ecx) -> al ret 0]; "docs/live/bots/bots.md";
    /// Reads one hopper rotation into the caller's block. The weighted map
    /// picker calls it separately from the validator and playlist UI.
    HOPPER_BLOCK_READ @ 0x0019_43d0: [fn(index: eax, block: stack 0) -> al ret 4]; "docs/live/live-hle/live-matchmaking.md";
    /// The hopper Quickmatch searches: local player `player`'s saved
    /// playlist (`[0x54e9dc + player*0xc70]`), or -1 when the player has
    /// none (flag bit 4 of `[0x54e8e0 + player*0xc70]` clear). Its one
    /// caller is the Live menu's Quickmatch press (`0x00231056`), which
    /// starts nothing on -1.
    QUICKMATCH_HOPPER @ 0x0019_02de: [fn(player: ecx) -> eax ret 0]; "docs/live/bots/bots.md";
    /// Saves `hopper` as local player `player`'s playlist for Quickmatch.
    /// Its one caller is the OptiMatch playlist list's press
    /// (`0x002b21e3`).
    PLAYLIST_REMEMBER @ 0x0019_02fc: [fn(player: stack 0, hopper: stack 1) ret 8]; "docs/live/bots/bots.md";
    /// The Xbox Live menu's "build" method (vtable `0x00458b48`, slot
    /// `0x00458bec`): resets the search globals, fills the list, then puts
    /// the cursor on the row in `[0x00510a18]` when it is 0 to 3 (`0x0024c591`,
    /// the list at screen `+0x818`).
    LIVE_MENU_CURSOR @ 0x0023_1170: [fn(screen: ecx) ret 0]; "docs/live/bots/bots.md";
    /// The multiplayer level list's data array (`[0x4ee4e4]`, 8-byte
    /// elements, the map id at `+4`), or 0 without UI level data. The
    /// Select Map list's constructor (`0x2c9928`, list handler in ESI)
    /// calls it at `0x2c9980` and copies every element into its own list.
    MP_LEVEL_ARRAY @ 0x0019_c6a0: [fn() -> eax ret 0]; "docs/extensions/game/map-select.md";
    /// Refreshes the UI level lists (no direct caller: the function table at
    /// `0x43ca94`, at each map load): the arrays cleared, the content
    /// packages' `patch.lvl` (`0x19c120`, main menu only), the level select's
    /// list (`0x19c6d0`), then the multiplayer array (`0x19c7e0`).
    MP_LEVEL_REFRESH @ 0x0019_c190: [fn() ret 0]; "docs/extensions/game/map-select.md";
    /// Creates the two UI level arrays, the level select's (`[0x4ee4e8]`,
    /// 20 elements) and the multiplayer list's (`[0x4ee4e4]`, 50 in retail),
    /// 8-byte elements each (lifecycle slot 13, run once at start).
    MP_LEVEL_LISTS_INIT @ 0x0019_bcd0: [fn() ret 0]; "docs/extensions/game/map-select.md";
    /// Fills the multiplayer array from the slots (stdcall `(array)`): the
    /// used slots' map ids by sort order, the lock byte at `+2` for the
    /// slots flagged at `+0xc50` bit 0. Retail keeps the ids in two 46 and
    /// 50 dword stack buffers.
    MP_LEVEL_BUILD @ 0x0019_c7e0: [fn(array: stack 0) ret 4]; "docs/extensions/game/map-select.md";
    /// A multiplayer list slot's name in the current language (stdcall:
    /// `slot + 0xc + 0x40 * language`). The Select Map row text calls it at
    /// `0x2c9afc`.
    MP_LEVEL_NAME @ 0x002a_fd70: [fn(slot: stack 0) -> eax ret 4]; "docs/extensions/game/map-select.md";
    /// The current language's index (cached at `0x47ff38`). The Select Map's
    /// focus handler (`0x2c9b7c`, its screen in EDI and the focused row's
    /// slot in EBP) calls it at `0x2c9be6` and shows
    /// `slot + 0x24c + 0x100 * language`, the slot's description.
    UI_LANGUAGE @ 0x0011_cae0: [fn() -> eax ret 0]; "docs/extensions/game/map-select.md";
    /// The Select Map list's row text (list handler in ECX): the row's map
    /// id, its slot, then [`MP_LEVEL_NAME`] for the text.
    MAP_LIST_ROW_TEXT @ 0x002c_9ac4: [fn(list: ecx, item: stack 0, word: stack 1) ret 8]; "docs/extensions/game/map-select.md";
    /// The Select Map list's row chosen (list handler in ECX, at its
    /// screen's `+0x614`): the map, then message 3 to its own screen.
    MAP_LIST_ROW_CHOSEN @ 0x002c_9b17: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/extensions/game/map-select.md";
    /// Open the lobby's Select Map dialog from a screen request.
    SELECT_MAP_LOAD @ 0x002b_b2db: [fn(request: stack 0) -> eax ret 4]; "docs/extensions/game/map-select.md";
    /// Open the lobby's Game Setup dialog from a screen request.
    GAME_SETUP_LOAD @ 0x002b_bacb: [fn(request: stack 0) -> eax ret 4]; "docs/extensions/game/ui-screens.md";
    LOBBY_VARIANT_LIST_LOAD @ 0x002b_1b85: [fn(request: stack 0) -> eax ret 4]; "docs/extensions/game/ui-screens.md";
    LOBBY_LEVEL_LIST_LOAD @ 0x002b_136d: [fn(request: stack 0) -> eax ret 4]; "docs/extensions/game/ui-screens.md";
    LOBBY_DIFFICULTY_LOAD @ 0x002b_b432: [fn(request: stack 0) -> eax ret 4]; "docs/extensions/game/ui-screens.md";
    /// The Select Map screen's destructor (screen vtable `0x45c650` slot 0).
    MAP_SCREEN_FREE @ 0x002b_b384: [fn(screen: ecx, flags: stack 0) -> eax ret 4]; "docs/extensions/game/map-select.md";
    /// Whether the HUD draws (AL); 0 in a campaign with Blind on.
    HUD_SHOWN @ 0x0013_939b: [fn() -> al ret 0]; "docs/extensions/game/skulls.md";
    /// The game engine's black overlay over the view, from the HUD draw
    /// (`0x001396a0`): the view's local user's spawn fade
    /// (`[GAME_ENGINE] + 0xe4 + 4 * user`); a view with no local user
    /// (`0x004b9ed8` none) draws it at 1.0 (`0x0045dbc0`), opaque.
    HUD_BLACK_OVERLAY @ 0x0015_9880: [fn() ret 0]; "docs/extensions/forge/forge-design.md";
    HUD_TEXT_SETUP @ 0x0013_edb0: [fn(font: esi, shadow: edi, colour: stack 3) ret 16], Optional; "docs/games/h1/campaign/text.md";
    HUD_TEXT_MEASURE @ 0x0013_ee20: [fn(text: ecx, font: stack 0) -> al ret 4], Optional; "docs/games/h1/campaign/text.md";
    HUD_TEXT_BOUNDS @ 0x0024_ce9d: [fn(text: stack 0) ret 4], Optional; "docs/games/h1/campaign/text.md";
    HUD_MESSAGE_LOOKUP @ 0x0013_925f: [fn(key: edi, output: ecx) ret 0], Optional; "docs/games/h1/campaign/text.md";
    HUD_GLYPH_FIND @ 0x0014_0b20: [fn(font: eax, unit: ecx) -> eax ret 0], Optional; "docs/games/h1/campaign/text.md";
    HUD_GLYPH_CREATE @ 0x0014_0b80: [fn(font: stack 0, unit: stack 1) -> eax ret 8], Optional; "docs/games/h1/campaign/text.md";
    HUD_GLYPH_LOAD @ 0x0014_1020: [fn(glyph: eax, flags: edx) -> al ret 0], Optional; "docs/games/h1/campaign/text.md";
    HUD_GLYPH_PIXELS_READY @ 0x0014_0870: [fn(glyph: eax, flags: stack 0) -> al ret 4], Optional; "docs/games/h1/campaign/text.md";
    HUD_GLYPH_PIXELS @ 0x0014_0960: [fn(glyph: eax, output: stack 0) -> al ret 4], Optional; "docs/games/h1/campaign/text.md";
    HUD_INTERACTION_VISIBLE @ 0x0024_c98c: [fn(user: eax, visible: stack 0) ret 4], Optional; "docs/games/h1/campaign/text.md";
    PLAYER_PICKUP_SCAN @ 0x0015_08e0: [fn(player: stack 0) ret 4], Optional; "docs/games/h1/campaign/text.md";
    PLAYER_PICKUP_CANDIDATE @ 0x0015_0e30: [fn(player: stack 0, target: stack 1) ret 8], Optional; "docs/games/h1/campaign/text.md";
    PLAYER_PRESS_INTERACT @ 0x0015_1c90: [fn(player: eax, action: stack 0) -> al ret 4], Optional; "docs/games/h1/campaign/text.md";
    HUD_MATERIAL_CONSTANTS @ 0x0001_8ee0: [fn(material: stack 0) ret 4], Optional; "docs/games/h1/campaign/text.md";
    HUD_MATERIAL_PIXEL_SHADER @ 0x0001_b050: [fn(material: esi) ret 0], Optional; "docs/games/h1/campaign/text.md";
    HUD_MATERIAL_READY @ 0x0001_cd90: [fn() ret 0], Optional; "docs/games/h1/campaign/text.md";
    HUD_WIDGET_INPUTS @ 0x0013_ad48: [fn(weapon: ecx, hud: edx, user: stack 0, inputs: stack 1, output: stack 2) ret 12], Optional; "docs/games/h1-runtime/hud.md";
    HUD_WIDGET_STRING @ 0x0022_a871: [fn(widget: ebx, hud: stack 0, values: stack 1, output: stack 2, font: stack 3) ret 16], Optional; "docs/games/h1-runtime/hud.md";
    HUD_WIDGET_EFFECTS @ 0x0022_bcaf: [fn(effects: eax, y_basis: ebx, origin: stack 0, x_basis: stack 1) ret 8], Optional; "docs/games/h1-runtime/hud.md";
    HUD_WIDGET_SPRITE @ 0x0022_ae21: [fn(widget: ecx, bounds: eax, user: stack 0, image: stack 1, width: stack 2, height: stack 3) ret 16], Optional; "docs/games/h1-runtime/hud.md";
    HUD_WIDGET_GATE @ 0x0013_ac87: [fn(state: eax, weapon: ecx, word_c: edx, word_a: stack 0, word_b: stack 1, word_d: stack 2) -> al ret 12], Optional; "docs/tools/hud-edit/hud-editor.md";
    /// The HUD's walks of the definitions its record names (`nhdt`): the
    /// record's words 5, 2, 3, 4, 5, 6, 0 and 1, each through `HUD_WALK`
    /// with its slot. It writes the record to `[0x00510c4c] + 0x1bc` first.
    HUD_DEFINITIONS @ 0x0013_94b9: [fn(record: esi, user: edi) ret 0], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// The HUD walk of one definition (`nhdt`): its state words
    /// (`0x0013a050`), then each shown screen-effect, bitmap and text
    /// widget's draw, in the definition's order.
    HUD_WALK @ 0x0013_a532: [fn(definition: eax, player: stack 0, record: stack 1, slot: stack 2) ret 12], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// A screen-effect widget's draw: one call of `SCREEN_EFFECT`.
    HUD_SCREEN_WIDGET @ 0x0022_b8e2: [fn(widget: eax, player: stack 0, inputs: stack 1) ret 8], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// A bitmap widget's draw: its sprite, its basis, then one
    /// `HUD_SHADER_QUAD` a quad.
    HUD_BITMAP_WIDGET @ 0x0022_aff1: [fn(player: stack 0, record: stack 1, widget: stack 2, inputs: stack 3) ret 16], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// A text widget's draw: its string, laid out and drawn.
    HUD_TEXT_WIDGET @ 0x0022_aa16: [fn(player: stack 0, record: stack 1, widget: stack 2, inputs: stack 3) ret 16], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// The string draw (`0x0001f070`, from `0x0001fa50` and the HUD's
    /// `0x0001fb10`): EAX a clip rectangle or 0, ECX the rectangle or 0
    /// (the frame), stack `(&end, leading, &units, scale, record +0x58,
    /// record +0x5c, keep state)`, `ret 0x1c`. One screen quad a glyph
    /// through the layout `0x0013f0e0`.
    STRING_DRAW @ 0x0001_f070: [fn(clip: eax, rect: ecx, end: stack 0, leading: stack 1, units: stack 2, scale: stack 3, extra_a: stack 4, extra_b: stack 5, keep: stack 6) ret 28], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    HUD_TRAINING_DRAW @ 0x001e_6fe0: [fn(user: eax) ret 0], Optional; "docs/games/h1/campaign/text.md";
    HUD_SENSOR_DRAW @ 0x001a_2823: [fn(screen: eax, user: ecx) ret 0], Optional; "docs/games/h1-runtime/hud.md";
    /// One motion sensor blip's draw into the sensor's target, called by
    /// `0x001a2197` (return `0x001a2219`): its position (two `f32`), shade,
    /// size, colour (three `f32`) and whether it pulses (low byte).
    HUD_SENSOR_BLIP @ 0x0025_4490: [fn(position: stack 0, shade: stack 1, size: stack 2, colour: stack 3, pulse: stack 4) ret 20], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    /// The motion sensor's wash, tint and composite fans around its centre
    /// (two `f32`), called by `HUD_SENSOR_DRAW` at `0x001a295b`.
    HUD_SENSOR_COMPOSITE @ 0x0025_48f0: [fn(centre: stack 0, value: stack 1) ret 8], Optional; "docs/engine/native-render/ui/native-hud-overlay.md";
    HUD_TEXT_TAIL @ 0x0015_f120: [fn(player: eax, out: esi, capacity: stack 0, mode: stack 1) -> al ret 8], Optional; "docs/games/h1/campaign/text.md";
    HUD_TEXT_DRAW @ 0x0001_fa30: [fn(rect: eax, text: ecx) ret 0], Optional; "docs/games/h1/campaign/text.md";
    HUD_TEXT_SUBSTITUTE @ 0x0022_d2ee: [fn(text: stack 0, capacity: stack 1) ret 8], Optional; "docs/games/h1/campaign/text.md";
    /// Draws the first-person weapons of one local user (stdcall, four
    /// arguments, EAX the result); skipped whole in a campaign with Blind on.
    FIRST_PERSON_RENDER @ 0x0016_5f16: [fn(user: stack 0, a: stack 1, b: stack 2, c: stack 3) -> eax ret 16]; "docs/extensions/game/skulls.md";
    /// A weapon object made from its scenario placement (stdcall: the
    /// object datum, the placement); its rounds are the placement's
    /// `+0x4c`, halved in a campaign with Famine on.
    WEAPON_FROM_PLACEMENT @ 0x000f_da00: [fn(object: stack 0, placement: stack 1) ret 8]; "docs/extensions/game/skulls.md";
    /// Open a screen: build a 0x20-byte request for the player mask and
    /// call `loader` with it (stdcall).
    OPEN_SCREEN @ 0x0014_9f1e: [fn(mask: stack 0, loader: stack 1) ret 8]; "docs/formats/tags/ui.md";
    /// Allocate a UI object of `size` bytes (stdcall); 0 when out of memory.
    UI_ALLOC @ 0x001a_47fd: [fn(size: stack 0) -> eax ret 4]; "docs/formats/tags/ui.md";
    /// Screen 0xd1's loader, derived constructor and three widget methods.
    UI_LOADING_WIDGET_LOAD @ 0x002b_1467: [fn(request: stack 0) -> eax ret 4]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_WIDGET_CONSTRUCT @ 0x002b_14a3: [fn(screen: eax, window: stack 0, slot: stack 1, mask: stack 2) -> eax ret 12]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_WIDGET_LOADER @ 0x002b_14d6: [fn() -> eax ret 0]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_WIDGET_INIT @ 0x002c_5224: [fn(screen: ecx, context: stack 0) ret 4]; "docs/engine/native-render/ui/native-menus-overlay.md";
    UI_LOADING_WIDGET_DISPOSE @ 0x002c_52af: [fn(screen: ecx) ret 0]; "docs/engine/native-render/ui/native-menus-overlay.md";
    /// The Controls screen loader (stdcall, the request).
    CONTROLS_LOADER @ 0x002b_7714: [fn(request: stack 0) -> eax ret 4]; "docs/formats/tags/ui.md";
    /// The Controls screen constructor: the screen in EDI, the request's
    /// `+4`, `+8` and `+2` (word) on the stack; the screen in EAX.
    CONTROLS_SCREEN_CTOR @ 0x002b_7752: [fn(screen: edi, a: stack 0, b: stack 1, player: stack 2) -> eax ret 12]; "docs/formats/tags/ui.md";
    /// Queue a constructed screen on the channel named by the request.
    SCREEN_PUSH @ 0x0014_7f6d: [fn(screen: edi, request: ebx) ret 0]; "docs/formats/tags/ui.md";
    /// The generic screen event handler; B and Back close by channel.
    SCREEN_BACK_EVENT @ 0x0023_00ea: [fn(screen: ecx, event: stack 0) -> al ret 4]; "docs/extensions/game/ui-screens.md";
    /// Game Setup handles X and delegates other events to SCREEN_BACK_EVENT.
    GAME_SETUP_EVENT @ 0x002b_bed0: [fn(screen: ecx, event: stack 0) -> al ret 4]; "docs/extensions/game/ui-screens.md";
    /// Unlink and free a screen on a UI channel.
    UI_CHANNEL_FREE @ 0x0023_51ea: [fn(channel: ecx, screen: stack 0) ret 4]; "docs/extensions/game/ui-screens.md";
    /// Play the UI sound by index (Back is 4).
    UI_SOUND @ 0x0023_6299: [fn(sound: eax) ret 0]; "docs/extensions/game/ui-screens.md";
    /// Screen vtable slot 18 of the Controls class: set up the current pane
    /// (header, then the pane's widgets).
    SCREEN_SETUP_PANE @ 0x0023_047e: [fn(screen: ecx, arg: stack 0) ret 4]; "docs/formats/tags/ui.md";
    /// Set a text widget's string id (the widget in EDI).
    TEXT_SET @ 0x0025_3b1a: [fn(text: edi, id: stack 0) ret 4]; "docs/formats/tags/ui.md";
    /// The pane builder's text step: make a text widget from a text block
    /// definition (`0x2c` bytes), a child of the screen in EBX, and give it
    /// the block's string; the widget in EAX, or 0.
    PANE_TEXT_ADD @ 0x0022_f9bf: [fn(screen: ebx, index: stack 0, block: stack 1) -> eax ret 8]; "docs/formats/tags/ui.md";
    /// The pane builder's bitmap step: make a bitmap widget from a bitmap
    /// block definition (`0x38` bytes), a child of the screen in ESI; the
    /// widget in EAX, or 0.
    PANE_BITMAP_ADD @ 0x0022_fa30: [fn(screen: esi, block: stack 0) -> eax ret 4]; "docs/formats/tags/ui.md";
    /// Builds the wide-name history rows for Recent Players and returns the list.
    RECENT_PLAYERS_BUILD @ 0x002b_393c: [fn(list: ebx, request: stack 0) -> eax ret 4]; "docs/live/bots/bots.md";
    /// Retail's lossy wide-to-ASCII conversion, used when packing a Live selection.
    PLAYER_NAME_TO_ASCII @ 0x0013_fb90: [fn(source: eax, dest: ecx, capacity: edx) ret 0]; "docs/live/bots/bots.md";
    /// The two retail player-options constructors share the current selected-player record.
    PLAYER_OPTIONS_CHECK_FRIEND @ 0x002b_70a3: [fn(request: eax, source: esi) -> eax ret 0]; "docs/live/bots/bots.md";
    PLAYER_OPTIONS_OPEN @ 0x002b_71a6: [fn(request: eax, source: esi) -> eax ret 0]; "docs/live/bots/bots.md";
    /// List skin by index in the current interface, or null.
    UI_LIST_SKIN @ 0x0014_837a: [fn(index: stack 0) -> eax ret 4]; "docs/formats/tags/ui.md";
    PANE_SHADER_ADD @ 0x002b_af38: [fn(screen: esi, block: ebx) -> eax ret 0]; "docs/formats/tags/ui.md";
    EMBLEM_WIDGET_DRAW @ 0x002b_11c9: [fn(widget: ecx, context: stack 0) ret 4]; "docs/live/bots/bots.md";
    EMBLEM_WIDGET_SET @ 0x002b_12ca: [fn(widget: eax, team: edx, slot: ecx, profile: stack 0) ret 4]; "docs/live/bots/bots.md";
    /// The current interface's screen tag for a screen id (stdcall): the
    /// `wgit` tag's datum handle, or -1.
    SCREEN_TAG_BY_ID @ 0x0014_8098: [fn(id: stack 0) -> eax ret 4]; "docs/formats/tags/ui.md";
    /// The focused item's row handle of the list in EAX, or -1.
    LIST_FOCUSED_ROW @ 0x0024_c447: [fn(list: eax) -> eax ret 0]; "docs/formats/tags/ui.md";
    /// Transform a UI quad in place from UI coordinates to screen coordinates.
    /// The list's arrow draw at `0x24bda2` calls it with its arrow quad in ESI.
    UI_QUAD_TO_SCREEN @ 0x0023_618e: [fn(quad: esi, scale: stack 0, transform: stack 1) -> eax ret 8]; "docs/formats/tags/ui.md";
    /// An item widget's `index`-th text widget of kind 6 (thiscall on the
    /// item; the game pushes 0, the index, 6), or 0.
    ITEM_TEXT @ 0x0022_edb8: [fn(item: ecx, kind: stack 0, index: stack 1, zero: stack 2) -> eax ret 12]; "docs/platform/audio/playstation-audio.md";
    /// The lifecycle-6 matchmaking update. ECX is its state object.
    MATCHMAKING_UPDATE @ 0x0007_06f0: [fn(state: ecx) -> al ret 0]; "docs/extensions/agent/agent-api.md";
    /// Stops QoS and unregisters the session's key. The key id is in the
    /// session at +0x1c while +0x24 is set.
    SESSION_RELEASE_KEY @ 0x0005_fb60: [fn(session: esi) ret 0]; "docs/extensions/agent/agent-api.md";
    /// The host's configuration pass over the squad session's players: each
    /// one's requested configuration becomes the effective one (in a team
    /// game the requested team, held to 0..7), and what changed bumps the
    /// membership the session sends to every console. It returns at once
    /// off the host (session `+0x741c` not 5), and while neither the
    /// membership nor the variant changed since it last ran.
    SESSION_PLAYER_CONFIGS @ 0x0006_5cb0: [fn(session: stack 0) ret 4], Optional; "docs/extensions/game/game-options-extension.md";
    /// The network session's game start: builds game options from the
    /// session in EDX and starts the game (`0x18e8b0`); AL 1 when it
    /// started. Refuses a campaign session with more than one peer
    /// (`0x6eea5`).
    SESSION_GAME_START @ 0x0006_ec80: [fn(session: edx, flag: stack 0) -> al ret 4]; "docs/live/coop/live-coop.md";
    /// The scoreboard badge's visibility (AL) and connection bar count
    /// (written to the out pointer).
    SCOREBOARD_CONNECTION_BARS @ 0x0006_8a90: [fn(stats: ebx, bars: stack 0) -> al ret 4], Optional; "docs/live/bots/bots.md";
    /// Whether a machine (its 6-byte id at EAX) is in the game, AL: 1 with
    /// no simulation or for this console's machine, else its simulation
    /// view's `+0x78` (0 with no view). The player update (`0x14d2a0`, its
    /// only caller) copies it into each player's flag bit 0, and only
    /// players with it spawn (`0x14d3a0`).
    MACHINE_IN_GAME @ 0x0006_86e0: [fn(machine: eax) -> al ret 0]; "docs/live/bots/bots.md";
    /// Gather one stored remote action into this tick's simulation update.
    SIMULATION_SLOT_ACTION @ 0x0008_4990: [fn(slot: stack 0, action: stack 1) -> al ret 8]; "docs/live/bots/bots.md";
    /// The player-control preparation (docs/apps/boot/sim-rig.md, step 3),
    /// before a frame's ticks: each local user's control update
    /// ([`PLAYER_CONTROL_UPDATE`]) writes a `0x5c` action, and `0x69040`
    /// stores them in the world's slots (a synchronous client sends its
    /// own instead, message `0x28`).
    PLAYER_CONTROL_PREPARE @ 0x0018_70a0: [fn(dt: stack 0, ticks: stack 1) ret 8]; "docs/live/coop/live-coop-clankers.md";
    /// Land arriving actions (`0x6a81c`), the actions message's receive
    /// handler (`0x85f50`) calling: for each user in `mask`, its slot by
    /// `0x6a3b0` (the machine's 6-byte id at `machine`); a slot of mode 3,
    /// a remote player's on a synchronous world, takes its `0x5c` action
    /// (`actions`, `0x5c` a user) at `+0x2c`, stamped `+0x28` with the
    /// game tick.
    REMOTE_ACTIONS_LAND @ 0x0006_a7f0: [fn(world: stack 0, machine: stack 1, mask: stack 2, actions: stack 3) ret 16]; "docs/live/coop/live-coop-clankers.md";
    /// Clear and default a game-options block (ESI). The session start
    /// calls it right after its peer and player checks.
    OPTIONS_NEW @ 0x0013_8110: [fn(options: esi) ret 0]; "docs/apps/app/level-boot.md";
    /// Whether a game-options block is valid (AL): stdcall `(options)`. The
    /// session start gives up on a game it answers false to. A campaign's
    /// wants exactly the players its "more than one player" byte promises:
    /// one without the byte, two with it.
    OPTIONS_CHECK @ 0x0013_8180: [fn(options: stack 0) -> al ret 4]; "docs/apps/app/level-boot.md";
    /// Whether the squad session is joinable (Live presence, AL); false
    /// for a campaign session (`0x63e7a`).
    SESSION_JOINABLE @ 0x0006_3e00: [fn() -> al ret 0]; "docs/live/coop/live-coop.md";
    /// The host's game-start session parameters (session in EBX, state 5
    /// only); for a campaign session it sets the peer limit to 1.
    SESSION_GAME_LIMITS @ 0x0006_e720: [fn(session: ebx) -> al ret 0]; "docs/live/coop/live-coop.md";
    /// Lobby: set the squad session's map (host only): stdcall `(campaign
    /// id)`, the map id in ESI, AL 1 when set.
    LOBBY_SET_MAP @ 0x0019_a6f2: [fn(map: esi, campaign: stack 0) -> al ret 4]; "docs/live/coop/live-coop.md";
    /// Lobby: set the squad session's game variant to the `0x130`-byte
    /// record on the stack, AL nonzero when taken: the dedicated host's
    /// call, the pause menu's Game Setup's and Quick Options' for a
    /// script variant (docs/formats/variants/rules-variants.md "Quick Options in the
    /// lobby").
    LOBBY_SET_VARIANT @ 0x0019_a728: [fn(variant: stack 0) -> al ret 4]; "docs/formats/variants/rules-variants.md";
    /// Lobby: set the squad session's campaign difficulty (AX; `0xffff`
    /// none) and, for a difficulty, clear the variant (synchronous
    /// protocol). AL 1 when set.
    LOBBY_SET_DIFFICULTY @ 0x0019_a76d: [fn(difficulty: eax) -> al ret 0]; "docs/live/coop/live-coop.md";
    /// Lobby: put the squad lobby in a mode (stdcall; 0 co-op campaign,
    /// 2 custom game): the Xbox Live menu's Custom Game row calls it with 2
    /// once its session is made (`0x23101b`), the lobby's "Switch To: Co-Op
    /// Game" with 0 (`0x2bba30`).
    LOBBY_MODE_SET @ 0x0019_9a03: [fn(mode: stack 0) ret 4]; "docs/live/coop/live-coop.md";
    /// Available Games' Create row (local and Live flags both zero for System Link).
    BROWSER_CREATE_SQUAD @ 0x0019_9df9: [fn(local: stack 0, live: stack 1) -> al ret 8]; "docs/live/live-server/dedicated-host/dedicated-host.md";
    /// Per-frame reconciliation of the local UI screen and network life cycle.
    UI_SYNC_NETWORK_SCREEN @ 0x0019_9b08: [fn() ret 0]; "docs/live/live-server/dedicated-host/dedicated-host.md";
    /// The menu leaves the squad and target, immediately or gracefully.
    UI_LEAVE_SESSIONS @ 0x0019_9e2e: [fn(immediate: stack 0) ret 4]; "docs/live/live-server/dedicated-host/dedicated-host.md";
    /// Lobby: why the game cannot start yet (stdcall, an optional float
    /// out); 9 ready, 7 the teams or co-op check (`0x19a4be`: co-op needs
    /// exactly two players, both on this console), 8 and 10 the load and
    /// countdown states. Its status line picks the text (`0x250008`).
    LOBBY_START_STATE @ 0x0019_a2ce: [fn(progress: stack 0) -> eax ret 4]; "docs/live/coop/live-coop.md";
    /// The start state's tail after a co-op check that passed: a countdown
    /// running (`>= 0`, state 10), else `LOBBY_ALL_READY` (AL: 9, else 8).
    LOBBY_COUNTDOWN @ 0x0006_4a60: [fn() -> eax ret 0]; "docs/live/coop/live-coop.md";
    /// Despite the name, not a readiness count: AL 1 when this console
    /// leads the party (session `+0x72d8` equals `+0x50`, in states 3 to
    /// 8). Start state 8's text is "Waiting for ... to start the game"
    /// (docs/live/bots/bots.md §4.2, "The start check").
    LOBBY_ALL_READY @ 0x0005_92f0: [fn() -> al ret 0]; "docs/live/coop/live-coop.md";
    /// Refresh the pregame lobby's game type picture and option lines
    /// (EAX the screen, stack 0 the current game variant or null).
    LOBBY_VARIANT_PANEL @ 0x0025_01c0: [fn(screen: eax, variant: stack 0) ret 4]; "docs/extensions/game/ui-builder.md";
    /// Show a game variant's game type picture on a bitmap widget (EAX the
    /// variant, ECX the widget or null; plain `ret`, EAX and EDX are
    /// scratch). Picks the `mp_games2` image by the record's engine index
    /// (`+0x44`), sets it through `0x2b0a14` and makes the widget visible
    /// (`+0x6e`). Called from the lobby panel (`0x2502b3`) and `0x251e8c`.
    GAME_TYPE_PICTURE @ 0x0025_0a43: [fn(variant: eax, widget: ecx) ret 0]; "docs/extensions/game/ui-builder-settings-dialog.md";
    /// The pregame lobby's input handler (ECX the screen, the event on the
    /// stack, AL handled, `ret 4`): event `+0` the kind (5 a button), `+4`
    /// the controller, `+8` the button (0 A, `0xc` Start). A or Start from
    /// a controller with a profile reaches Start Game (`0x250c30`,
    /// `0x25106c`); from one without, the profile chooser (`0x250cc3`).
    PREGAME_LOBBY_INPUT @ 0x0025_0b1e: [fn(screen: ecx, event: stack 0) -> al ret 4]; "docs/live/bots/bots.md";
    /// The squad membership's peer count. Only leave callers treat a
    /// leader with exclusively phantom opponents as alone.
    PARTY_PEER_COUNT @ 0x0019_9f34: [fn() -> eax ret 0]; "docs/live/bots/bots.md";
    /// Whether the player slot in AX is occupied in the squad membership.
    PARTY_PLAYER_VALID @ 0x0019_a951: [fn(player: eax) -> al ret 0]; "docs/live/bots/bots.md";
    /// The lobby Back or pause Leave Game has committed to leaving. The
    /// entry follows the tail jump of `UI_LEAVE_SESSIONS` at `0x199e37`.
    PARTY_LEAVE @ 0x0019_9e3c: [fn(controller: stack 0) ret 4]; "docs/live/bots/bots.md";
    /// The player accepted the matchmaking lobby's Back confirmation.
    MATCHMAKING_CANCEL_CONFIRMED @ 0x0025_2150: [fn(controller: stack 0) -> al ret 4]; "docs/live/bots/bots.md";
    /// The pregame lobby's list item handler (ECX the screen, `ret 8`),
    /// set for its rows at `0x24fb40`: stack 0 a record whose `+0` is the
    /// input event (`+4` the controller), stack 1 the row (a word: 0 Start
    /// Game, which asks the start state at `0x251051` and starts the
    /// countdown on 9). The list takes A before the screen does, so A on
    /// Start Game never reaches `PREGAME_LOBBY_INPUT` (the run
    /// 20261119-005001 started its game with no `bots: start state` line).
    LOBBY_ROW_PRESS @ 0x0025_0fb3: [fn(screen: ecx, item: stack 0, row: stack 1) -> al ret 8]; "docs/live/bots/bots.md";
    /// The per-tick player update (from `game_tick`, `0x13801f`): every
    /// player; a first spawn pending (flags byte `+2` bit 3) goes to
    /// `PLAYER_SPAWN`; the co-op respawn (`0x14cdd0`) runs inside it.
    PLAYER_UPDATE @ 0x0014_d3a0: [fn(update: stack 0) ret 4]; "docs/live/coop/live-coop.md";
    /// Spawn one player (handle): unit type, a starting location from
    /// `PLAYER_SPAWN_LOCATION`, the unit; AL 0 when no location was free.
    /// Clears the first-spawn bit (`0x14f6c1`) when it spawned.
    PLAYER_SPAWN @ 0x0014_f2e0: [fn(player: stack 0) -> al ret 4]; "docs/live/coop/live-coop.md";
    /// The tag a starting weapon value names, for the spawn's weapon pass
    /// (`0x19ef40`): 0 or over 20 the profile's own weapon, 1 none (-1),
    /// 2 a random slot of the multiplayer globals' weapon list that is not
    /// `other` (it calls itself, returning to `0x19ee18`), 3 to 20 slot
    /// `value - 3`. The pass calls it for the secondary from `0x19f03d` and
    /// `0x19f076` and for the primary from `0x19f051` and `0x19f05e`.
    STARTING_WEAPON_PICK @ 0x0019_eda0: [fn(default: stack 0, value: stack 1, other: stack 2) -> eax ret 12]; "docs/live/superbounce/pogo-stick.md";
    /// The best free starting location for a player (handle in ECX): AX the
    /// index into `scnr+0x100`, `0xffff` when every spot is blocked.
    PLAYER_SPAWN_LOCATION @ 0x0014_ef00: [fn(player: ecx, unit: stack 0, a: stack 1, b: stack 2) -> eax ret 12]; "docs/live/coop/live-coop.md";
    /// The spawn chooser's free-spot test, called only from
    /// `PLAYER_SPAWN_LOCATION` (`0x14efce`), and only for a location that
    /// weighs more than the best so far: ECX the starting location
    /// (`scnr+0x104` + `0x34` × index), EAX the unit type the player spawns
    /// as (-1 passes). AL 1 when the type's capsule fits there, 0 when
    /// something stands in it, and the chooser then keeps its best. EDI
    /// holds the chooser's player handle across the call.
    SPAWN_LOCATION_FREE @ 0x0023_bb70: [fn(location: ecx, unit: eax) -> al ret 0]; "docs/formats/rules/notes/2026-11-24-siege-spawns-and-bodies.md";
    /// Retail co-op placement: move a player (EBX) next to a position (ESI,
    /// three floats) beside an anchor unit (stack). The co-op respawn's
    /// own call is at `0x14cffd`. AL 1 when placed.
    PLAYER_PLACE_NEAR @ 0x0014_e970: [fn(player: ebx, position: esi, anchor: stack 0) -> al ret 4]; "docs/live/coop/live-coop.md";
    /// Teleport an object to a cutscene flag: the body of HaloScript
    /// `object_teleport` (`0x2a2517`) and of
    /// `volume_teleport_players_not_inside` (`0x29f641`).
    SCRIPT_TELEPORT @ 0x0029_ffb0: [fn(object: stack 0, flag: stack 1, a: stack 2, b: stack 3) ret 16], Optional; "docs/live/coop/live-coop.md";
    /// Whether the game may save a checkpoint now: the body of
    /// HaloScript `game_safe_to_save` (`0x2a9bb8`). A run of checks, among
    /// them every player's unit (`0x14df40`, `0x14deb0`) and "some player
    /// dead" (`players_globals+5`); AL 1 when safe.
    SAVE_SAFE @ 0x0022_6190: [fn() -> al ret 0]; "docs/live/coop/live-coop.md";
    /// The Live join lifecycle. Its update promotes the target squad or records
    /// the title's reason for declining the join.
    LIVE_JOIN_UPDATE @ 0x0006_fd10: [fn(context: ecx) -> al ret 0], Optional; "docs/live/live-custom-games.md";
    /// The host's answer to a join request (session in EAX, request in
    /// EDI): 0 accepts, 3 refuses unless the session state (`S+0x741c`)
    /// is 5 (the lobby), 2 for an invite-only session, 4 when full.
    SESSION_JOIN_CHECK @ 0x0006_2fe0: [fn(session: eax, request: edi) -> eax ret 0]; "docs/live/coop/live-coop.md";
    /// Build the shared game description sent in LAN discovery and Live QoS.
    SESSION_DESCRIBE @ 0x0006_4d70: [fn(description: stack 0) -> al ret 4]; "docs/live/actor-net/notes/creature-entity.md";
    /// Validate a host description before connecting. The first failure reason
    /// lives at context +0x104. Both the browser and accepted invites call it.
    SESSION_CHECK_DESCRIPTION @ 0x0006_f2b0: [fn(description: esi, context: edi, players: stack 0) ret 4]; "docs/live/actor-net/notes/creature-entity.md";
    /// Encode message 8, including its 16-bit version word.
    SESSION_WRITE_JOIN_REQUEST @ 0x000a_cc20: [fn(stream: stack 0, size: stack 1, message: stack 2) ret 12]; "docs/live/actor-net/notes/creature-entity.md";
    /// Dispatch decoded message 8 to its session before checking or queueing
    /// the inner request.
    SESSION_RECEIVE_JOIN_REQUEST @ 0x0009_4100: [fn(network: ecx, message: esi, peer: stack 0) ret 4]; "docs/live/actor-net/notes/creature-entity.md";
    /// Sync-server: start sending the game state to a joining client's
    /// view (EAX): compress the block and queue the join and state pieces
    /// ahead of its updates. AL 1 when queued.
    SIM_JOIN_SEND_STATE @ 0x0008_62e0: [fn(view: eax) -> al ret 0], Optional; "docs/live/coop/live-coop.md";
    /// Sync-client: the synchronous-join message (view in EDI, the
    /// server's update number on the stack). AL 1 when taken.
    SIM_JOIN_RECEIVE @ 0x0008_5dc0: [fn(view: edi, update: stack 0) -> al ret 4], Optional; "docs/live/coop/live-coop.md";
    /// Sync-client: the last (empty) game-state piece: decompress what
    /// arrived (`length` bytes) into the game-state block. AL 1 when it
    /// came to `0x3fe000` bytes.
    SIM_STATE_RECEIVED @ 0x0006_aa20: [fn(world: edi, length: stack 0) -> al ret 4], Optional; "docs/live/coop/live-coop.md";
    /// The frame's update-record run outside the tick, after sound: when the
    /// session is due an update (`0x835c0`), the build, the apply and the
    /// close over a record on the stack, with no phases between.
    RECORD_UPDATE_IDLE @ 0x0006_81e0: [fn() ret 0]; "docs/retail/engine-map/network.md";
    /// Apply one update record (stack): player entries, the player-set
    /// change (`+0xDD0`, mask `+0xDD4`), events, the save flag (`+0x403C`).
    SIM_UPDATE_APPLY @ 0x0006_83a0: [fn(update: stack 0) ret 4], Optional; "docs/live/coop/live-coop.md";
    /// Synchronous: send this console's player actions for the tick to
    /// the machine that builds the updates (message `0x28`, `0x180`
    /// bytes, up to four local players).
    SIM_ACTIONS_SEND @ 0x0008_5fc0: [opaque], Optional; "docs/live/coop/live-coop.md";
    /// Encode a synchronous 0x28 after the sender has admitted it to the channel.
    SIM_ACTIONS_ENCODE @ 0x000b_2790: [fn(stream: stack 0, size: stack 1, actions: stack 2) ret 12], Optional; "docs/live/coop/live-coop.md";
    /// Synchronous: a peer's actions arrived (from the `0x28` handler
    /// `0x949d0`).
    SIM_ACTIONS_RECEIVE @ 0x0008_5f50: [opaque], Optional; "docs/live/coop/live-coop.md";
    /// Synchronous: send one tick's update record to one peer's view
    /// (message `0x27`; queued instead while that view is joining).
    SIM_UPDATE_SEND @ 0x0008_60b0: [opaque], Optional; "docs/live/coop/live-coop.md";
    /// Synchronous: an update arrived; run the ticks it allows (from the
    /// `0x27` handler `0x94990`).
    SIM_CATCH_UP @ 0x0006_98e0: [opaque], Optional; "docs/live/coop/live-coop.md";
    /// Save the game state (checkpoint): the save callbacks, then the
    /// writer `0x2151f0`.
    GAME_STATE_SAVE @ 0x0012_3e20: [opaque], Optional; "docs/runtime/checkpoints.md";
    /// The checkpoint writer, after the four save callbacks. AX holds
    /// the destination slot and the source arena has yet to be copied. Its one
    /// caller pushes nothing and reads no answer.
    GAME_STATE_WRITE_SLOT @ 0x0021_51f0: [fn(slot: ax) ret 0], Optional; "docs/runtime/checkpoints.md";
    /// Revert the game state to a saved slot.
    GAME_STATE_REVERT @ 0x0012_3f60: [opaque], Optional; "docs/runtime/checkpoints.md";
    /// Restore the whole game state from a saved image (header checked).
    GAME_STATE_RESTORE @ 0x0012_4380: [opaque], Optional; "docs/runtime/checkpoints.md";
    /// Run the state callbacks after a save, revert or full restore. On
    /// the full restore path AL still holds the bulk read's result here. EBX
    /// holds the flags it pushes for each of the twenty callbacks; its callers
    /// push nothing.
    GAME_STATE_FINISH_CALLBACKS @ 0x0019_9540: [fn(flags: ebx) ret 0], Optional; "docs/runtime/checkpoints.md";
    /// Switch the structure BSP (prepare, dispose, load, publish): stdcall
    /// `(bsp, unload)`, the index an `i16` in the first word, `unload`
    /// (a byte) whether the old BSP's tag data is released. Returns at
    /// once, AL 1, when `bsp` is both the loaded BSP (`0x4686c4`) and the
    /// active one (game globals `+2`), so it cannot rebuild the active BSP
    /// in place; [`STRUCTURE_BSP_DEACTIVATE`] then
    /// [`STRUCTURE_BSP_ACTIVATE`] do (docs/apps/studio/realtime-edits.md,
    /// "Collision").
    BSP_SWITCH @ 0x0011_c1b0: [fn(bsp: stack 0, unload: stack 1) -> al ret 8], Optional; "docs/apps/app/level-boot.md";
    /// The new-map driver: stdcall `(options)`, `ret 4`. `_controlfp`, the
    /// globals' loading byte (`+0`) set, `0x137dd0` copies the options, then
    /// each game system's new-map callback (the lifecycle table's column 2,
    /// `0x440de0 + 0x24 n`, first to last); the loading byte is cleared and
    /// the loaded byte (`+1`) set (docs/engine/engine/world-teardown.md, "The drivers").
    GAME_NEW_MAP @ 0x0013_7ca0: [fn(options: stack 0) ret 4], Optional; "docs/engine/engine/world-teardown.md";
    /// The dispose-map driver: the globals' byte `+0x1120` cleared, each game
    /// system's dispose-map callback (column 3, `0x440de4 + 0x24 n`, last to
    /// first), then the loaded byte (`+1`) cleared.
    GAME_DISPOSE_MAP @ 0x0013_7d00: [fn() ret 0], Optional; "docs/engine/engine/world-teardown.md";
    /// Each game system's dispose-from-old-structure-BSP callback (the
    /// lifecycle table's column 5, `0x440dec + 0x24 n`, last to first),
    /// then the active BSP (game globals `+2`) set to -1. `BSP_SWITCH`
    /// calls it when the active BSP changes (`0x11c23a`).
    STRUCTURE_BSP_DEACTIVATE @ 0x0013_7da0: [fn() ret 0], Optional; "docs/apps/studio/realtime-edits.md";
    /// Clears three `0x40`-byte tables of the game globals (`+0x1138`,
    /// `+0x1178`, `+0x11b8`), sets the active BSP (`+2`) to the loaded one
    /// (`0x4686c4`) and runs each game system's
    /// initialize-for-new-structure-BSP callback (column 4, `0x440de8 +
    /// 0x24 n`): physics builds its Havok world over the structure
    /// (`0x1c2690`), objects find their locations again (`0xb6bb0`).
    /// `BSP_SWITCH` calls it last (`0x11c345`).
    STRUCTURE_BSP_ACTIVATE @ 0x0013_7d40: [fn() ret 0], Optional; "docs/apps/studio/realtime-edits.md";
    /// Routes on the object's state word (`+0x134` of the datum the handle
    /// in EAX names): zero tail-jumps to `0x28fc50`, one calls `0x295210`
    /// with the handle in EBX, anything else returns.
    OBJECT_STATE_THUNK_A @ 0x0021_1600: [fn(object: eax, arg: stack 0) ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// As [`OBJECT_STATE_THUNK_A`] with the handle in EDX: zero calls `0x28fd00`
    /// (ESI the handle), one tail-jumps to `0x2952e0`.
    OBJECT_STATE_THUNK_B @ 0x0021_1640: [fn(object: edx) ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The handle in ECX: a zero state calls `0x290190` (ESI the argument).
    OBJECT_STATE_THUNK_C @ 0x0021_1680: [fn(object: ecx, arg: stack 0) ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The handle in ECX: a zero state calls `0x28fe50` with it.
    OBJECT_STATE_THUNK_D @ 0x0021_16c0: [fn(object: ecx, arg: stack 0) ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The collision BSP's volume search: builds the search context on its frame, clears the result's counts and walks the 3D tree from the root (`0x1ddea0`); EAX is 1 when a leaf, surface or edge is listed.
    COLLISION_VOLUME_SEARCH @ 0x001d_de10: [fn(bsp: eax, count: ecx, mask: edx, out: esi, center: stack 0, radius: stack 1) -> eax ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The volume search's sphere walk of the 3D tree: straddled planes are recorded and both children walked; a leaf is listed and its 2D references on a recorded plane are walked with `0x1de220`.
    COLLISION_VOLUME_TREE @ 0x001d_dea0: [fn(context: stack 0, node: stack 1) ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The collision BSP's plane-tree walk for a volume: a leaf (bit 15 of the node word) goes to `0x1de2c0`; a plane node's front side recurses and its back side iterates, each while the radius reaches it.
    COLLISION_VOLUME_WALK @ 0x001d_e220: [fn(context: stack 0, node: stack 1) ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Allocates the collision reference lists' heads array through the list manager's vtable (`0x510c2c`) and initialises it and the node pool (`0x4f55d8`, `0x4f55d4`).
    COLLISION_LIST_INIT @ 0x001d_ed00: [fn() ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Allocates a node from the pool (pruning the lists once when it is full) and clears the head it names.
    COLLISION_LIST_RESET @ 0x001d_ed60: [fn() ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Allocates a node, links it at the front of the head in EAX with the stack argument, and counts it.
    COLLISION_LIST_PUSH @ 0x001d_edb0: [fn(head: eax, value: stack 0) ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Finds the value in ECX in the head in EAX and unlinks it; AL is 1 when it was found.
    COLLISION_LIST_REMOVE @ 0x001d_ee00: [fn(head: eax, value: ecx) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Stores a node's successor handle to the word at EAX (`-1` for no node) and advances it.
    COLLISION_LIST_FIRST @ 0x001d_ee50: [fn(out: eax, node: ecx) -> eax ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Advances the handle EBX points at to its node's successor; EAX is the node's value (`-1` for none).
    COLLISION_LIST_NEXT @ 0x001d_ee80: [fn(cursor: ebx) -> eax ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Visits every used node of the heads' array and recycles the empty heads' lists.
    COLLISION_LIST_PRUNE @ 0x001d_eed0: [fn() ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The count of a head's objects whose flags byte (`+0x10a`) has bit 2 clear, in AX.
    COLLISION_LIST_COUNT @ 0x001d_efb0: [fn(head: eax) -> eax ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Validates the variant in EAX (`0x2161d0`), then re-checks a stack copy
    /// (`0x19d650`); skipped when EDX is `-1`.
    VARIANT_CHECK @ 0x0021_2bc0: [fn(variant: eax, index: edx) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Copies the variant in EAX to the stack, `0x19d650`, then `0x216240`
    /// stores it; skipped when the index is `-1`.
    VARIANT_SAVE @ 0x0021_2ec0: [fn(variant: eax, index: stack 0) -> al ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// `0x19d650` then `0x2173d0` over the variant in EAX; skipped when ECX
    /// is `-1`.
    VARIANT_LOAD @ 0x0021_2f10: [fn(variant: eax, index: ecx, arg: stack 0) -> al ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Closes the handle at `0x470024` (`0x2d67c7`) and resets it to `-1`;
    /// AL is 1 when the close returned zero.
    HANDLE_CLOSE @ 0x0021_3380: [fn(arg: eax) -> al ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Clears the flag bytes of a record.
    RECORD_FLAGS_CLEAR @ 0x0021_35c0: [fn(record: eax) ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Refreshes the full-screen notice surface (`0x51ea04`) after a
    /// language change: releases the old surface, allocates and fits a new
    /// one when none stands, and shows the notice when either slot's test
    /// (`0x23e400`) answers.
    DISPLAY_REFRESH @ 0x0021_33a1: [fn() ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Centres the notice surface on 640 x 480: its size from `0x21350e`,
    /// the rect `(top, left, bottom, right)` handed to `0x13d50`; an empty
    /// rect when no surface or size is there.
    DISPLAY_CENTRE @ 0x0021_3484: [fn() ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The collision-model tag's post-process: for each region and
    /// permutation, `0x246c60` builds one Havok slot per BSP physics block
    /// (docs/formats/tags/collision.md, "BSP physics").
    COLLISION_MODEL_POSTPROCESS @ 0x0021_22b0: [fn(tag: eax) ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Whether the object (EDX) carries bit `arg` in the bit table of the
    /// record row ECX names (`-1` passes every object); AL is the answer.
    OBJECT_FILTER @ 0x0021_1830: [fn(key: ecx, object: edx, bit: stack 0) -> al ret 4], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Collects the objects of a query (EDX) that pass the object filter and
    /// the row bit test into the output array; EAX is the count copied, up to
    /// the capacity.
    OBJECT_COLLECT @ 0x0021_16f0: [fn(query: edx, filter: stack 0, mode: stack 1, test: stack 2, out: stack 3, capacity: stack 4) -> eax ret 20], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The per-tick update of the effect table: each live entry's three
    /// scalars random-walk and clamp, and its direction is rebuilt (x87
    /// `fpatan`, `fsqrt`, `fcos`, `fsin`); the entry count is published.
    EFFECT_TABLE_UPDATE @ 0x0021_18c0: [fn() ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The offset an effect entry (AX) places on an object: the output vector
    /// in EDI, the object handle word and a flag byte on the stack.
    EFFECT_OFFSET @ 0x0021_1b70: [fn(entry: eax, out: edi, object: stack 0, flags: stack 1) ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// A point on a curve through four control points (EAX, EDX, ECX, ESI);
    /// the output vector, two knot spacings and the parameter on the stack.
    CURVE_POINT @ 0x0021_2100: [fn(p0: eax, p1: edx, p2: ecx, p3: esi, out: stack 0, a: stack 1, b: stack 2, t: stack 3) ret 16], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Finds a game variant by name across the nine variant kinds; AL is 1
    /// when found. An empty name with a record asks for the built-in default.
    VARIANT_FIND @ 0x0021_2c20: [fn(name: stack 0, record: stack 1, handle: stack 2) -> al ret 12], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The built-in default of one game type kind (EDI, `0..=0x1b`) into the
    /// variant record in ESI.
    VARIANT_DEFAULTS @ 0x0021_2f40: [fn(record: esi, kind: edi) ret 0], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// The slide sweep: moves the position vector in EAX along the surfaces
    /// a swept sphere meets, up to three rounds of the segment test
    /// (`0x1697c0`), folding each contact into the position, the velocity
    /// and the step left, or resolving it (`0x11bed0`) when no round runs.
    /// Ten stack arguments; EAX is the contact flags.
    SLIDE_SWEEP @ 0x0021_1060: [fn(position: eax, a0: stack 0, params: stack 1, a2: stack 2, a3: stack 3, a4: stack 4, a5: stack 5, a6: stack 6, a7: stack 7, a8: stack 8, step: stack 9) -> eax ret 40], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// Builds a game variant from its type's template: the type in ECX, the
    /// variant name at stack 1 (the first stack word is unused). Looks the
    /// slot up (`0x215c00`), fills a `0x130`-byte record from the template
    /// for types 1, 2, 5, 6, 9, 10 and 11, seals and saves it (`0x212ec0`),
    /// and discards the slot (`0x215e60`) when the save fails. EAX is the
    /// slot, or `-1`.
    VARIANT_TEMPLATE @ 0x0021_2380: [fn(kind: ecx, unused: stack 0, name: stack 1) -> eax ret 8], Optional; "docs/engine/sim-collision/collision-queries.md";
    /// HaloScript `cinematic_start`.
    CINEMATIC_START @ 0x002a_9740: [opaque], Optional; "docs/apps/app/level-boot.md";
    /// HaloScript `cinematic_stop`.
    CINEMATIC_STOP @ 0x002a_9760: [opaque], Optional; "docs/apps/app/level-boot.md";
    /// The level select's list: one campaign's map ids from the start-level
    /// list, sorted, into the data array (stdcall `(array, campaign id)`).
    /// 1.0 asks for campaign 1 only (`0x19c190`).
    CAMPAIGN_LEVEL_LIST @ 0x0019_c6d0: [fn(array: stack 0, campaign: stack 1) ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    CAMPAIGN_OPTIONS_LIST @ 0x002b_14dc: [fn(list: ebx, player: stack 0) -> eax ret 4]; "docs/games/h1-runtime/campaign-picker.md";
    /// Campaign Options list slot 19: the number of item widgets to link.
    /// Retail returns the active row count from the list's datum array.
    CAMPAIGN_OPTION_ITEM_COUNT @ 0x002b_160c: [fn(list: ecx) -> eax ret 0]; "docs/games/h1-runtime/campaign-picker.md";
    CAMPAIGN_OPTION_TEXT @ 0x002b_1613: [fn(list: ecx, item: stack 0, arg: stack 1) ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    CAMPAIGN_OPTION_CHOSEN @ 0x002b_166d: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    PROFILE_LAST_MAP @ 0x0019_10d9: [fn() -> eax ret 0]; "docs/games/h1-runtime/campaign-picker.md";
    PROFILE_CHECKPOINT_SET @ 0x0019_048c: [fn(slot: stack 0) ret 4]; "docs/games/h1-runtime/campaign-picker.md";
    CAMPAIGN_CHECKPOINT_POLL @ 0x002b_178e: [fn(list: ecx) ret 0]; "docs/games/h1-runtime/campaign-picker.md";
    CAMPAIGN_OPTION_HELP @ 0x002b_18b7: [fn(list: eax) -> eax ret 0]; "docs/games/h1-runtime/campaign-picker.md";
    CHECKPOINT_QUEUE_READ @ 0x002a_da70: [fn(path: eax) -> eax ret 20]; "docs/games/h1-runtime/campaign-picker.md";
    CHECKPOINT_QUEUE_WRITE @ 0x002a_dec0: [fn(path: eax) -> eax ret 20]; "docs/games/h1-runtime/campaign-picker.md";
    /// The menu's campaign start: options from the selection globals
    /// `0x54e7c0`-`0x54e7c8`, the level looked up by `(campaign, map)`.
    CAMPAIGN_START @ 0x0023_643f: [fn() ret 0]; "docs/games/h1-runtime/campaign-picker.md";
    /// The next level of a campaign: the smallest map id above `map` with
    /// that campaign id in the start-level list (stdcall, EAX, -1 none).
    /// The game-won path (`0x18e960`) and `0x163610` ask it.
    NEXT_LEVEL @ 0x0019_c440: [fn(campaign: stack 0, map: stack 1) -> eax ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    /// The start-level record of `(campaign, map)`: the first with both ids
    /// in the loaded globals' start-level list (stdcall, EAX, 0 none). Some
    /// callers pass campaign 1 whatever the map: the level select's press
    /// (`0x2c5118`), which faults on 0, and Continue (`0x199ab7`).
    CAMPAIGN_LEVEL_LOOKUP @ 0x0019_c270: [fn(campaign: stack 0, map: stack 1) -> eax ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    /// A finished level raises one slot's profile progress for a difficulty
    /// to map id ESI (stdcall `(slot, difficulty)`).
    PROGRESS_RAISE @ 0x0019_043f: [fn(map: esi, slot: stack 0, difficulty: stack 1) ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    /// The last level started (map id EAX) into every signed-in profile and
    /// `0x510840`.
    LAST_LEVEL_SET @ 0x0019_040d: [fn(map: eax) ret 0]; "docs/games/h1-runtime/campaign-picker.md";
    /// The localized level-select record, looked up by map id alone.
    CAMPAIGN_LEVEL_UI @ 0x0019_c1f0: [fn(map: stack 0) -> eax ret 4]; "docs/games/h1-runtime/campaign-picker.md";
    /// A level-select press, before the native checkpoint and preload paths.
    LEVEL_SELECT_CHOSEN @ 0x002c_509c: [fn(list: ecx, chain: stack 0, row: stack 1) ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    /// The level select screen's constructor (thiscall; the lobby's passes
    /// 1 in its second argument). Sets `0x54e7c0` to 1.
    LEVEL_SELECT_NEW @ 0x002c_4ea0: [fn(screen: ecx, a: stack 0, lobby: stack 1) -> eax ret 8]; "docs/games/h1-runtime/campaign-picker.md";
    /// The highest map id the signed-in profiles finished, any difficulty
    /// (EAX, -1 for none).
    PROGRESS_MAX @ 0x0019_0565: [fn() -> eax ret 0]; "docs/games/h1-runtime/campaign-picker.md";
    /// Fill a screen request (ECX): the player mask, two words and the
    /// loader; `OPEN_SCREEN` and the menus' own opens call it.
    SCREEN_REQUEST @ 0x0014_9f49: [fn(request: ecx, mask: stack 0, a: stack 1, b: stack 2, loader: stack 3) ret 16]; "docs/games/h1-runtime/campaign-picker.md";
    /// The action assembled for a local or remote slot becomes the unit's control.
    PLAYER_ACTION_TO_UNIT_CONTROL @ 0x0015_05f0: [fn(player: eax, unit: stack 0, action: stack 1) ret 8]; "docs/engine/sim-rewrite.md";
    PLAYER_NEUTRAL_UNIT_CONTROL @ 0x0015_0790: [fn(unit: edi) ret 0]; "docs/engine/sim-rewrite.md";
    PLAYER_LOOK_CURVE @ 0x0018_5b30: [fn(samples: esi, count: eax, axis: stack 0) ret 4]; "docs/engine/sim-rewrite.md";
    HUD_SEATS_UPDATE @ 0x0013_91ed: [fn() ret 0]; "docs/engine/sim-rewrite.md";
    HUD_SEAT_UPDATE @ 0x0013_a838: [fn(user: stack 0) ret 4]; "docs/engine/sim-rewrite.md";
    AIM_TARGET_UPDATE @ 0x001a_4900: [fn(user: eax, state: ebx, follow: stack 0) ret 4]; "docs/extensions/game/aim-assist.md";
    AIM_TARGET_SEARCH @ 0x001a_5370: [fn(camera: ecx, params: stack 0, direction: stack 1, unit: stack 2, team: stack 3, output: stack 4) ret 20]; "docs/extensions/game/aim-assist.md";
    AIM_TARGET_COMPARE @ 0x001a_66f0: [fn(lhs: stack 0, rhs: stack 1) -> eax ret 0]; "docs/extensions/game/aim-assist.md";
    SEAT_SHOT_AIM @ 0x001a_4c00: [fn(direction: eax, origin: ebx, player: stack 0, aim: stack 1, hand: stack 2) -> al ret 12]; "docs/extensions/game/aim-assist.md";
    /// One local player's control update (look input to the player's
    /// action): stdcall, the local user index first of five stack words,
    /// the player's local controller index (player `+0x24`) in EDX. Its
    /// only caller is `0x186ab0` (`0x186b16`), which `0x1870a0` runs for
    /// each bound local user. Reads slowdown and follow at
    /// `0x18622b` and calls the aim-assist search `0x1a4900` at `0x1861a1`.
    PLAYER_CONTROL_UPDATE @ 0x0018_5be0: [fn(user: stack 0, controller: edx) ret 0x14]; "docs/extensions/game/aim-assist.md";
    /// One bound local user's action (stdcall): the control update, the
    /// input-block, weapon, grenade and zoom state, the interaction
    /// search and the 0x5c-byte action at `out`. `0x1870a0` calls it for
    /// each bound local user, and the phantom action build for each
    /// phantom.
    PLAYER_ACTION_BUILD @ 0x0018_6ab0: [fn(player: stack 0, dt: stack 1, dt2: stack 2, out: stack 3) ret 0x10]; "docs/live/sim-bench/sim-phantom-build.md";
    /// The weapons, vehicles, bipeds and controls in reach of the
    /// player's unit, tested into the 0xc-byte record at `out`; under
    /// `0x186ab0` (`0x186f0a`).
    PLAYER_INTERACTION_SEARCH @ 0x0015_1110: [fn(player: stack 0, out: stack 1) ret 8]; "docs/live/sim-bench/sim-phantom-build.md";
    /// Gather script action-test flags and consume the controls claimed by a script.
    PLAYER_ACTION_TEST_UPDATE @ 0x0018_7b30: [fn(packet: ecx, actions: eax) ret 0]; "docs/games/h1-runtime/script-builtins.md";
    /// The aim-assist parameters of a unit's held weapons, from the weapon
    /// tags (aim cone and pull angles and ranges, zoom applied):
    /// unit in ECX, the 0x24-byte result at ESI (kept to the return), zoom
    /// level on the stack, AL whether there is one. Callers: the local
    /// aim-assist search `0x1a4900` (`0x1a49a1`) and the shot aim
    /// `0x1a4c00` (`0x1a4cbf`, from the barrel fire `0x104150`).
    AIM_ASSIST_PARAMS @ 0x001a_50a0: [fn(unit: ecx, out: esi, zoom: stack 0) -> al ret 4]; "docs/extensions/game/aim-assist.md";
    /// The players screen's (`0x1e`) button event for a controller with no
    /// profile: the screen pushed, the event record in ESI (`+4` the
    /// controller, `+8` the button: 0 A, `0xc` Start). A or Start starts
    /// the profile pick (`0x1905bf`). Called from the screen's handler
    /// `0x252ad7`.
    PLAYERS_SCREEN_UNJOINED @ 0x0025_2a67: [fn(screen: stack 0, event: esi) -> al ret 4]; "docs/live/bots/bots.md";
    /// The players screen's (`0x1e`) per-frame update (vtable `0x45a490`
    /// slot 3, thiscall, plain `ret`; from the window update `0x2358b9`):
    /// for each port it lays out the pane. A port is "joined" (name, no
    /// prompt) when its controller handle (`0x4e61cc`, `0x18f8b8`) is
    /// non-zero and its slot has a profile (`+0` bit `0x10`); with a
    /// controller and no profile it says "PRESS A TO JOIN" (`0x0f00028a`),
    /// with none "CONNECT CONTROLLER" (`0x1100028b`). Ends in the children's
    /// update `0x22e391`.
    PLAYERS_SCREEN_UPDATE @ 0x0025_2554: [fn(screen: ecx) ret 0]; "docs/live/bots/bots.md";
    /// Signs a profile into a local player slot: the slot index, the
    /// 0x1e0-byte profile block it copies to the slot's `+0x18`, and the
    /// profile file (-1 for none, so nothing is saved). Sets the slot's
    /// `0x10` flag and builds the controls table (`0x190c34`).
    PROFILE_SIGN_IN @ 0x0018_fb34: [fn(slot: stack 0, block: stack 1, file: stack 2) ret 12]; "docs/live/bots/bots.md";
    /// Signs the profile out of local player slot EAX: closes its saved
    /// file when it has one (`+0x1f8` not -1, `0x2172a0`), zeroes the
    /// 0x1e0-byte block at `+0x18`, clears the slot's `0x10` flag and sets
    /// `+0x1f8` to -1. Does nothing when the flag is clear. Callers
    /// `0x190d76`, `0x24b7c8`.
    PROFILE_SIGN_OUT @ 0x0018_fc08: [fn(slot: eax) ret 0]; "docs/live/bots/bots.md";
    /// Signs local player slot EAX out altogether, as the profile UI's
    /// sign-out (`0x24b807`) and a failed host logon's (`0x190186`, at
    /// `0x1901e7`) do: leaves Xbox Live (`0x190da5`: clears the `0x20` flag
    /// and the account record at `+0x470`), frees the slot's local user
    /// (`+4`, `0x64690` zeroes its `0xd0`-byte entry at `0x4cd904`), signs
    /// the profile out (`PROFILE_SIGN_OUT`), then zeroes the flags, the
    /// player id at `+8` and the name at `+0xc1c` and sets `+4` and `+0x14`
    /// to -1. With its local user gone the squad session's local-player
    /// pass (`0x65770`, status 0) takes the slot's player out of the
    /// session. Callers `0x18f5c6`, `0x1901e7`, `0x1906be`, `0x24b807`,
    /// `0x24ba16`, `0x24ba5a`.
    SLOT_SIGN_OUT @ 0x0019_0d4b: [fn(slot: eax) ret 0]; "docs/live/bots/bots.md";
    /// Allocates a one-shot sound. The sound table answers its start path (`0x21d110`); no hook runs here.
    SOUND_IMPULSE_ALLOCATE @ 0x0012_6000: [fn(tag: stack 0, channel: stack 1, source: stack 2, rule: stack 3) -> eax ret 16]; "docs/games/h1/assets/sounds.md";
    /// Stops the sound instance in EBX: it runs the owner's callback and starts the fade
    /// (`+0xb0`..`+0xb8`). Called by the script stop, the retrigger of a playing line
    /// (`0x189f1f`) and the object code. A handle that is not in the pool is ignored.
    SOUND_STOP_INSTANCE @ 0x0012_6360: [fn(instance: ebx) ret 0]; "docs/engine/sim-sound/sound-sim.md";
    /// Chooses the channel for a due instance. The low word of EAX is -1 when no channel is available.
    SOUND_CHOOSE_CHANNEL @ 0x0012_8700: [fn(instance: stack 0, reason: stack 1) -> eax ret 8]; "docs/platform/dsound/dsound.md";
    /// Unbinds the channel and notifies the owner before freeing the instance.
    SOUND_FINISH_INSTANCE @ 0x0012_7320: [fn(instance: eax, reason: stack 0) ret 4]; "docs/platform/dsound/dsound.md";
    /// Drops the instance's companion and returns its salted slot to the sound pool.
    SOUND_FREE_INSTANCE @ 0x0012_7390: [fn(instance: edi) ret 0]; "docs/platform/dsound/dsound.md";
    /// Walks a block of predicted resources in the requested prediction mode.
    PREDICT_RESOURCES @ 0x0016_e5e0: [fn(mode: edi, resources: stack 0) -> al ret 4], Optional; "docs/live/sim-bench/sim-budget.md";
    /// Smooth a mix-in's position, obstruction and occlusion.
    SOUND_SUBMIX_UPDATE @ 0x0022_0e00: [fn(source: edi, slot: stack 0) ret 4], Optional; "docs/platform/dsound/dsound.md";
    /// Sets source reverb and filter parameters on a DirectSound submix buffer.
    SOUND_SUBMIX_FX @ 0x0022_11e0: [fn(submix: eax, room: stack 0) ret 4], Optional; "docs/live/sim-bench/sim-budget.md";
    /// Convert the submix filter cutoff to its coefficient word.
    SOUND_SUBMIX_CUTOFF @ 0x0021_e270: [fn(frequency: stack 0) ret 4], Optional; "docs/platform/dsound/dsound.md";
    /// Convert the submix filter resonance to its coefficient word.
    SOUND_SUBMIX_RESONANCE @ 0x0021_e2d0: [fn(resonance: stack 0) ret 4], Optional; "docs/platform/dsound/dsound.md";
    /// Construct the spatial descriptor consumed by the channel mixer.
    SOUND_CHANNEL_SPATIAL @ 0x0012_9aa0: [fn(channel: eax, gain: stack 0, output: stack 1) ret 8], Optional; "docs/platform/dsound/dsound.md";
    /// Gather the sound instance parameters and submit the channel update.
    SOUND_CHANNEL_UPDATE @ 0x0012_8ca0: [fn(channel: stack 0, gain: stack 1, listener: stack 2) ret 12], Optional; "docs/engine/sim-rewrite.md";
    /// Collect a listener's cluster ambience candidates.
    SOUND_CLUSTER_AMBIENCE @ 0x0018_d730: [fn(bsp: stack 0, cluster: stack 1, position: stack 2, fallback_radius: stack 3, palettes: stack 4, gains: stack 5, portals: stack 6, clusters: stack 7, count: stack 8) ret 36], Optional; "docs/formats/tags/structure-bsp.md";
    /// Compare two candidate distances during ambience selection.
    SOUND_AMBIENCE_FARTHER @ 0x0018_ae50: [fn(a: stack 0, b: stack 1, distances: stack 2) -> eax ret 12], Optional; "docs/formats/tags/structure-bsp.md";
    /// The sound frame service, once a frame after the render: among
    /// other things, one listener per mapped local user (`0x125c93`).
    SOUND_UPDATE @ 0x0012_5b40: [fn() ret 0]; "docs/retail/engine-map/README.md";
    /// The announcer queue's update: counts the head line's delay down,
    /// plays it when the delay runs out, and takes the next line once the
    /// one playing has finished (`announcer_queue`). Skipping it holds
    /// every queued line where it is.
    ANNOUNCER_QUEUE_UPDATE @ 0x0023_f000: [fn() ret 0]; "docs/platform/audio/audio.md";
    /// The sound listeners' update (stdcall, one argument, `ret 4`): for
    /// each local user mapped (`[0x4e8c20] + 0xc`) it sets the user's
    /// listener from its camera and marks it active (the byte at
    /// `[SOUND_GLOBALS] + 0x8e + 0x48 * user`). An unmapped user's active
    /// byte is left alone.
    /// Called from `SOUND_UPDATE` and from the per-frame effect update.
    SOUND_LISTENERS_UPDATE @ 0x0012_7400: [fn(arg: stack 0) ret 4]; "docs/live/bots/bots.md";
    /// Whose own sound is this (stdcall, `ret 12`): when `*kind` is 1 (a
    /// positioned sound), walks the four local users (`[0x4e8c20] + 0xc`)
    /// and, for the first mapped one in first person (`0x155760`) whose
    /// player's unit is `object` or carries it (`0xbafb0`), sets `*kind`
    /// to 0 (a plain sound, no position: heard in that user's ears) and
    /// `*user` (when not null) to the user. Called when a sound starts on
    /// an object: `0x1890e5`, `0x18935f`, `0x189441`, `0x18cf76`,
    /// `0x18d4dc`, on the game thread (the object and effect updates and the
    /// per-frame update `0x18c060`).
    SOUND_OWNER_USER @ 0x0018_d4f0: [fn(object: stack 0, kind: stack 1, user: stack 2) ret 12]; "docs/live/bots/bots.md";
    /// Start a spatial sound at an object marker. Returns the sound instance.
    SOUND_START_AT_MARKER @ 0x0018_91d0: [fn(marker: eax, object: esi, parameters: stack 0) -> eax ret 4]; "docs/live/actor-net/ai-networking.md";
    // The sound manager's outside entries: each has a Rust body on every
    // run (docs/engine/sim-sound/sound-instances.md, "Entries").
    /// Make the sound manager: globals, the instance pool, channels, loops, the start layer.
    SOUND_MANAGER_CREATE @ 0x0012_53d0: [fn() ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Drop the sound manager: every global back to 0.
    SOUND_MANAGER_DISPOSE @ 0x0012_5600: [fn() ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Dispose the sound manager's map state: every sound fades and ends, the looping sounds and companions are deleted.
    SOUND_MAP_DISPOSE @ 0x0012_57b0: [fn() ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// A structure BSP loaded: every spatial sound finds its BSP location again, the listeners their leaf.
    SOUND_BSP_LOADED @ 0x0012_5920: [fn() ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Ask the sound cache for a tag's first permutation (`0x218850`, mode 2).
    SOUND_PREFETCH @ 0x0012_5f10: [fn(tag: edx) ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Start a sound from a request record: the gate, the promotion rule, then the admission.
    SOUND_START_RECORD @ 0x0021_d110: [fn(record: eax, tag: stack 0) -> eax ret 4]; "docs/engine/sim-sound/sound-instances.md";
    /// Walk the start layer (`[0x51ebe0]`): free finished starts, play delayed ones.
    SOUND_STARTS_UPDATE @ 0x0021_d390: [fn() ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Make a start layer record for a tag.
    SOUND_START_LAYER_NEW @ 0x0021_d2c0: [fn(tag: ecx, scale: xmm0, arg: stack 0) -> eax ret 4]; "docs/engine/sim-sound/sound-instances.md";
    /// Stop a start layer record: stopping, its stop components run (mode 2), then done.
    SOUND_START_LAYER_PLAY @ 0x0021_d360: [fn(start: ecx) ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Run a start layer record: the gate, the admission or the looping sound.
    SOUND_START_LAYER_RUN @ 0x0021_d630: [fn(start: stack 0, mode: stack 1) -> eax ret 8]; "docs/engine/sim-sound/sound-instances.md";
    /// Finish every sound instance with reason `0xA`.
    SOUND_STOP_ALL @ 0x0012_6400: [fn() ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// The sound manager's save and revert callback (the 20-entry list at `0x46e348`, walked by `0x199540` with the revert's flags): unpause, delete the start rows, finish the sounds, flush the driver, reset the pause time, environment and dialogue words. Flag bit 5 applies the class rules, bit 6 spares class `0x26`.
    SOUND_STOP_FLAGS @ 0x0012_64c0: [fn(flags: stack 0) ret 4]; "docs/engine/sim-sound/sound-instances.md";
    /// Choose the background ambience sounds from a candidate list (sound globals `+0x1ac`).
    SOUND_AMBIENCE_SELECT @ 0x0012_6660: [fn(candidates: eax) ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Set the sound environment: current, previous and blend at sound globals `+0x1f8`.
    SOUND_ENVIRONMENT_SET @ 0x0012_72c0: [fn(environment: ecx) ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// The first mapped local user's listener, or 0 when it is inactive.
    SOUND_FIRST_LISTENER @ 0x0012_5360: [fn() -> eax ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Pause (1) or resume (0) the sound channels.
    SOUND_SET_PAUSED @ 0x0012_5a90: [fn(paused: eax) ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// The sound pump during a long load: mixes the channels when the game has waited.
    SOUND_LOAD_PUMP @ 0x0012_5d60: [fn() ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Start or update an object's looping sound.
    SOUND_LOOP_UPDATE @ 0x0021_a250: [fn(tag: stack 0, owner: stack 1, a: stack 2, b: stack 3, source: stack 4, mode: stack 5, c: stack 6, scale: stack 7) -> al ret 32]; "docs/engine/sim-sound/sound-instances.md";
    /// Move a looping sound's source.
    SOUND_LOOP_SOURCE @ 0x0021_9c30: [fn(looping: eax, source: stack 0) ret 4]; "docs/engine/sim-sound/sound-instances.md";
    /// Choose a permutation of a tag's pitch range (`Chooser::choose`).
    SOUND_CHOOSE @ 0x0021_9070: [fn(tag: edi, range: stack 0) -> eax ret 4]; "docs/engine/sim-sound/sound-instances.md";
    /// The chooser's try loop (`chooser::pick`).
    SOUND_PICK @ 0x0021_9110: [fn(tag: eax, range: ecx, used: esi, last: stack 0, seed: stack 1, exhausted: stack 2, invert: stack 3) -> eax ret 16]; "docs/engine/sim-sound/sound-instances.md";
    /// A pitch range's history word, when the tag's class keeps one.
    SOUND_HISTORY_LAST @ 0x0021_9430: [fn(range: stack 0, tag: stack 1) -> eax ret 8]; "docs/engine/sim-sound/sound-instances.md";
    /// A tag's promotion bank, or 0 when it has none.
    SOUND_PROMOTION_BANK @ 0x0021_94a0: [fn(tag: eax) -> eax ret 0]; "docs/engine/sim-sound/sound-instances.md";
    /// Bind the sound instance to the speaking biped's mouth animation.
    BIPED_DIALOGUE_LIP_SYNC @ 0x0010_9220: [fn(unit: ebx, sound: stack 0, instance: stack 1) ret 8]; "docs/live/actor-net/ai-networking.md";
    /// Checks one cache header, preserving ESI and returning success in AL.
    CACHE_VALIDATE_HEADER @ 0x0012_2870: [fn(header: esi) -> al ret 0]; "docs/runtime/cache-slots.md";
    /// Per-type file bound called by the cache header validator (0x1228b8).
    CACHE_TYPE_LIMIT @ 0x0021_4ed0: [fn(kind: ecx) -> eax ret 0]; "docs/games/h1/assets/sounds.md";
    /// Apply the unit control packet (EAX unit datum, ECX control). The
    /// recording player calls this after its event decoder, at 0x1fb630.
    UNIT_APPLY_CONTROL @ 0x000c_6de0: [fn(unit: eax, control: ecx) ret 0]; "docs/games/h1/campaign/campaign.md";
    /// The map cache copy machine: one state step per call (submit a
    /// 1 MiB read or write job, take its result, checksum, publish), AL
    /// returned and ignored by its callers. They step it only while the
    /// job-done byte `0x55bd0c` is set: the loading-screen loop `0x163890`
    /// (once a frame, at `0x1639bd`), the main loop `0x12b450` and the
    /// flush loop `0x213fa0` (back to back, nothing drawn).
    CACHE_COPY_STEP @ 0x0021_41f0: [fn() -> al ret 0]; "docs/runtime/cache-slots.md";
    /// A map's cache status by path (EAX, a C string): 3 resident in a
    /// slot, 4 a copy request done, 2 queued, 1 the other queue, 0 none.
    /// Reads only the slot paths, the copy requests, the two queued paths
    /// and the CRT locale; writes only its own stack. The frame poll
    /// `0x163680` asks it three to five times a frame.
    MAP_STATUS @ 0x0021_3f10: [fn(path: eax) -> eax ret 0], Optional; "docs/runtime/cache-slots.md";
    /// The movie wrapper's skip-button poll: AL true when any of ten
    /// controller buttons is down. The service `0x155f80` stops a movie
    /// started skippable (flag bit 1) on it.
    MOVIE_SKIP_POLL @ 0x0015_6ab0: [fn() -> al ret 0]; "docs/platform/bink-hle/bink-hle.md";
    // Slice 11 of docs/engine/sim-objects/sim-rewrite-objects.md: the small type updates.
    /// Item update: slot `+40` of `item` (weapons, equipment and garbage inherit it).
    ITEM_UPDATE @ 0x0010_b4d0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Item follow, the item update's last callee: the move, the collision query and its bounce,
    /// rest or attach, and the turn.
    ITEM_FOLLOW @ 0x0010_b850: [fn(object: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Item spin: the turn axis, sine and cosine (`+158`, `+164`, `+168`) from the angular velocity.
    ITEM_SPIN @ 0x0010_d5f0: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Item attached move: the node marker turned onto the axis, placed at the point, and the
    /// body's position to `out` (the update's holder, the follow's rest).
    ITEM_ATTACHED_MOVE @ 0x0010_d710: [fn(point: eax, axis: edi, object: stack 0, out: stack 1) -> eax ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Item contact: the hit's effect (`0x188180`) and sound (`0x1895f0`), the follow's report of a hit.
    ITEM_CONTACT @ 0x0010_c880: [fn(velocity: ecx, record: esi, object: stack 0, next: stack 1) -> eax ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Scenery update: slot `+40` of `scen`.
    SCENERY_UPDATE @ 0x0010_a2f0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Device update: slot `+40` of `devi` (machines, controls and light fixtures inherit it).
    DEVICE_UPDATE @ 0x0010_6790: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Machine update: slot `+40` of `mach`.
    MACHINE_UPDATE @ 0x0011_52e0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Machine slot `+48`: whether any of the machine's entries has its bit set in `bits`; 1 to `[out]` on a hit.
    MACHINE_SLOT_48 @ 0x0011_5a40: [fn(object: stack 0, bits: stack 1, out: stack 2) -> al ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 3 of docs/engine/sim-objects/devices.md: the device and machine type slots.
    /// Device new: slot of `devi`; the device fields to their empty state.
    DEVICE_NEW @ 0x0010_6510: [fn(object: stack 0, a: stack 1, b: stack 2) -> al ret 12]; "docs/engine/sim-objects/devices.md";
    /// Device delete: slot of `devi` (`0x106780` jumps to it); frees the groups the device made.
    DEVICE_DELETE @ 0x0010_6680: [fn(object: stack 0) ret 4]; "docs/engine/sim-objects/devices.md";
    /// Device placement: slot of `devi`; the power and position groups, their values, the flag word, the overlay selects.
    DEVICE_PLACEMENT @ 0x0010_76e0: [fn(object: stack 0, placement: stack 1) ret 8]; "docs/engine/sim-objects/devices.md";
    /// Machine placement: slot of `mach`; the placement flags into the machine word and the pathfinding reference.
    MACHINE_PLACEMENT @ 0x0011_5020: [fn(object: stack 0, placement: stack 1) ret 8]; "docs/engine/sim-objects/devices.md";
    /// Machine new: slot of `mach`; the elevator object flags, the door range, the format marker.
    MACHINE_NEW @ 0x0011_5190: [fn(object: stack 0, a: stack 1, b: stack 2) -> al ret 12]; "docs/engine/sim-objects/devices.md";
    /// Machine delete: slot of `mach`; each door entry's bit set and word zeroed.
    MACHINE_DELETE @ 0x0011_5220: [fn(object: stack 0) ret 4]; "docs/engine/sim-objects/devices.md";
    /// Machine wake: the machine's rigid bodies placed (`flag` 0) or synced and placed (`flag` 1); the awake bit.
    MACHINE_WAKE @ 0x0011_5b10: [fn(object: eax, flag: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/devices.md";
    /// Machine sleep: the machine's rigid bodies synced and the awake bit cleared.
    MACHINE_SLEEP @ 0x0011_5c70: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/devices.md";
    // Slice 4 of docs/engine/sim-objects/devices.md: using a device.
    /// Round reset: every device group in use is set at once to its second float and loses flag bit 1.
    DEVICE_ROUND_RESET @ 0x0010_73c0: [fn() -> eax ret 0]; "docs/engine/sim-objects/devices.md";
    /// Control press: a control (type 8) is touched; the player's use and the network's device-touch event reach it.
    CONTROL_PRESS @ 0x0010_7840: [fn(object: eax, user: stack 0) -> eax ret 4]; "docs/engine/sim-objects/devices.md";
    /// Control touch: a control whose trigger word is 0 (touched by a player) is used.
    CONTROL_TOUCH @ 0x0011_b9d0: [fn(object: eax) -> eax ret 0]; "docs/engine/sim-objects/devices.md";
    /// Control use: the control's group is set by its type; the trigger of its on, off or deny tag starts.
    CONTROL_USE @ 0x0011_ba50: [fn(object: edi) -> eax ret 0]; "docs/engine/sim-objects/devices.md";
    /// Device usable: powered, a position group that can still change, no refusal flag.
    DEVICE_USABLE @ 0x0010_7870: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/devices.md";
    /// Device usable from the viewer's side: a control is used from in front of its front marker only.
    DEVICE_USABLE_FROM_SIDE @ 0x0010_78f0: [fn(object: esi, facing: edi) -> eax ret 0], Hot; "docs/engine/sim-objects/devices.md";
    /// Device interaction test: a device the player aims at and can use may replace the best candidate.
    DEVICE_INTERACTION @ 0x0015_16c0: [fn(candidate: eax, player: stack 0, best: stack 1) -> eax ret 8], Hot; "docs/engine/sim-objects/devices.md";
    /// Device notify: the device and the devices among its children flag a change and are marked.
    DEVICE_NOTIFY @ 0x0010_7520: [fn(object: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/devices.md";
    /// Device group set: the group's value (clamped to 0..1) is set unless the group cannot move; the devices on it are told (their trigger, their effect); `al` 1 when it moved.
    DEVICE_GROUP_SET @ 0x0010_71e0: [fn(group: stack 0, value: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/devices.md";
    /// Device overlay select, position channel (body `+18c`): the overlay `name` names is kept or found and started; the object is marked.
    DEVICE_OVERLAY_POSITION @ 0x0010_86e0: [fn(name: eax, object: stack 0) -> al ret 4]; "docs/engine/sim-objects/devices.md";
    /// Device overlay select, power channel (body `+1ac`).
    DEVICE_OVERLAY_POWER @ 0x0010_87c0: [fn(name: eax, object: stack 0) -> al ret 4]; "docs/engine/sim-objects/devices.md";
    // The unit's grenades (docs/games/h3/weapon-sim.md, "Grenade slots").
    /// Unit grenade pickup: the unit in `esi` takes the grenade item in stack 0 into the slot its equipment names; the slot's count rises, the item is deleted.
    UNIT_GRENADE_PICKUP @ 0x000c_cba0: [fn(item: stack 0, unit: esi) -> al ret 4]; "docs/games/h3/weapon-sim.md";
    /// Unit grenade throw start: the selected slot's grenade object is made from the globals' grenade row, put on the hand marker and linked to the unit; the count falls.
    UNIT_GRENADE_START @ 0x000e_7730: [fn(unit: stack 0) ret 4]; "docs/games/h3/weapon-sim.md";
    /// Unit grenade release: the grenade the throw start made leaves the unit's hand and flies (placed from a player's eye, the velocity along the direction, a drop blended, the support's added), or goes over the network, is deleted or rides a seat's marker; the throw state becomes 3. Stack 1 is the drop, stacks 2 and 3 an optional position and direction.
    UNIT_GRENADE_RELEASE @ 0x000e_7900: [fn(unit: stack 0, dropped: stack 1, position: stack 2, vector: stack 3) ret 16]; "docs/games/h3/weapon-sim.md";
    /// Unit starting profile: the profile `ax` names (the globals' block at `+0xfc`, stride `0x44`) is applied to the unit in stack 0: with stack 1 set the unit's weapons are cleared and its shield and counts reset; the profile's weapons are made and added (stack 2 is the weapons' mode), its two shield values are taken off and its two grenade counts added.
    UNIT_PROFILE_APPLY @ 0x000c_ce00: [fn(profile: eax, unit: stack 0, fresh: stack 1, mode: stack 2) ret 12]; "docs/games/h3/weapon-sim.md";
    /// Device network apply: the position a peer sent is set as the body's and its group's value, and the target the group moves to (at once when told to).
    DEVICE_NETWORK_APPLY @ 0x000a_3fd0: [fn(object: eax, position: xmm0, immediate: stack 0, has_position: stack 1, has_target: stack 2, target: stack 3) ret 16]; "docs/engine/sim-objects/devices.md";
    /// Control prompt: the action string id of the control's definition, which the HUD's press-to-use prompt shows.
    CONTROL_PROMPT @ 0x0011_ba10: [fn(object: eax) -> eax ret 0]; "docs/engine/sim-objects/devices.md";
    /// Device pose: slot `+6c` of `devi`; evaluates the channels at body `+18c` and `+1ac`.
    DEVICE_POSE @ 0x0010_7000: [fn(object: stack 0, a: stack 1, b: stack 2, c: stack 3) ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// Projectile update: slot `+40` of `proj`; calls the projectile step `0xf8eb0`.
    PROJECTILE_UPDATE @ 0x000f_8de0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Crate update: slot `+40` of `bloc`.
    CRATE_UPDATE @ 0x0011_bce0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature update: slot `+40` of `crea`.
    CREATURE_UPDATE @ 0x0011_8700: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature post-physics update: slot `+44` of `crea`.
    CREATURE_POST_UPDATE @ 0x0011_8b80: [fn(object: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature attachments: the animation advanced, the two states written to `out` (`0xc` bytes); `al` 1 when the animation ran.
    CREATURE_ATTACHMENTS @ 0x0011_9380: [fn(object: stack 0, out: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature unparented move: the creature turns and moves toward its desired facing and velocity (or its AI frame drives it).
    CREATURE_UNPARENTED @ 0x0011_97b0: [fn(object: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature settle: `al` 1 when the creature's flag word holds bit 4 or 5 and it is not held.
    CREATURE_SETTLE @ 0x0011_9bc0: [fn(object: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature state query: the state the action word names into the block's `+4`.
    CREATURE_QUERY @ 0x0011_9500: [fn(object: eax, block: edx, action: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature query after: the block's states installed into the animation when they changed.
    CREATURE_QUERY_AFTER @ 0x0011_95c0: [fn(object: edx, block: ebx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Creature countdown end: the creature's death effect is made at its position.
    CREATURE_COUNTDOWN_END @ 0x0011_a140: [fn(object: ebx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 11: the projectile step.
    /// Projectile step: one tick of a projectile's flight (homing, drag, gravity, collision, up to ten hits), called by `PROJECTILE_UPDATE`.
    PROJECTILE_STEP @ 0x000f_8eb0: [fn(object: stack 0, velocity: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 4 of docs/engine/sim-objects/sim-rewrite-objects.md: the post-update shell.
    /// The bounding spheres from the root node matrix, and the spatial partition relink; `al` 1 when they were stored.
    OBJECT_BOUNDS @ 0x000b_def0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The attachment refresh: light lists, the object's lights, then children and (with `recurse`) siblings.
    OBJECT_ATTACHMENTS @ 0x000b_ef30: [fn(object: stack 0, lights: stack 1, lists: stack 2, recurse: stack 3, keep: stack 4) ret 20], Hot; "docs/engine/sim-objects/object-update.md";
    /// Hands the node matrices to the slot `+74` dispatcher when the model has them.
    OBJECT_NODES_NOTIFY @ 0x000b_e1d0: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The physics component's transform and velocities into the object.
    OBJECT_COMPONENT_TRANSFORM @ 0x000b_c5e0: [fn(object: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    // The post-update shell's and the node matrices' callees (`sim_objects::post_pose`).
    /// Whether the component's rigid body moved this tick.
    PHYSICS_COMPONENT_MOVED @ 0x001d_1c10: [fn(record: esi) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the component has a transform to give (`eax` its rigid body count).
    PHYSICS_COMPONENT_HAS_TRANSFORM @ 0x001d_1ca0: [fn(bodies: eax, record: edi) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The component's transform into a `34`-byte matrix.
    PHYSICS_COMPONENT_TRANSFORM @ 0x001d_4360: [fn(record: edi, out: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// A world forward and up made relative to the object's parent node.
    OBJECT_BASIS_TO_PARENT @ 0x000b_91d0: [fn(object: eax, forward: esi, up: edi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A rigid body's linear velocity into `out`.
    RIGID_BODY_LINEAR_VELOCITY @ 0x001d_09d0: [fn(index: eax, out: ecx, record: edx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A rigid body's angular velocity into `out`.
    RIGID_BODY_ANGULAR_VELOCITY @ 0x001d_0ad0: [fn(index: eax, out: ecx, record: edx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The component settles (body `+c0` bit 11).
    PHYSICS_COMPONENT_SETTLE @ 0x001d_96d0: [fn(component: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the object is being removed.
    OBJECT_REMOVING @ 0x000b_9ce0: [fn(object: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The object's own lights (body `+04` bit 6).
    OBJECT_LIGHTS_REFRESH @ 0x000c_1720: [fn(object: stack 0, lights: stack 1, lists: stack 2) ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// The object's node matrices and their count (written at `count`).
    OBJECT_NODE_MATRICES_OF @ 0x000b_8c00: [fn(object: eax, count: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The type nodes dispatch: slot `+74` of every ancestry level.
    OBJECT_TYPE_NODES @ 0x0010_9140: [fn(object: ebx, count: stack 0, matrices: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// The physics component's nodes into the keep mask.
    PHYSICS_COMPONENT_NODES @ 0x001d_3920: [fn(component: stack 0, mask: stack 1, scale: stack 2) ret 12], Hot; "docs/engine/engine/pose-callees.md";
    /// A rigid body's Havok transform into a node matrix (`eax` the rigid body, `ecx` the component record, `esi` the matrix).
    PHYSICS_RIGID_BODY_NODE_MATRIX @ 0x001d_08e0: [fn(index: eax, record: ecx, out: esi) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The physics component's node tree: the orientations of the nodes under the posed ones (recursive).
    PHYSICS_COMPONENT_NODE_TREE @ 0x001d_3d20: [fn(record: ecx, node: stack 0, mask: stack 1, local: stack 2, orientations: stack 3, count: stack 4) ret 20], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Each skeleton node's default rotation and translation into its orientation record.
    SKELETON_SEED_ORIENTATIONS @ 0x0016_d940: [fn(definition: stack 0, out: stack 1) ret 8], Hot; "docs/engine/engine/pose-callees.md";
    /// The animation's orientations (`bd090`'s animate).
    OBJECT_ANIMATE @ 0x000b_db60: [fn(count: eax, mask: ecx, object: edx, skeleton: stack 0, animation: stack 1, out: stack 2) ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// The index of the highest bit set in a node mask's first `count` bits, or -1 (`OBJECT_ANIMATE`'s count trim).
    NODE_MASK_HIGHEST @ 0x0013_e530: [fn(count: eax, mask: edi) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A graph's element for a packed clip (the graph's own, or a slot's parent graph's), with its resource preload; 0 for none.
    ANIMATION_GRAPH_ELEMENT @ 0x001d_aea0: [fn(graph: edx, clip: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The animation block's base pose into the orientations (`OBJECT_ANIMATE`'s, weight 1.0).
    OBJECT_ANIMATION_BASE_POSE @ 0x001c_d590: [fn(block: stack 0, skeleton: stack 1, weight: stack 2, mask: stack 3, out: stack 4, zero: stack 5, object: stack 6) ret 28], Hot; "docs/engine/sim-objects/object-update.md";
    /// The animation block's overlay layers over the orientations.
    OBJECT_ANIMATION_LAYERS @ 0x000b_d970: [fn(object: stack 0, skeleton: stack 1, block: stack 2, mask: stack 3, count: stack 4, out: stack 5) ret 24], Hot; "docs/engine/sim-objects/object-update.md";
    /// The animation block's blend (`+64`) over the orientations, `ebx` the count as a half-word.
    OBJECT_ANIMATE_NODE_BLEND @ 0x001d_9470: [fn(blend: eax, out: ecx, count: ebx, mask: stack 0, node: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// An animation channel's graph entry.
    ANIMATION_CHANNEL_GRAPH @ 0x001c_6440: [fn(channel: ecx) -> eax ret 0], Hot; "docs/engine/engine/pose-callees.md";
    /// The object's motion position (`al` 1 when it gave one).
    OBJECT_MOTION_POSITION @ 0x000a_98b0: [fn(object: ecx, out: esi) -> al ret 0], Hot; "docs/engine/engine/pose-callees.md";
    /// The object's motion basis (`al` 1 when it gave one).
    OBJECT_MOTION_BASIS @ 0x000a_9940: [fn(object: ecx, up: esi, forward: edi) -> al ret 0], Hot; "docs/engine/engine/pose-callees.md";
    /// The animation block's two interpolator timers (`OBJECT_PRE_UPDATE`'s call, `esi` the block at body `+[+12a]`); `al` whether either ran.
    OBJECT_ANIMATION_TICK @ 0x001c_d4e0: [fn(block: esi) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The physics component's pre-physics step (`OBJECT_PRE_UPDATE`'s call, body `+c0` bit 6), `edi` the record `[[51e9b8]+44] + index * a0`.
    PHYSICS_COMPONENT_PRE_UPDATE @ 0x001c_ed00: [fn(record: edi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Set position, forward and up (any may be null); `al` 0 when a position was outside the world.
    OBJECT_SET_TRANSFORM @ 0x000b_7430: [fn(object: stack 0, position: stack 1, forward: stack 2, up: stack 3, connect: stack 4, refresh: stack 5, notify: stack 6, value: stack 7, keep: stack 8) -> al ret 36], Hot; "docs/engine/sim-objects/object-update.md";
    /// Set linear and angular velocity (either may be null); `quiet` skips the replication mark.
    OBJECT_SET_VELOCITY @ 0x000b_7740: [fn(object: eax, linear: ecx, angular: edi, quiet: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The object's position in world space, through its parent's node matrix; returns `out`.
    OBJECT_WORLD_POSITION @ 0x000b_9dd0: [fn(object: eax, out: esi) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The object's forward and up in world space (either output may be null).
    OBJECT_WORLD_BASIS @ 0x000b_9fc0: [fn(object: eax, forward: esi, up: edi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The root ancestor's linear and angular velocity (either output may be null).
    OBJECT_ROOT_VELOCITY @ 0x000b_a1d0: [fn(object: eax, linear: ecx, angular: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 5 of docs/engine/sim-objects/sim-rewrite-objects.md: lights.
    /// The tick's light walk: every live light's record update, relink and expiry.
    LIGHTS_UPDATE @ 0x000c_1400: [fn() ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A light record's modulation step (brightness, colour and the two outputs at `[out]`), called by `LIGHT_RECORD_UPDATE`.
    LIGHT_RECORD_PHASE @ 0x000c_0b00: [fn(colour: eax, block: ecx, light: stack 0, input: stack 1, brightness: stack 2, out: stack 3) ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// Place an active light and add it to the light lists.
    LIGHT_LINK @ 0x000c_2d00: [fn(light: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Remove an active light from the light lists.
    LIGHT_UNLINK @ 0x000c_3220: [fn(light: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Expire a light: unlink it, update its marker parent's flag when `notify`, free the datum.
    LIGHT_EXPIRE @ 0x000c_3260: [fn(light: stack 0, notify: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 6a of docs/engine/sim-objects/sim-rewrite-objects.md: the unit update's shell and movement.
    /// Unit movement: the aim and look directions turned toward the desired ones (`UNIT_UPDATE`'s third call).
    UNIT_MOVEMENT @ 0x000c_60c0: [fn(unit: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Clamp a unit's direction (`look` 0: aim, 1: look) to its yaw and pitch limits; whether it clamped.
    UNIT_CLAMP_DIRECTION @ 0x000c_ba50: [fn(unit: eax, direction: stack 0, look: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the unit is free of seven states and of its held weapons' test (`0x100880`).
    UNIT_IDLE_TEST @ 0x000c_85c0: [fn(unit: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 9 of docs/engine/sim-objects/sim-rewrite-objects.md: the weapon update.
    /// Weapon update: slot `+40` of `weap`, after the item update.
    WEAPON_UPDATE @ 0x000f_dfb0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice K of docs/engine/sim-bridge/lifted-to-rust-map.md: the weapon group's leaf queries (`sim_objects::weapon::leaves`).
    /// The weapon definition's flags `+12c`, bit 3, shifted into `eax` (`al` the bit).
    WEAPON_DEF_FLAG_3 @ 0x0010_1240: [fn(weapon: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's word at `+290` in `ax`, the definition's address above it.
    WEAPON_DEF_WORD_290 @ 0x0010_1280: [fn(weapon: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's byte `+12f`, bit 0; `al` 0 for none.
    WEAPON_DEF_BYTE_FLAG @ 0x0010_12c0: [fn(weapon: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's flags `+12c`, bit 28.
    WEAPON_DEF_FLAG_28 @ 0x0010_1300: [fn(weapon: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's flags `+12c`, bit 18; `al` 0 for none.
    WEAPON_DEF_FLAG_18 @ 0x0010_1340: [fn(weapon: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's flags `+12c`, bit 20, or 0 in game mode 2 while `0x159d40` is false; `al` 0 for none.
    WEAPON_DEF_FLAG_20 @ 0x0010_1380: [fn(weapon: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's flags `+12c`, bit 21, or 0 in game mode 2 while `0x159d40` is false; `al` 0 for none.
    WEAPON_DEF_FLAG_21 @ 0x0010_13e0: [fn(weapon: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's flags `+12c`, bit 6, or 1 while the body's state `+178` is 5 to 10; `al` 0 for none.
    WEAPON_FLAG_OR_STATE @ 0x0010_1440: [fn(weapon: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's flags `+12c`, bit 22 or bit 23.
    WEAPON_DEF_FLAG_22_23 @ 0x0010_1640: [fn(weapon: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon definition's word at `+1fe` above zero.
    WEAPON_DEF_COUNT_POSITIVE @ 0x0010_0fd0: [fn(weapon: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// 1 when the weapon's bytes `+20c` and `+218` and dword `+178` are all zero.
    WEAPON_IDLE_HOLD @ 0x0010_1e80: [fn(weapon: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// 1 when the weapon's trigger of the stack's index has state 2.
    WEAPON_TRIGGER_IS_TWO @ 0x0010_29d0: [fn(weapon: eax, index: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// 0 when the weapon's heat `+184` has reached one; else 1 unless a trigger with a first word and idle body words remains.
    WEAPON_HEAT_READY @ 0x0010_0f00: [fn(weapon: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon's parent when its header, flags or definition `+38` say it is carried; else itself.
    WEAPON_HOLDER @ 0x0010_1ec0: [fn(weapon: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The index in the holder's four weapon slots (`+218`) that holds the weapon; none otherwise.
    WEAPON_HOLDER_SLOT @ 0x0010_1f50: [fn(weapon: esi) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The effect of barrel 0 or 1 (`+30` of its definition block), or a default.
    WEAPON_BARREL_EFFECT @ 0x0010_1b10: [fn(index: ecx, weapon: edx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The rounds of a weapon's magazine slot, with those of the holder's other weapons of the same tag unless the byte is set (`sim_objects::weapon_fire::ammo`).
    WEAPON_AMMO_TOTAL @ 0x0010_08f0: [fn(index: eax, object: stack 0, skip: stack 1) -> eax ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Takes the rounds from the weapon's slot, then the holder's other weapons of the same tag; 1, or 0 when the total falls short (`sim_objects::weapon_fire::ammo`).
    WEAPON_AMMO_TAKE @ 0x0010_0b80: [fn(index: eax, object: stack 0, amount: stack 1) -> al ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The weapon update's state callees (`sim_objects::weapon_fire::states`).
    /// Whether a trigger may fire: its barrel's block byte `+1a5` unset and the heat `+184` below one; `al`.
    WEAPON_CAN_FIRE @ 0x0010_3a90: [fn(weapon: eax, trigger: stack 0) -> al ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Marks a trigger's body record state 3, with word 0, and tells the holder.
    WEAPON_TRIGGER_MARK_3 @ 0x0010_3b10: [fn(weapon: eax, trigger: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Marks a trigger's body record state 7, with word 0, and tells the holder.
    WEAPON_TRIGGER_MARK_7 @ 0x0010_3b70: [fn(weapon: eax, trigger: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Marks a trigger's body record state 6, with the word of `[510c54]`, and tells the holder.
    WEAPON_TRIGGER_MARK_6 @ 0x0010_3bd0: [fn(weapon: eax, trigger: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// In state 3 or 4, sets the body's flash float to one when the barrel record's limit is above zero and its flag bit 4 is set; `eax` the body.
    WEAPON_FLASH @ 0x0010_5740: [fn(weapon: eax) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Sets any state but 7, 8 and 10 back to 0, forced.
    WEAPON_RESET_STATE @ 0x0010_5800: [fn(weapon: ecx) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Starts the first barrel's idle effect at scale one.
    WEAPON_IDLE_EFFECT @ 0x0010_5840: [fn(weapon: ecx) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The trigger and barrel callees (`sim_objects::weapon_fire::triggers`).
    /// Arms a trigger: its body record takes state 2 and the scaled delay, the weapon's state becomes the trigger's plus 7, and the overheat state `0xd` is told.
    WEAPON_TRIGGER_ARM @ 0x0010_2d60: [fn(weapon: eax, trigger: ecx) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Releases a trigger: state 4 and the delay with a positive release time, else the barrel's flag bit 0 set and the body record cleared.
    WEAPON_TRIGGER_RELEASE @ 0x0010_2e10: [fn(weapon: eax, trigger: edx) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// By the trigger record's word `+24`: 1 destroys the weapon, 2 releases the trigger.
    WEAPON_TRIGGER_DISPATCH @ 0x0010_2f10: [fn(weapon: eax, trigger: edx) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Clears a barrel's block bytes and word, and its flag bit 0 unless the definition's bit 11.
    WEAPON_BARREL_CLEAR @ 0x0010_3dd0: [fn(weapon: eax, barrel: stack 0) ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Outside game mode 4, starts the definition's effect `+180` and deletes the weapon.
    WEAPON_DESTROY @ 0x0010_4030: [fn(weapon: esi) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Charges a trigger: its body record takes state 5 and the charge delay, and a holder is told.
    WEAPON_TRIGGER_CHARGE @ 0x0010_3c40: [fn(weapon: eax, trigger: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether a barrel's magazine starts (rounds in the slot, the total and the definition's limits); `al`. When it does not, the triggers clear and the firing barrels recover.
    WEAPON_BARREL_MAGAZINE @ 0x0010_23d0: [fn(barrel: eax, object: stack 0) -> al ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The weapon update's remaining callees (`sim_objects::weapon_fire::{owner, fire}`).
    /// For barrel 0 or 1 whose block byte `+1` is not 1, clears bit 6 of the block's byte `+4`.
    WEAPON_STOP @ 0x0010_2f70: [fn(weapon: eax, barrel: ecx) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether the weapon's owner `+194` was touched within the tick rate and names a live object; stores it and the body's byte `+177`.
    WEAPON_OWNER_TEST @ 0x0010_6280: [fn(weapon: eax, word: stack 0, byte: stack 1) -> al ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The body's link `+1c8` when its charge reaches one and its definition's record has bit 0; stores the handle and index byte.
    WEAPON_OWNER_LINK @ 0x0010_61c0: [fn(weapon: eax, handle: stack 0, byte: stack 1) -> al ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Tells the local seat's feedback a weapon's state code (`ee680`).
    WEAPON_FEEDBACK @ 0x0010_5fa0: [fn(weapon: ebx, code: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Fires a trigger: starts its effect, puts its body record in state 1 with the delay, tells a holder.
    WEAPON_TRIGGER_FIRE @ 0x0010_3ce0: [fn(weapon: ecx, trigger: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Sets a barrel block to state 2 with the rounds it regains this tick (whole part, fraction carried).
    WEAPON_BARREL_RECOVER @ 0x0010_3e60: [fn(weapon: eax, barrel: stack 0) ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Sets a barrel block to state 3 with the rounds it drains this tick; at zero the barrel clears.
    WEAPON_BARREL_DRAIN @ 0x0010_3f60: [fn(weapon: stack 0, barrel: stack 1) ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether the weapon's animation graph is ready this tick (animation records built, the action found and run); resets the graph fields when not.
    WEAPON_READY @ 0x0010_5e80: [fn(weapon: stack 0) -> al ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A detached weapon's first tick: spawns the definition's effect and draws its random timer.
    WEAPON_DETACHED @ 0x0010_d4e0: [fn(weapon: edx) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether a barrel may start (flags, state, magazine rounds, the location test); a started magazine installs slot selector 5.
    WEAPON_START @ 0x0010_2540: [fn(weapon: stack 0, barrel: stack 1, deferred: stack 2) -> al ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The trigger input state machine: the held and last inputs, the edge and hold counters set the three bytes (first, second, third).
    WEAPON_INPUTS @ 0x0010_27b0: [fn(weapon: ecx, trigger: eax, first: stack 0, second: stack 1, third: stack 2) ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether a barrel may go on this tick (period, cooling, the twin barrel, the block's counter and limits); sets two bytes.
    WEAPON_BARREL_GATE @ 0x0010_2100: [fn(barrel: eax, weapon: stack 0, first: stack 1, second: stack 2) -> al ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// One magazine slot's tick: the reload, the countdowns and the state's writer; `al` whether anything changed.
    WEAPON_MAGAZINE_TICK @ 0x000f_dd50: [fn(weapon: stack 0, magazine: stack 1) -> al ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// One barrel's trigger step: whether it fired, the pattern cursor and counter, the effect pair, the heat and the unit and holder notices, then the effect it plays.
    WEAPON_TRIGGER_STEP @ 0x0010_2fb0: [fn(weapon: stack 0, barrel: stack 1) ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The overheat effect: the owner definition's effect started with the owner body's record list, then flagged and sent.
    WEAPON_OVERHEAT_EFFECT @ 0x000b_a7f0: [fn(owner: stack 0, a: stack 1, b: stack 2, c: stack 3) -> eax ret 16], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A held weapon's magazine change told to its holder: the unit action `e68c0` with code 0 or 1 (first hand) or 10 or 11 (second hand) for magazine 0 or 1.
    WEAPON_MAGAZINE_NOTICE @ 0x000f_dc70: [fn(weapon: stack 0, magazine: stack 1) -> al ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A magazine refill's end: the feedback by the flag and the slot state, then slot selector 5.
    WEAPON_MAGAZINE_FINISH @ 0x0010_2c60: [fn(weapon: eax, magazine: esi, flag: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Resets the weapon body's animation graph fields (`+250` to `+25b`).
    WEAPON_READY_RESET @ 0x0010_5be0: [fn(weapon: eax) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The weapon's animation event callback: a kind 1 event's sound started on the weapon at its marker, or at the default vectors.
    WEAPON_READY_SOUND @ 0x0010_5dd0: [fn(weapon: stack 0, frame: stack 1, event: stack 2) -> eax ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The game-state test the flag leaves ask in game mode 2: `al` from the game engine globals' mode (`+180`) and word (`+22c`).
    GAME_STATE_TEST @ 0x0015_9d40: [fn() -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice K: the barrel fire's leaves (`sim_objects::weapon_fire::leaves`).
    /// The weapon's holder handle `+154` when its flags `+12c` bit 0 is set; none otherwise.
    WEAPON_HELD_BY @ 0x0010_1f20: [fn(weapon: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weapon's owner: its parent's `+24c` (or the parent's parent's), or the parent itself; none without a unit parent.
    WEAPON_OWNER @ 0x0010_1fb0: [fn(weapon: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the weapon's parent unit (a biped or vehicle) holds it in one of its two hands (`+212`, `+213`).
    WEAPON_IN_HANDS @ 0x0010_1690: [fn(weapon: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the weapon's definition has a first entry of the right shape (`+2c8` above 0, word `+6` 2, word `+18` 1); with a zero argument also the body state `+20c` 2.
    WEAPON_ENTRY_SHAPE @ 0x0010_6400: [fn(weapon: eax, strict: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the unit record at `edi` (a unit handle, a seat index) may fire: the unit's health and seat flags.
    WEAPON_SEAT_TEST @ 0x0010_6320: [fn(record: edi) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Starts a weapon effect or sound: an `effe` handle answers the existing instance (`stack 0`) or a spawn on the holder; a `snd!` handle starts the sound on the weapon's attachment; none otherwise.
    WEAPON_START_EFFECT @ 0x0010_39a0: [fn(effect: eax, weapon: ecx, instance: stack 0, scale: stack 1, extra: stack 2) -> eax ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// Spawns an effect on the weapon's holder; none without an effect or a holder.
    WEAPON_HOLDER_EFFECT @ 0x0010_3a60: [fn(weapon: eax, effect: esi) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Rotates the vector at `eax` about the axis at `ecx` by the pattern step of `edx` times a scale (mode 1 only).
    WEAPON_SPREAD_ROTATE @ 0x0010_55b0: [fn(vector: eax, axis: ecx, index: edx, mode: stack 0, scale: stack 1, flags: stack 2) ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// Sets the weapon's animation state: gate, animation start, holder notice; `al` 1 once past the gate.
    WEAPON_SET_STATE @ 0x0010_58b0: [fn(weapon: stack 0, state: stack 1, force: stack 2) -> al ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// Stamps one of the object's eight shot records (id, byte, time) and tells the netcode; `ax` the id, none without a table or object.
    WEAPON_SHOT_RECORD @ 0x0015_cca0: [fn(object: stack 0, byte: stack 1) -> eax ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// The velocity of the moving support of an object's root at its position, into `out`; `al` 1 when a mover record wrote it.
    OBJECT_SUPPORT_VELOCITY @ 0x0010_9e00: [fn(object: stack 0, out: stack 1, flag: stack 2) -> al ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// A unit's charge fraction (0 to 1) for a weapon: the held tick count of its primary or other slot, times the clock and the charge scale; 1 without a unit or weapon.
    WEAPON_CHARGE @ 0x000d_1490: [fn(unit: eax, weapon: esi) -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A unit's eye point into `out`: a free biped's world position raised by its eye height and pulled by two collision queries; another parentless object's or a child's marker position.
    UNIT_EYE_POSITION @ 0x000c_afc0: [fn(out: eax, object: ecx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A shot's origin and aim: the eye point, the direction from the body, the position projected on the eye's line, the spread's offsets, a clip against the carrier's ray, and the object root's velocity into `velocity`.
    WEAPON_SHOT_ORIGIN @ 0x000c_8290: [fn(direction: eax, position: ecx, object: stack 0, velocity: stack 1, spread: stack 2, project: stack 3, aim: stack 4, clip: stack 5) ret 24], Hot; "docs/engine/sim-objects/object-update.md";
    /// A player's aim for a shot: by the player's mode word, the target's id, the direction (the stored vector or the point less the reference, normalised) turned toward the player's aim vector, and the angle; `al` 1 in modes 2 and 4.
    WEAPON_AIM_SOURCE @ 0x001f_ddd0: [fn(player: eax, out: edi, reference: edx, aim: stack 0, angle: stack 1, id: stack 2) -> al ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// Installs the animation manager's transition for four words (mode, class, weapon type, event) with flags and a setup word: selects the action clip, the transition and the overlay, sets the clip on the channels and predicts the state; `al` 1 when it installed anything.
    ANIMATION_INSTALL @ 0x001c_d070: [fn(word3: eax, manager: ecx, word0: stack 0, word1: stack 1, word2: stack 2, flags: stack 3, setup: stack 4) -> al ret 20], Hot; "docs/engine/sim-anim/animation-manager.md";
    /// Installs a trigger slot's selector (0 to 5) on a weapon: the slot record's selector, time and handle words, and the owner told of a coded selector.
    WEAPON_SLOT_INSTALL @ 0x0010_5a80: [fn(selector: eax, object: stack 0, slot: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice K: the weapon group's barrel and magazine writers (`sim_objects::weapon::writers`).
    /// Sets bit 2 of the weapon's barrel's flags (`+1a8 + 34 * barrel`); `al` 1 when the barrel exists.
    WEAPON_BARREL_MARK_4 @ 0x0010_0390: [fn(weapon: eax, barrel: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Sets bit 5 of the weapon's barrel's flags; `al` 1 when the barrel exists.
    WEAPON_BARREL_MARK_20 @ 0x0010_03e0: [fn(weapon: eax, barrel: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Starts a magazine's reload: its state, the weapon's idle test, the rounds and the capacity; `al` 1 when it began.
    WEAPON_MAGAZINE_START @ 0x0010_2a80: [fn(weapon: stack 0, magazine: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// Fills a magazine (the magazine in `edi`): the loadable rounds up to the capacity, told to `100b80` and replicated.
    WEAPON_MAGAZINE_FILL @ 0x0010_2b90: [fn(weapon: stack 0, magazine: edi) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Begins a magazine's reload state (the weapon in `edi`) when its state is 0 or 5 and the weapon is idle.
    WEAPON_MAGAZINE_BEGIN @ 0x0010_2cc0: [fn(magazine: stack 0, weapon: edi) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice K: the damage group's appliers (`sim_objects::damage::shield`).
    /// The object's depletion: its flag set, the announce, the sections' effects, the children's, the shield step, the parent told and the record's effects.
    DAMAGE_DEPLETE @ 0x000d_6800: [fn(object: stack 0, owner: stack 1, notify: stack 2, record: stack 3) ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// The shield-depleted step the depletion ends with: the recharge effect, the shield sum cleared, the flag set and the shield effect (the object in `edi`).
    DAMAGE_SHIELD_DEPLETED @ 0x000d_6a70: [fn(object: edi) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The object's destruction: the depletion, each section's effect, the unit's destruction, the children detached and the finish; `eax` from the finish.
    DAMAGE_DESTROYED @ 0x000d_6bc0: [fn(object: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Walks the object's children: each child the type's test (`108fd0`) does not claim has its own children walked; `eax` the last callee's.
    DAMAGE_CHILDREN_DETACHED @ 0x000d_6b60: [fn(object: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Spawns what a destroyed unit leaves (definition `+30c`, when `+1f0` bit 8 is set): `eax` from the spawn, the body's address for nothing.
    DAMAGE_UNIT_DESTROYED @ 0x000e_6460: [fn(object: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// One damage instance applied to an object and its parents (`sim_objects::damage::instance`): the record and the victim on the stack, then the node, part and marker words and an extra dword (`ret 18h`); the scale from `d9b60`, each link from the root down shielded, applied and reported (`d9640`). `eax` is not defined.
    DAMAGE_INSTANCE @ 0x000d_7b80: [fn(record: stack 0, object: stack 1, node: stack 2, part: stack 3, marker: stack 4, extra: stack 5) ret 24], Hot; "docs/engine/sim-objects/object-update.md";
    /// A damage record's scale (`sim_objects::damage::scale`): the record in `eax`, the damage definition block in `ecx`, the victim in `ebx`, and a byte the callee sets on one path on the stack; the scale in `xmm0`.
    DAMAGE_SCALE @ 0x000d_9b60: [fn(record: eax, block: ecx, victim: ebx, flag: stack 0) -> xmm0 ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The weight a chain link passes on (`sim_objects::damage::weight`): the object in `eax`, the next in `ecx`, the record in `edx`; 1.0 or the row's weight in `xmm0`.
    DAMAGE_CHAIN_WEIGHT @ 0x000d_c230: [fn(object: eax, next: ecx, record: edx) -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A damage report built from a record and an instance's frame (`sim_objects::damage::report_build`): the report in `eax`, the frame in `edi`, the record in `esi`, the victim on the stack; `eax` from the last callee.
    DAMAGE_REPORT_BUILD @ 0x000d_9490: [fn(report: eax, frame: edi, record: esi, victim: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// A damage record's section pass over an object and its children (`sim_objects::damage::apply`): the record, a scale word that is only handed on, the object and the instance's frame; `eax` from the last callee.
    DAMAGE_SECTION_PASS @ 0x000d_82e0: [fn(record: stack 0, scale: stack 1, object: stack 2, frame: stack 3) -> eax ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// A damage record's notice of a unit's passengers (`sim_objects::damage::notice`): the record and the object on the stack; `eax` from the last callee.
    DAMAGE_NOTICE @ 0x000d_b210: [fn(record: stack 0, object: stack 1) -> eax ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    // The section states and the area damage's object pass (`sim_objects::damage::{section, area_object}`).
    /// Area damage on one object (`sim_objects::damage::area_object`): the record copy, the object and a walk byte (its siblings, then each one's children); the cone and falloff weights into the record, then the damage instance `d7b80`.
    DAMAGE_AREA_OBJECT @ 0x000d_74e0: [fn(record: stack 0, object: stack 1, walk: stack 2) ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether a section's state may be taken (`sim_objects::damage::section::state_check`): the section in `eax`, the state in `ecx`, the damage information in `edx`, the object on the stack; `al`.
    DAMAGE_STATE_CHECK @ 0x000d_9f70: [fn(index: eax, state: ecx, info: edx, object: stack 0) -> al ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A section's state taken (`sim_objects::damage::section::state`): the state in `eax`; the information, the object, the owner block, the section and the caller's `0x34`-byte frame on the stack.
    DAMAGE_SECTION_STATE @ 0x000d_a110: [fn(state: eax, info: stack 0, object: stack 1, owner: stack 2, index: stack 3, frame: stack 4) ret 20], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A section's share of a damage amount (`sim_objects::damage::section::amount`): the information, the object, the owner block, the section, the amount (`f32`) and the frame; the level byte, and at 255 the open states.
    DAMAGE_SECTION_AMOUNT @ 0x000d_aaa0: [fn(info: stack 0, object: stack 1, owner: stack 2, index: stack 3, amount: stack 4, frame: stack 5) ret 24], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A destroyed or depleted section's states at threshold 0 taken (`sim_objects::damage::section::effect`): the information, the object, the owner block, the section and the frame.
    DAMAGE_SECTION_EFFECT @ 0x000d_ae60: [fn(info: stack 0, object: stack 1, owner: stack 2, index: stack 3, frame: stack 4) ret 20], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether area damage hits an object (`sim_objects::damage::area_test::test`): the object in `eax`, the area record on the stack; `al`.
    DAMAGE_AREA_TEST @ 0x000d_72e0: [fn(object: eax, record: stack 0) -> al ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether an area hit is marked by the difficulty draw (`sim_objects::damage::area_test::mark`): the hit's byte at `esi`, the object and the record on the stack; `al`, and the byte.
    DAMAGE_AREA_MARK @ 0x000d_73c0: [fn(slot: esi, object: stack 0, record: stack 1) -> al ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether the world blocks an area hit (`sim_objects::damage::area_test::blocked`): the object in `ebx`, its nearest point at `esi`, the record on the stack; `al`.
    DAMAGE_AREA_BLOCKED @ 0x000d_6f90: [fn(object: ebx, nearest: esi, record: stack 0) -> al ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A section state's area spawn at a marker (`sim_objects::damage::state_tail::spawn`): the owner block in `esi`, the object in `edi`; what, the marker and the information's byte on the stack.
    DAMAGE_STATE_SPAWN @ 0x000d_9e70: [fn(owner: esi, object: edi, what: stack 0, marker: stack 1, byte: stack 2) ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A section state's end: the object's children of the keyed tag destroyed (`sim_objects::damage::state_tail::end`): the object in `eax`, the key on the stack.
    DAMAGE_STATE_END @ 0x000d_9ff0: [fn(object: eax, word: stack 0) ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A section state's region drawn by weight into a mask (`sim_objects::damage::state_tail::regions`): the information, the state entry, the word of regions held and the mask's address.
    DAMAGE_STATE_REGIONS @ 0x000d_a860: [fn(info: stack 0, entry: stack 1, word: stack 2, mask: stack 3) ret 16], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The damage scale's owner chain (`sim_objects::damage::owner_chain::owner_chain`): the object in `eax`; the `+13c` of the first live unit up its parents, all ones for none.
    DAMAGE_OWNER_CHAIN @ 0x000d_7ae0: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Pending damage applied to an object (`sim_objects::damage::effects::pending`): the object in `edi`, a vector or 0 in `esi`, three flag bytes on the stack; the record the globals name, through `d7b80`.
    DAMAGE_PENDING @ 0x000d_bfb0: [fn(object: edi, vector: esi, a: stack 0, b: stack 1, c: stack 2) -> eax ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// An object's section effects (`sim_objects::damage::effects::section_effects`): the object, the word of levels and the word of regions on the stack; the body's level and region words, its cleared regions' objects made, `eax` from the last callee.
    DAMAGE_SECTION_EFFECTS @ 0x000d_bc80: [fn(object: stack 0, levels: stack 1, regions: stack 2) -> eax ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A projectile's attachment handle (`sim_objects::projectile_leaves`): the object in `eax`; the handle, or all ones for none, in `eax`.
    PROJECTILE_ATTACHMENT @ 0x000f_d410: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Sets a projectile's attachment handle: the object in `eax`, the handle on the stack; `eax` the body, or the slot's index.
    PROJECTILE_ATTACHMENT_SET @ 0x000f_d460: [fn(object: eax, handle: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Raises a projectile's state word to the one in `cx` (signed); `eax` the body.
    PROJECTILE_RAISE_STATE @ 0x000f_aa30: [fn(object: eax, state: ecx) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A vector perpendicular to the one in `ecx`, written to the one `eax` points at.
    VECTOR_PERPENDICULAR @ 0x0011_d000: [fn(out: eax, vector: ecx) ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Bit 6 of the object's root's header byte `+2`: the object in `eax`, 0 or 1 in `eax`.
    OBJECT_ROOT_FLAG @ 0x000b_9d20: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Advances an attachment's effect: the effect in `esi`; the reset byte and the elapsed time on the stack.
    ATTACHMENT_UPDATE @ 0x0017_bbd0: [fn(effect: esi, reset: stack 0, elapsed: stack 1) ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The rest of the projectile tree (`sim_objects::projectile_sync` and its kin).
    /// Syncs a projectile's attachment element to the vector in `ebx` and the position vector on the stack: the object in `eax`, the position vector and the release byte on the stack.
    PROJECTILE_COMPONENT_SYNC @ 0x001c_4b00: [fn(object: eax, vector: ebx, position: stack 0, release: stack 1) ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether a projectile's move to the position `edi` points at hits something (`sim_objects::projectile_collide`): the object in `ecx`, the collision record on the stack; `al`.
    PROJECTILE_COLLIDE @ 0x000f_c030: [fn(object: ecx, to: edi, record: stack 0) -> eax ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Adds points to an effect's contrail chains (`sim_objects::trail_spawn`): the effect handle in `eax`, the count and a force byte on the stack.
    TRAIL_SPAWN_POINTS @ 0x0017_c0e0: [fn(effect: eax, count: stack 0, force: stack 1) ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The projectile's target point (`sim_objects::projectile_target`): the out vector in `ebx`, the object on the stack.
    PROJECTILE_TARGET_POINT @ 0x000f_87f0: [fn(out: ebx, object: stack 0) ret 4], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The projectile's detonation (`sim_objects::projectile_detonate`).
    /// The projectile's detonation: the object, a flag byte (update the attachment) and the time left on the stack.
    PROJECTILE_DETONATE @ 0x000f_c330: [fn(object: stack 0, update: stack 1, time_left: stack 2) ret 12], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Spawns a detonation's effect at the position in `eax` along the forward vector in `ecx`, for the object definition tag in `edx`: the optional vector in `esi` (or 0), the attached flag and the flat flag on the stack.
    PROJECTILE_SPAWN_EFFECT @ 0x000f_cbc0: [fn(position: eax, forward: ecx, tag: edx, vector: esi, attached: stack 0, flat: stack 1) ret 8], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Spawns a detonation's chain points and sounds for the definition tag in `eax`: the position, the forward vector, the optional vector, the marker word and the extra pointer on the stack.
    PROJECTILE_SPAWN_SOUNDS @ 0x000f_cea0: [fn(tag: eax, position: stack 0, forward: stack 1, vector: stack 2, marker: stack 3, extra: stack 4) ret 20], Hot; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The projectile's hit (`sim_objects::projectile_hit`).
    /// The projectile's hit on what it struck: the velocity in `eax`; the object, the collision record, the point out, the velocity argument's vector and the count on the stack.
    // Slice K: the damage group's section queries (`sim_objects::damage::leaves`).
    /// The object's damage information block: its definition's link (`+38`) names a definition whose block (`+60` count, `+64` data) has an element; 0 for none.
    DAMAGE_INFO @ 0x000d_5b60: [fn(object: ecx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The element `index` of the block kind `kind`'s descriptor (`[0x468630 + kind * 4]`) places at `[0x4e0350] + offset`; 0 for none.
    DAMAGE_BLOCK_ELEMENT @ 0x000d_5260: [fn(index: esi, kind: edx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A section record's element in its kind's block (40 bytes apiece), from the stack's base; 0 for none.
    DAMAGE_SECTION_ENTRY @ 0x000d_58a0: [fn(record: eax, base: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// `al` 1 for the kinds in `0x199f`, and for kind 6 when the tag's linked definition has a block (`+60` above zero).
    DAMAGE_KIND_LIVE @ 0x000d_5990: [fn(kind: ecx, tag: edx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A section record's class from its bytes `+30` and `+2f`: 0, 1, 2 or none.
    DAMAGE_SECTION_CLASS @ 0x000d_5a70: [fn(record: edx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// `eax` 1 when the section record is ready: flags `+4` bit 0 clear and its kind live or its class not 1.
    DAMAGE_SECTION_READY @ 0x000d_59f0: [fn(record: esi) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// `al` 1 when the section record passes its flags, the stack's flag and its ready test.
    DAMAGE_SECTION_CHECK @ 0x000d_5910: [fn(record: eax, flag: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The placement re-create pass (`sim_objects::placement_respawn`): marks the placement of every live placed object (source `+ab` 0 or 1: type `+aa`, index `+1a`) in a mask of retail's per-type limits (`0x44074c`), then makes each unnamed placement whose bit is clear.
    OBJECT_PLACEMENTS_RESPAWN @ 0x000d_5640: [fn() ret 0]; "docs/engine/sim-objects/object-update.md";
    /// `al` 1 when one of a block's records (`+70`, `+74` many, `0x60` apart from `+40`) has its byte `+40` set.
    DAMAGE_ANY_SET @ 0x000d_74b0: [fn(block: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 10 of docs/engine/sim-objects/sim-rewrite-objects.md: the vehicle update.
    /// Vehicle update: slot `+40` of `vehi`.
    VEHICLE_UPDATE @ 0x000e_fde0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The vehicle update's gate: `al` 1 when damage flags `+10a` bit 2 is
    /// set and the definition's vehicle type (`+1f0`) is 5, or 4 with
    /// definition `+218` equal to 1; the update then skips its physics.
    VEHICLE_UPDATE_GATE @ 0x000f_1320: [fn(object: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Sets the first word of the vehicle update's 16 contact records
    /// (`d8` bytes each, from `buffer + bc0`) to none.
    VEHICLE_CONTACTS_RESET @ 0x000f_06c0: [fn(buffer: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Vehicle pose: slot `+6c` of `vehi`; packs its arguments for `0xf0760`.
    VEHICLE_POSE @ 0x000f_0f50: [fn(object: stack 0, a: stack 1, b: stack 2, c: stack 3) ret 16], Hot; "docs/engine/sim-objects/object-update.md";
    /// Vehicle pose channels: refreshes the vehicle's channel records at body `+400` when its animation changed, then calls `callback` per live channel.
    VEHICLE_POSE_CHANNELS @ 0x000f_0760: [fn(object: stack 0, callback: stack 1, frame: stack 2) ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// The vehicle pose's per-channel callback: samples the channel record's animation (`0x1c7100`, or `0x1c7200` for an overlay).
    VEHICLE_POSE_CALLBACK @ 0x000f_06e0: [fn(object: stack 0, graph: stack 1, record: stack 2, weight: stack 3, a: stack 4, scale: stack 5, frame: stack 6) ret 28], Hot; "docs/engine/sim-objects/object-update.md";
    /// Animation channel evaluate: the channel record in `ebx` sampled at `weight` into the pose (the device pose `0x107000` calls it per live channel).
    ANIMATION_CHANNEL_EVALUATE @ 0x001c_6f60: [fn(channel: ebx, weight: stack 0, a: stack 1, b: stack 2, c: stack 3) ret 16]; "docs/engine/sim-objects/object-update.md";
    /// A channel's frame from a float frame position (its element through `1daea0`).
    ANIMATION_CHANNEL_SET_FRAME @ 0x001c_6560: [fn(channel: eax, frame: stack 0) ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Physics component update: the component record (`0xa0` bytes) stepped by `value` (the crate update `0x11bce0` passes 1.0).
    PHYSICS_COMPONENT_UPDATE @ 0x001d_24a0: [fn(component: stack 0, value: stack 1) ret 8]; "docs/engine/sim-objects/object-update.md";
    // The unit pose `0x112070`'s guest callees (`sim_objects::unit_slots`).
    /// The unit's action animation record (`ecx` the unit; `eax` the record, `+1c` its weight, or 0).
    UNIT_ACTION_ANIMATION @ 0x000c_8fc0: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Whether the unit's action takes its record's weight (`eax` the unit; `al`).
    UNIT_ACTION_WEIGHTED @ 0x0010_f890: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Binds an overlay animation into a channel record (`eax` the channel, `edx` the mask; handle, four -1; `al`; `ret 14`).
    ANIMATION_CHANNEL_BIND @ 0x001c_6470: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// The animation block's scale animation into `esi` (`eax` the block).
    ANIMATION_BLOCK_SCALE @ 0x001c_c150: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Sets a channel record from a handle (`eax` the block, `ebx` the flags; channel, handle; `al`; `ret 8`).
    ANIMATION_CHANNEL_SET @ 0x001c_b490: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Evaluates an overlay channel (`ebx` the channel, `edx` s0; weight, 1.0, s1, s2; `ret 10`).
    ANIMATION_CHANNEL_OVERLAY @ 0x001c_7200: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// An aim track of the graph (`eax` the graph's definition; handle; `eax` the track or 0; `ret 4`).
    ANIM_GRAPH_TRACK @ 0x001d_af30: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// The unit pose's track gate (`eax` the unit; 4 the aim, 5 the look; `al`; `ret 4`).
    UNIT_TRACK_GATE @ 0x0011_1590: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// A blend state's weight (`eax` the state; `xmm0`).
    ANIMATION_STATE_WEIGHT @ 0x001d_9370: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Clears a channel record (`ecx` the channel).
    ANIMATION_CHANNEL_INIT @ 0x001c_62f0: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Evaluates an aim channel at a yaw and pitch (`esi` the channel; yaw, pitch, weight, s0, s1, s2; `ret 18`).
    ANIMATION_CHANNEL_AIM @ 0x001c_7100: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Steps a blend state (`ecx` the state; rate; `ret 4`).
    ANIMATION_STATE_STEP @ 0x001d_9240: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// A vector's yaw and pitch (`eax` the out pair, `ecx` the vector; keeps `edx`).
    VECTOR_ANGLES @ 0x0011_df30: [opaque]; "docs/engine/sim-objects/object-update.md";
    /// Sets a channel record from a handle with flags (`eax` the block, `ebx` the flags; channel, handle, four -1; `al`; `ret 18`).
    ANIMATION_CHANNEL_SET_FLAGS @ 0x001c_b410: [opaque]; "docs/engine/sim-objects/object-update.md";
    // Slice 6b of docs/engine/sim-objects/sim-rewrite-objects.md: the unit update's state
    // children (`UNIT_CONTROL_REFRESH`, `ce0c0`, is named above).
    /// Unit control: desired aim and look, timed bits, the two linked objects (`UNIT_UPDATE`'s first call).
    UNIT_UPDATE_CONTROL @ 0x000c_49b0: [fn(unit: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Unit state: timers, unit states, held weapons (`UNIT_UPDATE`'s second call).
    UNIT_UPDATE_STATE @ 0x000c_58f0: [fn(unit: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Powered seats: calls `UNIT_CONTROL_REFRESH`, then moves each seat's power (`UNIT_UPDATE`'s fourth call).
    UNIT_POWERED_SEATS @ 0x000c_5eb0: [fn(unit: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 6c of docs/engine/sim-objects/sim-rewrite-objects.md: the rest of the unit
    // update (`UNIT_DIALOGUE_UPDATE` and `UNIT_LIGHT_UPDATE` are named above).
    /// The unit's timers (`+2e8`, `+2ca` with the deferred injury notice,
    /// `+1f4`); `al` whether any was running (`UNIT_UPDATE`'s fifth call).
    UNIT_TIMERS @ 0x000c_6740: [fn(unit: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Active camouflage: the levels at `+2b0` and `+2b4` moved toward body
    /// `+134` bits 3 and 4, and the Assassins skull's AI camouflage.
    UNIT_CAMO_UPDATE @ 0x000c_6810: [fn(unit: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The unit's team `+138`: the player's, the actor's, or for a vehicle
    /// its seated units'.
    UNIT_TEAM_UPDATE @ 0x000c_6990: [fn(unit: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Start a seat iterator (`0x18` bytes at `iterator`) at the unit's top
    /// biped or vehicle ancestor.
    UNIT_SEATS_BEGIN @ 0x000d_0620: [fn(unit: eax, iterator: ebx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The iterator's next biped or vehicle (its handle at `+10`, seat at
    /// `+14`, parent at `+c`); `al` whether there was one.
    UNIT_SEATS_NEXT @ 0x000d_0690: [fn(iterator: edx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The facing a unit with the seat facing flag is given: the actor's or
    /// the image's vector, turned by the wander's yaw; `facing` is the
    /// unit's `desired_facing`.
    UNIT_SEAT_FACING @ 0x000d_0080: [fn(unit: eax, facing: esi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the unit's animations hold its weapons back.
    UNIT_WEAPON_HOLD @ 0x0011_0ab0: [fn(unit: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether a damage record's direction (`vector`) meets the unit.
    UNIT_CONTACT_TEST @ 0x000c_c010: [fn(object: stack 0, vector: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// A unit's answer to a damage report: the notices, the injury and the
    /// timed value.
    UNIT_DAMAGE_RESPONSE @ 0x000c_a0b0: [fn(object: stack 0, report: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// The unit's animation state (`0xa0e` bytes; the vehicle update calls
    /// it): picks and starts the unit's two animation names and steps the
    /// limits block's three channels; `al` from its last two callees and
    /// the channels.
    UNIT_ANIMATION_STATE @ 0x0011_1650: [fn(unit: stack 0, record: stack 1) -> al ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// The channels block's fade `+40` and twelve scale bytes `+50`, and
    /// its blink byte `+2`; `al` whether a target is set or a scale is left.
    UNIT_ANIM_SCALES_STEP @ 0x0010_dc70: [fn(unit: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The channels block's thirteen weight bytes `+6e` blended by `+60 *
    /// +64`; `al` whether `+60` was above 0.
    UNIT_ANIM_WEIGHTS_BLEND @ 0x0010_eaf0: [fn(unit: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The address past a bit vector's words (`vector` is `{base,
    /// descriptor, count byte}`).
    ANIM_VECTOR_TAIL @ 0x0010_ee70: [fn(vector: edx) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Bit `bit` (the low word, signed) of a bit vector's words.
    ANIM_VECTOR_BIT @ 0x0010_eea0: [fn(bit: ecx, vector: edx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the channels block's name `+a4` is one of four.
    UNIT_CHANNEL_NAME_TEST @ 0x0011_0fc0: [fn(unit: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the unit's overlay neither links (`c7070`) nor is one of the
    /// names that stop it.
    UNIT_OVERLAY_ALLOWS @ 0x0011_1010: [fn(unit: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The channels block's five timers `+80`..`+90` stepped (`1d9320`);
    /// `al` the `or` of theirs.
    UNIT_ANIM_TIMERS_TICK @ 0x0011_3910: [fn(unit: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether an animation block is done: its flag `+6c`, or its live
    /// channel no longer plays.
    ANIM_BLOCK_DONE @ 0x0010_ee20: [fn(block: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The unit's default animation name for its state `+14c`; `byte` (in
    /// `dl`) steps two of them, `arg` 0 lets the block's request run.
    UNIT_DEFAULT_ANIM_NAME @ 0x0010_eef0: [fn(unit: eax, byte: edx, arg: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the unit may start the animation `name`, from its overlay
    /// and channel names; `byte` answers for one overlay rule.
    UNIT_ANIM_NAME_ALLOWED @ 0x0011_03a0: [fn(unit: stack 0, name: stack 1, byte: stack 2) -> al ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// The unit's request of the animation slot `k` (below 8): the
    /// slot's name to the notice `10f430`, its request name started.
    UNIT_ANIM_SLOT_REQUEST @ 0x0010_ff40: [fn(slot: ecx, unit: stack 0, a: stack 1, b: stack 2, out: stack 3, c: stack 4, d: stack 5) -> al ret 24], Hot; "docs/engine/sim-objects/object-update.md";
    /// The graph's `10000551` restarted on the unit's channel `C+dc`.
    UNIT_ANIM_CHANNEL_RESTART @ 0x0011_4330: [fn(unit: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The animation notice: the request `a1..a6` of the object's animation
    /// block, with `flags`; `al` whether it started.
    UNIT_ANIM_NOTICE @ 0x0010_f430: [fn(flags: eax, object: stack 0, a1: stack 1, a2: stack 2, a3: stack 3, a4: stack 4, a5: stack 5, a6: stack 6) -> al ret 28], Hot; "docs/engine/sim-objects/object-update.md";
    /// The unit takes a weapon in the way `mode` (0 to 7) names; `al` whether
    /// it did.
    UNIT_ADD_WEAPON @ 0x000c_d0c0: [fn(unit: stack 0, weapon: stack 1, mode: stack 2) -> al ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// The camouflage switched on or off (the unit's mode, ticks, flag bit 3
    /// and rate), then the state's sound (`c5890`).
    UNIT_CAMO_SET @ 0x000c_5740: [fn(unit: eax, on: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The globals' sound for a unit state, played on the object in `esi`.
    UNIT_STATE_SOUND @ 0x000c_5890: [fn(state: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 7a of docs/engine/sim-objects/sim-rewrite-objects.md: the biped update.
    /// Biped update: slot `+40` of `bipd`.
    BIPED_UPDATE @ 0x000d_d360: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The first object up the parent chain from `object` (itself
    /// included) whose body `+4` bit 26 is clear; none when the chain ends
    /// first. The biped update's first call, on its parent.
    OBJECT_CARRIER @ 0x000b_af40: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The biped's counter at body `+39d`, counted down; at 1 in state 3 it
    /// starts an animation (`10f430`). `al` 1 when it counted.
    BIPED_TIMER_UPDATE @ 0x000e_2d80: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// A seconds value times the tick rate, rounded by `fistp` (`ecx`
    /// returns the same integer).
    GAME_SECONDS_TO_TICKS @ 0x0014_69f0: [fn(seconds: stack 0) -> eax ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Visit active unit actions in order. A callback returning zero clears
    /// its action. Returns one if any callback returned nonzero.
    UNIT_ACTIONS_UPDATE @ 0x000e_6830: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// An action request for the unit: eight words on the stack, the action
    /// first, handed to `0xe6900`.
    BIPED_ACTION @ 0x000e_68c0: [fn(action: ecx, object: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The animation kind (0, 1, or 2 for any other) of an animation name
    /// (string ID).
    BIPED_ANIMATION_KIND @ 0x000d_d300: [fn(name: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// `eax` 1 when an unparented biped in state 1 or 3 has been in the air
    /// (body `+348` bit 0) long enough to land, else 0.
    BIPED_AIRBORNE_TEST @ 0x000e_4050: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// After the fall counter's time, the root velocity against a speed;
    /// above it, `0xe4d90` with kind 2.
    BIPED_FALL_UPDATE @ 0x000e_45e0: [fn(object: esi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The animation kind's counter at body `+39b` and, for two animation
    /// names, `0xe4d90` with kind 3 and a weight.
    BIPED_ANIMATION_STATE_UPDATE @ 0x000e_4c50: [fn(object: edi) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The look toward the target (body `+13c`): a head marker, the aim
    /// clamped to the look limits, and body `+3cc..3d4` stepped toward the
    /// result.
    BIPED_LOOK_UPDATE @ 0x000d_e190: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    // Slice 7b of docs/engine/sim-objects/sim-rewrite-objects.md: the biped
    // post-physics update.
    /// Biped post-physics update: slot `+44` of `bipd`.
    BIPED_POST_UPDATE @ 0x000d_d990: [fn(object: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The step of the crouch fraction (body `+2c4`) this tick: the
    /// definition's rate (an actor may scale it) times the tick length,
    /// toward 1 or 0 by the control bit (body `+134` bit 23).
    BIPED_CROUCH_STEP @ 0x000d_d7d0: [fn(object: eax) -> xmm0 ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The height the crouch step moves the biped this tick into `out`,
    /// `al` 1 when there is one (landing or forced to crouch, the step not
    /// zero).
    BIPED_CROUCH_HEIGHT @ 0x000d_d8e0: [fn(object: edi, out: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// `al` 1 in state 6 with body `+3f8` set and `+348` bit 13.
    BIPED_CROUCH_FORCED @ 0x000e_0dc0: [fn(object: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// A collision query below an airborne biped and the stuck counter at
    /// body `+3ab`.
    BIPED_GROUND_PROBE @ 0x000e_30c0: [fn(object: ebx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// `al` the flag bit of the surface the biped stands on (body `+354`),
    /// 0 with a contact object.
    BIPED_GROUND_FLAG @ 0x000d_df60: [fn(object: eax) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The ground and jump counters at body `+39c` and `+39e`, and the
    /// jump `0xe4770` when the control asks for it; `al` 1 when it jumped.
    BIPED_JUMP_UPDATE @ 0x000e_4680: [fn(object: edi) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Apply a jump along the biped's up axis relative to its moving support.
    BIPED_JUMP @ 0x000e_4770: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The biped's state fallback (the state 3 step's other states): the
    /// pose, rate and notice reset, then the push by the clearance.
    BIPED_STATE_FALLBACK @ 0x000e_18d0: [fn(object: eax, push: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The biped's clearance: its raised position, standing height and radius.
    BIPED_CLEARANCE @ 0x000d_f5f0: [fn(object: eax, out: ecx, height: stack 0, radius: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// The state 4 finish: the action request `6000086`, then the movement
    /// block's words cleared.
    BIPED_STATE4_FINISH @ 0x000e_6f90: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The state timer: by the kind `e5980` names, the movement state machine,
    /// `e5750` or `e5790`.
    BIPED_STATE_TIMER @ 0x000e_5930: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The seat aim pull: `point` moved toward the body's targets by a
    /// weight from `from`'s height.
    BIPED_SEAT_AIM @ 0x000d_f380: [fn(object: eax, point: stack 0, from: stack 1, arg: stack 2) ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// The item's upright frame: the up from the image, the forward squared
    /// to it, then the frame set.
    ITEM_UPRIGHT @ 0x0010_b360: [fn(item: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The item's drop reset: `b9b90`, then `+13a` and bit 5 of `+12c` clear.
    ITEM_DROP_RESET @ 0x0010_c850: [fn(item: ecx) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// Whether the item is held: bit 0 of `+12c` set, bit 1 clear.
    ITEM_HELD @ 0x0010_cf50: [fn(item: ecx) -> al ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The first object of mask `1c` whose count `+12e` is above 0, into `out`.
    ITEM_FIRST_COUNTED @ 0x0010_ca00: [fn(out: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The item's flag bit 3 refreshed, and a type 2 item's notice.
    ITEM_FLAGS_REFRESH @ 0x0010_ccc0: [fn(item: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The item's push: a velocity from its frame by `xmm6`, `a` and `b`, set,
    /// and the item woken when it moves.
    ITEM_PUSH @ 0x0010_b010: [fn(item: esi, a: stack 0, b: stack 1) ret 8], Hot; "docs/engine/sim-objects/object-update.md";
    /// The recent damage's decay: the count steps, the sum and the pending
    /// decay by their rates, and both at 0 retire the count.
    DAMAGE_RECENT_DECAY @ 0x000d_8b50: [fn(rates: edx, count: esi, pending: ebx, sum: edi, flag: stack 0) -> al ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// Fills the physics step's input record (`0x1e68a0`) and, by the
    /// state, its fields `+44`, `+48`, `+4c`.
    BIPED_PHYSICS_INPUT @ 0x000d_d0d0: [fn(object: stack 0, record: stack 1, flag: stack 2) ret 12], Hot; "docs/engine/sim-objects/object-update.md";
    /// The landing's kind and ticks at body `+34c..34f`, from a speed in
    /// `xmm2` against the definition's bands.
    BIPED_LANDING_UPDATE @ 0x000e_4330: [fn(object: eax) ret 0], Hot; "docs/engine/sim-objects/object-update.md";
    /// The contact object at body `+394` and its counter `+398`.
    BIPED_CONTACT_UPDATE @ 0x000e_2fa0: [fn(object: eax, contact: ebx, unused: stack 0) ret 4], Hot; "docs/engine/sim-objects/object-update.md";
    /// The seat rays of a biped riding a parent and the event (`54`, `55`
    /// or `56`) they raise on its seat target (`1fb7e0`).
    BIPED_SEAT_UPDATE @ 0x000e_3380: [fn(object: stack 0) ret 4], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The fall test of a biped in state 1: past the globals' falling
    /// speed, the distance damage and the delete.
    BIPED_SEAT_EXIT @ 0x000e_3700: [fn(object: eax) ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The forward and up turned by the angular velocity over a tick.
    BIPED_STATE3_TURN @ 0x000e_3910: [fn(object: eax) ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// `eax` 1 when the animation block has a name and a graph and
    /// `0x10ee20` answers 0.
    BIPED_POST_STATE @ 0x0011_3e40: [fn(object: eax) -> eax ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The pose's root scale: the fade of body `+3ec` times `[45ded8]`
    /// in state 3 with `+34b` set, else 0.
    BIPED_ROOT_SCALE @ 0x000e_1670: [fn(object: eax) -> xmm0 ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The state 3 step's entry to sub-state 1: the position plus the
    /// definition's `+288` entry handed to `0xe1b60`; `al` its answer.
    BIPED_ANIMATION_START @ 0x000e_16b0: [fn(object: stack 0) -> al ret 4], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// Sub-state 1's periodic: the unit's current record's node position
    /// and weight handed to `0xe1b60`.
    BIPED_STATE1_PERIODIC @ 0x000e_1a80: [fn(object: eax) ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// Sub-state 1's tick: the fade of body `+3ec` weighed into each of the
    /// unit's channels (`0x1d35d0`).
    BIPED_STATE1_TICK @ 0x000e_0e00: [fn(object: eax) ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// Sub-state 1's placement: the unit's current record (`0x181bd0`) tried at the position and
    /// weight (`0xe1c40`) and applied (`0xe23e0`); `eax` the last one's.
    BIPED_STATE1_PLACE @ 0x000e_1b60: [fn(object: edi, position: stack 0, weight: stack 1) -> eax ret 8], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The movement input's crouch gate: 1, or the crouch record's curve.
    BIPED_CROUCH_GATE @ 0x000d_fa60: [fn(object: eax) -> xmm0 ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The movement input's position and look vector in the world, by the
    /// animation block's frame (`0x1cdcd0`) and the world matrix.
    BIPED_MOVEMENT_VECTORS @ 0x000e_59e0: [fn(object: eax, look: ebx, position: esi) ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The movement step's crouch walk (`0x1d5120`) into body `+3aa`.
    BIPED_CROUCH_WALK @ 0x000e_0c70: [fn(word: ecx, object: ebx) ret 0], Hot; "docs/engine/sim-world/sim-world-design.md";
    /// The movement step's animation record names by state and kind.
    BIPED_STATE_RECORD @ 0x000e_2e90: [fn(object: eax, record: ebx, word: edi, kind: stack 0, byte: stack 1, out: stack 2) ret 12], Hot; "docs/engine/sim-world/sim-world-design.md";
    // The rasterizer's start-up and shutdown in Rust, with no device
    // (docs/engine/render-bridge/guest-entries.md, "Start-up and shutdown").
    /// `boot_display_once`: the boot device made and released.
    BOOT_DISPLAY_ONCE @ 0x0001_2420: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// `boot_device_create`: the first device, before the rasterizer's.
    BOOT_DEVICE_CREATE @ 0x0001_2490: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// `rasterizer_initialize`, from `0x12000`.
    RASTERIZER_INITIALIZE @ 0x0001_2560: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// `game_device_create`: the display mode words, then the device.
    GAME_DEVICE_CREATE @ 0x0001_28c0: [fn(mode: eax) -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The rasterizer's shutdown, from `0x12080`.
    RASTERIZER_DISPOSE @ 0x0001_41c0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The frame buffers' globals and the textures over them.
    FRAME_BUFFERS_CREATE @ 0x0001_4600: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// [`FRAME_BUFFERS_CREATE`]'s globals dropped.
    FRAME_BUFFERS_DISPOSE @ 0x0001_4980: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The 64 x 64 targets of `0x14850` dropped.
    SMALL_TARGETS_DISPOSE @ 0x0001_4a60: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A state block's render states stored (`LAYER_SETUP` and two more).
    STATE_BLOCK_APPLY @ 0x0001_8900: [fn(block: stack 0, entries: stack 1) ret 8], Hot; "docs/engine/render-bridge/guest-entries.md";
    /// The three default textures (2D, volume, cube) and their texels.
    DEFAULT_TEXTURES_CREATE @ 0x0001_d0e0: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// [`DEFAULT_TEXTURES_CREATE`]'s globals dropped.
    DEFAULT_TEXTURES_DISPOSE @ 0x0001_d2a0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A palette made and filled from a table.
    PALETTE_CREATE @ 0x0001_d3f0: [fn(kind: eax, source: stack 0, out: stack 1) -> al ret 8]; "docs/engine/render-bridge/guest-entries.md";
    /// A geometry cache block dropped (from the shutdown only).
    CACHE_BLOCK_DISPOSE @ 0x0013_59d0: [fn(block: esi) ret 0]; "docs/engine/render-bridge/guest-entries.md";
    // The game's own functions the start-up and shutdown call.
    /// The display mode defaults (frame counter, aspect, refresh).
    DISPLAY_DEFAULTS @ 0x0001_69f0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The window and safe-area shorts at `0x485a8a..0x485a98`.
    DISPLAY_WINDOW @ 0x0001_6a30: [fn(safe_y: ecx, safe_x: edx, scale: xmm0) ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// Rasterizer tables zeroed (`0x487288`).
    RASTERIZER_TABLES_RESET @ 0x0001_c1b0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The texture switch's results (`0x51f3c8..`) reset.
    TEXTURE_SWITCH_RESET @ 0x0001_c810: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// Rasterizer arrays zeroed (`0x487b18`, `0x4aeb1c`).
    RASTERIZER_ARRAYS_RESET @ 0x0001_d660: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The 64 x 64 textures `0x509374`, `0x50937c` and their surfaces.
    SMALL_TARGETS_CREATE @ 0x0001_4850: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The render-target table `0x4b4b58`.
    TARGETS_CREATE @ 0x0001_d770: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A rasterizer buffer of `0x1c000` bytes.
    RASTERIZER_BUFFER_CREATE @ 0x0001_e110: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A rasterizer pool from `0x1358e0`.
    RASTERIZER_POOL_CREATE @ 0x0001_eff0: [fn() -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The fade record `[0x5093e0]` from the game-state allocator.
    FADE_RECORD_CREATE @ 0x0001_fbb0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A geometry cache (`[0x468758]`'s allocator, `0x188c` bytes).
    GEOMETRY_CACHE_CREATE @ 0x0012_d8b0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A texture cache (`[0x468758]`'s allocator, `0x508c` bytes).
    TEXTURE_CACHE_CREATE @ 0x0012_c0d0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// One bit of the `0x51f40c` table cleared.
    RASTERIZER_BIT_CLEAR @ 0x0002_0e50: [fn(index: eax) ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The game-state allocator's checksum of one allocation's size.
    GAME_STATE_SIZE_CRC @ 0x0016_3ba0: [fn(size: eax, words: edi, crc: stack 0) ret 4]; "docs/engine/render-bridge/guest-entries.md";
    /// A `0x24`-byte game-state record.
    RASTERIZER_STATE_CREATE @ 0x0002_0eb0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A palette header and its memory.
    PALETTE_ALLOCATE @ 0x0001_5b10: [fn(kind: eax, out: ebx) -> al ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A 2D texture header and its memory.
    TEXTURE_ALLOCATE @ 0x0001_58f0: [fn(flag: al, format: ecx, out: ebx, width: stack 0, height: stack 1, levels: stack 2, usage: stack 3) -> al ret 16]; "docs/engine/render-bridge/guest-entries.md";
    /// A volume texture header and its memory.
    VOLUME_ALLOCATE @ 0x0001_5a60: [fn(format: eax, usage: ecx, out: ebx, width: stack 0, height: stack 1, depth: stack 2, levels: stack 3) -> al ret 16]; "docs/engine/render-bridge/guest-entries.md";
    /// A cube texture header and its memory.
    CUBE_ALLOCATE @ 0x0001_59b0: [fn(edge: eax, format: ecx, out: ebx, levels: stack 0, usage: stack 1) -> al ret 8]; "docs/engine/render-bridge/guest-entries.md";
    /// The video mode read before the boot device.
    VIDEO_MODE_READ @ 0x0001_23b0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A rasterizer buffer `[0x4b6288]` freed.
    RASTERIZER_BUFFER_DISPOSE @ 0x0001_e310: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The rasterizer pool's entries freed.
    RASTERIZER_POOL_DISPOSE @ 0x0001_f2b0: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// A cache block unlinked.
    CACHE_BLOCK_UNLINK @ 0x0012_c770: [fn(block: stack 0) ret 4]; "docs/engine/render-bridge/guest-entries.md";
    /// The texture cache dropped.
    TEXTURE_CACHE_DISPOSE @ 0x0012_c190: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// The geometry cache dropped.
    GEOMETRY_CACHE_DISPOSE @ 0x0012_d970: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    /// `NtFreeVirtualMemory` through its wrapper: nonzero on success.
    VIRTUAL_FREE @ 0x0033_12fa: [fn(base: stack 0, size: stack 1, kind: stack 2) -> eax ret 12]; "docs/engine/render-bridge/guest-entries.md";
    /// `GetLastError`: the thread's last error, read after a failed free
    /// or allocation.
    FREE_FAILED @ 0x002d_1d3e: [fn() ret 0]; "docs/engine/render-bridge/guest-entries.md";
    // The walks' callouts' callees (`sim_objects::object_callouts`;
    // docs/engine/sim-bridge/object-callouts.md, "Walk callouts").
    /// The replicated transform of an attached object (`a9570`'s path for `+14` not none).
    OBJECT_REPLICATED_ATTACHED @ 0x000a_9640: [fn(object: edi) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Fill the 40-byte replicated transform record of an object.
    OBJECT_REPLICATED_READ @ 0x000a_9820: [fn(object: ecx, record: stack 0) ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Record bit 0: the record's position (`+4`) against body `+64`.
    OBJECT_REPLICATED_POSITION @ 0x000a_9a70: [fn(object: eax, record: edx) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Record bit 1: the record's motion.
    OBJECT_REPLICATED_MOTION @ 0x000a_9b40: [fn(object: eax, record: stack 0) ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The record handed to the owner's (`+d4`) peer in network modes 4 and 5.
    OBJECT_REPLICATED_REPORT @ 0x000a_99f0: [fn(object: eax, record: stack 0) ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// An object iterator's next body (its handle at iterator `+8`), 0 at the end.
    OBJECT_ITERATOR_NEXT @ 0x000b_aeb0: [fn(iterator: stack 0) -> eax ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// One weapon's deferred shot.
    WEAPON_DEFERRED_FIRE_ONE @ 0x000f_d980: [fn(weapon: stack 0) ret 4]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Whether the collector runs another pass in `mode`; writes the done byte at `[esi]`.
    OBJECTS_COLLECT_GATE @ 0x000b_f1c0: [fn(mode: eax, done: esi) -> al ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The collector's root pass `pre`: the unattached root objects into the scratch (a count, then the handles), at most the pool's slots.
    OBJECTS_COLLECT_GATHER @ 0x000b_f240: [fn(mode: stack 0, scratch: stack 1, size: stack 2) ret 12]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A cluster's first collideable object reference: the handle, its bounds at `[bounds]`, the next reference at `[ebx]`.
    OBJECT_CLUSTER_FIRST_COLLIDEABLE @ 0x000b_8940: [fn(next: ebx, cluster: stack 0, bounds: stack 1) -> eax ret 8]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The same for the cluster's other list.
    OBJECT_CLUSTER_FIRST_OTHER @ 0x000b_8a10: [fn(next: ebx, cluster: stack 0, bounds: stack 1) -> eax ret 8]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The lifted readers of the object visit marks, typed (docs/engine/sim-objects/object-update.md, "Visit marks").
    /// Every object referenced in `count` clusters (an `i16` array), once, into `out` up to `capacity`: the collideable list under `lists` bit 0, the other under bit 1.
    OBJECT_CLUSTER_OBJECTS @ 0x000b_b430: [fn(lists: stack 0, count: stack 1, clusters: stack 2, capacity: stack 3, out: stack 4) -> ax ret 20]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// Marks an object with the current visit generation; 1 when it was not marked.
    OBJECT_MARK @ 0x000b_ec70: [fn(object: eax) -> al ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The children of an object whose `+18` node is the marker `name`'s: each leaves the object and attaches again (`OBJECT_UNPARENT`, `OBJECT_ATTACH`).
    OBJECT_MARKER_CHILDREN @ 0x0013_c5a0: [fn(object: esi, name: eax, a: stack 0, b: stack 1) -> eax ret 8]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// An attached object leaves its parent: the script's `objects_detach`, the grenade release and the delete tree call it.
    OBJECT_UNPARENT @ 0x000b_9a90: [fn(object: ebx) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// A child attaches to a parent (`eax` and `a` as `13c5a0` passes them).
    OBJECT_ATTACH @ 0x000b_8ee0: [fn(marker: eax, parent: stack 0, a: stack 1, child: stack 2) ret 12]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The aim assist's candidate walk: the objects in the clusters a cone from `cluster` reaches and the players' root parents, each walked with its children and siblings (Rust; `1a5910` and `1a5c00` stay guest calls); the candidate count.
    AIM_TARGET_CANDIDATES @ 0x001a_54a0: [fn(params: stack 0, cluster: stack 1, point: stack 2, direction: stack 3, a: stack 4, candidates: stack 5, b: stack 6) -> eax ret 28]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The players' pass after a structure switch: each player's root object moves by the switch record's shift, the other players are placed by the switching one, every player's `+2a` word becomes none.
    PLAYERS_BSP_SWITCH @ 0x0014_b6a0: [fn() -> eax ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The next player of an iterator (`+4` the array, `+8` the handle, `+c` the index); `al` 0 at the end.
    PLAYER_ITERATOR_NEXT @ 0x0006_b380: [fn(iterator: esi) -> al ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The players' pass calls it for each other player before it moves (`edi` the loaded structure word `[4686c4]`).
    PLAYERS_BSP_SWITCH_PLAYER @ 0x001c_7e70: [fn(player: eax, bsp: edi) ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The players' pass moves another player by the switching player's unit, to `point`, facing `facing` (or none).
    PLAYERS_BSP_SWITCH_MOVE @ 0x0014_e0f0: [fn(player: stack 0, unit: stack 1, point: stack 2, facing: stack 3) ret 16]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    /// The players' pass ends with it.
    PLAYERS_BSP_SWITCH_AFTER @ 0x0015_2340: [fn() -> eax ret 0]; "docs/engine/sim-bridge/lifted-to-rust-map.md";
    // The object pool's storage (docs/engine/sim-objects/object-update.md, "Object storage").
    /// `objects_initialize`: the objects array, the body heap, the phase state, the marks' words, the handle table and the two cluster tables.
    OBJECTS_INITIALIZE @ 0x000b_67c0: [fn() -> eax ret 0]; "docs/engine/sim-objects/object-update.md";
    /// The first of `objects_initialize`'s calls: `0x354` bytes from the game-state allocator.
    OBJECT_STATE_NEW @ 0x000d_4830: [fn() ret 0]; "docs/engine/sim-objects/object-update.md";
    /// Copies the object type descriptors' pointers from `0x468630` to `0x4e0330`.
    OBJECT_TYPES_INITIALIZE @ 0x0010_88e0: [fn() ret 0]; "docs/engine/sim-objects/object-update.md";
    /// `data_new`: a named datum array of `count` elements from an allocator object.
    DATA_NEW @ 0x0016_b570: [fn(count: eax, allocator: edi, name: stack 0, size: stack 1, flags: stack 2) -> eax ret 12]; "docs/hooking/guest-layout/datum_new.md";
    /// `game_state_pool_new`: a memory pool of `bytes` bumped from the game-state block.
    GAME_STATE_POOL_NEW @ 0x0012_3dd0: [fn(bytes: eax, name: stack 0) -> eax ret 4]; "docs/retail/engine-map/shell.md";
    /// Formats into a buffer of `capacity` bytes (cdecl, more arguments after `format`); `eax` the buffer.
    STRING_FORMAT @ 0x0011_c9c0: [fn(buffer: esi, capacity: edi, format: stack 0) -> eax ret 0]; "docs/engine/sim-objects/object-update.md";
    /// A datum array named after `name`, `count` elements of `element + 0xc` bytes, from the game-state allocator.
    DATA_NEW_NAMED @ 0x0029_6270: [fn(name: eax, count: ebx, element: stack 0) -> eax ret 4]; "docs/engine/sim-objects/object-update.md";
}

/// The point at `base`, if the table names one.
pub fn by_base(base: u32) -> Option<&'static Point> {
    ALL.iter().copied().find(|p| p.base == base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_address_is_named_once() {
        let mut seen = std::collections::BTreeMap::new();
        for p in ALL {
            assert!(seen.insert(p.base, p.name).is_none(), "{} twice", p.name);
            assert!(p.doc.starts_with("docs/"), "{}: doc {}", p.name, p.doc);
        }
        for g in GLOBALS {
            assert!(seen.insert(g.base, g.name).is_none(), "{} twice", g.name);
        }
    }

    #[test]
    fn the_macro_reads_signatures_and_flags() {
        assert_eq!(
            GAME_TICK.sig,
            Sig::Fn {
                args: &[],
                ret: None,
                pop: 0
            }
        );
        assert_eq!(GAME_ACTIVATE.sig.arg("options"), Some(Loc::Eax));
        assert_eq!(WEAPON_FIRE.sig.arg("barrel"), Some(Loc::Stack(1)));
        assert_eq!(WEAPON_FIRE.class, Class::Optional);
        assert!(LOCALE_FIND.hot && !GAME_TICK.hot);
        assert!(PLAYER_KILLED.sig.is_opaque());
        assert_eq!(GAME_MEDAL.sig.arg("medal"), Some(Loc::Eax));
        assert_eq!(GAME_MEDAL.sig.arg("player"), Some(Loc::Ecx));
        assert_eq!(GAME_MEDAL.sig.arg("count"), Some(Loc::Ebx));
        assert!(matches!(
            GAME_MEDAL.sig,
            Sig::Fn {
                ret: None,
                pop: 0,
                ..
            }
        ));
        assert_eq!(GAME_MEDAL.class, Class::Optional);
        // The engine vtable slots are thiscall: the engine object in ECX.
        assert_eq!(SLAYER_KILL.sig.arg("engine"), Some(Loc::Ecx));
        assert_eq!(SLAYER_KILL.sig.arg("victim"), Some(Loc::Stack(1)));
        assert!(matches!(
            SLAYER_KILL.sig,
            Sig::Fn {
                ret: None,
                pop: 16,
                ..
            }
        ));
        assert!(matches!(
            ENGINE_TRAIT_QUERY.sig,
            Sig::Fn {
                ret: Some(Loc::Al),
                pop: 8,
                ..
            }
        ));
        for query in [
            &CTF_TRAIT_QUERY, &ODDBALL_TRAIT_QUERY, &KING_TRAIT_QUERY,
            &JUGGERNAUT_TRAIT_QUERY, &TERRITORIES_TRAIT_QUERY,
        ] {
            assert_eq!(query.sig, ENGINE_TRAIT_QUERY.sig, "{}", query.name);
        }
        // The routines a script's calls reach: register arguments, no pop.
        assert_eq!(JUGGERNAUT_ROLE_SET.sig.arg("player"), Some(Loc::Eax));
        assert_eq!(JUGGERNAUT_ROLE_SET.sig.arg("on"), Some(Loc::Ecx));
        assert!(matches!(
            JUGGERNAUT_ROLE_SET.sig,
            Sig::Fn {
                ret: None,
                pop: 0,
                ..
            }
        ));
        assert_eq!(ODDBALL_BALL_RETURN.sig.arg("ball"), Some(Loc::Eax));
        assert!(matches!(
            ODDBALL_BALL_RETURN.sig,
            Sig::Fn {
                ret: None,
                pop: 0,
                ..
            }
        ));
        assert_eq!(OBJECTIVE_RETURN.sig.arg("object"), Some(Loc::Esi));
        assert!(matches!(
            OBJECTIVE_RETURN.sig,
            Sig::Fn {
                ret: None,
                pop: 4,
                ..
            }
        ));
        // The objective registry's routines a script's objectives reach.
        assert_eq!(OBJECTIVE_UNREGISTER.sig.arg("object"), Some(Loc::Eax));
        assert_eq!(OBJECTIVE_DROP.sig.arg("object"), Some(Loc::Edi));
        for (p, pop) in [(&OBJECTIVE_REGISTER, 8), (&OBJECTIVE_UNREGISTER, 0), (&OBJECTIVE_PICKUP, 8), (&OBJECTIVE_DROP, 4)] {
            assert!(matches!(p.sig, Sig::Fn { ret: None, pop: q, .. } if q == pop), "{}", p.name);
        }
        assert_eq!(by_base(0x0013_7fe0).map(|p| p.name), Some("GAME_TICK"));
    }
}
