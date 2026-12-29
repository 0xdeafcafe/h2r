//! The sound Guilty Spark flies with (docs/apps/studio/spark.md, "His
//! sound"), from the person's own disc beside his model. It is kept in memory
//! alone, as he is. When he makes it is `spark_motion::sound`'s.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use h1_assets::sounds::{Sound, decode_all};
use h1_map::H1Map;
use spark_motion::sound::{DULL, PITCH, Swell};

use super::App;
use super::audition::Output;

/// What he sounds like on the move.
const TAG: &str = "sound\\sfx\\vehicles\\monitor_move";

/// A take of it, one channel.
pub(crate) struct Hum {
    rate: u32,
    samples: Vec<f32>,
    /// How many swells were cut from it: each begins at another place.
    cut: AtomicU32,
}

impl Hum {
    /// From Halo 1. `spark_model::halo2` reads the one of Halo 2.
    pub(super) fn read(map: &H1Map) -> Option<Self> {
        let tag = map.tags().iter().find(|t| t.name.eq_ignore_ascii_case(TAG) && Sound::read(map, t).is_ok())?;
        let sound = Sound::read(map, tag).ok()?;
        let (.., pcm) = decode_all(&sound, map).ok()?.into_iter().next()?;
        let samples = pcm.samples.chunks_exact(pcm.channels).map(|frame| f32::from(frame[0]) / 32768.0).collect();
        Some(Self::new(pcm.rate, samples))
    }

    pub(super) fn new(rate: u32, samples: Vec<f32>) -> Self {
        Self { rate, samples, cut: AtomicU32::new(0) }
    }

    #[cfg(test)]
    pub(super) fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }

    /// The next `swell` of it, stereo at `rate`, lower than it is on the disc
    /// and without its shrill part.
    fn swell(&self, rate: u32, swell: Swell) -> Arc<[f32]> {
        let low = (self.rate as f32 * PITCH) as u32;
        let long = ((swell.seconds * low as f32) as usize).min(self.samples.len());
        let turn = f64::from(self.cut.fetch_add(1, Ordering::Relaxed));
        let from = ((turn * 0.618_034).fract() * (self.samples.len() - long) as f64) as usize;
        let mut part = ::audio::resample::resample_sinc(&self.samples[from..from + long], 1, low, rate);
        let takes = 1.0 - (-std::f32::consts::TAU * DULL / rate as f32).exp();
        let mut level = 0.0;
        for s in &mut part {
            level += (*s - level) * takes;
            *s = level;
        }
        let last = part.len().saturating_sub(1).max(1) as f32;
        part.iter().enumerate().flat_map(|(n, s)| [s * swell.at(n as f32 / last); 2]).collect()
    }

    /// Play it, on a thread and an output of its own: what the person hears
    /// in an editor goes on, and no device is held while he is silent.
    fn play(self: Arc<Self>, swell: Swell) {
        let plays = move || {
            let Ok(output) = Output::device() else { return };
            output.play(self.swell(output.rate(), swell), 0);
            while output.playing() {
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // Without the thread he is silent, and nothing else is lost.
        let _ = std::thread::Builder::new().name("studio-spark-sound".into()).spawn(plays);
    }
}

impl App {
    /// He makes his sound, where it disturbs nothing.
    pub(crate) fn spark_hums(&mut self, swell: Swell) {
        let heard = self.audition.is_playing() || self.mix_listens() || self.film.recorder.is_some();
        if !self.spark.choices().sounds || heard {
            return;
        }
        self.spark.hums += 1;
        if !self.no_window && !cfg!(test)
            && let Some(hum) = self.spark.model.hum()
        {
            hum.play(swell);
        }
    }
}

#[cfg(test)]
mod tests {
    use spark_motion::sound::{CALLED, MET};

    use super::*;

    #[test]
    fn a_swell_comes_out_of_nothing_and_goes_back_and_no_two_are_alike() {
        let hum = Hum::new(22_050, (0..22_050 * 5).map(|n| (n as f32 * 0.0601).sin() * (n as f32 * 0.00031).cos()).collect());
        let [a, b] = [(); 2].map(|_| hum.swell(48_000, CALLED));
        assert_ne!(a, b);
        assert!((a.len() as f32 / 2.0 / 48_000.0 - CALLED.seconds).abs() < 0.01, "{} samples", a.len());
        assert!(a[0] == 0.0 && a[a.len() - 1].abs() < 1e-3);
        assert!(a.iter().all(|s| s.abs() <= CALLED.loud * 1.1));
        assert!(a.chunks_exact(2).all(|frame| frame[0] == frame[1]));
        // A shrill sound is quieter than a low one, and both are played lower.
        let tone = |hertz: f32| {
            let hum = Hum::new(22_050, (0..22_050 * 5).map(|n| (n as f32 / 22_050.0 * hertz * std::f32::consts::TAU).sin()).collect());
            let all = hum.swell(48_000, CALLED);
            let turns = all.chunks_exact(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
            (all.iter().fold(0.0f32, |most, s| most.max(s.abs())), turns as f32 / CALLED.seconds)
        };
        let [(low, slow), (high, _)] = [tone(300.0), tone(6000.0)];
        assert!(high < low * 0.5, "{high} beside {low}");
        assert!((slow - 300.0 * PITCH).abs() < 6.0, "{slow} hertz");
        // Shorter than a swell, it is all there is of it.
        assert!(!Hum::new(22_050, vec![0.5; 100]).swell(44_100, MET).is_empty());
    }

    #[test]
    fn he_is_silent_when_he_is_told_to_be() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(dir.path().to_owned());
        app.spark_hums(MET);
        assert_eq!(app.spark.hums, 1);
        app.spark.choose(|c| c.sounds = false).unwrap();
        app.spark_hums(MET);
        assert_eq!(app.spark.hums, 1);
    }

    #[test]
    #[ignore = "needs a Halo 1 disc: H1_ISO or H1_MAP_DIR"]
    fn his_sound_is_read_from_the_disc() {
        let source = h1_view::view::H1Source::open(&h1_view::view::default_source().expect("a Halo 1 disc")).unwrap();
        let hum = Hum::read(&source.open_map("c10").unwrap()).expect("his sound");
        assert!(hum.samples.len() > hum.rate as usize * 4, "{} samples at {}", hum.samples.len(), hum.rate);
        assert!(hum.samples.iter().any(|s| s.abs() > 0.2));
    }
}
