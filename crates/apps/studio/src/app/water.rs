//! Water, a World placement tool on any open level (docs/apps/studio/water.md):
//! pick Water, drag a rectangle on the ground, drag its height by the
//! handle, pick a look, and the water is in the game's picture.
//!
//! The water is a package item (`content::package::Kind::Water`, the file
//! `water/<map>.water.yaml` of the package edits go to: the write target,
//! else `scratch`), one document of surfaces (`level_packs::water_authored`).
//! Every edit writes the file first (an edit that cannot be written is not
//! made), is one step of the window's Undo and Redo while the tool is in
//! hand, and asks the game to load the level's world again
//! (`water.reload`, `play::water`): the game's loader lays the surfaces
//! into the level's own water (`game_render::water_authored`).
//!
//! Any water, placed or the level's own ([`BuiltIn`], as the level's tags
//! have it or a running game lists it), can take a Halo game's style. A style is an
//! entry in the document's `styles`; the water's look is never changed by it.
//! Original is an entry too. The level's own water with no entry is as nobody
//! chose ([`DEFAULT`]): Halo 3's on a Halo 2 level under Evolve.
//!
//! The pointer is `viewport::water_tool`; `water.*` (`api::water`) calls the
//! functions here.

use level_packs::water_authored::{self as wa, Doc, Placed};
use scenario_edit::Session;
use scenario_edit::geometry::{Ray, Vec3};

mod own;

use super::App;
use super::step_order::{Steps, next_on};
use crate::play::engine::Lighting;
use crate::viewport::desk::{Desk, DeskMut};

/// A gesture in progress. The shown water is the document with it
/// applied ([`Water::shown`]); the document changes when it lets go.
#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    /// The picked surface's height, dragged by its handle.
    Height { id: String, height: f32 },
    /// One corner of the picked surface dragged on its own plane: `corner`
    /// 0 to 3 (x0 y0, x1 y0, x1 y1, x0 y1) now at `at`.
    Corner { id: String, corner: usize, at: [f32; 2] },
    /// The picked surface carried over its plane: grabbed at `grab`, now
    /// at `at`.
    Move { id: String, grab: [f32; 2], at: [f32; 2] },
}

/// A water of the level's own, as its tags have it ([`own`]) or the game's
/// `water.state` lists it (`built_in`). It can be picked and styled, never
/// moved or removed.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltIn {
    /// `bsp:<checksum>:<index>`: the key of its style in the document.
    pub id: String,
    pub look: String,
    /// Effective style from the game's last load, which can include other
    /// packages; none where no game has listed it.
    pub loaded_style: Option<String>,
    pub centre: Vec3,
}

/// The style that leaves a water as it was made.
pub use level_packs::water_authored::ORIGINAL;

/// What a water of the level's own has where nobody chose a style: no entry in
/// the document, and [`level_packs::water_authored::usual_style`] for the
/// Evolve lighting. Water that was placed always has one.
pub const DEFAULT: &str = "default";

/// Every style, as the document and the socket name it, with the selector's
/// word for it.
pub const STYLES: [(&str, &str); 4] = [(ORIGINAL, "Original"), ("halo1", "Halo 1"), ("halo2", "Halo 2"), ("halo3", "Halo 3")];

pub fn checked_builtin_style(style: &str) -> Result<&'static str, String> {
    match style {
        "freshwater" => Ok("freshwater"),
        _ => checked_own_style(style),
    }
}

/// A style, or [`DEFAULT`]: what one water can be given.
pub fn checked_own_style(style: &str) -> Result<&'static str, String> {
    if style == DEFAULT { Ok(DEFAULT) } else { checked_style(style) }
}

pub fn checked_style(style: &str) -> Result<&'static str, String> {
    STYLES.iter().find(|(id, _)| *id == style).map(|(id, _)| *id)
        .ok_or_else(|| format!("Unknown water style {style:?}. Choose original, halo1, halo2 or halo3"))
}

pub(super) fn put_style(doc: &mut Doc, key: String, style: &str) {
    if style == DEFAULT {
        doc.styles.remove(&key);
    } else {
        doc.styles.insert(key, style.to_owned());
    }
}

/// The key of placed surface `id`'s style in the document.
pub fn placed_key(id: &str) -> String {
    format!("placed:{id}")
}

/// Where the game stands on the last `water.reload`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Reload {
    /// Nothing asked, or no game to tell: its next load reads the files.
    #[default]
    Idle,
    Sending,
    Done,
    Refused(String),
}

/// One undo step: the document before, and what the step was.
#[derive(Clone, Debug)]
struct Step {
    before: Doc,
    what: String,
}

/// The tool's state.
#[derive(Debug, Default)]
pub struct Water {
    /// The Water tool is in hand.
    pub on: bool,
    /// Asked to show the looks: the World's Water pane opens their list and
    /// clears this.
    pub picker: bool,
    /// The picked placed surface's id. At most one of this and
    /// `builtin_selected` is set.
    pub selected: Option<String>,
    /// The picked water of the level's own.
    pub builtin_selected: Option<String>,
    /// The level's own waters, as its tags or the game listed them.
    pub built_in: Vec<BuiltIn>,
    /// Who listed them ([`Water::listed`]).
    own_from: own::Lister,
    /// The `Session::world_rev` whose tags were asked for them last.
    own_level: Option<u64>,
    /// Why those did not read, until it is said.
    own_why: Option<String>,
    /// The pointer's ray of a click that hit no placed water, for
    /// [`App::water_keep_up`] to find the built-in water it meets, or for
    /// `play::water` to ask the game that listed them. Another pick, the tool or another map drops it.
    pub pick_ray: Option<Ray>,
    /// The look new water takes; none is the level's first look.
    pub look: Option<String>,
    /// The style of the next rectangle, chosen for this document over whose
    /// water is made next. Each new surface saves its own style.
    new_style: Option<&'static str>,
    /// Low ground was dry and is being put under water: whose that water is is
    /// to be said ([`App::water_flooded`]).
    pub(super) flooded: bool,
    pub drag: Option<Drag>,
    /// The water the level has of its own, which a press on the ground makes.
    pub pools: super::pools::Tool,
    /// Where the pointer meets the ground, while it is over the World.
    pub cursor: Option<Vec3>,
    /// The looks the game said the level's own water has (`water.state`).
    pub game_looks: Vec<String>,
    /// Ask the game to load the world again (`play::water`).
    pub reload_outbox: bool,
    /// Ask the game which looks the level has.
    pub state_outbox: bool,
    /// The game was asked which looks this level has: a paired game is
    /// asked once per level, so new water takes the level's own look
    /// rather than the plain one.
    pub looks_asked: bool,
    /// Reject an answer that crossed a map, tool, or selection change.
    pub pick_serial: u64,
    pub retry_state: Option<std::time::Instant>,
    pub reload: Reload,
    doc: Doc,
    /// The package and map the document was read for.
    key: Option<(String, String)>,
    /// The open level the document was last followed to
    /// ([`App::water_keep_up`]).
    kept_up: Option<String>,
    steps: Steps<Step>,
}

impl Water {
    /// The document being edited.
    pub fn doc(&self) -> &Doc {
        &self.doc
    }

    /// The surfaces as they show: the document with the gesture applied.
    pub fn shown(&self) -> Vec<Placed> {
        let mut out = self.doc.surfaces.clone();
        match &self.drag {
            Some(Drag::Height { id, height }) => {
                if let Some(s) = out.iter_mut().find(|s| s.id == *id) {
                    s.height = *height;
                }
            }
            Some(Drag::Corner { id, corner, at }) => {
                if let Some(s) = out.iter_mut().find(|s| s.id == *id) {
                    s.rect = corner_moved(s.rect, *corner, *at);
                }
            }
            Some(Drag::Move { id, grab, at }) => {
                if let Some(s) = out.iter_mut().find(|s| s.id == *id) {
                    let d = [at[0] - grab[0], at[1] - grab[1]];
                    s.rect = [s.rect[0] + d[0], s.rect[1] + d[1], s.rect[2] + d[0], s.rect[3] + d[1]];
                }
            }
            None => {}
        }
        out
    }

    /// Whether Undo and Redo are this tool's.
    pub fn takes_undo(&self) -> bool {
        self.on
    }

    pub fn can_undo(&self) -> bool {
        self.steps.can(true)
    }

    pub fn can_redo(&self) -> bool {
        self.steps.can(false)
    }

    /// The number of each step Undo (`undo`), or Redo, takes and what it did,
    /// the next one first, while `made` is the number of the map's newest step
    /// ([`Steps::in_turn`]).
    pub fn in_turn(&self, undo: bool, made: u64) -> impl Iterator<Item = (u64, &str)> {
        self.steps.in_turn(undo, made).map(|taken| (taken.number, taken.step.what.as_str()))
    }

    /// The newest number a step has, undone or not.
    pub fn made(&self) -> Option<u64> {
        self.steps.made()
    }

    /// The surface the ray meets first, nearest the eye: each surface is a
    /// plane at its height, and the one hit nearest wins.
    pub fn pick(&self, ray: &Ray) -> Option<String> {
        self.doc
            .surfaces
            .iter()
            .filter_map(|s| {
                let at = super::rays::ground_hit(ray, s.height)?;
                s.covers([at[0], at[1]]).then(|| {
                    let d = [at[0] - ray.origin[0], at[1] - ray.origin[1], at[2] - ray.origin[2]];
                    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], s.id.clone())
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    /// Picks placed surface `id`, or nothing: the only pick.
    pub fn select_placed(&mut self, id: Option<String>) {
        self.selected = id;
        self.builtin_selected = None;
        self.pools.pick(None);
        self.pick_serial = self.pick_serial.wrapping_add(1);
        self.pick_ray = None;
    }

    /// Picks nothing. Answers whether anything was picked.
    pub fn deselect(&mut self) -> bool {
        let placed = self.selected.take().is_some();
        let built_in = self.builtin_selected.take().is_some();
        let pool = self.pools.picked.is_some();
        self.pools.pick(None);
        self.pick_serial = self.pick_serial.wrapping_add(1);
        self.pick_ray = None;
        placed || built_in || pool
    }

    /// The style under document key `key`. With no entry it is [`DEFAULT`] for
    /// the level's own water, and `original` for one that was placed.
    pub fn style_of(&self, key: &str) -> &str {
        let unchosen = if key.starts_with("placed:") { ORIGINAL } else { DEFAULT };
        self.doc.styles.get(key).map_or(unchosen, String::as_str)
    }

    /// The document key of the picked water, placed or built-in.
    pub fn selected_key(&self) -> Option<String> {
        self.selected.as_deref().map(placed_key).or_else(|| self.builtin_selected.clone())
    }
}

/// `rect` with corner `corner` (0 x0 y0, 1 x1 y0, 2 x1 y1, 3 x0 y1) at
/// `at`, the opposite corner kept.
pub fn corner_moved(rect: [f32; 4], corner: usize, at: [f32; 2]) -> [f32; 4] {
    let [x0, y0, x1, y1] = rect;
    match corner {
        0 => [at[0], at[1], x1, y1],
        1 => [x0, at[1], at[0], y1],
        2 => [x0, y0, at[0], at[1]],
        _ => [at[0], y0, x1, at[1]],
    }
}

/// Where the screen-facing handles of `s` are: the four corners and the
/// height handle over the centre.
pub fn corners(s: &Placed) -> [Vec3; 4] {
    s.ring()
}

/// The height handle's point: the surface's centre.
pub fn height_handle(s: &Placed) -> Vec3 {
    s.centre()
}

/// The grid a gesture snaps to, world units: a sixteenth of a world unit.
pub const SNAP: f32 = 0.0625;

/// `v` on the snap grid.
pub fn snap(v: f32) -> f32 {
    (v / SNAP).round() * SNAP
}

/// The package edits go to (`package`) and the map the water is for, or why
/// water cannot be placed now, in the editor's words.
fn target(session: &Session, loaded: Option<&str>, package: impl FnOnce() -> String) -> Result<(String, String), String> {
    if !session.is_open() {
        return Err("Open a level first: water is placed on it".to_owned());
    }
    let map = loaded
        .or_else(|| session.map_name())
        .map(bare)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| "This level has no name to keep its water under: save it first".to_owned())?;
    Ok((package(), map))
}

/// What the panels, the socket and the running game's answers call.
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The package edits go to and the map the water is for, or why water
    /// cannot be placed now ([`target`]).
    pub fn water_target(&self) -> Result<(String, String), String> {
        target(&self.session, self.loaded_map(), || self.patch_package(None))
    }

    /// Why the Water row is off, in the editor's words; none when water
    /// can be placed.
    pub fn water_off(&self) -> Option<String> {
        self.water_target().err()
    }

    /// Another level was opened: its water is read, placed and its own,
    /// whatever tool is in hand. Once a frame.
    pub fn water_keep_up(&mut self) {
        if let Err(why) = self.water_flooded() {
            self.error(why);
        }
        self.water_document_keep_up();
        self.water_own_keep_up();
    }

    fn water_document_keep_up(&mut self) {
        let open = self.session.is_open().then(|| self.loaded_map().or_else(|| self.session.map_name()).map(bare)).flatten();
        if open == self.water.kept_up {
            return;
        }
        self.water.kept_up = open.clone();
        if open.is_some()
            && let Err(why) = self.desk_mut().water_follow()
        {
            self.info(why);
        }
    }

    /// The package has other files than it had: the document is read again,
    /// unless there is one already.
    #[cfg(not(feature = "native"))]
    pub(crate) fn water_read_again(&mut self) {
        if self.water.doc == Doc::default() {
            (self.water.key, self.water.kept_up) = (None, None);
        }
    }

    /// The style the next rectangle of water starts with: the one chosen for
    /// this document, else whose water is made next.
    pub fn water_new_style(&self) -> &'static str {
        self.water.new_style.unwrap_or_else(|| self.water_next_of().id())
    }

    /// What `own` is drawn as: its style, or where nobody chose one, its usual
    /// one under Evolve and as it was made under Retail.
    pub fn water_drawn_as<'a>(&'a self, own: &'a BuiltIn) -> &'a str {
        match self.water.style_of(&own.id) {
            DEFAULT if self.pairing.engine.lighting_shown() == Lighting::Dynamic => wa::usual_style(&own.look),
            DEFAULT => ORIGINAL,
            style => style,
        }
    }

    /// Escape while the Water tool is in hand: what is under way ends, then
    /// what is picked is let go, then the tool.
    pub(crate) fn water_step_out(&mut self) {
        if self.water.drag.take().is_some() || self.water.pools.let_go() || self.water.picker {
            self.water.picker = false;
        } else if !self.water.deselect() {
            let _ = self.desk_mut().water_set_tool(false);
        }
    }

    /// [`DeskMut::water_take_state`], for `play::water`.
    pub fn water_take_state(&mut self, state: &serde_json::Value) {
        self.desk_mut().water_take_state(state);
    }

    /// [`DeskMut::water_select_builtin`], for `play::water`.
    pub fn water_select_builtin(&mut self, id: &str) -> Result<(), String> {
        self.desk_mut().water_select_builtin(id)
    }
}

impl Desk<'_> {
    /// The looks water can take on the open level: the water shaders of
    /// the level's own materials, the looks the game said it has, then the
    /// plain look every level offers.
    pub(crate) fn water_looks(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(scene) = self.session.scene() {
            for m in &scene.materials {
                if scenario_edit::scene::is_water_template(&m.template) && !out.contains(&m.shader) {
                    out.push(m.shader.clone());
                }
            }
        }
        for l in &self.water.game_looks {
            if !out.contains(l) {
                out.push(l.clone());
            }
        }
        out.retain(|l| l != wa::PLAIN);
        out.push(wa::PLAIN.to_owned());
        out
    }

    /// The look new water takes: the one picked, if the level still has
    /// it, else the level's first.
    pub(crate) fn water_look(&self) -> String {
        let looks = self.water_looks();
        match &self.water.look {
            Some(l) if looks.contains(l) => l.clone(),
            _ => looks.first().cloned().unwrap_or_else(|| wa::PLAIN.to_owned()),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl DeskMut<'_> {
    /// The package edits go to and the map the water is for ([`target`]).
    pub(super) fn water_target(&self) -> Result<(String, String), String> {
        target(self.session, self.loaded_map, || self.store.package())
    }

    /// The document of the package and map the tool is for, read from the
    /// package when it is a different one than was read last.
    pub(crate) fn water_follow(&mut self) -> Result<(), String> {
        let key = self.water_target()?;
        if self.water.key.as_ref() == Some(&key) {
            self.water.follow_own(self.session);
            return Ok(());
        }
        // Another level than the one followed: its looks are asked for
        // again (the first follow keeps what the game already said).
        if self.water.key.is_some() {
            self.water.looks_asked = false;
            self.water.game_looks.clear();
            self.water.forget_own();
        }
        self.water.follow_own(self.session);
        let file = wa::file_for(&key.1);
        let doc = match self.store.read_water(&key.0, &file) {
            Ok(Some(text)) => Doc::parse(&text).map_err(|e| format!("{file} in {} does not read: {e}", key.0))?,
            Ok(None) => Doc::default(),
            // The scratch package is made by the first edit.
            Err(_) if key.0 == super::patch_store::SCRATCH => Doc::default(),
            Err(e) => return Err(e),
        };
        self.water.doc = doc;
        self.water.key = Some(key);
        self.water.new_style = None;
        self.water.steps.clear();
        self.water.selected = None;
        self.water.drag = None;
        self.water.pick_serial = self.water.pick_serial.wrapping_add(1);
        self.water.pick_ray = None;
        Ok(())
    }

    /// Puts the Water tool in hand or away. In hand it follows the open
    /// level's water and asks the game which looks the level has.
    pub(crate) fn water_set_tool(&mut self, on: bool) -> Result<(), String> {
        if on {
            self.water_follow()?;
            // One tool has the pointer.
            if self.path_tool.on {
                self.path_set_tool(false)?;
            }
            self.water.state_outbox = true;
        } else {
            self.water.drag = None;
            self.water.pools.let_go();
            self.water.picker = false;
        }
        self.water.on = on;
        self.water.pick_serial = self.water.pick_serial.wrapping_add(1);
        self.water.pick_ray = None;
        Ok(())
    }

    /// Takes the looks the game said the level's own water has
    /// (`water.state`'s `looks`), and its own waters (`built_in`). An
    /// answer without one of them leaves it as it was. An answer about
    /// another map than the open one (`map`) is dropped whole.
    pub(crate) fn water_take_state(&mut self, state: &serde_json::Value) {
        // Follow first, so a level change does not clear what this brings.
        let followed = self.water_follow().is_ok();
        if let Some(map) = state.get("map").and_then(|m| m.as_str())
            && !(followed && self.water_target().is_ok_and(|(_, open)| open.eq_ignore_ascii_case(&bare(map))))
        {
            return;
        }
        if let Some(looks) = state.get("looks").and_then(|l| l.as_array()) {
            self.water.game_looks = looks.iter().filter_map(|l| l.as_str().map(str::to_owned)).collect();
        }
        if let Some(list) = state.get("built_in").and_then(|l| l.as_array()) {
            self.water.list_own(list.iter().filter_map(built_in).collect(), own::Lister::Game);
        }
    }

    /// Picks the look new water takes, and the picked surface's too when
    /// one is picked (one undo step).
    pub(crate) fn water_pick_look(&mut self, look: &str) -> Result<(), String> {
        if !self.read().water_looks().iter().any(|l| l == look) {
            return Err(format!("This level has no water look {look:?}: pick one of {}", self.read().water_looks().join(", ")));
        }
        self.water.look = Some(look.to_owned());
        if let Some(id) = self.water.selected.clone() {
            self.water_set(&id, None, None, Some(look))?;
        }
        Ok(())
    }

    /// Picks the level's own water `id`: the only pick.
    pub(crate) fn water_select_builtin(&mut self, id: &str) -> Result<(), String> {
        self.water_follow()?;
        if !self.water.built_in.iter().any(|b| b.id == id) {
            return Err(format!("This level came with no water {id:?}: {} are listed", self.water.built_in.len()));
        }
        self.water.selected = None;
        self.water.pools.pick(None);
        self.water.builtin_selected = Some(id.to_owned());
        self.water.drag = None;
        self.water.pick_serial = self.water.pick_serial.wrapping_add(1);
        self.water.pick_ray = None;
        Ok(())
    }

    /// Styles the picked water (one undo step); [`DEFAULT`] takes its entry
    /// out, for the level's own only. The style it already has changes and writes nothing.
    pub(crate) fn water_set_style(&mut self, style: &str) -> Result<(), String> {
        let style = checked_own_style(style)?;
        self.water_follow()?;
        let Some(key) = self.water.selected_key() else {
            return Err("Pick a water first: a style is for one water".to_owned());
        };
        if style == DEFAULT && self.water.selected.is_some() {
            return Err("Only water the level came with has a default: choose original, halo1, halo2 or halo3".to_owned());
        }
        if self.water.style_of(&key) == style {
            return Ok(());
        }
        let mut next = self.water.doc.clone();
        put_style(&mut next, key.clone(), style);
        next.check()?;
        let name = key.strip_prefix("placed:").unwrap_or(&key);
        let what = format!("style {name}");
        self.water_commit(next, what)
    }

    /// Set the style for future drags without changing the selected surface.
    pub(crate) fn water_set_new_style(&mut self, style: &str) -> Result<(), String> {
        self.water_follow()?;
        self.water.new_style = Some(checked_style(style)?);
        Ok(())
    }

    /// One lake may span several mesh parts. Style all the built-ins that are
    /// listed in one edit, preserving placed water. A running game lists those
    /// of the BSP it is in.
    pub(crate) fn water_set_built_in_style(&mut self, style: &str) -> Result<(), String> {
        let style = checked_builtin_style(style)?;
        self.water_follow()?;
        if self.water.built_in.is_empty() {
            return Err(self.water.short().unwrap_or("This level came with no water").to_owned());
        }
        let mut next = self.water.doc.clone();
        for row in &self.water.built_in {
            put_style(&mut next, row.id.clone(), style);
        }
        if next == self.water.doc {
            return Ok(());
        }
        next.check()?;
        self.water_commit(next, "style the level's own water".into())
    }

    /// The document is `next`: written to the package first, then one undo
    /// step called `what`, and the game asked to load the world again.
    pub(super) fn water_commit(&mut self, next: Doc, what: String) -> Result<(), String> {
        let before = self.water_swap(next)?;
        self.water.steps.push(Step { before, what }, next_on(&self.session.step_clock()));
        Ok(())
    }

    /// The document is `next`, written and shown, in no step of Undo of its
    /// own. Answers the one before.
    pub(super) fn water_swap(&mut self, next: Doc) -> Result<Doc, String> {
        let (_, map) = self.water_target()?;
        let text = next.to_yaml()?;
        let pkg = self.store.write_water(&map, &text)?;
        let before = std::mem::replace(&mut self.water.doc, next);
        self.water.key = Some((pkg, map));
        self.water.reload_outbox = true;
        Ok(before)
    }

    /// Lays a surface: `rect` (x0, y0, x1, y1), `height`, `look` (the one
    /// picked when none). Answers its id.
    pub(crate) fn water_add(&mut self, id: Option<&str>, rect: [f32; 4], height: f32, look: Option<&str>, style: Option<&str>) -> Result<String, String> {
        self.water_follow()?;
        let look = look.map_or_else(|| self.read().water_look(), str::to_owned);
        if !self.read().water_looks().contains(&look) {
            return Err(format!("This level has no water look {look:?}: pick one of {}", self.read().water_looks().join(", ")));
        }
        let style = checked_style(style.or(self.water.new_style).unwrap_or(self.water_next.id()))?;
        let (mut next, id) = self.water.doc.add(id, rect, height, &look)?;
        put_style(&mut next, placed_key(&id), style);
        self.water_commit(next, format!("add {id}"))?;
        self.water.select_placed(Some(id.clone()));
        Ok(id)
    }

    /// Changes surface `id`: its rectangle, height or look.
    pub(crate) fn water_set(&mut self, id: &str, rect: Option<[f32; 4]>, height: Option<f32>, look: Option<&str>) -> Result<(), String> {
        self.water_follow()?;
        if let Some(l) = look
            && !self.read().water_looks().iter().any(|k| k == l)
        {
            return Err(format!("This level has no water look {l:?}: pick one of {}", self.read().water_looks().join(", ")));
        }
        let next = self.water.doc.set(id, rect, height, look)?;
        self.water_commit(next, format!("change {id}"))
    }

    /// Removes surface `id`.
    pub(crate) fn water_remove(&mut self, id: &str) -> Result<(), String> {
        self.water_follow()?;
        let next = self.water.doc.remove(id)?;
        self.water_commit(next, format!("remove {id}"))?;
        if self.water.selected.as_deref() == Some(id) {
            self.water.selected = None;
        }
        Ok(())
    }

    /// The picked surface is deleted.
    pub(crate) fn water_remove_selected(&mut self) {
        let Some(id) = self.water.selected.clone() else { return };
        if let Err(e) = self.water_remove(&id) {
            self.error(e);
        }
    }

    /// A gesture let go: the document takes what it made, as one step.
    pub(crate) fn water_finish(&mut self, drag: Drag) {
        let made = match drag {
            Drag::Height { id, height } => self.water_set(&id, None, Some(height), None),
            Drag::Corner { id, corner, at } => {
                let Some(rect) = self.water.doc.get(&id).map(|s| corner_moved(s.rect, corner, at)) else { return };
                self.water_set(&id, Some(rect), None, None)
            }
            Drag::Move { id, grab, at } => {
                let Some(s) = self.water.doc.get(&id) else { return };
                let d = [at[0] - grab[0], at[1] - grab[1]];
                let rect = [s.rect[0] + d[0], s.rect[1] + d[1], s.rect[2] + d[0], s.rect[3] + d[1]];
                self.water_set(&id, Some(rect), None, None)
            }
        };
        if let Err(e) = made {
            self.error(e);
        }
    }

    /// Undo or redo one step of the water. Answers whether there was one.
    pub(crate) fn water_undo_redo(&mut self, undo: bool) -> bool {
        let Some(taken) = self.water.steps.take(undo) else {
            self.info(if undo { "nothing to undo" } else { "nothing to redo" });
            return true;
        };
        let written = self.water_target().and_then(|(_, map)| {
            let text = taken.step.before.to_yaml()?;
            self.store.write_water(&map, &text)
        });
        if let Err(e) = written {
            // The step stays where it was.
            self.water.steps.put_back(taken, undo);
            self.error(e);
            return true;
        }
        let Step { before, what } = taken.step;
        let before = std::mem::replace(&mut self.water.doc, before);
        let said = format!("{} {what} in the water", if undo { "undid" } else { "redid" });
        self.water.steps.took(Step { before, what }, taken.number, undo, &self.session.step_clock());
        if self.water.selected.as_deref().is_some_and(|id| self.water.doc.get(id).is_none()) {
            self.water.selected = None;
        }
        self.water.reload_outbox = true;
        self.info(said);
        true
    }
}

/// One `built_in` entry of `water.state`; `None` for one that lacks a field.
fn built_in(v: &serde_json::Value) -> Option<BuiltIn> {
    let text = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_owned);
    let c = v.get("centre")?.as_array().filter(|a| a.len() == 3)?;
    let axis = |i: usize| c[i].as_f64().map(|f| f as f32);
    Some(BuiltIn {
        id: text("id")?,
        look: text("look")?,
        loaded_style: Some(text("style").unwrap_or_else(|| ORIGINAL.into())),
        centre: [axis(0)?, axis(1)?, axis(2)?],
    })
}

/// The map's bare name.
pub fn bare(map: &str) -> String {
    content::package::bare_map(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ray(origin: Vec3, dir: Vec3) -> Ray {
        Ray { origin, dir }
    }

    #[test]
    fn a_corner_moves_and_keeps_the_opposite_one() {
        let r = [0.0, 0.0, 4.0, 2.0];
        assert_eq!(corner_moved(r, 0, [1.0, 1.0]), [1.0, 1.0, 4.0, 2.0]);
        assert_eq!(corner_moved(r, 2, [5.0, 6.0]), [0.0, 0.0, 5.0, 6.0]);
        assert_eq!(corner_moved(r, 1, [3.0, -1.0]), [0.0, -1.0, 3.0, 2.0]);
        assert_eq!(corner_moved(r, 3, [-2.0, 3.0]), [-2.0, 0.0, 4.0, 3.0]);
    }

    #[test]
    fn the_snap_is_a_sixteenth_of_a_world_unit() {
        assert_eq!(snap(0.03), 0.0);
        assert_eq!(snap(0.04), 0.0625);
        assert_eq!(snap(-1.0), -1.0);
    }

    #[test]
    fn a_gesture_shows_the_document_with_it_applied() {
        let doc = Doc::default().add(None, [0.0, 0.0, 4.0, 2.0], 1.0, "plain").unwrap().0;
        let mut w = Water { doc, ..Water::default() };
        w.drag = Some(Drag::Height { id: "water-1".into(), height: 3.0 });
        assert_eq!(w.shown()[0].height, 3.0);
        w.drag = Some(Drag::Move { id: "water-1".into(), grab: [1.0, 1.0], at: [2.0, 0.0] });
        assert_eq!(w.shown()[0].rect, [1.0, -1.0, 5.0, 1.0]);
        assert_eq!(w.doc().surfaces[0].rect, [0.0, 0.0, 4.0, 2.0], "the document is not changed by a gesture");
    }

    #[test]
    fn a_ray_picks_the_surface_it_meets_first() {
        let (doc, _) = Doc::default().add(None, [0.0, 0.0, 4.0, 4.0], 1.0, "plain").unwrap();
        let (doc, _) = doc.add(None, [0.0, 0.0, 4.0, 4.0], 2.0, "plain").unwrap();
        let w = Water { doc, ..Water::default() };
        // From above, looking straight down: the higher surface is nearer.
        assert_eq!(w.pick(&ray([2.0, 2.0, 10.0], [0.0, 0.0, -1.0])).as_deref(), Some("water-2"));
        // From below, looking up: the lower one.
        assert_eq!(w.pick(&ray([2.0, 2.0, -10.0], [0.0, 0.0, 1.0])).as_deref(), Some("water-1"));
        assert_eq!(w.pick(&ray([9.0, 9.0, 10.0], [0.0, 0.0, -1.0])), None);
    }
}
