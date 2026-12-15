//! The post-update shell's typed kernels (docs/engine/sim-objects/object-update.md,
//! "Slice 4 bodies"; docs/engine/sim-bridge/lifted-to-rust-map.md, "Post-update
//! shell and node matrices"): the physics component's transform `bc5e0`,
//! the node matrices `bd090`, its animate `bdb60`, the node-matrix notify `be1d0`, the
//! attachment refresh `bef30`, the component nodes `1d3920` and their node tree `1d3d20`
//! ([`node_tree`]), and the live motion `a9820`, `a98b0` and `a9940` ([`motion`]).
//!
//! Each is a transcription of the retail function over a [`Callout`] host:
//! the reads and writes are retail's, every callee stays one call of the
//! host with the registers and stack words retail sets (a guest call, or
//! for `bd090` a Rust leaf where its host has one, [`node_matrices`]), made
//! below retail's frame (`GuestMem::enter`), and every pointer a callee is handed lies
//! where retail's frame had it. Each kernel takes `entry`, the `ESP` at the
//! function's first instruction (the return address).
//!
//! [`Callout`]: crate::callout::Callout

pub mod animate;
pub mod attachments;
pub mod component_nodes;
pub mod component_transform;
pub mod layers;
pub mod motion;
pub mod node_tree;
pub mod node_matrices;
pub mod nodes_notify;

/// The datum none.
pub(crate) const NONE: u32 = u32::MAX;

/// The guest functions and globals the five read and call.
pub mod addr {
    use guest_layout::points;

    /// The physics components' datum array (its `+44` the records).
    pub const COMPONENTS: u32 = points::PHYSICS_COMPONENTS.base;
    /// Holds a pointer to the zero vector `bc5e0` hands out.
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    /// The game globals (`+c` the network mode).
    pub const GAME_GLOBALS: u32 = points::GAME_GLOBALS.base;

    // `bc5e0`'s callees.
    /// `(esi record) -> al`: the rigid body moved.
    pub const COMPONENT_MOVED: u32 = points::PHYSICS_COMPONENT_MOVED.base;
    /// `(eax record +74, edi record) -> al`: the component has a transform.
    pub const COMPONENT_HAS_TRANSFORM: u32 = points::PHYSICS_COMPONENT_HAS_TRANSFORM.base;
    /// `(edi record, out: stack 0)`; `ret 4`: the component's transform.
    pub const COMPONENT_TRANSFORM: u32 = points::PHYSICS_COMPONENT_TRANSFORM.base;
    /// `(eax object, esi forward, edi up)`: the basis made parent-relative.
    pub const PARENT_RELATIVE: u32 = points::OBJECT_BASIS_TO_PARENT.base;
    /// `b7430`, the transform setter (nine stack words; `ret 24`).
    pub const SET_TRANSFORM: u32 = points::OBJECT_SET_TRANSFORM.base;
    /// `(eax index, ecx out, edx record)`: the rigid body's velocities.
    pub const RIGID_LINEAR: u32 = points::RIGID_BODY_LINEAR_VELOCITY.base;
    pub const RIGID_ANGULAR: u32 = points::RIGID_BODY_ANGULAR_VELOCITY.base;
    /// `b7740 (eax object, ecx linear, edi angular, quiet: stack 0)`; `ret 4`.
    pub const SET_VELOCITY: u32 = points::OBJECT_SET_VELOCITY.base;
    /// `(eax component handle)`: the component settles.
    pub const COMPONENT_SETTLE: u32 = points::PHYSICS_COMPONENT_SETTLE.base;

    // `bef30`'s callees.
    /// `(ecx object) -> al`: the object is being removed.
    pub const REMOVING: u32 = points::OBJECT_REMOVING.base;
    /// `(eax light)`: light list removal.
    pub const LIGHT_UNLINK: u32 = points::LIGHT_UNLINK.base;
    /// `(light: stack 0)`; `ret 4`: light list update.
    pub const LIGHT_LINK: u32 = points::LIGHT_LINK.base;
    /// `(object, lights, lists)`; `ret c`: the object's own lights.
    pub const OBJECT_LIGHTS: u32 = points::OBJECT_LIGHTS_REFRESH.base;
    /// `bef30` itself, for the child.
    pub const ATTACHMENTS: u32 = points::OBJECT_ATTACHMENTS.base;

    // `be1d0`'s callees.
    /// `(eax object, count out: stack 0) -> eax` the node matrices; `ret 4`.
    pub const NODE_MATRICES_OF: u32 = points::OBJECT_NODE_MATRICES_OF.base;
    /// `(ebx object, count, matrices)`; `ret 8`: the slot `+74` dispatcher.
    pub const NODES_DISPATCH: u32 = points::OBJECT_TYPE_NODES.base;

    // `bd090`'s callees, in call order.
    /// `(eax object) -> xmm0`: the biped's root scale.
    pub const ROOT_SCALE: u32 = points::BIPED_ROOT_SCALE.base;
    /// `(component, mask, scale)`; `ret c`: the component's nodes.
    pub const COMPONENT_NODES: u32 = points::PHYSICS_COMPONENT_NODES.base;
    /// `(eax object, node: stack 0) -> eax`; `ret 4`: a node's matrix.
    pub const PARENT_NODE: u32 = points::OBJECT_NODE_MATRIX.base;
    /// `(definition, out)`; `ret 8`: the default orientations.
    pub const SEED_ORIENTATIONS: u32 = points::SKELETON_SEED_ORIENTATIONS.base;
    /// `(eax object) -> al`.
    pub const HAS_ANIMATION: u32 = points::OBJECT_HAS_ANIMATION.base;
    /// `(ecx object) -> al`.
    pub const ATTACHED: u32 = points::OBJECT_ATTACHED.base;
    /// `(ecx mask) -> al`.
    pub const MASK_EMPTY: u32 = points::NODE_MASK_EMPTY.base;
    /// `(eax mask)`.
    pub const MASK_INVERT: u32 = points::NODE_MASK_INVERT.base;
    /// `(eax count, esi mask)`.
    pub const MASK_TRIM: u32 = points::NODE_MASK_TRIM.base;
    /// `(eax count, ecx mask, edx object, skeleton, animation, out)`; `ret c`.
    pub const ANIMATE: u32 = points::OBJECT_ANIMATE.base;
    /// `(eax word, ecx bit, dl set)`.
    pub const SET_FLAG: u32 = points::NODE_MASK_SET.base;
    /// `(eax record) -> al`.
    pub const ANIMATION_VALID: u32 = points::ANIMATION_VALID.base;
    /// `(ecx channel) -> eax`: the channel's graph entry.
    pub const ANIMATION_GRAPH: u32 = points::ANIMATION_CHANNEL_GRAPH.base;
    // `1d3920`'s callees.
    /// `1d08e0 (eax rigid body, ecx record, esi out)`: the rigid body's
    /// matrix.
    pub const RIGID_NODE_MATRIX: u32 = points::PHYSICS_RIGID_BODY_NODE_MATRIX.base;
    /// `1d3d20 (ecx record; node, mask, local, orientations, count)`; `ret 14`.
    pub const NODE_TREE: u32 = points::PHYSICS_COMPONENT_NODE_TREE.base;
    // `1d3d20`'s callees (and `142a60`).
    /// `141590 (eax out, ecx matrix)`: the inverse.
    pub const INVERT: u32 = points::MATRIX_INVERSE.base;
    /// `141e10 (eax out, ecx quaternion)`: the basis.
    pub const TO_BASIS: u32 = points::QUATERNION_BASIS.base;
    /// `142360 (eax out, esi matrix)`: the orientation.
    pub const TO_ORIENTATION: u32 = points::MATRIX_ORIENTATION.base;
    /// `1236f0 (eax resource, cl 1)`: the cache request `1c6440`'s preload
    /// makes for a streamed element.
    pub const RESOURCE_REQUEST: u32 = points::ANIMATION_RESOURCE_REQUEST.base;
    /// `(ecx object, esi out) -> al`.
    pub const MOTION_POSITION: u32 = points::OBJECT_MOTION_POSITION.base;
    /// `(ecx object, esi up out, edi forward out) -> al`.
    pub const MOTION_BASIS: u32 = points::OBJECT_MOTION_BASIS.base;
    /// `a9820 (ecx object; record) -> al`; `ret 4`: the motion query the
    /// two make (`motion::query`).
    pub const MOTION_QUERY: u32 = points::OBJECT_REPLICATED_READ.base;
    /// `bdc40 (eax forward, ecx up, bl mirrored, position, scale, flags,
    /// parent, out)`; `ret 14`: the root transform.
    pub const ROOT_TRANSFORM: u32 = points::OBJECT_ROOT_TRANSFORM.base;
    /// `1421f0 (out, record)`; `ret 8`: a node record to a matrix.
    pub const POSE_MATRIX: u32 = points::OBJECT_POSE_MATRIX.base;
    /// `142a60 (ecx parent, edx child, out)`; `ret 4`: the composition.
    pub const COMPOSE: u32 = points::OBJECT_TRANSFORM_COMPOSE.base;
    /// `1090d0 (ebx object, matrix)`; `ret 4`: the after-root dispatcher.
    pub const AFTER_ROOT: u32 = points::OBJECT_TYPE_AFTER_ROOT.base;

    // `bdb60`'s callees, in call order.
    /// `13e530 (eax count, edi mask) -> eax`: the highest bit set (Rust in
    /// the kernel, `animate::highest_bit`).
    pub const MASK_HIGHEST: u32 = points::NODE_MASK_HIGHEST.base;
    /// `1daea0 (edx graph; clip) -> eax`; `ret 4`: the graph's element.
    pub const GRAPH_ELEMENT: u32 = points::ANIMATION_GRAPH_ELEMENT.base;
    /// `1cd590 (block, skeleton, 1.0, mask, out, 0, object)`; `ret 1c`.
    pub const BASE_POSE: u32 = points::OBJECT_ANIMATION_BASE_POSE.base;
    /// `bd970 (object, skeleton, block, mask, count, out)`; `ret 18`.
    pub const LAYERS: u32 = points::OBJECT_ANIMATION_LAYERS.base;
    // `bd970`'s callees (and `1daea0`).
    /// `1dd9d0 (edx graph; clip)`; `ret 4`: the clip's preload.
    pub const GRAPH_RESOLVE: u32 = points::SIM_GRAPH_RESOLVE.base;
    /// `1cb410 (eax block, ebx 7f; channel, clip, -1, -1, -1, -1) -> al`; `ret 18`.
    pub const CHANNEL_SET: u32 = points::ANIMATION_CHANNEL_SET_FLAGS.base;
    /// `bab40 (object, name, out) -> al`; `ret c`: an object function's value.
    pub const FUNCTION_VALUE: u32 = points::OBJECT_FUNCTION_VALUE.base;
    /// `1c6560 (eax channel; frame)`; `ret 4`.
    pub const CHANNEL_FRAME: u32 = points::ANIMATION_CHANNEL_SET_FRAME.base;
    /// `1c6f60 (ebx channel; weight, mask, count, out)`; `ret 10`.
    pub const CHANNEL_EVALUATE: u32 = points::ANIMATION_CHANNEL_EVALUATE.base;
    /// The CRT's `_CIfmod` (`st(1)` over `st(0)`, both popped).
    pub const FMOD: u32 = points::CRT_FMOD.base;
    /// `109050 (ebx object; mask, count, out)`; `ret c`: the type pose
    /// dispatcher.
    pub const TYPE_POSE: u32 = points::OBJECT_TYPE_POSE.base;
    /// `1d9470 (eax blend, ecx out, ebx count; mask, node)`; `ret 8`.
    pub const BLEND: u32 = points::OBJECT_ANIMATE_NODE_BLEND.base;

    /// The orientation block of an object with none of its own.
    pub const SHARED_ORIENTATIONS: u32 = 0x004d_c2f0;
    /// Holds a pointer to the orientation copied over the root of a
    /// skeleton without nodes.
    pub const DEFAULT_ORIENTATION: u32 = 0x0046_87d8;
    /// The static node mask and its one-time initialisation word.
    pub const MASK: u32 = 0x0055_eeb4;
    pub const MASK_INIT: u32 = 0x0055_eed4;
}

/// A signed half-word, sign-extended as `movsx` does.
pub(crate) fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}
