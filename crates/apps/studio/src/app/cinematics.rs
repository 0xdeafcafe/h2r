//! The Cinematics panel's document (docs/apps/studio/cinematics.md, slices 1
//! and 2): the open map's cutscenes, their timelines, and its camera
//! points as they are edited.
//!
//! A cutscene is a script whose own source takes the camera or frames a
//! cinematic (`hs::cinematic::Timeline::is_cinematic`). The rows come from
//! the Scripts tool's decompiled sources, so a map whose scripts do not
//! read lists none and says why. The camera points, cutscene flags and
//! titles are the scenario root's blocks (`hs::cinematic::level`), read
//! from the map with or without the scripts.
//!
//! A camera point edit rewrites the 24 bytes of its position and
//! orientation. The points as edited are diffed against the source's and
//! handed to the scenario session
//! ([`scenario_edit::Session::set_cinematic_changes`]), which writes them
//! with the map and counts them as unsaved. The undo stack is the
//! [`Level`]'s: the points before each edit, one step for a whole drag.
//!
//! Playing is the paired game's (`cinematic.play`, `cinematic.stop`,
//! `crate::api::cinematics::game_call`). Scrubbing is Studio's own: the
//! camera the timeline has at a tick ([`pose_at`]), shown through the Game
//! panel's free view.

use hs::cinematic::level::{self, CameraPoint, Flag, Title};
use hs::cinematic::{self, Form, Timeline};
use scenario_edit::geometry::{self, Camera, Exact, Vec3};
use serde_json::json;

use crate::play::camera::{Mode, Pose};

/// The panel's sentence for a map none of whose scripts is a cutscene.
pub const NONE: &str = "None of this map's scripts takes the camera.";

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
    undo: Vec<Vec<CameraPoint>>,
    redo: Vec<Vec<CameraPoint>>,
    /// The points before the drag in progress.
    gesture: Option<Vec<CameraPoint>>,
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
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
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

/// What the panel and the API ask of the document.
#[derive(Clone, Debug, PartialEq)]
pub enum CinematicAction {
    /// Show cutscene `name` (without case) and put the playhead at 0.
    Select(String),
    /// The camera point the viewport's gizmo and the panel's fields edit.
    SelectPoint(Option<usize>),
    /// Put the playhead at a tick of the selected cutscene.
    Scrub(u32),
    /// Have the Game panel look through the playhead's camera, or give
    /// the view back to the player.
    LookThrough(bool),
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
    /// What the game said to the last call or live write: `Ok` a line,
    /// `Err` why not.
    pub game: Option<Result<String, String>>,
}

impl CinematicsTool {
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

    /// The camera at the playhead of the shown cutscene.
    pub fn camera(&self) -> Option<Placed> {
        pose_at(&self.row()?.timeline, &self.level()?.points, self.playhead)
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

    /// The Game panel's free view from here. The view has no roll, and
    /// its pitch stops short of straight up and down.
    pub fn pose(&self) -> Pose {
        let limit = agent_proto_render::ViewParams::PITCH_LIMIT;
        Pose {
            eye: self.position,
            yaw: self.orientation[0],
            pitch: self.orientation[1].clamp(-limit, limit),
            // A Halo 2 camera point holds no lens; the script's
            // camera_set_field_of_view is slice 3.
            fov: crate::play::camera::DEFAULT_FOV,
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

/// The cutscenes among `scripts` (name, kind, decompiled source), and the
/// scripts whose source did not read.
pub fn rows(scripts: &[(&str, &str, &str)], flags: &[Flag]) -> (Vec<Row>, Vec<(String, String)>) {
    let is_script = |name: &str| scripts.iter().any(|(n, ..)| n.eq_ignore_ascii_case(name));
    let (mut rows, mut unread) = (Vec::new(), Vec::new());
    for (name, kind, source) in scripts {
        match cinematic::timeline(source, name, &is_script) {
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
    let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().expect("four bytes"));
    let (count, address) = (word(field.0) as usize, word(field.0 + 4));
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
    Ok(Level::new(
        points_at,
        points
            .iter()
            .filter_map(|e| CameraPoint::parse(e))
            .collect(),
        flags.iter().filter_map(|e| Flag::parse(e)).collect(),
        titles.iter().filter_map(|e| Title::parse(e)).collect(),
    ))
}

/// The first authored multiplayer camera, with the editor's default lens.
pub(super) fn opening_camera(source: &scenario_edit::MapSource) -> Option<Camera> {
    let mut map = source.open().ok()?;
    if map.header().cache_type != map::CacheType::Multiplayer {
        return None;
    }
    let level = read(&mut map).ok()?;
    let point = level.points.first()?;
    if !point.position.iter().chain(&point.orientation).all(|x| x.is_finite()) {
        return None;
    }
    let [forward, _, up] = geometry::rotation(point.orientation);
    let horizontal = forward[0].hypot(forward[1]);
    let mut camera = Camera {
        yaw: (-forward[1]).atan2(-forward[0]),
        pitch: (-forward[2]).atan2(horizontal).clamp(-1.5, 1.5),
        distance: 1.0,
        ..Camera::default()
    };
    camera.target = geometry::add(point.position, camera.forward());
    let (near, far) = camera.near_far();
    camera.exact = Some(Exact {
        eye: point.position,
        forward,
        up,
        near,
        far,
    });
    Some(camera)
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
        if self.cinematics.for_rev == Some(rev) {
            return;
        }
        self.cinematics = CinematicsTool {
            for_rev: Some(rev),
            ..CinematicsTool::default()
        };
        if rev.is_none() {
            return;
        }
        let level = self
            .session
            .source()
            .ok_or_else(|| "no map is open".to_owned())
            .and_then(|s| s.open().map_err(|e| e.to_string()))
            .and_then(|mut map| read(&mut map));
        let flags: &[Flag] = level.as_ref().map(|l| l.flags.as_slice()).unwrap_or(&[]);
        let listed = self.scripts_loaded().map(|l| {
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
            rows(&scripts, flags)
        });
        let (rows, unread) = match listed {
            Ok((rows, unread)) => (Ok(rows), unread),
            Err(why) => (Err(why), Vec::new()),
        };
        self.cinematics.selected = rows
            .as_ref()
            .ok()
            .and_then(|r| r.first())
            .map(|r| r.name.clone());
        self.cinematics.rows = Some(rows);
        self.cinematics.unread = unread;
        self.cinematics.level = Some(level);
    }

    fn cinematic_level(&mut self) -> Result<&mut Level, Refusal> {
        self.sync_cinematics();
        match self.cinematics.level.as_mut() {
            None => Err(Refusal::refused("open a map to edit its camera points")),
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
            return Err(Refusal::refused("open a map to edit its camera points"));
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
            level.gesture.get_or_insert(before);
        } else {
            level.undo.push(level.gesture.take().unwrap_or(before));
            level.redo.clear();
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
        let Some(before) = level.gesture.take() else {
            return false;
        };
        if before != level.points {
            level.undo.push(before);
            level.redo.clear();
        }
        true
    }

    /// Whether a drag on a camera point is in progress.
    pub fn cinematic_in_gesture(&self) -> bool {
        self.cinematics.level().is_some_and(|l| l.gesture.is_some())
    }

    /// Undo (or, with `redo`, redo) the last camera point edit; `false`
    /// when there is none.
    pub fn cinematic_step(&mut self, redo: bool) -> Result<bool, Refusal> {
        self.cinematic_gesture_end();
        let level = self.cinematic_level()?;
        let Some(target) = (if redo {
            level.redo.pop()
        } else {
            level.undo.pop()
        }) else {
            return Ok(false);
        };
        match self.cinematic_apply(target.clone()) {
            Ok(now) => {
                let level = self.cinematic_level()?;
                let stack = if redo {
                    &mut level.undo
                } else {
                    &mut level.redo
                };
                stack.push(now);
                self.cinematic_show();
                Ok(true)
            }
            Err(e) => {
                let level = self.cinematic_level()?;
                let stack = if redo {
                    &mut level.redo
                } else {
                    &mut level.undo
                };
                stack.push(target);
                Err(e)
            }
        }
    }

    /// Show cutscene `name` with the playhead at its first tick.
    pub fn cinematic_select(&mut self, name: &str) -> Result<(), Refusal> {
        self.sync_cinematics();
        let rows = match self.cinematics.rows.as_ref() {
            None => return Err(Refusal::refused("open a map to see its cutscenes")),
            Some(Err(why)) => return Err(Refusal::Refused(why.clone())),
            Some(Ok(rows)) => rows,
        };
        let row = rows
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                Refusal::Params(format!("no cutscene {name:?} (cinematic.list names them)"))
            })?;
        self.cinematics.selected = Some(row.name.clone());
        self.cinematics.playhead = 0;
        self.cinematic_show();
        Ok(())
    }

    /// Put the playhead at `tick` of the shown cutscene (held to its
    /// length) and give the camera there, when the timeline has one.
    pub fn cinematic_scrub(&mut self, tick: u32) -> Result<Option<Placed>, Refusal> {
        self.sync_cinematics();
        let ticks = self
            .cinematics
            .row()
            .ok_or_else(|| Refusal::refused("no cutscene is shown"))?
            .timeline
            .ticks;
        self.cinematics.playhead = tick.min(ticks);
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
        picked.or_else(|| tool.camera())
    }

    /// Whether Studio's own game is there to look through.
    pub fn cinematic_can_look(&self) -> bool {
        self.pairing
            .link
            .as_deref()
            .is_some_and(|l| l.own.is_some())
    }

    /// With look-through on, have the Game panel draw from the camera.
    fn cinematic_show(&mut self) {
        if !self.cinematics.look_through || !self.cinematic_can_look() {
            return;
        }
        if let Some(placed) = self.cinematic_view() {
            self.pairing.view.choose(Mode::Free, Some(placed.pose()));
        }
    }

    /// Switch look-through. Off gives the view back to the player.
    pub fn cinematic_look(&mut self, on: bool) -> Result<(), Refusal> {
        if on && !self.cinematic_can_look() {
            return Err(Refusal::refused(
                "look-through draws in Studio's own game: start it from the Game panel",
            ));
        }
        let was = std::mem::replace(&mut self.cinematics.look_through, on);
        if on {
            self.cinematic_show();
        } else if was && self.cinematic_can_look() {
            self.pairing.view.choose(Mode::Player, None);
        }
        Ok(())
    }

    /// Write point `index` as it is now into the paired game's scenario
    /// (`cinematic.point.set`), so a cutscene played next uses it. Without
    /// a paired game there is nothing to write and nothing is said.
    pub fn cinematic_push_live(&mut self, index: usize) {
        let paired = self
            .pairing
            .published
            .as_ref()
            .is_some_and(|s| s["state"] == "connected");
        let Some(p) = self
            .cinematics
            .level()
            .and_then(|l| l.points.get(index))
            .cloned()
        else {
            return;
        };
        if !paired {
            return;
        }
        let params = json!({"name": p.name, "position": p.position, "orientation": p.orientation});
        let said =
            crate::api::cinematics::game_call(self, agent_proto::cinematic::POINT_SET, params);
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
            CinematicAction::Scrub(tick) => self.cinematic_scrub(tick).map(|_| ()),
            CinematicAction::LookThrough(on) => self.cinematic_look(on),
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
                let said = crate::api::cinematics::play_on(self, &name);
                self.cinematics.game = Some(match said {
                    Ok(_) => Ok(format!("{name}: playing")),
                    Err(e) => Err(format!("{name} not played: {}", e.message)),
                });
                Ok(())
            }
            CinematicAction::Stop => {
                let said = crate::api::cinematics::stop_on(self, None);
                self.cinematics.game = Some(match said {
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

#[cfg(test)]
#[path = "cinematics_tests.rs"]
pub(crate) mod tests;
