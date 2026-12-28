//! The AI's counts (docs/engine/sim-rewrite.md, section 1 "Headroom";
//! docs/engine/sim-ai/ai-port-plan.md, "Fixed counts"): every array and table size retail
//! writes as an immediate, as one value the store is built with. [`Limits::RETAIL`] holds
//! retail's numbers and is what the differentials prove; a larger value is a parameter, not new
//! code.
//!
//! The ported allocators (`1c7790`, `1dfae0`, `25c170`, `28d930`) size their pools from
//! [`crate::Ai::limits`]. The retail allocators `200930` (squads) and `257d00` (command scripts)
//! are hooked in their `x::ai` wrappers ([`after_retail_allocation`]). A count a retail function
//! repeats as a constant (the port plan's list) holds only at its retail value until that
//! function is ported to read the field.

use pool_sizes::Pool;

use crate::store::Ai;

/// Every count retail fixes in the AI. Each field names the immediate retail writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Actor slots (`1dfb09`: `ebx = 0x100`).
    pub actors: u32,
    /// Prop slots (`25c198`).
    pub props: u32,
    /// Prop reference slots (`25c1d1`).
    pub prop_refs: u32,
    /// Track slots (`25c20a`).
    pub tracks: u32,
    /// Clump slots (`1c786f`).
    pub clumps: u32,
    /// Joint slots (`1c78a8`).
    pub joints: u32,
    /// Dynamic firing point set slots (`1c78ea`).
    pub firing_sets: u32,
    /// Squad slots (`200974`: `ebx = 0x14f`); `engine::ai_pools` makes the guest's at this count, or at a reservation's.
    pub squads: u32,
    /// Squad group slots (`2009ad`).
    pub squad_groups: u32,
    /// Swarm slots (`28d959`).
    pub swarms: u32,
    /// Swarm spawners in their block (`28d9aa`: `ecx = 5`, the block `0x190` bytes).
    pub swarm_spawners: u32,
    /// Flock slots (`1c796e`).
    pub flocks: u32,
    /// Command script slots (`257d28`).
    pub command_scripts: u32,
    /// Joint command script slots (`257d61`).
    pub cs_records: u32,
    /// Vocalisation slots (`20b992`).
    pub vocalisations: u32,
    /// Elements of the sweep's list (`1c8700`: `cmp dx, 0x100`, twice).
    pub tidy_items: usize,
    /// Pair timers the table holds (`1df70b`: `cmp bp, 8`; `sim_game::timers::MAX_TIMERS` is the
    /// guest table's size).
    pub pair_timers: usize,
    /// Player slots (`1c77f9` makes a block of `0x38`, two slots of `0x1c`; `1c80f0`'s `mov edi, 2`;
    /// `1c8150` and `1c8180`, `cmp eax, 2`). The first two are the guest's block
    /// ([`crate::records::GUEST_PLAYER_SLOTS`]), the rest the store's own ([`Ai::more_player_slots`]);
    /// a count under two is two.
    pub player_slots: u32,
    /// Actors whose perception is refreshed each tick (`1e2f50` picks the slice; `selected` marks it and
    /// `262ba0`, `targeting/refresh.rs`, reads the mark). Retail rotates five from the cursor, so with many actors
    /// one sees a new or moved target late; `u32::MAX` selects every live actor each tick.
    pub perception_per_tick: u32,
    /// Nodes of the route search's block (`2c3680`: `cmp word [block+0x2a], 0x40`); at most `i16::MAX`.
    pub path_nodes: usize,
    /// Slots of the search's open list (`2c3680`: `cmp word [block+0xd2c], 0x40`); at most `i16::MAX`.
    pub path_open: usize,
    /// Waypoints the smoothing (`2c2060`: `cmp bx, 4`) and the route search (`2c41b0`: `cmp word [a6], 4`)
    /// make. The path request's answer block holds 4 (`path::head::ANSWER_WAYPOINTS`).
    pub path_waypoints: usize,
    /// World units from the request's start within which the smoothing makes waypoints (`2c2060`:
    /// `[0x45e17c]`, `400.0`, the square).
    pub path_reach: u32,
    /// Records of the path state (`state + 0xb0`, `0x44` bytes each), and slots of its open list: the sector-graph
    /// search (`2715a0`, `271630`) refuses a record past them (`271630`: `cmp word [state+0xae], 0x400`; `271fd0` and
    /// the loop's own push: `cmp word [state+0x110b0], 0x400`). Past retail's `0x400` the records, the open list and
    /// the sector hash are Rust-owned ([`crate::path::state`]); at most `0xffff`, as the header's best word (`+0x90`)
    /// holds the index.
    pub path_records: usize,
    /// The integer cost (ten times the distance walked, plus ten times the distance to the goal) at or past which the
    /// sector-graph search drops a record (`2713f0`, `271630`: `cmp eax, 0x7fff`). Retail keeps the cost in a signed
    /// word (a record's `+0x3c`, the open list's key), so `0x7fff` is about 3000 world units; past it the state is
    /// Rust-owned, as for `path_records`.
    pub path_cost: i32,
}

impl Limits {
    /// Retail's counts.
    pub const RETAIL: Self = Self {
        actors: 256,
        props: 256,
        prop_refs: 1024,
        tracks: 100,
        clumps: 20,
        joints: 20,
        firing_sets: 15,
        squads: 335,
        squad_groups: 100,
        swarms: 32,
        swarm_spawners: 5,
        flocks: 10,
        command_scripts: 40,
        cs_records: 10,
        vocalisations: 15,
        tidy_items: 256,
        pair_timers: 8,
        player_slots: 2,
        perception_per_tick: 5,
        path_nodes: 64,
        path_open: 64,
        path_waypoints: 4,
        path_reach: 20,
        path_records: 0x400,
        path_cost: 0x7fff,
    };

    /// The game's counts: retail's, and a player slot for each slot of the players array
    /// (`sim_players::PLAYER_CAPACITY`, the co-op player limit), so the AI notices, tracks and keeps
    /// near-object state for every player, and every live actor's perception is refreshed each tick. A game of one or two players fills slots 0 and 1 as
    /// retail does and leaves the rest empty.
    /// The route search is raised where only Rust holds the result: its nodes and open list are a
    /// Rust value per segment (`path::block::Search`), so they are 512 each. The waypoints stay 4: the
    /// path request's answer block in the guest holds 4. The reach stays 20: it shapes where the 4 land,
    /// and `270d90` cuts the legs at 40 units before the smoothing sees them. The path state's records and cost stay
    /// retail's: every reader of the state is a Rust port (`path::state`), but a search past them is proven only by
    /// unit tests, not by the differentials or a play test, and the guest block is what the lifted `272020` and
    /// `272810` read through the pointers the ports pass.
    pub const GAME: Self = Self {
        player_slots: sim_players::PLAYER_CAPACITY,
        perception_per_tick: u32::MAX,
        path_nodes: 512,
        path_open: 512,
        ..Self::RETAIL
    };

    /// The larger pools (docs/engine/sim-ai/ai-pools.md): [`Self::GAME`] at the table of sizes'
    /// present counts (`pool_sizes::TABLE`). `engine::ai_pools` makes the guest's arrays at these
    /// counts unless the game runs at the original's (`H2_POOLS=original`); the store takes them on
    /// import. The clumps, joints, firing sets, swarm spawners and joint command scripts are not in
    /// the table and stay retail's.
    pub const WIDE: Self = Self {
        actors: Pool::Actors.here(),
        props: Pool::Props.here(),
        prop_refs: Pool::PropRefs.here(),
        tracks: Pool::Tracks.here(),
        squads: Pool::Squads.here(),
        squad_groups: Pool::SquadGroups.here(),
        swarms: Pool::Swarms.here(),
        flocks: Pool::Flocks.here(),
        command_scripts: Pool::CommandScripts.here(),
        vocalisations: Pool::Vocalisations.here(),
        ..Self::GAME
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::GAME
    }
}

/// The arrays a hooked retail allocator makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetailAllocator {
    /// `200930`: squads and squad groups.
    Squads,
    /// `257d00`: command scripts and joint command scripts.
    CommandScripts,
}

/// The hook after a retail allocator: the arrays it made (imported from the guest by the callout)
/// take the store's [`Limits`]. Under [`Limits::RETAIL`] the guest's counts are the limits and
/// nothing changes. A guest array smaller than its limit is a named gap: the guest copy is what
/// the scatter writes into, so a pool longer than it is never made. A larger guest array (the
/// campaign squad pool's reservation) is kept, and the limit takes its count.
pub fn after_retail_allocation(ai: &mut Ai, which: RetailAllocator) {
    fn fit<T>(pool: &sim_world::Pool<T>, limit: &mut u32, what: &'static str, at: u32) {
        let made = pool.capacity();
        if made < *limit {
            logging::gap!((), "sim-ai gap: the retail allocator made {made} {what}, the AI limits ask {} ({at:#x})", *limit);
        }
        *limit = made;
    }
    match which {
        RetailAllocator::Squads => {
            fit(&ai.squads, &mut ai.limits.squads, "squads", 0x200974);
            fit(&ai.squad_groups, &mut ai.limits.squad_groups, "squad groups", 0x2009ad);
        }
        RetailAllocator::CommandScripts => {
            fit(&ai.command_scripts, &mut ai.limits.command_scripts, "command scripts", 0x257d28);
            fit(&ai.cs_records, &mut ai.limits.cs_records, "joint command scripts", 0x257d61);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_original_column_is_retails() {
        let (r, w) = (Limits::RETAIL, Limits::WIDE);
        let row = [
            (Pool::Actors, r.actors, w.actors),
            (Pool::Props, r.props, w.props),
            (Pool::PropRefs, r.prop_refs, w.prop_refs),
            (Pool::Tracks, r.tracks, w.tracks),
            (Pool::Squads, r.squads, w.squads),
            (Pool::SquadGroups, r.squad_groups, w.squad_groups),
            (Pool::Swarms, r.swarms, w.swarms),
            (Pool::Flocks, r.flocks, w.flocks),
            (Pool::CommandScripts, r.command_scripts, w.command_scripts),
            (Pool::Vocalisations, r.vocalisations, w.vocalisations),
        ];
        for (pool, retail, wide) in row {
            assert_eq!((pool.original(), pool.here()), (retail, wide), "{}", pool.row().name);
        }
    }

    #[test]
    fn the_store_is_built_with_its_limits() {
        let ai = Ai::new();
        assert_eq!(ai.limits, Limits::RETAIL);
        assert_eq!(ai.actors.capacity(), 256);
        assert_eq!(ai.squads.capacity(), 335);
        assert_eq!(ai.swarm_spawners.len(), 5);
        let more = Ai::with_limits(Limits { actors: 512, swarm_spawners: 8, ..Limits::RETAIL });
        assert_eq!(more.actors.capacity(), 512);
        assert_eq!(more.swarm_spawners.len(), 8);
        assert_eq!(more.props.capacity(), 256);
    }

    #[test]
    fn the_store_has_a_player_slot_for_each_player_of_the_limits() {
        assert_eq!(Ai::new().player_slot_count(), 2);
        assert!(Ai::new().more_player_slots.is_empty());
        assert_eq!(Limits::default().player_slots, 16);
        assert_eq!(Ai::default().player_slot_count(), 16);
        let four = Ai::with_limits(Limits { player_slots: 4, ..Limits::RETAIL });
        assert_eq!(four.player_slot_count(), 4);
        // The store's own slots start as the allocator's init leaves the guest's: no player, nothing near.
        for i in 2..4 {
            let s = four.player_slot(i);
            assert_eq!((s.player(), s.near_object(), s.near_timer()), (u32::MAX, u32::MAX, 0));
        }
        // Fewer than the guest's two is two.
        assert_eq!(Ai::with_limits(Limits { player_slots: 1, ..Limits::RETAIL }).player_slot_count(), 2);
    }

    #[test]
    fn a_retail_allocation_at_the_retail_limits_changes_nothing() {
        let mut ai = Ai::new();
        after_retail_allocation(&mut ai, RetailAllocator::Squads);
        after_retail_allocation(&mut ai, RetailAllocator::CommandScripts);
        assert_eq!(ai.limits, Limits::RETAIL);
    }

    #[test]
    fn retail_refreshes_five_actors_a_tick_and_the_game_every_one() {
        assert_eq!(Limits::RETAIL.perception_per_tick, 5);
        assert_eq!(Limits::GAME.perception_per_tick, u32::MAX);
        assert_eq!(Limits::default(), Limits::GAME);
    }

    #[test]
    fn a_larger_guest_array_sets_the_limit() {
        let mut ai = Ai::with_limits(Limits { squads: 386, ..Limits::RETAIL });
        ai.limits.squads = 335;
        after_retail_allocation(&mut ai, RetailAllocator::Squads);
        assert_eq!(ai.limits.squads, 386);
    }
}
