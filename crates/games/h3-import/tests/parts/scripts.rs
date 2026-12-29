//! Scripts: every script and global of the map's scenario reads. What a
//! mission's opening takes from them is checked with its structures, whose
//! zones they choose.

use h3_map::FourCc;
use h3_map::campaign::scripts::Program;
use import_check::Faults;

use crate::disc::Source;

crate::every_map!("scripts", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let map = &mut set.main;
    f.attempt("the scripts", || {
        let id = map.singleton(FourCc::new("scnr").expect("fourcc"))?;
        let scenario = map.read_typed(id)?;
        Program::read(&scenario.root)
    });
}
