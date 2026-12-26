//! Collision model BSP traversal in region, permutation, then part order.

#[derive(Clone, Copy)]
pub struct Part {
    pub region: u32,
    pub permutation: u8,
    pub index: u32,
}

impl Part {
    pub fn key(self, node: u8) -> u32 {
        u32::from_le_bytes([node, self.index as u8, self.permutation, self.region as u8])
    }
}

/// Read the selected permutation and its part count lazily. Disabled
/// regions need no permutation data.
pub trait Regions {
    type Error;

    fn selected(&mut self, region: u32) -> Result<i8, Self::Error>;
    fn permutation_count(&mut self) -> Result<i32, Self::Error>;
    fn part_count(&mut self, permutation: u8) -> Result<i32, Self::Error>;
}

pub struct Parts {
    pub first: Part,
    pub count: u32,
}

/// The ray query consumes the entire run. The iterator consumes its first
/// part and checks the live count again on the next call.
pub fn next_region<R: Regions>(regions: &mut R, start: u32, limit: i32) -> Result<Option<Parts>, R::Error> {
    for region in start..limit.max(0) as u32 {
        let p = regions.selected(region)?;
        if p < 0 || i32::from(p) >= regions.permutation_count()? {
            continue;
        }
        let count = regions.part_count(p as u8)?;
        if count > 0 {
            let first = Part {
                region,
                permutation: p as u8,
                index: 0,
            };
            return Ok(Some(Parts {
                first,
                count: count as u32,
            }));
        }
    }
    Ok(None)
}

pub trait Cursor: Regions {
    fn current(&mut self) -> Result<(Part, bool), Self::Error>;
    fn current_count(&mut self, next: u32) -> Result<i32, Self::Error>;
    fn region_count(&mut self) -> Result<i32, Self::Error>;
    fn found(&mut self, part: Part) -> Result<(), Self::Error>;
    fn exhausted(&mut self, region: u32) -> Result<(), Self::Error>;
}

pub fn advance<C: Cursor>(cursor: &mut C, key: u32) -> Result<bool, C::Error> {
    let mut start = 0;
    if key != u32::MAX {
        let (part, present) = cursor.current()?;
        let next = part.index.wrapping_add(1);
        if present && (next as i32) < cursor.current_count(next)? {
            cursor.found(Part { index: next, ..part })?;
            return Ok(true);
        }
        start = part.region.wrapping_add(1);
    }
    let limit = cursor.region_count()?;
    if let Some(parts) = next_region(cursor, start, limit)? {
        cursor.found(parts.first)?;
        Ok(true)
    } else {
        cursor.exhausted(start.max(limit.max(0) as u32))?;
        Ok(false)
    }
}
