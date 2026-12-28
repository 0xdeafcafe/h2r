//! The launcher controls for the Place pane. The viewport owns target
//! picking and its handles. The pane and `place.launcher` share the solver
//! and the scenario and physics-tag writes in `app::place_tools`.

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::place_tools::LauncherInfo;
use crate::theme::icon;
use crate::ui::kit::button::{self, Button, ButtonKind};
use crate::ui::kit::field::{Number, Shown};
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{density, space};
use crate::ui::kit::tools::{self, Mark, ToolItem};
use crate::ui::kit::{bar, form, tabs, words};
use crate::viewport::launch::{self, Axis};

pub(in crate::ui) fn launcher(ui: &Ui, app: &mut App, open: &mut bool) {
    if app.session.scenario().is_none() {
        return;
    }
    let selected = app.session.selected();
    // Selecting another row must not leave the old target picker armed.
    if app.place_tools.launcher.of != selected {
        app.place_tools.launcher.picking = false;
        app.place_tools.launcher.dragging = None;
    }
    form::band(ui, "place-launcher", "Launcher", "", open);
    if !*open {
        return;
    }
    let Some((block, index)) = selected else {
        words::muted(ui, "Select a lift or jump pad in the Level pane.");
        return;
    };
    let info = match app.launcher_info(block, index) {
        Ok(info) => info,
        Err(why) => {
            words::muted(ui, "Select a placement that can turn.");
            crate::ui::kit::tips::says(ui, why);
            return;
        }
    };
    let name = app.session.scenario().map_or_else(String::new, |s| s.label(block, index));
    fact(ui, "launcher-name", Tip::new("Placement", "The selected placement whose launch is being aimed"), &name);
    push_facts(ui, &info);

    let mut tool = app.place_tools.launcher;
    let here = tool.of == selected;
    let pick_tip = if tool.picking {
        "Cancel picking a landing point"
    } else {
        "Pick target: click where it should land. Drag the landing and apex handles to adjust it"
    };
    let tip = Tip::new("Landing", pick_tip);
    Property { id: "launcher-target", tip, ..Property::default() }.show(ui, |w, _| {
        let pick = ToolItem::new(Mark::Font(icon::CROSSHAIR), "launcher-pick", pick_tip).on(tool.picking);
        if tools::icon_tool(ui, &pick) {
            tool.picking = !tool.picking;
            tool.of = selected;
            if !here {
                tool.target = None;
                tool.apex = None;
            }
        }
        let text = if tool.picking {
            "Click the level"
        } else if here && tool.target.is_some() {
            "Target set"
        } else {
            "No target yet"
        };
        bar::next(ui);
        let room = w - density::control_h() - space::icon();
        Shown::new("launcher-target-status", tip, text, room.max(1.0)).show(ui);
    });

    let axes = [Axis::Up, Axis::Forward];
    let at = usize::from(tool.axis == Axis::Forward);
    let tip = Tip::new("Push axis", "Which of the placement's axes pushes the rider");
    Property { id: "launcher-axis", tip, ..Property::default() }.show(ui, |_, _| {
        if let Some(i) = tabs::segmented_tips(
            ui,
            &["Up", "Forward"],
            &["Pushes up, as a lift does", "Pushes the way the launcher faces"],
            "launcher-axis",
            at,
        ) {
            tool.axis = axes[i];
        }
    });

    let target = tool.target.filter(|_| tool.of == selected);
    let mut auto = tool.apex.is_none() || target.is_none();
    let tip = Tip::new("Apex", "The height above the higher end of the jump");
    Property { id: "launcher-apex-mode", tip, ..Property::default() }.show(ui, |_, _| {
        let tip = Tip::new("Auto apex", "Chooses a height for the jump based on the distance to the target");
        if button::toggle(ui, "launcher-apex-auto", &tip, &mut auto, false, target.is_none().then_some("Pick a target first")) {
            tool.apex = (!auto).then_some(2.0);
        }
    });
    if let Some(apex) = tool.apex.as_mut().filter(|_| target.is_some()) {
        let tip = Tip::new("Height", "How far the apex is above the higher end of the jump");
        Property { id: "launcher-apex", tip, ..Property::default() }.show(ui, |w, _| {
            Number::new("launcher-apex", tip, w).ends([launch::MIN_APEX, 40.0]).step(0.1, 2).unit("wu").show(ui, apex);
        });
    }
    app.place_tools.launcher = tool;

    let plan = target.map(|target| app.desk().launcher_plan(info.position, info.ypr[0], target, tool.apex, tool.axis, launch::GRAVITY));
    if let Some(Ok(plan)) = &plan {
        let l = &plan.launch;
        fact(ui, "launcher-speed", Tip::new("Launch speed", "Speed needed to reach the target"), &format!("{:.1} wu/s", l.speed));
        fact(ui, "launcher-elevation", Tip::new("Elevation", "Angle of the push above the horizontal"), &format!("{:.0}°", l.elevation));
        fact(ui, "launcher-flight", Tip::new("Flight time", "Time from launch to landing"), &format!("{:.1} s", l.flight));
        fact(ui, "launcher-height", tip, &format!("{:.1} wu", l.apex));
        if let Some((_, at)) = plan.clearance.blocked {
            let at = format!("The arc hits the level at {:.1}, {:.1}, {:.1}", at[0], at[1], at[2]);
            fact(ui, "launcher-clearance", Tip::new("Arc", "Whether the jump clears the level").note(&at), "Blocked");
        } else {
            fact(ui, "launcher-clearance", Tip::new("Arc", "The arc is clear of the level"), "Clear");
        }
    }
    let off = match &plan {
        None => Some("Pick a target first"),
        Some(Err(_)) => Some("This target and height do not make a launch"),
        Some(Ok(_)) => None,
    };
    if let Some(Err(why)) = &plan {
        words::muted(ui, "No arc reaches this target.");
        crate::ui::kit::tips::says(ui, why);
    }
    let aim = Button::from_label("Aim launcher##launcher-apply", ButtonKind::Primary)
        .does("Turns the placement and sets the push speed when its physics model supports it")
        .off(off);
    let mut apply = false;
    Property { id: "launcher-aim", tip: Tip::new("Apply", "Writes the aim to the level and the speed to the physics tag"), ..Property::default() }
        .show(ui, |_, _| apply = aim.show(ui));
    if apply && let Some(Ok(plan)) = plan {
        match app.launcher_write(&info, &plan) {
            Ok(written) => {
                let mut said = format!("Aimed {name}.");
                if written.speed {
                    said.push_str(&format!(" Push speed set to {:.2} wu/s.", plan.launch.speed));
                }
                if let Some(why) = written.why {
                    said.push_str(&format!(" Speed left as it was: {why}."));
                }
                if let Some(warning) = written.warning {
                    said.push_str(&format!(" {warning}."));
                }
                app.info(said);
            }
            Err(why) => app.error(why),
        }
    }
}

fn push_facts(ui: &Ui, info: &LauncherInfo) {
    if let Some(phantom) = info.phantom() {
        let model = info.phmo_name.as_deref().unwrap_or("Physics model");
        let note = format!("{model}, phantom type {}. Acceleration: {:.2}", phantom.index, phantom.direction_acceleration.unwrap_or(0.0));
        let speed = phantom.direction_max_velocity.map_or_else(|| "Unknown".to_owned(), |v| format!("{v:.1} wu/s"));
        fact(ui, "launcher-push", Tip::new("Current push", "The push speed in the physics model").note(&note), &speed);
    } else if let Some(why) = info.speed_refusal() {
        fact(ui, "launcher-push", Tip::new("Current push", "Whether the physics model has an editable push").note(why), "Speed stays as it is");
    }
    if info.shared > 0 {
        let shared = format!("{} placements", info.shared + 1);
        fact(ui, "launcher-shared", Tip::new("Shared speed", "A speed change affects every placement that uses this physics model"), &shared);
    }
}

fn fact(ui: &Ui, id: &str, tip: Tip<'_>, value: &str) {
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        let visible = words::fit(ui, value, w);
        let full = format!("{value}\n{}", tip.note);
        let tip = if visible == value { tip } else { tip.note(&full) };
        Shown::new(id, tip, &visible, w).show(ui);
    });
}
