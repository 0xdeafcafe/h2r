//! The globals sheets on invented bytes (docs/games/h1/assets/global-sounds.md).

use std::collections::HashMap;

use super::*;

/// Invented block storage: each block's elements at an address of its own.
#[derive(Default)]
struct Mem {
    at: HashMap<u32, Vec<u8>>,
    next: u32,
}

impl Mem {
    /// Writes a block field at `at` of `parent` over `elements`.
    fn block(&mut self, parent: &mut [u8], at: usize, elements: Vec<Vec<u8>>) {
        let address = 0x8040_0000 + self.next;
        self.next += 0x1_0000;
        parent[at..at + 4].copy_from_slice(&(elements.len() as u32).to_le_bytes());
        parent[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
        self.at.insert(address, elements.concat());
    }

    fn read(&self) -> impl FnMut(h1_map::Block, usize) -> Result<Vec<u8>> + '_ {
        |b, size| {
            if b.count == 0 {
                return Ok(Vec::new());
            }
            let bytes = self.at.get(&b.address).expect("an invented block");
            assert_eq!(bytes.len(), b.count as usize * size, "element size");
            Ok(bytes.clone())
        }
    }
}

/// A 16-byte Halo 1 reference to datum `id` (`u32::MAX`: null).
fn h1ref(e: &mut [u8], at: usize, group: &[u8; 4], id: u32) {
    e[at..at + 4].copy_from_slice(&u32::from_be_bytes(*group).to_le_bytes());
    e[at + 12..at + 16].copy_from_slice(&id.to_le_bytes());
}

fn id(n: u32) -> Option<h1_map::TagId> {
    Some(h1_map::TagId(0xe000_0000 + n))
}

#[test]
fn halo1_globals_read_their_sounds_grenades_and_falling_damage() {
    let mut mem = Mem::default();
    let mut root = vec![0u8; 0x1ac];
    let sound = |n: u32| {
        let mut e = vec![0u8; 0x10];
        h1ref(&mut e, 0, b"snd!", 0xe000_0000 + n);
        e
    };
    mem.block(&mut root, s::H1_SOUNDS, vec![sound(1), sound(2)]);
    let mut frag = vec![0u8; H1_GRENADE_SIZE];
    frag[0..2].copy_from_slice(&4i16.to_le_bytes());
    h1ref(&mut frag, s::H1_GRENADE_THROWING_EFFECT, b"effe", 0xe000_0010);
    h1ref(&mut frag, 0x14, b"grhi", 0xe000_0011);
    h1ref(&mut frag, H1_GRENADE_EQUIPMENT, b"eqip", 0xe000_0012);
    h1ref(&mut frag, H1_GRENADE_PROJECTILE, b"proj", 0xe000_0013);
    let mut plasma = vec![0u8; H1_GRENADE_SIZE];
    plasma[0..2].copy_from_slice(&2i16.to_le_bytes());
    h1ref(&mut plasma, s::H1_GRENADE_THROWING_EFFECT, b"effe", u32::MAX);
    h1ref(&mut plasma, H1_GRENADE_EQUIPMENT, b"eqip", 0xe000_0022);
    h1ref(&mut plasma, H1_GRENADE_PROJECTILE, b"proj", 0xe000_0023);
    mem.block(&mut root, H1_GRENADES, vec![frag, plasma]);
    let mut mp = vec![0u8; s::H1_MULTIPLAYER_SIZE];
    mem.block(&mut mp, s::H1_MULTIPLAYER_SOUNDS, (0..43).map(|n| sound(0x100 + n)).collect());
    mem.block(&mut root, s::H1_MULTIPLAYER, vec![mp]);
    let mut f = vec![0u8; s::H1_FALLING_SIZE];
    f[s::H1_HARMFUL_FALL..s::H1_HARMFUL_FALL + 4].copy_from_slice(&3.0f32.to_le_bytes());
    f[s::H1_HARMFUL_FALL + 4..s::H1_HARMFUL_FALL + 8].copy_from_slice(&6.0f32.to_le_bytes());
    f[s::H1_MAXIMUM_FALL..s::H1_MAXIMUM_FALL + 4].copy_from_slice(&16.5f32.to_le_bytes());
    for (i, at) in s::H1_FALLING_DAMAGE.into_iter().enumerate() {
        h1ref(&mut f, at, b"jpt!", if i == 5 { u32::MAX } else { 0xe000_0030 + i as u32 });
    }
    mem.block(&mut root, s::H1_FALLING, vec![f]);

    let g = read_globals(&root, &mut mem.read()).unwrap();
    assert_eq!(g.sounds, vec![id(1), id(2)]);
    assert_eq!(
        g.grenades,
        vec![
            Grenade { maximum: 4, throwing_effect: id(0x10), equipment: id(0x12), projectile: id(0x13) },
            Grenade { maximum: 2, throwing_effect: None, equipment: id(0x22), projectile: id(0x23) },
        ]
    );
    assert_eq!(g.multiplayer.len(), s::mp::COUNT);
    assert_eq!(g.multiplayer[s::mp::DOUBLE_KILL], id(0x100 + s::mp::DOUBLE_KILL as u32));
    let f = g.falling.unwrap();
    assert_eq!((f.harmful, f.maximum), ([3.0, 6.0], 16.5));
    assert_eq!(f.damage, [id(0x30), id(0x31), id(0x32), id(0x33), id(0x34), None]);
}

#[test]
fn a_unit_huds_warning_sounds_keep_their_conditions_and_scale() {
    let mut mem = Mem::default();
    let mut root = vec![0u8; 0x400];
    let cue = |n: u32, group: &[u8; 4], latched: u32| {
        let mut e = vec![0u8; s::H1_WARNING_SOUND_SIZE];
        h1ref(&mut e, 0, group, 0xe000_0000 + n);
        e[s::H1_WARNING_LATCHED..s::H1_WARNING_LATCHED + 4].copy_from_slice(&latched.to_le_bytes());
        e[s::H1_WARNING_SCALE..s::H1_WARNING_SCALE + 4].copy_from_slice(&0.5f32.to_le_bytes());
        e
    };
    mem.block(
        &mut root,
        s::H1_WARNING_SOUNDS,
        vec![cue(1, b"snd!", 2), cue(2, b"lsnd", 1), cue(3, b"lsnd", 0x10)],
    );
    let cues = read_cues(&root, &mut mem.read()).unwrap();
    assert_eq!(
        cues,
        vec![
            Cue { sound: id(1), latched: 2, scale: 0.5 },
            Cue { sound: id(2), latched: 1, scale: 0.5 },
            Cue { sound: id(3), latched: 0x10, scale: 0.5 },
        ]
    );
}

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

fn tree(t: &LooseTag) -> &LooseTree {
    match &t.body {
        Body::Tree(t) => t,
        Body::Alias { .. } => panic!("a sheet is a tree"),
    }
}

/// The node of the block field at `at` of node `n`.
fn child(t: &LooseTree, n: usize, at: u32) -> &Node {
    let c = t.nodes[n]
        .fields
        .iter()
        .find_map(|(o, v)| match v {
            Value::Block(c) if *o == at => Some(*c as usize),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no block at {at:#x}"));
    &t.nodes[c]
}

/// The key of the 8-byte reference at `at` of `node`, checking its group
/// word; `None` for a null one (all `0xff`).
fn ref_at(node: &Node, at: usize) -> Option<TagKey> {
    let field = node.fields.iter().find_map(|(o, v)| match v {
        Value::Ref(k) if *o as usize == at + 4 => Some(k.clone()),
        _ => None,
    });
    match &field {
        Some(k) => assert_eq!(node.bytes[at..at + 4], k.group.as_u32().to_le_bytes()),
        None => assert_eq!(node.bytes[at..at + 8], [0xff; 8]),
    }
    field
}

fn f32_at(node: &Node, at: usize) -> f32 {
    f32::from_le_bytes(node.bytes[at..at + 4].try_into().unwrap())
}

#[test]
fn the_globals_sheet_puts_halo1s_fields_where_halo2_reads_them() {
    let water = k(b"snd!", r"halo1\sound\sfx\impulse\coolant\enter_water");
    let proj = k(b"proj", r"halo1\weapons\frag grenade\frag grenade");
    let eqip = k(b"eqip", r"halo1\weapons\frag grenade\frag grenade");
    let throw = k(b"effe", r"halo1\weapons\frag grenade\effects\throw");
    let falling = k(b"jpt!", r"halo1\globals\falling");
    let double = k(b"snd!", r"halo1\sound\dialog\multiplayer1\double_kill");
    let mut multiplayer = vec![None; s::mp::COUNT];
    multiplayer[s::mp::DOUBLE_KILL] = Some(double.clone());
    let g = Globals {
        sounds: vec![Some(water.clone()), None],
        grenades: vec![Grenade {
            maximum: 4,
            throwing_effect: Some(throw.clone()),
            equipment: Some(eqip.clone()),
            projectile: Some(proj.clone()),
        }],
        multiplayer,
        falling: Some(Falling {
            harmful: [3.0, 6.0],
            maximum: 16.5,
            damage: [Some(falling.clone()), None, None, None, None, None],
        }),
    };
    let sheet = matg_sheet(k(b"matg", r"halo1\globals\globals"), &g);
    let t = tree(&sheet);
    assert_eq!(t.nodes[0].bytes.len(), s::MATG_SIZE);
    let sounds = child(t, 0, s::SOUNDS as u32);
    assert_eq!((sounds.count, sounds.size), (2, 8));
    assert_eq!(ref_at(sounds, 0), Some(water));
    assert_eq!(ref_at(sounds, 8), None);
    let grenades = child(t, 0, GRENADES as u32);
    assert_eq!((grenades.count, grenades.size), (1, GRENADE_SIZE as u32));
    assert_eq!(i16::from_le_bytes([grenades.bytes[0], grenades.bytes[1]]), 4);
    assert_eq!(ref_at(grenades, s::GRENADE_THROWING_EFFECT), Some(throw));
    assert_eq!(ref_at(grenades, GRENADE_EQUIPMENT), Some(eqip));
    assert_eq!(ref_at(grenades, GRENADE_PROJECTILE), Some(proj));
    let mp = child(t, 0, s::MULTIPLAYER as u32);
    assert_eq!(mp.count, 1);
    let mp_sounds = child(t, t.nodes.iter().position(|n| std::ptr::eq(n, mp)).unwrap(), s::MULTIPLAYER_SOUNDS as u32);
    assert_eq!(mp_sounds.count as usize, s::mp::COUNT);
    assert_eq!(ref_at(mp_sounds, s::mp::DOUBLE_KILL * 8), Some(double));
    assert_eq!(ref_at(mp_sounds, s::mp::GAME_OVER * 8), None);
    let f = child(t, 0, s::FALLING as u32);
    assert_eq!(f32_at(f, s::HARMFUL_FALL), 3.0);
    assert_eq!(f32_at(f, s::HARMFUL_FALL + 4), 6.0);
    assert_eq!(f32_at(f, s::MAXIMUM_FALL), 16.5);
    assert_eq!(ref_at(f, s::FALLING_DAMAGE[0]), Some(falling));
    assert_eq!(ref_at(f, s::FALLING_DAMAGE[5]), None);
    // Fields sorted, as a loose tree keeps them.
    for n in &t.nodes {
        assert!(n.fields.windows(2).all(|w| w[0].0 < w[1].0));
    }
}

#[test]
fn a_unit_huds_sheet_gives_both_players_each_halo1_warning_sound() {
    let low = k(b"lsnd", r"halo1\sound\sfx\ui\shield_low");
    let heart = k(b"lsnd", r"halo1\sound\sfx\ui\health_low_heart");
    let sheet = hudg_sheet(
        k(b"hudg", r"halo1\ui\hud\cyborg_mp"),
        &[
            Cue { sound: Some(low.clone()), latched: 4, scale: 0.0 },
            Cue { sound: Some(heart.clone()), latched: 0x10, scale: 0.25 },
            Cue { sound: None, latched: 8, scale: 0.0 },
        ],
    );
    let t = tree(&sheet);
    assert_eq!(t.nodes[0].bytes.len(), s::HUDG_SIZE);
    let cues = child(t, 0, s::SOUND_CUES as u32);
    assert_eq!((cues.count, cues.size), (3, s::SOUND_CUE_SIZE as u32));
    for (i, (sound, latched, scale)) in
        [(Some(low), 4u32, 0.0f32), (Some(heart), 0x10, 0.25), (None, 8, 0.0)].into_iter().enumerate()
    {
        let e = i * s::SOUND_CUE_SIZE;
        assert_eq!(ref_at(cues, e + s::CUE_SPARTAN), sound);
        assert_eq!(ref_at(cues, e + s::CUE_ELITE), sound);
        assert_eq!(u32::from_le_bytes(cues.bytes[e + s::CUE_LATCHED..e + s::CUE_LATCHED + 4].try_into().unwrap()), latched);
        assert_eq!(f32_at(cues, e + s::CUE_SCALE), scale);
    }
}
