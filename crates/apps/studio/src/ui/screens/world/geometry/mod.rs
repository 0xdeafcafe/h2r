//! Geometry: the level's own surface as one mesh, picked and built on
//! (docs/apps/studio/bsp-editing.md, "The Geometry tool"). What a command
//! does is `app::bsp_whole`'s and `app::bsp_build`'s; the pointer and the
//! keys are `viewport::bsp_whole`'s; the pane is [`form`]'s.

mod form;
mod looks;

use std::sync::Arc;

use geometry_edit::mesh_edit::{MeshOp, SelectMode};
use geometry_edit::{CollisionState, Health, Target, TargetKind};

use super::hand::Hand;
use crate::app::bsp_build::{BuildOp, BuildTools};
use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::{SelectTool, WholeAction, WholeStatus, WholeTools};
use crate::app::mesh_tool::ToolKey;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::ui::kit::words::thousands;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, tabs};
use crate::ui::modeling::tools;
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};
use crate::viewport::GizmoOp;

/// The pane's id.
const PANE: &str = "geometry";
const CUT_CHECKS: &str = "geometry-cut-checks";
const WRAP: &str = "geometry-wrap";
const STRUCTURE: &str = "geometry-structure";

fn focused(app: &App) -> Option<Target> {
    if app.bsp.whole.is_some() {
        return None;
    }
    crate::viewport::mesh_tool::mesh_target(&app.modeling)
        .filter(|t| matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef))
}

/// What a click takes, in the order of the bar and of the keys 1 to 4.
const PICKS: [(&str, &str); 4] = [
    ("Points", "A click picks a point"),
    ("Edges", "A click picks an edge"),
    ("Faces", "A click picks a face"),
    ("Pieces", "A click picks everything joined to the face under it"),
];
const PIECE: usize = 3;

const MODES: [SelectMode; 3] = [SelectMode::Vert, SelectMode::Edge, SelectMode::Face];

const DRAGS: [(SelectTool, &str, Icon, &str, &str, &str); 3] = [
    (SelectTool::Box, "geometry-box", Icon::Marquee, "Box", "A drag selects what is in a box", "Shift+B"),
    (SelectTool::Lasso, "geometry-lasso", Icon::Lasso, "Lasso", "A drag draws round what it selects", ""),
    (SelectTool::Paint, "geometry-brush", Icon::Paint, "Paint selection", "A drag selects what it goes over", "C"),
];

const HANDLES: [(GizmoOp, &str, Icon, &str, &str, &str); 3] = [
    (GizmoOp::Translate, "geometry-move", Icon::Move, "Move", "Shows arrows on what is selected", "G"),
    (GizmoOp::Rotate, "geometry-turn", Icon::Rotate, "Turn", "Shows rings on what is selected", "R"),
    (GizmoOp::Scale, "geometry-size", Icon::Scale, "Size", "Shows handles that make what is selected larger or smaller", "S"),
];

/// The names of `Falloff::ALL`.
const FALLOFFS: [&str; 4] = ["Round", "Cone", "Dome", "Straight sides"];

pub(super) fn whole(a: WholeAction) -> Action {
    Action::Bsp(BspAction::Whole(a))
}

/// What is known of the level this frame, worked out once for the bar, the
/// pane, the chip and the status bar.
#[derive(Default)]
struct Now {
    status: Option<WholeStatus>,
    health: Option<Arc<Health>>,
    /// The session's revision a frame ago.
    seen: Option<u64>,
    /// The open BSP, instance scope, mesh revision and write permission.
    rev: Option<(map::TagId, bool, u64, bool, bool)>,
    /// Why each operation cannot be done, in `BuildOp::ALL`'s order.
    off: [Option<String>; 12],
    /// The rooms that hold a selection.
    rooms: Vec<u32>,
    /// Each material the level's faces use, and how many do, the most first.
    materials: Vec<(u16, usize)>,
    /// The material every selected face has, when they share one.
    material: Option<u16>,
    /// The one collision material the selected render faces meet.
    collision_material: Option<u16>,
    /// Selecting all corners or edges of a face also selects that face.
    has_faces: bool,
    /// Why the level cannot be saved.
    save_off: Option<String>,
    cut_cost: Option<geometry_edit::Fill>,
    cut_materials: Option<usize>,
    has_foot: bool,
}

#[derive(Default)]
pub(super) struct Geometry {
    now: Now,
    form: form::Form,
    transform: Option<String>,
    displayed_cut: Option<u64>,
    checking_part: bool,
}

impl Now {
    fn read(&mut self, app: &mut App) {
        let Some(status) = app.whole_status() else {
            *self = Self::default();
            return;
        };
        let scope = (status.tag, status.instances);
        if self.status.as_ref().is_some_and(|s| (s.tag, s.instances) != scope) {
            *self = Self::default();
        }
        self.status = Some(status);
        let rev = app.modeling.session.rev();
        // While something is moved or tried the numbers beside it stand
        // still. Whether it opens the level is said when it stops for a
        // frame, before it is kept.
        let moving = app.desk().whole_trying().is_some() || app.bsp.whole.as_ref().is_some_and(|w| w.drag == Some(rev));
        if !moving || self.seen == Some(rev) {
            self.health = app.whole_health();
        }
        self.seen = Some(rev);
        let key = (scope.0, scope.1, rev, app.modeling.allow_unverified, app.bsp.build.piece);
        if self.rev == Some(key) || (moving && self.rev.is_some()) {
            return;
        }
        self.rev = Some(key);
        let desk = app.desk();
        let edge = desk.whole_cut_edge(None);
        self.off = BuildOp::ALL.map(|op| desk.whole_build_off(op, edge));
        self.rooms = desk.whole_rooms_selected();
        let meshes = desk.whole_meshes();
        self.has_faces = meshes.iter().any(|(_, mesh)| mesh.selection().faces().next().is_some());
        self.has_foot = match self.rooms.as_slice() {
            [room] if self.has_faces && app.bsp.build.piece => meshes.iter()
                .find(|(t, _)| t.kind == TargetKind::Cluster && t.index == *room)
                .and_then(|(_, mesh)| mesh.snip_rim().ok())
                .is_some_and(|(foot, _)| !foot.is_empty()),
            _ => false,
        };
        self.material = app.whole_selected_material();
        self.collision_material = app.modeling.session.selected_collision_material(scope.0);
        self.materials = app.whole_material_faces().into_iter().collect();
        self.materials.sort_by_key(|(index, faces)| (std::cmp::Reverse(*faces), *index));
        self.save_off = app.bsp_save_refusal();
        let session = &app.modeling.session;
        let cut = app.surgery.last(session);
        self.cut_cost = cut.and_then(|cut| session.saved_room_corners(cut.room));
        // A placed piece has its own mesh. Its old room face IDs no
        // longer identify it, and the selection may have moved on.
        self.cut_materials = cut.and_then(|cut| {
            use std::collections::HashSet;
            if let Some((definition, _)) = cut.placed {
                let mesh = &session.snipped().get(definition)?.mesh;
                return Some(mesh.face_ids().map(|f| mesh.face_material(f)).collect::<HashSet<_>>().len());
            }
            let mesh = session.mesh(cut.room)?;
            let mut materials = HashSet::new();
            for &f in &cut.faces {
                if !mesh.is_face(f) {
                    return None;
                }
                materials.insert(mesh.face_material(f));
            }
            Some(materials.len())
        });
    }

    /// Why `op` cannot be done.
    fn off(&self, op: BuildOp) -> Option<&str> {
        BuildOp::ALL.iter().position(|o| *o == op).and_then(|n| self.off[n].as_deref())
    }
}

const fn key(keys: &'static str) -> Bound {
    if keys.is_empty() { Bound::Focused("Return") } else { Bound::Own(keys) }
}

/// `1 face`, `14,622 faces`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

/// What is selected, in words.
fn selected(s: &WholeStatus) -> String {
    let (one, many) = match s.mode {
        Some(SelectMode::Vert) => ("point", "points"),
        Some(SelectMode::Edge) => ("edge", "edges"),
        _ => ("face", "faces"),
    };
    count(s.selected, one, many)
}

/// Where collision stands beside what is drawn.
const fn collision(state: CollisionState) -> &'static str {
    match state {
        CollisionState::File | CollisionState::InStep { .. } => "Collision in step",
        CollisionState::Pending => "Collision follows",
        CollisionState::Stale => "Collision is behind",
    }
}

/// Whether the level is closed all round.
fn sealed(health: &Health) -> String {
    match health.seal.open.len() + health.seal.non_manifold.len() {
        0 => "Closed".to_owned(),
        n => count(n, "open edge", "open edges"),
    }
}

/// What the next press would do.
fn hint(app: &App) -> String {
    if focused(app).is_some() {
        return "Pick a point, edge or face. G moves it, R turns it, S sizes it. Tab closes this part.".into();
    }
    if app.bsp.whole.is_none() {
        return String::new();
    }
    if let Some(trying) = app.desk().whole_trying() {
        if let Some(why) = &trying.error {
            return format!("{why}. Esc puts it back.");
        }
        if trying.op == BuildOp::Pull {
            return "E pulls out, I insets, B rounds, K cuts. X, Y and Z keep to one axis. Return keeps it, Esc puts it back.".into();
        }
        let axes = if trying.op.has_plane() { "X, Y, Z keep it to one axis." } else { "Move the pointer or type a number." };
        return format!("{axes} Return keeps it. Esc puts it back.");
    }
    let tools = &app.bsp.whole_tools;
    if tools.paint {
        return "Drag on the level to paint its texture. P goes back to selecting.".into();
    }
    let click = if app.bsp.build.piece { "Click a piece of the level" } else { "Click the level" };
    match tools.select {
        SelectTool::Box => format!("{click}, or drag a box. Hold Shift to add, Ctrl to take away."),
        SelectTool::Lasso => format!("{click}, or drag round it. Hold Shift to add, Ctrl to take away."),
        SelectTool::Paint => "Drag over the level to select it. Hold Shift to add, Ctrl to take away.".into(),
    }
}

impl Geometry {
    fn picks(&self, cx: &mut Cx<'_, '_>) {
        if let Some(t) = focused(cx.app) {
            let mode = cx.app.modeling.session.mesh(t).map(|m| m.selection().mode());
            let on = MODES.iter().position(|m| Some(*m) == mode).unwrap_or(2);
            if let Some(n) = bar::centred(cx.ui, size::field(), || tabs::switch(cx.ui, "geometry-pick", &PICKS[..3], on)) {
                tools::key(cx, Some(t), [ToolKey::Vert, ToolKey::Edge, ToolKey::Face][n]);
            }
            return;
        }
        let build = cx.app.bsp.build;
        let mode = self.now.status.as_ref().and_then(|s| s.mode).unwrap_or(SelectMode::Face);
        let on = if build.piece { PIECE } else { MODES.iter().position(|m| *m == mode).unwrap_or(2) };
        if let Some(n) = bar::centred(cx.ui, size::field(), || tabs::switch(cx.ui, "geometry-pick", &PICKS, on)) {
            cx.actions.push(Action::Bsp(BspAction::BuildTools(BuildTools { piece: n == PIECE, ..build })));
            let mode = MODES.get(n).copied().unwrap_or(SelectMode::Face);
            cx.actions.push(whole(WholeAction::Op { ops: vec![MeshOp::Mode { mode }], merge: None }));
        }
    }

    fn soft(cx: &mut Cx<'_, '_>, tools: &mut WholeTools) {
        use geometry_edit::mesh_edit::Falloff;
        let ui = cx.ui;
        let does = "A move also draws along what is near, less the further it is";
        if Tool::new("geometry-soft", Icon::Smooth, "Soft edit", does).key(Bound::Own("O")).switch(tools.soft).show(ui) {
            tools.soft = !tools.soft;
        }
        if !tools.soft {
            return;
        }
        bar::next(ui);
        let tip = Tip::new("Reach", "How far a soft edit reaches. During a move, use the wheel or Page Up and Page Down")
            .key(Bound::Focused("Up / Down"));
        let reach = Number::new("geometry-reach", tip, size::DIAL_ENTRY).ends([0.05, 500.0]).step(0.05, 1).unit("units");
        bar::centred(ui, size::FIELD, || reach.show(ui, &mut tools.radius));
        bar::next(ui);
        let on = Falloff::ALL.iter().position(|f| *f == tools.falloff).unwrap_or(0);
        let tip = Tip::new("Falloff", "How quickly a soft edit weakens with distance").key(Bound::Focused("Up / Down"));
        if let Some(n) = Combo::new("geometry-falloff", tip, FALLOFFS[on], size::COMBO_MIN).bar().choose(ui, &FALLOFFS, on) {
            tools.falloff = Falloff::ALL[n];
        }
    }
}

impl Hand for Geometry {
    fn tool(&self) -> WorldTool {
        WorldTool::Geometry
    }

    fn icon(&self) -> Icon {
        Icon::Mesh
    }

    fn name(&self) -> &'static str {
        "Geometry"
    }

    fn does(&self) -> &'static str {
        "Reshapes the level's own surface, and what players walk into with it"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let part = focused(cx.app);
        if self.now.status.is_none() && part.is_none() {
            return;
        }
        let ui = cx.ui;
        // Submit every group. bar::tools measures even the items it
        // leaves out, then offers them under the overflow arrow.
        self.picks(cx);
        bar::gap(ui);
        let pieces = part.is_none() && cx.app.bsp.build.piece;
        if !pieces {
            self.form.tools(cx, &self.now, part);
        }
        let was = cx.app.bsp.whole_tools.clone();
        let mut tools = was.clone();
        let drag = |index: usize, tools: &mut WholeTools| {
            let (tool, id, icon, name, does, keys) = DRAGS[index];
            let on = if part.is_some() {
                (tools.select == SelectTool::Lasso) == (tool == SelectTool::Lasso)
            } else {
                tools.select == tool && !tools.paint
            };
            if Tool::new(id, icon, name, does).key(key(keys)).on(on).show(ui) {
                (tools.select, tools.paint) = (tool, false);
            }
        };
        let handle = |index: usize, op: &mut GizmoOp| {
            let (handle, id, icon, name, does, keys) = HANDLES[index];
            if Tool::new(id, icon, name, does).key(key(keys)).on(*op == handle).show(ui) {
                *op = handle;
            }
        };
        if !pieces { bar::gap(ui); }
        if part.is_none_or(|t| t.kind == TargetKind::Cluster) {
            if !pieces {
                drag(0, &mut tools);
                bar::next(ui);
            }
            drag(1, &mut tools);
            if part.is_none() {
                bar::next(ui);
                drag(2, &mut tools);
            }
            bar::gap(ui);
        }
        handle(0, &mut cx.studio.viewport.op);
        bar::next(ui);
        handle(1, &mut cx.studio.viewport.op);
        if pieces {
            bar::gap(ui);
            form::make_placed(cx, &self.now);
            bar::gap(ui);
            // Box and Size go into overflow before the piece command.
            drag(0, &mut tools);
        }
        bar::next(ui);
        handle(2, &mut cx.studio.viewport.op);
        bar::gap(ui);
        if pieces {
            self.form.tools(cx, &self.now, part);
            bar::gap(ui);
        }
        if part.is_none() {
            Self::soft(cx, &mut tools);
        }
        if tools != was {
            cx.actions.push(Action::Bsp(BspAction::WholeTools(tools)));
        }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![
            Pane::new(PANE, "Geometry", Icon::Mesh, Place::Right).size(size::RIGHT.0),
            Pane::new(STRUCTURE, "Level structure", Icon::Level, Place::Left),
            Pane::new(WRAP, "Wrap", Icon::Picture, Place::Foot).size(2.0 * size::SCREEN_STRIP[0]),
        ];
        if focused(app).is_some() || (app.bsp.build.piece && app.surgery.last(&app.modeling.session)
            .is_some_and(|cut| self.now.status.as_ref().is_some_and(|s| s.tag == cut.room.tag)))
        {
            panes.push(Pane::new(CUT_CHECKS, "Checks", Icon::Done, Place::Foot).size(size::CHECKS_PANE));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            CUT_CHECKS => self.form.table(cx, &self.now),
            STRUCTURE => super::land::inspector(cx.ui, "##level-structure", cx.room, || crate::ui::Studio::geometry_structure(cx)),
            WRAP => {
                let part = focused(cx.app);
                let mut wrap = std::mem::take(&mut cx.studio.modeling.uv);
                wrap.draw(cx, part);
                cx.studio.modeling.uv = wrap;
            }
            _ => self.form.show(cx, &self.now),
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let Some(s) = &self.now.status else {
            // One room or piece that a call opened on its own.
            let picked = focused(app).or(app.areas.selected)?;
            let kind = app.desk().geometry_kind(picked);
            return Some((app.areas.chip(picked)?, kind.label().to_owned()));
        };
        if app.bsp.build.piece && s.trying.is_none() && self.transform.is_none()
            && app.surgery.last(&app.modeling.session).is_some_and(|cut| cut.room.tag == s.tag)
            && app.modeling.session.placed_pieces() == 0 && !app.session.is_geometry_dirty()
            && self.now.health.as_ref().is_some_and(|h| h.is_well())
        {
            return Some(("Saved as room faces".into(), String::new()));
        }
        let mut facts = Vec::new();
        if let Some(health) = &self.now.health {
            facts.push(sealed(health));
        }
        facts.push(collision(s.collision).to_owned());
        // A disc map keeps the light it shipped with.
        #[cfg(feature = "native")]
        if s.lightmap_stale > 0 && app.light_bake_custom_map().is_some() {
            facts.push(format!("{} new light", count(s.lightmap_stale, "face needs", "faces need")));
        }
        let name = (s.selected > 0).then(|| selected(s)).unwrap_or_default();
        Some((name, facts.join("   ")))
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        if self.now.health.as_ref().is_some_and(|h| !h.is_well()) {
            let does = "Shows why the game would not take the level as it is";
            cells.push(Cell { id: "geometry-checks", words: "The game would refuse this".into(), does, acts: true });
        }
        if let Some(s) = &self.now.status
            && app.bsp.build.piece && s.trying.is_none() && self.transform.is_none()
            && let Some(cut) = app.surgery.last(&app.modeling.session).filter(|cut| cut.room.tag == s.tag)
        {
            cells.push(Cell { id: "geometry-piece-count", words: count(cut.faces.len(), "face", "faces"), does: "Faces in the last cut", acts: false });
            let words = if s.keep_collision && matches!(s.collision, CollisionState::InStep { .. }) {
                "Collision follows"
            } else {
                collision(s.collision)
            };
            cells.push(Cell { id: "geometry-piece-collision", words: words.into(), does: "What players walk into", acts: false });
            if !app.session.is_geometry_dirty() && app.modeling.session.placed_pieces() == 0
                && !app.bsp.whole_tools.paint && app.bsp.whole_tools.select == SelectTool::Box
            {
                let mut hint = format!("Saved in Room {}.", cut.room.index);
                if cut.reason.is_some() && cut.placed.is_none() {
                    hint.push_str(" The foot stays closed until it fits on one face.");
                }
                return Status { hint, cells };
            }
        }
        Status { hint: self.transform.clone().unwrap_or_else(|| hint(app)), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "geometry-checks" {
            self.form.to_checks();
            cx.show_pane(PANE);
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.studio.viewport.op = GizmoOp::Translate;
        // A first visit leaves the full stage clear. A sheet previously
        // opened or moved keeps its dock, just like the other World panes.
        let layout = cx.app.frame.panes.edit("world");
        if !layout.front.values().any(|id| id == WRAP) && !layout.moved.contains_key(WRAP) {
            layout.shut.insert(WRAP.into());
        }
        cx.show_pane(STRUCTURE);
        // Whoever turned the World to its geometry without opening it (the
        // old toolbar, `area.mode`) gets the whole level. An area a call
        // opened on its own stays as it is.
        if cx.app.bsp.whole.is_none() && cx.app.modeling.session.active.is_none() && !cx.app.reads.opening() {
            cx.actions.push(whole(WholeAction::Open { tag: None, instances: false }));
        }
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.op = GizmoOp::Translate;
        cx.studio.modeling.cancel(cx.app);
        self.transform = None;
        self.now = Now::default();
        self.checking_part = false;
        self.form.forget(cx.gpu);
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let part = focused(cx.app);
        crate::ui::Studio::part_transform(cx, part);
        self.transform = cx.studio.modeling.hint();
        self.now.read(cx.app);
        let cut = cx.app.surgery.last(&cx.app.modeling.session)
            .filter(|cut| cx.app.bsp.build.piece && self.now.status.as_ref().is_some_and(|s| s.tag == cut.room.tag))
            .map(|cut| cut.step);
        if (part.is_some() && !self.checking_part) || (cut.is_some() && self.displayed_cut != cut) {
            cx.show_pane(CUT_CHECKS);
        }
        self.checking_part = part.is_some();
        self.displayed_cut = cut;
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod stage_tests {
    use super::*;
    use dear_imgui_rs::Key;
    use crate::app::bsp_areas::AreaAction;
    use crate::app::modeling::ModelAction;
    use crate::app::shell_tests::Temp;
    use crate::headless::ONE_CONTEXT;
    use crate::script::{Button, Step};
    use crate::ui::screens::world::tests::window;

    #[test]
    fn a_focused_room_uses_the_stage_and_wrap_and_keeps_its_undo() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = Temp::new("geometry-part-wrap");
        let file = t.0.join("textured.map");
        std::fs::write(&file, scenario_edit::fixture::fixture_with_textured_level()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(file));
        let target = app.bsp_groups()[0].clusters[0].target;
        app.reads_for_call(false, |app| app.perform(Action::Area(AreaAction::Edit(target)), false)).unwrap();
        let mut h = window(&mut app, WorldTool::Geometry);
        let mut click = |app: &mut App, id: &str| {
            h.step(app, &Step::Click(id.into(), Button::Left)).unwrap_or_else(|why| panic!("{id}: {why}"));
            h.step(app, &Step::Wait(3)).unwrap();
        };
        click(&mut app, "tools-world>###geometry-pick-2");
        assert_eq!(app.modeling.session.mesh(target).unwrap().selection().mode(), SelectMode::Face);
        click(&mut app, "###geometry-select");
        click(&mut app, "###geometry-all");
        let pins = |app: &App| {
            let m = app.modeling.session.mesh(target).unwrap();
            m.loop_ids().filter(|&l| m.uv_pinned(l)).count()
        };
        assert_eq!(pins(&app), 0);
        click(&mut app, "pane-world-geometry>##geometry-wrap");
        click(&mut app, "##uv-pin");
        assert!(pins(&app) > 0);
        assert!(h.scene.find("##uv-unpin").is_ok());
        assert!(h.scene.find("##uv-layout").is_err());
        app.perform(Action::Model(ModelAction::Undo), false).unwrap();
        assert_eq!(pins(&app), 0);
        assert_eq!(focused(&app), Some(target));

        // Take the keys back from Wrap. A typed move must not run X as Delete
        // or 2 as edge mode. Escape discards the preview, Return keeps one step.
        h.step(&mut app, &Step::Hover("tools-world>###geometry-pick-2".into())).unwrap();
        h.step(&mut app, &Step::Wait(3)).unwrap();
        let centre = |app: &App| crate::app::mesh_tool::selection_centre(app.modeling.session.mesh(target).unwrap()).unwrap();
        let [x, y, z] = centre(&app);
        for finish in [Key::Escape, Key::Enter] {
            for key in [Key::G, Key::X, Key::Key2] {
                h.step(&mut app, &Step::Key(key, 1)).unwrap();
            }
            assert_eq!(centre(&app), [x + 2.0, y, z]);
            h.step(&mut app, &Step::Key(finish, 1)).unwrap();
            if finish == Key::Enter {
                assert_eq!(centre(&app), [x + 2.0, y, z]);
                app.perform(Action::Model(ModelAction::Undo), false).unwrap();
            }
            assert_eq!(centre(&app), [x, y, z]);
            assert_eq!(focused(&app), Some(target));
        }
    }
}
