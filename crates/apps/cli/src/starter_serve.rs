//! A starter template played with no Studio: a `content/new-map/<name>.yaml`
//! template built over the disc by the same `starter_map::build` Studio's
//! `map.new` runs, and saved as the whole map file the game serves for its
//! base's level through `H2_MAP_DIR` (docs/apps/studio/editor-scenario.md,
//! "New maps"). `h2 vr --range` plays the `range` template
//! (docs/extensions/game/vr-head-look.md, "The weapon range"); `h2 play`,
//! `h2 run` and `h2 serve` play the `incursion` scenario for `--level
//! incursion` ([`PLAYABLE`], [`prepare_level`]). A map is rebuilt when its
//! file or its stamp is missing, or when the stamp (the build version, the
//! template and the disc) differs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use boot::new_maps::{Disc, IsoDisc};
use scenario_edit::MapSource;
use starter_map::build::SHARED;
use starter_map::{Kind, Request, Template};
use variants::{GameType, GameVariant, SettingId};

/// The weapon range template, played by `h2 vr --range`.
pub const RANGE: &str = "range";
/// Incursion's scenario template.
pub const INCURSION: &str = "incursion";
/// The templates a `--level` names: the level is the template's name.
pub const PLAYABLE: [&str; 1] = [INCURSION];
/// The game variant setting for the time limit in seconds, 0 for none.
const TIME_LIMIT: u32 = 10;

/// A built map: the directory to serve (`H2_MAP_DIR`) and the level to boot
/// (the disc level the map stands in for).
#[derive(Debug, PartialEq, Eq)]
pub struct Served {
    pub dir: PathBuf,
    pub level: String,
    /// Whether this call built it.
    pub built: bool,
    /// The weapons the template lays on the bench.
    pub weapons: usize,
}

/// Where the map of `template` is kept for a data directory.
pub fn dir(template: &str, data: &Path) -> PathBuf {
    data.join(format!("{template}-map"))
}

/// The stamp's file name, beside the map.
fn stamp_file(template: &str) -> String {
    format!("{template}.stamp")
}

/// The variant's file name, beside the map.
fn variant_file(template: &str) -> String {
    format!("{template}.h2variant")
}

/// The template's text as the repository ships it.
fn source(template: &str) -> Result<&'static str> {
    starter_map::TEMPLATES
        .iter()
        .find(|(n, _)| *n == template)
        .map(|(_, text)| *text)
        .ok_or_else(|| anyhow!("no starter template {template:?}"))
}

/// FNV-1a over `bytes`: a stable stamp, not a secret.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// What a map built now would be stamped: the build version, the template's
/// text and the disc's name, size and modification time.
pub fn stamp(template: &str, disc: &Path) -> String {
    let meta = std::fs::metadata(disc).ok();
    let size = meta.as_ref().map_or(0, |m| m.len());
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    format!(
        "starter-map {} template {:016x} disc {} {size} {mtime}\n",
        starter_map::VERSION,
        fnv(template.as_bytes()),
        disc.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
    )
}

/// Whether `dir` holds `<level>.map` stamped `want` by `name`'s build.
pub fn is_current(name: &str, dir: &Path, level: &str, want: &str) -> bool {
    dir.join(format!("{level}.map")).is_file()
        && std::fs::read_to_string(dir.join(stamp_file(name))).is_ok_and(|have| have == want)
}

/// The range variant: Slayer with no time limit (setting 10) and no score
/// to win (setting 2), so the round never ends and the game never drops to
/// the main menu.
pub fn variant() -> Result<GameVariant> {
    let mut v = GameVariant::stock(GameType::Slayer).context("the editor offers no Slayer record")?;
    let score = GameType::Slayer.score_setting().context("Slayer has a score to win")?;
    for (id, name) in [(SettingId(TIME_LIMIT), "time limit"), (score, "score to win")] {
        v.set(id, 0).map_err(|e| anyhow!("the variant's {name}: {e}"))?;
    }
    Ok(v)
}

/// Incursion shares its script and settings with the lobby. Carry the IR
/// through the private host's script store, including on direct launches.
pub(crate) fn incursion_variant() -> Result<String> {
    let ir = rules::compile(rules::builtin::INCURSION)?;
    Ok(variants::portable::from_script(&ir, None, &[])?.canonical())
}

/// Writes the starter's portable `.h2variant` file in `dir`
/// and returns its path.
pub fn write_variant(name: &str, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let file = dir.join(variant_file(name));
    let text = if name == INCURSION {
        incursion_variant()?
    } else {
        variants::portable::export(&variant()?)
    };
    std::fs::write(&file, text)
        .with_context(|| format!("writing {}", file.display()))?;
    Ok(file)
}

/// The maps the build reads by file stem: the base and the shared caches it
/// may lean on, each read whole from the disc.
fn read_disc(disc: &Path, base: &str) -> Result<HashMap<String, Vec<u8>>> {
    let mut iso = IsoDisc::new(disc);
    let mut out = HashMap::new();
    for stem in std::iter::once(base).chain(SHARED.iter().map(|(s, _)| *s)) {
        let Some(file) = iso.map_file(stem)? else {
            if stem == base {
                return Err(anyhow!("{} has no maps\\{base}.map", disc.display()));
            }
            continue;
        };
        let bytes = MapSource::region(file.path, Some((file.offset, file.len)))
            .read_base()
            .with_context(|| format!("reading {stem}"))?;
        out.insert(stem.to_owned(), bytes);
    }
    Ok(out)
}

/// The map of the template `name` under `data`, built from `disc` if it is
/// missing or stale.
pub fn ensure(name: &str, disc: &Path, data: &Path) -> Result<Served> {
    let template = Template::named(name).map_err(|e| anyhow!("{e}"))?;
    let level = template.multiplayer.base.clone();
    let dir = dir(name, data);
    let weapons = template.multiplayer.items.iter().filter(|i| i.tag.starts_with("weap:")).count();
    let want = stamp(source(name)?, disc);
    if is_current(name, &dir, &level, &want) {
        return Ok(Served { dir, level, built: false, weapons });
    }
    let maps = read_disc(disc, &level)?;
    let mut req = Request::new(&template.title, Kind::Multiplayer).map_err(|e| anyhow!("{e}"))?;
    req.shared = Some(disc.to_path_buf());
    let built = starter_map::build(&template, &req, &|stem: &str| {
        maps.get(stem).cloned().ok_or_else(|| format!("the disc has no {stem}"))
    })
    .map_err(|e| anyhow!("building {name}: {e}"))?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let file = dir.join(format!("{level}.map"));
    // The stamp goes first: a map with no current stamp is rebuilt.
    let _ = std::fs::remove_file(dir.join(stamp_file(name)));
    scenario_edit::save::save_as(
        built.session.source().with_context(|| format!("the built {name} has no map source"))?,
        built.session.scenario().with_context(|| format!("the built {name} has no scenario"))?,
        &file,
    )
    .map_err(|e| anyhow!("writing {}: {e}", file.display()))?;
    let tree = data.join("tags");
    let built_bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
    if let Some((bytes, taken)) = import::add(&template, &built_bytes, &tree)
        .with_context(|| format!("importing tags into {name}"))?
    {
        std::fs::write(&file, bytes).with_context(|| format!("writing {}", file.display()))?;
        for line in taken {
            eprintln!("{name}: imported {line}");
        }
    }
    let stamp_path = dir.join(stamp_file(name));
    std::fs::write(&stamp_path, want).with_context(|| format!("writing {}", stamp_path.display()))?;
    Ok(Served { dir, level, built: true, weapons })
}

/// What [`prepare_level`] decided for a `--level` naming a starter.
#[derive(Debug, PartialEq, Eq)]
pub struct Prepared {
    /// The disc level to boot in its place.
    pub level: String,
    /// The no-limit variant's file, when the caller asked for one.
    pub variant: Option<PathBuf>,
}

/// The template a `--level` value names, if it names one of [`PLAYABLE`].
pub fn playable(level: &str) -> Option<&'static str> {
    PLAYABLE.iter().copied().find(|n| n.eq_ignore_ascii_case(level.trim()))
}

/// For a `--level` (or `H2_LEVEL`) naming a playable starter: its map under
/// `data`, built from `disc` if missing or stale (said on stderr, prefixed
/// `who`), `H2_MAP_DIR` set to its directory and the base's level to boot.
/// `want_variant` also writes the no-limit variant. `None` for any other
/// level. An `H2_MAP_DIR` already set is refused, naming both directories;
/// a failed build is the error, never another map. Call before the process
/// starts threads of its own: it sets an environment variable.
pub fn prepare_level(who: &str, level: &str, disc: &Path, data: &Path, want_variant: bool) -> Result<Option<Prepared>> {
    prepare(who, level, disc, data, want_variant, false)
}

/// Reserve the native directory before imports start workers. The base
/// stays separate, and native::prepare fills this directory after imports.
pub(crate) fn prepare(who: &str, level: &str, disc: &Path, data: &Path, want_variant: bool, native: bool) -> Result<Option<Prepared>> {
    let Some(name) = playable(level) else {
        return Ok(None);
    };
    let ours = if native && name == INCURSION { native::directory(data) } else { dir(name, data) };
    if let Some(theirs) = std::env::var_os("H2_MAP_DIR").filter(|v| !v.is_empty()) {
        bail!(
            "--level {name} serves its map from {} through H2_MAP_DIR, but H2_MAP_DIR is already {}: unset it, or play another level",
            ours.display(),
            PathBuf::from(theirs).display(),
        );
    }
    let served = ensure(name, disc, data).with_context(|| format!("the {name} map was not built"))?;
    eprintln!(
        "{who}: {name} map {} in {} (plays as {})",
        if served.built { "built" } else { "is current" },
        served.dir.display(),
        served.level,
    );
    // SAFETY: called before the run starts any thread of its own; the
    // build's workers are idle.
    unsafe { std::env::set_var("H2_MAP_DIR", &ours) };
    let variant = if want_variant {
        Some(write_variant(name, &served.dir).with_context(|| format!("the {name} game variant was not written"))?)
    } else {
        None
    };
    Ok(Some(Prepared { level: served.level, variant }))
}

pub(crate) mod native;
mod import;

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-starter-serve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_range_is_the_template_studios_map_new_takes_and_names_its_base_level() {
        let t = Template::named(RANGE).unwrap();
        assert_eq!(t.multiplayer.base, "coagulation");
        assert_eq!(starter_map::template::map_name(&t.title).unwrap(), "weapon_range");
    }

    #[test]
    fn incursion_is_the_template_studios_map_new_takes_and_names_its_base_level() {
        let t = Template::named(INCURSION).unwrap();
        assert_eq!(t.multiplayer.base, "coagulation");
        assert_eq!(starter_map::template::map_name(&t.title).unwrap(), "incursion");
        assert_eq!(source(INCURSION).unwrap(), starter_map::INCURSION);
        assert_eq!(source(RANGE).unwrap(), starter_map::RANGE);
        assert!(source("nothing").is_err());
    }

    #[test]
    fn a_level_names_a_playable_starter_only_by_its_template() {
        assert_eq!(playable("incursion"), Some(INCURSION));
        assert_eq!(playable(" Incursion "), Some(INCURSION));
        assert_eq!(playable("coagulation"), None);
        assert_eq!(playable("range"), None, "the range is played by h2 vr");
        assert_eq!(prepare_level("t", "lockout", Path::new("none.iso"), Path::new("none"), true).unwrap(), None);
    }

    #[test]
    fn each_template_keeps_its_own_directory_stamp_and_variant() {
        let data = Path::new("/d");
        assert_eq!(dir(INCURSION, data), Path::new("/d/incursion-map"));
        assert_eq!(dir(RANGE, data), Path::new("/d/range-map"));
        assert_eq!(stamp_file(INCURSION), "incursion.stamp");
        assert_eq!(variant_file(INCURSION), "incursion.h2variant");
    }

    #[test]
    fn a_map_is_current_only_with_its_file_and_its_stamp() {
        let dir = scratch("current");
        let disc = dir.join("halo2.iso");
        let want = stamp(starter_map::INCURSION, &disc);
        assert!(!is_current(INCURSION, &dir, "coagulation", &want), "nothing built yet");
        std::fs::write(dir.join("coagulation.map"), b"map").unwrap();
        assert!(!is_current(INCURSION, &dir, "coagulation", &want), "no stamp");
        std::fs::write(dir.join(stamp_file(INCURSION)), &want).unwrap();
        assert!(is_current(INCURSION, &dir, "coagulation", &want));
        assert!(!is_current(RANGE, &dir, "coagulation", &want), "another template's stamp is not this one's");
        std::fs::write(dir.join(stamp_file(INCURSION)), "starter-map 0 old\n").unwrap();
        assert!(!is_current(INCURSION, &dir, "coagulation", &want), "a stale stamp");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn direct_incursion_carries_its_own_rules_and_the_range_stays_solo() {
        let dir = scratch("variant");
        let file = write_variant(INCURSION, &dir).unwrap();
        assert_eq!(file, dir.join("incursion.h2variant"));
        let text = std::fs::read_to_string(&file).unwrap();
        let bundle = variants::portable::read(&text).unwrap();
        let v = bundle.check().unwrap().variant;
        let ir = rules::compile(rules::builtin::INCURSION).unwrap();
        assert_eq!(bundle.ir().unwrap(), Some(ir.encode()));
        assert_eq!(v.name(), "Incursion");
        assert_eq!(v.ext().script.mode, variants::ext::Mode::Rules);
        assert_eq!(v.ext().script.prefix, ir.id().0[..8]);
        assert_eq!(v.ext().script.options, ir.default_options());
        // The guest needs the team-capable carrier for the pregame lobby.
        assert_eq!(v.game_type(), GameType::Slayer);
        assert_eq!(v.get(SettingId(TIME_LIMIT)), Some(0), "no time limit");
        assert_eq!(v.get(GameType::Slayer.score_setting().unwrap()), Some(0), "no score to win");
        assert_eq!(v.get(SettingId(91)), Some(1), "team play");
        assert_eq!(v.get(SettingId(24)), Some(0), "no friendly fire");
        assert_eq!(v.get(SettingId(16)), Some(0), "unlimited lives");
        assert_eq!(v.get(SettingId(89)), Some(3), "the primary matches the pad pickup");
        let template = Template::named(INCURSION).unwrap();
        assert!(template.multiplayer.items.iter().any(|item| {
            item.tag == r"weap:objects\weapons\rifle\battle_rifle\battle_rifle"
        }));
        let range = write_variant(RANGE, &dir).unwrap();
        let (range, _) = variants::portable::import(&std::fs::read_to_string(range).unwrap()).unwrap();
        assert_eq!(range.get(SettingId(89)), Some(0), "the range keeps map defaults");
        assert_eq!(variant().unwrap().get(SettingId(91)), Some(0), "the range stays solo");
        // The stock Slayer record ends on a time limit.
        let stock = GameVariant::stock(GameType::Slayer).unwrap();
        assert_ne!(stock.get(SettingId(TIME_LIMIT)), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_stamp_follows_the_template_and_the_disc() {
        let dir = scratch("stamp");
        let disc = dir.join("halo2.iso");
        std::fs::write(&disc, b"a disc").unwrap();
        let a = stamp("one", &disc);
        assert_eq!(a, stamp("one", &disc));
        assert_ne!(a, stamp("two", &disc));
        std::fs::write(&disc, b"another disc").unwrap();
        assert_ne!(a, stamp("one", &disc));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_disc_is_an_error_naming_it() {
        let dir = scratch("nodisc");
        let e = ensure(INCURSION, &dir.join("none.iso"), &dir).unwrap_err();
        assert!(format!("{e:#}").contains("none.iso") || format!("{e:#}").contains("opening"), "{e:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
