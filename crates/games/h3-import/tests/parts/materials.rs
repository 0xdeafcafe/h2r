//! Materials: every shader and decal of the map as the stored Halo 3
//! material, and its global materials as the sheet a build appends.

use h3_convert::shader::{Chart, GROUPS, chart_key};
use h3_convert::{Error, materials};
use h3_import::h3_store_level::halo3_shader;
use h3_map::FourCc;
use import_check::Faults;

use crate::disc::{PREFIX, Source};

crate::every_map!("materials", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let map = &mut set.main;
    let (mut stored, mut unsupported) = (0usize, 0usize);
    for group in GROUPS.into_iter().chain([h3_convert::decals::GROUP]) {
        for id in map.tags_of_group(FourCc::new(group).expect("shader group")) {
            let Some(path) = map.tag_name(id).map(str::to_owned) else { continue };
            let key = chart_key(PREFIX, &path, Chart::None);
            // One no native family draws is Halo 2's placeholder, by design.
            let done = f.attempt(format!("{path}.{group}"), || match halo3_shader(map, &key) {
                Ok(_) => Ok(true),
                Err(Error::Unsupported(_)) => Ok(false),
                Err(e) => Err(e),
            });
            match done {
                Some(true) => stored += 1,
                Some(false) => unsupported += 1,
                None => {}
            }
        }
    }
    f.note(format!("{stored} material(s), {unsupported} more drawn with the placeholder"));

    f.attempt("the global materials", || {
        let mut own = materials::read_globals(map)?;
        materials::inherit(&mut own);
        let (ported, _) = materials::port(&own, source.halo2(), &mut |_| None)?;
        materials::sheet_out(&ported).to_store().map(|_| ())
    });
}
