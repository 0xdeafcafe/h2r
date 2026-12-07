//! The player's biped and the grenades in a converted map's globals
//! (`matg`): which unit a player spawns as, and what each grenade type is. Shared by the multiplayer converter (the Halo 1
//! sandbox's cyborg) and the campaign converter (`h1_campaign`).
//!
//! **The player representation block**, `matg +0x138` (count) / `+0x13c`
//! (address), elements of `0xbc` bytes. The engine picks the player's unit
//! in `0x0014f040` (E): EAX the player datum; the player's representation
//! index is the byte at player `+0x88` (players at `[0x4e8c24]+0x44`,
//! stride `0x21c`), clamped to the block's last element; when the game
//! globals' mode (`[0x4e6948]+8`) is 2, multiplayer, index 0 becomes 2 and 1
//! becomes 3. From the element it returns the tag datum at `+0xb4` and the
//! word at `+0xb8` (`0x14f0c2`, `0x14f0c9`). Element `+0xb0` is that datum's
//! group, so `+0xb0` is a tag reference (group, datum). D: on every
//! multiplayer map of the disc the four elements' `+0xb0` references are
//! `unit`/none, `unit`/none, `masterchief_mp`, `elite_mp`, and `+0xb8` is 0;
//! on `01a_tutorial`, element 0 is `masterchief` and the rest none.
//!
//! So a multiplayer map's player unit is elements 2 and 3 (one per
//! representation the profile picks: 2 the Chief, 3 the Elite), a
//! campaign's elements 0 and 1. The Halo 1 sandbox makes element 2 the
//! cyborg and element 3 Halo 2's `elite_mp`
//! (docs/games/h1/multiplayer/multiplayer-sandbox.md, "The Elite").
//!
//! **The grenades**, `matg +0x100` (Halo 2) and `matg +0x128` (Halo 1),
//! one element per grenade type in the order of the equipment's grenade
//! type (fragmentation, plasma). Halo 2's elements are `0x2c` bytes: the
//! maximum count (i16) at `+0`, the equipment at `+0x1c` and the
//! projectile at `+0x24` (8-byte references); Halo 1's are `0x44`: the
//! maximum at `+0`, the equipment at `+0x24` and the projectile at
//! `+0x34` (16-byte references). V: on every Halo 2 base and Halo 1 map
//! of the discs, element 0 names the frag grenade's `eqip` and `proj` and
//! element 1 the plasma grenade's (h1_objects `weapon_rebuild_disc`).

use map::build::{TagPayload, TagSet};
use map::{FourCC, TagId};

use crate::{Error, Result};

/// `matg +0x138`: the player representation block (count, then address).
pub const PLAYER_REPRESENTATION: usize = 0x138;
/// Its element size (`imul 0xbc` at `0x0014f0bc`).
pub const PLAYER_REPRESENTATION_SIZE: usize = 0xbc;
/// The element's unit: a tag reference (group, then datum at `+0xb4`).
pub const REPRESENTATION_UNIT: usize = 0xb0;
/// The word read beside the unit (`0x14f0c9`); 0 on every disc map.
pub const REPRESENTATION_UNIT_WORD: usize = 0xb8;
/// The element's first-person arms: a `mode` reference (datum at `+0x4`).
/// E: `0x001676aa` takes `[representation + index * 0xbc + 4]` as the
/// arms model whose nodes `0x001dd4c0` binds to the weapon's
/// first-person graph by name. V: every retail element names
/// `...\fp\fp` (or the elite's `fp_arms`) here and its `fp_body` at
/// `+0x8`.
pub const REPRESENTATION_HANDS: usize = 0x0;

/// Halo 1's `matg +0x17c`: the first-person interface block; its
/// element's `+0x0` is the first-person arms (a 16-byte reference, datum
/// at `+0xc`). V: one element on a10 and Blood Gulch, naming
/// `characters\cyborg\fp\fp`.
pub const H1_FIRST_PERSON: usize = 0x17c;

/// The multiplayer element a profile whose species byte (player `+0x88`)
/// is 0 spawns from: the Chief (`masterchief_mp` on the disc).
pub const MULTIPLAYER_CHIEF: usize = 2;
/// The multiplayer element a profile whose species byte is 1 spawns from:
/// the Elite (`elite_mp` on the disc).
pub const MULTIPLAYER_ELITE: usize = 3;

/// Which player representations a map spawns from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Players {
    /// Elements 0 and 1.
    Campaign,
    /// Elements 2 and 3: multiplayer maps the 0 and 1 a profile picks.
    Multiplayer,
    /// Element 2 alone: a multiplayer profile that picks the Chief.
    MultiplayerChief,
    /// Element 3 alone: a multiplayer profile that picks the Elite.
    MultiplayerElite,
}

impl Players {
    /// The elements these players are made from.
    pub fn elements(self) -> &'static [usize] {
        match self {
            Players::Campaign => &[0, 1],
            Players::Multiplayer => &[MULTIPLAYER_CHIEF, MULTIPLAYER_ELITE],
            Players::MultiplayerChief => &[MULTIPLAYER_CHIEF],
            Players::MultiplayerElite => &[MULTIPLAYER_ELITE],
        }
    }
}

/// Makes `biped` the unit every player of `players` spawns as, in the
/// globals of `set` (pinned, as `TagSet::from_map` leaves it). The word
/// beside the unit is cleared. Returns the units it replaced.
pub fn set_player_unit(set: &mut TagSet, biped: TagId, players: Players) -> Result<Vec<TagId>> {
    let globals = set.globals;
    let tag = set
        .tag_mut(globals)
        .ok_or(Error::Invalid("the set has no globals"))?;
    let TagPayload::Pinned { address, bytes } = &mut tag.payload else {
        return Err(Error::Invalid("the base globals should be pinned"));
    };
    set_player_unit_in(bytes, *address, biped, players)
}

/// [`set_player_unit`] on the globals' bytes, whose first byte is at
/// virtual `address`. The block must lie in the bytes.
pub fn set_player_unit_in(
    bytes: &mut [u8],
    address: u32,
    biped: TagId,
    players: Players,
) -> Result<Vec<TagId>> {
    let word = |b: &[u8], at: usize| -> Result<u32> {
        b.get(at..at + 4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
            .ok_or(Error::Invalid("the globals are too short"))
    };
    let count = word(bytes, PLAYER_REPRESENTATION)? as usize;
    let first = word(bytes, PLAYER_REPRESENTATION + 4)?
        .checked_sub(address)
        .ok_or(Error::Invalid(
            "the player representations lie outside the globals",
        ))? as usize;
    let mut old = Vec::new();
    for &e in players.elements() {
        if e >= count {
            return Err(Error::Invalid(
                "the globals have too few player representations",
            ));
        }
        let at = first + e * PLAYER_REPRESENTATION_SIZE + REPRESENTATION_UNIT;
        if at + 12 > bytes.len() {
            return Err(Error::Invalid(
                "the player representations lie outside the globals",
            ));
        }
        old.push(TagId(word(bytes, at + 4)?));
        bytes[at..at + 4].copy_from_slice(&FourCC(*b"bipd").as_u32().to_le_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&biped.0.to_le_bytes());
        let w = at - REPRESENTATION_UNIT + REPRESENTATION_UNIT_WORD;
        bytes[w..w + 4].fill(0);
    }
    Ok(old)
}

/// Makes `hands` (a `mode`) the first-person arms of every player of
/// `players` in the globals of `set` (pinned). Returns the arms it
/// replaced.
pub fn set_player_hands(set: &mut TagSet, hands: TagId, players: Players) -> Result<Vec<TagId>> {
    let globals = set.globals;
    let tag = set
        .tag_mut(globals)
        .ok_or(Error::Invalid("the set has no globals"))?;
    let TagPayload::Pinned { address, bytes } = &mut tag.payload else {
        return Err(Error::Invalid("the base globals should be pinned"));
    };
    set_player_hands_in(bytes, *address, hands, players)
}

/// [`set_player_hands`] on the globals' bytes, whose first byte is at
/// virtual `address`.
pub fn set_player_hands_in(
    bytes: &mut [u8],
    address: u32,
    hands: TagId,
    players: Players,
) -> Result<Vec<TagId>> {
    let mut old = Vec::new();
    for at in representation_fields(bytes, address, players, REPRESENTATION_HANDS)? {
        old.push(TagId(u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap())));
        bytes[at..at + 4].copy_from_slice(&FourCC(*b"mode").as_u32().to_le_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&hands.0.to_le_bytes());
    }
    Ok(old)
}

/// The byte offsets of field `field` (a reference) of `players`' player
/// representations in the globals' bytes.
fn representation_fields(
    bytes: &[u8],
    address: u32,
    players: Players,
    field: usize,
) -> Result<Vec<usize>> {
    let word = |at: usize| -> Result<u32> {
        bytes
            .get(at..at + 4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
            .ok_or(Error::Invalid("the globals are too short"))
    };
    let count = word(PLAYER_REPRESENTATION)? as usize;
    let first = word(PLAYER_REPRESENTATION + 4)?
        .checked_sub(address)
        .ok_or(Error::Invalid(
            "the player representations lie outside the globals",
        ))? as usize;
    players
        .elements()
        .iter()
        .map(|&e| {
            if e >= count {
                return Err(Error::Invalid(
                    "the globals have too few player representations",
                ));
            }
            let at = first + e * PLAYER_REPRESENTATION_SIZE + field;
            if at + 8 > bytes.len() {
                return Err(Error::Invalid(
                    "the player representations lie outside the globals",
                ));
            }
            Ok(at)
        })
        .collect()
}

/// Halo 1's first-person arms: the model its globals' first-person
/// interface names ([`H1_FIRST_PERSON`]), if any.
pub fn h1_first_person_hands(h1: &h1_map::H1Map) -> Result<Option<h1_map::TagId>> {
    let Some(t) = h1
        .tags()
        .iter()
        .find(|t| t.group == h1_map::Group::new(b"matg"))
    else {
        return Ok(None);
    };
    let b = h1.tag_data(t)?;
    let Some(blk) = h1_map::Block::read(b, H1_FIRST_PERSON) else {
        return Ok(None);
    };
    if blk.count == 0 {
        return Ok(None);
    }
    // Only element 0's leading reference is read.
    let e = h1.read(blk.address, 16)?;
    Ok(h1_map::TagRef::read(e, 0)
        .map(|r| r.id)
        .filter(|id| !id.is_none()))
}

/// The unit of Halo 1's multiplayer information element
/// ([`sounds::H1_MULTIPLAYER`], `matg +0x164`): a 16-byte `bipd`
/// reference at `+0x10`, its datum at `+0x1c`.
///
/// E, Halo 1's player spawn `0x000f6b20`: with the globals at
/// `[0x39be4c]`, it reads the player information element 0's unit datum
/// (`[[g +0x174] +0xc]`, `matg +0x170` element `+0x0`) and spawns no one
/// when it is none (`0x000f6bca`). When the game-engine cell `[0x2f9110]`
/// is set (a multiplayer game; S) it creates the multiplayer information
/// element 0's unit instead (`[[g +0x168] +0x1c]`, `0x000f6c07`) with no
/// check of its own and no fallback; otherwise the player information's
/// (`0x000f6d1d`). V: `characters\cyborg_mp\cyborg_mp` on Halo PC's
/// `dangercanyon` and `infinity`, the player information naming
/// `characters\cyborg\cyborg`; on Yoyorast Island V2 a `bipd` reference to
/// tag 802 whose name address is stale (read-only scan, 2026-12-07).
pub const H1_MULTIPLAYER_UNIT: usize = 0x10;

/// The unit Halo 1 spawns a multiplayer player as: element 0's
/// [`H1_MULTIPLAYER_UNIT`]. `None` when the globals have no
/// multiplayer information element or it names no unit. The reference's
/// datum is the engine's only key, so a protected map's stale name
/// address does not matter.
pub fn h1_multiplayer_unit(h1: &h1_map::H1Map) -> Result<Option<h1_map::TagId>> {
    let Some(t) = h1
        .tags()
        .iter()
        .find(|t| t.group == h1_map::Group::new(b"matg"))
    else {
        return Ok(None);
    };
    let b = h1.tag_data(t)?;
    let Some(blk) = h1_map::Block::read(b, sounds::H1_MULTIPLAYER) else {
        return Ok(None);
    };
    if blk.count == 0 {
        return Ok(None);
    }
    let e = h1.read(blk.address, H1_MULTIPLAYER_UNIT + 16)?;
    Ok(h1_map::TagRef::read(e, H1_MULTIPLAYER_UNIT)
        .map(|r| r.id)
        .filter(|id| !id.is_none()))
}

/// `matg +0x100`: the grenades block (count, then address).
pub const GRENADES: usize = 0x100;
/// Its element size.
pub const GRENADE_SIZE: usize = 0x2c;
/// The element's maximum count (i16), equipment and projectile.
pub const GRENADE_MAXIMUM: usize = 0;
pub const GRENADE_EQUIPMENT: usize = 0x1c;
pub const GRENADE_PROJECTILE: usize = 0x24;
/// Halo 1's: `matg +0x128`, elements of `0x44`.
pub const H1_GRENADES: usize = 0x128;
pub const H1_GRENADE_SIZE: usize = 0x44;
pub const H1_GRENADE_EQUIPMENT: usize = 0x24;
pub const H1_GRENADE_PROJECTILE: usize = 0x34;

/// One grenade type of a map's globals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grenade<T> {
    pub maximum: i16,
    pub equipment: Option<T>,
    pub projectile: Option<T>,
}

/// Halo 1's grenade types, from its globals: per type the maximum, and
/// the equipment and projectile tags.
pub fn h1_grenades(h1: &h1_map::H1Map) -> Result<Vec<Grenade<h1_map::TagId>>> {
    let Some(t) = h1
        .tags()
        .iter()
        .find(|t| t.group == h1_map::Group::new(b"matg"))
    else {
        return Ok(Vec::new());
    };
    let b = h1.tag_data(t)?;
    let blk =
        h1_map::Block::read(b, H1_GRENADES).ok_or(Error::Invalid("Halo 1 globals: grenades"))?;
    let reference = |e: &[u8], at: usize| {
        h1_map::TagRef::read(e, at)
            .map(|r| r.id)
            .filter(|id| !id.is_none())
    };
    Ok(h1
        .block(blk, H1_GRENADE_SIZE)?
        .chunks_exact(H1_GRENADE_SIZE)
        .map(|e| Grenade {
            maximum: i16::from_le_bytes([e[0], e[1]]),
            equipment: reference(e, H1_GRENADE_EQUIPMENT),
            projectile: reference(e, H1_GRENADE_PROJECTILE),
        })
        .collect())
}

/// Writes `grenades` over the grenade types of the globals of `set`
/// (pinned), element for element: the maximum, and the equipment and
/// projectile where given (the base's stay where not). Types past the
/// base's count are left out. Returns how many elements were written.
pub fn set_grenades(set: &mut TagSet, grenades: &[Grenade<TagId>]) -> Result<usize> {
    let globals = set.globals;
    let tag = set
        .tag_mut(globals)
        .ok_or(Error::Invalid("the set has no globals"))?;
    let TagPayload::Pinned { address, bytes } = &mut tag.payload else {
        return Err(Error::Invalid("the base globals should be pinned"));
    };
    set_grenades_in(bytes, *address, grenades)
}

/// [`set_grenades`] on the globals' bytes, whose first byte is at
/// virtual `address`.
pub fn set_grenades_in(
    bytes: &mut [u8],
    address: u32,
    grenades: &[Grenade<TagId>],
) -> Result<usize> {
    let word = |b: &[u8], at: usize| -> Result<u32> {
        b.get(at..at + 4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
            .ok_or(Error::Invalid("the globals are too short"))
    };
    let count = word(bytes, GRENADES)? as usize;
    let first = word(bytes, GRENADES + 4)?
        .checked_sub(address)
        .ok_or(Error::Invalid("the grenades lie outside the globals"))? as usize;
    let n = count.min(grenades.len());
    if first + n * GRENADE_SIZE > bytes.len() {
        return Err(Error::Invalid("the grenades lie outside the globals"));
    }
    for (i, g) in grenades.iter().take(n).enumerate() {
        let at = first + i * GRENADE_SIZE;
        bytes[at + GRENADE_MAXIMUM..at + GRENADE_MAXIMUM + 2]
            .copy_from_slice(&g.maximum.to_le_bytes());
        for (field, group, id) in [
            (GRENADE_EQUIPMENT, b"eqip", g.equipment),
            (GRENADE_PROJECTILE, b"proj", g.projectile),
        ] {
            if let Some(id) = id {
                let r = at + field;
                bytes[r..r + 4].copy_from_slice(&FourCC(*group).as_u32().to_le_bytes());
                bytes[r + 4..r + 8].copy_from_slice(&id.0.to_le_bytes());
            }
        }
    }
    Ok(n)
}

/// Halo 1's global sounds and the Halo 2 fields they go to
/// (docs/games/h1/assets/global-sounds.md). The store keeps them in two
/// sheets (`h1_objects::globals_sheet`): Halo 1's globals laid out as a Halo 2
/// `matg` holding only these fields, and each Halo 1 unit HUD's warning
/// sounds laid out as a Halo 2 `hudg`. A build for the Halo 1 sandbox copies
/// them over Halo 2's (`workspace::sandbox_globals`).
///
/// V: every Halo 1 offset read on Blood Gulch's `globals\globals` and
/// `ui\hud\cyborg_mp` (Xbox disc), every Halo 2 offset on `shared.map`'s
/// `globals\globals`, `ui\hud\default` and `multiplayer\multiplayer_globals`.
pub mod sounds {
    // ---- Halo 1 ----

    /// `matg +0xf8`: the global sounds, one 16-byte `snd!` reference per
    /// element. V: two, `sound\sfx\impulse\coolant\enter_water` and
    /// `exit_water`.
    pub const H1_SOUNDS: usize = 0xf8;
    pub const H1_SOUND_SIZE: usize = 0x10;
    /// A grenade element's throwing effect (`effe`, 16-byte reference). V:
    /// `weapons\frag grenade\effects\throw`, whose sound is `throwgren`.
    pub const H1_GRENADE_THROWING_EFFECT: usize = 0x4;
    /// `matg +0x164`: multiplayer information, one element of `0xa0`; its
    /// sounds block at `+0x5c`, one 16-byte `snd!` reference per element
    /// in the order of [`mp`].
    pub const H1_MULTIPLAYER: usize = 0x164;
    pub const H1_MULTIPLAYER_SIZE: usize = 0xa0;
    pub const H1_MULTIPLAYER_SOUNDS: usize = 0x5c;
    /// `matg +0x188`: falling damage, one element of `0x98`: the harmful
    /// falling distance (two `f32`) at `+0x8`, the maximum at `+0x28`, and
    /// six `jpt!` references: falling, distance, vehicle hit environment,
    /// vehicle killed unit, vehicle collision, flaming death. V: (3, 6),
    /// 16.5, `globals\falling` .. `globals\flaming_death`.
    pub const H1_FALLING: usize = 0x188;
    pub const H1_FALLING_SIZE: usize = 0x98;
    pub const H1_HARMFUL_FALL: usize = 0x8;
    pub const H1_MAXIMUM_FALL: usize = 0x28;
    pub const H1_FALLING_DAMAGE: [usize; 6] = [0x10, 0x2c, 0x3c, 0x4c, 0x5c, 0x6c];
    /// `unhi +0x3c0`: the unit HUD's warning sounds, elements of `0x38`: a
    /// 16-byte `snd!` or `lsnd` reference, the conditions it is latched to
    /// (`u32`, `+0x10`) and its scale (`f32`, `+0x14`). V on
    /// `ui\hud\cyborg_mp`: `shield_hit` 2, `shield_charge` 1, `shield_low`
    /// 4, `shield_depleted` 8, `health_low_heart` 0x10, scale 0.
    pub const H1_WARNING_SOUNDS: usize = 0x3c0;
    pub const H1_WARNING_SOUND_SIZE: usize = 0x38;
    pub const H1_WARNING_LATCHED: usize = 0x10;
    pub const H1_WARNING_SCALE: usize = 0x14;

    // ---- Halo 2 ----

    /// The root sizes the sheets are laid out at (`tag-defs-data/defs`).
    pub const MATG_SIZE: usize = 0x284;
    pub const HUDG_SIZE: usize = 0x488;
    /// `matg +0xe0`: the global sounds, one 8-byte reference per element.
    /// V: two elements, both null on every retail base. S: the block is
    /// Halo 1's (same count, same place in the field order), so element 0
    /// is entering water and element 1 leaving it.
    pub const SOUNDS: usize = 0xe0;
    pub const SOUND_SIZE: usize = 0x8;
    /// A grenade element's throwing effect (`effe`). V:
    /// `sound\weapons\frag_grenade\frag_throw`.
    pub const GRENADE_THROWING_EFFECT: usize = 0x4;
    /// `matg +0x128`: multiplayer information (`0x98`); its sounds block at
    /// `+0x30`. V: empty on `shared.map`. The sheet keeps Halo 1's
    /// multiplayer sounds here, in Halo 1's order; a build never copies
    /// them to the globals (Halo 2 speaks through the events, [`EVENTS`]).
    pub const MULTIPLAYER: usize = 0x128;
    pub const MULTIPLAYER_SIZE: usize = 0x98;
    pub const MULTIPLAYER_SOUNDS: usize = 0x30;
    /// `matg +0x140`: falling damage (`0x68`), Halo 1's fields in Halo 1's
    /// order: harmful distance `+0x8`, the six `jpt!` at [`FALLING_DAMAGE`],
    /// the maximum `+0x20`, and at `+0x5c` the three speeds an object falls
    /// those distances at (maximum, harmful low, harmful high). V on
    /// `shared.map`: (6, 10), 14, speeds 9.478, 6.205, 8.010, which are
    /// `sqrt(2 g d)` for one `g` (3.208); Halo 1's are the same in world
    /// units per tick.
    pub const FALLING: usize = 0x140;
    pub const FALLING_SIZE: usize = 0x68;
    pub const HARMFUL_FALL: usize = 0x8;
    pub const MAXIMUM_FALL: usize = 0x20;
    pub const FALLING_DAMAGE: [usize; 6] = [0x10, 0x24, 0x2c, 0x34, 0x3c, 0x44];
    pub const FALL_SPEEDS: usize = 0x5c;
    /// `hudg +0x418`: the HUD's sound cues (`0x18`): the Spartan's sound,
    /// the conditions it is latched to (`u32` `+0x8`, the same bits as
    /// Halo 1's), its scale (`+0xc`) and the Elite's sound (`+0x10`). V on
    /// `ui\hud\default`: `shield_hit` 2, `shield_charge` 1, `shield_low` 4,
    /// `shield_depleted` 8, rocket tracking 0x100 and locked 0x200.
    pub const SOUND_CUES: usize = 0x418;
    pub const SOUND_CUE_SIZE: usize = 0x18;
    pub const CUE_SPARTAN: usize = 0x0;
    pub const CUE_LATCHED: usize = 0x8;
    pub const CUE_SCALE: usize = 0xc;
    pub const CUE_ELITE: usize = 0x10;

    /// `mulg +0x8`: the runtime element; its event blocks (each element a
    /// response of [`EVENT_SIZE`]) from `+0x98` to `+0xe8`.
    pub const MULG_RUNTIME: u32 = 0x8;
    pub const GENERAL_EVENTS: u32 = 0x98;
    pub const FLAVOR_EVENTS: u32 = 0xa0;
    pub const SLAYER_EVENTS: u32 = 0xa8;
    pub const CTF_EVENTS: u32 = 0xb0;
    pub const ODDBALL_EVENTS: u32 = 0xb8;
    pub const KING_EVENTS: u32 = 0xc8;
    pub const ASSAULT_EVENTS: u32 = 0xe8;
    /// Every event block of the runtime element (V: `+0xc0` and `+0xd0`
    /// are empty on `shared.map`, `+0xd8` Juggernaut's, `+0xe0`
    /// Territories').
    pub const EVENT_BLOCKS: [u32; 11] = [0x98, 0xa0, 0xa8, 0xb0, 0xb8, 0xc0, 0xc8, 0xd0, 0xd8, 0xe0, 0xe8];
    /// A response: the event (`u16` `+0x4`) and its sound in nine
    /// languages (8-byte `snd!` references from `+0x44`; V: English,
    /// Japanese, German, French, Spanish, Italian, Korean, Chinese, and a
    /// ninth that is null everywhere).
    pub const EVENT_SIZE: usize = 0xa8;
    pub const EVENT_TYPE: usize = 0x4;
    pub const EVENT_SOUNDS: usize = 0x44;
    pub const EVENT_SOUND_COUNT: usize = 9;

    /// Halo 1's multiplayer sounds, in the order of its sounds block
    /// (V: Blood Gulch's 43 references, by name).
    pub mod mp {
        pub const PLAY_BALL: usize = 0;
        pub const GAME_OVER: usize = 1;
        pub const ONE_MINUTE_TO_WIN: usize = 2;
        pub const THIRTY_SECONDS_TO_WIN: usize = 3;
        pub const DOUBLE_KILL: usize = 14;
        pub const TRIPLE_KILL: usize = 15;
        pub const KILLTACULAR: usize = 16;
        pub const RUNNING_RIOT: usize = 17;
        pub const KILLING_SPREE: usize = 18;
        pub const ODDBALL: usize = 19;
        pub const SLAYER: usize = 21;
        pub const CAPTURE_THE_FLAG: usize = 22;
        pub const COUNTDOWN_TIMER: usize = 26;
        pub const TELEPORTER_ACTIVATE: usize = 27;
        pub const FLAG_FAILURE: usize = 28;
        pub const COUNTDOWN_FOR_RESPAWN: usize = 29;
        pub const HILL_MOVE: usize = 30;
        pub const PLAYER_RESPAWN: usize = 31;
        pub const KING_OF_THE_HILL: usize = 36;
        pub const HILL_CONTESTED: usize = 39;
        pub const HILL_CONTROLLED: usize = 40;
        /// Each element's sound, by its file name on the disc.
        pub const NAMES: [&str; 43] = [
            "play_ball",
            "game_over",
            "one_minute_to_win",
            "30_seconds_to_win",
            "red_team_minute_to_win",
            "red_team_30_to_win",
            "blue_team_minute_to_win",
            "blue_team_30_to_win",
            "blue_team_has_the_flag",
            "blue_team_flag_returned",
            "blue_team_score",
            "red_team_has_the_flag",
            "red_team_flag_returned",
            "red_team_score",
            "double_kill",
            "triple_kill",
            "killtacular",
            "running_riot",
            "killing_spree",
            "oddball",
            "race",
            "slayer",
            "capture_the_flag",
            "warthog",
            "ghost",
            "scorpion",
            "countdown_timer",
            "teleporter_activate",
            "flag_failure",
            "countdown_for_respawn",
            "hill_move",
            "player_respawn",
            "team_king_of_the_hill",
            "team_oddball",
            "team_race",
            "team_slayer",
            "king_of_the_hill",
            "blue_team_ctf",
            "red_team_ctf",
            "hill_contested",
            "hill_controlled",
            "hill_occupied",
            "countdown_timer_end",
        ];
        pub const COUNT: usize = NAMES.len();
    }

    /// Halo 2's multiplayer event responses Halo 1 has a line for: (event
    /// block of the runtime element, event, Halo 1's sound in [`mp`]). A
    /// response of any other event gets no sound in a Halo 1 build: Halo 1
    /// says nothing there. Each row is read off the response's English
    /// sound on `shared.map` (V), named in the comment.
    pub const EVENTS: &[(u32, u16, usize)] = &[
        (GENERAL_EVENTS, 3, mp::GAME_OVER),              // general\misc\game_over
        (GENERAL_EVENTS, 4, mp::GAME_OVER),              // general\misc\game_over
        (GENERAL_EVENTS, 19, mp::GAME_OVER),             // general\misc\game_over
        (GENERAL_EVENTS, 7, mp::ONE_MINUTE_TO_WIN),      // countdown\one_min_to_win
        (GENERAL_EVENTS, 8, mp::ONE_MINUTE_TO_WIN),      // countdown\one_min_to_win (team)
        (GENERAL_EVENTS, 9, mp::THIRTY_SECONDS_TO_WIN),  // countdown\thirty_sec_to_win
        (GENERAL_EVENTS, 10, mp::THIRTY_SECONDS_TO_WIN), // countdown\thirty_sec_to_win (team)
        (GENERAL_EVENTS, 20, mp::COUNTDOWN_FOR_RESPAWN), // game_sfx\multiplayer\countdown_for_respawn
        (GENERAL_EVENTS, 21, mp::PLAYER_RESPAWN),        // game_sfx\multiplayer\player_respawn
        (GENERAL_EVENTS, 22, mp::TELEPORTER_ACTIVATE),   // game_sfx\multiplayer\teleporter_activate
        (FLAVOR_EVENTS, 0, mp::DOUBLE_KILL),             // flavor\double_kill
        (FLAVOR_EVENTS, 1, mp::TRIPLE_KILL),             // flavor\triple_kill
        (FLAVOR_EVENTS, 2, mp::KILLTACULAR),             // flavor\killtacular
        (FLAVOR_EVENTS, 3, mp::KILLING_SPREE),           // flavor\killing_spree
        (FLAVOR_EVENTS, 4, mp::RUNNING_RIOT),            // flavor\running_riot
        (SLAYER_EVENTS, 0, mp::SLAYER),                  // games\names\slayer
        (CTF_EVENTS, 0, mp::CAPTURE_THE_FLAG),           // games\names\capture_the_flag
        (CTF_EVENTS, 7, mp::FLAG_FAILURE),               // game_sfx\multiplayer\flag_failure
        (CTF_EVENTS, 8, mp::COUNTDOWN_TIMER),            // game_sfx\multiplayer\countdown_timer
        (CTF_EVENTS, 9, mp::HILL_MOVE),                  // game_sfx\multiplayer\hill_move
        (CTF_EVENTS, 13, mp::FLAG_FAILURE),              // game_sfx\multiplayer\flag_failure
        (ODDBALL_EVENTS, 0, mp::ODDBALL),                // games\names\oddball
        (ODDBALL_EVENTS, 4, mp::PLAY_BALL),              // games\oddball\play_ball
        (KING_EVENTS, 0, mp::KING_OF_THE_HILL),          // games\names\king_of_the_hill
        (KING_EVENTS, 1, mp::HILL_CONTROLLED),           // games\king\hill_controlled
        (KING_EVENTS, 5, mp::HILL_CONTROLLED),           // games\king\hill_controlled
        (KING_EVENTS, 2, mp::HILL_CONTESTED),            // games\king\hill_contested
        (KING_EVENTS, 6, mp::HILL_CONTESTED),            // games\king\hill_contested
        (KING_EVENTS, 4, mp::HILL_MOVE),                 // games\king\hill_moved
        (ASSAULT_EVENTS, 7, mp::FLAG_FAILURE),           // game_sfx\multiplayer\flag_failure
        (ASSAULT_EVENTS, 8, mp::COUNTDOWN_TIMER),        // game_sfx\multiplayer\countdown_timer
        (ASSAULT_EVENTS, 9, mp::HILL_MOVE),              // game_sfx\multiplayer\hill_move
    ];

    /// Halo 1's line for a response of `event` in event block `block`.
    pub fn line_for(block: u32, event: u16) -> Option<usize> {
        EVENTS
            .iter()
            .find(|(b, e, _)| *b == block && *e == event)
            .map(|(_, _, line)| *line)
    }

    /// The speeds an object falls `[maximum, harmful low, harmful high]`
    /// at, under the gravity `speeds` were found with for the distances
    /// `maximum` and `harmful` (Halo 2's own fields): `sqrt(2 g d)`, with
    /// `g = speed(maximum)^2 / (2 maximum)`. `None` when the old fields
    /// give no gravity (a zero or non-finite maximum or speed).
    pub fn fall_speeds(
        speeds: [f32; 3],
        maximum: f32,
        new_harmful: [f32; 2],
        new_maximum: f32,
    ) -> Option<[f32; 3]> {
        let g = speeds[0] * speeds[0] / (2.0 * maximum);
        if !(g.is_finite() && g > 0.0) {
            return None;
        }
        let at = |d: f32| (2.0 * g * d.max(0.0)).sqrt();
        Some([at(new_maximum), at(new_harmful[0]), at(new_harmful[1])])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_halo1_line_named_by_an_event_is_in_its_sounds_block() {
        use sounds::{EVENTS, mp};
        assert_eq!(mp::COUNT, 43);
        for (block, event, line) in EVENTS {
            assert!(*line < mp::COUNT, "{block:#x} {event}: line {line}");
            assert!(sounds::EVENT_BLOCKS.contains(block));
            // One row per (block, event): the first would hide the second.
            let n = EVENTS.iter().filter(|(b, e, _)| b == block && e == event).count();
            assert_eq!(n, 1, "{block:#x} {event} twice");
        }
        assert_eq!(mp::NAMES[mp::DOUBLE_KILL], "double_kill");
        assert_eq!(mp::NAMES[mp::KING_OF_THE_HILL], "king_of_the_hill");
        assert_eq!(mp::NAMES[mp::HILL_CONTROLLED], "hill_controlled");
        assert_eq!(mp::NAMES[mp::PLAYER_RESPAWN], "player_respawn");
        assert_eq!(sounds::line_for(sounds::FLAVOR_EVENTS, 4), Some(mp::RUNNING_RIOT));
        // "Killing frenzy" is Halo 2's alone.
        assert_eq!(sounds::line_for(sounds::FLAVOR_EVENTS, 7), None);
    }

    #[test]
    fn fall_speeds_keep_halo2s_gravity_for_halo1s_distances() {
        // Halo 2's retail fields (shared.map): 14, (6, 10) at 9.478, 6.205, 8.010.
        let s = sounds::fall_speeds([9.478, 6.205, 8.010], 14.0, [3.0, 6.0], 16.5).unwrap();
        let g = 9.478f32 * 9.478 / 28.0;
        assert!((s[0] - (2.0 * g * 16.5).sqrt()).abs() < 1e-4);
        assert!((s[1] - (2.0 * g * 3.0).sqrt()).abs() < 1e-4);
        assert!((s[2] - (2.0 * g * 6.0).sqrt()).abs() < 1e-4);
        // The old fields give back their own speeds.
        let same = sounds::fall_speeds([9.478, 6.205, 8.010], 14.0, [6.0, 10.0], 14.0).unwrap();
        assert!((same[1] - 6.205).abs() < 2e-3 && (same[2] - 8.010).abs() < 2e-3);
        assert_eq!(sounds::fall_speeds([0.0, 0.0, 0.0], 14.0, [3.0, 6.0], 16.5), None);
        assert_eq!(sounds::fall_speeds([9.0, 0.0, 0.0], 0.0, [3.0, 6.0], 16.5), None);
    }

    /// Invented globals: four representations right after a 0x284 root.
    fn globals(address: u32) -> Vec<u8> {
        let mut b = vec![0u8; 0x284 + 4 * PLAYER_REPRESENTATION_SIZE];
        b[PLAYER_REPRESENTATION..PLAYER_REPRESENTATION + 4].copy_from_slice(&4u32.to_le_bytes());
        b[PLAYER_REPRESENTATION + 4..PLAYER_REPRESENTATION + 8]
            .copy_from_slice(&(address + 0x284).to_le_bytes());
        for e in 0..4 {
            let at = 0x284 + e * PLAYER_REPRESENTATION_SIZE + REPRESENTATION_UNIT;
            b[at + 4..at + 8].copy_from_slice(&(0xe000_0010 + e as u32).to_le_bytes());
            b[at + 8..at + 12].copy_from_slice(&7u32.to_le_bytes());
        }
        b
    }

    fn unit(b: &[u8], e: usize) -> (u32, u32, u32) {
        let at = 0x284 + e * PLAYER_REPRESENTATION_SIZE + REPRESENTATION_UNIT;
        let w = |o: usize| u32::from_le_bytes(b[at + o..at + o + 4].try_into().unwrap());
        (w(0), w(4), w(8))
    }

    #[test]
    fn multiplayer_players_spawn_as_the_biped_and_campaigns_keep_theirs() {
        let mut b = globals(0x8000_1000);
        let old = set_player_unit_in(
            &mut b,
            0x8000_1000,
            TagId(0xe123_0042),
            Players::Multiplayer,
        )
        .unwrap();
        assert_eq!(old, [TagId(0xe000_0012), TagId(0xe000_0013)]);
        let bipd = FourCC(*b"bipd").as_u32();
        for e in [2, 3] {
            assert_eq!(unit(&b, e), (bipd, 0xe123_0042, 0));
        }
        for e in [0, 1] {
            assert_eq!(unit(&b, e), (0, 0xe000_0010 + e as u32, 7));
        }
        let mut c = globals(0x8000_1000);
        set_player_unit_in(&mut c, 0x8000_1000, TagId(0xe123_0042), Players::Campaign).unwrap();
        assert_eq!(unit(&c, 0), (bipd, 0xe123_0042, 0));
        assert_eq!(unit(&c, 2), (0, 0xe000_0012, 7));
    }

    /// The profile's species picks element 2 (the Chief) or 3 (the Elite):
    /// each can be set alone, the other element kept, as the Halo 1
    /// sandbox makes the Chief the cyborg and keeps Halo 2's Elite.
    #[test]
    fn the_chief_and_the_elite_are_set_one_element_each() {
        assert_eq!(Players::Multiplayer.elements(), [MULTIPLAYER_CHIEF, MULTIPLAYER_ELITE]);
        assert_eq!((MULTIPLAYER_CHIEF, MULTIPLAYER_ELITE), (2, 3));
        let bipd = FourCC(*b"bipd").as_u32();
        let mut b = globals(0x8000_1000);
        let old =
            set_player_unit_in(&mut b, 0x8000_1000, TagId(0xe123_0042), Players::MultiplayerChief).unwrap();
        assert_eq!(old, [TagId(0xe000_0012)]);
        assert_eq!(unit(&b, 2), (bipd, 0xe123_0042, 0));
        assert_eq!(unit(&b, 3), (0, 0xe000_0013, 7), "the Elite stays the globals' own");
        let old =
            set_player_unit_in(&mut b, 0x8000_1000, TagId(0xe123_0043), Players::MultiplayerElite).unwrap();
        assert_eq!(old, [TagId(0xe000_0013)]);
        assert_eq!(unit(&b, 2), (bipd, 0xe123_0042, 0));
        assert_eq!(unit(&b, 3), (bipd, 0xe123_0043, 0));
        for e in [0, 1] {
            assert_eq!(unit(&b, e), (0, 0xe000_0010 + e as u32, 7));
        }
        // The Elite's own first-person arms, the Chief's kept.
        let mode = FourCC(*b"mode").as_u32();
        let hands = |b: &[u8], e: usize| {
            let at = 0x284 + e * PLAYER_REPRESENTATION_SIZE + REPRESENTATION_HANDS;
            (
                u32::from_le_bytes(b[at..at + 4].try_into().unwrap()),
                u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()),
            )
        };
        set_player_hands_in(&mut b, 0x8000_1000, TagId(0xe123_0050), Players::Multiplayer).unwrap();
        let old =
            set_player_hands_in(&mut b, 0x8000_1000, TagId(0xe123_0051), Players::MultiplayerElite).unwrap();
        assert_eq!(old, [TagId(0xe123_0050)]);
        assert_eq!(hands(&b, 2), (mode, 0xe123_0050));
        assert_eq!(hands(&b, 3), (mode, 0xe123_0051));
        // Globals with too few elements for the Elite are refused.
        b[PLAYER_REPRESENTATION..PLAYER_REPRESENTATION + 4].copy_from_slice(&3u32.to_le_bytes());
        assert!(set_player_unit_in(&mut b, 0x8000_1000, TagId(1), Players::MultiplayerElite).is_err());
        assert!(set_player_unit_in(&mut b, 0x8000_1000, TagId(1), Players::MultiplayerChief).is_ok());
    }

    #[test]
    fn the_players_arms_are_set_and_the_rest_of_the_element_kept() {
        let mut b = globals(0x8000_1000);
        let old = set_player_hands_in(&mut b, 0x8000_1000, TagId(0xe123_0050), Players::Campaign).unwrap();
        assert_eq!(old, [TagId(0), TagId(0)]);
        let mode = FourCC(*b"mode").as_u32();
        let hands = |b: &[u8], e: usize| {
            let at = 0x284 + e * PLAYER_REPRESENTATION_SIZE + REPRESENTATION_HANDS;
            (
                u32::from_le_bytes(b[at..at + 4].try_into().unwrap()),
                u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()),
            )
        };
        for e in [0, 1] {
            assert_eq!(hands(&b, e), (mode, 0xe123_0050));
            assert_eq!(unit(&b, e), (0, 0xe000_0010 + e as u32, 7));
        }
        for e in [2, 3] {
            assert_eq!(hands(&b, e), (0, 0));
        }
        assert!(set_player_hands_in(&mut b, 0x8000_2000, TagId(1), Players::Campaign).is_err());
    }

    #[test]
    fn a_block_outside_the_globals_or_too_short_is_refused() {
        let mut b = globals(0x8000_1000);
        assert!(set_player_unit_in(&mut b, 0x8000_2000, TagId(1), Players::Campaign).is_err());
        b[PLAYER_REPRESENTATION..PLAYER_REPRESENTATION + 4].copy_from_slice(&2u32.to_le_bytes());
        assert!(set_player_unit_in(&mut b, 0x8000_1000, TagId(1), Players::Multiplayer).is_err());
        assert!(set_player_unit_in(&mut b, 0x8000_1000, TagId(1), Players::Campaign).is_ok());
        b.truncate(0x284 + PLAYER_REPRESENTATION_SIZE);
        assert!(set_player_unit_in(&mut b, 0x8000_1000, TagId(1), Players::Campaign).is_err());
    }

    #[test]
    fn grenades_are_written_element_for_element_and_the_rest_kept() {
        let address: u32 = 0x8000_1000;
        let mut b = vec![0u8; 0x200 + 2 * GRENADE_SIZE];
        b[GRENADES..GRENADES + 4].copy_from_slice(&2u32.to_le_bytes());
        b[GRENADES + 4..GRENADES + 8].copy_from_slice(&(address + 0x200).to_le_bytes());
        for e in 0..2 {
            let at = 0x200 + e * GRENADE_SIZE;
            b[at..at + 2].copy_from_slice(&4i16.to_le_bytes());
            b[at + GRENADE_EQUIPMENT + 4..at + GRENADE_EQUIPMENT + 8]
                .copy_from_slice(&(0xe000_0010 + e as u32).to_le_bytes());
            b[at + GRENADE_PROJECTILE + 4..at + GRENADE_PROJECTILE + 8]
                .copy_from_slice(&(0xe000_0020 + e as u32).to_le_bytes());
        }
        let g = |m: i16, e: Option<u32>, p: Option<u32>| Grenade::<TagId> {
            maximum: m,
            equipment: e.map(TagId),
            projectile: p.map(TagId),
        };
        let n = set_grenades_in(
            &mut b,
            address,
            &[
                g(2, Some(0xe123_0001), Some(0xe123_0002)),
                g(3, None, Some(0xe123_0003)),
                g(9, Some(1u32), Some(1u32)),
            ],
        )
        .unwrap();
        assert_eq!(n, 2, "a third type has no element");
        let w = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let (e0, e1) = (0x200, 0x200 + GRENADE_SIZE);
        assert_eq!(i16::from_le_bytes([b[e0], b[e0 + 1]]), 2);
        assert_eq!(i16::from_le_bytes([b[e1], b[e1 + 1]]), 3);
        assert_eq!(
            (w(e0 + GRENADE_EQUIPMENT), w(e0 + GRENADE_EQUIPMENT + 4)),
            (FourCC(*b"eqip").as_u32(), 0xe123_0001)
        );
        assert_eq!(
            (w(e0 + GRENADE_PROJECTILE), w(e0 + GRENADE_PROJECTILE + 4)),
            (FourCC(*b"proj").as_u32(), 0xe123_0002)
        );
        assert_eq!(
            w(e1 + GRENADE_EQUIPMENT + 4),
            0xe000_0011,
            "no equipment: the base's stays"
        );
        assert_eq!(w(e1 + GRENADE_PROJECTILE + 4), 0xe123_0003);
        assert!(set_grenades_in(&mut b, address + 0x1000, &[]).is_err());
    }
}
