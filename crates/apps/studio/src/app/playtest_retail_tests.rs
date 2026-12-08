//! Playtest's static checks over every retail multiplayer map: the disc's
//! own levels are playable, so each built-in game type is ready on each of
//! them and the checks find no problem. Needs the disc.
use std::fmt::Write as _;
use std::path::PathBuf;

use super::*;
use crate::app::bot_nav;

const MAPS: [&str; 12] = [
    "ascension",
    "beavercreek",
    "burial_mounds",
    "coagulation",
    "colossus",
    "cyclotron",
    "foundation",
    "headlong",
    "lockout",
    "midship",
    "waterworks",
    "zanzibar",
];

fn iso() -> PathBuf {
    std::env::var_os("H2_DISC").map(PathBuf::from).unwrap_or_else(|| {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso")
    })
}

/// Every retail map: all built-in game types ready, no problem found.
/// Findings are also written to `$H2_PLAYTEST_RETAIL_OUT` when set.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_every_retail_map_is_ready_for_every_game_type() {
    let iso = iso();
    let mut disc =
        xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(&iso).unwrap())).unwrap();
    let entry = disc.find("default.xbe").unwrap();
    let bytes = disc.read(&entry).unwrap();
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    let maps = scenario_edit::MapSource::disc_maps(&iso).unwrap();
    let dir = std::env::temp_dir().join("h2-playtest-retail-nav");
    std::fs::create_dir_all(&dir).unwrap();
    let mut log = String::new();
    let mut failures = Vec::new();
    for name in MAPS {
        let (_, source) = maps.iter().find(|(n, _)| n == name).unwrap().clone();
        let mut session = Session::new();
        session.scene_palette = Some(scenario_edit::native_view::ScenePalette::read(&xbe).unwrap());
        session.stream_formats = scenario_edit::native_view::stream_formats(&xbe);
        session.object_defaults = scenario_edit::native_view::object_defaults(&xbe);
        session.open_named(source.clone(), name).unwrap();
        let bsps = session
            .pathfinding()
            .map_or(0, |p| p.bsps.len())
            .max(session.collision().map_or(0, |c| c.bsps.len()));
        let nav = bot_nav::load(&source, &dir, bsps).unwrap();
        let layout = layout_of(&session, Ok(&nav)).unwrap();
        let report = check(&layout);
        let _ = writeln!(
            log,
            "{name}: {} starts, {} items, {} flags, {} polys; {} problems",
            layout.starts.len(),
            layout.items.len(),
            layout.flags.len(),
            nav.polys.len(),
            report.problems.len(),
        );
        for p in &report.problems {
            let _ = writeln!(log, "  [{}] {} @ {:?}", p.kind.name(), p.text, p.at);
            failures.push(format!("{name}: {}", p.text));
            if let (Kind::OffMesh, Some(at)) = (p.kind, p.at) {
                // The polygons over (or nearest to) the placement.
                let mut near: Vec<(f32, usize, Option<f32>)> = nav
                    .polys
                    .iter()
                    .enumerate()
                    .map(|(i, q)| {
                        let c = centre(q).unwrap_or(at);
                        let d = sub(c, at);
                        (dot(d, d).sqrt(), i, height(q, at))
                    })
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                for (d, i, h) in near.iter().take(3) {
                    let _ = writeln!(log, "      poly {i} centre {d:.2} away, height over {h:?}, out_of_map {}", nav.polys[*i].out_of_map);
                }
            }
        }
        for p in &report.outside {
            let area: f32 = p.text.split('(').nth(1).and_then(|t| t.split(' ').next()).and_then(|t| t.parse().ok()).unwrap_or(0.0);
            let _ = writeln!(log, "  [outside] {area} {}", p.text);
        }
        assert_eq!(report.ready.len(), ::rules::builtin::ALL.len());
        for r in &report.ready {
            let _ = writeln!(log, "  {}: {:?}", r.game_type, r.missing);
            if !r.ok {
                failures.push(format!("{name}: {} not ready: {:?}", r.game_type, r.missing));
            }
        }
        if let Some(out) = std::env::var_os("H2_PLAYTEST_RETAIL_OUT") {
            std::fs::write(out, &log).unwrap();
        }
    }
    assert!(failures.is_empty(), "{} findings:\n{}", failures.len(), failures.join("\n"));
}

/// The game's own start gate (`rules::labels::check`, which `Runtime::start`
/// and the lobby run on the map file's census) accepts every built-in game
/// type on every retail map, Territories included: Coagulation's nine
/// territory markers and Burial Mounds' fourteen are fewer than eight
/// territories by identifier.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_the_start_gate_accepts_every_retail_map() {
    let maps = scenario_edit::MapSource::disc_maps(&iso()).unwrap();
    let mut refused = Vec::new();
    for name in MAPS {
        let (_, source) = maps.iter().find(|(n, _)| n == name).unwrap();
        let mut map = source.open().unwrap();
        let census = <Census as forge_doc::CensusOf>::of_file(&mut map, None).unwrap();
        for g in ::rules::builtin::ALL {
            let ir = ::rules::compile(g.source).unwrap();
            for p in labels::check(&ir, &census, &TEAMS) {
                refused.push(format!("{name}: {}: {}", g.name, p.text));
            }
        }
    }
    assert!(refused.is_empty(), "the gate refuses:\n{}", refused.join("\n"));
}
