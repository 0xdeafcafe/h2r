//! What scripts call the scenario's things: object names, trigger volume
//! names, squad and squad group names, and device group names
//! (docs/tools/scenario-edit/scenario-editor.md, "Names").
//!
//! Compiled scripts hold a name's index, never its text, so an entry of
//! the object names block is never taken out or moved: a name taken off
//! its object keeps its slot, naming nothing, and the slot is used again
//! when the same text is given out. Names match ignoring case, as
//! HaloScript's do.
use std::borrow::Cow;

use tags::bytes::i16_at;

use super::*;

/// The object names the engine reads at most (`cmp ax,280h`,
/// `0x000bb765`; `map::scenario_layout::OBJECT_NAMES`).
pub const OBJECT_NAME_LIMIT: usize = 640;
/// An object or squad name's 32 bytes end in a NUL.
const TEXT_LIMIT: usize = 31;
/// A volume's name is a string ID, whose top byte is its length and stays
/// a positive one.
const STRING_LIMIT: usize = 127;
/// Where the indices of strings this editor adds start, until a save gives
/// each its place after the map's own ([`Scenario::volume_rows`]).
const PROVISIONAL: u32 = 0x00f0_0000;

/// A kind of thing scripts name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NameKind {
    /// An entry of the object names block, which names one placement.
    Object,
    /// A trigger volume, by its string ID.
    Volume,
    Squad,
    SquadGroup,
    /// A device group, by the name its row holds.
    DeviceGroup,
}

/// The salt of the engine's first device group datum. A script holds a
/// group's datum, not its index alone (V: every device group atom of
/// three retail levels; `h1_campaign::scripts::level`).
const DEVICE_GROUP_SALT: u32 = 0xe564;

impl NameKind {
    pub const ALL: [Self; 5] = [
        Self::Object,
        Self::Volume,
        Self::Squad,
        Self::SquadGroup,
        Self::DeviceGroup,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Volume => "volume",
            Self::Squad => "squad",
            Self::SquadGroup => "squad_group",
            Self::DeviceGroup => "device_group",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The data word a compiled script holds for thing `index` of this
    /// kind (V: every atom of these types in two retail levels;
    /// docs/games/h1/campaign/scripts.md, "Step 4").
    pub fn script_value(self, index: usize) -> u32 {
        let index = index as u32 & 0xffff;
        match self {
            Self::Object => 0xffff_0000 | index,
            Self::Volume | Self::Squad => index,
            Self::SquadGroup => 0x4000_0000 | index,
            Self::DeviceGroup => ((DEVICE_GROUP_SALT + index) & 0xffff) << 16 | index,
        }
    }
}

/// One name of the scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameRow {
    pub kind: NameKind,
    /// Its index in the object names, the trigger volumes, the squads, the
    /// squad groups or the device groups.
    pub index: usize,
    pub name: String,
    /// The placement an object name names. `None` for the other kinds and
    /// for a name that names nothing.
    pub of: Option<(BlockKind, usize)>,
}

/// An object naming, recorded so it can be undone exactly.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectNamed {
    kind: BlockKind,
    index: usize,
    /// The placement's own name index before.
    own: [u8; 2],
    /// The name entries it changed: (index, bytes before), `None` for one
    /// it appended.
    slots: Vec<(usize, Option<Vec<u8>>)>,
    /// A device group's own name bytes before: its row holds the name.
    text: Option<Vec<u8>>,
}

/// Refuses a name a script could not spell: every byte must be one the
/// reader keeps in a token, and the words it reads as values are not names.
pub(crate) fn check_spelling(text: &str, limit: usize) -> Result<()> {
    if text.is_empty() {
        return Err(Error::Value("name", "must not be empty"));
    }
    if text.len() > limit {
        return Err(Error::Value(
            "name",
            if limit == TEXT_LIMIT {
                "at most 31 ASCII characters"
            } else {
                "at most 127 ASCII characters"
            },
        ));
    }
    if !text
        .bytes()
        .all(|b| b.is_ascii_graphic() && !matches!(b, b'(' | b')' | b'"' | b';'))
    {
        return Err(Error::Value(
            "name",
            "ASCII characters only, with no space, bracket, quote or semicolon",
        ));
    }
    if is_value(text) {
        return Err(Error::Value("name", "scripts read this word as a value"));
    }
    Ok(())
}

/// A word scripts read as a value, whatever has it for a name.
fn is_value(text: &str) -> bool {
    ["none", "true", "false"]
        .iter()
        .any(|w| text.eq_ignore_ascii_case(w))
}

/// The one item, when there is exactly one.
fn only(mut found: impl Iterator<Item = usize>) -> Option<usize> {
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

impl Names {
    /// Whether an edit added entries past the source's.
    pub fn grown(&self) -> bool {
        self.entries.len() > self.original.len()
    }
    /// Entries the source block holds.
    pub fn capacity(&self) -> usize {
        self.original.len()
    }
    fn is(&self, i: usize, text: &str) -> bool {
        self.name(i).is_some_and(|t| t.eq_ignore_ascii_case(text))
    }
    fn live(&self, i: usize) -> bool {
        self.target(i).is_some_and(|(_, placement)| placement >= 0)
    }
    fn put(&mut self, i: usize, text: &str) {
        let e = &mut self.entries[i];
        e[..layout::OBJECT_NAME_TYPE].fill(0);
        e[..text.len()].copy_from_slice(text.as_bytes());
    }

    /// The block's writes.
    pub(super) fn changes(
        &self,
        scenario: u32,
        patches: &mut Vec<(u32, Vec<u8>)>,
        grown: &mut Vec<TagGrown>,
    ) {
        if self.grown() {
            grown.push(TagGrown {
                root: scenario + layout::OBJECT_NAMES,
                count: self.entries.len() as u32,
                bytes: self.entries.concat(),
            });
            return;
        }
        diff_into(
            patches,
            self.address,
            layout::OBJECT_NAME_STRIDE,
            &self.entries,
            &self.original,
        );
    }
}

impl Scenario {
    /// What scripts call entry `index` of `kind`: its object name, or a
    /// device group's own.
    pub fn script_name(&self, kind: BlockKind, index: usize) -> Option<&str> {
        match kind {
            BlockKind::DeviceGroups => self.device_group_name(index),
            _ => Some(
                self.names
                    .name(self.object_name(kind, index)?)
                    .unwrap_or_default(),
            ),
        }
    }

    /// The object name entry that names placement `index` of `kind`: the
    /// one the placement points back at when several do.
    pub fn object_name(&self, kind: BlockKind, index: usize) -> Option<usize> {
        let held = self.names_of(kind, index);
        let own = self
            .get(kind, index, "name index")
            .ok()
            .and_then(Value::as_int);
        held.iter()
            .copied()
            .find(|&n| own == Some(n as i64))
            .or(held.first().copied())
    }

    /// Whether giving placement `index` of `kind` the name `text` appends
    /// an entry to the names block.
    pub fn naming_grows(&self, kind: BlockKind, index: usize, text: &str) -> bool {
        self.object_name(kind, index).is_none()
            && !(0..self.names.len()).any(|n| self.names.is(n, text))
    }

    /// Name placement `index` of `kind`, or take its name off (`None`).
    /// A rename writes the text in the entry the placement has, so scripts
    /// already compiled still find it. A placement with no name takes the
    /// entry that has the text and names nothing, else a new one. Refused
    /// when another placement has the name.
    pub(crate) fn name_object(
        &mut self,
        kind: BlockKind,
        index: usize,
        name: Option<&str>,
    ) -> Result<ObjectNamed> {
        if kind == BlockKind::DeviceGroups {
            return self.name_device_group(index, name);
        }
        let def = layout::block(kind);
        let (Some(ty), Some(field)) = (def.object_type, def.field("name index")) else {
            return Err(Error::Declined(format!(
                "{} take no script name",
                def.label
            )));
        };
        let at = field.offset as usize;
        let entry = self
            .block(kind)
            .entry(index)
            .ok_or(Error::NoEntry(kind, index))?;
        let own = [entry[at], entry[at + 1]];
        let placement = i16::try_from(index)
            .map_err(|_| Error::Refused("a name's placement index is 16 bits"))?;
        let mut slots = Vec::new();
        let now = match name {
            None => {
                for n in self.names_of(kind, index) {
                    slots.push((n, Some(self.names.entries[n].clone())));
                    self.names.set_placement(n, -1);
                }
                -1
            }
            Some(text) => {
                check_spelling(text, TEXT_LIMIT)?;
                let held = self.object_name(kind, index);
                let same: Vec<usize> = (0..self.names.len())
                    .filter(|&n| Some(n) != held && self.names.is(n, text))
                    .collect();
                if let Some(&n) = same.iter().find(|&&n| self.names.live(n)) {
                    return Err(Error::Declined(format!(
                        "{text} already names {}",
                        self.named(n)
                    )));
                }
                let slot = match (held, same.first()) {
                    (Some(_), Some(_)) => {
                        return Err(Error::Declined(format!(
                            "{text} is a name the scripts may still hold: take this object's \
                             name off first, then give it {text}"
                        )));
                    }
                    (Some(n), None) => {
                        slots.push((n, Some(self.names.entries[n].clone())));
                        self.names.put(n, text);
                        n
                    }
                    (None, Some(&n)) => {
                        slots.push((n, Some(self.names.entries[n].clone())));
                        n
                    }
                    (None, None) => {
                        let n = self.names.len();
                        if n >= OBJECT_NAME_LIMIT {
                            return Err(Error::Refused(
                                "the scenario has the 640 object names the engine reads",
                            ));
                        }
                        slots.push((n, None));
                        self.names
                            .entries
                            .push(vec![0; layout::OBJECT_NAME_STRIDE as usize]);
                        self.names.put(n, text);
                        n
                    }
                };
                let t = layout::OBJECT_NAME_TYPE;
                self.names.entries[slot][t..t + 2].copy_from_slice(&ty.to_le_bytes());
                self.names.set_placement(slot, placement);
                slot as i16
            }
        };
        self.block_mut(kind).entries[index][at..at + 2].copy_from_slice(&now.to_le_bytes());
        Ok(ObjectNamed {
            kind,
            index,
            own,
            slots,
            text: None,
        })
    }

    /// Name device group `index`, or take its name off. Refused when
    /// another group has the name.
    fn name_device_group(&mut self, index: usize, name: Option<&str>) -> Result<ObjectNamed> {
        let kind = BlockKind::DeviceGroups;
        let count = self.block(kind).len();
        if index >= count {
            return Err(Error::NoEntry(kind, index));
        }
        let text = name.unwrap_or_default();
        if name.is_some() {
            check_spelling(text, TEXT_LIMIT)?;
            let other = (0..count).find(|&i| {
                i != index
                    && self
                        .device_group_name(i)
                        .is_some_and(|t| t.eq_ignore_ascii_case(text))
            });
            if let Some(i) = other {
                return Err(Error::Declined(format!(
                    "{text} already names device group {i}"
                )));
            }
        }
        let held = &mut self.block_mut(kind).entries[index][..layout::DEVICE_GROUP_NAME];
        let before = held.to_vec();
        held.fill(0);
        held[..text.len()].copy_from_slice(text.as_bytes());
        Ok(ObjectNamed {
            kind,
            index,
            own: [0; 2],
            slots: Vec::new(),
            text: Some(before),
        })
    }

    /// Undo [`Self::name_object`], byte for byte.
    pub(crate) fn unname_object(&mut self, named: &ObjectNamed) -> Result<()> {
        if let Some(text) = &named.text {
            let entry = self
                .block_mut(named.kind)
                .entries
                .get_mut(named.index)
                .ok_or(Error::NoEntry(named.kind, named.index))?;
            entry[..text.len()].copy_from_slice(text);
            return Ok(());
        }
        for (n, before) in named.slots.iter().rev() {
            match before {
                Some(bytes) => self.names.entries[*n].clone_from(bytes),
                None if n + 1 == self.names.len() => {
                    self.names.entries.pop();
                }
                None => return Err(Error::Invalid("the added name is no longer last")),
            }
        }
        let field = layout::block(named.kind)
            .field("name index")
            .ok_or(Error::Invalid("the block has no name index"))?;
        let at = field.offset as usize;
        let entry = self
            .block_mut(named.kind)
            .entries
            .get_mut(named.index)
            .ok_or(Error::NoEntry(named.kind, named.index))?;
        entry[at..at + 2].copy_from_slice(&named.own);
        Ok(())
    }

    /// What object name `n` names, for a message.
    fn named(&self, n: usize) -> String {
        match self.object_named(n) {
            Some((kind, i)) => format!("{} {i}", layout::block(kind).label),
            None => format!("object name {n}"),
        }
    }

    /// The placement object name `n` names.
    pub fn object_named(&self, n: usize) -> Option<(BlockKind, usize)> {
        let (ty, placement) = self.names.target(n)?;
        let index = usize::try_from(placement).ok()?;
        let def = layout::BLOCKS.iter().find(|b| b.object_type == Some(ty))?;
        Some((def.kind, index))
    }

    /// Name trigger volume `index`, or take its name off (`None`).
    /// Returns its old bytes. Refused when another volume has the name.
    pub(crate) fn name_volume(&mut self, index: usize, name: Option<&str>) -> Result<Vec<u8>> {
        if let Some(why) = self.volume_refusal(VolumeKind::Trigger) {
            return Err(Error::Declined(why));
        }
        let mut entry = self
            .volume_block(VolumeKind::Trigger)
            .entry(index)
            .ok_or_else(|| Error::Declined(format!("no trigger volume {index}")))?
            .to_vec();
        let id = match name {
            None => 0,
            Some(text) => {
                check_spelling(text, STRING_LIMIT)?;
                let taken = self.volumes.triggers.iter().enumerate().find(|(i, v)| {
                    *i != index
                        && v.name
                            .as_deref()
                            .is_some_and(|t| t.eq_ignore_ascii_case(text))
                });
                if let Some((i, _)) = taken {
                    return Err(Error::Declined(format!(
                        "{text} already names trigger volume {i}"
                    )));
                }
                self.volume_string(text)?
            }
        };
        entry[..4].copy_from_slice(&id.to_le_bytes());
        self.write_volume(VolumeKind::Trigger, index, entry)
    }

    /// The string ID of `text`: the map's own when its table has it, else
    /// a provisional one a save replaces ([`Self::volume_rows`]).
    pub(super) fn volume_string(&mut self, text: &str) -> Result<u32> {
        let table = self.strings.as_ref().ok_or(Error::Refused(
            "the scenario was read without its map's string table",
        ))?;
        let index = match table.iter().position(|s| s.as_deref() == Some(text)) {
            Some(i) => i,
            None => {
                let new = &mut self.volume_strings;
                let k = new.iter().position(|s| s == text).unwrap_or_else(|| {
                    new.push(text.to_owned());
                    new.len() - 1
                });
                PROVISIONAL as usize + k
            }
        };
        let id = map::build::string_id(index, text)?;
        self.volume_names.insert(id, text.to_owned());
        Ok(id)
    }

    /// The trigger volumes' rows as a save writes them: a string this
    /// editor added is appended to `strings` (unless the tag editor added
    /// it too) and its ID gets the index it will have there.
    pub(super) fn volume_rows(&self, strings: &mut Vec<String>) -> Cow<'_, [Vec<u8>]> {
        let rows = self.volume_block(VolumeKind::Trigger).entries();
        let Some(table) = self
            .strings
            .as_ref()
            .filter(|_| !self.volume_strings.is_empty())
        else {
            return Cow::Borrowed(rows);
        };
        let mut out = rows.to_vec();
        for row in &mut out {
            let id = u32_at(row, 0);
            let added = (id & 0x00ff_ffff)
                .checked_sub(PROVISIONAL)
                .and_then(|k| self.volume_strings.get(k as usize));
            let Some(text) = added else {
                continue;
            };
            let k = strings.iter().position(|s| s == text).unwrap_or_else(|| {
                strings.push(text.clone());
                strings.len() - 1
            });
            let id = (id & 0xff00_0000) | (table.len() + k) as u32;
            row[..4].copy_from_slice(&id.to_le_bytes());
        }
        Cow::Owned(out)
    }

    /// Every name scripts can use, the kinds in [`NameKind::ALL`]'s order.
    /// Object names that name nothing are among them.
    pub fn script_names(&self) -> Vec<NameRow> {
        let objects = (0..self.names.len()).filter_map(|i| {
            Some(NameRow {
                kind: NameKind::Object,
                index: i,
                name: self.names.name(i)?.to_owned(),
                of: self.object_named(i),
            })
        });
        let row = |kind, (index, name)| NameRow {
            kind,
            index,
            name,
            of: None,
        };
        let volumes = self
            .volumes
            .triggers
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((i, v.name.clone()?)))
            .map(|v| row(NameKind::Volume, v));
        let now = &self.encounters.now;
        let squads = now
            .squads
            .iter()
            .map(crate::encounters::Squad::name)
            .enumerate()
            .map(|s| row(NameKind::Squad, s));
        let groups = now
            .groups
            .iter()
            .map(|g| crate::encounters::name32(g, 0))
            .enumerate()
            .map(|g| row(NameKind::SquadGroup, g));
        let devices = (0..self.block(BlockKind::DeviceGroups).len())
            .filter_map(|i| Some((i, self.device_group_name(i)?.to_owned())))
            .map(|g| row(NameKind::DeviceGroup, g));
        objects
            .chain(volumes)
            .chain(squads)
            .chain(groups)
            .chain(devices)
            .filter(|r| !r.name.is_empty())
            .collect()
    }

    /// The data word a script's literal `token` of type `type_name` gets,
    /// from the names as they are: what `hs::Options::resolve` asks.
    /// `None` for a type this does not name, a name nothing has, one two
    /// things share, and an object of another type than the literal's.
    /// A squad's starting locations are not looked up: how a script spells
    /// one is not established.
    pub fn script_value(&self, type_name: &str, token: &str) -> Option<u32> {
        if is_value(token) {
            return None;
        }
        // The object types (the type table `0x00468630`) each name type
        // takes; none listed takes them all.
        let types: &[i16] = match type_name {
            "trigger_volume" => {
                let named = |v: &volumes::TriggerVolume| {
                    v.name
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(token))
                };
                let of = self.volumes.triggers.iter().enumerate();
                let i = only(of.filter(|&(_, v)| named(v)).map(|(i, _)| i))?;
                return Some(NameKind::Volume.script_value(i));
            }
            "ai" => {
                let mut found = self.script_names().into_iter().filter(|r| {
                    matches!(r.kind, NameKind::Squad | NameKind::SquadGroup)
                        && r.name.eq_ignore_ascii_case(token)
                });
                let first = found.next()?;
                return found
                    .next()
                    .is_none()
                    .then(|| first.kind.script_value(first.index));
            }
            "device_group" => {
                let named = |&i: &usize| {
                    self.device_group_name(i)
                        .is_some_and(|t| t.eq_ignore_ascii_case(token))
                };
                let i = only((0..self.block(BlockKind::DeviceGroups).len()).filter(named))?;
                return Some(NameKind::DeviceGroup.script_value(i));
            }
            "object_name" => &[],
            "unit_name" => &[0, 1],
            "vehicle_name" => &[1],
            "weapon_name" => &[2],
            "device_name" => &[7, 8, 9],
            "scenery_name" => &[6],
            _ => return None,
        };
        let i =
            only((0..self.names.len()).filter(|&i| self.names.is(i, token) && self.names.live(i)))?;
        let (ty, _) = self.names.target(i)?;
        (types.is_empty() || types.contains(&ty)).then(|| NameKind::Object.script_value(i))
    }

    /// The things the map's compiled scripts name, as the scripts' owner
    /// last read them: a volume, a squad or a device group among them is not
    /// removed, none is moved to another index, and no undo or redo does
    /// either.
    pub(crate) fn set_script_uses(&mut self, uses: &[(NameKind, usize)]) {
        let of = |kind| {
            uses.iter()
                .filter(move |(k, _)| *k == kind)
                .map(|(_, i)| *i)
                .collect::<Vec<_>>()
        };
        self.script_volumes = of(NameKind::Volume);
        self.script_objects = of(NameKind::Object);
        self.script_groups = of(NameKind::DeviceGroup);
        self.encounters.script_squads = of(NameKind::Squad);
    }

    /// Whether undoing what appended the last `added` trigger volumes would
    /// take one a compiled script names.
    pub(crate) fn script_holds_last_volumes(&self, added: usize) -> bool {
        let len = self.volume_block(VolumeKind::Trigger).len();
        let last = len.saturating_sub(added)..len;
        self.script_volumes.iter().any(|i| last.contains(i))
    }
    /// Whether a compiled script names the volume in slot `index`.
    pub(crate) fn script_holds_volume(&self, index: usize) -> bool {
        index < self.volume_block(VolumeKind::Trigger).len() && self.script_volumes.contains(&index)
    }
    /// Whether undoing `named` leaves a name a compiled script holds with
    /// no object.
    pub(crate) fn script_holds_naming(&self, named: &ObjectNamed) -> bool {
        named.slots.iter().any(|(n, before)| {
            let nothing = before
                .as_ref()
                .is_none_or(|e| i16_at(e, layout::OBJECT_NAME_PLACEMENT) < 0);
            nothing && self.script_objects.contains(n)
        })
    }

    /// Why compiled scripts keep trigger volume `index` where it is.
    pub(super) fn script_volume_refusal(&self, index: usize) -> Option<String> {
        let last = self
            .volume_block(VolumeKind::Trigger)
            .len()
            .checked_sub(1)?;
        if self.script_volumes.contains(&index) {
            return Some(format!(
                "a compiled script names {}",
                self.volumes.label(index)
            ));
        }
        self.script_volumes.contains(&last).then(|| {
            format!(
                "{} would take the slot of {}, and a compiled script names it by its index",
                self.volumes.label(last),
                self.volumes.label(index)
            )
        })
    }
}
