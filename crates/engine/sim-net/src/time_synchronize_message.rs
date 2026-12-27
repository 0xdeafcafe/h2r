//! How two time synchronise messages compare.

/// What a comparison leaves in the second message and what it reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub times: [i64; 2],
    pub same: bool,
}

const NO_TIME: i64 = -1;

/// Any two match. Comparing blanks the second message's last two times.
pub const fn compare() -> Comparison {
    Comparison {
        times: [NO_TIME; 2],
        same: true,
    }
}
