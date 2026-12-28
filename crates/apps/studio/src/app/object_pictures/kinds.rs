//! The game's own picture for each kind of thing somebody makes
//! ([`GameArt`]): the marks of its settings pages, its pictures of levels
//! and two of its models. Each is read off the person's disc on a worker the
//! first time a card asks, and kept beside the palettes' pictures.

use std::sync::Arc;

use super::cutout::cropped;
use super::{What, draw, drawn, kept_in, key};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::palettes::whole_of;
use crate::app::tags_side::{Job, Located, Thumb, ThumbCache};
use crate::ui::kit::game_art::GameArt;

/// Goes up when one is picked or framed another way.
const PICKED: u32 = 1;
/// The most of a sixteen by nine frame a cut-out takes, so that a card of
/// three by two, which covers its picture's middle, still has all of it.
const ROOM: [f32; 2] = [0.76, 0.84];
/// Alpha under this is the compression's, not the drawing's.
const FAINT: u8 = 8;
/// The light line round the game's pictures of levels, in pixels.
const RIM: u32 = 4;

/// Where the game has it.
fn what(art: GameArt) -> What {
    const PROFILE: &str = r"ui\screens\game_shell\settings_screen\player_profile\edit_profile";
    const VARIANT: &str = r"ui\screens\game_shell\settings_screen\variant_settings\edit_variant";
    let image = |map: &str, path: &str, image| What::Image { path: path.to_owned(), image, maps: vec![map.to_owned()] };
    let model = |group: &str, path: &str| What::Model {
        group: group.to_owned(),
        path: path.to_owned(),
        maps: vec!["coagulation".to_owned()],
        leafy: false,
    };
    match art {
        // Two loudspeakers, a headset with its microphone, the Chief's
        // helmet, a television with subtitles.
        GameArt::Sound => image("mainmenu", PROFILE, 2),
        GameArt::Voice => image("mainmenu", PROFILE, 3),
        GameArt::Hud => image("mainmenu", PROFILE, 1),
        GameArt::Film => image("mainmenu", PROFILE, 5),
        // The seven game types' marks.
        GameArt::GameType => image("mainmenu", VARIANT, 3),
        GameArt::Vehicle => model("vehi", r"objects\vehicles\warthog\warthog"),
        GameArt::Weapon => model("weap", r"objects\weapons\rifle\battle_rifle\battle_rifle"),
        GameArt::Picture => image("coagulation", r"objects\vehicles\warthog\bitmaps\chassis", 0),
        GameArt::Level => image("coagulation", r"ui\global_bitmaps\map_shots\map_mp_coagulation", 0),
        GameArt::Building => image("zanzibar", r"ui\global_bitmaps\map_shots\map_mp_zanzibar", 0),
        GameArt::Sky => image("mainmenu", r"ui\code_global_bitmaps\multiplayer0", 0),
    }
}

/// It stands on a card's own ground, and does not fill it.
fn cut_out(art: GameArt) -> bool {
    !matches!(art, GameArt::Picture | GameArt::Level | GameArt::Building | GameArt::Sky)
}

/// Those of one disc.
#[derive(Default)]
pub(super) struct Kinds {
    disc: Option<String>,
    /// Its worker, while it has something to do: the maps it reads are
    /// closed with it.
    cache: Option<ThumbCache>,
    /// What came of each asked for.
    done: [Option<Option<Arc<Picture>>>; GameArt::LEN],
}

impl Kinds {
    /// Take what the worker has finished. Why any of it could not be read.
    fn take(&mut self) -> Vec<String> {
        let Some(cache) = &mut self.cache else { return Vec::new() };
        let mut problems = Vec::new();
        cache.poll();
        for art in GameArt::ALL {
            let done = &mut self.done[art as usize];
            match cache.get(art.key()) {
                Thumb::Ready(picture) if done.is_none() => *done = Some(Some(Arc::clone(picture))),
                Thumb::Failed(why) if done.is_none() => {
                    *done = Some(None);
                    problems.push(format!("The game's picture {} was not read: {why}", art.key()));
                }
                _ => {}
            }
        }
        if cache.pending() == 0
            && let Some(cache) = self.cache.take()
        {
            cache.leave();
        }
        problems
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The game's picture for a kind of thing, asked for when it is new.
    /// None until it is there, and while there is no whole disc.
    pub(crate) fn game_art(&mut self, art: GameArt) -> Option<Arc<Picture>> {
        // In a window the disc is told apart between frames (`ready_work`).
        if self.no_window {
            self.palettes_turn();
        }
        let kinds = &mut self.object_thumbnails.kinds;
        if kinds.disc.as_deref() != self.palettes.disc() {
            let old = std::mem::replace(kinds, Kinds { disc: self.palettes.disc().map(str::to_owned), ..Kinds::default() });
            if let Some(cache) = old.cache {
                cache.leave();
            }
        }
        let disc = kinds.disc.clone()?;
        for why in kinds.take() {
            self.info(why);
        }
        let kinds = &self.object_thumbnails.kinds;
        if let Some(done) = &kinds.done[art as usize] {
            return done.clone();
        }
        if kinds.cache.as_ref().is_none_or(|cache| matches!(cache.get(art.key()), Thumb::Unasked)) {
            let places = self.disc_places();
            let kept = key(&disc, &format!("kind {PICKED} {}", art.key()));
            let job: Job = Box::new(move || {
                let render = move || {
                    let source = whole_of(&places).ok_or("the disc is not where it was")?;
                    made(art, drawn(disc, Arc::new(source), &what(art), draw::LARGE)?)
                };
                Ok(Located { key: kept, render: Box::new(render) })
            });
            self.object_thumbnails.kinds.cache.get_or_insert_with(|| ThumbCache::at(kept_in())).request(art.key(), job);
        }
        crate::perf::keep_drawing("The game's pictures");
        None
    }
}

/// `picture` as a card shows it.
fn made(art: GameArt, mut picture: Picture) -> Result<Picture, String> {
    if cut_out(art) {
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
        assert!(made(GameArt::Sound, solid(40, 40, [200, 200, 200, 3])).is_err());
        for x in 10..20 {
            picture.rgba[(20 * 40 + x) * 4 + 3] = 255;
        }
        let made = made(GameArt::Sound, picture).unwrap();
        assert_eq!(cropped(&made).map(|p| [p.width, p.height]), Some([10, 1]));
    }

    #[test]
    fn a_picture_that_fills_its_card_loses_its_rim_and_its_alpha() {
        let made = made(GameArt::Level, solid(220, 207, [90, 80, 70, 12])).unwrap();
        assert_eq!([made.width, made.height], [212, 199]);
        assert!(made.rgba.as_chunks::<4>().0.iter().all(|p| *p == [90, 80, 70, 255]));
        assert!(whole(&solid(8, 8, [1; 4])).is_none());
    }

    #[test]
    fn with_no_disc_no_card_has_one_and_nothing_is_asked_for() {
        let mut app = App::new();
        for art in GameArt::ALL {
            assert!(app.game_art(art).is_none());
        }
        assert!(app.object_thumbnails.kinds.cache.is_none());
    }
}
