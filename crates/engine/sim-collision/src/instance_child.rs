//! A cluster collection constructs a temporary shape for one instance key.

pub struct InstanceChild {
    pub references: u16,
    pub user_data: u32,
    pub key: u32,
}

/// The child may overlap the key source. Publish the collection owner
/// before taking the key, leaving the shape's allocation flags intact.
pub trait ChildBuffer {
    type Error;

    fn collection_owner(&mut self) -> Result<u32, Self::Error>;
    fn set_owner(&mut self, owner: u32) -> Result<(), Self::Error>;
    fn key(&mut self) -> Result<u32, Self::Error>;
    fn finish(&mut self, child: InstanceChild) -> Result<(), Self::Error>;
}

/// A missing buffer leaves the collection and key untouched.
pub fn build<B: ChildBuffer>(buffer: Option<B>) -> Result<bool, B::Error> {
    let Some(mut out) = buffer else {
        return Ok(false);
    };
    let owner = out.collection_owner()?;
    out.set_owner(owner)?;
    let key = out.key()?;
    out.finish(InstanceChild {
        references: 1,
        user_data: 0,
        key,
    })?;
    Ok(true)
}
