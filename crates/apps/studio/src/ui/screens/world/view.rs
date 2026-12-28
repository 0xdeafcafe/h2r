//! The right end of the bar over the picture, the same with every tool:
//! where it is seen from, what it shows, and its light.

use dear_imgui_rs::{NumericFormat, SliderFlags};
use scenario_edit::BlockKind;
use scenario_edit::layers::{LayerId, Layers, Preset};
use scenario_edit::marker_view::game_markers::Style;
#[cfg(feature = "native")]
use scenario_edit::native_view::Lighting;

use crate::app::{Action, App};
use crate::app::shortcuts::Command;
use crate::app::world_tool::{WorldTool, WorldViewMenu};
use crate::camera;
use crate::play::engine;
#[cfg(feature = "native")]
use crate::play::{Play, presence::CameraMode};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Combo, Slider};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const VIEW_W: f32 = size::LABEL_W;
const GAME_W: f32 = VIEW_W + crate::ui::kit::tokens::space::WORD;
pub(in crate::ui::screens) const NAV_W: f32 = VIEW_W + bar::DOCUMENT_NEXT + SHOW_W;
pub(in crate::ui::screens) const SHOW_W: f32 = size::VALUE_ROW_INLINE + crate::ui::kit::tokens::space::WORD;
const MODE_W: f32 = SHOW_W;

/// How wide [`light`] is.
pub(in crate::ui::screens) const LIGHT_W: f32 = size::TOOL + bar::DOCUMENT_NEXT + MODE_W;
/// The right end of the bar with Preview as under Show.
pub(super) const WIDTH: f32 = NAV_W + bar::DOCUMENT_GAP + LIGHT_W;

fn compact(app: &App) -> bool {
    matches!(app.world_tool(), WorldTool::Squad | WorldTool::Event | WorldTool::Creature | WorldTool::Building)
}

fn request_from_keys(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    // The browser has no legacy toolbar dispatcher. Resolve the same
    // scene commands here if the window did not already consume them.
    use crate::ui::interact;
    use crate::app::shortcuts;
    let io = ui.io();
    let off = super::playing(cx.app);
    if off.is_none() && (io.key_alt() || io.key_shift()) && !interact::text_active(ui)
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
        && !cx.studio.viewport.modal_active() && !cx.studio.viewport.looking()
        && cx.app.world.view_menu.is_none()
    {
        for chord in interact::pressed(ui) {
            match shortcuts::resolve(interact::context(), chord) {
                Some(Command::Tool("camera")) => request_camera(cx.app),
                Some(Command::Tool("view")) => request_show(cx.app),
                Some(Command::Tool("place")) if !cx.app.world.pieces_asked => {
                    if let Err(why) = cx.app.take_world_tool(crate::app::world_tool::WorldTool::Place) {
                        cx.app.info(why);
                    } else {
                        cx.app.world.pieces_asked = true;
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) fn width(cx: &mut Cx<'_, '_>, round: bool) -> f32 {
    request_from_keys(cx);
    #[cfg(feature = "native")]
    let said = super::said::width(cx.ui, cx.app, cx.room[0]);
    #[cfg(not(feature = "native"))]
    let said = 0.0;
    said + if round {
        GAME_W + bar::DOCUMENT_NEXT + SHOW_W
    } else if compact(cx.app) && cx.app.world.view_menu != Some(WorldViewMenu::Perspective)
        && !cx.ui.is_popup_open("##world-view-list")
    {
        SHOW_W + bar::DOCUMENT_GAP + LIGHT_W
    } else {
        WIDTH
    }
}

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

/// Open Perspective at its button on the next World bar draw.
pub(crate) fn request_camera(app: &mut App) {
    app.world.view_menu = Some(WorldViewMenu::Perspective);
}

/// Open Show at its button on the next World bar draw.
pub(crate) fn request_show(app: &mut App) {
    app.world.view_menu = Some(WorldViewMenu::Show);
}

/// During play, give the player the keys from either camera. The document
/// takes focus before making the request so the game keeps the keys.
#[cfg(feature = "native")]
pub(super) fn play_options(cx: &mut Cx<'_, '_>) -> bool {
    use crate::play::camera::Mode;
    use crate::ui::kit::{button::Button, tabs};

    let ui = cx.ui;
    let cameras = Mode::PLAY;
    let at = cameras.iter().position(|m| *m == cx.app.pairing.view.mode()).unwrap_or(cameras.len());
    let choices = cameras.map(|m| (m.label(), m.does()));
    let selected = bar::centred(ui, size::field(), || {
        tabs::named(ui, "world-play-camera", &["world-play-player", "world-play-editor"], &choices, at)
    });
    if let Some(n) = selected {
        crate::ui::game_view::choose_play_camera(cx.app, cameras[n]);
    }
    bar::gap(ui);
    let off = if !in_play(cx.app) || cx.app.pairing.link.as_deref().is_none_or(|link| !link.paired || link.lab_read_only) {
        Some("Start a game in Studio to take the controls")
    } else if cx.app.pairing.inspect.on {
        Some("Leave Inspect to take the controls")
    } else {
        super::playing(cx.app)
    };
    let take = Button::new("world-play-input", "Take controls", "Play as the Spartan. Press Escape to return to Studio")
        .icon(Icon::Controller).off(off).show(ui);
    if let Some(at) = cx.studio.play.play.status.as_ref().map(|status| &status.at)
        && let Some(rate) = cx.app.pairing.mirror.as_ref().and_then(|stream| stream.tick_rate())
        && rate.is_finite() && rate > 0.0 && at.map.as_deref() == cx.app.session.map_name()
    {
        let seconds = (at.map_ticks as f64 / rate) as u64;
        bar::gap(ui);
        bar::word(ui, &format!("{:02}:{:02}", seconds / 60, seconds % 60));
        if let Some(mode) = match at.mode.as_deref() {
            Some("multiplayer") => Some("Multiplayer"),
            Some("campaign") => Some("Campaign"),
            _ => None,
        } {
            bar::next(ui);
            bar::word(ui, mode);
        }
    }
    take
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, round: bool) {
    let ui = cx.ui;
    #[cfg(feature = "native")]
    if super::said::width(ui, cx.app, cx.room[0]) > 0.0 {
        super::said::tools(cx);
    }
    crate::ui::areas::bsp_menu(ui, cx.app, cx.actions);
    let off = super::playing(cx.app);
    let requested = if off.is_none() { cx.app.world.view_menu.take() } else { None };
    if round || !compact(cx.app) || requested == Some(WorldViewMenu::Perspective) || ui.is_popup_open("##world-view-list") {
        let title = if round { "Game view" } else { "Perspective" };
        let tip = Tip::new(title, "Where the level is seen from, and how the camera moves")
            .key(Bound::Shell(Command::Tool("camera")));
        let perspective = Combo::new("world-view", tip, title, if round { GAME_W } else { VIEW_W })
            .bar().off(off).open(requested == Some(WorldViewMenu::Perspective));
        perspective.list(ui, || {
            if off.is_some() {
                ui.close_current_popup();
                return;
            }
            view_rows(cx, true);
        });
        bar::next(ui);
    }
    show_control(cx, Bound::Shell(Command::Tool("view")), requested == Some(WorldViewMenu::Show));
    if round {
        return;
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
    show_control(cx, Bound::None, requested == Some("view"));
}

/// What the picture of the level shows and marks: every page with that
/// picture has this.
pub(in crate::ui::screens) fn show(cx: &mut Cx<'_, '_>) {
    show_control(cx, Bound::None, false);
}

fn show_control(cx: &mut Cx<'_, '_>, key: Bound, requested: bool) {
    let ui = cx.ui;
    let off = super::playing(cx.app);
    let tip = Tip::new("Show", "What the picture shows of the level, and what it marks").key(key);
    let show = Combo::new("world-show", tip, "Show", SHOW_W).bar().off(off).open(requested);
    show.list(ui, || {
        if off.is_some() {
            ui.close_current_popup();
        } else {
            show_rows(cx);
        }
    });
    // The combo is still the last item when its list is closed. Open it
    // against that item so the drag can continue into the grouped rows.
    if off.is_none() && !ui.is_popup_open("##world-show-list") && layer_actions::placement_drag_over(ui) {
        menu::open_below(ui, "##world-show-list", false);
    }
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

/// The lamp, and which light, as far as the page has the live one.
#[cfg(not(feature = "native"))]
pub(in crate::ui::screens) fn light(cx: &mut Cx<'_, '_>) {
    let off = cx.app.level_art_off();
    let does = "The light the level came with, or its plain colours";
    let lamp = Tool::new("world-light", Icon::Light, "Light", does).switch(cx.app.lit()).key(Bound::Own("Z"));
    if lamp.off(off.as_deref()).show(cx.ui) {
        cx.actions.push(cx.app.other_light());
    }
    bar::next(cx.ui);
    let modes = [engine::Lighting::Retail, engine::Lighting::Dynamic];
    let words = ["Retail", "Evolve"];
    let not_yet = cx.app.live_light_off();
    let chosen = usize::from(cx.app.pairing.engine.lighting_shown() == modes[1]);
    // What is drawn is said, not what was chosen.
    let on = if not_yet.is_some() { 0 } else { chosen };
    let tip = Tip::new("Lighting", "Lights the level as it shipped, or with Evolve");
    let off = off.or(not_yet).or_else(|| (!cx.app.lit()).then(|| "The light is off: press the lamp first".to_owned()));
    if let Some(n) = Combo::new("world-lighting", tip, words[on], MODE_W).bar().off(off.as_deref()).choose(cx.ui, &words, on) {
        cx.app.pairing.engine.choose_lighting(modes[n]);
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
    }
    #[cfg(feature = "native")]
    follow_rows(cx);
    menu::rule(ui);
    let speed_tip = Tip::new("Flying speed", "How fast the free camera flies, in world units a second");
    menu::sub(ui, "view-speed", speed_tip.name, speed_tip.does, None, || {
        let now = cx.app.fly_speed();
        for speed in SPEEDS.into_iter().filter(|s| (camera::MIN_SPEED..=camera::MAX_SPEED).contains(s)) {
            if MenuRow::new(&format!("speed-{speed}"), &format!("{speed} units a second"))
                .does("Sets the camera's flying speed")
                .radio(speed == now)
                .show(ui)
            {
                cx.actions.push(Action::SetFlySpeed(speed));
            }
        }
        let mut speed = now;
        menu::rule(ui);
        if Slider::typed(
            ui, "##fly-speed", speed_tip, &mut speed, ui.content_region_avail()[0],
            [camera::MIN_SPEED, camera::MAX_SPEED],
            NumericFormat::new("%.1f u/s").expect("a valid float format"),
            SliderFlags::LOGARITHMIC | SliderFlags::ALWAYS_CLAMP,
        ) {
            cx.actions.push(Action::SetFlySpeed(speed));
        }
    });
    let fov_tip = Tip::new("Field of view", "Camera lens across a 4:3 view. 70 degrees is the game's own");
    menu::sub(ui, "view-fov", fov_tip.name, fov_tip.does, None, || {
        let now = cx.app.camera_fov();
        for fov in FOVS.into_iter().filter(|f| (camera::MIN_FOV..=camera::MAX_FOV).contains(f)) {
            if MenuRow::new(&format!("fov-{fov}"), &format!("{fov}\u{b0}"))
                .does("Sets the camera's field of view")
                .radio(fov == now)
                .show(ui)
            {
                cx.actions.push(Action::SetCameraFov(fov));
            }
        }
        let mut fov = now;
        menu::rule(ui);
        if Slider::typed(
            ui, "##camera-fov", fov_tip, &mut fov, ui.content_region_avail()[0],
            [camera::MIN_FOV, camera::MAX_FOV],
            NumericFormat::new("%.0f°").expect("a valid float format"),
            SliderFlags::ALWAYS_CLAMP,
        ) {
            cx.actions.push(Action::SetCameraFov(fov));
        }
    });
}

/// Whether Studio's own game is running a round.
#[cfg(feature = "native")]
pub(crate) fn in_play(app: &App) -> bool {
    !app.pairing.held
        && app.pairing.link.as_deref().and_then(|l| l.own.as_ref()).is_some_and(|own| own.running)
}

/// A game is linked and played, this computer's or another's.
#[cfg(feature = "native")]
fn game_runs(app: &App) -> bool {
    !app.pairing.held && app.pairing.link.as_deref().is_some_and(|link| link.paired)
}

/// A connected game's stream can carry a player or game camera to follow.
#[cfg(feature = "native")]
fn follow_rows(cx: &mut Cx<'_, '_>) {
    let app = &mut *cx.app;
    if app.pairing.held || app.pairing.shown.is_none()
        || app.pairing.link.as_deref().is_some_and(|link| link.own.is_some())
    {
        return;
    }
    const DOES: [&str; 4] = [
        "Moves only with your mouse and keys",
        "Keeps the player in the middle, and turns with your mouse",
        "Looks out of the player's head",
        "Moves exactly as the running game's own camera does",
    ];
    let ui = cx.ui;
    menu::rule(ui);
    menu::sub(ui, "view-follow", "Follow", "Chooses whose view to see in the connected game", None, || {
        let modes = CameraMode::ALL;
        let words = modes.map(CameraMode::label);
        let at = modes.iter().position(|m| *m == app.pairing.camera.mode).unwrap_or(0);
        if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &words, &DOES, "camera-mode", at)
            && let Err(why) = Play::set_camera_mode(app, modes[i])
        {
            app.error(why);
        }
    });
}

/// What the picture is asked to mark most.
fn often() -> [(&'static str, &'static str, Vec<LayerId>); 8] {
    [
        ("Player starts", "Where players come into the game", vec![LayerId::SpawnPoints]),
        ("Flags and goals", "Flags, hills and the other places a game type uses", vec![LayerId::Flags]),
        ("Volumes", "The boxes scripts and rules read", LayerId::VOLUMES.to_vec()),
        ("Lights", "Every light of the level", vec![LayerId::Placement(BlockKind::LightFixtures)]),
        ("Sounds", "Where the level's sounds come from", vec![LayerId::Placement(BlockKind::SoundScenery)]),
        ("Collision", "What players and shots meet", vec![LayerId::LevelCollision]),
        ("Walkable ground", "Where a bot can walk", vec![LayerId::BotNav]),
        ("Weapons and vehicles", "Mark respawn places and times", vec![LayerId::NetgameItems]),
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

pub(super) fn show_rows(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    #[cfg(feature = "native")]
    if !in_play(cx.app) {
        let does = "Plays the level as this game has it, or the file the original Xbox gets. Our build of the original's code, not the console itself";
        menu::sub(ui, "world-plays-as", "Preview as", does, None, || {
            let _preview = ui.push_id("view-preview-as");
            crate::ui::play_as::rows(ui, cx.app);
        });
        menu::rule(ui);
    }
    if compact(cx.app) {
        menu::sub(ui, "world-view", "Perspective", "Change the camera and how it moves", None, || view_rows(cx, true));
    }
    let mut layers = cx.app.layers.clone();
    if MenuRow::new("show-names", "Names").does("Writes its name beside everything marked").check(layers.all_labels).show(ui) {
        layers.all_labels = !layers.all_labels;
    }
    #[cfg(feature = "native")]
    if game_runs(cx.app) {
        let on = layers.marked(LayerId::Live);
        if MenuRow::new("show-live", "Things in the running game").does("Marks what is in the game now, over the level").check(on).show(ui) {
            flip(&mut layers, &[LayerId::Live]);
        }
    }
    for (n, (words, does, ids)) in often().into_iter().enumerate() {
        let on = ids.iter().any(|id| layers.marked(*id));
        let tip = if let [id] = ids.as_slice() {
            format!("{does}. {}", layer_actions::row_tip(cx, &layers, *id))
        } else {
            does.to_owned()
        };
        if MenuRow::new(&format!("show-often-{n}"), words).does(&tip).check(on).show(ui) {
            flip(&mut layers, &ids);
        }
        if let [id] = ids.as_slice() {
            layer_actions::row_actions(cx, &mut layers, *id);
        }
    }
    #[cfg(feature = "native")]
    super::said::rows(cx);
    menu::rule(ui);
    menu::sub(ui, "show-preset", "Show for", "Shows and marks what one kind of work needs", None, || {
        for preset in Preset::ALL {
            if MenuRow::new(&format!("preset-{}", preset.id()), preset.label()).does(layer_actions::preset_does(preset)).show(ui) {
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
                let tip = layer_actions::row_tip(cx, &layers, id);
                if MenuRow::new(&format!("show-{}", id.id()), id.label()).does(&tip).check(layers.marked(id)).show(ui) {
                    flip(&mut layers, &[id]);
                }
                layer_actions::row_actions(cx, &mut layers, id);
            }
        });
    }
    menu::sub(ui, "show-drawing", "Drawing", "How the picture draws the level and its marks", None, || {
        #[cfg(feature = "native")]
        crate::ui::layers::shading(cx);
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

mod layer_actions {
    //! Layer actions shared by Show's grouped rows and their context menus.

    use dear_imgui_rs::Ui;
    use scenario_edit::layers::{LayerId, Layers, Preset};

    use crate::app::interact::{Payload, Target};
    use crate::theme::{self, icon};
    use crate::ui::kit::menu::rich::{self, MenuItem};
    use crate::ui::kit::popup_anchor;
    use crate::ui::{interact, shell::Cx};

    pub(super) fn placement_drag_over(ui: &Ui) -> bool {
        interact::dragging_over(ui, |p| matches!(p, Payload::Placements(_)))
    }

    pub(super) fn preset_does(preset: Preset) -> &'static str {
        match preset {
            Preset::Art => "Shows the level, sky, fog and objects, with no markers",
            Preset::Gameplay => "Shows the level with every marker, spawn, flag and volume over it",
            Preset::Function => "Shows the gameplay markers, and what each near object is set to do",
            Preset::Collision => "Shows what players and shots hit, and where a player dies",
            Preset::Navigation => "Shows where the AI and the bots can walk",
            Preset::Playtest => "Shows what the playtests found, over the ground the bots walk on",
            Preset::Everything => "Shows every layer at once",
        }
    }

    fn is_solo(layers: &Layers, id: LayerId) -> bool {
        let Some(kind) = id.solo_kind() else { return false };
        layers.solo().and_then(LayerId::solo_kind) == Some(kind)
    }

    pub(super) fn row_tip(cx: &Cx<'_, '_>, layers: &Layers, id: LayerId) -> String {
        let count = match id {
            LayerId::Placement(kind) => cx.app.session.scenario().map(|s| s.block(kind).len()),
            LayerId::Volume(kind) => cx.app.session.volumes().map(|v| v.count(kind)),
            LayerId::Markers => Some(cx.app.session.markers().len()),
            LayerId::SpawnPoints => cx.app.session.scenario().map(|s| s.block(scenario_edit::BlockKind::StartingLocations).len()),
            LayerId::Flags => cx.app.session.scenario().map(|s| s.block(scenario_edit::BlockKind::NetgameFlags).len()),
            _ => None,
        };
        let count = count.map_or_else(|| id.label().to_string(), |n| format!("{n} in the level"));
        if is_solo(layers, id) {
            format!("{count}. Right-click or use the menu key to exit Solo")
        } else if id.solo_kind().is_some() {
            format!("{count}. Right-click or use the menu key for Solo")
        } else {
            count
        }
    }

    #[derive(Clone, Copy)]
    enum LayerAction {
        Solo,
        TogglePlacements,
    }

    /// Attach the placement drop and row menu to the kit row just drawn.
    pub(super) fn row_actions(cx: &mut Cx<'_, '_>, layers: &mut Layers, id: LayerId) {
        let ui = cx.ui;
        cx.actions.extend(interact::drop_target(
            ui,
            |payload| matches!(payload, Payload::Placements(_)).then_some(Target::Layer(id)),
            |payload, target| cx.app.drop_check(payload, target),
        ));

        if id.solo_kind().is_none() {
            return;
        }
        let solo_id = format!("solo-{}", id.id());
        let Some(_menu) = popup_anchor::context_menu(ui, &solo_id) else { return };
        let active = is_solo(layers, id);
        let (words, does) = if active {
            ("Exit Solo", "Restore the layer switches you were using")
        } else {
            ("Solo", "Show only this kind's marks and pick targets")
        };
        let mut rows = vec![MenuItem::new(LayerAction::Solo, solo_id, icon::FOCUS, words, does).row()];
        // A placement row in Show ticks its marks. The old View switch also
        // controls whether the placements themselves are drawn.
        if let LayerId::Placement(kind) = id {
            let (glyph, colour) = theme::type_glyph::placement(kind);
            rows.push(
                MenuItem::new(LayerAction::TogglePlacements, id.id(), glyph, "Show placements", "Draws these placements in the picture")
                    .colour(colour)
                    .switch(layers.visible(id))
                    .row(),
            );
        }
        match rich::rich_rows(ui, &rows, false) {
            Some(LayerAction::Solo) => layers.set_solo((!active).then_some(id)),
            Some(LayerAction::TogglePlacements) => {
                layers.set_solo(None);
                layers.set(id, !layers.visible(id));
            }
            None => {}
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use scenario_edit::BlockKind;

        #[test]
        fn solo_is_active_on_both_rows_for_the_same_kind() {
            let mut layers = Layers::default();
            layers.set_solo(Some(LayerId::Placement(BlockKind::StartingLocations)));
            assert!(is_solo(&layers, LayerId::SpawnPoints));
            assert!(!is_solo(&layers, LayerId::Flags));
            assert!(!is_solo(&layers, LayerId::Structure));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dear_imgui_rs::Key;
    use crate::app::world_tool::WorldTool;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::play::testing::Temp;
    use crate::script::{Button, Step};
    use crate::ui::screens::world::tests::window;

    fn world(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = Temp::new(name);
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(dir.map("example")));
        let mut h = window(&mut app, WorldTool::Move);
        test(&mut h, &mut app);
    }

    fn click(h: &mut Headless, app: &mut App, part: &str, button: Button) {
        h.step(app, &Step::Click(part.into(), button)).unwrap();
    }

    fn option_key(h: &mut Headless, app: &mut App, key: Key) {
        h.step(app, &Step::Move("win:screen-world".into())).unwrap();
        h.hold(Key::ModAlt, true);
        h.step(app, &Step::Key(key, 1)).unwrap();
        h.hold(Key::ModAlt, false);
        h.step(app, &Step::Wait(3)).unwrap();
    }

    #[test]
    fn option_c_opens_perspective_and_its_top_row_turns_the_view() {
        world("world-perspective-request", |h, app| {
            assert!(h.scene.find("###menu-view-top").is_err());
            option_key(h, app, Key::C);
            assert!(app.world.view_menu.is_none());
            click(h, app, "###menu-view-top", Button::Left);
            let cam = app.session.camera();
            assert_eq!(Some((cam.yaw, cam.pitch)), camera::axis_pose("top"));
            assert_eq!(app.world_tool(), WorldTool::Move);
            assert!(h.scene.find("###menu-view-top").is_err());
        });
    }

    #[test]
    fn option_v_opens_show_where_solo_and_exit_restore_the_marks() {
        world("world-show-solo", |h, app| {
            let starts = "###menu-show-often-0";
            let flags = "###menu-show-often-1";
            let solo = "###solo-spawn_points";
            option_key(h, app, Key::V);
            assert!(app.world.view_menu.is_none());
            click(h, app, flags, Button::Left);
            assert!(app.layers.marked(LayerId::Flags));
            assert!(!app.layers.marked(LayerId::SpawnPoints));

            click(h, app, starts, Button::Right);
            click(h, app, solo, Button::Left);
            assert_eq!(app.layers.solo(), Some(LayerId::SpawnPoints));
            assert!(app.layers.marked(LayerId::SpawnPoints));
            assert!(!app.layers.marked(LayerId::Flags));

            click(h, app, starts, Button::Right);
            assert!(h.scene.find("Exit Solo###solo-spawn_points").is_ok());
            click(h, app, solo, Button::Left);
            assert_eq!(app.layers.solo(), None);
            assert!(app.layers.marked(LayerId::Flags));
            assert!(!app.layers.marked(LayerId::SpawnPoints));
        });
    }

    #[test]
    fn show_can_hide_placements_and_keep_their_mark_setting() {
        world("world-show-placements", |h, app| {
            let lights = "###menu-show-often-3";
            let placements = "Show placements###light_fixtures";
            let layer = LayerId::Placement(BlockKind::LightFixtures);
            click(h, app, "tools-world>###world-show", Button::Left);
            click(h, app, lights, Button::Left);
            assert!(app.layers.visible(layer));
            assert!(app.layers.marked(layer));

            click(h, app, lights, Button::Right);
            click(h, app, placements, Button::Left);
            assert!(!app.layers.visible(layer));
            assert!(app.layers.marks().any(|id| id == layer));
            click(h, app, placements, Button::Left);
            assert!(app.layers.visible(layer));
            assert!(app.layers.marked(layer));
        });
    }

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
