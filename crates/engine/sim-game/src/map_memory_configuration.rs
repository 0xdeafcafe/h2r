//! Map memory configurations shared by map loading and its callers.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapMemoryConfiguration(pub i32);

impl MapMemoryConfiguration {
    pub fn is_online_campaign(self) -> bool {
        matches!(self.0, 2 | 3)
    }
}
