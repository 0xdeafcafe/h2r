//! A piece of the open geometry in edit mode (docs/tools/mesh-edit/modeling.md),
//! in the level dock: a collision box added to its structure's level
//! collision, and the tool panel (`tools`): the selection mode and the geometry's kind,
//! every op as an icon, the overlays, and the last op's card of visual
//! controls. A tool applies what its key does in the viewport
//! (`app::mesh_tool::key_ops`). The controls share Modeling and
//! tag commands with the agent API. Undo and Redo use the map document.

use crate::ui::kit::{bar::action_group_spaced, form::Settings, words};
use dear_imgui_rs::Ui;
use geometry_edit::{Target, TargetKind};
use geometry_edit::mesh_edit::{Brush, Falloff};

use crate::ui::kit::plot::{Canvas, Stroke};
use crate::ui::kit::tools::Mark;
use crate::ui::kit::tools::ToolItem;
use crate::App;
use crate::theme::tool_glyph::ToolGlyph;
use crate::{theme, ui::kit::number::ValueBar};
use crate::app::Action;
use crate::app::modeling::{BrushSettings, ModelAction};
use crate::ui::kit::tips;

pub(super) mod tools;

pub(super) fn viewport_tools(ui: &Ui, app: &App, viewport: &mut crate::viewport::ViewportView, actions: &mut Vec<Action>) {
    let Some(target) = crate::viewport::mesh_tool::mesh_target(&app.modeling) else {
        return;
    };
    let Some(mesh) = app.modeling.session.mesh(target) else {
        return;
    };
    if let Some(key) = tools::viewport_row(ui, mesh, app.desk().geometry_kind(target)) {
        let mut asked = Vec::new();
        viewport.mesh_command(&app.desk(), target, key, &mut asked);
        actions.extend(crate::viewport::action::queued(asked));
    }
}

/// What the section keeps between frames.
#[derive(Default)]
pub struct ModelingPanel {
    uv: super::uv::Panel,
    collision_source: Option<Target>,
}

/// The tools of the target in edit mode: what its kind adds, the tool
/// panel, the collision box, then the UV layout and the sculpt brush, each
/// closed until it is used.
pub(super) fn edit_body(ui: &Ui, app: &mut App, st: &mut ModelingPanel, t: Target, gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut super::map_list::MapListUi, actions: &mut Vec<Action>) {
    let kind = app.desk().geometry_kind(t);
    let now = ui.frame_count();
    let mut preview = None;
    let g = &app.modeling.session;
    if t.kind == TargetKind::ModeSection {
        let on = g.uses_for_lower_lods(t);
        if tips::told(ui, crate::ui::kit::button::switch(ui, "Use for lower LODs", "modeling-lower-lods", on), "Shows this section from further away too, in place of its simpler ones") {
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
        let settings = Settings::new(ui, &["Render section"]);
        settings.show(ui, "Render section", |width| {
            let preview = source.map_or_else(|| "Choose an open section".to_owned(), label);
            if let Some(_combo) = tips::told(ui, crate::ui::kit::field::combo(ui, "##collision-source", &preview, width), "Render section: which part of the drawn model the collision is made from") {
                for candidate in sources.into_iter().filter(|s| s.kind != TargetKind::Coll) {
                    if crate::ui::kit::row::option_row(ui, label(candidate), source == Some(candidate)) {
                        st.collision_source = Some(candidate);
                    }
                }
            }
        });
        let off = source.is_none().then_some("Choose the open render section to build the collision from");
        if tips::told(ui, crate::ui::kit::button::action_off(ui, "From render", "collision-from-render", off), "Replaces this collision with one made from the section chosen here")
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
        crate::ui::kit::words::readout(
            ui,
            &format!("{} moved \u{b7} {} faces' lightmaps stale \u{b7} {}", c.moved, c.lightmap_stale, c.class.name().replace('_', " ")),
            None,
        );
        if let Some(why) = &c.refused {
            crate::ui::states::failed(ui, "The edit was refused", why);
        }
    }
    #[cfg(feature = "native")]
    if let Some(state) = app.modeling_in_game(t) {
        in_game_line(ui, &state);
    }
    // Over the page's Save button already.
    #[cfg(feature = "native")]
    if let Some(why) = app.geometry_save_refusal() {
        words::wrapped(ui, format!("Save refused: {}", crate::plain::said(&why)));
    }
    // The hovered collision box tool shows its box in the World.
    if let Some((lo, hi)) = preview {
        app.areas.box_preview = Some((lo, hi, now));
    }
}

/// How far an edit has reached the paired game, whose picture the World
/// is (`App::modeling_in_game`): green once the game took it, dim while
/// it is on its way, amber with what to do while some of it waits.
#[cfg(feature = "native")]
pub(super) fn in_game_line(ui: &Ui, state: &crate::app::modeling::InGame) {
    let colour = match state {
        crate::app::modeling::InGame::Taken { .. } => theme::OK,
        crate::app::modeling::InGame::Sending { .. } => theme::DIM,
        _ => theme::WARN,
    };
    crate::ui::kit::words::readout(ui, &state.line(), Some(colour));
    if let Some(hint) = state.hint() {
        words::wrapped(ui, hint);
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
    action_group_spaced(ui, theme::SEGMENT_GAP, |row| {
        let side = crate::ui::kit::tokens::density::control_h();
        if row.item(side, |ui| crate::ui::kit::tools::icon_tool(ui, &add))
            && let Some((lo, hi)) = wrap
        {
            actions.push(Action::Model(ModelAction::AddCollisionBox { structure, lo, hi, material: 0 }));
        }
        let preview = if ui.is_item_hovered() { wrap } else { None };
        if let Some(edit) = app.modeling.session.collision_boxes().get(&structure) {
            let tip = format!(
                "Clear all added boxes (Undo restores them). {} surfaces return to {}",
                edit.added.level.bsp.surfaces.len(),
                edit.source.level.bsp.surfaces.len()
            );
            let clear = ToolItem::new(Mark::Font(theme::icon::TRASH), "modeling-box-clear", tip);
            if row.item(side, |ui| crate::ui::kit::tools::icon_tool(ui, &clear)) {
                actions.push(Action::Model(ModelAction::ClearCollision { structure }));
            }
        }
        preview
    })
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

/// What each of `Brush::ALL` does to the ground under a stroke.
const BRUSH_DOES: [&str; 5] = [
    "Pushes the ground up",
    "Pushes the ground down",
    "Evens out bumps, each point moving towards those around it",
    "Brings the ground to one height",
    "Cuts a hole through the ground, the size of the brush",
];

/// The sculpt brush (docs/tools/mesh-edit/modeling.md, "Sculpting"): on,
/// it turns a left drag in the viewport into a stroke (`viewport::sculpt`).
/// Its options show only while it is on: the brush as segments, the
/// radius, strength and detail as bars, the falloff as tiles of its curve.
fn sculpt(ui: &Ui, b: &mut BrushSettings, kind: TargetKind) {
    crate::ui::kit::words::section_gap(ui);
    if kind != TargetKind::Cluster {
        let _off = crate::ui::kit::touch::disabled::off(ui, Some("Select a structure cluster to sculpt"));
        tips::told(ui, crate::ui::kit::button::flip_setting(ui, "Sculpt brush", "sculpt-on", &mut false), "Turns a left drag in the view into a stroke that shapes the ground");
        drop(_off);
        crate::ui::kit::words::note(ui, "Select a structure cluster to sculpt in the viewport.", None);
        return;
    }
    crate::ui::kit::button::flip_setting(ui, "Sculpt brush", "sculpt-on", &mut b.on);
    tips::says(ui, "Drag to sculpt · Undo reverses one stroke");
    if !b.on {
        return;
    }
    let names: Vec<String> = Brush::ALL.iter().map(|x| x.name().to_string()).collect();
    let shown: Vec<&str> = names.iter().map(String::as_str).collect();
    let at = Brush::ALL.iter().position(|x| *x == b.brush).unwrap_or(0);
    let choices: Vec<_> = shown.into_iter().zip(BRUSH_DOES).collect();
    let mut selected = None;
    ui.group(|| selected = crate::ui::kit::tabs::switch(ui, "sculpt-brush", &choices, at));
    if let Some(at) = selected.filter(|i| *i != at) {
        b.brush = Brush::ALL[at];
        if b.brush.fractional() {
            b.strength = b.strength.min(1.0);
        }
    }
    let width = ui.content_region_avail()[0].min(200.0);
    let bar = ValueBar { label: "Radius", lo: 0.05, hi: 8.0f32.max(b.radius), decimals: 2, unit: "wu" };
    tips::told(ui, crate::ui::kit::number::value_bar(ui, "sculpt-radius", &mut b.radius, width, bar), "How far the brush reaches from its centre");
    if b.brush != Brush::Cut {
        let (hi, unit) = if b.brush.fractional() { (1.0, "") } else { (2.0f32.max(b.strength), "wu") };
        let bar = ValueBar { label: "Strength", lo: 0.01, hi, decimals: 2, unit };
        tips::told(ui, crate::ui::kit::number::value_bar(ui, "sculpt-strength", &mut b.strength, width, bar), "How far a stroke moves the ground, or the share of the way for Smooth and Flatten");
    }
    let tiles: Vec<crate::ui::kit::tile::Thumb> = Falloff::ALL
        .iter()
        .map(|f| crate::ui::kit::tile::Thumb::new(format!("sculpt-falloff-{}", f.name()), f.name().to_string(), format!("Falloff: {}", f.name())))
        .collect();
    let now = Falloff::ALL.iter().position(|f| *f == b.falloff);
    let picked = crate::ui::kit::tile::thumbnail_grid(ui, &tiles, now, [44.0, 28.0], |dl, i, a, c| {
        let size = [c[0] - a[0], c[1] - a[1]];
        Canvas { origin: a, size }.ground(dl, theme::WELL);
        let trace = Canvas { origin: [a[0] + 4.0, a[1] + 4.0], size: size.map(|n| n - 8.0) };
        let points: Vec<_> = (0..=16)
            .map(|k| {
                let x = k as f32 / 16.0;
                trace.point([x, falloff_curve(Falloff::ALL[i], x)])
            })
            .collect();
        Stroke::Joined.draw(dl, &points, theme::DIM, 1.5);
    });
    if let Some(i) = picked {
        b.falloff = Falloff::ALL[i];
    }
    if b.brush == Brush::Flatten {
        let mut set = b.height.is_some();
        if crate::ui::kit::button::flip_setting(ui, "To a set height", "sculpt-height-on", &mut set) {
            b.height = set.then_some(0.0);
        }
        tips::says(ui, "Off: the stroke's first point sets the height");
        if let Some(h) = &mut b.height {
            let reach = 20.0f32.max(h.abs() * 2.0);
            let bar = ValueBar { label: "Height", lo: -reach, hi: reach, decimals: 2, unit: "wu" };
            tips::told(ui, crate::ui::kit::number::value_bar(ui, "sculpt-height", h, width, bar), "The height Flatten brings the ground to");
        }
    }
    let mut detail = b.detail.unwrap_or(b.radius / 4.0);
    let bar = ValueBar { label: "Detail", lo: 0.01, hi: b.radius.max(detail).max(0.02), decimals: 2, unit: "wu" };
    if crate::ui::kit::number::value_bar(ui, "sculpt-detail", &mut detail, width, bar) {
        b.detail = Some(detail);
    }
    tips::says(ui, "The longest edge a stroke leaves");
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
