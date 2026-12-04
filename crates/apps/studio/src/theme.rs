//! The look: a dark game-tool theme (neutral greys, one blue accent,
//! small rounding, roomy spacing) and the bundled fonts, Inter for text
//! and a Lucide subset for icons (`assets/fonts`, OFL and ISC licensed),
//! and Dear ImGui's own ProggyVector for code.
//!
//! The web build (feature `web` without `native`) takes this module with
//! the pieces over native-only types left out, so much of it goes unused
//! there.
#![cfg_attr(not(feature = "native"), allow(dead_code))]
use dear_imgui_rs::{
    ChildFlags, Context, FontConfig, FontId, FontSource, StbTrueTypeFontData, Style, StyleColor,
    StyleVar, TreeNodeFlags, Ui, WindowFlags,
};

#[cfg(feature = "native")]
use crate::play::LinkTone;

/// Text size in logical points. Dear ImGui 1.92 rasterises at the
/// framebuffer scale, so this stays crisp on HiDPI displays.
pub const CAPTION_SIZE: f32 = 12.0;
pub const FONT_SIZE: f32 = 15.0;
pub const TITLE_SIZE: f32 = 18.0;

/// The command palette's preferred width and visible result rows.
pub const PALETTE_WIDTH: f32 = 744.0;
pub const PALETTE_ROWS: usize = 9;

pub(crate) static INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
static LUCIDE: &[u8] = include_bytes!("../assets/fonts/lucide-subset.ttf");

/// The fonts the UI pushes.
#[derive(Clone, Copy, Debug)]
pub struct Fonts {
    /// Inter Regular with the icons merged in (the default font).
    pub regular: FontId,
    /// Inter SemiBold with the icons, for headings.
    pub bold: FontId,
    pub caption: FontId,
    pub title: FontId,
    /// Dear ImGui's own monospace font (ProggyVector), for code in the
    /// script editor's hovers and lists.
    pub code: FontId,
    /// ProggyVector at the terminal's size with the symbol font merged in
    /// (Powerline, Nerd Font icons, box drawing and the like), when that
    /// font is on disk; see [`TERMINAL_SYMBOLS`].
    pub terminal: FontId,
}

/// The ranges the terminal font asks the symbol font for: Powerline,
/// Nerd Font private-use blocks, box drawing, block elements, arrows,
/// geometric shapes, miscellaneous symbols and Braille. Dear ImGui 1.92
/// loads glyphs on demand, so the atlas is told what to leave out (the
/// complement, [`terminal_symbol_excludes`]) rather than what to take.
/// The Nerd Font Material Design block (U+F0001 and up) lies outside a
/// 16-bit `ImWchar`; those cells draw the missing-glyph box.
pub const TERMINAL_SYMBOLS: &[(u32, u32)] = &[
    (0x2190, 0x21FF),  // arrows
    (0x2500, 0x257F),  // box drawing
    (0x2580, 0x259F),  // block elements
    (0x25A0, 0x25FF),  // geometric shapes
    (0x2600, 0x26FF),  // miscellaneous symbols
    (0x2800, 0x28FF),  // Braille
    (0xE000, 0xE0A0 - 1), // Nerd Font: Pomicons and friends
    (0xE0A0, 0xE0D7),  // Powerline and Powerline Extra
    (0xE0D8, 0xF8FF),  // Nerd Font: Devicons, Font Awesome, Octicons, Seti, Weather, Codicons
];

/// The 16-bit codepoints outside [`TERMINAL_SYMBOLS`], as inclusive ranges.
/// Every window's padding; popups take it back from a bar that pushed its own.
pub const WINDOW_PADDING: [f32; 2] = [10.0, 8.0];

pub fn terminal_symbol_excludes() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut next = 1u32;
    for &(lo, hi) in TERMINAL_SYMBOLS {
        if lo > next {
            out.push((next, lo - 1));
        }
        next = hi + 1;
    }
    if next <= 0xFFFF {
        out.push((next, 0xFFFF));
    }
    out
}

/// The terminal's symbol font: Symbols Nerd Font Mono (MIT, the icon sets
/// under their own licences; `assets/fonts/SymbolsNerdFont-LICENSE.txt`),
/// cut to [`TERMINAL_SYMBOLS`] (`assets/fonts/README-symbols.txt`).
static SYMBOLS: &[u8] = include_bytes!("../assets/fonts/symbols-nerd-subset.ttf");

/// The symbol font: `H2_TERMINAL_SYMBOLS_FONT` when set and readable, else
/// the bundled cut.
fn terminal_symbols(size: f32) -> Option<FontSource<'static>> {
    let data = std::env::var_os("H2_TERMINAL_SYMBOLS_FONT")
        .and_then(|path| StbTrueTypeFontData::from_file(std::path::Path::new(&path)).ok())
        .or_else(|| StbTrueTypeFontData::from_slice(SYMBOLS).ok())?;
    Some(
        FontSource::stb_truetype_with_size(data, size).with_config(
            FontConfig::new()
                .merge_mode(true)
                .glyph_exclude_ranges(&terminal_symbol_excludes()),
        ),
    )
}

fn source(bytes: &[u8], size: f32) -> FontSource<'static> {
    let data = StbTrueTypeFontData::from_slice(bytes).expect("a bundled font is valid");
    FontSource::stb_truetype_with_size(data, size)
}

fn icons(size: f32) -> FontSource<'static> {
    // Icons sit a touch low against Inter's x-height; nudge them up and
    // give them a fixed advance so toolbars line up.
    source(LUCIDE, size).with_config(
        FontConfig::new()
            .merge_mode(true)
            .glyph_offset([0.0, 2.0])
            .glyph_min_advance_x(size * 1.1),
    )
}

/// The characters of `text` that neither Inter nor the icon font has, so
/// Dear ImGui would draw its "?" for them. Control characters do not count.
#[cfg(feature = "native")]
pub fn missing_glyphs(text: &str) -> Vec<char> {
    use ab_glyph::{Font, FontRef};
    let inter = FontRef::try_from_slice(INTER_REGULAR).expect("bundled Inter font");
    let icons = FontRef::try_from_slice(LUCIDE).expect("bundled icon font");
    let mut out: Vec<char> = text
        .chars()
        .filter(|c| !c.is_control() && inter.glyph_id(*c).0 == 0 && icons.glyph_id(*c).0 == 0)
        .collect();
    out.dedup();
    out
}

/// Add the fonts to the context's atlas. The first is the default.
pub fn load_fonts(ctx: &mut Context) -> Fonts {
    let atlas = ctx.font_atlas();
    let regular = atlas.add_font(&[source(INTER_REGULAR, FONT_SIZE), icons(FONT_SIZE)]);
    let bold = atlas.add_font(&[source(INTER_SEMIBOLD, FONT_SIZE), icons(FONT_SIZE)]);
    let caption = atlas.add_font(&[source(INTER_REGULAR, CAPTION_SIZE), icons(CAPTION_SIZE)]);
    let title = atlas.add_font(&[source(INTER_SEMIBOLD, TITLE_SIZE), icons(TITLE_SIZE)]);
    let code = atlas.add_font(&[FontSource::default_vector_with_size(FONT_SIZE)]);
    let mut terminal = vec![FontSource::default_vector_with_size(FONT_SIZE)];
    terminal.extend(terminal_symbols(FONT_SIZE));
    let terminal = atlas.add_font(&terminal);
    BOLD_FONT.with(|f| f.set(Some(bold)));
    Fonts {
        terminal,
        regular,
        bold,
        caption,
        title,
        code,
    }
}

thread_local! {
    /// The bold font [`fold`] pushes, set by [`load_fonts`].
    static BOLD_FONT: std::cell::Cell<Option<FontId>> = const { std::cell::Cell::new(None) };
}

/// The tint under the pointer on a [`fold`] (a fold has no fill at rest).
pub const FOLD_HOVER: [f32; 4] = rgba(255, 255, 255, 0.06);

/// A collapsible section: a chevron and bold text, no background fill,
/// and a hover tint only. `label` may carry a `##id`. Returns whether
/// the section is open; `default_open` applies the first time it is seen
/// (`set_next_item_open` before the call overrides it). Selection keeps
/// the `Header` colour; this is the only caller of `collapsing_header`.
pub fn fold(ui: &Ui, label: impl AsRef<str>, default_open: bool) -> bool {
    let clear = rgba(0, 0, 0, 0.0);
    let _fill = ui.push_style_color(StyleColor::Header, clear);
    let _hover = ui.push_style_color(StyleColor::HeaderHovered, FOLD_HOVER);
    let _active = ui.push_style_color(StyleColor::HeaderActive, FOLD_HOVER);
    let bold = BOLD_FONT.with(|f| f.get()).map(|font| ui.push_font(font));
    let flags = if default_open { TreeNodeFlags::DEFAULT_OPEN } else { TreeNodeFlags::NONE };
    let open = ui.collapsing_header(label, flags);
    if let Some(bold) = bold {
        bold.pop();
    }
    open
}

/// RGBA from 0..255 components.
const fn rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}
const fn rgba(r: u8, g: u8, b: u8, a: f32) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a]
}

pub const BG: [f32; 4] = rgb(24, 25, 28);
pub const PANEL: [f32; 4] = rgb(30, 31, 35);
pub const RAISED: [f32; 4] = rgb(42, 44, 50);
pub const TEXT: [f32; 4] = rgb(222, 224, 228);
pub const STATUS_BG: [f32; 4] = rgb(19, 20, 23);
pub const RULE: [f32; 4] = rgb(48, 50, 56);

/// An image drawn as it is: no tint.
pub const IMAGE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
pub const HUD_WIDGET: [f32; 4] = [0.35, 0.8, 1.0, 0.45];
pub const SCREEN_WIDGET: [f32; 4] = [0.35, 0.8, 1.0, 0.55];
pub const WIDGET_FOCUS: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
pub const WIDGET_ERROR: [f32; 4] = [1.0, 0.3, 0.25, 1.0];
pub const SAFE_FRAME: [f32; 4] = [0.4, 1.0, 0.45, 0.8];
pub const HIDDEN_WIDGET: [f32; 4] = [0.6, 0.6, 0.6, 0.5];
pub const OTHER_HUD: [f32; 4] = [1.0, 0.75, 0.2, 0.5];
pub const RESERVED_AREA: [f32; 4] = [1.0, 0.75, 0.2, 0.8];

/// Authoring glyphs and live players share the same team swatches.
const TEAM_COLORS: [[u8; 3]; 8] = [
    [255, 110, 95],
    [105, 175, 255],
    [84, 215, 144],
    [255, 193, 72],
    [174, 144, 255],
    [255, 156, 206],
    [112, 217, 225],
    [191, 155, 127],
];
pub(crate) const NEUTRAL_COLOR: [u8; 3] = [225, 230, 235];

pub(crate) fn team_color(team: i64) -> [u8; 3] {
    usize::try_from(team)
        .ok()
        .and_then(|i| TEAM_COLORS.get(i).copied())
        .unwrap_or(NEUTRAL_COLOR)
}

#[cfg(feature = "native")]
pub(crate) fn placement_color(kind: scenario_edit::BlockKind, team: Option<i64>) -> [f32; 3] {
    use scenario_edit::BlockKind::*;
    if let Some(team) = team {
        return team_color(team).map(|v| f32::from(v) / 255.0);
    }
    match kind {
        Scenery => [0.55, 0.55, 0.45],
        Vehicles => [0.2, 0.5, 1.0],
        Equipment => [0.2, 0.9, 0.9],
        Weapons => [1.0, 0.6, 0.1],
        Machines => [0.6, 0.4, 0.9],
        SoundScenery => [0.9, 0.9, 0.2],
        Crates => [0.6, 0.35, 0.2],
        StartingLocations => [0.2, 1.0, 0.3],
        NetgameFlags => [1.0, 0.2, 0.6],
        NetgameEquipment => [1.0, 0.25, 0.2],
        StartingEquipment => [0.7, 0.7, 0.7],
    }
}

/// At longer distances the gameplay glyph remains visible without its label.
pub(crate) const LABEL_DISTANCE: f32 = 40.0;
pub(crate) const LABEL_OFFSET: [f32; 2] = [7.0, -18.0];

#[cfg(feature = "native")]
/// Colours shared by the viewport's layers and the Show legend.
pub fn layer_color(id: scenario_edit::layers::LayerId) -> [f32; 3] {
    use scenario_edit::layers::LayerId;
    match id {
        LayerId::Structure => [0.70, 0.72, 0.76],
        LayerId::Sky => [0.4, 0.65, 0.9],
        LayerId::Objects => [0.9, 0.75, 0.5],
        LayerId::Fog => [0.65, 0.68, 0.75],
        LayerId::Markers => [0.85, 0.85, 0.85],
        LayerId::Placement(kind) => placement_color(kind, None),
        LayerId::SpawnPoints => placement_color(scenario_edit::BlockKind::StartingLocations, None),
        LayerId::Flags => placement_color(scenario_edit::BlockKind::NetgameFlags, None),
        LayerId::NetgameItems => placement_color(scenario_edit::BlockKind::NetgameEquipment, None),
        LayerId::Volume(kind) => volume_color(kind),
        // Pale for all collision, red for the invisible walls.
        LayerId::LevelCollision => [0.75, 0.85, 0.95],
        LayerId::CollisionOnly => [1.0, 0.15, 0.25],
        LayerId::InstanceCollision => [0.55, 0.8, 1.0],
        LayerId::ObjectCollision => [1.0, 0.85, 0.3],
        // Teal for the game's AI, blue for the bots, pink for the spots.
        LayerId::Pathfinding => [0.3, 0.85, 0.7],
        LayerId::BotNav => [0.5, 0.6, 1.0],
        LayerId::BotSpots => [1.0, 0.5, 0.85],
        LayerId::Playtest(layer) => playtest_color(layer),
        LayerId::Halo1 => [1.0, 0.55, 0.15],
        LayerId::Live => [0.42, 0.8, 0.55],
        LayerId::Blockout => [0.55, 0.62, 0.50],
    }
}

#[cfg(feature = "native")]
/// The playtest layers' colours: heat in red and violet, spawns graded
/// green to red by the layer itself (this is its base), traffic and flow
/// in blues, the lines in gold and white.
pub fn playtest_color(layer: scenario_edit::layers::PlaytestLayer) -> [f32; 3] {
    use scenario_edit::layers::PlaytestLayer as L;
    match layer {
        L::Kills => [1.0, 0.3, 0.2],
        L::Deaths => [0.7, 0.3, 1.0],
        L::Spawns => [0.4, 0.95, 0.4],
        L::Traffic => [0.25, 0.65, 1.0],
        L::Flow => [0.6, 0.9, 1.0],
        L::Unvisited => [0.8, 0.8, 0.3],
        L::Sightlines => [1.0, 0.85, 0.3],
        L::WeaponUse => [0.3, 1.0, 0.85],
        L::Stuck => [1.0, 0.55, 0.1],
    }
}

/// A pathfinding sector's tint: one of a few teal and green shades,
/// picked by its flags, so sectors with the same flags share a shade.
/// A sector that is not a floor (a wall, a ceiling) is dimmer.
pub fn sector_color(flags: u16, floor: bool) -> [f32; 3] {
    const SHADES: [[f32; 3]; 8] = [
        [0.3, 0.85, 0.7],
        [0.2, 0.7, 0.95],
        [0.45, 0.95, 0.45],
        [0.75, 0.95, 0.35],
        [0.25, 0.55, 0.75],
        [0.55, 0.85, 0.95],
        [0.2, 0.95, 0.85],
        [0.6, 0.75, 0.5],
    ];
    let shade = SHADES[(u32::from(flags).wrapping_mul(0x9e37_79b9) >> 29) as usize];
    if floor {
        shade
    } else {
        shade.map(|c| c * 0.55)
    }
}

/// A bot nav polygon out of the map (only a glitch reaches it): a dim
/// grey-blue beside the layer's blue.
pub const BOT_OUT_OF_MAP: [f32; 3] = [0.3, 0.32, 0.42];

#[cfg(feature = "native")]
/// A bot link's colour by how it is crossed.
pub fn bot_link_color(kind: scenario_edit::nav_view::BotLinkKind) -> [f32; 3] {
    use scenario_edit::nav_view::BotLinkKind;
    match kind {
        BotLinkKind::Walk => [0.5, 0.6, 1.0],
        BotLinkKind::Drop => [1.0, 0.55, 0.15],
        BotLinkKind::Jump => [1.0, 0.9, 0.25],
        BotLinkKind::CrouchJump => [0.85, 0.35, 1.0],
        BotLinkKind::Teleporter => [0.25, 0.95, 1.0],
        BotLinkKind::Lift => [0.35, 1.0, 0.4],
        BotLinkKind::Elevator => [0.65, 1.0, 0.65],
    }
}

#[cfg(feature = "native")]
/// A superbounce or crouch spot's colour by what the files say of it.
pub fn spot_color(state: scenario_edit::nav_view::SpotState) -> [f32; 3] {
    use scenario_edit::nav_view::SpotState;
    match state {
        SpotState::Proven => [0.3, 1.0, 0.4],
        SpotState::Failed => [0.55, 0.3, 0.3],
        SpotState::Dead => [1.0, 0.15, 0.15],
        SpotState::Learned => [0.8, 1.0, 0.3],
        SpotState::Training => [1.0, 0.75, 0.2],
        SpotState::Likely => [1.0, 0.5, 0.85],
    }
}

#[cfg(feature = "native")]
/// A trigger volume box's colour as each of its kinds.
pub fn volume_color(kind: scenario_edit::volumes::VolumeKind) -> [f32; 3] {
    use scenario_edit::volumes::VolumeKind;
    match kind {
        VolumeKind::Trigger => [0.6, 0.85, 0.25],
        VolumeKind::Kill => [0.95, 0.2, 0.2],
        VolumeKind::BspSwitch => [0.35, 0.55, 1.0],
    }
}

/// The edges of the selected volume.
pub const VOLUME_SELECTED: [f32; 3] = [1.0, 1.0, 1.0];

/// The accent (selection, active tabs, gizmo-adjacent highlights).
pub const ACCENT: [f32; 4] = rgb(56, 132, 230);
/// Muted text.
pub const DIM: [f32; 4] = rgb(140, 145, 155);
/// Errors in the log and status bar.
pub const ERROR: [f32; 4] = rgb(235, 96, 88);
/// Passing checks.
pub const OK: [f32; 4] = rgb(110, 200, 125);
/// Warnings (unsaved changes).
pub const WARN: [f32; 4] = rgb(230, 180, 80);
/// The bar between the menu and the frame.
pub const BAR: f32 = 36.0;
pub const BAR_BG: [f32; 4] = rgb(30, 31, 35);
pub const BAR_SPACING: f32 = 8.0;
pub const BAR_BUTTON: f32 = 30.0;
pub const LIVE_FRAME: f32 = 2.0;
/// The status bar height in points.
pub const STATUS_BAR: f32 = 26.0;
/// The strip over a document (`ui/doc_header.rs`) and the viewport's tools
/// (`ui/toolbar.rs`): one row. The padding inside its buttons.
pub const STRIP_PADDING: [f32; 2] = [6.0, 4.0];
/// The room kept clear at the strip's ends, and between its parts.
pub const STRIP_EDGE: f32 = 6.0;
pub const STRIP_GAP: f32 = 10.0;
/// An icon button of the viewport's tools, and the gaps between two of a
/// group and between two groups.
pub const TOOL_BUTTON: f32 = 28.0;
pub const TOOL_GAP: f32 = 2.0;
pub const TOOL_GROUP_GAP: f32 = 12.0;
/// A tool's popover: where its controls start after their labels, and how
/// wide a slider is.
pub const TOOL_POPOVER_LABEL: f32 = 90.0;
pub const TOOL_POPOVER_SLIDER: f32 = 180.0;

#[cfg(feature = "native")]
pub fn link_colour(tone: LinkTone) -> [f32; 4] {
    match tone {
        LinkTone::Idle => DIM,
        LinkTone::Notice => rgb(224, 190, 116),
        LinkTone::View => rgb(120, 175, 243),
        LinkTone::Live => OK,
        LinkTone::Warn => WARN,
        LinkTone::Error => ERROR,
    }
}

/// The script editor's text widget draws its glyphs and its frame in this
/// (nothing): the window draws the frame and the coloured text under the
/// widget's own child window (`ui::game_script`).
pub const HIDDEN_TEXT: [f32; 4] = rgba(0, 0, 0, 0.0);

/// A button with no fill of its own: the breadcrumb's segments
/// (`ui::scope`), which read as text until the pointer is on one.
pub const FLAT_BUTTON: [f32; 4] = rgba(0, 0, 0, 0.0);
/// Ink for a glyph over a light cursor, and over a dark one
/// (the Console's terminal).
pub const CURSOR_INK_DARK: [f32; 4] = rgba(0, 0, 0, 1.0);
pub const CURSOR_INK_LIGHT: [f32; 4] = rgba(255, 255, 255, 1.0);

/// The script editor's frame, drawn under the text widget.
pub const SCRIPT_FRAME: [f32; 4] = RAISED;

/// The script editor's highlight on each use of the name at the cursor.
pub const SCRIPT_MARK: [f32; 4] = rgba(255, 255, 255, 0.08);

#[cfg(feature = "native")]
/// A semantic token's colour in the script editor.
pub fn token_colour(kind: rules::ide::TokenKind) -> [f32; 4] {
    use rules::ide::TokenKind as K;
    match kind {
        K::Keyword => rgb(198, 120, 221),
        K::Event => rgb(229, 192, 123),
        K::Function => rgb(97, 175, 239),
        K::Api => rgb(86, 182, 194),
        K::Variable | K::Parameter => TEXT,
        K::Enum | K::Type => rgb(224, 160, 110),
        K::EnumMember | K::Number => rgb(209, 154, 102),
        K::String => rgb(152, 195, 121),
        K::Comment => DIM,
        K::Operator => rgb(171, 178, 191),
        K::Label => rgb(240, 130, 140),
        K::Capability => rgb(130, 200, 180),
        // A kind the language adds later reads as plain text.
        #[allow(unreachable_patterns)]
        _ => TEXT,
    }
}

/// A diagnostic's underline and row colour.
pub fn severity_colour(severity: &str) -> [f32; 4] {
    match severity {
        "error" => ERROR,
        "warning" => WARN,
        _ => DIM,
    }
}

#[cfg(feature = "native")]
/// The script reload row's colour (`app::rules_edit::Tone`).
pub fn reload_colour(tone: crate::app::rules_edit::Tone) -> [f32; 4] {
    use crate::app::rules_edit::Tone;
    match tone {
        Tone::Busy => DIM,
        Tone::Good => OK,
        Tone::Notice => link_colour(LinkTone::View),
        Tone::Bad => ERROR,
    }
}

pub const PILL_PADDING: [f32; 2] = [17.0, 5.0];

pub fn pill_width(ui: &Ui, icon: &str, text: &str) -> f32 {
    ui.calc_text_size(format!("{text}  {icon}"))[0] + 2.0 * PILL_PADDING[0]
}

fn pill_fill(colour: [f32; 4], tint: f32) -> [f32; 4] {
    std::array::from_fn(|i| BAR_BG[i] + (colour[i] - BAR_BG[i]) * tint)
}

/// A rounded status button with a coloured dot before its whole Dear
/// ImGui label (text, mark and id). `ui::controls::menu_pill` draws it.
pub fn pill_labelled(ui: &Ui, colour: [f32; 4], label: &str) -> bool {
    let _rounding = ui.push_style_var(StyleVar::FrameRounding(16.0));
    let _padding = ui.push_style_var(StyleVar::FramePadding(PILL_PADDING));
    let _bg = ui.push_style_color(StyleColor::Button, pill_fill(colour, 0.16));
    let _hover = ui.push_style_color(StyleColor::ButtonHovered, pill_fill(colour, 0.26));
    let _active = ui.push_style_color(StyleColor::ButtonActive, pill_fill(colour, 0.32));
    let clicked = ui.button(label);
    let [x, y] = ui.item_rect_min();
    let height = ui.item_rect_max()[1] - y;
    ui.get_window_draw_list()
        .add_circle([x + 9.0, y + height * 0.5], 2.5, colour)
        .filled(true)
        .build();
    clicked
}

/// A document's state chip: a rounded button with a coloured dot before
/// its text. `id` is its stable id.
pub fn chip(ui: &Ui, colour: [f32; 4], text: &str, id: &str) -> bool {
    let _rounding = ui.push_style_var(StyleVar::FrameRounding(12.0));
    let _padding = ui.push_style_var(StyleVar::FramePadding([10.0, STRIP_PADDING[1]]));
    let _bg = ui.push_style_color(StyleColor::Button, pill_fill(colour, 0.16));
    let _hover = ui.push_style_color(StyleColor::ButtonHovered, pill_fill(colour, 0.26));
    let _active = ui.push_style_color(StyleColor::ButtonActive, pill_fill(colour, 0.32));
    // Two spaces of room for the dot.
    let clicked = ui.button(format!("   {text}###{id}"));
    let [x, y] = ui.item_rect_min();
    let height = ui.item_rect_max()[1] - y;
    ui.get_window_draw_list()
        .add_circle([x + 11.0, y + height * 0.5], 2.5, colour)
        .filled(true)
        .build();
    clicked
}

#[cfg(feature = "native")]
pub fn link_badge(ui: &Ui, tone: LinkTone, text: &str) {
    let colour = link_colour(tone);
    let [w, h] = ui.calc_text_size(text);
    let [x, y] = ui.cursor_screen_pos();
    let size = [w + 18.0, h + 4.0];
    let dl = ui.get_window_draw_list();
    dl.add_rect([x, y], [x + size[0], y + size[1]], pill_fill(colour, 0.16))
        .rounding(size[1] * 0.5)
        .filled(true)
        .build();
    dl.add_text([x + 9.0, y + 2.0], colour, text);
    ui.dummy(size);
}

pub enum TransportIcon {
    Play,
    Stop,
    Pause,
    Step,
}

pub fn transport_button(ui: &Ui, icon: TransportIcon, tooltip: &str) -> bool {
    let clicked = ui.button_with_size(format!("##{tooltip}"), [BAR_BUTTON, ui.frame_height()]);
    let min = ui.item_rect_min();
    let max = ui.item_rect_max();
    let [x, y] = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
    let colour = ui.style_color(StyleColor::Text);
    let dl = ui.get_window_draw_list();
    let rect = |x0, x1| {
        dl.add_rect([x + x0, y - 5.0], [x + x1, y + 5.0], colour)
            .filled(true)
            .build();
    };
    let triangle = |dx| {
        dl.add_triangle(
            [x - 4.0 + dx, y - 5.0],
            [x + 5.0 + dx, y],
            [x - 4.0 + dx, y + 5.0],
            colour,
        )
        .filled(true)
        .build();
    };
    match icon {
        TransportIcon::Play => triangle(0.0),
        TransportIcon::Stop => rect(-5.0, 5.0),
        TransportIcon::Pause => {
            rect(-5.0, -2.0);
            rect(2.0, 5.0);
        }
        TransportIcon::Step => {
            triangle(-1.5);
            rect(4.0, 6.0);
        }
    }
    ui.set_item_tooltip(tooltip);
    clicked
}

/// Apply the theme to a style.
pub fn apply(style: &mut Style) {
    // Field descriptions and reference paths open on a deliberate hover.
    // Moving to another row restarts the wait for its details.
    use dear_imgui_rs::TooltipHoveredFlags as Hover;
    // No window menu button: the "▼" on every docked panel's tab bar.
    style.set_window_menu_button_position(dear_imgui_rs::Direction::None);
    style.set_hover_delay_normal(0.7);
    style.set_hover_flags_for_tooltip_mouse(Hover::STATIONARY | Hover::DELAY_NORMAL | Hover::NO_SHARED_DELAY);

    // Shape and spacing.
    style.set_window_rounding(4.0);
    style.set_child_rounding(3.0);
    style.set_frame_rounding(3.0);
    style.set_popup_rounding(4.0);
    style.set_scrollbar_rounding(6.0);
    style.set_grab_rounding(3.0);
    style.set_tab_rounding(3.0);
    style.set_window_border_size(1.0);
    style.set_frame_border_size(0.0);
    style.set_popup_border_size(1.0);
    style.set_tab_border_size(0.0);
    style.set_window_padding(WINDOW_PADDING);
    style.set_frame_padding([8.0, 5.0]);
    style.set_item_spacing([8.0, 6.0]);
    style.set_item_inner_spacing([6.0, 4.0]);
    style.set_indent_spacing(16.0);
    style.set_scrollbar_size(12.0);
    style.set_grab_min_size(10.0);
    style.set_window_title_align([0.0, 0.5]);
    style.set_docking_separator_size(3.0);

    // Colours: near-black panels, slightly lighter frames, one accent.
    let frame_hover = rgb(52, 55, 62);
    let frame_active = rgb(62, 66, 75);
    let accent_dim = rgba(56, 132, 230, 0.55);
    let accent_soft = rgba(56, 132, 230, 0.30);
    use StyleColor as C;
    for (c, v) in [
        (C::Text, TEXT),
        (C::TextDisabled, rgb(105, 110, 120)),
        (C::WindowBg, PANEL),
        (C::ChildBg, rgba(0, 0, 0, 0.0)),
        (C::PopupBg, rgb(34, 35, 40)),
        (C::Border, RULE),
        (C::BorderShadow, rgba(0, 0, 0, 0.0)),
        (C::FrameBg, RAISED),
        (C::FrameBgHovered, frame_hover),
        (C::FrameBgActive, frame_active),
        (C::TitleBg, BG),
        (C::TitleBgActive, BG),
        (C::TitleBgCollapsed, BG),
        (C::MenuBarBg, rgb(20, 21, 24)),
        (C::ScrollbarBg, rgba(0, 0, 0, 0.0)),
        (C::ScrollbarGrab, rgb(58, 61, 68)),
        (C::ScrollbarGrabHovered, rgb(74, 78, 88)),
        (C::ScrollbarGrabActive, rgb(90, 95, 106)),
        (C::CheckMark, ACCENT),
        (C::SliderGrab, ACCENT),
        (C::SliderGrabActive, rgb(90, 156, 240)),
        (C::Button, RAISED),
        (C::ButtonHovered, frame_hover),
        (C::ButtonActive, accent_dim),
        (C::Header, accent_soft),
        (C::HeaderHovered, rgba(56, 132, 230, 0.40)),
        (C::HeaderActive, accent_dim),
        (C::Separator, RULE),
        (C::SeparatorHovered, accent_dim),
        (C::SeparatorActive, ACCENT),
        (C::ResizeGrip, rgba(0, 0, 0, 0.0)),
        (C::ResizeGripHovered, accent_dim),
        (C::ResizeGripActive, ACCENT),
        (C::Tab, BG),
        (C::TabHovered, frame_hover),
        (C::TabSelected, PANEL),
        (C::TabSelectedOverline, ACCENT),
        (C::TabDimmed, BG),
        (C::TabDimmedSelected, PANEL),
        (C::TabDimmedSelectedOverline, rgba(0, 0, 0, 0.0)),
        (C::DockingPreview, accent_dim),
        (C::DockingEmptyBg, BG),
        (C::TableHeaderBg, RAISED),
        (C::TableBorderStrong, RULE),
        (C::TableBorderLight, rgb(38, 40, 45)),
        (C::TableRowBg, rgba(0, 0, 0, 0.0)),
        (C::TableRowBgAlt, rgba(255, 255, 255, 0.02)),
        (C::TextSelectedBg, accent_soft),
        (C::NavCursor, ACCENT),
        (C::ModalWindowDimBg, rgba(0, 0, 0, 0.55)),
    ] {
        style.set_color(c, v);
    }
}

/// `colour` at `alpha` of its own opacity (the spinner's trailing dots).
pub fn faded(colour: [f32; 4], alpha: f32) -> [f32; 4] {
    let [r, g, b, a] = colour;
    [r, g, b, a * alpha.clamp(0.0, 1.0)]
}

/// A labelled rule, shared by inspector and library sections.
pub fn section(ui: &Ui, label: impl AsRef<str>) {
    ui.separator_with_text(label.as_ref());
}

pub fn empty_card(ui: &Ui, fonts: &Fonts, title: &str, contents: impl FnOnce()) {
    let [available_width, available_height] = ui.content_region_avail();
    let width = (available_width - 16.0).clamp(1.0, 336.0);
    let height = available_height.clamp(1.0, 106.0);
    let start = ui.cursor_pos();
    ui.set_cursor_pos([
        start[0] + (available_width - width).max(0.0) * 0.5,
        start[1] + (available_height - height).max(0.0) * 0.5,
    ]);
    let _bg = ui.push_style_color(StyleColor::ChildBg, RAISED);
    let _padding = ui.push_style_var(StyleVar::WindowPadding([14.0, 12.0]));
    ui.child_window("##empty-card")
        .size([width, height])
        .child_flags(ChildFlags::ALWAYS_USE_WINDOW_PADDING)
        .build(ui, || {
            {
                let _font = ui.push_font(fonts.title);
                ui.text_wrapped(title);
            }
            contents();
        });
}

/// The scrolling body of a panel that pins rows above it (a filter, a row
/// of commands): one child that takes the height left under them, never
/// less than four lines, so a short window scrolls the panel instead of
/// squeezing the body. A panel with nothing pinned draws straight into its
/// window and does not call this. docs/apps/studio/editor.md, "Panels on short
/// windows".
pub fn panel_body(ui: &Ui, id: &str, body: impl FnOnce()) {
    panel_body_with(ui, id, ChildFlags::NONE, body);
}

/// [`panel_body`] with child flags (a body that pads itself).
pub fn panel_body_with(ui: &Ui, id: &str, flags: ChildFlags, body: impl FnOnce()) {
    let height = ui
        .content_region_avail()[1]
        .max(ui.text_line_height_with_spacing() * 4.0);
    ui.child_window(id)
        .size([0.0, height])
        .child_flags(flags)
        .build(ui, body);
}

/// [`panel_body`] that leaves `reserve` points of the panel under it (a
/// chat's input box), never less than four lines for the body itself.
pub fn panel_body_above(ui: &Ui, id: &str, reserve: f32, body: impl FnOnce()) {
    let height = (ui.content_region_avail()[1] - reserve)
        .max(ui.text_line_height_with_spacing() * 4.0);
    ui.child_window(id).size([0.0, height]).build(ui, body);
}

/// A pane that scrolls on its own beside others in one panel (the
/// Console's job list, its log and its shell): `width` wide (0 takes what
/// is left), the height left in the panel, never less than four lines,
/// with window `flags`.
pub fn panel_pane(ui: &Ui, id: &str, width: f32, flags: WindowFlags, body: impl FnOnce()) {
    let height = ui
        .content_region_avail()[1]
        .max(ui.text_line_height_with_spacing() * 4.0);
    ui.child_window(id)
        .size([width, height])
        .flags(flags)
        .build(ui, body);
}

/// A pane of a fixed `size` that scrolls on its own, in a popup that sizes
/// itself (the Cmd+K bar's results, preview and argument form).
pub fn fixed_pane(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    ui.child_window(id).size(size).build(ui, body);
}

/// A list with a scroll of its own, in a dialog or popup: `rows` rows of
/// `row_height`, at most `cap_rows`, and never more than half the
/// viewport's height.
pub fn bounded_list(
    ui: &Ui,
    id: &str,
    width: f32,
    row_height: f32,
    rows: usize,
    cap_rows: usize,
    body: impl FnOnce(),
) {
    let ceiling = ui.main_viewport().work_size()[1] * 0.5;
    let height = (row_height * rows.min(cap_rows).max(1) as f32).min(ceiling.max(row_height));
    ui.child_window(id).size([width, height]).build(ui, body);
}

/// Keep long document names and log messages inside their assigned area.
pub fn clipped_text(ui: &Ui, text: &str, color: [f32; 4], width: f32) {
    if width <= 0.0 {
        return;
    }
    let [x, y] = ui.cursor_screen_pos();
    let draw = ui.get_window_draw_list();
    {
        let _clip = draw.push_clip_rect([x, y], [x + width, y + ui.text_line_height() + 8.0], true);
        ui.text_colored(color, text);
    }
}

/// Icon glyphs from the bundled Lucide subset (private use area).
pub mod icon {
    pub const FOLDER_OPEN: &str = "\u{e247}";
    pub const FOLDER: &str = "\u{e0d7}";
    pub const SAVE: &str = "\u{e14d}";
    pub const UNDO: &str = "\u{e2a1}";
    pub const REDO: &str = "\u{e2a0}";
    pub const COPY: &str = "\u{e09e}";
    pub const TRASH: &str = "\u{e18e}";
    pub const PLUS: &str = "\u{e13d}";
    pub const MAP: &str = "\u{e110}";
    pub const BOX: &str = "\u{e061}";
    pub const CROSSHAIR: &str = "\u{e0ac}";
    pub const MOVE: &str = "\u{e2e5}";
    pub const ROTATE: &str = "\u{e2ea}";
    pub const SEARCH: &str = "\u{e151}";
    pub const FILE: &str = "\u{e0c0}";
    pub const DISC: &str = "\u{e494}";
    pub const LAYERS: &str = "\u{e529}";
    pub const EYE: &str = "\u{e0ba}";
    pub const PACKAGE: &str = "\u{e129}";
    pub const PACKAGE_OPEN: &str = "\u{e2cc}";
    pub const ALERT: &str = "\u{e077}";
    pub const INFO: &str = "\u{e0f9}";
    pub const FOCUS: &str = "\u{e29e}";
    pub const TREE: &str = "\u{e408}";
    pub const SLIDERS: &str = "\u{e29a}";
    pub const LOG: &str = "\u{e45f}";
    pub const CLOSE: &str = "\u{e1b2}";
    pub const CHECK: &str = "\u{e226}";
    pub const DRIVE: &str = "\u{e0ed}";
    pub const MOUNTAIN: &str = "\u{e231}";
    pub const FLAG: &str = "\u{e0d1}";
    pub const CAR: &str = "\u{e1d5}";
    pub const SWORDS: &str = "\u{e2b4}";
    pub const SHIELD: &str = "\u{e158}";
    pub const USERS: &str = "\u{e1a4}";
    pub const SOUND: &str = "\u{e1ab}";
    /// A posed model (the Animation window), play, cinematics. U+E566 is
    /// not in the Lucide subset, so this is the zap glyph.
    pub const RUN: &str = ZAP;
    pub const COG: &str = "\u{e30b}";
    pub const KNIFE: &str = "\u{e4a0}";
    pub const ZAP: &str = "\u{e1b4}";
    pub const MAXIMIZE: &str = "\u{e112}";

    /// The glyph of a tag group's family, for the Content tree and tab
    /// strips (docs/apps/studio/studio-redesign.md, "The browser"). Every glyph
    /// is in the bundled Lucide subset; a group with no family gets FILE.
    pub fn for_group(group: map::FourCC) -> &'static str {
        match &group.0 {
            b"weap" => SWORDS,
            b"vehi" | b"vehc" => CAR,
            b"bipd" | b"char" | b"crea" => USERS,
            b"scen" | b"ssce" | b"sky " | b"fog " | b"fpch" | b"weat" | b"DECR" => MOUNTAIN,
            b"bloc" | b"itmc" | b"garb" => BOX,
            b"mach" | b"ctrl" | b"devi" => COG,
            b"eqip" | b"item" => SHIELD,
            b"proj" => CROSSHAIR,
            b"effe" | b"prt3" | b"PRTM" | b"cont" | b"MGS2" | b"deca" | b"jpt!" | b"ligh"
            | b"lens" | b"egor" | b"<fx>" => ZAP,
            b"snd!" | b"lsnd" | b"snde" | b"snmx" | b"sncl" | b"sfx+" | b"spk!" | b"ugh!" => SOUND,
            b"bitm" | b"colo" => EYE,
            b"shad" | b"stem" | b"spas" | b"vrtx" | b"pixl" | b"skin" => LAYERS,
            b"mode" | b"hlmt" => PACKAGE,
            b"coll" | b"phmo" | b"phys" | b"pmov" | b"pphy" | b"clwd" | b"bsdt" | b"foot" => FOCUS,
            b"jmad" | b"ant!" | b"trak" => MOVE,
            b"scnr" | b"sbsp" | b"ltmp" | b"gldf" | b"matg" | b"mulg" => MAP,
            b"wgit" | b"wgtz" | b"wigl" | b"hudg" | b"nhdt" | b"goof" | b"sily" | b"styl"
            | b"tdtl" => SLIDERS,
            b"adlg" | b"mdlg" | b"udlg" => FLAG,
            b"unic" | b"hmt " => FILE,
            _ => FILE,
        }
    }
}

// ---- Origin badges (V3) ----

/// A tag's origin badge: none is the retail disc.
pub const BADGE_DISC: [f32; 4] = rgb(140, 145, 155);
/// Edited by the project.
pub const BADGE_PROJECT: [f32; 4] = rgb(56, 132, 230);
/// Added by a package.
pub const BADGE_PACKAGE: [f32; 4] = rgb(176, 130, 230);

/// A small dim pill at the right edge of the row just drawn, centred on
/// it. The row is the last item, a selectable spanning the width. Returns
/// the pill's width so a caller can keep its own text clear of it.
pub fn badge_right(ui: &Ui, text: &str, colour: [f32; 4]) -> f32 {
    let [w, h] = ui.calc_text_size(text);
    let [x0, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let size = [w + 12.0, h + 2.0];
    let right = x1 - 6.0;
    let top = y0 + ((y1 - y0) - size[1]) * 0.5;
    let dl = ui.get_window_draw_list();
    dl.add_rect([right - size[0], top], [right, top + size[1]], pill_fill(colour, 0.16))
        .rounding(size[1] * 0.5)
        .filled(true)
        .build();
    dl.add_text([right - size[0] + 6.0, top + 1.0], faded(colour, 0.85), text);
    let _ = x0;
    size[0]
}

/// The outliner icon of a placement block.
#[cfg(feature = "native")]
pub fn block_icon(kind: scenario_edit::BlockKind) -> &'static str {
    use scenario_edit::BlockKind::*;
    match kind {
        Scenery => icon::MOUNTAIN,
        Vehicles => icon::CAR,
        Equipment => icon::SHIELD,
        Weapons => icon::SWORDS,
        Machines => icon::COG,
        SoundScenery => icon::SOUND,
        Crates => icon::BOX,
        StartingLocations => icon::USERS,
        NetgameFlags => icon::FLAG,
        NetgameEquipment => icon::ZAP,
        StartingEquipment => icon::KNIFE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::{BlockKind, layers::LayerId};

    #[test]
    fn gameplay_glyphs_take_their_layer_and_team_colours_from_the_theme() {
        let kind = BlockKind::StartingLocations;
        assert_eq!(placement_color(kind, None), layer_color(LayerId::SpawnPoints));
        let red = TEAM_COLORS[0].map(|v| f32::from(v) / 255.0);
        assert_eq!(placement_color(kind, Some(0)), red);
        assert_ne!(placement_color(kind, Some(1)), red);
        for team in [-1, 8, 900] {
            assert_eq!(team_color(team), NEUTRAL_COLOR);
        }
    }
}

#[cfg(test)]
mod icon_glyph_tests {
    use super::*;

    fn be16(d: &[u8], at: usize) -> usize {
        usize::from(u16::from_be_bytes([d[at], d[at + 1]]))
    }

    /// The codepoints of the subset's format 4 cmap subtables.
    fn lucide_codepoints() -> std::collections::HashSet<u32> {
        let d = LUCIDE;
        let tables = be16(d, 4);
        let cmap = (0..tables)
            .map(|i| 12 + 16 * i)
            .find(|&at| &d[at..at + 4] == b"cmap")
            .map(|at| u32::from_be_bytes(d[at + 8..at + 12].try_into().unwrap()) as usize)
            .expect("the subset has a cmap");
        let mut out = std::collections::HashSet::new();
        for i in 0..be16(d, cmap + 2) {
            let at = cmap + 4 + 8 * i;
            let sub = cmap + u32::from_be_bytes(d[at + 4..at + 8].try_into().unwrap()) as usize;
            if be16(d, sub) != 4 {
                continue;
            }
            let segs = be16(d, sub + 6) / 2;
            for s in 0..segs {
                let end = be16(d, sub + 14 + 2 * s);
                let start = be16(d, sub + 16 + 2 * segs + 2 * s);
                for c in start..=end {
                    if c != 0xFFFF {
                        out.insert(c as u32);
                    }
                }
            }
        }
        out
    }

    #[test]
    fn every_icon_constant_is_a_glyph_in_the_loaded_font() {
        let have = lucide_codepoints();
        let source = include_str!("theme.rs");
        let block = source.split("pub mod icon {").nth(1).unwrap().split("\n}\n").next().unwrap();
        let mut seen = 0;
        for line in block.lines().filter(|l| l.contains("pub const")) {
            let Some((_, rest)) = line.split_once("\\u{") else { continue };
            let code = u32::from_str_radix(rest.split('}').next().unwrap(), 16).unwrap();
            assert!(have.contains(&code), "{line} is not in lucide-subset.ttf");
            seen += 1;
        }
        assert!(seen > 30, "only {seen} icon constants found");
        assert!(have.contains(&(icon::RUN.chars().next().unwrap() as u32)));
    }
}

#[cfg(test)]
mod terminal_glyph_tests {
    use super::*;

    fn requested(c: u32) -> bool {
        TERMINAL_SYMBOLS.iter().any(|&(lo, hi)| (lo..=hi).contains(&c))
    }

    #[test]
    fn requested_ranges_cover_the_prompt_glyphs() {
        for c in [
            0xE0A0, 0xE0B0, 0xE0B2, 0xE0B4, 0xE0D7, // Powerline
            0xE5FA, 0xE711, 0xF015, 0xF07B, 0xF179, 0xEA60, // Nerd Font icons
            0x2500, 0x2502, 0x256D, 0x2570, 0x257F, // box drawing
            0x2580, 0x2588, 0x259F, // blocks
            0x2190, 0x2192, 0x21B5, // arrows
            0x25A0, 0x25B6, 0x25CF, // geometric shapes
            0x2800, 0x28FF, // Braille
        ] {
            assert!(requested(c), "U+{c:04X} is not requested");
        }
        assert!(!requested('a' as u32) && !requested(0x4E16));
    }

    #[test]
    fn excludes_are_the_exact_complement() {
        let excludes = terminal_symbol_excludes();
        let mut last = 0;
        for &(lo, hi) in &excludes {
            assert!(lo > last && lo <= hi && hi <= 0xFFFF, "{lo:X}..{hi:X}");
            last = hi;
        }
        for c in 1..=0xFFFFu32 {
            let excluded = excludes.iter().any(|&(lo, hi)| (lo..=hi).contains(&c));
            assert_eq!(excluded, !requested(c), "U+{c:04X}");
        }
    }

    #[test]
    fn symbol_ranges_are_sorted_and_disjoint() {
        for pair in TERMINAL_SYMBOLS.windows(2) {
            assert!(pair[0].1 < pair[1].0);
        }
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;
    use std::collections::BTreeSet;
    use tags::registry::Registry;

    fn u16_at(b: &[u8], at: usize) -> usize {
        usize::from(u16::from_be_bytes([b[at], b[at + 1]]))
    }

    fn u32_at(b: &[u8], at: usize) -> usize {
        u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
    }

    /// The codepoints the Lucide subset maps, read from its format 4 cmap.
    fn lucide_codepoints() -> BTreeSet<u32> {
        let b = LUCIDE;
        let tables = u16_at(b, 4);
        let cmap = (0..tables)
            .map(|i| 12 + i * 16)
            .find(|&r| &b[r..r + 4] == b"cmap")
            .map(|r| u32_at(b, r + 8))
            .expect("the font has a cmap");
        let subtables = u16_at(b, cmap + 2);
        let sub = (0..subtables)
            .map(|i| cmap + u32_at(b, cmap + 4 + i * 8 + 4))
            .find(|&o| u16_at(b, o) == 4)
            .expect("a format 4 subtable");
        let segs = u16_at(b, sub + 6) / 2;
        let end = sub + 14;
        let start = end + segs * 2 + 2;
        let delta = start + segs * 2;
        let range = delta + segs * 2;
        let mut out = BTreeSet::new();
        for i in 0..segs {
            let (lo, hi) = (u16_at(b, start + i * 2), u16_at(b, end + i * 2));
            if lo == 0xFFFF {
                continue;
            }
            for c in lo..=hi {
                let present = u16_at(b, range + i * 2) != 0
                    || (c + u16_at(b, delta + i * 2)) & 0xFFFF != 0;
                if present {
                    out.insert(c as u32);
                }
            }
        }
        out
    }

    #[test]
    fn every_groups_glyph_is_in_the_loaded_font() {
        let loaded = lucide_codepoints();
        assert!(loaded.contains(&0xE0C0), "the cmap reader finds FILE");
        let registry = Registry::builtin();
        for g in registry.groups.keys().copied().chain([map::FourCC(*b"zzzz")]) {
            let glyph = icon::for_group(g);
            let mut chars = glyph.chars();
            let c = chars.next().expect("a glyph") as u32;
            assert!(chars.next().is_none(), "{g}: one character");
            assert!(loaded.contains(&c), "{g}: U+{c:04X} is not in the Lucide subset");
        }
        assert_eq!(icon::for_group(map::FourCC(*b"weap")), icon::SWORDS);
    }
}
