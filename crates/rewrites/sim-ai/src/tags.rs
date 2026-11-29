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

impl AiTags {
    /// The element of `character`'s weapon block whose `+8` is `weapon_definition`,
    /// walking `character`'s parents (`+8` of the tag) as `1e5280` does. `None`
    /// when no tag in the chain has it.
    pub fn character_weapon(&self, character: u32, weapon_definition: u32) -> Option<CharWeapon> {
        let _ = (character, weapon_definition);
        gap!("AiTags::character_weapon: the character tag's weapon block", 0x1e5280)
    }

    /// The element of `character`'s block at tag `+0xdc` whose `+4` is `key`,
    /// walking the parents as `1e53e0` does.
    pub fn character_block_3c(&self, character: u32, key: i16) -> Option<CharBlock3c> {
        let _ = (character, key);
        gap!("AiTags::character_block_3c: the character tag's block at +0xdc", 0x1e53e0)
    }
}
