//! An object as the game has it in hands and out of them: how the first
//! person and a body hold a weapon, and everywhere a thing is seen
//! (docs/apps/studio/design/picture.md, "Everywhere it is seen"). Each is
//! read of an open map, so the browser build has it too.

pub(crate) mod fp_pose;
pub(crate) mod held;
pub(crate) mod hold;
pub(crate) mod seen;

use map::{FourCC, TagId};
use tags::object::Context;

use super::tag_raw::{elements, string_at, tag_data, tag_ref};

/// `weap +0x2a8`: the first-person block, 0x10 per player character (the
/// model, `mode`, at `+0`; the animations, `jmad`, at `+8`).
pub(crate) const WEAP_FIRST_PERSON: usize = 0x2a8;
pub(crate) const FIRST_PERSON_SIZE: usize = 0x10;
/// `unit +0x158`, `+0x15c`: the markers a held weapon attaches to.
pub(crate) const UNIT_RIGHT_HAND: usize = 0x158;
/// `matg +0x138`: the player representations, 0xbc each: the
/// first-person hands (`mode`) at `+0`, the unit at `+0xb0`.
const MATG_PLAYERS: usize = 0x138;
const PLAYER_SIZE: usize = 0xbc;
const PLAYER_UNIT: usize = 0xb0;

/// The globals' player representation `character`.
fn player(ctx: &Context, character: usize) -> Option<&[u8]> {
    let globals = ctx
        .catalog
        .tags
        .values()
        .find(|t| t.group == FourCC(*b"matg"))?
        .id;
    let data = tag_data(ctx, globals)?;
    elements(ctx, data, MATG_PLAYERS, PLAYER_SIZE)
        .get(character)
        .copied()
}

/// The weapon `first_person` entry that player representation `character`
/// draws. A multiplayer game's Chief and Elite (representations 2 and 3)
/// take entries 0 and 1, as the engine makes them in game mode 2
/// (`sim_players::seats::first_person::weapon_model_index`); the campaign's
/// representations 0 and 1 are their own entries.
pub(crate) fn weapon_entry(character: usize) -> usize {
    if matches!(character, 2 | 3) { character - 2 } else { character }
}

/// The unit player representation `character` spawns as.
pub(crate) fn player_unit(ctx: &Context, character: usize) -> Option<TagId> {
    tag_ref(player(ctx, character)?, PLAYER_UNIT)
}

/// The first-person hands of player representation `character`.
pub(crate) fn player_hands(ctx: &Context, character: usize) -> Option<TagId> {
    tag_ref(player(ctx, character)?, 0)
}

/// How many player representations the globals have.
pub(crate) fn player_count(ctx: &Context) -> usize {
    (0..)
        .take_while(|&i| player(ctx, i).is_some())
        .count()
}
