//! The menu pointer's cursor, for the display renderer
//! (`native_render::cursor`, docs/extensions/game/ui-screens.md, "Pointer"):
//! where the pointer is (`input::pointer`), whether the primary button is
//! held, and which species' art the active player's profile takes.
//!
//! Enabled packages can assign a set to either profile. Unassigned profiles
//! take `content/ui/art/cursor-{human,covenant}[-pressed].png`. The renderer
//! reads each variant once, so install the sets before the first menu.

mod package;

pub use package::{HeadsetCursor, buttons, headset, headset_settings, install, revision};

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};

use guest_layout::memory::GuestMemory;
use live_telemetry::layout;

/// The art's directory.
pub const DIR: &str = "content/ui/art";

/// The profile's model byte for an Elite (`layout::APPEARANCE_MODEL`, "likely":
/// -1 for none, 0 Spartan, 1 Elite).
const ELITE: u8 = 1;

/// Whether the active player's profile is an Elite; written at each pad read
/// ([`note_species`]), read by the render thread.
static COVENANT: AtomicBool = AtomicBool::new(false);

/// The local headset cursor uses the same profile as the desktop.
pub fn covenant() -> bool {
    COVENANT.load(Relaxed)
}

// The pointer tap changes this when a receiver opens or closes, including
// a dialog over another menu. A hand press belongs to just one receiver.
static RECEIVER: AtomicU32 = AtomicU32::new(0);

pub(crate) fn receiver_changed() {
    RECEIVER.fetch_add(1, Relaxed);
}

pub fn receiver_generation() -> u32 {
    RECEIVER.load(Relaxed)
}

// While the Quest owns the menu, an absent ray means no hover. In
// particular, do not fall back to a stationary mouse on the Mac.
static PANEL_HAND: AtomicU8 = AtomicU8::new(u8::MAX);

pub fn set_panel_hand(hand: Option<u8>) {
    PANEL_HAND.store(hand.unwrap_or(u8::MAX), Relaxed);
}

pub(crate) fn panel_hand() -> Option<u8> {
    let h = PANEL_HAND.load(Relaxed);
    (h < 2).then_some(h)
}

/// The species of the model byte: Elite takes covenant art, anything else
/// (Spartan, no choice, an unreadable profile) human.
pub fn is_covenant(model: Option<u8>) -> bool {
    model == Some(ELITE)
}

/// The model byte of controller `port`'s profile: the appearance block the
/// signed-in profile copy holds (`live_appearance`), `None` when no profile
/// is loaded there.
pub fn model_byte(m: &dyn GuestMemory, port: u32) -> Option<u8> {
    let slot = layout::PLAYER_SLOTS + port * layout::PLAYER_SLOT_SIZE;
    let flags = m.u32(slot + layout::PLAYER_SLOT_FLAGS).ok()?;
    if flags & layout::PLAYER_SLOT_SIGNED_IN == 0 {
        return None;
    }
    m.u8(slot + layout::PLAYER_SLOT_PROFILE + layout::PROFILE_APPEARANCE + layout::APPEARANCE_MODEL)
        .ok()
}

/// Reads the active player's (controller 0's) species from the guest; the
/// pointer tap calls it at each pad read.
pub fn note_species(m: &dyn GuestMemory) {
    COVENANT.store(is_covenant(model_byte(m, 0)), Relaxed);
}

/// The art file of a variant.
pub fn file(covenant: bool, pressed: bool) -> String {
    format!(
        "{DIR}/cursor-{}{}.png",
        if covenant { "covenant" } else { "human" },
        if pressed { "-pressed" } else { "" }
    )
}

#[cfg(feature = "gpu")]
pub struct GameCursor;

#[cfg(feature = "gpu")]
impl native_render::cursor::CursorSource for GameCursor {
    fn menu_up(&self) -> bool {
        input::pointer::menu_up()
    }

    fn now(&mut self) -> Option<native_render::cursor::CursorNow> {
        use input::pointer::{self, Button};
        // The same display ops are replayed into both streamed eyes.
        // Leave menu_up() intact so Pause still selects a flat draw.
        if !pointer::menu_up() || panel_hand().is_some() {
            return None;
        }
        let id = pointer::active();
        Some(native_render::cursor::CursorNow {
            pos: pointer::pos(id)?,
            pressed: pointer::held(id, Button::Primary),
            covenant: covenant(),
        })
    }

    fn image(&mut self, covenant: bool, pressed: bool) -> Option<native_render::overlay::MovieImage> {
        let (width, height, rgba) = if let Some(pixels) = package::desktop(covenant, pressed) {
            (128, 128, pixels)
        } else {
            let path = file(covenant, pressed);
            match crate::campaign_cards::read_png(std::path::Path::new(&path)) {
                Ok(p) => p,
                Err(e) => return logging::gap!(None, "menu cursor: {path}: {e}; the cursor draws nothing"),
            }
        };
        let bgra: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        Some(native_render::overlay::MovieImage { movie: 0, frame: 0, width, height, bgra: bgra.into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn profile(model: u8, flags: u32) -> FakeGuest {
        let mut m = FakeGuest::new();
        let slot = layout::PLAYER_SLOTS;
        m.map(slot, layout::PLAYER_SLOT_SIZE);
        m.put_u32(slot + layout::PLAYER_SLOT_FLAGS, flags);
        m.put_u8(
            slot + layout::PLAYER_SLOT_PROFILE + layout::PROFILE_APPEARANCE + layout::APPEARANCE_MODEL,
            model,
        );
        m
    }

    #[test]
    fn an_elite_profile_takes_covenant_art_and_everything_else_human() {
        let signed = layout::PLAYER_SLOT_SIGNED_IN;
        assert_eq!(model_byte(&profile(1, signed), 0), Some(1));
        assert!(is_covenant(model_byte(&profile(1, signed), 0)));
        assert!(!is_covenant(model_byte(&profile(0, signed), 0)), "Spartan");
        assert!(!is_covenant(model_byte(&profile(0xff, signed), 0)), "no choice");
        assert!(!is_covenant(model_byte(&profile(1, 0), 0)), "no profile loaded");
        assert!(!is_covenant(None));
    }

    #[test]
    fn the_files_are_the_four_variants() {
        assert_eq!(file(false, false), "content/ui/art/cursor-human.png");
        assert_eq!(file(false, true), "content/ui/art/cursor-human-pressed.png");
        assert_eq!(file(true, false), "content/ui/art/cursor-covenant.png");
        assert_eq!(file(true, true), "content/ui/art/cursor-covenant-pressed.png");
    }
}
