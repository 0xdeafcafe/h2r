//! Plants: every set of the map as a Halo 2 one, and every plant of every
//! structure in the decorator cache or among the structure's triangles.

use h3_convert::plants::{self, field, tags as sets};
use h3_import::h3_store_losses::is_by_design;
use h3_map::FourCc;
use import_check::Faults;

use crate::disc::{PREFIX, Source};

crate::every_map!("plants", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let ids = plants::all(&set.main);
    f.limit("plant sets", ids.len(), field::MOST_SETS);
    f.note(format!("{} plant set(s)", ids.len()));
    for id in ids {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let read = plants::set(&mut set.main, id).and_then(|s| Ok((plants::source(&mut set, s.model)?.shapes()?, s)));
        let (shapes, decorator) = match read {
            Ok(read) => read,
            Err(e) if field::is_blank(&e) => {
                f.note(format!("{name}: its model is blank on the disc"));
                continue;
            }
            Err(e) => {
                f.add(format!("{name}.dctr: {e}"));
                continue;
            }
        };
        f.attempt(format!("{name}.dctr"), || {
            field::stored(&set.main, &decorator, h3_convert::shader::Chart::None)?;
            sets::set(PREFIX, &decorator, &shapes)?.to_store().map(|_| ())
        });
    }

    let (mut cached, mut baked, mut triangles) = (0, 0, 0);
    for id in set.main.tags_of_group(FourCc::new("sbsp").expect("fourcc")) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let report = f.attempt(format!("{name}.sbsp"), || {
            let tag = set.main.read_typed(id)?;
            Ok::<_, h3_convert::Error>(field::read(&mut set, id, &tag.root)?.report(1.0, None))
        });
        let Some(report) = report else { continue };
        for (why, n) in &report.losses {
            if !field::is_drawn(why) && !is_by_design(why) {
                f.add(format!("{name}.sbsp: {why} ({n} plant(s))"));
            }
        }
        if report.cached() + report.baked != report.listed {
            f.add(format!("{name}.sbsp: {} plants of {} written", report.cached() + report.baked, report.listed));
        }
        f.attempt(format!("{name}.sbsp: the decorator cache"), || report.grid().map(|_| ()));
        cached += report.cached();
        baked += report.baked;
        triangles += report.triangles;
    }
    f.note(format!("{cached} plant(s) in decorator caches, {baked} in structures' geometry ({triangles} triangles)"));
}
