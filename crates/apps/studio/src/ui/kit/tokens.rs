//! The kit's tokens: what a component may be painted with, how big it is
//! and what its text is set in. The colours are the theme's
//! (`crate::theme`), under the names the components use.
//!
//! Sizes stand on 4 points; a form has 2 between two of its boxes
//! (docs/apps/studio/component-kit.md, "Sizes").

pub(crate) mod density;

use crate::theme::rgb;

pub(crate) use crate::theme::{
    ACCENT, ACCENT_BRIGHT as LINK, CANVAS as DOCUMENT, CARD_HEAD as BAND, CHROME as WINDOW, CONTROL_BORDER as FIELD_LINE,
    CONTROL_BORDER_RAISED as BUTTON_LINE, DIM, DISABLED, ERROR, INFO, INPUT as FIELD, MENU_HOVER, OK, PANE, POPUP, POPUP_HOVER, PRIMARY_HOVER as ACCENT_HOVER,
    PRIMARY_PRESS as ACCENT_PRESS, RAISED as BUTTON, RAISED_HOVER as BUTTON_HOVER, RAISED_PRESS as BUTTON_PRESS, RULE as LINE, SELECT as SELECTED,
    SELECT_INK as ON_SELECTED, SELECT_NOTE as ON_SELECTED_NOTE, TEXT, WARN, WELL, WELL_HOVER as FIELD_HOVER,
};

/// A field's label, a pane's title at rest: between [`TEXT`] and [`DIM`].
pub(crate) const LABEL: [f32; 4] = grey(0xd0);
/// A designed poster's tones: `lit` at its top, `deep` at its foot, and
/// `ink` for its ring, glyph and eyebrow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Poster {
    pub lit: [f32; 4],
    pub deep: [f32; 4],
    pub ink: [f32; 4],
}

/// One tone a game and mode: cool for a campaign, warm for multiplayer,
/// each game its own hue; slate for anything else.
pub const POSTER_H2_CAMPAIGN: Poster = Poster { lit: rgb(48, 80, 124), deep: rgb(15, 22, 35), ink: ACCENT };
pub const POSTER_H2_MULTIPLAYER: Poster =
    Poster { lit: rgb(120, 86, 46), deep: rgb(34, 24, 15), ink: rgb(228, 191, 153) };
pub const POSTER_H1_CAMPAIGN: Poster = Poster { lit: rgb(40, 94, 84), deep: rgb(13, 30, 28), ink: rgb(130, 208, 199) };
pub const POSTER_H1_MULTIPLAYER: Poster =
    Poster { lit: rgb(88, 94, 50), deep: rgb(26, 28, 15), ink: rgb(206, 210, 146) };
pub const POSTER_H3_CAMPAIGN: Poster = Poster { lit: rgb(78, 62, 122), deep: rgb(23, 19, 38), ink: rgb(195, 173, 235) };
pub const POSTER_H3_MULTIPLAYER: Poster =
    Poster { lit: rgb(116, 58, 78), deep: rgb(34, 17, 24), ink: rgb(236, 170, 188) };
pub const POSTER_OTHER: Poster = Poster { lit: rgb(60, 66, 76), deep: rgb(21, 23, 28), ink: DIM };

pub(crate) const TOOLTIP_LINE: [f32; 4] = rgb(90, 90, 96);
/// The outer edge of a dialog.
pub(crate) const DIALOG_LINE: [f32; 4] = rgb(74, 74, 80);
pub(crate) const DIALOG_HEAD: [f32; 4] = rgb(53, 53, 58);
pub(crate) const DIALOG_FOOT: [f32; 4] = rgb(37, 37, 39);
pub(crate) const DIALOG_RULE: [f32; 4] = rgb(28, 28, 30);
pub(crate) const DIALOG_WELL: [f32; 4] = rgb(30, 30, 32);
pub(crate) const DIALOG_PICK: [f32; 4] = rgb(14, 99, 156);
pub(crate) const DIALOG_LABEL: [f32; 4] = rgb(180, 180, 184);
pub(crate) const DIALOG_DANGER: [f32; 4] = rgb(194, 85, 72);
pub(crate) const DIALOG_LOSS: [f32; 4] = rgb(255, 180, 168);
pub(crate) const DIALOG_ERROR: [f32; 4] = rgb(255, 157, 143);
/// Guides stand over dark picture pixels in either appearance.
pub(crate) const STAGE_GOLD: [f32; 4] = rgb(233, 193, 90);
pub(crate) const STAGE_LINK: [f32; 4] = rgb(86, 170, 255);
pub(crate) const POSE_BG: [f32; 4] = rgb(31, 31, 33);
pub(crate) const POSE_BONE: [f32; 4] = rgb(103, 167, 211);
pub(crate) const POSE_JOINT: [f32; 4] = rgb(197, 226, 244);
/// The selected row of a pane that has not got the keyboard.
pub(crate) const SELECTED_IDLE: [f32; 4] = rgb(63, 63, 69);
/// The dots of a pane's grip, and on a focused pane's title.
pub(crate) const GRIP: [f32; 4] = [0.275, 0.275, 0.29, 1.0];
pub(crate) const GRIP_FOCUSED: [f32; 4] = [0.35, 0.66, 0.87, 1.0];
/// Between two groups of tools.
pub(crate) const TOOL_LINE: [f32; 4] = GRIP;
/// A tool under the pointer on the accent: a tab's pin and cross.
pub(crate) const ON_ACCENT_HOVER: [f32; 4] = [0.32, 0.69, 0.94, 1.0];
/// A selected card, under its picture.
pub(crate) const SELECTED_CARD: [f32; 4] = [0.122, 0.231, 0.341, 1.0];
/// A form's row under the pointer, darker than its boxes.
pub(crate) const ROW_LIT: [f32; 4] = crate::theme::Surface::Sidebar.hover();
/// The ground of a list inside a form.
pub(crate) const LIST: [f32; 4] = [0.169, 0.169, 0.184, 1.0];
/// How far a number with known ends goes, behind its digits.
pub(crate) const DIRECTION_SHADE: [f32; 4] = crate::theme::sky::BALL_SHADE;
pub(crate) const DIRECTION_LIT: [f32; 4] = crate::theme::sky::BALL_LIT;
pub(crate) const DIRECTION_MARK: [f32; 4] = crate::theme::sky::SUN;
pub(crate) const VALUE: [f32; 4] = [0.122, 0.29, 0.42, 1.0];
/// The entries picked in a list.
pub(crate) const PICKED: [f32; 4] = [0.145, 0.322, 0.502, 1.0];
/// A value set for one level alone.
pub(crate) const LIMIT_FULL: [f32; 4] = rgb(113, 51, 47);
pub(crate) const LIMIT_WARN: [f32; 4] = rgb(116, 97, 45);
pub(crate) const GOLD: [f32; 4] = WARN;
/// A category band's top edge.
pub(crate) const BAND_EDGE: [f32; 4] = [0.29, 0.29, 0.31, 1.0];
/// A track of the timeline that belongs to the one over it.
pub(crate) const TRACK_SUB: [f32; 4] = [0.125, 0.125, 0.133, 1.0];
/// A keyframe.
pub(crate) const KEYFRAME: [f32; 4] = [0.91, 0.757, 0.353, 1.0];
/// The rails at a form's left, in turn: two that touch never match.
pub(crate) const RAILS: [[f32; 4]; 4] = [[0.247, 0.498, 0.71, 1.0], [0.361, 0.604, 0.314, 1.0], [0.725, 0.541, 0.227, 1.0], [0.541, 0.435, 0.753, 1.0]];

/// What a timeline's bar is, by its colour.
pub(crate) mod ink {
    pub(crate) const PARTICLE: [f32; 4] = [0.627, 0.365, 0.227, 1.0];
    pub(crate) const SOUND: [f32; 4] = [0.18, 0.478, 0.42, 1.0];
    pub(crate) const LIGHT: [f32; 4] = [0.627, 0.522, 0.227, 1.0];
    pub(crate) const PICTURE: [f32; 4] = [0.243, 0.42, 0.604, 1.0];
    pub(crate) const THING: [f32; 4] = [0.42, 0.361, 0.604, 1.0];
    pub(crate) const EVENT: [f32; 4] = [0.518, 0.318, 0.216, 1.0];
    pub(crate) const PERSON: [f32; 4] = [0.29, 0.478, 0.275, 1.0];
    pub(crate) const TITLE: [f32; 4] = [0.42, 0.42, 0.451, 1.0];
}

/// What a node's line carries, by the colour of its dots.
pub(crate) mod wire {
    pub(crate) const COLOUR: [f32; 4] = [0.851, 0.604, 0.306, 1.0];
    pub(crate) const NUMBER: [f32; 4] = [0.561, 0.714, 0.851, 1.0];
    pub(crate) const DIRECTION: [f32; 4] = [0.725, 0.541, 0.878, 1.0];
    pub(crate) const PLACE: [f32; 4] = [0.486, 0.765, 0.431, 1.0];
}

/// A shadow on the page, a stripe on a bar, and what is under a label
/// that floats over everything.
pub(crate) const SHADE: [f32; 4] = [0.0, 0.0, 0.0, 0.25];
pub(crate) const STRIPE: [f32; 4] = [0.0, 0.0, 0.0, 0.35];
pub(crate) const LABEL_SHADE: [f32; 4] = [0.0, 0.0, 0.0, 0.5];
/// The bars over and under a wide picture.
pub(crate) const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// A mark on a picture of any colour: its line, the edge round the line,
/// and what is less than the line.
pub(crate) const MARK: [f32; 4] = [1.0; 4];
pub(crate) const MARK_EDGE: [f32; 4] = [0.0, 0.0, 0.0, 0.8];
pub(crate) const MARK_PART: [f32; 4] = [1.0, 1.0, 1.0, 0.6];
/// What a piece of a model that is drawn here is, until it has a material.
pub(crate) const NO_MATERIAL: [f32; 4] = [0.6, 0.6, 0.6, 1.0];
/// Words on a colour that is light.
pub(crate) const ON_LIGHT: [f32; 4] = grey(0x1d);
/// The squares seen through a colour that is not solid.
pub(crate) const SQUARES: [[f32; 4]; 2] = [[0.35, 0.35, 0.35, 1.0], [0.55, 0.55, 0.55, 1.0]];
/// The lower half of a day's line: the ground under its sky.
pub(crate) const DAY_GROUND: [f32; 4] = [0.0, 0.0, 0.0, 0.45];
/// The Kit page's stand-in for the 3D picture, top and foot.
pub(crate) const SAMPLE_VIEW: [[f32; 4]; 2] = [[0.24, 0.42, 0.58, 1.0], [0.42, 0.42, 0.29, 1.0]];

/// The colours the Kit page's samples hold: a day's horizon from midnight
/// to midnight, a fog as it goes away, a glow as it cools, and smoke.
pub(crate) mod sample {
    pub(crate) const ARMOUR: [f32; 3] = [0.0, 0.48, 0.8];
    pub(crate) const LAMP: [f32; 3] = [6.0, 3.4, 1.2];
    pub(crate) const DAY_TIMES: [[f32; 3]; 4] = [[0.01, 0.015, 0.04], [0.9, 0.32, 0.12], [0.25, 0.5, 1.0], [1.4, 0.35, 0.1]];
    pub(crate) const SKY_HEIGHTS: [[f32; 3]; 3] = [[0.05, 0.12, 0.35], [0.2, 0.4, 0.75], [0.85, 0.6, 0.4]];
    pub(crate) const HORIZON: [[f32; 4]; 5] = [NIGHT, [0.8, 0.42, 0.24, 1.0], [0.35, 0.58, 0.9, 1.0], [0.85, 0.36, 0.18, 1.0], NIGHT];
    const NIGHT: [f32; 4] = [0.02, 0.03, 0.08, 1.0];
    pub(crate) const FOG: [[f32; 4]; 3] = [[0.4, 0.5, 0.6, 0.0], [0.4, 0.5, 0.6, 0.6], [0.7, 0.75, 0.8, 1.0]];
    pub(crate) const GLOW: [[f32; 4]; 4] = [[1.0, 0.9, 0.5, 1.0], [1.0, 0.5, 0.1, 1.0], [0.5, 0.1, 0.05, 1.0], [0.1, 0.1, 0.1, 0.0]];
    pub(crate) const SMOKE: [f32; 4] = [0.5, 0.45, 0.4, 0.6];
}

/// The night under the ring, and the words, the edge and the foot of a
/// picture of it.
pub(crate) const SPACE: [f32; 4] = [0.02, 0.027, 0.047, 1.0];
pub(crate) const SPLASH_LABEL: [f32; 4] = [0.784, 0.824, 0.863, 1.0];
pub(crate) const SPLASH_TEXT: [f32; 4] = [0.875, 0.898, 0.918, 1.0];
pub(crate) const SPLASH_DIM: [f32; 4] = [0.553, 0.596, 0.639, 1.0];
pub(crate) const SPLASH_EDGE: [f32; 4] = [1.0, 1.0, 1.0, 0.165];
pub(crate) const STEP_DONE: [f32; 4] = rgb(44, 90, 44);
/// Between two rows of a box on a page.
pub(crate) const ROW_LINE: [f32; 4] = [0.188, 0.188, 0.2, 1.0];
pub(crate) const TREE_OPEN: [[f32; 4]; 2] = [rgb(48, 48, 53), rgb(43, 43, 47)];
pub(crate) const TREE_DEPTH_TWO: [f32; 4] = rgb(32, 32, 35);
pub(crate) const TREE_DEPTH_DEEP: [f32; 4] = rgb(27, 27, 30);
pub(crate) const TREE_HOVER: [f32; 4] = rgb(55, 55, 61);
pub(crate) const TREE_GUIDE: [f32; 4] = rgb(85, 85, 92);
pub(crate) const TREE_LINK: [f32; 4] = rgb(240, 180, 60);

/// The status bar while a level is played, and with nothing open.
pub(crate) const PLAYING: [f32; 4] = [0.796, 0.333, 0.012, 1.0];
pub(crate) const NOTHING_OPEN: [f32; 4] = [0.431, 0.14, 0.46, 1.0];
/// Play while the game runs.
pub(crate) const PLAY_ON: [f32; 4] = [0.353, 0.204, 0.063, 1.0];
/// The cells of a grid that say what the picture shows.
pub(crate) const ON_NOW: [f32; 4] = PLAY_ON;
/// Over a picture: a model's bones, and the points things go on.
pub(crate) const BONE: [f32; 4] = [0.941, 0.894, 0.259, 1.0];
pub(crate) const POINT: [f32; 4] = [0.8, 0.475, 0.655, 1.0];
/// Shadow under a label projected over a picture.
pub(crate) const OVERLAY_TEXT_SHADOW: [f32; 4] = crate::theme::black(0.9);
/// Over a picture: the edges of a mesh, one pixel of the screen wide, a face
/// of it that is picked, and the one under the pointer.
pub(crate) const MESH_EDGE: [f32; 4] = [1.0, 1.0, 1.0, 0.3];
/// The lines of what stands round the part in hand.
pub(crate) const MESH_AROUND: [f32; 4] = [1.0, 1.0, 1.0, 0.14];
pub(crate) const MESH_FACE: [f32; 4] = [ACCENT[0], ACCENT[1], ACCENT[2], 0.18];
pub(crate) const MESH_UNDER: [f32; 4] = [KEYFRAME[0], KEYFRAME[1], KEYFRAME[2], 0.45];
/// Over a picture: the shapes a thing moves by, and the skin shots hit.
pub(crate) const BUMP_BODY: [f32; 4] = [0.349, 0.769, 0.706, 1.0];
pub(crate) const BUMP_SKIN: [f32; 4] = [0.925, 0.545, 0.318, 0.7];
/// Under the pointer, and pressed, on a bar of any colour.
pub(crate) const OVER_ANY: [f32; 4] = [1.0, 1.0, 1.0, 0.16];
pub(crate) const HELD_ANY: [f32; 4] = [0.0, 0.0, 0.0, 0.22];
/// The window's top rows, from the title's top edge to the toolbar's foot:
/// one gradient, with a step at each row's edge.
pub(crate) const QUICK_ACTION: [f32; 4] = rgb(58, 58, 64);
pub(crate) const COMMAND_FACE: [[f32; 4]; 2] = [rgb(47, 47, 51), WINDOW];
pub(crate) const TOP: [[f32; 4]; 4] = [[0.216, 0.216, 0.231, 1.0], [0.196, 0.196, 0.212, 1.0], [0.184, 0.184, 0.2, 1.0], WINDOW];

/// What a device stands on, top to foot: light enough for a black one.
pub(crate) const PLATE: [[f32; 4]; 2] = [[0.47, 0.48, 0.51, 1.0], [0.31, 0.315, 0.335, 1.0]];

const fn grey(v: u8) -> [f32; 4] {
    let v = v as f32 / 255.0;
    [v, v, v, 1.0]
}

/// Drawn endpoints, top to bottom. Blue is a different ramp on the
/// status bar, the selected tab or pane, and the default action.
pub(crate) const STATUS_READY: [[f32; 4]; 2] = [rgb(10, 128, 208), rgb(0, 116, 196)];
pub(crate) const STATUS_PLAY: [[f32; 4]; 2] = [rgb(212, 91, 8), rgb(196, 80, 0)];
pub(crate) const STATUS_NONE: [[f32; 4]; 2] = [rgb(116, 41, 127), rgb(102, 32, 111)];
pub(crate) const TICK_FILL: [f32; 4] = rgb(27, 111, 174);
pub(crate) const TICK_LINE: [f32; 4] = rgb(63, 147, 207);
pub(crate) const PRIMARY_LINE: [f32; 4] = rgb(42, 149, 224);
pub(crate) const DANGER_LINE: [f32; 4] = rgb(201, 88, 76);
pub(crate) const BUTTON_GRADIENT: [[f32; 4]; 2] = [rgb(70, 70, 77), rgb(61, 61, 68)];
pub(crate) const PRIMARY_GRADIENT: [[f32; 4]; 2] = [rgb(26, 138, 216), rgb(0, 116, 196)];

pub(crate) fn wash(fill: [f32; 4]) -> ([f32; 4], [f32; 4]) {
    if fill == ACCENT {
        (rgb(20, 136, 216), rgb(0, 116, 196))
    } else if fill == WINDOW {
        (FIELD, WINDOW)
    } else if fill == BAND {
        (rgb(62, 62, 67), rgb(56, 56, 60))
    } else {
        (fill, fill)
    }
}

/// Glass over the picture. Small badges take its dark end alone.
pub(crate) const GLASS: [f32; 4] = [40.0 / 255.0, 40.0 / 255.0, 44.0 / 255.0, 192.0 / 255.0];
pub(crate) const LINE_NUMBER: [f32; 4] = rgb(146, 146, 154);
pub(crate) const BYTE_OFFSET: [f32; 4] = rgb(119, 119, 124);
pub(crate) const ZERO_BYTE: [f32; 4] = rgb(106, 106, 110);
pub(crate) const HEX_RULE: [f32; 4] = rgb(51, 51, 51);
pub(crate) const PROMPT_MENU: [f32; 4] = rgb(3, 21, 45);
pub(crate) const HEADSET_EDGE: [f32; 4] = rgb(60, 70, 82);
pub(crate) const HEADSET_CENTRE: [f32; 4] = rgb(40, 41, 45);
pub(crate) const HEADSET_GROUND: [f32; 4] = rgb(20, 20, 22);
pub(crate) const JOB_FACE: [f32; 4] = [GLASS[0], GLASS[1], GLASS[2], 240.0 / 255.0];
pub(crate) const GLASS_TOP: [f32; 4] = [60.0 / 255.0, 60.0 / 255.0, 66.0 / 255.0, 200.0 / 255.0];
pub(crate) const GLASS_EDGE: [f32; 4] = crate::theme::white(38.0 / 255.0);
/// A line the running game said, over its picture: as it lies, under the
/// pointer, and the shade round the line that joins it to a thing.
pub(crate) const SAID: [f32; 4] = [16.0 / 255.0, 18.0 / 255.0, 21.0 / 255.0, 0.72];
pub(crate) const SAID_LIT: [f32; 4] = [31.0 / 255.0, 59.0 / 255.0, 87.0 / 255.0, 0.95];
pub(crate) const SAID_SHADE: [f32; 4] = [0.0, 0.0, 0.0, 0.66];

// Draw-time accessors compile down to the built const outside native debug.
macro_rules! draw_number {
    ($module:literal, $name:ident, $built:ident) => {
        #[inline(always)]
        pub(crate) fn $name() -> f32 {
            crate::theme::look_number(concat!($module, ".", stringify!($built)), $built)
        }
    };
}

pub(crate) mod rich_menu;

/// Sizes, in points.
pub(crate) mod size {
    /// Line boxes, independent of the font's em and its raster scale.
    pub(crate) const BODY_LINE: f32 = 16.0;
    pub(crate) const CAPTION_LINE: f32 = 14.0;
    pub(crate) const STARTER_PICTURE: [f32; 2] = [144.0, 84.0];
    pub(crate) const OPEN_PICTURE: [f32; 2] = [48.0, 28.0];
    pub(crate) const DIALOG_KIND_ROW: f32 = 36.0;
    pub(crate) const FACT_LABEL: [f32; 2] = [84.0, 124.0];
    pub(crate) const LEVEL_CARD: f32 = 168.0;
    pub(crate) const LEVEL_PICTURE: f32 = 84.0;
    /// The Getting ready page: how wide it is, its title and bar, and a
    /// level's picture and tick.
    pub(crate) const READY: f32 = 836.0;
    pub(crate) const READY_TITLE: f32 = 22.0;
    pub(crate) const READY_TITLE_LINE: f32 = 28.0;
    pub(crate) const READY_BAR: f32 = 8.0;
    pub(crate) const READY_PICTURE: [f32; 2] = [88.0, 66.0];
    pub(crate) const READY_TICK: f32 = 14.0;
    pub(crate) const READY_HEADING: f32 = 24.0;
    pub(crate) const READY_ROW: f32 = 28.0;
    /// A kind of work on the Getting ready page: its row, then its name, its
    /// bar and how far it is. Under the last of these widths the bar and what
    /// it is at are left out.
    pub(crate) const READY_WORK: f32 = 34.0;
    pub(crate) const READY_WORK_COLUMNS: [f32; 3] = [168.0, 140.0, 92.0];
    pub(crate) const READY_WORK_WIDE: f32 = 640.0;

    // Window chrome is independent of dialog and list geometry.
    pub(crate) const WINDOW_LIGHTS: f32 = 80.0;
    pub(crate) const WINDOW_SEARCH: f32 = 300.0;
    pub(crate) const WINDOW_SETUP: [f32; 2] = [90.0, 132.0];
    /// Where Play plays: its icon alone, and with a name that is cut or whole.
    pub(crate) const WINDOW_PLACE: [f32; 3] = [56.0, 104.0, 148.0];
    pub(crate) const WINDOW_SAVES: f32 = 168.0;
    pub(crate) const TAB_LIMIT: f32 = 180.0;
    /// No tab is narrower, however short its name.
    pub(crate) const TAB_LEAST: f32 = 112.0;
    pub(crate) const EMPTY_SHORTCUTS: f32 = 576.0;

    // The window's lower drawers and Output's job details.
    pub(crate) const DRAWER_HEIGHT: f32 = 280.0;
    pub(crate) const CONSOLE_GAME: f32 = 160.0;
    pub(crate) const OUTPUT_JOBS: f32 = 228.0;
    pub(crate) const OUTPUT_FILTER: f32 = 128.0;
    pub(crate) const OUTPUT_PREVIEW: f32 = 300.0;

    // Original Xbox export report.
    pub(crate) const EXPORT_LEVEL: f32 = 104.0;
    pub(crate) const EXPORT_FILE: f32 = 256.0;
    pub(crate) const EXPORT_METER: f32 = 180.0;
    pub(crate) const EXPORT_FINDING: f32 = 136.0;

    // Home uses a landscape lead and a compact, two-line topic grid.
    pub(crate) const HOME_LEAD: [f32; 2] = [248.0, 140.0];
    pub(crate) const HOME_SEARCH: f32 = 180.0;
    pub(crate) const HOME_DISC: f32 = 640.0;
    pub(crate) const HOME_TOPIC_PICTURE: [f32; 2] = [56.0, 46.0];
    pub(crate) const HOME_TOPIC_CAPTION: f32 = 13.0;

    // World, browser and document tools.
    pub(crate) const WORLD_SIDE: f32 = 400.0;
    pub(crate) const DOC_MIN: f32 = 352.0;
    pub(crate) const BROWSER_ERROR: f32 = 320.0;
    pub(crate) const SCENE_SEARCH: f32 = 220.0;
    pub(crate) const CONCEPT_PREVIEW: f32 = 112.0;
    pub(crate) const LOOK_PREVIEW: f32 = 140.0;
    pub(crate) const PROBLEM_SOURCE: f32 = 140.0;
    pub(crate) const REFERENCE_EVIDENCE: f32 = 520.0;
    pub(crate) const REVIEW_PICTURE: f32 = 220.0;
    pub(crate) const PLAY_GRIP: f32 = 220.0;
    pub(crate) const STRING_ID_USES: f32 = 64.0;
    pub(crate) const ADD_MENU_MIN: f32 = 320.0;
    pub(crate) const NUMBER_WELL: f32 = 64.0;
    pub(crate) const MOVE_FIELD: f32 = 56.0;
    pub(crate) const CURVE_HEIGHTS: [f32; 2] = [110.0, 190.0];
    pub(crate) const CHECKS_PANE: f32 = 192.0;
    pub(crate) const BUILDING_FITS: f32 = 184.0;
    pub(crate) const BSP_CHOOSER: f32 = 117.0;
    /// Brush size followed by the width of each percentage field.
    pub(crate) const GROUND_BRUSH: [f32; 2] = [96.0, 80.0];
    pub(crate) const PAINT_BRUSH: [f32; 2] = [88.0, 72.0];
    pub(crate) const LEVEL_CHOOSER: f32 = 148.0;
    pub(crate) const OBJECT_CLOCK: f32 = 84.0;
    pub(crate) const OBJECT_BACKDROP: f32 = 82.0;
    pub(crate) const AI_PROMPT: f32 = 132.0;
    pub(crate) const AI_RESULTS: f32 = 116.0;
    pub(crate) const AI_RESULT: [f32; 2] = [132.0, 84.0];
    pub(crate) const MAKE_PACKAGE_STRIP: f32 = 120.0;
    pub(crate) const PACKAGE_THUMB: [f32; 2] = [76.0, 76.0];
    pub(crate) const SURFACE_PICTURE: [f32; 2] = [64.0, 48.0];
    pub(crate) const POSE_LIGHT_TILE: f32 = 40.0;
    pub(crate) const SKY_PICTURE: [f32; 2] = [88.0, 44.0];
    pub(crate) const SKY_HOUR_PICTURE: [f32; 2] = [64.0, 36.0];
    pub(crate) const WEATHER_PICTURE: [f32; 2] = [64.0, 40.0];
    pub(crate) const SKYBOX_LEFT: f32 = 260.0;
    pub(crate) const SKYBOX_INSET: [f32; 2] = [248.0, 180.0];
    pub(crate) const SKYBOX_RAMP: f32 = 172.0;
    pub(crate) const SKYBOX_SHELF: f32 = 156.0;
    pub(crate) const SKYBOX_SEARCH: f32 = 150.0;
    pub(crate) const SKYBOX_DAY: f32 = 224.0;
    pub(crate) const SKYBOX_DAY_NAMES: f32 = 184.0;
    pub(crate) const SKYBOX_DAY_COMPACT: f32 = 116.0;
    pub(crate) const SKYBOX_GROUND: f32 = 156.0;
    pub(crate) const SKY_PICKER: [f32; 2] = [1040.0, 680.0];
    pub(crate) const SKY_PICKER_DETAIL: f32 = 360.0;
    pub(crate) const SKY_PICKER_TOOLBAR: f32 = 40.0;
    pub(crate) const SKY_PICKER_PICTURE: f32 = 142.0;
    pub(crate) const SKY_PICKER_OUTSIDE: f32 = 208.0;
    pub(crate) const SKY_PICKER_PIECE: [f32; 2] = [28.0, 18.0];
    pub(crate) const FOG_DAY: f32 = 116.0;
    pub(crate) const FOG_PRESET: [f32; 2] = [88.0, 56.0];
    pub(crate) const FOG_SWATCH: [f32; 2] = [28.0, 14.0];
    pub(crate) const FOG_PAINT: f32 = 56.0;
    pub(crate) const LEVEL_COLOURS_FOOT: f32 = 240.0;
    pub(crate) const LEVEL_TEXTURES_FOOT: f32 = 252.0;
    pub(crate) const WATER_PICTURE: [f32; 2] = [88.0, 52.0];
    pub(crate) const PLACE_PICTURE: f32 = 68.0;
    pub(crate) const PLACE_PREVIEW: [f32; 2] = [96.0, PLACE_PICTURE];
    pub(crate) const PLACE_SUGGESTION: [f32; 2] = [64.0, 44.0];
    pub(crate) const PATH_PICTURE: [f32; 2] = [88.0, 56.0];
    pub(crate) const BUILDING_FOOT: f32 = 184.0;

    // Settings, package files and history.
    pub(crate) const SETTINGS_PROVIDER: f32 = 196.0;
    pub(crate) const SETTINGS_COMPARISON: f32 = 188.0;
    pub(crate) const SETTINGS_FORM: f32 = 612.0;
    pub(crate) const HISTORY_PANE: f32 = 332.0;
    pub(crate) const HISTORY_FILTERS: [f32; 3] = [100.0, 88.0, 138.0];
    pub(crate) const HISTORY_VALUE_NAME: f32 = 136.0;
    pub(crate) const PACKAGE_SHELF: f32 = 192.0;
    pub(crate) const SHELF_SEARCH: f32 = 180.0;
    pub(crate) const PACKAGE_DESCRIPTION: f32 = 52.0;
    pub(crate) const PACKAGE_PICTURE: f32 = 104.0;
    pub(crate) const SHARING_COLUMNS: [f32; 3] = [256.0, 128.0, 128.0];
    pub(crate) const RECENT_PICTURE: [f32; 2] = [68.0, 40.0];
    pub(crate) const CAPTURES_PANE: f32 = 264.0;
    pub(crate) const FILM_PLAYER: f32 = 128.0;
    pub(crate) const FILM_TEAM: f32 = 84.0;
    pub(crate) const FILM_SCORE: f32 = 48.0;
    pub(crate) const FILM_TIMELINE: f32 = 150.0;
    pub(crate) const CAPTURE_ORDER: f32 = 104.0;
    pub(crate) const CAPTURE_CARD: f32 = 196.0;
    pub(crate) const EXTRACT_TAGS: f32 = 280.0;
    pub(crate) const EXTRACT_KIND: f32 = 112.0;
    pub(crate) const FILE_ROLE: f32 = 152.0;
    pub(crate) const UPSCALE_PANE: f32 = 320.0;
    pub(crate) const UPSCALE_SIZE: f32 = 86.0;
    pub(crate) const STRINGS_FOOT: f32 = 408.0;
    pub(crate) const LANGUAGE_FIELD: f32 = 116.0;
    pub(crate) const WORDS_FIELD: f32 = 54.0;
    pub(crate) const FONT_SHEET: f32 = 352.0;
    pub(crate) const FONT_ZOOM: f32 = 64.0;
    pub(crate) const FONT_SAMPLE: f32 = 44.0;
    pub(crate) const FONT_BRUSH: f32 = 68.0;
    pub(crate) const FONT_LINE: f32 = 156.0;
    pub(crate) const SHORTCUTS_PLACE: f32 = 220.0;
    pub(crate) const SHORTCUTS_TOOLS: [f32; 3] = [148.0, 144.0, 232.0];
    pub(crate) const SHORTCUTS_CONFLICT: f32 = 32.0;
    pub(crate) const OPEN_GAME: f32 = 128.0;

    // Game setup, scripts and guide.
    pub(crate) const PRESET_SEARCH: f32 = 132.0;
    pub(crate) const TEST_LEVEL_PICTURE: [f32; 2] = [64.0, 36.0];
    pub(crate) const SCENARIOS_PANE: f32 = 164.0;
    pub(crate) const SCRIPT_GROUP_BY: f32 = 140.0;
    pub(crate) const SCRIPT_PICTURE: f32 = 180.0;
    pub(crate) const FORGE_PREVIEW: [f32; 2] = [220.0, 128.0];
    pub(crate) const PLAYLIST_SLOT: f32 = 32.0;
    pub(crate) const ROTATION_PICTURE: [f32; 2] = [140.0, 64.0];
    pub(crate) const PLAYLIST_COMPARE_PICTURE: [f32; 2] = [52.0, 28.0];
    pub(crate) const PLAYLIST_COMPARE_ROW: f32 = 36.0;
    pub(crate) const PLAYLIST_COMPARE_NAME: f32 = 104.0;
    pub(crate) const PLAYLIST_COMPARE_WEIGHT: f32 = 40.0;
    pub(crate) const PLAYLIST_COMPARE_CHANCE: f32 = 60.0;
    pub(crate) const SKULL_MISSION_PICTURE: f32 = 144.0;
    pub(crate) const GAMES_SEARCH: f32 = 220.0;
    /// Two rows of level cards under the pane's title and tools, and over
    /// its foot tabs.
    pub(crate) const GAMES_LEVELS: f32 = 268.0;
    pub(crate) const GAMES_COMPACT: f32 = 900.0;
    pub(crate) const LEVEL_NOTE: f32 = 680.0;
    pub(crate) const LEVEL_DETAILS: [f32; 2] = [288.0, 162.0];
    pub(crate) const BROWSER_EMPTY: f32 = 210.0;
    pub(crate) const OBJECT_SHELF: f32 = 316.0;
    pub(crate) const OBJECT_PICTURE: [f32; 2] = [164.0, 68.0];
    pub(crate) const PLACEMENT_PICTURE: f32 = 180.0;
    pub(crate) const GAME_TYPE_CARD: f32 = 340.0;
    pub(crate) const DAMAGE_FIELD: f32 = 104.0;
    pub(crate) const GUIDE_SOUND_DETAIL: f32 = 150.0;
    pub(crate) const GUIDE_SOUND_ARTICLE: f32 = 936.0;
    pub(crate) const GUIDE_DIAGRAM: f32 = 400.0;
    pub(crate) const GUIDE_TRACK_NAMES: f32 = 136.0;
    pub(crate) const GUIDE_TRACK_HEIGHT: f32 = 71.0;
    pub(crate) const GUIDE_CLIP_HEIGHT: f32 = 66.0;
    pub(crate) const GUIDE_ARTICLE: f32 = 1080.0;

    // Menus, HUD and sandbox.
    pub(crate) const GRAPH_SEARCH: f32 = 180.0;
    pub(crate) const MENU_SPLIT: f32 = 104.0;
    pub(crate) const MENU_MOMENT: f32 = 116.0;
    pub(crate) const MENU_SPEED: f32 = 76.0;
    pub(crate) const MENU_VIEWS: f32 = 132.0;
    pub(crate) const MENU_ICON_TRIAL: [f32; 2] = [68.0, 56.0];
    pub(crate) const MENU_DESTINATION: f32 = 256.0;
    pub(crate) const ART_ROW: f32 = 48.0;
    pub(crate) const ART_PREVIEW: f32 = 36.0;
    pub(crate) const ART_SOURCE: f32 = 40.0;
    pub(crate) const MENU_CHECKS: f32 = 120.0;
    pub(crate) const HUD_PLACEMENT: f32 = 164.0;
    pub(crate) const MENU_STATE: f32 = 232.0;
    pub(crate) const HUD_STATE: f32 = 364.0;
    pub(crate) const VIEWS_PANE: f32 = 196.0;
    pub(crate) const ANIMATION_PANE: f32 = 204.0;
    pub(crate) const MENU_SHELF: f32 = 228.0;
    pub(crate) const MENU_SHELF_PICTURE: f32 = 120.0;
    pub(crate) const MENU_SHELF_ROW: f32 = 104.0;
    pub(crate) const VITAL_SAMPLE: [f32; 2] = [196.0, 72.0];
    pub(crate) const VITAL_STATE: f32 = 348.0;
    pub(crate) const WEAPON_STATE: f32 = 496.0;
    pub(crate) const SANDBOX_PROPERTIES: f32 = 264.0;
    pub(crate) const SANDBOX_COMPARE_PIECES: f32 = 296.0;
    pub(crate) const SANDBOX_COMPARE_COPY: f32 = 272.0;
    pub(crate) const MATRIX_COLUMNS: [f32; 2] = [172.0, 156.0];

    // Assistant, devices and performance.
    pub(crate) const ASSISTANT_PANE: f32 = 396.0;
    pub(crate) const ASSISTANT_SCOPE: f32 = 180.0;
    pub(crate) const DEVICE_CHART: f32 = 52.0;
    /// Full device list dock above Connection.
    pub(crate) const DEVICE_LIST_HEIGHT: f32 = 424.0;
    pub(crate) const DEVICE_INSPECTOR: f32 = 300.0;
    pub(crate) const DEVICE_SETUP_PLATE: f32 = 64.0;
    pub(crate) const DEVICE_MEMORY_METER: f32 = 8.0;
    pub(crate) const DEVICE_GAME_LOG: f32 = 218.0;
    pub(crate) const LOG_ACTIONS: f32 = 216.0;
    pub(crate) const DEVICE_OUTPUT: f32 = 134.0;
    pub(crate) const MEMORY_PLOT: f32 = 136.0;
    pub(crate) const DEVICE_LOG: f32 = 298.0;
    pub(crate) const VR_REFRESH: f32 = 172.0;
    pub(crate) const VR_GRIP: f32 = 370.0;
    pub(crate) const VR_INSPECTOR: f32 = 300.0;
    pub(crate) const VR_LATE: f32 = 226.0;
    pub(crate) const VR_FRAME_TIMELINE: f32 = 136.0;
    pub(crate) const VR_LATE_COLUMNS: [f32; 6] = [92.0, 120.0, 108.0, 108.0, 112.0, 120.0];
    pub(crate) const TRAINING_PLOT: f32 = 284.0;
    pub(crate) const STEP_PLOT_INSETS: [f32; 4] = [56.0, 12.0, 24.0, 44.0];
    pub(crate) const TRAINING_MATCH: f32 = 204.0;
    pub(crate) const TRAINING_NUMBERS: f32 = 300.0;
    pub(crate) const TRAINING_LEVEL: [f32; 2] = [220.0, 116.0];
    pub(crate) const TRAINING_STEPS: [f32; 7] = [70.0, 108.0, 106.0, 96.0, 96.0, 150.0, 0.0];
    pub(crate) const TRAINING_MATCH_SLOTS: [f32; 2] = [176.0, 152.0];
    pub(crate) const TRAINING_MATCH_SCORES: [f32; 7] = [0.0, 108.0, 104.0, 104.0, 112.0, 104.0, 116.0];
    pub(crate) const TRAINING_SETTINGS: [f32; 3] = [0.0, 76.0, 72.0];
    pub(crate) const TRAINING_STEP_SCORES: [f32; 3] = [0.0, 70.0, 84.0];
    pub(crate) const PROFILER_RECORDINGS: f32 = 488.0;
    pub(crate) const PROFILER_MEMORY: f32 = 76.0;
    pub(crate) const PROFILER_AGAINST: f32 = 172.0;
    pub(crate) const PROFILER_THREADS: f32 = 136.0;
    pub(crate) const FRAME_CHART: f32 = 144.0;
    pub(crate) const COSTS_PANE: f32 = 264.0;
    pub(crate) const MEAN_COLUMN: f32 = 108.0;
    pub(crate) const CHANGE_COLUMN: f32 = 104.0;
    pub(crate) const DIFFERENCE_COLUMN: f32 = 172.0;
    pub(crate) const GAME_INSPECTOR: f32 = 300.0;
    pub(crate) const RUNNING_MEMORY: f32 = 206.0;
    pub(crate) const RUNNING_ARRAY: f32 = 176.0;
    pub(crate) const RUNNING_OBJECT_COLUMNS: [f32; 2] = [132.0, 228.0];

    // Model, material and tag inspectors.
    pub(crate) const MODEL_PREVIEW_CONTROL: f32 = 68.0;
    pub(crate) const MODEL_OPTION: f32 = 88.0;
    pub(crate) const DAMAGE_PART: f32 = 112.0;
    pub(crate) const MODEL_START: f32 = 400.0;
    pub(crate) const MODEL_FOOT: f32 = 304.0;
    pub(crate) const LOOKS_FOOT: f32 = 184.0;
    pub(crate) const LOOKS_PART: f32 = 136.0;
    pub(crate) const DAMAGE_COLUMNS: [f32; 2] = [144.0, 142.0];
    pub(crate) const WEAPON_SHEET: f32 = 628.0;
    pub(crate) const WRAP_MATERIAL: f32 = 108.0;
    pub(crate) const UV_PLOT: f32 = 152.0;
    pub(crate) const TAG_SEARCH: f32 = 152.0;
    pub(crate) const TAG_SCOPE: f32 = 144.0;
    pub(crate) const TAG_SCOPE_SHORT: f32 = 128.0;
    pub(crate) const FIND_LABEL: f32 = 152.0;
    pub(crate) const FIND_VALUE: f32 = 300.0;
    pub(crate) const FIELD_TREE: f32 = 264.0;
    pub(crate) const CURVE_SPARK: f32 = 96.0;
    /// How tall the picture a field opens is.
    pub(crate) const FIELD_PICTURE: f32 = 152.0;
    pub(crate) const NODE_PICKER: f32 = 260.0;
    pub(crate) const TAG_PREVIEW: f32 = 316.0;
    pub(crate) const DRIVE_PANEL: f32 = 152.0;
    pub(crate) const DRIVE_GRAPH: f32 = 86.0;
    pub(crate) const DRIVE_MIN: f32 = 310.0;
    pub(crate) const MATERIAL_TOOLS: [f32; 3] = [132.0, 68.0, 84.0];
    pub(crate) const MATERIAL_FOOT: f32 = 448.0;
    pub(crate) const MATERIAL_SCOPE: f32 = 104.0;
    pub(crate) const MATERIAL_PREVIEW: f32 = 292.0;
    pub(crate) const MATERIAL_BALL: f32 = 352.0;
    pub(crate) const MATERIAL_PICTURE: [f32; 2] = [96.0, 64.0];
    pub(crate) const MATERIAL_REPAIR: f32 = 232.0;
    pub(crate) const MATERIAL_PROBLEMS: f32 = 156.0;

    pub(crate) const EFFECT_TIMELINE: f32 = 264.0;
    pub(crate) const EFFECT_TIMELINE_EMPTY: f32 = 184.0;
    pub(crate) const EFFECT_TIMELINE_LIVE: f32 = 280.0;
    pub(crate) const EFFECT_TRACK_NAMES: f32 = 240.0;
    pub(crate) const EFFECT_CURVE_TRACK: f32 = 56.0;

    /// A tree's or a list's row, and a level of its indent.
    pub(crate) const ROW: f32 = 20.0;
    pub(crate) const TREE_ROW: f32 = 22.0;
    pub(crate) const TABLE_ROW: f32 = 24.0;
    /// Output's drawer, job list, filter and lightmap preview.
    pub(crate) const OUTPUT_STEP_TIME: f32 = 44.0;
    /// Minimum band for an inline status or refusal, including its icon.
    pub(crate) const MESSAGE_ROW: f32 = 24.0;
    pub(crate) const TWO_LINE_ROW: f32 = 44.0;
    pub(crate) const INDENT: f32 = 16.0;
    /// The room a row's arrow takes.
    pub(crate) const ARROW: f32 = 20.0;
    pub(crate) const ICON: f32 = 16.0;
    pub(crate) const CHIP: f32 = 24.0;
    pub(crate) const BADGE: f32 = 18.0;
    /// A document tab, and the line under the strip.
    pub(crate) const TAB: f32 = 22.0;
    pub(crate) const TAB_LINE: f32 = 2.0;
    /// A pane: its title, its tools, its search box and the tabs at its foot.
    pub(crate) const PANE_TITLE: f32 = 24.0;
    pub(crate) const PANE_TOOLS: f32 = 28.0;
    pub(crate) const PANE_MENU: f32 = 36.0;
    pub(crate) const SEARCH: f32 = 24.0;
    pub(crate) const PANE_FIELD: f32 = 22.0;
    pub(crate) const PANE_SEARCH: f32 = PANE_FIELD + 8.0;
    pub(crate) const FOOT_TAB: f32 = 24.0;
    /// Between two panes.
    pub(crate) const PANE_GAP: f32 = 4.0;
    /// Bounds of a thumbnail strip and its cards.
    pub(crate) const SCREEN_STRIP: [f32; 2] = [164.0, 224.0];
    pub(crate) const SCREEN_THUMB: [f32; 2] = [96.0, 124.0];
    /// How wide a pane starts at the left and at the right, and what a drag
    /// keeps each between.
    pub(crate) const LEFT: (f32, [f32; 2]) = (240.0, [200.0, 480.0]);
    pub(crate) const RIGHT: (f32, [f32; 2]) = (304.0, [240.0, 560.0]);
    /// A property's row, its box, its label (the space before the box
    /// comes after it) and the marker at its right.
    pub(crate) const PROPERTY: f32 = 22.0;
    pub(crate) const FIELD: f32 = 20.0;
    /// Dial face and its exact value box.
    pub(crate) const DIAL: f32 = 40.0;
    pub(crate) const DIAL_ENTRY: f32 = 96.0;
    /// Widest line in an empty preview.
    pub(crate) const EMPTY_WIDTH: f32 = 360.0;
    /// Full-size pictures in the screen cursor editor.
    pub(crate) const CURSOR_CANVAS: f32 = 352.0;
    pub(crate) const CURSOR_PREVIEW: [f32; 2] = [472.0, 354.0];
    /// A cluster's size marker.
    pub(crate) const SIZE_CELL: [f32; 2] = [40.0, 30.0];
    pub(crate) const COMBO_MIN: f32 = 96.0;
    pub(crate) const LABEL_W: f32 = 100.0;
    pub(crate) const MARKER: f32 = 8.0;
    /// A section's bar and a table's head, and a tag block's header.
    pub(crate) const BAND: f32 = 24.0;
    pub(crate) const BLOCK: f32 = 24.0;
    /// The least a list keeps beside the entry it shows.
    pub(crate) const LIST_SIDE_MIN: f32 = 160.0;
    /// A flag's row.
    pub(crate) const FLAG: f32 = 20.0;
    /// A tag form: its row, how far down it the field starts, its label
    /// column (less a rail for each level) and its one value column.
    pub(crate) const FORM_ROW: f32 = PROPERTY;
    pub(crate) const FORM_FIELD: f32 = (FORM_ROW - FIELD) * 0.5;
    pub(crate) const FORM_LABEL_W: f32 = 208.0;
    pub(crate) const FORM_W: f32 = 440.0;
    pub(crate) const VALUE_ROW_NUMBER: f32 = 72.0;
    pub(crate) const VALUE_ROW_INLINE: f32 = 60.0;
    pub(crate) const VALUE_ROW_BAR: f32 = 40.0;
    /// The minimum room before a tag field has to stack under its label.
    pub(crate) const FORM_LABEL_MIN: f32 = 72.0;
    pub(crate) const FORM_VALUE_MIN: f32 = 96.0;
    /// Minimum value width beside a measured label in a property group.
    pub(crate) const FORM_INLINE_MIN: f32 = 120.0;
    /// A button, a dialog's, a tool.
    pub(crate) const BUTTON: f32 = 20.0;
    pub(crate) const DIALOG_BUTTON: [f32; 2] = [80.0, 24.0];
    pub(crate) const DIALOG_TITLE: f32 = 32.0;
    draw_number!("size", dialog_title, DIALOG_TITLE);
    pub(crate) const DIALOG_FOOT: f32 = 48.0;
    draw_number!("size", dialog_footer, DIALOG_FOOT);
    pub(crate) const DIALOG_WIDTH: f32 = 480.0;
    draw_number!("size", modal_width, DIALOG_WIDTH);
    pub(crate) const DIALOG_CREATION: f32 = 672.0;
    draw_number!("size", dialog_creation, DIALOG_CREATION);
    pub(crate) const CARD_CREATION_LABEL: f32 = 72.0;
    pub(crate) const CARD_CREATION_FIELD: f32 = 372.0;
    pub(crate) const CARD_CREATION_SWITCH: f32 = 162.0;
    pub(crate) const DIALOG_REPORT: f32 = 560.0;
    draw_number!("size", dialog_report, DIALOG_REPORT);
    pub(crate) const DIALOG_WIDE: f32 = 760.0;
    draw_number!("size", dialog_wide, DIALOG_WIDE);
    pub(crate) const DIALOG_PREVIEW: f32 = 280.0;
    draw_number!("size", dialog_preview, DIALOG_PREVIEW);
    pub(crate) const DIALOG_ROW: f32 = 28.0;
    draw_number!("size", dialog_row, DIALOG_ROW);
    pub(crate) const DIALOG_CONTROL: f32 = DIALOG_BUTTON[1];
    draw_number!("size", dialog_control, DIALOG_CONTROL);
    pub(crate) const DIALOG_MIN_BUTTON: f32 = DIALOG_BUTTON[0];
    draw_number!("size", dialog_min_button, DIALOG_MIN_BUTTON);
    pub(crate) const DIALOG_LABEL: f32 = 104.0;
    draw_number!("size", dialog_label, DIALOG_LABEL);
    pub(crate) const DIALOG_INSET: f32 = 16.0;
    draw_number!("size", dialog_inset, DIALOG_INSET);
    pub(crate) const DIALOG_LINE_H: f32 = 18.0;
    draw_number!("size", dialog_line_h, DIALOG_LINE_H);
    pub(crate) const DIALOG_CAP: f32 = 252.0;
    draw_number!("size", dialog_cap, DIALOG_CAP);
    pub(crate) const DIALOG_CLOSE: f32 = 24.0;
    draw_number!("size", dialog_close, DIALOG_CLOSE);
    pub(crate) const DIALOG_COLUMN: f32 = 12.0;
    draw_number!("size", dialog_column, DIALOG_COLUMN);
    pub(crate) const DIALOG_PAD: f32 = 14.0;
    draw_number!("size", dialog_pad, DIALOG_PAD);
    pub(crate) const DIALOG_BORDER: f32 = 1.0;
    draw_number!("size", dialog_border, DIALOG_BORDER);
    /// The one thing a page is there to do.
    pub(crate) const BIG_BUTTON: f32 = 32.0;
    pub(crate) const TOOL: f32 = 24.0;
    pub(crate) const TITLE: f32 = 28.0;
    pub(crate) const TOOLBAR: f32 = 28.0;
    pub(crate) const MENU_BAR: f32 = 24.0;
    /// A row of a menu, a submenu and a right-click menu.
    pub(crate) const MENU_ROW: f32 = 28.0;
    /// A row of a drop-down's list.
    pub(crate) const PICK_ROW: f32 = 26.0;
    /// A line of links or switches that is no menu: a page's own column.
    pub(crate) const LINK_ROW: f32 = 24.0;
    /// The strip of tools beside the picture.
    pub(crate) const STRIP: f32 = 32.0;
    pub(crate) const STATUS: f32 = 24.0;
    /// A checkbox's box.
    pub(crate) const CHECK: f32 = 14.0;
    /// Empty editor actions and the audio and motion panes (docs/apps/studio/design).
    pub(crate) const START_CHOICES: f32 = 400.0;
    pub(crate) const SOUND_TAKES: f32 = 220.0;
    pub(crate) const SOUND_TAKE_ROW: f32 = 36.0;
    pub(crate) const MUSIC_TIMELINE: f32 = 248.0;
    pub(crate) const MUSIC_WAVE_ROW: f32 = 34.0;
    pub(crate) const CINEMATIC_TIMELINE: f32 = 328.0;
    pub(crate) const CINEMATIC_LENS: f32 = 64.0;
    pub(crate) const RIG_MATCH_COLUMNS: [f32; 3] = [196.0, 204.0, 204.0];
    pub(crate) const POSE_CARD: [f32; 2] = [100.0, 72.0];

    /// The timeline: its ruler, a track and a track with a waveform.
    pub(crate) const RULER: f32 = 20.0;
    pub(crate) const TRACK: f32 = 20.0;
    pub(crate) const WAVE_TRACK: f32 = 40.0;

    draw_number!("size", button, BUTTON);
    draw_number!("size", field, FIELD);
    draw_number!("size", form_label_w, FORM_LABEL_W);
    draw_number!("size", row, ROW);
    draw_number!("size", toolbar, TOOLBAR);

    /// The taller target for a dialog action follows the base button height.
    #[inline(always)]
    pub(crate) fn dialog_button_height() -> f32 {
        button() + (DIALOG_BUTTON[1] - BUTTON)
    }

    /// The form has at least enough height for its field.
    #[inline(always)]
    pub(crate) fn form_row() -> f32 {
        #[cfg(all(feature = "native", debug_assertions))]
        let height = crate::theme::look_number("size.FORM_ROW", FORM_ROW).max(field());
        #[cfg(not(all(feature = "native", debug_assertions)))]
        let height = FORM_ROW;
        height
    }

    /// The same room above and below a field in a form row.
    #[inline(always)]
    pub(crate) fn form_field() -> f32 {
        #[cfg(all(feature = "native", debug_assertions))]
        let inset = (form_row() - field()) * 0.5;
        #[cfg(not(all(feature = "native", debug_assertions)))]
        let inset = FORM_FIELD;
        inset
    }
}

/// The space between things, in points.
pub(crate) mod space {
    pub(crate) const WRAP_GRID: f32 = 6.0;
    pub(crate) const MOVE_GAP: f32 = 6.0;
    pub(crate) const GUIDE_COLUMNS: f32 = 32.0;
    pub(crate) const HISTORY_VALUES_GAP: f32 = 24.0;
    pub(crate) const CHEVRON_MARK: f32 = 6.0;
    pub(crate) const FIELD_LAUNCHER_TRAIL: f32 = 32.0;
    pub(crate) const FIELD_LAUNCHER_ARROW: f32 = 19.0;
    pub(crate) const FACT_ROW: f32 = 2.5;
    pub(crate) const LEVEL_CARD_INSET: f32 = 12.0;
    pub(crate) const LEVEL_CARD_GAP: f32 = 12.0;
    /// Beside and between the levels of the Getting ready page.
    pub(crate) const READY_TILES: [f32; 2] = [5.5, 10.0];
    /// Under its bar, over its levels, and over and between its two lists.
    pub(crate) const READY_WORDS: f32 = 8.0;
    pub(crate) const READY_LEVELS: f32 = 20.0;
    pub(crate) const READY_LISTS: f32 = 24.0;
    /// Between the hot-spot canvas and the live menu.
    pub(crate) const CURSOR_PICTURES: f32 = 24.0;

    /// Between an icon and its word.
    pub(crate) const ICON: f32 = 4.0;
    /// Over and under a group of properties.
    pub(crate) const GROUP: f32 = 4.0;
    /// Inside a field.
    pub(crate) const FIELD: f32 = 4.0;
    /// Beside a button's word, a tab's, a menu's.
    pub(crate) const WORD: f32 = 8.0;
    pub(crate) const BADGE: f32 = 8.0;
    pub(crate) const TAB: f32 = 8.0;
    /// Inside a pane and a card.
    pub(crate) const EDGE: f32 = 8.0;

    /// Room for the shadows along the viewport edge.
    #[inline(always)]
    pub(crate) fn dialog_margin() -> f32 {
        crate::theme::look_number("theme.GROUP_GAP", crate::theme::GROUP_GAP)
    }

    /// The inset of a dialog body.
    #[inline(always)]
    pub(crate) fn dialog_inset() -> [f32; 2] {
        crate::ui::kit::tokens::density::space().window_padding
    }

    draw_number!("space", word, WORD);
    draw_number!("space", edge, EDGE);
    draw_number!("space", icon, ICON);
    draw_number!("space", tab, TAB);
}

#[cfg(all(test, not(all(feature = "native", debug_assertions))))]
mod built_tests {
    use super::{size, space};

    // These are usable in const expressions in builds without live values.
    const BUTTON_AND_INSET: f32 = size::BUTTON + space::WORD;
    const ROWS: [u8; size::ROW as usize] = [0; size::ROW as usize];
    const ACCENT: [f32; 4] = super::ACCENT;
    const DENSITY: crate::ui::kit::tokens::density::Space = crate::ui::kit::tokens::density::Density::Comfortable.space();

    #[test]
    fn draw_values_match_the_compiled_tokens() {
        assert_eq!(size::button() + space::word(), BUTTON_AND_INSET);
        assert_eq!(size::field(), size::FIELD);
        assert_eq!(size::form_row(), size::FORM_ROW);
        assert_eq!(size::form_field(), size::FORM_FIELD);
        assert_eq!(size::form_label_w(), size::FORM_LABEL_W);
        assert_eq!(size::toolbar(), size::TOOLBAR);
        assert_eq!(size::row(), size::ROW);
        assert_eq!([space::edge(), space::icon(), space::tab()], [space::EDGE, space::ICON, space::TAB]);
        assert_eq!(ROWS.len(), size::ROW as usize);
        assert_eq!(crate::theme::look_colour(ACCENT), ACCENT);
        assert_eq!(crate::ui::kit::tokens::density::space(), DENSITY);
    }
}

/// Shared edges, grips and fills. Keep the diagram's lines separate from
/// the decorative seams of a table, even when their dark inks are close.
pub(crate) const GRIP_INK: [f32; 4] = rgb(95, 95, 100);
pub(crate) const THUMB: [f32; 4] = rgb(26, 26, 28);
pub(crate) const HOVER_EDGE: [f32; 4] = crate::theme::CONTROL_BORDER_HOVER;
pub(crate) const TICK_EDGE: [f32; 4] = rgb(138, 138, 143);
pub(crate) const SECTION_HOVER: [f32; 4] = rgb(71, 71, 77);
pub(crate) const NODE_EDGE: [f32; 4] = rgb(70, 70, 76);
pub(crate) const TITLE_TOP: [f32; 4] = rgb(58, 58, 63);
pub(crate) const RULE_COLOUR: [f32; 4] = BAND;
pub(crate) const ROW_HOVER: [f32; 4] = rgb(19, 19, 21);
pub(crate) const CELL_LINE: [f32; 4] = rgb(46, 46, 49);
pub(crate) const TIP_TOP: [f32; 4] = rgb(66, 66, 72);
pub(crate) const TIP_BASE: [f32; 4] = rgb(44, 44, 48);
pub(crate) const TIP_LABEL: [f32; 4] = grey(196);
pub(crate) const TIP_EDGE: [f32; 4] = TOOLTIP_LINE;
pub(crate) const MODAL_EDGE: [f32; 4] = rgb(85, 85, 90);
pub(crate) const SHEET_RULE: [f32; 4] = rgb(42, 42, 45);
pub(crate) const SHEET_NONE: [f32; 4] = rgb(104, 33, 122);
pub(crate) const SHEET_CLOSE: [f32; 4] = rgb(255, 90, 77);
pub(crate) const SHEET_MARK: [f32; 4] = rgb(255, 217, 160);
pub(crate) const CLIP_INK: [f32; 4] = crate::theme::black(119.0 / 255.0);
pub(crate) const CLIP_SELECTED_INNER: [f32; 4] = crate::theme::white(128.0 / 255.0);
pub(crate) const RULER_TICK: [f32; 4] = MODAL_EDGE;
pub(crate) const LANE_RULE: [f32; 4] = SHEET_RULE;
