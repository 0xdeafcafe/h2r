//! The `player` part: the head of the map's `matg` player information
//! element, the words Halo 1's biped step reads for a player's biped and a
//! player's jump. The step reaches the element through the game globals
//! cell (`mov ecx,[0x39be4c]; mov ecx,[ecx+0x174]` at `0x4c14f`, **E**):
//! the elements' address of the block whose count is at `matg +0x170`
//! (**S**: the cell holds the `matg` tag data, as the materials block at
//! `+0x194` and the falling damage block at `+0x188` the vehicle update
//! reads through it agree).
//!
//! The part keeps the element's first [`LEN`] bytes, every word the biped
//! routines read (`0x4c133` to `0x4c2e4`, `0x4b170`) and a player's grenade
//! release (`0x40320`), and is empty for a
//! `matg` whose block holds no element. It has no references or blocks of
//! its own in that span.
//!
//! A non-empty part is [`FULL`] bytes: the head, a word of [`HAS`] bits,
//! then two rows that are zero when their block is empty:
//!
//! - the first `matg` difficulty element's (`+0x11c`) row at
//!   [`DIFFICULTY_SPEED_VARIANCE`]: four `f32`, one per difficulty, the
//!   biped speed variance `0xfaed0` reads;
//! - the first `matg` falling damage element's (`+0x188`) words at
//!   [`FALLING_TERMINAL`]: the terminal speed and the harmful landing
//!   speeds `0x4b820` reads (`[[0x39be4c] +0x18c] +0x90`, `+0x94`, **E**).
//!
//! | Bytes | Holds |
//! |---|---|
//! | `0..LEN` | the player information element's head |
//! | `LEN..+4` | [`HAS`] bits |
//! | `VARIANCE_AT..+0x10` | the difficulty element's `+0x80..+0x90` |
//! | `FALLING_AT..+0xc` | the falling damage element's `+0x8c..+0x98` |

use super::{BlockField, Error, Resolve, Result, Words};

/// The part's name in errors.
pub const PART: &str = "player";
/// `matg +0x170`, the player information block.
pub const MATG_PLAYER_INFORMATION: usize = 0x170;
/// The element bytes kept: through `+0x84`.
pub const LEN: usize = 0x88;
/// `matg +0x11c`, the difficulty block.
pub const MATG_DIFFICULTY: usize = 0x11c;
/// The difficulty element's speed variance row: one `f32` per difficulty.
pub const DIFFICULTY_SPEED_VARIANCE: usize = 0x80;
/// The row's bytes.
pub const VARIANCE_LEN: usize = 0x10;
/// `matg +0x188`, the falling damage block.
pub const MATG_FALLING_DAMAGE: usize = 0x188;
/// The falling damage element's terminal speed, then the harmful landing
/// speeds' two bounds.
pub const FALLING_TERMINAL: usize = 0x8c;
/// The falling words' bytes.
pub const FALLING_LEN: usize = 0xc;
/// The [`HAS`] bits: which rows the part holds.
pub mod has {
    pub const VARIANCE: u32 = 1;
    pub const FALLING: u32 = 2;
}
/// Where the [`has`] bits sit.
pub const HAS: usize = LEN;
/// Where the speed variance row sits.
pub const VARIANCE_AT: usize = HAS + 4;
/// Where the falling words sit.
pub const FALLING_AT: usize = VARIANCE_AT + VARIANCE_LEN;
/// A non-empty part's bytes.
pub const FULL: usize = FALLING_AT + FALLING_LEN;

/// `+0x2c`: the forward speed in the animation's walking state.
pub const WALKING_SPEED: usize = 0x2c;
/// `+0x30`: the double speed cheat's multiplier.
pub const DOUBLE_SPEED: usize = 0x30;
/// `+0x34`, `+0x38`, `+0x3c`: run forward, backward, sideways.
pub const RUN: usize = 0x34;
/// `+0x40`.
pub const RUN_ACCELERATION: usize = 0x40;
/// `+0x44`, `+0x48`, `+0x4c`: sneak forward, backward, sideways.
pub const SNEAK: usize = 0x44;
/// `+0x50`.
pub const SNEAK_ACCELERATION: usize = 0x50;
/// `+0x54`.
pub const AIRBORNE_ACCELERATION: usize = 0x54;
/// `+0x68`, `+0x6c`, `+0x70`: where a player's grenade leaves, from the
/// head along the aim, the side and the up (`0x40473` to `0x40506`).
pub const GRENADE_ORIGIN: usize = 0x68;
/// `+0x80`: the speed lost per unit of stun.
pub const STUN_MOVEMENT_PENALTY: usize = 0x80;
/// `+0x84`: the jump lost per unit of stun (`0x4b170`).
pub const STUN_JUMPING_PENALTY: usize = 0x84;

/// The player information's words, per tick in Halo 1's units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Player {
    pub walking_speed: f32,
    pub double_speed: f32,
    pub run: [f32; 3],
    pub run_acceleration: f32,
    pub sneak: [f32; 3],
    pub sneak_acceleration: f32,
    pub airborne_acceleration: f32,
    pub grenade_origin: [f32; 3],
    pub stun_movement_penalty: f32,
    pub stun_jumping_penalty: f32,
    /// The difficulty element's speed variance row (`+0x80`), one per
    /// difficulty; `None` for a `matg` with no difficulty element.
    pub speed_variance: Option<[f32; 4]>,
    /// The falling damage element's terminal speed and harmful landing
    /// speeds; `None` for a `matg` with no falling damage element.
    pub falling: Option<Falling>,
}

/// The falling damage words `0x4b820` reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Falling {
    /// `+0x8c`.
    pub terminal: f32,
    /// `+0x90`, `+0x94`: where falling damage starts, and where it is whole.
    pub harmful: [f32; 2],
}

/// The part, read: `None` for an empty part.
pub fn read(d: &[u8]) -> Result<Option<Player>> {
    if d.is_empty() {
        return Ok(None);
    }
    if d.len() < FULL {
        return Err(Error::TooShort { part: PART, len: d.len(), need: FULL });
    }
    if d.len() > FULL {
        return Err(Error::TooLong { part: PART, len: d.len(), need: FULL });
    }
    let w = Words(d);
    let bits = w.u32(HAS);
    Ok(Some(Player {
        walking_speed: w.f32(WALKING_SPEED),
        double_speed: w.f32(DOUBLE_SPEED),
        run: w.vec3(RUN),
        run_acceleration: w.f32(RUN_ACCELERATION),
        sneak: w.vec3(SNEAK),
        sneak_acceleration: w.f32(SNEAK_ACCELERATION),
        airborne_acceleration: w.f32(AIRBORNE_ACCELERATION),
        grenade_origin: w.vec3(GRENADE_ORIGIN),
        stun_movement_penalty: w.f32(STUN_MOVEMENT_PENALTY),
        stun_jumping_penalty: w.f32(STUN_JUMPING_PENALTY),
        speed_variance: (bits & has::VARIANCE != 0).then(|| [0, 4, 8, 12].map(|i| w.f32(VARIANCE_AT + i))),
        falling: (bits & has::FALLING != 0).then(|| Falling {
            terminal: w.f32(FALLING_AT),
            harmful: [w.f32(FALLING_AT + 4), w.f32(FALLING_AT + 8)],
        }),
    }))
}

/// The part from a `matg` tag's data: the first element's head, then the
/// [`HAS`] bits and the first difficulty and falling damage elements' rows
/// (zero for an empty block); empty when the `matg` is too short to hold
/// the player block or that block is empty.
pub fn part(matg: &[u8], resolve: &Resolve<'_>) -> Result<Vec<u8>> {
    let Some(field) = BlockField::read(matg, MATG_PLAYER_INFORMATION) else {
        return Ok(Vec::new());
    };
    if field.count == 0 {
        return Ok(Vec::new());
    }
    let elements = resolve(BlockField { count: 1, ..field }, LEN).ok_or(Error::Block {
        part: PART,
        at: MATG_PLAYER_INFORMATION,
        why: "matg's player information does not resolve",
    })?;
    if elements.len() != LEN {
        return Err(Error::Block { part: PART, at: MATG_PLAYER_INFORMATION, why: "matg's player information is short" });
    }
    let mut part = vec![0; FULL];
    part[..LEN].copy_from_slice(elements);
    let mut bits = 0;
    let rows = [
        (MATG_DIFFICULTY, DIFFICULTY_SPEED_VARIANCE, VARIANCE_LEN, VARIANCE_AT, has::VARIANCE, "matg's difficulty"),
        (MATG_FALLING_DAMAGE, FALLING_TERMINAL, FALLING_LEN, FALLING_AT, has::FALLING, "matg's falling damage"),
    ];
    for (at, from, len, to, bit, what) in rows {
        let Some(field) = BlockField::read(matg, at).filter(|f| f.count != 0) else { continue };
        let need = from + len;
        let short = Error::Block { part: PART, at, why: what };
        let element = resolve(BlockField { count: 1, ..field }, need).ok_or(short)?;
        if element.len() != need {
            return Err(Error::Block { part: PART, at, why: what });
        }
        part[to..to + len].copy_from_slice(&element[from..]);
        bits |= bit;
    }
    part[HAS..HAS + 4].copy_from_slice(&u32::to_le_bytes(bits));
    Ok(part)
}
