//! Player protocol payloads sent via the session's transport.

use sim_world::Handle;

use super::NONE;

/// A game event is broadcast only by the authoritative machine.
pub fn announces_over_network(machine: u8) -> bool {
    machine == 5
}

/// The three player identifiers in a game event's network record lose
/// their salts, while the absent-player sentinel stays the full word.
pub fn announcement_payload(mut event: [u32; 9]) -> [u32; 9] {
    let [_, _, recipient, subject, _, other_subject, ..] = &mut event;
    for player in [recipient, subject, other_subject] {
        if *player != NONE {
            *player &= u32::from(u16::MAX);
        }
    }
    event
}

/// A spectate mark identifies each player by slot on the wire.
pub fn spectate_payload(player: Handle, target: u32) -> [u32; 2] {
    [u32::from(target as u16), u32::from(player.index())]
}
