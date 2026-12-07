//! Finding a Halo 1 tag's references without knowing its layout.
//!
//! A reference field is 16 bytes: group, name address, name length, tag ID.
//! A word sequence counts as a reference when the ID names a tag of that
//! group (or a group derived from it) and the name address points at that
//! tag's own name, or when it is a null reference of a group the map uses.
//! The check is strict enough that no float or index run passes it by
//! accident; the disc tests check that every reference the typed readers
//! know is found here and nothing else in their roots is.
//!
//! A protected map ([`H1Map::protection`]) has its references' name
//! addresses rewritten, so there the name address is not checked: the
//! group and the exact ID (index and salt) must still fit. The reader put
//! the map's groups back from the same fields, and refused it had any two
//! disagreed (docs/games/h1/assets/map-format.md, "Protected maps").

use h1_map::{Group, H1Map, Tag, TagId, TagRef};

/// One reference field found in a run of bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Offset of the field in the bytes scanned.
    pub offset: usize,
    /// The field's group.
    pub group: Group,
    /// The referenced tag, or `None` for a null reference.
    pub tag: Option<TagId>,
}

/// Whether `r` read at some offset is a reference field of `map`.
pub fn is_reference(map: &H1Map, r: &TagRef) -> Option<Option<TagId>> {
    if r.group.is_none() || r.group.0 == 0 {
        return None;
    }
    if r.id.is_none() {
        // A null reference: a group some tag in the map has (or derives
        // from), and no name.
        let known = map
            .tags()
            .iter()
            .any(|t| t.group == r.group || t.parent == r.group || t.grandparent == r.group);
        return (known && r.name_len == 0).then_some(None);
    }
    let t: &Tag = map.tag(r.id).ok()?;
    let fits = t.group == r.group || t.parent == r.group || t.grandparent == r.group;
    let named = t.name_address == r.name_address || map.protection().is_some();
    (fits && named).then_some(Some(r.id))
}

/// Every reference field in `bytes`, at 4-byte steps.
pub fn scan(map: &H1Map, bytes: &[u8]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 16 <= bytes.len() {
        if let Some(r) = TagRef::read(bytes, at)
            && let Some(tag) = is_reference(map, &r)
        {
            out.push(Found {
                offset: at,
                group: r.group,
                tag,
            });
            at += 16;
            continue;
        }
        at += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use h1_map::testing::{Opts, SCNR_ID, Spec, build_with_extra_tags, group, put};
    use h1_map::{H1Map, HEADER_LEN, TAG_ENTRY_LEN};

    use super::*;

    /// A Custom Edition map with a weapon (tag 6) and an item collection
    /// (tag 7) whose one reference names the weapon with a name address
    /// that is not the weapon's; with `protect`, the weapon's stored group
    /// is `ztpt`, as a protection tool leaves it.
    fn map(protect: bool) -> (H1Map, Vec<u8>) {
        let mut weapon = vec![0u8; 0x40];
        weapon[0] = 2; // object type: weapon
        let mut refs = vec![0u8; 0x10];
        put(&mut refs, 0, group(b"weap"));
        put(&mut refs, 4, 0x4044_1234);
        put(&mut refs, 0xc, SCNR_ID + 6);
        let mut b = build_with_extra_tags(
            &Opts {
                ce: true,
                ..Default::default()
            },
            vec![
                Spec {
                    group: b"weap",
                    parent: Some(b"item"),
                    name: "weapons\\gun",
                    data: Some(weapon),
                },
                Spec {
                    group: b"itmc",
                    parent: None,
                    name: "weapons\\guns",
                    data: Some(refs.clone()),
                },
            ],
        );
        if protect {
            let e = HEADER_LEN + 0x28 + 6 * TAG_ENTRY_LEN;
            put(&mut b.file, e, group(b"ztpt"));
            put(&mut b.file, e + 4, u32::MAX);
            put(&mut b.file, e + 8, u32::MAX);
        }
        (H1Map::from_bytes(&b.file).unwrap(), refs)
    }

    #[test]
    fn a_reference_with_a_stale_name_address_counts_only_in_a_protected_map() {
        let (plain, refs) = map(false);
        assert!(scan(&plain, &refs).is_empty());
        let (protected, refs) = map(true);
        assert_eq!(
            scan(&protected, &refs),
            [Found {
                offset: 0,
                group: Group::new(b"weap"),
                tag: Some(TagId(SCNR_ID + 6))
            }]
        );
    }
}
