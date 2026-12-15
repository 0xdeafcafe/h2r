//! Incursion's optional Custom Games map picture (docs/extensions/game/party-lobby.md).
//! The lobby still holds a real map. Its picture stays available everywhere
//! else, including the next frame when the player switches game types.

use content::map_list;
use guest_layout::GuestMemory;
use std::sync::OnceLock;

use super::Picture;

/// Overlay-only cache key. Neither a valid guest datum nor an image index.
pub const KEY: (u32, u16) = (u32::MAX, u16::MAX);

/// Pane 0's unknown_map widget (mods_screen::page_layout::PICTURE).
/// Only called on plain bitmap draws.
fn map_widget(m: &dyn GuestMemory, widget: u32) -> Option<()> {
    let block = m.u16(widget.checked_add(0xa)?).ok()?;
    if block != 2 {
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

pub fn incursion(m: &dyn GuestMemory, widget: u32) -> bool {
    map_widget(m, widget).is_some()
        && crate::incursion_menu::custom(m)
        && crate::pause_change_map::lobby_variant(m)
            .is_some_and(|record| crate::incursion_menu::is_incursion(&record))
        && crate::health::loaded_map_name(m).is_ok_and(|map| super::is_mainmenu(&map))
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

/// Read once on first use. A missing or unreadable image leaves the panel bare.
pub fn picture() -> Option<&'static Picture> {
    static IMAGE: OnceLock<Option<Picture>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let path = crate::native_map::data_root()?.join("incursion/lobby.png");
            let bytes = match hostfs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
                Err(e) => {
                    logging::warn!(target: "incursion", "{}: {e}", path.display());
                    return None;
                }
            };
            decode(&bytes)
                .map_err(|why| {
                    logging::warn!(target: "incursion", "{}: {why}", path.display());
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
        assert!(map_widget(&m, widget).is_some());
        m.put_u16(widget + 0xa, 1);
        assert!(map_widget(&m, widget).is_none());
        m.put_u16(widget + 0xa, 2).put_u16(screen + 0x142c, 1);
        assert!(map_widget(&m, widget).is_none());
        m.put_u16(screen + 0x142c, 0).put_u32(screen + 0x70, 9);
        assert!(map_widget(&m, widget).is_none());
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
