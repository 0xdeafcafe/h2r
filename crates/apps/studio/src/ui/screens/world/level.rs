//! The Level pane: what the open level holds, as one tree
//! (docs/apps/studio/design/world.md, "Level pane"). It stands beside
//! the World and the pages of the level's tags.

use std::collections::BTreeSet;

use ::rules::events::{Kind as EventKind, Resolver, Trigger};
use dear_imgui_rs::{Key, MouseButton, Ui};
use forge_doc::VolumeRow;
use scenario_edit::encounters::Target as SquadTarget;
use scenario_edit::layers::LayerId;
use scenario_edit::volumes::VolumeKind;
use scenario_edit::{BlockKind, LabelKind, NameKind, Scenario, Stood, TagRef};
use water_edit::{Halo, LEVEL};

use super::{items, links, parts};
use super::water;
use crate::app::events::{EventsNow, Reading};
#[cfg(feature = "native")]
use crate::app::ground::GroundState;
use crate::app::bsp_areas::AreaAction;
use crate::app::interact::{Payload, Target};
use crate::app::level_structure::Parts;
use crate::app::pools;
use crate::app::shell::Page;
use crate::app::sky_list::{SkyAction, SkyTab};
use crate::app::shortcuts::Command;
use crate::app::standing::{Stage, StandAction};
use crate::app::world_tool::{self, WorldTool};
use crate::app::{Action, App, Doc, EncounterAction, tag_api};
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tool, ToolHit};
use crate::ui::kit::dialog::{Dialog, Foot};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, RowHit, links::Links};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::selection::{self, Bounds, Drag, Follow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{weapon_mark, words};
use crate::ui::kit::{bar, feedback, field};
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::outliner;
use crate::ui::shell::{Cx, Pane, Place, SharedPane};

/// A long group shows this many rows until it is asked for all of them.
const FEW: usize = 100;
/// The rooms and the materials of the structure: enough to say what they
/// are, with the way to the rest under them.
const SOME: usize = 3;

type Entry = (BlockKind, usize);

/// A numbered series keeps its script names on the individual rows.
fn series(name: &str) -> Option<&str> {
    let (base, number) = name.rsplit_once('_')?;
    (!base.is_empty() && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(base)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Fold<'a> {
    Series(&'a str),
    Tag(map::TagId),
    Teleporters,
}

fn placement_fold(scenario: &Scenario, kind: BlockKind, i: usize) -> Option<Fold<'_>> {
    if teleporter_kind(scenario, (kind, i)).is_some() {
        return Some(Fold::Teleporters);
    }
    if let Some(name) = tag_api::placement_name(scenario, kind, i) {
        // Script names can number several variations of the same model.
        return series(name).map(Fold::Series);
    }
    scenario.object_tag(kind, i).filter(|r| !r.is_none()).map(|r| Fold::Tag(r.id))
}

fn fold_id(key: &str, group: Fold<'_>) -> String {
    match group {
        Fold::Series(name) => format!("{key}-series-{name}"),
        Fold::Tag(tag) => format!("{key}-{}", tag.0),
        Fold::Teleporters => format!("{key}-teleporters"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Named {
    Object(Entry),
    Volume(usize),
    Squad(usize),
}

impl Named {
    fn script_rename(self) -> Option<(NameKind, usize)> {
        match self {
            Self::Object(_) => None,
            Self::Volume(index) => Some((NameKind::Volume, index)),
            Self::Squad(index) => Some((NameKind::Squad, index)),
        }
    }

    fn set(self, name: String) -> Action {
        match self {
            Self::Object((block, index)) => Action::NameObject { block, index, name: Some(name) },
            Self::Volume(index) => Action::NameVolume { index, name: Some(name) },
            Self::Squad(index) => Action::Encounter(EncounterAction::Set {
                target: SquadTarget::Squad(index),
                fields: vec![("name".into(), scenario_edit::encounters::Val::Text(name))],
            }),
        }
    }
}

struct RenameOffer {
    named: Named,
    name: String,
    count: Result<usize, String>,
    placement: u64,
    error: Option<String>,
}

#[derive(Clone, Copy)]
enum VolumeUse {
    Kill,
    Structure,
    Event,
    Ordinary,
}

const VOLUME_USES: [(VolumeUse, &str, &str, &str); 4] = [
    (VolumeUse::Kill, "volumes-kill", "Kill volumes", "Volumes that kill on entry"),
    (VolumeUse::Structure, "volumes-structure", "Structure changes", "Volumes that switch between structures"),
    (VolumeUse::Event, "volumes-event", "Event triggers", "Volumes that start events on entry or exit"),
    (VolumeUse::Ordinary, "volumes-ordinary", "Other triggers", "Trigger volumes without a listed use"),
];

fn event_volume_labels(now: &EventsNow) -> BTreeSet<String> {
    if now.reading != Reading::Ready {
        return BTreeSet::new();
    }
    let names = &now.level.names;
    now.list.events.iter().filter_map(|event| {
        let area = match &event.when {
            Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } => area,
            _ => return None,
        };
        let thing = names.find(area)?;
        (thing.kind == EventKind::Area && !names.is_flag(area)).then_some(thing.label)
    }).collect()
}

/// The kinds of thing that are placed, in the tree's order.
const KINDS: [(BlockKind, Icon, &str, &str); 16] = [
    (BlockKind::Scenery, Icon::Scenery, "Scenery", "Things that stand still"),
    (BlockKind::Crates, Icon::Crate, "Crates", "Things that can be pushed over"),
    (BlockKind::Vehicles, Icon::Vehicle, "Vehicles", "Vehicles and turrets"),
    (BlockKind::Weapons, Icon::Weapon, "Weapons", "Weapons lying in the level"),
    (BlockKind::Equipment, Icon::Weapon, "Equipment", "Grenades, ammunition and power-ups"),
    (BlockKind::NetgameEquipment, Icon::Weapon, "Weapons and vehicles", "What a game type puts down, and how often"),
    (BlockKind::StartingLocations, Icon::Players, "Player starts", "Where players come into the game"),
    (BlockKind::StartingEquipment, Icon::Players, "Starting equipment", "What players come in with"),
    (BlockKind::NetgameFlags, Icon::Flag, "Flags and goals", "Flags, hills and the other places a game type uses"),
    (BlockKind::Machines, Icon::Door, "Machines", "Doors, lifts and other things that move"),
    (BlockKind::Controls, Icon::Device, "Controls", "Switches that work a machine"),
    (BlockKind::DeviceGroups, Icon::Group, "Machine groups", "Machines and switches that work together"),
    (BlockKind::Creatures, Icon::Creature, "Creatures", "Animals and other small life"),
    (BlockKind::LightFixtures, Icon::Light, "Lights", "Lamps and other lights placed by hand"),
    (BlockKind::SoundScenery, Icon::Sound, "Sounds", "Sounds with a place of their own"),
    (BlockKind::Decals, Icon::Decal, "Decals", "Marks on the ground and the walls"),
];

/// The icon and the name the tree gives what stands in `block`.
#[cfg(feature = "native")]
pub(in crate::ui) fn kind_named(block: BlockKind) -> (Icon, &'static str) {
    KINDS.iter().find(|k| k.0 == block).map_or((Icon::Crate, "Placements"), |k| (k.1, k.2))
}

pub(super) fn teleporter_kind(scenario: &Scenario, (kind, i): Entry) -> Option<i64> {
    if kind != BlockKind::NetgameFlags {
        return None;
    }
    scenario.get(kind, i, "type").ok().and_then(scenario_edit::Value::as_int)
        .filter(|ty| matches!(ty, 7 | 8))
}

/// The picture of the weapon a row of `kind` names. Every row of a list
/// with weapons in it keeps the place, so their names start together.
fn placement_mark(scenario: &Scenario, (kind, i): Entry) -> Option<weapon_mark::Mark> {
    if !matches!(kind, BlockKind::NetgameEquipment | BlockKind::Weapons) {
        return None;
    }
    let of = |tag: TagRef| weapon_mark::of(&crate::app::kinds::group_id(tag.group), scenario.tag_path(tag.id)?);
    Some(scenario.object_tag(kind, i).and_then(of).unwrap_or(weapon_mark::Mark::Icon))
}

fn placement_icon(scenario: &Scenario, (kind, i): Entry, default: Icon) -> Icon {
    match kind {
        BlockKind::NetgameEquipment => items::Kind::of(scenario, i).icon(),
        BlockKind::NetgameFlags if teleporter_kind(scenario, (kind, i)).is_some() => Icon::Teleporter,
        BlockKind::Scenery => {
            let leaf = scenario.object_tag(kind, i).and_then(|tag| scenario.tag_name(tag.id))
                .and_then(tag_api::path_leaf).unwrap_or_default();
            if leaf.contains("teleport") {
                Icon::Teleporter
            } else if leaf.starts_with("flag_base") {
                Icon::Flag
            } else {
                default
            }
        }
        _ => default,
    }
}

pub(super) fn icon_for(scenario: &Scenario, at: Entry) -> Icon {
    let default = KINDS.iter().find(|k| k.0 == at.0).map_or(Icon::Crate, |k| k.1);
    placement_icon(scenario, at, default)
}

/// How a placement is carried: `place:<kind>:<index>`.
fn address((kind, index): Entry) -> String {
    format!("place:{}:{index}", kind.name())
}

/// The placement an [`address`] names.
pub(in crate::ui::screens) fn entry_of(thing: &str) -> Option<Entry> {
    let (kind, index) = thing.strip_prefix("place:")?.split_once(':')?;
    Some((BlockKind::from_name(kind)?, index.parse().ok()?))
}

/// What a press asked for that changes more than the document: done once
/// the level is no longer read.
enum Did {
    Link(links::End),
    /// Show these, or hide them.
    Show(Vec<LayerId>, bool),
    Kind(BlockKind, bool),
    /// Work on the structure, or stop.
    #[cfg(feature = "native")]
    Structure(bool),
    /// Water of the level's own, by its id.
    Pool(String),
    /// Water `water.add` placed.
    Water(String),
    BuiltIn(String),
    /// The level's pictures, to recolour.
    Textures,
    /// A material of the structure, opened.
    Material(map::TagId),
    Take(WorldTool),
    /// A tab of the Sky pane.
    Sky(SkyTab),
    /// Mist in one place by its id, or the one over the whole level.
    Mist(Option<String>),
    Camera(usize, bool),
    Path(Option<String>, bool),
    RemovePath(String, bool),
    Event(usize),
    Cinematic(String),
    Squad(usize),
    Flock(crate::app::creatures::Pick, bool),
    Brush(String),
    Label(LabelKind),
    Copy(BlockKind, Option<usize>),
}

pub(in crate::ui) struct Level {
    /// Classifying the whole level is only needed after a move or a switch.
    classified: Option<(u64, u64, Option<u16>)>,
    here: BTreeSet<Entry>,
    /// The groups that are open.
    open: BTreeSet<String>,
    /// The long groups that show all their rows.
    whole: BTreeSet<String>,
    /// The selection the tree last brought into view.
    seen: Option<Entry>,
    visible: Vec<Entry>,
    anchor: Option<Entry>,
    cursor: Option<Entry>,
    linked: Option<links::End>,
    link_targets: BTreeSet<links::End>,
    sweep: Option<Drag<Vec<Entry>>>,
    box_select: bool,
    seen_camera: Option<usize>,
    seen_volume: Option<usize>,
    seen_squad: Option<usize>,
    seen_tool: WorldTool,
    naming: Option<Draft<Named>>,
    rename_offer: Option<RenameOffer>,
    named_world: u64,
    seen_structure: Option<u32>,
    /// Something was built into the level at the last look.
    had_pieces: bool,
    /// The row to bring into view this frame.
    to: Option<String>,
    /// Leave out the kinds with nothing in them.
    short: bool,
    /// One row for many of the same thing.
    folds: bool,
}

impl Default for Level {
    fn default() -> Self {
        let mut open: BTreeSet<String> = [KINDS[0].0, KINDS[2].0, KINDS[3].0].map(|k| k.name().to_owned()).into();
        open.insert("level-root".into());
        open.insert("path-placed".into());
        open.insert("level-cameras".into());
        open.extend(VOLUME_USES.map(|(_, key, _, _)| key.to_owned()));
        Self { classified: None, here: BTreeSet::new(), open, whole: BTreeSet::new(), seen: None, visible: Vec::new(), anchor: None, cursor: None, linked: None, link_targets: BTreeSet::new(),
            sweep: None, box_select: false, seen_camera: None, seen_volume: None, seen_squad: None, seen_tool: WorldTool::Select, naming: None, rename_offer: None, named_world: 0, seen_structure: None, had_pieces: false, to: None, short: false, folds: true }
    }
}

/// A group of the tree.
struct Group<'a> {
    key: &'a str,
    icon: Icon,
    words: &'a str,
    does: &'a str,
    count: usize,
    /// How many fit the search.
    found: usize,
    /// Whether the count is still unknown.
    unread: bool,
    /// Its things show in the picture.
    shown: Option<bool>,
}

impl Group<'_> {
    fn unused(&self) -> bool {
        !self.unread && self.count == 0 && self.found == 0
    }

    fn visible(&self, finding: bool, short: bool) -> bool {
        if finding {
            self.found > 0
        } else {
            !short || self.count > 0 || self.unread || self.found > 0
        }
    }
}

struct Tree<'a> {
    ui: &'a Ui,
    #[cfg(feature = "native")]
    ground: GroundState,
    level: &'a mut Level,
    find: &'a str,
    focused: bool,
    unused: Vec<(String, Icon, String, String)>,
    links: Links<links::End>,
    /// Something was drawn for the search.
    any: bool,
    did: Vec<Did>,
    origin: [f32; 2],
    swept: bool,
    box_rect: Option<Bounds>,
    inside: BTreeSet<Entry>,
    renamed: Option<(Named, String)>,
}

impl Tree<'_> {
    fn finding(&self) -> bool {
        !self.find.is_empty()
    }

    fn box_row(&mut self, hit: &RowHit, ids: &[Entry], app: &App) {
        let part = [hit.at.min, hit.at.max];
        if self.box_rect.is_some_and(|rect| selection::overlaps(rect, part)) {
            self.inside.extend(ids.iter().copied());
        }
        let ui = self.ui;
        let point = ui.io().mouse_pos();
        let gutter = size::FIELD;
        if !self.swept && !drag::carrying() && hit.at.pressed
            && (self.level.box_select || selection::Mode::at_press(ui) != selection::Mode::Replace || point[0] < self.origin[0] + gutter)
        {
            let from = [point[0] - self.origin[0], point[1] - self.origin[1]];
            self.level.sweep = Some(Drag::new(ui, from, app.session.selection()));
        }
    }

    /// A group's row, or nothing when the search leaves it empty. Whether
    /// its own rows follow, and what was done to it. Its eye is in
    /// `RowHit::trail`.
    fn group(&mut self, g: &Group<'_>) -> Option<(bool, RowHit)> {
        self.group_at(g, 1)
    }

    fn group_at(&mut self, g: &Group<'_>, depth: usize) -> Option<(bool, RowHit)> {
        self.group_noted(g, depth, None)
    }

    /// [`Self::group_at`] with `note` in place of how many it has.
    fn group_noted(&mut self, g: &Group<'_>, depth: usize, note: Option<&str>) -> Option<(bool, RowHit)> {
        if depth == 1 && g.unused() && !self.finding() && !self.level.short {
            self.unused.push((g.key.to_owned(), g.icon, g.words.to_owned(), g.does.to_owned()));
            return None;
        }
        if !g.visible(self.finding(), self.level.short) {
            return None;
        }
        self.any = true;
        let some = g.found > 0;
        let open = some && (self.finding() || self.level.open.contains(g.key));
        let count = match (g.count, self.finding() || g.found != g.count) {
            (0, _) => if g.unread { "not read yet" } else { "none" }.to_owned(),
            (n, false) => crate::ui::kit::words::thousands(n),
            (n, true) => format!("{} of {}", g.found, crate::ui::kit::words::thousands(n)),
        };
        let count = note.map_or(count, str::to_owned);
        let row = Row::new(g.key, g.words).icon(g.icon).note(&count).does(g.does).tree(depth, some.then_some(open)).dim(!some || g.shown == Some(false)).holds_nothing(!some);
        let row = match g.shown.filter(|_| some) {
            Some(true) => row.eye(true, "Hide", "Leaves these out of the picture"),
            Some(false) => row.eye(false, "Show again", "Puts these back in the picture"),
            None => row,
        };
        let hit = row.show(self.ui);
        if some && !self.finding() && (hit.clicked || hit.fold.is_some() || drag::sprung(self.ui, &hit.at)) {
            self.level.fold(g.key, hit.fold.unwrap_or(if hit.clicked { !open } else { true }));
        }
        Some((open, hit))
    }

    /// The rows of `all` a group shows now: the first of them, or all once
    /// asked for.
    fn few<'t, T>(&self, key: &str, all: &'t [T]) -> &'t [T] {
        if all.len() <= FEW || self.level.whole.contains(key) { all } else { &all[..FEW] }
    }

    /// Under the first rows of a long group: the way to the rest.
    fn rest(&mut self, key: &str, count: usize, depth: usize) {
        if count <= FEW || self.level.whole.contains(key) {
            return;
        }
        self.show_all(key, count, depth);
    }

    fn show_all(&mut self, key: &str, count: usize, depth: usize) {
        let words = format!("Show all {}", crate::ui::kit::words::thousands(count));
        let hit = Row::new(&format!("{key}-all"), &words).tree(depth, None).link()
            .does("Shows the rest of them here").show(self.ui);
        if hit.clicked || hit.opened {
            self.level.whole.insert(key.to_owned());
        }
    }

    /// Bring the row just drawn into view if it is the one asked for.
    fn land(&mut self, key: &str) {
        if self.level.to.as_deref() == Some(key) {
            self.ui.set_scroll_here_y(0.5);
            self.level.to = None;
        }
    }

    /// One kind of placement, and its rows.
    fn placements(&mut self, app: &App, actions: &mut Vec<Action>, (kind, icon, words, does): (BlockKind, Icon, &str, &str)) {
        let ui = self.ui;
        let Some(scenario) = app.session.scenario() else { return };
        let count = scenario.block(kind).len();
        let key = kind.name();
        let position = scenario_edit::layout::block(kind).role(scenario_edit::Role::Position);
        let filter = self.finding() || app.bsp_only() && position.is_some();
        let items = kind == BlockKind::NetgameEquipment;
        let names = (items::named(kind) && (self.finding() || self.level.open.contains(key))).then(|| items::names(app, scenario, kind));
        let item_name = |i: usize| names.as_ref()?.get(i).map(String::as_str);
        let query = self.find.to_lowercase();
        let found: Vec<usize> = if filter {
            (0..count).filter(|&i| {
                if app.bsp_only() && position.is_some() && !self.level.here.contains(&(kind, i)) { return false; }
                !self.finding() || outliner::placement_matches(self.find, scenario, kind, i)
                    || item_name(i).is_some_and(|s| s.to_lowercase().contains(&query))
            }).collect()
        } else { Vec::new() };
        let found_n = if filter { found.len() } else { count };
        let shown = app.layers.placement(kind);
        // Direct placements have their own groups. A respawning item is
        // listed only at its source, even when it puts down a vehicle.
        let Some((open, hit)) = self.group(&Group { key, icon, words, does, count, found: found_n, unread: false, shown: Some(shown) }) else { return };
        if hit.trail {
            self.did.push(Did::Kind(kind, !shown));
        }
        if let Some(_menu) = menu::context(ui, &format!("level-{key}"), &hit.at) {
            self.new_rows(app, actions, kind);
        }
        if !open {
            return;
        }
        let found = if filter { found } else { (0..count).collect() };
        let mut folds = outliner::folds(&found, |i| {
            if self.level.folds { placement_fold(scenario, kind, i) } else { None }
        });
        let icon_of = |i| placement_icon(scenario, (kind, i), icon);
        if items {
            folds.sort_by_key(|(_, rows)| items::Kind::of(scenario, rows[0]));
        }
        let limit = if items { 4 } else { FEW };
        if !self.finding() && self.level.to.is_some() && folds.iter().skip(limit).any(|(_, rows)| {
            rows.iter().any(|&i| self.level.to.as_deref() == Some(address((kind, i)).as_str()))
        }) {
            self.level.whole.insert(key.to_owned());
        }
        let shown = if self.finding() || self.level.whole.contains(key) { folds.len() } else { folds.len().min(limit) };
        for (tag, rows) in &folds[..shown] {
            let (Some(group), [_, _, ..]) = (*tag, rows.as_slice()) else {
                for &i in rows {
                    self.placement(app, actions, (kind, i), icon_of(i), 2, item_name(i));
                }
                continue;
            };
            let fold = fold_id(key, group);
            let all: Vec<Entry> = rows.iter().map(|&i| (kind, i)).collect();
            let (path, name) = match group {
                Fold::Series(name) => (name, name),
                Fold::Teleporters => ("Entrances and exits linked by channel", "Teleporters"),
                Fold::Tag(tag) => {
                    let path = scenario.tag_path(tag).unwrap_or("?");
                    (path, tag_api::path_leaf(path).unwrap_or(path))
                }
            };
            let selected = all.iter().all(|e| app.session.is_selected(*e));
            let open = self.finding() || self.level.open.contains(&fold);
            let note = crate::ui::kit::words::thousands(rows.len());
            let does = format!("{path}. A click selects them all");
            let hit = Row::new(&fold, name).icon(icon_of(rows[0])).mark_in(placement_mark(scenario, (kind, rows[0])), weapon_mark::NARROW).note(&note).tree(2, Some(open)).selected(selected, self.focused).does(&does).show(ui);
            self.box_row(&hit, &all, app);
            if !self.swept {
                if let Some(to) = hit.fold {
                    self.level.fold(&fold, to);
                }
                if hit.opened {
                    actions.push(Action::FocusSelected);
                } else if hit.clicked {
                    self.level.seen = all.first().copied();
                    actions.push(Action::SelectMany(all));
                } else if hit.at.asks_menu(ui) && !selected {
                    actions.push(Action::SelectMany(all));
                }
            }
            if let Some(_menu) = menu::context(ui, &fold, &hit.at) {
                self.entry_rows(app, actions, (kind, rows[0]));
            }
            if open {
                for &i in self.few(&fold, rows) {
                    self.placement(app, actions, (kind, i), icon_of(i), 3, item_name(i));
                }
                self.rest(&fold, rows.len(), 3);
            }
        }
        if shown < folds.len() {
            self.show_all(key, found_n, 2);
        }
    }

    /// Only rows reached through open folds take part in a range.
    fn placement(&mut self, app: &App, actions: &mut Vec<Action>, entry: Entry, icon: Icon, depth: usize, item: Option<&str>) {
        self.level.visible.push(entry);
        let ui = self.ui;
        let (kind, i) = entry;
        let id = address(entry);
        let named = Named::Object(entry);
        let editable = kind == BlockKind::DeviceGroups || scenario_edit::layout::block(kind).field("name index").is_some();
        let own = || item.or_else(|| app.session.scenario().and_then(|s| tag_api::placement_name(s, kind, i))).unwrap_or_default();
        if editable && self.name_row(named, &id) {
            return;
        }
        let (name, what) = match item {
            Some(own) => (own.to_owned(), String::new()),
            None => parts::called(app, kind, i),
        };
        let channel = app.session.scenario().and_then(|scenario| {
            teleporter_kind(scenario, entry)?;
            scenario.get(kind, i, "identifier").ok()?.as_int()
        });
        let words = if channel.is_some() {
            format!("{name} #{i}")
        } else if item.is_none() && depth > 2 && own().is_empty() {
            format!("#{i}")
        } else {
            name.clone()
        };
        let note = if let Some(channel) = channel { format!("Channel {channel}") }
            else if depth > 2 { String::new() } else { what };
        let path = app.session.scenario().and_then(|s| s.tag_path(s.object_tag(kind, i)?.id)).unwrap_or_default();
        // Under the row of many of one thing its picture stands once, there.
        let mark = app.session.scenario().filter(|_| depth < 3).and_then(|s| placement_mark(s, entry));
        let selected = app.session.is_selected(entry);
        let at = links::End::Placement(entry);
        let hit = Row::new(&id, &words).icon(icon).mark_in(mark, weapon_mark::NARROW).note(&note).tree(depth, None).selected(selected, self.focused)
            .link_handle(self.links.source(at)).does(path).dim(!app.layers.placement(kind)).show(ui);
        self.links.row(ui, at, &id, &name, &hit);
        self.land(&id);
        self.box_row(&hit, &[entry], app);
        if self.swept {
            return;
        }
        if editable && hit.rename {
            self.level.naming = Some(Draft::new(named, own()));
        }
        if hit.opened {
            if !selected {
                actions.push(Action::Select(Some(entry)));
            }
            actions.push(Action::FocusSelected);
        } else if hit.clicked {
            // Finish collecting the rows first, including the anchor
            // when the user clicks above the existing selection.
            self.level.cursor = Some(entry);
        } else if hit.at.asks_menu(ui) && !selected {
            self.level.anchor = Some(entry);
            actions.push(Action::Select(Some(entry)));
        }
        if self.level.sweep.is_none() && !self.level.box_select {
            drag::carry(ui, &hit.at, || Carried { what: Cargo::Thing(id.clone()), name, icon, picture: None, count: 1 });
        }
        // Another of its kind dropped here takes its place in the list.
        let from = std::cell::Cell::new(None);
        let landed = drag::land(ui, hit.at.min, hit.at.max, |c| {
            let Cargo::Thing(thing) = &c.what else { return None };
            let other = entry_of(thing).filter(|e| e.0 == kind && *e != entry)?;
            from.set(Some(other));
            Some(app.drop_check(&Payload::Placements(vec![other]), &Target::Placement(kind, i)))
        });
        if let (Some(_), Some(other)) = (landed, from.get()) {
            actions.push(Action::Drop { payload: Payload::Placements(vec![other]), target: Target::Placement(kind, i) });
        }
        if drag::linking() {
            actions.extend(crate::ui::interact::link_target(ui, app, hit.at.min, hit.at.max, Target::Placement(kind, i)));
        }
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            if editable && rename_menu(ui, "entry-rename", "Changes the name scripts call it") {
                self.level.naming = Some(Draft::new(named, own()));
            }
            self.entry_rows(app, actions, entry);
        }
    }

    fn name_row(&mut self, named: Named, id: &str) -> bool {
        let Some(draft) = self.level.naming.as_mut().filter(|draft| draft.of == named) else { return false };
        match draft.row(self.ui, &format!("{id}-rename"), size::TREE_ROW) {
            Some(Some(name)) => self.renamed = Some((named, name)),
            Some(None) => self.level.naming = None,
            None => {}
        }
        true
    }

    /// The right-click menu of one placement, or of all those selected with it.
    fn entry_rows(&mut self, app: &App, actions: &mut Vec<Action>, (kind, i): Entry) {
        let ui = self.ui;
        let many = app.session.is_selected((kind, i)) && app.session.selection().len() > 1;
        if MenuRow::new("entry-go", "Go to it").icon(Icon::Target).does("Brings it to the middle of the picture").key(Bound::Shell(Command::Frame)).show(ui) {
            if !many {
                actions.push(Action::Select(Some((kind, i))));
            }
            actions.push(Action::FocusSelected);
        }
        let add = app.session.add_refusal(kind);
        if MenuRow::new("entry-duplicate", "Duplicate").icon(Icon::Duplicate).does("Puts a copy beside it").key(Bound::Shell(Command::Duplicate)).off(add).show(ui) {
            actions.push(if many { Action::Duplicate } else { Action::DuplicateEntry(kind, i) });
        }
        if MenuRow::new("entry-copy", "Place a copy").icon(Icon::Crate).does("Puts a copy where you click in the picture").off(add).show(ui) {
            self.did.push(Did::Copy(kind, Some(i)));
        }
        // No game runs beside the browser's.
        #[cfg(feature = "native")]
        if kind == BlockKind::Vehicles {
            menu::rule(ui);
            let off = crate::play::possession::get_in_off(app, (kind, i));
            let does = "Puts you at its wheel, starting the game if need be. Escape gets you out";
            if MenuRow::new("entry-get-in", "Get in").icon(Icon::Vehicle).does(does).off(off.as_deref()).show(ui) {
                actions.push(Action::GetIn((kind, i)));
            }
        }
        menu::rule(ui);
        let remove = if many { app.session.remove_selection_refusal() } else { app.session.remove_refusal(kind) };
        if MenuRow::new("entry-delete", "Delete").icon(Icon::Delete).does("Takes it out of the level").key(Bound::Shell(Command::Delete)).danger().off(remove).show(ui) {
            actions.push(if many { Action::Delete } else { Action::DeleteEntry(kind, i) });
        }
    }

    /// The ways to a new entry of `kind`.
    fn unused_rows(&mut self, app: &App, actions: &mut Vec<Action>) {
        if self.unused.is_empty() {
            return;
        }
        let ui = self.ui;
        let key = "level-unused";
        let count = self.unused.len();
        let note = format!("{count} {}", if count == 1 { "kind" } else { "kinds" });
        let open = self.level.open.contains(key);
        let hit = Row::new(key, "Not used here").icon(Icon::Add).tree(1, Some(open))
            .note(&note).dim(true).does("Shows the kinds with no entries in this level").show(ui);
        let next = hit.fold.unwrap_or(if hit.clicked { !open } else { open });
        self.level.fold(key, next);
        if !next {
            return;
        }
        for (key, icon, words, does) in std::mem::take(&mut self.unused) {
            let kind = KINDS.iter().find(|k| k.0.name() == key).map(|k| k.0);
            let add = kind.is_some() || key == "volumes";
            let row = Row::new(&key, &words).icon(icon).tree(2, None).does(&does).dim(true);
            let row = if add { row.trail_on_hover(Icon::Add, "Add", "Shows the ways to add one") } else { row };
            let hit = row.show(ui);
            if key == "ground" && hit.clicked {
                self.did.push(Did::Take(WorldTool::Ground));
            }
            if add && let Some(_menu) = menu::context_at(ui, &format!("level-{key}"), hit.at.rect(),
                hit.trail || hit.clicked || hit.opened || hit.at.asks_menu(ui))
            {
                if let Some(kind) = kind {
                    self.new_rows(app, actions, kind);
                } else {
                    volume_rows(ui, app, actions, &mut self.did);
                }
            }
        }
    }

    fn new_rows(&mut self, app: &App, actions: &mut Vec<Action>, kind: BlockKind) {
        let add = app.session.add_refusal(kind).or_else(|| app.blank_refusal(kind));
        if MenuRow::new("new-place", "Place a new one").icon(Icon::Crate).does("Puts a new one where you click in the picture").off(add).show(self.ui) {
            self.did.push(Did::Copy(kind, None));
        }
        if MenuRow::new("new-here", "New in the middle of the picture").icon(Icon::Add).does("Puts a new one where the camera looks").off(add).show(self.ui) {
            actions.push(Action::Add(kind));
        }
    }

    /// What the structure in hand is made of: its rooms and the openings
    /// between them.
    fn rooms(&mut self, app: &App, parts: Option<&Parts>, actions: &mut Vec<Action>) {
        if !app.session.is_open() {
            return;
        }
        let Some(parts) = parts else {
            if !self.finding() {
                Row::new("level-rooms", "Rooms").icon(Icon::Room).tree(2, None)
                    .off(Some("The level has several parts. Move into one to see its rooms")).show(self.ui);
            }
            return;
        };
        let found: Vec<_> = parts.rooms.iter()
            .filter(|r| !self.finding() || outliner::matches(self.find, "Rooms", &r.name, r.target.index as usize))
            .collect();
        let group = Group {
            key: "level-rooms",
            icon: Icon::Room,
            words: "Rooms",
            does: "The parts the game splits the level into, and draws only the ones in sight",
            count: parts.rooms.len(),
            found: found.len(),
            unread: false,
            shown: None,
        };
        if let Some((true, _)) = self.group_at(&group, 2) {
            let picked = app.areas.selected;
            let far = found.iter().skip(SOME).any(|r| Some(r.target) == picked);
            let whole = self.finding() || far || found.len() <= SOME || self.level.whole.contains(group.key);
            for r in &found[..if whole { found.len() } else { SOME }] {
                let faces = words::thousands(r.faces);
                let (id, does) = (format!("level-room-{}", r.target.index), format!("{faces} faces. Click to go to it"));
                let row = Row::new(&id, &r.name).icon(Icon::Room).note(&faces).tree(3, None);
                if row.selected(picked == Some(r.target), self.focused).does(&does).show(self.ui).clicked {
                    actions.push(Action::Area(AreaAction::Select(Some(r.target))));
                }
            }
            if !whole {
                self.show_all(group.key, found.len(), 3);
            }
        }
        if !self.finding() {
            let note = parts.openings.map_or_else(|| "not read".to_owned(), words::thousands);
            Row::new("level-openings", "Openings").icon(Icon::Door).note(&note).tree(2, None).dim(parts.openings.unwrap_or(0) == 0)
                .does("The gaps that join one room to the next. The game looks through them to tell what is in sight").show(self.ui);
        }
    }

    /// The materials the structure's faces wear.
    fn materials(&mut self, parts: Option<&Parts>) {
        let Some(parts) = parts else { return };
        let all = parts.materials.as_deref().unwrap_or_default();
        let found: Vec<_> = all.iter().enumerate()
            .filter(|(n, m)| !self.finding() || outliner::matches(self.find, "Materials", &m.name, *n))
            .collect();
        let group = Group {
            key: "level-materials",
            icon: Icon::Material,
            words: "Materials",
            does: "What the ground, walls and roofs are made of",
            count: all.len(),
            found: found.len(),
            unread: parts.materials.is_none(),
            shown: None,
        };
        let Some((true, _)) = self.group_at(&group, 2) else { return };
        let whole = self.finding() || found.len() <= SOME || self.level.whole.contains(group.key);
        for (n, m) in &found[..if whole { found.len() } else { SOME }] {
            let id = format!("level-material-{n}");
            let row = Row::new(&id, &m.name).icon(Icon::Material).tree(3, None);
            let hit = match &m.shader {
                Some((_, path)) => row.does(&format!("{path}. Click to open it")).show(self.ui),
                None => row.off(Some("It names no material of this level")).show(self.ui),
            };
            if hit.clicked && let Some((id, _)) = &m.shader {
                self.did.push(Did::Material(*id));
            }
        }
        if !whole {
            self.show_all(group.key, found.len(), 3);
        }
    }

    /// The ready-made structures, under the row of the level's own.
    fn structures(&mut self, app: &App, actions: &mut Vec<Action>) {
        let ui = self.ui;
        let fits = |s: &&Stood| (!app.bsp_only() || app.bsp_at(s.position) == app.bsp_now())
            && (!self.finding() || outliner::matches(self.find, "Structure", &s.name, s.id as usize));
        let found: Vec<&Stood> = app.session.stood().iter().filter(fits).collect();
        let group = Group {
            key: "level-pieces",
            icon: Icon::Building,
            words: "Built pieces",
            does: "The ready-made structures put into this level",
            count: app.session.stood().len(),
            found: found.len(),
            unread: false,
            shown: None,
        };
        let open = self.group_at(&group, 2).is_some_and(|(open, _)| open);
        for s in found.into_iter().filter(|_| open) {
            self.any = true;
            let id = format!("structure-{}", s.id);
            let built = app.standing.is_built(s);
            let is_level = app.standing.is_level(s.id);
            let (icon, what) = if is_level { (Icon::Level, "A whole level, or a part of one") } else { (Icon::Building, "A ready-made structure") };
            let does = if built { what.to_owned() } else { format!("{what}. The map is not built with it where it stands now") };
            let row = Row::new(&id, &s.name).icon(icon).note(if built { "" } else { "not built" });
            let hit = row.tree(3, None).selected(app.session.is_stood_selected(s.id), self.focused).does(&does).show(ui);
            self.land(&id);
            if hit.opened {
                actions.push(Action::FocusSelected);
            } else if hit.clicked {
                self.level.seen_structure = Some(s.id);
                let adds = ui.io().key_ctrl() || ui.io().key_super();
                actions.push(if adds { Action::ToggleStructure(s.id) } else { Action::SelectStructure(Some(s.id)) });
            }
            if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                structure_rows(ui, app, actions, s.id);
            }
        }
        let stage = app.stage();
        if stage != Stage::Built && !self.finding() {
            Row::new("structures-stage", &stage.words()).icon(Icon::Info).tree(2, None).dim(true).does("The structures and the map").says(ui);
        }
    }

    fn volumes(&mut self, app: &App, actions: &mut Vec<Action>, event_areas: &BTreeSet<String>) {
        let ui = self.ui;
        let (Some(volumes), Some(scenario)) = (app.session.volumes(), app.session.scenario()) else { return };
        let count = volumes.triggers.len();
        let mut by_use: [Vec<usize>; VOLUME_USES.len()] = Default::default();
        if app.bsp_only() || self.finding() || self.level.open.contains("volumes") {
            let block = scenario.volume_block(VolumeKind::Trigger);
            let starts_event = |i, name| {
                !event_areas.is_empty() && block.entry(i)
                    .and_then(|entry| VolumeRow::of_entry(entry, name, i as u32).ok())
                    .is_some_and(|row| event_areas.contains(&row.text))
            };
            for (i, volume) in volumes.triggers.iter().enumerate() {
                if app.bsp_only() && volume.in_world() && volume.frame.center().and_then(|p| app.bsp_at(p)) != app.bsp_now() {
                    continue;
                }
                // Keep one row per volume, with the same priority as its colour and picking.
                let kind = match volumes.kinds(i).first() {
                    Some(VolumeKind::Kill) => VolumeUse::Kill,
                    Some(VolumeKind::BspSwitch) => VolumeUse::Structure,
                    _ if starts_event(i, volume.name.as_deref()) => VolumeUse::Event,
                    _ => VolumeUse::Ordinary,
                };
                by_use[kind as usize].push(i);
            }
        }
        let groups = VOLUME_USES.map(|(kind, key, words, does)| {
            let mut rows = std::mem::take(&mut by_use[kind as usize]);
            let count = rows.len();
            if self.finding() {
                let category = format!("Trigger volumes {words}");
                rows.retain(|&i| outliner::matches(self.find, &category, &volumes.caption(i), i));
            }
            (key, words, does, count, rows)
        });
        let found = if app.bsp_only() || self.finding() {
            groups.iter().map(|(_, _, _, _, rows)| rows.len()).sum()
        } else {
            count
        };
        let shown = LayerId::VOLUMES.iter().any(|id| app.layers.visible(*id));
        let group = Group {
            key: "volumes",
            icon: Icon::Volume,
            words: "Trigger volumes",
            does: "Boxes that know when something is inside them",
            count,
            found,
            unread: false,
            shown: Some(shown),
        };
        let Some((open, hit)) = self.group(&group) else { return };
        if hit.trail {
            self.did.push(Did::Show(LayerId::VOLUMES.to_vec(), !shown));
        }
        if let Some(_menu) = menu::context(ui, "level-volumes", &hit.at) {
            volume_rows(ui, app, actions, &mut self.did);
        }
        if !open {
            return;
        }
        let picked = app.session.selected_volume();
        let follow = picked.filter(|i| self.level.to.as_deref() == Some(format!("volume-{i}").as_str()));
        let mut more = false;
        for (key, words, does, count, rows) in groups {
            if rows.is_empty() {
                continue;
            }
            if follow.is_some_and(|i| rows.contains(&i)) {
                self.level.fold(key, true);
            }
            let group = Group {
                key,
                icon: Icon::Volume,
                words,
                does,
                count,
                found: rows.len(),
                unread: false,
                shown: None,
            };
            if let Some((true, _)) = self.group_at(&group, 2) {
                more |= rows.len() > FEW;
                for &i in self.few("volumes", &rows) {
                    let id = format!("volume-{i}");
                    let named = Named::Volume(i);
                    if self.name_row(named, &id) {
                        continue;
                    }
                    let selected = picked == Some(i);
                    let name = volumes.caption(i);
                    let at = links::End::Volume(i);
                    let hit = Row::new(&id, &name)
                        .icon(Icon::Volume)
                        .tree(3, None)
                        .selected(selected, self.focused)
                        .does("Trigger volume")
                        .link_handle(self.links.source(at))
                        .show(ui);
                    self.links.row(ui, at, &id, &name, &hit);
                    self.land(&id);
                    if hit.clicked || (hit.opened && !selected) {
                        self.level.seen_volume = Some(i);
                        actions.push(Action::SelectVolume(Some(i)));
                    }
                    if hit.opened {
                        actions.push(Action::FocusSelected);
                    }
                    let mut rename = hit.rename;
                    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                        rename |= rename_menu(ui, "volume-rename", "Changes the name scripts call it");
                    }
                    if rename {
                        self.level.naming = Some(Draft::new(named, volumes.triggers[i].name.as_deref().unwrap_or_default()));
                    }
                }
            }
        }
        if more {
            self.rest("volumes", found, 2);
        }
    }

    /// One row: the sheet they are changed on has them all.
    fn textures(&mut self, app: &App) {
        if !app.session.is_open() || (self.finding() && !outliner::matches(self.find, "Textures", "pictures colours", 0)) {
            return;
        }
        self.any = true;
        let available = app.level_texture_count();
        let count = available.unwrap_or(0);
        let note = if count == 0 { String::new() } else { crate::ui::kit::words::thousands(count) };
        let does = "The pictures its ground, rocks, trees and buildings wear, to recolour together. Other levels keep theirs";
        let selected = app.level_colours_open() && crate::ui::kit::colour::many::textures_open();
        let row = Row::new("level-textures", "Textures").icon(Icon::Picture).note(&note).does(does)
            .tree(2, None).selected(selected, self.focused).off(available.err());
        if row.show(self.ui).clicked && !selected {
            self.did.push(Did::Textures);
        }
    }

    /// The ground sheet, and how far it goes.
    fn ground(&mut self, app: &App) {
        let does = "The ground you shape and paint: takes the Ground tool";
        let note = match (app.terrain.sheet(), app.terrain.opening()) {
            (Some(sheet), _) => {
                let [x, y] = sheet.recipe().blocks.map(|n| n * ground_edit::sheet::SIZE as usize);
                format!("{x} \u{d7} {y}")
            }
            (None, Some(_)) => "opening".to_owned(),
            (None, None) => {
                if !self.finding() && !self.level.short {
                    self.unused.push(("ground".to_owned(), Icon::Ground, "Ground".to_owned(), does.to_owned()));
                }
                return;
            }
        };
        if self.finding() && !outliner::matches(self.find, "Ground", "land terrain", 0) {
            return;
        }
        self.any = true;
        let on = app.world_tool() == WorldTool::Ground;
        if Row::new("ground", "Ground").icon(Icon::Ground).note(&note).tree(1, None).selected(on, self.focused).does(does).show(self.ui).clicked {
            self.did.push(Did::Take(WorldTool::Ground));
        }
    }

    fn waters(&mut self, app: &App) {
        let ui = self.ui;
        let sheets = app.water.shown();
        let fits = |words: &str, look: &str| !self.finding() || outliner::matches(self.find, "Water", &format!("{words} {look}"), 0);
        let placed: Vec<_> = sheets.iter().map(|s| (water::sheet_words(&s.id), s)).filter(|(words, s)| fits(words, &s.look)).collect();
        let own: Vec<_> = app.water.built_in.iter().enumerate().map(|(n, s)| (water::own_words(&app.water.built_in, n), s)).filter(|(words, s)| fits(words, &s.look)).collect();
        let everywhere = water::everywhere(app).map(|z| (LEVEL.to_owned(), "All low ground".to_owned(), format!("{z:.2} high"), "All ground lower than this is under water".to_owned()));
        let bodies = app.level_water().map_or(&[][..], |w| &w.bodies);
        let pools = bodies.iter().map(|b| (b.id.clone(), pools::words(&b.id), water::note(b), format!("{}: {}", pools::kind(&b.shape), b.look)));
        let pools: Vec<_> = everywhere.into_iter().chain(pools).filter(|(_, words, _, does)| fits(words, does)).collect();
        let (count, short) = water::count(app);
        let does = match short {
            None => "The level's own water, and what the Water tool made".to_owned(),
            Some(why) => format!("What the Water tool made. {why}"),
        };
        let group = Group {
            key: "water",
            icon: Icon::Water,
            words: "Water",
            does: &does,
            count,
            found: pools.len() + placed.len() + own.len(),
            unread: short.is_some(),
            shown: None,
        };
        // Whose it is says more than how many there are.
        let whose = app.water_all_of().filter(|_| !self.finding()).map(Halo::name);
        let Some((true, _)) = self.group_noted(&group, 1, whose) else { return };
        for (id, words, note, does) in pools {
            let on = app.water.pools.picked.as_ref() == Some(&id);
            let row = format!("pool-{id}");
            if Row::new(&row, &words).icon(Icon::Water).note(&note).tree(2, None).selected(on, self.focused).does(&does).show(ui).clicked {
                self.did.push(Did::Pool(id));
            }
        }
        for (words, sheet) in placed {
            let on = app.water.selected.as_deref() == Some(sheet.id.as_str());
            let note = format!("{:.2} high", sheet.height);
            if Row::new(&format!("water-{}", sheet.id), &words)
                .icon(Icon::Water)
                .note(&note)
                .tree(2, None)
                .selected(on, self.focused)
                .does(&sheet.look)
                .show(ui)
                .clicked
            {
                self.did.push(Did::Water(sheet.id.clone()));
            }
        }
        for (words, water) in own {
            let on = app.water.builtin_selected.as_deref() == Some(water.id.as_str());
            if Row::new(&water.id, &words).icon(Icon::Water).note("the level's own").tree(2, None).selected(on, self.focused).does(&water.look).show(ui).clicked {
                self.did.push(Did::BuiltIn(water.id.clone()));
            }
        }
    }

    fn cameras(&mut self, app: &App, cameras: &crate::app::world_cameras::LevelCameras) {
        let rows: Vec<_> = cameras.own.iter().filter(|c| {
            !self.finding() || outliner::matches(self.find, "Cameras", &c.name, c.index)
        }).collect();
        let group = Group {
            key: "level-cameras", icon: Icon::Camera, words: "Cameras",
            does: cameras.unsure.unwrap_or("The level's cameras. Shot cameras are in Cinematics"),
            count: cameras.own.len(), found: rows.len(), unread: cameras.unsure.is_some(), shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        for camera in rows {
            let id = format!("level-camera-{}", camera.index);
            let picked = app.world_tool() == WorldTool::Camera && app.cinematics.point == Some(camera.index);
            let note = if camera.opens { "Opens here" } else if picked && app.world.through { "In view" } else { "" };
            let hit = Row::new(&id, &camera.name).tree(2, None).note(note)
                .icon(Icon::Camera).selected(picked, self.focused)
                .does("Picks the camera. Double-click to look through it").show(self.ui);
            self.land(&id);
            if hit.clicked || hit.opened {
                self.did.push(Did::Camera(camera.index, hit.opened || picked && app.world.through));
            }
            if let Some(_menu) = menu::context(self.ui, &id, &hit.at)
                && MenuRow::new("level-look-through", "Look through it").does("Flies this camera with the view").show(self.ui)
            {
                self.did.push(Did::Camera(camera.index, true));
            }
        }
    }

    fn paths(&mut self, app: &App) {
        let t = &app.path_tool;
        let draft = t.unplaced();
        let show_new = draft.is_some() && (!self.finding() || outliner::matches(self.find, "Paths", "Unplaced preview", 0));
        let paths: Vec<_> = t.placed().iter().enumerate()
            .filter(|(i, p)| !self.finding() || outliner::matches(self.find, "Paths", &p.id, *i))
            .collect();
        let group = Group {
            key: "path-placed", icon: Icon::Path, words: "Paths", does: "Curves and the pieces they repeat",
            count: t.placed().len() + usize::from(draft.is_some()), found: paths.len() + usize::from(show_new),
            unread: false, shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        let mut row = |id: Option<&str>, words: &str, note: String, missing: bool| {
            let key = id.map_or_else(|| "path-row-preview".into(), |id| format!("path-row-{id}"));
            let on = t.on && t.id.as_deref() == id;
            let tip = if missing { "Editing this path replaces missing pieces" }
                else if id.is_none() { "Resume this drawing. Place it before saving the level" }
                else { "Edit this path. Open it to frame the curve" };
            let hit = Row::new(&key, words).tree(2, None)
                .icon(if missing { Icon::Warning } else { Icon::Path }).note(&note)
                .selected(on, self.focused).does(tip).show(self.ui);
            if hit.opened || hit.clicked && !on {
                self.did.push(Did::Path(id.map(str::to_owned), hit.opened));
            }
            if let Some(_menu) = menu::context(self.ui, &key, &hit.at) {
                if MenuRow::new("path-frame", "Frame path").does("Picks the path and fits it in the view").show(self.ui) {
                    self.did.push(Did::Path(id.map(str::to_owned), true));
                }
                if let Some(id) = id {
                    let off = app.desk().path_off();
                    if MenuRow::new("path-keep-only", "Keep pieces only (no Undo)").does("Forgets the recipe and leaves the pieces where they are").off(off).show(self.ui) {
                        self.did.push(Did::RemovePath(id.to_owned(), true));
                    }
                    if MenuRow::new("path-take-out", "Remove path").does("Removes the recipe and its pieces together").off(off).show(self.ui) {
                        self.did.push(Did::RemovePath(id.to_owned(), false));
                    }
                }
            }
        };
        if show_new && let Some(doc) = draft {
            row(None, "Unplaced preview", format!("{} points", doc.recipe.points.len()), false);
        }
        for (_, path) in paths {
            let n = path.entries.len();
            let note = if path.missing > 0 { format!("{} missing", path.missing) }
                else if n == 1 { "1 piece".into() } else { format!("{n} pieces") };
            row(Some(&path.id), &path.id, note, path.missing > 0);
        }
    }

    fn cinematics(&mut self, app: &App) {
        use crate::app::cinematics::sheet::{is_helper, seconds};
        let tool = &app.cinematics;
        let mut found = Vec::new();
        let mut count = 0;
        if let Some(Ok(rows)) = &tool.rows {
            for (i, row) in rows.iter().enumerate() {
                let authored = tool.authored.doc(&row.name);
                if authored.is_none() && is_helper(row) {
                    continue;
                }
                count += 1;
                let title = authored.map_or(row.name.as_str(), |doc| doc.title.as_str());
                if !self.finding() || outliner::matches(self.find, "Cinematics", title, i) {
                    found.push((i, title, row));
                }
            }
        }
        let group = Group {
            key: "level-cinematics", icon: Icon::Film, words: "Cinematics", does: "Scenes in the level",
            count, found: found.len(), unread: !matches!(&tool.rows, Some(Ok(_))), shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        for &(i, title, row) in self.few(group.key, &found) {
            let hit = Row::new(&format!("level-cinematic-{i}"), title).tree(2, None)
                .icon(Icon::Film).note(&seconds(row.timeline.ticks)).does("Opens this scene in Cinematics").show(self.ui);
            if hit.clicked || hit.opened {
                self.did.push(Did::Cinematic(row.name.clone()));
            }
        }
        self.rest(group.key, found.len(), 2);
    }

    fn events(&mut self, app: &App, now: Option<&EventsNow>) {
        let Some(now) = now.filter(|now| now.reading == Reading::Ready) else {
            let why = now.and_then(|now| now.reading.why()).or_else(|| Reading::NoScript.why());
            let _ = self.group(&Group {
                key: "level-events", icon: Icon::Event, words: "Events", does: why.as_deref().unwrap_or("What happens during a match"),
                count: 0, found: 0, unread: now.is_some_and(|now| now.reading == Reading::Unread), shown: None,
            });
            return;
        };
        let events = &now.list.events;
        let mut found = if app.bsp_only() { super::events::scope::here(app, events) } else { (0..events.len()).collect() };
        if self.finding() {
            found.retain(|&i| outliner::matches(self.find, "Events", &events[i].name, i));
        }
        let group = Group {
            key: "level-events", icon: Icon::Event, words: "Events", does: "What happens during a match",
            count: events.len(), found: found.len(), unread: false, shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        for &i in self.few(group.key, &found) {
            let selected = app.world_tool() == WorldTool::Event && app.events.selected == Some(i);
            let id = format!("level-event-{i}");
            let name = &events[i].name;
            let hit = Row::new(&id, name).tree(2, None)
                .icon(Icon::Event).selected(selected, self.focused).does("Opens this event and what it does").show(self.ui);
            self.links.row(self.ui, links::End::Event(i), &id, name, &hit);
            if hit.clicked || hit.opened {
                self.did.push(Did::Event(i));
            }
        }
        self.rest(group.key, found.len(), 2);
    }

    fn flocks(&mut self, app: &App) {
        let flocks = app.session.flocks();
        let names: Vec<_> = flocks.iter().enumerate().map(|(i, f)| super::creatures::title(f, i)).collect();
        let found: Vec<_> = (0..names.len()).filter(|&i| !self.finding()
            || outliner::matches(self.find, "Flocks", &names[i], i)).collect();
        let group = Group {
            key: "level-flocks", icon: Icon::Creature, words: "Flocks", does: "Animals that move together",
            count: flocks.len(), found: found.len(), unread: false, shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        use crate::app::creatures::Pick;
        let selection = app.desk().creature_selected();
        let picked = selection.map(Pick::flock);
        for &i in self.few("level-flocks", &found) {
            let count = flocks[i].count[1].to_string();
            let hit = Row::new(&format!("level-flock-{i}"), &names[i]).note(&count)
                .icon(Icon::Creature).tree(2, None).selected(picked == Some(i), self.focused)
                .does("Shows the flock, its entries, exits and behaviour").show(self.ui);
            if hit.clicked || hit.opened {
                self.did.push(Did::Flock(Pick::Flock(i), hit.opened));
            }
            if picked == Some(i) {
                for (n, kind, icon, direction) in [
                    (flocks[i].sources.len(), "Entry", Icon::Forward, "In"),
                    (flocks[i].sinks.len(), "Exit", Icon::Target, "Out"),
                ] {
                    for j in 0..n {
                        let pick = if direction == "In" { Pick::Source(i, j) } else { Pick::Sink(i, j) };
                        let id = format!("level-flock-{i}-{}-{j}", pick.kind());
                        let label = format!("{kind} {}", j + 1);
                        let hit = Row::new(&id, &label).icon(icon).note(direction).tree(3, None)
                            .selected(selection == Some(pick), self.focused)
                            .does("Edit this place. Double click or press Return to frame it").show(self.ui);
                        if hit.clicked || hit.opened {
                            self.did.push(Did::Flock(pick, hit.opened));
                        }
                    }
                }
            }
        }
        self.rest("level-flocks", found.len(), 2);
    }

    fn flock_areas(&mut self, app: &App) {
        let Some(volumes) = app.session.volumes() else { return };
        let used: BTreeSet<_> = app.session.flocks().iter()
            .filter_map(|f| usize::try_from(f.area).ok())
            .filter(|&i| i < volumes.triggers.len()).collect();
        let found: Vec<_> = used.iter().copied().filter(|&i| {
            !self.finding() || outliner::matches(self.find, "Areas", &volumes.caption(i), i)
        }).collect();
        let group = Group {
            key: "level-flock-areas", icon: Icon::Volume, words: "Areas", does: "Trigger boxes the flocks stay in",
            count: used.len(), found: found.len(), unread: false, shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        for &i in self.few(group.key, &found) {
            let hit = Row::new(&format!("level-flock-area-{i}"), &volumes.caption(i)).icon(Icon::Volume)
                .tree(2, None).selected(app.session.selected_volume() == Some(i), self.focused)
                .does("Open this area in Volume").show(self.ui);
            if hit.clicked || hit.opened {
                self.did.push(Did::Take(WorldTool::Volume));
                self.did.push(Did::Link(links::End::Volume(i)));
            }
        }
        self.rest(group.key, found.len(), 2);
    }

    fn squads(&mut self, app: &App) {
        let ui = self.ui;
        let Some(state) = app.session.encounters() else { return };
        let names: Vec<String> = state.now.squads.iter().map(|s| s.name()).collect();
        let here = |i| app.bsp_now().is_some() && app.encounter_bsp(SquadTarget::Squad(i)) == app.bsp_now();
        let found: Vec<usize> = (0..names.len()).filter(|&i| (!app.bsp_only() || here(i))
            && (!self.finding() || outliner::matches(self.find, "Squads", &names[i], i))).collect();
        let group =
            Group { key: "squads", icon: Icon::Squad, words: "Squads", does: "The characters that fight together", count: names.len(), found: found.len(), unread: false, shown: None };
        let Some((true, _)) = self.group(&group) else { return };
        for &i in self.few("squads", &found) {
            let on = matches!(app.encounters.selected, Some(SquadTarget::Squad(s) | SquadTarget::Start(s, _)) if s == i);
            let starts = state.now.squads[i].starts.len();
            // The row has no room for the structure's name and the count, as
            // it is drawn. The name is the BSP column's, and said on hover.
            let note = starts.to_string();
            let does = super::squads::structure(app, SquadTarget::Squad(i)).map_or_else(
                || "Squad, and how many places it starts from".to_owned(),
                |name| format!("Squad, and how many places it starts from. In {name}"),
            );
            let id = format!("squad-{i}");
            let named = Named::Squad(i);
            if self.name_row(named, &id) {
                continue;
            }
            let at = links::End::Squad(i);
            let hit = Row::new(&id, &names[i])
                .icon(Icon::Squad)
                .link_handle(self.links.source(at))
                .note(&note)
                .tree(2, None)
                .selected(on, self.focused)
                .does(&does)
                .show(ui);
            self.links.row(ui, at, &id, &names[i], &hit);
            self.land(&id);
            if hit.clicked {
                self.did.push(Did::Squad(i));
            }
            let mut rename = hit.rename;
            if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                rename |= rename_menu(ui, "squad-rename", "Changes the name scripts call the squad");
            }
            if rename {
                self.level.naming = Some(Draft::new(named, &names[i]));
            }
        }
        self.rest("squads", found.len(), 2);
    }

    fn linked_scripts(&mut self, links: &[links::Link]) {
        let scripts: Vec<_> = links.iter().filter(|link| matches!(link.target, links::End::Script(_)))
            .filter(|link| !self.finding() || outliner::matches(self.find, "Scripts", &link.name, 0)).collect();
        if scripts.is_empty() {
            return;
        }
        let group = Group {
            key: "level-linked-scripts", icon: Icon::Script, words: "Scripts",
            does: "Compiled definitions that name the picked squad",
            count: scripts.len(), found: scripts.len(), unread: false, shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        for link in scripts {
            let links::End::Script(item) = link.target else { continue };
            let id = format!("level-script-{item:?}");
            let hit = Row::new(&id, &link.name).tree(2, None).icon(Icon::Script)
                .does("Opens this definition in Scripts").show(self.ui);
            self.links.row(self.ui, link.target, &id, &link.name, &hit);
            if hit.clicked || hit.opened {
                self.did.push(Did::Link(link.target));
            }
        }
    }

    fn brushes(&mut self, app: &App) {
        let ui = self.ui;
        let Some(doc) = app.blockout.doc().filter(|_| app.blockout.on) else { return };
        let found: Vec<usize> = (0..doc.brushes.len()).filter(|i| !self.finding() || outliner::matches(self.find, "Block-out", &doc.brushes[*i].id, *i)).collect();
        let shown = app.layers.visible(LayerId::Blockout);
        let group = Group {
            key: "blockout",
            icon: Icon::Building,
            words: "Block-out",
            does: "The plain shapes the level is drawn with first",
            count: doc.brushes.len(),
            found: found.len(),
            unread: false,
            shown: Some(shown),
        };
        let Some((open, hit)) = self.group(&group) else { return };
        if hit.trail {
            self.did.push(Did::Show(vec![LayerId::Blockout], !shown));
        }
        if !open {
            return;
        }
        for &i in self.few("blockout", &found) {
            let brush = &doc.brushes[i];
            let on = app.blockout.selected.as_deref() == Some(brush.id.as_str());
            let note = format!("{} \u{d7} {} \u{d7} {}", brush.size[0], brush.size[1], brush.size[2]);
            if Row::new(&format!("brush-{}", brush.id), &brush.id)
                .icon(Icon::Building)
                .note(&note)
                .tree(2, None)
                .selected(on, self.focused)
                .does("Block-out shape")
                .show(ui)
                .clicked
            {
                self.did.push(Did::Brush(brush.id.clone()));
            }
        }
        self.rest("blockout", found.len(), 2);
    }

    /// The build of the bots' ground.
    #[cfg(feature = "native")]
    fn build_row(&mut self, actions: &mut Vec<Action>) {
        let (note, off) = match self.ground {
            GroundState::NoMap => ("", Some("Open a level first")),
            GroundState::Never => ("not built", None),
            GroundState::Building => ("building\u{2026}", Some("It is being built")),
            GroundState::Current => ("built", None),
            GroundState::Stale(_) => ("out of date", None),
            GroundState::Failed => ("failed: see the log", None),
        };
        if Row::new("bot-ground-build", "Build it")
            .icon(Icon::Play)
            .note(note)
            .tree(2, None)
            .off(off)
            .does("Works out where bots can walk in this level")
            .show(self.ui)
            .clicked
        {
            actions.push(Action::BuildGround);
        }
    }

    /// What the bots' ground is built from, and the build of it.
    fn goals(&mut self, app: &App, actions: &mut Vec<Action>) {
        let ui = self.ui;
        let Some(scenario) = app.session.scenario() else { return };
        let labels = scenario.flag_labels();
        let found: Vec<_> = LabelKind::ALL.into_iter().filter(|k| !self.finding() || outliner::matches(self.find, "Bot ground", k.title(), 0)).collect();
        let group = Group {
            key: "bot-ground",
            icon: Icon::Bot,
            words: "Bot ground",
            does: "Where bots walk, hold and attack in the game types with no carrier",
            // The goals placed; a search counts the kinds it finds.
            count: if self.finding() { LabelKind::ALL.len() } else { labels.len() },
            // Each kind has its row, with a way to place one, so the group
            // opens in a level with none placed.
            found: if self.finding() { found.len() } else { labels.len().max(1) },
            unread: false,
            shown: None,
        };
        let Some((true, _)) = self.group(&group) else { return };
        #[cfg(feature = "native")]
        self.build_row(actions);
        for kind in found {
            let mine: Vec<usize> = labels.iter().filter(|(_, l)| l.kind == kind).map(|(i, _)| *i).collect();
            let key = format!("goal-{}", kind.text());
            let open = self.finding() || self.level.open.contains(&key);
            let note = mine.len().to_string();
            let hit = Row::new(&key, kind.title())
                .icon(Icon::Flag)
                .note(&note)
                .tree(2, Some(open))
                .trail_on_hover(Icon::Add, "Place one", "Puts one where you click in the picture")
                .show(ui);
            if hit.trail {
                self.did.push(Did::Label(kind));
            } else if hit.clicked || hit.fold.is_some() {
                self.level.fold(&key, hit.fold.unwrap_or(!open));
            }
            if !open {
                continue;
            }
            for i in mine {
                let entry = (BlockKind::NetgameFlags, i);
                let words = match scenario.flag_label(i) {
                    Some(l) if l.kind.has_phase() => format!("{} {i}, phase {}", kind.text(), l.phase),
                    _ => format!("{} {i}", kind.text()),
                };
                let hit = Row::new(&format!("goal-{i}"), &words)
                    .icon(Icon::Flag)
                    .tree(3, None)
                    .selected(app.session.is_selected(entry), self.focused)
                    .does(kind.title())
                    .show(ui);
                if hit.opened {
                    actions.push(Action::FocusSelected);
                } else if hit.clicked {
                    self.level.seen = Some(entry);
                    actions.push(Action::Select(Some(entry)));
                }
            }
        }
    }
}

/// The right-click menu of a ready-made structure.
/// One of several that are selected answers for all of them.
fn structure_rows(ui: &Ui, app: &App, actions: &mut Vec<Action>, id: u32) {
    let all = app.session.is_stood_selected(id) && app.session.selected_stoods().count() > 1;
    if MenuRow::new("structure-go", "Go to it").icon(Icon::Target).does("Brings it to the middle of the picture").key(Bound::Shell(Command::Frame)).show(ui) {
        actions.extend([Action::SelectStructure(Some(id)), Action::FocusSelected]);
    }
    if MenuRow::new("structure-copy", "Duplicate").icon(Icon::Duplicate).does("Stands another one beside it").key(Bound::Shell(Command::Duplicate)).show(ui) {
        actions.push(Action::Stand(if all { StandAction::DuplicatePicked } else { StandAction::Duplicate(id) }));
    }
    menu::rule(ui);
    if MenuRow::new("structure-remove", "Delete").icon(Icon::Delete).does("Takes it out of the level").key(Bound::Shell(Command::Delete)).danger().show(ui) {
        actions.push(Action::Stand(if all { StandAction::RemovePicked } else { StandAction::Remove(id) }));
    }
}

/// The ways to a new volume.
fn rename_menu(ui: &Ui, id: &str, tip: &str) -> bool {
    MenuRow::new(id, "Rename").icon(Icon::Label).does(tip).key(Bound::Own("F2")).show(ui)
}

fn volume_rows(ui: &Ui, app: &App, actions: &mut Vec<Action>, did: &mut Vec<Did>) {
    let trigger = app.session.volume_add_refusal(VolumeKind::Trigger);
    let kill = trigger.clone().or_else(|| app.session.volume_add_refusal(VolumeKind::Kill));
    if MenuRow::new("new-volume-draw", "Draw a trigger volume").icon(Icon::Volume).does("Drag it out in the picture").off(trigger.as_deref()).show(ui) {
        did.push(Did::Take(WorldTool::Volume));
    }
    if MenuRow::new("new-volume", "New trigger volume").icon(Icon::Volume).does("Puts one where the camera looks").off(trigger.as_deref()).show(ui) {
        actions.push(Action::AddVolume { frame: None, kill: false });
    }
    if MenuRow::new("new-volume-kill", "New kill volume").icon(Icon::Volume).does("Puts one where the camera looks: what goes in dies").off(kill.as_deref()).show(ui) {
        actions.push(Action::AddVolume { frame: None, kill: true });
    }
}

impl Level {
    fn fold(&mut self, key: &str, open: bool) {
        if open {
            self.open.insert(key.to_owned());
        } else {
            self.open.remove(key);
        }
    }

    /// Open the way to what was selected elsewhere, once, and ask for its
    /// row to be in view.
    fn follow(&mut self, app: &App) {
        let tool = app.world_tool();
        if self.seen_tool != tool {
            self.seen_tool = tool;
            let groups: &[&str] = match tool {
                WorldTool::Event | WorldTool::Squad => &["squads", "level-events"],
                WorldTool::Creature => &["level-flocks"],
                WorldTool::Fog | WorldTool::Sky => &["level-sky"],
                WorldTool::Volume => &["volumes"],
                _ => &[],
            };
            self.open.extend(groups.iter().map(|key| (*key).to_owned()));
        }
        let now = app.session.selected();
        if now != self.seen {
            self.seen = now;
            if let (Some((kind, i)), Some(scenario)) = (now, app.session.scenario()) {
                self.open.insert(kind.name().to_owned());
                if i >= FEW && kind != BlockKind::NetgameEquipment {
                    self.whole.insert(kind.name().to_owned());
                }
                if let Some(group) = placement_fold(scenario, kind, i) {
                    let fold = fold_id(kind.name(), group);
                    if scenario.block(kind).len() > FEW {
                        self.whole.insert(fold.clone());
                    }
                    self.open.insert(fold);
                }
                self.to = Some(address((kind, i)));
            }
        }
        let structure = app.session.selected_stood().map(|s| s.id);
        if structure != self.seen_structure {
            self.seen_structure = structure;
            if structure.is_some() {
                self.open.extend(["level-structure", "level-pieces"].map(String::from));
            }
            self.to = structure.map(|id| format!("structure-{id}")).or(self.to.take());
        }
        let camera = app.cinematics.point.filter(|_| app.world_tool() == WorldTool::Camera);
        if camera != self.seen_camera {
            self.seen_camera = camera;
            if let Some(index) = camera {
                self.open.insert("level-cameras".into());
                self.to = Some(format!("level-camera-{index}"));
            }
        }
        let volume = app.session.selected_volume();
        if volume != self.seen_volume {
            self.seen_volume = volume;
            if let Some(i) = volume {
                self.open.insert("volumes".to_owned());
                if i >= FEW {
                    self.whole.insert("volumes".to_owned());
                }
                self.to = Some(format!("volume-{i}"));
            }
        }
        let squad = match links::End::selected(app) {
            Some(links::End::Squad(i)) => Some(i),
            _ => None,
        };
        if squad != self.seen_squad {
            self.seen_squad = squad;
            if let Some(i) = squad {
                self.open.insert("squads".into());
                self.whole.insert("squads".into());
                self.to = Some(format!("squad-{i}"));
            }
        }
        if self.to.is_some() {
            self.open.insert("level-root".into());
        }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if Tool::new("level-home", Icon::Home, "The whole level", "Moves back until all of it is in the picture").key(Bound::Shell(Command::FrameAll)).show(ui) {
            cx.actions.push(Action::FrameAll);
        }
        bar::next(ui);
        let off = (parts::count(cx.app) == 0).then_some("Select something first");
        if Tool::new("level-target", Icon::Target, "Go to what is selected", "Brings it to the middle of the picture").key(Bound::Shell(Command::Frame)).off(off).show(ui)
        {
            cx.actions.push(Action::FocusSelected);
        }
        bar::next(ui);
        if Tool::new("level-show", Icon::Show, "Show", "Chooses what is marked in the picture").more().show(ui) {
            menu::open_below(ui, "##level-layers", false);
        }
        if let Some(_menu) = menu::popup(ui, "##level-layers") {
            super::view::show_rows(cx);
        }
        bar::gap(ui);
        let filter = Tool::new("level-short", Icon::Filter, "Filter", "Chooses which groups to show and how to group similar things").more();
        if let Some(hit) = filter.answer(ui) {
            menu::open_below(ui, "##level-filter", hit == ToolHit::More && ui.is_mouse_down(MouseButton::Left));
        }
        if let Some(_menu) = menu::popup(ui, "##level-filter") {
            if MenuRow::new("level-folds", "Select box").icon(Icon::Group).does("Drag over placement rows to select them").check(self.box_select).show(ui) {
                self.box_select = !self.box_select;
            }
            if MenuRow::new("level-nonempty", "Only what the level has").does("Leaves out the kinds with nothing in them").check(self.short).show(ui) {
                self.short = !self.short;
            }
            if MenuRow::new("level-group", "One row for the same things").does("Puts many of one thing under one row").check(self.folds).show(ui) {
                self.folds = !self.folds;
            }
        }
    }

    fn add(cx: &mut Cx<'_, '_>, did: &mut Vec<Did>) {
        let ui = cx.ui;
        let add = Tool::new("level-add", Icon::Add, "Add", "Puts something new in the level").more();
        if let Some(hit) = add.answer(ui) {
            let held = hit == ToolHit::More && ui.is_mouse_down(MouseButton::Left);
            menu::open_below(ui, "##level-add-list", held);
        }
        if let Some(_list) = menu::popup(ui, "##level-add-list") {
            menu::group(ui, "Place in the picture");
            if let Some(kind) = super::place::kinds(cx) {
                did.push(Did::Copy(kind, None));
            }
            menu::rule(ui);
            volume_rows(ui, cx.app, cx.actions, did);
        }
    }

    /// The level itself, and what it has one of.
    fn heads(&mut self, ui: &Ui, app: &App, focused: bool, did: &mut Vec<Did>) {
        let sky = app.world_tool() == WorldTool::Sky;
        let mood = sky && app.sky_list.tab == SkyTab::Mood;
        let said = app.mood_said().unwrap_or_default();
        let row = Row::new("level-mood", "Mood").icon(Icon::Colour).tree(1, None).selected(mood, focused).note(&said);
        if row.does("One pick for the whole look of the level: the Mood tab").show(ui).clicked {
            did.push(Did::Sky(SkyTab::Mood));
        }
        // A row under it is the picked one while its tab is worked in.
        let under = self.open.contains("level-sky") && match app.sky_list.tab {
            SkyTab::Mood => false,
            SkyTab::Weather => falls(app).is_some(),
            SkyTab::Clouds | SkyTab::Air => true,
            SkyTab::Sky => false,
        };
        let hit = Row::new("level-sky", "Sky and weather")
            .icon(Icon::Sky)
            .tree(1, Some(self.open.contains("level-sky")))
            .selected(sky && !under && !mood, focused)
            .note(&app.weather_said().unwrap_or_default())
            .does("The weather, the time of day, the sky, the clouds and the air: takes the Sky tool")
            .show(ui);
        if let Some(open) = hit.fold {
            self.fold("level-sky", open);
        } else if hit.clicked {
            did.push(if app.sky_list.tab == SkyTab::Mood { Did::Sky(SkyTab::Weather) } else { Did::Take(WorldTool::Sky) });
        }
        if self.open.contains("level-sky") {
            let tab = |tab: SkyTab| sky && app.sky_list.tab == tab;
            if let Some(name) = falls(app) {
                let row = Row::new("level-falls", name).icon(Icon::Rain).tree(2, None).selected(tab(SkyTab::Weather), focused);
                if row.does("What falls, how much of it, and what goes with it: the Weather tab").show(ui).clicked {
                    did.push(Did::Sky(SkyTab::Weather));
                }
            }
            let row = Row::new("level-clouds", "Clouds").icon(Icon::Sky).tree(2, None).selected(tab(SkyTab::Clouds), focused);
            if row.does("What kind they are, how many and how they blow: the Clouds tab").show(ui).clicked {
                did.push(Did::Sky(SkyTab::Clouds));
            }
            let (fog, far) = (app.world_tool() == WorldTool::Fog, super::fog::sight_words(app));
            if Row::new("level-fog", "Fog")
                .icon(Icon::Fog)
                .note(&far)
                .tree(2, None)
                .selected(fog || tab(SkyTab::Air), focused)
                .does("How far one sees, and the wind: the Air tab, which has the way to the Fog tool")
                .show(ui)
                .clicked
            {
                did.push(Did::Sky(SkyTab::Air));
            }
            super::fog::under_the_level(ui, app, fog, |id| did.push(Did::Mist(id)));
        }
        // The tool of the structure is not in the browser.
        let shown = app.layers.visible(LayerId::Structure);
        let faces = if app.areas.rendered.cached().is_some_and(|l| l.len() > 1) {
            app.areas.rendered.label()
        } else {
            format!("{} faces", crate::ui::kit::words::thousands(app.structure_faces()))
        };
        let on = app.world.structure;
        #[cfg(not(feature = "native"))]
        let does = "The ground, walls and roofs the level is made of";
        #[cfg(feature = "native")]
        let does = match on {
            true => "A press on the ground or a wall picks that part of it. Press again to stop",
            false => "The ground, walls and roofs the level is made of. Press to pick parts of it in the picture",
        };
        let row = Row::new("level-structure", "Structure").icon(Icon::Mesh).note(&faces).tree(1, Some(self.open.contains("level-structure"))).dim(!shown).selected(on, focused).does(does);
        let row = if shown {
            row.eye(true, "Hide", "Leaves it out of the picture")
        } else {
            row.eye(false, "Show again", "Puts it back in the picture")
        };
        let hit = row.show(ui);
        if let Some(open) = hit.fold {
            self.fold("level-structure", open);
            return;
        }
        if hit.trail {
            did.push(Did::Show(vec![LayerId::Structure], !shown));
            return;
        }
        #[cfg(feature = "native")]
        if hit.clicked {
            did.push(Did::Structure(!on));
        }
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, did: &mut Vec<Did>) {
        let ui = cx.ui;
        self.visible.clear();
        let world = cx.app.session.world_rev();
        if self.named_world != world {
            self.naming = None;
            self.rename_offer = None;
            self.linked = None;
            self.link_targets.clear();
            self.sweep = None;
            self.named_world = world;
            self.box_select = false;
            self.had_pieces = false;
        }
        // What is built into the level shows with it, and the package that has
        // it can be read after the level is.
        let pieces = !cx.app.session.stood().is_empty();
        if pieces && !self.had_pieces {
            self.open.extend(["level-structure", "level-pieces"].map(String::from));
        }
        self.had_pieces = pieces;
        #[cfg(feature = "native")]
        let ground = cx.app.ground_state();
        let find = cx.app.filter.trim().to_owned();
        cx.app.desk_mut().paths_follow();
        let cameras = cx.app.level_cameras();
        let events = cx.app.rules.opened.then(|| cx.app.events_now());
        let picked = links::End::selected(cx.app);
        if matches!(picked, Some(links::End::Squad(_))) {
            cx.app.sync_scripts();
        }
        let links = picked.map_or_else(Vec::new, |at| links::read(cx.app, at, events.as_deref()));
        let marked = picked.filter(|at| at.handle(cx.app, &links));
        if picked != self.linked {
            self.linked = picked;
            self.link_targets.clear();
        }
        let targets: BTreeSet<_> = links.iter().map(|link| link.target).collect();
        for &target in targets.difference(&self.link_targets) {
            match target {
                    links::End::Placement((kind, i)) => {
                        let key = kind.name().to_owned();
                        self.open.insert(key.clone());
                        self.whole.insert(key);
                        if let Some(scenario) = cx.app.session.scenario()
                            && let Some(kind_fold) = placement_fold(scenario, kind, i)
                        {
                            let fold = fold_id(kind.name(), kind_fold);
                            self.open.insert(fold.clone());
                            self.whole.insert(fold);
                        }
                    }
                    links::End::Volume(_) => {
                        self.open.insert("volumes".into());
                        self.whole.insert("volumes".into());
                        self.open.extend(VOLUME_USES.map(|(_, key, _, _)| key.to_owned()));
                    }
                    links::End::Squad(_) => {}
                    links::End::Event(_) => {
                        self.open.insert("level-events".into());
                        self.whole.insert("level-events".into());
                    }
                    links::End::Script(_) => {
                        self.open.insert("level-linked-scripts".into());
                    }
            }
        }
        self.link_targets.clone_from(&targets);
        let event_areas = events.as_deref().filter(|_| self.open.contains("volumes") || !find.is_empty())
            .map(event_volume_labels).unwrap_or_default();
        if find.is_empty() {
            let open = self.open.contains("level-root");
            let name = cx.app.session.map_name().map_or_else(|| "This level".to_owned(), |map| cx.app.name_of_map(map));
            let hit = crate::ui::screens::parts::inset(ui, Pad { top: space::GROUP, ..Pad::default() }, |_| {
                let _bold = words::push_bold(ui);
                Row::new("level-root", &name).icon(Icon::Level).tree(0, Some(open)).does("The level that is open").show(ui)
            });
            if let Some(next) = hit.fold.or_else(|| hit.clicked.then_some(!open)) {
                self.fold("level-root", next);
            }
            if !self.open.contains("level-root") {
                self.sweep = None;
                return;
            }
        }
        if cx.app.scenario_bsps().len() > 1 {
            let tip = Tip::new("Only this BSP", "Limit placements, triggers and squads to the current part of the level").key(Bound::Focused("Enter"));
            crate::ui::screens::parts::inset(ui, Pad { left: space::EDGE, ..Pad::default() }, |_| {
                crate::ui::kit::button::check(ui, "level-only-bsp", &tip, &mut cx.app.areas.rendered.only, false, None);
            });
        }
        let key = (world, cx.app.session.markers_rev(), cx.app.bsp_now());
        if cx.app.bsp_only() && self.classified != Some(key) {
            self.here = cx.app.session.markers().iter()
                .filter(|m| cx.app.bsp_at(m.position) == key.2)
                .map(|m| (m.block, m.index)).collect();
            self.classified = Some(key);
        }
        if find.is_empty() {
            self.heads(ui, cx.app, cx.focused, did);
        }
        let origin = Area::here(ui, cx.room).corners().0;
        let view = selection::window(ui);
        let sweep = self.sweep.take().map(|mut sweep| {
            let follow = sweep.follow(ui);
            (sweep, follow)
        });
        let swept = matches!(&sweep, Some((_, Follow::Box { .. } | Follow::Cancelled)));
        let box_rect = match &sweep {
            Some((sweep, Follow::Box { point, done })) => {
                if !done {
                    selection::scroll(ui, *point, view);
                }
                let start = [origin[0] + sweep.from[0], origin[1] + sweep.from[1]];
                Some(selection::bounds(start, selection::clamp(*point, view)))
            }
            _ => None,
        };
        let structure = !find.is_empty() || self.open.contains("level-structure");
        let parts = if structure { cx.app.structure_parts() } else { None };
        let app = &*cx.app;
        let mut tree = Tree {
            ui,
            #[cfg(feature = "native")]
            ground,
            level: &mut *self,
            find: &find,
            focused: cx.focused,
            unused: Vec::new(),
            links: Links::new(format!("level-links-{world}"), marked),
            any: false,
            did: Vec::new(),
            origin,
            swept,
            box_rect,
            inside: BTreeSet::new(),
            renamed: None,
        };
        if let Some((sweep, Follow::Waiting)) = &sweep {
            tree.level.sweep = Some(sweep.clone());
        }
        let tool = app.world_tool();
        if tool == WorldTool::Event {
            tree.events(app, events.as_deref());
        }
        if structure {
            tree.rooms(app, parts.as_deref(), cx.actions);
            tree.structures(app, cx.actions);
            tree.materials(parts.as_deref());
            tree.textures(app);
        }
        if app.world_tool() == WorldTool::Camera {
            tree.cameras(app, &cameras);
        }
        if app.path_tool.on {
            tree.paths(app);
        }
        tree.ground(app);
        tree.waters(app);
        if tool == WorldTool::Creature {
            tree.flocks(app);
            tree.flock_areas(app);
        }
        if matches!(tool, WorldTool::Squad | WorldTool::Event) {
            tree.squads(app);
        }
        if matches!(tool, WorldTool::Volume | WorldTool::Event) {
            tree.volumes(app, cx.actions, &event_areas);
        }
        if matches!(tool, WorldTool::Volume | WorldTool::Squad) {
            tree.events(app, events.as_deref());
        }
        for kind in KINDS {
            tree.placements(app, cx.actions, kind);
        }
        if !app.path_tool.on {
            tree.paths(app);
        }
        if app.world_tool() != WorldTool::Camera {
            tree.cameras(app, &cameras);
        }
        if !matches!(tool, WorldTool::Squad | WorldTool::Event) {
            tree.squads(app);
        }
        if !matches!(tool, WorldTool::Volume | WorldTool::Event) {
            tree.volumes(app, cx.actions, &event_areas);
        }
        if tool != WorldTool::Creature {
            tree.flocks(app);
        }
        if !matches!(tool, WorldTool::Volume | WorldTool::Squad | WorldTool::Event) {
            tree.events(app, events.as_deref());
        }
        tree.cinematics(app);
        tree.brushes(app);
        tree.goals(app, cx.actions);
        tree.linked_scripts(&links);
        tree.unused_rows(app, cx.actions);
        tree.links.draw(|at| targets.contains(&at));
        if let Some(asked) = tree.links.land(ui, |from, to| links::edit(app, from, to)) {
            match asked {
                Ok(action) => cx.actions.push(action),
                Err(why) => crate::ui::toast::stay(why),
            }
        }
        let any = tree.any;
        did.append(&mut tree.did);
        let inside = std::mem::take(&mut tree.inside);
        let renamed = tree.renamed.take();
        drop(tree);
        if selection::pressed(ui, [Area::here(ui, cx.room).corners().0, view[1]]) {
            let point = ui.io().mouse_pos();
            let from = [point[0] - origin[0], point[1] - origin[1]];
            self.sweep = Some(Drag::new(ui, from, app.session.selection()));
        }
        if let Some((sweep, follow)) = sweep {
            if matches!(follow, Follow::Box { done: true, .. } | Follow::Cancelled) {
                self.box_select = false;
            }
            let all = match follow {
                Follow::Waiting | Follow::Click => None,
                Follow::Cancelled => Some(sweep.before),
                Follow::Box { done, .. } => {
                    let base = sweep.before.iter().copied().collect();
                    let all = selection::primary_first(sweep.mode.apply(&base, inside), sweep.before.first().copied());
                    if !done {
                        self.sweep = Some(sweep);
                        if let Some(rect) = box_rect {
                            selection::paint(view, rect);
                        }
                    }
                    Some(all)
                }
            };
            if let Some(all) = all.filter(|all| *all != app.session.selection()) {
                self.anchor = all.first().copied();
                self.seen = self.anchor;
                cx.actions.push(Action::SelectMany(all));
                crate::perf::keep_drawing("Level selection");
            }
        }
        // The row draws from the old document. Apply its rename after the
        // tree has finished reading that document, and keep a refused draft.
        if let Some((named, name)) = renamed {
            let count = named.script_rename()
                .map_or(Ok(0), |(kind, index)| cx.app.preview_script_rename(kind, index, &name)
                    .map(|references| references.total()));
            if count != Ok(0) {
                self.rename_offer = Some(RenameOffer {
                    named, name, count, placement: cx.app.session.placement_rev(), error: None,
                });
            } else {
                self.apply_rename(cx.app, named, name);
            }
        }
        self.offer_script_rename(cx);
        // A row that is not drawn cannot be brought into view.
        self.to = None;
        let room = [cx.room[0], 5.0 * size::ROW];
        if !any
            && !find.is_empty()
            && feedback::empty(ui, "level-none", Icon::Search, "Nothing by that name", "Try a tag's name, or a number", Some(("Clear", "Empties the search")), room)
        {
            cx.app.filter.clear();
        }
        drag::scroll_near_edge(ui);
    }

    fn apply_rename(&mut self, app: &mut App, named: Named, name: String) {
        match app.perform(named.set(name), false) {
            Ok(_) => self.naming = None,
            Err(why) => {
                if let Some(draft) = self.naming.as_mut() {
                    draft.refuse(why.to_string());
                }
            }
        }
    }

    fn offer_script_rename(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(mut offer) = self.rename_offer.take() else { return };
        let Some((kind, index)) = offer.named.script_rename() else { return };
        let mut open = true;
        let mut rename_only = false;
        Dialog::new("Rename###level-name-references").show(cx.ui, &mut open, |dialog| {
            let stale = (offer.placement != cx.app.session.placement_rev())
                .then_some("The level changed. Cancel and open Rename again");
            dialog.body(|| {
                match &offer.count {
                    Ok(count) => {
                        let word = if *count == 1 { "reference" } else { "references" };
                        dialog.ask(
                            "Update the script references?",
                            &format!("Renaming to {} changes {count} script {word}. Undo takes the name and the script edits back together.", offer.name),
                        );
                    }
                    Err(why) => dialog.ask("Script references are unavailable", why),
                }
                if let Some(why) = &offer.error {
                    dialog.error(why);
                }
                if let Some(why) = stale {
                    dialog.error(why);
                }
            });
            let only = Button::new("level-rename-only", "Rename only", "Changes the level name alone").off(stale);
            let off = stale.or_else(|| offer.count.as_ref().err().map(String::as_str));
            match dialog.actions("level-rename-scripts", "Update scripts", false, off, Some(only)) {
                Some(Foot::Does) => match cx.app.rename_with_scripts(kind, index, &offer.name) {
                    Ok(_) => true,
                    Err(why) => {
                        offer.placement = cx.app.session.placement_rev();
                        offer.error = Some(why);
                        false
                    }
                },
                Some(Foot::Other) => {
                    rename_only = true;
                    true
                }
                Some(Foot::Leaves) => true,
                None => false,
            }
        });
        if rename_only {
            self.apply_rename(cx.app, offer.named, offer.name);
        } else if open {
            self.rename_offer = Some(offer);
        } else {
            self.naming = None;
        }
    }

    fn select_visible(&mut self, cx: &mut Cx<'_, '_>, height: f32) {
        if self.sweep.is_some() {
            return;
        }
        let ui = cx.ui;
        let io = ui.io();
        let command = io.key_ctrl() || io.key_super();
        let current = cx.app.session.selected();
        let clicked = self.cursor.take();
        let entry = if let Some(entry) = clicked {
            self.seen = Some(entry);
            entry
        } else {
            if cx.page != Page::World || self.visible.is_empty() || ui.is_any_item_active()
                || !ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS)
                || interact::text_active(ui) || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
                || crate::ui::kit::touch::posed().is_some()
            {
                return;
            }
            if command && !io.key_shift() && !io.key_alt() && ui.is_key_pressed_with_repeat(Key::A, false) {
                self.anchor = self.visible.first().copied();
                cx.actions.push(Action::SelectMany(self.visible.clone()));
                return;
            }
            let at = self.visible.iter().position(|&e| Some(e) == current);
            let Some(to) = interact::list_step(ui, at, self.visible.len(), (height / size::TREE_ROW) as usize) else { return };
            self.visible[to]
        };
        let extend = io.key_shift() && !command;
        let anchor = self.anchor.filter(|&e| cx.app.session.is_selected(e)).or(current);
        let order = if extend {
            self.visible.iter().filter_map(|&(kind, i)| (kind == entry.0).then_some(i)).collect()
        } else {
            Vec::new()
        };
        cx.actions.push(match outliner::click(entry, command, extend, anchor, &order) {
            outliner::Click::One(e) => {
                self.anchor = Some(e);
                Action::Select(Some(e))
            }
            outliner::Click::Toggle(e) => {
                self.anchor = Some(e);
                Action::ToggleSelect(e)
            }
            outliner::Click::Many(all) => {
                self.anchor = anchor;
                Action::SelectMany(all)
            }
        });
    }
}

/// What falls out of the level's sky now.
fn falls(app: &App) -> Option<&'static str> {
    let (weather, hour) = (&app.level_sky()?.weather, app.sky_hour());
    let amounts = [&weather.rain.amount, &weather.snow.amount, &weather.ash.amount];
    let [rain, snow, ash] = amounts.map(|amount| sky_edit::day::at(amount, hour));
    if ash > rain.max(snow) {
        return Some("Ash");
    }
    if snow > rain {
        return Some("Snow");
    }
    (rain > 0.0).then_some("Rain")
}

/// Do what the tree asked for.
fn apply(cx: &mut Cx<'_, '_>, did: Did) {
    let app = &mut *cx.app;
    let take = |app: &mut App, tool: WorldTool| {
        if let Err(why) = app.take_world_tool(tool) {
            app.info(why);
            return false;
        }
        true
    };
    match did {
        Did::Link(target) => links::visit(cx, target),
        Did::Show(ids, on) => {
            for id in ids {
                app.layers.set(id, on);
            }
        }
        Did::Kind(kind, true) => app.layers.unhide(kind),
        Did::Kind(kind, false) => app.layers.set(LayerId::Placement(kind), false),
        #[cfg(feature = "native")]
        Did::Structure(on) => {
            if let Err(why) = app.work_on_structure(on) {
                app.info(why);
            }
        }
        Did::Pool(id) => {
            if take(app, WorldTool::Water) {
                app.pool_pick(Some(id));
            }
        }
        Did::Water(id) => {
            if take(app, WorldTool::Water) {
                app.water.select_placed(Some(id));
            }
        }
        Did::BuiltIn(id) => {
            if take(app, WorldTool::Water)
                && let Err(why) = app.water_select_builtin(&id)
            {
                app.info(why);
            }
        }
        Did::Textures => {
            if let Err(why) = app.level_textures() {
                app.info(why);
            }
        }
        Did::Material(id) => cx.actions.push(Action::OpenDoc(Doc::Tag(id))),
        Did::Take(tool) => {
            take(app, tool);
        }
        Did::Sky(tab) => {
            if let Err(why) = app.sky_act(&SkyAction::Show(tab)) {
                app.info(why);
            }
        }
        Did::Mist(id) => {
            if take(app, WorldTool::Fog) {
                app.fog.placing.pick(id);
            }
        }
        Did::Camera(index, through) => {
            if let Err(why) = app.pick_level_camera(index, through) {
                app.info(why);
            }
        }
        Did::RemovePath(id, keep) => {
            let removed = if keep { app.path_bake(&id) } else { app.desk_mut().path_remove(&id) };
            if let Err(why) = removed {
                app.error(why);
            }
        }
        Did::Path(id, frame) => {
            if !take(app, WorldTool::Path) {
                return;
            }
            if app.path_tool.id != id && let Err(why) = app.desk_mut().path_select(id.as_deref()) {
                app.error(why);
                return;
            }
            if frame {
                let mut bounds = scenario_edit::geometry::Bounds::EMPTY;
                for p in app.path_tool.doc.line() {
                    bounds.add(p);
                }
                if !bounds.is_empty() {
                    let camera = app.session.camera_mut();
                    camera.target = bounds.center();
                    camera.distance = (bounds.radius() * 1.25 / (0.5 * camera.fov_y).sin().max(0.01)).max(1.0);
                    camera.exact = None;
                }
            }
        }
        Did::Flock(pick, frame) => {
            if take(app, WorldTool::Creature) {
                cx.actions.push(Action::Creature(crate::app::CreatureAction::Select(Some(pick))));
                if frame {
                    cx.actions.push(Action::Creature(crate::app::CreatureAction::Frame(pick)));
                }
                if matches!(pick, crate::app::creatures::Pick::Flock(_)) {
                    cx.show_pane("flocks");
                }
            }
        }
        Did::Event(i) => super::events::follow(cx, i, None),
        Did::Cinematic(name) => {
            use crate::app::{CinematicAction, level_tab::LevelTab};
            if app.choose_level_tab(LevelTab::Cinematics) {
                cx.actions.push(Action::Cinematic(CinematicAction::NewForm(None)));
                cx.actions.push(Action::Cinematic(CinematicAction::Select(name)));
            }
        }
        Did::Squad(i) => {
            if take(app, WorldTool::Squad) {
                cx.actions.push(Action::Encounter(EncounterAction::Select(Some(SquadTarget::Squad(i)))));
            }
        }
        Did::Brush(id) => app.blockout_pick(&id),
        // The World takes Place for a copy that is armed (`World::settle`).
        Did::Copy(kind, Some(like)) => cx.studio.viewport.arm_place(kind, Some(like)),
        Did::Copy(kind, None) => {
            if take(app, WorldTool::Place) {
                app.world.piece = Some(world_tool::block_piece(kind));
            }
        }
        Did::Label(kind) => {
            cx.studio.viewport.disarm();
            cx.studio.viewport.placing_label = Some(kind);
        }
    }
}

impl SharedPane for Level {
    fn pane(&self) -> Pane {
        Pane::new("level", "Level", Icon::Level, Place::Left).size(size::LEFT.0)
    }

    /// Every page has it while a level is open.
    fn beside(&self, app: &App, _: Page) -> bool {
        app.session.is_open()
    }

    /// In front beside the level's own pages, and an effect placed in it.
    fn leads(&self, app: &App, page: Page) -> bool {
        matches!(page, Page::World | Page::Cinematics | Page::Sky)
            || matches!(page, Page::Tag | Page::Doc(crate::app::Doc::Tag(_)))
                && app.drawn_link().is_some_and(|link| crate::app::frame::tab_of(&link.address, &link.lens) == "effect")
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Outliner);
        let mut did = Vec::new();
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |bar| {
            bar::pane_bar(ui, "level-more", bar.width(), size::PANE_MENU, |end, _| match end {
                bar::End::Left => self.tools(cx),
                bar::End::Right => Self::add(cx, &mut did),
            });
        });
        let tip = Tip::new("Search", "Finds things by their name, their tag or their number").key(Bound::Shell(Command::SearchLeft));
        pane.search(|search| {
            interact::find_here(ui, interact::Panel::Outliner);
            field::search(ui, "find-in-level", tip, "Search this level (⌘;)", &mut cx.app.filter, search.width());
        });
        // What stands in the way of a tree: a level being read, one that
        // could not be.
        #[cfg(feature = "native")]
        let ready = crate::ui::states::panel(ui, cx.app, crate::app::panel_state::Panel::Scene);
        #[cfg(not(feature = "native"))]
        let ready = true;
        if ready && cx.app.session.scenario().is_some() {
            self.follow(cx.app);
            pane.fill(|body| {
                crate::ui::kit::row::Rows::default().actions().links().scroll(ui, "##level-rows", body.size(), || self.rows(cx, &mut did));
                self.select_visible(cx, body.height());
            });
        }
        for asked in did {
            apply(cx, asked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_placements_fold_without_hiding_single_names() {
        let names = ["offending_palm_01", "offending_palm_19", "gate_1", "gate", "gate_", "_01", "gate_1a"];
        let rows = outliner::folds(&[0, 1, 2, 3, 4, 5, 6], |i| series(names[i]));
        assert_eq!(rows[0], (Some("offending_palm"), vec![0, 1]));
        assert_eq!(rows[1], (Some("gate"), vec![2]));
        assert!(rows[2..].iter().all(|(key, group)| key.is_none() && group.len() == 1));
        let tag = map::TagId(7);
        assert_ne!(fold_id("scenery", Fold::Tag(tag)), fold_id("scenery", Fold::Series("gate")));
    }

    #[test]
    fn every_kind_that_is_placed_has_its_group() {
        for block in scenario_edit::layout::BLOCKS {
            assert_eq!(KINDS.iter().filter(|k| k.0 == block.kind).count(), 1, "{}", block.kind.name());
        }
    }

    #[test]
    fn multiplayer_folds_show_vehicles_before_weapons_and_pickups() {
        use items::Kind::*;
        assert!(Vehicle < Weapon && Weapon < Grenade && Grenade < Powerup);
    }

    #[test]
    fn level_filter_hides_empty_groups_and_keeps_items_and_unread_counts() {
        assert!(!Level::default().short);
        let short = true;
        let mut group = Group {
            key: "weapons", icon: Icon::Weapon, words: "Weapons", does: "",
            count: 0, found: 0, shown: None, unread: false,
        };
        assert!(!group.visible(false, short));
        assert!(group.visible(false, false));
        group.count = 6;
        assert!(group.visible(false, short));
        assert!(!group.visible(true, short));
        group.count = 0;
        group.unread = true;
        assert!(group.visible(false, short));
    }

    #[test]
    fn a_placement_is_carried_by_an_address_that_reads_back() {
        let entry = (BlockKind::StartingLocations, 12);
        assert_eq!(entry_of(&address(entry)), Some(entry));
        assert_eq!(entry_of("tag:scen:rock"), None);
        assert_eq!(entry_of("place:nothing:1"), None);
    }
}
