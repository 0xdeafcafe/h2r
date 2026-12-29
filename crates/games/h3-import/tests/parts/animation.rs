//! Animation: every graph of the map decoded and packed as a Halo 2 one.

use h3_convert::animation;
use h3_map::FourCc;
use import_check::Faults;

use crate::disc::Source;

crate::every_map!("animation", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let ids = set.main.tags_of_group(FourCc::new("jmad").expect("fourcc"));
    f.note(format!("{} graph(s)", ids.len()));
    for id in ids {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        f.attempt(format!("{name}.jmad"), || animation::read(&mut set, id).and_then(|g| animation::convert(&g)).map(|_| ()));
    }
}
