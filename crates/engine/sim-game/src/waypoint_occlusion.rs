//! A waypoint group needs an occlusion check if any arrow changes its
//! symbol when hidden.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Symbols {
    pub visible: u16,
    pub occluded: u16,
}

/// Read the draw list in order. The style table is optional, and the draw
/// list can contain negative or stale style indices.
pub trait ArrowGroup {
    type Error;

    fn begin(&mut self) -> Result<bool, Self::Error>;
    fn style_index(&mut self) -> Result<i32, Self::Error>;
    fn style_count(&mut self) -> Result<i32, Self::Error>;
    fn symbols(&mut self, style: u32) -> Result<Symbols, Self::Error>;
    fn advance(&mut self, group_needs_occlusion: bool);
}

pub fn cares_about_occlusion<G: ArrowGroup>(count: i32, group: &mut G) -> Result<bool, G::Error> {
    if count <= 0 {
        return Ok(false);
    }
    let has_styles = group.begin()?;
    let mut sensitive = false;
    // Keep reading subsequent arrows even when the answer is already true.
    for _ in 0..count {
        let index = group.style_index()?;
        if has_styles && index >= 0 && index < group.style_count()? {
            let symbols = group.symbols(index as u32)?;
            sensitive |= symbols.visible != symbols.occluded;
        }
        group.advance(sensitive);
    }
    Ok(sensitive)
}
