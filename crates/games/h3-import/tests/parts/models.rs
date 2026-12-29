//! Models: every render model of the map as a Halo 2 one, whichever tag
//! names it (scenery, a weapon, a character).

use h3_convert::structure::key;
use h3_convert::{model, objects};
use h3_map::FourCc;
use import_check::Faults;
use map::FourCC;

use crate::disc::{PREFIX, Source};

crate::every_map!("models", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let ids = set.main.tags_of_group(FourCc::new("mode").expect("fourcc"));
    f.note(format!("{} model(s)", ids.len()));
    for id in ids {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        f.attempt(format!("{name}.mode"), || {
            let mut m = model::read(&mut set, id, PREFIX)?;
            model::wind(&mut m.meshes);
            let (halo1, extra) = model::to_halo1_skinned(&m, false)?;
            objects::mode_out(&m, key(PREFIX, FourCC(*b"mode"), &name), &halo1, &extra, false)?.to_store().map(|_| ())
        });
    }
}
