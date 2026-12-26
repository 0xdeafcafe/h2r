//! Look up the lightmapping policy of a scenery object from its definition.

/// The definition's policy value. Preserve signed values carried by the tag.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LightmappingPolicy(pub i16);

pub trait SceneryDefinitions {
    type Object;
    type Definition;
    type Error;

    fn object(&mut self, slot: u16) -> Result<Self::Object, Self::Error>;
    fn definition_slot(&mut self, object: Self::Object) -> Result<u16, Self::Error>;
    fn definition(&mut self, slot: u16) -> Result<Self::Definition, Self::Error>;
    fn lightmapping(
        &mut self,
        definition: Self::Definition,
    ) -> Result<LightmappingPolicy, Self::Error>;
}

pub fn lightmapping_policy<S: SceneryDefinitions>(
    scenery: &mut S,
    object_slot: u16,
) -> Result<LightmappingPolicy, S::Error> {
    let object = scenery.object(object_slot)?;
    let definition_slot = scenery.definition_slot(object)?;
    let definition = scenery.definition(definition_slot)?;
    scenery.lightmapping(definition)
}
