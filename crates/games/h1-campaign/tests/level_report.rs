//! One campaign level converted as `h2 import halo1` converts it
//! (`h1_campaign::convert_set_reported`, scripts on), from the owner's discs
//! (`$H1_ISO`, `$H2_DISC`) and exported tags (`$H2_TAGS`). Prints the conversion's report: the scripts'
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

fn inputs() -> (h1_campaign::Scripting, h1_objects::base::Base, tags::repo::TagRepo) {
    let root = std::env::var_os("H2_TAGS").expect("set H2_TAGS to the exported tags directory");
    let mut repo = tags::repo::TagRepo::gameplay(root, map::CacheType::Campaign).unwrap();
    let base = h1_objects::base::Base::from_repo(&mut repo).unwrap();
    let mut h1 = iso("H1_ISO", "halo1.iso");
    let e = h1.find("/default.xbe").unwrap();
    let h1_xbe = h1.read(&e).unwrap();
    let scripting = h1_campaign::Scripting::from_repo(&h1_xbe, &h2_xbe(), &repo).unwrap();
    (scripting, base, repo)
}

/// Every builtin and engine global the level's scripts call has a Halo 2
/// counterpart (none stubbed), no call is stubbed for level data the
/// conversion lacks, and the AI writes a squad group, zone and squad per
/// encounter.
#[test]
#[ignore = "reads the two discs and H2_TAGS"]
fn campaign_level_scripts_and_ai_resolve() {
    let levels: Vec<String> = std::env::var("H1_LEVELS")
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_else(|_| vec!["b30".into()]);
    let (s, base, mut repo) = inputs();
    let xbe_bytes = h2_xbe();
    let xbe = xbe::Xbe::parse(&xbe_bytes).unwrap();
    let h2c = hs::Catalog::from_xbe(&xbe).unwrap();
    let image = hs::vm::VmImage::from_xbe(&xbe, &h2c).unwrap();
    let h2_names: std::collections::HashMap<u16, &str> =
        s.target.builtins.iter().map(|(n, b)| (b.index, n.as_str())).collect();
    let mut h1iso = iso("H1_ISO", "halo1.iso");
    let d = h1_map::disc::Disc::open(&mut h1iso).unwrap();
    let mut gaps = Vec::new();
    for level in &levels {
        let e = d.map(level).unwrap().clone();
        let h1 = h1_map::H1Map::from_reader(Cursor::new(h1iso.read(&e).unwrap()))
            .unwrap()
            .with_bump_palette(d.bump_palette.clone().ok());
        let opts = h1_campaign::Options {
            scripts: Some(&s),
            ..Default::default()
        };
        let (_, report) = h1_campaign::convert_set_reported(&h1, &base, &mut repo, &opts)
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
        let mut by_kind = std::collections::BTreeMap::<&str, usize>::new();
        for (&index, &n) in &scripts.builtin_calls {
            match runs(index, &h2c, &image) {
                Some(k) => *by_kind.entry(k).or_default() += 1,
                None => gaps.push(format!(
                    "{level}: {} ({index}, {:#010x}) x{n}",
                    h2_names.get(&index).copied().unwrap_or("unnamed"),
                    h2c.function(index).map(|f| f.evaluate()).unwrap_or(0)
                )),
            }
        }
        println!("{level}: {} Halo 2 builtins called, by runtime: {by_kind:?}", scripts.builtin_calls.len());
    }
    assert!(gaps.is_empty(), "builtins the runtime has no body for: {gaps:#?}");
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
#[ignore = "reads the two discs and H2_TAGS"]
fn converted_campaign_scenarios_read_through_the_tag_definitions() {
    let levels: Vec<String> = std::env::var("H1_LEVELS")
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_else(|_| vec!["a30".into(), "b30".into()]);
    let (s, base, mut repo) = inputs();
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
        let (set, report) = h1_campaign::convert_set_reported(&h1, &base, &mut repo, &opts)
            .unwrap_or_else(|e| panic!("{level}: {e}"));
        assert!(set.set.pinned.is_none() && set.set.header_template.is_none());
        assert_eq!(set.set.bsps.len(), h1.structure_bsps().unwrap().len());
        assert_eq!(set.scenario, h1.scenario().name.to_ascii_lowercase());
        let ai = report.scenario.ai.as_ref().unwrap();
        assert!(ai.squads > 0 && ai.zones > 0, "{level}: no squads or zones to read");
        let loose = h1_convert::level::to_loose(&set, &|_| false)
            .unwrap_or_else(|e| panic!("{level}: {e}"));
        let scenario = &loose.tags[0].tag;
        assert_eq!(scenario.key, loose.scenario, "{level}: the scenario comes first");
        if level == "a30" {
            check_lifepod_bipeds(scenario);
            let valley = loose.tags.iter().map(|tag| &tag.tag)
                .find(|t| t.key.group == map::FourCC(*b"sbsp") && t.key.path.ends_with("a30_a"))
                .expect("a30 crash site");
            check_lifepod_collision(scenario, valley);
        }
        if level == "c10" {
            check_swamp_scenery(scenario);
        }
        if level == "a50" {
            let exterior = loose.tags.iter().map(|tag| &tag.tag)
                .find(|t| t.key.group == map::FourCC(*b"sbsp") && t.key.path.ends_with("a50_exterior"))
                .expect("a50 exterior structure");
            check_rock_instances(scenario, exterior);
        }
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

/// The opening pod is named because the script seats bodies in it.
/// Both it and the unnamed wreck in the same valley need solid hulls.
fn check_lifepod_collision(scenario: &tags::repo::LooseTag, valley: &tags::repo::LooseTag) {
    use tags::bytes::{f32_at, i16_at, u32_at};
    use tags::repo::Body;

    let (Body::Tree(s), Body::Tree(b)) = (&scenario.body, &valley.body) else {
        panic!("expected scenario and BSP trees");
    };
    let starts = child(s, &s.nodes[0], 0x100);
    assert_eq!((starts.count, starts.size), (4, 0x34));
    // Two extra co-op starts share the first facing and clear every earlier seat.
    for (i, row) in starts.bytes.chunks_exact(0x34).enumerate().skip(2) {
        assert_eq!(f32_at(row, 12), f32_at(&starts.bytes, 12));
        assert!(f32_at(row, 8).is_finite());
        for previous in starts.bytes.chunks_exact(0x34).take(i) {
            let dx = f32_at(row, 0) - f32_at(previous, 0);
            let dy = f32_at(row, 4) - f32_at(previous, 4);
            assert!(dx.hypot(dy) >= 0.5, "a30 co-op seat {i} overlaps another start");
        }
    }
    // Both authored players must start beyond the low rear edge of the hull.
    for (row, expected) in starts.bytes.chunks_exact(0x34).zip([
        [31.25, -100.90, 58.63, 1.65455],
        [31.11, -99.98, 58.58, 1.69299],
    ]) {
        for (i, value) in expected.into_iter().enumerate() {
            assert!((f32_at(row, 4 * i) - value).abs() < 0.01, "a30 hatch start field {i}");
        }
    }
    let scenery = child(s, &s.nodes[0], 0x50);
    let places = child(b, &b.nodes[0], 0x140);
    let defs = child(b, &b.nodes[0], 0x138);
    for (index, x, named) in [(172, 31.4845, true), (168, -14.3115, false)] {
        let prop = scenery.bytes.chunks_exact(scenery.size as usize).nth(index).unwrap();
        assert!((f32_at(prop, 8) - x).abs() < 0.001);
        assert_eq!(i16_at(prop, 2) >= 0, named);
        // The source has six solid nodes. A small detail alone would
        // register a contact but leave the 374-surface hull open.
        let mut surfaces: Vec<_> = places.bytes.chunks_exact(places.size as usize)
            .filter(|p| p[0x28..0x34] == prop[8..0x14])
            .map(|part| {
                let def = i16_at(part, 0x34) as usize * defs.size as usize;
                let slot = child(b, defs, def as u32 + 0xb0);
                assert_eq!(u32_at(&slot.bytes, 0x30), u32::MAX, "wreck material owner");
                u32_at(&defs.bytes, def + 0x70 + 5 * 8)
            })
            .collect();
        surfaces.sort_unstable();
        assert_eq!(surfaces, [8, 8, 8, 8, 11, 374], "a30 wreck {index}");
    }
}

/// The lifepod crash includes both automatic bodies and scripted ones.
/// The gunner, shotgun passenger and Chief spawn alive on the same map.
fn check_lifepod_bipeds(scenario: &tags::repo::LooseTag) {
    use tags::bytes::u32_at;
    use tags::repo::Body;

    let Body::Tree(tree) = &scenario.body else {
        panic!("expected a scenario tree");
    };
    let bipeds = child(tree, &tree.nodes[0], 0x60);
    assert_eq!((bipeds.count, bipeds.size), (21, 0x54));
    for (i, row) in bipeds.bytes.chunks_exact(0x54).enumerate() {
        let scripted = matches!(i, 0 | 1 | 11..=15);
        let dead = !matches!(i, 0 | 1 | 11);
        assert_eq!(
            u32_at(row, 4) & 1,
            u32::from(scripted),
            "a30 biped {i} timing"
        );
        assert_eq!(u32_at(row, 0x50), u32::from(dead), "a30 biped {i} death");
    }
}

fn child<'a>(
    tree: &'a tags::repo::Tree,
    parent: &tags::repo::Node,
    offset: u32,
) -> &'a tags::repo::Node {
    parent
        .fields
        .iter()
        .find_map(|(at, value)| match value {
            tags::repo::Value::Block(i) if *at == offset => tree.nodes.get(*i as usize),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing block at {offset:#x}"))
}

/// Both exterior swamps fit individually. Loading them together with
/// every interior leaves no room for the player and the insertion ship.
fn check_swamp_scenery(scenario: &tags::repo::LooseTag) {
    use tags::bytes::{i16_at, u32_at};
    use tags::repo::Body;

    let Body::Tree(tree) = &scenario.body else {
        panic!("expected a scenario tree");
    };
    let scenery = child(tree, &tree.nodes[0], 0x50);
    assert_eq!(scenery.count, 1523);
    let mut resident = [0; 6];
    for row in scenery.bytes.chunks_exact(scenery.size as usize) {
        let origin = i16_at(row, 0x2c);
        if i16_at(row, 2) != -1 || u32_at(row, 4) & 1 != 0 {
            assert_eq!(origin, -1, "script target with a restricted origin");
        }
        if u32_at(row, 4) & 1 == 0 {
            assert_eq!(&row[0x2e..=0x30], &[6, 1, 0]);
            for (bsp, count) in resident.iter_mut().enumerate() {
                if origin == -1 || origin == bsp as i16 {
                    *count += 1;
                }
            }
        }
    }
    assert_eq!(resident, [698, 175, 140, 141, 152, 727]);
}

/// The visible a50 rock beside the landing and its two physics query paths.
fn check_rock_instances(scenario: &tags::repo::LooseTag, exterior: &tags::repo::LooseTag) {
    use tags::bytes::{f32_at, i16_at, u32_at};
    use tags::repo::{Body, Node, Value};

    let (Body::Tree(s), Body::Tree(b)) = (&scenario.body, &exterior.body) else {
        panic!("expected scenario and BSP trees");
    };
    let scenery = child(s, &s.nodes[0], 0x50);
    let rock = scenery.bytes.chunks_exact(scenery.size as usize).nth(27).unwrap();
    assert!((f32_at(rock, 8) - 36.138).abs() < 0.001);
    let root = &b.nodes[0];
    let places = child(b, root, 0x140);
    let [(index, instance)] = places.bytes.chunks_exact(places.size as usize).enumerate()
        .filter(|(_, p)| p[0x28..0x34] == rock[8..0x14]).collect::<Vec<_>>()[..] else {
            panic!("the landing rock needs exactly one contact shape");
        };
    let defs = child(b, root, 0x138);
    let def = i16_at(instance, 0x34) as usize * defs.size as usize;
    assert_eq!(u32_at(&defs.bytes, def + 0xb0), 1, "physics slot");
    let slot = child(b, defs, def as u32 + 0xb0);
    assert_eq!(u32_at(&slot.bytes, 0x30), u32::MAX, "rock material owner");
    assert_eq!(u32_at(&defs.bytes, def + 0x70 + 5*8), 174, "source surfaces");
    let keys = |node: &Node| h1_convert::structure::leaf_order(&mopp::Code::parse(&node.bytes).unwrap());
    assert!(keys(child(b, root, 0x1e0)).contains(&mopp::geom::instance_key(index)));
    let clusters = child(b, root, 0x9c);
    let code = child(b, clusters, 11 * clusters.size + 0xa8);
    assert!(keys(code).contains(&(index as u32)), "landing cluster query");
    let pf = child(b, root, 0xc4);
    assert_eq!(u32_at(&pf.bytes, 0x40), places.count);
    let variants: std::collections::HashSet<_> = scenery.fields.iter().filter_map(|(at, v)| match v {
        Value::String(name) if *at % scenery.size == 0x34 && name.starts_with("h1_shape_") => Some(name),
        _ => None,
    }).collect();
    assert!(variants.len() >= 5, "all five redrock shapes should be used");
}
