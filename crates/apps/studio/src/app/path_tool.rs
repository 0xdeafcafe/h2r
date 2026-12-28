//! The Path tool on an open level (docs/tools/path-array/studio-path-tool.md):
//! draw a curve, pick pieces from the level's palettes and repeat them along
//! it. `path_array` does the maths; this holds the path in hand, turns its
//! placements into scenario placements and keeps each path's recipe.
//!
//! - **One step each.** Placing, changing and removing a path is one
//!   scenario command: the old pieces out, the new ones in. Undo and Redo
//!   are the scenario's own.
//! - **The recipe follows the pieces.** Every write remembers the recipe
//!   with the identity of each placement it made ([`Revision`]). A path is
//!   whatever revision still has pieces in the scenario, so a step back
//!   brings back the pieces and the recipe that made them together.
//! - **On disk** the recipes are a JSON file beside the saved map
//!   ([`FILE`]); the map holds plain placements only. Opening the map again
//!   finds each path's pieces by where the recipe puts them.
//!
//! The pointer and the panel are `viewport::path_tool`; `path.*`
//! (`api::path`) calls the functions here.

use std::cell::OnceCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use hostfs::{self as fs, PathExt};
use map::TagId;
use path_array::{ControlPoint, Layout, PathRecipe, PieceSpec};
use scenario_edit::edit::{Command, Op};
use scenario_edit::geometry::{self, Bounds, Marker, Vec3};
use scenario_edit::layout::{self, FieldDef};
use scenario_edit::scenario::PlacementId;
use scenario_edit::{BlockKind, Role};
use serde::{Deserialize, Serialize};

use super::App;
use crate::viewport::desk::{Desk, DeskMut, ToolStore};
use crate::viewport::world_marks::Marks;

/// The recipes' file in a map package's `sources/<map>/`. Beside a map file
/// it is the map's name with this as its extension.
pub const FILE: &str = "paths.json";

/// How near a placement is to where a stored recipe puts a piece to be that
/// piece, world units.
const SAME_PLACE: f32 = 1e-3;

/// The default spacing length when the model has no measured length, in world units.
const PLAIN_LENGTH: f64 = 1.0;

const NO_LEVEL: &str = "Open a level first: a path places pieces on it";

/// One of the pieces a path repeats: an item of a block's palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub block: BlockKind,
    pub palette: usize,
    /// How far ahead of the model's origin its middle is, world units: the
    /// curve puts a piece's middle, the scenario its origin.
    pub middle: f64,
}

/// A path to place: the curve with its options, and the piece behind each
/// of the recipe's lengths.
#[derive(Clone, Debug, PartialEq)]
pub struct PathDoc {
    pub recipe: PathRecipe,
    /// One for each of `recipe.pieces`.
    pub pieces: Vec<Piece>,
}

impl Default for PathDoc {
    /// No points and no pieces yet.
    fn default() -> Self {
        Self { recipe: PathRecipe { pieces: Vec::new(), ..Default::default() }, pieces: Vec::new() }
    }
}

/// Where one piece goes, as a scenario placement holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Put {
    pub piece: Piece,
    pub at: Vec3,
    /// Yaw, pitch and roll, radians.
    pub ypr: Vec3,
    pub scale: f32,
}

impl PathDoc {
    /// The recipe fitted, or why it cannot be.
    pub fn layout(&self) -> Result<Layout, String> {
        if self.pieces.is_empty() {
            return Err("Pick a piece to repeat".into());
        }
        if self.pieces.len() != self.recipe.pieces.len() {
            return Err(format!("{} pieces but {} lengths", self.pieces.len(), self.recipe.pieces.len()));
        }
        if let Some(i) = self.recipe.points.iter().position(|p| p.scale <= 0.0) {
            return Err(format!("point {i}'s scale must be over 0"));
        }
        self.recipe.place().map_err(|e| e.to_string())
    }

    /// The scenario placements of `layout`. A placement has one scale, so a
    /// stretch (`scale_to_fit`) moves the pieces and does not lengthen them.
    pub fn puts(&self, layout: &Layout) -> Vec<Put> {
        layout
            .placements
            .iter()
            .map(|p| {
                let piece = self.pieces[p.piece];
                let back = piece.middle * p.scale;
                Put {
                    piece,
                    at: [0, 1, 2].map(|k| (p.position[k] - p.forward[k] * back) as f32),
                    ypr: ypr_of(p.forward, p.up),
                    scale: p.scale as f32,
                }
            })
            .collect()
    }

    /// The curve as points to draw, closed back to its start when the path
    /// is. Empty for no curve.
    pub fn line(&self) -> Vec<Vec3> {
        let Ok(curve) = self.recipe.curve() else { return Vec::new() };
        let mut line: Vec<Vec3> =
            curve.even_frames((curve.segment_count() * 24).clamp(2, 1200)).iter().map(|f| f.position.map(|n| n as f32)).collect();
        if curve.is_closed() {
            line.extend(line.first().copied());
        }
        line
    }
}

/// Yaw, pitch and roll (radians) of a piece facing `forward` with `up`:
/// [`geometry::rotation`] the other way round.
pub fn ypr_of(forward: [f64; 3], up: [f64; 3]) -> Vec3 {
    let pitch = forward[2].clamp(-1.0, 1.0).asin();
    let yaw = forward[1].atan2(forward[0]);
    let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
    // Left and up before the roll: up is cos(roll) of one and -sin(roll) of
    // the other.
    let left0 = [-sy, cy, 0.0];
    let up0 = [-sp * cy, -sp * sy, cp];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let roll = (-dot(up, left0)).atan2(dot(up, up0));
    [yaw as f32, pitch as f32, roll as f32]
}

// The curve's points.

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

fn len(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// Give point `i` handles from its neighbours: a third of the way to each,
/// straight at them for a corner, along the line between them when smooth.
pub fn auto_handles(points: &mut [ControlPoint], i: usize, closed: bool, smooth: bool) {
    let n = points.len();
    if i >= n {
        return;
    }
    let at = points[i].position;
    let wraps = closed && n > 2;
    let before = i.checked_sub(1).or(wraps.then_some(n - 1));
    let after = if i + 1 < n { Some(i + 1) } else { wraps.then_some(0) };
    let (prev, next) = (before.map(|k| points[k].position), after.map(|k| points[k].position));
    let toward = |q: Option<[f64; 3]>| q.map_or([0.0; 3], |q| sub(q, at).map(|n| n / 3.0));
    let (mut back, mut on) = (toward(prev), toward(next));
    if smooth
        && let (Some(a), Some(b)) = (prev, next)
    {
        let way = sub(b, a);
        let whole = len(way);
        if whole > 1e-9 {
            let (reach_back, reach_on) = (len(back), len(on));
            back = way.map(|n| -n / whole * reach_back);
            on = way.map(|n| n / whole * reach_on);
        }
    }
    points[i].handle_in = back;
    points[i].handle_out = on;
}

/// Whether the curve runs straight through point `p`: its handles point
/// opposite ways.
pub fn is_smooth(p: &ControlPoint) -> bool {
    let (a, b) = (len(p.handle_in), len(p.handle_out));
    let dot: f64 = (0..3).map(|k| p.handle_in[k] * p.handle_out[k]).sum();
    a > 1e-9 && b > 1e-9 && dot < -0.999 * a * b
}

/// Put a point halfway along the segment after point `i`; the curve keeps
/// its shape. The new point's index, `None` when no segment follows `i`.
pub fn split(points: &mut Vec<ControlPoint>, closed: bool, i: usize) -> Option<usize> {
    let n = points.len();
    if n < 2 || i >= n || (i + 1 == n && !closed) {
        return None;
    }
    let j = (i + 1) % n;
    let (a, b) = (points[i].clone(), points[j].clone());
    let add = |p: [f64; 3], h: [f64; 3]| [p[0] + h[0], p[1] + h[1], p[2] + h[2]];
    let (p0, p1, p2, p3) = (a.position, add(a.position, a.handle_out), add(b.position, b.handle_in), b.position);
    let (q0, q1, q2) = (mix(p0, p1, 0.5), mix(p1, p2, 0.5), mix(p2, p3, 0.5));
    let (r0, r1) = (mix(q0, q1, 0.5), mix(q1, q2, 0.5));
    let middle = mix(r0, r1, 0.5);
    points[i].handle_out = sub(q0, p0);
    points[j].handle_in = sub(q2, p3);
    points.insert(
        i + 1,
        ControlPoint {
            position: middle,
            handle_in: sub(r0, middle),
            handle_out: sub(r1, middle),
            tilt: (a.tilt + b.tilt) * 0.5,
            scale: (a.scale + b.scale) * 0.5,
        },
    );
    Some(i + 1)
}

// The tool.

/// What a drag on the picture moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Point(usize),
    /// A point's incoming handle.
    In(usize),
    /// A point's outgoing handle.
    Out(usize),
}

/// A drag in hand, and the path before it (Esc puts it back).
#[derive(Clone, Debug)]
pub struct Drag {
    pub grip: Grip,
    pub before: PathDoc,
    /// Where on the picture it was taken, pixels.
    pub from: [f32; 2],
    /// The pointer went far enough for a drag: a click only picks.
    pub moving: bool,
}

/// One write of a path: its recipe and the placements it made.
struct Revision {
    id: String,
    doc: PathDoc,
    group: Vec<(BlockKind, PlacementId)>,
    line: Vec<Vec3>,
}

/// A path whose pieces are in the scenario.
#[derive(Clone, Debug)]
pub struct Placed {
    pub id: String,
    revision: usize,
    /// Its pieces' entries, in order along the path.
    pub entries: Vec<(BlockKind, usize)>,
    /// How many of the pieces it placed are gone (deleted by hand).
    pub missing: usize,
}

/// What a write does to one block.
#[derive(Clone, Debug, PartialEq)]
pub struct Budget {
    pub block: BlockKind,
    /// Entries as the scenario is, and after the write.
    pub now: usize,
    pub after: usize,
    /// The engine's most, when it has one.
    pub max: Option<usize>,
    /// Why the block cannot take them.
    pub off: Option<String>,
}

/// The path in hand as it would be placed.
#[derive(Clone, Debug)]
pub struct Preview {
    doc: PathDoc,
    rev: u64,
    pub line: Vec<Vec3>,
    pub layout: Result<Layout, String>,
    pub(crate) puts: Vec<Put>,
    pub(crate) meshes: OnceCell<PreviewMeshes>,
    pub budget: Vec<Budget>,
}

impl Preview {
    /// The scenario placements it comes to.
    pub fn puts(&self) -> Vec<Put> {
        self.puts.clone()
    }

    /// Why it cannot be placed.
    pub fn off(&self) -> Option<&str> {
        match &self.layout {
            Err(why) => Some(why),
            Ok(l) if l.placements.is_empty() => Some("No piece fits: the path is shorter than one"),
            Ok(_) => self.budget.iter().find_map(|b| b.off.as_deref()),
        }
    }
}

/// The picture of the draft, with the pieces that the renderer could draw.
#[derive(Clone, Debug, Default)]
pub(crate) struct PreviewMeshes {
    pub(crate) marks: Marks,
    pub(crate) loading: usize,
    pub(crate) missing: usize,
    pub(crate) over_limit: usize,
}

/// The Path tool's state (`App::path_tool`).
#[derive(Default)]
pub struct PathTool {
    /// The tool is in hand: the viewport's clicks draw and edit the path.
    pub on: bool,
    /// The path in hand: a new one, or a copy of the picked one.
    pub doc: PathDoc,
    /// The placed path picked.
    pub id: Option<String>,
    /// The control point picked.
    pub point: Option<usize>,
    pub drag: Option<Drag>,
    /// The picked path was changed and is not written yet.
    pub dirty: bool,
    /// A new path set aside while a placed one is picked.
    draft: Option<PathDoc>,
    /// Current unplaced drawing at the end of the last gesture.
    settled: PathDoc,
    changed: bool,
    history: super::step_order::Steps<PathDoc>,
    /// The path the one in hand was before an undo took its pieces.
    was: Option<String>,
    revisions: Vec<Revision>,
    /// The open level (`Session::world_rev`) all this is about.
    world: Option<u64>,
    placed: Vec<Placed>,
    /// The placements (`Session::placement_rev`) `placed` was found in.
    placed_at: Option<u64>,
    preview: Option<Preview>,
    /// Models streamed for the draft by the browser's level reader.
    pub(crate) preview_models: HashMap<TagId, super::piece_models::Model>,
    /// A recipe file that did not read: a save leaves it alone.
    unread: Option<PathBuf>,
    /// How many recipes the map's file may still hold were forgotten
    /// ([`App::path_bake`]), and how many of those a save has written.
    baked: u32,
    baked_saved: u32,
}

impl PathTool {
    /// The drawing either in hand or set aside while editing a placed path.
    pub(crate) fn unplaced(&self) -> Option<&PathDoc> {
        if self.id.is_none() && !self.doc.recipe.points.is_empty() {
            Some(&self.doc)
        } else {
            self.draft.as_ref()
        }
    }

    /// The paths whose pieces are in the scenario, oldest first.
    pub fn placed(&self) -> &[Placed] {
        &self.placed
    }

    pub fn find(&self, id: &str) -> Option<&Placed> {
        self.placed.iter().find(|p| p.id == id)
    }

    /// The recipe `placed` was made from.
    pub fn doc_of(&self, placed: &Placed) -> &PathDoc {
        &self.revisions[placed.revision].doc
    }

    /// The curve of `placed`, to draw.
    pub fn line_of(&self, placed: &Placed) -> &[Vec3] {
        &self.revisions[placed.revision].line
    }

    /// The preview as last made ([`DeskMut::path_preview`] makes it): what the
    /// world marks read.
    pub fn preview_made(&self) -> Option<&Preview> {
        self.preview.as_ref()
    }

    /// A draft that should draw meshes. A settled path is already present
    /// as level geometry.
    pub(crate) fn mesh_preview(&self) -> Option<&Preview> {
        let moving = self.drag.as_ref().is_some_and(|drag| drag.before != self.doc);
        self.preview.as_ref().filter(|preview| {
            self.on && (self.id.is_none() || self.dirty || moving)
                && preview.doc == self.doc && !preview.puts.is_empty()
        })
    }

    /// The first `path-<n>` no path has had on this level.
    fn new_id(&self) -> String {
        (1..)
            .map(|n| format!("path-{n}"))
            .find(|id| self.revisions.iter().all(|r| r.id != *id))
            .expect("there is always another number")
    }

    /// Note an edit of the path in hand: a placed one is written when the
    /// gesture ends ([`DeskMut::path_settle`]).
    pub fn touch(&mut self) {
        self.dirty = self.id.is_some();
        self.changed = !self.dirty;
        self.was = None;
    }

    /// Put a dragged point back. Whether there was a drag.
    pub fn cancel_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else { return false };
        self.doc = drag.before;
        self.dirty = false;
        true
    }

    /// Add a point at the path's end, its handles and its neighbour's
    /// carrying the curve through it.
    pub fn push_point(&mut self, at: Vec3) {
        let recipe = &mut self.doc.recipe;
        recipe.points.push(ControlPoint::corner(at.map(f64::from)));
        let i = recipe.points.len() - 1;
        let closed = recipe.closed;
        auto_handles(&mut recipe.points, i, closed, true);
        if i > 0 {
            auto_handles(&mut recipe.points, i - 1, closed, true);
        }
        if closed {
            auto_handles(&mut recipe.points, 0, closed, true);
        }
        self.point = Some(i);
        self.touch();
    }

    /// Join the path's end to its start, or part them. An end without the
    /// handle a loop needs gets it.
    pub fn set_closed(&mut self, closed: bool) {
        let recipe = &mut self.doc.recipe;
        recipe.closed = closed;
        let last = recipe.points.len().saturating_sub(1);
        if closed && last > 1 {
            let bare = |h: [f64; 3]| len(h) < 1e-9;
            if bare(recipe.points[0].handle_in) {
                auto_handles(&mut recipe.points, 0, true, true);
            }
            if bare(recipe.points[last].handle_out) {
                auto_handles(&mut recipe.points, last, true, true);
            }
        }
        self.touch();
    }

    /// Take the picked point out of the path in hand. A placed path keeps
    /// the two a curve needs.
    pub fn remove_point(&mut self) -> Result<(), String> {
        let i = self.point.filter(|i| *i < self.doc.recipe.points.len()).ok_or("Pick a point first")?;
        if self.id.is_some() && self.doc.recipe.points.len() <= 2 {
            return Err("A path needs two points: remove the path instead".into());
        }
        self.doc.recipe.points.remove(i);
        self.point = i.checked_sub(1).or((!self.doc.recipe.points.is_empty()).then_some(0));
        self.touch();
        Ok(())
    }
}

/// What a save, the socket and the panel call.
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Read the picked palette models through the same model reader that
    /// supplies the Place tool. A draft can use a model with no placements.
    pub(crate) fn read_path_preview_models(&mut self) {
        use super::piece_models::Model;
        use std::collections::BTreeMap;
        if self.path_tool.on {
            self.desk_mut().path_preview();
        }
        let mut wanted = BTreeMap::new();
        let desk = self.desk();
        if let (Some(preview), Some(scenario)) = (desk.path_tool.mesh_preview(), desk.session.scenario()) {
            for put in &preview.puts {
                let Some(tag) = desk.path_preview_marker(put).and_then(|marker| marker.object) else { continue };
                if let Some(info) = scenario.tags.get(&tag)
                    && let Some(path) = info.name.as_deref()
                {
                    wanted.entry(tag).or_insert_with(|| format!("tag:{}:{path}", info.group));
                }
            }
        }
        let models = &mut self.path_tool.preview_models;
        let old_len = models.len();
        models.retain(|tag, _| wanted.contains_key(tag));
        let mut changed = models.len() != old_len;
        let mut loading = false;
        for (tag, id) in wanted {
            if matches!(self.path_tool.preview_models.get(&tag), Some(Model::Ready(_) | Model::None(_))) {
                continue;
            }
            let model = self.piece_model(&id);
            let pending = matches!(model, Model::Reading);
            loading |= pending;
            changed |= self.path_tool.preview_models.insert(tag, model).is_none() || !pending;
        }
        if changed {
            self.desk_mut().path_preview_models_changed();
        }
        if loading {
            crate::perf::keep_drawing("the path's models");
        }
    }

    /// Unplaced edits join the map timeline only while this draft is in hand.
    pub(super) fn path_steps(&self, undo: bool) -> impl Iterator<Item = (u64, &'static str)> {
        let t = &self.path_tool;
        let active = t.on && t.id.is_none() && t.was.is_none() && t.world == Some(self.session.world_rev())
            && self.front_page() == super::shell::Page::World;
        let made = self.session.step_serial().max(self.tags.newest_step()).unwrap_or(0);
        t.history.in_turn(undo, made).filter(move |_| active).map(|s| (s.number, "change the path preview"))
    }

    pub(super) fn step_path(&mut self, undo: bool) -> bool {
        let t = &mut self.path_tool;
        t.cancel_drag();
        let Some(taken) = t.history.take(undo) else { return false };
        let other = std::mem::replace(&mut t.doc, taken.step);
        t.history.took(other, taken.number, undo, &self.session.step_clock());
        t.settled.clone_from(&t.doc);
        t.point = t.point.filter(|i| *i < t.doc.recipe.points.len());
        t.changed = false;
        true
    }

    /// Forget path `id`'s recipe and leave its pieces as plain placements.
    /// It writes nothing in the scenario, so it is no undo step; the map's
    /// recipe file holds the path until a save, so the map counts as
    /// unsaved ([`Self::paths_unsaved`]).
    pub fn path_bake(&mut self, id: &str) -> Result<usize, String> {
        self.desk_mut().paths_follow();
        let n = self.path_tool.find(id).ok_or_else(|| format!("no path {id:?} on this level"))?.entries.len();
        if self.path_tool.id.as_deref() == Some(id) {
            self.desk_mut().path_select(None)?;
        }
        self.path_tool.revisions.retain(|r| r.id != id);
        self.path_tool.placed_at = None;
        // The file it is in, or will be once the write under way lands.
        #[cfg(feature = "native")]
        let (saved, busy) = (self.saved_path().map(paths_file_beside), self.saves.busy());
        #[cfg(not(feature = "native"))]
        let (saved, busy) = (None, false);
        let file: Option<PathBuf> = saved.or_else(|| self.desk().paths_file(&self.tool_store()));
        if file.is_some_and(|f| self.path_tool.unread.as_ref() != Some(&f) && (busy || f.fs_exists())) {
            self.path_tool.baked += 1;
        }
        self.desk_mut().paths_follow();
        self.info(format!("{id} is {n} plain placements"));
        Ok(n)
    }
}

/// What a save writes beside the map.
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The recipe file of the open map in the map package at `dir`.
    #[cfg(feature = "native")]
    pub fn paths_file_in(&self, dir: &Path) -> PathBuf {
        paths_file_in(&self.session, dir)
    }

    /// The recipes of the paths the level has now. A save takes them with
    /// the map it writes: both are of the same moment.
    pub fn paths_now(&mut self) -> Recipes {
        self.desk_mut().paths_follow();
        let desk = self.desk();
        let paths = desk
            .path_tool
            .placed
            .iter()
            .map(|p| {
                let doc = desk.path_tool.doc_of(p);
                Stored { id: p.id.clone(), recipe: doc.recipe.clone(), pieces: doc.pieces.iter().map(|p| desk.path_stored(p)).collect() }
            })
            .collect();
        Recipes { stored: StoredPaths { paths }, unread: self.path_tool.unread.clone(), baked: self.path_tool.baked }
    }

    /// Whether the open map's recipe file holds a path its pieces were
    /// kept without: opening the map again would bring it back.
    pub fn paths_unsaved(&self) -> bool {
        let t = &self.path_tool;
        t.world == Some(self.session.world_rev()) && t.baked != t.baked_saved
    }

    /// What of the open map only a save of the whole map keeps: the
    /// scenario's own ([`scenario_edit::Session::edits_beyond_lines`]) and
    /// its paths' recipes, less what the level document
    /// ([`super::level_file`]) and the package's pictures
    /// ([`Self::save_pictures`]) hold.
    pub fn edits_beyond_lines(&self) -> Vec<&'static str> {
        let mut beyond = self.session.edits_beyond_lines();
        if self.level_goes_to_package() {
            // A package was given the pictures as they are.
            let pictures = self.textures.not_kept().is_empty();
            let level = self.session.scenario();
            let scripts = level.is_some_and(scenario_edit::Scenario::scripts_said);
            let cameras = level.is_some_and(|s| s.cameras_doc().is_ok());
            let recordings = level.is_some_and(scenario_edit::Scenario::recordings_said);
            beyond.retain(|kind| match *kind {
                "placements" | "areas" | "AI marks" | "encounters" | "plants" | "creatures" | "fog" => false,
                "scripts" => !scripts,
                "cinematics" => !cameras,
                "recordings" => !recordings,
                "bitmaps" => !pictures,
                _ => true,
            });
        } else {
            beyond.extend(self.paths_unsaved().then_some("paths"));
        }
        beyond
    }

    /// The open map's own save wrote `recipes`: a path kept as pieces since
    /// is still unsaved.
    pub fn paths_landed(&mut self, recipes: &Recipes) {
        self.path_tool.baked_saved = recipes.baked;
    }

    /// Write `recipes` to `file`, once the placements they made are saved.
    /// With no path and no file there is nothing to write. False when they
    /// could not be written; the log says why.
    pub fn paths_saved(&mut self, file: &Path, recipes: &Recipes) -> bool {
        if recipes.stored.paths.is_empty() && !file.fs_exists() {
            return true;
        }
        if recipes.unread.as_deref() == Some(file) {
            self.error(format!("the paths are not saved: {} did not read, so it is left as it is", file.display()));
            return false;
        }
        let written = serde_json::to_string_pretty(&recipes.stored).map_err(|e| e.to_string()).and_then(|text| {
            if let Some(dir) = file.parent() {
                fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            fs::write(file, text + "\n").map_err(|e| e.to_string())
        });
        if let Err(e) = &written {
            self.error(format!("the map is saved, its paths are not: {}: {e}", file.display()));
        }
        written.is_ok()
    }
}

impl Desk<'_> {
    /// Why no path can be drawn, if none can.
    pub(crate) fn path_off(&self) -> Option<&'static str> {
        if self.session.scenario().is_none() {
            return Some(NO_LEVEL);
        }
        #[cfg(feature = "native")]
        if self.forge_mode {
            return Some(super::forge_mode::USE_PANEL);
        }
        None
    }

    /// Each path's newest revision with a piece in the scenario.
    fn paths_placed(&self) -> Vec<Placed> {
        let revisions = &self.path_tool.revisions;
        let Some(s) = self.session.scenario().filter(|_| !revisions.is_empty()) else { return Vec::new() };
        let mut entries: HashMap<(BlockKind, PlacementId), usize> = HashMap::new();
        let blocks: HashSet<BlockKind> = revisions.iter().flat_map(|r| r.group.iter().map(|g| g.0)).collect();
        for kind in blocks {
            let block = s.block(kind);
            entries.extend((0..block.len()).filter_map(|i| Some(((kind, block.placement_id(i)?), i))));
        }
        let mut out: Vec<Placed> = Vec::new();
        for (revision, r) in revisions.iter().enumerate().rev() {
            if out.iter().any(|p| p.id == r.id) {
                continue;
            }
            let here: Vec<_> = r.group.iter().filter_map(|g| Some((g.0, *entries.get(g)?))).collect();
            if !here.is_empty() {
                out.push(Placed { id: r.id.clone(), revision, missing: r.group.len() - here.len(), entries: here });
            }
        }
        out.sort_by_key(|p| revisions.iter().position(|r| r.id == p.id));
        out
    }

    /// `doc` as it would be placed in the stead of the entries `old`.
    pub(crate) fn path_preview_of(&self, doc: PathDoc, old: &[(BlockKind, usize)]) -> Preview {
        let layout = doc.layout();
        let puts = layout.as_ref().map_or_else(|_| Vec::new(), |l| doc.puts(l));
        let budget = self.path_budget(&puts, old);
        Preview {
            rev: self.session.placement_rev(),
            line: doc.line(),
            doc,
            layout,
            puts,
            meshes: OnceCell::new(),
            budget,
        }
    }

    /// The item `palette` of `block` as a piece, and its length: the model's
    /// box along its facing, 1 world unit with no model.
    pub(crate) fn path_piece(&self, block: BlockKind, palette: usize) -> Result<(Piece, PieceSpec), String> {
        let s = self.session.scenario().ok_or(NO_LEVEL)?;
        let def = layout::block(block);
        if def.role(Role::Position).is_none() || def.role(Role::PaletteIndex).is_none() {
            return Err(format!("{} has no palette: a path repeats palette items", block.name()));
        }
        let items = &s.block(block).palette;
        match items.get(palette) {
            None => return Err(format!("{}'s palette has {} items; no item {palette}", block.name(), items.len())),
            Some(r) if r.is_none() => return Err(format!("{}'s palette item {palette} is empty", block.name())),
            Some(_) => {}
        }
        let mut piece = Piece { block, palette, middle: 0.0 };
        let mut length = PLAIN_LENGTH;
        if let Some(b) = self.path_bounds(&piece) {
            let round = |n: f32| (f64::from(n) * 1000.0).round() / 1000.0;
            let long = round(b.max[0] - b.min[0]);
            if long.is_finite() && long >= 0.05 {
                (length, piece.middle) = (long, round((b.max[0] + b.min[0]) * 0.5));
            }
        }
        Ok((piece, PieceSpec { length }))
    }

    /// The tag a piece places.
    pub(crate) fn path_piece_tag(&self, piece: &Piece) -> Option<TagId> {
        self.session.scenario()?.block(piece.block).palette.get(piece.palette).map(|r| r.id)
    }

    /// A draft piece as the level's marker reader will see it after placement.
    pub(crate) fn path_preview_marker(&self, put: &Put) -> Option<Marker> {
        let block = put.piece.block;
        let def = layout::block(block);
        let object = self.path_piece_tag(&put.piece)?;
        if def.object_type.is_none() || object == TagId::NULL || put.at.iter().any(|n| !n.is_finite()) {
            return None;
        }
        let ypr = if def.role(Role::Rotation).is_some() {
            put.ypr
        } else if def.role(Role::Facing).is_some() {
            [put.ypr[0], 0.0, 0.0]
        } else {
            [0.0; 3]
        };
        let ypr = if ypr.iter().all(|n| n.is_finite()) { ypr } else { [0.0; 3] };
        let scale = if def.role(Role::Scale).is_some() && put.scale.is_finite() && put.scale > 0.0 {
            put.scale
        } else {
            1.0
        };
        Some(Marker { block, index: usize::MAX, position: put.at, axes: geometry::rotation(ypr), scale, object: Some(object) })
    }

    /// The model-space box of a piece's model (x is its facing).
    fn path_bounds(&self, piece: &Piece) -> Option<Bounds> {
        let marker = Marker {
            block: piece.block,
            index: usize::MAX,
            position: [0.0; 3],
            axes: geometry::rotation([0.0; 3]),
            scale: 1.0,
            object: Some(self.path_piece_tag(piece)?),
        };
        self.session.placement_bounds(&marker).filter(|b| !b.is_empty())
    }

    /// What placing `puts` in the stead of the entries `old` does to each
    /// block.
    fn path_budget(&self, puts: &[Put], old: &[(BlockKind, usize)]) -> Vec<Budget> {
        let Some(s) = self.session.scenario() else { return Vec::new() };
        let mut out: Vec<Budget> = Vec::new();
        for p in puts {
            let block = p.piece.block;
            match out.iter_mut().find(|b| b.block == block) {
                Some(b) => b.after += 1,
                None => {
                    let now = s.block(block).len();
                    let after = now - old.iter().filter(|e| e.0 == block).count() + 1;
                    out.push(Budget { block, now, after, max: layout::block(block).max_count, off: None });
                }
            }
        }
        for b in &mut out {
            b.off = layout::block(b.block)
                .add_refusal
                .map(str::to_owned)
                .or_else(|| {
                    let max = b.max.filter(|m| b.after > *m)?;
                    Some(format!("{} would hold {} entries, past the engine's {max}", b.block.name(), b.after))
                })
                .or_else(|| self.session.kind_growth_refusal(b.block, b.after).map(str::to_owned));
        }
        out
    }

    /// The ops that take `old` out: from the last entry of a block down, as
    /// a removal moves the block's last entry into the gap.
    fn path_removals(&self, mut old: Vec<(BlockKind, usize)>) -> Result<Vec<Op>, String> {
        if let Some(why) = old.iter().find_map(|e| self.session.remove_refusal(e.0)) {
            return Err(why.into());
        }
        old.sort_by_key(|e| std::cmp::Reverse(e.1));
        Ok(old.into_iter().map(|(block, index)| Op::Remove { block, index }).collect())
    }

    /// The adds of `puts`: each entry whole, so a step is adds and removals
    /// alone.
    fn path_entries(&self, puts: &[Put]) -> Result<Vec<Op>, String> {
        let s = self.session.scenario().ok_or(NO_LEVEL)?;
        let mut blank: HashMap<BlockKind, Vec<u8>> = HashMap::new();
        // `new_entry` gives the first free object ID, which every entry of
        // one command would share.
        let mut ids = s.object_ids();
        let mut ops = Vec::with_capacity(puts.len());
        for p in puts {
            let block = p.piece.block;
            let def = layout::block(block);
            let mut entry = match blank.entry(block) {
                Entry::Occupied(e) => e.get().clone(),
                Entry::Vacant(e) => e.insert(s.new_entry(block, None, None).map_err(|e| e.to_string())?).clone(),
            };
            if def.object_type.is_some() {
                ids.give(&mut entry).map_err(|e| e.to_string())?;
            }
            let mut put = |field: Option<&FieldDef>, bytes: &[u8]| {
                if let Some(f) = field {
                    let at = f.offset as usize;
                    entry[at..at + bytes.len()].copy_from_slice(bytes);
                }
            };
            let floats = |v: &[f32]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
            let item = i16::try_from(p.piece.palette).map_err(|_| "a palette index is 16 bits")?;
            put(def.role(Role::PaletteIndex), &item.to_le_bytes());
            put(def.role(Role::Position), &floats(&p.at));
            match def.role(Role::Rotation) {
                Some(f) => put(Some(f), &floats(&p.ypr)),
                None => put(def.role(Role::Facing), &floats(&p.ypr[..1])),
            }
            if p.scale != 1.0 {
                put(def.role(Role::Scale), &floats(&[p.scale]));
            }
            ops.push(Op::Add { block, entry });
        }
        Ok(ops)
    }

    /// The recipe file of the open map: its map package's, else the one
    /// beside its level document, else the one beside its map file. `None`
    /// for a level of the game's own nobody saved.
    fn paths_file(&self, store: &dyn ToolStore) -> Option<PathBuf> {
        #[cfg(feature = "native")]
        if let Some(dir) = self.session.package_dir() {
            return Some(paths_file_in(self.session, &self.session.maps_dir().join(dir)));
        }
        if let Some(file) = self.session.map_name().and_then(|map| store.level_paths_file(map)) {
            return Some(file);
        }
        self.paths_file_of_source()
    }

    /// The page opens a level of the disc, which has no folder.
    #[cfg(not(feature = "native"))]
    fn paths_file_of_source(&self) -> Option<PathBuf> {
        None
    }

    #[cfg(feature = "native")]
    fn paths_file_of_source(&self) -> Option<PathBuf> {
        let source = self.session.source()?;
        (source.region.is_none() && !source.is_store()).then(|| paths_file_beside(&source.path))
    }

    fn path_stored(&self, piece: &Piece) -> StoredPiece {
        let tag = self.path_piece_tag(piece).and_then(|id| self.session.scenario()?.tags.get(&id)?.name.clone());
        StoredPiece { block: piece.block.name().into(), palette: piece.palette, tag, middle: piece.middle }
    }

    /// A stored path with the placements where its recipe puts its pieces;
    /// `taken` are other paths'.
    fn path_found(&self, path: Stored, taken: &mut HashSet<(BlockKind, usize)>) -> Result<Revision, String> {
        let s = self.session.scenario().ok_or(NO_LEVEL)?;
        let mut pieces = Vec::with_capacity(path.pieces.len());
        for p in &path.pieces {
            let block = BlockKind::from_name(&p.block).ok_or_else(|| format!("{:?} is no placement block", p.block))?;
            let items = &s.block(block).palette;
            // By name: the palette may be in another order.
            let palette = match &p.tag {
                Some(name) => items
                    .iter()
                    .position(|r| s.tags.get(&r.id).and_then(|t| t.name.as_ref()) == Some(name))
                    .ok_or_else(|| format!("{name} is not in the {} palette", p.block))?,
                None => p.palette,
            };
            pieces.push(Piece { block, palette, middle: p.middle });
        }
        let doc = PathDoc { recipe: path.recipe, pieces };
        let layout = doc.layout()?;
        let mut group = Vec::new();
        for put in doc.puts(&layout) {
            let tag = self.path_piece_tag(&put.piece);
            let found = self.session.markers().iter().find(|m| {
                m.block == put.piece.block
                    && m.object == tag
                    && !taken.contains(&(m.block, m.index))
                    && (0..3).all(|k| (m.position[k] - put.at[k]).abs() <= SAME_PLACE)
            });
            if let Some(m) = found
                && let Some(entry) = s.block(m.block).placement_id(m.index)
            {
                taken.insert((m.block, m.index));
                group.push((m.block, entry));
            }
        }
        if group.is_empty() {
            return Err("none of its pieces is where it put them".into());
        }
        let line = doc.line();
        Ok(Revision { id: path.id, doc, group, line })
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl DeskMut<'_> {
    /// Follow the open level: another one drops the paths of the last and
    /// reads its own; an edit or an undo finds the paths again.
    pub(crate) fn paths_follow(&mut self) {
        // Forge mode, or a level closed, takes the tool away, as Esc in a
        // drag: the point goes back, or it would be written where the drag
        // had it when the tool returns.
        if self.path_tool.on && self.read().path_off().is_some() {
            self.path_tool.cancel_drag();
            self.path_tool.on = false;
        }
        let world = self.session.world_rev();
        if self.path_tool.world != Some(world) {
            *self.path_tool = PathTool { on: self.path_tool.on, world: Some(world), ..Default::default() };
            self.paths_load();
        }
        let rev = self.session.placement_rev();
        if self.path_tool.placed_at == Some(rev) {
            return;
        }
        self.path_tool.placed = self.read().paths_placed();
        self.path_tool.placed_at = Some(rev);
        let t = &mut *self.path_tool;
        if let Some(id) = t.id.clone() {
            match t.placed.iter().find(|p| p.id == id) {
                Some(p) if t.drag.is_none() && !t.dirty => t.doc = t.revisions[p.revision].doc.clone(),
                Some(_) => {}
                // An undo took its pieces: the path in hand is a new one
                // again, and a redo picks it back up.
                None => {
                    (t.id, t.was) = (None, Some(id));
                    (t.drag, t.dirty) = (None, false);
                }
            }
        } else if let Some(p) = t.was.as_ref().and_then(|was| t.placed.iter().find(|p| p.id == *was)) {
            t.doc = t.revisions[p.revision].doc.clone();
            (t.id, t.was) = (Some(p.id.clone()), None);
        }
        t.point = t.point.filter(|i| *i < t.doc.recipe.points.len());
    }

    // The tool in hand.

    /// Put the tool in hand or away. A path drawn and not placed waits for
    /// the tool to come back; a changed one is written first.
    pub(crate) fn path_set_tool(&mut self, on: bool) -> Result<(), String> {
        self.paths_follow();
        if on {
            if let Some(why) = self.read().path_off() {
                return Err(why.into());
            }
            if self.water.on {
                self.water_set_tool(false)?;
            }
            // The tool's Delete is a point's, not the selection's.
            self.session.select(None);
        } else {
            self.path_tool.cancel_drag();
            self.path_settle();
        }
        self.path_tool.on = on;
        Ok(())
    }

    /// Pick placed path `id`, or none: a new path in hand.
    pub(crate) fn path_select(&mut self, id: Option<&str>) -> Result<(), String> {
        self.path_tool.cancel_drag();
        self.path_settle();
        self.paths_follow();
        let t = &mut *self.path_tool;
        let doc = match id {
            Some(id) => {
                let p = t.placed.iter().find(|p| p.id == id).ok_or_else(|| format!("no path {id:?} on this level"))?;
                let doc = t.revisions[p.revision].doc.clone();
                // An undone path's curve comes back with Redo: it does not
                // take the place of a drawing already set aside.
                let undone = t.was.is_some() && t.draft.is_some();
                if t.id.is_none() && !t.doc.recipe.points.is_empty() && !undone {
                    t.draft = Some(std::mem::take(&mut t.doc));
                }
                doc
            }
            // The one set aside, else one that repeats what the last did.
            None => t.draft.take().unwrap_or_else(|| PathDoc {
                recipe: PathRecipe { points: Vec::new(), ..t.doc.recipe.clone() },
                pieces: t.doc.pieces.clone(),
            }),
        };
        if id.is_none() && t.id.is_none() && doc != t.doc {
            // New path clears an unfinished drawing. It too is reversible.
            t.changed = true;
        } else if id.is_none() && t.settled != doc {
            t.history.clear();
            t.settled.clone_from(&doc);
        }
        (t.doc, t.id, t.was, t.point) = (doc, id.map(str::to_owned), None, None);
        Ok(())
    }

    /// Write the picked path's changes as one step. One that cannot be
    /// written goes back to what is placed and says why.
    pub(crate) fn path_settle(&mut self) {
        let t = &mut *self.path_tool;
        if t.id.is_none() && t.drag.is_none() && std::mem::take(&mut t.changed) && t.settled != t.doc {
            let number = super::step_order::next_on(&self.session.step_clock());
            let before = std::mem::replace(&mut t.settled, t.doc.clone());
            t.history.push(before, number);
        }
        if !self.path_tool.dirty || self.path_tool.drag.is_some() {
            return;
        }
        self.path_tool.dirty = false;
        let Some(id) = self.path_tool.id.clone() else { return };
        let doc = self.path_tool.doc.clone();
        if let Err(why) = self.path_set(&id, doc) {
            let t = &mut *self.path_tool;
            if let Some(p) = t.placed.iter().find(|p| p.id == id) {
                t.doc = t.revisions[p.revision].doc.clone();
            }
            self.error(format!("{id} is as it was: {why}"));
        }
    }

    /// Esc: the drag, the point, the picked path, the tool.
    pub(crate) fn path_step_out(&mut self) {
        if self.path_tool.cancel_drag() || self.path_tool.point.take().is_some() {
            return;
        }
        let done = if self.path_tool.id.is_some() { self.path_select(None) } else { self.path_set_tool(false) };
        if let Err(why) = done {
            self.error(why);
        }
    }

    /// The path in hand as it would be placed, made again when it or the
    /// placements change. `None` with nothing drawn.
    pub(crate) fn path_preview(&mut self) -> Option<&Preview> {
        self.paths_follow();
        let rev = self.session.placement_rev();
        let t = &*self.path_tool;
        if t.doc.recipe.points.is_empty() {
            self.path_tool.preview = None;
        } else if t.preview.as_ref().is_none_or(|p| p.rev != rev || p.doc != t.doc) {
            let old = t.id.as_deref().and_then(|id| t.find(id)).map_or(Vec::new(), |p| p.entries.clone());
            self.path_tool.preview = Some(self.read().path_preview_of(t.doc.clone(), &old));
        }
        self.path_tool.preview.as_ref()
    }

    /// A model streamed for the current draft has changed its drawing.
    pub(crate) fn path_preview_models_changed(&mut self) {
        if let Some(preview) = &mut self.path_tool.preview {
            let _ = preview.meshes.take();
        }
    }

    /// Put `block`'s `palette` item in slot `i` of the path in hand's
    /// pieces; one past the last adds it.
    pub(crate) fn path_pick_piece(&mut self, i: usize, block: BlockKind, palette: usize) -> Result<(), String> {
        let (piece, spec) = self.read().path_piece(block, palette)?;
        let doc = &mut self.path_tool.doc;
        if i < doc.pieces.len() {
            (doc.pieces[i], doc.recipe.pieces[i]) = (piece, spec);
        } else {
            doc.pieces.push(piece);
            doc.recipe.pieces.push(spec);
        }
        self.path_tool.touch();
        Ok(())
    }

    // The writes, each one scenario step.

    /// Place `doc` as a new path, `id` or the next free name. Its id.
    pub(crate) fn path_add(&mut self, id: Option<&str>, doc: PathDoc) -> Result<String, String> {
        self.paths_follow();
        let id = match id.map(str::trim) {
            Some("") => return Err("a path's id cannot be empty".into()),
            Some(id) if self.path_tool.find(id).is_some() => return Err(format!("path {id:?} is already on this level")),
            Some(id) => id.to_owned(),
            None => self.path_tool.new_id(),
        };
        self.path_write(&id, doc, Vec::new())?;
        Ok(id)
    }

    /// Change path `id` to `doc`: its pieces out, the new ones in. Nothing
    /// is written when `doc` is what is placed, whole.
    pub(crate) fn path_set(&mut self, id: &str, doc: PathDoc) -> Result<(), String> {
        self.paths_follow();
        let t = &*self.path_tool;
        let p = t.find(id).ok_or_else(|| format!("no path {id:?} on this level"))?;
        if p.missing == 0 && *t.doc_of(p) == doc {
            return Ok(());
        }
        let old = p.entries.clone();
        self.path_write(id, doc, old)
    }

    /// Place the path in hand (the panel's Place, Enter), and pick it.
    pub(crate) fn path_place(&mut self) -> Result<String, String> {
        if self.path_tool.id.is_some() {
            return Err("this path is placed: its changes are written as you make them".into());
        }
        let id = self.path_add(None, self.path_tool.doc.clone())?;
        self.path_tool.history.clear();
        self.path_tool.changed = false;
        (self.path_tool.id, self.path_tool.was) = (Some(id.clone()), None);
        Ok(id)
    }

    /// Remove path `id` and its pieces. How many went.
    pub(crate) fn path_remove(&mut self, id: &str) -> Result<usize, String> {
        self.paths_follow();
        let old = self.path_tool.find(id).ok_or_else(|| format!("no path {id:?} on this level"))?.entries.clone();
        let n = old.len();
        let ops = self.read().path_removals(old)?;
        self.session.apply(Command { label: format!("remove {id}"), ops, merge: None }).map_err(|e| e.to_string())?;
        self.session.select(None);
        if self.path_tool.id.as_deref() == Some(id) {
            (self.path_tool.drag, self.path_tool.dirty) = (None, false);
            self.path_select(None)?;
        }
        self.paths_follow();
        self.info(format!("removed {id} and its {n} pieces"));
        Ok(n)
    }

    /// Write `doc` as path `id` in the stead of the entries `old`, as one
    /// scenario step, and remember its recipe with the placements made.
    fn path_write(&mut self, id: &str, doc: PathDoc, old: Vec<(BlockKind, usize)>) -> Result<(), String> {
        if let Some(why) = self.read().path_off() {
            return Err(why.into());
        }
        let fitted = doc.layout()?;
        if fitted.placements.is_empty() {
            return Err(format!("no piece fits on the path: it is {:.2} world units long", fitted.length));
        }
        for p in &doc.pieces {
            // An item that is not in the palette, or a palette since changed.
            self.read().path_piece(p.block, p.palette)?;
        }
        let puts = doc.puts(&fitted);
        if let Some(why) = self.read().path_budget(&puts, &old).into_iter().find_map(|b| b.off) {
            return Err(why);
        }
        let mut ops = self.read().path_removals(old)?;
        ops.extend(self.read().path_entries(&puts)?);
        self.session
            .apply(Command { label: format!("path {id}: {} pieces", puts.len()), ops, merge: None })
            .map_err(|e| e.to_string())?;
        // The new entries are the last of each block, in the path's order.
        let s = self.session.scenario().ok_or(NO_LEVEL)?;
        let mut next: HashMap<BlockKind, usize> = HashMap::new();
        for p in puts.iter().rev() {
            *next.entry(p.piece.block).or_insert_with(|| s.block(p.piece.block).len()) -= 1;
        }
        let mut group = Vec::with_capacity(puts.len());
        for p in &puts {
            let at = next.get_mut(&p.piece.block).expect("every piece's block was counted");
            group.extend(s.block(p.piece.block).placement_id(*at).map(|entry| (p.piece.block, entry)));
            *at += 1;
        }
        let line = doc.line();
        self.path_tool.revisions.push(Revision { id: id.to_owned(), doc, group, line });
        self.path_tool.placed_at = None;
        // The entries moved under the selection.
        self.session.select(None);
        self.paths_follow();
        self.info(format!("{id}: {} pieces", puts.len()));
        Ok(())
    }

    // The recipes on disk.

    /// Read the open map's recipes and find their pieces in it.
    fn paths_load(&mut self) {
        if self.session.scenario().is_none() {
            return;
        }
        let Some(file) = self.read().paths_file(&*self.store) else { return };
        let text = match self.store.read_paths(&file) {
            Ok(Some(text)) => text,
            Ok(None) => return,
            Err(e) => {
                self.error(format!("the map's paths: {}: {e}", file.display()));
                self.path_tool.unread = Some(file);
                return;
            }
        };
        let stored: StoredPaths = match serde_json::from_str(&text) {
            Ok(stored) => stored,
            Err(e) => {
                self.error(format!("the map's paths: {}: {e}", file.display()));
                self.path_tool.unread = Some(file);
                return;
            }
        };
        let mut taken = HashSet::new();
        for path in stored.paths {
            let id = path.id.clone();
            match self.read().path_found(path, &mut taken) {
                Ok(revision) => self.path_tool.revisions.push(revision),
                Err(why) => self.error(format!("{id} cannot be edited as a path: {why}")),
            }
        }
    }

}

/// The recipe file of `session`'s map in the map package at `dir`.
#[cfg(feature = "native")]
fn paths_file_in(session: &scenario_edit::Session, dir: &Path) -> PathBuf {
    dir.join("sources").join(session.map_name().unwrap_or("map")).join(FILE)
}

/// The recipe file beside the map file `map`: `<name>.paths.json`.
pub fn paths_file_beside(map: &Path) -> PathBuf {
    map.with_extension(FILE)
}

/// A level's recipes, taken when its save began ([`App::paths_now`]).
#[derive(Clone, Debug)]
pub struct Recipes {
    stored: StoredPaths,
    /// The recipe file that did not read when the level opened.
    unread: Option<PathBuf>,
    /// [`PathTool`]'s count when they were taken.
    baked: u32,
}

/// The recipe file: what a saved map's paths were made from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct StoredPaths {
    paths: Vec<Stored>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Stored {
    id: String,
    recipe: PathRecipe,
    pieces: Vec<StoredPiece>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct StoredPiece {
    /// The placement block's name.
    block: String,
    palette: usize,
    /// The palette item's tag path, which finds it when the palette is in
    /// another order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tag: Option<String>,
    #[serde(default)]
    middle: f64,
}

#[cfg(test)]
#[path = "path_tool_tests.rs"]
mod tests;
