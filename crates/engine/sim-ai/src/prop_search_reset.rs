//! Forgetting an actor's search for a prop (`25c4e0`): the search state of the
//! reference's track, if it has one, and the search flags of its prop.

use crate::l2::NONE;

/// The bytes of a track's block the reset stores, by their offset in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum TrackByte {
    At4c = 0x4c,
    At68 = 0x68,
    At69 = 0x69,
    At6c = 0x6c,
    At6d = 0x6d,
    At88 = 0x88,
}

/// The halfwords of a track's block the reset clears, by their offset in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum TrackWord {
    At70 = 0x70,
    At8a = 0x8a,
    At90 = 0x90,
}

/// The bytes of a prop the reset clears, by their offset in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PropByte {
    At32 = 0x32,
    At33 = 0x33,
    At34 = 0x34,
}

/// A prop reference with the track and the prop it names.
pub trait SearchRecords {
    type Error;

    /// The reference's track, or [`NONE`].
    fn track(&mut self) -> Result<u32, Self::Error>;
    /// Selects the track's record. False when there is none at its place.
    fn open_track(&mut self, track: u32) -> Result<bool, Self::Error>;
    /// Selects the block in the open track. False when there is none.
    fn open_track_block(&mut self) -> bool;
    fn store_track_byte(&mut self, field: TrackByte, value: u8) -> Result<(), Self::Error>;
    fn clear_track_word(&mut self, field: TrackWord) -> Result<(), Self::Error>;

    /// The reference's prop.
    fn prop(&mut self) -> Result<u32, Self::Error>;
    fn open_prop(&mut self, prop: u32) -> Result<(), Self::Error>;
    fn clear_prop_byte(&mut self, field: PropByte) -> Result<(), Self::Error>;
}

pub fn reset_prop_search<R: SearchRecords>(records: &mut R) -> Result<(), R::Error> {
    let track = records.track()?;
    if track != NONE && records.open_track(track)? && records.open_track_block() {
        records.store_track_byte(TrackByte::At68, 0)?;
        records.store_track_byte(TrackByte::At69, 0)?;
        records.store_track_byte(TrackByte::At4c, 0)?;
        records.clear_track_word(TrackWord::At70)?;
        records.store_track_byte(TrackByte::At6c, 1)?;
        records.store_track_byte(TrackByte::At6d, 1)?;
        records.store_track_byte(TrackByte::At88, 0)?;
        records.clear_track_word(TrackWord::At90)?;
        records.clear_track_word(TrackWord::At8a)?;
    }
    let prop = records.prop()?;
    records.open_prop(prop)?;
    records.clear_prop_byte(PropByte::At32)?;
    records.clear_prop_byte(PropByte::At33)?;
    records.clear_prop_byte(PropByte::At34)
}
