//! How much memory a loaded executable section takes.

/// The part of a section header that answers size questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionHeader {
    pub virtual_size: u32,
}

/// The bytes the section occupies once loaded.
pub fn mapped_size(header: SectionHeader) -> u32 {
    header.virtual_size
}
