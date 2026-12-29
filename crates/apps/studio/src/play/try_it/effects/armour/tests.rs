use super::*;
use content_kit::stage::{fixture, kit, map::set_block};
use workspace::sandbox_globals::{ref_at, set_ref};

fn node(size: u32, count: u32) -> Node {
    Node { size, count, bytes: vec![0; (size * count) as usize], align: 4, fields: Vec::new() }
}

fn tag(key: TagKey, root: Node) -> LooseTag {
    LooseTag { key, body: Body::Tree(Tree { nodes: vec![root], ..Tree::default() }) }
}

fn tree_mut(tag: &mut LooseTag) -> &mut Tree {
    let Body::Tree(tree) = &mut tag.body else { panic!("Expected a tree") };
    tree
}

// tag-defs-data/defs/mode.txt: the sections, and the model each is of.
const SECTIONS: u32 = 0x24;
const OWNER: u32 = 0x38 + 0x18;

/// Add only the player references the stage's size fixture leaves empty.
/// The body and hands share a shader. Only the body has the visor.
pub(in super::super) fn add_player(src: &mut fixture::Fake) {
    let (globals, _, _, _, player) = fixture::keys();
    let model = TagKey::new(HLMT, "suit");
    let suit = TagKey::new(MODE, "suit");
    let hands = TagKey::new(MODE, "gloves");
    let shell = TagKey::new(SHAD, "shell");
    let visor = TagKey::new(SHAD, "soft_visor");

    let mut row = node(0xbc, 1);
    set_ref(&mut row, 0, Some(&hands));
    set_ref(&mut row, 8, Some(&suit));
    set_ref(&mut row, 0xb0, Some(&player));
    let matg = src.tags.iter_mut().find(|t| t.key == globals).unwrap();
    set_block(tree_mut(matg), 0, PLAYERS, row);
    let biped = src.tags.iter_mut().find(|t| t.key == player).unwrap();
    set_ref(&mut tree_mut(biped).nodes[0], 0x34, Some(&model));
    let mut object = node(0xfc, 1);
    set_ref(&mut object, 0, Some(&suit));
    src.tags.push(tag(model, object));

    for (key, count) in [(suit, 2), (hands, 1)] {
        let mut mode = tag(key, node(0x84, 1));
        let mut slots = node(0x20, count);
        set_ref(&mut slots, 0, None);
        set_ref(&mut slots, 8, Some(&shell));
        if count == 2 {
            set_ref(&mut slots, 0x20, None);
            set_ref(&mut slots, 0x28, Some(&visor));
        }
        set_block(tree_mut(&mut mode), 0, MATERIALS, slots);
        let mut section = node(0x5c, 1);
        section.fields.push((OWNER, Value::Ref(mode.key.clone())));
        set_block(tree_mut(&mut mode), 0, SECTIONS, section);
        src.tags.push(mode);
    }
    for key in [shell, visor] {
        let base = TagKey::new(BITM, shad::Fixed::ColorWhite.path());
        src.tags.push(shader(key, &base, &Image::new(16, 16, [255; 4])).unwrap());
    }
}

#[test]
fn private_slots_leave_shared_models_and_weapon_references_alone() {
    let (mut src, base) = fixture::make();
    super::add_player(&mut src);
    let player = TagKey::new(BIPD, kit::biped());
    let gun = TagKey::new(FourCC(*b"weap"), "test_weapon");
    let vehicle = TagKey::new(FourCC(*b"vehi"), "test_vehicle");
    let mut weapon = tag(gun.clone(), node(0x300, 1));
    let mut fp = node(0x10, 1);
    set_ref(&mut fp, 0, Some(&TagKey::new(MODE, "gloves")));
    set_block(tree_mut(&mut weapon), 0, 0x2a8, fp);
    let mut car = node(0x100, 1);
    set_ref(&mut car, 0x34, Some(&TagKey::new(HLMT, "suit")));
    src.tags.extend([weapon, tag(vehicle, car)]);
    let before = src.tags.clone();
    {
        let mut layer = Layer::new(&mut src);
        install(&mut layer, &base.globals, kit::biped(), &gun).unwrap();
        for old in &before {
            if old.key != player && old.key != base.globals {
                assert_eq!(layer.read(&old.key).unwrap().as_ref(), Some(old), "{}", old.key);
            }
        }
        let mut matg = read(&mut layer, &base.globals).unwrap();
        let row = block(&mut matg, PLAYERS, 0xbc).unwrap().unwrap();
        assert_eq!(ref_at(row, 8), Some(TagKey::new(MODE, "suit")));
        assert_eq!(ref_at(row, 0xb0), Some(player.clone()));
        let mut arms = read(&mut layer, &ref_at(row, 0).unwrap()).unwrap();
        let unit = read(&mut layer, &player).unwrap();
        let model = read(&mut layer, &ref_at(&unit.nodes[0], 0x34).unwrap()).unwrap();
        let mut body = read(&mut layer, &ref_at(&model.nodes[0], 0).unwrap()).unwrap();
        for (copy, key) in [(&mut arms, ref_at(row, 0)), (&mut body, ref_at(&model.nodes[0], 0))] {
            let section = block(copy, SECTIONS, 0x5c).unwrap().unwrap();
            assert_eq!(reference(section, OWNER), key.as_ref(), "the copy's geometry is its own");
        }
        let arm = block(&mut arms, MATERIALS, 0x20).unwrap().unwrap();
        let suit = block(&mut body, MATERIALS, 0x20).unwrap().unwrap();
        let panel = ref_at(suit, 8).unwrap();
        let glass = ref_at(suit, 0x28).unwrap();
        assert_eq!(ref_at(arm, 8).as_ref(), Some(&panel));
        assert_ne!(panel, glass);
        assert!(ref_at(suit, 0).is_none());
        for key in [panel, glass] {
            let tag = layer.read(&key).unwrap().unwrap();
            assert_eq!(tag.format(), TagFormat::Halo2);
            let record = tags::defs::decode(shad::shad_def(), &tag).unwrap();
            use tags::defs::{Target, Val};
            let Some(Val::Ref { target: Target::Key(image), .. }) = record.at("parameters[0].base_map")
                else { panic!("Missing base map") };
            assert_eq!(record.at("postprocess[0].bitmaps[2].bitmap"), Some(&Val::Datum(Target::Key(image.clone()))));
            assert_eq!(image.path, key.path);
            let decoded = skybox::Picture::read(&mut layer, image).unwrap();
            assert!(decoded.rgba.chunks_exact(4).all(|p| p[3] == 255));
        }
    }
    assert_eq!(src.tags, before);
}

#[test]
fn no_player_row_and_a_biped_under_test_keep_the_original_body() {
    let (mut src, base) = fixture::make();
    let player = TagKey::new(BIPD, kit::biped());
    let mut layer = Layer::new(&mut src);
    let keys = layer.keys();
    install(&mut layer, &base.globals, kit::biped(), &base.scenario).unwrap();
    assert_eq!(layer.keys(), keys);
    drop(layer);

    super::add_player(&mut src);
    let player_tag = src.read(&player).unwrap();
    let mut layer = Layer::new(&mut src);
    install(&mut layer, &base.globals, kit::biped(), &player).unwrap();
    assert_eq!(layer.read(&player).unwrap(), player_tag);
    assert!(layer.read(&TagKey::new(MODE, r"ick_range\armour\body")).unwrap().is_none());
}

#[test]
fn the_source_picture_places_a_single_edge_on_the_light_side() {
    let (mut src, _) = fixture::make();
    let mut layer = Layer::new(&mut src);
    let bitmap = TagKey::new(BITM, "paint");
    let mut image = Image::new(16, 8, [16, 16, 16, 255]);
    for y in 0..8 {
        for x in 8..16 {
            image.set(x, y, [200, 200, 200, 255]);
        }
    }
    layer.bitmap(bitmap.clone(), &image).unwrap();
    let source = shader(TagKey::new(SHAD, "paint"), &bitmap, &image).unwrap();
    let tree = source.tree().unwrap();
    let shell = finish::paint(&mut layer, tree, &source.key);
    let x = shell.width / 2;
    assert!(shell.get(x - 1, 64)[2] < 30);
    assert!(shell.get(x, 64)[2] > 100);
    assert!(shell.get(x + 1, 64)[2] < 30);
    let lit = shell.pixels.chunks_exact(4).filter(|p| p[2] > 40).count();
    assert!(lit > 0 && lit * 20 < (shell.width * shell.height) as usize);

    let visor = finish::paint(&mut layer, tree, &TagKey::new(SHAD, "cockpit_visor"));
    let middle = visor.get(0, visor.height / 2);
    assert!(middle[2] > visor.get(0, 0)[2] && middle[2] < 150);
    assert_eq!(middle, visor.get(visor.width - 1, visor.height / 2));
}

#[test]
fn a_different_representation_keeps_its_hands_even_if_the_models_are_shared() {
    let (mut src, base) = fixture::make();
    super::add_player(&mut src);
    let globals = src.tags.iter_mut().find(|t| t.key == base.globals).unwrap();
    let tree = tree_mut(globals);
    let rows = block(tree, PLAYERS, 0xbc).unwrap().unwrap();
    let hands = ref_at(rows, 0).unwrap();
    rows.bytes.resize(2 * 0xbc, 0);
    rows.count = 2;
    set_ref(rows, 0xbc, Some(&hands));
    set_ref(rows, 0xbc + 0xb0, Some(&TagKey::new(BIPD, "other")));
    tree.nodes[0].bytes[0x138..0x13c].copy_from_slice(&2u32.to_le_bytes());
    let mut layer = Layer::new(&mut src);
    install(&mut layer, &base.globals, kit::biped(), &base.scenario).unwrap();
    let mut matg = read(&mut layer, &base.globals).unwrap();
    let rows = block(&mut matg, PLAYERS, 0xbc).unwrap().unwrap();
    assert_ne!(ref_at(rows, 0).as_ref(), Some(&hands));
    assert_eq!(ref_at(rows, 0xbc), Some(hands));
}
