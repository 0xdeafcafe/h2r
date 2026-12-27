//! The level document (docs/tools/scenario-edit/level-document.md): what a
//! level's author changed of its placements, in a package, in our own
//! words. A `level` item names one, `levels/<map>.level.toml`.
//!
//! ```toml
//! version = 1
//! map = "example"
//! scenario = 'scnr:scenarios\test\example'
//! next = 2
//!
//! [[block]]
//! kind = "crates"
//! rows = 12                       # the map's own rows, counted
//! hash = "0f1e2d3c4b5a6978"       # and hashed: the level it is for
//! listed = 3                      # the map's own palette entries
//! palette = ['bloc:objects\crate'] # entries after them
//! order = "0-4 11 6-10 +1"        # every row the level has, by id
//!
//! [[block.row]]
//! id = "+1"
//!
//! [block.row.set]
//! palette_index = 'bloc:objects\crate'
//! position = [1.0, 2.0, 3.0]
//! ```
//!
//! A row's **id** is its place in the map as shipped (`11`), or a number
//! given when it was added (`+1`), never used again. A field that names
//! another thing names it by tag path, by object name or by row id, never
//! by a place in a list. Bytes no field names are kept in `raw`, so a level
//! read back is the level that was saved, byte for byte.
//!
//! The squads and where they fight are said the same way ([`encounters`]),
//! a script the author changed by its source ([`scripts`]), a cutscene's
//! camera point by where it is ([`cameras`]), and a recording by what of its
//! stream is new ([`recordings`]).
//!
//! The document says what changed: a row nobody touched is only its number
//! in `order`, and a script nobody touched is not in it. The source of a
//! script the author changed has what they kept of the map's.
//!
//! [`Level`] is the form both sides give their scenario: the editor
//! (`scenario_edit::Scenario`) and the package build (`workspace`), whose
//! tag references and string IDs are not bytes until the map is laid out.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use content_hash::Sha256;
use map::scenario_layout::{self as layout, BlockKind, FieldDef, FieldType, Role};
use serde::{Deserialize, Serialize};

pub mod cameras;
pub mod encounters;
pub mod recordings;
pub mod scripts;
pub use cameras::CamerasDoc;
pub use encounters::EncountersDoc;
pub use recordings::RecordingsDoc;
pub use scripts::ScriptsDoc;

/// The version this build writes, and the newest it reads.
pub const VERSION: u32 = 1;
/// What a level document's file name ends in.
pub const SUFFIX: &str = ".level.toml";

/// Where a package keeps the document of `map`.
pub fn file(map: &str) -> String {
    format!("levels/{}{SUFFIX}", map.to_ascii_lowercase())
}

// ------------------------------------------------------------ the blocks

/// One list of the scenario the document covers.
pub struct Shape {
    /// What the document calls it.
    pub name: &'static str,
    /// The placement block it is; none for a volume list.
    pub kind: Option<BlockKind>,
    /// Offset of its `(count, address)` pair in the `scnr` root.
    pub root: u32,
    pub stride: u32,
    /// The palette's pair in the root and its stride.
    pub palette: Option<(u32, u32)>,
    pub fields: &'static [FieldDef],
    /// Fields that are string IDs.
    pub texts: &'static [(u32, &'static str)],
    /// Lists inside an element. The document does not edit one: an added
    /// row's is the one of a row of the map (`like`).
    pub lists: &'static [u32],
}

const fn field(name: &'static str, offset: u32, ty: FieldType) -> FieldDef {
    FieldDef {
        name,
        offset,
        ty,
        role: Role::Plain,
        editable: true,
        evidence: "scenario_edit::volumes",
    }
}

const TRIGGER: &[FieldDef] = &[
    field("object name", 0x4, FieldType::I16),
    field("forward", 0xc, FieldType::Vec3),
    field("up", 0x18, FieldType::Vec3),
    field("origin", 0x24, FieldType::Vec3),
    field("extents", 0x30, FieldType::Vec3),
];
const KILL: &[FieldDef] = &[field("trigger volume", 0x0, FieldType::I16)];
const SWITCH: &[FieldDef] = &[
    field("trigger volume", 0x0, FieldType::I16),
    field("source bsp", 0x2, FieldType::I16),
    field("destination bsp", 0x4, FieldType::I16),
];

/// Every list the document covers: the placement blocks in
/// [`layout::BLOCKS`]' order, then the trigger volumes, the kill triggers
/// and the BSP switches.
pub fn shapes() -> &'static [Shape] {
    static SHAPES: LazyLock<Vec<Shape>> = LazyLock::new(|| {
        let variant: &'static [(u32, &'static str)] = &[(0x34, "variant")];
        let mut out: Vec<Shape> = layout::BLOCKS
            .iter()
            .map(|b| Shape {
                name: b.kind.name(),
                kind: Some(b.kind),
                root: b.offset,
                stride: b.stride,
                palette: b.palette.as_ref().map(|p| (p.offset, p.stride)),
                fields: b.fields,
                texts: match b.kind {
                    BlockKind::Scenery | BlockKind::Vehicles | BlockKind::Crates => variant,
                    _ => &[],
                },
                // The pathfinding references.
                lists: match b.kind {
                    BlockKind::Scenery => &[0x50],
                    BlockKind::Machines => &[0x40],
                    _ => &[],
                },
            })
            .collect();
        out.push(volume(
            "trigger_volumes",
            0x108,
            0x44,
            TRIGGER,
            &[(0x0, "name"), (0x8, "node_name")],
        ));
        out.push(volume("kill_triggers", 0x230, 0x2, KILL, &[]));
        out.push(volume("bsp_switches", 0x130, 0xe, SWITCH, &[]));
        out
    });
    &SHAPES
}

const fn volume(
    name: &'static str,
    root: u32,
    stride: u32,
    fields: &'static [FieldDef],
    texts: &'static [(u32, &'static str)],
) -> Shape {
    Shape {
        name,
        kind: None,
        root,
        stride,
        palette: None,
        fields,
        texts,
        lists: &[],
    }
}

fn shape_at(name: &str) -> Option<usize> {
    shapes().iter().position(|s| s.name == name)
}

fn key(f: &FieldDef) -> String {
    f.name.replace(' ', "_")
}

// --------------------------------------------------------------- the level

/// A row's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowId {
    /// The map's own row, by its place in the map as shipped.
    Source(u32),
    /// A row the author added.
    Added(u32),
}

impl std::fmt::Display for RowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Source(n) => write!(f, "{n}"),
            Self::Added(n) => write!(f, "+{n}"),
        }
    }
}

impl std::str::FromStr for RowId {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("{s:?} is not a row id: a number, or + and a number");
        let digits = |t: &str| {
            t.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| t.parse().ok())
                .flatten()
        };
        match s.strip_prefix('+') {
            Some(n) => digits(n).map(Self::Added).ok_or_else(bad),
            None => digits(s).map(Self::Source).ok_or_else(bad),
        }
    }
}

/// One element, with what depends on the map's layout told apart from its
/// bytes. The bytes of a field that has an entry in `refs`, `texts` or
/// `lists` are zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Element {
    pub bytes: Vec<u8>,
    /// Tag references by offset, `group:path`.
    pub refs: BTreeMap<u32, String>,
    /// String IDs by offset, by their text.
    pub texts: BTreeMap<u32, String>,
    /// Lists by offset: the map's own row whose list it holds.
    pub lists: BTreeMap<u32, u32>,
}

/// One list of a level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub ids: Vec<RowId>,
    pub elements: Vec<Element>,
    /// The tags the palette lists, `group:path`; none for an empty entry.
    pub palette: Vec<Option<String>>,
}

impl Rows {
    /// The map's own rows, each under its own number.
    pub fn shipped(elements: Vec<Element>, palette: Vec<Option<String>>) -> Self {
        Self {
            ids: (0..elements.len() as u32).map(RowId::Source).collect(),
            elements,
            palette,
        }
    }
}

/// A scenario's placements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    /// The object names, 0x24 bytes each.
    pub names: Vec<Vec<u8>>,
    /// In [`shapes`]' order.
    pub blocks: Vec<Rows>,
}

impl Level {
    /// The tags the palette of `kind` lists.
    pub fn palette(&self, kind: BlockKind) -> &[Option<String>] {
        let at = shapes().iter().position(|s| s.kind == Some(kind));
        at.and_then(|i| self.blocks.get(i)).map_or(&[], |b| &b.palette)
    }

    /// The level of a second build of a map, with its rows named by those
    /// of `source`, another build of it: so that [`LevelDoc::of`] says what
    /// takes the one to the other. A row that is the same is `source`'s, one
    /// of the same thing in the same place of the list is that one changed,
    /// and any other is added. The palettes lead with `source`'s entries and
    /// have no more after them than the rows use.
    pub fn over(self, source: &Level) -> Result<Level, String> {
        if self.blocks.len() != source.blocks.len() {
            return Err("the two levels do not have the same lists".into());
        }
        let mut blocks = Vec::with_capacity(self.blocks.len());
        for (shape, (rows, was)) in shapes().iter().zip(self.blocks.into_iter().zip(&source.blocks)) {
            blocks.push(rows.over(shape, was)?);
        }
        Ok(Level { names: self.names, blocks })
    }
}

impl Rows {
    fn over(mut self, shape: &Shape, source: &Rows) -> Result<Rows, String> {
        let what = shape.fields.iter().find(|f| f.role == Role::PaletteIndex);
        let what = what.filter(|_| shape.palette.is_some()).map(|f| f.offset as usize..(f.offset + f.ty.size()) as usize);
        let mut palette = source.palette.clone();
        if let Some(at) = &what {
            for (i, e) in self.elements.iter_mut().enumerate() {
                let n = index_at(&e.bytes[at.clone()]);
                let Some(tag) = usize::try_from(n).ok().and_then(|n| self.palette.get(n)) else { continue };
                let place = palette.iter().position(|p| p == tag).unwrap_or(palette.len());
                if place == palette.len() {
                    if tag.is_none() {
                        return Err(format!("{} {i} is of a thing that has no name", shape.name));
                    }
                    palette.push(tag.clone());
                }
                let to = i32::try_from(place).ok().and_then(|n| index_bytes(n, at.len()));
                let to = to.ok_or_else(|| format!("the {} palette is full", shape.name))?;
                e.bytes[at.clone()].copy_from_slice(&to);
            }
        }
        // The same row, its inner list (named by a row of its own map) aside.
        let same = |a: &Element, b: &Element| a.bytes == b.bytes && a.refs == b.refs && a.texts == b.texts;
        let mut used = vec![false; source.elements.len()];
        let mut ids: Vec<Option<u32>> = vec![None; self.elements.len()];
        let kind = |e: &Element| what.clone().map(|at| e.bytes[at].to_vec());
        for pass in 0..3 {
            for (i, e) in self.elements.iter().enumerate() {
                if ids[i].is_some() {
                    continue;
                }
                let free = |j: usize, fits: bool| (fits && !used[j]).then_some(j);
                let found = match (pass, source.elements.get(i)) {
                    (0, Some(own)) => free(i, same(own, e)),
                    (1, _) => (0..used.len()).find(|&j| !used[j] && same(&source.elements[j], e)),
                    (2, Some(own)) => free(i, kind(own) == kind(e)),
                    _ => None,
                };
                if let Some(j) = found {
                    used[j] = true;
                    ids[i] = Some(j as u32);
                }
            }
        }
        // An inner list is that of the row it was, wherever that is.
        let own: Vec<Option<u32>> = ids.clone();
        for (i, e) in self.elements.iter_mut().enumerate() {
            for from in e.lists.values_mut() {
                let row = own.get(*from as usize).copied().flatten();
                *from = row.ok_or_else(|| {
                    format!("{} {i} has pathfinding references no row of the other build has", shape.name)
                })?;
            }
        }
        let ids = ids.iter().enumerate().map(|(i, id)| id.map_or(RowId::Added(i as u32), RowId::Source));
        Ok(Rows { ids: ids.collect(), elements: self.elements, palette })
    }
}

/// A palette index as a row has it, and as bytes.
fn index_at(bytes: &[u8]) -> i64 {
    match *bytes {
        [a] => i64::from(a),
        [a, b] => i64::from(i16::from_le_bytes([a, b])),
        [a, b, c, d] => i64::from(i32::from_le_bytes([a, b, c, d])),
        _ => -1,
    }
}

fn index_bytes(n: i32, size: usize) -> Option<Vec<u8>> {
    match size {
        1 => u8::try_from(n).ok().map(|n| vec![n]),
        2 => i16::try_from(n).ok().map(|n| n.to_le_bytes().to_vec()),
        4 => Some(n.to_le_bytes().to_vec()),
        _ => None,
    }
}

const NAME_TEXT: usize = 0x20;

fn name_text(entry: &[u8]) -> Option<&str> {
    let text = entry.get(..NAME_TEXT)?;
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    std::str::from_utf8(&text[..end]).ok()
}

/// The object name `name` stands for: the first entry of that text.
fn name_index(names: &[Vec<u8>], name: &str) -> Option<usize> {
    names.iter().position(|e| name_text(e) == Some(name))
}

/// The hash a list's rows are known by: the bytes of the fields the
/// document can set, tag references aside.
fn hash_of(shape: &Shape, rows: &[Element]) -> String {
    let mut bytes = Vec::new();
    for r in rows {
        for f in shape.fields.iter().filter(|f| f.ty != FieldType::TagRef) {
            bytes.extend_from_slice(span(&r.bytes, f).unwrap_or_default());
        }
    }
    short_hash(&bytes)
}

fn names_hash(names: &[Vec<u8>]) -> String {
    short_hash(&names.concat())
}

fn short_hash(bytes: &[u8]) -> String {
    let mut text = Sha256::of(bytes).to_string();
    text.truncate(16);
    text
}

fn span<'a>(bytes: &'a [u8], f: &FieldDef) -> Option<&'a [u8]> {
    bytes.get(f.offset as usize..(f.offset + f.ty.size()) as usize)
}

// ------------------------------------------------------------- the document

/// A field's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Val {
    Int(i64),
    Float(f64),
    Vec([f64; 3]),
    Text(String),
}

/// A level document (module docs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelDoc {
    pub version: u32,
    /// The map's name.
    pub map: String,
    /// The scenario tag, `scnr:<path>`.
    pub scenario: String,
    /// The number the next added row takes.
    #[serde(default)]
    pub next: u32,
    /// The map's own object names, counted and hashed, when a name changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names_hash: Option<String>,
    /// The object names that changed or are new.
    #[serde(default, rename = "name", skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<NameLine>,
    #[serde(default, rename = "block", skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<BlockDoc>,
    /// The flags whose area is not the one the map's file gives them. A
    /// flag it does not name keeps that one.
    #[serde(default, rename = "area", skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<AreaDoc>,
    /// The labels of the flags that mark ground for the AI. A map has none
    /// of its own.
    #[serde(default, rename = "label", skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<LabelDoc>,
    /// What changed of the squads and of where they fight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounters: Option<EncountersDoc>,
    /// The map's own scripts that changed, and new ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scripts: Option<ScriptsDoc>,
    /// The cutscene camera points that moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cameras: Option<CamerasDoc>,
    /// The map's recordings that changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recordings: Option<RecordingsDoc>,
}

/// The area of one netgame flag, which has no bytes of its own for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaDoc {
    /// The flag's row id.
    pub flag: String,
    /// The area as `game_markers::Area` writes itself: `radius 3 below 0.5
    /// above 1.5`; [`NO_AREA`] for a flag whose area was taken off.
    pub area: String,
}

/// The area of a flag that has none.
pub const NO_AREA: &str = "none";

/// What one netgame flag marks for the AI ground, which the map has no bytes
/// for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelDoc {
    /// The flag's row id.
    pub flag: String,
    /// The label as a script reads it: `ff_drop`.
    pub label: String,
    /// A siege line's phase; none for every other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<u16>,
}

/// One object name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameLine {
    /// Its place in the names. Compiled scripts hold it, so it is kept.
    pub at: u32,
    pub name: String,
    /// The row it names, `<block>:<row id>`; none when it names nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
    /// The whole entry, for one the two above do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

/// One list that changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockDoc {
    pub kind: String,
    /// The map's own rows, counted and hashed.
    pub rows: u32,
    pub hash: String,
    /// The map's own palette entries, for a list with a palette.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed: Option<u32>,
    /// The entries after them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<String>,
    /// Every row, by id, when rows were added, removed or moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(default, rename = "row", skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<RowDoc>,
}

impl BlockDoc {
    /// Every row the level has, by id, in their order.
    pub fn ids(&self) -> Result<Vec<RowId>, String> {
        match &self.order {
            Some(order) => order_ids(order, self.rows),
            None => Ok((0..self.rows).map(RowId::Source).collect()),
        }
    }
}

/// One row that changed or is new.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowDoc {
    pub id: String,
    /// The map's own row whose inner list (its pathfinding references) an
    /// added row has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, Val>,
    /// Bytes no field says, as hex by offset.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raw: BTreeMap<String, String>,
}

/// `0-4 11 6-10 +1` for the ids in order.
fn order_text(ids: &[RowId]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < ids.len() {
        let mut j = i;
        while let (Some(&RowId::Source(a)), Some(&RowId::Source(b))) = (ids.get(j), ids.get(j + 1))
            && b == a + 1
        {
            j += 1;
        }
        out.push(if j > i {
            format!("{}-{}", ids[i], ids[j])
        } else {
            ids[i].to_string()
        });
        i = j + 1;
    }
    out.join(" ")
}

/// The ids `text` lists. `rows` is how many the map has: an id past them, or
/// one listed twice, is refused.
fn order_ids(text: &str, rows: u32) -> Result<Vec<RowId>, String> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let ids: Vec<RowId> = match word.split_once('-') {
            Some((a, b)) => match (a.parse::<RowId>()?, b.parse::<RowId>()?) {
                (RowId::Source(a), RowId::Source(b)) if a <= b && b < rows => {
                    (a..=b).map(RowId::Source).collect()
                }
                _ => {
                    return Err(format!(
                        "order {word:?} is not a run of the map's {rows} rows"
                    ));
                }
            },
            None => vec![word.parse::<RowId>()?],
        };
        out.extend(ids);
    }
    let mut seen = BTreeSet::new();
    for id in &out {
        if matches!(id, RowId::Source(n) if *n >= rows) {
            return Err(format!("order names row {id}: the map has {rows}"));
        }
        if !seen.insert(*id) {
            return Err(format!("order names row {id} twice"));
        }
    }
    Ok(out)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let bad = || format!("{text:?} is not hex bytes");
    if text.len() % 2 != 0 || !text.is_ascii() {
        return Err(bad());
    }
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|_| bad()))
        .collect()
}

/// An `f32` as the shortest decimal that reads back to it.
fn wide(x: f32) -> f64 {
    x.to_string().parse().unwrap_or(f64::from(x))
}

fn decode(f: &FieldDef, b: &[u8]) -> Option<Val> {
    let float = |at: usize| wide(f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]));
    Some(match f.ty {
        FieldType::U8 => Val::Int(i64::from(b[0])),
        FieldType::I16 => Val::Int(i64::from(i16::from_le_bytes([b[0], b[1]]))),
        FieldType::U16 => Val::Int(i64::from(u16::from_le_bytes([b[0], b[1]]))),
        FieldType::U32 => Val::Int(i64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        FieldType::F32 => Val::Float(float(0)),
        FieldType::Vec3 => Val::Vec([float(0), float(4), float(8)]),
        FieldType::TagRef => return None,
    })
}

fn encode(f: &FieldDef, v: &Val) -> Result<Vec<u8>, String> {
    let bad = || format!("{}: {v:?} is not a value it takes", key(f));
    Ok(match (f.ty, v) {
        (FieldType::U8, Val::Int(n)) => vec![u8::try_from(*n).map_err(|_| bad())?],
        (FieldType::I16, Val::Int(n)) => {
            i16::try_from(*n).map_err(|_| bad())?.to_le_bytes().to_vec()
        }
        (FieldType::U16, Val::Int(n)) => {
            u16::try_from(*n).map_err(|_| bad())?.to_le_bytes().to_vec()
        }
        (FieldType::U32, Val::Int(n)) => {
            u32::try_from(*n).map_err(|_| bad())?.to_le_bytes().to_vec()
        }
        (FieldType::F32, Val::Float(x)) => (*x as f32).to_le_bytes().to_vec(),
        (FieldType::F32, Val::Int(n)) => (*n as f32).to_le_bytes().to_vec(),
        (FieldType::Vec3, Val::Vec(v)) => {
            v.iter().flat_map(|x| (*x as f32).to_le_bytes()).collect()
        }
        _ => return Err(bad()),
    })
}

/// Whether a field names a device group.
fn names_group(f: &FieldDef) -> bool {
    f.name == layout::POWER_GROUP_FIELD || f.name == layout::POSITION_GROUP_FIELD
}

/// How a row's fields name another thing of the level.
trait Naming {
    /// Field `f`'s value by name, when it names something one name finds.
    fn name(&self, f: &FieldDef, n: i64) -> Option<Val>;
    /// The index `text` stands for in field `f`.
    fn index(&self, f: &FieldDef, text: &str) -> Result<i64, String>;
}

/// What a row's fields may name, on the level the row is in.
struct Names<'a> {
    names: &'a [Vec<u8>],
    palette: &'a [Option<String>],
    groups: &'a [RowId],
}

impl Naming for Names<'_> {
    fn name(&self, f: &FieldDef, n: i64) -> Option<Val> {
        let at = usize::try_from(n).ok()?;
        if f.role == Role::PaletteIndex {
            let tag = self.palette.get(at)?.as_ref()?;
            let first = self.palette.iter().position(|p| p.as_ref() == Some(tag));
            return (first == Some(at)).then(|| Val::Text(tag.clone()));
        }
        if names_group(f) {
            return self.groups.get(at).map(|id| Val::Text(id.to_string()));
        }
        if f.name == "name index" {
            let name = name_text(self.names.get(at)?).filter(|n| !n.is_empty())?;
            return (name_index(self.names, name) == Some(at)).then(|| Val::Text(name.to_owned()));
        }
        None
    }

    fn index(&self, f: &FieldDef, text: &str) -> Result<i64, String> {
        let found = if f.role == Role::PaletteIndex {
            self.palette.iter().position(|p| p.as_deref() == Some(text))
        } else if names_group(f) {
            let id: RowId = text.parse()?;
            self.groups.iter().position(|g| *g == id)
        } else if f.name == "name index" {
            name_index(self.names, text)
        } else {
            return Err(format!("{}: {text:?} is not a value it takes", key(f)));
        };
        found
            .map(|i| i as i64)
            .ok_or_else(|| format!("{}: the level has no \"{text}\"", key(f)))
    }
}

/// The changes that make `base` into `now`.
fn row_doc(
    shape: &Shape,
    id: RowId,
    base: &Element,
    now: &Element,
    names: &dyn Naming,
) -> Result<RowDoc, String> {
    let mut out = RowDoc {
        id: id.to_string(),
        ..RowDoc::default()
    };
    let mut made = base.clone();
    for f in shape.fields {
        let at = f.offset as usize..(f.offset + f.ty.size()) as usize;
        if f.ty == FieldType::TagRef {
            if base.refs.get(&f.offset) != now.refs.get(&f.offset) {
                let to = now.refs.get(&f.offset).cloned().unwrap_or_default();
                if !to.is_empty() {
                    made.bytes[at].fill(0);
                }
                out.set.insert(key(f), Val::Text(to));
            }
            continue;
        }
        let Some(plain) = decode(f, &now.bytes[at.clone()]) else {
            continue;
        };
        let named = match &plain {
            Val::Int(n) => names.name(f, *n),
            _ => None,
        };
        // An added row says what it names even at index 0, which its blank
        // row has already: a reference is never left to a place in a list.
        let says = matches!(id, RowId::Added(_)) && named.is_some();
        if base.bytes[at.clone()] == now.bytes[at.clone()] && !says {
            continue;
        }
        // A NaN's bits are not a number's to say: they stay raw.
        if encode(f, &plain).as_deref() != Ok(&now.bytes[at.clone()]) {
            continue;
        }
        made.bytes[at.clone()].copy_from_slice(&now.bytes[at]);
        out.set.insert(key(f), named.unwrap_or(plain));
    }
    for (at, name) in shape.texts {
        if base.texts.get(at) != now.texts.get(at) {
            out.set.insert(
                (*name).to_owned(),
                Val::Text(now.texts.get(at).cloned().unwrap_or_default()),
            );
        }
    }
    if base.lists != now.lists {
        let like: BTreeSet<u32> = now.lists.values().copied().collect();
        match (id, like.len()) {
            (RowId::Added(_), 1) => out.like = like.first().copied(),
            _ => {
                return Err(format!(
                    "{} {id}: its pathfinding references changed, which the level document does not keep",
                    shape.name
                ));
            }
        }
    }
    let mut i = 0;
    while i < now.bytes.len() {
        if made.bytes[i] == now.bytes[i] {
            i += 1;
            continue;
        }
        let from = i;
        while i < now.bytes.len() && made.bytes[i] != now.bytes[i] {
            i += 1;
        }
        out.raw
            .insert(format!("{from:#04x}"), hex(&now.bytes[from..i]));
    }
    Ok(out)
}

/// `base` with what `doc` says of it.
fn row_from(
    shape: &Shape,
    doc: &RowDoc,
    base: &Element,
    source: &[Element],
    names: &dyn Naming,
) -> Result<Element, String> {
    let at = |why: String| format!("{} {}: {why}", shape.name, doc.id);
    let mut out = base.clone();
    if let Some(like) = doc.like {
        let row = source
            .get(like as usize)
            .ok_or_else(|| at(format!("the map has no row {like} to be like")))?;
        out.lists = row.lists.clone();
    }
    for (name, value) in &doc.set {
        if let Some((offset, _)) = shape.texts.iter().find(|(_, n)| n == name) {
            let Val::Text(text) = value else {
                return Err(at(format!("{name} is text")));
            };
            out.texts.remove(offset);
            if !text.is_empty() {
                out.texts.insert(*offset, text.clone());
            }
            continue;
        }
        let f = shape
            .fields
            .iter()
            .find(|f| key(f) == *name)
            .ok_or_else(|| at(format!("it has no {name:?}")))?;
        let span = f.offset as usize..(f.offset + f.ty.size()) as usize;
        if f.ty == FieldType::TagRef {
            let Val::Text(tag) = value else {
                return Err(at(format!("{name} is a tag, group:path")));
            };
            out.refs.remove(&f.offset);
            if !tag.is_empty() {
                out.bytes[span].fill(0);
                out.refs.insert(f.offset, tag.clone());
            }
            continue;
        }
        let bytes = match value {
            Val::Text(text) => encode(f, &Val::Int(names.index(f, text).map_err(at)?)),
            v => encode(f, v),
        };
        out.bytes[span].copy_from_slice(&bytes.map_err(at)?);
    }
    for (offset, bytes) in &doc.raw {
        let start = offset
            .strip_prefix("0x")
            .and_then(|h| usize::from_str_radix(h, 16).ok())
            .ok_or_else(|| at(format!("{offset:?} is not an offset")))?;
        let bytes = unhex(bytes).map_err(at)?;
        out.bytes
            .get_mut(start..start + bytes.len())
            .ok_or_else(|| at(format!("raw {offset} runs past the row")))?
            .copy_from_slice(&bytes);
    }
    Ok(out)
}

/// The shape and the index of the row of `<block>:<row id>`.
fn named_row(level: &[Rows], of: &str) -> Result<(BlockKind, usize), String> {
    let (block, id) = of
        .split_once(':')
        .ok_or_else(|| format!("{of:?} is not <block>:<row id>"))?;
    let s = shape_at(block).ok_or_else(|| format!("{block:?} is not a list of a level"))?;
    let kind = shapes()[s]
        .kind
        .ok_or_else(|| format!("an object name does not name one of the {block}"))?;
    let id: RowId = id.parse()?;
    let at = level[s]
        .ids
        .iter()
        .position(|i| *i == id)
        .ok_or_else(|| format!("the level has no {of}"))?;
    Ok((kind, at))
}

fn name_entry(base: &[u8], name: &str, of: Option<(i16, i16)>) -> Vec<u8> {
    let mut out = base.to_vec();
    if name_text(base) != Some(name) {
        out[..NAME_TEXT].fill(0);
        let n = name.len().min(NAME_TEXT);
        out[..n].copy_from_slice(&name.as_bytes()[..n]);
    }
    if let Some((ty, _)) = of {
        out[layout::OBJECT_NAME_TYPE..][..2].copy_from_slice(&ty.to_le_bytes());
    }
    let place = of.map_or(-1, |(_, i)| i);
    out[layout::OBJECT_NAME_PLACEMENT..][..2].copy_from_slice(&place.to_le_bytes());
    out
}

fn name_line(at: usize, base: &[u8], entry: &[u8], level: &[Rows]) -> NameLine {
    let word = |o: usize| i16::from_le_bytes([entry[o], entry[o + 1]]);
    let (ty, place) = (
        word(layout::OBJECT_NAME_TYPE),
        word(layout::OBJECT_NAME_PLACEMENT),
    );
    let name = name_text(entry).unwrap_or_default().to_owned();
    let row = usize::try_from(place).ok().and_then(|i| {
        let s = shapes().iter().position(|s| {
            s.kind
                .is_some_and(|k| layout::block(k).object_type == Some(ty))
        })?;
        Some(format!("{}:{}", shapes()[s].name, level[s].ids.get(i)?))
    });
    let made = name_entry(base, &name, row.is_some().then_some((ty, place)));
    NameLine {
        at: at as u32,
        name,
        of: row,
        raw: (made != entry).then(|| hex(entry)),
    }
}

const BLANK_NAME: [u8; layout::OBJECT_NAME_STRIDE as usize] =
    [0; layout::OBJECT_NAME_STRIDE as usize];

impl LevelDoc {
    /// The document of a level of map `map` with nothing in it yet.
    pub fn blank(map: &str, scenario: &str, next: u32) -> Self {
        Self {
            version: VERSION,
            map: map.to_owned(),
            scenario: scenario.to_owned(),
            next,
            ..Self::default()
        }
    }

    /// Whether it says nothing of the level.
    pub fn is_empty(&self) -> bool {
        self.names.is_none()
            && self.named.is_empty()
            && self.blocks.is_empty()
            && self.areas.is_empty()
            && self.labels.is_empty()
            && self.encounters.is_none()
            && self.scripts.is_none()
            && self.cameras.is_none()
            && self.recordings.is_none()
    }

    /// Where the flag of row id `id` is in `level`, the level the document
    /// makes.
    pub fn flag_at(level: &Level, id: &str) -> Result<usize, String> {
        let flags = BlockKind::NetgameFlags.name();
        named_row(&level.blocks, &format!("{flags}:{id}")).map(|(_, at)| at)
    }

    /// The areas by the flag each is of, as its place in `level`, the level
    /// the document makes; none for a flag whose area was taken off.
    pub fn flag_areas(&self, level: &Level) -> Result<Vec<(usize, Option<&str>)>, String> {
        self.areas
            .iter()
            .map(|a| Ok((Self::flag_at(level, &a.flag)?, (a.area != NO_AREA).then_some(a.area.as_str()))))
            .collect()
    }

    /// What of `source`, the map's own, `now` changed; `None` when it
    /// changed nothing. `next` is the number the next added row takes. The
    /// document is read back over `source` before it is given out, so one
    /// that would lose something is an error.
    pub fn of(
        map: &str,
        scenario: &str,
        source: &Level,
        now: &Level,
        next: u32,
    ) -> Result<Option<Self>, String> {
        if source == now {
            return Ok(None);
        }
        let mut doc = Self::blank(map, scenario, next);
        if source.names != now.names {
            doc.names = Some(source.names.len() as u32);
            doc.names_hash = Some(names_hash(&source.names));
            for (i, entry) in now.names.iter().enumerate() {
                let base = source.names.get(i).map_or(&BLANK_NAME[..], Vec::as_slice);
                if i >= source.names.len() || base != entry {
                    doc.named.push(name_line(i, base, entry, &now.blocks));
                }
            }
        }
        let groups = &now.blocks[shape_at("device_groups").expect("a list of every level")].ids;
        for (shape, (was, is)) in shapes().iter().zip(source.blocks.iter().zip(&now.blocks)) {
            if was == is {
                continue;
            }
            let mut b = BlockDoc {
                kind: shape.name.to_owned(),
                rows: was.elements.len() as u32,
                hash: hash_of(shape, &was.elements),
                listed: shape.palette.map(|_| was.palette.len() as u32),
                order: (was.ids != is.ids).then(|| order_text(&is.ids)),
                ..BlockDoc::default()
            };
            for tag in is.palette.iter().skip(was.palette.len()) {
                b.palette.push(tag.clone().ok_or_else(|| {
                    format!("the {} palette has a new entry with no tag", shape.name)
                })?);
            }
            let names = Names {
                names: &now.names,
                palette: &is.palette,
                groups,
            };
            let blank = Element {
                bytes: vec![0; shape.stride as usize],
                ..Element::default()
            };
            for (id, element) in is.ids.iter().zip(&is.elements) {
                let (base, added) = match id {
                    RowId::Source(n) => (
                        was.elements.get(*n as usize).ok_or_else(|| {
                            format!("{} {id} is not a row of the map", shape.name)
                        })?,
                        false,
                    ),
                    RowId::Added(_) => (&blank, true),
                };
                if added || base != element {
                    b.changed.push(row_doc(shape, *id, base, element, &names)?);
                }
            }
            doc.blocks.push(b);
        }
        if doc.apply(source)? != *now {
            return Err(
                "the level document does not read back to the level: it is not saved".into(),
            );
        }
        Ok(Some(doc))
    }

    /// Whether the document was made over `source`, the map's own level:
    /// every list it changes is counted and hashed.
    pub fn check_source(&self, source: &Level) -> Result<(), String> {
        for b in &self.blocks {
            let s = shape_at(&b.kind)
                .ok_or_else(|| format!("{:?} is not a list of a level", b.kind))?;
            if hash_of(&shapes()[s], &source.blocks[s].elements) != b.hash {
                return Err(format!(
                    "the map's {} are not the ones the level was edited over",
                    b.kind
                ));
            }
        }
        if self
            .names_hash
            .as_ref()
            .is_some_and(|h| *h != names_hash(&source.names))
        {
            return Err("the map's object names are not the ones the level was edited over".into());
        }
        Ok(())
    }

    /// `source` with the document's changes: the level as it was saved.
    pub fn apply(&self, source: &Level) -> Result<Level, String> {
        if self.version > VERSION {
            return Err(format!(
                "the level document is version {}: this build reads up to {VERSION}",
                self.version
            ));
        }
        let mut out = source.clone();
        let mut lists = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            let s = shape_at(&b.kind)
                .ok_or_else(|| format!("{:?} is not a list of a level", b.kind))?;
            if lists.contains(&s) {
                return Err(format!("{} are listed twice", b.kind));
            }
            lists.push(s);
            let was = &source.blocks[s];
            if was.elements.len() as u32 != b.rows {
                return Err(format!(
                    "the map has {} {}, and the level was edited over {}",
                    was.elements.len(),
                    b.kind,
                    b.rows
                ));
            }
            if b.listed.is_some_and(|n| n != was.palette.len() as u32) {
                return Err(format!(
                    "the map's {} palette is not the one the level was edited over",
                    b.kind
                ));
            }
            out.blocks[s]
                .palette
                .extend(b.palette.iter().cloned().map(Some));
            if let Some(order) = &b.order {
                out.blocks[s].ids = order_ids(order, b.rows)?;
            }
        }
        if self.names.is_some_and(|n| n != source.names.len() as u32) {
            return Err("the map's object names are not the ones the level was edited over".into());
        }
        for line in &self.named {
            let at = line.at as usize;
            if at > out.names.len() {
                return Err(format!(
                    "name {:?} is at {at}: the names before it are missing",
                    line.name
                ));
            }
            let base = out.names.get(at).map_or(&BLANK_NAME[..], Vec::as_slice);
            let entry = match (&line.raw, &line.of) {
                (Some(raw), _) => unhex(raw)?,
                (None, Some(of)) => {
                    let (kind, i) = named_row(&out.blocks, of)?;
                    let ty = layout::block(kind).object_type.ok_or_else(|| {
                        format!("name {:?}: {} are no objects", line.name, kind.name())
                    })?;
                    let i = i16::try_from(i).map_err(|_| {
                        format!("name {:?}: {of} is past what a name can hold", line.name)
                    })?;
                    name_entry(base, &line.name, Some((ty, i)))
                }
                (None, None) => name_entry(base, &line.name, None),
            };
            if entry.len() != BLANK_NAME.len() {
                return Err(format!("name {:?} is not one entry long", line.name));
            }
            match out.names.get_mut(at) {
                Some(slot) => *slot = entry,
                None => out.names.push(entry),
            }
        }
        let groups = out.blocks[shape_at("device_groups").expect("a list of every level")]
            .ids
            .clone();
        for (b, &s) in self.blocks.iter().zip(&lists) {
            let shape = &shapes()[s];
            let was = &source.blocks[s].elements;
            let mut said: BTreeMap<RowId, &RowDoc> = BTreeMap::new();
            for r in &b.changed {
                if said.insert(r.id.parse()?, r).is_some() {
                    return Err(format!("{} {} is listed twice", b.kind, r.id));
                }
            }
            let rows = &out.blocks[s];
            let names = Names {
                names: &out.names,
                palette: &rows.palette,
                groups: &groups,
            };
            let blank = Element {
                bytes: vec![0; shape.stride as usize],
                ..Element::default()
            };
            let mut elements = Vec::with_capacity(rows.ids.len());
            for id in &rows.ids {
                let base = match id {
                    RowId::Source(n) => &was[*n as usize],
                    RowId::Added(_) if said.contains_key(id) => &blank,
                    RowId::Added(_) => {
                        return Err(format!(
                            "{} {id} is in the order and is not described",
                            b.kind
                        ));
                    }
                };
                elements.push(match said.remove(id) {
                    Some(r) => row_from(shape, r, base, was, &names)?,
                    None => base.clone(),
                });
            }
            if let Some(id) = said.keys().next() {
                return Err(format!(
                    "{} {id} is described and is not in the order",
                    b.kind
                ));
            }
            out.blocks[s].elements = elements;
        }
        Ok(out)
    }

    /// The numbers its added rows have, by list.
    pub fn added(&self) -> impl Iterator<Item = (&str, u32)> {
        self.blocks.iter().flat_map(|b| {
            b.changed.iter().filter_map(|r| match r.id.parse() {
                Ok(RowId::Added(n)) => Some((b.kind.as_str(), n)),
                _ => None,
            })
        })
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if doc.version == 0 || doc.version > VERSION {
            return Err(format!(
                "the level document is version {}: this build reads 1 to {VERSION}",
                doc.version
            ));
        }
        if !doc.scenario.starts_with("scnr:") {
            return Err(format!("scenario {:?} is not scnr:<path>", doc.scenario));
        }
        for b in &doc.blocks {
            let s = shape_at(&b.kind)
                .ok_or_else(|| format!("{:?} is not a list of a level", b.kind))?;
            if let Some(order) = &b.order {
                order_ids(order, b.rows)?;
            }
            for r in &b.changed {
                let id: RowId = r.id.parse()?;
                for name in r.set.keys() {
                    let shape = &shapes()[s];
                    if !shape.fields.iter().any(|f| key(f) == *name)
                        && !shape.texts.iter().any(|(_, n)| n == name)
                    {
                        return Err(format!("{} {id}: it has no {name:?}", b.kind));
                    }
                }
            }
        }
        let areas = doc.areas.iter().map(|a| ("areas", &a.flag));
        let labels = doc.labels.iter().map(|l| ("labels", &l.flag));
        let mut flags = BTreeSet::new();
        for (what, flag) in areas.chain(labels) {
            if !flags.insert((what, flag.parse::<RowId>()?)) {
                return Err(format!("flag {flag} has two {what}"));
            }
        }
        if let Some(encounters) = &doc.encounters {
            encounters.check()?;
        }
        if let Some(scripts) = &doc.scripts {
            scripts.check()?;
        }
        if let Some(cameras) = &doc.cameras {
            cameras.check()?;
        }
        if let Some(recordings) = &doc.recordings {
            recordings.check()?;
        }
        Ok(doc)
    }

    /// The document as text. One with something of the disc's in it says so
    /// ([`crate::disc_mark`]), and so does the package it is in.
    pub fn to_toml(&self) -> Result<String, String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        Ok(if self.of_the_disc() { crate::disc_mark::seal_toml(&text) } else { text })
    }

    /// Whether what it says is more than its author's own work: scripts that
    /// are the disc's in part ([`ScriptsDoc::of_the_disc`]).
    pub fn of_the_disc(&self) -> bool {
        self.scripts.as_ref().is_some_and(ScriptsDoc::of_the_disc)
    }
}

#[cfg(test)]
#[path = "level_doc_tests.rs"]
mod tests;
