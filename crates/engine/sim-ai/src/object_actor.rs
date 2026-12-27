//! Resolve an object's actor through its unit or embedded swarm link.

#[derive(Clone, Copy)]
pub struct ObjectKind(pub u8);

impl ObjectKind {
    pub const SWARM: u8 = 12;

    fn is_unit(self) -> bool {
        (1u32 << (self.0 & 31)) & 3 != 0
    }
}

/// Fields needed to resolve an object's actor. Implementations resolve
/// the swarm block only when the object stores it inline.
pub trait ActorLinkSource {
    type Error;
    type EmbeddedSwarm;

    fn kind(&mut self) -> Result<ObjectKind, Self::Error>;
    fn unit_actor(&mut self) -> Result<u32, Self::Error>;
    fn has_external_swarm(&mut self) -> Result<bool, Self::Error>;
    fn embedded_swarm(&mut self) -> Result<Option<Self::EmbeddedSwarm>, Self::Error>;
    fn swarm_actor(&mut self, swarm: Self::EmbeddedSwarm) -> Result<u32, Self::Error>;
}

pub fn actor_index_from_object<S: ActorLinkSource>(object: &mut S) -> Result<u32, S::Error> {
    let kind = object.kind()?;
    if kind.is_unit() {
        return object.unit_actor();
    }
    if kind.0 == ObjectKind::SWARM && !object.has_external_swarm()? {
        if let Some(swarm) = object.embedded_swarm()? {
            return object.swarm_actor(swarm);
        }
    }
    Ok(u32::MAX)
}
