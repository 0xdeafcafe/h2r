//! Script-owned roles at the native player trait query (vtable slot
//! `+0x8c`). Every game plays on the script index, so the VM holds each
//! role (`Vm::ext().role_mask`) and the engine has none of its own: a
//! holder gets the answers the host replicates, and a nonholder the
//! native variant and held-object traits.
use std::sync::Arc;

use guest_layout::{GuestMemory, points};

use super::feature::Shared;
use super::runtime::Runtime;
use crate::actor_net::roles::State;
use crate::firefight::guest as ff;

/// The role holders and the exact three trait answers the host replicates.
pub fn network_state(_: &dyn GuestMemory, runtime: &Runtime) -> Option<State> {
    let r = runtime.running().filter(|r| r.authority == Some(true))?;
    let traits = u8::from(r.vm.role_trait(1)?)
        | (u8::from(r.vm.role_trait(2)?) << 1)
        | (u8::from(r.vm.role_trait(3)?) << 2);
    Some(State { prefix: r.record_prefix, mask: r.vm.ext().role_mask, traits })
}

/// Identity of the active script on a guest. A guest can consume the
/// host's state without having the script blob. Every record that runs a
/// script names it by the time the game runs
/// (`super::record::move_onto_script_index`).
fn guest_prefix(m: &dyn GuestMemory) -> Option<[u8; 8]> {
    let block = super::guest::block(m).ok()??;
    let script = variants::ext::Ext::in_effect(&block).script;
    match script.mode {
        variants::ext::Mode::Rules => Some(script.prefix),
        _ => None,
    }
}

pub(super) fn guest_state(m: &dyn GuestMemory, state: Option<State>) -> Option<State> {
    let state = state?;
    (guest_prefix(m)? == state.prefix).then_some(state)
}

/// Trait answers for a current role holder; none for anyone else.
pub(super) fn answer(m: &dyn GuestMemory, state: State, player: u32, trait_id: u32) -> Option<bool> {
    let slot = (player & 0xffff) as u16;
    if !::rules::Limits::RETAIL.has_player(usize::from(slot)) || !(1..=3).contains(&trait_id) {
        return None;
    }
    if state.mask & (1 << slot) == 0 {
        return None;
    }
    if ff::player_datum(m, slot as u8).ok()?? != player {
        return None;
    }
    Some(state.traits & (1 << (trait_id - 1)) != 0)
}

pub fn register(b: &mut hooks::Builder, shared: &Arc<Shared>) {
    // Overriding the base alone misses an objective holder: each engine's
    // own query can return before its fallback to the base.
    for query in [
        &points::ENGINE_TRAIT_QUERY,
        &points::CTF_TRAIT_QUERY,
        &points::ODDBALL_TRAIT_QUERY,
        &points::KING_TRAIT_QUERY,
        &points::JUGGERNAUT_TRAIT_QUERY,
        &points::TERRITORIES_TRAIT_QUERY,
    ] {
        let s = Arc::clone(shared);
        b.raw().before(query, "rules: the role holder's player trait", move |c| {
            let (Some(player), Some(trait_id)) = (c.arg_u32("player"), c.arg_u32("trait")) else {
                return Ok(hooks::Flow::Continue);
            };
            let value = {
                let rt = Arc::clone(c.ctx.runtime());
                let mem = rt.memory();
                let m: &dyn GuestMemory = &*mem;
                let remote = crate::coop_look::view::mode(m)
                    == Some(crate::firefight::runtime::WORLD_DIST_CLIENT);
                let state = if remote {
                    guest_state(m, crate::actor_net::roles::received())
                } else {
                    network_state(m, &s.lock())
                };
                state.and_then(|state| answer(m, state, player, trait_id))
            };
            let Some(value) = value else {
                return Ok(hooks::Flow::Continue);
            };
            c.cpu.eax = (c.cpu.eax & !0xff) | u32::from(value);
            c.ret(8).map(hooks::Flow::Return)
        });
    }
}
