//! One row. Weapon selection belongs to the left dock.
use super::{Mode, open};
use crate::ui::kit::{
    bar,
    button::{self, Button, Tool},
    icon::Icon,
    menu::MenuRow,
    tabs,
    tips::{self, Bound},
};
use crate::ui::shell::Cx;
use tags::{localization::Language, say::Say};

const NAMES: [&str; 3] = ["Halo", "Halo 2", "Halo 3"];
const HELP: [&str; 3] = [
    "Design the Halo HUD",
    "Design the Halo 2 HUD",
    "Design the Halo 3 HUD",
];
const KEY: Bound = Bound::Focused("Return");

fn switch(cx: &mut Cx<'_, '_>, mode: Mode, game: usize) {
    if let Err(why) = open(cx.app, mode, game, None) {
        cx.app.sandbox_design.failure = Some(why);
    }
}

fn problem(cx: &Cx<'_, '_>) {
    if let Some(detail) = cx.app.sandbox_design.failure.as_ref() {
        bar::next(cx.ui);
        crate::ui::kit::words::note(cx.ui, "HUD unavailable", Some(crate::theme::FAINT));
        tips::says(cx.ui, detail);
    }
}

pub(super) fn entry(cx: &mut Cx<'_, '_>) {
    // No selected segment here. The current document may itself be
    // Halo 2 and its player still needs to open the resolved loadout.
    let off = (!cx.app.session.is_open()).then_some("Open a level from the imported games first");
    for (game, name) in NAMES.iter().enumerate() {
        if Button::new(&format!("hud-source-{game}"), name, HELP[game])
            .key(KEY)
            .off(off)
            .show(cx.ui)
        {
            switch(cx, Mode::Design, game);
        }
        bar::next(cx.ui);
    }
    problem(cx);
}

pub(super) fn bar(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mode = cx.app.sandbox_design.mode;
    let game = cx.app.sandbox_design.game;
    let view = Button::new(
        "hud-view",
        "View",
        "Chooses players, language and the HUD to edit",
    )
    .key(KEY);
    bar::pane_bar(
        ui,
        "hud-sandbox-tools",
        cx.room[0],
        view.natural(ui) + bar::NEXT + crate::ui::kit::tokens::size::TOOL,
        |end, _| match end {
            bar::End::Left => {
                if let Some(selected) = tabs::segmented_tips(ui, &NAMES, &HELP, "hud-games", game) {
                    switch(cx, mode, selected);
                }
                bar::gap(ui);
                if let Some(to) = tabs::segmented_tips(
                    ui,
                    &["Design", "Compare"],
                    &[
                        "Edit one HUD",
                        "Compare this selection with both other HUDs",
                    ],
                    "hud-design-mode",
                    usize::from(mode == Mode::Compare),
                ) {
                    switch(cx, if to == 1 { Mode::Compare } else { Mode::Design }, game);
                }
                if mode == Mode::Design {
                    bar::next(ui);
                    if Tool::new(
                        "hud-snaps",
                        Icon::Snap,
                        "Snap",
                        "Line up a drag with nearby pieces",
                    )
                    .key(KEY)
                    .switch(!cx.app.sandbox_design.free_drag)
                    .show(ui)
                    {
                        cx.app.sandbox_design.free_drag = !cx.app.sandbox_design.free_drag;
                    }
                }
                bar::next(ui);
                if Tool::new(
                    "hud-design-save",
                    Icon::Save,
                    "Save locally",
                    "Uses these HUDs on the next sandbox build on this computer",
                )
                .key(KEY)
                .show(ui)
                {
                    match super::save(cx.app) {
                        Ok(()) => cx.app.info("Saved the HUDs on this computer"),
                        Err(why) => cx.app.sandbox_design.failure = Some(why),
                    }
                }
                problem(cx);
            }
            bar::End::Right => {
                let pressed = view.show(ui);
                button::fly_out(ui, "hud-view-list", pressed, || view_menu(cx));
                bar::next(ui);
                if Tool::new(
                    "hud-leave",
                    Icon::Close,
                    "Close Design",
                    "Return to the previous document",
                )
                .key(KEY)
                .show(ui)
                {
                    super::exit(cx.app);
                }
            }
        },
    );
}

fn view_menu(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    use hud_edit::Mode::{Full, Half, Quarter};
    for (mode, label) in [
        (Full, "One player"),
        (Half, "Two players"),
        (Quarter, "Four players"),
    ] {
        if MenuRow::new(label, label)
            .radio(cx.app.hud.state.mode == mode)
            .does("Sets the split-screen size")
            .show(ui)
        {
            let mut state = cx.app.hud.state.clone();
            state.mode = mode;
            cx.actions
                .push(crate::app::Action::HudState(Box::new(state)));
        }
    }
    let d = &mut cx.app.sandbox_design;
    let mut say = d.say;
    for (choice, label) in Language::ALL
        .into_iter()
        .map(Say::In)
        .zip([
            "English",
            "Japanese",
            "German",
            "French",
            "Spanish",
            "Italian",
            "Korean",
            "Chinese",
            "Portuguese",
        ])
        .chain([
            (Say::Ids, "String IDs"),
            (Say::Longest, "Longest words"),
            (Say::Stretched, "Stretched words"),
        ])
    {
        if MenuRow::new(label, label)
            .does("Uses these words for all three HUDs")
            .radio(choice == say)
            .show(ui)
        {
            say = choice;
        }
    }
    if say != d.say {
        d.say = say;
        for session in d.sessions.iter_mut().flatten() {
            session.set_say(say);
        }
    }
    if let Some(session) = d.sessions[d.game].as_mut() {
        let ids: Vec<_> = session
            .current
            .into_iter()
            .chain(session.with.iter().copied())
            .collect();
        for id in ids {
            let Some(entry) = session.entry(id) else {
                continue;
            };
            let label = entry
                .name
                .rsplit('\\')
                .next()
                .unwrap_or(&entry.name)
                .replace('_', " ");
            if MenuRow::new(&format!("hud-{}", id.0), &label)
                .does("Edits these pieces while drawing the others")
                .radio(Some(id) == session.current)
                .show(ui)
            {
                let before = session.current;
                if session.select(id).is_ok() {
                    if let Some(previous) = before {
                        let _ = session.set_with(previous, true);
                    }
                    d.pick = None;
                }
            }
        }
    }
}
