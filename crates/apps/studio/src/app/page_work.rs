//! What pages do between frames, whichever page is in front: a video a take
//! is read from, a face that is played, a short film's playhead and the video
//! that is made of it. The window runs it each frame, a browser too, and
//! `h2studio --serve` each turn (`Api::serve_once`).

use super::App;

impl App {
    /// One turn of it, `seconds` after the last. `draws` is the device a
    /// short film's video is drawn with, where there is a window's.
    pub(crate) fn pages_tick(&mut self, seconds: f32, draws: Option<&gfx::GfxContext>) {
        self.mocap_tick(seconds);
        #[cfg(feature = "native")]
        self.faces_tick(seconds);
        if self.film.gpu.is_none() {
            self.film.gpu = draws.cloned();
        }
        self.film_tick(f64::from(seconds));
    }
}
