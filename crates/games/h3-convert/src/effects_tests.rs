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
    invented_looping(parts, None)
}

/// [`invented`] with the effect's `looping_sound` naming the `lsnd` datum.
fn invented_looping(parts: &[(&[u8; 4], u32)], looping: Option<u32>) -> Struct {
    invented_with_parts(parts, looping, |_, _| {})
}

fn invented_with_parts(
    parts: &[(&[u8; 4], u32)],
    looping: Option<u32>,
    edit: impl Fn(&mut [u8], &H3Def),
) -> Struct {
    let g = h3_map::def::group(FourCc::new("effe").unwrap()).expect("a Halo 3 effe definition");
    let ed = child(&g.root, "events");
    let pd = child(ed, "parts");
    let ld = child(&g.root, "locations");
    let mut mem = Mem::default();
    let mut root = vec![0u8; g.root.size as usize];
    block(&mut root, &g.root, "locations", 1, LOCATIONS);
    block(&mut root, &g.root, "events", 1, EVENTS);
    match looping {
        Some(d) => tagref(&mut root, &g.root, "looping_sound", b"lsnd", d),
        None => put32(&mut root, at(&g.root, "looping_sound") + 12, 0xffff_ffff),
    }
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
        edit(&mut p, pd);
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

/// A sound, a damage and a light part are kept as Halo 2 parts of their
/// groups, naming the keys the caller gives; the particle system is a
/// named loss; the event's timing and the location's marker carry.
#[test]
fn sound_damage_and_light_parts_are_kept_particles_named() {
    let s = invented(&[(b"snd!", 1), (b"jpt!", 2), (b"ligh", 3)]);
    let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
    let mut asked = Vec::new();
    let e = convert(&s, &["primary_trigger".to_owned()], &mut |group, datum| {
        asked.push((group.to_string(), datum.index()));
        match group.to_string().as_str() {
            "snd!" => Part::Kept(FourCC(*b"snd!"), key(b"snd!", "halo3\\sound\\fire")),
            "ligh" => Part::Kept(FourCC(*b"ligh"), key(b"ligh", "halo3\\fx\\flash")),
            _ => Part::Kept(FourCC(*b"jpt!"), key(b"jpt!", "halo3\\damage\\kick")),
        }
    })
    .unwrap();
    assert_eq!(asked, vec![("snd!".to_owned(), 1), ("jpt!".to_owned(), 2), ("ligh".to_owned(), 3)]);
    assert_eq!(e.parts, 3);
    let r = h2_record(&e);
    let Some(Val::Block(locations)) = r.at("locations") else { panic!("locations") };
    assert_eq!(locations[0].at("marker"), Some(&Val::text("primary_trigger")));
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    assert_eq!(events[0].at("skip_fraction"), Some(&Val::Float(0.25)));
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[2].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"ligh").into())));
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"snd!").into())));
    assert_eq!(parts[1].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"jpt!").into())));
    assert_eq!(parts[0].at("create_in"), Some(&Val::Int(1)));
    let named: Vec<&TagKey> = (0xfc00_0000u32..).map_while(|i| e.refs.key(map::TagId(i))).collect();
    assert_eq!(named, vec![&key(b"snd!", "halo3\\sound\\fire"), &key(b"jpt!", "halo3\\damage\\kick"), &key(b"ligh", "halo3\\fx\\flash")]);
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

/// A decs part is kept as a part of type deca naming the key the caller gives.
#[test]
fn a_decal_part_is_kept_as_a_deca_part() {
    let s = invented(&[(b"decs", 7)]);
    let key = TagKey::new(FourCC(*b"deca"), "halo3\\fx\\decals\\bullet");
    let e = convert(&s, &[], &mut |g, d| {
        assert_eq!((g.to_string().as_str(), d.index()), ("decs", 7));
        Part::Kept(FourCC(*b"deca"), key.clone())
    })
    .unwrap();
    assert_eq!(e.parts, 1);
    let r = h2_record(&e);
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"deca").into())));
    assert_eq!(e.refs.key(map::TagId(0xfc00_0000)), Some(&key));
}

fn invented_decs(overlap: i32, lifespan: [f32; 2], elements: u32) -> Struct {
    const SYS: u32 = 0x4000_6000;
    let g = h3_map::def::group(FourCc::new("decs").unwrap()).expect("a Halo 3 decs definition");
    let sd = child(&g.root, "decal_system");
    let mut mem = Mem::default();
    let mut root = vec![0u8; g.root.size as usize];
    block(&mut root, &g.root, "decal_system", elements, SYS);
    put32(&mut root, at(&g.root, "maximum_overlapping"), overlap as u32);
    let mut sys = vec![0u8; sd.size as usize * elements as usize];
    for e in 0..elements as usize {
        let base = sd.size as usize * e;
        let grow = 0.1 * e as f32;
        for (name, v) in [("radius", [0.25 + grow, 0.35 + grow]), ("lifespan", lifespan), ("decay_time", [2.0, 4.0])] {
            put32(&mut sys, base + at(sd, name), v[0].to_bits());
            put32(&mut sys, base + at(sd, name) + 4, v[1].to_bits());
        }
    }
    mem.0.insert(SYS, sys);
    mem.0.insert(ROOT, root);
    read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root
}

fn look(bitmap: &TagKey, blend: &str) -> Option<DecalLook> {
    Some(DecalLook {
        bitmap: bitmap.clone(),
        picks: vec![("blend_mode".into(), blend.into())],
        tint: None,
        clamp: 0.0,
        cull: 90.0,
        fade: [0.0, 0.0],
    })
}

fn deca_key(n: usize) -> TagKey {
    TagKey::new(FourCC(*b"deca"), if n == 0 { "halo3\\fx\\decals\\bullet".to_owned() } else { format!("halo3\\fx\\decals\\bullet_{n}") })
}

/// A decal system becomes a deca drawing its stored bitmap, with the
/// radius, lifetime and decay of its element; a system with no lifespan or
/// overlap takes the defaults; a system with no element is an error.
#[test]
fn a_decal_system_converts_to_halo_2_s_deca() {
    let d = Defs::builtin().group(FourCC(*b"deca")).unwrap();
    let bitmap = TagKey::new(FourCC(*b"bitm"), "halo3\\fx\\decals\\bullet_hole");
    let l = decal(&invented_decs(6, [60.0, 90.0], 1), &[look(&bitmap, "alpha_blend")], &deca_key).unwrap();
    assert_eq!(l.len(), 1);
    let r = defs::from_built(d, &l[0].root).unwrap();
    assert_eq!(r.at("radius"), Some(&Val::floats(&[0.25, 0.35])));
    assert_eq!(r.at("lifetime_bounds"), Some(&Val::floats(&[60.0, 90.0])));
    assert_eq!(r.at("decay_time_bounds"), Some(&Val::floats(&[2.0, 4.0])));
    assert_eq!(r.at("max_overlapping"), Some(&Val::Int(6)));
    assert_eq!(r.at("layer"), Some(&Val::Int(1)));
    assert_eq!(l[0].refs.key(map::TagId(0xfc00_0000)), Some(&bitmap));
    assert!(l[0].losses.is_empty(), "{:?}", l[0].losses);
    let l = decal(&invented_decs(0, [0.0, 0.0], 1), &[look(&bitmap, "alpha_blend")], &deca_key).unwrap();
    let r = defs::from_built(d, &l[0].root).unwrap();
    assert_eq!(r.at("lifetime_bounds"), Some(&Val::floats(&[DECAL_LIFETIME; 2])));
    assert_eq!(r.at("max_overlapping"), Some(&Val::Int(i64::from(DECAL_OVERLAP))));
    assert!(decal(&invented_decs(1, [1.0, 1.0], 0), &[], &deca_key).is_err());
}

/// Every element of a system is a deca of its own, chained by `next_decal`
/// in element order with its own radius; an element with no bitmap is named
/// on the first and leaves the chain.
#[test]
fn the_elements_of_a_decal_system_are_a_chain() {
    let d = Defs::builtin().group(FourCC(*b"deca")).unwrap();
    let bitmap = TagKey::new(FourCC(*b"bitm"), "halo3\\fx\\decals\\bullet_hole");
    let looks = [look(&bitmap, "alpha_blend"), None, look(&bitmap, "multiply")];
    let l = decal(&invented_decs(3, [30.0, 30.0], 3), &looks, &deca_key).unwrap();
    assert_eq!(l.len(), 2);
    let first = defs::from_built(d, &l[0].root).unwrap();
    let second = defs::from_built(d, &l[1].root).unwrap();
    assert_eq!(first.at("radius"), Some(&Val::floats(&[0.25, 0.35])));
    assert_eq!(second.at("radius"), Some(&Val::floats(&[0.25 + 0.1 * 2.0, 0.35 + 0.1 * 2.0])));
    assert_eq!(second.at("layer"), Some(&Val::Int(3)));
    // The first names the bitmap and the second's key; the last only the bitmap.
    let named = |c: &Decal| -> Vec<TagKey> { (0xfc00_0000u32..).map_while(|i| c.refs.key(map::TagId(i)).cloned()).collect() };
    assert_eq!(named(&l[0]), vec![bitmap.clone(), deca_key(1)]);
    assert_eq!(named(&l[1]), vec![bitmap.clone()]);
    assert!(l[0].losses.iter().any(|x| x.contains("element 1") && x.contains("not drawn")), "{:?}", l[0].losses);
    assert!(l.iter().all(|x| !x.losses.iter().any(|y| y.contains("more decal_system"))));
}

/// Additive has a layer of its own, past the retail range, and no loss; no
/// other pick takes it.
#[test]
fn additive_decals_take_the_additive_layer_without_a_loss() {
    assert_eq!(decal_layer("additive"), (ADDITIVE_LAYER, None));
    assert_eq!(ADDITIVE_LAYER, 6);
    for blend in ["alpha_blend", "double_multiply", "multiply", "pre_multiplied_alpha", "opaque"] {
        let (layer, _) = decal_layer(blend);
        assert!((1..=5).contains(&layer), "{blend}: retail layers only");
    }
}

/// The blend pick is the layer; the pick a layer cannot be named; the tint
/// is both colour bounds; the angles and the fade are named as Halo 2's
/// design.
#[test]
fn a_decal_s_blend_tint_and_angles_are_carried_or_named() {
    let d = Defs::builtin().group(FourCC(*b"deca")).unwrap();
    let bitmap = TagKey::new(FourCC(*b"bitm"), "halo3\\fx\\decals\\bullet_hole");
    for (blend, layer) in [("alpha_blend", 1), ("double_multiply", 2), ("multiply", 3), ("additive", 6), ("pre_multiplied_alpha", 5), ("opaque", 1)] {
        assert_eq!(decal_layer(blend).0, layer, "{blend}");
    }
    let mut l = look(&bitmap, "additive").unwrap();
    l.tint = Some([0.5, 2.0, 0.25]);
    l.clamp = 20.0;
    l.cull = 60.0;
    l.fade = [50.0, 60.0];
    l.picks.push(("bump_mapping".into(), "standard".into()));
    let out = decal(&invented_decs(1, [10.0, 10.0], 1), &[Some(l)], &deca_key).unwrap();
    let r = defs::from_built(d, &out[0].root).unwrap();
    assert_eq!(r.at("layer"), Some(&Val::Int(6)));
    assert_eq!(r.at("colour_lower"), Some(&Val::floats(&[0.5, 1.0, 0.25])));
    assert_eq!(r.at("colour_upper"), Some(&Val::floats(&[0.5, 1.0, 0.25])));
    let said = |t: &str| out[0].losses.iter().any(|x| x.contains(t));
    assert!(!said("blend_mode") && said("clamped") && said("bump_mapping=standard"), "{:?}", out[0].losses);
    assert!(said("clamp angle 20 and cull angle 60 (by design:") && said("distance fade 50..60 (by design:"), "{:?}", out[0].losses);
}

/// A colour function's first colour word is the light's colour; no word or
/// black is none.
#[test]
fn a_function_colour_reads_its_first_word() {
    assert_eq!(function_colour(&[1, 0, 0, 0, 0xff, 255, 0, 51]), Some([1.0, 0.0, 0.2]));
    assert_eq!(function_colour(&[1, 0, 0, 0, 0xff, 0, 0, 0]), None);
    assert_eq!(function_colour(&[1, 0, 0]), None);
}

/// [`light`] with no lens flare converted.
fn light_of(s: &Struct) -> Result<Light> {
    light(s, None)
}

/// A Halo 3 light on invented memory: reach, type, colour function and
/// destroy-after time.
fn invented_light(frustum: bool, function: &[u8]) -> Struct {
    invented_light_with(frustum, function, &[], 0)
}

/// [`invented_light`] with an intensity function and its input variable.
fn invented_light_with(frustum: bool, function: &[u8], intensity: &[u8], input: u32) -> Struct {
    invented_light_flare(frustum, function, intensity, input, false)
}

/// [`invented_light_with`], the light naming a lens flare when `flare`.
fn invented_light_flare(frustum: bool, function: &[u8], intensity: &[u8], input: u32, flare: bool) -> Struct {
    const FN_DATA: u32 = 0x4000_5000;
    const INTENSITY_DATA: u32 = 0x4000_6000;
    let g = h3_map::def::group(FourCc::new("ligh").unwrap()).expect("a Halo 3 ligh definition");
    let mut mem = Mem::default();
    let mut root = vec![0u8; g.root.size as usize];
    let f = |name: &str| at(&g.root, name);
    root[f("type")..][..2].copy_from_slice(&u16::from(frustum).to_be_bytes());
    put32(&mut root, f("maximum_distance"), 6.0f32.to_bits());
    put32(&mut root, f("destroy_light_after"), 0.1f32.to_bits());
    put32(&mut root, f("function"), function.len() as u32);
    put32(&mut root, f("function") + 12, FN_DATA);
    // No gel and no lens flare: null references (an H3 reference is group,
    // path, length, then the datum at +12).
    for name in ["gel_bitmap", "lens_flare"] {
        put32(&mut root, f(name) + 12, 0xffff_ffff);
    }
    if flare {
        put32(&mut root, f("lens_flare") + 12, 0x1234_0005);
    }
    put32(&mut root, f("intensity_function"), intensity.len() as u32);
    put32(&mut root, f("intensity_function") + 12, INTENSITY_DATA);
    put32(&mut root, f("intensity_input_variable"), input);
    mem.0.insert(FN_DATA, function.to_vec());
    mem.0.insert(INTENSITY_DATA, intensity.to_vec());
    mem.0.insert(ROOT, root);
    read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root
}

/// A sphere light becomes a Halo 2 sphere of the same reach, colour and
/// duration; a frustum becomes the projected cone; an unreadable colour is
/// a named loss.
#[test]
fn a_light_converts_to_halo_2_s_ligh() {
    let d = Defs::builtin().group(FourCC(*b"ligh")).unwrap();
    let l = light_of(&invented_light(false, &[1, 0, 0, 0, 0xff, 255, 128, 0])).unwrap();
    let r = defs::from_built(d, &l.root).unwrap();
    assert_eq!(r.at("radius"), Some(&Val::Float(6.0)));
    assert_eq!(r.at("duration"), Some(&Val::Float(0.1)));
    assert_eq!(r.at("diffuse_colour_lower"), Some(&Val::floats(&[1.0, 128.0 / 255.0, 0.0])));
    assert!(l.losses.is_empty(), "{:?}", l.losses);
    let l = light_of(&invented_light(true, &[])).unwrap();
    let r = defs::from_built(d, &l.root).unwrap();
    assert_eq!(r.at("cutoff_distance"), Some(&Val::Float(6.0)));
    assert_eq!(r.at("diffuse_colour_upper"), Some(&Val::floats(&DEFAULT_LIGHT_COLOUR)));
    assert!(l.losses.iter().any(|x| x.contains("colour function")), "{:?}", l.losses);
}

/// A constant intensity function (the mongoose headlights' 10) is the
/// light's intensity bounds, with no loss; a curve over the age gives its
/// two ends and names the shape Halo 2 does not follow; a periodic one is
/// named.
#[test]
fn a_lights_intensity_function_is_its_intensity_bounds() {
    let d = Defs::builtin().group(FourCC(*b"ligh")).unwrap();
    let colour = [1, 0, 0, 0, 0xff, 255, 128, 0];
    let mut constant = vec![1u8, 0x34, 0, 0];
    constant.extend(10.0f32.to_be_bytes());
    constant.extend(10.0f32.to_be_bytes());
    constant.resize(32, 0);
    let l = light_of(&invented_light_with(false, &colour, &constant, 0)).unwrap();
    assert_eq!(defs::from_built(d, &l.root).unwrap().at("intensity_bounds"), Some(&Val::floats(&[10.0, 10.0])));
    assert!(l.losses.is_empty(), "{:?}", l.losses);
    // 0..2 over a line from 1 down to 0.
    let mut curve = vec![8u8, 0x30, 0, 0];
    curve.extend(0.0f32.to_be_bytes());
    curve.extend(2.0f32.to_be_bytes());
    curve.resize(0x1c, 0);
    curve.extend(24u32.to_be_bytes());
    curve.extend(1u32.to_be_bytes());
    curve.extend([4, 0, 0, 0xcd]);
    curve.extend(f32::MAX.to_be_bytes());
    curve.extend((-1.0f32).to_be_bytes());
    curve.extend(1.0f32.to_be_bytes());
    let l = light_of(&invented_light_with(false, &colour, &curve, 0)).unwrap();
    assert_eq!(defs::from_built(d, &l.root).unwrap().at("intensity_bounds"), Some(&Val::floats(&[0.0, 2.0])));
    assert!(l.losses.iter().any(|x| x.starts_with("by design: the intensity function")), "{:?}", l.losses);
    // A named input variable is named.
    let l = light_of(&invented_light_with(false, &colour, &curve, 7)).unwrap();
    assert!(l.losses.iter().any(|x| x.starts_with("intensity function of an input variable")), "{:?}", l.losses);
    // A periodic function is not read.
    let mut wave = constant.clone();
    wave[0] = 3;
    let l = light_of(&invented_light_with(false, &colour, &wave, 0)).unwrap();
    assert_eq!(defs::from_built(d, &l.root).unwrap().at("intensity_bounds"), Some(&Val::floats(&[1.0, 1.0])));
    assert!(l.losses.iter().any(|x| x.contains("not read")), "{:?}", l.losses);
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
        ..Default::default()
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
    assert!(!e.losses.iter().any(|l| l.contains("not carried")), "a system with nothing lost names nothing: {:?}", e.losses);
    assert!(!e.losses.iter().any(|l| l.contains("1 particle systems left out")), "{:?}", e.losses);
    let mut lossy = flash_spec(&prt3);
    lossy.lost = vec![crate::particles::PALETTE_LOSS.into(), "the swarm movement".into()];
    let plan = vec![vec![Ok(lossy.clone()), Ok(lossy)]];
    let e = convert_with(&s, &[], &mut { sound.clone() }, Some(&plan)).unwrap();
    let named: Vec<&String> = e.losses.iter().filter(|l| l.starts_with("particle systems:")).collect();
    assert_eq!(named.len(), 1, "{:?}", e.losses);
    assert!(named[0].contains("palette") && named[0].contains("swarm movement") && named[0].ends_with("not carried"), "{named:?}");

    let plan = vec![vec![Err("its size is 0".to_owned())]];
    let e = convert_with(&s, &[], &mut { sound }, Some(&plan)).unwrap();
    assert_eq!(e.parts, 1);
    assert!(e.losses.iter().any(|l| l.contains("particle system 0 left out: its size is 0")), "{:?}", e.losses);
}

fn debris(field: Option<&str>) -> Struct {
    invented_with_parts(&[(b"bloc", 7)], None, |p, pd| {
        put32(p, at(pd, "runtime_base_group_tag"), u32::from_be_bytes(*b"obje"));
        let secondary = at(pd, "secondary_location_beams_index");
        p[secondary..secondary + 2].copy_from_slice(&(-1i16).to_be_bytes());
        put32(p, at(pd, "velocity_bounds"), 2.0f32.to_bits());
        put32(p, at(pd, "velocity_bounds") + 4, 3.0f32.to_bits());
        put32(p, at(pd, "velocity_cone_angle"), 0.5f32.to_bits());
        if let Some(name) = field {
            // A nonzero vector component, invalid group or unrepresentable flags.
            put32(p, at(pd, name), 1.0f32.to_bits());
        }
    })
}

#[test]
fn debris_uses_an_object_part_with_the_concrete_crate_reference() {
    let key = TagKey::new(FourCC(*b"bloc"), "halo3\\debris");
    let e = convert(&debris(None), &["leg".into()], &mut |group, datum| {
        assert_eq!((group.to_string().as_str(), datum.index()), ("bloc", 7));
        Part::Kept(key.group, key.clone())
    }).unwrap();
    assert_eq!(e.parts, 1);
    let r = h2_record(&e);
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"obje").into())));
    assert_eq!(parts[0].at("create_in"), Some(&Val::Int(1)));
    assert_eq!(parts[0].at("velocity_bounds"), Some(&Val::floats(&[2.0, 3.0])));
    assert_eq!(parts[0].at("velocity_cone_angle"), Some(&Val::Float(0.5)));
    assert_eq!(e.refs.key(map::TagId(0xfc00_0000)), Some(&key));
}

#[test]
fn debris_rejects_unrepresentable_launches_before_export_and_refuses_scenery() {
    for field in ["velocity_orientation", "relative_offset", "relative_orientation", "flags", "runtime_base_group_tag"] {
        let e = convert(&debris(Some(field)), &["leg".into()], &mut |_, _| panic!("converted {field}")).unwrap();
        assert_eq!(e.parts, 0);
        assert!(e.losses.iter().any(|l| l.contains("part bloc left out")), "{field}: {:?}", e.losses);
    }
    let e = convert(&debris(None), &[], &mut |_, _| panic!("missing marker")).unwrap();
    assert!(e.losses.iter().any(|l| l.contains("outside 0 markers")));
    let scen = TagKey::new(FourCC(*b"scen"), "halo3\\debris");
    let e = convert(&debris(None), &["leg".into()], &mut |_, _| Part::Kept(scen.group, scen.clone())).unwrap();
    assert_eq!(e.parts, 0);
    assert!(e.losses.iter().any(|l| l.contains("expected a crate")));
}

/// A projectile part (a firebomb's sibling) is kept as a Halo 2 part of type
/// `obje` whose reference names the projectile.
#[test]
fn a_projectile_part_is_an_object_part() {
    let s = invented(&[(b"proj", 7)]);
    let key = TagKey::new(FourCC(*b"proj"), "halo3\\weapons\\firebomb\\primary_impact");
    let e = convert(&s, &[String::new()], &mut |group, datum| {
        assert_eq!((group.to_string().as_str(), datum.index()), ("proj", 7));
        Part::Kept(FourCC(*b"proj"), key.clone())
    })
    .unwrap();
    assert_eq!(e.parts, 1);
    let r = h2_record(&e);
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"obje").into())));
    assert_eq!(e.refs.key(map::TagId(0xfc00_0000)), Some(&key));
    assert_eq!(type_group(FourCC(*b"snd!")), FourCC(*b"snd!"));
}

/// A part naming an area screen effect is not written: it is a named loss.
#[test]
fn a_screen_effect_part_is_a_named_loss() {
    let s = invented(&[(b"sefc", 5)]);
    let e = convert(&s, &[String::new()], &mut |_, _| panic!("a sefc part is not converted")).unwrap();
    assert_eq!(e.parts, 0);
    assert!(
        e.losses.iter().any(|l| l.contains("area screen effect: Halo 2 has no screen effect with a distance falloff")),
        "{:?}",
        e.losses
    );
}

/// A beam part is left out and named as before unless the caller offers
/// beams; offered, the closure is asked once with the event's lifetime (one
/// tick for an event with no duration) and its projectile becomes a part of
/// type `obje`.
#[test]
fn a_beam_part_is_an_object_part_when_beams_are_offered() {
    let s = invented(&[(b"beam", 9)]);
    let e = convert(&s, &[String::new()], &mut |_, _| panic!("a beam is not offered to the plain closure")).unwrap();
    assert_eq!(e.parts, 0);
    assert!(e.losses.iter().any(|l| l.contains("part beam left out: a beam system")), "{:?}", e.losses);

    let carrier = TagKey::new(FourCC(*b"proj"), "halo3\\fx\\firing_3p_carrier_33ms");
    let mut asked = Vec::new();
    let e = convert_in(
        &s,
        &[String::new()],
        &mut |group, datum, cx| {
            asked.push((group.to_string(), datum.index(), cx.lifetime));
            Part::Kept(FourCC(*b"proj"), carrier.clone())
        },
        None,
        true,
    )
    .unwrap();
    assert_eq!(asked, vec![("beam".to_owned(), 9, h1_objects::particles::TICK)]);
    assert_eq!(e.parts, 1);
    let r = h2_record(&e);
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"obje").into())));
    assert_eq!(e.refs.key(map::TagId(0xfc00_0000)), Some(&carrier));
}

fn beam() -> Beam {
    Beam {
        length: 120.0,
        density: 1.0,
        thickness: [0.05, 0.2],
        alpha: [0.0, 1.0],
        colour: Some([1.0, 0.0, 0.0]),
        shape: 0,
        tiling: [1.0, 1.0],
        scrolling: [0.0, 0.0],
    }
}

fn f32_le(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// A beam's contrail carries its bitmap, blend, rate and the two states of
/// its points; what it cannot follow is named.
#[test]
fn a_beam_becomes_a_contrail_of_two_points() {
    let bitmap = TagKey::new(FourCC(*b"bitm"), "halo3\\fx\\contrails\\_bitmaps\\beam");
    let physics = TagKey::new(FourCC(*b"pphy"), "halo3\\fx\\beam_point_physics");
    let pic = ContrailPicture { bitmap: Some(&bitmap), physics: &physics, colour: [1.0, 0.2, 0.0], blend: 7, lifetime: 0.45, rate: BEAM_POINT_RATE };
    let c = contrail(&beam(), &pic).unwrap();
    let b = &c.root.bytes;
    assert_eq!(b.len(), 0xf0);
    assert_eq!(f32_le(b, 0x4), BEAM_POINT_RATE);
    assert_eq!(u16::from_le_bytes([b[0x18], b[0x19]]), 4, "viewer facing");
    assert_eq!(u16::from_le_bytes([b[0x66], b[0x67]]), 7, "blend");
    assert_eq!(u32::from_le_bytes([b[0x60], b[0x61], b[0x62], b[0x63]]), 1);
    let named: Vec<&TagKey> = (0xfc00_0000u32..).map_while(|i| c.refs.key(map::TagId(i))).collect();
    assert_eq!(named, vec![&bitmap, &physics], "the bitmap, then the points' one physics");
    let (count, child) = c
        .root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            map::build::FixupKind::Block { count, child } if f.offset == 0xe8 => Some((*count, child)),
            _ => None,
        })
        .expect("a points block");
    assert_eq!(count, 2);
    // State 0 holds half the lifetime then fades over the other half; its
    // width is the thickness maximum, its alpha the alpha maximum.
    assert_eq!([f32_le(&child.bytes, 0x0), f32_le(&child.bytes, 0x4)], [0.225; 2]);
    assert_eq!([f32_le(&child.bytes, 0x8), f32_le(&child.bytes, 0xc)], [0.225; 2]);
    assert_eq!(f32_le(&child.bytes, 0x18), 0.2);
    assert_eq!(f32_le(&child.bytes, 0x1c), 1.0);
    assert_eq!([f32_le(&child.bytes, 0x20), f32_le(&child.bytes, 0x24), f32_le(&child.bytes, 0x28)], [1.0, 0.2, 0.0]);
    // State 1 is gone at once: alpha 0.
    assert_eq!(f32_le(&child.bytes, 0x40 + 0x1c), 0.0);
    assert_eq!(f32_le(&child.bytes, 0x40), 0.0);
    let lines = c.losses.join("\n");
    assert!(lines.contains("thickness 0.05 to 0.2"), "{lines}");
    assert!(lines.contains("alpha 0 to 1"), "{lines}");
}

/// The projectile that carries a beam's contrails has no model, flies the
/// length in two ticks and attaches each contrail.
#[test]
fn a_beam_projectile_carries_its_contrails_and_flies_their_length() {
    let a = TagKey::new(FourCC(*b"cont"), "halo3\\fx\\firing_1p_450ms");
    let b = TagKey::new(FourCC(*b"cont"), "halo3\\fx\\firing_1p_1_450ms");
    let (root, refs) = beam_projectile(&[a.clone(), b.clone()], 120.0).unwrap();
    assert_eq!(u16::from_le_bytes([root.bytes[0], root.bytes[1]]), 5, "object type: projectile");
    let (count, _) = root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            map::build::FixupKind::Block { count, child } if f.offset == 0x94 => Some((*count, child)),
            _ => None,
        })
        .expect("an attachments block");
    assert_eq!(count, 2);
    assert_eq!(refs.key(map::TagId(0xfc00_0000)), Some(&a));
    assert_eq!(refs.key(map::TagId(0xfc00_0001)), Some(&b));
    assert_eq!(f32_le(&root.bytes, 0x17c), 120.0 / BEAM_FLIGHT, "initial velocity");
    assert_eq!(f32_le(&root.bytes, 0x180), 120.0 / BEAM_FLIGHT, "final velocity");
    assert_eq!(f32_le(&root.bytes, 0xe0), 120.0, "maximum range");
}

/// The blend of `shaders\beam`'s options as Halo 2's, and the ones it
/// approximates are named.
#[test]
fn beam_blends_map_to_halo_2_s_and_the_approximate_are_named() {
    assert_eq!(contrail_blend("additive"), (3, None));
    assert_eq!(contrail_blend("add_src_times_srcalpha"), (7, None));
    assert_eq!(contrail_blend("alpha_blend"), (0, None));
    let (code, why) = contrail_blend("inv_alpha_blend");
    assert_eq!(code, 0);
    assert!(why.is_some());
}

/// A contrail system of one element whose functions are `(name, bytes)`.
fn invented_contrail(fns: &[(&str, &[u8])]) -> Struct {
    let g = h3_map::def::group(FourCc::new("cntl").unwrap()).expect("a Halo 3 cntl definition");
    let ed = child(&g.root, "contrail_system");
    let mut mem = Mem::default();
    let mut root = vec![0u8; g.root.size as usize];
    block(&mut root, &g.root, "contrail_system", 1, 0x4000_1000);
    let mut el = vec![0u8; ed.size as usize];
    for (i, (name, bytes)) in fns.iter().enumerate() {
        let o = at(ed, &format!("{name}_function"));
        let addr = 0x4000_8000 + 0x100 * i as u32;
        put32(&mut el, o, bytes.len() as u32);
        put32(&mut el, o + 0xc, addr);
        mem.0.insert(addr, bytes.to_vec());
    }
    mem.0.insert(0x4000_1000, el);
    mem.0.insert(ROOT, root);
    read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root
}

fn function_bytes(head: [u8; 4], a: f32, b: f32) -> Vec<u8> {
    let mut v = head.to_vec();
    v.extend_from_slice(&a.to_be_bytes());
    v.extend_from_slice(&b.to_be_bytes());
    v.resize(0x20, 0);
    v
}

/// A contrail system's functions read as the battle rifle's contrail does
/// (150 profiles a second, 0.15 s lifespan, a size from 0.01 to 0.005, the
/// colour's first word orange): the greater outputs, the first colour.
#[test]
fn a_contrail_system_reads_its_rate_lifespan_size_and_colour() {
    let mut colour = vec![0x01, 0x34, 0x01, 0x00, 0x00, 0xea, 0x96, 0x32];
    colour.resize(0x20, 0);
    let s = invented_contrail(&[
        ("emission_rate", &function_bytes([1, 0x34, 0, 0], 150.0, 150.0)),
        ("profile_lifespan", &function_bytes([1, 0x34, 0, 0], 0.15, 0.15)),
        ("profile_size", &function_bytes([1, 0x35, 0, 0], 0.01, 0.005)),
        ("profile_color", &colour),
    ]);
    let c = read_contrail_system(&s.block("contrail_system").unwrap()[0]);
    assert_eq!(c.rate, 150.0);
    assert_eq!(c.lifespan, 0.15);
    assert_eq!(c.look.thickness, [0.005, 0.01]);
    assert_eq!(c.look.colour, Some([f32::from(0xea_u8) / 255.0, f32::from(0x96_u8) / 255.0, f32::from(0x32_u8) / 255.0]));
    // No emission rate reads as the default; a lifespan under a tick is one tick.
    let bare = read_contrail_system(&invented_contrail(&[]).block("contrail_system").unwrap()[0]);
    assert_eq!(bare.rate, CONTRAIL_RATE);
    assert_eq!(bare.lifespan, h1_objects::particles::TICK);
}

/// A contrail system's rate is the contrail's own point rate.
#[test]
fn a_contrail_systems_rate_is_the_contrails_point_rate() {
    let physics = TagKey::new(FourCC(*b"pphy"), "halo3\\fx\\beam_point_physics");
    let pic = ContrailPicture { bitmap: None, physics: &physics, colour: [1.0; 3], blend: 3, lifetime: 0.15, rate: 150.0 };
    let c = contrail(&beam(), &pic).unwrap();
    assert_eq!(f32_le(&c.root.bytes, 0x4), 150.0);
}

/// A water ripple part is Halo 2's retail ripple decal when the caller
/// offers it (with the beams), named a by-design stand-in; not offered, it
/// is left out as before.
#[test]
fn a_water_ripple_part_is_halo_2_s_ripple_decal() {
    let s = invented(&[(b"rwrd", 5)]);
    let e = convert(&s, &[String::new()], &mut |_, _| panic!("a ripple is not offered to the plain closure")).unwrap();
    assert_eq!(e.parts, 0);
    assert!(e.losses.iter().any(|l| l.contains("part rwrd left out: a render water ripple")), "{:?}", e.losses);

    let decal = TagKey::new(FourCC(*b"deca"), RIPPLE_DECAL);
    let e = convert_in(
        &s,
        &[String::new()],
        &mut |g, d, _| {
            assert_eq!((g.to_string().as_str(), d.index()), ("rwrd", 5));
            Part::Kept(FourCC(*b"deca"), decal.clone())
        },
        None,
        true,
    )
    .unwrap();
    assert_eq!(e.parts, 1);
    let r = h2_record(&e);
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"deca").into())));
    assert_eq!(e.refs.key(map::TagId(0xfc00_0000)), Some(&decal));
    assert!(e.losses.iter().any(|l| l.contains("part rwrd: ") && l.contains("(by design:")), "{:?}", e.losses);
}

/// The looping sound is offered to the closure as an `lsnd` and written at
/// the Halo 2 effect's `looping_sound`; one the closure refuses is named and
/// not written; none is neither.
#[test]
fn the_looping_sound_is_written_through_the_closure() {
    let s = invented_looping(&[(b"snd!", 1)], Some(7));
    let lsnd = TagKey::new(FourCC(*b"lsnd"), "halo3\\sound\\flame_loop");
    let fire = TagKey::new(FourCC(*b"snd!"), "halo3\\sound\\fire");
    let mut asked = Vec::new();
    let e = convert(&s, &[String::new()], &mut |group, datum| {
        asked.push((group.to_string(), datum.index()));
        match group.to_string().as_str() {
            "lsnd" => Part::Kept(FourCC(*b"lsnd"), lsnd.clone()),
            _ => Part::Kept(FourCC(*b"snd!"), fire.clone()),
        }
    })
    .unwrap();
    assert_eq!(asked, vec![("snd!".to_owned(), 1), ("lsnd".to_owned(), 7)]);
    assert!(e.losses.iter().all(|l| !l.contains("looping")), "{:?}", e.losses);
    assert_eq!(e.refs.key(map::TagId(0xfc00_0001)), Some(&lsnd));
    assert!(h2_record(&e).at("looping_sound").is_some());

    let e = convert(&s, &[String::new()], &mut |group, _| match group.to_string().as_str() {
        "lsnd" => Part::Lost("not stored".into()),
        _ => Part::Kept(FourCC(*b"snd!"), fire.clone()),
    })
    .unwrap();
    assert!(e.losses.iter().any(|l| l == "looping sound left out: not stored"), "{:?}", e.losses);

    let e = convert(&invented(&[(b"snd!", 1)]), &[String::new()], &mut |_, _| Part::Kept(FourCC(*b"snd!"), fire.clone())).unwrap();
    assert!(e.losses.iter().all(|l| !l.contains("looping")));
}

/// An invented Halo 3 lens flare of one reflection: angles, occlusion,
/// fade distances, a bitmap and the reflection's values.
fn invented_lens(angles: [f32; 2], flags: [u16; 2], flag_word: u16) -> Struct {
    const REFLECTIONS: u32 = 0x4000_7000;
    let g = h3_map::def::group(FourCc::new("lens").unwrap()).expect("a Halo 3 lens definition");
    let rd = child(&g.root, "reflections");
    let mut mem = Mem::default();
    let mut root = vec![0u8; g.root.size as usize];
    let f = |name: &str| at(&g.root, name);
    put32(&mut root, f("falloff_angle"), angles[0].to_bits());
    put32(&mut root, f("cutoff_angle"), angles[1].to_bits());
    put32(&mut root, f("occlusion_radius"), 0.25f32.to_bits());
    root[f("occlusion_offset_direction")..][..2].copy_from_slice(&2u16.to_be_bytes());
    put32(&mut root, f("near_fade_distance"), 5.0f32.to_bits());
    put32(&mut root, f("far_fade_distance"), 12.0f32.to_bits());
    tagref(&mut root, &g.root, "bitmap", b"bitm", 9);
    root[f("flags")..][..2].copy_from_slice(&flags[0].to_be_bytes());
    root[f("flags_32")..][..2].copy_from_slice(&flags[1].to_be_bytes());
    block(&mut root, &g.root, "reflections", 1, REFLECTIONS);
    let mut x = vec![0u8; rd.size as usize];
    let g32 = |name: &str| at(rd, name);
    x[g32("flags")..][..2].copy_from_slice(&flag_word.to_be_bytes());
    x[g32("bitmap_index")..][..2].copy_from_slice(&1i16.to_be_bytes());
    put32(&mut x, g32("rotation_offset"), 90.0f32.to_bits());
    for (name, v) in [("radius_bounds", [0.1f32, 0.2]), ("brightness_bounds", [0.5, 1.0])] {
        put32(&mut x, g32(name), v[0].to_bits());
        put32(&mut x, g32(name) + 4, v[1].to_bits());
    }
    put32(&mut x, g32("modulation"), 0.5f32.to_bits());
    for (i, c) in [0.25f32, 0.5, 0.75].iter().enumerate() {
        put32(&mut x, g32("tint_colour") + 4 * i, c.to_bits());
    }
    mem.0.insert(REFLECTIONS, x);
    mem.0.insert(ROOT, root);
    read_root(&mut mem, H3Id::new(0, 0), ROOT, g).unwrap().root
}

fn h2_lens(l: &Lens) -> Record {
    defs::from_built(Defs::builtin().group(FourCC(*b"lens")).unwrap(), &l.root).unwrap()
}

/// A Halo 3 lens flare becomes a Halo 2 `lens`: angles and their cosines,
/// occlusion, fade distances, the bitmap's key and the reflection's rotation,
/// radius, brightness and tint; what has no Halo 2 field is named.
#[test]
fn a_lens_flare_becomes_a_halo_2_lens() {
    let bitmap = TagKey::new(FourCC(*b"bitm"), "halo3\\fx\\lens\\flare");
    let l = lens(&invented_lens([1.0, 2.0], [0, 0], 0x4), Some(&bitmap)).unwrap();
    let r = h2_lens(&l);
    assert_eq!(r.at("falloff_angle"), Some(&Val::Float(1.0)));
    assert_eq!(r.at("cutoff_cosine"), Some(&Val::Float(2.0f32.cos())));
    assert_eq!(r.at("occlusion_radius"), Some(&Val::Float(0.25)));
    assert_eq!(r.at("occlusion_offset_direction"), Some(&Val::Enum(2)));
    assert_eq!(r.at("near_fade_distance"), Some(&Val::Float(5.0)));
    assert_eq!(r.at("far_fade_distance"), Some(&Val::Float(12.0)));
    assert_eq!(r.at("corona_scale"), Some(&Val::floats(&[1.0, 1.0])));
    assert_eq!(l.refs.key(map::TagId(0xfc00_0000)), Some(&bitmap));
    let Some(Val::Block(e)) = r.at("reflections") else { panic!("reflections") };
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].at("flags"), Some(&Val::Int(4)));
    assert_eq!(e[0].at("bitmap_index"), Some(&Val::Int(1)));
    assert_eq!(e[0].at("rotation_offset"), Some(&Val::Float(90.0)));
    assert_eq!(e[0].at("radius_bounds"), Some(&Val::floats(&[0.1, 0.2])));
    assert_eq!(e[0].at("brightness_bounds"), Some(&Val::floats(&[0.5, 1.0])));
    assert_eq!(e[0].at("tint_colour"), Some(&Val::floats(&[0.25, 0.5, 0.75])));
    assert!(l.losses.iter().any(|x| x.contains("modulation")), "{:?}", l.losses);
    assert!(l.losses.iter().all(|x| !x.contains("lens flags") && !x.contains("flag bits")), "{:?}", l.losses);
}

/// Both angles 0 are Halo 3's "no angle test": pi in Halo 2. Lens flags and
/// reflection flag bits above 3 are named, and no bitmap is a loss.
#[test]
fn a_lens_with_no_angles_is_omni_and_its_flags_are_named() {
    let l = lens(&invented_lens([0.0, 0.0], [8, 1], 0x14), None).unwrap();
    let r = h2_lens(&l);
    assert_eq!(r.at("falloff_angle"), Some(&Val::Float(std::f32::consts::PI)));
    let Some(Val::Block(e)) = r.at("reflections") else { panic!("reflections") };
    assert_eq!(e[0].at("flags"), Some(&Val::Int(4)), "bit 4 is not carried");
    assert!(l.losses.iter().any(|x| x.contains("lens flags 0x8 and 0x1")), "{:?}", l.losses);
    assert!(l.losses.iter().any(|x| x.contains("flag bits above bit 3")), "{:?}", l.losses);
    assert!(l.losses.iter().any(|x| x.contains("bitmap is not stored")), "{:?}", l.losses);
}

/// A lens part is kept, offered to the closure, and written as a part of
/// type `lens`.
#[test]
fn a_lens_part_is_kept() {
    let s = invented(&[(b"lens", 4)]);
    let key = TagKey::new(FourCC(*b"lens"), "halo3\\fx\\flare");
    let e = convert(&s, &[String::new()], &mut |group, datum| {
        assert_eq!((group.to_string().as_str(), datum.index()), ("lens", 4));
        Part::Kept(FourCC(*b"lens"), key.clone())
    })
    .unwrap();
    assert_eq!(e.parts, 1);
    assert!(e.losses.iter().all(|l| !l.contains("lens")), "{:?}", e.losses);
    let r = h2_record(&e);
    let Some(Val::Block(events)) = r.at("events") else { panic!("events") };
    let Some(Val::Block(parts)) = events[0].at("parts") else { panic!("parts") };
    assert_eq!(parts[0].at("type_group"), Some(&Val::Int(u32::from_be_bytes(*b"lens").into())));
    assert_eq!(e.refs.key(map::TagId(0xfc00_0000)), Some(&key));
}

/// A light's lens flare is the Halo 2 `lens` converted for it: its reference
/// is written to the light's `lens_flare`; with no converted lens the flare
/// is a named loss, and a light naming none has no loss.
#[test]
fn a_lights_lens_flare_becomes_the_halo_2_lens() {
    let d = Defs::builtin().group(FourCC(*b"ligh")).unwrap();
    let colour = [1, 0, 0, 0, 0xff, 255, 128, 0];
    let lens_key = TagKey::new(FourCC(*b"lens"), "halo3\\fx\\flare");
    let l = light(&invented_light_flare(false, &colour, &[], 0, true), Some(&lens_key)).unwrap();
    let r = defs::from_built(d, &l.root).unwrap();
    // The built block holds the reference as a fixup; its group word is filled at store time.
    assert!(matches!(r.at("lens_flare"), Some(Val::Ref { target: tags::defs::Target::Id(map::TagId(0xfc00_0000)), .. })), "{:?}", r.at("lens_flare"));
    assert_eq!(l.refs.key(map::TagId(0xfc00_0000)), Some(&lens_key));
    assert!(l.losses.is_empty(), "{:?}", l.losses);
    let l = light(&invented_light_flare(false, &colour, &[], 0, true), None).unwrap();
    assert!(l.losses.iter().any(|x| x.contains("lens flare left out")), "{:?}", l.losses);
    let l = light(&invented_light(false, &colour), Some(&lens_key)).unwrap();
    assert_eq!(defs::from_built(d, &l.root).unwrap().at("lens_flare"), defs::default_record(d).at("lens_flare"));
    assert!(l.refs.key(map::TagId(0xfc00_0000)).is_none());
}
