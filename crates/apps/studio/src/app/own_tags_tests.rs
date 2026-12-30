//! A tag of its own for one use, over an invented level in the layout of a
//! retail map: two rifles and a pistol drawn by one model, and two structures
//! with walls of one shader, the first with a floor of another. No game data.
use ::map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
use ::map::{CacheType, FourCC};
use ::tags::defs::{self, Defs, Val, default_record};
use serde_json::{Value as Json, json};

use super::super::Action;
use super::super::level_file::tests::{Temp, said};
use super::*;

const RIFLE: &str = r"objects\test\rifle";
const PISTOL: &str = r"objects\test\pistol";
const GUN: &str = r"objects\test\gun";
const WALL: &str = r"shaders\test\wall";
const FLOOR: &str = r"shaders\test\floor";
const WEAPONS: BlockKind = BlockKind::Weapons;
/// `weap`'s model.
const MODEL: &str = "item.obje.model";

fn cc(group: &[u8; 4]) -> FourCC {
    FourCC(*group)
}

/// Tag `name` of the tests' default, its fields set by `set`.
fn built(group: &[u8; 4], set: impl FnOnce(&mut defs::Record)) -> TagPayload {
    let def = Defs::builtin().group(cc(group)).unwrap();
    let mut record = default_record(def);
    set(&mut record);
    TagPayload::Built(defs::to_built(def, &record, &mut |_| None).unwrap())
}

pub(crate) fn level() -> Vec<u8> {
    let mut set = TagSet::new(CacheType::Multiplayer, "example", r"levels\test\example\example");
    // The first string of a map is the empty one.
    set.strings.push(Some(String::new()));
    for group in [b"matg", b"scnr", b"hlmt", b"shad", b"sbsp"] {
        set.add_group(cc(group), None, None);
    }
    set.add_group(cc(b"weap"), Some(cc(b"item")), Some(cc(b"obje")));
    let mut add = |group: &[u8; 4], name: &str, payload| set.add_tag(cc(group), name, payload).unwrap();
    let globals = add(b"matg", r"globals\globals", TagPayload::Built(Block::zeroed(0x40)));
    let scenario = add(b"scnr", r"levels\test\example\example", TagPayload::Empty);
    let gun = add(b"hlmt", GUN, built(b"hlmt", |r| r.set("disappear_distance", Val::Float(40.0)).unwrap()));
    let [rifle, pistol] = [RIFLE, PISTOL].map(|name| {
        add(b"weap", name, built(b"weap", |r| r.set(MODEL, Val::tag(cc(b"hlmt"), gun)).unwrap()))
    });
    let [wall, floor] = [WALL, FLOOR].map(|name| add(b"shad", name, built(b"shad", |_| ())));
    let structures = [("example", vec![wall, wall, floor]), ("annex", vec![wall])].map(|(name, shaders)| {
        let mut materials = Block::zeroed(shaders.len() * 0x20);
        for (i, id) in shaders.iter().enumerate() {
            let at = i as u32 * 0x20;
            materials.tag_ref(at, TagId::NULL).tag_ref(at + 8, *id);
        }
        let mut root = Block::zeroed(0x23c);
        root.block(0xa4, shaders.len() as u32, materials);
        add(b"sbsp", &format!(r"levels\test\example\{name}"), TagPayload::Built(root))
    });
    let mut descriptors = Block::zeroed(structures.len() * 0x44);
    for (i, bsp) in structures.into_iter().enumerate() {
        let section = set.add_bsp(bsp, None);
        let row = i as u32 * 0x44;
        for (at, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
            descriptors.fixup(row + at, FixupKind::Bsp { section, field });
        }
        descriptors.tag_ref(row + 0x10, bsp).tag_ref(row + 0x18, TagId::NULL);
    }

    let mut root = Block::zeroed(0x3e0);
    root.block(0x210, 2, descriptors);
    let def = layout::block(WEAPONS);
    let palette = def.palette.as_ref().unwrap();
    let mut listed = Block::zeroed(2 * palette.stride as usize);
    listed.tag_ref(0, rifle).tag_ref(palette.stride, pistol);
    root.block(palette.offset, 2, listed);
    let mut placed = Block::zeroed(3 * def.stride as usize);
    placed.put_u16(2 * def.stride as usize, 1);
    root.block(def.offset, 3, placed);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(root);
    (set.globals, set.scenario) = (globals, scenario);
    set.build().unwrap().0
}

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &level());
    let app = again(&t);
    (t, app)
}

fn again(t: &Temp) -> App {
    let mut app = t.open();
    app.dispatch(Action::SetAllowGrowth(true));
    app.sync_tags();
    app
}

fn tag(app: &App, name: &str) -> TagId {
    tag_api::lookup(&app.tags, &json!(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn hlmt(path: &str) -> String {
    format!("hlmt:{path}")
}

fn own(path: &str) -> String {
    format!(r"halo2\user\mine-00000001\{path}__example")
}

fn row(index: usize) -> Use {
    Use::Placed { block: WEAPONS, index }
}

/// The full tag path of each weapon placed on the level.
fn weapons(level: &Scenario) -> Vec<String> {
    (0..level.block(WEAPONS).len())
        .map(|i| {
            let id = level.object_tag(WEAPONS, i).unwrap().id;
            level.tags[&id].name.clone().unwrap()
        })
        .collect()
}

fn placed(app: &App) -> Vec<String> {
    weapons(app.session.scenario().unwrap())
}

fn structures(app: &App) -> Vec<TagId> {
    app.session.scenario().unwrap().structure_bsps().unwrap()
}

/// The shader each material of structure `n` of the open level has.
fn faces(app: &App, n: usize) -> Vec<String> {
    let bsp = structures(app)[n];
    let shader = |i: usize| named(&app.tags, bsp, &format!("materials[{i}].shader"));
    (0..).map_while(shader).map(|id| app.tags.tag(id).unwrap().name.clone()).collect()
}

fn walls(app: &App, n: usize) -> Use {
    Use::Structure { tag: structures(app)[n], list: "materials".into(), names: tag(app, &format!("shad:{WALL}")) }
}

fn distance(app: &App, model: &str) -> Json {
    tag_api::read_tag(&app.tags, tag(app, model)).unwrap()["fields"]["disappear_distance"].clone()
}

fn set_distance(app: &mut App, model: &str, to: f32) {
    let edit = tag_api::set_field(&app.tags, tag(app, model), "disappear_distance", &json!(to)).unwrap();
    app.dispatch(Action::Tag(edit));
}

/// The first rifle with a model of its own.
pub(crate) fn one_rifle(app: &mut App) -> TagId {
    let gun = tag(app, &hlmt(GUN));
    let made = app.make_own(gun, Some(&[row(0)])).unwrap();
    assert_eq!(made.copies.len(), 2, "the model, and the rifle that names it");
    made.tag
}

#[test]
fn a_look_says_who_has_a_tag_and_what_a_copy_takes() {
    let (_t, mut app) = open("own-look");
    let gun = tag(&app, &hlmt(GUN));
    let look = app.own_look(gun, None).unwrap();
    assert_eq!(*look.uses, [row(0), row(1), row(2)]);
    assert_eq!(look.count(), "3 things on this map use it");
    assert!(look.plan.as_ref().unwrap_err().contains("pick which"), "{:?}", look.plan);

    app.pick_use(gun, vec![row(2)]);
    let look = app.own_look(gun, None).unwrap();
    let plan = look.plan.clone().unwrap();
    assert_eq!(plan.others, [row(0), row(1)]);
    let copies: Vec<&str> = plan.copies.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(copies, [PISTOL, GUN].map(|path| format!("{path}__example")), "from the use down to the tag");
    let room = look.room.unwrap();
    assert_eq!(room.needs, plan.copies.iter().map(|c| c.bytes).sum::<u32>());
    assert!(room.left > 0 && room.xbox_left.is_some_and(|x| x <= room.left));

    // What is selected on the level is meant when nothing is picked.
    app.pick_use(gun, Vec::new());
    app.session.select(Some((WEAPONS, 1)));
    assert_eq!(app.own_look(gun, None).unwrap().here, [row(1)]);
    // The one use there is needs no picking.
    let pistol = tag(&app, &format!("weap:{PISTOL}"));
    let look = app.own_look(pistol, None).unwrap();
    assert_eq!((look.here.as_slice(), look.uses.len()), (&[row(2)][..], 1));
    assert!(app.own_look(pistol, Some(&[row(0)])).unwrap().plan.as_ref().unwrap_err().contains("does not use"));
}

#[test]
fn only_here_gives_one_placement_the_chain_and_leaves_the_others() {
    let (_t, mut app) = open("own-make");
    let model = one_rifle(&mut app);
    assert_eq!(placed(&app), [own(RIFLE), RIFLE.into(), PISTOL.into()]);
    let copy = tag(&app, &format!("weap:{}", own(RIFLE)));
    assert_eq!(named(&app.tags, copy, MODEL), Some(model));
    assert_eq!(app.tags.tag(model).unwrap().name, own(GUN));
    set_distance(&mut app, &hlmt(&own(GUN)), 12.0);
    assert_eq!((distance(&app, &hlmt(&own(GUN))), distance(&app, &hlmt(GUN))), (json!(12.0), json!(40.0)));

    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(placed(&app), [RIFLE, RIFLE, PISTOL], "the copies and the placement are one step");
    assert!(app.tags.copies().is_empty());
    app.dispatch(Action::Redo);
    assert_eq!(placed(&app)[0], own(RIFLE));
    assert_eq!(app.tags.copies().len(), 2);
}

#[test]
fn a_use_that_has_its_own_already_takes_no_other() {
    let (_t, mut app) = open("own-again");
    let model = one_rifle(&mut app);
    let again = app.make_own(model, None).unwrap();
    assert_eq!((again.tag, again.copies.len()), (model, 0));
    // A second rifle is named after the shared one, with a number.
    let gun = tag(&app, &hlmt(GUN));
    let made = app.make_own(gun, Some(&[row(1)])).unwrap();
    assert_eq!(app.tags.tag(made.tag).unwrap().name, format!("{}_2", own(GUN)));
    assert_eq!(shared_of(&app.tags, made.tag), Some(gun));
    // The copied rifle keeps its own name for a second tag under it.
    assert_eq!(app.tags.copies().len(), 4);
}

#[test]
fn what_nothing_else_has_is_not_copied() {
    let (_t, mut app) = open("own-alone");
    let pistol = tag(&app, &format!("weap:{PISTOL}"));
    app.set_reach(Reach::Everywhere).unwrap();
    let made = app.make_own(pistol, None).unwrap();
    assert_eq!((made.tag, made.copies.len()), (pistol, 0));
    assert_eq!(app.reach_in_force(TagsOf::Open, &format!("weap:{PISTOL}")), Reach::Level, "its edits are this map's");
}

#[test]
fn the_walls_of_one_structure_take_a_shader_of_their_own() {
    let (t, mut app) = open("own-wall");
    let wall = tag(&app, &format!("shad:{WALL}"));
    let look = app.own_look(wall, None).unwrap();
    let mut both = vec![walls(&app, 0), walls(&app, 1)];
    both.sort();
    assert_eq!(*look.uses, both);
    assert!(look.says.iter().all(|s| s.contains("wall")), "{:?}", look.says);
    let here = walls(&app, 0);
    let made = app.make_own(wall, Some(&[here])).unwrap();
    assert_eq!(made.copies, [made.tag]);
    assert_eq!(faces(&app, 0), [own(WALL), own(WALL), FLOOR.into()]);
    assert_eq!(faces(&app, 1), [WALL]);

    app.dispatch(Action::Save);
    assert!(!app.is_dirty(), "{:?}", app.save_receipt());
    let list = app.patches_read("mine").unwrap();
    let lines: Vec<&str> = list.iter().filter(|p| p.tag.starts_with("sbsp:")).flat_map(|p| &p.set).map(|l| l.path.as_str()).collect();
    assert_eq!(lines, ["materials[0].shader", "materials[1].shader"]);
    let mut app = again(&t);
    assert_eq!(faces(&app, 0), [own(WALL), own(WALL), FLOOR.into()]);
    let copy = tag(&app, &format!("shad:{}", own(WALL)));
    app.share_again(copy).unwrap();
    assert_eq!(faces(&app, 0), [WALL, WALL, FLOOR]);
    app.dispatch(Action::Save);
    assert!(app.patches_read("mine").unwrap().is_empty());
}

#[test]
fn a_structures_own_numbers_go_to_no_package() {
    let (_t, mut app) = open("own-wall-numbers");
    let wall = tag(&app, &format!("shad:{WALL}"));
    let here = walls(&app, 0);
    app.make_own(wall, Some(&[here])).unwrap();
    let edit = tag_api::set_field(&app.tags, structures(&app)[0], "vehicle_lower_z", &json!(-3.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    app.dispatch(Action::Save);
    let receipt = app.save_receipt().unwrap();
    assert!(receipt.needs_export.iter().any(|w| w.contains("vehicle_lower_z")), "{receipt:?}");
    let list = app.patches_read("mine").unwrap();
    assert_eq!(list.iter().filter(|p| p.tag.starts_with("sbsp:")).flat_map(|p| &p.set).count(), 2, "the walls' shader does");
}

#[test]
fn back_to_shared_drops_the_copies_in_one_step() {
    let (_t, mut app) = open("own-back");
    let model = one_rifle(&mut app);
    let back = app.back_look(model).unwrap();
    assert_eq!(back.drops.len(), 2, "the rifle was copied only to name it");
    set_distance(&mut app, &hlmt(&own(GUN)), 12.0);
    let back = app.share_again(model).unwrap();
    assert_eq!(app.tags.tag(back.to).unwrap().name, GUN);
    assert_eq!(placed(&app), [RIFLE, RIFLE, PISTOL]);
    assert!(app.tags.copies().is_empty());

    app.dispatch(Action::Undo);
    assert_eq!(placed(&app)[0], own(RIFLE));
    assert_eq!(distance(&app, &hlmt(&own(GUN))), json!(12.0), "with what was changed in it");
    app.dispatch(Action::Redo);
    assert!(app.tags.copies().is_empty());

    let gun = tag(&app, &hlmt(GUN));
    assert!(app.share_again(gun).unwrap_err().contains("shared already"));
}

#[test]
fn a_rifle_that_was_changed_too_stays_the_maps_own() {
    let (_t, mut app) = open("own-back-part");
    let model = one_rifle(&mut app);
    let copy = tag(&app, &format!("weap:{}", own(RIFLE)));
    let edit = tag_api::set_field(&app.tags, copy, "ready_time", &json!(3.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    let back = app.share_again(model).unwrap();
    assert_eq!(back.drops, [model]);
    assert_eq!(placed(&app)[0], own(RIFLE));
    assert_eq!(named(&app.tags, copy, MODEL), Some(back.to));
}

#[test]
fn a_copy_with_no_room_is_refused_by_name() {
    let (_t, mut app) = open("own-room");
    let gun = tag(&app, &hlmt(GUN));
    let bytes = app.own_look(gun, Some(&[row(0)])).unwrap().room.unwrap();
    // As many as fit, and then one more says what it lacks.
    let level = app.session.tag_memory().unwrap();
    assert_eq!(i64::from(level.limit) - i64::from(level.source) - i64::from(level.appended) - i64::from(bytes.needs), bytes.left);
    let over = app.own_room(u32::MAX).unwrap();
    assert!(over.left < 0 && over.xbox_left.unwrap() < 0);
}

#[test]
fn a_package_keeps_the_copies_and_drops_them_when_they_are_given_back() {
    let (t, mut app) = open("own-package");
    one_rifle(&mut app);
    set_distance(&mut app, &hlmt(&own(GUN)), 12.0);
    app.dispatch(Action::Save);
    assert!(!app.is_dirty(), "{:?}", app.save_receipt());
    let makes = |app: &App| {
        let list = app.patches_read("mine").unwrap();
        list.iter().filter(|p| p.new.is_some()).map(|p| p.tag.clone()).collect::<Vec<_>>()
    };
    assert_eq!(makes(&app).len(), 2);
    let saved = std::fs::read_to_string(t.level("mine")).unwrap();
    let level = ::content::level_doc::LevelDoc::parse(&saved).unwrap();
    let rifle = format!("weap:{}", own(RIFLE));
    assert!(level.blocks.iter().any(|block| block.palette.contains(&rifle)));

    let mut app = again(&t);
    assert_eq!(placed(&app)[0], own(RIFLE));
    assert_eq!(distance(&app, &hlmt(&own(GUN))), json!(12.0));
    assert!(!app.is_dirty());
    let model = tag(&app, &hlmt(&own(GUN)));
    let copy = tag(&app, &rifle);
    assert_eq!(app.session.scenario().unwrap().object_tag(WEAPONS, 0).unwrap().id, copy);
    assert_eq!(named(&app.tags, copy, MODEL), Some(model));
    app.share_again(model).unwrap();
    app.dispatch(Action::Save);
    assert!(makes(&app).is_empty(), "{:?}", makes(&app));
    // Undone after the save, the next one makes them again as they were.
    app.dispatch(Action::Undo);
    assert_eq!(placed(&app)[0], own(RIFLE));
    app.dispatch(Action::Save);
    assert_eq!(makes(&app).len(), 2);
    let app = again(&t);
    assert_eq!((placed(&app)[0].clone(), distance(&app, &hlmt(&own(GUN)))), (own(RIFLE), json!(12.0)));
}

#[test]
fn a_copy_a_package_is_given_is_a_tag_of_the_open_level_at_once() {
    let (t, mut app) = open("own-package-new");
    set_distance(&mut app, &hlmt(GUN), 7.0);
    let steps = app.tags.undo_steps();
    let name = hlmt(r"objects\mine\crate");
    let maps = content::package::Maps::Names(vec!["example".into()]);
    let copy = ::workspace::patches::Patch::new_from("p-0009", &hlmt(GUN), r"objects\mine\crate", maps).unwrap();
    app.patches_edit("mine", |list| {
        list.push(copy);
        Ok(())
    })
    .unwrap();
    assert!(tag_api::lookup(&app.tags, &json!(name)).is_err());
    app.open_new_copy("mine", "p-0009").unwrap();
    let made = tag(&app, &name);
    assert_eq!(app.tags.copied(made).map(|c| (c.like, c.filed)), Some((tag(&app, &hlmt(GUN)), true)));
    assert_eq!(app.tags.undo_steps(), steps, "it is the package's: nothing to undo, and the edit before stays");
    assert_eq!(distance(&app, &hlmt(GUN)), json!(7.0));
    // Asked again it is the same one, and it is edited and saved like any.
    app.open_new_copy("mine", "p-0009").unwrap();
    assert_eq!(tag(&app, &name), made);
    set_distance(&mut app, &name, 12.0);
    app.dispatch(Action::Save);
    assert!(!app.is_dirty(), "{:?}", app.save_receipt());
    let app = again(&t);
    assert_eq!(distance(&app, &name), json!(12.0));
}

#[test]
fn an_undo_after_a_save_leaves_no_copy_in_the_package() {
    let (_t, mut app) = open("own-package-undo");
    one_rifle(&mut app);
    app.dispatch(Action::Save);
    app.dispatch(Action::Undo);
    assert_eq!(placed(&app)[0], RIFLE);
    assert_eq!(app.unused_own().len(), 2);
    app.dispatch(Action::Save);
    assert!(app.patches_read("mine").unwrap().is_empty());
    app.dispatch(Action::Redo);
    app.dispatch(Action::Save);
    assert_eq!(app.patches_read("mine").unwrap().iter().filter(|p| p.new.is_some()).count(), 2);
}

#[test]
fn a_map_saved_as_a_file_has_the_copies_built_in() {
    let (t, mut app) = open("own-file");
    one_rifle(&mut app);
    let wall = tag(&app, &format!("shad:{WALL}"));
    let here = walls(&app, 1);
    app.make_own(wall, Some(&[here])).unwrap();
    set_distance(&mut app, &hlmt(&own(GUN)), 12.0);
    let file = t.data().join("mine.map");
    app.dispatch(Action::SaveMapAs(file.clone()));
    app.wait_saves();
    assert!(file.is_file(), "{}", said(&app));
    let mut map = ::map::Map::open(&file).unwrap();
    let there = Scenario::read(&mut map).unwrap();
    assert_eq!(weapons(&there), [own(RIFLE), RIFLE.into(), PISTOL.into()]);
    assert!(!app.session.is_dirty(), "the file has all of it");
    set_distance(&mut app, &hlmt(&own(GUN)), 9.0);
    assert!(app.session.is_dirty(), "and lacks what was done to a copy since");

    // Opened again they are tags like any other, and their names say whose.
    let mut doc = TagDoc::new(::tags::registry::Registry::builtin());
    doc.load(&mut ::map::Map::open(&file).unwrap()).unwrap();
    let shader = named(&doc, there.structure_bsps().unwrap()[1], "materials[0].shader").unwrap();
    assert_eq!(doc.tag(shader).unwrap().name, own(WALL));
    assert_eq!(shared_of(&doc, shader).and_then(|t| doc.tag(t)).map(|t| t.name.as_str()), Some(WALL));
}

#[test]
fn a_play_copy_has_the_copies() {
    let (t, mut app) = open("own-play");
    one_rifle(&mut app);
    let copy = t.data().join("example.map");
    let scenario = app.session.scenario().unwrap();
    scenario_edit::save::PreviewSnapshot::new(scenario).write_like(app.session.source().unwrap(), &copy, None).unwrap();
    let said = app.brought_into(&copy, "example").unwrap();
    assert_eq!(said.as_deref(), Some("2 tags the map does not hold are in the play copy"));
    let mut map = ::map::Map::open(&copy).unwrap();
    assert_eq!(weapons(&Scenario::read(&mut map).unwrap())[0], own(RIFLE));
}

#[test]
fn a_copy_is_named_after_the_map_and_knows_what_it_is_of() {
    assert_eq!(own_path(r"objects\a b", "Lockout.map", 1), r"objects\a b__lockout");
    assert_eq!(own_path("x", "my-map", 3), "x__my_map_3");
    assert_eq!(shared_path(r"a\b__lockout_2").as_deref(), Some(r"a\b"));
    let made = r"halo3\user\mine-00000001\a\b__lockout";
    assert_eq!(shared_path(made).as_deref(), Some(r"halo3\a\b"));
    assert_eq!(own_path(made, "midship", 1), r"halo3\a\b__lockout__midship");
    assert_eq!(shared_path("b"), None);
    assert_eq!(shared_path("__lockout"), None);
    assert_eq!(list_of("collision_materials[4].old_shader"), "materials");
    assert_eq!(list_of("background_sound_palette[3].looping_sound"), "background_sound_palette[3]");
    assert_eq!(words("background_sound_palette[3]"), "background sound palette 3");
}

/// A frame looks for the level's plan twice, where the level is driven and
/// where the window draws. Neither may drop what the other began: a level read
/// anew in each frame never has its plan, and fills the memory.
#[test]
fn the_plan_of_the_structures_is_begun_once_and_comes_in() {
    let (_t, mut app) = open("own-plan");
    assert_eq!(app.scenario_bsps().len(), 2);
    let mut play = crate::play::Play::new();
    let mut frame = |app: &mut App| {
        play.drive_level_view(app, std::time::Instant::now());
        app.refresh_bsp_pictures();
    };
    for _ in 0..500 {
        frame(&mut app);
        if app.bsp_atlas().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.bsp_atlas().expect("the plan came in").parts.len(), 2);
    assert!(!app.areas.rendered.pictures.pending);
    frame(&mut app);
    assert_eq!(app.bsp_cache.started(), 1);
}
