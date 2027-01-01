//! Every mission of the player's own discs, translated and compiled.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use h1_store::Refs;
use h3_map::campaign::{self, Mission};
use h3_map::{FourCc, H3Map};
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::blocks::{at, name32, put_rows, rows, text};
use crate::films::{Cast, Films};
use crate::ground::{Member, Slot};
use crate::halo2::Halo2;

const PREFIX: &str = r"halo3\";

fn disc(variable: &str, name: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable) {
        return path.into();
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let found = here.ancestors().map(|dir| dir.join("disc").join(name)).find(|p| p.exists());
    found.unwrap_or_else(|| panic!("no disc/{name} (set {variable})"))
}

fn halo2() -> Halo2 {
    let path = disc("H2_DISC", "halo2.iso");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&path).unwrap())).unwrap();
    let exe = iso.find("default.xbe").unwrap();
    let exe = iso.read(&exe).unwrap();
    let mut scenarios = Vec::new();
    for e in iso.entries().unwrap().iter().filter(|e| !e.is_dir && e.path.ends_with(".map")) {
        let base = iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR;
        let file = BufReader::new(File::open(&path).unwrap());
        let mut map = map::Map::from_region(file, base, e.size.into()).unwrap();
        scenarios.push(hs::Scenario::read(&mut map).unwrap());
    }
    Halo2::read(&exe, &scenarios).unwrap()
}

/// Every tag of the map a script or a squad can name, as if all converted.
fn everything<R: std::io::Read + std::io::Seek>(map: &H3Map<R>) -> BTreeSet<TagKey> {
    let groups = ["char", "weap", "vehi", "bipd", "eqip", "scen", "bloc", "mach", "ctrl", "effe", "snd!", "lsnd", "jmad", "jpt!", "unic"];
    let keys = groups.iter().flat_map(|&group| {
        let own = FourCC(group.as_bytes().try_into().unwrap());
        let tags = map.tags_of_group(FourCc::new(group).unwrap());
        tags.into_iter().filter_map(move |id| Some(h3_convert::structure::key(PREFIX, own, map.tag_name(id)?)))
    });
    keys.collect()
}

/// A scenario with every object placed and each zone set in one structure.
fn level(mission: &Mission) -> (Block, Vec<Slot>) {
    let mut root = Block::zeroed(0x400);
    let names = rows(&mission.scenario.root, "object_names").iter().map(|o| {
        let mut b = Block::zeroed(at::OBJECT_NAMES.1);
        name32(&mut b, 0, &text(o, "name"));
        b
    });
    let names = names.collect();
    put_rows(&mut root, at::OBJECT_NAMES, names);
    let flags = rows(&mission.scenario.root, "cutscene_flags").iter().map(|_| Block::zeroed(at::FLAGS.1));
    put_rows(&mut root, at::FLAGS, flags.collect());
    let slots = (0..mission.zones.len()).map(|zone| {
        let mut first = 0;
        let members = mission.zone_members(zone).unwrap().into_iter().map(|m| {
            let count = mission.bsps[m.bsp_index].clusters as usize;
            first += count;
            Member { bsp: m.bsp_index, clusters: first - count..first, sectors: Some(0..0x8000), whole: true }
        });
        Slot { zone, shared: Vec::new(), members: members.collect() }
    });
    (root, slots.collect())
}

/// The mission's films as if every actor of them converted.
fn films<R: std::io::Read + std::io::Seek>(map: &mut H3Map<R>, mission: &Mission, written: &mut BTreeSet<TagKey>) -> Films {
    let (mut films, lost) = Films::read(map, &mission.scenario.root);
    assert!(lost.is_empty(), "{lost:?}");
    written.extend(films.all.iter().flatten().map(|f| h3_convert::films::camera_key(PREFIX, f)));
    let named = |id, group| h3_convert::structure::key(PREFIX, FourCC(group), map.tag_name(id).unwrap_or_default());
    for ((object, look), roles) in crate::films::wanted(&films.all) {
        let object = h3_convert::films::actor_key(PREFIX, &named(object, *b"scen"), &look);
        written.insert(object.clone());
        for (role, graph) in roles {
            films.cast.insert(role, Cast { object: object.clone(), graph: graph.map(|g| named(g, *b"jmad")) });
        }
    }
    let camera = h3_convert::structure::key(PREFIX, FourCC(*b"scen"), r"films\texture_camera");
    for (i, film) in films.all.iter().enumerate() {
        let Some(film) = film.as_ref().filter(|f| f.scenes.iter().flat_map(|s| &s.shots).any(|s| !s.screen.is_empty())) else {
            continue;
        };
        let graph = h3_convert::films::screens_key(PREFIX, film);
        written.extend([camera.clone(), graph.clone()]);
        films.screens.insert(i, Cast { object: camera.clone(), graph: Some(graph) });
    }
    films
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs (H3_ISO and H2_DISC)"]
fn every_mission_translates_and_compiles() {
    let halo2 = halo2();
    let path = disc("H3_ISO", "halo3.iso");
    let open = || File::open(&path).map(BufReader::new);
    let missions = campaign::inventory(open().unwrap()).unwrap();
    let mut translated = 0;
    for entry in missions.iter().filter(|m| crate::translates(&m.info.scenario)) {
        let stem = &entry.info.scenario;
        let mut set = h3_map::disc::open_set(open, stem).unwrap();
        let mission = campaign::read_mission(&mut set.main, entry).unwrap();
        let (mut root, slots) = level(&mission);
        let mut refs = Refs::new();
        let mut written = everything(&set.main);
        let films = films(&mut set.main, &mission, &mut written);
        let lines = crate::lines::Lines::read(&mut set.main, &mission, &written).unwrap();
        assert!(lines.all.iter().any(|l| !l.takes.is_empty()) && lines.all.iter().all(|l| !l.name.is_empty()), "{stem}");
        let (report, scripts) =
            crate::translate(&mut root, &mut refs, &set.main, &mission, &slots, &written, &halo2, lines, films)
                .unwrap_or_else(|e| panic!("{stem}: {e}"));
        scripts.validate(&halo2.catalog).unwrap_or_else(|e| panic!("{stem}: {e}"));
        println!("{stem}: {}", report.summary());
        for line in &report.losses {
            println!("    {line}");
        }
        assert!(report.squads > 0 && report.counts.passed > 0, "{stem}");
        assert!(report.lines > 0 && report.speech > 60.0 && report.dialogue.is_some(), "{stem}");
        let empty = report.losses.iter().filter(|l| l.contains("is left empty") || l.contains("no cast")).count();
        assert_eq!(empty, 0, "{stem}: the compiler refused some of the scripts");
        translated += 1;
    }
    assert_eq!(translated, 9);
}
