//! The kit's tokens: what a component may be painted with, how big it is
//! and what its text is set in. The colours are the theme's
//! (`crate::theme`), under the names the components use.
//!
//! Sizes are Visual Studio 2012's and Blend 4's, measured from their
//! windows, in points.

pub(crate) use crate::theme::{
    ACCENT, ACCENT_BRIGHT as LINK, CANVAS as DOCUMENT, CARD_HEAD as BAND, CHROME as WINDOW, CONTROL_BORDER as FIELD_LINE,
    CONTROL_BORDER_RAISED as BUTTON_LINE, DIM, DISABLED, ERROR, INFO, INPUT as FIELD, OK, PANE, POPUP, POPUP_HOVER, PRIMARY_HOVER as ACCENT_HOVER,
    PRIMARY_PRESS as ACCENT_PRESS, RAISED as BUTTON, RAISED_HOVER as BUTTON_HOVER, RAISED_PRESS as BUTTON_PRESS, RULE as LINE, SELECT as SELECTED,
    SELECT_INK as ON_SELECTED, SELECT_NOTE as ON_SELECTED_NOTE, TEXT, WARN, WELL, WELL_HOVER as FIELD_HOVER,
};

/// A field's label, a pane's title at rest: between [`TEXT`] and [`DIM`].
pub(crate) const LABEL: [f32; 4] = grey(0xd8);
/// The selected row of a pane that has not got the keyboard.
pub(crate) const SELECTED_IDLE: [f32; 4] = LINE;
/// The dots of a pane's grip, and on a focused pane's title.
pub(crate) const GRIP: [f32; 4] = [0.275, 0.275, 0.29, 1.0];
pub(crate) const GRIP_FOCUSED: [f32; 4] = [0.35, 0.66, 0.87, 1.0];
/// A tool under the pointer on the accent: a tab's pin and cross.
pub(crate) const ON_ACCENT_HOVER: [f32; 4] = [0.32, 0.69, 0.94, 1.0];
/// A selected card, under its picture.
pub(crate) const SELECTED_CARD: [f32; 4] = [0.122, 0.231, 0.341, 1.0];
/// The ground of a list inside a form.
pub(crate) const LIST: [f32; 4] = [0.169, 0.169, 0.184, 1.0];
/// How far a number with known ends goes, behind its digits.
pub(crate) const VALUE: [f32; 4] = [0.03, 0.36, 0.58, 1.0];
/// The entries picked in a list.
pub(crate) const PICKED: [f32; 4] = [0.145, 0.322, 0.502, 1.0];
/// A value set for one level alone.
pub(crate) const GOLD: [f32; 4] = WARN;
/// A category band's top edge.
pub(crate) const BAND_EDGE: [f32; 4] = [0.29, 0.29, 0.31, 1.0];
/// A track of the timeline that belongs to the one over it.
pub(crate) const TRACK_SUB: [f32; 4] = [0.125, 0.125, 0.133, 1.0];
/// A keyframe.
pub(crate) const KEYFRAME: [f32; 4] = [0.91, 0.757, 0.353, 1.0];

const fn grey(v: u8) -> [f32; 4] {
    let v = v as f32 / 255.0;
    [v, v, v, 1.0]
}

/// The strength of a bar's gradient, top to foot, as a share of white.
const WASH: f32 = 0.035;

/// `fill` at a bar's top and at its foot: a light gradient on the title
/// bar, the toolbars and a focused title or tab, and nothing else.
pub(crate) fn wash(fill: [f32; 4]) -> ([f32; 4], [f32; 4]) {
    let by = |d: f32| [0, 1, 2, 3].map(|i| if i == 3 { fill[3] } else { (fill[i] + d).clamp(0.0, 1.0) });
    (by(WASH * 0.5), by(-WASH * 0.5))
}

/// What floats over the 3D picture: [`WINDOW`], seen through.
pub(crate) const GLASS: [f32; 4] = [WINDOW[0], WINDOW[1], WINDOW[2], 0.86];
/// The light along a glass panel's top edge.
pub(crate) const GLASS_EDGE: [f32; 4] = [1.0, 1.0, 1.0, 0.10];

/// Sizes, in points.
pub(crate) mod size {
    /// A tree's or a list's row, and a level of its indent.
    pub(crate) const ROW: f32 = 18.0;
    pub(crate) const INDENT: f32 = 15.0;
    /// The room a row's arrow takes.
    pub(crate) const ARROW: f32 = 19.0;
    pub(crate) const ICON: f32 = 16.0;
    /// A document tab, and the line under the strip.
    pub(crate) const TAB: f32 = 20.0;
    pub(crate) const TAB_LINE: f32 = 2.0;
    /// A pane: its title, its tools, its search box and the tabs at its foot.
    pub(crate) const PANE_TITLE: f32 = 21.0;
    pub(crate) const PANE_TOOLS: f32 = 26.0;
    pub(crate) const SEARCH: f32 = 22.0;
    pub(crate) const FOOT_TAB: f32 = 21.0;
    /// Between two panes.
    pub(crate) const PANE_GAP: f32 = 6.0;
    /// A property's row, its box, its label and the marker at its right.
    pub(crate) const PROPERTY: f32 = 23.0;
    pub(crate) const FIELD: f32 = 18.0;
    pub(crate) const LABEL_W: f32 = 92.0;
    pub(crate) const MARKER: f32 = 7.0;
    /// A category band, and a tag block's header.
    pub(crate) const BAND: f32 = 20.0;
    pub(crate) const BLOCK: f32 = 22.0;
    /// A flag's row.
    pub(crate) const FLAG: f32 = 18.0;
    /// A tag form: its row, its label column and its one value column.
    pub(crate) const FORM_ROW: f32 = 20.0;
    pub(crate) const FORM_LABEL_W: f32 = 180.0;
    pub(crate) const FORM_W: f32 = 400.0;
    /// A form's section, and the room after its fields for what they were.
    pub(crate) const SECTION_W: f32 = 724.0;
    /// A button, a tool, a toolbar's combo.
    pub(crate) const BUTTON: f32 = 20.0;
    pub(crate) const TOOL: f32 = 22.0;
    pub(crate) const COMBO: f32 = 22.0;
    pub(crate) const TOOLBAR: f32 = 26.0;
    pub(crate) const MENU_BAR: f32 = 22.0;
    pub(crate) const MENU_ROW: f32 = 22.0;
    /// The strip of tools beside the picture.
    pub(crate) const STRIP: f32 = 30.0;
    pub(crate) const STATUS: f32 = 23.0;
    /// A checkbox's box.
    pub(crate) const CHECK: f32 = 13.0;
    /// The timeline: its ruler, a track and a track with a waveform.
    pub(crate) const RULER: f32 = 20.0;
    pub(crate) const TRACK: f32 = 20.0;
    pub(crate) const WAVE_TRACK: f32 = 28.0;
}

/// The space between things, in points.
pub(crate) mod space {
    /// Between an icon and its word.
    pub(crate) const ICON: f32 = 4.0;
    /// Inside a field.
    pub(crate) const FIELD: f32 = 5.0;
    /// Beside a button's word, a tab's, a menu's.
    pub(crate) const WORD: f32 = 9.0;
    pub(crate) const TAB: f32 = 7.0;
    pub(crate) const EDGE: f32 = 6.0;
}
