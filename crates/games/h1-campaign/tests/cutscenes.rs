//! Halo 1's cutscenes in the converted levels, from the owner's discs
//! (`$H1_ISO`, `$H2_DISC`). Surveys print counts, offsets and tag names
//! only; nothing is written to disk.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Cursor};

use h1_campaign::scripts::translate::Kind;

const LEVELS: [&str; 10] = [
    "a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40",
];

fn disc(var: &str, name: &str) -> String {
    std::env::var(var)
        .unwrap_or_else(|_| format!("{}/../../../disc/{name}", env!("CARGO_MANIFEST_DIR")))
}

fn levels() -> Vec<String> {
    std::env::var("H1_LEVELS")
        .map(|s| s.split(',').map(String::from).collect())
        .unwrap_or_else(|_| LEVELS.iter().map(|s| (*s).to_owned()).collect())
}

fn h1_iso() -> xiso::Xiso<BufReader<File>> {
    xiso::Xiso::open(BufReader::new(
        File::open(disc("H1_ISO", "halo1.iso")).unwrap(),
    ))
    .unwrap()
}

fn h1_level(name: &str) -> h1_map::H1Map {
    let mut iso = h1_iso();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = d.map(name).unwrap().clone();
    h1_map::H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(d.bump_palette.clone().ok())
}

fn h2_iso() -> xiso::Xiso<BufReader<File>> {
    xiso::Xiso::open(BufReader::new(
        File::open(disc("H2_DISC", "halo2.iso")).unwrap(),
    ))
    .unwrap()
}

fn h2_scenarios() -> (Vec<u8>, Vec<hs::Scenario>) {
    let mut iso = h2_iso();
    let e = iso.find("default.xbe").unwrap();
    let xbe = iso.read(&e).unwrap();
    let mut out = Vec::new();
    for e in iso
        .entries()
        .unwrap()
        .into_iter()
        .filter(|e| !e.is_dir && e.path.ends_with(".map"))
    {
        let mut m = map::Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
        out.push(hs::Scenario::read(&mut m).unwrap());
        if std::env::var("DUMP_H2").is_err() {
            continue;
        }
        // The block at scnr +0x100 (stride 0x34): Halo 1's recorded
        // animation element (0x40) with its data reference in Halo 2's
        // 8-byte form, if that is what it is.
        let tag = m.scenario().unwrap().clone();
        let addr = tag.location.unwrap().address;
        let bytes = m.read_tag_bytes(tag.id).unwrap();
        let w = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        // Root blocks whose first element starts with a printable name of
        // 4..32 bytes: the candidates for the recorded animations block.
        let layouts = std::fs::read_to_string(format!(
            "{}/../../formats/tags/src/schema/layouts.txt",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        for l in layouts
            .split("\ngroup ")
            .find(|g| g.starts_with("scnr "))
            .unwrap()
            .lines()
            .filter(|l| l.starts_with("  0x") && !l.starts_with("   "))
        {
            let f: Vec<_> = l.split_whitespace().collect();
            if f.get(1) != Some(&"block") {
                continue;
            }
            let field = usize::from_str_radix(&f[0][2..], 16).unwrap();
            let stride = usize::from_str_radix(&f[2][2..], 16).unwrap();
            let (n, a) = (w(field), w(field + 4));
            if n == 0 || a < addr || (a - addr) as usize + stride > bytes.len() || stride < 0x28 {
                continue;
            }
            let e0 = &bytes[(a - addr) as usize..(a - addr) as usize + stride];
            let len = e0.iter().position(|&c| c == 0).unwrap_or(0);
            if (4..32).contains(&len) && e0[..len].iter().all(|c| c.is_ascii_graphic()) {
                println!(
                    "{}: named block {field:#x} stride {stride:#x} count {n} [0] {:?}",
                    e.path,
                    String::from_utf8_lossy(&e0[..len])
                );
            }
        }
        let (count, at) = (w(0x100), w(0x104));
        if count > 0 && at >= addr && ((at - addr) as usize) < bytes.len() {
            let e0 = (at - addr) as usize;
            let el = &bytes[e0..e0 + 0x34];
            let name_end = el.iter().position(|&c| c == 0).unwrap_or(32).min(32);
            println!(
                "{}: scnr+0x100 {count}, [0] name {:?} bytes 20..34 {:02x?}",
                e.path,
                String::from_utf8_lossy(&el[..name_end]),
                &el[0x20..0x34]
            );
        } else {
            println!("{}: scnr+0x100 {count}", e.path);
        }
    }
    (xbe, out)
}

/// Halo 1 builtins a cutscene uses.
const CUTSCENE_BUILTINS: &[&str] = &[
    "custom_animation",
    "custom_animation_list",
    "unit_custom_animation_at_frame",
    "object_set_custom_animation",
    "scenery_animation_start",
    "scenery_animation_start_at_frame",
    "unit_stop_custom_animation",
    "unit_is_playing_custom_animation",
    "unit_get_custom_animation_time",
    "object_animation_start",
    "recording_play",
    "recording_play_and_delete",
    "recording_play_and_hover",
    "recording_kill",
    "recording_time",
    "camera_set",
    "camera_set_relative",
    "camera_set_animation",
    "camera_set_first_person",
    "camera_set_dead",
    "camera_control",
    "camera_time",
    "sound_impulse_start",
    "sound_impulse_time",
    "sound_impulse_stop",
    "sound_looping_start",
    "sound_looping_stop",
    "cinematic_start",
    "cinematic_stop",
    "cinematic_set_title",
    "cinematic_set_title_delayed",
    "cinematic_show_letterbox",
    "cinematic_screen_effect_start",
    "cinematic_screen_effect_stop",
    "cinematic_screen_effect_set_convolution",
    "cinematic_screen_effect_set_filter",
    "cinematic_screen_effect_set_video",
    "cinematic_suppress_bsp_object_creation",
    "fade_in",
    "fade_out",
    "show_hud",
    "player_enable_input",
    "player_camera_control",
    "switch_bsp",
    "object_create",
    "object_create_anew",
    "object_destroy",
    "object_teleport",
    "object_beautify",
    "object_pvs_activate",
    "object_pvs_set_camera",
    "unit_set_emotion",
    "unit_set_emotional_state",
    "objects_attach",
    "objects_detach",
    "unit_enter_vehicle",
    "unit_exit_vehicle",
    "unit_suspended",
    "object_hide",
    "unit_close",
    "unit_open",
    "vehicle_hover",
    "vehicle_load_magic",
    "vehicle_unload",
    "object_set_facing",
    "unit_set_desired_flashlight_state",
    "sound_class_set_gain",
];

/// Every builtin call in a level's scripts: (builtin index, argument
/// datums).
fn calls(t: &h1_campaign::scripts::Tables) -> Vec<(u16, Vec<hs::Node>)> {
    let mut out = Vec::new();
    for n in t.nodes.iter().filter(|n| n.live()) {
        if n.atom() || n.script_call() {
            continue;
        }
        let Ok(head) = t.node(hs::Datum(n.data())) else {
            continue;
        };
        let mut args = Vec::new();
        let mut a = head.next();
        while a != hs::Datum::NULL {
            let Ok(x) = t.node(a) else { break };
            args.push(*x);
            a = x.next();
        }
        out.push((n.opcode(), args));
    }
    out
}

fn token(t: &h1_campaign::scripts::Tables, n: &hs::Node) -> String {
    t.string(n.string_offset()).unwrap_or("?").to_owned()
}

/// What each level's cutscenes call, how each builtin carries over to
/// Halo 2, which animation graphs and animations they name, and the
/// recorded-animation block. Prints names of tags and builtins only.
#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn cutscene_survey() {
    let mut iso = h1_iso();
    let e = iso.find("/default.xbe").unwrap();
    let h1_xbe = iso.read(&e).unwrap();
    let catalog = h1_campaign::scripts::Catalog::from_xbe(&xbe::Xbe::parse(&h1_xbe).unwrap()).unwrap();
    let (h2_xbe, scenarios) = h2_scenarios();
    let mut c = hs::Catalog::from_xbe(&xbe::Xbe::parse(&h2_xbe).unwrap()).unwrap();
    for s in &scenarios {
        c.observe(s).unwrap();
    }
    let target = h1_campaign::scripts::translate::Target::from_catalog(&c);
    let table = h1_campaign::scripts::translate::Table::build(&catalog, &target);

    println!("== builtins");
    for name in CUTSCENE_BUILTINS {
        let Some(i) = catalog.index_of(name) else {
            println!("{name}: not in Halo 1");
            continue;
        };
        let f = catalog.function(i).unwrap();
        let tr = table.builtin(i).unwrap();
        let sig: Vec<_> = f
            .parameters
            .iter()
            .map(|&p| catalog.type_name(p).unwrap_or("?"))
            .collect();
        let h2 = tr.target.as_ref().map(|(n, b)| {
            let p: Vec<_> = b
                .parameters
                .iter()
                .map(|&p| c.type_name(p).unwrap_or("?"))
                .collect();
            format!(
                "{n}#{} ({}) -> {}",
                b.index,
                p.join(" "),
                c.type_name(b.return_type).unwrap_or("?")
            )
        });
        println!(
            "{name} ({}) -> {}: {:?} {:?} {:?}",
            sig.join(" "),
            catalog.type_name(f.return_type).unwrap_or("?"),
            tr.kind,
            h2,
            tr.reason
        );
    }
    if std::env::var("DUMP_H2").is_ok() {
        for (j, f) in c.functions().iter().enumerate() {
            let p: Vec<_> = f
                .parameters()
                .iter()
                .map(|&p| c.type_name(p).unwrap_or("?"))
                .collect();
            println!(
                "h2fn #{j} {} ({}) -> {} flags {}",
                f.name().unwrap_or("-"),
                p.join(" "),
                c.type_name(f.return_type()).unwrap_or("?"),
                f.flags()
            );
        }
        for (j, f) in catalog.functions().iter().enumerate() {
            let p: Vec<_> = f
                .parameters
                .iter()
                .map(|&p| catalog.type_name(p).unwrap_or("?"))
                .collect();
            println!(
                "h1fn #{j} {} ({}) -> {}",
                f.name,
                p.join(" "),
                catalog.type_name(f.return_type).unwrap_or("?")
            );
        }
        return;
    }
    println!("== Halo 2 types with cutscene/recording/animation in the name");
    for (i, t) in c.types().iter().enumerate() {
        if t.contains("record") || t.contains("cutscene") || t.contains("animation") {
            println!("  type {i} {t}");
            for (j, f) in c.functions().iter().enumerate() {
                if f.parameters().contains(&(i as u16)) || f.return_type() == i as u16 {
                    let p: Vec<_> = f
                        .parameters()
                        .iter()
                        .map(|&p| c.type_name(p).unwrap_or("?"))
                        .collect();
                    println!(
                        "    #{j} {:?} ({}) -> {} usage {:?}",
                        f.name(),
                        p.join(" "),
                        c.type_name(f.return_type()).unwrap_or("?"),
                        f.usage()
                    );
                }
            }
        }
    }

    // How retail Halo 2 names a custom animation: a few string ID atoms
    // under calls of the animation builtins (their shape only matters).
    let named = c.named_functions();
    let anim_h2: BTreeSet<u16> = named
        .iter()
        .filter(|(_, n)| n.contains("custom_animation") || n.contains("animation_start"))
        .map(|(i, _)| *i)
        .collect();
    let mut shown = 0;
    for s in &scenarios {
        for n in s.nodes().iter().filter(|n| n.live() && !n.atom()) {
            if !anim_h2.contains(&n.opcode()) || n.script_call() || shown >= 6 {
                continue;
            }
            let mut a = s
                .node(hs::Datum(n.data()))
                .map(|h| h.next())
                .unwrap_or(hs::Datum::NULL);
            let mut toks = Vec::new();
            while a != hs::Datum::NULL {
                let Ok(x) = s.node(a) else { break };
                toks.push(s.string(x.string_offset()).unwrap_or("?").to_owned());
                a = x.next();
            }
            println!("  h2 {}: {toks:?}", named[&n.opcode()]);
            shown += 1;
        }
    }

    let anim_builtins = [
        "custom_animation",
        "unit_custom_animation_at_frame",
        "object_set_custom_animation",
        "scenery_animation_start",
        "scenery_animation_start_at_frame",
        "camera_set_animation",
        "custom_animation_list",
    ];
    for level in levels() {
        let h1 = h1_level(&level);
        let t = h1_campaign::scripts::Tables::read(&h1).unwrap();
        let all = calls(&t);
        let mut counts: BTreeMap<String, (usize, Kind)> = BTreeMap::new();
        let mut graphs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut objects_by_graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut impulse = 0;
        let mut impulse_sounds = BTreeSet::new();
        for (i, args) in &all {
            let Ok(f) = catalog.function(*i) else {
                continue;
            };
            if !CUTSCENE_BUILTINS.contains(&f.name.as_str()) {
                continue;
            }
            let kind = table.builtin(*i).unwrap().kind;
            counts.entry(f.name.clone()).or_insert((0, kind)).0 += 1;
            if anim_builtins.contains(&f.name.as_str()) {
                let toks: Vec<_> = args.iter().map(|a| token(&t, a)).collect();
                let (obj, graph, anim) = if f.name == "camera_set_animation" {
                    (
                        String::from("<camera>"),
                        toks.first().cloned(),
                        toks.get(1).cloned(),
                    )
                } else {
                    (toks[0].clone(), toks.get(1).cloned(), toks.get(2).cloned())
                };
                if let (Some(g), Some(a)) = (graph, anim) {
                    graphs.entry(g.clone()).or_default().insert(a);
                    objects_by_graph.entry(g).or_default().insert(obj);
                }
            }
            if f.name == "sound_impulse_time" {
                impulse += 1;
                if let Some(a) = args.first() {
                    impulse_sounds.insert(token(&t, a));
                }
            }
        }
        println!("== {level}");
        for (n, (k, kind)) in &counts {
            println!("  {n}: {k} ({kind:?})");
        }
        println!(
            "  sound_impulse_time: {impulse} calls over {} sounds",
            impulse_sounds.len()
        );
        let antr = h1_map::Group::new(b"antr");
        let mut total_nodes = 0;
        for (g, anims) in &graphs {
            let Some(tag) = h1.find(antr, g) else {
                println!(
                    "  graph {g}: not in the map ({} animations named)",
                    anims.len()
                );
                continue;
            };
            let graph = h1_assets::models::h1::Graph::read(&h1, tag.data_address).unwrap();
            let named: Vec<_> = anims
                .iter()
                .filter(|a| {
                    graph
                        .animations
                        .iter()
                        .any(|x| x.name.eq_ignore_ascii_case(a))
                })
                .collect();
            total_nodes += graph.nodes.len();
            println!(
                "  graph {g}: {} nodes, {} animations ({} named, {} found), objects {:?}",
                graph.nodes.len(),
                graph.animations.len(),
                anims.len(),
                named.len(),
                objects_by_graph[g].iter().take(4).collect::<Vec<_>>()
            );
        }
        let _ = total_nodes;
        // Recorded animations: Halo 1 scnr +0x36c, 0x40 each.
        let scnr = h1.tag_data(h1.scenario()).unwrap();
        let count = u32::from_le_bytes(scnr[0x36c..0x370].try_into().unwrap());
        println!("  recorded animations: {count}");
    }
}

fn scripting() -> h1_campaign::Scripting {
    let mut iso = h1_iso();
    let e = iso.find("/default.xbe").unwrap();
    let h1_xbe = iso.read(&e).unwrap();
    let (h2_xbe, scenarios) = h2_scenarios();
    h1_campaign::Scripting::new(&h1_xbe, &h2_xbe, &scenarios).unwrap()
}

#[test]
fn default_campaign_cinematics_play_every_authored_path() {
    use h1_campaign::scripts::compile::Cutscenes;
    for level in LEVELS {
        assert_eq!(h1_campaign::cutscenes::policy(&Default::default(), level), Cutscenes::Play);
    }
    assert_eq!(Cutscenes::default(), Cutscenes::Play);
}

/// A converted enter-vehicle call must use the exact seat label on the
/// vehicle it names. Check the source placements, vehicle presets and
/// rebuilt seat names on all ten campaign levels.
#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn seat_names_name_seats_the_vehicles_carry() {
    use h1_campaign::scenario::h1 as scnr;
    use h1_campaign::scripts::compile::SEAT_NAME;
    let s = scripting();
    let enter = s.target.builtins["unit_enter_vehicle"].index;
    let mut matched = 0;
    for level in levels() {
        let h1 = h1_level(&level);
        let t = h1_campaign::scripts::Tables::read(&h1).unwrap();
        let compiled = h1_campaign::scripts::compile::compile(
            &t,
            &s.catalog,
            &s.table,
            &s.target,
            h1_campaign::scripts::compile::Missing::Stub,
            &[],
        )
        .unwrap();
        let sc = h1.tag_data(h1.scenario()).unwrap();
        let space = h1.tag_space();
        let names = space.block_at(sc, scnr::OBJECT_NAMES.0, scnr::OBJECT_NAMES.1).unwrap();
        let vehicles = space.block_at(sc, scnr::VEHICLES.0, scnr::VEHICLES.1).unwrap();
        let palette = space.block_at(sc, scnr::VEHICLE_PALETTE.0, scnr::VEHICLE_PALETTE.1).unwrap();
        let base = 0x8000_0000;
        let decoded = hs::Scenario::decode(&compiled.scenario_bytes(base), base).unwrap();
        let hooks: BTreeMap<_, _> = compiled.hooks.iter().map(|h| (h.slot, h)).collect();
        for call in decoded.nodes().iter().filter(|n| !n.atom() && !n.script_call() && n.opcode() == enter) {
            let head = decoded.node(hs::Datum(call.data())).unwrap();
            let rider = decoded.node(head.next()).unwrap();
            let vehicle_datum = rider.next();
            let seat_datum = decoded.node(vehicle_datum).unwrap().next();
            let vehicle = hooks[&(vehicle_datum.slot() as u16)];
            let seat = hooks[&(seat_datum.slot() as u16)];
            assert_eq!(seat.h1_type, SEAT_NAME);
            let name = names.iter().find(|entry| {
                let len = entry[..32].iter().position(|&c| c == 0).unwrap_or(32);
                entry[..len].eq_ignore_ascii_case(vehicle.token.as_bytes())
            }).unwrap_or_else(|| panic!("{level}: vehicle {:?} has no name", vehicle.token));
            let index = u16::from_le_bytes([name[0x22], name[0x23]]);
            let placement = vehicles[usize::from(index)];
            let index = u16::from_le_bytes([placement[0], placement[1]]);
            let tag = h1_map::TagRef::read(palette[usize::from(index)], 0).unwrap();
            let unit = h1_objects::h1::Unit::read(&h1, h1.tag(tag.id).unwrap()).unwrap();
            let expected = h1_assets::models::names::mode_name(&seat.token);
            assert!(
                unit.seats.iter().any(|s| h1_objects::rebuild::seat_names(s, &[]).label == expected),
                "{level}: vehicle {:?} has no seat {expected:?}",
                vehicle.token
            );
            matched += 1;
        }
    }
    assert!(matched > 0);
}

/// The equipment adapter's starting profiles resolve in rebuilt scenario
/// order. Check the spelling against the source's encoded index.
#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn player_add_equipment_names_rebuilt_profiles() {
    let scripting = scripting();
    let add = scripting.catalog.index_of("player_add_equipment").unwrap();
    let mut count = 0;
    for level in levels() {
        let h1 = h1_level(&level);
        let profiles = h1_campaign::profiles::read(&h1).unwrap();
        let tables = h1_campaign::scripts::Tables::read(&h1).unwrap();
        for (index, args) in calls(&tables).into_iter().filter(|(index, _)| *index == add) {
            let name = tables.string(args[1].string_offset()).unwrap();
            let expected = u32::from(args[1].data() as u16);
            assert_eq!(
                h1_campaign::profiles::script_index(&profiles, name),
                Some(expected),
                "{level}: builtin {index} profile {name:?}",
            );
            count += 1;
        }
    }
    assert!(count > 0);
}

/// The converted map's own bytes as the one raw resource file.
struct LocalResource(Vec<u8>);

impl tags::sound::ResourceReader for LocalResource {
    fn check(&self, p: map::RawPointer, size: u32) -> tags::Result<()> {
        match self.0.get(p.offset as usize..p.offset as usize + size as usize) {
            Some(_) => Ok(()),
            None => Err(tags::Error::Invalid("resource past the end of the map")),
        }
    }
    fn read_raw(&mut self, p: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.check(p, size)?;
        Ok(self.0[p.offset as usize..(p.offset + size) as usize].to_vec())
    }
}

/// The builtins that start a named animation of a graph on an object
/// (object, graph, animation, ...).
const ANIMATION_CALLS: &[&str] = &[
    "custom_animation",
    "custom_animation_loop",
    "custom_animation_list",
    "unit_custom_animation_at_frame",
    "scenery_animation_start",
    "scenery_animation_start_at_frame",
];

/// What a level's scripts ask of an animation graph: (graph, animation)
/// of every call of [`ANIMATION_CALLS`] that names both with literals.
fn animation_requests(
    t: &h1_campaign::scripts::Tables,
    c: &h1_campaign::scripts::Catalog,
) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for (i, args) in calls(t) {
        let Ok(f) = c.function(i) else { continue };
        if !ANIMATION_CALLS.contains(&f.name.as_str()) || args.len() < 3 {
            continue;
        }
        if args[1].atom() && args[2].atom() {
            out.insert((token(t, &args[1]), token(t, &args[2])));
        }
    }
    out
}

/// Halo 2's lookup of an animation by name in the converted graph of a
/// Halo 1 graph `tag` (`0x001dd0b0`: the first record of the graph's
/// animations whose name is the string ID), and what the engine does with
/// the record it finds: the clip reads, has frames, and samples every frame
/// to Halo 1's own rotations.
fn requested_animation_problems(h1: &h1_map::H1Map, graph: &str, animation: &str) -> Vec<String> {
    use h1_assets::models::{h1 as h1m, jmad};
    let tag = match h1.find(h1_map::Group::new(b"antr"), graph) {
        Some(t) => t,
        None => return vec![format!("{graph}: no such graph")],
    };
    let source = h1m::Graph::read(h1, tag.data_address).unwrap();
    let Some(index) = source
        .animations
        .iter()
        .position(|a| a.name.eq_ignore_ascii_case(animation))
    else {
        return vec![format!("{graph}: no animation {animation:?}")];
    };
    let model = match source.nodes.is_empty() {
        true => h1
            .tags()
            .iter()
            .find(|m| {
                m.group == h1_map::Group::new(b"mode")
                    && h1m::Model::read(h1, m.data_address)
                        .is_ok_and(|m| m.node_list_checksum == source.animations[index].node_list_checksum)
            }),
        false => None,
    };
    let mut set = map::build::TagSet::new(map::CacheType::Campaign, "a10", "a10");
    let mut opts = jmad::GraphOptions::default();
    let parent = h1_assets::models::graph_parent(h1, tag).unwrap();
    if let Some(p) = &parent {
        let (_, report, conv) = h1_assets::models::graph_from_map(h1, p, None).unwrap();
        let id = conv.install(&mut set, &p.name).unwrap();
        opts.parents.push(jmad::Parent { id, report });
    }
    let (_, _, converted) = h1_assets::models::graph_from_map_with(h1, tag, model, &opts).unwrap();
    let id = converted.install(&mut set, &tag.name).unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut m = map::Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let g = tags::anim::AnimationGraph::read(&mut m, id).unwrap();
    let strings = m.strings().to_vec();
    let want = jmad::animation_names(&source)[index].0.full();
    let mut out = Vec::new();
    // A cinematic graph of a character names that character's graph, and
    // the idle and talk actions it holds are reachable through it.
    if let Some(p) = &parent {
        if g.inheritance.len() != 1 {
            out.push(format!("{graph}: {} inherited graphs, {} is its character's", g.inheritance.len(), p.name));
        }
        for wanted in ["idle", "talk"] {
            let inherited = g.modes.iter().flat_map(|m| &m.classes).flat_map(|c| &c.types).any(|t| {
                t.actions.iter().chain(&t.overlays).any(|a| {
                    a.graph_index == 0 && a.name.resolve(&strings).ok().flatten() == Some(wanted)
                })
            });
            if !inherited {
                out.push(format!("{graph}: no inherited {wanted:?}"));
            }
        }
    }
    let found = g.find_animation(&strings, &want);
    if found != Some(index) {
        out.push(format!("{graph} {animation:?}: the engine's lookup of {want:?} finds {found:?}, not record {index}"));
        return out;
    }
    let record = &g.animations[index];
    let a = &source.animations[index];
    if a.frame_count == 0 || record.frame_count != a.frame_count as i16 {
        out.push(format!("{graph} {animation:?}: {} frames, Halo 1 has {}", record.frame_count, a.frame_count));
    }
    if usize::from(record.node_count) != source.nodes.len().max(a.node_count as usize) {
        out.push(format!("{graph} {animation:?}: {} nodes", record.node_count));
    }
    let resource = g.read_resource(0, &mut LocalResource(bytes)).unwrap();
    out.extend(g.engine_problems(index, &resource).into_iter().map(|p| format!("{graph} {animation:?}: {p}")));
    let clip = g.clip_from_shared(index, &resource).unwrap();
    for f in 0..a.frame_count as usize {
        let pose = clip.sample_frame(f).unwrap();
        for (n, (got, want)) in pose.nodes.iter().zip(&a.frames[f]).enumerate() {
            if a.kind == h1m::AnimType::Base || got.has_rotation {
                let dot: f32 = got.rotation.iter().zip(want.rotation).map(|(x, y)| x * y).sum();
                if dot.abs() < 0.9995 {
                    out.push(format!("{graph} {animation:?}: frame {f} node {n} rotation differs (dot {dot})"));
                    return out;
                }
            }
        }
    }
    out
}

/// What a10's scripts ask of its animation graphs resolves in the converted
/// graphs: each named clip is found by the engine's lookup and has Halo 1's
/// frames, and a cinematic graph of a character inherits that character's
/// graph, so the character's idle and talk actions stay reachable once
/// `custom_animation` binds the cinematic graph (E: `0x0011b520` binds it
/// and never restores the character's; `0x001cb520` looks actions up on
/// the bound graph).
#[test]
#[ignore = "reads disc/halo1.iso"]
fn a10_cutscene_animation_calls_resolve_in_the_converted_graphs() {
    let mut iso = h1_iso();
    let e = iso.find("/default.xbe").unwrap();
    let h1_xbe = iso.read(&e).unwrap();
    let catalog = h1_campaign::scripts::Catalog::from_xbe(&xbe::Xbe::parse(&h1_xbe).unwrap()).unwrap();
    let h1 = h1_level("a10");
    let t = h1_campaign::scripts::Tables::read(&h1).unwrap();
    let requests = animation_requests(&t, &catalog);
    assert!(requests.len() > 50, "a10 names {} animations", requests.len());
    let problems: Vec<String> = requests
        .iter()
        .flat_map(|(g, a)| requested_animation_problems(&h1, g, a))
        .collect();
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
    let cinematic = requests
        .iter()
        .filter(|(g, _)| g.starts_with("cinematics\\animations\\"))
        .count();
    assert!(cinematic > 20, "{cinematic} cinematic requests");
    let inheriting = requests
        .iter()
        .filter(|(g, _)| {
            let tag = h1.find(h1_map::Group::new(b"antr"), g).unwrap();
            h1_assets::models::graph_parent(&h1, tag).unwrap().is_some()
        })
        .count();
    assert!(inheriting > 10, "only {inheriting} requested graphs inherit a character graph");
}

/// What a10's cryotube does when `(unit_open cryotube_1)` opens it: its
/// converted graph holds Halo 1's `opening` as Halo 2's `combat:opening`
/// (the name every retail opening and closing record has, on
/// `combat:any:any`), the door node swings from closed through a wide arc
/// over Halo 1's 154 frames while the frame node stays put, the clip is
/// the whole of Halo 1's, and the door's sound plays on the frame Halo 1
/// plays it.
#[test]
#[ignore = "reads disc/halo1.iso"]
fn a10_cryotube_opens_through_its_door_swing() {
    use h1_assets::models::{h1 as h1m, jmad, sounds};
    let h1 = h1_level("a10");
    let name = r"levels\a10\devices\cryotube\cryotube";
    let tag = h1.find(h1_map::Group::new(b"antr"), name).unwrap();
    let source = h1m::Graph::read(&h1, tag.data_address).unwrap();
    assert_eq!(source.animations.len(), 1);
    assert_eq!(source.nodes.len(), 2, "frame and door");
    let want = jmad::animation_names(&source)[0].0.clone();
    assert_eq!(want.full(), "combat:opening");
    assert_eq!((want.mode.as_str(), want.class.as_str(), want.kind.as_str()), ("combat", "any", "any"));
    assert!(requested_animation_problems(&h1, name, "stand opening").is_empty());

    let (_, _, converted) = h1_assets::models::graph_from_map(&h1, tag, None).unwrap();
    let mut set = map::build::TagSet::new(map::CacheType::Campaign, "a10", "a10");
    let id = converted.install(&mut set, name).unwrap();
    let (bytes, _) = set.build().unwrap();
    let mut m = map::Map::from_reader(Cursor::new(bytes.clone())).unwrap();
    let g = tags::anim::AnimationGraph::read(&mut m, id).unwrap();
    let resource = g.read_resource(0, &mut LocalResource(bytes)).unwrap();
    let clip = g.clip_from_shared(0, &resource).unwrap();
    let frames = source.animations[0].frame_count as usize;
    assert_eq!(frames, 154);
    let first = clip.sample_frame(0).unwrap();
    let last = clip.sample_frame(frames - 1).unwrap();
    let angle = |a: [f32; 4], b: [f32; 4]| {
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        2.0 * dot.abs().min(1.0).acos().to_degrees()
    };
    let door = angle(first.nodes[1].rotation, last.nodes[1].rotation);
    assert!(door > 30.0, "the door swings {door} degrees");
    assert!(angle(first.nodes[0].rotation, last.nodes[0].rotation) < 1.0, "the frame holds still");
    // Halo 1's rotations, every frame, for the door.
    for f in 0..frames {
        let got = clip.sample_frame(f).unwrap().nodes[1].rotation;
        assert!(angle(got, source.animations[0].frames[f][1].rotation) < 0.2, "frame {f}");
    }
    // The door's sound: one event, on a frame inside the clip.
    let events = sounds::read(&h1, tag).unwrap();
    assert_eq!(events.events.len(), 1, "{:?}", events.events);
    assert!((0..frames as i16).contains(&events.events[0].2));
}
