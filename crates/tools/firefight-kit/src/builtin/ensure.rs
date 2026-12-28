//! Kits that build themselves. [`ensure`] builds the package of each
//! built-in map (`firefight-<map>`) from the player's disc when it is
//! missing or stale, and says for each map what it did. A package is
//! current when it is on disk and the stamp beside it
//! (`<maps>/.firefight-kit-<map>.stamp`) names this kit version and this
//! layout's hash; a package with no stamp (one `h2 firefight kit` built) is
//! stale and is replaced. A map that cannot be built is a named refusal,
//! never a quiet fallback.
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use content::MapId;
use hostfs::PathExt as _;

use crate::ship::HoverSurvey;
use crate::{Classes, Config, EliteRows, Fit, KIT_VERSION, Mode, PodReport, ShipReport};

/// The campaign maps a kit's ships and pod are copied from, in preference
/// order: the Phantom and the pod from Outskirts, the Pelican from Delta
/// Halo's approach. A donor is used when the tag tree has its manifest
/// (`h2 tags extract`); with none the kits carry no ship and no pod, and
/// their report says why.
pub const SHIP_DONORS: [&str; 2] = ["03a_oldmombasa", "05a_deltaapproach"];

/// The campaign maps whose scenarios fly the ships: their waypoints give
/// each kind's hover ([`HoverSurvey`]).
pub const HOVER_MAPS: [&str; 14] = [
    "01a_tutorial", "01b_spacestation", "03a_oldmombasa", "03b_newmombasa", "04a_gasgiant",
    "04b_floodlab", "05a_deltaapproach", "05b_deltatowers", "06a_sentinelwalls",
    "06b_floodzone", "07a_highcharity", "07b_forerunnership", "08a_deltacliffs", "08b_deltacontrol",
];

/// The built-in maps' base names, in the order the lobby prefers them.
/// Coagulation and Zanzibar have authored layouts; the rest are built by
/// the kit's generator from their own flags and starts, and every one of
/// them was built by `h2 firefight kit` on the retail disc with five or
/// more drop zones (six where the map has room), a path to both bases and
/// the tag headroom to spare
/// (docs/formats/firefight/firefight.md, "Built-in kits").
pub const MAPS: [&str; 12] = [
    "coagulation",
    "zanzibar",
    "ascension",
    "beavercreek",
    "burial_mounds",
    "colossus",
    "foundation",
    "headlong",
    "lockout",
    "midship",
    "cyclotron",
    "waterworks",
];

/// The retail multiplayer maps the builder refuses, each with the reason
/// it gives. They are not built at start; `h2 firefight kit MAP` still
/// tries one and says the same.
pub const REFUSED: [(&str, &str); 0] = [];

/// Why the built-in set leaves `map` out, if it does.
pub fn refusal(map: &str) -> Option<&'static str> {
    REFUSED
        .iter()
        .find(|(m, _)| m.eq_ignore_ascii_case(map))
        .map(|(_, why)| *why)
}

/// Where the disc's multiplayer maps are read from.
pub trait DiscMaps {
    /// The bytes of the disc's `maps\<name>.map`.
    fn read_map(&self, name: &str) -> Result<Vec<u8>>;
}

/// One kit to keep current: a disc map, how to build it, and the hash of
/// what authored it (a change of either rebuilds the package).
#[derive(Clone, Copy, Debug)]
pub struct Target<'a> {
    /// The disc map's base name (`coagulation`).
    pub map: &'a str,
    pub config: Config,
    /// The layout's hash ([`super::Layout::digest`], read as a number), stamped beside the package.
    pub layout_hash: u64,
}

/// What [`ensure`] did for one map.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The package was current; the disc was not read.
    Current,
    Built {
        id: MapId,
        fitted: Vec<Fit>,
        /// The Phantom, the Pelican and the pods, kept or cut with the reason.
        ship: Option<ShipReport>,
        pelican: Option<ShipReport>,
        pods: Option<PodReport>,
    },
    /// The map cannot be built; the sentence says why.
    Refused(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub map: String,
    pub outcome: Outcome,
}

impl Report {
    /// The refusal as one panel line (`Zanzibar: 6 KB over, sectors`);
    /// `None` for a map that is current or built.
    pub fn line(&self) -> Option<String> {
        match &self.outcome {
            Outcome::Refused(reason) => Some(format!("{}: {reason}", title(&self.map))),
            Outcome::Current | Outcome::Built { .. } => None,
        }
    }

    /// What a built kit lacks, one line each (`Coagulation: no Phantom (no
    /// donor map's tags carry ...)`); empty for a kit with its ship and
    /// pods, and for one that was not built now.
    pub fn notes(&self) -> Vec<String> {
        let Outcome::Built { ship, pelican, pods, .. } = &self.outcome else {
            return Vec::new();
        };
        let name = title(&self.map);
        let mut out = Vec::new();
        for (what, r) in [("Phantom", ship), ("Pelican", pelican)] {
            if let Some(r) = r.as_ref().filter(|r| !r.kept) {
                out.push(format!("{name}: no {what} ({})", r.why.as_deref().unwrap_or("cut")));
            }
        }
        if let Some(r) = pods.as_ref().filter(|r| !r.kept) {
            out.push(format!("{name}: no drop pods ({})", r.why.as_deref().unwrap_or("cut")));
        }
        out
    }
}

/// `coagulation` as `Coagulation`.
fn title(map: &str) -> String {
    let mut chars = map.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The folder of `map`'s package in the maps folder.
pub fn package_dir(map: &str) -> String {
    format!("firefight-{map}")
}

/// Where the stamp of `map`'s package is.
pub fn stamp_path(maps_dir: &Path, map: &str) -> PathBuf {
    maps_dir.join(format!(".firefight-kit-{map}.stamp"))
}

fn stamp(t: &Target<'_>) -> String {
    // `variant` marks the shape: the kit is its base map's Firefight
    // variant (`[package] mode`), not a map named `Firefight · <map>`; a
    // stamp of the old shape is stale. `ships` marks a kit built with the
    // dropship and pod donors ([`SHIP_DONORS`]); one without it is stale.
    format!("firefight kit {KIT_VERSION} layout {:016x} variant ships\n", t.layout_hash)
}

fn current(t: &Target<'_>, maps_dir: &Path) -> bool {
    maps_dir.join(package_dir(t.map)).join("manifest.toml").fs_is_file()
        && hostfs::read_to_string(stamp_path(maps_dir, t.map)).is_ok_and(|s| s == stamp(t))
}

/// The built-in kits' targets, from their layouts (`builtin::for_map`). A
/// map without one is built by the generator.
pub fn targets() -> Vec<Target<'static>> {
    MAPS.iter().filter_map(|m| target(m)).collect()
}

fn target(map: &str) -> Option<Target<'static>> {
    let Some(layout) = super::for_map(map) else {
        // Generated: the kit's own spawns, drops and nav, home team red.
        let map = MAPS.iter().copied().find(|m| *m == map)?;
        return Some(Target {
            map,
            config: Config::default(),
            layout_hash: 0,
        });
    };
    Some(Target {
        map: layout.map,
        config: Config {
            home: layout.home,
            layout: Some(layout),
            ..Config::default()
        },
        layout_hash: u64::from_str_radix(&layout.digest(), 16).unwrap_or_default(),
    })
}

/// The built-in maps whose package is missing or stale: what [`ensure`]
/// would build. Reads no disc.
pub fn pending(maps_dir: &Path) -> Vec<&'static str> {
    MAPS.into_iter()
        .filter(|m| target(m).is_none_or(|t| !current(&t, maps_dir)))
        .collect()
}

/// Why the built-in `map`'s package is pending ([`pending`]): no
/// package, no stamp, or the stamp of another kit version or layout.
/// `None` when it is current.
pub fn why_pending(maps_dir: &Path, map: &str) -> Option<String> {
    let Some(t) = target(map) else {
        return Some("not a built-in kit".into());
    };
    if current(&t, maps_dir) {
        return None;
    }
    if !maps_dir.join(package_dir(t.map)).join("manifest.toml").fs_is_file() {
        return Some("no package".into());
    }
    Some(match hostfs::read_to_string(stamp_path(maps_dir, t.map)) {
        Err(_) => "no stamp".into(),
        Ok(s) => format!("stamped {:?}, wants {:?}", s.trim(), stamp(&t).trim()),
    })
}

/// [`pending`] over `targets`.
pub fn pending_with<'a>(targets: &[Target<'a>], maps_dir: &Path) -> Vec<&'a str> {
    targets
        .iter()
        .filter(|t| !current(t, maps_dir))
        .map(|t| t.map)
        .collect()
}

/// Builds the built-in kits whose package is missing or stale, from
/// `disc`, into `maps_dir`; one report per built-in map, in [`MAPS`]
/// order. The Elite's behaviour rows are the campaign Elite's, read from
/// the tag tree at `tree` (`EliteRows::from_tree`) when a kit is built; a
/// tree without it refuses each kit built, by name. One map's refusal does
/// not stop the others.
pub fn ensure(disc: &dyn DiscMaps, tree: &Path, maps_dir: &Path) -> Vec<Report> {
    let mut reports =
        ensure_in(&targets(), disc, &|| EliteRows::from_tree(tree), Some(tree), maps_dir, &|_| {});
    for (map, why) in REFUSED {
        reports.push(Report {
            map: map.to_owned(),
            outcome: Outcome::Refused(why.to_owned()),
        });
    }
    reports.sort_by_key(|r| MAPS.iter().position(|m| *m == r.map).unwrap_or(MAPS.len()));
    reports
}

/// [`ensure`] for the built-in maps `only` names, for a host that builds away
/// from the maps folder it keeps (the browser's worker, which is told what
/// its game's [`pending`] says). `heard` is told each map as it comes up, how
/// many are done and how many there are.
pub fn ensure_some(
    only: &[String],
    disc: &dyn DiscMaps,
    tree: &Path,
    maps_dir: &Path,
    heard: &dyn Fn(&str, usize, usize),
) -> Vec<Report> {
    let (targets, unknown): (Vec<_>, Vec<_>) = only.iter().map(|m| target(m).ok_or(m)).partition(Result::is_ok);
    let targets: Vec<Target<'_>> = targets.into_iter().flatten().collect();
    let mut reports = ensure_in(
        &targets,
        disc,
        &|| EliteRows::from_tree(tree),
        Some(tree),
        maps_dir,
        &|at| heard(targets[at].map, at, targets.len()),
    );
    reports.extend(unknown.into_iter().filter_map(Result::err).map(|map| Report {
        map: map.clone(),
        outcome: Outcome::Refused("not a built-in kit".to_owned()),
    }));
    reports
}

/// [`ensure`] over `targets`, in their order, with the Elite's rows from
/// `elite`, asked for once and only when a kit is built.
pub fn ensure_with(
    targets: &[Target<'_>],
    disc: &dyn DiscMaps,
    elite: &dyn Fn() -> Result<EliteRows, String>,
    maps_dir: &Path,
) -> Vec<Report> {
    ensure_in(targets, disc, elite, None, maps_dir, &|_| {})
}

/// The donors a kit's ships and pod are copied from, and how high the
/// campaign holds the ships; read once per run.
struct Ships<'a> {
    tree: &'a Path,
    donors: Vec<&'static str>,
    hovers: &'static HoverSurvey,
}

impl<'a> Ships<'a> {
    /// The donors of [`SHIP_DONORS`] the tag tree at `tree` has extracted
    /// (none: no ship and no pod), with the hover survey of the disc's
    /// campaign maps; a map that cannot be read adds no sample.
    fn read(tree: &'a Path, disc: &dyn DiscMaps) -> Option<Self> {
        let repo = tags::repo::TagRepo::open(tree).ok()?;
        let donors: Vec<&'static str> =
            SHIP_DONORS.into_iter().filter(|d| repo.has_manifest(d)).collect();
        if donors.is_empty() {
            return None;
        }
        let mut survey = HoverSurvey::default();
        for name in HOVER_MAPS {
            let Ok(bytes) = disc.read_map(name) else { continue };
            let Ok(mut map) = map::Map::from_reader(std::io::Cursor::new(bytes)) else { continue };
            let _ = survey.add_map(name, &mut map);
        }
        // Read once a run, and a run builds at most a dozen kits.
        Some(Ships { tree, donors, hovers: Box::leak(Box::new(survey)) })
    }
}

/// [`ensure_with`] with the ship and pod donors read from the tag tree at
/// `tree`, when given. `heard` is told each target's place as it comes up.
fn ensure_in(
    targets: &[Target<'_>],
    disc: &dyn DiscMaps,
    elite: &dyn Fn() -> Result<EliteRows, String>,
    tree: Option<&Path>,
    maps_dir: &Path,
    heard: &dyn Fn(usize),
) -> Vec<Report> {
    let mut rows: Option<Result<EliteRows, String>> = None;
    let mut ships: Option<Option<Ships<'_>>> = None;
    targets
        .iter()
        .enumerate()
        .map(|(at, t)| {
            heard(at);
            let outcome = if current(t, maps_dir) {
                Outcome::Current
            } else {
                match rows.get_or_insert_with(elite) {
                    Err(why) => Outcome::Refused(first_line(why)),
                    Ok(rows) => {
                        let ships = ships
                            .get_or_insert_with(|| tree.and_then(|tree| Ships::read(tree, disc)))
                            .as_ref();
                        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            build_one(t, disc, rows, ships, maps_dir)
                        }));
                        match built {
                            Ok(Ok(built)) => built,
                            Ok(Err(error)) => Outcome::Refused(reason(&error)),
                            Err(_) => Outcome::Refused("the build stopped".to_owned()),
                        }
                    }
                }
            };
            Report {
                map: t.map.to_owned(),
                outcome,
            }
        })
        .collect()
}

/// One kit, its Elite's behaviour rows from `elite`.
fn build_one(
    t: &Target<'_>,
    disc: &dyn DiscMaps,
    elite: &EliteRows,
    ships: Option<&Ships<'_>>,
    maps_dir: &Path,
) -> Result<Outcome> {
    let base = disc.read_map(t.map)?;
    if base.is_empty() {
        bail!("the disc's {} map is empty", t.map);
    }
    // A stale package of this name is replaced; the stamp is written last,
    // so a build that stopped part way is stale next time.
    let _ = hostfs::remove_file(stamp_path(maps_dir, t.map));
    // The build `h2 firefight kit` makes: the dropship and the pod come
    // from the donors that are extracted, and no classes are added.
    let classes = ships.map(|s| Classes {
        tree: s.tree,
        donors: s.donors.clone(),
        specs: Vec::new(),
        cut_to_fit: false,
    });
    let config = Config { ship_hovers: ships.map(|s| s.hovers), ..t.config };
    let package = crate::build_package_with(
        &base,
        t.map,
        Mode::Kit,
        &config,
        classes.as_ref(),
        elite,
        maps_dir,
        &package_dir(t.map),
        true,
    )?;
    content::store::write_atomic(&stamp_path(maps_dir, t.map), stamp(t).as_bytes())?;
    Ok(Outcome::Built {
        id: package.id,
        fitted: package.fitted,
        ship: package.ship,
        pelican: package.pelican,
        pods: package.pods,
    })
}

/// Why a build failed: the error's first line, whole, so it names what
/// is missing (the lobby panel trims it to fit).
fn reason(error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
    overflow_reason(&text).unwrap_or_else(|| first_line(&text))
}

/// The first line of `text`, without its closing full stop.
fn first_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    line.trim_end_matches('.').to_owned()
}

/// `6 KB over, sectors` from the kit's headroom refusal.
fn overflow_reason(text: &str) -> Option<String> {
    let rest = text.split("exceeds tag headroom by ").nth(1)?;
    let bytes: u32 = rest.split(" B").next()?.trim().parse().ok()?;
    let part = rest
        .split("the biggest part is ")
        .nth(1)
        .and_then(|p| p.split(" (").next())
        .unwrap_or("tags");
    Some(format!("{} KB over, {part}", bytes.div_ceil(1024)))
}

/// The panel line for `map` refused with `error` (`Zanzibar: 6 KB over,
/// sectors`).
pub fn refusal_line(map: &str, error: &anyhow::Error) -> String {
    format!("{}: {}", title(map), reason(error))
}

#[cfg(test)]
mod tests;
