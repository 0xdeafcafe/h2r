//! The sound table's mixer feed at boot (docs/engine/sim-sound/sound-instances.md,
//! "Mixer feed", stage D2): the table's sounds play through DirectSound's mixer, decoded from the running map.
//!
//! [`MapClips`] is the feed's clip source: a `ClipSource` over the running
//! map's gestalt and raw files (`native_map::open`), opened again when the
//! map changes. A map that does not open is named once and refused until
//! the next map; its sounds count as `feed.clip_failed`.

use std::sync::{Arc, Mutex};

use sim_bridge::sim_sound::mixer_feed::{Chunks, Clips, MixerHost};
use sound_clips::{ClipError, ClipKey, ClipSource, GestaltLibrary, Got, OwnedRaw};

pub mod incursion;
pub mod weather;
mod worker;

enum MapName {
    Running,
    Submitted(Option<String>),
}

/// The running map's clips.
pub struct MapClips {
    map: MapName,
    tables: Option<Arc<wma::Tables>>,
    /// The map's name and its source.
    open: Option<(String, ClipSource)>,
    /// The map that would not open, and why.
    failed: Option<(String, String)>,
}

impl MapClips {
    pub fn new(tables: Option<Arc<wma::Tables>>) -> Self {
        Self { map: MapName::Running, tables, open: None, failed: None }
    }

    fn source(&mut self) -> Result<&ClipSource, ClipError> {
        let name = match &self.map {
            MapName::Running => crate::native_map::running_name(),
            MapName::Submitted(name) => name.clone(),
        }.ok_or_else(|| ClipError::Failed("no map is running".into()))?;
        if let Some((failed, why)) = &self.failed
            && failed.eq_ignore_ascii_case(&name)
        {
            return Err(ClipError::Failed(why.clone()));
        }
        let current = self.open.as_ref().is_some_and(|(n, _)| n.eq_ignore_ascii_case(&name));
        if !current {
            self.open = None;
            match open(&name, self.tables.clone()) {
                Ok(source) => self.open = Some((name, source)),
                Err(why) => {
                    logging::info!(target: "sound_feed", "{name}: {why}; its sounds are not heard");
                    self.failed = Some((name, why.clone()));
                    return Err(ClipError::Failed(why));
                }
            }
        }
        Ok(&self.open.as_ref().expect("opened above").1)
    }
}

fn open(name: &str, tables: Option<Arc<wma::Tables>>) -> Result<ClipSource, String> {
    let (mut map, files) = crate::native_map::open(name).map_err(|e| e.to_string())?;
    let library = GestaltLibrary::from_map(&mut map, Box::new(OwnedRaw(files))).map_err(|e| e.to_string())?;
    Ok(ClipSource::new(library, tables, ClipSource::DEFAULT_BUDGET))
}

impl Clips for MapClips {
    fn get(&mut self, key: ClipKey) -> Result<Got, ClipError> {
        self.source()?.get(key)
    }
    fn stream(&mut self, key: ClipKey) -> Result<Box<dyn Chunks>, ClipError> {
        let reader = self.source()?.stream(key)?;
        Ok(Box::new(reader))
    }
    fn prefetch(&mut self, key: ClipKey) {
        if let Ok(source) = self.source() {
            source.prefetch(key);
        }
    }
    fn is_codec(&mut self, key: ClipKey) -> bool {
        self.source().is_ok_and(|s| s.is_codec(key))
    }
}

/// Ties the process table's playback worker to the boot that owns its mixer.
#[must_use]
pub struct Connection;

impl Drop for Connection {
    fn drop(&mut self) {
        sim_bridge::sim_sound::entries::disconnect_host();
    }
}

/// Give the sound table the mixer to play into, with the executable's
/// codec tables when they loaded (boot, once the audio is up). The feed's
/// streams are fed from its own thread, so a slow guest frame does not
/// starve music or dialogue.
pub fn connect(
    mixer: Arc<Mutex<audio::Mixer>>,
    tables: Option<Arc<wma::Tables>>,
    pad: Option<(dsound::padroute::PadSpeakerConfig, Arc<crate::speaker_setting::SpeakerSetting>)>,
    realtime: bool,
) -> std::io::Result<Connection> {
    incursion::connect(&mixer, tables.as_ref());
    weather::connect(&mixer, tables.as_ref());
    let mut host = MixerHost::new(mixer, MapClips::new(tables));
    if let Some((config, setting)) = pad.filter(|(c, _)| c.enabled) {
        host.set_pad(Some(config.exclusive));
        host.set_pad_gate(move || setting.enabled());
    }
    let period = std::time::Duration::from_millis(sim_bridge::sim_sound::mixer_feed::FEED_PERIOD_MS);
    if let Err(e) = host.spawn_feeder(period) {
        logging::warn!(target: "sound_feed", "the sound feed thread did not start ({e}); streams are fed once a frame");
    }
    let playback: Box<dyn sim_sound::feed::TableHost> = if realtime {
        Box::new(worker::Playback::spawn(host, |host, name| {
            host.clips_mut().map = MapName::Submitted(name);
        })?)
    } else {
        Box::new(host)
    };
    sim_bridge::sim_sound::entries::set_host(playback);
    Ok(Connection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Sender};
    use std::time::Duration;
    use tags::sound::SoundHeader;

    /// One ADPCM block per sound, reporting each read.
    struct Reads(Sender<ClipKey>);

    impl sound_clips::Library for Reads {
        fn header(&self, _: map::TagId) -> Result<SoundHeader, ClipError> {
            let mut b = [0u8; 20];
            (b[3], b[5], b[10]) = (1, 1, 1); // 44.1 kHz mono Xbox ADPCM
            SoundHeader::decode(&b).map_err(|e| ClipError::Failed(e.to_string()))
        }
        fn chunk_count(&self, _: &ClipKey) -> Result<usize, ClipError> {
            Ok(1)
        }
        fn read_chunk(&self, key: &ClipKey, _: usize) -> Result<Vec<u8>, ClipError> {
            let _ = self.0.send(*key);
            Ok(vec![0; 36])
        }
    }

    #[test]
    fn a_prefetch_reaches_the_submitted_maps_clips_before_any_start() {
        let (log, reads) = mpsc::channel();
        let source = ClipSource::new(Reads(log), None, ClipSource::DEFAULT_BUDGET);
        let mut clips = MapClips::new(None);
        clips.map = MapName::Submitted(Some("Radio".into()));
        clips.open = Some(("radio".into(), source));
        let key = ClipKey { tag: map::TagId(1), range: 0, permutation: 0 };
        Clips::prefetch(&mut clips, key);
        assert_eq!(reads.recv_timeout(Duration::from_secs(5)), Ok(key));
    }
}
