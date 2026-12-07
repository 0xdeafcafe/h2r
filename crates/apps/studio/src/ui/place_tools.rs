//! The Scenario lens's Scatter and Launcher sections
//! (docs/apps/studio/editor-scenario.md, "Scatter" and "Launchers"),
//! under the Placement tool. The state and the writes are
//! `app::place_tools`; the viewport draws the area, the points and the arc
//! (`viewport::place_tools`). `place.scatter` and `place.launcher` run
//! the same functions.

use dear_imgui_rs::Ui;
use scenario_edit::{BlockKind, Role};

use crate::app::App;
use crate::app::place_tools::AreaKind;
use crate::theme::{self, ButtonKind};
use crate::viewport::launch::{self, Axis};
use crate::viewport::scatter::{self, Yaw};

/// The blocks a scatter offers, in the order the list shows them.
pub const SCATTER_BLOCKS: [BlockKind; 8] = [
    BlockKind::Scenery,
    BlockKind::Crates,
    BlockKind::Weapons,
    BlockKind::Equipment,
    BlockKind::Vehicles,
    BlockKind::Machines,
    BlockKind::StartingLocations,
    BlockKind::NetgameEquipment,
];

/// Both sections, folded at rest.
pub(super) fn section(ui: &Ui, app: &mut App) {
    if app.session.scenario().is_none() {
        return;
    }
    if theme::fold(ui, "Scatter", false) {
        scatter_section(ui, app);
    }
    if theme::fold(ui, "Launcher", false) {
        launcher_section(ui, app);
    }
}

fn label(ui: &Ui, text: &str, col: f32) {
    ui.align_text_to_frame_padding();
    ui.text(text);
    ui.same_line_with_pos(col);
}

fn palette_name(app: &App, block: BlockKind, i: usize) -> String {
    let Some(s) = app.session.scenario() else { return format!("{i}") };
    s.block(block)
        .palette
        .get(i)
        .and_then(|r| s.tag_name(r.id))
        .map_or_else(|| format!("item {i}"), str::to_owned)
}

fn scatter_section(ui: &Ui, app: &mut App) {
    let _density = theme::density(ui, theme::Density::Compact);
    let col = ui.cursor_pos()[0] + 108.0;
    let mut tool = app.place_tools.scatter.clone();

    theme::checkbox(ui, "Show on the level", &mut tool.armed);
    ui.set_item_tooltip("Draw the area and its points on the level; with Box or Circle, drag on the level to draw the area");

    // The item.
    label(ui, "Item", col);
    if let Some(_c) = theme::combo(ui, "##scatter-block", &scatter_block_label(tool.item.block), 120.0) {
        for b in SCATTER_BLOCKS {
            if ui.selectable_config(scatter_block_label(b)).selected(b == tool.item.block).build() {
                tool.item.block = b;
                tool.item.palette = Some(0);
                tool.item.like = None;
            }
        }
    }
    let has_palette = scenario_edit::layout::block(tool.item.block).role(Role::PaletteIndex).is_some();
    let palette_len = app.session.scenario().map_or(0, |s| s.block(tool.item.block).palette.len());
    if has_palette && tool.item.like.is_none() {
        ui.same_line();
        let current = tool.item.palette.unwrap_or(0);
        if let Some(_c) = theme::combo(ui, "##scatter-palette", &palette_name(app, tool.item.block, current), 150.0) {
            for i in 0..palette_len {
                if ui.selectable_config(format!("{}##p{i}", palette_name(app, tool.item.block, i))).selected(i == current).build() {
                    tool.item.palette = Some(i);
                }
            }
        }
    }
    let selected = app.session.selected().filter(|(b, _)| *b == tool.item.block);
    let mut copy = tool.item.like.is_some();
    ui.new_line();
    ui.same_line_with_pos(col);
    if theme::checkbox(ui, "Copy the selected entry", &mut copy) {
        tool.item.like = if copy { selected.map(|(_, i)| i) } else { None };
    }
    ui.set_item_tooltip("Each point copies the selected entry of this block (a block with no palette needs one)");
    if let Some(i) = tool.item.like {
        ui.same_line();
        ui.text_disabled(format!("#{i}"));
    }

    // The area.
    label(ui, "Area", col);
    let kinds: Vec<&str> = AreaKind::ALL.iter().map(|k| k.label()).collect();
    let at = AreaKind::ALL.iter().position(|k| *k == tool.kind).unwrap_or(0);
    if let Some(i) = super::controls::segmented(ui, &kinds, "scatter-area", at) {
        tool.kind = AreaKind::ALL[i];
        tool.region = None;
    }
    match tool.kind {
        AreaKind::Box | AreaKind::Circle => {
            ui.new_line();
            ui.same_line_with_pos(col);
            ui.text_disabled(if tool.region.is_some() { "Drag on the level to draw it again" } else { "Drag on the level to draw it" });
        }
        AreaKind::Volume | AreaKind::Flag => {
            let noun = if tool.kind == AreaKind::Volume { "Volume" } else { "Flag" };
            label(ui, noun, col);
            let mut i = tool.source as i64;
            if theme::number_i64(ui, "scatter-source", &mut i, 56.0, 0.2, 0, 4095) {
                tool.source = i.max(0) as usize;
            }
            ui.same_line();
            if theme::button(ui, "Use##scatter-source", ButtonKind::Secondary) {
                let r = if tool.kind == AreaKind::Volume { app.scatter_volume(tool.source) } else { app.scatter_flag(tool.source) };
                match r {
                    Ok(region) => tool.region = Some(region),
                    Err(e) => app.error(e),
                }
            }
        }
    }

    // How many and how far apart.
    label(ui, "Amount", col);
    if let Some(i) = super::controls::segmented(ui, &["Count", "Density"], "scatter-amount", usize::from(tool.by_density)) {
        tool.by_density = i == 1;
    }
    ui.same_line();
    if tool.by_density {
        theme::number_f32(ui, "scatter-density", &mut tool.density, 56.0, 0.05, 2);
        tool.density = tool.density.clamp(0.0, 1000.0);
        ui.same_line();
        ui.text_disabled("per 100 wu²");
    } else {
        let mut n = tool.count as i64;
        if theme::number_i64(ui, "scatter-count", &mut n, 56.0, 0.2, 1, scatter::MAX_POINTS as i64) {
            tool.count = n.clamp(1, scatter::MAX_POINTS as i64) as usize;
        }
    }
    label(ui, "Spacing", col);
    theme::number_f32(ui, "scatter-spacing", &mut tool.spec.spacing, 56.0, 0.05, 2);
    tool.spec.spacing = tool.spec.spacing.clamp(0.0, 100.0);
    ui.same_line();
    ui.text_disabled("wu");
    ui.set_item_tooltip("The least distance across the floor between two points");

    // How each sits.
    let mut random = tool.spec.yaw == Yaw::Random;
    label(ui, "Turn", col);
    if theme::checkbox(ui, "Random yaw", &mut random) {
        tool.spec.yaw = if random { Yaw::Random } else { Yaw::Fixed(0.0) };
    }
    ui.same_line();
    if let Some(i) = super::controls::segmented(ui, &["Upright", "Normal"], "scatter-align", usize::from(tool.spec.align)) {
        tool.spec.align = i == 1;
    }
    let scales = scenario_edit::layout::block(tool.item.block).role(Role::Scale).is_some();
    label(ui, "Scale jitter", col);
    if scales {
        theme::number_f32(ui, "scatter-jitter", &mut tool.spec.scale_jitter, 56.0, 0.01, 2);
        tool.spec.scale_jitter = tool.spec.scale_jitter.clamp(0.0, scatter::MAX_JITTER);
        ui.same_line();
        ui.text_disabled("±");
    } else {
        ui.text_disabled("this block has no scale");
    }
    label(ui, "Ground", col);
    theme::checkbox(ui, "Snap to ground", &mut tool.spec.ground);
    ui.set_item_tooltip("Each point rests on the first surface below the area's top; a point with none in the area is left out");
    let mut avoid = tool.spec.avoid > 0.0;
    ui.same_line();
    if theme::checkbox(ui, "Avoid placements", &mut avoid) {
        tool.spec.avoid = if avoid { tool.spec.spacing.max(0.5) } else { 0.0 };
    }
    if avoid {
        ui.same_line();
        theme::number_f32(ui, "scatter-avoid", &mut tool.spec.avoid, 48.0, 0.05, 2);
        tool.spec.avoid = tool.spec.avoid.clamp(0.01, 100.0);
    }
    label(ui, "Seed", col);
    let mut seed = (tool.spec.seed & 0x7fff_ffff_ffff_ffff) as i64;
    if theme::number_i64(ui, "scatter-seed", &mut seed, 96.0, 1.0, 0, i64::MAX) {
        tool.spec.seed = seed.max(0) as u64;
    }
    ui.same_line();
    if theme::button(ui, "Re-roll", ButtonKind::Secondary) {
        tool.spec.seed = scatter::reroll(tool.spec.seed) & 0x7fff_ffff_ffff_ffff;
    }

    app.place_tools.scatter = tool;
    let item = app.place_tools.scatter.item;
    let refusal = app.scatter_item_refusal(&item);
    let (points, short) = match app.scatter_preview() {
        Some(s) => (s.points.clone(), s.short()),
        None => (Vec::new(), None),
    };
    match (&refusal, app.place_tools.scatter.region.is_some(), &short) {
        (Some(why), _, _) => ui.text_disabled(why),
        (None, false, _) => ui.text_disabled("Draw or pick an area"),
        (None, true, Some(s)) => ui.text_disabled(s),
        (None, true, None) => ui.text_disabled(format!("{} points", points.len())),
    }
    let off = match (&refusal, points.is_empty()) {
        (Some(why), _) => Some(why.as_str()),
        (None, true) => Some("no points: draw or pick an area with ground in it"),
        (None, false) => None,
    };
    if super::controls::primary_action_off(ui, &format!("Place {}", points.len()), "scatter-place", off) {
        if let Err(e) = app.scatter_commit(&item, &points) {
            app.error(e);
        } else {
            // The next scatter starts from a new seed.
            let seed = app.place_tools.scatter.spec.seed;
            app.place_tools.scatter.spec.seed = scatter::reroll(seed) & 0x7fff_ffff_ffff_ffff;
        }
    }
}

fn scatter_block_label(block: BlockKind) -> String {
    scenario_edit::layout::block(block).label.to_owned()
}

fn launcher_section(ui: &Ui, app: &mut App) {
    let _density = theme::density(ui, theme::Density::Compact);
    let col = ui.cursor_pos()[0] + 108.0;
    let Some((block, index)) = app.session.selected() else {
        ui.text_disabled("Select a launcher: a placed lift, jump pad or any object that turns");
        return;
    };
    let info = match app.launcher_info(block, index) {
        Ok(info) => info,
        Err(e) => {
            ui.text_disabled(e);
            return;
        }
    };
    let name = app.session.scenario().map_or_else(String::new, |s| s.label(block, index));
    ui.text(format!("{} {name}", scatter_block_label(block)));
    match (&info.phmo_name, info.phantom()) {
        (Some(phmo), Some(p)) => {
            ui.text_disabled(format!("{phmo}, phantom type {}", p.index));
            ui.text_disabled(format!(
                "Push {:.2} wu/s, acceleration {:.2}",
                p.direction_max_velocity.unwrap_or(0.0),
                p.direction_acceleration.unwrap_or(0.0)
            ));
        }
        _ => {
            ui.text_disabled(info.speed_refusal().unwrap_or("no physics model"));
        }
    }
    if info.shared > 0 {
        ui.text_disabled(format!("{} other placements share its physics model and its speed", info.shared));
    }

    let mut tool = app.place_tools.launcher;
    let mine = tool.of == Some((block, index));
    if theme::button(ui, if tool.picking { "Click the level...##launcher-pick" } else { "Pick target##launcher-pick" }, ButtonKind::Secondary) {
        tool.picking = !tool.picking;
        tool.of = Some((block, index));
        if !mine {
            tool.target = None;
            tool.apex = None;
        }
    }
    ui.set_item_tooltip("Then click the level where the launch should land. Drag the landing marker or the apex handle to change it");
    label(ui, "Push axis", col);
    let axes = [Axis::Up, Axis::Forward];
    let at = axes.iter().position(|a| *a == tool.axis).unwrap_or(0);
    if let Some(i) = super::controls::segmented(ui, &["Up", "Forward"], "launcher-axis", at) {
        tool.axis = axes[i];
    }
    ui.set_item_tooltip("The launcher's own axis its push follows: up for a lift");
    label(ui, "Apex", col);
    let mut auto = tool.apex.is_none();
    if theme::checkbox(ui, "Auto##launcher-apex", &mut auto) {
        tool.apex = if auto { None } else { tool.target.map(|_| 2.0) };
    }
    if let Some(mut over) = tool.apex {
        ui.same_line();
        if theme::number_f32(ui, "launcher-apex", &mut over, 56.0, 0.05, 2) {
            tool.apex = Some(over.max(launch::MIN_APEX));
        }
        ui.same_line();
        ui.text_disabled("wu over the higher end");
    }
    app.place_tools.launcher = tool;

    let (Some(target), true) = (tool.target, mine) else {
        ui.text_disabled("No target yet");
        return;
    };
    let plan = app.launcher_plan(info.position, info.ypr[0], target, tool.apex, tool.axis, launch::GRAVITY);
    match &plan {
        Ok(plan) => {
            let l = &plan.launch;
            ui.text_disabled(format!(
                "{:.2} wu/s at {:.0}°, {:.2} s, apex {:.2}",
                l.speed, l.elevation, l.flight, l.apex
            ));
            match plan.clearance.blocked {
                Some((_, at)) => ui.text_colored(
                    [1.0, 0.45, 0.4, 1.0],
                    format!("The arc hits the level at {:.1}, {:.1}, {:.1}", at[0], at[1], at[2]),
                ),
                None => ui.text_disabled("Clear of the level"),
            }
        }
        Err(e) => ui.text_disabled(e),
    }
    let Ok(plan) = plan else { return };
    if theme::button(ui, "Aim launcher##launcher-apply", ButtonKind::Primary) {
        match app.launcher_write(&info, &plan) {
            Ok(w) => {
                let mut said = format!("aimed {} {index}", block.name());
                if w.speed {
                    said.push_str(&format!(" at {:.2} wu/s", plan.launch.speed));
                }
                if let Some(why) = &w.why {
                    said.push_str(&format!("; speed not written: {why}"));
                }
                if let Some(warning) = &w.warning {
                    said.push_str(&format!("; {warning}"));
                }
                app.info(said);
            }
            Err(e) => app.error(e),
        }
    }
}
