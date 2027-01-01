//! What a mission's films are made of, scene by scene, to check how their
//! data is read: `h3_films DISC.iso 010_jungle`.
//!
//! For each scene: the camera's first place beside the level's flag (small
//! numbers are in the flag's frame, numbers near the flag's are the
//! level's), its lens beside the one its film and focal length make, who is
//! in it, and the ticks of each shot.

use std::fs::File;
use std::io::BufReader;

use h3_map::campaign::films;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(disc), Some(stem)) = (args.next(), args.next()) else {
        return Err("h3_films DISC.iso MISSION".into());
    };
    let open = || File::open(&disc).map(BufReader::new);
    let mut set = h3_map::disc::open_set(open, &stem)?;
    let map = &mut set.main;
    let scenario = map
        .read_typed(map.singleton(h3_map::FourCc::new("scnr").expect("a group"))?)?
        .root;
    let flags: Vec<_> = scenario
        .block("cutscene_flags")
        .unwrap_or_default()
        .iter()
        .map(|f| {
            let name = f
                .int("name")
                .and_then(|id| map.string_id(id as u32))
                .unwrap_or_default()
                .to_owned();
            (name, f.floats("position").map(<[f32]>::to_vec))
        })
        .collect();
    for (i, film) in films::read(map, &scenario).into_iter().enumerate() {
        let film = match film {
            Ok(film) => film,
            Err(why) => {
                println!("film {i}: {why}");
                continue;
            }
        };
        println!("film {i} {} in zone set {:?}", film.path, film.zone_set);
        for (j, scene) in film.scenes.iter().enumerate() {
            let flag = flags.iter().find(|(name, _)| *name == scene.anchor);
            println!(
                "  scene {j} {} at `{}` {:?}",
                scene.name,
                scene.anchor,
                flag.map(|f| &f.1)
            );
            if let Some(first) = scene.shots.first().and_then(|s| s.cameras.first()) {
                println!(
                    "    camera {:?} looks {:?}, lens {} ({:?} degrees)",
                    first.position,
                    first.forward,
                    first.field_of_view,
                    first.degrees()
                );
            }
            for actor in &scene.actors {
                let object = actor
                    .object
                    .and_then(|id| map.tag_name(id).zip(map.tag_group(id).ok()));
                let graph = actor.graph.and_then(|id| map.tag_name(id));
                println!(
                    "    {} `{}` is {object:?}, moves by {graph:?}",
                    actor.name, actor.variant
                );
            }
            let ticks: Vec<_> = scene.shots.iter().map(|s| s.cameras.len()).collect();
            println!("    ticks {ticks:?}");
        }
    }
    Ok(())
}
