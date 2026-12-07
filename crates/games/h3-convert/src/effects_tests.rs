//! Effects on invented Halo 3 tag memory: the parts Halo 2 plays are kept,
//! the rest named.

use std::collections::BTreeMap;

use h3_map::def::{Kind as H3Kind, StructDef as H3Def};
use h3_map::tag::{TagMemory, read_root};

use super::*;

#[derive(Default)]
struct Mem(BTreeMap<u32, Vec<u8>>);

impl TagMemory for Mem {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
        let mut out = vec![0u8; len];
        for (&at, bytes) in &self.0 {
            for (i, b) in bytes.iter().enumerate() {
                let a = at as usize + i;
                if a >= addr as usize && a < addr as usize + len {
                    out[a - addr as usize] = *b;
                }
            }
        }
        Ok(out)
    }
}

fn child<'a>(d: &'a H3Def, name: &str) -> &'a H3Def {
    let i = d.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", d.name));
    match &d.fields[i].kind {
        H3Kind::Block(e) => e,
        _ => panic!("{name} is not a block"),
    }
}

fn at(d: &H3Def, name: &str) -> usize {
    d.fields[d.index(name).unwrap_or_else(|| panic!("Halo 3 {} has no {name}", d.name))].offset as usize
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}

fn block(b: &mut [u8], d: &H3Def, name: &str, count: u32, addr: u32) {
    let o = at(d, name);
    put32(b, o, count);
    put32(b, o + 4, addr);
}

/// A tag reference: group, two zero words, datum.
fn tagref(b: &mut [u8], d: &H3Def, name: &str, group: &[u8; 4], datum: u32) {
    let o = at(d, name);
    b[o..o + 4].copy_from_slice(group);
    put32(b, o + 12, datum);
}

const ROOT: u32 = 0x4000_0000;
const EVENTS: u32 = 0x4000_1000;
const PARTS: u32 = 0x4000_2000;
const LOCATIONS: u32 = 0x4000_3000;

/// An effect of one location and one event with `parts` (group, datum)
/// and one particle system.
fn invented(parts: &[(&[u8; 4], u32)]) -> Struct {
    let g = h3_map::def::group(FourCc::new("effe").unwrap()).expect("a Halo 3 effe definition");
    let ed = child(&g.root, "events");
    let pd = child(ed, "parts");
    let ld = child(&g.root, "locations");
    let mut mem = Mem::default();
    let mut root = vec![0u8; g.root.size as usize];
    block(&mut root, &g.root, "locations", 1, LOCATIONS);
    block(&mut root, &g.root, "events", 1, EVENTS);
    root[at(&g.root, "loop_start_event_index")..][..2].copy_from_slice(&(-1i16).to_be_bytes());
    let mut ev = vec![0u8; ed.size as usize];
    block(&mut ev, ed, "parts", parts.len() as u32, PARTS);
    block(&mut ev, ed, "particle_systems", 1, 0x4000_4000);
    let o = at(ed, "skip_fraction");
    ev[o..o + 4].copy_from_slice(&0.25f32.to_be_bytes());
    let mut pb = Vec::new();
    for (group, datum) in parts {
        let mut p = vec![0u8; pd.size as usize];
        tagref(&mut p, pd, "type", group, *datum);
        let o = at(pd, "create_in");
        p[o..o + 2].copy_from_slice(&1u16.to_be_bytes());
        pb.extend(p);
    }
    mem.0.insert(LOCATIONS, vec![0u8; ld.size as usize]);
    mem.0.insert(EVENTS, ev);
    mem.0.insert(PARTS, pb);
    mem.0.insert(ROOT, root);
    read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root
}

fn h2_record(e: &Effect) -> Record {
    defs::from_built(h2_def(), &e.root).unwrap()
}

/// A sound and a damage part are kept as Halo 2 parts of their groups,
/// naming the keys the caller gives; the light and the particle system are
/// named losses; the event's timing and the location's marker carry.
#[test]
fn sound_and_damage_parts_are_kept_lights_and_particles_named() {
    let s = invented(&[(b"snd!", 1), (b"jpt!", 2), (b"ligh", 3)]);
    let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
    let mut asked = Vec::new();
    let e = convert(&s, &["primary_trigger".to_owned()], &mut |group, datum| {
        asked.push((group.to_string(), datum.index()));
        match group.to_string().as_str() {
            "snd!" => Part::Kept(FourCC(*b"snd!"), key(b"snd!", "halo3\\sound\\fire")),
            _ => Part::Kept(FourCC(*b"jpt!"), key(b"jpt!", "halo3\\damage\\kick")),
        }
    })
    .unwrap();
    assert_eq!(asked, vec![("snd!".to_owned(), 1), ("jpt!".to_owned(), 2)], "the light is not asked for");
    assert_eq!(e.parts, 2);
    let r = h2_record(&e);
    let Some(Val::Block(locations)) = r.at("locations") else { panic!("locations") };
    assert_eq!(locations[0].at("marker"), Some(&Val::text("primary_trigger")));
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    assert_eq!(events[0].at("skip_fraction"), Some(&Val::Float(0.25)));
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"snd!").into())));
    assert_eq!(parts[1].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"jpt!").into())));
    assert_eq!(parts[0].at("create_in"), Some(&Val::Int(1)));
    let named: Vec<&TagKey> = (0xfc00_0000u32..).map_while(|i| e.refs.key(map::TagId(i))).collect();
    assert_eq!(named, vec![&key(b"snd!", "halo3\\sound\\fire"), &key(b"jpt!", "halo3\\damage\\kick")]);
    assert!(e.losses.iter().any(|l| l.contains("1 light parts")), "{:?}", e.losses);
    assert!(e.losses.iter().any(|l| l.contains("1 particle systems")), "{:?}", e.losses);
}

/// A part whose tag the caller cannot give is named, and an effect with no
/// part kept says so (the slot that names it stays empty).
#[test]
fn an_effect_with_nothing_halo_2_plays_has_no_parts() {
    let s = invented(&[(b"snd!", 1), (b"ligh", 3), (b"cntl", 4)]);
    let e = convert(&s, &[], &mut |_, _| Part::Lost("not stored".into())).unwrap();
    assert_eq!(e.parts, 0);
    assert!(e.losses.iter().any(|l| l.contains("part snd!: not stored")), "{:?}", e.losses);
    assert!(e.losses.iter().any(|l| l.contains("part cntl left out")), "{:?}", e.losses);
}

fn flash_spec(key: &TagKey) -> crate::particles::SystemSpec {
    let emitter = crate::particles::Emitter {
        start: [1.0; 2],
        rate: [0.0; 2],
        lifespan: [0.1, 0.115],
        velocity: [0.0; 2],
        size: [0.0625; 2],
        scale: [1.0; 2],
        alpha: 1.0,
    };
    crate::particles::spec(&emitter, key, 3, 0.0, 0).unwrap()
}

/// A planned particle system is written as the event's Halo 2 particle
/// system naming its `prt3` by key, the event given one tick; a system the
/// plan left out is named with its reason.
#[test]
fn planned_particle_systems_are_written_and_left_out_ones_named() {
    let s = invented(&[(b"snd!", 1)]);
    let prt3 = TagKey::new(FourCC(*b"prt3"), "halo3\\fx\\flash");
    let snd = TagKey::new(FourCC(*b"snd!"), "halo3\\sound\\fire");
    let sound = |_: FourCc, _: H3Id| Part::Kept(FourCC(*b"snd!"), snd.clone());
    let plan = vec![vec![Ok(flash_spec(&prt3))]];
    let e = convert_with(&s, &[], &mut { sound.clone() }, Some(&plan)).unwrap();
    assert_eq!(e.parts, 2, "the sound and the particle system");
    let r = h2_record(&e);
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(systems)) = events[0].at("particle_systems") else { panic!("systems") };
    assert_eq!(systems.len(), 1);
    assert_eq!(events[0].at("duration_bounds"), Some(&Val::floats(&[h1_objects::particles::TICK; 2])));
    let named: Vec<&TagKey> = (0xfc00_0000u32..).map_while(|i| e.refs.key(map::TagId(i))).collect();
    assert!(named.contains(&&prt3), "{named:?}");
    assert!(e.losses.iter().any(|l| l.contains("palette")), "{:?}", e.losses);
    assert!(!e.losses.iter().any(|l| l.contains("1 particle systems left out")), "{:?}", e.losses);

    let plan = vec![vec![Err("its size is 0".to_owned())]];
    let e = convert_with(&s, &[], &mut { sound }, Some(&plan)).unwrap();
    assert_eq!(e.parts, 1);
    assert!(e.losses.iter().any(|l| l.contains("particle system 0 left out: its size is 0")), "{:?}", e.losses);
}
