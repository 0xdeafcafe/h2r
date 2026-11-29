//! `AiTags`: the scenario's AI data as typed views, built at map load and
//! declared as `sim-objects/src/defs.rs` declares object tags: characters,
//! styles, dialogue tags, the scenario's squads, zones, firing positions,
//! orders, point sets and flocks (docs/engine/ai-port-plan.md, "The store").
//! Static: nothing in it changes during a tick. A lane adds the views it reads.
//!
//! A view whose tag layout is not read yet has the body `gap!`: the view
//! names what the AI needs of the tag, and the tags lane fills it.

use crate::gap;

/// The AI's static tag data.
#[derive(Clone, Debug, Default)]
pub struct AiTags {}

/// One element of a character's weapon block (stride `0xcc`, key `+8`, the
/// weapon definition): the fields `1e2a90` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharWeapon {
    /// `+0x0`: flag bits; bit 2 widens the range `1ca2d0` sees with.
    pub flags: u8,
    /// `+0xc`: the range the weapon adds to it.
    pub f0c: f32,
    /// `+0x58`: the firing chance, clamped to `0.1..=0.6`.
    pub f58: f32,
    /// `+0x5c`: the reload speed scale, clamped to `0.8..=1.3`; zero draws one.
    pub f5c: f32,
    /// `+0x8c`: the low end of a range the weapon is told to scale by.
    pub f8c: f32,
    /// `+0x90`: its high end.
    pub f90: f32,
    /// `+0x94`: the low end of a rounds range.
    pub s94: i16,
    /// `+0x96`: its high end.
    pub s96: i16,
}

/// One element of a character's block at tag `+0xdc` (stride `0x3c`, key `+4`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharBlock3c {
    /// `+0x38`: a chance.
    pub f38: f32,
}

/// One element of a character's block at tag `+0x68` (stride `0x28`; the block's count is at `+0x64`):
/// the fields `28f3b0` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharBlock68 {
    /// `+0x0`: a distance `28e770` tests a swarm object's pace against.
    pub f00: f32,
    /// `+0x4`: a distance.
    pub f04: f32,
    /// `+0xc`: a distance.
    pub f0c: f32,
    /// `+0x10`: a distance.
    pub f10: f32,
    /// `+0x14`: a speed.
    pub f14: f32,
    /// `+0x18`: the low end of the wander period, seconds.
    pub f18: f32,
    /// `+0x1c`: its high end.
    pub f1c: f32,
    /// `+0x20`: a speed limit for an actor whose second level is 1 or less.
    pub f20: f32,
    /// `+0x24`: a speed limit for any other.
    pub f24: f32,
}

/// The scenario's AI block `[[0x4e034c]+0xcc]+0x124`: three durations in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenarioAi {
    /// `+0x0`: seconds.
    pub f0: f32,
    /// `+0x4`: seconds.
    pub f4: f32,
    /// `+0x8`: seconds.
    pub f8: f32,
}

/// One element of the scenario's flock block (stride `0x84`; the block's count is at `[0x4e0350] + 0x350`):
/// the fields `293b30` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenarioFlock {
    /// `+0x0`: the structure bsp the flock belongs to.
    pub bsp: i16,
    /// `+0x1c`: how many objects a second the flock spawns.
    pub f1c: f32,
    /// `+0x32`: the most objects the flock holds.
    pub max_objects: i16,
}

/// What `1e3b60` reads of a vehicle definition.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VehicleDefinition {
    /// `+0x1ec`.
    pub flags: u32,
    /// `+0x1f0`.
    pub kind: i16,
}

impl AiTags {
    /// The first dword of the first element of `character`'s block at tag `+0x38` (count `+0x34`),
    /// taken from the nearest tag in its parent chain whose count is above zero. `None` when
    /// no tag has one, or the block is empty (`295bd0`).
    pub fn character_block_34_flags(&self, character: u32) -> Option<u32> {
        let _ = character;
        gap!("AiTags::character_block_34_flags: the character tag's block at +0x34", 0x295bd0)
    }

    /// `1e4b50`: the element of the block at tag `+0x68` that `index` names, the first element for
    /// an index past the end, from the nearest tag in the parent chain whose count (`+0x64`) is
    /// above zero. `None` when no tag has one.
    pub fn character_block_68(&self, character: u32, index: i16) -> Option<CharBlock68> {
        let _ = (character, index);
        gap!("AiTags::character_block_68: the character tag's block at +0x68", 0x1e4b50)
    }

    /// The scenario's AI block, `None` when the scenario has none (`2959c0`: the counts at
    /// `+0xc8` and `+0x120` are not above zero).
    pub fn scenario_ai(&self) -> Option<ScenarioAi> {
        gap!("AiTags::scenario_ai: the scenario's AI block", 0x2959c0)
    }

    /// The element of `character`'s weapon block whose `+8` is `weapon_definition`,
    /// walking `character`'s parents (`+8` of the tag) as `1e5280` does. `None`
    /// when no tag in the chain has it.
    pub fn character_weapon(&self, character: u32, weapon_definition: u32) -> Option<CharWeapon> {
        let _ = (character, weapon_definition);
        gap!("AiTags::character_weapon: the character tag's weapon block", 0x1e5280)
    }

    /// `[definition tag + 0xbc]`: the unit definition's flags word, which `1ca2d0` tests bit 19 of
    /// for the unit an actor drives.
    pub fn unit_definition_flags(&self, definition: u32) -> u32 {
        let _ = definition;
        gap!("AiTags::unit_definition_flags: the unit definition tag's flags at +0xbc", 0x1ca2d0)
    }

    /// `[definition tag + 0xe6]`: the count of an item definition `1e2570` waits for in a unit's
    /// children before it calls `1a8220`.
    pub fn item_definition_limit(&self, definition: u32) -> i16 {
        let _ = definition;
        gap!("AiTags::item_definition_limit: the item definition tag's word at +0xe6", 0x1e2570)
    }

    /// The element of `character`'s block at tag `+0xdc` whose `+4` is `key`,
    /// walking the parents as `1e53e0` does.
    pub fn character_block_3c(&self, character: u32, key: i16) -> Option<CharBlock3c> {
        let _ = (character, key);
        gap!("AiTags::character_block_3c: the character tag's block at +0xdc", 0x1e53e0)
    }

    /// The scenario's flock `index` names, `None` for an index outside its block (`293b30`).
    pub fn scenario_flock(&self, index: i16) -> Option<ScenarioFlock> {
        let _ = index;
        gap!("AiTags::scenario_flock: the scenario's flock block at +0x350", 0x293b30)
    }

    /// A vehicle definition's flags (`+0x1ec`) and kind (`+0x1f0`), `1e3b60`. Bit 8 "the rider aims from
    /// the vehicle", 11 "the rider drives it", 12 and 13 "how".
    pub fn vehicle_definition(&self, definition: u32) -> VehicleDefinition {
        let _ = definition;
        gap!("AiTags::vehicle_definition: the vehicle definition's flags at +0x1ec and kind at +0x1f0", 0x1e3b60)
    }

    /// The flags dword of the seat `seat` of the vehicle definition (`+0x1cc`, stride `0xb0`), `1e3b60`.
    pub fn vehicle_seat_flags(&self, definition: u32, seat: i16) -> u32 {
        let _ = (definition, seat);
        gap!("AiTags::vehicle_seat_flags: the vehicle definition's seat block at +0x1cc", 0x1e3b60)
    }

    /// The byte at `+0x70` of element `index` of the scenario's block at `[0x4e0348] + 0xa0` (stride
    /// `0xb0`), `1e3b60`; `0xff` for none.
    pub fn scenario_region_plane(&self, index: i16) -> u8 {
        let _ = index;
        gap!("AiTags::scenario_region_plane: the scenario's block at +0xa0", 0x1e3b60)
    }

    /// The plane `(nx, ny, nz, d)` of element `index & 0x7f` of the scenario's block at `[0x4e0348] + 0x68`
    /// (stride 24: a word at `+2`, the plane at `+4`), `None` when its word at `+2` is -1 (`1e3b60`).
    pub fn scenario_plane(&self, index: u8) -> Option<[f32; 4]> {
        let _ = index;
        gap!("AiTags::scenario_plane: the scenario's block at +0x68", 0x1e3b60)
    }
}
