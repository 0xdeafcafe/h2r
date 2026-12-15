//! The object pool's sizes and the collector's thresholds
//! (docs/engine/sim-objects/object-update.md, "Object limits").
//!
//! Retail sizes the objects array and the object body heap in `b67c0`
//! (`objects_initialize`) and repeats what follows from those sizes as
//! immediates in the collector `bf380` and its gate `bf1c0`. Each
//! threshold is a fixed share of a size: a twentieth, a tenth or a
//! fortieth, rounded down. [`ObjectLimits::scaled`] derives all of them
//! from the two sizes, and [`ObjectLimits::RETAIL`] is `scaled(0x800,
//! 0x100000)`, which gives retail's immediates exactly. The kernels in
//! `crate::object_callouts` read [`LIMITS`]; a larger pool is a value, not
//! new code.

/// The object pool's sizes and the collector's thresholds. Every
/// threshold counts free room: heap bytes not yet handed out, or object
/// slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjectLimits {
    /// Object slots: the objects array's maximum count (`b67c0`: `mov eax,
    /// 0x800` at `0xb67e1`, the array named at `0x45322c`, stored at
    /// `[0x4e0300]`).
    pub slots: u32,
    /// Object body heap bytes (`b67c0`: `mov eax, 0x100000` at `0xb67f5`,
    /// the heap's state at `[0x4de2ec]`).
    pub heap_bytes: u32,
    /// `bf380` picks mode 3 when the heap's free bytes are at most this
    /// (`cmp ecx, 0xcccc` at `0xbf3de`, `jle`): a twentieth of the heap.
    pub collect_heap_free: u32,
    /// `bf380` picks mode 3 when at most this many slots are free (`mov
    /// edx, 0x800` at `0xbf3ee`, `sub edx, [objects+3c]`, `cmp edx, 0x66`
    /// at `0xbf3f5`, `jle`): a twentieth of the slots.
    pub collect_slots_free: u32,
    /// `bf1c0` in mode 3 answers another pass while the heap's free bytes
    /// are below this (`cmp ecx, 0x19999` at `0xbf1fa`, `jl`): a tenth of
    /// the heap.
    pub pass_heap_free: u32,
    /// `bf1c0` in mode 3 answers another pass while fewer slots than this
    /// lie above the high water (`[objects+20] - [objects+38]`, `cmp edx,
    /// 0xcc` at `0xbf203`, `jl`): a tenth of the slots.
    pub pass_slots_free: u32,
    /// `bf1c0` in mode 3 sets the done byte, which lets the gated passes
    /// run, while the heap's free bytes are below this (`cmp ecx, 0x6666`
    /// at `0xbf211`, `jl`): a fortieth of the heap.
    pub gated_heap_free: u32,
    /// The same for slots above the high water (`cmp edx, 0x33` at
    /// `0xbf219`, `jl`): a fortieth of the slots.
    pub gated_slots_free: u32,
}

impl ObjectLimits {
    /// Retail's pool: 2,048 slots and a 1 MiB body heap, and the
    /// thresholds `bf380` and `bf1c0` hold as immediates.
    pub const RETAIL: Self = Self::scaled(0x800, 0x10_0000);

    /// A pool of `slots` objects and `heap_bytes` of bodies, each
    /// threshold the share of it retail's is. A handle's slot is a signed
    /// 16-bit index, so `slots` may not pass `0x7fff`.
    pub const fn scaled(slots: u32, heap_bytes: u32) -> Self {
        Self {
            slots,
            heap_bytes,
            collect_heap_free: heap_bytes / 20,
            collect_slots_free: slots / 20,
            pass_heap_free: heap_bytes / 10,
            pass_slots_free: slots / 10,
            gated_heap_free: heap_bytes / 40,
            gated_slots_free: slots / 40,
        }
    }
}

impl Default for ObjectLimits {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// The limits the kernels run with.
pub const LIMITS: ObjectLimits = ObjectLimits::RETAIL;

/// The physics component array's size
/// (docs/engine/sim-havok/havok-runtime.md, "The component pool").
/// Retail makes it in `1cec30` at `0x200` components of `0xa0` bytes (`mov
/// ebx, 0x200` at `0x1cec5b`), from the system allocator `[0x468758]`
/// outside the game-state block; every reader takes the count from the
/// array's header. [`crate::physics_components::initialize`] makes it at
/// [`PhysicsLimits::components`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PhysicsLimits {
    /// Physics components: the array's maximum count, stored at
    /// `[0x51e9b8]`.
    pub components: u32,
}

impl PhysicsLimits {
    /// Retail's 512 components.
    pub const RETAIL: Self = Self::scaled(0x200);

    /// The most components an array may hold: a component's index is the
    /// low word of a datum handle (property `0x2001`, object `+0xb4`), a
    /// signed 16-bit index as the object pool's is.
    pub const MAX_COMPONENTS: u32 = 0x7fff;

    /// An array of `components`.
    pub const fn scaled(components: u32) -> Self {
        Self { components }
    }

    /// Whether the count is one the array may hold: at least 1, at most
    /// [`Self::MAX_COMPONENTS`].
    pub const fn fits(&self) -> bool {
        self.components != 0 && self.components <= Self::MAX_COMPONENTS
    }
}

impl Default for PhysicsLimits {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// The physics limits the game runs with: retail's.
pub const PHYSICS_LIMITS: PhysicsLimits = PhysicsLimits::RETAIL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_is_the_immediates_of_b67c0_bf380_and_bf1c0() {
        let r = ObjectLimits::RETAIL;
        assert_eq!((r.slots, r.heap_bytes), (0x800, 0x10_0000));
        assert_eq!((r.collect_heap_free, r.collect_slots_free), (0xcccc, 0x66));
        assert_eq!((r.pass_heap_free, r.pass_slots_free), (0x1_9999, 0xcc));
        assert_eq!((r.gated_heap_free, r.gated_slots_free), (0x6666, 0x33));
        assert_eq!(LIMITS, ObjectLimits::RETAIL);
        assert_eq!(ObjectLimits::default(), ObjectLimits::RETAIL);
    }

    #[test]
    fn a_raised_pool_scales_every_threshold() {
        let r = ObjectLimits::scaled(0x1000, 0x20_0000);
        assert_eq!((r.slots, r.heap_bytes), (4096, 2 << 20));
        assert_eq!((r.collect_heap_free, r.collect_slots_free), (0x1_9999, 0xcc));
        assert_eq!((r.pass_heap_free, r.pass_slots_free), (0x3_3333, 0x199));
        assert_eq!((r.gated_heap_free, r.gated_slots_free), (0xcccc, 0x66));
    }

    #[test]
    fn physics_retail_is_the_immediate_of_1cec30() {
        assert_eq!(PhysicsLimits::RETAIL.components, 0x200);
        assert_eq!(PHYSICS_LIMITS, PhysicsLimits::RETAIL);
        assert_eq!(PhysicsLimits::default(), PhysicsLimits::RETAIL);
        assert!(PhysicsLimits::RETAIL.fits());
        assert!(PhysicsLimits::scaled(0x800).fits());
        assert!(PhysicsLimits::scaled(PhysicsLimits::MAX_COMPONENTS).fits());
        assert!(!PhysicsLimits::scaled(0x8000).fits());
        assert!(!PhysicsLimits::scaled(0).fits());
    }
}
