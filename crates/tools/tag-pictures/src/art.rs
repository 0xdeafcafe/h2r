//! The game's own picture for each kind of thing somebody makes: the marks
//! of its settings pages, its pictures of levels and two of its models. By
//! the key Studio has for each (`ui/kit/game_art.rs`).

use crate::Picture;
use crate::draw::cropped;

/// Goes up when one is picked or framed another way.
pub const PICKED: u32 = 1;
/// The most of a sixteen by nine frame a cut-out takes, so that a card of
/// three by two, which covers its picture's middle, still has all of it.
const ROOM: [f32; 2] = [0.76, 0.84];
/// Alpha under this is the compression's, not the drawing's.
const FAINT: u8 = 8;
/// The light line round the game's pictures of levels, in pixels.
const RIM: u32 = 4;

/// Where the game has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The map that is read for it, by its file name without `.map`.
    pub map: &'static str,
    pub path: &'static str,
    pub of: Of,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// This image of a bitmap.
    Image(usize),
    /// An object of this group, at rest.
    Model(&'static [u8; 4]),
}

/// Where the game has the one Studio calls `key`.
pub fn place(key: &str) -> Option<Place> {
    const PROFILE: &str = r"ui\screens\game_shell\settings_screen\player_profile\edit_profile";
    const VARIANT: &str = r"ui\screens\game_shell\settings_screen\variant_settings\edit_variant";
    let image = |map, path, image| Some(Place { map, path, of: Of::Image(image) });
    let model = |group, path| Some(Place { map: "coagulation", path, of: Of::Model(group) });
    match key {
        // Two loudspeakers, a headset with its microphone, the Chief's
        // helmet, a television with subtitles.
        "game:sound" => image("mainmenu", PROFILE, 2),
        "game:voice" => image("mainmenu", PROFILE, 3),
        "game:hud" => image("mainmenu", PROFILE, 1),
        "game:film" => image("mainmenu", PROFILE, 5),
        // The seven game types' marks.
        "game:game-type" => image("mainmenu", VARIANT, 3),
        "game:vehicle" => model(b"vehi", r"objects\vehicles\warthog\warthog"),
        "game:weapon" => model(b"weap", r"objects\weapons\rifle\battle_rifle\battle_rifle"),
        "game:picture" => image("coagulation", r"objects\vehicles\warthog\bitmaps\chassis", 0),
        "game:level" => image("coagulation", r"ui\global_bitmaps\map_shots\map_mp_coagulation", 0),
        "game:building" => image("zanzibar", r"ui\global_bitmaps\map_shots\map_mp_zanzibar", 0),
        "game:sky" => image("mainmenu", r"ui\code_global_bitmaps\multiplayer0", 0),
        _ => None,
    }
}

/// It stands on a card's own ground, and does not fill it.
fn cut_out(key: &str) -> bool {
    !matches!(key, "game:picture" | "game:level" | "game:building" | "game:sky")
}

/// The one called `key`, read as `picture`, as a card shows it.
pub fn made(key: &str, mut picture: Picture) -> Result<Picture, String> {
    if cut_out(key) {
        for pixel in picture.rgba.as_chunks_mut::<4>().0 {
            if pixel[3] < FAINT {
                pixel[3] = 0;
            }
        }
        cropped(&picture).map(|crop| framed(&crop)).ok_or_else(|| "it is empty".to_owned())
    } else {
        whole(&picture).ok_or_else(|| "it is empty".to_owned())
    }
}

/// A cut-out in the middle of a clear frame of sixteen by nine.
fn framed(cut: &Picture) -> Picture {
    let height = (cut.height as f32 / ROOM[1]).max(cut.width as f32 / ROOM[0] * 9.0 / 16.0).ceil() as u32;
    let width = (height * 16).div_ceil(9);
    let mut rgba = vec![0; (width * height * 4) as usize];
    let [left, top] = [(width - cut.width) / 2, (height - cut.height) / 2];
    let stride = (cut.width * 4) as usize;
    for (y, row) in (top..).zip(cut.rgba.chunks_exact(stride)) {
        let at = ((y * width + left) * 4) as usize;
        rgba[at..at + stride].copy_from_slice(row);
    }
    Picture { width, height, rgba }
}

/// A picture that fills its card: without its rim, and with none of the
/// alpha, which in the game says how it shines.
fn whole(picture: &Picture) -> Option<Picture> {
    let [width, height] = [picture.width, picture.height].map(|side| side.saturating_sub(2 * RIM));
    if width == 0 || height == 0 || picture.rgba.len() != (picture.width * picture.height * 4) as usize {
        return None;
    }
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in RIM..RIM + height {
        let at = ((y * picture.width + RIM) * 4) as usize;
        rgba.extend_from_slice(&picture.rgba[at..at + (width * 4) as usize]);
    }
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    Some(Picture { width, height, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, pixel: [u8; 4]) -> Picture {
        Picture { width, height, rgba: pixel.repeat((width * height) as usize) }
    }

    #[test]
    fn a_cut_out_keeps_all_of_itself_in_a_card_of_three_by_two() {
        for cut in [solid(300, 20, [9; 4]), solid(20, 300, [9; 4]), solid(90, 80, [9; 4])] {
            let frame = framed(&cut);
            assert!((frame.width as f32 / frame.height as f32 - 16.0 / 9.0).abs() < 0.05);
            // Such a card covers itself with the frame's middle.
            let seen = frame.height as f32 * 1.5;
            assert!(seen >= cut.width as f32, "{} in {seen}", cut.width);
            assert_eq!(cropped(&frame).map(|p| [p.width, p.height]), Some([cut.width, cut.height]));
        }
    }

    #[test]
    fn what_the_compression_left_is_not_part_of_the_drawing() {
        let mut picture = solid(40, 40, [200, 200, 200, 3]);
        assert!(made("game:sound", solid(40, 40, [200, 200, 200, 3])).is_err());
        for x in 10..20 {
            picture.rgba[(20 * 40 + x) * 4 + 3] = 255;
        }
        let made = made("game:sound", picture).unwrap();
        assert_eq!(cropped(&made).map(|p| [p.width, p.height]), Some([10, 1]));
    }

    #[test]
    fn a_picture_that_fills_its_card_loses_its_rim_and_its_alpha() {
        let made = made("game:level", solid(220, 207, [90, 80, 70, 12])).unwrap();
        assert_eq!([made.width, made.height], [212, 199]);
        assert!(made.rgba.as_chunks::<4>().0.iter().all(|p| *p == [90, 80, 70, 255]));
        assert!(whole(&solid(8, 8, [1; 4])).is_none());
    }
}
