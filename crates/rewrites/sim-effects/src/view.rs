//! The two view tests the update's particle systems make, typed
//! (docs/rewrites/sim-effects/effects-parts.md, "The update's leaves"): the camera kind
//! of a local user `0x155760` and whether an event's particle system is for
//! this view `0x17b270`. Both read guest memory only; neither writes.
//!
//! | Function | Reads | Answers |
//! |---|---|---|
//! | `155760` | the director's record `[0x4e8c44 + user * 0x140]`: its camera update `+c`, `+4`; the byte `[0x51ec10]` | 0 first person at rest, 1, 2 or 3 |
//! | `17b270` | the effect's flag byte `+2`, the system's `+10`, `+12`, the players' globals `[0x4e8c20] + 8` | `al` |

use guest_layout::memory::{GuestMemory, MemFault};

use crate::cone::ZERO;

/// The directors: one `0x140`-byte record per local user.
pub const DIRECTORS: u32 = 0x004e_8c44;
const DIRECTOR: u32 = 0x140;
/// The camera updates `155760` names: first person, and the three it
/// answers 1 or 2 for.
pub const FIRST_PERSON: u32 = 0x0023_c110;
pub const KIND_ONE: u32 = 0x0023_cbb0;
pub const KIND_TWO: u32 = 0x0016_c840;
pub const KIND_TWO_GATED: u32 = 0x0023_d090;
/// The byte that makes [`KIND_TWO_GATED`] answer 2.
pub const KIND_TWO_GATE: u32 = 0x0051_ec10;
/// The players' globals pointer: its word `+8` is the local player count.
pub const PLAYERS_GLOBALS: u32 = 0x004e_8c20;

/// `155760 (eax: the user) -> eax`: 0 when the user's camera is first
/// person and its `+4` is 0 (`ucomiss` ordered equal, so -0 too and no
/// NaN), 1 or 2 for the other kinds it names, 3 for any other camera (and
/// for first person with `+4` not 0). The record is indexed with no bound,
/// as retail.
pub fn camera_kind(m: &dyn GuestMemory, user: u32) -> Result<u32, MemFault> {
    let record = DIRECTORS.wrapping_add(user.wrapping_mul(DIRECTOR));
    Ok(match m.u32(record.wrapping_add(0xc))? {
        FIRST_PERSON => {
            let v = f32::from_bits(m.u32(record.wrapping_add(4))?);
            if v == f32::from_bits(m.u32(ZERO)?) { 0 } else { 3 }
        }
        KIND_ONE => 1,
        KIND_TWO => 2,
        KIND_TWO_GATED => {
            if m.u8(KIND_TWO_GATE)? != 0 { 2 } else { 3 }
        }
        _ => 3,
    })
}

/// `17b270 (ecx: the system's entry, edx: the effect, esi: first person)
/// -> al`: whether the event's particle system at `entry` (`0x38` bytes)
/// is made for this view. Its `+10` names a view it is not for: 1 when the
/// effect's flag bit 5 is set, else 2. With one local player its `+12`
/// also asks for first person (1) or not (2), against `first_person`
/// (`155760` answered 0). `flags` is the effect's flag word `+2`.
pub fn wants_system(m: &dyn GuestMemory, flags: u16, entry: u32, first_person: u32) -> Result<bool, MemFault> {
    let not_for = m.u16(entry.wrapping_add(0x10))?;
    let shown = if (flags as u8 >> 5) & 1 != 0 { not_for != 1 } else { not_for != 2 };
    if m.u16(m.u32(PLAYERS_GLOBALS)?.wrapping_add(8))? != 1 {
        return Ok(shown);
    }
    if !shown {
        return Ok(false);
    }
    Ok(match m.u16(entry.wrapping_add(0x12))? {
        2 => first_person == 0,
        1 => first_person == 1,
        _ => true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn director(camera: u32, rest: f32, gate: u8) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(DIRECTORS + DIRECTOR + 0xc, camera).put_u32(DIRECTORS + DIRECTOR + 4, rest.to_bits());
        g.put_u8(KIND_TWO_GATE, gate).put_u32(ZERO, 0);
        g
    }

    #[test]
    fn the_camera_kinds() {
        assert_eq!(camera_kind(&director(FIRST_PERSON, 0.0, 0), 1), Ok(0));
        assert_eq!(camera_kind(&director(FIRST_PERSON, -0.0, 0), 1), Ok(0));
        assert_eq!(camera_kind(&director(FIRST_PERSON, 0.5, 0), 1), Ok(3));
        assert_eq!(camera_kind(&director(FIRST_PERSON, f32::NAN, 0), 1), Ok(3));
        assert_eq!(camera_kind(&director(KIND_ONE, 0.0, 0), 1), Ok(1));
        assert_eq!(camera_kind(&director(KIND_TWO, 0.0, 0), 1), Ok(2));
        assert_eq!(camera_kind(&director(KIND_TWO_GATED, 0.0, 0), 1), Ok(3));
        assert_eq!(camera_kind(&director(KIND_TWO_GATED, 0.0, 1), 1), Ok(2));
        assert_eq!(camera_kind(&director(0x1234, 0.0, 1), 1), Ok(3));
    }

    const ENTRY: u32 = 0x0060_0000;
    const PLAYERS: u32 = 0x0061_0000;

    fn system(not_for: u16, view: u16, players: u16) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u16(ENTRY + 0x10, not_for).put_u16(ENTRY + 0x12, view);
        g.put_u32(PLAYERS_GLOBALS, PLAYERS).put_u16(PLAYERS + 8, players);
        g
    }

    #[test]
    fn a_system_is_for_its_view() {
        // Two players: only `+10` against the flag bit.
        assert_eq!(wants_system(&system(2, 1, 2), 0, ENTRY, 0), Ok(false));
        assert_eq!(wants_system(&system(2, 1, 2), 0x20, ENTRY, 0), Ok(true));
        assert_eq!(wants_system(&system(1, 1, 2), 0x20, ENTRY, 0), Ok(false));
        // One player: `+12` asks for first person or not.
        assert_eq!(wants_system(&system(0, 1, 1), 0, ENTRY, 1), Ok(true));
        assert_eq!(wants_system(&system(0, 1, 1), 0, ENTRY, 0), Ok(false));
        assert_eq!(wants_system(&system(0, 2, 1), 0, ENTRY, 0), Ok(true));
        assert_eq!(wants_system(&system(0, 2, 1), 0, ENTRY, 1), Ok(false));
        assert_eq!(wants_system(&system(0, 7, 1), 0, ENTRY, 9), Ok(true));
        assert_eq!(wants_system(&system(2, 0, 1), 0, ENTRY, 0), Ok(false));
    }
}
