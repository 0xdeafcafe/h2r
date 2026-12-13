//! The Modeling section of the map inspector (docs/tools/mesh-edit/modeling.md):
//! pick a cluster or instanced definition, open it in edit mode, and add
//! a collision box to its structure's level collision. In edit mode it is
//! the tool panel (`tools`): the selection mode and the geometry's kind,
//! every op as an icon, the overlays, and the last op's card of visual
//! controls. A tool applies what its key does in the viewport
//! (`app::mesh_tool::key_ops`). The controls share Modeling and
//! tag commands with the agent API. Undo and Redo use the map document.

use dear_imgui_rs::Ui;
use geometry_edit::{Target, TargetInfo, TargetKind};
use geometry_edit::mesh_edit::{Brush, Falloff};

use super::controls::{self, Mark, ToolItem};
use crate::App;
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, ValueBar};
use crate::app::Action;
use crate::app::Doc;
use crate::app::modeling::{BrushSettings, ModelAction};

pub(super) mod physics;
pub(super) mod tools;

pub(super) fn viewport_tools(ui: &Ui, app: &App, viewport: &mut crate::viewport::ViewportView, actions: &mut Vec<Action>) {
    let Some(target) = crate::viewport::mesh_tool::mesh_target(app) else {
        return;
    };
    let Some(mesh) = app.modeling.session.mesh(target) else {
        return;
    };
    if let Some(key) = tools::viewport_row(ui, mesh, app.geometry_kind(target)) {
        viewport.mesh_command(app, target, key, actions);
    }
}

/// What the section keeps between frames.
pub struct ModelingPanel {
    /// The open map's targets (`World rev`, list), read when the section
    /// first opens on a map.
    targets: Option<(u64, Vec<TargetInfo>)>,
    picked: usize,
    model: Option<map::TagId>,
    physics: physics::Panel,
    uv: super::uv::Panel,
    collision_source: Option<Target>,
    /// The model editor window (`ui::model_edit`), open while a model
    /// section is in edit mode.
    pub(super) model_edit: super::model_edit::ModelEditor,
}

impl Default for ModelingPanel {
    fn default() -> Self {
        ModelingPanel {
            targets: None,
            picked: 0,
            model: None,
            physics: physics::Panel::default(),
            uv: Default::default(),
            collision_source: None,
            model_edit: Default::default(),
        }
    }
}

/// The section, under the inspector's fields.
pub fn section(ui: &Ui, app: &mut App, st: &mut ModelingPanel, gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut super::map_list::MapListUi, actions: &mut Vec<Action>) {
    if !app.session.is_open() {
        return;
    }
    if !theme::fold(ui, "Modeling##modeling", false) {
        return;
    }
    super::areas::picker(ui, app, "inspector", actions);
    let rev = app.session.world_rev();
    if st.targets.as_ref().is_some_and(|(r, _)| *r != rev) {
        st.targets = None;
        st.model = None;
    }
    let label = st.model.and_then(|id| app.tags.tag(id)).map_or("Level geometry", |tag| tag.name.as_str());
    ui.text("Geometry source");
    ui.same_line();
    if let Some(_combo) = theme::combo(ui, "##geometry-source", &label, 160.0) {
        if ui.selectable_config("Level geometry").selected(st.model.is_none()).build() {
            st.model = None;
            st.targets = None;
        }
        for tag in app.tags.tags().iter().filter(|tag| tag.group.0 == *b"mode") {
            if ui.selectable_config(&tag.name).selected(st.model == Some(tag.id)).build() {
                st.model = Some(tag.id);
                st.targets = None;
            }
        }
    }
    target_picker(ui, app, st, gpu, pictures, actions);
    st.physics.draw(ui, app, actions);
}

/// Render-model sections drawn beneath a model in the level dock.
pub(super) fn model_sections(ui: &Ui, app: &mut App, st: &mut ModelingPanel, model: map::TagId, gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut super::map_list::MapListUi, actions: &mut Vec<Action>) {
    if st.model != Some(model) || st.targets.as_ref().is_some_and(|(rev, _)| *rev != app.session.world_rev()) {
        st.model = Some(model);
        st.targets = None;
    }
    target_picker(ui, app, st, gpu, pictures, actions);
}

fn target_picker(ui: &Ui, app: &mut App, st: &mut ModelingPanel, gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut super::map_list::MapListUi, actions: &mut Vec<Action>) {
    let rev = app.session.world_rev();
    if st.targets.is_none() {
        let list = app.modeling_targets(st.model).unwrap_or_default();
        st.targets = Some((rev, list));
        st.picked = 0;
        st.collision_source = None;
    }
    let Some((_, targets)) = &st.targets else {
        return;
    };
    if targets.is_empty() {
        ui.text_disabled("This scenario has no editable geometry.");
        return;
    }
    let label = |t: &TargetInfo| {
        format!(
            "{} {} of {} ({} vertices)",
            t.target.kind.label(),
            t.target.index,
            t.tag_name,
            t.vertices
        )
    };
    let picked = st.picked.min(targets.len() - 1);
    // A picker, not arrows: the list opens on top.
    ui.text("Target");
    ui.same_line();
    if let Some(_c) = theme::combo(ui, "##modeling-target", &label(&targets[picked]), 160.0) {
        for (i, t) in targets.iter().enumerate() {
            if ui.selectable_config(label(t)).selected(i == picked).build() {
                st.picked = i;
            }
        }
    }
    let info = &targets[st.picked.min(targets.len() - 1)];
    let (target, local) = (info.target, info.local);
    edit_target(ui, app, st, target, local, gpu, pictures, actions);
}

/// The controls for a target chosen from the source picker or the docked BSP tree.
#[allow(clippy::too_many_arguments)]
pub(super) fn edit_target(ui: &Ui, app: &mut App, st: &mut ModelingPanel, t: Target, local: bool, gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut super::map_list::MapListUi, actions: &mut Vec<Action>) {
    let kind = app.geometry_kind(t);
    let (can_undo, can_redo) = app.doc_can(Doc::Map);
    let g = &app.modeling.session;
    let editing = g.active == Some(t);
    if !editing {
        if controls::action(ui, "Edit mode", "modeling-open") {
            actions.push(Action::Model(ModelAction::Open(t)));
        }
        ui.same_line();
        tools::kind_badge(ui, kind);
        if !local {
            controls::readout(ui, "In a shared cache: shown, not saved", None);
        }
        return;
    }
    // The map document's own stack, as Cmd+Z takes it in edit mode: every
    // editor's steps are steps of its document (docs/apps/studio/studio-flow.md,
    // "Shared patterns").
    let leave = [ToolItem::new(Mark::Font(theme::icon::CHECK), "modeling-close", controls::tip_with_key("Done editing", Some("Tab")))];
    let history = [
        ToolItem::new(Mark::Font(theme::icon::UNDO), "modeling-undo", "Undo").off((!can_undo).then_some("Nothing to undo")),
        ToolItem::new(Mark::Font(theme::icon::REDO), "modeling-redo", "Redo").off((!can_redo).then_some("Nothing to redo")),
    ];
    match controls::icon_toolbar(ui, &[leave.as_slice(), history.as_slice()]) {
        Some((0, _)) => actions.push(Action::Model(ModelAction::Close(t))),
        Some((_, 0)) => actions.push(Action::UndoDoc(Doc::Map)),
        Some(_) => actions.push(Action::RedoDoc(Doc::Map)),
        None => {}
    }
    edit_body(ui, app, st, t, gpu, pictures, actions);
}

/// The tools of the target in edit mode, under its strip (this section's
/// Leave, Undo and Redo, or the Geometry tool's `bsp_edit::rows`): what
/// its kind adds, the tool panel, the collision box, then the UV layout
/// and the sculpt brush, each closed until it is used.
pub(super) fn edit_body(ui: &Ui, app: &mut App, st: &mut ModelingPanel, t: Target, gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut super::map_list::MapListUi, actions: &mut Vec<Action>) {
    let kind = app.geometry_kind(t);
    let now = ui.frame_count();
    let mut preview = None;
    let g = &app.modeling.session;
    if t.kind == TargetKind::ModeSection {
        let on = g.uses_for_lower_lods(t);
        if controls::switch(ui, "Use for lower LODs", "modeling-lower-lods", on) {
            actions.push(Action::Model(ModelAction::UseForLowerLods { target: t, on: !on }));
        }
    }
    if t.kind == TargetKind::Coll {
        let sources = g.open_targets();
        let label = |source: Target| g.name(source).map_or_else(
            || source.id(),
            |name| format!("{name} ({source})"),
        );
        let source = st.collision_source.filter(|s| sources.contains(s));
        ui.text("Render section");
        ui.same_line();
        if let Some(_combo) = theme::combo(ui, "##collision-source", &source.map_or_else(|| "Choose an open section".to_owned(), label), 160.0) {
            for candidate in sources.into_iter().filter(|s| s.kind != TargetKind::Coll) {
                if ui.selectable_config(label(candidate)).selected(source == Some(candidate)).build() {
                    st.collision_source = Some(candidate);
                }
            }
        }
        let off = source.is_none().then_some("Choose the open render section to build the collision from");
        if controls::action_off(ui, "From render", "collision-from-render", off)
            && let Some(render) = source
        {
            actions.push(Action::Model(ModelAction::CollisionFromRender {
                render,
                target: t,
                materials: Vec::new(),
            }));
        }
    }
    if let Some(mesh) = g.mesh(t) {
        tools::panel(ui, &mut app.modeling.tool, mesh, t, g.rev(), kind, actions);
    }
    if matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef) {
        preview = collision_box(ui, app, t.tag, g.mesh(t).map(|m| &**m), actions);
    }
    if t.kind != TargetKind::Coll {
        st.uv.draw(ui, app, t, gpu, pictures, actions);
    }
    sculpt(ui, &mut app.modeling.brush, t.kind);
    for c in g.check(Some(t)) {
        controls::readout(
            ui,
            &format!("{} moved \u{b7} {} faces' lightmaps stale \u{b7} {}", c.moved, c.lightmap_stale, c.class.name().replace('_', " ")),
            None,
        );
        if let Some(why) = &c.refused {
            crate::ui::states::failed(ui, "The edit was refused", why);
        }
    }
    if let Some(state) = app.modeling_in_game(t) {
        in_game_line(ui, &state);
    }
    if let Some(why) = app.geometry_save_refusal() {
        ui.text_wrapped(format!("Save refused: {why}"));
    }
    // The hovered collision box tool shows its box in the World.
    if let Some((lo, hi)) = preview {
        app.areas.box_preview = Some((lo, hi, now));
    }
}

/// How far an edit has reached the paired game, whose picture the World
/// is (`App::modeling_in_game`): green once the game took it, dim while
/// it is on its way, amber with what to do while some of it waits.
pub(super) fn in_game_line(ui: &Ui, state: &crate::app::modeling::InGame) {
    let colour = match state {
        crate::app::modeling::InGame::Taken { .. } => theme::OK,
        crate::app::modeling::InGame::Sending { .. } => theme::DIM,
        _ => theme::WARN,
    };
    controls::readout(ui, &state.line(), Some(colour));
    if let Some(hint) = state.hint() {
        ui.text_wrapped(hint);
    }
}

/// The thinnest a collision box round a selection is on any axis, world
/// units: a flat selection still makes a solid.
const BOX_MIN: f32 = 0.1;

/// The box that wraps `points`, each axis at least [`BOX_MIN`] thick
/// about its middle. `None` for no points.
fn wrap_box(points: impl IntoIterator<Item = [f32; 3]>) -> Option<([f32; 3], [f32; 3])> {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    let mut any = false;
    for p in points {
        any = true;
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if !any {
        return None;
    }
    for k in 0..3 {
        if hi[k] - lo[k] < BOX_MIN {
            let mid = (hi[k] + lo[k]) * 0.5;
            lo[k] = mid - BOX_MIN * 0.5;
            hi[k] = mid + BOX_MIN * 0.5;
        }
    }
    Some((lo, hi))
}

/// The structure's level collision as two icon tools: a box solid that
/// wraps the selection added to it (`ModelAction::AddCollisionBox`), and
/// the edit cleared, shown only while there are added boxes. The
/// selection is the box: there are no corners to type, and pointing at
/// the tool draws the box it would add in the World (the returned
/// corners, `BspAreas::box_preview`). A paired game gets each change
/// live (docs/apps/studio/realtime-edits.md, "Collision").
fn collision_box(
    ui: &Ui,
    app: &App,
    structure: map::TagId,
    mesh: Option<&geometry_edit::mesh_edit::Mesh>,
    actions: &mut Vec<Action>,
) -> Option<([f32; 3], [f32; 3])> {
    let wrap = mesh.and_then(|m| wrap_box(m.selection().verts().filter(|&v| m.is_vert(v)).map(|v| m.position(v))));
    let off = wrap.is_none().then_some("Select the geometry the collision box should wrap");
    let add = ToolItem::new(Mark::Drawn(ToolGlyph::CollisionBox), "modeling-box-add", "Collision box round the selection").off(off);
    let mut preview = None;
    if controls::icon_tool(ui, &add)
        && let Some((lo, hi)) = wrap
    {
        actions.push(Action::Model(ModelAction::AddCollisionBox { structure, lo, hi, material: 0 }));
    }
    if ui.is_item_hovered() {
        preview = wrap;
    }
    if let Some(edit) = app.modeling.session.collision_boxes().get(&structure) {
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        let tip = format!(
            "Clear all added boxes (Undo restores them). {} surfaces return to {}",
            edit.added.level.bsp.surfaces.len(),
            edit.source.level.bsp.surfaces.len()
        );
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::TRASH), "modeling-box-clear", tip)) {
            actions.push(Action::Model(ModelAction::ClearCollision { structure }));
        }
    }
    preview
}

/// How much of a brush's strength reaches `x` of the way from its centre
/// to its rim, as the falloff's tile draws it.
pub(crate) fn falloff_curve(falloff: Falloff, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match falloff {
        Falloff::Smooth => {
            let t = 1.0 - x;
            t * t * (3.0 - 2.0 * t)
        }
        Falloff::Linear => 1.0 - x,
        Falloff::Sphere => (1.0 - x * x).sqrt(),
        Falloff::Constant => 1.0,
    }
}

/// The sculpt brush (docs/tools/mesh-edit/modeling.md, "Sculpting"): on,
/// it turns a left drag in the viewport into a stroke (`viewport::sculpt`).
/// Its options show only while it is on: the brush as segments, the
/// radius, strength and detail as bars, the falloff as tiles of its curve.
fn sculpt(ui: &Ui, b: &mut BrushSettings, kind: TargetKind) {
    theme::section_gap(ui);
    if kind != TargetKind::Cluster {
        let _off = ui.begin_disabled_with_cond(true);
        controls::toggle(ui, "Sculpt brush", "sculpt-on", &mut false);
        drop(_off);
        controls::note(ui, "Select a structure cluster to sculpt in the viewport.", None);
        return;
    }
    controls::toggle(ui, "Sculpt brush", "sculpt-on", &mut b.on);
    ui.set_item_tooltip("Drag over the mesh to sculpt. Each stroke is one undo step.");
    if !b.on {
        return;
    }
    let names: Vec<String> = Brush::ALL.iter().map(|x| x.name().to_string()).collect();
    let shown: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut at = Brush::ALL.iter().position(|x| *x == b.brush).unwrap_or(0);
    if theme::segmented(ui, "sculpt-brush", &shown, &mut at) {
        b.brush = Brush::ALL[at];
        if b.brush.fractional() {
            b.strength = b.strength.min(1.0);
        }
    }
    let width = ui.content_region_avail()[0].min(200.0);
    let bar = ValueBar { label: "Radius", lo: 0.05, hi: 8.0f32.max(b.radius), decimals: 2, unit: "wu" };
    controls::value_bar(ui, "sculpt-radius", &mut b.radius, width, bar);
    if b.brush != Brush::Cut {
        let (hi, unit) = if b.brush.fractional() { (1.0, "") } else { (2.0f32.max(b.strength), "wu") };
        let bar = ValueBar { label: "Strength", lo: 0.01, hi, decimals: 2, unit };
        controls::value_bar(ui, "sculpt-strength", &mut b.strength, width, bar);
    }
    let tiles: Vec<controls::Thumb> = Falloff::ALL
        .iter()
        .map(|f| controls::Thumb::new(format!("sculpt-falloff-{}", f.name()), f.name().to_string(), format!("Falloff: {}", f.name())))
        .collect();
    let now = Falloff::ALL.iter().position(|f| *f == b.falloff);
    let picked = controls::thumbnail_grid(ui, &tiles, now, [44.0, 28.0], |dl, i, a, c| {
        dl.add_rect(a, c, theme::INPUT).filled(true).build();
        let points: Vec<[f32; 2]> = (0..=16)
            .map(|k| {
                let x = k as f32 / 16.0;
                [a[0] + 4.0 + (c[0] - a[0] - 8.0) * x, c[1] - 4.0 - (c[1] - a[1] - 8.0) * falloff_curve(Falloff::ALL[i], x)]
            })
            .collect();
        dl.add_polyline(points, theme::DIM).thickness(1.5).build();
    });
    if let Some(i) = picked {
        b.falloff = Falloff::ALL[i];
    }
    if b.brush == Brush::Flatten {
        let mut set = b.height.is_some();
        if controls::toggle(ui, "To a set height", "sculpt-height-on", &mut set) {
            b.height = set.then_some(0.0);
        }
        ui.set_item_tooltip("Off: the stroke's first point sets the height");
        if let Some(h) = &mut b.height {
            let reach = 20.0f32.max(h.abs() * 2.0);
            let bar = ValueBar { label: "Height", lo: -reach, hi: reach, decimals: 2, unit: "wu" };
            controls::value_bar(ui, "sculpt-height", h, width, bar);
        }
    }
    let mut detail = b.detail.unwrap_or(b.radius / 4.0);
    let bar = ValueBar { label: "Detail", lo: 0.01, hi: b.radius.max(detail).max(0.02), decimals: 2, unit: "wu" };
    if controls::value_bar(ui, "sculpt-detail", &mut detail, width, bar) {
        b.detail = Some(detail);
    }
    ui.set_item_tooltip("The longest edge a stroke leaves");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_wraps_the_selection_and_is_never_flat() {
        assert_eq!(wrap_box([]), None);
        let (lo, hi) = wrap_box([[0.0, 0.0, 1.0], [2.0, 4.0, 1.0]]).unwrap();
        assert_eq!((lo[0], hi[0], lo[1], hi[1]), (0.0, 2.0, 0.0, 4.0));
        // Flat in z: a solid about the plane.
        assert!((hi[2] - lo[2] - BOX_MIN).abs() < 1e-6 && lo[2] < 1.0 && hi[2] > 1.0);
        assert!((0..3).all(|k| hi[k] > lo[k]));
    }

    #[test]
    fn each_falloff_is_full_at_the_centre_and_draws_its_own_curve() {
        for f in Falloff::ALL {
            assert!((falloff_curve(f, 0.0) - 1.0).abs() < 1e-6, "{f:?}");
        }
        assert_eq!(falloff_curve(Falloff::Linear, 0.5), 0.5);
        assert_eq!(falloff_curve(Falloff::Constant, 1.0), 1.0);
        assert!(falloff_curve(Falloff::Smooth, 1.0).abs() < 1e-6);
        assert!(falloff_curve(Falloff::Sphere, 0.5) > falloff_curve(Falloff::Linear, 0.5));
    }
}
