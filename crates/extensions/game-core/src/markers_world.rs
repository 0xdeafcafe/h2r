//! Forge's game type markers, drawn as a world-line source
//! (docs/formats/game-markers/gametype-markers.md, "The game"). The monitor shows a marker
//! for each spawn, flag, hill, teleporter, item spawner and ground label of
//! the session: the shape [`game_markers`] makes for it, in the team's
//! colour, with the game type's other things faded, a distance fade, a
//! budget of [`BUDGET`] markers a view and a label over the near ones.
//!
//! The driver turns the session's things into [`Entry`]s ([`entries`]) every
//! few ticks and [`publish`]es them. The render owner's capture ([`Source`])
//! orders them by the eye's distance, builds the lines of the nearest
//! ([`draw`]) and keeps what it drew for `render.markers`.
//!
//! Each entry draws one of its marker's two forms
//! (docs/formats/game-markers/gametype-marker-forms.md, "When a form shows"): with the
//! monitor on, the edit form, its play form's parts at full strength and
//! the edit-only parts at [`EDIT_ALPHA`]; its plate stands on its post
//! turned about the upright to face the eye and scaled with the distance
//! ([`plate`]).
//!
//! A running game's rules script shows the walls of the areas it names
//! (`show_area`, docs/formats/game-markers/gametype-markers.md, "In a script"):
//! the rules runtime publishes them ([`publish_walls`]) and the same
//! source draws each alone, with no pip and no label ([`draw_walls`]),
//! whether or not a Forge session has markers.
//!
//! Incursion's destinations arrive after the map census. The private
//! host supplies their current objectives through [`publish_incursion`].
//! They join the same play forms and live walls for a frame.
//!
//! A running rules script shows a flag's marker the same way
//! (`show_marker`): the runtime publishes its play form in the script's
//! team colour ([`publish_script`]), over the one the map shows for the
//! same flag.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::{MarkerRow, MarkersParams, RpcError, code, method};
use forge::tool::{Show, in_game};
use forge::{Endpoint, GroundProblem, PlacedMarker, Thing, ThingKind, Value};
use game_markers::form::{EDIT_ALPHA, PLATE, icon_scale};
use game_markers::{
    Area, Form, Item, Kind, LINE_ALPHA, Line, Marker, Mesh, Palette, Part, Place, Shape, SpawnUse, Tint,
    Tri,
};
use serde_json::{Value as Json, json};

/// The most markers a view draws; the nearest are kept.
pub const BUDGET: usize = 256;
/// A marker is at full strength to here, in world units, and gone at the
/// second.
pub const FADE: (f32, f32) = (40.0, 60.0);
/// An area's wall fades over this range.
pub const AREA_FADE: (f32, f32) = (80.0, 120.0);
/// A marker's label shows within this distance.
pub const LABEL_RANGE: f32 = 20.0;
/// The alpha factor of a marker of another game type.
pub const OTHER_GAME: f32 = 0.25;
/// A label the last ground build could not honour.
pub const PROBLEM: [f32; 3] = [1.0, 90.0 / 255.0, 0.0];
/// A marker under the reticle.
pub const SELECTED: [f32; 3] = [1.0, 1.0, 1.0];
/// How far over a marker's top its label sits, in world units.
const LABEL_LIFT: f32 = 0.15;
const TEAM_NAMES: [&str; 8] = [
    "Red", "Blue", "Yellow", "Green", "Purple", "Orange", "Brown", "Pink",
];

/// What colours a marker besides its kind and team.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// A ground label the last build could not honour.
    Problem,
}

/// One marker the session has, where it stands and what it is called.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The thing it stands for; a problem has none. The aimed and held
    /// things are drawn selected.
    pub id: Option<Endpoint>,
    /// `render.markers`' `thing`.
    pub name: String,
    pub marker: Marker,
    pub place: Place,
    pub tone: Tone,
    /// A thing of another game type, shown while the tool shows all.
    pub other_game: bool,
    /// The text over it: "Red spawn", "Hill 2".
    pub label: String,
    /// The path is still in hand and has a dashed closing edge.
    pub draft_path: bool,
    /// Which of the marker's forms draws: the edit form in Forge.
    pub form: Form,
    /// The number on its plate: a hill's, a territory's or a site's,
    /// counted from 1.
    pub number: Option<u32>,
}

/// What the markers are made from.
pub struct Facts<'a> {
    /// The monitor is on; with it off there are no markers.
    pub monitor: bool,
    pub things: &'a [Thing],
    pub ground: &'a [PlacedMarker],
    pub labels: &'a BTreeMap<Endpoint, forge_doc::Label>,
    pub areas: &'a BTreeMap<Endpoint, forge_doc::Area>,
    pub problems: &'a [GroundProblem],
    /// The session's game type, as `Tool::game`.
    pub game: Option<i32>,
    pub show: Show,
}

fn field<'a>(thing: &'a Thing, name: &str) -> Option<&'a Value> {
    thing
        .fields
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v)
}

fn int(thing: &Thing, name: &str) -> Option<i64> {
    match field(thing, name)? {
        Value::Int(n) => Some(*n),
        _ => None,
    }
}

/// A team field as a team: 0 to 7; neutral, none and the rest are none.
fn team_of(thing: &Thing) -> Option<u8> {
    int(thing, "team")
        .and_then(|t| u8::try_from(t).ok())
        .filter(|t| *t < 8)
}

/// What an item spawner makes, from its item's tag group.
fn item_class(thing: &Thing) -> Item {
    match field(thing, "item") {
        Some(Value::Tag(Some(key))) => match key.group.as_str() {
            "vehc" | "vehi" => Item::Vehicle,
            "weap" => Item::Weapon,
            _ if key.path.to_ascii_lowercase().contains("weapon") => Item::Weapon,
            _ => Item::Equipment,
        },
        _ => Item::Equipment,
    }
}

/// `render.markers`' name of a thing: its block and index, or the add op.
pub fn thing_name(id: Endpoint) -> String {
    match id.identity() {
        Endpoint::Base { block, index, .. } => format!("{}:{index}", block.name()),
        Endpoint::Added(op) => format!("added:{op}"),
    }
}

/// The text over a marker.
fn label_of(kind: &Kind, team: Option<u8>, number: Option<i32>) -> String {
    if matches!(kind, Kind::Hill(_)) {
        return format!("Hill {}", number.map_or(1, |n| n + 1));
    }
    let what = kind.name().replace('_', " ");
    match team.and_then(|t| TEAM_NAMES.get(usize::from(t))) {
        Some(team) => format!("{team} {what}"),
        None => {
            let mut chars = what.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        }
    }
}

/// Where a marker of `kind` at `at` facing `yaw` stands: a box area turns
/// with its marker, as Studio draws it and `Area::contains_turned` scores
/// it; any other area (a circle, a sphere, a path, whose points are
/// offsets on the world's axes) lies on the world's axes; a kind with no
/// area faces `yaw`.
pub fn place_of(kind: &Kind, at: [f32; 3], yaw: f32) -> Place {
    match kind.area() {
        Some(area) => area_place(area, at, yaw),
        None => Place::facing(at, yaw),
    }
}

fn area_place(area: &Area, at: [f32; 3], yaw: f32) -> Place {
    match area.shape {
        Shape::Box { .. } => Place::facing(at, yaw),
        _ => Place::facing(at, 0.0),
    }
}

/// The number a kind's plate shows of its flag's `number` (from 0): one
/// more, and a hill with none is Hill 1, as its label says.
fn plate_number(kind: &Kind, number: Option<i32>) -> Option<u32> {
    if !kind.numbered() {
        return None;
    }
    match (kind, number) {
        (_, Some(n)) => u32::try_from(n).ok().map(|n| n + 1),
        (Kind::Hill(_), None) => Some(1),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn entry(
    id: Option<Endpoint>,
    name: String,
    kind: Kind,
    team: Option<u8>,
    number: Option<i32>,
    at: [f32; 3],
    yaw: f32,
    tone: Tone,
    other_game: bool,
) -> Entry {
    Entry {
        id,
        name,
        label: label_of(&kind, team, number),
        place: place_of(&kind, at, yaw),
        number: plate_number(&kind, number),
        marker: Marker::new(kind, team),
        tone,
        other_game,
        draft_path: false,
        form: Form::Edit,
    }
}

/// Every marker of the session: one for each thing a marker stands for,
/// one hill for a hill's corners, one for each ground label placed and
/// each problem. A thing of another game type is left out while the tool
/// shows this game type's, and marked while it shows all. None with the
/// monitor off.
pub fn entries(f: &Facts<'_>) -> Vec<Entry> {
    if !f.monitor {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut hills: BTreeMap<i32, Vec<&Thing>> = BTreeMap::new();
    for t in f.things {
        let ground_label = t.block == forge::BlockKind::NetgameFlags
            && f.labels.get(&t.id.identity()).is_some_and(|label| {
                forge::GroundLabel::of(&label.text).is_some()
            });
        let other_game = !ground_label && !in_game(t, f.game);
        if other_game && f.show == Show::ThisGameType {
            continue;
        }
        // A ground label's flag is drawn as its label, below.
        if let Endpoint::Added(op) = t.id.identity()
            && f.ground.iter().any(|m| m.id == op)
        {
            continue;
        }
        let mut area = f.areas.get(&t.id.identity()).map(forge_doc::Area::marker_area);
        let mut number = None;
        let kind = match t.kind {
            ThingKind::Object | ThingKind::Piece => continue,
            ThingKind::StartingPoint => Kind::Spawn(SpawnUse::Respawn),
            ThingKind::ItemSpawner => Kind::Item(item_class(t)),
            ThingKind::Goal | ThingKind::Teleporter => {
                let Some(label) = forge::flag_label(t, f.labels) else {
                    continue;
                };
                number = label.number;
                if label.text == "hill_corner" {
                    if let Some(area) = area.take() {
                        Kind::Hill(area)
                    } else {
                        hills.entry(number.unwrap_or(0)).or_default().push(t);
                        continue;
                    }
                } else {
                    match Kind::of_label(&label.text) {
                        Some(kind) => kind,
                        None => continue,
                    }
                }
            }
        };
        let kind = match area {
            Some(area) => kind.with_area(area),
            None => kind,
        };
        out.push(entry(
            Some(t.id),
            thing_name(t.id),
            kind,
            team_of(t),
            number,
            t.frame.position,
            t.frame.rotation[0],
            Tone::Normal,
            other_game,
        ));
    }
    for (number, corners) in hills {
        let points: Vec<[f32; 3]> = corners.iter().map(|t| t.frame.position).collect();
        let whole = (corners.len() >= 3)
            .then(|| Area::of_hill(&points))
            .flatten();
        let other_game = corners.iter().all(|t| !in_game(t, f.game));
        let hill = |t: &Thing, at: [f32; 3], area: Area| {
            entry(
                Some(t.id),
                thing_name(t.id),
                Kind::Hill(area),
                team_of(t),
                Some(number),
                at,
                0.0,
                Tone::Normal,
                other_game,
            )
        };
        match whole {
            Some((centre, area)) => out.push(hill(corners[0], centre, area)),
            None => {
                for t in &corners {
                    out.push(hill(t, t.frame.position, Area::default()));
                }
            }
        }
    }
    let problem_at = |p: [f32; 3]| {
        f.problems
            .iter()
            .any(|q| q.position.map(f32::to_bits) == p.map(f32::to_bits))
    };
    for m in f.ground {
        if problem_at(m.frame.position) {
            continue;
        }
        let Some(kind) = Kind::of_label(m.label.text()) else {
            continue;
        };
        let kind = match f.areas.get(&Endpoint::Added(m.id)) {
            Some(area) => kind.with_area(area.marker_area()),
            None => kind,
        };
        let team = m.label.has_team().then_some(m.team);
        out.push(entry(
            Some(Endpoint::Added(m.id)),
            thing_name(Endpoint::Added(m.id)),
            kind,
            team,
            m.number,
            m.frame.position,
            m.frame.rotation[0],
            Tone::Normal,
            false,
        ));
    }
    for p in f.problems {
        let Some(kind) = Kind::of_label(&p.label) else {
            continue;
        };
        out.push(entry(
            None,
            format!("problem:{}", p.label),
            kind,
            None,
            None,
            p.position,
            0.0,
            Tone::Problem,
            false,
        ));
    }
    out
}

/// The markers of the last **Generate nav**'s problems
/// (docs/tools/forge-nav/forge-nav.md, "The overlay"), in the problem tone: a start
/// off the mesh as a spawn, a teleporter end as that end, a solid left out
/// as a cover mark. Each is named `nav:` and its subject.
pub fn nav_problems(problems: &[forge::NavProblem]) -> Vec<Entry> {
    problems
        .iter()
        .map(|p| {
            let kind = match p.kind.as_str() {
                "start_off_mesh" => Kind::Spawn(SpawnUse::Respawn),
                "teleporter_off_mesh" if p.what.ends_with("receiver") => Kind::TeleporterReceiver,
                "teleporter_off_mesh" => Kind::TeleporterSender,
                _ => Kind::Cover,
            };
            entry(
                None,
                format!("nav:{}", p.what),
                kind,
                None,
                None,
                p.position,
                0.0,
                Tone::Problem,
                false,
            )
        })
        .collect()
}

// ---- what the session publishes ----

#[derive(Clone, Default)]
#[cfg(any(feature = "gpu", test))]
struct Published {
    entries: Arc<Vec<Entry>>,
    aimed: Option<Endpoint>,
    held: Option<Endpoint>,
}

#[cfg(any(feature = "gpu", test))]
static PUBLISHED: Mutex<Option<Published>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static WALLS: Mutex<Vec<Wall>> = Mutex::new(Vec::new());
static WALLS_ACTIVE: AtomicBool = AtomicBool::new(false);

/// An area's wall a running script shows in play
/// (docs/formats/game-markers/gametype-markers.md, "In a script"): the area round
/// its centre marker's place, in the colour of a team, or neutral.
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    /// `render.markers`' `thing`: the zone object, `zone:<hex>`.
    pub name: String,
    pub team: Option<u8>,
    pub at: [f32; 3],
    /// The centre marker's facing, which turns a box.
    pub yaw: f32,
    pub area: Area,
}

/// The walls the window draws from now on, in place of the last ones; none
/// when no script shows any.
pub fn publish_walls(walls: Vec<Wall>) {
    WALLS_ACTIVE.store(!walls.is_empty(), Ordering::Release);
    *WALLS.lock().unwrap_or_else(|e| e.into_inner()) = walls;
}

#[cfg(any(feature = "gpu", test))]
fn walls() -> Vec<Wall> {
    WALLS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Height either side of the control point that counts towards capture.
pub const INCURSION_HEIGHT_TOLERANCE: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IncursionKind {
    Hill,
    /// Zero-based like the territory number in the map census.
    Territory(u8),
    FlagStand,
    FlagReturn,
}

/// A control area on a live destination. The host chooses the team that
/// currently owns it, with `None` for a neutral marker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IncursionMarker {
    pub kind: IncursionKind,
    pub at: [f32; 3],
    pub team: Option<u8>,
    pub radius: f32,
}

impl IncursionMarker {
    /// Share the same outline and vertical clearance with the host's
    /// occupancy test. An actual flag pickup belongs to the carrier registry.
    pub fn area(&self) -> Area {
        Area {
            shape: Shape::Radius(self.radius),
            below: INCURSION_HEIGHT_TOLERANCE,
            above: INCURSION_HEIGHT_TOLERANCE,
        }
    }

    pub fn contains(&self, point: [f32; 3]) -> bool {
        self.area().contains(self.at, point)
    }

    #[cfg(any(feature = "gpu", test))]
    fn append(&self, entries: &mut Arc<Vec<Entry>>, walls: &mut Vec<Wall>) {
        let (kind, number) = match self.kind {
            IncursionKind::Hill => {
                // The live wall owns both the active floor and the textured
                // strip. A second Hill entry would draw another boundary.
                walls.push(Wall {
                    name: "incursion:hill".into(),
                    team: self.team,
                    at: self.at,
                    yaw: 0.,
                    area: self.area(),
                });
                return;
            }
            IncursionKind::Territory(n) => (Kind::Territory(self.area()), Some(i32::from(n))),
            IncursionKind::FlagStand => (Kind::FlagStand, None),
            IncursionKind::FlagReturn => (Kind::FlagReturn(self.area()), None),
        };
        let name = match number {
            Some(n) => format!("incursion:{}:{n}", kind.name()),
            None => format!("incursion:{}", kind.name()),
        };
        let mut mark = entry(None, name, kind, self.team, number, self.at, 0., Tone::Normal, false);
        mark.form = Form::Play;
        Arc::make_mut(entries).push(mark);
    }
}

/// Keep live markers separate from the map's play forms and script walls.
/// An empty update after a live set requests one final capture to retire
/// the render batch and the last `render.markers` report together.
#[derive(Default)]
struct IncursionLayer {
    markers: Mutex<Vec<IncursionMarker>>,
    active: AtomicBool,
}

impl IncursionLayer {
    fn publish(&self, markers: Vec<IncursionMarker>) {
        let mut current = self.markers.lock().unwrap_or_else(|e| e.into_inner());
        if *current != markers {
            *current = markers;
            self.active.store(true, Ordering::Release);
        }
    }

    #[cfg(any(feature = "gpu", test))]
    fn append(&self, entries: &mut Arc<Vec<Entry>>, walls: &mut Vec<Wall>) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let current = self.markers.lock().unwrap_or_else(|e| e.into_inner());
        if current.is_empty() {
            self.active.store(false, Ordering::Release);
        }
        for marker in current.iter() {
            marker.append(entries, walls);
        }
    }
}

static INCURSION: IncursionLayer = IncursionLayer {
    markers: Mutex::new(Vec::new()),
    active: AtomicBool::new(false),
};

/// Replace the host's current objectives. An empty set ends the encounter.
pub fn publish_incursion(markers: Vec<IncursionMarker>) {
    INCURSION.publish(markers);
}

/// The play forms a match draws (docs/formats/game-markers/gametype-marker-forms.md, "When
/// a form shows"): the flags the document shows, read from the loaded
/// map's census when the map was activated ([`refresh_play`]).
static PLAY: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
pub static PLAY_ACTIVE: AtomicBool = AtomicBool::new(false);
/// A map was activated and its play forms are not read yet.
pub static PLAY_STALE: AtomicBool = AtomicBool::new(false);

/// The play forms a running script shows (`show_marker`), in the order it
/// showed them.
static SCRIPT: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static SCRIPT_ACTIVE: AtomicBool = AtomicBool::new(false);

/// The marker of the flag `id` in its play form, in the colour of `team` or
/// neutral.
pub fn play_entry(id: Endpoint, kind: Kind, team: Option<u8>, number: Option<i32>, at: [f32; 3], yaw: f32) -> Entry {
    Entry {
        form: Form::Play,
        ..entry(Some(id), thing_name(id), kind, team, number, at, yaw, Tone::Normal, false)
    }
}

/// The play forms the running script shows from now on, in place of the
/// last ones; none when no script shows any.
pub fn publish_script(entries: Vec<Entry>) {
    SCRIPT_ACTIVE.store(!entries.is_empty(), Ordering::Release);
    *SCRIPT.lock().unwrap_or_else(|e| e.into_inner()) = entries;
}

/// The play entry of each netgame flag of `things` that is shown in play
/// (`LabelledThing::show`): the flag's marker in its play form, at
/// `flags`' position and facing by flag index (`engine::objectives`). A
/// flag with no position or no marker (a label with no kind; a hill's
/// corner, which has no area of its own) draws nothing, and so does any
/// other thing.
pub fn play_entries(things: &[forge_doc::LabelledThing], flags: &[([f32; 3], f32)]) -> Vec<Entry> {
    let mut out = Vec::new();
    for t in things {
        if t.block != forge::BlockKind::NetgameFlags || !t.show {
            continue;
        }
        let Some(&(at, yaw)) = flags.get(t.index as usize) else {
            continue;
        };
        let area = t.area.clone();
        let kind = if t.label.text == "hill_corner" {
            match area {
                Some(area) => Kind::Hill(area),
                None => continue,
            }
        } else {
            let Some(kind) = Kind::of_label(&t.label.text) else {
                continue;
            };
            match area {
                Some(area) => kind.with_area(area),
                None => kind,
            }
        };
        out.push(play_entry(Endpoint::base(t.block, t.index), kind, t.team, t.label.number, at, yaw));
    }
    out
}

/// A map was activated: its play forms are read again at the next frame
/// ([`refresh_play`]).
pub fn play_stale() {
    publish_incursion(Vec::new());
    PLAY_STALE.store(true, Ordering::Release);
}

/// The play forms a match draws from now on, in place of the last ones.
pub fn publish_play(entries: Vec<Entry>) {
    PLAY_ACTIVE.store(!entries.is_empty(), Ordering::Release);
    *PLAY.lock().unwrap_or_else(|e| e.into_inner()) = entries;
    PLAY_STALE.store(false, Ordering::Release);
}

/// Reads the play forms of the loaded map when a map was activated since
/// the last read: its census (`mode_hooks::census_things`, with the areas
/// record the map carries) and its flags' places. A scenario that is not
/// loaded yet leaves them to the next frame. True when it read them.
#[cfg(feature = "rules")]
pub fn refresh_play(m: &dyn guest_layout::GuestMemory) -> bool {
    if !PLAY_STALE.load(Ordering::Acquire) {
        return false;
    }
    if m.u32(guest_layout::points::SCENARIO.base).unwrap_or(0) == 0 {
        return false;
    }
    let Ok(things) = crate::mode_hooks::census_things(m) else {
        return false;
    };
    let facings = engine::objectives::netgame_flag_facings(m).unwrap_or_default();
    let flags: Vec<([f32; 3], f32)> = engine::objectives::netgame_flags(m)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, (at, _, _))| (at, facings.get(i).copied().unwrap_or(0.0)))
        .collect();
    publish_play(play_entries(&things, &flags));
    true
}

/// What a frame draws: the session's markers, or with none (no session, or
/// the monitor off) the play forms of the map and the running script's. A
/// flag both show is drawn once, as the script shows it.
#[cfg(any(feature = "gpu", feature = "testing", test))]
pub fn frame_entries(session: Arc<Vec<Entry>>) -> Arc<Vec<Entry>> {
    if !session.is_empty() {
        return session;
    }
    let script = SCRIPT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut entries = PLAY.lock().unwrap_or_else(|e| e.into_inner()).clone();
    entries.retain(|e| !script.iter().any(|s| s.id == e.id));
    entries.extend(script);
    Arc::new(entries)
}

/// The markers the window draws from now on, and the things aimed at and
/// held, which take priority over the other markers.
pub fn publish(entries: &Arc<Vec<Entry>>, aimed: Option<Endpoint>, held: Option<Endpoint>) {
    ACTIVE.store(!entries.is_empty(), Ordering::Release);
    #[cfg(any(feature = "gpu", test))]
    {
        *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Published {
            entries: entries.clone(),
            aimed,
            held,
        });
    }
    #[cfg(not(any(feature = "gpu", test)))]
    let _ = (aimed, held);
}

/// No session: nothing is drawn and nothing was drawn.
pub fn clear() {
    ACTIVE.store(false, Ordering::Release);
    #[cfg(any(feature = "gpu", test))]
    {
        *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Report::default();
}

#[cfg(any(feature = "gpu", test))]
fn published() -> Option<Published> {
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// ---- one view ----

/// One marker's lines for the window: one group, one colour. Its faces
/// are the native renderer's skin ([`gpu::batch`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// The play form's lines in their mesh colours.
    pub edges: Vec<Line>,
    /// The edit-only lines, already scaled by [`EDIT_ALPHA`].
    pub dim: Vec<Line>,
    /// The placed mesh's faces, with their alpha, faded as the marker is.
    pub tris: Vec<Tri>,
    pub anchor: [f32; 3],
    pub colour: [f32; 3],
    pub alpha: f32,
    /// The distance fade, or none for a selected marker.
    pub fade: Option<(f32, f32)>,
    pub label: Option<String>,
}

/// What a view drew, for `render.markers`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub shown: usize,
    pub hidden_by_budget: usize,
    pub markers: Vec<Shown>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub thing: String,
    pub kind: &'static str,
    pub team: Option<u8>,
    pub anchor: [f32; 3],
    pub lines: usize,
    pub faded: bool,
    pub form: Form,
    /// The icon on its plate; none for a wall and a volume.
    pub icon: Option<&'static str>,
    /// How much its plate is scaled with the eye's distance; none with no
    /// plate drawn.
    pub plate_scale: Option<f32>,
}

static LAST: Mutex<Report> = Mutex::new(Report {
    shown: 0,
    hidden_by_budget: 0,
    markers: Vec::new(),
});

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt()
}

/// How far an area's wall reaches from its centre marker.
fn reach(kind: &Kind) -> f32 {
    kind.area().map_or(0.0, reach_of)
}

fn reach_of(area: &Area) -> f32 {
    area.outline()
        .iter()
        .map(|p| p[0].hypot(p[1]))
        .fold(0.0, f32::max)
}

/// The groups of `walls` as seen from `eye`, and what they show for
/// `render.markers` (kind `wall`): each a live area
/// ([`game_markers::area_look::live`]: the wall and the active floor) in
/// its team's colour
/// (the neutral colour for none), fading over [`AREA_FADE`], with no label
/// and no pip, and not counted against [`BUDGET`] (a script shows at most
/// eight). A wall past its fade is not drawn. With no eye every wall draws.
pub fn draw_walls(walls: &[Wall], eye: Option<[f32; 3]>, palette: &Palette) -> (Vec<Group>, Vec<Shown>) {
    draw_walls_with(walls, eye, palette, false)
}

/// [`draw_walls`], with the hill's retail strip in place of the plain wall
/// when `textured` (the running map has the hill's look,
/// `native_render::markers_hill`): each wall that has a floor then draws
/// the active floor alone, and its strip comes from [`wall_strips`]. A
/// ball keeps its plain wall, and with no look every wall does.
pub fn draw_walls_with(
    walls: &[Wall],
    eye: Option<[f32; 3]>,
    palette: &Palette,
    textured: bool,
) -> (Vec<Group>, Vec<Shown>) {
    let mut groups = Vec::with_capacity(walls.len());
    let mut shown = Vec::with_capacity(walls.len());
    for w in walls {
        if eye.is_some_and(|eye| distance(eye, w.at) > AREA_FADE.1 + reach_of(&w.area)) {
            continue;
        }
        let colour = palette.colour(Tint::Team, w.team);
        let stripped = textured && !matches!(w.area.shape, Shape::Sphere(_));
        let mesh = if stripped {
            game_markers::area_look::floor(&w.area, game_markers::AreaState::Active, colour)
        } else {
            game_markers::area_look::live(&w.area, colour)
        };
        let mesh = mesh.placed(&area_place(&w.area, w.at, w.yaw));
        let top = mesh.bounds().map_or(w.at[2], |(_, max)| max[2]);
        let anchor = [w.at[0], w.at[1], top];
        let lines = mesh.lines.len();
        groups.push(Group {
            edges: mesh.lines,
            dim: Vec::new(),
            tris: mesh.tris,
            anchor,
            colour,
            alpha: LINE_ALPHA,
            fade: Some(AREA_FADE),
            label: None,
        });
        shown.push(Shown {
            thing: w.name.clone(),
            kind: WALL,
            team: w.team,
            anchor,
            lines,
            faded: false,
            form: Form::Play,
            icon: None,
            plate_scale: None,
        });
    }
    (groups, shown)
}

/// The retail strips of `walls` seen from `eye`
/// ([`game_markers::hill_strip`]), as one triangle list: each wall with a
/// floor, in its team's colour (the neutral colour for none), at full
/// intensity, its columns faded by the eye as Halo 2 fades them. A wall
/// [`draw_walls`] leaves out, or a strip the eye has faded out, adds
/// nothing.
pub fn wall_strips(walls: &[Wall], eye: Option<[f32; 3]>, palette: &Palette) -> Vec<game_markers::hill_strip::StripVertex> {
    use game_markers::hill_strip::{Ring, strip, triangles};
    let mut out = Vec::new();
    for w in walls {
        if eye.is_some_and(|eye| distance(eye, w.at) > AREA_FADE.1 + reach_of(&w.area)) {
            continue;
        }
        let Some(ring) = Ring::of(&w.area, &area_place(&w.area, w.at, w.yaw)) else {
            continue;
        };
        let colour = palette.colour(Tint::Team, w.team);
        out.extend(triangles(&strip(&ring, eye.map(|e| [e[0], e[1]]), colour, 1.0)));
    }
    out
}

/// `render.markers`' kind of a wall a script shows.
pub const WALL: &str = "wall";

/// The groups of `entries` as seen from `eye`, and the report of them.
/// Aimed things draw white and held things draw translucent. Both come first; the
/// rest are the ones within their fade range, the nearest `budget` of
/// them; the ones the budget leaves out are counted. With no eye the
/// entries keep their order and nothing is out of range.
pub fn draw(
    entries: &[Entry],
    pins: [&Option<Endpoint>; 2],
    eye: Option<[f32; 3]>,
    palette: &Palette,
    budget: usize,
) -> (Vec<Group>, Report) {
    let (seen, hidden) = visible(entries, pins, eye, budget);
    let mut groups = Vec::with_capacity(seen.len());
    let mut report = Report {
        shown: 0,
        hidden_by_budget: hidden,
        markers: Vec::with_capacity(seen.len()),
    };
    for (pin, d, e) in seen {
        let held = e.id.zip(*pins[1]).is_some_and(|(id, held)| id.identity() == held.identity());
        let colour = if pin && !held {
            SELECTED
        } else if e.tone == Tone::Problem {
            PROBLEM
        } else {
            e.marker.colour(palette)
        };
        let alpha = marker_alpha(e, held, pin);
        let shape = drawn(e, colour, eye);
        let (full, dim) = (shape.full.faded(alpha), shape.dim.faded(alpha));
        let top = full
            .bounds()
            .into_iter()
            .chain(dim.bounds())
            .map(|(_, max)| max[2])
            .reduce(f32::max)
            .unwrap_or(e.place.at[2]);
        let anchor = [e.place.at[0], e.place.at[1], top + LABEL_LIFT];
        let area = e.marker.kind.area().is_some();
        let near = eye.is_none() || d <= LABEL_RANGE;
        let lines = full.lines.len() + dim.lines.len();
        let mut tris = full.tris;
        tris.extend(dim.tris);
        groups.push(Group {
            edges: full.lines,
            dim: dim.lines,
            tris,
            anchor,
            colour,
            alpha: alpha * LINE_ALPHA,
            fade: (!pin).then_some(if area { AREA_FADE } else { FADE }),
            label: (pin || near).then(|| e.label.clone()),
        });
        report.markers.push(Shown {
            thing: e.name.clone(),
            kind: e.marker.kind.name(),
            team: e.marker.team,
            anchor,
            lines,
            faded: e.other_game,
            form: e.form,
            icon: e.marker.kind.icon().map(|i| i.name()),
            plate_scale: shape.plate_scale,
        });
    }
    report.shown = groups.len();
    (groups, report)
}

/// The pins and nearest entries share one budget across marker shapes and models.
fn visible<'a>(
    entries: &'a [Entry],
    pins: [&Option<Endpoint>; 2],
    eye: Option<[f32; 3]>,
    budget: usize,
) -> (Vec<(bool, f32, &'a Entry)>, usize) {
    let pinned = |e: &Entry| {
        e.id.is_some_and(|id| {
            pins.iter()
                .any(|p| p.is_some_and(|p| p.identity() == id.identity()))
        })
    };
    let mut seen: Vec<(bool, f32, &Entry)> = entries
        .iter()
        .filter_map(|e| {
            let d = eye.map_or(0.0, |eye| distance(eye, e.place.at));
            let pin = pinned(e);
            let end = if e.marker.kind.area().is_some() {
                AREA_FADE.1
            } else {
                FADE.1
            };
            (pin || d <= end + reach(&e.marker.kind)).then_some((pin, d, e))
        })
        .collect();
    seen.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
    let hidden = seen.len().saturating_sub(budget);
    seen.truncate(budget);
    (seen, hidden)
}

fn marker_alpha(e: &Entry, held: bool, pin: bool) -> f32 {
    if held {
        game_markers::look::HELD_ALPHA
    } else if e.other_game && !pin {
        OTHER_GAME
    } else {
        1.0
    }
}

#[cfg(any(feature = "gpu", test))]
/// Opacity left at `depth` world units from the eye: as the window's
/// per-line fade (1 up to the start, 0 from the end, linear between).
fn fade_factor(fade: Option<(f32, f32)>, depth: f32) -> f32 {
    match fade {
        Some((start, end)) if end > start => (1.0 - (depth - start) / (end - start)).clamp(0.0, 1.0),
        _ => 1.0,
    }
}

/// Poses for the object stage's layer-21 records, drawn only while the monitor
/// shows real spawn entries. Problem markers use their orange overlay alone.
#[cfg(feature = "gpu")]
pub fn spawn_holograms(eye: [f32; 3]) -> Vec<(Place, f32)> {
    published().map_or_else(Vec::new, |p| spawn_places(&p, eye, BUDGET))
}

#[cfg(any(feature = "gpu", test))]
fn spawn_places(p: &Published, eye: [f32; 3], budget: usize) -> Vec<(Place, f32)> {
    let is_spawn = |e: &Entry| {
        e.form == Form::Edit && matches!(e.marker.kind, Kind::Spawn(_)) && e.tone == Tone::Normal
    };
    if !p.entries.iter().any(is_spawn) {
        return Vec::new();
    }
    let (seen, _) = visible(&p.entries, [&p.aimed, &p.held], Some(eye), budget);
    seen.into_iter()
        .filter(|(_, _, e)| is_spawn(e))
        .filter_map(|(pin, d, e)| {
            // The monitor starts inside the player hologram. Fade just the
            // biped as we fly through it, keeping the ring and pick target.
            let near = ((d - 0.85) / 0.5).clamp(0., 1.);
            let held = e.id.zip(p.held).is_some_and(|(id, held)| id.identity() == held.identity());
            let alpha = near * marker_alpha(e, held, pin) * fade_factor((!pin).then_some(FADE), d);
            (alpha > 0.).then_some((e.place, alpha))
        })
        .collect()
}

/// One entry's lines and faces in the world, as seen from one eye.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// What draws at full strength: the play form's parts.
    pub full: Mesh,
    /// What draws at [`EDIT_ALPHA`]: the edit form's other parts, already
    /// faded so.
    pub dim: Mesh,
    /// The plate's scale ([`icon_scale`]), when a plate is drawn.
    pub plate_scale: Option<f32>,
}

/// What `e` draws in `colour` seen from `eye`
/// (docs/formats/game-markers/gametype-marker-forms.md, "When a form shows"). In the edit
/// form the play form's parts are [`Drawn::full`] and the rest dim; in
/// the play form only the play form draws. The plate ([`plate`]) goes
/// with the part it is in that kind's play form. A path still in hand
/// is its preview alone, with no plate.
pub fn drawn(e: &Entry, colour: [f32; 3], eye: Option<[f32; 3]>) -> Drawn {
    let kind = &e.marker.kind;
    if let Some(area) = kind.area().filter(|_| e.draft_path) {
        return Drawn {
            full: area.path_preview(colour).placed(&e.place),
            ..Drawn::default()
        };
    }
    let mut full = kind.mesh_in(Form::Play, colour).placed(&e.place);
    let mut dim = match e.form {
        Form::Edit => {
            // The edit form's team pips (`Marker::pips`), the team told
            // without its hue (docs/apps/studio/view-gameplay-objects.md, "Colour").
            let mut m = kind.edit_only(colour);
            m.extend(e.marker.pips(colour));
            m.placed(&e.place).faded(EDIT_ALPHA)
        }
        Form::Play => Mesh::default(),
    };
    let plate_in_play = kind.parts(Form::Play).has(Part::Plate);
    let sign = (e.form == Form::Edit || plate_in_play)
        .then(|| plate(e, colour, eye))
        .flatten();
    let plate_scale = sign.as_ref().map(|(_, scale)| *scale);
    match sign {
        Some((mesh, _)) if plate_in_play => full.extend(mesh),
        Some((mesh, _)) => dim.extend(mesh.faded(EDIT_ALPHA)),
        None => {}
    }
    Drawn {
        full,
        dim,
        plate_scale,
    }
}

/// Where `e`'s plate stands seen from `eye`, and its scale: on the
/// marker's post ([`Kind::plate_at`]), turned about the upright so its
/// face (the plate's +x) points at the eye, and scaled by
/// [`icon_scale`] of the eye's distance with its foot kept on the post.
/// With no eye, or the eye straight over it, it faces the marker's
/// front. `None` for a kind with no plate.
pub fn plate_place(e: &Entry, eye: Option<[f32; 3]>) -> Option<(Place, f32)> {
    let centre = e.place.point(e.marker.kind.plate_at()?);
    let front = e.place.forward[1].atan2(e.place.forward[0]);
    let (yaw, scale) = match eye {
        Some(eye) => {
            let (dx, dy) = (eye[0] - centre[0], eye[1] - centre[1]);
            let yaw = if dx.hypot(dy) > 1e-4 { dy.atan2(dx) } else { front };
            (yaw, icon_scale(distance(eye, centre)))
        }
        None => (front, 1.0),
    };
    let at = [centre[0], centre[1], centre[2] + PLATE * (scale - 1.0)];
    Some((Place::facing(at, yaw), scale))
}

/// `e`'s plate and icon in the world in `colour`, at [`plate_place`], and
/// its scale.
pub fn plate(e: &Entry, colour: [f32; 3], eye: Option<[f32; 3]>) -> Option<(Mesh, f32)> {
    let (place, scale) = plate_place(e, eye)?;
    let mesh = e.marker.kind.plate(e.number, colour)?;
    Some((mesh.scaled(scale).placed(&place), scale))
}

// ---- render.markers ----

/// `render.markers`' row of one marker.
pub fn row(m: &Shown) -> MarkerRow {
    MarkerRow {
        thing: m.thing.clone(),
        kind: m.kind.to_owned(),
        team: m.team,
        anchor: m.anchor,
        lines: m.lines,
        faded: m.faded,
        form: m.form.name().to_owned(),
        icon: m.icon.map(str::to_owned),
        plate_scale: m.plate_scale,
    }
}

/// `render.markers`' answer from `report`, the markers of `kind` and of
/// `form` only when one is asked for (the counts cover every marker).
pub fn report_json(report: &Report, kind: Option<&str>, form: Option<Form>) -> Json {
    let markers: Vec<MarkerRow> = report
        .markers
        .iter()
        .filter(|m| kind.is_none_or(|k| m.kind == k) && form.is_none_or(|f| m.form == f))
        .map(row)
        .collect();
    json!({
        "shown": report.shown,
        "hidden_by_budget": report.hidden_by_budget,
        "markers": markers,
    })
}

fn answer(params: Json, report: &Report) -> Result<Json, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    let p: MarkersParams = serde_json::from_value(params)
        .map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))?;
    if let Some(kind) = &p.kind {
        let mut names: Vec<&str> = Kind::samples().iter().map(Kind::name).collect();
        names.push(WALL);
        if !names.contains(&kind.as_str()) {
            return Err(RpcError::new(
                code::INVALID_PARAMS,
                format!("unknown marker kind `{kind}`; one of: {}", names.join(", ")),
            ));
        }
    }
    let form = match p.form.as_deref() {
        None => None,
        Some(name) => Some(Form::of_name(name).ok_or_else(|| {
            RpcError::new(
                code::INVALID_PARAMS,
                format!("unknown marker form `{name}`; one of: edit, play"),
            )
        })?),
    };
    Ok(report_json(report, p.kind.as_deref(), form))
}

/// `render.markers` (docs/extensions/agent/agent-api.md, "render.markers"): what the
/// last present drew of the game type markers.
pub fn add_method(agent: &agent::Agent) {
    agent.add_method(method::RENDER_MARKERS, Access::Read, |params| {
        answer(params, &LAST.lock().unwrap_or_else(|e| e.into_inner()))
    });
}

#[cfg(feature = "gpu")]
pub use gpu::{batch, register};
#[cfg(feature = "gpu")]
pub(crate) use gpu::{hill_look, hill_vertex, publish_editor_strips};

#[cfg(feature = "gpu")]
mod gpu {
    use guest_layout::GuestMemory;

    use super::*;
    use crate::world_lines::{ImageMarks, LineStyle, WorldLine, WorldLineSource};
    use gfx::world_lines::{Fade, LabelFace};

    /// Draws the markers while a Forge session has any.
    pub struct Source;

    /// The groups' faces and lines as the native renderer's batch
    /// (docs/formats/game-markers/gametype-markers.md, "The game"): each vertex's alpha is
    /// the group's, times its fade at the vertex's distance from `eye`
    /// (none: no fade). Lines keep their individual mesh colour and opacity.
    pub fn batch(groups: &[Group], eye: Option<[f32; 3]>) -> native_render::markers::Batch {
        let mut batch = native_render::markers::Batch::default();
        for g in groups {
            let fade = |at: [f32; 3]| eye.map_or(1.0, |eye| fade_factor(g.fade, distance(eye, at)));
            let with = |colour: [f32; 4], at: [f32; 3]| [colour[0], colour[1], colour[2], colour[3] * fade(at)];
            for t in &g.tris {
                batch.tris.extend(t.points.iter().zip(t.colours).map(|(&position, colour)| {
                    native_render::markers::Vertex {
                        position,
                        colour: with(colour, position),
                    }
                }));
            }
            for line in g.edges.iter().chain(&g.dim) {
                batch.lines.extend([line.a, line.b].map(|position| native_render::markers::Vertex {
                    position,
                    colour: with(line.colour, position),
                }));
            }
        }
        batch
    }

    /// A strip's vertex as the native renderer uploads it.
    pub(crate) fn hill_vertex(v: &game_markers::hill_strip::StripVertex) -> native_render::markers::HillVertex {
        native_render::markers::HillVertex { position: v.position, uv: v.uv, colour: v.colour }
    }

    /// The running map's hill look (`native_render::markers_hill`), read
    /// from its file once a map load; none when the map has no hill
    /// shader or it does not read, logged once with the cause.
    pub(crate) fn hill_look(guest: &dyn GuestMemory) -> Option<Arc<native_render::markers_hill::HillLook>> {
        static HILL: Mutex<Option<(u64, Option<Arc<native_render::markers_hill::HillLook>>)>> = Mutex::new(None);
        let generation = render_bridge::native_map_work::generation();
        let mut cached = HILL.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((g, look)) = cached.as_ref()
            && *g == generation
        {
            return look.clone();
        }
        let read = crate::health::loaded_map_name(guest)
            .map_err(|e| format!("the map's name does not read ({e:?})"))
            .and_then(|name| {
                let (mut map, mut files) =
                    crate::native_map::open(&name).map_err(|e| format!("map {name} does not open ({e})"))?;
                native_render::markers_hill::HillLook::read(&mut map, &mut files)
            });
        let look = match read {
            Ok(look) => Some(Arc::new(look)),
            Err(e) => {
                logging::warn_once!(target: "markers", "hill strip: {e}; hills draw in plain colour");
                None
            }
        };
        *cached = Some((generation, look.clone()));
        look
    }

    /// The strips of the areas an editor sent (`editor_glue`), drawn with
    /// the walls' in the map's hill look.
    static EDITOR_STRIPS: Mutex<Option<Arc<Vec<native_render::markers::HillVertex>>>> = Mutex::new(None);
    static EDITOR_STRIPS_ACTIVE: AtomicBool = AtomicBool::new(false);

    /// The editor's strips from now on, in place of the last; none (or an
    /// empty list) clears them.
    pub(crate) fn publish_editor_strips(strips: Option<Arc<Vec<native_render::markers::HillVertex>>>) {
        let strips = strips.filter(|s| !s.is_empty());
        let was = EDITOR_STRIPS_ACTIVE.swap(strips.is_some(), Ordering::AcqRel);
        if was || strips.is_some() {
            *EDITOR_STRIPS.lock().unwrap_or_else(|e| e.into_inner()) = strips;
        }
    }

    fn editor_strips() -> Option<Arc<Vec<native_render::markers::HillVertex>>> {
        if !EDITOR_STRIPS_ACTIVE.load(Ordering::Acquire) {
            return None;
        }
        EDITOR_STRIPS.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn register(host: &mut crate::Host) {
        host.add_world_line_source(Arc::new(Source));
    }

    /// The first world view's eye in the last frame's scene.
    fn eye() -> Option<[f32; 3]> {
        let scene = render_bridge::scene_step::last()?;
        scene
            .views
            .iter()
            .find(|v| v.key.kind == frame_scene::ViewKind::Game && v.key.view == 0)
            .map(|v| v.camera.position)
    }

    /// The map's team colours over the stand-ins.
    fn palette(guest: &dyn GuestMemory) -> Palette {
        let mut palette = Palette::default();
        for (n, slot) in palette.teams.iter_mut().enumerate() {
            if let Some(c) = crate::pad_lightbar::team_rgb(guest, n as u8) {
                *slot = c.map(|v| f32::from(v) / 255.0);
            }
        }
        palette
    }

    impl WorldLineSource for Source {
        fn active(&self) -> bool {
            let on = ACTIVE.load(Ordering::Acquire)
                || WALLS_ACTIVE.load(Ordering::Acquire)
                || INCURSION.active.load(Ordering::Acquire)
                || SCRIPT_ACTIVE.load(Ordering::Acquire)
                || PLAY_ACTIVE.load(Ordering::Acquire)
                || PLAY_STALE.load(Ordering::Acquire)
                || EDITOR_STRIPS_ACTIVE.load(Ordering::Acquire)
                || crate::forge_view::pieces_active();
            if !on {
                // Nothing to draw: the frame graph's batch goes too.
                native_render::markers::publish(None);
            }
            on
        }

        fn capture(&self, guest: &dyn GuestMemory) -> Option<Arc<dyn ImageMarks>> {
            let p = published().unwrap_or_default();
            #[cfg(feature = "rules")]
            refresh_play(guest);
            let mut entries = frame_entries(p.entries);
            let mut walls = walls();
            INCURSION.append(&mut entries, &mut walls);
            let (eye, palette) = (eye(), palette(guest));
            let (mut groups, mut report) = draw(&entries, [&p.aimed, &p.held], eye, &palette, BUDGET);
            // The running map's hill look, read once a map load; none
            // (logged once) draws the plain walls.
            let editor = editor_strips();
            let look = if walls.is_empty() && editor.is_none() { None } else { hill_look(guest) };
            let strips = if look.is_some() { wall_strips(&walls, eye, &palette) } else { Vec::new() };
            native_render::markers::publish_hill(look.clone());
            let (walls, shown) = draw_walls_with(&walls, eye, &palette, look.is_some());
            report.shown += walls.len();
            report.markers.extend(shown);
            groups.extend(walls);
            // The pending pieces, the ghost and the Block-out overlay.
            groups.extend(crate::forge_view::pieces_published());
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = report;
            // With the native renderer on, the frame graph draws the faces
            // and the lines (with their X-ray look); the window then draws
            // the labels alone, so no line is drawn twice. Off, or while
            // the graph is not drawing, the window draws the lines.
            let mut native = batch(&groups, eye);
            native.hill = strips.iter().map(hill_vertex).collect();
            if look.is_some() {
                native.hill.extend(editor.iter().flat_map(|s| s.iter().copied()));
            }
            native.hill_time = native_render::layer_pass::render_time(&crate::world_read::ReadMemory(guest));
            native_render::markers::publish(Some(native));
            if groups.is_empty() {
                return None;
            }
            let face = crate::superbounce_font::look(guest).face;
            let native_lines =
                native_render::markers::window_skips_lines(true, native_render::markers::drawn_recently());
            Some(Arc::new(Sample { groups, face, native_lines }))
        }
    }

    /// What the window's world-line pass draws of the markers.
    #[derive(Debug)]
    pub struct Sample {
        pub groups: Vec<Group>,
        pub face: LabelFace,
        /// The native renderer draws the lines: only the labels are left.
        pub native_lines: bool,
    }

    impl ImageMarks for Sample {
        fn lines(&self, visitor: &mut dyn FnMut(WorldLine<'_>)) {
            let style = |g: &Group, alpha: f32| LineStyle {
                width: 2.0,
                alpha,
                fade: g.fade.map(|(start, end)| Fade { start, end }),
                label_scale: 2.0,
                label_centered: true,
                label_face: self.face,
                ..LineStyle::default()
            };
            for g in &self.groups {
                if g.label.is_some() {
                    visitor(WorldLine {
                        edges: &[],
                        anchor: g.anchor,
                        color: g.colour,
                        dashed: false,
                        label: g.label.as_deref(),
                        style: style(g, g.alpha),
                    });
                }
                if self.native_lines {
                    continue;
                }
                for lines in [&g.edges, &g.dim] {
                    for run in lines.chunk_by(|a, b| a.colour == b.colour) {
                        let [red, green, blue, alpha] = run[0].colour;
                        let edges: Vec<_> = run.iter().map(|line| [line.a, line.b]).collect();
                        visitor(WorldLine {
                            edges: &edges,
                            anchor: g.anchor,
                            color: [red, green, blue],
                            dashed: false,
                            label: None,
                            style: style(g, alpha),
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod incursion_tests {
    use super::*;

    fn marker(kind: IncursionKind) -> IncursionMarker {
        IncursionMarker { kind, at: [100., -48., -4.], team: Some(1), radius: 3. }
    }

    #[test]
    fn incursion_hill_renders_the_same_area_that_counts_for_control() {
        let hill = marker(IncursionKind::Hill);
        let mut walls = Vec::new();
        let mut entries = Arc::new(Vec::new());
        hill.append(&mut entries, &mut walls);
        assert!(entries.is_empty());
        assert_eq!(walls.len(), 1);
        assert_eq!(walls[0].area, hill.area());
        assert!(hill.contains([103., -48., -2.5]));
        assert!(!hill.contains([103.01, -48., -4.]));
        assert!(!hill.contains([100., -48., -5.51]));
        let palette = Palette::default();
        let (floor, report) = draw_walls_with(&walls, None, &palette, true);
        assert_eq!(report[0].thing, "incursion:hill");
        assert_eq!(report[0].team, hill.team);
        assert!(!floor[0].tris.is_empty());
        assert!(!wall_strips(&walls, None, &palette).is_empty());
    }

    #[test]
    fn incursion_replaces_and_retires_play_forms_without_changing_map_markers() {
        let layer = IncursionLayer::default();
        let base = Arc::new(vec![entry(
            None, "map".into(), Kind::FlagStand, None, None, [0.; 3], 0., Tone::Normal, false,
        )]);
        let frame = || {
            let mut entries = Arc::clone(&base);
            layer.append(&mut entries, &mut Vec::new());
            entries
        };
        let territory = marker(IncursionKind::Territory(1));
        layer.publish(vec![territory]);
        let one = frame();
        assert_eq!(one[1].number, Some(2));
        assert_eq!(one[1].marker.kind, Kind::Territory(territory.area()));
        assert!(drawn(&one[1], [1.; 3], None).plate_scale.is_some());
        let plate = marker(IncursionKind::FlagReturn);
        layer.publish(vec![marker(IncursionKind::FlagStand), plate]);
        let two = frame();
        assert_eq!(two.len(), 3);
        assert_eq!(two[1].marker.kind, Kind::FlagStand);
        assert_eq!(two[2].marker.kind, Kind::FlagReturn(plate.area()));
        assert!(two[1..].iter().all(|e| e.form == Form::Play && e.id.is_none()));
        layer.publish(Vec::new());
        assert!(layer.active.load(Ordering::Acquire));
        assert!(Arc::ptr_eq(&frame(), &base));
        assert!(!layer.active.load(Ordering::Acquire));
        assert_eq!(base.len(), 1);
        assert_eq!(one.len(), 2);
    }
}
