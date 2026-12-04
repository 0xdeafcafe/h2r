//! The weapon range map `h2 vr --range` plays: the `range` template
//! (`content/new-map/range.yaml`) built over the disc by the same
//! `starter_map::build` Studio's `map.new` runs, with no Studio, and saved
//! as the whole map file the game serves for its base's level through
//! `H2_MAP_DIR` (docs/extensions/game/vr-head-look.md, "The weapon range").
//! It is rebuilt when the file or its stamp is missing, or when the stamp
//! (the build version, the template and the disc) differs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use boot::new_maps::{Disc, IsoDisc};
use scenario_edit::MapSource;
use starter_map::build::SHARED;
use starter_map::{Kind, Request, Template};
use variants::{GameType, GameVariant, SettingId};

/// The map's title (its map name is `weapon_range`).
pub const TITLE: &str = "Weapon range";
/// The template's name.
pub const TEMPLATE: &str = "range";
/// The stamp's file name, beside the map.
const STAMP: &str = "range.stamp";
/// The range's game variant, beside the map.
const VARIANT_FILE: &str = "range.h2variant";
/// The game variant setting for the time limit in seconds, 0 for none.
const TIME_LIMIT: u32 = 10;

/// A built range map: the directory to serve (`H2_MAP_DIR`) and the level
/// to boot (the disc level the map stands in for).
#[derive(Debug, PartialEq, Eq)]
pub struct Served {
    pub dir: PathBuf,
    pub level: String,
    /// Whether this call built it.
    pub built: bool,
    /// The weapons the template lays on the bench.
    pub weapons: usize,
}

/// Where the map is kept for a data directory.
pub fn dir(data: &Path) -> PathBuf {
    data.join("range-map")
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

/// Whether `dir` holds `<level>.map` stamped `want`.
pub fn is_current(dir: &Path, level: &str, want: &str) -> bool {
    dir.join(format!("{level}.map")).is_file()
        && std::fs::read_to_string(dir.join(STAMP)).is_ok_and(|have| have == want)
}

/// The range's game variant: Slayer with no time limit (setting 10) and no
/// score to win (setting 2), so the round never ends and the game never
/// drops to the main menu.
pub fn variant() -> Result<GameVariant> {
    let mut v = GameVariant::stock(GameType::Slayer).context("the editor offers no Slayer record")?;
    let score = GameType::Slayer.score_setting().context("Slayer has a score to win")?;
    for (id, name) in [(SettingId(TIME_LIMIT), "time limit"), (score, "score to win")] {
        v.set(id, 0).map_err(|e| anyhow!("the range variant's {name}: {e}"))?;
    }
    Ok(v)
}

/// Writes the range's variant ([`variant`]) as a portable `.h2variant` file
/// in `dir` and returns its path.
pub fn write_variant(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let file = dir.join(VARIANT_FILE);
    std::fs::write(&file, variants::portable::export(&variant()?))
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

/// The range map under `data`, built from `disc` if it is missing or stale.
pub fn ensure(disc: &Path, data: &Path) -> Result<Served> {
    let template = Template::named(TEMPLATE).map_err(|e| anyhow!("{e}"))?;
    let level = template.multiplayer.base.clone();
    let dir = dir(data);
    let weapons = template.multiplayer.items.iter().filter(|i| i.tag.starts_with("weap:")).count();
    let want = stamp(starter_map::RANGE, disc);
    if is_current(&dir, &level, &want) {
        return Ok(Served { dir, level, built: false, weapons });
    }
    let maps = read_disc(disc, &level)?;
    let mut req = Request::new(TITLE, Kind::Multiplayer).map_err(|e| anyhow!("{e}"))?;
    req.shared = Some(disc.to_path_buf());
    let built = starter_map::build(&template, &req, &|stem: &str| {
        maps.get(stem).cloned().ok_or_else(|| format!("the disc has no {stem}"))
    })
    .map_err(|e| anyhow!("building the weapon range: {e}"))?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let file = dir.join(format!("{level}.map"));
    // The stamp goes first: a map with no current stamp is rebuilt.
    let _ = std::fs::remove_file(dir.join(STAMP));
    scenario_edit::save::save_as(
        built.session.source().context("the built range has no map source")?,
        built.session.scenario().context("the built range has no scenario")?,
        &file,
    )
    .map_err(|e| anyhow!("writing {}: {e}", file.display()))?;
    std::fs::write(dir.join(STAMP), want).with_context(|| format!("writing {}", dir.join(STAMP).display()))?;
    Ok(Served { dir, level, built: true, weapons })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-vr-range-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_template_is_the_one_studios_map_new_takes_and_names_its_base_level() {
        let t = Template::named(TEMPLATE).unwrap();
        assert_eq!(t.multiplayer.base, "coagulation");
        assert_eq!(starter_map::template::map_name(TITLE).unwrap(), "weapon_range");
    }

    #[test]
    fn a_map_is_current_only_with_its_file_and_its_stamp() {
        let dir = scratch("current");
        let disc = dir.join("halo2.iso");
        let want = stamp(starter_map::RANGE, &disc);
        assert!(!is_current(&dir, "coagulation", &want), "nothing built yet");
        std::fs::write(dir.join("coagulation.map"), b"map").unwrap();
        assert!(!is_current(&dir, "coagulation", &want), "no stamp");
        std::fs::write(dir.join(STAMP), &want).unwrap();
        assert!(is_current(&dir, "coagulation", &want));
        std::fs::write(dir.join(STAMP), "starter-map 0 old\n").unwrap();
        assert!(!is_current(&dir, "coagulation", &want), "a stale stamp");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_variant_is_slayer_with_no_time_limit_and_no_score_to_win() {
        let dir = scratch("variant");
        let file = write_variant(&dir).unwrap();
        let (v, problems) = variants::portable::import(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(v.game_type(), GameType::Slayer);
        assert_eq!(v.get(SettingId(TIME_LIMIT)), Some(0), "no time limit");
        assert_eq!(v.get(GameType::Slayer.score_setting().unwrap()), Some(0), "no score to win");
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
        let e = ensure(&dir.join("none.iso"), &dir).unwrap_err();
        assert!(format!("{e:#}").contains("none.iso") || format!("{e:#}").contains("opening"), "{e:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
