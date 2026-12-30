//! Starting the game on the map being edited: `h2 play` in its own window,
//! with the agent socket on, the editor's map served through a map
//! override, and the level booted straight in.
//!
//! The command (docs/apps/app/level-boot.md, docs/tools/scenario-edit/scenario-editor.md
//! §5, docs/extensions/agent/agent-api.md "Connecting"):
//!
//! ```text
//! H2_AGENT=<socket> H2_MAP_DIR=<dir with <map>.map> h2 play <disc> --data <data> --level <map>
//! ```
//!
//! `H2_MAP_DIR` wins over the disc and the store as a whole-file override
//! (maps.md §8), and the copy is marked exact, so the package rewrite over
//! the served maps leaves it alone. Studio includes unsaved edits and, for
//! Superbounce, the Pogo kit in that copy without saving a package or
//! touching the data root's `active.toml`.


/// How often the editor game presents (`graphics.fps`): a 120 Hz display's
/// rate, so the World's picture keeps up with Studio's window.
pub const EDITOR_FPS: u32 = 120;

/// Match the frame-rate choices the game supports. A 60 Hz panel
/// cannot show the extra 60 renders a second. Keep the full rate for
/// high-refresh and unknown displays, including headless launches.
fn editor_fps(display_hz: Option<u32>) -> u32 {
    match display_hz {
        Some(1..=60) => 60,
        _ => EDITOR_FPS,
    }
}
use std::path::{Path, PathBuf};

use agent_proto::discover::is_socket;

/// One package build for preview. Keep its private map override until the
/// child exits, including while its first load is still in progress.
#[derive(Clone, Debug)]
pub struct PackageMap {
    pub level: String,
    dir: std::sync::Arc<tempfile::TempDir>,
    setup: Option<Box<super::setup::Setup>>,
    package_id: Option<String>,
}

impl PackageMap {
    pub fn new(level: &str) -> std::io::Result<Self> {
        if level.is_empty() || matches!(level, "." | "..")
            || level.contains(['/', '\\', ':']) || level.chars().any(char::is_control)
        {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "expected a map file name"));
        }
        let dir = tempfile::Builder::new().prefix("h2-studio-package-").tempdir()?;
        Ok(Self { level: level.to_owned(), dir: std::sync::Arc::new(dir), setup: None, package_id: None })
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// This package's own Play setup, independent of the open document.
    pub fn with_setup(mut self, setup: super::setup::Setup) -> Self {
        self.setup = Some(Box::new(setup));
        self
    }

    /// Look up the owning package's saved mix when no explicit setup is supplied.
    pub fn with_package_id(mut self, id: &str) -> Self {
        self.package_id = Some(id.to_owned());
        self
    }

    pub(super) fn setup(&self, app: &crate::App) -> Result<Option<super::setup::Setup>, String> {
        if let Some(setup) = &self.setup {
            return Ok(Some((**setup).clone()));
        }
        let Some(id) = self.package_id.as_deref() else { return Ok(None) };
        let sandbox = crate::sandbox_library::selected_for(app, Some(id), None, None)?;
        sandbox.as_deref().map(super::setup::for_id).transpose()
    }

    pub(super) fn launch_level(
        &self,
        disc: &Path,
        data: &Path,
        validate: impl FnOnce(&str, map::CacheType) -> Result<(), String>,
    ) -> Result<String, String> {
        let built = self.dir().join(format!("{}.map", self.level));
        let header = {
            let failed = |e| format!("reading {}: {e}", built.display());
            let mut file = std::fs::File::open(&built).map_err(failed)?;
            let size = file.metadata().map_err(failed)?.len();
            map::Header::read_region(&mut file, 0, size)
                .map_err(|e| format!("reading the built package map {}: {e}", built.display()))?
        };
        let level = match find_launch_level(disc, data, &self.level, &header.name, &header.scenario_path)? {
            Ok((level, _)) => level.name,
            // A map that stands in for none of the disc's opens from its
            // own tags, as a document of one does ([`tags_launch`]).
            Err(why) => {
                let level = boot::level_boot::tags_request(Some(self.dir()), Some(data), &self.level, Default::default());
                level.ok_or(why)?;
                self.level.clone()
            }
        };
        validate(&level, header.cache_type)?;
        if level != self.level {
            std::fs::rename(&built, self.dir().join(format!("{level}.map")))
                .map_err(|e| format!("preparing the override for {level}: {e}"))?;
        }
        workspace::serve::mark_preview_map(self.dir(), &level)
            .map_err(|e| format!("marking the built package map {level}: {e}"))?;
        Ok(level)
    }
}

impl PartialEq for PackageMap {
    fn eq(&self, other: &Self) -> bool {
        self.dir() == other.dir() && self.level == other.level
            && self.setup == other.setup && self.package_id == other.package_id
    }
}

/// Why a start found no `h2` binary: one plain sentence. It begins with
/// [`NO_H2_MARK`], which the World's status screen reads to offer
/// **Locate h2…** in place of a retry that cannot find it either, with the
/// commands to copy under **More** ([`H2_BUILD`], [`H2_INSTALL`];
/// `ui/play/recovery.rs`).
pub const NO_H2: &str = "no h2 binary: Locate h2… picks one, or build h2 beside the editor";
/// Builds `h2` beside the editor, from a checkout.
pub const H2_BUILD: &str = "cargo build --release -p cli --bin h2";
/// Installs `h2` where [`find_h2`] looks, from a checkout.
pub const H2_INSTALL: &str = "cargo install --path crates/apps/cli";
/// How [`NO_H2`] begins.
pub const NO_H2_MARK: &str = "no h2 binary";

/// Where the `h2` binary is: the one given, else `$H2_BIN`, else the `h2`
/// beside the editor's own executable (a checkout's `target/<profile>/h2`
/// after `cargo build -p cli --bin h2`), first beside the file a symlinked
/// editor resolves to (`~/.cargo/bin/h2studio` pointing into a checkout's
/// `target/release`), so a stale or dangling `h2` beside the link never
/// wins over the engine built with this editor, else cargo's install directory
/// (`~/.cargo/bin/h2`, where `cargo install` puts it), else `h2` on the
/// `PATH`, else the copy the lab host keeps (`docs/apps/cli/lab.md`).
pub fn find_h2(given: Option<&Path>) -> Option<PathBuf> {
    find_h2_from(given, std::env::current_exe().ok().as_deref())
}

/// [`find_h2`] with the editor's executable passed in. A dangling `h2` it
/// skips on the way is said once on stderr.
pub fn find_h2_from(given: Option<&Path>, exe: Option<&Path>) -> Option<PathBuf> {
    let found = locate_h2_from(given, exe)?;
    for gap in &found.skipped {
        say_skipped(gap);
    }
    Some(found.path)
}

/// The `h2` that was found and the dangling links passed over to reach it.
#[derive(Debug, PartialEq)]
pub struct H2Found {
    pub path: PathBuf,
    /// Symlinks named `h2` whose target is gone, in the order they were met.
    pub skipped: Vec<PathBuf>,
}

fn say_skipped(path: &Path) {
    static SAID: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|p| p.into_inner());
    if !said.iter().any(|p| p == path) {
        said.push(path.to_owned());
        eprintln!("studio: {}", skipped_line(path));
    }
}

/// The one line naming a dangling `h2` that was passed over.
pub fn skipped_line(path: &Path) -> String {
    format!("skipped {}: a symlink whose target is gone", path.display())
}

/// A file; else noted in `skipped` when it is a link to nothing.
fn usable(p: &Path, skipped: &mut Vec<PathBuf>) -> bool {
    if p.is_file() {
        return true;
    }
    if p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        skipped.push(p.to_owned());
    }
    false
}

/// [`find_h2_from`] with the dangling links it skipped.
pub fn locate_h2_from(given: Option<&Path>, exe: Option<&Path>) -> Option<H2Found> {
    let mut skipped = Vec::new();
    if let Some(p) = given.filter(|p| !p.as_os_str().is_empty()) {
        return Some(H2Found { path: p.to_owned(), skipped });
    }
    if let Some(p) = std::env::var_os("H2_BIN").filter(|v| !v.is_empty()) {
        return Some(H2Found { path: PathBuf::from(p), skipped });
    }
    let binary = format!("h2{}", std::env::consts::EXE_SUFFIX);
    // `current_exe` on macOS is the path the editor was run as: a symlink's
    // own folder, not its target's.
    let resolved = exe.and_then(|e| std::fs::canonicalize(e).ok());
    let beside: Vec<PathBuf> = [resolved.as_deref(), exe]
        .into_iter()
        .flatten()
        .filter_map(Path::parent)
        .map(|d| d.join(&binary))
        .collect();
    for path in beside {
        if usable(&path, &mut skipped) {
            return Some(H2Found { path, skipped });
        }
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")));
    if let Some(path) = cargo_home.map(|c| c.join("bin").join(&binary))
        && usable(&path, &mut skipped)
    {
        return Some(H2Found { path, skipped });
    }
    if let Some(list) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&list) {
            let path = d.join(&binary);
            if usable(&path, &mut skipped) {
                return Some(H2Found { path, skipped });
            }
        }
    }
    // The lab host's copy, which only a Mac has.
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let path = home.join("Library/Caches/h2recomp/lab/bin/h2");
    usable(&path, &mut skipped).then_some(H2Found { path, skipped })
}

/// The open disc image, or the extracted disc containing the open maps.
pub(crate) fn source_disc(source: &editor_core::MapSource) -> Option<PathBuf> {
    crate::app::halo2_disc::source_disc(source)
}

/// Whether `level` is the main menu (`mainmenu`), a level Studio starts
/// for the menu's flythrough: the game's own menu start loads its play
/// copy (`boot::level_boot::main_menu_request`), it has no player to place,
/// and its menu is the level (`world_cut::on_main_menu`).
pub fn is_main_menu(level: &str) -> bool {
    boot::level_boot::names_main_menu(level)
}

/// A disc level keeps its filename. Otherwise use the scenario basename
/// the game opens. Store levels include the game prefix in this basename
/// (`halo3_guardian`, from `sandbox::StoreLevel::open_scenario`).
fn served_stem(level: &boot::level_boot::Request, levels: &[boot::level_boot::DiscLevel]) -> String {
    if levels.iter().any(|l| l.name.eq_ignore_ascii_case(&level.name)) {
        return level.name.clone();
    }
    match level.scenario.rsplit('\\').next() {
        Some(base) if !base.is_empty() && !base.eq_ignore_ascii_case(&level.name) => base.to_owned(),
        _ => level.name.clone(),
    }
}

/// The play copy `write_launch_copy` wrote into `dir` for `level`: the
/// file its marker names, else the level's own name.
pub(super) fn launch_copy(dir: &Path, level: &str) -> PathBuf {
    let marked = std::fs::read_to_string(dir.join("studio-package-map")).ok();
    let stem = marked.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(level);
    dir.join(format!("{stem}.map"))
}

/// Write the override under the file name `h2 play --level` will request.
/// A package's served name is the document name. Its cache may still
/// identify a launchable level after a rename. The copy is marked as the
/// directory's exact map (`workspace::serve::mark_preview_map`), so the
/// game serves it without the package set's per-map items.
pub(super) fn write_launch_copy(
    session: &scenario_edit::Session,
    disc: &Path,
    data: &Path,
    dir: &Path,
    variant: Option<&str>,
) -> Result<String, String> {
    prepare_map(session, disc, data, dir, variant, None, None).map(|(name, _)| name)
}

/// Apply and launch must agree on the installed level, including aliases.
pub(super) fn document_level(
    session: &scenario_edit::Session,
    disc: &Path,
    data: &Path,
) -> Result<Result<(boot::level_boot::Request, String), String>, String> {
    let document = session.map_name().ok_or("open a scenario first")?;
    let (cache, scenario) = session.source_identity().ok_or("no map source")?;
    find_launch_level(disc, data, document, cache, scenario)
}

/// Resolve the level before copying it. A store build must reach the game's
/// own level backend, so it never creates or inherits a map override.
pub(super) fn prepare_map(
    session: &scenario_edit::Session,
    disc: &Path,
    data: &Path,
    dir: &Path,
    variant: Option<&str>,
    sandbox: Option<(&crate::App, &super::setup::Sandbox)>,
    ready: Option<super::warm_copy::Ready>,
) -> Result<(String, bool), String> {
    let document = session.map_name().ok_or("open a scenario first")?;
    let (level, stem) = match document_level(session, disc, data)? {
        Ok((mut level, stem)) => {
            if let Some(text) = variant {
                level.set_variant(text).map_err(|e| e.to_string())?;
            }
            if let Some((app, sandbox)) = sandbox
                && super::setup::preview::from_store(app, disc, data, &level.name, sandbox)?
            {
                return Ok((level.name, true));
            }
            place_copy(session, &stem, dir, ready)?;
            (level, stem)
        }
        Err(why) => {
            if sandbox.is_some() {
                return Err(format!("{document} needs Map native. {why}"));
            }
            let mut level = tags_launch(session, data, dir, document, ready).ok_or(why)?;
            if let Some(text) = variant {
                level.set_variant(text).map_err(|e| e.to_string())?;
            }
            (level, document.to_owned())
        }
    };
    if variant.is_some() {
        // Both game.start and simulations supply the actual launch record.
        // A walk's HUD toggle and the document's remembered mode are unrelated.
        let script = level
            .variant
            .as_ref()
            .and_then(|v| v.script.as_deref())
            .map(rules::Ir::decode)
            .transpose()
            .map_err(|e| e.to_string())?;
        if script.as_ref().is_some_and(boot::rules_header::asks_superbounce) {
            install_pogo(&dir.join(format!("{stem}.map")), &stem)
                .map_err(|e| format!("preparing the Pogo kit for {stem}: {e}"))?;
        }
    }
    // The game plays this file as written: the package set's rewrite, which
    // runs over every map the game serves (the override included), leaves it
    // alone, so the game's header checksum and tag index are the copy's and
    // the edits Studio sends are for the image that runs.
    workspace::serve::mark_preview_map(dir, &stem)
        .map_err(|e| format!("marking the play copy {stem}: {e}"))?;
    Ok((level.name, false))
}

/// Add just the baked kit over the edited play copy. The scenario writer
/// appends flag areas outside the cache, so keep them outside the rebuild.
fn install_pogo(file: &Path, name: &str) -> Result<(), String> {
    use scenario_edit::marker_view::game_markers::record::tail_len;
    use std::io::Cursor;
    use workspace::pogo_kit::installed;

    let copy = std::fs::read(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    let tail = tail_len(&mut Cursor::new(&copy), copy.len() as u64) as usize;
    let (base, areas) = copy.split_at(copy.len() - tail);
    if installed(base) {
        return Ok(());
    }
    let scope = workspace::scope_of_bytes(base).ok_or("cannot read the play copy's header")?;
    let package = workspace::pogo_kit::PogoKit::BAKED.package()?;
    let (mut built, _) = workspace::build_map(base, &[package], &workspace::Target { name, scope })?;
    if !installed(&built) {
        return Err("the play copy does not contain all three Pogo looks and their camera".into());
    }
    built.extend_from_slice(areas);
    content::store::write_atomic(file, &built).map_err(|e| format!("writing {}: {e}", file.display()))
}

/// A level that is not the disc's or an installed campaign's (a map made
/// in Studio, a derived package's sources, a loose scenario) opens from its
/// tags as they are: the play copy, edits included, is written under the
/// document's own name in `dir` (the game's map override), and the game
/// resolves that name from the copy's header
/// (`level_boot::tags_request`). No package is built. `None` when the copy's
/// header is not a campaign or multiplayer map. The copy goes to a probe
/// folder first, so a refused level leaves the running copy alone.
fn tags_launch(
    session: &scenario_edit::Session,
    data: &Path,
    dir: &Path,
    document: &str,
    ready: Option<super::warm_copy::Ready>,
) -> Option<boot::level_boot::Request> {
    let probe = dir.join(".tags-probe");
    let file = place_copy(session, document, &probe, ready).ok()?;
    let level = boot::level_boot::tags_request(Some(&probe), Some(data), document, Default::default());
    let target = dir.join(format!("{document}.map"));
    let moved = level.filter(|_| std::fs::create_dir_all(dir).is_ok() && std::fs::rename(&file, &target).is_ok());
    let _ = std::fs::remove_dir_all(&probe);
    if moved.is_some() {
        *last_copy() = Some(target);
    }
    moved
}

/// Prefer the name the document was opened with. For a renamed file, both
/// identities in the header must agree if both identify a launchable level.
/// A level that is not the disc's or an installed campaign's is kept apart
/// (the inner `Err`, with its reason) from a disc that cannot answer or two
/// levels that disagree (the outer `Err`).
fn find_launch_level(
    disc: &Path,
    data: &Path,
    document: &str,
    cache: &str,
    scenario: &str,
) -> Result<Result<(boot::level_boot::Request, String), String>, String> {
    let levels = boot::level_boot::launch_levels(disc)
        .map_err(|e| format!("cannot read the disc at {}: {e:#}", disc.display()))?;
    if levels.is_empty() {
        return Err(format!(
            "the disc at {} has no campaign or multiplayer maps, so {document} cannot start from it. \
             Open the disc image or its extracted maps folder, or set H2_DISC",
            disc.display()
        ));
    }
    let names = [document, cache, scenario];
    let mut reason = String::new();
    let mut level: Option<boot::level_boot::Request> = None;
    for (i, name) in names.iter().copied().enumerate() {
        if name.is_empty() || names[..i].iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            continue;
        }
        let name = boot::level_boot::editor_level_name(&levels, name);
        match boot::level_boot::resolve_from(disc, &levels, Some(data), &name, Default::default()) {
            Ok(request) => {
                if let Some(other) = &level
                    && !request.name.eq_ignore_ascii_case(&other.name)
                {
                    return Err(format!(
                        "{document} identifies two launch levels ({} and {}). \
                         Open the intended level from the game's map list.",
                        other.name, request.name
                    ));
                }
                level = Some(request);
                if i == 0 {
                    break;
                }
            }
            Err(e) if reason.is_empty() => {
                // The error's own list of levels is long; the count says the
                // disc was read.
                reason = format!(
                    "{}; the disc at {} has {} levels",
                    e.to_string().lines().next().unwrap_or_default().trim_end_matches(['.', ':', ';']),
                    disc.display(),
                    levels.len()
                );
            }
            Err(_) => {}
        }
    }
    Ok(level.map(|level| {
        let stem = served_stem(&level, &levels);
        (level, stem)
    }).ok_or_else(|| {
        format!(
            "cannot launch {document} from the disc or an installed campaign ({reason}). \
             Choose a level from the game's map list or open a map from the disc."
        )
    }))
}

/// Write a play copy from the document, including its unsaved edits. Both
/// a launch override and a map.reload request use the same map writer. The
/// copy is transient, so it is not synced to disk.
pub(super) fn write_copy(
    session: &scenario_edit::Session,
    level: &str,
    dir: &Path,
) -> Result<PathBuf, String> {
    place_copy(session, level, dir, None)
}

fn place_copy(
    session: &scenario_edit::Session,
    level: &str,
    dir: &Path,
    ready: Option<super::warm_copy::Ready>,
) -> Result<PathBuf, String> {
    let name = Path::new(level).file_name().ok_or("missing map name")?;
    let name = name.to_str().ok_or("invalid map name")?.trim_end_matches(".map");
    let file = dir.join(format!("{name}.map"));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Some(copy) = ready {
        let source = session.source().ok_or("no map source")?;
        if let Ok(existing) = file.canonicalize()
            && source.path.canonicalize().is_ok_and(|p| p == existing)
        {
            return Err("Refusing to replace the source map with the play copy".into());
        }
        copy.publish(&file)?;
        *last_copy() = Some(file.clone());
        return Ok(file);
    }
    let scenario = session.scenario().ok_or("open a scenario first")?;
    let last = last_copy().clone();
    scenario_edit::save::PreviewSnapshot::new(scenario)
        .write_like(session.source().ok_or("no map source")?, &file, last.as_deref())
        .map_err(|e| format!("writing {}: {e}", file.display()))?;
    *last_copy() = Some(file.clone());
    Ok(file)
}

/// The play copy this Studio wrote last. The next one shares the blocks they
/// have in common on the disk: a level from a disc or the store has no map
/// file of its own to share them with.
pub(super) fn last_copy() -> std::sync::MutexGuard<'static, Option<PathBuf>> {
    static LAST: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}

/// What to start.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub h2: PathBuf,
    pub disc: PathBuf,
    pub data: PathBuf,
    /// The level, by its map file name (`ascension`, `03a_oldmombasa`).
    pub level: String,
    /// Qualify the argument only. The override, map identity and Forge
    /// variant still use the bare filename.
    pub disc_level: bool,
    /// The agent socket the game opens.
    pub socket: PathBuf,
    /// A directory holding `<level>.map`, the editor's bytes.
    pub map_dir: Option<PathBuf>,
    /// `--editor`: the game Studio holds, with no window of its own
    /// (docs/apps/studio/game-view.md, "Own mode").
    pub editor: bool,
    pub variant_file: Option<PathBuf>,
    pub sandbox: Option<super::setup::Sandbox>,
    /// `--bots N --bot-difficulty X`: Clankers in the editor-mode game,
    /// each a phantom peer of the loopback System Link lobby it then hosts
    /// (docs/apps/studio/game-view.md, "Bots"). Only with `editor`.
    pub bots: Option<boot::editor_bots::Request>,
    /// Simulation host pacing (`h2 play --speed`). At 1 the default
    /// pacing applies. The game always steps at its usual tick length.
    pub sim_speed: u8,
    /// `--forge`: the editor-mode level boots as a Forge session
    /// (docs/apps/studio/game-view.md, "Forge in the own game").
    pub forge: bool,
    /// `--map-variant`: the `.h2mapvariant` the Forge session opens with.
    pub map_variant_file: Option<PathBuf>,
    /// `--editor-size WxH`: the size of the World view the picture fills,
    /// in pixels (only with `editor`).
    pub size: Option<[u32; 2]>,
    /// `--editor-hold`: the game pauses as its level loads, before the World
    /// is told it runs (docs/apps/studio/game-view.md, "Own mode"). Only
    /// with `editor`.
    pub hold: bool,
    /// `--editor-view`: the camera a held game draws its first frame from,
    /// sent as `render.view` params. Only with `editor` and `hold`.
    pub editor_view: Option<super::camera::Pose>,
    /// A campaign test with AI and cinematic presentation suppressed.
    pub walkthrough: bool,
    /// `--mission`: the campaign mission whose settings the level plays on
    /// ([`write_mission`]). Only with `editor`.
    pub mission_file: Option<PathBuf>,
    /// The game plays its sound: the light engine's `--no-audio` is left
    /// off (the View menu's "Game audio", `Pairing::game_audio`).
    pub audio: bool,
    /// A film to replay in place of the level: `h2 theater play <film>
    /// --editor`, the film's game on its own map
    /// (docs/apps/studio/films.md, "The film player").
    pub film: Option<PathBuf>,
    /// The level is the original Xbox's file, and nothing of ours is on
    /// ([`ORIGINAL_SETS`], [`ORIGINAL_OFF`];
    /// docs/apps/studio/xbox-export.md, "Play it as the original has it").
    pub original: bool,
    /// `--variant`: a game type as it is on the disc.
    pub stock_variant: Option<&'static str>,
}

/// The settings the original's own picture is, for its one run: each is what
/// `h2` calls the game's own. `scripts/xbox-boot-check.sh` has them and
/// [`ORIGINAL_OFF`] too: change both together.
pub const ORIGINAL_SETS: [&str; 8] = [
    "graphics.preset=retail",
    "graphics.lighting=retail",
    "graphics.clouds=off",
    "graphics.fov=70",
    "graphics.lod_distance=retail",
    "graphics.hud_position=centered",
    "graphics.fps=30",
    "game.sandbox=native",
];
/// What this build adds to a multiplayer game by itself, switched off for it
/// (`H2_FEATURES`, docs/runtime/switches.md).
pub const ORIGINAL_OFF: &str =
    "-rules,-game-variants,-pogo,-superbounce,-superbounce-assist,-match-time-of-day,-medal-announcer";

/// Use the game's existing run-scoped axis settings when they can describe
/// the whole mix. A source from a local package needs the full-ID override.
fn sandbox_args(sandbox: &super::setup::Sandbox) -> Vec<String> {
    use vfs::level_map::Mix;

    if Mix::is_mix(sandbox.id()) {
        let mix = sandbox.mix();
        let axes = mix.axes();
        if axes.iter().all(|(_, id)| matches!(*id, "native" | "halo1" | "halo2" | "halo3" | "campaign-evolved")) {
            return boot::setting_defs::SANDBOX_ALL.into_iter().zip(axes)
                .flat_map(|(setting, (_, id))| ["--set".to_owned(), format!("{}={id}", setting.key)])
                .collect();
        }
    }
    vec!["--set".to_owned(), format!("game.sandbox={}", sandbox.id())]
}

impl Launch {
    /// The program, its arguments and the environment it adds.
    pub fn command(&self) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
        if let Some(film) = &self.film {
            return self.film_command(film);
        }
        let mut args = vec![
            "play".to_owned(),
            self.disc.display().to_string(),
            "--data".to_owned(),
            self.data.display().to_string(),
            "--level".to_owned(),
            if self.disc_level { format!("halo2/{}", self.level) } else { self.level.clone() },
            "--title".to_owned(),
            format!("Halo 2 - {} (h2studio)", self.level),
        ];
        if self.editor {
            // The World is the game's picture: the game presents at the
            // window's rate, not the player's Frame Rate setting (30 by
            // default, the game's own), so a camera move in the World is as
            // smooth as Studio's own drawing. For this run only.
            if self.original {
                args.extend(ORIGINAL_SETS.iter().flat_map(|set| ["--set".to_owned(), (*set).to_owned()]));
            } else {
                if let Some(sandbox) = &self.sandbox {
                    args.extend(sandbox_args(sandbox));
                }
                let fps = editor_fps(super::picture::display_hz());
                args.extend(["--set".to_owned(), format!("graphics.fps={fps}")]);
            }
            args.push("--editor".to_owned());
            // The light engine (docs/apps/studio/game-view.md, "The one
            // session"): the tool reads the picture and the meters, so no
            // audio device is opened; the picture is the World view's size.
            // Studio's "Game audio" setting (default off) opens the device.
            if !self.audio {
                args.push("--no-audio".to_owned());
            }
            if let Some([w, h]) = self.size {
                args.extend(["--editor-size".to_owned(), format!("{w}x{h}")]);
            }
            if self.hold {
                args.push("--editor-hold".to_owned());
                if let Some(pose) = self.editor_view {
                    args.extend(["--editor-view".to_owned(), pose.params().to_string()]);
                }
            }
            if self.walkthrough {
                args.push("--editor-walkthrough".to_owned());
            }
            if let Some(path) = &self.mission_file {
                args.extend(["--mission".to_owned(), path.display().to_string()]);
            }
        }
        if let Some(path) = &self.variant_file {
            args.extend(["--game-variant".to_owned(), path.display().to_string()]);
        }
        if let Some(name) = self.stock_variant {
            args.extend(["--variant".to_owned(), name.to_owned()]);
        }
        if let Some(bots) = self.bots.filter(|_| self.editor) {
            args.extend([
                "--bots".to_owned(),
                bots.count.to_string(),
                "--bot-difficulty".to_owned(),
                bots.difficulty.name().to_owned(),
            ]);
            if self.sim_speed != 1 {
                args.extend(["--speed".to_owned(), self.sim_speed.to_string()]);
            }
        }
        if self.forge {
            args.push("--forge".to_owned());
            if let Some(path) = &self.map_variant_file {
                args.extend(["--map-variant".to_owned(), path.display().to_string()]);
            }
        }
        let mut env = vec![(
            agent_proto::ENV.to_owned(),
            self.socket.display().to_string(),
        )];
        if let Some(d) = &self.map_dir {
            env.push(("H2_MAP_DIR".to_owned(), d.display().to_string()));
        }
        if self.original {
            // What the person has switched off stays off.
            let theirs = std::env::var("H2_FEATURES").ok().filter(|v| !v.trim().is_empty());
            env.push(("H2_FEATURES".to_owned(), theirs.into_iter().chain([ORIGINAL_OFF.to_owned()]).collect::<Vec<_>>().join(",")));
        }
        if self.editor {
            // The game is Studio's: it ends when this process goes
            // (docs/apps/studio/game-view.md, "Own mode").
            env.push((agent_proto::editor::PARENT_ENV.to_owned(), std::process::id().to_string()));
            // A silent game has no device to keep fed, and only sound on the
            // game's own time can be saved and put back: a cutscene's
            // playhead moves the game that way.
            if !self.audio {
                env.push(("H2_AUDIO_CLOCK".to_owned(), "logical".to_owned()));
            }
        }
        (self.h2.clone(), args, env)
    }

    /// `h2 theater play`: the film player in a window Studio holds. It plays
    /// the film from its game start (the film names its map) and answers
    /// `theater.*` and `render.picture.*` on the socket.
    fn film_command(&self, film: &Path) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
        let mut args = vec![
            "theater".to_owned(),
            "play".to_owned(),
            film.display().to_string(),
            "--disc".to_owned(),
            self.disc.display().to_string(),
            "--data".to_owned(),
            self.data.display().to_string(),
            "--socket".to_owned(),
            self.socket.display().to_string(),
        ];
        if self.editor {
            args.push("--editor".to_owned());
            if let Some([w, h]) = self.size {
                args.extend(["--editor-size".to_owned(), format!("{w}x{h}")]);
            }
        }
        let mut env = vec![(agent_proto::ENV.to_owned(), self.socket.display().to_string())];
        if self.editor {
            env.push((agent_proto::editor::PARENT_ENV.to_owned(), std::process::id().to_string()));
        }
        (self.h2.clone(), args, env)
    }

    /// The command as a shell line, for the log and for running by hand.
    pub fn shell_line(&self) -> String {
        let (prog, args, env) = self.command();
        let q = |s: &str| {
            if s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-=:+,".contains(c))
            {
                s.to_owned()
            } else {
                format!("'{}'", s.replace('\'', r"'\''"))
            }
        };
        let mut out: Vec<String> = env.iter().map(|(k, v)| format!("{k}={}", q(v))).collect();
        out.push(q(&prog.display().to_string()));
        out.extend(args.iter().map(|a| q(a)));
        out.join(" ")
    }

    pub fn spawn(&self, log: &Path) -> std::io::Result<OwnedChild> {
        self.spawn_inner(log, false)
    }

    /// Warm the renderer before a level is known. The first line on the
    /// pipe selects the level, the remaining bytes supply its opening view.
    pub(super) fn spawn_opening(&self, log: &Path) -> std::io::Result<OwnedChild> {
        debug_assert!(self.editor && self.hold && self.editor_view.is_none());
        let parked = Self { level: "-".into(), disc_level: false, ..self.clone() };
        parked.spawn_inner(log, true)
    }

    /// The `--set`s an `h2` older than Studio is started without
    /// (`play::h2_settings`), as far as its probe has answered.
    pub fn dropped_sets(&self) -> Vec<String> {
        let (prog, args, _) = self.command();
        let known = super::h2_settings::known(&prog, std::time::Duration::ZERO);
        super::h2_settings::fit(args, known.as_deref()).map(|(_, dropped)| dropped).unwrap_or_default()
    }

    fn spawn_inner(&self, log: &Path, opening: bool) -> std::io::Result<OwnedChild> {
        use std::io::Write;
        let (prog, args, env) = self.command();
        // A `--set` the found h2 doesn't know (one older than Studio) is
        // left out when the start can go without it, else refused in one
        // sentence (docs/apps/studio/game-view.md, "An h2 older than Studio").
        let known = if args.iter().any(|a| a == "--set") {
            super::h2_settings::known(&prog, super::h2_settings::PROBE_WAIT)
        } else {
            None
        };
        let (mut args, dropped) = super::h2_settings::fit(args, known.as_deref()).map_err(std::io::Error::other)?;
        if opening {
            args.extend(["--editor-view".into(), "-".into()]);
        }
        let mut out = std::fs::File::create(log)?;
        for set in &dropped {
            writeln!(out, "studio: {} It starts without {set}; rebuild h2 to have it.", super::h2_settings::older(set.split('=').next().unwrap_or(set)))?;
        }
        let err = out.try_clone()?;
        std::process::Command::new(super::running_copy::of(&prog)?)
            .args(args)
            // A store-built sandbox must reach the level backend even when
            // the parent inherited an override. Explicit copies follow.
            .env_remove("H2_MAP_DIR")
            .envs(env)
            .stdin(if opening { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .stdout(out)
            .stderr(err)
            .spawn()
            .map(OwnedChild::from)
    }
}

/// A game Studio started. It is the editor's: dropping it (Studio quits,
/// the game is stopped or replaced) kills and reaps the process, and the
/// game watches for Studio's own end ([`agent_proto::editor::PARENT_ENV`])
/// for a quit that never drops it.
#[derive(Debug)]
pub struct OwnedChild(pub std::process::Child, pub(super) Option<tempfile::TempDir>);

impl From<std::process::Child> for OwnedChild {
    fn from(child: std::process::Child) -> Self {
        OwnedChild(child, None)
    }
}

impl std::ops::Deref for OwnedChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for OwnedChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

/// Writes the variant text a launch starts with to `dir/preview.h2variant`:
/// the file `--game-variant` names.
pub fn write_variant(dir: &Path, text: &str) -> Result<PathBuf, String> {
    let path = dir.join("preview.h2variant");
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Writes the mission a launch plays to `dir/mission.toml`: the file
/// `--mission` names.
pub fn write_mission(dir: &Path, mission: &content::campaign_list::LevelInfo) -> Result<PathBuf, String> {
    let text = mission.to_text().map_err(|e| e.to_string())?;
    let path = dir.join("mission.toml");
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Why a launched engine went to its main menu in place of its level, in
/// the editor's words, from the engine's log: the level boot's line
/// (`level boot: <map> activated (mode N), not the requested level`,
/// docs/apps/app/level-boot.md, "What a run says"). `None` when the log
/// has no such line.
pub fn menu_reason(log: &Path) -> Option<String> {
    let text = std::fs::read_to_string(log).ok()?;
    menu_reason_in(&text)
}

pub(super) fn menu_reason_in(log: &str) -> Option<String> {
    let line = log.lines().rev().find(|l| l.contains("not the requested level"))?;
    Some(if line.contains("host data write") {
        "the engine could not write its data, most likely because the disk is full, so the level did not load".to_owned()
    } else {
        "the engine could not load the level and went to its main menu".to_owned()
    })
}

/// The editor's scratch for a launch: `$TMPDIR/h2studio-play-<pid>`. It goes
/// with Studio ([`ScratchGuard`]), or at the next one's start when this one
/// was killed (`host_dirs::tidy::studio_temp`).
/// Tests that launch games side by side in one process each have their own.
pub fn scratch() -> PathBuf {
    let name = format!("h2studio-play-{}", std::process::id());
    #[cfg(test)]
    let name = match std::thread::current().name() {
        Some(test) => format!("{name}-{}", test.replace("::", "-")),
        None => name,
    };
    std::env::temp_dir().join(name)
}

/// Removes [`scratch`] when it drops. Studio's `main` holds it outside all
/// that plays from the folder.
pub struct ScratchGuard;

impl Drop for ScratchGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(scratch());
    }
}

/// How many games' logs [`log_dir`] keeps.
pub const LOGS_KEPT: usize = 20;

/// Where the games Studio starts write their logs: `<data>/logs/preview`,
/// beside the `logs/play` of a windowed `h2 play`.
pub fn log_dir(data: &Path) -> PathBuf {
    data.join("logs").join("preview")
}

/// The log of launch `n` of this Studio, `<unix>-<pid>-<n>.log` with the time
/// Studio first asked. The same launch has the same path however often it is
/// asked: a renderer warmed before its level is known keeps writing to the
/// file the launch then reads (`play::warm_copy`).
pub fn log_file(data: &Path, n: u32) -> PathBuf {
    static STARTED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let started = *STARTED.get_or_init(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    });
    log_dir(data).join(format!("{started}-{}-{n}.log", std::process::id()))
}

/// The log of launch `n`, its directory made and the oldest logs past
/// [`LOGS_KEPT`] (this one counted) removed.
pub fn new_log(data: &Path, n: u32) -> std::io::Result<PathBuf> {
    let log = log_file(data, n);
    let dir = log_dir(data);
    std::fs::create_dir_all(&dir)?;
    prune_logs(&dir, &log, LOGS_KEPT);
    Ok(log)
}

/// Leaves the newest `keep` logs in `dir`, `current` among them whether or
/// not it is written yet. Files of any other name are left alone.
fn prune_logs(dir: &Path, current: &Path, keep: usize) {
    let mut logs: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p != current && p.extension().is_some_and(|e| e == "log"))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    logs.sort_by(|a, b| b.cmp(a));
    for (_, old) in logs.into_iter().skip(keep.saturating_sub(1)) {
        let _ = std::fs::remove_file(old);
    }
}

/// The socket a launched game opens: in the agent's cache directory, where
/// [`discover`] finds it (Unix socket paths must stay short, and
/// `$TMPDIR` differs between sessions).
pub fn socket_for_launch(n: u32) -> PathBuf {
    agent_proto::cache_dir().join(format!("editor-{}-{n}.sock", std::process::id()))
}

/// Agent sockets worth offering: `$H2_AGENT`, the default socket, and
/// every socket file in the agent's cache directory, the existing ones
/// first and without repeats.
pub fn discover() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    // Headless runs look only in their own empty directory.
    if let Some(dir) = super::pair::isolated() {
        return sockets_in(dir);
    }
    let mut add = |p: PathBuf| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    if let Some(v) = std::env::var_os(agent_proto::ENV).filter(|v| !v.is_empty()) {
        add(PathBuf::from(v));
    }
    add(agent_proto::default_socket());
    for p in sockets_in(&agent_proto::cache_dir()) {
        add(p);
    }
    out.sort_by_key(|p| !is_socket(p));
    out
}

/// Socket files directly in `dir`, by name.
pub fn sockets_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_socket(p))
        .collect();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn find_h2_takes_the_binary_beside_the_editor() {
        if std::env::var_os("H2_BIN").is_some_and(|v| !v.is_empty()) {
            return; // $H2_BIN wins over the editor's directory
        }
        let dir = tempfile::tempdir().unwrap();
        let h2 = dir.path().join(format!("h2{}", std::env::consts::EXE_SUFFIX));
        let exe = dir.path().join(format!("h2studio{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&h2, b"").unwrap();
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(super::find_h2_from(None, Some(&exe)), Some(h2.canonicalize().unwrap()));
        let given = dir.path().join("named-h2");
        assert_eq!(super::find_h2_from(Some(&given), Some(&exe)), Some(given));
    }

    /// A symlinked editor (`~/.cargo/bin/h2studio` into a checkout's
    /// `target/release`) runs the `h2` built beside the file it points to,
    /// not a dangling or stale `h2` beside the link.
    #[cfg(unix)]
    #[test]
    fn find_h2_follows_a_symlinked_editor_to_its_build() {
        if std::env::var_os("H2_BIN").is_some_and(|v| !v.is_empty()) {
            return; // $H2_BIN wins over the editor's directory
        }
        let dir = std::env::temp_dir().join(format!("h2-find-link-{}", std::process::id()));
        let (build, bin) = (dir.join("target/release"), dir.join("bin"));
        std::fs::create_dir_all(&build).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(build.join("h2studio"), b"").unwrap();
        std::fs::write(build.join("h2"), b"").unwrap();
        std::os::unix::fs::symlink(build.join("h2studio"), bin.join("h2studio")).unwrap();
        std::os::unix::fs::symlink(dir.join("gone/h2"), bin.join("h2")).unwrap();
        let found = super::find_h2_from(None, Some(&bin.join("h2studio")));
        assert_eq!(found, Some(std::fs::canonicalize(build.join("h2")).unwrap()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A dangling `h2` beside the editor is named as skipped, not found.
    #[cfg(unix)]
    #[test]
    fn a_dangling_h2_is_skipped_and_named() {
        if std::env::var_os("H2_BIN").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let dir = std::env::temp_dir().join(format!("h2-find-dangling-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("h2studio"), b"").unwrap();
        let link = dir.join("h2");
        std::os::unix::fs::symlink(dir.join("gone/h2"), &link).unwrap();
        let found = super::locate_h2_from(None, Some(&dir.join("h2studio")));
        // Whatever else the machine has, the dangling link is never the answer.
        if let Some(f) = &found {
            assert_ne!(f.path, link);
            assert!(f.skipped.contains(&link), "{f:?}");
        }
        assert!(super::skipped_line(&link).contains(&link.display().to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_level_that_fell_back_to_the_menu_is_said_in_the_editors_words() {
        let log = "INFO level_boot: requesting coagulation slayer\n\
                   level boot: mainmenu activated (mode 3), not the requested level\n";
        let why = menu_reason_in(log).unwrap();
        assert!(why.contains("could not load the level") && !why.contains("mode 3"), "{why}");
        let full = "level boot: mainmenu activated (mode 3), not the requested level; 2 host data write(s) failed (a full disk?), so the level's load most likely failed";
        assert!(menu_reason_in(full).unwrap().contains("disk is full"));
        assert_eq!(menu_reason_in("INFO level_boot: coagulation loaded at present 5"), None);
    }

    use super::*;
    use crate::play::testing::Temp;

    #[test]
    fn superbounce_start_and_simulation_put_pogo_on_the_edited_copy_only() {
        use crate::app::{Action, App};
        use crate::play::{Play, mode, pair::Request};
        use scenario_edit::marker_view::game_markers::Area;
        use scenario_edit::{BlockKind, Command, MapSource, Session, Value};

        let t = Temp::new("pogo-launch");
        let disc = t.0.join("disc");
        let source = disc.join("maps/court.map");
        let dir = t.0.join("override");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        let original = content_kit::fixture::fixture(0);
        std::fs::write(&source, &original).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(source.clone()));
        let flags = BlockKind::NetgameFlags;
        let at = [5.0, 6.0, 7.0];
        app.session.add_entry(flags, None).unwrap();
        app.session.apply(Command::set(flags, 0, "position", Value::Vec3(at))).unwrap();
        let area = Area::radius(3.0);
        app.session.apply(Command::area(0, Some(area.clone()))).unwrap();

        app.pairing.published = Some(serde_json::json!({"state": "none"}));
        app.pairing.link = Some(std::sync::Arc::new(Play::new().link_view(&app)));
        crate::api::Api::new()
            .call(&mut app, "game.start", serde_json::json!({"script": "superbounce"}))
            .unwrap();
        let Some(Request::StartOwnVariant(start)) = app.pairing.requests.pop() else {
            panic!("expected game.start to queue the script");
        };
        app.pairing.bots_next = Some(3);
        crate::api::game_link::launch_variant(&mut app, Some(mode::SUPERBOUNCE)).unwrap();
        let Some(Request::LaunchSimulation { variant: Some(sim), .. }) = app.pairing.requests.pop() else {
            panic!("expected a simulation launch");
        };

        let prepare = |variant: Option<&str>| {
            write_launch_copy(&app.session, &disc, &t.0, &dir, variant).unwrap()
        };
        let file = dir.join("court.map");
        for text in [&start, &sim] {
            assert_eq!(prepare(Some(text.as_str())), "court");
            assert_eq!(std::fs::read_to_string(dir.join("studio-package-map")).unwrap(), "court");
            assert!(workspace::pogo_kit::installed(&std::fs::read(&file).unwrap()));
            let mut copy = Session::new();
            copy.open(MapSource::file(&file)).unwrap();
            let scenario = copy.scenario().unwrap();
            assert_eq!(scenario.get(flags, 0, "position").unwrap().as_vec3(), Some(at));
            assert_eq!(scenario.area(0), Some(&area));
            assert!(app.session.is_dirty());
            assert!(std::fs::read(&source).unwrap() == original);
        }

        // A previous launch and the remembered mode must not affect another variant.
        let slayer = mode::Mode::GameType("slayer".into()).variant_text().unwrap().unwrap();
        let plain = write_copy(&app.session, "court", &t.0.join("plain")).unwrap();
        for variant in [Some(slayer.as_str()), None] {
            prepare(variant);
            assert!(std::fs::read(&file).unwrap() == std::fs::read(&plain).unwrap());
        }
    }

    #[test]
    fn superbounce_leaves_an_existing_pogo_kit_byte_identical() {
        let t = Temp::new("pogo-held");
        let file = t.0.join("court.map");
        let original = content_kit::fixture::kitted().bytes;
        std::fs::write(&file, &original).unwrap();
        install_pogo(&file, "court").unwrap();
        assert!(std::fs::read(file).unwrap() == original);
    }

    #[test]
    fn superbounce_refuses_a_map_that_cannot_hold_the_kit() {
        let t = Temp::new("pogo-refused");
        let disc = t.0.join("disc");
        let dir = t.0.join("override");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        let source = disc.join("maps/example.map");
        std::fs::copy(t.map("example"), &source).unwrap();
        let mut session = scenario_edit::Session::new();
        session.open(scenario_edit::MapSource::file(source)).unwrap();
        let text = crate::play::mode::Mode::Script("superbounce".into()).variant_text().unwrap();
        let why = write_launch_copy(&session, &disc, &t.0, &dir, text.as_deref()).unwrap_err();
        assert!(why.contains("Pogo kit for example"), "{why}");
        assert!(!dir.join("studio-package-map").exists());
    }

    #[test]
    fn the_open_maps_can_supply_the_extracted_disc_root() {
        let t = Temp::new("extracted-root");
        let maps = t.0.join("Maps");
        std::fs::create_dir(&maps).unwrap();
        let folder = editor_core::MapSource::Folder(maps.clone());
        let loose = editor_core::MapSource::Loose(maps.join("invented.map"));
        assert_eq!(source_disc(&folder), None);
        std::fs::write(t.0.join("DEFAULT.XBE"), b"invented").unwrap();
        assert_eq!(source_disc(&folder), Some(t.0.clone()));
        assert_eq!(source_disc(&loose), Some(t.0.clone()));
    }

    #[test]
    fn disc_zanzibar_and_imported_zanzibar_keep_their_own_source() {
        let t = Temp::new("zanzibar-collision");
        let disc = t.0.join("disc");
        let maps = disc.join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        std::fs::copy(t.map("source"), maps.join("zanzibar.map")).unwrap();
        let imported = t.0.join("tags/halo3/levels");
        std::fs::create_dir_all(&imported).unwrap();
        std::fs::write(imported.join("zanzibar.toml"), r#"
stem = "zanzibar"
kind = "multiplayer"
source = "disc"
sandbox = "halo2"
scenario = 'scnr:halo3\levels\multi\zanzibar\zanzibar'
"#).unwrap();
        // This is intentionally ambiguous for a human typing a bare name.
        let why = boot::level_boot::resolve_in(&disc, Some(&t.0), "zanzibar", Default::default()).unwrap_err();
        assert!(why.to_string().contains("halo2/zanzibar"), "{why}");
        for name in ["zanzibar", "halo3_zanzibar"] {
            let (request, stem) = find_launch_level(&disc, &t.0, name, "", "").unwrap().unwrap();
            assert_eq!(request.name, name);
            assert_eq!(stem, name);
        }
    }

    #[test]
    fn a_derived_launch_uses_the_resolved_level_for_the_override() {
        let t = Temp::new("derived-launch");
        let maps = t.0.join("disc/maps");
        std::fs::create_dir_all(&maps).unwrap();
        let source = t.map("anchor");
        let mut cache = scenario_edit::MapSource::file(&source);
        cache.bytes = Some(std::fs::read(&source).unwrap().into());
        let mut session = scenario_edit::Session::new();
        session
            .open_derived(cache, "renamed", Some("my-package".into()), "")
            .unwrap();
        let dir = t.0.join("override");
        let prepare = || write_launch_copy(&session, &t.0.join("disc"), &t.0, &dir, None);

        std::fs::copy(&source, maps.join("Fixture.map")).unwrap();
        assert_eq!(prepare().unwrap(), "Fixture");
        assert!(dir.join("Fixture.map").is_file());
        // The play copy is marked exact: the game's package rewrite leaves it as written.
        assert_eq!(std::fs::read_to_string(dir.join("studio-package-map")).unwrap(), "Fixture");
        assert!(!dir.join("renamed.map").exists());

        // A launchable package identity wins over the name in its cache.
        std::fs::copy(&source, maps.join("renamed.map")).unwrap();
        assert_eq!(prepare().unwrap(), "renamed");
        assert!(dir.join("renamed.map").is_file());
        assert_eq!(std::fs::read_to_string(dir.join("studio-package-map")).unwrap(), "renamed");
    }

    #[test]
    fn a_package_preview_serves_the_built_file_from_its_own_override() {
        let t = Temp::new("package-launch");
        let disc = t.0.join("disc");
        let maps = disc.join("maps");
        std::fs::create_dir_all(&maps).unwrap();
        std::fs::copy(t.map("base"), maps.join("Fixture.map")).unwrap();
        let preview = PackageMap::new("fixture").unwrap();
        let built = scenario_edit::fixture::fixture_with_volumes();
        std::fs::write(preview.dir().join("fixture.map"), &built).unwrap();
        let level = preview.launch_level(&disc, &t.0, |_, _| Ok(())).unwrap();
        assert_eq!(level, "Fixture");
        assert_eq!(std::fs::read(preview.dir().join(format!("{level}.map"))).unwrap(), built);
        let second = PackageMap::new("fixture").unwrap();
        assert_ne!(preview.dir(), second.dir());
        assert!(second.launch_level(&disc, &t.0, |_, _| Ok(())).is_err());
        assert!(PackageMap::new("../fixture").is_err());
    }

    #[test]
    fn a_renamed_map_can_resolve_by_its_cache_scenario() {
        let t = Temp::new("scenario-launch");
        let maps = t.0.join("disc/maps");
        std::fs::create_dir_all(&maps).unwrap();
        let mut bytes = scenario_edit::fixture::fixture();
        let scenario = br"levels\invented\district";
        bytes[0x1bc..0x1bc + scenario.len()].copy_from_slice(scenario);
        std::fs::write(maps.join("slot.map"), &bytes).unwrap();
        let source = t.0.join("private-edit.map");
        std::fs::write(&source, &bytes).unwrap();
        let mut session = scenario_edit::Session::new();
        session.open(scenario_edit::MapSource::file(source)).unwrap();

        let dir = t.0.join("override");
        let name = write_launch_copy(&session, &t.0.join("disc"), &t.0, &dir, None).unwrap();
        assert_eq!(name, "slot");
        assert!(dir.join("slot.map").is_file());

        let preview = PackageMap::new("renamed").unwrap();
        std::fs::write(preview.dir().join("renamed.map"), &bytes).unwrap();
        assert_eq!(preview.launch_level(&t.0.join("disc"), &t.0, |_, _| Ok(())).unwrap(), "slot");
        assert!(!preview.dir().join("renamed.map").exists());
        assert_eq!(std::fs::read(preview.dir().join("slot.map")).unwrap(), bytes);

        // The header's short name also exists as a different boot level.
        // Neither cache alias is strong enough to choose between them.
        std::fs::write(maps.join("fixture.map"), scenario_edit::fixture::fixture()).unwrap();
        let why = write_launch_copy(&session, &t.0.join("disc"), &t.0, &dir, None).unwrap_err();
        assert!(why.contains("two launch levels") && why.contains("slot") && why.contains("fixture"));
        assert!(!dir.join("fixture.map").exists());
    }

    /// The cinematic preview of the menu's flythrough: `mainmenu` (no
    /// campaign or multiplayer header) starts through the same launch path
    /// as a level. Its edited copy is the override's exact map, and the
    /// game is asked for `halo2/mainmenu`, which the level boot reads as
    /// the menu's own start.
    #[test]
    fn the_main_menu_launches_as_a_level_for_its_flythrough() {
        let t = Temp::new("main-menu-launch");
        let maps = t.0.join("disc/maps");
        std::fs::create_dir_all(&maps).unwrap();
        std::fs::write(maps.join("fixture.map"), scenario_edit::fixture::fixture()).unwrap();
        let mut menu = scenario_edit::fixture::fixture();
        menu[0x140..0x144].copy_from_slice(&2u32.to_le_bytes());
        let scenario = br"scenarios\ui\mainmenu\mainmenu";
        menu[0x1bc..0x2bc].fill(0);
        menu[0x1bc..0x1bc + scenario.len()].copy_from_slice(scenario);
        let source = maps.join("mainmenu.map");
        std::fs::write(&source, &menu).unwrap();
        let mut session = scenario_edit::Session::new();
        session.open(scenario_edit::MapSource::file(&source)).unwrap();

        let disc = t.0.join("disc");
        let (request, stem) = find_launch_level(&disc, &t.0, "mainmenu", "", "").unwrap().unwrap();
        assert!(request.is_main_menu(), "{request:?}");
        assert_eq!((request.scenario.as_str(), stem.as_str()), (r"scenarios\ui\mainmenu\mainmenu", "mainmenu"));
        let dir = t.0.join("override");
        assert_eq!(write_launch_copy(&session, &disc, &t.0, &dir, None).unwrap(), "mainmenu");
        assert!(dir.join("mainmenu.map").is_file());
        assert_eq!(std::fs::read_to_string(dir.join("studio-package-map")).unwrap(), "mainmenu");
        assert!(is_main_menu("mainmenu") && !is_main_menu("fixture"));

        let l = Launch {
            h2: "/h2".into(),
            disc: disc.clone(),
            data: t.0.clone(),
            level: "mainmenu".into(),
            disc_level: true,
            socket: "/c/editor-1-2.sock".into(),
            map_dir: Some(dir.clone()),
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: None,
            hold: true,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        let args = l.command().1;
        let level = args.windows(2).find(|w| w[0] == "--level").map(|w| w[1].clone()).unwrap();
        assert_eq!(level, "halo2/mainmenu");
        // The game's own resolution of that argument is the menu's start.
        let asked = boot::level_boot::resolve_in(&disc, Some(&t.0), &level, Default::default()).unwrap();
        assert_eq!(asked, request);
    }

    #[test]
    fn an_unlaunchable_map_leaves_the_play_copy_alone() {
        let t = Temp::new("unlaunchable");
        let disc = t.0.join("disc");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        let mut session = scenario_edit::Session::new();
        session
            .open(scenario_edit::MapSource::file(t.map("invented")))
            .unwrap();
        let dir = t.0.join("override");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("invented.map");
        std::fs::write(&path, b"running copy").unwrap();

        // An empty disc list is an error that names the disc, not a launch.
        let why = write_launch_copy(&session, &disc, &t.0, &dir, None).unwrap_err();
        assert!(
            why.contains(&disc.display().to_string()) && why.contains("no campaign or multiplayer maps"),
            "{why}"
        );
        assert_eq!(std::fs::read(path).unwrap(), b"running copy");
    }

    #[test]
    fn a_level_whose_header_names_no_scenario_is_not_a_tags_launch() {
        let t = Temp::new("tags-launch");
        let mut session = scenario_edit::Session::new();
        session.open(scenario_edit::MapSource::file(t.map("gapeland"))).unwrap();
        let dir = t.0.join("override");
        std::fs::create_dir(&dir).unwrap();
        // The invented map's header names no scenario, so the game could not
        // open it: refused, and the override folder stays empty.
        assert!(tags_launch(&session, &t.0, &dir, "gapeland", None).is_none());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn the_command_boots_the_level_with_the_agent_and_the_override() {
        let l = Launch {
            h2: "/home/u/.cargo/bin/h2".into(),
            disc: "/discs/halo 2.iso".into(),
            data: "/tmp/data".into(),
            level: "ascension".into(),
            disc_level: false,
            socket: "/c/editor-1-0.sock".into(),
            map_dir: Some("/tmp/play/maps".into()),
            editor: false,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: None,
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        let (prog, args, env) = l.command();
        assert_eq!(prog, PathBuf::from("/home/u/.cargo/bin/h2"));
        assert_eq!(
            args[..6],
            [
                "play",
                "/discs/halo 2.iso",
                "--data",
                "/tmp/data",
                "--level",
                "ascension"
            ]
        );
        assert!(env.contains(&("H2_AGENT".into(), "/c/editor-1-0.sock".into())));
        assert!(env.contains(&("H2_MAP_DIR".into(), "/tmp/play/maps".into())));
        let line = l.shell_line();
        assert!(
            line.starts_with(
                "H2_AGENT=/c/editor-1-0.sock H2_MAP_DIR=/tmp/play/maps /home/u/.cargo/bin/h2 play '/discs/halo 2.iso'"
            ),
            "{line}"
        );
        assert!(!args.iter().any(|a| a == "--editor"));
        assert!(!env.iter().any(|(k, _)| k == agent_proto::editor::PARENT_ENV), "a plain game is not ick's");
        let l = Launch { map_dir: None, ..l };
        assert!(!l.command().2.iter().any(|(k, _)| k == "H2_MAP_DIR"));
    }

    #[test]
    fn an_editor_launch_adds_the_flag_after_the_level_and_title() {
        let l = Launch {
            h2: "/h2".into(),
            disc: "/d.iso".into(),
            data: "/data".into(),
            level: "ascension".into(),
            disc_level: false,
            socket: "/c/editor-1-1.sock".into(),
            map_dir: None,
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: None,
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        let (_, args, env) = l.command();
        assert_eq!(args.last().map(String::as_str), Some("--no-audio"));
        assert_eq!(args.iter().filter(|a| *a == "--level").count(), 1);
        assert!(env.contains(&("H2_AGENT".into(), "/c/editor-1-1.sock".into())));
        assert!(env.contains(&(agent_proto::editor::PARENT_ENV.into(), std::process::id().to_string())));
        assert!(l.shell_line().ends_with(" --editor --no-audio"));
        // An editor launch asks for no import: the game takes the store as
        // it is (`cli::play_cmd::editor::boot_work`), so no flag or
        // environment variable turns a conversion on.
        for a in &args {
            assert!(!a.contains("import") && !a.contains("halo1") && !a.contains("halo3") && !a.contains("mappack"), "{a}");
        }
        assert!(env.iter().all(|(k, _)| !k.starts_with("H2_IMPORT") && !k.starts_with("H2_HALO") && k != "H2_MAPPACK"));
        let h2 = Launch { level: "zanzibar".into(), disc_level: true, ..l.clone() };
        assert!(h2.command().1.windows(2).any(|p| p == ["--level", "halo2/zanzibar"]));
        assert_eq!(h2.level, "zanzibar");
        let h3 = Launch { level: "halo3_zanzibar".into(), ..l.clone() };
        assert!(h3.command().1.windows(2).any(|p| p == ["--level", "halo3_zanzibar"]));
        let walkthrough = Launch { level: "01b_spacestation".into(), walkthrough: true, ..l.clone() };
        assert!(walkthrough.shell_line().ends_with(" --editor --no-audio --editor-walkthrough"));
        let mission = Launch { mission_file: Some("/scratch/mission.toml".into()), ..l.clone() };
        assert!(mission.shell_line().ends_with(" --editor --no-audio --mission /scratch/mission.toml"));
        assert!(!Launch { editor: false, ..mission }.command().1.contains(&"--mission".to_owned()));
        let fps = l.command().1.iter().find(|a| a.starts_with("graphics.fps=")).cloned();
        assert_eq!(editor_fps(Some(60)), 60);
        assert_eq!(editor_fps(Some(120)), 120);
        assert_eq!(editor_fps(None), 120);
        let expected = editor_fps(crate::play::picture::display_hz());
        assert_eq!(fps, Some(format!("graphics.fps={expected}")));
        // The "Game audio" setting leaves `--no-audio` off.
        let loud = Launch { audio: true, ..l.clone() };
        assert!(!loud.command().1.contains(&"--no-audio".to_owned()));
        assert!(loud.shell_line().ends_with(" --editor"));
        // A silent game's sound runs on the game's time, which can be saved.
        let clock = ("H2_AUDIO_CLOCK".to_owned(), "logical".to_owned());
        assert!(env.contains(&clock) && !loud.command().2.contains(&clock));
        let l = Launch { variant_file: Some("/scratch/invented.h2variant".into()), ..l };
        assert!(l.command().1.ends_with(&[
            "--game-variant".into(),
            "/scratch/invented.h2variant".into(),
        ]));
    }

    #[test]
    fn a_missions_settings_are_written_for_the_game_to_read() {
        use content::campaign_list::LevelInfo;
        let t = Temp::new("mission-file");
        let mut mission = LevelInfo::new("01a_tutorial", "The Heretic");
        mission.difficulty = Some("legendary".into());
        mission.skulls = vec!["iron".into()];
        mission.start = Some(2);
        let path = write_mission(&t.0, &mission).unwrap();
        assert_eq!(LevelInfo::parse(&std::fs::read_to_string(path).unwrap()), Ok(mission.clone()));
        mission.coop = Some(9);
        assert!(write_mission(&t.0, &mission).unwrap_err().contains("co-op seats"));
    }

    #[cfg(unix)]
    #[test]
    fn dropping_the_owned_game_ends_it() {
        let child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id() as libc::pid_t;
        drop(OwnedChild::from(child));
        // SAFETY: signal 0 only checks that the process exists; it was reaped.
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the game outlived its owner");
    }

    /// The game is embedded in the World: no window of its own, no menu
    /// bar or Dock entry (`--window` is the only way to either), the level
    /// straight away, and the editor's pid so it ends with Studio.
    #[test]
    fn an_embedded_launch_has_no_window_and_boots_the_level() {
        let l = Launch {
            h2: "/h2".into(),
            disc: "/d.iso".into(),
            data: "/data".into(),
            level: "ascension".into(),
            disc_level: false,
            socket: "/c/editor-1-4.sock".into(),
            map_dir: None,
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: Some([1280, 720]),
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        let (_, args, env) = l.command();
        assert!(!args.iter().any(|a| a == "--window"), "{args:?}");
        assert!(args.iter().any(|a| a == "--editor") && args.iter().any(|a| a == "--level"));
        assert!(args.iter().all(|a| !a.starts_with("--movies") && !a.starts_with("--live")), "{args:?}");
        assert!(env.iter().any(|(k, _)| k == agent_proto::editor::PARENT_ENV));
    }

    #[test]
    fn an_editor_launch_is_light() {
        let l = Launch {
            h2: "/h2".into(),
            disc: "/d.iso".into(),
            data: "/data".into(),
            level: "ascension".into(),
            disc_level: false,
            socket: "/c/editor-1-3.sock".into(),
            map_dir: None,
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: Some([1280, 720]),
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        let args = l.command().1;
        // No audio device, the World view's size, straight to the level.
        assert!(args.ends_with(&[
            "--editor".into(),
            "--no-audio".into(),
            "--editor-size".into(),
            "1280x720".into(),
        ]), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["--level", "ascension"]));
        // A player's own `h2 play` keeps its audio and its own window.
        let plain = Launch { editor: false, ..l };
        let args = plain.command().1;
        assert!(!args.iter().any(|a| a == "--no-audio" || a == "--editor-size"), "{args:?}");
    }

    #[test]
    fn an_editor_launch_with_bots_carries_their_count_and_difficulty() {
        use boot::editor_bots::{Difficulty, Request};
        let l = Launch {
            h2: "/h2".into(),
            disc: "/d.iso".into(),
            data: "/data".into(),
            level: "ascension".into(),
            disc_level: false,
            socket: "/c/editor-1-2.sock".into(),
            map_dir: None,
            editor: true,
            variant_file: None,
            bots: Some(Request { count: 5, difficulty: Difficulty::Heroic }),
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: None,
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        let (_, args, _) = l.command();
        assert!(args.ends_with(&[
            "--editor".into(),
            "--no-audio".into(),
            "--bots".into(),
            "5".into(),
            "--bot-difficulty".into(),
            "heroic".into(),
        ]), "{args:?}");
        assert!(l.shell_line().ends_with(" --editor --no-audio --bots 5 --bot-difficulty heroic"));
        assert!(!args.iter().any(|a| a == "--speed"));
        for sim_speed in [2, 4] {
            let sim = Launch { sim_speed, ..l.clone() };
            let mut expected = args.clone();
            expected.extend(["--speed".to_owned(), sim_speed.to_string()]);
            assert_eq!(sim.command().1, expected);
            assert!(sim.shell_line().ends_with(&format!(" --speed {sim_speed}")));
        }
        // `h2 play` takes the bots for an editor game only.
        let plain = Launch { editor: false, sim_speed: 4, ..l.clone() };
        assert!(!plain.command().1.iter().any(|a| a == "--bots" || a == "--speed"));
        let none = Launch { bots: None, sim_speed: 4, ..l };
        assert!(!none.command().1.iter().any(|a| a.starts_with("--bot") || a == "--speed"));
    }

    #[test]
    fn a_held_launch_carries_the_hold_and_a_plain_one_does_not() {
        let l = Launch {
            h2: "/h2".into(),
            disc: "/d.iso".into(),
            data: "/data".into(),
            level: "ascension".into(),
            disc_level: false,
            socket: "/c/editor-1-3.sock".into(),
            map_dir: None,
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: Some([1280, 720]),
            hold: true,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        assert!(l.command().1.ends_with(&["--editor-size".into(), "1280x720".into(), "--editor-hold".into()]));
        assert!(l.shell_line().ends_with(" --editor-hold"));
        // Not an editor game: h2 play refuses the flag, so it is not passed.
        let plain = Launch { editor: false, ..l.clone() };
        assert!(!plain.command().1.iter().any(|a| a == "--editor-hold"));
        let pose = super::super::camera::Pose { eye: [1.0, -2.0, 3.5], yaw: 0.5, pitch: -0.25, fov: 70.0 };
        let seen = Launch { editor_view: Some(pose), ..l.clone() };
        use super::super::warm_copy::same_launch;
        assert!(same_launch(&l, &Launch { size: None, ..seen.clone() }));
        assert!(!same_launch(&l, &Launch { level: "other".into(), ..seen.clone() }));
        assert!(!same_launch(&l, &Launch { audio: true, ..seen.clone() }));
        assert!(!same_launch(&l, &Launch { map_dir: Some("/other".into()), ..seen.clone() }));
        assert!(!same_launch(&l, &plain));
        assert!(seen.command().1.ends_with(&["--editor-hold".into(), "--editor-view".into(), pose.params().to_string()]));
        for without in [Launch { editor: false, ..seen.clone() }, Launch { hold: false, ..seen }] {
            assert!(!without.command().1.iter().any(|a| a == "--editor-view"));
        }
        let running = Launch { hold: false, ..l };
        assert!(!running.command().1.iter().any(|a| a == "--editor-hold"));
    }

    #[test]
    fn a_forge_launch_adds_forge_and_its_map_variant_after_editor() {
        let l = Launch {
            h2: "/h2".into(),
            disc: "/d.iso".into(),
            data: "/data".into(),
            level: "ascension".into(),
            disc_level: false,
            socket: "/c/editor-1-2.sock".into(),
            map_dir: None,
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: true,
            sandbox: Default::default(),
            map_variant_file: None,
            size: None,
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: None,
            original: false,
            stock_variant: None,
        };
        let args = l.command().1;
        assert!(args.ends_with(&["--no-audio".into(), "--forge".into()]), "{args:?}");
        assert!(!args.iter().any(|a| a == "--map-variant"));
        let l = Launch { map_variant_file: Some("/scratch/castle.h2mapvariant".into()), ..l };
        assert!(l.command().1.ends_with(&[
            "--forge".into(),
            "--map-variant".into(),
            "/scratch/castle.h2mapvariant".into(),
        ]));
        assert!(l.shell_line().ends_with(" --forge --map-variant /scratch/castle.h2mapvariant"));
        // A map variant without Forge is not passed: h2 play refuses it.
        let l = Launch { forge: false, ..l };
        assert!(!l.command().1.iter().any(|a| a == "--forge" || a == "--map-variant"));
    }

    #[test]
    fn a_preview_record_replaces_the_default_variant_in_level_boot() {
        use agent::sim::calls::GameStep;
        use boot::level_boot::{self, Difficulty, Kind, OPT_VARIANT, VARIANT_DEFAULTS};

        let (ir, _) = rules::build(crate::app::rules_edit::BLANK).unwrap();
        let variant = variants::portable::record_for_named(&ir, "Invented variant", &[]).unwrap();
        let mut req = level_boot::Request {
            name: "invented".into(),
            scenario: "scenarios\\multi\\invented".into(),
            campaign: u32::MAX,
            map: 1,
            difficulty: Difficulty::Normal,
            kind: Kind::Multiplayer,
            variant: None,
            options: None,
        };
        let text = variants::portable::export(&variant);
        req.set_variant(&text).unwrap();
        let steps = level_boot::game_steps(&req).unwrap();
        assert!(steps.iter().any(|step| matches!(
            step, GameStep::Write { offset: OPT_VARIANT, bytes } if bytes.as_slice() == variant.bytes()
        )));
        assert!(!steps.iter().any(|step| matches!(
            step, GameStep::Call { target: VARIANT_DEFAULTS, .. }
        )));
        req.kind = Kind::Campaign;
        assert!(req.set_variant(&text).is_err());
    }

    /// A film launch is the theater player in the window Studio holds, on
    /// the film's socket: no level, no map override, no edits.
    #[test]
    fn a_film_launch_is_the_theater_player_held_by_studio() {
        let l = Launch {
            h2: "/b/h2".into(),
            disc: "/discs/halo2.iso".into(),
            data: "/tmp/data".into(),
            level: "lockout".into(),
            disc_level: false,
            socket: "/c/film.sock".into(),
            map_dir: Some("/tmp/never".into()),
            editor: true,
            variant_file: None,
            bots: None,
            sim_speed: 1,
            forge: false,
            sandbox: Default::default(),
            map_variant_file: None,
            size: Some([1280, 720]),
            hold: false,
            editor_view: None,
            walkthrough: false,
            mission_file: None,
            audio: false,
            film: Some("/d/films/auto-1.h2film".into()),
            original: false,
            stock_variant: None,
        };
        let (prog, args, env) = l.command();
        assert_eq!(prog, PathBuf::from("/b/h2"));
        assert_eq!(
            args,
            [
                "theater", "play", "/d/films/auto-1.h2film", "--disc", "/discs/halo2.iso", "--data", "/tmp/data",
                "--socket", "/c/film.sock", "--editor", "--editor-size", "1280x720",
            ]
        );
        assert!(env.iter().any(|(k, v)| k == agent_proto::ENV && v == "/c/film.sock"));
        assert!(env.iter().any(|(k, _)| k == agent_proto::editor::PARENT_ENV));
        assert!(!env.iter().any(|(k, _)| k == "H2_MAP_DIR"), "a film plays its own map");
    }

    /// Each launch has a log of its own under the data folder, and only the
    /// newest stay: a crash is still there to read after Studio is closed.
    #[test]
    fn the_games_logs_are_kept_under_the_data_folder() {
        let t = tempfile::tempdir().unwrap();
        let log = new_log(t.path(), 1).unwrap();
        assert_eq!(log.parent(), Some(t.path().join("logs/preview").as_path()));
        assert_eq!(log, log_file(t.path(), 1), "the warmed renderer and its launch share a log");
        assert_ne!(log, log_file(t.path(), 2));

        let dir = log_dir(t.path());
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(1000);
        for i in 0..25u64 {
            let file = std::fs::File::create(dir.join(format!("{i}-1-1.log"))).unwrap();
            file.set_modified(old + std::time::Duration::from_secs(i)).unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "kept").unwrap();
        std::fs::write(&log, "boot").unwrap();
        let next = new_log(t.path(), 2).unwrap();
        std::fs::write(&next, "boot").unwrap();
        let logs = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|e| e == "log")).count();
        assert_eq!(logs, LOGS_KEPT);
        assert!(log.is_file() && dir.join("24-1-1.log").is_file(), "the newest stay");
        assert!(!dir.join("0-1-1.log").exists(), "the oldest go");
        assert!(dir.join("notes.txt").is_file(), "only logs are removed");
    }

    #[test]
    fn a_given_h2_wins() {
        assert_eq!(
            find_h2(Some(Path::new("/opt/h2"))),
            Some(PathBuf::from("/opt/h2"))
        );
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn sockets_are_found_in_a_directory() {
        let dir = std::env::temp_dir().join(format!("h2e-sock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = dir.join("a.sock");
        let _l = agent_proto::local_socket::UnixListener::bind(&s).unwrap();
        std::fs::write(dir.join("not-a-socket.sock"), b"").unwrap();
        assert_eq!(sockets_in(&dir), vec![s]);
        drop(_l);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
