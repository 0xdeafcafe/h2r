//! The AI's counts (docs/rewrites/sim-rewrite.md, section 1 "Headroom";
//! docs/rewrites/sim-ai/ai-port-plan.md, "Fixed counts"): every array and table size retail
//! writes as an immediate, as one value the store is built with. [`Limits::RETAIL`] holds
//! retail's numbers and is what the differentials prove; a larger value is a parameter, not new
//! code.
//!
//! The ported allocators (`1c7790`, `1dfae0`, `25c170`, `28d930`) size their pools from
//! [`crate::Ai::limits`]. The retail allocators `200930` (squads) and `257d00` (command scripts)
//! are hooked in their `x::ai` wrappers ([`after_retail_allocation`]). A count a retail function
//! repeats as a constant (the port plan's list) holds only at its retail value until that
//! function is ported to read the field.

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
    /// Squad slots (`200974`: `ebx = 0x14f`); `engine/src/campaign_squad_pool.rs` raises the guest's.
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
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::RETAIL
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
    fn a_retail_allocation_at_the_retail_limits_changes_nothing() {
        let mut ai = Ai::new();
        after_retail_allocation(&mut ai, RetailAllocator::Squads);
        after_retail_allocation(&mut ai, RetailAllocator::CommandScripts);
        assert_eq!(ai.limits, Limits::RETAIL);
    }

    #[test]
    fn a_larger_guest_array_sets_the_limit() {
        let mut ai = Ai::with_limits(Limits { squads: 386, ..Limits::RETAIL });
        ai.limits.squads = 335;
        after_retail_allocation(&mut ai, RetailAllocator::Squads);
        assert_eq!(ai.limits.squads, 386);
    }
}
