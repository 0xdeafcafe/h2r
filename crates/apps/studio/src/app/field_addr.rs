//! One address for a field (docs/apps/studio/bytes-lens.md, "One
//! selection"): the tag, the unique field path, the storage region and
//! the byte range. The same value is the Fields row, the Bytes selection,
//! the search hit and the Changes row.
use map::{AddressSpace, TagId};

/// A field's place: its path and the bytes it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldAddr {
    pub tag: TagId,
    pub path: FieldPath,
    pub region: Region,
    pub at: u32,
    pub len: u32,
}

/// A field's `tag.set` path (`parts[1].value`); a data reference's
/// payload is its path with `#data` (`functions[0].data#data`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FieldPath(pub String);

/// The suffix that names a data reference's payload rather than its
/// descriptor.
pub const DATA: &str = "#data";

impl FieldPath {
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the path names a data reference's payload.
    pub fn is_data(&self) -> bool {
        self.0.ends_with(DATA)
    }

    /// The field's own path, without `#data`.
    pub fn field(&self) -> &str {
        self.0.strip_suffix(DATA).unwrap_or(&self.0)
    }

    /// The payload's path of this field.
    pub fn data(&self) -> Self {
        Self(format!("{}{DATA}", self.field()))
    }
}

impl std::fmt::Display for FieldPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which storage a field's bytes live in: the map's metadata, or a
/// structure BSP's own region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Region {
    #[default]
    Metadata,
    Bsp(AddressSpace),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_path_names_its_payload_and_its_field() {
        let p = FieldPath::new("functions[0].data");
        assert!(!p.is_data());
        let d = p.data();
        assert_eq!(d.as_str(), "functions[0].data#data");
        assert!(d.is_data());
        assert_eq!(d.field(), "functions[0].data");
        assert_eq!(d.data(), d, "#data once");
    }
}
