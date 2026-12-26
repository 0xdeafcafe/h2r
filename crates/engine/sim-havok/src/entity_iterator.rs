//! Walk the entities in the world's active and inactive simulation islands.
//! The caller can change either list between visits.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Islands {
    Active,
    Inactive,
}

#[derive(Clone, Copy)]
pub struct Selection(pub u32);

impl Selection {
    pub const INACTIVE_ONLY: u32 = 1;
    pub const BOTH: u32 = 2;
}

pub struct Bounds {
    pub index: i32,
    pub count: i32,
}

/// A live cursor. Moving it commits the new position before querying the
/// next island. An exhausted active walk also leaves the cursor on the
/// inactive list, even when the selection excludes that list.
pub trait Cursor {
    type Error;

    fn rewind(&mut self) -> Result<Selection, Self::Error>;
    fn select_inactive(&mut self) -> Result<(), Self::Error>;
    fn slot(&mut self) -> Result<i32, Self::Error>;
    fn set_slot(&mut self, slot: i32) -> Result<(), Self::Error>;
    fn inactive(&mut self) -> Result<bool, Self::Error>;
    fn switch_and_rewind(&mut self) -> Result<(), Self::Error>;
    fn inactive_after_scan(&mut self, found: bool) -> Result<bool, Self::Error>;
    fn selection(&mut self) -> Result<Selection, Self::Error>;

    fn islands(&mut self, list: Islands) -> Result<Bounds, Self::Error>;
    fn entities(&mut self, list: Islands) -> Result<(i32, Bounds), Self::Error>;
    fn move_to_island(&mut self, list: Islands, index: i32) -> Result<Bounds, Self::Error>;
}

fn seek<C: Cursor>(cursor: &mut C, list: Islands) -> Result<bool, C::Error> {
    let mut islands = cursor.islands(list)?;
    while islands.index < islands.count {
        let (island, entities) = cursor.entities(list)?;
        if entities.index < entities.count {
            return Ok(true);
        }
        islands = cursor.move_to_island(list, island.wrapping_add(1))?;
    }
    Ok(false)
}

/// Advance once, leaving the matching island and entity indices in the cursor.
pub fn advance<C: Cursor>(cursor: &mut C, island: i32) -> Result<Option<Islands>, C::Error> {
    if island == -1 {
        if cursor.rewind()?.0 == Selection::INACTIVE_ONLY {
            cursor.select_inactive()?;
        }
    } else {
        let slot = cursor.slot()?;
        cursor.set_slot(slot.wrapping_add(1))?;
    }
    let mut hit = None;
    if !cursor.inactive()? {
        if seek(cursor, Islands::Active)? {
            hit = Some(Islands::Active);
        } else {
            cursor.switch_and_rewind()?;
        }
        if !cursor.inactive_after_scan(hit.is_some())? {
            return Ok(hit);
        }
    }
    if matches!(cursor.selection()?.0, Selection::BOTH | Selection::INACTIVE_ONLY)
        && seek(cursor, Islands::Inactive)?
    {
        hit = Some(Islands::Inactive);
    }
    Ok(hit)
}
