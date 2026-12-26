//! Ownership count for a MOPP program shared by tree shapes.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct MoppReferenceCount(pub(super) u32);

impl MoppReferenceCount {
    pub(super) fn retain(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}
