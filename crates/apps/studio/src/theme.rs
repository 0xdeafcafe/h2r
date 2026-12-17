//! Forerunner steel, Covenant light: blue-slate surfaces in real steps,
//! one violet accent for what the user selects and commits, plasma cyan
//! for what the machine is doing.
//! Studio bundles Inter for text, a Lucide subset for icons, JetBrains Mono
//! for code and the terminal, and a Symbols Nerd Font cut for the
//! terminal's private-use glyphs (`assets/fonts`, OFL, ISC and MIT
//! licensed).
//!
//! The tokens, the style ([`apply`]) and the control primitives (buttons,
//! combos, checkboxes, number fields, tree rows, empty states) are
//! docs/apps/studio/frame.md, "Surfaces and controls".
//!
//! The web build (feature `web` without `native`) takes this module with
//! the pieces over native-only types left out, so much of it goes unused
//! there.
#![cfg_attr(not(feature = "native"), allow(dead_code))]
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::ffi::CString;

use dear_imgui_rs::{
    ChildFlags, ComboBoxOptions, ComboBoxPreviewMode, ComboBoxToken, Context, Drag, DrawListMut,
    FontConfig, FontId, FontSource, ItemHoveredFlags, MouseCursor, NumericFormat, StbTrueTypeFontData, Style,
    StyleColor, TableFlags, TableOptions, TableSizingPolicy, TreeNodeFlags,
    TreeNodeToken, Ui, WindowFlags,
};

#[cfg(feature = "native")]
use crate::play::LinkTone;

/// Text size in logical points. Dear ImGui 1.92 rasterises at the
/// framebuffer scale, so this stays crisp on HiDPI displays.
/// docs/apps/studio/frame.md, "Surfaces and controls": caption, body (and
/// body strong, Medium), micro, pane title, title and hero.
pub const CAPTION_SIZE: f32 = 12.0;
pub const FONT_SIZE: f32 = 13.0;
/// A page's or a document's title: one per region.
pub const TITLE_SIZE: f32 = 18.0;
/// A pane's title (`Tags`, `Imports`, a dialog's), SemiBold.
pub const PANE_TITLE_SIZE: f32 = 15.0;
/// Chip and badge text and key caps, Medium.
pub const MICRO_SIZE: f32 = 11.0;
/// Home's greeting and the Agent's setup only: one per screen.
pub const HERO_SIZE: f32 = 22.0;
/// Code (JetBrains Mono): hex, digests, paths in a well.
pub const CODE_SIZE: f32 = 12.0;
/// Code being edited (the rules and scripts editors): the body size, so
/// the source never reads smaller than the toolbar over it; its line
/// interval is about 17 points.
pub const EDITOR_CODE_SIZE: f32 = 13.0;
/// The terminal (JetBrains Mono with the symbol cut): the Console's shell
/// and the Agent's conversation.
pub const TERMINAL_SIZE: f32 = 13.0;
/// The icon size other than 13 (in text), drawn in [`Fonts::icons`]: an
/// icon button and a toast.
pub const ICON_BUTTON_SIZE: f32 = 16.0;

/// The command palette's preferred width.
pub const PALETTE_WIDTH: f32 = 744.0;

/// Inter 4.001, the Latin cut (SIL OFL 1.1, `assets/fonts/Inter-LICENSE.txt`;
/// `assets/fonts/README-symbols.txt` has where each file comes from).
pub(crate) static INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
static INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
static LUCIDE: &[u8] = include_bytes!("../assets/fonts/lucide-subset.ttf");
static DEVICE_MARKS: &[u8] = include_bytes!("../assets/fonts/device-marks.ttf");
/// JetBrains Mono Regular 2.304, unmodified (SIL OFL 1.1,
/// `assets/fonts/JetBrainsMono-LICENSE.txt`).
static MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");

/// The fonts the UI pushes.
#[derive(Clone, Copy, Debug)]
pub struct Fonts {
    /// Inter Regular with the icons merged in (the default font).
    pub regular: FontId,
    /// Inter Medium with the icons, body strong: button labels, the
    /// selected tab and row, form section labels, card titles.
    pub medium: FontId,
    /// Inter SemiBold with the icons, for headings.
    pub bold: FontId,
    pub caption: FontId,
    /// Inter SemiBold at [`TITLE_SIZE`]: a page's or a document's title.
    pub title: FontId,
    /// Inter SemiBold at [`PANE_TITLE_SIZE`]: a pane's title.
    pub pane_title: FontId,
    /// Inter Medium at [`MICRO_SIZE`]: chip and badge text, key caps.
    pub micro: FontId,
    /// Inter SemiBold at [`HERO_SIZE`]: Home's greeting, the Agent's setup.
    pub hero: FontId,
    /// The Lucide icons on their own (Inter merged in after them), for
    /// glyphs at sizes other than 13 through `push_font_with_size`; its
    /// line is the glyph's em box, so a glyph centres in its row.
    pub icons: FontId,
    /// Three platform marks, kept out of the general UI icon range.
    device_marks: FontId,
    /// JetBrains Mono at [`CODE_SIZE`], for code in the script editor and
    /// the log.
    pub code: FontId,
    /// JetBrains Mono at [`TERMINAL_SIZE`] (box drawing, blocks, arrows and
    /// geometric shapes are its own) with the symbol font merged in for the
    /// private-use ranges (Powerline, Nerd Font icons); see
    /// [`TERMINAL_SYMBOLS`].
    pub terminal: FontId,
}

/// The ranges the terminal font asks the symbol font for: the private-use
/// rows only (Powerline and the Nerd Font icon sets). JetBrains Mono, loaded
/// first, draws box drawing, blocks, arrows and shapes. Dear ImGui 1.92 loads
/// glyphs on demand, so the atlas is told what to leave out (the
/// complement, [`terminal_symbol_excludes`]) rather than what to take.
/// The Nerd Font Material Design block (U+F0001 and up) lies outside a
/// 16-bit `ImWchar`; those cells draw the missing-glyph box.
pub const TERMINAL_SYMBOLS: &[(u32, u32)] = &[
    (0xE000, 0xE0A0 - 1), // Nerd Font: Pomicons and friends
    (0xE0A0, 0xE0D7),     // Powerline and Powerline Extra
    (0xE0D8, 0xF8FF),     // Nerd Font: Devicons, Font Awesome, Octicons, Seti, Weather, Codicons
];

/// Studio spacing in logical points, shared by every density.
pub const TIGHT: f32 = 4.0;
pub const GAP: f32 = 8.0;
pub const EDGE: f32 = 12.0;
pub const GROUP_GAP: f32 = 16.0;
pub const PAGE_MARGIN: f32 = 24.0;
/// The pane grid shared by all densities, dialogs and the tag sheet.
pub const WINDOW_PADDING: [f32; 2] = [EDGE, GAP];
pub const PANE_HEAD_H: f32 = 56.0;
/// Padding inside menus, combo lists and tooltips.
pub const POPUP_PADDING: [f32; 2] = WINDOW_PADDING;

/// The 16-bit codepoints outside [`TERMINAL_SYMBOLS`], as inclusive ranges.
pub fn terminal_symbol_excludes() -> Vec<(u32, u32)> {
    excludes_outside(TERMINAL_SYMBOLS)
}

/// The symbols the text fonts take from JetBrains Mono: the arrows (U+2190
/// to U+21FF: the `→` of a value change, `8.0 → 10.0`, and `⇧` `↩`) and
/// Miscellaneous Technical (U+2300 to U+23FF: the key marks `⌘` `⌥` `⌃`
/// `⌫` `⏎` of a shortcut). The bundled Inter has none of them, and Dear
/// ImGui would draw "?" in their place.
pub const TEXT_SYMBOLS: &[(u32, u32)] = &[(0x2190, 0x21FF), (0x2300, 0x23FF)];

/// The 16-bit codepoints outside `keep` (sorted, disjoint), as inclusive
/// ranges: what a merged font is told to leave out.
fn excludes_outside(keep: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut next = 1u32;
    for &(lo, hi) in keep {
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

/// The icons as a font entry of their own, with Inter merged in after them.
fn icon_font(size: f32) -> [FontSource<'static>; 2] {
    let text = source(INTER_REGULAR, size).with_config(FontConfig::new().merge_mode(true));
    [source(LUCIDE, size), text]
}

/// JetBrains Mono merged into a text font for [`TEXT_SYMBOLS`] alone.
fn arrows(size: f32) -> FontSource<'static> {
    source(MONO, size).with_config(FontConfig::new().merge_mode(true).glyph_exclude_ranges(&excludes_outside(TEXT_SYMBOLS)))
}

fn icons(size: f32) -> FontSource<'static> {
    // Icons sit a touch low against Inter's x-height; nudge them up and
    // give them a fixed advance so toolbars line up.
    source(LUCIDE, size).with_config(
        FontConfig::new()
            .merge_mode(true)
            .glyph_offset([0.0, 1.5])
            .glyph_min_advance_x(size * 1.15),
    )
}

/// The glyph order comes from scripts/device-marks (Go). Each code
/// belongs to this face alone, so draw the mark with its font selected.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum DeviceMark {
    Apple = 0xe001,
    Meta = 0xe002,
    Xbox = 0xe003,
}

impl DeviceMark {
    fn glyph(self) -> char {
        char::from_u32(self as u32).expect("device mark codepoint")
    }

    pub(crate) fn draw(self, ui: &Ui, fonts: &Fonts, at: [f32; 2]) {
        let _font = ui.push_font(fonts.device_marks);
        let mut buf = [0; 4];
        let glyph: &str = self.glyph().encode_utf8(&mut buf);
        ui.get_window_draw_list().add_text(at, TEXT, glyph);
    }
}

/// The characters of `text` that neither Inter nor the icon font has, so
/// Dear ImGui would draw its "?" for them. Control characters do not count.
#[cfg(feature = "native")]
pub fn missing_glyphs(text: &str) -> Vec<char> {
    use ab_glyph::{Font, FontRef};
    let inter = FontRef::try_from_slice(INTER_REGULAR).expect("bundled Inter font");
    let icons = FontRef::try_from_slice(LUCIDE).expect("bundled icon font");
    let mono = FontRef::try_from_slice(MONO).expect("bundled JetBrains Mono");
    let arrow = |c: char| TEXT_SYMBOLS.iter().any(|&(lo, hi)| (lo..=hi).contains(&(c as u32))) && mono.glyph_id(c).0 != 0;
    let mut out: Vec<char> = text
        .chars()
        .filter(|c| !c.is_control() && inter.glyph_id(*c).0 == 0 && icons.glyph_id(*c).0 == 0 && !arrow(*c))
        .collect();
    out.dedup();
    out
}

/// The regular font alone, for a second context (the Game window's):
/// [`load_fonts`] also sets this thread's bold and caption fonts, which
/// must stay the main context's.
pub fn load_body_font(ctx: &mut Context) -> FontId {
    ctx.font_atlas().add_font(&[source(INTER_REGULAR, FONT_SIZE), icons(FONT_SIZE), arrows(FONT_SIZE)])
}

/// Add the fonts to the context's atlas. The first is the default.
pub fn load_fonts(ctx: &mut Context) -> Fonts {
    let atlas = ctx.font_atlas();
    let regular = atlas.add_font(&[source(INTER_REGULAR, FONT_SIZE), icons(FONT_SIZE), arrows(FONT_SIZE)]);
    let medium = atlas.add_font(&[source(INTER_MEDIUM, FONT_SIZE), icons(FONT_SIZE), arrows(FONT_SIZE)]);
    let bold = atlas.add_font(&[source(INTER_SEMIBOLD, FONT_SIZE), icons(FONT_SIZE), arrows(FONT_SIZE)]);
    let caption = atlas.add_font(&[source(INTER_REGULAR, CAPTION_SIZE), icons(CAPTION_SIZE), arrows(CAPTION_SIZE)]);
    let title = atlas.add_font(&[source(INTER_SEMIBOLD, TITLE_SIZE), icons(TITLE_SIZE), arrows(TITLE_SIZE)]);
    let pane_title =
        atlas.add_font(&[source(INTER_SEMIBOLD, PANE_TITLE_SIZE), icons(PANE_TITLE_SIZE), arrows(PANE_TITLE_SIZE)]);
    let micro = atlas.add_font(&[source(INTER_MEDIUM, MICRO_SIZE), icons(MICRO_SIZE), arrows(MICRO_SIZE)]);
    let hero = atlas.add_font(&[source(INTER_SEMIBOLD, HERO_SIZE), icons(HERO_SIZE), arrows(HERO_SIZE)]);
    let icons = atlas.add_font(&icon_font(FONT_SIZE));
    let device_marks = atlas.add_font(&[source(DEVICE_MARKS, 18.0)]);
    let code = atlas.add_font(&[source(MONO, CODE_SIZE)]);
    let mut terminal = vec![source(MONO, TERMINAL_SIZE)];
    terminal.extend(terminal_symbols(TERMINAL_SIZE));
    let terminal = atlas.add_font(&terminal);
    MEDIUM_FONT.with(|f| f.set(Some(medium)));
    BOLD_FONT.with(|f| f.set(Some(bold)));
    CAPTION_FONT.with(|f| f.set(Some(caption)));
    CODE_FONT.with(|f| f.set(Some(code)));
    TITLE_FONT.with(|f| f.set(Some(title)));
    ICON_FONT.with(|f| f.set(Some(icons)));
    Fonts {
        terminal,
        regular,
        medium,
        bold,
        caption,
        title,
        pane_title,
        micro,
        hero,
        device_marks,
        icons,
        code,
    }
}

thread_local! {
    /// The Medium font button labels, the selected tab and row and form
    /// section labels draw in, set by [`load_fonts`].
    static MEDIUM_FONT: Cell<Option<FontId>> = const { Cell::new(None) };
    /// The icons-only font, for glyphs at other sizes ([`Fonts::icons`]).
    static ICON_FONT: Cell<Option<FontId>> = const { Cell::new(None) };
    /// The bold font [`fold`] and the headers push, set by [`load_fonts`].
    static BOLD_FONT: Cell<Option<FontId>> = const { Cell::new(None) };
    /// The 12 pt Mono face for numbers and storage values.
    static CODE_FONT: Cell<Option<FontId>> = const { Cell::new(None) };
    /// The caption font the row notes and key caps draw in.
    static CAPTION_FONT: Cell<Option<FontId>> = const { Cell::new(None) };
    /// The SemiBold 18 font of a page header's title, set by [`load_fonts`].
    static TITLE_FONT: Cell<Option<FontId>> = const { Cell::new(None) };
    /// The screen x the next [`tree_node`] labels are cut at
    /// ([`tree_label_clip`]).
    static TREE_CLIP: Cell<Option<f32>> = const { Cell::new(None) };
    /// The ink of the next [`tree_node`] labels ([`tree_label_ink`]).
    static TREE_INK: Cell<Option<[f32; 4]>> = const { Cell::new(None) };
}

/// The tint under the pointer on a [`fold`] (a fold has no fill at rest).
pub const FOLD_HOVER: [f32; 4] = HOVER;

/// RGBA from 0..255 components.
const fn rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}
/// Device illustrations use packed 0xRRGGBB swatches for their artwork.
pub(crate) const fn illustration_ink(packed: u32) -> [f32; 4] {
    let [_, r, g, b] = packed.to_be_bytes();
    rgb(r, g, b)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a]
}

/// The swapchain clear and the empty dock space.
pub const BG: [f32; 4] = rgb(8, 10, 14);
/// The menu bar, global bar, document strip and footer.
pub const CHROME: [f32; 4] = rgb(16, 20, 26);
/// A document's view strip below its title.
pub const HEADER: [f32; 4] = rgb(22, 27, 35);
/// The page behind the panes.
pub const CANVAS: [f32; 4] = rgb(29, 35, 45);
/// The library, outline, inspector, drawer and other docked panes.
pub const PANE: [f32; 4] = rgb(40, 49, 62);
pub const SIDEBAR: [f32; 4] = PANE;
/// Focus and floating surfaces lift the pane halfway to the control face.
pub const FRONT_PANE: [f32; 4] = premix(RAISED, PANE, 0.5);

/// A raised card on the canvas, its 30 pt head band, and the 1 pt light
/// along its top edge inside the border.
pub const CARD: [f32; 4] = rgb(39, 47, 59);
pub const CARD_HEAD: [f32; 4] = rgb(45, 54, 67);
pub const CARD_LIGHT: [f32; 4] = rgb(49, 59, 74);
/// Where a film or screenshot is shown: near black, as a player's.
pub const STAGE: [f32; 4] = rgb(8, 10, 14);
/// White at `alpha`: a mark, a hairline or a wash over a picture.
pub const fn white(alpha: f32) -> [f32; 4] {
    [1.0, 1.0, 1.0, alpha]
}
/// Black at `alpha`: a scrim over a picture.
pub const fn black(alpha: f32) -> [f32; 4] {
    [0.0, 0.0, 0.0, alpha]
}
/// The Films page's bars drawn over a picture: the player's bar, a card's
/// footer and a tooltip, each a near-black wash.
pub const PICTURE_BAR: [f32; 4] = [0.08, 0.08, 0.09, 0.88];
pub const PICTURE_CARD: [f32; 4] = [0.07, 0.07, 0.08, 0.86];
pub const PICTURE_TIP: [f32; 4] = [0.05, 0.05, 0.06, 0.92];
/// A picture drawn dimmed (a poster's still behind its play mark).
pub const PICTURE_DIM: [f32; 4] = [0.35, 0.35, 0.35, 1.0];
/// Wells: text inputs, number fields, search, a checkbox's box, a
/// waveform, the hex dump, the terminal, the code editor, a picture stage.
pub const INPUT: [f32; 4] = rgb(13, 16, 21);
pub const WELL: [f32; 4] = INPUT;
/// A well under the pointer.
pub const WELL_HOVER: [f32; 4] = rgb(17, 21, 27);
/// A secondary button, a combo, a field button: a raised control.
pub const RAISED: [f32; 4] = rgb(48, 58, 73);
pub const RAISED_HOVER: [f32; 4] = rgb(58, 70, 88);
/// A raised control while it is held: darker than at rest, pressed in.
pub const RAISED_PRESS: [f32; 4] = rgb(40, 49, 64);
pub const CONTROL: [f32; 4] = RAISED;
pub const CONTROL_HOVER: [f32; 4] = RAISED_HOVER;
pub const CONTROL_PRESS: [f32; 4] = RAISED_PRESS;
/// The pane's primary verb ([`ButtonKind::Primary`]), a switch or a
/// checkbox on, a slider's fill: Covenant violet, its hover and its press.
pub const PRIMARY: [f32; 4] = rgb(98, 80, 224);
pub const PRIMARY_HOVER: [f32; 4] = rgb(111, 92, 235);
pub const PRIMARY_PRESS: [f32; 4] = rgb(84, 67, 196);
/// A primary button's label: white, 5.6:1 on [`PRIMARY`], 4.8:1 on its hover.
pub const PRIMARY_INK: [f32; 4] = rgb(255, 255, 255);
/// Overlays: popups, menu lists, combo lists, tooltips, toasts, the
/// palette, dialogs; and a row under the pointer on one.
pub const POPUP: [f32; 4] = FRONT_PANE;
pub const OVERLAY: [f32; 4] = POPUP;
pub const POPUP_HOVER: [f32; 4] = rgb(54, 65, 83);
/// Row separators, a waveform's centre line, table cell lines. Never on a
/// card ([`RULE`] there).
pub const LINE_SOFT: [f32; 4] = rgb(42, 50, 63);
/// Pane edges, splitters at rest, section rules, the rule under a bar.
pub const RULE: [f32; 4] = rgb(56, 67, 84);
pub const LINE: [f32; 4] = RULE;
/// Card borders, control and well borders, badge outlines, the scrollbar
/// grab at rest.
pub const RULE_STRONG: [f32; 4] = rgb(77, 91, 114);
pub const LINE_STRONG: [f32; 4] = RULE_STRONG;
/// The 1 pt border of wells and raised controls at rest. Bare commands
/// have none.
pub const CONTROL_BORDER: [f32; 4] = RULE_STRONG;
/// A control's border under the pointer, while held and on an open combo;
/// an overlay's border; a hot splitter.
pub const CONTROL_BORDER_HOVER: [f32; 4] = rgb(111, 128, 153);
pub const LINE_HOVER: [f32; 4] = CONTROL_BORDER_HOVER;
/// A checkbox's or a switch's border under the pointer.
pub const BOX_HOVER: [f32; 4] = CONTROL_BORDER_HOVER;
/// The 1 pt border of a control over [`INPUT`] or [`RAISED`].
pub const CONTROL_BORDER_RAISED: [f32; 4] = CONTROL_BORDER;
/// What the user reads or edits. 13.4:1 on [`CANVAS`], 10.7:1 on [`POPUP`].
pub const TEXT: [f32; 4] = rgb(232, 237, 244);
/// Placeholders, counts, units, meta. Never a sentence. 4.5:1 or more on
/// every surface but an overlay (4.45:1) and a raised control (4.1:1),
/// where meta takes [`DIM`].
pub const FAINT: [f32; 4] = rgb(142, 155, 174);
/// Text that is permanently unavailable (exempt from AA).
pub const DISABLED: [f32; 4] = rgb(94, 105, 121);
/// Selection, the same on every surface: a violet the type glyphs and the
/// state colours never use. A 2 pt [`ACCENT`] bar marks a selected row.
pub const SELECT: [f32; 4] = rgb(46, 45, 85);
/// A selected row under the pointer. Opaque, so hover and selection never
/// stack.
pub const SELECT_HOVER: [f32; 4] = rgb(56, 54, 106);
/// A selected tool or tab while it is held.
pub const SELECT_PRESS: [f32; 4] = rgb(39, 38, 73);
/// A hovered row, a ghost button under the pointer, where no [`surface`]
/// guard says otherwise: [`Surface::Canvas`]'s.
pub const HOVER: [f32; 4] = Surface::Canvas.hover();
/// A pressed row or ghost button: a step darker than its hover.
pub const PRESS: [f32; 4] = Surface::Canvas.press();
/// The words a filter matched, behind a row's title (the Outliner).
pub const FILTER_MARK: [f32; 4] = rgb(77, 71, 126);
/// The scenario and model viewports' clear (sRGB): a well.
pub const VIEWPORT_BG: [f32; 4] = rgb(13, 16, 21);
/// The plate under text on the viewport.
pub const SCRIM: [f32; 4] = rgba(8, 10, 14, 0.66);
/// The dim behind a modal (`ModalWindowDimBg`).
pub const MODAL_DIM: [f32; 4] = rgba(8, 10, 14, 0.55);
/// The drop edge under a raised button and the inner shade of a well.
pub const SHADOW: [f32; 4] = rgb(3, 4, 6);

/// The surface a pane or a region is drawn on, so a bare control, a row
/// and a stripe take the hover, press and stripe fills that read on it
/// ([`surface`]). Selection is the same on every surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Surface {
    /// The bars ([`CHROME`]).
    Chrome,
    /// Sidebars, inspectors, the drawer's body and a document's header
    /// ([`PANE`]).
    Sidebar,
    /// A document's body, a page ([`CANVAS`]).
    #[default]
    Canvas,
    /// A card on the canvas ([`CARD`]).
    Card,
    /// A popup, a menu, a tooltip, a dialog ([`OVERLAY`]).
    Overlay,
}

impl Surface {
    /// The surface's own fill.
    pub const fn fill(self) -> [f32; 4] {
        match self {
            Surface::Chrome => CHROME,
            Surface::Sidebar => SIDEBAR,
            Surface::Canvas => CANVAS,
            Surface::Card => CARD,
            Surface::Overlay => OVERLAY,
        }
    }

    /// A row's or a bare control's fill under the pointer.
    pub const fn hover(self) -> [f32; 4] {
        match self {
            Surface::Chrome => rgb(26, 32, 41),
            Surface::Sidebar | Surface::Overlay => POPUP_HOVER,
            Surface::Canvas => rgb(38, 46, 58),
            Surface::Card => rgb(49, 59, 74),
        }
    }

    /// That fill while held: between the surface and its hover.
    pub const fn press(self) -> [f32; 4] {
        match self {
            Surface::Chrome => rgb(21, 26, 34),
            Surface::Sidebar | Surface::Overlay => RAISED,
            Surface::Canvas => rgb(33, 40, 51),
            Surface::Card => rgb(44, 53, 66),
        }
    }

    /// An odd row's fill in a table or a `kv` list. Bars and overlays have
    /// no stripes: their own fill.
    pub const fn stripe(self) -> [f32; 4] {
        match self {
            Surface::Sidebar => FRONT_PANE,
            Surface::Canvas => rgb(35, 42, 53),
            Surface::Card => rgb(43, 51, 64),
            Surface::Chrome | Surface::Overlay => self.fill(),
        }
    }
}

thread_local! {
    /// The surface being drawn on ([`surface`]).
    static SURFACE: Cell<Surface> = const { Cell::new(Surface::Canvas) };
}

/// The surface being drawn on: [`Surface::Canvas`] unless a [`surface`]
/// guard says otherwise.
pub fn current_surface() -> Surface {
    SURFACE.with(Cell::get)
}

/// Restores the surface on drop ([`surface`]).
pub struct SurfaceGuard {
    prev: Surface,
}

impl Drop for SurfaceGuard {
    fn drop(&mut self) {
        SURFACE.with(|c| c.set(self.prev));
    }
}

/// Draw on `s` while the guard lives: [`control_fill`], [`tree_row`] and
/// the tables read its hover, press and stripe. A pane pushes it once, as
/// it pushes its [`density`].
pub fn surface(ui: &Ui, s: Surface) -> SurfaceGuard {
    let _ = ui;
    SurfaceGuard { prev: SURFACE.with(|c| c.replace(s)) }
}

/// [`BG`] as a swapchain clear colour. Dear ImGui's wgpu renderer runs in
/// `GammaMode::Srgb` on an sRGB target (the exact sRGB curve), so the
/// clear decodes with the same curve and reads as the panes' [`BG`]; on a
/// linear target it is as is.
pub fn clear_colour(srgb_target: bool) -> [f64; 4] {
    let [r, g, b, a] = BG;
    let c = |v: f32| {
        let v = f64::from(v);
        if !srgb_target {
            v
        } else if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    [c(r), c(g), c(b), f64::from(a)]
}

/// An image drawn as it is: no tint.
pub const IMAGE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Under a warped game picture, where the warp leaves the frame uncovered:
/// the game's own black.
pub const PICTURE_BACKING: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// A colour swatch with no colour to show.
pub const SWATCH_NONE: [f32; 4] = [0.3, 0.3, 0.3, 1.0];
/// The controls catalogue's sample tint, `#3366ff`.
pub const SAMPLE_TINT: [f32; 4] = [0.2, 0.4, 1.0, 1.0];
/// A cinematic frame's burn-in chips, over the picture.
pub const BURN_IN_CHIP: [f32; 4] = [0.0, 0.0, 0.0, 0.55];
/// A cinematic frame's step-out switch at rest, over the picture.
pub const OVER_PICTURE_SWITCH: [f32; 4] = [0.0, 0.0, 0.0, 0.6];
pub const HUD_WIDGET: [f32; 4] = [0.35, 0.8, 1.0, 0.45];
pub const SCREEN_WIDGET: [f32; 4] = [0.35, 0.8, 1.0, 0.55];
pub const WIDGET_FOCUS: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
pub const WIDGET_ERROR: [f32; 4] = ERROR;
pub const SAFE_FRAME: [f32; 4] = [0.4, 1.0, 0.45, 0.8];
pub const HIDDEN_WIDGET: [f32; 4] = [0.6, 0.6, 0.6, 0.5];
pub const OTHER_HUD: [f32; 4] = [1.0, 0.75, 0.2, 0.5];
pub const RESERVED_AREA: [f32; 4] = [1.0, 0.75, 0.2, 0.8];

/// The capture callouts' one colour (an orange the theme never uses) and
/// the ink of their numbers (`headless::draw_callouts`).
pub const CALLOUT: [f32; 4] = [1.0, 0.55, 0.12, 1.0];
pub const CALLOUT_INK: [f32; 4] = [0.08, 0.08, 0.1, 1.0];

/// A node type's colour by its mark (`app::frame::NodeType`), on the mark,
/// the chain link and the bench header. Type colours stay on the type
/// glyph only.
pub fn type_colour(mark: char) -> [f32; 4] {
    match mark {
        'L' => [0.36, 0.62, 0.95, 1.0],
        'P' => [0.45, 0.78, 0.95, 1.0],
        'T' => [0.70, 0.70, 0.74, 1.0],
        'M' => [0.95, 0.62, 0.30, 1.0],
        'H' => [0.85, 0.45, 0.80, 1.0],
        'B' => [0.35, 0.80, 0.55, 1.0],
        'S' => [0.95, 0.80, 0.35, 1.0],
        'A' => [0.75, 0.55, 0.95, 1.0],
        'F' => [0.95, 0.45, 0.40, 1.0],
        'C' => [0.55, 0.85, 0.85, 1.0],
        'U' => [0.60, 0.75, 0.40, 1.0],
        'R' => [0.90, 0.90, 0.50, 1.0],
        'K' => [0.55, 0.60, 0.95, 1.0],
        'G' => [0.95, 0.35, 0.55, 1.0],
        'D' => [0.80, 0.70, 0.45, 1.0],
        'V' => [0.95, 0.72, 0.55, 1.0],
        'N' => [0.65, 0.80, 0.95, 1.0],
        _ => [0.55, 0.55, 0.55, 1.0],
    }
}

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
/// Colours shared by the viewport's layers and the View legend.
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
        // Pale for all collision; the invisible walls take the barrier
        // zone's cool grey (`game_markers::look::BARRIER`).
        LayerId::LevelCollision => [0.75, 0.85, 0.95],
        LayerId::CollisionOnly => scenario_edit::marker_view::game_markers::look::BARRIER,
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
/// A trigger volume's colour as each of its kinds: its zone's tint from
/// the shared marker colours (`game_markers::volume_look::Zone::tint`).
pub fn volume_color(kind: scenario_edit::volumes::VolumeKind) -> [f32; 3] {
    scenario_edit::marker_view::zone_of(kind).tint()
}

/// The edges of the selected volume.
pub const VOLUME_SELECTED: [f32; 3] = [1.0, 1.0, 1.0];

/// Covenant violet: what is the user's. Underlines, focus rings, selected
/// bars, edited marks, links, accent glyphs, a waveform's ink.
pub const ACCENT: [f32; 4] = rgb(155, 138, 255);
/// Accent text on [`OVERLAY`], [`CONTROL`] and [`SELECT`]; a link under
/// the pointer; a primary button's border under the pointer.
pub const ACCENT_BRIGHT: [f32; 4] = rgb(174, 162, 255);
/// An accent chip's fill, an edited row's wash.
pub const ACCENT_SOFT: [f32; 4] = rgb(47, 49, 79);
/// An active element's bar in a field list (`fields::block_bar`).
pub const ACTIVE_CONTROL: [f32; 4] = RULE_STRONG;
/// Labels, secondary text, unselected tabs, icons at rest.
pub const DIM: [f32; 4] = rgb(170, 180, 195);
/// Failed, refused, danger text. Only for something that failed or will
/// destroy work.
pub const ERROR: [f32; 4] = rgb(255, 107, 94);
/// Done, connected, kept, saved.
pub const OK: [f32; 4] = rgb(61, 214, 140);
/// Needs attention, unsaved, spend over a limit.
pub const WARN: [f32; 4] = rgb(245, 185, 66);
/// A neutral notice, read-only, a refusal that protects the owner. Not
/// "running": that is [`ACTIVITY`].
pub const INFO: [f32; 4] = rgb(90, 169, 255);
/// Plasma cyan: what the machine is doing. Progress, a spinner, training,
/// generating, the agent working, a job in flight.
pub const ACTIVITY: [f32; 4] = rgb(45, 212, 232);
/// The VR Performance tab's record stage segment, between the draw's blue
/// and the GPU's accent.
pub const STAGE_RECORD: [f32; 4] = [0.45, 0.72, 0.72, 1.0];
/// The VR Performance tab's read-back stage segment, between the GPU's
/// accent and the copy's grey.
pub const STAGE_READBACK: [f32; 4] = [0.62, 0.55, 0.86, 1.0];
/// A banner's or chip's fill: the state colour at 16 % on [`CANVAS`],
/// pre-mixed. Text on it is [`TEXT`]; only the glyph or dot takes the
/// state colour.
pub const OK_SOFT: [f32; 4] = rgb(34, 64, 60);
pub const WARN_SOFT: [f32; 4] = rgb(64, 59, 48);
pub const ERROR_SOFT: [f32; 4] = rgb(65, 47, 53);
pub const INFO_SOFT: [f32; 4] = rgb(39, 56, 79);
pub const ACTIVITY_SOFT: [f32; 4] = rgb(32, 63, 75);
/// The filled face of a destructive dialog's Enter target, its hover and
/// its press; its label is white.
pub const DANGER_FILL: [f32; 4] = rgb(201, 59, 48);
pub const DANGER_FILL_HOVER: [f32; 4] = rgb(207, 65, 54);
pub const DANGER_FILL_PRESS: [f32; 4] = rgb(168, 47, 38);
/// A danger button held: under its [`ERROR_SOFT`] hover.
pub const DANGER_PRESS: [f32; 4] = rgb(53, 36, 41);
/// The bar row under the menu (the global bar and the chain row).
pub const BAR: f32 = 32.0;
pub const SEARCH_SCOPE: &str = "Search tags, maps, fields and commands";
pub const BAR_BG: [f32; 4] = CHROME;
/// The drawer row at the foot of the frame.
pub const DRAWER_ROW: f32 = 36.0;
/// The bar's, the chain row's and the drawer row's padding at their left
/// and right ends.
pub const BAR_PAD_X: f32 = EDGE;
/// A control's height in the comfortable density: a button, an input, a
/// combo. [`control_h`] is the current density's.
pub const CONTROL_H: f32 = 26.0;
/// A control's height in the compact density (data surfaces).
pub const CONTROL_H_COMPACT: f32 = 22.0;
/// A list, tree or menu row in the comfortable density. Form rows are
/// [`CONTROL_H`] plus 4 of spacing. [`row_h`] is the current density's.
pub const ROW_H: f32 = 26.0;
/// A row in the compact density: form rows are 22 plus 4 of spacing.
pub const ROW_H_COMPACT: f32 = 22.0;
/// The viewport's tool strip and the bench's head rows.
pub const STRIP_H: f32 = 34.0;
/// The gap between two panes: a 1 pt hairline.
pub const PANE_GAP: f32 = 1.0;
/// Insets on a one-row viewport strip, in logical points.
pub const STRIP_INSET_X: f32 = STRIP_EDGE;
pub const STRIP_INSET_Y: f32 = (STRIP_H - CONTROL_H) * 0.5;
/// Space between adjacent choices in a segmented control.
pub const SEGMENT_GAP: f32 = TIGHT;

// ---- Shape (docs/apps/studio/frame-content.md, "Surfaces and controls") ----

/// A control's radius: buttons of every kind, icon buttons, field
/// buttons, inputs, combos, number fields, tabs and the focus ring.
/// These constants are the defaults, including for compile-time uses.
pub const CONTROL_R: f32 = 5.0;
/// Native frames outside Tag data.
const FRAME_R: f32 = 0.0;
/// Tag data wells and their focus rings.
pub(crate) const FORM_R: f32 = 2.0;
/// A check box's radius.
pub const CHECK_R: f32 = 4.0;
/// A child well's radius (`panel_body`, a well inside a pane; a waveform,
/// hex or code block).
pub const CHILD_R: f32 = 0.0;
/// A card's radius on the canvas.
pub const CARD_R: f32 = 8.0;
/// A popup's, a menu's, a combo list's, a dialog's and a toast's radius.
pub const POPUP_R: f32 = 0.0;
/// A tooltip's radius.
pub const TOOLTIP_R: f32 = 6.0;
/// A chip's and a badge's radius: a pill, half its 18 pt height.
pub const BADGE_R: f32 = 9.0;
/// The scrollbar is a pill, half its width. A slider's grab is a control.
const SCROLLBAR_W: f32 = 10.0;
pub const SCROLLBAR_R: f32 = 5.0;
pub const GRAB_R: f32 = 3.0;

/// Temporary capture comparison. Each painter supplies its original radius
/// so the default keeps even the one-off shapes of the framed look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Default,
    Round,
    Even,
    Square,
}

#[cfg(test)]
thread_local! {
    static SHOT_SHAPE: Cell<Option<Shape>> = const { Cell::new(None) };
}

/// Wrap both style installation and drawing, without changing another test's look.
#[cfg(test)]
pub(crate) fn with_shape<T>(look: Shape, draw: impl FnOnce() -> T) -> T {
    struct Restore(Option<Shape>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SHOT_SHAPE.set(self.0);
        }
    }
    let _restore = Restore(SHOT_SHAPE.replace(Some(look)));
    draw()
}

pub(crate) fn shape() -> Shape {
    #[cfg(test)]
    if let Some(look) = SHOT_SHAPE.get() {
        return look;
    }
    static LOOK: std::sync::LazyLock<Shape> = std::sync::LazyLock::new(|| {
        match std::env::var("H2_SHAPE").as_deref() {
            Ok("round") => Shape::Round,
            Ok("even") => Shape::Even,
            Ok("square") => Shape::Square,
            _ => Shape::Default,
        }
    });
    *LOOK
}

pub(crate) fn control_r(default: f32) -> f32 {
    match shape() {
        Shape::Default => default,
        Shape::Round => 6.0,
        Shape::Even => 3.0,
        Shape::Square => 0.0,
    }
}

pub(crate) fn container_r(default: f32) -> f32 {
    match shape() {
        Shape::Default => default,
        Shape::Round => 8.0,
        Shape::Even => 4.0,
        Shape::Square => 0.0,
    }
}

pub(crate) fn pane_r() -> f32 {
    container_r(0.0)
}

pub(crate) fn row_r() -> f32 {
    control_r(0.0)
}

pub(crate) fn pill_r(default: f32, height: f32) -> f32 {
    if shape() == Shape::Default { default } else { height * 0.5 }
}

pub(crate) fn tooltip_r(default: f32) -> f32 {
    if shape() == Shape::Square { TOOLTIP_R } else { container_r(default) }
}

#[cfg(test)]
#[test]
fn shape_comparison_preserves_defaults_and_scopes_captures() {
    with_shape(Shape::Default, || {
        for (look, control, container, tip) in [
            (Shape::Round, 6.0, 8.0, 8.0),
            (Shape::Even, 3.0, 4.0, 4.0),
            (Shape::Square, 0.0, 0.0, TOOLTIP_R),
        ] {
            with_shape(look, || {
                for r in [CONTROL_R, FRAME_R, FORM_R, CHILD_R, CHECK_R, GRAB_R] {
                    assert_eq!(control_r(r), control);
                }
                assert_eq!(row_r(), control);
                assert_eq!(container_r(POPUP_R), container);
                assert_eq!(container_r(CARD_R), container);
                assert_eq!(pane_r(), container);
                assert_eq!(tooltip_r(0.0), tip);
                assert_eq!(pill_r(FRAME_R, BADGE_H), BADGE_R);
            });
            assert_eq!(shape(), Shape::Default);
        }
        assert_eq!(control_r(FORM_R), FORM_R);
        assert_eq!(container_r(CARD_R), CARD_R);
        assert_eq!(tooltip_r(0.0), 0.0);
        assert_eq!(pill_r(FRAME_R, BADGE_H), FRAME_R);
    });
}

/// Keyboard focus is a 2 pt accent ring inside the hit area, in place of
/// the control's border.
pub const FOCUS_RING_W: f32 = 2.0;
/// The space between two cards on the canvas.
pub const CARD_GAP: f32 = WINDOW_PADDING[1];
/// A card's head band, comfortable and compact.
pub const CARD_HEAD_H: f32 = 30.0;
pub const CARD_HEAD_H_COMPACT: f32 = 26.0;
/// A card body uses the pane inset at every density.
pub const CARD_PAD: [f32; 2] = WINDOW_PADDING;
/// A disabled block's opacity (`disabled_alpha`).
pub const DISABLED_ALPHA: f32 = 0.5;

// ---- Motion (docs/apps/studio/design-standards.md, "Motion") ----
//
// Seconds. A frame is drawn only while something changes: an animation
// asks for frames while it runs and stops when it ends, and nothing loops
// at rest. With the system's Reduce Motion on every duration is 0.

/// A hover fill fading in, and out (rows, ghost buttons, tabs).
pub const ANIM_HOVER_IN: f32 = 0.08;
pub const ANIM_HOVER_OUT: f32 = 0.14;
/// Something sliding to a new place: a tab's underline, a segmented pill.
pub const ANIM_MOVE: f32 = 0.16;
/// A switch's thumb sliding and its track's colour cross-fading.
pub const ANIM_SWITCH: f32 = 0.12;
/// A fold's chevron turning (its body appears at once).
pub const ANIM_FOLD: f32 = 0.10;
/// A popup, a menu or a tooltip fading in and rising 4 pt; it closes at once.
pub const ANIM_POPUP: f32 = 0.09;
pub const ANIM_POPUP_RISE: f32 = 4.0;
/// A keyboard focus ring fading in.
pub const ANIM_FOCUS: f32 = 0.08;
/// A toast sliding 12 pt in and fading, and fading out.
pub const ANIM_TOAST_IN: f32 = 0.16;
pub const ANIM_TOAST_OUT: f32 = 0.20;
pub const ANIM_TOAST_SLIDE: f32 = 12.0;
/// A determinate bar's fill easing to each new value.
pub const ANIM_PROGRESS: f32 = 0.12;
/// An indeterminate bar's pass, a spinner's turn and a live dot's period:
/// the three looping forms, run only while what they report runs.
pub const ANIM_SWEEP: f32 = 1.2;
pub const ANIM_SPIN: f32 = 0.9;
pub const ANIM_PULSE: f32 = 1.6;
/// A finished job's fill held at [`OK`], then faded.
pub const ANIM_DONE_HOLD: f32 = 0.6;
pub const ANIM_DONE_FADE: f32 = 0.2;
/// A preview's picture fading in over its skeleton ([`preview_slot`]).
pub const ANIM_PREVIEW: f32 = 0.12;

// ---- Space, chosen by the surface ----

/// Comfortable for chrome, panels and dialogs, Form for Tag data,
/// Compact for dense tables, trees and the other data lenses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Density {
    #[default]
    Comfortable,
    Form,
    Compact,
}

/// One density's spacing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub control_h: f32,
    pub row_h: f32,
    pub frame_padding: [f32; 2],
    pub item_spacing: [f32; 2],
    pub item_inner_spacing: [f32; 2],
    pub window_padding: [f32; 2],
    pub cell_padding: [f32; 2],
    pub indent_spacing: f32,
    /// The gap above a [`section`] or [`group_header`].
    pub section_gap: f32,
    /// Padding at each end of a control on a bar.
    pub bar_control_pad: f32,
    /// Padding at each end of a raised command in a form.
    pub raised_button_pad: f32,
}

impl Density {
    pub const fn space(self) -> Space {
        let (control_h, row_h) = match self {
            Density::Comfortable => (CONTROL_H, ROW_H),
            Density::Form => (24.0, 24.0),
            Density::Compact => (CONTROL_H_COMPACT, ROW_H_COMPACT),
        };
        Space {
            control_h,
            row_h,
            frame_padding: [GAP, (control_h - FONT_SIZE) * 0.5],
            item_spacing: [GAP, TIGHT],
            item_inner_spacing: [TIGHT; 2],
            window_padding: WINDOW_PADDING,
            cell_padding: [GAP, TIGHT],
            indent_spacing: GROUP_GAP,
            section_gap: GAP,
            bar_control_pad: GAP,
            raised_button_pad: GAP,
        }
    }
}

thread_local! {
    /// The density of what is being drawn ([`density`]).
    static DENSITY: Cell<Density> = const { Cell::new(Density::Comfortable) };
}

/// The density of what is being drawn.
pub fn current_density() -> Density {
    DENSITY.with(Cell::get)
}

/// The current density's spacing.
pub fn space() -> Space {
    current_density().space()
}

/// A control's height in the current density (26, 24 or 22).
pub fn control_h() -> f32 {
    space().control_h
}

/// A list or tree row's height in the current density (26, 24 or 22).
pub fn row_h() -> f32 {
    space().row_h
}

/// Restores the density and pops its style on drop ([`density`]).
pub struct DensityGuard {
    prev: Density,
}

impl Drop for DensityGuard {
    fn drop(&mut self) {
        pop_vars(6);
        DENSITY.with(|d| d.set(self.prev));
    }
}

/// Draw at `d` while the guard lives: pushes its frame padding, item
/// spacings, window padding (for windows begun inside), cell padding and
/// indent, and makes [`control_h`], [`row_h`] and the primitives follow it.
pub fn density(ui: &Ui, d: Density) -> DensityGuard {
    let _ = ui;
    use dear_imgui_rs::sys as s;
    let sp = d.space();
    push_padding(s::ImGuiStyleVar_FramePadding, sp.frame_padding);
    push_padding(s::ImGuiStyleVar_ItemSpacing, sp.item_spacing);
    push_padding(s::ImGuiStyleVar_ItemInnerSpacing, sp.item_inner_spacing);
    push_padding(s::ImGuiStyleVar_WindowPadding, sp.window_padding);
    push_padding(s::ImGuiStyleVar_CellPadding, sp.cell_padding);
    // SAFETY: on the UI thread's context; popped by the guard's drop.
    unsafe { s::igPushStyleVar_Float(s::ImGuiStyleVar_IndentSpacing, sp.indent_spacing) };
    DensityGuard { prev: DENSITY.with(|c| c.replace(d)) }
}
/// The room kept clear at a tab strip's ends (the level's tab rows).
pub const STRIP_EDGE: f32 = EDGE;

#[cfg(feature = "native")]
pub fn link_colour(tone: LinkTone) -> [f32; 4] {
    match tone {
        LinkTone::Idle => DIM,
        LinkTone::Notice => WARN,
        LinkTone::View => INFO,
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
pub const SCRIPT_FRAME: [f32; 4] = CARD;

/// The script editor's highlight on each use of the name at the cursor.
pub const SCRIPT_MARK: [f32; 4] = rgba(255, 255, 255, 0.08);

/// The band across the script's cursor line.
pub const SCRIPT_LINE: [f32; 4] = rgba(255, 255, 255, 0.035);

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
        Tone::Busy => ACTIVITY,
        Tone::Good => OK,
        Tone::Notice => link_colour(LinkTone::View),
        Tone::Bad => ERROR,
    }
}

/// A badge's height and its text's inset.
const BADGE_H: f32 = 18.0;
pub(crate) const BADGE_PAD: f32 = GAP;

/// A badge's text width in the caption font.
pub(crate) fn caption_width(ui: &Ui, text: &str) -> f32 {
    match CAPTION_FONT.with(Cell::get) {
        Some(font) => {
            let _font = ui.push_font(font);
            ui.calc_text_size(text)[0]
        }
        None => ui.calc_text_size(text)[0],
    }
}

/// `text` cut in the middle to `max` points as the caption font measures
/// it ([`fit_middle`] in [`caption_text`]'s font), so a chip measured with
/// [`caption_width`] keeps its words whole in that width.
pub(crate) fn caption_fit_middle(ui: &Ui, text: &str, max: f32) -> String {
    let _font = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
    fit_middle(ui, text, max)
}

/// Caption-font text on a draw list.
pub(crate) fn caption_text(ui: &Ui, dl: &Paint, at: [f32; 2], colour: [f32; 4], text: &str) {
    let _font = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
    dl.add_text(at, colour, text);
}

/// A document link, 18 pt high with its type glyph and caption.
pub fn chip(ui: &Ui, (shape, colour): (&str, [f32; 4]), text: &str, id: &str) -> bool {
    let glyph_width = ui.calc_text_size(shape)[0] + 4.0;
    let width = caption_width(ui, text) + 2.0 * BADGE_PAD + glyph_width;
    let (clicked, hovered, held) = press_box(ui, &format!("   {text}###{id}"), [width, BADGE_H]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_pill_face(&dl, [x, y], [x + width, y + BADGE_H], Face::Well, Press { selected: false, hovered, held });
    dl.add_text([x + BADGE_PAD, text_top(ui, y, BADGE_H)], ink(colour), shape);
    caption_text(ui, &dl, [x + BADGE_PAD + glyph_width, y + (BADGE_H - CAPTION_SIZE) * 0.5], ink(TEXT), text);
    if keyboard_focus(ui) {
        focus_ring_at_radius(ui, ACCENT, pill_r(default_focus_r(), BADGE_H));
    }
    clicked
}

/// A filter chip, 18 pt high: an optional type glyph and caption text on
/// the neutral well, the selected fill while `on`. Whether it was clicked.
pub fn filter_chip(ui: &Ui, glyph: Option<(&str, [f32; 4])>, text: &str, id: &str, on: bool) -> bool {
    let glyph_width = glyph.map_or(0.0, |(shape, _)| ui.calc_text_size(shape)[0] + 4.0);
    let width = caption_width(ui, text) + 2.0 * BADGE_PAD + glyph_width;
    let (clicked, hovered, held) = press_box(ui, &format!("{text}###{id}"), [width, BADGE_H]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_pill_face(&dl, [x, y], [x + width, y + BADGE_H], Face::Well, Press { selected: on, hovered, held });
    if let Some((shape, colour)) = glyph {
        dl.add_text([x + BADGE_PAD, text_top(ui, y, BADGE_H)], ink(colour), shape);
    }
    let text_ink = if on { TEXT } else { DIM };
    caption_text(ui, &dl, [x + BADGE_PAD + glyph_width, y + (BADGE_H - CAPTION_SIZE) * 0.5], ink(text_ink), text);
    if keyboard_focus(ui) {
        focus_ring_at_radius(ui, ACCENT, pill_r(default_focus_r(), BADGE_H));
    }
    clicked
}

/// The inset of a [`toggle_button`]'s glyph and label from its edges.
const TOGGLE_PAD: f32 = 8.0;

/// The width of a [`toggle_button`] with `glyph` (or none) and `text`.
pub fn toggle_button_width(ui: &Ui, glyph: Option<&str>, text: &str) -> f32 {
    let glyph_w = glyph.map_or(0.0, |g| {
        let _icon = icon_size(ui, ICON_BUTTON_SIZE - 2.0);
        ui.calc_text_size(g)[0] + TIGHT
    });
    2.0 * TOGGLE_PAD + glyph_w + ui.calc_text_size(text)[0]
}

/// A setting as a button whose label is inside it, `control_h` high: the
/// bordered well with the label dim at rest; while `on` the selected fill,
/// the label bright and the glyph in the accent, so the pressed state is
/// the label lit. One control, one word: no switch sits between two
/// labels. Whether it was clicked.
pub fn toggle_button(ui: &Ui, glyph: Option<&str>, text: &str, id: &str, on: bool) -> bool {
    let w = toggle_button_width(ui, glyph, text);
    let h = control_h();
    let (clicked, hovered, held) = press_box(ui, &format!("{text}###{id}"), [w, h]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + w, y + h], Face::Well, Press { selected: on, hovered, held });
    let mut tx = x + TOGGLE_PAD;
    if let Some(g) = glyph {
        let _icon = icon_size(ui, ICON_BUTTON_SIZE - 2.0);
        let colour = if on { ACCENT } else { eased_ink(DIM, TEXT, hovered, held) };
        dl.add_text([tx, text_top(ui, y, h)], ink(colour), g);
        tx += ui.calc_text_size(g)[0] + TIGHT;
    }
    let colour = if on { TEXT } else { eased_ink(DIM, TEXT, hovered, held) };
    dl.add_text([tx, text_top(ui, y, h)], ink(colour), text);
    nav_ring(ui);
    clicked
}

#[cfg(feature = "native")]
pub fn link_badge(ui: &Ui, tone: LinkTone, text: &str) {
    let ink = match tone {
        LinkTone::Idle | LinkTone::View => DIM,
        _ => TEXT,
    };
    badge(ui, ink, text);
}

/// A badge at the cursor: h 18, caption text inside a hairline outline
/// with no fill, so a passive fact (a type, a source) reads quieter than
/// the controls beside it and the same as the write chip's outline. It
/// takes its place in the layout as a dummy.
pub fn badge(ui: &Ui, colour: [f32; 4], text: &str) {
    let [x, line_top] = ui.cursor_screen_pos();
    // On a line of controls, centred on their text line rather than hung
    // from the line's top.
    let base = line_text_offset();
    let y = if base > 0.0 { line_top + (base + ui.text_line_height() * 0.5 - BADGE_H * 0.5).round().max(0.0) } else { line_top };
    let size = [caption_width(ui, text) + 2.0 * BADGE_PAD, BADGE_H];
    let dl = paint();
    badge_outline(&dl, [x, y], [x + size[0], y + size[1]]);
    caption_text(ui, &dl, [x + BADGE_PAD, y + (BADGE_H - CAPTION_SIZE) * 0.5], ink(colour), text);
    ui.dummy(size);
}

/// A [`badge`] drawn at screen point `at` on the window's draw list, with no
/// cursor movement: a status pill inside a row of the caller's own. The
/// pill's width.
pub(crate) fn pill_at(ui: &Ui, at: [f32; 2], colour: [f32; 4], text: &str) -> f32 {
    let w = caption_width(ui, text) + 2.0 * BADGE_PAD;
    let dl = paint();
    badge_outline(&dl, at, [at[0] + w, at[1] + BADGE_H]);
    caption_text(ui, &dl, [at[0] + BADGE_PAD, at[1] + (BADGE_H - CAPTION_SIZE) * 0.5], ink(colour), text);
    w
}

/// A badge's or pill's hairline outline from `a` to `b`.
fn badge_outline(dl: &Paint, a: [f32; 2], b: [f32; 2]) {
    dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], ink(RULE_STRONG)).rounding(pill_r(CONTROL_R, BADGE_H)).build();
}

/// The height of a badge or pill.
pub(crate) const fn pill_h() -> f32 {
    BADGE_H
}

/// Apply the theme to a style.
pub fn apply(style: &mut Style) {
    // A tooltip opens 0.4 s into a hover (docs/apps/studio/design-standards.md,
    // "Motion"). The wait is shared: moving on to a neighbour with a
    // tooltip shows its tip at once, as macOS does (`fade_floating`
    // swaps it in with no second fade).
    use dear_imgui_rs::TooltipHoveredFlags as Hover;
    // No window menu button: the "▼" on every docked panel's tab bar.
    style.set_window_menu_button_position(dear_imgui_rs::Direction::None);
    style.set_hover_delay_normal(TOOLTIP_DELAY);
    // A disabled control's tooltip shows too: it says why it is off
    // (`theme::off`); Dear ImGui hides every tooltip of a disabled item
    // otherwise.
    style.set_hover_flags_for_tooltip_mouse(Hover::DELAY_NORMAL | Hover::ALLOW_WHEN_DISABLED);

    // Shape and spacing (docs/apps/studio/frame-content.md). Native tips
    // use window rounding. The frame and modals push their own radii.
    // Panes take their hairlines from the frame. Controls keep a 1 pt border:
    // ImGui's own frames, popups and bordered child windows draw theirs
    // in `Border`; the button primitives paint their own.
    style.set_window_rounding(tooltip_r(0.0));
    style.set_child_rounding(control_r(CHILD_R));
    style.set_frame_rounding(control_r(FRAME_R));
    style.set_popup_rounding(container_r(POPUP_R));
    style.set_scrollbar_rounding(pill_r(SCROLLBAR_R, SCROLLBAR_W));
    style.set_grab_rounding(control_r(GRAB_R));
    style.set_tab_rounding(control_r(CONTROL_R));
    if shape() != Shape::Default {
        style.set_selectable_rounding(row_r());
    }
    style.set_window_border_size(0.0);
    style.set_child_border_size(1.0);
    style.set_frame_border_size(1.0);
    style.set_popup_border_size(1.0);
    style.set_tab_border_size(0.0);
    // A tab bar's 1 pt line under its tabs; the selected tab's accent bar
    // is 2 pt.
    style.set_tab_bar_border_size(1.0);
    style.set_tab_bar_overline_size(2.0);
    // The comfortable density; data surfaces push the compact one
    // (`density`). 13 pt text in a 26 pt control (CONTROL_H).
    let sp = Density::Comfortable.space();
    style.set_window_padding(WINDOW_PADDING);
    style.set_frame_padding(sp.frame_padding);
    style.set_item_spacing(sp.item_spacing);
    style.set_item_inner_spacing(sp.item_inner_spacing);
    style.set_indent_spacing(sp.indent_spacing);
    style.set_cell_padding(sp.cell_padding);
    style.set_scrollbar_size(SCROLLBAR_W);
    style.set_grab_min_size(24.0);
    style.set_window_title_align([0.0, 0.5]);
    style.set_separator_text_border_size(1.0);
    style.set_separator_text_align([0.0, 0.5]);
    style.set_separator_text_padding([0.0, GAP]);
    style.set_disabled_alpha(DISABLED_ALPHA);
    style.set_docking_separator_size(1.0);

    for (c, v) in style_colours() {
        style.set_color(c, v);
    }
}

/// Every style colour `apply` sets. Opaque (pre-mixed over the surface it
/// lands on) but the clear ones and the modal dim: the renderer blends in
/// linear light.
fn style_colours() -> Vec<(StyleColor, [f32; 4])> {
    let clear = rgba(0, 0, 0, 0.0);
    use StyleColor as C;
    vec![
        (C::Text, TEXT),
        (C::TextDisabled, FAINT),
        (C::WindowBg, CANVAS),
        (C::ChildBg, clear),
        (C::PopupBg, POPUP),
        (C::Border, RULE_STRONG),
        (C::BorderShadow, clear),
        (C::FrameBg, RAISED),
        (C::FrameBgHovered, RAISED_HOVER),
        (C::FrameBgActive, RAISED_HOVER),
        (C::TitleBg, CHROME),
        (C::TitleBgActive, CHROME),
        (C::TitleBgCollapsed, CHROME),
        (C::MenuBarBg, CHROME),
        (C::ScrollbarBg, clear),
        (C::ScrollbarGrab, RULE_STRONG),
        (C::ScrollbarGrabHovered, CONTROL_BORDER_HOVER),
        (C::ScrollbarGrabActive, FAINT),
        // White on a violet box (a native checkbox on).
        (C::CheckMark, rgb(255, 255, 255)),
        // A native slider's value stays readable where it crosses the thumb.
        (C::SliderGrab, DIM),
        (C::SliderGrabActive, TEXT),
        (C::Button, RAISED),
        (C::ButtonHovered, RAISED_HOVER),
        (C::ButtonActive, RAISED_PRESS),
        (C::Header, SELECT),
        (C::HeaderHovered, HOVER),
        (C::HeaderActive, PRESS),
        (C::Separator, RULE),
        (C::SeparatorHovered, CONTROL_BORDER_HOVER),
        (C::SeparatorActive, ACCENT),
        (C::ResizeGrip, clear),
        (C::ResizeGripHovered, CONTROL_BORDER_HOVER),
        (C::ResizeGripActive, ACCENT),
        // Underline tabs: no face, the surface's hover under the pointer and
        // a 2 pt accent bar on the selected one.
        (C::Tab, clear),
        (C::TabHovered, Surface::Chrome.hover()),
        (C::TabSelected, clear),
        (C::TabSelectedOverline, ACCENT),
        (C::TabDimmed, clear),
        (C::TabDimmedSelected, clear),
        (C::TabDimmedSelectedOverline, clear),
        (C::DockingPreview, SELECT_HOVER),
        (C::DockingEmptyBg, BG),
        (C::TableHeaderBg, CHROME),
        (C::TableBorderStrong, RULE),
        (C::TableBorderLight, LINE_SOFT),
        (C::TableRowBg, clear),
        (C::TableRowBgAlt, Surface::Canvas.stripe()),
        (C::TextSelectedBg, SELECT_HOVER),
        (C::NavCursor, ACCENT),
        (C::ModalWindowDimBg, MODAL_DIM),
    ]
}

/// `colour` at `alpha` of its own opacity (the spinner's trailing dots).
pub fn faded(colour: [f32; 4], alpha: f32) -> [f32; 4] {
    let [r, g, b, a] = colour;
    [r, g, b, a * alpha.clamp(0.0, 1.0)]
}

/// A read-only scope (docs/apps/studio/design-standards.md, "Control
/// states"): the widgets drawn while it lives take no input and look it.
/// Tag data keeps the lined well and its value ink. Elsewhere the text
/// reads [`FAINT`] without a frame. Both use the not-allowed cursor and
/// lose the scrub handle and choice chevron ([`read_only_now`]).
pub struct ReadOnly<'ui> {
    on: Option<(&'ui Ui, [f32; 2])>,
    _off: Option<dear_imgui_rs::DisabledToken<'ui>>,
}

impl ReadOnly<'_> {
    /// Leave the scope now.
    pub fn end(self) {}
}

impl Drop for ReadOnly<'_> {
    fn drop(&mut self) {
        let Some((ui, start)) = self.on else { return };
        pop_colours(3);
        pop_vars(2);
        READ_ONLY.with(|d| d.set(d.get().saturating_sub(1)));
        // The not-allowed cursor over what the scope drew.
        let end = ui.item_rect_max();
        let lo = [start[0].min(ui.item_rect_min()[0]), start[1]];
        if ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, end) {
            ui.set_mouse_cursor(Some(MouseCursor::NotAllowed));
        }
    }
}

thread_local! {
    /// How many [`ReadOnly`] scopes are open.
    static READ_ONLY: Cell<u32> = const { Cell::new(0) };
}

/// Whether a [`ReadOnly`] scope is open: a control drawn now draws its
/// read-only look.
pub fn read_only_now() -> bool {
    READ_ONLY.with(Cell::get) > 0
}

thread_local! {
    /// How many [`quiet_fields`] scopes are open.
    static QUIET: Cell<u32> = const { Cell::new(0) };
}

/// Restores the frames on drop ([`quiet_fields`]).
pub struct QuietFields;

impl Drop for QuietFields {
    fn drop(&mut self) {
        pop_vars(1);
        QUIET.with(|q| q.set(q.get().saturating_sub(1)));
    }
}

/// Give values in kind editors the same square, lined face as native inputs.
pub fn quiet_fields(ui: &Ui) -> QuietFields {
    let _ = ui;
    // SAFETY: pushed on the UI thread, popped by the guard in the same frame.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Float(dear_imgui_rs::sys::ImGuiStyleVar_FrameBorderSize, 1.0) };
    QUIET.with(|q| q.set(q.get() + 1));
    QuietFields
}

/// The face a field button draws: [`Face::Field`] in a [`quiet_fields`]
/// scope, else [`Face::Raised`].
fn field_face() -> Face {
    if QUIET.with(Cell::get) > 0 { Face::Field } else { Face::Raised }
}

thread_local! {
    static ROW_SELECTED: Cell<bool> = const { Cell::new(false) };
}

/// A list can draw nested field rows. Restore the parent selection on exit.
pub(crate) fn field_row(selected: bool) -> impl Drop {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ROW_SELECTED.set(self.0);
        }
    }
    Restore(ROW_SELECTED.replace(selected))
}

pub(crate) fn unset_ink() -> [f32; 4] {
    if current_density() == Density::Form { DIM } else { FAINT }
}

/// Native inputs and painted choices share the same face and 1 pt line.
pub(crate) fn form_well(hot: bool) -> ([f32; 4], [f32; 4]) {
    let strong = hot || ROW_SELECTED.get();
    (PANE, if strong { LINE_HOVER } else { LINE })
}

/// Whether the input in this ID scope owns the current edit.
pub(crate) fn editing_input(ui: &Ui, id: &str) -> bool {
    // SAFETY: reads the active widget in this UI thread's current frame.
    let active = unsafe { dear_imgui_rs::sys::igGetActiveID() };
    active == ui.get_id(id).raw()
}

/// Scope the well to the input, leaving its popup and nearby commands alone.
pub(crate) fn field_input<T>(ui: &Ui, id: &str, draw: impl FnOnce() -> T) -> T {
    if current_density() != Density::Form {
        return draw();
    }
    let [x, y] = ui.cursor_screen_pos();
    let end = [x + ui.calc_item_width(), y + control_h()];
    let editing = editing_input(ui, id);
    let hot = editing || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, y], end));
    let (fill, line) = form_well(hot);
    // The raw stacks, not tokens: a combo begun in `draw` returns with its
    // list still open, and a token may not be dropped in another window's
    // scope. The box is drawn by the time `draw` is back, so these come off
    // at once, inside the list if it is open.
    push_frame(dear_imgui_rs::sys::ImGuiStyleVar_FrameRounding, control_r(FORM_R));
    push_frame(dear_imgui_rs::sys::ImGuiStyleVar_FrameBorderSize, 1.0);
    push_colour(StyleColor::Border, line);
    push_colour(StyleColor::BorderShadow, FLAT_BUTTON);
    push_colour(StyleColor::FrameBg, fill);
    push_colour(StyleColor::FrameBgHovered, fill);
    push_colour(StyleColor::FrameBgActive, fill);
    let out = draw();
    pop_vars(2);
    pop_colours(5);
    out
}

// ---- Off: a control that cannot be used now, and why ----

thread_local! {
    /// The reasons of the [`Off`] scopes open, innermost last.
    static OFF_WHY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// A reason a shared control inside an [`Off`] scope asked to show:
    /// shown once the scope has ended, so the tooltip is not greyed too.
    static OFF_TIP: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// A control or a block of them that cannot be used now, and why
/// (docs/apps/studio/design-standards.md, "Control states"). Greyed and
/// unclickable while `why` is `Some`; the reason is the tooltip of what the
/// scope drew, hovered even while disabled: of each shared control
/// ([`press_box`]), of the last item, and of the block's rows. With `None`
/// it does nothing. Every disabled control in the window goes through
/// here, so a disabled control always says why
/// (`theme::off_tests::every_disabled_site_says_why`).
pub fn off<'ui>(ui: &'ui Ui, why: Option<&str>) -> Off<'ui> {
    let Some(why) = why else {
        return Off { ui, token: None, why: None, start: [0.0; 2] };
    };
    OFF_WHY.with(|w| w.borrow_mut().push(why.to_owned()));
    let start = ui.cursor_screen_pos();
    Off { ui, token: Some(ui.begin_disabled_with_cond(true)), why: Some(why.to_owned()), start }
}

/// [`off`] for a condition with one reason: off with `why` while `cond`.
pub fn off_if<'ui>(ui: &'ui Ui, cond: bool, why: &str) -> Off<'ui> {
    off(ui, cond.then_some(why))
}

/// An open [`off`] scope: ends the disabled block and shows its reason on
/// drop (or [`Off::end`]).
pub struct Off<'ui> {
    ui: &'ui Ui,
    token: Option<dear_imgui_rs::DisabledToken<'ui>>,
    why: Option<String>,
    /// Where the scope began drawing, for the block's hover rect.
    start: [f32; 2],
}

impl Off<'_> {
    /// End the scope here (the same as dropping it).
    pub fn end(self) {}
}

impl Drop for Off<'_> {
    fn drop(&mut self) {
        let Some(why) = self.why.take() else { return };
        OFF_WHY.with(|w| w.borrow_mut().pop());
        // The block ends first: a tooltip begun inside it would be greyed.
        drop(self.token.take());
        let ui = self.ui;
        let asked = OFF_TIP.with(|t| t.borrow_mut().take());
        if let Some(asked) = asked {
            ui.tooltip_text(asked);
            return;
        }
        if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED | ItemHoveredFlags::FOR_TOOLTIP) {
            ui.tooltip_text(&why);
            return;
        }
        // A block of rows: the rect from where it began to its last item,
        // the window's width wide once it runs past one line. One item,
        // however tall (a menu row with its explainer), is its own rect:
        // widened, a row in a menu's first column would answer for the
        // columns beside it.
        let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
        let lo = [self.start[0].min(min[0]), self.start[1].min(min[1])];
        let mut hi = max;
        let rows = min[1] > self.start[1] + 0.5;
        if rows && max[1] > self.start[1] + ui.frame_height_with_spacing() {
            hi[0] = hi[0].max(ui.window_pos()[0] + ui.window_size()[0]);
        }
        if ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, hi) {
            ui.tooltip_text(&why);
        }
    }
}

/// Inside an [`off`] scope, the reason the last item shows when it is
/// hovered: [`press_box`] asks for it, the scope shows it as it ends.
fn off_tip(ui: &Ui) {
    let Some(why) = OFF_WHY.with(|w| w.borrow().last().cloned()) else { return };
    if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED | ItemHoveredFlags::FOR_TOOLTIP) {
        OFF_TIP.with(|t| *t.borrow_mut() = Some(why));
    }
}

/// One row of a menu (docs/apps/studio/design-standards.md, "Menus"): the
/// shared look of every menu item, a context menu's, a ⋯ menu's and the
/// shell's alike. An icon slot, the title, the key chord right-aligned and
/// dim, a check, a submenu chevron, the danger ink for a destructive
/// command, and the off state with its reason as the tooltip
/// ([`off`]). Built with [`MenuEntry::new`], drawn with [`MenuEntry::show`].
#[derive(Clone, Copy, Default)]
pub struct MenuEntry<'a> {
    /// The title, with a `##id` after it when two rows share one.
    pub label: &'a str,
    pub icon: &'a str,
    /// The chord as the shortcut table writes it (`app::shortcuts::text`),
    /// "" for none; drawn in the Mac's key glyphs.
    pub key: &'a str,
    pub why: Option<&'a str>,
    pub checked: bool,
    pub danger: bool,
}

impl<'a> MenuEntry<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, ..Self::default() }
    }

    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = icon;
        self
    }

    pub fn key(mut self, key: &'a str) -> Self {
        self.key = key;
        self
    }

    pub fn why(mut self, why: Option<&'a str>) -> Self {
        self.why = why;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// The title it shows and its icon: a label written `"{icon} Title"`
    /// gives its glyph to the icon slot.
    fn parts(&self) -> (&'a str, &'a str) {
        let title = self.label.split("##").next().unwrap_or(self.label);
        let mut chars = title.chars();
        match chars.next() {
            Some(c) if (0xe000..=0xf8ff).contains(&u32::from(c)) && self.icon.is_empty() => {
                let glyph = &title[..c.len_utf8()];
                (title[c.len_utf8()..].trim_start(), glyph)
            }
            _ => (title, self.icon),
        }
    }

    /// The row at the cursor, as wide as the menu: whether it was picked
    /// (never while off). A pick closes the menu.
    pub fn show(&self, ui: &Ui) -> bool {
        let (title, glyph) = self.parts();
        let natural = 2.0 * MENU_PAD_X
            + MENU_ICON_COL
            + ui.calc_text_size(title)[0]
            + menu_row_trail(ui, self.key, self.checked, false);
        let width = natural.max(ui.content_region_avail()[0]).max(MENU_MIN_ROW_W).ceil();
        let look = MenuRowLook {
            icon: glyph,
            title,
            explain: "",
            shortcut: self.key,
            current: false,
            checked: self.checked,
            colour: None,
            switch: None,
            value: "",
            danger: self.danger,
            submenu: false,
        };
        let id = format!("{}###menu-{}", title, self.label);
        let clicked = {
            let _off = off(ui, self.why);
            menu_row(ui, &id, width, &look).0
        };
        let picked = clicked && self.why.is_none();
        if picked {
            ui.close_current_popup();
        }
        picked
    }
}

/// A menu item that may be off ([`MenuEntry`]): `shortcut` the chord as
/// the shortcut table writes it, `selected` its check, `why` the reason it
/// is off. Whether it was picked. Every menu item goes through here or
/// [`MenuEntry`] (`every_disabled_site_says_why`).
pub fn menu_item(ui: &Ui, label: impl AsRef<str>, shortcut: Option<&str>, selected: bool, why: Option<&str>) -> bool {
    MenuEntry::new(label.as_ref()).key(shortcut.unwrap_or("")).checked(selected).why(why).show(ui)
}

/// A chord as the menus draw it: the Mac's key glyphs (`⌃⌥⇧⌘`, `⌫`, `⎋`,
/// `⏎`) for `Cmd+Shift+Z` and the like on macOS, the words elsewhere.
pub fn key_glyphs(chord: &str) -> String {
    if !cfg!(target_os = "macos") || chord.is_empty() {
        return chord.to_owned();
    }
    // `Chord::label` writes the modifiers Ctrl, Alt, Shift, Cmd: the
    // Mac's glyph order, ⌃⌥⇧⌘.
    let (mut keys, mut key) = (String::new(), chord);
    for (word, glyph) in [("Ctrl+", "\u{2303}"), ("Alt+", "\u{2325}"), ("Shift+", "\u{21e7}"), ("Cmd+", "\u{2318}")] {
        if let Some(rest) = key.strip_prefix(word) {
            key = rest;
            keys.push_str(glyph);
        }
    }
    keys.push_str(match key {
        "Del" | "Delete" | "Backspace" => "\u{232b}",
        "Esc" | "Escape" => "\u{238b}",
        "Enter" | "Return" => "\u{23ce}",
        "Tab" => "\u{21e5}",
        k => k,
    });
    keys
}

/// The reason of the innermost open [`off`] scope, if any.
pub fn off_now() -> Option<String> {
    OFF_WHY.with(|w| w.borrow().last().cloned())
}

/// Open a [`ReadOnly`] scope when `on`.
pub fn read_only(ui: &Ui, on: bool) -> ReadOnly<'_> {
    if !on {
        return ReadOnly { on: None, _off: None };
    }
    // SAFETY: pushed on the UI thread, popped by the guard in the same frame.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Float(dear_imgui_rs::sys::ImGuiStyleVar_DisabledAlpha, 1.0) };
    // SAFETY: as above.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Float(dear_imgui_rs::sys::ImGuiStyleVar_FrameBorderSize, 0.0) };
    push_colour(StyleColor::Text, if current_density() == Density::Form { TEXT } else { FAINT });
    push_colour(StyleColor::FrameBg, rgba(0, 0, 0, 0.0));
    push_colour(StyleColor::FrameBgHovered, rgba(0, 0, 0, 0.0));
    READ_ONLY.with(|d| d.set(d.get() + 1));
    ReadOnly { on: Some((ui, ui.cursor_screen_pos())), _off: Some(ui.begin_disabled_with_cond(true)) }
}

/// The section gap of the current density (`Space::section_gap`) above
/// the next item, unless it is the first in its window.
pub(crate) fn section_gap(ui: &Ui) {
    let spacing = ui.clone_style().item_spacing()[1];
    // The content origin already includes the title bar and the actual
    // inset of this window. GetCursorPos also includes the scroll offset.
    if ui.cursor_pos()[1] <= ui.cursor_start_pos()[1] + ui.scroll_y() + spacing {
        return;
    }
    gap_after_item(ui, space().section_gap);
}

/// Complete the gap after an item. A flush row may already have popped
/// its zero spacing. Count only the space the cursor actually advanced
/// past the item, and suppress the spacing Dummy would add.
pub(crate) fn gap_after_item(ui: &Ui, gap: f32) {
    let [x, y] = ui.clone_style().item_spacing();
    let used = (ui.cursor_screen_pos()[1] - ui.item_rect_max()[1]).clamp(0.0, y.max(0.0));
    if gap > used {
        let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([x, 0.0]));
        ui.dummy([0.0, gap - used]);
    }
}

/// Bold text on its own line, with no gap above: a sub-heading inside a
/// list or form (the variant, playlist, HUD and texture tools).
pub fn bold_text(ui: &Ui, fonts: &Fonts, text: &str) {
    let _bold = ui.push_font(fonts.bold);
    ui.text(text);
}

/// A heading shared by inspectors and library sections, the section gap
/// above it.
pub fn section(ui: &Ui, label: impl AsRef<str>) {
    section_gap(ui);
    let _bold = BOLD_FONT.with(|font| font.get()).map(|font| ui.push_font(font));
    ui.text(label.as_ref());
}

/// An empty state with a title and the caller's controls under it,
/// centred in the room left ([`empty_state`]'s look, no card fill).
pub fn empty_card(ui: &Ui, fonts: &Fonts, title: &str, contents: impl FnOnce()) {
    let _ = fonts;
    empty_block(ui, "", title, "", None, Some(ui.content_region_avail()[1]), Some(Box::new(contents)));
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

/// [`panel_body`] with additional child flags.
pub fn panel_body_with(ui: &Ui, id: &str, flags: ChildFlags, body: impl FnOnce()) {
    let height = panel_height(ui, 0.0);
    inset_pane_with(ui, id, [0.0, height], WindowFlags::empty(), flags, Inset::Body, body);
}

/// A short list fits its contents, up to the caller's next-window size constraints.
pub fn content_height_pane(ui: &Ui, id: &str, body: impl FnOnce()) {
    ui.child_window(id).child_flags(ChildFlags::AUTO_RESIZE_Y).build(ui, body);
}

/// [`panel_body`] that leaves `reserve` points of the panel under it (a
/// chat's input box), never less than four lines for the body itself.
pub fn panel_body_above(ui: &Ui, id: &str, reserve: f32, body: impl FnOnce()) {
    let size = [0.0, panel_height(ui, reserve)];
    inset_pane_with(ui, id, size, WindowFlags::empty(), ChildFlags::NONE, Inset::BodyAbove, body);
}

/// A pane of a fixed `size` at screen position `at`, laid out by the
/// caller (the Films page's grid and inspector), with window `flags` and
/// child `child_flags`.
pub fn placed_pane(
    ui: &Ui,
    id: &str,
    at: [f32; 2],
    size: [f32; 2],
    flags: WindowFlags,
    child_flags: ChildFlags,
    body: impl FnOnce(),
) {
    ui.set_cursor_screen_pos(at);
    ui.child_window(id).size(size).flags(flags).child_flags(child_flags).build(ui, body);
}

/// A pane that scrolls on its own beside others in one panel (the
/// Console's job list, its log and its shell): `width` wide (0 takes what
/// is left), the height left in the panel, never less than four lines,
/// with window `flags`.
pub fn panel_pane(ui: &Ui, id: &str, width: f32, flags: WindowFlags, body: impl FnOnce()) {
    let height = panel_height(ui, 0.0);
    inset_pane_with(ui, id, [width, height], flags, ChildFlags::NONE, Inset::Pane, body);
}

fn panel_height(ui: &Ui, reserve: f32) -> f32 {
    let four_lines = ui.text_line_height_with_spacing() * 4.0;
    (ui.content_region_avail()[1] - reserve).max(four_lines + 2.0 * space().window_padding[1])
}

/// A region of its own beside a panel's body: a canvas, a column, a rail
/// or a list that scrolls alone. `size` (0 takes the rest of the row or
/// column), window `flags` and child `child_flags`; the padding and
/// background the caller pushed hold, so a flush canvas stays flush.
/// `_why` says what needs the region, for the reader. Under `ui/` and
/// `fields/` a child window comes from here or the panel helpers above
/// (`child_windows_come_from_the_panel_helpers`).
pub fn scroll_region(
    ui: &Ui,
    id: &str,
    size: [f32; 2],
    flags: WindowFlags,
    child_flags: ChildFlags,
    _why: &str,
    body: impl FnOnce(),
) {
    ui.child_window(id).size(size).flags(flags).child_flags(child_flags).build(ui, body);
}

/// A child that takes `flags` and no size of its own (a popover that fits
/// what it holds).
pub fn flagged_pane(ui: &Ui, id: &str, flags: ChildFlags, body: impl FnOnce()) {
    ui.child_window(id).child_flags(flags).build(ui, body);
}

/// Keep the horizontal scrollbar with the script source, below its tools.
pub fn code_pane(ui: &Ui, id: &str, height: f32, body: impl FnOnce()) {
    ui.child_window(id)
        .size([0.0, height])
        .flags(WindowFlags::HORIZONTAL_SCROLLBAR)
        .build(ui, body);
}

/// A pane of a fixed `size` that scrolls on its own, in a popup that sizes
/// itself (the Cmd+K bar's results, preview and argument form).
pub fn fixed_pane(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    ui.child_window(id).size(size).build(ui, body);
}

/// A control column owns one inset. Nested lists and canvases
/// use fixed_pane so the edges line up without a second inset.
pub fn inset_pane(ui: &Ui, id: &str, size: [f32; 2], body: impl FnOnce()) {
    inset_pane_with(ui, id, size, WindowFlags::empty(), ChildFlags::NONE, Inset::Pane, body);
}

enum Inset {
    Pane,
    Body,
    BodyAbove,
}

fn inset_pane_with(
    ui: &Ui,
    id: &str,
    size: [f32; 2],
    flags: WindowFlags,
    child_flags: ChildFlags,
    inset: Inset,
    body: impl FnOnce(),
) {
    // A strip can have zero padding. Borderless children also drop the
    // inherited padding unless they explicitly request it.
    let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding(space().window_padding));
    ui.child_window(id)
        .size(size)
        .flags(flags)
        .child_flags(child_flags | ChildFlags::ALWAYS_USE_WINDOW_PADDING)
        .build(ui, || {
            let (front, radius) = match inset {
                Inset::Pane => (false, pane_r()),
                Inset::Body => (true, control_r(CHILD_R)),
                Inset::BodyAbove => (false, control_r(CHILD_R)),
            };
            let _face = panel_face_with_radius(ui, front, radius);
            body();
        });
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
    ui.child_window(id).size([width, height]).build(ui, || {
        let _face = panel_face(ui, false);
        body();
    });
}

/// The current window's draw list, drawn on through raw calls. The
/// primitives draw through this, never a second `DrawListMut`: a caller
/// may hold the window's wrapper while it draws a control, and the crate
/// panics on a second wrapper of one list.
pub(crate) struct Paint(*mut dear_imgui_rs::sys::ImDrawList);

/// Keep the bevel inside the panel. Round the two strokes through the
/// corners and change colour on the diagonals. At zero keep the original
/// whole-pixel strips, including the dark return over the light edge.
fn panel_edge(dl: &Paint, [x, y]: [f32; 2], [r, b]: [f32; 2], radius: f32) {
    let (light, dark) = (LINE_STRONG, CHROME);
    let radius = radius.min((r - x).min(b - y) * 0.5);
    if radius > 1.0 {
        use dear_imgui_rs::sys;
        use std::f32::consts::FRAC_PI_4;

        let (l, t, right, bottom) = (x + radius, y + radius, r - radius, b - radius);
        let stroke = |colour, arcs: [([f32; 2], f32, f32); 3]| {
            // SAFETY: build and finish each path on the live list, as in Paint::add_arc.
            unsafe {
                sys::ImDrawList_PathClear(dl.0);
                for (centre, from, to) in arcs {
                    sys::ImDrawList_PathArcTo(dl.0, v2(centre), radius - 0.5, from * FRAC_PI_4, to * FRAC_PI_4, 0);
                }
                sys::ImDrawList_PathStroke(dl.0, u32_colour(colour), PANE_GAP, 0);
            }
        };
        stroke(light, [([l, bottom], 3.0, 4.0), ([l, t], 4.0, 6.0), ([right, t], 6.0, 7.0)]);
        stroke(dark, [([right, t], -1.0, 0.0), ([right, bottom], 0.0, 2.0), ([l, bottom], 2.0, 3.0)]);
        return;
    }
    dl.add_rect([x, y], [r, y + PANE_GAP], light).filled(true).build();
    dl.add_rect([x, y + PANE_GAP], [x + PANE_GAP, b], light).filled(true).build();
    dl.add_rect([x, b - PANE_GAP], [r, b], dark).filled(true).build();
    dl.add_rect([r - PANE_GAP, y], [r, b], dark).filled(true).build();
}

/// A panel drawn directly into a page, such as a pinned preview.
pub(crate) fn panel_rect(at: [f32; 2], size: [f32; 2], front: bool) {
    let dl = paint();
    let end = [at[0] + size[0], at[1] + size[1]];
    let radius = pane_r();
    dl.add_rect(at, end, if front { FRONT_PANE } else { PANE }).rounding(radius).filled(true).build();
    panel_edge(&dl, at, end, radius);
}

/// Native tips read WindowRounding at Begin, after the pane has taken its own radius.
#[must_use]
pub(crate) struct PanelFace<'ui> {
    _tips: Option<dear_imgui_rs::StyleStackToken<'ui>>,
    _surface: SurfaceGuard,
}

fn tip_rounding(ui: &Ui) -> Option<dear_imgui_rs::StyleStackToken<'_>> {
    (shape() == Shape::Square).then(|| ui.push_style_var(dear_imgui_rs::StyleVar::WindowRounding(TOOLTIP_R)))
}

/// First thing inside a pane. Use its own draw list so a popup or an
/// overlapping window covers the frame as well as the contents.
pub(crate) fn panel_face(ui: &Ui, front: bool) -> PanelFace<'_> {
    panel_face_with_radius(ui, front, pane_r())
}

fn panel_face_with_radius(ui: &Ui, front: bool, radius: f32) -> PanelFace<'_> {
    use dear_imgui_rs::sys;
    let front = front || ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS);
    let [x, y] = ui.window_pos();
    let [w, h] = ui.window_size();
    let dl = paint();
    // SAFETY: the current window lives through this Begin/End pair. Its
    // outer clip respects the parent, its inner bounds spare scrollbars.
    unsafe {
        let window = sys::igGetCurrentWindow();
        let clip = (*window).OuterRectClipped;
        let end = (*window).InnerRect.Max;
        sys::ImDrawList_PushClipRect(dl.0, clip.Min, clip.Max, false);
        dl.add_rect([x, y], [end.x, end.y], if front { FRONT_PANE } else { PANE }).rounding(radius).filled(true).build();
        panel_edge(&dl, [x, y], [x + w, y + h], radius);
        sys::ImDrawList_PopClipRect(dl.0);
    }
    PanelFace {
        _tips: tip_rounding(ui),
        _surface: surface(ui, if front { Surface::Overlay } else { Surface::Sidebar }),
    }
}

pub(crate) fn chrome_rule(ui: &Ui) {
    let [x, y] = ui.window_pos();
    let [w, h] = ui.window_size();
    paint().add_rect([x, y + h - PANE_GAP], [x + w, y + h], LINE_STRONG).filled(true).build();
}

/// The current window's [`Paint`]. Take it after any popup or child the
/// helper begins, or before (a combo), so it is the window drawn in.
pub(crate) fn paint() -> Paint {
    // SAFETY: the current window's draw list on the UI thread's context,
    // valid for the frame.
    Paint(unsafe { dear_imgui_rs::sys::igGetWindowDrawList() })
}

fn v2(p: [f32; 2]) -> dear_imgui_rs::sys::ImVec2_c {
    dear_imgui_rs::sys::ImVec2_c { x: p[0], y: p[1] }
}

fn u32_colour(c: [f32; 4]) -> u32 {
    // SAFETY: a pure colour conversion.
    unsafe { dear_imgui_rs::sys::igColorConvertFloat4ToU32(dear_imgui_rs::sys::ImVec4_c { x: c[0], y: c[1], z: c[2], w: c[3] }) }
}

/// A rectangle being built on a [`Paint`] (the shape of the crate's
/// builder: `rounding`, `filled`, `build`).
pub(crate) struct PaintRect<'a> {
    on: &'a Paint,
    a: [f32; 2],
    b: [f32; 2],
    colour: [f32; 4],
    rounding: f32,
    filled: bool,
    thickness: f32,
}

impl PaintRect<'_> {
    pub(crate) fn rounding(mut self, r: f32) -> Self {
        self.rounding = r;
        self
    }
    pub(crate) fn filled(mut self, f: bool) -> Self {
        self.filled = f;
        self
    }
    pub(crate) fn thickness(mut self, t: f32) -> Self {
        self.thickness = t;
        self
    }
    pub(crate) fn build(self) {
        let col = u32_colour(self.colour);
        // SAFETY: draws on the frame's live draw list.
        unsafe {
            if self.filled {
                dear_imgui_rs::sys::ImDrawList_AddRectFilled(self.on.0, v2(self.a), v2(self.b), col, self.rounding, 0);
            } else {
                dear_imgui_rs::sys::ImDrawList_AddRect(self.on.0, v2(self.a), v2(self.b), col, self.rounding, self.thickness, 0);
            }
        }
    }
}

/// A line or polyline being built on a [`Paint`].
pub(crate) struct PaintLine<'a> {
    on: &'a Paint,
    points: Vec<[f32; 2]>,
    colour: [f32; 4],
    thickness: f32,
}

impl PaintLine<'_> {
    pub(crate) fn thickness(mut self, t: f32) -> Self {
        self.thickness = t;
        self
    }
    pub(crate) fn build(self) {
        let pts: Vec<_> = self.points.iter().map(|&p| v2(p)).collect();
        // SAFETY: draws on the frame's live draw list; `pts` outlives the call.
        unsafe {
            dear_imgui_rs::sys::ImDrawList_AddPolyline(self.on.0, pts.as_ptr(), pts.len() as i32, u32_colour(self.colour), self.thickness, 0);
        }
    }
}

/// A filled circle being built on a [`Paint`].
pub(crate) struct PaintCircle<'a> {
    on: &'a Paint,
    centre: [f32; 2],
    radius: f32,
    colour: [f32; 4],
    filled: bool,
    thickness: f32,
}

impl PaintCircle<'_> {
    pub(crate) fn filled(mut self, filled: bool) -> Self {
        self.filled = filled;
        self
    }
    /// An outline's width (with `filled(false)`).
    pub(crate) fn thickness(mut self, t: f32) -> Self {
        self.thickness = t;
        self
    }
    pub(crate) fn build(self) {
        let centre = v2(self.centre);
        let col = u32_colour(self.colour);
        // SAFETY: draws on the frame's live draw list.
        unsafe {
            if self.filled {
                dear_imgui_rs::sys::ImDrawList_AddCircleFilled(self.on.0, centre, self.radius, col, 0);
            } else {
                dear_imgui_rs::sys::ImDrawList_AddCircle(self.on.0, centre, self.radius, col, 0, self.thickness, 0);
            }
        }
    }
}

impl Paint {
    pub(crate) fn add_rect(&self, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) -> PaintRect<'_> {
        PaintRect { on: self, a, b, colour, rounding: 0.0, filled: false, thickness: 1.0 }
    }
    pub(crate) fn add_line(&self, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) -> PaintLine<'_> {
        PaintLine { on: self, points: vec![a, b], colour, thickness: 1.0 }
    }
    pub(crate) fn add_polyline(&self, points: Vec<[f32; 2]>, colour: [f32; 4]) -> PaintLine<'_> {
        PaintLine { on: self, points, colour, thickness: 1.0 }
    }
    pub(crate) fn add_circle(&self, centre: [f32; 2], radius: f32, colour: [f32; 4]) -> PaintCircle<'_> {
        PaintCircle { on: self, centre, radius, colour, filled: true, thickness: 1.0 }
    }
    /// Text in the current font at its current size.
    pub(crate) fn add_text(&self, at: [f32; 2], colour: [f32; 4], text: impl AsRef<str>) {
        let text = text.as_ref();
        let begin = text.as_ptr().cast::<std::os::raw::c_char>();
        // SAFETY: draws on the frame's live draw list; the text is read
        // between its begin and end pointers only, during the call.
        unsafe {
            dear_imgui_rs::sys::ImDrawList_AddText_Vec2(self.0, v2(at), u32_colour(colour), begin, begin.add(text.len()));
        }
    }
    /// A rectangle filled from `left` at its left edge to `right` at its
    /// right (a progress bar's fill).
    pub(crate) fn add_rect_across(&self, a: [f32; 2], b: [f32; 2], left: [f32; 4], right: [f32; 4]) {
        let (l, r) = (u32_colour(left), u32_colour(right));
        // SAFETY: draws on the frame's live draw list.
        unsafe { dear_imgui_rs::sys::ImDrawList_AddRectFilledMultiColor(self.0, v2(a), v2(b), l, r, r, l) };
    }
    /// A rectangle filled from `top` at its top edge to `bottom` at its
    /// foot (a card's wash).
    pub(crate) fn add_rect_down(&self, a: [f32; 2], b: [f32; 2], top: [f32; 4], bottom: [f32; 4]) {
        let (t, f) = (u32_colour(top), u32_colour(bottom));
        // SAFETY: draws on the frame's live draw list.
        unsafe { dear_imgui_rs::sys::ImDrawList_AddRectFilledMultiColor(self.0, v2(a), v2(b), t, t, f, f) };
    }
}

/// Draws `body`, then `under` beneath it on the window's draw list with
/// the rectangle the body took: a card's fill that fits what it holds,
/// drawn behind it. The body must draw no table and split no channels
/// itself (its popups and tooltips are windows of their own).
pub(crate) fn beneath<T>(ui: &Ui, body: impl FnOnce() -> T, under: impl FnOnce([f32; 2], [f32; 2])) -> T {
    let dl = paint();
    // SAFETY: the window's live draw list on the UI thread; split, drawn
    // and merged inside this call.
    unsafe {
        dear_imgui_rs::sys::ImDrawList_ChannelsSplit(dl.0, 2);
        dear_imgui_rs::sys::ImDrawList_ChannelsSetCurrent(dl.0, 1);
    }
    let out = ui.group(body);
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    // SAFETY: as above.
    unsafe { dear_imgui_rs::sys::ImDrawList_ChannelsSetCurrent(dl.0, 0) };
    under(min, max);
    // SAFETY: as above.
    unsafe { dear_imgui_rs::sys::ImDrawList_ChannelsMerge(dl.0) };
    out
}

/// The points of a [`chevron`].
fn chevron_points(centre: [f32; 2], dir: Chevron, size: f32) -> Vec<[f32; 2]> {
    let (h, q) = (size * 0.5, size * 0.25);
    let snap = |v: f32| (v * 2.0).round() * 0.5;
    let c = [snap(centre[0]), snap(centre[1])];
    let pts = match dir {
        Chevron::Down => [(-h, -q), (0.0, q), (h, -q)],
        Chevron::Up => [(-h, q), (0.0, -q), (h, q)],
        Chevron::Right => [(-q, -h), (q, 0.0), (-q, h)],
        Chevron::Left => [(q, -h), (-q, 0.0), (q, h)],
    };
    pts.iter().map(|&(dx, dy)| [c[0] + dx, c[1] + dy]).collect()
}

/// [`chevron`] on the window's [`Paint`].
pub(crate) fn chevron_on(p: &Paint, centre: [f32; 2], dir: Chevron, size: f32, colour: [f32; 4]) {
    p.add_polyline(chevron_points(centre, dir, size), ink(colour)).thickness(1.5).build();
}

// ---- Control primitives (docs/apps/studio/frame.md, "Surfaces and controls") ----
//
// The controls draw their own surfaces on the window's draw list over an
// invisible button, so text and fill can follow hover and press. Each one
// fades with the style's alpha, so a `begin_disabled` block greys it.

/// The mark a cut text ends in (U+2026, in Inter).
pub const ELLIPSIS: &str = "\u{2026}";

/// `colour` at the style's current alpha (0.45 in a disabled block).
fn ink(colour: [f32; 4]) -> [f32; 4] {
    faded(colour, style_alpha())
}

/// The current style alpha (0.45 in a disabled block).
fn style_alpha() -> f32 {
    // SAFETY: reads the current context's style on the UI thread.
    unsafe { (*dear_imgui_rs::sys::igGetStyle()).Alpha }
}

/// What a Dear ImGui label shows: the part before its `##` id.
fn shown(label: &str) -> &str {
    label.split("##").next().unwrap_or(label)
}

/// A label whose text is hidden: `id` as is when it has a `##`, else
/// `##id`.
fn hidden(id: &str) -> Cow<'_, str> {
    if id.contains("##") { Cow::Borrowed(id) } else { Cow::Owned(format!("##{id}")) }
}

/// Push a style colour by raw call, popped by [`pop_colours`]. The control
/// primitives use these where the push must outlive a window-like scope
/// (a combo's popup), which the crate's tokens refuse.
fn push_colour(c: StyleColor, v: [f32; 4]) {
    // SAFETY: on the UI thread's context; popped by the caller in the same frame.
    unsafe {
        dear_imgui_rs::sys::igPushStyleColor_Vec4(
            c as dear_imgui_rs::sys::ImGuiCol,
            dear_imgui_rs::sys::ImVec4_c { x: v[0], y: v[1], z: v[2], w: v[3] },
        );
    }
}

fn pop_colours(n: i32) {
    // SAFETY: pops colours pushed by `push_colour` in this frame.
    unsafe { dear_imgui_rs::sys::igPopStyleColor(n) };
}

fn push_padding(var: dear_imgui_rs::sys::ImGuiStyleVar, v: [f32; 2]) {
    // SAFETY: on the UI thread's context; popped by the caller in the same frame.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Vec2(var, dear_imgui_rs::sys::ImVec2_c { x: v[0], y: v[1] }) };
}

/// Push a one-number style variable by raw call, popped by [`pop_vars`]
/// (the float twin of [`push_padding`]).
fn push_frame(var: dear_imgui_rs::sys::ImGuiStyleVar, v: f32) {
    // SAFETY: on the UI thread's context; popped by the caller in the same frame.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Float(var, v) };
}

/// A table's cell padding on the raw stack, for a table that is its own
/// window scope (a scrolling one), where a token may not be dropped. Dear
/// ImGui reads the padding at Begin and again at every row, so it stays
/// until [`CellPadding`] is dropped.
pub(crate) fn push_cell_padding(v: [f32; 2]) -> CellPadding {
    push_padding(dear_imgui_rs::sys::ImGuiStyleVar_CellPadding, v);
    CellPadding
}

/// That the cell padding is on the raw stack: dropping it pops it, on an
/// early return too.
pub(crate) struct CellPadding;

impl Drop for CellPadding {
    fn drop(&mut self) {
        pop_vars(1);
    }
}

fn pop_vars(n: i32) {
    // SAFETY: pops vars pushed by `push_padding` and friends in this frame.
    unsafe { dear_imgui_rs::sys::igPopStyleVar(n) };
}

/// An invisible button of `size` under `label` (its `##` rules hold):
/// whether it was clicked, is hovered and is held.
/// The current line's text baseline offset: 0 at a line's start or beside
/// plain text, the controls' text line beside a control
/// ([`control_baseline`], `align_text_to_frame_padding`).
fn line_text_offset() -> f32 {
    // SAFETY: reads the current window on the UI thread; null outside one.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if window.is_null() { 0.0 } else { (*window).DC.CurrLineTextBaseOffset }
    }
}

/// The tallest control whose line [`control_baseline`] sets: a control,
/// not a card or a tile.
const BASELINE_MAX_H: f32 = CONTROL_H + 2.0;

/// A painted control `h` high gives its line the text baseline a framed
/// widget gives (its label's [`text_top`]), so plain text after it on the
/// same line sits on the control's text line instead of at its top
/// (design-standards.md, "Geometry", Baseline). An invisible button sets
/// none of its own. Taller items (cards, tiles) leave the line as it is.
fn control_baseline(ui: &Ui, h: f32) {
    if h > BASELINE_MAX_H {
        return;
    }
    let offset = ((h - ui.text_line_height()) * 0.5).round().max(0.0);
    // SAFETY: the current window on the UI thread inside a frame (`ui`
    // borrows it); null outside a window. Writes the line state the item
    // just submitted left for a `same_line` after it.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if !window.is_null() {
            let dc = &mut (*window).DC;
            dc.PrevLineTextBaseOffset = dc.PrevLineTextBaseOffset.max(offset);
        }
    }
}

/// The next item takes no text baseline. A table cell starts on the row's
/// baseline, which a button in an earlier cell raised, and Dear ImGui
/// lowers a selectable by it. Keep the hit box level with the wells so
/// the row pitch stays at the control height plus both cell insets.
pub(crate) fn level_with_cell(ui: &Ui) {
    // SAFETY: the current window on the UI thread inside a frame (`ui`
    // borrows it); null outside a window.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if !window.is_null() {
            (*window).DC.CurrLineTextBaseOffset = 0.0;
        }
    }
}

pub(crate) fn press_box(ui: &Ui, label: &str, size: [f32; 2]) -> (bool, bool, bool) {
    press_box_reaching(ui, label, size, 0.0)
}

/// [`press_box`] for one row of a stack (a tree row, a menu row): its hit
/// box reaches down over the item spacing to the next row, so rows tile
/// with no dead pixels and the hover never drops out between them. The
/// rows keep their pitch (`size[1]` plus the spacing) and their baseline.
pub(crate) fn row_press_box(ui: &Ui, label: &str, size: [f32; 2]) -> (bool, bool, bool) {
    // SAFETY: reads the current context's style on the UI thread.
    let gap = unsafe { (*dear_imgui_rs::sys::igGetStyle()).ItemSpacing.y }.max(0.0);
    press_box_reaching(ui, label, size, gap)
}

fn press_box_reaching(ui: &Ui, label: &str, size: [f32; 2], below: f32) -> (bool, bool, bool) {
    let box_size = [size[0].max(1.0), (size[1] + below).max(1.0)];
    if below > 0.0 {
        // SAFETY: reads the current context's style on the UI thread.
        let x = unsafe { (*dear_imgui_rs::sys::igGetStyle()).ItemSpacing.x };
        push_padding(dear_imgui_rs::sys::ImGuiStyleVar_ItemSpacing, [x, 0.0]);
    }
    let clicked = ui.invisible_button_flags(label, box_size, dear_imgui_rs::ButtonFlags::ENABLE_NAV);
    if below > 0.0 {
        pop_vars(1);
    }
    #[cfg(feature = "native")]
    crate::probe::label_last_item(label);
    control_baseline(ui, size[1]);
    // Inside an `off` scope the reason is this control's tooltip.
    off_tip(ui);
    let hovered = ui.is_item_hovered();
    // A disabled control is never hovered, so it keeps the arrow.
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
    }
    (clicked, hovered, ui.is_item_active())
}

// ---- Control states (docs/apps/studio/design-standards.md, "Control states") ----

/// What a control's surface is at rest. Its hover, press, selected, focus
/// and disabled looks follow from it ([`face_colours`], [`paint_face`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
    /// No fill at rest (a bar command, a tool, a tab, a menu): the hover
    /// fill under the pointer, a darker one while held.
    Bare,
    /// A raised, bordered command or field button, with a 1 pt drop edge
    /// at rest that goes when it is pressed in.
    Raised,
    /// The pane's one primary verb: [`Face::Raised`] a step brighter.
    Primary,
    /// A chip on the input well, bordered.
    Well,
    /// A lined value in a data view ([`quiet_fields`]).
    Field,
}

/// One control's interaction state this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Press {
    pub selected: bool,
    pub hovered: bool,
    pub held: bool,
}

/// The fill and the 1 pt border `face` draws in `state` (None: nothing).
/// Held is always darker than hovered, so a press reads as a press.
pub(crate) fn face_colours(face: Face, s: Press) -> (Option<[f32; 4]>, Option<[f32; 4]>) {
    let border = if s.hovered || s.held { CONTROL_BORDER_HOVER } else { CONTROL_BORDER };
    match face {
        Face::Bare => {
            let fill = control_fill(s.selected, s.hovered, s.held);
            ((fill != FLAT_BUTTON).then_some(fill), None)
        }
        Face::Well if s.selected => {
            let fill = if s.held { PRESS } else if s.hovered { SELECT_HOVER } else { SELECT };
            (Some(fill), Some(border))
        }
        Face::Raised | Face::Field | Face::Well => {
            let fill = if s.held { RAISED_PRESS } else if s.hovered { RAISED_HOVER } else { RAISED };
            (Some(fill), Some(border))
        }
        Face::Primary => {
            let fill = if s.held { PRIMARY_PRESS } else if s.hovered { PRIMARY_HOVER } else { PRIMARY };
            // PRIMARY is 2.8:1 on the canvas, so its border carries the edge.
            (Some(fill), Some(if s.hovered || s.held { ACCENT_BRIGHT } else { ACCENT }))
        }
    }
}

/// Paint a control's surface over `a`..`b` on `dl`: its fill, its border
/// and the drop edge under raised buttons.
/// The style alpha fades the face in a disabled block.
/// The hover and press eases from rest to hovered to held (`motion`,
/// keyed by the last item), so a fill and border slide between their
/// states rather than flip.
pub(crate) fn paint_face(dl: &Paint, a: [f32; 2], b: [f32; 2], face: Face, s: Press) {
    paint_face_at_radius(dl, a, b, face, s, control_r(default_face_r(face)));
}

pub(crate) fn paint_card_face(dl: &Paint, a: [f32; 2], b: [f32; 2], face: Face, s: Press) {
    paint_face_at_radius(dl, a, b, face, s, container_r(default_face_r(face)));
}

pub(crate) fn paint_pill_face(dl: &Paint, a: [f32; 2], b: [f32; 2], face: Face, s: Press) {
    paint_face_at_radius(dl, a, b, face, s, pill_r(default_face_r(face), b[1] - a[1]));
}

fn default_face_r(face: Face) -> f32 {
    if matches!(face, Face::Well | Face::Field) {
        if current_density() == Density::Form { FORM_R } else { FRAME_R }
    } else {
        CONTROL_R
    }
}

fn paint_face_at_radius(dl: &Paint, a: [f32; 2], b: [f32; 2], face: Face, s: Press, radius: f32) {
    let (h, p) = motion::item_states(s.hovered, s.held);
    let (fill, border) = eased_face(face, s.selected, h, p);
    if matches!(face, Face::Raised | Face::Primary) && p < 1.0 {
        let edge = faded(SHADOW, 0.6 * (1.0 - p));
        dl.add_line([a[0] + radius, b[1] + 0.5], [b[0] - radius, b[1] + 0.5], ink(edge)).build();
    }
    if let Some(fill) = fill {
        dl.add_rect(a, b, ink(fill)).rounding(radius).filled(true).build();
    }
    if let Some(border) = border {
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], ink(border)).rounding(radius).build();
    }
}

/// [`face_colours`] between its states: rest to hovered by `h`, then to
/// held by `p` (each 0..=1, from [`motion::item_states`]).
pub(crate) fn eased_face(face: Face, selected: bool, h: f32, p: f32) -> (Option<[f32; 4]>, Option<[f32; 4]>) {
    let pick = |hovered, held| face_colours(face, Press { selected, hovered, held });
    let ((rf, rb), (hf, hb), (pf, pb)) = (pick(false, false), pick(true, false), pick(true, true));
    let mix = |r: Option<[f32; 4]>, hv: Option<[f32; 4]>, pr: Option<[f32; 4]>| {
        let c = |o: Option<[f32; 4]>| o.unwrap_or(FLAT_BUTTON);
        let v = motion::blend(motion::blend(c(r), c(hv), h), c(pr), p);
        (v[3] > 0.0).then_some(v)
    };
    (mix(rf, hf, pf), mix(rb, hb, pb))
}

/// A fill eased between `rest`, `hover` and `press` (None: clear) by the
/// last item's hover and press, for a control with its own fills (the
/// drawer's rows, tabs and segments).
pub(crate) fn eased_fill(
    rest: Option<[f32; 4]>,
    hover: Option<[f32; 4]>,
    press: Option<[f32; 4]>,
    hovered: bool,
    held: bool,
) -> Option<[f32; 4]> {
    let (h, p) = motion::item_states(hovered, held);
    let c = |o: Option<[f32; 4]>| o.unwrap_or(FLAT_BUTTON);
    let v = motion::blend(motion::blend(c(rest), c(hover), h), c(press), p);
    (v[3] > 0.0).then_some(v)
}

/// `left`..`right` slid on `key` (`ANIM_MOVE`, ease-out) from where the
/// span was: a strip's underline or pill moving to the new pick. In window
/// coordinates, so a window drag or a scroll carries it.
pub(crate) fn slid_span(ui: &Ui, key: u32, left: f32, right: f32) -> (f32, f32) {
    let origin = ui.window_pos()[0] - ui.scroll_x();
    let l = origin + motion::slide_ui(ui, key, left - origin, ANIM_MOVE);
    let r = origin + motion::slide_ui(ui, motion::salted(key, 2), right - origin, ANIM_MOVE);
    (l, r)
}

/// The window's draw list split in two while it lives, for a strip whose
/// fills move under its labels (a sliding pill): [`Layers::fills`] draws
/// under, [`Layers::labels`] over, and drop merges them. Its own splitter,
/// so it nests inside a table or a [`beneath`] (the draw list's built-in
/// channels do not nest).
pub(crate) struct Layers {
    dl: Paint,
    split: *mut dear_imgui_rs::sys::ImDrawListSplitter,
}

impl Layers {
    pub(crate) fn split() -> Self {
        use dear_imgui_rs::sys;
        let dl = paint();
        // SAFETY: a new splitter on the window's live draw list, on the UI
        // thread; merged and freed on drop.
        let split = unsafe {
            let split = sys::ImDrawListSplitter_ImDrawListSplitter();
            sys::ImDrawListSplitter_Split(split, dl.0, 2);
            split
        };
        let layers = Self { dl, split };
        layers.labels();
        layers
    }

    pub(crate) fn fills(&self) {
        // SAFETY: split in `split` on this draw list, on the UI thread.
        unsafe { dear_imgui_rs::sys::ImDrawListSplitter_SetCurrentChannel(self.split, self.dl.0, 0) };
    }

    pub(crate) fn labels(&self) {
        // SAFETY: as above.
        unsafe { dear_imgui_rs::sys::ImDrawListSplitter_SetCurrentChannel(self.split, self.dl.0, 1) };
    }
}

impl Drop for Layers {
    fn drop(&mut self) {
        // SAFETY: split in `split` on this draw list, this frame; freed once.
        unsafe {
            dear_imgui_rs::sys::ImDrawListSplitter_Merge(self.split, self.dl.0);
            dear_imgui_rs::sys::ImDrawListSplitter_destroy(self.split);
        }
    }
}

/// An ink between `rest` and `hot` by the last item's eased hover (a
/// glyph or label that brightens under the pointer).
pub(crate) fn eased_ink(rest: [f32; 4], hot: [f32; 4], hovered: bool, held: bool) -> [f32; 4] {
    motion::blend(rest, hot, motion::item_states(hovered, held).0)
}

/// Where text of the current font sits vertically in a box `y`..`y + h`.
fn text_top(ui: &Ui, y: f32, h: f32) -> f32 {
    y + ((h - ui.text_line_height()) * 0.5).round()
}

/// `text` cut to fit `max` points of the current font, ending in
/// [`ELLIPSIS`] when it had to be cut. Whole when it already fits.
pub fn fit(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = chars[..mid].iter().collect::<String>() + ELLIPSIS;
        if ui.calc_text_size(&cut)[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_owned() + ELLIPSIS
}

/// `n` with its thousands grouped by commas (`25,009`) once it is over 9999.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    if n <= 9999 {
        return digits;
    }
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `text` broken into lines no wider than `width` in the current font, at
/// spaces and at its own line breaks. A word wider than the line is cut.
fn wrap_lines(ui: &Ui, text: &str, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if line.is_empty() || ui.calc_text_size(&candidate)[0] <= width {
                line = candidate;
            } else {
                out.push(std::mem::take(&mut line));
                line = word.to_owned();
            }
        }
        out.push(if ui.calc_text_size(&line)[0] > width { fit(ui, &line, width) } else { line });
    }
    out
}

/// What a button says it does, which fixes its look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// The primary verb in Medium text, one per pane.
    Primary,
    /// A raised command in a form.
    Secondary,
    /// No fill until the pointer is on it.
    Ghost,
    /// A destructive command, identified by its verb.
    Danger,
}

/// Measure with the same face and insets used for painting a command.
pub fn action_width(ui: &Ui, label: &str, kind: ButtonKind) -> f32 {
    let _font = button_font(kind).map(|f| ui.push_font(f));
    button_size(ui, label, kind).0
}

fn button_font(kind: ButtonKind) -> Option<FontId> {
    (kind == ButtonKind::Primary).then(|| MEDIUM_FONT.with(Cell::get)).flatten()
}

fn button_size(ui: &Ui, label: &str, kind: ButtonKind) -> (f32, f32) {
    let pad = if kind == ButtonKind::Secondary { space().raised_button_pad } else { space().bar_control_pad };
    (ui.calc_text_size(shown(label))[0] + 2.0 * pad, pad)
}

/// A button, `control_h` high (26, or 22 compact), its width the text's and its padding. `label` may
/// carry a `##` id.
pub fn button(ui: &Ui, label: &str, kind: ButtonKind) -> bool {
    kind.draw(ui, label)
}

impl ButtonKind {
    /// Draw a labelled command, preserving the caller's ImGui ID suffix.
    pub fn draw(self, ui: &Ui, label: impl AsRef<str>) -> bool {
        self.draw_sized(ui, label, 0.0)
    }

    /// A fixed width for aligned keys and pickers. Zero measures the label.
    pub fn draw_sized(self, ui: &Ui, label: impl AsRef<str>, width: f32) -> bool {
        let label = label.as_ref();
        let text = shown(label);
        let _font = button_font(self).map(|f| ui.push_font(f));
        let (natural, pad) = button_size(ui, label, self);
        let w = if width > 0.0 { width } else { natural };
        let h = control_h();
        let (clicked, hovered, held) = press_box(ui, label, [w, h]);
        let [x, y] = ui.item_rect_min();
        let dl = paint();
        let disabled = style_alpha() < 1.0;
        let face = if disabled && self == Self::Primary { Face::Raised } else { button_face(self) };
        paint_face(&dl, [x, y], [x + w, y + h], face, Press { selected: false, hovered, held });
        let colour = if disabled {
            ink(DIM)
        } else {
            ink(eased_ink(button_ink(self, false, false), button_ink(self, true, held), hovered, held))
        };
        if width > 0.0 {
            let fitted = fit(ui, text, (w - pad * 2.0).max(1.0));
            let left = x + ((w - ui.calc_text_size(&fitted)[0]) * 0.5).round();
            dl.add_text([left, text_top(ui, y, h)], colour, &fitted);
            if hovered && fitted != text {
                ui.set_item_tooltip(text);
            }
        } else {
            dl.add_text([x + pad, text_top(ui, y, h)], colour, text);
        }
        if self == Self::Primary {
            if keyboard_focus(ui) {
                primary_key_ring(ui);
            }
        } else {
            nav_ring(ui);
        }
        clicked
    }
}

/// The surface a button of `kind` draws: a ghost is bare, a primary verb
/// is the bright raised face, every other command is raised.
fn button_face(kind: ButtonKind) -> Face {
    match kind {
        ButtonKind::Ghost => Face::Bare,
        ButtonKind::Primary => Face::Primary,
        ButtonKind::Secondary | ButtonKind::Danger => Face::Raised,
    }
}

/// A button's label ink: a ghost's is dim until the pointer is on it.
fn button_ink(kind: ButtonKind, hovered: bool, held: bool) -> [f32; 4] {
    match kind {
        ButtonKind::Ghost if !hovered && !held => DIM,
        ButtonKind::Danger => ERROR,
        ButtonKind::Primary => PRIMARY_INK,
        _ => TEXT,
    }
}

/// A bare control's one surface for the current interaction (clear at
/// rest): the [`current_surface`]'s hover and press, the selection fills
/// on every surface.
fn control_fill(selected: bool, hovered: bool, held: bool) -> [f32; 4] {
    let on = current_surface();
    match (selected, hovered, held) {
        (true, _, true) => SELECT_PRESS,
        (true, true, false) => SELECT_HOVER,
        (true, false, false) => SELECT,
        (false, _, true) => on.press(),
        (false, true, false) => on.hover(),
        (false, false, false) => FLAT_BUTTON,
    }
}

/// An icon button, `control_h` square: the glyph dim at rest, a hover fill, and
/// when `on` a neutral selected fill with a bright glyph. `tip` is
/// its tooltip ("" when the caller sets its own).
pub fn icon_button(ui: &Ui, glyph: &str, id: &str, tip: &str, on: bool) -> bool {
    icon_button_sized(ui, glyph, id, tip, on, control_h())
}

/// [`icon_button`] `size` square, for a row shorter than a control (a
/// table row's copy button). The glyph keeps 3 pt clear of each edge.
pub fn icon_button_sized(ui: &Ui, glyph: &str, id: &str, tip: &str, on: bool, size: f32) -> bool {
    let label = format!("{glyph}##{id}");
    let (clicked, hovered, held) = press_box(ui, &label, [size, size]);
    let colour = if on { TEXT } else { eased_ink(DIM, TEXT, hovered, held) };
    let [x, y] = ui.item_rect_min();
    let h = size;
    let dl = paint();
    paint_face(&dl, [x, y], [x + h, y + h], Face::Bare, Press { selected: on, hovered, held });
    {
        // The glyph at 16 in the icons font, centred in the square.
        let _icon = icon_size(ui, ICON_BUTTON_SIZE.min(h - 6.0));
        let w = ui.calc_text_size(glyph)[0];
        dl.add_text([x + ((h - w) * 0.5).round(), text_top(ui, y, h)], ink(colour), glyph);
    }
    nav_ring(ui);
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// An [`icon_button_sized`] whose glyph is three dots: the button that
/// opens a row's menu of its other commands.
pub fn more_button(ui: &Ui, id: &str, tip: &str, size: f32) -> bool {
    let label = format!("{ELLIPSIS}##{id}");
    let (clicked, hovered, held) = press_box(ui, &label, [size, size]);
    let open = ui.is_popup_open(&format!("##{id}-menu"));
    let colour = if open { TEXT } else { eased_ink(DIM, TEXT, hovered, held) };
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + size, y + size], Face::Bare, Press { selected: open, hovered, held });
    let (cx, cy) = (x + size * 0.5, y + size * 0.5);
    for dx in [-5.0, 0.0, 5.0] {
        dl.add_circle([(cx + dx).round(), cy.round()], 1.6, ink(colour)).build();
    }
    nav_ring(ui);
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// A rail: a column of icon tabs down an edge of the window, whichever
/// side (the World's tools, the tag library's strip, the Pose page's
/// tools). Its width.
pub const RAIL_W: f32 = 40.0;
/// One rail tab's square: its hit box. The glyph is [`ICON_BUTTON_SIZE`].
pub const RAIL_ICON: f32 = 32.0;
/// From one rail tab's top to the next's.
pub const RAIL_STEP: f32 = RAIL_ICON + TIGHT;
/// A rail's tabs start this far below its top.
pub const RAIL_INSET: f32 = 4.0;
/// A rail's surface: the frame's chrome.
pub const RAIL_BG: [f32; 4] = CHROME;

/// A rail tab's box, [`RAIL_ICON`] square under `label`: nothing at rest,
/// the hover and press fills, the selection fill and a 2 pt accent bar at
/// the left edge while it is the one shown. Whether it was clicked, its
/// hover and press, and the box's corner.
pub(crate) fn rail_face(ui: &Ui, label: &str, selected: bool) -> (bool, bool, bool, [f32; 2]) {
    let size = RAIL_ICON;
    let (clicked, hovered, held) = press_box(ui, label, [size, size]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + size, y + size], Face::Bare, Press { selected, hovered, held });
    if selected {
        dl.add_rect([x, y + 4.0], [x + 2.0, y + size - 4.0], ink(ACCENT)).filled(true).build();
    }
    (clicked, hovered, held, [x, y])
}

/// One tab of a rail with a glyph of its own (`<glyph>###<id>` under
/// `label`: the glyph drawn is all it shows): the glyph dim at rest and in
/// its colour on hover and while it is the one shown.
pub(crate) fn rail_tab(ui: &Ui, label: &str, (glyph, colour): (&'static str, [f32; 4]), selected: bool) -> bool {
    let (clicked, hovered, held, [x, y]) = rail_face(ui, label, selected);
    {
        let _icon = icon_size(ui, ICON_BUTTON_SIZE);
        let w = ui.calc_text_size(glyph)[0];
        let ink_colour = if selected { colour } else { eased_ink(DIM, colour, hovered, held) };
        paint().add_text([x + ((RAIL_ICON - w) * 0.5).round(), text_top(ui, y, RAIL_ICON)], ink(ink_colour), glyph);
    }
    nav_ring(ui);
    clicked
}

/// The key cap of [`search_button`]: the command glyph and the key.
const SEARCH_KEY: &str = "\u{e09a}K";

/// The parts of [`search_button`]: its width and the key cap's width.
fn search_button_parts(ui: &Ui) -> (f32, f32) {
    let glyph = {
        let _icon = icon_size(ui, ICON_BUTTON_SIZE);
        ui.calc_text_size(icon::SEARCH)[0]
    };
    let cap = {
        let _icon = icon_size(ui, CAPTION_SIZE);
        ui.calc_text_size(SEARCH_KEY)[0]
    } + 2.0 * TIGHT;
    (GAP + glyph + TIGHT + cap + TIGHT, cap)
}

/// The width of a [`search_button`].
pub fn search_button_width(ui: &Ui) -> f32 {
    search_button_parts(ui).0
}

/// The command launcher expands to name the searchable content when
/// the window has room. The compact form retains the same hit target.
pub fn search_button(ui: &Ui, id: &str, tip: &str, width: f32) -> bool {
    let (minimum, cap) = search_button_parts(ui);
    let w = width.max(minimum);
    let wide = w >= minimum + ui.calc_text_size("Search")[0] + 12.0;
    let h = control_h();
    let (clicked, hovered, held) = press_box(ui, &format!("{}##{id}", icon::SEARCH), [w, h]);
    let colour = eased_ink(DIM, TEXT, hovered, held);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + w, y + h], if wide { Face::Well } else { Face::Bare }, Press { selected: false, hovered, held });
    let glyph_w = {
        let _icon = icon_size(ui, ICON_BUTTON_SIZE);
        dl.add_text([x + 8.0, text_top(ui, y, h)], ink(colour), icon::SEARCH);
        ui.calc_text_size(icon::SEARCH)[0]
    };
    let cx = x + w - cap - 4.0;
    if wide {
        let start = x + 8.0 + glyph_w + TIGHT;
        let hint = [SEARCH_SCOPE, "Search ick", "Search"]
            .into_iter()
            .find(|text| ui.calc_text_size(text)[0] <= cx - start - TIGHT)
            .unwrap_or("");
        dl.add_text([start, text_top(ui, y, h)], ink(colour), hint);
    }
    let top = y + ((h - BADGE_H) * 0.5).round();
    dl.add_rect([cx, top], [cx + cap, top + BADGE_H], ink(RAISED)).rounding(control_r(CONTROL_R)).filled(true).build();
    dl.add_rect([cx + 0.5, top + 0.5], [cx + cap - 0.5, top + BADGE_H - 0.5], ink(CONTROL_BORDER))
        .rounding(control_r(CONTROL_R))
        .build();
    {
        let _icon = icon_size(ui, CAPTION_SIZE);
        dl.add_text([cx + TIGHT, top + ((BADGE_H - ui.text_line_height()) * 0.5).round()], ink(colour), SEARCH_KEY);
    }
    nav_ring(ui);
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// Caption-size text in [`DIM`] on the current line.
pub fn caption_label(ui: &Ui, text: &str) {
    let _font = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
    ui.text_colored(DIM, text);
}

/// An icon button, `control_h` square, whose glyph is one chevron pointing `dir`
/// (the pager's steps).
pub fn chevron_button(ui: &Ui, id: &str, tip: &str, dir: Chevron) -> bool {
    bare_square(ui, id, tip, control_h(), |dl, c, colour| chevron_on(dl, c, dir, 6.0, colour))
}

/// A bare square button `size` across under `##id`: the hover and press
/// fills, the focus ring and `tip`; `mark` draws its glyph about the
/// centre in the ink of its state. Whether it was clicked.
fn bare_square(ui: &Ui, id: &str, tip: &str, size: f32, mark: impl FnOnce(&Paint, [f32; 2], [f32; 4])) -> bool {
    let (clicked, hovered, held) = press_box(ui, &hidden(id), [size, size]);
    let colour = eased_ink(DIM, TEXT, hovered, held);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + size, y + size], Face::Bare, Press { selected: false, hovered, held });
    mark(&dl, [x + size * 0.5, y + size * 0.5], colour);
    nav_ring(ui);
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// An icon button, `control_h` square, whose glyph is two stacked chevrons (the
/// Lucide subset has none): `expand` points them apart (open everything),
/// else together (fold everything).
pub fn chevrons_button(ui: &Ui, id: &str, tip: &str, expand: bool) -> bool {
    let (top, bottom) = if expand { (Chevron::Up, Chevron::Down) } else { (Chevron::Down, Chevron::Up) };
    bare_square(ui, id, tip, control_h(), |dl, c, colour| {
        chevron_on(dl, [c[0], c[1] - 3.5], top, 6.0, colour);
        chevron_on(dl, [c[0], c[1] + 3.5], bottom, 6.0, colour);
    })
}

/// A group of view tabs. Each segment keeps its stable `{id}-{index}` ID.
pub fn segmented(ui: &Ui, id: &str, items: &[&str], on: &mut usize) -> bool {
    if items.len() < 2 {
        return false;
    }
    let mut changed = false;
    let before = STRIP.with(|s| s.replace(Some(ui.get_id(&format!("##segments-{id}")).raw())));
    ui.group(|| {
        for (i, text) in items.iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, SEGMENT_GAP);
            }
            if nav_tab(ui, &format!("{text}###{id}-{i}"), i == *on) && i != *on {
                *on = i;
                changed = true;
            }
        }
    });
    STRIP.with(|s| s.set(before));
    changed
}

/// A text button with no fill at rest (a named tool): the hover fill,
/// and when `on` a neutral selected fill with a bright label.
pub(crate) fn tool_label(ui: &Ui, label: &str, on: bool) -> bool {
    let text = shown(label);
    let pad = space().bar_control_pad;
    let width = ui.calc_text_size(text)[0] + 2.0 * pad;
    let (clicked, hovered, held) = press_box(ui, label, [width, control_h()]);
    let colour = if on { TEXT } else { eased_ink(DIM, TEXT, hovered, held) };
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + width, y + control_h()], Face::Bare, Press { selected: on, hovered, held });
    dl.add_text([x + pad, text_top(ui, y, control_h())], ink(colour), text);
    nav_ring(ui);
    clicked
}

/// The crumb a path ends on: a [`nav_tab`]'s box and hover fill, its text
/// in the Medium font at full ink, and no underline (a crumb is a place,
/// not a chosen tab).
pub(crate) fn crumb_here(ui: &Ui, label: &str) -> bool {
    let _medium = push_medium(ui);
    let text = shown(label);
    let pad = space().bar_control_pad;
    let width = ui.calc_text_size(text)[0] + 2.0 * pad;
    let (clicked, hovered, held) = press_box(ui, label, [width, control_h()]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + width, y + control_h()], Face::Bare, Press { selected: false, hovered, held });
    dl.add_text([x + pad, text_top(ui, y, control_h())], ink(TEXT), text);
    nav_ring(ui);
    clicked
}

/// An ordinary navigation tab or one segment of a view selector.
pub(crate) fn nav_tab(ui: &Ui, label: &str, selected: bool) -> bool {
    tab_button(ui, label, selected, false, None)
}

thread_local! {
    /// The key a strip's underline slides on ([`tab_underline`]): set by
    /// [`segmented`] for its own strip, else the ID scope's.
    static STRIP: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Navigation has one persistent mark. Filled selection belongs to tools
/// and list rows, where the hit area itself is the selected item. The
/// hover fill and the label ink ease with the pointer; the underline
/// slides from the tab picked before ([`tab_underline`]).
pub(crate) fn tab_face(ui: &Ui, selected: bool, hovered: bool, held: bool) -> [f32; 4] {
    let [x, y] = ui.item_rect_min();
    let [right, bottom] = ui.item_rect_max();
    let dl = paint();
    let (h, p) = motion::item_states(hovered, held);
    if let (Some(fill), _) = eased_face(Face::Bare, false, h, p) {
        dl.add_rect([x, y], [right, bottom], ink(fill)).rounding(control_r(CONTROL_R)).filled(true).build();
    }
    if selected {
        tab_underline(ui, &dl, x + 2.0, right - 2.0, bottom);
    }
    if selected { TEXT } else { motion::blend(DIM, TEXT, h) }
}

/// The selected tab's 2 pt accent underline over `left`..`right`. One key
/// per strip, so when the pick moves the underline slides across
/// (`ANIM_MOVE`, ease-out) from where it was, in window coordinates so a
/// window drag or a scroll carries it rather than trailing it.
fn tab_underline(ui: &Ui, dl: &Paint, left: f32, right: f32, bottom: f32) {
    let key = STRIP.with(Cell::get).unwrap_or_else(|| ui.get_id("##tab-underline").raw());
    let (l, r) = slid_span(ui, key, left, right);
    dl.add_rect([l, bottom - 2.0], [r, bottom], ink(ACCENT)).filled(true).build();
}

pub(crate) fn tab_button(ui: &Ui, label: &str, selected: bool, document: bool, glyph: Option<(&str, [f32; 4])>) -> bool {
    tab_with_underline(ui, label, selected, document, glyph)
}

/// A tab's width for `text` and its glyph: what [`tab_button`] takes.
pub(crate) fn tab_width(ui: &Ui, text: &str, glyph: Option<(&str, [f32; 4])>) -> f32 {
    tab_metrics(ui, text, glyph).0
}

fn tab_metrics(ui: &Ui, text: &str, glyph: Option<(&str, [f32; 4])>) -> (f32, f32) {
    let glyph_width = glyph.map_or(0.0, |(shape, _)| ui.calc_text_size(shape)[0] + 4.0);
    let width = ui.calc_text_size(text)[0] + glyph_width + 2.0 * space().bar_control_pad;
    (width, glyph_width)
}

fn tab_with_underline(ui: &Ui, label: &str, selected: bool, document: bool, glyph: Option<(&str, [f32; 4])>) -> bool {
    let text = shown(label);
    let (width, glyph_width) = tab_metrics(ui, text, glyph);
    let (clicked, hovered, held) = press_box(ui, label, [width, control_h()]);
    let [x, y] = ui.item_rect_min();
    let colour = tab_face(ui, selected, hovered, held);
    let dl = paint();
    // The selected tab's text is Medium, centred in the width the body
    // face measured, so a tab keeps its place when it is picked.
    let _medium = selected.then(|| MEDIUM_FONT.with(Cell::get)).flatten().map(|f| ui.push_font(f));
    let mw = ui.calc_text_size(text)[0];
    let tx = x + ((width - mw - glyph_width) * 0.5).round();
    if let Some((shape, ink_colour)) = glyph {
        dl.add_text([tx, text_top(ui, y, control_h())], ink(ink_colour), shape);
    }
    dl.add_text([tx + glyph_width, text_top(ui, y, control_h())], ink(colour), text);
    if document && selected && keyboard_focus(ui) {
        dl.add_rect([x + 1.5, y + 1.5], [x + width - 1.5, y + control_h() - 1.5], ink(TEXT)).rounding(control_r(0.0)).build();
    } else {
        nav_ring(ui);
    }
    clicked
}

/// A document tab with a type glyph and a caption chip after its name (a
/// tag's edit scope, `This map` or `All maps`). A preview tab's name is
/// faint until it is kept (docs/apps/studio/design-standards.md,
/// "Toolbar controls").
pub(crate) fn document_tab_marked(
    ui: &Ui,
    label: &str,
    selected: bool,
    glyph: Option<(&str, [f32; 4])>,
    chip: Option<&str>,
    preview: bool,
) -> bool {
    let text = shown(label);
    let width = document_tab_marked_width(ui, text, glyph, chip);
    let (clicked, hovered, held) = press_box(ui, label, [width, control_h()]);
    let [x, y] = ui.item_rect_min();
    let colour = tab_face(ui, selected, hovered, held);
    let dl = paint();
    let colour = if preview && !selected { FAINT } else { colour };
    let mut at = x + space().bar_control_pad;
    if let Some((shape, ink_colour)) = glyph {
        dl.add_text([at, text_top(ui, y, control_h())], ink(ink_colour), shape);
        at += ui.calc_text_size(shape)[0] + glyph_gap(text);
    }
    let _medium = selected.then(|| MEDIUM_FONT.with(Cell::get)).flatten().map(|f| ui.push_font(f));
    dl.add_text([at, text_top(ui, y, control_h())], ink(colour), text);
    let name_w = ui.calc_text_size(text)[0];
    drop(_medium);
    if preview {
        // A dotted rule under the name: the tab is a preview.
        let base = y + control_h() - 5.0;
        let mut dot = at;
        while dot < at + name_w {
            dl.add_rect([dot, base], [dot + 1.0, base + 1.0], ink(colour)).filled(true).build();
            dot += 3.0;
        }
    }
    if let Some(chip) = chip {
        let left = at + name_w + TIGHT;
        let w = caption_width(ui, chip) + 2.0 * BADGE_PAD;
        let top = y + ((control_h() - 16.0) * 0.5).round();
        dl.add_rect([left, top], [left + w, top + 16.0], ink(colour))
            .rounding(pill_r(2.0, 16.0))
            .build();
        caption_text(ui, &dl, [left + BADGE_PAD, top + (16.0 - CAPTION_SIZE) * 0.5], ink(colour), chip);
    }
    if selected && keyboard_focus(ui) {
        dl.add_rect([x + 1.5, y + 1.5], [x + width - 1.5, y + control_h() - 1.5], ink(TEXT)).rounding(control_r(0.0)).build();
    } else {
        nav_ring(ui);
    }
    clicked
}

/// The gap between a document tab's glyph and its name: none for a glyph
/// alone, so a strip of glyphs packs as tight as its padding.
fn glyph_gap(text: &str) -> f32 {
    if text.is_empty() { 0.0 } else { 4.0 }
}

/// The width [`document_tab_marked`] takes, without the spacing after it.
pub(crate) fn document_tab_marked_width(ui: &Ui, text: &str, glyph: Option<(&str, [f32; 4])>, chip: Option<&str>) -> f32 {
    let glyph_w = glyph.map_or(0.0, |(shape, _)| ui.calc_text_size(shape)[0] + glyph_gap(text));
    let chip_w = chip.map_or(0.0, |c| caption_width(ui, c) + 2.0 * BADGE_PAD + TIGHT);
    // Measured in the selected face, so a tab keeps its width when picked.
    let _medium = MEDIUM_FONT.with(Cell::get).map(|f| ui.push_font(f));
    ui.calc_text_size(text)[0] + glyph_w + chip_w + 2.0 * space().bar_control_pad
}

/// `text` cut in the middle to fit `max` points of the current font, so
/// both ends of a path stay (`objects\wea…\battle_rifle`). Whole when it
/// fits.
pub fn fit_middle(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| -> String {
        let tail = keep / 2;
        let head = keep - tail;
        let mut out: String = chars[..head].iter().collect();
        out.push_str(ELLIPSIS);
        out.extend(&chars[chars.len() - tail..]);
        out
    };
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if ui.calc_text_size(cut(mid))[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// [`fit_middle`] at word edges: the first words and the last words that
/// fit `max` with an ellipsis between, as many as fit and as even as can
/// be (`A name that is long…to be cut`), so no word is split. A text of
/// one word, or whose first and last words alone do not fit, is cut as
/// [`fit_middle`] cuts it.
pub fn fit_middle_words(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let words: Vec<&str> = text.split(' ').collect();
    let n = words.len();
    let mut best: Option<(usize, usize, String)> = None;
    for head in 1..n {
        for tail in 1..n - head + 1 {
            if head + tail >= n {
                break;
            }
            let shown = head + tail;
            let even = head.abs_diff(tail);
            if best.as_ref().is_some_and(|(s, e, _)| shown < *s || (shown == *s && even >= *e)) {
                continue;
            }
            let cut = format!("{}{ELLIPSIS}{}", words[..head].join(" "), words[n - tail..].join(" "));
            if ui.calc_text_size(&cut)[0] <= max {
                best = Some((shown, even, cut));
            }
        }
    }
    best.map_or_else(|| fit_middle(ui, text, max), |(_, _, cut)| cut)
}

/// A key or id (`ge_territories_territory_3`, `ui.menu.back`) cut to fit
/// `max` points: its last component after `_`, `.`, `/` or `:` stays whole
/// and the cut falls before it, so keys that differ only at their end
/// still differ when cut. [`fit_middle`] when even the last component and
/// an ellipsis do not fit.
pub fn fit_key(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let Some(tail_at) = key_tail(text) else {
        return fit_middle(ui, text, max);
    };
    let (head, tail) = text.split_at(tail_at);
    let tail_w = ui.calc_text_size(format!("{ELLIPSIS}{tail}"))[0];
    if tail_w > max {
        return fit_middle(ui, text, max);
    }
    let head: Vec<char> = head.chars().collect();
    let (mut lo, mut hi) = (0, head.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = head[..mid].iter().collect::<String>() + ELLIPSIS + tail;
        if ui.calc_text_size(&cut)[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    head[..lo].iter().collect::<String>() + ELLIPSIS + tail
}

/// Where a key's last component starts, separator included: `None` for a
/// key with no separator past its first character.
fn key_tail(text: &str) -> Option<usize> {
    text.rfind(['_', '.', '/', ':']).filter(|&i| i > 0)
}

/// The room a menu's chevron takes after its text: the gap and the mark.
pub(crate) const MENU_MARK: f32 = 12.0;

/// A menu: a ghost button, a dim label and a stroked chevron 6 pt
/// after it; pressed while `open`.
pub(crate) fn menu_button(ui: &Ui, label: &str, open: bool) -> bool {
    menu_button_with_dot(ui, label, open, None)
}

/// Menu geometry is shared by drawing, right alignment and overflow.
pub(crate) fn menu_button_width(ui: &Ui, text: &str, has_dot: bool) -> f32 {
    if text.is_empty() { return control_h(); }
    let dot = if has_dot { MENU_MARK } else { 0.0 };
    ui.calc_text_size(text)[0] + 2.0 * space().bar_control_pad + dot + MENU_MARK
}

pub(crate) fn menu_button_height(ui: &Ui, text: &str) -> f32 {
    control_h().max(ui.calc_text_size(text)[1])
}

thread_local! {
    static MENU_TINT: Cell<Option<[f32; 4]>> = const { Cell::new(None) };
}

/// The next menu button drawn takes `colour` for its label and chevron in
/// place of its resting ink: the package chip's amber while saves go to
/// Unsorted and it holds changes.
pub(crate) fn tint_next_menu(colour: [f32; 4]) {
    MENU_TINT.with(|t| t.set(Some(colour)));
}

/// A session menu may prefix the label with a status dot. The popup,
/// chevron and interaction states match every other toolbar menu.
pub(crate) fn menu_button_with_dot(ui: &Ui, label: &str, open: bool, dot: Option<bool>) -> bool {
    let text = shown(label).trim_end();
    let width = menu_button_width(ui, text, dot.is_some());
    let h = menu_button_height(ui, text);
    let (clicked, hovered, held) = press_box(ui, label, [width, h]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + width, y + h], Face::Bare, Press { selected: false, hovered, held: held || open });
    let pad = space().bar_control_pad;
    let mut tx = x + pad;
    if let Some(filled) = dot {
        dl.add_circle([tx + 3.0, y + h * 0.5], 3.0, ink(DIM)).filled(filled).build();
        tx += MENU_MARK;
    }
    let colour = MENU_TINT.with(Cell::take).unwrap_or_else(|| eased_ink(DIM, TEXT, hovered, held || open));
    let ty = y + ((h - ui.calc_text_size(text)[1]) * 0.5).round();
    dl.add_text([tx, ty], ink(colour), text);
    let cx = if text.is_empty() { x + width * 0.5 } else { x + width - pad - 3.0 };
    chevron_on(&dl, [cx, y + h * 0.5], Chevron::Down, 6.0, colour);
    nav_ring(ui);
    clicked
}

/// Which way a [`chevron`] points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chevron {
    Right,
    Down,
    Up,
    Left,
}

/// A stroked chevron: an open line of three points, 1.5 thick, `size`
/// across, centred on `centre` (snapped to half points). It is every
/// mark of a menu, combo, tree node and breadcrumb; no filled triangle.
pub fn chevron(dl: &DrawListMut<'_>, centre: [f32; 2], dir: Chevron, size: f32, colour: [f32; 4]) {
    dl.add_polyline(chevron_points(centre, dir, size), ink(colour)).thickness(1.5).build();
}

/// A combo: raised and bordered, the preview left at x 8, a stroked
/// chevron at the right edge less 12, no arrow square; at least 96 wide.
/// `id` is its `##` id (a label is never drawn after the box: what it
/// filters goes in the preview, `All types`). The list's body is drawn
/// while the token lives.
pub fn combo<'ui>(ui: &'ui Ui, id: &str, preview: &str, width: f32) -> Option<ComboBoxToken<'ui>> {
    combo_face(ui, id, preview, width.max(96.0), None)
}

/// A content-sized dropdown sharing the Sheet input's face and focus line.
pub(crate) fn field_combo<'ui>(ui: &'ui Ui, id: &str, preview: &str, width: f32, tone: [f32; 4]) -> Option<ComboBoxToken<'ui>> {
    combo_face(ui, id, preview, width.max(1.0), Some(tone))
}

fn combo_face<'ui>(ui: &'ui Ui, id: &str, preview: &str, w: f32, tone: Option<[f32; 4]>) -> Option<ComboBoxToken<'ui>> {
    let [x, y] = ui.cursor_screen_pos();
    let preview = fit(ui, preview, (w - FIELD_TRAIL_SPACE).max(0.0));
    ui.set_next_item_width(w);
    push_colour(StyleColor::FrameBg, RAISED);
    push_colour(StyleColor::FrameBgHovered, RAISED_HOVER);
    push_colour(StyleColor::FrameBgActive, RAISED_PRESS);
    // The list's padding whatever window the combo sits in (a bar pushes
    // none); Dear ImGui reads it at the list's Begin.
    push_padding(dear_imgui_rs::sys::ImGuiStyleVar_WindowPadding, POPUP_PADDING);
    let dl = paint();
    let options = ComboBoxOptions::new().preview_mode(ComboBoxPreviewMode::PreviewNoArrowButton);
    // Keyed before the list opens: inside it the ID scope is the list's.
    let key = ui.get_id(&hidden(id)).raw();
    let token = if let Some(colour) = tone {
        // On the raw stack with the rest: the list opens in here, and its
        // rows take the plain style.
        push_colour(StyleColor::Text, colour);
        field_input(ui, &hidden(id), || ui.begin_combo_with_flags(hidden(id), preview, options))
    } else {
        ui.begin_combo_with_flags(hidden(id), preview, options)
    };
    // Popped inside the list when it is open: Dear ImGui only refuses a
    // pop past the whole stack, and the list's rows take the plain style.
    pop_vars(1);
    pop_colours(if tone.is_some() { 4 } else { 3 });
    // Escape closes the open list: Dear ImGui's own cancel does not reach a
    // popup in Studio (as every anchored menu has found), so the list
    // would stay open and eat the click meant for what lies under it. A
    // text field in the list (its filter) keeps the key for itself.
    if token.is_some() && ui.is_key_pressed(dear_imgui_rs::Key::Escape) && !ui.io().want_text_input() {
        ui.close_current_popup();
    }
    let h = ui.frame_height();
    // The box's own item is the last one only while its list is shut.
    let hovered = token.is_none() && ui.is_item_hovered();
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::Hand));
    }
    let t = motion::hover_key(ui, key, hovered || token.is_some());
    if t > 0.0 && tone.is_none() {
        let border = faded(CONTROL_BORDER_HOVER, t);
        dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(border)).rounding(control_r(CONTROL_R)).build();
    }
    chevron_on(&dl, [x + w - 12.0, y + h * 0.5], Chevron::Down, 6.0, motion::blend(DIM, TEXT, t));
    token
}

/// A choice in a short row. The hit target retains the whole name even
/// when the column only has room for the start of the word.
pub(crate) fn field_segment(ui: &Ui, value: u32, name: &str, width: f32, selected: bool, unset: bool) -> bool {
    let h = control_h();
    let (pick, hover, held) = press_box(ui, &format!("{name}###choose-{value}"), [width, h]);
    let [x, y] = ui.item_rect_min();
    let (base, line) = form_well(hover || held);
    let fill = if selected { ACCENT_SOFT } else if hover { RAISED } else { base };
    let dl = paint();
    dl.add_rect([x, y], [x + width, y + h], ink(fill)).rounding(control_r(FORM_R)).filled(true).build();
    let border = if selected { ACCENT } else { line };
    dl.add_rect([x + 0.5, y + 0.5], [x + width - 0.5, y + h - 0.5], ink(border)).rounding(control_r(FORM_R)).build();
    let text = fit(ui, name, (width - 8.0).max(0.0));
    let tw = ui.calc_text_size(&text)[0];
    if tw <= width {
        let pos = [x + ((width - tw) * 0.5).round(), y + ((h - ui.text_line_height()) * 0.5).round()];
        dl.add_text(pos, ink(if selected && (!unset || hover) { TEXT } else { DIM }), &text);
    }
    if name != text {
        #[cfg(feature = "native")]
        crate::probe::shown_last_item(&text);
        if hover {
            ui.set_item_tooltip(name);
        }
    }
    nav_ring(ui);
    pick
}

/// What ends a [`field_button`]'s text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trail {
    None,
    Chevron,
    Ellipsis,
    View,
}

/// Left inset and space for the trailing chevron or ellipsis.
pub(crate) const FIELD_TRAIL_SPACE: f32 = 32.0;

/// A field's value as a button (an enum value, a reference): a combo's
/// look, the text left, the `trail` at the right. `width` 0 or less fills
/// the column.
pub fn field_button(ui: &Ui, id: &str, text: &str, trail: Trail, width: f32) -> bool {
    field_button_inked(ui, id, None, text, None, trail, width, false, 0.0, 0.0)
}

/// [`field_button`] in the unset ink (for example `None`).
pub fn field_button_faint(ui: &Ui, id: &str, text: &str, trail: Trail, width: f32) -> bool {
    field_button_inked(ui, id, None, text, None, trail, width, true, 0.0, 0.0)
}

/// A field button with `glyph` drawn on its own at x + 8 (16 wide), `text`
/// at x + 30 followed by `note` in [`FAINT`] (a kind word), and `reserve`
/// points at its right end left clear for controls drawn over it.
pub fn field_button_glyph(ui: &Ui, id: &str, glyph: (&str, [f32; 4]), text: &str, note: &str, width: f32, reserve: f32) -> bool {
    field_button_inked(ui, id, Some(glyph), text, Some(note), Trail::None, width, false, reserve, 22.0)
}

/// One hit target and one outline, leaving space inside for the caller's
/// preview. The secondary text drops out first on narrow rows.
pub(crate) fn field_preview(ui: &Ui, id: &str, text: &str, note: &str, width: f32, lead: f32, trail: Trail) -> bool {
    field_button_inked(ui, id, None, text, Some(note), trail, width, false, 0.0, lead)
}

#[allow(clippy::too_many_arguments)]
fn field_button_inked(
    ui: &Ui,
    id: &str,
    glyph: Option<(&str, [f32; 4])>,
    text: &str,
    note: Option<&str>,
    trail: Trail,
    width: f32,
    faint: bool,
    reserve: f32,
    lead: f32,
) -> bool {
    let w = if width > 0.0 { width } else { ui.content_region_avail()[0] }.max(control_h());
    let label = format!("{text}###{}", id.trim_start_matches('#'));
    let (clicked, hovered, held) = press_box(ui, &label, [w, control_h()]);
    let [x, y] = ui.item_rect_min();
    let room = match trail {
        Trail::None => 16.0,
        Trail::View => 24.0 + ui.calc_text_size("View")[0],
        _ => FIELD_TRAIL_SPACE,
    } + reserve + lead;
    let shown_text = fit(ui, text, (w - room).max(0.0));
    let dl = paint();
    // Read-only values lose the trail. Tag data keeps the well and value ink.
    let locked = read_only_now();
    let trail = if locked { Trail::None } else { trail };
    let form = current_density() == Density::Form;
    if form {
        let end = [x + w, y + control_h()];
        let (fill, line) = form_well(hovered || held);
        dl.add_rect([x, y], end, ink(fill)).rounding(control_r(FORM_R)).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [end[0] - 0.5, end[1] - 0.5], ink(line))
            .rounding(control_r(FORM_R))
            .build();
    } else if !locked {
        paint_face(&dl, [x, y], [x + w, y + control_h()], field_face(), Press { selected: false, hovered, held });
    }
    let faint = faint || (locked && !form);
    let ty = text_top(ui, y, control_h());
    #[cfg(feature = "native")]
    if form && shown_text != text {
        crate::probe::shown_last_item(&shown_text);
    }
    if let Some((glyph, colour)) = glyph {
        dl.add_text([x + 8.0, ty], ink(colour), glyph);
    }
    let tx = x + 8.0 + lead;
    dl.add_text([tx, ty], ink(if faint { unset_ink() } else { TEXT }), &shown_text);
    if let Some(note) = note {
        let tw = ui.calc_text_size(&shown_text)[0];
        let nw = ui.calc_text_size(note)[0];
        let at = tx + tw + 8.0;
        if at + nw <= x + w - room + lead + 8.0 {
            dl.add_text([at, ty], ink(FAINT), note);
        }
    }
    match trail {
        Trail::None => {}
        Trail::Chevron => {
            let ink = if form { FAINT } else { DIM };
            chevron_on(&dl, [x + w - 12.0, y + control_h() * 0.5], Chevron::Down, 6.0, ink);
        }
        Trail::View => {
            let at = x + w - 8.0 - ui.calc_text_size("View")[0];
            dl.add_text([at, ty], ink(if hovered { TEXT } else { DIM }), "View");
        }
        Trail::Ellipsis => {
            let ew = ui.calc_text_size(ELLIPSIS)[0];
            dl.add_text([x + w - 8.0 - ew, ty], ink(DIM), ELLIPSIS);
        }
    }
    nav_ring(ui);
    clicked
}

/// A small bare button over a field's right end, `size` square, with three
/// dots as its glyph (the More menu; the icon font has no ellipsis): dim,
/// the hover and press fills. Whether it was clicked.
pub fn inset_dots(ui: &Ui, id: &str, tip: &str, size: f32) -> bool {
    dots(ui, id, tip, size, None)
}

/// Always present in the sheet's menu column, bright on the active row.
pub(crate) fn row_dots(ui: &Ui, id: &str, tip: &str, size: f32, hot: bool) -> bool {
    dots(ui, id, tip, size, Some(if hot { TEXT } else { FAINT }))
}

fn dots(ui: &Ui, id: &str, tip: &str, size: f32, row: Option<[f32; 4]>) -> bool {
    bare_square(ui, id, tip, size, |dl, [cx, cy], colour| {
        let colour = row.map_or(colour, |ink| if ui.is_item_hovered() { TEXT } else { ink });
        for dx in [-4.0, 0.0, 4.0] {
            dl.add_circle([cx + dx, cy], 1.25, ink(colour)).filled(true).build();
        }
    })
}

/// A checkbox: a 16 pt box (the input well, a strong border; bright ink
/// with a stroked check when on), the label 8 pt after it, the whole of
/// both the hit area, `control_h` high. `label` may carry a `##` id. Whether it
/// changed `on`.
pub fn checkbox(ui: &Ui, label: &str, on: &mut bool) -> bool {
    let text = shown(label);
    let width = checkbox_width(ui, label);
    let (clicked, hovered, held) = press_box(ui, label, [width, control_h()]);
    if clicked {
        *on = !*on;
    }
    let [x, y] = ui.item_rect_min();
    let top = y + (control_h() - 16.0) * 0.5;
    let dl = paint();
    let (h, p) = motion::item_states(hovered, held);
    if *on {
        // Brighter under the pointer, darker while held.
        let fill = motion::blend(motion::blend(DIM, TEXT, h), FAINT, p);
        dl.add_rect([x, top], [x + 16.0, top + 16.0], ink(fill)).rounding(control_r(CHECK_R)).filled(true).build();
        let tick: Vec<[f32; 2]> = [(4.0, 8.5), (7.0, 11.5), (12.0, 5.0)].iter().map(|&(dx, dy)| [x + dx, top + dy]).collect();
        dl.add_polyline(tick, ink(BG)).thickness(1.75).build();
    } else {
        let fill = motion::blend(motion::blend(INPUT, HOVER, h), PRESS, p);
        let border = motion::blend(CONTROL_BORDER, BOX_HOVER, h);
        dl.add_rect([x, top], [x + 16.0, top + 16.0], ink(fill)).rounding(control_r(CHECK_R)).filled(true).build();
        dl.add_rect([x + 0.5, top + 0.5], [x + 15.5, top + 15.5], ink(border)).rounding(control_r(CHECK_R)).build();
    }
    if !text.is_empty() {
        dl.add_text([x + 24.0, text_top(ui, y, control_h())], ink(TEXT), text);
    }
    nav_ring(ui);
    clicked
}

/// The width a [`checkbox`] labelled `label` takes: the box, and its text
/// 8 pt after it.
pub fn checkbox_width(ui: &Ui, label: &str) -> f32 {
    let text = shown(label);
    if text.is_empty() { 16.0 } else { 24.0 + ui.calc_text_size(text)[0] }
}

/// A [`checkbox`]'s 16 pt box at `at`, painted on `dl` for a box whose hit
/// area is its caller's (a card's on box): `hover` and `held` from it.
pub(crate) fn paint_tick(dl: &Paint, at: [f32; 2], on: bool, hovered: bool, held: bool) {
    let [x, top] = at;
    let h = if hovered { 1.0 } else { 0.0 };
    let p = if held { 1.0 } else { 0.0 };
    if on {
        let fill = motion::blend(motion::blend(ACCENT, TEXT, h * 0.3), FAINT, p);
        dl.add_rect([x, top], [x + 16.0, top + 16.0], ink(fill)).rounding(control_r(CHECK_R)).filled(true).build();
        let tick: Vec<[f32; 2]> = [(4.0, 8.5), (7.0, 11.5), (12.0, 5.0)].iter().map(|&(dx, dy)| [x + dx, top + dy]).collect();
        dl.add_polyline(tick, ink(BG)).thickness(1.75).build();
    } else {
        let fill = motion::blend(motion::blend(INPUT, HOVER, h), PRESS, p);
        let border = motion::blend(CONTROL_BORDER, BOX_HOVER, h);
        dl.add_rect([x, top], [x + 16.0, top + 16.0], ink(fill)).rounding(control_r(CHECK_R)).filled(true).build();
        dl.add_rect([x + 0.5, top + 0.5], [x + 15.5, top + 15.5], ink(border)).rounding(control_r(CHECK_R)).build();
    }
}


/// Draw the focus stroke inside the hit area so it fits tight rows.
fn focus_ring(ui: &Ui) {
    focus_ring_ink(ui, ACCENT);
}

/// [`focus_ring`] in `colour`: a primary button's is [`TEXT`], as violet
/// on violet would vanish.
fn focus_ring_ink(ui: &Ui, colour: [f32; 4]) {
    focus_ring_at_radius(ui, colour, control_r(default_focus_r()));
}

fn default_focus_r() -> f32 {
    if current_density() == Density::Form { FORM_R } else { CONTROL_R }
}

fn focus_ring_at_radius(ui: &Ui, colour: [f32; 4], radius: f32) {
    let [x0, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let inset = FOCUS_RING_W * 0.5;
    paint()
        .add_rect([x0 + inset, y0 + inset], [x1 - inset, y1 - inset], ink(colour))
        .rounding(radius)
        .thickness(FOCUS_RING_W)
        .build();
}

/// The focus stroke on the last item, for a page whose own keys move the
/// focus (`ui::games_page`): Dear ImGui's keyboard navigation is off, so a
/// row or card the page's keys moved the cursor to shows it through here,
/// until the mouse clicks.
pub(crate) fn key_ring(ui: &Ui) {
    focus_ring(ui);
}

/// A primary button needs the same contrast for page keys and native navigation.
pub(crate) fn primary_key_ring(ui: &Ui) {
    focus_ring_ink(ui, TEXT);
}

/// Let go of the text box that has the keyboard, so the keys that follow
/// are the page's, not the box's.
pub(crate) fn leave_text() {
    // SAFETY: on the UI thread; lets go of the active item this frame.
    unsafe { dear_imgui_rs::sys::igClearActiveID() };
}

/// Release a panel's keyboard capture so page shortcuts can run. The
/// no-argument SetWindowFocus focuses the current window. Only the named
/// overload with a null name releases the window as well as the item.
pub(crate) fn leave_panel() {
    leave_text();
    // SAFETY: called during a frame on the UI thread. ImGui accepts a
    // null window name to clear focus.
    unsafe { dear_imgui_rs::sys::igSetWindowFocus_Str(std::ptr::null()) };
}

/// A dialog's Enter target: the focus stroke on the button Enter runs
/// (`ui::controls::enter_pressed`), so the key's target is seen before it
/// is pressed.
pub(crate) fn enter_ring(ui: &Ui) {
    focus_ring(ui);
}

/// Keyboard navigation shows the same stroke on the focused control.
pub(crate) fn nav_ring(ui: &Ui) {
    if keyboard_focus(ui) {
        focus_ring(ui);
    }
}

/// A card focused by the page's own keys, as on Games.
pub(crate) fn card_key_ring(ui: &Ui) {
    focus_ring_at_radius(ui, ACCENT, container_r(default_focus_r()));
}

pub(crate) fn card_nav_ring(ui: &Ui) {
    if keyboard_focus(ui) {
        card_key_ring(ui);
    }
}

/// Ends the current window's layout on an item when the last cursor call
/// was a `set_cursor_pos` / `set_cursor_screen_pos` with no item after it:
/// a zero-size dummy there, as Dear ImGui asks ("Please submit an item
/// e.g. Dummy() afterwards"), else its window end asserts. Nothing
/// otherwise, so a window whose last call drew an item keeps its content
/// size.
pub(crate) fn settle_cursor(ui: &Ui) {
    if cursor_set_last(ui) {
        ui.dummy([0.0, 0.0]);
    }
}

/// Whether the current window's cursor was set with no item since
/// (`ImGuiWindowTempData::IsSetPos`).
pub(crate) fn cursor_set_last(_ui: &Ui) -> bool {
    // SAFETY: reads the current window on the UI thread, inside a frame
    // (`_ui` borrows it); null outside a window.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        !window.is_null() && (*window).DC.IsSetPos
    }
}

fn keyboard_focus(ui: &Ui) -> bool {
    // SAFETY: reads the current context's IO on the UI thread.
    let nav = unsafe { (*dear_imgui_rs::sys::igGetIO_Nil()).NavVisible };
    nav && ui.is_item_focused()
}

/// A search box: the input well with the search glyph at x 8, the text
/// from x 26, and a ghost x at the right that clears it while it has
/// text. Whether the text changed.
pub fn search(ui: &Ui, id: &str, hint: &str, text: &mut String, width: f32) -> bool {
    search_focus(ui, id, hint, text, width, false)
}

/// [`search`], taking the keyboard when `focus` (Cmd+F asked,
/// `ui::interact::find_asked`): the input itself, not the clear button
/// drawn before it.
pub fn search_focus(ui: &Ui, id: &str, hint: &str, text: &mut String, width: f32, focus: bool) -> bool {
    search_with_flags(ui, id, hint, text, width, focus, dear_imgui_rs::InputTextFlags::empty())
}

/// A search whose input owns its editing keys, including any page-specific
/// behaviour for Escape.
pub(crate) fn search_with_flags(
    ui: &Ui,
    id: &str,
    hint: &str,
    text: &mut String,
    width: f32,
    focus: bool,
    flags: dear_imgui_rs::InputTextFlags,
) -> bool {
    let w = width.max(60.0);
    let [x, y] = ui.cursor_screen_pos();
    let clear_at = [x + w - 20.0, y + (control_h() - 16.0) * 0.5];
    let mut cleared = false;
    let mut clear_hot = false;
    let had_text = !text.is_empty();
    if had_text {
        // Before the input, so it takes the pointer over its square.
        ui.set_cursor_screen_pos(clear_at);
        if ui.invisible_button(format!("{}-clear", hidden(id)), [16.0, 16.0]) {
            text.clear();
            cleared = true;
        }
        clear_hot = ui.is_item_hovered();
        if clear_hot {
            ui.set_item_tooltip("Clear");
        }
        ui.set_cursor_screen_pos([x, y]);
    }
    let icon_slot = ui.calc_text_size(icon::SEARCH)[0] + TIGHT;
    push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [GAP + icon_slot, (control_h() - FONT_SIZE) * 0.5]);
    push_colour(StyleColor::TextDisabled, FAINT);
    ui.set_next_item_width(w);
    if focus {
        ui.set_keyboard_focus_here();
    }
    let changed = ui.input_text(hidden(id).into_owned(), text).hint(hint).flags(flags).build();
    pop_colours(1);
    pop_vars(1);
    let active = ui.is_item_active();
    if active {
        focus_ring(ui);
    }
    let dl = paint();
    dl.add_text([x + GAP, text_top(ui, y, control_h())], ink(FAINT), icon::SEARCH);
    if had_text && !cleared {
        let gw = ui.calc_text_size(icon::CLOSE)[0];
        if clear_hot {
            dl.add_rect(clear_at, [clear_at[0] + 16.0, clear_at[1] + 16.0], ink(HOVER)).rounding(control_r(CONTROL_R)).filled(true).build();
        }
        dl.add_text(
            [clear_at[0] + ((16.0 - gw) * 0.5).round(), text_top(ui, clear_at[1], 16.0)],
            ink(if clear_hot { TEXT } else { DIM }),
            icon::CLOSE,
        );
    }
    changed || cleared
}

/// How far a press on a number box moves before it is a scrub, not a
/// click that types.
pub const SCRUB_SLOP: f32 = 3.0;

thread_local! {
    /// The number box being typed in: its item id and its text so far.
    static NUMBER_EDIT: std::cell::RefCell<Option<(u32, String)>> = const { std::cell::RefCell::new(None) };
    /// The press in progress on a box at rest: its id, the value it
    /// started from, the pointer's travel since, and whether it is a scrub
    /// (it moved past [`SCRUB_SLOP`]) or was cancelled with Escape.
    static NUMBER_SCRUB: Cell<Option<(u32, f64, f32, Scrub)>> = const { Cell::new(None) };
    /// A scrub that changed its value ended this frame: the caller closes
    /// the undo step ([`number_settled`]).
    static NUMBER_SETTLED: Cell<bool> = const { Cell::new(false) };
    /// The box an arrow key stepped: it takes the keys back next frame.
    static NUMBER_REFOCUS: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Enter a number by keyboard through the same path as a click.
pub(crate) fn focus_number(ui: &Ui, id: &str) {
    NUMBER_REFOCUS.with(|r| r.set(Some(ui.get_id(id).raw())));
}

/// Whether a number box holds the keys, what is typed in it (tests).
#[cfg(test)]
pub(crate) fn number_typing() -> Option<String> {
    NUMBER_EDIT.with(|e| e.borrow().as_ref().map(|(_, t)| t.clone()))
}

/// What a press on a number box at rest has become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scrub {
    /// Not yet past [`SCRUB_SLOP`]: a release types.
    Press,
    /// Moving the value.
    Moving,
    /// Escape put the value back; the press ends with the release.
    Cancelled,
}

/// Whether a number box's scrub that changed its value ended this frame,
/// taken once: the caller closes its undo step, as it does when a typed
/// value is committed (`is_item_deactivated_after_edit`).
pub fn number_settled() -> bool {
    NUMBER_SETTLED.with(|s| s.replace(false))
}

/// The step an Up or Down press makes: 1, or 10 with Shift.
pub fn number_step(up: bool, shift: bool) -> f64 {
    let n = if shift { 10.0 } else { 1.0 };
    if up { n } else { -n }
}

/// What a scrub of `travel` points from `start` sets at `speed` a point:
/// whole numbers in whole steps.
pub fn scrub_value(start: f64, travel: f32, speed: f32, whole: bool) -> f64 {
    let v = start + f64::from(travel) * f64::from(speed);
    if whole { v.round() } else { v }
}

#[derive(Clone, Copy)]
struct SheetNumbers {
    unit: Option<&'static str>,
    default: Option<f64>,
}

thread_local! {
    static SHEET_NUMBERS: Cell<Option<SheetNumbers>> = const { Cell::new(None) };
}

/// Only sheet wells use the mono face and an inset unit. The input
/// keeps the full value, so display rounding never changes an edit.
pub(crate) fn sheet_numbers(unit: Option<&'static str>, default: Option<f64>) -> impl Drop {
    struct Restore(Option<SheetNumbers>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SHEET_NUMBERS.set(self.0);
        }
    }
    Restore(SHEET_NUMBERS.replace(Some(SheetNumbers { unit, default })))
}

fn sheet_float(v: f32) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if !v.is_finite() || v.abs() >= 10000.0 || v.abs() < 0.0001 {
        return v.to_string();
    }
    let mut text = format!("{v:.4}");
    while text.ends_with('0') && text.len() > text.find('.').unwrap() + 3 {
        text.pop();
    }
    text
}

/// What a number box edits: its value as a number (for a scrub and a
/// step), the text it shows at rest, the drag speed a point, and whether
/// it steps in whole numbers.
struct NumberBox<'a> {
    value: f64,
    rest: String,
    speed: f32,
    whole: bool,
    /// The number typed text reads as, for a step from it.
    parse: &'a dyn Fn(&str) -> Option<f64>,
    /// Store typed text; whether the value changed.
    typed: &'a dyn Fn(&str) -> bool,
    /// Store a value a scrub or a step reached (clamped by the caller);
    /// whether it changed.
    set: &'a dyn Fn(f64) -> bool,
}

/// A number field (docs/apps/studio/frame.md, "Surfaces and controls"): a click puts the caret in it with the
/// value selected, ready to type; a press dragged sideways past
/// [`SCRUB_SLOP`] scrubs the value instead (Shift ten times faster, Alt a
/// tenth), Escape during the drag putting back the value it started
/// from. Enter, Tab or a click away commits what was typed; Escape puts
/// the value back. Up and Down step it by one (Shift: ten). The wheel
/// does nothing to it. `letter` names a run's component faint inside the
/// box's left (`X`, `min`). Whether the value changed.
fn number_box(ui: &Ui, id: &str, width: f32, letter: Option<&str>, n: NumberBox<'_>) -> bool {
    use dear_imgui_rs::Key;
    let label = hidden(id).into_owned();
    let w = width.max(1.0);
    let h = control_h();
    let [x, y] = ui.cursor_screen_pos();
    let mut changed = false;
    let cid = CString::new(label.as_str()).unwrap_or_default();
    // SAFETY: hashes the label on the current window's ID stack, as the
    // input below does.
    let item = unsafe { dear_imgui_rs::sys::igGetID_Str(cid.as_ptr()) };
    // While the box is typed in, the text box takes the pointer (the caret,
    // a selection). At rest a press over the whole box is ours first: a
    // release where it was pressed types, a drag scrubs.
    let typing = NUMBER_REFOCUS.with(Cell::get) == Some(item)
        || NUMBER_EDIT.with(|e| e.borrow().as_ref().is_some_and(|(at, _)| *at == item));
    if !typing && !read_only_now() {
        ui.invisible_button(format!("{label}-press"), [w, h]);
        let press = ui.item_id().raw();
        let (hot, held) = (ui.is_item_hovered(), ui.is_item_active());
        let mut state = NUMBER_SCRUB.with(Cell::get).filter(|s| s.0 == press);
        if ui.is_item_activated() {
            state = Some((press, n.value, 0.0, Scrub::Press));
        }
        if held && let Some((at, start, travel, mode)) = state {
            let io = ui.io();
            let rate = if io.key_shift() { 10.0 } else if io.key_alt() { 0.1 } else { 1.0 };
            let travel = travel + io.mouse_delta()[0] * rate;
            let mode = match mode {
                Scrub::Press if travel.abs() > SCRUB_SLOP => Scrub::Moving,
                m => m,
            };
            let mode = if mode == Scrub::Moving && ui.is_key_pressed(Key::Escape) {
                changed |= (n.set)(start);
                Scrub::Cancelled
            } else {
                mode
            };
            if mode == Scrub::Moving {
                let v = scrub_value(start, travel, n.speed, n.whole);
                if v != n.value {
                    changed |= (n.set)(v);
                }
            }
            state = Some((at, start, travel, mode));
        }
        if ui.is_item_deactivated() {
            match state.map(|s| s.3) {
                // A click: the text box takes the keys, the value selected.
                Some(Scrub::Press) => NUMBER_REFOCUS.with(|r| r.set(Some(item))),
                Some(Scrub::Moving) => NUMBER_SETTLED.with(|s| s.set(true)),
                _ => {}
            }
            state = None;
        }
        if held && state.is_some_and(|s| s.3 == Scrub::Moving) {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        } else if hot || held {
            ui.set_mouse_cursor(Some(MouseCursor::TextInput));
        }
        match state {
            Some(s) => NUMBER_SCRUB.with(|c| c.set(Some(s))),
            None => NUMBER_SCRUB.with(|c| {
                if c.get().is_some_and(|s| s.0 == press) {
                    c.set(None);
                }
            }),
        }
        ui.set_cursor_screen_pos([x, y]);
    }
    if NUMBER_REFOCUS.with(Cell::get) == Some(item) {
        NUMBER_REFOCUS.with(|r| r.set(None));
        ui.set_keyboard_focus_here();
    }
    let mut text = NUMBER_EDIT
        .with(|e| e.borrow().as_ref().filter(|(at, _)| *at == item).map(|(_, t)| t.clone()))
        .unwrap_or_else(|| n.rest.clone());
    let sheet = SHEET_NUMBERS.get();
    let _code = sheet.and_then(|_| push_code(ui));
    let inset = match letter {
        Some(l) if !l.is_empty() => ui.calc_text_size(l)[0] + 4.0,
        _ => 0.0,
    };
    let pad_y = if sheet.is_some() { (h - ui.text_line_height()) * 0.5 } else { ui.clone_style().frame_padding()[1] };
    push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [GAP + inset, pad_y]);
    let editing = typing || NUMBER_EDIT.with(|e| e.borrow().as_ref().is_some_and(|(at, _)| *at == item));
    let hidden_text = (sheet.is_some() && !editing).then(|| ui.push_style_color(StyleColor::Text, faded(TEXT, 0.0)));
    ui.set_next_item_width(w);
    field_input(ui, &label, || ui.input_text(&label, &mut text).auto_select_all(true).build());
    drop(hidden_text);
    pop_vars(1);
    if let Some(style) = sheet && !editing {
        let dl = paint();
        let top = text_top(ui, y, h);
        let mut right = x + w - GAP;
        let left = x + GAP + inset;
        if let Some(unit) = style.unit {
            let width = ui.calc_text_size(unit)[0];
            if right - left >= width + 12.0 {
                right -= width;
                dl.add_text([right, top], ink(FAINT), unit);
                right -= 4.0;
            }
        }
        let value = if n.whole { n.rest.clone() } else { sheet_float(n.value as f32) };
        let shown = fit(ui, &value, (right - left).max(0.0));
        let colour = if n.value == 0.0 || style.default == Some(n.value) { unset_ink() } else { TEXT };
        dl.add_text([right - ui.calc_text_size(&shown)[0], top], ink(colour), &shown);
        if shown != value && ui.is_item_hovered() {
            ui.set_item_tooltip(&n.rest);
        }
    }
    if let Some(l) = letter.filter(|l| !l.is_empty()) {
        let [x0, y0] = ui.item_rect_min();
        paint().add_text([x0 + GAP, text_top(ui, y0, h)], ink(FAINT), l);
    }
    let active = ui.is_item_active();
    if active {
        let shift = ui.io().key_shift();
        let step = [(Key::UpArrow, true), (Key::DownArrow, false)]
            .into_iter()
            .find(|(k, _)| ui.is_key_pressed(*k))
            .map(|(_, up)| number_step(up, shift));
        if ui.is_key_pressed(Key::Tab) {
            // Tab commits what is typed as it moves on, whether or not the
            // focus has left the box by the time it is read.
            if text.trim() != n.rest.trim() {
                changed |= (n.typed)(&text);
            }
            NUMBER_EDIT.with(|e| *e.borrow_mut() = None);
        } else if let Some(step) = step {
            // Step from what is typed, then take the keys back next frame
            // with the stepped value selected.
            let from = (n.parse)(&text).unwrap_or(n.value);
            changed |= (n.set)(from + step);
            NUMBER_EDIT.with(|e| *e.borrow_mut() = None);
            NUMBER_REFOCUS.with(|r| r.set(Some(item)));
            // SAFETY: on the UI thread; lets go of the box this frame.
            unsafe { dear_imgui_rs::sys::igClearActiveID() };
        } else {
            NUMBER_EDIT.with(|e| *e.borrow_mut() = Some((item, text.clone())));
        }
        focus_ring(ui);
    } else {
        // Escape puts the value back (Dear ImGui reverts the text); any
        // other way out commits what was typed.
        let escaped = ui.is_key_pressed(Key::Escape);
        let deactivated = ui.is_item_deactivated();
        if escaped || deactivated {
            NUMBER_EDIT.with(|e| {
                let mut e = e.borrow_mut();
                if e.as_ref().is_some_and(|(at, _)| *at == item) {
                    *e = None;
                }
            });
        }
        if deactivated && !escaped && text.trim() != n.rest.trim() {
            changed |= (n.typed)(&text);
        }
    }
    changed
}

/// A number as typed: decimal, or hexadecimal after `0x`.
fn parse_number(text: &str) -> Option<f64> {
    let t = text.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok().map(|v| v as f64),
        None => t.parse::<f64>().ok().filter(|v| v.is_finite()),
    }
}

/// A float field: type, step or scrub by `speed` a point; the value with
/// `decimals` places ([`number_box`]).
pub fn number_f32(ui: &Ui, id: &str, v: &mut f32, width: f32, speed: f32, decimals: usize) -> bool {
    number_f32_shown(ui, id, v, width, speed, decimals, None)
}

/// [`number_f32`] that shows `shown` at rest in place of the number (a
/// multi-selection's "Mixed"); typing, stepping or scrubbing edits it.
pub fn number_f32_shown(
    ui: &Ui,
    id: &str,
    v: &mut f32,
    width: f32,
    speed: f32,
    decimals: usize,
    shown: Option<&str>,
) -> bool {
    number_f32_box(ui, id, v, width, speed, decimals, None, shown)
}

/// [`number_f32`] with its component `letter` faint inside the box's
/// left (a vector's `X`, a range's `min`).
#[allow(clippy::too_many_arguments)]
pub fn number_f32_lettered(ui: &Ui, id: &str, v: &mut f32, width: f32, speed: f32, decimals: usize, letter: Option<&str>) -> bool {
    number_f32_box(ui, id, v, width, speed, decimals, letter, None)
}

#[allow(clippy::too_many_arguments)]
fn number_f32_box(
    ui: &Ui,
    id: &str,
    v: &mut f32,
    width: f32,
    speed: f32,
    decimals: usize,
    letter: Option<&str>,
    shown: Option<&str>,
) -> bool {
    let cell = Cell::new(*v);
    let put = |x: f64| {
        let x = x as f32;
        let changed = x.is_finite() && x != cell.get();
        if changed {
            cell.set(x);
        }
        changed
    };
    let changed = number_box(
        ui,
        id,
        width,
        letter,
        NumberBox {
            value: f64::from(*v),
            rest: shown.map_or_else(|| {
                if SHEET_NUMBERS.get().is_some() { v.to_string() } else { format!("{:.*}", decimals, *v) }
            }, str::to_owned),
            speed,
            whole: false,
            parse: &parse_number,
            typed: &|s| parse_number(s).is_some_and(put),
            set: &put,
        },
    );
    *v = cell.get();
    changed
}

/// An integer field between `lo` and `hi`: what is typed, stepped or
/// scrubbed is rounded and held in the range.
pub fn number_i64(ui: &Ui, id: &str, v: &mut i64, width: f32, speed: f32, lo: i64, hi: i64) -> bool {
    let cell = Cell::new(*v);
    let put = |x: f64| {
        let n = (x.round() as i64).clamp(lo, hi);
        let changed = n != cell.get();
        cell.set(n);
        changed
    };
    let changed = number_box(
        ui,
        id,
        width,
        None,
        NumberBox {
            value: *v as f64,
            rest: v.to_string(),
            speed,
            whole: true,
            parse: &parse_number,
            typed: &|s| parse_number(s).is_some_and(put),
            set: &put,
        },
    );
    *v = cell.get();
    changed
}

/// A whole-number field that keeps what is typed as typed: `2.75` stays
/// `2.75` (an integer field would cut it to `2`), so the caller refuses a
/// fraction or a value outside `lo` to `hi` with its reason
/// (`ui::controls::sheet::integer`). Steps and scrubs move in whole
/// numbers inside the range. `letter` names a run's component inside the
/// box.
#[allow(clippy::too_many_arguments)]
pub fn number_whole(ui: &Ui, id: &str, v: &mut f64, width: f32, speed: f32, lo: f64, hi: f64, letter: Option<&str>) -> bool {
    let cell = Cell::new(*v);
    let typed = |s: &str| match parse_number(s) {
        Some(x) => {
            cell.set(x);
            true
        }
        None => false,
    };
    let set = |x: f64| {
        let x = x.round().clamp(lo, hi);
        let changed = x != cell.get();
        cell.set(x);
        changed
    };
    let changed = number_box(
        ui,
        id,
        width,
        letter,
        NumberBox {
            value: *v,
            rest: format!("{:.0}", *v),
            speed,
            whole: true,
            parse: &parse_number,
            typed: &typed,
            set: &set,
        },
    );
    *v = cell.get();
    changed
}

/// A hex field of `bytes` bytes (1 to 8), shown `0x` and two digits a
/// byte. Typed hex (`0x1F`) or decimal is held to the field's bytes.
pub fn number_hex(ui: &Ui, id: &str, v: &mut u64, width: f32, bytes: usize) -> bool {
    let bytes = bytes.clamp(1, 8);
    let max = if bytes == 8 { u64::MAX } else { (1u64 << (8 * bytes)) - 1 };
    let cell = Cell::new(*v);
    let store = |n: u64| {
        let n = n.min(max);
        let changed = n != cell.get();
        cell.set(n);
        changed
    };
    let typed = |s: &str| {
        let t = s.trim();
        let n = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => t.parse::<u64>().ok(),
        };
        n.is_some_and(store)
    };
    let set = |x: f64| store(x.round().clamp(0.0, max as f64) as u64);
    let changed = number_box(
        ui,
        id,
        width,
        None,
        NumberBox {
            value: *v as f64,
            rest: format!("0x{:0w$X}", *v, w = 2 * bytes),
            speed: 1.0,
            whole: true,
            parse: &parse_number,
            typed: &typed,
            set: &set,
        },
    );
    *v = cell.get();
    changed
}

/// The stripe colours of a vector's X, Y, Z and W fields.
pub(crate) const AXES: [[f32; 4]; 4] = [rgb(235, 96, 88), rgb(110, 200, 125), rgb(105, 175, 255), DIM];

/// A row of float fields (a vector, a pair of bounds): equal widths 4 pt
/// apart that sum to `width`, each with a 2 pt stripe in its axis colour
/// at the left when `axes`.
pub fn number_row_f32(ui: &Ui, id: &str, v: &mut [f32], width: f32, speed: f32, decimals: usize, axes: bool) -> bool {
    let n = v.len();
    if n == 0 {
        return false;
    }
    let gap = 4.0;
    let each = ((width - gap * (n - 1) as f32) / n as f32).max(1.0);
    let base = hidden(id).into_owned();
    let mut changed = false;
    for (i, value) in v.iter_mut().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, gap);
        }
        changed |= number_f32(ui, &format!("{base}-{i}"), value, each, speed, decimals);
        if axes {
            let [x0, y0] = ui.item_rect_min();
            let y1 = ui.item_rect_max()[1];
            paint()
                .add_rect([x0 + 1.0, y0 + 4.0], [x0 + 3.0, y1 - 4.0], ink(AXES[i.min(3)]))
                .rounding(pill_r(1.0, 2.0))
                .filled(true)
                .build();
        }
    }
    changed
}

/// Restores the tree label clip on drop ([`tree_label_clip`]).
struct TreeClip(Option<f32>);

impl Drop for TreeClip {
    fn drop(&mut self) {
        TREE_CLIP.with(|c| c.set(self.0));
    }
}

/// Cut the labels of the [`tree_node`]s drawn while the guard lives at
/// screen x `right` (a column to their right).
pub fn tree_label_clip(ui: &Ui, right: f32) -> impl Drop {
    let _ = ui;
    TreeClip(TREE_CLIP.with(|c| c.replace(Some(right))))
}

/// Restores the tree label ink on drop ([`tree_label_ink`]).
struct TreeInk(Option<[f32; 4]>);

impl Drop for TreeInk {
    fn drop(&mut self) {
        TREE_INK.with(|c| c.set(self.0));
    }
}

/// Draw the [`tree_node`] labels drawn while the guard lives in `colour`
/// (a form's list and fold labels read [`DIM`]).
pub fn tree_label_ink(colour: [f32; 4]) -> impl Drop {
    TreeInk(TREE_INK.with(|c| c.replace(Some(colour))))
}

/// `flags` on a tree node builder (the builder takes them one by one).
fn with_tree_flags<'a, T: AsRef<str>, L: AsRef<str>>(
    node: dear_imgui_rs::TreeNode<'a, T, L>,
    flags: TreeNodeFlags,
) -> dear_imgui_rs::TreeNode<'a, T, L> {
    let has = |f| flags.contains(f);
    node.selected(has(TreeNodeFlags::SELECTED))
        .framed(has(TreeNodeFlags::FRAMED))
        .allow_item_overlap(has(TreeNodeFlags::ALLOW_OVERLAP))
        .no_tree_push_on_open(has(TreeNodeFlags::NO_TREE_PUSH_ON_OPEN))
        .no_auto_open_on_log(has(TreeNodeFlags::NO_AUTO_OPEN_ON_LOG))
        .default_open(has(TreeNodeFlags::DEFAULT_OPEN))
        .open_on_double_click(has(TreeNodeFlags::OPEN_ON_DOUBLE_CLICK))
        .open_on_arrow(has(TreeNodeFlags::OPEN_ON_ARROW))
        .leaf(has(TreeNodeFlags::LEAF))
        .bullet(has(TreeNodeFlags::BULLET))
        .span_full_width(has(TreeNodeFlags::SPAN_FULL_WIDTH))
        .nav_left_jumps_back_here(has(TreeNodeFlags::NAV_LEFT_JUMPS_BACK_HERE))
        .frame_padding(true)
        .span_avail_width(true)
}

/// Folding is not editing: a fold or tree node inside a `begin_disabled`
/// block (a read-only form) still opens and closes. Clears the disabled
/// item flag for the one item submitted while it lives.
struct Foldable;

impl Foldable {
    fn push() -> Self {
        // SAFETY: on the UI thread's context; popped on drop in the same frame.
        unsafe { dear_imgui_rs::sys::igPushItemFlag(dear_imgui_rs::sys::ImGuiItemFlags_Disabled, false) };
        Foldable
    }
}

impl Drop for Foldable {
    fn drop(&mut self) {
        // SAFETY: pairs with the push in `Foldable::push`.
        unsafe { dear_imgui_rs::sys::igPopItemFlag() };
    }
}

/// A tree node, `control_h` high: a stroked chevron in a 16 pt gutter (down when
/// open, none for a leaf), the label at gutter + 4, a hover fill over the
/// width, the selection fill when `flags` has SELECTED. The token pops
/// the node's tree level, as Dear ImGui's does.
pub fn tree_node<'ui>(ui: &'ui Ui, id: &str, label: &str, flags: TreeNodeFlags) -> Option<TreeNodeToken<'ui>> {
    tree_node_with_glyph(ui, id, label, flags, None)
}

/// A typed node keeps its coloured glyph inside the same hit target as its
/// chevron and neutral text.
pub(crate) fn tree_node_with_glyph<'ui>(
    ui: &'ui Ui, id: &str, label: &str, flags: TreeNodeFlags, glyph: Option<(&str, [f32; 4])>,
) -> Option<TreeNodeToken<'ui>> {
    let x = ui.cursor_screen_pos()[0];
    let right = x + ui.content_region_avail()[0];
    // The stock arrow and label draw in the text colour: hidden here. The
    // fills are painted below, eased.
    push_colour(StyleColor::Text, rgba(0, 0, 0, 0.0));
    push_colour(StyleColor::Header, rgba(0, 0, 0, 0.0));
    push_colour(StyleColor::HeaderHovered, rgba(0, 0, 0, 0.0));
    push_colour(StyleColor::HeaderActive, rgba(0, 0, 0, 0.0));
    let node = {
        let _fold = Foldable::push();
        with_tree_flags(ui.tree_node_config(id).label(label), flags).push()
    };
    pop_colours(4);
    let [x0, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let cy = (y0 + y1) * 0.5;
    let dl = paint();
    // The hover holds over the item spacing under the row too, so it does
    // not drop out as the pointer crosses to the next row.
    let gap = space().item_spacing[1];
    let hovered = ui.is_item_hovered() || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x0, y1], [x1, y1 + gap]));
    let (h, p) = motion::item_states(hovered, ui.is_item_active());
    if let (Some(fill), _) = eased_face(Face::Bare, flags.contains(TreeNodeFlags::SELECTED), h, p) {
        dl.add_rect([x0, y0], [x1, y1], ink(fill)).rounding(row_r()).filled(true).build();
    }
    if flags.contains(TreeNodeFlags::SELECTED) {
        dl.add_rect([x, y0], [x + 2.0, y1], ink(ACCENT)).filled(true).build();
    }
    if !flags.intersects(TreeNodeFlags::LEAF | TreeNodeFlags::BULLET) {
        let dir = if node.is_some() { Chevron::Down } else { Chevron::Right };
        chevron_on(&dl, [x + 8.0, cy], dir, 6.0, DIM);
    }
    let right = TREE_CLIP.with(Cell::get).unwrap_or(right).min(right);
    let top = text_top(ui, y0, y1 - y0);
    let mut left = x + 20.0;
    if let Some((shape, colour)) = glyph {
        dl.add_text([left, top], ink(colour), shape);
        left += ui.calc_text_size(shape)[0] + 4.0;
    }
    let text = fit(ui, label, (right - left - 4.0).max(0.0));
    // The probe measures what the row shows, not the whole name.
    #[cfg(feature = "native")]
    if text != label {
        crate::probe::shown_last_item(&text);
    }
    dl.add_text([left, top], ink(TREE_INK.with(Cell::get).unwrap_or(TEXT)), text);
    node
}

/// A row of a flat (virtual) tree list, drawn by [`tree_row`].
#[derive(Clone, Copy, Debug, Default)]
pub struct TreeRow<'a> {
    /// Its depth: 16 pt of indent a level.
    pub depth: usize,
    /// A folder's open state (a chevron); `None` for a leaf.
    pub open: Option<bool>,
    pub selected: bool,
    /// A leaf’s glyph and its type colour.
    pub icon: Option<(&'a str, [f32; 4])>,
    pub label: &'a str,
    /// A faint caption after the label (a type word).
    pub note: Option<&'a str>,
    /// Faint text at the right (a count).
    pub trailing: Option<&'a str>,
}

/// A flat tree row, `row_h` high, the full width: a folder's chevron or a
/// leaf's glyph in a 16 pt gutter after the indent, the label, a note
/// after it and a count at the right; hover and selection fills, and a
/// 2 pt accent bar at the left of a selected row. Whether it was clicked
/// (the caller opens a folder or selects a leaf).
pub fn tree_row(ui: &Ui, id: &str, row: TreeRow<'_>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let (clicked, hovered, held) = row_press_box(ui, &hidden(id), [w, row_h()]);
    let dl = paint();
    let (h, p) = motion::item_states(hovered, held);
    if let (Some(fill), _) = eased_face(Face::Bare, row.selected, h, p) {
        dl.add_rect([x, y], [x + w, y + row_h()], ink(fill)).rounding(row_r()).filled(true).build();
    }
    if row.selected {
        dl.add_rect([x, y], [x + 2.0, y + row_h()], ink(ACCENT)).filled(true).build();
    }
    let ty = text_top(ui, y, row_h());
    let mut right = x + w - 8.0;
    if let Some(t) = row.trailing {
        let tw = ui.calc_text_size(t)[0];
        dl.add_text([right - tw, ty], ink(FAINT), t);
        right -= tw + 8.0;
    }
    let gutter = x + 8.0 + row.depth as f32 * 16.0;
    match (row.open, row.icon) {
        (Some(open), _) => {
            let dir = if open { Chevron::Down } else { Chevron::Right };
            chevron_on(&dl, [gutter + 8.0, y + row_h() * 0.5], dir, 6.0, DIM);
        }
        (None, Some((glyph, colour))) => {
            let gw = ui.calc_text_size(glyph)[0];
            dl.add_text([gutter + ((16.0 - gw) * 0.5).round(), ty], ink(colour), glyph);
        }
        (None, None) => {}
    }
    let left = gutter + 20.0;
    let room = (right - left).max(0.0);
    // The label keeps its words: the note goes first, then the label is
    // cut at its end; what was cut or dropped is the row's tooltip.
    let note_w = row.note.map_or(0.0, |n| caption_width(ui, n) + TIGHT);
    let (lw, cut) = {
        // A selected row's label is Medium.
        let _medium = row.selected.then(|| MEDIUM_FONT.with(Cell::get)).flatten().map(|f| ui.push_font(f));
        let label = fit(ui, row.label, room);
        dl.add_text([left, ty], ink(TREE_INK.with(Cell::get).unwrap_or(TEXT)), &label);
        (ui.calc_text_size(&label)[0], label != row.label)
    };
    let mut dropped = false;
    if let Some(note) = row.note {
        if !cut && left + lw + note_w <= right {
            caption_text(ui, &dl, [left + lw + TIGHT, y + (row_h() - CAPTION_SIZE) * 0.5 + 1.0], ink(FAINT), note);
        } else {
            dropped = true;
        }
    }
    if hovered && (cut || dropped) {
        match row.note {
            Some(note) => ui.tooltip_text(format!("{}  {note}", row.label)),
            None => ui.tooltip_text(row.label),
        }
    }
    clicked
}

/// A list's heading inside a fold (`Bitmaps 6`): caption `DIM`, 20 high,
/// at the x of the glyphs of the [`tree_row`]s under it.
pub fn list_caption(ui: &Ui, text: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    ui.dummy([w, 20.0]);
    let dl = paint();
    caption_text(ui, &dl, [x + 8.0, y + (20.0 - CAPTION_SIZE) * 0.5], ink(DIM), text);
}

/// A collapsible section: a stroked chevron in a 16 pt gutter and bold
/// text, no fill at rest, the hover fill under the pointer. `label` may
/// carry a `##id`. Returns whether the section is open; `default_open`
/// applies the first time it is seen (`set_next_item_open` before the
/// call overrides it). This is the only caller of `collapsing_header`.
pub fn fold(ui: &Ui, label: impl AsRef<str>, default_open: bool) -> bool {
    fold_with(ui, label.as_ref(), None, default_open)
}

/// [`fold`] with a faint count after the label.
pub fn fold_count(ui: &Ui, label: &str, count: usize, default_open: bool) -> bool {
    fold_with(ui, label, Some(count), default_open)
}

fn fold_with(ui: &Ui, label: &str, count: Option<usize>, default_open: bool) -> bool {
    let x = ui.cursor_screen_pos()[0];
    let right = x + ui.content_region_avail()[0];
    let count_text = count.map(thousands);
    let count_w = count_text.as_deref().map_or(0.0, |n| ui.calc_text_size(n)[0] + TIGHT);
    push_colour(StyleColor::Text, rgba(0, 0, 0, 0.0));
    push_colour(StyleColor::Header, rgba(0, 0, 0, 0.0));
    // The hover and press fills are painted after the item, eased.
    push_colour(StyleColor::HeaderHovered, rgba(0, 0, 0, 0.0));
    push_colour(StyleColor::HeaderActive, rgba(0, 0, 0, 0.0));
    let bold = BOLD_FONT.with(Cell::get).map(|font| ui.push_font(font));
    let flags = if default_open { TreeNodeFlags::DEFAULT_OPEN } else { TreeNodeFlags::NONE };
    // No box: a header picks up the style's frame border otherwise.
    // SAFETY: on the UI thread's context; popped below in the same frame.
    unsafe { dear_imgui_rs::sys::igPushStyleVar_Float(dear_imgui_rs::sys::ImGuiStyleVar_FrameBorderSize, 0.0) };
    let open = {
        let _fold = Foldable::push();
        ui.collapsing_header(label, flags)
    };
    pop_vars(1);
    pop_colours(4);
    let [_, y0] = ui.item_rect_min();
    let y1 = ui.item_rect_max()[1];
    let whole = shown(label);
    // A title too long for the row is cut, its count kept, and whole on hover.
    let text = fit(ui, whole, (right - x - 20.0 - count_w).max(1.0));
    if text != whole {
        ui.set_item_tooltip(whole);
    }
    let ty = text_top(ui, y0, y1 - y0);
    let tw = ui.calc_text_size(&text)[0];
    {
        let dl = paint();
        let (h, p) = motion::item_states(ui.is_item_hovered(), ui.is_item_active());
        if let (Some(fill), _) = eased_face(Face::Bare, false, h, p) {
            let (left, edge) = (ui.item_rect_min()[0], ui.item_rect_max()[0]);
            dl.add_rect([left, y0], [edge, y1], ink(fill)).rounding(control_r(CONTROL_R)).filled(true).build();
        }
        chevron_on(&dl, [x + 8.0, (y0 + y1) * 0.5], if open { Chevron::Down } else { Chevron::Right }, 6.0, DIM);
        dl.add_text([x + 20.0, ty], ink(TEXT), &text);
    }
    drop(bold);
    if let Some(n) = count_text {
        paint().add_text([x + 20.0 + tw + TIGHT, ty], ink(FAINT), n);
    }
    open
}

/// A sub-group's rule label: Medium [`DIM`] text with the section gap
/// above it, then a 1 pt [`RULE`] from the text's end + 8 to the right edge.
pub fn group_header(ui: &Ui, label: &str) {
    group_header_reserving(ui, label, 0.0);
}

/// [`group_header`] whose rule stops `reserve` points short of the right
/// edge, for controls on the same row.
pub fn group_header_reserving(ui: &Ui, label: &str, reserve: f32) {
    section_gap(ui);
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail()[0] - reserve;
    {
        let _medium = MEDIUM_FONT.with(Cell::get).map(|font| ui.push_font(font));
        ui.text_colored(DIM, label);
    }
    let end = ui.item_rect_max()[0] + 8.0;
    if end < right {
        let mid = (y + ui.text_line_height() * 0.5).round() + 0.5;
        paint().add_line([end, mid], [right, mid], ink(RULE)).build();
    }
}

/// A 1 pt pane rule that brightens and widens to 2 pt under the pointer.
/// The change eases with the pointer, keyed by the last item (the
/// splitter's grip).
pub fn splitter_line(dl: &DrawListMut<'_>, a: [f32; 2], b: [f32; 2], hot: bool, active: bool) {
    let (h, p) = motion::item_states(hot, active);
    let colour = motion::blend(motion::blend(LINE_STRONG, CONTROL_BORDER_HOVER, h), ACCENT, p);
    dl.add_line(a, b, ink(colour)).thickness(1.0 + h).build();
}

/// The empty state's widest hint line.
const EMPTY_WRAP: f32 = 280.0;
/// An empty state's glyph size.
const EMPTY_GLYPH: f32 = 24.0;

/// Nothing to show here: centred in the room left, a 24 pt glyph faint,
/// the title bold, the hint dim and wrapped at 280. No card fill.
pub fn empty_state(ui: &Ui, icon: &str, title: &str, hint: &str) {
    empty_state_in(ui, icon, title, hint, ui.content_region_avail()[1]);
}

/// Centre the glyph and wrapped text within a fixed-height preview.
pub(crate) fn empty_state_in(ui: &Ui, icon: &str, title: &str, hint: &str, height: f32) {
    empty_block(ui, icon, title, hint, None, Some(height), None);
}

/// [`empty_state`] with one secondary button under it. Whether it was
/// pressed.
pub fn empty_state_action(ui: &Ui, icon: &str, title: &str, hint: &str, action: &str) -> bool {
    empty_block(ui, icon, title, hint, Some(action), Some(ui.content_region_avail()[1]), None)
}

/// [`empty_state_action`] with several commands side by side under it,
/// the row centred; centred down `centre_height` when given. Which was
/// pressed.
pub(crate) fn empty_state_actions(
    ui: &Ui,
    icon: &str,
    title: &str,
    hint: &str,
    actions: &[&str],
    centre_height: Option<f32>,
) -> Option<usize> {
    let gap = ui.clone_style().item_spacing()[0];
    let row = actions.iter().map(|a| ui.calc_text_size(shown(a))[0] + 20.0).sum::<f32>()
        + gap * actions.len().saturating_sub(1) as f32;
    let wrap = (ui.content_region_avail()[0] - 24.0).clamp(40.0, EMPTY_WRAP);
    let mut pressed = None;
    let contents = || {
        // The group starts at the wrap's left edge: the row is centred in it.
        let [gx, gy] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([gx + ((wrap - row) * 0.5).max(0.0).round(), gy]);
        for (i, a) in actions.iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, gap);
            }
            if button(ui, a, ButtonKind::Secondary) {
                pressed = Some(i);
            }
        }
    };
    empty_block(ui, icon, title, hint, None, centre_height, Some(Box::new(contents)));
    pressed
}

/// An empty state drawn where the cursor is (centred
/// across, not down), for a state inside a list or a form.
pub(crate) fn empty_inline(ui: &Ui, icon: &str, title: &str, hint: &str, action: Option<&str>) -> bool {
    empty_block(ui, icon, title, hint, action, None, None)
}

type Contents<'a> = Box<dyn FnOnce() + 'a>;

fn empty_block(
    ui: &Ui,
    icon: &str,
    title: &str,
    hint: &str,
    action: Option<&str>,
    centre_height: Option<f32>,
    contents: Option<Contents<'_>>,
) -> bool {
    let w = ui.content_region_avail()[0];
    let [x, y] = ui.cursor_screen_pos();
    let wrap = (w - 24.0).clamp(40.0, EMPTY_WRAP);
    let line = ui.text_line_height();
    let bold = BOLD_FONT.with(Cell::get);
    let title_lines = {
        let _bold = bold.map(|f| ui.push_font(f));
        if title.is_empty() { Vec::new() } else { wrap_lines(ui, title, wrap) }
    };
    let hint_lines = if hint.is_empty() { Vec::new() } else { wrap_lines(ui, hint, wrap) };
    let glyph_h = if icon.is_empty() { 0.0 } else { EMPTY_GLYPH + 8.0 };
    let title_h = title_lines.len() as f32 * line;
    let hint_h = if hint_lines.is_empty() { 0.0 } else { 4.0 + hint_lines.len() as f32 * line };
    let below_h = if action.is_some() || contents.is_some() { 12.0 + control_h() } else { 0.0 };
    let total = glyph_h + title_h + hint_h + below_h;
    let top = y + centre_height.map_or(8.0, |h| ((h - total) * 0.5).max(0.0).round());
    let cx = x + w * 0.5;
    let mut at = top;
    if !icon.is_empty() {
        let _big = ui.push_font_with_size(None, EMPTY_GLYPH);
        let gw = ui.calc_text_size(icon)[0];
        paint().add_text([(cx - gw * 0.5).round(), at], ink(FAINT), icon);
        at += glyph_h;
    }
    {
        let _bold = bold.map(|f| ui.push_font(f));
        let dl = paint();
        for l in &title_lines {
            let lw = ui.calc_text_size(l)[0];
            dl.add_text([(cx - lw * 0.5).round(), at], ink(TEXT), l);
            at += line;
        }
    }
    if !hint_lines.is_empty() {
        at += 4.0;
        let dl = paint();
        for l in &hint_lines {
            let lw = ui.calc_text_size(l)[0];
            dl.add_text([(cx - lw * 0.5).round(), at], ink(DIM), l);
            at += line;
        }
    }
    let mut pressed = false;
    if let Some(action) = action {
        at += 12.0;
        let bw = ui.calc_text_size(shown(action))[0] + 20.0;
        ui.set_cursor_screen_pos([(cx - bw * 0.5).round(), at]);
        pressed = button(ui, action, ButtonKind::Secondary);
        at += control_h();
    } else if let Some(contents) = contents {
        at += 12.0;
        ui.set_cursor_screen_pos([(cx - wrap * 0.5).round(), at]);
        ui.group(contents);
        at = at.max(ui.item_rect_max()[1]);
    }
    // Claim the block's room so the window scrolls to it.
    ui.set_cursor_screen_pos([x, at]);
    ui.dummy([0.0, 0.0]);
    pressed
}

/// A key-value row: the label dim in a column of 34 % of the width
/// (84 to 124), the value wrapped in the rest.
pub fn kv(ui: &Ui, label: &str, value: &str) {
    kv_row(ui, None, label, value);
}

/// A [`kv`] row that is clicked as a whole (it takes the hover fill).
pub fn kv_link(ui: &Ui, id: &str, label: &str, value: &str) -> bool {
    kv_row(ui, Some(id), label, value)
}

fn kv_row(ui: &Ui, id: Option<&str>, label: &str, value: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let col = (w * 0.34).clamp(84.0, 124.0).min(w * 0.5);
    let lines = wrap_lines(ui, value, (w - col).max(20.0));
    let line = ui.text_line_height();
    let h = (lines.len().max(1) as f32 * line + 5.0).max(18.0);
    let (clicked, hovered) = match id {
        Some(id) => {
            let (c, hv, _) = press_box(ui, &hidden(id), [w, h]);
            (c, hv)
        }
        None => {
            ui.dummy([w, h]);
            (false, false)
        }
    };
    let dl = paint();
    if hovered {
        dl.add_rect([x - 4.0, y], [x + w, y + h], ink(HOVER)).rounding(control_r(CONTROL_R)).filled(true).build();
    }
    let top = y + 2.5;
    dl.add_text([x, top], ink(DIM), fit(ui, label, col - 8.0));
    for (i, l) in lines.iter().enumerate() {
        dl.add_text([x + col, top + i as f32 * line], ink(TEXT), l);
    }
    clicked
}

/// Width of a complete key hint, excluding the gap to its neighbour.
pub fn key_hint_width(ui: &Ui, key: &str, what: &str) -> f32 {
    caption_width(ui, key) + 2.0 * TIGHT + 4.0 + ui.calc_text_size(what)[0]
}

/// A key hint: the key on a raised cap (h 18, caption font), the word
/// faint 4 pt after it. Hints sit 12 pt apart
/// (`same_line_with_spacing(0.0, 12.0)` between them).
pub fn key_hint(ui: &Ui, key: &str, what: &str) {
    let kw = caption_width(ui, key) + 2.0 * TIGHT;
    let ww = ui.calc_text_size(what)[0];
    let (x, y) = {
        let [x, y] = ui.cursor_screen_pos();
        (x, y)
    };
    ui.dummy([kw + 4.0 + ww, control_h()]);
    let top = y + (control_h() - BADGE_H) * 0.5;
    let dl = paint();
    dl.add_rect([x, top], [x + kw, top + BADGE_H], ink(RAISED)).rounding(control_r(CONTROL_R)).filled(true).build();
    dl.add_rect([x + 0.5, top + 0.5], [x + kw - 0.5, top + BADGE_H - 0.5], ink(CONTROL_BORDER))
        .rounding(control_r(CONTROL_R))
        .build();
    caption_text(ui, &dl, [x + TIGHT, top + (BADGE_H - CAPTION_SIZE) * 0.5], ink(TEXT), key);
    dl.add_text([x + kw + 4.0, text_top(ui, y, control_h())], ink(FAINT), what);
}

// ---- Rich menus (docs/apps/studio/design-standards.md, "Menus") ----

/// A rich menu row's height with its explainer line, and without one.
pub(crate) const MENU_ROW_H: f32 = 44.0;
pub(crate) const MENU_ROW_H_BARE: f32 = 30.0;
/// The inset of a rich row's icon and of its right edge.
pub(crate) const MENU_PAD_X: f32 = GAP;
/// The icon column: the glyph at [`MENU_ICON_SIZE`] and the gap after it.
pub(crate) const MENU_ICON_COL: f32 = 28.0;
pub(crate) const MENU_ICON_SIZE: f32 = 16.0;
/// The room between a row's title and its shortcut or check.
pub(crate) const MENU_GAP: f32 = 24.0;
/// A setting row's switch.
pub(crate) const MENU_SWITCH_W: f32 = 28.0;
pub(crate) const MENU_SWITCH_H: f32 = 16.0;
/// The widest a rich menu grows, popup padding included.
pub(crate) const MENU_MAX_W: f32 = 420.0;
/// The narrowest rich menu row.
pub(crate) const MENU_MIN_ROW_W: f32 = 240.0;

/// What one rich menu row shows (`ui::controls::rich_rows`).
pub(crate) struct MenuRowLook<'a> {
    pub icon: &'a str,
    pub title: &'a str,
    /// One muted line under the title ("" for none).
    pub explain: &'a str,
    /// The key chord at the right ("" for none).
    pub shortcut: &'a str,
    /// The place or choice in effect: the selected fill and the accent rule.
    pub current: bool,
    /// A toggle that is on: the check at the right.
    pub checked: bool,
    /// The icon's ink (a type glyph's colour); dim at rest when None.
    pub colour: Option<[f32; 4]>,
    /// A setting's switch at the right, on or off.
    pub switch: Option<bool>,
    /// An option's value at the right, before a chevron ("" for none).
    pub value: &'a str,
    /// A destructive command (Delete, Close without saving): its title and
    /// icon in the error ink.
    pub danger: bool,
    /// A row that opens a submenu: the chevron at its right.
    pub submenu: bool,
}

/// The line height of the caption font.
fn caption_line(ui: &Ui) -> f32 {
    let _font = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
    ui.text_line_height()
}

/// `text` cut to `max` points of the caption font.
pub(crate) fn fit_caption(ui: &Ui, text: &str, max: f32) -> String {
    let _font = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
    fit(ui, text, max)
}

/// The room a rich row's right side takes: its shortcut and its check,
/// with the gap before them.
pub(crate) fn menu_row_trail(ui: &Ui, shortcut: &str, checked: bool, switch: bool) -> f32 {
    let mut w = 0.0;
    if !shortcut.is_empty() {
        w += ui.calc_text_size(key_glyphs(shortcut))[0];
    }
    if switch {
        w += MENU_SWITCH_W + if shortcut.is_empty() { 0.0 } else { 8.0 };
    }
    if checked {
        w += ui.calc_text_size(icon::CHECK)[0] + if shortcut.is_empty() { 0.0 } else { 8.0 };
    }
    if w > 0.0 { w + MENU_GAP } else { 0.0 }
}

/// A rich menu row `width` wide at the cursor: the icon, the title, the
/// explainer under it, the shortcut and check at the right, the hover and
/// selected fills. `label` is its ID (and what the probe reads). A
/// disabled block fades all of it. Whether it was clicked, and whether
/// the title or explainer was cut to fit.
pub(crate) fn menu_row(ui: &Ui, label: &str, width: f32, row: &MenuRowLook<'_>) -> (bool, bool) {
    let h = if row.explain.is_empty() { MENU_ROW_H_BARE } else { MENU_ROW_H };
    let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([GAP, 0.0]));
    let (clicked, hovered, held) = row_press_box(ui, label, [width, h]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + width, y + h], Face::Bare, Press { selected: row.current, hovered, held });
    if row.current {
        dl.add_rect([x, y + 8.0], [x + 2.0, y + h - 8.0], ink(ACCENT)).rounding(pill_r(1.0, 2.0)).filled(true).build();
    }
    {
        let _icon = icon_size(ui, MENU_ICON_SIZE);
        let top = y + ((h - MENU_ICON_SIZE) * 0.5).round();
        let colour = if row.danger {
            ERROR
        } else {
            row.colour.unwrap_or(if row.current { TEXT } else { eased_ink(DIM, TEXT, hovered, held) })
        };
        dl.add_text([x + MENU_PAD_X, top], ink(colour), row.icon);
    }
    let left = x + MENU_PAD_X + MENU_ICON_COL;
    let trail = if row.submenu {
        MENU_GAP + 10.0
    } else if row.value.is_empty() {
        menu_row_trail(ui, row.shortcut, row.checked, row.switch.is_some())
    } else {
        ui.calc_text_size(row.value)[0] + 18.0 + MENU_GAP
    };
    let room = (x + width - MENU_PAD_X - left).max(0.0);
    let line = ui.text_line_height();
    let cap = caption_line(ui);
    let title_y = if row.explain.is_empty() {
        text_top(ui, y, h)
    } else {
        y + ((h - line - TIGHT - cap) * 0.5).round()
    };
    let title = fit(ui, row.title, (room - trail).max(0.0));
    dl.add_text([left, title_y], ink(if row.danger { ERROR } else { TEXT }), &title);
    let mut cut = title != row.title;
    if !row.explain.is_empty() {
        let explain = fit_caption(ui, row.explain, room);
        cut |= explain != row.explain;
        // A row that is off says why in place of its explainer: the fade
        // stays on the command, the reason keeps readable ink.
        let why = if style_alpha() < 1.0 { FAINT } else { ink(DIM) };
        caption_text(ui, &dl, [left, title_y + line + TIGHT], why, &explain);
    }
    let mut right = x + width - MENU_PAD_X;
    if row.checked {
        let w = ui.calc_text_size(icon::CHECK)[0];
        right -= w;
        dl.add_text([right, title_y], ink(ACCENT), icon::CHECK);
        right -= 8.0;
    }
    if let Some(on) = row.switch {
        right -= MENU_SWITCH_W;
        let top = y + ((h - MENU_SWITCH_H) * 0.5).round();
        let (a, b) = ([right, top], [right + MENU_SWITCH_W, top + MENU_SWITCH_H]);
        let r = MENU_SWITCH_H * 0.5;
        // The knob slides across and the track fills over ANIM_SWITCH.
        let t = motion::slide_ui(ui, motion::salted(ui.item_id().raw(), 3), if on { 1.0 } else { 0.0 }, ANIM_SWITCH);
        dl.add_rect(a, b, ink(motion::blend(INPUT, SELECT_HOVER, t))).rounding(r).filled(true).build();
        let edge = eased_ink(RULE_STRONG, BOX_HOVER, hovered, held);
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], ink(edge)).rounding(r).build();
        let knob = [a[0] + r + (b[0] - a[0] - 2.0 * r) * t, a[1] + r];
        dl.add_circle(knob, r - 3.0, ink(motion::blend(DIM, TEXT, t))).filled(true).build();
        right -= 8.0;
    }
    if row.submenu {
        chevron_on(&dl, [right - 4.0, title_y + line * 0.5], Chevron::Right, 8.0, DIM);
    } else if !row.value.is_empty() {
        let w = ui.calc_text_size(row.value)[0];
        chevron_on(&dl, [right - 5.0, text_top(ui, y, h) + line * 0.5], Chevron::Down, 8.0, DIM);
        dl.add_text([right - 18.0 - w, text_top(ui, y, h)], ink(TEXT), row.value);
    } else if !row.shortcut.is_empty() {
        // The chord in the text size and dim ink, as the bar's ⌘K reads:
        // the key glyphs are too small to read in the caption font.
        let keys = key_glyphs(row.shortcut);
        let w = ui.calc_text_size(&keys)[0];
        dl.add_text([right - w, title_y], ink(DIM), &keys);
    }
    nav_ring(ui);
    (clicked, cut)
}

/// A rich menu's group label: small caps in the caption font, faint, with
/// room above it unless it opens the menu.
pub(crate) fn menu_group(ui: &Ui, label: &str, width: f32) {
    let first = ui.cursor_pos()[1] <= ui.clone_style().window_padding()[1] + 1.0;
    let above = if first { TIGHT } else { GAP };
    let cap = caption_line(ui);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([width, above + cap + 4.0]);
    caption_text(ui, &paint(), [x + MENU_PAD_X, y + above], ink(FAINT), &label.to_uppercase());
}

/// A rich menu's separator: a 1 pt rule with room on each side.
pub(crate) fn menu_rule(ui: &Ui, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([width, 9.0]);
    let mid = y + 4.5;
    paint().add_line([x + MENU_PAD_X, mid], [x + width - MENU_PAD_X, mid], ink(RULE)).build();
}

/// A level card of the Open level picker (`ui::chain_row`): its width,
/// its thumbnail's height and the room between cards.
pub(crate) const MAP_CARD_W: f32 = 168.0;
pub(crate) const MAP_CARD_THUMB_H: f32 = 84.0;
pub(crate) const MAP_CARD_GAP: f32 = EDGE;

/// A preview's skeleton over `a`..`b`: the input well with the kind's
/// `glyph` in its middle, faint while `pending` (the picture is on its
/// way), in its own colour when the glyph is all there is.
pub(crate) fn preview_skeleton(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], glyph: (&str, [f32; 4]), pending: bool) {
    dl.add_rect(a, b, ink(INPUT)).rounding(container_r(CONTROL_R)).filled(true).build();
    let _icon = icon_size(ui, 28.0);
    let size = ui.calc_text_size(glyph.0);
    let at = [((a[0] + b[0] - size[0]) * 0.5).round(), ((a[1] + b[1] - size[1]) * 0.5).round()];
    let colour = if pending { faded(glyph.1, 0.3) } else { glyph.1 };
    dl.add_text(at, ink(colour), glyph.0);
}

/// The alpha a preview's picture draws at on `key`: 0 until it is
/// `ready`, then up to 1 over [`ANIM_PREVIEW`]. A picture ready the first
/// time its slot is drawn (a card scrolled back into view, a cached
/// picture) shows at once.
pub(crate) fn preview_alpha(ui: &Ui, key: u32, ready: bool) -> f32 {
    if ready && !motion::known(key) {
        return motion::fade_ui(ui, key, true, 0.0, 0.0);
    }
    motion::fade_ui(ui, key, ready, ANIM_PREVIEW, 0.0)
}

/// A preview's place, `size` at the cursor, laid out at its final size
/// from the first frame so the card or row around it never changes shape
/// (docs/apps/studio/design-standards.md, "Motion"): the skeleton
/// ([`preview_skeleton`], the glyph faint) until `ready`, then `draw`
/// paints the picture into the rectangle at the alpha it is given,
/// fading in over [`ANIM_PREVIEW`] with no change of size. `id` keys the
/// fade in the current ID scope.
pub(crate) fn preview_slot(
    ui: &Ui,
    id: &str,
    size: [f32; 2],
    glyph: (&str, [f32; 4]),
    ready: bool,
    draw: impl FnOnce([f32; 2], [f32; 2], f32),
) {
    let a = ui.cursor_screen_pos();
    let b = [a[0] + size[0], a[1] + size[1]];
    ui.dummy(size);
    let alpha = preview_alpha(ui, ui.get_id(id).raw(), ready);
    if alpha < 1.0 {
        preview_skeleton(ui, &paint(), a, b, glyph, true);
    }
    if ready {
        draw(a, b, alpha);
    }
}

/// A level kind's tint, on its card's glyph when it has no picture.
pub(crate) fn level_tint(campaign: bool, multiplayer: bool) -> [f32; 4] {
    match (campaign, multiplayer) {
        (true, _) => ACCENT,
        (_, true) => WARN,
        _ => DIM,
    }
}

/// A level card's height.
pub(crate) fn map_card_h(ui: &Ui) -> f32 {
    MAP_CARD_THUMB_H + 2.0 * GAP + ui.text_line_height() + TIGHT + caption_line(ui)
}

/// What a level card shows: its picture (a texture and the UVs that crop
/// it to the thumbnail), else a level's poster (`poster`, the one
/// placeholder of a level with no picture, `welcome::poster`), else a
/// tinted glyph; its name, the small line and whether it is the level open.
pub(crate) struct MapCardLook<'a> {
    pub picture: Option<(dear_imgui_rs::TextureId, [f32; 2], [f32; 2])>,
    /// The placeholder's tone when the card is a level's (`welcome::poster_of`);
    /// `None` draws the glyph on a plain well (a tag, a source to import).
    pub poster: Option<welcome::Poster>,
    pub glyph: (&'a str, [f32; 4]),
    pub title: &'a str,
    pub line: &'a str,
    pub current: bool,
}

/// A level card at the cursor. `label` is its ID (and what the probe
/// reads). Whether it was clicked.
pub(crate) fn map_card(ui: &Ui, label: &str, card: &MapCardLook<'_>) -> bool {
    let (w, h) = (MAP_CARD_W, map_card_h(ui));
    let (clicked, hovered, held) = press_box(ui, label, [w, h]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_card_face(&dl, [x, y], [x + w, y + h], Face::Bare, Press { selected: card.current, hovered, held });
    let (a, b) = ([x + 4.0, y + 4.0], [x + w - 4.0, y + MAP_CARD_THUMB_H]);
    // A thumbnail that arrives while the card is on screen fades in over
    // its glyph, in the same rectangle.
    let alpha = preview_alpha(ui, motion::salted(ui.item_id().raw(), 4), card.picture.is_some());
    if card.picture.is_none() || alpha < 1.0 {
        match card.poster {
            Some(p) => welcome::poster(ui, &dl, a, b, p, card.glyph.0, container_r(0.0)),
            None => preview_skeleton(ui, &dl, a, b, card.glyph, false),
        }
    }
    if let Some((texture, uv0, uv1)) = card.picture {
        let tint = ink(faded(IMAGE, alpha));
        let radius = container_r(0.0);
        if radius > 0.0 {
            ui.get_window_draw_list().add_image_rounded(texture, a, b, uv0, uv1, tint, radius, dear_imgui_rs::DrawFlags::ROUND_ALL);
        } else {
            ui.get_window_draw_list().add_image(texture, a, b, uv0, uv1, tint);
        }
    }
    let border = if card.current { ACCENT } else if hovered { CONTROL_BORDER_HOVER } else { CONTROL_BORDER };
    dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(border)).rounding(container_r(CONTROL_R)).build();
    let left = x + EDGE;
    let room = w - 2.0 * EDGE;
    let top = y + MAP_CARD_THUMB_H + GAP;
    dl.add_text([left, top], ink(TEXT), fit(ui, card.title, room));
    caption_text(ui, &dl, [left, top + ui.text_line_height() + TIGHT], ink(DIM), &fit_caption(ui, card.line, room));
    card_nav_ring(ui);
    clicked
}

// ---- Home (docs/apps/studio/design-standards.md, "Home") ----

pub mod welcome;

/// An icon tile of a tile menu (`ui::controls::rich_tiles`): its size.
pub(crate) const MENU_TILE_W: f32 = 104.0;
/// Section accents in the app bar. Selection and error colours keep their own roles.
pub(crate) const RIBBON_INKS: [[f32; 4]; 4] = [
    ACCENT, rgb(130, 208, 199), rgb(195, 173, 235), rgb(228, 191, 153),
];
pub(crate) const MENU_TILE_H: f32 = 76.0;
pub(crate) const MENU_TILE_GAP: f32 = GAP;

/// An icon tile at the cursor: a large glyph in its ink over the title,
/// the selected fill and an accent border when `current`. `label` is its
/// ID. Whether it was clicked, and whether the title was cut to fit.
pub(crate) fn menu_tile(ui: &Ui, label: &str, glyph: (&str, [f32; 4]), title: &str, current: bool) -> (bool, bool) {
    let (w, h) = (MENU_TILE_W, MENU_TILE_H);
    let (clicked, hovered, held) = press_box(ui, label, [w, h]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_face(&dl, [x, y], [x + w, y + h], Face::Bare, Press { selected: current, hovered, held });
    let border = if current { ACCENT } else if hovered { CONTROL_BORDER_HOVER } else { CONTROL_BORDER };
    dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(border)).rounding(control_r(CONTROL_R)).build();
    {
        let _icon = icon_size(ui, 24.0);
        let size = ui.calc_text_size(glyph.0);
        dl.add_text([(x + (w - size[0]) * 0.5).round(), y + 12.0], ink(glyph.1), glyph.0);
    }
    let shown = fit(ui, title, w - 12.0);
    let tw = ui.calc_text_size(&shown)[0];
    dl.add_text([(x + (w - tw) * 0.5).round(), y + h - 12.0 - ui.text_line_height()], ink(TEXT), &shown);
    nav_ring(ui);
    (clicked, shown != title)
}

/// A title: SemiBold 16.
pub fn title(ui: &Ui, fonts: &Fonts, text: &str) {
    let _font = ui.push_font(fonts.title);
    ui.text(text);
}

/// Left-aligned ick wordmark, centred on the heading's midline. Returns
/// the right edge so the kit name can follow it at any font scale.
pub fn wordmark(ui: &Ui, [x, mid]: [f32; 2]) -> f32 {
    let _font = push_title_at(ui, 36.0);
    let name = crate::brand::PRODUCT;
    paint().add_text([x, (mid - ui.text_line_height() * 0.5).round()], ink(TEXT), name);
    x + ui.calc_text_size(name)[0]
}

/// A caption: 12 pt, dim unless `colour` is given.
pub fn caption(ui: &Ui, fonts: &Fonts, text: &str, colour: Option<[f32; 4]>) {
    let _font = ui.push_font(fonts.caption);
    ui.text_colored(colour.unwrap_or(DIM), text);
}

/// A hero line: SemiBold 22, Home's greeting and the Agent's setup only
/// (one per screen).
pub fn hero(ui: &Ui, fonts: &Fonts, text: &str) {
    let _font = ui.push_font(fonts.hero);
    ui.text(text);
}

/// Push the icons font ([`Fonts::icons`]) at `size` while the token
/// lives: a glyph at 16 in an icon button or a toast. Before [`load_fonts`] has run it scales the current font.
pub fn icon_size(ui: &Ui, size: f32) -> dear_imgui_rs::FontStackToken<'_> {
    ui.push_font_with_size(ICON_FONT.with(Cell::get), size)
}

/// Push the title font (SemiBold 16) while the token lives: a page
/// header's title. `None`, and the current font, before [`load_fonts`].
pub(crate) fn push_title(ui: &Ui) -> Option<dear_imgui_rs::FontStackToken<'_>> {
    TITLE_FONT.with(Cell::get).map(|f| ui.push_font(f))
}

/// [`push_title`]'s SemiBold at `size`: the About photo's caption strip
/// (`ui::about`), which scales with the frame.
pub(crate) fn push_title_at(ui: &Ui, size: f32) -> dear_imgui_rs::FontStackToken<'_> {
    ui.push_font_with_size(TITLE_FONT.with(Cell::get), size)
}

/// Push the Medium font while the token lives: an active tab's label, as
/// the document tabs'. `None`, and the current font, before [`load_fonts`].
pub(crate) fn push_medium(ui: &Ui) -> Option<dear_imgui_rs::FontStackToken<'_>> {
    MEDIUM_FONT.with(Cell::get).map(|f| ui.push_font(f))
}

/// Push the bold font (SemiBold 13) while the token lives.
pub(crate) fn push_bold(ui: &Ui) -> Option<dear_imgui_rs::FontStackToken<'_>> {
    BOLD_FONT.with(Cell::get).map(|f| ui.push_font(f))
}

/// JetBrains Mono for numbers and stored bytes.
pub(crate) fn push_code(ui: &Ui) -> Option<dear_imgui_rs::FontStackToken<'_>> {
    CODE_FONT.with(Cell::get).map(|f| ui.push_font(f))
}

/// Push the caption font (12) while the token lives.
pub(crate) fn push_caption(ui: &Ui) -> Option<dear_imgui_rs::FontStackToken<'_>> {
    CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f))
}

/// [`panel_body_above`] for a list of rows `row_h` apart: its height is
/// whole rows (at least four), so no half row shows at its foot.
pub fn panel_list_above(ui: &Ui, id: &str, reserve: f32, row_h: f32, body: impl FnOnce()) {
    let pitch = row_h.max(1.0);
    let rows = ((ui.content_region_avail()[1] - reserve) / pitch).floor().max(4.0);
    ui.child_window(id).size([0.0, rows * pitch]).build(ui, body);
}

/// A table's options: row fills, inner rules across only, columns
/// stretched by their weights, the outer cells padded. The header row
/// takes the chrome surface from the style.
pub fn table_flags() -> TableOptions {
    TableOptions::new()
        .flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X)
        .sizing_policy(TableSizingPolicy::StretchProp)
}

/// A table's header row: each column's name as a `DIM` caption on the
/// chrome surface, one row tall, level with the first row's text. The
/// columns in `right` (the numbers) align at the right edge, as their
/// cells do ([`cell_right`]). The columns are set up by the caller.
pub fn table_head(ui: &Ui, right: &[usize]) {
    ui.table_next_row_with_flags(dear_imgui_rs::TableRowFlags::HEADERS, row_h());
    for column in 0..ui.table_get_column_count() {
        ui.table_set_column_index(column);
        let name = ui.table_get_column_name(column);
        let name = shown(&name);
        ui.align_text_to_frame_padding();
        if right.contains(&column) {
            cell_right_coloured(ui, name, DIM);
        } else {
            ui.text_colored(DIM, name);
        }
    }
}

/// `text` against the right edge of the table cell it is in: a number.
pub fn cell_right(ui: &Ui, text: &str) {
    cell_right_coloured(ui, text, TEXT);
}

pub(crate) fn cell_right_coloured(ui: &Ui, text: &str, colour: [f32; 4]) {
    let room = ui.content_region_avail()[0];
    let width = ui.calc_text_size(text)[0];
    if room > width {
        ui.set_cursor_pos_x(ui.cursor_pos()[0] + room - width);
    }
    ui.text_colored(colour, text);
}

/// Guards drop in declaration order. Restore the body first, then end
/// the modal before popping the title styles in the parent window.
#[must_use]
pub(crate) struct DialogSurface<'ui> {
    _controls: dear_imgui_rs::ColorStackToken<'ui>,
    _tips: Option<dear_imgui_rs::StyleStackToken<'ui>>,
    _density: DensityGuard,
    _body: dear_imgui_rs::FontStackToken<'ui>,
    _modal: dear_imgui_rs::ModalPopupToken<'ui>,
    _frame: [dear_imgui_rs::StyleStackToken<'ui>; 4],
    _colours: [dear_imgui_rs::ColorStackToken<'ui>; 3],
    _title: dear_imgui_rs::FontStackToken<'ui>,
}

/// A draggable, pinned title over the scrolling body. A modal that
/// requires an explicit decision omits the title's dismiss button.
pub(crate) fn dialog_surface<'ui>(
    ui: &'ui Ui,
    id: &'ui str,
    open: Option<&'ui mut bool>,
    flags: WindowFlags,
) -> Option<DialogSurface<'ui>> {
    use dear_imgui_rs::StyleVar;

    // ImGui reads window rounding and border (not the popup settings)
    // for modals. The title uses frame padding and the font at Begin.
    let regular = ui.current_font();
    let _title = ui.push_font_with_size(BOLD_FONT.with(Cell::get), PANE_TITLE_SIZE);
    let _bar = ui.push_style_color(StyleColor::TitleBg, FRONT_PANE);
    let _active = ui.push_style_color(StyleColor::TitleBgActive, FRONT_PANE);
    let _edge = ui.push_style_color(StyleColor::Border, RULE_STRONG);
    let _radius = ui.push_style_var(StyleVar::WindowRounding(container_r(POPUP_R)));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(1.0));
    let (padding, height) = (WINDOW_PADDING, PANE_HEAD_H);
    let _inset = ui.push_style_var(StyleVar::WindowPadding(padding));
    let _header = ui.push_style_var(StyleVar::FramePadding([padding[0], (height - PANE_TITLE_SIZE) * 0.5]));
    // Centred on the main window every frame and never dragged
    // (docs/apps/studio/design-standards.md, "Views are anchored").
    if ui.is_popup_open(id) {
        #[cfg(feature = "native")]
        crate::ui::controls::anchored::centre_next_dialog(ui);
    }
    let popup = ui.begin_modal_popup_config(id).flags(flags | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_MOVE);
    let _modal = match open {
        Some(open) => popup.opened(open),
        None => popup,
    }.begin()?;

    Some(DialogSurface {
        _body: ui.push_font(regular),
        _density: density(ui, Density::Comfortable),
        _tips: tip_rounding(ui),
        _controls: ui.push_style_color(StyleColor::Border, CONTROL_BORDER),
        _modal,
        _frame: [_header, _inset, _border, _radius],
        _colours: [_edge, _active, _bar],
        _title,
    })
}

/// The popup look pushed while it lives: the overlay fill, the overlay
/// border ([`CONTROL_BORDER_HOVER`]), container radius and popup padding. Push it around a popup's
/// or a tooltip's Begin (the border colour is the controls' too, so not
/// around their rows).
pub fn popup_style(ui: &Ui) -> impl Drop + '_ {
    push_colour(StyleColor::PopupBg, POPUP);
    push_colour(StyleColor::Border, CONTROL_BORDER_HOVER);
    push_padding(dear_imgui_rs::sys::ImGuiStyleVar_WindowPadding, POPUP_PADDING);
    // SAFETY: on the UI thread's context; popped by `PopupStyle`'s drop.
    unsafe {
        dear_imgui_rs::sys::igPushStyleVar_Float(dear_imgui_rs::sys::ImGuiStyleVar_PopupRounding, container_r(POPUP_R));
    }
    PopupStyle(ui)
}

/// Inside a bar or strip window that pushed its own window padding (none
/// at the top and bottom), put [`WINDOW_PADDING`] back for what it opens:
/// a popup, a context menu or a tooltip reads the padding at its Begin.
/// Borderless children, the only children Studio draws, ignore it. Take
/// it first thing in the window's body; it pops when dropped.
pub fn popup_padding(ui: &Ui) -> impl Drop + '_ {
    ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding(WINDOW_PADDING))
}

/// The focus stroke of the text field being typed in, in whichever window
/// holds it: every `input_text` gets the search box's outline
/// ([`focus_ring`]) for as long as it has the keys, steady between the
/// caret's blinks and painted inside its frame, so focus moves neither its
/// width nor its text. Call once after the frame's last window has ended
/// (`ui::Studio::frame`), as [`float_edges`].
pub fn active_field_ring() {
    use dear_imgui_rs::sys;
    // SAFETY: as `float_edges`: reads the UI thread's context after every
    // window of the frame has ended and appends to the live draw list of
    // the active field's window before the frame is rendered; the clip
    // push is popped in turn.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return;
        }
        let g = &*ctx;
        let w = g.ActiveIdWindow;
        // A text field has the keys: the active item is the one the text
        // state edits, and activating it made it the nav item, whose rect
        // (kept each frame) is its frame.
        if g.ActiveId == 0 || g.InputTextState.ID != g.ActiveId || g.NavId != g.ActiveId {
            return;
        }
        if w.is_null() || !(*w).Active || (*w).Hidden || (*w).DrawList.is_null() {
            return;
        }
        let layer = g.NavLayer.clamp(0, 1) as usize;
        let (r, off) = ((*w).NavRectRel[layer], (*w).DC.CursorStartPos);
        let inset = FOCUS_RING_W * 0.5;
        let a = [r.Min.x + off.x + inset, r.Min.y + off.y + inset];
        let b = [r.Max.x + off.x - inset, r.Max.y + off.y - inset];
        if b[0] <= a[0] || b[1] <= a[1] {
            return;
        }
        // The menu bar's layer lies outside the inner clip.
        let clip = if layer == 0 { (*w).InnerClipRect } else { (*w).OuterRectClipped };
        let dl = Paint((*w).DrawList);
        sys::ImDrawList_PushClipRect(dl.0, clip.Min, clip.Max, false);
        dl.add_rect(a, b, ACCENT).rounding(control_r(CONTROL_R)).thickness(FOCUS_RING_W).build();
        sys::ImDrawList_PopClipRect(dl.0);
    }
}

/// Finish each popup, dialog and tooltip with its own bevel.
/// Draw after the last window ends so each edge stays above its contents.
pub fn float_edges() {
    use dear_imgui_rs::sys;
    let floating = sys::ImGuiWindowFlags_Tooltip | sys::ImGuiWindowFlags_Popup;
    // SAFETY: reads the UI thread's context after every window of the
    // frame has ended and appends to the live draw lists of its windows
    // before the frame is rendered; the clip push is popped in turn.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return;
        }
        let list = &(*ctx).Windows;
        for i in 0..list.Size.max(0) as usize {
            let w = *list.Data.add(i);
            if w.is_null() || !(*w).Active || (*w).Hidden || (*w).DrawList.is_null() {
                continue;
            }
            let flags = (*w).Flags;
            // A child window inside a popup is not a surface of its own;
            // a sub-menu (a child menu) is.
            let child = flags & sys::ImGuiWindowFlags_ChildWindow != 0 && flags & sys::ImGuiWindowFlags_ChildMenu == 0;
            if flags & floating == 0 || child {
                continue;
            }
            let (p, s) = ((*w).Pos, (*w).Size);
            let (a, b) = ([p.x, p.y], [p.x + s.x, p.y + s.y]);
            let dl = Paint((*w).DrawList);
            sys::ImDrawList_PushClipRectFullScreen(dl.0);
            let radius = if shape() == Shape::Default { 0.0 } else { (*w).WindowRounding };
            panel_edge(&dl, a, b, radius);
            sys::ImDrawList_PopClipRect(dl.0);
        }
    }
}

/// A tooltip shown again this soon after the last one went (seconds)
/// swaps in at once: moving along a row of tools reads each one's tip with
/// no second wait and no second fade.
pub const TOOLTIP_SWAP: f64 = 0.3;

/// How long a hover waits before its tooltip opens (seconds).
pub const TOOLTIP_DELAY: f32 = 0.4;

thread_local! {
    /// The ImGui time a tooltip was last on screen ([`fade_floating`]).
    static TIP_SHOWN: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Fade every popup and tooltip in as it opens: its vertices' alpha from 0
/// to 1 over [`ANIM_POPUP`], a popup (not a tooltip) also rising the last
/// [`ANIM_POPUP_RISE`] points into place. Keyed by the window's id, from
/// its first shown frame (an auto-sized popup's hidden measuring frame is
/// not drawn, so the fade starts where it lands). A tooltip within
/// [`TOOLTIP_SWAP`] of the last shows at once. Called after
/// [`float_edges`], so the bevel fades with its surface.
pub fn fade_floating() {
    use dear_imgui_rs::sys;
    let floating = sys::ImGuiWindowFlags_Tooltip | sys::ImGuiWindowFlags_Popup;
    // SAFETY: reads the UI thread's context after every window of the
    // frame has ended, and rewrites the alpha and height of vertices and
    // clip rects already in those windows' draw lists, before the frame is
    // rendered; nothing is added or removed.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return;
        }
        let now = (*ctx).Time;
        let recent = TIP_SHOWN.with(Cell::get).is_some_and(|at| now - at < TOOLTIP_SWAP);
        let list = &(*ctx).Windows;
        let mut tip_up = false;
        for i in 0..list.Size.max(0) as usize {
            let w = *list.Data.add(i);
            if w.is_null() || !(*w).Active || (*w).Hidden || (*w).DrawList.is_null() {
                continue;
            }
            let flags = (*w).Flags;
            let child = flags & sys::ImGuiWindowFlags_ChildWindow != 0 && flags & sys::ImGuiWindowFlags_ChildMenu == 0;
            if flags & floating == 0 || child {
                continue;
            }
            let tooltip = flags & sys::ImGuiWindowFlags_Tooltip != 0;
            tip_up |= tooltip;
            let rise = if tooltip && recent { 0.0 } else { ANIM_POPUP };
            let t = motion::fade_ui_current((*w).ID, rise);
            if t >= 1.0 {
                continue;
            }
            let ease = 1.0 - (1.0 - t).powi(3);
            let dy = if tooltip { 0.0 } else { (ANIM_POPUP_RISE * (1.0 - ease)).round() };
            let dl = (*w).DrawList;
            let vtx = &mut (*dl).VtxBuffer;
            for k in 0..vtx.Size.max(0) as usize {
                let v = &mut *vtx.Data.add(k);
                let a = ((v.col >> 24) as f32 * t).round() as u32;
                v.col = (v.col & 0x00FF_FFFF) | (a.min(255) << 24);
                v.pos.y += dy;
            }
            if dy != 0.0 {
                let cmds = &mut (*dl).CmdBuffer;
                for k in 0..cmds.Size.max(0) as usize {
                    let c = &mut *cmds.Data.add(k);
                    c.ClipRect.y += dy;
                    c.ClipRect.w += dy;
                }
            }
        }
        if tip_up {
            TIP_SHOWN.with(|c| c.set(Some(now)));
        }
    }
}

/// Pops what [`popup_style`] pushed.
struct PopupStyle<'a>(#[allow(dead_code)] &'a Ui);

impl Drop for PopupStyle<'_> {
    fn drop(&mut self) {
        pop_vars(2);
        pop_colours(2);
    }
}

pub mod motion;
#[cfg(feature = "native")]
pub mod type_glyph;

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
    pub const COMMAND: &str = "\u{e09a}";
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
    pub const PLAY: &str = "\u{e13c}";
    pub const STOP: &str = "\u{e167}";
    pub const SKIP_BACK: &str = "\u{e15f}";
    pub const SKIP_FORWARD: &str = "\u{e160}";
    // One glyph per meaning (docs/apps/studio/frame.md, "Surfaces and
    // controls"): the agent is sparkles everywhere, review is inbox.
    pub const SPARKLES: &str = "\u{e412}";
    pub const MAP_PLUS: &str = "\u{e63f}";
    pub const INBOX: &str = "\u{e0f7}";
    pub const PENCIL_RULER: &str = "\u{e4f1}";
    pub const IMAGE: &str = "\u{e0f6}";
    pub const PALETTE: &str = "\u{e1dd}";
    pub const SHIELD_CHECK: &str = "\u{e1ff}";
    /// Lucide's circle-check (check-circle).
    pub const CHECK_CIRCLE: &str = CHECK;
    /// Lucide's triangle-alert (alert-triangle).
    pub const ALERT_TRIANGLE: &str = "\u{e193}";
    pub const SEND: &str = "\u{e152}";
    /// Lucide's mouse-pointer-2.
    pub const POINTER: &str = "\u{e1c3}";
    pub const BINARY: &str = "\u{e1f2}";
    pub const DIFF: &str = "\u{e30c}";
    pub const BOOKMARK: &str = "\u{e060}";
    /// Lucide's bookmark-plus: mark the selection.
    pub const BOOKMARK_PLUS: &str = "\u{e27d}";
    pub const SCROLL: &str = "\u{e2ed}";
    pub const TERMINAL: &str = "\u{e181}";
    // The destinations of the document strip and the World rail, one
    // silhouette each (docs/apps/studio/design-standards.md, the Homes row).
    pub const CLAPPERBOARD: &str = "\u{e29b}";
    pub const GLASSES: &str = "\u{e20d}";
    /// Lucide's gamepad-2.
    pub const GAMEPAD: &str = "\u{e0df}";
    pub const GAUGE: &str = "\u{e1bf}";
    pub const BOXES: &str = "\u{e2d0}";
    pub const MONITOR_SMARTPHONE: &str = "\u{e3a2}";
    pub const FILM: &str = "\u{e0d0}";
    pub const LANGUAGES: &str = "\u{e0fe}";
    /// Lucide's type (a letterform).
    pub const TYPE: &str = "\u{e198}";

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

// Native only: these draw through the headless frame and read `scenario_edit`.
#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use scenario_edit::{BlockKind, layers::LayerId};

    /// A number box reads what is typed (decimal, or hex after `0x`),
    /// steps by one or ten with Shift, and scrubs from where the drag
    /// began, in whole steps for a whole number.
    #[test]
    fn a_number_box_types_steps_and_scrubs() {
        assert_eq!(parse_number(" 2.75 "), Some(2.75));
        assert_eq!(parse_number("-3"), Some(-3.0));
        assert_eq!(parse_number("0x1F"), Some(31.0));
        assert_eq!(parse_number("Mixed"), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!((number_step(true, false), number_step(false, false)), (1.0, -1.0));
        assert_eq!((number_step(true, true), number_step(false, true)), (10.0, -10.0));
        assert_eq!(scrub_value(5.0, 12.0, 0.2, true), 7.0);
        assert_eq!(scrub_value(5.0, -12.0, 0.2, true), 3.0);
        // The speed is an f32 (Dear ImGui's drag speed): 0.01 is f32-near.
        assert!((scrub_value(1.0, 10.0, 0.01, false) - 1.1).abs() < 1e-6);
    }

    #[test]
    fn counts_over_9999_are_grouped_and_ids_are_hidden() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(9999), "9999");
        assert_eq!(thousands(25_009), "25,009");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(hidden("find"), "##find");
        assert_eq!(hidden("##find"), "##find");
        assert_eq!(shown("All types###types"), "All types");
    }

    #[test]
    fn the_clear_matches_the_panes_bg() {
        let [r, _, _, a] = clear_colour(false);
        assert!((r - f64::from(BG[0])).abs() < 1e-6 && a == 1.0);
        // On an sRGB target the exact sRGB decode the renderer uses: its
        // linear segment at or below 0.04045, where the dark background
        // sits (8 / 255), and the power curve above it.
        let decode = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let [r, g, b, _] = clear_colour(true);
        for (got, v) in [(r, BG[0]), (g, BG[1]), (b, BG[2])] {
            assert!((got - decode(f64::from(v))).abs() < 1e-9, "{got} for {v}");
        }
        assert!(f64::from(BG[0]) <= 0.04045, "the background is in the linear segment");
        assert!((decode(0.5) - 0.214_041).abs() < 1e-6, "the power curve");
    }

    /// Dear ImGui's renderer blends in linear light, so a translucent
    /// colour lands about three times heavier than authored: every token
    /// that fills something is opaque, pre-mixed over its surface.
    #[test]
    fn fills_are_opaque_but_the_scrims() {
        let fills = [
            ("SELECT", SELECT), ("HOVER", HOVER), ("PRESS", PRESS),
            ("CONTROL_BORDER", CONTROL_BORDER), ("CONTROL_BORDER_RAISED", CONTROL_BORDER_RAISED),
            ("BOX_HOVER", BOX_HOVER), ("RULE", RULE), ("LINE_SOFT", LINE_SOFT),
            ("RULE_STRONG", RULE_STRONG), ("FOLD_HOVER", FOLD_HOVER), ("SELECT_HOVER", SELECT_HOVER),
            ("FILTER_MARK", FILTER_MARK), ("ACCENT_SOFT", ACCENT_SOFT),
            ("OK_SOFT", OK_SOFT), ("WARN_SOFT", WARN_SOFT), ("ERROR_SOFT", ERROR_SOFT),
            ("INFO_SOFT", INFO_SOFT), ("ACTIVITY_SOFT", ACTIVITY_SOFT),
            ("CARD_HEAD", CARD_HEAD), ("CARD_LIGHT", CARD_LIGHT), ("WELL_HOVER", WELL_HOVER),
            ("BYTES_NUMBER cell", bytes_cell(BYTES_NUMBER)),
        ];
        for (name, c) in fills {
            assert_eq!(c[3], 1.0, "{name} is translucent");
        }
        for s in [Surface::Chrome, Surface::Sidebar, Surface::Canvas, Surface::Card, Surface::Overlay] {
            for c in [s.fill(), s.hover(), s.press(), s.stripe()] {
                assert_eq!(c[3], 1.0, "{s:?}");
            }
        }
        for (c, v) in style_colours() {
            assert!(v[3] == 1.0 || v[3] == 0.0 || c == StyleColor::ModalWindowDimBg, "{c:?} has alpha {}", v[3]);
        }
    }

    /// Pin the four faces and the lighter face of the front pane.
    #[test]
    fn depth_steps_rise_from_chrome_to_controls() {
        let lum = |c: [f32; 4]| c[0] + c[1] + c[2];
        let steps = [CHROME, CANVAS, PANE, RAISED];
        assert_eq!(steps.map(bytes), [[16, 20, 26], [29, 35, 45], [40, 49, 62], [48, 58, 73]]);
        for pair in steps.windows(2) {
            assert!((0..3).all(|c| pair[0][c] < pair[1][c]), "{pair:?}");
        }
        assert_eq!(FRONT_PANE, premix(RAISED, PANE, 0.5));
        assert_eq!((BAR_BG, SIDEBAR, OVERLAY, CONTROL), (CHROME, PANE, FRONT_PANE, RAISED));
        for (a, b, min) in [(CHROME, CANVAS, 1.15), (CANVAS, PANE, 1.15), (PANE, CONTROL, 1.1), (WELL, CANVAS, 1.2)] {
            assert!(contrast(a, b) >= min, "{a:?} to {b:?}: {:.2}", contrast(a, b));
        }
        // Lines step up in strength.
        for pair in [LINE_SOFT, RULE, RULE_STRONG, CONTROL_BORDER_HOVER].windows(2) {
            assert!(lum(pair[0]) < lum(pair[1]), "{pair:?}");
        }
    }

    /// On every surface a row is lighter under the pointer than at rest and
    /// a press sits between the two; the guard sets the surface and puts it
    /// back.
    #[test]
    fn each_surface_has_its_hover_press_and_stripe() {
        let lum = |c: [f32; 4]| c[0] + c[1] + c[2];
        for s in [Surface::Chrome, Surface::Sidebar, Surface::Canvas, Surface::Card, Surface::Overlay] {
            assert!(lum(s.fill()) < lum(s.press()) && lum(s.press()) < lum(s.hover()), "{s:?}");
            assert!(lum(s.stripe()) >= lum(s.fill()) && lum(s.stripe()) < lum(s.hover()), "{s:?}");
        }
        assert_eq!((HOVER, PRESS), (Surface::Canvas.hover(), Surface::Canvas.press()));
        assert_eq!(bytes(Surface::Card.hover()), bytes(CARD_LIGHT));
        assert_eq!(current_surface(), Surface::Canvas);
        // The guard needs no frame: it only swaps the thread-local.
        let restore = SurfaceGuard { prev: SURFACE.with(|c| c.replace(Surface::Sidebar)) };
        assert_eq!(control_fill(false, true, false), Surface::Sidebar.hover());
        assert_eq!(control_fill(true, true, false), SELECT_HOVER, "selection is the same everywhere");
        drop(restore);
        assert_eq!(current_surface(), Surface::Canvas);
    }

    /// Every control is lighter under the pointer than at rest and darker
    /// held than hovered, so a press reads as a press.
    #[test]
    fn a_press_is_darker_than_its_hover() {
        let lum = |c: [f32; 4]| c[0] + c[1] + c[2];
        for face in [Face::Bare, Face::Raised, Face::Primary, Face::Well, Face::Field] {
            for selected in [false, true] {
                let fill = |hovered, held| face_colours(face, Press { selected, hovered, held }).0.unwrap_or(FLAT_BUTTON);
                let (rest, hover, held) = (fill(false, false), fill(true, false), fill(true, true));
                assert!(lum(held) < lum(hover), "{face:?} selected {selected}: held {held:?} hover {hover:?}");
                assert!(rest == FLAT_BUTTON || lum(rest) < lum(hover), "{face:?}: rest {rest:?} hover {hover:?}");
            }
        }
        // Raised faces and wells have a border that brightens under the pointer.
        for face in [Face::Raised, Face::Primary, Face::Well] {
            let border = |hovered| face_colours(face, Press { hovered, ..Press::default() }).1.unwrap();
            assert!(lum(border(false)) < lum(border(true)), "{face:?}");
        }
        assert_eq!(face_colours(Face::Bare, Press::default()), (None, None));
        assert_eq!(face_colours(Face::Field, Press::default()), (Some(RAISED), Some(CONTROL_BORDER)));
        assert!(face_colours(Face::Field, Press { hovered: true, ..Press::default() }).1.is_some());
    }

    fn bytes(c: [f32; 4]) -> [i32; 3] {
        [0, 1, 2].map(|i| (c[i] * 255.0).round() as i32)
    }

    /// WCAG 2 contrast ratio of two opaque sRGB colours.
    fn contrast(a: [f32; 4], b: [f32; 4]) -> f64 {
        fn lum(c: [f32; 4]) -> f64 {
            let lin = |v: f32| {
                let v = f64::from(v);
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
        }
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Text and the state colours stay AA where they are read
    /// (docs/apps/studio/design-standards.md, "Colour").
    #[test]
    fn palette_contrast() {
        let surfaces = [CHROME, SIDEBAR, CANVAS, CARD, WELL];
        for (name, c, min) in [("TEXT", TEXT, 11.0), ("DIM", DIM, 6.0), ("FAINT", FAINT, 4.5)] {
            for s in surfaces {
                let r = contrast(c, s);
                assert!(r >= min, "{name} is {r:.2} on {s:?}, under {min}");
            }
        }
        // Meta on an overlay or a raised control is DIM, FAINT being under 4.5 there.
        for s in [OVERLAY, CONTROL, CONTROL_HOVER] {
            assert!(contrast(DIM, s) >= 4.5, "DIM on {s:?}");
        }
        for (name, c) in [("ACCENT", ACCENT), ("OK", OK), ("WARN", WARN), ("ERROR", ERROR), ("INFO", INFO), ("ACTIVITY", ACTIVITY)] {
            for s in [CHROME, SIDEBAR, CANVAS, CARD] {
                let r = contrast(c, s);
                assert!(r >= 4.5, "{name} is {r:.2} on {s:?}");
            }
        }
        // Accent text on an overlay and on selection is the bright one.
        for s in [OVERLAY, SELECT, SELECT_PRESS] {
            assert!(contrast(ACCENT_BRIGHT, s) >= 5.0, "ACCENT_BRIGHT on {s:?}");
        }
        for colour in [DIM, TEXT] {
            for fill in [BG, CANVAS, HOVER, PRESS, SELECT, SELECT_HOVER, SELECT_PRESS, RAISED_PRESS, RAISED_HOVER, POPUP_HOVER] {
                assert!(contrast(colour, fill) >= 4.5, "{colour:?} on {fill:?}");
            }
        }
        // Text on any soft fill is TEXT.
        for soft in [OK_SOFT, WARN_SOFT, ERROR_SOFT, INFO_SOFT, ACTIVITY_SOFT, ACCENT_SOFT] {
            assert!(contrast(TEXT, soft) >= 9.0, "{soft:?}");
        }
        // The bytes inks are AA on the well, their cells keep TEXT digits.
        for ink in [BYTES_NUMBER, BYTES_CHOICE, BYTES_TEXT, BYTES_REFERENCE, BYTES_POINTER, BYTES_PAYLOAD, BYTES_PAD, BYTES_UNKNOWN] {
            assert!(contrast(ink, WELL) >= 4.5, "{ink:?} on WELL");
            assert!(contrast(TEXT, bytes_cell(ink)) >= 7.0, "TEXT on {ink:?}'s cell");
        }
    }

    /// The pre-mixed tints are the spec's (display sRGB, 32 % on the well).
    #[test]
    fn a_bytes_cell_is_its_ink_on_the_well() {
        for (ink, cell) in [
            (BYTES_NUMBER, [38, 57, 84]),
            (BYTES_CHOICE, [59, 48, 84]),
            (BYTES_TEXT, [37, 70, 57]),
            (BYTES_REFERENCE, [82, 58, 39]),
            (BYTES_POINTER, [78, 44, 53]),
            (BYTES_PAYLOAD, [48, 68, 75]),
            (BYTES_PAD, [46, 50, 57]),
            (BYTES_UNKNOWN, [70, 70, 43]),
        ] {
            let got = bytes(bytes_cell(ink));
            for i in 0..3 {
                assert!((got[i] - cell[i]).abs() <= 1, "{ink:?}: {got:?} not {cell:?}");
            }
        }
    }

    /// Surfaces are blue slate: blue the strongest channel, red the weakest.
    #[test]
    fn surfaces_and_lines_are_blue_slate() {
        for (name, c) in [
            ("BG", BG), ("CHROME", CHROME), ("SIDEBAR", SIDEBAR), ("CANVAS", CANVAS), ("CARD", CARD),
            ("CARD_HEAD", CARD_HEAD), ("WELL", WELL), ("OVERLAY", OVERLAY), ("CONTROL", CONTROL),
            ("LINE_SOFT", LINE_SOFT), ("RULE", RULE), ("RULE_STRONG", RULE_STRONG),
            ("CONTROL_BORDER_HOVER", CONTROL_BORDER_HOVER), ("TEXT", TEXT), ("DIM", DIM), ("FAINT", FAINT),
            ("HOVER", HOVER), ("PRESS", PRESS), ("VIEWPORT_BG", VIEWPORT_BG),
        ] {
            let [r, g, b] = bytes(c);
            assert!(r < g && g < b, "{name} {:?} is not blue slate", [r, g, b]);
        }
    }

    #[test]
    fn primary_actions_are_violet_and_legible() {
        for fill in [PRIMARY, PRIMARY_HOVER, PRIMARY_PRESS] {
            assert!(contrast(button_ink(ButtonKind::Primary, false, false), fill) >= 4.5);
            let [r, g, b] = bytes(fill);
            assert!(g < r && r < b && b - g > 100, "{fill:?} is not violet");
        }
        // PRIMARY is under 3:1 on the canvas, so its ACCENT border carries the edge.
        assert!(contrast(PRIMARY, CANVAS) > 2.5);
        assert!(contrast(ACCENT, CANVAS) >= 5.0);
        assert_eq!(face_colours(Face::Primary, Press::default()).1, Some(ACCENT));
        assert!(contrast(POPUP, CHROME) > 1.25);
    }

    #[test]
    fn persistent_selection_is_violet_and_apart_from_hover() {
        for fill in [SELECT, SELECT_HOVER, SELECT_PRESS] {
            let [r, g, b] = bytes(fill);
            assert!(g <= r && r < b && b - r >= 30, "{fill:?}");
            // The 2 pt bar is a line: 3:1.
            assert!(contrast(ACCENT, fill) >= 3.0);
        }
    }

    /// The eased faces land on each state's own colours at the ends of
    /// their eases: rest, hovered, held.
    #[test]
    fn eased_faces_meet_their_states_at_the_ends() {
        let near = |a: Option<[f32; 4]>, b: Option<[f32; 4]>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5),
            _ => false,
        };
        for face in [Face::Bare, Face::Raised, Face::Primary, Face::Well, Face::Field] {
            for selected in [false, true] {
                for (h, p, hovered, held) in [(0.0, 0.0, false, false), (1.0, 0.0, true, false), (1.0, 1.0, true, true)] {
                    let (fill, border) = eased_face(face, selected, h, p);
                    let (want_fill, want_border) = face_colours(face, Press { selected, hovered, held });
                    assert!(near(fill, want_fill), "{face:?} selected {selected} h {h} p {p}: {fill:?} vs {want_fill:?}");
                    assert!(near(border, want_border), "{face:?} border at h {h} p {p}");
                }
            }
        }
        // Half way from a clear rest the hover fill is the hover colour at
        // half alpha, not a darker colour.
        let (fill, _) = eased_face(Face::Bare, false, 0.5, 0.0);
        let hover = face_colours(Face::Bare, Press { hovered: true, ..Press::default() }).0.unwrap();
        assert!(near(fill, Some([hover[0], hover[1], hover[2], hover[3] * 0.5])));
    }

    #[test]
    fn command_surfaces_stay_clear_until_selected() {
        assert_eq!(bytes(ACCENT), [155, 138, 255]);
        assert!(contrast(BG, ACCENT) >= 7.0);
        for (hovered, held, normal, selected) in [
            (false, false, FLAT_BUTTON, SELECT),
            (true, false, HOVER, SELECT_HOVER),
            (true, true, PRESS, SELECT_PRESS),
        ] {
            assert_eq!(control_fill(false, hovered, held), normal);
            assert_eq!(button_ink(ButtonKind::Primary, hovered, held), PRIMARY_INK);
            assert_eq!(control_fill(true, hovered, held), selected);
        }
    }

    /// Display precision keeps significant small fractions and two
    /// decimals on ordinary values without a column of trailing zeros.
    #[test]
    fn tag_data_numbers_trim_only_display_zeros() {
        for (v, text) in [(0.0, "0"), (-0.0, "0"), (1.0, "1.00"), (0.38, "0.38"),
            (1.5, "1.50"), (0.001, "0.001"), (0.00001, "0.00001"), (10000.0, "10000")] {
            assert_eq!(sheet_float(v), text);
        }
    }

    /// Each density's frame padding makes 13 pt text its control height;
    /// Tag data has a 28 pt pitch. The bars are 32 and 34.
    #[test]
    fn densities_size_their_controls() {
        for (d, h, pitch) in [(Density::Comfortable, 26.0, 30.0), (Density::Form, 24.0, 28.0), (Density::Compact, 22.0, 26.0)] {
            let sp = d.space();
            assert_eq!(sp.control_h, h, "{d:?}");
            assert_eq!(FONT_SIZE + 2.0 * sp.frame_padding[1], h, "{d:?}");
            assert_eq!(sp.row_h + sp.item_spacing[1], pitch, "{d:?}");
            assert_eq!(sp.item_spacing, [8.0, 4.0]);
            assert_eq!(sp.item_inner_spacing, [4.0; 2]);
            assert_eq!(sp.cell_padding, [8.0, 4.0]);
        }
        assert_eq!(current_density(), Density::Comfortable);
        assert_eq!((BAR, STRIP_H, DRAWER_ROW), (32.0, 34.0, 36.0));
        assert_eq!(STRIP_INSET_X, 12.0);
        assert_eq!(STRIP_INSET_Y, 4.0);
    }

    #[test]
    fn section_and_page_gaps_include_the_preceding_item_spacing_once() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([640.0, 480.0], 1.0) else {
            return;
        };
        h.draw(|ui| {
            ui.window("Gaps###gap-test").size([420.0, 420.0], dear_imgui_rs::Condition::Always).build(|| {
                let origin = ui.cursor_screen_pos();
                section_gap(ui);
                assert_eq!(ui.cursor_screen_pos(), origin);
                for d in [Density::Comfortable, Density::Form, Density::Compact] {
                    let _density = density(ui, d);
                    ui.dummy([20.0, control_h()]);
                    let bottom = ui.item_rect_max()[1];
                    section_gap(ui);
                    assert_eq!(ui.cursor_screen_pos()[1] - bottom, 8.0, "{d:?}");
                    ui.dummy([20.0, control_h()]);
                    let bottom = ui.item_rect_max()[1];
                    gap_after_item(ui, PAGE_MARGIN);
                    assert_eq!(ui.cursor_screen_pos()[1] - bottom, 24.0, "{d:?}");
                    {
                        let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
                        ui.dummy([20.0, row_h()]);
                    }
                    let bottom = ui.item_rect_max()[1];
                    section_gap(ui);
                    assert_eq!(ui.cursor_screen_pos()[1] - bottom, 8.0, "flush {d:?}");
                    assert_eq!(ui.clone_style().item_spacing(), d.space().item_spacing);
                }
            });
        })
        .unwrap();
    }

    /// One rail: the World's tools, the tag library's strip, the Pose
    /// page's tools and the tag page's folded aside share a width, a tab,
    /// a pitch, an inset and a surface.
    #[test]
    fn every_rail_is_one_rail() {
        assert_eq!((RAIL_W, RAIL_ICON, RAIL_STEP, RAIL_INSET), (40.0, 32.0, 36.0, 4.0));
        assert_eq!(RAIL_BG, CHROME);
        assert_eq!(crate::app::frame::LibraryState::STRIP, RAIL_W, "the tag library's strip is a rail wide");
        assert_eq!(crate::ui::controls::dock::RAIL, RAIL_W, "a folded column is a rail wide");
        assert_eq!(crate::ui::frame::docking::RAIL_W, RAIL_W, "the World's tool rail");
        assert_eq!(crate::ui::tags::grid::RAIL_W, RAIL_W, "the tag page's folded aside");
    }

    /// Tag data keeps a line at rest and brightens it on hover or selection.
    #[test]
    fn tag_data_wells_are_square_with_a_persistent_line() {
        assert_eq!(FORM_R, 2.0);
        assert_eq!(form_well(false), (PANE, LINE));
        assert_eq!(form_well(true), (PANE, LINE_HOVER));
        let _selected = field_row(true);
        assert_eq!(form_well(false), (PANE, LINE_HOVER));
    }

    /// The canvas stands off the clear by more than a pane's own step.
    #[test]
    fn pane_stands_off_the_canvas() {
        let ([pr, pg, pb], [br, bg, bb]) = (bytes(CANVAS), bytes(BG));
        assert_eq!([pr - br, pg - bg, pb - bb], [21, 25, 31]);
    }

    /// Every primitive draws in a real frame without a draw-list or scope
    /// clash, and the labelled ones are items the probe sees. Skipped
    /// without a wgpu adapter.
    #[test]
    fn the_primitives_draw_in_a_frame() {
        let turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([800.0, 700.0], 1.0) else {
            return;
        };
        h.draw(|ui| {
            let window = ui.window("Theme###theme-test").size([780.0, 680.0], dear_imgui_rs::Condition::Always);
            window.build(|| {
                button(ui, "Run###t-primary", ButtonKind::Primary);
                ui.same_line();
                button(ui, "Apply###t-secondary", ButtonKind::Secondary);
                ui.same_line();
                button(ui, "Expand all###t-ghost", ButtonKind::Ghost);
                ui.same_line();
                button(ui, "Delete###t-danger", ButtonKind::Danger);
                ui.same_line();
                icon_button(ui, icon::MOVE, "t-move", "Move", true);
                if let Some(_list) = combo(ui, "##t-types", "All types", 120.0) {
                    ui.text("row");
                }
                field_button(ui, "t-enum", "Weapon", Trail::Chevron, 200.0);
                field_button(ui, "t-ref", "objects\\weapons\\battle_rifle", Trail::Ellipsis, 120.0);
                let mut on = true;
                checkbox(ui, "Shadows###t-check", &mut on);
                let mut text = String::from("rifle");
                search(ui, "t-search", "Search", &mut text, 200.0);
                let (mut f, mut i, mut x) = (1.5f32, 3i64, 0xABu64);
                number_f32(ui, "t-f", &mut f, 120.0, 0.1, 2);
                number_i64(ui, "t-i", &mut i, 120.0, 1.0, 0, 10);
                number_hex(ui, "t-x", &mut x, 120.0, 1);
                let mut v = [1.0f32, 2.0, 3.0];
                number_row_f32(ui, "t-pos", &mut v, 300.0, 0.1, 3, true);
                {
                    let _clip = tree_label_clip(ui, 200.0);
                    if let Some(_node) = tree_node(ui, "t-node", "Weapons", TreeNodeFlags::DEFAULT_OPEN) {
                        tree_row(ui, "t-row", TreeRow { depth: 1, selected: true, icon: Some((icon::SWORDS, ACCENT)), label: "battle_rifle", note: Some("weapon"), trailing: Some("3"), ..TreeRow::default() });
                    }
                }
                fold(ui, "Object###t-fold", true);
                fold_count(ui, "Flags###t-fold-count", 32, false);
                group_header(ui, "Shading");
                kv(ui, "Kind", "Weapon");
                kv_link(ui, "t-kv", "Tag", "objects\\weapons\\rifle\\battle_rifle\\battle_rifle");
                key_hint(ui, "Cmd+K", "Go to");
                {
                    let dl = ui.get_window_draw_list();
                    splitter_line(&dl, [10.0, 10.0], [10.0, 100.0], true, false);
                    chevron(&dl, [20.0, 20.0], Chevron::Left, 6.0, DIM);
                }
                {
                    let _popup = popup_style(ui);
                }
                crate::ui::controls::ghost(ui, "New chat", "t-ghost-control");
                crate::ui::controls::strip_rule(ui);
                crate::ui::controls::tab(ui, "ascension", "t-crumb-a", false);
                crate::ui::controls::crumb_separator(ui);
                crate::ui::controls::tab(ui, "battle_rifle", "t-crumb-b", true);
                empty_state_action(ui, icon::FILE, "No tag open", "Pick a tag in the Library to open it here.", "Open a tag");
                {
                    let _dense = density(ui, Density::Compact);
                    assert_eq!((control_h(), row_h()), (22.0, 22.0));
                    assert_eq!(ui.frame_height(), 22.0);
                    button(ui, "Apply###t-compact", ButtonKind::Secondary);
                    assert_eq!(ui.item_rect_size()[1], 22.0);
                }
                assert_eq!(control_h(), 26.0);
                assert_eq!(ui.frame_height(), 26.0);
            });
        })
        .unwrap();
        drop(turn);
        for label in ["Run###t-primary", "Apply###t-secondary", "Shadows###t-check", "Open a tag"] {
            assert!(
                h.scene.items.iter().any(|i| i.label.starts_with(label)),
                "no {label} in {:?}",
                h.scene.items
            );
        }
    }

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

    /// The glyphs the visual spec names (docs/apps/studio/frame.md,
    /// "Surfaces and controls") are in the cut, under their Lucide names.
    #[test]
    fn the_named_glyphs_are_in_the_cut() {
        let have = lucide_codepoints();
        let named = [
            ("sparkles", icon::SPARKLES), ("map", icon::MAP), ("map-plus", icon::MAP_PLUS),
            ("package", icon::PACKAGE), ("inbox", icon::INBOX), ("pencil-ruler", icon::PENCIL_RULER),
            ("image", icon::IMAGE), ("palette", icon::PALETTE), ("shield-check", icon::SHIELD_CHECK),
            ("check-circle", icon::CHECK_CIRCLE), ("alert-triangle", icon::ALERT_TRIANGLE),
            ("info", icon::INFO), ("x", icon::CLOSE), ("send", icon::SEND), ("square", icon::STOP),
            ("undo-2", icon::UNDO), ("eye", icon::EYE), ("mouse-pointer-2", icon::POINTER),
            ("binary", icon::BINARY), ("diff", icon::DIFF), ("scroll", icon::SCROLL),
            ("terminal", icon::TERMINAL), ("play", icon::PLAY), ("file", icon::FILE),
            ("search", icon::SEARCH), ("command", icon::COMMAND), ("hard-drive", icon::DRIVE),
        ];
        for (name, glyph) in named {
            let mut chars = glyph.chars();
            let c = chars.next().expect("a glyph") as u32;
            assert!(chars.next().is_none(), "{name}: one character");
            assert!(have.contains(&c), "{name} (U+{c:04X}) is not in lucide-subset.ttf");
        }
    }

    #[cfg(feature = "native")]
    #[test]
    fn device_marks_are_in_their_own_font() {
        use ab_glyph::{Font, FontRef};
        let face = FontRef::try_from_slice(DEVICE_MARKS).expect("bundled device marks");
        for mark in [DeviceMark::Apple, DeviceMark::Meta, DeviceMark::Xbox] {
            assert_ne!(face.glyph_id(mark.glyph()).0, 0, "missing U+{:04X}", mark as u32);
        }
    }

    /// Medium and SemiBold are the same cut as Regular, so what
    /// `missing_glyphs` finds in Regular holds for every Inter face.
    #[cfg(feature = "native")]
    #[test]
    fn the_inter_faces_cover_the_same_characters() {
        use ab_glyph::{Font, FontRef};
        let regular = FontRef::try_from_slice(INTER_REGULAR).expect("bundled Inter Regular");
        for (name, bytes) in [("Medium", INTER_MEDIUM), ("SemiBold", INTER_SEMIBOLD)] {
            let face = FontRef::try_from_slice(bytes).expect("bundled Inter face");
            for c in (0u32..=0xFFFF).filter_map(char::from_u32) {
                assert_eq!(regular.glyph_id(c).0 != 0, face.glyph_id(c).0 != 0, "{name}: U+{:04X}", c as u32);
            }
        }
    }

    /// Every label the copy rules give reads in Inter and the icons: no
    /// character falls back to Dear ImGui's "?".
    #[cfg(feature = "native")]
    #[test]
    fn the_copy_labels_have_their_glyphs() {
        for label in [
            "UI screens", "New from this", "No scenario open", "Saving to scratch", "No game running",
            "Reading the disc", "3 of 30 maps", "11 unnamed fields", "15,021 triangles",
            "Check for problems", "Open a scenario\u{2026}", "This package\u{2019}s file is missing",
            "Find it\u{2026}", "Welcome to ick", "My maps \u{b7} block-out", "Dec 4",
            "Try \u{201c}Block out a courtyard and play it\u{201d}.", "Building Courtyard 42%",
            // The key marks of a shortcut (Cmd, Option, Shift, Control, Return).
            "\u{2318}F finds a field", "\u{2325}\u{21e7}\u{2303}\u{21a9}\u{232b}\u{23ce}",
        ] {
            assert!(missing_glyphs(label).is_empty(), "{label}: {:?}", missing_glyphs(label));
        }
        // Every key the tag page writes (`ui::tags::keys`), on its words.
        for key in crate::ui::tags::keys::TAG_PAGE {
            let tip = crate::ui::tags::keys::tip(key.words, key.id);
            assert!(missing_glyphs(&tip).is_empty(), "{tip}: {:?}", missing_glyphs(&tip));
        }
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
        ] {
            assert!(requested(c), "U+{c:04X} is not requested");
        }
        // Box drawing and the rest are JetBrains Mono's own.
        for c in ['a' as u32, 0x4E16, 0x2500, 0x2588, 0x2192] {
            assert!(!requested(c), "U+{c:04X} is requested from the symbol font");
        }
    }

    /// The terminal's fonts, read through their cmaps, draw the glyphs a
    /// prompt and a TUI frame use: JetBrains Mono for box drawing, blocks,
    /// arrows and shapes, the symbol cut for the private-use icons.
    #[cfg(feature = "native")]
    #[test]
    fn the_terminal_fonts_have_the_frame_and_prompt_glyphs() {
        use ab_glyph::{Font, FontRef};
        let mono = FontRef::try_from_slice(MONO).expect("bundled JetBrains Mono");
        let symbols = FontRef::try_from_slice(SYMBOLS).expect("bundled symbol cut");
        let has = |font: &FontRef<'_>, c: u32| font.glyph_id(char::from_u32(c).unwrap()).0 != 0;
        for c in [0x2500, 0x2502, 0x256D, 0x2570, 0x2588, 0x2192, 0x25CF] {
            assert!(has(&mono, c), "U+{c:04X} is not in JetBrains Mono");
        }
        for c in [0xE0A0, 0xE0B0, 0xF015, 0xF07B] {
            assert!(has(&mono, c) || has(&symbols, c), "U+{c:04X} is in neither terminal font");
        }
        // The cut holds the private-use rows only.
        assert!(!has(&symbols, 0x2500) && !has(&symbols, 'a' as u32));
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

#[cfg(all(test, feature = "native"))]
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
            let (glyph, _) = type_glyph::tag(g);
            let mut chars = glyph.chars();
            let c = chars.next().expect("a glyph") as u32;
            assert!(chars.next().is_none(), "{g}: one character");
            assert!(loaded.contains(&c), "{g}: U+{c:04X} is not in the Lucide subset");
        }
        assert_eq!(type_glyph::tag(map::FourCC(*b"weap")).0, icon::SWORDS);
    }
}

/// The model editor's canvas (`ui::model_edit`): Blender-like greys, the
/// selection orange and the hint yellow.
pub mod model_canvas {
    pub const CANVAS: [f32; 4] = [0.098, 0.098, 0.098, 1.0];
    pub const SURFACE: [f32; 3] = [0.72, 0.72, 0.72];
    pub const EDGE: [f32; 4] = [0.05, 0.05, 0.05, 0.6];
    pub const WIRE: [f32; 4] = [0.72, 0.72, 0.72, 0.9];
    pub const DOT: [f32; 4] = [0.05, 0.05, 0.05, 0.9];
    pub const SELECTED: [f32; 4] = [1.0, 0.6, 0.1, 1.0];
    pub const SELECTED_FACE: [f32; 4] = [1.0, 0.6, 0.1, 0.3];
    pub const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.8];
    pub const HINT: [f32; 4] = [1.0, 0.85, 0.2, 1.0];
    pub const LABEL: [f32; 4] = [0.93, 0.93, 0.93, 1.0];
}

/// The texture editor's transparency checker (`ui::textures`).
pub const CHECKER_DARK: [f32; 4] = CANVAS;
pub const CHECKER_LIGHT: [f32; 4] = CARD_HEAD;
/// The texture editor's pixel grid (`ui::textures`).
pub const PIXEL_GRID: [f32; 4] = [1.0, 1.0, 1.0, 0.10];
/// The texture editor's tiled-view seams (`ui::textures`).
pub const TILE_EDGE: [f32; 4] = [1.0, 1.0, 1.0, 0.35];

// ---- Visual tools (docs/apps/studio/design-standards.md, "Visual tools") ----

pub mod tool_glyph;

/// A value bar's fill at rest, under the pointer and while dragged.
pub const VALUE_FILL: [f32; 4] = PRIMARY;
pub const VALUE_FILL_HOVER: [f32; 4] = PRIMARY_HOVER;
pub const VALUE_FILL_DRAG: [f32; 4] = ACCENT;

/// Geometry kinds: one look each wherever geometry is hovered, selected
/// or edited (the outline, the face highlight, the badge and the label).
/// Visual is the edit-mode orange, collision the collision glyph's purple.
pub mod geo {
    pub const VISUAL: [f32; 4] = [1.0, 0.6, 0.1, 1.0];
    pub const VISUAL_FACE: [f32; 4] = [1.0, 0.6, 0.1, 0.3];
    pub const COLLISION: [f32; 4] = [0.8, 0.475, 0.655, 1.0];
    pub const COLLISION_FACE: [f32; 4] = [0.8, 0.475, 0.655, 0.3];
    /// Collision drawn over the render mesh: its wire.
    pub const COLLISION_WIRE: [f32; 4] = [0.8, 0.475, 0.655, 0.75];
    /// The ink of a badge's text on its kind's colour.
    pub const BADGE_INK: [f32; 4] = [0.08, 0.08, 0.1, 1.0];
}

/// The sky over a day, for the time bar and the preset tiles: the zenith
/// and the horizon at midnight, dawn, noon and dusk.
pub mod sky {
    pub const NIGHT: [[f32; 4]; 2] = [[0.035, 0.05, 0.11, 1.0], [0.07, 0.10, 0.20, 1.0]];
    pub const DAWN: [[f32; 4]; 2] = [[0.22, 0.30, 0.52, 1.0], [0.96, 0.62, 0.42, 1.0]];
    pub const NOON: [[f32; 4]; 2] = [[0.20, 0.44, 0.84, 1.0], [0.62, 0.80, 0.96, 1.0]];
    pub const DUSK: [[f32; 4]; 2] = [[0.20, 0.18, 0.42, 1.0], [0.95, 0.45, 0.30, 1.0]];
    pub const SUN: [f32; 4] = [1.0, 0.86, 0.42, 1.0];
    pub const MOON: [f32; 4] = [0.82, 0.86, 0.95, 1.0];
    pub const CLOUD: [f32; 4] = [0.94, 0.95, 0.97, 0.9];
    pub const GROUND: [f32; 4] = [0.11, 0.12, 0.13, 1.0];
    /// The ball's lit and shaded sides.
    pub const BALL_LIT: [f32; 4] = [0.36, 0.37, 0.39, 1.0];
    pub const BALL_SHADE: [f32; 4] = [0.15, 0.15, 0.16, 1.0];

    fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    }

    /// The sky's zenith and horizon at `time`, a fraction of the day (0
    /// and 1 midnight, 0.25 dawn, 0.5 noon, 0.75 dusk).
    pub fn at(time: f32) -> [[f32; 4]; 2] {
        let t = time.rem_euclid(1.0) * 4.0;
        let stops = [NIGHT, DAWN, NOON, DUSK, NIGHT];
        let i = (t.floor() as usize).min(3);
        let f = t - i as f32;
        [mix(stops[i][0], stops[i + 1][0], f), mix(stops[i][1], stops[i + 1][1], f)]
    }

    /// How high the sun stands at `time`: 1 at noon, 0 at dawn and dusk,
    /// -1 at midnight.
    pub fn sun_height(time: f32) -> f32 {
        -(time.rem_euclid(1.0) * std::f32::consts::TAU).cos()
    }
}

/// Pops a [`Paint::clip`] on drop.
pub(crate) struct PaintClip<'a>(&'a Paint);

impl Drop for PaintClip<'_> {
    fn drop(&mut self) {
        // SAFETY: pops the clip pushed by `Paint::clip` on the same list.
        unsafe { dear_imgui_rs::sys::ImDrawList_PopClipRect(self.0.0) };
    }
}

impl Paint {
    /// A filled convex shape.
    pub(crate) fn add_poly(&self, points: &[[f32; 2]], colour: [f32; 4]) {
        let pts: Vec<_> = points.iter().map(|&p| v2(p)).collect();
        // SAFETY: draws on the frame's live draw list; `pts` outlives the call.
        unsafe {
            dear_imgui_rs::sys::ImDrawList_AddConvexPolyFilled(self.0, pts.as_ptr(), pts.len() as i32, u32_colour(colour), 0);
        }
    }

    /// A rectangle filled with one colour at each corner: top left, top
    /// right, bottom right, bottom left.
    pub(crate) fn add_gradient(&self, a: [f32; 2], b: [f32; 2], corners: [[f32; 4]; 4]) {
        let [tl, tr, br, bl] = corners.map(u32_colour);
        // SAFETY: draws on the frame's live draw list.
        unsafe { dear_imgui_rs::sys::ImDrawList_AddRectFilledMultiColor(self.0, v2(a), v2(b), tl, tr, br, bl) };
    }

    /// A stroked arc from `from` to `to` radians (0 is +x, clockwise on
    /// screen); a full turn is a ring.
    pub(crate) fn add_arc(&self, centre: [f32; 2], radius: f32, from: f32, to: f32, colour: [f32; 4], thickness: f32) {
        // SAFETY: builds and strokes a path on the frame's live draw list.
        unsafe {
            dear_imgui_rs::sys::ImDrawList_PathClear(self.0);
            dear_imgui_rs::sys::ImDrawList_PathArcTo(self.0, v2(centre), radius, from, to, 0);
            dear_imgui_rs::sys::ImDrawList_PathStroke(self.0, u32_colour(colour), thickness, 0);
        }
    }

    /// Clip what is drawn to `a`..`b` (within the current clip) while the
    /// guard lives.
    pub(crate) fn clip(&self, a: [f32; 2], b: [f32; 2]) -> PaintClip<'_> {
        // SAFETY: pushes a clip on the frame's live draw list; the guard pops it.
        unsafe { dear_imgui_rs::sys::ImDrawList_PushClipRect(self.0, v2(a), v2(b), true) };
        PaintClip(self)
    }
}

/// What a [`value_bar`] shows and how far it runs.
#[derive(Clone, Copy, Debug)]
pub struct ValueBar<'a> {
    /// The short name drawn inside the bar ("" for none).
    pub label: &'a str,
    pub lo: f32,
    pub hi: f32,
    pub decimals: usize,
    /// The unit after the number in the hint ("" for none).
    pub unit: &'a str,
}

/// The fraction of a bar `v` fills between `lo` and `hi`.
pub fn bar_fraction(v: f32, lo: f32, hi: f32) -> f32 {
    if hi <= lo || !v.is_finite() {
        return 0.0;
    }
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// The number a visual control hints: `decimals` places and its unit.
pub fn hint_number(v: f32, decimals: usize, unit: &str) -> String {
    if unit.is_empty() { format!("{v:.decimals$}") } else { format!("{v:.decimals$} {unit}") }
}

/// Where a value control's track ends and its number's well begins, in a
/// control spanning `x0`..`x1`: the well is as wide as the widest number
/// `bar` can show (its ends and the `number_w` shown now), so the track
/// does not jitter as the value moves. The track keeps at least half the
/// control.
fn value_well_left(ui: &Ui, x0: f32, x1: f32, number_w: f32, bar: Option<&ValueBar<'_>>) -> f32 {
    let widest = bar.map_or(number_w, |b| {
        [b.lo, b.hi].iter().map(|&e| ui.calc_text_size(hint_number(e, b.decimals, b.unit))[0]).fold(number_w, f32::max)
    });
    value_track_end(x0, x1, widest)
}

/// The end of a value control's track before a well for a number
/// `widest` points wide with the control inset on both sides. The track keeps at least half the width.
fn value_track_end(x0: f32, x1: f32, widest: f32) -> f32 {
    (x1 - widest - 2.0 * GAP).max(x0 + (x1 - x0) * 0.5).round()
}

/// A slider `width` wide with its value beside the track rather than on
/// it: the track and thumb carry no text, the value sits in the text
/// colour in a fixed well at the right (as wide as `lo` or `hi` shown to
/// `decimals` places), and the label's visible part follows the well.
/// A ctrl-click types an exact value. Whether the value changed.
pub fn slider_f32(ui: &Ui, label: &str, v: &mut f32, lo: f32, hi: f32, decimals: usize, width: f32) -> bool {
    let id = format!("##{label}");
    let cid = CString::new(id.as_str()).unwrap_or_default();
    // SAFETY: hashes the id on the current window's ID stack, as the
    // slider does, and reads whether that item is a text input.
    let typing = unsafe { dear_imgui_rs::sys::igTempInputIsActive(dear_imgui_rs::sys::igGetID_Str(cid.as_ptr())) };
    let widest = [lo, hi, *v].iter().map(|&e| ui.calc_text_size(format!("{e:.decimals$}"))[0]).fold(0.0, f32::max);
    let gap = space().item_spacing[0];
    let well_w = widest + 2.0 * GAP;
    let track_w = (width - well_w - gap).max(width * 0.5).max(24.0);
    let format = format!("%.{decimals}f");
    ui.set_next_item_width(track_w);
    if !typing {
        push_colour(StyleColor::Text, HIDDEN_TEXT);
    }
    let changed = {
        let slider = ui.slider_config(id.as_str(), lo, hi);
        match NumericFormat::new(format.as_str()) {
            Ok(f) => slider.display_format(f).build(v),
            Err(_) => slider.build(v),
        }
    };
    if !typing {
        pop_colours(1);
    }
    let [_, y0] = ui.item_rect_min();
    let h = ui.item_rect_size()[1];
    ui.same_line_with_spacing(0.0, gap);
    let [x, _] = ui.cursor_screen_pos();
    let number = format!("{:.decimals$}", *v);
    let number_w = ui.calc_text_size(&number)[0];
    {
        let dl = paint();
        dl.add_rect([x, y0], [x + well_w, y0 + h], ink(INPUT)).rounding(control_r(CONTROL_R)).filled(true).build();
        dl.add_text([x + well_w - GAP - number_w, text_top(ui, y0, h)], ink(TEXT), number);
    }
    ui.dummy([well_w, h]);
    let visible = shown(label);
    if !visible.is_empty() {
        ui.same_line_with_spacing(0.0, gap);
        ui.align_text_to_frame_padding();
        ui.text(visible);
    }
    changed
}

/// A value set by dragging (design-standards.md, "Visual tools", rule 1):
/// a bar `width` wide whose fill is the value between `lo` and `hi`, its
/// short label inside. Drag along it to change the value; the number
/// shows in the text colour in its own well at the right, which the fill
/// never runs under; a double-click types an exact value. Whether the
/// value changed.
pub fn value_bar(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>) -> bool {
    value_bar_shown(ui, id, v, width, bar, None)
}

/// Common drag and exact input for the full bar and the short Transform fields.
/// Returns whether the value changed and whether the text input owns the field.
fn bar_input(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>) -> (bool, bool) {
    let span = (bar.hi - bar.lo).max(f32::EPSILON);
    let format = format!("%.{}f", bar.decimals);
    let label = hidden(id).into_owned();
    let cid = CString::new(label.as_str()).unwrap_or_default();
    // SAFETY: hashes the label on the current window's ID stack, as the
    // drag does, and reads whether that item is a text input.
    let typing = unsafe { dear_imgui_rs::sys::igTempInputIsActive(dear_imgui_rs::sys::igGetID_Str(cid.as_ptr())) };
    ui.set_next_item_width(width.max(1.0));
    if !typing {
        push_colour(StyleColor::Text, HIDDEN_TEXT);
    }
    let changed = {
        let drag = Drag::<f32, _>::new(label.as_str()).speed(span / width.max(40.0)).range(bar.lo, bar.hi);
        match NumericFormat::new(format.as_str()) {
            Ok(f) => drag.display_format(f).build(ui, v),
            Err(_) => drag.build(ui, v),
        }
    };
    if !typing {
        pop_colours(1);
    }
    #[cfg(feature = "native")]
    crate::probe::label_last_item(&format!("{}{label}", bar.label));
    if changed && v.is_finite() {
        *v = v.clamp(bar.lo, bar.hi);
    }
    // SAFETY: as above.
    let typing = unsafe { dear_imgui_rs::sys::igTempInputIsActive(dear_imgui_rs::sys::igGetID_Str(cid.as_ptr())) };
    if typing {
        focus_ring(ui);
    }
    (changed, typing)
}

/// A Transform number gets the whole well. Its track runs along the foot,
/// clear of the digits and of the separate axis gutter.
pub(crate) fn axis_bar(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>, mixed: bool) -> bool {
    let (changed, typing) = bar_input(ui, id, v, width, bar);
    if typing {
        return changed;
    }
    let (active, hovered) = (ui.is_item_active(), ui.is_item_hovered());
    let [x, y] = ui.item_rect_min();
    let [right, bottom] = ui.item_rect_max();
    let dl = paint();
    let fill = if active { VALUE_FILL_DRAG } else if hovered { VALUE_FILL_HOVER } else { VALUE_FILL };
    let number = if mixed { "Mixed".into() } else { hint_number(*v, bar.decimals, bar.unit) };
    let w = ui.calc_text_size(&number)[0];
    dl.add_text([(x + (right - x - w) * 0.5).round(), text_top(ui, y, bottom - y)], ink(TEXT), number);
    if !mixed {
        let end = x + 1.0 + (right - x - 2.0) * bar_fraction(*v, bar.lo, bar.hi);
        dl.add_rect([x + 1.0, bottom - 3.0], [end, bottom - 1.0], ink(fill)).rounding(pill_r(0.0, 2.0)).filled(true).build();
    }
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
    }
    if active {
        focus_ring(ui);
    }
    changed
}

/// [`value_bar`] whose number is `shown`, for a value the bar moves through
/// a scale (a distance dragged as its power of ten, shown in km).
pub fn value_bar_shown(ui: &Ui, id: &str, v: &mut f32, width: f32, bar: ValueBar<'_>, shown: Option<&str>) -> bool {
    let (changed, typing) = bar_input(ui, id, v, width, bar);
    if typing {
        return changed;
    }
    let active = ui.is_item_active();
    let hovered = ui.is_item_hovered();
    let [x0, y0] = ui.item_rect_min();
    let [x1, y1] = ui.item_rect_max();
    let dl = paint();
    let fill = if active { VALUE_FILL_DRAG } else if hovered { VALUE_FILL_HOVER } else { VALUE_FILL };
    // The value is always there: a slider is its label and its number.
    let number = shown.map_or_else(|| hint_number(*v, bar.decimals, bar.unit), str::to_owned);
    let number_w = ui.calc_text_size(&number)[0];
    let track_x1 = value_well_left(ui, x0, x1, number_w, if shown.is_some() { None } else { Some(&bar) });
    let frac = bar_fraction(*v, bar.lo, bar.hi);
    let right = x0 + 1.0 + (track_x1 - x0 - 1.0) * frac;
    if right > x0 + 1.5 {
        let _clip = dl.clip([x0, y0], [right, y1]);
        dl.add_rect([x0 + 1.0, y0 + 1.0], [x1 - 1.0, y1 - 1.0], ink(fill)).rounding((control_r(CONTROL_R) - 1.0).max(0.0)).filled(true).build();
    }
    if track_x1 < x1 - 1.0 {
        dl.add_line([track_x1 + 0.5, y0 + 3.0], [track_x1 + 0.5, y1 - 3.0], ink(RULE)).build();
    }
    if active || hovered {
        // The handle: where a drag takes hold.
        dl.add_line([right, y0 + 3.0], [right, y1 - 3.0], ink(if active { ACCENT } else { DIM })).thickness(2.0).build();
    }
    let top = text_top(ui, y0, y1 - y0);
    let label_room = track_x1 - x0 - 2.0 * GAP;
    if !bar.label.is_empty() && label_room > 12.0 {
        let text = fit(ui, bar.label, label_room);
        dl.add_text([x0 + GAP, top], ink(if active || hovered { TEXT } else { DIM }), text);
    }
    dl.add_text([x1 - GAP - number_w, top], ink(TEXT), number);
    drop(dl);
    if hovered {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
    }
    if active {
        focus_ring(ui);
    }
    changed
}

// ---- Canvas colours of the visual tools' drawings ----

/// A hairline border of a picture or a thumbnail at rest.
pub const HAIRLINE: [f32; 4] = [1.0, 1.0, 1.0, 0.08];
/// A drawing's soft guide line, and a stronger one.
pub const GUIDE_SOFT: [f32; 4] = [1.0, 1.0, 1.0, 0.12];
pub const GUIDE_STRONG: [f32; 4] = [1.0, 1.0, 1.0, 0.45];
/// A handle in a drawing (the wind arrow) at rest, and the ring that
/// keeps it legible over a bright picture.
pub const HANDLE_WARM: [f32; 4] = [0.95, 0.85, 0.5, 0.9];
pub const HANDLE_SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.6];
/// The 3D axes' x, y and z in a stage drawing.
pub const AXIS_X: [f32; 4] = [0.85, 0.35, 0.35, 1.0];
pub const AXIS_Y: [f32; 4] = [0.45, 0.8, 0.45, 1.0];
pub const AXIS_Z: [f32; 4] = [0.4, 0.55, 0.95, 1.0];
/// The flare editor's dome picture and its schematic stage, and the
/// light's centre (a point of light, or the image drawn at full colour).
pub const DOME_SKY: [f32; 4] = [0.03, 0.04, 0.07, 1.0];
pub const STAGE_BG: [f32; 4] = STAGE;
pub const LIGHT_POINT: [f32; 4] = [1.0, 1.0, 0.9, 1.0];
pub const IMAGE_FULL: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// The cinematic timeline's kinds: travel and animation, sound, a live
/// take, and the ink on a bright fill.
pub const TIMELINE_VIOLET: [f32; 4] = [0.70, 0.60, 0.95, 1.0];
pub const TIMELINE_TEAL: [f32; 4] = [0.45, 0.82, 0.82, 1.0];
pub const TIMELINE_LIVE: [f32; 4] = [0.95, 0.30, 0.30, 1.0];
pub const TIMELINE_INK: [f32; 4] = [0.08, 0.08, 0.09, 1.0];
/// The cinematic timeline's markers.
pub const TIMELINE_MARKER: [f32; 4] = [0.96, 0.64, 0.30, 1.0];

/// The bytes view's eight roles: the legend swatch and a selected cell in
/// the ink, a cell of the role in [`bytes_cell`] of it. Each ink is 4.5:1 or
/// more on [`WELL`].
pub const BYTES_NUMBER: [f32; 4] = rgb(92, 143, 219);
pub const BYTES_CHOICE: [f32; 4] = rgb(158, 115, 217);
pub const BYTES_TEXT: [f32; 4] = rgb(89, 184, 133);
pub const BYTES_REFERENCE: [f32; 4] = rgb(230, 148, 77);
pub const BYTES_POINTER: [f32; 4] = rgb(217, 102, 121);
pub const BYTES_PAYLOAD: [f32; 4] = rgb(122, 179, 189);
pub const BYTES_PAD: [f32; 4] = rgb(116, 124, 136);
pub const BYTES_UNKNOWN: [f32; 4] = rgb(191, 184, 89);

/// `over` at `alpha` on the opaque `under`, pre-mixed in display sRGB as
/// the spec's tints are (the renderer would blend a translucent one in
/// linear light, three times heavier).
pub const fn premix(over: [f32; 4], under: [f32; 4], alpha: f32) -> [f32; 4] {
    [
        under[0] + (over[0] - under[0]) * alpha,
        under[1] + (over[1] - under[1]) * alpha,
        under[2] + (over[2] - under[2]) * alpha,
        1.0,
    ]
}

/// A hex cell's tint for a role's ink: the ink at 32 % on [`WELL`], with
/// [`TEXT`] digits on it.
pub const fn bytes_cell(ink: [f32; 4]) -> [f32; 4] {
    premix(ink, WELL, 0.32)
}

// ---- Canvas colours of the texture and physics editors ----

/// The texture editor's channel keys (red, green, blue, alpha).
pub const CHANNEL_R: [f32; 4] = [0.91, 0.38, 0.35, 1.0];
pub const CHANNEL_G: [f32; 4] = [0.45, 0.80, 0.45, 1.0];
pub const CHANNEL_B: [f32; 4] = [0.42, 0.62, 0.96, 1.0];
pub const CHANNEL_A: [f32; 4] = [0.80, 0.80, 0.80, 1.0];
/// Black and white as drawn ink on a canvas (a swatch, a pixel's contrast).
pub const PURE_BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
pub const PURE_WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// The texture editor's marks (a seam, a selection, a guide).
pub const MARK_RED: [f32; 4] = [1.0, 0.2, 0.2, 1.0];
pub const MARK_YELLOW: [f32; 4] = [1.0, 0.9, 0.2, 1.0];
pub const MARK_GREEN: [f32; 4] = [0.2, 0.85, 0.3, 1.0];
pub const MARK_CYAN: [f32; 4] = [0.2, 0.85, 0.9, 1.0];
/// The texture editor's Hue sweep stops after the marks, and a faint guide.
pub const HUE_BLUE: [f32; 4] = [0.25, 0.35, 1.0, 1.0];
pub const HUE_MAGENTA: [f32; 4] = [0.9, 0.3, 0.9, 1.0];
pub const GUIDE_FAINT: [f32; 4] = [0.85, 0.85, 0.85, 0.18];
/// The physics editor's body fill, and lit.
pub const PHYSICS_BODY: [f32; 4] = [0.62, 0.62, 0.64, 1.0];
pub const PHYSICS_LIT: [f32; 4] = [0.85, 0.85, 0.88, 1.0];

#[cfg(test)]
mod visual_tool_tests {
    use super::*;

    #[test]
    fn a_bar_fills_by_its_value_and_never_past_its_ends() {
        assert_eq!(bar_fraction(0.5, 0.0, 1.0), 0.5);
        assert_eq!(bar_fraction(-3.0, 0.0, 1.0), 0.0);
        assert_eq!(bar_fraction(9.0, 0.0, 1.0), 1.0);
        assert_eq!(bar_fraction(1.0, 1.0, 1.0), 0.0);
        assert_eq!(bar_fraction(f32::NAN, 0.0, 1.0), 0.0);
    }

    #[test]
    fn a_hint_has_its_places_and_unit() {
        assert_eq!(hint_number(0.5, 2, ""), "0.50");
        assert_eq!(hint_number(30.0, 0, "deg"), "30 deg");
    }

    #[test]
    fn a_key_is_cut_before_its_last_component() {
        assert_eq!(key_tail("ge_territories_territory_3"), Some(24));
        assert_eq!(&"ge_territories_territory_3"[24..], "_3");
        assert_eq!(key_tail("ui.menu.back").map(|i| &"ui.menu.back"[i..]), Some(".back"));
        assert_eq!(key_tail("name"), None);
        assert_eq!(key_tail("_lead"), None);
    }

    #[test]
    fn a_value_keeps_its_own_well_beside_the_track() {
        // A 40-point number in a 200-point bar: the track ends 56 short.
        assert_eq!(value_track_end(0.0, 200.0, 40.0), 144.0);
        // A narrow bar keeps half its width for the track.
        assert_eq!(value_track_end(0.0, 60.0, 40.0), 30.0);
    }

    #[test]
    fn the_sky_runs_night_dawn_noon_dusk_night() {
        assert_eq!(sky::at(0.0), sky::NIGHT);
        assert_eq!(sky::at(0.25), sky::DAWN);
        assert_eq!(sky::at(0.5), sky::NOON);
        assert_eq!(sky::at(0.75), sky::DUSK);
        assert_eq!(sky::at(1.0), sky::NIGHT);
        assert!(sky::sun_height(0.5) > 0.99 && sky::sun_height(0.0) < -0.99);
        assert!(sky::sun_height(0.25).abs() < 1e-3);
    }
}

/// A gold skull's tier colour (Game setup's skull cards).
pub const SKULL_GOLD: [f32; 4] = [0.93, 0.76, 0.32, 1.0];
/// A silver skull's tier colour.
pub const SKULL_SILVER: [f32; 4] = [0.78, 0.81, 0.86, 1.0];

// The rule that a disabled control says why, held over the sources.
#[cfg(test)]
mod off_tests {
    use std::path::{Path, PathBuf};

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// The code of a line: what comes before a `//` comment.
    fn code(line: &str) -> &str {
        line.split("//").next().unwrap_or("")
    }

    /// The last argument of the call whose `(` ends `head` in `text`.
    fn last_arg(text: &str) -> String {
        let (mut depth, mut arg, mut last, mut quoted) = (1usize, String::new(), String::new(), false);
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' if quoted => {
                    chars.next();
                    continue;
                }
                '"' => quoted = !quoted,
                '(' | '[' | '{' if !quoted => depth += 1,
                ')' | ']' | '}' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        let arg = arg.trim();
                        return if arg.is_empty() { last } else { arg.to_owned() };
                    }
                }
                ',' if !quoted && depth == 1 => {
                    last = arg.trim().to_owned();
                    arg.clear();
                    continue;
                }
                _ => {}
            }
            arg.push(c);
        }
        last
    }

    /// No control is greyed without a reason: outside `theme.rs`, which
    /// holds [`super::off`], [`super::menu_item`] and the read-only scope,
    /// nothing opens a disabled block or draws a menu item that may be
    /// off, so each goes through the calls that take a `why`.
    #[test]
    fn every_disabled_site_says_why() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        assert!(files.len() > 100, "the crate's sources are found");
        let mut bare = Vec::new();
        for path in files {
            let rel = path.strip_prefix(&root).unwrap().display().to_string();
            if rel == "theme.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let lines: Vec<&str> = text.lines().map(code).collect();
            let joined = lines.join("\n");
            for (n, line) in lines.iter().enumerate() {
                if line.contains("begin_disabled") || line.contains("igBeginDisabled") {
                    bare.push(format!("{rel}:{}: a disabled block with no reason: use theme::off", n + 1));
                }
            }
            for head in ["menu_item_enabled_selected_no_shortcut(", "menu_item_enabled_selected_with_shortcut("] {
                for (at, _) in joined.match_indices(head) {
                    let enabled = last_arg(&joined[at + head.len()..]);
                    if enabled != "true" {
                        let n = joined[..at].matches('\n').count() + 1;
                        bare.push(format!("{rel}:{n}: a menu item off by `{enabled}` with no reason: use theme::menu_item"));
                    }
                }
            }
        }
        assert!(bare.is_empty(), "every disabled control says why:\n{}", bare.join("\n"));
    }

    /// Every menu row is the shared one ([`super::MenuEntry`]: icon, title,
    /// the table's chord, the off reason) and every right-click menu opens
    /// beside its item (`controls::context_menu`): nothing outside
    /// `theme.rs` draws Dear ImGui's own menu items or context popups.
    #[test]
    fn every_menu_row_is_the_shared_one() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        let mut raw = Vec::new();
        for path in files {
            let rel = path.strip_prefix(&root).unwrap().display().to_string();
            if rel == "theme.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (n, line) in text.lines().map(code).enumerate() {
                for call in [
                    ".menu_item(",
                    "menu_item_with_shortcut(",
                    "menu_item_enabled_selected",
                    "menu_item_toggle(",
                    "menu_item_config(",
                    "begin_popup_context_item",
                ] {
                    if line.contains(call) {
                        raw.push(format!("{rel}:{}: {call}: use theme::MenuEntry / controls::context_menu", n + 1));
                    }
                }
            }
        }
        assert!(raw.is_empty(), "menus draw the shared row:\n{}", raw.join("\n"));
    }

    /// The menus write a chord in the Mac's glyphs, modifiers in its order.
    #[cfg(target_os = "macos")]
    #[test]
    fn chords_read_as_the_macs_glyphs() {
        assert_eq!(super::key_glyphs("Cmd+W"), "\u{2318}W");
        assert_eq!(super::key_glyphs("Alt+Cmd+W"), "\u{2325}\u{2318}W");
        assert_eq!(super::key_glyphs("Shift+Cmd+T"), "\u{21e7}\u{2318}T");
        assert_eq!(super::key_glyphs("Del"), "\u{232b}");
        assert_eq!(super::key_glyphs(""), "");
    }

    #[test]
    fn the_scan_reads_a_calls_last_argument() {
        assert_eq!(last_arg("\"a, (b)\", false, on) {"), "on");
        assert_eq!(last_arg("label,\n    selected,\n    !a && f(b),\n) {"), "!a && f(b)");
        assert_eq!(last_arg("x, true)"), "true");
    }
}
