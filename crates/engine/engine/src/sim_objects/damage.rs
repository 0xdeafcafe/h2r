//! The tick's `Damage` and `Kill` events (docs/engine/sim-objects/object-update.md,
//! "Slice 8 body").
//!
//! The object damage update `d5de0` is a typed entry
//! (`sim_objects::damage_update`, `sim_bridge::sim_damage_update`). It applies no
//! damage itself: damage reaches objects through the damage report `d9640`
//! and kills are credited at `15ce70`, whoever calls them (`dbfb0` from the
//! update, projectiles, melee, explosions). So the events are recorded at
//! those two functions' entries ([`damage_report`], [`player_killed`], from
//! `sim_bridge::sim_objects`' observers), which makes them the same events
//! the existing hooks there see.

use ::sim_objects::events::{self, SimEvent};
use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use runtime::Guest;

/// The guest's memory as `guest_layout` reads it.
fn mem(g: &Guest) -> &dyn GuestMemory {
    g
}

/// A tick starts (`GAME_TICK`'s entry): the last tick's events go.
pub fn tick_starts() {
    events::clear();
}

/// The damage report `d9640` is about to apply the report at `report`
/// (`edi`) to `victim` (its stack argument): record the damage and any
/// actor kill.
/// A report the guest could not read records nothing (the guest function
/// faults on it too).
pub fn damage_report(g: &Guest, report: u32, victim: u32) {
    if let Ok(d) = ::sim_objects::damage::damage(mem(g), report, Datum(victim)) {
        events::push(SimEvent::Damage(d));
        // The HUD's damage glow reads a player's hits from here.
        ::sim_objects::recent_hits::record(&d);
        if d.depleting()
            && let Some(kill) = ::sim_objects::damage::actor_killed(mem(g), report, d.victim)
        {
            events::push(kill);
        }
    }
}

/// With the `damage` log at debug: a depleting report names the guest
/// functions that led to it (`esp` at `d9640`'s entry), so a death no
/// gameplay reason explains can be traced to its caller.
pub fn trace_depleting(g: &Guest, esp: u32, report: u32, victim: u32) {
    if !logging::enabled!(target: "damage", logging::Level::DEBUG) {
        return;
    }
    if ::sim_objects::damage::damage(mem(g), report, Datum(victim)).is_ok_and(|d| d.depleting()) {
        logging::debug!(target: "damage", "depleting damage to {victim:#010x}; return addresses on the guest stack: {:x?}", callers(g, esp));
    }
}

/// The words on the guest stack (from `esp`, 256 of them) that read as
/// return addresses: in `.text` and just after a `call rel32` (`e8`). A
/// scan, not a frame walk: a stale word can show, but the chain of
/// callers that reached the damage is there, nearest first.
fn callers(g: &Guest, esp: u32) -> Vec<u32> {
    const TEXT: std::ops::Range<u32> = 0x0001_2000..0x0036_8000;
    (0..256u32)
        .filter_map(|i| g.u32(esp.wrapping_add(4 * i)).ok())
        .filter(|&a| TEXT.contains(&a) && g.u8(a.wrapping_sub(5)).is_ok_and(|b| b == 0xe8))
        .take(16)
        .collect()
}

/// `PLAYER_KILLED` (`15ce70`) is about to credit a kill; `esp` is at its
/// entry: attacker player `[esp+4]`, victim player `[esp+8]`, the packed
/// damage code in `[esp+10]`'s low byte. Record the `Kill` event.
pub fn player_killed(g: &Guest, esp: u32) {
    let arg = |i: u32| g.u32(esp.wrapping_add(4 * (i + 1)));
    let (Ok(attacker), Ok(victim), Ok(code)) = (arg(0), arg(1), arg(3)) else {
        return;
    };
    let kill = ::sim_objects::damage::kill(mem(g), Datum(attacker), Datum(victim), code as u8);
    events::push(SimEvent::Kill(kill));
}

#[cfg(test)]
mod tests;
