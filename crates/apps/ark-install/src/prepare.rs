//! The converters of the game's packages: the `convert` items of the game's
//! set (baked, then `<data>/packages/`, under `set.toml`), run with the
//! Map Pack install ([`MapPack`]), the Halo 2 Vista maps ([`Vista`]) and the
//! Halo 1 and Halo 3 tag store imports
//! ([`Halo1`], [`Halo3`]) (docs/apps/studio/studio-redesign.md, "How the game
//! consumes packages", Prepare; "Conversions"). What each converted is
//! stamped under `<data>/packages/stamps/` (`workspace::convert`). `h2
//! package prepare`, the look before a boot and `h2 import` run them through
//! here; Studio's content home through [`crate::Ark`].
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cmd_h1::h1_import::package::Halo1;
use cmd_h1::h3_store_import::package::{Defer, Halo3};
use cmd_live::mappack_cmd::package::MapPack;
use workspace::{Converted, Converter, GameSet, Told};

use crate::vista::Vista;

/// Which converters run, and whether the stamps are forgotten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opts {
    pub force: bool,
    pub halo1: bool,
    pub halo3: bool,
    pub map_pack: bool,
    pub halo2_vista: bool,
    /// The folder of Halo 2 Vista maps the scan found; with none the
    /// `halo2-vista` package is off for want of input.
    pub halo2_vista_dir: Option<PathBuf>,
    /// The Halo 3 disc, when the caller scanned the disc folder and found
    /// it; else the converter looks beside the game disc.
    pub halo3_iso: Option<PathBuf>,
    /// The loose Halo 3 maps (`h3x/`), when the caller scanned for them;
    /// else the converter looks in the game disc's folder.
    pub halo3_maps: Option<Vec<PathBuf>>,
    /// The stale Halo 3 maps this run leaves for later ([`Defer`]): the
    /// start of `h2 play`, `run` and `serve` leaves the campaign levels.
    pub halo3_defer: Defer,
    /// The Halo 1 disc and the folders of Halo 1 maps for Windows, when the
    /// caller scanned for them; else the converter looks beside the game
    /// disc.
    pub halo1_iso: Option<PathBuf>,
    pub halo1_maps: Vec<PathBuf>,
    /// Only these levels of Halo 1 or Halo 3, each converted again though
    /// it failed before. The rest stay as they are. None is all of them.
    pub only: BTreeSet<String>,
}

/// [`prepare`], with `told` as each level of Halo 1 or Halo 3 starts.
pub fn prepare_told(disc: &Path, data: &Path, o: &Opts, told: &Told, say: &mut dyn FnMut(String)) -> Converted {
    walk(disc, data, o, told, false, say)
}

/// Run the set's `convert` items for the game disc `disc` into `data`.
pub fn prepare(disc: &Path, data: &Path, o: &Opts, say: &mut dyn FnMut(String)) -> Converted {
    walk(disc, data, o, &Told::default(), false, say)
}

/// What [`prepare`] would convert, without converting (`h2 import`'s
/// staleness check).
pub fn look(disc: &Path, data: &Path, o: &Opts, say: &mut dyn FnMut(String)) -> Converted {
    walk(disc, data, o, &Told::default(), true, say)
}

fn walk(disc: &Path, data: &Path, o: &Opts, told: &Told, dry: bool, say: &mut dyn FnMut(String)) -> Converted {
    let (baked, problems) = boot::packages::baked();
    for p in problems {
        say(p);
    }
    let set = GameSet::read_unprepared(baked, data, &|_| true);
    let halo1 = Halo1 {
        game_disc: disc.to_owned(),
        data: data.to_owned(),
        force: o.force,
        iso: o.halo1_iso.clone(),
        more: o.halo1_maps.clone(),
        // The store's name for each, which is what the import knows it by.
        only: o.only.iter().map(|l| h1_store::sources::ce_stem(l)).collect(),
        told: told.clone(),
    };
    let halo3 = Halo3 {
        game_disc: disc.to_owned(),
        data: data.to_owned(),
        force: o.force,
        iso: o.halo3_iso.clone(),
        loose: o.halo3_maps.clone(),
        defer: if o.only.is_empty() { o.halo3_defer.clone() } else { Defer::AllBut(o.only.clone()) },
        told: told.clone(),
    };
    let map_pack = MapPack {
        game_disc: disc.to_owned(),
        data: data.to_owned(),
    };
    let vista = Vista::new(disc.to_owned(), data.to_owned(), o.halo2_vista_dir.clone());
    let mut converters: Vec<&dyn Converter> = Vec::new();
    if o.map_pack {
        converters.push(&map_pack);
    }
    if o.halo2_vista {
        converters.push(&vista);
    }
    if o.halo1 {
        converters.push(&halo1);
    }
    if o.halo3 {
        converters.push(&halo3);
    }
    if dry {
        workspace::pending(data, &set.loaded(), &converters, say)
    } else {
        workspace::convert(data, &set.loaded(), &converters, o.force || !o.only.is_empty(), say)
    }
}

/// The lines a run ends with. `offs`: name the packages left off for want
/// of a disc (the boot leaves those to `packages.list`).
pub fn summary(out: &Converted, offs: bool) -> Vec<String> {
    let mut lines = Vec::new();
    if offs {
        for o in &out.off {
            lines.push(format!("{} is off: {}", o.package, o.why));
        }
    }
    for f in &out.failed {
        lines.push(match &f.unit {
            Some(u) => format!("{} item {} {u}: {}", f.package, f.item, f.why),
            None => format!("{} item {}: {}", f.package, f.item, f.why),
        });
    }
    // `out.skipped` (an item whose converter is switched off for this run)
    // is not said: the player chose the switch, and the maps it covers are
    // not in the counts below.
    if !out.ran.is_empty() || out.held > 0 || out.not_retried > 0 {
        let mut line = format!("{} map(s) converted, {} already up to date", out.ran.len(), out.held);
        if out.not_retried > 0 {
            line += &format!(
                ", {} failed before and not tried again (--force tries)",
                out.not_retried
            );
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use workspace::{ConvertFailed, InputOff, Ran};

    #[test]
    fn the_summary_names_what_is_off_only_when_asked() {
        let out = Converted {
            ran: vec![Ran {
                package: "halo1".into(),
                item: 0,
                unit: "a10".into(),
            }],
            held: 2,
            off: vec![InputOff {
                package: "map-pack".into(),
                item: 0,
                why: "no Map Pack disc".into(),
            }],
            failed: vec![ConvertFailed {
                package: "halo1".into(),
                item: 0,
                unit: Some("b30".into()),
                why: "invented".into(),
            }],
            ..Converted::default()
        };
        let with = summary(&out, true);
        assert_eq!(with[0], "map-pack is off: no Map Pack disc");
        assert_eq!(with[1], "halo1 item 0 b30: invented");
        assert_eq!(with[2], "1 map(s) converted, 2 already up to date");
        assert_eq!(summary(&out, false).len(), 2);
    }
}
