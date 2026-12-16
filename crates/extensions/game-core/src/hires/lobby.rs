//! Incursion's Custom Games map picture (docs/extensions/game/party-lobby.md).
//! The lobby still holds a real map. Its picture stays available everywhere
//! else, including the next frame when the player switches game types.

use content::map_list;
use guest_layout::GuestMemory;
use std::sync::OnceLock;

use super::Picture;

/// Overlay-only cache key. Neither a valid guest datum nor an image index.
pub const KEY: (u32, u16) = (u32::MAX, u16::MAX);

/// Pane 0 of pregame_lobby. Text and bitmap block indices are independent.
fn lobby_widget(m: &dyn GuestMemory, widget: u32, index: u16) -> Option<()> {
    let block = m.u16(widget.checked_add(0xa)?).ok()?;
    if block != index {
        return None;
    }
    let screen = m
        .u32(widget.checked_add(crate::list_class::WIDGET_PARENT)?)
        .ok()?;
    (screen != 0
        && m.u32(screen.checked_add(0x70)?).ok()? == crate::lobby_options::SCREEN
        && m.u16(screen.checked_add(0x142c)?).ok()? == 0)
        .then_some(())
}

fn generated(m: &dyn GuestMemory) -> bool {
    crate::lobby_mode::map_locked(m)
        && crate::health::loaded_map_name(m).is_ok_and(|map| super::is_mainmenu(&map))
}

/// Pane 0's unknown_map widget (mods_screen::page_layout::PICTURE).
/// Only called on plain bitmap draws.
pub fn incursion(m: &dyn GuestMemory, widget: u32) -> bool {
    lobby_widget(m, widget, 2).is_some() && generated(m)
}

/// The separate mapname_format line contains a localized prefix and the
/// U+E408 token. Omit the whole draw before token expansion, keeping the
/// original widget intact for the next variant. Block 2 names the game.
pub fn omit_map_line(m: &dyn GuestMemory, widget: u32) -> bool {
    const TEXT_KIND: u32 = 6;
    widget.checked_add(4).and_then(|at| m.u32(at).ok()) == Some(TEXT_KIND)
        && lobby_widget(m, widget, 3).is_some()
        && generated(m)
}

/// Keep the action on the right, clear of the options over the left side.
/// The normal preview scaler supplies the silhouette and vertical crop.
fn right_crop(w: usize, h: usize, pixels: &mut Vec<u8>) -> usize {
    let width = w.min((h * map_list::PREVIEW_W).div_ceil(map_list::PREVIEW_H));
    if width < w {
        for row in 0..h {
            let end = (row + 1) * w * 4;
            pixels.copy_within(end - width * 4..end, row * width * 4);
        }
        pixels.truncate(width * h * 4);
    }
    width
}

fn decode(bytes: &[u8]) -> Result<Picture, String> {
    let (w, h, mut rgba) = map_list::decode_image(bytes)?;
    let width = right_crop(w, h, &mut rgba);
    Ok(Picture {
        width: map_list::LARGE_W as u32,
        height: map_list::LARGE_H as u32,
        rgba: map_list::preview_large_from_rgba(width, h, &rgba, None).into(),
    })
}

// The temporary label belongs to the bundled illustration only. Draw it
// after scaling, inside the upper right corner away from Quick Options.
fn placeholder() -> Result<Picture, String> {
    let mut image = decode(include_bytes!("../../../../../content/incursion/lobby.png"))?;
    let pixels = std::sync::Arc::make_mut(&mut image.rgba);
    const TEXT: &[u8] = b"PLACEHOLDER / WIP";
    const SCALE: usize = 4;
    let width = image.width as usize;
    let left = width - 24 - (TEXT.len() * 6 + 6) * SCALE;
    for y in 0..13 * SCALE {
        for x in left..width - 24 {
            let col = (x - left) / SCALE;
            let row = y / SCALE;
            let ink = if col >= 3 && (3..10).contains(&row) {
                let i = (col - 3) / 6;
                let bit = (col - 3) % 6;
                let glyph = match TEXT.get(i).copied() {
                    Some(b'P') => [30, 17, 17, 30, 16, 16, 16],
                    Some(b'L') => [16, 16, 16, 16, 16, 16, 31],
                    Some(b'A') => [14, 17, 17, 31, 17, 17, 17],
                    Some(b'C') => [14, 17, 16, 16, 16, 17, 14],
                    Some(b'E') => [31, 16, 16, 30, 16, 16, 31],
                    Some(b'H') => [17, 17, 17, 31, 17, 17, 17],
                    Some(b'O') => [14, 17, 17, 17, 17, 17, 14],
                    Some(b'D') => [30, 17, 17, 17, 17, 17, 30],
                    Some(b'R') => [30, 17, 17, 30, 20, 18, 17],
                    Some(b'/') => [1, 1, 2, 4, 8, 16, 16],
                    Some(b'W') => [17, 17, 17, 21, 21, 21, 10],
                    Some(b'I') => [31, 4, 4, 4, 4, 4, 31],
                    _ => [0; 7],
                };
                glyph[row - 3] & (16 >> bit) != 0
            } else {
                false
            };
            let at = ((24 + y) * width + x) * 4;
            let colour = if ink || x < left + SCALE {
                [255, 215, 136, 255]
            } else {
                [9, 23, 40, 246]
            };
            pixels[at..at + 4].copy_from_slice(&colour);
        }
    }
    Ok(image)
}

/// Read once on first use. An owner photo replaces the labelled artwork.
pub fn picture() -> Option<&'static Picture> {
    static IMAGE: OnceLock<Option<Picture>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            if let Some(root) = crate::native_map::data_root() {
                let path = root.join("incursion/lobby.png");
                match hostfs::read(&path) {
                    Ok(bytes) => match decode(&bytes) {
                        Ok(photo) => return Some(photo),
                        Err(why) => {
                            logging::warn!(target: "incursion", "{}: {why}", path.display())
                        }
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => logging::warn!(target: "incursion", "{}: {e}", path.display()),
                }
            }
            placeholder()
                .map_err(|why| {
                    logging::warn!(target: "incursion", "bundled lobby image: {why}");
                })
                .ok()
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn bundled_art_has_a_label_and_preserves_the_cut_corner() {
        let art = placeholder().unwrap();
        let pixel = |x: usize, y: usize| &art.rgba[(y * 880 + x) * 4..][..4];
        assert_eq!((art.width, art.height), (880, 828));
        assert_eq!(pixel(436, 36), [255, 215, 136, 255]);
        assert_eq!(pixel(440, 28), [9, 23, 40, 246]);
        assert_eq!(pixel(879, 827)[3], 0);
    }

    #[test]
    fn only_the_custom_lobby_map_widget() {
        let mut m = FakeGuest::new();
        let widget = 0x10000;
        let screen = 0x20000;
        m.map(widget, 0x1000)
            .map(screen, 0x2000)
            .put_u32(widget + crate::list_class::WIDGET_PARENT, screen)
            .put_u16(widget + 0xa, 2)
            .put_u32(screen + 0x70, crate::lobby_options::SCREEN)
            .put_u16(screen + 0x142c, 0);
        assert!(lobby_widget(&m, widget, 2).is_some());
        m.put_u16(widget + 0xa, 1);
        assert!(lobby_widget(&m, widget, 2).is_none());
        m.put_u16(widget + 0xa, 2).put_u16(screen + 0x142c, 1);
        assert!(lobby_widget(&m, widget, 2).is_none());
        m.put_u16(screen + 0x142c, 0).put_u32(screen + 0x70, 9);
        assert!(lobby_widget(&m, widget, 2).is_none());
    }

    #[cfg(feature = "rules")]
    #[test]
    fn incursion_omits_only_the_map_caption_and_restores_it_on_rule_change() {
        use bots::{lobby, phantom::session::at};

        let mut m = FakeGuest::new();
        let (screen, widget, session) = (0x10000, 0x20000, 0x300000);
        let ir = ::rules::compile(::rules::builtin::INCURSION).unwrap();
        let expedition = variants::portable::record_for(&ir, &[]).unwrap();
        m.map(session, 0x8000)
            .put_u8(lobby::NETWORKING, 1)
            .put_u32(lobby::SESSION_TYPE, 1)
            .put_u32(lobby::SESSION, session)
            .put_u32(session + at::STATE, 5)
            .put_u16(
                session + crate::coop_probe::layout::DIFFICULTY,
                crate::coop_probe::NO_DIFFICULTY,
            )
            .put(session + at::VARIANT, expedition.bytes())
            .put(crate::health::CACHE_MAP_NAME, b"mainmenu\0")
            .put_u32(widget + crate::list_class::WIDGET_PARENT, screen)
            .put_u32(screen + 0x70, crate::lobby_options::SCREEN)
            .put_u16(screen + 0x142c, 0)
            .put_u32(widget + 4, 6);

        // No map catalogue or expanded English text is required.
        for block in [0, 1, 2, 3, 4, 48] {
            m.put_u16(widget + 0xa, block);
            assert_eq!(omit_map_line(&m, widget), block == 3);
        }
        m.put_u16(widget + 0xa, 3).put_u32(widget + 4, 8);
        assert!(!omit_map_line(&m, widget));
        m.put_u16(widget + 0xa, 2);
        assert!(incursion(&m, widget));
        m.put_u32(widget + 4, 6).put_u16(widget + 0xa, 3);
        m.put_u16(screen + 0x142c, 1);
        assert!(!omit_map_line(&m, widget));
        m.put_u16(screen + 0x142c, 0);
        let mut other = variants::GameVariant::blank(variants::record::GameType::Slayer);
        other.set_name("Incursion").unwrap();
        m.put(session + at::VARIANT, other.bytes());
        assert!(!omit_map_line(&m, widget));
        m.put_u32(widget + 4, 8).put_u16(widget + 0xa, 2);
        assert!(!incursion(&m, widget));
    }

    #[test]
    fn crop_keeps_the_right_end_of_every_row() {
        let mut pixels: Vec<u8> = (0..40).collect();
        assert_eq!(right_crop(5, 2, &mut pixels), 3);
        assert_eq!(pixels, (8..20).chain(28..40).collect::<Vec<u8>>());
        assert_eq!(right_crop(3, 2, &mut pixels), 3);
        assert!(decode(b"broken").is_err());
    }
}
