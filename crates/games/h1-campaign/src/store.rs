//! Campaign conversion reads only exported Halo 2 tags. The script catalogue
//! observes each distinct scenario export, independently of gameplay keys.

use std::collections::BTreeSet;

use h1_assets::text::convert::Locales;
use map::FourCC;
use map::build::{TagPayload, TagSet};
use tags::repo::{TagKey, TagRepo, TagSource, Value};

use crate::{Result, Scripting, invalid};

/// Keys needed by the campaign roster but not by the object converter.
pub(crate) fn template(
    repo: &mut TagRepo,
    set: &mut TagSet,
    group: [u8; 4],
    path: &str,
) -> Result<()> {
    let key = TagKey::new(FourCC(group), path);
    if set.find(key.group, path).is_none() {
        if repo.read(&key)?.is_none() {
            return Err(invalid(format!("missing campaign gameplay tag {key}")));
        }
        set.add_tag(key.group, path, TagPayload::Empty)?;
    }
    Ok(())
}

/// Preserve the campaign globals' English range while generating local
/// `unic` payloads. The builder places the rows again for the chosen sandbox.
pub(crate) fn locales(repo: &mut dyn TagSource) -> Result<Locales> {
    let key = TagKey::new(FourCC(*b"matg"), r"globals\globals");
    let tag = repo
        .read(&key)?
        .ok_or_else(|| invalid(format!("missing {key}")))?;
    let tree = tag
        .tree()
        .ok_or_else(|| invalid(format!("{key} is an alias")))?;
    let root = tree
        .nodes
        .first()
        .ok_or_else(|| invalid(format!("empty {key}")))?;
    let mut bytes = |at: u32| -> Result<Vec<u8>> {
        let bad = || invalid(format!("{key}: invalid English locale resource at {at:#x}"));
        let length = tags::localization::matg_locale_raw_len(&root.bytes, at).ok_or_else(bad)?;
        if length == 0 {
            return Ok(Vec::new());
        }
        let raw = root
            .fields
            .iter()
            .find_map(|(offset, value)| match value {
                Value::Raw(i) if *offset == at => tree.raws.get(*i as usize),
                _ => None,
            })
            .filter(|raw| u64::from(raw.len) == length)
            .ok_or_else(bad)?;
        Ok(repo.raw(raw)?)
    };
    let index = bytes(0x198)?;
    Locales::extending(&index, bytes(0x19c)?)
        .map_err(|e| invalid(format!("{key}: English locale: {e}")))
}

/// The script tables of every exported Halo 2 scenario: what spells the
/// builtins and the engine's globals, which the executable leaves unnamed.
/// Shared keys with distinct variants contribute once per variant.
pub fn exported_scripts(repo: &TagRepo) -> Result<Vec<hs::Scenario>> {
    let mut exports = BTreeSet::new();
    for stem in repo.maps()? {
        let manifest = repo.manifest(&stem)?;
        exports.extend(
            manifest
                .tags
                .into_iter()
                .filter(|(key, _)| key.group == FourCC(*b"scnr")),
        );
    }
    if exports.is_empty() {
        return Err(invalid(
            "the Halo 2 script catalogue needs exported scenarios",
        ));
    }
    let mut scenarios = Vec::new();
    for (key, variant) in exports {
        let path = repo.path_of(&key, variant.as_deref());
        let bytes =
            hostfs::read(&path).map_err(|e| invalid(format!("{}: {e}", path.display())))?;
        scenarios.push(script_tables(&key, &bytes)?);
    }
    Ok(scenarios)
}

impl Scripting {
    /// Learn builtin names and external globals from the script tables of
    /// every exported Halo 2 scenario. No scenario supplies level data.
    pub fn from_repo(h1_xbe: &[u8], h2_xbe: &[u8], repo: &TagRepo) -> Result<Self> {
        Self::new(h1_xbe, h2_xbe, &exported_scripts(repo)?)
    }
}

/// The packed tag already has root-relative block addresses. HS needs
/// only the script tables and token bytes to learn names. Resource and tag
/// identifiers remain local to the file and never enter the new scenario.
fn script_tables(key: &TagKey, bytes: &[u8]) -> Result<hs::Scenario> {
    let (tag, data) = tags::repo::format::decode_with_data(bytes)?;
    if tag.key != *key {
        return Err(invalid(format!("expected {key}, found {}", tag.key)));
    }
    let tree = tag
        .tree()
        .ok_or_else(|| invalid(format!("{key} has no scenario tree")))?;
    let root = tree
        .nodes
        .first()
        .ok_or_else(|| invalid(format!("{key} has no root")))?;
    for (at, stride) in [
        (0x238usize, hs::Node::SIZE),
        (0x1b0, 1),
        (0x1b8, hs::Script::SIZE),
        (0x1c0, hs::Global::SIZE),
        (0x1c8, hs::Reference::SIZE),
    ] {
        let bad = || invalid(format!("{key}: invalid script table at {at:#x}"));
        let desc = root.bytes.get(at..at + 8).ok_or_else(bad)?;
        let count = u32::from_le_bytes(desc[..4].try_into().expect("four bytes"));
        if count == 0 {
            continue;
        }
        let row = root
            .fields
            .iter()
            .find_map(|(offset, value)| match value {
                Value::Block(i) | Value::Data(i) if *offset as usize == at => {
                    tree.nodes.get(*i as usize)
                }
                _ => None,
            })
            .ok_or_else(bad)?;
        if row.count != count || row.size as usize != stride {
            return Err(bad());
        }
    }
    hs::Scenario::decode(
        data.ok_or_else(|| invalid(format!("{key} is an alias")))?,
        0,
    )
    .map_err(|e| invalid(format!("{key}: scripts: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::repo::{Body, LooseTag, Node, Origin, RawRes, Tree, format};

    fn root(size: usize) -> Node {
        Node {
            count: 1,
            size: size as u32,
            bytes: vec![0; size],
            align: 4,
            ..Default::default()
        }
    }

    #[test]
    fn catalog_reads_the_selected_export_and_checks_script_arrays() {
        let key = TagKey::new(FourCC(*b"scnr"), r"scenarios\solo\test");
        let export = |value: u8, count: u32| {
            let mut header = root(crate::scenario::ROOT);
            header.bytes[0x1b0..0x1b4].copy_from_slice(&count.to_le_bytes());
            header.fields.push((0x1b0, Value::Data(1)));
            let strings = Node {
                count: 2,
                size: 1,
                align: 4,
                bytes: vec![value, 0],
                ..Default::default()
            };
            format::encode(&LooseTag {
                key: key.clone(),
                body: Body::Tree(Tree {
                    nodes: vec![header, strings],
                    ..Default::default()
                }),
            })
        };
        for ch in *b"ab" {
            let bytes = export(ch, 2);
            let scripts = script_tables(&key, &bytes).unwrap();
            assert_eq!(scripts.strings(), &[ch, 0]);
            assert!(script_tables(&TagKey::new(key.group, "other"), &bytes).is_err());
        }
        let err = script_tables(&key, &export(b'a', 3)).unwrap_err();
        assert!(err.to_string().contains("0x1b0"), "{err}");
    }

    struct Source {
        globals: LooseTag,
        raw: [Vec<u8>; 2],
    }

    impl TagSource for Source {
        fn keys(&self) -> Vec<TagKey> {
            vec![self.globals.key.clone()]
        }
        fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
            Ok((key == &self.globals.key).then(|| self.globals.clone()))
        }
        fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
            Ok(self.raw[raw.hash[0] as usize].clone())
        }
        fn groups(&self) -> Vec<map::TagGroup> {
            Vec::new()
        }
    }

    #[test]
    fn campaign_text_extends_the_exported_english_rows_and_rejects_missing_data() {
        let mut globals = root(0x1a4);
        globals.bytes[0x190..0x194].copy_from_slice(&1u32.to_le_bytes());
        globals.bytes[0x194..0x198].copy_from_slice(&2u32.to_le_bytes());
        globals.fields = vec![(0x198, Value::Raw(0)), (0x19c, Value::Raw(1))];
        let mut src = Source {
            globals: LooseTag {
                key: TagKey::new(FourCC(*b"matg"), r"globals\globals"),
                body: Body::Tree(Tree {
                    nodes: vec![globals],
                    raws: vec![
                        RawRes {
                            origin: Origin::Local,
                            len: 8,
                            hash: [0; 32],
                        },
                        RawRes {
                            origin: Origin::Local,
                            len: 2,
                            hash: [1; 32],
                        },
                    ],
                    ..Default::default()
                }),
            },
            raw: [vec![0; 8], b"x\0".to_vec()],
        };
        let mut table = locales(&mut src).unwrap();
        assert_eq!(table.len(), 1);
        let mut set = TagSet::new(map::CacheType::Campaign, "demo", "demo");
        table.add(&mut set, "message", "y").unwrap();
        assert_eq!(table.blob(), b"x\0y\0");
        let Body::Tree(tree) = &mut src.globals.body else {
            unreachable!()
        };
        tree.raws.pop();
        let err = locales(&mut src).unwrap_err();
        assert!(err.to_string().contains("0x19c"), "{err}");
    }
}
