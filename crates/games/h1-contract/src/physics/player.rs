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
//! routines read (`0x4c133` to `0x4c2e4`, `0x4b170`), and is empty for a
//! `matg` whose block holds no element. It has no references or blocks of
//! its own in that span.

use super::{BlockField, Error, Resolve, Result, Words};

/// The part's name in errors.
pub const PART: &str = "player";
/// `matg +0x170`, the player information block.
pub const MATG_PLAYER_INFORMATION: usize = 0x170;
/// The element bytes kept: through `+0x84`.
pub const LEN: usize = 0x88;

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
    pub stun_movement_penalty: f32,
    pub stun_jumping_penalty: f32,
}

/// The part, read: `None` for an empty part.
pub fn read(d: &[u8]) -> Result<Option<Player>> {
    if d.is_empty() {
        return Ok(None);
    }
    if d.len() != LEN {
        return Err(if d.len() < LEN {
            Error::TooShort { part: PART, len: d.len(), need: LEN }
        } else {
            Error::TooLong { part: PART, len: d.len(), need: LEN }
        });
    }
    let w = Words(d);
    Ok(Some(Player {
        walking_speed: w.f32(WALKING_SPEED),
        double_speed: w.f32(DOUBLE_SPEED),
        run: w.vec3(RUN),
        run_acceleration: w.f32(RUN_ACCELERATION),
        sneak: w.vec3(SNEAK),
        sneak_acceleration: w.f32(SNEAK_ACCELERATION),
        airborne_acceleration: w.f32(AIRBORNE_ACCELERATION),
        stun_movement_penalty: w.f32(STUN_MOVEMENT_PENALTY),
        stun_jumping_penalty: w.f32(STUN_JUMPING_PENALTY),
    }))
}

/// The part from a `matg` tag's data: the first element's head, or empty
/// when the `matg` is too short to hold the block or the block is empty.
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
    Ok(elements.to_vec())
}
