//! One row. Weapon selection belongs to the left dock.
use super::{Mode, open};
use crate::app::{
    Action,
    menus::{MenusAction, OWN, Size, View},
    pieces::Show,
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
const PICTURE: [(&str, &str); 4] = [
    ("Now", "Shows the current HUD with your edits"),
    ("Before", "Shows the HUD as saved. Hold B for a moment"),
    ("Game", "Takes a picture of the paired game's HUD"),
    ("Difference", "Compares Now with the paired game's HUD picture"),
];

fn switch(cx: &mut Cx<'_, '_>, mode: Mode, game: usize) {
    if let Err(why) = open(cx.app, mode, game, None) {
        cx.app.error(format!("Could not open {} HUD: {why}", NAMES[game]));
        cx.app.sandbox_design.failure = Some(why);
    }
}

fn problem(cx: &Cx<'_, '_>) {
    if let Some(detail) = cx.app.sandbox_design.failure.as_ref() {
        bar::next(cx.ui);
        bar::said(cx.ui, "HUD unavailable");
        tips::says(cx.ui, detail);
    }
}

pub(super) fn entry(cx: &mut Cx<'_, '_>) {
    // No selected segment here. The current document may itself be
    // Halo 2 and its player still needs to open the resolved loadout.
    let off = (!cx.app.session.is_open()).then_some("Open a level from the imported games first");
    for (game, name) in NAMES.iter().enumerate() {
        if game > 0 {
            bar::next(cx.ui);
        }
        if Button::new(&format!("hud-source-{game}"), name, HELP[game])
            .key(KEY)
            .off(off)
            .show(cx.ui)
        {
            switch(cx, Mode::Design, game);
        }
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
    let choices = if mode == Mode::Compare { &PICTURE[..2] } else { &PICTURE[..] };
    let views = tabs::switch_width(ui, choices);
    let right = view.natural(ui) + bar::NEXT + views;
    bar::pane_bar(
        ui,
        "hud-sandbox-tools",
        cx.room[0],
        right,
        |end, _| match end {
            bar::End::Left => {
                if let Some(to) = tabs::named(
                    ui,
                    "hud-design-mode",
                    &["sandbox-flow", "sandbox-screens", "hud-design-mode-0"],
                    &[
                        ("Flow", "See where each press leads in the menus"),
                        ("Screens", "See the menu screens"),
                        ("Design", "Edit one HUD"),
                    ],
                    2,
                ) {
                    match to {
                        0 => cx.actions.push(Action::Menus(MenusAction::View(View::Flow))),
                        1 => cx.actions.push(Action::Menus(MenusAction::View(View::Screens))),
                        _ => switch(cx, Mode::Design, game),
                    }
                }
                bar::gap(ui);
                if let Some(selected) = tabs::segmented_tips(ui, &NAMES, &HELP, "hud-games", game) {
                    switch(cx, mode, selected);
                }
                if mode != Mode::Compare {
                    bar::gap(ui);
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
                bar::gap(ui);
                if Button::new("hud-design-mode-1", "Compare…", "Compare this selection with both other HUDs")
                    .key(KEY).show(ui) && mode != Mode::Compare {
                    switch(cx, Mode::Compare, game);
                }
                bar::next(ui);
                if Button::new("hud-weapons", "Weapons…", "Fit the held weapon's picture")
                    .key(KEY).show(ui) && mode != Mode::Weapons {
                    switch(cx, Mode::Weapons, game);
                }
                problem(cx);
            }
            bar::End::Right => {
                let current = cx.app.sandbox_design.picture_view;
                let selected = Show::ALL.iter().position(|&view| view == current).unwrap_or_default();
                let off = super::game_picture::off(cx.app);
                if let Some(to) = tabs::named_choices(ui, "sandbox-picture-view", &[], choices, &[None, None, off, off], selected, None) {
                    super::game_picture::pick(cx.app, Show::ALL[to], to == selected);
                }
                bar::next(ui);
                let pressed = view.show(ui);
                button::fly_out(ui, "hud-view-list", pressed, || view_menu(cx));
            }
        },
    );
}

fn window_controls(ui: &dear_imgui_rs::Ui, app: &mut crate::App, actions: &mut Vec<Action>) {
    let current = app.menus.size;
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
                actions.push(Action::Menus(MenusAction::Size(size)));
            }
        }
    });
    if current == Size::Own {
        let mut width = app.menus.own as f32;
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
            actions.push(Action::Menus(MenusAction::Own(width.round() as u32)));
        }
    }
    if app.menus.window().size[0] > 640 {
        menu::group(ui, "HUD position");
        if let Some(n) = tabs::switch(
            ui,
            "hud-sandbox-position",
            &[
                ("Edges", "Keep pieces at the sides of the window"),
                ("Centred", "Keep pieces inside the central 4:3 frame"),
            ],
            usize::from(app.shapes.centred),
        ) {
            app.shapes.centred = n == 1;
        }
    }
}

fn view_menu(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    window_controls(ui, cx.app, cx.actions);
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
    menu::group(ui, "Design");
    if MenuRow::from_label("Save locally##hud-design-save")
        .icon(Icon::Save)
        .does("Uses these HUDs on the next sandbox build on this computer")
        .key(KEY).show(ui)
    {
        match super::save(cx.app) {
            Ok(()) => cx.app.info("Saved the HUDs on this computer"),
            Err(why) => cx.app.error(format!("Could not save the HUDs: {why}")),
        }
    }
    if MenuRow::from_label("Close Design##hud-leave")
        .icon(Icon::Close)
        .does("Return to the previous document")
        .key(KEY).show(ui)
    {
        super::exit(cx.app);
    }
}

#[test]
fn the_position_switch_appears_for_a_wide_window_and_keeps_its_choice() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([560.0, 440.0], 1.0).unwrap();
    let mut app = crate::App::new();
    let draw = |h: &mut Headless, app: &mut crate::App| {
        let mut actions = Vec::new();
        h.draw(|ui| {
            ui.window("HUD View")
                .position([10.0, 10.0], Condition::Always)
                .size([400.0, 360.0], Condition::Always)
                .build(|| window_controls(ui, app, &mut actions));
        })
        .unwrap();
        for action in actions {
            app.dispatch(action);
        }
    };
    let press = |h: &mut Headless, app: &mut crate::App, id: &str| {
        let ([x0, y0, x1, y1], _) = h.scene.find(id).unwrap();
        for down in [false, true, false] {
            h.mouse([(x0 + x1) / 2.0, (y0 + y1) / 2.0], down);
            draw(h, app);
        }
        draw(h, app);
    };
    app.run_menus(MenusAction::Size(Size::Tv));
    app.shapes.centred = false;
    draw(&mut h, &mut app);
    assert!(h.scene.find("##hud-sandbox-position-1").is_err());
    press(&mut h, &mut app, "##sandbox-size");
    press(&mut h, &mut app, "###menu-21:9");
    assert_eq!(app.menus.window().size, [1120, 480]);
    press(&mut h, &mut app, "##hud-sandbox-position-1");
    assert!(app.shapes.centred);
    assert!(h.scene.find("##hud-sandbox-position-0").is_ok());
    press(&mut h, &mut app, "##hud-sandbox-position-0");
    assert!(!app.shapes.centred);
}
