//! Required packet space reported by the replication scheduler.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedulerSpace {
    reserved_bits: i32,
}

impl SchedulerSpace {
    pub fn from_reserved_bits(reserved_bits: i32) -> Self {
        Self { reserved_bits }
    }

    pub fn required_bits(self) -> i32 {
        self.reserved_bits
    }
}
