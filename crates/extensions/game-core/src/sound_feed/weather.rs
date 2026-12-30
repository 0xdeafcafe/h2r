//! The weather's own sounds (docs/engine/native-render/post/weather.md,
//! "Sound"): the loop its document names, rain and wind by how much there is
//! of them, and thunder after a strike by how far off it was. They play beside
//! the level's background sound, which stays as it is.
//!
//! Every sound is one of the player's own disc, by the name of its tag. Most
//! are in another map than the running one, so they have a clip source of
//! their own and never enter the running map's sound table. One that is not
//! on the disc is named once and not heard.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;
use timeline::host_clock::Instant;

use guest_layout::GuestMemory;
use map::{FourCC, TagId, TagQuery};
use sim_bridge::sim_sound::levels::CLASS_STATES;
use sound_clips::{Clip, ClipKey, ClipSource, GestaltLibrary, OwnedRaw};
use tags::geometry::TagView;

/// The tags of the sounds, and the maps that have each.
const RAIN: Source = Source { path: r"sound\ambience\deltacliff\deltacliff_exterior\rain", maps: &["08a_deltacliffs", "08b_deltacontrol"] };
const WIND: Source = Source { path: r"sound\ambience\lockout\particulate_wind\details\particulate_wind", maps: &["lockout"] };
const CRACK: Source = Source { path: r"sound\ambience\alphagasgiant\alpha_storm\details\lightning", maps: &["04a_gasgiant"] };
const ROLL: Source =
    Source { path: r"sound\ambience\sound_scenery\light_thunder_roll\details\light_thunder_roll", maps: &["highplains2", "03b_newmombasa", "ascension"] };
/// Where a document's sound is looked for after the running map: the maps the
/// weathers Studio starts from have theirs in.
const NAMED: [&str; 4] = ["04a_gasgiant", "06a_sentinelwalls", "08a_deltacliffs", "lockout"];

/// How loud each is at its most, in decibels.
const NAMED_DB: f32 = -8.0;
const RAIN_DB: f32 = -10.0;
const WIND_DB: f32 = -14.0;
const THUNDER_DB: f32 = -4.0;
/// Wind is heard from this many world units a second, and is loudest at so many.
const WIND_HEARD: [f32; 2] = [1.2, 6.0];
/// A strike louder than this cracks, and a quieter one rolls.
const CRACKS: f32 = 0.42;
/// How long a loop takes to come in and go, in seconds.
const FADES: f32 = 1.5;
const TURN: Duration = Duration::from_millis(50);
/// A clip has so long to decode.
const DECODES: Duration = Duration::from_secs(20);
/// The sound classes there may be, each a state of 16 bytes with its level in
/// decibels at `+4`.
const CLASSES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    path: &'static str,
    maps: &'static [&'static str],
}

/// What is heard of the weather now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Air {
    /// The sound its document names, a looping sound or a sound.
    pub named: Option<String>,
    /// How much rain falls, 0 to 1.
    pub rain: f32,
    /// World units a second.
    pub wind: f32,
}

struct Output {
    mixer: Weak<Mutex<audio::Mixer>>,
    tables: Weak<wma::Tables>,
}

enum Say {
    Now(Option<Air>, Levels),
    /// It is heard so many seconds from now, so loud.
    Thunder(f64, f32),
}

/// The level of each sound class in decibels; none where the game has not
/// made them yet.
type Levels = Option<Arc<[f32; CLASSES]>>;

#[derive(Default)]
struct State {
    output: Option<Output>,
    said: Option<(Option<Air>, Levels)>,
    to: Option<mpsc::Sender<Say>>,
}

static STATE: Mutex<State> = Mutex::new(State { output: None, said: None, to: None });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn connect(mixer: &Arc<Mutex<audio::Mixer>>, tables: Option<&Arc<wma::Tables>>) {
    let mut state = state();
    // The last boot's thread ends with its sender.
    *state = State::default();
    state.output = tables.map(|tables| Output { mixer: Arc::downgrade(mixer), tables: Arc::downgrade(tables) });
}

fn levels(mem: &dyn GuestMemory) -> Levels {
    let base = mem.u32(CLASS_STATES).ok().filter(|p| *p != 0)?;
    let mut bytes = [0u8; 16 * CLASSES];
    mem.read(base, &mut bytes).ok()?;
    let level = |class: usize| f32::from_le_bytes(bytes[16 * class + 4..16 * class + 8].try_into().expect("four bytes"));
    Some(Arc::new(std::array::from_fn(level)))
}

/// What is heard from now on; `None` is nothing. Called once a frame.
pub fn hear(mem: &dyn GuestMemory, air: Option<Air>) {
    let mut state = state();
    if air.is_none() && state.to.is_none() {
        return;
    }
    let levels = air.as_ref().and_then(|_| levels(mem));
    let now = (air, levels);
    if state.said.as_ref() == Some(&now) {
        return;
    }
    if state.to.is_none() {
        state.to = start(state.output.as_ref());
    }
    if let Some(to) = &state.to {
        let _ = to.send(Say::Now(now.0.clone(), now.1.clone()));
    }
    state.said = Some(now);
}

/// Thunder `after` seconds, so `loud` (1 right here). Only while something is
/// heard ([`hear`]).
pub fn thunder(after: f64, loud: f32) {
    if let Some(to) = &state().to {
        let _ = to.send(Say::Thunder(after, loud));
    }
}

fn start(output: Option<&Output>) -> Option<mpsc::Sender<Say>> {
    let output = output?;
    let (mixer, tables) = (output.mixer.upgrade()?, output.tables.upgrade()?);
    let (to, said) = mpsc::channel();
    std::thread::Builder::new()
        .name("weather-sound".into())
        .spawn(move || Player { mixer, tables, sounds: BTreeMap::new(), loops: Vec::new(), due: Vec::new(), once: Vec::new() }.run(&said))
        .map_err(|why| crate::say_once(format!("weather: its sound thread did not start: {why}")))
        .ok()?;
    Some(to)
}

struct Sound {
    clip: Arc<Clip>,
    class: u8,
}

struct Loop {
    path: String,
    buffer: audio::BufferId,
    class: u8,
    level: f32,
}

struct Player {
    mixer: Arc<Mutex<audio::Mixer>>,
    tables: Arc<wma::Tables>,
    /// `None` for one that is not on the disc.
    sounds: BTreeMap<String, Option<Sound>>,
    loops: Vec<Loop>,
    due: Vec<(Instant, f32)>,
    once: Vec<audio::BufferId>,
}

/// The loops an air has: the tag of each, the maps to look in and how loud it
/// is, 0 to 1.
fn loops_of(air: &Air) -> Vec<(String, Vec<String>, f32)> {
    let of = |db: f32, share: f32| amplitude(db) * share;
    let disc = |s: &Source| (s.path.to_owned(), s.maps.iter().map(|m| (*m).to_owned()).collect::<Vec<_>>());
    let mut out = Vec::new();
    if let Some(named) = &air.named {
        let running = crate::native_map::running_name();
        let maps = running.into_iter().chain(NAMED.map(str::to_owned)).collect();
        out.push((named.clone(), maps, of(NAMED_DB, 1.0)));
    }
    if air.rain > 0.0 {
        let (path, maps) = disc(&RAIN);
        out.push((path, maps, of(RAIN_DB, air.rain.min(1.0).sqrt())));
    }
    let [least, most] = WIND_HEARD;
    if air.wind > least {
        let (path, maps) = disc(&WIND);
        out.push((path, maps, of(WIND_DB, ((air.wind - least) / (most - least)).min(1.0).sqrt())));
    }
    out
}

fn amplitude(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A level as the mixer has it, in hundredths of a decibel.
fn millibels(level: f32) -> i32 {
    if level <= 1e-5 { -10_000 } else { (2000.0 * level.log10()).clamp(-10_000.0, 0.0) as i32 }
}

/// How much of its level a class lets through: none where it has none.
fn class_share(levels: &Levels, class: u8) -> f32 {
    let level = levels.as_ref().and_then(|l| l.get(usize::from(class))).copied();
    level.filter(|db| db.is_finite() && *db > -64.0).map_or(0.0, |db| amplitude(db.min(0.0)))
}

/// The sounds a looping sound's tracks loop, in order.
fn tracks(bytes: &[u8], address: u32) -> Vec<TagId> {
    const TRACKS: usize = 0x1c;
    const TRACK: usize = 0x58;
    const LOOP: usize = 0x20;
    let view = TagView::new(bytes, address);
    let read = view.at(0, TRACKS + 8).and_then(|head| view.block(head, TRACKS, TRACK));
    let of = |t: &[u8]| t.get(LOOP..LOOP + 4).map(|b| TagId(u32::from_le_bytes(b.try_into().expect("four bytes"))));
    read.map(|tracks| tracks.into_iter().filter_map(of).filter(|id| *id != TagId::NULL).collect()).unwrap_or_default()
}

/// The sound `path` out of `name`, `None` when that map has none of it.
fn read(name: &str, path: &str, tables: &Arc<wma::Tables>) -> Result<Option<Sound>, String> {
    let (mut map, files) = crate::native_map::open(name).map_err(|e| e.to_string())?;
    let looping = map.tag(TagQuery::NameInGroup(path, FourCC(*b"lsnd"))).ok().cloned();
    let tag = match looping {
        Some(looping) => {
            let address = looping.location.as_ref().ok_or("its looping sound has no payload")?.address;
            let bytes = map.read_tag_bytes(looping.id).map_err(|e| e.to_string())?;
            *tracks(&bytes, address).first().ok_or("its looping sound loops nothing")?
        }
        None => match map.tag(TagQuery::NameInGroup(path, FourCC(*b"snd!"))) {
            Ok(tag) => tag.id,
            Err(_) => return Ok(None),
        },
    };
    let gestalt = tags::sound::Gestalt::read(&mut map).map_err(|e| e.to_string())?;
    let header = tags::sound::read_header(&mut map, tag).map_err(|e| e.to_string())?;
    let class = header.class;
    let mut library = GestaltLibrary::new(gestalt, Box::new(OwnedRaw(files)));
    library.add(tag, header);
    drop(map);
    let clips = ClipSource::new(library, Some(Arc::clone(tables)), ClipSource::DEFAULT_BUDGET);
    let clip = clips.wait(ClipKey { tag, range: 0, permutation: 0 }, DECODES).map_err(|e| e.to_string())?;
    Ok(Some(Sound { clip, class }))
}

impl Player {
    fn run(mut self, said: &mpsc::Receiver<Say>) {
        let mut now: Vec<(String, Vec<String>, f32)> = Vec::new();
        let mut levels: Levels = None;
        let mut last = Instant::now();
        loop {
            let idle = now.is_empty() && self.loops.is_empty() && self.due.is_empty() && self.once.is_empty();
            let next = if idle { said.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected) } else { said.recv_timeout(TURN) };
            match next {
                Ok(Say::Now(air, class)) => {
                    now = air.as_ref().map(loops_of).unwrap_or_default();
                    levels = class;
                    if air.is_none() {
                        self.due.clear();
                    }
                }
                Ok(Say::Thunder(after, loud)) => self.due.push((Instant::now() + Duration::from_secs_f64(after.clamp(0.0, 60.0)), loud)),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let gone = last.elapsed().as_secs_f32().min(0.2);
            last = Instant::now();
            for (path, maps, _) in &now {
                if !self.loops.iter().any(|l| l.path == *path) {
                    self.begin(path, maps);
                }
            }
            self.fade(&now, &levels, gone / FADES);
            self.strike(&levels);
        }
        let mut mixer = self.mixer.lock().unwrap_or_else(|e| e.into_inner());
        for id in self.loops.iter().map(|l| l.buffer).chain(self.once.iter().copied()) {
            mixer.remove_buffer(id);
        }
    }

    /// The sound of `path`, read the first time from the first of `maps` that
    /// has it.
    fn sound(&mut self, path: &str, maps: &[String]) -> Option<&Sound> {
        if !self.sounds.contains_key(path) {
            let mut why = format!("none of {} has it", maps.join(", "));
            let mut got = None;
            for name in maps {
                match read(name, path, &self.tables) {
                    Ok(None) => continue,
                    Ok(some) => got = some,
                    Err(e) => why = format!("{name}: {e}"),
                }
                break;
            }
            if got.is_none() {
                crate::say_once(format!("weather: the sound {path} is not heard: {why}"));
            }
            self.sounds.insert(path.to_owned(), got);
        }
        self.sounds.get(path)?.as_ref()
    }

    /// Plays `path` at `level`, over and over or once.
    fn play(&mut self, path: &str, maps: &[String], looping: bool, level: impl Fn(u8) -> f32) -> Option<(audio::BufferId, u8)> {
        let sound = self.sound(path, maps)?;
        let class = sound.class;
        let bytes: Vec<u8> = sound.clip.pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
        let made = audio::WaveFormat::pcm16(sound.clip.channels, sound.clip.rate).and_then(|f| audio::SoundBuffer::from_data(f, bytes));
        let mut buffer = made.map_err(|e| crate::say_once(format!("weather: the sound {path} does not play: {e}"))).ok()?;
        buffer.set_volume(millibels(level(class)));
        buffer.play(looping);
        let id = self.mixer.lock().unwrap_or_else(|e| e.into_inner()).add_buffer(buffer);
        Some((id, class))
    }

    fn begin(&mut self, path: &str, maps: &[String]) {
        if let Some((buffer, class)) = self.play(path, maps, true, |_| 0.0) {
            self.loops.push(Loop { path: path.to_owned(), buffer, class, level: 0.0 });
        }
    }

    /// Takes every loop a `step` nearer to how loud it is to be; one that is
    /// not wanted goes when it is out.
    fn fade(&mut self, now: &[(String, Vec<String>, f32)], levels: &Levels, step: f32) {
        let mut mixer = self.mixer.lock().unwrap_or_else(|e| e.into_inner());
        self.loops.retain_mut(|l| {
            let to = now.iter().find(|(path, ..)| *path == l.path).map(|(.., level)| *level);
            let aim = to.unwrap_or(0.0);
            l.level += (aim - l.level).clamp(-step, step);
            let kept = to.is_some() || l.level > 0.0;
            if !kept {
                mixer.remove_buffer(l.buffer);
                return false;
            }
            // None: the mixer was made again, and the loop begins anew.
            let Some(buffer) = mixer.buffer_mut(l.buffer) else { return false };
            buffer.set_volume(millibels(l.level * class_share(levels, l.class)));
            true
        });
    }

    fn strike(&mut self, levels: &Levels) {
        let now = Instant::now();
        let due: Vec<f32> = self.due.iter().filter(|(at, _)| *at <= now).map(|(_, loud)| *loud).collect();
        self.due.retain(|(at, _)| *at > now);
        for loud in due {
            let source = if loud >= CRACKS { &CRACK } else { &ROLL };
            let maps: Vec<String> = source.maps.iter().map(|m| (*m).to_owned()).collect();
            let level = amplitude(THUNDER_DB) * loud.clamp(0.0, 1.0);
            if let Some((id, _)) = self.play(source.path, &maps, false, |class| level * class_share(levels, class)) {
                self.once.push(id);
            }
        }
        if self.once.is_empty() {
            return;
        }
        let mut mixer = self.mixer.lock().unwrap_or_else(|e| e.into_inner());
        self.once.retain(|id| {
            let on = mixer.buffer(*id).is_some_and(|b| b.is_playing());
            if !on {
                mixer.remove_buffer(*id);
            }
            on
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_air_has_the_loops_there_is_something_of() {
        let paths = |air: &Air| loops_of(air).into_iter().map(|(p, ..)| p).collect::<Vec<_>>();
        assert!(paths(&Air::default()).is_empty());
        assert!(paths(&Air { wind: 1.0, ..Air::default() }).is_empty(), "a usual wind is not heard");
        let all = Air { named: Some(r"sound\own".into()), rain: 0.5, wind: 3.0 };
        assert_eq!(paths(&all), [r"sound\own", RAIN.path, WIND.path]);
        let loud = |rain| loops_of(&Air { rain, ..Air::default() })[0].2;
        assert!(loud(1.0) > loud(0.2) && loud(1.0) <= 1.0);
    }

    #[test]
    fn a_level_is_the_mixer_s_and_a_class_that_is_off_is_silent() {
        assert_eq!((millibels(1.0), millibels(0.1), millibels(0.0)), (0, -2000, -10_000));
        let mut of = [0.0f32; CLASSES];
        (of[3], of[4]) = (-20.0, -64.0);
        let levels: Levels = Some(Arc::new(of));
        assert!((class_share(&levels, 0) - 1.0).abs() < 1e-6 && (class_share(&levels, 3) - 0.1).abs() < 1e-6);
        assert_eq!((class_share(&levels, 4), class_share(&None, 0)), (0.0, 0.0));
    }

    #[test]
    fn a_looping_sound_s_track_is_the_sound_it_loops() {
        let address = 0x1000u32;
        let mut bytes = vec![0u8; 0x24 + 2 * 0x58];
        let mut put = |at: usize, v: u32| bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0x1c, 2);
        put(0x20, address + 0x24);
        put(0x24 + 0x20, u32::MAX);
        put(0x24 + 0x58 + 0x20, 0xe123_0004);
        assert_eq!(tracks(&bytes, address), [TagId(0xe123_0004)], "a track with none is passed over");
        assert!(tracks(&bytes[..8], address).is_empty());
    }
}
