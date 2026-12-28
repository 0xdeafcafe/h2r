//! The right end of the bar over the picture, the same with every tool:
//! where it is seen from, what it shows, and its light.

use scenario_edit::BlockKind;
use scenario_edit::layers::{LayerId, Layers, Preset};
use scenario_edit::marker_view::game_markers::Style;
#[cfg(feature = "native")]
use scenario_edit::native_view::Lighting;

use crate::app::Action;
use crate::app::shortcuts::Command;
use crate::camera;
#[cfg(feature = "native")]
use crate::play::camera::Mode;
#[cfg(feature = "native")]
use crate::play::engine;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const VIEW_W: f32 = 100.0;
pub(in crate::ui::screens) const NAV_W: f32 = VIEW_W + bar::NEXT + SHOW_W;
pub(in crate::ui::screens) const SHOW_W: f32 = 68.0;
const MODE_W: f32 = 72.0;
/// The switch between this game and the original.
#[cfg(feature = "native")]
const AS_W: f32 = 104.0;

/// How wide [`light`] is.
#[cfg(feature = "native")]
pub(in crate::ui::screens) const LIGHT_W: f32 = size::TOOL + bar::NEXT + MODE_W;
#[cfg(not(feature = "native"))]
pub(in crate::ui::screens) const LIGHT_W: f32 = size::TOOL;
/// How much more room the preview switch takes when it has its own field.
#[cfg(feature = "native")]
pub(super) const PREVIEW_W: f32 = bar::NEXT + AS_W;
/// The right end of the bar with Preview as under View.
pub(super) const WIDTH: f32 = NAV_W + bar::GAP + LIGHT_W;

/// The ways to look at the level: the word, `App::look_from`'s axis and the
/// side it is seen from.
const SIDES: [(&str, &str, &str); 5] = [
    ("Top", "top", "Looks straight down"),
    ("North", "+y", "Looks at it from the north"),
    ("South", "-y", "Looks at it from the south"),
    ("East", "+x", "Looks at it from the east"),
    ("West", "-x", "Looks at it from the west"),
];

/// How fast the camera flies, and how wide it sees, as the menu offers
/// them.
const SPEEDS: [f32; 6] = [2.0, 5.0, 10.0, 25.0, 60.0, 150.0];
const FOVS: [f32; 5] = [50.0, 60.0, 70.0, 85.0, 100.0];

pub(super) fn draw(cx: &mut Cx<'_, '_>, #[cfg(feature = "native")] separate_preview: bool) {
    let ui = cx.ui;
    crate::ui::areas::bsp_menu(ui, cx.app, cx.actions);
    let tip = Tip::new("View", "Where the level is seen from, and how the camera moves");
    Combo::new("world-view", tip, "Perspective", VIEW_W).bar().list(ui, || {
        view_rows(cx, true);
        #[cfg(feature = "native")]
        if !separate_preview {
            menu::rule(ui);
            menu::sub(ui, "view-preview-as", "Preview as", "Plays the level as this game has it, or the file the original Xbox gets", None, || {
                crate::ui::play_as::rows(ui, cx.app);
            });
        }
    });
    bar::next(ui);
    show(cx);
    #[cfg(feature = "native")]
    if separate_preview {
        bar::next(ui);
        let tip = Tip::new("Preview as", "Plays the level as this game has it, or the file the original Xbox gets")
            .note("Our build of the original's code, not the console itself");
        let shown = cx.app.plays_as().label();
        Combo::new("world-plays-as", tip, shown, AS_W).bar().list(ui, || crate::ui::play_as::rows(ui, cx.app));
    }
    bar::gap(ui);
    light(cx);
}

/// Read-only levels share camera movement and layer controls with World.
pub(in crate::ui::screens) fn navigation(cx: &mut Cx<'_, '_>, requested: Option<&str>) {
    let ui = cx.ui;
    let tip = Tip::new("View", "Where the level is seen from, and how the camera moves");
    Combo::new("world-view", tip, "Perspective", VIEW_W).bar().open(requested == Some("camera")).list(ui, || view_rows(cx, false));
    bar::next(ui);
    show_menu(cx, requested == Some("view"));
}

/// What the picture of the level shows and marks: every page with that
/// picture has this.
pub(in crate::ui::screens) fn show(cx: &mut Cx<'_, '_>) {
    show_menu(cx, false);
}

fn show_menu(cx: &mut Cx<'_, '_>, requested: bool) {
    let ui = cx.ui;
    let tip = Tip::new("Show", "What the picture shows of the level, and what it marks");
    Combo::new("world-show", tip, "Show", SHOW_W).bar().open(requested).list(ui, || show_rows(cx));
}

/// The lamp, and which light.
#[cfg(feature = "native")]
pub(in crate::ui::screens) fn light(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let lit = cx.app.lighting == Lighting::Game;
    let does = "The game's light, or the level's plain colours";
    if Tool::new("world-light", Icon::Light, "Light", does).switch(lit).key(Bound::Own("Z")).show(ui) {
        cx.actions.push(cx.app.other_light());
    }
    bar::next(ui);
    let modes = [engine::Lighting::Retail, engine::Lighting::Dynamic];
    let words = ["Retail", "Evolve"];
    let on = usize::from(cx.app.pairing.engine.lighting_shown() == modes[1]);
    let tip = Tip::new("Lighting", "Lights the level as it shipped, or with Evolve");
    let off = if cx.app.xbox_plays() {
        Some("The game plays the Xbox file, lit as the original lights it")
    } else {
        (!lit).then_some("The light is off: press the lamp first")
    };
    if let Some(n) = Combo::new("world-lighting", tip, words[on], MODE_W).bar().off(off).choose(ui, &words, on) {
        cx.app.pairing.engine.choose_lighting(modes[n]);
    }
}

/// The lamp alone: the browser has one light.
#[cfg(not(feature = "native"))]
pub(in crate::ui::screens) fn light(cx: &mut Cx<'_, '_>) {
    let off = cx.app.level_art_off();
    let does = "The light the level came with, or its plain colours";
    let lamp = Tool::new("world-light", Icon::Light, "Light", does).switch(cx.app.lit()).key(Bound::Own("Z"));
    if lamp.off(off.as_deref()).show(cx.ui) {
        cx.actions.push(cx.app.other_light());
    }
}

fn view_rows(cx: &mut Cx<'_, '_>, editable: bool) {
    let ui = cx.ui;
    for (words, axis, does) in SIDES {
        if MenuRow::new(&format!("view-{axis}"), words).does(does).show(ui) {
            cx.app.look_from(axis);
        }
    }
    menu::rule(ui);
    if MenuRow::new("view-all", "Show the whole level").does("Moves back until all of it is in the picture").key(Bound::Shell(Command::FrameAll)).show(ui) {
        cx.actions.push(Action::FrameAll);
    }
    let off = (super::parts::count(cx.app) == 0).then_some("Select something first");
    if MenuRow::new("view-selected", "Go to what is selected").does("Brings it to the middle of the picture").key(Bound::Shell(Command::Frame)).off(off).show(ui) {
        cx.actions.push(Action::FocusSelected);
    }
    if editable {
        menu::rule(ui);
        let off = cx.app.picture_off();
        if MenuRow::new("view-picture", "Use it as the level's picture\u{2026}").does("Frames the picture the game lists the level by").off(off).show(ui) {
            cx.actions.push(Action::LevelPicture);
        }
        #[cfg(feature = "native")]
        played_rows(cx);
    }
    menu::rule(ui);
    menu::sub(ui, "view-speed", "Flying speed", "How fast the camera flies", None, || {
        let now = cx.app.fly_speed();
        for speed in SPEEDS.into_iter().filter(|s| (camera::MIN_SPEED..=camera::MAX_SPEED).contains(s)) {
            if MenuRow::new(&format!("speed-{speed}"), &format!("{speed} units a second")).radio(speed == now).show(ui) {
                cx.actions.push(Action::SetFlySpeed(speed));
            }
        }
    });
    menu::sub(ui, "view-fov", "Field of view", "How wide the camera sees", None, || {
        let now = cx.app.camera_fov();
        for fov in FOVS.into_iter().filter(|f| (camera::MIN_FOV..=camera::MAX_FOV).contains(f)) {
            if MenuRow::new(&format!("fov-{fov}"), &format!("{fov}\u{b0}")).radio(fov == now).show(ui) {
                cx.actions.push(Action::SetCameraFov(fov));
            }
        }
    });
}

/// Whose eyes the picture is seen with while the level is played, and who
/// has the controller over it.
#[cfg(feature = "native")]
fn played_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    if !crate::ui::toolbar::in_play(cx.app) {
        return;
    }
    menu::rule(ui);
    menu::group(ui, "While you play");
    let now = cx.app.pairing.view.mode();
    let off = cx.app.pairing.input.captured().then_some("The game has the mouse and the keys: press Escape first");
    for mode in Mode::PLAY {
        let does = match mode {
            Mode::Player => "What the player sees. Click the picture to play",
            _ => "Flies round the level while the game runs",
        };
        if MenuRow::new(&format!("view-play-{}", mode.name()), mode.label()).does(does).radio(mode == now).off(off).show(ui) && mode != now {
            cx.app.pairing.view.choose(mode, None);
        }
    }
    let Some(game) = crate::pads::shared(cx.app) else { return };
    menu::rule(ui);
    for (id, words, does, on) in [
        ("view-pad-camera", "Controller flies the camera", "Menu or Options on it gives it to the game", !game),
        ("view-pad-game", "Controller plays the game", "Menu or Options on it takes it back", game),
    ] {
        if MenuRow::new(id, words).does(does).radio(on).show(ui) && !on {
            cx.actions.push(Action::HandOverController);
        }
    }
}

/// What the picture is asked to mark most.
fn often() -> [(&'static str, &'static str, Vec<LayerId>); 7] {
    [
        ("Player starts", "Where players come into the game", vec![LayerId::SpawnPoints]),
        ("Flags and goals", "Flags, hills and the other places a game type uses", vec![LayerId::Flags]),
        ("Volumes", "The boxes scripts and rules read", LayerId::VOLUMES.to_vec()),
        ("Lights", "Every light of the level", vec![LayerId::Placement(BlockKind::LightFixtures)]),
        ("Sounds", "Where the level's sounds come from", vec![LayerId::Placement(BlockKind::SoundScenery)]),
        ("Collision", "What players and shots meet", vec![LayerId::LevelCollision]),
        ("Walkable ground", "Where a bot can walk", vec![LayerId::BotNav]),
    ]
}

/// The state one press of a row leaves.
fn flip(layers: &mut Layers, ids: &[LayerId]) {
    let on = ids.iter().any(|id| layers.marked(*id));
    layers.set_solo(None);
    for id in ids {
        layers.set_mark(*id, !on);
    }
}

fn show_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut layers = cx.app.layers.clone();
    if MenuRow::new("show-names", "Names").does("Writes its name beside everything marked").check(layers.all_labels).show(ui) {
        layers.all_labels = !layers.all_labels;
    }
    for (n, (words, does, ids)) in often().into_iter().enumerate() {
        let on = ids.iter().any(|id| layers.marked(*id));
        if MenuRow::new(&format!("show-often-{n}"), words).does(does).check(on).show(ui) {
            flip(&mut layers, &ids);
        }
    }
    menu::rule(ui);
    menu::sub(ui, "show-preset", "Show for", "Shows and marks what one kind of work needs", None, || {
        for preset in Preset::ALL {
            if MenuRow::new(&format!("preset-{}", preset.id()), preset.label()).show(ui) {
                layers.apply(preset);
            }
        }
    });
    let mut groups: Vec<&'static str> = Vec::new();
    for id in LayerId::all() {
        if !groups.contains(&id.group()) {
            groups.push(id.group());
        }
    }
    for group in groups {
        menu::sub(ui, &format!("show-{group}"), group, "Each of its kinds on its own", None, || {
            for id in LayerId::all().filter(|id| id.group() == group) {
                if MenuRow::new(&format!("show-{}", id.id()), id.label()).check(layers.marked(id)).show(ui) {
                    flip(&mut layers, &[id]);
                }
            }
        });
    }
    menu::sub(ui, "show-drawing", "Drawing", "How the picture draws what it marks", None, || {
        for (id, words, does, on) in [
            ("show-xray", "Marks through walls", "Draws the marks over what hides them", &mut layers.xray),
            ("show-glass", "Glass and other see-through faces", "Draws them, or leaves them out", &mut layers.transparent_geometry),
            ("show-plane", "Building grid", "The grid a block-out is drawn on", &mut layers.construction_grid),
            ("show-edges", "Block-out edges", "Lines along a block-out's edges", &mut layers.blockout_edges),
        ] {
            if MenuRow::new(id, words).does(does).check(*on).show(ui) {
                *on = !*on;
            }
        }
        let in_game = layers.area_style == Style::InGame;
        let does = "Hills, goals and zones as the game draws them, or as outlines";
        if MenuRow::new("show-areas", "Areas as in the game").does(does).check(in_game).show(ui) {
            layers.area_style = if in_game { Style::Simple } else { Style::InGame };
        }
        let app = &mut *cx.app;
        // A plan is the native build's.
        #[cfg(feature = "native")]
        {
            if app.plan.plan.is_some() || app.blockout.map().and_then(|m| app.plan.draft_of(m)).is_some() {
                let show = &mut app.plan.show;
                if MenuRow::new("show-plan", "Plan").does("The marks a block-out may be made from").check(*show).show(ui) {
                    *show = !*show;
                }
            }
        }
        let guides = &mut app.blockout.show_gauges;
        if MenuRow::new("show-guides", "Size guides").does("A player and a vehicle beside a block-out, for its size").check(*guides).show(ui) {
            *guides = !*guides;
        }
    });
    if layers != cx.app.layers {
        cx.actions.push(Action::SetLayers(layers));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_of_show_marks_all_it_names_and_a_second_press_takes_them_off() {
        let mut layers = Layers::default();
        for (words, _, ids) in often() {
            flip(&mut layers, &ids);
            assert!(ids.iter().all(|id| layers.marked(*id)), "{words} on");
            flip(&mut layers, &ids);
            assert!(!ids.iter().any(|id| layers.marked(*id)), "{words} off");
        }
    }

    #[test]
    fn every_side_is_one_the_camera_can_stand_at() {
        for (words, axis, _) in SIDES {
            assert!(camera::axis_pose(axis).is_some(), "{words}");
        }
    }
}
