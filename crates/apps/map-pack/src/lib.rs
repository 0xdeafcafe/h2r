//! The Map Pack's hard disk install for the desktop and device callers: the
//! disc's plan and each map's package come from `mappack-layout` (shared
//! with the browser's install), signed here for this console
//! (`kernel::content::sign`) and written under the data root. The desktop
//! caller separately handles title updates, existing offers and the tag store.
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use cli_common::safe_out::OutDir;
use xiso::Xiso;

pub use mappack_layout::{
    CONTENT_META_NAME, HALO2_TITLE, MapPackage, PATCH_V2, Package, Plan, file_name, is_named, map_offer,
};

/// The packages to install: [`mappack_layout::layout`], each ContentMeta.xbx
/// signed with this console's hard disk key.
pub fn layout<R: Read + Seek>(iso: &mut Xiso<R>, plan: &Plan) -> Result<Vec<MapPackage>> {
    mappack_layout::layout(iso, plan, &|meta| kernel::content::sign(meta, HALO2_TITLE).map_err(anyhow::Error::from))
}

/// Output path components, relative to the data root, for one file of the
/// package with `offer`. Matches `vfs::Config::content_dir`.
fn package_components(offer: u64, name: &str) -> Vec<String> {
    [
        "disk",
        "Partition1",
        "TDATA",
        &format!("{HALO2_TITLE:08X}"),
        vfs::CONTENT_DIR,
        &vfs::content_dir_name(offer),
        name,
    ]
    .map(str::to_string)
    .to_vec()
}

/// Write the validated packages using the same no-clobber rules for both
/// callers. A dry run only returns the planned paths.
pub fn write_offers<R: Read + Seek>(
    iso: &mut Xiso<R>,
    packages: &[MapPackage],
    out: &OutDir,
    data_root: &Path,
    dry_run: bool,
) -> Result<Vec<PathBuf>> {
    let at = |comps: &[String]| comps.iter().fold(data_root.to_path_buf(), |a, c| a.join(c));
    let mut written = Vec::new();
    for m in packages {
        let generated = [(CONTENT_META_NAME, &m.meta), (PATCH_V2, &m.patch_lvl)];
        for (name, bytes) in generated {
            let comps = package_components(m.offer, name);
            written.push(if dry_run { at(&comps) } else { out.write(&comps, bytes)? });
        }
        for f in std::iter::once(&m.map).chain(&m.extras) {
            let comps = package_components(m.offer, file_name(f));
            written.push(if dry_run {
                at(&comps)
            } else {
                out.write_with(&comps, |w| iso.copy_to(f, w).map(drop).map_err(|e| std::io::Error::other(e.to_string())))
                    .with_context(|| format!("writing {}", f.path))?
            });
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_ids_keep_the_title_and_never_reuse_a_package_number() {
        assert_eq!(map_offer(1, 0).unwrap(), 0x4D53_0064_0000_0101);
        assert_eq!(map_offer(3, 4).unwrap(), 0x4D53_0064_0000_0305);
        assert_eq!(map_offer(2, 1).unwrap() >> 32, u64::from(HALO2_TITLE));
        assert!(map_offer(0, 0).is_err());
        assert!(map_offer(1, 0xff).is_err());
        assert!(map_offer(0x0100_0000, 0).is_err());
        for n in 1..=3 {
            assert_ne!(map_offer(n, 0).unwrap(), vfs::offer_id(HALO2_TITLE, n));
        }
    }
}
