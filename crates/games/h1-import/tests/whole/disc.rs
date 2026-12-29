//! A store of a test's own beside the discs.

use import_check::Faults;
use import_check::store::{Data, linked};

#[path = "../common/disc.rs"]
mod paths;

pub use paths::Paths;

/// A data directory for `name` whose store reads the extracted Halo 2 and
/// holds nothing of Halo 1 or Halo 3.
pub fn store(source: &Paths, name: &str) -> std::io::Result<Data> {
    let data = Data::new(name)?;
    linked(&source.halo2, &content::store::tags_root(data.path()), &["halo1", "halo3"])?;
    Ok(data)
}

/// Runs `check` as the test of `part` of map `stem`.
pub fn run(part: &str, stem: &str, check: fn(&Paths, &str, &mut Faults)) {
    paths::judge(part, stem, |faults| {
        if let Some(source) = faults.ok("not run", paths::paths()) {
            check(&source, stem, faults);
        }
    });
}
