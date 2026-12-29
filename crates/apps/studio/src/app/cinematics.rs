//! The Cinematics panel's document (docs/apps/studio/cinematics.md, slices 1
//! and 2): the open map's cutscenes, their timelines, and its camera
//! points as they are edited.
//!
//! A cutscene is a script whose own source takes the camera or frames a
//! cinematic (`hs::cinematic::Timeline::is_cinematic`). The rows come from
//! the Scripts tool's decompiled sources, so a map whose scripts do not
//! read lists none and says why. Each is timed with what the map says
//! ([`Facts`]): a camera or actor animation lasts its frame count, and a
//! sleep on `(camera_time)` or a constant global is counted, as Halo 2's
//! own cutscenes need. The camera points, cutscene flags and
//! titles are the scenario root's blocks (`hs::cinematic::level`), read
//! from the map with or without the scripts.
//!
//! A camera point edit rewrites the 24 bytes of its position and
//! orientation. The points as edited are diffed against the source's and
//! handed to the scenario session
//! ([`scenario_edit::Session::set_cinematic_changes`]), which counts them as
//! unsaved, writes them with the map and says them in the level's document,
//! so a package keeps them. The points' undo stack is the
//! shared camera keys' ([`KeyHistory`]): the points before each edit, one
//! step for a whole drag.
//!
//! Playing is the paired game's (`cinematic.play`, `cinematic.stop`,
//! [`game`]). Scrubbing is Studio's own: the
//! camera the timeline has at a tick ([`pose_at`]), shown through the Game
//! panel's free view.
//!
//! The shown cutscene is also read as a set piece ([`set_piece`]): shots,
//! actors, lines and calls. A shot retimed or added is a source edit of
//! the script, compiled into the map through the Scripts tool's compiler
//! ([`super::App::script_compile`]); a map whose scripts do not compile
//! here keeps the edit as the cutscene's draft
//! ([`CinematicsTool::pending`]) with why, shown on its timeline, named by
//! `cine.read` and listed with the unsaved edits until the compile goes
//! through. A shot's undo takes back its own compile, never a later one
//! made in the Scripts tool ([`ShotStep::compile`]).
//!
//! One history orders the point, shot and curve edits ([`history`]): the
//! page's Undo and Redo and Cmd-Z while the page is in front step it.

pub mod acts;
pub mod authored;
pub mod bsp;
pub mod curves;
pub(crate) mod disc;
#[cfg(feature = "native")]
mod game;
#[cfg(not(feature = "native"))]
#[path = "cinematics/no_game.rs"]
mod game;
pub mod history;
pub mod lanes;
pub mod line;
pub mod markers;
pub mod mouth;
pub mod named;
mod said;
#[cfg(feature = "native")]
pub mod seek;
#[cfg(not(feature = "native"))]
pub use game::seek;
pub mod set_piece;
pub mod sheet;
pub mod take;
pub mod timeline;
pub mod timeline_edit;
pub mod told;
pub(crate) mod troupe;
pub(crate) mod voices;
pub mod words;

use std::collections::BTreeMap;

use hs::cinematic::level::{self, CameraPoint, Flag, Title};
use hs::cinematic::{self, Form, Timeline};
use scenario_edit::geometry::Vec3;
use serde_json::json;

use super::art_reads::is_reading;
use super::camera_keys::KeyHistory;
use crate::camera::DEFAULT_FOV;
pub(crate) use crate::camera::camera_at;

/// The panel's sentence for a map none of whose scripts is a cutscene.
pub const NONE: &str = "None of this level's scripts takes the camera.";

/// The main menu's background flythrough: `mainmenu.map`'s continuous
/// script that walks the camera through `ui_path_01` to `ui_path_12`
/// (docs/apps/studio/cinematics.md, "The main menu").
pub const MENU_SCRIPT: &str = "mainmenu_flythrough";
/// The map that holds it, as the disc's map list names it.
pub const MENU_MAP: &str = "mainmenu";

/// One script that is a cutscene.
#[derive(Clone, Debug)]
pub struct Row {
    pub name: String,
    /// `startup`, `dormant`, `continuous`, `static`, `stub` or `command`.
    pub kind: String,
    pub timeline: Timeline,
    /// The cutscene flags its source names, once each, in order.
    pub flags: Vec<String>,
}

/// The scenario's cutscene blocks: as the source holds them, and the
/// camera points as they are now.
#[derive(Clone, Debug, Default)]
pub struct Level {
    /// The camera point block's virtual address (0 for an empty block).
    pub points_at: u32,
    source: Vec<CameraPoint>,
    pub points: Vec<CameraPoint>,
    pub flags: Vec<Flag>,
    pub titles: Vec<Title>,
    /// The objects its scripts call by name.
    pub named: Vec<named::Named>,
    /// The titles by name, with what they say.
    pub words: Vec<named::TitleWords>,
    /// What of the two did not read, and why.
    pub unread: Vec<String>,
    /// The points before each edit and before the drag in progress: the
    /// shared camera keys' history ([`KeyHistory`]).
    keys: KeyHistory<CameraPoint>,
}

impl Level {
    pub fn new(
        points_at: u32,
        points: Vec<CameraPoint>,
        flags: Vec<Flag>,
        titles: Vec<Title>,
    ) -> Self {
        Self {
            points_at,
            source: points.clone(),
            points,
            flags,
            titles,
            ..Self::default()
        }
    }

    /// The object the scripts call `name`.
    pub fn object(&self, name: &str) -> Option<&named::Named> {
        self.named.iter().find(|n| n.name.eq_ignore_ascii_case(name))
    }

    /// The title the scripts call `name`.
    pub fn title(&self, name: &str) -> Option<&named::TitleWords> {
        self.words.iter().find(|t| t.name.eq_ignore_ascii_case(name))
    }

    /// The point `name` names (without case).
    pub fn point(&self, name: &str) -> Option<usize> {
        self.points
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Whether point `index` differs from the source's.
    pub fn edited(&self, index: usize) -> bool {
        self.points.get(index) != self.source.get(index)
    }

    pub fn can_undo(&self) -> bool {
        self.keys.can().0
    }
    pub fn can_redo(&self) -> bool {
        self.keys.can().1
    }

    /// The points with `patches`, writes as [`Self::patches`] makes them,
    /// over them: a level opened from a package has some.
    fn laid(mut self, patches: &[(u32, Vec<u8>)]) -> Self {
        let stride = level::CAMERA_POINTS.1;
        for (address, bytes) in patches {
            let Some(at) = address.checked_sub(self.points_at).map(|at| at as usize) else { continue };
            let mut e = vec![0; level::POINT_POSITION];
            e.extend_from_slice(bytes);
            if at % stride == level::POINT_POSITION
                && let Some(p) = self.points.get_mut(at / stride)
                && let Some(placed) = CameraPoint::parse(&e)
            {
                (p.position, p.orientation) = (placed.position, placed.orientation);
            }
        }
        self
    }

    /// The writes that turn the source's points into these: each changed
    /// point's position and orientation, at its place in the block.
    pub fn patches(&self) -> Vec<(u32, Vec<u8>)> {
        let stride = level::CAMERA_POINTS.1;
        self.points
            .iter()
            .zip(&self.source)
            .enumerate()
            .filter(|(_, (now, was))| now != was)
            .map(|(i, (p, _))| {
                let mut e = vec![0u8; stride];
                p.place(&mut e);
                (
                    self.points_at + (i * stride + level::POINT_POSITION) as u32,
                    e[level::POINT_POSITION..].to_vec(),
                )
            })
            .collect()
    }
}

/// Why an edit or a call did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The request is wrong: a point or a cutscene that is not there, a
    /// value that is not finite.
    Params(String),
    /// The request is fine and the editor will not: no map, no scripts,
    /// no game.
    Refused(String),
}

impl Refusal {
    fn refused(why: impl Into<String>) -> Self {
        Refusal::Refused(why.into())
    }
    pub fn message(&self) -> &str {
        match self {
            Refusal::Params(m) | Refusal::Refused(m) => m,
        }
    }
}

/// What the Cinematic screen's stage shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum See {
    /// Through the camera at the shown tick.
    #[default]
    Shot,
    /// From anywhere, with each camera, its path and each mark.
    Level,
    /// The level, with the shot's framing in a corner.
    Both,
}

impl See {
    pub const ALL: [See; 3] = [See::Shot, See::Level, See::Both];

    pub fn id(self) -> &'static str {
        match self {
            See::Shot => "shot",
            See::Level => "level",
            See::Both => "both",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == s)
    }
}

/// What the panel and the API ask of the document.
#[derive(Clone, Debug, PartialEq)]
pub enum CinematicAction {
    /// Show cutscene `name` (without case) and put the playhead at 0.
    Select(String),
    /// The camera point the viewport's gizmo and the panel's fields edit.
    SelectPoint(Option<usize>),
    /// Put the playhead at a tick of the selected cutscene; Studio's own
    /// game follows, a few times a second while it is dragged.
    Scrub(u32),
    /// The playhead was let go: the own game lands on its last tick.
    ScrubEnd,
    /// One step of a drag on point `index`: the whole drag is one undo
    /// step, closed by [`CinematicAction::EndGesture`].
    Gesture {
        index: usize,
        position: Vec3,
        orientation: Vec3,
    },
    EndGesture,
    /// Set point `index` as one undo step.
    PointSet {
        index: usize,
        position: Option<Vec3>,
        orientation: Option<Vec3>,
    },
    /// Undo (or redo) the last camera point edit.
    Step {
        redo: bool,
    },
    /// Draw the camera points and the shown cutscene's path in the
    /// viewport, or leave them out.
    ShowPoints(bool),
    /// Play cutscene `name` in the paired game.
    Play(String),
    /// Stop the played cutscenes in the paired game.
    Stop,
    /// Make shot `shot` of the shown cutscene `ticks` long (a set piece's
    /// shot dragged at its end): one undo step.
    Retime { shot: usize, ticks: u32 },
    /// Add a shot to the shown cutscene after shot `after`: a cut (or a
    /// move over `travel` ticks) to camera point `point`, held `ticks`.
    AddShot {
        after: usize,
        point: String,
        ticks: u32,
        travel: u32,
    },
    /// Undo (or redo) the cinematic's last edit, a point, a shot or a
    /// curve's keys ([`history`]): the page's Undo and Redo, and Cmd-Z
    /// while the page is in front.
    Undo { redo: bool },
    /// Give shot `shot` of the shown cutscene `travel` ticks of travel.
    SetTravel { shot: usize, travel: u32 },
    /// Give shot `shot` a cut style (cut, ease, travel).
    SetStyle {
        shot: usize,
        style: set_piece::edit::CutStyle,
    },
    /// Move the call at `span` (on the script's own sequence) to `tick`.
    MoveCall { span: (usize, usize), tick: u32 },
    /// Pick a timeline item for the side panel (`None` clears it) and
    /// focus it in the viewport.
    Pick(Option<timeline::Target>),
    /// Zoom, pan or snap the timeline.
    View(timeline::View),
    /// Possess actor `name` in the paired game: the player's input drives
    /// it and its camera follows it.
    Possess(String),
    /// Give the player its own unit back (Esc while possessed).
    Release,
    /// Start capturing the possessed actor's control as a take, cued at
    /// the playhead.
    RecordStart,
    /// Stop the take: save it as a recording and cue it on the timeline.
    RecordStop,
    /// Play the shown cutscene in Studio from the playhead (the playhead
    /// moves in real time), or stop.
    Preview(bool),
    /// Move a playing preview's playhead to now (the panel, each frame).
    Tick,
    /// Clear what the game said last (the inspector's band).
    Dismiss,
    /// Skims seek Studio's own game too (off: they move only the World and
    /// the stage).
    SkimGame(bool),
    /// What the Cinematic screen's stage shows.
    See(See),
    /// Whether moving the view while it looks through the shot moves the
    /// shot's camera.
    Steer(bool),
    /// Add a marker to the shown cutscene at `tick`, named `name` or the
    /// next `Marker N`.
    MarkerAdd { tick: u32, name: Option<String> },
    /// Move or rename marker `index` of the shown cutscene.
    MarkerSet { index: usize, tick: Option<u32>, name: Option<String> },
    /// Take marker `index` of the shown cutscene away.
    MarkerRemove(usize),
    /// Studio's own play loops at the cutscene's end (a continuous script
    /// always does).
    Loop(bool),
    /// The gesture ended where it began: drop the draft, write nothing.
    CurveCancel,
    /// Replace a channel's keys at once (an added or deleted key, a new
    /// interpolation): one undo step.
    CurveSet {
        recording: String,
        channel: String,
        keys: Vec<hs::recording_curves::Key>,
    },
    /// Edit a package cinematic (`name`, else the shown one) as one undo
    /// step ([`authored`]); what it added or changed is picked.
    Author { name: Option<String>, edit: authored::Edit },
    /// One frame of a drag of the shown package cinematic's point or flag:
    /// the whole drag is one undo step, closed by `AuthorEnd`.
    AuthorDrag(authored::Edit),
    AuthorEnd,
    /// Changes to the shown package cinematic's timeline as one undo step
    /// ([`line`]); the last clip they made is picked.
    Line(Vec<::workspace::cinematic::Change>),
    /// A shot from the World view at a tick of the shown package cinematic.
    ShotHere(u32),
    /// Shape the mouth of the line or the face that clip of the shown
    /// package cinematic is ([`mouth`]).
    Mouth(u64),
    /// Copy the shown cutscene of the level into the package.
    Mine,
    /// Pick a point, flag, title or shot of the shown package cinematic.
    AuthorPick(Option<authored::Pick>),
    /// Open the page's New cinematic form, or close it.
    NewForm(Option<authored::NewForm>),
    /// A package cinematic for the open map from a template, shown.
    New { title: String, template: authored::Template },
    /// Write a package cinematic (`None`: the shown one) to the edit target.
    Save(Option<String>),
    /// A camera animation shot from a JMA file, at the shown package
    /// cinematic's end.
    ImportShot { file: std::path::PathBuf, anchor: Option<String> },
}

/// A source edit that did not compile into the map: what the cutscene's
/// source is now, and why the map does not have it yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub source: String,
    pub why: String,
}

/// One shot edit of cutscene `name`, for its undo and redo: the source the
/// map's scripts held for it and its draft, before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotStep {
    pub name: String,
    /// The map's source of the cutscene before and after, when the edit
    /// compiled into the map; none when the map was not touched.
    pub compiled: Option<(String, String)>,
    /// The Scripts compile that put the source the map holds for it now
    /// (the edit's, or its undo's). While that compile is the one on top
    /// of the Scripts tool's stack it is the step taken back (or put
    /// again); else the source is compiled anew, so a later compile made
    /// in the Scripts tool is never the one undone.
    pub compile: Option<u64>,
    /// The draft (a source that did not compile) before and after.
    pub draft: (Option<Pending>, Option<Pending>),
}

/// How a shot edit went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Landed {
    /// The map's script tables have it (unsaved), one Scripts undo step.
    Compiled,
    /// Held as the cutscene's pending source, with why the compile did
    /// not take it.
    Pending(String),
    /// A package cinematic's document took it (unsaved until Save).
    Document,
}

/// The panel's state.
#[derive(Default)]
pub struct CinematicsTool {
    /// The session revision read (`None`: no map open).
    pub(crate) for_rev: Option<Option<u64>>,
    /// The cutscenes, or why the scripts do not read.
    pub rows: Option<Result<Vec<Row>, String>>,
    /// Scripts whose source did not read as forms, with why.
    pub unread: Vec<(String, String)>,
    /// The animations' lengths and the constant globals the rows were
    /// timed with, for the set piece and a pending source's timeline.
    pub facts: Facts,
    pub level: Option<Result<Level, String>>,
    /// The shown cutscene's name.
    pub selected: Option<String>,
    pub point: Option<usize>,
    /// The playhead, in ticks from the selected cutscene's first.
    pub playhead: u32,
    pub look_through: bool,
    /// The viewport leaves the camera points and the path out.
    pub hide_points: bool,
    /// The cutscene last sent to the game, until it is stopped.
    pub playing: Option<String>,
    /// Seeks of the own game, on a thread of their own ([`seek`]).
    pub seek: seek::Driver,
    /// A seek has put the own game's cutscene at a tick and Stop has not
    /// yet put it back.
    pub scrubbing: bool,
    /// Stop asked the game to be put back and its answer is not in.
    pub restoring: bool,
    /// The last tick a seek landed on: how long the cutscene is as far as
    /// the game has shown, past the static estimate of an unresolved wait.
    pub observed_end: u32,
    /// Play in the game let the held game run for the cutscene; Stop holds
    /// it again.
    pub play_released: bool,
    /// What the game said to the last call or live write: `Ok` a line,
    /// `Err` why not.
    pub game: Option<Result<String, String>>,
    /// The last refusal said in the status bar ([`App::cinematic_say`]):
    /// one cause is said once, not every frame it holds.
    pub(crate) said: Option<String>,
    /// The shot Studio's view last went to (its scene and `Shot::index`),
    /// and the BSP it plays in by index and name ([`bsp`]): the
    /// inspector's BSP row for that shot.
    pub(crate) shot_seen: Option<(String, usize, Option<u16>)>,
    pub shot_bsp: Option<(u16, String)>,
    /// The shown cutscene as a set piece, read again whenever its source
    /// or the map changes; `Err` why it does not read.
    pub piece: Option<Result<set_piece::SetPiece, String>>,
    /// Source edits that did not compile, by cutscene name (lower case).
    pub pending: BTreeMap<String, Pending>,
    /// Shot edits, latest last, and the undone ones, the next redo last.
    pub shot_undo: Vec<ShotStep>,
    pub shot_redo: Vec<ShotStep>,
    /// The order of the edits across the points, the shots and the curves:
    /// what the page's Undo and Cmd-Z step ([`history`]).
    pub history: history::History,
    /// The world revision the tool was read at: a re-read at the same one
    /// (a compile) keeps the selection, the playhead and the shot edits.
    pub(super) read_rev: Option<u64>,
    /// The level's scripts were still read from the disc then.
    pub(super) reading: bool,
    /// What the timeline has in sight, its snap and range, and the speed.
    pub view: timeline::View,
    /// The item the side panel edits.
    pub picked: Option<timeline::Target>,
    /// The actor possessed in the paired game, kept across re-reads (it
    /// is the game's state).
    pub possessed: Option<take::Possession>,
    /// The take being captured.
    pub take: Option<take::Take>,
    /// Studio's own play of the shown cutscene: when it started and from
    /// which tick.
    pub preview: Option<(::timeline::host_clock::Instant, u32)>,
    /// The Scene viewport looks through the playhead's camera.
    pub follow: bool,
    /// Studio's own play loops at the end.
    pub loop_play: bool,
    /// The tick the pointer skims the timeline at: the viewport and the
    /// own game show it while the playhead stays ([`CinematicsTool::shown_tick`]).
    pub skim: Option<u32>,
    /// Skims seek Studio's own game too; off by default, kept for the
    /// session.
    pub skim_game: bool,
    /// What the Cinematic screen's stage shows.
    pub see: See,
    /// Moving the view through a shot leaves the shot's camera where it is.
    pub held: bool,
    /// The Cinematics stage is drawing through the shot camera this frame
    /// (set and cleared round its drawing): the viewport leaves the path
    /// and the camera setups out of the picture.
    pub(crate) in_shot: bool,
    /// The timeline's markers, by cutscene name in lower case ([`markers`]).
    pub markers: BTreeMap<String, Vec<markers::Marker>>,
    /// The map the markers are of.
    pub(crate) markers_map: Option<String>,
    /// Placements shown as prop tracks (the main menu's scenery).
    pub props: Vec<(scenario_edit::BlockKind, usize)>,
    /// The cutscene to show once the map being opened reads.
    pub want: Option<String>,
    /// An actor's recording shown as curves.
    pub curves: curves::CurveState,
    /// The open map's package cinematics ([`authored`]), kept across
    /// re-reads of the same map.
    pub authored: authored::Authored,
    /// The rows the package cinematics put on the page, by name in lower
    /// case.
    pub authored_rows: Vec<String>,
    /// Why the map's scripts do not read, while the package cinematics
    /// are listed all the same.
    pub scripts_why: Option<String>,
    /// The shown cutscene of the disc as the picture has it ([`disc`]).
    pub(crate) disc: disc::Shown,
    /// What the picture has read of the people in it ([`troupe`]).
    pub(crate) troupe: troupe::Troupe,
    /// The line or the face a mouth is made for once its sound is read from
    /// the disc, and the cinematic it is in.
    mouth_asked: Option<(String, u64)>,
    /// What is heard while it plays here ([`voices`]).
    pub(crate) voices: voices::Voices,
}

impl CinematicsTool {
    /// Whether the shown cutscene is a package cinematic, and its index.
    pub fn shown_authored(&self) -> Option<usize> {
        self.authored.index(self.selected.as_deref()?)
    }

    /// Whether Studio's own game shows the cutscene at the playhead.
    pub fn game_shows(&self) -> bool {
        self.scrubbing && matches!(self.game, Some(Ok(_)))
    }

    /// Whether a drag in a document runs.
    pub fn author_dragging(&self) -> bool {
        self.authored.keys.dragging()
    }

    /// Whether a drag on a camera point is in progress.
    pub fn in_gesture(&self) -> bool {
        self.level().is_some_and(|l| l.keys.dragging())
    }

    /// The shown cutscene.
    pub fn row(&self) -> Option<&Row> {
        let name = self.selected.as_deref()?;
        self.rows
            .as_ref()?
            .as_ref()
            .ok()?
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
    }

    pub fn level(&self) -> Option<&Level> {
        self.level.as_ref()?.as_ref().ok()
    }

    /// The shown cutscene's set piece, when it reads.
    pub fn piece(&self) -> Option<&set_piece::SetPiece> {
        self.piece.as_ref()?.as_ref().ok()
    }

    /// The shown cutscene's length: its script's timeline or its set
    /// piece's, whichever reads longer (a camera animation can outlast the
    /// sleeps the script counts). The transport, the ruler, the keys and
    /// Studio's play all end here. 0 with none shown.
    pub fn length(&self) -> u32 {
        self.row().map_or(0, |r| r.timeline.ticks).max(self.piece().map_or(0, |p| p.ticks))
    }

    /// The script's own length, when the set piece reads longer: the ruler
    /// marks it.
    pub fn script_end(&self) -> Option<u32> {
        let script = self.row()?.timeline.ticks;
        (script < self.length()).then_some(script)
    }

    /// The pending source of cutscene `name`, if an edit is held.
    pub fn pending_of(&self, name: &str) -> Option<&Pending> {
        self.pending.get(&name.to_ascii_lowercase())
    }

    /// The camera at the playhead of the shown cutscene.
    pub fn camera(&self) -> Option<Placed> {
        self.camera_at_tick(self.playhead)
    }

    /// The camera of the shown cutscene at `tick`.
    pub fn camera_at_tick(&self, tick: u32) -> Option<Placed> {
        let row = self.row()?;
        if let Some(doc) = self.authored.doc(&row.name) {
            return pose_at(&row.timeline, &authored::camera_points(doc), tick);
        }
        if let Some(view) = self.disc.view(&row.name, tick) {
            return Some(Placed { position: view.position.map(|v| v as f32), orientation: view.turn.map(|v| v as f32) });
        }
        pose_at(&row.timeline, &self.level()?.points, tick)
    }

    /// The tick the viewport and the stage show: where the pointer skims
    /// the timeline, else the playhead.
    pub fn shown_tick(&self) -> u32 {
        self.skim.unwrap_or(self.playhead)
    }

    /// The camera points the shown cutscene's shots go to: a package
    /// cinematic's own, else the map's.
    pub fn shown_points(&self) -> Vec<CameraPoint> {
        let Some(row) = self.row() else {
            return Vec::new();
        };
        if let Some(doc) = self.authored.doc(&row.name) {
            return authored::camera_points(doc);
        }
        self.level().map_or_else(Vec::new, |l| l.points.clone())
    }

    /// The shown cutscene's markers, in tick order.
    pub fn markers_shown(&self) -> &[markers::Marker] {
        self.selected
            .as_deref()
            .and_then(|n| self.markers.get(&n.to_ascii_lowercase()))
            .map_or(&[], Vec::as_slice)
    }
}

/// Where a camera is and where it looks: yaw, pitch and roll, radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub position: Vec3,
    pub orientation: Vec3,
}

impl Placed {
    fn of(p: &CameraPoint) -> Self {
        Self {
            position: p.position,
            orientation: p.orientation,
        }
    }
}

/// The angle from `a` to `b` the short way round, `t` of the way.
fn turn(a: f32, b: f32, t: f32) -> f32 {
    let (pi, tau) = (std::f32::consts::PI, std::f32::consts::TAU);
    let mut d = (b - a) % tau;
    if d > pi {
        d -= tau;
    } else if d < -pi {
        d += tau;
    }
    a + d * t
}

/// The camera `timeline` has at `tick`: at the point of the last
/// `camera_set`, or on the straight line to it from the point of the one
/// before while its ticks run. The game eases the move; the line is
/// Studio's approximation, and a `camera_set` that names a point the map
/// does not have gives none.
pub fn pose_at(timeline: &Timeline, points: &[CameraPoint], tick: u32) -> Option<Placed> {
    let (from, to) = timeline.camera_at(tick)?;
    let find = |e: &cinematic::Event| {
        let name = e.subject()?;
        points
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .map(Placed::of)
    };
    let end = find(to)?;
    let ticks = to.ticks.unwrap_or(0);
    let Some(start) = from.and_then(find) else {
        return Some(end);
    };
    if ticks == 0 || tick >= to.tick.saturating_add(ticks) {
        return Some(end);
    }
    let t = (tick - to.tick) as f32 / ticks as f32;
    Some(Placed {
        position: std::array::from_fn(|k| {
            start.position[k] + (end.position[k] - start.position[k]) * t
        }),
        orientation: std::array::from_fn(|k| turn(start.orientation[k], end.orientation[k], t)),
    })
}

/// The lens `timeline` has at `tick`, in the game's measure (horizontal
/// degrees across 4:3, [`DEFAULT_FOV`]): the angle of the
/// last `camera_set_field_of_view`, or the straight line to it from the
/// lens before while its ticks run. Before the first, and past a call
/// whose angle is not a number (a global, an expression), the lens stays
/// as it was; the first lens is the game's default.
pub fn lens_at(timeline: &Timeline, tick: u32) -> f32 {
    // (from, to, start, ticks): the lens moving from `from` to `to` over
    // `ticks` from `start`.
    let at = |(from, to, start, ticks): (f32, f32, u32, u32), t: u32| {
        let gone = t.saturating_sub(start);
        if ticks == 0 || gone >= ticks {
            to
        } else {
            from + (to - from) * gone as f32 / ticks as f32
        }
    };
    let default = DEFAULT_FOV;
    let mut run = (default, default, 0, 0);
    for e in timeline
        .events
        .iter()
        .filter(|e| e.call.eq_ignore_ascii_case("camera_set_field_of_view") && e.tick <= tick)
    {
        let Some(to) = e
            .subject()
            .and_then(|a| a.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0 && *v < 180.0)
        else {
            continue;
        };
        run = (at(run, e.tick), to, e.tick, e.ticks.unwrap_or(0));
    }
    at(run, tick)
}

/// The points the shown cutscene's camera visits, in order, for the
/// viewport's path: each `camera_set` whose point the map has.
pub fn path(timeline: &Timeline, points: &[CameraPoint]) -> Vec<usize> {
    timeline
        .events
        .iter()
        .filter(|e| e.call == "camera_set")
        .filter_map(|e| {
            let name = e.subject()?;
            points
                .iter()
                .position(|p| p.name.eq_ignore_ascii_case(name))
        })
        .collect()
}

fn atoms<'a>(forms: &'a [Form], out: &mut Vec<&'a str>) {
    for f in forms {
        match f {
            Form::Atom { text, .. } => out.push(text),
            Form::List { items, .. } => atoms(items, out),
        }
    }
}

/// The flags `source` names, once each, in the order it names them.
pub fn flags_named(source: &str, flags: &[Flag]) -> Vec<String> {
    let Ok(forms) = cinematic::parse(source) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    atoms(&forms, &mut all);
    let mut out: Vec<String> = Vec::new();
    for a in all {
        if let Some(f) = flags
            .iter()
            .find(|f| !f.name.is_empty() && f.name.eq_ignore_ascii_case(a))
            && !out.contains(&f.name)
        {
            out.push(f.name.clone());
        }
    }
    out
}

/// What the map says that the scripts' text does not: each animation's
/// frame count and the globals no script changes. Read with the rows, so
/// a Halo 2 cutscene's camera and actor animations last their frames and
/// its sleeps on `(camera_time)` are counted ([`cinematic::Lookup`]).
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Frames by graph tag path, then animation name, both lower case:
    /// the graphs the scripts name.
    pub frames: BTreeMap<String, BTreeMap<String, u32>>,
    /// The globals declared with a number that no script sets
    /// ([`cinematic::constants`]), by name in lower case.
    pub constants: BTreeMap<String, f64>,
}

impl Facts {
    /// The animation graphs of `map` that `sources` (every script's and
    /// global's source) name, and the constants of `sources`. A graph
    /// that does not read is left out: its animations stay untimed.
    pub fn read<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, sources: &[&str]) -> Self {
        let mut named = std::collections::BTreeSet::new();
        for s in sources {
            if let Ok(forms) = cinematic::parse(s) {
                let mut all = Vec::new();
                atoms(&forms, &mut all);
                named.extend(all.into_iter().map(str::to_ascii_lowercase));
            }
        }
        let graphs: Vec<(map::TagId, String)> = map
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"jmad")
            .filter_map(|t| {
                let name = t.name.as_deref()?.to_ascii_lowercase();
                named.contains(&name).then_some((t.id, name))
            })
            .collect();
        let mut frames = BTreeMap::new();
        for (id, name) in graphs {
            let Ok(graph) = tags::anim::AnimationGraph::read(map, id) else {
                continue;
            };
            let strings = map.strings();
            let lengths = graph
                .animations
                .iter()
                .filter_map(|a| {
                    let n = a.name.resolve(strings).ok().flatten()?;
                    Some((n.to_ascii_lowercase(), u32::try_from(a.frame_count).ok()?))
                })
                .collect();
            frames.insert(name, lengths);
        }
        Self {
            frames,
            constants: cinematic::constants(sources.iter().copied()),
        }
    }

    /// The frames of `animation` in graph tag `graph`.
    pub fn frames(&self, graph: &str, animation: &str) -> Option<u32> {
        self.frames
            .get(&graph.to_ascii_lowercase())?
            .get(&animation.to_ascii_lowercase())
            .copied()
    }

    pub fn global(&self, name: &str) -> Option<f64> {
        self.constants.get(&name.to_ascii_lowercase()).copied()
    }

    /// Run `f` with a lookup of these facts and `is_script`.
    pub fn with<T>(&self, is_script: &dyn Fn(&str) -> bool, f: impl FnOnce(&cinematic::Lookup) -> T) -> T {
        let frames = |g: &str, a: &str| self.frames(g, a);
        let global = |n: &str| self.global(n);
        f(&cinematic::Lookup {
            is_script,
            frames: &frames,
            global: &global,
        })
    }
}

/// The cutscenes among `scripts` (name, kind, decompiled source), timed
/// with `facts`, and the scripts whose source did not read.
pub fn rows(scripts: &[(&str, &str, &str)], flags: &[Flag], facts: &Facts) -> (Vec<Row>, Vec<(String, String)>) {
    let is_script = |name: &str| scripts.iter().any(|(n, ..)| n.eq_ignore_ascii_case(name));
    let (mut rows, mut unread) = (Vec::new(), Vec::new());
    for (name, kind, source) in scripts {
        match facts.with(&is_script, |l| cinematic::timeline_in(source, name, l)) {
            Ok(timeline) if timeline.is_cinematic() => rows.push(Row {
                name: (*name).to_owned(),
                kind: (*kind).to_owned(),
                timeline,
                flags: flags_named(source, flags),
            }),
            Ok(_) => {}
            Err(why) => unread.push(((*name).to_owned(), why)),
        }
    }
    (rows, unread)
}

fn elements<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    header: &[u8],
    field: (usize, usize),
) -> Result<(u32, Vec<Vec<u8>>), String> {
    let word = |at: usize| {
        let bytes = header.get(at..at + 4).and_then(|b| b.try_into().ok());
        bytes.map(u32::from_le_bytes).ok_or_else(|| format!("the scenario's header ends before its block at +{:#x}", field.0))
    };
    let (count, address) = (word(field.0)? as usize, word(field.0 + 4)?);
    if count == 0 {
        return Ok((0, Vec::new()));
    }
    if count > level::MAX || address == 0 {
        return Err(format!(
            "the scenario's block at +{:#x} is not valid ({count} elements at {address:#x})",
            field.0
        ));
    }
    let len = (count * field.1) as u32;
    let at = map.file_offset(address, len).map_err(|e| e.to_string())?;
    let bytes = map
        .read_file_range(at, len.into())
        .map_err(|e| e.to_string())?;
    Ok((
        address,
        bytes.chunks_exact(field.1).map(<[u8]>::to_vec).collect(),
    ))
}

/// Read the cutscene blocks of `map`'s scenario.
pub fn read<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>) -> Result<Level, String> {
    let loc = map
        .scenario()
        .ok_or("the map has no scenario")?
        .location
        .ok_or("the scenario has no tag data")?;
    let need = level::TITLES.0 + 8;
    if (loc.size as usize) < need {
        return Err("the scenario header is truncated".to_owned());
    }
    let at = loc.file_offset().map_err(|e| e.to_string())?;
    let header = map
        .read_file_range(at, need as u64)
        .map_err(|e| e.to_string())?;
    let (points_at, points) = elements(map, &header, level::CAMERA_POINTS)?;
    let (_, flags) = elements(map, &header, level::FLAGS)?;
    let (_, titles) = elements(map, &header, level::TITLES)?;
    let mut level = Level::new(
        points_at,
        points
            .iter()
            .filter_map(|e| CameraPoint::parse(e))
            .collect(),
        flags.iter().filter_map(|e| Flag::parse(e)).collect(),
        titles.iter().filter_map(|e| Title::parse(e)).collect(),
    );
    match named::objects(map) {
        Ok(named) => level.named = named,
        Err(why) => level.unread.push(format!("the objects the scripts name: {why}")),
    }
    match named::titles(map) {
        Ok(words) => level.words = words,
        Err(why) => level.unread.push(format!("the words of the titles: {why}")),
    }
    Ok(level)
}

/// The cutscene a level opens on: the first with a shot, for the scripts
/// that only fade or end a mission are cutscenes too, else the first with a
/// title, else the first.
fn opens_on(rows: &[Row]) -> Option<&Row> {
    let does = |calls: &'static [&'static str]| {
        move |r: &&Row| r.timeline.events.iter().any(|e| calls.iter().any(|c| c.eq_ignore_ascii_case(&e.call)))
    };
    let shot = rows.iter().find(does(set_piece::SHOT_CALLS));
    shot.or_else(|| rows.iter().find(does(&["cinematic_set_title", "cinematic_set_title_delayed"]))).or(rows.first())
}

fn finite(what: &str, v: &Vec3) -> Result<(), Refusal> {
    if v.iter().all(|x| x.is_finite()) {
        Ok(())
    } else {
        Err(Refusal::Params(format!("{what}: {v:?} is not finite")))
    }
}

impl super::App {
    /// Read the cutscenes again when the session shows another map.
    pub fn sync_cinematics(&mut self) {
        self.sync_scripts();
        let rev = self.session.is_open().then(|| self.session.world_rev());
        // The level's scripts are on their way from the disc: what there is
        // without them is read once, and all of it when they are in.
        let reading = self.scripts_loaded().err().is_some_and(|why| is_reading(&why));
        let was_reading = self.cinematics.reading;
        if self.cinematics.for_rev == Some(rev) || (reading && was_reading && self.cinematics.read_rev == rev) {
            return;
        }
        // A re-read at the revision already read is a compile's: the
        // shown cutscene, its playhead, the camera points as edited and
        // the history stay.
        let same = rev.is_some() && self.cinematics.read_rev == rev;
        if !same {
            self.cinematic_hush();
        }
        let previous_scene = self.cinematics.selected.clone();
        let asked = self.cinematics.want.clone();
        let kept = same.then(|| {
            let t = &mut self.cinematics;
            (
                // What was shown for want of the scripts gives way to them.
                t.selected.take().filter(|_| !was_reading),
                t.playhead,
                std::mem::take(&mut t.pending),
                std::mem::take(&mut t.shot_undo),
                (t.view, t.picked.take(), std::mem::take(&mut t.props), t.preview.take()),
                (std::mem::take(&mut t.shot_redo), std::mem::take(&mut t.history), t.level.take()),
            )
        });
        // The game's state and the open request outlive any map.
        let (possessed, take, follow, want, mut curves) = {
            let t = &mut self.cinematics;
            (t.possessed.take(), t.take.take(), t.follow, t.want.take(), std::mem::take(&mut t.curves))
        };
        let loop_play = self.cinematics.loop_play;
        // The lanes, the channel and its picked keys outlive a re-read (a
        // recording write is one); a half-made drag does not.
        if !same {
            curves.draft = None;
        }
        // The map or the cutscene source changed under the scrub: what the
        // game was asked and has not done is stale, and the running job
        // ends. The checkpoints are obsolete too: the session sees the
        // revision in its next job and never loads them.
        if !self.cinematics.restoring {
            self.cinematics.seek.invalidate();
        }
        // Lanes, picks and cue choices are about one map: another map's
        // (or none) start empty, even when a recording there is named alike.
        let map = self.loaded_map().map(str::to_owned);
        // The markers are the map's too; what the stage shows is the page's.
        let mut markers = std::mem::take(&mut self.cinematics.markers);
        if self.cinematics.markers_map != map {
            markers.clear();
        }
        let markers_map = map.clone();
        let (see, held) = (self.cinematics.see, self.cinematics.held);
        let skim_game = self.cinematics.skim_game;
        if curves.map != map {
            curves = crate::app::cinematics::curves::CurveState::default();
            curves.map = map;
        }
        let (seek, scrubbing, restoring, play_released) = {
            let t = &mut self.cinematics;
            (std::mem::take(&mut t.seek), t.scrubbing, t.restoring, t.play_released)
        };
        // The package cinematics are the map's: read again only for another
        // map ([`Self::cinematic_authored_read`]).
        let authored = std::mem::take(&mut self.cinematics.authored);
        // These see for themselves which map they are of.
        let (troupe, voices) = (std::mem::take(&mut self.cinematics.troupe), std::mem::take(&mut self.cinematics.voices));
        *self.cinematics = CinematicsTool {
            for_rev: (!reading).then_some(rev),
            read_rev: rev,
            reading,
            possessed,
            take,
            follow,
            loop_play,
            curves,
            seek,
            scrubbing,
            restoring,
            play_released,
            authored,
            markers,
            markers_map,
            see,
            held,
            skim_game,
            troupe,
            voices,
            ..CinematicsTool::default()
        };
        if rev.is_none() {
            self.cinematics.want = want;
            return;
        }
        let mut opened = self
            .session
            .source()
            .ok_or_else(|| "no level is open".to_owned())
            .and_then(|s| s.open().map_err(|e| e.to_string()));
        let laid = self.session.scenario().map_or(&[][..], |s| s.cinematic_changes());
        let level = opened.as_mut().map_err(|e| e.clone()).and_then(read).map(|l| l.laid(laid));
        let flags: &[Flag] = level.as_ref().map(|l| l.flags.as_slice()).unwrap_or(&[]);
        let mut facts = Facts::default();
        let listed = self.scripts_loaded().map(|l| {
            // The animations and globals every script and global names.
            if let Ok(m) = opened.as_mut() {
                let sources: Vec<&str> = l.entries.iter().map(|e| e.source.source.as_str()).collect();
                facts = Facts::read(m, &sources);
            }
            let scripts: Vec<(&str, &str, &str)> = l
                .entries
                .iter()
                .filter(|e| e.kind != "global")
                .map(|e| {
                    (
                        e.source.name.as_str(),
                        e.kind.as_str(),
                        e.source.source.as_str(),
                    )
                })
                .collect();
            rows(&scripts, flags, &facts)
        });
        let (rows, unread) = match listed {
            Ok((rows, unread)) => (Ok(rows), unread),
            Err(why) => (Err(why), Vec::new()),
        };
        // The asked cutscene, else the main menu's flythrough, else the
        // first with a shot.
        let pick = |name: &str| {
            rows.as_ref()
                .ok()
                .and_then(|r| r.iter().find(|r| r.name.eq_ignore_ascii_case(name)))
                .map(|r| r.name.clone())
        };
        self.cinematics.selected = want
            .as_deref()
            .and_then(pick)
            .or_else(|| pick(MENU_SCRIPT))
            .or_else(|| rows.as_ref().ok().and_then(|r| opens_on(r)).map(|r| r.name.clone()));
        if reading {
            self.cinematics.want = want;
        }
        self.cinematics.rows = Some(rows);
        self.cinematics.unread = unread;
        self.cinematics.facts = facts;
        self.cinematics.level = Some(level);
        // The package cinematics join the rows before the kept selection is
        // looked for among them.
        self.cinematic_authored_read();
        self.cinematic_authored_rows();
        if let Some(name) = asked.filter(|name| self.cinematic_has_row(name)) {
            self.cinematics.selected = Some(name);
        }
        if let Some((selected, playhead, pending, shot_undo, (view, picked, props, preview), (shot_redo, history, level))) =
            kept
        {
            self.cinematics.pending = pending;
            self.cinematics.shot_undo = shot_undo;
            self.cinematics.shot_redo = shot_redo;
            self.cinematics.history = history;
            // The map's points have not changed: the edited ones and their
            // history stay.
            if let Some(Ok(level)) = level {
                self.cinematics.level = Some(Ok(level));
            }
            self.cinematics.view = view;
            self.cinematics.picked = picked;
            self.cinematics.props = props;
            self.cinematics.preview = preview;
            let names: Vec<String> = self.cinematics.pending.keys().cloned().collect();
            for name in names {
                self.cinematic_pending_timeline(&name);
            }
            if let Some(name) = selected
                && self.cinematic_has_row(&name)
            {
                self.cinematics.selected = Some(name);
                self.cinematics.playhead = playhead;
            }
        }
        // A different scene shown than the one the lanes and picks were for
        // starts them empty; the same one keeps those keys that still exist.
        if previous_scene.as_deref().is_none_or(|p| {
            self.cinematics.selected.as_deref().is_none_or(|s| !s.eq_ignore_ascii_case(p))
        }) {
            self.cinematic_curves_reset();
        } else {
            self.cinematic_curves_prune();
        }
        self.cinematic_read_piece();
    }

    fn cinematic_level(&mut self) -> Result<&mut Level, Refusal> {
        self.sync_cinematics();
        match self.cinematics.level.as_mut() {
            None => Err(Refusal::refused("open a scenario to edit its camera points")),
            Some(Err(why)) => Err(Refusal::Refused(format!(
                "the camera points do not read: {why}"
            ))),
            Some(Ok(l)) => Ok(l),
        }
    }

    /// Replace the points with `new` and hand the session the diff; on a
    /// refusal nothing changes.
    fn cinematic_apply(&mut self, new: Vec<CameraPoint>) -> Result<Vec<CameraPoint>, Refusal> {
        self.sync_cinematics();
        let Some(Ok(level)) = self.cinematics.level.as_mut() else {
            return Err(Refusal::refused("open a scenario to edit its camera points"));
        };
        let before = std::mem::replace(&mut level.points, new);
        if let Err(e) = self.session.set_cinematic_changes(level.patches()) {
            level.points = before;
            return Err(Refusal::Refused(e.to_string()));
        }
        Ok(before)
    }

    /// Move or turn camera point `index`. With `gesture`, the edit joins
    /// the drag in progress, which [`Self::cinematic_gesture_end`] closes
    /// as one undo step; without, it is a step of its own.
    pub fn cinematic_point_set(
        &mut self,
        index: usize,
        position: Option<Vec3>,
        orientation: Option<Vec3>,
        gesture: bool,
    ) -> Result<(), Refusal> {
        if let Some(p) = &position {
            finite("position", p)?;
        }
        if let Some(o) = &orientation {
            finite("orientation", o)?;
        }
        let level = self.cinematic_level()?;
        let mut points = level.points.clone();
        let count = points.len();
        let p = points.get_mut(index).ok_or_else(|| {
            Refusal::Params(format!("no camera point {index} (the map has {count})"))
        })?;
        if let Some(v) = position {
            p.position = v;
        }
        if let Some(v) = orientation {
            p.orientation = v;
        }
        if points == level.points {
            return Ok(());
        }
        let before = self.cinematic_apply(points)?;
        let level = self.cinematic_level()?;
        if gesture {
            level.keys.drag(&before);
        } else {
            let before = level.keys.take_drag().unwrap_or(before);
            level.keys.record(before);
            self.cinematic_record(history::Kind::Point);
        }
        self.cinematic_show();
        Ok(())
    }

    /// Close the drag in progress as one undo step; `false` when there is
    /// none.
    pub fn cinematic_gesture_end(&mut self) -> bool {
        let Some(Ok(level)) = self.cinematics.level.as_mut() else {
            return false;
        };
        let points = level.points.clone();
        let Some(moved) = level.keys.end(&points) else {
            return false;
        };
        if moved {
            self.cinematic_record(history::Kind::Point);
        }
        true
    }

    /// Undo (or, with `redo`, redo) the last camera point edit; `false`
    /// when there is none.
    pub fn cinematic_step(&mut self, redo: bool) -> Result<bool, Refusal> {
        self.cinematic_gesture_end();
        let level = self.cinematic_level()?;
        let Some(target) = level.keys.peek(redo).cloned() else {
            return Ok(false);
        };
        // The step leaves its stack only once the session takes it.
        let now = self.cinematic_apply(target)?;
        self.cinematic_level()?.keys.stepped(redo, now);
        self.cinematics.history.stepped(history::Kind::Point, redo);
        self.cinematic_show();
        Ok(true)
    }

    /// Show cutscene `name` with the playhead at its first tick.
    pub fn cinematic_select(&mut self, name: &str) -> Result<(), Refusal> {
        self.sync_cinematics();
        let rows = match self.cinematics.rows.as_ref() {
            None => return Err(Refusal::refused("open a scenario to see its cutscenes")),
            Some(Err(why)) => return Err(Refusal::Refused(why.clone())),
            Some(Ok(rows)) => rows,
        };
        let row_name = rows
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                Refusal::Params(format!("no cutscene {name:?} (cinematic.list names them)"))
            })?
            .name
            .clone();
        // Another scene's lanes, channel and picked keys are not this one's:
        // a Delete or the inspector must not reach them.
        if self.cinematics.selected.as_deref().is_none_or(|s| !s.eq_ignore_ascii_case(&row_name)) {
            self.cinematic_curves_reset();
            // An in and out range is a place in one cutscene.
            self.cinematics.view.range = None;
            self.cinematics.skim = None;
        }
        // What is picked before the level's scripts are in is still shown
        // once they are.
        if self.cinematics.reading {
            self.cinematics.want = Some(row_name.clone());
        }
        self.cinematics.selected = Some(row_name.clone());
        self.cinematics.playhead = 0;
        self.cinematic_read_piece();
        self.cinematic_show();
        Ok(())
    }

    /// Put the playhead at `tick` of the shown cutscene (held to its
    /// length: the static estimate, a lower bound when a wait could not be
    /// timed, or the furthest tick the game has run it to) and give the
    /// camera there, when the timeline has one.
    pub fn cinematic_scrub(&mut self, tick: u32) -> Result<Option<Placed>, Refusal> {
        self.sync_cinematics();
        let observed = self.cinematics.observed_end;
        if self.cinematics.row().is_none() {
            return Err(Refusal::refused("no cutscene is shown"));
        }
        let ticks = self.cinematics.length().max(observed);
        self.cinematics.playhead = tick.min(ticks);
        self.cinematic_tell();
        self.cinematic_show();
        Ok(self.cinematics.camera())
    }

    /// The camera the Game panel is given while look-through is on: the
    /// selected point while one is dragged or picked, else the playhead's.
    pub fn cinematic_view(&self) -> Option<Placed> {
        let tool = &self.cinematics;
        let picked = tool
            .point
            .and_then(|i| tool.level()?.points.get(i))
            .map(Placed::of);
        // The game's view follows a skim only with Skim the game on.
        let tick = if tool.skim_game { tool.shown_tick() } else { tool.playhead };
        picked.or_else(|| tool.camera_at_tick(tick))
    }

    /// With look-through on, have the Game panel draw from the camera;
    /// with follow on, the Scene viewport too.
    pub(crate) fn cinematic_show(&mut self) {
        if self.cinematics.follow
            && let Some(placed) = self.cinematics.camera_at_tick(self.cinematics.shown_tick())
            && let Some(camera) = camera_at(placed.position, placed.orientation)
        {
            *self.session.camera_mut() = camera;
        }
        // A shot in another BSP: Studio's view goes there (bsp.rs).
        self.cinematic_view_bsp();
        if !self.cinematics.look_through || !self.cinematic_can_look() {
            return;
        }
        if let Some(placed) = self.cinematic_view() {
            self.cinematic_game_eye(Some(placed));
        }
    }

    /// Switch look-through. Off gives the view back to the player.
    pub fn cinematic_look(&mut self, on: bool) -> Result<(), Refusal> {
        if on && !self.cinematic_can_look() {
            return Err(Refusal::refused(
                "look-through draws in ick's own game: start it from the Game panel",
            ));
        }
        let was = std::mem::replace(&mut self.cinematics.look_through, on);
        if on {
            self.cinematic_show();
        } else if was && self.cinematic_can_look() {
            self.cinematic_game_eye(None);
        }
        Ok(())
    }

    /// Write point `index` as it is now into the paired game's scenario
    /// (`cinematic.point.set`), so a cutscene played next uses it. Without
    /// a paired game there is nothing to write and nothing is said.
    pub fn cinematic_push_live(&mut self, index: usize) {
        let Some(p) = self
            .cinematics
            .level()
            .and_then(|l| l.points.get(index))
            .cloned()
        else {
            return;
        };
        if !self.cinematic_paired() {
            return;
        }
        let params = json!({"name": p.name, "position": p.position, "orientation": p.orientation});
        let said =
            game::game_call(self, agent_proto::cinematic::POINT_SET, params);
        self.cinematics.game = Some(match said {
            Ok(_) => Ok(format!("{} written to the game", p.name)),
            Err(e) => Err(format!("{} not written to the game: {}", p.name, e.message)),
        });
    }

    pub(crate) fn run_cinematic(&mut self, action: CinematicAction) {
        let done = match action {
            CinematicAction::Select(name) => self.cinematic_select(&name),
            CinematicAction::SelectPoint(index) => {
                self.sync_cinematics();
                let count = self.cinematics.level().map_or(0, |l| l.points.len());
                match index {
                    Some(i) if i >= count => Err(Refusal::Params(format!("no camera point {i}"))),
                    _ => {
                        self.cinematic_gesture_end();
                        self.cinematics.point = index;
                        self.cinematic_show();
                        Ok(())
                    }
                }
            }
            CinematicAction::Scrub(tick) => {
                let done = self.cinematic_scrub(tick).map(|_| ());
                if done.is_ok() {
                    self.cinematic_seek_follow(true);
                }
                done
            }
            CinematicAction::ScrubEnd => {
                self.cinematic_seek_follow(false);
                Ok(())
            }
            CinematicAction::Gesture {
                index,
                position,
                orientation,
            } => self.cinematic_point_set(index, Some(position), Some(orientation), true),
            CinematicAction::EndGesture => {
                if self.cinematic_gesture_end()
                    && let Some(i) = self.cinematics.point
                {
                    self.cinematic_push_live(i);
                }
                Ok(())
            }
            CinematicAction::PointSet {
                index,
                position,
                orientation,
            } => self
                .cinematic_point_set(index, position, orientation, false)
                .map(|()| self.cinematic_push_live(index)),
            CinematicAction::ShowPoints(on) => {
                self.cinematics.hide_points = !on;
                Ok(())
            }
            CinematicAction::Step { redo } => self.cinematic_step(redo).map(|changed| {
                if changed && let Some(i) = self.cinematics.point {
                    self.cinematic_push_live(i);
                }
            }),
            CinematicAction::Play(name) => {
                let said = game::play_on(self, &name);
                self.cinematic_say(match said {
                    Ok(_) => Ok(format!("{name}: playing")),
                    Err(e) => Err(format!("{name} not played: {}", e.message)),
                });
                Ok(())
            }
            CinematicAction::Retime { shot, ticks } => self
                .cinematic_selected_name()
                .and_then(|name| self.cinematic_retime(&name, shot, ticks))
                .map(|landed| self.cinematic_landed(landed)),
            CinematicAction::AddShot {
                after,
                point,
                ticks,
                travel,
            } => self
                .cinematic_selected_name()
                .and_then(|name| self.cinematic_add_shot(&name, after, &point, ticks, travel))
                .map(|landed| self.cinematic_landed(landed)),
            CinematicAction::Undo { redo } => self.cinematic_history_step(redo).map(|stepped| {
                if !stepped {
                    self.info(format!("Cinematics: nothing to {}", if redo { "redo" } else { "undo" }));
                }
            }),
            CinematicAction::SetTravel { shot, travel } => self
                .cinematic_selected_name()
                .and_then(|name| self.cinematic_set_travel(&name, shot, travel))
                .map(|landed| self.cinematic_landed(landed)),
            CinematicAction::SetStyle { shot, style } => self
                .cinematic_selected_name()
                .and_then(|name| self.cinematic_set_style(&name, shot, style))
                .map(|landed| self.cinematic_landed(landed)),
            CinematicAction::MoveCall { span, tick } => self
                .cinematic_selected_name()
                .and_then(|name| self.cinematic_move_call(&name, span, tick))
                .map(|landed| self.cinematic_landed(landed)),
            CinematicAction::Pick(target) => {
                self.cinematic_pick(target);
                Ok(())
            }
            CinematicAction::View(view) => {
                let faster = view.speed != self.cinematics.view.speed;
                self.cinematics.view = view;
                if faster {
                    self.cinematic_speed(view.speed);
                }
                Ok(())
            }
            CinematicAction::Possess(actor) => self.cinematic_possess(&actor).map(|_| ()),
            CinematicAction::Release => self.cinematic_release().map(|_| ()),
            CinematicAction::RecordStart => self.cinematic_record_start().map(|_| ()),
            CinematicAction::RecordStop => self.cinematic_record_stop().map(|_| ()),
            CinematicAction::Preview(on) => self.cinematic_preview(on),
            CinematicAction::Tick => {
                self.cinematic_seek_pump();
                self.cinematic_preview_tick(::timeline::host_clock::Instant::now());
                if let Some((name, clip)) = self.cinematics.mouth_asked.take()
                    && self.cinematics.selected.as_ref() == Some(&name)
                {
                    self.run_cinematic(CinematicAction::Mouth(clip));
                }
                Ok(())
            }
            CinematicAction::Dismiss => {
                self.cinematics.game = None;
                Ok(())
            }
            CinematicAction::SkimGame(on) => {
                self.cinematics.skim_game = on;
                Ok(())
            }
            CinematicAction::See(see) => {
                self.cinematics.see = see;
                Ok(())
            }
            CinematicAction::Steer(on) => {
                self.cinematics.held = !on;
                Ok(())
            }
            CinematicAction::MarkerAdd { tick, name } => self.cinematic_marker_add(tick, name.as_deref()).map(|_| ()),
            CinematicAction::MarkerSet { index, tick, name } => {
                self.cinematic_marker_set(index, tick, name.as_deref()).map(|_| ())
            }
            CinematicAction::MarkerRemove(index) => self.cinematic_marker_remove(index).map(|_| ()),
            CinematicAction::Loop(on) => {
                self.cinematics.loop_play = on;
                Ok(())
            }
            CinematicAction::CurveCancel => {
                self.cinematic_curve_cancel();
                Ok(())
            }
            CinematicAction::CurveSet { recording, channel, keys } => {
                // An edit does not finish a gesture that is still a draft:
                // that one is dropped, not written under the new edit.
                self.cinematic_curve_cancel();
                self.cinematic_recording_set(&recording, &channel, keys).map(|_| ())
            }
            CinematicAction::Author { name, edit } => {
                // What a field changed is still picked.
                let stays = matches!(edit, authored::Edit::About { .. } | authored::Edit::Line(_));
                let asked = edit.clone();
                self.cinematic_author(name.as_deref(), edit).map(|at| {
                    if !stays {
                        self.cinematics.authored.picked = authored::pick_of(&asked, at);
                    }
                })
            }
            CinematicAction::AuthorDrag(edit) => self.cinematic_author_drag(edit),
            CinematicAction::AuthorEnd => {
                self.cinematic_author_end();
                Ok(())
            }
            CinematicAction::Line(changes) => self.cinematic_line(None, &changes).map(|made| self.cinematic_pick_made(&made)),
            CinematicAction::ShotHere(tick) => self.cinematic_shot_here(None, tick).map(|_| ()),
            CinematicAction::Mouth(clip) => match self.cinematic_mouth(None, clip) {
                // Its sound is on its way: `Tick` asks again.
                Err(why) if is_reading(why.message()) => {
                    self.cinematics.mouth_asked = self.cinematics.selected.clone().map(|name| (name, clip));
                    Ok(())
                }
                made => made.map(|made| self.info(made.says())),
            },
            CinematicAction::Mine => self.cinematic_mine(None).map(|name| {
                self.info(format!("Copied to {name}: everything in it can change (unsaved until Save)"));
            }),
            CinematicAction::AuthorPick(pick) => {
                self.cinematic_author_end();
                self.cinematics.authored.picked = pick;
                Ok(())
            }
            CinematicAction::NewForm(form) => {
                self.cinematics.authored.form = form;
                Ok(())
            }
            CinematicAction::New { title, template } => self
                .cinematic_new(&title, template, None)
                .map(|name| self.info(format!("New cinematic {name} (unsaved: Save writes it to the edit target)"))),
            CinematicAction::Save(name) => self.cinematic_save(name.as_deref()).map(|v| {
                self.info(format!("Saved {} to {}", v["source"].as_str().unwrap_or_default(), v["package"].as_str().unwrap_or_default()))
            }),
            CinematicAction::ImportShot { file, anchor } => self
                .cinematic_shot_import(None, &file, None, None, anchor, None)
                .map(|v| self.info(format!("Imported a {}-tick camera animation from {}", v["ticks"], file.display()))),
            CinematicAction::Stop if self.cinematics.scrubbing => {
                // The put back runs on the seek thread: the frame is not
                // held for a slow snapshot, and its answer comes through
                // `cinematic_seek_pump`.
                self.cinematics.game = Some(match self.cinematic_seek_restore() {
                    Ok(()) => Ok("putting the game back".to_owned()),
                    Err(why) => Err(format!("not stopped: {why}")),
                });
                Ok(())
            }
            CinematicAction::Stop => {
                let said = game::stop_on(self, None);
                self.cinematic_say(match said {
                    Ok(v) => Ok(format!(
                        "stopped {}",
                        v["stopped"].as_array().map_or(0, Vec::len)
                    )),
                    Err(e) => Err(format!("not stopped: {}", e.message)),
                });
                Ok(())
            }
        };
        if let Err(e) = done {
            self.error(format!("Cinematics: {}", e.message()));
        }
    }
}

impl super::App {
    fn cinematic_has_row(&self, name: &str) -> bool {
        matches!(&self.cinematics.rows, Some(Ok(rows)) if rows.iter().any(|r| r.name.eq_ignore_ascii_case(name)))
    }

    fn cinematic_selected_name(&self) -> Result<String, Refusal> {
        self.cinematics
            .selected
            .clone()
            .ok_or_else(|| Refusal::refused("no cutscene is shown"))
    }

    /// Whether `name` is one of the map's scripts.
    fn script_names(&self) -> Vec<String> {
        self.scripts_loaded()
            .map(|l| {
                l.entries
                    .iter()
                    .filter(|e| e.kind != "global")
                    .map(|e| e.source.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Cutscene `name`'s source as it is now: its pending source, else the
    /// map's decompiled one.
    pub fn cinematic_source(&self, name: &str) -> Result<String, Refusal> {
        if let Some(doc) = self.cinematics.authored.doc(name) {
            return Ok(doc.compiled().source);
        }
        if let Some(p) = self.cinematics.pending_of(name) {
            return Ok(p.source.clone());
        }
        self.cinematic_map_source(name)
    }

    /// Cutscene `name`'s source as the map's scripts hold it, decompiled.
    fn cinematic_map_source(&self, name: &str) -> Result<String, Refusal> {
        let l = self.scripts_loaded().map_err(Refusal::Refused)?;
        l.entries
            .iter()
            .find(|e| e.kind != "global" && e.source.name.eq_ignore_ascii_case(name))
            .map(|e| e.source.source.clone())
            .ok_or_else(|| Refusal::Params(format!("no cutscene {name:?} (cinematic.list names them)")))
    }

    /// Cutscene `name` as a set piece: from its source as it is now, with
    /// its animations' and recordings' lengths and its actors' placements
    /// from the map.
    pub fn cinematic_piece(&self, name: &str) -> Result<set_piece::SetPiece, Refusal> {
        self.cinematic_piece_of(name, &self.cinematic_source(name)?)
    }

    /// The script `name` of `source` as a set piece, as
    /// [`Self::cinematic_piece`] has it.
    fn cinematic_piece_of(&self, name: &str, source: &str) -> Result<set_piece::SetPiece, Refusal> {
        let row = match &self.cinematics.rows {
            Some(Ok(rows)) => rows.iter().find(|r| r.name.eq_ignore_ascii_case(name)),
            _ => None,
        };
        let name = row.map_or(name, |r| r.name.as_str());
        let scripts = self.script_names();
        let is_script = |n: &str| scripts.iter().any(|s| s.eq_ignore_ascii_case(n));
        let mut piece = self
            .cinematics
            .facts
            .with(&is_script, |l| set_piece::read_in(source, name, l))
            .map_err(Refusal::Refused)?;
        if let Ok(rows) = self.recordings_loaded() {
            piece.time_recordings(&|n: &str| {
                rows.iter()
                    .find(|r| r.recorded.name.eq_ignore_ascii_case(n))
                    .and_then(|r| u32::try_from(r.recorded.ticks).ok())
            });
        }
        for a in &mut piece.actors {
            if a.named {
                a.placed = self.object_named(&a.name);
            }
        }
        Ok(piece)
    }

    /// Where the scenario places the object named `name`: its object
    /// name's placement, as the viewport has it. The viewport has no people:
    /// theirs is the level's own.
    pub fn object_named(&self, name: &str) -> Option<Vec3> {
        let shown = || {
            let s = self.session.scenario()?;
            let n = (0..s.names.len()).find(|&n| s.names.name(n).is_some_and(|t| t.eq_ignore_ascii_case(name)))?;
            let (ty, index) = s.names.target(n)?;
            let index = usize::try_from(index).ok()?;
            let kind = s.blocks.iter().find(|b| b.def.object_type == Some(ty))?.def.kind;
            self.session
                .markers()
                .iter()
                .find(|m| m.block == kind && m.index == index)
                .map(|m| m.position)
        };
        shown().or_else(|| Some(self.cinematics.level()?.object(name)?.position))
    }

    /// Read the shown cutscene's set piece again.
    pub(crate) fn cinematic_read_piece(&mut self) {
        self.cinematics.disc.forget();
        self.cinematics.piece = self
            .cinematics
            .selected
            .clone()
            .map(|name| self.cinematic_piece(&name).map_err(|e| e.message().to_owned()));
    }

    /// Put cutscene `name`'s pending source's timeline on its row, so the
    /// playhead and the camera follow the edit.
    fn cinematic_pending_timeline(&mut self, name: &str) {
        let Some(source) = self.cinematics.pending_of(name).map(|p| p.source.clone()) else {
            return;
        };
        let scripts = self.script_names();
        let is_script = |n: &str| scripts.iter().any(|s| s.eq_ignore_ascii_case(n));
        let Some(Ok(rows)) = self.cinematics.rows.as_mut() else {
            return;
        };
        if let Some(row) = rows.iter_mut().find(|r| r.name.eq_ignore_ascii_case(name))
            && let Ok(timeline) = self
                .cinematics
                .facts
                .with(&is_script, |l| cinematic::timeline_in(&source, &row.name, l))
        {
            row.timeline = timeline;
        }
    }

    /// Give cutscene `name` the source `new`: compiled into the map when
    /// the compiler takes it, else kept as its draft with why. One undo
    /// step of the shots and of the cinematic's history.
    fn cinematic_source_edit(&mut self, name: &str, new: String) -> Result<Landed, Refusal> {
        if self.cinematics.authored.doc(name).is_some() {
            return Err(Refusal::refused(format!(
                "{name} is a package cinematic: its document is edited (cine.set {{shot, ticks}}, {{add_shot}} and {{travel}}, cinematic.point.*, cinematic.flag.*, cinematic.title.*, cine.shot.import), not its compiled source"
            )));
        }
        let key = name.to_ascii_lowercase();
        let map_before = self.cinematic_map_source(name).ok();
        // The draft goes before the compile re-reads the rows, so the
        // row's timeline is the map's again once it compiles.
        let draft_before = self.cinematics.pending.remove(&key);
        let landed = match self.script_compile(&new, Some(name), true) {
            Ok(_) => Landed::Compiled,
            Err(e) => Landed::Pending(e.line()),
        };
        // A compile re-reads the tool (same revision: the edits stay).
        self.sync_cinematics();
        let mut step = ShotStep { name: name.to_owned(), compiled: None, compile: None, draft: (draft_before, None) };
        match &landed {
            Landed::Compiled => {
                step.compiled = map_before.map(|before| (before, new));
                step.compile = self.scripts.edit.as_ref().and_then(|d| d.top(false));
            }
            Landed::Pending(why) => {
                let draft = Pending { source: new, why: why.clone() };
                self.cinematics.pending.insert(key, draft.clone());
                step.draft.1 = Some(draft);
                self.cinematic_pending_timeline(name);
            }
            // A compile lands Compiled or Pending; a document edit does not come here.
            Landed::Document => {}
        }
        self.cinematics.shot_undo.push(step);
        self.cinematic_record(history::Kind::Shot);
        self.cinematic_hold_playhead();
        self.cinematic_read_piece();
        Ok(landed)
    }

    fn cinematic_hold_playhead(&mut self) {
        if self.cinematics.row().is_some() {
            let ticks = self.cinematics.length();
            self.cinematics.playhead = self.cinematics.playhead.min(ticks);
        }
    }

    /// Make shot `shot` of cutscene `name` last `ticks`
    /// ([`set_piece::retime`]).
    pub fn cinematic_retime(&mut self, name: &str, shot: usize, ticks: u32) -> Result<Landed, Refusal> {
        self.sync_cinematics();
        if self.cinematics.authored.doc(name).is_some() {
            return self.cinematic_authored_retime(name, shot, ticks);
        }
        let source = self.cinematic_source(name)?;
        let piece = self.cinematic_piece(name)?;
        if piece.shots.get(shot).is_some_and(|s| s.ticks == ticks) {
            return Err(Refusal::Params(format!("shot {shot} is already {ticks} ticks")));
        }
        let new = set_piece::retime(&source, &piece, shot, ticks).map_err(Refusal::Params)?;
        self.cinematic_source_edit(&piece.name, new)
    }

    /// Add a shot to cutscene `name` after shot `after`
    /// ([`set_piece::add_shot`]). The camera point must be one the map
    /// has: a new point grows the scenario's camera point block, which
    /// Studio does not write.
    pub fn cinematic_add_shot(
        &mut self,
        name: &str,
        after: usize,
        point: &str,
        ticks: u32,
        travel: u32,
    ) -> Result<Landed, Refusal> {
        self.sync_cinematics();
        if self.cinematics.authored.doc(name).is_some() {
            return self.cinematic_authored_add_shot(name, after, point, ticks, travel);
        }
        let level = self.cinematic_level()?;
        let Some(i) = level.point(point) else {
            return Err(Refusal::Params(format!(
                "no camera point {point:?}: a shot cuts to a point the map has (a new point grows the camera point block, which ick does not write)"
            )));
        };
        let point = level.points[i].name.clone();
        let source = self.cinematic_source(name)?;
        let piece = self.cinematic_piece(name)?;
        let new = set_piece::add_shot(&source, &piece, after, &point, ticks, travel)
            .map_err(Refusal::Params)?;
        self.cinematic_source_edit(&piece.name, new)
    }

    /// Undo the last shot edit; `false` when there is none.
    pub fn cinematic_shot_undo(&mut self) -> Result<bool, Refusal> {
        self.cinematic_shot_step(false)
    }

    /// Undo (or, with `redo`, redo) the last shot edit; `false` when there
    /// is none. The step leaves its stack only once it is taken.
    pub fn cinematic_shot_step(&mut self, redo: bool) -> Result<bool, Refusal> {
        self.sync_cinematics();
        let t = &mut self.cinematics;
        let Some(mut step) = (if redo { t.shot_redo.pop() } else { t.shot_undo.pop() }) else {
            return Ok(false);
        };
        let done = self.cinematic_shot_put(&mut step, redo);
        let t = &mut self.cinematics;
        let stack = if done.is_ok() == redo { &mut t.shot_undo } else { &mut t.shot_redo };
        stack.push(step);
        done?;
        self.cinematics.history.stepped(history::Kind::Shot, redo);
        self.cinematic_hold_playhead();
        self.cinematic_read_piece();
        Ok(true)
    }

    /// Put cutscene `step.name` as it was before `step` (`redo`: after):
    /// the map's source, then the draft. The map's source comes back by
    /// taking back (or putting again) the step's own compile while it is
    /// the one on top of the Scripts tool's stack, else by compiling it
    /// anew: a later compile made in the Scripts tool stays.
    fn cinematic_shot_put(&mut self, step: &mut ShotStep, redo: bool) -> Result<(), Refusal> {
        if let Some((before, after)) = &step.compiled {
            let top = self.scripts.edit.as_ref().and_then(|d| d.top(redo));
            if step.compile.is_some() && top == step.compile {
                self.script_step(redo).map_err(|e| Refusal::Refused(e.line()))?;
            } else {
                let source = if redo { after } else { before };
                self.script_compile(source, Some(&step.name), true).map_err(|e| {
                    Refusal::Refused(format!("{} did not compile back: {}", step.name, e.line()))
                })?;
                step.compile = self.scripts.edit.as_ref().and_then(|d| d.top(false));
            }
        }
        let key = step.name.to_ascii_lowercase();
        match if redo { &step.draft.1 } else { &step.draft.0 } {
            Some(draft) => self.cinematics.pending.insert(key, draft.clone()),
            None => self.cinematics.pending.remove(&key),
        };
        // The rows again: the map's scripts, each draft's timeline over its
        // row.
        self.cinematics.for_rev = None;
        self.sync_cinematics();
        Ok(())
    }

    /// An edit landed on `kind`'s stack: the cinematic's history takes it,
    /// and the undone shot and point edits no longer redo.
    pub(crate) fn cinematic_record(&mut self, kind: history::Kind) {
        self.cinematics.history.push(kind);
        self.cinematics.shot_redo.clear();
        if kind != history::Kind::Authored {
            self.cinematics.authored.keys.forget_redo();
        }
        if let Some(Ok(level)) = self.cinematics.level.as_mut() {
            level.keys.forget_redo();
        }
    }

    /// Undo (or, with `redo`, redo) the cinematic's last edit, whichever
    /// stack holds it ([`history`]): a camera point's (then written to the
    /// paired game), a shot's or a recording's keys. The page's Undo and
    /// Redo and the Edit menu's (Cmd-Z, `EditOwner::Cinematic`) run this.
    /// `false` when there is none.
    pub fn cinematic_history_step(&mut self, redo: bool) -> Result<bool, Refusal> {
        self.sync_cinematics();
        while let Some(kind) = self.cinematics.history.next(redo) {
            let stepped = match kind {
                history::Kind::Point => {
                    let stepped = self.cinematic_step(redo)?;
                    if stepped && let Some(i) = self.cinematics.point {
                        self.cinematic_push_live(i);
                    }
                    stepped
                }
                history::Kind::Shot => self.cinematic_shot_step(redo)?,
                history::Kind::Curve => self.cinematic_curve_step(redo)?,
                history::Kind::Authored => self.cinematic_authored_step(redo)?,
            };
            if stepped {
                return Ok(true);
            }
            // Its stack had no step left: another tool took it back.
            self.cinematics.history.forget(redo);
        }
        Ok(false)
    }

    /// Whether the cinematic's history can undo, and redo. None for a map
    /// the page has not read yet.
    pub fn cinematic_can(&self) -> (bool, bool) {
        if !self.cinematic_read_current() {
            return (false, false);
        }
        self.cinematics.history.can()
    }

    /// The name of each step of that history, the next one first.
    pub fn cinematic_steps(&self, undo: bool) -> impl Iterator<Item = &'static str> {
        let read = self.cinematic_read_current();
        self.cinematics.history.steps(!undo).filter(move |_| read).map(history::Kind::does)
    }

    /// The tool was last read for the map open now (or for none, with none
    /// open): its history and drafts are this map's.
    fn cinematic_read_current(&self) -> bool {
        let rev = self.session.is_open().then(|| self.session.world_rev());
        self.cinematics.read_rev == rev
    }

    /// The cutscenes that hold a draft (a shot edit whose recompile
    /// failed), by name, each with why: the unsaved-edits list's rows
    /// (`App::cinematic_draft_rows`). None for a map the page has not read.
    pub fn cinematic_drafts(&self) -> Vec<(String, String)> {
        if !self.cinematic_read_current() {
            return Vec::new();
        }
        let named = |key: &str| match &self.cinematics.rows {
            Some(Ok(rows)) => rows.iter().find(|r| r.name.eq_ignore_ascii_case(key)).map(|r| r.name.clone()),
            _ => None,
        };
        self.cinematics
            .pending
            .iter()
            .map(|(key, p)| (named(key).unwrap_or_else(|| key.clone()), p.why.clone()))
            .collect()
    }

    /// Drop cutscene `name`'s draft: its row is the map's source again.
    pub fn cinematic_drop_draft(&mut self, name: &str) {
        if self.cinematics.pending.remove(&name.to_ascii_lowercase()).is_some() {
            self.cinematics.for_rev = None;
            self.sync_cinematics();
            self.cinematic_read_piece();
        }
    }

    /// The panel's line for a shot edit.
    fn cinematic_landed(&mut self, landed: Landed) {
        match landed {
            Landed::Compiled => self.info("Shot edit compiled into the map's scripts (unsaved)"),
            Landed::Pending(why) => self.info(format!(
                "Shot edit held as pending source: the scripts do not compile here ({why})"
            )),
            Landed::Document => self.info("Shot edit in the package cinematic (unsaved: Save writes it to the edit target)"),
        }
    }
}

#[cfg(test)]
#[path = "cinematics_tests.rs"]
pub(crate) mod tests;
