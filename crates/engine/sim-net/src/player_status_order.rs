//! The order of two players' statuses: two leading keys ascending, then the
//! last key descending.

pub trait StatusKeys {
    type Error;
    /// Key `index` of the left and right status.
    fn status_keys(&mut self, index: u32) -> Result<(i32, i32), Self::Error>;
}

/// How the left status sorts against the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precedence {
    Before,
    After,
    /// Decided by the last key being at least the right one's: before if it
    /// is greater.
    LastKey(bool),
}

pub fn status_precedes<S: StatusKeys>(statuses: &mut S) -> Result<Precedence, S::Error> {
    for index in [2, 1] {
        let (left, right) = statuses.status_keys(index)?;
        if left != right {
            return Ok(if left < right {
                Precedence::Before
            } else {
                Precedence::After
            });
        }
    }
    let (left, right) = statuses.status_keys(0)?;
    Ok(if left < right {
        Precedence::After
    } else {
        Precedence::LastKey(left > right)
    })
}
