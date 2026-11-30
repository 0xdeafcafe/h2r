//! The local users' mapping to players (docs/rewrites/sim-world/sim-world-design.md, S1):
//! the two leaves every seat reads first, over the players' globals block
//! (`[0x4e8c20]`, the user-to-player array at `+0xc`, `u32::MAX` for an
//! unmapped user). `h2 disasm` of each:
//!
//! | Guest | Retail | Here |
//! |---|---|---|
//! | `0x14de70` (`ecx` user, `eax` result) | `-1` for user `-1`, else `[globals + 0xc + 4 * user]` | [`user_player`] |
//! | `0x14ddc0` (`ecx` user, `al` result) | `0` for user `-1`, else whether that word is not `-1` | [`user_tested`] |
//!
//! Retail indexes without a bound; every caller passes a user of `0..4` or
//! `-1`. Any other user is a named panic here, not a read past the array.

use crate::PlayerGlobals;

/// Retail's "none": no user, and an unmapped user's player.
pub const NONE: u32 = u32::MAX;

/// `0x14de70`: the player local user `user` plays, or [`NONE`].
pub fn user_player(globals: &PlayerGlobals, user: u32) -> u32 {
    if user == NONE {
        return NONE;
    }
    match globals.local_users().get(user as usize) {
        Some(&player) => player,
        None => panic!("user_player: {user} is not one of the four local users"),
    }
}

/// `0x14ddc0`: whether local user `user` is mapped to a player.
pub fn user_tested(globals: &PlayerGlobals, user: u32) -> bool {
    user != NONE && user_player(globals, user) != NONE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn globals(users: [u32; 4]) -> PlayerGlobals {
        let mut g = PlayerGlobals::default();
        g.set_local_users(users);
        g
    }

    #[test]
    fn a_mapped_user_has_its_player() {
        let g = globals([3, NONE, 0, 15]);
        assert_eq!([0, 1, 2, 3].map(|u| user_player(&g, u)), [3, NONE, 0, 15]);
        assert_eq!([0, 1, 2, 3].map(|u| user_tested(&g, u)), [true, false, true, true]);
    }

    #[test]
    fn no_user_has_no_player() {
        let g = globals([0; 4]);
        assert_eq!(user_player(&g, NONE), NONE);
        assert!(!user_tested(&g, NONE));
    }

    #[test]
    #[should_panic(expected = "5 is not one of the four local users")]
    fn a_fifth_user_is_a_named_gap() {
        user_player(&globals([0; 4]), 5);
    }
}
