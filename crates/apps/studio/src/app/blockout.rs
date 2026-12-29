//! Block-out mode (docs/apps/studio/blockout.md, "The block-out tools"): the
//! World's mode in which a level's brushes are laid on a grid, judged against
//! the gauges and shown as they build.
//!
//! The document is the package's `sources/<map>/blockout.yaml`; this holds
//! the copy being edited, its undo steps (one edit, one step, taken by the
//! window's Undo and Redo while the mode is on), the selection, a drag in
//! progress and the Draft preview: `blockout_build::build` of the document
//! after every edit, painted over the World by `viewport/blockout.rs`.
//!
//! Everything that decides what an edit is lives here as functions of a
//! [`Document`]: `blockout.add`, `.set` and `.remove` (`api/blockout_edit.rs`)
//! and the viewport's tools call the same ones, so a hand edit and a socket
//! call are the same change. The sources are plain files: each edit writes
//! the document before it counts, and an edit that cannot be written is not
//! made.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use blockout_build::{Brush, Built, Document, Form, Gauges, Starter};
use forge_shapes::Shape;
use forge_shapes::units::{MAX, MIN};
use hostfs as fs;
use scenario_edit::geometry::{Ray, Vec3};
use serde_json::{Value, json};

use super::App;
pub use super::rays::{axis_param, ground_hit};
use super::structure::StructureError;
#[cfg(feature = "native")]
use crate::api::{blockout_default_gauges as default_gauges, blockout_load as load};
#[cfg(not(feature = "native"))]
use super::blockout_live::{default_gauges, load};
use crate::viewport::desk::ToolStore;

/// What a tool of the strip makes: its name, shape, size in units and param.
const KINDS: [(&str, Shape, [u16; 3], u16); 12] = [
    ("box", Shape::Block, [128, 128, 128], 0),
    ("floor", Shape::FloorPlate, [512, 512, 16], 0),
    ("wall", Shape::Wall, [512, 32, 256], 0),
    ("ramp", Shape::Ramp, [512, 256, 128], 0),
    ("wedge", Shape::Wedge, [256, 256, 128], 0),
    ("stairs", Shape::Stairs, [512, 256, 128], 8),
    ("platform", Shape::Block, [384, 256, 128], 0),
    ("cover", Shape::Block, [192, 64, 72], 0),
    ("pillar", Shape::Cylinder, [128, 128, 256], 12),
    ("arch", Shape::Arch, [256, 64, 256], 8),
    ("rock", Shape::Boulder, [200, 200, 150], 1),
    // Water: the surface is the top of the bounds (`Form::Water`).
    ("water", Shape::Block, [512, 512, 8], 0),
];

/// A new box's height until another is used, units.
pub const DEFAULT_HEIGHT: u16 = 128;

/// The shape, size and param a tool starts a brush with.
pub fn kind_def(kind: &str) -> Option<(Shape, [u16; 3], u16)> {
    KINDS.iter().find(|k| k.0 == kind).map(|k| (k.1, k.2, k.3))
}

/// The tools' names, for a message.
pub fn kind_names() -> String {
    KINDS.iter().map(|k| k.0).collect::<Vec<_>>().join(", ")
}

/// A drag in progress.
#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    /// The button is down on the grid and has not moved far enough to be a
    /// drag: letting go picks `hit`.
    Pending { ground: Option<Vec3>, screen: [f32; 2], hit: Option<String> },
    /// A box being drawn between two ground points.
    Box { from: [f32; 2], to: [f32; 2] },
    /// A face being pushed or pulled: `original` is the brush as the press
    /// found it, `current` as the drag has it now.
    Face {
        axis: usize,
        high: bool,
        /// The face's centre and outward direction in the world.
        centre: Vec3,
        dir: Vec3,
        /// Where along `dir` the press was.
        start: f32,
        original: Brush,
        current: Brush,
        /// What the face stopped on (a face of another brush, a gauge), for the readout.
        note: Option<String>,
    },
    /// The picked brush, with its group, being carried over the grid:
    /// `from` is where the press was on the ground, `by` the move so far
    /// in world units (on the grid).
    Move { from: [f32; 2], by: [f32; 2] },
}

/// What the document builds to, or why it does not.
#[derive(Clone, Debug, Default)]
pub struct Preview {
    pub built: Option<Built>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
struct Step {
    doc: Document,
    what: String,
    /// The package files the step wrote beside the document (a plan's
    /// Accept: `app::blockout_plan`), each with its bytes before and after.
    files: Vec<FileChange>,
}

/// A package file one undo step writes: its bytes before the step and
/// after it, `None` for no file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

/// The bytes of `path`, `None` when there is no file.
pub fn read_bytes(path: &std::path::Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Makes `path` hold `bytes`, or removes it for `None`. A file is written
/// beside itself first and renamed over, so it is never half written.
pub fn put_bytes(path: &std::path::Path, bytes: Option<&[u8]>) -> Result<(), String> {
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    match bytes {
        Some(b) => {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(at)?;
            }
            let mut name = path.file_name().unwrap_or_default().to_os_string();
            name.push(".partial");
            let tmp = path.with_file_name(name);
            fs::write(&tmp, b).map_err(at)?;
            fs::rename(&tmp, path).map_err(at)
        }
        None => match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(at(e)),
            _ => Ok(()),
        },
    }
}

impl FileChange {
    /// Writes the step's `before` side (`undo`) or its `after` side.
    pub fn put(&self, undo: bool) -> Result<(), String> {
        put_file(&self.path, if undo { self.before.as_deref() } else { self.after.as_deref() })
    }
}

/// [`put_bytes`], and for `None` also removes the directories the file
/// leaves empty.
pub fn put_file(path: &std::path::Path, bytes: Option<&[u8]>) -> Result<(), String> {
    put_bytes(path, bytes)?;
    if bytes.is_none() {
        // remove_dir refuses a directory that still holds anything.
        let mut dir = path.parent();
        while let Some(d) = dir {
            if fs::remove_dir(d).is_err() {
                break;
            }
            dir = d.parent();
        }
    }
    Ok(())
}

/// Puts each of `files` to its `before` (`undo`) or `after` side. When one
/// fails, those already put go back and the error names it.
fn put_side(store: &dyn ToolStore, files: &[FileChange], undo: bool) -> Result<(), String> {
    let side = |f: &FileChange, undo: bool| if undo { f.before.clone() } else { f.after.clone() };
    for (i, f) in files.iter().enumerate() {
        if let Err(e) = store.put_file(&f.path, side(f, undo).as_deref()) {
            for g in &files[..i] {
                let _ = store.put_file(&g.path, side(g, !undo).as_deref());
            }
            return Err(e);
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Open {
    map: String,
    path: PathBuf,
    doc: Document,
    /// The document's text as last written or read.
    saved: String,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// Block-out mode's state.
#[derive(Debug)]
pub struct Blockout {
    /// Whether the World is in block-out mode.
    pub on: bool,
    /// The picked brush's id.
    pub selected: Option<String>,
    /// New brushes are cuts.
    pub new_cut: bool,
    /// The brush tool the next gesture draws with (a name of
    /// `blockout_tools::TOOLS`).
    pub tool: String,
    /// Which snaps are on (`blockout_tools`).
    pub snaps: super::blockout_tools::Snaps,
    /// A new box's height, units.
    pub height: u16,
    /// A new wall's height, units: the last used.
    pub wall_height: u16,
    pub drag: Option<Drag>,
    /// Where the cursor meets the grid, world units, while it is over the
    /// World.
    pub cursor: Option<Vec3>,
    /// The gauges read from the base, once they can be.
    pub gauges: Option<Gauges>,
    /// Show the player and vehicle size guides while blocking out a level.
    pub show_gauges: bool,
    /// Why they could not be read.
    pub gauges_error: Option<String>,
    gauges_tried: bool,
    pub preview: Preview,
    preview_rev: u64,
    /// What the paired game has yet to be told (`blockout_live`).
    pub live: super::blockout_live::Live,
    open: Option<Open>,
}

impl Default for Blockout {
    fn default() -> Self {
        Self {
            on: false,
            selected: None,
            new_cut: false,
            tool: "box".into(),
            snaps: super::blockout_tools::Snaps::default(),
            height: DEFAULT_HEIGHT,
            wall_height: 256,
            drag: None,
            cursor: None,
            gauges: None,
            show_gauges: false,
            gauges_error: None,
            gauges_tried: false,
            preview: Preview::default(),
            preview_rev: 0,
            live: super::blockout_live::Live::default(),
            open: None,
        }
    }
}

impl Blockout {
    /// The document being edited.
    pub fn doc(&self) -> Option<&Document> {
        self.open.as_ref().map(|o| &o.doc)
    }

    /// The package it belongs to.
    pub fn map(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.map.as_str())
    }

    /// The document's file, `sources/<map>/blockout.yaml`.
    pub fn path(&self) -> Option<&std::path::Path> {
        self.open.as_ref().map(|o| o.path.as_path())
    }

    /// Whether Undo and Redo are this mode's.
    pub fn takes_undo(&self) -> bool {
        self.on && self.open.is_some()
    }

    pub fn can_undo(&self) -> bool {
        self.open.as_ref().is_some_and(|o| !o.undo.is_empty())
    }

    pub fn can_redo(&self) -> bool {
        self.open.as_ref().is_some_and(|o| !o.redo.is_empty())
    }

    /// What each step Undo (`undo`), or Redo, takes did, the next one first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        let stack = self.open.as_ref().map(|o| if undo { &o.undo } else { &o.redo });
        stack.into_iter().flat_map(|s| s.iter().rev()).map(|s| s.what.as_str())
    }

    /// Opens `doc`, read from `path`, as the document being edited. The
    /// same package whose file still says what was last written keeps its
    /// undo steps; any other is a new document.
    pub fn sync(&mut self, map: &str, path: PathBuf, doc: Document) {
        let text = doc.to_yaml().unwrap_or_default();
        if let Some(o) = self.open.as_mut()
            && o.map == map
            && o.saved == text
        {
            o.path = path;
            return;
        }
        self.open = Some(Open {
            map: map.to_owned(),
            path,
            doc,
            saved: text,
            undo: Vec::new(),
            redo: Vec::new(),
        });
        self.selected = None;
        self.drag = None;
        self.live = super::blockout_live::Live::default();
        self.rebuild();
    }

    /// Another map is called `map` now: its document is read when it is asked
    /// for, and no step is left of this one's.
    pub(super) fn forget(&mut self, map: &str) {
        if self.map() == Some(map) {
            (self.open, self.selected, self.drag) = (None, None, None);
            self.live = super::blockout_live::Live::default();
            self.preview = Preview::default();
        }
    }

    /// Makes `doc` the document, as one undo step called `what`. It is
    /// written first: an edit that cannot be written is not made.
    pub(crate) fn commit(&mut self, store: &dyn ToolStore, doc: Document, what: String) -> Result<(), String> {
        self.commit_with(store, doc, what, Vec::new())
    }

    /// [`Self::commit`] with package files written beside the document in
    /// the same step: each `(path, bytes)`, its bytes before kept for Undo.
    /// The files go first and the document last; when any write fails,
    /// every file goes back to what it held and nothing is made.
    pub(crate) fn commit_with(
        &mut self,
        store: &dyn ToolStore,
        doc: Document,
        what: String,
        files: Vec<(PathBuf, Vec<u8>)>,
    ) -> Result<(), String> {
        let Some(o) = self.open.as_mut() else {
            return Err("no block-out document is open".into());
        };
        let text = doc.to_yaml().map_err(|e| e.to_string())?;
        let files = files
            .into_iter()
            .map(|(path, after)| Ok(FileChange { before: store.read_file(&path)?, after: Some(after), path }))
            .collect::<Result<Vec<_>, String>>()?;
        put_side(store, &files, false)?;
        if let Err(e) = store.write_blockout(&o.path, &text) {
            let _ = put_side(store, &files, true);
            return Err(e);
        }
        let before = std::mem::replace(&mut o.doc, doc);
        let (was, now) = (before.clone(), o.doc.clone());
        o.undo.push(Step { doc: before, what, files });
        o.redo.clear();
        o.saved = text;
        self.rebuilt_for_game(was, now);
        Ok(())
    }

    /// Leaves block-out mode; the document stays open.
    pub fn turn_off(&mut self) {
        self.drag = None;
        self.on = false;
    }

    /// One edit of the open document, one undo step: `f` makes the next
    /// document, the step's name and what the caller wants back.
    pub(crate) fn edit<T>(
        &mut self,
        store: &dyn ToolStore,
        f: impl FnOnce(&Document) -> Result<(Document, String, T), String>,
    ) -> Result<T, String> {
        let doc = self.doc().ok_or("no block-out document is open")?.clone();
        let (next, what, out) = f(&doc)?;
        self.commit(store, next, what)?;
        Ok(out)
    }

    /// A face handle's drag let go: the brush takes the size and place the
    /// drag made.
    pub(crate) fn apply_brush(&mut self, store: &dyn ToolStore, brush: &Brush) -> Result<(), String> {
        let id = brush.id.clone();
        let change = Change {
            size: Some(brush.size),
            at: Some(brush.at),
            ..Change::default()
        };
        self.edit(store, |d| set(d, &id, change).map(|(n, _)| (n, format!("resize {id}"), ())))
    }

    /// The picked brush is deleted.
    pub(crate) fn remove_selected(&mut self, store: &dyn ToolStore) -> Result<(), String> {
        let Some(id) = self.selected.clone() else { return Ok(()) };
        self.edit(store, |d| remove(d, Some(id.as_str()), None).map(|(n, _)| (n, format!("remove {id}"), ())))?;
        self.selected = None;
        Ok(())
    }

    /// Records package files already written (`files`, each with what it
    /// held before) as one undo step called `what`, the document unchanged.
    pub fn commit_files(&mut self, files: Vec<FileChange>, what: String) -> Result<(), String> {
        let Some(o) = self.open.as_mut() else {
            return Err("no block-out document is open".into());
        };
        o.undo.push(Step { doc: o.doc.clone(), what, files });
        o.redo.clear();
        Ok(())
    }

    /// One step of undo (or, with `undo` false, redo): what it was, or
    /// `None` when there is none.
    pub(crate) fn step(&mut self, store: &dyn ToolStore, undo: bool) -> Result<Option<String>, String> {
        let Some(o) = self.open.as_mut() else {
            return Ok(None);
        };
        let target = (if undo { o.undo.last() } else { o.redo.last() })
            .map(|s| (s.doc.clone(), s.what.clone(), s.files.clone()));
        let Some((doc, what, files)) = target else {
            return Ok(None);
        };
        let text = doc.to_yaml().map_err(|e| e.to_string())?;
        // A file changed outside the step since it was written stops it.
        for f in &files {
            let now = store.read_file(&f.path)?;
            if now != (if undo { f.after.clone() } else { f.before.clone() }) {
                return Err(format!(
                    "{} has changed since \"{what}\"; it is left as it is and the step is not {}",
                    f.path.display(),
                    if undo { "undone" } else { "redone" }
                ));
            }
        }
        put_side(store, &files, undo)?;
        if let Err(e) = store.write_blockout(&o.path, &text) {
            let _ = put_side(store, &files, !undo);
            return Err(e);
        }
        if undo {
            o.undo.pop();
        } else {
            o.redo.pop();
        }
        let now = std::mem::replace(&mut o.doc, doc);
        let (was, after) = (now.clone(), o.doc.clone());
        let step = Step { doc: now, what: what.clone(), files };
        if undo {
            o.redo.push(step);
        } else {
            o.undo.push(step);
        }
        o.saved = text;
        let gone = self
            .selected
            .as_ref()
            .is_some_and(|id| self.open.as_ref().is_some_and(|o| o.doc.brush(id).is_none()));
        if gone {
            self.selected = None;
        }
        // A step of package files alone leaves the document as it was.
        if was != after {
            self.rebuilt_for_game(was, after);
        }
        Ok(Some(what))
    }

    /// Builds the document again after an edit from `was` to `now`, and
    /// notes the edit for the paired game (`blockout_live`).
    fn rebuilt_for_game(&mut self, was: Document, now: Document) {
        self.rebuild();
        self.live.push(was, now, self.preview.built.clone());
    }

    /// The game's structure was built again from the document as it is:
    /// its live instances are gone with it.
    pub fn baked(&mut self) {
        if let Some(doc) = self.doc().cloned() {
            self.live.bake(doc);
        }
    }

    /// Changes whenever the preview was built again: the viewport uploads
    /// the Draft's vertices when it moves.
    pub fn preview_rev(&self) -> u64 {
        self.preview_rev
    }

    /// Builds the document for the Draft preview.
    pub fn rebuild(&mut self) {
        self.preview_rev += 1;
        self.preview = match &self.open {
            None => Preview::default(),
            Some(o) => {
                let built = Starter::builtin()
                    .map_err(blockout_build::Error::from)
                    .and_then(|s| blockout_build::build(&o.doc, &s))
                    .map_err(|e| e.to_string());
                match built {
                    Ok(b) => Preview { built: Some(b), error: None },
                    Err(e) => Preview { built: None, error: Some(e) },
                }
            }
        };
    }

    /// The preview as the socket answers it.
    pub fn preview_json(&self) -> Value {
        match (&self.preview.built, &self.preview.error) {
            (Some(b), _) => json!({
                "ok": b.report.problems.is_empty(),
                "faces": b.brushed.mesh.faces.len(),
                "triangles": b.report.triangles,
                "buried": b.report.buried,
                "problems": b.report.problems,
            }),
            (None, Some(e)) => json!({ "ok": false, "error": e }),
            (None, None) => Value::Null,
        }
    }

    /// Forgets that the gauges were tried, so the next mode entry reads them.
    pub fn retry_gauges(&mut self) {
        self.gauges_tried = false;
    }

    /// Whether the gauges are still to be read.
    pub fn wants_gauges(&self) -> bool {
        self.gauges.is_none() && !self.gauges_tried
    }

    /// Records what reading the gauges came to.
    pub fn set_gauges(&mut self, read: Result<Gauges, String>) {
        self.gauges_tried = true;
        match read {
            Ok(g) => {
                self.gauges = Some(g);
                self.gauges_error = None;
            }
            Err(e) => {
                self.gauges = None;
                self.gauges_error = Some(e);
            }
        }
    }

    /// The verdict rows of a brush's size, as the bench and `blockout.add` give them.
    pub fn verdicts(&self, shape: Shape, size: [u16; 3]) -> Vec<blockout_build::gauges::Verdict> {
        self.gauges
            .as_ref()
            .map(|g| blockout_build::gauges::verdicts(g, shape, size))
            .unwrap_or_default()
    }

    /// A document, its gauges and the mode on, for a frame shot.
    #[cfg(test)]
    pub fn open_in_memory(&mut self, map: &str, doc: Document, gauges: Option<Gauges>) {
        self.open = Some(Open {
            map: map.to_owned(),
            path: std::env::temp_dir().join("blockout-in-memory.yaml"),
            saved: doc.to_yaml().unwrap_or_default(),
            doc,
            undo: Vec::new(),
            redo: Vec::new(),
        });
        self.gauges = gauges;
        self.gauges_tried = true;
        self.on = true;
        self.rebuild();
    }
}

// The document's edits.

/// What `blockout.add` is given.
#[derive(Clone, Debug, Default)]
pub struct Spec {
    pub id: Option<String>,
    pub kind: Option<String>,
    pub shape: Option<Shape>,
    pub size: Option<[u16; 3]>,
    pub param: Option<u16>,
    pub at: [f32; 3],
    pub yaw: f32,
    pub form: Form,
    pub faces: BTreeMap<String, String>,
    pub group: Option<String>,
}

/// What `blockout.set` changes; a field left `None` stays.
#[derive(Clone, Debug, Default)]
pub struct Change {
    pub kind: Option<Option<String>>,
    pub shape: Option<Shape>,
    pub size: Option<[u16; 3]>,
    pub param: Option<u16>,
    pub at: Option<[f32; 3]>,
    pub yaw: Option<f32>,
    pub form: Option<Form>,
    /// The brush's own materials, all of them at once.
    pub faces: Option<BTreeMap<String, String>>,
    pub group: Option<Option<String>>,
}

/// The smallest `<stem>-<n>` no brush has for an id.
pub fn new_id(doc: &Document, stem: &str) -> String {
    let stem: String = stem.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let stem = if stem.is_empty() { "brush".to_owned() } else { stem.chars().take(24).collect() };
    (1..)
        .map(|n| format!("{stem}-{n}"))
        .find(|id| doc.brush(id).is_none())
        .expect("a free id")
}

/// `doc` with a brush added at the end of its list, and the brush's id.
pub fn add(doc: &Document, s: Spec) -> Result<(Document, String), String> {
    let preset = match s.kind.as_deref() {
        None => None,
        Some(k) => Some(kind_def(k).ok_or_else(|| format!("kind: {k:?} is not one of {}", kind_names()))?),
    };
    let shape = s
        .shape
        .or(preset.map(|p| p.0))
        .ok_or("shape or kind is required")?;
    let size = s.size.or(preset.map(|p| p.1)).ok_or("size is required with a shape")?;
    let param = s.param.or(preset.filter(|p| p.0 == shape).map(|p| p.2)).unwrap_or(0);
    let id = match s.id {
        Some(id) => id,
        None => new_id(doc, s.kind.as_deref().unwrap_or(shape.name())),
    };
    let kind = s.kind;
    let brush = Brush {
        id: id.clone(),
        kind: kind.clone(),
        shape,
        size,
        param,
        at: s.at,
        yaw: s.yaw,
        form: water_form(kind.as_deref(), s.form),
        faces: s.faces,
        group: s.group,
    };
    let mut next = doc.clone();
    next.brushes.push(brush);
    next.check().map_err(|e| e.to_string())?;
    Ok((next, id))
}

/// The form a new brush of `kind` takes: the `water` kind is water unless a
/// form was asked for.
pub fn water_form(kind: Option<&str>, asked: Form) -> Form {
    if kind == Some("water") && asked == Form::Structure { Form::Water } else { asked }
}

/// `doc` with brush `id` changed, and the brush as it is now.
pub fn set(doc: &Document, id: &str, c: Change) -> Result<(Document, Brush), String> {
    let mut next = doc.clone();
    let b = next
        .brushes
        .iter_mut()
        .find(|b| b.id == id)
        .ok_or_else(|| format!("id: no brush {id:?} in the document"))?;
    if let Some(k) = c.kind {
        b.kind = k;
    }
    if let Some(v) = c.shape {
        b.shape = v;
    }
    if let Some(v) = c.size {
        b.size = v;
    }
    if let Some(v) = c.param {
        b.param = v;
    }
    if let Some(v) = c.at {
        b.at = v;
    }
    if let Some(v) = c.yaw {
        b.yaw = v;
    }
    if let Some(v) = c.form {
        b.form = v;
    }
    if let Some(v) = c.faces {
        b.faces = v;
    }
    if let Some(v) = c.group {
        b.group = v;
    }
    let brush = b.clone();
    next.check().map_err(|e| e.to_string())?;
    Ok((next, brush))
}

/// `doc` without brush `id`, or without every brush of `group`, and the ids taken out.
pub fn remove(doc: &Document, id: Option<&str>, group: Option<&str>) -> Result<(Document, Vec<String>), String> {
    let gone = |b: &Brush| match (id, group) {
        (Some(i), None) => b.id == i,
        (None, Some(g)) => b.group.as_deref() == Some(g),
        _ => false,
    };
    match (id, group) {
        (Some(_), Some(_)) => return Err("id: give a brush or a group, not both".into()),
        (None, None) => return Err("id or group is required".into()),
        _ => {}
    }
    let mut next = doc.clone();
    let removed: Vec<String> = next.brushes.iter().filter(|b| gone(b)).map(|b| b.id.clone()).collect();
    if removed.is_empty() {
        return Err(match (id, group) {
            (Some(i), _) => format!("id: no brush {i:?} in the document"),
            (_, Some(g)) => format!("group: no brush is in the group {g:?}"),
            _ => unreachable!("checked above"),
        });
    }
    next.brushes.retain(|b| !gone(b));
    Ok((next, removed))
}

// The tools' geometry.

/// `v` (world units) rounded to the grid (units).
pub fn snap(v: f32, grid: u16) -> f32 {
    let g = f32::from(grid.max(1));
    ((v * 100.0 / g).round() * g) / 100.0
}

/// The lowest corner and the size of the box drawn between two ground
/// points: both corners on the grid, no side under one grid step, no
/// side past the largest size.
pub fn box_from_drag(a: [f32; 2], b: [f32; 2], grid: u16, height: u16) -> ([f32; 3], [u16; 3]) {
    let step = grid.max(MIN);
    let lo = [snap(a[0].min(b[0]), grid), snap(a[1].min(b[1]), grid)];
    let hi = [snap(a[0].max(b[0]), grid), snap(a[1].max(b[1]), grid)];
    let side = |k: usize| {
        let units = ((hi[k] - lo[k]) * 100.0).round().max(0.0) as u32;
        units.clamp(u32::from(step), u32::from(MAX)) as u16
    };
    let height = height.clamp(step, MAX);
    ([lo[0], lo[1], 0.0], [side(0), side(1), height])
}

pub(super) fn rot(yaw_degrees: f32, v: [f32; 2]) -> [f32; 2] {
    let (s, c) = yaw_degrees.to_radians().sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

/// The middle of the brush's plan before it is turned.
pub(super) fn plan_centre(b: &Brush) -> [f32; 2] {
    [b.at[0] + f32::from(b.size[0]) / 200.0, b.at[1] + f32::from(b.size[1]) / 200.0]
}

/// A point of the brush's own frame in the world.
pub fn to_world(b: &Brush, p: Vec3) -> Vec3 {
    let c = plan_centre(b);
    let r = rot(b.yaw, [p[0] - c[0], p[1] - c[1]]);
    [c[0] + r[0], c[1] + r[1], p[2]]
}

/// A world point in the brush's own frame.
pub fn to_local(b: &Brush, p: Vec3) -> Vec3 {
    let c = plan_centre(b);
    let r = rot(-b.yaw, [p[0] - c[0], p[1] - c[1]]);
    [c[0] + r[0], c[1] + r[1], p[2]]
}

/// How far along `ray` it meets the brush's bounds, if it does.
pub fn ray_hits(b: &Brush, ray: &Ray) -> Option<f32> {
    let o = to_local(b, ray.origin);
    let d2 = rot(-b.yaw, [ray.dir[0], ray.dir[1]]);
    let d = [d2[0], d2[1], ray.dir[2]];
    let bounds = b.bounds();
    let (mut t0, mut t1) = (0.0f32, f32::INFINITY);
    for a in 0..3 {
        if d[a].abs() < 1e-9 {
            if o[a] < bounds[a][0] || o[a] > bounds[a][1] {
                return None;
            }
            continue;
        }
        let (mut ta, mut tb) = ((bounds[a][0] - o[a]) / d[a], (bounds[a][1] - o[a]) / d[a]);
        if ta > tb {
            std::mem::swap(&mut ta, &mut tb);
        }
        t0 = t0.max(ta);
        t1 = t1.min(tb);
        if t0 > t1 {
            return None;
        }
    }
    Some(t0)
}

/// The nearest brush `ray` meets, by id.
pub fn pick(doc: &Document, ray: &Ray) -> Option<String> {
    doc.brushes
        .iter()
        .filter_map(|b| ray_hits(b, ray).map(|t| (t, &b.id)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id.clone())
}

/// One face handle: the axis it pushes along, which side, and where it is
/// in the world with the direction out of the brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub axis: usize,
    pub high: bool,
    pub centre: Vec3,
    pub dir: Vec3,
}

/// The six face handles of `b`.
pub fn handles(b: &Brush) -> Vec<Handle> {
    let bounds = b.bounds();
    let mid: Vec3 = std::array::from_fn(|a| 0.5 * (bounds[a][0] + bounds[a][1]));
    let mut out = Vec::with_capacity(6);
    for axis in 0..3 {
        for high in [false, true] {
            let mut p = mid;
            p[axis] = bounds[axis][usize::from(high)];
            let sign = if high { 1.0 } else { -1.0 };
            let mut local = [0.0f32; 3];
            local[axis] = sign;
            let turned = rot(b.yaw, [local[0], local[1]]);
            out.push(Handle {
                axis,
                high,
                centre: to_world(b, p),
                dir: [turned[0], turned[1], local[2]],
            });
        }
    }
    out
}

/// `b` with one face moved by `delta` world units along its outward
/// direction (snapped to `grid`), the opposite face staying where it is
/// in the world. `None` when nothing moves.
pub fn resize_face(b: &Brush, axis: usize, high: bool, delta: f32, grid: u16) -> Option<Brush> {
    resize_units(b, axis, high, (snap(delta, grid) * 100.0).round() as i32)
}

/// `b` with one face moved by `units` along its outward direction, the
/// opposite face staying where it is in the world. `None` when nothing
/// moves. The size stays within the document's limits.
pub fn resize_units(b: &Brush, axis: usize, high: bool, units: i32) -> Option<Brush> {
    let size = (i32::from(b.size[axis]) + units).clamp(i32::from(MIN), i32::from(MAX));
    let applied = (size - i32::from(b.size[axis])) as f32 / 100.0;
    if applied == 0.0 {
        return None;
    }
    let mut n = b.clone();
    n.size[axis] = size as u16;
    if !high {
        n.at[axis] -= applied;
    }
    if axis < 2 && b.yaw != 0.0 {
        // The turn is about the middle of the plan, which moved: put the
        // opposite face back where it was.
        let (c0, c1) = (plan_centre(b), plan_centre(&n));
        let d = [c0[0] - c1[0], c0[1] - c1[1]];
        let r = rot(b.yaw, d);
        n.at[0] += d[0] - r[0];
        n.at[1] += d[1] - r[1];
    }
    n.at = n.at.map(|v| (v * 1000.0).round() / 1000.0);
    Some(n)
}

/// The folder of the map package `name` in `data`, and the document it keeps.
pub(crate) fn document_of(data: &Path, name: &str) -> Result<(PathBuf, Document), StructureError> {
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return Err(StructureError::Invalid(format!("map: {name:?} is not a package name")));
    }
    let dir = content::store::maps_dir(data).join(name);
    let path = dir.join("sources").join(name).join(starter_map::BLOCKOUT_FILE);
    let text = fs::read_to_string(&path)
        .map_err(|e| StructureError::NoDocument(format!("{}: {e}; a package made by map.new has one", path.display())))?;
    let doc = Document::parse(&text).map_err(|e| StructureError::Failed(format!("{}: {e}", path.display())))?;
    Ok((dir, doc))
}

// The App's side.

impl App {
    /// Follows the package's block-out document: `map`, else the open
    /// package's, else the one already followed.
    pub fn blockout_follow(&mut self, map: Option<&str>) -> Result<(), RpcError> {
        let named = map
            .map(str::to_owned)
            .or_else(|| self.opened_package().map(str::to_owned))
            .or_else(|| self.blockout.map().map(str::to_owned));
        let (name, dir, doc) = load(self, named.as_deref())?;
        let path = dir.join("sources").join(&name).join(starter_map::BLOCKOUT_FILE);
        self.blockout.sync(&name, path, doc);
        Ok(())
    }

    /// The level of `package` is shown now, or one of none: a document that is
    /// followed of another, and its plan, are neither drawn, listed nor edited
    /// over it.
    pub(super) fn blockout_left(&mut self, package: Option<&str>) {
        let Some(map) = self.blockout.map().filter(|map| Some(*map) != package).map(str::to_owned) else { return };
        self.blockout.turn_off();
        self.blockout.forget(&map);
        self.plan.left();
    }

    /// Reads the gauges from the base once, when they have not been tried.
    pub fn blockout_read_gauges(&mut self) {
        if !self.blockout.wants_gauges() {
            return;
        }
        let read = default_gauges(self);
        self.blockout.set_gauges(read);
    }

    /// Turns block-out mode on or off. On follows the document of `map`
    /// (default the open package's) and reads the gauges.
    pub fn blockout_set_mode(&mut self, on: bool, map: Option<&str>) -> Result<(), RpcError> {
        if on {
            self.blockout.retry_gauges();
            self.blockout_follow(map)?;
            self.blockout_read_gauges();
            // The World stays the game's picture; block-out's grid and edges
            // draw over it (`viewport::blockout::overlay`).
            self.blockout.on = true;
        } else {
            self.blockout.turn_off();
        }
        Ok(())
    }

    /// [`Self::blockout_set_mode`] for the window: a map that cannot be
    /// blocked out says so in the status line, in editor words. Turned
    /// on, block-out edits the level, so World comes forward
    /// ([`super::shell::Dest::Level`]).
    pub fn blockout_toggle(&mut self, on: bool) -> bool {
        match self.blockout_set_mode(on, None) {
            Ok(()) => {
                if on && let Err(why) = self.go(super::shell::Dest::Level) {
                    self.error(why);
                }
                true
            }
            Err(_) => {
                self.info(BLOCKOUT_NEEDS_MAP);
                false
            }
        }
    }

    /// Undo or redo one step of the document.
    pub(super) fn blockout_undo_redo(&mut self, undo: bool) {
        match self.blockout.step(&self.tool_store(), undo) {
            Ok(Some(what)) => {
                self.info(format!("{} {what} in the block-out", if undo { "undid" } else { "redid" }));
                // A plan's Accept also wrote the plan and its receipt.
                self.plan_reload();
            }
            Ok(None) => self.info(if undo { "nothing to undo" } else { "nothing to redo" }),
            Err(e) => self.error(e),
        }
    }

    /// The picked brush takes `form`.
    pub fn blockout_set_form(&mut self, id: &str, form: Form) {
        let change = Change { form: Some(form), ..Change::default() };
        let name = id.to_owned();
        let what = format!("make {name} {}", form.name());
        if let Err(e) = self.blockout.edit(&self.tool_store(), |d| set(d, &name, change).map(|(n, b)| (n, what, b))) {
            self.error(e);
        }
    }

    /// The grid takes `grid` units.
    pub fn blockout_set_grid(&mut self, grid: u16) {
        let r = self.blockout.edit(&self.tool_store(), |d| {
            let mut next = d.clone();
            next.grid = grid;
            next.check().map_err(|e| e.to_string())?;
            Ok((next, format!("grid {grid} u"), ()))
        });
        if let Err(e) = r {
            self.error(e);
        }
    }
}

/// The status line when Block-out has no sketch to work on.
#[cfg(not(feature = "native"))]
pub const BLOCKOUT_NEEDS_MAP: &str = "Block-out works on a map you made here: File > New makes one";
#[cfg(feature = "native")]
pub const BLOCKOUT_NEEDS_MAP: &str = "Block-out works on a map made with New map: open or make one first";

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Document {
        Document::parse(
            "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: floor, shape: floor_plate, size: [1000, 1000, 16], at: [-5, -5, -0.16]}\n  - {id: ramp, kind: ramp, shape: ramp, size: [512, 256, 128], at: [0, 0, 0], group: red}\n",
        )
        .unwrap()
    }

    fn spec(at: [f32; 3]) -> Spec {
        Spec { kind: Some("cover".into()), at, ..Spec::default() }
    }

    #[test]
    fn a_tool_starts_with_its_shape_and_the_next_free_id() {
        let d = doc();
        let (d, id) = add(&d, spec([1.0, 1.0, 0.0])).unwrap();
        assert_eq!(id, "cover-1");
        let b = d.brush("cover-1").unwrap();
        assert_eq!((b.shape, b.size, b.kind.as_deref()), (Shape::Block, [192, 64, 72], Some("cover")));
        let (_, again) = add(&d, spec([2.0, 2.0, 0.0])).unwrap();
        assert_eq!(again, "cover-2");
        let (d2, stairs) = add(&d, Spec { kind: Some("stairs".into()), ..spec([3.0, 3.0, 0.0]) }).unwrap();
        assert_eq!(d2.brush(&stairs).unwrap().param, 8);
    }

    #[test]
    fn an_add_that_the_document_refuses_changes_nothing() {
        let d = doc();
        assert!(add(&d, Spec { at: [0.0; 3], ..Spec::default() }).unwrap_err().contains("shape or kind"));
        assert!(add(&d, Spec { kind: Some("palace".into()), ..Spec::default() }).unwrap_err().contains("not one of"));
        let wide = Spec { size: Some([3000, 64, 64]), shape: Some(Shape::Block), ..Spec::default() };
        assert!(add(&d, wide).is_err());
        let twice = Spec { id: Some("ramp".into()), ..spec([0.0; 3]) };
        assert!(add(&d, twice).unwrap_err().contains("two brushes"));
    }

    #[test]
    fn a_set_changes_the_fields_given_and_a_remove_takes_an_id_or_a_group() {
        let d = doc();
        let (d, b) = set(&d, "ramp", Change { size: Some([256, 256, 64]), group: Some(None), ..Change::default() }).unwrap();
        assert_eq!((b.size, b.group), ([256, 256, 64], None));
        assert_eq!(b.shape, Shape::Ramp);
        assert!(set(&d, "nope", Change::default()).is_err());
        assert!(set(&d, "ramp", Change { size: Some([1, 1, 1]), ..Change::default() }).is_err());
        assert!(remove(&d, Some("ramp"), Some("red")).is_err());
        assert!(remove(&d, None, None).is_err());
        assert!(remove(&d, Some("nope"), None).is_err());
        let (d, gone) = remove(&d, Some("ramp"), None).unwrap();
        assert_eq!((gone, d.brushes.len()), (vec!["ramp".to_owned()], 1));
    }

    #[test]
    fn a_drag_draws_a_box_on_the_grid() {
        // 16 u is 0.16 world units.
        let (at, size) = box_from_drag([1.01, 2.03], [0.5, 0.4], 16, 128);
        assert_eq!(size, [48, 160, 128]);
        assert_eq!((at[0] * 100.0).round() as i32 % 16, 0);
        assert_eq!((at[1] * 100.0).round() as i32 % 16, 0);
        // A click is one grid step each way, never nothing.
        let (_, one) = box_from_drag([1.0, 1.0], [1.0, 1.0], 16, 128);
        assert_eq!(one, [16, 16, 128]);
        // The grid is a power of two from 1 u; a side is never under 4 u.
        let (_, tiny) = box_from_drag([1.0, 1.0], [1.0, 1.0], 1, 1);
        assert_eq!(tiny, [4, 4, 4]);
    }

    #[test]
    fn a_face_pushes_and_the_opposite_face_stays_where_it_is_in_the_world() {
        let d = doc();
        let ramp = d.brush("ramp").unwrap();
        // Pull the high x face out by 3 grid steps.
        let n = resize_face(ramp, 0, true, 0.48, 16).unwrap();
        assert_eq!((n.size[0], n.at), (512 + 48, ramp.at));
        // Push the low y face in: the size shrinks and `at` moves up.
        let n = resize_face(ramp, 1, false, -0.32, 16).unwrap();
        assert_eq!(n.size[1], 256 - 32);
        assert!((n.at[1] - (ramp.at[1] + 0.32)).abs() < 1e-3);
        // Less than half a step moves nothing; the minimum size holds.
        assert!(resize_face(ramp, 0, true, 0.05, 16).is_none());
        assert_eq!(resize_face(ramp, 2, true, -9.0, 16).unwrap().size[2], 4);
        // A turned brush: the opposite face's centre does not move.
        let mut turned = ramp.clone();
        turned.yaw = 30.0;
        for (axis, high) in [(0, true), (0, false), (1, true), (1, false)] {
            let n = resize_face(&turned, axis, high, 0.64, 16).unwrap();
            let fixed = |b: &Brush| handles(b).into_iter().find(|h| h.axis == axis && h.high != high).unwrap().centre;
            let (a, b) = (fixed(&turned), fixed(&n));
            assert!((0..3).all(|k| (a[k] - b[k]).abs() < 2e-3), "{axis} {high}: {a:?} {b:?}");
        }
    }

    #[test]
    fn a_ray_picks_the_nearest_brush_turned_or_not() {
        let d = doc();
        let down = |x: f32, y: f32| Ray { origin: [x, y, 10.0], dir: [0.0, 0.0, -1.0] };
        assert_eq!(pick(&d, &down(1.0, 1.0)).as_deref(), Some("ramp"));
        assert_eq!(pick(&d, &down(-3.0, -3.0)).as_deref(), Some("floor"));
        assert_eq!(pick(&d, &down(8.0, 8.0)), None);
        let mut turned = d.brushes[1].clone();
        turned.yaw = 90.0;
        // The ramp is 5.12 by 2.56 wide; turned a quarter it is 2.56 by 5.12
        // about the same middle (2.56, 1.28).
        assert!(ray_hits(&turned, &down(2.56, 3.5)).is_some());
        assert!(ray_hits(&turned, &down(4.9, 1.28)).is_none());
    }

    #[test]
    fn the_ground_and_a_handles_axis_are_found_along_a_ray() {
        let ray = Ray { origin: [0.0, 0.0, 10.0], dir: [0.6, 0.0, -0.8] };
        let hit = ground_hit(&ray, 0.0).unwrap();
        assert!((hit[0] - 7.5).abs() < 1e-4 && hit[2] == 0.0);
        assert!(ground_hit(&Ray { origin: [0.0, 0.0, 1.0], dir: [1.0, 0.0, 0.0] }, 0.0).is_none());
        // A ray down onto x = 3 reads 3 along the x axis through the origin.
        let down = Ray { origin: [3.0, 1.0, 5.0], dir: [0.0, 0.0, -1.0] };
        let s = axis_param(&down, [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]).unwrap();
        assert!((s - 3.0).abs() < 1e-4, "{s}");
        assert!(axis_param(&down, [0.0; 3], [0.0, 0.0, 1.0]).is_none());
    }

    #[test]
    fn an_edit_is_written_one_step_and_undo_and_redo_take_it_back() {
        let dir = std::env::temp_dir().join(format!("blockout-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blockout.yaml");
        let store = crate::app::desk::HostStore::default();
        let mut s = Blockout::default();
        s.sync("yard", path.clone(), doc());
        assert!(s.preview.built.is_some(), "{:?}", s.preview.error);
        let (next, _) = add(s.doc().unwrap(), spec([-3.0, -3.0, 0.0])).unwrap();
        s.commit(&store, next, "add cover-1".into()).unwrap();
        assert_eq!(s.doc().unwrap().brushes.len(), 3);
        assert!(std::fs::read_to_string(&path).unwrap().contains("cover-1"));
        assert_eq!((s.can_undo(), s.can_redo()), (true, false));
        // The same file again is the same document: the steps stay.
        let on_disk = Document::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        s.sync("yard", path.clone(), on_disk);
        assert!(s.can_undo());
        assert_eq!(s.step(&store, true).unwrap().as_deref(), Some("add cover-1"));
        assert_eq!(s.doc().unwrap().brushes.len(), 2);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("cover-1"));
        assert_eq!(s.step(&store, false).unwrap().as_deref(), Some("add cover-1"));
        assert_eq!(s.doc().unwrap().brushes.len(), 3);
        assert_eq!(s.step(&store, false).unwrap(), None);
        // A file changed by hand is a new document.
        s.sync("yard", path, doc());
        assert!(!s.can_undo());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
