//! Forge labels: a name and an optional number a script finds a placement by.
//!
//! A label is a field of a placement in the document, set through the same
//! edit log as any other field. It has no scenario bytes, so a session that
//! runs no script pays nothing for it. A label op names a placement the way
//! a link does ([`Endpoint`]), so the label survives later appends and
//! swap-removes, and [`ForgeDoc::labels`](crate::ForgeDoc::labels) resolves
//! the active labels to final indices.
//!
//! A placement has at most one label; setting another replaces it. Labels
//! need not be unique: many placements share `"ctf_flag_spawn"`, and the
//! number tells them apart. A script asks for all of them.
//!
//! A document with a label op is format 2 ([`FORMAT_LABELS`](crate::FORMAT_LABELS)).
//! One with none stays format 1, so every older document keeps its bytes and
//! its identity.
//!
//! The census (below) is the start gate's view of a map: each labelled
//! thing with its class, number and team, and the object type of each tag
//! (`rules::labels::Census`; docs/formats/rules/rules-start-gate.md, "The check").
//! It has two builders with one result, [`CensusOf::of_file`] and
//! [`CensusOf::of_game`], over one function, [`labelled`].
use std::collections::BTreeMap;
use std::io::{Read, Seek};

use rules::labels::{Census, Class, Member, ObjectType};
use serde::{Deserialize, Serialize};

use crate::{
    BlockKind, Edit, Endpoint, FieldWrite, ForgeDoc, MarkerArea, OpId, Placement, Refusal, Result,
    Value,
};

/// The most bytes a label's text takes.
pub const MAX_LABEL_BYTES: usize = 32;

/// The characters a label's text may hold: lowercase ASCII letters, digits,
/// `_`, `-` and `.`. A label is a name for a script to match, not display
/// text, and the fixed set keeps its comparison byte-exact.
pub fn label_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.')
}

/// A label: text of 1 to 32 bytes from [`label_char`] and an optional number
/// (`"checkpoint" 3`, `"hill" 0`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
}

impl Label {
    /// A validated label.
    pub fn new(text: impl Into<String>, number: Option<i32>) -> Result<Self> {
        let label = Self {
            text: text.into(),
            number,
        };
        label.check()?;
        Ok(label)
    }

    /// Refuse text that is empty, over 32 bytes or outside [`label_char`].
    pub fn check(&self) -> Result<()> {
        if self.text.is_empty() || self.text.len() > MAX_LABEL_BYTES {
            return Err(Refusal::invalid(
                "label",
                format!("want 1 to {MAX_LABEL_BYTES} bytes of text"),
            ));
        }
        if !self.text.chars().all(label_char) {
            return Err(Refusal::invalid(
                "label",
                "want lowercase letters, digits, '_', '-' and '.'",
            ));
        }
        Ok(())
    }
}

/// A label an active op gives a placement, with the placement's final index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveLabel {
    /// The op that set it.
    pub id: OpId,
    pub block: BlockKind,
    /// The entry's index after every placement edit.
    pub index: u32,
    pub label: Label,
}

/// The document's active labels, resolved against the base map's counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Labels {
    /// By block, then final index.
    pub active: Vec<ActiveLabel>,
}

/// The label of a netgame flag of the given type on a map with no Forge
/// document (or no label on that placement), so `objects labelled
/// "ctf_flag_spawn"` works on every map. The number is the hill, 0 to 7,
/// for King of the Hill corners and none otherwise.
///
/// Types 0, 1, 4, 7, 8, 10 and 11 to 18 are traced (docs/live/bots/bots.md 3.7;
/// `engine::objectives::kind`). Types 2 and 3 are the Assault bomb spawn and
/// goal, which bots.md 3.7 gives as "bomb and plate" without naming the
/// plate's role precisely, so their text is the less certain one. Types 5, 6
/// and 9 are not traced and have no built-in label by type alone; a race
/// checkpoint (6) takes its number from its team field ([`flag_label`]).
pub fn builtin_label(flag_type: u16) -> Option<Label> {
    let (text, number) = match flag_type {
        0 => ("ctf_flag_spawn", None),
        1 => ("ctf_flag_return", None),
        2 => ("assault_bomb_spawn", None),
        3 => ("assault_bomb_return", None),
        4 => ("oddball_spawn", None),
        7 => ("teleporter_sender", None),
        8 => ("teleporter_receiver", None),
        10 => ("territory", None),
        11..=18 => ("hill_corner", Some(i32::from(flag_type) - 11)),
        _ => return None,
    };
    Some(Label {
        text: text.into(),
        number,
    })
}

/// The netgame flag type of a territory marker (`engine::objectives::kind`).
pub const TERRITORY_FLAG: u16 = 10;

/// The netgame flag type of a race checkpoint: Halo 2's public tag
/// definitions name type 6 so (S), no retail map places one and no Halo 2
/// engine reads it. A converted Halo 1 level's race track flags are of this
/// type (`h1_convert::placements::H2Flag::RaceCheckpoint`).
pub const RACE_CHECKPOINT: u16 = 6;
/// A race checkpoint's built-in label ([`flag_label`]).
pub const RACE_CHECKPOINT_LABEL: &str = "race_checkpoint";

/// The built-in label of a netgame flag by its whole row: the type's
/// ([`builtin_label`]), or for a race checkpoint ([`RACE_CHECKPOINT`])
/// `race_checkpoint` numbered by its team field, which holds its number
/// on the track.
pub fn flag_label(row: FlagRow) -> Option<Label> {
    if row.kind == RACE_CHECKPOINT {
        return Some(Label {
            text: RACE_CHECKPOINT_LABEL.into(),
            number: Some(i32::from(row.team)),
        });
    }
    builtin_label(row.kind)
}

/// The team a census gives a netgame flag: its team field as a designator
/// ([`designator`]), none for a race checkpoint, whose team field is its
/// number.
pub fn flag_team(row: FlagRow) -> Option<u8> {
    if row.kind == RACE_CHECKPOINT {
        None
    } else {
        designator(i64::from(row.team))
    }
}

/// The check that needs only the op.
pub(crate) fn check_op(target: &Endpoint, label: Option<&Label>) -> Result<()> {
    match *target {
        Endpoint::Base { index, .. } if index > i16::MAX as u32 => {
            return Err(Refusal::invalid("label", "entry index exceeds block limit"));
        }
        Endpoint::Added(OpId(0)) => {
            return Err(Refusal::invalid("label", "want the ID of an add op"));
        }
        _ => {}
    }
    label.map_or(Ok(()), Label::check)
}

// ---- the census ----

/// The netgame flags a census looks at, at most (the engine's own walk,
/// `engine::objectives::NETGAME_FLAG_LIMIT`).
pub const CENSUS_FLAG_LIMIT: u32 = 512;
/// The entries of any other block a census counts, at most: a label names
/// an entry by an index of at most `i16::MAX`.
pub const CENSUS_ENTRY_LIMIT: u32 = i16::MAX as u32 + 1;

/// The type, team and identifier fields of one netgame flag (`scnr+0x118`,
/// `+0x10`, `+0x12` and `+0x14`). Markers of one territory share an
/// identifier ([`labelled`] counts a territory once).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlagRow {
    pub kind: u16,
    pub team: u16,
    pub identifier: i16,
}

/// One name the scenario gives an object placement (`scnr+0x48`), as the
/// label a script finds it by ([`rules::labels::of_name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameRow {
    pub text: String,
    pub block: BlockKind,
    /// The placement's index in its block.
    pub index: u32,
}

impl NameRow {
    /// The row of an object names entry: its 32 bytes of text, the object
    /// type and the placement it names. None for a name that names nothing,
    /// and for one no label can spell.
    pub fn of_entry(text: &[u8], object_type: i16, placement: i16) -> Option<Self> {
        let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        let text = rules::labels::of_name(std::str::from_utf8(&text[..end]).ok()?)?;
        let index = u32::try_from(placement).ok()?;
        let def = map::scenario_layout::BLOCKS.iter().find(|d| d.object_type == Some(object_type))?;
        Some(Self { text, block: def.kind, index })
    }
}

/// A named trigger volume of the scenario (`scnr+0x108`), which a script
/// finds as an area by its name ([`rules::labels::of_name`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VolumeRow {
    pub text: String,
    /// The volume's index in its block.
    pub index: u32,
}

/// Why a script cannot find a trigger volume as an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeFault {
    NoName,
    /// No label can spell its name.
    Spelling,
    /// It moves with an object, and an area stands still.
    Moves,
    /// It is a switch between parts of a structure
    /// (`map::scenario_layout::cluster_switch`), whose box alone does not
    /// say who is in it.
    Switch,
    /// Its box holds nothing.
    Size,
}

impl VolumeRow {
    /// The row of the trigger volume `entry` (its whole element) at `index`,
    /// whose name's text is `name`.
    pub fn of_entry(entry: &[u8], name: Option<&str>, index: u32) -> std::result::Result<Self, VolumeFault> {
        use map::scenario_layout::{TRIGGER_VOLUME_FORWARD, TRIGGER_VOLUME_OBJECT, TRIGGER_VOLUME_SIZE, cluster_switch};
        let name = name.filter(|n| !n.is_empty()).ok_or(VolumeFault::NoName)?;
        let text = rules::labels::of_name(name).ok_or(VolumeFault::Spelling)?;
        if entry.len() < cluster_switch::SIZE {
            return Err(VolumeFault::Size);
        }
        if u16_at(entry, TRIGGER_VOLUME_OBJECT) as i16 >= 0 {
            return Err(VolumeFault::Moves);
        }
        if cluster_switch::tagged(u16_at(entry, cluster_switch::FIRST)) {
            return Err(VolumeFault::Switch);
        }
        let word = |at: usize| f32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]);
        let finite = (TRIGGER_VOLUME_FORWARD..TRIGGER_VOLUME_SIZE + 12).step_by(4).all(|at| word(at).is_finite());
        let sized = (0..3).all(|i| word(TRIGGER_VOLUME_SIZE + 4 * i) > 0.0);
        let [x, y, z, a, b, c] = std::array::from_fn(|i| word(TRIGGER_VOLUME_FORWARD + 4 * i));
        let left = [y * c - z * b, z * a - x * c, x * b - y * a];
        let turned = left.iter().map(|v| v * v).sum::<f32>() > 1e-6;
        if finite && sized && turned { Ok(Self { text, index }) } else { Err(VolumeFault::Size) }
    }

    /// The volumes of `rows` a script finds: a thing of the same label wins
    /// over a volume, so a name a script reads something else by keeps it.
    pub fn found<'a>(rows: &'a [Self], things: &'a [LabelledThing]) -> impl Iterator<Item = &'a Self> {
        rows.iter().filter(move |v| things.iter().all(|t| t.label.text != v.text))
    }
}

/// The trigger volumes a census looks at, at most: more than any level has.
pub const CENSUS_VOLUME_LIMIT: u32 = 1024;

/// The most object names the engine reads.
pub const CENSUS_NAME_LIMIT: u32 = map::limits::Limits::ENGINE.object_names as u32;

impl FlagRow {
    /// The type of a flag that is not there for a match. No type the game
    /// or a label names.
    pub const LEFT_OUT: u16 = u16::MAX;

    /// The row of a flag with these fields. One no setting of its game type
    /// uses ([`map::scenario_layout::flag_rules::left_out`], which Studio's
    /// Problems and readiness ask too) keeps its place in the rows, so the
    /// flags after it keep their index, and has no type: only a document
    /// can label it.
    pub fn of(kind: u16, team: u16, identifier: i16, flags: u16) -> FlagRow {
        let left_out = map::scenario_layout::flag_rules::left_out(kind, team, flags);
        FlagRow {
            kind: if left_out { FlagRow::LEFT_OUT } else { kind },
            team,
            identifier,
        }
    }
}

/// What a census reads of a map before its Forge document: each block's
/// count, the netgame flags' type and team, each starting location's team
/// (`scnr+0x100`, `+0x10`), and the object type of each tag the map names
/// by path. A map file gives all of it ([`rows_of_file`]); the running
/// game gives every part but the tags, whose paths are only in the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapRows {
    pub counts: BTreeMap<BlockKind, u32>,
    pub flags: Vec<FlagRow>,
    pub starts: Vec<i16>,
    /// The names the scenario gives its objects.
    pub names: Vec<NameRow>,
    /// The trigger volumes a script can find. The running game holds their
    /// names' string IDs only, so its rows have none and the host reads them
    /// with the map file's strings (`game_rules::rules::census::volumes`).
    pub volumes: Vec<VolumeRow>,
    pub tags: BTreeMap<String, ObjectType>,
    /// The path of each sound (`snd!`) the map names; none when the rows do
    /// not read tag paths (the running game's).
    pub sounds: Option<std::collections::BTreeSet<String>>,
}

/// One labelled thing of a map, after its Forge document: the block and
/// final index of its placement, its label, what it is and its team.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelledThing {
    pub block: BlockKind,
    pub index: u32,
    pub label: Label,
    pub class: Class,
    /// The placement's team designator, 0 to 7: a flag's or a starting
    /// location's team field. Neutral (8) and none (-1) are `None`.
    pub team: Option<u8>,
    /// The area on the flag, in offsets from its placement.
    pub area: Option<MarkerArea>,
    /// Whether the flag's play form shows in a match: a flag the document
    /// added unless its `Show` op turns it off, a flag of the base map only
    /// when one turns it on ([`ForgeDoc::shown_flags`]). Never set on a
    /// thing that is no flag.
    pub show: bool,
}

/// A team field as a census member's team: designators 0 to 7; neutral (8),
/// none (-1) and anything else are no team.
pub fn designator(v: i64) -> Option<u8> {
    u8::try_from(v).ok().filter(|&t| t < 8)
}

/// Every labelled thing of the map `rows` describes, after `doc`, in block
/// then final index order. A netgame flag takes its own label from the
/// document, else its type's built-in one ([`builtin_label`]); an object
/// placement takes the document's, else the name the scenario gives it
/// ([`NameRow`]); a starting location is labelled only by the document.
/// Starting equipment is not a placement a script can find and is left
/// out. `rows` are the map before the document: its placement ops are
/// replayed over the flag and starting-location rows, so an added or
/// swap-removed entry keeps its fields.
pub fn labelled(rows: &MapRows, doc: Option<&ForgeDoc>) -> Result<Vec<LabelledThing>> {
    let mut flags = rows.flags.clone();
    let mut starts = rows.starts.clone();
    let mut names = rows.names.clone();
    let mut labels = Labels::default();
    // An item spawner's team is a property of the document
    // (`EntryOp::Property`), by the spawner's final index.
    let mut spawner_teams: BTreeMap<u32, u8> = BTreeMap::new();
    let mut areas = BTreeMap::new();
    let mut shown = std::collections::BTreeSet::new();
    if let Some(doc) = doc {
        labels = doc.labels(&rows.counts)?;
        replay_names(&mut names, &rows.counts, doc)?;
        areas = doc.areas(&rows.counts)?;
        shown = doc.shown_flags(&rows.counts)?;
        let teams = crate::teams(&doc.ops);
        let resolved = (!areas.is_empty() || !teams.is_empty() || !shown.is_empty())
            .then(|| crate::resolve(&doc.ops, &rows.counts))
            .transpose()?;
        for op in &doc.ops {
            let placement = match &op.edit {
                Edit::Placement(p) => Some(p),
                Edit::Entry(_) if !areas.is_empty() || !shown.is_empty() => {
                    resolved.as_ref().and_then(|r| r.lowered.get(&op.id))
                }
                _ => None,
            };
            if let Some(p) = placement {
                replay_row(&mut flags, &mut starts, p);
            }
        }
        if let Some(resolved) = resolved {
            for (end, team) in teams {
                if let Some(index) = resolved.index(end) {
                    spawner_teams.insert(index, team);
                }
            }
        }
    }
    let own = |block: BlockKind, index: u32| {
        labels
            .active
            .iter()
            .find(|l| l.block == block && l.index == index)
            .map(|l| l.label.clone())
    };
    let mut out = Vec::new();
    // One territory is the markers of one identifier: retail maps place two
    // or three of each (Coagulation's nine markers are four territories), so
    // the built-in label keeps the first marker of each identifier.
    let mut territories = std::collections::BTreeSet::new();
    for (i, f) in flags.iter().enumerate() {
        let index = i as u32;
        let own_label = own(BlockKind::NetgameFlags, index);
        if own_label.is_none()
            && f.kind == TERRITORY_FLAG
            && !territories.insert(f.identifier)
        {
            continue;
        }
        if let Some(label) = own_label.or_else(|| flag_label(*f)) {
            out.push(LabelledThing {
                block: BlockKind::NetgameFlags,
                index,
                label,
                class: Class::Flag,
                team: flag_team(*f),
                area: areas.remove(&index),
                show: shown.contains(&index),
            });
        }
    }
    for l in &labels.active {
        let (class, team) = match l.block {
            BlockKind::NetgameFlags | BlockKind::StartingEquipment => continue,
            BlockKind::StartingLocations => (
                Class::Spawn,
                starts
                    .get(l.index as usize)
                    .and_then(|&t| designator(i64::from(t))),
            ),
            BlockKind::NetgameEquipment => (Class::Object, spawner_teams.get(&l.index).copied()),
            _ => (Class::Object, None),
        };
        out.push(LabelledThing {
            block: l.block,
            index: l.index,
            label: l.label.clone(),
            class,
            team,
            area: None,
            show: false,
        });
    }
    // One label a placement: the document's, else its first name.
    let mut taken: std::collections::BTreeSet<(BlockKind, u32)> =
        labels.active.iter().map(|l| (l.block, l.index)).collect();
    for n in names {
        if taken.insert((n.block, n.index)) {
            out.push(LabelledThing {
                block: n.block,
                index: n.index,
                label: Label { text: n.text, number: None },
                class: Class::Object,
                team: None,
                area: None,
                show: false,
            });
        }
    }
    out.sort_by_key(|t| (t.block, t.index));
    Ok(out)
}

/// Moves each name with its placement through `doc`'s edits: a removed
/// placement's name goes, and the last one of the block, which takes the
/// removed one's place, keeps its own.
fn replay_names(names: &mut Vec<NameRow>, counts: &BTreeMap<BlockKind, u32>, doc: &ForgeDoc) -> Result<()> {
    let edits = |op: &crate::Op| matches!(op.edit, Edit::Entry(_) | Edit::Placement(Placement::Remove { .. }));
    if names.is_empty() || !doc.ops.iter().any(edits) {
        return Ok(());
    }
    let resolved = crate::resolve(&doc.ops, counts)?;
    let mut counts = counts.clone();
    for op in &doc.ops {
        let placement = match &op.edit {
            Edit::Placement(p) => Some(p),
            Edit::Entry(_) => resolved.lowered.get(&op.id),
            _ => None,
        };
        match placement {
            Some(Placement::Add { block, .. }) => *counts.entry(*block).or_default() += 1,
            Some(Placement::Remove { block, index }) => {
                let count = counts.entry(*block).or_default();
                *count = count.saturating_sub(1);
                names.retain(|n| n.block != *block || n.index != *index);
                for n in names.iter_mut().filter(|n| n.block == *block && n.index == *count) {
                    n.index = *index;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The netgame flags of the map `rows` describes, after `doc`.
pub(crate) fn flags_after(rows: &MapRows, doc: Option<&ForgeDoc>) -> Result<Vec<FlagRow>> {
    let mut flags = rows.flags.clone();
    let Some(doc) = doc else { return Ok(flags) };
    let mut starts = rows.starts.clone();
    let resolved = crate::resolve(&doc.ops, &rows.counts)?;
    for op in &doc.ops {
        let placement = match &op.edit {
            Edit::Placement(p) => Some(p),
            Edit::Entry(_) => resolved.lowered.get(&op.id),
            _ => None,
        };
        if let Some(p) = placement {
            replay_row(&mut flags, &mut starts, p);
        }
    }
    Ok(flags)
}

fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Int(n) => Some(*n),
        _ => None,
    }
}

fn write_flag(f: &mut FlagRow, w: &FieldWrite) {
    match (w.field.as_str(), int(&w.value)) {
        ("type", Some(n)) => f.kind = n as u16,
        ("team", Some(n)) => f.team = n as u16,
        ("identifier", Some(n)) => f.identifier = n as i16,
        _ => {}
    }
}

fn write_start(t: &mut i16, w: &FieldWrite) {
    if let ("team", Some(n)) = (w.field.as_str(), int(&w.value)) {
        *t = n as i16;
    }
}

/// One placement op over the rows a census reads: an add copies its `like`
/// entry (or starts from zeros) and takes its field writes, a remove swaps
/// the last entry in, a set writes the field. Only `type` and `team` are
/// read; other fields and blocks are not a census's.
fn replay_row(flags: &mut Vec<FlagRow>, starts: &mut Vec<i16>, p: &Placement) {
    match p {
        Placement::Add {
            block: BlockKind::NetgameFlags,
            like,
            fields,
        } => {
            let mut f = like
                .and_then(|i| flags.get(i as usize).copied())
                .unwrap_or_default();
            fields.iter().for_each(|w| write_flag(&mut f, w));
            flags.push(f);
        }
        Placement::Add {
            block: BlockKind::StartingLocations,
            like,
            fields,
        } => {
            let mut t = like
                .and_then(|i| starts.get(i as usize).copied())
                .unwrap_or_default();
            fields.iter().for_each(|w| write_start(&mut t, w));
            starts.push(t);
        }
        Placement::Remove {
            block: BlockKind::NetgameFlags,
            index,
        } if (*index as usize) < flags.len() => {
            flags.swap_remove(*index as usize);
        }
        Placement::Remove {
            block: BlockKind::StartingLocations,
            index,
        } if (*index as usize) < starts.len() => {
            starts.swap_remove(*index as usize);
        }
        Placement::Set {
            block: BlockKind::NetgameFlags,
            index,
            write,
        } => {
            if let Some(f) = flags.get_mut(*index as usize) {
                write_flag(f, write);
            }
        }
        Placement::Set {
            block: BlockKind::StartingLocations,
            index,
            write,
        } => {
            if let Some(t) = starts.get_mut(*index as usize) {
                write_start(t, write);
            }
        }
        _ => {}
    }
}

/// The census of labelled things and tags: the start gate's view of a map
/// (`rules::labels::check`).
pub fn census(things: &[LabelledThing], tags: &BTreeMap<String, ObjectType>) -> Census {
    let mut census = Census {
        labels: BTreeMap::new(),
        tags: tags.clone(),
        sounds: None,
    };
    for t in things {
        census
            .labels
            .entry(t.label.text.clone())
            .or_default()
            .push(Member {
                class: t.class,
                number: t.label.number,
                team: t.team,
            });
    }
    census
}

/// Adds the trigger volumes `volumes` to the census of `things`
/// ([`VolumeRow::found`]).
pub fn add_volumes(census: &mut Census, volumes: &[VolumeRow], things: &[LabelledThing]) {
    for v in VolumeRow::found(volumes, things) {
        let member = Member { class: Class::Volume, number: None, team: None };
        census.labels.entry(v.text.clone()).or_default().push(member);
    }
}

/// The two builders of a census, with one result: from a map file and the
/// lobby's Forge document, and from the running game's scenario and the
/// session's document (docs/formats/rules/rules-start-gate.md, "The check"). A
/// trait, since [`Census`] is the `rules` crate's: with it in scope they
/// read `Census::of_file` and `Census::of_game`.
pub trait CensusOf: Sized {
    /// The census of the map file `map` with `doc` applied.
    fn of_file<R: Read + Seek>(map: &mut map::Map<R>, doc: Option<&ForgeDoc>) -> Result<Self>;
    /// The census of the loaded scenario's rows (the game reads them from
    /// guest memory) with the session's document applied.
    fn of_game(rows: &MapRows, doc: Option<&ForgeDoc>) -> Result<Self>;
}

impl CensusOf for Census {
    fn of_file<R: Read + Seek>(map: &mut map::Map<R>, doc: Option<&ForgeDoc>) -> Result<Self> {
        let rows = rows_of_file(map)?;
        let mut census = Self::of_game(&rows, doc)?;
        census.sounds = rows.sounds.clone();
        Ok(census)
    }

    fn of_game(rows: &MapRows, doc: Option<&ForgeDoc>) -> Result<Self> {
        let things = labelled(rows, doc)?;
        let mut census = census(&things, &rows.tags);
        add_volumes(&mut census, &rows.volumes, &things);
        Ok(census)
    }
}

/// The object type of a tag group, for a census's tags.
pub fn object_type(group: &[u8; 4]) -> Option<ObjectType> {
    Some(match group {
        b"bipd" => ObjectType::Biped,
        b"vehi" => ObjectType::Vehicle,
        b"weap" => ObjectType::Weapon,
        b"eqip" => ObjectType::Equipment,
        b"garb" => ObjectType::Garbage,
        b"proj" => ObjectType::Projectile,
        b"scen" => ObjectType::Scenery,
        b"mach" => ObjectType::Machine,
        b"ctrl" => ObjectType::Control,
        b"lifi" => ObjectType::LightFixture,
        b"ssce" => ObjectType::SoundScenery,
        b"bloc" => ObjectType::Crate,
        b"crea" => ObjectType::Creature,
        _ => return None,
    })
}

pub(crate) fn map_error(e: impl std::fmt::Display) -> Refusal {
    Refusal::invalid("map", e.to_string())
}

fn le_u32(b: &[u8], at: usize) -> Result<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| map_error("the scenario is too short for its blocks"))
}

/// A block of the scenario root `root` (at `space`), its entries' bytes;
/// at most `limit` of them.
pub(crate) fn read_block<R: Read + Seek>(
    map: &mut map::Map<R>,
    root: &[u8],
    space: map::AddressSpace,
    kind: BlockKind,
    limit: u32,
) -> Result<Vec<Vec<u8>>> {
    let def = map::scenario_layout::block(kind);
    read_rows(map, root, space, (def.offset, def.stride), limit)
}

/// The entries of the block at `offset` of the scenario root, `stride`
/// bytes each; at most `limit` of them.
fn read_rows<R: Read + Seek>(
    map: &mut map::Map<R>,
    root: &[u8],
    space: map::AddressSpace,
    (offset, stride): (u32, u32),
    limit: u32,
) -> Result<Vec<Vec<u8>>> {
    let count = le_u32(root, offset as usize)?.min(limit);
    if count == 0 {
        return Ok(Vec::new());
    }
    let address = le_u32(root, offset as usize + 4)?;
    let len = count * stride;
    let at = space.translate(address, len).map_err(map_error)?;
    let bytes = map.read_file_range(at, u64::from(len)).map_err(map_error)?;
    Ok(bytes
        .chunks_exact(stride as usize)
        .map(<[u8]>::to_vec)
        .collect())
}

/// The place in the map's strings of the string ID `entry` starts with: its
/// low 24 bits, under its length.
pub fn string_index(entry: &[u8]) -> usize {
    entry.get(..3).map_or(0, |b| usize::from(b[0]) | usize::from(b[1]) << 8 | usize::from(b[2]) << 16)
}

fn u16_at(e: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([e[at], e[at + 1]])
}

/// The rows of a map file: each block's count from the scenario root, the
/// netgame flags' and starting locations' fields, and the path of every
/// object definition in the script's spelling (`/` between parts).
pub fn rows_of_file<R: Read + Seek>(map: &mut map::Map<R>) -> Result<MapRows> {
    let scnr = map
        .scenario()
        .ok_or_else(|| map_error("the map has no scenario"))?;
    let id = scnr.id;
    let loc = scnr
        .location
        .ok_or_else(|| map_error("the scenario has no payload"))?;
    let root = map.read_tag_bytes(id).map_err(map_error)?;
    let mut rows = MapRows::default();
    for def in map::scenario_layout::BLOCKS {
        let count = le_u32(&root, def.offset as usize)?;
        rows.counts.insert(def.kind, count.min(CENSUS_ENTRY_LIMIT));
    }
    rows.flags = read_block(
        map,
        &root,
        loc.space,
        BlockKind::NetgameFlags,
        CENSUS_FLAG_LIMIT,
    )?
    .iter()
    .map(|e| {
        let flags = u16_at(e, map::scenario_layout::flag_rules::FLAGS as usize);
        FlagRow::of(u16_at(e, 0x10), u16_at(e, 0x12), u16_at(e, 0x14) as i16, flags)
    })
    .collect();
    rows.starts = read_block(
        map,
        &root,
        loc.space,
        BlockKind::StartingLocations,
        CENSUS_ENTRY_LIMIT,
    )?
    .iter()
    .map(|e| u16_at(e, 0x10) as i16)
    .collect();
    rows.counts
        .insert(BlockKind::NetgameFlags, rows.flags.len() as u32);
    rows.counts
        .insert(BlockKind::StartingLocations, rows.starts.len() as u32);
    let names = (map::scenario_layout::OBJECT_NAMES, map::scenario_layout::OBJECT_NAME_STRIDE);
    rows.names = read_rows(map, &root, loc.space, names, CENSUS_NAME_LIMIT)?
        .iter()
        .filter_map(|e| {
            let (ty, at) = (map::scenario_layout::OBJECT_NAME_TYPE, map::scenario_layout::OBJECT_NAME_PLACEMENT);
            NameRow::of_entry(&e[..ty], u16_at(e, ty) as i16, u16_at(e, at) as i16)
        })
        .collect();
    let volumes = (map::scenario_layout::TRIGGER_VOLUMES, map::scenario_layout::cluster_switch::SIZE as u32);
    // A block that does not read leaves the map with no volume to find.
    let volumes = read_rows(map, &root, loc.space, volumes, CENSUS_VOLUME_LIMIT).unwrap_or_default();
    rows.volumes = volumes
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let name = map.strings().get(string_index(e))?.as_deref();
            VolumeRow::of_entry(e, name, i as u32).ok()
        })
        .collect();
    let mut sounds = std::collections::BTreeSet::new();
    for tag in map.tags() {
        if &tag.group.0 == b"snd!"
            && let Some(name) = tag.name.as_deref()
            && !name.is_empty()
        {
            sounds.insert(name.replace('\\', "/"));
        }
        if let (Some(ty), Some(name)) = (object_type(&tag.group.0), tag.name.as_deref())
            && !name.is_empty()
        {
            rows.tags.insert(name.replace('\\', "/"), ty);
        }
    }
    rows.sounds = Some(sounds);
    Ok(rows)
}
