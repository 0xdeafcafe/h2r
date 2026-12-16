//! One address for a field (docs/apps/studio/editor-tags.md, "The document";
//! docs/apps/studio/bytes-lens.md, "How it works"): the tag, the unique
//! field path, the storage region and the byte range. The same
//! [`FieldAddr`] is the Tag data row, the Bytes selection, the search hit,
//! the Changes row, the Back location, **Copy path** and the `tag.set`
//! path.
//!
//! A path names every step by its field: list elements as `name[i]`,
//! inherited sections as segments (`object.flags`, `item.flags`, so two
//! **Flags** rows never share a path), a field nothing names or one whose
//! name another field of its element shares as `+0x<offset>` in its
//! element. A data reference has two addresses: the descriptor
//! (`functions[0].default_function`) and its payload
//! (`functions[0].default_function#data`).
use map::{AddressSpace, TagId};
use tags::registry::{Field, Layout};

/// A field's place: its path and the bytes it covers in its region. For a
/// `#data` path `at` and `len` are the payload's.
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldPath(pub String);

/// The suffix that names a data reference's payload rather than its
/// descriptor.
pub const DATA: &str = "#data";

/// Which storage a field's bytes live in: the map's metadata, or a
/// structure BSP's own region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Region {
    #[default]
    Metadata,
    Bsp(AddressSpace),
}

impl FieldPath {
    /// The suffix that names a data reference's payload ([`DATA`]).
    pub const DATA: &'static str = DATA;

    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    /// The tag's root element: the empty path.
    pub fn root() -> Self {
        Self(String::new())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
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

    /// The descriptor's path of a data reference's payload; any other path
    /// as it is.
    pub fn descriptor(&self) -> Self {
        Self(self.field().to_owned())
    }

    /// `self.step`.
    pub fn child(&self, step: &str) -> Self {
        if self.0.is_empty() { Self(step.to_owned()) } else { Self(format!("{}.{step}", self.0)) }
    }

    /// Element `i` of the list this path names.
    pub fn element(&self, i: u32) -> Self {
        Self(format!("{}[{i}]", self.0))
    }

    /// The path of field `f` of the element at `self` laid out as `l`: its
    /// sections and name, or `+0x<offset>` for a field with no name or one
    /// whose name another field of the same section shares.
    pub fn of_field(&self, l: &Layout, f: &Field) -> Self {
        self.child(&step(l, f))
    }

    /// The element that holds the field: the path up to its last step.
    pub fn element_path(&self) -> &str {
        let p = self.field();
        match last_step_start(p) {
            Some(i) => &p[..i.saturating_sub(1)],
            None => "",
        }
    }

    /// The last step, without `#data`.
    pub fn last(&self) -> &str {
        let p = self.field();
        match last_step_start(p) {
            Some(i) => &p[i..],
            None => p,
        }
    }

    /// The offset a last step `+0x<offset>` names.
    pub fn offset(&self) -> Option<u32> {
        u32::from_str_radix(self.last().strip_prefix("+0x")?, 16).ok()
    }

    /// The path in words for a row: `Object › Flags`, `Parts 1 › Speed`.
    pub fn words(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        for part in self.field().split('.').filter(|p| !p.is_empty()) {
            let (name, index) = match part.strip_suffix(']').and_then(|p| p.split_once('[')) {
                Some((n, i)) => (n, Some(i)),
                None => (part, None),
            };
            let mut w = words_of(name);
            if let Some(i) = index {
                w.push(' ');
                w.push_str(i);
            }
            out.push(w);
        }
        let mut s = out.join(" \u{203a} ");
        if self.is_data() {
            s.push_str(" (data)");
        }
        s
    }
}

/// Where the last `.`-step of `p` starts, outside brackets; `None` when
/// the path has one step.
fn last_step_start(p: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in p.char_indices().rev() {
        match c {
            ']' => depth += 1,
            '[' => depth -= 1,
            '.' if depth == 0 => return Some(i + 1),
            _ => {}
        }
    }
    None
}

fn words_of(name: &str) -> String {
    if name.starts_with("+0x") {
        return name.to_owned();
    }
    let s = name.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

impl std::fmt::Display for FieldPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for FieldPath {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

/// The step that names `f` in its element `l` (module docs).
pub fn step(l: &Layout, f: &Field) -> String {
    let twin = l
        .fields
        .iter()
        .filter(|g| g.name == f.name && g.section == f.section)
        .nth(1)
        .is_some();
    if !f.named || twin {
        format!("+{:#x}", f.offset)
    } else if f.section.is_empty() {
        f.name.clone()
    } else {
        format!("{}.{}", f.section, f.name)
    }
}

impl FieldAddr {
    /// Whether the field covers byte `address` of `region`.
    pub fn contains(&self, region: Region, address: u32) -> bool {
        self.region == region && address.checked_sub(self.at).is_some_and(|o| o < self.len)
    }

    /// Whether two fields share a byte.
    pub fn overlaps(&self, other: &FieldAddr) -> bool {
        let (a0, a1) = (u64::from(self.at), u64::from(self.at) + u64::from(self.len));
        let (b0, b1) = (u64::from(other.at), u64::from(other.at) + u64::from(other.len));
        self.region == other.region && a0 < b1 && b0 < a1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_names_its_element_last_step_and_payload() {
        let p = FieldPath::new("functions[0].default_function");
        assert_eq!(p.element_path(), "functions[0]");
        assert_eq!(p.last(), "default_function");
        assert!(!p.is_data());
        let d = p.data();
        assert_eq!(d.as_str(), "functions[0].default_function#data");
        assert_eq!(d.descriptor(), p);
        assert_eq!(d.last(), "default_function");
        let o = FieldPath::new("parts[1].+0x14");
        assert_eq!(o.offset(), Some(0x14));
        assert_eq!(FieldPath::new("speed").element_path(), "");
        assert_eq!(FieldPath::new("item.flags").words(), "Item \u{203a} Flags");
        assert_eq!(FieldPath::root().child("parts").element(2).as_str(), "parts[2]");
    }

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

    #[test]
    fn overlapping_addresses_share_a_byte_in_one_region() {
        let a = |at, len| FieldAddr { tag: TagId(1), path: FieldPath::root(), region: Region::Metadata, at, len };
        assert!(a(0x10, 4).overlaps(&a(0x13, 4)));
        assert!(!a(0x10, 4).overlaps(&a(0x14, 4)));
        assert!(a(0x10, 4).contains(Region::Metadata, 0x13));
        assert!(!a(0x10, 4).contains(Region::Metadata, 0x14));
    }
}
