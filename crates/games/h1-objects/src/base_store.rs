//! A read-only index of Halo 2's exported templates. Only the groups
//! whose fields the converters inspect get metadata. A referenced tag
//! needs just a key until the level build follows its scenario's closure.

use std::collections::{BTreeMap, HashMap};

use h1_convert::shad::Fixed;
use h1_store::Refs;
use h1_store::key::Game;
use map::FourCC;
use sha2::{Digest, Sha256};
use tags::object::Metadata;
use tags::repo::{TagKey, TagRepo, TagSource, Tree, Value};

use super::{Base, GLOBAL_MATERIAL_SIZE, GLOBAL_MATERIALS};
use crate::{Error, Result};

/// Names in the order a build uses them. Dropping a missing name would
/// shift every index after it.
fn indexed_names(
    repo: &mut dyn TagSource,
    key: TagKey,
    offset: u32,
    stride: u32,
) -> Result<Vec<String>> {
    let tag = repo
        .read(&key)
        .map_err(invalid)?
        .ok_or_else(|| Error::NoTemplate(format!("{key} (run h2 tags extract)")))?;
    let tree = tag
        .tree()
        .ok_or_else(|| Error::Invalid(format!("{key} is an alias")))?;
    let root = tree
        .nodes
        .first()
        .ok_or_else(|| Error::Invalid(format!("{key} has no root")))?;
    let rows = root
        .fields
        .iter()
        .find_map(|(at, field)| match field {
            Value::Block(i) if *at == offset => tree.nodes.get(*i as usize),
            _ => None,
        })
        .filter(|node| {
            node.count > 0
                && node.size == stride
                && root.bytes.get(offset as usize..offset as usize + 4)
                    == Some(node.count.to_le_bytes().as_slice())
        })
        .ok_or_else(|| Error::Invalid(format!("{key}: invalid names block at {offset:#x}")))?;
    (0..rows.count)
        .map(|i| {
            let offset = i * stride;
            match rows
                .fields
                .binary_search_by_key(&offset, |(at, _)| *at)
                .ok()
                .map(|j| &rows.fields[j].1)
            {
                Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
                _ => Err(Error::Invalid(format!("{key}: name {i} does not resolve"))),
            }
        })
        .collect()
}

/// Material indices come from the same gameplay globals the builder uses.
pub fn stored_materials(repo: &mut dyn TagSource) -> Result<Vec<String>> {
    indexed_names(
        repo,
        TagKey::new(FourCC(*b"matg"), r"globals\globals"),
        GLOBAL_MATERIALS as u32,
        GLOBAL_MATERIAL_SIZE as u32,
    )
}

fn invalid(e: tags::repo::Error) -> Error {
    Error::Invalid(e.to_string())
}

fn reads_fields(key: &TagKey) -> bool {
    match &key.group.0 {
        b"stem" | b"spas" | b"weap" | b"bipd" | b"vehi" | b"nhdt" | b"eqip" | b"proj" => true,
        b"bitm" => Fixed::ALL.iter().any(|f| f.path() == key.path),
        _ => false,
    }
}

/// Nonzero so an unresolved metadata address cannot name the first tag.
const START: u32 = 0x1000;

struct Index {
    refs: Refs,
    bytes: Vec<u8>,
    strings: HashMap<String, usize>,
    next_string: usize,
}

impl Index {
    /// Lay out a template's blocks in a common address space. Object and
    /// shader readers never dereference raw resources (the image sizes in
    /// a bitmap, for example, are in its metadata).
    fn append(&mut self, tree: &Tree) -> Result<u32> {
        let mut offsets = Vec::with_capacity(tree.nodes.len());
        for node in &tree.nodes {
            let align = node.align.max(1) as usize;
            let start = self.bytes.len().next_multiple_of(align);
            self.bytes.resize(start, 0);
            offsets.push(start);
            self.bytes.extend_from_slice(&node.bytes);
        }
        let address = |i: usize| {
            u32::try_from(offsets[i])
                .ok()
                .and_then(|x| START.checked_add(x))
                .ok_or_else(|| Error::Invalid("template metadata exceeds 4 GiB".into()))
        };
        for (node, &start) in tree.nodes.iter().zip(&offsets) {
            for (offset, field) in &node.fields {
                let at = start + *offset as usize;
                let (at, word) = match field {
                    Value::Block(i) | Value::Data(i) => (at + 4, address(*i as usize)?),
                    Value::Ref(key) => (at, self.refs.id(key).0),
                    Value::String(s) => {
                        let id = self.strings.entry(s.clone()).or_insert_with(|| {
                            let index = self.next_string;
                            self.next_string += 1;
                            index
                        });
                        (at, map::build::string_id(*id, s)?)
                    }
                    Value::Raw(_) => (at, u32::MAX),
                    Value::Bsp => return Err(Error::Invalid("BSP descriptor in template".into())),
                };
                self.bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
        address(0)
    }
}

impl Base {
    /// Read exported templates once per gameplay mode. No scenario,
    /// structure, raw file or map header participates in the index.
    pub fn from_repo(repo: &mut TagRepo) -> Result<Self> {
        let materials = stored_materials(repo)?;
        let dialogue_names = indexed_names(
            repo,
            TagKey::new(FourCC(*b"adlg"), r"ai\ai_dialogue_globals"),
            0,
            0x60,
        )?;
        let strings = repo.strings().map_err(invalid)?;
        let mut index = Index {
            refs: Refs::new(),
            bytes: vec![],
            next_string: strings.len(),
            strings: strings
                .into_iter()
                .enumerate()
                .filter_map(|(i, s)| Some((s?, i)))
                .collect(),
        };
        let mut needed = BTreeMap::new();
        let mut templates = Vec::new();
        for key in repo.scan().map_err(invalid)? {
            if Game::all().iter().any(|g| g.owns(&key)) {
                continue;
            }
            if reads_fields(&key) {
                templates.push(key);
            } else if matches!(&key.group.0, b"bitm" | b"shad" | b"vrtx") {
                needed.insert(key, None);
            }
        }
        while let Some(key) = templates.pop() {
            if matches!(needed.get(&key), Some(Some(_))) {
                continue;
            }
            let tag = repo
                .read(&key)
                .map_err(invalid)?
                .ok_or_else(|| Error::NoTemplate(key.to_string()))?;
            for target in tag.references() {
                if matches!(&target.group.0, b"scnr" | b"sbsp" | b"ltmp")
                    || Game::all().iter().any(|g| g.owns(&target))
                {
                    return Err(Error::Invalid(format!(
                        "{key} references unexpected template {target}"
                    )));
                }
                // A biped's model supplies its native target and damage tables.
                if key.group == FourCC(*b"bipd") && target.group == FourCC(*b"hlmt") {
                    templates.push(target.clone());
                }
                needed.entry(target).or_insert(None);
            }
            let tags::repo::Body::Tree(tree) = tag.body else {
                return Err(Error::Invalid(format!("{key} is an alias")));
            };
            needed.insert(key, Some(tree));
        }
        if needed.len() > u16::MAX as usize {
            return Err(Error::Invalid("too many Halo 2 template keys".into()));
        }
        for key in needed.keys() {
            index.refs.id(key);
        }
        let mut tags = Vec::with_capacity(needed.len());
        for (key, tree) in needed {
            let id = index.refs.id(&key);
            let address = match tree {
                Some(tree) => index.append(&tree)?,
                None => 0,
            };
            tags.push((id, key.group, key.path, address));
        }
        let meta = Metadata::new(START, index.bytes);
        let model_shader = h1_convert::textures::stored_model_template(&meta, &tags)?;
        Ok(Self {
            meta,
            materials,
            dialogue_names,
            tags,
            model_shader,
        })
    }

    /// Inputs read by the object converter, including the key order used
    /// for the stand-in datums embedded in the templates.
    pub fn fingerprint(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        for (_, group, name, address) in &self.tags {
            hash.update(group.0);
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            hash.update(address.to_le_bytes());
        }
        for names in [&self.materials, &self.dialogue_names] {
            hash.update((names.len() as u64).to_le_bytes());
            for name in names {
                hash.update((name.len() as u64).to_le_bytes());
                hash.update(name.as_bytes());
            }
        }
        hash.update(self.meta.bytes.as_slice());
        hash.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::repo::{Body, LooseTag, Node};

    fn node(size: usize) -> Node {
        Node {
            count: 1,
            size: size as u32,
            bytes: vec![0; size],
            align: 4,
            fields: vec![],
        }
    }

    fn put(repo: &mut TagRepo, group: [u8; 4], path: &str, nodes: Vec<Node>) {
        repo.put(&LooseTag {
            key: TagKey::new(FourCC(group), path),
            body: Body::Tree(Tree {
                nodes,
                ..Tree::default()
            }),
        })
        .unwrap();
    }

    fn block(at: usize) -> Node {
        let mut root = node(at + 8);
        root.bytes[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
        root.fields.push((at as u32, Value::Block(1)));
        root
    }

    #[test]
    fn templates_relocate_blocks_and_references_without_level_data() {
        let dir = tempfile::tempdir().unwrap();
        let mut repo = TagRepo::create(dir.path()).unwrap();
        let mut material = node(GLOBAL_MATERIAL_SIZE);
        material.fields.push((0, Value::String("stone".into())));
        put(
            &mut repo,
            *b"matg",
            r"globals\globals",
            vec![block(GLOBAL_MATERIALS), material],
        );
        let mut dialogue = node(0x60);
        dialogue.fields.push((0, Value::String("status".into())));
        put(
            &mut repo,
            *b"adlg",
            r"ai\ai_dialogue_globals",
            vec![block(0), dialogue],
        );
        let mut child = node(8);
        child.bytes[..4].copy_from_slice(&FourCC(*b"nhdt").as_u32().to_le_bytes());
        child
            .fields
            .push((4, Value::Ref(TagKey::new(FourCC(*b"nhdt"), "hud"))));
        put(&mut repo, *b"weap", "item", vec![block(0), child]);
        put(&mut repo, *b"nhdt", "hud", vec![node(8)]);
        let base = Base::from_repo(&mut repo).unwrap();
        assert_eq!(base.materials, ["stone"]);
        assert_eq!(base.dialogue_names, ["status"]);
        assert!(base.tags.iter().enumerate().all(|(i, t)| i == t.0.index()));
        let id = base.find(b"weap", "item").unwrap();
        let root = base.head(id, 8).unwrap();
        let row = base.element(&root, 0, 8, 0).unwrap().unwrap();
        let target = base.reference(&row, 0).unwrap();
        assert_eq!(base.name(target), Some((FourCC(*b"nhdt"), "hud")));
        put(&mut repo, *b"scnr", "other", vec![node(4)]);
        put(&mut repo, *b"weap", r"halo1\item", vec![node(4)]);
        put(&mut repo, *b"stem", r"halo3\stem", vec![node(4)]);
        let again = Base::from_repo(&mut repo).unwrap();
        assert_eq!(base.fingerprint(), again.fingerprint());
        assert_eq!(base.tags, again.tags);

        // A registered game's store (a sandbox such as campaign-evolved)
        // shares the repo; its tags, aliases among them, are its own.
        Game::register(Game::new(
            "base-store-sandbox",
            "base-store-sandbox\\",
            tags::repo::TagFormat::Halo2,
            "Sandbox",
        ));
        repo.put(&LooseTag {
            key: TagKey::new(FourCC(*b"eqip"), r"base-store-sandbox\borrowed\grenade"),
            body: Body::Alias {
                owner: TagKey::new(FourCC(*b"weap"), "item"),
                offset: 0,
            },
        })
        .unwrap();
        let sandboxed = Base::from_repo(&mut repo).unwrap();
        assert_eq!(base.tags, sandboxed.tags);
    }

    #[test]
    fn a_missing_material_name_cannot_shift_the_indices() {
        let dir = tempfile::tempdir().unwrap();
        let mut repo = TagRepo::create(dir.path()).unwrap();
        put(
            &mut repo,
            *b"matg",
            r"globals\globals",
            vec![block(GLOBAL_MATERIALS), node(GLOBAL_MATERIAL_SIZE)],
        );
        assert!(
            stored_materials(&mut repo)
                .unwrap_err()
                .to_string()
                .contains("name 0")
        );
    }
}
