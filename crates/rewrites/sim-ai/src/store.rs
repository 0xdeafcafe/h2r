//! The AI store, kind 8 (docs/rewrites/sim-ai/ai-port-plan.md, "The store"): one
//! `Pool` per retail datum array and the fixed blocks, in retail's slot
//! order with retail's salts. Sizes and slot counts are the arguments of the
//! allocator calls (`1c7790`, `1dfae0`, `28d930`, `25c170`, `200930`,
//! `257d00`, `20b930`, `1fb2f0`); the name seeds are the first two bytes of
//! each array's name string, as `data_initialize` ORs them with `0x8000`.

use sim_world::Pool;

use crate::entry::Port;
use crate::records::*;

/// Slots of the actor array (`1dfb09`: `ebx = 0x100`).
pub const ACTOR_CAPACITY: u32 = 256;
/// Slots of the prop array (`25c198`).
pub const PROP_CAPACITY: u32 = 256;
/// Slots of the prop reference array (`25c1d1`).
pub const PROP_REF_CAPACITY: u32 = 1024;
/// Slots of the track array (`25c20a`).
pub const TRACK_CAPACITY: u32 = 100;
/// Slots of the clump array (`1c786f`: `ebx`; the element is `0x50`).
pub const CLUMP_CAPACITY: u32 = 20;
/// Slots of the joint array (`1c78a8`: `ebx`; the element is `0xbc`).
pub const JOINT_CAPACITY: u32 = 20;
/// Slots of the firing set array (`1c78ea`).
pub const FIRING_SET_CAPACITY: u32 = 15;
/// Slots of the squad array in retail (`200974`); `campaign_squad_pool` raises it.
pub const SQUAD_CAPACITY: u32 = 335;
/// Slots of the squad group array (`2009ad`).
pub const SQUAD_GROUP_CAPACITY: u32 = 100;
/// Slots of the swarm array (`28d959`).
pub const SWARM_CAPACITY: u32 = 32;
/// Spawners in the swarm spawner block (`28d9aa`).
pub const SWARM_SPAWNERS: usize = 5;
/// Slots of the flock array (`1c796e`).
pub const FLOCK_CAPACITY: u32 = 10;
/// Slots of the command script array (`257d28`).
pub const COMMAND_SCRIPT_CAPACITY: u32 = 40;
/// Slots of the command-script record array (`257d61`).
pub const CS_RECORD_CAPACITY: u32 = 10;
/// Slots of the vocalisation array (`20b992`).
pub const VOCALISATION_CAPACITY: u32 = 15;
/// Slots of the recorded-animation array (`1fb318`).
pub const RECORDED_CAPACITY: u32 = 1;

/// Name seeds: the array name's bytes 0 and 1, little-endian.
pub mod name {
    /// "actor".
    pub const ACTOR: u16 = 0x6361;
    /// "pr..": props and prop references.
    pub const PROP: u16 = 0x7270;
    /// "tr..".
    pub const TRACK: u16 = 0x7274;
    /// "clum".
    pub const CLUMP: u16 = 0x6c63;
    /// "jo..": joints and command-script records.
    pub const JOINT: u16 = 0x6f6a;
    /// "dyn.." (`45a6c8`).
    pub const FIRING_SET: u16 = 0x7964;
    /// "sq..": squads and squad groups.
    pub const SQUAD: u16 = 0x7173;
    /// "sw..".
    pub const SWARM: u16 = 0x7773;
    /// "fl..".
    pub const FLOCK: u16 = 0x6c66;
    /// "co..".
    pub const COMMAND_SCRIPT: u16 = 0x6f63;
    /// "vo..".
    pub const VOCALISATION: u16 = 0x6f76;
    /// "re..".
    pub const RECORDED: u16 = 0x7265;
}

/// Store kind 8: every record and block the AI owns.
pub struct Ai {
    /// `[0x4f55d0]`.
    pub globals: AiGlobals,
    /// `[0x4f55cc]`.
    pub player_slots: PlayerSlots,
    /// `[0x4f55f0]`.
    pub actors: Pool<Actor>,
    /// `[0x50241c]`.
    pub props: Pool<Prop>,
    /// `[0x502418]`.
    pub prop_refs: Pool<PropRef>,
    /// `[0x502414]`.
    pub tracks: Pool<Track>,
    /// `[0x502420]`.
    pub clumps: Pool<Clump>,
    /// `[0x502424]`.
    pub joints: Pool<Joint>,
    /// `[0x51eca4]`.
    pub firing_sets: Pool<FiringSet>,
    /// `[0x51e9d8]`.
    pub squads: Pool<Squad>,
    /// `[0x51e9dc]`.
    pub squad_groups: Pool<SquadGroup>,
    /// `[0x5044c8]`.
    pub swarms: Pool<Swarm>,
    /// `[0x5044c4]`.
    pub swarm_spawners: [SwarmSpawner; SWARM_SPAWNERS],
    /// `[0x51ecb4]`.
    pub flocks: Pool<Flock>,
    /// `[0x502408]`.
    pub command_scripts: Pool<CommandScript>,
    /// `[0x502404]`.
    pub cs_records: Pool<CsRecord>,
    /// `0x50240c`, `0x502410`, `0x502428`, `0x50242c`.
    pub cs_context: CsContext,
    /// `[0x4f9398]`.
    pub vocalisations: Pool<Vocalisation>,
    /// `[0x4f939c]`.
    pub dialogue: DialogueGlobals,
    /// `[0x4f93a0]`.
    pub path_refs: PathRefs,
    /// `[0x557c6c]`.
    pub sight_cache: SightCache,
    /// `[0x5044cc]`.
    pub swarm_globals: SwarmGlobals,
    /// `[0x5044d0]`.
    pub flock_globals: FlockGlobals,
    /// `[0x5047f4]`.
    pub script_globals: ScriptGlobals,
    /// `[0x4f5724]`.
    pub recorded: Pool<RecordedAnimation>,
    /// `[0x4f55e0]`: a byte the AI reads (`1e2a90`); not in "The store".
    pub byte_4f55e0: u8,
    /// `[0x4f55e5]`: a byte the AI reads (`1e2a90`); not in "The store".
    pub byte_4f55e5: u8,
    /// `[0x4686c4]`: a `.data` word, -1 as loaded, that actors compare their `+0x3e` with.
    pub word_4686c4: i16,
    /// `[0x46fc80]`: the actor being updated, none between actors.
    pub current_actor: u32,
    /// `[0x4f5768]`: a word `1c7790` sets to -1 after the joint array is made.
    pub word_4f5768: i16,
    /// `0x5044d8` to `0x5047f4`: the flock direction tables `292130` fills in at init.
    pub flock_tables: crate::flocks::FlockTables,
    /// `0x4f55b4` to `0x4f55cc` and `[0x51e9b0]`, `[0x51e9b4]`: the scratch buffers the path search borrows
    /// (`1caae0`, `1cab80`).
    pub scratch: crate::top_tail::ScratchPool,
}

impl Ai {
    /// The store as the allocators leave it before the init calls: every
    /// array empty, every block zero, the squad array at retail's capacity.
    pub fn new() -> Self {
        Self::with_squad_capacity(SQUAD_CAPACITY)
    }

    /// As [`Ai::new`], with the squad array `squads` slots long
    /// (`engine/src/campaign_squad_pool.rs` raises retail's).
    pub fn with_squad_capacity(squads: u32) -> Self {
        Self {
            globals: AiGlobals::default(),
            player_slots: PlayerSlots::default(),
            actors: Pool::new(ACTOR_CAPACITY, name::ACTOR),
            props: Pool::new(PROP_CAPACITY, name::PROP),
            prop_refs: Pool::new(PROP_REF_CAPACITY, name::PROP),
            tracks: Pool::new(TRACK_CAPACITY, name::TRACK),
            clumps: Pool::new(CLUMP_CAPACITY, name::CLUMP),
            joints: Pool::new(JOINT_CAPACITY, name::JOINT),
            firing_sets: Pool::new(FIRING_SET_CAPACITY, name::FIRING_SET),
            squads: Pool::new(squads, name::SQUAD),
            squad_groups: Pool::new(SQUAD_GROUP_CAPACITY, name::SQUAD),
            swarms: Pool::new(SWARM_CAPACITY, name::SWARM),
            swarm_spawners: std::array::from_fn(|_| SwarmSpawner::default()),
            flocks: Pool::new(FLOCK_CAPACITY, name::FLOCK),
            command_scripts: Pool::new(COMMAND_SCRIPT_CAPACITY, name::COMMAND_SCRIPT),
            cs_records: Pool::new(CS_RECORD_CAPACITY, name::JOINT),
            cs_context: CsContext::default(),
            vocalisations: Pool::new(VOCALISATION_CAPACITY, name::VOCALISATION),
            dialogue: DialogueGlobals::default(),
            path_refs: PathRefs::default(),
            sight_cache: SightCache::default(),
            swarm_globals: SwarmGlobals::default(),
            flock_globals: FlockGlobals::default(),
            script_globals: ScriptGlobals::default(),
            recorded: Pool::new(RECORDED_CAPACITY, name::RECORDED),
            byte_4f55e0: 0,
            byte_4f55e5: 0,
            word_4686c4: -1,
            current_actor: u32::MAX,
            word_4f5768: 0,
            flock_tables: Default::default(),
            scratch: Default::default(),
        }
    }
}

impl Default for Ai {
    fn default() -> Self {
        Self::new()
    }
}

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c7790, "store::f1c7790"),
    (0x1c7fa0, "store::f1c7fa0"),
    (0x1dfae0, "store::f1dfae0"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[crate::entry::Entry] = &[];

/// `1c7790`: the AI's allocation for a map: every array and block of the store is made (the
/// arrays empty, the blocks zero), then the init calls of each group. The retail allocator's
/// memory is the store's own here, so the array makers (`16b5f0` and the block allocations) are
/// the pools `Ai::new` builds, and what is left of each call is its init.
pub async fn f1c7790(cx: &mut crate::cx::AiCx<'_>) {
    let squads = cx.ai.squads.capacity();
    *cx.ai = Ai::with_squad_capacity(squads);
    f1c7fa0(cx);
    f1dfae0(cx);
    crate::swarms::f28d930(cx);
    crate::x::ai::f25c170(cx).await;
    crate::x::ai::f200930(cx).await;
    // The joint array's first-free word.
    cx.ai.word_4f5768 = -1;
    crate::x::ai::f257d00(cx).await;
    crate::x::ai::f20b930(cx).await;
    crate::flocks::f292130(cx);
    crate::x::ai::f1a6d80(cx).await;
}

/// `1c7fa0`: the AI globals block is zero, and each player slot holds no player and no near object.
pub fn f1c7fa0(cx: &mut crate::cx::AiCx) {
    cx.ai.globals = AiGlobals::default();
    for i in 0..PLAYER_SLOTS {
        let mut s = cx.ai.player_slots.slot(i);
        s.set_player(u32::MAX);
        s.set_near_object(u32::MAX);
        s.set_near_timer(0);
        cx.ai.player_slots.set_slot(i, &s);
    }
}

/// `1dfae0`: the actor array, the path references block and the sight cache are made.
pub fn f1dfae0(cx: &mut crate::cx::AiCx) {
    cx.ai.actors = Pool::new(ACTOR_CAPACITY, name::ACTOR);
    cx.ai.path_refs = PathRefs::default();
    cx.ai.sight_cache = SightCache::default();
}
