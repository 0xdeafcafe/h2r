//! One row. Weapon selection belongs to the left dock.
use super::{Mode, open};
use crate::app::{
    Action,
    menus::{MenusAction, OWN, Size},
};
use crate::ui::kit::{
    bar,
    button::{self, Button, Tool},
    field::{Combo, Number},
    icon::Icon,
    menu::{self, MenuRow},
    tabs,
    tips::{self, Bound, Tip},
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
        "Choose the window size, HUD position, players, language and panel",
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
                        Err(why) => cx.app.error(format!("Could not save the HUDs: {why}")),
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
    let current = cx.app.menus.size;
    menu::group(ui, "Size");
    Combo::new(
        "sandbox-size",
        Tip::new("Size", "Preview this window shape").key(KEY),
        current.words().0,
        192.0,
    )
    .list(ui, || {
        for size in Size::ALL {
            let (label, help) = size.words();
            if MenuRow::new(size.key(), label)
                .radio(size == current)
                .does(help)
                .show(ui)
            {
                cx.actions.push(Action::Menus(MenusAction::Size(size)));
            }
        }
    });
    if current == Size::Own {
        let mut width = cx.app.menus.own as f32;
        if Number::new(
            "sandbox-own",
            Tip::new("Width", "Width at 480 lines").key(KEY),
            192.0,
        )
        .step(1.0, 0)
        .ends(OWN.map(|n| n as f32))
        .unit("px")
        .show(ui, &mut width)
        {
            cx.actions
                .push(Action::Menus(MenusAction::Own(width.round() as u32)));
        }
    }
    if cx.app.menus.window().size[0] > 640 {
        menu::group(ui, "HUD position");
        if let Some(n) = tabs::switch(
            ui,
            "hud-sandbox-position",
            &[
                ("Edges", "Keep pieces at the sides of the window"),
                ("Centred", "Keep pieces inside the central 4:3 frame"),
            ],
            usize::from(cx.app.shapes.centred),
        ) {
            cx.app.shapes.centred = n == 1;
        }
    }
    menu::group(ui, "Players");
    for (count, label) in [(1, "One player"), (2, "Two players"), (4, "Four players")] {
        if MenuRow::new(label, label)
            .radio(cx.app.hud.state.mode == crate::app::menus::mode_for(count))
            .does("Sets the split-screen size")
            .show(ui)
        {
            cx.actions.push(Action::Menus(MenusAction::Players(count)));
        }
    }
    menu::group(ui, "Words");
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
        menu::group(ui, "Panel");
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
