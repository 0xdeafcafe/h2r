//! Water: the look of every water material of the map, the volumes of
//! water, the settings under water and the ripples. The surfaces themselves
//! are checked with the structures that hold them.

use h3_convert::water;
use h3_map::FourCc;
use import_check::Faults;

use crate::disc::Source;

crate::every_map!("water", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let map = &mut set.main;
    for id in map.tags_of_group(FourCc::new(water::RMW).expect("fourcc")) {
        let name = map.tag_name(id).unwrap_or("?").to_owned();
        f.attempt(format!("{name}.rmw"), || water::look(map, id));
    }
    f.attempt("volumes of water", || water::volumes(map));
    f.attempt("under water", || water::underwater_settings(map));
    f.attempt("ripples", || water::ripples(map));
}
