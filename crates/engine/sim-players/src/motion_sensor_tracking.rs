//! The shared track list on a local player's motion sensor.

use guest_layout::Datum;

/// Player and non-player tracks share these slots.
pub const TRACK_CAPACITY: i32 = 16;

/// Non-player tracks follow the player tracks.
pub fn next_non_player_slot(player_count: i32, non_player_count: i32) -> i32 {
    player_count.wrapping_add(non_player_count)
}

pub trait NonPlayerTracks {
    type Error;

    fn candidate(&mut self) -> Result<Datum, Self::Error>;
    fn set_track(&mut self, slot: i32, object: Datum) -> Result<(), Self::Error>;
    fn non_player_count(&mut self) -> Result<i32, Self::Error>;
    fn set_non_player_count(&mut self, count: i32) -> Result<(), Self::Error>;
}

/// Append the candidate when there is room. Read it only once a slot is
/// available, and update the count only after storing the track.
pub fn add_non_player_object<T: NonPlayerTracks>(
    tracks: &mut T,
    slot: i32,
) -> Result<(), T::Error> {
    if slot < TRACK_CAPACITY {
        let object = tracks.candidate()?;
        tracks.set_track(slot, object)?;
        let count = tracks.non_player_count()?;
        tracks.set_non_player_count(count.wrapping_add(1))?;
    }
    Ok(())
}
