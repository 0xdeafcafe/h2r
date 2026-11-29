//! Video opens from the main menu's Settings list and the pause
//! menu's Player Settings, and Voice from the same two places. The screen uses the Controls layout for
//! Resolution, Frame Rate, Field of View, HUD Position and LOD Distance.
//! See docs/game/settings-menu.md "Video screen" for the trace.
//!
//! **The rows.** The Settings list (screen id 19, list handler `0x2b1cca` at
//! `screen + 0x614`, vtable `0x45b060`) builds its datum array named
//! "settings list" with two rows and reports `2 + (byte [handler+0x220] !=
//! 0)` item widgets (slot 19, `0x2b1d60`); the constructor clears that byte
//! just before the array is made and embeds room for three. The list hook
//! makes the array four rows (Video, then Voice) and sets the byte, so a
//! third widget is built; the fourth is one of ours, linked after the
//! embedded ones by the "add items" hook ([`settings_extra_items`],
//! `layout_glue`). Their text (`0x2b1d6e`) and press (`0x2b1da9`) are
//! wrapped like the Controls ones; a press opens the Video or Voice screen
//! the way the Settings screen opens Controls. The tag has a pane per
//! retail row only, so the pane hook keeps the shown pane for rows 2 and
//! up (as the Skulls row does).
//!
//! **The screen** is our own list class (`crate::list_class`, docs/formats/ui.md
//! "Screen and list classes"): the row calls `0x149f1e(player mask,
//! loader)` with the class's loader, an entry of ours. It builds the screen
//! with the Controls constructor (so the Controls tag's layout), then points
//! the screen and its list handler at our vtable copies, whose row text,
//! row chosen, pane set-up (our title on the header) and loader slots are
//! Rust. No retail function is patched for it; the Controls hooks never see
//! it. The new screen sits on top of Settings like Player Profiles does,
//! and B returns to it.
//!
//! The Settings row's hooks are registered by `layout_glue::install`; the
//! logic is here, over [`Gm`].

use std::ops::Range;
use std::sync::Arc;

use settings::Store;

use crate::layout_glue::Gm;
use crate::setting_defs::{
    AIM_ASSIST, FOV, HUD_POSITION, LOD_DISTANCE, PAD_LIGHTBAR, PAD_SPEAKER, RESOLUTION,
    STEAM_LEFT_PAD, STEAM_SENSITIVITY, STEAM_SPEAKER, SUPERBOUNCE_FALL_ASSIST, TOUCH_ACCEL, TOUCH_AUTO_FIRE, TOUCH_CROUCH,
    TOUCH_GYRO, TOUCH_LOOK,
};
use crate::speaker_row;
use crate::ui::{self, List, Model, Row, Screen};

/// The Controls screen loader (stdcall, the request pointer, `ret 4`).
pub const CONTROLS_LOADER: u32 = 0x002b_7714;
/// Build a screen request for (player mask, loader) and call the loader
/// with it (stdcall, `ret 8`).
pub const OPEN_SCREEN: u32 = 0x0014_9f1e;
/// Build a screen's header text (stdcall, the screen, `ret 4`).
pub const HEADER_BUILD: u32 = 0x0022_fda6;
/// The Controls screen tag's header string id.
pub const CONTROLS_HEADER: u32 = 0x0600_0233;
/// Where a Controls screen keeps its list handler.
pub const SCREEN_LIST: u32 = 0x614;

/// Our screen's id, and its list in the model.
pub const SCREEN: &str = "video";
pub const LIST: List = List::Screen(SCREEN);
/// The string ids the model's texts take: past the layouts' (`0x00` to
/// `0x1f`) and the small Controls list's (`0x30`, `0x31`), short of the list
/// name (`0xff`).
pub const MODEL_IDS: Range<u32> = MODEL.base..MODEL.base + MODEL.len;
const MODEL: crate::ui_kit::ids::Family = crate::ui_kit::ids::family("ui model");
/// More of them, once [`MODEL_IDS`] are all used: the Voice screen's
/// device names (`crate::voice_settings`) brought the model past 191 texts.
pub const MORE_MODEL_IDS: Range<u32> = MORE.base..MORE.base + MORE.len;
const MORE: crate::ui_kit::ids::Family = crate::ui_kit::ids::family("ui model more");

/// Whether `id` is one of the model's string ids.
pub fn is_model_id(id: u32) -> bool {
    MODEL_IDS.contains(&id) || MORE_MODEL_IDS.contains(&id)
}

/// Which of our rows the model has. A game gets [`Switches::PLATFORM`]:
/// every row, with the touch controls' rows in the Steam Controller's
/// place on iOS (no Steam Controller reaches an iPhone or iPad), no touch
/// rows elsewhere, and the Lightbar row on macOS. Tests build models with
/// rows left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    pub speaker_row: bool,
    pub lightbar_row: bool,
    /// The Steam Controller's three rows on Controls.
    pub steam_rows: bool,
    /// The touch controls' three rows on Controls (iOS), after the
    /// speaker's: look speed, crouch, gyro.
    pub touch_rows: bool,
    pub fov_row: bool,
    /// The superbounce Fall Assist row on Controls, last.
    pub fall_assist_row: bool,
    pub video_screen: bool,
    /// The Voice screen (`crate::voice_settings`).
    pub voice_screen: bool,
}

impl Switches {
    pub const ALL: Switches = Switches {
        speaker_row: true,
        lightbar_row: true,
        steam_rows: true,
        touch_rows: false,
        fov_row: true,
        fall_assist_row: true,
        video_screen: true,
        voice_screen: true,
    };

    /// This platform's rows: [`Switches::ALL`] with the touch rows in
    /// place of Steam's on iOS, and a Lightbar row on macOS.
    pub const PLATFORM: Switches = Switches {
        lightbar_row: cfg!(target_os = "macos"),
        steam_rows: !IOS,
        touch_rows: IOS,
        ..Switches::ALL
    };
}

/// The touch controls' rows replace the Steam Controller's here.
const IOS: bool = cfg!(target_os = "ios");

/// The retail Settings list: its screen id, its datum array's name (VA)
/// and row count, its row text (thiscall, item at `[esp+4]`, `ret 8`) and
/// row chosen (thiscall, `[esp+4]` the player chain, `[esp+8]` the row,
/// `ret 8`), and the handler byte that adds a third item widget.
pub const SETTINGS_SCREEN_ID: i16 = 19;
pub const SETTINGS_LIST_NAME: u32 = 0x0045_b128;
pub const SETTINGS_ROWS: u32 = 2;
pub const SETTINGS_ROW_TEXT: u32 = 0x002b_1d6e;
pub const SETTINGS_ROW_CHOSEN: u32 = 0x002b_1da9;
pub const SETTINGS_THIRD_ITEM: u32 = 0x220;
/// The Settings list handler's vtable, which marks it in the "add items"
/// method.
pub const SETTINGS_VTABLE: u32 = 0x0045_b060;
/// The item widgets the handler embeds (`+0x88`, 0x80 bytes each): the two
/// retail rows' and the one [`SETTINGS_THIRD_ITEM`] adds. Rows past these
/// are item widgets of ours.
pub const SETTINGS_EMBEDDED_ITEMS: u32 = 3;
/// The names of our two pages: the rows that open them and their titles.
pub const VIDEO_NAME: &str = "Video";
/// The row on Video that opens the Graphics page, and that page's `goof`
/// page id (`content/ui/settings/graphics.yaml`, `crate::graphics_options`).
pub const GRAPHICS_NAME: &str = "Graphics";
pub const GRAPHICS_PAGE: u32 = 4608;
pub const VOICE_NAME: &str = "Voice";
/// What the Settings list's pane says for each (the pane keeps the title
/// above the description) and the `ui_art::MP_GAMES2` picture it shows.
pub const VIDEO_HELP: &str =
    "Choose the resolution, frame rate and field of view, and how the picture is drawn.";
pub const VOICE_HELP: &str =
    "Choose your microphone and speakers, how you talk to other players, and how loud they sound.";
pub const VIDEO_ART: &str = "icon-video";
pub const VOICE_ART: &str = "icon-voice";

#[path = "video_screen_resolution.rs"]
pub(crate) mod resolution;

use crate::run_opts::NativeTarget;

/// The model of our rows: the Video and Voice screens from the settings that
/// name them, the Video and Voice rows that open them on the Settings list
/// (Voice left out when its screen has no rows), and the controller options
/// on Controls.
pub fn model(store: Arc<Store>, on: Switches) -> Result<Model, String> {
    model_with_native_target(
        store, on, Arc::new(|| settings::NativeTarget::windowed(crate::setting_defs::GUEST_FRAME)),
    )
}

pub fn model_with_native_target(
    store: Arc<Store>,
    on: Switches,
    native: NativeTarget,
) -> Result<Model, String> {
    let mut video = Screen::new(SCREEN).title(VIDEO_NAME);
    if on.video_screen {
        video = video
            .rows_from_settings(&store.defs())
            .with_picker(RESOLUTION.key)
            .with_picker(HUD_POSITION.key)
            .with_picker(LOD_DISTANCE.key)
            .row(Row::page(GRAPHICS_NAME, GRAPHICS_PAGE));
    }
    if !on.fov_row {
        video = video.without(FOV.key);
    }
    let mut controls = ui::extend(List::Controls, speaker_row::VANILLA_ROWS);
    if on.speaker_row {
        controls = controls
            .row(Row::setting(PAD_SPEAKER.key).bool_ids(speaker_row::ON_ID, speaker_row::OFF_ID));
    }
    if on.lightbar_row {
        controls = controls.row(
            Row::setting(PAD_LIGHTBAR.key)
                .bool_ids(speaker_row::LIGHTBAR_TEAM_ID, speaker_row::OFF_ID),
        );
    }
    // The Steam Controller's rows (docs/input/steam-controller.md) sit with
    // the controller and speaker options.
    if on.steam_rows {
        controls = controls
            .row(Row::setting(STEAM_SPEAKER.key).bool_ids(speaker_row::ON_ID, speaker_row::OFF_ID))
            .row(Row::setting(STEAM_SENSITIVITY.key))
            .row(Row::setting(STEAM_LEFT_PAD.key));
    }
    // The iOS touch controls' rows (docs/runtime/ios.md).
    if on.touch_rows {
        controls = controls
            .row(Row::setting(TOUCH_LOOK.key))
            .row(Row::setting(TOUCH_CROUCH.key))
            .row(Row::setting(TOUCH_GYRO.key))
            .row(Row::setting(TOUCH_ACCEL.key))
            .row(
                Row::setting(TOUCH_AUTO_FIRE.key).bool_ids(speaker_row::ON_ID, speaker_row::OFF_ID),
            )
            .row(Row::setting(AIM_ASSIST.key));
    }
    // The superbounce fall assist, opt in (docs/game/superbounce.md, "Hold
    // X: the fall assist"): a press turns it on or off.
    if on.fall_assist_row {
        controls = controls.row(
            Row::setting(SUPERBOUNCE_FALL_ASSIST.key)
                .bool_ids(speaker_row::ON_ID, speaker_row::OFF_ID),
        );
    }
    // Video, then Voice, after the Settings list's retail rows (a row whose
    // screen has no rows is dropped). Voice is the install's
    // (`Scope::Host`), so it is a row here, not on Edit Profile.
    let settings = ui::extend(List::Settings, SETTINGS_ROWS)
        .row(Row::open(SCREEN).help(VIDEO_NAME, VIDEO_HELP, VIDEO_ART))
        .row(Row::open(VOICE_SCREEN).help(VOICE_NAME, VOICE_HELP, VOICE_ART));
    let mut voice = Screen::new(VOICE_SCREEN).title(VOICE_NAME);
    if on.voice_screen {
        voice = voice.rows_from_settings(&store.defs());
    }
    let extensions = vec![controls, settings];
    Model::with_ids(
        store,
        vec![video, voice],
        extensions,
        vec![MODEL_IDS, MORE_MODEL_IDS],
    )
    .map(|m| m.with_native_target(native))
}

/// The Voice screen's id and list.
pub const VOICE_SCREEN: &str = crate::voice_settings::SCREEN;
pub const VOICE_LIST: List = List::Screen(VOICE_SCREEN);

/// How many item widgets of ours the Settings list needs past the three it
/// embeds: our rows past [`SETTINGS_EMBEDDED_ITEMS`].
pub fn settings_extra_items(m: &Model) -> u32 {
    m.count(List::Settings, SETTINGS_ROWS)
        .saturating_sub(SETTINGS_EMBEDDED_ITEMS)
}

/// The item count when the game builds the array named `name` with
/// `retail` rows: ours added for the Controls and Settings lists, else
/// unchanged.
pub fn list_count(m: &Model, name: u32, retail: u32) -> u32 {
    match name {
        speaker_row::LIST_NAME => m.count(List::Controls, retail),
        SETTINGS_LIST_NAME => m.count(List::Settings, retail),
        _ => retail,
    }
}

/// Whether the Settings list just built with `count` rows (array `name`)
/// needs its third item widget: the handler byte at
/// [`SETTINGS_THIRD_ITEM`] set, so slot 19 reports three.
pub fn settings_third_item(name: u32, count: u32) -> bool {
    name == SETTINGS_LIST_NAME && count > SETTINGS_ROWS
}

/// The pane call for row `row` of screen `id`: `true` for our rows on the
/// Settings list, which has no pane (the shown one stays).
pub fn skip_settings_pane(id: i16, row: i16) -> bool {
    id == SETTINGS_SCREEN_ID && row >= SETTINGS_ROWS as i16
}

/// The pane of our row `row` on the Settings list (screen `id`): its title,
/// description and picture. `None` for any other screen or row.
pub fn settings_pane(m: &Model, id: i16, row: i16) -> Option<ui::PaneHelp> {
    if id != SETTINGS_SCREEN_ID || row < SETTINGS_ROWS as i16 {
        return None;
    }
    m.pane(List::Settings, row)
}

/// What a Settings list row text call draws for row `row`: our row's label
/// (its one text, slot 0), or `None` for a retail row.
pub fn settings_text(m: &Model, row: Option<i16>) -> Option<(u32, u32)> {
    let r = m.row(List::Settings, row?)?;
    Some(m.texts(r)[0])
}

/// The player mask a Controls row-chosen call (`[esp+4]` points at a
/// pointer to the player record, whose `+4` is the local player index)
/// opens screens for, as `0x2c8719` computes it: `1 << index`. `None` for an
/// unreadable chain or an index past 3.
pub fn player_mask<M: Gm>(m: &M, esp: u32) -> Option<u32> {
    let p = m.u32(esp.wrapping_add(4))?;
    let record = m.u32(p)?;
    let index = m.u32(record.wrapping_add(4))?;
    (index < 4).then(|| 1 << index)
}

/// The row index a row text call (item at `[esp+4]`) draws.
pub fn text_row<M: Gm>(m: &M, esp: u32) -> Option<i16> {
    let item = m.u32(esp.wrapping_add(4))?;
    speaker_row::item_row(m, item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_glue::{chosen_row, is_ours};
    use crate::setting_defs::{ALL, FPS, PAD_MUTE};
    use crate::ui::{Chosen, RowKind};
    use settings::Value;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake(BTreeMap<u32, u8>);
    impl Gm for Fake {
        fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
            for (i, b) in out.iter_mut().enumerate() {
                match self.0.get(&(addr + i as u32)) {
                    Some(v) => *b = *v,
                    None => return false,
                }
            }
            true
        }
        fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
            for (i, b) in data.iter().enumerate() {
                self.0.insert(addr + i as u32, *b);
            }
            true
        }
    }

    const ESP: u32 = 0x1000;
    const ITEM: u32 = 0x2000;

    fn all() -> Model {
        model(Arc::new(Store::defaults(ALL)), Switches::ALL).unwrap()
    }

    fn text_call(row: i16) -> Fake {
        let mut f = Fake::default();
        f.set_u32(ESP + 4, ITEM);
        f.set_u16(ITEM + 0x70, row as u16);
        f
    }

    fn chosen_call(row: i16) -> Fake {
        let mut f = Fake::default();
        f.set_u32(ESP + 8, 0x7000);
        f.set_u16(0x7000, row as u16);
        f
    }

    /// The label and value texts a row text call for `row` of `list` draws.
    fn drawn(m: &Model, list: List, row: i16) -> Option<(String, String)> {
        let row = m.row(list, text_row(&text_call(row), ESP)?)?;
        let [(0, l), (1, v)] = m.texts(row) else {
            panic!("slots")
        };
        let text = |id| {
            m.strings()
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, t)| t.clone())
        };
        Some((text(l)?, text(v).unwrap_or_else(|| format!("{v:#x}"))))
    }

    /// A press on `row` of `list`, as the row-chosen hook reads it.
    fn press(m: &Model, list: List, row: i16) -> Chosen {
        match chosen_row(&chosen_call(row), ESP).and_then(|r| m.row(list, r)) {
            Some(r) => m.press(r),
            None => Chosen::Nothing,
        }
    }

    fn s(a: &str, b: &str) -> Option<(String, String)> {
        Some((a.into(), b.into()))
    }

    #[test]
    fn rows_follow_the_settings_and_switches() {
        let m = all();
        let kinds: Vec<_> = m.rows(LIST).iter().map(|r| r.kind.clone()).collect();
        assert_eq!(
            kinds,
            [
                RowKind::Setting(RESOLUTION.key),
                RowKind::Setting(FPS.key),
                RowKind::Setting(FOV.key),
                RowKind::Setting(HUD_POSITION.key),
                RowKind::Setting(LOD_DISTANCE.key),
                RowKind::Page(GRAPHICS_PAGE),
            ]
        );
        let store = || Arc::new(Store::defaults(ALL));
        let no_fov = model(
            store(),
            Switches {
                fov_row: false,
                ..Switches::ALL
            },
        )
        .unwrap();
        assert_eq!(no_fov.rows(LIST).len(), 5);
        assert_eq!(m.count(List::Settings, SETTINGS_ROWS), 4);
        assert_eq!(m.count(List::Controls, 6), 12);
        // No Video screen: no Video row on Settings either, and Voice moves up.
        let none = model(
            store(),
            Switches {
                video_screen: false,
                ..Switches::ALL
            },
        )
        .unwrap();
        assert!(none.rows(LIST).is_empty());
        assert_eq!(none.count(List::Controls, 6), 12);
        assert_eq!(none.count(List::Settings, SETTINGS_ROWS), 3);
        assert_eq!(none.index_of(List::Settings, &RowKind::Open(SCREEN)), None);
        assert_eq!(
            none.index_of(List::Settings, &RowKind::Open(VOICE_SCREEN)),
            Some(2)
        );
        let bare = model(
            store(),
            Switches {
                video_screen: false,
                speaker_row: false,
                lightbar_row: false,
                steam_rows: false,
                touch_rows: false,
                fov_row: true,
                fall_assist_row: false,
                voice_screen: true,
            },
        )
        .unwrap();
        assert_eq!(bare.count(List::Controls, 6), 6);
    }

    /// iOS: the touch controls' rows where Steam's would be, drawn with
    /// their values and stepped by a press.
    #[test]
    fn the_touch_rows_take_the_steam_rows_place_on_ios() {
        let ios = Switches {
            lightbar_row: false,
            steam_rows: false,
            touch_rows: true,
            ..Switches::ALL
        };
        let m = model(Arc::new(Store::defaults(ALL)), ios).unwrap();
        assert_eq!(
            m.count(List::Controls, 6),
            14,
            "the speaker's, the touch rows and Fall Assist"
        );
        assert_eq!(drawn(&m, List::Controls, 7), s("Touch Look Speed", "5"));
        assert_eq!(drawn(&m, List::Controls, 8), s("Touch Crouch", "Toggle"));
        assert_eq!(drawn(&m, List::Controls, 9), s("Gyro Aim", "0"));
        assert_eq!(drawn(&m, List::Controls, 10), s("Look Acceleration", "5"));
        assert!(drawn(&m, List::Controls, 11).is_some(), "Touch Auto Fire");
        assert_eq!(speaker_row::VANILLA_ROWS + speaker_row::MAX_VISIBLE_EXTRA, 12);
        assert_eq!(drawn(&m, List::Controls, 12), s("Aim Assist", "Auto"));
        assert_eq!(
            press(&m, List::Controls, 12),
            Chosen::Stepped("controls.aim_assist: default".into())
        );
        assert_eq!(drawn(&m, List::Controls, 12), s("Aim Assist", "Default"));
        assert_eq!(
            drawn(&m, List::Controls, 13).map(|(label, _)| label).as_deref(),
            Some("Fall Assist")
        );
        assert_eq!(drawn(&m, List::Controls, 14), None);
        let desktop = all();
        assert_eq!(desktop.index_of(List::Controls, &RowKind::Setting(AIM_ASSIST.key)), None);
        let platform = model(Arc::new(Store::defaults(ALL)), Switches::PLATFORM).unwrap();
        assert_eq!(
            platform.index_of(List::Controls, &RowKind::Setting(AIM_ASSIST.key)).is_some(),
            cfg!(target_os = "ios")
        );
        assert_eq!(
            m.index_of(List::Controls, &RowKind::Setting(STEAM_SPEAKER.key)),
            None
        );
        const { assert!(!Switches::ALL.touch_rows, "no touch controls off iOS") };
        if cfg!(target_os = "ios") {
            assert_eq!(Switches::PLATFORM, ios);
        } else {
            assert_eq!(
                Switches::PLATFORM,
                Switches {
                    lightbar_row: cfg!(target_os = "macos"),
                    ..Switches::ALL
                }
            );
        }
    }

    #[test]
    fn the_video_row_is_the_settings_lists_third() {
        let m = all();
        assert_eq!(m.index_of(List::Settings, &RowKind::Open(SCREEN)), Some(2));
        assert_eq!(m.index_of(List::Controls, &RowKind::Open(SCREEN)), None);
        assert_eq!(drawn(&m, List::Settings, 2), s("Video", ""));
        assert_eq!(drawn(&m, List::Settings, 3), s("Voice", ""));
        assert_eq!(
            drawn(&m, List::Controls, 6),
            s("Controller Speaker", "0x2000181")
        );
        for r in [0i16, 1, 4, -1] {
            assert_eq!(drawn(&m, List::Settings, r), None, "{r}");
        }
        assert_eq!(
            drawn(&m, List::Controls, 8),
            s("Steam Pad Speaker", "0x2000181")
        );
        assert_eq!(drawn(&m, List::Controls, 9), s("Trackpad Aim", "5"));
        assert_eq!(drawn(&m, List::Controls, 10), s("Left Trackpad", "D-Pad"));
        assert_eq!(
            drawn(&m, List::Controls, 11).map(|(label, _)| label).as_deref(),
            Some("Fall Assist")
        );
        assert_eq!(drawn(&m, List::Controls, 12), None);
        // The Settings row text draws one text: the label, in slot 0.
        let title = m.title_id(SCREEN).unwrap();
        assert_eq!(settings_text(&m, Some(2)), Some((0, title)));
        assert_eq!(settings_text(&m, Some(1)), None, "Game Variants is retail");
        assert_eq!(settings_text(&m, None), None);
        assert_eq!(press(&m, List::Settings, 2), Chosen::Open(SCREEN));
        assert_eq!(press(&m, List::Settings, 3), Chosen::Open(VOICE_SCREEN));
        assert_eq!(press(&m, List::Settings, 0), Chosen::Nothing);
        assert_eq!(press(&m, List::Settings, 1), Chosen::Nothing);
        let no_speaker = model(
            Arc::new(Store::defaults(ALL)),
            Switches {
                speaker_row: false,
                ..Switches::ALL
            },
        )
        .unwrap();
        assert_eq!(
            no_speaker.index_of(List::Settings, &RowKind::Open(SCREEN)),
            Some(2)
        );
        assert_eq!(no_speaker.count(List::Controls, 6), 11, "Steam, Lightbar and Fall Assist");
        assert_eq!(
            no_speaker.index_of(List::Controls, &RowKind::Setting(STEAM_SPEAKER.key)),
            Some(7)
        );
        let no_steam = model(
            Arc::new(Store::defaults(ALL)),
            Switches {
                steam_rows: false,
                ..Switches::ALL
            },
        )
        .unwrap();
        assert_eq!(no_steam.count(List::Controls, 6), 9, "Speaker, Lightbar and Fall Assist");
    }

    /// The superbounce fall assist is off until the player turns it on
    /// from its Controls row.
    #[test]
    fn the_fall_assist_row_turns_the_assist_on_and_off() {
        let store = Arc::new(Store::defaults(ALL));
        let on = store.handle::<bool>(SUPERBOUNCE_FALL_ASSIST.key);
        let m = model(Arc::clone(&store), Switches::ALL).unwrap();
        let row = m
            .index_of(
                List::Controls,
                &RowKind::Setting(SUPERBOUNCE_FALL_ASSIST.key),
            )
            .expect("a Fall Assist row");
        assert!(!on.get(), "off by default");
        assert!(matches!(press(&m, List::Controls, row), Chosen::Stepped(_)));
        assert!(on.get());
        press(&m, List::Controls, row);
        assert!(!on.get());
        let without = model(
            store,
            Switches {
                fall_assist_row: false,
                ..Switches::ALL
            },
        )
        .unwrap();
        assert_eq!(
            without.index_of(
                List::Controls,
                &RowKind::Setting(SUPERBOUNCE_FALL_ASSIST.key)
            ),
            None
        );
    }

    #[test]
    fn video_and_voice_show_their_own_pane() {
        let m = all();
        let video = settings_pane(&m, SETTINGS_SCREEN_ID, 2).unwrap();
        let voice = settings_pane(&m, SETTINGS_SCREEN_ID, 3).unwrap();
        let text = |id: u32| m.strings().iter().find(|(i, _)| *i == id).unwrap().1.as_str();
        assert_eq!(m.text(video.title), Some("Video"));
        assert_eq!(m.text(voice.description), Some(VOICE_HELP));
        assert_eq!(text(video.title), "Video");
        assert_eq!(text(video.description), VIDEO_HELP);
        assert_eq!(text(voice.title), "Voice");
        assert_eq!(text(voice.description), VOICE_HELP);
        assert_eq!(video.image, crate::ui_art::MP_GAMES2.image("icon-video"));
        assert_eq!(voice.image, crate::ui_art::MP_GAMES2.image("icon-voice"));
        assert_ne!(video.image, voice.image);
        assert!(video.image.is_some() && voice.image.is_some());
        // Retail rows and other screens keep retail's pane.
        assert_eq!(settings_pane(&m, SETTINGS_SCREEN_ID, 0), None);
        assert_eq!(settings_pane(&m, SETTINGS_SCREEN_ID, 1), None);
        assert_eq!(settings_pane(&m, speaker_row::SCREEN_ID, 2), None);
        assert_eq!(settings_pane(&m, SETTINGS_SCREEN_ID, 4), None);
    }

    #[test]
    fn the_pane_copy_is_short_plain_british() {
        for t in [VIDEO_HELP, VOICE_HELP] {
            assert!(t.ends_with('.') && !t.contains('\u{2014}') && !t.contains('\u{2013}'), "{t}");
            assert!(t.len() <= 100, "{t}");
        }
    }

    #[test]
    fn the_settings_list_gets_a_third_widget_and_no_pane_for_it() {
        let m = all();
        let n = list_count(&m, SETTINGS_LIST_NAME, SETTINGS_ROWS);
        assert_eq!(n, 4);
        assert!(settings_third_item(SETTINGS_LIST_NAME, n));
        assert_eq!(settings_extra_items(&m), 1, "Voice is the fourth widget");
        assert!(!settings_third_item(SETTINGS_LIST_NAME, 2), "not grown");
        assert!(!settings_third_item(speaker_row::LIST_NAME, 7));
        // A Settings list built with another count is not the one we know.
        assert_eq!(list_count(&m, SETTINGS_LIST_NAME, 4), 4);
        assert!(skip_settings_pane(SETTINGS_SCREEN_ID, 2));
        assert!(skip_settings_pane(SETTINGS_SCREEN_ID, 3));
        assert!(!skip_settings_pane(SETTINGS_SCREEN_ID, 0));
        assert!(!skip_settings_pane(SETTINGS_SCREEN_ID, 1));
        assert!(!skip_settings_pane(speaker_row::SCREEN_ID, 2));
        assert!(!skip_settings_pane(
            crate::skulls_menu::DIFFICULTY_SCREEN_ID,
            2
        ));
    }

    /// The Settings list's extra rows are Video then Voice, in that order:
    /// they open those screens and carry those labels.
    #[test]
    fn the_settings_lists_extra_rows_are_video_then_voice() {
        let m = all();
        let rows = m.rows(List::Settings);
        assert_eq!(
            rows.iter().map(|r| r.kind.clone()).collect::<Vec<_>>(),
            [RowKind::Open(SCREEN), RowKind::Open(VOICE_SCREEN)]
        );
        assert_eq!(m.count(List::Settings, SETTINGS_ROWS), SETTINGS_ROWS + 2);
        for (i, (screen, label)) in [(SCREEN, "Video"), (VOICE_SCREEN, "Voice")]
            .into_iter()
            .enumerate()
        {
            let row = SETTINGS_ROWS as i16 + i as i16;
            assert_eq!(m.index_of(List::Settings, &RowKind::Open(screen)), Some(row));
            assert_eq!(press(&m, List::Settings, row), Chosen::Open(screen));
            assert_eq!(drawn(&m, List::Settings, row), s(label, ""), "{label}");
        }
    }

    /// The pages are named by one word, as the rows that open them.
    #[test]
    fn the_page_titles_are_video_and_voice() {
        let m = all();
        assert_eq!(m.screen(SCREEN).unwrap().title, "Video");
        assert_eq!(m.screen(VOICE_SCREEN).unwrap().title, "Voice");
        assert_eq!((VIDEO_NAME, VOICE_NAME), ("Video", "Voice"));
        let texts: Vec<&str> = m.strings().iter().map(|(_, t)| t.as_str()).collect();
        for gone in ["Video Settings", "Voice Chat"] {
            assert!(!texts.contains(&gone), "{gone}");
        }
    }

    /// Edit Profile (screen 38) is retail: no extension of the model
    /// grows or labels a list that could be it, and no screen of ours takes
    /// its place.
    #[test]
    fn no_extension_touches_edit_profile() {
        const EDIT_PROFILE_SCREEN: i16 = 38;
        let m = all();
        // The model's retail lists are the Settings and Controls lists, whose
        // screens are 19 and 39; no list stands for Edit Profile.
        assert_eq!(m.extended_lists(), [List::Controls, List::Settings]);
        assert_ne!(SETTINGS_SCREEN_ID, EDIT_PROFILE_SCREEN);
        assert_ne!(speaker_row::SCREEN_ID, EDIT_PROFILE_SCREEN);
        // Edit Profile's row array is named at `0x45bfd8`; no list hook
        // grows it.
        const EDIT_PROFILE_LIST_NAME: u32 = 0x0045_bfd8;
        for retail in [0, 5, 6, 7] {
            assert_eq!(list_count(&m, EDIT_PROFILE_LIST_NAME, retail), retail);
        }
        assert!(!skip_settings_pane(EDIT_PROFILE_SCREEN, 4));
        assert!(!skip_settings_pane(EDIT_PROFILE_SCREEN, 6));
        // Its rows take no Voice Chat row from any model.
        let texts: Vec<&str> = m.strings().iter().map(|(_, t)| t.as_str()).collect();
        assert!(!texts.contains(&"Voice Chat"));
    }

    #[test]
    fn the_controls_list_grows_by_our_rows() {
        let m = all();
        assert_eq!(list_count(&m, speaker_row::LIST_NAME, 6), 12);
        assert_eq!(list_count(&m, speaker_row::LIST_NAME, 4), 4);
        assert_eq!(list_count(&m, crate::layout_glue::LIST_NAME, 6), 6);
        assert_eq!(list_count(&m, 0x1234, 6), 6);
    }

    #[test]
    fn the_player_mask_is_read_as_the_row_handler_reads_it() {
        for index in 0..4u32 {
            let mut f = Fake::default();
            f.set_u32(ESP + 4, 0x5000);
            f.set_u32(0x5000, 0x6000);
            f.set_u32(0x6004, index);
            assert_eq!(player_mask(&f, ESP), Some(1 << index));
        }
        let mut f = Fake::default();
        f.set_u32(ESP + 4, 0x5000);
        f.set_u32(0x5000, 0x6000);
        f.set_u32(0x6004, 4);
        assert_eq!(player_mask(&f, ESP), None);
        assert_eq!(player_mask(&Fake::default(), ESP), None);
    }

    #[test]
    fn every_row_draws_its_label_and_value_as_before() {
        let m = all();
        assert_eq!(
            m.line(m.row(LIST, 0).unwrap()),
            "Resolution: Native (640x480)"
        );
        assert_eq!(drawn(&m, LIST, 1), s("Frame Rate", "30"));
        assert_eq!(drawn(&m, LIST, 2), s("Field of View", "70"));
        assert_eq!(drawn(&m, LIST, 3), s("HUD Position", "Pinned"));
        assert_eq!(drawn(&m, LIST, 4), s("LOD Distance", "Highest"));
        // The Graphics row opens its page and shows no value; the page's own
        // rows (Lighting, Shadows, ...) are not on this list.
        assert_eq!(drawn(&m, LIST, 5), s("Graphics", ""));
        assert_eq!(drawn(&m, LIST, 6), None);
        assert!(!m.strings().iter().any(|(_, t)| t == "Lighting"), "the page's rows are not Video's");
        assert_eq!(drawn(&m, LIST, -1), None);
    }

    /// The Halo 1 choices are made per game on the Halo 1 options screens
    /// (`crate::h1_options`), not in Settings.
    #[test]
    fn the_halo1_choices_are_not_on_the_video_screen() {
        use crate::setting_defs::{HALO1_ASSETS, HALO1_HUD, HALO1_SANDBOX};
        let m = all();
        for key in [HALO1_SANDBOX.key, HALO1_ASSETS.key, HALO1_HUD.key] {
            assert!(
                !m.rows(LIST).iter().any(|r| r.kind == RowKind::Setting(key)),
                "{key}"
            );
        }
    }

    #[test]
    fn pressing_steps_the_row_saves_it_and_applies_it_at_once() {
        let dir = std::env::temp_dir().join(format!("h2-video-{}-press", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = settings::path_in(&dir);
        std::fs::write(&path, "[pad_speaker]\nenabled = false\n").unwrap();
        let store = Arc::new(Store::load(ALL, Some(&path), &|_| None, &[]).0);
        let fov = store.handle::<u32>(FOV.key);
        let fps = store.handle::<u32>(FPS.key);
        let resolution = store.handle::<settings::Resolution>(RESOLUTION.key);
        let mute = store.handle::<bool>(PAD_MUTE.key);
        // What the window, the view backend and the HID thread are told.
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        for key in [FPS.key, RESOLUTION.key, PAD_MUTE.key] {
            let told = Arc::clone(&told);
            store.on_change(key, move |v| told.lock().unwrap().push((key, *v)));
        }
        let m = model(Arc::clone(&store), Switches::ALL).unwrap();
        assert_eq!(
            press(&m, LIST, 1),
            Chosen::Stepped("graphics.fps: 60".into())
        );
        assert_eq!(drawn(&m, LIST, 1), s("Frame Rate", "60"));
        assert_eq!(fps.get(), 60, "applies at once");
        press(&m, LIST, 1);
        press(&m, LIST, 1);
        assert_eq!(drawn(&m, LIST, 1), s("Frame Rate", "Uncapped"));
        assert_eq!(fps.get(), 0);
        press(&m, LIST, 1);
        assert_eq!(drawn(&m, LIST, 1), s("Frame Rate", "30"));
        assert_eq!(
            press(&m, LIST, 2),
            Chosen::Stepped("graphics.fov: 75".into())
        );
        assert_eq!(drawn(&m, LIST, 2), s("Field of View", "75"));
        assert_eq!(fov.get(), 75, "applies at once");
        use crate::ui_kit::picker;
        assert_eq!(press(&m, LIST, 0), Chosen::Open(picker::NAME));
        let pick = picker::current().unwrap();
        assert_eq!(pick.values, ["Native (640x480)", "640x480"]);
        assert_eq!(pick.current, 0);
        (pick.set)(1);
        assert_eq!(m.line(m.row(LIST, 0).unwrap()), "Resolution: 640x480");
        assert_eq!(resolution.get(), settings::Resolution::Fixed(640, 480));
        assert_eq!(press(&m, LIST, 3), Chosen::Open(picker::NAME));
        let pick = picker::current().unwrap();
        assert_eq!(pick.values, ["Centered", "Pinned"]);
        assert_eq!(pick.current, 1);
        (pick.set)(0);
        assert_eq!(drawn(&m, LIST, 3), s("HUD Position", "Centered"));
        assert_eq!(press(&m, List::Settings, 2), Chosen::Open(SCREEN));
        assert_eq!(
            drawn(&m, List::Controls, 6),
            s("Controller Speaker", "0x3000182")
        );
        press(&m, List::Controls, 6);
        assert_eq!(
            drawn(&m, List::Controls, 6),
            s("Controller Speaker", "0x2000181")
        );
        // The Steam Controller's rows step and save like the speaker's.
        assert_eq!(
            press(&m, List::Controls, 8),
            Chosen::Stepped("steam_pad.speaker: false".into())
        );
        assert_eq!(drawn(&m, List::Controls, 9), s("Trackpad Aim", "5"));
        press(&m, List::Controls, 9);
        assert_eq!(drawn(&m, List::Controls, 9), s("Trackpad Aim", "6"));
        press(&m, List::Controls, 10);
        assert_eq!(drawn(&m, List::Controls, 10), s("Left Trackpad", "Stick"));
        assert_eq!(
            press(&m, VOICE_LIST, 8),
            Chosen::Stepped("voice.mute_button: false".into())
        );
        assert_eq!(drawn(&m, VOICE_LIST, 8), s("Mute Button", "Off"));
        assert!(!mute.get(), "applies at once");
        // Each change reached its listener, in order, once.
        assert_eq!(
            *told.lock().unwrap(),
            [
                (FPS.key, Value::Int(60)),
                (FPS.key, Value::Int(120)),
                (FPS.key, Value::Int(0)),
                (FPS.key, Value::Int(30)),
                (
                    RESOLUTION.key,
                    settings::Resolution::Fixed(640, 480).value()
                ),
                (PAD_MUTE.key, Value::Bool(false)),
            ]
        );
        // Rows past ours, or no row, are not ours.
        assert_eq!(press(&m, LIST, 5), Chosen::Page(GRAPHICS_PAGE), "Graphics opens its page");
        assert_eq!(press(&m, LIST, 7), Chosen::Nothing);
        assert_eq!(press(&m, List::Controls, 5), Chosen::Nothing);
        assert_eq!(press(&m, List::Controls, 12), Chosen::Nothing);
        // Saved as the old code saved them; other keys kept.
        let t: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(t["graphics"]["fov"].as_integer(), Some(75));
        assert_eq!(t["graphics"]["fps"].as_integer(), Some(30));
        assert_eq!(t["graphics"]["resolution"].as_str(), Some("640x480"));
        assert!(t["graphics"].get("lighting").is_none());
        assert_eq!(t["pad_speaker"]["enabled"].as_bool(), Some(true));
        assert_eq!(t["voice"]["mute_button"].as_bool(), Some(false));
        assert_eq!(t["steam_pad"]["speaker"].as_bool(), Some(false));
        assert_eq!(t["steam_pad"]["sensitivity"].as_integer(), Some(6));
        assert_eq!(t["steam_pad"]["left_pad"].as_str(), Some("stick"));
        let next = Store::load(ALL, Some(&path), &|_| None, &[]).0;
        assert_eq!(
            next.get(RESOLUTION.key),
            Some(settings::Resolution::Fixed(640, 480).value())
        );
        assert_eq!(next.get(HUD_POSITION.key), Some(Value::Int(0)));
    }

    #[test]
    fn native_follows_a_resize_and_an_open_pick_keeps_its_values() {
        use crate::ui_kit::picker;
        let studio = settings::NativeTarget {
            fullscreen: true,
            ..settings::NativeTarget::windowed((5120, 2880))
        };
        let dims = Arc::new(std::sync::Mutex::new(studio));
        let read = Arc::clone(&dims);
        let m = model_with_native_target(
            Arc::new(Store::defaults(ALL)),
            Switches::ALL,
            Arc::new(move || *read.lock().unwrap()),
        )
        .unwrap();
        let row = m.row(LIST, 0).unwrap();
        let slot = m.texts(row)[1].1;
        m.bind_resolution_slot(&[(slot, 0x8000)]);
        let studio = resolution::label(settings::Resolution::Native, studio);
        assert_eq!(m.resolution_write(), Some((0x8000, format!("{studio}\0").into_bytes())));
        assert_eq!(m.line(row), format!("Resolution: {studio}"));
        assert_eq!(m.press(row), Chosen::Open(picker::NAME));
        let open = picker::current().unwrap();
        *dims.lock().unwrap() = settings::NativeTarget::windowed((2560, 1600));
        assert_eq!(
            m.resolution_write(),
            Some((0x8000, b"Native (2560x1600)\0".to_vec()))
        );
        assert_eq!(m.line(row), "Resolution: Native (2560x1600)");
        (open.set)(2);
        assert_eq!(m.line(row), "Resolution: 1920x1080");
        assert_eq!(m.press(row), Chosen::Open(picker::NAME));
        let next = picker::current().unwrap();
        assert_eq!(next.values[0], "Native (2560x1600)");
        assert_eq!(next.values[next.current], "1920x1080");
    }

    #[test]
    fn lod_distance_opens_a_picker_and_only_a_selection_changes_it() {
        use crate::ui_kit::picker;
        let m = all();
        let row = m.index_of(LIST, &RowKind::Setting(LOD_DISTANCE.key)).unwrap();
        let lod = m.store().handle::<u32>(LOD_DISTANCE.key);
        assert_eq!(press(&m, LIST, row), Chosen::Open(picker::NAME));
        let pick = picker::current().unwrap();
        assert_eq!(pick.values, ["Retail", "0.5x", "1x", "1.5x", "2x", "3x", "4x", "Highest"]);
        assert_eq!(pick.values[pick.current], "Highest");
        assert_eq!(lod.get(), crate::setting_defs::LOD_HIGHEST, "opening leaves the current value alone");
        (pick.set)(3);
        assert_eq!(lod.get(), 3);
        assert_eq!(drawn(&m, LIST, row), s("LOD Distance", "1.5x"));
        assert_eq!(press(&m, LIST, row), Chosen::Open(picker::NAME));
        assert_eq!(picker::current().unwrap().current, 3);
        m.store().force(LOD_DISTANCE.key, Value::Int(8), "locked").unwrap();
        assert!(matches!(press(&m, LIST, row), Chosen::Stepped(_)));
        assert_eq!(drawn(&m, LIST, row), s("LOD Distance", "4x"));
    }

    #[test]
    fn locked_rows_say_so_and_do_not_move() {
        let env = |k: &str| (k == "H2_FPS").then(|| "120".to_string());
        let store = Arc::new(Store::load(ALL, None, &env, &[]).0);
        let m = model(store, Switches::ALL).unwrap();
        assert_eq!(
            press(&m, LIST, 1),
            Chosen::Stepped("graphics.fps: set by H2_FPS; row locked".into())
        );
        assert_eq!(drawn(&m, LIST, 1), s("Frame Rate", "120"));
    }

    #[test]
    fn strings_are_ours_distinct_and_say_what_they_show() {
        let m = all();
        let all = m.strings();
        let text = |t: &str| all.iter().any(|(_, s)| s == t);
        for t in [
            "Video",
            "Voice",
            "Uncapped",
            "60",
            "HUD Position",
            "Centered",
            "Pinned",
            "Off",
            "150",
            "30",
            "",
        ] {
            assert!(text(t), "{t:?}");
        }
        // Every row applies at once: none says "(restart)". The Halo 1
        // choices are on their own screens (crate::h1_options).
        assert!(!all.iter().any(|(_, s)| s.contains("(restart)")), "{all:?}");
        assert!(!text("Halo 1 Maps"));
        let mut ids: Vec<u32> = all.iter().map(|(i, _)| *i).collect();
        assert!(ids.iter().all(|i| is_ours(*i) && is_model_id(*i)));
        ids.extend(
            crate::layout_glue::served_strings(true, true)
                .iter()
                .map(|(i, _)| *i),
        );
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "no id is used twice");
    }
}
