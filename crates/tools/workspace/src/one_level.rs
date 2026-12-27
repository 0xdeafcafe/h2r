//! A package on one level: whether it has anything for it, the level built
//! over a base that is read where it lies, and what there is to say of it, as
//! `package.build` answers. `h2studio` builds every level a package touches
//! with these rows, and the browser's Studio has them of a worker
//! (`crates/apps/h2-web/src/package_build.rs`).
use std::io::Read;

use content::package::{Manifest, MapScope};
use content::patch::Overlay;
use serde::{Deserialize, Serialize};

use crate::assets::{Assets, lend};
use crate::base::Base;
use crate::build::{Loaded, Report, STREAMED_PREFIX, Target};
use crate::builders::changes_map;
use crate::onto::{build_map_streamed, build_map_with};

/// What a package gives a level.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelRow {
    pub map: String,
    /// The level's class (`MapScope::word`), once its header is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Whether the package has anything for it.
    pub touched: bool,
    pub took_ms: u64,
    /// The tags that are new or changed, and each of the two.
    pub tags: usize,
    pub added: usize,
    pub changed: usize,
    pub overrides: Vec<String>,
    /// The built level's size.
    pub bytes: u64,
    /// Why it does not build, or was not written.
    pub problems: Vec<String>,
    /// What an item was built as in place of what it asks for, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<String>>,
}

impl LevelRow {
    /// The row of `map`, which is not built.
    pub fn new(map: &str, scope: Option<MapScope>) -> Self {
        Self { map: map.to_owned(), scope: scope.map(|s| s.word().to_owned()), ..Self::default() }
    }

    /// The level does not build, for this reason.
    pub fn broken(self, why: String) -> Self {
        Self { touched: true, problems: vec![why], ..self }
    }

    /// The level is built, `bytes` long.
    pub fn built(self, report: &Report, bytes: u64) -> Self {
        Self {
            touched: true,
            tags: report.added.len() + report.changed.len(),
            added: report.added.len(),
            changed: report.changed.len(),
            overrides: report.overrides.iter().map(ToString::to_string).collect(),
            bytes,
            notes: Some(report.notes.clone()),
            ..self
        }
    }
}

/// Whether the package of `manifest` has an item that changes `target`.
pub fn touches(manifest: &Manifest, target: &Target<'_>) -> bool {
    manifest.items.iter().any(|i| changes_map(i) && target.takes(&i.maps))
}

/// Whether an item of package `id` ran in the build.
pub fn ran(report: &Report, id: &str) -> bool {
    report.packages.iter().any(|(p, count)| p == id && *count > 0)
}

/// [`build_map`](crate::build_map), with `base` left where it lies: the answer
/// is what the build changes of it. An item that writes the map's raw data in
/// memory has the map read whole. What an item asks of the game's other maps is
/// read from `assets`.
pub fn build_level(
    base: Base<'_>,
    packages: &[Loaded],
    target: &Target<'_>,
    mut assets: Option<&mut dyn Assets>,
) -> Result<(Overlay, Report), String> {
    match build_map_streamed(base, packages, target, None, lend(&mut assets)) {
        Ok(built) => Ok((built.overlay, built.report)),
        Err(why) if why.contains(STREAMED_PREFIX) => {
            let mut bytes = Vec::with_capacity(base.len() as usize);
            base.reader().read_to_end(&mut bytes).map_err(|e| format!("reading the map: {e}"))?;
            let (bytes, report) = build_map_with(&bytes, packages, target, assets)?;
            Ok((Overlay::replaced(bytes), report))
        }
        Err(why) => Err(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_map;
    use crate::tests::{ADD_C, ADD_C_FILE, C, adds_c, base, pkg, target};

    fn whole(base: &[u8], overlay: &Overlay) -> Vec<u8> {
        let mut out = vec![0; overlay.len() as usize];
        let read = overlay.read_at(&mut Base::from(base), 0, &mut out).unwrap();
        assert_eq!(read, out.len());
        out
    }

    #[test]
    fn a_level_built_over_its_base_is_the_level_built_in_memory() {
        let map = base().build().unwrap().0;
        let packages = [adds_c("mine")];
        assert!(touches(&packages[0].package.manifest, &target()));
        let (bytes, report) = build_map(&map, &packages, &target()).unwrap();
        let (overlay, over) = build_level(Base::from(&map), &packages, &target(), None).unwrap();
        assert!(whole(&map, &overlay) == bytes);
        assert!(ran(&over, "mine") && !ran(&over, "other"));
        let row = LevelRow::new("tiny", Some(MapScope::Multiplayer)).built(&over, overlay.len());
        assert_eq!((row.added, row.changed, row.tags), (1, 0, 1));
        assert_eq!(row, LevelRow::new("tiny", Some(MapScope::Multiplayer)).built(&report, bytes.len() as u64));
    }

    #[test]
    fn a_package_for_another_level_does_not_touch_this_one() {
        let other = pkg("mine", &[], &[("tag", ADD_C_FILE, Some(C), "[\"other\"]")], &[(ADD_C_FILE, ADD_C.as_bytes())]);
        assert!(!touches(&other.package.manifest, &target()));
    }

    #[test]
    fn a_row_says_only_what_it_knows() {
        let row = serde_json::to_value(LevelRow::new("tiny", None)).unwrap();
        assert!(row["touched"] == false && row["bytes"] == 0);
        assert!(row.get("scope").is_none() && row.get("notes").is_none());
        let broken = LevelRow::new("tiny", None).broken("no".into());
        assert!(broken.touched && broken.problems == ["no"]);
    }
}
