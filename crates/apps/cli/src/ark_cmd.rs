//! `h2 ark`: the installs behind the full-screen picker, run over
//! `package_prepare::prepare` (docs/apps/cli/ark.md, "Installs"). The screen
//! and flags are in `cmd_ark`; this file maps what is picked to what runs.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use cmd_ark::{Event, Install, Installer, Kind};

use crate::package_prepare::{self, Opts};

/// Which converters a pick runs. One place to extend when a source gets one.
fn opts_for(picks: &[Kind], force: bool) -> Opts {
    let any = |ks: &[Kind]| picks.iter().any(|k| ks.contains(k));
    Opts {
        force,
        halo1: any(&[Kind::Halo1Xbox, Kind::Halo1Pc, Kind::Halo1Ce]),
        map_pack: any(&[Kind::MapPack]),
        halo3: any(&[Kind::Halo3Xbox]),
    }
}

/// Kinds with a converter in `prepare`: what a run does for them.
fn converts(kind: Kind) -> bool {
    let o = opts_for(&[kind], false);
    o.halo1 || o.map_pack || o.halo3
}

/// Kinds the Halo 2 store extract installs: the disc, and the Xbox Live
/// maps (`h2x/`) the tag tree extracts beside it.
fn extracts(kind: Kind) -> bool {
    matches!(kind, Kind::Halo2Xbox | Kind::Halo2XboxDlc)
}

/// The default folder: the one `H2_DISC` names (or holds), else `disc/`.
pub fn default_folder() -> PathBuf {
    match std::env::var_os("H2_DISC").map(PathBuf::from) {
        Some(p) if p.is_dir() => p,
        Some(p) => p.parent().map(Path::to_path_buf).unwrap_or(p),
        None => crate::repo_root().join("disc"),
    }
}

struct Ark {
    /// The Halo 2 disc image (or where it would be).
    disc: PathBuf,
    data: PathBuf,
    halo1: Install,
    map_pack: Install,
    halo3: Install,
}

/// Where `prepare` stands for one converter, by a dry run.
fn look(disc: &Path, data: &Path, o: Opts) -> Install {
    let r = catch_unwind(AssertUnwindSafe(|| {
        package_prepare::look(disc, data, o, &mut |_| {})
    }));
    match r {
        Ok(c) if c.to_convert > 0 && c.held > 0 => Install::Stale,
        Ok(c) if c.to_convert == 0 && c.held > 0 => Install::UpToDate,
        _ => Install::New,
    }
}

impl Ark {
    fn new(folder: &Path) -> Ark {
        let disc = cmd_ark::scan(folder)
            .sources
            .into_iter()
            .find(|s| s.kind == Kind::Halo2Xbox)
            .map_or_else(|| folder.join("halo2.iso"), |s| s.path);
        let data = content::store::default_data_root();
        let halo1 = look(&disc, &data, opts_for(&[Kind::Halo1Xbox], false));
        let map_pack = look(&disc, &data, opts_for(&[Kind::MapPack], false));
        let halo3 = look(&disc, &data, opts_for(&[Kind::Halo3Xbox], false));
        Ark {
            disc,
            data,
            halo1,
            map_pack,
            halo3,
        }
    }
}

impl Installer for Ark {
    fn state(&self, kind: Kind) -> Install {
        match kind {
            Kind::Halo1Xbox | Kind::Halo1Pc | Kind::Halo1Ce => self.halo1,
            Kind::MapPack => self.map_pack,
            Kind::Halo3Xbox => self.halo3,
            _ => Install::New,
        }
    }

    fn install(
        &mut self,
        picks: &[Kind],
        progress: &mut dyn FnMut(Event),
    ) -> Result<Vec<String>, String> {
        for &k in picks {
            progress(Event::Start(k));
        }
        if picks.iter().any(|k| extracts(*k)) {
            let r = cmd_dev::store_prepare::prepare(&self.disc, &self.data, false, &mut |s| {
                progress(Event::Log(s.to_owned()))
            });
            if let Err(e) = r {
                return Err(format!("store: {e:#}"));
            }
            for k in picks.iter().filter(|k| extracts(**k)) {
                progress(Event::Done(*k));
            }
        }
        let o = opts_for(picks, false);
        let mut lines = Vec::new();
        if o.halo1 || o.map_pack || o.halo3 {
            let out = package_prepare::prepare(&self.disc, &self.data, o, &mut |s| {
                progress(Event::Log(s))
            });
            lines = package_prepare::summary(&out, true);
            if !out.failed.is_empty() {
                return Err(format!(
                    "{} conversions failed: {}",
                    out.failed.len(),
                    lines.join("; ")
                ));
            }
        }
        for &k in picks {
            if converts(k) {
                progress(Event::Done(k));
            } else if !extracts(k) {
                lines.push(format!("{}: no install yet; left as it is", k.label()));
                progress(Event::Done(k));
            }
        }
        Ok(lines)
    }
}

/// `h2 ark ...` (the words after `ark`).
pub fn run(args: Vec<String>) -> anyhow::Result<()> {
    let folder = args
        .windows(2)
        .find(|w| w[0] == "--disc")
        .map_or_else(default_folder, |w| PathBuf::from(&w[1]));
    let mut ark = Ark::new(&folder);
    cmd_ark::run(args, default_folder(), &mut ark).map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_map_to_converters() {
        let o = opts_for(&[Kind::Halo1Ce, Kind::Halo3Xbox], false);
        assert!(o.halo1 && !o.map_pack);
        let o = opts_for(&[Kind::MapPack], true);
        assert!(!o.halo1 && o.map_pack && o.force);
        let o = opts_for(&[Kind::Halo3Xbox, Kind::Halo2Xbox], false);
        assert!(!o.halo1 && !o.map_pack && o.halo3);
        assert!(converts(Kind::Halo1Pc) && converts(Kind::Halo3Xbox));
        assert!(extracts(Kind::Halo2XboxDlc) && !converts(Kind::Halo2XboxDlc));
    }
}
