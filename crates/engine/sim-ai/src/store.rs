//! The AI store, kind 8 (docs/engine/sim-ai/ai-port-plan.md, "The store"): one
//! `Pool` per retail datum array and the fixed blocks, in retail's slot
//! order with retail's salts. Slot counts are the store's [`Limits`]
//! ([`Limits::RETAIL`] holds the arguments of the allocator calls `1c7790`,
//! `1dfae0`, `28d930`, `25c170`, `200930`, `257d00`, `20b930`); the name seeds
//! are the first two bytes of each array's name string, as `data_initialize`
//! ORs them with `0x8000`.

use sim_world::Pool;

use crate::entry::Port;
use crate::limits::Limits;
use crate::records::*;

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

/// Slots of the recorded-animation array (`1fb318`): the one playback `sim_players::screen::Playbacks` fills.
pub const RECORDED_CAPACITY: u32 = 1;

/// Store kind 8: every record and block the AI owns.
pub struct Ai {
    /// The counts the store is built with; the allocators read them.
    pub limits: Limits,
    /// `[0x4f55d0]`.
    pub globals: AiGlobals,
    /// `[0x4f55cc]`: player slots 0 and 1, the guest's block.
    pub player_slots: PlayerSlots,
    /// Player slots 2 and up (`Limits::player_slots` less the guest's two): the store's own. A
    /// crossing mirrors them to their home in guest memory when the hooks mapped one
    /// (`guest::set_more_player_slots_home`), so a lifted caller of `1c8180` reaches them by address;
    /// with none, a crossing leaves them as they are. The section saves them. Slots past the guest's
    /// two are reached through [`Ai::player_slot`].
    pub more_player_slots: Vec<PlayerSlot>,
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
    pub swarm_spawners: Vec<SwarmSpawner>,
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
    /// Each pool's place at the last crossing and the write watch's drain it agrees with the
    /// guest at ([`crate::guest::Ai::refresh_with`]). Not state.
    pub watched: crate::guest::Watched,
    /// The free slots read by a guest handle this crossing ([`crate::slots`]). Not state.
    pub stale: crate::slots::StaleRecords,
}

impl Ai {
    /// The store as the allocators leave it before the init calls, at retail's counts: every
    /// array empty, every block zero.
    pub fn new() -> Self {
        Self::with_limits(Limits::RETAIL)
    }

    /// As [`Ai::new`], each array and the spawner block `limits` long.
    pub fn with_limits(limits: Limits) -> Self {
        Self {
            limits,
            globals: AiGlobals::default(),
            player_slots: PlayerSlots::default(),
            more_player_slots: (GUEST_PLAYER_SLOTS..limits.player_slots as usize).map(|_| PlayerSlot::empty()).collect(),
            actors: Pool::new(limits.actors, name::ACTOR),
            props: Pool::new(limits.props, name::PROP),
            prop_refs: Pool::new(limits.prop_refs, name::PROP),
            tracks: Pool::new(limits.tracks, name::TRACK),
            clumps: Pool::new(limits.clumps, name::CLUMP),
            joints: Pool::new(limits.joints, name::JOINT),
            firing_sets: Pool::new(limits.firing_sets, name::FIRING_SET),
            squads: Pool::new(limits.squads, name::SQUAD),
            squad_groups: Pool::new(limits.squad_groups, name::SQUAD),
            swarms: Pool::new(limits.swarms, name::SWARM),
            swarm_spawners: (0..limits.swarm_spawners).map(|_| SwarmSpawner::default()).collect(),
            flocks: Pool::new(limits.flocks, name::FLOCK),
            command_scripts: Pool::new(limits.command_scripts, name::COMMAND_SCRIPT),
            cs_records: Pool::new(limits.cs_records, name::JOINT),
            cs_context: CsContext::default(),
            vocalisations: Pool::new(limits.vocalisations, name::VOCALISATION),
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
            watched: Default::default(),
            stale: Default::default(),
        }
    }
}

impl Ai {
    /// How many player slots the store holds: the guest's two and the store's own.
    pub fn player_slot_count(&self) -> usize {
        GUEST_PLAYER_SLOTS + self.more_player_slots.len()
    }

    /// Player slot `i`, copied out: 0 and 1 from the guest's block, the rest from the store's own.
    pub fn player_slot(&self, i: usize) -> PlayerSlot {
        match i.checked_sub(GUEST_PLAYER_SLOTS) {
            None => self.player_slots.slot(i),
            Some(k) => self.more_player_slots[k].clone(),
        }
    }

    /// Writes player slot `i` back.
    pub fn set_player_slot(&mut self, i: usize, s: &PlayerSlot) {
        match i.checked_sub(GUEST_PLAYER_SLOTS) {
            None => self.player_slots.set_slot(i, s),
            Some(k) => self.more_player_slots[k] = s.clone(),
        }
    }
}

/// The game's store: [`Limits::GAME`], a player slot for every player.
impl Default for Ai {
    fn default() -> Self {
        Self::with_limits(Limits::default())
    }
}

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c7790, "store::ai_initialize"),
    (0x1c7fa0, "store::ai_globals_initialize"),
    (0x1dfae0, "store::actors_initialize"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[crate::entry::Entry] = &[];

/// `1c7790`: the AI's allocation for a map: every array and block of the store is made (the
/// arrays empty, the blocks zero), then the init calls of each group. The retail allocator's
/// memory is the store's own here, so the array makers (`16b5f0` and the block allocations) are
/// the pools `Ai::with_limits` builds at the store's [`Limits`], and what is left of each call is
/// its init.
pub async fn ai_initialize(cx: &mut crate::cx::AiCx<'_>) {
    *cx.ai = Ai::with_limits(cx.ai.limits);
    ai_globals_initialize(cx);
    actors_initialize(cx);
    crate::swarms::swarms_initialize(cx);
    crate::x::ai::props_initialize(cx).await;
    crate::x::ai::squads_initialize(cx).await;
    // The joint array's first-free word.
    cx.ai.word_4f5768 = -1;
    crate::x::ai::cs_initialize(cx).await;
    crate::x::ai::ai_dialogue_initialize(cx).await;
    crate::flocks::actor_move_initialize(cx);
    crate::x::ai::behaviors_initialize(cx).await;
}

/// `1c7fa0`: the AI globals block is zero, and each player slot holds no player and no near object.
pub fn ai_globals_initialize(cx: &mut crate::cx::AiCx) {
    cx.ai.globals = AiGlobals::default();
    for i in 0..cx.ai.player_slot_count() {
        let mut s = cx.ai.player_slot(i);
        s.set_player(u32::MAX);
        s.set_near_object(u32::MAX);
        s.set_near_timer(0);
        cx.ai.set_player_slot(i, &s);
    }
}

/// `1dfae0`: the actor array, the path references block and the sight cache are made.
pub fn actors_initialize(cx: &mut crate::cx::AiCx) {
    cx.ai.actors = Pool::new(cx.ai.limits.actors, name::ACTOR);
    cx.ai.path_refs = PathRefs::default();
    cx.ai.sight_cache = SightCache::default();
}
