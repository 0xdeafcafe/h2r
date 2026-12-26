//! Updates to per-player, per-playlist leaderboard statistics.

#[derive(Clone, Copy)]
pub struct StatisticSlot {
    pub player: u32,
    pub hopper: u32,
    pub statistic: u32,
}

/// Access to statistic bounds and the recorded value. Reads and writes may
/// fail, so only request a field when the update needs it.
pub trait Statistics {
    type Error;

    fn is_set(&mut self, slot: StatisticSlot) -> Result<bool, Self::Error>;
    fn minimum(&mut self, statistic: u32) -> Result<i32, Self::Error>;
    fn maximum(&mut self, statistic: u32) -> Result<i32, Self::Error>;
    fn value_before_update(
        &mut self,
        slot: StatisticSlot,
        candidate: i32,
    ) -> Result<i32, Self::Error>;
    fn set_value(&mut self, slot: StatisticSlot, value: i32) -> Result<(), Self::Error>;
}

/// Retain the greater of the recorded value and the bounded observation.
/// An unset statistic is left unset.
pub fn set_maximum<S: Statistics>(
    statistics: &mut S,
    slot: StatisticSlot,
    observation: i32,
) -> Result<(), S::Error> {
    if !statistics.is_set(slot)? {
        return Ok(());
    }

    let minimum = statistics.minimum(slot.statistic)?;
    let candidate = if observation < minimum {
        minimum
    } else {
        observation.min(statistics.maximum(slot.statistic)?)
    };

    if candidate > statistics.value_before_update(slot, candidate)? {
        statistics.set_value(slot, candidate)?;
    }
    Ok(())
}
