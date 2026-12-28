//! `h2 play`: the boot driver (crates/apps/boot) inside the host shell
//! (crates/apps/app). The window stays on the main thread; the game runs on
//! app's guest thread under `boot::run_hosted`, presenting through the
//! shell's frame handoff, playing DirectSound's logical-time output on the
//! default audio device, and reading the window's keyboard and the host's
//! pads. See docs/apps/app/app.md "Playing: h2 play".

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use timeline::host_clock::Instant;

use agent::editor::{EditorLink, MarkAvailability};
use agent_proto::editor::Mode;
use anyhow::{Context, Result, bail, ensure};
use cli_help::Help;
use input::backend::scripted::{ScriptedInput, Timeline};
use input::bindings::{Bindings, Control, Input};

/// Studio prepares the same cached module that Play will open.
pub(crate) fn default_image_dir() -> PathBuf {
    std::env::var_os("H2_IMAGE")
        .filter(|value| !value.is_empty())
        .map_or_else(|| std::env::temp_dir().join("h2boot"), PathBuf::from)
}

static HELP: Help = Help {
    name: "h2 play",
    usage: &[
        "h2 play [DISC] [OPTIONS]",
        "h2 play --follow [FOLLOW OPTIONS] [OPTIONS]",
        "h2 play --watch [WATCH OPTIONS] [OPTIONS]",
    ],
    summary: "Open a window and play the recompiled game, building the module first when it is not current.",
    commands: &[],
    options: &[
        ("--out <PATH>", "the build folder (default: $H2_IMAGE, else $TMPDIR/h2boot)"),
        ("--tier <auto|bridge|fast|clang>", "which module to run (default: auto, or $H2_TIER)"),
        ("--data <PATH>", "the data folder, where saves live (default: $H2_DATA, else the app data folder)"),
        ("--prepare-only", "with --level incursion --data PATH, prepare and validate the native map without launching"),
        ("--kit-data <PATH>", "with --prepare-only, read the installed kit from PATH/tags (default: --data)"),
        ("--slices <N>", "stop after N slices and close the window (default: no limit)"),
        ("--transfers <N>", "transfers per slice (default 50000000)"),
        ("--film <PATH>", "record guest inputs and the simulation to a new .h2film file"),
        ("--set <KEY=VALUE>", "set one of our settings for this run only; repeat for more"),
        ("--fps <30|60|120|uncapped>", "how often the window presents (default: the saved setting, or $H2_FPS)"),
        ("--status", "print the frame rates each second and the slice count every 1000 slices"),
        ("--frame-stats", "show frame time and its split in the window and on stderr (or H2_FRAME_STATS=1)"),
        ("--no-watermark", "hide the development-build watermark (or H2_WATERMARK=0); F3 toggles it"),
        ("--input-timeline <PATH>", "play an input timeline on guest time instead of live input"),
        ("--bindings <PATH>", "read key and pad bindings from a TOML file"),
        ("--icons <auto|xbox|xbox360|playstation|keyboard|remote>", "the button pictures in prompts (default: auto, follows the device in use; or $H2_ICONS)"),
    ],
    sections: &[
        (
            "WINDOW OPTIONS",
            &[
                ("--aspect <source|4:3|16:9>", "the picture's shape (default: the window's)"),
                ("--scaling <fit|integer|stretch>", "how the picture fills the window"),
                ("--nearest", "scale with the nearest-neighbour filter"),
                ("--fullscreen", "start fullscreen"),
                ("--title <TEXT>", "the window title (default: Halo 2)"),
                ("--tile <I/N>", "size and place the window as column I (from 0) of N across the screen"),
                ("--no-vsync", "turn vertical sync off"),
                ("--no-audio", "play no sound"),
                ("--no-gamepads", "ignore gamepads"),
            ],
        ),
        (
            "SPEED OPTIONS",
            &[
                ("--speed <X>", "hold the game at X times real time, 0.125 to 8 (default 1)"),
                ("--unpaced", "do not pace the game to real time, for benchmarks"),
            ],
        ),
        (
            "LEVEL OPTIONS",
            &[
                ("--level <MAP>", "start this level (or $H2_LEVEL), incursion to build from disc, or - for Studio's held stdin launch"),
                ("--difficulty <easy|normal|heroic|legendary>", "a campaign level's difficulty (default: normal, or $H2_DIFFICULTY)"),
                ("--game-variant <PATH>", "play a multiplayer level with this .h2variant"),
                ("--variant <NAME>", "play this stock game type (slayer, ctf, ...)"),
                ("--time-limit <SECS>", "the game variant's time limit, 0 for none"),
                ("--endless", "no time limit or score to win (multiplayer)"),
                ("--seed <N>", "with --level incursion: the Director's seed, 0 to 4294967295 (default: random)"),
                ("--incursion-force <LIST>", "with --level incursion, for tests: force seed-gated features on (pelican, warthog, marine, island, causeway, carrier)"),
                ("--lab-director", "with --level incursion in a lab job: run the in-game Director anyway (scripts/agent-drive incursion-run)"),
                ("--players <N>", "seat N local players (1 to 4) in split screen, the extra ones on neutral pads"),
            ],
        ),
        (
            "MOVIE AND IMPORT OPTIONS",
            &[
                ("--movies <PATH>", "play the movies `h2 movies` installed there (default: the standard install)"),
                ("--no-movies", "skip movie playback"),
                ("--no-import", "skip importing new or stale disc-folder sources (or set H2_IMPORT=0)"),
                ("--no-mappack", "skip the Map Pack install (or set H2_MAPPACK=0)"),
                ("--no-halo1", "skip the Halo 1 import (or set H2_HALO1=0)"),
                ("--no-halo3", "skip the Halo 3 import (or set H2_HALO3=0)"),
            ],
        ),
        (
            "LIVE OPTIONS",
            &[
                ("--offline, --no-live", "play offline and contact nothing (default)"),
                ("--live", "sign in to Xbox Live at live.forbes.red (or $H2_LIVE_SERVER)"),
                ("--live-server <URL>", "sign in to that service instead"),
                ("--join <URL>", "open a Halo 2 session link (implies --live)"),
                ("--gamertag <NAME>", "the Live account to play as (default: the last one used)"),
                ("--invite <CODE>", "the invite code, when the server is invite-only"),
                ("--signin-terminal", "ask for the account code on the terminal before the game starts"),
                ("--live-local", "run the Live service in this process, on 127.0.0.1"),
                ("--live-listen <ADDR>", "serve the embedded service there (implies --live-local)"),
                ("--live-tunnel, --tunnel", "publish the embedded server through a cloudflared quick tunnel"),
                ("--live-tunnel-name <NAME>, --tunnel-name <NAME>", "run the named tunnel NAME at a lasting URL"),
                ("--live-tunnel-url <URL>, --hostname <HOST>", "the lasting URL (or host) of the named tunnel"),
                ("--no-tunnel-setup", "skip the Cloudflare login, tunnel creation and routing"),
            ],
        ),
        (
            "EDITOR OPTIONS",
            &[
                ("--editor", "start the game for a tool to hold (needs --level; no Live, film or timeline)"),
                ("--window", "show the window in --editor mode"),
                ("--editor-size <WxH>", "the hidden window's size, so the tool reads that picture"),
                ("--editor-hold", "pause as soon as the level is loaded, for the tool to resume"),
                ("--editor-view <JSON|->", "opening render.view pose for --editor --editor-hold, or - to await the preview on stdin"),
                ("--editor-walkthrough", "keep mission scripts running, with no AI and no cutscenes"),
                ("--mission <PATH>", "play the campaign --level with this mission's settings (a campaign.toml level)"),
                ("--bots <N>", "seat N Clankers (1 to 15) in an --editor multiplayer level"),
                ("--bot-difficulty <easy|normal|heroic|legendary|mixed>", "the bots' difficulty (default: normal)"),
                ("--forge", "boot an --editor multiplayer level as a Forge session"),
                ("--map-variant <PATH>", "open Forge with this .h2mapvariant of the level's map"),
            ],
        ),
        (
            "FOLLOW AND WATCH",
            &[
                ("--follow", "keep playing while each new commit builds, then offer a restart (see `h2 play --follow --help`)"),
                ("--watch", "reload rules scripts and rebuild as your checkout changes, then offer a restart (see `h2 play --watch --help`)"),
            ],
        ),
        (
            "KEYS",
            &[
                ("Escape", "START"),
                ("Space, Enter", "A"),
                ("V, Backspace", "B"),
                ("E, Q", "X, Y"),
                ("Tab", "BACK"),
                ("arrows, WASD", "d-pad, left stick; the mouse looks (click to capture)"),
                ("Cmd+Q, Cmd+F, Cmd+P", "quit, fullscreen, pause"),
                ("F3, backquote", "the watermark, the debug menu (H2_DEBUG_MENU=0 turns it off)"),
                ("F5, F6", "with --follow or --watch: restart into an update, hide the banner"),
            ],
        ),
        (
            "ENVIRONMENT",
            &[
                ("H2_DISC", "the disc, when none is given"),
                ("H2_RESOLUTION", "native or WIDTHxHEIGHT"),
                ("H2_RENDER_SCALE", "a resolution multiplier"),
                ("H2_OPT", "the optimisation level; use the same as `h2 build`"),
                ("H2_CLOUD_SAVES", "0 keeps saves off the Live account"),
                ("H2_LIVE_DB", "the database for --live-local (default: postgres://localhost/h2live)"),
                ("H2_LIVE_WEB", "the web app --live-local serves (default: web/dist)"),
                ("H2_BOOT_STOP_AT_PRESENT", "close the window when the guest returns"),
            ],
        ),
    ],
    examples: &[
        "h2 play disc/halo2.iso",
        "h2 play --level 03a_oldmombasa --difficulty heroic",
        "h2 play --fps 60 --fullscreen --set graphics.fov=95",
        "h2 play --live --gamertag Chief",
    ],
    see: &["docs/apps/app/app.md", "docs/apps/app/level-boot.md", "docs/live/live.md"],
};

/// The play bindings: input's Halo defaults, plus Enter for A and Backspace
/// for B so the menus work the way a desktop user expects.
pub fn play_bindings() -> Bindings {
    let mut b = Bindings::default();
    for (control, key) in [(Control::A, "enter"), (Control::B, "backspace")] {
        let list = b.bind.entry(control).or_default();
        let key = Input::Key(key.into());
        if !list.contains(&key) {
            list.push(key);
        }
    }
    b
}

/// Kernel calls `h2 play` keeps in memory for the report (the run is
/// unbounded; the headless trace keeps them all).
const TRACE_LIMIT: usize = 4096;

/// Opens the default output device on the audio output thread, or a sink
/// nobody plays (counted as dropped frames) if there is none or `audio` is
/// off. Either way audio time stays the kernel's. On macOS, with `spatial`
/// (`audio.spatial`, on by default), the device is opened through
/// AVAudioEngine so positioned sounds play as spatial objects; if that
/// cannot start, the stereo output plays (docs/platform/audio/spatial-output.md).
fn audio_sink(audio: bool, spatial: bool) -> boot::dsound_glue::SinkOpener {
    Box::new(move || -> Box<dyn audio::AudioSink> {
        #[cfg(target_os = "macos")]
        if audio && spatial {
            match audio::spatial_out::SpatialSink::open_default() {
                Ok(s) => {
                    eprintln!(
                        "play: spatial audio on the default output ({} channels, {} objects) at {} Hz",
                        s.output_channels(),
                        audio::AudioSink::object_slots(&s),
                        audio::AudioSink::sample_rate(&s)
                    );
                    return Box::new(s);
                }
                Err(e) => eprintln!("play: spatial audio unavailable ({e}); stereo output"),
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = spatial;
        if audio {
            match audio::output::DeviceSink::open_default() {
                Ok(d) => {
                    eprintln!(
                        "play: audio on {} at {} Hz",
                        d.device_id(),
                        audio::AudioSink::sample_rate(&d)
                    );
                    return Box::new(d);
                }
                Err(e) => eprintln!("play: no audio device ({e}); audio is discarded"),
            }
        }
        Box::new(audio::NullSink::new(48_000, 48_000 / 4))
    })
}

/// What [`pad_speaker`] sets up: the output, the HID thread and the switch.
type PadParts = (
    Option<boot::dsound_glue::PadSpeaker>,
    Option<input::pad_hid::PadHid>,
    Arc<boot::speaker_setting::SpeakerSetting>,
);

/// The DualSense HID thread (mute button and LED, `H2_PAD_MUTE`, on by
/// default; the speaker path), the on/off switch behind the Controls
/// screen's Controller Speaker row (`pad_speaker.enabled` in `store`;
/// `H2_PAD_SPEAKER`, when set, wins) and, unless `H2_PAD_SPEAKER=0` or audio
/// is off, the controller-speaker output (docs/platform/audio/playstation-audio.md). A bad
/// setting is reported and that part stays off.
///
/// Where no PlayStation controller's audio device is found and a Steam
/// Controller thread runs (`steam`), the routed sounds go to its trackpad
/// actuators instead, as haptics (`H2_PAD_SPEAKER_DEVICE=haptics` asks for
/// that alone; docs/platform/input/steam-controller.md). The device list is read once here.
fn pad_speaker(
    audio: bool,
    gamepads: bool,
    store: &Arc<settings::Store>,
    steam: Option<&input::steam_pad::SteamPads>,
) -> PadParts {
    let setting = Arc::new(boot::speaker_setting::SpeakerSetting::new(Arc::clone(
        store,
    )));
    // --no-gamepads also skips the mute button's HID thread, even with audio on.
    if !gamepads {
        for key in [
            boot::setting_defs::PAD_SPEAKER.key,
            boot::setting_defs::PAD_MUTE.key,
        ] {
            let _ = store.force(key, settings::Value::Bool(false), "gamepads are off");
        }
        return (None, None, setting);
    }
    let env = |k: &str| std::env::var(k).ok();
    let config = dsound::padroute::PadSpeakerConfig::from_env(env)
        .map_err(|e| eprintln!("play: controller speaker off: {e}"))
        .ok();
    // No audio, or bad controller-speaker settings: off, and the row locked.
    let why = if !audio {
        Some("audio is off")
    } else {
        config.is_none().then_some("its settings are bad")
    };
    if let Some(why) = why {
        let _ = store.force(
            boot::setting_defs::PAD_SPEAKER.key,
            settings::Value::Bool(false),
            why,
        );
    }
    // The output is opened whenever the variable allows it, so the row can
    // turn the speaker on during the run; the setting decides what reaches it.
    let config = config.filter(|c| c.enabled && audio);
    // The mute button: `voice.mute_button` (H2_PAD_MUTE, the Voice screen's
    // Mute Button row). A row press reaches the HID thread at once, so the
    // thread runs while the row can still turn it on (not when
    // H2_PAD_MUTE=0 locks it off and the speaker is off).
    let key = boot::setting_defs::PAD_MUTE.key;
    let mute = store.handle::<bool>(key).get();
    let may_mute = mute || !store.state(key).is_some_and(|s| s.locked);
    let hid_config = input::pad_hid::PadHidConfig { mute };
    let hid = pad_hid(hid_config, may_mute || config.is_some());
    if let Some(switch) = hid.as_ref().map(input::pad_hid::PadHid::mute_switch) {
        store.on_change(key, move |v| switch.set(v.as_bool().unwrap_or(true)));
    }
    let Some(config) = config else {
        return (None, hid, setting);
    };
    if !setting.enabled() {
        eprintln!(
            "play: controller speaker off (Settings > Controls > Controller Speaker turns it on)"
        );
    }
    let names = audio::output::DeviceSink::output_device_names();
    let target = audio::devices::pick_speaker(&names, &config.device, steam.is_some());
    if let (Some(audio::devices::Speaker::Haptics), Some(pads)) = (target, steam) {
        eprintln!("play: controller speaker on the Steam Controller's trackpads, as haptics");
        let pads = pads.clone();
        let live = Arc::clone(&setting);
        let side = dsound::SideOutput {
            open: Box::new(move || {
                Some(Box::new(boot::steam_speaker::HapticSink::over(pads))
                    as Box<dyn audio::AudioSink>)
            }),
            on_live: Some(Box::new(move |on| live.side_live(on))),
        };
        let pad = boot::dsound_glue::PadSpeaker {
            config: config.for_haptics(),
            side,
            setting: Arc::clone(&setting),
        };
        return (Some(pad), hid, setting);
    }
    if let Some(switch) = hid.as_ref().map(input::pad_hid::PadHid::speaker_switch) {
        setting.attach_hid(move |on| switch.set(on));
    }
    let device = config.device.clone();
    let live = Arc::clone(&setting);
    let side = dsound::SideOutput {
        open: Box::new(
            move || match audio::output::DeviceSink::open_named(&device) {
                Ok(d) => {
                    eprintln!(
                        "play: controller speaker on {} at {} Hz",
                        d.device_id(),
                        audio::AudioSink::sample_rate(&d)
                    );
                    Some(Box::new(d) as Box<dyn audio::AudioSink>)
                }
                Err(e) => {
                    eprintln!(
                        "play: no controller speaker matching {device:?} ({e}); every sound stays on the main output"
                    );
                    None
                }
            },
        ),
        on_live: Some(Box::new(move |on| live.side_live(on))),
    };
    let pad = boot::dsound_glue::PadSpeaker {
        config,
        side,
        setting: Arc::clone(&setting),
    };
    (Some(pad), hid, setting)
}

/// The Steam Controller thread, when pads are wanted, the platform has raw
/// HID and `H2_STEAM_PAD` is not `0`. Its tuning follows the Controls screen's
/// Steam rows (`steam_pad.*`).
fn steam_pads(
    config: &app::AppConfig,
    store: &settings::Store,
) -> Option<input::steam_pad::SteamPads> {
    if !config.gamepads
        || config.scripted_input.is_some()
        || std::env::var("H2_STEAM_PAD").is_ok_and(|v| v == "0")
    {
        return None;
    }
    let open = input::steam_pad::platform_opener()?;
    let tuning = boot::setting_defs::steam_tuning(store);
    Some(input::steam_pad::spawn(open, tuning, Default::default()))
}

/// The HID thread, when it may have something to do and can run here.
fn pad_hid(config: input::pad_hid::PadHidConfig, wanted: bool) -> Option<input::pad_hid::PadHid> {
    let open = input::pad_hid::platform_opener().filter(|_| wanted)?;
    Some(input::pad_hid::spawn(open, config, Default::default()))
}

/// The boot `Host` for one shell guest thread: D3D presents into the
/// window's handoff, DirectSound plays on the audio device, XAPI reads the
/// window's input, and every slice paces against the wall clock and stops
/// when the window closes.
fn hosted(
    mut host: app::GuestHost,
    audio: bool,
    status: bool,
    timeline: Option<ScriptedInput>,
    interrupted: Arc<AtomicBool>,
    icons: boot::icons::IconOptions,
    store: Arc<settings::Store>,
    steam: Option<input::steam_pad::SteamPads>,
) -> boot::Host {
    let native_target: boot::run_opts::NativeTarget = Arc::new(host.native_target());
    let view = boot::run_opts::DisplayView {
        native_target,
        viewer_output: None,
        viewer_lod: None,
        display_size: Arc::new(host.display_size()),
    };
    let gfx = host.gfx_context();
    let presenter = host.presenter(mark_frame);
    let input = host.take_input();
    let keyboard = host.keyboard().cloned();
    let (pad_speaker, pad_hid, _speaker_setting) =
        pad_speaker(audio, icons.gamepads, &store, steam.as_ref());
    let fov = store.handle::<u32>(boot::setting_defs::FOV.key).get();
    if fov != boot::setting_defs::FOV_RETAIL as u32 {
        eprintln!("play: field of view {fov} degrees");
    }
    boot::Host {
        film_out: None,
        film_auto: Default::default(),
        film_view: None,
        film_media: None,
        film_capture: None,
        host_light: false,
        levels_native: false,
        levels_only: false,
        host_bots: false,
        gfx: Some(gfx),
        presenter: Some(presenter),
        gfx_view: Some(view),
        unpaced_display: host.pace_policy() == app::PacePolicy::Unpaced,
        game_speed: match host.pace_policy().speed() {
            None => boot::run_opts::GameSpeed::Unpaced,
            Some(1.0) => boot::run_opts::GameSpeed::RealTime,
            Some(x) => boot::run_opts::GameSpeed::Scaled(x),
        },
        audio_sink: Some(audio_sink(audio, boot::audio_spatial_wanted())),
        voice_io: Some(voice::host::HostVoiceIo::opener()),
        pad_speaker,
        debug_menu: None,
        theater: None,
        theater_playback: None,
        perf_overlay: None,
        cheat_line: None,
        readout: None,
        game_code: None,
        editor_link: None,
        debug_views: None,
        world_line_sources: Vec::new(),
        discoverable_agent: false,
        embedded_live: false,
        settings: Some(store),
        trace_limit: Some(TRACE_LIMIT),
        // `run` sets it from --level or H2_LEVEL, resolved before the window.
        level: None,
        level_local_profile: false,
        input,
        keyboard,
        icons: Some(icons),
        return_to_menu: Some(host.loading_screen()),
        between_slices: Some(Box::new({
            let mut slices = 0u64;
            // The HID thread lives as long as the run.
            let _pad_hid = pad_hid;
            move |k: &kernel::Kernel| {
                let _ = &_pad_hid;
                slices += 1;
                let now = k.clock().counter();
                // A timeline plays on guest time; the next pump sees it.
                if let Some(t) = &timeline
                    && let Err(e) = t.advance_to(now)
                {
                    eprintln!("play: input timeline: {e}");
                }
                if status && slices.is_multiple_of(1000) {
                    // H2_BOOT_INPUT counts slices; this says where a run is.
                    eprintln!("play: slice {slices}, guest time {:.1}s", now as f64 / 1e7);
                }
                if interrupted.load(Ordering::Relaxed) {
                    return false;
                }
                let _pace = timeline::phase::enter(timeline::phase::Phase::Pace);
                host.tick(now) == app::Control::Continue
            }
        })),
        // `run` sets it when cloud saves are on.
        before_map: None,
        on_vfs: None,
    }
}

/// A player session records into the film library unless it runs as a lab
/// job (its frame times stay comparable with earlier jobs; `H2_FILM_OUT`
/// records one on purpose). A session link joined at launch or later is
/// noted and the recording carries on (`Session::outside_change`).
fn film_auto_request(lab_job: bool) -> boot::theater::autorecord::Request {
    use boot::theater::autorecord::Request;
    if lab_job {
        Request::Skip("a lab job records a film only with H2_FILM_OUT")
    } else {
        Request::On
    }
}

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
/// How long after the first signal the process exits regardless (the
/// guest's report gets `shutdown_timeout`, 10 s, of this).
const SIGNAL_DEADLINE: Duration = Duration::from_secs(20);

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
/// What a terminal signal does.
#[derive(Debug, PartialEq, Eq)]
enum OnSignal {
    /// The first: the run is stopping and the window closing.
    Stopping,
    /// A second: exit now.
    ExitNow,
}

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
/// The first signal ends the run like a window close: the guest is asked to
/// stop (waking it from a pause), and the window closes even if the guest
/// has already exited and the window only shows its outcome. A second
/// exits at once.
fn on_signal(interrupted: &AtomicBool, closer: &app::Closer) -> OnSignal {
    if interrupted.swap(true, Ordering::Relaxed) {
        return OnSignal::ExitNow;
    }
    closer.close();
    OnSignal::Stopping
}

/// Ctrl-C or SIGTERM in the terminal: see [`on_signal`]; if the process is
/// still alive [`SIGNAL_DEADLINE`] after the first, it exits anyway. Must
/// run before any thread exists, so every thread inherits the blocked mask
/// and only the watcher sees the signals. A signal the parent set to ignore
/// (a shell's `&` ignores SIGINT) stays ignored.
#[cfg(unix)]
fn watch_signals(closer: app::Closer) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    // SAFETY: plain libc signal-mask calls on a local, initialised set.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    let f = Arc::clone(&flag);
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            loop {
                let mut sig = 0;
                // SAFETY: `set` is a valid set; sigwait only writes `sig`.
                if unsafe { libc::sigwait(&set, &mut sig) } != 0 {
                    return;
                }
                match on_signal(&f, &closer) {
                    OnSignal::ExitNow => std::process::exit(130),
                    OnSignal::Stopping => {
                        eprintln!("play: interrupted; stopping the run (again to exit now)");
                        let _ = std::thread::Builder::new().name("signal-deadline".into()).spawn(|| {
                            std::thread::sleep(SIGNAL_DEADLINE);
                            eprintln!("play: still running {SIGNAL_DEADLINE:?} after the signal; exiting");
                            std::process::exit(130);
                        });
                    }
                }
            }
        })
        .expect("spawning the signal watcher");
    flag
}

/// Ctrl-C and Ctrl-Break in the console: [`on_signal`] from the console
/// control handler's own thread, with the same deadline and second-signal
/// exit as the Unix watcher.
#[cfg(windows)]
fn watch_signals(closer: app::Closer) -> Arc<AtomicBool> {
    use std::sync::OnceLock;
    static WATCH: OnceLock<(Arc<AtomicBool>, app::Closer)> = OnceLock::new();
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    unsafe extern "system" fn handler(kind: u32) -> i32 {
        // CTRL_C_EVENT, CTRL_BREAK_EVENT; a console close or logoff is left to the system.
        if kind > 1 {
            return 0;
        }
        let Some((flag, closer)) = WATCH.get() else { return 0 };
        match on_signal(flag, closer) {
            OnSignal::ExitNow => std::process::exit(130),
            OnSignal::Stopping => {
                eprintln!("play: interrupted; stopping the run (again to exit now)");
                let _ = std::thread::Builder::new().name("signal-deadline".into()).spawn(|| {
                    std::thread::sleep(SIGNAL_DEADLINE);
                    eprintln!("play: still running {SIGNAL_DEADLINE:?} after the signal; exiting");
                    std::process::exit(130);
                });
            }
        }
        1
    }
    let flag = Arc::new(AtomicBool::new(false));
    if WATCH.set((Arc::clone(&flag), closer)).is_err() {
        return flag;
    }
    // SAFETY: registers a handler that only touches the statics above.
    if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
        eprintln!("play: Ctrl-C handler not installed: {}", std::io::Error::last_os_error());
    }
    flag
}

#[cfg(not(any(unix, windows)))]
fn watch_signals(_: app::Closer) -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

pub(crate) mod editor;
mod forge;
mod incursion;
mod incursion_menu;
pub(crate) mod theater;

pub fn run(args: Vec<String>) -> Result<()> {
    run_with_theater(args, Some(theater::open_library))
}

pub(crate) fn run_with_theater(
    args: Vec<String>,
    open_library: Option<boot::theater_ui::adapter::OpenLibrary>,
) -> Result<()> {
    #[cfg(unix)]
    if args.iter().any(|a| a == "--watch") {
        return crate::watch::run(args);
    }
    #[cfg(unix)]
    if args.iter().any(|a| a == "--follow") {
        return crate::follow::run(args);
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    // The host's microphones and outputs, for the Voice screen's device
    // rows and `--set voice.microphone=...`: listed once, before any
    // setting is read.
    boot::voice_settings::use_host_devices(&audio::voice::HostDevices);
    let mut out = default_image_dir();
    let mut data = content::store::default_data_root();
    let mut slices = u64::MAX;
    let mut transfers = 50_000_000u64;
    let mut disc = None;
    let mut audio = true;
    let mut movies = boot::movies_glue::Movies::Auto;
    let mut no_mappack = false;
    let mut no_halo1 = false;
    let mut no_halo3 = false;
    let mut no_import = false;
    let mut follow_status = None;
    let mut icons: Option<font::icons::IconChoice> = None;
    let mut frame_stats = timeline::phase::Config::from_env();
    let mut no_watermark = false;
    let mut flags: Vec<settings::Flag> = Vec::new();
    let mut play_mix = None;
    let mut live = crate::play_live::LiveOpts::default();
    let mut film_out = None;
    let mut level_flag: Option<String> = None;
    let mut game_variant = None;
    let mut variant_flags = VariantFlags::default();
    let mut difficulty_flag: Option<String> = None;
    let mut tier: Option<boot::tier::Choice> = None;
    let mut editor_flag = false;
    let mut players_flag: Option<u32> = None;
    let mut bots_flag: Option<String> = None;
    let mut bot_difficulty_flag: Option<String> = None;
    let mut forge_flag = false;
    let mut map_variant: Option<PathBuf> = None;
    let mut window_flag = false;
    let mut editor_size: Option<(u32, u32)> = None;
    let mut editor_hold = false;
    let mut editor_view = None;
    let mut editor_walkthrough = false;
    let mut editor_mission: Option<PathBuf> = None;
    let mut config = app::AppConfig {
        // boot's DirectSound output owns the device; the shell's own
        // AudioOut would open it a second time (its discard renderer only
        // consumes the unused `GuestHost::mixer`).
        audio: false,
        title: "Halo 2".into(),
        aspect: app::DisplayAspect::Drawable,
        window_matches_monitor_aspect: true,
        bindings: play_bindings(),
        // The run prints its report before the guest thread returns.
        shutdown_timeout: Duration::from_secs(10),
        fps: app::fps::FpsTarget::from_env().map_err(anyhow::Error::msg)?,
        ..app::AppConfig::default()
    };
    let mut lobby = None;
    let mut direct = incursion::Direct::default();
    let mut lab_director = false;
    #[cfg(unix)]
    let mut replay = incursion_menu::Replay::default();
    let mut it = args.iter().cloned();
    while let Some(a) = it.next() {
        #[cfg(unix)]
        let first = args.len() - it.len() - 1;
        let mut val = || it.next().ok_or_else(|| HELP.error(format!("{a} needs a value")));
        if live.take(&a, &mut val)? {
            continue;
        }
        match a.as_str() {
            "--out" => out = PathBuf::from(val()?),
            "--tier" => tier = Some(boot::tier::Choice::parse(&val()?)?),
            "--data" => data = PathBuf::from(val()?),
            "--slices" => slices = val()?.parse()?,
            "--transfers" => transfers = val()?.parse()?,
            "--aspect" => {
                config.aspect = match val()?.as_str() {
                    "4:3" => app::DisplayAspect::Standard,
                    "16:9" => app::DisplayAspect::Widescreen,
                    "source" => app::DisplayAspect::Source,
                    v => return Err(HELP.error(format!("unknown aspect {v}: use source, 4:3 or 16:9"))),
                }
            }
            "--scaling" => {
                config.scaling = match val()?.as_str() {
                    "fit" => app::Scaling::Fit,
                    "integer" => app::Scaling::Integer,
                    "stretch" => app::Scaling::Stretch,
                    v => return Err(HELP.error(format!("unknown scaling {v}: use fit, integer or stretch"))),
                }
            }
            "--nearest" => config.filter = app::Filter::Nearest,
            "--fullscreen" => config.fullscreen = true,
            "--title" => config.title = val()?,
            "--tile" => {
                let v = val()?;
                config.tile = Some(
                    app::tile::parse(&v)
                        .ok_or_else(|| HELP.error(format!("--tile {v}: column I of N, as 0/2")))?,
                );
            }
            "--no-audio" => audio = false,
            "--movies" => movies = boot::movies_glue::Movies::Dir(PathBuf::from(val()?)),
            "--no-movies" => movies = boot::movies_glue::Movies::Off,
            "--no-mappack" => no_mappack = true,
            "--no-halo1" => no_halo1 = true,
            "--no-halo3" => no_halo3 = true,
            "--no-import" => no_import = true,
            "--no-gamepads" => config.gamepads = false,
            "--no-vsync" => config.vsync = false,
            "--fps" => {
                let v = val()?;
                config.fps = app::fps::FpsTarget::parse(&v).map_err(anyhow::Error::msg)?;
                flags.push(settings::Flag {
                    key: boot::setting_defs::FPS.key.into(),
                    value: v,
                    flag: "--fps",
                });
            }
            "--unpaced" => config.pacing = app::PacePolicy::Unpaced,
            "--speed" => {
                let v = val()?;
                config.pacing = v
                    .parse::<f64>()
                    .ok()
                    .and_then(app::PacePolicy::scaled)
                    .ok_or_else(|| HELP.error(format!("--speed {v}: a number from 0.125 to 8")))?;
            }
            "--status" => config.log_status = true,
            "--no-watermark" => no_watermark = true,
            "--frame-stats" => {
                frame_stats.get_or_insert(timeline::phase::Config {
                    log_every_ns: Some(1_000_000_000),
                    window_ns: timeline::phase::Config::DEFAULT_WINDOW_NS,
                    worst: 10,
                    ..Default::default()
                });
            }
            "--set" => {
                let text = val()?;
                match crate::settings_cmd::set_flag(&text) {
                    Ok(flag) => {
                        if flag.key == boot::setting_defs::GAME_SANDBOX.key {
                            play_mix = None;
                        }
                        flags.push(flag);
                    }
                    Err(why) => {
                        let Some(id) = text.strip_prefix("game.sandbox=") else { return Err(why) };
                        play_mix = Some(id.to_owned());
                    }
                }
            }
            "--film" => film_out = Some(PathBuf::from(val()?)),
            "--editor" => editor_flag = true,
            "--forge" => forge_flag = true,
            "--map-variant" => map_variant = Some(PathBuf::from(val()?)),
            "--window" => window_flag = true,
            "--editor-hold" => editor_hold = true,
            "--editor-view" => editor_view = Some(val()?),
            "--editor-walkthrough" => editor_walkthrough = true,
            "--mission" => editor_mission = Some(PathBuf::from(val()?)),
            "--editor-size" => editor_size = Some(editor::size(&val()?)?),
            "--level" => level_flag = Some(val()?),
            "--incursion-lobby" => {
                ensure!(lobby.is_none(), "Repeated Incursion menu options");
                lobby = Some(incursion_menu::Choice::parse(&val()?)?);
            }
            "--seed" => direct.seed(&val()?)?,
            "--incursion-force" => direct.force(&val()?)?,
            "--lab-director" => lab_director = true,
            "--game-variant" => game_variant = Some(PathBuf::from(val()?)),
            "--variant" => variant_flags.name = Some(val()?),
            "--time-limit" => {
                let v = val()?;
                variant_flags.time_limit =
                    Some(v.parse().with_context(|| format!("--time-limit {v:?} is not a number of seconds"))?);
            }
            "--endless" => variant_flags.endless = true,
            "--players" => {
                let v = val()?;
                players_flag = Some(v.parse().with_context(|| format!("--players {v:?} is not a number"))?);
            }
            "--bots" => bots_flag = Some(val()?),
            "--bot-difficulty" => bot_difficulty_flag = Some(val()?),
            "--difficulty" => difficulty_flag = Some(val()?),
            "--follow-status" => follow_status = Some(PathBuf::from(val()?)),
            "--input-timeline" => {
                let path = PathBuf::from(val()?);
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?;
                let t = Timeline::from_toml(&text)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
                config.scripted_input = Some(t.playback());
            }
            "--bindings" => {
                let path = PathBuf::from(val()?);
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))?;
                config.bindings = Bindings::from_toml(&text)
                    .with_context(|| format!("parsing {}", path.display()))?;
            }
            "--icons" => {
                icons = Some(
                    val()?
                        .parse()
                        .map_err(|e: String| anyhow::anyhow!("--icons: {e}"))?,
                )
            }
            "-h" | "--help" => HELP.exit(),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ if disc.is_none() => disc = Some(PathBuf::from(a)),
            _ => return Err(HELP.unknown(&a)),
        }
        #[cfg(unix)]
        replay.keep(&args[first..args.len() - it.len()]);
    }
    #[cfg(unix)]
    if let (Ok(id), Ok(name)) = (
        std::env::var("H2_LAB_JOB_ID"),
        std::env::var("H2_LAB_JOB_NAME"),
    ) {
        config.title = cli_common::window_title(&id, &name, app::BuildInfo::baked().sha);
        config.status_in_title = false;
    }
    config.keep_open_on_guest_exit = !close_on_guest_exit(
        slices,
        std::env::var("H2_BOOT_STOP_AT_PRESENT").ok().as_deref(),
        std::env::var_os("H2_LAB_JOB_ID").is_some_and(|v| !v.is_empty()),
    );
    live.check()?;
    let env_set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    let editor = editor::check(editor::Asked {
        editor: editor_flag,
        window: window_flag,
        size: editor_size.is_some(),
        level: level_flag.as_deref().is_some_and(|l| !l.trim().is_empty()) || env_set("H2_LEVEL"),
        live: live.enabled || live.local || live.join.is_some(),
        film: film_out.is_some() || env_set("H2_FILM_OUT"),
        timeline: config.scripted_input.is_some(),
        forge: forge_flag,
        map_variant: map_variant.is_some(),
        hold: editor_hold,
        walkthrough: editor_walkthrough,
        mission: editor_mission.is_some(),
    })?;
    let await_view = editor_view.as_deref() == Some("-");
    let await_level = level_flag.as_deref() == Some("-");
    if await_level {
        ensure!(
            editor.is_some() && editor_hold && await_view,
            "--level - requires --editor --editor-hold --editor-view -"
        );
        ensure!(
            !window_flag && !forge_flag && !editor_walkthrough && editor_mission.is_none() && bots_flag.is_none()
                && !variant_flags.is_set() && game_variant.is_none(),
            "--level - is for the hidden Studio preview without Forge, walkthrough, a mission, bots or a variant"
        );
    }
    if let Some(view) = editor_view {
        ensure!(editor.is_some() && editor_hold, "--editor-view requires --editor --editor-hold");
        if !await_view {
            boot::agent_spawn_view::set_editor_view(&view)
                .map_err(anyhow::Error::msg).context("--editor-view")?;
        }
    }
    let editor_bots = editor::bots(
        editor.is_some(),
        bots_flag.as_deref(),
        bot_difficulty_flag.as_deref(),
    )?;
    if let Some(mode) = editor {
        // A tool holds this game: no window of its own unless asked, and
        // a focus change never pauses it.
        config.hidden = !mode.window;
        // Owned by the tool: never in the Dock or the app switcher, never
        // taking focus from it.
        config.tool_owned = true;
        // It ends when the editor that started it goes.
        #[cfg(unix)]
        if let Some(parent) = editor::Parent::from_env() {
            editor::watch_parent(parent);
        }
        // The level boots straight in, with no loading screen; --editor-hold
        // pauses it once loaded (docs/apps/studio/game-view.md, "Own mode").
        boot::level_boot::set_editor(mode.hold);
        config.pause_on_focus_loss = false;
        if let Some(size) = editor_size {
            // The picture is the size of the tool's view, not the default window.
            config.editor_pixels = Some(size);
            config.window_matches_monitor_aspect = false;
        }
    }
    let film_auto = if editor.is_some() {
        boot::theater::autorecord::Request::Skip("editor mode records no film")
    } else {
        film_auto_request(std::env::var_os("H2_LAB_JOB_ID").is_some_and(|v| !v.is_empty()))
    };
    if live.join.is_some()
        && (film_out.is_some() || std::env::var_os("H2_FILM_OUT").is_some_and(|p| !p.is_empty()))
    {
        bail!("Session links are unavailable while recording a film.");
    }
    let live_choice = live.play_choice(std::env::var("H2_LIVE_SERVER").ok().as_deref())?;
    // Our settings: flags (--fps, --set), then the environment, then
    // <data>/settings.toml, then each default. A bad value is reported and
    // the next source used.
    if let Some(id) = play_mix {
        let set = workspace::GameSet::read(boot::packages::baked().0, &data, &|_| true);
        let sources = workspace::card::sandboxes_of(&set.loaded()).map_err(anyhow::Error::msg)?;
        let installed: Vec<_> = sources.iter().map(|s| s.id.as_str()).collect();
        boot::sandbox::set_play_mix(&id, &installed).map_err(anyhow::Error::msg)?;
    }
    let (store, problems) = boot::setting_defs::load(&data, &flags);
    for p in problems {
        eprintln!("play: {p}");
    }
    let store = Arc::new(store);
    let resolution = store.handle::<settings::Resolution>(boot::setting_defs::RESOLUTION.key);
    config.native_fit = Some(app::NativeFit::new(move || {
        resolution.get() == settings::Resolution::Native
    }));
    // --fps, then H2_FPS (both checked above), then the Video screen's
    // saved rate, then 30. The row changes it during the run.
    let fps = &boot::setting_defs::FPS;
    let rate = store.get(fps.key).unwrap_or(fps.default);
    config.fps = app::fps::FpsTarget::parse(&fps.name(rate)).map_err(anyhow::Error::msg)?;
    let control = app::fps::FpsControl::new(config.fps);
    config.fps_control = Some(control.clone());
    store.on_change(fps.key, move |v| {
        match app::fps::FpsTarget::parse(&fps.name(*v)) {
            Ok(t) => control.set(t),
            Err(e) => eprintln!("play: frame rate: {e}"),
        }
    });
    // Steam Controllers over raw HID (docs/platform/input/steam-controller.md): with the
    // pads on, no scripted input, and not H2_STEAM_PAD=0. The pads and the
    // controller speaker share the thread.
    let steam = steam_pads(&config, &store);
    config.steam_pads = steam.clone();
    let disc = disc
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
        .ok_or_else(|| HELP.error("no disc: give DISC or set H2_DISC"))?;
    // The built-in content packages (clouds, VR grips, lighting recipes)
    // come from this binary's checkout, whatever the working directory.
    game::native_map::set_checkout(cli_common::repo_root());
    // --icons, then H2_ICONS, then auto: follow the device in use
    // (docs/platform/input/button-icons.md).
    let icons = boot::icons::IconOptions {
        choice: match icons {
            Some(c) => c,
            None => boot::icons::choice_from_env()?.unwrap_or_default(),
        },
        gamepads: config.gamepads,
    };
    let mut requested = level_choice(
        level_flag,
        difficulty_flag,
        std::env::var("H2_LEVEL").ok(),
        std::env::var("H2_DIFFICULTY").ok(),
    )?;
    // A starter template named as the level (`--level incursion`) is built
    // from the disc, served through H2_MAP_DIR and booted as its base's
    // level, with no time limit or score to win unless a variant is given.
    if lobby.is_some() {
        ensure!(
            requested.as_ref().is_some_and(|(name, _)| name.eq_ignore_ascii_case(crate::starter_serve::INCURSION))
                && editor.is_none() && editor_bots.is_none() && !env_set("H2_LAB_JOB_ID")
                && game_variant.is_none() && !variant_flags.is_set() && live.offline,
            "Incursion menu options require private --offline --level incursion play"
        );
    }
    // Capture only overrides supplied by the caller. A starter installs its
    // own map below, which must not disable the next trip from the lobby.
    #[cfg(unix)]
    let external_map = env_set("H2_MAP_DIR");
    let mut native_incursion = false;
    if let Some((name, _)) = &mut requested {
        // Lab --serve adds --endless. This is already Incursion's default,
        // so preserve the authored team variant and its private host.
        if name.trim().eq_ignore_ascii_case(crate::starter_serve::INCURSION)
            && game_variant.is_none() && variant_flags.name.is_none() && variant_flags.time_limit.is_none() {
            variant_flags.endless = false;
        }
        let want_variant = game_variant.is_none() && !variant_flags.is_set();
        let private = want_variant && editor_bots.is_none()
            && name.trim().eq_ignore_ascii_case(crate::starter_serve::INCURSION);
        native_incursion = private && editor.is_none();
        if let Some(p) = crate::starter_serve::prepare("play", name, &disc, &data, want_variant, native_incursion)? {
            if private {
                boot::editor_bots::request_incursion().map_err(anyhow::Error::msg)?;
            }
            *name = p.level;
            game_variant = game_variant.or(p.variant);
        }
    }
    // A targeted lab run can identify disc maps before importing anything.
    // Reuse the headers for final resolution, including store ambiguity checks.
    let work = editor::boot_work(editor.is_some());
    let lab_levels = if work.imports && env_set("H2_LAB_JOB_ID") && requested.is_some() {
        Some(boot::level_boot::launch_levels(&disc)?)
    } else {
        None
    };
    // Lab jobs run their own external Director unless a harness opts in.
    let lab_without_director = env_set("H2_LAB_JOB_ID") && !lab_director;
    ensure!(
        !lab_director || native_incursion,
        "--lab-director needs private h2 play --level incursion with no editor or variant"
    );
    ensure!(
        !direct.is_set() || native_incursion && !lab_without_director,
        "--seed and --incursion-force need private h2 play --level incursion with no editor or variant, and --lab-director in a lab job"
    );
    if let (Some(levels), Some((name, _))) = (&lab_levels, &requested)
        && boot::level_boot::names_disc_level(levels, name)
    {
        // Keep the Halo 2 store and map pack current. A stale sibling disc
        // must not convert an entire other game before a Halo 2 measurement.
        no_halo1 = true;
        no_halo3 = true;
    }
    // Keep the level and material pack on the same converter. Preparing
    // every sibling map can cost considerably more than the lab job.
    let lab_map = lab_levels.as_ref().and(requested.as_ref())
        .filter(|_| crate::import_cmd::start_enabled(no_import)
            && crate::h3_store_import::package::auto_enabled(no_halo3))
        .and_then(|(name, _)| lab_disc_map(name, &disc));
    if lab_map.is_some() {
        no_halo1 = true;
        no_halo3 = true;
    }
    // Imported levels still need their source prepared before resolution.
    if native_incursion {
        timeline::launch::timed("Incursion store", || {
            crate::import_cmd::incursion_at_start(&disc, &data, no_import)
        });
        store.force("firefight.enabled", settings::Value::Bool(false), "Incursion owns the squads")?;
        crate::starter_serve::native::prepare(&data, &data)?;
    } else if work.imports {
        timeline::launch::timed("package prepare", || crate::package_prepare::before_boot(&disc, &data, no_halo1, no_halo3, no_mappack, no_import));
        if let Some((iso, stem)) = lab_map {
            let source = crate::h3_store_import::package::Halo3 {
                game_disc: disc.clone(), data: data.clone(), force: false, iso: None, loose: None,
                defer: crate::h3_store_import::package::Defer::Nothing, told: Default::default(),
            };
            let report = source.run(&iso, &[stem], &mut |s| eprintln!("import: {s}"))?;
            for map in report.maps {
                if let Some(why) = map.failed {
                    anyhow::bail!("lab import of {} failed: {why}", map.stem);
                }
            }
        }
        // The built-in Firefight kits build on a worker while the game boots.
        crate::firefight_kits::start(&disc, &data);
    } else {
        eprintln!("import: none for the editor game; it uses the installed content");
    }
    // Only Studio's parked renderer has no selected level yet. Every named
    // launch still reports a bad name before the build and the window.
    let deferred = requested.as_ref().filter(|_| await_level).map(|(_, d)| *d);
    let mut level = match requested {
        Some(_) if await_level => None,
        Some((name, difficulty)) => Some(if editor.is_some() {
            editor::resolve_level(&disc, &data, &name, difficulty)?
        } else if let Some(levels) = &lab_levels {
            boot::level_boot::resolve_from(&disc, levels, Some(&data), &name, difficulty)?
        } else {
            boot::level_boot::resolve_in(&disc, Some(&data), &name, difficulty)?
        }),
        None => None,
    };
    if editor.is_some_and(|mode| mode.walkthrough) {
        let req = level.as_ref().context("--editor-walkthrough needs --level")?;
        editor::walkthrough_level(req.kind)?;
        boot::level_boot::set_editor_walkthrough()?;
    }
    if let Some(path) = &editor_mission {
        editor::start_mission(level.as_ref().context("--mission needs --level")?, path)?;
    }
    if variant_flags.is_set() {
        ensure!(game_variant.is_none(), "--game-variant is a whole variant file; --variant, --time-limit and --endless are not given with it");
        let req = level.as_mut().context("--variant, --time-limit and --endless need --level")?;
        variant_flags.apply(req)?;
    }
    if let Some(n) = players_flag {
        let req = level.as_ref().context("--players needs --level")?;
        // Retail's options check passes a campaign of one or two; three or
        // four load the map and never start ticking.
        ensure!(
            n <= 2 || req.kind != boot::level_boot::Kind::Campaign,
            "--players {n}: a campaign level seats at most 2 local players"
        );
        // Every level boot seats them; the extra ones read neutral pads
        // the agent API drives (docs/apps/app/level-boot.md, "Local players").
        boot::level_boot::set_local_players(n)?;
        config.neutral_pads = n as usize - 1;
    }
    if let Some(path) = game_variant {
        let req = level.as_mut().context("--game-variant needs --level")?;
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let text = match lobby {
            Some(choice) => choice.apply(&text)?,
            None => text,
        };
        req.set_variant(&text)?;
    }
    if editor.is_some_and(|mode| mode.forge) {
        let req = level.as_ref().context("--forge needs --level")?;
        editor::start_in_forge(req, map_variant.as_deref())?;
    }
    if let Some(l) = &level {
        eprintln!("play: starting {} {} ({})", l.name, l.game(), l.scenario);
    }
    if let Some(req) = editor_bots {
        editor::bots_level(level.as_ref().context("--bots needs --level")?)?;
        // The boot hosts the level as a loopback System Link lobby and
        // seats these as phantom peers (boot::editor_bots::host).
        boot::editor_bots::request(req).map_err(anyhow::Error::msg)?;
        eprintln!("play: {} {} bots join as phantom peers", req.count, req.difficulty.name());
    }
    let xbe = timeline::launch::timed("read the XBE", || boot::read_xbe(&disc))?;
    crate::lend_bumps(&xbe);
    let choice = match tier {
        Some(t) => t,
        None => boot::tier::Choice::from_env()?,
    };
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
    let tier_plan = timeline::launch::timed("module check", || boot::tier::prepare(&xbe, &disc, &out, choice, jobs, true))?;
    let lib = tier_plan.dylib.clone();
    // A start on the fast tier while clang builds runs slowly: say so on
    // screen, and say when the full-speed image is ready.
    let building_clang = tier_plan.background_clang.then(|| out.clone());
    // What the debug menu's Game > Game code page and `game.code` show.
    let game_code = Arc::new(boot::game_code::GameCode {
        tier: tier_plan.tier.name(),
        module: lib.clone(),
        stamp: boot::stamp_path(&lib),
        background_log: building_clang.as_deref().map(boot::tier::background_log),
        full_speed_module: boot::tier::clang_dylib(&out),
        restart: restart_in_place(),
    });
    let opts = boot::RunOpts {
        disc,
        data_root: data,
        max_slices: slices,
        transfers_per_slice: transfers,
        stopgaps: true,
        trace: None,
        d3d: true,
        bink: true,
        dsound: true,
        xapi: true,
        movies,
    };
    // Before the window: the session (and an embedded server) lives until
    // the game is over.
    // With no Live flag, offline (docs/live/live.md "Playing on Live").
    let session = start_session(&mut live, &opts.disc, live_choice)?;
    if let Some(link) = live.join.take() {
        live_hle::join_link::submit(link, live_hle::join_link::Source::CommandLine)
            .map_err(anyhow::Error::msg)?;
    }
    // Signed in: the account's saves are merged into U: now, before the
    // game reads them, and pushed as the game writes
    // (docs/live/cloud-saves/live-cloud-saves.md).
    let cloud = session
        .as_ref()
        .and_then(|s| crate::play_cloud::start(s, &opts.data_root, &store));
    let on_vfs = cloud.as_ref().map(crate::play_cloud::Cloud::on_vfs);
    let live_config = session
        .as_ref()
        .map(|s| s.config.clone())
        .unwrap_or_default();
    let status = config.log_status;
    let timeline = config.scripted_input.clone();
    let closer = app::Closer::new();
    config.closer = Some(closer.clone());
    let interrupted = watch_signals(closer.clone());
    // Windows has no signal to send itself, so it ends with its editor from
    // here, where there is a window to close (elsewhere: with `--editor`, above).
    #[cfg(windows)]
    if config.tool_owned {
        let (interrupted, closer) = (Arc::clone(&interrupted), closer.clone());
        editor::watch_parent(move || {
            on_signal(&interrupted, &closer);
        });
    }
    crate::boot_cmd::start_memory_watch(&opts.data_root);
    // The console and frame timing, kept in <data>/logs/play for the next
    // look (docs/apps/cli/play-session.md).
    let mut play_session = crate::play_session::start(&opts.data_root, app::BuildInfo::baked().sha);
    // Under `h2 follow`, a restart exits for the follower to start the
    // next build; on its own, `h2 play` starts itself again.
    let followed = follow_status.is_some();
    // After the signal mask is set, so the reader thread inherits it.
    #[cfg(unix)]
    if let Some(path) = follow_status {
        config.banner = Some(follow_banner(path));
    }
    #[cfg(not(unix))]
    let _ = follow_status;
    let watermark = watermark_on(no_watermark, std::env::var("H2_WATERMARK").ok().as_deref());
    if watermark {
        config.watermark = Some(
            play_watermark()
            .with_full(watermark_full(std::env::var("H2_WATERMARK").ok().as_deref())),
        );
    }
    if config.banner.is_none() && building_clang.is_some() {
        config.banner = Some(tier_banner(Arc::clone(&game_code)));
    }
    // Levels left for after boot say so in the corner, and say which one
    // a load waits for (docs/games/h3/import.md, "After boot").
    if config.banner.is_none() && boot::level_imports::imports().levels().iter().any(|l| l.state.pending()) {
        config.banner = Some(imports_banner());
    }
    if let Some(c) = frame_stats {
        timeline::phase::start(c).context("starting frame stats")?;
        // The follow banner wins the corner; the stats still log.
        if config.banner.is_none() {
            config.banner = Some(stats_banner());
        }
    } else if watermark {
        // The watermark's numbers: a short window, no log and no report.
        timeline::phase::start(timeline::phase::Config::live(WATERMARK_WINDOW_NS))
            .context("starting frame stats")?;
    }
    // Our debug menu (docs/extensions/debug-menu/debug-menu.md): touchpad click + Options,
    // or the backquote key. On unless H2_DEBUG_MENU=0.
    let debug_menu = debug_menu_on(std::env::var("H2_DEBUG_MENU").ok().as_deref())
        .then(debug_menu::Shared::default);
    config.debug_menu = debug_menu.clone();
    // host.screenshot's default directory.
    config.screenshots = Some(opts.data_root.join("screenshots"));
    let perf_overlay = config.watermark.as_ref().map(app::Watermark::switch);
    let cheat_line = config.watermark.as_ref().map(app::Watermark::cheats_handle);
    let readout = config.watermark.as_ref().map(|w| {
        let (full, lines) = w.readout_handles();
        boot::debug_readout::Link { full, lines, settings: w.settings_handle() }
    });
    let editor_link = EditorLink::default();
    config.editor_link = Some(Arc::new(EditorPlateSource(editor_link.clone())));
    if boot::forge_glue::requested().map_err(anyhow::Error::msg)? {
        config.forge = Some(forge::overlay());
    }
    let theater = open_library.map(|open| (boot::theater_ui::Theater::default(), open));
    if let Some((controller, _)) = &theater {
        if let Some(session) = &session {
            controller.configure_sync(&opts.data_root, &session.server_id, session.account.as_ref().map(|a| a.xuid));
        }
        let (overlay, _) = theater::overlay(
            controller.clone(),
            opts.data_root.join("films/screenshots"),
            Some(opts.disc.as_path()),
        );
        config.theater = Some(overlay);
    }
    // The launch rebuild's import children run with this binary and this
    // start's paths and tier (agent_proto::rebake::BakeEnv).
    let rebake_tier = match tier_plan.tier {
        boot::tier::Tier::Clang => Some("clang"),
        boot::tier::Tier::Fast => Some("fast"),
        _ => None,
    };
    if let Some(env) = agent_proto::rebake::BakeEnv::of_this_process(opts.disc.clone(), opts.data_root.clone(), out.clone(), rebake_tier) {
        agent_proto::rebake::set_env(env);
    }
    // The player's launch imports a converted level's own lightmaps in the
    // background (game_render::auto_rebake); h2 serve and h2 run don't.
    if !native_incursion {
        agent_proto::rebake::offer_rebuild();
        // The converted levels whose own lightmaps the rebuild imports again
        // (gpu-lightmaps.md, "Rebuild at launch"): each game's side of its seam.
        h3_convert::rebuild::register();
    }
    #[cfg(unix)]
    let menu_launch = if let Some(reason) = incursion_menu::blocked(editor.is_some(), env_set("H2_LAB_JOB_ID"), external_map) {
        boot::incursion_menu::unavailable(reason);
        None
    } else {
        let banner = config.banner.get_or_insert_with(app::Banner::new).clone();
        Some(replay.install(closer.clone(), banner, opts.disc.clone(), opts.data_root.clone()))
    };
    // The Director runs in this game (boot::incursion_director). Lab games
    // have their own external Director and lifetime unless --lab-director.
    let in_game_director = if native_incursion && !lab_without_director {
        let banner = config.banner.get_or_insert_with(app::Banner::new).clone();
        Some(incursion::Director::start(&opts.data_root, &opts.disc, banner, lobby.map(|c| c.options), &direct)?)
    } else {
        None
    };
    let game_returned = in_game_director.as_ref().map(incursion::Director::on_game_return);
    #[cfg(unix)]
    let active_menu = menu_launch.clone();
    let ran = app::run(config, move |host| {
        let mut host = hosted(
            host,
            audio,
            status,
            timeline,
            Arc::clone(&interrupted),
            icons,
            store,
            steam,
        );
        // With no --film or H2_FILM_OUT, the session records into the film
        // library (docs/live/film/film-format.md, "Recording every game").
        host.film_auto = film_auto;
        host.film_out = film_out;
        host.level = level;
        if let Some(difficulty) = deferred {
            let disc = opts.disc.clone();
            let data = opts.data_root.clone();
            host.before_map = Some(Box::new(move || {
                // Stdin's shared buffer keeps any camera bytes already sent
                // behind the level line. The game can load until first draw.
                let name = editor::opening_level(std::io::stdin().lock())?;
                let level = editor::resolve_level(&disc, &data, &name, difficulty)
                    .map_err(|e| format!("{e:#}"))?;
                eprintln!("play: starting {} {} ({})", level.name, level.game(), level.scenario);
                boot::agent_spawn_view::defer_editor_view(
                    || editor::opening_view(std::io::stdin().lock()),
                    move |error| {
                        eprintln!("play: Studio opening view: {error}");
                        closer.close();
                    },
                )?;
                Ok(Some(level))
            }));
        } else if await_view {
            host.before_map = Some(Box::new(|| {
                if let Some(view) = editor::opening_view(std::io::stdin().lock())? {
                    boot::agent_spawn_view::set_editor_view(&view)?;
                }
                Ok(None)
            }));
        }
        host.level_local_profile = editor.is_none();
        host.on_vfs = on_vfs;
        // The menu sees every pad first, and hides them from the game while
        // it is open.
        if let Some(input) = host.input.as_mut() {
            if let Some(menu) = &debug_menu {
                input.set_gate(Box::new(menu.gate()));
            }
            // Editor mode: Start goes to the tool, so the in-game pause menu
            // never opens (docs/apps/studio/game-view.md).
            // The controller Studio's camera flies with is not the game's.
            if editor.is_some() {
                input.add_gate(Box::new(self::editor::EditorFlies::default()));
                input.add_gate(Box::new(self::editor::NoStart));
            }
        }
        host.theater = theater.map(|(controller, open)| boot::theater_api::LibraryHost::new(controller, open));
        host.debug_menu = debug_menu;
        // Default to the agent socket where editors and the lab find games
        // (docs/extensions/agent/agent-api.md, "Finding a game").
        host.discoverable_agent = true;
        host.embedded_live = live.local;
        host.perf_overlay = perf_overlay;
        host.cheat_line = cheat_line;
        host.readout = readout;
        host.game_code = Some(game_code);
        host.editor_link = Some(editor_link);
        boot::debug_views::register(&mut host);
        boot::forge_glue::markers_world::register(&mut host);
        boot::forge_glue::nav_world::register(&mut host);
        boot::superbounce_mode::register(&mut host);
        let r = boot::run_hosted_with_live(&xbe, &lib, &opts, host, &live_config);
        if let (Ok(report), Some(notify)) = (&r, game_returned) {
            notify(&report.outcome);
        }
        #[cfg(unix)]
        if let (Ok(report), Some(menu)) = (&r, active_menu) {
            menu.game_returned(&report.outcome);
        }
        // As `h2 run` does: the kernel's storage may outlive the run (or never
        // drop), so store its pending write metadata at a normal exit, whether
        // the run ended well or not. See docs/runtime/vfs/storage.md "Write metadata".
        vfs::flush_pending_metadata();
        let r = r?;
        for l in &r.kernel_log {
            println!("DbgPrint: {}", l.trim_end());
        }
        println!(
            "outcome: {}",
            r.outcome.chars().take(400).collect::<String>()
        );
        println!("stop: {}", r.stop);
        println!("last eip: {:#010x}", r.eip);
        Ok(())
    });
    // Keep the play log open through the Director's final diagnostics.
    let director = in_game_director.map(incursion::Director::finish).transpose();
    #[cfg(unix)]
    let director = {
        let session = menu_launch.as_ref().map(incursion_menu::Menu::finish).transpose();
        director.and(session)
    };
    // The console back as it was (a restart below must not inherit the
    // session's pipes), and the last summary written.
    if let Some(session) = play_session.take() {
        session.finish();
    }
    if let Err(error) = director {
        return match ran {
            Err(game) => Err(game.context(format!("Incursion Director also failed: {error:#}"))),
            Ok(_) => Err(error),
        };
    }
    let report = ran?;
    println!(
        "play: guest {:?}; frames published {}, shown {}, dropped {}; pacing {} sleeps, {} rebases",
        report.guest,
        report.frames.published,
        report.frames.shown,
        report.frames.dropped,
        report.pacing.sleeps,
        report.pacing.rebases
    );
    println!("{}", report.window.line());
    // The last saves go up while an embedded server still runs.
    drop(cloud);
    drop(session);
    #[cfg(unix)]
    if let Some(restart) = menu_launch.as_ref().and_then(|menu| menu.network.get()) {
        println!("play: starting private Incursion");
        return restart().map_err(anyhow::Error::msg);
    }
    #[cfg(unix)]
    if report.restart_requested {
        if followed {
            println!("play: restarting into the update");
            std::process::exit(crate::follow::RESTART_EXIT);
        }
        // F5 on the window's "the game stopped" notice.
        if let Some(restart) = restart_in_place() {
            println!("play: starting the game again");
            restart().map_err(anyhow::Error::msg)?;
        }
    }
    #[cfg(not(unix))]
    let _ = followed;
    Ok(())
}

fn lab_disc_map(name: &str, disc: &std::path::Path) -> Option<(std::path::PathBuf, String)> {
    let stem = lab_map_stem(name)?;
    let iso = crate::h3_store_import::package::discover(disc)?;
    let map = crate::h3_store_import::disc_maps(&iso).ok()?.into_iter().find(|m| m.eq_ignore_ascii_case(stem))?;
    Some((iso, map))
}

fn lab_map_stem(name: &str) -> Option<&str> {
    let (game, stem) = name.trim().trim_end_matches(".map").split_once(['/', '\\'])?;
    (game.eq_ignore_ascii_case("halo3") && !stem.is_empty() && !stem.contains(['/', '\\'])).then_some(stem)
}

/// The level to start and its difficulty: `--level`/`--difficulty`, else
/// `H2_LEVEL`/`H2_DIFFICULTY` (each flag wins over its variable; empty
/// variables count as unset). `None` boots to the main menu as before. A
/// difficulty with no level is refused rather than ignored.
fn level_choice(
    level: Option<String>,
    difficulty: Option<String>,
    env_level: Option<String>,
    env_difficulty: Option<String>,
) -> Result<Option<(String, boot::level_boot::Difficulty)>> {
    let set = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
    let from_flag = difficulty.is_some();
    let difficulty = set(difficulty).or(set(env_difficulty));
    let Some(level) = set(level).or(set(env_level)) else {
        if from_flag {
            bail!("--difficulty needs --level (or H2_LEVEL)");
        }
        return Ok(None);
    };
    let difficulty = difficulty
        .as_deref()
        .map(boot::level_boot::Difficulty::parse)
        .transpose()?
        .unwrap_or_default();
    Ok(Some((level.trim().to_string(), difficulty)))
}

/// The Live session to play in, if any: none without a Live flag
/// (nothing is contacted), else the one the flags and `$H2_LIVE_SERVER`
/// name ([`crate::play_live::choose`]). Asked for and not signed in to is
/// an error.
fn start_session(
    live: &mut crate::play_live::LiveOpts,
    disc: &std::path::Path,
    choice: crate::play_live::Choice,
) -> Result<Option<crate::play_live::Session>> {
    use crate::play_live::Choice;
    match choice {
        Choice::Offline { why } => {
            if let Some(why) = why {
                eprintln!("{why}");
            }
            Ok(None)
        }
        Choice::Local => {
            let session = start_live(live, disc)?;
            live.check_join_server(&session.server)?;
            Ok(Some(session))
        }
        Choice::Server { url, from } => {
            let note = match from {
                "--live" => " (the default service; --live-server URL names another)",
                "H2_LIVE_SERVER" => " (H2_LIVE_SERVER)",
                _ => "",
            };
            logging::debug!(target: "live", "signing in to {url}{note}");
            live.server = Some(url.clone());
            start_live(live, disc).map(Some).with_context(|| {
                format!("signing in to {url}; without a Live flag h2 play plays offline")
            })
        }
    }
}

/// Starts the session `live` names: the embedded server (`--live-local`)
/// or another, and the account, with a line saying where the web app is.
fn start_live(
    live: &crate::play_live::LiveOpts,
    disc: &std::path::Path,
) -> Result<crate::play_live::Session> {
    let db = std::env::var("H2_LIVE_DB")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| live_server::DEFAULT_DB.into());
    let places = crate::play_live::Places::under(&crate::live_cmd::live_dir()?);
    // Build the web app first if it is missing or older than its sources
    // (H2_LIVE_WEB points at a build of your own and skips this). Only the
    // embedded server serves it.
    if live.local && std::env::var_os("H2_LIVE_WEB").is_none() {
        let src = crate::web_build::source_dir();
        if src.join("package.json").is_file() {
            let bun = crate::web_build::find_bun();
            let tree = crate::web_build::clean_tree(&src);
            match crate::web_build::ensure(
                &src,
                bun.as_deref(),
                tree.as_deref(),
                &mut |what, cmd| {
                    eprintln!("live: building the web app: {what}");
                    crate::web_build::run_inherit(what, cmd)
                },
            ) {
                Ok(_) => {}
                Err(e) => eprintln!("live: no web app: {e}"),
            }
        }
    }
    let web = live_server::web_dir();
    let has_web = web.is_some();
    // Art for the embedded server, from this disc (extracted once).
    let game_art = live
        .local
        .then(|| {
            crate::play_live::game_art(disc, &crate::live_cmd::game_art_dir(&places.server_data))
        })
        .flatten();
    let site = live_server::http::Site { web, game_art };
    let session = crate::play_live::start(live, &db, &places, site, &crate::play_live::os_user())?;
    // A waiting account is one line: who, where, and where the code is.
    let playing = match (&session.account, &session.waiting) {
        (Some(a), _) => format!("playing as {} ({}) on {}", a.gamertag, a.xuid, session.server),
        (None, Some(tag)) => {
            format!(
                "{tag} on {} needs a code from {}/dash (the game asks when you sign in)",
                session.server_id, session.server
            )
        }
        (None, None) => format!("no account yet, on {}", session.server),
    };
    eprintln!(
        "live: {playing}{}{}",
        session
            .store()
            .map_or(String::new(), |s| format!(" (embedded, {s} store)")),
        session
            .public_url()
            .map_or(String::new(), |u| format!(", public at {u}"))
    );
    match (session.store(), has_web) {
        (Some(_), true) => {
            eprintln!("live: web app at {}/", session.server);
            if let (Some(link), Some(a)) = (&session.signin, &session.account) {
                eprintln!(
                    "live: sign this browser in as {} (one use, this machine only): {link}",
                    a.gamertag
                );
            }
        }
        (Some(_), false) => eprintln!("live: no web app; build it with `cd web && bun run build`"),
        (None, _) => {}
    }
    for line in &session.tunnel_notices {
        eprintln!("live: {line}");
    }
    Ok(session)
}

/// The watermark's rolling window when `--frame-stats` is off: short, so
/// the numbers follow what is on screen.
const WATERMARK_WINDOW_NS: u64 = 2_000_000_000;

/// `H2_WATERMARK=full` adds the player, level, world and render-picture
/// lines to the watermark (docs/apps/app/app.md, "Watermark").
fn watermark_full(env: Option<&str>) -> bool {
    env.is_some_and(|v| v.trim().eq_ignore_ascii_case("full"))
}

/// The watermark is on unless `--no-watermark` or `H2_WATERMARK=0`.
fn watermark_on(no_flag: bool, env: Option<&str>) -> bool {
    !no_flag && env != Some("0")
}

/// Whether the window closes when the guest thread returns, so the process
/// exits by itself: a run with a planned end (`--slices`, or
/// `H2_BOOT_STOP_AT_PRESENT` as boot reads it) and every lab job (nobody
/// is watching its window; the lab waits for the process). Other runs keep
/// the window up with the last frame and the outcome in the title.
fn close_on_guest_exit(slices: u64, stop_at_present: Option<&str>, lab_job: bool) -> bool {
    lab_job || slices != u64::MAX || stop_at_present.is_some_and(|v| v.parse::<u64>().is_ok())
}

/// The debug menu is on unless `H2_DEBUG_MENU=0`.
fn debug_menu_on(env: Option<&str>) -> bool {
    env.is_none_or(|v| v.trim() != "0")
}

/// `h2 play`'s watermark: the renderer, and the map the game has loaded
/// (the file-open record until the first game starts).
fn play_watermark() -> app::Watermark {
    app::Watermark::new()
        .with_note("native renderer")
        .with_map(kernel::level::last_map)
}

/// A banner showing the frame stats' rolling window, refreshed once a
/// second (`--frame-stats`).
fn stats_banner() -> app::Banner {
    let banner = app::Banner::new();
    let b = banner.clone();
    std::thread::Builder::new()
        .name("frame-stats".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if !timeline::phase::enabled() {
                    b.set(None);
                    return;
                }
                b.set(stats_notice(timeline::phase::window_summary()));
            }
        })
        .expect("spawning the frame-stats reader");
    banner
}

fn stats_notice(s: Option<timeline::phase::Summary>) -> Option<app::Notice> {
    s.map(|s| app::Notice {
        kind: app::NoticeKind::Info,
        text: s.short_line(),
    })
}

/// The window's banner, kept in step with the `--follow` supervisor's
/// status file (polled twice a second).
#[cfg(unix)]
fn follow_banner(path: PathBuf) -> app::Banner {
    let banner = app::Banner::new();
    let b = banner.clone();
    std::thread::Builder::new()
        .name("follow-status".into())
        .spawn(move || {
            loop {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                b.set(crate::follow::parse_status(&text));
                std::thread::sleep(Duration::from_millis(500));
            }
        })
        .expect("spawning the status reader");
    banner
}

fn mark_frame() -> app::overlay::marks::FrameMarks {
    use app::overlay::marks::{FrameMarks, ImageSamples, MarkCameraSource, ProjectedMarks};
    use gfx::present_camera::{Present, ViewShift};

    let project = |image: Arc<gfx::present_camera::Image>,
                   reference,
                   shifts: &[ViewShift],
                   source: MarkCameraSource| {
        let Ok(samples) = image.payload.clone().downcast::<ImageSamples>() else {
            return Ok(None);
        };
        if !samples.has_visible_sample(&Instant::now) {
            return Ok(None);
        }
        let Some(cameras) = mark_cameras(&image.views, reference, shifts) else {
            let editor_visible = samples
                .editor
                .as_ref()
                .is_some_and(|editor| editor.validity(&Instant::now).is_some());
            return if editor_visible { Err(()) } else { Ok(None) };
        };
        Ok(Some(Arc::new(ProjectedMarks {
            cameras,
            samples,
            source,
        })))
    };

    match gfx::present_camera::current() {
        Some(Present::Guest { image: Some(image), reference }) => {
            match project(image, reference, &[], MarkCameraSource::Tick) {
                Ok(sample) => FrameMarks::Guest(sample),
                Err(()) => FrameMarks::GuestWithoutWorldView,
            }
        }
        Some(Present::Guest { image: None, .. }) => FrameMarks::Guest(None),
        Some(Present::Synthetic {
            source,
            shifts,
            fraction,
            reference,
            ..
        }) => FrameMarks::Synthetic(source.and_then(|image| {
            let camera = MarkCameraSource::Made {
                fraction,
                shifted: shifts.iter().any(|s| !s.is_identity()),
            };
            project(image, reference, &shifts, camera).ok().flatten()
        })),
        None => FrameMarks::Raw,
    }
}

/// Each view's mark camera, moved by its shift where a made frame drew it
/// with another camera than the image's own (`gfx::present_camera`).
fn mark_cameras(
    views: &[Option<gfx::present_camera::View>; 4],
    reference: bool,
    shifts: &[gfx::present_camera::ViewShift],
) -> Option<app::overlay::marks::MarkCameras> {
    let count = views.iter().flatten().count();
    let cameras = views.map(|slot| {
        let view = slot?;
        let mut camera = mark_camera(view, reference)?;
        if let Some(shift) =
            gfx::present_camera::ViewShift::find(shifts, camera.viewport, count)
        {
            camera.view_projection = shift.apply(camera.view_projection);
        }
        Some(camera)
    });
    cameras.iter().any(Option::is_some).then_some(cameras)
}

fn mark_camera(
    view: gfx::present_camera::View,
    reference: bool,
) -> Option<app::overlay::marks::MarkCamera> {
    let (width, height) = boot::setting_defs::GUEST_FRAME;
    let [top, left, bottom, right] = view.camera.viewport.map(f32::from);
    if !view.camera.is_usable()
        || top < 0.0
        || left < 0.0
        || bottom > height as f32
        || right > width as f32
    {
        return None;
    }
    let horizontal_factor = if reference { 1.0 } else { view.horizontal_factor };
    let mut view_projection = view.camera.view_projection();
    for column in &mut view_projection {
        column[0] *= horizontal_factor;
    }
    Some(app::overlay::marks::MarkCamera {
        view_projection,
        viewport: [
            top / height as f32,
            left / width as f32,
            bottom / height as f32,
            right / width as f32,
        ],
    })
}

#[derive(Debug)]
struct EditorPlateSource(EditorLink);

impl app::EditorPlateSource for EditorPlateSource {
    fn current(&self, now: Instant) -> Option<(app::EditorPlate, Instant)> {
        let badge = self.0.current(now)?;
        let (title, tone) = match badge.mode {
            Mode::View => ("Editor · viewing", app::NoticeKind::Info),
            Mode::Edit => ("Editor · editing live", app::NoticeKind::Ready),
            Mode::Blocked => ("Editor · edits blocked", app::NoticeKind::Error),
        };
        let plate = app::EditorPlate {
            title,
            text: badge.text.clone(),
            tone,
        };
        Some((plate, badge.expires))
    }

    fn set_waker(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.0.set_waker(wake);
    }

    fn take_focus_request(&self) -> bool {
        self.0.take_focus_request()
    }

    fn set_mark_frame_status(&self, status: app::overlay::marks::MarkFrameStatus) {
        use app::overlay::marks::MarkFrameStatus as Status;
        let availability = match status {
            Status::Waiting => MarkAvailability::Waiting,
            Status::Ready(generation) => return self.0.set_drawn_mark_generation(generation),
            Status::NoWorldView => MarkAvailability::NoWorldView,
            Status::Raw => MarkAvailability::RawFrame,
            Status::Loading => MarkAvailability::Loading,
            Status::Synthetic => MarkAvailability::Synthetic,
        };
        self.0.set_mark_frame_status(availability);
    }
}

/// The corner notice while imported levels convert after boot
/// (`boot::level_imports::notice_text`), read every two seconds; cleared
/// when none is left.
fn imports_banner() -> app::Banner {
    use boot::level_imports::{imports, notice_text};
    let banner = app::Banner::new();
    let b = banner.clone();
    let notice = || notice_text(&imports().levels()).map(|text| app::Notice { kind: app::NoticeKind::Info, text });
    b.set(notice());
    let spawned = std::thread::Builder::new().name("imports-status".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        let n = notice();
        let done = n.is_none();
        b.set(n);
        if done {
            return;
        }
    });
    if let Err(e) = spawned {
        eprintln!("import: the corner notice for the levels converting after boot did not start ({e})");
    }
    banner
}

/// The window's banner while clang builds the full-speed image in the
/// background (`boot::tier::background_build`): this start runs on the
/// slower fast tier until the next one. The text is
/// `boot::game_code::banner_text`, the state the debug menu's Game code
/// page shows.
fn tier_banner(code: Arc<boot::game_code::GameCode>) -> app::Banner {
    use boot::game_code::{BuildState, banner_text};
    let banner = app::Banner::new();
    let b = banner.clone();
    let notice = |state: BuildState, elapsed: Duration| {
        banner_text(state, elapsed).map(|text| app::Notice {
            kind: if state == BuildState::Failed { app::NoticeKind::Error } else { app::NoticeKind::Info },
            text,
        })
    };
    b.set(notice(BuildState::Building, Duration::ZERO));
    std::thread::Builder::new()
        .name("tier-status".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let (state, elapsed, _) = code.build();
                b.set(notice(state, elapsed.unwrap_or_default()));
                if state != BuildState::Building {
                    return;
                }
            }
        })
        .expect("spawning the tier status reader");
    banner
}

/// Starts `h2 play` again in this process (the same executable and
/// arguments), so the new start picks clang's module when it is current.
/// Files Rust opens close on exec; the window and the GPU go with the old
/// image.
#[cfg(unix)]
fn restart_in_place() -> Option<boot::game_code::Restart> {
    restart_in_place_with(std::env::args_os().skip(1).collect(), false)
}

/// [`restart_in_place`] with `args` in place of this start's.
#[cfg(unix)]
fn restart_in_place_with(args: Vec<std::ffi::OsString>, private_incursion: bool) -> Option<boot::game_code::Restart> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().ok()?;
    Some(Arc::new(move || {
        let mut c = std::process::Command::new(&exe);
        c.args(&args);
        if private_incursion {
            // Only play-owned starter maps reach this handoff. The new
            // process prepares its own map without changing the parent.
            c.env_remove("H2_MAP_DIR");
        }
        // SAFETY: only async-signal-safe libc calls on a local set. The
        // signal mask survives exec, and `watch_signals` blocked SIGINT and
        // SIGTERM; the new start must begin with them unblocked.
        unsafe {
            c.pre_exec(|| {
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, libc::SIGINT);
                libc::sigaddset(&mut set, libc::SIGTERM);
                libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
                Ok(())
            });
        }
        // The agent socket is named for this pid, which exec keeps: free
        // the path so the new start can listen on it again.
        for sock in [boot::agent_glue::socket_from_env(), Some(agent_proto::discover::process_socket())]
            .into_iter()
            .flatten()
        {
            let _ = std::fs::remove_file(sock);
        }
        let err = c.exec();
        Err(format!("exec {}: {err}", exe.display()))
    }))
}

#[cfg(not(unix))]
fn restart_in_place() -> Option<boot::game_code::Restart> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_qualified_single_map_lab_starts_select_an_import() {
        assert_eq!(super::lab_map_stem("halo3/riverworld"), Some("riverworld"));
        assert_eq!(super::lab_map_stem("halo3\\guardian.map"), Some("guardian"));
        for name in ["riverworld", "halo2/lockout", "halo3/", "halo3/a/b"] {
            assert_eq!(super::lab_map_stem(name), None);
        }
    }

    #[test]
    fn variant_flags_become_limits() {
        use super::VariantFlags;
        let f = |name: Option<&str>, time_limit, endless| VariantFlags {
            name: name.map(String::from),
            time_limit,
            endless,
        };
        assert!(!f(None, None, false).is_set());
        assert!(f(None, None, true).is_set());
        assert_eq!(f(None, None, true).limits(), (Some(0), Some(0)));
        assert_eq!(f(Some("ctf"), Some(600), false).limits(), (Some(600), None));
        assert_eq!(f(None, Some(600), true).limits(), (Some(600), Some(0)));
        assert_eq!(f(Some("slayer"), None, false).limits(), (None, None));
    }

    use super::*;

    #[test]
    fn no_gamepads_skips_pad_speaker_and_hid_even_with_audio_on() {
        use boot::setting_defs::{PAD_MUTE, PAD_SPEAKER};

        let store = Arc::new(settings::Store::defaults(&[&PAD_SPEAKER, &PAD_MUTE]));
        let (speaker, hid, setting) = pad_speaker(true, false, &store, None);
        assert!(speaker.is_none());
        assert!(hid.is_none());
        assert!(setting.locked());
        assert!(!setting.enabled());
        assert!(store.state(PAD_MUTE.key).unwrap().locked);
        assert_eq!(store.get(PAD_MUTE.key), Some(settings::Value::Bool(false)));
    }

    #[test]
    fn help_documents_every_flag() {
        // The Live flags are read by `LiveOpts::take` (play_live.rs);
        // --prepare-only and --kit-data by `starter_serve::native`, before
        // this parser. --follow-status is passed by `--follow` and
        // --incursion-lobby by a Split Screen Incursion's restart
        // (`incursion_menu::Replay::args`), not typed.
        cli_help::assert_help_documented!(
            super::HELP,
            &[
                "--live", "--join", "--live-local", "--offline", "--no-live", "--live-server",
                "--live-listen", "--live-tunnel", "--tunnel", "--live-tunnel-name", "--tunnel-name",
                "--live-tunnel-url", "--hostname", "--no-tunnel-setup", "--invite",
                "--signin-terminal", "--gamertag", "--follow-status", "--prepare-only",
                "--kit-data", "--incursion-lobby",
            ]
        );
    }

    #[test]
    fn help_snapshot() {
        cli_help::assert_snapshot(env!("CARGO_MANIFEST_DIR"), "tests/help/play.txt", &super::HELP.render());
    }

    #[test]
    fn a_play_session_records_by_default_launch_join_included_but_not_a_lab_job() {
        use boot::theater::autorecord::Request;
        assert_eq!(film_auto_request(false), Request::On);
        assert!(matches!(film_auto_request(true), Request::Skip(why) if why.contains("lab")));
    }

    #[test]
    fn editor_marks_reject_world_cameras_outside_the_guest_image() {
        let mut view = test_mark_view();
        view.camera.viewport[1] = -1;
        assert!(view.camera.is_usable());
        assert!(mark_cameras(&[Some(view), None, None, None], false, &[]).is_none());
        assert!(
            mark_cameras(&[Some(view), Some(test_mark_view()), None, None], false, &[]).is_some()
        );
    }

    #[test]
    fn made_frames_move_the_mark_camera_by_their_shift() {
        use gfx::present_camera::ViewShift;
        let view = test_mark_view();
        let plain = mark_cameras(&[Some(view), None, None, None], false, &[]).unwrap()[0].unwrap();
        // The frame drew the view one unit further along +y.
        let mut world = [[0.0; 4]; 4];
        for (i, row) in world.iter_mut().enumerate() {
            row[i] = 1.0;
        }
        world[1][3] = 1.0;
        let shift = ViewShift {
            viewport: [0.0, 0.0, 1.0, 1.0],
            world,
        };
        let moved =
            mark_cameras(&[Some(view), None, None, None], false, &[shift]).unwrap()[0].unwrap();
        assert_eq!(moved.view_projection, shift.apply(plain.view_projection));
        assert_ne!(moved.view_projection, plain.view_projection);
        assert_eq!(moved.viewport, plain.viewport);
    }

    fn test_mark_view() -> gfx::present_camera::View {
        gfx::present_camera::View {
            camera: gfx::present_camera::Camera {
                position: [0.0; 3],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                fov: 1.0,
                projection_xy: None,
                viewport: [0, 0, 100, 100],
                near: 1.0,
                far: 20.0,
            },
            horizontal_factor: 1.0,
        }
    }

    #[test]
    fn editor_plate_shows_the_mode_and_optional_text() {
        use agent_proto::editor::LinkParams;
        use app::EditorPlateSource as _;

        let source = EditorPlateSource(EditorLink::default());
        let now = Instant::now();
        assert!(source.current(now).is_none());
        for (mode, title, tone) in [
            (Mode::View, "Editor · viewing", app::NoticeKind::Info),
            (Mode::Edit, "Editor · editing live", app::NoticeKind::Ready),
            (Mode::Blocked, "Editor · edits blocked", app::NoticeKind::Error),
        ] {
            source
                .0
                .set(
                    LinkParams {
                        editor: Some("sample".into()),
                        mode: Some(mode),
                        text: Some("Aim select".into()),
                        ttl_ms: Some(500),
                        ..Default::default()
                    },
                    now,
                )
                .unwrap();
            let (plate, expires) = source.current(now).unwrap();
            assert_eq!(plate.lines().collect::<Vec<_>>(), [title, "Aim select"]);
            assert_eq!(plate.tone, tone);
            assert_eq!(expires, now + Duration::from_millis(500));
        }
        source
            .0
            .set(
                LinkParams {
                    editor: Some("sample".into()),
                    mode: Some(Mode::View),
                    ..Default::default()
                },
                now,
            )
            .unwrap();
        let (plate, _) = source.current(now).unwrap();
        assert_eq!(plate.lines().collect::<Vec<_>>(), ["Editor · viewing"]);
    }

    /// `h2 play`, `h2 run` and the editor's variant store share one default
    /// data root; the variants crate checks its side against the same path.
    #[test]
    fn the_default_data_root_is_shared() {
        assert_eq!(
            variants_save_root(),
            content::store::default_data_root().join("disk/Partition1/UDATA/4D530064")
        );
    }

    /// The variant store's root as the guest sees it: `U:` under the data
    /// root, which the VFS maps to `disk/Partition1/UDATA/<title>`.
    fn variants_save_root() -> std::path::PathBuf {
        vfs::Config::new(content::store::default_data_root(), 0x4D53_0064)
            .title_data_dir()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("UDATA")
            .join("4D530064")
    }

    fn some(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn level_flags_win_over_the_variables() {
        use boot::level_boot::Difficulty;
        assert_eq!(
            level_choice(None, None, None, None).unwrap(),
            None,
            "the main menu"
        );
        assert_eq!(
            level_choice(some("03a_oldmombasa"), None, None, None).unwrap(),
            Some(("03a_oldmombasa".into(), Difficulty::Normal)),
            "normal by default"
        );
        assert_eq!(
            level_choice(
                some("03a_oldmombasa"),
                some("legendary"),
                some("01a_tutorial"),
                some("easy")
            )
            .unwrap(),
            Some(("03a_oldmombasa".into(), Difficulty::Legendary))
        );
        assert_eq!(
            level_choice(None, None, some("01a_tutorial"), some("heroic")).unwrap(),
            Some(("01a_tutorial".into(), Difficulty::Heroic))
        );
        // An empty variable is unset; the flag's difficulty applies to the
        // variable's level.
        assert_eq!(
            level_choice(None, None, some(""), some("heroic")).unwrap(),
            None
        );
        assert_eq!(
            level_choice(None, some("easy"), some("01a_tutorial"), None).unwrap(),
            Some(("01a_tutorial".into(), Difficulty::Easy))
        );
    }

    #[test]
    fn level_flags_refuse_bad_input() {
        let e = level_choice(None, some("heroic"), None, None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("--difficulty needs --level"), "{e}");
        let e = level_choice(some("03a_oldmombasa"), some("hard"), None, None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("unknown difficulty"), "{e}");
    }

    #[test]
    fn play_parses_the_level_flags() {
        // Each stops before the disc is read: a missing value, and a
        // difficulty with no level.
        let run_err = |a: &[&str]| {
            run(a.iter().map(|s| s.to_string()).collect())
                .unwrap_err()
                .to_string()
        };
        assert!(run_err(&["/nonexistent/halo2.iso", "--level"]).contains("--level needs a value"));
        assert!(
            run_err(&["/nonexistent/halo2.iso", "--difficulty"])
                .contains("--difficulty needs a value")
        );
        if std::env::var_os("H2_LEVEL").is_none() {
            let e = run_err(&["/nonexistent/halo2.iso", "--difficulty", "heroic"]);
            assert!(e.contains("--difficulty needs --level"), "{e}");
            let e = run_err(&[
                "/nonexistent/halo2.iso",
                "--level",
                "03a_oldmombasa",
                "--difficulty",
                "hard",
            ]);
            assert!(e.contains("unknown difficulty"), "{e}");
        }
    }

    #[test]
    fn play_parses_the_editor_flags() {
        let run_err = |a: &[&str]| {
            run(a.iter().map(|s| s.to_string()).collect())
                .unwrap_err()
                .to_string()
        };
        // Each stops before the disc is read.
        if std::env::var_os("H2_LEVEL").is_none() && std::env::var_os("H2_FILM_OUT").is_none() {
            let e = run_err(&["/nonexistent/halo2.iso", "--editor", "--level", "-"]);
            assert!(e.contains("--level - requires"), "{e}");
            let e = run_err(&[
                "/nonexistent/halo2.iso", "--editor", "--level", "-", "--editor-hold",
                "--editor-view", "-", "--window",
            ]);
            assert!(e.contains("--level - is for the hidden Studio preview"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--editor"]);
            assert!(e.contains("--editor needs --level"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--window", "--level", "a10"]);
            assert!(e.contains("--window is for --editor"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--level", "a10", "--editor-size", "640x360"]);
            assert!(e.contains("--editor-size is for --editor"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--editor", "--level", "a10", "--editor-size", "wide"]);
            assert!(e.contains("--editor-size"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--editor", "--level", "a10", "--live-local"]);
            assert!(e.contains("local game"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--editor", "--level", "a10", "--film", "x.h2film"]);
            assert!(e.contains("no film"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--level", "ascension", "--bots", "3"]);
            assert!(e.contains("--bots is for --editor"), "{e}");
            let e = run_err(&["/nonexistent/halo2.iso", "--editor", "--level", "ascension", "--bots", "16"]);
            assert!(e.contains("1 to 15"), "{e}");
            let e = run_err(&[
                "/nonexistent/halo2.iso", "--editor", "--level", "ascension", "--bots", "2",
                "--bot-difficulty", "impossible",
            ]);
            assert!(e.contains("--bot-difficulty"), "{e}");
        }
    }

    #[test]
    fn the_debug_menu_is_on_unless_turned_off() {
        assert!(debug_menu_on(None));
        assert!(debug_menu_on(Some("1")));
        assert!(!debug_menu_on(Some("0")));
    }

    #[test]
    fn runs_with_a_planned_end_and_lab_jobs_close_when_the_guest_returns() {
        // An open-ended run keeps its window up with the outcome.
        assert!(!close_on_guest_exit(u64::MAX, None, false));
        // boot ignores a value it can't parse, so the window stays too.
        assert!(!close_on_guest_exit(u64::MAX, Some("lots"), false));
        // `h2 lab run --frames N` sets H2_BOOT_STOP_AT_PRESENT=N.
        assert!(close_on_guest_exit(u64::MAX, Some("2700"), false));
        assert!(close_on_guest_exit(5000, None, false));
        // A lab job without a limit (a run that crashes) still exits.
        assert!(close_on_guest_exit(u64::MAX, None, true));
    }

    #[test]
    fn the_watermark_is_on_unless_turned_off() {
        assert!(watermark_on(false, None));
        assert!(watermark_on(false, Some("1")));
        assert!(watermark_on(false, Some("")));
        assert!(!watermark_on(false, Some("0")));
        assert!(!watermark_on(true, None));
        assert!(!watermark_on(true, Some("1")));
    }

    #[test]
    fn only_full_adds_the_readout_to_the_watermark() {
        assert!(!watermark_full(None));
        assert!(!watermark_full(Some("1")));
        assert!(watermark_full(Some("full")));
        assert!(watermark_full(Some(" FULL ")));
        // `full` is still on, not the off value.
        assert!(watermark_on(false, Some("full")));
    }

    #[test]
    fn the_full_level_puts_the_games_lines_above_the_live_numbers() {
        let wm = play_watermark();
        let (full, lines) = wm.readout_handles();
        *lines.lock().unwrap() = vec!["pos 1.00 2.00 3.00".into()];
        // Off, whatever the game left is not shown.
        assert!(!wm.panels(None, None, "metal").live.iter().any(|l| l.starts_with("pos")));
        full.store(true, std::sync::atomic::Ordering::Relaxed);
        let live = wm.panels(None, None, "metal").live;
        assert_eq!(live[0], "pos 1.00 2.00 3.00");
        assert_eq!(live.last().unwrap(), "metal, native renderer");
    }

    #[test]
    fn the_play_watermark_names_the_renderer() {
        let wm = play_watermark();
        assert!(wm.visible());
        let p = wm.panels(None, None, "metal");
        assert_eq!(p.label[0], "h2recomp development build");
        assert_eq!(p.live.last().unwrap(), "metal, native renderer");
    }

    #[test]
    fn the_first_signal_closes_the_window_and_a_second_exits() {
        let flag = AtomicBool::new(false);
        let closer = app::Closer::new();
        assert_eq!(on_signal(&flag, &closer), OnSignal::Stopping);
        assert!(closer.requested() && flag.load(Ordering::Relaxed));
        assert_eq!(on_signal(&flag, &closer), OnSignal::ExitNow);
    }

    #[test]
    fn the_stats_notice_fits_the_banner() {
        assert_eq!(stats_notice(None), None);
        let s = timeline::phase::Summary {
            frames: 75,
            fps: 14.8,
            p50_ms: 61.2,
            p99_ms: 998.4,
            max_ms: 1402.0,
            phase_ms: [38.1, 3.2, 8.4, 2.0, 5.5, 0.0, 6.4, 0.0, 2.0],
            count_mean: [0.0; timeline::phase::COUNTERS],
        };
        let n = stats_notice(Some(s.clone())).unwrap();
        assert_eq!(n.kind, app::NoticeKind::Info);
        assert_eq!(
            n.text,
            "14.8 fps p50 61 p99 998 max 1402 ms | cpu 40 dec 3 enc 8 sub 2 gpu 6 pace 0 rt 6"
        );
        // The banner cuts at 96 characters.
        assert!(n.text.len() < 96);
        // With render-timing on, the render front-end and the D3D entries
        // follow cpu (otherwise cpu includes d3d).
        let mut s = s;
        s.phase_ms[timeline::phase::Phase::Render as usize] = 15.2;
        let n = stats_notice(Some(s)).unwrap();
        assert_eq!(
            n.text,
            "14.8 fps p50 61 p99 998 max 1402 ms | cpu 38 ren 15 d3d 2 dec 3 enc 8 sub 2 gpu 6 pace 0 rt 6"
        );
        assert!(n.text.len() < 96);
    }

    #[test]
    fn a_stale_or_missing_dylib_is_rebuilt() {
        let dir = std::env::temp_dir().join(format!("h2-play-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lib = dir.join(boot::DYLIB);
        let xbe = b"XBEH synthetic image bytes";
        // What play's `--tier clang` builds: clang's module, when stale.
        let needs_build = |xbe: &[u8], lib: &std::path::Path| {
            let p = boot::tier::plan(xbe, lib.parent().unwrap(), boot::tier::Choice::Clang);
            assert_eq!(p.dylib, lib);
            p.build
        };
        assert!(needs_build(xbe, &lib), "missing");
        std::fs::write(&lib, b"").unwrap();
        assert!(needs_build(xbe, &lib), "no stamp");
        let stamp = dir.join(format!("{}.stamp", boot::DYLIB));
        std::fs::write(&stamp, boot::build_stamp(b"another image")).unwrap();
        assert!(needs_build(xbe, &lib), "another image");
        std::fs::write(
            &stamp,
            boot::build_stamp(xbe).replace("generator ", "generator old"),
        )
        .unwrap();
        assert!(needs_build(xbe, &lib), "another generator");
        std::fs::write(&stamp, boot::build_stamp(xbe)).unwrap();
        assert!(!needs_build(xbe, &lib), "current");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn play_bindings_add_enter_and_backspace() {
        let b = play_bindings();
        assert!(b.inputs(Control::A).contains(&Input::Key("enter".into())));
        assert!(b.inputs(Control::A).contains(&Input::Key("space".into())));
        assert!(
            b.inputs(Control::B)
                .contains(&Input::Key("backspace".into()))
        );
        assert!(
            b.inputs(Control::Start)
                .contains(&Input::Key("escape".into()))
        );
        assert!(
            b.inputs(Control::DpadDown)
                .contains(&Input::Key("arrowdown".into()))
        );
    }

    #[test]
    fn enter_and_backspace_reach_the_keyboard_pad() {
        // The window forwards Enter without Cmd as "Enter" (app::keymap); the
        // keyboard pad must report it as A, and Backspace as B.
        use input::backend::keyboard::KeyboardMouse;
        use input::host::HostButton;
        let kb = KeyboardMouse::new(play_bindings());
        assert!(kb.key_down("Enter"));
        assert!(kb.state().buttons.contains(HostButton::South));
        kb.key_up("Enter");
        assert!(!kb.state().buttons.contains(HostButton::South));
        assert!(kb.key_down("Backspace"));
        assert!(kb.state().buttons.contains(HostButton::East));
    }
}

/// `--variant NAME`, `--time-limit SECS` and `--endless`: a stock game type
/// with its time and score limits, for a local multiplayer level. They reach
/// the same boot variant as `--game-variant` ([`boot::level_boot::Request::set_stock_variant`]).
#[derive(Debug, Default, PartialEq, Eq)]
struct VariantFlags {
    name: Option<String>,
    time_limit: Option<u32>,
    endless: bool,
}

impl VariantFlags {
    fn is_set(&self) -> bool {
        self.name.is_some() || self.time_limit.is_some() || self.endless
    }

    /// The (time limit, score limit) the flags ask for: `--endless` is no
    /// time limit and no score to win, and a `--time-limit` beside it wins
    /// for the time.
    fn limits(&self) -> (Option<u32>, Option<u32>) {
        if self.endless {
            (Some(self.time_limit.unwrap_or(0)), Some(0))
        } else {
            (self.time_limit, None)
        }
    }

    /// Sets the level's variant. `--endless` alone leaves a campaign level
    /// as it is; naming a variant or a time limit on one is refused.
    fn apply(&self, req: &mut boot::level_boot::Request) -> Result<()> {
        if self.endless
            && self.name.is_none()
            && self.time_limit.is_none()
            && req.kind != boot::level_boot::Kind::Multiplayer
        {
            return Ok(());
        }
        let (time, score) = self.limits();
        req.set_stock_variant(self.name.as_deref(), time, score)
    }
}
