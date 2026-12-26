use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use forge_doc::{
    ActiveLink, Area, Before, BlockKind, Edit, Endpoint, Entry, EntryOp, F32, FieldWrite, Forge,
    ForgeDoc, Limits, Link, Links, LogHead, MarkerArea, Op, Placement, Proposal, Sha256, Value,
};

use crate::things::{self, Kept, Own, OwnMap};
use crate::{
    AddedTeleporter, BaseRows, Frame, Linkable, OpId, PaletteItem, PlacedObject, Teleporter, Thing, ThingKind,
    World, files, links, props, scene,
};

mod area;
pub(crate) mod budget;
mod entries;
mod ground;
mod groups;
mod prefabs;
mod nav;
mod pieces;
mod reload;
mod shared;
mod waves;

pub use area::{Goal, flag_label};

pub use ground::{
    GroundBuilder, GroundClassCost, GroundProblem, GroundReceipt, GroundReport, GroundState,
    NO_CLASSES, PlacedMarker,
};
pub use groups::GroupInfo;
#[cfg(test)]
pub(crate) use groups::carried;
pub use nav::{NavBuilder, NavLine, NavProblem, NavReport, NavState};
pub use pieces::PIECES_LOCAL_ONLY;
pub use reload::{CopyKind, Reopened, live_form};
pub use shared::{Outgoing, SHARED_PROPOSE, SHARED_REDO, SessionAdmit};
pub use waves::WAVES_HOST_ONLY;

#[derive(Clone, Debug)]
pub struct Session {
    doc: ForgeDoc,
    author: String,
    limits: Limits,
    palette: Vec<PaletteItem>,
    budget: usize,
    objects: Vec<PlacedObject>,
    pub(crate) disabled_barriers: std::collections::BTreeSet<OpId>,
    /// The loaded map's teleporter flags with their own channels.
    teleporters: Vec<Teleporter>,
    /// The loaded map's rows as the session opened them. Shared by every
    /// candidate clone; never in the document, the log or a save.
    base: Arc<Kept>,
    /// The own entries as the document leaves them.
    own: OwnMap,
    /// The own entries as the world holds them: the document's, but for a
    /// held entry's frame.
    own_live: OwnMap,
    /// The spare clips the world holds, by netgame item row
    /// ([`World::spare_clips`]).
    clips_live: BTreeMap<u32, u8>,
    /// The starting points' weights the world holds, by row
    /// ([`World::spawn_weight`]).
    weights_live: BTreeMap<u32, forge_doc::SpawnWeight>,
    /// The item rows the world holds back at a round's start
    /// ([`World::place_at_start`]); the value is always `true`.
    held_live: BTreeMap<u32, bool>,
    /// The entry held and the tick of its last move: a hold moves at most
    /// once a tick.
    held: Option<(Endpoint, u32)>,
    head: LogHead,
    log: Vec<Entry>,
    log_bytes: usize,
    last_id: u32,
    // One drop can write both position and rotation at the same tick.
    undo: Vec<usize>,
    redo: Vec<Vec<Op>>,
    // Only set if the engine refused both a load and its compensation.
    repair: Option<Vec<scene::Object>>,
    own_repair: Option<OwnMap>,
    /// Set in a synchronous network game ([`Session::share`]): edits queue
    /// for the host instead of applying here.
    shared: Option<shared::Shared>,
    /// The AI ground's recipe and last build, beside the document.
    ground: ground::Track,
    /// The last **Generate nav**, beside the document.
    nav: nav::Track,
    /// The wave set, beside the document.
    waves: waves::Track,
    /// The kit of the map the session runs on, when it has one.
    kit: Option<entries::Kit>,
    /// What the running map holds of the document: the form it was built
    /// from (**Rebuild map**, [`Session::reopen`]).
    baked: reload::Baked,
}

impl Session {
    pub fn new(
        base: ForgeDoc,
        limits: Limits,
        palette: Vec<PaletteItem>,
        budget: usize,
    ) -> Result<Self, String> {
        if !base.ops.is_empty() {
            return Err("Start with the loaded base map, then load the Forge document.".into());
        }
        if limits.world.is_none() {
            return Err("The map has no BSP world bounds.".into());
        }
        if palette
            .iter()
            .any(|p| !limits.base_counts.contains_key(&p.block))
        {
            return Err("The map is missing a palette block's placement count.".into());
        }
        forge_doc::validate(&base, &limits).map_err(reason)?;
        let head = LogHead::genesis(&base).map_err(reason)?;
        // The loaded map is the base: it holds the empty document.
        let baked = reload::Baked::of(&reload::live_form(&base, &limits.base_counts)?);
        Ok(Self {
            author: base.author.clone(),
            doc: base,
            limits,
            palette,
            budget,
            objects: vec![],
            disabled_barriers: Default::default(),
            teleporters: vec![],
            base: Arc::default(),
            own: OwnMap::new(),
            own_live: OwnMap::new(),
            clips_live: BTreeMap::new(),
            weights_live: BTreeMap::new(),
            held_live: BTreeMap::new(),
            held: None,
            head,
            log: vec![],
            log_bytes: 0,
            last_id: 0,
            undo: vec![],
            redo: vec![],
            repair: None,
            own_repair: None,
            shared: None,
            ground: ground::Track::default(),
            nav: nav::Track::default(),
            waves: waves::Track::default(),
            kit: None,
            baked,
        })
    }

    /// The loaded map's rows, read from the running scenario as the session
    /// opens, before any edit. A block whose rows are not the map's (another
    /// count, a missing row, a print that is not its fields') is left out
    /// by name with the blocks that did not read; its entries are not
    /// things and an edit naming one is refused.
    pub fn with_base(mut self, base: BaseRows) -> Self {
        self.base = Arc::new(Kept::new(base, &self.limits.base_counts));
        if let Some(types) = self.base.flag_types() {
            self.limits.base_flag_types = types;
        }
        self
    }

    /// The blocks of the loaded map left out of the things, each as
    /// `block: reason`.
    pub fn left_out(&self) -> &[String] {
        &self.base.left_out
    }

    /// Every thing of the loaded map: the own entries as the document leaves
    /// them, in the layout's block order and then index order, then the
    /// added ones in scenario order. A removed entry is not listed.
    pub fn things(&self) -> Vec<Thing> {
        let mut out = things::own_things(&self.base, &self.own);
        if let Ok(scene) = scene::project(&self.doc, &self.limits, &self.palette, self.budget) {
            out.extend(scene.objects.iter().map(added_thing));
            out.extend(scene.markers.iter().map(added_flag));
            out.extend(scene.entries.iter().map(added_entry));
        }
        out
    }

    /// The thing `id` names, by identity: an own entry with or without its
    /// print, or an added one.
    pub fn thing(&self, id: Endpoint) -> Option<Thing> {
        match id.identity() {
            Endpoint::Added(op) => {
                let scene =
                    scene::project(&self.doc, &self.limits, &self.palette, self.budget).ok()?;
                scene
                    .objects
                    .iter()
                    .find(|o| o.id == op)
                    .map(added_thing)
                    .or_else(|| scene.markers.iter().find(|m| m.id == op).map(added_flag))
                    .or_else(|| scene.entries.iter().find(|e| e.id == op).map(added_entry))
            }
            Endpoint::Base { block, index, .. } => {
                let row = self.base.row(block, index).ok()?;
                things::own_thing(row, self.own.get(&(block, index)))
            }
        }
    }

    /// The loaded map's teleporter flags, which the Links tool can join.
    pub fn with_teleporters(mut self, teleporters: Vec<Teleporter>) -> Result<Self, String> {
        let count = self
            .limits
            .base_counts
            .get(&BlockKind::NetgameFlags)
            .copied()
            .ok_or("The map is missing its netgame flag count.")?;
        if teleporters.iter().any(|t| t.index >= count) {
            return Err("A teleporter names a missing netgame flag.".into());
        }
        self.teleporters = teleporters;
        Ok(self)
    }

    pub fn document(&self) -> &ForgeDoc {
        &self.doc
    }
    /// The ID of the newest operation applied: the copy a Duplicate made.
    pub fn last_op_id(&self) -> OpId {
        OpId(self.last_id)
    }

    /// The ID of the newest placement add in the document: the copy a
    /// Duplicate made, which a goal's area op follows.
    pub fn last_add_id(&self) -> Option<OpId> {
        self.doc
            .ops
            .iter()
            .rev()
            .find(|op| matches!(op.edit, Edit::Placement(Placement::Add { .. })))
            .map(|op| op.id)
    }

    pub fn log(&self) -> &[Entry] {
        &self.log
    }
    pub fn head(&self) -> LogHead {
        self.head
    }
    pub fn objects(&self) -> &[PlacedObject] {
        &self.objects
    }
    pub fn palette(&self) -> &[PaletteItem] {
        &self.palette
    }
    pub fn budget(&self) -> usize {
        self.budget
    }

    /// The map's teleporter flags with the channels the document gives them.
    /// A flag the document removes is not listed.
    pub fn teleporters(&self) -> Vec<Teleporter> {
        let channels = self
            .resolved(&self.doc)
            .map(|l| links::effective(&self.teleporters, &l))
            .unwrap_or_default();
        self.teleporters
            .iter()
            .filter(|t| !self.removed(BlockKind::NetgameFlags, t.index))
            .map(|t| Teleporter {
                channel: channels.get(&t.index).copied().unwrap_or(t.channel),
                ..*t
            })
            .collect()
    }

    /// The teleporter flags this session added (kit rows), with the channel
    /// the document gives each. A flag of another type is not listed.
    pub fn added_teleporters(&self) -> Vec<AddedTeleporter> {
        scene::project(&self.doc, &self.limits, &self.palette, self.budget)
            .map(|scene| {
                scene
                    .markers
                    .iter()
                    .filter_map(|m| {
                        Some(AddedTeleporter {
                            id: m.id,
                            position: m.frame.position,
                            sender: flag_sender(m.kind)?,
                            channel: m.identifier,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every teleporter flag the Links tool can join, with its channel now.
    fn link_flags(&self) -> Vec<links::Flag> {
        let own = self.teleporters().into_iter().map(|t| links::Flag {
            thing: Linkable::Teleporter(t.index),
            sender: t.sender,
            channel: t.channel,
        });
        let added = self.added_teleporters().into_iter().map(|t| links::Flag {
            thing: Linkable::Flag(t.id),
            sender: t.sender,
            channel: t.channel,
        });
        own.chain(added).collect()
    }

    fn removed(&self, block: BlockKind, index: u32) -> bool {
        self.own.get(&(block, index)).is_some_and(|o| o.removed)
    }

    /// The active links naming `thing`, oldest first.
    pub fn links_of(&self, thing: Linkable) -> Vec<ActiveLink> {
        self.links_naming(thing.endpoint())
    }

    /// The active links naming the entry `end` names, by identity.
    fn links_naming(&self, end: Endpoint) -> Vec<ActiveLink> {
        let end = end.identity();
        self.resolved(&self.doc)
            .map(|l| l.active)
            .unwrap_or_default()
            .into_iter()
            .filter(|a| a.link.endpoints().iter().any(|e| e.identity() == end))
            .collect()
    }

    /// Device links reach the game only when the map is materialised again:
    /// the engine entry that sets a live device group is unproven. Those
    /// the running map was rebuilt with are not pending.
    ///
    /// A block-out piece the loaded map has no definition for is pending
    /// too: it has no object until the map is rebuilt.
    pub fn pending_rebuild(&self) -> usize {
        self.unbaked_device_links() + self.pending_pieces()
    }

    fn resolved(&self, doc: &ForgeDoc) -> Result<Links, String> {
        doc.links(&self.limits.base_counts).map_err(reason)
    }

    /// Join two things with one link op. Teleporters take a shared channel;
    /// two machines join one device group.
    pub fn link(
        &mut self,
        world: &mut impl World,
        tick: u32,
        a: Linkable,
        b: Linkable,
    ) -> Result<OpId, String> {
        let current = self.resolved(&self.doc)?;
        let flags = self.link_flags();
        let link = links::link(a, b, &flags, &self.objects, &current)?;
        let ops = self.ops(vec![Edit::Forge(Forge::Link(link))])?;
        let id = ops[0].id;
        self.edit(world, tick, ops, None)?;
        Ok(id)
    }

    /// End the link op `link` made. A teleporter returns to the map's channel.
    pub fn unlink(&mut self, world: &mut impl World, tick: u32, link: OpId) -> Result<(), String> {
        let ops = self.ops(vec![Edit::Forge(Forge::Unlink { link })])?;
        self.edit(world, tick, ops, None)
    }
    pub fn bind_spawn(&mut self, staged: u32, actual: u32) {
        for object in &mut self.objects {
            if object.handle == staged {
                object.handle = actual;
            }
        }
    }

    pub fn place(
        &mut self,
        world: &mut impl World,
        tick: u32,
        item_index: usize,
        frame: Frame,
    ) -> Result<OpId, String> {
        let item = self
            .palette
            .get(item_index)
            .ok_or("Choose a tag from the map palette.")?;
        if let Some(budget) = self.budget_for(item.block)
            && budget.left == 0
        {
            return Err(budget.full());
        }
        let fields = vec![
            FieldWrite {
                field: "palette index".into(),
                value: Value::Tag(Some(item.tag.clone())),
            },
            vector("position", frame.position)?,
            vector("rotation", frame.rotation)?,
        ];
        let ops = self.ops(vec![Edit::Placement(Placement::Add {
            block: item.block,
            like: None,
            fields,
        })])?;
        let id = ops[0].id;
        self.edit(world, tick, ops, None)?;
        Ok(id)
    }

    /// Duplicate an object (docs/extensions/forge/forge-map-variants-ui.md, "The
    /// Properties page"): one `Placement::Add` with the source's fields —
    /// the palette tag it places, at `frame` — and the copy's op id. The
    /// fields a placement cannot carry yet (its flags and scale) wait for
    /// their rows. A kind the kit adds (a spawner, a starting point, a goal,
    /// a teleporter) is copied in a kit session and refused by its sentence
    /// in any other, and a full block by the budget's.
    pub fn duplicate(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        frame: Frame,
    ) -> Result<OpId, String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        if thing.kind == ThingKind::Piece {
            return self.duplicate_piece(world, tick, thing.id, frame);
        }
        if thing.kind != ThingKind::Object && self.has_kit() {
            return self.duplicate_kit(world, tick, &thing, frame);
        }
        if thing.kind != ThingKind::Object {
            let article = if thing.kind == ThingKind::ItemSpawner {
                "an"
            } else {
                "a"
            };
            return Err(format!(
                "Duplicating {article} {} needs a kit session.",
                thing.kind.name()
            ));
        }
        if let Some(budget) = self.budget_for(thing.block)
            && budget.left == 0
        {
            return Err(budget.full());
        }
        let tag = thing
            .fields
            .iter()
            .find(|(name, _)| *name == "palette index")
            .and_then(|(_, value)| match value {
                Value::Tag(Some(tag)) => Some(tag.clone()),
                _ => None,
            })
            .ok_or("This object names no palette tag.")?;
        let fields = vec![
            FieldWrite {
                field: "palette index".into(),
                value: Value::Tag(Some(tag)),
            },
            vector("position", frame.position)?,
            vector("rotation", frame.rotation)?,
        ];
        let ops = self.ops(vec![Edit::Placement(Placement::Add {
            block: thing.block,
            like: None,
            fields,
        })])?;
        let new = ops[0].id;
        self.edit(world, tick, ops, None)?;
        Ok(new)
    }

    pub fn move_object(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: OpId,
        frame: Frame,
    ) -> Result<(), String> {
        if self.group_of(Endpoint::Added(id)).is_some() {
            return self.move_thing(world, tick, Endpoint::Added(id), frame);
        }
        self.restore(world)?;
        let (object, index) = self.target(id)?;
        let mut edits = vec![];
        for (name, old, new) in [
            ("position", object.frame.position, frame.position),
            ("rotation", object.frame.rotation, frame.rotation),
        ] {
            if old.map(f32::to_bits) != new.map(f32::to_bits) {
                edits.push(Edit::Placement(Placement::Set {
                    block: object.item.block,
                    index,
                    write: vector(name, new)?,
                }));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let ops = self.ops(edits)?;
        self.edit(world, tick, ops, None)
    }

    pub fn delete(&mut self, world: &mut impl World, tick: u32, id: OpId) -> Result<(), String> {
        self.restore(world)?;
        let (object, index) = self.target(id)?;
        // A linked entry cannot be removed, so its links end in the same
        // undo step.
        let mut edits: Vec<_> = self
            .links_of(Linkable::Object(id))
            .into_iter()
            .map(|a| Edit::Forge(Forge::Unlink { link: a.id }))
            .collect();
        edits.extend(self.leave_group(Endpoint::Added(id)));
        edits.extend(self.leave_label(Endpoint::Added(id)));
        edits.push(Edit::Placement(Placement::Remove {
            block: object.item.block,
            index,
        }));
        let ops = self.ops(edits)?;
        self.edit(world, tick, ops, None)
    }

    /// Move and turn a thing, own or added, to where a drop leaves it: one
    /// `EntryOp::Set` for its position and one for its rotation or facing,
    /// each only when it changes, in one undo step. An own entry is named by
    /// its print, which the session checks against the row it kept. A thing
    /// in a group takes the group with it: each member's sets are in the
    /// same step ([`Session::group_frames`]).
    pub fn move_thing(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        frame: Frame,
    ) -> Result<(), String> {
        self.restore(world)?;
        let frames = self.group_frames(id, frame)?;
        let mut edits = vec![];
        for (member, frame) in frames {
            let thing = self.thing(member).ok_or(NO_THING)?;
            for write in things::frame_writes(thing.block, frame)? {
                if field(&thing, &write.field) != Some(&write.value) {
                    edits.push(Edit::Entry(EntryOp::Set {
                        target: thing.id,
                        write,
                    }));
                }
            }
        }
        if edits.is_empty() {
            // A drop where the hold left it: the world may still be there.
            self.held = None;
            return self.settle(world);
        }
        let ops = self.ops(edits)?;
        self.edit(world, tick, ops, None)?;
        self.held = None;
        Ok(())
    }

    /// Carry a thing while it is held: the world moves it, and the document
    /// and the log do not change until the drop ([`Self::move_thing`]). A
    /// hold moves at most once a tick; a second move in the same tick is
    /// dropped. A thing in a group carries the group.
    pub fn hold(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        frame: Frame,
    ) -> Result<(), String> {
        if self.held == Some((id.identity(), tick)) {
            return Ok(());
        }
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        for (member, frame) in self.group_frames(id, frame)? {
            let member = self.thing(member).ok_or(NO_THING)?;
            self.carry(world, &member, frame)?;
        }
        self.held = Some((thing.id.identity(), tick));
        Ok(())
    }

    /// Move one thing in the world, and not in the document.
    fn carry(&mut self, world: &mut impl World, thing: &Thing, frame: Frame) -> Result<(), String> {
        match thing.id {
            Endpoint::Added(_) if crate::kit::is_block(thing.block) => {
                scene::in_bounds(&self.limits, frame)?;
                things::frame_writes(thing.block, frame)?;
            }
            Endpoint::Added(_) if thing.kind == ThingKind::Piece => {
                // A piece's body is fixed where its object was made: it
                // is made again at the drop (`crate::piece::drop`).
                scene::in_bounds(&self.limits, frame)?;
                things::frame_writes(thing.block, frame)?;
            }
            Endpoint::Added(op) => {
                scene::in_bounds(&self.limits, frame)?;
                things::frame_writes(thing.block, frame)?;
                let object = self
                    .objects
                    .iter_mut()
                    .find(|o| o.id == op)
                    .ok_or(NO_THING)?;
                if object.frame != frame {
                    world.move_object(object.handle, frame)?;
                    object.frame = frame;
                }
            }
            Endpoint::Base { block, index, .. } => {
                scene::in_bounds(&self.limits, frame)?;
                let row = self.base.row(block, index)?;
                let have = self.own_live.get(&(block, index)).cloned().unwrap_or(Own {
                    fields: row.fields.clone(),
                    removed: false,
                });
                let fields = things::with_frame(block, &have.fields, frame)?;
                if fields != have.fields {
                    world.base_move(block, index, frame)?;
                    if fields == row.fields {
                        self.own_live.remove(&(block, index));
                    } else {
                        self.own_live.insert(
                            (block, index),
                            Own {
                                fields,
                                removed: false,
                            },
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// Set a property of a thing ([`props`]): one `EntryOp::Set` of the
    /// field it writes. A name the table does not have, or one the thing's
    /// kind does not show, is refused.
    pub fn set_field(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        name: &str,
        value: Value,
    ) -> Result<(), String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        let prop = props::prop(name)
            .filter(|p| p.read(&thing).is_some())
            .ok_or_else(|| format!("This {} has no {name}.", thing.kind.name()))?;
        if prop.read(&thing) == Some(&value) {
            return Ok(());
        }
        let op = prop
            .op(&thing, value)
            .ok_or_else(|| format!("This {} has no {name}.", thing.kind.name()))?;
        let ops = self.ops(vec![Edit::Entry(op)])?;
        self.edit(world, tick, ops, None)
    }

    /// Give an item spawner the game types `set` ([`props::games_ops`]):
    /// one `EntryOp::Set` of each slot that changes, in one undo step. A
    /// set it already has writes nothing.
    pub fn set_games(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        set: forge_doc::games::GameSet,
    ) -> Result<(), String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        let edits: Vec<_> = props::games_ops(&thing, set)?
            .into_iter()
            .map(Edit::Entry)
            .collect();
        if edits.is_empty() {
            return Ok(());
        }
        let ops = self.ops(edits)?;
        self.edit(world, tick, ops, None)
    }

    /// An item spawner's team, by the document's `Property` ops
    /// ([`forge_doc::teams`]); none when it has none.
    pub fn team(&self, id: Endpoint) -> Option<u8> {
        forge_doc::teams(&self.doc.ops).get(&id.identity()).copied()
    }

    /// Give an item spawner a team, or none: one `EntryOp::Property`, which
    /// writes nothing to the world. A thing that is no spawner is refused
    /// by the sentence of the property's rule.
    pub fn set_team(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        team: Option<u8>,
    ) -> Result<(), String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        if thing.kind != ThingKind::ItemSpawner {
            return Err(format!("This {} has no team.", thing.kind.name()));
        }
        if self.team(thing.id) == team {
            return Ok(());
        }
        let ops = self.ops(vec![Edit::Entry(EntryOp::Property {
            target: thing.id,
            property: forge_doc::Property::Team(team),
        })])?;
        self.edit(world, tick, ops, None)
    }

    /// An item spawner's spare clips, by the document's `Property` ops
    /// ([`forge_doc::spare_clips`]); none when it gives its weapon's own
    /// reserve.
    pub fn spare_clips(&self, id: Endpoint) -> Option<u8> {
        forge_doc::spare_clips(&self.doc.ops)
            .get(&id.identity())
            .copied()
    }

    /// Give an item spawner spare clips, or none: one `EntryOp::Property`,
    /// which the world follows with [`World::spare_clips`] on the entry's
    /// row (docs/extensions/forge/notes/2026-11-27-forge-spawner-rows.md). A thing
    /// that is no spawner is refused by the sentence of the property's rule.
    pub fn set_spare_clips(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        clips: Option<u8>,
    ) -> Result<(), String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        if thing.kind != ThingKind::ItemSpawner {
            return Err(format!("This {} has no spare clips.", thing.kind.name()));
        }
        if self.spare_clips(thing.id) == clips {
            return Ok(());
        }
        let ops = self.ops(vec![Edit::Entry(EntryOp::Property {
            target: thing.id,
            property: forge_doc::Property::SpareClips(clips),
        })])?;
        self.edit(world, tick, ops, None)
    }

    /// Whether an item spawner places its item at a round's start, by the
    /// document's `Property` ops ([`forge_doc::held_at_start`]).
    pub fn place_at_start(&self, id: Endpoint) -> bool {
        !forge_doc::held_at_start(&self.doc.ops).contains(&id.identity())
    }

    /// Place an item spawner's item at a round's start, or hold it back:
    /// one `EntryOp::Property`, which the world follows with
    /// [`World::place_at_start`] on the entry's row. It takes effect at the
    /// next round's start. A thing that is no spawner is refused.
    pub fn set_place_at_start(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        on: bool,
    ) -> Result<(), String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        if thing.kind != ThingKind::ItemSpawner {
            return Err(format!("This {} has no place at start.", thing.kind.name()));
        }
        if self.place_at_start(thing.id) == on {
            return Ok(());
        }
        let ops = self.ops(vec![Edit::Entry(EntryOp::Property {
            target: thing.id,
            property: forge_doc::Property::PlaceAtStart((!on).then_some(false)),
        })])?;
        self.edit(world, tick, ops, None)
    }

    /// A property's values by the row the world has each entry of `block`
    /// at: an own entry at its base index, one the kit added at its kit row.
    /// A removed entry has none.
    fn by_row<T>(
        &self,
        block: BlockKind,
        values: BTreeMap<Endpoint, T>,
        own: &OwnMap,
    ) -> BTreeMap<u32, T> {
        let first = self.limits.base_counts.get(&block).copied().unwrap_or(0);
        let added = self
            .kit
            .as_ref()
            .and_then(|kit| kit.live.get(&block))
            .map_or(&[][..], Vec::as_slice);
        values
            .into_iter()
            .filter_map(|(end, value)| {
                let row = match end {
                    Endpoint::Base { block: b, index, .. } if b == block => {
                        if own.get(&(block, index)).is_some_and(|o| o.removed) {
                            return None;
                        }
                        index
                    }
                    Endpoint::Base { .. } => return None,
                    Endpoint::Added(id) => first + added.iter().position(|r| r.id == id)? as u32,
                };
                Some((row, value))
            })
            .collect()
    }

    /// Bring the world's spare clips, its starting points' weights, then its
    /// held-back spawners to what `doc` gives: one call for each row that changes. A refused call
    /// puts back the rows already written.
    fn reconcile_properties(
        &mut self,
        world: &mut impl World,
        doc: &ForgeDoc,
        own: &OwnMap,
    ) -> Result<(), String> {
        let clips = self.by_row(BlockKind::NetgameEquipment, forge_doc::spare_clips(&doc.ops), own);
        let weights = self.by_row(
            BlockKind::StartingLocations,
            forge_doc::spawn_weights(&doc.ops),
            own,
        );
        let held = self.by_row(
            BlockKind::NetgameEquipment,
            forge_doc::held_at_start(&doc.ops)
                .into_iter()
                .map(|end| (end, true))
                .collect(),
            own,
        );
        let done_clips = reconcile_rows(&self.clips_live, &clips, |row, v| {
            world.spare_clips(row, v)
        })?;
        let done_weights = match reconcile_rows(&self.weights_live, &weights, |row, v| {
            world.spawn_weight(row, v)
        }) {
            Ok(done) => done,
            Err(error) => {
                for &(row, was) in done_clips.iter().rev() {
                    let _ = world.spare_clips(row, was);
                }
                return Err(error);
            }
        };
        if let Err(error) = reconcile_rows(&self.held_live, &held, |row, v| {
            world.place_at_start(row, v.is_some())
        }) {
            for &(row, was) in done_weights.iter().rev() {
                let _ = world.spawn_weight(row, was);
            }
            for &(row, was) in done_clips.iter().rev() {
                let _ = world.spare_clips(row, was);
            }
            return Err(error);
        }
        self.held_live = held;
        self.clips_live = clips;
        self.weights_live = weights;
        Ok(())
    }

    /// A starting point's weight, by the document's `Property` ops
    /// ([`forge_doc::spawn_weights`]); none for Normal.
    pub fn spawn_weight(&self, id: Endpoint) -> Option<forge_doc::SpawnWeight> {
        forge_doc::spawn_weights(&self.doc.ops)
            .get(&id.identity())
            .copied()
    }

    /// Give a starting point a weight, or Normal: one `EntryOp::Property`,
    /// which the world follows with [`World::spawn_weight`] on the
    /// location's row. A thing that is no starting point is refused.
    pub fn set_spawn_weight(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        weight: Option<forge_doc::SpawnWeight>,
    ) -> Result<(), String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        if thing.kind != ThingKind::StartingPoint {
            return Err(format!("This {} has no weight.", thing.kind.name()));
        }
        if self.spawn_weight(thing.id) == weight {
            return Ok(());
        }
        let ops = self.ops(vec![Edit::Entry(EntryOp::Property {
            target: thing.id,
            property: forge_doc::Property::Weight(weight),
        })])?;
        self.edit(world, tick, ops, None)
    }

    /// Active areas keyed by the flag identity used in this session.
    pub fn areas(&self) -> Result<BTreeMap<Endpoint, Area>, String> {
        self.doc
            .area_targets(&self.limits.base_counts)
            .map_err(reason)
    }

    /// Set or clear a flag's area in one edit and one undo step.
    pub fn set_area(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        area: Option<MarkerArea>,
    ) -> Result<(), String> {
        let target = self.thing(id).ok_or(NO_THING)?.id;
        let area = area
            .as_ref()
            .map(Area::try_from)
            .transpose()
            .map_err(reason)?;
        let ops = self.ops(vec![Edit::Entry(EntryOp::Area { target, area })])?;
        self.edit(world, tick, ops, None)
    }

    /// The netgame flags a `Show` op has set, by identity
    /// ([`forge_doc::ForgeDoc::show_targets`]).
    pub fn shows(&self) -> Result<BTreeMap<Endpoint, bool>, String> {
        self.doc
            .show_targets(&self.limits.base_counts)
            .map_err(reason)
    }

    /// Whether the flag `id`'s play form shows in a match: the last `Show`
    /// op on it, else the default of who added it (a flag the document
    /// added is shown, a flag of the base map is not). False for a thing
    /// that is no netgame flag.
    pub fn shown(&self, id: Endpoint) -> bool {
        let id = id.identity();
        let flag = match id {
            Endpoint::Base { block, .. } => block == BlockKind::NetgameFlags,
            Endpoint::Added(_) => self
                .thing(id)
                .is_some_and(|t| t.block == BlockKind::NetgameFlags),
        };
        flag && self
            .shows()
            .ok()
            .and_then(|shows| shows.get(&id).copied())
            .unwrap_or(matches!(id, Endpoint::Added(_)))
    }

    /// Show a netgame flag's play form in a match, or hide it: one
    /// `EntryOp::Show`, which writes nothing to the world and is one undo
    /// step. A thing that is no flag is refused by sentence; so is no
    /// change, which writes nothing.
    pub fn set_shown(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
        on: bool,
    ) -> Result<(), String> {
        let thing = self.thing(id).ok_or(NO_THING)?;
        let op = props::show_op(&thing, on).ok_or_else(|| {
            format!("This {} has no play form to show.", thing.kind.name())
        })?;
        if self.shown(thing.id) == on {
            return Ok(());
        }
        let ops = self.ops(vec![Edit::Entry(op)])?;
        self.edit(world, tick, ops, None)
    }

    /// Remove a thing, own or added. A linked entry cannot be removed, so
    /// its links end in the same undo step; so does its place in a group. In the world an own entry's row
    /// is made inert, and an undo writes the kept row back.
    pub fn remove(
        &mut self,
        world: &mut impl World,
        tick: u32,
        id: Endpoint,
    ) -> Result<(), String> {
        self.restore(world)?;
        let thing = self.thing(id).ok_or(NO_THING)?;
        let mut edits: Vec<_> = self
            .links_naming(thing.id)
            .into_iter()
            .map(|a| Edit::Forge(Forge::Unlink { link: a.id }))
            .collect();
        edits.extend(self.leave_group(thing.id));
        edits.extend(self.leave_label(thing.id));
        edits.push(Edit::Entry(EntryOp::Remove { target: thing.id }));
        let ops = self.ops(edits)?;
        self.edit(world, tick, ops, None)
    }

    /// Restore original: drop the effect of every entry op on an own entry,
    /// removed or changed, so it is as the map has it. Its links and label
    /// stay.
    pub fn reset(&mut self, world: &mut impl World, tick: u32, id: Endpoint) -> Result<(), String> {
        self.restore(world)?;
        let Endpoint::Base { block, index, .. } = id.identity() else {
            return Err("Only the map's own things can be restored.".into());
        };
        let row = self.base.row(block, index)?;
        if !self.own.contains_key(&(block, index))
            && !self.areas()?.contains_key(&id.identity())
            && !self.shows()?.contains_key(&id.identity())
        {
            return Err("This is already as the map has it.".into());
        }
        let target = Endpoint::Base {
            block,
            index,
            print: Some(row.print),
        };
        let ops = self.ops(vec![Edit::Entry(EntryOp::Reset { target })])?;
        self.edit(world, tick, ops, None)
    }

    /// Put a held thing back where the document has it.
    pub fn release(&mut self, world: &mut impl World) -> Result<(), String> {
        self.held = None;
        self.settle(world)
    }

    /// Bring the world back to the document.
    fn settle(&mut self, world: &mut impl World) -> Result<(), String> {
        let doc = self.doc.clone();
        self.update_world(world, &doc, false)
    }

    /// One host-stamped portable op. Local input uses the same admission and
    /// projection as the game API. For a Set, was is the typed old value digest.
    pub fn propose(
        &mut self,
        world: &mut impl World,
        tick: u32,
        op: Op,
        was: Option<Sha256>,
    ) -> Result<Entry, String> {
        if self.shared.is_some() {
            return Err(SHARED_PROPOSE.into());
        }
        if op.edit == Edit::Undo {
            if self.doc.ops.last().map(|op| op.id) != Some(op.id) {
                return Err("Undo must name the last active edit.".into());
            }
            if was.is_some() {
                return Err("Undo does not accept a field precondition.".into());
            }
            self.retract(world, tick, 1)?;
            if let Some(group) = self.undo.last_mut() {
                *group -= 1;
                if *group == 0 {
                    self.undo.pop();
                }
            }
        } else {
            self.edit(world, tick, vec![op], was)?;
        }
        Ok(self
            .log
            .last()
            .expect("accepted op has a log entry")
            .clone())
    }

    /// Admit every op together and retain the whole batch as one undo step.
    pub fn propose_batch(
        &mut self,
        world: &mut impl World,
        tick: u32,
        ops: Vec<Op>,
    ) -> Result<(), String> {
        if self.shared.is_some() {
            return Err("Batch proposals require a local Forge session.".into());
        }
        if ops.is_empty() || ops.iter().any(|op| op.edit == Edit::Undo) {
            return Err("A proposal batch requires one or more forward edits.".into());
        }
        self.edit(world, tick, ops, None)
    }

    pub fn undo(&mut self, world: &mut impl World, tick: u32) -> Result<(), String> {
        if self.shared.is_some() {
            return self.undo_shared();
        }
        let count = self.undo.last().copied().unwrap_or(1);
        self.retract(world, tick, count)?;
        self.undo.pop();
        Ok(())
    }

    fn retract(&mut self, world: &mut impl World, tick: u32, count: usize) -> Result<(), String> {
        let start = self
            .doc
            .ops
            .len()
            .checked_sub(count)
            .ok_or("There is nothing to undo.")?;
        let group = self.doc.ops[start..].to_vec();
        let inverse: Result<Vec<_>, _> = group
            .iter()
            .rev()
            .map(|op| forge_doc::inverse(op, &Before::capture(&self.doc)))
            .collect();
        self.apply(world, tick, &inverse.map_err(reason)?, None, true)?;
        self.redo.push(group);
        Ok(())
    }

    pub fn redo(&mut self, world: &mut impl World, tick: u32) -> Result<(), String> {
        if self.shared.is_some() {
            return Err(SHARED_REDO.into());
        }
        let ops = self.redo.last().ok_or("There is nothing to redo.")?.clone();
        self.apply(world, tick, &ops, None, true)?;
        self.undo.push(ops.len());
        self.redo.pop();
        Ok(())
    }

    fn edit(
        &mut self,
        world: &mut impl World,
        tick: u32,
        ops: Vec<Op>,
        was: Option<Sha256>,
    ) -> Result<(), String> {
        for op in &ops {
            if self.log.iter().any(|entry| entry.op.id == op.id)
                || self.doc.ops.iter().any(|seen| seen.id == op.id)
                || self.redo.iter().flatten().any(|seen| seen.id == op.id)
            {
                return Err(forge_doc::Refusal::DuplicateOp(op.id).to_string());
            }
        }
        self.apply(world, tick, &ops, was, false)?;
        self.last_id = ops
            .iter()
            .map(|op| op.id.0)
            .max()
            .unwrap_or(0)
            .max(self.last_id);
        if self.shared.is_none() {
            self.undo.push(ops.len());
            self.redo.clear();
        }
        Ok(())
    }

    fn apply(
        &mut self,
        world: &mut impl World,
        tick: u32,
        ops: &[Op],
        was: Option<Sha256>,
        respawn: bool,
    ) -> Result<(), String> {
        if self.shared.is_some() {
            return self.queue(ops, was);
        }
        let max_entries = self.limits.max_log_entries.min(forge_doc::MAX_LOG_ENTRIES);
        if self.log.len() + ops.len() > max_entries {
            return Err("Forge edit log is full.".into());
        }
        self.restore(world)?;
        let mut head = self.head;
        let mut bytes = self.log_bytes;
        let mut entries = Vec::with_capacity(ops.len());
        for op in ops {
            let holds = if was.is_some() { self.holds(op)? } else { None };
            let proposal = Proposal {
                author: self.author.clone(),
                base_seq: head.seq,
                op: op.clone(),
                was,
            };
            let entry = head
                .stamp(tick, proposal, holds, &self.limits)
                .map_err(reason)?;
            let canonical = entry.canonical_json().map_err(reason)?;
            bytes += canonical.len();
            if bytes > forge_doc::MAX_LOG_BYTES {
                return Err("Forge edit log byte limit reached.".into());
            }
            head = LogHead {
                seq: entry.seq,
                tick,
                hash: Sha256::of(canonical.as_bytes()),
            };
            entries.push(entry);
        }
        let (doc, head) =
            forge_doc::fold_from(&self.doc, self.head, &entries, &self.limits).map_err(reason)?;
        self.check_drops(&doc)?;
        let zones = self.zones_before();
        self.update_world(world, &doc, respawn)?;
        self.log.extend(entries);
        self.doc = doc;
        self.head = head;
        self.log_bytes = bytes;
        self.follow_drops(zones);
        Ok(())
    }

    /// The digest of the value the target of a set holds now, for `was`.
    fn holds(&self, op: &Op) -> Result<Option<Sha256>, String> {
        let value = match &op.edit {
            Edit::Placement(Placement::Set {
                block,
                index,
                write,
            }) => {
                let scene = scene::project(&self.doc, &self.limits, &self.palette, self.budget)?;
                let Some(object) = scene
                    .objects
                    .iter()
                    .find(|o| o.item.block == *block && scene.index.get(&o.id) == Some(index))
                else {
                    return Ok(None);
                };
                let Some((_, value)) = added_fields(object)
                    .into_iter()
                    .find(|(name, _)| *name == write.field)
                else {
                    return Ok(None);
                };
                value
            }
            Edit::Entry(EntryOp::Set { target, write }) => {
                let Some(thing) = self.thing(*target) else {
                    return Ok(None);
                };
                let Some(value) = field(&thing, &write.field) else {
                    return Ok(None);
                };
                value.clone()
            }
            _ => return Ok(None),
        };
        value.digest().map(Some).map_err(reason)
    }

    /// An added object and the index its block has it at. Its frame is
    /// the one the world holds when it has an object, else the document's:
    /// a pending piece has none.
    fn target(&self, id: OpId) -> Result<(scene::Object, u32), String> {
        let scene = scene::project(&self.doc, &self.limits, &self.palette, self.budget)?;
        let index = *scene.index.get(&id).ok_or("Aim at a Forge object.")?;
        let mut object = scene
            .objects
            .into_iter()
            .find(|o| o.id == id)
            .ok_or("Aim at a Forge object.")?;
        if let Some(live) = self.objects.iter().find(|o| o.id == id) {
            object.frame = live.frame;
        }
        Ok((object, index))
    }

    fn ops(&self, edits: Vec<Edit>) -> Result<Vec<Op>, String> {
        if self.shared.is_some() {
            return self.lane_ops(edits);
        }
        edits
            .into_iter()
            .enumerate()
            .map(|(i, edit)| {
                let id = self
                    .last_id
                    .checked_add(i as u32 + 1)
                    .ok_or("Forge operation IDs exhausted.")?;
                Ok(Op { id: OpId(id), edit })
            })
            .collect()
    }

    pub(crate) fn update_world(
        &mut self,
        world: &mut impl World,
        doc: &ForgeDoc,
        respawn: bool,
    ) -> Result<(), String> {
        let scene = scene::project(doc, &self.limits, &self.palette, self.budget)?;
        let kit_want = self.kit_want(&scene)?;
        let mut desired = scene.objects;
        desired.retain(|o| {
            !(self.disabled_barriers.contains(&o.id)
                && o.piece.as_ref().is_some_and(forge_shapes::PieceDef::is_barrier))
        });
        let own = things::desired(doc, &self.limits.base_counts, &self.base)?;
        // A removed flag's row is inert: no channel is written to it.
        let channels: Vec<_> = self
            .channel_changes(doc)?
            .into_iter()
            .filter(|&(flag, ..)| {
                !own.get(&(BlockKind::NetgameFlags, flag))
                    .is_some_and(|o| o.removed)
            })
            .collect();
        self.restore(world)?;
        let before: Vec<_> = self.objects.iter().map(scene::Object::from).collect();
        let own_before = self.own_live.clone();
        let kit_before = self.kit.as_ref().map(|kit| kit.live.clone());
        let mut result = scene::reconcile(world, &mut self.objects, &desired, respawn);
        if result.is_ok() {
            result = things::reconcile(world, &mut self.own_live, &own, &self.base);
        }
        if result.is_ok()
            && let (Some(kit), Some(want)) = (&mut self.kit, &kit_want)
        {
            result = entries::reconcile(world, &mut kit.live, want, &self.limits.base_counts);
        }
        if result.is_ok() {
            for (i, &(flag, new, _)) in channels.iter().enumerate() {
                if let Err(error) = world.channel(flag, new) {
                    // Put back the channels already written.
                    for &(flag, _, old) in channels[..i].iter().rev() {
                        let _ = world.channel(flag, old);
                    }
                    result = Err(error);
                    break;
                }
            }
        }
        if result.is_ok() {
            result = self.reconcile_properties(world, doc, &own);
        }
        if let Err(error) = result {
            let objects_repair = scene::reconcile(world, &mut self.objects, &before, true);
            let own_repair = things::reconcile(world, &mut self.own_live, &own_before, &self.base);
            let kit_repair = match (&mut self.kit, &kit_before) {
                (Some(kit), Some(before)) => {
                    entries::reconcile(world, &mut kit.live, before, &self.limits.base_counts)
                }
                _ => Ok(()),
            };
            if objects_repair.is_ok() && own_repair.is_ok() && kit_repair.is_ok() {
                return Err(error);
            }
            let mut message = error;
            if let Err(repair_error) = objects_repair {
                self.repair = Some(before);
                message += &format!(" Restoring the previous objects also failed: {repair_error}.");
            }
            if let Err(repair_error) = own_repair {
                self.own_repair = Some(own_before);
                message +=
                    &format!(" Restoring the map's own entries also failed: {repair_error}.");
            }
            if let Err(repair_error) = kit_repair {
                if let Some(kit) = &mut self.kit {
                    kit.repair = kit_before;
                }
                message += &format!(" Restoring the kit's entries also failed: {repair_error}.");
            }
            return Err(message + " Retry to restore them.");
        }
        self.own = own;
        Ok(())
    }

    /// Teleporter channels that differ between the current document and
    /// `doc`, as (flag, new, old).
    fn channel_changes(&self, doc: &ForgeDoc) -> Result<Vec<(u32, i16, i16)>, String> {
        let next = self.resolved(doc)?;
        links::check_roles(&self.teleporters, &next)?;
        self.check_added_roles(doc, &next)?;
        let old = links::effective(&self.teleporters, &self.resolved(&self.doc)?);
        let new = links::effective(&self.teleporters, &next);
        Ok(new
            .into_iter()
            .filter_map(|(flag, channel)| {
                let was = old.get(&flag).copied().unwrap_or(channel);
                (was != channel).then_some((flag, channel, was))
            })
            .collect())
    }

    /// Refuse a link that names a flag this session added of the wrong
    /// type: a sender is type 7, a receiver type 8.
    fn check_added_roles(&self, doc: &ForgeDoc, links: &Links) -> Result<(), String> {
        let ends = |link: &Link| match *link {
            Link::Teleporter {
                sender, receiver, ..
            } => [(sender, true), (receiver, false)].map(Some),
            Link::Device { .. } => [None, None],
        };
        let wants = links
            .active
            .iter()
            .flat_map(|a| ends(&a.link))
            .flatten()
            .filter_map(|(end, sender)| match end {
                Endpoint::Added(id) => Some((id, sender)),
                Endpoint::Base { .. } => None,
            })
            .collect::<Vec<_>>();
        if wants.is_empty() {
            return Ok(());
        }
        let scene = scene::project(doc, &self.limits, &self.palette, self.budget)?;
        for (id, sender) in wants {
            let kind = scene.markers.iter().find(|m| m.id == id).map(|m| m.kind);
            if kind.and_then(flag_sender) != Some(sender) {
                let role = if sender { "sender" } else { "receiver" };
                return Err(format!("A flag the session added is not a teleporter {role}."));
            }
        }
        Ok(())
    }

    fn restore(&mut self, world: &mut impl World) -> Result<(), String> {
        if let Some(repair) = &self.repair {
            scene::reconcile(world, &mut self.objects, repair, true)
                .map_err(|e| format!("Restoring objects after an interrupted load: {e}"))?;
            self.repair = None;
        }
        if let Some(repair) = &self.own_repair {
            things::reconcile(world, &mut self.own_live, repair, &self.base).map_err(|e| {
                format!("Restoring the map's own entries after an interrupted edit: {e}")
            })?;
            self.own_repair = None;
        }
        if let Some(kit) = &mut self.kit
            && let Some(repair) = &kit.repair
        {
            let repair = repair.clone();
            entries::reconcile(world, &mut kit.live, &repair, &self.limits.base_counts)
                .map_err(|e| format!("Restoring the kit's entries after an interrupted edit: {e}"))?;
            kit.repair = None;
        }
        Ok(())
    }

    /// The document a save writes under `title`: the play form with the
    /// ground recipe and the wave set, and without the session's kit.
    pub fn variant_form(&self, title: &str) -> ForgeDoc {
        let mut doc = self.ground_form().with_waves(self.waves.set.clone());
        doc.title = title.to_owned();
        doc.expect = None;
        forge_doc::play_form(&doc)
    }

    /// Save the session as the map variant `title` in the variant store
    /// and answer the file's stem. A name another variant of the map has
    /// is `NameTaken` unless `replace` is set.
    pub fn save_variant(
        &self,
        data_dir: &Path,
        title: &str,
        replace: bool,
    ) -> Result<String, files::variants::Error> {
        files::variants::save(data_dir, &self.variant_form(title), replace)
    }

    /// Load a variant read from the store (`files::variants::load`) as a
    /// fresh log checkpoint. Verify the whole document and project its
    /// final objects before asking the game to change. The document is in
    /// its play form; it takes the session's kit state, with the kit
    /// recipe if the session's document has it and without if not.
    pub fn load_variant(
        &mut self,
        world: &mut impl World,
        _tick: u32,
        doc: ForgeDoc,
    ) -> Result<(), String> {
        let loaded = if self.doc.recipes.contains(&forge_doc::kit()) {
            forge_doc::session_form(&doc)
        } else {
            forge_doc::play_form(&doc)
        };
        forge_doc::validate(&loaded, &self.limits).map_err(reason)?;
        let (doc, ground) = Self::take_ground(loaded.clone())?;
        let (doc, set) = Self::take_waves(doc);
        if doc.base != self.doc.base
            || doc.builder != self.doc.builder
            || doc.recipes != self.doc.recipes
            || doc.imports != self.doc.imports
            || doc.sources != self.doc.sources
        {
            return Err("The document requires another base map, builder or kit.".into());
        }
        let head = LogHead::genesis(&doc).map_err(reason)?;
        // The expectation was made over the document as saved, with the
        // ground recipe in it.
        if let Some(expect) = loaded.expect {
            let saved = LogHead::genesis(&loaded).map_err(reason)?;
            let actual = forge_doc::MapId::forge(loaded.base.sha256, saved.hash);
            if actual != expect.map_id {
                return Err(format!(
                    "forge_expect_map_id: document expects {}, computed {actual}",
                    expect.map_id
                ));
            }
        }
        let disabled = std::mem::take(&mut self.disabled_barriers);
        if let Err(error) = self.update_world(world, &doc, false) {
            self.disabled_barriers = disabled;
            return Err(error);
        }
        self.held = None;
        self.last_id = doc.ops.iter().map(|op| op.id.0).max().unwrap_or(0);
        self.doc = doc;
        self.head = head;
        self.restart_ground(ground);
        self.restart_waves(set);
        self.restart_nav();
        self.log.clear();
        self.log_bytes = 0;
        self.undo.clear();
        self.redo.clear();
        Ok(())
    }
}

const NO_THING: &str = "Aim at a thing of the map.";

/// Whether a netgame flag type is a teleporter sender (true) or receiver
/// (false); none for any other type.
fn flag_sender(kind: u16) -> Option<bool> {
    match kind {
        forge_doc::TELEPORTER_SENDER => Some(true),
        forge_doc::TELEPORTER_RECEIVER => Some(false),
        _ => None,
    }
}

fn added_flag(marker: &scene::Marker) -> Thing {
    let float = |value| F32::new(value).expect("validated flag transform");
    Thing {
        id: Endpoint::Added(marker.id),
        block: BlockKind::NetgameFlags,
        kind: ThingKind::flag(marker.kind),
        own: false,
        frame: marker.frame,
        fields: vec![
            ("position", Value::Vec3(marker.frame.position.map(float))),
            ("facing", Value::Float(float(marker.frame.rotation[0]))),
            ("type", Value::Int(marker.kind.into())),
            ("team", Value::Int(marker.team.into())),
            ("identifier", Value::Int(marker.identifier.into())),
            ("flags", Value::Int(marker.flags.into())),
        ],
        changed: true,
    }
}

/// An added starting location or item spawner as a thing: the layout's
/// fields, those it has not written as a zeroed row has them.
fn added_entry(entry: &scene::Entry) -> Thing {
    let fields = entries::fields_of(entry.block, &entry.set);
    let values: Vec<Value> = fields.iter().map(|(_, value)| value.clone()).collect();
    Thing {
        id: Endpoint::Added(entry.id),
        block: entry.block,
        kind: ThingKind::of(entry.block, &[]).unwrap_or(ThingKind::Object),
        own: false,
        frame: things::frame_of(entry.block, &values),
        fields,
        changed: true,
    }
}

/// An added object as a thing: its palette entry, position and rotation.
fn added_thing(object: &scene::Object) -> Thing {
    let block = object.item.block;
    Thing {
        id: Endpoint::Added(object.id),
        block,
        kind: if object.piece.is_some() {
            ThingKind::Piece
        } else {
            ThingKind::of(block, &[]).unwrap_or(ThingKind::Object)
        },
        own: false,
        frame: object.frame,
        fields: added_fields(object),
        changed: true,
    }
}

fn added_fields(object: &scene::Object) -> Vec<(&'static str, Value)> {
    let mut out = vec![("palette index", Value::Tag(Some(object.item.tag.clone())))];
    for (name, v) in [
        ("position", object.frame.position),
        ("rotation", object.frame.rotation),
    ] {
        // A document's frame is finite; the validator refuses any other.
        if let Ok(write) = vector(name, v) {
            out.push((name, write.value));
        }
    }
    out
}

/// The value of a thing's field `name`.
fn field<'a>(thing: &'a Thing, name: &str) -> Option<&'a Value> {
    thing
        .fields
        .iter()
        .find(|(field, _)| *field == name)
        .map(|(_, value)| value)
}

fn vector(name: &str, v: [f32; 3]) -> Result<FieldWrite, String> {
    let [x, y, z] = v.map(F32::new);
    Ok(FieldWrite {
        field: name.into(),
        value: Value::Vec3([x.map_err(reason)?, y.map_err(reason)?, z.map_err(reason)?]),
    })
}

fn reason(e: forge_doc::Refusal) -> String {
    e.to_string()
}

/// Bring the rows `live` holds to `want` through `call`, one call for each
/// row that changes. On a refusal the rows already written are put back
/// and the refusal returned; otherwise the rows written, with what each was.
fn reconcile_rows<T: Copy + PartialEq>(
    live: &BTreeMap<u32, T>,
    want: &BTreeMap<u32, T>,
    mut call: impl FnMut(u32, Option<T>) -> Result<(), String>,
) -> Result<Vec<(u32, Option<T>)>, String> {
    let rows: BTreeSet<u32> = live.keys().chain(want.keys()).copied().collect();
    let mut done = Vec::new();
    for row in rows {
        let (was, now) = (live.get(&row).copied(), want.get(&row).copied());
        if was == now {
            continue;
        }
        if let Err(error) = call(row, now) {
            for &(row, was) in done.iter().rev() {
                let _ = call(row, was);
            }
            return Err(error);
        }
        done.push((row, was));
    }
    Ok(done)
}
