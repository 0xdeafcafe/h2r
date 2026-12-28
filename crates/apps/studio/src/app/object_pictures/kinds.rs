//! The game's own picture for each kind of thing somebody makes
//! ([`GameArt`]): the marks of its settings pages, its pictures of levels
//! and two of its models. Each is read off the person's disc on a worker the
//! first time a card asks, and kept beside the palettes' pictures.

use std::sync::Arc;

use map::FourCC;
use tag_pictures::art::{self, Of};

use super::{What, draw, drawn, kept_in, key};
use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::palettes::whole_of;
use crate::app::tags_side::{Job, Located, Thumb, ThumbCache};
use crate::ui::kit::game_art::GameArt;

/// Where the game has it.
fn what(art: GameArt) -> Option<What> {
    let place = art::place(art.key())?;
    let (path, maps) = (place.path.to_owned(), vec![place.map.to_owned()]);
    Some(match place.of {
        Of::Image(image) => What::Image { path, image, maps },
        Of::Model(group) => What::Model { group: FourCC(*group).to_string(), path, maps, leafy: false },
    })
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
            let kept = key(&disc, &format!("kind {} {}", art::PICKED, art.key()));
            let job: Job = Box::new(move || {
                let render = move || {
                    let source = whole_of(&places).ok_or("the disc is not where it was")?;
                    let what = what(art).ok_or("the game has none for it")?;
                    art::made(art.key(), drawn(disc, Arc::new(source), &what, draw::LARGE)?)
                };
                Ok(Located { key: kept, render: Box::new(render) })
            });
            self.object_thumbnails.kinds.cache.get_or_insert_with(|| ThumbCache::at(kept_in())).request(art.key(), job);
        }
        crate::perf::keep_drawing("The game's pictures");
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_has_one_for_each() {
        for art in GameArt::ALL {
            assert!(what(art).is_some(), "{}", art.key());
        }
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
