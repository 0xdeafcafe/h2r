//! World Geometry's options and properties for one open structure part.
//! They use the same brush, selection and undo as the viewport.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{Brush, Falloff, Mesh};
use geometry_edit::{Target, TargetKind, WriteClass};

use crate::app::modeling::{BrushSettings, ModelAction};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App, Doc};
use crate::theme::{self, tool_glyph::ToolGlyph};
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number, Shown};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, column, solve};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::plot::{Canvas, Stroke};
use crate::ui::kit::run::{self, Run, Takes, Went};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::tools::{self as kit_tools, Mark, ToolItem};
use crate::ui::kit::{focus, tile, words};
use crate::ui::shell::Cx;

pub(super) mod tools;

/// The pinned picture offers the editing surface of the part already in hand.
pub(super) fn viewport_tools(
    ui: &Ui,
    app: &App,
    _viewport: &mut crate::viewport::ViewportView,
    actions: &mut Vec<Action>,
) {
    if app.world_tool() == WorldTool::Geometry
        && crate::viewport::mesh_tool::mesh_target(&app.modeling).is_some_and(structure_part)
        && Button::new("modeling-world-geometry", "World Geometry", "Brings the open part's editing tools forward")
            .icon(Icon::Mesh)
            .key(Bound::Focused("Return"))
            .show(ui)
    {
        actions.push(Action::FocusDoc(Doc::Map));
    }
}

#[derive(Default)]
pub struct ModelingPanel {
    pub(in crate::ui) uv: super::uv::Panel,
    grab: Option<PartGrab>,
    start: Option<usize>,
}

/// A focused part uses the stage camera and the same modal transform as a
/// whole structure. Only a preview we still own may be replaced or taken back.
struct PartGrab {
    part: Target,
    world: u64,
    rev: u64,
    run: Run,
    sent: Option<geometry_edit::mesh_edit::MeshOp>,
}

impl ModelingPanel {
    pub(in crate::ui) fn hint(&self) -> Option<String> {
        self.grab.as_ref().map(|g| format!("{}   {}", g.run.words(), run::HOW))
    }

    pub(in crate::ui) fn cancel(&mut self, app: &mut App) {
        if let Some(g) = self.grab.take()
            && g.sent.is_some() && g.world == app.session.world_rev() && g.rev == app.modeling.session.rev()
        {
            app.modeling.session.take_back();
        }
    }

    fn transform(&mut self, ui: &Ui, app: &mut App, part: Target, origin: [f32; 2], size: [f32; 2]) -> bool {
        let world = app.session.world_rev();
        let rev = app.modeling.session.rev();
        if self.grab.as_ref().is_some_and(|g| g.part != part || g.world != world || g.rev != rev) {
            self.cancel(app);
        }
        let camera = *app.session.camera();
        let io = ui.io();
        if self.grab.is_none() {
            if io.key_ctrl() || io.key_super() || io.key_alt() || io.key_shift() {
                return false;
            }
            let Some((_, kind)) = run::KEYS.into_iter().find(|(k, _)| ui.is_key_pressed_with_repeat(*k, false)) else { return false };
            let Some(pivot) = app.modeling.session.mesh(part).and_then(|m| crate::app::mesh_tool::selection_centre(m)) else { return false };
            let view = run::seen(&camera, pivot, size[1]);
            self.grab = Some(PartGrab { part, world, rev, run: Run::new(kind, pivot, view.toward, None), sent: None });
        }
        let Some(g) = &mut self.grab else { return false };
        let went = g.run.keys(ui, Takes::SCENE);
        match went {
            Went::Back => {
                self.cancel(app);
                return true;
            }
            Went::Over(kind) => g.run.becomes(kind),
            _ => {}
        }
        let at = io.mouse_pos();
        let start = g.run.began(at);
        let pivot = g.run.modal.pivot;
        let centre = camera.project(pivot, size[0] / size[1].max(1.0))
            .map_or(start, |p| [origin[0] + p[0] * size[0], origin[1] + p[1] * size[1]]);
        g.run.modal.pointer(&run::seen(&camera, pivot, size[1]), centre, start, at);
        let op = g.run.modal.op();
        let session = &mut app.modeling.session;
        if g.sent.as_ref() != Some(&op) {
            if g.sent.take().is_some() {
                session.take_back();
            }
            if g.run.modal.affine() != geometry_edit::mesh_edit::Affine::IDENTITY {
                // A merged step defers collision until Seal. Rebuild the preview
                // from the original mesh so typed amounts never accumulate.
                if let Err(why) = session.apply(part, std::slice::from_ref(&op), Some(0x7061_7274_6772_6162)) {
                    self.grab = None;
                    app.error(why.to_string());
                    return true;
                }
                g.sent = Some(op);
            }
            g.rev = session.rev();
        }
        if went == Went::Kept {
            self.grab = None;
            app.dispatch(Action::Model(ModelAction::Seal));
        }
        true
    }
}

impl super::Studio {
    /// The window calls this in MeshEdit context before routing World keys.
    /// The World frame supplies its actual picture bounds for a focused run.
    pub(crate) fn geometry_keys(&mut self, ui: &Ui, app: &App, actions: &mut Vec<Action>) -> bool {
        if app.world_tool() == WorldTool::Geometry {
            if self.modeling.uv.has_keys(ui) || self.modeling.grab.is_some() {
                return true;
            }
            if crate::viewport::mesh_tool::mesh_target(&app.modeling).is_some_and(structure_part)
                && !ui.io().key_ctrl() && !ui.io().key_super() && !ui.io().key_alt() && !ui.io().key_shift()
                && run::KEYS.into_iter().any(|(k, _)| ui.is_key_pressed_with_repeat(k, false))
            {
                self.modeling.start = Some(ui.frame_count());
                return true;
            }
        }
        let hovered = self.viewport.hovered();
        let mut asked = Vec::new();
        let taken = self.viewport.mesh_keys(ui, &app.desk(), &mut asked)
            || (!self.viewport.looking() && self.viewport.tools.whole.keys(ui, &app.desk(), hovered, &mut asked));
        actions.extend(crate::viewport::action::queued(asked));
        taken
    }

    pub(crate) fn geometry_running(&self, ui: &Ui) -> bool {
        self.modeling.grab.is_some() || self.modeling.uv.running(ui)
    }

    pub(in crate::ui) fn part_transform(cx: &mut Cx<'_, '_>, part: Option<Target>) {
        let panel = &mut cx.studio.modeling;
        let Some(part) = part else {
            panel.cancel(cx.app);
            return;
        };
        let ui = cx.ui;
        if panel.grab.is_none() && (panel.start.take() != Some(ui.frame_count()) || panel.uv.has_keys(ui) || cx.studio.viewport.looking() || super::interact::text_active(ui)
            || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP))
        {
            return;
        }
        let picture = Area::here(ui, cx.room);
        panel.transform(ui, cx.app, part, picture.corners().0, picture.size());
    }
}

fn structure_part(t: Target) -> bool {
    matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef)
}

/// The options rail's brush switch. A stroke can only use the open cluster.
pub(in crate::ui) fn sculpt_tool(ui: &Ui, app: &mut App, t: Target) {
    let off = if t.kind != TargetKind::Cluster {
        Some("Open a structure cluster to sculpt")
    } else if crate::viewport::mesh_tool::mesh_target(&app.modeling) != Some(t) {
        Some("Open this cluster for editing to sculpt it")
    } else {
        None
    };
    let on = &mut app.modeling.brush.on;
    if Tool::new("sculpt-on", Icon::Ground, "Sculpt brush", "Drag over the ground to shape it. Undo reverses one stroke")
        .switch(*on && off.is_none())
        .key(Bound::Focused("Space"))
        .off(off)
        .show(ui)
    {
        *on = !*on;
    }
}

/// Rows for the focused structure part. The caller owns the pane and scroll.
pub(in crate::ui) fn properties(cx: &mut Cx<'_, '_>, t: Target, sculpt_open: &mut bool) {
    part_properties(cx.ui, cx.app, t, cx.actions, sculpt_open);
}

fn part_properties(ui: &Ui, app: &mut App, t: Target, actions: &mut Vec<Action>, sculpt_open: &mut bool) {
    if !structure_part(t) || crate::viewport::mesh_tool::mesh_target(&app.modeling) != Some(t) {
        return;
    }
    column(ui, |properties| {
        if t.kind == TargetKind::Cluster && app.modeling.brush.on {
            properties.put(|_| form::band(ui, "geometry-sculpt-settings", "Sculpt brush", "", sculpt_open));
            if *sculpt_open {
                properties.put(|_| sculpt_options(ui, &mut app.modeling.brush));
            }
        }
        properties.put(|_| collision_box(ui, app, t, actions));
    });
}

/// The desktop caller supplies the paired game's receipt. Its full line and
/// next step are available from the row's tip.
pub(in crate::ui) fn game_receipt(ui: &Ui, line: &str, hint: Option<&str>, level: Level) {
    let line = crate::plain::said(line);
    let status = line.split_once(": ").map_or(line.as_str(), |(status, _)| status);
    let tip = Tip::new("Game receipt", &line).note(hint.unwrap_or_default());
    readout(ui, "modeling-game-receipt", tip, status, level.colour());
}

fn readout(ui: &Ui, id: &str, tip: Tip<'_>, shown: &str, ink: [f32; 4]) {
    Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
        Shown { ink, ..Shown::new(id, tip, shown, width) }.show(ui);
    });
}

pub(in crate::ui) fn checks(ui: &Ui, app: &App, t: Target) {
    let Some(check) = app.modeling.session.check(Some(t)).into_iter().next() else {
        return;
    };
    words::group_header(ui, "Mesh checks");
    let moved = words::thousands(check.moved);
    let stale = words::thousands(check.lightmap_stale);
    let change = match check.class {
        WriteClass::Unchanged => "None",
        WriteClass::InPlace => "Update existing geometry",
        WriteClass::Grown => "Allocate space for geometry",
        WriteClass::GrownBlocks => "Rebuild collision",
    };
    readout(ui, "modeling-moved", Tip::new("Moved corners", "Mesh corners whose positions the save rewrites"), &moved, theme::DIM);
    readout(ui, "modeling-lightmaps", Tip::new("Stale lightmaps", "Faces whose baked lighting no longer fits"), &stale,
        if check.lightmap_stale == 0 { theme::DIM } else { theme::WARN });
    readout(ui, "modeling-write-class", Tip::new("Changes", "How the geometry will be written when saved"), change, theme::DIM);

    if let Some(why) = check.refused {
        let detail = crate::plain::said(&why);
        let tip = Tip::new("Mesh edit", "The edit was refused").note(&detail);
        readout(ui, "modeling-edit-refused", tip, "Edit refused", theme::ERROR);
    }
}

/// A flat selection still makes a solid, this thick in world units.
const BOX_MIN: f32 = 0.1;

/// The box that wraps the points, or none if there are no points.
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

fn selection_box(mesh: &Mesh) -> Option<([f32; 3], [f32; 3])> {
    wrap_box(mesh.selection().verts().filter(|&v| mesh.is_vert(v)).map(|v| mesh.position(v)))
}

/// Boxes are edits to the part's structure collision. The World consumes
/// the frame-stamped preview and the model commands handle live sync and undo.
fn collision_box(ui: &Ui, app: &mut App, t: Target, actions: &mut Vec<Action>) {
    let wrap = app.modeling.session.mesh(t).and_then(|mesh| selection_box(mesh));
    let structure = t.tag;
    let id = "modeling-box-add";
    let tip = Tip::new("Collision box", "Adds a box round the selection to this structure's collision");
    let off = wrap.is_none().then_some("Select the geometry the collision box should wrap");
    Property { id, tip, fixed: true, off, ..Default::default() }.show(ui, |_, _| {
        let add = ToolItem::new(Mark::Drawn(ToolGlyph::CollisionBox), id, "Add collision box").off(off);
        let pressed = kit_tools::icon_tool(ui, &add);
        let tip = Tip::new("Add collision box", "Previews the box over the selection and adds it when pressed")
            .key(Bound::Focused("Return"));
        crate::ui::kit::tips::last(ui, &tip);
        if let Some((lo, hi)) = wrap {
            if ui.is_item_hovered() || focus::keyboard_focus(ui) {
                app.areas.box_preview = Some((lo, hi, ui.frame_count()));
            }
            if pressed {
                actions.push(Action::Model(ModelAction::AddCollisionBox { structure, lo, hi, material: 0 }));
            }
        }
    });

    if let Some(edit) = app.modeling.session.collision_boxes().get(&structure) {
        let id = "modeling-box-clear";
        let detail = format!(
            "Returns the structure from {} surfaces to {}. Undo brings the boxes back",
            edit.added.level.bsp.surfaces.len(),
            edit.source.level.bsp.surfaces.len(),
        );
        let tip = Tip::new("Added boxes", "Clear the boxes added to this structure").note(&detail);
        Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
            let clear = Button::new(id, "Clear boxes", &detail).beside_field().key(Bound::Focused("Return"));
            if clear.width(clear.natural(ui).min(width)).show(ui) {
                actions.push(Action::Model(ModelAction::ClearCollision { structure }));
            }
        });
    }
}

/// How much of the brush reaches from the centre to the rim of the tile.
fn falloff_curve(falloff: Falloff, x: f32) -> f32 {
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

const BRUSHES: [(Brush, &str, &str); 5] = [
    (Brush::Raise, "Raise", "Pushes the ground up"),
    (Brush::Lower, "Lower", "Pushes the ground down"),
    (Brush::Smooth, "Smooth", "Evens out bumps by moving each point towards its neighbours"),
    (Brush::Flatten, "Flatten", "Brings the ground to one height"),
    (Brush::Cut, "Cut", "Cuts a hole through the ground the size of the brush"),
];

fn sculpt_options(ui: &Ui, brush: &mut BrushSettings) {
    let id = "sculpt-brush";
    let tip = Tip::new("Brush", "What a stroke does to the ground").key(Bound::Focused("Return"));
    let shown = BRUSHES.iter().find(|(kind, _, _)| *kind == brush.brush).map_or("Raise", |(_, name, _)| *name);
    Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
        Combo::new(id, tip, shown, width).list(ui, || {
            for (kind, name, does) in BRUSHES {
                if MenuRow::new(kind.name(), name).does(does).radio(brush.brush == kind).show(ui)
                    && brush.brush != kind
                {
                    brush.brush = kind;
                    if kind.fractional() {
                        brush.strength = brush.strength.min(1.0);
                    }
                }
            }
        });
    });

    let reach = 8.0f32.max(brush.radius);
    sculpt_number(ui, "sculpt-radius", Tip::new("Radius", "How far the brush reaches from its centre"), &mut brush.radius, [0.05, reach], "units");
    if brush.brush != Brush::Cut {
        let (top, unit) = if brush.brush.fractional() { (1.0, "") } else { (2.0f32.max(brush.strength), "units") };
        let tip = Tip::new("Strength", "How far a stroke moves the ground, or the fraction for Smooth and Flatten");
        sculpt_number(ui, "sculpt-strength", tip, &mut brush.strength, [0.01, top], unit);
    }
    sculpt_falloff(ui, &mut brush.falloff);
    if brush.brush == Brush::Flatten {
        let id = "sculpt-height-on";
        let tip = Tip::new("Set height", "Choose a height for Flatten. With this off, it uses the start of the stroke");
        let mut set = brush.height.is_some();
        Property { id, tip, fixed: true, ..Default::default() }.show(ui, |_, _| {
            if button::tick(ui, id, &tip.key(Bound::Focused("Space")), &mut set, None) {
                brush.height = set.then_some(0.0);
            }
        });
        if let Some(h) = &mut brush.height {
            let reach = 20.0f32.max(h.abs() * 2.0);
            sculpt_number(ui, "sculpt-height", Tip::new("Height", "The height Flatten brings the ground to"), h, [-reach, reach], "units");
        }
    }
    let mut detail = brush.detail.unwrap_or(brush.radius / 4.0);
    let top = brush.radius.max(detail).max(0.02);
    let tip = Tip::new("Detail", "The longest edge a stroke leaves");
    if sculpt_number(ui, "sculpt-detail", tip, &mut detail, [0.01, top], "units") {
        brush.detail = Some(detail);
    }
}

fn sculpt_number(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut f32, ends: [f32; 2], unit: &str) -> bool {
    let mut changed = false;
    Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
        changed = Number::new(id, tip, width).ends(ends).unit(unit).show(ui, value);
    });
    changed
}

fn sculpt_falloff(ui: &Ui, falloff: &mut Falloff) {
    let id = "sculpt-falloff";
    let tip = Tip::new("Falloff", "How the stroke's strength changes towards the edge of the brush");
    let tiles: Vec<_> = [
        ("Smooth", "Eases out gently towards the rim"),
        ("Linear", "Weakens evenly towards the rim"),
        ("Sphere", "Stays stronger towards the rim, then drops to zero"),
        ("Constant", "Keeps full strength across the brush"),
    ]
    .into_iter()
    .zip(Falloff::ALL)
    .map(|((name, does), kind)| tile::Thumb::new(format!("{id}-{}", kind.name()), name, does))
    .collect();
    let selected = Falloff::ALL.iter().position(|f| *f == *falloff);
    Property { id, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
        let gap = space::edge();
        let minimum = size::DIALOG_FOOT;
        let four = [Len::at_least(minimum); 4];
        let cols = if solve(&four, width, gap).iter().all(|&(_, w)| w >= minimum) { 4 } else { 2 };
        let widths = solve(&[Len::REST; 4][..cols], width, gap);
        let tile_width = widths.into_iter().map(|(_, width)| width).fold(f32::INFINITY, f32::min).max(1.0);
        let size = [tile_width, size::PANE_TOOLS];
        let picked = tile::thumbnail_grid(ui, &tiles, selected, size, |dl, i, a, b| {
            let size = [b[0] - a[0], b[1] - a[1]];
            Canvas { origin: a, size }.ground(dl, theme::WELL);
            let inset = 4.0f32.min(size[0] / 4.0);
            let trace = Canvas { origin: a.map(|n| n + inset), size: size.map(|n| n - 2.0 * inset) };
            let points: Vec<_> = (0..=16).map(|k| {
                let x = k as f32 / 16.0;
                trace.point([x, falloff_curve(Falloff::ALL[i], x)])
            }).collect();
            Stroke::Joined.draw(dl, &points, theme::DIM, 1.5);
        });
        if let Some(i) = picked {
            *falloff = Falloff::ALL[i];
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::Temp;
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;
    use geometry_edit::mesh_edit::MeshOp;
    use scenario_edit::fixture;

    fn run(app: &mut App, action: Action) {
        app.reads_for_call(false, |app| app.perform(action, false)).unwrap();
    }

    fn level(temp: &Temp) -> (App, Target) {
        let map = temp.0.join("textured.map");
        std::fs::write(&map, fixture::fixture_with_textured_level_whole()).unwrap();
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.session.build_scenes = false;
        run(&mut app, Action::OpenSource(map));
        let target = Target::new(TargetKind::Cluster, fixture::id(4), 0);
        run(&mut app, Action::Model(ModelAction::Open(target)));
        (app, target)
    }

    /// The actual options and properties widgets in a pane-sized window,
    /// with the normal post-draw dispatch of document actions.
    fn draw(h: &mut Headless, app: &mut App, t: Target) -> usize {
        let mut actions = Vec::new();
        let mut sculpt_open = true;
        let mut frame = 0;
        h.draw(|ui| {
            frame = ui.frame_count();
            ui.window("Part properties")
                .position([0.0; 2], Condition::Always)
                .size([304.0, 616.0], Condition::Always)
                .build(|| {
                    sculpt_tool(ui, app, t);
                    part_properties(ui, app, t, &mut actions, &mut sculpt_open);
                    checks(ui, app, t);
                    if let Some(state) = app.modeling_in_game(t) {
                        game_receipt(ui, &state.line(), state.hint(), Level::Warning);
                    }
                });
        }).unwrap();
        for action in actions {
            run(app, action);
        }
        frame
    }

    fn click(h: &mut Headless, app: &mut App, t: Target, control: &str) {
        let at = h.scene.find(control).unwrap_or_else(|e| panic!("{control}: {e}")).1;
        for down in [false, true, false] {
            h.mouse(at, down);
            draw(h, app, t);
        }
        draw(h, app, t);
    }

    #[test]
    fn a_box_wraps_the_selection_and_is_never_flat() {
        assert_eq!(wrap_box([]), None);
        let (lo, hi) = wrap_box([[0.0, 0.0, 1.0], [2.0, 4.0, 1.0]]).unwrap();
        assert_eq!((lo[0], hi[0], lo[1], hi[1]), (0.0, 2.0, 0.0, 4.0));
        assert!((hi[2] - lo[2] - BOX_MIN).abs() < 1e-6 && lo[2] < 1.0 && hi[2] > 1.0);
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

    #[test]
    fn the_sculpt_switch_shows_properties_and_keeps_the_chosen_falloff() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([420.0, 640.0], 1.0) else { return };
        let temp = Temp::new("one-part-sculpt");
        let (mut app, t) = level(&temp);
        let falloff = "###sculpt-falloff-linear";

        draw(&mut h, &mut app, t);
        assert!(h.scene.find(falloff).is_err());
        click(&mut h, &mut app, t, "##sculpt-on");
        assert!(app.modeling.brush.on);
        assert!(h.scene.find("##sculpt-radius").is_ok());
        click(&mut h, &mut app, t, falloff);
        assert_eq!(app.modeling.brush.falloff, Falloff::Linear);

        let other = Target::new(TargetKind::InstanceDef, t.tag, t.index);
        draw(&mut h, &mut app, other);
        click(&mut h, &mut app, other, "##sculpt-on");
        assert!(app.modeling.brush.on, "the switch is unavailable for instanced geometry");
        assert!(h.scene.find(falloff).is_err());

        draw(&mut h, &mut app, t);
        click(&mut h, &mut app, t, "##sculpt-on");
        assert!(!app.modeling.brush.on);
        assert_eq!(app.modeling.brush.falloff, Falloff::Linear);
        assert!(h.scene.find(falloff).is_err());
    }

    #[test]
    fn the_collision_row_previews_the_added_box_and_clear_is_undoable() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([420.0, 640.0], 1.0) else { return };
        let temp = Temp::new("one-part-collision");
        let (mut app, t) = level(&temp);
        let add = "###modeling-box-add";
        let clear = "###modeling-box-clear";

        draw(&mut h, &mut app, t);
        click(&mut h, &mut app, t, add);
        assert!(app.areas.box_preview.is_none());
        assert!(app.modeling.session.collision_boxes().is_empty());
        assert!(h.scene.find(clear).is_err());

        // Lift and shrink the selected render floor so the box fits inside
        // the original collision room, away from the portal.
        let ops = vec![
            MeshOp::SelectAll,
            MeshOp::Transform {
                matrix: [[0.25, 0.0, 0.0, 0.5], [0.0, 0.25, 0.0, 0.5], [0.0, 0.0, 1.0, 1.0]],
                pivot: Some([0.0; 3]),
            },
        ];
        run(&mut app, Action::Model(ModelAction::Apply { target: t, ops, merge: None }));
        h.mouse(h.scene.find(add).unwrap().1, false);
        draw(&mut h, &mut app, t);
        let (lo, hi, last_preview) = app.areas.box_preview.expect("hover previews the selected bounds");
        assert_eq!((lo, hi), ([0.5, 0.5, 0.95], [1.5, 1.5, 1.05]));
        assert!(app.modeling.session.collision_boxes().is_empty());
        h.mouse([400.0, 630.0], false);
        draw(&mut h, &mut app, t);
        let frame = draw(&mut h, &mut app, t);
        assert_eq!(frame, last_preview + 2);
        assert!(app.areas.box_preview_at(frame).is_none());
        click(&mut h, &mut app, t, add);
        let added = app.modeling.session.collision_boxes()[&t.tag].clone();
        assert!(added.added.level.bsp.surfaces.len() > added.source.level.bsp.surfaces.len());
        assert!(h.scene.find(clear).is_ok());
        assert!(h.scene.find("###modeling-lightmaps").is_ok());
        assert!(h.scene.find("###modeling-game-receipt").is_ok());

        click(&mut h, &mut app, t, clear);
        assert!(app.modeling.session.collision_boxes().is_empty());
        assert!(h.scene.find(clear).is_err());
        run(&mut app, Action::Model(ModelAction::Undo));
        assert_eq!(app.modeling.session.collision_boxes()[&t.tag], added);
        draw(&mut h, &mut app, t);
        assert!(h.scene.find(clear).is_ok());
    }
}
