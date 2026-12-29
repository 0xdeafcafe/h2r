//! Sounds: every sound, loop and sound environment of the map as Halo 2's.

use std::collections::BTreeSet;
use std::sync::Mutex;

use h1_store::{Built, InputsHash, Outcome};
use h3_assets::Error;
use h3_assets::sounds::{LoopSource, OUTPUT_VERSION, SoundSource, environment_to_store};
use h3_assets::store::{Ctx, Sink};
use h3_map::FourCc;
use h3_map::bitmap::Pages;
use h3_map::sound::Gestalt;
use import_check::Faults;

use crate::disc::Source;

crate::every_map!("sounds", check);

/// The sounds that converted, by what they are made from. Most maps hold the
/// same ones, and decoding one is most of the work.
static CONVERTED: Mutex<BTreeSet<InputsHash>> = Mutex::new(BTreeSet::new());

/// Takes a converted tag and keeps nothing.
struct Nowhere;

impl Sink for Nowhere {
    fn put(&mut self, _: &Built) -> h3_assets::Result<Outcome> {
        Ok(Outcome::New)
    }
}

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let Some(play) = f.ok("the map's play tag", set.main.play()) else { return };
    let Some(zone) = f.ok("the map's zone tag", set.main.zone()) else { return };
    let group = |code: &str| FourCc::new(code).expect("fourcc");

    let mut pages = Pages::default();
    for id in set.main.tags_of_group(group("snde")) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        f.attempt(format!("{name}.snde"), || {
            let mut ctx = Ctx { sink: &mut Nowhere, set: &mut set, play: &play, zone: &zone, pages: &mut pages };
            environment_to_store(&mut ctx, id)
        });
    }

    let Some(gestalt) = f.attempt("the sounds' table", || Gestalt::read(&mut set.main)) else { return };
    let mut stored = BTreeSet::new();
    let mut empty = 0usize;
    for id in set.main.tags_of_group(group("snd!")) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let done = f.attempt(format!("{name}.snd!"), || {
            let sound = SoundSource::read(&mut set, &zone, &play, &gestalt, id)?;
            let made_from = sound.fingerprint(OUTPUT_VERSION);
            if CONVERTED.lock().is_ok_and(|c| c.contains(&made_from)) {
                return Ok(true);
            }
            match sound.convert() {
                Ok(_) => {
                    if let Ok(mut c) = CONVERTED.lock() {
                        c.insert(made_from);
                    }
                    Ok(true)
                }
                // A sound with no samples is left out by design.
                Err(Error::EmptySound(_)) => Ok(false),
                Err(e) => Err(e),
            }
        });
        match done {
            Some(true) => {
                stored.insert(name);
            }
            Some(false) => empty += 1,
            None => {}
        }
    }

    let loops = set.main.tags_of_group(group("lsnd"));
    for &id in &loops {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        f.attempt(format!("{name}.lsnd"), || {
            LoopSource::read(&mut set.main, id)?.store(&mut Nowhere, &|sound: &str| stored.contains(sound)).map(|_| ())
        });
    }
    f.note(format!("{} sound(s), {empty} empty, {} loop(s)", stored.len(), loops.len()));
}
