//! Forge map variants as documents (docs/extensions/forge/forge-map-variants.md, "The
//! map variant file"; docs/apps/studio/studio-flow.md, "Forge variants and
//! items").
//!
//! A map variant is a Forge document (`forge_doc::ForgeDoc`). It is a
//! `map-variant` item of a package (`workspace::map_variants`; its asset id
//! is the item's, `item:<package>:<n>`), or a file a player saved in the
//! game, in the store `forge::files::variants` owns
//! (`<data>/map-variants/<map>/<file>.h2mapvariant`; its asset id is
//! `forge:<map>:<file>`). Studio reads both through that store's and the
//! document's own types; there is no second reader.
//!
//! The document lists the variant's **things**: each entry a
//! `Placement::Add` op made and each entry of the base map an entry op
//! names, with the fields the variant writes ([`things`]). A field edit
//! replaces the value of the write that gives the field its value
//! ([`set_field`]), keeps the value's type and is refused when the
//! document no longer validates.
//!
//! Save writes a `map-variant` item of the edit target
//! (`App::save_forge_item`), as every document saves
//! (docs/apps/studio/studio-flow.md, "Shared patterns"): the item the variant
//! was opened from when it is the target's, else a new one. Studio never
//! writes the store's files; the game lists a package's variants with the
//! ones saved there.
mod placed;
mod prefabs;
// The game that takes the edits as they are made, and Live.
#[cfg(feature = "native")]
mod game;

use std::path::{Path, PathBuf};

use ::workspace::GameSet;
use content::package::Kind as ItemKind;
use editor_core::either_side;
use forge::files::variants::{self as store, Source};
use forge_doc::{
    BlockKind, Edit, Endpoint, EntryOp, F32, Forge, ForgeDoc, Limits, Op, OpId, Placement,
    TagKey as ForgeTag, Value as FieldValue,
};
use serde_json::{Value, json};
use tags::defs::fourcc_text;
use tags::repo::TagKey;

#[cfg(feature = "native")]
use super::links::{Link, role_of};
use super::package_doc::{self, Refusal};
use super::{App, Doc};
use placed::{float, position};
pub(crate) use placed::spawner_add;

/// The Browser kind that lists the map variants.
pub const VARIANTS_KIND: &str = "Forge variants";
/// The Browser kind that lists the Forge palette.
pub const ITEMS_KIND: &str = "Forge items";
/// The role a variant has in a tag's `used_by`.
pub const ROLE: &str = "Forge variant";
/// The folder the block-out definitions' tags are named under.
pub const BLOCKOUT: &str = "forge\\blockout\\";

/// A variant's asset id.
pub fn asset_id(map: &str, file: &str) -> String {
    format!("forge:{map}:{file}")
}

/// One thing of a variant: an entry it added, or an entry of the base map
/// it edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    /// The entry, without its print.
    pub target: Endpoint,
    pub block: BlockKind,
    /// A base entry the variant removes.
    pub removed: bool,
    /// The fields the variant writes, in the order first written, each
    /// with the value the last write gives it.
    pub fields: Vec<(String, FieldValue)>,
    /// What the variant says of the entry beside its fields: a property,
    /// an area, a shown flag.
    pub notes: Vec<String>,
    /// The block-out definition a piece has.
    pub piece: Option<String>,
}

impl Thing {
    pub fn added(&self) -> bool {
        matches!(self.target, Endpoint::Added(_))
    }

    pub(crate) fn can_duplicate(&self) -> bool {
        self.added() && !self.removed && self.piece.is_none()
            && self.fields.iter().any(|(name, value)| name == "position" && matches!(value, FieldValue::Vec3(_)))
    }

    /// The tag the entry places: the first tag value among its fields, or
    /// its block-out definition's.
    pub fn item(&self) -> Option<ForgeTag> {
        if let Some(name) = &self.piece {
            return Some(ForgeTag {
                group: forge_doc::PIECE_GROUP.into(),
                path: format!("{BLOCKOUT}{name}"),
            });
        }
        self.fields.iter().find_map(|(_, v)| match v {
            FieldValue::Tag(Some(tag)) => Some(tag.clone()),
            _ => None,
        })
    }
}

/// An entry as the API and the window name it: `added:<op>` or
/// `base:<block>:<index>`.
pub fn target_text(target: Endpoint) -> String {
    match target.identity() {
        Endpoint::Added(id) => format!("added:{id}"),
        Endpoint::Base { block, index, .. } => format!("base:{}:{index}", block.name()),
    }
}

/// [`target_text`] read back.
pub fn parse_target(text: &str) -> Result<Endpoint, String> {
    let bad = || format!("{text:?} is not an entry (added:<op> or base:<block>:<index>)");
    let (kind, rest) = text.split_once(':').ok_or_else(bad)?;
    match kind {
        "added" => Ok(Endpoint::Added(OpId(rest.parse().map_err(|_| bad())?))),
        "base" => {
            let (block, index) = rest.rsplit_once(':').ok_or_else(bad)?;
            let block = BlockKind::from_name(block).ok_or_else(bad)?;
            Ok(Endpoint::base(block, index.parse().map_err(|_| bad())?))
        }
        _ => Err(bad()),
    }
}

fn put(fields: &mut Vec<(String, FieldValue)>, field: &str, value: &FieldValue) {
    match fields.iter_mut().find(|(name, _)| name == field) {
        Some((_, old)) => *old = value.clone(),
        None => fields.push((field.to_owned(), value.clone())),
    }
}

/// The note of an entry op that writes no field, and the word that names
/// its kind (a later note of the kind replaces an earlier one).
fn note_of(op: &EntryOp) -> Option<(String, String)> {
    match op {
        EntryOp::Property { property, .. } => {
            let text = format!("{property:?}");
            let kind = text.split('(').next().unwrap_or("").to_owned();
            Some((kind, text))
        }
        EntryOp::Area { area, .. } => Some((
            "Area".into(),
            if area.is_some() { "Area set".into() } else { "Area cleared".into() },
        )),
        EntryOp::Show { on, .. } => Some((
            "Show".into(),
            format!("Shown in a match: {}", if *on { "yes" } else { "no" }),
        )),
        _ => None,
    }
}

/// The things of a document, in the order its ops first name them. A
/// reset takes a base entry's row out, as it takes its edits out; a
/// removed added entry has no row.
pub fn things(doc: &ForgeDoc) -> Vec<Thing> {
    let mut out: Vec<Thing> = Vec::new();
    fn row(out: &mut Vec<Thing>, target: Endpoint) -> Option<&mut Thing> {
        if let Some(i) = out.iter().position(|t| t.target == target) {
            return out.get_mut(i);
        }
        let Endpoint::Base { block, .. } = target else {
            return None;
        };
        out.push(Thing {
            target,
            block,
            removed: false,
            fields: Vec::new(),
            notes: Vec::new(),
            piece: None,
        });
        out.last_mut()
    }
    for op in &doc.ops {
        match &op.edit {
            Edit::Placement(Placement::Add { block, fields, .. }) => {
                let mut thing = Thing {
                    target: Endpoint::Added(op.id),
                    block: *block,
                    removed: false,
                    fields: Vec::new(),
                    notes: Vec::new(),
                    piece: None,
                };
                for write in fields {
                    put(&mut thing.fields, &write.field, &write.value);
                }
                out.push(thing);
            }
            Edit::Entry(entry) => {
                let target = entry.target().identity();
                match entry {
                    EntryOp::Reset { .. } => out.retain(|t| t.target != target),
                    EntryOp::Remove { .. } if matches!(target, Endpoint::Added(_)) => {
                        out.retain(|t| t.target != target);
                    }
                    EntryOp::Remove { .. } => {
                        if let Some(thing) = row(&mut out, target) {
                            thing.removed = true;
                        }
                    }
                    EntryOp::Set { write, .. } => {
                        if let Some(thing) = row(&mut out, target) {
                            put(&mut thing.fields, &write.field, &write.value);
                        }
                    }
                    other => {
                        if let (Some((kind, text)), Some(thing)) =
                            (note_of(other), row(&mut out, target))
                        {
                            thing.notes.retain(|n| !n.starts_with(kind.as_str()));
                            thing.notes.push(text);
                        }
                    }
                }
            }
            Edit::Forge(Forge::Piece { target, def }) => {
                if let Some(thing) = row(&mut out, target.identity()) {
                    thing.piece = Some(def.name());
                }
            }
            _ => {}
        }
    }
    out
}

/// A value's type, as the API names it.
pub fn value_type(value: &FieldValue) -> &'static str {
    match value {
        FieldValue::Bool(_) => "bool",
        FieldValue::Int(_) => "int",
        FieldValue::Float(_) => "float",
        FieldValue::Vec2(_) => "vec2",
        FieldValue::Vec3(_) => "vec3",
        FieldValue::Vec4(_) => "vec4",
        FieldValue::Text(_) => "text",
        FieldValue::Tag(_) => "tag",
    }
}

fn tag_text(tag: &ForgeTag) -> String {
    format!("{}:{}", tag.group, tag.path)
}

/// A value as the API answers it: a boolean, a number, a list of numbers,
/// a string, or a tag as `<group>:<path>` (null for none).
pub fn value_json(value: &FieldValue) -> Value {
    let list = |v: &[F32]| json!(v.iter().map(|f| f.get()).collect::<Vec<f32>>());
    match value {
        FieldValue::Bool(b) => json!(b),
        FieldValue::Int(i) => json!(i),
        FieldValue::Float(f) => json!(f.get()),
        FieldValue::Vec2(v) => list(v),
        FieldValue::Vec3(v) => list(v),
        FieldValue::Vec4(v) => list(v),
        FieldValue::Text(t) => json!(t),
        FieldValue::Tag(Some(tag)) => json!(tag_text(tag)),
        FieldValue::Tag(None) => Value::Null,
    }
}

/// A value as the window's text box shows it.
pub fn value_text(value: &FieldValue) -> String {
    let list = |v: &[F32]| {
        v.iter()
            .map(|f| f.get().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match value {
        FieldValue::Bool(b) => b.to_string(),
        FieldValue::Int(i) => i.to_string(),
        FieldValue::Float(f) => f.get().to_string(),
        FieldValue::Vec2(v) => list(v),
        FieldValue::Vec3(v) => list(v),
        FieldValue::Vec4(v) => list(v),
        FieldValue::Text(t) => t.clone(),
        FieldValue::Tag(Some(tag)) => tag_text(tag),
        FieldValue::Tag(None) => "none".to_owned(),
    }
}

fn floats<const N: usize>(v: &Value) -> Result<[F32; N], String> {
    let list = v
        .as_array()
        .filter(|a| a.len() == N)
        .ok_or_else(|| format!("the value is a list of {N} numbers"))?;
    let mut out = [F32::new(0.0).map_err(|e| e.to_string())?; N];
    for (slot, n) in out.iter_mut().zip(list) {
        *slot = float(
            n.as_f64()
                .ok_or_else(|| format!("the value is a list of {N} numbers"))?,
        )?;
    }
    Ok(out)
}

fn tag_of(text: &str) -> Result<ForgeTag, String> {
    let text = text.strip_prefix("tag:").unwrap_or(text);
    let (group, path) = text
        .split_once(':')
        .filter(|(g, p)| !g.is_empty() && !p.is_empty())
        .ok_or_else(|| format!("{text:?} is not a tag (<group>:<path>)"))?;
    Ok(ForgeTag {
        group: group.to_owned(),
        path: path.replace('/', "\\"),
    })
}

/// A JSON value as a field value of the type `like` has: an edit keeps a
/// field's type.
pub fn value_from_json(like: &FieldValue, v: &Value) -> Result<FieldValue, String> {
    let want = value_type(like);
    let wrong = || format!("the field is a {want}; {v} is not one");
    Ok(match like {
        FieldValue::Bool(_) => FieldValue::Bool(v.as_bool().ok_or_else(wrong)?),
        FieldValue::Int(_) => FieldValue::Int(v.as_i64().ok_or_else(wrong)?),
        FieldValue::Float(_) => FieldValue::Float(float(v.as_f64().ok_or_else(wrong)?)?),
        FieldValue::Vec2(_) => FieldValue::Vec2(floats(v)?),
        FieldValue::Vec3(_) => FieldValue::Vec3(floats(v)?),
        FieldValue::Vec4(_) => FieldValue::Vec4(floats(v)?),
        FieldValue::Text(_) => FieldValue::Text(v.as_str().ok_or_else(wrong)?.to_owned()),
        FieldValue::Tag(_) => match v {
            Value::Null => FieldValue::Tag(None),
            Value::String(s) => FieldValue::Tag(Some(tag_of(s)?)),
            _ => return Err(wrong()),
        },
    })
}

/// The text of the window's box as a field value of the type `like` has.
pub fn value_from_text(like: &FieldValue, text: &str) -> Result<FieldValue, String> {
    let text = text.trim();
    let numbers = || -> Result<Value, String> {
        text.split([',', ' '])
            .filter(|p| !p.is_empty())
            .map(|p| {
                p.parse::<f64>()
                    .map(|n| json!(n))
                    .map_err(|_| format!("{p:?} is not a number"))
            })
            .collect::<Result<Vec<Value>, String>>()
            .map(Value::Array)
    };
    let v = match like {
        FieldValue::Bool(_) => match text {
            "true" | "yes" | "1" => json!(true),
            "false" | "no" | "0" => json!(false),
            _ => return Err(format!("{text:?} is not true or false")),
        },
        FieldValue::Int(_) => json!(
            text.parse::<i64>()
                .map_err(|_| format!("{text:?} is not a whole number"))?
        ),
        FieldValue::Float(_) => json!(
            text.parse::<f64>()
                .map_err(|_| format!("{text:?} is not a number"))?
        ),
        FieldValue::Vec2(_) | FieldValue::Vec3(_) | FieldValue::Vec4(_) => numbers()?,
        FieldValue::Text(_) => json!(text),
        FieldValue::Tag(_) if text.is_empty() || text.eq_ignore_ascii_case("none") => Value::Null,
        FieldValue::Tag(_) => json!(text),
    };
    value_from_json(like, &v)
}

/// The write that gives `field` of `target` its value: the last entry
/// write of the field, else the field of the add that made the entry.
fn write_of<'a>(doc: &'a mut ForgeDoc, target: Endpoint, field: &str) -> Option<&'a mut FieldValue> {
    let at = doc.ops.iter().rposition(|op| match &op.edit {
        Edit::Entry(EntryOp::Set { target: t, write }) => {
            t.identity() == target && write.field == field
        }
        _ => false,
    });
    if let Some(at) = at {
        return match &mut doc.ops[at].edit {
            Edit::Entry(EntryOp::Set { write, .. }) => Some(&mut write.value),
            _ => None,
        };
    }
    let Endpoint::Added(id) = target else {
        return None;
    };
    doc.ops.iter_mut().find(|op| op.id == id).and_then(|op| match &mut op.edit {
        Edit::Placement(Placement::Add { fields, .. }) => fields
            .iter_mut()
            .rev()
            .find(|w| w.field == field)
            .map(|w| &mut w.value),
        _ => None,
    })
}

/// Set a field the variant writes. The value keeps the field's type, and
/// a document that no longer validates is left as it was. The identity
/// changes with the bytes, so `expect` is dropped.
pub fn set_field(
    doc: &mut ForgeDoc,
    target: Endpoint,
    field: &str,
    value: FieldValue,
) -> Result<(), String> {
    let target = target.identity();
    let all = things(doc);
    let thing = all
        .iter()
        .find(|t| t.target == target)
        .ok_or_else(|| format!("the variant has no entry {}", target_text(target)))?;
    let Some((_, old)) = thing.fields.iter().find(|(name, _)| name == field) else {
        let written: Vec<&str> = thing.fields.iter().map(|(n, _)| n.as_str()).collect();
        return Err(format!(
            "the variant writes no {field:?} of {}: it writes {} (Forge sets a field the variant does not write)",
            target_text(target),
            if written.is_empty() { "no field".to_owned() } else { written.join(", ") }
        ));
    };
    if std::mem::discriminant(old) != std::mem::discriminant(&value) {
        return Err(format!(
            "{field:?} is a {}, not a {}",
            value_type(old),
            value_type(&value)
        ));
    }
    let before = doc.clone();
    match write_of(doc, target, field) {
        Some(slot) => *slot = value,
        None => return Err(format!("no write of {field:?} was found")),
    }
    doc.expect = None;
    if let Err(e) = forge_doc::validate(doc, &Limits::default()) {
        *doc = before;
        return Err(e.to_string());
    }
    Ok(())
}

/// The ID a new op of the document takes: one past the highest.
pub fn next_op_id(doc: &ForgeDoc) -> OpId {
    OpId(doc.ops.iter().map(|op| op.id.0).max().unwrap_or(0).saturating_add(1))
}

/// The endpoint an entry op names: an added entry by its op, an entry of
/// the base map with its print, which the session checks as it applies
/// the op (docs/extensions/agent/agent-api-modes.md, "Local Forge session"). The
/// print is the one the document's own entry ops carry, else the one the
/// own game's `forge.things` gave (`live`, its `things` rows).
pub fn printed(doc: &ForgeDoc, live: Option<&[Value]>, target: Endpoint) -> Result<Endpoint, String> {
    let target = target.identity();
    if matches!(target, Endpoint::Added(_)) {
        return Ok(target);
    }
    let own = doc.ops.iter().rev().find_map(|op| match &op.edit {
        Edit::Entry(entry) if entry.target().identity() == target => {
            entry.target().print().map(|_| entry.target())
        }
        _ => None,
    });
    let from_game = || {
        live?.iter().find_map(|row| {
            let id: Endpoint = serde_json::from_value(row["id"].clone()).ok()?;
            (id.identity() == target && id.print().is_some()).then_some(id)
        })
    };
    own.or_else(from_game).ok_or_else(|| {
        format!(
            "{} has no print: start the own game in Forge so forge.things gives it",
            target_text(target)
        )
    })
}

/// Append `op` to the document, which must still validate; a refused op
/// leaves the document as it was. The identity changes with the bytes, so
/// `expect` is dropped.
fn append(doc: &mut ForgeDoc, op: Op) -> Result<Op, String> {
    let before = doc.clone();
    doc.ops.push(op.clone());
    doc.format = doc.required_format();
    doc.expect = None;
    if let Err(e) = forge_doc::validate(doc, &Limits::default()) {
        *doc = before;
        return Err(e.to_string());
    }
    Ok(op)
}

/// Place `item` in `block` at `at`: a `Placement::Add` op with the
/// tag and position written. Returns the op, as the own
/// game is sent it.
pub fn place(doc: &mut ForgeDoc, block: BlockKind, item: ForgeTag, at: [f32; 3]) -> Result<Op, String> {
    let op = Op {
        id: next_op_id(doc),
        edit: placed::add(block, item, at, None)?,
    };
    append(doc, op)
}

pub(crate) fn duplicate_source(doc: &ForgeDoc, target: Endpoint) -> Option<Thing> {
    things(doc).into_iter().find(|thing| thing.target == target && thing.can_duplicate())
}

/// Copy the placement fields and properties. Labels, links and groups refer
/// to the original placement and keep their original targets.
fn duplicate(doc: &ForgeDoc, target: Endpoint, offset: f32) -> Result<ForgeDoc, String> {
    use forge_doc::Property;

    let thing = duplicate_source(doc, target).ok_or("Select an added placement stored as an ordinary Forge entry")?;
    let mut fields = Vec::with_capacity(thing.fields.len());
    for (field, mut value) in thing.fields {
        if field == "position" && let FieldValue::Vec3(at) = value {
            let [x, y, z] = at.map(|f| f.get());
            value = position([x + offset, y, z])?;
        }
        fields.push(forge_doc::FieldWrite { field, value });
    }

    let mut copy = doc.clone();
    let id = next_op_id(doc);
    append(&mut copy, Op { id, edit: Edit::Placement(Placement::Add { block: thing.block, like: None, fields }) })?;
    let saved = props(doc, target);
    let properties = [
        saved.team.map(|team| Property::Team(Some(team))),
        saved.spare_clips.map(|clips| Property::SpareClips(Some(clips))),
        saved.weight.map(|weight| Property::Weight(Some(weight))),
        saved.held.then_some(Property::PlaceAtStart(Some(false))),
        saved.games.map(|games| Property::Games(Some(games))),
    ];
    for property in properties.into_iter().flatten() {
        set_property(&mut copy, None, Endpoint::Added(id), property)?;
    }
    Ok(copy)
}

/// Move the entry `target` to `at`: an entry op that sets its position.
pub fn move_to(
    doc: &mut ForgeDoc,
    live: Option<&[Value]>,
    target: Endpoint,
    at: [f32; 3],
) -> Result<Op, String> {
    let target = printed(doc, live, target)?;
    let op = Op {
        id: next_op_id(doc),
        edit: Edit::Entry(EntryOp::Set {
            target,
            write: forge_doc::FieldWrite { field: "position".into(), value: position(at)? },
        }),
    };
    append(doc, op)
}

/// A spawn or a goal the palette adds as an entry of the variant, as
/// in-game Forge adds one: a starting point, or a netgame flag of one type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    /// The palette row's key.
    pub key: &'static str,
    pub name: &'static str,
    pub block: BlockKind,
    /// The netgame flag type a goal has (`forge_doc::builtin_label`'s).
    pub flag_type: Option<u16>,
}

/// The palette's spawn and goals.
pub const MARKERS: [Marker; 8] = [
    Marker { key: "spawn", name: "Player spawn", block: BlockKind::StartingLocations, flag_type: None },
    Marker { key: "flag-spawn", name: "Flag spawn", block: BlockKind::NetgameFlags, flag_type: Some(0) },
    Marker { key: "flag-return", name: "Flag return", block: BlockKind::NetgameFlags, flag_type: Some(1) },
    Marker { key: "bomb-spawn", name: "Bomb spawn", block: BlockKind::NetgameFlags, flag_type: Some(2) },
    Marker { key: "bomb-return", name: "Bomb return", block: BlockKind::NetgameFlags, flag_type: Some(3) },
    Marker { key: "oddball-spawn", name: "Oddball spawn", block: BlockKind::NetgameFlags, flag_type: Some(4) },
    Marker { key: "territory", name: "Territory", block: BlockKind::NetgameFlags, flag_type: Some(10) },
    Marker { key: "hill", name: "Hill corner", block: BlockKind::NetgameFlags, flag_type: Some(11) },
];

/// The palette's marker named `key`.
pub fn marker(key: &str) -> Option<&'static Marker> {
    MARKERS.iter().find(|m| m.key == key)
}

/// Add the spawn or goal `marker` at `at`, facing 0 and team 0: a
/// `Placement::Add` op of its block with its fields written.
pub fn place_marker(doc: &mut ForgeDoc, marker: &str, at: [f32; 3]) -> Result<Op, String> {
    let m = self::marker(marker).ok_or_else(|| {
        format!(
            "{marker:?} is not a spawn or goal ({})",
            MARKERS.iter().map(|m| m.key).collect::<Vec<_>>().join(", ")
        )
    })?;
    let write = |field: &str, value: FieldValue| forge_doc::FieldWrite { field: field.into(), value };
    let mut fields = vec![
        write("position", position(at)?),
        write("facing", FieldValue::Float(float(0.0)?)),
        write("team", FieldValue::Int(0)),
    ];
    if let Some(kind) = m.flag_type {
        fields.push(write("type", FieldValue::Int(kind.into())));
    }
    let op = Op {
        id: next_op_id(doc),
        edit: Edit::Placement(Placement::Add { block: m.block, like: None, fields }),
    };
    append(doc, op)
}

/// What the variant says of an entry's properties, by the document's ops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Props {
    pub team: Option<u8>,
    pub spare_clips: Option<u8>,
    pub weight: Option<forge_doc::SpawnWeight>,
    /// An item spawner held back at a round's start.
    pub held: bool,
    pub games: Option<forge_doc::games::GameSet>,
}

/// The properties `target` has in `doc`.
pub fn props(doc: &ForgeDoc, target: Endpoint) -> Props {
    let id = target.identity();
    Props {
        team: forge_doc::teams(&doc.ops).get(&id).copied(),
        spare_clips: forge_doc::spare_clips(&doc.ops).get(&id).copied(),
        weight: forge_doc::spawn_weights(&doc.ops).get(&id).copied(),
        held: forge_doc::held_at_start(&doc.ops).contains(&id),
        games: forge_doc::object_games(&doc.ops).get(&id).copied(),
    }
}

/// Set or clear a property of the entry `target`: an entry op that the
/// document must still validate with (a team is an item spawner's, a weight
/// a starting point's, game types an object's).
pub fn set_property(
    doc: &mut ForgeDoc,
    live: Option<&[Value]>,
    target: Endpoint,
    property: forge_doc::Property,
) -> Result<Op, String> {
    let target = printed(doc, live, target)?;
    let op = Op { id: next_op_id(doc), edit: Edit::Entry(EntryOp::Property { target, property }) };
    append(doc, op)
}

/// The field that turns an entry of `block`, and whether it is a single
/// facing angle (the markers) rather than three angles.
pub fn rotation_field(block: BlockKind) -> (&'static str, bool) {
    match block {
        BlockKind::StartingLocations | BlockKind::NetgameFlags => ("facing", true),
        BlockKind::NetgameEquipment => ("orientation", false),
        _ => ("rotation", false),
    }
}

/// Turn the entry `target` to `ypr`: an entry op that sets its rotation
/// (a facing, for a spawn or a goal, takes the first angle).
pub fn rotate(
    doc: &mut ForgeDoc,
    live: Option<&[Value]>,
    target: Endpoint,
    ypr: [f32; 3],
) -> Result<Op, String> {
    let target = printed(doc, live, target)?;
    let block = match target.identity() {
        Endpoint::Base { block, .. } => block,
        Endpoint::Added(id) => things(doc)
            .iter()
            .find(|t| t.target == Endpoint::Added(id))
            .map(|t| t.block)
            .ok_or_else(|| format!("the variant has no entry {}", target_text(target)))?,
    };
    let (field, facing) = rotation_field(block);
    let value = if facing { FieldValue::Float(float(f64::from(ypr[0]))?) } else { position(ypr)? };
    let op = Op {
        id: next_op_id(doc),
        edit: Edit::Entry(EntryOp::Set {
            target,
            write: forge_doc::FieldWrite { field: field.into(), value },
        }),
    };
    append(doc, op)
}

/// Delete the entry `target`: an entry op that removes it.
pub fn delete(doc: &mut ForgeDoc, live: Option<&[Value]>, target: Endpoint) -> Result<Op, String> {
    let target = printed(doc, live, target)?;
    let op = Op { id: next_op_id(doc), edit: Edit::Entry(EntryOp::Remove { target }) };
    append(doc, op)
}

/// Put the base entry `target` back as the map has it: an entry op that
/// covers its earlier ops.
pub fn reset(doc: &mut ForgeDoc, live: Option<&[Value]>, target: Endpoint) -> Result<Op, String> {
    let target = printed(doc, live, target)?;
    let op = Op { id: next_op_id(doc), edit: Edit::Entry(EntryOp::Reset { target }) };
    append(doc, op)
}

/// How many things of the document place the tag `key`: a tag value among
/// their fields, or a block-out definition of that name.
pub fn places(doc: &ForgeDoc, key: &TagKey) -> usize {
    let group = fourcc_text(key.group);
    things(doc)
        .iter()
        .filter(|t| !t.removed)
        .filter(|t| {
            let piece = t.item().filter(|_| t.piece.is_some());
            let fields = t.fields.iter().filter_map(|(_, v)| match v {
                FieldValue::Tag(Some(tag)) => Some(tag.clone()),
                _ => None,
            });
            piece.into_iter().chain(fields).any(|tag| {
                tag.group.trim() == group.trim() && tag.path.eq_ignore_ascii_case(&key.path)
            })
        })
        .count()
}

/// A `map-variant` item of the set, read.
#[derive(Clone, Debug)]
pub struct Packaged {
    /// `item:<package>:<n>`.
    pub asset: String,
    pub package: String,
    /// The source's stem.
    pub file: String,
    /// The source's file, for a local package.
    pub path: Option<PathBuf>,
    pub doc: ForgeDoc,
}

/// The set's `map-variant` items that read, in the set's order. One that
/// does not read is a finding of its package's check, not a row.
pub fn packaged(set: &GameSet) -> Vec<Packaged> {
    ::workspace::map_variants(&set.loaded())
        .into_iter()
        .filter_map(|v| {
            let doc = ::workspace::read_map_variant(&v.bytes).ok()?;
            let dir = set
                .listed
                .iter()
                .find(|l| l.id == v.package)
                .and_then(|l| l.dir.as_deref());
            Some(Packaged {
                asset: format!("item:{}:{}", v.package, v.item),
                path: dir.map(|d| Path::new(d).join(&v.source)),
                package: v.package,
                file: v.stem,
                doc,
            })
        })
        .collect()
}

/// The set's `map-variant` items as the game's store holds them: what a
/// game variant's suggestions are chosen from, with the saved ones
/// (`store::suggestable_with`).
#[cfg(feature = "native")]
pub fn store_packaged(set: &GameSet) -> Vec<store::Packaged> {
    boot::packages::packaged_variants(&set.loaded())
}

/// A variant a player saved in the game or fetched from Live, of any map.
#[derive(Clone, Debug)]
pub struct Stored {
    pub map: String,
    pub file: String,
    pub name: String,
    pub base: forge_doc::Sha256,
    pub id: forge_doc::Sha256,
    /// Saved here, so it opens; a fetched one is listed only.
    pub saved: bool,
}

/// The store's own variants, of every map: the files, without the set's.
pub fn stored(data: &Path) -> Result<Vec<Stored>, String> {
    Ok(store::suggestable_with(data, &[])
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| Stored {
            saved: s.source == Source::Saved,
            map: s.map,
            file: s.file,
            name: s.name,
            base: s.base,
            id: s.id,
        })
        .collect())
}

/// The variants that place `key`, as `used_by` links: the set's items,
/// then the ones saved in the game.
#[cfg(feature = "native")]
pub fn users(data: &Path, set: &GameSet, key: &TagKey) -> Vec<Link> {
    let mut out = Vec::new();
    let mut push = |asset: String, doc: &ForgeDoc| {
        let n = places(doc, key);
        if n > 0 {
            out.push(Link {
                asset,
                role: ROLE,
                via: format!("{n} placed in {}", doc.title),
            });
        }
    };
    for p in packaged(set) {
        push(p.asset, &p.doc);
    }
    for s in stored(data).unwrap_or_default() {
        if !s.saved {
            continue;
        }
        if let Ok(doc) = store::load_with(data, &s.map, &s.file, Some(&s.base), &[]) {
            push(asset_id(&s.map, &s.file), &doc);
        }
    }
    out
}

/// The tags a document places, as `uses` links: one per tag, with the
/// number of entries that place it.
#[cfg(feature = "native")]
pub fn uses(doc: &ForgeDoc) -> Vec<Link> {
    let mut counts: Vec<(ForgeTag, usize)> = Vec::new();
    for thing in things(doc).iter().filter(|t| !t.removed) {
        let Some(tag) = thing.item() else { continue };
        match counts.iter_mut().find(|(t, _)| *t == tag) {
            Some((_, n)) => *n += 1,
            None => counts.push((tag, 1)),
        }
    }
    counts
        .into_iter()
        .map(|(tag, n)| Link {
            asset: format!("tag:{}:{}", tag.group, tag.path),
            role: role_of(tag.group.trim()),
            via: format!("{n} placed"),
        })
        .collect()
}

/// Where an open variant was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A file of the game's store. A save makes it an item of the edit
    /// target; the file stays as it is.
    Store,
    /// A `map-variant` item: its id, and its source's file when the
    /// package is a local one.
    Item { id: String, path: Option<PathBuf> },
}

/// The variant open as a document.
#[derive(Clone, Debug)]
pub struct Open {
    pub map: String,
    /// The store file's stem, or the item source's.
    pub file: String,
    pub origin: Origin,
    pub doc: ForgeDoc,
    /// The document as it was read or last saved.
    saved: ForgeDoc,
    undo: Vec<ForgeDoc>,
    redo: Vec<ForgeDoc>,
    /// The entry the window shows the fields of ([`target_text`]).
    pub selected: Option<String>,
    /// Ordered members of the palette selection, pivot first.
    pub selection: Vec<String>,
}

impl Open {
    /// `doc`, as read from `origin` under the file stem `file`, with no
    /// edits.
    pub fn new(file: &str, origin: Origin, doc: ForgeDoc) -> Self {
        Open {
            map: doc.base.map.clone(),
            file: file.to_owned(),
            origin,
            saved: doc.clone(),
            doc,
            undo: Vec::new(),
            redo: Vec::new(),
            selected: None,
            selection: Vec::new(),
        }
    }

    pub fn asset(&self) -> String {
        match &self.origin {
            Origin::Store => asset_id(&self.map, &self.file),
            Origin::Item { id, .. } => id.clone(),
        }
    }

    /// What the game's Forge saved of this variant, as one step of the Undo.
    /// It is unsaved here while a package is what holds the variant.
    #[cfg(not(feature = "native"))]
    pub(super) fn take(&mut self, doc: ForgeDoc) {
        if self.origin == Origin::Store {
            self.saved = doc.clone();
        }
        self.undo.push(std::mem::replace(&mut self.doc, doc));
        self.redo.clear();
        self.selected = None;
        self.selection.clear();
    }

    /// Unsaved: a field edit since the last save, or a store's variant no
    /// package holds yet.
    pub fn dirty(&self) -> bool {
        self.doc != self.saved
    }

    /// The package the variant is an item of.
    pub fn package(&self) -> Option<&str> {
        match &self.origin {
            Origin::Store => None,
            Origin::Item { id, .. } => id.strip_prefix("item:")?.rsplit_once(':').map(|(p, _)| p),
        }
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// The document before and after each step, the next one first.
    pub fn changes(&self, undo: bool) -> impl Iterator<Item = (&ForgeDoc, &ForgeDoc)> {
        either_side(&self.doc, if undo { self.undo.iter() } else { self.redo.iter() }, undo)
    }

    /// The document as `forge.variant.read` answers it.
    pub fn json(&self) -> Value {
        let mut v = doc_json(&self.asset(), &self.map, &self.file, &self.doc);
        v["dirty"] = json!(self.dirty());
        v["package"] = json!(self.package());
        v["open"] = json!(true);
        v["selected"] = json!(self.selected);
        v
    }
}

/// A variant's things as the API answers them.
pub fn doc_json(asset: &str, map: &str, file: &str, doc: &ForgeDoc) -> Value {
    let games = forge_doc::object_games(&doc.ops);
    let rows: Vec<Value> = things(doc)
        .iter()
        .map(|t| {
            json!({
                "target": target_text(t.target),
                "block": t.block.name(),
                "added": t.added(),
                "removed": t.removed,
                "item": t.item().map(|tag| format!("tag:{}:{}", tag.group, tag.path)),
                "piece": t.piece,
                "games": forge_doc::OBJECT_BLOCKS.contains(&t.block).then(|| {
                    games.get(&t.target.identity()).copied().unwrap_or(forge_doc::games::GameSet::ALL)
                }),
                "notes": t.notes,
                "fields": t.fields.iter().map(|(name, value)| json!({
                    "field": name,
                    "type": value_type(value),
                    "value": value_json(value),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "asset": asset,
        "map": map,
        "file": file,
        "name": doc.title,
        "author": doc.author,
        "description": doc.description,
        "ops": doc.ops.len(),
        "things": rows,
    })
}

/// A field edit, a save or a selection of the open variant.
#[derive(Clone, Debug, PartialEq)]
pub enum ForgeAction {
    /// Set a field the variant writes of the entry `target`.
    Set {
        target: String,
        field: String,
        value: FieldValue,
    },
    /// Write the variant as a `map-variant` item of the edit target.
    Save,
    /// Show an entry's fields.
    Select(Option<String>),
    ToggleSelection(String),
    /// Place a palette item: a `Placement::Add` op. Sent to the own game
    /// in Forge as `forge.propose` (docs/apps/studio/game-view.md, "Forge in
    /// the own game").
    Place {
        block: BlockKind,
        item: ForgeTag,
        at: [f32; 3],
    },
    /// Move an entry: an entry op setting its position, sent as Place is.
    Move { target: String, at: [f32; 3] },
    /// Copy an added placement beside the original, in one variant edit.
    Duplicate { target: String, offset: f32 },
    /// Turn an entry: an entry op setting its rotation, sent as Place is.
    Rotate { target: String, ypr: [f32; 3] },
    /// Add a spawn or a goal ([`MARKERS`]) at a point.
    PlaceMarker { marker: String, at: [f32; 3] },
    /// Set or clear a property of an entry.
    SetProperty { target: String, property: forge_doc::Property },
    /// Delete an entry: an entry op removing it, sent as Place is.
    Delete { target: String },
    /// Put a base entry back as the map has it: an entry op that covers
    /// the entry's earlier ops.
    Reset { target: String },
    /// Write the variant file to a path (`App::forge_export`). In the browser
    /// it is the name of the file that is downloaded.
    Export(PathBuf),
    /// Ask the own game in Forge for its things again (`forge.things`).
    #[cfg(feature = "native")]
    Refresh,
    /// Choose a tool in the paired monitor.
    #[cfg(feature = "native")]
    Tool(agent_proto::forge::Tool),
    /// Start the own game in Forge on the open map, opening with this
    /// document when it is a variant of that map (`game.start {forge}`).
    #[cfg(feature = "native")]
    Play,
    /// Upload the open variant to the signed-in Live account, with the
    /// PNG at `preview` when there is one.
    #[cfg(feature = "native")]
    Upload { preview: Option<String> },
    /// Render the open map's view as the variant's preview picture
    /// (`view.snapshot` of the World camera) and keep it for **Upload**.
    #[cfg(feature = "native")]
    Preview,
}

/// The Forge variant document's state.
#[derive(Default)]
pub struct ForgeVariants {
    /// The palette choice awaiting a surface click, scoped to its document.
    pub armed: Option<(String, Value)>,
    pub open: Option<Open>,
    /// The Open variant dialog is up (`forge.variant.picker`).
    pub picker: bool,
    /// The own game's Forge session as its last `forge.things` answered.
    pub live: LiveThings,
    /// What the games in the page have of the variant.
    #[cfg(not(feature = "native"))]
    pub(super) page: super::forge_page::WithGames,
}

/// What the own game in Forge last said of its things.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveThings {
    /// `forge.things`' rows; `None` before the first answer.
    pub things: Option<Vec<Value>>,
    /// Why the last `forge.propose` or `forge.things` was refused.
    pub error: Option<String>,
    /// The game's object pool, `(used, limit)`, as `forge.capacity` last
    /// answered; `None` before the first answer.
    pub pool: Option<(u32, u32)>,
    /// The latest confirmed tool of the paired monitor.
    pub tool: Option<agent_proto::forge::Tool>,
    /// Why the game opened without the variant it was started with.
    pub refused: Option<String>,
}

impl LiveThings {
    /// The rows that the session changes.
    pub fn changed(&self) -> usize {
        self.things.as_deref().map_or(0, |t| t.iter().filter(|r| r["changed"] == true).count())
    }
}

/// A store variant's id in parts.
fn split(asset: &str) -> Option<(&str, &str)> {
    asset.strip_prefix("forge:")?.split_once(':')
}

impl App {
    /// The variant `map`/`file` a player saved, as the store reads it.
    pub fn forge_variant_doc(&self, map: &str, file: &str) -> Result<ForgeDoc, String> {
        let data = self.data_root();
        let listed = stored(&data)?;
        let Some(s) = listed
            .iter()
            .find(|s| s.map == map && s.file == file && s.saved)
        else {
            return Err(format!(
                "no saved map variant {} (the Forge variants kind lists them; one from Live is duplicated in the game first)",
                asset_id(map, file)
            ));
        };
        store::load_with(&data, map, file, Some(&s.base), &[]).map_err(|e| e.to_string())
    }

    /// The **Forge variants** kind's rows: the set's `map-variant` items,
    /// then the variants saved in the game and fetched from Live, of
    /// every map.
    pub fn forge_variant_list(&self, text: &str, limit: usize) -> Result<Value, String> {
        let data = self.data_root();
        let set = super::package_set::read_set(&data);
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let keep = |hay: String| {
            let hay = hay.to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        };
        let mut rows = Vec::new();
        // The page puts what it saves with the game's maps too: one row does.
        #[cfg(not(feature = "native"))]
        let mut twice = std::collections::BTreeSet::new();
        for p in packaged(&set) {
            let map = &p.doc.base.map;
            #[cfg(not(feature = "native"))]
            twice.extend(p.doc.id().ok().map(|id| id.to_string()));
            if !keep(format!("{} {map} {} {} forge variant", p.doc.title, p.file, p.package)) {
                continue;
            }
            rows.push(json!({
                "asset": p.asset,
                "root": "forge",
                "kind": VARIANTS_KIND,
                "name": p.doc.title,
                "map": map,
                "file": p.file,
                "source": "package",
                "package": p.package,
                "editable": true,
                "badge": format!("variant of {map} in {}", p.package),
                "id": p.doc.id().ok().map(|id| id.to_string()),
                "base": p.doc.base.sha256.to_string(),
                "things": things(&p.doc).len(),
                "maps": [map],
            }));
        }
        for s in stored(&data)? {
            #[cfg(not(feature = "native"))]
            if twice.contains(&s.id.to_string()) {
                continue;
            }
            if !keep(format!("{} {} {} forge variant", s.name, s.map, s.file)) {
                continue;
            }
            let things = s
                .saved
                .then(|| store::load_with(&data, &s.map, &s.file, Some(&s.base), &[]).ok())
                .flatten()
                .map(|doc| things(&doc).len());
            rows.push(json!({
                "asset": asset_id(&s.map, &s.file),
                "root": "forge",
                "kind": VARIANTS_KIND,
                "name": s.name,
                "map": s.map,
                "file": s.file,
                "source": if s.saved { "saved" } else { "live" },
                "package": null,
                "editable": s.saved,
                "badge": format!("variant of {}, saved in the game", s.map),
                "id": s.id.to_string(),
                "base": s.base.to_string(),
                "things": things,
                "maps": [s.map],
            }));
        }
        let total = rows.len();
        rows.truncate(limit);
        Ok(json!({
            "root": "forge",
            "rows": rows,
            "total": total,
            "limit": limit,
            "truncated": total > limit,
            "maps": [],
            "kinds": Self::forge_kinds(),
            "problems": [],
        }))
    }

    /// Show `doc` as the Forge variant document. The open one comes
    /// forward; another is refused while the open one has unsaved edits.
    fn show_forge_variant(
        &mut self,
        asset: &str,
        file: &str,
        origin: Origin,
        doc: impl FnOnce(&Self) -> Result<ForgeDoc, String>,
    ) {
        if let Some(open) = &self.forge_variants.open {
            if open.asset() == asset {
                self.open_doc(Doc::Forge);
                return self.forge_over_level();
            }
            if open.dirty() {
                return self.error(format!(
                    "{} has unsaved edits: save it, or undo them, before opening another",
                    open.doc.title
                ));
            }
        }
        match doc(self) {
            Ok(doc) => {
                // Every preview step belongs to the old document. Clear it
                // before installing the new variant and replay its own steps.
                if self.forge_mode_on() && let Err(why) = self.forge_mode_set(false) {
                    return self.error(why);
                }
                self.forge_variants.armed = None;
                self.forge_variants.open = Some(Open::new(file, origin, doc));
                self.open_doc(Doc::Forge);
                self.forge_over_level();
            }
            Err(e) => self.error(e),
        }
    }

    /// Show the open variant over its level, when that level is the one
    /// open: a variant opened from a list has a picture as one made there
    /// has. When the mode can't come on the document stays, and why is said.
    fn forge_over_level(&mut self) {
        let level = self.session.map_name();
        let its_level = self.forge_variants.open.as_ref().is_some_and(|o| level == Some(o.doc.base.map.as_str()));
        if its_level && !self.forge_mode_on() && let Err(why) = self.forge_mode_set(true) {
            self.error(why);
        }
    }

    /// [`super::Action::OpenAsset`] for `forge:<map>:<file>`: a variant
    /// saved in the game, as a document.
    pub fn open_forge_variant(&mut self, map: &str, file: &str) {
        self.show_forge_variant(&asset_id(map, file), file, Origin::Store, |app| {
            app.forge_variant_doc(map, file)
        });
    }

    /// [`super::Action::OpenAsset`] for a `map-variant` item
    /// (`app::assets::open_item`): the item's source as a document.
    /// `path` is the source's file, for a local package.
    pub(super) fn open_forge_item(
        &mut self,
        asset: &str,
        source: &str,
        bytes: Option<&[u8]>,
        path: Option<PathBuf>,
    ) {
        let Some(stem) = ::workspace::map_variant_stem(source) else {
            return self.error(format!("{asset}: {source} is not a <name>.h2mapvariant file"));
        };
        let origin = Origin::Item { id: asset.to_owned(), path };
        self.show_forge_variant(asset, stem, origin, |_| {
            let bytes = bytes.ok_or_else(|| format!("{asset}: {source} is not in the package"))?;
            ::workspace::read_map_variant(bytes).map_err(|e| format!("{asset}: {e}"))
        });
    }

    /// Write the open variant as a `map-variant` item of the package
    /// `target`: the item it was opened from when that is `target`'s, else
    /// a new item at `map-variants/<map>/<name>.h2mapvariant`. The
    /// document is then that item.
    pub(crate) fn save_forge_item(&mut self, target: &str) -> Result<PathBuf, Refusal> {
        let data = self.data_root();
        let open = self
            .forge_variants
            .open
            .as_ref()
            .ok_or_else(|| Refusal::Refused("no Forge variant is open".into()))?;
        let play = forge_doc::play_form(&open.doc);
        play.check_variant().map_err(|e| Refusal::Refused(e.to_string()))?;
        let bytes = play.canonical_json().map_err(|e| Refusal::Refused(e.to_string()))?;
        let origin = match &open.origin {
            Origin::Item { path, .. } => path.clone(),
            Origin::Store => None,
        };
        let suggested = format!(
            "map-variants/{}/{}.{}",
            open.map,
            super::edit_target::slug_of(&open.doc.title),
            store::VARIANT_EXT
        );
        let path = package_doc::put_document(
            &data,
            target,
            ItemKind::MapVariant,
            origin.as_deref(),
            &suggested,
            bytes.as_bytes(),
        )?;
        let id = super::package_set::item_at_path(&super::package_set::read_set(&data), ItemKind::MapVariant, &path)
            .ok_or_else(|| Refusal::Failed(format!("{} was written and is no item of {target}", path.display())))?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        #[cfg(not(feature = "native"))]
        let was = self.forge_variants.open.as_ref().map(|open| open.saved.clone());
        if let Some(open) = self.forge_variants.open.as_mut() {
            if let Some(stem) = stem {
                open.file = stem;
            }
            open.origin = Origin::Item { id, path: Some(path.clone()) };
            open.saved = open.doc.clone();
        }
        #[cfg(not(feature = "native"))]
        if let Some(was) = was {
            self.forge_to_the_games(&was);
        }
        Ok(path)
    }

    /// [`super::Action::Forge`].
    pub(super) fn run_forge(&mut self, action: ForgeAction) {
        // The Live account and paired monitor need no open edit.
        #[cfg(feature = "native")]
        let Some(action) = self.forge_outside(action) else { return };
        let mut live = self.forge_variants.live.things.clone();
        // A base entry's print, from the map's own data.
        let prints = self.forge_map_prints(&action);
        if !prints.is_empty() {
            live.get_or_insert_with(Vec::new).extend(prints);
        }
        let driving = self.forge_game();
        let Some(open) = self.forge_variants.open.as_mut() else {
            return self.error("no Forge variant is open (shell.open {asset: forge:<map>:<file>})");
        };
        match action {
            ForgeAction::Select(target) => {
                open.selection.clear();
                open.selected = target;
            }
            ForgeAction::ToggleSelection(target) => {
                if open.selection.is_empty() {
                    open.selection.extend(open.selected.clone());
                }
                if open.selection.contains(&target) {
                    open.selection.retain(|t| t != &target);
                } else {
                    open.selection.push(target);
                }
                open.selected = open.selection.last().cloned();
            }
            ForgeAction::Set { target, field, value } => {
                let before = open.doc.clone();
                let done = parse_target(&target)
                    .and_then(|t| set_field(&mut open.doc, t, &field, value));
                match done {
                    Ok(()) if open.doc != before => {
                        open.undo.push(before);
                        open.redo.clear();
                    }
                    Ok(()) => {}
                    Err(e) => self.error(e),
                }
            }
            ForgeAction::Save => {
                let target = match self.save_package(None) {
                    Ok(target) => target,
                    Err(why) => return self.error(why),
                };
                match self.save_forge_item(&target) {
                    Ok(path) => self.info(format!("saved {}", path.display())),
                    Err(Refusal::Params(why) | Refusal::Refused(why) | Refusal::Failed(why)) => {
                        self.error(why)
                    }
                }
            }
            ForgeAction::Duplicate { target, offset } => {
                match parse_target(&target).and_then(|target| duplicate(&open.doc, target, offset)) {
                    Ok(copy) => {
                        let added = copy.ops[open.doc.ops.len()..].to_vec();
                        open.undo.push(std::mem::replace(&mut open.doc, copy));
                        open.redo.clear();
                        if driving {
                            self.forge_propose_batch(added);
                        }
                    }
                    Err(why) => self.error(why),
                }
            }
            edit @ (ForgeAction::Place { .. }
            | ForgeAction::Move { .. }
            | ForgeAction::Rotate { .. }
            | ForgeAction::PlaceMarker { .. }
            | ForgeAction::SetProperty { .. }
            | ForgeAction::Delete { .. }
            | ForgeAction::Reset { .. }) => {
                let before = open.doc.clone();
                let placed = matches!(edit, ForgeAction::Place { .. } | ForgeAction::PlaceMarker { .. });
                let made = match edit {
                    ForgeAction::Place { block, item, at } => place(&mut open.doc, block, item, at),
                    ForgeAction::Move { target, at } => parse_target(&target)
                        .and_then(|t| move_to(&mut open.doc, live.as_deref(), t, at)),
                    ForgeAction::Rotate { target, ypr } => parse_target(&target)
                        .and_then(|t| rotate(&mut open.doc, live.as_deref(), t, ypr)),
                    ForgeAction::PlaceMarker { marker, at } => place_marker(&mut open.doc, &marker, at),
                    ForgeAction::SetProperty { target, property } => parse_target(&target)
                        .and_then(|t| set_property(&mut open.doc, live.as_deref(), t, property)),
                    ForgeAction::Delete { target } => parse_target(&target)
                        .and_then(|t| delete(&mut open.doc, live.as_deref(), t)),
                    ForgeAction::Reset { target } => parse_target(&target)
                        .and_then(|t| reset(&mut open.doc, live.as_deref(), t)),
                    _ => Err("not a Forge edit".into()),
                };
                match made {
                    Ok(op) => {
                        open.undo.push(before);
                        open.redo.clear();
                        // What was just placed is in hand.
                        if placed {
                            open.selection.clear();
                            open.selected = Some(target_text(Endpoint::Added(op.id)));
                        }
                        // The own game in Forge takes the same op
                        // (docs/apps/studio/game-view.md, "Forge in the own game").
                        if driving {
                            self.forge_propose(op);
                        }
                    }
                    Err(e) => self.error(e),
                }
            }
            ForgeAction::Export(path) => {
                if let Err(e) = self.forge_export(&path) {
                    self.error(e);
                }
            }
            #[cfg(feature = "native")]
            ForgeAction::Refresh => self.pairing.requests.push(crate::play::pair::Request::ForgeThings),
            #[cfg(feature = "native")]
            ForgeAction::Play => self.pairing.requests.push(crate::play::pair::Request::StartOwnForge),
            #[cfg(feature = "native")]
            ForgeAction::Preview | ForgeAction::Upload { .. } | ForgeAction::Tool(_) => {}
        }
    }

    /// Undo or redo a field edit of the open variant.
    pub(super) fn forge_undo_redo(&mut self, undo: bool) {
        let Some(open) = self.forge_variants.open.as_mut() else {
            return;
        };
        let (from, to) = if undo {
            (&mut open.undo, &mut open.redo)
        } else {
            (&mut open.redo, &mut open.undo)
        };
        match from.pop() {
            Some(doc) => {
                to.push(std::mem::replace(&mut open.doc, doc));
                self.info(if undo { "undid a field edit" } else { "redid a field edit" });
            }
            None => self.info(if undo { "nothing to undo" } else { "nothing to redo" }),
        }
    }

    /// What a variant uses: the tags its things place. The open document
    /// answers for itself, edits and all.
    #[cfg(feature = "native")]
    pub(super) fn forge_variant_uses(&self, map: &str, file: &str) -> Result<Vec<Link>, String> {
        if let Some(open) = &self.forge_variants.open
            && open.origin == Origin::Store
            && open.map == map
            && open.file == file
        {
            return Ok(uses(&open.doc));
        }
        Ok(uses(&self.forge_variant_doc(map, file)?))
    }

    /// The variant an asset id names (`forge:<map>:<file>` or a
    /// `map-variant` item's `item:<package>:<n>`), read from the open
    /// document when it is the one, else from the store or the package.
    pub fn forge_variant_read(&self, asset: &str) -> Result<Value, String> {
        if let Some(open) = &self.forge_variants.open
            && open.asset() == asset
        {
            return Ok(open.json());
        }
        let mut v = if let Some((map, file)) = split(asset) {
            doc_json(asset, map, file, &self.forge_variant_doc(map, file)?)
        } else {
            let set = super::package_set::read_set(&self.data_root());
            let p = packaged(&set)
                .into_iter()
                .find(|p| p.asset == asset)
                .ok_or_else(|| {
                    format!(
                        "{asset:?} is not a Forge variant (forge:<map>:<file>, or a map-variant item's id; forge.variant.list lists them)"
                    )
                })?;
            let mut v = doc_json(asset, &p.doc.base.map, &p.file, &p.doc);
            v["package"] = json!(p.package);
            v
        };
        v["dirty"] = json!(false);
        v["open"] = json!(false);
        Ok(v)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use forge_doc::{BuilderVersions, FieldWrite, MapRef, Op, Sha256};

    fn tag(group: &str, path: &str) -> FieldValue {
        FieldValue::Tag(Some(ForgeTag {
            group: group.into(),
            path: path.into(),
        }))
    }

    fn vec3(v: [f32; 3]) -> FieldValue {
        FieldValue::Vec3(v.map(|f| F32::new(f).unwrap()))
    }

    /// An invented variant: two weapons added, the second moved by a later
    /// entry write.
    pub(crate) fn doc(title: &str) -> ForgeDoc {
        let add = |id: u32, path: &str, at: [f32; 3]| Op {
            id: OpId(id),
            edit: Edit::Placement(Placement::Add {
                block: BlockKind::Weapons,
                like: None,
                fields: vec![
                    FieldWrite { field: "palette index".into(), value: tag("weap", path) },
                    FieldWrite { field: "position".into(), value: vec3(at) },
                ],
            }),
        };
        let mut doc = ForgeDoc {
            format: forge_doc::FORMAT,
            builder: BuilderVersions::CURRENT,
            base: MapRef {
                map: "fixture".into(),
                sha256: Sha256::of(b"an invented map"),
            },
            sources: vec![],
            title: title.into(),
            author: "Editor".into(),
            description: String::new(),
            recipes: vec![],
            imports: vec![],
            ops: vec![
                add(1, "objects\\invented\\crate", [1.0, 2.0, 3.0]),
                add(2, "objects\\invented\\barrel", [4.0, 5.0, 6.0]),
                Op {
                    id: OpId(3),
                    edit: Edit::Entry(EntryOp::Set {
                        target: Endpoint::Added(OpId(2)),
                        write: FieldWrite { field: "position".into(), value: vec3([7.0, 8.0, 9.0]) },
                    }),
                },
            ],
            expect: None,
            waves: None,
        };
        doc.format = doc.required_format();
        doc
    }

    #[test]
    fn the_things_are_the_added_entries_with_the_last_value_of_each_field() {
        let doc = doc("Castle");
        let rows = things(&doc);
        assert_eq!(rows.len(), 2);
        assert_eq!(target_text(rows[0].target), "added:1");
        assert_eq!(rows[1].fields[1], ("position".to_owned(), vec3([7.0, 8.0, 9.0])));
        assert_eq!(
            rows[0].item().map(|t| t.path),
            Some("objects\\invented\\crate".to_owned())
        );
        assert_eq!(parse_target("added:2"), Ok(Endpoint::Added(OpId(2))));
        let own = target_text(Endpoint::base(BlockKind::Weapons, 4));
        assert_eq!(parse_target(&own).map(target_text), Ok(own));
        assert!(parse_target("crate 4").is_err());
    }

    #[test]
    fn duplicate_copies_the_current_position_and_properties_without_rewriting_the_original() {
        let mut original = doc("Castle");
        let tag = ForgeTag { group: "bloc".into(), path: "objects\\invented\\crate".into() };
        let source = Endpoint::Added(place(&mut original, BlockKind::Crates, tag, [4.0, 5.0, 6.0]).unwrap().id);
        move_to(&mut original, None, source, [7.0, 8.0, 9.0]).unwrap();
        let games = forge_doc::games::GameSet::of(&[1, 2]);
        set_property(&mut original, None, source, forge_doc::Property::Games(Some(games))).unwrap();
        let target = Endpoint::Added(next_op_id(&original));
        let copy = duplicate(&original, source, 0.25).unwrap();
        let rows = things(&copy);
        let position = |target| rows.iter().find(|row| row.target == target).unwrap().fields[1].1.clone();
        assert_eq!(position(source), vec3([7.0, 8.0, 9.0]));
        assert_eq!(position(target), vec3([7.25, 8.0, 9.0]));
        assert_eq!(props(&copy, target).games, Some(games));
        assert_eq!(&copy.ops[..original.ops.len()], original.ops.as_slice());
    }

    #[test]
    fn a_field_edit_replaces_the_write_that_gives_the_value_and_keeps_its_type() {
        let mut doc = doc("Castle");
        // The second weapon's position comes from the entry write, the
        // first's from its add.
        set_field(&mut doc, Endpoint::Added(OpId(2)), "position", vec3([0.0, 0.0, 1.0])).unwrap();
        set_field(&mut doc, Endpoint::Added(OpId(1)), "position", vec3([9.0, 9.0, 9.0])).unwrap();
        let rows = things(&doc);
        assert_eq!(rows[1].fields[1].1, vec3([0.0, 0.0, 1.0]));
        assert_eq!(rows[0].fields[1].1, vec3([9.0, 9.0, 9.0]));
        assert_eq!(doc.ops.len(), 3, "an edit adds no op");
        // Another type, a field the variant does not write and an entry it
        // does not have are refused, and the document is as it was.
        let before = doc.clone();
        for (target, field, value) in [
            (Endpoint::Added(OpId(1)), "position", FieldValue::Int(3)),
            (Endpoint::Added(OpId(1)), "scale", vec3([1.0, 1.0, 1.0])),
            (Endpoint::Added(OpId(9)), "position", vec3([1.0, 1.0, 1.0])),
        ] {
            assert!(set_field(&mut doc, target, field, value).is_err(), "{field}");
        }
        assert_eq!(doc, before);
    }

    #[test]
    fn values_read_from_json_and_text_in_the_fields_own_type() {
        let position = vec3([1.0, 2.0, 3.0]);
        assert_eq!(value_json(&position), json!([1.0, 2.0, 3.0]));
        assert_eq!(value_from_json(&position, &json!([4, 5, 6])), Ok(vec3([4.0, 5.0, 6.0])));
        assert_eq!(value_from_text(&position, "4, 5 6"), Ok(vec3([4.0, 5.0, 6.0])));
        assert!(value_from_json(&position, &json!([4, 5])).is_err());
        let item = tag("weap", "objects\\invented\\crate");
        assert_eq!(value_json(&item), json!("weap:objects\\invented\\crate"));
        assert_eq!(
            value_from_text(&item, "tag:weap:objects/invented/barrel"),
            Ok(tag("weap", "objects\\invented\\barrel"))
        );
        assert_eq!(value_from_text(&item, "none"), Ok(FieldValue::Tag(None)));
        assert_eq!(value_from_text(&FieldValue::Int(1), "12"), Ok(FieldValue::Int(12)));
        assert!(value_from_text(&FieldValue::Int(1), "1.5").is_err());
        assert_eq!(value_from_text(&FieldValue::Bool(false), "yes"), Ok(FieldValue::Bool(true)));
    }

    #[test]
    fn a_variant_uses_the_tags_it_places_and_a_tag_counts_its_places() {
        let doc = doc("Castle");
        let key = TagKey::new(map::FourCC(*b"weap"), "objects\\invented\\crate");
        assert_eq!(places(&doc, &key), 1);
        let other = TagKey::new(map::FourCC(*b"weap"), "objects\\invented\\nothing");
        assert_eq!(places(&doc, &other), 0);
        let links = uses(&doc);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].asset, "tag:weap:objects\\invented\\crate");
        assert_eq!(links[0].via, "1 placed");
    }
}
