//! Translate live model damage states to the collision BSP iterator's
//! region permutations. A ray and a newly initialized iterator use the
//! same selection, including the two cases without a damage map.

pub const SLOTS: usize = 16;
pub const UNSELECTED: i8 = -1;

pub enum Source {
    Defaults,
    Direct,
    Damage,
}

pub struct Region {
    pub slot: i8,
    pub state: i8,
}

/// Input and output can share storage. Read the bound back after filling
/// the slots and after each selection, and fetch only valid damage rows.
pub trait Selection {
    type Error;

    fn defaults(&mut self, value: i8) -> Result<(), Self::Error>;
    fn copy_states(&mut self) -> Result<(), Self::Error>;
    fn region_count(&mut self, capacity: i32) -> Result<i32, Self::Error>;
    fn limit(&mut self, count: i32) -> Result<(), Self::Error>;
    fn reset(&mut self, empty: i8) -> Result<i32, Self::Error>;
    fn begin_regions(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn region(&mut self, index: u32) -> Result<Region, Self::Error>;
    fn state_count(&mut self) -> Result<i32, Self::Error>;
    fn permutation(&mut self, state: u32) -> Result<i8, Self::Error>;
    fn select(&mut self, slot: i8, permutation: i8) -> Result<(), Self::Error>;
    fn advance(&mut self, index: u32) -> Result<i32, Self::Error>;
    fn end_regions(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn finish_damage(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

pub fn initialize<S: Selection>(out: &mut S, has_states: bool, has_model: bool) -> Result<Source, S::Error> {
    if !has_states {
        out.defaults(0)?;
        return Ok(Source::Defaults);
    }
    if !has_model {
        out.copy_states()?;
        return Ok(Source::Direct);
    }
    let count = out.region_count(SLOTS as i32)?;
    if count <= SLOTS as i32 {
        out.limit(count)?;
    }
    if out.reset(UNSELECTED)? > 0 {
        out.begin_regions()?;
        let mut i = 0u32;
        loop {
            let Region { slot, state } = out.region(i)?;
            if slot != UNSELECTED && state >= 0 && i32::from(state) < out.state_count()? {
                let permutation = out.permutation(state as u32)?;
                if permutation != UNSELECTED {
                    out.select(slot, permutation)?;
                }
            }
            i += 1;
            if i as i32 >= out.advance(i)? {
                break;
            }
        }
        out.end_regions()?;
    }
    out.finish_damage()?;
    Ok(Source::Damage)
}
