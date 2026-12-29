//! The discs, opened once for all the tests of a process.

use std::sync::OnceLock;

use h1_import::disc::DiscRef;
use h1_import::import::unstored::Sources;
use import_check::Faults;

#[path = "../common/disc.rs"]
mod paths;

fn source() -> Result<&'static Sources, String> {
    static SOURCE: OnceLock<Result<Sources, String>> = OnceLock::new();
    SOURCE.get_or_init(open).as_ref().map_err(Clone::clone)
}

fn open() -> Result<Sources, String> {
    let p = paths::paths()?;
    Sources::open(DiscRef::Path(p.iso), DiscRef::Path(p.halo2_disc), &p.ce, p.halo2, &mut |line| println!("{line}")).map_err(|e| format!("{e:#}"))
}

/// Runs `check` as the test of `part` of map `stem`.
pub fn run(part: &str, stem: &str, check: fn(&Sources, &str, &mut Faults)) {
    paths::judge(part, stem, |faults| {
        if let Some(source) = faults.ok("not run", source()) {
            check(source, stem, faults);
        }
    });
}
