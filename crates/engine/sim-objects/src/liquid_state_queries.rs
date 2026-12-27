//! Queries on the live liquid state array used by the rasterizer.

/// A liquid handle includes the array slot in its low half. All ones is absent.
#[derive(Clone, Copy)]
pub struct LiquidId(u32);

impl LiquidId {
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    fn slot(self) -> Option<u16> {
        (self.0 != u32::MAX).then_some(self.0 as u16)
    }
}

/// Access to the liquid array and its records in the current world.
pub trait LiquidStates {
    type Array: Copy;
    type Liquid;
    type ArcState;
    type ObjectIndex;
    type Error;

    fn array(&mut self) -> Result<Option<Self::Array>, Self::Error>;
    fn is_active(&mut self, array: Self::Array) -> Result<bool, Self::Error>;
    fn liquid_id(&mut self) -> LiquidId;
    fn liquid(&mut self, array: Self::Array, slot: u16) -> Result<Self::Liquid, Self::Error>;
    fn arc(&mut self, liquid: Self::Liquid, index: i32) -> Self::ArcState;
    fn object(&mut self, liquid: Self::Liquid) -> Result<Self::ObjectIndex, Self::Error>;
}

fn resolve<S: LiquidStates>(states: &mut S) -> Result<Option<S::Liquid>, S::Error> {
    let Some(array) = states.array()? else {
        return Ok(None);
    };
    if !states.is_active(array)? {
        return Ok(None);
    }
    states
        .liquid_id()
        .slot()
        .map(|slot| states.liquid(array, slot))
        .transpose()
}

pub fn arc_state<S: LiquidStates>(
    states: &mut S,
    index: i32,
) -> Result<Option<S::ArcState>, S::Error> {
    Ok(resolve(states)?.map(|liquid| states.arc(liquid, index)))
}

pub fn object_index<S: LiquidStates>(states: &mut S) -> Result<Option<S::ObjectIndex>, S::Error> {
    resolve(states)?
        .map(|liquid| states.object(liquid))
        .transpose()
}
