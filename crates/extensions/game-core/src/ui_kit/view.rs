//! A screen as data (docs/extensions/game/ui-builder.md "The model"): every widget
//! with a stable id, its rectangle in UI units (640 by 480, origin at the
//! centre, Y up), its text or the retail art it names. The preview draws a
//! [`View`], the checks read it, and the rects go out as JSON beside each
//! PNG.
//!
//! Nothing here reads the disc. Art is named, never held: a bitmap block
//! of a retail screen or list skin, with the size the screen expects it to
//! have (the disc-backed test compares that size with the image's).

use serde::Serialize;
use tags::ui::Rect;

use crate::ui_kit::spec::{ListPlace, ScreenSpec, ValueStyle, wrap};

/// Text justification, as a text block's flags give it
/// (`tags::ui::justification`: 0 left, 1 right, 2 centred).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Justify {
    Left,
    Right,
    Centre,
}

impl Justify {
    pub fn from_flag(j: u8) -> Self {
        match j {
            1 => Justify::Right,
            2 => Justify::Centre,
            _ => Justify::Left,
        }
    }
}

/// A retail bitmap block, by where it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Art {
    Solid { rgba: [u8; 4] },
    /// Bitmap `index` of pane `pane` of the screen whose `wgit` has
    /// `screen_id` (as `list_class::PictureSpec` names it), showing
    /// `image`.
    Screen {
        screen_id: i16,
        pane: u16,
        index: u16,
        image: i16,
    },
    /// The picture referenced by this scenario in the UI level catalogue.
    Level { stem: String },
    /// Bitmap `index` of list skin `skin` (an index into `wigl +0x138`).
    Skin { skin: i16, index: u16, image: i16 },
    /// List skin `skin`'s scroll arrow: image 0 up, 1 down of the skin's
    /// own `bitm` (`+4`), as the list draw (`0x24bda2`) shows it.
    Arrow { skin: i16, image: i16 },
}

/// What is drawn under the screen's own widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Backing {
    /// Nothing: the screen beneath shows.
    None,
    /// The game shell's background screen (screen 5), as under every
    /// settings screen.
    GameShell,
    /// A modal's: the screen that opened it, as it was, dimmed. A dialog
    /// is an overlay on whatever was open: no retail dialog tag has a
    /// widget outside its panel and corners, and the window stack's
    /// render fills the screen with the shared globals' overlay colour
    /// under it (docs/extensions/game/ui-builder.md "A dialog is an overlay on its
    /// opener"). The preview draws the [`Opener`] there, then the
    /// backdrop (`Source::backdrop`).
    Over(Opener),
}

/// The screen a modal was opened from, in the state it was in: what the
/// preview draws under it, and whose texts the dialog's are checked
/// against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Opener {
    /// The name sheets and JSON use.
    pub name: &'static str,
    /// Its screen tag in `mainmenu.map`.
    pub tag: &'static str,
    /// The pane shown (the Xbox Live menu has one per row).
    pub pane: usize,
    /// Its list's rows, as the game's code fills them, and the focused one.
    pub rows: &'static [&'static str],
    pub focus: usize,
}

impl Opener {
    /// The main menu with Theater installed (after System Link, above
    /// Settings) and the Xbox Live row selected.
    pub const MAIN_MENU: Opener = Opener {
        name: "main-menu",
        tag: r"ui\screens\game_shell\main_menu_screen\main_menu",
        pane: 0,
        rows: &[
            "Campaign",
            "Xbox Live",
            "Split Screen",
            "System Link",
            crate::ui_kit::screen_ids::THEATER_MENU_LABEL,
            "Settings",
        ],
        focus: 1,
    };
    /// A custom game lobby's Game Setup dialog (`squad_settings_dialog`,
    /// screen 23) on the Halo 1 Options row, its rows as a lobby on a
    /// converted Halo 1 map lists them: what our settings dialogs (Halo 1
    /// Options, Clanker Options) open over, as Quick Options does. Its
    /// texts are retail's (`crate::h1_options_row`, `crate::clankers`).
    pub const GAME_SETUP: Opener = Opener {
        name: "game-setup",
        tag: r"ui\screens\game_shell\pregame_lobby\squad_settings_dialog",
        pane: 0,
        rows: &[
            "Change Map...",
            "Change Rules...",
            "Quick Options...",
            "Halo 1 Options...",
            "Clanker Options...",
        ],
        focus: 3,
    };
    /// [`Opener::GAME_SETUP`] on the Clanker Options row.
    pub const GAME_SETUP_CLANKERS: Opener = Opener {
        focus: 4,
        ..Opener::GAME_SETUP
    };
    /// [`Opener::GAME_SETUP`] as the FIREFIGHT tab lists it, on the
    /// Firefight Options row (`crate::lobby_mode::arrange`).
    pub const GAME_SETUP_FIREFIGHT: Opener = Opener {
        rows: &[
            "Change Map...",
            "Firefight Options...",
            "Quick Options...",
            "Clanker Options...",
        ],
        focus: 1,
        ..Opener::GAME_SETUP
    };
    /// [`Opener::GAME_SETUP`] as a Forge lobby lists it, on the Map Variant
    /// row: what the Map Variant picker opens over (`crate::lobby_mode`).
    pub const GAME_SETUP_FORGE: Opener = Opener {
        rows: &[
            "Change Map...",
            crate::lobby_mode::MAP_VARIANT_LABEL,
            crate::lobby_mode::FORGE_BODY_LABEL,
            "Change Rules...",
            "Quick Options...",
            "Clanker Options...",
        ],
        focus: 1,
        ..Opener::GAME_SETUP
    };
    /// The pregame lobby's custom game pane (`pregame_lobby`, pane 0) in
    /// its sample state (`content/ui/retail-samples/pregame_lobby.yaml`):
    /// what the lobby's mode picker opens over (`kit.picker.mode`). It
    /// has no list rows.
    pub const LOBBY: Opener = Opener {
        name: "lobby",
        tag: r"ui\screens\game_shell\pregame_lobby\pregame_lobby",
        pane: 0,
        rows: &[],
        focus: 0,
    };
    /// The Xbox Live menu (screen `0xba`) on Quickmatch, its rows as the
    /// list hooks show them (docs/live/live-custom-games.md "Rows").
    pub const XBOX_LIVE_MENU: Opener = Opener {
        name: "xbox-live-menu",
        tag: r"ui\screens\game_shell\xbox_live\xbox_live_main_menu\xbox_live_main_menu",
        pane: 0,
        rows: &[
            "Quickmatch",
            "OptiMatch",
            "Clankermatch",
            "Co-op Campaign",
            "Custom Games",
            "Forge",
            "Custom Game Browser",
            "Mod Downloader",
        ],
        focus: 0,
    };

    /// "main-menu on Xbox Live".
    pub fn state(&self) -> String {
        match self.rows.get(self.focus) {
            Some(r) => format!("{} on {r}", self.name),
            None => self.name.into(),
        }
    }
}

/// The order widgets are drawn in, and which may overlap: art under the
/// content it frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// A modal's panel and its corners: the backing its content sits on
    /// by design, so it is held to neither a list nor its pixels.
    Panel,
    /// Frame art of the screen.
    Frame,
    /// A row's or a cell's own art (its bar, its box).
    Under,
    /// Texts.
    Content,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    Text {
        text: String,
        font: i16,
        /// A retail text block with flag bit 3 uses the shared caption
        /// scale and has no shadow. Its rectangle stays in UI units.
        #[serde(skip_serializing_if = "Option::is_none")]
        caption_scale: Option<f32>,
        justify: Justify,
        colour: [u8; 3],
    },
    Art {
        art: Art,
        /// The image's size the rectangle was made from.
        size: [u16; 2],
    },
    /// A 3D scene the compositor places in the rect: the monitor look's
    /// preview (docs/extensions/forge/forge-monitor-appearance.md, ML6). The offline
    /// preview has no GPU scene, so it draws the `name` in the rect; the
    /// kit's checks treat the widget as art.
    Scene3d {
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Widget {
    pub id: String,
    /// `top, left, bottom, right`.
    pub rect: [i16; 4],
    pub layer: Layer,
    /// 0 hides it; art draws with this alpha.
    pub alpha: u8,
    #[serde(flatten)]
    pub kind: Kind,
}

impl Widget {
    pub fn rect(&self) -> Rect {
        let [top, left, bottom, right] = self.rect;
        Rect {
            top,
            left,
            bottom,
            right,
        }
    }
    /// The rectangle in pixels of a 640 by 480 frame: `x, y, width, height`.
    pub fn pixels(&self) -> [i32; 4] {
        let [top, left, bottom, right] = self.rect.map(i32::from);
        [320 + left, 240 - top, right - left, top - bottom]
    }
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text { text, .. } => Some(text),
            Kind::Art { .. } | Kind::Scene3d { .. } => None,
        }
    }
}

/// A screen in one state.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct View {
    pub screen: String,
    pub state: String,
    pub backing: Backing,
    /// A kit screen visible beneath this modal, in the state it opened from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underlay: Option<Box<View>>,
    /// In draw order.
    pub widgets: Vec<Widget>,
    /// The focused element's id prefix (`row.3`, `cell.2`).
    pub focus: Option<String>,
    /// The list's anchor and skin, when the screen has one.
    pub list: Option<ListAt>,
}

impl View {
    /// Every text widget's text through `f`, the underlay's too (a page
    /// whose button glyphs are swapped for another device's after layout).
    pub fn map_text(&mut self, f: impl Fn(&str) -> String + Copy) {
        for w in &mut self.widgets {
            if let Kind::Text { text, .. } = &mut w.kind {
                *text = f(text);
            }
        }
        if let Some(under) = &mut self.underlay {
            under.map_text(f);
        }
    }
}

/// Where a list is and which skin draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ListAt {
    pub anchor: [i16; 2],
    pub skin: i16,
}

impl View {
    pub fn widget(&self, id: &str) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }
    /// The view as the JSON written beside its PNG: every widget with its
    /// rect in UI units and in pixels.
    pub fn json(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if let Some(ws) = v.get_mut("widgets").and_then(|w| w.as_array_mut()) {
            for (j, w) in ws.iter_mut().zip(&self.widgets) {
                j["pixels"] = serde_json::json!(w.pixels());
            }
        }
        v
    }
}

/// Text widths and line heights: the disc's fonts, or [`Synthetic`].
pub trait Metrics {
    fn width(&self, font: i16, text: &str) -> i32;
    fn line_height(&self, font: i16) -> i32;

    /// Whether this source can draw the character in the text's font.
    /// Synthetic metrics stand in for every glyph unless a fixture says otherwise.
    fn has_glyph(&self, _font: i16, _ch: char) -> bool {
        true
    }
}

/// Metrics without a disc: every character 6 units wide (about the
/// disc fonts' mean; a button glyph 16), lines 16 high, whatever the font.
#[derive(Clone, Copy, Debug, Default)]
pub struct Synthetic;

impl Synthetic {
    pub const ADVANCE: i32 = 6;
    pub const GLYPH: i32 = 16;
    pub const LINE: i32 = 16;
}

impl Metrics for Synthetic {
    fn width(&self, _font: i16, text: &str) -> i32 {
        text.split('\n')
            .map(|l| {
                l.chars()
                    .map(|c| {
                        if ('\u{e000}'..='\u{e3ff}').contains(&c) {
                            Self::GLYPH
                        } else {
                            Self::ADVANCE
                        }
                    })
                    .sum()
            })
            .max()
            .unwrap_or(0)
    }
    fn line_height(&self, _font: i16) -> i32 {
        Self::LINE
    }
}

/// A list skin's bitmap, relative to an item's origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemArt {
    pub index: u16,
    pub image: i16,
    /// The block's point. Inside an item a bitmap covers `y` up to `y`
    /// plus its height (docs/extensions/game/ui-screens.md "Item spacing").
    pub at: [i16; 2],
    pub size: [u16; 2],
    /// Flag bit 0: the focus frame, left out of the item's height, lit
    /// on the focused row.
    pub frame: bool,
    pub depth: i16,
}

/// A screen's frame art: a retail screen's bitmap at its own point (its
/// top-left).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PaneArt {
    pub art: Art,
    pub at: [i16; 2],
    pub size: [u16; 2],
    pub depth: i16,
}

/// Where a list's items, texts and art go: from the disc's tags
/// (`preview::Disc::geometry`) or [`Geometry::fallback`].
#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub anchor: [i16; 2],
    pub visible: usize,
    /// Each item is this much lower than the one before (the item's
    /// bounding box over its texts and its bitmaps without flag bit 0).
    pub item_height: i32,
    /// The skin's text blocks, relative to an item's origin: label, then
    /// value when the skin has two; font and justification.
    pub label: (Rect, i16, u8),
    pub value: Option<(Rect, i16, u8)>,
    pub item_colour: [f32; 3],
    pub header: Rect,
    pub header_font: i16,
    pub header_colour: [f32; 3],
    /// The footer legend's rectangle (the header layout's second one).
    pub footer: Rect,
    pub skin: i16,
    pub item_art: Vec<ItemArt>,
    /// The Controls screen's frame art kept for this list.
    pub frame_art: Vec<PaneArt>,
    /// The skin's scroll arrows where the game draws them on this list
    /// (`None`: a skin whose arrows the kit doesn't know).
    pub arrows: Option<Arrows>,
}

/// A list's scroll arrows: top-left offsets from the list's anchor and
/// the images' size (docs/extensions/game/ui-builder.md "Scroll arrows").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrows {
    pub skin: i16,
    pub up: [i16; 2],
    pub down: [i16; 2],
    pub size: [u16; 2],
}

impl Arrows {
    /// Skin `skin`'s arrows on a list of ours laying out `rows` rows
    /// ([`crate::list_class::SkinArrows::for_rows`]); `own` keeps the
    /// skin's place (a list left where its tag has it).
    pub fn of(skin: i16, rows: usize, own: bool) -> Option<Arrows> {
        let s = crate::list_class::SkinArrows::of(skin)?;
        let at = if own {
            crate::list_class::ScrollArrows {
                up: s.up,
                down: s.down,
            }
        } else {
            s.for_rows(rows)
        };
        Some(Arrows {
            skin,
            up: at.up,
            down: at.down,
            size: s.size,
        })
    }

    /// The up (`up`) or down arrow's rectangle on a list anchored at
    /// `anchor`.
    pub fn rect(&self, anchor: [i16; 2], up: bool) -> [i16; 4] {
        let [dx, dy] = if up { self.up } else { self.down };
        let top = anchor[1].saturating_add(dy);
        let left = anchor[0].saturating_add(dx);
        [
            top,
            left,
            top.saturating_sub(self.size[1] as i16),
            left.saturating_add(self.size[0] as i16),
        ]
    }
}

/// The Controls screen's id (its `wgit +4`).
pub const CONTROLS_SCREEN_ID: i16 = 39;

const fn rect(top: i16, left: i16, bottom: i16, right: i16) -> Rect {
    Rect {
        top,
        left,
        bottom,
        right,
    }
}

impl Geometry {
    /// The geometry without a disc, as `h2 ui` reads the retail tags
    /// (layout numbers only; the disc-backed test checks they still
    /// match). Lists on skin 2 (the Controls skin) or 0 (the default).
    pub fn fallback(place: ListPlace) -> Geometry {
        let controls_frame = [
            PaneArt {
                art: Art::Screen {
                    screen_id: CONTROLS_SCREEN_ID,
                    pane: 0,
                    index: 0,
                    image: 0,
                },
                at: [-280, 170],
                size: [256, 128],
                depth: 4,
            },
            PaneArt {
                art: Art::Screen {
                    screen_id: CONTROLS_SCREEN_ID,
                    pane: 0,
                    index: 1,
                    image: 0,
                },
                at: [150, -30],
                size: [256, 256],
                depth: 4,
            },
        ];
        let base = Geometry {
            anchor: [-254, 130],
            visible: crate::ui_kit::preview::SHOWN,
            item_height: 26,
            label: (rect(23, 10, 0, 255), 4, 0),
            value: Some((rect(23, 256, 0, 500), 4, 2)),
            item_colour: [0.388235, 0.580392, 0.756863],
            header: rect(204, -270, 180, 70),
            header_font: 2,
            header_colour: [0.678431, 0.764706, 0.847059],
            footer: rect(-187, -272, -211, 272),
            skin: 2,
            item_art: vec![
                ItemArt {
                    index: 0,
                    image: 0,
                    at: [0, 0],
                    size: [508, 26],
                    frame: false,
                    depth: 10,
                },
                ItemArt {
                    index: 1,
                    image: 0,
                    at: [-12, -4],
                    size: [533, 34],
                    frame: true,
                    depth: 11,
                },
            ],
            frame_art: controls_frame.to_vec(),
            arrows: Arrows::of(2, 0, true),
        };
        match place {
            ListPlace::Controls => base,
            // Moved on the Controls skin: its rows where they go, with the
            // frame art the place keeps.
            ListPlace::Moved {
                anchor,
                skin: 2,
                bitmaps_left_of,
                ..
            } => Geometry {
                anchor,
                visible: place.shown(),
                frame_art: controls_frame
                    .into_iter()
                    .filter(|a| a.at[0] < bitmaps_left_of)
                    .collect(),
                arrows: Arrows::of(2, place.shown(), false),
                ..base
            },
            // Any other skin is `default`'s or a copy of it (`default6`,
            // skin 22, the value picker's: the same text, bar and cap,
            // only its scroll arrows elsewhere).
            ListPlace::Moved {
                anchor,
                skin,
                bitmaps_left_of,
                ..
            } => Geometry {
                anchor,
                visible: place.shown(),
                arrows: Arrows::of(
                    if skin == PICKER_SKIN { skin } else { 0 },
                    place.shown(),
                    false,
                ),
                item_height: 22,
                item_colour: [0.560784, 0.694118, 0.811765],
                label: (rect(28, 20, 8, 210), 1, 0),
                value: None,
                skin: if skin == PICKER_SKIN { skin } else { 0 },
                item_art: vec![
                    ItemArt {
                        index: 0,
                        image: 0,
                        at: [10, 6],
                        size: [200, 21],
                        frame: false,
                        depth: 10,
                    },
                    ItemArt {
                        index: 1,
                        image: 0,
                        at: [0, -1],
                        size: [28, 34],
                        frame: true,
                        depth: 11,
                    },
                ],
                frame_art: controls_frame
                    .into_iter()
                    .filter(|a| a.at[0] < bitmaps_left_of)
                    .collect(),
                ..base
            },
        }
    }
}

/// `default6` (skin 22): `default`'s item with its arrows moved, the value
/// picker's list skin (`crate::ui_kit::dialog::PICKER_LIST`).
pub const PICKER_SKIN: i16 = 22;

fn rgb(v: [f32; 3]) -> [u8; 3] {
    v.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Row text is white; an unfocused row's is drawn at this alpha. Seen in
/// game, not traced: in the 2026-11-16 screenshot the focused row's text
/// peaks at about (229, 230, 231) and the others' at (103, 109, 118), white
/// at about 40% over their bar (27, 37, 56). The skin's own text colour is
/// not what the game draws for rows.
pub const UNFOCUSED_ALPHA: u8 = 100;
/// Row text's colour, focused or not.
pub const ROW_TEXT: [u8; 3] = [255, 255, 255];
/// An unfocused row's frame alpha.
pub const FRAME_DIM: u8 = 110;

/// A kit screen (a [`ScreenSpec`]) as a [`View`] in state `state`: the
/// game shell backing, the Controls frame art, the title, the rows in the
/// visible window around the focus, the description and the footer legend.
pub fn view_of(s: &ScreenSpec, g: &Geometry, m: &dyn Metrics, state: &str) -> View {
    let mut w = Vec::new();
    let mut frame: Vec<&PaneArt> = g.frame_art.iter().collect();
    frame.sort_by_key(|a| a.depth);
    for (k, a) in frame.into_iter().enumerate() {
        w.push(Widget {
            id: format!("frame.{k}"),
            rect: [
                a.at[1],
                a.at[0],
                a.at[1] - a.size[1] as i16,
                a.at[0] + a.size[0] as i16,
            ],
            layer: Layer::Frame,
            alpha: 255,
            kind: Kind::Art {
                art: a.art.clone(),
                size: a.size,
            },
        });
    }
    for (k, a) in s.panel.iter().enumerate() {
        w.push(Widget {
            id: format!("panel.{k}"),
            rect: [
                a.at[1],
                a.at[0],
                a.at[1] - a.size[1] as i16,
                a.at[0] + a.size[0] as i16,
            ],
            layer: Layer::Panel,
            alpha: 255,
            kind: Kind::Art {
                art: a.art.clone(),
                size: a.size,
            },
        });
    }
    let text = |id: String, r: Rect, font: i16, j: u8, text: String, colour: [u8; 3]| Widget {
        id,
        rect: [r.top, r.left, r.bottom, r.right],
        layer: Layer::Content,
        alpha: 255,
        kind: Kind::Text {
            text,
            font,
            caption_scale: None,
            justify: Justify::from_flag(j),
            colour,
        },
    };
    w.push(text(
        "title".into(),
        g.header,
        g.header_font,
        0,
        s.title.clone(),
        rgb(g.header_colour),
    ));
    let first = match s.second {
        Some(_) => 0,
        None => s.focus.saturating_sub(g.visible.saturating_sub(1)),
    };
    let style = if g.value.is_some() {
        s.style
    } else {
        ValueStyle::Inline
    };
    let mut art: Vec<&ItemArt> = g.item_art.iter().collect();
    art.sort_by_key(|a| a.depth);
    for (slot, (i, row)) in s
        .rows
        .iter()
        .enumerate()
        .skip(first)
        .take(g.visible * s.columns())
        .enumerate()
    {
        // The rows run on from the foot of one column to the top of the next.
        let [ox, top] = s.second.filter(|_| slot >= g.visible).unwrap_or(g.anchor);
        let slot = slot % g.visible.max(1);
        let oy = (i32::from(top) - slot as i32 * g.item_height) as i16;
        let focused = i == s.focus;
        for (k, a) in art.iter().enumerate() {
            let top = oy + a.at[1] + a.size[1] as i16;
            let left = ox + a.at[0];
            w.push(Widget {
                id: format!("row.{i}.art.{k}"),
                rect: [top, left, top - a.size[1] as i16, left + a.size[0] as i16],
                layer: Layer::Under,
                alpha: if a.frame && !focused { FRAME_DIM } else { 255 },
                kind: Kind::Art {
                    art: Art::Skin {
                        skin: g.skin,
                        index: a.index,
                        image: a.image,
                    },
                    size: a.size,
                },
            });
        }
        let at = |r: Rect| Rect {
            top: r.top + oy,
            bottom: r.bottom + oy,
            left: r.left + ox,
            right: r.right + ox,
        };
        let alpha = if focused { 255 } else { UNFOCUSED_ALPHA };
        let (label, value) = row.cells(style);
        let (lr, lf, lj) = g.label;
        let mut l = text(format!("row.{i}.label"), at(lr), lf, lj, label, ROW_TEXT);
        l.alpha = alpha;
        w.push(l);
        if let (Some(v), Some((vr, vf, vj))) = (value, g.value) {
            let mut t = text(format!("row.{i}.value"), at(vr), vf, vj, v, ROW_TEXT);
            t.alpha = alpha;
            w.push(t);
        }
    }
    if s.second.is_none() {
        w.extend(scroll_arrows(g, first, s.rows.len()));
    }
    for (k, a) in s.shown_art().iter().enumerate() {
        w.push(Widget {
            id: format!("art.{k}"),
            rect: [
                a.at[1],
                a.at[0],
                a.at[1] - a.size[1] as i16,
                a.at[0] + a.size[0] as i16,
            ],
            layer: Layer::Frame,
            alpha: 255,
            kind: Kind::Art {
                art: a.art.clone(),
                size: a.size,
            },
        });
    }
    for t in &s.texts {
        let [top, left, bottom, right] = t.rect;
        let lines = wrap(&t.text, i32::from(right - left), &|x| m.width(t.font, x));
        w.push(text(
            t.id.clone(),
            rect(top, left, bottom, right),
            t.font,
            u8::from(t.right),
            lines.join("\n"),
            rgb(t.colour),
        ));
    }
    if let (Some(d), Some(t)) = (s.description, s.description_text()) {
        let [top, left, bottom, right] = d.rect;
        let lines = wrap(&t, i32::from(right - left), &|x| m.width(d.font, x));
        w.push(text(
            "description".into(),
            rect(top, left, bottom, right),
            d.font,
            0,
            lines.join("\n"),
            rgb(d.colour),
        ));
    }
    if let Some(f) = s.footer_text() {
        w.push(text(
            "legend".into(),
            g.footer,
            g.header_font,
            1,
            f,
            rgb(g.header_colour),
        ));
    }
    View {
        screen: s.name.clone(),
        state: state.into(),
        backing: if s.transparent { Backing::None } else { Backing::GameShell },
        underlay: None,
        widgets: w,
        focus: (!s.rows.is_empty()).then(|| format!("row.{}", s.focus)),
        list: Some(ListAt {
            anchor: g.anchor,
            skin: g.skin,
        }),
    }
}

/// The list's scroll arrows as the list draw shows them (`0x24bda2`), for
/// a list of `rows` rows whose first item shows row `first`: up while a
/// row is above the first shown (`0x24c63e`), down while one is below the
/// last (`0x24c676`). A list whose rows all fit shows neither.
pub fn scroll_arrows(g: &Geometry, first: usize, rows: usize) -> Vec<Widget> {
    let Some(a) = g.arrows else {
        return Vec::new();
    };
    let shown = [
        ("scroll.up", true, first > 0),
        ("scroll.down", false, first + g.visible < rows),
    ];
    shown
        .into_iter()
        .filter(|(_, _, on)| *on)
        .map(|(id, up, _)| Widget {
            id: id.into(),
            rect: a.rect(g.anchor, up),
            layer: Layer::Content,
            alpha: 255,
            kind: Kind::Art {
                art: Art::Arrow {
                    skin: a.skin,
                    image: i16::from(!up),
                },
                size: a.size,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::spec::RowSpec;

    fn spec(rows: usize, focus: usize) -> ScreenSpec {
        let mut s = ScreenSpec::new("t", "Title");
        for i in 0..rows {
            s.rows
                .push(RowSpec::value(&format!("Row {i}"), &["On", "Off"], 0));
        }
        s.focus = focus;
        s
    }

    #[test]
    fn rows_stack_one_item_height_apart_from_the_anchor() {
        let g = Geometry::fallback(ListPlace::Controls);
        let v = view_of(&spec(3, 0), &g, &Synthetic, "s");
        let bar = |i: usize| v.widget(&format!("row.{i}.art.0")).unwrap().rect;
        // The row bar covers the item's origin up to its height.
        assert_eq!(bar(0), [130 + 26, -254, 130, -254 + 508]);
        assert_eq!(bar(1)[0] - bar(0)[0], -26);
        assert_eq!(v.widget("row.2.value").unwrap().text(), Some("On"));
        assert_eq!(v.focus.as_deref(), Some("row.0"));
    }

    #[test]
    fn the_window_follows_the_focus_and_dims_the_rest() {
        let g = Geometry::fallback(ListPlace::Controls);
        let v = view_of(&spec(8, 7), &g, &Synthetic, "s");
        // Five shown, the last five.
        assert!(v.widget("row.2.label").is_none());
        assert!(v.widget("row.3.label").is_some());
        assert_eq!(v.widget("row.7.label").unwrap().alpha, 255);
        assert_eq!(v.widget("row.6.label").unwrap().alpha, UNFOCUSED_ALPHA);
        assert_eq!(v.widget("row.6.art.1").unwrap().alpha, FRAME_DIM);
        assert_eq!(v.widget("row.7.art.1").unwrap().alpha, 255);
    }

    /// The arrows show only while rows lie past the window: none on a
    /// list whose rows all fit, down at the top of a longer one, up at
    /// its end; the down arrow by the last laid-out row of a moved list.
    #[test]
    fn scroll_arrows_show_only_on_a_list_that_scrolls() {
        let g = Geometry::fallback(ListPlace::Controls);
        let ids = |v: &View| -> Vec<String> {
            v.widgets
                .iter()
                .filter(|w| w.id.starts_with("scroll."))
                .map(|w| w.id.clone())
                .collect()
        };
        assert!(ids(&view_of(&spec(5, 4), &g, &Synthetic, "s")).is_empty());
        assert_eq!(ids(&view_of(&spec(8, 0), &g, &Synthetic, "s")), ["scroll.down"]);
        assert_eq!(ids(&view_of(&spec(8, 7), &g, &Synthetic, "s")), ["scroll.up"]);
        assert_eq!(
            ids(&view_of(&spec(9, 5), &g, &Synthetic, "s")),
            ["scroll.up", "scroll.down"]
        );
        // The Controls list where its tag has it: the skin's own places.
        let v = view_of(&spec(8, 0), &g, &Synthetic, "s");
        assert_eq!(v.widget("scroll.down").unwrap().rect, [130 - 184, -254 + 467, 130 - 184 - 23, -254 + 467 + 37]);
        // A moved default-skin list of three rows: by its third row.
        let place = ListPlace::Moved {
            skin: 0,
            anchor: [-235, 30],
            bitmaps_left_of: i16::MIN,
            visible: 3,
        };
        let g = Geometry::fallback(place);
        let v = view_of(&spec(6, 0), &g, &Synthetic, "s");
        let down = v.widget("scroll.down").unwrap();
        assert_eq!(down.rect, [30 - 22, -265, 30 - 22 - 17, -238]);
        assert!(matches!(down.kind, Kind::Art { art: Art::Arrow { skin: 0, image: 1 }, .. }));
    }

    #[test]
    fn json_has_every_widget_with_pixels() {
        let g = Geometry::fallback(ListPlace::Controls);
        let v = view_of(&spec(1, 0), &g, &Synthetic, "focus-0");
        let j = v.json();
        assert_eq!(j["state"], "focus-0");
        let title = j["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == "title")
            .unwrap();
        assert_eq!(title["kind"], "text");
        assert_eq!(title["pixels"], serde_json::json!([50, 36, 340, 24]));
    }

    #[test]
    fn synthetic_widths_count_glyphs_double() {
        assert_eq!(Synthetic.width(1, "ab\u{e100}"), 28);
        assert_eq!(Synthetic.width(1, "abc\nd"), 18);
    }
}
