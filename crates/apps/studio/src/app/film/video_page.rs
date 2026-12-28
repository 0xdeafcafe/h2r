//! The videos of films in a browser: the page's encoder writes them, this tab
//! has them until it closes, and they go nowhere but into the downloads
//! (docs/apps/studio-web/web-editor.md, "A film's video").

use std::path::PathBuf;

use film_view::FilmView;
use short_film::{Backdrop, Film};

use super::video::{Make, Making};
use crate::app::App;
use crate::app::art_reads::is_reading;
use crate::app::film_render::AudioClip;
use crate::web::start::{Ask, FilmAsk, FilmHeard};

/// `name.mp4`, or with the first number no other video here has.
fn free(name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let first = format!("{name}.mp4");
    if !taken(&first) {
        return first;
    }
    (2..).map(|n| format!("{name} {n}.mp4")).find(|name| !taken(name)).expect("numbers do not end")
}

impl App {
    /// Whether the level the film stands in is whole, and the game's tables are in. `Err(None)` while it is
    /// read.
    pub(super) fn film_level_in(&self, film: &Film) -> Result<(), Option<String>> {
        if let Err(why) = self.film_discs() {
            return Err((!is_reading(&why)).then_some(why));
        }
        let Backdrop::Level { level, .. } = &film.backdrop else { return Ok(()) };
        if let Some(why) = self.film_level_off(level) {
            return Err(Some(why));
        }
        match &self.film.level.behind {
            Some((of, Ok(behind))) if of == level && !behind.reading => Ok(()),
            Some((of, Err(why))) if of == level => Err(Some(why.clone())),
            _ => Err(None),
        }
    }

    pub(super) fn film_render_now(&mut self, film: Film, make: Make, clips: Vec<AudioClip>) -> Result<(), String> {
        let ctx = self.film.gpu.clone().ok_or("There is no graphics device to draw it with")?;
        let mut view = FilmView::new(ctx, self.film_discs()?);
        if let Some((level, behind)) = &self.film.level.behind {
            view.behind(level, behind.clone());
        }
        let done = self.film.videos.finished();
        let name = free(&film.name, &|name| done.iter().any(|v| v.path == PathBuf::from(name)));
        let seconds = film.range.to - film.range.from;
        self.film.videos.now = Some(Making::begun(PathBuf::from(&name), make, seconds));
        self.film.videos.exports.start(name, film, seconds, make.options(), view, &clips).map_err(|why| format!("{why:#}"))
    }

    /// Once a frame: the next picture of the video, and what the page's
    /// encoder is to be asked.
    pub(super) fn film_video_steps(&mut self) {
        self.film.videos.exports.step();
        for ask in self.film.videos.exports.asks() {
            self.start.ask(Ask::Film(ask));
        }
    }

    /// What the page's encoder says of the video.
    pub(crate) fn film_video_heard(&mut self, what: FilmHeard) {
        self.film.videos.exports.heard(what);
    }

    /// A finished video in a tab of its own.
    pub(super) fn film_video_play(&mut self, n: usize) -> Result<String, String> {
        let name = self.film.videos.of(n)?.path.to_string_lossy().into_owned();
        self.start.ask(Ask::Film(FilmAsk::Play(name)));
        Ok(String::new())
    }

    pub(super) fn film_video_show(&mut self, n: usize) -> Result<String, String> {
        let name = self.film.videos.of(n)?.path.to_string_lossy().into_owned();
        self.start.ask(Ask::Film(FilmAsk::Download(name.clone())));
        Ok(format!("Your browser downloads {name}"))
    }
}
