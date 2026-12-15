use super::*;

fn g(name: &str) -> FourCC {
    FourCC(name.as_bytes().try_into().unwrap())
}

/// An invented group: a 0x20-byte root with a string, a datum, a raw pointer
/// and its size, and a block of 0x8-byte elements holding a tag reference.
const XBOX: &str = "\
group test 0x20 align 4
  0x0 string
  0x4 datum
  0x8 block 0x8 align 4
    0x0 tagref
  0x10 raw
  0x14 size 0x10
";

/// Vista: the root moves its last 0x18 bytes up by 4, drops the string and
/// adds one; the child grows by 8 at the front. MCC: the root grows again.
const EDITS_INVENTED: &str = "\
# a comment
edit vista test root 0x20 -> 0x28
  copy 0x4 0x14 -> 0x8
  0x4 string
  0x20 block 0x4 align 4
    0x0 datum
edit vista test 0x8 0x8 -> 0x10
  copy 0x0 0x8 -> 0x8
  0x0 tagref
edit mcc test root 0x28 -> 0x30
  copy 0x0 0x28 -> 0x8
replace vista repl 0x10 align 4
  0x0 tagref
  0x8 block 0x4 align 4
    0x0 string
";

#[test]
fn parser_round_trips() {
    let table = Table::parse(EDITS_INVENTED).unwrap();
    assert_eq!(table.edits.len(), 3);
    assert_eq!(table.replaces.len(), 1);
    let again = Table::parse(&table.to_text()).unwrap();
    assert_eq!(again, table);

    let root = &table.edits[0];
    assert_eq!((root.kind, root.group, root.path.as_slice()), (VistaMccKind::Vista, g("test"), &[][..]));
    assert_eq!((root.from, root.to), (0x20, 0x28));
    assert_eq!(root.spans, vec![Span { src: 4, len: 0x14, dst: 8 }]);
    assert_eq!(root.fields.get(&4), Some(&Field::StringId));
    assert_eq!(table.edits[1].path, vec![8]);
}

#[test]
fn the_real_table_round_trips() {
    let table = Table::builtin();
    assert_eq!(&Table::parse(&table.to_text()).unwrap(), table);
}

#[test]
fn parser_refuses_bad_spans() {
    let past_source = "edit vista test root 0x8 -> 0x10\n  copy 0x4 0x8 -> 0x0\n";
    assert!(Table::parse(past_source).is_err());
    let past_new = "edit vista test root 0x10 -> 0x8\n  copy 0x0 0x4 -> 0x6\n";
    assert!(Table::parse(past_new).is_err());
    let overlap = "edit vista test root 0x10 -> 0x10\n  copy 0x0 0x8 -> 0x0\n  copy 0x4 0x4 -> 0x8\n";
    assert!(Table::parse(overlap).is_err());
    let field_past = "edit vista test root 0x8 -> 0x8\n  0x4 tagref\n";
    assert!(Table::parse(field_past).is_err());
}

#[test]
fn spans_move_fields() {
    let xbox = Schema::parse(XBOX).unwrap();
    let table = Table::parse(EDITS_INVENTED).unwrap();

    let (vista, unplaced) = layered(&xbox, &table, VistaMccKind::Vista).unwrap();
    assert!(unplaced.is_empty());
    let root = &vista.groups[&g("test")];
    assert_eq!(root.size, 0x28);
    // The string at 0 is in no span: dropped; the added one is at 4.
    assert_eq!(root.fields.get(&0), None);
    assert_eq!(root.fields.get(&4), Some(&Field::StringId));
    assert_eq!(root.fields.get(&8), Some(&Field::TagId));
    // The raw size follows its pointer.
    assert_eq!(root.fields.get(&0x14), Some(&Field::Raw));
    assert_eq!(root.fields.get(&0x18), Some(&Field::RawSize(0x14)));
    // The child was edited first, at its source path, then moved.
    let Some(Field::Block(child)) = root.fields.get(&0xc) else {
        panic!("child block moved to 0xc");
    };
    assert_eq!(child.size, 0x10);
    assert_eq!(child.fields.get(&0), Some(&Field::TagRef));
    assert_eq!(child.fields.get(&8), Some(&Field::TagRef));
    assert!(matches!(root.fields.get(&0x20), Some(Field::Block(b)) if b.size == 4));
    // The replaced group is the given layout.
    assert_eq!(vista.groups[&g("repl")].size, 0x10);

    // MCC applies Vista's entries, then its own, on Vista offsets.
    let (mcc, _) = layered(&xbox, &table, VistaMccKind::Mcc).unwrap();
    let root = &mcc.groups[&g("test")];
    assert_eq!(root.size, 0x30);
    assert_eq!(root.fields.get(&0xc), Some(&Field::StringId));
    assert!(matches!(root.fields.get(&0x14), Some(Field::Block(b)) if b.size == 0x10));
    assert_eq!(root.fields.get(&0x20), Some(&Field::RawSize(0x1c)));
}

#[test]
fn an_edit_for_a_missing_block_is_unplaced() {
    let xbox = Schema::parse(XBOX).unwrap();
    let table = Table::parse("edit vista test 0x18 0x4 -> 0x8\n  copy 0x0 0x4 -> 0x0\n").unwrap();
    let (vista, unplaced) = layered(&xbox, &table, VistaMccKind::Vista).unwrap();
    assert_eq!(unplaced.len(), 1);
    assert_eq!(vista, xbox);
}

#[test]
fn a_size_mismatch_is_an_error() {
    let xbox = Schema::parse(XBOX).unwrap();
    let table = Table::parse("edit vista test root 0x24 -> 0x28\n  copy 0x0 0x20 -> 0x0\n").unwrap();
    assert!(layered(&xbox, &table, VistaMccKind::Vista).is_err());
}

/// Deterministic filler bytes.
fn bytes(n: u32, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

fn round_trip(edit: &Edit, seed: u32) {
    let src = bytes(edit.from, seed);
    let new = convert_element(edit, &src);
    assert_eq!(new.len(), edit.to as usize);
    let back = revert_element(edit, &new);
    assert_eq!(back.len(), edit.from as usize);
    let mut covered = vec![false; edit.from as usize];
    for s in &edit.spans {
        let (a, b, n) = (s.src as usize, s.dst as usize, s.len as usize);
        assert_eq!(new[b..b + n], src[a..a + n]);
        covered[a..a + n].iter_mut().for_each(|c| *c = true);
    }
    for (i, c) in covered.iter().enumerate() {
        let want = if *c { src[i] } else { 0 };
        assert_eq!(back[i], want, "{} {:?} byte {i:#x}", hex_fourcc(edit.group), edit.path);
    }
}

#[test]
fn convert_then_revert_restores_the_copied_bytes() {
    let table = Table::parse(EDITS_INVENTED).unwrap();
    for (i, edit) in table.edits.iter().enumerate() {
        round_trip(edit, i as u32 + 1);
    }
    for (i, edit) in Table::builtin().edits.iter().enumerate() {
        round_trip(edit, i as u32 + 100);
    }
}

#[test]
fn every_span_lies_inside_both_element_sizes() {
    for edit in &Table::builtin().edits {
        for s in &edit.spans {
            assert!(s.src + s.len <= edit.from, "{} {:?}", hex_fourcc(edit.group), edit.path);
            assert!(s.dst + s.len <= edit.to, "{} {:?}", hex_fourcc(edit.group), edit.path);
        }
    }
}

#[test]
fn vista_mcc_schemas_parse_and_have_the_note_root_sizes() {
    let vista = schema(VistaMccKind::Vista);
    let mcc = schema(VistaMccKind::Mcc);
    for s in [&vista, &mcc] {
        assert_eq!(&Schema::parse(&s.to_text()).unwrap(), s);
    }
    let root = |s: &Schema, name: &str| s.groups[&g(name)].size;
    for (name, size) in [
        ("bitm", 0x50),
        ("shad", 0x5c),
        ("wgit", 0x70),
        ("DECR", 0x70),
        ("PRTM", 0xe0),
        ("jmad", 0xac),
        ("vrtx", 0x10),
        ("spas", 0x24),
        ("char", 0xec),
        ("lsnd", 0x2c),
        ("phys", 0x74),
        ("weap", 0x31c),
    ] {
        assert_eq!(root(&vista, name), size, "Vista {name}");
    }
    for (name, size) in [
        ("bitm", 0x50),
        ("shad", 0x5c),
        ("jmad", 0xac),
        ("vrtx", 0x24),
        ("char", 0x104),
        ("lsnd", 0x34),
        ("phys", 0x80),
        ("snd!", 0x1c),
        ("ugh!", 0x78),
        ("scnr", 0x3e0),
        ("weap", 0x31c),
    ] {
        assert_eq!(root(&mcc, name), size, "MCC {name}");
    }
    // A group with no entry is the Xbox layout.
    assert_eq!(vista.groups[&g("weap")], Schema::builtin().groups[&g("weap")]);
}

fn child<'s>(s: &'s Struct, path: &[u32]) -> &'s Struct {
    path.iter().fold(s, |s, o| match s.fields.get(o) {
        Some(Field::Block(c)) => c,
        other => panic!("no block at {o:#x}: {other:?}"),
    })
}

#[test]
fn real_edits_move_the_known_fields() {
    let vista = schema(VistaMccKind::Vista);
    let training = child(&vista.groups[&g("hudg")], &[0x420]);
    assert_eq!(training.size, 0x1c);
    for o in [0, 4, 8] {
        assert_eq!(training.fields.get(&o), Some(&Field::StringId));
    }
    assert_eq!(vista.groups[&g("wgit")].fields.get(&0x68), Some(&Field::TagRef));
    assert_eq!(child(&vista.groups[&g("sbsp")], &[0x234, 0x10]).size, 0x34);

    let mcc = schema(VistaMccKind::Mcc);
    let lsnd = &mcc.groups[&g("lsnd")];
    assert_eq!(lsnd.fields.get(&0), Some(&Field::TagRef));
    assert_eq!(lsnd.fields.get(&0x1c), Some(&Field::TagRef));
    assert!(matches!(lsnd.fields.get(&0x24), Some(Field::Block(b)) if b.size == 0x58));

    let bitmap = child(&mcc.groups[&g("bitm")], &[0x44]);
    assert_eq!(bitmap.size, 0xa8);
    assert_eq!(bitmap.fields.get(&0x1c), Some(&Field::TagId));
    assert_eq!(bitmap.fields.get(&0x38), Some(&Field::Raw));
    assert_eq!(bitmap.fields.get(&0x58), Some(&Field::RawSize(0x40)));

    let physics = child(&mcc.groups[&g("coll")], &[0x1c, 0x4, 0xc]);
    assert_eq!(physics.size, 0xa0);
    assert_eq!(physics.fields.get(&0x40), Some(&Field::TagId));
    assert!(matches!(physics.fields.get(&0x98), Some(Field::Block(b)) if b.size == 1));

    let phys = &mcc.groups[&g("phys")];
    assert!(matches!(phys.fields.get(&0x74), Some(Field::Block(b)) if b.size == 0x80));
    assert_eq!(child(&mcc.groups[&g("matg")], &[0xc0]).size, 0x2c);
    assert!(matches!(mcc.groups[&g("matg")].fields.get(&0xd8), Some(Field::Block(b)) if b.size == 8));
    assert_eq!(child(&mcc.groups[&g("phmo")], &[0x90]).size, 0x68);
}

#[test]
fn unplaced_edits_are_the_blocks_no_xbox_map_fills() {
    let names = |kind| {
        unplaced(kind)
            .iter()
            .map(|e| (kind_word(e.kind), hex_fourcc(e.group), path_text(&e.path)))
            .collect::<BTreeSet<_>>()
    };
    let vista: BTreeSet<_> = [("vista", "scnr".to_string(), "0x360/0x10".to_string())].into();
    assert_eq!(names(VistaMccKind::Vista), vista);
    let mut mcc = vista;
    for (group, path) in [("phmo", "0x50"), ("phmo", "0x68"), ("sbsp", "0x214/0x8")] {
        mcc.insert(("mcc", group.to_string(), path.to_string()));
    }
    assert_eq!(names(VistaMccKind::Mcc), mcc);
}
