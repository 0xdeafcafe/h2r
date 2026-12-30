//! Incursion encounter cues (docs/extensions/agent/agent-api-sim.md,
//! "Incursion encounters"). Campaign tag indices belong to the donor map,
//! so the score has its own clip source and never enters the running map's
//! sound table. The output mixer and decoder tables belong to this boot.

use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

use guest_layout::GuestMemory;
use sim_bridge::sim_sound::{
    levels::CLASS_STATES,
    mixer_feed::{Chunks, Clips, FEED_PERIOD_MS, MixerHost},
};
use sim_sound::{
    class::MUSIC,
    events::TableEvent,
    feed::{ChannelMix, Scene, TableHost},
    impulse::Selection,
    instances::{SourceParams, TagIndex},
};
use sim_world::Handle;
use sound_clips::{ClipError, ClipKey, ClipSource, GestaltLibrary, Got, OwnedRaw};

const MAP: &str = "05a_deltaapproach";
const TRACK: &str = r"sound\music\10_retro_full\10retro";

struct Output {
    mixer: Weak<Mutex<audio::Mixer>>,
    tables: Weak<wma::Tables>,
}

static OUTPUT: Mutex<Option<Output>> = Mutex::new(None);

pub(super) fn connect(mixer: &Arc<Mutex<audio::Mixer>>, tables: Option<&Arc<wma::Tables>>) {
    *OUTPUT.lock().unwrap_or_else(|e| e.into_inner()) = tables.map(|tables| Output {
        mixer: Arc::downgrade(mixer),
        tables: Arc::downgrade(tables),
    });
}

const HOLD: u32 = 12 * sim_sound::events::TICKS_PER_SECOND;
const PIECES: [&str; 3] = ["alt_loop", "loop", "out"];

#[derive(Default)]
struct Contact {
    count: Option<usize>,
    vitality: Option<(u32, f32)>,
    nearby: bool,
    hold: u32,
}

impl Contact {
    fn sample(
        &mut self,
        player: Option<[f32; 3]>,
        defenders: &[[f32; 3]],
        vitality: Option<(u32, f32)>,
        secured: bool,
        complete: bool,
    ) -> [f32; 3] {
        if complete {
            return [0., 0., 1.];
        }
        let Some(at) = player else {
            *self = Self::default();
            return [0.; 3];
        };
        let lost = self
            .count
            .replace(defenders.len())
            .is_some_and(|n| defenders.len() < n);
        let hit = self
            .vitality
            .zip(vitality)
            .is_some_and(|((unit, before), (now, after))| unit == now && after < before);
        self.vitality = vitality;
        let distance = defenders
            .iter()
            .map(|p| p.iter().zip(at).map(|(a, b)| (a - b).powi(2)).sum::<f32>())
            .fold(f32::INFINITY, f32::min)
            .sqrt();
        // Keep the proximity latch separate from ranged combat so a hit
        // does not latch the player inside the wider exit radius.
        self.nearby = distance <= if self.nearby { 30. } else { 20. };
        self.hold = if defenders.is_empty() {
            0
        } else if self.nearby || hit || lost {
            HOLD
        } else {
            self.hold.saturating_sub(1)
        };
        // Linear amplitudes relative to the combat peak (-12 dB).
        if secured {
            [0.5, 0., 0.]
        } else if self.hold > 0 {
            [0., 1., 0.]
        } else {
            let approach = ((50. - distance) / 30.).clamp(0., 1.);
            [0.112 + 0.17 * approach, 0., 0.]
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Cue {
    levels: [f32; 3],
    db: Option<f32>,
}

impl Cue {
    fn new(m: &dyn GuestMemory, levels: [f32; 3]) -> Self {
        // Same per-class fader as GuestLevels. Leave headroom for dialogue.
        let db = m
            .u32(CLASS_STATES)
            .ok()
            .filter(|&p| p != 0)
            .and_then(|p| m.f32(p.checked_add(16 * u32::from(MUSIC) + 4)?).ok())
            .filter(|db| db.is_finite() && *db > -64.0)
            .map(|db| db.min(0.0) - 12.0);
        Self { levels, db }
    }
}

/// One sender per encounter. Closing it also cancels a pending donor load.
#[derive(Default)]
pub struct Score {
    contact: Contact,
    last: Option<Cue>,
    tx: Option<mpsc::Sender<Cue>>,
}

impl Score {
    pub fn update(
        &mut self,
        m: &dyn GuestMemory,
        player: Option<[f32; 3]>,
        defenders: &[[f32; 3]],
        secured: bool,
        complete: bool,
        vitality: Option<(u32, f32)>,
    ) {
        let levels = self
            .contact
            .sample(player, defenders, vitality, secured, complete);
        let cue = Cue::new(m, levels);
        if self.last == Some(cue) {
            return;
        }
        // Open the donor during the quiet approach, before contact.
        if self.last.is_none() {
            self.tx = start();
        }
        self.last = Some(cue);
        if let Some(tx) = &self.tx {
            let _ = tx.send(cue);
        }
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }
}

fn start() -> Option<mpsc::Sender<Cue>> {
    let (mixer, tables) = {
        let guard = OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
        let output = guard.as_ref()?;
        (output.mixer.upgrade()?, output.tables.upgrade()?)
    };
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("incursion-music".into())
        .spawn(move || {
            if let Err(why) = play(mixer, tables, rx) {
                crate::say_once(format!("Incursion music unavailable in {MAP}: {why}"));
            }
        })
        .map_err(|why| crate::say_once(format!("Incursion music thread: {why}")))
        .ok()?;
    Some(tx)
}

fn play(
    mixer: Arc<Mutex<audio::Mixer>>,
    tables: Arc<wma::Tables>,
    rx: mpsc::Receiver<Cue>,
) -> Result<(), String> {
    let (mut map, files) = crate::native_map::open(MAP).map_err(|e| e.to_string())?;
    // Load only the three track headers, leaving their audio on the disc.
    let gestalt = tags::sound::Gestalt::read(&mut map).map_err(|e| e.to_string())?;
    let mut library = GestaltLibrary::new(gestalt, Box::new(OwnedRaw(files)));
    let mut tags = std::collections::BTreeMap::new();
    for piece in PIECES {
        let path = format!(r"{TRACK}\{piece}");
        let tag = map
            .tag(map::TagQuery::NameInGroup(&path, map::FourCC(*b"snd!")))
            .map_err(|e| format!("{path}: {e}"))?
            .id;
        let header = tags::sound::read_header(&mut map, tag).map_err(|e| format!("{path}: {e}"))?;
        library.add(tag, header);
        tags.insert(piece, TagIndex(tag.0));
    }
    drop(map);
    let clips = ClipSource::new(library, Some(tables), ClipSource::DEFAULT_BUDGET);
    let mut host = MixerHost::new(
        mixer,
        ScoreClips {
            source: Arc::new(clips),
            ending: tags["out"],
        },
    );
    let result = mix(&mut host, PIECES.map(|p| tags[p]), rx);
    host.clear();
    result
}

// MixerHost treats each stream as one segment. Reopen at EOF in its
// read-ahead queue, so repeats use the audio clock even during a sim stall.
struct ScoreClips {
    source: Arc<ClipSource>,
    ending: TagIndex,
}

impl Clips for ScoreClips {
    fn get(&mut self, key: ClipKey) -> Result<Got, ClipError> {
        self.source.get(key)
    }

    fn stream(&mut self, key: ClipKey) -> Result<Box<dyn Chunks>, ClipError> {
        let reader = self.source.stream(key)?;
        if key.tag.0 == self.ending.0 {
            return Ok(Box::new(reader));
        }
        let source = self.source.clone();
        Ok(Box::new(Repeat {
            reader: Box::new(reader),
            reopen: move || Ok(Box::new(source.stream(key)?) as Box<dyn Chunks>),
            heard: false,
        }))
    }
}

struct Repeat<F> {
    reader: Box<dyn Chunks>,
    reopen: F,
    heard: bool,
}

impl<F: Fn() -> Result<Box<dyn Chunks>, ClipError> + Send> Chunks for Repeat<F> {
    fn channels(&self) -> u16 {
        self.reader.channels()
    }
    fn rate(&self) -> u32 {
        self.reader.rate()
    }
    fn next_chunk(&mut self) -> Result<Option<Vec<i16>>, ClipError> {
        loop {
            if let Some(pcm) = self.reader.next_chunk()? {
                self.heard |= !pcm.is_empty();
                return Ok(Some(pcm));
            }
            if !self.heard {
                return Err(ClipError::Failed("empty Incursion music loop".into()));
            }
            self.reader = (self.reopen)()?;
            self.heard = false;
        }
    }
}

// Smooth in amplitude. A matching attack and release preserves the sum
// while switching pieces, including if contact returns partway through.
fn fade(level: f32, target: f32, seconds: f32) -> f32 {
    let next = target + (level - target) * (-seconds / 1.2).exp();
    if (next - target).abs() < 0.001 {
        target
    } else {
        next
    }
}

fn mix(
    host: &mut MixerHost<ScoreClips>,
    tags: [TagIndex; 3],
    rx: mpsc::Receiver<Cue>,
) -> Result<(), String> {
    let Ok(mut cue) = rx.recv() else {
        return Ok(());
    };
    let mut levels = [0.; 3];
    let mut scene = Scene::default();
    let mut last = timeline::host_clock::Instant::now();
    loop {
        // A donor load may outlast the encounter. Discard stale cues
        // before opening a stream or spending any time on decode.
        loop {
            match rx.try_recv() {
                Ok(newer) => cue = newer,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        let elapsed = last.elapsed().as_secs_f32().min(0.1);
        last = timeline::host_clock::Instant::now();
        scene.gains.clear();
        for (i, level) in levels.iter_mut().enumerate() {
            let handle = Handle::new(1, i as u16);
            let before = *level;
            *level = fade(before, cue.levels[i], elapsed);
            if *level == 0. {
                if before > 0. {
                    host.event(&TableEvent::Ended {
                        handle,
                        reason: sim_sound::owners::Reason::Faded,
                        tick: 0,
                    });
                }
                continue;
            }
            if before == 0. {
                host.event(&TableEvent::Started {
                    handle,
                    tag: tags[i],
                    object: None,
                    class: MUSIC,
                    announcer: false,
                    selection: Selection {
                        range: 0,
                        permutation: 0,
                        chunk: 0,
                    },
                    gain: 0.0,
                    pitch: 0.0,
                    source: SourceParams::default(),
                    looping: PIECES[i] != "out",
                    detail: false,
                    level: 0.0,
                    distance: [0.0; 2],
                    submix_distance: false,
                    track: Some((handle, 0)),
                    follows: None,
                    custom: u32::MAX,
                    seed: 0,
                    tick: 0,
                });
                if host.voice(handle).is_none() {
                    return Err(format!("could not stream {TRACK}\\{}", PIECES[i]));
                }
            }
            scene.gains.push((
                handle,
                cue.db.map(|db| ChannelMix {
                    db: db + 20. * level.log10(),
                    pitch: 0.0,
                    distance: [0.; 2],
                    flat: None,
                    stereo_send_db: None,
                }),
            ));
        }
        // frame also refills all active streams on this private worker.
        host.frame(&scene);
        let counters = host.feed_counters();
        if counters.clip_failed + counters.clip_refused > 0 {
            return Err(format!("could not decode {TRACK}"));
        }
        match rx.recv_timeout(Duration::from_millis(FEED_PERIOD_MS)) {
            Ok(newer) => cue = newer,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn approach_contact_lull_and_clearance() {
        let mut contact = Contact::default();
        let mut sample = |d, n, hp| {
            contact.sample(
                Some([d, 0., 0.]),
                &[[0.; 3]; 2][..n],
                Some((1, hp)),
                false,
                false,
            )
        };
        let far = sample(60., 2, 2.);
        let near = sample(21., 2, 2.);
        assert!(near[0] > far[0] && far[0] > 0.);
        let combat = [0., 1., 0.];
        assert_eq!(sample(20., 2, 2.), combat);
        for _ in 0..HOLD {
            assert_eq!(sample(29., 2, 2.), combat);
        }
        for _ in 1..HOLD {
            assert_eq!(sample(60., 2, 2.), combat);
        }
        assert_eq!(sample(60., 2, 2.), far);
        assert_eq!(sample(60., 2, 1.5), combat);
        for _ in 0..HOLD {
            sample(60., 2, 1.5);
        }
        assert_eq!(sample(60., 2, 1.5), far);
        assert_eq!(sample(60., 1, 1.5), combat);
        assert_eq!(sample(60., 0, 1.5), far);
    }

    #[test]
    fn crossfade_can_reverse_and_releases_the_old_voice() {
        let mut a = fade(1., 0., 0.01);
        let mut b = fade(0., 1., 0.01);
        assert!(a > 0.99 && b > 0.);
        for _ in 0..100 {
            a = fade(a, 0., 0.01);
            b = fade(b, 1., 0.01);
        }
        assert!(a > 0.3 && b > 0.3 && (a + b - 1.).abs() < 0.001);
        assert!(fade(a, 1., 0.01) > a);
        for _ in 0..900 {
            b = fade(b, 0., 0.01);
        }
        assert_eq!(b, 0.);
    }

    #[test]
    fn repeat_reopens_at_the_next_sample_and_refuses_empty_loops() {
        struct Phrase(u8);
        impl Chunks for Phrase {
            fn channels(&self) -> u16 {
                1
            }
            fn rate(&self) -> u32 {
                44100
            }
            fn next_chunk(&mut self) -> Result<Option<Vec<i16>>, ClipError> {
                if self.0 == 0 {
                    return Ok(None);
                }
                self.0 -= 1;
                Ok(Some(vec![self.0 as i16]))
            }
        }
        let mut stream = Repeat {
            reader: Box::new(Phrase(2)),
            reopen: || Ok(Box::new(Phrase(2)) as Box<dyn Chunks>),
            heard: false,
        };
        for n in [1, 0, 1, 0, 1] {
            assert_eq!(stream.next_chunk().unwrap(), Some(vec![n]));
        }
        stream.reader = Box::new(Phrase(0));
        stream.heard = false;
        assert!(stream.next_chunk().is_err());
    }

    #[test]
    fn pickup_loss_victory_and_class_volume_do_not_repeat_or_leak() {
        let mut m = FakeGuest::new();
        let base = 0x10000;
        let level = base + 16 * u32::from(MUSIC) + 4;
        m.map(CLASS_STATES & !0xfff, 0x1000)
            .map(base, 0x1000)
            .put_u32(CLASS_STATES, base)
            .put_f32(level, -6.0);
        let (tx, rx) = mpsc::channel();
        let mut score = Score {
            last: Some(Cue {
                levels: [0.; 3],
                db: None,
            }),
            tx: Some(tx),
            ..Score::default()
        };
        let at = Some([0.; 3]);
        score.update(&m, at, &[], true, false, None);
        assert_eq!(
            rx.try_recv().unwrap(),
            Cue {
                levels: [0.5, 0., 0.],
                db: Some(-18.)
            }
        );
        score.update(&m, None, &[], false, false, None);
        assert_eq!(rx.try_recv().unwrap().levels, [0.; 3]);
        score.update(&m, at, &[], false, false, None);
        assert!(rx.try_recv().unwrap().levels[0] > 0.);
        m.put_f32(level, -64.);
        score.update(&m, at, &[], true, true, None);
        assert_eq!(
            rx.try_recv().unwrap(),
            Cue {
                levels: [0., 0., 1.],
                db: None
            }
        );
        score.update(&m, at, &[], true, true, None);
        assert!(rx.try_recv().is_err());
        score.stop();
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert_eq!(score.last, None);
    }
}
