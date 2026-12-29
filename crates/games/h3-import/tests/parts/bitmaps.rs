//! Bitmaps: every one of the map untiled and laid out as a Halo 2 bitmap.

use h3_assets::Error;
use h3_assets::store::read_bitmap;
use h3_map::FourCc;
use h3_map::bitmap::Pages;
use import_check::Faults;

use crate::disc::Source;

crate::every_map!("bitmaps", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let Some(play) = f.ok("the map's play tag", set.main.play()) else { return };
    let Some(zone) = f.ok("the map's zone tag", set.main.zone()) else { return };
    f.attempt("finding the arrays' readers", || h3_convert::textures::array_readers(&mut set));
    let mut pages = Pages::default();
    let (mut converted, mut left_out) = (0usize, 0usize);
    for id in set.main.tags_of_group(FourCc::new("bitm").expect("fourcc")) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let done = f.attempt(format!("{name}.bitm"), || {
            match read_bitmap(&mut set, &play, &zone, &mut pages, id).and_then(|b| b.convert()) {
                Ok(_) => Ok(true),
                // The import lists these as left out, not as errors: no map
                // holds the pixels, or Halo 2 has no such array.
                Err(Error::H3(h3_map::Error::NoData(_)) | Error::Array(_)) => Ok(false),
                Err(e) => Err(e),
            }
        });
        match done {
            Some(true) => converted += 1,
            Some(false) => left_out += 1,
            None => {}
        }
    }
    f.note(format!("{converted} bitmap(s), {left_out} left out by design"));
}
