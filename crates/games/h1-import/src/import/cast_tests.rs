use super::*;
use h1_convert::model_rig::markers;
use h1_store::{LevelKind, SourceKind};
use tags::repo::TagRepo;

#[test]
fn gameplay_cast_partial_install_reports_missing_roles_and_writes_no_orphans() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("tags");
    let mut repo = TagRepo::create(&root)?;
    let mut store = Store::open(&root)?;
    let source = Source {
        kind: SourceKind::Disc,
        stem: "bloodgulch".into(),
        level: LevelKind::Multiplayer,
        file: None,
    };
    let mut reports = Vec::new();
    let counts = install(&mut repo, &mut store, &source, &mut |s| reports.push(s))?.counts;
    assert_eq!(counts, Counts::default());
    assert_eq!(reports.len(), 2);
    for (report, role) in reports.iter().zip(["brute", "bugger"]) {
        assert!(report.contains(role) && report.contains("missing gameplay tag"), "{report}");
    }
    assert!(store.keys().next().is_none());
    Ok(())
}

#[test]
fn a_bare_guard_hides_only_an_empty_off_pick_and_preserves_its_flags() {
    fn row(size: u32, fields: Vec<(u32, Value)>) -> Node {
        Node {
            size,
            count: 1,
            bytes: vec![0; size as usize],
            fields,
            ..Node::default()
        }
    }
    let region = || vec![(0, Value::String("hg_arm".into())), (8, Value::Block(2))];
    let off = || vec![(0, Value::String("honor_off".into()))];
    let mut render = Tree {
        nodes: vec![
            row(0x84, vec![(0x1c, Value::Block(1))]),
            row(0x10, region()),
            row(0x10, off()),
        ],
        ..Tree::default()
    };
    let mut model = Tree {
        nodes: vec![
            row(0xfc, vec![(0x50, Value::Block(1))]),
            row(0x38, vec![(0x14, Value::Block(3))]),
            row(0x20, off()),
            row(0x14, region()),
        ],
        ..Tree::default()
    };
    model.nodes[2].bytes[4..6].copy_from_slice(&[1, 2]);
    let original = model.clone();
    hide_bare_guards(&mut model, &render).unwrap();
    assert_eq!(model, original, "visible honor_off still has a section");
    render.nodes[2].bytes[4..].fill(0xff);
    hide_bare_guards(&mut model, &render).unwrap();
    assert_eq!(&model.nodes[2].bytes[..6], &[0, 0, 0, 0, 0xff, 2]);
    assert!(model.nodes[2].fields.is_empty());
    let hidden = model.clone();
    hide_bare_guards(&mut model, &render).unwrap();
    assert_eq!(model, hidden, "shared choices are idempotent");
}

#[test]
fn model_and_render_bones_must_agree_in_count_and_order() {
    let tree = |at, size: u32, names: &[&str]| Tree {
        nodes: vec![
            Node {
                fields: vec![(at, Value::Block(1))],
                ..Node::default()
            },
            Node {
                size,
                count: names.len() as u32,
                bytes: vec![0; names.len() * size as usize],
                fields: names
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (i as u32 * size, Value::String((*s).into())))
                    .collect(),
                ..Node::default()
            },
        ],
        ..Tree::default()
    };
    let render = tree(0x48, 0x60, &["pelvis", "head"]);
    let model = |names: &[&str]| tree(0x78, 0x5c, names);
    check_skeleton(&model(&["pelvis", "head"]), &render).unwrap();
    assert!(check_skeleton(&model(&["pelvis"]), &render).is_err());
    assert!(check_skeleton(&model(&["head", "pelvis"]), &render).is_err());
}

#[test]
fn predictions_replace_stock_mesh_and_unique_bitmaps_only() {
    let mut t = Tree {
        nodes: vec![
            Node {
                bytes: vec![0; 0x314],
                count: 1,
                size: 0x314,
                fields: vec![(PREDICTIONS, Value::Block(1))],
                ..Node::default()
            },
            Node {
                bytes: vec![0; 8],
                count: 1,
                size: 8,
                fields: vec![(4, Value::Ref(TagKey::new(MODE, "old")))],
                ..Node::default()
            },
        ],
        ..Tree::default()
    };
    let a = TagKey::new(BITM, "a");
    let b = TagKey::new(BITM, "b");
    let mode = TagKey::new(MODE, "new");
    predictions(
        &mut t,
        &mode,
        BTreeSet::from([b.clone(), a.clone(), a.clone()]),
    )
    .unwrap();
    assert_eq!(tags::bytes::u32_at(&t.nodes[0].bytes, 0xb4), 3);
    let p = &t.nodes[1];
    assert_eq!(p.count, 3);
    assert_eq!(&p.bytes[..4], &[2, 0, 255, 255]);
    assert_eq!(&p.bytes[4..], &[0; 20]);
    assert_eq!(
        p.fields,
        vec![
            (4, Value::Ref(mode)),
            (12, Value::Ref(a)),
            (20, Value::Ref(b))
        ]
    );
    t.nodes[1].size = 4;
    assert!(predictions(&mut t, &TagKey::new(MODE, "other"), BTreeSet::new()).is_err());
}

#[test]
fn model_redirect_checks_the_original_link_and_preserves_other_fields() {
    let old = TagKey::new(MODE, "original");
    let new = TagKey::new(MODE, "new");
    let graph = TagKey::new(FourCC(*b"jmad"), "original");
    let mut tag = LooseTag {
        key: TagKey::new(HLMT, "new"),
        body: Body::Tree(Tree {
            nodes: vec![Node {
                fields: vec![
                    (4, Value::Ref(old.clone())),
                    (20, Value::Ref(graph.clone())),
                ],
                ..Node::default()
            }],
            ..Tree::default()
        }),
    };
    assert!(redirect(&mut tag, 20, &old, &new).is_err());
    redirect(&mut tag, 4, &old, &new).unwrap();
    assert_eq!(tag.references(), [new, graph]);
}

#[test]
#[ignore = "reads gameplay tags from H2_DATA, optionally writes to a clone at H1_CAST_OUTPUT"]
fn gameplay_cast_reuses_rigs_and_variants_at_ce_detail_without_levels() -> Result<()> {
    use std::path::PathBuf;
    let output = std::env::var_os("H1_CAST_OUTPUT")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let Some(data) = std::env::var_os("H2_DATA")
        .map(PathBuf::from)
        .or_else(|| output.clone())
    else {
        eprintln!("skipped: set H2_DATA to an extracted data root");
        return Ok(());
    };
    let mut repo = TagRepo::gameplay(content::store::tags_root(&data), map::CacheType::Campaign)?;
    // Ordinary disc checks never write to the installed store. An explicit
    // output data root lets Studio inspect the tags on a disposable clone.
    let tmp = tempfile::tempdir()?;
    let root = content::store::tags_root(output.as_deref().unwrap_or(tmp.path()));
    let mut store = Store::open(&root)?;
    let old = store.keys().cloned().collect::<BTreeSet<_>>();
    let source = Source {
        kind: SourceKind::Disc,
        stem: "a10".into(),
        level: LevelKind::Campaign,
        file: None,
    };
    let first = install(&mut repo, &mut store, &source, &mut |s| panic!("{s}"))?;
    // Two body chains, sixteen shaders and thirteen distinct atlases.
    let generated = 6 + 16 + 13;
    assert_eq!(first.counts.new + first.counts.reused, generated);
    store.commit()?;
    let mut store = Store::open(&root)?;
    assert_eq!(install(&mut repo, &mut store, &source, &mut |s| panic!("{s}"))?.counts.reused, generated);
    assert!(store.keys().count() <= old.len() + generated);
    assert!(
        store
            .keys()
            .filter(|k| !old.contains(*k))
            .all(|k| key::is_halo1(k) && !h1_store::level_own(k))
    );

    for (role, bones, groups, variants) in [("brute", 48, 12, 10), ("bugger", 32, 9, 1)] {
        let src = |group| TagKey::new(group, format!(r"objects\characters\{role}\{role}"));
        let dst = |group| key::key(group, &format!(r"characters\{role}\{role}")).unwrap();
        let original = read(&mut repo, &src(MODE))?;
        let mode = store.repo().read(&dst(MODE))?.unwrap();
        let a = original.tree().unwrap();
        let b = mode.tree().unwrap();
        let skeleton = |t: &Tree| block(t, 0, 0x48, 0x60).unwrap();
        assert_eq!(b.nodes[skeleton(b)].count, bones);
        assert_eq!(a.nodes[skeleton(a)], b.nodes[skeleton(b)]);
        assert_eq!(regions(a)?, regions(b)?);
        assert_eq!(markers(b)?.len(), groups);
        assert_eq!(markers(a)?, markers(b)?);
        assert!(!b.raws.is_empty());
        for raw in &b.raws {
            assert!(!a.raws.iter().any(|r| r.hash == raw.hash));
            assert_eq!(store.repo().raw(raw)?.len(), raw.len as usize);
        }
        let shaders = mode
            .references()
            .into_iter()
            .filter(|k| k.group == SHAD)
            .collect::<BTreeSet<_>>();
        assert_eq!(shaders.len(), if role == "brute" { 11 } else { 5 });
        for key in shaders {
            assert!(key::is_halo1(&key));
            let shader = store.repo().read(&key)?.unwrap();
            assert!(
                shader
                    .references()
                    .iter()
                    .any(|k| k.group == BITM && key::is_halo1(k))
            );
        }
        let count =
            |tree: &Tree| -> Result<u32> { Ok(tree.nodes[block(tree, 0, 0x24, 0x5c)?].count) };
        assert!(
            count(b)? < count(a)?,
            "unused high-detail sections on {role}"
        );

        let old = read(&mut repo, &src(HLMT))?;
        let model = store.repo().read(&dst(HLMT))?.unwrap();
        let t = model.tree().unwrap();
        assert_eq!(t.nodes[block(t, 0, 0x50, 0x38)?].count, variants);
        let mut expected = old;
        if role == "brute" {
            // Real armour surfaces are retained, even on an off pick. Only
            // a slot with no geometry at any distance may become hidden.
            hide_bare_guards(tree_mut(&mut expected)?, b)?;
        }
        assert_eq!(expected.tree().unwrap().nodes[1..], t.nodes[1..]);
        assert_eq!(field(&t.nodes[0], 4)?, &Value::Ref(dst(MODE)));
        for group in [*b"coll", *b"jmad", *b"phmo"] {
            assert!(model.references().contains(&src(FourCC(group))));
        }
        let biped = store.repo().read(&dst(BIPD))?.unwrap();
        assert_eq!(biped.format(), TagFormat::Halo2);
        assert!(biped.references().contains(&dst(HLMT)));
        assert!(biped.references().contains(&dst(MODE)));
        for tag in [&biped, &model, &mode] {
            for dep in tag.references() {
                assert_ne!(dep, src(MODE));
                assert_ne!(dep, src(HLMT));
                let found = if key::is_halo1(&dep) {
                    store.repo().read(&dep)?
                } else {
                    repo.read(&dep)?
                };
                assert!(found.is_some(), "{} names missing {dep}", tag.key);
            }
        }
    }
    Ok(())
}
