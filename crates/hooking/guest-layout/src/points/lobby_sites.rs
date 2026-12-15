//! Interior sites the Live lobby features hook: the Quick Options
//! formatter's page selector ([`super::MATCH_QUICK_OPTIONS_ENGINE`],
//! docs/engine/native-render/ui/native-menus-overlay.md) and the Friends row's player
//! cell bind ([`FRIEND_CELL_BIND`], docs/live/live-server/api/live-api-social.md)
//! and the main menu's Split Screen sign-out prompt. Each
//! must be an entry of the generated image, as the render sites are
//! ([`super::scene_effects`]), so both image tiers expose them.
use super::{Point, Sig};

/// The call to `0x22f042` that binds the Friends row's player cell, in
/// the row update `0x2b2ed4`: EAX the 0x74-byte cell (its 16-byte profile
/// block at `+0x48`, flag 2 set), `[EBP+0x7c]` the row.
pub const FRIEND_CELL_BIND: Point =
    Point::new("FRIEND_CELL_BIND", 0x002b_37ee, Sig::Site, "docs/live/live-server/api/live-api-social.md");

/// The Split Screen row's `test al,al` after the Live sign-in query.
/// The call returns at 0x230a1f, then `xor edx,edx` and `inc edx` fall through here.
pub const SPLIT_SCREEN_SIGN_OUT: Point = Point::new(
    "SPLIT_SCREEN_SIGN_OUT",
    0x0023_0a22,
    Sig::Site,
    "docs/extensions/game/party-lobby.md",
);

/// Every site above, each once.
pub fn instruction_entries() -> impl Iterator<Item = u32> {
    [
        super::MATCH_QUICK_OPTIONS_ENGINE.base,
        FRIEND_CELL_BIND.base,
        SPLIT_SCREEN_SIGN_OUT.base,
    ]
    .into_iter()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sites_are_entries_no_other_list_has() {
        let all: Vec<u32> = super::instruction_entries().collect();
        assert_eq!(all, [0x0025_094e, 0x002b_37ee, 0x0023_0a22]);
        let others: Vec<u32> = super::super::render_aspect::instruction_entries()
            .chain(super::super::scene_effects::instruction_entries())
            .chain(super::super::game_types::instruction_entries())
            .chain(super::super::skull_gates::instruction_entries())
            .chain(super::super::ai_gates::instruction_entries())
            .chain(super::super::cache_wait::instruction_entries())
            .collect();
        assert!(all.iter().all(|e| !others.contains(e)));
    }
}
