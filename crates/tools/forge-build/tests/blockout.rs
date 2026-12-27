//! Block-out pieces materialised on content-kit's block-out invented map
//! (docs/extensions/forge/forge-blockout.md, "Materialising" and "The cut order").
//! Every definition, map and shader here is invented.
use std::io::Cursor;

use content_kit::blockout::fixture::{ROCK_SHADER, fixture};
use forge_build::{Built, Error, KIT_RECIPE, VERSIONS, base_print, blockout, build};
use forge_doc::record::ForgeRecord;
use forge_doc::{
    Area, BlockKind, Edit, Endpoint, EntryOp, F32, FORMAT, FieldWrite, Forge, ForgeDoc, MapRef,
    MarkerArea, Op, OpId, Placement, Property, Recipe, Refusal, Sha256, Value, piece_value,
};
use forge_shapes::{Material, Materials, PieceDef, STARTER, Shape, TagKey};
use map::{FourCC, Map, TagQuery};
use scenario_edit::{MapSource, Scenario};

fn source() -> MapSource {
    let mut source = MapSource::file("invented/yard.map");
    source.bytes = Some(fixture().into());
    source
}

fn doc(source: &MapSource, ops: Vec<Op>) -> ForgeDoc {
    let mut doc = ForgeDoc {
        format: FORMAT,
        builder: VERSIONS,
        base: MapRef {
            map: "yard".into(),
            sha256: Sha256::of(source.bytes.as_deref().unwrap()),
        },
        sources: vec![],
        title: "Block-out".into(),
        author: "Editor".into(),
        description: String::new(),
        recipes: vec![],
        imports: vec![],
        ops,
        expect: None,
        waves: None,
    };
    doc.format = doc.required_format();
    doc
}

fn materialise(doc: &ForgeDoc, source: &MapSource) -> Result<Built, Error> {
    build(doc, |name| (name == "yard").then(|| source.clone()))
}

/// A crate of the piece tag (op `id`) and its definition (op `id + 1`).
fn piece(id: u32, def: PieceDef) -> [Op; 2] {
    [
        Op {
            id: OpId(id),
            edit: Edit::Placement(Placement::Add {
                block: BlockKind::Crates,
                like: None,
                fields: vec![FieldWrite {
                    field: "palette index".into(),
                    value: piece_value(),
                }],
            }),
        },
        Op {
            id: OpId(id + 1),
            edit: Edit::Forge(Forge::Piece {
                target: Endpoint::Added(OpId(id)),
                def,
            }),
        },
    ]
}

/// A block of a size the starter set does not have.
fn block() -> PieceDef {
    PieceDef::dev(Shape::Block, [96, 96, 96], 0)
}

fn ramp() -> PieceDef {
    PieceDef::dev(Shape::Ramp, [192, 128, 64], 0)
}

fn painted(path: &str) -> PieceDef {
    PieceDef {
        materials: Materials::All(Material::Map(TagKey::shader(path))),
        ..block()
    }
}

#[test]
fn three_pieces_of_two_definitions_add_two_tag_sets_and_take_their_rows() {
    let source = source();
    let ops = [piece(1, block()), piece(3, ramp()), piece(5, block())].concat();
    let doc = doc(&source, ops);
    let first = materialise(&doc, &source).unwrap();
    let second = materialise(&doc, &source).unwrap();
    assert_eq!(first.map_bytes(), second.map_bytes());
    assert_eq!(first.manifest(), second.manifest());

    let report = first.blockout.as_ref().expect("a document with pieces");
    let mut names = [block().name(), ramp().name()];
    names.sort();
    let rows: Vec<(&str, u32)> = report
        .rows
        .iter()
        .map(|r| (r.name.as_str(), r.row))
        .collect();
    assert_eq!(rows, [(names[0].as_str(), 0), (names[1].as_str(), 1)]);
    assert!(report.rows.iter().all(|r| !r.starter));

    let mut map = Map::from_reader(Cursor::new(first.map_bytes())).unwrap();
    let crates = map
        .tags()
        .iter()
        .filter(|t| t.group == FourCC(*b"bloc"))
        .count();
    assert_eq!(crates, 2);
    let tag_of = |map: &Map<_>, def: &PieceDef| {
        map.tag(TagQuery::NameInGroup(&def.tag_path(), FourCC(*b"bloc")))
            .unwrap()
            .id
    };
    let (block_tag, ramp_tag) = (tag_of(&map, &block()), tag_of(&map, &ramp()));
    let scenario = Scenario::read(&mut map).unwrap();
    let palette = &scenario.block(BlockKind::Crates).palette;
    assert_eq!(palette.len(), 2);
    let row_of = |def: &PieceDef| report.palette_rows()[&def.name()] as usize;
    assert_eq!(palette[row_of(&block())].id, block_tag);
    assert_eq!(palette[row_of(&ramp())].id, ramp_tag);
    let placed: Vec<Option<i64>> = (0..3)
        .map(|i| {
            scenario
                .get(BlockKind::Crates, i, "palette index")
                .unwrap()
                .as_int()
        })
        .collect();
    let (b, r) = (row_of(&block()) as i64, row_of(&ramp()) as i64);
    assert_eq!(placed, [Some(b), Some(r), Some(b)]);
}

const FLAGS: BlockKind = BlockKind::NetgameFlags;

/// A new netgame flag of `kind` at `x`.
fn flag(id: u32, kind: i64, x: f32) -> Op {
    let at = [x, 0.0, 1.0].map(|v| F32::new(v).unwrap());
    Op {
        id: OpId(id),
        edit: Edit::Placement(Placement::Add {
            block: FLAGS,
            like: None,
            fields: vec![
                FieldWrite { field: "type".into(), value: Value::Int(kind) },
                FieldWrite { field: "position".into(), value: Value::Vec3(at) },
            ],
        }),
    }
}

fn entry(id: u32, edit: EntryOp) -> Op {
    Op { id: OpId(id), edit: Edit::Entry(edit) }
}

fn area(id: u32, target: Endpoint, radius: Option<f32>) -> Op {
    let area = radius.map(|r| Area::try_from(&MarkerArea::radius(r)).unwrap());
    entry(id, EntryOp::Area { target, area })
}

/// The yard as Forge built it before: five flags, a teleporter that is
/// shown and four hills with areas of 1 to 4 units, and two item spawners,
/// one with spare clips and one held back. The areas and the Forge record
/// follow it in its file.
fn saved_yard() -> MapSource {
    let mut ops = vec![flag(1, 7, 0.0)];
    for hill in 1..5u32 {
        ops.push(flag(hill * 2, 10 + i64::from(hill), hill as f32));
        ops.push(area(hill * 2 + 1, Endpoint::Added(OpId(hill * 2)), Some(hill as f32)));
    }
    for (id, property) in [(20, Property::SpareClips(Some(3))), (22, Property::PlaceAtStart(Some(false)))] {
        ops.push(Op {
            id: OpId(id),
            edit: Edit::Placement(Placement::Add { block: BlockKind::NetgameEquipment, like: None, fields: vec![] }),
        });
        ops.push(entry(id + 1, EntryOp::Property { target: Endpoint::Added(OpId(id)), property }));
    }
    let bare = source();
    let built = materialise(&doc(&bare, ops), &bare).unwrap();
    let mut saved = bare;
    saved.bytes = Some(built.map_bytes().into());
    saved
}

/// The netgame flag `index` of `source`'s own map, by its print.
fn own_flag(source: &MapSource, index: u32) -> Endpoint {
    let mut map = source.open().unwrap();
    let scenario = Scenario::read(&mut map).unwrap();
    Endpoint::Base {
        block: FLAGS,
        index,
        print: Some(base_print(&map, &scenario, FLAGS, index).unwrap()),
    }
}

/// Each row of the areas record: the flag, where it is, its area and
/// whether it shows.
fn areas_of(file: &[u8]) -> Vec<(u32, f32, Option<MarkerArea>, bool)> {
    let rows = game_markers::record::read_tail(&mut Cursor::new(file)).unwrap().unwrap();
    rows.into_iter().map(|r| (r.index, r.at[0], r.area, r.show)).collect()
}

fn forge_of(file: &[u8]) -> ForgeRecord {
    ForgeRecord::read_tail(&mut Cursor::new(file)).unwrap().unwrap()
}

/// Pieces and the kit go into a map that has areas and a Forge record after
/// it, and both are after the built map: the base's, with what the document
/// says over them.
#[test]
fn pieces_go_into_a_map_with_areas_and_the_maps_own_are_still_there() {
    let saved = saved_yard();
    let r = |r| Some(MarkerArea::radius(r));
    let before = areas_of(saved.bytes.as_deref().unwrap());
    let hill = |i: u32| (i, i as f32, r(i as f32), true);
    assert_eq!(before, [(0, 0.0, None, true), hill(1), hill(2), hill(3), hill(4)]);

    for kit in [false, true] {
        let make = |ops: Vec<Op>| {
            let mut doc = doc(&saved, ops);
            if kit {
                doc.recipes.push(Recipe::Generate { generator: KIT_RECIPE.into(), parameters: vec![] });
            }
            materialise(&doc, &saved)
        };
        // The document says nothing of the flags.
        let built = make([piece(1, block()), piece(3, ramp())].concat()).unwrap();
        assert_eq!(areas_of(built.map_bytes()), before);
        let forge = forge_of(built.map_bytes());
        assert_eq!(forge.spare_clips, [(0, 3)].into());
        assert_eq!(forge.held_back, [1].into());
        // With no tag tree a kit has none of the bodies, and says so there.
        assert_eq!(forge.bodies_refused.len(), if kit { 3 } else { 0 });

        let rows = built.blockout.as_ref().unwrap().palette_rows();
        let mut map = Map::from_reader(Cursor::new(built.map_bytes())).unwrap();
        let scenario = Scenario::read(&mut map).unwrap();
        for (i, def) in [block(), ramp()].iter().enumerate() {
            let tag = map.tag(TagQuery::NameInGroup(&def.tag_path(), FourCC(*b"bloc"))).unwrap().id;
            let row = rows[&def.name()];
            assert_eq!(scenario.block(BlockKind::Crates).palette[row as usize].id, tag);
            let placed = scenario.get(BlockKind::Crates, i, "palette index").unwrap().as_int();
            assert_eq!(placed, Some(i64::from(row)));
        }

        // The document's area on the first hill wins, the second's is
        // cleared, and the teleporter goes: the last hill takes its row.
        let own = |i| own_flag(&saved, i);
        let mut ops = piece(1, block()).to_vec();
        ops.extend([
            area(3, own(1), Some(7.0)),
            area(4, own(2), Some(8.0)),
            area(5, own(2), None),
            entry(6, EntryOp::Remove { target: own(0) }),
        ]);
        let built = make(ops).unwrap();
        assert_eq!(
            areas_of(built.map_bytes()),
            [(0, 4.0, r(4.0), true), (1, 1.0, r(7.0), true), (2, 2.0, None, true), (3, 3.0, r(3.0), true)]
        );

        // Two more flags make corners of the third hill, which has an area
        // of the base map's: the document cannot have seen the clash.
        match make(vec![flag(1, 13, 5.0), flag(2, 13, 6.0)]) {
            Err(Error::Document(Refusal::Area(why))) => assert!(why.contains("flag 3"), "{why}"),
            Err(other) => panic!("refused otherwise: {other}"),
            Ok(_) => panic!("built a hill with corners and an area"),
        }
    }
}

/// A base whose records do not read is refused: a build that dropped them
/// would lose the map's areas unseen.
#[test]
fn a_map_whose_areas_do_not_read_is_refused() {
    let mut saved = saved_yard();
    let mut bytes = saved.bytes.as_deref().unwrap().to_vec();
    // A byte of the last record, before its checksum and trailer.
    let at = bytes.len() - 16;
    bytes[at] ^= 0xff;
    saved.bytes = Some(bytes.into());
    match materialise(&doc(&saved, piece(1, block()).to_vec()), &saved) {
        Err(Error::Tail(why)) => assert!(why.contains("areas"), "{why}"),
        Err(other) => panic!("refused otherwise: {other}"),
        Ok(_) => panic!("built over areas that do not read"),
    }
}

#[test]
fn a_map_shader_the_base_lacks_is_refused_by_name() {
    let source = source();
    let absent = r"invented\shaders\absent";
    let doc_absent = doc(&source, piece(1, painted(absent)).to_vec());
    match materialise(&doc_absent, &source) {
        Err(Error::Piece(reason)) => {
            assert!(reason.contains(absent), "{reason}");
            assert!(reason.contains(&painted(absent).name()), "{reason}");
        }
        Err(other) => panic!("refused otherwise: {other}"),
        Ok(_) => panic!("built a piece whose shader the base lacks"),
    }
    let doc_rock = doc(&source, piece(1, painted(ROCK_SHADER)).to_vec());
    let built = materialise(&doc_rock, &source).unwrap();
    assert_eq!(built.blockout.unwrap().rows.len(), 1);
}

#[test]
fn with_headroom_set_low_the_kit_cuts_in_the_pages_order() {
    let base = fixture();
    let needed = [block()];
    let free = blockout::install(&base, &needed, true, u64::MAX)
        .unwrap()
        .report;
    assert!(free.cut.is_empty() && !free.dev_set_cut);
    assert_eq!(free.rows.len(), 2 + STARTER.len());
    assert!(free.dev_set.tag_memory > 0);
    let starters: Vec<String> = free.rows[1..].iter().map(|r| r.name.clone()).collect();

    // Room for the dev set, the block and the first two of the starter
    // set: the rest is cut from the last.
    let keep = 2;
    let room = free.dev_set.tag_memory
        + free.rows[..1 + keep]
            .iter()
            .map(|r| r.cost.tag_memory)
            .sum::<u64>()
        + blockout::palette_bytes(free.base_rows, 1 + keep);
    let tight = blockout::install(&base, &needed, true, room)
        .unwrap()
        .report;
    let cut: Vec<String> = starters[keep..].iter().rev().cloned().collect();
    assert_eq!(tight.cut, cut);
    assert_eq!(tight.rows, free.rows[..1 + keep]);
    assert_eq!(tight.dev_set, free.dev_set);
    assert!(!tight.dev_set_cut);
    assert_eq!(tight.tag_memory, room);

    // Room for nothing: the block is refused with its cost, the dev set
    // its plates need included.
    let alone = blockout::install(&base, &needed, false, u64::MAX)
        .unwrap()
        .report;
    let cost = alone.rows[0].cost;
    match blockout::install(&base, &needed, true, 100) {
        Err(Error::PieceCost(refused)) => {
            assert_eq!(refused.name, block().name());
            assert_eq!(refused.cost, cost);
            assert_eq!(refused.headroom, 100);
            assert!(refused.dev);
            let sentence = Error::PieceCost(refused).to_string();
            assert!(sentence.contains(&block().name()), "{sentence}");
            assert!(
                sentence.contains(&format!("{} B of tag memory", cost.tag_memory)),
                "{sentence}"
            );
        }
        Err(other) => panic!("refused otherwise: {other}"),
        Ok(_) => panic!("fitted into 100 bytes"),
    }
}

#[test]
fn a_barrier_alone_lets_the_kit_cut_its_dev_set() {
    let base = fixture();
    let barrier = PieceDef {
        materials: Materials::All(Material::Clip),
        ..block()
    };
    let needed = [barrier];
    let alone = blockout::install(&base, &needed, false, u64::MAX)
        .unwrap()
        .report;
    let room = alone.tag_memory;
    let report = blockout::install(&base, &needed, true, room)
        .unwrap()
        .report;
    assert!(report.dev_set_cut);
    assert_eq!(report.cut.len(), STARTER.len() + 1);
    assert_eq!(report.rows, alone.rows);
}
