//! One campaign level converted as `h2 import halo1` converts it
//! (`h1_campaign::convert_set_reported`, scripts on), from the owner's discs
//! (`$H1_ISO`, `$H2_DISC`). Prints the conversion's report: the scripts'
//! missing builtins and globals, hooks left `none` by type, calls stubbed
//! for unresolved level data, the AI's squads, zones and orders, and every
//! Halo 2 builtin the compiled scripts call that the game's script runtime
//! has no body for (`engine::hs_runtime`'s named gaps, which answer zero).
//! `$H1_LEVELS` (comma-separated, default `b30`). Nothing is written to disk.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::fs::File;
use std::io::{BufReader, Cursor};

fn disc(var: &str, name: &str) -> String {
    std::env::var(var)
        .unwrap_or_else(|_| format!("{}/../../../disc/{name}", env!("CARGO_MANIFEST_DIR")))
}

fn iso(var: &str, name: &str) -> xiso::Xiso<BufReader<File>> {
    xiso::Xiso::open(BufReader::new(File::open(disc(var, name)).unwrap())).unwrap()
}

fn h2_xbe() -> Vec<u8> {
    let mut h2 = iso("H2_DISC", "halo2.iso");
    let e = h2.find("default.xbe").unwrap();
    h2.read(&e).unwrap()
}

/// How the game's script runtime runs a Halo 2 builtin, as
/// `hs::vm::Vm::binding` and `engine::hs_runtime::GuestEngine::call`
/// dispatch it; `None` for a named gap (logged once, answered zero) or a
/// custom-argument builtin with no VM native (a thread fault).
fn runs(index: u16, c: &hs::Catalog, image: &hs::vm::VmImage) -> Option<&'static str> {
    let f = c.function(index).ok()?;
    if f.evaluate() == 0 {
        return f.is_host().then_some("host");
    }
    if hs::vm::Native::at(f.evaluate()).is_some() || image.discarded().contains_key(&index) {
        return Some("vm");
    }
    if f.flags() & 2 != 0 {
        return None;
    }
    if sim_script::natives::lookup(f.evaluate()).is_some() {
        return Some("rust");
    }
    engine::hs_runtime::runs_in_guest(f.evaluate()).then_some("guest")
}

fn scripting() -> h1_campaign::Scripting {
    let mut h1 = iso("H1_ISO", "halo1.iso");
    let e = h1.find("/default.xbe").unwrap();
    let h1_xbe = h1.read(&e).unwrap();
    let mut h2 = iso("H2_DISC", "halo2.iso");
    let e = h2.find("default.xbe").unwrap();
    let h2_xbe = h2.read(&e).unwrap();
    let mut scenarios = Vec::new();
    for e in h2
        .entries()
        .unwrap()
        .into_iter()
        .filter(|e| !e.is_dir && e.path.ends_with(".map"))
    {
        let mut m = map::Map::from_reader(Cursor::new(h2.read(&e).unwrap())).unwrap();
        scenarios.push(hs::Scenario::read(&mut m).unwrap());
    }
    h1_campaign::Scripting::new(&h1_xbe, &h2_xbe, &scenarios).unwrap()
}

fn base() -> map::Map<Cursor<Vec<u8>>> {
    let mut h2 = iso("H2_DISC", "halo2.iso");
    let e = h2
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.ends_with(&format!("/{}.map", h1_campaign::BASE)))
        .unwrap();
    map::Map::from_reader(Cursor::new(h2.read(&e).unwrap())).unwrap()
}

/// Every builtin and engine global the level's scripts call has a Halo 2
/// counterpart (none stubbed), no call is stubbed for level data the
/// conversion lacks, and the AI writes a squad group, zone and squad per
/// encounter.
#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn campaign_level_scripts_and_ai_resolve() {
    let levels: Vec<String> = std::env::var("H1_LEVELS")
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_else(|_| vec!["b30".into()]);
    let s = scripting();
    let xbe_bytes = h2_xbe();
    let xbe = xbe::Xbe::parse(&xbe_bytes).unwrap();
    let h2c = hs::Catalog::from_xbe(&xbe).unwrap();
    let image = hs::vm::VmImage::from_xbe(&xbe, &h2c).unwrap();
    let h2_names: std::collections::HashMap<u16, &str> =
        s.target.builtins.iter().map(|(n, b)| (b.index, n.as_str())).collect();
    let mut h1iso = iso("H1_ISO", "halo1.iso");
    let d = h1_map::disc::Disc::open(&mut h1iso).unwrap();
    for level in &levels {
        let e = d.map(level).unwrap().clone();
        let h1 = h1_map::H1Map::from_reader(Cursor::new(h1iso.read(&e).unwrap()))
            .unwrap()
            .with_bump_palette(d.bump_palette.clone().ok());
        let opts = h1_campaign::Options {
            scripts: Some(&s),
            ..Default::default()
        };
        let (_, report) = h1_campaign::convert_set_reported(&h1, &mut base(), &opts)
            .unwrap_or_else(|e| panic!("{level}: {e}"));
        println!("{report}");
        let scripts = report.scenario.scripts.as_ref().unwrap();
        let ai = report.scenario.ai.as_ref().unwrap();
        let names = |u: &[h1_campaign::scripts::compile::Unresolved]| {
            u.iter()
                .map(|u| format!("{}: {}", u.definition, u.name))
                .collect::<Vec<_>>()
        };
        assert!(
            scripts.missing_builtins.is_empty(),
            "{level}: missing builtins {:?}",
            names(&scripts.missing_builtins)
        );
        assert!(
            scripts.missing_globals.is_empty(),
            "{level}: missing globals {:?}",
            names(&scripts.missing_globals)
        );
        println!("{level}: dropped stores {:?}", names(&scripts.dropped_stores));
        assert!(scripts.unindexed.is_empty(), "{level}: {:?}", scripts.unindexed);
        assert_eq!(scripts.references, scripts.references_resolved, "{level}");
        assert!(ai.squads > 0 && ai.zones > 0 && ai.squad_groups >= ai.zones, "{level}");
        let mut gaps = Vec::new();
        let mut by_kind = std::collections::BTreeMap::<&str, usize>::new();
        for (&index, &n) in &scripts.builtin_calls {
            match runs(index, &h2c, &image) {
                Some(k) => *by_kind.entry(k).or_default() += 1,
                None => gaps.push(format!(
                    "{} ({index}, {:#010x}) x{n}",
                    h2_names.get(&index).copied().unwrap_or("unnamed"),
                    h2c.function(index).map(|f| f.evaluate()).unwrap_or(0)
                )),
            }
        }
        println!("{level}: {} Halo 2 builtins called, by runtime: {by_kind:?}", scripts.builtin_calls.len());
        assert!(gaps.is_empty(), "{level}: builtins the runtime has no body for: {gaps:#?}");
    }
}

/// The converted scenario, as the store holds it (`h1_convert::level::to_loose`
/// over `convert_set`, scripts on), reads back through the tag definitions:
/// the read `h2 play` and Studio make (`workspace::sandbox_source`). The
/// squads' starting locations (`0x64`), zones' firing positions (`0x20`)
/// and areas (`0x88`) once disagreed with the definition, and b30 and a30
/// would not load (docs/formats/tags/tag-schema.md, step 13); so did a
/// script atom naming a tag, whose data word the definition types
/// `nodedata` (docs/formats/hs/haloscript.md, "Syntax node wire record").
/// `$H1_LEVELS` (comma-separated, default `a30,b30`).
#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn converted_campaign_scenarios_read_through_the_tag_definitions() {
    let levels: Vec<String> = std::env::var("H1_LEVELS")
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_else(|_| vec!["a30".into(), "b30".into()]);
    let s = scripting();
    let mut h1iso = iso("H1_ISO", "halo1.iso");
    let d = h1_map::disc::Disc::open(&mut h1iso).unwrap();
    let def = tags::defs::Defs::builtin()
        .group(map::FourCC(*b"scnr"))
        .expect("scnr has a definition");
    for level in &levels {
        let e = d.map(level).unwrap().clone();
        let h1 = h1_map::H1Map::from_reader(Cursor::new(h1iso.read(&e).unwrap()))
            .unwrap()
            .with_bump_palette(d.bump_palette.clone().ok());
        let opts = h1_campaign::Options {
            scripts: Some(&s),
            ..Default::default()
        };
        let (set, report) = h1_campaign::convert_set_reported(&h1, &mut base(), &opts)
            .unwrap_or_else(|e| panic!("{level}: {e}"));
        let ai = report.scenario.ai.as_ref().unwrap();
        assert!(ai.squads > 0 && ai.zones > 0, "{level}: no squads or zones to read");
        let loose = h1_convert::level::to_loose(&set, &|_| false)
            .unwrap_or_else(|e| panic!("{level}: {e}"));
        let scenario = &loose.tags[0].tag;
        assert_eq!(scenario.key, loose.scenario, "{level}: the scenario comes first");
        let rec = tags::defs::decode(def, scenario)
            .unwrap_or_else(|e| panic!("{level}: {}: reading the tag: {e}", scenario.key));
        let back = tags::defs::encode(def, scenario.key.clone(), &rec, tags::repo::Region::Metadata)
            .unwrap_or_else(|e| panic!("{level}: writing the tag: {e}"));
        assert_eq!(
            tags::defs::decode(def, &back).unwrap(),
            rec,
            "{level}: the record survives a write"
        );
        println!("{level}: {} reads ({} squads, {} zones)", scenario.key, ai.squads, ai.zones);
    }
}
