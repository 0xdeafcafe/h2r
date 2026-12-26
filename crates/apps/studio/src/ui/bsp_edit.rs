//! The Geometry tool's strip (docs/apps/studio/bsp-editing.md): above the
//! Modeling tools of the open area, one row of icons (done editing; Undo,
//! Redo, Save; Keep collision in step, Select coplanar; the collision
//! view), then badges only for what stands out: collision behind the
//! edit, faces that need a rebake with a link to the Environment tool's
//! Bake, and why a save is refused. Every control is a `BspAction`,
//! `ModelAction` or `UndoDoc` the agent API also sends.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{MeshOp, SelectMode};
use geometry_edit::{CollisionState, SnipKind, Target, move_matrix};

use crate::app::bsp_edit::{BspAction, BspStatus};
use crate::app::bsp_whole::{SelectTool, WholeAction, WholeSelect, WholeShape, WholeTools};
use crate::app::mesh_tool::ToolKey;
use geometry_edit::mesh_edit::Falloff;
use crate::app::bsp_surgery::SurgeryAction;
use crate::app::geometry_kind::{CollisionView, GeometryKind};
use crate::app::level_tab::LevelTab;
use crate::app::modeling::ModelAction;
use crate::app::{Action, App, Doc};
use crate::theme;
use crate::theme::tool_glyph::ToolGlyph;

use super::controls::{self, Mark, ToolItem};

/// The collision line: where the level collision stands against the
/// render surface.
pub fn collision_line(collision: CollisionState) -> String {
    match collision {
        CollisionState::File => "Collision: as the file holds it".to_owned(),
        CollisionState::InStep { removed, added } => {
            format!("Collision: rebuilt with the edit ({removed} surfaces out, {added} in)")
        }
        CollisionState::Pending => "Collision: rebuilt when the drag ends".to_owned(),
        CollisionState::Stale => STALE_COLLISION.to_owned(),
    }
}

const STALE_COLLISION: &str = "Collision is stale. Players still collide with the old surface.";

/// Use one warning and retry path for a single cluster and the whole BSP.
fn collision_retry(ui: &Ui, app: &App, tag: map::TagId, actions: &mut Vec<Action>) {
    let target = app.bsp_rebuild_tag();
    let failure = app.bsp_rebuild_error(tag);
    let label = if failure.is_some() { "Retry rebuild" } else { "Rebuild now" };
    theme::section_gap(ui);
    controls::mark_badge(ui, Mark::Font(theme::icon::ALERT_TRIANGLE), "Stale collision", theme::WARN);
    ui.set_item_tooltip(collision_line(CollisionState::Stale));
    let width = theme::action_width(ui, label, theme::ButtonKind::Secondary);
    controls::same_line_with_room(ui, width + ui.clone_style().item_spacing()[0]);
    if controls::action_off(ui, label, "bsp-rebuild-collision", target.err())
        && let Ok(tag) = target
    {
        actions.push(Action::Bsp(BspAction::RebuildCollision(tag)));
    }
    if let Err(why) = target {
        ui.text_wrapped(why);
    } else {
        ui.set_item_tooltip("Rebuild collision, portals and pathfinding from all edited clusters in one undo step");
        if let Some(reason) = failure {
            ui.text_wrapped(reason);
        }
    }
}

/// The rebake note, when faces need one.
pub fn rebake_line(s: &BspStatus) -> Option<String> {
    (s.lightmap_stale > 0).then(|| {
        let faces = if s.lightmap_stale == 1 { "face" } else { "faces" };
        format!("Needs rebake: {} {faces} lit by the old surface", s.lightmap_stale)
    })
}

/// The geometry kind of what is picked, as its badge, and the collision
/// view beside it.
fn kind_row(ui: &Ui, app: &App, kind: GeometryKind, actions: &mut Vec<Action>) {
    controls::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
    ui.set_item_tooltip(kind.about());
    ui.same_line();
    collision_view(ui, app, actions);
}

/// The collision view as an icon switch: the render mesh alone,
/// collision over it, or collision alone.
fn collision_view(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let view = app.collision_view();
    let at = CollisionView::ALL.iter().position(|v| *v == view).unwrap_or(0);
    let items: Vec<(Mark, &str)> = CollisionView::ALL.iter().map(|v| (v.mark(), v.tip())).collect();
    if let Some(i) = controls::icon_segmented(ui, "bsp-collision-view", &items, at) {
        actions.push(Action::Bsp(BspAction::CollisionView(CollisionView::ALL[i])));
    }
}

/// An area picked but not in edit mode: the verb that opens it.
pub fn closed(ui: &Ui, app: &App, t: Target, local: bool, actions: &mut Vec<Action>) {
    kind_row(ui, app, app.desk().geometry_kind(t), actions);
    if controls::primary_action_off(ui, "Edit geometry", "bsp-edit-open", None) {
        actions.push(Action::Bsp(BspAction::Open(t)));
    }
    if controls::primary_action_off(ui, "Edit whole BSP", "bsp-edit-whole", None) {
        actions.push(Action::Bsp(BspAction::Whole(WholeAction::Open { tag: Some(t.tag), instances: false })));
    }
    ui.set_item_tooltip("Every cluster as one mesh: select, reshape and retexture across them");
    ui.text_disabled("Or click the level in the World.");
    if !local {
        ui.text_disabled("In a shared cache: shown, not saved.");
    }
}

/// Why Select coplanar is off for the open area.
fn coplanar_off(s: &BspStatus) -> Option<&'static str> {
    (s.mode != SelectMode::Face || s.selected == 0).then_some("Select a face first")
}

/// The strip's Save tooltip: where the save goes, in one line.
fn save_tip(to: &str) -> String {
    controls::tooltip(&format!("Save to {to}"))
}

/// The open area's strip, above its Modeling tools: leave edit mode;
/// Undo, Redo and Save; Keep collision in step and Select coplanar; and
/// the collision view. Under it, only what stands out: collision behind
/// the edit, faces that need a rebake, a refused save. The select mode,
/// the geometry's kind and every mesh tool are the Modeling panel's
/// (`ui::modeling::tools::panel`), drawn once, below.
pub fn rows(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(s) = app.bsp_status() else {
        return;
    };
    let t = s.target;
    let (can_undo, can_redo) = app.doc_can(Doc::Map);
    let refusal = s.save_refusal.clone();
    let keep = app.bsp.keep_collision;
    let leave = [ToolItem::new(Mark::Font(theme::icon::CHECK), "bsp-leave", controls::tip_with_key("Done editing", Some("Tab")))];
    let history = [
        ToolItem::new(Mark::Font(theme::icon::UNDO), "bsp-undo", "Undo").off((!can_undo).then_some("Nothing to undo")),
        ToolItem::new(Mark::Font(theme::icon::REDO), "bsp-redo", "Redo").off((!can_redo).then_some("Nothing to redo")),
        ToolItem::new(Mark::Font(theme::icon::SAVE), "bsp-save", save_tip(&app.write_target_name())).off(refusal.as_deref()),
    ];
    let surface = [
        ToolItem::new(Mark::Drawn(ToolGlyph::InStep), "bsp-keep-collision", "Keep collision in step: rebuild it with every edit").on(keep),
        ToolItem::new(Mark::Drawn(ToolGlyph::Coplanar), "bsp-coplanar", "Select coplanar: grow the faces to their plane").off(coplanar_off(&s)),
    ];
    match controls::icon_toolbar(ui, &[leave.as_slice(), history.as_slice(), surface.as_slice()]) {
        Some((0, _)) => actions.push(Action::Model(ModelAction::Close(t))),
        Some((1, 0)) => actions.push(Action::UndoDoc(Doc::Map)),
        Some((1, 1)) => actions.push(Action::RedoDoc(Doc::Map)),
        Some((1, _)) => actions.push(Action::Bsp(BspAction::Save { package: None })),
        Some((_, 0)) => actions.push(Action::Bsp(BspAction::KeepCollision(!keep))),
        Some(_) => actions.push(Action::Bsp(BspAction::SelectCoplanar)),
        None => {}
    }
    controls::strip_rule(ui);
    collision_view(ui, app, actions);

    if s.collision == CollisionState::Stale {
        collision_retry(ui, app, t.tag, actions);
    }
    surgery_rows(ui, app, &s, actions);

    // Only a custom map rebakes (`app::light_bake::gate`): a disc map's
    // shipped lighting is kept, so it offers no rebake.
    if let Some(line) = rebake_line(&s).filter(|_| app.light_bake_custom_map().is_some()) {
        controls::mark_badge(ui, Mark::Drawn(ToolGlyph::Sun), "Needs rebake", theme::WARN);
        ui.set_item_tooltip(&line);
        ui.same_line();
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::ZAP), "bsp-open-bake", "Bake in Environment")) {
            open_light_lens(app);
        }
    }
    if let Some(why) = &refusal
        && why != crate::app::bsp_edit::NOTHING_TO_SAVE
    {
        ui.text_wrapped(format!("Save refused: {why}"));
    }
}

/// BSP surgery's rows (docs/apps/studio/bsp-surgery.md): the Sealed
/// read-out with Show open edges, Select connected with where it stops,
/// Snip to instance and Snip in structure, the move and turn fields with
/// Move and Copy (on the picked instance, else the selected piece), and the
/// snipped instances to pick from.
fn surgery_rows(ui: &Ui, app: &mut App, s: &BspStatus, actions: &mut Vec<Action>) {
    let act = |a: SurgeryAction| Action::Bsp(BspAction::Surgery(a));
    theme::group_header(ui, "Surgery");
    if let Some(seal) = app.modeling.seal_status() {
        let colour = (!seal.seal.is_sealed()).then_some(theme::WARN);
        controls::readout(ui, &seal.line(), colour);
        ui.same_line();
        let mut show = app.surgery.show_open_edges;
        if controls::toggle(ui, "Show open edges", "bsp-show-open-edges", &mut show) {
            actions.push(act(SurgeryAction::ShowOpenEdges(show)));
        }
        if let Some(refused) = &seal.refused {
            controls::readout(
                ui,
                &format!(
                    "Refused: it would open {} and make {} non-manifold edges (drawn in red)",
                    refused.open.len(),
                    refused.non_manifold.len()
                ),
                Some(theme::ERROR),
            );
        }
    }

    const DRAGS: [SelectTool; 2] = [SelectTool::Box, SelectTool::Lasso];
    let mut drag = DRAGS.iter().position(|x| *x == app.surgery.drag).unwrap_or(0);
    if theme::segmented(ui, "bsp-surgery-drag", &DRAGS.map(SelectTool::name), &mut drag) {
        actions.push(act(SurgeryAction::Drag(DRAGS[drag])));
    }
    ui.set_item_tooltip("What a left-drag in the World draws round the piece; Ctrl adds to the selection");

    let no_face = (s.mode != SelectMode::Face || s.selected == 0).then_some("Select a face of the piece first");
    if controls::action_off(ui, "Select connected", "bsp-connected", no_face) {
        actions.push(act(SurgeryAction::SelectConnected));
    }
    ui.same_line();
    let c = &mut app.surgery.connected;
    let mut stop = c.angle.is_some();
    if theme::checkbox(ui, "Stop at##bsp-connected-stop", &mut stop) {
        c.angle = stop.then_some(60.0);
    }
    if let Some(angle) = c.angle.as_mut() {
        ui.same_line();
        theme::number_f32(ui, "##bsp-connected-angle", angle, 56.0, 1.0, 0);
        *angle = angle.clamp(0.0, 180.0);
        ui.same_line();
        ui.text_disabled("degrees");
    }
    ui.same_line();
    theme::checkbox(ui, "Stop at material##bsp-connected-material", &mut c.material);

    let no_piece = (s.selected == 0 || s.mode != SelectMode::Face).then_some("Select the piece's faces first");
    if controls::action_off(ui, "Snip to instance", "bsp-snip-instance", no_piece) {
        actions.push(act(SurgeryAction::Snip { to: SnipKind::Instance, matrix: identity(), role: None, landmark: false }));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Make the piece instanced geometry where it stands and cap the hole");
    }
    ui.same_line();
    let matrix = move_matrix(app.surgery.translate, app.surgery.rotate);
    if controls::action_off(ui, "Snip in structure", "bsp-snip-structure", no_piece) {
        actions.push(act(SurgeryAction::Snip { to: SnipKind::Structure { copy: false }, matrix, role: None, landmark: false }));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Move the piece by the fields below within the structure, capping its foot and the hole");
    }

    theme::number_row_f32(ui, "##bsp-surgery-move", &mut app.surgery.translate, 180.0, 0.05, 2, true);
    ui.same_line();
    ui.text_disabled("Move");
    theme::number_f32(ui, "##bsp-surgery-turn", &mut app.surgery.rotate, 56.0, 1.0, 0);
    ui.same_line();
    ui.text_disabled("Rotate (degrees)");
    let target = app.surgery.instance;
    let off = match target {
        Some(_) => None,
        None => no_piece,
    };
    for (label, id, copy) in [("Move", "bsp-surgery-move-go", false), ("Copy", "bsp-surgery-copy", true)] {
        if controls::action_off(ui, label, id, off) {
            actions.push(act(match target {
                Some((definition, placement)) => SurgeryAction::Place { definition, placement, matrix, copy },
                None => SurgeryAction::Snip { to: SnipKind::Structure { copy }, matrix, role: None, landmark: false },
            }));
        }
        ui.same_line();
    }
    ui.text_disabled(match target {
        Some((d, p)) => format!("instance {d}, placement {p}"),
        None => "the selected piece (Alt-drag the gizmo copies it)".to_owned(),
    });

    let snipped: Vec<(usize, usize)> = app
        .modeling
        .session
        .snipped()
        .iter()
        .enumerate()
        .flat_map(|(d, s)| (0..s.placements.len()).map(move |p| (d, p)))
        .collect();
    for (d, p) in snipped {
        let picked = target == Some((d, p));
        if crate::ui::controls::option_row(ui, format!("Instance {d} · placement {p}##bsp-instance-{d}-{p}"), picked) {
            actions.push(act(SurgeryAction::PickInstance((!picked).then_some((d, p)))));
        }
    }
}

fn identity() -> [[f32; 4]; 3] {
    move_matrix([0.0; 3], 0.0)
}

/// The Map home's Environment tool, where Bake is.
pub(super) fn open_light_lens(app: &mut App) {
    app.choose_level_tab(LevelTab::Environment);
}

/// The whole BSP's strip (docs/apps/studio/bsp-editing.md, "The whole
/// BSP"): done; Undo, Redo, Save; Keep collision in step; the selection
/// commands; the modeling ops; the shaping edits. Under it the tools'
/// settings: the drag's selection tool, proportional editing with its
/// radius and falloff, the material of the selected faces (a picker of
/// the BSP's shaders) and the paint brush. Every control is a
/// `WholeAction` the agent API (`bsp.whole.*`) also sends, or the tools'
/// settings (`BspAction::WholeTools`).
pub fn whole_rows(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(s) = app.whole_status() else {
        return;
    };
    let (can_undo, can_redo) = app.doc_can(Doc::Map);
    let refusal = app.bsp_save_refusal();
    let keep = app.bsp.keep_collision;
    let none = s.selected == 0;
    let whole = |a: WholeAction| Action::Bsp(BspAction::Whole(a));
    let pick = none.then_some("Select something first");
    let leave = [ToolItem::new(Mark::Font(theme::icon::CHECK), "whole-leave", controls::tip_with_key("Done editing the whole BSP", Some("Tab")))];
    let history = [
        ToolItem::new(Mark::Font(theme::icon::UNDO), "whole-undo", "Undo").off((!can_undo).then_some("Nothing to undo")),
        ToolItem::new(Mark::Font(theme::icon::REDO), "whole-redo", "Redo").off((!can_redo).then_some("Nothing to redo")),
        ToolItem::new(Mark::Font(theme::icon::SAVE), "whole-save", save_tip(&app.write_target_name())).off(refusal.as_deref()),
        ToolItem::new(Mark::Drawn(ToolGlyph::InStep), "whole-keep", "Keep collision in step: rebuild it with every edit").on(keep),
    ];
    let select = [
        ToolItem::new(Mark::Drawn(ToolGlyph::SelectAll), "whole-all", controls::tip_with_key("Select all", Some("A"))),
        ToolItem::new(Mark::Drawn(ToolGlyph::SelectNone), "whole-none", controls::tip_with_key("Select none", Some("Alt+A"))),
        ToolItem::new(Mark::Drawn(ToolGlyph::Grow), "whole-grow", controls::tip_with_key("Grow the selection one ring, over cluster seams", Some("Ctrl+="))).off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Shrink), "whole-shrink", controls::tip_with_key("Shrink the selection one ring", Some("Ctrl+-"))).off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Linked), "whole-linked", controls::tip_with_key("Select linked: everything joined to it", Some("L"))).off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Normals), "whole-facing", "Select the joined faces that face the way the selection does (within 30 degrees): the top of a hill from one face").off(pick),
    ];
    let model = [
        ToolItem::new(Mark::Drawn(ToolGlyph::Extrude), "whole-extrude", controls::tip_with_key("Extrude, then move it", Some("E"))).off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Inset), "whole-inset", controls::tip_with_key("Inset", Some("I"))).off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Bevel), "whole-bevel", controls::tip_with_key("Bevel", Some("Ctrl+B"))).off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::LoopCut), "whole-loopcut", controls::tip_with_key("Loop cut through the lowest selected edge (the key cuts through the edge under the pointer)", Some("Ctrl+R"))).off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Subdivide), "whole-subdivide", "Subdivide the selected edges").off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Merge), "whole-merge", controls::tip_with_key("Merge at the selection's centre", Some("M"))).off(pick),
    ];
    let tools = app.bsp.whole_tools.clone();
    let soft = tools.drag_radius();
    let shape = [
        ToolItem::new(Mark::Font(theme::icon::MOUNTAIN), "whole-raise", "Raise the selection one unit, the ground round it following by the falloff (drag it with G for any height)").off(pick),
        ToolItem::new(Mark::Font(theme::icon::SPARKLES), "whole-smooth", "Smooth the selection").off(pick),
        ToolItem::new(Mark::Drawn(ToolGlyph::Bevel), "whole-round", "Round off: the selection's edge bevelled into a dome").off(pick),
    ];
    let groups = [leave.as_slice(), history.as_slice(), select.as_slice(), model.as_slice(), shape.as_slice()];
    let key = |key: ToolKey| whole(WholeAction::Key { key, ray: None });
    match controls::icon_toolbar(ui, &groups) {
        Some((0, _)) => actions.push(whole(WholeAction::Close)),
        Some((1, 0)) => actions.push(Action::UndoDoc(Doc::Map)),
        Some((1, 1)) => actions.push(Action::RedoDoc(Doc::Map)),
        Some((1, 2)) => actions.push(Action::Bsp(BspAction::Save { package: None })),
        Some((1, _)) => actions.push(Action::Bsp(BspAction::KeepCollision(!keep))),
        Some((2, 0)) => actions.push(whole(WholeAction::Select(WholeSelect::All))),
        Some((2, 1)) => actions.push(whole(WholeAction::Select(WholeSelect::None))),
        Some((2, 2)) => actions.push(whole(WholeAction::Select(WholeSelect::Grow))),
        Some((2, 3)) => actions.push(whole(WholeAction::Select(WholeSelect::Shrink))),
        Some((2, 4)) => actions.push(whole(WholeAction::Select(WholeSelect::Linked))),
        Some((2, _)) => actions.push(whole(WholeAction::Select(WholeSelect::Normal { dir: None, angle: 30.0, linked: true }))),
        Some((3, 0)) => actions.push(key(ToolKey::Extrude)),
        Some((3, 1)) => actions.push(key(ToolKey::Inset)),
        Some((3, 2)) => actions.push(key(ToolKey::Bevel)),
        Some((3, 3)) => actions.push(key(ToolKey::LoopCut)),
        Some((3, 4)) => actions.push(key(ToolKey::Subdivide)),
        Some((3, _)) => actions.push(key(ToolKey::Merge)),
        Some((4, 0)) => actions.push(whole(WholeAction::Shape(WholeShape::Raise { distance: 1.0, axis: None, radius: soft, falloff: tools.falloff }))),
        Some((4, 1)) => actions.push(whole(WholeAction::Shape(WholeShape::Smooth { iterations: 3, factor: 0.5, radius: 0.0, falloff: tools.falloff }))),
        Some(_) => actions.push(whole(WholeAction::Shape(WholeShape::Smooth { iterations: 8, factor: 0.5, radius: tools.radius, falloff: tools.falloff }))),
        None => {}
    }
    ui.text_disabled(format!(
        "{} \u{b7} {} clusters \u{b7} {} faces \u{b7} {} selected",
        s.label, s.clusters, s.faces, s.selected
    ));
    if let Some(state) = app.geometry_in_game() {
        super::modeling::in_game_line(ui, &state);
    }
    if s.collision == CollisionState::Stale {
        collision_retry(ui, app, s.tag, actions);
    }
    whole_tools(ui, &mut app.bsp.whole_tools.clone(), actions);
    material_row(ui, app, actions);
    paint_row(ui, app, actions);
    if s.lightmap_stale > 0 && app.light_bake_custom_map().is_some() {
        controls::mark_badge(ui, Mark::Drawn(ToolGlyph::Sun), "Needs rebake", theme::WARN);
        ui.set_item_tooltip(format!("{} faces lit by the old surface: bake them in the Environment tool", s.lightmap_stale));
        ui.same_line();
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::ZAP), "whole-open-bake", "Bake in Environment")) {
            open_light_lens(app);
        }
    }
    if let Some(why) = refusal.filter(|_| s.edited > 0) {
        ui.text_wrapped(format!("Save refused: {why}"));
    }
}

/// The drag's selection tool, proportional editing and its falloff.
/// A change is sent as `BspAction::WholeTools`.
fn whole_tools(ui: &Ui, t: &mut WholeTools, actions: &mut Vec<Action>) {
    let before = t.clone();
    theme::section_gap(ui);
    let names: Vec<&str> = SelectTool::ALL.iter().map(|x| x.name()).collect();
    let mut at = SelectTool::ALL.iter().position(|x| *x == t.select).unwrap_or(0);
    if !t.paint && theme::segmented(ui, "whole-select-tool", &names, &mut at) {
        t.select = SelectTool::ALL[at];
    }
    ui.set_item_tooltip("Left-drag selects with a box (B), lasso or paint circle (C); Shift adds, Ctrl takes away");
    let width = ui.content_region_avail()[0].min(200.0);
    if t.select == SelectTool::Paint && !t.paint {
        let bar = theme::ValueBar { label: "Circle", lo: 0.1, hi: 20.0f32.max(t.select_radius), decimals: 1, unit: "wu" };
        controls::value_bar(ui, "whole-select-radius", &mut t.select_radius, width, bar);
    }
    controls::toggle(ui, "Proportional editing", "whole-soft", &mut t.soft);
    ui.set_item_tooltip("O: a drag (G, R, S, gizmo) also moves nearby ground, less the further it is");
    if t.soft {
        let bar = theme::ValueBar { label: "Radius", lo: 0.05, hi: 50.0f32.max(t.radius), decimals: 2, unit: "wu" };
        controls::value_bar(ui, "whole-radius", &mut t.radius, width, bar);
        ui.set_item_tooltip("The wheel changes it while a drag runs; the circle round the selection shows it");
        let tiles: Vec<controls::Thumb> = Falloff::ALL
            .iter()
            .map(|f| controls::Thumb::new(format!("whole-falloff-{}", f.name()), f.name().to_string(), format!("Falloff: {}", f.name())))
            .collect();
        let now = Falloff::ALL.iter().position(|f| *f == t.falloff);
        let picked = controls::thumbnail_grid(ui, &tiles, now, [44.0, 28.0], |dl, i, a, c| {
            dl.add_rect(a, c, theme::WELL).filled(true).build();
            let points: Vec<[f32; 2]> = (0..=16)
                .map(|k| {
                    let x = k as f32 / 16.0;
                    [a[0] + 4.0 + (c[0] - a[0] - 8.0) * x, c[1] - 4.0 - (c[1] - a[1] - 8.0) * super::modeling::falloff_curve(Falloff::ALL[i], x)]
                })
                .collect();
            dl.add_polyline(points, theme::DIM).thickness(1.5).build();
        });
        if let Some(i) = picked {
            t.falloff = Falloff::ALL[i];
        }
    }
    controls::toggle(ui, "Paint the texture", "whole-paint", &mut t.paint);
    ui.set_item_tooltip("P: left-drag paints the base map under the pointer with the Textures brush");
    if *t != before {
        actions.push(Action::Bsp(BspAction::WholeTools(t.clone())));
    }
}

/// The selected faces' material, a picker of the BSP's shaders with a
/// search: picking one retextures the selection (one undo step).
fn material_row(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let any = app.whole_status().is_some_and(|s| s.selected > 0);
    let Some(w) = app.bsp.whole.as_ref() else {
        return;
    };
    theme::section_gap(ui);
    if w.materials.is_empty() {
        controls::readout(ui, "Retexture: this BSP's material list does not read", None);
        return;
    }
    let selected = app.whole_selected_material();
    let short = |name: &str| name.rsplit('\\').next().unwrap_or(name).to_owned();
    let preview = match (any, selected.and_then(|k| w.materials.get(usize::from(k)))) {
        (false, _) => "Select faces to retexture".to_owned(),
        (true, Some(m)) => short(&m.name),
        (true, None) => "Mixed materials".to_owned(),
    };
    let faces = app.whole_material_faces();
    let materials = w.materials.clone();
    let mut search = app.bsp.whole_search.clone();
    let mut picked = None;
    if let Some(_c) = theme::combo(ui, "##whole-material", &preview, ui.content_region_avail()[0].min(240.0)) {
        if theme::search(ui, "whole-material-search", "Search shaders", &mut search, 220.0) {
            app.bsp.whole_search = search.clone();
        }
        let needle = search.to_lowercase();
        for m in materials.iter().filter(|m| needle.is_empty() || m.name.to_lowercase().contains(&needle)) {
            let label = format!("{}  ({} faces)##whole-mat-{}", short(&m.name), faces.get(&m.index).copied().unwrap_or(0), m.index);
            if crate::ui::controls::option_row(ui, &label, selected == Some(m.index)) {
                picked = Some(m.index);
            }
            if ui.is_item_hovered() {
                ui.tooltip_text(&m.name);
            }
        }
    }
    ui.set_item_tooltip("The shader of the selected faces: pick one of the BSP's to retexture them");
    if let Some(k) = picked.filter(|_| any) {
        actions.push(Action::Bsp(BspAction::Whole(WholeAction::Op { ops: vec![MeshOp::SetMaterial { material: k }], merge: None })));
    }
}

/// The paint brush while Paint the texture is on: the Textures tool's
/// size, opacity and colour, and the bitmap painted last with Save into
/// the edit target's package.
fn paint_row(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if !app.bsp.whole_tools.paint {
        return;
    }
    let width = ui.content_region_avail()[0].min(200.0);
    let bar = theme::ValueBar { label: "Size", lo: 1.0, hi: 256.0f32.max(app.textures.brush.size), decimals: 0, unit: "px" };
    controls::value_bar(ui, "whole-paint-size", &mut app.textures.brush.size, width, bar);
    let bar = theme::ValueBar { label: "Opacity", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
    controls::value_bar(ui, "whole-paint-opacity", &mut app.textures.brush.opacity, width, bar);
    let mut c = app.textures.fg.map(|x| f32::from(x) / 255.0);
    if ui.color_edit4("Colour##whole-paint", &mut c) {
        app.textures.fg = c.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    let last = app.bsp.whole.as_ref().and_then(|w| w.last_painted);
    if let Some(tag) = last {
        let name = app.tags.tag(tag).map_or_else(|| format!("{:08x}", tag.0), |t| t.name.clone());
        ui.text_disabled(format!("Painting {}", name.rsplit('\\').next().unwrap_or(&name)));
        ui.set_item_tooltip("Every face whose shader uses this bitmap shows the paint");
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::SAVE), "whole-paint-save", "Save the painted texture into the edit target's package")) {
            actions.push(Action::Bitmap(crate::app::textures::BitmapAction::SaveToPackage { tag, image: 0, package: None }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::TargetKind;

    fn status(collision: CollisionState, keep: bool, stale: usize) -> BspStatus {
        BspStatus {
            target: Target::new(TargetKind::Cluster, map::TagId(4), 0),
            label: "Cluster 0".into(),
            local: true,
            mode: SelectMode::Face,
            selected: 1,
            verts: 4,
            faces: 2,
            ops: 1,
            collision,
            keep_collision: keep,
            lightmap_stale: stale,
            class: "in_place",
            save_refusal: None,
        }
    }

    #[test]
    fn the_lines_say_where_collision_and_light_stand() {
        let s = status(CollisionState::InStep { removed: 2, added: 3 }, true, 1);
        assert_eq!(collision_line(s.collision), "Collision: rebuilt with the edit (2 surfaces out, 3 in)");
        assert_eq!(rebake_line(&s).unwrap(), "Needs rebake: 1 face lit by the old surface");
        let s = status(CollisionState::Stale, false, 0);
        assert!(collision_line(s.collision).contains("stale"));
        assert_eq!(rebake_line(&s), None);
    }

    #[test]
    fn coplanar_needs_a_selected_face() {
        let mut s = status(CollisionState::File, true, 0);
        assert_eq!(coplanar_off(&s), None);
        s.selected = 0;
        assert!(coplanar_off(&s).is_some());
        s.selected = 1;
        s.mode = SelectMode::Edge;
        assert!(coplanar_off(&s).is_some());
    }

    #[test]
    fn the_save_tooltip_stays_one_short_line() {
        assert_eq!(save_tip("scratch"), "Save to scratch");
        assert!(save_tip(&"x".repeat(200)).chars().count() <= controls::TOOLTIP_MAX);
    }

    #[test]
    fn the_bake_link_opens_the_light_lens() {
        let temp = crate::app::map_cards_tests::Temp::new("bsp-bake-link");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        let path = temp.0.join("invented.map");
        std::fs::write(&path, scenario_edit::fixture::fixture()).unwrap();
        app.dispatch(Action::OpenSource(path));
        open_light_lens(&mut app);
        assert_eq!(app.level_tab(), Some(LevelTab::Environment));
    }
}
