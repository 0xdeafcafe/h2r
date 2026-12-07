//! The `tail` part: what the vehicle update's common tail and end
//! (`0x39450`, docs/games/h1/physics.md, "Vehicle step") read beyond the
//! `vehicle` and `phys` parts. Each word comes from a different tag, so
//! the part is a small layout of its own; the suspension animations keep
//! Halo 1's bytes.
//!
//! | Part | Bytes | Halo 1 source |
//! |---|---|---|
//! | `+0x00` | `u32` [`flag`] bits | which of the references the routines test against none (`-1`) name a tag |
//! | `+0x04` | `f32` | the falling damage element's `+0x8c`, the speed the rider damage tests (`0x39bce`) |
//! | `+0x08` | `u32` | the count of suspension animations |
//! | `+0x0c` | [`SUSPENSION_LEN`] each | the animation graph's vehicle element 0's suspension animations (`antr +0x24` block, element `+0x68` block), as Halo 1 wrote them |
//!
//! The words' roles are the routines' that read them (**E**); their names
//! the tag definitions' (**S**).

use super::{BlockField, Error, NULL_ID, Resolve, Result, Words};

/// The part's name in errors.
pub const PART: &str = "tail";
/// Bytes before the suspension animations.
pub const HEAD_LEN: usize = 0x0c;
/// `+0x00`, `u32`: [`flag`] bits.
pub const FLAGS: usize = 0x00;
/// `+0x04`, `f32`: the terminal velocity.
pub const TERMINAL_VELOCITY: usize = 0x04;
/// `+0x08`, `u32`: the suspension animation count.
pub const COUNT: usize = 0x08;
/// Bytes of one suspension animation (`0x36ac5`: index times `0x14`).
pub const SUSPENSION_LEN: usize = 0x14;

/// The `vehi` references' id words the tail tests against -1 (**E**).
pub mod vehi {
    /// `+0x3bc`: the suspension sound (`0x36c60`).
    pub const SUSPENSION_SOUND: usize = 0x3bc;
    /// `+0x3cc`: the crash sound (`0x3757e`, `0x376df`).
    pub const CRASH_SOUND: usize = 0x3cc;
    /// `+0x3dc`: the material effects (`0x37373`).
    pub const MATERIAL_EFFECTS: usize = 0x3dc;
    /// `+0x3ec`: the effect the hover thrusters play (`0x36d5b`).
    pub const EFFECT: usize = 0x3ec;
    /// The bytes a `vehi` holds through the last of them.
    pub const END: usize = 0x3f0;
}

/// `obje +0x44`: the animation graph's id word (`0x36a28`, `0x39c68`).
pub const GRAPH: usize = 0x44;

/// The animation graph (`antr`) words `0x369f0` reads (**E**).
pub mod antr {
    /// `+0x24`: the vehicles block (count, then address at `+0x28`).
    pub const VEHICLES: usize = 0x24;
    /// The bytes of a vehicle element the routine reads: through its
    /// suspension block field.
    pub const VEHICLE_HEAD: usize = 0x74;
    /// A vehicle element's `+0x68`: the suspension animations block.
    pub const SUSPENSION: usize = 0x68;
}

/// The globals (`matg`) words the vehicle update reads through
/// `[[0x39be4c] + 0x18c]`, the falling damage block's first element (**E**).
pub mod matg {
    /// `+0x188`: the falling damage block (its address at `+0x18c`).
    pub const FALLING_DAMAGE: usize = 0x188;
    /// The bytes of the element the routines read: through `+0x8c`.
    pub const ELEMENT_HEAD: usize = 0x90;
    /// `+0x38`: the damage each rider takes (`0x39c13`).
    pub const RIDERS: usize = 0x38;
    /// `+0x48`: the damage a crash deals the vehicle (`0x37576`).
    pub const CRASH: usize = 0x48;
    /// `+0x8c`: the fall speed past which the riders take it (`0x39bce`).
    pub const TERMINAL_VELOCITY: usize = 0x8c;
}

/// Bits of the part's [`FLAGS`] word: each reference names a tag.
pub mod flag {
    pub const SUSPENSION_SOUND: u32 = 1 << 0;
    pub const CRASH_SOUND: u32 = 1 << 1;
    pub const MATERIAL_EFFECTS: u32 = 1 << 2;
    pub const EFFECT: u32 = 1 << 3;
    pub const GRAPH: u32 = 1 << 4;
    pub const RIDER_DAMAGE: u32 = 1 << 5;
    pub const CRASH_DAMAGE: u32 = 1 << 6;
    /// The bits a part may hold.
    pub const ALL: u32 = (1 << 7) - 1;
}

/// One suspension animation: a mass point and the graph animation its
/// compression drives (`0x36acb..0x36b4f`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Suspension {
    /// `+0x00`, `i16`: the `phys` mass point; out of range skips it.
    pub point: i16,
    /// `+0x02`, `i16`: the animation; -1 skips it.
    pub animation: i16,
    /// `+0x04`, `f32`: the ground depth at full extension.
    pub extension: f32,
    /// `+0x08`, `f32`: the ground depth at full compression.
    pub compression: f32,
}

/// The `tail` part, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TailWords {
    /// `vehi +0x3bc` names a sound.
    pub suspension_sound: bool,
    /// `vehi +0x3cc` names a sound.
    pub crash_sound: bool,
    /// `vehi +0x3dc` names material effects.
    pub material_effects: bool,
    /// `vehi +0x3ec` names an effect.
    pub effect: bool,
    /// `obje +0x44` names an animation graph.
    pub graph: bool,
    /// The graph's vehicle element 0's suspension animations (none when the
    /// graph has no vehicle element).
    pub suspension: Vec<Suspension>,
    /// The falling damage element's `+0x38` names a damage effect.
    pub rider_damage: bool,
    /// Its `+0x48` names a damage effect.
    pub crash_damage: bool,
    /// Its `+0x8c`.
    pub terminal_velocity: f32,
}

impl TailWords {
    /// Reads the part.
    pub fn read(d: &[u8]) -> Result<Self> {
        if d.len() < HEAD_LEN {
            return Err(Error::TooShort { part: PART, len: d.len(), need: HEAD_LEN });
        }
        let w = Words(d);
        let n = w.u32(COUNT) as usize;
        let need = n
            .checked_mul(SUSPENSION_LEN)
            .and_then(|b| b.checked_add(HEAD_LEN))
            .ok_or(Error::Block { part: PART, at: COUNT, why: "its count overflows" })?;
        if d.len() < need {
            return Err(Error::TooShort { part: PART, len: d.len(), need });
        }
        if d.len() > need {
            return Err(Error::TooLong { part: PART, len: d.len(), need });
        }
        let flags = w.u32(FLAGS);
        if flags & !flag::ALL != 0 {
            return Err(Error::Block { part: PART, at: FLAGS, why: "a flag bit the part does not define" });
        }
        let suspension = d[HEAD_LEN..]
            .chunks(SUSPENSION_LEN)
            .map(|s| {
                let s = Words(s);
                Suspension { point: s.i16(0), animation: s.i16(2), extension: s.f32(4), compression: s.f32(8) }
            })
            .collect();
        Ok(TailWords {
            suspension_sound: flags & flag::SUSPENSION_SOUND != 0,
            crash_sound: flags & flag::CRASH_SOUND != 0,
            material_effects: flags & flag::MATERIAL_EFFECTS != 0,
            effect: flags & flag::EFFECT != 0,
            graph: flags & flag::GRAPH != 0,
            suspension,
            rider_damage: flags & flag::RIDER_DAMAGE != 0,
            crash_damage: flags & flag::CRASH_DAMAGE != 0,
            terminal_velocity: w.f32(TERMINAL_VELOCITY),
        })
    }
}

fn id(d: &[u8], at: usize) -> u32 {
    Words(d).u32(at)
}

/// The part from a `vehi`'s data (`object`), the animation graph it
/// names (`graph`, `None` for none) and the map's `matg`; `resolve` gives a
/// block's elements. The globals must hold a falling damage element: the
/// update dereferences the block's address unchecked.
pub fn part(object: &[u8], graph: Option<&[u8]>, matg: &[u8], resolve: &Resolve<'_>) -> Result<Vec<u8>> {
    if object.len() < vehi::END {
        return Err(Error::TooShort { part: PART, len: object.len(), need: vehi::END });
    }
    let mut flags = 0;
    for (at, bit) in [
        (vehi::SUSPENSION_SOUND, flag::SUSPENSION_SOUND),
        (vehi::CRASH_SOUND, flag::CRASH_SOUND),
        (vehi::MATERIAL_EFFECTS, flag::MATERIAL_EFFECTS),
        (vehi::EFFECT, flag::EFFECT),
    ] {
        if id(object, at) != NULL_ID {
            flags |= bit;
        }
    }
    let mut suspension: &[u8] = &[];
    if id(object, GRAPH) != NULL_ID {
        flags |= flag::GRAPH;
        if let Some(g) = graph {
            suspension = suspension_of(g, resolve)?;
        }
    }

    let field = BlockField::read(matg, matg::FALLING_DAMAGE).ok_or(Error::TooShort {
        part: PART,
        len: matg.len(),
        need: matg::FALLING_DAMAGE + super::BLOCK_LEN,
    })?;
    if field.count == 0 {
        return Err(Error::Block { part: PART, at: matg::FALLING_DAMAGE, why: "matg holds no falling damage element" });
    }
    let first = BlockField { count: 1, address: field.address };
    let falling = resolve(first, matg::ELEMENT_HEAD).ok_or(Error::Block {
        part: PART,
        at: matg::FALLING_DAMAGE,
        why: "matg's falling damage element does not resolve",
    })?;
    if falling.len() < matg::ELEMENT_HEAD {
        return Err(Error::Block { part: PART, at: matg::FALLING_DAMAGE, why: "matg's falling damage element is short" });
    }
    if id(falling, matg::RIDERS) != NULL_ID {
        flags |= flag::RIDER_DAMAGE;
    }
    if id(falling, matg::CRASH) != NULL_ID {
        flags |= flag::CRASH_DAMAGE;
    }

    let mut d = vec![0u8; HEAD_LEN];
    d[FLAGS..FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
    d[TERMINAL_VELOCITY..TERMINAL_VELOCITY + 4]
        .copy_from_slice(&falling[matg::TERMINAL_VELOCITY..matg::TERMINAL_VELOCITY + 4]);
    let n = (suspension.len() / SUSPENSION_LEN) as u32;
    d[COUNT..COUNT + 4].copy_from_slice(&n.to_le_bytes());
    d.extend_from_slice(suspension);
    Ok(d)
}

/// The suspension animations of the graph `g`'s vehicle element 0: none
/// when the graph has no vehicle element (`0x36a4a`, `0x36a55`).
fn suspension_of<'a>(g: &[u8], resolve: &Resolve<'a>) -> Result<&'a [u8]> {
    let Some(vehicles) = BlockField::read(g, antr::VEHICLES) else {
        return Err(Error::TooShort { part: PART, len: g.len(), need: antr::VEHICLES + super::BLOCK_LEN });
    };
    if vehicles.count == 0 || vehicles.address == 0 {
        return Ok(&[]);
    }
    let first = BlockField { count: 1, address: vehicles.address };
    let element = resolve(first, antr::VEHICLE_HEAD).ok_or(Error::Block {
        part: PART,
        at: antr::VEHICLES,
        why: "the graph's vehicle element does not resolve",
    })?;
    let field = BlockField::read(element, antr::SUSPENSION).ok_or(Error::Block {
        part: PART,
        at: antr::VEHICLES,
        why: "the graph's vehicle element is short",
    })?;
    if field.count == 0 {
        return Ok(&[]);
    }
    let elements = resolve(field, SUSPENSION_LEN).ok_or(Error::Block {
        part: PART,
        at: antr::VEHICLES,
        why: "the graph's suspension animations do not resolve",
    })?;
    if elements.len() != field.count as usize * SUSPENSION_LEN {
        return Err(Error::Block { part: PART, at: antr::VEHICLES, why: "the suspension animations are not count times the stride" });
    }
    Ok(elements)
}
