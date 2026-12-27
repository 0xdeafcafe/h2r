//! The tag hover card's place and words (docs/apps/studio/frame.md, "Tag
//! hover card"): what a row of a list or a reference offers, where the card
//! stands beside it and what it says of the tag. The picture or the sound
//! under the words is `h2studio`'s (`ui::tags::preview`); the browser's card
//! ([`Card`]) says that it has none.
use std::cell::RefCell;

use dear_imgui_rs::{ItemHoveredFlags, Key, MouseButton, Ui};
use tags::repo::TagKey;

use crate::app::{App, tag_api};
use crate::theme;

/// The card's content width.
pub(super) const CARD_W: f32 = 320.0;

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
    const GAP: f32 = 12.0;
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
pub(super) fn offered(ui: &Ui) -> Option<Offer> {
    OFFER
        .with(|o| o.borrow_mut().take())
        .filter(|_| !ui.is_mouse_down(MouseButton::Left) && !ui.is_key_pressed(Key::Escape))
}

/// The card's words, in the tooltip being drawn.
pub(super) fn words(ui: &Ui, app: &App, offer: &Offer) {
    let [leaf, kind_line, path, place] = identity(app, &offer.key);
    let (glyph, colour) = theme::type_glyph::tag(offer.key.group);
    ui.text_colored(colour, glyph);
    ui.same_line();
    ui.text(leaf);
    ui.text_disabled(kind_line);
    {
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + CARD_W);
        ui.text_wrapped(path);
        ui.text_disabled(place);
        if !offer.note.is_empty() {
            ui.text_disabled(&offer.note);
        }
    }
}

fn key_text(key: &TagKey) -> String {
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

/// The browser's card: the words, and why there is no picture.
#[cfg(not(feature = "native"))]
#[derive(Default)]
pub(crate) struct Card {
    /// The card's height last frame, to keep it on screen.
    height: f32,
}

#[cfg(not(feature = "native"))]
impl Card {
    /// Draw the card for what was offered, after every window has had its
    /// chance to [`offer`].
    pub(crate) fn draw(&mut self, ui: &Ui, app: &App) {
        let Some(offer) = offered(ui) else { return };
        let viewport = ui.main_viewport();
        let pos = card_pos(offer.min, offer.max, [CARD_W + 16.0, self.height], viewport.work_pos(), viewport.work_size());
        // SAFETY: a plain next-window request on the UI thread, read by the
        // tooltip begun next (condition 1 is Always).
        unsafe {
            use dear_imgui_rs::sys;
            sys::igSetNextWindowPos(sys::ImVec2 { x: pos[0], y: pos[1] }, 1, sys::ImVec2 { x: 0.0, y: 0.0 });
        }
        let Some(_tip) = ui.begin_tooltip() else { return };
        ui.dummy([CARD_W, 0.0]);
        words(ui, app, &offer);
        if peek_kind(offer.key.group) != PeekKind::Info {
            ui.text_disabled("Its picture or sound is not in the browser");
        }
        self.height = ui.window_size()[1];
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
    /// The first bitmap a shader or legacy particle reaches, labelled as
    /// such: it is not the rendered result.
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
        b"PRTM" | b"shad" => PeekKind::Texture,
        _ if crate::app::kinds::kind(group).preview == crate::app::kinds::Preview::ModelRender => PeekKind::Picture,
        _ => PeekKind::Info,
    }
}
