//! The stage-one Elite: the retail campaign Elite's behaviour rows, with
//! the kit's own tuning set over them. Distances use world units and
//! angles use radians.
use map::{FourCC, TagId, build::Block};
use tags::defs::{self, Defs, Record, StructDef, Target, Val};
use tags::repo::{Body, TagKey, TagRepo, TagSource, Tree, Value};

const CHAR: FourCC = FourCC(*b"char");

/// The retail campaign Elite whose behaviour rows the authored Elite takes
/// (every campaign map carries it, notes/2026-11-26-firefight-class-census.md).
pub(crate) const ELITE_TAG: &str = r"objects\characters\elite\ai\elite";

/// The character property blocks the engine looks up for every actor,
/// each through a walk up the parent chain that returns the first row or
/// none (`0x1e4a50`: block count at the property's offset, then the
/// `parent` reference). Some callers read the row without checking, so an
/// empty block faults: the movement row at `+0x5c` was the first, read by
/// `0x1f911a` at an actor's first update (`[0+4]`). The authored Elite has
/// no parent, so it carries the donor Elite's row of each, and a donor
/// without one refuses the build. Not here: `variants` (the donor's string
/// ids), `boss` and `boarding` (a row opts the class in), `patterns`
/// (authored for the map's weapon), and `swarm` (`+0x64`, the Flood
/// infection's property: the retail Elite and `ai\generic` hold no row of
/// it in 03a or any other map, so the retail Elite has none and the
/// authored one has none).
pub(crate) const PROPERTY_ROWS: &[&str] = &[
    "general",
    "vitality",
    "placement",
    "perception",
    "look",
    "movement",
    "ready",
    "engage",
    "charge",
    "evasion",
    "cover",
    "retreat",
    "search",
    "pre_search",
    "idle",
    "vocalize",
    "weapons",
];

/// The fields the kit authors over the donor's rows, by property.
pub(crate) fn authored(weapon: TagId) -> Vec<(&'static str, Vec<(&'static str, Val)>)> {
    vec![
        ("general", vec![("actor_type", Val::Int(0))]),
        (
            "vitality",
            vec![
                ("body", Val::Float(72.0)),
                ("shield", Val::Float(84.0)),
                ("legendary_body", Val::Float(90.0)),
                ("legendary_shield", Val::Float(110.0)),
            ],
        ),
        (
            "perception",
            vec![
                ("sight", Val::Float(30.0)),
                ("central_angle", Val::Float(50_f32.to_radians())),
                ("peripheral_angle", Val::Float(95_f32.to_radians())),
                ("peripheral_distance_angle", Val::Float(65_f32.to_radians())),
                ("peripheral_distance", Val::Float(13.0)),
                ("hearing", Val::Float(20.0)),
                ("notice_projectile", Val::Float(1.0)),
                ("notice_vehicle", Val::Float(1.0)),
            ],
        ),
        (
            "weapons",
            vec![
                ("weapon", Val::tag(FourCC(*b"weap"), weapon)),
                ("max_distance", Val::Float(26.0)),
                ("combat_range", Val::floats(&[4.0, 14.0])),
            ],
        ),
    ]
}

/// The campaign Elite's first row of each [`PROPERTY_ROWS`] block, as its
/// bytes, and what they were read from.
#[derive(Clone, Debug)]
pub struct EliteRows {
    /// What the rows were read from, for errors (a tag tree's path).
    pub source: String,
    pub rows: Vec<(&'static str, Vec<u8>)>,
}

fn def() -> &'static StructDef {
    Defs::builtin().group(CHAR).expect("char definition")
}

/// The campaign map whose Elite Firefight's Elite takes its rows from. The
/// tree keeps one content per tag and the others as variants; the Elite
/// differs by map, and this map's has every row [`PROPERTY_ROWS`] names.
pub const ELITE_MAP: &str = "03a_oldmombasa";

impl EliteRows {
    /// The Elite's rows from the tag tree at `tree`, as [`ELITE_MAP`] has it (`tags::repo::TagRepo`,
    /// the disc's extracted tags). A tree that does not open, or does not
    /// hold the Elite, is an error naming the path.
    pub fn from_tree(tree: &std::path::Path) -> Result<Self, String> {
        let mut repo = TagRepo::for_map(tree, ELITE_MAP).map_err(|e| {
            format!(
                "the tag tree {}: {e}; extract the disc's tags with `h2 tags extract`",
                tree.display()
            )
        })?;
        Self::from_source(&mut repo, &tree.display().to_string())
    }

    /// Read [`ELITE_TAG`]'s rows from `src` (labelled `label` in errors),
    /// walking the `parent` chain for a property the Elite has no row of.
    /// The tag missing, an alias, or a property with no row in it or its
    /// parents refuses, naming the tag and the property.
    pub fn from_source(src: &mut dyn TagSource, label: &str) -> Result<Self, String> {
        Self::at(src, ELITE_TAG, label)
    }

    /// [`Self::from_source`] of the character at `path`.
    pub(crate) fn at(src: &mut dyn TagSource, path: &str, label: &str) -> Result<Self, String> {
        let def = def();
        let mut key = TagKey::new(CHAR, path);
        // The tag and its parents, nearest first.
        let mut chain: Vec<Tree> = Vec::new();
        let mut walked: Vec<String> = Vec::new();
        for _ in 0..8 {
            let tag = src
                .read(&key)
                .map_err(|e| format!("reading {key} from {label}: {e}"))?
                .ok_or_else(|| {
                    format!(
                        "Firefight's Elite takes its behaviour rows from the campaign Elite {key}, and {label} does not hold it"
                    )
                })?;
            let Body::Tree(tree) = tag.body else {
                return Err(format!(
                    "{key} in {label} is an alias of another tag, which has no rows of its own to read"
                ));
            };
            let Some(root) = tree.nodes.first().filter(|n| n.bytes.len() >= def.size as usize) else {
                return Err(format!("{key} in {label} is truncated"));
            };
            // `parent`, the tag reference at +4 (char.txt): the tree keys a
            // reference by its datum word, 4 bytes into the field.
            let parent_at = def.field("parent").expect("character parent").offset + 4;
            let parent = root.fields.iter().find_map(|(offset, value)| match value {
                Value::Ref(parent) if *offset == parent_at => Some(parent.clone()),
                _ => None,
            });
            let refs: Vec<String> = root
                .fields
                .iter()
                .filter_map(|(offset, value)| match value {
                    Value::Ref(r) => Some(format!("{r} at +{offset:#x}")),
                    _ => None,
                })
                .collect();
            walked.push(format!("{key} [references: {}]", refs.join(", ")));
            chain.push(tree);
            match parent {
                Some(parent) => key = parent,
                None => break,
            }
        }
        let mut rows = Vec::new();
        for &name in PROPERTY_ROWS {
            let field = def.field(name).expect("character property");
            let stride = def.child(name).expect("character property").size as usize;
            let row = chain
                .iter()
                .find_map(|tree| first_row(tree, field.offset as u32, stride))
                .ok_or_else(|| {
                    format!(
                        "the campaign Elite {path} in {label} has no {name} row, which Firefight's Elite takes (walked {})",
                        walked.join(" -> ")
                    )
                })?;
            rows.push((name, row));
        }
        Ok(EliteRows {
            source: label.to_owned(),
            rows,
        })
    }
}

/// The first element of the block at `offset` in a tree's root, when it has
/// one (the count is kept in the root's bytes; the child node holds the
/// elements).
fn first_row(tree: &Tree, offset: u32, stride: usize) -> Option<Vec<u8>> {
    let root = tree.nodes.first()?;
    let at = offset as usize;
    let count = u32::from_le_bytes(root.bytes.get(at..at + 4)?.try_into().ok()?);
    if count == 0 {
        return None;
    }
    let child = root.fields.iter().find_map(|(o, value)| match value {
        Value::Block(child) if *o == offset => Some(*child),
        _ => None,
    })?;
    tree.nodes
        .get(child as usize)?
        .bytes
        .get(..stride)
        .map(<[u8]>::to_vec)
}

/// One donor row as a record of the property's definition. Its tag
/// references name the donor's tags, which the kit map does not have, so
/// each is null.
pub(crate) fn donor_record(name: &str, bytes: &[u8]) -> Result<Record, String> {
    let child = def().child(name).expect("character property");
    let mut row = defs::from_built(child, &Block::new(bytes.to_vec()))
        .map_err(|e| format!("the campaign Elite's {name} row: {e}"))?;
    for (_, value) in &mut row.fields {
        if matches!(value, Val::Ref { .. }) {
            *value = Val::Ref {
                group: u32::MAX,
                target: Target::Null,
            };
        }
    }
    Ok(row)
}

pub(super) fn elite(unit: TagId, weapon: TagId, donor: &EliteRows) -> Result<Block, String> {
    let record = elite_record(unit, weapon, donor)?;
    defs::to_built(def(), &record, &mut |_| None).map_err(|e| e.to_string())
}

/// The Elite before it is built: the donor's rows, the authored fields set
/// over them, and the authored firing pattern.
pub(crate) fn elite_record(unit: TagId, weapon: TagId, donor: &EliteRows) -> Result<Record, String> {
    let def = def();
    let err = |e: defs::DefError| e.to_string();
    let mut root = defs::default_record(def);
    root.set("unit", Val::tag(FourCC(*b"bipd"), unit)).map_err(err)?;
    for &name in PROPERTY_ROWS {
        let bytes = donor
            .rows
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, b)| b)
            .ok_or_else(|| format!("the campaign Elite from {} has no {name} row", donor.source))?;
        let mut row = donor_record(name, bytes)?;
        if let Some((_, fields)) = authored(weapon).into_iter().find(|(n, _)| *n == name) {
            for (key, value) in fields {
                row.set(key, value).map_err(err)?;
            }
        }
        root.set(name, Val::Block(vec![row])).map_err(err)?;
    }
    let pattern_set = def.child("patterns").expect("weapon patterns");
    let mut burst = defs::default_record(pattern_set.child("patterns").expect("firing pattern"));
    burst.set("burst_duration", Val::floats(&[0.35, 0.65])).map_err(err)?;
    let mut patterns = defs::default_record(pattern_set);
    patterns.set("weapon", Val::tag(FourCC(*b"weap"), weapon)).map_err(err)?;
    patterns.set("patterns", Val::Block(vec![burst])).map_err(err)?;
    root.set("patterns", Val::Block(vec![patterns])).map_err(err)?;
    Ok(root)
}

/// Invented donor rows: each property's row filled with its own byte, so
/// a row taken from the wrong property shows.
#[cfg(any(test, feature = "testkit"))]
pub(crate) fn invented_rows() -> EliteRows {
    let def = def();
    EliteRows {
        source: "invented".into(),
        rows: PROPERTY_ROWS
            .iter()
            .enumerate()
            .map(|(i, &name)| {
                let size = def.child(name).unwrap().size as usize;
                (name, vec![0x10 + i as u8; size])
            })
            .collect(),
    }
}

/// [`invented_rows`]'s rows as a built `char`: the properties in `only`
/// (all when empty) but those in `skip`, under the parent `parent`.
#[cfg(any(test, feature = "testkit"))]
pub(crate) fn invented_character(only: &[&str], skip: &[&str], parent: TagId) -> Block {
    let def = def();
    let mut root = defs::default_record(def);
    root.set("parent", Val::tag(CHAR, parent)).unwrap();
    for (name, bytes) in invented_rows().rows {
        if (!only.is_empty() && !only.contains(&name)) || skip.contains(&name) {
            continue;
        }
        root.set(name, Val::Block(vec![donor_record(name, &bytes).unwrap()])).unwrap();
    }
    defs::to_built(def, &root, &mut |_| None).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::repo::LooseTag;

    /// Every property row is the donor's, but for the fields the kit
    /// authors and the donor's tag references, which are null in the kit.
    #[test]
    fn each_row_is_the_donors_but_the_authored_fields() {
        let weapon = TagId(0xe1a0_0002);
        let donor = invented_rows();
        let root = elite_record(TagId(0xe1a0_0001), weapon, &donor).unwrap();
        let authored = authored(weapon);
        for (name, bytes) in &donor.rows {
            let Some(Val::Block(rows)) = root.get(name) else {
                panic!("{name}")
            };
            assert_eq!(rows.len(), 1, "{name}");
            let mut want = donor_record(name, bytes).unwrap();
            for (key, value) in authored
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, f)| f.clone())
                .unwrap_or_default()
            {
                want.set(key, value).unwrap();
            }
            assert_eq!(rows[0].fields, want.fields, "{name}");
            // The untouched bytes are the donor's own: every unnamed span holds
            // the donor's fill (a row the definition names whole has none).
            if !authored.iter().any(|(n, _)| n == name) {
                assert!(
                    rows[0].fields.iter().all(|(_, v)| !matches!(v, Val::Bytes(b) if !b.iter().all(|&x| x == bytes[0]))),
                    "{name} keeps the donor's bytes"
                );
            }
        }
        let Some(Val::Block(vitality)) = root.get("vitality") else {
            panic!("vitality")
        };
        assert_eq!(vitality[0].get("body"), Some(&Val::Float(72.0)));
        for name in ["boss", "boarding", "variants"] {
            assert!(
                !matches!(root.get(name), Some(Val::Block(rows)) if !rows.is_empty()),
                "{name}"
            );
        }
        assert!(defs::to_built(def(), &root, &mut |_| None).is_ok());
    }

    /// The retail Elite and its parent hold no `swarm` row (only the Flood
    /// infection does), so the rows are read without one; every other
    /// property still comes from the chain, here split over the two tags.
    #[test]
    fn the_elite_chain_is_read_without_a_swarm_row() {
        struct Two(Vec<LooseTag>);
        impl TagSource for Two {
            fn keys(&self) -> Vec<TagKey> {
                self.0.iter().map(|t| t.key.clone()).collect()
            }
            fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
                Ok(self.0.iter().find(|t| &t.key == key).cloned())
            }
            fn raw(&mut self, _: &tags::repo::RawRes) -> tags::repo::Result<Vec<u8>> {
                unreachable!("no raws")
            }
            fn groups(&self) -> Vec<map::TagGroup> {
                Vec::new()
            }
        }
        let def = def();
        let generic = TagKey::new(CHAR, r"ai\generic");
        let tree = |names: &[&str], parent: Option<&TagKey>| {
            let mut root = tags::repo::Node {
                bytes: vec![0; def.size as usize],
                count: 1,
                size: def.size,
                align: 4,
                fields: Vec::new(),
            };
            let mut nodes = Vec::new();
            for &name in names {
                let (at, size) = (def.field(name).unwrap().offset, def.child(name).unwrap().size);
                root.bytes[at as usize..at as usize + 4].copy_from_slice(&1u32.to_le_bytes());
                root.fields.push((at, Value::Block(nodes.len() as u32 + 1)));
                nodes.push(tags::repo::Node {
                    bytes: vec![0x20 + nodes.len() as u8; size as usize],
                    count: 1,
                    size,
                    align: 4,
                    fields: Vec::new(),
                });
            }
            if let Some(parent) = parent {
                root.fields.push((def.field("parent").unwrap().offset + 4, Value::Ref(parent.clone())));
            }
            root.fields.sort_by_key(|(o, _)| *o);
            let mut all = vec![root];
            all.extend(nodes);
            Tree { nodes: all, ..Tree::default() }
        };
        let elite = LooseTag {
            key: TagKey::new(CHAR, ELITE_TAG),
            body: Body::Tree(tree(&["movement"], Some(&generic))),
        };
        let rest: Vec<&str> = PROPERTY_ROWS.iter().copied().filter(|&n| n != "movement").collect();
        let parent = LooseTag { key: generic, body: Body::Tree(tree(&rest, None)) };
        let rows = EliteRows::from_source(&mut Two(vec![elite, parent]), "two tags").unwrap();
        assert_eq!(rows.rows.len(), PROPERTY_ROWS.len());
        assert!(rows.rows.iter().all(|(n, _)| *n != "swarm"));
        assert!(def.field("swarm").is_some(), "swarm is still a property of the definition");
    }

    /// A donor without a property's row is refused by the property's name.
    #[test]
    fn a_donor_without_a_row_is_refused_by_name() {
        let mut donor = invented_rows();
        donor.rows.retain(|(n, _)| *n != "movement");
        let error = elite_record(TagId(1), TagId(2), &donor).unwrap_err();
        assert_eq!(error, "the campaign Elite from invented has no movement row");
    }
}
