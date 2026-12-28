//! Our settings, one [`Def`] each (docs/formats/settings/settings-menu.md, docs/hooking/hooks/feature-engine.md
//! "Settings"). The file keys and environment variables are the ones the
//! hand-written settings used before the `settings` crate, so an existing
//! `settings.toml` and existing launch scripts keep working.

use std::path::Path;

use settings::{Apply, Choice, Def, Flag, Kind, Menu, Problem, Scope, Store, Tier, Unit, Value};

/// The retail first-person field of view, in degrees.
pub const FOV_RETAIL: i64 = 70;

pub static FOV: Def = Def {
    key: "graphics.fov",
    label: "Field of View",
    help: "First-person horizontal field of view in degrees. 70 is the game's own; \
           0 means 70. The row steps 70 to 120 by 5; the file and H2_FOV take 30 to 150.",
    kind: Kind::Int {
        valid: 30..=150,
        steps: &[70, 75, 80, 85, 90, 95, 100, 105, 110, 115, 120],
        unit: Unit::Degrees,
    },
    default: Value::Int(FOV_RETAIL),
    env: Some("H2_FOV"),
    flag: None,
    aliases: &[("0", Value::Int(FOV_RETAIL))],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::View,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 30,
    }),
};

pub static FPS: Def = Def {
    key: "graphics.fps",
    label: "Frame Rate",
    help: "How often the window presents: 30 (the game's own), 60, 120 or uncapped. \
           A change applies at the window's next turn.",
    kind: Kind::Choice(&[
        Choice {
            value: 30,
            name: "30",
            label: "30",
        },
        Choice {
            value: 60,
            name: "60",
            label: "60",
        },
        Choice {
            value: 120,
            name: "120",
            label: "120",
        },
        Choice {
            value: 0,
            name: "uncapped",
            label: "Uncapped",
        },
    ]),
    default: Value::Int(30),
    env: Some("H2_FPS"),
    flag: Some("--fps"),
    aliases: &[("unlimited", Value::Int(0)), ("max", Value::Int(0))],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 20,
    }),
};

/// The guest's back buffer: always 640x480. Halo 2's 480p mode is an
/// upscale and its widescreen is anamorphic 640x480 (docs/engine/native-render/post/high-resolution.md
/// "Terms" and "Prior art"), so no video mode changes it.
pub const GUEST_FRAME: (u32, u32) = (640, 480);

pub const LEGACY_SCALE: settings::LegacyScale = settings::LegacyScale {
    key: "graphics.render_scale",
    env: "H2_RENDER_SCALE",
    frame: GUEST_FRAME,
    max: gfx::external::MAX_SCALE,
};

pub static RESOLUTION: Def = Def {
    key: "graphics.resolution",
    label: "Resolution",
    help: "Native follows the window in pixels. Fullscreen Native uses up to 4K pixels. Pick a size to fix the resolution.",
    kind: Kind::Resolution(LEGACY_SCALE),
    default: Value::Int(0),
    env: Some("H2_RESOLUTION"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 10,
    }),
};

/// Resolution for headless graphics paths that have no settings store.
pub fn resolution_from_env() -> Result<settings::Resolution, String> {
    let vars = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    if let Some(v) = vars("H2_RESOLUTION") {
        return settings::Resolution::parse(&v)
            .ok_or_else(|| format!("H2_RESOLUTION={v:?}: expected {}", RESOLUTION.expected()));
    }
    match vars(LEGACY_SCALE.env) {
        Some(v) => LEGACY_SCALE
            .parse(&v)
            .map_err(|e| format!("{}={v:?}: {e}", LEGACY_SCALE.env)),
        None => Ok(settings::Resolution::Native),
    }
}

pub const HUD_PINNED: u32 = 1;

pub static HUD_POSITION: Def = Def {
    key: "graphics.hud_position",
    label: "HUD Position",
    help: "Centered keeps the HUD in the middle safe area. Pinned keeps edge and corner indicators near the edges of the screen.",
    kind: Kind::Choice(&[
        Choice {
            value: 0,
            name: "centered",
            label: "Centered",
        },
        Choice {
            value: HUD_PINNED as i64,
            name: "pinned",
            label: "Pinned",
        },
    ]),
    default: Value::Int(HUD_PINNED as i64),
    env: Some("H2_HUD_POSITION"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::View,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 40,
    }),
};

/// The distance choices use half units. Highest is a separate selection.
pub const LOD_HIGHEST: u32 = 9;
pub static LOD_DISTANCE: Def = Def {
    key: "graphics.lod_distance",
    label: "LOD Distance",
    help: "How far detail reaches before it pops in. Model detail follows the rendering resolution: 1x matches it, Highest picks the finest at any distance. From 1.5x up, objects and foliage also draw out to farther distances (up to 4x and 2x). Retail is the original game.",
    kind: Kind::Choice(&[
        Choice { value: 0, name: "retail", label: "Retail" },
        Choice { value: 1, name: "0.5", label: "0.5x" },
        Choice { value: 2, name: "1.0", label: "1x" },
        Choice { value: 3, name: "1.5", label: "1.5x" },
        Choice { value: 4, name: "2.0", label: "2x" },
        Choice { value: 6, name: "3.0", label: "3x" },
        Choice { value: 8, name: "4.0", label: "4x" },
        Choice { value: LOD_HIGHEST as i64, name: "highest", label: "Highest" },
    ]),
    default: Value::Int(LOD_HIGHEST as i64),
    env: Some("H2_LOD_DISTANCE"),
    flag: None,
    aliases: &[
        ("1", Value::Int(2)), ("2", Value::Int(4)),
        ("3", Value::Int(6)), ("4", Value::Int(8)),
    ],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::View,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 50,
    }),
};

/// Convert one pixel of the guest's projected size to output pixels for LOD.
pub fn lod_pixel_multiplier(output_height: u32, half_units: u32) -> f32 {
    if half_units == 0 {
        return 1.0;
    }
    (output_height as f32 / GUEST_FRAME.1 as f32) * (half_units as f32 * 0.5)
}

pub static PAD_SPEAKER: Def = Def {
    key: "pad_speaker.enabled",
    label: "Controller Speaker",
    help: "Play the sounds the controller-speaker routes pick on a DualSense's \
           speaker (docs/platform/audio/playstation-audio.md). H2_PAD_SPEAKER may also name a \
           routes file; its `enabled` decides.",
    kind: Kind::Bool,
    default: Value::Bool(true),
    env: Some("H2_PAD_SPEAKER"),
    flag: None,
    aliases: &[],
    parse_env: Some(pad_speaker_env),
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen (`video_screen::model`).
    menu: None,
};

pub static PAD_LIGHTBAR: Def = Def {
    key: "controls.lightbar",
    label: "Lightbar",
    help: "Match each PlayStation controller's lightbar to its player's team or primary armour colour.",
    kind: Kind::Bool,
    default: Value::Bool(true),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen (video_screen::model).
    menu: None,
};

pub static PAD_MUTE: Def = Def {
    key: "voice.mute_button",
    label: "Mute Button",
    help: "A DualSense's mute button mutes the microphone and its LED shows it. \
           A change reaches the controller thread at once; off unmutes and puts the LED out.",
    kind: Kind::Bool,
    default: Value::Bool(true),
    env: Some("H2_PAD_MUTE"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "voice",
        order: 90,
    }),
};

pub static STEAM_SPEAKER: Def = Def {
    key: "steam_pad.speaker",
    label: "Steam Pad Speaker",
    help: "With no DualSense speaker, a Steam Controller's trackpads buzz the pitch \
           and loudness of the sounds the controller-speaker routes pick, as haptics \
           (docs/platform/input/steam-controller.md). Controller Speaker must be on too. \
           Off by default: the speakers already play these sounds, so the buzz \
           arrives as a late second copy.",
    kind: Kind::Bool,
    default: Value::Bool(false),
    env: Some("H2_STEAM_SPEAKER"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen (`video_screen::model`).
    menu: None,
};

pub static STEAM_SENSITIVITY: Def = Def {
    key: "steam_pad.sensitivity",
    label: "Trackpad Aim",
    help: "How far the Steam Controller's right trackpad turns you for a swipe, \
           1 to 10; 5 is the default.",
    kind: Kind::Int {
        valid: 1..=10,
        steps: &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        unit: Unit::Plain,
    },
    default: Value::Int(5),
    env: Some("H2_STEAM_SENSITIVITY"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen (`video_screen::model`).
    menu: None,
};

/// The values of [`STEAM_LEFT_PAD`].
pub const LEFT_PAD_DPAD: i64 = 0;
pub const LEFT_PAD_STICK: i64 = 1;

pub static STEAM_LEFT_PAD: Def = Def {
    key: "steam_pad.left_pad",
    label: "Left Trackpad",
    help: "The Steam Controller's left trackpad: the d-pad when clicked, or a \
           second left stick (the controller's own stick still works).",
    kind: Kind::Choice(&[
        Choice {
            value: LEFT_PAD_DPAD,
            name: "dpad",
            label: "D-Pad",
        },
        Choice {
            value: LEFT_PAD_STICK,
            name: "stick",
            label: "Stick",
        },
    ]),
    default: Value::Int(LEFT_PAD_DPAD),
    env: Some("H2_STEAM_LEFT_PAD"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen (`video_screen::model`).
    menu: None,
};

/// The Steam Controller tuning the settings in `store` give, kept current
/// as they change.
pub fn steam_tuning(store: &Store) -> input::steam_pad::SteamTuning {
    let tuning = input::steam_pad::SteamTuning::new(
        left_pad_mode(store.handle::<i64>(STEAM_LEFT_PAD.key).get()),
        store
            .handle::<i64>(STEAM_SENSITIVITY.key)
            .get()
            .clamp(1, 10) as u8,
        store.handle::<bool>(STEAM_SPEAKER.key).get(),
    );
    let t = tuning.clone();
    store.on_change(STEAM_LEFT_PAD.key, move |v| {
        t.set_left_pad(left_pad_mode(v.as_int().unwrap_or(LEFT_PAD_DPAD)))
    });
    let t = tuning.clone();
    store.on_change(STEAM_SENSITIVITY.key, move |v| {
        t.set_sensitivity(v.as_int().unwrap_or(5).clamp(1, 10) as u8)
    });
    let t = tuning.clone();
    store.on_change(STEAM_SPEAKER.key, move |v| {
        t.set_speaker(v.as_bool().unwrap_or(true))
    });
    tuning
}

fn left_pad_mode(v: i64) -> input::trackpad::LeftPadMode {
    if v == LEFT_PAD_STICK {
        input::trackpad::LeftPadMode::Stick
    } else {
        input::trackpad::LeftPadMode::Dpad
    }
}

/// The values of [`LIVE_VISIBILITY`], as `live_glue` hands them to the HLE.
pub const VISIBILITY_PUBLIC: i64 = 0;
pub const VISIBILITY_FRIENDS: i64 = 1;
pub const VISIBILITY_INVITE: i64 = 2;

pub static LIVE_VISIBILITY: Def = Def {
    key: "live.visibility",
    label: "Game Visibility",
    help: "Who finds the Live games you host in the Custom Game Browser and on the \
           web: everyone, your friends, or nobody (invitations only). Invitations \
           work in all three. Changing it updates an open lobby at once \
           (docs/live/live-custom-games.md).",
    kind: Kind::Choice(&[
        Choice {
            value: VISIBILITY_PUBLIC,
            name: "public",
            label: "Public",
        },
        Choice {
            value: VISIBILITY_FRIENDS,
            name: "friends",
            label: "Friends Only",
        },
        Choice {
            value: VISIBILITY_INVITE,
            name: "invite",
            label: "Invite Only",
        },
    ]),
    default: Value::Int(VISIBILITY_PUBLIC),
    env: Some("H2_LIVE_VISIBILITY"),
    flag: None,
    aliases: &[
        ("everyone", Value::Int(VISIBILITY_PUBLIC)),
        ("private", Value::Int(VISIBILITY_INVITE)),
    ],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is the Live party lobby's (`live_glue`), not a screen of ours.
    menu: None,
};

/// The VR world scale as a percentage (100 is the game's 3.048 m a world
/// unit); above 100 the world looks bigger. Applied by
/// [`crate::render_glue::render_options`]; `vr.scale.set` sets it for
/// the run.
pub static VR_WORLD_SCALE: Def = Def {
    key: "vr.world_scale",
    label: "VR World Scale",
    help: "How big the world looks in a headset, in percent. 100 is the game's \
           own; above 100 the world looks bigger (a smaller eye separation and \
           less head and hand travel in the world), below it smaller. 50 to 200. \
           Live; the agent API's vr.scale.set tunes it while you play.",
    kind: Kind::Int {
        valid: 50..=200,
        steps: &[50, 75, 100, 125, 150, 175, 200],
        unit: Unit::Plain,
    },
    default: Value::Int(100),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::View,
    tier: Tier::User,
    menu: None,
};

/// The values of [`VR_ON_HEADSET`].
pub const VR_ON_HEADSET_ASK: i64 = 0;
pub const VR_ON_HEADSET_ALWAYS: i64 = 1;
pub const VR_ON_HEADSET_NEVER: i64 = 2;

/// What a controller press in the h2 Quest app (a headset on USB, the app
/// open) does while the game runs (`crate::vr_headset`, docs/extensions/game/vr-head-look.md, "Switching
/// from `h2 play`"): ask with the "Switch to VR?" dialog, switch with no
/// question, or nothing. The dialog's "Always switch" and
/// "Don't ask again" set it; its Display row sets it back.
pub static VR_ON_HEADSET: Def = Def {
    key: "vr.on_headset",
    label: "VR Headset",
    help: "What a controller press in the h2 Quest app does while the game \
           runs: Ask (the default) offers to switch to VR, Always switches \
           with no question, Never does nothing. Needs adb.",
    kind: Kind::Choice(&[
        Choice {
            value: VR_ON_HEADSET_ASK,
            name: "ask",
            label: "Ask",
        },
        Choice {
            value: VR_ON_HEADSET_ALWAYS,
            name: "always",
            label: "Always Switch",
        },
        Choice {
            value: VR_ON_HEADSET_NEVER,
            name: "never",
            label: "Never",
        },
    ]),
    default: Value::Int(VR_ON_HEADSET_ASK),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 60,
    }),
};

/// The most players a co-op campaign over Live takes, one per console
/// (`crate::coop_probe`, docs/live/coop/live-coop.md section 12). Only the host's
/// value counts: it lifts the session's, the lobby's and the start's
/// limits to it. 16 (the engine's own) without the setting.
pub static COOP_MAX_PLAYERS: Def = Def {
    key: "coop.max_players",
    label: "Co-op Players",
    help: "The most players a co-op campaign you host over Xbox Live takes, one \
           per console: up to 16 (the engine's own), 2 (the game's) when lowered. \
           Above 2 is experimental: players 3 and up start beside the others and \
           the levels' scripts only know two players \
           (docs/live/coop/live-coop.md section 13). Applies at the next launch.",
    kind: Kind::Int {
        valid: 2..=16,
        steps: &[2, 3, 4, 8, 16],
        unit: Unit::Plain,
    },
    default: Value::Int(16),
    env: Some("H2_COOP_MAX_PLAYERS"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Restart,
    scope: Scope::Sim,
    tier: Tier::User,
    menu: None,
};

/// [`COOP_MAX_PLAYERS`] in `store`, held to 2 to 16.
pub fn coop_max_players(store: &Store) -> u32 {
    match store.get(COOP_MAX_PLAYERS.key) {
        Some(Value::Int(n)) => crate::coop_probe::clamp_players(n),
        _ => crate::coop_probe::CEILING,
    }
}

/// Whether a co-op campaign this console hosts over Xbox Live lets a friend
/// join while it runs, and so starts with the host alone
/// (docs/live/coop/live-coop-join.md 13.4 and 14).
pub static COOP_JOIN_IN_PROGRESS: Def = Def {
    key: "coop.join_in_progress",
    label: "Join In Progress",
    help: "A friend can join a co-op campaign you host while it runs, so you can \
           start alone: the game holds for a second or two while it sends them \
           where everyone is, and nobody goes back to a checkpoint. Off, joining \
           waits for the next level (docs/live/coop/live-coop.md section 14).",
    kind: Kind::Bool,
    default: Value::Bool(true),
    env: Some("H2_COOP_JOIN_IN_PROGRESS"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Sim,
    tier: Tier::User,
    menu: None,
};

/// Presentation on a synchronous co-op guest. The host always uses its local camera.
pub static COOP_LOOK_PREDICTION: Def = Def {
    key: "coop.look_prediction",
    label: "Co-op Look Prediction",
    help: "Draw your pending turns while waiting for a co-op host's updates.",
    kind: Kind::Bool,
    default: Value::Bool(true),
    env: Some("H2_COOP_LOOK_PREDICTION"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::View,
    tier: Tier::User,
    menu: None,
};

/// [`COOP_JOIN_IN_PROGRESS`] in `store`.
pub fn coop_join_in_progress(store: &Store) -> bool {
    !matches!(
        store.get(COOP_JOIN_IN_PROGRESS.key),
        Some(Value::Bool(false))
    )
}

/// How strong the weapons' aim assist is (crate::aim_assist,
/// docs/extensions/game/aim-assist.md). Campaign reads it at each map load.
pub static AIM_ASSIST: Def = Def {
    key: "controls.aim_assist",
    label: "Aim Assist",
    help: "How strongly the crosshair is pulled to and held on targets. Auto is Strong \
           while the on-screen touch controls show and the game's own otherwise; Strong and \
           Very strong widen the weapons' aim cone and pull. Campaign changes apply at the next map \
           load. Local multiplayer touch input uses the setting during play (docs/extensions/game/aim-assist.md).",
    kind: Kind::Choice(&[
        Choice {
            value: crate::aim_assist::SETTING_AUTO,
            name: "auto",
            label: "Auto",
        },
        Choice {
            value: crate::aim_assist::SETTING_DEFAULT,
            name: "default",
            label: "Default",
        },
        Choice {
            value: crate::aim_assist::SETTING_STRONG,
            name: "strong",
            label: "Strong",
        },
        Choice {
            value: crate::aim_assist::SETTING_VERY_STRONG,
            name: "very_strong",
            label: "Very Strong",
        },
    ]),
    default: Value::Int(crate::aim_assist::SETTING_AUTO),
    env: Some("H2_AIM_ASSIST"),
    flag: None,
    aliases: &[
        ("retail", Value::Int(crate::aim_assist::SETTING_DEFAULT)),
        (
            "very-strong",
            Value::Int(crate::aim_assist::SETTING_VERY_STRONG),
        ),
    ],
    parse_env: None,
    // Campaign reads the handle at map load. Multiplayer touch reads it live.
    apply: Apply::Live,
    scope: Scope::Sim,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "controls",
        order: 60,
    }),
};

/// The iOS touch controls' rows (`input::touch`, docs/apps/h2host/ios.md). On
/// the Controls screen on iOS, in place of the Steam Controller's
/// (`video_screen::Switches`); read live by `h2host`.
pub static TOUCH_LOOK: Def = Def {
    key: "touch.look",
    label: "Touch Look Speed",
    help: "How fast a drag on the right side of the screen turns you, 1 to 10; 5 \
           is the default.",
    kind: Kind::Int {
        valid: 1..=10,
        steps: &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        unit: Unit::Plain,
    },
    default: Value::Int(5),
    env: Some("H2_TOUCH_LOOK"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen on iOS (`video_screen::model`).
    menu: None,
};

/// The values of [`TOUCH_CROUCH`].
pub const TOUCH_CROUCH_TOGGLE: i64 = 0;
pub const TOUCH_CROUCH_HOLD: i64 = 1;

pub static TOUCH_CROUCH: Def = Def {
    key: "touch.crouch",
    label: "Touch Crouch",
    help: "The on-screen Crouch button: a tap crouches and the next stands \
           (Toggle), or crouched only while held (Hold).",
    kind: Kind::Choice(&[
        Choice {
            value: TOUCH_CROUCH_TOGGLE,
            name: "toggle",
            label: "Toggle",
        },
        Choice {
            value: TOUCH_CROUCH_HOLD,
            name: "hold",
            label: "Hold",
        },
    ]),
    default: Value::Int(TOUCH_CROUCH_TOGGLE),
    env: Some("H2_TOUCH_CROUCH"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen on iOS (`video_screen::model`).
    menu: None,
};

pub static TOUCH_GYRO: Def = Def {
    key: "touch.gyro",
    label: "Gyro Aim",
    help: "Aim by turning the device as well as by dragging: 0 is off, 1 to 10 \
           the speed (5 is the default speed).",
    kind: Kind::Int {
        valid: 0..=10,
        steps: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        unit: Unit::Plain,
    },
    default: Value::Int(0),
    env: Some("H2_TOUCH_GYRO"),
    flag: None,
    aliases: &[("off", Value::Int(0))],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen on iOS (`video_screen::model`).
    menu: None,
};

/// Look Acceleration for direct touch look (`input::touch_look::accel_gain`):
/// 0 to 10, 5 the default (1.0).
pub static TOUCH_ACCEL: Def = Def {
    key: "touch.look_accel",
    label: "Look Acceleration",
    help: "How much farther a fast drag turns than a slow one: 0 is none (every \
           drag turns the same per point), 5 the default, 10 the most.",
    kind: Kind::Int {
        valid: 0..=10,
        steps: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        unit: Unit::Plain,
    },
    default: Value::Int(5),
    env: Some("H2_TOUCH_LOOK_ACCEL"),
    flag: None,
    aliases: &[("off", Value::Int(0))],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen on iOS (`video_screen::model`).
    menu: None,
};

/// Touch Auto Fire: the touch controls pull the trigger while the reticle is
/// red over an enemy (`input::touch_layout::fire_mode`).
pub static TOUCH_AUTO_FIRE: Def = Def {
    key: "touch.auto_fire",
    label: "Touch Auto Fire",
    help: "Fire by itself while the reticle is red over an enemy, so both thumbs \
           can move and aim. Semi-automatic weapons fire at their own rate; the \
           sword never lunges by itself.",
    kind: Kind::Bool,
    default: Value::Bool(false),
    env: Some("H2_TOUCH_AUTO_FIRE"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    // Its row is on the Controls screen on iOS (`video_screen::model`).
    menu: None,
};

/// [`GAME_SANDBOX`]'s values and each axis's: the level's own game, then
/// each sandbox of the set (docs/games/h1/asset-store.md, "Settings").
pub const SANDBOX_NATIVE: i64 = 0;
pub const SANDBOX_HALO1: i64 = 1;
pub const SANDBOX_HALO2: i64 = 2;
pub const SANDBOX_HALO3: i64 = 3;
/// [`GAME_SANDBOX`] only: the seven axes differ ([`GAME_SANDBOX_HUD`] and
/// the rest); multiplayer only.
pub const SANDBOX_CUSTOM: i64 = 4;
/// Take this campaign choice from the campaign sandbox.
pub const SANDBOX_FOLLOW: i64 = 5;
/// A partial content port, offered only for Weapons and Player axes.
/// Values 4 (Custom) and 5 (Use All) retain their saved meanings.
pub const SANDBOX_CAMPAIGN_EVOLVED: i64 = 6;

pub(crate) const AXIS_CHOICES: &[Choice] = &[
    Choice {
        value: SANDBOX_NATIVE,
        name: "native",
        label: "Native",
    },
    Choice {
        value: SANDBOX_HALO1,
        name: "halo1",
        label: "Halo 1",
    },
    Choice {
        value: SANDBOX_HALO2,
        name: "halo2",
        label: "Halo 2",
    },
    Choice {
        value: SANDBOX_HALO3,
        name: "halo3",
        label: "Halo 3",
    },
];

/// The supported source-tuned content choices, without offering a full
/// gameplay, HUD, vehicle or AI conversion.
pub(crate) const CONTENT_AXIS_CHOICES: &[Choice] = &[
    AXIS_CHOICES[0],
    AXIS_CHOICES[1],
    AXIS_CHOICES[2],
    AXIS_CHOICES[3],
    Choice {
        value: SANDBOX_CAMPAIGN_EVOLVED,
        name: "campaign-evolved",
        label: "Campaign Evolved tuning",
    },
];

pub(crate) const PRESET_CHOICES: &[Choice] = &[
    AXIS_CHOICES[0],
    AXIS_CHOICES[1],
    AXIS_CHOICES[2],
    AXIS_CHOICES[3],
    Choice {
        value: SANDBOX_CUSTOM,
        name: "custom",
        label: "Custom",
    },
];

const CAMPAIGN_CHOICES: &[Choice] = &[
    Choice {
        value: SANDBOX_FOLLOW,
        name: "sandbox",
        label: "Use All",
    },
    AXIS_CHOICES[0],
    AXIS_CHOICES[1],
    AXIS_CHOICES[2],
    AXIS_CHOICES[3],
];

const CAMPAIGN_CONTENT_CHOICES: &[Choice] = &[
    CAMPAIGN_CHOICES[0],
    CONTENT_AXIS_CHOICES[0],
    CONTENT_AXIS_CHOICES[1],
    CONTENT_AXIS_CHOICES[2],
    CONTENT_AXIS_CHOICES[3],
    CONTENT_AXIS_CHOICES[4],
];

/// The sandbox a level loads in, as a preset: `native` (its own game's), a
/// sandbox id of the set (`halo1`, `halo2`, `halo3`), or `custom` (the seven
/// axes differ). Choosing a preset sets every axis to it; changing an axis
/// sets the preset to the axes' common value, or `custom`
/// (`crate::sandbox::install`). The id in force is the axes' mix
/// (`crate::sandbox`), which the vfs level backend reads at each open; the
/// "All" row of the Sandbox pages (`crate::h1_options`) sets it. The
/// debug menu's Settings > Sandbox page lists it too, under the action that
/// reloads the running level in it (`sandbox.apply`).
pub static GAME_SANDBOX: Def = Def {
    key: "game.sandbox",
    label: "All",
    help: "Set all multiplayer options to one game. Native uses the map's game. Custom means the choices differ.",
    kind: Kind::Choice(PRESET_CHOICES),
    default: Value::Int(SANDBOX_NATIVE),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Sim,
    tier: Tier::User,
    // On the pregame screens (crate::h1_options), not in Settings: it is
    // chosen per game.
    menu: None,
};

/// [`GAME_SANDBOX_PHYSICS`]'s choices: the same games, with the level's own
/// said in full.
pub(crate) const PHYSICS_CHOICES: &[Choice] = &[
    Choice { label: "The level's own", ..AXIS_CHOICES[0] },
    AXIS_CHOICES[1],
    AXIS_CHOICES[2],
    AXIS_CHOICES[3],
];

macro_rules! sandbox_axis {
    ($name:ident, $key:literal, $label:literal, $help:literal, $where:literal) => {
        sandbox_axis!($name, $key, $label, $help, $where, AXIS_CHOICES);
    };
    ($name:ident, $key:literal, $label:literal, $help:literal, $where:literal, $choices:expr) => {
        #[doc = $help]
        pub static $name: Def = Def {
            key: $key,
            label: $label,
            help: concat!(
                $help,
                " Native keeps the level's own game's. Installed choices swap in their \
                 content. Chosen on ", $where, "; applies at the level's \
                 next load, or at once with the debug menu's Apply to this game \
                 (docs/games/h1/asset-store.md)."
            ),
            kind: Kind::Choice($choices),
            default: Value::Int(SANDBOX_NATIVE),
            env: None,
            flag: None,
            aliases: &[],
            parse_env: None,
            apply: Apply::Live,
            scope: Scope::Sim,
            tier: Tier::User,
            menu: None,
        };
    };
}

sandbox_axis!(
    GAME_SANDBOX_HUD,
    "game.sandbox.hud",
    "HUD",
    "Which game's HUD style, HUD alarms and announcer a level plays with.",
    "a multiplayer game's Sandbox Options page"
);
sandbox_axis!(
    GAME_SANDBOX_WEAPONS,
    "game.sandbox.weapons",
    "Weapons",
    "Which game's weapons, equipment, grenades and first-person arms a level plays with. Campaign Evolved tuning uses source weapon numbers with borrowed host assets.",
    "a multiplayer game's Sandbox Options page",
    CONTENT_AXIS_CHOICES
);
sandbox_axis!(
    GAME_SANDBOX_VEHICLES,
    "game.sandbox.vehicles",
    "Vehicles",
    "Which game's vehicles a level plays with.",
    "a multiplayer game's Sandbox Options page"
);
sandbox_axis!(
    GAME_SANDBOX_BIPEDS,
    "game.sandbox.bipeds",
    "Player",
    "Which game's player units a level plays with. Campaign Evolved tuning uses source player numbers with a borrowed host body.",
    "a multiplayer game's Sandbox Options page",
    CONTENT_AXIS_CHOICES
);
sandbox_axis!(
    GAME_SANDBOX_MULTIPLAYER_CHARACTERS,
    "game.sandbox.multiplayer.characters",
    "AI Characters",
    "Which game's AI characters a multiplayer level uses.",
    "a multiplayer game's Sandbox Options page"
);
sandbox_axis!(
    GAME_SANDBOX_GAMEPLAY,
    "game.sandbox.gameplay",
    "Gameplay",
    "Whose damage and health rules a level plays with: Halo 1's (health has no body regeneration, with health packs and a health meter), Halo 2's or Halo 3's (shields with recharging health).",
    "a game's Sandbox page"
);
sandbox_axis!(
    GAME_SANDBOX_CAMPAIGN,
    "game.sandbox.campaign",
    "All",
    "The default game for campaign options.",
    "the campaign's Sandbox page"
);

macro_rules! campaign_axis {
    ($name:ident, $key:literal, $label:literal, $source:literal) => {
        campaign_axis!($name, $key, $label, $source, CAMPAIGN_CHOICES);
    };
    ($name:ident, $key:literal, $label:literal, $source:literal, $choices:expr) => {
        pub static $name: Def = Def {
            key: $key,
            label: $label,
            help: concat!(
                "Choose which game's ", $source, " a campaign uses. Use All follows the ",
                "campaign default. Native uses the level's own game. Applies at the next level load."
            ),
            kind: Kind::Choice($choices),
            default: Value::Int(SANDBOX_FOLLOW),
            env: None,
            flag: None,
            aliases: &[],
            parse_env: None,
            apply: Apply::Live,
            scope: Scope::Sim,
            tier: Tier::User,
            menu: None,
        };
    };
}

campaign_axis!(
    GAME_SANDBOX_CHARACTERS,
    "game.sandbox.characters",
    "AI Characters",
    "AI characters"
);
campaign_axis!(
    GAME_SANDBOX_CAMPAIGN_HUD,
    "game.sandbox.campaign.hud",
    "HUD",
    "HUD"
);
campaign_axis!(
    GAME_SANDBOX_CAMPAIGN_WEAPONS,
    "game.sandbox.campaign.weapons",
    "Weapons",
    "weapons and equipment",
    CAMPAIGN_CONTENT_CHOICES
);
campaign_axis!(
    GAME_SANDBOX_CAMPAIGN_VEHICLES,
    "game.sandbox.campaign.vehicles",
    "Vehicles",
    "vehicles"
);
campaign_axis!(
    GAME_SANDBOX_CAMPAIGN_BIPEDS,
    "game.sandbox.campaign.bipeds",
    "Player Bipeds",
    "player units",
    CAMPAIGN_CONTENT_CHOICES
);
campaign_axis!(
    GAME_SANDBOX_CAMPAIGN_GAMEPLAY,
    "game.sandbox.campaign.gameplay",
    "Gameplay",
    "damage and health rules"
);

/// How everything in a match moves (`vfs::level_map::Mix::physics`,
/// docs/games/h1/physics.md, "One physics for the match"). One value for
/// the campaign and multiplayer; every page that shows it shows this one.
pub static GAME_SANDBOX_PHYSICS: Def = Def {
    key: "game.sandbox.physics",
    label: "Physics",
    help: "How everything moves: players, AI, every vehicle, thrown grenades, \
           loose objects, jumps and falls, in the campaign and in multiplayer, \
           whichever game each thing comes from. Native is the level's own \
           game's. Halo 3 is Halo 3's own movement; its vehicles drive as \
           Halo 2's for now, apart from the Hornet and the Chopper. \
           Applies at the level's \
           next load, or at once with the debug menu's Apply to this game \
           (docs/games/h1/asset-store.md).",
    kind: Kind::Choice(PHYSICS_CHOICES),
    default: Value::Int(SANDBOX_NATIVE),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Sim,
    tier: Tier::User,
    menu: None,
};

/// The seven axes the `game.sandbox` preset covers, in id order
/// (`vfs::level_map::Mix::AXES`).
pub static SANDBOX_AXES: [&Def; 7] = [
    &GAME_SANDBOX_HUD,
    &GAME_SANDBOX_WEAPONS,
    &GAME_SANDBOX_VEHICLES,
    &GAME_SANDBOX_BIPEDS,
    &GAME_SANDBOX_GAMEPLAY,
    &GAME_SANDBOX_MULTIPLAYER_CHARACTERS,
    &GAME_SANDBOX_PHYSICS,
];

/// Every setting in mixed sandbox id order, including the campaign choices.
pub static SANDBOX_ALL: [&Def; vfs::level_map::Mix::AXES.len()] = [
    &GAME_SANDBOX_HUD,
    &GAME_SANDBOX_WEAPONS,
    &GAME_SANDBOX_VEHICLES,
    &GAME_SANDBOX_BIPEDS,
    &GAME_SANDBOX_GAMEPLAY,
    &GAME_SANDBOX_CAMPAIGN,
    &GAME_SANDBOX_CHARACTERS,
    &GAME_SANDBOX_CAMPAIGN_HUD,
    &GAME_SANDBOX_CAMPAIGN_WEAPONS,
    &GAME_SANDBOX_CAMPAIGN_VEHICLES,
    &GAME_SANDBOX_CAMPAIGN_BIPEDS,
    &GAME_SANDBOX_CAMPAIGN_GAMEPLAY,
    &GAME_SANDBOX_MULTIPLAYER_CHARACTERS,
    &GAME_SANDBOX_PHYSICS,
];

fn choice_name(def: &Def, store: &Store) -> &'static str {
    let Kind::Choice(choices) = def.kind else {
        unreachable!("a choice")
    };
    let v = store.get(def.key).unwrap_or(def.default);
    choices
        .iter()
        .find(|c| Value::Int(c.value) == v)
        .map_or(choices[0].name, |c| c.name)
}

/// The preset [`GAME_SANDBOX`] names in `store`: `native`, `halo1`,
/// `halo2`, `halo3` or `custom`.
pub fn game_sandbox(store: &Store) -> &'static str {
    choice_name(&GAME_SANDBOX, store)
}

/// Resolve inherited options against the campaign preset before serializing the mix.
pub fn sandbox_mix(store: &Store) -> vfs::level_map::Mix {
    let campaign = choice_name(&GAME_SANDBOX_CAMPAIGN, store);
    let gameplay = choice_name(&GAME_SANDBOX_GAMEPLAY, store);
    let bipeds = choice_name(&GAME_SANDBOX_BIPEDS, store);
    let effective = |def: &Def| match choice_name(def, store) {
        "sandbox" => campaign,
        id => id,
    };
    let different = |def: &Def, base: &str| {
        let id = effective(def);
        (id != base).then(|| id.to_owned())
    };
    vfs::level_map::Mix {
        hud: choice_name(&GAME_SANDBOX_HUD, store).to_owned(),
        weapons: choice_name(&GAME_SANDBOX_WEAPONS, store).to_owned(),
        vehicles: choice_name(&GAME_SANDBOX_VEHICLES, store).to_owned(),
        bipeds: bipeds.to_owned(),
        multiplayer_characters: different(&GAME_SANDBOX_MULTIPLAYER_CHARACTERS, bipeds),
        gameplay: gameplay.to_owned(),
        campaign: campaign.to_owned(),
        characters: effective(&GAME_SANDBOX_CHARACTERS).to_owned(),
        campaign_overrides: vfs::level_map::CampaignOverrides {
            hud: different(&GAME_SANDBOX_CAMPAIGN_HUD, campaign),
            weapons: different(&GAME_SANDBOX_CAMPAIGN_WEAPONS, campaign),
            vehicles: different(&GAME_SANDBOX_CAMPAIGN_VEHICLES, campaign),
            bipeds: different(&GAME_SANDBOX_CAMPAIGN_BIPEDS, campaign),
            gameplay: different(&GAME_SANDBOX_CAMPAIGN_GAMEPLAY, gameplay),
        },
        physics: choice_name(&GAME_SANDBOX_PHYSICS, store).to_owned(),
    }
}

/// The sandbox id the axes of `store` name: a plain id when they agree, else
/// a mix id (`vfs::level_map::Mix::id`).
pub fn sandbox_id(store: &Store) -> String {
    sandbox_mix(store).id()
}

/// Whether the superbounce HUD's tutorial steps have been seen
/// (docs/live/superbounce/superbounce.md, "The superbounce game type").
/// `superbounce_hud` sets it when the last step closes; `false` shows the
/// steps again the next time a game starts, and
/// `H2_SUPERBOUNCE_TUTORIAL=1` shows them whatever it says.
pub static SUPERBOUNCE_TUTORIAL_SEEN: Def = Def {
    key: "superbounce.tutorial_seen",
    label: "Superbounce Tutorial Seen",
    help: "The superbounce HUD's four tutorial steps have been shown to the end. \
           Set it to false to see them again.",
    kind: Kind::Bool,
    default: Value::Bool(false),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::Diagnostic,
    menu: None,
};

/// The superbounce fall assist, opt in (docs/live/superbounce/superbounce.md, "Hold X:
/// the fall assist"): holding X in the air steers the player onto a
/// strip. Off, nothing steers and nothing on the map or the HUD asks for
/// X. Its row is on the Controls screen (`video_screen::model`);
/// `superbounce_assist` reads it live.
pub static SUPERBOUNCE_FALL_ASSIST: Def = Def {
    key: "superbounce.fall_assist",
    label: "Fall Assist",
    help: "Superbounce: hold X while falling and the stick is steered so you \
           land on the strip. Off by default.",
    kind: Kind::Bool,
    default: Value::Bool(false),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "controls",
        order: 70,
    }),
};

/// `H2_SUPERBOUNCE_TUTORIAL=1` shows the superbounce tutorial steps even
/// when [`SUPERBOUNCE_TUTORIAL_SEEN`] is set.
pub const SUPERBOUNCE_TUTORIAL_ENV: &str = "H2_SUPERBOUNCE_TUTORIAL";

/// Whether the superbounce tutorial shows this run: never seen, or forced
/// by `env` (the value of [`SUPERBOUNCE_TUTORIAL_ENV`]).
pub fn superbounce_tutorial_shows(seen: bool, env: Option<&str>) -> bool {
    !seen || env.is_some_and(|v| v.trim() == "1")
}

/// A Clanker brain plays `player.0`, the local human seat, through the pad
/// tap, as `player.bot {"on": true}` turns it on
/// (docs/extensions/agent/agent-api-sim.md, "`player.bot`: a Clanker plays the
/// player's seat"): for a lab run that starts with it on (`h2 play --set
/// player.bot=true`). `player_bot` follows it live; a real press hands
/// the seat back. Host scope: what it changes is the pad, which a film
/// records, so a film never lends it to its playback.
pub static PLAYER_BOT: Def = Def {
    key: "player.bot",
    label: "Clanker Plays For You",
    help: "A Clanker brain plays your seat in multiplayer games, for benchmarks and \
           spectating. Any press on your pad takes it back.",
    kind: Kind::Bool,
    default: Value::Bool(false),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::Diagnostic,
    menu: None,
};

/// Skip every skippable cutscene as it starts, as a player's accept
/// press (A) skips it: for agents' gameplay checks and lab runs that should
/// not sit through intros (`h2 play --set game.skip_cutscenes=true`,
/// `H2_SKIP_CUTSCENES=1`). `engine::cinematic_skip` asks for the skip
/// after each tick's scripts (docs/extensions/agent/agent-api-input.md,
/// "`cinematic`: play a cutscene"). Sim scope: it changes what the game
/// runs, so a film keeps it.
pub static SKIP_CUTSCENES: Def = Def {
    key: "game.skip_cutscenes",
    label: "Skip Cutscenes",
    help: "Skip every cutscene that a press of A could skip, as soon as its \
           checkpoint is written. For agents and lab runs.",
    kind: Kind::Bool,
    default: Value::Bool(false),
    env: Some("H2_SKIP_CUTSCENES"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Sim,
    tier: Tier::Diagnostic,
    menu: None,
};

/// [`SKIP_CUTSCENES`] in `store`.
pub fn skip_cutscenes(store: &Store) -> bool {
    matches!(store.get(SKIP_CUTSCENES.key), Some(Value::Bool(true)))
}

/// [`BAKE_MEMORY`]'s choices, by `light_bake::Memory`'s names.
const BAKE_MEMORY_CHOICES: &[Choice] = &[
    Choice {
        value: 0,
        name: "low",
        label: "Low",
    },
    Choice {
        value: 1,
        name: "balanced",
        label: "Balanced",
    },
    Choice {
        value: 2,
        name: "high",
        label: "High",
    },
];

/// How much a lightmap bake holds at once: the memory profile
/// `h2 lighting lightmaps` bakes under when no `--memory` is given
/// (docs/engine/native-render/lighting/gpu-paths.md, "Memory profiles"),
/// and so the rebake `h2 play` runs. Every profile bakes the same bundle.
pub static BAKE_MEMORY: Def = Def {
    key: "lighting.bake_memory",
    label: "Lightmap Bake Memory",
    help: "How much memory a lightmap bake may hold. Low keeps one 384 MiB group of \
           pages and runs its steps in turn; Balanced and High hold larger groups and \
           overlap the steps, for a faster bake on more memory. Every choice bakes the \
           same lightmaps. `h2 lighting lightmaps --memory` overrides it.",
    kind: Kind::Choice(BAKE_MEMORY_CHOICES),
    default: Value::Int(1),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::Advanced,
    menu: None,
};

/// [`BAKE_MEMORY`] in `store`, by name (`low`, `balanced`, `high`).
pub fn bake_memory(store: &Store) -> &'static str {
    let value = match store.get(BAKE_MEMORY.key) {
        Some(Value::Int(v)) => v,
        _ => 1,
    };
    BAKE_MEMORY_CHOICES
        .iter()
        .find(|c| c.value == value)
        .map_or("balanced", |c| c.name)
}

/// Whether the game imports, from launch and in the background, the own
/// lighting of each converted level whose import for its state is missing
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Rebuild at
/// launch"). Retail maps are never rebaked: each draws the lightmaps it
/// ships. Off by default: nothing is planned at launch. Turned off while a
/// rebuild runs stops the import under way (it carries on when turned on
/// again or at the next launch).
pub static BACKGROUND_REBUILD: Def = Def {
    key: "lighting.background_rebuild",
    label: "Rebuild Lighting in the Background",
    help: "Imports the lighting of converted levels in the background, from \
           launch: every converted level whose imported lighting is missing \
           or out of date. Retail maps always show the lightmaps they ship. \
           Off (the default) imports nothing on its own; turned off while it \
           runs, the import under way stops.",
    kind: Kind::Choice(&[
        Choice {
            value: 1,
            name: "on",
            label: "On",
        },
        Choice {
            value: 0,
            name: "off",
            label: "Off",
        },
    ]),
    default: Value::Int(0),
    env: Some("H2_LIGHTING_BACKGROUND_REBUILD"),
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 70,
    }),
};

/// [`BACKGROUND_REBUILD`] in `store`: on unless it is Off, its default.
pub fn background_rebuild(store: &Store) -> bool {
    store.get(BACKGROUND_REBUILD.key).is_some_and(|v| v != Value::Int(0))
}

/// Lightning's flash softened, for people a flash can harm
/// (docs/engine/native-render/post/weather.md, "Soften flashes"): it swells
/// and goes once, a quarter as bright (`native_render::falling::soften_flashes`).
pub static SOFTEN_FLASHES: Def = Def {
    key: "graphics.soften_flashes",
    label: "Soften Flashes",
    help: "On: lightning in a level's weather brightens the picture slowly, \
           once and by a quarter as much, with no flicker. Off is the default.",
    kind: Kind::Choice(&[
        Choice {
            value: 1,
            name: "on",
            label: "On",
        },
        Choice {
            value: 0,
            name: "off",
            label: "Off",
        },
    ]),
    default: Value::Int(0),
    env: None,
    flag: None,
    aliases: &[],
    parse_env: None,
    apply: Apply::Live,
    scope: Scope::Host,
    tier: Tier::User,
    menu: Some(Menu {
        screen: "video",
        order: 80,
    }),
};

/// [`SOFTEN_FLASHES`] of a value the store has.
pub fn softens_flashes(value: Option<&Value>) -> bool {
    value.is_some_and(|v| *v != Value::Int(0))
}

/// Every setting, in the order `h2 settings list` shows them.
pub static ALL: &[&Def] = &[
    &FOV,
    &FPS,
    &RESOLUTION,
    &HUD_POSITION,
    &LOD_DISTANCE,
    // The Graphics page (crate::graphics_options, docs/engine/native-render/post/graphics-options.md).
    &crate::graphics_options::PRESET,
    &crate::graphics_options::LIGHTING,
    &crate::graphics_options::REFLECTIONS,
    &crate::graphics_options::ANTI_ALIASING,
    &crate::graphics_options::TEXTURE_FILTERING,
    &crate::graphics_options::GLAMOUR,
    &crate::graphics_options::CLOUDS,
    &crate::graphics_options::SUN_GLARE,
    &crate::graphics_options::LIGHTMAP_FILTERING,
    &crate::graphics_options::SHARPEN,
    &crate::graphics_options::SOFT_PARTICLES,
    &crate::graphics_options::VR_RESOLUTION,
    &PAD_SPEAKER,
    &PAD_LIGHTBAR,
    &PAD_MUTE,
    &STEAM_SPEAKER,
    &STEAM_SENSITIVITY,
    &STEAM_LEFT_PAD,
    &LIVE_VISIBILITY,
    &COOP_MAX_PLAYERS,
    &VR_WORLD_SCALE,
    &VR_ON_HEADSET,
    &COOP_JOIN_IN_PROGRESS,
    &COOP_LOOK_PREDICTION,
    &AIM_ASSIST,
    &TOUCH_LOOK,
    &TOUCH_CROUCH,
    &TOUCH_GYRO,
    &TOUCH_ACCEL,
    &TOUCH_AUTO_FIRE,
    &GAME_SANDBOX,
    &GAME_SANDBOX_HUD,
    &GAME_SANDBOX_WEAPONS,
    &GAME_SANDBOX_VEHICLES,
    &GAME_SANDBOX_BIPEDS,
    &GAME_SANDBOX_GAMEPLAY,
    &GAME_SANDBOX_CAMPAIGN,
    &GAME_SANDBOX_CHARACTERS,
    &GAME_SANDBOX_CAMPAIGN_HUD,
    &GAME_SANDBOX_CAMPAIGN_WEAPONS,
    &GAME_SANDBOX_CAMPAIGN_VEHICLES,
    &GAME_SANDBOX_CAMPAIGN_BIPEDS,
    &GAME_SANDBOX_CAMPAIGN_GAMEPLAY,
    &GAME_SANDBOX_MULTIPLAYER_CHARACTERS,
    &GAME_SANDBOX_PHYSICS,
    &SUPERBOUNCE_TUTORIAL_SEEN,
    &SUPERBOUNCE_FALL_ASSIST,
    &PLAYER_BOT,
    &SKIP_CUTSCENES,
    &BAKE_MEMORY,
    &BACKGROUND_REBUILD,
    &SOFTEN_FLASHES,
    // The campaign skulls, kept per profile (crate::skulls, docs/extensions/game/skulls.md).
    &crate::skulls::SKULLS[0],
    &crate::skulls::SKULLS[1],
    &crate::skulls::SKULLS[2],
    &crate::skulls::SKULLS[3],
    &crate::skulls::SKULLS[4],
    &crate::skulls::SKULLS[5],
    &crate::skulls::SKULLS[6],
    &crate::skulls::SKULLS[7],
    &crate::skulls::SKULLS[8],
    &crate::skulls::SKULLS[9],
    &crate::skulls::SKULLS[10],
    &crate::skulls::SKULLS[11],
    &crate::skulls::SKULLS[12],
    &crate::skulls::SKULLS[13],
    &crate::skulls::SKULLS[14],
    // Ours, hidden in the campaign (crate::skulls_custom).
    &crate::skulls::SKULLS[15],
    &crate::skulls::SKULLS[16],
    &crate::skulls::SKULLS[17],
    &crate::skulls::SKULLS[18],
    &crate::skulls::SKULLS[19],
    &crate::skulls::SKULLS[20],
    // The Forge monitor's look, kept per profile (forge::look::saved,
    // docs/extensions/forge/forge-monitor-appearance.md).
    &forge::look::saved::DEFS[0],
    &forge::look::saved::DEFS[1],
    &forge::look::saved::DEFS[2],
    &forge::look::saved::DEFS[3],
    &forge::look::saved::DEFS[4],
    // The Forge body D-pad Up swaps into, kept per profile (forge::body,
    // docs/game/forge-design-slices.md, "The monitor body").
    &forge::body::DEF,
    // The Forge monitor's block-out grid and dev view (forge::piece,
    // docs/extensions/forge/forge-blockout.md).
    &forge::piece::GRID,
    &forge::piece::DEV_VIEW,
    // The local player's appearance (crate::appearance,
    // docs/extensions/game/player-appearance.md).
    &crate::appearance::DEFS[0],
    &crate::appearance::DEFS[1],
    &crate::appearance::DEFS[2],
    &crate::appearance::DEFS[3],
    &crate::appearance::DEFS[4],
    &crate::appearance::DEFS[5],
    &crate::appearance::DEFS[6],
    // Skulls in multiplayer games (crate::skulls_mp, docs/extensions/game/skulls.md).
    &crate::skulls_mp::MP_FAMINE,
    &crate::skulls_mp::MP_BLIND,
    &crate::skulls_mp::MP_LOW_GRAVITY,
    // Voice chat (crate::voice_settings, the Voice screen).
    &crate::voice_settings::INPUT_DEVICE,
    &crate::voice_settings::OUTPUT_DEVICE,
    &crate::voice_settings::MODE,
    &crate::voice_settings::PTT_BUTTON,
    &crate::voice_settings::INPUT_VOLUME,
    &crate::voice_settings::OUTPUT_VOLUME,
    &crate::voice_settings::MIC_MUTED,
    &crate::voice_settings::INCOMING_MUTED,
    // The Clankers page of a custom game's Game Setup (crate::clankers,
    // docs/live/bots/bots.md section 7).
    &crate::clankers::ENABLED,
    &crate::clankers::COUNT,
    &crate::clankers::DIFFICULTY,
    &crate::clankers::TEAM,
    &crate::clankers::AGGRESSION,
    &crate::clankers::AIM_STYLE,
    &crate::clankers::TAUNTS,
    &crate::clankers::GLITCHES,
    // The Firefight page of a custom game's Game Setup
    // (crate::firefight_options, docs/formats/firefight/firefight.md).
    &crate::firefight_options::ENABLED,
    &crate::firefight_options::WAVE_SET,
    &crate::firefight_options::TEAMS,
    &crate::firefight_options::DIFFICULTY,
    &crate::firefight_options::LIVES,
    &crate::firefight_options::SKULLS,
    &crate::firefight_options::PODS,
];

/// Every setting of this run: [`ALL`], with the voice device settings
/// offering the host's devices once they are listed
/// ([`crate::voice_settings::use_host_devices`]).
pub fn defs() -> Vec<&'static Def> {
    let [input, output] = crate::voice_settings::device_defs();
    ALL.iter()
        .map(|d| match d.key {
            k if k == input.key => input,
            k if k == output.key => output,
            _ => *d,
        })
        .collect()
}

/// `H2_PAD_SPEAKER` as the controller-speaker settings read it: `0`, `1`,
/// or a routes file whose `enabled` decides.
fn pad_speaker_env(text: &str) -> Result<Value, String> {
    dsound::padroute::PadSpeakerConfig::from_env(|k| {
        (k == "H2_PAD_SPEAKER").then(|| text.to_string())
    })
    .map(|c| Value::Bool(c.enabled))
    .map_err(|e| e.to_string())
}

/// The store of a run with data root `data`: `<data>/settings.toml`, the
/// process environment and `flags`.
pub fn load(data: &Path, flags: &[Flag]) -> (Store, Vec<Problem>) {
    Store::load(
        &defs(),
        Some(&settings::path_in(data)),
        &|k| std::env::var(k).ok(),
        flags,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("h2-defs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn with_env(
        data: &Path,
        vars: &'static [(&'static str, &'static str)],
    ) -> (Store, Vec<Problem>) {
        let env = move |k: &str| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        };
        Store::load(ALL, Some(&settings::path_in(data)), &env, &[])
    }

    /// The bake's memory profile is `balanced` until set, and each choice
    /// is named as `h2 lighting lightmaps --memory` takes it.
    #[test]
    fn the_bake_memory_setting_names_a_profile() {
        let store = Store::defaults(ALL);
        assert_eq!(bake_memory(&store), "balanced");
        for (value, name) in [(0, "low"), (2, "high"), (1, "balanced")] {
            store.set(BAKE_MEMORY.key, Value::Int(value)).unwrap();
            assert_eq!(bake_memory(&store), name);
        }
        // A value no profile has resets to the default.
        store.set(BAKE_MEMORY.key, Value::Int(2)).unwrap();
        assert!(store.set(BAKE_MEMORY.key, Value::Int(3)).unwrap().reset.is_some());
        assert_eq!(bake_memory(&store), "balanced");
    }

    #[test]
    fn keys_and_variables_are_unique_and_every_default_is_valid() {
        let mut keys: Vec<_> = ALL.iter().map(|d| d.key).collect();
        let mut envs: Vec<_> = ALL.iter().filter_map(|d| d.env).collect();
        keys.sort();
        keys.dedup();
        envs.sort();
        envs.dedup();
        assert_eq!(keys.len(), ALL.len());
        // Some settings are only changed through the store.
        assert_eq!(envs.len(), ALL.iter().filter(|d| d.env.is_some()).count());
        for d in ALL {
            assert!(d.key.contains('.'), "{}", d.key);
            assert_eq!(d.check(d.default), Ok(d.default), "{}", d.key);
        }
    }

    /// Every other Graphics row starts at Retail (Off for the rows with no
    /// retail look), so a fresh install draws as the game shipped
    /// (docs/engine/native-render/post/graphics-options.md, "Decisions" 1); the preset
    /// reads Retail.
    #[test]
    fn every_graphics_row_defaults_to_retail() {
        use crate::graphics_options::{DEFS, PRESET, choice_name};
        let store = std::sync::Arc::new(Store::defaults(ALL));
        crate::graphics_options::install(&store);
        for d in DEFS {
            // The VR Resolution row is a size, not a look: 125 percent, no retail or off.
            if d.key == crate::graphics_options::VR_RESOLUTION.key {
                assert_eq!(d.default, Value::Int(125));
                assert_eq!(store.get(d.key), Some(Value::Int(125)));
                continue;
            }
            // Glamour, clouds with depth and the crisp set start On (Texture Filtering at 16x); the preset then reads Custom.
            use crate::graphics_options as g;
            let start = if d.key == g::TEXTURE_FILTERING.key {
                3
            } else {
                i64::from([g::GLAMOUR.key, g::CLOUDS.key, g::ANTI_ALIASING.key, g::SUN_GLARE.key, g::LIGHTMAP_FILTERING.key, g::SHARPEN.key, g::SOFT_PARTICLES.key]
                    .contains(&d.key))
            };
            assert_eq!(d.default, Value::Int(start), "{}", d.key);
            let shown = if d.key == PRESET.key { 2 } else { start };
            assert_eq!(store.get(d.key), Some(Value::Int(shown)), "{}", d.key);
            assert!(matches!(choice_name(d, start), Some("retail" | "off" | "on" | "16x" | "bicubic" | "edge")), "{}", d.key);
        }
        assert_eq!(store.get(PRESET.key), Some(Value::Int(2)));
    }

    #[test]
    fn the_superbounce_tutorial_shows_until_seen_or_when_forced() {
        assert!(superbounce_tutorial_shows(false, None));
        assert!(!superbounce_tutorial_shows(true, None));
        assert!(!superbounce_tutorial_shows(true, Some("0")));
        assert!(superbounce_tutorial_shows(true, Some("1")));
        let store = Store::defaults(ALL);
        assert_eq!(
            store.get(SUPERBOUNCE_TUTORIAL_SEEN.key),
            Some(Value::Bool(false))
        );
        store
            .set(SUPERBOUNCE_TUTORIAL_SEEN.key, Value::Bool(true))
            .unwrap();
        assert!(store.handle::<bool>(SUPERBOUNCE_TUTORIAL_SEEN.key).get());
    }

    #[test]
    fn the_fall_assist_is_opt_in_with_a_controls_row() {
        let store = Store::defaults(ALL);
        assert_eq!(
            store.get(SUPERBOUNCE_FALL_ASSIST.key),
            Some(Value::Bool(false))
        );
        assert_eq!(
            SUPERBOUNCE_FALL_ASSIST.menu.expect("a row").screen,
            "controls"
        );
        store
            .set(SUPERBOUNCE_FALL_ASSIST.key, Value::Bool(true))
            .unwrap();
        assert!(store.handle::<bool>(SUPERBOUNCE_FALL_ASSIST.key).get());
    }

    #[test]
    fn a_settings_toml_written_by_the_old_code_loads() {
        // As speaker_setting, fov_setting and video_setting wrote it.
        let data = tmp("old");
        std::fs::write(
            settings::path_in(&data),
            "[pad_speaker]\nenabled = false\n\n[graphics]\nfov = 95\nfps = \"uncapped\"\nrender_scale = 2\n",
        )
        .unwrap();
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(s.get(FOV.key), Some(Value::Int(95)));
        assert_eq!(s.get(FPS.key), Some(Value::Int(0)));
        assert_eq!(
            s.get(RESOLUTION.key),
            Some(settings::Resolution::Fixed(1280, 960).value())
        );
        assert_eq!(s.get(PAD_SPEAKER.key), Some(Value::Bool(false)));
        assert_eq!(s.get(PAD_MUTE.key), Some(Value::Bool(true)));
        // `fov = 0` was retail.
        std::fs::write(settings::path_in(&data), "[graphics]\nfov = 0\n").unwrap();
        assert_eq!(with_env(&data, &[]).0.get(FOV.key), Some(Value::Int(70)));
    }

    #[test]
    fn explicit_resolution_wins_at_its_own_precedence() {
        use settings::Resolution::{Fixed, Native};

        let data = tmp("resolution");
        let path = settings::path_in(&data);
        std::fs::write(
            &path,
            "[graphics]\nrender_scale = 3\nresolution = \"native\"\n",
        )
        .unwrap();
        let load = |s: &Store| s.handle::<settings::Resolution>(RESOLUTION.key).get();
        let (file, p) = with_env(&data, &[]);
        assert!(p.is_empty());
        assert_eq!(load(&file), Native);
        let (legacy, p) = with_env(&data, &[("H2_RENDER_SCALE", "2")]);
        assert!(p.is_empty());
        assert_eq!(load(&legacy), Fixed(1280, 960));
        assert_eq!(
            legacy.state(RESOLUTION.key).unwrap().source,
            settings::Source::Env("H2_RENDER_SCALE")
        );

        let (env, p) = with_env(
            &data,
            &[("H2_RESOLUTION", "3440X1440"), ("H2_RENDER_SCALE", "2")],
        );
        assert!(p.is_empty());
        assert_eq!(load(&env), Fixed(3440, 1440));
        assert!(env.state(RESOLUTION.key).unwrap().locked);
        assert_eq!(lod_pixel_multiplier(1050, 2), 2.1875);
        assert_eq!(lod_pixel_multiplier(2880, 2), 6.0);
        for bad in [
            "2",
            "2x",
            "0x1080",
            "5120x0",
            "8193x480",
            "300x-1",
            "800x600x1",
        ] {
            assert!(RESOLUTION.parse(bad).is_err(), "{bad}");
        }
        let flags = [Flag::parse_set("graphics.resolution=native").unwrap()];
        let (flag, p) = Store::load(
            ALL,
            Some(&path),
            &|k| (k == "H2_RENDER_SCALE").then(|| "2".into()),
            &flags,
        );
        assert!(p.is_empty());
        assert_eq!(load(&flag), Native);
    }

    #[test]
    fn the_variables_read_as_before() {
        let data = tmp("env");
        let (s, p) = with_env(
            &data,
            &[
                ("H2_FOV", "0"),
                ("H2_FPS", "Uncapped"),
                ("H2_RENDER_SCALE", "6"),
                ("H2_HUD_POSITION", "centered"),
                ("H2_LOD_DISTANCE", "1.5"),
                ("H2_GRAPHICS", "custom"),
                ("H2_LIGHTING", "retail"),
                ("H2_REFLECTIONS", "retail"),
                ("H2_AA", "off"),
                ("H2_ANISO", "retail"),
                ("H2_GLAMOUR", "off"),
                ("H2_CLOUDS", "off"),
                ("H2_SUN_GLARE", "off"),
                ("H2_LIGHTMAP", "retail"),
                ("H2_SHARPEN", "off"),
                ("H2_SOFT_PARTICLES", "off"),
                ("H2_VR_RESOLUTION", "75"),
                ("H2_PAD_SPEAKER", "0"),
                ("H2_PAD_MUTE", "0"),
                ("H2_SKIP_CUTSCENES", "1"),
                ("H2_LIVE_VISIBILITY", "friends"),
                ("H2_STEAM_SPEAKER", "0"),
                ("H2_STEAM_SENSITIVITY", "8"),
                ("H2_STEAM_LEFT_PAD", "stick"),
                ("H2_AIM_ASSIST", "strong"),
                ("H2_TOUCH_LOOK", "7"),
                ("H2_TOUCH_CROUCH", "hold"),
                ("H2_TOUCH_GYRO", "off"),
                ("H2_TOUCH_LOOK_ACCEL", "off"),
                ("H2_TOUCH_AUTO_FIRE", "1"),
                ("H2_COOP_MAX_PLAYERS", "4"),
                ("H2_COOP_JOIN_IN_PROGRESS", "0"),
                ("H2_COOP_LOOK_PREDICTION", "0"),
                ("H2_VOICE_INPUT", "default"),
                ("H2_VOICE_OUTPUT", "game"),
                ("H2_VOICE_MODE", "ptt"),
                ("H2_VOICE_PTT_BUTTON", "back"),
                ("H2_VOICE_MIC_MUTED", "1"),
                ("H2_VOICE_INCOMING_MUTED", "0"),
                ("H2_VOICE_INPUT_VOLUME", "50"),
                ("H2_VOICE_OUTPUT_VOLUME", "80"),
                ("H2_LIGHTING_BACKGROUND_REBUILD", "off"),
            ],
        );
        {
            use crate::voice_settings::*;
            let h = VoiceHandles::new(&s);
            assert_eq!(h.mode.get(), MODE_PUSH);
            assert_eq!(h.push_to_talk_button.get(), PTT_BACK);
            assert!(h.mic_muted.get() && !h.incoming_muted.get());
            assert_eq!((h.input_volume.get(), h.output_volume.get()), (50, 80));
            assert_eq!((h.input_device.get(), h.output_device.get()), (0, 0));
        }
        assert_eq!(coop_max_players(&s), 4);
        assert!(!background_rebuild(&s));
        assert!(!coop_join_in_progress(&s));
        assert_eq!(s.get(COOP_LOOK_PREDICTION.key), Some(Value::Bool(false)));
        assert_eq!(s.get(TOUCH_ACCEL.key), Some(Value::Int(0)));
        assert_eq!(s.get(TOUCH_AUTO_FIRE.key), Some(Value::Bool(true)));
        assert_eq!(s.get(TOUCH_LOOK.key), Some(Value::Int(7)));
        assert_eq!(s.get(TOUCH_CROUCH.key), Some(Value::Int(TOUCH_CROUCH_HOLD)));
        assert_eq!(s.get(TOUCH_GYRO.key), Some(Value::Int(0)));
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(s.get(STEAM_SPEAKER.key), Some(Value::Bool(false)));
        assert_eq!(s.get(STEAM_SENSITIVITY.key), Some(Value::Int(8)));
        assert_eq!(s.get(STEAM_LEFT_PAD.key), Some(Value::Int(LEFT_PAD_STICK)));
        assert_eq!(
            s.get(LIVE_VISIBILITY.key),
            Some(Value::Int(VISIBILITY_FRIENDS))
        );
        assert_eq!(s.get(FOV.key), Some(Value::Int(70)));
        assert_eq!(s.get(FPS.key), Some(Value::Int(0)));
        assert_eq!(
            s.get(RESOLUTION.key),
            Some(settings::Resolution::Fixed(3840, 2880).value())
        );
        assert_eq!(s.get(PAD_SPEAKER.key), Some(Value::Bool(false)));
        assert_eq!(s.get(PAD_MUTE.key), Some(Value::Bool(false)));
        assert_eq!(s.get(SKIP_CUTSCENES.key), Some(Value::Bool(true)));
        assert!(
            ALL.iter()
                .filter(|d| d.env.is_some())
                .all(|d| s.state(d.key).unwrap().locked)
        );
        // Bad ones are reported and ignored.
        let (s, p) = with_env(
            &data,
            &[
                ("H2_FOV", "20"),
                ("H2_FPS", "45"),
                ("H2_RENDER_SCALE", "2x"),
                ("H2_PAD_MUTE", "maybe"),
            ],
        );
        assert_eq!(p.len(), 4, "{p:?}");
        assert!(p[1].message.contains("H2_FPS=\"45\""), "{}", p[1]);
        assert!(ALL.iter().all(|d| !s.state(d.key).unwrap().locked));
        // H2_PAD_SPEAKER may name a routes file.
        let routes = data.join("routes.toml");
        std::fs::write(&routes, "enabled = false\n").unwrap();
        let text = routes.display().to_string();
        assert_eq!(pad_speaker_env(&text), Ok(Value::Bool(false)));
        assert_eq!(pad_speaker_env("1"), Ok(Value::Bool(true)));
        assert!(pad_speaker_env(&data.join("missing.toml").display().to_string()).is_err());
    }

    #[test]
    fn the_steam_tuning_follows_its_settings() {
        use input::trackpad::LeftPadMode;
        let data = tmp("steam");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        let t = steam_tuning(&s);
        assert_eq!(t.left_pad(), LeftPadMode::Dpad);
        assert_eq!(t.sensitivity(), 5);
        // Off by default: the speakers already play the routed sounds.
        assert!(!t.speaker());
        s.set(STEAM_LEFT_PAD.key, Value::Int(LEFT_PAD_STICK))
            .unwrap();
        s.set(STEAM_SENSITIVITY.key, Value::Int(9)).unwrap();
        s.set(STEAM_SPEAKER.key, Value::Bool(true)).unwrap();
        assert_eq!(t.left_pad(), LeftPadMode::Stick);
        assert_eq!(t.sensitivity(), 9);
        assert!(t.speaker());
        // A value the setting does not offer resets it to the default.
        let out = s.set(STEAM_SENSITIVITY.key, Value::Int(11)).unwrap();
        assert!(
            out.reset.as_deref().is_some_and(|m| m.contains(STEAM_SENSITIVITY.key)),
            "{:?}",
            out.reset
        );
        assert_eq!(t.sensitivity(), 5);
    }

    #[test]
    fn aim_assist_is_auto_unless_asked() {
        use crate::aim_assist::{
            SETTING_AUTO, SETTING_DEFAULT, SETTING_STRONG, SETTING_VERY_STRONG,
        };
        let data = tmp("aim");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(AIM_ASSIST.default, Value::Int(SETTING_AUTO));
        assert_eq!(s.get(AIM_ASSIST.key), Some(Value::Int(SETTING_AUTO)));
        assert_eq!(s.handle::<i64>(AIM_ASSIST.key).get(), SETTING_AUTO);
        assert_eq!(AIM_ASSIST.scope, Scope::Sim);
        assert_eq!(
            AIM_ASSIST.apply,
            Apply::Live,
            "the hook reads it at each map load"
        );
        assert_eq!(AIM_ASSIST.menu.expect("a row").screen, "controls");
        // The file takes the names.
        std::fs::write(
            settings::path_in(&data),
            "[controls]\naim_assist = \"very_strong\"\n",
        )
        .unwrap();
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(s.get(AIM_ASSIST.key), Some(Value::Int(SETTING_VERY_STRONG)));
        assert!(!s.state(AIM_ASSIST.key).unwrap().locked);
        // The variable takes names, labels and aliases, and locks it.
        for (text, want) in [
            ("default", SETTING_DEFAULT),
            ("retail", SETTING_DEFAULT),
            ("Strong", SETTING_STRONG),
            ("very-strong", SETTING_VERY_STRONG),
            ("auto", SETTING_AUTO),
        ] {
            let env = move |k: &str| (k == "H2_AIM_ASSIST").then(|| text.to_string());
            let (s, p) = Store::load(ALL, Some(&settings::path_in(&data)), &env, &[]);
            assert!(p.is_empty(), "{text}: {p:?}");
            assert_eq!(s.get(AIM_ASSIST.key), Some(Value::Int(want)), "{text}");
            assert!(s.state(AIM_ASSIST.key).unwrap().locked, "{text}");
        }
        let (s, p) = with_env(&data, &[("H2_AIM_ASSIST", "maximum")]);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].message.contains("reset to the default"), "{p:?}");
        assert_eq!(
            s.get(AIM_ASSIST.key),
            Some(Value::Int(SETTING_AUTO)),
            "a name the game does not know resets to the default"
        );
        // A press steps Auto, Default, Strong, Very Strong and round.
        let s = Store::defaults(ALL);
        for want in [
            SETTING_DEFAULT,
            SETTING_STRONG,
            SETTING_VERY_STRONG,
            SETTING_AUTO,
        ] {
            s.step(AIM_ASSIST.key).unwrap();
            assert_eq!(s.get(AIM_ASSIST.key), Some(Value::Int(want)));
        }
    }

    /// `vr.on_headset` asks by default, has no variable (a player's
    /// choice, not a switch), is on the Display page, and the dialog's
    /// answers save and read back as the file's names.
    #[test]
    fn a_headset_asks_by_default_and_the_dialogs_answers_persist() {
        let data = tmp("vr-on-headset");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(s.get(VR_ON_HEADSET.key), Some(Value::Int(VR_ON_HEADSET_ASK)));
        assert_eq!(VR_ON_HEADSET.env, None);
        assert_eq!(VR_ON_HEADSET.flag, None);
        assert_eq!(VR_ON_HEADSET.apply, Apply::Live);
        assert_eq!(VR_ON_HEADSET.menu.as_ref().map(|m| m.screen), Some("video"));
        s.set(VR_ON_HEADSET.key, Value::Int(VR_ON_HEADSET_ALWAYS)).unwrap();
        let (s, _) = with_env(&data, &[]);
        assert_eq!(s.get(VR_ON_HEADSET.key), Some(Value::Int(VR_ON_HEADSET_ALWAYS)));
        std::fs::write(settings::path_in(&data), "[vr]\non_headset = \"never\"\n").unwrap();
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(s.get(VR_ON_HEADSET.key), Some(Value::Int(VR_ON_HEADSET_NEVER)));
    }

    #[test]
    fn co_op_takes_sixteen_players_unless_the_host_asks_for_fewer() {
        let data = tmp("coop-max");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(coop_max_players(&s), 16, "the engine's own by default");
        assert_eq!(COOP_MAX_PLAYERS.scope, Scope::Sim);
        assert_eq!(COOP_MAX_PLAYERS.apply, Apply::Restart);
        std::fs::write(settings::path_in(&data), "[coop]\nmax_players = 4\n").unwrap();
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(coop_max_players(&s), 4);
        let (s, _) = with_env(&data, &[("H2_COOP_MAX_PLAYERS", "16")]);
        assert_eq!(coop_max_players(&s), 16);
        assert!(s.state(COOP_MAX_PLAYERS.key).unwrap().locked);
        // Outside 2 to 16: refused, the default holds.
        let (s, p) = with_env(&data, &[("H2_COOP_MAX_PLAYERS", "17")]);
        assert!(!p.is_empty());
        assert!((2..=16).contains(&coop_max_players(&s)));
    }

    #[test]
    fn join_in_progress_is_on_unless_turned_off() {
        let data = tmp("coop-jip");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert!(coop_join_in_progress(&s));
        assert_eq!(COOP_JOIN_IN_PROGRESS.apply, Apply::Live);
        std::fs::write(
            settings::path_in(&data),
            "[coop]\njoin_in_progress = false\n",
        )
        .unwrap();
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert!(!coop_join_in_progress(&s));
        let (s, _) = with_env(&data, &[("H2_COOP_JOIN_IN_PROGRESS", "1")]);
        assert!(coop_join_in_progress(&s));
    }

    #[test]
    fn skip_cutscenes_is_off_unless_the_environment_or_set_asks() {
        let data = tmp("skip-cutscenes");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert!(!skip_cutscenes(&s));
        let (s, _) = with_env(&data, &[("H2_SKIP_CUTSCENES", "1")]);
        assert!(skip_cutscenes(&s));
        let flag = settings::Flag::parse_set("game.skip_cutscenes=true").unwrap();
        let (s, p) = Store::load(&defs(), Some(&settings::path_in(&data)), &|_| None, &[flag]);
        assert!(p.is_empty(), "{p:?}");
        assert!(skip_cutscenes(&s));
        assert_eq!(
            (SKIP_CUTSCENES.scope, SKIP_CUTSCENES.tier, SKIP_CUTSCENES.menu),
            (Scope::Sim, Tier::Diagnostic, None)
        );
    }

    #[test]
    fn a_level_plays_its_own_games_sandbox_unless_asked() {
        let data = tmp("sandbox");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(game_sandbox(&s), "native");
        assert_eq!(GAME_SANDBOX.apply, Apply::Live, "it counts from the next load");
        std::fs::write(settings::path_in(&data), "[game]\nsandbox = \"halo1\"\n").unwrap();
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(game_sandbox(&s), "halo1");
        // `h2 play --set game.sandbox=halo2` beats the file.
        let flag = settings::Flag::parse_set("game.sandbox=halo2").unwrap();
        let (s, p) = Store::load(&defs(), Some(&settings::path_in(&data)), &|_| None, &[flag]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(game_sandbox(&s), "halo2");
    }

    #[test]
    fn the_axes_default_native_and_name_the_mix_in_force() {
        let data = tmp("sandbox-axes");
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(sandbox_id(&s), "native");
        for d in SANDBOX_ALL {
            assert_eq!(d.apply, Apply::Live, "{}", d.key);
            assert_eq!((d.scope, d.tier, d.menu), (GAME_SANDBOX.scope, GAME_SANDBOX.tier, None));
        }
        for d in SANDBOX_AXES.into_iter().chain([&GAME_SANDBOX_CAMPAIGN]) {
            assert_eq!(d.default, Value::Int(SANDBOX_NATIVE), "{}", d.key);
        }
        let keys: Vec<&str> = SANDBOX_ALL.iter().map(|d| d.key).collect();
        assert_eq!(
            keys,
            [
                "game.sandbox.hud",
                "game.sandbox.weapons",
                "game.sandbox.vehicles",
                "game.sandbox.bipeds",
                "game.sandbox.gameplay",
                "game.sandbox.campaign",
                "game.sandbox.characters",
                "game.sandbox.campaign.hud",
                "game.sandbox.campaign.weapons",
                "game.sandbox.campaign.vehicles",
                "game.sandbox.campaign.bipeds",
                "game.sandbox.campaign.gameplay",
                "game.sandbox.multiplayer.characters",
                "game.sandbox.physics",
            ]
        );
        assert_eq!(SANDBOX_AXES.len(), 7, "the multiplayer preset covers seven axes");
        assert_eq!(GAME_SANDBOX.parse("custom").unwrap(), Value::Int(SANDBOX_CUSTOM));
        assert!(GAME_SANDBOX_HUD.parse("custom").is_err(), "an axis has no custom");
        for def in [&GAME_SANDBOX_WEAPONS, &GAME_SANDBOX_BIPEDS, &GAME_SANDBOX_CAMPAIGN_WEAPONS, &GAME_SANDBOX_CAMPAIGN_BIPEDS] {
            assert_eq!(def.parse("campaign-evolved").unwrap(), Value::Int(SANDBOX_CAMPAIGN_EVOLVED));
        }
        for def in [&GAME_SANDBOX, &GAME_SANDBOX_HUD, &GAME_SANDBOX_VEHICLES,
            &GAME_SANDBOX_GAMEPLAY, &GAME_SANDBOX_MULTIPLAYER_CHARACTERS, &GAME_SANDBOX_CAMPAIGN,
            &GAME_SANDBOX_CAMPAIGN_HUD, &GAME_SANDBOX_CAMPAIGN_VEHICLES, &GAME_SANDBOX_CAMPAIGN_GAMEPLAY, &GAME_SANDBOX_CHARACTERS] {
            assert!(def.parse("campaign-evolved").is_err(), "{}", def.key);
        }
        assert_eq!(GAME_SANDBOX.parse("custom").unwrap(), Value::Int(4));
        assert_eq!(GAME_SANDBOX_CAMPAIGN_WEAPONS.parse("sandbox").unwrap(), Value::Int(5));
        // The axes are saved in the file and read back (their keys have a
        // second dot, which the file keeps inside the `game` table's key).
        s.set(GAME_SANDBOX_HUD.key, Value::Int(SANDBOX_HALO1)).unwrap();
        s.set(GAME_SANDBOX_VEHICLES.key, Value::Int(SANDBOX_HALO3)).unwrap();
        let (s, p) = with_env(&data, &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(sandbox_id(&s), "mix:hud=halo1,weapons=native,vehicles=halo3,bipeds=native,gameplay=native,campaign=native");
    }

    #[test]
    fn campaign_axes_follow_the_campaign_preset_and_persist_separately() {
        let data = tmp("campaign-axes");
        let (s, problems) = with_env(&data, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        for d in &SANDBOX_ALL[6..12] {
            assert_eq!(choice_name(d, &s), "sandbox", "{}", d.key);
        }
        s.set(GAME_SANDBOX_GAMEPLAY.key, Value::Int(SANDBOX_HALO2)).unwrap();
        s.set(GAME_SANDBOX_CAMPAIGN.key, Value::Int(SANDBOX_HALO3)).unwrap();
        assert!(sandbox_id(&s).ends_with(",physics=native"), "the campaign's All leaves the one physics");
        s.set(GAME_SANDBOX_PHYSICS.key, Value::Int(SANDBOX_HALO3)).unwrap();
        let base = sandbox_mix(&s);
        assert_eq!(base.for_campaign().id(), "halo3");
        for (d, value) in [
            (&GAME_SANDBOX_CAMPAIGN_HUD, SANDBOX_HALO1),
            (&GAME_SANDBOX_CAMPAIGN_WEAPONS, SANDBOX_NATIVE),
            (&GAME_SANDBOX_CAMPAIGN_VEHICLES, SANDBOX_HALO2),
            (&GAME_SANDBOX_CAMPAIGN_BIPEDS, SANDBOX_HALO1),
            (&GAME_SANDBOX_CAMPAIGN_GAMEPLAY, SANDBOX_NATIVE),
        ] {
            s.set(d.key, Value::Int(value)).unwrap();
        }
        let (saved, problems) = with_env(&data, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        let mix = sandbox_mix(&saved);
        assert_eq!(mix.for_multiplayer(), base.for_multiplayer());
        let run = mix.for_campaign();
        assert_eq!(run.hud, "halo1");
        assert_eq!(run.weapons, "native");
        assert_eq!(run.vehicles, "halo2");
        assert_eq!(run.bipeds, "halo1");
        assert_eq!(run.gameplay, "native");
        assert_eq!(run.characters, "halo3");
        assert_eq!(vfs::level_map::Mix::parse(&run.id()).unwrap().for_campaign(), run);
    }

    #[test]
    fn legacy_gameplay_flag_supplies_only_an_unset_campaign_choice() {
        let data = tmp("campaign-gameplay-flag");
        let path = settings::path_in(&data);
        let flags = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|s| Flag::parse_set(s).unwrap()).collect();
            let (s, problems) = Store::load(ALL, Some(&path), &|_| None, &args);
            assert!(problems.is_empty(), "{problems:?}");
            let id = crate::sandbox::boot_id_of(&s);
            assert_eq!(crate::sandbox::boot_id_of(&s), id);
            vfs::level_map::Mix::parse(&id).unwrap()
        };
        let old = "game.sandbox.gameplay=halo2";
        let legacy = flags(&[old]);
        assert_eq!(legacy.gameplay, "halo2");
        assert_eq!(legacy.for_campaign().gameplay, "halo2");
        assert_eq!(legacy.for_campaign().hud, "native");
        let custom = flags(&[old, "game.sandbox.campaign.gameplay=halo1"]);
        assert_eq!(custom.gameplay, "halo2");
        assert_eq!(custom.for_campaign().gameplay, "halo1");
        assert!(!path.exists(), "a run flag must not write the profile");
        settings::write_value(&path, &GAME_SANDBOX_GAMEPLAY, Value::Int(SANDBOX_HALO1)).unwrap();
        let original = std::fs::read(&path).unwrap();
        assert_eq!(flags(&[]).for_campaign().gameplay, "native");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        settings::write_value(&path, &GAME_SANDBOX_CAMPAIGN_GAMEPLAY, Value::Int(SANDBOX_FOLLOW)).unwrap();
        assert_eq!(flags(&[old]).for_campaign().gameplay, "native");
    }

    #[test]
    fn ai_characters_use_stable_setting_and_mix_ids() {
        let data = tmp("sandbox-characters");
        let (s, problems) = with_env(&data, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(choice_name(&GAME_SANDBOX_CHARACTERS, &s), "sandbox");
        assert_eq!(sandbox_mix(&s).characters, "native");
        s.set(GAME_SANDBOX_CAMPAIGN.key, Value::Int(SANDBOX_HALO3)).unwrap();
        s.set(GAME_SANDBOX_CAMPAIGN_GAMEPLAY.key, Value::Int(SANDBOX_NATIVE)).unwrap();
        let legacy = "mix:hud=native,weapons=native,vehicles=native,bipeds=native,gameplay=native,campaign=halo3";
        assert_eq!(sandbox_mix(&s).characters, "halo3");
        assert_eq!(sandbox_id(&s), legacy);
        s.set(GAME_SANDBOX_CHARACTERS.key, Value::Int(SANDBOX_HALO3)).unwrap();
        assert_eq!(sandbox_id(&s), legacy, "an explicit choice matching the campaign has the same id");
        s.set(GAME_SANDBOX_CHARACTERS.key, Value::Int(SANDBOX_HALO2)).unwrap();

        let (saved, problems) = with_env(&data, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(choice_name(&GAME_SANDBOX_CHARACTERS, &saved), "halo2");
        assert_eq!(sandbox_id(&saved), format!("{legacy},characters=halo2"));

        let flag = settings::Flag::parse_set("game.sandbox.characters=native").unwrap();
        let (run, problems) = load(&data, &[flag]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(sandbox_id(&run), format!("{legacy},characters=native"));
        assert_eq!(sandbox_mix(&run).gameplay, "native");
    }

    #[test]
    fn lod_distance_defaults_to_highest_and_persists_the_distance_choices() {
        let data = tmp("lod-distance");
        let (store, problems) = with_env(&data, &[]);
        assert!(problems.is_empty());
        let setting = store.handle::<u32>(LOD_DISTANCE.key);
        assert_eq!(setting.get(), LOD_HIGHEST);
        assert_eq!(LOD_DISTANCE.parse("highest").unwrap(), LOD_DISTANCE.default);
        assert_eq!(LOD_DISTANCE.to_toml(LOD_DISTANCE.default).as_str(), Some("highest"));
        for (name, scale_at_4x) in [
            ("0.5", 2.0), ("1", 4.0), ("1.0", 4.0), ("1.5", 6.0),
            ("2", 8.0), ("3", 12.0), ("4", 16.0), ("retail", 1.0),
        ] {
            let v = LOD_DISTANCE.parse(name).unwrap();
            store.set(LOD_DISTANCE.key, v).unwrap();
            assert_eq!(lod_pixel_multiplier(1920, setting.get()), scale_at_4x);
            assert_eq!(with_env(&data, &[]).0.get(LOD_DISTANCE.key), Some(v));
        }
        let (locked, problems) = with_env(&data, &[("H2_LOD_DISTANCE", "1.5")]);
        assert!(problems.is_empty());
        assert_eq!(locked.get(LOD_DISTANCE.key), Some(Value::Int(3)));
        assert!(locked.state(LOD_DISTANCE.key).unwrap().locked);
        assert!(LOD_DISTANCE.parse("5").is_err());
        assert!(LOD_DISTANCE.parse("NaN").is_err());
        assert_eq!(RESOLUTION.scope, Scope::Host);
        assert_eq!(LOD_DISTANCE.scope, Scope::View);
    }
}
