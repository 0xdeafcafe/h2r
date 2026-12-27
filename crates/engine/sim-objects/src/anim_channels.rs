//! A unit's animation channels, read in place from its body
//! (docs/engine/sim-world/sim-world-design.md, slice K2): two blocks the body names
//! by signed offsets from its start.
//!
//! - The **animation block** (the core's `animation_manager` offset): three
//!   channels at `+0x00`, `+0x20` and `+0x40`, and the names and flags the
//!   state update compares them with ([`block`]).
//! - The **channels block** ([`UnitPart::CHANNELS_OFFSET`](crate::unit_part)):
//!   a flags byte at `+0` and three channels, each `0x20` bytes, at `+0x9c`,
//!   `+0xbc` and `+0xdc` ([`LIMITS_CHANNELS`]).
//!
//! A [`Channel`] is a body offset; its fields decode from the record. The
//! game's "channel plays" test is [`Channel::plays`].

use guest_layout::Datum;

use crate::ObjectRecord;

/// The "no name" word of a channel and of the animation names.
pub const NONE: u32 = u32::MAX;

/// The offsets inside the animation block.
pub mod block {
    /// The first, second and third channel.
    pub const CHANNELS: [usize; 3] = [0x00, 0x20, 0x40];
    /// The block's flag byte: bit 0 stops the update's later steps.
    pub const FLAGS: usize = 0x6c;
    /// The block's byte whose bit 0 `1ccba0` is skipped by.
    pub const HELD: usize = 0x6e;
    /// The word the update tests against `-1` (`1ce180` and `10ee20` need
    /// it set).
    pub const TICKS: usize = 0x68;
    /// The state name the block plays now (`A`) and the overlay it plays
    /// (`B`), and the two it was asked for.
    pub const NAME_A: usize = 0x70;
    pub const NAME_B: usize = 0x7c;
    /// The words `1ce180` is given (`+0x74` in `ecx`, `+0x78` in `edx`).
    pub const WORD_74: usize = 0x74;
    pub const WORD_78: usize = 0x78;
}

/// The channels of the channels block: the first, second and third the
/// state update steps, as offsets from the block.
pub const LIMITS_CHANNELS: [usize; 3] = [0xdc, 0x9c, 0xbc];

/// Fields consulted after the channel's graph tag. Inactive channels can
/// have an absent tail, so callers supply the fields on demand.
#[derive(Clone, Copy)]
pub enum Playback {
    Index,
    Playing,
    State,
}

pub const PLAYING: u8 = 1;
pub const STOPPED_OR_ENDED: u8 = 1 | 8;

fn plays<E>(tag: u32, mut read: impl FnMut(Playback) -> Result<u32, E>) -> Result<bool, E> {
    Ok(tag != NONE
        && read(Playback::Index)? != u32::from(u16::MAX)
        && read(Playback::Playing)? as u8 & PLAYING != 0
        && read(Playback::State)? as u8 & STOPPED_OR_ENDED == 0)
}

/// The action channel belongs to the pose. Its started bit is
/// meaningful only when the channel itself is playing.
#[derive(Clone, Copy)]
pub enum OverlayField {
    Action(Playback),
    PoseFlags,
}

pub fn running_damage_overlay<E>(
    action_tag: u32,
    mut read: impl FnMut(OverlayField) -> Result<u32, E>,
) -> Result<bool, E> {
    Ok(plays(action_tag, |field| read(OverlayField::Action(field)))?
        && read(OverlayField::PoseFlags)? & 0x80 != 0)
}

/// One channel: the body offset of its first byte. Offsets inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel(pub usize);

impl Channel {
    /// The animation's name (`-1` none).
    pub fn name(self, r: &ObjectRecord) -> u32 {
        r.body_u32(self.0)
    }
    /// The word at `+6` (`0xffff` none).
    pub fn word6(self, r: &ObjectRecord) -> u16 {
        r.body_u16(self.0 + 6)
    }
    /// The definition the channel plays (`+8`).
    pub fn definition(self, r: &ObjectRecord) -> u32 {
        r.body_u32(self.0 + 8)
    }
    /// The flag byte at `+0x11`: the update tests bits 0, 1, 3 and 4 of it.
    pub fn flags_a(self, r: &ObjectRecord) -> u8 {
        r.body_u8(self.0 + 0x11)
    }
    pub fn set_flags_a(self, r: &mut ObjectRecord, v: u8) {
        r.set_body_u8(self.0 + 0x11, v)
    }
    /// The flag word at `+0x12`: bit 0 is the channel's live bit; the
    /// update also tests bits 1 and 14.
    pub fn flags_b(self, r: &ObjectRecord) -> u16 {
        r.body_u16(self.0 + 0x12)
    }
    /// The byte at `+0x12` alone.
    pub fn live_byte(self, r: &ObjectRecord) -> u8 {
        r.body_u8(self.0 + 0x12)
    }
    /// The signed notice count (`+0x14`) and its argument (`+0x16`).
    pub fn notice(self, r: &ObjectRecord) -> (u16, u16) {
        (r.body_u16(self.0 + 0x14), r.body_u16(self.0 + 0x16))
    }

    /// Whether the channel has a name and a clip: its name is not `-1` and
    /// its word at `+6` is not `0xffff`.
    pub fn named(self, r: &ObjectRecord) -> bool {
        self.name(r) != NONE && self.word6(r) != 0xffff
    }

    /// The test retail makes after each channel's update: the channel is
    /// named, live (`+0x12` bit 0), and not held back (`+0x11 & 9 == 0`).
    /// Reads in retail's order, stopping where it stops.
    pub fn plays(self, r: &ObjectRecord) -> bool {
        let Ok(active) = plays(self.name(r), |field| Ok::<_, std::convert::Infallible>(match field {
            Playback::Index => self.word6(r).into(),
            Playback::Playing => self.live_byte(r).into(),
            Playback::State => self.flags_a(r).into(),
        }));
        active
    }
}

/// What the state update reads of a unit's channels: the three channels of
/// the channels block, in the order the update steps them, and the flag
/// byte; `None` for a body that names no channels block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channels {
    pub flags: u8,
    pub channels: [ChannelState; 3],
}

/// One channel's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelState {
    pub name: u32,
    pub definition: u32,
    pub live: bool,
    pub plays: bool,
}

impl Channels {
    /// The channels of the unit body `r`, from its channels-block offset.
    pub fn read(r: &ObjectRecord) -> Option<Self> {
        let at = r.body_offset(crate::unit_part::BODY_OFFSET + crate::unit_part::UnitPart::CHANNELS_OFFSET.offset as usize)?;
        let state = |c: usize| {
            let ch = Channel(at + c);
            ChannelState { name: ch.name(r), definition: ch.definition(r), live: ch.live_byte(r) & 1 != 0, plays: ch.plays(r) }
        };
        Some(Self { flags: r.body_u8(at), channels: LIMITS_CHANNELS.map(state) })
    }
}

/// The datum a body's first word holds (the object's definition).
pub fn definition_of(r: &ObjectRecord) -> Datum {
    r.field(crate::ObjectCore::DEFINITION)
}
