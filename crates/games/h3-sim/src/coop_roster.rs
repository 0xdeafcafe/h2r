//! Halo 3's co-op roster: each seat of a converted campaign level plays the
//! body Halo 3 gives it, and starts with the scenario's co-op profile
//! (docs/games/h3/scenario.md, "Sierra 117 campaign opening").
//!
//! The engine's roster (`game_core::coop_roster`) knows Halo 2's heroes by
//! datum; a converted Halo 3 level is none of them, so this provider
//! answers for it. Seat 0 plays the Chief, seat 1 the Arbiter's player biped
//! and seats 2 and up the Elites (`h3_convert::characters::h3_coop_seat_key`).
//! The biped is the loaded map's tag of that path ([`sim_bridge::tag_names`]);
//! a level whose map holds none of them is not a converted campaign level,
//! and the provider leaves it alone (dispatch is by content,
//! docs/dev/multi-game.md rule 5). The seat's starting profile is the word
//! the converter wrote in the scenario's start of the same index
//! (`h3_convert::scenario::coop_start`), read on every spawn and respawn.

use std::sync::Arc;

use game_core::coop_roster::{RosterProvider, SeatLook};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use h3_convert::scenario::coop_start;

/// How a tag path in a group becomes its datum in the loaded map.
pub type Resolve = fn(&str, [u8; 4]) -> Option<u32>;

/// The Halo 3 provider.
pub struct H3Roster {
    resolve: Resolve,
}

impl H3Roster {
    /// A provider that finds bipeds through `resolve`.
    pub const fn new(resolve: Resolve) -> H3Roster {
        H3Roster { resolve }
    }

    /// The seat's biped datum in the loaded map; `None` when the map holds
    /// no tag at the seat's path.
    fn body(&self, seat: u16) -> Option<u32> {
        let key = h3_convert::characters::h3_coop_seat_key(usize::from(seat));
        (self.resolve)(&key, *b"bipd")
    }
}

impl RosterProvider for H3Roster {
    fn name(&self) -> &'static str {
        "halo3"
    }

    fn seat(&self, _m: &dyn GuestMemory, seat: u16, _hero: u32) -> Option<SeatLook> {
        Some(SeatLook {
            body: Some(self.body(seat)?),
            primary: None,
        })
    }

    fn profile(&self, m: &dyn GuestMemory, seat: u16, _hero: u32) -> Option<i16> {
        // Only a level whose map holds the Halo 3 cast.
        self.body(seat)?;
        start_profile(m, seat)
    }
}

/// The starting profile the scenario's start `seat` binds, when it names a
/// profile the scenario holds.
pub fn start_profile(m: &dyn GuestMemory, seat: u16) -> Option<i16> {
    let scnr = m.u32(points::SCENARIO.base).ok().filter(|&s| s != 0)?;
    let starts = m.i32(scnr.wrapping_add(coop_start::STARTS)).ok()?;
    if i32::from(seat) >= starts {
        return None;
    }
    let first = m.u32(scnr.wrapping_add(coop_start::STARTS + 4)).ok()?;
    let at = first
        .wrapping_add(u32::from(seat) * coop_start::STRIDE)
        .wrapping_add(coop_start::PROFILE as u32);
    let profile = m.u16(at).ok()? as i16;
    let profiles = m.i32(scnr.wrapping_add(coop_start::PROFILES)).ok()?;
    (profile != coop_start::NO_PROFILE && i32::from(profile) >= 0 && i32::from(profile) < profiles)
        .then_some(profile)
}

/// Registers the provider with the engine's roster seam.
pub fn register() {
    game_core::coop_roster::register_provider(Arc::new(H3Roster::new(sim_bridge::tag_names::datum_of)));
}
