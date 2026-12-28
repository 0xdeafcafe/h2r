//! The intro, attract and credits movies (docs/platform/bink-hle/bink-hle.md): one
//! decision for every host (`h2 run`, `h2 serve`, `h2 play`, the apps),
//! logged as one line (`movies: playback (3 from the disc: ...)`,
//! `movies: skip (...)`). Each movie plays from the disc's own `.bik`,
//! decoded in Rust a frame at a time; a transcode installed by `h2 movies`
//! plays a movie the disc does not have. The browser's runtime plays the
//! disc's through [`install_from_disc`].
//! Playback replaces the Bink API and plays each movie's sound in the
//! DirectSound HLE's mixer; skip stubs the movie wrapper's start.

#[cfg(feature = "movie-playback")]
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const ATTRACT_NAME: &str = "attract_60";
pub const ATTRACT_VFS_PATH: &str = "\\Device\\CdRom0\\bink\\attract_60.bik";
pub const INTRO_NAME: &str = "intro_60";
pub const CREDITS_NAME: &str = "credits_60";

/// The full-screen player can run outside a scenario and between sim
/// ticks. An initialised wrapper alone does not mean it has a movie open.
pub fn playing(m: &dyn guest_layout::GuestMemory) -> Result<bool, guest_layout::MemFault> {
    use bink_hle::addr::{ST_ACTIVE, ST_BINK};
    Ok(m.u32(ST_BINK)? != 0 && m.u8(ST_ACTIVE)? != 0)
}

#[cfg(test)]
#[test]
fn movie_requires_an_active_wrapper_and_an_open_handle() {
    use bink_hle::addr::{ST_ACTIVE, ST_BINK};
    use guest_layout::testing::FakeGuest;

    let mut g = FakeGuest::new();
    for (handle, active, live) in [(0, 1, false), (7, 0, false), (7, 1, true), (0, 0, false)] {
        g.put_u32(ST_BINK, handle).put_u8(ST_ACTIVE, active);
        assert_eq!(playing(&g).unwrap(), live);
    }
}

/// The disc's movies in the order retail needs them: the intro at boot
/// (over the initial load), the attract clip when the menu idles, the
/// credits at the campaign's end.
pub const DISC_MOVIES: [&str; 3] = [INTRO_NAME, ATTRACT_NAME, CREDITS_NAME];

/// The VFS path of a disc movie by engine name.
pub fn vfs_path(name: &str) -> String {
    format!("\\Device\\CdRom0\\bink\\{name}.bik")
}

/// The disc's movies as the VFS serves them, by engine name: what
/// [`bik_source`] plays. A movie the disc does not have is left out.
pub fn disc_files(vfs: &mut vfs::Vfs) -> Vec<(String, vfs::FileSource)> {
    DISC_MOVIES
        .iter()
        .filter_map(|n| vfs.file_source(&vfs_path(n)).map(|f| (n.to_string(), f)))
        .collect()
}

/// The `.bik` source for `files` ([`disc_files`]): each movie read where
/// the VFS has it, a region of the disc image or a file of an extracted
/// game folder on a native host, the page's disc reader in the browser.
/// Read a frame at a time; never loaded whole.
#[cfg(feature = "movie-player")]
pub fn bik_source(files: &[(String, vfs::FileSource)]) -> bink_hle::BikSource {
    use bink_hle::{BikOpener, ReadSeek, Region};
    let mut source = bink_hle::BikSource::new();
    for (name, file) in files {
        let open: BikOpener = match file.clone() {
            vfs::FileSource::Host(host) => Arc::new(move || {
                // `host` (and the lease it may hold) lives as long as the opener.
                let f = std::fs::File::open(&host.path)?;
                Ok(Box::new(Region::new(f, host.offset, host.len)) as Box<dyn ReadSeek>)
            }),
            vfs::FileSource::Stream(stream) => {
                Arc::new(move || Ok(Box::new(stream.reader()) as Box<dyn ReadSeek>))
            }
            vfs::FileSource::Memory(bytes) => Arc::new(move || {
                Ok(Box::new(std::io::Cursor::new(Arc::clone(&bytes))) as Box<dyn ReadSeek>)
            }),
            // A rewritten file is not a disc movie.
            vfs::FileSource::Spliced(_) => continue,
        };
        source = source.with(name, open);
    }
    source
}

/// Availability before asking the decoder to prepare the movie.
#[derive(Clone)]
pub struct AttractAsset(Arc<Mutex<AssetStatus>>);

#[derive(Clone, serde::Serialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
// Only a build with a movie player finds an attract movie ready.
#[cfg_attr(not(feature = "movie-player"), allow(dead_code))]
pub enum AssetStatus {
    Ready,
    Unavailable(String),
}

impl AttractAsset {
    fn new(status: AssetStatus) -> Self {
        Self(Arc::new(Mutex::new(status)))
    }

    pub fn status(&self) -> AssetStatus {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(feature = "movie-playback")]
/// Where `h2 movies` installs by default (the app data directory), if the
/// platform has one.
pub fn default_dir() -> Option<PathBuf> {
    movies::install::app_movies_dir().ok()
}

#[cfg(not(feature = "movie-playback"))]
pub fn default_dir() -> Option<PathBuf> {
    None
}

/// Which movies a run may play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Movies {
    /// None (`--no-movies`).
    Off,
    /// The disc's, and transcodes in [`default_dir`], unless the run has no
    /// use for them (see [`why_off`]).
    Auto,
    /// The disc's, and transcodes in this directory, whatever the run
    /// (`--movies DIR`).
    Dir(PathBuf),
}

impl Movies {
    /// The transcode directory to look in (`None`: off, or no app data
    /// directory).
    pub fn dir(&self) -> Option<PathBuf> {
        match self {
            Movies::Off => None,
            Movies::Auto => default_dir(),
            Movies::Dir(d) => Some(d.clone()),
        }
    }
}

/// Why this run skips every movie, if it does: a lockstep run always (its
/// schedule must not depend on wall time); by default (`Movies::Auto`) a
/// direct-to-level boot (`--level`, H2_LEVEL) and a headless run (`h2 run`,
/// `h2 serve`, benchmarks), where nothing wants the intro and its wall-clock
/// pacing only costs time. `--movies DIR` still plays them there.
pub fn why_off(
    movies: &Movies,
    lockstep: bool,
    level: Option<&str>,
    headless: bool,
) -> Option<String> {
    if !cfg!(feature = "movie-playback") {
        return Some("movie playback disabled at build time".into());
    }
    if lockstep {
        return Some("lockstep".into());
    }
    if *movies != Movies::Auto {
        return None;
    }
    if let Some(l) = level {
        return Some(format!("level boot {l}; --movies DIR plays them"));
    }
    headless.then(|| "headless run; --movies DIR plays them".into())
}

#[cfg(feature = "movie-playback")]
/// The transcodes' mode for `disc` from `dir` (`None`: off). `why_off`
/// names the reason when the run must skip regardless (a lockstep run,
/// whose schedule must not depend on wall time).
pub fn choose(dir: Option<&Path>, disc: &Path, why_off: Option<&str>) -> bink_hle::Selection {
    if let Some(why) = why_off {
        return bink_hle::Selection::Off(why.into());
    }
    let listed = match dir {
        // A disc that can't be listed is checked by the manifest alone.
        Some(_) => bink_hle::disc_movies(disc).unwrap_or_default(),
        None => Vec::new(),
    };
    bink_hle::select(dir, &listed, bink_hle::platform_decoder().is_some())
}

#[cfg(feature = "movie-playback")]
/// The log line for a run's movies: the disc's when it has them (with any
/// transcodes behind them), else the transcodes' selection.
pub fn describe(disc: &bink_hle::BikSource, transcodes: &bink_hle::Selection) -> String {
    if disc.is_empty() {
        return transcodes.to_string();
    }
    match transcodes {
        bink_hle::Selection::Playback { names, .. } => format!(
            "playback ({disc}; {} transcoded: {})",
            names.len(),
            names.join(", ")
        ),
        _ => format!("playback ({disc})"),
    }
}

#[cfg(feature = "movie-player")]
fn with_source(
    source: Option<Arc<dyn bink_hle::MovieSource>>,
    mixer: Option<Arc<Mutex<audio::Mixer>>>,
    rate: f64,
) -> Arc<bink_hle::BinkHle> {
    // Movie time runs at the game's speed (`GameSpeed::movie_rate`); at 1
    // it is the wall clock itself.
    let hle = if rate == 1.0 {
        bink_hle::BinkHle::new(source)
    } else {
        let clock = bink_hle::ScaledClock::new(bink_hle::SystemClock::default(), rate);
        bink_hle::BinkHle::with_clock(source, Arc::new(clock))
    };
    if let Some(m) = mixer {
        hle.set_audio_out(Arc::new(bink_hle::MixerAudio::new(m)));
    }
    hle
}

/// Installs the movie HLE and returns the idle timer's per-movie guard.
/// `disc_files` are the disc's movies ([`disc_files`]), played first;
/// transcodes in the movie directory play what the disc lacks. Movie time
/// runs `rate` times wall time (`GameSpeed::movie_rate`).
#[cfg(feature = "movie-playback")]
pub fn install(
    rt: &runtime::Runtime,
    movies: &Movies,
    disc: &Path,
    disc_files: Vec<(String, vfs::FileSource)>,
    why_off: Option<&str>,
    mixer: Option<Arc<std::sync::Mutex<audio::Mixer>>>,
    rate: f64,
) -> (
    bink_hle::Mode,
    Arc<bink_hle::BinkHle>,
    crate::attract::Attract,
) {
    let dir = movies.dir();
    let bik = if why_off.is_some() || *movies == Movies::Off {
        bink_hle::BikSource::new()
    } else {
        bik_source(&disc_files)
    };
    let selection = choose(dir.as_deref(), disc, why_off);
    let transcoded = bink_hle::platform_decoder().and_then(|d| selection.source(d));
    let transcoded_attract = matches!(&selection, bink_hle::Selection::Playback { names, .. }
        if names.iter().any(|name| name == ATTRACT_NAME));
    let asset = AttractAsset::new(match why_off {
        Some(reason) => AssetStatus::Unavailable(reason.into()),
        None if *movies == Movies::Off => AssetStatus::Unavailable("--no-movies".into()),
        None if bik.has(ATTRACT_NAME) || transcoded_attract => AssetStatus::Ready,
        None => AssetStatus::Unavailable(format!(
            "{ATTRACT_NAME} is not on the disc or current in the movie directory"
        )),
    });
    let line = describe(&bik, &selection);
    let source: Option<Arc<dyn bink_hle::MovieSource>> = match (bik.is_empty(), transcoded) {
        (true, t) => t,
        (false, None) => Some(Arc::new(bik)),
        (false, Some(t)) => Some(Arc::new(bink_hle::FirstOf(vec![Arc::new(bik), t]))),
    };
    let hle = with_source(source, mixer, rate);
    let mut mode = bink_hle::Mode::Skip;
    rt.edit_dispatch(|d| mode = bink_hle::register(d, &hle).0);
    logging::info!(target: "movies", "{line}");
    let attract = crate::attract::Attract::new(Arc::clone(&hle), asset);
    (mode, hle, attract)
}

/// The browser's movies: the disc's `.bik` files (`files`, from
/// [`disc_files`] over the kernel's VFS) with their sound in `mixer`, or
/// skip mode when the disc has none, with the idle timer's guard as the
/// native hosts' install returns it. The log line is theirs too.
#[cfg(feature = "movie-player")]
pub fn install_from_disc(
    rt: &runtime::Runtime,
    files: &[(String, vfs::FileSource)],
    mixer: Option<Arc<Mutex<audio::Mixer>>>,
) -> (
    bink_hle::Mode,
    Arc<bink_hle::BinkHle>,
    crate::attract::Attract,
) {
    let bik = bik_source(files);
    let asset = AttractAsset::new(if bik.has(ATTRACT_NAME) {
        AssetStatus::Ready
    } else {
        AssetStatus::Unavailable(format!("{ATTRACT_NAME} is not on the disc"))
    });
    if bik.is_empty() {
        let hle = bink_hle::BinkHle::skip_only();
        rt.edit_dispatch(|d| {
            bink_hle::register_skip(d, &hle);
        });
        logging::info!(target: "movies", "skip (none on the disc)");
        let attract = crate::attract::Attract::new(Arc::clone(&hle), asset);
        return (bink_hle::Mode::Skip, hle, attract);
    }
    let line = format!("playback ({bik})");
    let hle = with_source(Some(Arc::new(bik)), mixer, 1.0);
    let mut mode = bink_hle::Mode::Skip;
    rt.edit_dispatch(|d| mode = bink_hle::register(d, &hle).0);
    logging::info!(target: "movies", "{line}");
    let attract = crate::attract::Attract::new(Arc::clone(&hle), asset);
    (mode, hle, attract)
}

/// Registers the wrapper's skip stub in a build without movie playback.
#[cfg(not(feature = "movie-playback"))]
pub fn install(
    rt: &runtime::Runtime,
    _movies: &Movies,
    _disc: &std::path::Path,
    _disc_files: Vec<(String, vfs::FileSource)>,
    why_off: Option<&str>,
    _mixer: Option<Arc<std::sync::Mutex<audio::Mixer>>>,
    _rate: f64,
) -> (
    bink_hle::Mode,
    Arc<bink_hle::BinkHle>,
    crate::attract::Attract,
) {
    let hle = bink_hle::BinkHle::skip_only();
    rt.edit_dispatch(|d| {
        bink_hle::register_skip(d, &hle);
    });
    let reason = why_off.unwrap_or("movie playback disabled at build time");
    logging::info!(target: "movies", "skip ({reason})");
    let asset = AttractAsset::new(AssetStatus::Unavailable(reason.into()));
    let attract = crate::attract::Attract::new(Arc::clone(&hle), asset);
    (bink_hle::Mode::Skip, hle, attract)
}

#[cfg(all(test, feature = "movie-playback"))]
mod tests {
    use super::*;

    #[test]
    fn off_and_none_installed_skip() {
        let dir = std::env::temp_dir().join(format!("boot-movies-glue-{}", timeline::process_id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let disc = dir.join("no-such.iso");
        assert_eq!(
            choose(None, &disc, None),
            bink_hle::Selection::Off("--no-movies".into())
        );
        assert_eq!(
            choose(Some(&dir), &disc, Some("lockstep")),
            bink_hle::Selection::Off("lockstep".into())
        );
        assert_eq!(
            choose(Some(&dir), &disc, None),
            bink_hle::Selection::NoneInstalled(dir.clone())
        );
        let rt = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        let (mode, hle, _) = install(&rt, &Movies::Dir(dir.clone()), &disc, Vec::new(), None, None, 1.0);
        assert_eq!(mode, bink_hle::Mode::Skip);
        assert!(!hle.has_source());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A made-up Bink 1 header: `frames` frames of 32 x 16, no sound.
    fn bik(frames: u32) -> Vec<u8> {
        let head = 44 + (frames as usize + 1) * 4;
        let packet = 8usize;
        let size = head + frames as usize * packet;
        let mut b = b"BIKi".to_vec();
        for v in [size as u32 - 8, frames, packet as u32, frames, 32, 16, 2997, 100, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        for i in 0..=frames {
            b.extend(((head + i as usize * packet) as u32 | u32::from(i == 0)).to_le_bytes());
        }
        b.resize(size, 0);
        b
    }

    #[test]
    fn the_disc_movies_play_before_any_transcode() {
        let dir = std::env::temp_dir().join(format!("boot-movies-glue-disc-{}", timeline::process_id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let disc = dir.join("no-such.iso");
        let files = vec![
            (INTRO_NAME.to_string(), vfs::FileSource::Memory(bik(3).into())),
            (ATTRACT_NAME.to_string(), vfs::FileSource::Memory(bik(5).into())),
        ];
        let source = bik_source(&files);
        assert_eq!(source.names(), [INTRO_NAME, ATTRACT_NAME]);
        let none = bink_hle::Selection::NoneInstalled(dir.clone());
        assert_eq!(
            describe(&source, &none),
            "playback (2 from the disc: intro_60, attract_60)"
        );
        let transcoded = bink_hle::Selection::Playback { dir: dir.clone(), names: vec![CREDITS_NAME.into()] };
        assert_eq!(
            describe(&source, &transcoded),
            "playback (2 from the disc: intro_60, attract_60; 1 transcoded: credits_60)"
        );
        assert_eq!(describe(&bink_hle::BikSource::new(), &none), none.to_string());

        let rt = runtime::Runtime::new(runtime::Guest::new(), runtime::Dispatch::default());
        let (mode, hle, _) = install(&rt, &Movies::Dir(dir.clone()), &disc, files.clone(), None, None, 1.0);
        assert_eq!(mode, bink_hle::Mode::Playback);
        assert!(hle.has_source());
        // Off and a skipping run ignore the disc.
        let (mode, _, _) = install(&rt, &Movies::Off, &disc, files.clone(), None, None, 1.0);
        assert_eq!(mode, bink_hle::Mode::Skip);
        let (mode, _, _) = install(&rt, &Movies::Auto, &disc, files.clone(), Some("lockstep"), None, 1.0);
        assert_eq!(mode, bink_hle::Mode::Skip);
        // The browser's install: the disc's or nothing.
        let (mode, hle, attract) = install_from_disc(&rt, &files, None);
        assert_eq!(mode, bink_hle::Mode::Playback);
        assert!(hle.has_source());
        assert!(matches!(attract.asset(), AssetStatus::Ready));
        // A disc with the intro alone plays it and keeps the menu's music.
        let (mode, _, attract) = install_from_disc(&rt, &files[..1], None);
        assert_eq!(mode, bink_hle::Mode::Playback);
        assert!(matches!(attract.asset(), AssetStatus::Unavailable(why) if why.contains(ATTRACT_NAME)));
        let (mode, _, attract) = install_from_disc(&rt, &[], None);
        assert_eq!(mode, bink_hle::Mode::Skip);
        assert!(matches!(attract.asset(), AssetStatus::Unavailable(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_attract_reads_the_menu_timer_at_a_slice() {
        use agent_proto::{Request, code, method};
        use guest_layout::points::{
            SCENARIO, UI_ATTRACT_RESET, UI_ATTRACT_TIMEOUT, UI_CLOCK, UI_LAST_INPUT,
            UI_MUSIC_GATE, UI_MUSIC_STATE,
        };
        use serde_json::{Value, json};

        let mut guest = runtime::Guest::new();
        let scenario = 0x1_0000;
        for addr in [
            scenario,
            SCENARIO.base,
            UI_CLOCK.base,
            UI_ATTRACT_RESET.base,
            UI_MUSIC_GATE.base,
            UI_MUSIC_STATE.base,
            bink_hle::addr::ST_BINK,
        ] {
            guest
                .map_zeroed(addr & !0xfff, 0x1000, runtime::guest::Permissions::RW)
                .unwrap();
        }
        guest.set_u32(SCENARIO.base, scenario).unwrap();
        guest.set_u16(scenario + 0x10, 2).unwrap();
        guest.set_u32(UI_CLOCK.base, 4_000).unwrap();
        guest.set_u32(UI_LAST_INPUT.base, 500).unwrap();
        guest.set_u32(UI_ATTRACT_RESET.base, 1_000).unwrap();
        guest.set_u32(UI_ATTRACT_TIMEOUT.base, 80_000).unwrap();
        guest.set_u8(UI_MUSIC_GATE.base, 1).unwrap();
        let rt = runtime::Runtime::new(guest, runtime::Dispatch::default());
        let agent = agent::Agent::new();
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        let attract = crate::attract::Attract::new(
            bink_hle::BinkHle::skip_only(),
            AttractAsset::new(AssetStatus::Unavailable("no movie".into())),
        );
        attract.install(&mut registry, Some(&agent)).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let conn = agent.connect(tx);
        let call = |params| -> Value {
            let request = Request::new(1, method::UI_ATTRACT, params);
            agent.submit(conn, &serde_json::to_string(&request).unwrap());
            agent.between_slices(&mut agent::GuestReader::new(|| rt.memory()), 0);
            serde_json::from_str(&rx.try_recv().unwrap()).unwrap()
        };
        let reply = call(json!({}));
        let state = &reply["result"];
        assert_eq!(state["enabled"], true);
        assert_eq!(state["state"], "idle");
        assert_eq!(state["asset"], json!({"state": "unavailable", "reason": "no movie"}));
        assert_eq!(state["timer"]["idle_ms"], 3_000);
        assert_eq!(state["timer"]["music_allowed"], true);
        assert_eq!(state["timer"]["attract_timeout_ms"], 80_000);
        assert_eq!(
            call(json!({"force": true}))["error"]["code"],
            code::INVALID_PARAMS
        );
    }

    #[test]
    fn level_boots_and_headless_runs_skip_unless_a_dir_is_named() {
        let dir = Movies::Dir("/m".into());
        // A windowed menu boot plays the movies.
        assert_eq!(why_off(&Movies::Auto, false, None, false), None);
        // A level boot or a headless run skips by default, with the reason.
        let level = why_off(&Movies::Auto, false, Some("01a_tutorial"), false).unwrap();
        assert!(level.starts_with("level boot 01a_tutorial"), "{level}");
        let headless = why_off(&Movies::Auto, false, None, true).unwrap();
        assert!(headless.starts_with("headless run"), "{headless}");
        // --movies DIR plays them there.
        assert_eq!(why_off(&dir, false, Some("01a_tutorial"), true), None);
        // Lockstep always skips.
        assert_eq!(
            why_off(&dir, true, None, false).as_deref(),
            Some("lockstep")
        );
        assert_eq!(why_off(&Movies::Off, false, None, true), None);
        assert_eq!(Movies::Off.dir(), None);
        assert_eq!(dir.dir(), Some("/m".into()));
        assert_eq!(vfs_path(INTRO_NAME), "\\Device\\CdRom0\\bink\\intro_60.bik");
    }
}
