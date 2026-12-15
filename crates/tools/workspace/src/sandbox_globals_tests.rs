//! Halo 1's global sounds copied over a build's globals, on invented trees
//! (docs/games/h1/assets/global-sounds.md). No game data.

use std::collections::BTreeSet;

use h1_convert::globals::sounds::mp;
use map::FourCC;
use tags::defs::{Val, default_record, encode};
use tags::repo::{Body, LooseTag, RawRes, Region, TagSource};

use super::*;
use crate::edit::def_of;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_source::SandboxSource;

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

/// Trees built node by node.
struct T(Tree);

impl T {
    fn new(root: usize) -> Self {
        T(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node { bytes: vec![0; root], count: 1, size: root as u32, align: 4, fields: Vec::new() }],
            raws: Vec::new(),
            losses: Vec::new(),
        })
    }

    /// A block of `count` elements of `size` at `at` of `parent`, filled
    /// with `fill`.
    fn block(&mut self, parent: usize, at: usize, count: usize, size: usize, fill: u8) -> usize {
        let c = self.0.nodes.len();
        self.0.nodes.push(Node {
            bytes: vec![fill; count * size],
            count: count as u32,
            size: size as u32,
            align: 4,
            fields: Vec::new(),
        });
        let p = &mut self.0.nodes[parent];
        p.bytes[at..at + 4].copy_from_slice(&(count as u32).to_le_bytes());
        p.fields.push((at as u32, Value::Block(c as u32)));
        p.fields.sort_by_key(|f| f.0);
        c
    }

    fn reference(&mut self, n: usize, at: usize, key: &TagKey) {
        set_ref(&mut self.0.nodes[n], at, Some(key));
    }

    fn put(&mut self, n: usize, at: usize, w: &[u8]) {
        self.0.nodes[n].bytes[at..at + w.len()].copy_from_slice(w);
    }

    fn loose(self, key: TagKey) -> LooseTag {
        LooseTag { key, body: Body::Tree(self.0) }
    }
}

fn f32_at(node: &Node, at: usize) -> f32 {
    f32::from_le_bytes(node.bytes[at..at + 4].try_into().unwrap())
}

/// Every key the tree's nodes name, the root's reach or not.
fn named(tree: &Tree) -> BTreeSet<TagKey> {
    LooseTag { key: k(b"test", "t"), body: Body::Tree(tree.clone()) }
        .references()
        .into_iter()
        .collect()
}

/// A null sound slot as retail writes one: the group word kept, the
/// datum `0xffffffff`.
fn is_empty_slot(node: &Node, at: usize) -> bool {
    ref_at(node, at).is_none() && node.bytes[at + 4..at + 8] == [0xff; 4]
}

// ---- the globals ----

const H2_FRAG: &str = r"objects\weapons\grenade\frag_grenade\frag_grenade";

/// Halo 2's globals as the build reads them: two empty water sounds, two
/// grenade rows, falling damage at Halo 2's retail values.
fn h2_globals() -> Tree {
    let mut t = T::new(s::MATG_SIZE);
    t.block(0, s::SOUNDS, 2, s::SOUND_SIZE, 0xff);
    let g = t.block(0, GRENADES, 2, GRENADE_SIZE, 0);
    for i in 0..2 {
        let e = i * GRENADE_SIZE;
        t.put(g, e, &2i16.to_le_bytes());
        t.put(g, e + 0xc, &[0xab; 4]); // a field the copy leaves alone
        t.reference(g, e + s::GRENADE_THROWING_EFFECT, &k(b"effe", r"sound\weapons\frag_grenade\frag_throw"));
        t.reference(g, e + GRENADE_EQUIPMENT, &k(b"eqip", H2_FRAG));
        t.reference(g, e + GRENADE_PROJECTILE, &k(b"proj", H2_FRAG));
    }
    let f = t.block(0, s::FALLING, 1, s::FALLING_SIZE, 0);
    t.put(f, s::HARMFUL_FALL, &6.0f32.to_le_bytes());
    t.put(f, s::HARMFUL_FALL + 4, &10.0f32.to_le_bytes());
    t.put(f, s::MAXIMUM_FALL, &14.0f32.to_le_bytes());
    for (d, v) in [9.478f32, 6.205, 8.010].into_iter().enumerate() {
        t.put(f, s::FALL_SPEEDS + 4 * d, &v.to_le_bytes());
    }
    for at in s::FALLING_DAMAGE {
        t.reference(f, at, &k(b"jpt!", r"globals\falling"));
    }
    t.0
}

fn h1(group: &[u8; 4], path: &str) -> TagKey {
    k(group, &format!(r"halo1\{path}"))
}

/// The globals sheet as `h1_objects::globals_sheet` lays it out.
fn sheet() -> Tree {
    let mut t = T::new(s::MATG_SIZE);
    let n = t.block(0, s::SOUNDS, 2, s::SOUND_SIZE, 0xff);
    t.reference(n, 0, &h1(b"snd!", r"sound\sfx\impulse\coolant\enter_water"));
    t.reference(n, 8, &h1(b"snd!", r"sound\sfx\impulse\coolant\exit_water"));
    let g = t.block(0, GRENADES, 2, GRENADE_SIZE, 0xff);
    for (i, name) in ["frag grenade", "plasma grenade"].into_iter().enumerate() {
        let e = i * GRENADE_SIZE;
        t.put(g, e, &(4 - i as i16).to_le_bytes());
        t.reference(g, e + s::GRENADE_THROWING_EFFECT, &h1(b"effe", &format!(r"weapons\{name}\effects\throw")));
        t.reference(g, e + GRENADE_EQUIPMENT, &h1(b"eqip", &format!(r"weapons\{name}\{name}")));
        t.reference(g, e + GRENADE_PROJECTILE, &h1(b"proj", &format!(r"weapons\{name}\{name}")));
    }
    let m = t.block(0, s::MULTIPLAYER, 1, s::MULTIPLAYER_SIZE, 0);
    let sounds = t.block(m, s::MULTIPLAYER_SOUNDS, mp::COUNT, s::SOUND_SIZE, 0xff);
    for (i, name) in mp::NAMES.iter().enumerate() {
        t.reference(sounds, i * s::SOUND_SIZE, &h1(b"snd!", &format!(r"sound\dialog\multiplayer1\{name}")));
    }
    let f = t.block(0, s::FALLING, 1, s::FALLING_SIZE, 0);
    t.put(f, s::HARMFUL_FALL, &3.0f32.to_le_bytes());
    t.put(f, s::HARMFUL_FALL + 4, &6.0f32.to_le_bytes());
    t.put(f, s::MAXIMUM_FALL, &16.5f32.to_le_bytes());
    let names = ["falling", "distance", "vehicle_hit_environment", "vehicle_killed_unit", "vehicle_collision", "flaming_death"];
    for (at, name) in s::FALLING_DAMAGE.into_iter().zip(names) {
        t.reference(f, at, &h1(b"jpt!", &format!(r"globals\{name}")));
    }
    t.0
}

#[test]
fn the_globals_take_halo1s_water_sounds_grenades_and_falling_damage() {
    let mut build = h2_globals();
    let sheet = sheet();
    let gone = h1(b"proj", r"weapons\plasma grenade\plasma grenade");
    let mut out = Copied::default();
    copy_globals(&mut build, &sheet, &mut |k: &TagKey| *k != gone, &mut out);

    let sounds = &build.nodes[child(&build, 0, s::SOUNDS as u32).unwrap()];
    assert_eq!(ref_at(sounds, 0), Some(h1(b"snd!", r"sound\sfx\impulse\coolant\enter_water")));
    assert_eq!(ref_at(sounds, 8), Some(h1(b"snd!", r"sound\sfx\impulse\coolant\exit_water")));

    let g = &build.nodes[child(&build, 0, GRENADES as u32).unwrap()];
    assert_eq!(g.count, 2);
    assert_eq!(i16::from_le_bytes([g.bytes[0], g.bytes[1]]), 4);
    assert_eq!(i16::from_le_bytes([g.bytes[GRENADE_SIZE], g.bytes[GRENADE_SIZE + 1]]), 3);
    assert_eq!(ref_at(g, s::GRENADE_THROWING_EFFECT), Some(h1(b"effe", r"weapons\frag grenade\effects\throw")));
    assert_eq!(ref_at(g, GRENADE_EQUIPMENT), Some(h1(b"eqip", r"weapons\frag grenade\frag grenade")));
    assert_eq!(ref_at(g, GRENADE_PROJECTILE), Some(h1(b"proj", r"weapons\frag grenade\frag grenade")));
    assert_eq!(g.bytes[0xc..0x10], [0xab; 4], "the rest of the row stays Halo 2's");
    // The plasma grenade's projectile is not in the store: empty, named.
    assert!(is_empty_slot(g, GRENADE_SIZE + GRENADE_PROJECTILE));
    assert_eq!(out.missing, vec![gone]);

    let f = &build.nodes[child(&build, 0, s::FALLING as u32).unwrap()];
    assert_eq!((f32_at(f, s::HARMFUL_FALL), f32_at(f, s::HARMFUL_FALL + 4)), (3.0, 6.0));
    assert_eq!(f32_at(f, s::MAXIMUM_FALL), 16.5);
    let g2 = 9.478f32 * 9.478 / 28.0;
    for (d, dist) in [16.5f32, 3.0, 6.0].into_iter().enumerate() {
        assert!((f32_at(f, s::FALL_SPEEDS + 4 * d) - (2.0 * g2 * dist).sqrt()).abs() < 1e-4);
    }
    assert_eq!(ref_at(f, s::FALLING_DAMAGE[0]), Some(h1(b"jpt!", r"globals\falling")));
    assert_eq!(ref_at(f, s::FALLING_DAMAGE[5]), Some(h1(b"jpt!", r"globals\flaming_death")));

    // Nothing Halo 2's is left in the copied fields, nor in a node the
    // root no longer reaches.
    let left = named(&build);
    assert!(!left.contains(&k(b"proj", H2_FRAG)), "{left:?}");
    assert!(!left.iter().any(|k| k.group == FourCC(*b"jpt!") && !k.path.starts_with("halo1")));
    assert!(out.notes.is_empty(), "{:?}", out.notes);
}

#[test]
fn prune_drops_unreached_nodes_and_renumbers_the_rest() {
    let mut t = T::new(0x10);
    let a = t.block(0, 0, 1, 8, 0);
    let b = t.block(a, 0, 1, 8, 0);
    t.reference(b, 0, &k(b"snd!", "kept"));
    let mut tree = t.0;
    // An orphan between the root and its children.
    tree.nodes.insert(1, Node { bytes: vec![0; 8], count: 1, size: 8, align: 4, fields: vec![(4, Value::Ref(k(b"snd!", "orphan")))] });
    for n in &mut tree.nodes {
        for (_, v) in &mut n.fields {
            if let Value::Block(c) = v
                && *c >= 1
            {
                *c += 1;
            }
        }
    }
    prune(&mut tree);
    assert_eq!(tree.nodes.len(), 3);
    assert_eq!(named(&tree), BTreeSet::from([k(b"snd!", "kept")]));
    let a = child(&tree, 0, 0).unwrap();
    let b = child(&tree, a, 0).unwrap();
    assert_eq!(ref_at(&tree.nodes[b], 0), Some(k(b"snd!", "kept")));
}

// ---- the announcer ----

/// A response of `event` whose nine slots name `sound` (or are empty).
fn response(node: &mut Node, e: usize, event: u16, sound: Option<&TagKey>) {
    let at = e * s::EVENT_SIZE;
    node.bytes[at + s::EVENT_TYPE..at + s::EVENT_TYPE + 2].copy_from_slice(&event.to_le_bytes());
    for j in 0..s::EVENT_SOUND_COUNT {
        let slot = at + s::EVENT_SOUNDS + 8 * j;
        node.bytes[slot..slot + 4].copy_from_slice(&FourCC(*b"snd!").as_u32().to_le_bytes());
        set_ref(node, slot, sound);
    }
}

/// Halo 2's multiplayer globals: general events (game over, gained the
/// lead) and flavor events (double kill, killing frenzy).
fn h2_mulg() -> Tree {
    let mut t = T::new(0x10);
    let rt = t.block(0, s::MULG_RUNTIME as usize, 1, 0x100, 0);
    let general = t.block(rt, s::GENERAL_EVENTS as usize, 2, s::EVENT_SIZE, 0);
    let flavor = t.block(rt, s::FLAVOR_EVENTS as usize, 2, s::EVENT_SIZE, 0);
    let h2 = |name: &str| k(b"snd!", &format!(r"sound\dialog\multiplayer\{name}"));
    response(&mut t.0.nodes[general], 0, 3, Some(&h2("game_over")));
    response(&mut t.0.nodes[general], 1, 25, Some(&h2("gained_the_lead")));
    response(&mut t.0.nodes[flavor], 0, 0, Some(&h2("double_kill")));
    response(&mut t.0.nodes[flavor], 1, 7, Some(&h2("kill_frenzy")));
    t.0
}

#[test]
fn every_announcer_line_is_halo1s_or_none() {
    let mut mulg = h2_mulg();
    let lines = halo1_lines(&sheet());
    assert_eq!(lines.len(), mp::COUNT);
    let double = lines[mp::DOUBLE_KILL].clone().unwrap();
    let game_over = lines[mp::GAME_OVER].clone().unwrap();
    let mut out = Copied::default();
    copy_events(&mut mulg, &lines, &mut |_: &TagKey| true, &mut out);
    let rt = child(&mulg, 0, s::MULG_RUNTIME).unwrap();
    let general = &mulg.nodes[child(&mulg, rt, s::GENERAL_EVENTS).unwrap()];
    let flavor = &mulg.nodes[child(&mulg, rt, s::FLAVOR_EVENTS).unwrap()];
    for j in 0..s::EVENT_SOUND_COUNT {
        let slot = s::EVENT_SOUNDS + 8 * j;
        assert_eq!(ref_at(general, slot), Some(game_over.clone()), "slot {j}");
        assert_eq!(ref_at(flavor, slot), Some(double.clone()), "slot {j}");
        // Halo 1 has no "gained the lead" and no "killing frenzy".
        assert!(is_empty_slot(general, s::EVENT_SIZE + slot));
        assert!(is_empty_slot(flavor, s::EVENT_SIZE + slot));
        assert_eq!(general.bytes[s::EVENT_SIZE + slot..s::EVENT_SIZE + slot + 4], FourCC(*b"snd!").as_u32().to_le_bytes());
    }
    assert_eq!((out.fields, out.silenced), (2, 2));
    assert!(named(&mulg).iter().all(|k| k.path.starts_with("halo1")), "{:?}", named(&mulg));
}

#[test]
fn a_halo1_line_the_store_lacks_leaves_its_responses_empty_and_named() {
    let mut mulg = h2_mulg();
    let lines = halo1_lines(&sheet());
    let double = lines[mp::DOUBLE_KILL].clone().unwrap();
    let mut out = Copied::default();
    copy_events(&mut mulg, &lines, &mut |k: &TagKey| *k != double, &mut out);
    assert_eq!(out.missing, vec![double]);
    let rt = child(&mulg, 0, s::MULG_RUNTIME).unwrap();
    let flavor = &mulg.nodes[child(&mulg, rt, s::FLAVOR_EVENTS).unwrap()];
    assert!(is_empty_slot(flavor, s::EVENT_SOUNDS));
}

// ---- the alarms ----

/// Halo 2's HUD globals' cues: shield hit, charge, low, depleted, rocket
/// tracking.
fn h2_hudg() -> Tree {
    let mut t = T::new(s::HUDG_SIZE);
    let c = t.block(0, s::SOUND_CUES, 5, s::SOUND_CUE_SIZE, 0);
    for (i, (name, bits)) in
        [("shield_hit", 2u32), ("shield_charge", 1), ("shield_low", 4), ("shield_depleted", 8), ("tracking", 0x100)]
            .into_iter()
            .enumerate()
    {
        let e = i * s::SOUND_CUE_SIZE;
        t.reference(c, e + s::CUE_SPARTAN, &k(b"lsnd", &format!(r"sound\ui\{name}")));
        t.reference(c, e + s::CUE_ELITE, &k(b"lsnd", &format!(r"sound\ui\{name}_dervish")));
        t.put(c, e + s::CUE_LATCHED, &bits.to_le_bytes());
    }
    t.0
}

/// A unit HUD sheet with Halo 1's shield low and low-health heartbeat.
fn alarms() -> Tree {
    let mut t = T::new(s::HUDG_SIZE);
    let c = t.block(0, s::SOUND_CUES, 2, s::SOUND_CUE_SIZE, 0);
    for (i, (name, bits)) in [("shield_low", 4u32), ("health_low_heart", 0x10)].into_iter().enumerate() {
        let e = i * s::SOUND_CUE_SIZE;
        let key = h1(b"lsnd", &format!(r"sound\sfx\ui\{name}"));
        t.reference(c, e + s::CUE_SPARTAN, &key);
        t.reference(c, e + s::CUE_ELITE, &key);
        t.put(c, e + s::CUE_LATCHED, &bits.to_le_bytes());
    }
    t.0
}

#[test]
fn the_hud_alarms_are_the_player_unit_huds_and_no_more() {
    let mut hudg = h2_hudg();
    let mut out = Copied::default();
    copy_cues(&mut hudg, &alarms(), &mut |_: &TagKey| true, &mut out);
    let c = &hudg.nodes[child(&hudg, 0, s::SOUND_CUES as u32).unwrap()];
    assert_eq!(c.count, 2);
    let heart = h1(b"lsnd", r"sound\sfx\ui\health_low_heart");
    let e = s::SOUND_CUE_SIZE;
    assert_eq!(ref_at(c, e + s::CUE_SPARTAN), Some(heart.clone()));
    assert_eq!(ref_at(c, e + s::CUE_ELITE), Some(heart));
    assert_eq!(c.bytes[e + s::CUE_LATCHED..e + s::CUE_LATCHED + 4], 0x10u32.to_le_bytes());
    // Halo 2's shield cues and rocket tracking are gone with their node.
    assert!(named(&hudg).iter().all(|k| k.path.starts_with("halo1")), "{:?}", named(&hudg));
    assert_eq!(out.fields, 2);

    // A unit HUD with no warning sounds leaves the list empty.
    let mut hudg = h2_hudg();
    copy_cues(&mut hudg, &T::new(s::HUDG_SIZE).0, &mut |_: &TagKey| true, &mut Copied::default());
    assert_eq!(child(&hudg, 0, s::SOUND_CUES as u32), None);
    assert_eq!(hudg.nodes[0].bytes[s::SOUND_CUES..s::SOUND_CUES + 4], [0; 4]);
    assert_eq!(hudg.nodes.len(), 1);
}

// ---- through the sandbox source ----

#[derive(Default)]
struct Mem(Vec<LooseTag>);

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.0.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.0.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, _: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Err(tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

const SANDBOX: &str = r"
sandbox: bb
name: B
prefix: 'halo1\'
health: halo1
hud: halo1
player:
  multiplayer: { group: bipd, path: 'halo1\mp' }
  campaign:    { group: bipd, path: 'halo1\camp' }
  alarms:
    multiplayer: { group: hudg, path: 'halo1\ui\hud\cyborg_mp' }
    campaign:    { group: hudg, path: 'halo1\ui\hud\cyborg' }
globals: { group: matg, path: 'halo1\globals\globals' }
";

/// A multiplayer level whose globals name the HUD globals; the store holds
/// the sheets and every Halo 1 sound but the multiplayer alarm's heartbeat.
fn level() -> (Mem, crate::sandbox::Resolved, TagKey, TagKey) {
    let scnr = k(b"scnr", r"halo1\levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let hudg = k(b"hudg", r"ui\hud\default");
    let mulg = k(b"mulg", r"multiplayer\multiplayer_globals");
    let def = def_of(FourCC(*b"scnr")).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(1)).unwrap();
    let scenario = encode(def, scnr.clone(), &rec, Region::Metadata).unwrap();
    let mut globals = T::new(s::MATG_SIZE);
    let ui = globals.block(0, 0x110, 1, 0x98, 0);
    globals.reference(ui, 0x30, &hudg);
    let mut tags = vec![
        scenario,
        globals.loose(matg.clone()),
        LooseTag { key: hudg.clone(), body: Body::Tree(h2_hudg()) },
        LooseTag { key: mulg.clone(), body: Body::Tree(h2_mulg()) },
        LooseTag { key: k(b"matg", r"halo1\globals\globals"), body: Body::Tree(sheet()) },
        LooseTag { key: k(b"hudg", r"halo1\ui\hud\cyborg_mp"), body: Body::Tree(alarms()) },
        LooseTag { key: k(b"hudg", r"halo1\ui\hud\cyborg"), body: Body::Tree(T::new(s::HUDG_SIZE).0) },
    ];
    let mut held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    held.extend([k(b"bipd", r"halo1\mp"), k(b"bipd", r"halo1\camp")]);
    for t in [sheet(), alarms()] {
        held.extend(named(&t));
    }
    held.remove(&h1(b"lsnd", r"sound\sfx\ui\health_low_heart"));
    for key in &held {
        if !tags.iter().any(|t| &t.key == key) {
            tags.push(T::new(4).loose(key.clone()));
        }
    }
    let set = resolve(vec![Sandbox::parse("bb.sandbox.yaml", SANDBOX).unwrap()], &held).unwrap();
    (Mem(tags), set, scnr, matg)
}

#[test]
fn a_halo1_build_reads_halo1s_announcer_and_its_units_alarms() {
    let (mem, set, scnr, matg) = level();
    let mut src = SandboxSource::new(mem, set, "bb", scnr, matg).unwrap();
    let hud = src.read(&k(b"hudg", r"ui\hud\default")).unwrap().unwrap();
    let Body::Tree(hud) = &hud.body else { panic!("tree") };
    let c = &hud.nodes[child(hud, 0, s::SOUND_CUES as u32).unwrap()];
    assert_eq!(c.count, 2);
    assert_eq!(ref_at(c, s::CUE_SPARTAN), Some(h1(b"lsnd", r"sound\sfx\ui\shield_low")));
    // The heartbeat the store lacks: empty, named.
    assert!(is_empty_slot(c, s::SOUND_CUE_SIZE + s::CUE_SPARTAN));
    assert_eq!(src.applied().missing, vec![h1(b"lsnd", r"sound\sfx\ui\health_low_heart")]);

    let mulg = src.read(&k(b"mulg", r"multiplayer\multiplayer_globals")).unwrap().unwrap();
    let Body::Tree(mulg) = &mulg.body else { panic!("tree") };
    let rt = child(mulg, 0, s::MULG_RUNTIME).unwrap();
    let flavor = &mulg.nodes[child(mulg, rt, s::FLAVOR_EVENTS).unwrap()];
    assert_eq!(ref_at(flavor, s::EVENT_SOUNDS), Some(h1(b"snd!", r"sound\dialog\multiplayer1\double_kill")));
    assert_eq!(src.applied().silenced, 2);
    // Two cues, two responses with a Halo 1 line.
    assert_eq!(src.applied().sheet_fields, 2 + 2);
}

// ---- the scoreboard ----

/// The multiplayer globals' universal element names the target's
/// scoreboard in place of Halo 2's, keeping every other byte.
#[test]
fn the_multiplayer_globals_name_the_targets_scoreboard() {
    let h2 = k(b"nhdt", r"ui\hud\scoreboard");
    let h3 = k(b"nhdt", r"halo3\ui\chud\scoreboard_h3_hud");
    let mut t = T::new(0x10);
    let u = t.block(0, 0x8, 1, 0x568, 0);
    t.reference(u, SCOREBOARD, &h2);
    t.put(u, 0x548, &[7; 8]);
    let mut tree = t.0;
    assert_eq!(set_scoreboard(&mut tree, &h3), Ok(true));
    let node = &tree.nodes[u];
    assert_eq!(ref_at(node, SCOREBOARD), Some(h3.clone()));
    assert_eq!(&node.bytes[SCOREBOARD..SCOREBOARD + 4], b"tdhn", "the group word, little-endian");
    assert_eq!(&node.bytes[0x548..0x550], &[7; 8]);
    assert_eq!(named(&tree), BTreeSet::from([h3.clone()]), "Halo 2's scoreboard is no longer named");
    // No universal element: nothing to name it in.
    let mut empty = T::new(0x10).0;
    assert_eq!(set_scoreboard(&mut empty, &h3), Ok(false));
    // An element too short to hold it is an error.
    let mut short = T::new(0x10);
    short.block(0, 0x8, 1, 0x100, 0);
    assert!(set_scoreboard(&mut short.0, &h3).is_err());
}

// ---- Halo 3's global materials ---------------------------------------------

mod materials {
    use h1_convert::materials::{GLOBAL_MATERIAL_SIZE as SIZE, GLOBAL_MATERIALS, sheet as x};

    use super::*;

    fn string(t: &mut T, n: usize, at: usize, s: &str) {
        let f = &mut t.0.nodes[n].fields;
        f.push((at as u32, Value::String(s.to_owned())));
        f.sort_by_key(|f| f.0);
    }

    fn null_ref(t: &mut T, n: usize, at: usize) {
        t.put(n, at, &[0xff; 8]);
    }

    /// Halo 2's globals with two materials: `default_material`, and
    /// `hard_metal_thin` (friction 0.5, a small and a medium sound, its
    /// material effects).
    fn globals() -> Tree {
        let mut t = T::new(0x284);
        let m = t.block(0, GLOBAL_MATERIALS, 2, SIZE, 0);
        string(&mut t, m, 0, "default_material");
        string(&mut t, m, SIZE, "hard_metal_thin");
        t.put(m, SIZE + x::FRICTION, &0.5f32.to_le_bytes());
        for i in 0..x::SWEETENER_COUNT {
            null_ref(&mut t, m, x::SWEETENERS + 8 * i);
            null_ref(&mut t, m, SIZE + x::SWEETENERS + 8 * i);
        }
        t.reference(m, SIZE + x::SWEETENERS, &k(b"snd!", "h2\\metal_small"));
        t.reference(m, SIZE + x::SWEETENERS + 8, &k(b"snd!", "h2\\metal_medium"));
        t.reference(m, SIZE + 0xac, &k(b"foot", "h2\\metal"));
        t.0
    }

    /// A sheet of one Halo 3 material for element `index`: the fence, on
    /// `alias`, friction 0.9, restitution 0.1, density 3, its own small
    /// sound and no medium one.
    pub(super) fn sheet(index: i16, alias: &str) -> Tree {
        let mut t = T::new(0x284);
        let m = t.block(0, GLOBAL_MATERIALS, 1, x::ELEMENT, 0);
        string(&mut t, m, x::NAME, "hard_metal_thin_hum_fence");
        string(&mut t, m, x::PARENT_NAME, "hard_metal_thin");
        string(&mut t, m, x::GENERAL_ARMOR, "metal");
        string(&mut t, m, x::ALIAS, alias);
        t.put(m, x::FRICTION, &0.9f32.to_le_bytes());
        t.put(m, x::RESTITUTION, &0.1f32.to_le_bytes());
        t.put(m, x::DENSITY, &3.0f32.to_le_bytes());
        t.put(m, x::INDEX, &index.to_le_bytes());
        for i in 0..x::SWEETENER_COUNT {
            null_ref(&mut t, m, x::SWEETENERS + 8 * i);
        }
        t.reference(m, x::SWEETENERS, &k(b"snd!", "halo3\\fence_small"));
        t.0
    }

    fn materials(tree: &Tree) -> &Node {
        &tree.nodes[child(tree, 0, GLOBAL_MATERIALS as u32).unwrap()]
    }

    /// Ported: element 2 is the fence, with Halo 3's name, parent, armor,
    /// physics and sweeteners over its alias's bytes; the alias's material
    /// effects stand; the root's count is 3; the extension is not copied.
    #[test]
    fn a_ported_material_is_appended_with_its_own_values() {
        let mut g = globals();
        assert_eq!(append_materials(&mut g, &sheet(2, "hard_metal_thin"), true), Ok(1));
        let m = materials(&g);
        assert_eq!((m.count, m.size as usize, m.bytes.len()), (3, SIZE, 3 * SIZE));
        assert_eq!(&g.nodes[0].bytes[GLOBAL_MATERIALS..GLOBAL_MATERIALS + 4], &3u32.to_le_bytes());
        let e = 2 * SIZE;
        assert_eq!(string_at(m, e + x::NAME).as_deref(), Some("hard_metal_thin_hum_fence"));
        assert_eq!(string_at(m, e + x::PARENT_NAME).as_deref(), Some("hard_metal_thin"));
        assert_eq!(string_at(m, e + x::GENERAL_ARMOR).as_deref(), Some("metal"));
        assert_eq!(f32_at(m, e + x::FRICTION), 0.9);
        assert_eq!(f32_at(m, e + x::RESTITUTION), 0.1);
        assert_eq!(f32_at(m, e + x::DENSITY), 3.0);
        assert_eq!(ref_at(m, e + x::SWEETENERS), Some(k(b"snd!", "halo3\\fence_small")));
        assert!(is_empty_slot(m, e + x::SWEETENERS + 8), "Halo 3 has no medium sound: none plays");
        assert_eq!(ref_at(m, e + 0xac), Some(k(b"foot", "h2\\metal")), "the alias's material effects stand");
        // Elements 0 and 1 are as they were.
        assert_eq!(string_at(m, SIZE + x::NAME).as_deref(), Some("hard_metal_thin"));
        assert_eq!(f32_at(m, SIZE + x::FRICTION), 0.5);
        assert_eq!(ref_at(m, SIZE + x::SWEETENERS), Some(k(b"snd!", "h2\\metal_small")));
        let mut sorted = m.fields.clone();
        sorted.sort_by_key(|f| f.0);
        assert_eq!(sorted, m.fields);
    }

    /// Not ported (a Halo 1 or Halo 2 build of a Halo 3 level): element 2
    /// is a copy of the alias under the fence's name, so the level's index
    /// 2 resolves to Halo 2's thin metal.
    #[test]
    fn an_aliased_material_is_its_halo2_alias_under_the_halo3_name() {
        let mut g = globals();
        assert_eq!(append_materials(&mut g, &sheet(2, "hard_metal_thin"), false), Ok(1));
        let m = materials(&g);
        let e = 2 * SIZE;
        assert_eq!(string_at(m, e + x::NAME).as_deref(), Some("hard_metal_thin_hum_fence"));
        assert_eq!(string_at(m, e + x::PARENT_NAME), None);
        assert_eq!(f32_at(m, e + x::FRICTION), 0.5);
        assert_eq!(ref_at(m, e + x::SWEETENERS), Some(k(b"snd!", "h2\\metal_small")));
        assert_eq!(ref_at(m, e + x::SWEETENERS + 8), Some(k(b"snd!", "h2\\metal_medium")));
        assert!(!named(&g).contains(&k(b"snd!", "halo3\\fence_small")));
    }

    /// A sheet made after another count of Halo 2 materials, an alias the
    /// globals lack, and globals with no materials are errors; a sheet with
    /// no materials appends none.
    #[test]
    fn a_sheet_that_does_not_fit_the_globals_is_an_error() {
        let e = append_materials(&mut globals(), &sheet(5, "hard_metal_thin"), true).unwrap_err();
        assert!(e.contains("element 5") && e.contains("2 materials"), "{e}");
        let e = append_materials(&mut globals(), &sheet(2, "mystery"), false).unwrap_err();
        assert!(e.contains("mystery"), "{e}");
        let e = append_materials(&mut T::new(0x284).0, &sheet(0, "default_material"), true).unwrap_err();
        assert!(e.contains("no materials"), "{e}");
        let mut g = globals();
        assert_eq!(append_materials(&mut g, &T::new(0x284).0, true), Ok(0));
        assert_eq!(materials(&g).count, 2);
    }

    fn cinematic() -> Tree {
        let mut g = T::new(0x284);
        let m = g.block(0, GLOBAL_MATERIALS, 1, SIZE, 0);
        string(&mut g, m, 0, "default_material");
        g.put(m, x::FRICTION, &0.75f32.to_le_bytes());
        g.reference(m, 0xac, &k(b"foot", "level\\default"));
        g.0
    }

    #[test]
    fn cinematic_keeps_its_default_and_completes_the_export_before_the_sheet() {
        let mut level = cinematic();
        let remap = MaterialRemap::prepare(&globals(), &mut level).unwrap();
        assert!(remap.is_none());
        assert_eq!(&level.nodes[0].bytes[GLOBAL_MATERIALS..GLOBAL_MATERIALS + 4], &2u32.to_le_bytes());
        assert_eq!(append_for_level(&mut level, &sheet(2, "hard_metal_thin"), true, remap), Ok(1));
        let m = materials(&level);
        assert_eq!(m.count, 3);
        assert_eq!(f32_at(m, x::FRICTION), 0.75);
        assert_eq!(ref_at(m, 0xac), Some(k(b"foot", "level\\default")));
        assert_eq!(string_at(m, SIZE).as_deref(), Some("hard_metal_thin"));
        assert_eq!(f32_at(m, SIZE + x::FRICTION), 0.5);
        assert_eq!(ref_at(m, SIZE + x::SWEETENERS), Some(k(b"snd!", "h2\\metal_small")));
        assert_eq!(string_at(m, 2 * SIZE).as_deref(), Some("hard_metal_thin_hum_fence"));
        assert_eq!(ref_at(m, 2 * SIZE + 0xac), Some(k(b"foot", "h2\\metal")));
    }

    #[test]
    fn cinematic_completion_rejects_incompatible_or_malformed_materials() {
        let mut level = cinematic();
        let m = child(&level, 0, GLOBAL_MATERIALS as u32).unwrap();
        level.nodes[m].fields[0].1 = Value::String("other".into());
        assert!(MaterialRemap::prepare(&globals(), &mut level).is_err());
        assert!(MaterialRemap::prepare(&map_pack(), &mut globals()).is_err());
        let mut export = globals();
        let m = child(&export, 0, GLOBAL_MATERIALS as u32).unwrap();
        export.nodes[m].fields[0].1 = Value::String("other".into());
        assert!(MaterialRemap::prepare(&export, &mut cinematic()).is_err());
        export.nodes[m].fields[0].1 = Value::String("default_material".into());
        export.nodes[m].fields.push(((SIZE + 8) as u32, Value::Block(0)));
        assert!(MaterialRemap::prepare(&export, &mut cinematic()).is_err());
        export.nodes[m].bytes.pop();
        assert!(MaterialRemap::prepare(&export, &mut cinematic()).is_err());
    }

    fn map_pack() -> Tree {
        let mut g = T::new(0x284);
        let m = g.block(0, GLOBAL_MATERIALS, 3, SIZE, 0);
        string(&mut g, m, 0, "default_material");
        string(&mut g, m, SIZE, "hard_metal_thin");
        string(&mut g, m, 2 * SIZE, "tough_inorganic_plastic_container");
        g.0
    }

    #[test]
    fn map_pack_keeps_native_materials_and_checks_the_export_indices() {
        let mut level = map_pack();
        let remap = MaterialRemap::between(&globals(), &level).unwrap();
        assert!(remap.is_some());
        assert!(MaterialRemap::between(&globals(), &globals()).unwrap().is_none());
        let mut wrong = sheet(2, "hard_metal_thin");
        let i = child(&wrong, 0, GLOBAL_MATERIALS as u32).unwrap();
        wrong.nodes[i].bytes[x::HALO3_INDEX] = 1;
        assert!(append_for_level(&mut level, &wrong, true, remap).is_err());
        assert!(append_for_level(&mut level, &sheet(3, "hard_metal_thin"), true, remap).is_err());
        let extra_alias = sheet(2, "tough_inorganic_plastic_container");
        assert!(append_for_level(&mut level, &extra_alias, true, remap).is_err());
        assert_eq!(append_for_level(&mut level, &sheet(2, "hard_metal_thin"), true, remap), Ok(1));
        let m = materials(&level);
        assert_eq!(m.count, 4);
        assert_eq!(string_at(m, 2 * SIZE).as_deref(), Some("tough_inorganic_plastic_container"));
        assert_eq!(string_at(m, 3 * SIZE).as_deref(), Some("hard_metal_thin_hum_fence"));
        assert_eq!(f32_at(m, 3 * SIZE + x::FRICTION), 0.9);
        assert!(MaterialRemap::between(&level, &globals()).is_err());
        let i = child(&level, 0, GLOBAL_MATERIALS as u32).unwrap();
        level.nodes[i].fields[0].1 = Value::String("wrong".into());
        assert!(MaterialRemap::between(&globals(), &level).is_err());
    }

    #[test]
    fn map_pack_moves_only_halo3_global_references() {
        let remap = MaterialRemap::between(&globals(), &map_pack()).unwrap().unwrap();
        for (path, expected) in [(r"halo3\object", 3i16), (r"halo1\object", 2), ("object", 2)] {
            let mut t = T::new(0x108);
            let m = t.block(0, 0x58, 2, 0x14, 0);
            t.put(m, 0x10, &2i16.to_le_bytes());
            t.put(m, 0x14 + 0x10, &1i16.to_le_bytes());
            let damage = t.block(0, 0x60, 1, 0xf8, 0);
            t.put(damage, 0xcc, &2i16.to_le_bytes());
            t.put(damage, 0xce, &(-1i16).to_le_bytes());
            let mut tag = t.loose(k(b"hlmt", path));
            remap.apply(&mut tag, 1).unwrap();
            let Body::Tree(t) = tag.body else { panic!() };
            assert_eq!(&t.nodes[m].bytes[0x10..0x12], &expected.to_le_bytes());
            assert_eq!(&t.nodes[m].bytes[0x24..0x26], &1i16.to_le_bytes());
            assert_eq!(&t.nodes[damage].bytes[0xcc..0xce], &expected.to_le_bytes());
            assert_eq!(&t.nodes[damage].bytes[0xce..0xd0], &(-1i16).to_le_bytes());
        }

        let mut t = T::new(8);
        let effects = t.block(0, 0, 2, 0x18, 0);
        let sound = t.block(effects, 0x18 + 8, 1, 0x18, 0);
        let effect = t.block(effects, 0x10, 1, 0x18, 0);
        t.put(sound, 0x14, &2i16.to_le_bytes());
        t.put(effect, 0x14, &3i16.to_le_bytes());
        let mut tag = t.loose(k(b"foot", r"halo3\effects"));
        assert!(remap.apply(&mut tag.clone(), 1).is_err());
        remap.apply(&mut tag, 2).unwrap();
        let Body::Tree(t) = tag.body else { panic!() };
        assert_eq!(&t.nodes[sound].bytes[0x14..0x16], &3i16.to_le_bytes());
        assert_eq!(&t.nodes[effect].bytes[0x14..0x16], &4i16.to_le_bytes());
    }

    #[test]
    fn map_pack_remaps_collision_and_unit_fields_at_their_own_stride() {
        let remap = MaterialRemap::between(&globals(), &map_pack()).unwrap().unwrap();
        for (group, root, block, offset) in [
            (b"sbsp", 0x23c, Some((0xc, 0x14)), 0x8),
            (b"vehi", 0x3d8, Some((0x2f0, 0x4c)), 0x40),
            (b"proj", 0x1ec, Some((0x19c, 0x58)), 0x10),
            (b"bipd", 0x39c, None, 0x280),
            (b"crea", 0x180, None, 0xf0),
        ] {
            let mut t = T::new(root);
            let (node, at) = match block {
                Some((at, size)) => (t.block(0, at, 2, size, 0), size + offset),
                None => (0, offset),
            };
            t.put(node, at, &3i16.to_le_bytes());
            t.put(node, at - 2, &2i16.to_le_bytes());
            let mut tag = t.loose(k(group, r"halo3\test"));
            remap.apply(&mut tag, 2).unwrap();
            let Body::Tree(t) = tag.body else { panic!() };
            assert_eq!(&t.nodes[node].bytes[at - 2..at + 2], &[2, 0, 4, 0]);
        }
    }

    const NATIVE: &str = r"
sandbox: aa
name: A
prefix: ''
health: halo2
hud: halo2
player:
  multiplayer: { group: bipd, path: 'a\mp' }
  campaign:    { group: bipd, path: 'a\camp' }
";

    /// A Halo 3 level under Halo 2's own sandbox (the import's native
    /// sandbox): the store's sheet at `halo3\globals\materials` is read and
    /// appended as Halo 2 aliases, and the root's count follows. The sheet
    /// is one file to a read, however many lines the Halo 3 store's index
    /// keeps for the key (one per converter version).
    fn halo3_level(with_sheet: bool) -> Result<(Tree, usize), String> {
        let scnr = k(b"scnr", r"halo3\levels\multi\guardian\guardian");
        let matg = k(b"matg", r"globals\globals");
        // A main-menu scenario (type 2): the player units are not this test's,
        // the globals' materials are.
        let def = def_of(FourCC(*b"scnr")).unwrap();
        let mut rec = default_record(def);
        rec.set("scenario_type", Val::Int(2)).unwrap();
        let scenario = encode(def, scnr.clone(), &rec, Region::Metadata).unwrap();
        let mut tags = vec![
            LooseTag { key: matg.clone(), body: Body::Tree(globals()) },
            scenario,
            // The sandbox's player units are in the store, or it is not offered.
            T::new(4).loose(k(b"bipd", r"a\mp")),
            T::new(4).loose(k(b"bipd", r"a\camp")),
        ];
        if with_sheet {
            let key = k(b"matg", x::PATH);
            tags.push(LooseTag { key, body: Body::Tree(sheet(2, "hard_metal_thin")) });
        }
        let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
        let set = resolve(vec![Sandbox::parse("aa.sandbox.yaml", NATIVE).unwrap()], &held).unwrap();
        let mut src = SandboxSource::new(Mem(tags), set, "aa", scnr, matg.clone()).unwrap();
        let out = src.read(&matg).map_err(|e| e.to_string())?.expect("the globals");
        let Body::Tree(t) = out.body else { panic!("a tree") };
        Ok((t, src.applied().materials))
    }

    #[test]
    fn a_halo3_level_under_halo2s_sandbox_reads_the_sheet_the_store_holds() {
        let (g, n) = halo3_level(true).unwrap();
        assert_eq!(n, 1);
        assert_eq!(materials(&g).count, 3);
    }

    #[test]
    fn a_halo3_level_with_no_sheet_in_the_store_is_an_error_naming_it() {
        let e = halo3_level(false).unwrap_err();
        assert!(e.contains(x::PATH) && e.contains("not in the store"), "{e}");
    }
}

/// Resolve the model from the Elite biped, even when their paths differ and
/// a caller reads the model before either the biped or globals. Only the MP
/// build changes the two maxima in its private copy of that model.
#[test]
fn multiplayer_elite_applies_camera_to_its_biped_and_vitality_to_its_model() {
    let elite = k(b"bipd", "elite");
    let model = k(b"hlmt", "armoured");
    let other = k(b"hlmt", "cyborg");
    let mut biped = T::new(0x22c);
    biped.put(0, 0x218, &0.62f32.to_le_bytes());
    biped.put(0, 0x21c, &0.45f32.to_le_bytes());
    biped.reference(0, 0x34, &model);
    let mut raised = biped.0.clone();
    raised.nodes[0].bytes[0x218..0x21c].copy_from_slice(&0.81f32.to_le_bytes());
    raised.nodes[0].bytes[0x21c..0x220].copy_from_slice(&0.51f32.to_le_bytes());
    let mut retail = T::new(0xfc);
    let d = retail.block(0, 0x60, 1, 0xf8, 0xac);
    retail.put(d, 0x28, &45.0f32.to_le_bytes());
    retail.put(d, 0x8c, &70.0f32.to_le_bytes());
    let mut mp = retail.0.clone();
    mp.nodes[d].bytes[0x28..0x2c].copy_from_slice(&93.0f32.to_le_bytes());
    mp.nodes[d].bytes[0x8c..0x90].copy_from_slice(&57.0f32.to_le_bytes());
    let arms = r"halo1\arms";
    let row = format!(
        r"  elite:
    unit: {{group: bipd, path: elite}}
    arms: {{group: mode, path: '{arms}'}}
    vitality: {{body: 93, shield: 57}}
  alarms:"
    );
    let yaml = SANDBOX.replace("  alarms:", &row);
    for (mode, camera) in [(0, true), (1, false), (1, true)] {
        let yaml = if camera {
            yaml.replace("    vitality:", "    camera: {standing: 0.81, crouching: 0.51}\n    vitality:")
        } else {
            yaml.clone()
        };
        let (mut mem, _, scnr, matg) = level();
        let def = def_of(scnr.group).unwrap();
        let mut rec = default_record(def);
        rec.set("scenario_type", Val::Int(mode)).unwrap();
        mem.0.retain(|t| t.key != scnr);
        mem.0.extend([
            encode(def, scnr.clone(), &rec, Region::Metadata).unwrap(),
            LooseTag {
                key: elite.clone(),
                body: Body::Tree(biped.0.clone()),
            },
            T::new(4).loose(k(b"mode", arms)),
            LooseTag {
                key: model.clone(),
                body: Body::Tree(retail.0.clone()),
            },
            LooseTag {
                key: other.clone(),
                body: Body::Tree(retail.0.clone()),
            },
        ]);
        let held: BTreeSet<TagKey> = mem.keys().into_iter().collect();
        let sandbox = Sandbox::parse("bb.sandbox.yaml", &yaml).unwrap();
        let set = resolve(vec![sandbox], &held).unwrap();
        let mut src = SandboxSource::new(mem, set, "bb", scnr, matg).unwrap();
        let expected = if mode == 1 { &mp } else { &retail.0 };
        assert_eq!(
            src.read(&model).unwrap().unwrap().body,
            Body::Tree(expected.clone())
        );
        let eye = if camera && mode == 1 { &raised } else { &biped.0 };
        assert_eq!(src.read(&elite).unwrap().unwrap().body, Body::Tree(eye.clone()));
        assert_eq!(src.inner_mut().read(&elite).unwrap().unwrap().body, Body::Tree(biped.0.clone()));
        assert_eq!(
            src.read(&other).unwrap().unwrap().body,
            Body::Tree(retail.0.clone())
        );
        assert_eq!(
            src.inner_mut().read(&model).unwrap().unwrap().body,
            Body::Tree(retail.0.clone())
        );
    }
}

/// A globals tree whose damage table's first element holds `groups`: each
/// a name and its armour names' multipliers.
fn damage_globals(groups: &[(&str, &[(&str, f32)])]) -> Tree {
    let mut t = T::new(0x284);
    let table = t.block(0, DAMAGE_TABLE as usize, 1, 8, 0);
    let g = t.block(table, 0, groups.len(), 0xc, 0);
    for (i, (name, modifiers)) in groups.iter().enumerate() {
        t.0.nodes[g].fields.push(((i * 0xc) as u32, Value::String((*name).to_owned())));
        t.0.nodes[g].fields.sort_by_key(|f| f.0);
        let m = t.block(g, i * 0xc + 4, modifiers.len(), 8, 0);
        for (k, (armor, multiplier)) in modifiers.iter().enumerate() {
            t.0.nodes[m].fields.push(((k * 8) as u32, Value::String((*armor).to_owned())));
            t.put(m, k * 8 + 4, &multiplier.to_le_bytes());
        }
    }
    t.0
}

/// The first element's groups of `tree`'s damage table, as names and
/// multipliers.
fn groups_of(tree: &Tree) -> Vec<(String, Vec<(String, f32)>)> {
    damage_groups(tree).map(|(_, g)| g).unwrap_or_default()
}

/// Halo 3's damage table joins the build's: a new damage name is added
/// with its modifiers, a shared one takes the sheet's multiplier for each
/// armour name the sheet lists and keeps the build's others, and nothing
/// else changes. The build sorts the lists by string ID afterwards.
#[test]
fn the_damage_table_takes_the_sheets_groups_and_modifiers() {
    let mut g = damage_globals(&[("ballistic", &[("human_armor", 1.0), ("covenant_armor", 0.5)])]);
    let sheet = damage_globals(&[
        ("ballistic", &[("covenant_armor", 0.75), ("spartan_armor", 2.0)]),
        ("plasma", &[("spartan_armor", 1.5)]),
    ]);
    assert_eq!(merge_damage_table(&mut g, &sheet), Ok(2));
    let s = |x: &str| x.to_owned();
    assert_eq!(
        groups_of(&g),
        vec![
            (s("ballistic"), vec![(s("human_armor"), 1.0), (s("covenant_armor"), 0.75), (s("spartan_armor"), 2.0)]),
            (s("plasma"), vec![(s("spartan_armor"), 1.5)]),
        ]
    );
    // No node is left that the root does not reach.
    let mut pruned = g.clone();
    prune(&mut pruned);
    assert_eq!(pruned.nodes.len(), g.nodes.len());

    // A sheet with no table changes nothing; globals with none are an error.
    let before = g.clone();
    assert_eq!(merge_damage_table(&mut g, &T::new(0x284).0), Ok(0));
    assert_eq!(g.nodes, before.nodes);
    assert!(merge_damage_table(&mut T::new(0x284).0, &sheet).is_err());
}

// ---- the player globals sheet's extension ------------------------------------

/// A player globals sheet as `h3_convert::player_globals` writes it: Halo 2's
/// root plus the extension, in Halo 3's format, with the player information
/// at its offsets, a falling damage reference and the movement block.
fn player_sheet() -> Tree {
    let mut t = T::new(0x304);
    t.put(0, EXTENSION, &tags::defs::EXTENSION_SIGNATURE.to_le_bytes());
    t.put(0, 0x2ac, &7.5f32.to_le_bytes());
    t.put(0, 0x2b0, &0.25f32.to_le_bytes());
    t.reference(0, 0x2c4, &k(b"jpt!", r"halo3\globals\falling"));
    let info = t.block(0, 0x130, 1, 0x11c, 0);
    t.put(info, 0x94, &15.0f32.to_le_bytes());
    t.put(info, 0x98, &45.0f32.to_le_bytes());
    t.put(info, 0x9c, &0.75f32.to_le_bytes());
    let m = t.block(0, 0x2fc, 1, 0x40, 0);
    t.put(m, 0, &4.5f32.to_le_bytes());
    t.0.format = tags::repo::TagFormat::Halo3;
    t.0
}

/// A retail globals: Halo 2's `0x284` bytes, in Halo 2's format, with a block
/// of its own the copy keeps.
fn retail_globals() -> Tree {
    let mut t = T::new(EXTENSION);
    let own = t.block(0, 0x110, 1, 0x98, 3);
    assert_eq!(own, 1);
    t.0
}

/// The extension joins the globals: the root grows to the sheet's size, the
/// signature, numbers and falling damage reference come over, the movement
/// block is a node of the globals' own, Halo 2's fields stay, and the globals
/// are in the sheet's format.
#[test]
fn the_player_numbers_extension_joins_the_globals_in_the_sheets_format() {
    let mut g = retail_globals();
    let sheet = player_sheet();
    assert_eq!(copy_extension(&mut g, &sheet), Ok(0x304 - EXTENSION));
    assert_eq!(g.format, tags::repo::TagFormat::Halo3);
    let root = &g.nodes[0];
    assert_eq!((root.bytes.len(), root.size), (0x304, 0x304));
    assert_eq!(&root.bytes[EXTENSION..EXTENSION + 4], &tags::defs::EXTENSION_SIGNATURE.to_le_bytes());
    assert_eq!(f32_at(root, 0x2ac), 7.5);
    assert_eq!(f32_at(root, 0x2b0), 0.25);
    assert_eq!(ref_at(root, 0x2c4), Some(k(b"jpt!", r"halo3\globals\falling")));
    let m = &g.nodes[child(&g, 0, 0x2fc).expect("the movement block")];
    assert_eq!((m.count, f32_at(m, 0)), (1, 4.5));
    // Halo 2's own block stays, byte for byte.
    assert_eq!(g.nodes[child(&g, 0, 0x110).unwrap()].bytes, vec![3; 0x98]);
    // The fields stay sorted, and no node is left that the root does not reach.
    assert!(root.fields.windows(2).all(|w| w[0].0 < w[1].0));
    let mut pruned = g.clone();
    prune(&mut pruned);
    assert_eq!(pruned.nodes.len(), g.nodes.len());
    // The sheet itself is untouched.
    assert_eq!(sheet, player_sheet());
}

/// A sheet with no extension, or in Halo 2's format, is an error naming it,
/// and the globals are left as they were.
#[test]
fn a_sheet_without_player_numbers_is_a_named_error() {
    let mut g = retail_globals();
    let before = g.clone();
    let err = copy_extension(&mut g, &T::new(EXTENSION).0).unwrap_err();
    assert!(err.contains("no extension"), "{err}");
    let mut halo2 = player_sheet();
    halo2.format = tags::repo::TagFormat::Halo2;
    let err = copy_extension(&mut g, &halo2).unwrap_err();
    assert!(err.contains("Halo 2's format"), "{err}");
    // An older conversion: its root ends at `0x2fc`, with no movement table.
    let mut old = T::new(0x2fc);
    old.put(0, EXTENSION, &tags::defs::EXTENSION_SIGNATURE.to_le_bytes());
    old.0.format = tags::repo::TagFormat::Halo3;
    let err = copy_extension(&mut g, &old.0).unwrap_err();
    assert!(err.contains("no biped movement table"), "{err}");
    let mut data = player_sheet();
    data.nodes[0].fields.push((0x2f0, Value::Data(0)));
    assert!(copy_extension(&mut g, &data).is_err());
    assert_eq!(g, before, "an error leaves the globals alone");
}

/// Halo 2's globals, as a record: the four player representations name a
/// Halo 2 unit each.
fn halo2_globals(key: &TagKey) -> LooseTag {
    let def = def_of(key.group).unwrap();
    let mut rec = default_record(def);
    let mut info = default_record(def.child("player_information").unwrap());
    info.set("walking_speed", Val::Float(2.5)).unwrap();
    info.set("first_person_idle_time", Val::floats(&[10.0, 15.0])).unwrap();
    info.set("first_person_skip_fraction", Val::Float(0.25)).unwrap();
    rec.set("player_information", Val::Block(vec![info])).unwrap();
    let el = def.child("player_representations").expect("player representations");
    let unit = k(b"bipd", r"objects\characters\masterchief\masterchief_mp");
    let reps = (0..4)
        .map(|_| {
            let mut r = default_record(el);
            r.set("unit", Val::Ref { group: unit.group.as_u32(), target: tags::defs::Target::Key(unit.clone()) }).unwrap();
            r
        })
        .collect();
    rec.set("player_representations", Val::Block(reps)).unwrap();
    // Every build reads the globals' material names; Halo 3's sheet names this one as its alias.
    let el = def.child("materials").expect("materials");
    let mut material = default_record(el);
    material.set("name", Val::String(tags::defs::Str::Text("default".into()))).unwrap();
    rec.set("materials", Val::Block(vec![material])).unwrap();
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

/// Halo 3's global materials sheet as the store holds it: one material on
/// the globals' `default`, after the globals' one.
fn halo3_materials_sheet() -> LooseTag {
    LooseTag { key: k(b"matg", h1_convert::materials::sheet::PATH), body: Body::Tree(materials::sheet(1, "default")) }
}

const HALO3_SANDBOX: &str = r"
sandbox: cc
name: C
prefix: 'halo3\'
health: halo2
hud: halo3
movement: halo3
player:
  multiplayer: { group: bipd, path: 'halo3\mp' }
  campaign:    { group: bipd, path: 'halo3\mp' }
player_globals: { group: matg, path: 'halo3\globals\globals' }
";

/// A build for a sandbox that names the player globals sheet reads the
/// sheet's numbers in the globals the level names, in the sheet's format; a
/// store with no sheet does not offer the sandbox, and a sheet that goes
/// missing after is a named error, never the level's own globals.
#[test]
fn a_build_gives_the_globals_the_player_numbers_of_its_sandbox() {
    let scnr = k(b"scnr", r"halo1\levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let sheet_key = k(b"matg", r"halo3\globals\globals");
    let def = def_of(FourCC(*b"scnr")).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(1)).unwrap();
    let scenario = encode(def, scnr.clone(), &rec, Region::Metadata).unwrap();
    let mut tags = vec![
        scenario,
        halo2_globals(&matg),
        halo3_materials_sheet(),
        LooseTag { key: sheet_key.clone(), body: Body::Tree(player_sheet()) },
        T::new(4).loose(k(b"bipd", r"halo3\mp")),
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let set = resolve(vec![Sandbox::parse("cc.sandbox.yaml", HALO3_SANDBOX).unwrap()], &held).unwrap();
    assert!(set.unoffered.is_empty(), "{:?}", set.unavailable);
    let mut src = SandboxSource::new(Mem(tags.clone()), set.clone(), "cc", scnr.clone(), matg.clone()).unwrap();
    let out = src.read(&matg).unwrap().unwrap();
    assert_eq!(out.format(), tags::repo::TagFormat::Halo3);
    let Body::Tree(t) = &out.body else { panic!("tree") };
    assert_eq!(f32_at(&t.nodes[0], 0x2ac), 7.5);
    assert_eq!(src.applied().player_numbers, 0x304 - EXTENSION);

    // A store with no sheet does not offer the sandbox, naming the sheet.
    let mut held_without = held.clone();
    held_without.remove(&sheet_key);
    let none = resolve(vec![Sandbox::parse("cc.sandbox.yaml", HALO3_SANDBOX).unwrap()], &held_without).unwrap();
    assert_eq!(none.unoffered, vec!["cc".to_owned()]);
    assert!(none.unavailable.iter().any(|(_, row, key)| row == "player_globals" && *key == sheet_key));

    // The sheet gone after the sandbox resolved: the build fails naming it.
    tags.retain(|t| t.key != sheet_key);
    let mut src = SandboxSource::new(Mem(tags), set, "cc", scnr, matg.clone()).unwrap();
    let err = src.read(&matg).unwrap_err().to_string();
    assert!(err.contains("halo3\\globals\\globals") && err.contains("player globals sheet"), "{err}");
}

/// A retail level's globals keep their size (Halo 2 finds them first in the
/// metadata, where they cannot grow): with the numbers apart, the globals
/// stay Halo 2's and the numbers are in a tag of their own, a copy of the
/// globals in the sheet's format with the extension.
#[test]
fn a_retail_levels_player_numbers_go_in_a_tag_of_their_own() {
    let scnr = k(b"scnr", r"halo1\levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let sheet_key = k(b"matg", r"halo3\globals\globals");
    let def = def_of(FourCC(*b"scnr")).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(1)).unwrap();
    let tags = vec![
        encode(def, scnr.clone(), &rec, Region::Metadata).unwrap(),
        halo2_globals(&matg),
        halo3_materials_sheet(),
        LooseTag { key: sheet_key, body: Body::Tree(player_sheet()) },
        T::new(4).loose(k(b"bipd", r"halo3\mp")),
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let set = resolve(vec![Sandbox::parse("cc.sandbox.yaml", HALO3_SANDBOX).unwrap()], &held).unwrap();
    let mut src = SandboxSource::new(Mem(tags.clone()), set, "cc", scnr, matg.clone()).unwrap();
    let apart = src.player_numbers_apart().expect("the sandbox names a sheet");
    assert_eq!(apart.group, FourCC(*b"matg"));
    assert!(src.keys().contains(&apart));

    let globals = src.read(&matg).unwrap().unwrap();
    assert_eq!(globals.format(), tags::repo::TagFormat::Halo2, "the level's globals stay Halo 2's");
    let original = tags.iter().find(|t| t.key == matg).unwrap();
    let Body::Tree(g) = &globals.body else { panic!("tree") };
    let Body::Tree(o) = &original.body else { panic!("tree") };
    assert_eq!(g.nodes[0].bytes.len(), o.nodes[0].bytes.len(), "and their root its size");

    let info = &g.nodes[child(g, 0, 0x130).unwrap()];
    assert_eq!([0x94, 0x98, 0x9c].map(|at| f32_at(info, at)), [15.0, 45.0, 0.75]);
    assert_eq!(f32_at(info, 0x24), 2.5, "timing leaves the level's walking speed alone");

    let numbers = src.read(&apart).unwrap().unwrap();
    assert_eq!(numbers.key, apart);
    assert_eq!(numbers.format(), tags::repo::TagFormat::Halo3);
    let Body::Tree(t) = &numbers.body else { panic!("tree") };
    assert_eq!(t.nodes[0].bytes.len(), 0x304);
    assert_eq!(f32_at(&t.nodes[0], 0x2ac), 7.5);
    assert_eq!(src.applied().player_numbers, 0x304 - EXTENSION);
}

/// A grenade slot the store cannot build whole (its model names a shader the
/// import never stored: the claymore and firebomb grenades of a store
/// imported before their shaders were) is emptied and named, so the level
/// still builds; a slot it can build stays.
#[test]
fn a_grenade_slot_the_store_cannot_build_is_dropped_not_the_level() {
    let scnr = k(b"scnr", r"halo1\levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let sheet_key = k(b"matg", r"halo3\globals\globals");
    let (good, bad, shader) = (k(b"eqip", r"halo3\g\good"), k(b"eqip", r"halo3\g\bad"), k(b"rmsh", r"halo3\g\shaders\bad@none"));
    let mut sheet = T(player_sheet());
    let g = sheet.block(0, 0x2f4, 2, 0x1c, 0);
    sheet.reference(g, 0xc, &good);
    sheet.reference(g, 0x1c + 0xc, &bad);
    let def = def_of(FourCC(*b"scnr")).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(1)).unwrap();
    let mut model = T::new(8);
    model.reference(0, 0, &shader);
    let tags = vec![
        encode(def, scnr.clone(), &rec, Region::Metadata).unwrap(),
        halo2_globals(&matg),
        halo3_materials_sheet(),
        sheet.loose(sheet_key),
        T::new(4).loose(k(b"bipd", r"halo3\mp")),
        T::new(4).loose(good.clone()),
        model.loose(bad.clone()),
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let set = resolve(vec![Sandbox::parse("cc.sandbox.yaml", HALO3_SANDBOX).unwrap()], &held).unwrap();
    let mut src = SandboxSource::new(Mem(tags), set, "cc", scnr, matg.clone()).unwrap();
    let out = src.read(&matg).unwrap().unwrap();
    let Body::Tree(t) = &out.body else { panic!("tree") };
    let slots = &t.nodes[child(t, 0, H3_GRENADES).unwrap()];
    assert_eq!(ref_at(slots, 0xc), Some(good), "a slot the store builds stays");
    assert_eq!(ref_at(slots, 0x1c + 0xc), None, "a slot it cannot build is emptied");
    assert!(!named(t).contains(&bad));
}

#[test]
fn first_person_timing_rejects_stale_or_malformed_sheets_without_an_edit() {
    let mut build = T::new(EXTENSION);
    build.block(0, 0x130, 1, 0x11c, 0xab);
    let before = build.0.clone();
    assert!(copy_first_person_timing(&mut build.0, &retail_globals()).is_err());
    for (at, bad) in [(0x94, -1.0), (0x98, 1.0), (0x98, f32::NAN), (0x9c, 1.5)] {
        let mut sheet = player_sheet();
        let src = child(&sheet, 0, 0x130).unwrap();
        put_f32(&mut sheet.nodes[src], at, bad);
        assert!(copy_first_person_timing(&mut build.0, &sheet).is_err());
    }
    assert_eq!(build.0, before);
    copy_first_person_timing(&mut build.0, &player_sheet()).unwrap();
    let row = &build.0.nodes[1].bytes;
    assert!(row[..0x94].iter().chain(&row[0xa0..]).all(|&b| b == 0xab));
}

#[test]
fn first_person_timing_follows_the_weapons_graph_independently_of_movement() {
    use vfs::level_map::Mix;

    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let sheet = k(b"matg", r"halo3\globals\globals");
    let def = def_of(scnr.group).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(1)).unwrap();
    let tags = vec![
        encode(def, scnr.clone(), &rec, Region::Metadata).unwrap(),
        halo2_globals(&matg),
        halo3_materials_sheet(),
        LooseTag { key: sheet, body: Body::Tree(player_sheet()) },
        T::new(4).loose(k(b"bipd", r"halo3\mp")),
        T::new(4).loose(k(b"bipd", r"objects\characters\masterchief\masterchief_mp")),
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let native = r"
sandbox: aa
name: A
prefix: ''
health: halo2
hud: halo2
player:
  multiplayer: { group: bipd, path: 'objects\characters\masterchief\masterchief_mp' }
  campaign: { group: bipd, path: 'objects\characters\masterchief\masterchief_mp' }
";
    let mut set = resolve(vec![
        Sandbox::parse("aa.sandbox.yaml", native).unwrap(),
        Sandbox::parse("cc.sandbox.yaml", HALO3_SANDBOX).unwrap(),
    ], &held).unwrap();
    for (weapons, gameplay, expected, format) in [
        ("cc", "aa", [15.0, 45.0, 0.75], tags::repo::TagFormat::Halo2),
        ("aa", "cc", [10.0, 15.0, 0.25], tags::repo::TagFormat::Halo3),
    ] {
        let mix = Mix {
            weapons: weapons.into(),
            gameplay: gameplay.into(),
            ..Mix::uniform("aa")
        };
        set.add_mix(&mix).unwrap();
        let mut src = SandboxSource::new(Mem(tags.clone()), set.clone(), &mix.id(), scnr.clone(), matg.clone()).unwrap();
        let out = src.read(&matg).unwrap().unwrap();
        assert_eq!(out.format(), format);
        let Body::Tree(t) = &out.body else { panic!("tree") };
        let info = &t.nodes[child(t, 0, 0x130).unwrap()];
        assert_eq!([0x94, 0x98, 0x9c].map(|at| f32_at(info, at)), expected);
    }
}

// ---- material indices resolved by name ---------------------------------------

/// A converted `proj` and `foot` hold material names and an index made against
/// the table their conversion read; a build gives them the index of the name
/// in the globals it writes, whatever the gameplay axis
/// (docs/games/h1/asset-store.md, "Mixed sandboxes").
mod by_name {
    use h1_convert::materials::{GLOBAL_MATERIAL_SIZE as SIZE, GLOBAL_MATERIALS};

    use super::*;

    fn string(t: &mut T, n: usize, at: usize, s: &str) {
        let f = &mut t.0.nodes[n].fields;
        f.push((at as u32, Value::String(s.to_owned())));
        f.sort_by_key(|f| f.0);
    }

    fn globals(names: &[&str]) -> Tree {
        let mut t = T::new(0x284);
        let m = t.block(0, GLOBAL_MATERIALS, names.len(), SIZE, 0);
        for (i, n) in names.iter().enumerate() {
            string(&mut t, m, i * SIZE, n);
        }
        t.0
    }

    /// A projectile with one response, `stone` written against another table (index 5).
    fn proj(path: &str) -> (LooseTag, usize) {
        let mut t = T::new(0x1ec);
        let m = t.block(0, 0x19c, 2, 0x58, 0);
        string(&mut t, m, 0xc, "hard_terrain_stone");
        t.put(m, 0x10, &5i16.to_le_bytes());
        t.put(m, 0x58 + 0x10, &(-1i16).to_le_bytes());
        (t.loose(k(b"proj", path)), m)
    }

    fn index(tag: &LooseTag, node: usize, at: usize) -> i16 {
        let Body::Tree(t) = &tag.body else { panic!("tree") };
        i16::from_le_bytes(t.nodes[node].bytes[at..at + 2].try_into().unwrap())
    }

    #[test]
    fn a_halo1_response_takes_the_index_of_its_name_in_the_levels_globals() {
        let names = material_names(&globals(&["default_material", "hard_metal_thin", "hard_terrain_stone"])).unwrap();
        assert_eq!(names, ["default_material", "hard_metal_thin", "hard_terrain_stone"]);
        let (mut tag, m) = proj(r"halo1\weapons\pistol\bullet");
        assert_eq!(resolve_material_names(&mut tag, &names), Ok(1));
        assert_eq!(index(&tag, m, 0x10), 2);
        assert_eq!(index(&tag, m, 0x58 + 0x10), -1, "a row with no name keeps its index");
        assert_eq!(resolve_material_names(&mut tag, &names), Ok(0), "settled");
    }

    #[test]
    fn a_name_the_table_lacks_is_an_error_and_retail_halo2_tags_are_left_alone() {
        let names = vec!["default_material".to_owned()];
        let (mut tag, _) = proj(r"halo1\weapons\pistol\bullet");
        let e = resolve_material_names(&mut tag, &names).unwrap_err();
        assert!(e.contains("hard_terrain_stone"), "{e}");
        let (mut retail, m) = proj(r"weapons\pistol\bullet");
        assert_eq!(resolve_material_names(&mut retail, &names), Ok(0));
        assert_eq!(index(&retail, m, 0x10), 5);
    }

    #[test]
    fn a_halo3_tag_takes_the_last_element_of_a_name_and_any_other_the_first() {
        let names: Vec<String> = ["default_material", "hard_terrain_stone", "hard_terrain_stone"].map(String::from).into();
        let (mut h3, m3) = proj(r"halo3\objects\bullet");
        resolve_material_names(&mut h3, &names).unwrap();
        assert_eq!(index(&h3, m3, 0x10), 2);
        let (mut h1, m1) = proj(r"halo1\objects\bullet");
        resolve_material_names(&mut h1, &names).unwrap();
        assert_eq!(index(&h1, m1, 0x10), 1);
    }

    #[test]
    fn a_foots_sounds_and_effects_are_resolved_by_name() {
        let names: Vec<String> = ["default_material", "hard_metal_thin", "hard_terrain_stone"].map(String::from).into();
        let mut t = T::new(8);
        let kinds = t.block(0, 0, 1, 0x18, 0);
        let sound = t.block(kinds, 8, 1, 0x18, 0);
        let effect = t.block(kinds, 0x10, 1, 0x18, 0);
        string(&mut t, sound, 0x10, "hard_metal_thin");
        string(&mut t, effect, 0x10, "hard_terrain_stone");
        t.put(sound, 0x14, &9i16.to_le_bytes());
        t.put(effect, 0x14, &9i16.to_le_bytes());
        let mut tag = t.loose(k(b"foot", r"halo1\weapons\pistol\bullet impact"));
        assert_eq!(resolve_material_names(&mut tag, &names), Ok(2));
        assert_eq!(index(&tag, sound, 0x14), 1);
        assert_eq!(index(&tag, effect, 0x14), 2);
    }
}
