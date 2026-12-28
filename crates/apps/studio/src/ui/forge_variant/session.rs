use super::*;

#[cfg(feature = "native")]
use crate::app::live_account::LiveAction;
use crate::app::forge_variants::parse_target;
use crate::theme;
use crate::ui::kit::{bar as kit_bar, button, feedback, tips};
#[cfg(feature = "native")]
use crate::ui::kit::{overlay, words};
use agent_proto::forge::Tool as MonitorTool;

pub(super) fn budget(ui: &Ui, app: &App, open: &Open, state: &mut ForgeVariantUi) {
    if !band(ui, state, "forge-budget", "Budget", "This variant", true) {
        return;
    }
    let counts = crate::app::forge_mode::budget(&open.doc);
    meter(ui, "Edits", counts.ops as u64, counts.max_ops as u64);
    meter(ui, "Added", counts.adds as u64, counts.max_adds as u64);

    if app.session.map_name().is_some_and(|map| open.map == map) {
        let limits = app.forge_blocks();
        if let Some((block, count)) = limits.iter().find(|(block, _)| *block == forge_doc::BlockKind::Vehicles)
            && count.binds == forge::Binds::Block(*block)
        {
            meter(ui, "Vehicles", count.limit.saturating_sub(count.left) as u64, count.limit as u64);
        }
        if let Some((used, limit)) = app.forge_variants.live.pool.filter(|_| app.forge_game()) {
            meter(ui, "Object pool", u64::from(used), u64::from(limit));
        }
        if band(ui, state, "forge-budget-kind", "By kind", "", false) {
            kinds(ui, limits);
        }
    }
}

fn kinds(ui: &Ui, limits: Vec<(forge_doc::BlockKind, forge::Budget)>) {
    for (block, budget) in limits {
        // A shared session limit is shown once in the pool meter.
        if block == forge_doc::BlockKind::Vehicles || budget.binds != forge::Binds::Block(block) {
            continue;
        }
        let used = budget.limit.saturating_sub(budget.left);
        if used > 0 {
            let mut label = forge::noun(block).1.to_owned();
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            meter(ui, &label, u64::from(used), u64::from(budget.limit));
        }
    }
}

fn meter(ui: &Ui, label: &str, used: u64, limit: u64) {
    let fraction = if limit == 0 { 0.0 } else { used as f32 / limit as f32 };
    let ink = if used > limit {
        theme::ERROR
    } else if fraction > 0.8 {
        theme::WARN
    } else {
        theme::OK
    };
    let value = format!("{used} of {limit}");
    let tip = tips::Tip::new(label, &value);
    crate::ui::kit::form::Property { id: label, tip, fixed: true, ..Default::default() }.show(ui, |width, _| {
        feedback::progress_labelled(ui, [width, crate::ui::kit::tokens::size::field()], Some(fraction), ink, &value);
    });
}

#[cfg(feature = "native")]
pub(super) fn live(ui: &Ui, app: &App, view: &mut ForgeVariantUi, actions: &mut Vec<Action>) {
    if !band(ui, view, "forge-live", "Live upload", "", false) {
        return;
    }
    if app.forge_game() {
        if button::Tool::new("forge-live-refresh", Icon::Refresh, "Refresh placements", "Reads the game's placements and object pool again").show(ui) {
            actions.push(Action::Forge(ForgeAction::Refresh));
        }
        let state = &app.forge_variants.live;
        match &state.things {
            Some(things) => words::muted(
                ui,
                format!("Forge session: {} placements, {} changed", things.len(), state.changed()),
            ),
            None => words::muted(ui, "Forge session: placements unavailable"),
        }
    }
    if let Some(error) = &app.forge_variants.live.error {
        crate::ui::states::failed(ui, "The Forge session refused the request", error);
    }

    live_account(ui, app, actions);
}

pub(super) fn placement_tools(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let open = cx.app.forge_variants.open.as_ref();
    let picked = open.filter(|open| open.selection.len() <= 1).and_then(|open| open.selected.clone());
    let key = picked.as_deref();
    let target = key.and_then(|key| parse_target(key).ok());
    let shown = cx.app.session.selected().and_then(|(block, index)| cx.app.forge_target_at(block, index));
    let position = (target.is_some() && target == shown).then(|| cx.app.session.selected_transform()).flatten();
    let entry = open.zip(target).and_then(|(open, target)| {
        things(&open.doc).into_iter().find(|entry| entry.target == target)
    });
    let copyable = entry.as_ref().is_some_and(Thing::can_duplicate);
    let removed = entry.as_ref().is_some_and(|entry| entry.removed);

    let drop = button::Tool::new("forge-place-drop", Icon::Drop, "Drop to the ground", "Moves this placement onto the level surface beneath it");
    if drop.off(position.is_none().then_some("Pick one placement shown in the level")).show(ui)
        && let (Some(key), Some(at)) = (key, position)
    {
        if let Some(ground) = cx.app.session.ground_below(at.position) {
            if (ground[2] - at.position[2]).abs() > f32::EPSILON {
                cx.actions.push(Action::Forge(ForgeAction::Move { target: key.to_owned(), at: ground }));
            }
        } else {
            cx.app.info("There is no level surface below the placement");
        }
    }
    kit_bar::next(ui);
    let duplicate = button::Tool::new("forge-place-duplicate", Icon::Duplicate, "Duplicate", "Copies an added placement beside the original");
    if duplicate.off((!copyable).then_some("Pick one ordinary placement added by this variant")).show(ui)
        && let Some(key) = key
    {
        let snap = &cx.studio.viewport.snap;
        let offset = if snap.grid { snap.grid_step } else { 1.0 };
        cx.actions.push(Action::Forge(ForgeAction::Duplicate { target: key.to_owned(), offset }));
    }
    kit_bar::next(ui);
    let delete = button::Tool::new("forge-place-delete", Icon::Delete, "Delete", "Removes the picked placement from the variant");
    if delete.off((target.is_none() || removed).then_some("Pick one placement to remove")).show(ui)
        && let Some(key) = key
    {
        cx.actions.push(Action::Forge(ForgeAction::Delete { target: key.to_owned() }));
    }
}

#[cfg(feature = "native")]
fn live_account(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    if app.shown_gamertag().is_some() {
        let off = app.live_account.busy().then_some("Live is busy with the last request");
        kit_bar::action_group(ui, |row| {
            if tips::told(
                row.ui(),
                row.action_off("Preview", "forge-live-preview", off),
                "Render the view as the variant's picture on Live",
            ) {
                actions.push(Action::Forge(ForgeAction::Preview));
            }
            if tips::told(
                row.ui(),
                row.action_off("Upload to Live", "forge-live-upload", off),
                "Put this variant in your Live account's list",
            ) {
                let preview = app.live_account.preview.as_ref().map(|path| path.display().to_string());
                actions.push(Action::Forge(ForgeAction::Upload { preview }));
            }
        });
        if let Some(name) = app.live_account.preview.as_deref().and_then(std::path::Path::file_name) {
            live_line(ui, &format!("Picture: {}", name.to_string_lossy()));
        }
    } else if tips::told(
        ui,
        button::ghost(ui, "Sign in to Live", "forge-live-sign-in"),
        "Open the Live account menu to sign in before uploading",
    ) {
        actions.push(Action::Live(LiveAction::Menu));
    }
    match &app.live_account.note {
        Some(Ok(line)) => live_line(ui, line),
        Some(Err(error)) => crate::ui::states::failed(ui, "Live refused the request", error),
        None => {}
    }
}

#[cfg(feature = "native")]
fn live_line(ui: &Ui, text: &str) {
    let shown = overlay::fit_text(ui, text, ui.content_region_avail()[0]);
    words::muted(ui, &shown);
    if shown != text {
        tips::says(ui, tips::tooltip(text));
    }
}

pub(super) fn tools(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let editing = app.forge_mode_on();
    let level = app.session.map_name();
    let objects_off = if level.is_none() {
        Some("Open the variant's level to edit its objects")
    } else if app.blockout.on {
        Some("Turn off Block-out to edit Forge objects")
    } else if app.forge_variants.open.as_ref().map(|open| open.map.as_str()) != level {
        Some("Open the variant for this level to edit its objects")
    } else {
        None
    };

    let remote_off = app.forge_tool_off();
    let kinds = [
        (Icon::Crate, "Objects", "forge-tool-objects", "Open the variant's object editor in Studio", objects_off),
        (Icon::Link, "Links", "forge-tool-links", "Connect placed objects in the Forge session", remote_off),
        (Icon::Path, "Nav", "forge-tool-nav", "Build and inspect the navigation mesh in the Forge session", remote_off),
        (Icon::Encounter, "AI", "forge-tool-ai", "Work with AI markers in the Forge session", remote_off),
        (Icon::Volume, "Volumes", "forge-tool-volumes", "Place barriers and triggers", Some("Forge variants cannot store editable barriers or triggers")),
        (Icon::Effect, "Emitters", "forge-tool-emitters", "Place projectile emitters", Some("Forge variants cannot store projectile emitters")),
        (Icon::Mesh, "Shape", "forge-tool-shape", "Edit level geometry", Some("Forge variants cannot store mesh or collision edits")),
        (Icon::Paint, "Paint", "forge-tool-paint", "Paint level surfaces", Some("Forge variants cannot store surface paint")),
    ];
    let tools = [MonitorTool::Objects, MonitorTool::Links, MonitorTool::Nav, MonitorTool::Ai];
    let picked = app.forge_variants.live.tool.or(editing.then_some(MonitorTool::Objects));
    let tiles: [crate::ui::kit::tile::Tile<'_>; 8] = std::array::from_fn(|i| {
        let (icon, name, id, does, off) = kinds[i];
        crate::ui::kit::tile::Tile {
            id, icon, tip: tips::Tip::new(name, does), on: tools.get(i).is_some_and(|&tool| Some(tool) == picked), off,
        }
    });
    if let Some(i) = crate::ui::kit::tile::grid(ui, 4, &tiles)
        && let Some(&tool) = tools.get(i)
    {
        if tool == MonitorTool::Objects {
            actions.push(Action::OpenForge);
        }
        #[cfg(feature = "native")]
        if remote_off.is_none() {
            actions.push(Action::Forge(ForgeAction::Tool(tool)));
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;
    use crate::play::{OwnGame, Play};

    #[test]
    fn paired_tools_send_the_monitor_choice() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([640.0, 480.0], 1.0).unwrap();
        let mut app = App::new();
        let mut link = Play::new().displayed_link(&app).as_ref().clone();
        link.forge_tool_off = None;
        link.own = Some(OwnGame {
            level: "coagulation".into(),
            socket: "test".into(),
            editor: true,
            forge: true,
            running: true,
        });
        app.pairing.link = Some(link.into());
        let mut actions = Vec::new();
        let mut draw = |h: &mut Headless, actions: &mut Vec<Action>| {
            h.draw(|ui| {
                ui.window("Forge tools").size([420.0, 360.0], Condition::Always)
                    .build(|| tools(ui, &app, actions));
            }).unwrap();
        };
        draw(&mut h, &mut actions);
        for (id, tool) in [
            ("###forge-tool-links", MonitorTool::Links),
            ("###forge-tool-nav", MonitorTool::Nav),
            ("###forge-tool-ai", MonitorTool::Ai),
        ] {
            let (_, at) = h.scene.find(id).unwrap();
            for down in [false, false, true, false, false] {
                h.mouse(at, down);
                draw(&mut h, &mut actions);
            }
            assert_eq!(std::mem::take(&mut actions), [Action::Forge(ForgeAction::Tool(tool))]);
        }
    }

    #[test]
    fn upload_starts_folded_and_sign_in_opens_the_live_menu() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        let mut app = App::new();
        let mut actions = Vec::new();
        let mut state = ForgeVariantUi::default();
        let mut draw = |h: &mut Headless, app: &App, actions: &mut Vec<Action>| {
            h.draw(|ui| {
                ui.window("Forge session###forge-session-test")
                    .position([0.0, 0.0], Condition::Always)
                    .size([600.0, 400.0], Condition::Always)
                    .build(|| {
                        tools(ui, app, actions);
                        live(ui, app, &mut state, actions);
                    });
            }).unwrap();
        };
        draw(&mut h, &app, &mut actions);
        draw(&mut h, &app, &mut actions);
        assert!(h.scene.find("###forge-live-sign-in").is_err());

        for id in ["###forge-tool-links", "###forge-tool-paint", "Live upload", "###forge-live-sign-in"] {
            let (_, at) = h.scene.find(id).unwrap();
            for down in [false, false, true, false, false] {
                h.mouse(at, down);
                draw(&mut h, &app, &mut actions);
            }
            if id != "###forge-live-sign-in" {
                assert!(actions.is_empty());
            }
        }
        assert_eq!(actions, [Action::Live(LiveAction::Menu)]);
        app.dispatch(actions.pop().unwrap());
        assert!(app.live_account.open_menu);
    }
}
