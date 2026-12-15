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

#[derive(Clone, Copy, PartialEq, Debug)]
struct Cue {
    piece: &'static str,
    db: Option<f32>,
}

impl Cue {
    fn new(m: &dyn GuestMemory, secured: bool, complete: bool) -> Self {
        let piece = if complete {
            "out"
        } else if secured {
            "alt_loop"
        } else {
            "loop"
        };
        // Same per-class fader as GuestLevels. Leave headroom for dialogue.
        let db = m
            .u32(CLASS_STATES)
            .ok()
            .filter(|&p| p != 0)
            .and_then(|p| m.f32(p.checked_add(16 * u32::from(MUSIC) + 4)?).ok())
            .filter(|db| db.is_finite() && *db > -64.0)
            .map(|db| db.min(0.0) - 12.0);
        Self { piece, db }
    }
}

/// One sender per encounter. Closing it also cancels a pending donor load.
#[derive(Default)]
pub struct Score {
    last: Option<Cue>,
    tx: Option<mpsc::Sender<Cue>>,
}

impl Score {
    pub fn update(&mut self, m: &dyn GuestMemory, secured: bool, complete: bool) {
        let cue = Cue::new(m, secured, complete);
        if self.last == Some(cue) {
            return;
        }
        if self.last.is_none() {
            self.tx = start();
        }
        self.last = Some(cue);
        if let Some(tx) = &self.tx {
            let _ = tx.send(cue);
        }
    }

    pub fn stop(&mut self) {
        self.tx = None;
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

fn play(mixer: Arc<Mutex<audio::Mixer>>, tables: Arc<wma::Tables>, rx: mpsc::Receiver<Cue>) -> Result<(), String> {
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
        if current != Some(cue.piece) {
            host.clear();
            host.event(&TableEvent::Started {
                handle,
                tag: tags[cue.piece],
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
                return Err(format!("could not stream {TRACK}\\{}", cue.piece));
            }
            if current.is_none()
                && let Err(e) = host.spawn_feeder(Duration::from_millis(FEED_PERIOD_MS))
            {
                host.clear();
                return Err(e.to_string());
            }
            current = Some(cue.piece);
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
    fn music_follows_committed_controls_and_class_volume_and_closes_on_stop() {
        let mut m = FakeGuest::new();
        let base = 0x10000;
        let level = base + 16 * u32::from(MUSIC) + 4;
        m.map(CLASS_STATES & !0xfff, 0x1000)
            .map(base, 0x1000)
            .put_u32(CLASS_STATES, base)
            .put_f32(level, -6.0);
        let first = Cue::new(&m, false, false);
        assert_eq!(
            first,
            Cue {
                piece: "loop",
                db: Some(-18.0)
            }
        );
        let (tx, rx) = mpsc::channel();
        let mut score = Score {
            last: Some(first),
            tx: Some(tx),
        };
        score.update(&m, false, false);
        assert!(rx.try_recv().is_err());
        score.update(&m, true, false);
        assert_eq!(rx.try_recv().unwrap().piece, "alt_loop");
        m.put_f32(level, -64.0);
        score.update(&m, true, true);
        assert_eq!(rx.try_recv().unwrap(), Cue { piece: "out", db: None });
        score.stop();
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
