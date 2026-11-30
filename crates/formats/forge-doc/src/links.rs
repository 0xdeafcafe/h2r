//! Links written as retail data: teleporter channels and device groups.
//!
//! A link names two entries of a scenario block by identity: an entry of
//! the base map by its index there, or the entry a `Placement::Add` op of
//! this document made. Identity survives later appends and swap-removes,
//! so the materialiser resolves every active link to final indices after
//! the placement edits. An unlinked entry keeps the bytes it would have had
//! without the link.
//!
//! Labels and entry ops (`crate::entry`) name entries the same way, and one
//! pass over the ops checks all three: it follows each identity through the
//! placement and entry edits, and holds each base entry to one print.
use std::collections::{BTreeMap, BTreeSet};

use forge_shapes::PieceDef;
use serde::{Deserialize, Serialize};

use crate::{
    ActiveGroup, ActiveLabel, ActivePiece, Area, BlockKind, Edit, EntryOp, FieldWrite, ForgeDoc,
    Group, GroupSet, Label, Labels, Limits, MarkerArea, Op, OpId, Pieces, Placement, Print,
    Property, Refusal, Result, Value, WorldBounds, builtin_label, entry, piece, wire,
};

/// The largest channel a teleporter link writes. The netgame flag's
/// identifier is an `i16`; retail channels are small non-negative values.
pub const MAX_CHANNEL: u16 = i16::MAX as u16;
/// The netgame flag type the teleporter readers treat as a sender
/// (docs/live/bots/bots.md 3.2, "Traversal evidence").
pub const TELEPORTER_SENDER: u16 = 7;
/// The netgame flag type the teleporter readers treat as a receiver.
pub const TELEPORTER_RECEIVER: u16 = 8;

const FLAGS: BlockKind = BlockKind::NetgameFlags;
const MAX_ENTRY_INDEX: u32 = i16::MAX as u32;

/// One scenario entry a link, a label or an entry op names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Endpoint {
    /// The base map's entry at `index` in the base map's block, wherever
    /// later edits move it. `print` is the entry's [`Print`]: an entry op
    /// requires one; a link or a label may go without, which keeps its
    /// spelling and identity.
    Base {
        #[serde(with = "wire::block")]
        block: BlockKind,
        index: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        print: Option<Print>,
    },
    /// The entry the document's `Placement::Add` op with this ID made.
    Added(OpId),
}

impl Endpoint {
    /// The base map's entry at `index`, named without a print.
    pub const fn base(block: BlockKind, index: u32) -> Self {
        Self::Base {
            block,
            index,
            print: None,
        }
    }

    /// The entry this names, without its print. Two endpoints name one
    /// entry when their identities are equal.
    pub const fn identity(self) -> Self {
        match self {
            Self::Base { block, index, .. } => Self::base(block, index),
            added => added,
        }
    }

    /// The print a base endpoint carries.
    pub const fn print(self) -> Option<Print> {
        match self {
            Self::Base { print, .. } => print,
            Self::Added(_) => None,
        }
    }
}

/// Forge-family edits. Links are written as retail data, so they work in
/// any session and cost nothing a tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Forge {
    Link(Link),
    /// End the active link the op `link` made.
    Unlink {
        link: OpId,
    },
    /// Set the label of a placement, replacing any it has, or clear it
    /// (`label` absent). Needs format 2.
    Label {
        target: Endpoint,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<Label>,
    },
    /// Group objects under a name. Needs format 4.
    Group(Group),
    /// End the active group the op `group` made.
    Ungroup {
        group: OpId,
    },
    /// Lock or unlock the active group the op `group` made.
    GroupLock {
        group: OpId,
        locked: bool,
    },
    /// Give the crate placement `target`, which holds the placeholder key
    /// `PIECE_TAG`, a block-out definition, replacing any it has. Needs
    /// format 6.
    Piece {
        target: Endpoint,
        def: PieceDef,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Link {
    /// A teleporter sender and receiver on one channel: two netgame flags of
    /// the sender and receiver types with the same identifier. A sender
    /// may have several receivers on its channel.
    Teleporter {
        sender: Endpoint,
        receiver: Endpoint,
        channel: u16,
    },
    /// Two machines in one device group. Linked machines form one group
    /// each, which the materialiser adds to the scenario. The lower
    /// endpoint comes first, so a link has one spelling.
    Device { from: Endpoint, to: Endpoint },
}

impl Link {
    pub fn endpoints(&self) -> [Endpoint; 2] {
        match *self {
            Self::Teleporter {
                sender, receiver, ..
            } => [sender, receiver],
            Self::Device { from, to } => [from, to],
        }
    }

    /// The scenario block both endpoints belong to.
    pub fn block(&self) -> BlockKind {
        match self {
            Self::Teleporter { .. } => BlockKind::NetgameFlags,
            Self::Device { .. } => BlockKind::Machines,
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Self::Teleporter { .. } => "teleporter link",
            Self::Device { .. } => "device link",
        }
    }
}

/// A teleporter flag an active link writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeleporterFlag {
    /// The netgame flag's index after every placement edit.
    pub index: u32,
    pub sender: bool,
    pub channel: u16,
}

/// An active link with its endpoints' final indices in its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveLink {
    pub id: OpId,
    pub link: Link,
    pub indices: [u32; 2],
}

/// The document's active links, resolved against the base map's counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// In op order.
    pub active: Vec<ActiveLink>,
    /// Each linked flag once, by final index.
    pub teleporters: Vec<TeleporterFlag>,
    /// Final machine indices of each group, ascending. Groups are ordered
    /// by their lowest member, which fixes the order they are added in.
    pub device_groups: Vec<Vec<u32>>,
}

impl ForgeDoc {
    /// Resolve the active links to final indices. The map's base count is
    /// needed for each block a link names.
    pub fn links(&self, base_counts: &BTreeMap<BlockKind, u32>) -> Result<Links> {
        let pass = Pass::run(&self.ops, base_counts, None, None)?;
        pass.resolve()
    }

    /// Resolve the active labels to final indices. The map's base count is
    /// needed for each block a label names.
    pub fn labels(&self, base_counts: &BTreeMap<BlockKind, u32>) -> Result<Labels> {
        Pass::run(&self.ops, base_counts, None, None)?.resolve_labels()
    }

    /// Active labels by placement identity, for the live editor.
    pub fn label_targets(
        &self,
        base_counts: &BTreeMap<BlockKind, u32>,
    ) -> Result<BTreeMap<Endpoint, Label>> {
        if !self.ops.iter().any(|op| matches!(&op.edit, Edit::Forge(Forge::Label { .. }))) {
            return Ok(BTreeMap::new());
        }
        Ok(Pass::run(&self.ops, base_counts, None, None)?
            .labels
            .into_iter()
            .map(|(target, (_, label))| (target, label))
            .collect())
    }

    /// Resolve the active pieces to final indices. The map's crate count is
    /// needed when the document has a piece.
    pub fn pieces(&self, base_counts: &BTreeMap<BlockKind, u32>) -> Result<Pieces> {
        if !has_piece_ops(&self.ops) {
            return Ok(Pieces::default());
        }
        Pass::run(&self.ops, base_counts, None, None)?.resolve_pieces()
    }

    /// Active pieces' definitions by placement identity, for a live session
    /// whose base things still use their original indices.
    pub fn piece_targets(
        &self,
        base_counts: &BTreeMap<BlockKind, u32>,
    ) -> Result<BTreeMap<Endpoint, PieceDef>> {
        if !has_piece_ops(&self.ops) {
            return Ok(BTreeMap::new());
        }
        Ok(Pass::run(&self.ops, base_counts, None, None)?
            .pieces
            .into_iter()
            .map(|(target, (_, def))| (target, def))
            .collect())
    }

    /// Resolve the active groups to final indices. The map's base count is
    /// needed for each block a group names.
    pub fn groups(&self, base_counts: &BTreeMap<BlockKind, u32>) -> Result<GroupSet> {
        Pass::run(&self.ops, base_counts, None, None)?.resolve_groups()
    }

    /// The active groups with their members named by identity, by the ID
    /// of the op that made each, for a live session whose base things
    /// still use their original indices.
    pub fn group_targets(
        &self,
        base_counts: &BTreeMap<BlockKind, u32>,
    ) -> Result<Vec<(OpId, Group)>> {
        if !self
            .ops
            .iter()
            .any(|op| matches!(op.edit, Edit::Forge(Forge::Group(_))))
        {
            return Ok(Vec::new());
        }
        Ok(Pass::run(&self.ops, base_counts, None, None)?
            .groups
            .into_iter()
            .collect())
    }

    /// Resolve active areas to final netgame flag indices.
    pub fn areas(
        &self,
        base_counts: &BTreeMap<BlockKind, u32>,
    ) -> Result<BTreeMap<u32, MarkerArea>> {
        if !has_area_ops(&self.ops) {
            return Ok(BTreeMap::new());
        }
        Pass::run(&self.ops, base_counts, None, None)?.resolve_areas()
    }

    /// Active areas by placement identity, for a live session whose base
    /// things still use their original indices.
    pub fn area_targets(
        &self,
        base_counts: &BTreeMap<BlockKind, u32>,
    ) -> Result<BTreeMap<Endpoint, Area>> {
        if !has_area_ops(&self.ops) {
            return Ok(BTreeMap::new());
        }
        Ok(Pass::run(&self.ops, base_counts, None, None)?.areas)
    }

    /// The flags a `Show` op has set, by placement identity: the last op
    /// of each flag a later reset does not cover. A flag with none has the
    /// default of who added it ([`ForgeDoc::shown_flags`]).
    pub fn show_targets(
        &self,
        base_counts: &BTreeMap<BlockKind, u32>,
    ) -> Result<BTreeMap<Endpoint, bool>> {
        if !has_show_ops(&self.ops) {
            return Ok(BTreeMap::new());
        }
        Ok(Pass::run(&self.ops, base_counts, None, None)?.shows)
    }

    /// The final indices of the netgame flags shown in play: a flag the
    /// document added unless a `Show` op turned it off, a flag of the base
    /// map only when one turned it on. A document that adds no flag and has
    /// no `Show` op shows none, and so does a map whose flag count is not
    /// known.
    pub fn shown_flags(&self, base_counts: &BTreeMap<BlockKind, u32>) -> Result<BTreeSet<u32>> {
        if !has_show_ops(&self.ops) && !has_flag_adds(&self.ops) {
            return Ok(BTreeSet::new());
        }
        let mut pass = Pass::run(&self.ops, base_counts, None, None)?;
        let shows = std::mem::take(&mut pass.shows);
        let Some(rows) = pass.rows(FLAGS) else {
            return Ok(BTreeSet::new());
        };
        Ok(rows
            .iter()
            .enumerate()
            .filter(|(_, end)| {
                shows
                    .get(*end)
                    .copied()
                    .unwrap_or(matches!(end, Endpoint::Added(_)))
            })
            .map(|(i, _)| i as u32)
            .collect())
    }
}

fn invalid(what: &str, reason: impl Into<String>) -> Refusal {
    Refusal::invalid(what, reason)
}

/// Checks that need only the op itself.
pub(crate) fn op(edit: &Forge) -> Result<()> {
    let link = match edit {
        Forge::Label { target, label } => return crate::labels::check_op(target, label.as_ref()),
        Forge::Group(group) => return crate::groups::check_op(group),
        Forge::Piece { target, def } => return piece::check_op(target, def),
        Forge::Ungroup { group } | Forge::GroupLock { group, .. } if group.0 == 0 => {
            return Err(invalid("group", "want the ID of a group op"));
        }
        Forge::Ungroup { .. } | Forge::GroupLock { .. } => return Ok(()),
        Forge::Unlink { link } if link.0 == 0 => {
            return Err(invalid("unlink", "want the ID of a link op"));
        }
        Forge::Unlink { .. } => return Ok(()),
        Forge::Link(link) => link,
    };
    let block = link.block();
    for end in link.endpoints() {
        match end {
            Endpoint::Base { block: b, .. } if b != block => {
                return Err(invalid(
                    link.what(),
                    format!("want {} entries", block.name()),
                ));
            }
            Endpoint::Base { index, .. } if index > MAX_ENTRY_INDEX => {
                return Err(invalid(link.what(), "entry index exceeds block limit"));
            }
            Endpoint::Added(OpId(0)) => {
                return Err(invalid(link.what(), "want the ID of an add op"));
            }
            _ => {}
        }
    }
    match *link {
        Link::Teleporter {
            sender,
            receiver,
            channel,
        } => {
            if sender.identity() == receiver.identity() {
                return Err(invalid(link.what(), "a flag cannot link to itself"));
            }
            if channel > MAX_CHANNEL {
                return Err(invalid(link.what(), "channel exceeds the identifier range"));
            }
        }
        Link::Device { from, to } => {
            if from.identity() >= to.identity() {
                return Err(invalid(
                    link.what(),
                    "want two machines, the lower endpoint first",
                ));
            }
        }
    }
    Ok(())
}

/// Checks over the active document: endpoints exist when the link is made,
/// a linked entry is not removed, each flag keeps one role and channel,
/// each base entry has one print, every placement of the piece tag has a
/// definition and every definition a placement of it, and the entry ops'
/// rules (`Pass::entry`).
pub(crate) fn check(ops: &[Op], limits: &Limits) -> Result<()> {
    let pass = Pass::run(
        ops,
        &limits.base_counts,
        limits.world,
        Some(&limits.base_flag_types),
    )?;
    pass.check_pieces()?;
    pass.check_hills()
}

struct Role {
    sender: bool,
    channel: u16,
    links: u32,
}

struct Pass<'a> {
    base: &'a BTreeMap<BlockKind, u32>,
    /// Entry identities in index order, for the link blocks whose base
    /// count is known.
    rows: BTreeMap<BlockKind, Vec<Endpoint>>,
    added: BTreeMap<OpId, BlockKind>,
    gone: BTreeSet<Endpoint>,
    active: BTreeMap<OpId, Link>,
    order: Vec<OpId>,
    roles: BTreeMap<Endpoint, Role>,
    labels: BTreeMap<Endpoint, (OpId, Label)>,
    /// The crates that hold the piece tag.
    tagged: BTreeSet<Endpoint>,
    /// The definition of each piece, with the op that gave it.
    pieces: BTreeMap<Endpoint, (OpId, PieceDef)>,
    /// A crate edit by running index named an entry the pass cannot resolve
    /// (the map's crate count is unknown), so which crates hold the piece
    /// tag is not known. The piece rules that need it wait for a map that
    /// has the count; a document is no stricter without one than with one.
    blind: bool,
    /// The active groups, by the op that made each.
    groups: BTreeMap<OpId, Group>,
    /// The group each grouped entry is in.
    grouped: BTreeMap<Endpoint, OpId>,
    areas: BTreeMap<Endpoint, Area>,
    /// The flags a `Show` op has set, by identity.
    shows: BTreeMap<Endpoint, bool>,
    /// Flag types by identity, tracked only when the document shapes an area.
    flag_types: Option<BTreeMap<Endpoint, u16>>,
    /// The print each base entry is named with, by identity.
    prints: BTreeMap<Endpoint, Print>,
    /// Base entries an entry op has changed since the last reset.
    edited: BTreeSet<Endpoint>,
    /// The ops a later reset covers (`entry::covered`).
    covered: BTreeSet<OpId>,
    /// Objects with a `games` set: such an entry is left out of a map
    /// built for another engine, so it has no link and no label.
    games: BTreeSet<Endpoint>,
    world: Option<WorldBounds>,
}

impl<'a> Pass<'a> {
    fn run(
        ops: &[Op],
        base: &'a BTreeMap<BlockKind, u32>,
        world: Option<WorldBounds>,
        base_flag_types: Option<&[u16]>,
    ) -> Result<Self> {
        let flag_types = base_flag_types.filter(|_| has_area_ops(ops)).map(|kinds| {
            kinds
                .iter()
                .enumerate()
                .map(|(i, &kind)| (Endpoint::base(FLAGS, i as u32), kind))
                .collect()
        });
        let mut pass = Self {
            base,
            rows: BTreeMap::new(),
            added: BTreeMap::new(),
            gone: BTreeSet::new(),
            active: BTreeMap::new(),
            order: Vec::new(),
            roles: BTreeMap::new(),
            labels: BTreeMap::new(),
            tagged: BTreeSet::new(),
            pieces: BTreeMap::new(),
            blind: false,
            groups: BTreeMap::new(),
            grouped: BTreeMap::new(),
            areas: BTreeMap::new(),
            shows: BTreeMap::new(),
            flag_types,
            prints: BTreeMap::new(),
            edited: BTreeSet::new(),
            covered: entry::covered(ops),
            games: BTreeSet::new(),
            world,
        };
        for op in ops {
            match &op.edit {
                Edit::Placement(placement) => pass.placement(op.id, placement)?,
                Edit::Forge(Forge::Link(link)) => {
                    let link = pass.bare(link)?;
                    pass.link(op.id, &link)?
                }
                Edit::Forge(Forge::Unlink { link }) => pass.unlink(*link)?,
                Edit::Forge(Forge::Label { target, label }) => {
                    let target = pass.name(*target)?;
                    pass.label(op.id, target, label.as_ref())?
                }
                Edit::Forge(Forge::Piece { target, def }) => {
                    let target = pass.name(*target)?;
                    pass.piece(op.id, target, def)?
                }
                Edit::Forge(Forge::Group(group)) => pass.group(op.id, group)?,
                Edit::Forge(Forge::Ungroup { group }) => pass.ungroup(*group)?,
                Edit::Forge(Forge::GroupLock { group, locked }) => {
                    pass.group_lock(*group, *locked)?
                }
                Edit::Entry(edit) => pass.entry(op.id, edit)?,
                _ => {}
            }
        }
        Ok(pass)
    }

    fn rows(&mut self, block: BlockKind) -> Option<&mut Vec<Endpoint>> {
        let count = *self.base.get(&block)?;
        Some(self.rows.entry(block).or_insert_with(|| {
            (0..count)
                .map(|index| Endpoint::base(block, index))
                .collect()
        }))
    }

    /// The identity `end` names, after recording its print. One base entry
    /// has one print in a document.
    fn name(&mut self, end: Endpoint) -> Result<Endpoint> {
        let identity = end.identity();
        if let Some(print) = end.print()
            && *self.prints.entry(identity).or_insert(print) != print
        {
            return Err(invalid(
                "print",
                "the entry is named with two different prints",
            ));
        }
        Ok(identity)
    }

    /// The link with its endpoints' identities.
    fn bare(&mut self, link: &Link) -> Result<Link> {
        Ok(match *link {
            Link::Teleporter {
                sender,
                receiver,
                channel,
            } => Link::Teleporter {
                sender: self.name(sender)?,
                receiver: self.name(receiver)?,
                channel,
            },
            Link::Device { from, to } => Link::Device {
                from: self.name(from)?,
                to: self.name(to)?,
            },
        })
    }

    /// An entry op: its target exists and is not removed, an added
    /// target's write fits its block, and a reset follows an entry op on
    /// its entry. A removal requires the links, label and area to be clear.
    fn entry(&mut self, id: OpId, edit: &EntryOp) -> Result<()> {
        let what = edit.what();
        let target = self.name(edit.target())?;
        let block = match target {
            Endpoint::Base { block, index, .. } => {
                if self.base.get(&block).is_some_and(|&n| index >= n) {
                    return Err(invalid(what, format!("names no {} entry", block.name())));
                }
                block
            }
            Endpoint::Added(add) => {
                let block = *self
                    .added
                    .get(&add)
                    .ok_or_else(|| invalid(what, "names no added entry"))?;
                entry::check_added(edit, block, self.world)?;
                block
            }
        };
        if let EntryOp::Reset { .. } = edit {
            if self.tagged.contains(&target) {
                return Err(invalid(
                    what,
                    "the entry holds the piece tag: write its palette index back first",
                ));
            }
            if !self.edited.remove(&target) {
                return Err(invalid(what, "the entry has no edit to reset"));
            }
            self.gone.remove(&target);
            self.areas.remove(&target);
            self.shows.remove(&target);
            self.games.remove(&target);
            return Ok(());
        }
        if self.gone.contains(&target) {
            return Err(invalid(what, "names a removed entry"));
        }
        if let Endpoint::Base { .. } = target {
            self.edited.insert(target);
        }
        if let EntryOp::Property {
            property: Property::Games(set),
            ..
        } = edit
            && !self.covered.contains(&id)
        {
            if set.is_some() {
                if self.linked(target) {
                    return Err(invalid(what, "a linked entry is in every game type"));
                }
                if self.labels.contains_key(&target) {
                    return Err(invalid(what, "a labelled entry is in every game type"));
                }
                self.games.insert(target);
            } else {
                self.games.remove(&target);
            }
        }
        if let EntryOp::Set { write, .. } = edit
            && block == piece::PIECE_BLOCK
            && write.field == piece::PALETTE_FIELD
        {
            self.retag(target, piece::is_piece_value(&write.value))?;
        }
        if let EntryOp::Area { area, .. } = edit {
            match area {
                Some(area) => {
                    self.areas.insert(target, area.clone());
                }
                None if self.areas.remove(&target).is_none() => {
                    return Err(invalid(what, "the flag has no area to clear"));
                }
                None => {}
            }
        }
        if let EntryOp::Show { on, .. } = edit {
            self.shows.insert(target, *on);
        }
        if let EntryOp::Set { write, .. } = edit
            && block == FLAGS
            && !self.covered.contains(&id)
            && let Some(types) = &mut self.flag_types
            && let Some(kind) = flag_type(write)
        {
            types.insert(target, kind);
        }
        if let EntryOp::Remove { .. } = edit {
            if self.linked(target) {
                return Err(invalid(block.name(), "remove the entry's links first"));
            }
            if self.labels.contains_key(&target) {
                return Err(invalid(block.name(), "clear the entry's label first"));
            }
            if self.grouped.contains_key(&target) {
                return Err(invalid(block.name(), "ungroup the entry first"));
            }
            if self.areas.contains_key(&target) {
                return Err(invalid(block.name(), "clear the flag's area first"));
            }
            self.gone.insert(target);
            self.shows.remove(&target);
            self.tagged.remove(&target);
            self.pieces.remove(&target);
            // A removal a later reset covers is left out by the fold, so
            // the entry keeps its row for the final indices.
            if !self.covered.contains(&id)
                && let Some(rows) = self.rows(block)
                && let Some(i) = rows.iter().position(|e| *e == target)
            {
                rows.swap_remove(i);
            }
        }
        Ok(())
    }

    fn placement(&mut self, id: OpId, placement: &Placement) -> Result<()> {
        let block = placement.block();
        match *placement {
            Placement::Add {
                like, ref fields, ..
            } => {
                self.added.insert(id, block);
                if block == piece::PIECE_BLOCK {
                    self.add_crate(id, like, fields);
                }
                if block == FLAGS && self.flag_types.is_some() {
                    let kind = fields.iter().find_map(flag_type).or_else(|| match like {
                        Some(index) => {
                            let source = *self.rows(FLAGS)?.get(index as usize)?;
                            self.flag_types.as_ref()?.get(&source).copied()
                        }
                        None => Some(0),
                    });
                    if let (Some(types), Some(kind)) = (&mut self.flag_types, kind) {
                        types.insert(Endpoint::Added(id), kind);
                    }
                }
                if let Some(rows) = self.rows(block) {
                    rows.push(Endpoint::Added(id));
                }
            }
            Placement::Remove { index, .. } => {
                let Some(rows) = self.rows(block) else {
                    self.blind |= block == piece::PIECE_BLOCK;
                    return Ok(());
                };
                // The placement counts refuse an index past the end.
                if (index as usize) < rows.len() {
                    let end = rows.swap_remove(index as usize);
                    if self.linked(end) {
                        return Err(invalid(block.name(), "remove the entry's links first"));
                    }
                    if self.labels.contains_key(&end) {
                        return Err(invalid(block.name(), "clear the entry's label first"));
                    }
                    if self.grouped.contains_key(&end) {
                        return Err(invalid(block.name(), "ungroup the entry first"));
                    }
                    if self.areas.contains_key(&end) {
                        return Err(invalid(block.name(), "clear the flag's area first"));
                    }
                    self.gone.insert(end);
                    self.tagged.remove(&end);
                    self.pieces.remove(&end);
                }
            }
            Placement::Set {
                index, ref write, ..
            } if block == piece::PIECE_BLOCK && write.field == piece::PALETTE_FIELD => {
                let target = self
                    .rows(block)
                    .and_then(|rows| rows.get(index as usize))
                    .copied();
                match target {
                    Some(target) => self.retag(target, piece::is_piece_value(&write.value))?,
                    None => self.blind = true,
                }
            }
            Placement::Set {
                index, ref write, ..
            } if block == FLAGS && self.flag_types.is_some() => {
                let target = self
                    .rows(FLAGS)
                    .and_then(|rows| rows.get(index as usize))
                    .copied();
                if let (Some(types), Some(target), Some(kind)) =
                    (&mut self.flag_types, target, flag_type(write))
                {
                    types.insert(target, kind);
                }
            }
            Placement::Set { .. } => {}
        }
        Ok(())
    }

    fn linked(&self, end: Endpoint) -> bool {
        self.active.values().any(|l| l.endpoints().contains(&end))
    }

    fn exists(&self, link: &Link, end: Endpoint) -> Result<()> {
        let block = link.block();
        let present = match end {
            Endpoint::Base { index, .. } => self.base.get(&block).is_none_or(|&n| index < n),
            Endpoint::Added(id) => self.added.get(&id) == Some(&block),
        };
        if !present || self.gone.contains(&end) {
            return Err(invalid(
                link.what(),
                format!("names no {} entry", block.name()),
            ));
        }
        Ok(())
    }

    fn link(&mut self, id: OpId, link: &Link) -> Result<()> {
        for end in link.endpoints() {
            self.exists(link, end)?;
            if self.games.contains(&end) {
                return Err(invalid(
                    link.what(),
                    "an entry with game types has no links: clear its game types first",
                ));
            }
        }
        if self.active.values().any(|l| l == link) {
            return Err(invalid(link.what(), "the link already exists"));
        }
        if let Link::Teleporter {
            sender,
            receiver,
            channel,
        } = *link
        {
            for (end, is_sender) in [(sender, true), (receiver, false)] {
                if let Some(role) = self.roles.get(&end) {
                    if role.sender != is_sender {
                        return Err(invalid(
                            link.what(),
                            "a flag is either a sender or a receiver",
                        ));
                    }
                    if role.channel != channel {
                        return Err(invalid(
                            link.what(),
                            format!("the flag is already on channel {}", role.channel),
                        ));
                    }
                }
            }
            for (end, is_sender) in [(sender, true), (receiver, false)] {
                self.roles
                    .entry(end)
                    .or_insert(Role {
                        sender: is_sender,
                        channel,
                        links: 0,
                    })
                    .links += 1;
            }
        }
        self.active.insert(id, *link);
        self.order.push(id);
        Ok(())
    }

    fn unlink(&mut self, id: OpId) -> Result<()> {
        let link = self
            .active
            .remove(&id)
            .ok_or_else(|| invalid("unlink", "names no active link"))?;
        self.order.retain(|&o| o != id);
        if let Link::Teleporter { .. } = link {
            for end in link.endpoints() {
                if let Some(role) = self.roles.get_mut(&end) {
                    role.links -= 1;
                    if role.links == 0 {
                        self.roles.remove(&end);
                    }
                }
            }
        }
        Ok(())
    }

    fn label(&mut self, id: OpId, target: Endpoint, label: Option<&Label>) -> Result<()> {
        let present = match target {
            Endpoint::Base { block, index, .. } => self.base.get(&block).is_none_or(|&n| index < n),
            Endpoint::Added(add) => self.added.contains_key(&add),
        };
        if !present || self.gone.contains(&target) {
            return Err(invalid("label", "names no entry"));
        }
        match label {
            Some(_) if self.games.contains(&target) => {
                return Err(invalid(
                    "label",
                    "an entry with game types has no label: clear its game types first",
                ));
            }
            Some(label) => {
                self.labels.insert(target, (id, label.clone()));
            }
            None => {
                if self.labels.remove(&target).is_none() {
                    return Err(invalid("label", "the entry has no label to clear"));
                }
            }
        }
        Ok(())
    }

    /// A crate the document adds: it holds the piece tag when its fields
    /// write it, or, with no palette write, when its `like` source does, and
    /// then it takes the source's definition.
    fn add_crate(&mut self, id: OpId, like: Option<u32>, fields: &[FieldWrite]) {
        let this = Endpoint::Added(id);
        let written = fields.iter().find(|w| w.field == piece::PALETTE_FIELD);
        if let Some(write) = written {
            if piece::is_piece_value(&write.value) {
                self.tagged.insert(this);
            }
            return;
        }
        let source = like.and_then(|i| {
            self.rows(piece::PIECE_BLOCK)
                .and_then(|rows| rows.get(i as usize))
                .copied()
        });
        self.blind |= like.is_some() && source.is_none();
        if let Some(source) = source
            && self.tagged.contains(&source)
        {
            self.tagged.insert(this);
            if let Some((_, def)) = self.pieces.get(&source).cloned() {
                self.pieces.insert(this, (id, def));
            }
        }
    }

    /// The palette index of a crate is written: it holds the piece tag, or
    /// no longer does. A piece with a definition keeps its tag.
    fn retag(&mut self, target: Endpoint, is_piece: bool) -> Result<()> {
        if is_piece {
            self.tagged.insert(target);
        } else {
            if self.pieces.contains_key(&target) {
                return Err(invalid(
                    "piece",
                    "a definition belongs to a placement of the piece tag: remove the piece",
                ));
            }
            self.tagged.remove(&target);
        }
        Ok(())
    }

    fn piece(&mut self, id: OpId, target: Endpoint, def: &PieceDef) -> Result<()> {
        let present = match target {
            Endpoint::Base { block, index, .. } => self.base.get(&block).is_none_or(|&n| index < n),
            Endpoint::Added(add) => self.added.contains_key(&add),
        };
        if !present || self.gone.contains(&target) {
            return Err(invalid("piece", "names no entry"));
        }
        if !self.blind && !self.tagged.contains(&target) {
            return Err(invalid(
                "piece",
                "a definition belongs to a placement of the piece tag",
            ));
        }
        self.pieces.insert(target, (id, def.clone()));
        Ok(())
    }

    /// Every crate that holds the piece tag has a definition.
    fn check_pieces(&self) -> Result<()> {
        if !self.blind && self.tagged.iter().any(|end| !self.pieces.contains_key(end)) {
            return Err(invalid(
                "piece",
                "a placement of the piece tag has no definition",
            ));
        }
        Ok(())
    }

    fn resolve_pieces(mut self) -> Result<Pieces> {
        let pieces = std::mem::take(&mut self.pieces);
        if !pieces.is_empty() && self.rows(piece::PIECE_BLOCK).is_none() {
            return Err(invalid(
                "pieces",
                format!("the map's {} count is needed", piece::PIECE_BLOCK.name()),
            ));
        }
        let mut active = Vec::with_capacity(pieces.len());
        for (target, (id, def)) in pieces {
            active.push(ActivePiece {
                id,
                index: self.index(piece::PIECE_BLOCK, target)?,
                def,
            });
        }
        active.sort_by_key(|p| p.index);
        Ok(Pieces { active })
    }

    fn group(&mut self, id: OpId, group: &Group) -> Result<()> {
        let mut members = Vec::with_capacity(group.members.len());
        for &end in &group.members {
            let end = self.name(end)?;
            let present = match end {
                Endpoint::Base { block, index, .. } => {
                    self.base.get(&block).is_none_or(|&n| index < n)
                }
                Endpoint::Added(add) => self.added.contains_key(&add),
            };
            if !present || self.gone.contains(&end) {
                return Err(invalid("group", "names no entry"));
            }
            if self.grouped.contains_key(&end) {
                return Err(invalid("group", "an object is already in a group"));
            }
            members.push(end);
        }
        for &end in &members {
            self.grouped.insert(end, id);
        }
        self.groups.insert(
            id,
            Group {
                members,
                ..group.clone()
            },
        );
        Ok(())
    }

    fn ungroup(&mut self, id: OpId) -> Result<()> {
        let group = self
            .groups
            .remove(&id)
            .ok_or_else(|| invalid("ungroup", "names no active group"))?;
        for end in group.members {
            self.grouped.remove(&end);
        }
        Ok(())
    }

    fn group_lock(&mut self, id: OpId, locked: bool) -> Result<()> {
        self.groups
            .get_mut(&id)
            .ok_or_else(|| invalid("group", "names no active group"))?
            .locked = locked;
        Ok(())
    }

    fn resolve_groups(mut self) -> Result<GroupSet> {
        let groups = std::mem::take(&mut self.groups);
        let mut active = Vec::with_capacity(groups.len());
        for (id, group) in groups {
            let mut members = Vec::with_capacity(group.members.len());
            for end in group.members {
                let block = match end {
                    Endpoint::Base { block, .. } => block,
                    Endpoint::Added(add) => self.added[&add],
                };
                if self.rows(block).is_none() {
                    return Err(invalid(
                        "groups",
                        format!("the map's {} count is needed", block.name()),
                    ));
                }
                members.push((block, self.index(block, end)?));
            }
            active.push(ActiveGroup {
                id,
                name: group.name,
                pivot_first: group.pivot_first,
                locked: group.locked,
                members,
            });
        }
        Ok(GroupSet { active })
    }

    fn check_hills(&self) -> Result<()> {
        let Some(types) = &self.flag_types else {
            return Ok(());
        };
        if self.areas.is_empty() {
            return Ok(());
        }
        let mut hills = BTreeMap::new();
        let labelled = self.labels.keys().filter(|end| !types.contains_key(*end));
        for end in types.keys().chain(labelled) {
            let block = match *end {
                Endpoint::Base { block, .. } => block,
                Endpoint::Added(id) => self.added[&id],
            };
            if block != FLAGS || self.gone.contains(end) {
                continue;
            }
            let label = self
                .labels
                .get(end)
                .map(|(_, label)| label.clone())
                .or_else(|| types.get(end).and_then(|&kind| builtin_label(kind)));
            if let Some(label) = label
                && label.text == "hill_corner"
            {
                let (count, shaped) = hills.entry(label.number).or_insert((0, false));
                *count += 1;
                *shaped |= self.areas.contains_key(end);
            }
        }
        if hills.values().any(|&(count, shaped)| count >= 3 && shaped) {
            return Err(Refusal::Area("a hill with corners takes no area".into()));
        }
        Ok(())
    }

    fn resolve_areas(mut self) -> Result<BTreeMap<u32, MarkerArea>> {
        if self.areas.is_empty() {
            return Ok(BTreeMap::new());
        }
        if self.rows(FLAGS).is_none() {
            return Err(invalid("areas", "the map's netgame_flags count is needed"));
        }
        std::mem::take(&mut self.areas)
            .into_iter()
            .map(|(target, area)| Ok((self.index(FLAGS, target)?, area.marker_area())))
            .collect()
    }

    fn resolve_labels(mut self) -> Result<Labels> {
        let labels = std::mem::take(&mut self.labels);
        let mut active = Vec::with_capacity(labels.len());
        for (target, (id, label)) in labels {
            let block = match target {
                Endpoint::Base { block, .. } => block,
                Endpoint::Added(add) => self.added[&add],
            };
            if self.rows(block).is_none() {
                return Err(invalid(
                    "labels",
                    format!("the map's {} count is needed", block.name()),
                ));
            }
            active.push(ActiveLabel {
                id,
                block,
                index: self.index(block, target)?,
                label,
            });
        }
        active.sort_by_key(|l| (l.block, l.index));
        Ok(Labels { active })
    }

    fn index(&self, block: BlockKind, end: Endpoint) -> Result<u32> {
        self.rows
            .get(&block)
            .and_then(|rows| rows.iter().position(|e| *e == end))
            .map(|i| i as u32)
            .ok_or_else(|| invalid("links", format!("names no {} entry", block.name())))
    }

    fn resolve(mut self) -> Result<Links> {
        // A linked block no placement touched still needs its base rows.
        let blocks: BTreeSet<_> = self.active.values().map(Link::block).collect();
        for block in blocks {
            if self.rows(block).is_none() {
                return Err(invalid(
                    "links",
                    format!("the map's {} count is needed", block.name()),
                ));
            }
        }
        let mut links = Links::default();
        for id in &self.order {
            let link = self.active[id];
            let [a, b] = link.endpoints();
            links.active.push(ActiveLink {
                id: *id,
                link,
                indices: [self.index(link.block(), a)?, self.index(link.block(), b)?],
            });
        }
        let mut flags = BTreeMap::new();
        let mut machines = Groups::default();
        for active in &links.active {
            match active.link {
                Link::Teleporter { channel, .. } => {
                    for (index, sender) in [(active.indices[0], true), (active.indices[1], false)] {
                        flags.insert(
                            index,
                            TeleporterFlag {
                                index,
                                sender,
                                channel,
                            },
                        );
                    }
                }
                Link::Device { .. } => machines.join(active.indices[0], active.indices[1]),
            }
        }
        links.teleporters = flags.into_values().collect();
        links.device_groups = machines.finish();
        Ok(links)
    }
}

fn has_piece_ops(ops: &[Op]) -> bool {
    ops.iter()
        .any(|op| matches!(&op.edit, Edit::Forge(Forge::Piece { .. })))
}

fn has_area_ops(ops: &[Op]) -> bool {
    ops.iter()
        .any(|op| matches!(&op.edit, Edit::Entry(EntryOp::Area { .. })))
}

fn has_show_ops(ops: &[Op]) -> bool {
    ops.iter()
        .any(|op| matches!(&op.edit, Edit::Entry(EntryOp::Show { .. })))
}

fn has_flag_adds(ops: &[Op]) -> bool {
    ops.iter().any(|op| {
        matches!(&op.edit, Edit::Placement(p @ Placement::Add { .. }) if p.block() == FLAGS)
    })
}

fn flag_type(write: &FieldWrite) -> Option<u16> {
    match (write.field.as_str(), &write.value) {
        ("type", Value::Int(n)) => u16::try_from(*n).ok(),
        _ => None,
    }
}

/// Union-find over machine indices.
#[derive(Default)]
struct Groups {
    parent: BTreeMap<u32, u32>,
}

impl Groups {
    fn root(&mut self, mut i: u32) -> u32 {
        while let Some(&p) = self.parent.get(&i) {
            if p == i {
                break;
            }
            i = p;
        }
        i
    }

    fn join(&mut self, a: u32, b: u32) {
        self.parent.entry(a).or_insert(a);
        self.parent.entry(b).or_insert(b);
        let (ra, rb) = (self.root(a), self.root(b));
        let (low, high) = (ra.min(rb), ra.max(rb));
        self.parent.insert(high, low);
    }

    fn finish(mut self) -> Vec<Vec<u32>> {
        let members: Vec<u32> = self.parent.keys().copied().collect();
        let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for m in members {
            let root = self.root(m);
            groups.entry(root).or_default().push(m);
        }
        // Each root is its group's lowest member, and members are visited in
        // ascending order, so both levels are already sorted.
        groups.into_values().collect()
    }
}
