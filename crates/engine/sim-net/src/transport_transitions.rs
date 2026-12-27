//! A transport listener has three handlers sharing a single context.
//! The table publishes the listener only after all four fields are in place.

/// A pending registration supplies each handler when its slot is filled.
/// Implementations may expose shared storage for the count and columns.
pub trait Registration {
    type Error;

    fn count(&mut self) -> Result<u32, Self::Error>;
    fn store_startup(&mut self, slot: u32) -> Result<(), Self::Error>;
    fn store_shutdown(&mut self, slot: u32) -> Result<(), Self::Error>;
    fn store_reset(&mut self, slot: u32) -> Result<(), Self::Error>;
    fn store_context(&mut self, slot: u32) -> Result<(), Self::Error>;
    fn publish(&mut self, count: u32) -> Result<(), Self::Error>;
}

pub fn register<R: Registration>(listener: &mut R) -> Result<(), R::Error> {
    let slot = listener.count()?;
    listener.store_startup(slot)?;
    let slot = listener.count()?;
    listener.store_shutdown(slot)?;
    let slot = listener.count()?;
    listener.store_reset(slot)?;
    let slot = listener.count()?;
    listener.store_context(slot)?;
    let count = listener.count()?;
    listener.publish(count.wrapping_add(1))
}
