//! Ordering for the local player's HUD message list.

/// The fields used to sort two messages. Read the used flags and insertion
/// order only when the comparison needs them.
pub trait MessagePair {
    type Error;

    fn second_is_used(&mut self) -> Result<bool, Self::Error>;
    fn first_is_used(&mut self) -> Result<bool, Self::Error>;
    fn second_tick(&mut self) -> Result<i32, Self::Error>;
    fn first_tick(&mut self) -> Result<i32, Self::Error>;
    fn first_insertion_order(&mut self) -> Result<u8, Self::Error>;
    fn second_insertion_order(&mut self) -> Result<u8, Self::Error>;
}

/// A signed sort result represented by its two terms. Keeping the terms
/// also preserves the difference across a tick counter wrap.
pub struct Comparison {
    pub minuend: i32,
    pub subtrahend: i32,
}

impl Comparison {
    /// Negative sorts the first slot earlier, positive sorts it later.
    pub fn difference(&self) -> i32 {
        self.minuend.wrapping_sub(self.subtrahend)
    }
}

/// Put a used second slot ahead of an unused first slot. Otherwise compare
/// descending game tick, then descending unsigned insertion order.
pub fn compare_messages<P: MessagePair>(pair: &mut P) -> Result<Comparison, P::Error> {
    if pair.second_is_used()? && !pair.first_is_used()? {
        return Ok(Comparison {
            minuend: 1,
            subtrahend: 0,
        });
    }

    let second = pair.second_tick()?;
    let first = pair.first_tick()?;
    if second != first {
        return Ok(Comparison {
            minuend: second,
            subtrahend: first,
        });
    }

    let first = pair.first_insertion_order()?;
    let second = pair.second_insertion_order()?;
    Ok(Comparison {
        minuend: i32::from(second),
        subtrahend: i32::from(first),
    })
}
