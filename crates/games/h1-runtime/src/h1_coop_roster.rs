//! Halo 1 co-op roster: every seat of a converted Halo 1 level is the
//! cyborg, in a colour of its own (docs/live/coop/live-coop.md, "Halo 1").
//!
//! The engine's co-op roster knows the Halo 2 campaign's heroes by datum
//! (`game_core::coop_roster::RETAIL`); a converted level is none of them,
//! so the seat's look comes from this provider, which the shared hook plan
//! registers with the seam (`Halo1::before_layout`). The body stays the
//! level's own hero, the cyborg, so no unit datum is written; the seat's
//! primary armour colour is.

use std::sync::Arc;

use game_core::coop_roster::{RosterProvider, SeatLook};
use guest_layout::memory::GuestMemory;

/// Primary colour indices (the globals' profile colour block) seats 1 and
/// up take in turn: red, green, orange, cobalt, cyan, violet, gold, pink,
/// olive, teal, purple, crimson, brown, tan, blue. All different, and one
/// per seat a co-op session holds (15 past the first).
pub const SEAT_COLOURS: [u8; 15] = [2, 6, 3, 10, 8, 12, 4, 14, 5, 9, 13, 15, 16, 17, 11];

/// The primary colour of `seat`; seat 0 keeps its player's own.
pub fn colour_of(seat: u16) -> Option<u8> {
    let i = usize::from(seat.checked_sub(1)?);
    Some(SEAT_COLOURS[i % SEAT_COLOURS.len()])
}

/// The Halo 1 provider.
pub struct H1Roster;

impl RosterProvider for H1Roster {
    fn name(&self) -> &'static str {
        "halo1"
    }

    fn seat(&self, m: &dyn GuestMemory, seat: u16, _hero: u32) -> Option<SeatLook> {
        crate::h1_passengers::converted_level(m).then(|| SeatLook {
            body: None,
            primary: colour_of(seat),
        })
    }
}

/// Registers the provider with the engine's roster seam.
pub fn register() {
    game_core::coop_roster::register_provider(Arc::new(H1Roster));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_seat_past_the_first_has_its_own_colour() {
        assert_eq!(colour_of(0), None);
        let mut seen = std::collections::BTreeSet::new();
        for seat in 1..=15u16 {
            assert!(seen.insert(colour_of(seat).unwrap()), "seat {seat}");
        }
    }
}
