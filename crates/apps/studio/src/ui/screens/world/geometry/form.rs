//! The Geometry pane: the operations and the numbers of the one in hand,
//! where the selection goes, what it is made of, its room, the pieces cut
//! out of the level, and whether the game takes the result.

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use geometry_edit::mesh_edit::{MeshOp, SliceKeep};
use geometry_edit::{CollisionState, SnipKind, Target, TargetKind, move_matrix};
use map::TagId;

use super::looks::{Look, Looks};
use super::{FALLOFFS, Now, count, whole};
use crate::app::bsp_build::{BuildOp, BuildTools, Way};
use crate::app::bsp_edit::{BspAction, NOTHING_TO_SAVE};
use crate::app::bsp_edit::properties::{self, Palette};
use crate::app::bsp_surgery::{CutPivot, SurgeryAction};
use crate::app::bsp_whole::{WholeAction, WholeMaterial, WholeSelect, WholeShape, WholeStatus, WholeTools};
use crate::app::flat_picture::shrink;
use crate::app::geometry_kind::CollisionView;
use crate::app::map_pack::Picture;
use crate::app::mesh_tool::ToolKey;
#[cfg(feature = "native")]
use crate::app::textures::BitmapAction;
use crate::app::{Action, App};
use crate::ui::kit::words::{self, thousands};
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::{self, Level};
#[cfg(feature = "native")]
use crate::ui::kit::field::{self, Number};
use crate::ui::kit::field::{Change, Combo, Limit, PaletteActions, TagField, TagHit, Vector};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Column, Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::modeling::{self, tools};
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::screens::world::land::{self, Draft};
use crate::ui::screens::world::parts;
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

/// How long a side of a texture's picture is, in pixels.
const PICTURE: u32 = 128;
/// The materials that have a card.
const CARDS: usize = 4;
const UNITS: &str = "units";

/// The parts of the pane, by their place in [`Form::open`].
const OP: usize = 0;
const SELECT: usize = 1;
const PLACE: usize = 2;
const SHAPE: usize = 3;
const SURFACE: usize = 4;
const ROOM: usize = 5;
const PIECE: usize = 6;
const CHECKS: usize = 7;
const SHOW: usize = 8;
const LAST: usize = 9;
const MORE: usize = 10;

/// Where the selection goes, typed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Go {
    by: [f32; 3],
    turn: [f32; 3],
    size: [f32; 3],
}

impl Default for Go {
    fn default() -> Self {
        Self { by: [0.0; 3], turn: [0.0; 3], size: [1.0; 3] }
    }
}

impl Go {
    /// The edit it is, `None` while it goes nowhere.
    fn shape(&self, tools: &WholeTools) -> Option<WholeShape> {
        (*self != Self::default()).then(|| WholeShape::Soft {
            translate: self.by,
            rotate: self.turn.map(f32::to_radians),
            scale: self.size,
            pivot: None,
            radius: tools.drag_radius(),
            falloff: tools.falloff,
        })
    }
}

pub(super) struct Form {
    open: [bool; 11],
    go: Go,
    texture_size: Draft<f32>,
    texture_turn: Draft<f32>,
    texture_slide: Draft<[f32; 2]>,
    /// What the materials look like.
    looks: Looks,
    /// The textures of the materials that have no look, one more each frame.
    pictures: HashMap<TagId, Option<Arc<Picture>>>,
    /// The checks come into view the next time the pane is drawn.
    seek: bool,
    join: Caps,
    piece_mode: bool,
    move_open: bool,
    follows_open: bool,
    join_open: bool,
    save_open: bool,
    limits_open: bool,
    sculpt_open: bool,
    sorted: Option<(usize, bool)>,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            open: [true, false, false, false, true, true, false, true, false, true, false],
            go: Go::default(),
            texture_size: Draft::default(),
            texture_turn: Draft::default(),
            texture_slide: Draft::default(),
            looks: Looks::default(),
            pictures: HashMap::new(),
            seek: false,
            join: Caps::default(),
            piece_mode: false,
            move_open: true,
            follows_open: true,
            join_open: true,
            save_open: true,
            limits_open: true,
            sculpt_open: true,
            sorted: None,
        }
    }
}

pub(super) const fn icon(op: BuildOp) -> Icon {
    match op {
        BuildOp::Pull => Icon::Extrude,
        BuildOp::Inset => Icon::Inset,
        BuildOp::Bevel => Icon::Bevel,
        BuildOp::Cut => Icon::Loop,
        BuildOp::Divide => Icon::Split,
        BuildOp::Slice => Icon::Slice,
        BuildOp::Bridge => Icon::Bridge,
        BuildOp::Fill => Icon::Fill,
        BuildOp::Mirror => Icon::Mirror,
        BuildOp::CopyHalf => Icon::Clone,
        BuildOp::Weld => Icon::Weld,
        BuildOp::Delete => Icon::Delete,
    }
}

pub(super) const fn does(op: BuildOp) -> &'static str {
    match op {
        BuildOp::Pull => "Pulls the selected faces out of the level, or pushes them in",
        BuildOp::Inset => "Draws a smaller copy of the selected faces inside them",
        BuildOp::Bevel => "Rounds the selected edges with a sloping face",
        BuildOp::Cut => "Cuts a ring of new edges round the level through one edge",
        BuildOp::Divide => "Cuts every selected edge into equal parts",
        BuildOp::Slice => "Cuts the selection in half with a flat plane",
        BuildOp::Bridge => "Joins two openings with a tunnel of faces",
        BuildOp::Fill => "Closes an opening with a face",
        BuildOp::Mirror => "Turns the selection round as a mirror shows it",
        BuildOp::CopyHalf => "Copies one half of the selection over the other",
        BuildOp::Weld => "Joins corners that lie near each other",
        BuildOp::Delete => "Takes the selection out of the level",
    }
}

const fn keys(op: BuildOp) -> Bound {
    match op {
        BuildOp::Pull => Bound::Own("E"),
        BuildOp::Inset => Bound::Own("I"),
        BuildOp::Bevel => Bound::Own("B"),
        BuildOp::Cut => Bound::Own("K"),
        BuildOp::Bridge | BuildOp::Fill => Bound::Own("F"),
        BuildOp::Delete => Bound::Own("X"),
        _ => Bound::Focused("Return"),
    }
}

/// Whether `op` waits for a press on its button in the pane: it has a
/// number and nothing follows the pointer.
const fn waits(op: BuildOp) -> bool {
    matches!(op, BuildOp::Divide | BuildOp::Weld)
}

/// A yes or no, with its usual answer.
fn check(ui: &Ui, id: &str, tip: Tip<'_>, words: &str, usual: bool, value: &mut bool) {
    let was = (*value != usual).then_some(if usual { "on" } else { "off" });
    if land::property(ui, id, tip, was, |_| {
        button::check(ui, id, &Tip::new(words, tip.does), value, false, None);
    }) {
        *value = usual;
    }
}

fn plane(ui: &Ui, t: &mut BuildTools, does: &str) {
    let usual = BuildTools::default().plane;
    let on = t.plane.axis.min(2);
    if let Some(n) = land::choice(ui, "geometry-axis", Tip::new("Across", does), &["X", "Y", "Z, up and down"], on) {
        t.plane.axis = n;
    }
    let tip = Tip::new("Through", "Where the plane stands before it is moved");
    if let Some(n) = land::choice(ui, "geometry-through", tip, &["The selection", "The level's middle"], usize::from(t.plane.level_centre)) {
        t.plane.level_centre = n == 1;
    }
    let tip = Tip::new("Moved by", "How far along its axis the plane is from there");
    land::number(ui, "geometry-offset", tip, usual.offset, &mut t.plane.offset, |n| n.step(0.01, 2).unit(UNITS));
}

/// The numbers of `op`.
fn numbers(ui: &Ui, op: BuildOp, t: &mut BuildTools) {
    let usual = BuildTools::default();
    let alone = |t: &mut BuildTools| {
        let tip = Tip::new("Each on its own", "Works on every face by itself, and not on all of them as one");
        if land::property(ui, "geometry-alone", tip, t.alone.then_some("off"), |_| {
            button::tick(ui, "geometry-alone", &tip, &mut t.alone, None);
        }) {
            t.alone = false;
        }
    };
    match op {
        BuildOp::Pull => {
            let tip = Tip::new("Distance", "How far it is pulled out, or pushed in below 0");
            land::number(ui, "geometry-distance", tip, usual.pull, &mut t.pull, |n| n.step(0.01, 2).unit(UNITS));
            let mut taper = t.taper * 100.0;
            let tip = Tip::new("Taper", "How much smaller the far end is");
            if land::number(ui, "geometry-taper", tip, 0.0, &mut taper, |n| n.ends([0.0, 100.0]).step(0.5, 0).unit("%")) {
                t.taper = taper / 100.0;
            }
            let on = Way::ALL.iter().position(|w| *w == t.way).unwrap_or(0);
            if let Some(n) = land::choice(ui, "geometry-way", Tip::new("Direction", "The way it is pulled"), &Way::ALL.map(Way::name), on) {
                t.way = Way::ALL[n];
            }
            alone(t);
        }
        BuildOp::Inset => {
            let tip = Tip::new("Width", "How far in from its edge the smaller copy is");
            land::number(ui, "geometry-inset", tip, usual.inset, &mut t.inset, |n| n.step(0.01, 2).unit(UNITS));
            let tip = Tip::new("Depth", "How far the copy is pushed in, or pulled out below 0");
            land::number(ui, "geometry-inset-depth", tip, usual.inset_depth, &mut t.inset_depth, |n| n.step(0.01, 2).unit(UNITS));
            t.inset = t.inset.max(0.0);
            alone(t);
        }
        BuildOp::Bevel => {
            let tip = Tip::new("Width", "How far from the edge the slant starts");
            land::number(ui, "geometry-bevel", tip, usual.bevel, &mut t.bevel, |n| n.step(0.01, 2).unit(UNITS));
            t.bevel = t.bevel.max(0.0);
        }
        BuildOp::Cut => {
            let mut cuts = t.cuts as f32;
            let tip = Tip::new("Rings", "How many rings of edges are cut, evenly apart");
            if land::number(ui, "geometry-cuts", tip, usual.cuts as f32, &mut cuts, |n| n.ends([1.0, 32.0]).step(0.05, 0)) {
                t.cuts = cuts.round().max(1.0) as u32;
            }
            if t.cuts == 1 {
                let mut at = t.cut_at * 100.0;
                let tip = Tip::new("Along", "Where along the edge the ring is cut");
                if land::number(ui, "geometry-cut-at", tip, 50.0, &mut at, |n| n.ends([1.0, 99.0]).step(0.5, 0).unit("%")) {
                    t.set_amount(BuildOp::Cut, at / 100.0);
                }
            }
        }
        BuildOp::Divide => {
            let mut cuts = t.divide as f32;
            let tip = Tip::new("Cuts", "How many times each edge is cut");
            if land::number(ui, "geometry-divide", tip, usual.divide as f32, &mut cuts, |n| n.ends([1.0, 16.0]).step(0.05, 0)) {
                t.divide = cuts.round().max(1.0) as u32;
            }
        }
        BuildOp::Slice => {
            plane(ui, t, "The axis the cut stands across");
            const KEEP: [(SliceKeep, &str); 3] = [(SliceKeep::Both, "Both halves"), (SliceKeep::Front, "The far half"), (SliceKeep::Back, "The near half")];
            let on = KEEP.iter().position(|(k, _)| *k == t.keep).unwrap_or(0);
            let tip = Tip::new("Keeps", "What is left. The far half is the one with the larger numbers on the axis");
            if let Some(n) = land::choice(ui, "geometry-keep", tip, &KEEP.map(|(_, words)| words), on) {
                t.keep = KEEP[n].0;
            }
            let tip = Tip::new("Cut face", "Closes the cut with a face, so nobody falls through it");
            check(ui, "geometry-cap", tip, "Close it", usual.fill, &mut t.fill);
        }
        BuildOp::Mirror => {
            plane(ui, t, "The axis the mirror stands across");
            let tip = Tip::new("Original", "Leaves the selection where it is and adds its mirror image");
            check(ui, "geometry-mirror-copy", tip, "Keep it", usual.mirror_copy, &mut t.mirror_copy);
        }
        BuildOp::CopyHalf => {
            plane(ui, t, "The axis the two halves lie along");
            let tip = Tip::new("Copies", "Which half is copied over the other. The far half is the one with the larger numbers on the axis");
            if let Some(n) = land::choice(ui, "geometry-half", tip, &["The far half", "The near half"], usize::from(t.plane.back)) {
                t.plane.back = n == 1;
            }
        }
        BuildOp::Weld => {
            let tip = Tip::new("Within", "Corners nearer than this become one");
            land::number(ui, "geometry-weld", tip, usual.weld, &mut t.weld, |n| n.ends([0.0, 1.0]).step(0.001, 3).unit(UNITS));
        }
        BuildOp::Bridge | BuildOp::Fill | BuildOp::Delete => {}
    }
}

/// [`land::say`] for a sentence that may take several lines.
fn long(ui: &Ui, level: Level, words: &str) {
    parts::lines(ui, level.icon(), level.colour(), words);
}

/// Capacity in the current structure, including what Save would add.
fn capacity(ui: &Ui, id: &str, tip: Tip<'_>, fill: geometry_edit::Fill) {
    form::Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
        Limit { id, tip, now: fill.used, most: fill.most, width }.show(ui);
    });
}

/// A material's own name, without the folders before it.
fn short(name: &str) -> &str {
    name.rsplit(['\\', '/']).next().unwrap_or(name)
}

/// The texture made `size` times larger, or turned by `degrees`, about the
/// picture's own corner, so that faces on both sides of a seam go alike.
pub(super) fn texture(size: f32, degrees: f32, [u, v]: [f32; 2]) -> MeshOp {
    let k = 1.0 / size.max(0.01);
    let (s, c) = degrees.to_radians().sin_cos();
    MeshOp::UvTransform { matrix: [[k * c, -k * s, u], [k * s, k * c, v]] }
}

/// The picture of texture `base`, or why it has none. None while a page is
/// still reading it.
fn texture_of(app: &App, base: TagId) -> Option<Result<Picture, String>> {
    #[cfg(feature = "native")]
    return Some(app.bitmap_picture(base, 0));
    #[cfg(not(feature = "native"))]
    match app.disc().read(("geometry picture", u64::from(base.0)), || {
        crate::app::flat_picture::bitmap_picture(&mut app.open_shown_map()?, &mut app.shown_raw_files()?, base, 0)
    }) {
        Err(why) if crate::app::art_reads::is_reading(&why) => None,
        read => Some(read),
    }
}

impl Form {
    pub(super) fn forget(&mut self, gpu: &mut Gpu<'_>) {
        self.go = Go::default();
        self.looks.forget(gpu);
        self.pictures.clear();
    }

    pub(super) fn to_checks(&mut self) {
        self.open[CHECKS] = true;
        self.seek = true;
    }

    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        let (ui, room) = (cx.ui, cx.room);
        let part = super::focused(cx.app);
        land::inspector(ui, "##geometry-pane", room, || {
            if let Some(s) = &now.status {
                self.draw(cx, now, s);
            } else if let Some(t) = part {
                self.part(cx, t);
            } else {
                closed(cx);
            }
        });
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>, now: &Now, part: Option<Target>) {
        let ui = cx.ui;
        let build = cx.app.bsp.build;
        let picked = part.and_then(|t| cx.app.modeling.session.mesh(t)).map(|m| {
            let selection = m.selection();
            (!selection.is_empty(), selection.edges().next().is_some(), selection.faces().next().is_some())
        });
        let some = picked.map_or_else(|| now.status.as_ref().is_some_and(|s| s.selected > 0), |p| p.0);
        for op in BuildOp::ALL {
            let command = part.and_then(|_| part_key(op));
            if part.is_some() && command.is_none() {
                continue;
            }
            if op != BuildOp::Pull {
                bar::next(ui);
            }
            let off = if let Some((_, edges, faces)) = picked {
                match op {
                    BuildOp::Cut | BuildOp::Bevel if !edges => Some("Select an edge first"),
                    BuildOp::Pull if !edges && !faces => Some("Select an edge or a face first"),
                    BuildOp::Inset if !faces => Some("Select a face first"),
                    _ => (!some).then_some("Select something first"),
                }
            } else {
                now.off(op).filter(|_| !waits(op))
            };
            // Tool supplies ##, keep the same ### operation ids as the walk.
            let id = format!("#{}", op.id());
            let name = if part.is_some() && op == BuildOp::Fill { "Fill or bridge" } else { op.name() };
            let tip = if part.is_some() && op == BuildOp::Fill {
                "Closes one loop or joins two openings"
            } else if part.is_none() && waits(op) {
                "Shows the settings for this operation"
            } else {
                does(op)
            };
            let key = match (part.is_some(), op) {
                (true, BuildOp::Bevel) => Bound::Own("Ctrl+B"),
                (true, BuildOp::Cut) => Bound::Own("Ctrl+R"),
                _ => keys(op),
            };
            if Tool::new(&id, icon(op), name, tip).key(key).on(part.is_none() && build.op == op).off(off).show(ui) {
                if let Some(k) = command {
                    tools::key(cx, part, k);
                    self.open[LAST] = true;
                } else {
                    self.open[OP] = true;
                    let tools = build.started(op);
                    cx.actions.push(if waits(op) {
                        Action::Bsp(BspAction::BuildTools(tools))
                    } else if op.is_tried() {
                        whole(WholeAction::Try { op, tools, ray: None })
                    } else {
                        whole(WholeAction::Build { op, tools, ray: None })
                    });
                }
            }
        }
        bar::next(ui);
        let more = Tool::new("geometry-more", Icon::More, "More mesh tools", "Join, copy, dissolve, change faces or simplify the mesh").show(ui);
        button::fly_out(ui, "geometry-more", more, || tools::more(cx, part, some));
        if let Some(t) = part {
            modeling::sculpt_tool(ui, cx.app, t);
        }
        bar::next(ui);
        if Tool::new("geometry-structure", Icon::Level, "Level structure", "Shows rooms, placed pieces and raw structure tags").show(ui) {
            cx.show_pane(super::STRUCTURE);
        }
        if part.is_none() {
            bar::next(ui);
            self.wrap(cx);
        }
    }

    fn wrap(&self, cx: &mut Cx<'_, '_>) {
        if Tool::new("geometry-wrap", Icon::Picture, "Wrap", "Shows the selected faces on their texture beside the level").show(cx.ui) {
            cx.show_pane(super::WRAP);
        }
    }

    fn part(&mut self, cx: &mut Cx<'_, '_>, t: Target) {
        let ui = cx.ui;
        let g = &cx.app.modeling.session;
        let Some(mesh) = g.mesh(t) else { return };
        let some = !mesh.selection().is_empty();
        let tool = &mut cx.app.modeling.tool;
        if let Some(last) = tool.last.as_ref().filter(|l| l.target == t && l.rev == g.rev()) {
            if self.band(ui, LAST, "geometry-last", tools::last_name(last), "") {
                tools::last_op_body(ui, last, &mut tool.draft, cx.actions);
            }
        } else {
            tool.draft = None;
        }
        if self.band(ui, SELECT, "geometry-select", "Selection", "") {
            selection(cx, some, Some(t));
        }
        if self.band(ui, PLACE, "geometry-place", "Move, turn and size", "") {
            self.place(cx, some, Some(t));
        }
        if self.band(ui, SHOW, "geometry-overlays", "Show", "") {
            tools::overlays(ui, &mut cx.app.modeling.tool);
        }
        let name = cx.app.area_chip(t);
        if self.band(ui, ROOM, "geometry-room", &name, "") {
            land::acts(ui, |w| {
                if Button::new("geometry-open", "Open the whole level", "Keeps this edit and works across rooms again").width(w).show(ui) {
                    cx.actions.push(whole(WholeAction::Open { tag: Some(t.tag), instances: t.kind == TargetKind::InstanceDef }));
                }
            });
            let state = cx.app.modeling.session.collision_state(t);
            collision_controls(cx, t.tag, state);
        }
        self.wrap(cx);
        modeling::properties(cx, t, &mut self.sculpt_open);
        let off = cx.app.bsp_save_refusal();
        save_row(cx, off.as_deref());
    }

    fn band(&mut self, ui: &Ui, part: usize, id: &str, words: &str, note: &str) -> bool {
        form::band(ui, id, words, note, &mut self.open[part]);
        self.open[part]
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>, now: &Now, s: &WholeStatus) {
        let ui = cx.ui;
        let pieces = cx.app.bsp.build.piece;
        let some = s.selected > 0;
        if some && !pieces {
            cx.app.sync_tags();
        }
        if pieces && !self.piece_mode {
            self.open[PIECE] = true;
            self.move_open = true;
        }
        self.piece_mode = pieces;
        if pieces {
            self.pieces(cx, now, some);
            cut_checks(cx, now, s, self, false);
        }

        let op = cx.app.bsp.build.op;
        if (!pieces || s.trying.is_some() || waits(op)) && (!matches!(op, BuildOp::Bridge | BuildOp::Fill | BuildOp::Delete) || s.trying.is_some())
            && self.band(ui, OP, "geometry-op", op.name(), "")
        {
            operation(cx, now, op);
        }
        if !pieces && self.band(ui, SURFACE, "geometry-surface", "Surface", "") {
            self.surface(cx, now, now.has_faces);
        }
        if !pieces && self.band(ui, ROOM, "geometry-room", "Room", "") {
            let room = match now.rooms.as_slice() {
                [] if some => "None".to_owned(),
                [] => "No selection".to_owned(),
                [one] => format!("Room {one}"),
                many => count(many.len(), "room", "rooms"),
            };
            let tip = Tip::new("In", "The rooms in this BSP that contain the selection");
            land::property(ui, "geometry-in", tip, None, |w| words::readout(ui, &words::fit(ui, &room, w), None));
            if let [room] = now.rooms.as_slice()
                && let Some(palette) = properties::ambience(&cx.app.tags, s.tag, *room)
                && (!palette.entries.is_empty() || palette.current != -1)
            {
                ambience(cx, &palette, s.trying.is_some());
            }
        }
        let receipt = pieces && cx.app.surgery.last(&cx.app.modeling.session).is_some_and(|cut| cut.room.tag == s.tag);
        if std::mem::take(&mut self.seek) {
            if receipt {
                self.open[MORE] = true;
            }
            ui.set_scroll_here_y(0.0);
        }
        if receipt {
            if !self.open[MORE] {
                return;
            }
            form::band(ui, "geometry-limits", "Limits", "", &mut self.open[CHECKS]);
        } else {
            let mut more = self.open[MORE];
            options_band(ui, "geometry-limits", "Limits", &mut self.open[CHECKS], &mut more);
            self.open[MORE] = more;
        }
        if self.open[CHECKS] {
            checks(cx, now, s);
            if !pieces { cut_checks(cx, now, s, self, false); }
        }
        if self.open[MORE] {
            if self.band(ui, SELECT, "geometry-select", "Selection", "") {
                selection(cx, some, None);
            }
            if self.band(ui, PLACE, "geometry-place", "Move, turn and size", "") {
                self.place(cx, some, None);
            }
            if self.band(ui, SHAPE, "geometry-shape", "Shape the ground", "") {
                shape(cx, some);
            }
            if !pieces { self.pieces(cx, now, some); }
            rooms(cx, s);
            paint(cx);
        }
    }

    fn pieces(&mut self, cx: &mut Cx<'_, '_>, now: &Now, some: bool) {
        let ui = cx.ui;
        if self.band(ui, PIECE, "geometry-piece", "Pieces", "") {
            connected(cx, now, some);
        }
        form::band(ui, "geometry-move-cut", "Move from cut", "", &mut self.move_open);
        if self.move_open {
            piece(cx, now, some, &mut self.join);
        }
    }

    pub(super) fn table(&mut self, cx: &mut Cx<'_, '_>, now: &Now) {
        if let Some(part) = super::focused(cx.app) {
            let (ui, room) = (cx.ui, cx.room);
            land::inspector(ui, "##part-checks", room, || {
                modeling::checks(ui, cx.app, part);
                crate::ui::Studio::geometry_receipt(cx, Some(part));
            });
        } else if let Some(status) = &now.status {
            Area::here(cx.ui, cx.room).scroll(cx.ui, "##cut-checks", |column| {
                column.put(|_| cut_checks(cx, now, status, self, true));
            });
        }
    }

    /// The selection moved, turned and sized by what is typed, in one step.
    fn place(&mut self, cx: &mut Cx<'_, '_>, some: bool, part: Option<Target>) {
        let ui = cx.ui;
        let off = (!some).then_some("Select something first");
        for (id, name, does, speed, decimals, unit, value, rest) in [
            ("geometry-by", "Move by", "How far it goes along each axis", 0.05, 2, "", &mut self.go.by, 0.0),
            ("geometry-turned", "Turn by", "How far it turns about each axis, in degrees", 0.5, 1, "\u{b0}", &mut self.go.turn, 0.0),
            ("geometry-sized", "Size", "How many times larger it is along each axis", 0.01, 2, "", &mut self.go.size, 1.0),
        ] {
            let tip = Tip::new(name, does);
            let was = (*value != [rest; 3]).then_some(if rest == 0.0 { "0" } else { "1" });
            if land::property(ui, id, tip, was, |width| {
                Vector { id, tip, width, speed, decimals, unit, steers: false, change: Change::None, off }.show(ui, value);
            }) {
                *value = [rest; 3];
            }
        }
        let shape = self.go.shape(&cx.app.bsp.whole_tools);
        let off = off.or(shape.is_none().then_some("Type how far first"));
        let mut done = false;
        land::acts(ui, |w| {
            done = Button::new("geometry-go", "Move it", "Moves, turns and sizes the selection as one step of Undo").width(w).off(off).show(ui);
        });
        if let Some(shape) = shape.filter(|_| done) {
            if let Some(t) = part {
                use geometry_edit::mesh_edit::Affine;
                use crate::app::bsp_whole::compose;
                let mut xf = Affine::scale(self.go.size);
                for (axis, degrees) in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].into_iter().zip(self.go.turn) {
                    xf = compose(&Affine::rotate(axis, degrees.to_radians()), &xf);
                }
                let matrix = compose(&Affine::translate(self.go.by), &xf).rows;
                tools::apply(cx.actions, Some(t), MeshOp::Transform { matrix, pivot: None });
            } else {
                cx.actions.push(whole(WholeAction::Shape(shape)));
            }
            self.go = Go::default();
        }
    }

    /// The picture of a material's texture, read one a frame.
    fn picture(&mut self, app: &App, base: TagId, read: &mut bool) -> Option<Arc<Picture>> {
        if !self.pictures.contains_key(&base) && !std::mem::replace(read, true) {
            let Some(read) = texture_of(app, base) else { return None };
            self.pictures.insert(base, read.ok().map(|p| Arc::new(shrink(&p, PICTURE))));
        }
        self.pictures.get(&base).cloned().flatten()
    }

    /// What a material's card shows: how the material looks, the picture of
    /// its texture when it has no look, and nothing while it is read.
    fn swatch(&mut self, cx: &mut Cx<'_, '_>, m: &WholeMaterial, area: Area, read: &mut bool) -> Option<TextureId> {
        if m.water {
            return None;
        }
        // Two pixels to a point, for a sharp picture on every display.
        let size = area.size().map(|v| (v * 2.0) as u32);
        match m.shader.map_or(Look::None, |shader| self.looks.show(cx.app, cx.gpu, shader, size)) {
            Look::Drawn(picture) => Some(picture),
            Look::Reading => None,
            Look::None => {
                let base = m.base?;
                let picture = self.picture(cx.app, base, read)?;
                cx.studio.map_list.picture(cx.gpu, &format!("geometry:{:08x}", base.0), &picture)
            }
        }
    }

    fn surface(&mut self, cx: &mut Cx<'_, '_>, now: &Now, some: bool) {
        let ui = cx.ui;
        let materials = cx.app.bsp.whole.as_ref().map(|w| w.materials.clone()).unwrap_or_default();
        if materials.is_empty() {
            land::say(ui, Level::Warning, "No materials found in this BSP");
            return;
        }
        let off = (!some).then_some("Select faces first");
        let mut picked = None;
        let indices = now.material.into_iter().chain(now.materials.iter().map(|&(index, _)| index).filter(|index| Some(*index) != now.material));
        let cards: Vec<_> = indices.filter_map(|index| materials.iter().find(|m| m.index == index)).take(CARDS).collect();
        if !cards.is_empty() {
            let mut read = false;
            layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |body| {
                let [photo, height] = size::SURFACE_PICTURE;
                let natural = CARDS as f32 * photo + (CARDS - 1) as f32 * space::WORD;
                body.put(|width| layout::across(ui, [width.min(natural), height], &[Len::REST; CARDS], space::WORD, |n, slot| {
                    let Some(&m) = cards.get(n) else { return };
                    let picture = self.swatch(cx, m, slot, &mut read);
                    let id = format!("geometry-material-{}", m.index);
                    let (icon, does) = if m.water {
                        (Icon::Water, "Puts water on the selected faces. Its reflections need the level around it")
                    } else {
                        (Icon::Material, "Puts this material on the selected faces")
                    };
                    let tip = Tip::new(short(&m.name), does).note(&m.name);
                    let one = Card { id: &id, tip, note: "", picture, icon, selected: now.material == Some(m.index), off };
                    if one.plain(ui, slot.size()).clicked {
                        picked = Some(m.index);
                    }
                }));
            }));
        }

        let names: Vec<&str> = materials.iter().map(|m| m.name.as_str()).collect();
        let on = now.material.and_then(|k| materials.iter().position(|m| m.index == k));
        let current = on.map(|n| &materials[n]);
        let shader = current.and_then(|m| m.shader);
        let clear = now.material == Some(u16::MAX);
        let shown = match on {
            Some(n) => short(names[n]),
            None if clear => "None",
            None if some => "Several",
            None => "Select faces first",
        };
        let tip = Tip::new("Material", "What the selected faces are made of").key(Bound::Focused("Return"))
            .note(current.map_or("", |m| m.name.as_str()));
        land::property(ui, "geometry-material", tip, None, |width| {
            let field = TagField {
                id: "geometry-material", tip, icon: Icon::Material,
                path: current.filter(|m| m.shader.is_some()).map_or("", |m| m.name.as_str()),
                class: "shad", missing: false, takes: &["shad"], width, change: Change::None, off,
            };
            let actions = PaletteActions {
                open_off: shader.is_none().then_some("Pick faces with one material first"),
                clear_off: clear.then_some("The faces have no material"),
            };
            let (hit, choice) = field.choose_palette(ui, shown, &names, on.unwrap_or(names.len()), actions);
            picked = match hit {
                Some(TagHit::Open) => {
                    if let Some(shader) = shader {
                        cx.actions.push(Action::OpenTagBeside(shader));
                    }
                    None
                }
                Some(TagHit::Clear) => Some(u16::MAX),
                Some(TagHit::Drop(path)) => materials.iter().find(|m| m.shader.is_some() && m.name == path).map(|m| m.index),
                _ => choice.map(|n| materials[n].index),
            }.or(picked);
        });
        if let Some(material) = picked.filter(|k| now.material != Some(*k)) {
            cx.actions.push(whole(WholeAction::Op { ops: vec![MeshOp::SetMaterial { material }], merge: None }));
        }

        let tip = Tip::new("Texture size", "Draws the texture this many times larger. It reads 1 again once that is done");
        let larger = self.texture_size.show(ui, &1.0, |v| {
            land::number(ui, "geometry-texture-size", tip, 1.0, v, |n| n.step(0.01, 2).unit("×").off(off))
        });
        let tip = Tip::new("Texture turn", "Turns the texture by this much. It reads 0 again once that is done");
        let turned = self.texture_turn.show(ui, &0.0, |v| {
            land::number(ui, "geometry-texture-turn", tip, 0.0, v, |n| n.step(0.5, 0).unit("\u{b0}").off(off))
        });
        let tip = Tip::new("Slide", "Shifts the texture across or along the face");
        let slide = self.texture_slide.show(ui, &[0.0; 2], |value| {
            let mut changed = false;
            land::property(ui, "geometry-texture-slide", tip, None, |width| {
                let field = Vector { id: "geometry-texture-slide", tip, width, speed: 0.01, decimals: 2, unit: "", steers: false, change: Change::None, off };
                changed = field.show(ui, value).changed;
            });
            changed
        });
        if larger.is_some() || turned.is_some() || slide.is_some() {
            let op = texture(larger.unwrap_or(1.0), turned.unwrap_or(0.0), slide.unwrap_or([0.0; 2]));
            cx.actions.push(whole(WholeAction::Op { ops: vec![op], merge: None }));
        }
        if let (Some(s), Some(slot)) = (&now.status, now.collision_material)
            && let Some(palette) = properties::sounds_like(&cx.app.tags, s.tag, slot)
        {
            sounds_like(cx, &palette, s.trying.is_some());
        }
    }
}

fn sounds_like(cx: &mut Cx<'_, '_>, palette: &Palette, trying: bool) {
    let ui = cx.ui;
    let id = "geometry-sounds-like";
    let tip = Tip::new("Sounds like", "Sets the physical material for every face that uses this collision material")
        .key(Bound::Focused("Return"));
    let choices: Vec<_> = palette.entries.iter().map(|e| e.name.as_str()).collect();
    let on = palette.entries.iter().position(|e| e.index == palette.current);
    let shown = on.map_or("None", |n| choices[n]);
    let off = palette.off.as_deref().or(trying.then_some("Finish the current edit first"));
    land::property(ui, id, tip, None, |width| {
        if let Some(n) = Combo::new(id, tip, shown, width).off(off).choose(ui, &choices, on.unwrap_or(choices.len()))
            && let Some(write) = palette.edit(palette.entries[n].index)
        {
            cx.actions.push(Action::Bsp(BspAction::Property(write)));
        }
    });
}

fn ambience(cx: &mut Cx<'_, '_>, palette: &Palette, trying: bool) {
    let ui = cx.ui;
    let id = "geometry-ambience";
    let tip = Tip::new("Ambience", "Sets the background sound for this room").key(Bound::Focused("Return"));
    let choices: Vec<_> = palette.entries.iter().map(|e| e.name.as_str()).collect();
    let on = palette.entries.iter().position(|e| e.index == palette.current);
    let entry = on.map(|n| &palette.entries[n]);
    let tag = entry.and_then(|e| e.tag);
    let path = tag.and_then(|tag| cx.app.tags.tag(tag)).map_or("", |t| t.name.as_str());
    let shown = entry.map_or(if palette.current == -1 { "None" } else { "Missing" }, |e| e.name.as_str());
    let off = palette.off.as_deref().or(trying.then_some("Finish the current edit first"));
    land::property(ui, id, tip, None, |width| {
        let field = TagField {
            id, tip, icon: Icon::Sound, path, class: "lsnd", takes: &["lsnd"],
            missing: entry.is_none() && palette.current != -1, width, change: Change::None, off,
        };
        let access = PaletteActions {
            open_off: tag.is_none().then_some("The room has no sound tag"),
            clear_off: (palette.current == -1).then_some("The room has no ambience"),
        };
        let (hit, choice) = field.choose_palette(ui, shown, &choices, on.unwrap_or(choices.len()), access);
        let next = match hit {
            Some(TagHit::Open) => {
                if let Some(tag) = tag {
                    cx.actions.push(Action::OpenTagBeside(tag));
                }
                None
            }
            Some(TagHit::Clear) => Some(-1),
            Some(TagHit::Drop(path)) => palette.entries.iter().find(|e| {
                e.tag.and_then(|id| cx.app.tags.tag(id)).is_some_and(|t| t.name == path)
            }).map(|e| e.index),
            _ => choice.map(|n| palette.entries[n].index),
        };
        if off.is_none() && let Some(write) = next.and_then(|index| palette.edit(index)) {
            cx.actions.push(Action::Bsp(BspAction::Property(write)));
        }
    });
}

/// What stands in the pane while the whole level is not open.
fn closed(cx: &mut Cx<'_, '_>) {
    let (ui, room) = (cx.ui, cx.room);
    if !cx.app.session.is_open() {
        let open = Some(("Open a level", "Opens the level picker"));
        if feedback::empty(ui, "geometry-none", Icon::Mesh, "No level is open", "", open, room) {
            crate::ui::states::press_fix(crate::app::panel_state::Fix::OpenSource);
        }
        return;
    }
    #[cfg(feature = "native")]
    let reading = cx.app.reads.opening().then_some(("Opening the level's geometry", None));
    // A page reads the parts of the level before any of them opens.
    #[cfg(not(feature = "native"))]
    let reading = match cx.app.reads.progress() {
        Some((doing, done)) => Some((doing, Some(done))),
        None => (!cx.app.areas.have(&cx.app.session)).then_some(("Looking through the level", None)),
    };
    if let Some((doing, done)) = reading {
        land::say(ui, Level::Info, doing);
        land::progress(ui, done);
        return;
    }
    let groups = cx.app.bsp_groups();
    if groups.iter().any(|g| g.clusters.iter().any(|r| r.local)) {
        land::acts(ui, |w| {
            if Button::new("geometry-open", "Open the level's geometry", "Works on every room of the level together").width(w).show(ui) {
                cx.actions.push(whole(WholeAction::Open { tag: None, instances: false }));
            }
        });
    } else {
        land::say(ui, Level::Info, "This level has no editable rooms. Browse its structure below.");
    }
    if Button::new("geometry-browse", "Level structure", "Shows the rooms, placed pieces and structure tags").icon(Icon::Level).show(ui) {
        cx.show_pane(super::STRUCTURE);
    }
}

/// When editing one mesh Fill also bridges two open loops. Operations
/// across a plane belong to the whole structure.
fn part_key(op: BuildOp) -> Option<ToolKey> {
    Some(match op {
        BuildOp::Pull => ToolKey::Extrude,
        BuildOp::Inset => ToolKey::Inset,
        BuildOp::Bevel => ToolKey::Bevel,
        BuildOp::Cut => ToolKey::LoopCut,
        BuildOp::Divide => ToolKey::Subdivide,
        BuildOp::Fill => ToolKey::Fill,
        BuildOp::Weld => ToolKey::Weld,
        BuildOp::Delete => ToolKey::Delete,
        BuildOp::Bridge | BuildOp::Slice | BuildOp::Mirror | BuildOp::CopyHalf => return None,
    })
}

/// The numbers of the operation in hand, and what keeps it or does it.
fn operation(cx: &mut Cx<'_, '_>, now: &Now, op: BuildOp) {
    let ui = cx.ui;
    let was = cx.app.bsp.build;
    let mut tools = was;
    numbers(ui, op, &mut tools);
    if tools != was {
        cx.actions.push(Action::Bsp(BspAction::BuildTools(tools)));
    }
    let trying = cx.app.desk().whole_trying().map(|t| t.error.clone());
    if let Some(error) = trying {
        if let Some(why) = &error {
            long(ui, Level::Error, why);
        }
        land::action_row(ui, |room, buttons| {
            let half = land::half(room);
            let keep = Button::new("geometry-keep-it", "Keep it", "Leaves the level as it is shown, as one step of Undo");
            if buttons.show(keep.tone(Tone::Primary).key(Bound::Own("Return")).width(half).off(error.as_deref())) {
                cx.actions.push(whole(WholeAction::DragEnd { cancel: false }));
            }
            if buttons.show(Button::new("geometry-put-back", "Put it back", "Leaves the level as it was").key(Bound::Own("Esc")).width(half)) {
                cx.actions.push(whole(WholeAction::DragEnd { cancel: true }));
            }
        });
        return;
    }
    if waits(op) {
        let off = now.off(op);
        land::acts(ui, |room| {
            if Button::new("geometry-do", "Apply", does(op)).width(room).off(off).show(ui) {
                cx.actions.push(whole(WholeAction::Build { op, tools, ray: None }));
            }
        });
    }
}

/// More of the level taken into the selection, or less.
fn selection(cx: &mut Cx<'_, '_>, some: bool, part: Option<Target>) {
    let ui = cx.ui;
    let first = (!some).then_some("Select something first");
    let all = if part.is_some() { "Selects the whole part" } else { "Selects the whole level" };
    let rows = [
        [
            ("geometry-all", "Everything", all, "A", None, ToolKey::All),
            ("geometry-nothing", "Nothing", "Lets the selection go", "Alt+A", first, ToolKey::Deselect),
            ("geometry-invert", "The rest", "Selects what is not selected, and lets go of what is", "Ctrl+I", None, ToolKey::Invert),
        ],
        [
            ("geometry-grow", "More", "Takes what touches the selection too", "Ctrl+=", first, ToolKey::More),
            ("geometry-shrink", "Less", "Lets go of the selection's outer ring", "Ctrl+-", first, ToolKey::Less),
            ("geometry-joined", "Joined", "Takes everything joined to the selection", "L", first, ToolKey::Linked),
        ],
    ];
    for row in rows {
        land::action_row(ui, |room, buttons| {
            let spans = layout::solve(&[Len::REST; 3], room, space::word());
            for ((id, words, does, key, off, select), (_, each)) in row.into_iter().zip(spans) {
                if buttons.show(Button::new(id, words, does).key(Bound::Own(key)).width(each).off(off)) {
                    tools::key(cx, part, select);
                }
            }
        });
    }
    land::acts(ui, |room| {
        let does = "Takes the joined faces that face nearly the same way: the top of a hill from one face of it";
        if Button::new("geometry-facing", "Facing the same way", does).width(room).off(first).show(ui) {
            if part.is_some() {
                cx.actions.push(Action::Bsp(BspAction::SelectCoplanar));
            } else {
                let facing = WholeSelect::Normal { dir: None, angle: 30.0, linked: true };
                cx.actions.push(whole(WholeAction::Select(facing)));
            }
        }
    });
}

/// The edits that draw along what is near.
fn shape(cx: &mut Cx<'_, '_>, some: bool) {
    let ui = cx.ui;
    let tools = cx.app.bsp.whole_tools.clone();
    let off = (!some).then_some("Select something first");
    let falloff = tools.falloff;
    let soft = if tools.soft {
        let shape = geometry_edit::mesh_edit::Falloff::ALL.iter().position(|f| *f == falloff).map_or("", |n| FALLOFFS[n]);
        format!("Reaches {:.1} units: {}", tools.radius, shape.to_lowercase())
    } else {
        "Soft edit is off: only the selection moves".to_owned()
    };
    land::say(ui, Level::Info, &soft);
    let reach = tools.drag_radius();
    let flat = "Lays the selection on one flat plane, facing the way its faces do on the whole";
    let rows = [
        [
            ("geometry-raise", "Raise", "Raises the selection one unit", WholeShape::Raise { distance: 1.0, axis: None, radius: reach, falloff }),
            ("geometry-flatten", "Flatten", flat, WholeShape::Flatten { radius: reach, falloff }),
        ],
        [
            ("geometry-smooth", "Smooth", "Evens out what is bumpy", WholeShape::Smooth { iterations: 3, factor: 0.5, radius: 0.0, falloff }),
            ("geometry-round", "Round off", "Turns the selection's edge into a dome", WholeShape::Smooth { iterations: 8, factor: 0.5, radius: tools.radius, falloff }),
        ],
    ];
    for row in rows {
        land::action_row(ui, |room, buttons| {
            let spans = layout::solve(&[Len::REST; 2], room, space::word());
            for ((id, words, does, shape), (_, each)) in row.into_iter().zip(spans) {
                if buttons.show(Button::new(id, words, does).width(each).off(off)) {
                    cx.actions.push(whole(WholeAction::Shape(shape)));
                }
            }
        });
    }
}

#[cfg(not(feature = "native"))]
fn paint(cx: &mut Cx<'_, '_>) {
    long(cx.ui, Level::Info, crate::app::bsp_whole::NO_PAINT);
}

/// The brush that paints the texture under the pointer.
#[cfg(feature = "native")]
fn paint(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut tools = cx.app.bsp.whole_tools.clone();
    let tip = Tip::new("Paint", "A drag on the level paints the texture under it").note("Every face with that texture shows the paint").key(Bound::Own("P"));
    let was = tools.paint;
    land::property(ui, "geometry-paint", tip, None, |_| {
        button::check(ui, "geometry-paint", &Tip::new("On the texture", tip.does), &mut tools.paint, false, None);
    });
    if tools.paint != was {
        cx.actions.push(Action::Bsp(BspAction::WholeTools(tools)));
    }
    if !was {
        return;
    }
    let brush = &mut cx.app.textures.brush;
    let tip = Tip::new("Brush", "How wide the brush is on the texture");
    land::property(ui, "geometry-paint-size", tip, None, |w| {
        Number::new("geometry-paint-size", tip, w).ends([1.0, 256.0]).step(0.5, 0).unit("pixels").show(ui, &mut brush.size);
    });
    let mut strength = brush.opacity * 100.0;
    let tip = Tip::new("Strength", "How much of what is there the paint covers");
    land::property(ui, "geometry-paint-strength", tip, None, |w| {
        if Number::new("geometry-paint-strength", tip, w).ends([0.0, 100.0]).step(0.5, 0).unit("%").show(ui, &mut strength) {
            brush.opacity = strength / 100.0;
        }
    });
    let [r, g, b, a] = cx.app.textures.fg;
    let mut colour = [r, g, b].map(|v| f32::from(v) / 255.0);
    let tip = Tip::new("Colour", "What the brush paints with");
    land::property(ui, "geometry-paint-colour", tip, None, |w| {
        if field::colour(ui, "geometry-paint-colour", tip, &mut colour, w, Change::None, None) {
            let [r, g, b] = colour.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            cx.app.textures.fg = [r, g, b, a];
        }
    });
    if let Some(tag) = cx.app.bsp.whole.as_ref().and_then(|w| w.last_painted) {
        let name = cx.app.tags.tag(tag).map_or_else(|| format!("{:08x}", tag.0), |t| t.name.clone());
        land::acts(ui, |room| {
            let words = format!("Save {}", short(&name));
            if Button::new("geometry-paint-save", &words, "Puts the painted texture in the open package").width(room).show(ui) {
                cx.actions.push(Action::Bitmap(BitmapAction::SaveToPackage { tag, image: 0, package: None }));
            }
        });
    }
}

/// Whether to include placed pieces and what players walk into.
fn rooms(cx: &mut Cx<'_, '_>, s: &WholeStatus) {
    let ui = cx.ui;
    let mut pieces = s.instances;
    let tip = Tip::new("Placed pieces", "Opens the pieces that stand in several places too. A change shows in every one of them");
    land::property(ui, "geometry-instances", tip, None, |_| {
        button::check(ui, "geometry-instances", &Tip::new("Open them", tip.does), &mut pieces, false, None);
    });
    if pieces != s.instances {
        cx.actions.push(whole(WholeAction::Open { tag: Some(s.tag), instances: pieces }));
    }
    collision_controls(cx, s.tag, s.collision);
}

fn collision_controls(cx: &mut Cx<'_, '_>, tag: TagId, state: CollisionState) {
    let ui = cx.ui;
    let mut keep = cx.app.bsp.keep_collision;
    let tip = Tip::new("Collision", "Players walk into the level as it is shown: collision is made again with every edit");
    if land::property(ui, "geometry-collision", tip, (!keep).then_some("on"), |_| {
        button::check(ui, "geometry-collision", &Tip::new("Keep it in step", tip.does), &mut keep, false, None);
    }) {
        keep = true;
    }
    if keep != cx.app.bsp.keep_collision {
        cx.actions.push(Action::Bsp(BspAction::KeepCollision(keep)));
    }
    let view = cx.app.collision_view();
    let on = CollisionView::ALL.iter().position(|v| *v == view).unwrap_or(0);
    let tip = Tip::new("Shows", "What the picture shows of the level");
    if let Some(n) = land::choice(ui, "geometry-collision-view", tip, &["What is seen", "Both", "What is walked into"], on) {
        cx.actions.push(Action::Bsp(BspAction::CollisionView(CollisionView::ALL[n])));
    }
    if state == CollisionState::Stale {
        stale(cx, tag);
    }
}

/// Collision that is behind the picture, and what puts it right.
fn stale(cx: &mut Cx<'_, '_>, tag: TagId) {
    let ui = cx.ui;
    land::say(ui, Level::Warning, "Players still walk into the level as it was before");
    let target = cx.app.bsp_rebuild_tag();
    let failed = cx.app.bsp_rebuild_error(tag).map(str::to_owned);
    if let Some(why) = target.err().or(failed.as_deref()) {
        long(ui, Level::Error, why);
    }
    land::acts(ui, |room| {
        let words = if failed.is_some() { "Try again" } else { "Make it again" };
        let does = "Makes collision, the openings between rooms and the ways characters walk from the level as it is, in one step of Undo";
        if Button::new("geometry-rebuild", words, does).width(room).off(target.err()).show(ui)
            && let Ok(tag) = target
        {
            cx.actions.push(Action::Bsp(BspAction::RebuildCollision(tag)));
        }
    });
}

fn options_band(ui: &Ui, id: &str, title: &str, open: &mut bool, more: &mut bool) {
    form::band_with(ui, id, title, "", open, size::TOOL, || {
        if Tool::new("#geometry-options", Icon::More, "More tools", "Limits, Save, selection, transforms, ground, pieces, rooms and paint")
            .switch(*more).show(ui)
        {
            *more = !*more;
        }
    });
}

/// The commands belong to the whole band. Their labels can be wider than
/// the value column, especially when Move and Copy share a line.
fn piece_actions(ui: &Ui, buttons: &[Button<'_>]) -> Option<usize> {
    let width = buttons.iter().map(|b| b.natural(ui)).sum::<f32>() + space::WORD * buttons.len().saturating_sub(1) as f32;
    let mut picked = None;
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |row| {
        row.beside(&[Len::REST, Len::Is(width.min(row.width()))], 0.0, |i, side| {
            if i == 1 {
                picked = crate::ui::screens::parts::button_flow(ui, side, buttons, 0.0, size::button());
            }
        });
    }));
    picked
}

/// A piece of the level cut out of it: to stand somewhere else, or on its
/// own with a name to place it by.
fn connected(cx: &mut Cx<'_, '_>, now: &Now, some: bool) {
    let ui = cx.ui;
    let act = |a: SurgeryAction| Action::Bsp(BspAction::Surgery(a));
    let within = &mut cx.app.surgery.connected;
    let tip = Tip::new("Stops at", "How sharp a corner has to be for a piece to end there")
        .note("Open the label menu to ignore corners");
    let id = "geometry-crease";
    let change = if within.angle == Some(60.0) { Change::None } else { Change::Everywhere };
    let hit = form::Property { id, tip, change, was: "60°", ..Default::default() }.show(ui, |w, label| {
        land::maybe(ui, id, tip, w, "No corner", 60.0, &mut within.angle, |n| n.ends([0.0, 180.0]).step(0.5, 0).unit("°"));
        if let Some(_menu) = menu::context(ui, id, label)
            && MenuRow::new("geometry-no-corner", "No corner").does("Ignore corners when selecting connected faces")
                .mark(within.angle.is_none()).show(ui)
        {
            within.angle = None;
        }
    });
    if hit.reset {
        within.angle = Some(60.0);
    }
    let tip = Tip::new("Material", "A piece ends where the material changes");
    check(ui, "geometry-crease-material", tip, "Stop at a change", true, &mut within.material);

    let faces = now.status.as_ref().is_some_and(|s| s.mode == Some(geometry_edit::mesh_edit::SelectMode::Face));
    let off = (!some || !faces).then_some("Select a face of the piece first");
    let rest = Button::new("geometry-rest", "Take the rest of the piece", "Selects everything joined to the selected faces");
    if piece_actions(ui, &[rest.off(off)]).is_some() {
        cx.actions.push(act(SurgeryAction::SelectConnected));
    }
}

pub(super) fn make_placed(cx: &mut Cx<'_, '_>, now: &Now) {
    let does = "Cuts it out as a placed piece, which can stand in many places, and closes the hole";
    let off = if cx.app.surgery.instance.is_some() {
        Some("It is one already")
    } else if !now.status.as_ref().is_some_and(|s| s.selected > 0 && s.mode == Some(geometry_edit::mesh_edit::SelectMode::Face)) {
        Some("Select the faces of a piece first")
    } else if now.rooms.len() > 1 {
        Some("The piece runs over two rooms: select the part of it in one")
    } else {
        None
    };
    if Button::new("geometry-piece-own", "Make a placed piece", does).key(Bound::Focused("Return")).off(off).show(cx.ui) {
        let matrix = move_matrix([0.0; 3], 0.0);
        let snip = SurgeryAction::Snip { to: SnipKind::Instance, matrix, role: None, landmark: false, use_form_pivot: true };
        cx.actions.push(Action::Bsp(BspAction::Surgery(snip)));
    }
}

fn piece(cx: &mut Cx<'_, '_>, now: &Now, some: bool, join: &mut Caps) {
    let ui = cx.ui;
    let act = |a: SurgeryAction| Action::Bsp(BspAction::Surgery(a));
    let picked = cx.app.surgery.instance;
    // A cut works on faces of one room.
    let faces = now.status.as_ref().is_some_and(|s| s.mode == Some(geometry_edit::mesh_edit::SelectMode::Face));
    let off = if !some || !faces {
        Some("Select the faces of a piece first")
    } else if now.rooms.len() > 1 {
        Some("The piece runs over two rooms: select the part of it in one")
    } else {
        None
    };
    let tip = Tip::new("Moved by", "How far from where it is the piece goes").key(Bound::Focused("Return"));
    let by = &mut cx.app.surgery.translate;
    let was = (*by != [0.0; 3]).then_some("0.00, 0.00, 0.00");
    if land::property(ui, "geometry-piece-by", tip, was, |width| {
        Vector { id: "geometry-piece-by", tip, width, speed: 0.05, decimals: 2, unit: "", steers: false, change: Change::None, off: None }.show(ui, by);
    }) {
        *by = [0.0; 3];
    }
    let tip = Tip::new("Turned by", "How far the piece turns about the pivot").key(Bound::Focused("Return"));
    land::number(ui, "geometry-piece-turn", tip, 0.0, &mut cx.app.surgery.rotate, |n| n.ends([-180.0, 180.0]).step(0.5, 0).unit("\u{b0}"));
    let has_foot = picked.and_then(|(d, _)| cx.app.modeling.session.snipped().get(d)).map_or(now.has_foot, |piece| !piece.caps.is_empty());
    let off = off.filter(|_| picked.is_none());
    let id = "geometry-pivot";
    let tip = Tip::new("Pivot", "The point the piece turns around").key(Bound::Focused("Return"));
    let names = CutPivot::ALL.map(CutPivot::name);
    let pivot = &mut cx.app.surgery.pivot;
    let on = usize::from(*pivot == CutPivot::Piece || !has_foot);
    land::property(ui, id, tip, None, |width| {
        if let Some(n) = Combo::new(id, tip, names[on], width)
            .off((!has_foot).then(|| off.unwrap_or("This piece was joined to nothing, so it has no foot and turns around its middle"))).choose(ui, &names, on)
        {
            *pivot = CutPivot::ALL[n];
        }
    });
    let matrix = move_matrix(cx.app.surgery.translate, cx.app.surgery.rotate);
    let copy_does = if picked.is_some() {
        "Puts a linked copy there. It shares the picked piece until saved"
    } else {
        "Leaves it where it is and puts another there"
    };
    if let Some(action) = piece_actions(ui, &[
        Button::new("geometry-piece-move", "Move the piece", "Cuts it out, closes the hole and puts it there").key(Bound::Focused("Return")).off(off),
        Button::new("geometry-piece-copy", "Copy the piece", copy_does).key(Bound::Focused("Return")).off(off),
    ]) {
        let copy = action == 1;
        cx.actions.push(act(match picked {
            Some((definition, placement)) => SurgeryAction::Place { definition, placement, matrix, copy, use_form_pivot: true },
            None => SurgeryAction::Snip { to: SnipKind::Structure { copy }, matrix, role: None, landmark: false, use_form_pivot: true },
        }));
    }
    if !cx.app.bsp.build.piece {
        land::acts(ui, |_| make_placed(cx, now));
    }
    let placed = cx.app.modeling.session.placed_pieces();
    if placed > 0 {
        long(ui, Level::Info, "Saving makes placed pieces part of the room they were cut from. Undo takes them out again");
        land::acts(ui, |room| {
            let does = "Joins every placed piece to the level where it stands, as Save does";
            if Button::new("geometry-piece-set", "Set them into the level", does).width(room).show(ui) {
                cx.actions.push(act(SurgeryAction::Settle));
            }
        });
    }
    if placed > 0 && cx.app.surgery.last(&cx.app.modeling.session).is_none() {
        land::acts(ui, |room| {
            let why = "Saving puts each copy into its room. The game cannot load new shared copies yet";
            Button::new("geometry-shared", "Shared copies", why).off(Some(why)).width(room).show(ui);
        });
    }
    let snipped: Vec<(usize, usize, usize)> = cx.app.modeling.session.snipped().iter().enumerate()
        .flat_map(|(d, s)| (0..s.placements.len()).map(move |p| (d, p, s.mesh.face_count())))
        .collect();
    for (d, p, faces) in snipped {
        let id = format!("geometry-placed-{d}-{p}");
        let words = if p == 0 { format!("Placed piece {}", d + 1) } else { format!("Placed piece {}, copy {p}", d + 1) };
        let note = count(faces, "face", "faces");
        let on = picked == Some((d, p));
        let row = Row::new(&id, &words).icon(Icon::Crate).list().note(&note).does("Move and Copy work on it while it is picked").selected(on, cx.focused);
        if row.show(ui).clicked {
            cx.actions.push(act(SurgeryAction::PickInstance((!on).then_some((d, p)))));
        }
    }
    if placed > 0 {
        join.show(cx, picked);
    }
}

type Cap = (usize, usize);

#[derive(Default)]
struct Caps {
    fixed: Option<Cap>,
    moving: Option<Cap>,
    checked: Option<(u64, Cap, Cap, Result<Option<bool>, &'static str>)>,
}

impl Caps {
    fn show(&mut self, cx: &mut Cx<'_, '_>, picked: Option<Cap>) {
        let ui = cx.ui;
        let session = &cx.app.modeling.session;
        let pieces = session.snipped();
        let Some((d, _)) = picked else { return };
        let Some(piece) = pieces.get(d) else { return };
        if let Some(passed) = piece.crossing {
            let message = if passed { "Seam samples clear" } else { "No clear crossing in the seam samples" };
            long(ui, Level::Info, &format!("{message}. Actor clearance is untested."));
        }
        let mut caps = Vec::new();
        for (i, p) in pieces.iter().enumerate() {
            if p.structure == piece.structure && p.placements.len() == 1 {
                caps.extend((0..p.caps.len()).map(|n| (i, n)));
            }
        }
        let fixed: Vec<_> = caps.iter().copied().filter(|c| c.0 == d).collect();
        let moving: Vec<_> = caps.iter().copied().filter(|c| c.0 != d).collect();
        let choose = |id, title, list: &[Cap], choice: &mut Option<Cap>| {
            if !choice.is_some_and(|c| list.contains(&c)) { *choice = list.first().copied(); }
            if list.is_empty() { return; }
            let names: Vec<_> = list.iter().map(|(i, n)| format!("Piece {}, cap {}", i + 1, n + 1)).collect();
            let labels: Vec<_> = names.iter().map(String::as_str).collect();
            let on = list.iter().position(|c| Some(*c) == *choice).unwrap_or(0);
            let tip = Tip::new(title, "Only caps made by a cut can be joined. Each piece must have one placement");
            land::property(ui, id, tip, None, |width| {
                if let Some(n) = Combo::new(id, tip, labels[on], width).choose(ui, &labels, on) {
                    *choice = Some(list[n]);
                }
            });
        };
        choose("geometry-cap-here", "Keep here", &fixed, &mut self.fixed);
        choose("geometry-cap-there", "Bring here", &moving, &mut self.moving);
        let pair = self.fixed.zip(self.moving);
        let off = if let Some((a, b)) = pair {
            let rev = session.rev();
            if !matches!(self.checked, Some((r, x, y, _)) if (r,x,y) == (rev,a,b)) {
                let check = session.check_join(a, b).map_err(|why| match why {
                    geometry_edit::Error::Refused { reason, .. } if reason.contains("overlap") => "The two pieces would overlap",
                    geometry_edit::Error::Refused { reason, .. } if reason.contains("flat") => "Both caps must be flat",
                    geometry_edit::Error::Refused { reason, .. } if reason.contains("collision") => "Collision cannot be rebuilt at this join",
                    _ => "The two rims must face one another and match corner for corner",
                });
                self.checked = Some((rev, a, b, check));
            }
            self.checked.and_then(|(_, _, _, result)| result.err())
        } else {
            Some("Choose two capped pieces in this structure with one placement each")
        };
        land::acts(ui, |room| {
            let tip = "Bring the second piece to the first, remove both caps and weld the matching rims";
            if Button::new("geometry-join-caps", "Join caps", tip).off(off).width(room).show(ui)
                && let Some((first, second)) = pair
            {
                cx.actions.push(Action::Bsp(BspAction::Surgery(SurgeryAction::Join { first, second })));
            }
        });
    }
}

/// The checks use the drawing's column widths, shrinking together in a
/// smaller dock. The action takes any extra space.
fn check_columns(width: f32) -> [Column<'static>; 4] {
    let [check, result, at] = [176.0, 198.0, 244.0].map(|w| Len::Part { share: w / 880.0, least: 0.0, most: w });
    let spans = layout::solve(&[check, result, at, Len::REST], width, 0.0);
    [0, 1, 2, 3].map(|n| Column {
        title: ["Check", "Result", "Where", "Action"][n], width: spans[n].1, right: false,
    })
}

/// Keep the row's camera action separate from the link at its end.
fn cut_link(ui: &Ui, row: Row<'_>, link: Button<'_>) -> (bool, bool) {
    let link = link.tone(Tone::Link);
    let mut hit = (false, false);
    let width = ui.content_region_avail()[0];
    let cells = [Len::REST, Len::Is(link.natural(ui)), Len::Is(space::EDGE)];
    layout::across(ui, [width, size::MESSAGE_ROW], &cells, 0.0, |n, cell| match n {
        0 => hit.0 = row.pitch(cell.height()).show_width(ui, cell.width()).clicked,
        1 => {
            cell.stick(Stick::Centre, [cell.width(), size::button()]).draw(ui, |area| {
                hit.1 = link.width(area.width()).show(ui);
            });
        }
        _ => {}
    });
    hit
}

/// A check frames what it refers to. The original and the landing can be
/// far apart, and the room is what will actually be written.
fn cut_checks(cx: &mut Cx<'_, '_>, now: &Now, s: &WholeStatus, form: &mut Form, table: bool) {
    let ui = cx.ui;
    let session = &cx.app.modeling.session;
    let Some(cut) = cx.app.surgery.last(session).filter(|cut| cut.room.tag == s.tag) else { return };
    let room = cut.room;
    let name = format!("Room {}", room.index);
    let faces = count(cut.faces.len(), "face", "faces");
    let opening = if cut.copy { "Original kept" } else if !cut.opening { "No opening" } else { "Closed" };
    let settled = cut.placed.is_some() && session.placed_pieces() == 0;
    let cap = if settled { "Set into the room" } else if cut.foot.is_empty() { "Closed piece" } else if cut.reason.is_some() { "Capped" } else { "Joined" };
    let reason = cut.reason.filter(|_| !settled);
    let light = count(s.lightmap_stale, "face", "faces");
    let package = cx.app.session.package_dir().is_none();
    let save = cx.app.session.package_dir().map(str::to_owned)
        .unwrap_or_else(|| cx.app.package_name(&cx.app.write_target_name()));
    let mut go = None;
    let mut show_package = false;
    let mut open_light = false;
    let collision_level = match s.collision {
        CollisionState::Stale => Level::Warning,
        CollisionState::Pending => Level::Info,
        _ => Level::Done,
    };
    let collision = match s.collision {
        CollisionState::File => "Original",
        CollisionState::InStep { .. } => "Rebuilt",
        CollisionState::Pending => "Pending",
        CollisionState::Stale => "Behind",
    };
    let join_level = if reason.is_some() { Level::Warning } else { Level::Done };
    let light_level = if cx.app.session.is_custom() && s.lightmap_stale > 0 { Level::Warning } else { Level::Info };
    let light_state = if s.lightmap_stale == 0 { "No changed faces" } else if cx.app.session.is_custom() { "Needs baking" } else { "Retail" };
    let bake = light_level == Level::Warning;
    if table {
        let columns = check_columns(ui.content_region_avail()[0]);
        if let Some(by) = row::table_head(ui, "geometry-cut-head", &columns, form.sorted) {
            row::sort_by(&mut form.sorted, by);
        }
        let mut rows = [
            ("cut", Level::Done, ["Cut", opening, &name, "Show cut"], cut.origin),
            ("collision", collision_level, ["Collision", collision, &name, "Show collision"], cut.at),
            ("join", join_level, ["Join", if reason.is_some() { "Cap kept" } else { cap }, reason.unwrap_or(&name), "Show rim"], cut.at),
            ("light", light_level, ["Light", light_state, &light, if bake { "Open Light" } else { "Show piece" }], cut.at),
            ("save", Level::Info, ["Save", "Part of the room", &save, if package { "Show in package" } else { "Show room" }], cut.at),
        ];
        if let Some((column, ascending)) = form.sorted {
            rows.sort_by(|a, b| {
                let order = a.2[column].cmp(b.2[column]);
                if ascending { order } else { order.reverse() }
            });
        }
        for (id, level, cells, point) in rows {
            let id_row = format!("geometry-result-{id}");
            if row::TableRow::Dense.show_with(ui, &id_row, Some(level.icon()), &columns, &cells, false, cx.focused, None).clicked {
                go = Some((point, id == "save"));
                show_package = id == "save" && package;
                open_light = id == "light" && bake;
            }
        }
    } else {
        row::Rows::default().within(ui, || {
            form::band(ui, "geometry-follows", "What follows", "", &mut form.follows_open);
            if form.follows_open {
                let materials = now.cut_materials.map(|n| count(n, "material", "materials")).unwrap_or_default();
                for (id, level, title, note, at, tip) in [
                    ("geometry-cut-faces", Level::Done, faces.as_str(), materials.as_str(), cut.at, "Frame the moved faces"),
                    ("geometry-check-collision", collision_level, "Collision", collision, cut.at, "Frame the moved surface"),
                    ("geometry-opening", Level::Done, "Old opening", opening, cut.origin, "Frame the original cut"),
                    ("geometry-check-cap", Level::Done, "Foot", cap, cut.at, "Frame the foot, shown in amber"),
                ] {
                    if Row::new(id, title).icon(level.icon()).pitch(size::MESSAGE_ROW).note(note).does(tip).show(ui).clicked {
                        go = Some((at, false));
                    }
                }
                let light = Row::new("geometry-check-light", if bake { "Light needs baking" } else { "Light" })
                    .icon(light_level.icon()).does("Frame the changed piece. The count covers the structure");
                let frame = if bake {
                    let link = Button::new("geometry-open-light", "Open Light", "Opens the level's lighting tools");
                    let (frame, open) = cut_link(ui, light.change(Change::Level), link);
                    open_light = open;
                    frame
                } else {
                    light.note(light_state).pitch(size::MESSAGE_ROW).show(ui).clicked
                };
                if frame { go = Some((cut.at, false)); }
            }
        });
    }
    let join = !table && (!cut.caps.is_empty() || reason.is_some());
    if join {
        row::Rows::default().within(ui, || {
            form::band(ui, "geometry-join", "Join to the ground", "", &mut form.join_open);
            if let Some(reason) = reason.filter(|_| form.join_open) {
                long(ui, Level::Warning, reason);
                let does = "Frame the foot, shown in amber";
                let row = Row::new("geometry-rim", "Closed, with no weld").icon(Icon::Info).does(does);
                let (frame, show) = cut_link(ui, row, Button::new("geometry-show-rim", "Show rim", does));
                if frame || show {
                    go = Some((cut.at, false));
                }
            }
        });
    }
    let mut no_fit = false;
    if join && form.join_open && let Some(&cap) = cut.caps.first()
        && let Some(mesh) = session.mesh(room).filter(|m| m.is_face(cap))
    {
        let tip = "Frame the nearest face that fits this centred foot. The piece stays where it is";
        if piece_actions(ui, &[Button::new("geometry-flat-face", "Find a flat face", tip).icon(Icon::Target)]).is_some() {
            go = mesh.flat_landing(cap, &cut.faces).map(|p| (p, false));
            no_fit = go.is_none();
        }
    }
    if !table {
        row::Rows::default().within(ui, || {
            let verb = if cx.app.session.is_geometry_dirty() || session.placed_pieces() > 0 { "Saves in" } else { "Saved in" };
            form::band(ui, "geometry-saved", &format!("{verb} {name}"), "", &mut form.save_open);
            if form.save_open {
                if Row::new("geometry-check-room", "Room faces").icon(Icon::Save).pitch(size::MESSAGE_ROW)
                    .note(&save).does("Frame the room that takes the piece on save").show(ui).clicked
                {
                    go = Some((cut.at, true));
                }
                let linked = cut.placed.and_then(|(d, p)| {
                    let copies = session.snipped().get(d)?.placements.len();
                    (copies > 1).then_some((d, p, copies))
                });
                if let Some((definition, placement, copies)) = linked {
                    let note = format!("{copies} linked");
                    if Row::new("geometry-shared", "Shared copies").icon(Icon::Link).pitch(size::MESSAGE_ROW)
                        .note(&note).does("Picks the next linked placement. Save puts each copy into its room").show(ui).clicked
                    {
                        let on = cx.app.surgery.instance.filter(|&(d, _)| d == definition).map_or(placement, |(_, p)| p);
                        cx.actions.push(Action::Bsp(BspAction::Surgery(SurgeryAction::PickInstance(Some((definition, (on + 1) % copies))))));
                    }
                } else {
                    let why = "Saving puts each copy into its room. The game cannot load new shared copies yet";
                    Row::new("geometry-shared", "Shared copies").icon(Icon::Lock).pitch(size::MESSAGE_ROW)
                        .note("Unavailable").does(why).off(Some(why)).show(ui);
                }
            }
        });
        if cx.app.bsp.build.piece {
            options_band(ui, "geometry-room-limits", "Room limits", &mut form.limits_open, &mut form.open[MORE]);
        } else {
            form::band(ui, "geometry-room-limits", "Room limits", "", &mut form.limits_open);
        }
        if form.limits_open {
            if let Some(fill) = now.cut_cost {
                let tip = Tip::new("Corners", "Includes the placements that Save sets into this room");
                capacity(ui, "geometry-room-corners", tip, fill);
            } else {
                long(ui, Level::Info, "Check the placement before saving");
            }
        }
    }
    if no_fit { cx.app.info("No single flat face in this room fits the foot"); }
    if let Some((at, whole)) = go {
        if whole {
            cx.app.frame_area(room);
        } else {
            let camera = cx.app.session.camera_mut();
            camera.exact = None;
            camera.target = at;
            camera.distance = camera.distance.clamp(1.0, 8.0);
        }
    }
    if show_package {
        cx.app.open_working_package();
    }
    if open_light && let Err(why) = cx.app.take_world_tool(crate::app::world_tool::WorldTool::Light) {
        cx.app.error(why);
    }
}

#[cfg(test)]
#[test]
fn checks_keep_the_action_column_visible_as_the_dock_shrinks() {
    let widths = |width| check_columns(width).map(|column| column.width);
    assert_eq!(widths(880.0), [176.0, 198.0, 244.0, 262.0]);
    assert_eq!(widths(440.0), [88.0, 99.0, 122.0, 131.0]);
    assert_eq!(widths(980.0), [176.0, 198.0, 244.0, 362.0]);
}

pub(super) fn limit_rows(health: &geometry_edit::Health) -> [(&'static str, &'static str, &'static str, geometry_edit::Fill); 3] {
    [
        ("geometry-limit-faces", "Faces", "Collision faces for this BSP", health.faces),
        ("geometry-limit-rooms", "Rooms", "Rooms in this BSP", health.rooms),
        ("geometry-limit-openings", "Openings", "Openings between rooms in this BSP", health.openings),
    ]
}

/// How much of what the game holds is used, why it would refuse the level,
/// where the edits have got to, and Save.
fn checks(cx: &mut Cx<'_, '_>, now: &Now, s: &WholeStatus) {
    let ui = cx.ui;
    if let Some(health) = &now.health {
        for (id, name, what, fill) in limit_rows(health) {
            capacity(ui, id, Tip::new(name, what), fill);
        }
        if health.room.over() {
            land::say(ui, Level::Error, &format!("{} of {} corners in one room", thousands(health.room.used), thousands(health.room.most)));
        }
        for (target, why) in &health.refused {
            let what = if target.kind == TargetKind::Cluster { "Room" } else { "Placed piece" };
            long(ui, Level::Error, &format!("{what} {}: {why}", target.index));
        }
    }
    // Only a level of the user's own is baked again: a disc map keeps the
    // light it shipped with.
    #[cfg(feature = "native")]
    if s.lightmap_stale > 0 && cx.app.light_bake_custom_map().is_some() {
        land::acts(ui, |room| {
            if Button::new("geometry-bake", "Go to Bake", "Brings the tool that bakes the level's light").width(room).show(ui) {
                if let Err(why) = cx.app.show_lightmaps() {
                    cx.app.error(why);
                }
            }
        });
    }
    crate::ui::Studio::geometry_receipt(cx, None);
    if let Some(package) = cx.app.laid_geometry() {
        let package = crate::app::patch_store::package_label(package);
        long(ui, Level::Info, &format!("The level is shown with the geometry saved in {package}"));
        land::acts(ui, |room| {
            let does = format!("Opens the level again as the disc has it. What is saved stays in {package}");
            if Button::new("geometry-bare", "Open the disc's own shape", &does).width(room).show(ui) {
                cx.actions.push(Action::OpenOwnShape);
            }
        });
    }
    save_row(cx, now.save_off.as_deref());
}

/// Save, and why it is `off`.
fn save_row(cx: &mut Cx<'_, '_>, off: Option<&str>) {
    let ui = cx.ui;
    if let Some(why) = off.filter(|why| *why != NOTHING_TO_SAVE) {
        long(ui, Level::Error, &format!("It cannot be saved: {why}"));
    }
    let to = cx.app.write_target_name();
    land::acts(ui, |room| {
        let does = format!("Saves the level's shape to {to}");
        let save = Button::new("geometry-save", "Save the geometry", &does).tone(Tone::Primary);
        if save.width(room).off(off).show(ui) {
            cx.actions.push(Action::Bsp(BspAction::Save { package: None }));
        }
    });
}
