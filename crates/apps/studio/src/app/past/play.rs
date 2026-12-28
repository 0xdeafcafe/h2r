//! Hearing a sound before and after.

use super::detail;
use crate::App;
use crate::app::audition::Clip;
use crate::app::package_journal::dir_of;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Plays side `side` of the sound that is shown from `along` it, a share
    /// of its length. `None` stops.
    pub(super) fn past_play(&mut self, from: Option<(usize, f32)>) -> Result<(), String> {
        self.past.playing = None;
        self.past.reading.sounding = None;
        let Some((side, along)) = from else {
            self.sound_stop();
            return Ok(());
        };
        let gone = || "That sound is not kept".to_owned();

        let (_, detail) = self.past.front().ok_or_else(gone)?;
        let detail = detail.ok_or_else(gone)?;
        let thing = detail.things.get(self.past.page.thing.min(detail.things.len().saturating_sub(1))).ok_or_else(gone)?;
        let file = thing.file.as_ref().ok_or_else(gone)?;
        let dir = dir_of(&self.data_root(), &thing.package)?.ok_or_else(gone)?;
        let wave = detail::sound(&dir, file, side).ok_or_else(gone)?;
        self.past_play_wave(&wave, side, along)
    }

    /// Plays `wave`, which is side `side` of what is shown.
    pub(super) fn past_play_wave(&mut self, wave: &sound_edit::Wave, side: usize, along: f32) -> Result<(), String> {
        let channels = usize::from(wave.channels.max(1));
        let start = (along.clamp(0.0, 1.0) * wave.frames() as f32) as usize;
        let seconds = wave.duration_ms() as f32 / 1000.0;
        let clip = Clip { rate: wave.rate, channels: wave.channels, pcm: wave.pcm[(start * channels).min(wave.pcm.len())..].to_vec().into() };
        self.sound_play_clip(&clip).map_err(|e| e.to_string())?;
        self.past.playing = Some((side, along));
        self.past.reading.sounding = Some((along, seconds));
        Ok(())
    }

    /// Where the sound that plays is by now.
    pub(super) fn past_heard(&mut self) {
        let (Some((side, _)), Some((from, seconds))) = (self.past.playing, self.past.reading.sounding) else { return };
        let state = self.sound_state();
        self.past.playing = (state.playing && state.tag.is_none()).then(|| (side, (from + state.position_ms as f32 / 1000.0 / seconds.max(0.001)).min(1.0)));
        if self.past.playing.is_none() {
            self.past.reading.sounding = None;
        }
    }
}
