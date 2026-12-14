//! The guest functions the AI row calls (`sim_ai::x`): one declared callee per address, each
//! reading and writing the stores a callee of the AI can touch. The table is every address a
//! wrapper of `sim-ai/src/x/*.rs` calls, and the functions the behaviour descriptors
//! (`0x46eeb8`, 131 entries) hold at `+0x18`, `+0x1c`, `+0x24..=0x34`, `+0x40`
//! and (actions only) `+0x44` and `+0x48`. Small callbacks run directly on the actor and its layers. A
//! wrapper whose address is not here panics by name in
//! [`crate::sim_tick::Callouts::call`], so a port that adds a callout adds its row here.
//!
//! The sets are the AI, the objects and the random stream: the guest functions of the AI, units,
//! objects, collision, weapons and vehicles read and write them, and the seam moves each
//! ([`super::row`]). A callee that reaches another store (the effects its notices make, the
//! sound its dialogue plays) writes the guest's copy of it, which the next row that names it
//! imports; none is declared until a port needs its result in Rust. Two kinds of callee declare
//! less, since the seam's moves cost more than they do: the level lookups ([`level`]: no store)
//! and the getters ([`getter`]: what they read, nothing written).

use sim_world::{StoreId, StoreSet};

use crate::sim_tick::Callee;

const fn callee(entry: u32, name: &'static str) -> Callee {
    Callee {
        entry,
        name,
        reads: StoreSet::of(&[StoreId::Ai, StoreId::Objects]),
        writes: StoreSet::of(&[StoreId::Ai, StoreId::Objects, StoreId::Rng]),
    }
}

/// A callee that reads the level's structure, the tags or its arguments and no store: the seam moves
/// nothing around it. The collision lookups (a point's leaf and cluster, a cluster's flags, planes
/// and matrix bit, the sphere and segment tests), as `sim_ai::x::call_level` marks them.
const fn level(entry: u32, name: &'static str) -> Callee {
    Callee { entry, name, reads: StoreSet::EMPTY, writes: StoreSet::EMPTY }
}

/// A getter: it reads `reads` and writes no store (its result is a register or a scratch block), so
/// the seam puts `reads` before it and reads nothing back after it. The AI calls these for every
/// actor and every thing it notices: an object's position (`b9dd0`) and type (`badc0`), and an
/// actor's character tag elements (`1e4f90`, `1e51a0`, `1e5240`, pointers into the tag data).
const fn getter(entry: u32, name: &'static str, reads: StoreSet) -> Callee {
    Callee { entry, name, reads, writes: StoreSet::EMPTY }
}

const OBJECTS: StoreSet = StoreSet::of(&[StoreId::Objects]);
const ACTOR: StoreSet = StoreSet::of(&[StoreId::Ai, StoreId::Objects]);

/// The free tree `b8460`: its `bee60` ends the object's effects (`177610`) and deletes its
/// lights (`c3260`) in the guest's arrays, so it writes both beside the AI's three.
const FREE_TREE: Callee = Callee {
    entry: 0x000b8460,
    name: "obj_b8460",
    reads: StoreSet::of(&[StoreId::Ai, StoreId::Objects, StoreId::Effects, StoreId::Lights]),
    writes: StoreSet::of(&[StoreId::Ai, StoreId::Objects, StoreId::Rng, StoreId::Effects, StoreId::Lights]),
};

/// Every callee, in address order.
pub const TABLE: &[Callee] = &[
    callee(0x000a7b30, "obj_a7b30"),
    callee(0x000a7bc0, "obj_a7bc0"),
    callee(0x000b58c0, "obj_b58c0"),
    callee(0x000b7360, "obj_b7360"),
    callee(0x000b7930, "obj_b7930"),
    callee(0x000b7b40, "obj_b7b40"),
    callee(0x000b83b0, "obj_b83b0"),
    FREE_TREE,
    callee(0x000b8540, "obj_b8540"),
    callee(0x000b8d30, "obj_b8d30"),
    callee(0x000b9a90, "obj_b9a90"),
    callee(0x000b9c60, "obj_b9c60"),
    getter(0x000b9dd0, "obj_b9dd0", OBJECTS),
    callee(0x000b9ef0, "obj_b9ef0"),
    callee(0x000b9fc0, "obj_b9fc0"),
    callee(0x000ba160, "obj_ba160"),
    callee(0x000ba1d0, "obj_ba1d0"),
    getter(0x000badc0, "obj_badc0", OBJECTS),
    callee(0x000baeb0, "obj_baeb0"),
    callee(0x000baf40, "obj_baf40"),
    callee(0x000baf80, "obj_baf80"),
    callee(0x000bb050, "obj_bb050"),
    callee(0x000bba80, "obj_bba80"),
    callee(0x000c6de0, "unit_c6de0"),
    callee(0x000c6f80, "unit_c6f80"),
    callee(0x000c8b80, "unit_c8b80"),
    callee(0x000c8f60, "unit_c8f60"),
    callee(0x000cb500, "obj_cb500"),
    callee(0x000cbd50, "unit_cbd50"),
    callee(0x000cbd80, "obj_cbd80"),
    callee(0x000cbf60, "unit_cbf60"),
    callee(0x000cccd0, "unit_cccd0"),
    callee(0x000ccff0, "unit_ccff0"),
    callee(0x000cd0c0, "unit_cd0c0"),
    callee(0x000d0620, "unit_d0620"),
    callee(0x000d0690, "unit_d0690"),
    callee(0x000d5c90, "unit_d5c90"),
    callee(0x000df5f0, "obj_df5f0"),
    callee(0x000dfdb0, "unit_dfdb0"),
    callee(0x000e5280, "unit_e5280"),
    callee(0x000e68c0, "unit_e68c0"),
    callee(0x000e6900, "unit_e6900"),
    callee(0x000f0f90, "veh_f0f90"),
    callee(0x000f1070, "veh_f1070"),
    callee(0x000fa1a0, "math_fa1a0"),
    callee(0x001018b0, "weap_1018b0"),
    callee(0x00101a10, "weap_101a10"),
    callee(0x0010e9f0, "unit_10e9f0"),
    callee(0x0010f5f0, "unit_10f5f0"),
    callee(0x0010f690, "unit_10f690"),
    callee(0x0010f9b0, "unit_10f9b0"),
    callee(0x00110ab0, "unit_110ab0"),
    callee(0x00114b60, "unit_114b60"),
    callee(0x00118e10, "unit_118e10"),
    callee(0x00118e80, "unit_118e80"),
    callee(0x00118f90, "obj_118f90"),
    level(0x0011bed0, "coll_11bed0"),
    level(0x0011bf30, "coll_11bf30"),
    level(0x0011c010, "coll_11c010"),
    level(0x0011c120, "coll_11c120"),
    callee(0x0011df30, "math_11df30"),
    callee(0x0011dfb0, "obj_11dfb0"),
    callee(0x0011e000, "math_11e000"),
    callee(0x0011e130, "math_11e130"),
    level(0x0011e5e0, "coll_11e5e0"),
    level(0x0011ea30, "coll_11ea30"),
    callee(0x0013e270, "cache_13e270"),
    callee(0x0013e2d0, "cache_13e2d0"),
    callee(0x0013e320, "cache_13e320"),
    callee(0x00141590, "math_141590"),
    callee(0x001420f0, "math_1420f0"),
    callee(0x00142570, "obj_142570"),
    callee(0x00142640, "obj_142640"),
    callee(0x00142700, "obj_142700"),
    callee(0x001427f0, "obj_1427f0"),
    callee(0x00142a60, "math_142a60"),
    level(0x0014a280, "coll_14a280"),
    callee(0x0015e020, "game_15e020"),
    callee(0x001697c0, "coll_1697c0"),
    callee(0x0016a040, "coll_16a040"),
    callee(0x001a6d80, "ai_1a6d80"),
    callee(0x001a79e0, "behaviour_1a79e0"),
    callee(0x001a83b0, "behaviour_1a83b0"),
    callee(0x001a9400, "behaviour_1a9400"),
    callee(0x001a94b0, "behaviour_1a94b0"),
    callee(0x001a9660, "behaviour_1a9660"),
    callee(0x001a9760, "behaviour_1a9760"),
    callee(0x001aa0d0, "behaviour_1aa0d0"),
    callee(0x001aa6e0, "behaviour_1aa6e0"),
    callee(0x001aa990, "behaviour_1aa990"),
    callee(0x001aab50, "behaviour_1aab50"),
    callee(0x001ab2c0, "behaviour_1ab2c0"),
    callee(0x001ab300, "behaviour_1ab300"),
    callee(0x001ab380, "behaviour_1ab380"),
    callee(0x001ab4b0, "behaviour_1ab4b0"),
    callee(0x001ab770, "behaviour_1ab770"),
    callee(0x001ab880, "behaviour_1ab880"),
    callee(0x001abcf0, "behaviour_1abcf0"),
    callee(0x001abfa0, "behaviour_1abfa0"),
    callee(0x001ac010, "behaviour_1ac010"),
    callee(0x001ac090, "behaviour_1ac090"),
    callee(0x001ac270, "behaviour_1ac270"),
    callee(0x001ac300, "behaviour_1ac300"),
    callee(0x001ac380, "behaviour_1ac380"),
    callee(0x001ac430, "behaviour_1ac430"),
    callee(0x001acda0, "behaviour_1acda0"),
    callee(0x001acfd0, "behaviour_1acfd0"),
    callee(0x001ad130, "behaviour_1ad130"),
    callee(0x001ad400, "behaviour_1ad400"),
    callee(0x001ad6a0, "behaviour_1ad6a0"),
    callee(0x001ada70, "behaviour_1ada70"),
    callee(0x001aded0, "behaviour_1aded0"),
    callee(0x001adff0, "behaviour_1adff0"),
    callee(0x001aebd0, "behaviour_1aebd0"),
    callee(0x001aec30, "behaviour_1aec30"),
    callee(0x001aefc0, "behaviour_1aefc0"),
    callee(0x001af810, "behaviour_1af810"),
    callee(0x001afb30, "behaviour_1afb30"),
    callee(0x001afcf0, "behaviour_1afcf0"),
    callee(0x001afe50, "behaviour_1afe50"),
    callee(0x001aff10, "behaviour_1aff10"),
    callee(0x001b0020, "behaviour_1b0020"),
    callee(0x001b0110, "behaviour_1b0110"),
    callee(0x001b0710, "ai_1b0710"),
    callee(0x001b09b0, "behaviour_1b09b0"),
    callee(0x001b0ab0, "behaviour_1b0ab0"),
    callee(0x001b0c70, "behaviour_1b0c70"),
    callee(0x001b1eb0, "behaviour_1b1eb0"),
    callee(0x001b1f70, "behaviour_1b1f70"),
    callee(0x001b21f0, "behaviour_1b21f0"),
    callee(0x001b23c0, "behaviour_1b23c0"),
    callee(0x001b2770, "behaviour_1b2770"),
    callee(0x001b2bb0, "behaviour_1b2bb0"),
    callee(0x001b2e00, "behaviour_1b2e00"),
    callee(0x001b2e80, "behaviour_1b2e80"),
    callee(0x001b3360, "behaviour_1b3360"),
    callee(0x001b3380, "behaviour_1b3380"),
    callee(0x001b3540, "behaviour_1b3540"),
    callee(0x001b3600, "behaviour_1b3600"),
    callee(0x001b36e0, "behaviour_1b36e0"),
    callee(0x001b3880, "behaviour_1b3880"),
    callee(0x001b3a80, "behaviour_1b3a80"),
    callee(0x001b3c60, "behaviour_1b3c60"),
    callee(0x001b3e20, "behaviour_1b3e20"),
    callee(0x001b3ee0, "behaviour_1b3ee0"),
    callee(0x001b3fd0, "behaviour_1b3fd0"),
    callee(0x001b4240, "behaviour_1b4240"),
    callee(0x001b4390, "behaviour_1b4390"),
    callee(0x001b4490, "behaviour_1b4490"),
    callee(0x001b4f10, "behaviour_1b4f10"),
    callee(0x001b5700, "behaviour_1b5700"),
    callee(0x001b57c0, "behaviour_1b57c0"),
    callee(0x001b5c00, "behaviour_1b5c00"),
    callee(0x001b5e00, "behaviour_1b5e00"),
    callee(0x001b5f30, "behaviour_1b5f30"),
    callee(0x001b6070, "ai_1b6070"),
    callee(0x001b68b0, "behaviour_1b68b0"),
    callee(0x001b68f0, "behaviour_1b68f0"),
    callee(0x001b6930, "behaviour_1b6930"),
    callee(0x001b6d40, "behaviour_1b6d40"),
    callee(0x001b7650, "behaviour_1b7650"),
    callee(0x001b76d0, "behaviour_1b76d0"),
    callee(0x001b7770, "behaviour_1b7770"),
    callee(0x001b7860, "behaviour_1b7860"),
    callee(0x001b79d0, "behaviour_1b79d0"),
    callee(0x001b7c70, "behaviour_1b7c70"),
    callee(0x001b7cc0, "behaviour_1b7cc0"),
    callee(0x001b8460, "behaviour_1b8460"),
    callee(0x001b8540, "behaviour_1b8540"),
    callee(0x001b85a0, "behaviour_1b85a0"),
    callee(0x001b89d0, "behaviour_1b89d0"),
    callee(0x001b8ae0, "behaviour_1b8ae0"),
    callee(0x001b9190, "obj_1b9190"),
    callee(0x001bb530, "behaviour_1bb530"),
    callee(0x001bc4f0, "behaviour_1bc4f0"),
    callee(0x001bc810, "behaviour_1bc810"),
    callee(0x001bc980, "behaviour_1bc980"),
    callee(0x001bca20, "behaviour_1bca20"),
    callee(0x001bcab0, "behaviour_1bcab0"),
    callee(0x001bcc10, "behaviour_1bcc10"),
    callee(0x001bcc50, "behaviour_1bcc50"),
    callee(0x001bcd00, "behaviour_1bcd00"),
    callee(0x001bce80, "behaviour_1bce80"),
    callee(0x001bcee0, "behaviour_1bcee0"),
    callee(0x001bcfd0, "behaviour_1bcfd0"),
    callee(0x001bd1e0, "behaviour_1bd1e0"),
    callee(0x001bd230, "behaviour_1bd230"),
    callee(0x001bd350, "behaviour_1bd350"),
    callee(0x001bdfd0, "behaviour_1bdfd0"),
    callee(0x001be0b0, "behaviour_1be0b0"),
    callee(0x001be120, "behaviour_1be120"),
    callee(0x001be1e0, "behaviour_1be1e0"),
    callee(0x001be370, "behaviour_1be370"),
    callee(0x001be630, "behaviour_1be630"),
    callee(0x001be840, "behaviour_1be840"),
    callee(0x001be8f0, "behaviour_1be8f0"),
    callee(0x001befd0, "behaviour_1befd0"),
    callee(0x001bf230, "behaviour_1bf230"),
    callee(0x001bf360, "behaviour_1bf360"),
    callee(0x001bf4e0, "behaviour_1bf4e0"),
    callee(0x001bf5c0, "behaviour_1bf5c0"),
    callee(0x001bfb10, "behaviour_1bfb10"),
    callee(0x001bfc30, "behaviour_1bfc30"),
    callee(0x001bff80, "behaviour_1bff80"),
    callee(0x001c0230, "behaviour_1c0230"),
    callee(0x001c0430, "behaviour_1c0430"),
    callee(0x001c0670, "behaviour_1c0670"),
    callee(0x001c0a30, "behaviour_1c0a30"),
    callee(0x001c10f0, "behaviour_1c10f0"),
    callee(0x001c1320, "behaviour_1c1320"),
    callee(0x001c14b0, "behaviour_1c14b0"),
    callee(0x001c15c0, "behaviour_1c15c0"),
    callee(0x001c1730, "behaviour_1c1730"),
    callee(0x001c18f0, "behaviour_1c18f0"),
    callee(0x001c2130, "behaviour_1c2130"),
    callee(0x001c22c0, "behaviour_1c22c0"),
    callee(0x001c3770, "ai_1c3770"),
    callee(0x001caa10, "ai_1caa10"),
    callee(0x001caa40, "ai_1caa40"),
    callee(0x001df950, "ai_1df950"),
    callee(0x001e1150, "ai_1e1150"),
    callee(0x001e1250, "ai_1e1250"),
    callee(0x001e17d0, "ai_1e17d0"),
    callee(0x001e18f0, "ai_1e18f0"),
    callee(0x001e1de0, "ai_1e1de0"),
    callee(0x001e2030, "ai_1e2030"),
    callee(0x001e28b0, "ai_1e28b0"),
    callee(0x001e2990, "ai_1e2990"),
    callee(0x001e3480, "ai_1e3480"),
    callee(0x001e3a00, "ai_1e3a00"),
    callee(0x001e4290, "ai_1e4290"),
    getter(0x001e4f90, "ai_1e4f90", ACTOR),
    getter(0x001e51a0, "ai_1e51a0", ACTOR),
    getter(0x001e5240, "ai_1e5240", ACTOR),
    callee(0x001e5450, "ai_1e5450"),
    callee(0x001eb640, "ai_1eb640"),
    callee(0x001ec570, "ai_1ec570"),
    callee(0x001efb40, "obj_1efb40"),
    callee(0x001f03e0, "ai_1f03e0"),
    callee(0x001f3190, "ai_1f3190"),
    callee(0x001f34b0, "ai_1f34b0"),
    callee(0x001f38c0, "ai_1f38c0"),
    callee(0x001f4280, "ai_1f4280"),
    callee(0x001f4460, "ai_1f4460"),
    callee(0x001f46f0, "ai_1f46f0"),
    callee(0x001f57f0, "ai_1f57f0"),
    callee(0x001f8660, "ai_1f8660"),
    callee(0x001f86a0, "ai_1f86a0"),
    callee(0x001f90f0, "ai_1f90f0"),
    callee(0x001f9240, "ai_1f9240"),
    callee(0x001fa3a0, "coll_1fa3a0"),
    callee(0x001fa6b0, "path_1fa6b0"),
    callee(0x001fa7f0, "ai_1fa7f0"),
    callee(0x001fb7e0, "ai_1fb7e0"),
    callee(0x001fbac0, "ai_1fbac0"),
    callee(0x001fc210, "ai_1fc210"),
    callee(0x001fc2f0, "ai_1fc2f0"),
    callee(0x001fc350, "ai_1fc350"),
    callee(0x001fc7e0, "ai_1fc7e0"),
    callee(0x00200240, "ai_200240"),
    callee(0x00200930, "ai_200930"),
    callee(0x00200b30, "ai_200b30"),
    callee(0x00201a50, "ai_201a50"),
    callee(0x00201c80, "ai_201c80"),
    callee(0x00203360, "ai_203360"),
    callee(0x002036c0, "ai_2036c0"),
    callee(0x00203900, "ai_203900"),
    callee(0x00203cc0, "ai_203cc0"),
    callee(0x00203d70, "ai_203d70"),
    callee(0x00203ed0, "ai_203ed0"),
    callee(0x00203f60, "ai_203f60"),
    callee(0x00203fb0, "ai_203fb0"),
    callee(0x00204390, "ai_204390"),
    callee(0x00204ca0, "ai_204ca0"),
    callee(0x00204d30, "ai_204d30"),
    callee(0x00204ec0, "ai_204ec0"),
    callee(0x00205010, "ai_205010"),
    callee(0x00205320, "ai_205320"),
    callee(0x0020b930, "ai_20b930"),
    callee(0x0020b9b0, "ai_20b9b0"),
    callee(0x0020ba60, "ai_20ba60"),
    callee(0x0020e190, "ai_20e190"),
    callee(0x0020f8b0, "ai_20f8b0"),
    callee(0x0020fb30, "ai_20fb30"),
    callee(0x0020fe20, "ai_20fe20"),
    callee(0x0020ff50, "ai_20ff50"),
    callee(0x00210310, "coll_210310"),
    callee(0x00210420, "path_210420"),
    callee(0x00210770, "path_210770"),
    callee(0x00210a30, "game_210a30"),
    callee(0x00210be0, "path_210be0"),
    callee(0x00211640, "obj_211640"),
    callee(0x002551f0, "behaviour_2551f0"),
    callee(0x00255520, "behaviour_255520"),
    callee(0x00255660, "behaviour_255660"),
    callee(0x00256150, "behaviour_256150"),
    callee(0x002562c0, "behaviour_2562c0"),
    callee(0x00256460, "behaviour_256460"),
    callee(0x002564e0, "behaviour_2564e0"),
    callee(0x00256680, "behaviour_256680"),
    callee(0x00256af0, "behaviour_256af0"),
    callee(0x00256b60, "behaviour_256b60"),
    callee(0x00257010, "behaviour_257010"),
    callee(0x002570f0, "behaviour_2570f0"),
    callee(0x002571e0, "behaviour_2571e0"),
    callee(0x00257cb0, "behaviour_257cb0"),
    callee(0x00257d00, "ai_257d00"),
    callee(0x00258600, "ai_258600"),
    callee(0x00258660, "ai_258660"),
    callee(0x0025a380, "ai_25a380"),
    callee(0x0025b9f0, "ai_25b9f0"),
    callee(0x0025c050, "ai_25c050"),
    callee(0x0025c170, "ai_25c170"),
    callee(0x0025c3a0, "ai_25c3a0"),
    callee(0x0025ccd0, "ai_25ccd0"),
    callee(0x0025d770, "ai_25d770"),
    callee(0x0025d810, "ai_25d810"),
    callee(0x00262890, "ai_262890"),
    callee(0x002628f0, "ai_2628f0"),
    callee(0x00262a30, "ai_262a30"),
    callee(0x00262b40, "ai_262b40"),
    callee(0x00262ba0, "ai_262ba0"),
    callee(0x00263810, "ai_263810"),
    callee(0x00263d30, "ai_263d30"),
    callee(0x00264210, "ai_264210"),
    callee(0x00265d30, "ai_265d30"),
    callee(0x00266640, "ai_266640"),
    callee(0x00267370, "ai_267370"),
    callee(0x00267840, "ai_267840"),
    callee(0x00267a80, "ai_267a80"),
    callee(0x00267c50, "ai_267c50"),
    callee(0x00268510, "ai_268510"),
    callee(0x00268700, "ai_268700"),
    callee(0x00268810, "ai_268810"),
    callee(0x00268840, "ai_268840"),
    callee(0x00268c60, "ai_268c60"),
    callee(0x002694d0, "ai_2694d0"),
    callee(0x00269870, "ai_269870"),
    callee(0x0026a210, "ai_26a210"),
    callee(0x0026ace0, "ai_26ace0"),
    callee(0x0026ae30, "ai_26ae30"),
    callee(0x0026b230, "ai_26b230"),
    callee(0x0026b290, "ai_26b290"),
    callee(0x0026ba40, "ai_26ba40"),
    callee(0x0026ba60, "ai_26ba60"),
    callee(0x0026bf10, "ai_26bf10"),
    callee(0x0026bfa0, "ai_26bfa0"),
    callee(0x0026c120, "ai_26c120"),
    callee(0x0026c240, "ai_26c240"),
    callee(0x0026c2d0, "ai_26c2d0"),
    callee(0x0026c4e0, "path_26c4e0"),
    callee(0x0026c590, "path_26c590"),
    callee(0x0026ccb0, "path_26ccb0"),
    callee(0x0026d0e0, "ai_26d0e0"),
    callee(0x0026d100, "path_26d100"),
    callee(0x0026d290, "ai_26d290"),
    callee(0x0026e4b0, "behaviour_26e4b0"),
    callee(0x0026e600, "behaviour_26e600"),
    callee(0x0026e650, "behaviour_26e650"),
    callee(0x0026e6d0, "behaviour_26e6d0"),
    callee(0x0026e710, "behaviour_26e710"),
    callee(0x0026e750, "behaviour_26e750"),
    callee(0x0026e8a0, "behaviour_26e8a0"),
    callee(0x00272020, "path_272020"),
    callee(0x00272700, "path_272700"),
    callee(0x00272740, "path_272740"),
    callee(0x00272810, "path_272810"),
    callee(0x00272af0, "path_272af0"),
    callee(0x0028dab0, "ai_28dab0"),
    callee(0x0028e090, "ai_28e090"),
    callee(0x0028e2b0, "ai_28e2b0"),
    callee(0x0028e4b0, "ai_28e4b0"),
    callee(0x0028f0e0, "ai_28f0e0"),
    callee(0x0028f290, "ai_28f290"),
    callee(0x0028f8d0, "ai_28f8d0"),
    callee(0x0028fa60, "ai_28fa60"),
    callee(0x002900b0, "ai_2900b0"),
    callee(0x00290250, "ai_290250"),
    callee(0x00290b90, "ai_290b90"),
    callee(0x00290bf0, "ai_290bf0"),
    callee(0x00292f10, "ai_292f10"),
    callee(0x00292f60, "ai_292f60"),
    callee(0x00293130, "ai_293130"),
    callee(0x002938c0, "ai_2938c0"),
    callee(0x00293a20, "ai_293a20"),
    callee(0x00294380, "ai_294380"),
    callee(0x00295e60, "ai_295e60"),
    callee(0x002960e0, "obj_2960e0"),
    callee(0x00296600, "ai_296600"),
    callee(0x00298370, "ai_298370"),
    callee(0x0029d6c0, "ai_29d6c0"),
    callee(0x0029d7b0, "path_29d7b0"),
    callee(0x0029db90, "ai_29db90"),
    callee(0x0029e050, "ai_29e050"),
    callee(0x002c0d60, "path_2c0d60"),
    callee(0x002c1fb0, "path_2c1fb0"),
];

/// The addresses of [`TABLE`], for the lift's list of guest functions the Rust bodies call.
pub const ADDRESSES: &[u32] = &{
    let mut out = [0; TABLE.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = TABLE[i].entry;
        i += 1;
    }
    out
};

#[cfg(test)]
mod tests {
    use super::{ADDRESSES, TABLE};

    #[test]
    fn addresses_are_the_table() {
        let table: Vec<u32> = TABLE.iter().map(|c| c.entry).collect();
        assert_eq!(table, ADDRESSES);
        assert!(table.windows(2).all(|w| w[0] < w[1]), "TABLE is in address order, each once");
    }

    #[test]
    fn the_behaviour_callouts_are_exactly_the_long_descriptor_slots() {
        use std::collections::BTreeSet;

        let Some(path) = lifted::image::xbe_path() else { return };
        let data = std::fs::read(path).unwrap();
        let image = xbe::Xbe::parse(&data).unwrap();
        let word = |address: u32| u32::from_le_bytes(image.bytes_at(address, 4).unwrap().try_into().unwrap());
        let mut slots = BTreeSet::new();
        for i in 0..131 {
            let descriptor = word(0x46eeb8 + i * 4);
            if descriptor == 0 { continue; }
            let kind = word(descriptor) >> 16;
            if kind == 0 { continue; } // A ranking descriptor ends after +0x10.
            for offset in [0x18, 0x1c, 0x24, 0x28, 0x2c, 0x30, 0x34, 0x40, 0x44, 0x48] {
                if kind == 1 && offset > 0x40 { continue; } // Selector count and data.
                let function = word(descriptor + offset);
                if function != 0 { slots.insert(function); }
            }
        }
        // The constant callbacks and the short bodies in sim_ai::behaviour::callbacks.
        for native in [
            0xa5750, 0x24dc50, 0x2dae30, 0x1a8380, 0x1ab3a0, 0x1abd70, 0x1ac360, 0x1ad4a0, 0x1ad590,
            0x1ae350, 0x1b06f0, 0x1b22e0, 0x1b2310, 0x1b2de0, 0x1b4480, 0x1b5790, 0x1b5dd0, 0x1b5fe0,
            0x1b7850, 0x1be020, 0x1be6b0, 0x1be9d0, 0x1bf3d0, 0x1c04c0, 0x1c0b60, 0x1c1520, 0x1c1640,
            0x1c1990, 0x1c2120,
        ] {
            assert!(slots.remove(&native), "missing native callback {native:#x}");
        }
        let declared: BTreeSet<_> = TABLE.iter().filter(|c| c.name.starts_with("behaviour_")).map(|c| c.entry).collect();
        assert_eq!(slots, declared);
        for entry in sim_ai::behaviour::table::ENTRIES {
            assert!(entry.is_replaces_guest());
            assert!(!ADDRESSES.contains(&entry.addr));
        }
    }

    /// Every address a `sim_ai::x` wrapper calls has a row, so no port reaches the row's
    /// named panic at run time.
    #[test]
    fn every_wrapper_has_a_row() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim-ai/src/x");
        let mut missing = Vec::new();
        for file in std::fs::read_dir(&dir).unwrap() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            for at in text.match_indices("cx, 0x").map(|(i, _)| i + 6) {
                let pre = &text[..at - 6];
                if !(pre.ends_with("call(") || pre.ends_with("call_mem(") || pre.ends_with("call_level(")) {
                    continue;
                }
                let hex: String = text[at..].chars().take_while(|c| c.is_ascii_hexdigit() || *c == '_').filter(|c| *c != '_').collect();
                let addr = u32::from_str_radix(&hex, 16).unwrap();
                if !ADDRESSES.contains(&addr) {
                    missing.push(format!("{addr:#x} ({})", path.display()));
                }
            }
        }
        assert!(missing.is_empty(), "wrappers call addresses with no TABLE row: {missing:?}");
    }

    /// A wrapper that calls through `call_level` (a callee that touches no store) has a row that
    /// moves no store, and each getter writes none: the seam puts what it reads before it and
    /// reads nothing back after it.
    #[test]
    fn the_level_lookups_move_no_store_and_the_getters_write_none() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim-ai/src/x");
        let mut level = Vec::new();
        for file in std::fs::read_dir(&dir).unwrap() {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            for (i, _) in text.match_indices("call_level(cx, 0x") {
                let hex: String = text[i + 17..].chars().take_while(|c| c.is_ascii_hexdigit() || *c == '_').filter(|c| *c != '_').collect();
                level.push(u32::from_str_radix(&hex, 16).unwrap());
            }
        }
        assert!(level.contains(&0x11bf30), "perception's cluster lookup is one: {level:x?}");
        for addr in level {
            let row = TABLE.iter().find(|c| c.entry == addr).expect("a row");
            assert!(row.reads.is_empty() && row.writes.is_empty(), "{} moves a store", row.name);
        }
        for addr in [0xb9dd0, 0xbadc0, 0x1e4f90, 0x1e51a0, 0x1e5240] {
            let row = TABLE.iter().find(|c| c.entry == addr).expect("a row");
            assert!(row.writes.is_empty() && !row.reads.is_empty(), "{} is a getter", row.name);
        }
    }
}
