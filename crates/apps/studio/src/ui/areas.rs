//! Level structure and the paired game's active BSP in World Geometry.

use dear_imgui_rs::Ui;

use crate::app::bsp_areas::AreaAction;
use crate::app::level_tab::LevelTab;
use crate::app::shortcuts::Command;
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::ui::kit::button::{self, Button, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::viewport::ViewportView;

mod cells;

/// Also used by the raw level dock while it has its own frame.
pub(super) fn structure_body(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if super::level_assets::reference(ui, app) {
        return;
    }
    rendered_controls(ui, app, actions);
    cells::picker(ui, app, "level-structure", actions);
}

fn rendered_controls(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let list = app.scenario_bsps();
    if list.len() < 2 {
        return;
    }
    let r = &app.areas.rendered;
    let on = r.shown().and_then(|index| list.iter().position(|bsp| bsp.index == index));
    let names: Vec<_> = list.iter().map(|bsp| bsp.name.as_str()).collect();
    let shown = match r.switch {
        Some(switch) => format!("Loading {}…", r.name_of(switch.to())),
        None => match on {
            Some(n) => names[n].to_owned(),
            None if r.live.on_level => "Not yet reported".to_owned(),
            None => "All parts".to_owned(),
        },
    };
    let status = r.status_line();
    let does = if r.refusal().is_some() {
        "Frames this part in the World"
    } else {
        "Loads this part in the game and frames it in the World"
    };
    let tip = Tip::new("Rendered BSP", does).note(&status);
    Property { id: "structure-rendered", tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
        if let Some(n) = Combo::new("structure-rendered-choice", tip, &shown, width).choose(ui, &names, on.unwrap_or(names.len())) {
            actions.push(Action::Area(AreaAction::Render(list[n].index)));
        }
    });
    let mut follow = r.follow;
    let tip = Tip::new("Follow camera", "A held game renders the part the editor camera goes into");
    Property { id: "structure-follow", tip, fixed: true, ..Property::default() }.show(ui, |_, _| {
        if button::tick(ui, "structure-follow-camera", &tip, &mut follow, None) {
            actions.push(Action::Area(AreaAction::Follow(follow)));
        }
    });
}

const GEOMETRY_TIP: &str = "Opens Level structure in World Geometry";
const GEOMETRY_KEY: Bound = Bound::Shell(Command::Take(WorldTool::Geometry));

fn geometry_link(ui: &Ui, app: &App, id: &str) -> bool {
    let off = app.world_tool_off(WorldTool::Geometry);
    Button::new(id, "Geometry", GEOMETRY_TIP)
        .icon(Icon::Mesh)
        .key(GEOMETRY_KEY)
        .off(off.as_deref())
        .show(ui)
}

fn open_geometry(app: &mut App) {
    if app.loaded_halo1().is_some() {
        app.choose_level_tab(LevelTab::Geometry);
    } else {
        app.dispatch(Action::TakeTool(WorldTool::Geometry));
    }
}

/// The old Find placements popup links to Geometry.
pub(super) fn picker(ui: &Ui, app: &mut App, id: &str, _actions: &mut Vec<Action>) {
    if geometry_link(ui, app, id) {
        ui.close_current_popup();
        open_geometry(app);
    }
}

/// The wide viewport shortcut opens the Geometry tool.
pub(super) fn bsp_picker(ui: &Ui, app: &mut App, _viewport: &mut ViewportView, _actions: &mut Vec<Action>, _label_width: f32) {
    let raw = app.loaded_halo1().is_some();
    if !raw && (!app.session.is_open() || app.campaign_evolved_view().is_some()) {
        return;
    }
    let off = if raw { None } else { app.world_tool_off(WorldTool::Geometry) };
    let key = if raw { Bound::None } else { GEOMETRY_KEY };
    crate::ui::kit::bar::same_line_with_room(ui, crate::ui::kit::tokens::size::TOOL);
    if Tool::new("viewport-geometry", Icon::Mesh, "Geometry", GEOMETRY_TIP).key(key).off(off.as_deref()).show(ui) {
        open_geometry(app);
    }
}

/// The legacy narrow toolbar opens this popup after More > BSPs. Route
/// that request to Geometry and dismiss the former popup.
pub(super) fn bsp_list(ui: &Ui, app: &mut App, _viewport: &mut ViewportView, _actions: &mut Vec<Action>) {
    ui.close_current_popup();
    open_geometry(app);
}

/// The old Level details panel links to Geometry for the rendered BSP.
pub(super) fn level_details_row(ui: &Ui, app: &mut App) {
    if app.scenario_bsps().len() > 1 && geometry_link(ui, app, "level-details-geometry") {
        open_geometry(app);
    }
}

/// Loading and camera-switch notices over the World's top-left corner.
pub(crate) fn rendered_note(ui: &Ui, app: &mut App, [x, y, _w, _h]: [f32; 4]) {
    let r = &app.areas.rendered;
    let loading = r.switch.map(|s| r.name_of(s.to()));
    let offer = r.offer.filter(|_| loading.is_none());
    if loading.is_none() && offer.is_none() {
        return;
    }
    let back = ui.cursor_screen_pos();
    let pad = crate::ui::kit::tokens::density::space().item_spacing[0];
    ui.set_cursor_screen_pos([x + pad, y + pad]);
    match (loading, offer) {
        (Some(name), _) => crate::ui::kit::words::readout(ui, &format!("Loading {name}…"), None),
        (None, Some(index)) => {
            let name = r.name_of(index);
            if crate::ui::kit::button::ghost(ui, &format!("Render {name}"), "world-render-bsp") {
                app.dispatch(Action::Area(AreaAction::Render(index)));
            }
            tips::says(ui, format!("The camera is in {name}; the game renders another BSP"));
        }
        (None, None) => {}
    }
    ui.set_cursor_screen_pos(back);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::bsp_areas::AreaMode;
    use crate::app::shell_tests::Temp;
    use crate::headless::{Headless, ONE_CONTEXT};

    fn draw(head: &mut Headless, app: &mut App, actions: &mut Vec<Action>) {
        head.draw(|ui| {
            ui.window("Structure")
                .position([20.0, 20.0], dear_imgui_rs::Condition::Always)
                .size([360.0, 440.0], dear_imgui_rs::Condition::Always)
                .build(|| structure_body(ui, app, actions));
        })
        .unwrap();
    }

    #[test]
    fn browsing_a_cluster_frames_it_and_its_edit_tool_opens_it() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = Temp::new("geometry-structure-picker");
        let map = t.0.join("textured.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_textured_level()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map));
        let groups = app.bsp_groups();
        let target = groups[0].clusters[0].target;
        assert_eq!(groups[0].clusters[0].faces, 2);
        app.areas.mode = AreaMode::Geometry;
        app.session.camera_mut().distance = 120.0;

        let mut head = Headless::new([640.0, 480.0], 1.0).unwrap();
        let mut actions = Vec::new();
        draw(&mut head, &mut app, &mut actions);
        let row_id = format!("###{}", target.id());
        let (_, row) = head.scene.find(&row_id).unwrap();
        head.mouse(row, false);
        draw(&mut head, &mut app, &mut actions);
        assert_eq!(app.areas.list_hover.map(|(hover, _)| hover), Some(target));
        for down in [true, false] {
            head.mouse(row, down);
            draw(&mut head, &mut app, &mut actions);
        }
        assert_eq!(app.areas.selected, Some(target));
        assert_ne!(app.session.camera_mut().distance, 120.0);
        assert!(app.modeling.session.active.is_none());
        assert!(actions.is_empty());
        assert!(head.scene.find(&row_id).is_ok());

        let (_, edit) = head.scene.find(&format!("##{}-trail", target.id())).unwrap();
        for down in [false, true, false] {
            head.mouse(edit, down);
            draw(&mut head, &mut app, &mut actions);
        }
        assert!(matches!(actions.as_slice(), [Action::Area(AreaAction::Edit(t))] if *t == target));
        let edit = actions.pop().unwrap();
        app.reads_for_call(false, |app| app.perform(edit, false)).unwrap();
        assert_eq!(app.modeling.session.active, Some(target));
    }

    #[test]
    fn following_the_camera_changes_the_rendered_bsp_setting() {
        use crate::app::rendered_bsp::{Live, RenderedBsp, ScenarioBsp};

        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::new();
        let list = (0..2)
            .map(|index| ScenarioBsp { index, tag: map::TagId(u32::from(index)), name: format!("Part {index}"), bounds: None })
            .collect();
        app.areas.rendered = RenderedBsp::with_list(list, Live { on_level: true, bsp: Some(1), ..Live::default() });
        let mut head = Headless::new([640.0, 480.0], 1.0).unwrap();
        let mut actions = Vec::new();
        draw(&mut head, &mut app, &mut actions);
        let control = "###structure-follow-camera";
        let (_, toggle) = head.scene.find(control).unwrap();
        for down in [false, true, false] {
            head.mouse(toggle, down);
            draw(&mut head, &mut app, &mut actions);
        }
        assert!(matches!(actions.as_slice(), [Action::Area(AreaAction::Follow(false))]));
        app.dispatch(actions.pop().unwrap());
        assert!(!app.areas.rendered.follow);
        draw(&mut head, &mut app, &mut actions);
        assert!(head.scene.find(control).is_ok());
        assert_eq!(app.areas.rendered.shown(), Some(1));
    }
}
