//! `h2 play --editor`: the game started for a tool to hold (Studio's own
//! game). docs/apps/studio/game-view.md, "Own mode: the game in editor mode".
//!
//! The flag is a start-up choice. It boots one level with one default
//! player, shows no window unless `--window` asks for one, and keeps the
//! session local so every edit method is allowed: Live, a session link, a
//! film and scripted input are refused here, before the disc is read.
//! `--forge` (with `--map-variant FILE`) boots the level as a Forge
//! session (docs/extensions/forge/forge-editing.md, "Starting in Forge").

use anyhow::{Context, Result, bail};
use input::host::HostButton;
use input::{GatedPad, HostPadId, LetGo, PadGate};

/// What a run started with `--editor` is told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorMode {
    /// `--window`: the game also gets a window of its own.
    pub window: bool,
    /// `--forge`: the level boots as a Forge session
    /// (docs/extensions/forge/forge-editing.md, "Starting in Forge").
    pub forge: bool,
    /// `--editor-hold`: the game pauses as soon as the level is loaded and
    /// runs when the tool resumes it (`host.pause {on: false}`).
    pub hold: bool,
    /// `--editor-walkthrough`: campaign scripts run with AI and cutscene presentation held off.
    pub walkthrough: bool,
}

/// What the rest of the command line asked for, as far as editor mode
/// cares.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked {
    pub editor: bool,
    pub window: bool,
    /// `--editor-size WxH`.
    pub size: bool,
    /// A `--level` or `H2_LEVEL` is given.
    pub level: bool,
    /// Any `--live*`, `--join` or `--gamertag`-style flag chose Live.
    pub live: bool,
    /// `--film`, or `H2_FILM_OUT`.
    pub film: bool,
    /// `--input-timeline`.
    pub timeline: bool,
    /// `--forge`.
    pub forge: bool,
    /// `--map-variant FILE`.
    pub map_variant: bool,
    /// `--editor-hold`.
    pub hold: bool,
    pub walkthrough: bool,
    /// `--mission FILE`.
    pub mission: bool,
}

/// The start-up work a launch does before the level boots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootWork {
    /// The import of every stale source in the disc folder (halo2 tags, map
    /// pack, Halo 1, Halo 3) with its "Finishing" steps (store levels, nav
    /// meshes, variant port), and the built-in Firefight kits.
    pub imports: bool,
}

/// What a launch does before the level boots. A game a tool holds
/// (`--editor`) converts nothing: it uses the store as it is, so a stale or
/// missing import never delays its first picture. Studio runs the import as
/// a job (docs/apps/studio/game-view.md, "The game at rest"). The nav
/// worker, the lighting rebuild and bot data wait for Play
/// (`sim_mount::on_next_mount`).
pub fn boot_work(editor: bool) -> BootWork {
    BootWork { imports: !editor }
}

pub fn resolve_level(
    disc: &std::path::Path,
    data: &std::path::Path,
    name: &str,
    difficulty: boot::level_boot::Difficulty,
) -> Result<boot::level_boot::Request> {
    let levels = boot::level_boot::launch_levels(disc)?;
    let selected = boot::level_boot::editor_level_name(&levels, name);
    boot::level_boot::resolve_from(disc, &levels, Some(data), &selected, difficulty)
        .map_err(|e| anyhow::anyhow!("Cannot open {name} in Studio: {e:#}"))
}

/// The mode for these flags, or why the combination is refused.
pub fn check(a: Asked) -> Result<Option<EditorMode>> {
    if a.map_variant && !a.forge {
        bail!("--map-variant is for --forge: it is the map variant the Forge session opens with");
    }
    if !a.editor {
        if a.window {
            bail!("--window is for --editor: a plain h2 play always has its window");
        }
        if a.forge {
            bail!("--forge is for --editor: a plain h2 play enters Forge from a lobby's Mode row");
        }
        if a.hold {
            bail!("--editor-hold is for --editor: a plain h2 play runs the level as soon as it loads");
        }
        if a.walkthrough {
            bail!("--editor-walkthrough needs --editor");
        }
        if a.mission {
            bail!("--mission is for --editor: a plain h2 play starts a mission from its campaign");
        }
        if a.size {
            bail!("--editor-size is for --editor: a plain h2 play opens a window of its own size");
        }
        return Ok(None);
    }
    if !a.level {
        bail!("--editor needs --level (or H2_LEVEL): it boots one level, with no menu");
    }
    if a.live {
        bail!("--editor is a local game: remove the Live flags (--live, --live-server, --live-local, --join)");
    }
    if a.film {
        bail!("--editor records no film: remove --film (and unset H2_FILM_OUT)");
    }
    if a.timeline {
        bail!("--editor takes its input from the tool that holds it: remove --input-timeline");
    }
    if a.walkthrough && a.forge {
        bail!("--editor-walkthrough needs a campaign level; --forge needs multiplayer");
    }
    if a.mission && (a.walkthrough || a.forge) {
        bail!("--mission plays the mission: remove --editor-walkthrough and --forge");
    }
    Ok(Some(EditorMode {
        window: a.window,
        forge: a.forge,
        hold: a.hold,
        walkthrough: a.walkthrough,
    }))
}

/// A walkthrough keeps campaign script scheduling and changes the local
/// campaign simulation. It has no multiplayer or Forge route.
pub fn walkthrough_level(kind: boot::level_boot::Kind) -> Result<()> {
    if kind != boot::level_boot::Kind::Campaign {
        bail!("--editor-walkthrough needs a campaign --level");
    }
    Ok(())
}

/// `--mission FILE`: the level `req` boots as the campaign mission in
/// the file, one `[[level]]` of a campaign.toml on its own
/// (docs/apps/studio/game-campaigns.md, "Play from Studio").
pub fn start_mission(req: &boot::level_boot::Request, path: &std::path::Path) -> Result<()> {
    let at = || format!("--mission {}", path.display());
    let text = std::fs::read_to_string(path).with_context(at)?;
    let mission = content::campaign_list::LevelInfo::parse(&text).with_context(at)?;
    boot::level_boot::set_mission(req, &mission).with_context(at)
}

/// `--editor-size WxH`: the size of the hidden window, in pixels, and so of
/// the picture the tool reads.
pub fn size(text: &str) -> Result<(u32, u32)> {
    let bad = || anyhow::anyhow!("--editor-size {text}: WIDTHxHEIGHT, each 64 to 8192");
    let (w, h) = text.split_once(['x', 'X']).ok_or_else(bad)?;
    let (w, h): (u32, u32) = (w.trim().parse().map_err(|_| bad())?, h.trim().parse().map_err(|_| bad())?);
    if !(64..=8192).contains(&w) || !(64..=8192).contains(&h) {
        return Err(bad());
    }
    Ok((w, h))
}

/// `--forge`: the level `req` boots as a Forge session, opening with the
/// map variant file `map_variant` when one is given. A level boot with no
/// lobby is a Forge session already (`boot::lobby_start::forge_session`);
/// the flag sets the lobby's mode to Forge so nothing later takes it for a
/// Multiplayer game, and refuses what Forge cannot open: a campaign level,
/// the `forge` feature switched off, a variant of another map.
pub fn start_in_forge(
    req: &boot::level_boot::Request,
    map_variant: Option<&std::path::Path>,
) -> Result<()> {
    if !matches!(req.kind, boot::level_boot::Kind::Multiplayer) {
        bail!("--forge needs a multiplayer level: {} is a campaign level", req.name);
    }
    if !boot::forge_glue::requested().map_err(anyhow::Error::msg)? {
        bail!("--forge needs the forge feature: H2_FEATURES switches it off (-forge)");
    }
    if let Some(path) = map_variant {
        let map = boot::forge_glue::request_draft_file(path).map_err(anyhow::Error::msg)?;
        if !map.eq_ignore_ascii_case(&req.name) {
            boot::forge_glue::request_draft(None);
            bail!(
                "--map-variant {} is a map variant of {map}, not of {}",
                path.display(),
                req.name
            );
        }
    }
    boot::lobby_start::set_mode(boot::lobby_start::Mode::Forge);
    Ok(())
}

/// `--bots N [--bot-difficulty X]`: Clankers in the editor-mode game, each a
/// phantom peer of the System Link lobby the game then hosts on loopback
/// (docs/apps/studio/game-view.md, "Bots"). Only with `--editor`; the level must
/// be a multiplayer one ([`bots_level`]).
pub fn bots(
    editor: bool,
    count: Option<&str>,
    difficulty: Option<&str>,
) -> Result<Option<boot::editor_bots::Request>> {
    use boot::editor_bots::{Difficulty, Request};
    let Some(count) = count else {
        if difficulty.is_some() {
            bail!("--bot-difficulty needs --bots N");
        }
        return Ok(None);
    };
    if !editor {
        bail!("--bots is for --editor: a plain h2 play seats bots from Game Setup's Clanker Options");
    }
    let n: u8 = count
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("--bots {count}: a count, 1 to 15"))?;
    let difficulty = match difficulty {
        Some(d) => Difficulty::parse(d).map_err(|e| anyhow::anyhow!("--bot-difficulty: {e}"))?,
        None => Difficulty::default(),
    };
    Request::new(n, difficulty)
        .map(Some)
        .map_err(|e| anyhow::anyhow!("--bots: {e}"))
}

/// Bots play multiplayer maps: `--bots` with a campaign `--level` is
/// refused.
pub fn bots_level(level: &boot::level_boot::Request) -> Result<()> {
    if level.kind != boot::level_boot::Kind::Multiplayer {
        bail!("--bots needs a multiplayer --level: {} is a campaign level", level.name);
    }
    Ok(())
}

/// Ends this game when its editor goes: once the process `H2_EDITOR_PID`
/// names has ended, `close` asks the run to end as Ctrl-C does, and it is
/// ended without ceremony [`PARENT_GRACE`] later.
#[cfg(windows)]
pub fn watch_parent(close: impl FnOnce() + Send + 'static) {
    let Some(pid) = std::env::var(agent_proto::editor::PARENT_ENV)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .filter(|pid| *pid != 0)
    else {
        return;
    };
    let spawned = std::thread::Builder::new().name("editor-parent".into()).spawn(move || {
        if let Err(e) = agent_proto::process::ended(pid) {
            eprintln!("play: cannot watch the editor (pid {pid}): {e}");
            return;
        }
        eprintln!("play: the editor (pid {pid}) has gone; ending the game it owned");
        close();
        std::thread::sleep(PARENT_GRACE);
        eprintln!("play: the game did not close in {PARENT_GRACE:?}; ending it");
        std::process::exit(0);
    });
    if let Err(e) = spawned {
        eprintln!("play: cannot watch the editor (pid {pid}): {e}");
    }
}

/// How often the game looks for its editor ([`watch_parent`]).
#[cfg(unix)]
const PARENT_POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// How long a game that has seen its editor go has to close before it is
/// ended without ceremony ([`watch_parent`]).
#[cfg(any(unix, windows))]
const PARENT_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// The editor process a game started with `--editor` belongs to
/// (`H2_EDITOR_PID`, [`agent_proto::editor::PARENT_ENV`]).
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parent {
    pid: libc::pid_t,
    /// The editor is this process's parent: it is gone once the parent
    /// changes (reparented to launchd or init), whatever reuses its pid.
    /// Otherwise (the command run by hand) the pid itself is looked for.
    direct: bool,
}

#[cfg(unix)]
impl Parent {
    /// The editor named by `H2_EDITOR_PID`, when set to a pid.
    pub fn from_env() -> Option<Parent> {
        let text = std::env::var(agent_proto::editor::PARENT_ENV).ok()?;
        text.trim().parse().ok().filter(|&pid: &libc::pid_t| pid > 1).map(Parent::new)
    }

    pub fn new(pid: libc::pid_t) -> Parent {
        // SAFETY: getppid has no preconditions.
        let direct = unsafe { libc::getppid() } == pid;
        Parent { pid, direct }
    }

    /// Whether the editor has gone (quit, crashed or was killed).
    pub fn gone(&self) -> bool {
        if self.direct {
            // SAFETY: getppid has no preconditions.
            return unsafe { libc::getppid() } != self.pid;
        }
        // SAFETY: signal 0 only checks that the process exists.
        let alive = unsafe { libc::kill(self.pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        !alive
    }
}

/// Ends this game when its editor goes: polls [`Parent::gone`] every
/// [`PARENT_POLL`] on a thread of its own, then sends this process SIGTERM,
/// which closes the run as a window close does (`watch_signals`), or ends
/// it at once before the signal watcher is installed. The thread blocks
/// SIGINT and SIGTERM itself, so it never takes the watcher's signals.
#[cfg(unix)]
pub fn watch_parent(parent: Parent) {
    let spawned = std::thread::Builder::new().name("editor-parent".into()).spawn(move || {
        // SAFETY: plain libc signal-mask calls on a local, initialised set.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGINT);
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
        while !parent.gone() {
            std::thread::sleep(PARENT_POLL);
        }
        eprintln!("play: the editor (pid {}) has gone; ending the game it owned", parent.pid);
        // SAFETY: signals this process; no memory is touched.
        unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
        // A game wedged in a load never reaches the close the signal asks
        // for; an orphan must not outlive its editor, so the end is forced.
        std::thread::sleep(PARENT_GRACE);
        eprintln!("play: the game did not close in {PARENT_GRACE:?}; ending it");
        // SAFETY: ends this process at once, as the editor's end calls for.
        unsafe { libc::_exit(0) };
    });
    if let Err(e) = spawned {
        eprintln!("play: cannot watch the editor (pid {}): {e}", parent.pid);
    }
}

/// Editor mode's gate for the controller the editor flies with
/// (`editor.controller`, `agent_proto::editor::controller`): while it has it
/// every pad is at rest for the game. Given back, a pad counts once all of
/// it was let go: neither what was held nor the button that gave it back
/// goes on in the game. It runs before [`NoStart`], which hides a button.
#[derive(Default)]
pub struct EditorFlies(Vec<((usize, HostPadId), LetGo)>);

impl PadGate for EditorFlies {
    fn filter(&mut self, pads: &mut [GatedPad]) {
        let game = !agent_proto::editor::controller::taken();
        self.0.retain(|(key, _)| pads.iter().any(|p| p.key == *key));
        for p in pads {
            let at = self.0.iter().position(|(key, _)| *key == p.key).unwrap_or_else(|| {
                self.0.push((p.key, LetGo::default()));
                self.0.len() - 1
            });
            p.pad.state = self.0[at].1.pass(game, p.pad.state);
        }
    }
}

/// Editor mode's pad gate: Start never reaches the game, so the in-game
/// pause menu cannot open. Start goes to the tool that holds the game
/// (Studio pauses it). Every pad passes through it, the window's keyboard
/// (Escape is Start) and `input.pad` included. It runs after the debug
/// menu's gate (`InputManager::add_gate`).
///
/// One way through: a request for the pause menu
/// (`agent_proto::editor::pause_menu`: `editor.pause_menu`, Studio's Pause
/// menu button, the Quest app's Game menu row) holds Start down on the
/// first pad for a few polls, so the game opens its own pause menu.
pub struct NoStart;

impl PadGate for NoStart {
    fn filter(&mut self, pads: &mut [GatedPad]) {
        let press = !pads.is_empty() && agent_proto::editor::pause_menu::take();
        for (i, p) in pads.iter_mut().enumerate() {
            p.pad.state.buttons.set(HostButton::Start, press && i == 0);
        }
    }
}

#[cfg(test)]
mod boot_work_tests {
    use super::*;

    /// An editor game runs no import step, whatever the store holds; every
    /// other launch still does.
    #[test]
    fn an_editor_launch_plans_no_import() {
        assert!(!boot_work(true).imports);
        assert!(boot_work(false).imports);
    }

    #[test]
    #[ignore = "requires H2_DISC"]
    fn editor_resolves_retail_zanzibar_with_last_resort_installed() {
        let disc = std::path::PathBuf::from(std::env::var_os("H2_DISC").expect("set H2_DISC"));
        let data = tempfile::tempdir().unwrap();
        let levels = data.path().join("tags/halo3/levels");
        std::fs::create_dir_all(&levels).unwrap();
        std::fs::write(levels.join("zanzibar.toml"), r#"
stem = "zanzibar"
kind = "multiplayer"
source = "disc"
sandbox = "halo2"
scenario = 'scnr:halo3\levels\multi\zanzibar\zanzibar'
"#).unwrap();
        let resolve = |name| resolve_level(&disc, data.path(), name, Default::default()).unwrap();
        let retail = resolve("zanzibar");
        assert_eq!(retail.name, "zanzibar");
        assert_eq!(retail.scenario, resolve("halo2/zanzibar").scenario);
        assert_eq!(retail.kind, boot::level_boot::Kind::Multiplayer);
        assert_ne!(retail.map, u32::MAX);
        assert_eq!(resolve("halo3_zanzibar").name, "halo3_zanzibar");
    }

    #[test]
    fn editor_qualifies_disc_zanzibar_and_preserves_other_sources() {
        let levels = [boot::level_boot::DiscLevel {
            name: "zanzibar".into(),
            scenario: r"scenarios\multi\zanzibar\zanzibar".into(),
            kind: boot::level_boot::Kind::Multiplayer,
        }];
        assert_eq!(boot::level_boot::editor_level_name(&levels, "Zanzibar.map"), "halo2/zanzibar");
        for name in ["halo3_zanzibar", "halo3/zanzibar", "halo2/zanzibar", "custom"] {
            assert_eq!(boot::level_boot::editor_level_name(&levels, name), name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::host::{HostPad, HostPadId};

    /// The pause-menu request is one per process: tests that filter pads hold this.
    static PAUSE_ASK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn editor() -> Asked {
        Asked { editor: true, level: true, ..Asked::default() }
    }

    #[test]
    fn a_plain_run_is_not_editor_mode() {
        assert_eq!(check(Asked::default()).unwrap(), None);
        let e = check(Asked { window: true, ..Asked::default() }).unwrap_err().to_string();
        assert!(e.contains("--window is for --editor"), "{e}");
    }

    #[test]
    fn editor_mode_boots_a_level_with_no_window_unless_asked() {
        assert_eq!(check(editor()).unwrap(), Some(EditorMode::default()));
        assert_eq!(
            check(Asked { window: true, ..editor() }).unwrap(),
            Some(EditorMode { window: true, ..EditorMode::default() })
        );
    }

    #[test]
    fn editor_hold_is_an_editor_flag_that_reaches_the_mode() {
        assert_eq!(
            check(Asked { hold: true, ..editor() }).unwrap(),
            Some(EditorMode { hold: true, ..EditorMode::default() })
        );
        let e = check(Asked { hold: true, ..Asked::default() }).unwrap_err().to_string();
        assert!(e.contains("--editor-hold is for --editor"), "{e}");
    }

    #[test]
    fn a_mission_is_editor_only_and_plays_alone() {
        assert!(check(Asked { mission: true, ..editor() }).unwrap().is_some());
        let e = check(Asked { mission: true, ..Asked::default() }).unwrap_err().to_string();
        assert!(e.contains("--mission is for --editor"), "{e}");
        assert!(check(Asked { mission: true, walkthrough: true, ..editor() }).is_err());
        assert!(check(Asked { mission: true, forge: true, ..editor() }).is_err());
    }

    #[test]
    fn walkthrough_is_editor_only_and_requires_campaign() {
        let mode = check(Asked { walkthrough: true, ..editor() }).unwrap().unwrap();
        assert!(mode.walkthrough);
        assert!(check(Asked { walkthrough: true, ..Asked::default() }).is_err());
        assert!(check(Asked { walkthrough: true, forge: true, ..editor() }).is_err());
        assert!(walkthrough_level(boot::level_boot::Kind::Campaign).is_ok());
        assert!(walkthrough_level(boot::level_boot::Kind::Multiplayer).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_editor_is_gone_once_its_process_ends() {
        // SAFETY: getppid has no preconditions.
        let parent = Parent::new(unsafe { libc::getppid() });
        assert!(parent.direct && !parent.gone(), "this test's own parent is alive");
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let editor = Parent::new(child.id() as libc::pid_t);
        assert!(!editor.direct && !editor.gone());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(editor.gone());
    }

    #[test]
    fn the_hidden_window_size_is_width_by_height() {
        assert_eq!(size("1280x720").unwrap(), (1280, 720));
        assert_eq!(size("640X360").unwrap(), (640, 360));
        for bad in ["wide", "1280", "0x720", "9000x720", "1280x"] {
            assert!(size(bad).is_err(), "{bad}");
        }
        let e = check(Asked { size: true, ..Asked::default() }).unwrap_err().to_string();
        assert!(e.contains("--editor-size is for --editor"), "{e}");
        assert!(check(Asked { size: true, ..editor() }).is_ok());
    }

    #[test]
    fn forge_is_an_editor_start_and_a_map_variant_needs_it() {
        assert_eq!(
            check(Asked { forge: true, ..editor() }).unwrap(),
            Some(EditorMode { forge: true, ..EditorMode::default() })
        );
        assert_eq!(
            check(Asked { forge: true, map_variant: true, ..editor() }).unwrap(),
            Some(EditorMode { forge: true, ..EditorMode::default() })
        );
        let plain = check(Asked { forge: true, ..Asked::default() }).unwrap_err().to_string();
        assert!(plain.contains("--forge is for --editor"), "{plain}");
        let variant = check(Asked { map_variant: true, ..editor() }).unwrap_err().to_string();
        assert!(variant.contains("--map-variant is for --forge"), "{variant}");
        let level = check(Asked { forge: true, level: false, ..editor() }).unwrap_err().to_string();
        assert!(level.contains("--editor needs --level"), "{level}");
    }

    #[test]
    fn editor_mode_refuses_what_would_make_the_session_not_local() {
        let level = check(Asked { level: false, ..editor() }).unwrap_err().to_string();
        assert!(level.contains("--editor needs --level"), "{level}");
        let live = check(Asked { live: true, ..editor() }).unwrap_err().to_string();
        assert!(live.contains("local game"), "{live}");
        let film = check(Asked { film: true, ..editor() }).unwrap_err().to_string();
        assert!(film.contains("no film"), "{film}");
        let timeline = check(Asked { timeline: true, ..editor() }).unwrap_err().to_string();
        assert!(timeline.contains("--input-timeline"), "{timeline}");
    }

    #[test]
    fn the_bot_flags_parse_for_an_editor_game_only() {
        use boot::editor_bots::{Difficulty, Request};
        assert_eq!(bots(true, None, None).unwrap(), None);
        assert_eq!(bots(false, None, None).unwrap(), None);
        assert_eq!(
            bots(true, Some("4"), None).unwrap(),
            Some(Request { count: 4, difficulty: Difficulty::Normal })
        );
        assert_eq!(
            bots(true, Some("15"), Some("Legendary")).unwrap(),
            Some(Request { count: 15, difficulty: Difficulty::Legendary })
        );
        assert_eq!(
            bots(true, Some("2"), Some("mixed")).unwrap().map(|r| r.difficulty),
            Some(Difficulty::Mixed)
        );
        let e = bots(false, Some("3"), None).unwrap_err().to_string();
        assert!(e.contains("--bots is for --editor"), "{e}");
        let e = bots(true, None, Some("heroic")).unwrap_err().to_string();
        assert!(e.contains("--bot-difficulty needs --bots"), "{e}");
        for bad in ["0", "16", "lots", "-1"] {
            let e = bots(true, Some(bad), None).unwrap_err().to_string();
            assert!(e.contains("--bots"), "{bad}: {e}");
        }
        let e = bots(true, Some("3"), Some("impossible")).unwrap_err().to_string();
        assert!(e.contains("--bot-difficulty") && e.contains("legendary"), "{e}");
    }

    fn pad(id: u64, held: &[HostButton]) -> GatedPad {
        let mut pad = HostPad {
            id: HostPadId(id),
            name: "fake".into(),
            state: Default::default(),
            physical: false,
            supports_rumble: false,
        };
        for b in held {
            pad.state.buttons.set(*b, true);
        }
        GatedPad { key: (0, HostPadId(id)), port: None, pad }
    }

    #[test]
    fn start_is_hidden_from_every_pad_and_the_rest_passes() {
        let _one = PAUSE_ASK.lock().unwrap_or_else(|e| e.into_inner());
        let mut pads = [
            pad(1, &[HostButton::Start, HostButton::South]),
            pad(2, &[HostButton::Start]),
            pad(3, &[HostButton::Back]),
        ];
        NoStart.filter(&mut pads);
        for p in &pads {
            assert!(!p.pad.state.buttons.contains(HostButton::Start));
        }
        assert!(pads[0].pad.state.buttons.contains(HostButton::South));
        assert!(pads[2].pad.state.buttons.contains(HostButton::Back));
        // Filtering again, with nothing held, changes nothing.
        NoStart.filter(&mut pads);
        assert!(pads[0].pad.state.buttons.contains(HostButton::South));
    }

    #[test]
    fn a_pad_the_editor_flies_with_is_at_rest_for_the_game_and_counts_again_once_let_go() {
        use agent_proto::editor::controller;
        let mut gate = EditorFlies::default();
        // Two pads: the first holds A and its stick over, the second nothing.
        let mut read = |held: bool| {
            let mut pads = [pad(1, if held { &[HostButton::South] } else { &[] }), pad(2, &[])];
            pads[0].pad.state.left_stick = if held { (0.0, 1.0) } else { (0.0, 0.1) };
            gate.filter(&mut pads);
            pads[0].pad.state
        };
        assert_eq!(read(true).left_stick, (0.0, 1.0), "the game has it");
        controller::take(true);
        assert_eq!(read(true), Default::default(), "a stick that was held is let go");
        assert_eq!(read(false), Default::default());
        assert_eq!(read(true), Default::default());
        controller::take(false);
        assert_eq!(read(true), Default::default(), "what was held for the editor is not held in the game");
        assert_eq!(read(false).left_stick, (0.0, 0.1), "let go: the game has it, a worn stick and all");
        assert!(read(true).buttons.contains(HostButton::South));
    }

    #[test]
    fn a_pause_menu_request_presses_start_on_the_first_pad_only() {
        use agent_proto::editor::pause_menu;
        let _one = PAUSE_ASK.lock().unwrap_or_else(|e| e.into_inner());
        let mut none: [GatedPad; 0] = [];
        pause_menu::ask();
        NoStart.filter(&mut none);
        let mut pads = [pad(1, &[]), pad(2, &[HostButton::Start])];
        let mut presses = 0;
        for _ in 0..8 {
            NoStart.filter(&mut pads);
            assert!(!pads[1].pad.state.buttons.contains(HostButton::Start));
            presses += usize::from(pads[0].pad.state.buttons.contains(HostButton::Start));
        }
        assert_eq!(presses, pause_menu::POLLS as usize, "a short press, then Start is hidden again");
    }
}

/// A parked editor process starts the selected map only after Studio has
/// published its preview. Consume one bounded JSON line, leaving the pose
/// on the same buffered stream for the first loaded view.
pub(super) fn opening_level(input: impl std::io::BufRead) -> Result<String, String> {
    use std::io::BufRead;
    let mut line = String::new();
    input.take(4097).read_line(&mut line).map_err(|e| format!("Studio level: {e}"))?;
    if line.len() > 4096 || !line.ends_with('\n') {
        return Err("Studio needs a complete level line of at most 4096 bytes".into());
    }
    let name: String = serde_json::from_str(&line).map_err(|e| format!("Studio level: {e}"))?;
    if name.trim().is_empty() || name.trim() != name || name == "-" || name.chars().any(char::is_control) {
        return Err("Studio supplied an invalid level name".into());
    }
    Ok(name)
}

/// Studio closes this pipe after publishing the exact preview. Early EOF
/// cancels startup so the game can never silently open the stock level.
pub(super) fn opening_view(input: impl std::io::Read) -> Result<Option<String>, String> {
    use std::io::Read;
    let mut view = String::new();
    input.take(4097).read_to_string(&mut view).map_err(|e| format!("Studio preview: {e}"))?;
    if view.len() > 4096 {
        return Err("Studio preview camera exceeds 4096 bytes".into());
    }
    match view.trim() {
        "" => Err("Studio closed before publishing the preview".into()),
        "null" => Ok(None),
        _ => Ok(Some(view)),
    }
}

#[test]
fn opening_level_leaves_the_pose_buffered_and_requires_a_complete_line() {
    let mut input = std::io::BufReader::new(&b"\"halo2/lockout\"\nnull"[..]);
    assert_eq!(opening_level(&mut input).unwrap(), "halo2/lockout");
    assert_eq!(opening_view(input), Ok(None));
    assert_eq!(opening_level(&b"\"halo3_guardian\"\n"[..]).unwrap(), "halo3_guardian");
    for line in ["", "\"partial\"", "null\n", "\"\"\n", "\"-\"\n", "\"blank\\n\"\n", "\" \"\n"] {
        assert!(opening_level(line.as_bytes()).is_err(), "{line:?}");
    }
    let oversized = format!("\"{}\"\n", "x".repeat(4094));
    assert!(opening_level(oversized.as_bytes()).is_err());
}

#[test]
fn opening_view_requires_a_complete_handoff() {
    assert!(opening_view(&b""[..]).is_err());
    assert!(opening_view(&[b' '; 4097][..]).is_err());
    assert_eq!(opening_view(&b"null\n"[..]), Ok(None));
    let pose = r#"{"eye":[1,2,3],"yaw":0,"pitch":0,"fov":70}"#;
    assert_eq!(opening_view(pose.as_bytes()), Ok(Some(pose.into())));
}
