//! Incursion encounter cues (docs/extensions/agent/agent-api-sim.md,
//! "Incursion encounters"). Campaign tag indices belong to the donor map,
//! so the score has its own clip source and never enters the running map's
//! sound table. The output mixer and decoder tables belong to this boot.

use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

use guest_layout::GuestMemory;
use sim_bridge::sim_sound::{
    levels::CLASS_STATES,
    mixer_feed::{FEED_PERIOD_MS, MixerHost},
};
use sim_sound::{
    class::MUSIC,
    events::TableEvent,
    feed::{ChannelMix, Scene, TableHost},
    impulse::Selection,
    instances::{SourceParams, TagIndex},
};
use sim_world::Handle;
use sound_clips::{ClipSource, GestaltLibrary, OwnedRaw};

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

/// Proximity is a proxy for contact. A casualty also counts so ranged
/// engagements can start the score before the player reaches the post.
#[derive(Default)]
struct Contact {
    count: Option<usize>,
    engaged: bool,
    ranged_ticks: u8,
}

impl Contact {
    fn sample(&mut self, player: Option<[f32; 3]>, defenders: &[[f32; 3]]) -> bool {
        let lost = self
            .count
            .replace(defenders.len())
            .is_some_and(|n| defenders.len() < n);
        let Some(at) = player.filter(|_| !defenders.is_empty()) else {
            self.engaged = false;
            self.ranged_ticks = 0;
            return false;
        };
        // Different enter and exit radii keep the track from retriggering
        // when the player moves around the edge of a defended site.
        let radius: f32 = if self.engaged { 30.0 } else { 20.0 };
        // A distant casualty should play a phrase, not one tick of music.
        self.ranged_ticks = if lost {
            150
        } else {
            self.ranged_ticks.saturating_sub(1)
        };
        self.engaged = self.ranged_ticks > 0
            || defenders.iter().any(|p| {
                p.iter().zip(at).map(|(a, b)| (a - b).powi(2)).sum::<f32>() <= radius * radius
            });
        self.engaged
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Cue {
    piece: Option<&'static str>,
    db: Option<f32>,
}

impl Cue {
    fn new(m: &dyn GuestMemory, combat: bool, secured: bool, complete: bool) -> Self {
        let (piece, trim) = if complete {
            ("out", 12.0)
        } else if secured {
            ("alt_loop", 16.0)
        } else if combat {
            ("loop", 12.0)
        } else {
            return Self {
                piece: None,
                db: None,
            };
        };
        // Same per-class fader as GuestLevels. Leave headroom for dialogue.
        let db = m
            .u32(CLASS_STATES)
            .ok()
            .filter(|&p| p != 0)
            .and_then(|p| m.f32(p.checked_add(16 * u32::from(MUSIC) + 4)?).ok())
            .filter(|db| db.is_finite() && *db > -64.0)
            .map(|db| db.min(0.0) - trim);
        Self {
            piece: Some(piece),
            db,
        }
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
    ) {
        let combat = self.contact.sample(player, defenders);
        let cue = Cue::new(m, combat, secured && player.is_some(), complete);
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
    for piece in ["loop", "alt_loop", "out"] {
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
    let mut host = MixerHost::new(mixer, clips);
    // One private stream. Each cue plays its segment once. A change to
    // the class fader updates the voice without restarting the music.
    let handle = Handle::new(1, 0);
    let mut current = None;
    let mut feeding = false;
    let mut scene = Scene::default();
    while let Ok(mut cue) = rx.recv() {
        // The encounter may have advanced or ended while opening the map.
        loop {
            match rx.try_recv() {
                Ok(newer) => cue = newer,
                Err(mpsc::TryRecvError::Disconnected) => {
                    host.clear();
                    return Ok(());
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        let Some(piece) = cue.piece else {
            if current.take().is_some() {
                host.clear();
            }
            continue;
        };
        if current != Some(piece) {
            host.clear();
            host.event(&TableEvent::Started {
                handle,
                tag: tags[piece],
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
                looping: true,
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
            let counters = host.feed_counters();
            if counters.clip_failed + counters.clip_refused > 0 || host.held() == 0 {
                host.clear();
                return Err(format!("could not stream {TRACK}\\{piece}"));
            }
            if !feeding && let Err(e) = host.spawn_feeder(Duration::from_millis(FEED_PERIOD_MS)) {
                host.clear();
                return Err(e.to_string());
            }
            feeding = true;
            current = Some(piece);
        }
        scene.gains.clear();
        scene.gains.push((
            handle,
            cue.db.map(|db| ChannelMix {
                db,
                distance: [0.0; 2],
                flat: None,
            }),
        ));
        host.frame(&scene);
    }
    host.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn approach_contact_retreat_and_ranged_casualties() {
        let mut contact = Contact::default();
        let post = [[0.; 3]];
        let sample = |d| Some([d, 0., 0.]);
        assert!(!contact.sample(sample(21.), &post));
        assert!(contact.sample(sample(20.), &post));
        assert!(contact.sample(sample(29.), &post));
        assert!(!contact.sample(sample(31.), &post));
        assert!(!contact.sample(sample(40.), &[[0.; 3]; 2]));
        assert!(contact.sample(sample(40.), &post));
        assert!(contact.sample(sample(40.), &post));
        assert!(!contact.sample(None, &post));
        assert!(!contact.sample(sample(25.), &post));
        assert!(contact.sample(sample(1.), &post));
        assert!(!contact.sample(sample(1.), &[]));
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
        let quiet = Cue {
            piece: None,
            db: None,
        };
        let mut score = Score {
            last: Some(quiet),
            tx: Some(tx),
            ..Score::default()
        };
        let at = Some([0.; 3]);
        score.update(&m, at, &[[60.; 3]], false, false);
        assert!(rx.try_recv().is_err());
        score.update(&m, at, &[[1.; 3]], false, false);
        assert_eq!(
            rx.try_recv().unwrap(),
            Cue {
                piece: Some("loop"),
                db: Some(-18.)
            }
        );
        score.update(&m, at, &[], false, false);
        assert_eq!(rx.try_recv().unwrap(), quiet);
        score.update(&m, at, &[], true, false);
        assert_eq!(
            rx.try_recv().unwrap(),
            Cue {
                piece: Some("alt_loop"),
                db: Some(-22.)
            }
        );
        score.update(&m, None, &[], false, false);
        assert_eq!(rx.try_recv().unwrap(), quiet);
        score.update(&m, at, &[], true, false);
        assert_eq!(rx.try_recv().unwrap().piece, Some("alt_loop"));
        m.put_f32(level, -64.0);
        score.update(&m, at, &[], true, true);
        assert_eq!(
            rx.try_recv().unwrap(),
            Cue {
                piece: Some("out"),
                db: None
            }
        );
        score.update(&m, at, &[], true, true);
        assert!(rx.try_recv().is_err());
        score.stop();
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert_eq!(score.last, None);
    }
}
