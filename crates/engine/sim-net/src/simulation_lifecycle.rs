//! Lifecycle queries and transitions for the simulation world.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldMode {
    Inactive,
    Local,
    SynchronousServer,
    SynchronousClient,
    DistributedServer,
    DistributedClient,
    Unknown,
}

impl WorldMode {
    pub fn is_authority(self) -> bool {
        !matches!(self, Self::SynchronousClient | Self::DistributedClient)
    }
}

/// Read the end latch only while the simulation is initialized.
pub fn aborted<E>(initialized: bool, ended: impl FnOnce() -> Result<bool, E>) -> Result<bool, E> {
    Ok(initialized && ended()?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposal {
    ClearWorld,
    ClearWatcher,
    ClearTypeRegistry,
    ClearInitialized,
}

/// Release the world's links before clearing the initialization latch.
pub fn dispose<E>(
    initialized: bool,
    mut apply: impl FnMut(Disposal) -> Result<(), E>,
) -> Result<(), E> {
    if initialized {
        apply(Disposal::ClearWorld)?;
        apply(Disposal::ClearWatcher)?;
        apply(Disposal::ClearTypeRegistry)?;
        apply(Disposal::ClearInitialized)?;
    }
    Ok(())
}

pub fn prepare_to_load_saved_game<E>(
    set_load_pending: impl FnOnce(bool) -> Result<(), E>,
) -> Result<(), E> {
    set_load_pending(true)
}
