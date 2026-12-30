//! The Tags tool without a window, on the scenario crate's invented cache
//! with its weapon tag given invented fields (no game data), and on the
//! owner's disc (opt-in).
use super::tag_api::{self, read_tag, set_field};
use super::tag_doc::{self, Access};
use super::*;
use map::{FourCC, TagId};
use scenario_edit::fixture::{self, META, META_FILE, put, putf};
use serde_json::json;
use tags::registry::Registry;

/// The fixture's weapon (slot 2, 0x40 bytes) read with a text field and
/// the two weapon types as the definitions name them (`item.txt`).
pub(crate) fn kinds_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x40 align 4\n  0x8 tagref\n  0x30 datum\n  0x34 datum\n",
        ).unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x40
  0x0 f32 speed
  0x4 enum16 multiplayer_weapon_type values=none|ctf_flag|oddball_ball|_|juggernaut_powerup
  0x6 enum16 weapon_type values=undefined|shotgun|needler|plasma_pistol|plasma_rifle|rocket_launcher
  0x8 tagref item groups=itmc
  0x10 char[32] name
  0x30 datum alternate_item
  0x34 datum missing_item
  0x38 u32 colour view=argb8
  0x3c flags32 display_flags bits=visible|lit|animated|shadows|reflections|bloom|detail|fog|glow|decals|sparks|smoke|debris|trails|dust|ripples|rain|snow|mist|clouds|water|leaves|grass|wind|fire|embers|flashes|flares|stars|lights
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// The weapon's bytes: no multiplayer type, the needler's weapon type and
/// the name `all`, NUL padded.
pub(crate) fn kinds_source() -> Vec<u8> {
    let mut b = crate::app::tag_tests::map();
    let w = scenario_edit::fixture::META_FILE + 0x1100;
    b[w + 4..w + 6].copy_from_slice(&0u16.to_le_bytes());
    b[w + 6..w + 8].copy_from_slice(&2u16.to_le_bytes());
    let mut name = b"all".to_vec();
    name.resize(32, 0);
    b[w + 0x10..w + 0x30].copy_from_slice(&name);
    put(&mut b, w + 8, FourCC(*b"itmc").as_u32());
    put(&mut b, w + 12, fixture::id(3).0);
    put(&mut b, w + 0x30, u32::MAX);
    put(&mut b, w + 0x34, 0x1234_5678);
    put(&mut b, w + 0x38, 0xff4b_bbd5);
    put(&mut b, w + 0x3c, 0x1412_046b);
    b
}

/// An invented weapon layout: a float, flags, an enum and a block of
/// (item reference, value) elements; and a scenario layout, so the
/// scenario tag has one.
pub(crate) fn registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
        )
        .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// The weapon as names join things: its label, a marker and a part's name
/// each a string ID, and the kit with one of its own.
pub(crate) fn names_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup itmc 0xc align 4\n  0x8 string\ngroup weap 0x10 align 4\n  0x0 string\n  0x4 string\n  0x8 block 0xc align 4\n    0x0 string\n    0x4 string\n",
        )
        .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group itmc 0xc
  0x0 unknown 0x8
  0x8 string label
group weap 0x10
  0x0 string label
  0x4 string marker
  0x8 block parts 0xc align 4
    0x0 string name
    0x4 string attach_to
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// [`registry`] with the weapon's `mode` left unnamed: the two bytes at
/// `+0x6` fall in its Unnamed fields group.
pub(crate) fn partial_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
        )
        .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 unknown 0x2
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// [`registry`] with titles: the weapon is a `Weapon`, and each part is
/// titled by its `value`.
pub(crate) fn titled_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
        )
        .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10 title=\"Weapon\"
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4 title=value
    0x0 tagref item groups=itmc
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// An app with the invented map open in the Tags tool, over
/// [`titled_registry`].
pub(crate) fn app_titled(t: &Path) -> (App, PathBuf, Vec<u8>) {
    app_with_registry(t, map(), titled_registry())
}

/// [`registry`] with `speed` described, so a search has a description to
/// match.
pub(crate) fn described_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
        )
        .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10
  0x0 f32 speed doc=\"How fast the trigger repeats.\"
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// An app with the invented map open in the Tags tool, over
/// [`described_registry`].
pub(crate) fn app_described(t: &Path) -> (App, PathBuf, Vec<u8>) {
    app_with_registry(t, map(), described_registry())
}

/// An app with the invented map open in the Tags tool, over
/// [`partial_registry`].
pub(crate) fn app_partial(t: &Path) -> (App, PathBuf, Vec<u8>) {
    app_with_registry(t, map(), partial_registry())
}

pub(crate) const WEAP: u32 = META + 0x1100;
pub(crate) const PARTS: u32 = WEAP + 0x10;
pub(crate) fn weap_id() -> TagId {
    fixture::id(2)
}

/// The fixture with its weapon tag 0x40 bytes long: speed 2.5, flag
/// `loud`, mode `auto`, and two parts (the kit with value 7; none with 9).
pub(crate) fn map() -> Vec<u8> {
    weapon(fixture::fixture())
}

/// [`map`] with the metadata ending the file, so a block can grow.
pub(crate) fn map_at_end() -> Vec<u8> {
    weapon(fixture::fixture_at_end())
}

fn weapon(mut b: Vec<u8>) -> Vec<u8> {
    // The weapon's index entry (slot 2): its size.
    let tags = fixture::INDEX + 32 + 4 * 12;
    put(&mut b, tags + 2 * 16 + 12, 0x40);
    let w = META_FILE + 0x1100;
    putf(&mut b, w, 2.5);
    b[w + 4..w + 6].copy_from_slice(&1u16.to_le_bytes());
    b[w + 6..w + 8].copy_from_slice(&2u16.to_le_bytes());
    put(&mut b, w + 8, 2);
    put(&mut b, w + 0xc, PARTS);
    let p = w + 0x10;
    put(&mut b, p, FourCC(*b"itmc").as_u32());
    put(&mut b, p + 4, fixture::id(3).0);
    put(&mut b, p + 8, 7);
    put(&mut b, p + 0xc, u32::MAX);
    put(&mut b, p + 0x10, u32::MAX);
    put(&mut b, p + 0x14, 9);
    b
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-tags-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app with the invented map open in the Tags tool.
pub(crate) fn app(t: &Path) -> (App, PathBuf, Vec<u8>) {
    app_on(t, map())
}

fn app_on(t: &Path, src: Vec<u8>) -> (App, PathBuf, Vec<u8>) {
    app_with_registry(t, src, registry())
}

pub(crate) fn app_with_registry(
    t: &Path,
    src: Vec<u8>,
    registry: &'static Registry,
) -> (App, PathBuf, Vec<u8>) {
    let (mut app, path, src) = opened_with_registry(t, src, registry);
    app.dispatch(Action::SetTool(ToolKind::Tags));
    (app, path, src)
}

/// An app with the map just opened: the level in front in the Scenario
/// tool, as a level picked in Project leaves it.
pub(crate) fn opened_with_registry(
    t: &Path,
    src: Vec<u8>,
    registry: &'static Registry,
) -> (App, PathBuf, Vec<u8>) {
    let path = t.join("example.map");
    std::fs::write(&path, &src).unwrap();
    let mut app = App::new();
    app.set_data_root(t.join("data"));
    app.session.build_scenes = false;
    app.tags = TagDoc::new(registry);
    // As `App::new` has it: placements and tags number their steps together.
    app.session.share_steps(app.tags.step_clock());
    app.dispatch(Action::OpenSource(path.clone()));
    // These fixtures are full blocks: growing is on by default in the
    // editor, so the tests that look at a full block turn it off (and the
    // ones that grow turn it on).
    app.session.set_allow_growth(false);
    app.tags.allow_growth = false;
    (app, path, src)
}

fn tag(app: &mut App, a: TagAction) {
    app.dispatch(Action::Tag(a));
}

fn set(app: &mut App, path: &str, v: serde_json::Value) {
    let a = set_field(&app.tags, weap_id(), path, &v).unwrap();
    tag(app, a);
}

fn fields(app: &App) -> serde_json::Value {
    read_tag(&app.tags, weap_id()).unwrap()["fields"].clone()
}

/// Byte ranges where two equal-length buffers differ.
fn diff(a: &[u8], b: &[u8]) -> Vec<(usize, usize)> {
    assert_eq!(a.len(), b.len());
    let mut out = Vec::new();
    let mut k = 0;
    while k < a.len() {
        if a[k] == b[k] {
            k += 1;
            continue;
        }
        let s = k;
        while k < a.len() && a[k] != b[k] {
            k += 1;
        }
        out.push((s, k));
    }
    out
}

/// A loaded map's tags are Halo 2's until its format table marks them, and
/// a marked tag lists as `group·h3`.
#[test]
fn a_format_table_marks_the_open_maps_tags() {
    use tags::repo::{FormatTable, TagFormat};
    let mut map = map::Map::from_reader(std::io::Cursor::new(fixture::fixture())).unwrap();
    let mut doc = TagDoc::default();
    doc.load(&mut map).unwrap();
    let id = fixture::id(1);
    let t = doc.tag(id).unwrap();
    assert_eq!(t.format, TagFormat::Halo2);
    assert_eq!(t.group_label(), t.group.to_string());
    let table: FormatTable = [(id.0, TagFormat::Halo3)].into_iter().collect();
    doc.set_formats(&table);
    let t = doc.tag(id).unwrap();
    assert_eq!(t.format, TagFormat::Halo3);
    assert_eq!(t.group_label(), format!("{}\u{b7}h3", t.group));
    assert!(doc.tags().iter().filter(|e| e.id != id).all(|e| e.format == TagFormat::Halo2));
}

#[test]
fn scene_owned_scenario_blocks_are_read_only_in_the_panel() {
    let mut map = map::Map::from_reader(std::io::Cursor::new(fixture::fixture())).unwrap();
    let mut doc = TagDoc::default();
    doc.load(&mut map).unwrap();
    let id = fixture::id(1);
    let address = doc.tag(id).unwrap().address;
    let layout = doc.layout(id).unwrap();
    for def in scenario_edit::layout::BLOCKS {
        let blocks = std::iter::once((def.offset, def.stride))
            .chain(def.palette.as_ref().map(|p| (p.offset, p.stride)));
        for (offset, stride) in blocks {
            let field = layout.field_at(offset).unwrap();
            let tags::registry::Kind::Block(child) = &field.kind else {
                panic!("{} has no block layout at {offset:#x}", def.label);
            };
            assert!(field.named);
            assert_eq!(child.size, stride);
            let pair = address + offset;
            assert_eq!(
                doc.scene_block(id, pair).map(|owner| owner.kind),
                Some(def.kind)
            );
            for op in [BlockOp::Add, BlockOp::Remove(0), BlockOp::Duplicate(0)] {
                assert_eq!(
                    doc.block_refusal(id, pair, child, &op),
                    Some(tag_doc::SCENARIO_OWNED)
                );
            }
        }
    }
    assert!(doc.scene_block(id, address + 0x8).is_none());
    assert_eq!(doc.refusal(id), Some(tag_doc::SCENARIO_OWNED));
    let shown = read_tag(&doc, id).unwrap();
    assert!(shown["fields"]["weapons"][0]["position"].is_array());
}

pub(crate) fn bsp_fixture() -> (Vec<u8>, [TagId; 3]) {
    use map::CacheType;
    use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};

    let mut set = TagSet::new(CacheType::Multiplayer, "regions", "test\\regions");
    for group in [b"matg", b"scnr", b"sbsp", b"ltmp"] {
        set.add_group(FourCC(*group), None, None);
    }
    set.globals = set
        .add_tag(
            FourCC(*b"matg"),
            "test\\globals",
            TagPayload::Built(Block::zeroed(4)),
        )
        .unwrap();
    let mut add = |group, name, root| {
        set.add_tag(FourCC(group), name, TagPayload::Built(root))
            .unwrap()
    };
    let bsp = |checksum, value| {
        let mut root = Block::zeroed(0x23c);
        let mut elements = Block::zeroed(2 * 0x18);
        elements.put_f32(0xc, value).put_f32(0x24, value + 1.0);
        root.put_u32(8, checksum).block(0x8c, 2, elements);
        root
    };
    let first = add(*b"sbsp", "test\\first", bsp(0x11, 7.0));
    let second = add(*b"sbsp", "test\\second", bsp(0x22, 17.0));
    let mut light = Block::zeroed(0x104);
    light.put_f32(0x34, 2.5);
    let lightmap = add(*b"ltmp", "test\\light", light);
    let mut entries = Block::zeroed(2 * 0x44);
    let regions = [(first, None), (second, Some(lightmap))];
    for (i, (bsp, light)) in regions.into_iter().enumerate() {
        let section = set.add_bsp(bsp, light);
        let at = (i * 0x44) as u32;
        for (offset, field) in [
            (0, BspField::FileOffset),
            (4, BspField::Size),
            (8, BspField::Address),
        ] {
            entries.fixup(at + offset, FixupKind::Bsp { section, field });
        }
        entries
            .tag_ref(at + 0x10, bsp)
            .tag_ref(at + 0x18, light.unwrap_or(TagId::NULL));
    }
    let mut scenario = Block::zeroed(0x3e0);
    scenario.block(0x210, 2, entries);
    set.scenario = set
        .add_tag(FourCC(*b"scnr"), "test\\regions", TagPayload::Built(scenario))
        .unwrap();

    let (bytes, _) = set.build().unwrap();
    (bytes, [first, second, lightmap])
}

#[test]
fn bsp_and_lightmap_fields_save_at_their_own_file_offsets_and_undo() {
    let t = Temp::new("bsp-edit");
    let (bytes, [first, second, lightmap]) = bsp_fixture();
    let (mut app, _, source) = app_with_registry(&t.0, bytes, Registry::builtin());

    let a = app.tags.tag(first).unwrap();
    let b = app.tags.tag(second).unwrap();
    let light = app.tags.tag(lightmap).unwrap();
    assert_eq!(a.address, b.address);
    assert_ne!(
        a.bsp.unwrap().space.file_offset,
        b.bsp.unwrap().space.file_offset
    );
    assert_eq!(b.bsp.unwrap().space, light.bsp.unwrap().space);
    for (entry, index) in [(a, 0), (b, 1), (light, 1)] {
        assert_eq!(entry.access, Access::Edit);
        assert_eq!(entry.bsp.unwrap().index, Some(index));
        assert_eq!(
            super::tag_tree::bsp_label(entry),
            Some(format!("BSP {index}"))
        );
    }
    let a_pair = a.address + 0x8c;
    let b_pair = b.address + 0x8c;
    let child = app.tags.pair(first, a_pair).unwrap().1;
    assert_eq!(app.tags.pair(second, b_pair), Some((2, child)));
    let radius = child + 0xc;
    let at_a = a.bsp.unwrap().space.translate(radius, 4).unwrap() as usize;
    let at_b = b.bsp.unwrap().space.translate(radius, 4).unwrap() as usize;
    let at_light = light
        .bsp
        .unwrap()
        .space
        .translate(light.address + 0x34, 4)
        .unwrap() as usize;
    let value = |app: &App, id| {
        read_tag(&app.tags, id).unwrap()["fields"]["weather_polyhedra"][0]["bounding_sphere_radius"]
            .clone()
    };
    let period =
        |app: &App| read_tag(&app.tags, lightmap).unwrap()["fields"]["cycle_period"].clone();
    assert_eq!(value(&app, first), json!(7.0));
    assert_eq!(value(&app, second), json!(17.0));
    assert_eq!(period(&app), json!(2.5));

    // The field panel's drag actions for the same address use the same merge key.
    for (id, n) in [(first, 9.0f32), (second, 19.0)] {
        app.dispatch(crate::fields::write_action(
            id,
            radius,
            n.to_le_bytes().to_vec(),
            "bounding_sphere_radius",
        ));
    }
    let edit = set_field(&app.tags, lightmap, "cycle_period", &json!(4.0)).unwrap();
    tag(&mut app, edit);
    assert_eq!(value(&app, first), json!(9.0));
    assert_eq!(value(&app, second), json!(19.0));
    assert_eq!(period(&app), json!(4.0));
    assert!(app.session.is_dirty());
    assert!(
        app.tags.is_changed(first) && app.tags.is_changed(second) && app.tags.is_changed(lightmap)
    );
    assert!(app.tags.patches().is_empty());
    let (writes, pending) = crate::play::tag_sync::diff(&Default::default(), &app.tags);
    assert!(writes.is_empty());
    assert_eq!(pending.len(), 2);
    assert!(
        pending
            .iter()
            .all(crate::play::tag_sync::Effect::is_reload)
    );

    let out = t.0.join("out.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    assert!(!app.session.is_dirty(), "{:?}", app.log().last());
    let saved = std::fs::read(&out).unwrap();
    for (at, expected) in [
        (at_a, 9.0f32.to_le_bytes()),
        (at_b, 19.0f32.to_le_bytes()),
        (at_light, 4.0f32.to_le_bytes()),
    ] {
        assert_eq!(saved[at..at + 4], expected);
    }
    for (lo, hi) in diff(&source, &saved) {
        assert!(
            [at_a, at_b, at_light, 0x2d0]
                .into_iter()
                .any(|at| lo >= at && hi <= at + 4),
            "{lo:#x}..{hi:#x} changed"
        );
    }
    let mut reread = map::Map::from_reader(std::io::Cursor::new(saved)).unwrap();
    reread.validate_checksum().unwrap();
    let mut doc = TagDoc::default();
    doc.load(&mut reread).unwrap();
    for (id, expected) in [(first, 9.0), (second, 19.0)] {
        assert_eq!(
            read_tag(&doc, id).unwrap()["fields"]["weather_polyhedra"][0]["bounding_sphere_radius"],
            json!(expected)
        );
    }
    assert_eq!(
        read_tag(&doc, lightmap).unwrap()["fields"]["cycle_period"],
        json!(4.0)
    );

    app.dispatch(Action::Undo);
    assert_eq!(period(&app), json!(2.5));
    app.dispatch(Action::Undo);
    assert_eq!(value(&app, second), json!(17.0));
    assert_eq!(value(&app, first), json!(9.0));
    assert!(!app.tags.is_changed(second));
    app.dispatch(Action::Undo);
    assert_eq!(value(&app, first), json!(7.0));
    assert!(app.tags.bsp_patches().is_empty());
    assert!(app.session.is_dirty());
    app.dispatch(Action::SaveMapAs(out.clone()));
    assert_eq!(std::fs::read(&out).unwrap(), source);
    app.dispatch(Action::Redo);
    assert_eq!(value(&app, first), json!(9.0));
    assert!(app.session.is_dirty());
}

#[test]
fn bsp_block_operations_use_source_capacity_even_with_growth_enabled() {
    let (bytes, [first, second, _]) = bsp_fixture();
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let mut doc = TagDoc::default();
    doc.load(&mut map).unwrap();
    doc.allow_growth = true;
    let pair = doc.tag(first).unwrap().address + 0x8c;
    let layout = doc.layout(first).unwrap().field_at(0x8c).unwrap();
    let tags::registry::Kind::Block(child) = &layout.kind else {
        panic!("expected block")
    };
    let child = child.clone();
    for op in [BlockOp::Add, BlockOp::Duplicate(0)] {
        assert_eq!(
            doc.block_refusal(first, pair, &child, &op),
            Some(tag_doc::BSP_GROWTH_REFUSAL)
        );
    }
    let original = read_tag(&doc, first).unwrap()["fields"]["weather_polyhedra"].clone();
    doc.block_op(first, pair, &child, &BlockOp::Remove(1))
        .unwrap();
    doc.block_op(first, pair, &child, &BlockOp::Duplicate(0))
        .unwrap();
    assert_eq!(
        read_tag(&doc, first).unwrap()["fields"]["weather_polyhedra"][1],
        original[0]
    );
    doc.block_op(first, pair, &child, &BlockOp::Remove(0))
        .unwrap();
    doc.block_op(first, pair, &child, &BlockOp::Add).unwrap();
    let fields = read_tag(&doc, first).unwrap()["fields"]["weather_polyhedra"].clone();
    assert_eq!(fields[1]["bounding_sphere_radius"], json!(0.0));
    assert_eq!(doc.pair(second, pair).unwrap().0, 2);
    assert!(!doc.is_changed(second));
    assert!(doc.grown().is_empty());
    for _ in 0..4 {
        doc.undo().unwrap();
    }
    assert_eq!(
        read_tag(&doc, first).unwrap()["fields"]["weather_polyhedra"],
        original
    );
    assert!(doc.bsp_patches().is_empty());
}

#[test]
fn the_tags_tool_lists_every_tag_with_its_fields_named() {
    let t = Temp::new("list");
    let (app, ..) = app(&t.0);
    let doc = &app.tags;
    assert_eq!(doc.tags().len(), 4);
    let access = |slot: u32| doc.tag(fixture::id(slot)).unwrap().access.clone();
    assert_eq!(access(0), Access::Read(tag_doc::NO_LAYOUT));
    assert_eq!(access(1), Access::Read(tag_doc::SCENARIO_OWNED));
    assert_eq!(access(2), Access::Edit);
    let f = fields(&app);
    assert_eq!(f["speed"], json!(2.5));
    assert_eq!(f["flags"], json!(["loud"]));
    assert_eq!(f["mode"], json!("auto"));
    assert_eq!(f["parts"].as_array().unwrap().len(), 2);
    assert_eq!(f["parts"][0]["item"], json!("itmc:objects\\test\\kit"));
    assert_eq!(f["parts"][0]["value"], json!(7));
    assert_eq!(f["parts"][1]["item"], json!(null));
    assert_eq!(app.title(), crate::brand::title(app.front_tab_name().as_deref()));
    assert!(app.title().ends_with(" \u{2014} ick"), "{}", app.title());
}

#[test]
fn a_field_edit_saves_byte_exactly_and_undoes() {
    let t = Temp::new("save");
    let (mut app, _, src) = app(&t.0);
    set(&mut app, "speed", json!(4.0));
    set(&mut app, "parts[1].item", json!("itmc:objects\\test\\kit"));
    assert_eq!(fields(&app)["speed"], json!(4.0));
    assert!(app.session.is_dirty());
    assert!(app.tags.is_changed(weap_id()));
    assert!(app.title().starts_with("* "), "{}", app.title());
    let out = t.0.join("out.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    assert!(!app.session.is_dirty(), "{:?}", app.log().last());
    let saved = std::fs::read(&out).unwrap();
    let w = META_FILE + 0x1100;
    let item = w + 0x10 + 0xc;
    for (lo, hi) in diff(&src, &saved) {
        let ok = (lo >= w && hi <= w + 4)
            || (lo >= item && hi <= item + 8)
            || (lo >= 0x2d0 && hi <= 0x2d4);
        assert!(ok, "{lo:#x}..{hi:#x} changed");
    }
    assert_eq!(saved[w..w + 4], 4.0f32.to_le_bytes());
    // The saved map reads back with the edits.
    let mut again = TagDoc::new(registry());
    again
        .load(&mut map::Map::from_reader(std::io::Cursor::new(saved)).unwrap())
        .unwrap();
    assert_eq!(
        read_tag(&again, weap_id()).unwrap()["fields"]["parts"][1]["item"],
        json!("itmc:objects\\test\\kit")
    );
    // Undone, a save is the source again.
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert!(app.tags.patches().is_empty());
    app.dispatch(Action::SaveMapAs(out.clone()));
    assert_eq!(std::fs::read(&out).unwrap(), src);
    app.dispatch(Action::Redo);
    assert_eq!(fields(&app)["speed"], json!(4.0));
}

#[test]
fn enum_offset_writes_must_fit_the_field_width() {
    let t = Temp::new("enum-width");
    let (mut app, ..) = app(&t.0);
    let max = u64::from(u16::MAX);
    assert!(set_field(&app.tags, weap_id(), "+0x6", &json!(max + 1)).is_err());
    assert!(!app.tags.can_undo());
    set(&mut app, "+0x6", json!(max));
    assert_eq!(fields(&app)["mode"], max);
    app.dispatch(Action::Undo);
    assert_eq!(fields(&app)["mode"], "auto");
}

#[test]
fn a_drag_is_one_undo_step() {
    let t = Temp::new("drag");
    let (mut app, ..) = app(&t.0);
    for x in [3.0f32, 3.5, 4.0] {
        tag(
            &mut app,
            TagAction::Write(TagWrite {
                tag: weap_id(),
                address: WEAP,
                bytes: x.to_le_bytes().to_vec(),
                label: "speed".into(),
                merge: Some(1),
            }),
        );
    }
    tag(&mut app, TagAction::Seal);
    set(&mut app, "mode", json!("on"));
    app.dispatch(Action::Undo);
    assert_eq!(fields(&app)["speed"], json!(4.0));
    assert_eq!(fields(&app)["mode"], json!("auto"));
    app.dispatch(Action::Undo);
    assert_eq!(fields(&app)["speed"], json!(2.5));
    assert!(!app.tags.can_undo());
}

#[test]
fn blocks_change_within_the_elements_they_had() {
    let t = Temp::new("block");
    let (mut app, ..) = app(&t.0);
    let id = weap_id();
    let block = |app: &mut App, op: BlockOp| {
        let a = tag_api::block(&app.tags, id, "parts", op);
        a.map(|a| tag(app, a))
    };
    // Full: no room to add or duplicate.
    assert_eq!(
        block(&mut app, BlockOp::Add),
        Err(tag_doc::GROWTH_REFUSAL.into())
    );
    assert_eq!(
        block(&mut app, BlockOp::Duplicate(0)),
        Err(tag_doc::GROWTH_REFUSAL.into())
    );
    block(&mut app, BlockOp::Remove(0)).unwrap();
    let f = fields(&app);
    assert_eq!(f["parts"].as_array().unwrap().len(), 1);
    assert_eq!(f["parts"][0]["value"], json!(9));
    block(&mut app, BlockOp::Duplicate(0)).unwrap();
    assert_eq!(fields(&app)["parts"][1]["value"], json!(9));
    block(&mut app, BlockOp::Remove(1)).unwrap();
    block(&mut app, BlockOp::Add).unwrap();
    let f = fields(&app);
    assert_eq!(f["parts"][1]["item"], json!(null));
    assert_eq!(f["parts"][1]["value"], json!(0));
    assert_eq!(app.tags.capacity(weap_id(), WEAP + 8), 2);
    for _ in 0..4 {
        app.dispatch(Action::Undo);
    }
    assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
    assert!(!app.session.is_dirty());
}

/// A full block grows only while growth is allowed; it saves as a copy
/// appended to the metadata with its pair pointed there, nothing else in
/// the source changing.
#[test]
fn a_full_block_grows_when_allowed_and_saves_appended() {
    let t = Temp::new("grow");
    let (mut app, _, src) = app_on(&t.0, map_at_end());
    let id = weap_id();
    let block = |app: &mut App, op: BlockOp| {
        let a = tag_api::block(&app.tags, id, "parts", op);
        a.map(|a| tag(app, a))
    };
    assert_eq!(
        block(&mut app, BlockOp::Add),
        Err(tag_doc::GROWTH_REFUSAL.into())
    );
    app.dispatch(Action::SetAllowGrowth(true));
    block(&mut app, BlockOp::Duplicate(1)).unwrap();
    // Room for twice the elements: the next add fits where they went.
    assert_eq!(app.tags.capacity(weap_id(), WEAP + 8), 4);
    block(&mut app, BlockOp::Add).unwrap();
    set(&mut app, "parts[3].value", json!(5));
    let f = fields(&app);
    let values: Vec<_> = f["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["value"].clone())
        .collect();
    assert_eq!(values, [json!(7), json!(9), json!(9), json!(5)]);
    // The grown elements are no patch; the pair is written at save.
    let ext = META + 0x2000;
    assert!(app.tags.patches().iter().all(|(a, _)| *a < ext));
    assert!(
        app.tags
            .patches()
            .iter()
            .all(|(a, b)| *a + b.len() as u32 <= WEAP + 8 || *a >= WEAP + 0x10),
        "{:x?}",
        app.tags.patches()
    );
    let grown = app.tags.grown();
    assert_eq!((grown.len(), grown[0].count), (1, 4));
    assert!(app.session.is_dirty());

    let out = t.0.join("grown.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    let saved = std::fs::read(&out).unwrap();
    assert_eq!(saved.len(), src.len() + 0x1000);
    let pair = META_FILE + 0x1100 + 8;
    for (lo, hi) in diff(&src, &saved[..src.len()]) {
        let ok = [(8, 12), (0x18, 0x20), (0x2d0, 0x2d4), (pair, pair + 8)]
            .iter()
            .any(|&(a, b)| lo >= a && hi <= b);
        assert!(ok, "{lo:#x}..{hi:#x}");
    }
    let word = |o: usize| u32::from_le_bytes(saved[o..o + 4].try_into().unwrap());
    assert_eq!((word(pair), word(pair + 4)), (4, ext));
    let parts = META_FILE + 0x1110;
    let n = src.len();
    assert_eq!(saved[n..n + 0x18], src[parts..parts + 0x18]);
    assert_eq!(saved[n + 0x18..n + 0x24], src[parts + 0xc..parts + 0x18]);
    assert_eq!(word(n + 0x24), u32::MAX);
    assert_eq!(word(n + 0x2c), 5);
    map::Map::from_reader(std::io::Cursor::new(saved))
        .unwrap()
        .validate_checksum()
        .unwrap();

    // Undone, nothing is left of it.
    for _ in 0..3 {
        app.dispatch(Action::Undo);
    }
    assert!(app.tags.grown().is_empty());
    assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
    assert_eq!(fields(&app)["parts"].as_array().unwrap().len(), 2);
}

/// A string ID the map lacks is added after its own, saved with the map,
/// and taken back by undo.
#[test]
fn a_string_the_map_lacks_is_added_and_saved() {
    let t = Temp::new("string");
    let (mut app, _, src) = app(&t.0);
    let n = map::Map::from_reader(std::io::Cursor::new(src.clone()))
        .unwrap()
        .strings()
        .len();
    let set_string = |app: &mut App, address: u32, text: &str| {
        tag(
            app,
            TagAction::SetString {
                tag: weap_id(),
                address,
                text: text.into(),
                label: "name".into(),
            },
        )
    };
    let id = (9 << 24) | n as u32;
    set_string(&mut app, WEAP + 0x2c, "brand_new");
    assert_eq!(
        app.tags.read(weap_id(), WEAP + 0x2c, 4).unwrap(),
        id.to_le_bytes()
    );
    assert_eq!(app.tags.string(id), Some("brand_new"));
    assert_eq!(app.tags.string_id("brand_new"), Some(id));
    // What reads the map with the edits laid over it finds the name too.
    let edited = app.open_shown_map_edited().unwrap();
    assert_eq!(::tags::StringId(id).resolve(edited.strings()).unwrap(), Some("brand_new"));
    let (shown, _) = app.shown_map().unwrap().open().unwrap();
    assert_eq!(shown.strings().last(), Some(&Some("brand_new".to_owned())));
    // The same text again is the same string.
    set_string(&mut app, WEAP + 0x30, "brand_new");
    assert_eq!(app.tags.new_strings(), ["brand_new"]);
    assert_eq!(
        app.tags.read(weap_id(), WEAP + 0x30, 4).unwrap(),
        id.to_le_bytes()
    );
    // Too long for its slot.
    set_string(&mut app, WEAP + 0x34, &"x".repeat(0x80));
    assert_eq!(app.tags.new_strings().len(), 1);

    let out = t.0.join("strings.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    let saved = std::fs::read(&out).unwrap();
    let mut m = map::Map::from_reader(std::io::Cursor::new(saved.clone())).unwrap();
    m.validate_checksum().unwrap();
    assert_eq!(m.strings().len(), n + 1);
    assert_eq!(m.strings()[n].as_deref(), Some("brand_new"));
    let at = META_FILE + 0x1100 + 0x2c;
    assert_eq!(saved[at..at + 4], id.to_le_bytes());

    app.dispatch(Action::Undo);
    assert_eq!(app.tags.new_strings().len(), 1, "still used by the first");
    app.dispatch(Action::Undo);
    assert!(app.tags.new_strings().is_empty());
    assert!(app.tags.patches().is_empty());
    assert_eq!(app.tags.string(id), None);
    app.dispatch(Action::Redo);
    assert_eq!(app.tags.new_strings(), ["brand_new"]);
}

/// A string ID box's suggestions and `tag.choices` search the map's
/// strings and those added; near misses are flagged, and new text is
/// checked before it can be added.
#[test]
fn string_ids_are_suggested_and_new_ones_checked() {
    let t = Temp::new("string-choices");
    let (mut app, _, src) = app(&t.0);
    let own = map::Map::from_reader(std::io::Cursor::new(src)).unwrap().strings().to_vec();
    let n = own.len();
    // A string the map has (if the fixture has one) is found exactly,
    // and is not new.
    if let Some(first) = own.iter().flatten().find(|s| !s.is_empty() && app.tags.string_id(s).is_some()) {
        let found = app.tags.string_matches(first, 50);
        assert_eq!(found.exact, app.tags.string_id(first));
        assert_eq!(&found.matches[0].text, first);
        assert!(!found.matches[0].added);
        assert!(app.tags.check_new_string(first).is_err(), "already there");
        let c = tag_api::string_choices(&app.tags, first, None);
        assert!(c["new"].is_null() && c["exact"].is_string(), "{c}");
    }

    // New text: its value, or why not.
    let want = n as u32 | 9 << 24;
    assert_eq!(app.tags.check_new_string("brand_new"), Ok(want));
    assert!(app.tags.check_new_string(" brand_new").is_err());
    assert!(app.tags.check_new_string("brand\tnew").is_err());
    let c = tag_api::string_choices(&app.tags, "brand_new", Some(5));
    assert_eq!(c["new"]["value"], json!(format!("{want:#010x}")), "{c}");
    let c = tag_api::string_choices(&app.tags, "brand_new ", Some(5));
    assert!(c["new"]["refused"].is_string(), "{c}");

    // Once added it is suggested, marked as added; another case of it is
    // a near miss listed first.
    tag(
        &mut app,
        TagAction::SetString { tag: weap_id(), address: WEAP + 0x2c, text: "brand_new".into(), label: "name".into() },
    );
    let c = tag_api::string_choices(&app.tags, "brand_new", None);
    assert!(c["new"].is_null() && c["exact"].is_string(), "{c}");
    assert!(app.tags.check_new_string("brand_new").is_err(), "already added");
    let found = app.tags.string_matches("brand", 8);
    assert_eq!(found.matches[0].text, "brand_new");
    assert!(found.matches[0].added);
    assert_eq!(found.matches[0].value, want);
    let found = app.tags.string_matches("Brand_New", 8);
    assert_eq!(found.exact, None);
    assert!(found.matches[0].close, "{found:?}");
    let c = tag_api::string_choices(&app.tags, "Brand-New", None);
    assert_eq!(c["strings"][0]["text"], "brand_new", "{c}");
    assert_eq!(c["strings"][0]["close"], true);
    // The next new string comes after it.
    assert_eq!(app.tags.check_new_string("other"), Ok((n as u32 + 1) | 5 << 24));

    // Undo takes it out of the suggestions.
    app.dispatch(Action::Undo);
    assert!(app.tags.string_matches("brand", 8).matches.is_empty());
}

#[test]
fn what_cannot_be_written_is_refused_with_why() {
    let t = Temp::new("refuse");
    let (mut app, ..) = app(&t.0);
    // The scenario tag: the Scenario tool's.
    let scnr = fixture::id(1);
    tag(
        &mut app,
        TagAction::Write(TagWrite {
            tag: scnr,
            address: META + 0x100,
            bytes: vec![1],
            label: "x".into(),
            merge: None,
        }),
    );
    assert!(app.tags.patches().is_empty());
    let last = app.log().last().unwrap().status.clone();
    assert_eq!(
        last,
        editor_core::Status::Error(tag_doc::SCENARIO_OWNED.into())
    );
    // Structural fields, values out of range, strings the map lacks.
    assert!(set_field(&app.tags, weap_id(), "parts", &json!(1)).is_err());
    assert!(set_field(&app.tags, weap_id(), "parts[0].value", &json!(-1)).is_err());
    assert!(set_field(&app.tags, weap_id(), "parts[2].value", &json!(1)).is_err());
    assert!(set_field(&app.tags, weap_id(), "mode", &json!("loud")).is_err());
    // An item reference takes items only.
    assert!(
        set_field(
            &app.tags,
            weap_id(),
            "parts[0].item",
            &json!("weap:objects\\test\\blaster")
        )
        .is_err()
    );
    // Opening another map drops the edits with the old map's.
    set(&mut app, "speed", json!(1.0));
    app.session.close();
    app.sync_tags();
    assert!(!app.tags.is_open());
}

/// On the owner's disc: an unnamed word of a retail tag set through the
/// registry saves with only its bytes and the checksum changed.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_a_retail_tag_field_saves_byte_exactly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let disc =
        std::env::var_os("H2_DISC").map_or_else(|| root.join("disc/halo2.iso"), PathBuf::from);
    let t = Temp::new("disc");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(disc));
    app.dispatch(Action::SelectMap("lockout".into()));
    app.dispatch(Action::SetTool(ToolKind::Tags));
    let doc = &app.tags;
    assert!(doc.is_open(), "{:?}", doc.error);
    // The first editable weapon, its first named float.
    let weap = doc
        .tags()
        .iter()
        .find(|t| t.group == FourCC(*b"weap") && t.access == Access::Edit)
        .expect("an editable weapon")
        .clone();
    let layout = doc.layout(weap.id).unwrap().clone();
    let f = layout
        .fields
        .iter()
        .find(|f| f.named && matches!(f.kind, tags::registry::Kind::Float { count: 1, .. }))
        .expect("a named float")
        .clone();
    let json = read_tag(doc, weap.id).unwrap();
    assert!(json["fields"].as_object().unwrap().len() > 50);
    let old = json["fields"][&f.name].as_f64().unwrap();
    let a = set_field(doc, weap.id, &f.name, &json!(old + 1.0)).unwrap();
    app.dispatch(Action::Tag(a));
    let out = t.0.join("lockout.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    let src = app.session.source().unwrap().read_base().unwrap();
    let saved = std::fs::read(&out).unwrap();
    let space = map::Map::from_reader(std::io::Cursor::new(&src[..]))
        .unwrap()
        .metadata_space()
        .unwrap();
    let at = space.file_offset as usize + (weap.address + f.offset - space.virtual_base) as usize;
    let d = diff(&src, &saved);
    for (lo, hi) in &d {
        assert!(
            (*lo >= at && *hi <= at + 4) || (*lo >= 0x2d0 && *hi <= 0x2d4),
            "{lo:#x}..{hi:#x} changed ({} at {at:#x})",
            f.name
        );
    }
    assert!(!d.is_empty());
    eprintln!("{}: {} {} -> {}", weap.name, f.name, old, old + 1.0);
}

// Tag bundles, browsing and resources (app::tag_bundle, app::tag_browse).

use super::tag_bundle::{self as bundles, ExportOptions, Fit, ImportOptions};

/// Export the weapon of `app`'s open map as a bundle.
fn export_weapon(app: &App, opts: &ExportOptions) -> (editor_core::tag_bundle::Bundle, bundles::ExportReport) {
    bundles::export(
        &app.tags,
        &[weap_id()],
        editor_core::tag_bundle::Origin {
            map: "example".into(),
            build: "02.09.27.09809".into(),
        },
        opts,
        None,
    )
    .unwrap()
}

#[test]
fn a_tag_round_trips_through_a_bundle_file_as_one_undo_step() {
    let t = Temp::new("bundle");
    let (mut app, ..) = app(&t.0);
    let before = fields(&app);
    let out = t.0.join("bundles").join("blaster.h2tag");
    app.dispatch(Action::TagExport {
        tags: vec![weap_id()],
        out: Some(out.clone()),
        options: ExportOptions::default(),
    });
    let (path, report) = app.last_tag_export.clone().expect("exported");
    assert_eq!(path, out);
    assert_eq!(report.tags, ["weap:objects\\test\\blaster"]);
    // Self-describing: the format, the origin, the reference by name.
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("h2recomp.tag-bundle"), "{text}");
    assert!(text.contains("\"map\": \"example\""), "{text}");
    assert!(text.contains("itmc:objects\\\\test\\\\kit"), "{text}");
    let b = bundles::read(&out).unwrap();
    assert_eq!(b.tags[0].fields["speed"], json!(2.5));

    // Edit it three ways: a field, a reference, a block's count.
    set(&mut app, "speed", json!(9.0));
    set(&mut app, "parts[0].item", json!(null));
    let a = tag_api::block(&app.tags, weap_id(), "parts", BlockOp::Remove(1)).unwrap();
    tag(&mut app, a);
    assert_ne!(fields(&app), before);
    let steps = app.tags.undo_len();

    app.dispatch(Action::TagImport {
        path: out.clone(),
        options: ImportOptions::default(),
    });
    let r = app.last_tag_import.clone().expect("imported");
    assert_eq!(r.replaced, ["weap:objects\\test\\blaster"]);
    assert_eq!(fields(&app), before, "the bundle's tag is back");
    assert_eq!(app.tags.undo_len(), steps + 1, "one undo step");
    app.dispatch(Action::Undo);
    let f = fields(&app);
    assert_eq!(f["speed"], json!(9.0));
    assert_eq!(f["parts"].as_array().unwrap().len(), 1);
    app.dispatch(Action::Redo);
    assert_eq!(fields(&app), before);
}

#[test]
fn an_import_resolves_references_by_name_and_refuses_what_the_map_lacks() {
    let t = Temp::new("bundle-refs");
    let (mut app, ..) = app(&t.0);
    let (b, report) = export_weapon(
        &app,
        &ExportOptions {
            dependencies: true,
            resources: false,
        },
    );
    // The kit it references has no layout here: left out, and said so.
    assert_eq!(report.tags, ["weap:objects\\test\\blaster"]);
    assert!(
        report.left_out.iter().any(|l| l.starts_with("itmc:objects\\test\\kit")),
        "{:?}",
        report.left_out
    );
    // From another map (no local pointers or IDs carried): the reference
    // is found by its name.
    set(&mut app, "parts[0].item", json!(null));
    let other = Fit::default();
    bundles::import(&mut app.tags, &b, other, &ImportOptions::default()).unwrap();
    assert_eq!(
        fields(&app)["parts"][0]["item"],
        json!("itmc:objects\\test\\kit")
    );

    // A reference the map lacks refuses the whole import, leaving the
    // document as it was.
    set(&mut app, "speed", json!(3.0));
    let steps = app.tags.undo_len();
    let mut lacking = b.clone();
    for f in &mut lacking.tags[0].root.fixups {
        if let editor_core::tag_bundle::Fixup::Block { elements, .. } = f {
            elements[0].fixups = vec![editor_core::tag_bundle::Fixup::Tag {
                at: 0,
                target: Some("itmc:objects\\test\\nothing".into()),
            }];
        }
    }
    let e = bundles::import(&mut app.tags, &lacking, other, &ImportOptions::default())
        .unwrap_err();
    assert!(e.contains("this scenario has no itmc:objects\\test\\nothing"), "{e}");
    assert_eq!(app.tags.undo_len(), steps);
    assert_eq!(fields(&app)["speed"], json!(3.0));

    // A tag the map lacks: refused, or skipped when asked.
    let mut renamed = b.clone();
    renamed.tags[0].name = "objects\\test\\elsewhere".into();
    let e = bundles::import(&mut app.tags, &renamed, other, &ImportOptions::default())
        .unwrap_err();
    assert!(e.contains("does not add them"), "{e}");
    renamed.tags.push(b.tags[0].clone());
    let skip = ImportOptions {
        skip_missing: true,
        ..ImportOptions::default()
    };
    let r = bundles::import(&mut app.tags, &renamed, other, &skip).unwrap();
    assert_eq!(r.skipped, ["weap:objects\\test\\elsewhere"]);
    assert_eq!(r.replaced, ["weap:objects\\test\\blaster"]);
    assert_eq!(fields(&app)["speed"], json!(2.5));

    // Into another tag of the group, named.
    let into = ImportOptions {
        target: Some(weap_id()),
        ..ImportOptions::default()
    };
    let mut one = b.clone();
    one.tags[0].name = "objects\\test\\other".into();
    bundles::import(&mut app.tags, &one, other, &into).unwrap();

    // Read with another layout: refused.
    let mut stale = b.clone();
    stale.tags[0].layout = "0000000000000000".into();
    let e = bundles::import(&mut app.tags, &stale, other, &ImportOptions::default())
        .unwrap_err();
    assert!(e.contains("another layout"), "{e}");
}

#[test]
fn a_bundle_with_more_elements_grows_the_block_only_when_allowed() {
    let t = Temp::new("bundle-grow");
    let (mut app, ..) = app_on(&t.0, map_at_end());
    app.dispatch(Action::SetAllowGrowth(true));
    let a = tag_api::block(&app.tags, weap_id(), "parts", BlockOp::Duplicate(0)).unwrap();
    tag(&mut app, a);
    set(&mut app, "parts[1].value", json!(8));
    let (b, _) = export_weapon(&app, &ExportOptions::default());
    // Back to the source's two elements, and growth off.
    while app.tags.can_undo() {
        app.dispatch(Action::Undo);
    }
    app.dispatch(Action::SetAllowGrowth(false));
    let fit = Fit {
        same_map: true,
        same_build: true,
    };
    let e = bundles::import(&mut app.tags, &b, fit, &ImportOptions::default()).unwrap_err();
    assert!(e.contains("Allow growing"), "{e}");
    assert!(app.tags.patches().is_empty());
    app.dispatch(Action::SetAllowGrowth(true));
    bundles::import(&mut app.tags, &b, fit, &ImportOptions::default()).unwrap();
    let values: Vec<_> = fields(&app)["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["value"].clone())
        .collect();
    assert_eq!(values, [json!(7), json!(8), json!(9)]);
}

#[test]
fn exports_stay_out_of_git_checkouts() {
    let t = Temp::new("bundle-git");
    let (mut app, ..) = app(&t.0);
    let repo = t.0.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    app.dispatch(Action::TagExport {
        tags: vec![weap_id()],
        out: Some(repo.join("blaster.h2tag")),
        options: ExportOptions::default(),
    });
    assert!(app.last_tag_export.is_none());
    assert!(!repo.join("blaster.h2tag").exists());
    // With no path: under the data root.
    app.dispatch(Action::TagExport {
        tags: vec![weap_id()],
        out: None,
        options: ExportOptions::default(),
    });
    let (path, _) = app.last_tag_export.clone().expect("exported");
    assert!(path.starts_with(t.0.join("data").join("tag-bundles")), "{}", path.display());
    assert_eq!(
        path.file_name().unwrap(),
        "weap-objects.test.blaster.h2tag"
    );
}

#[test]
fn a_shared_cache_is_browsed_and_edited_beside_the_open_map() {
    let t = Temp::new("browse");
    let (mut app, ..) = app(&t.0);
    // A sibling of the loose map stands in for the disc's shared.map.
    std::fs::write(t.0.join("shared.map"), map()).unwrap();
    set(&mut app, "speed", json!(5.0));
    app.dispatch(Action::BrowseTags(Some("shared".into())));
    assert_eq!(app.browsing(), Some("shared"));
    let doc = app.shown_tags();
    assert_eq!(doc.tags().len(), 4);
    assert_eq!(doc.tag(weap_id()).unwrap().access, Access::Edit);
    assert_eq!(read_tag(doc, weap_id()).unwrap()["fields"]["speed"], json!(2.5));
    assert_eq!(app.title(), crate::brand::title(app.front_tab_name().as_deref()));
    // Selecting and writing work on the browsed map's own draft; the open
    // map's edit stays its own.
    tag(&mut app, TagAction::Select(weap_id()));
    assert_eq!(app.shown_tags().selected, Some(weap_id()));
    let a = set_field(app.shown_tags(), weap_id(), "speed", &json!(1.0)).unwrap();
    tag(&mut app, a);
    assert_eq!(read_tag(app.shown_tags(), weap_id()).unwrap()["fields"]["speed"], json!(1.0));
    assert_eq!(fields(&app)["speed"], json!(5.0));
    assert!(app.tool_dirty(ToolKind::Tags), "the browsed map's edit is unsaved");
    // Undo takes the browsed map's step.
    app.dispatch(Action::SetTool(ToolKind::Tags));
    app.dispatch(Action::Undo);
    assert_eq!(read_tag(app.shown_tags(), weap_id()).unwrap()["fields"]["speed"], json!(2.5));
    app.dispatch(Action::Redo);
    assert_eq!(read_tag(app.shown_tags(), weap_id()).unwrap()["fields"]["speed"], json!(1.0));
    // Exports read the browsed map.
    let out = t.0.join("shared-blaster.h2tag");
    app.dispatch(Action::TagExport {
        tags: vec![weap_id()],
        out: Some(out.clone()),
        options: ExportOptions::default(),
    });
    assert_eq!(bundles::read(&out).unwrap().origin.map, "shared");
    // Imports go to the open map only.
    app.dispatch(Action::TagImport {
        path: out.clone(),
        options: ImportOptions::default(),
    });
    assert!(app.last_tag_import.is_none());
    // Back to the open map, its edit intact; the browse is kept aside
    // with its unsaved edit.
    app.dispatch(Action::BrowseTags(None));
    assert_eq!(app.browsing(), None);
    assert_eq!(fields(&app)["speed"], json!(5.0));
    assert_eq!(app.browse_unsaved(), ["shared"]);
    // Picking the shared cache in the Maps list browses it in the Tags
    // tool, with no unsaved-changes prompt, and its draft is back.
    app.dispatch(Action::SetTool(ToolKind::Scenario));
    app.dispatch(Action::SelectMap("shared".into()));
    assert!(app.pending().is_none());
    assert_eq!(app.browsing(), Some("shared"));
    assert_eq!(app.tool, ToolKind::Tags);
    assert_eq!(app.loaded_map(), Some("example"));
    assert_eq!(fields(&app)["speed"], json!(5.0), "the open scenario keeps its edits");
    assert_eq!(read_tag(app.shown_tags(), weap_id()).unwrap()["fields"]["speed"], json!(1.0));
}

#[test]
fn resources_and_lookups_read_the_shown_document() {
    let t = Temp::new("resources");
    let (app, ..) = app(&t.0);
    let r = tag_api::resources(&app.tags, weap_id()).unwrap();
    assert_eq!(r["data"], json!([]));
    assert_eq!(r["raw"], json!([]));
    assert!(tag_api::resources(&app.tags, fixture::id(0)).is_err(), "no layout");
    let doc = &app.tags;
    let id = |v: serde_json::Value| tag_api::lookup(doc, &v);
    assert_eq!(id(json!("weap")), Ok(weap_id()));
    assert_eq!(id(json!("weap:objects\\test\\blaster")), Ok(weap_id()));
    assert_eq!(id(json!("objects\\test\\blaster")), Ok(weap_id()));
    assert_eq!(id(json!("objects\\test\\blaster.weap")), Ok(weap_id()));
    assert_eq!(id(json!(format!("{:#010x}", weap_id().0))), Ok(weap_id()));
    assert_eq!(id(json!(weap_id().0)), Ok(weap_id()));
    assert!(id(json!("nothing")).is_err());
    // The tree marks nothing away: the fixture has no raw data.
    assert_eq!(app.tags.homes(weap_id()).map(|h| h.away()), Some(0));
}

/// The invented weapon with a model reference, an hlmt and its render model.
pub(crate) fn placement_map() -> Vec<u8> {
    let mut b = map();
    let groups = fixture::INDEX + 32;
    let old_tags = groups + 4 * 12;
    let tags = groups + 6 * 12;
    b.copy_within(old_tags..old_tags + 4 * 16, tags);
    put(&mut b, fixture::INDEX + 4, 6);
    put(&mut b, fixture::INDEX + 8, 0x8000_0020 + 6 * 12);
    put(&mut b, fixture::INDEX + 24, 6);
    let names_size = u32::from_le_bytes(b[0x2c8..0x2cc].try_into().unwrap());
    let mut name_offset = names_size;
    for (slot, name) in [(4, &b"test_model\0"[..]), (5, &b"test_mesh\0"[..])] {
        put(&mut b, 0x900 + slot * 4, name_offset);
        let start = 0x980 + name_offset as usize;
        b[start..start + name.len()].copy_from_slice(name);
        name_offset += name.len() as u32;
    }
    put(&mut b, 0x2c0, 6);
    put(&mut b, 0x2c8, name_offset);
    for (slot, group, at, size) in [
        (4, FourCC(*b"hlmt"), 0x1300, 0x10),
        (5, FourCC(*b"mode"), 0x1400, 0x10),
    ] {
        let g = groups + slot * 12;
        put(&mut b, g, group.as_u32());
        put(&mut b, g + 4, u32::MAX);
        put(&mut b, g + 8, u32::MAX);
        let t = tags + slot * 16;
        put(&mut b, t, group.as_u32());
        put(&mut b, t + 4, fixture::id(slot as u32).0);
        put(&mut b, t + 8, META + at);
        put(&mut b, t + 12, size);
    }
    // Keep the fixture's weapon fields and put the model after the parts.
    put(&mut b, META_FILE + 0x1130, FourCC(*b"hlmt").as_u32());
    put(&mut b, META_FILE + 0x1134, fixture::id(4).0);
    put(&mut b, META_FILE + 0x1300, FourCC(*b"mode").as_u32());
    put(&mut b, META_FILE + 0x1304, fixture::id(5).0);
    // An ordinary reference back to the weapon exercises cycle handling.
    put(&mut b, META_FILE + 0x1400, FourCC(*b"weap").as_u32());
    put(&mut b, META_FILE + 0x1404, weap_id().0);
    b
}

pub(crate) fn placement_app(path: &Path) -> App {
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "\
group weap 0x38 align 4
  0x8 block 0xc align 4
    0x0 tagref
  0x30 tagref
group hlmt 0x8 align 4
  0x0 tagref
group mode 0x8 align 4
  0x0 tagref
",
        ).unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("placement fixture", "\
group weap 0x38
  0x0 f32 speed
  0x4 pad 4
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 u32 value
  0x10 pad 0x20
  0x30 tagref model groups=hlmt
group hlmt 0x8
  0x0 tagref render_model groups=mode
group mode 0x8
  0x0 tagref example_back_reference
").unwrap();
        Registry::build(&schema, &defs)
    });
    let (mut app, _, _) = app_on(path, placement_map());
    app.tags = TagDoc::new(registry);
    app.dispatch(Action::SetTool(ToolKind::Scenario));
    app.sync_tags();
    app
}

#[test]
fn scenario_undo_reaches_the_tag_edits_the_dirty_mark_counts() {
    let t = Temp::new("undo-other-stack");
    let (mut app, ..) = app(&t.0);
    set(&mut app, "speed", json!(4.0));
    assert!(app.session.is_dirty());
    // The Scenario tool's own stack is empty, yet Discard is offered.
    app.tool = ToolKind::Scenario;
    assert!(!app.session.can_undo());
    app.dispatch(Action::Undo);
    assert_eq!(fields(&app)["speed"], json!(2.5));
    assert!(!app.session.is_dirty());
    app.dispatch(Action::Redo);
    assert_eq!(fields(&app)["speed"], json!(4.0));
}

/// A level opened again reads its tags afresh: a wheel shot to bits before is
/// whole, though the model has the same id.
#[test]
fn a_model_shown_worn_is_new_when_its_level_is_opened_again() {
    use crate::app::model_damage::hit::Blow;
    let t = Temp::new("worn-reopened");
    let (mut app, path, _) = app(&t.0);
    app.sync_tags();
    let state = app.model_view.state_for(weap_id());
    state.blows.push(Blow::Left(0.25));
    state.overrides.insert("wheel".into(), Some("major".into()));
    // The same level still in front: nothing is forgotten.
    app.sync_tags();
    assert_eq!(app.model_view.state.blows.len(), 1);
    app.dispatch(Action::OpenSource(path));
    app.sync_tags();
    assert!(app.model_view.state.blows.is_empty());
    assert!(app.model_view.state.overrides.is_empty());
    assert!(app.model_view.state_for(weap_id()).blows.is_empty());
}

/// A block the map stores once and points two tags at (two shaders'
/// parameters): the weapon's parts list lies in tag 3's own bytes. An
/// edit of it through the weapon is refused by name and changes neither
/// tag, so no dirty mark, diff or patch is put on the other tag.
#[test]
fn an_edit_of_data_another_tag_holds_is_refused_and_changes_nothing() {
    let t = Temp::new("shared-block");
    let mut src = map();
    let w = META_FILE + 0x1100;
    let other = fixture::id(3);
    put(&mut src, w + 8, 1);
    put(&mut src, w + 0xc, META + 0x1200);
    let source = src.clone();
    let (mut app, _, _) = app_on(&t.0, src);
    let owner = app.tags.tag(other).unwrap().name.clone();
    let before = app.tags.read(other, META + 0x1200, 0xc).unwrap();

    let a = set_field(&app.tags, weap_id(), "parts[0].value", &json!(5)).unwrap();
    tag(&mut app, a);
    assert_eq!(app.tags.read(other, META + 0x1200, 0xc).unwrap(), before);
    assert!(!app.tags.is_changed(other));
    assert!(!app.tags.is_changed(weap_id()));
    let said = app.status().map(|s| s.text().to_owned()).unwrap_or_default();
    assert!(said.contains(&owner) && said.contains("shares"), "{said}");
    // The refusal changed no byte of either tag.
    assert_eq!(app.tags.read(weap_id(), META + 0x1200, 0xc).unwrap(), before);

    // Its owners name both tags; once the tab answers Edit both, the
    // write goes through and is both tags' change.
    let addr = crate::app::tag_api::addr(&app.tags, weap_id(), "parts[0].value").unwrap();
    let owners = app.tags.owners(weap_id(), addr.at, addr.len);
    assert_eq!(owners.tags, [weap_id(), other]);
    assert!(owners.shared());
    app.tags.allow_shared(weap_id());
    let a = set_field(&app.tags, weap_id(), "parts[0].value", &json!(5)).unwrap();
    tag(&mut app, a);
    assert_eq!(app.tags.read(other, META + 0x1208, 4).unwrap(), 5u32.to_le_bytes());
    assert!(app.tags.is_changed(other) && app.tags.is_changed(weap_id()));
    let records = app.tag_records(Some(weap_id()), false);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].owners, [weap_id(), other]);

    // Read back from a package it is there again, with nobody asked twice,
    // and the next edit by hand is asked about.
    let lines = crate::app::edit_lines::of_doc(&app.tags);
    let t2 = Temp::new("shared-block-2");
    let (mut fresh, _, _) = app_on(&t2.0, source);
    fresh.sync_tags();
    let failed: Vec<_> = lines.edits.iter().flat_map(|e| crate::app::edit_target::apply_edit(&mut fresh.tags, e)).collect();
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(fresh.tags.read(other, META + 0x1208, 4).unwrap(), 5u32.to_le_bytes());
    assert!(!fresh.tags.shares_allowed(weap_id()));
}

/// A payload once given room of its own (a longer one was tried first) and
/// saved short enough for the disc's: read back it is the tag's alone, not a
/// write into what another tag holds.
#[test]
fn a_saved_payload_another_tag_holds_is_the_tags_own() {
    let t = Temp::new("shared-payload");
    let mut src = map_at_end();
    let w = META_FILE + 0x1100;
    put(&mut src, w + 8, 2);
    put(&mut src, w + 0xc, META + 0x1200);
    let (mut app, _, _) = app_with_registry(&t.0, src, data_registry());
    app.dispatch(Action::SetAllowGrowth(true));
    app.sync_tags();
    let other = fixture::id(3);
    let before = app.tags.read(other, META + 0x1200, 4).unwrap();
    let e = ::workspace::TagEdit {
        tag: crate::app::edit_lines::tag_ref(&app.tags, weap_id()).unwrap(),
        was: None,
        block: Vec::new(),
        set: vec![::workspace::SetLine::from_json("curve#data", &json!("aabb")).unwrap()],
    };
    let failed = crate::app::edit_target::apply_edit(&mut app.tags, &e);
    assert!(failed.is_empty(), "{failed:?}");
    let (n, at) = app.tags.pair(weap_id(), WEAP + 8).unwrap();
    assert_eq!(app.tags.read(weap_id(), at, n).unwrap(), [0xaa, 0xbb]);
    assert_eq!(app.tags.read(other, META + 0x1200, 4).unwrap(), before);
    assert!(!app.tags.is_changed(other));
}

/// A checkpoint holds the tag's draft; restoring it is one undo step, so
/// one Undo takes the draft back to where it was before the restore.
#[test]
fn a_checkpoint_restore_is_one_undo_step() {
    let t = Temp::new("checkpoint");
    let (mut app, _, _) = app(&t.0);
    set(&mut app, "speed", json!(4.0));
    let c = app.checkpoint_add(weap_id(), "fast").unwrap();
    assert_eq!(c.name, "fast");
    assert_eq!(app.checkpoints().len(), 1);
    set(&mut app, "speed", json!(1.0));
    set(&mut app, "mode", json!("off"));
    let steps = app.tags.undo_len();
    assert!(app.checkpoint_restore(weap_id(), "fast").unwrap());
    assert_eq!(app.tags.undo_len(), steps + 1, "one step");
    assert_eq!(app.tags.read(weap_id(), WEAP, 4).unwrap(), 4.0f32.to_le_bytes());
    assert_eq!(app.tags.read(weap_id(), WEAP + 6, 2).unwrap(), 2u16.to_le_bytes(), "mode is the disc's again");
    app.dispatch(Action::Undo);
    assert_eq!(app.tags.read(weap_id(), WEAP, 4).unwrap(), 1.0f32.to_le_bytes());
    assert_eq!(app.tags.read(weap_id(), WEAP + 6, 2).unwrap(), 0u16.to_le_bytes());
    assert!(app.checkpoint_restore(weap_id(), "none").is_err());
}

/// The draft's lines say a payload, a flag with an unnamed bit, bytes no
/// field names, and a list's adds, moves and removes against Saved, and
/// put back on a fresh document they make the same bytes.
#[test]
fn the_drafts_lines_rebuild_its_bytes() {
    use crate::app::edit_lines;
    let t = Temp::new("draft-lines");
    let (mut app, _, src) = app_with_registry(&t.0, map_at_end(), partial_registry());
    app.dispatch(Action::SetAllowGrowth(true));
    set(&mut app, "flags", json!(["loud", "bit2"]));
    let raw = crate::fields::write_action(weap_id(), WEAP + 6, vec![5, 0], "+0x6");
    app.dispatch(raw);
    app.dispatch(Action::Tag(TagAction::Seal));
    let (at, _, f) = crate::app::tag_api::resolve(&app.tags, weap_id(), "parts").unwrap();
    let tags::registry::Kind::Block(child) = &f.kind else { panic!("parts is a list") };
    let pair = at + f.offset;
    app.tags.move_element(weap_id(), pair, child, 0, 1, "parts").unwrap();
    app.run_map_tag(TagAction::Block { tag: weap_id(), pair, layout: child.clone(), op: crate::app::BlockOp::Add });
    set(&mut app, "parts[2].value", json!(5));
    app.run_map_tag(TagAction::Block { tag: weap_id(), pair, layout: child.clone(), op: crate::app::BlockOp::Remove(0) });

    let lines = edit_lines::of_doc(&app.tags);
    assert!(lines.skipped.is_empty(), "{:?}", lines.skipped);
    let e = &lines.edits[0];
    let ops: Vec<_> = e.block.iter().map(|b| (b.op, b.index, b.to)).collect();
    use ::workspace::Op;
    // Saved [7, 9]; the draft [7, new]: 9 removed, one added.
    assert_eq!(ops, [(Op::Remove, Some(1), None), (Op::Add, None, None)], "{e:?}");
    let paths: Vec<&str> = e.set.iter().map(|l| l.path.as_str()).collect();
    assert!(paths.contains(&"flags") && paths.contains(&"+0x6") && paths.contains(&"parts[1].value"), "{paths:?}");
    let flags = e.set.iter().find(|l| l.path == "flags").unwrap();
    assert_eq!(serde_json::to_value(&flags.value).unwrap(), json!(["loud", "bit2"]));
    assert!(flags.from.is_some(), "the disc's flags guard the line");
    let unnamed = e.set.iter().find(|l| l.path == "+0x6").unwrap();
    assert_eq!(unnamed.value.as_str(), Some("0500"));
    let want = app.tags.read(weap_id(), WEAP, 0x40).unwrap();
    let want_parts = {
        let (n, first) = app.tags.block(weap_id(), pair, child).unwrap();
        (n, app.tags.read(weap_id(), first, n * child.size).unwrap())
    };

    // A fresh document of the same map, the lines applied: the same bytes.
    let t2 = Temp::new("draft-lines-2");
    let (mut fresh, _, _) = app_with_registry(&t2.0, src, partial_registry());
    fresh.dispatch(Action::SetAllowGrowth(true));
    fresh.sync_tags();
    let failed = crate::app::edit_target::apply_edit(&mut fresh.tags, e);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(fresh.tags.read(weap_id(), WEAP, 8).unwrap(), want[..8]);
    let (n, first) = fresh.tags.block(weap_id(), pair, child).unwrap();
    assert_eq!((n, fresh.tags.read(weap_id(), first, n * child.size).unwrap()), want_parts);
}

/// Cache storage nobody may write is in a new entry's lines only when it is
/// not blank, and a package that says it is read back.
#[test]
fn a_new_entrys_reserved_storage_is_read_back() {
    use crate::app::edit_lines;
    let registry = || {
        static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
        R.get_or_init(|| {
            let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n").unwrap();
            let mut defs = tags::defs::Defs::default();
            defs.parse_into("test", "group weap 0x10\n  0x0 unknown 0x8\n  0x8 block parts 0xc align 4\n    0x0 u32[2] cache reserved=1\n    0x8 u32 value\n").unwrap();
            Registry::build(&schema, &defs)
        })
    };
    let t = Temp::new("reserved-lines");
    let (mut app, _, src) = app_with_registry(&t.0, map_at_end(), registry());
    app.dispatch(Action::SetAllowGrowth(true));
    let (at, _, f) = crate::app::tag_api::resolve(&app.tags, weap_id(), "parts").unwrap();
    let tags::registry::Kind::Block(child) = &f.kind else { panic!("parts is a list") };
    let pair = at + f.offset;
    // One blank, and one that is a copy with what its source has there.
    app.run_map_tag(TagAction::Block { tag: weap_id(), pair, layout: child.clone(), op: crate::app::BlockOp::Add });
    app.run_map_tag(TagAction::Block { tag: weap_id(), pair, layout: child.clone(), op: crate::app::BlockOp::Duplicate(0) });
    let read = |doc: &crate::app::tag_doc::TagDoc| {
        let (n, first) = doc.block(weap_id(), pair, child).unwrap();
        (n, doc.read(weap_id(), first, n * child.size).unwrap())
    };
    let want = read(&app.tags);

    let lines = edit_lines::of_doc(&app.tags);
    assert!(lines.skipped.is_empty(), "{:?}", lines.skipped);
    let e = &lines.edits[0];
    let kept: Vec<&str> = e.set.iter().map(|l| l.path.as_str()).filter(|p| p.ends_with("cache")).collect();
    assert_eq!(kept, ["parts[1].cache"], "the copy's alone");
    let t2 = Temp::new("reserved-lines-2");
    let (mut fresh, _, _) = app_with_registry(&t2.0, src, registry());
    fresh.dispatch(Action::SetAllowGrowth(true));
    fresh.sync_tags();
    let failed = crate::app::edit_target::apply_edit(&mut fresh.tags, e);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(read(&fresh.tags), want);
    // A hand still may not.
    let own = crate::app::tag_api::set_field(&fresh.tags, weap_id(), "parts[0].cache", &json!([1, 2]));
    assert!(own.is_err_and(|why| why.contains("Reserved")));
}

/// A curve's payload is a `#data` line guarded by the disc payload's hash.
#[test]
fn a_payload_edit_is_a_data_line() {
    use crate::app::edit_lines;
    let t = Temp::new("draft-data");
    let (mut app, _, _) = app_with_registry(&t.0, map(), data_registry());
    let before = app.tags.read(weap_id(), PARTS, 2).unwrap();
    app.dispatch(crate::fields::write_action(weap_id(), PARTS, vec![0xaa, 0xbb], "curve"));
    app.dispatch(Action::Tag(TagAction::Seal));
    let lines = edit_lines::of_doc(&app.tags);
    assert!(lines.skipped.is_empty(), "{:?}", lines.skipped);
    let l = &lines.edits[0].set[0];
    assert_eq!(l.path, "curve#data");
    // The pair says two bytes: the payload is those two, the guard the
    // hash of the disc's two.
    assert_eq!(::workspace::hex_bytes(&l.value).unwrap(), [0xaa, 0xbb]);
    let disc = content_hash::Sha256::of(&before).to_string();
    assert_eq!(l.from.as_ref().and_then(|v| v.as_str()), Some(disc.as_str()));
    let item = &lines.items[0];
    assert_eq!(item.addr.path.as_str(), "curve#data");
    assert_eq!(item.addr.at, PARTS);
}

/// The weapon with a data reference `curve` where its parts list is.
fn data_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0x1 align 1\n",
        )
        .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 data curve
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// The weapon with two fields named `flags`: the embedded `base` layer's
/// at +0x4 and the weapon's own at +0x8 (as Object's and Item's are in a
/// retail weapon).
fn two_flags_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup weap 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
struct base 0x8
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
group weap 0x10
  0x0 struct base base
  0x8 flags32 flags bits=_|_|unaffected_by_gravity
  0xc u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// A name two fields share addresses neither: `flags` is refused with
/// both offsets, never resolved to the first (another field), and every
/// row's path, read key and edit names its own field by offset.
#[test]
fn a_field_name_two_fields_share_addresses_neither() {
    let t = Temp::new("two-flags");
    let (mut app, _, _) = app_with_registry(&t.0, map(), two_flags_registry());
    let id = weap_id();
    let why = set_field(&app.tags, id, "flags", &json!(["unaffected_by_gravity"])).unwrap_err();
    assert!(why.contains("+0x4") && why.contains("+0x8"), "{why}");
    assert!(tag_api::resolve(&app.tags, id, "flags").is_err());

    let layout = app.tags.layout(id).unwrap().clone();
    let own = layout.field_at(0x8).unwrap();
    let base = layout.field_at(0x4).unwrap();
    assert_eq!(tag_api::step_name(&layout, own), "+0x8");
    assert_eq!(tag_api::step_name(&layout, base), "+0x4");
    assert_eq!(tag_api::step_name(&layout, layout.field_at(0x0).unwrap()), "speed");
    let f = fields(&app);
    assert!(f.get("flags").is_none() && f.get("+0x4").is_some() && f.get("+0x8").is_some(), "{f}");

    let before = app.tags.read(id, WEAP + 4, 2).unwrap();
    set(&mut app, "+0x8", json!(["unaffected_by_gravity"]));
    assert_eq!(app.tags.read(id, WEAP + 4, 2).unwrap(), before, "the other flags field is untouched");
    assert_eq!(fields(&app)["+0x8"], json!(["unaffected_by_gravity"]));
}

/// Starting a New line on a sound sets its voice up, and the setup's
/// dataset reads every map of the source through the Tags tool
/// (`voices::AppLines`). The map shown before comes back whole: the tag a
/// page has open stays selected and loaded, browsed map or open one.
#[test]
fn starting_a_new_line_leaves_the_documents_tag_selected_and_loaded() {
    let t = Temp::new("new-line-keeps");
    let (mut app, ..) = app(&t.0);
    std::fs::write(t.0.join("shared.map"), map()).unwrap();
    app.maps = vec!["example".into(), "shared".into()];
    let run_setup = |app: &mut App| {
        let id = app.new_line_start(Some(r"sound\dialog\multiplayer\games\names\assault"), None, "", "").unwrap();
        let character = app.voices.new_lines.draft(id).and_then(|d| d.character.clone()).expect("a voice");
        app.new_line_setup(&character, true, None).unwrap();
        // Queued, then the dataset read over the maps.
        app.poll_new_lines();
        app.poll_new_lines();
    };
    // A browsed map's tag.
    app.dispatch(Action::BrowseTags(Some("shared".into())));
    tag(&mut app, TagAction::Select(weap_id()));
    run_setup(&mut app);
    assert_eq!(app.browsing(), Some("shared"));
    assert_eq!(app.shown_tags().selected, Some(weap_id()));
    assert!(app.shown_tags().tag(weap_id()).is_some(), "the tag is loaded");
    // The open map's tag.
    app.dispatch(Action::BrowseTags(None));
    tag(&mut app, TagAction::Select(weap_id()));
    run_setup(&mut app);
    assert_eq!(app.browsing(), None);
    assert_eq!(app.shown_tags().selected, Some(weap_id()));
    assert_eq!(read_tag(app.shown_tags(), weap_id()).unwrap()["fields"]["speed"], json!(2.5));
}

/// The weapon with parts that each hold a list, as a model's looks do.
fn sharing_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "sharing",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4
    0x0 block bones 0x4 align 4
      0x0 u32 bone
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// Two elements the disc points at one list, as it does for looks that are
/// alike: the one edited has a list of its own first, and one Undo puts both
/// back on the one they shared.
#[test]
fn an_element_that_shares_a_list_has_its_own_before_an_edit() {
    let t = Temp::new("own-lists");
    let mut src = map_at_end();
    let p = META_FILE + 0x1110;
    let shared = PARTS + 0x18;
    for (at, value) in [(p, 7), (p + 0xc, 9)] {
        put(&mut src, at, 2);
        put(&mut src, at + 4, shared);
        put(&mut src, at + 8, value);
    }
    put(&mut src, p + 0x18, 3);
    put(&mut src, p + 0x1c, 4);
    let (mut app, ..) = app_with_registry(&t.0, src, sharing_registry());
    let bones = |app: &App| {
        let f = fields(app);
        [0usize, 1].map(|i| [0usize, 1].map(|j| f["parts"][i]["bones"][j]["bone"].as_u64().unwrap()))
    };
    assert_eq!(bones(&app), [[3, 4], [3, 4]]);

    // A full block that may not grow has no room for a copy: said, not done.
    assert!(app.tags.own_lists(weap_id(), "parts[1].bones[0].bone").is_err());
    assert_eq!(app.tags.undo_len(), 0);

    app.dispatch(Action::SetAllowGrowth(true));
    let mark = app.tags.undo_len();
    assert_eq!(app.tags.own_lists(weap_id(), "parts[1].bones[0].bone"), Ok(1), "the parts are the tag's alone");
    set(&mut app, "parts[1].bones[0].bone", json!(8));
    app.tags.squash(mark, "one look".into());
    assert_eq!(bones(&app), [[3, 4], [8, 4]]);
    assert_eq!(app.tags.own_lists(weap_id(), "parts[1].bones[1].bone"), Ok(0), "it has its own already");

    // What is saved is the one value, by the path it was edited at.
    let edit = crate::app::edit_lines::of_tag(&app.tags, weap_id()).unwrap();
    assert!(edit.block.is_empty(), "{:?}", edit.block);
    let paths: Vec<&str> = edit.set.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(paths, ["parts[1].bones[0].bone"]);

    app.dispatch(Action::Undo);
    assert_eq!(bones(&app), [[3, 4], [3, 4]]);
    assert!(!app.tags.is_changed(weap_id()));
    app.dispatch(Action::Redo);
    assert_eq!(bones(&app), [[3, 4], [8, 4]]);
}
