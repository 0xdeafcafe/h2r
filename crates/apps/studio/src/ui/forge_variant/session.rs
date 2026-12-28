use super::*;

use crate::app::live_account::LiveAction;
use crate::play::pair::GAME_NEVER;
use crate::theme::{self, icon};
use crate::ui::kit::touch::disabled;
use crate::ui::kit::{bar as kit_bar, button, disclosure, feedback, overlay, tips, words};

pub(super) fn budget(ui: &Ui, app: &App, open: &Open) {
    if !disclosure::fold(ui, "Budget##forge-budget", true) {
        return;
    }
    let counts = crate::app::forge_mode::budget(&open.doc);
    meter(ui, "Edits", counts.ops as u64, counts.max_ops as u64);
    meter(ui, "Added", counts.adds as u64, counts.max_adds as u64);

    if app.session.map_name().is_some_and(|map| open.map == map) {
        if disclosure::fold(ui, "By kind##forge-budget-kind", false) {
            limits(ui, app);
        }
        if let Some((used, limit)) = app.forge_variants.live.pool.filter(|_| app.forge_game()) {
            meter(ui, "Object pool", u64::from(used), u64::from(limit));
        }
    }
}

fn limits(ui: &Ui, app: &App) {
    for (block, budget) in app.forge_blocks() {
        // A shared session limit is shown once in the pool meter.
        if budget.binds != forge::Binds::Block(block) {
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
    words::muted(ui, label);
    feedback::progress_labelled(
        ui,
        [ui.content_region_avail()[0], ui.text_line_height()],
        Some(fraction),
        ink,
        &format!("{used} of {limit}"),
    );
}

pub(super) fn live(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    if app.forge_game() {
        let state = &app.forge_variants.live;
        match &state.things {
            Some(things) => words::muted(
                ui,
                format!("Forge session: {} placements, {} changed", things.len(), state.changed()),
            ),
            None => words::muted(ui, "Forge session: placements unavailable"),
        }
        if tips::told(
            ui,
            button::ghost(ui, icon::ROTATE, "forge-live-refresh"),
            "Read the game's placements and object pool again",
        ) {
            actions.push(Action::Forge(ForgeAction::Refresh));
        }
    } else {
        let off = if app.pairing.game_never {
            Some(GAME_NEVER)
        } else if app.session.map_name().is_none() {
            Some("Open a level to start Forge")
        } else {
            None
        };
        let label = format!("{} Start in Forge###forge-live-start", icon::MAP);
        if tips::told(
            ui,
            button::label_action(ui, &label, off),
            "Start the open level in Forge with its open variant, if one is available",
        ) {
            actions.push(Action::Forge(ForgeAction::Play));
        }
    }
    if let Some(error) = &app.forge_variants.live.error {
        crate::ui::states::failed(ui, "The Forge session refused the request", error);
    }

    if disclosure::fold(ui, "Live upload##forge-live", false) {
        live_account(ui, app, actions);
    }
}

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

    kit_bar::action_group(ui, |row| {
        let width = kit_bar::action_width(row.ui(), "Objects", button::ButtonKind::Ghost);
        let picked = row.item(width, |ui| {
            let _off = disabled::off(ui, objects_off);
            tips::told(
                ui,
                button::named_tool(ui, "Objects", "forge-tool-objects", editing),
                "Open the variant's object editor in Studio",
            )
        });
        if picked {
            actions.push(Action::OpenForge);
        }
        for (name, id, does, why) in [
            ("Links", "forge-tool-links", "Connect placed objects", "Choose Links in the game's Forge tools"),
            ("Nav", "forge-tool-nav", "Build and inspect the navigation mesh", "Choose Nav in the game's Forge tools"),
            ("AI", "forge-tool-ai", "Set up AI encounters", "Choose AI in the game's Forge tools"),
            ("Volumes", "forge-tool-volumes", "Place barriers and triggers", "Forge variants cannot store editable barriers or triggers"),
            ("Emitters", "forge-tool-emitters", "Place projectile emitters", "Forge variants cannot store projectile emitters"),
            ("Shape", "forge-tool-shape", "Edit level geometry", "Forge variants cannot store mesh or collision edits"),
            ("Paint", "forge-tool-paint", "Paint level surfaces", "Forge variants cannot store surface paint"),
        ] {
            let width = kit_bar::action_width(row.ui(), name, button::ButtonKind::Ghost);
            row.item(width, |ui| {
                let _off = disabled::off(ui, Some(why));
                tips::told(ui, button::named_tool(ui, name, id, false), does);
            });
        }
    });
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;

    #[test]
    fn upload_starts_folded_and_sign_in_opens_the_live_menu() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        let mut app = App::new();
        let mut actions = Vec::new();
        let draw = |h: &mut Headless, app: &App, actions: &mut Vec<Action>| {
            h.draw(|ui| {
                ui.window("Forge session###forge-session-test")
                    .position([0.0, 0.0], Condition::Always)
                    .size([600.0, 400.0], Condition::Always)
                    .build(|| {
                        tools(ui, app, actions);
                        live(ui, app, actions);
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
