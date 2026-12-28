//! Where a mod's page puts things (docs/formats/content/maps.md "A mod's page"): the
//! pregame lobby's layout (`pregame_lobby`, screen 14), the retail screen
//! that shows a chosen map's details. In the lobby only Start Game and
//! Game Setup at the top are selectable; everything under them (the
//! status text on its panel, the game's settings, the map's picture, the
//! two-column player table on the right) is information. A mod's page is
//! the same: its one action where the lobby's buttons are, then the mod's
//! words on the lobby's panel, the base map's picture under them, and a
//! table of facts and the checklist of what it changes in the lobby's
//! table column.
//!
//! The page is the `detail` view (`crate::ui_kit::views`,
//! `content/ui/screens/mods.detail.yaml`), which places its list, its texts
//! and its picture on the grid: [`list`], [`status`], [`picture`] and
//! [`panel`] read them from there. The backings, the colours, the
//! animations and the depth biases below are the lobby tag's own (pane 0,
//! read off `mainmenu.map`), which the disc test holds them to, and so are
//! [`LIST`], [`BODY`], [`STATUS`] and [`PICTURE`]: the Theater's pages sit
//! on the lobby's places.

use crate::list_class::{ListLayout, Panel, PanelText, PictureSpec, TextBlock};
use crate::ui_kit::view::{Art, Justify, PaneArt};
use crate::ui_kit::views::{self, Placed};

/// The pregame lobby's screen id.
pub const LOBBY_SCREEN_ID: u32 = 14;

/// The lobby's text colours: white for its labels and names, the pale
/// blue of its status and values (and of every retail description), and
/// the lighter blue of the Live menu's hints.
pub const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
pub const PALE_BLUE: [f32; 3] = [0.388235, 0.580392, 0.756863];
pub const HINT_BLUE: [f32; 3] = [0.678431, 0.764706, 0.847059];

/// The lobby's texts' animation (11) and depth biases (5; its table's
/// left column 6).
pub const TEXT_ANIMATION: u16 = 11;
pub const TEXT_BIAS: i16 = 5;
pub const LABEL_BIAS: i16 = 6;

/// The one action (Download or Remove) where the lobby's buttons are
/// (`[173 -274 153 -118]`, on `name_field`): a skin-0 item, whose bar is at
/// +(10, 6) and 21 high, sits on 153..174 from an anchor at y 147; its
/// left is the lobby status text's (-258), less the skin's 20 (its frame
/// cap then stays inside the title-safe area). One row, no frame art.
pub const LIST: ListLayout = ListLayout {
    skin: 0,
    anchor: [-262, 147],
    bitmaps_left_of: i16::MIN,
    visible: 1,
};

/// A lobby bitmap (pane 0) as a picture spec.
const fn lobby(bitmap: u32, image: i16, at: [i16; 2], animation: u16) -> PictureSpec {
    PictureSpec {
        screen_id: LOBBY_SCREEN_ID,
        pane: 0,
        bitmap,
        image,
        at,
        animation,
    }
}

/// The lobby's backings, at their own places: `name_field` (338 by 35)
/// under the buttons, and `lobby_display` (512 by 128) under the status.
pub const NAME_FIELD: PictureSpec = lobby(0, 0, [-279, 174], 11);
pub const NAME_FIELD_SIZE: [u16; 2] = [338, 35];
pub const LOBBY_DISPLAY: PictureSpec = lobby(1, 0, [-283, 149], 3);
pub const LOBBY_DISPLAY_SIZE: [u16; 2] = [512, 128];

/// The map's picture: the lobby's own picture widget (`unknown_map`, 220
/// by 207, animation 14), whose bitmap the page points at the base map's
/// slot picture as the list's does. Moved from the lobby's (-152, 32) to
/// the left edge of the column (-258, 30): in the lobby the settings lines
/// run over the picture's left; here nothing does.
pub const PICTURE: PictureSpec = lobby(2, 0, [-258, 30], 14);
pub const PICTURE_SIZE: [u16; 2] = [220, 207];

/// The panel art, backings first ([`crate::list_class::ListClass::panel`]).
pub const ART: [PictureSpec; 2] = [NAME_FIELD, LOBBY_DISPLAY];
pub const ART_SIZES: [[u16; 2]; 2] = [NAME_FIELD_SIZE, LOBBY_DISPLAY_SIZE];

const fn text(rect: [i16; 4], colour: [f32; 3]) -> TextBlock {
    TextBlock {
        rect,
        font: 1,
        colour,
        animation: TEXT_ANIMATION,
    }
}

/// The mod's own words: the lobby's status text (`[135 -258 61 45]`,
/// pale blue), with room for three lines above the action hint.
pub const BODY: TextBlock = text([135, -258, 78, 45], PALE_BLUE);
/// What the action does now (the focused row's description, set by the
/// class): one line under the body, on the lobby panel where its "open"
/// line is, in the Live menu's hint blue.
pub const STATUS: TextBlock = text([75, -258, 56, 45], HINT_BLUE);

/// The view's lines of facts (Map, By, Size, ...), then the checklist's heading, then
/// its rows of two.
pub const FACT_ROWS: usize = 10;
pub const CHECK_ROWS: usize = 4;
/// The panel texts' slots: the body, a label and a value per fact row,
/// the checklist's heading, two columns per checklist row.
pub const BODY_TEXT: usize = 0;
pub const fn fact_label(k: usize) -> usize {
    1 + 2 * k
}
pub const fn fact_value(k: usize) -> usize {
    2 + 2 * k
}
pub const CHECK_HEADING: usize = 1 + 2 * FACT_ROWS;
pub const fn check_cell(row: usize, column: usize) -> usize {
    CHECK_HEADING + 1 + 2 * row + column
}
pub const TEXTS: usize = CHECK_HEADING + 1 + 2 * CHECK_ROWS;

/// The page's view, placed.
pub fn view() -> Placed {
    views::of(super::DETAIL)
}
/// Its one action's list.
pub fn list() -> ListLayout {
    view().list()
}
/// What the action does now: a line under the body.
pub fn status() -> TextBlock {
    block(&view(), "description")
}
/// The base map's picture, under the words.
pub fn picture() -> PictureSpec {
    let at = view().widgets.get("art.0").and_then(|w| w.at);
    PictureSpec { at: at.expect("the detail view has a picture"), ..PICTURE }
}
/// The widths the page's words are cut to: the body's, the action's line
/// and a fact's value.
pub fn body_width() -> i32 {
    view().width("page.body")
}
pub fn status_width() -> i32 {
    view().width("description")
}
pub fn value_width() -> i32 {
    view().width("page.fact.0.value")
}

fn block(v: &Placed, id: &str) -> TextBlock {
    v.block(id, TEXT_ANIMATION).unwrap_or_else(|| panic!("the detail view has no {id}"))
}

/// The page's panel: the lobby's backings and every text block, a name in
/// front of its value as the lobby's table has them.
pub fn panel() -> Panel {
    let v = view();
    let design = crate::ui_kit::data::active_design();
    let right = |id: &str| {
        let component = v.widgets.get(id).and_then(|w| w.component.as_deref());
        component.and_then(|c| design.component(c).ok()).is_some_and(|c| c.justify() == Justify::Right)
    };
    let text = |i: usize| {
        let id = text_id(i);
        let name = i == CHECK_HEADING || (i > BODY_TEXT && i < CHECK_HEADING && i % 2 == 1);
        PanelText {
            block: block(&v, &id),
            right: right(&id),
            bias: if name { LABEL_BIAS } else { TEXT_BIAS },
        }
    };
    Panel { art: ART.to_vec(), texts: (0..TEXTS).map(text).collect() }
}

/// The lobby's backings, as the preview draws them.
pub fn backing() -> Vec<PaneArt> {
    ART.iter()
        .zip(ART_SIZES)
        .map(|(p, size)| PaneArt {
            art: Art::Screen {
                screen_id: p.screen_id as i16,
                pane: p.pane as u16,
                index: p.bitmap as u16,
                image: p.image,
            },
            at: p.at,
            size,
            depth: 0,
        })
        .collect()
}

/// The ids the view and the checks give panel text `i`.
pub fn text_id(i: usize) -> String {
    if i == BODY_TEXT {
        "page.body".into()
    } else if i < CHECK_HEADING {
        let k = (i - 1) / 2;
        if i == fact_label(k) {
            format!("page.fact.{k}.label")
        } else {
            format!("page.fact.{k}.value")
        }
    } else if i == CHECK_HEADING {
        "page.check.heading".into()
    } else {
        let cell = i - CHECK_HEADING - 1;
        format!("page.check.{}.{}", cell / 2, cell % 2)
    }
}
