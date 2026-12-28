//! A sound as its previews play it: its waveform, its length and a button.

use crate::ui::kit::words;
use dear_imgui_rs::Ui;
use map::TagId;

use super::WAVE_H;
use crate::App;
use crate::app::art_reads::is_reading;
use crate::app::audition::SoundRead;
use crate::app::tag_api;
use crate::theme;
use crate::ui::kit::waveform::Band;

/// What the maps are read from: a path natively, and in the browser how many
/// discs were opened before it.
#[cfg(feature = "native")]
type Source = Option<std::path::PathBuf>;
#[cfg(not(feature = "native"))]
type Source = u32;

type SoundKey = (Source, Option<String>, TagId, u64);

fn sound_key(app: &App, id: TagId) -> SoundKey {
    #[cfg(feature = "native")]
    let source = app.source().map(|source| source.path().to_path_buf());
    #[cfg(not(feature = "native"))]
    let source = app.start.discs;
    (source, app.shown_map_name().map(str::to_owned), id, app.shown_tags().rev())
}

struct Audio {
    id: TagId,
    range: usize,
    duration: u64,
    waveform: Vec<[i16; 2]>,
}

/// Whether a sound can be played ([`Sound::heard`]).
pub(crate) enum Heard {
    Reading,
    Failed(String),
    Ready { length: String },
}

#[derive(Default)]
pub(crate) struct Sound {
    current: Option<(SoundKey, Result<Audio, String>)>,
}

impl Sound {
    /// Whether one plays.
    pub(crate) fn playing(app: &App) -> bool {
        app.audition.state().playing
    }

    pub(crate) fn stop(app: &mut App) {
        app.sound_stop();
    }

    /// Whether the sound `id` is not read yet.
    pub(crate) fn is_cold(&self, app: &App, id: TagId) -> bool {
        let key = sound_key(app, id);
        self.current.as_ref().is_none_or(|(old, _)| old != &key)
    }

    /// Play the sound last drawn, or stop it while it plays (the
    /// preview's play button, for a caller with a button of its own).
    /// Does nothing before the sound is read.
    pub(crate) fn toggle(&mut self, app: &mut App) {
        let Some((_, Ok(audio))) = self.current.as_ref() else {
            return;
        };
        if app.audition.state().playing {
            app.sound_stop();
        } else if let Err(error) = app.sound_play(audio.id, audio.range, 0, 0) {
            let why = error.to_string();
            if is_reading(&why) {
                // Another sound took its place: it is read again.
                self.current = None;
            } else {
                app.error(why);
            }
        }
    }

    /// The sound held and the pitch range of it that plays.
    pub(crate) fn held(&self) -> Option<(TagId, usize)> {
        self.current.as_ref().and_then(|(_, got)| got.as_ref().ok()).map(|audio| (audio.id, audio.range))
    }

    /// Read the sound `id` if it is not the one held. In the browser its
    /// bytes may still be on their way: it is asked again then.
    pub(in crate::ui) fn load(&mut self, app: &mut App, id: TagId, looping: bool) {
        if self.is_cold(app, id) {
            let key = sound_key(app, id);
            self.current = match audio(app, id, looping) {
                Err(why) if is_reading(&why) => None,
                got => Some((key, got)),
            };
        }
    }

    /// The sound `id`, read as soon as it can be: what the Tag screen's
    /// Preview pane says of it.
    pub(crate) fn heard(&mut self, app: &mut App, id: TagId, looping: bool) -> Heard {
        // The window does not wait for the read (`App::sound_read`), which
        // the Wave tab shares.
        if !looping && self.is_cold(app, id) {
            match app.sound_read(id) {
                SoundRead::Reading { .. } => return Heard::Reading,
                SoundRead::Failed(e) => return Heard::Failed(e.to_string()),
                SoundRead::Ready { .. } => {}
            }
        }
        self.load(app, id, looping);
        match &self.current {
            Some((_, Ok(audio))) => Heard::Ready { length: seconds(audio.duration) },
            Some((_, Err(why))) => Heard::Failed(why.clone()),
            None => Heard::Reading,
        }
    }

    /// The waveform of the sound held.
    pub(crate) fn wave(&self, ui: &Ui, [w, h]: [f32; 2]) {
        if let Some((_, Ok(audio))) = &self.current {
            Band::Preview.show(ui, &audio.waveform, [w, h]);
        }
    }

    /// The player with its waveform (the command pane's preview).
    #[cfg(feature = "native")]
    pub(crate) fn draw(&mut self, ui: &Ui, app: &mut App, id: TagId, looping: bool) {
        // The read runs on a worker (`App::sound_read`), shared with the
        // Wave tab: while it runs this says so rather than wait on it.
        if !looping && self.is_cold(app, id) {
            match app.sound_read(id) {
                SoundRead::Reading { .. } => {
                    crate::ui::states::loading_step(ui, "Reading the sound");
                    return;
                }
                SoundRead::Failed(e) => {
                    words::wrapped(ui, crate::plain::said(&e.to_string()));
                    return;
                }
                SoundRead::Ready { .. } => {}
            }
        }
        self.load(app, id, looping);
        let Some((_, current)) = self.current.as_ref() else {
            return;
        };
        let audio = match current {
            Ok(audio) => audio,
            Err(message) => {
                words::wrapped(ui, crate::plain::shown(message));
                return;
            }
        };
        // One toggle: play, then stop while it plays; the length is a caption.
        let playing = app.audition.state().playing;
        let (glyph, tip) = match (playing, looping) {
            (true, _) => (crate::theme::icon::STOP, "Stop the sound"),
            (false, true) => (crate::theme::icon::PLAY, "Play the loop sample"),
            (false, false) => (crate::theme::icon::PLAY, "Play the preview"),
        };
        let length = seconds(audio.duration);
        crate::ui::kit::bar::action_group(ui, |row| {
            let edge = crate::ui::kit::tokens::density::control_h();
            let pressed = row.item(edge, |ui| crate::ui::kit::button::icon_button_sized(ui, glyph, "sound-toggle", tip, playing, edge));
            if pressed {
                if playing {
                    app.sound_stop();
                } else if let Err(error) = app.sound_play(audio.id, audio.range, 0, 0) {
                    app.error(error.to_string());
                }
            }
            row.item(ui.calc_text_size(&length)[0], |ui| {
                ui.align_text_to_frame_padding();
                words::muted(ui, &length);
            });
        });
        Band::Preview.show(ui, &audio.waveform, [ui.content_region_avail()[0].clamp(1.0, 480.0), 96.0]);
    }

    /// The waveform and length with no button: the hover card takes no
    /// clicks. The band is laid out at its final height before the sound
    /// is read (a skeleton with `glyph` faint), the waveform fades in over
    /// it, and the caption line is there from the first frame.
    pub(super) fn still(&self, ui: &Ui, id: TagId, app: &App, width: f32, playing: bool, glyph: (&str, [f32; 4])) {
        let read = !self.is_cold(app, id);
        let current = self.current.as_ref().map(|(_, value)| value).filter(|_| read);
        crate::ui::kit::card::picture::preview_slot(ui, "##peek-wave", [width, WAVE_H], glyph, current.is_some(), |a, b, alpha| match current {
            Some(Ok(audio)) => Band::Preview.paint(ui, &audio.waveform, a, [b[0] - a[0], b[1] - a[1]], alpha),
            Some(Err(message)) => Band::unavailable(ui, a, b, alpha, message),
            None => {}
        });
        let state = if ui.io().want_text_input() {
            "Leave search to use Space"
        } else if playing { "Playing · Space stops" } else { "Space plays" };
        let length = match current {
            Some(Ok(audio)) => seconds(audio.duration),
            _ => "\u{2013}.\u{2013}\u{2013} s".to_owned(),
        };
        words::muted(ui, format!("{length}  {state}"));
    }
}

fn seconds(ms: u64) -> String {
    format!("{:.2} s", ms as f64 / 1000.0)
}

fn audio(app: &mut App, id: TagId, looping: bool) -> Result<Audio, String> {
    let id = if looping {
        let fields = tag_api::read_tag(app.shown_tags(), id)?;
        fields["fields"]["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|track| {
                ["sound_loop", "sound_in", "sound_out"]
                    .into_iter()
                    .filter_map(|field| track[field].as_str())
            })
            .find_map(|reference| tag_api::find_tag(app.shown_tags(), reference))
            .ok_or("This looping sound has no sound on its tracks")?
    } else {
        id
    };
    let info = app.sound_info(id).map_err(|error| error.to_string())?;
    let range = info
        .ranges
        .iter()
        .position(|permutations| !permutations.is_empty())
        .ok_or("No sound permutations")?;
    let clip = app
        .sound_clip(id, range, 0)
        .map_err(|error| error.to_string())?;
    Ok(Audio {
        id,
        range,
        duration: clip.duration_ms(),
        waveform: clip.peaks(192),
    })
}
