use cine_edit::key_curves::{Curve, Keyed};
use sound_edit::{Wave, lipsync, mouth, words};

use crate::document::require;
use crate::*;

const DUCK_GAIN: f32 = 0.31;
const DUCK_ATTACK: f64 = 0.10;
const DUCK_RELEASE: f64 = 0.22;

impl Recording {
    pub fn from_wave(id: Id, name: impl Into<String>, wave: Wave) -> Self {
        Self {
            id,
            name: name.into(),
            sample_rate: wave.rate,
            channels: wave.channels,
            samples: wave.pcm.into(),
        }
    }

    pub fn duration(&self) -> f64 {
        self.samples.len() as f64 / (f64::from(self.channels) * f64::from(self.sample_rate))
    }
}

impl Line {
    /// Place the line's words using the Lips tool's audio analysis and store
    /// its mouth curves in seconds. With no words, follow the heard sound.
    /// The caller picks the recording or game sound separately.
    pub fn time_speech(&mut self, wave: &Wave) -> Result<(), String> {
        require(
            wave.rate > 0
                && wave.channels > 0
                && !wave.pcm.is_empty()
                && wave.pcm.len().is_multiple_of(usize::from(wave.channels)),
            "Give the line audio with a sample rate, channels and whole samples",
        )?;
        let seconds = wave.frames() as f64 / f64::from(wave.rate);
        let hz = f64::from(lipsync::HZ);
        let ticks = lipsync::ticks(wave.frames(), wave.rate);
        let (words, keys) = if words::split(&self.text).next().is_some() {
            let fitted = words::fit(wave, ticks, &self.text)?;
            let keys = mouth_in_seconds(ticks, |tick| words::shapes_at(&fitted, tick))?;
            let timed = fitted
                .into_iter()
                .filter_map(|word| {
                    let span = Span {
                        from: word.from / hz,
                        to: (word.to / hz).min(seconds),
                    };
                    (span.from < span.to).then_some(Word {
                        text: word.text,
                        span,
                    })
                })
                .collect();
            (timed, keys)
        } else {
            let heard = mouth::hear(wave, ticks, &mouth::Options::default())?;
            (
                Vec::new(),
                mouth_in_seconds(ticks, |tick| heard.keys.weights_at(tick))?,
            )
        };
        let end = self.span.from + seconds;
        let span = Span {
            from: self.span.from,
            to: end,
        };
        span.check()?;
        self.span = span;
        self.words = words;
        self.mouth = Some(keys);
        Ok(())
    }
}

fn mouth_in_seconds(ticks: usize, sample: impl Fn(f64) -> Amounts) -> Result<MouthKeys, String> {
    let mut sampled = [const { Vec::new() }; words::Shape::ALL.len()];
    for tick in 0..ticks {
        for (shape, weight) in sample(tick as f64).iter() {
            sampled[shape as usize].push(weight);
        }
    }
    let mut keys = MouthKeys::default();
    for shape in words::Shape::ALL {
        let values = &sampled[shape as usize];
        if values.iter().any(|&value| value > 0.0) {
            let curve = Curve::from_samples(0.0, f64::from(lipsync::HZ).recip(), values, 0.02)
                .map_err(|why| why.to_string())?;
            keys.set(shape, Keyed::Curve(curve))
                .map_err(|why| why.to_string())?;
        }
    }
    Ok(keys)
}

/// Assemble export-relative sound events from the same timeline as the frame
/// evaluator. Gain is linear. Actual decoding and mixing belong to the caller.
pub fn sound_plan(film: &Film) -> SoundPlan {
    let duration = film.range.duration();
    let mut cues = Vec::new();
    for line in &film.lines {
        if let Some(source) = &line.audio
            && let Some(event) = event(
                film,
                line.id,
                Bus::Dialogue,
                source,
                line.span,
                0.0,
                line.gain,
                false,
            )
        {
            cues.push(event);
        }
    }
    for (bus, lane) in [(Bus::Sound, &film.sounds), (Bus::Music, &film.music)] {
        for cue in lane {
            if let Some(event) = event(
                film,
                cue.id,
                bus,
                &cue.source,
                cue.span,
                cue.offset,
                cue.gain,
                cue.looped,
            ) {
                cues.push(event);
            }
        }
    }
    cues.sort_by(|a, b| {
        a.span
            .from
            .total_cmp(&b.span.from)
            .then_with(|| a.id.cmp(&b.id))
    });

    let duck = cues
        .iter()
        .filter(|cue| cue.bus == Bus::Dialogue && cue.gain > 0.0)
        .map(|cue| Duck {
            span: cue.span,
            gain: DUCK_GAIN,
            attack: DUCK_ATTACK,
            release: DUCK_RELEASE,
        })
        .collect();

    SoundPlan {
        duration,
        cues,
        duck,
    }
}

fn event(
    film: &Film,
    id: Id,
    bus: Bus,
    source: &AudioSource,
    span: Span,
    offset: f64,
    gain: f32,
    looped: bool,
) -> Option<SoundEvent> {
    let from = span.from.max(film.range.from);
    let mut to = span.to.min(film.range.to);
    if !looped
        && let AudioSource::Recording { id } = source
        && let Some(recording) = film.recordings.iter().find(|recording| recording.id == *id)
    {
        to = to.min(span.from + recording.duration() - offset);
    }
    (from < to).then(|| SoundEvent {
        id,
        bus,
        source: source.clone(),
        span: Span {
            from: from - film.range.from,
            to: to - film.range.from,
        },
        offset: offset + from - span.from,
        gain,
        looped,
    })
}

impl SoundPlan {
    /// Linear gain for an event at this export-relative time, with ducking.
    /// Overlapping lines share attenuation and never multiply it together.
    pub fn gain_at(&self, event: &SoundEvent, time: f64) -> f32 {
        if !event.span.contains(time) {
            return 0.0;
        }
        if event.bus != Bus::Music {
            return event.gain;
        }
        let duck = self
            .duck
            .iter()
            .map(|duck| duck.at(time))
            .fold(1.0, f32::min);
        event.gain * duck
    }
}

impl Duck {
    fn at(self, time: f64) -> f32 {
        let part = if time < self.span.from {
            (self.span.from - time) / self.attack
        } else {
            (time - self.span.to).max(0.0) / self.release
        };
        let eased = cine_edit::Ease::EaseInOut.of(part) as f32;
        self.gain + (1.0 - self.gain) * eased
    }
}
