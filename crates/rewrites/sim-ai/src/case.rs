//! `case!`: one differential case (docs/rewrites/sim-ai/ai-port-plan.md, "Rules for
//! every lane" 8). A case names the function, seeds typed records, gives the
//! arguments and lists the stores to compare. The coordinator's harness
//! scatters the seed, runs the lifted function on the IR interpreter and the
//! port on the same seed, and compares the listed stores and the return.

use sim_world::Rng;

use crate::cx::Objects;
use crate::entry::Args;
use crate::store::Ai;
use crate::tags::AiTags;

/// The typed state a case seeds and the harness compares.
pub struct Fixture {
    pub ai: Ai,
    pub objects: Objects,
    pub rng: Rng,
    /// The tag views the port reads; the harness writes the same data into the guest's tags
    /// (scenario `+0x350`, the structure bsp's blocks, the vehicle definitions) before it runs
    /// the lifted function.
    pub tags: AiTags,
    /// The engine's mode word (`[0x4e6948]+8`), which both sides read: 1 is the campaign.
    pub engine_mode: u32,
    /// Blocks of the guest's memory both sides start from: bytes at a guest address, written after the stores are laid
    /// out. The path request's state, its pathfinding element and its answer block are the guest's own data, so a
    /// case for them seeds them here (at [`RAW_BASE`] and up, or over the image's globals).
    pub raw: Vec<(u32, Vec<u8>)>,
    /// Ranges of `raw` that `Cmp::Raw` leaves out: words retail leaves as the stack held them.
    pub raw_masks: Vec<(u32, u32)>,
}

/// Where a case's own guest blocks start: above the stores the harness lays out, in memory it adds to the image's.
pub const RAW_BASE: u32 = 0x0460_0000;
/// How much memory the harness adds for [`RAW_BASE`] and up.
pub const RAW_BYTES: u32 = 0x0020_0000;

impl Fixture {
    /// An empty store, no objects, the stream at seed 1.
    pub fn new() -> Self {
        Self {
            ai: Ai::new(),
            objects: Objects::default(),
            rng: Rng::new(1),
            tags: AiTags::default(),
            engine_mode: 1,
            raw: Vec::new(),
            raw_masks: Vec::new(),
        }
    }
}

impl Default for Fixture {
    fn default() -> Self {
        Self::new()
    }
}

/// A store a case compares after the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    /// The return value.
    Ret,
    /// Every pointer block the call passes, as the callee left it.
    Mem,
    /// Every block of `Fixture::raw`, as the call left the guest's memory, but for `Fixture::raw_masks`.
    Raw,
    /// The shared random stream: how many draws, and where it ends.
    Rng,
    Objects,
    Globals,
    PlayerSlots,
    Actors,
    Props,
    PropRefs,
    Tracks,
    Clumps,
    Joints,
    FiringSets,
    Squads,
    SquadGroups,
    Swarms,
    SwarmSpawners,
    Flocks,
    CommandScripts,
    CsRecords,
    CsContext,
    Vocalisations,
    Dialogue,
    PathRefs,
    SightCache,
    SwarmGlobals,
    FlockGlobals,
    /// The direction tables `292130` fills in (`Ai::flock_tables`).
    FlockTables,
    ScriptGlobals,
    Recorded,
    /// Every array's valid byte (`Ai::valid_flags`): the map's disposal clears them, the new map sets them.
    Valid,
}

/// One differential case.
pub struct Case {
    pub name: &'static str,
    /// The guest address of the function under test.
    pub addr: u32,
    pub seed: fn(&mut Fixture),
    pub args: Args,
    pub compare: &'static [Cmp],
}

/// `case!(addr, "name", seed: |f| { .. }, args: Args::none(), compare: [Cmp::Ret, Cmp::Actors])`.
///
/// `seed` runs on a [`Fixture`] and must not capture.
#[macro_export]
macro_rules! case {
    ($addr:expr, $name:expr, seed: $seed:expr, args: $args:expr, compare: [$($cmp:expr),* $(,)?]) => {
        $crate::case::Case {
            name: $name,
            addr: $addr,
            seed: $seed,
            args: $args,
            compare: &[$($cmp),*],
        }
    };
}
