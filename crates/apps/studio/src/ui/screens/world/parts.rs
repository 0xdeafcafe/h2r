//! What several tools have in the bar over the picture
//! (docs/apps/studio/design/world.md, "Tools").

use dear_imgui_rs::Ui;
use scenario_edit::BlockKind;

use crate::app::shell::Doc;
use crate::app::shortcuts::Command;
use crate::app::standing::About;
use crate::app::{Action, App, tag_api};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::words::paragraph;
use crate::ui::outliner;
use crate::ui::shell::Cx;
use crate::viewport::{ANGLE_STEPS, GRID_STEPS};

/// Search at the right end of the tables under the World.
pub(super) const SEARCH_W: f32 = size::SHELF_SEARCH;

const GRID_W: f32 = size::MOVE_FIELD;
const ANGLE_W: f32 = size::PANE_TOOLS + size::TOOL;
const AXES_W: f32 = super::view::SHOW_W;

/// Snap, and the steps it goes in. Picking a step turns it on.
pub(super) fn snap(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let snap = &mut cx.studio.viewport.snap;
    let on = snap.grid || snap.angle;
    let does = "Moves in steps of the grid and turns in steps of the angle. Hold Cmd to do the other for one drag";
    if Tool::new("world-snap", Icon::Snap, "Snap", does).switch(on).show(ui) {
        (snap.grid, snap.angle) = (!on, !on);
    }
    bar::next(ui);
    grid_step(cx);
    bar::next(ui);
    let snap = &mut cx.studio.viewport.snap;
    let angles: Vec<String> = ANGLE_STEPS.iter().map(|a| format!("{a}\u{b0}")).collect();
    let shown = format!("{}\u{b0}", snap.angle_step);
    let at = ANGLE_STEPS.iter().position(|s| *s == snap.angle_step).unwrap_or(0);
    let words: Vec<&str> = angles.iter().map(String::as_str).collect();
    let tip = Tip::new("Angle", "How far one step of a turn is").note("Degrees");
    if let Some(n) = Combo::new("world-angle", tip, &shown, ANGLE_W).bar().choose(ui, &words, at) {
        (snap.angle_step, snap.angle) = (ANGLE_STEPS[n], true);
    }
}

fn grid_step(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let snap = &mut cx.studio.viewport.snap;
    let grids: Vec<String> = GRID_STEPS.iter().map(f32::to_string).collect();
    let shown = snap.grid_step.to_string();
    let at = GRID_STEPS.iter().position(|s| *s == snap.grid_step).unwrap_or(0);
    let words: Vec<&str> = grids.iter().map(String::as_str).collect();
    let tip = Tip::new("Grid", "How far one step of a move is").note("World units");
    if let Some(n) = Combo::new("world-grid", tip, &shown, GRID_W).bar().choose(ui, &words, at) {
        (snap.grid_step, snap.grid) = (GRID_STEPS[n], true);
    }
}

/// Which way the arrows of the picture point.
pub(super) fn axes(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    bar::word(ui, "Axes");
    let local = &mut cx.studio.viewport.local;
    let words = ["World", "Its own"];
    let on = usize::from(*local);
    let tip = Tip::new("Axes", "The arrows follow the world, or the thing").key(Bound::Shell(Command::LocalAxes));
    if let Some(n) = Combo::new("world-axes", tip, words[on], AXES_W).bar().choose(ui, &words, on) {
        *local = n == 1;
    }
}

/// Commands beside the axes when arranging placements.
pub(super) fn placement_tools(cx: &mut Cx<'_, '_>, boxing: &mut bool) {
    let ui = cx.ui;
    let none = cx.app.session.selected().is_none();
    let off = none.then_some("Select something first");
    let does = "Lowers what is selected onto the ground under it";
    if Tool::new("world-drop", Icon::Drop, "Drop to the ground", does).key(Bound::Shell(Command::SnapToGround)).off(off).show(ui) {
        cx.actions.push(crate::ui::snap_to_ground_action(cx.app));
    }
    bar::next(ui);
    if Tool::new("world-box", Icon::Group, "Select box", "Drag over the picture to select placements. Shift adds, Cmd toggles").on(*boxing).show(ui) {
        *boxing = !*boxing;
    }
    bar::next(ui);
    let off = off.or_else(|| cx.app.session.duplicate_selection_refusal());
    let does = "Puts a copy of what is selected beside it";
    if Tool::new("world-duplicate", Icon::Duplicate, "Duplicate", does).key(Bound::Shell(Command::Duplicate)).off(off).show(ui) {
        cx.actions.push(Action::Duplicate);
    }
    bar::next(ui);
    let session = &cx.app.session;
    let single = session.selection().len() == 1;
    let target = session.selected().zip(session.selected_transform()).filter(|(_, at)| single && at.rotation.is_some());
    let off = target.is_none().then_some("Select one placement with a direction");
    if Tool::new("world-mirror", Icon::Mirror, "Mirror", "Reflects its direction in the world X axis, keeping its position").off(off).show(ui)
        && let Some((_, at)) = target
    {
        let [yaw, pitch, roll] = at.ypr();
        cx.actions.extend([Action::GestureSet { position: at.position, ypr: [-yaw, pitch, -roll] }, Action::EndGesture]);
    }
}

/// What placement `(kind, index)` is called, and what it is: its name in
/// the scripts or its tag's, then its tag and its place in its list.
pub(super) fn called(app: &App, kind: BlockKind, index: usize) -> (String, String) {
    let label = scenario_edit::layout::block(kind).label;
    let Some(scenario) = app.session.scenario() else { return (label.to_owned(), format!("#{index}")) };
    if super::items::named(kind) {
        let title = super::items::title(kind, scenario, index);
        let name = super::items::names(app, scenario, kind).get(index).cloned().unwrap_or_else(|| title.to_lowercase());
        return (name, if kind == BlockKind::NetgameEquipment { format!("{title} that comes back") } else { title.to_owned() });
    }
    let (ty, _) = outliner::instance_columns(scenario, kind, index);
    // A player start's type is a bare number, and no name for it.
    let ty = (ty != "\u{2014}" && kind != BlockKind::StartingLocations).then_some(ty);
    match (tag_api::placement_name(scenario, kind, index), ty) {
        (Some(name), Some(ty)) if ty != name => (name.to_owned(), ty),
        (Some(name), _) => (name.to_owned(), format!("#{index}")),
        (None, Some(ty)) => (ty, format!("#{index}")),
        (None, None) => (one(kind, label).to_owned(), format!("#{index}")),
    }
}

/// One of the placements `kind` lists: a player start has no tag to be
/// called after, and its list's name is of many.
fn one(kind: BlockKind, label: &'static str) -> &'static str {
    match kind {
        BlockKind::StartingLocations => "Player start",
        _ => label,
    }
}

/// What is selected, for the chip at the foot of the picture.
pub(super) fn selected(app: &App) -> Option<(String, String)> {
    let session = &app.session;
    if let Some(volume) = session.selected_volume() {
        let words = session.volumes().map(|v| v.caption(volume)).unwrap_or_default();
        return Some((words, "Trigger volume".to_owned()));
    }
    if let Some(chip) = super::open_edges::chip(app) {
        return Some(chip);
    }
    if let Some(s) = session.selected_stood() {
        let more = session.selected_stoods().count();
        if more > 1 {
            return Some((format!("{more} selected"), String::new()));
        }
        let what = match app.standing.about(s.id).filter(|about| about.level) {
            Some(About { size: Some(size), .. }) => super::structures::size(size),
            Some(_) => "Level".to_owned(),
            None => "Structure".to_owned(),
        };
        return Some((s.name.clone(), what));
    }
    let all = session.selection();
    let &[(kind, index)] = all.as_slice() else {
        #[cfg(feature = "native")]
        if let Some(said) = app.limit_picked_words(all.len()) {
            return Some(said);
        }
        return (!all.is_empty()).then(|| (format!("{} selected", all.len()), String::new()));
    };
    let (name, what) = called(app, kind, index);
    if let Some(marker) = session.markers().iter().find(|m| (m.block, m.index) == (kind, index))
        && let Some(bounds) = session.placement_bounds(marker)
    {
        let [x, y, z]: [f32; 3] = std::array::from_fn(|k| (bounds.max[k] - bounds.min[k]) * marker.scale.abs());
        return Some((name, format!("{x:.1} × {y:.1} × {z:.1} units")));
    }
    Some((name, what))
}

/// Bring `at` to the middle of the picture, with `across` units of the level
/// round it in sight.
pub(super) fn go_to(app: &mut App, at: [f32; 3], across: f32) {
    let camera = app.session.camera_mut();
    camera.exact = None;
    (camera.target, camera.distance) = (at, (across * 1.2).max(5.0));
}

/// Open the tag `name` of the open level in a tab, or say why not.
pub(super) fn open_tag(cx: &mut Cx<'_, '_>, name: &str, class: Option<[u8; 4]>) {
    match cx.app.tag_named(name, class) {
        Some(tag) => cx.actions.push(Action::OpenDoc(Doc::Tag(tag))),
        None => cx.app.info(format!("{name} is not a tag of this level: a shared map holds it")),
    }
}

/// Words in a pane as long as they are, with an icon before them.
pub(super) fn lines(ui: &Ui, icon: Icon, ink: [f32; 4], words: &str) {
    crate::ui::screens::parts::inset(ui, Pad::sides(space::EDGE, space::ICON), |w| {
        let spans = layout::solve(&[Len::Is(size::ICON), Len::REST], w, space::WORD);
        let rows = crate::ui::kit::words::wrap_lines(ui, words, spans[1].1.max(1.0));
        let height = (ui.text_line_height() * rows.len() as f32).max(size::ICON);
        layout::across(ui, [w, height], &[Len::Is(size::ICON), Len::REST], space::WORD, |n, cell| {
            if n == 0 {
                icon::draw(ui, icon, cell.corners().0);
            } else {
                paragraph(ui, words, ink, cell.width());
            }
        });
    });
}

/// How many things are selected.
pub(super) fn count(app: &App) -> usize {
    let stood = app.session.selected_stoods().count();
    app.session.selection().len().max(stood).max(usize::from(app.session.selected_volume().is_some()))
}
