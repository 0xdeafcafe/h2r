//! The tag hover card's place and words (docs/apps/studio/frame.md, "Tag
//! hover card"): what a row of a list or a reference offers, where the card
//! stands beside it and what it says of the tag. The picture or the sound
//! under the words is `ui::tags::preview`'s.
use std::cell::RefCell;

use dear_imgui_rs::{ItemHoveredFlags, Key, MouseButton, Ui};
use tags::repo::TagKey;

use crate::app::{App, frame, graph::Address, tag_api};
use crate::theme;
use crate::ui::kit::layout::column_wide;
use crate::ui::kit::{tokens::{self as t, size, space}, words};

/// The card's content width.
pub(super) const CARD_W: f32 = size::RIGHT.0;

#[derive(Clone)]
pub(super) struct Offer {
    pub(super) key: TagKey,
    /// The row's screen rectangle: the card stands beside it.
    pub(super) min: [f32; 2],
    pub(super) max: [f32; 2],
    /// Lines under the identity (what a click does, what a field takes).
    note: String,
}

thread_local! {
    static OFFER: RefCell<Option<Offer>> = const { RefCell::new(None) };
}

fn put(ui: &Ui, key: &TagKey, note: &str) {
    // The card says all a part's own tip would.
    crate::ui::kit::tips::withdraw();
    let offer = Offer { key: key.clone(), min: ui.item_rect_min(), max: ui.item_rect_max(), note: note.to_owned() };
    OFFER.with(|o| *o.borrow_mut() = Some(offer));
}

/// Call right after an item that names the tag `key`: while the pointer is on
/// it the card shows beside it. It never takes focus or a click.
pub(crate) fn offer(ui: &Ui, key: &TagKey, note: &str) {
    if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        put(ui, key, note);
    }
}

/// The same for the row a list's own keyboard cursor is on; the pointer wins
/// when it offered first this frame.
pub(crate) fn offer_keyboard(ui: &Ui, key: &TagKey, note: &str) {
    if OFFER.with(|o| o.borrow().is_none()) {
        put(ui, key, note);
    }
}

/// Where the card stands: right of the row, else left of it, else inside the
/// screen's left edge; raised as far as it must be to end on screen.
pub(super) fn card_pos(min: [f32; 2], max: [f32; 2], card: [f32; 2], origin: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
    // Viewport placement for a floating window, outside the page's containers.
    const GAP: f32 = space::EDGE + space::ICON;
    let right = origin[0] + screen[0];
    let x = if max[0] + GAP + card[0] <= right {
        max[0] + GAP
    } else if min[0] - GAP - card[0] >= origin[0] {
        min[0] - GAP - card[0]
    } else {
        (right - card[0]).max(origin[0])
    };
    let y = min[1].min(origin[1] + screen[1] - card[1]).max(origin[1]);
    [x, y]
}

/// What was offered this frame, taken: nothing while the button is down or
/// Escape is pressed.
pub(super) fn offered(ui: &Ui, app: &mut App) -> (Option<Offer>, bool) {
    let offered = OFFER.with(|o| o.borrow_mut().take());
    let close = ui.is_key_pressed(Key::Escape)
        || [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|button| ui.is_mouse_clicked(button));
    let held = app.frame.peek.as_ref();
    let forced = if let Some(address @ Address::Tag { key, .. }) = held {
        if frame::peek_stays(address, app.frame.hovered_before.as_ref(), close) {
            let at = app.frame.peek_at.filter(|at| at.iter().all(|p| p.is_finite()))
                .unwrap_or_else(|| ui.main_viewport().work_pos());
            Some(Offer { key: key.clone(), min: at, max: at, note: "Space or Esc closes".to_owned() })
        } else {
            app.frame.peek = None;
            None
        }
    } else {
        None
    };
    if close || ui.is_mouse_down(MouseButton::Left) {
        return (None, false);
    }
    let hover_sound = offered.as_ref().is_some_and(|offer| matches!(peek_kind(offer.key.group), PeekKind::Sound { .. }));
    if hover_sound && ui.is_key_pressed(Key::Space) {
        (offered, false)
    } else if forced.is_some() {
        (forced, true)
    } else {
        (offered, false)
    }
}

/// The card's words, in the tooltip being drawn.
pub(super) fn words(ui: &Ui, app: &App, offer: &Offer) {
    let [leaf, kind_line, path, place] = identity(app, &offer.key);
    column_wide(ui, CARD_W, |column| {
        column.gap(space::GROUP);
        column.put(|_| {
            crate::ui::kit::icon::lead(ui, theme::type_glyph::tag(offer.key.group));
            words::body(ui, leaf);
        });
        column.put(|_| words::muted(ui, kind_line));
        column.put(|width| words::paragraph(ui, &path, t::TEXT, width));
        column.put(|width| words::paragraph(ui, &place, t::DIM, width));
        if !offer.note.is_empty() {
            column.put(|width| words::paragraph(ui, &offer.note, t::DIM, width));
        }
    });
}

pub(super) fn key_text(key: &TagKey) -> String {
    format!("{}:{}", tags::defs::fourcc_text(key.group), key.path)
}

/// What the card says at once: leaf, type and game, the literal path, and
/// whether the shown map holds it.
fn identity(app: &App, key: &TagKey) -> [String; 4] {
    let leaf = crate::app::tag_tree::leaf(&key.path).to_owned();
    let kind = crate::app::kinds::group_word(key.group)
        .map_or_else(|| crate::app::kinds::group_id(key.group), str::to_owned);
    let here = tag_api::find_tag(app.shown_tags(), &key_text(key)).is_some();
    let maps = app
        .index_now()
        .and_then(|ix| ix.reach(&crate::app::graph::Address::tag(key)))
        .map_or(0, |maps| maps.len());
    let place = place_line(app.shown_map_name(), here, maps);
    [leaf, format!("{kind} · Halo 2"), key.path.clone(), place]
}

/// Where the card says the tag is: its map count, and whether the map
/// the Tags tool shows (`shown`, the one the scope chip names) holds it
/// (`In 32 maps, not 00a_introduction`).
pub(crate) fn place_line(shown: Option<&str>, here: bool, maps: usize) -> String {
    let count = match maps {
        0 => None,
        1 => Some("In 1 map".to_owned()),
        n => Some(format!("In {n} maps")),
    };
    match (shown, count) {
        (Some(map), Some(count)) if here => format!("{count}, {map} among them"),
        (Some(map), Some(count)) => format!("{count}, not {map}"),
        (Some(map), None) if here => format!("In {map}"),
        (Some(map), None) => format!("Not in {map}"),
        (None, Some(count)) => count,
        (None, None) => "In no map read yet".to_owned(),
    }
}

/// What the card can show for a tag of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PeekKind {
    /// A bitmap or a framed model.
    Picture,
    /// A waveform, silent until Space.
    Sound { looping: bool },
    Stage,
    /// A shader, on a ball by the game's own passes.
    Material,
    /// The first bitmap a legacy particle reaches, labelled as such: it is
    /// not the rendered result.
    Texture,
    /// Identity only.
    Info,
}

pub(crate) fn peek_kind(group: map::FourCC) -> PeekKind {
    match &group.0 {
        b"bitm" | b"mode" => PeekKind::Picture,
        b"snd!" => PeekKind::Sound { looping: false },
        b"lsnd" => PeekKind::Sound { looping: true },
        b"deca" | b"effe" | b"prt3" => PeekKind::Stage,
        b"shad" => PeekKind::Material,
        b"PRTM" => PeekKind::Texture,
        _ if crate::app::kinds::kind(group).preview == crate::app::kinds::Preview::ModelRender => PeekKind::Picture,
        _ => PeekKind::Info,
    }
}
