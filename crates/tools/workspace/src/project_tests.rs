//! Projects over an invented tree (`project`, `authored`,
//! `project_build`): tags of invented names in a tag repository the test
//! writes, packages the test writes, no disc.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use map::FourCC;
use tags::defs::{Defs, Val, decode, default_record, encode};
use tags::repo::store::{Manifest, MapRecord, MapSet};
use tags::repo::{Body, LooseTag, Node, Region, TagKey, TagRepo, TagSource, Tree, Value};

use crate::authored::{COMPLETE_FILE, GENERATED_DIR, InMemory};
use crate::cache;
use crate::edits::{Edited, Origin};
use crate::layer::Layered;
use crate::maps::{BaseMaps, MapSpec, Mode, NoFresh, TREE_KEY, build_maps_held, held_in};
use crate::project::{
    BaseMap, EditRef, ProjectError, ProjectFile, Roots, base_maps, discover, git_checkout, levels, list_packages, load,
    open_stack, wanted_layers,
};
use crate::project_build::{
    Built, Installed, Keep, Kit, KitStep, Receipt, Tools, build, build_levels, fresh_roots, lossy,
    to_add,
    write as write_build,
};

const BASE: &str = "tiny";
const SCENARIO: &str = "invented\\scenarios\\tiny";
const A: &str = "invented\\dmg\\a";
const B: &str = "invented\\dmg\\b";
const C: &str = "invented\\dmg\\c";

fn jpt_key(path: &str) -> TagKey {
    TagKey::new(FourCC(*b"jpt!"), path)
}

fn jpt(path: &str, lost: bool) -> LooseTag {
    let def = Defs::builtin().group(FourCC(*b"jpt!")).unwrap();
    let mut t = encode(def, jpt_key(path), &default_record(def), Region::Metadata).unwrap();
    if lost {
        let Body::Tree(tree) = &mut t.body else {
            panic!("a tree");
        };
        tree.losses.push("invented: a field left empty".into());
    }
    t
}

fn lower_bound(t: &LooseTag) -> Option<Val> {
    let def = Defs::builtin().group(FourCC(*b"jpt!")).unwrap();
    decode(def, t).unwrap().at("damage_lower_bound").cloned()
}

/// A tag of no definition: one element, naming `refs` by key.
fn plain(key: TagKey, refs: &[TagKey]) -> LooseTag {
    let n = refs.len().max(1) as u32 * 4;
    LooseTag {
        key,
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes: vec![0; n as usize],
                count: 1,
                size: n,
                align: 4,
                fields: refs
                    .iter()
                    .enumerate()
                    .map(|(i, k)| (i as u32 * 4, Value::Ref(k.clone())))
                    .collect(),
            }],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

/// A scenario long enough for the map reader's BSP table (an empty one at
/// 0x210), so a built map reads back.
fn scenario_tag(key: TagKey, refs: &[TagKey]) -> LooseTag {
    let mut t = plain(key, refs);
    if let Body::Tree(tree) = &mut t.body {
        let node = &mut tree.nodes[0];
        node.bytes.resize(0x218, 0);
        node.size = 0x218;
    }
    t
}

struct Dirs {
    root: PathBuf,
    roots: Roots,
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A tree holding map `tiny`: globals, a scenario naming damage tag A
/// (lossy when `a_lossy`), and damage tag B.
fn dirs(name: &str, a_lossy: bool) -> Dirs {
    let root = std::env::temp_dir().join(format!("workspace-proj-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tree = root.join("tags");
    let globals = TagKey::new(FourCC(*b"matg"), "globals\\globals");
    let scenario = TagKey::new(FourCC(*b"scnr"), SCENARIO);
    let tags = [
        plain(globals.clone(), &[]),
        scenario_tag(scenario.clone(), &[jpt_key(A)]),
        jpt(A, a_lossy),
        jpt(B, false),
    ];
    let mut repo = TagRepo::create(&tree).unwrap();
    for t in &tags {
        repo.put(t).unwrap();
    }
    let m = Manifest {
        map: BASE.into(),
        cache_type: 1,
        name: BASE.into(),
        scenario: Some(scenario),
        globals: Some(globals),
        tags: tags.iter().map(|t| (t.key.clone(), None)).collect(),
        ..Default::default()
    };
    repo.put_manifest(&m, &[0; 0x800]).unwrap();
    let roots = Roots {
        tree,
        data: root.join("data"),
        checkout: Some(root.join("checkout")),
    };
    Dirs { root, roots }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn spec_text(name: &str, extra: &str) -> String {
    format!(
        "mode = \"fresh\"\nbase = \"{BASE}\"\nname = \"{name}\"\nscenario = '{SCENARIO}'\n{extra}"
    )
}

/// A package `id` in `dir`: a `map` item (`map.toml`, `spec`) when given,
/// then `items` and the files they name.
fn package(dir: &Path, id: &str, spec: Option<&str>, items: &str, files: &[(&str, &str)]) {
    let mut text = format!("[package]\nformat = 1\nid = \"{id}\"\nname = \"{id}\"\n");
    if let Some(spec) = spec {
        text.push_str("[[item]]\nkind = \"map\"\nsource = \"map.toml\"\nmaps = \"all\"\n");
        write(&dir.join("map.toml"), spec);
    }
    text.push_str(items);
    write(&dir.join("package.toml"), &text);
    for (name, body) in files {
        write(&dir.join(name), body);
    }
}

/// A local package `id` whose map item is the fresh map `name` over
/// `tiny`, with the spec lines `extra`.
fn local_project(d: &Dirs, name: &str, extra: &str) {
    let dir = d.roots.data.join("packages").join(name);
    package(&dir, name, Some(&spec_text(name, extra)), "", &[]);
}

/// A `tag` item adding the damage tag `path` to map `map`: like A, with
/// its lower bound `value`.
fn tag_item(file: &str, path: &str, map: &str) -> String {
    format!("[[item]]\nkind = \"tag\"\nsource = \"{file}\"\ntag = '{path}'\nmaps = [\"{map}\"]\n")
}

fn like_a(value: f32) -> String {
    format!("like: 'jpt!:{A}'\nfields:\n  damage_lower_bound: {value:.1}\n")
}

fn set_a(value: f32) -> String {
    format!("- tag: 'jpt!:{A}'\n  set:\n    - {{path: damage_lower_bound, value: {value}}}\n")
}

fn tools<'a>(kits: &'a [&'a dyn Kit]) -> Tools<'a> {
    Tools {
        kits,
        keep: Keep::NONE,
    }
}

#[test]
fn the_stage_map_item_is_a_project_and_bad_specs_name_their_field() {
    let stage = include_bytes!("../../../../content/stage/map.toml");
    let p = MapSpec::parse(stage).unwrap();
    assert_eq!(
        (p.name.as_str(), p.mode, p.kits.as_slice()),
        ("stage", Mode::Fresh, &["stage".to_owned()][..])
    );
    let bad = |extra: &str, mode: &str| {
        let text = format!("name = \"x\"\nmode = \"{mode}\"\nbase = \"lockout\"\n{extra}");
        MapSpec::parse(text.as_bytes()).unwrap_err()
    };
    assert!(bad("kits = [\"k\"]\n", "fresh").contains("needs a scenario"));
    assert!(bad("scenario = 's'\n", "fresh").contains("needs kits"));
    assert!(bad("scenario = 's'\n", "onto").contains("for a fresh map"));
    assert!(bad("edits = [\"a/b.yaml\"]\n", "onto").contains("edits entry"));
    assert!(bad("edits = [\"x\", \"x\"]\n", "onto").contains("named twice"));
    assert!(bad("imports = [\"../m\"]\n", "onto").contains("import layer"));
    assert!(bad("colour = 1\n", "onto").contains("colour"));
    assert_eq!(
        EditRef::parse("assets/tag-edits/pogo.yaml"),
        Ok(EditRef::Git("assets/tag-edits/pogo.yaml".into()))
    );
    assert_eq!(EditRef::parse("mine"), Ok(EditRef::Local("mine".into())));
}

#[test]
fn projects_are_map_items_found_by_name_and_a_name_two_items_give_is_an_error() {
    let d = dirs("find", false);
    let checkout = d.roots.checkout.clone().unwrap();
    let one = checkout.join("content/one");
    package(
        &one,
        "one",
        Some(&spec_text("one", "kits = [\"k\"]\n")),
        "",
        &[],
    );
    local_project(&d, "two", "kits = [\"k\"]\n");
    // The package cache is not a package of the set.
    package(
        &d.roots.data.join("packages/cache"),
        "cache",
        Some(&spec_text("two", "kits = [\"k\"]\n")),
        "",
        &[],
    );
    let found = discover(&d.roots);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].origin, Origin::Git);
    assert_eq!(found[0].item, Some(0));
    let two = load(&d.roots, "two").unwrap();
    assert_eq!((two.origin, two.package.as_str()), (Origin::Local, "two"));
    assert_eq!(two.packages.len(), 2);
    let by_dir = load(&d.roots, &one.display().to_string()).unwrap();
    assert_eq!(by_dir.project.name, "one");
    let e = load(&d.roots, "three").unwrap_err().to_string();
    assert!(e.contains("one, two"), "{e}");
    local_project(&d, "dup", "kits = [\"k\"]\n");
    write(
        &d.roots.data.join("packages/dup/map.toml"),
        &spec_text("one", "kits = [\"k\"]\n"),
    );
    let e = load(&d.roots, "one").unwrap_err().to_string();
    assert!(e.contains("two map items are named \"one\""), "{e}");
    // A package that does not load stops every tree build, named.
    write(
        &d.roots.data.join("packages/broken/package.toml"),
        "[package]\n",
    );
    let e = load(&d.roots, "two").unwrap_err().to_string();
    assert!(e.contains("broken") && e.contains("does not load"), "{e}");
}

#[test]
fn the_stack_applies_listed_and_own_edit_files_over_the_tree() {
    let d = dirs("stack", false);
    let checkout = d.roots.checkout.clone().unwrap();
    write(&checkout.join("assets/tag-edits/tuning.yaml"), &set_a(2.0));
    local_project(
        &d,
        "p",
        "kits = [\"k\"]\nedits = [\"assets/tag-edits/tuning.yaml\"]\n",
    );
    write(&d.roots.workspace().join("edits/p.yaml"), &set_a(3.0));
    let f = load(&d.roots, "p").unwrap();
    let mut o = open_stack(&d.roots, &f, false).unwrap();
    let kinds: Vec<(&str, &str)> = o.layers.iter().map(|l| (l.kind, l.name.as_str())).collect();
    assert_eq!(
        kinds,
        vec![
            ("edits", "assets/tag-edits/tuning.yaml"),
            ("edits", "p"),
            ("tree", BASE)
        ]
    );
    assert!(o.authored.is_none());
    assert!(o.stack.check().is_empty());
    let a = o.stack.read(&jpt_key(A)).unwrap().unwrap();
    assert_eq!(lower_bound(&a), Some(Val::Float(3.0)));
    assert_eq!(o.stack.overrides().len(), 1);
    assert_eq!(o.stack.read(&jpt_key(B)).unwrap().unwrap(), jpt(B, false));
}

fn file_of(d: &Dirs, spec: &str) -> ProjectFile {
    ProjectFile {
        project: MapSpec::parse(spec.as_bytes()).unwrap(),
        origin: Origin::Local,
        path: d.root.join("pkg"),
        package: "pkg".into(),
        item: 0,
        shared: None,
        levels: Vec::new(),
        packages: Vec::new(),
    }
}

#[test]
fn a_missing_tree_base_import_or_edit_file_is_a_named_error() {
    let d = dirs("missing", false);
    let mut f = file_of(&d, &spec_text("p", "kits = [\"k\"]\n"));
    let no_tree = Roots {
        tree: d.root.join("nowhere"),
        ..d.roots.clone()
    };
    assert!(matches!(
        open_stack(&no_tree, &f, false),
        Err(ProjectError::NoTree(_))
    ));
    f.project.base = "other".into();
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("has no map other"), "{e}");
    f.project.base = BASE.into();
    f.project.imports = vec!["community".into()];
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("import layer community is not at"), "{e}");
    f.project.imports.clear();
    f.project.edits = vec!["gone".into()];
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("edit file gone is not at"), "{e}");
}

#[test]
fn the_tag_items_a_map_takes_are_the_authored_layer_generated_once() {
    let d = dirs("authored", false);
    let dir = d.roots.data.join("packages/p");
    let item = tag_item("tags/c.jpt!.yaml", C, "p");
    package(
        &dir,
        "p",
        Some(&spec_text("p", "kits = [\"k\"]\n")),
        &item,
        &[("tags/c.jpt!.yaml", &like_a(7.0))],
    );
    // An item for another map is not this map's.
    let other = d.roots.data.join("packages/q");
    let q_item = tag_item("tags/d.jpt!.yaml", "invented\\dmg\\d", "elsewhere");
    package(
        &other,
        "q",
        None,
        &q_item,
        &[("tags/d.jpt!.yaml", &like_a(1.0))],
    );
    write(&d.roots.workspace().join("edits/p.yaml"), &set_a(3.0));
    let f = load(&d.roots, "p").unwrap();

    let mut o = open_stack(&d.roots, &f, true).unwrap();
    let kinds: Vec<&str> = o.layers.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, vec!["edits", "authored", "tree"]);
    let (fp, keys) = o.authored.clone().unwrap();
    assert_eq!(keys, vec![jpt_key(C)]);
    assert_eq!(o.layers[1].name, fp);
    let c = o.stack.read(&jpt_key(C)).unwrap().unwrap();
    assert_eq!(lower_bound(&c), Some(Val::Float(7.0)));
    assert!(
        o.stack
            .read(&jpt_key("invented\\dmg\\d"))
            .unwrap()
            .is_none()
    );
    let kept = d.roots.workspace().join(GENERATED_DIR).join(&fp);
    assert!(kept.join(COMPLETE_FILE).is_file());

    // The same sources make the same layer; held in memory, nothing is written.
    let again = open_stack(&d.roots, &f, false).unwrap();
    assert_eq!(again.authored.unwrap().0, fp);
    assert!(again.layers[1].path.is_empty());
    assert_eq!(
        wanted_layers(&d.roots).unwrap(),
        BTreeSet::from([fp.clone()])
    );

    // A changed source is another layer.
    write(&dir.join("tags/c.jpt!.yaml"), &like_a(8.0));
    let f = load(&d.roots, "p").unwrap();
    let changed = open_stack(&d.roots, &f, false).unwrap();
    assert_ne!(changed.authored.unwrap().0, fp);
}

#[test]
fn an_authored_tag_the_tree_holds_or_two_items_add_is_a_named_error() {
    let d = dirs("authored-bad", false);
    let dir = d.roots.data.join("packages/p");
    let items = tag_item("tags/b.jpt!.yaml", B, "p");
    package(
        &dir,
        "p",
        Some(&spec_text("p", "kits = [\"k\"]\n")),
        &items,
        &[("tags/b.jpt!.yaml", &like_a(1.0))],
    );
    let f = load(&d.roots, "p").unwrap();
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("which a lower layer holds"), "{e}");
    assert!(e.contains("package p item 1"), "{e}");

    let items = format!(
        "{}{}",
        tag_item("tags/c.jpt!.yaml", C, "p"),
        tag_item("tags/c2.jpt!.yaml", C, "p")
    );
    package(
        &dir,
        "p",
        Some(&spec_text("p", "kits = [\"k\"]\n")),
        &items,
        &[
            ("tags/c.jpt!.yaml", &like_a(1.0)),
            ("tags/c2.jpt!.yaml", &like_a(2.0)),
        ],
    );
    let f = load(&d.roots, "p").unwrap();
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("both add"), "{e}");
    assert!(wanted_layers(&d.roots).is_err());
}

#[test]
fn onto_adds_the_changed_tags_the_base_lacks_and_what_they_reach() {
    let d = dirs("onto-add", false);
    let new_d = TagKey::new(FourCC(*b"ugh!"), "invented\\new\\d");
    let new_e = TagKey::new(FourCC(*b"ugh!"), "invented\\new\\e");
    let ours: BTreeMap<TagKey, LooseTag> = [
        plain(new_d.clone(), &[new_e.clone(), jpt_key(A)]),
        plain(new_e.clone(), &[]),
    ]
    .into_iter()
    .map(|t| (t.key.clone(), t))
    .collect();
    let tree = TagRepo::for_map(&d.roots.tree, BASE).unwrap();
    let mut stack =
        Edited::new(Layered::new().with(InMemory(ours)).with(tree), Vec::new()).unwrap();
    let base: BTreeSet<TagKey> = [jpt_key(A), jpt_key(B)].into_iter().collect();
    let changed: BTreeSet<TagKey> = [new_d.clone(), jpt_key(B)].into_iter().collect();
    let add = to_add(&mut stack, &base, &changed).unwrap();
    assert_eq!(add, vec![new_d.clone(), new_e]);

    // A reached tag no layer holds is named.
    let gone = TagKey::new(FourCC(*b"ugh!"), "invented\\new\\gone");
    let ours: BTreeMap<TagKey, LooseTag> = [plain(new_d.clone(), &[gone])]
        .into_iter()
        .map(|t| (t.key.clone(), t))
        .collect();
    let mut stack = Edited::new(Layered::new().with(InMemory(ours)), Vec::new()).unwrap();
    let e = to_add(&mut stack, &base, &[new_d].into_iter().collect())
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("invented\\new\\gone"), "{e}");
}

#[test]
fn a_fresh_build_refuses_a_lossy_tag_by_name() {
    let d = dirs("lossy", true);
    local_project(&d, "p", "kits = [\"adds\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let e = build(&d.roots, &f, &tools(&[&Adds]))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("a fresh build refuses"), "{e}");
    assert!(e.contains(&format!("jpt!:{A}")), "{e}");
    assert!(e.contains("a field left empty"), "{e}");
    assert_eq!(lossy(&[jpt(A, true), jpt(B, false)]).len(), 1);
}

#[test]
fn an_edit_problem_stops_the_build() {
    let d = dirs("problem", false);
    local_project(&d, "p", "kits = [\"adds\"]\n");
    write(
        &d.roots.workspace().join("edits/p.yaml"),
        "- tag: 'jpt!:invented\\dmg\\nowhere'\n  set:\n    - {path: damage_lower_bound, value: 1.0}\n",
    );
    let f = load(&d.roots, "p").unwrap();
    match build(&d.roots, &f, &tools(&[&Adds])) {
        Err(ProjectError::Edits(p)) => {
            assert_eq!((p[0].file.as_str(), p[0].line), ("p", 1));
        }
        other => panic!("{:?}", other.map(|b| b.receipt.key)),
    }
}

#[test]
fn a_map_with_ground_does_not_build_from_the_tree() {
    let d = dirs("ground", false);
    local_project(&d, "p", "kits = [\"adds\"]\nground = \"ground.yaml\"\n");
    let f = load(&d.roots, "p").unwrap();
    let e = build(&d.roots, &f, &tools(&[&Adds]))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("ground file (ground.yaml)"), "{e}");
}

/// A kit that lays out the whole map itself, as the stage's does.
struct WholeMap;

impl Kit for WholeMap {
    fn name(&self) -> &str {
        "whole"
    }
    fn fingerprint(&self) -> String {
        "whole 1".into()
    }
    fn run(&self, step: &mut KitStep<'_>) -> Result<Installed, String> {
        step.set = None;
        step.bytes = Some(vec![0; 0x10]);
        Ok(Installed::default())
    }
}

/// A kit that needs a tag set to install into.
struct Adds;

impl Kit for Adds {
    fn name(&self) -> &str {
        "adds"
    }
    fn fingerprint(&self) -> String {
        "adds 1".into()
    }
    fn run(&self, step: &mut KitStep<'_>) -> Result<Installed, String> {
        step.set.as_ref().ok_or("no tag set")?;
        Ok(Installed::default())
    }
}

#[test]
fn kits_run_in_order_and_one_that_lays_out_the_map_must_be_last() {
    let d = dirs("kits", false);
    local_project(&d, "p", "kits = [\"missing\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let e = build(&d.roots, &f, &tools(&[&WholeMap, &Adds]))
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("kit \"missing\" is not one this build has (it has: whole, adds)"),
        "{e}"
    );

    local_project(&d, "p", "kits = [\"whole\", \"adds\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let e = build(&d.roots, &f, &tools(&[&WholeMap, &Adds]))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("put whole last"), "{e}");

    // The whole map is read back: these bytes are not a map.
    local_project(&d, "p", "kits = [\"whole\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let e = build(&d.roots, &f, &tools(&[&WholeMap]))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("does not read back"), "{e}");
}

#[test]
fn the_cache_rebuilds_one_entry_for_one_changed_tag_and_gives_the_same_bytes() {
    let d = dirs("cache", false);
    // The output is reused only over a tree with an extraction record.
    let record = MapRecord {
        file: "invented".into(),
        ..Default::default()
    };
    TagRepo::open(&d.roots.tree)
        .unwrap()
        .record_map(BASE, record)
        .unwrap();
    local_project(&d, "p", "kits = [\"adds\"]\n");
    let t = tools(&[&Adds]);
    let f = load(&d.roots, "p").unwrap();
    let first = build(&d.roots, &f, &t).unwrap();
    assert!(!first.cache.output_reused);
    assert_eq!(first.cache.rebuilt, first.receipt.closure);
    let laid = first.cache.laid_out;
    assert!(laid > 0, "{:?}", first.cache);
    assert_eq!(first.cache.laid_reused, 0);
    assert!(
        cache::dir_of(&d.roots, "p")
            .join(cache::OUTPUT_FILE)
            .is_file()
    );

    let again = build(&d.roots, &f, &t).unwrap();
    assert!(again.cache.output_reused, "{:?}", again.cache);
    assert_eq!((again.cache.laid_out, again.cache.laid_reused), (0, 0));
    assert_eq!(again.bytes, first.bytes);
    assert_eq!(again.receipt.key, first.receipt.key);
    assert_eq!(again.receipt.closure, first.receipt.closure);
    assert_eq!(again.receipt.memory_size, first.receipt.memory_size);

    write(&d.roots.workspace().join("edits/p.yaml"), &set_a(3.0));
    let f = load(&d.roots, "p").unwrap();
    let edited = build(&d.roots, &f, &t).unwrap();
    assert!(!edited.cache.output_reused);
    assert_eq!(edited.cache.changed, vec![format!("jpt!:{A}")]);
    assert_eq!(
        (edited.cache.rebuilt, edited.cache.reused),
        (1, first.receipt.closure - 1)
    );
    // One tag laid out; every other tree came from the cache.
    assert_eq!(
        (edited.cache.laid_out, edited.cache.laid_reused),
        (1, laid - 1),
        "{:?}",
        edited.cache
    );
    assert_ne!(edited.bytes, first.bytes);

    // Without the cache: the same bytes.
    std::fs::remove_dir_all(cache::dir_of(&d.roots, "p")).unwrap();
    let uncached = build(&d.roots, &f, &t).unwrap();
    assert_eq!(uncached.cache.reused, 0);
    assert_eq!(
        (uncached.cache.laid_out, uncached.cache.laid_reused),
        (laid, 0)
    );
    assert_eq!(uncached.bytes, edited.bytes);
    assert_eq!(uncached.receipt.key, edited.receipt.key);
}

#[test]
fn an_onto_build_needs_the_base_maps_skeleton_by_name() {
    let d = dirs("onto", false);
    let dir = d.roots.data.join("packages/p");
    package(
        &dir,
        "p",
        Some(&format!(
            "name = \"p\"\nmode = \"onto\"\nbase = \"{BASE}\"\n"
        )),
        "",
        &[],
    );
    let f = load(&d.roots, "p").unwrap();
    let e = build(&d.roots, &f, &tools(&[])).err().unwrap().to_string();
    assert!(e.contains("holds no skeleton of tiny"), "{e}");
}

struct NoDisc;

impl BaseMaps for NoDisc {
    fn read(&self, _: &str) -> Result<Vec<u8>, String> {
        Err("no disc".into())
    }
}

#[test]
fn a_tree_build_is_the_map_package_prepare_keeps_for_a_map_naming_edits() {
    let d = dirs("written", false);
    local_project(&d, "p", "kits = [\"adds\"]\nedits = [\"tuning\"]\n");
    let f = load(&d.roots, "p").unwrap();
    // Not built from the tree yet: prepare names the tag workspace.
    let maps = d.roots.maps();
    let held = |dir: &str, p: &str, i: usize, k: &str| held_in(&maps, dir, p, i, k);
    let before = build_maps_held(&f.packages, &NoDisc, &NoFresh, &held);
    assert!(
        before.failed[0]
            .why
            .contains("builds with the tag workspace")
    );

    let receipt = Receipt {
        key: "k".into(),
        project: "p".into(),
        package: f.package.clone(),
        item: f.item,
        shared_edit_files: Vec::new(),
        mode: Mode::Fresh,
        base: BASE.into(),
        layers: Vec::new(),
        authored: Vec::new(),
        edit_files: Vec::new(),
        edited: Vec::new(),
        overrides: Vec::new(),
        kits: Vec::new(),
        closure: 0,
        rebuilt: Vec::new(),
        added: Vec::new(),
        taken: Vec::new(),
        file_size: 4,
        memory_size: 0,
        memory_max: 0,
    };
    let built = Built {
        project: f.project.clone(),
        bytes: vec![1, 2, 3, 4],
        receipt,
        cache: Default::default(),
    };
    let wrote = write_build(&d.roots, &built).unwrap();
    assert_eq!(wrote.file, "p.map");
    assert!(!wrote.unchanged);
    assert!(write_build(&d.roots, &built).unwrap().unchanged);
    assert!(held_in(&maps, "p", "p", 0, TREE_KEY).is_some());
    let after = build_maps_held(&f.packages, &NoDisc, &NoFresh, &held);
    assert!(after.failed.is_empty(), "{:?}", after.failed);
    assert_eq!(after.held.len(), 1);
}

#[test]
fn fresh_roots_take_kept_groups_and_prefixes_but_never_the_bases_level() {
    let globals = TagKey::new(FourCC(*b"matg"), "globals\\globals");
    let scenario = TagKey::new(FourCC(*b"scnr"), "ours");
    let m = Manifest {
        tags: vec![
            (TagKey::new(FourCC(*b"scnr"), "base"), None),
            (TagKey::new(FourCC(*b"ugh!"), "sounds"), None),
            (TagKey::new(FourCC(*b"shad"), "shaders\\default"), None),
            (jpt_key(A), None),
        ],
        ..Default::default()
    };
    const KEEP: Keep = Keep {
        groups: &[b"scnr", b"ugh!"],
        prefixes: &["shaders\\"],
    };
    let r = fresh_roots(&m, &globals, &scenario, KEEP);
    let paths: Vec<&str> = r.iter().map(|k| k.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["globals\\globals", "ours", "sounds", "shaders\\default"]
    );
}

#[test]
fn a_root_in_a_git_checkout_is_refused() {
    let d = dirs("checkout", false);
    let co = d.root.join("co");
    std::fs::create_dir_all(co.join(".git")).unwrap();
    assert!(git_checkout(&co.join("data")).is_some());
    let roots = Roots {
        data: co.join("data"),
        ..d.roots.clone()
    };
    let e = roots.refuse_checkout().unwrap_err().to_string();
    assert!(e.contains("inside the Git checkout"), "{e}");
    assert!(d.roots.refuse_checkout().is_ok());
}

/// A kit named `0` that lays out the map `1` itself: the stage's place in
/// a build, on an invented multiplayer map (`content_kit::fixture`), which
/// the Pogo's package can go into.
struct Lays(&'static str, Vec<u8>);

impl Kit for Lays {
    fn name(&self) -> &str {
        self.0
    }
    fn fingerprint(&self) -> String {
        format!("{} {}", self.0, self.1.len())
    }
    fn run(&self, step: &mut KitStep<'_>) -> Result<Installed, String> {
        step.set = None;
        step.bytes = Some(self.1.clone());
        Ok(Installed::default())
    }
}

/// The three looks' weapons, as a receipt lists them.
fn pogo_weapons() -> Vec<String> {
    content_kit::Style::ALL
        .iter()
        .map(|s| format!("weap:{}", s.tag_path()))
        .collect()
}

/// `p`, `kits = ["stage", "pogo"]`, built with the stage standing in as
/// [`Lays`] over `map` and the Pogo reading `files`.
fn stage_and_pogo(d: &Dirs, map: Vec<u8>, files: content_kit::source::Files) -> Built {
    local_project(d, "p", "kits = [\"stage\", \"pogo\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let stage = Lays("stage", map);
    let pogo = crate::pogo_kit::PogoKit { files };
    build(&d.roots, &f, &tools(&[&stage, &pogo])).unwrap()
}

#[test]
fn a_project_with_the_stage_then_the_pogo_holds_the_pogo() {
    use content_kit::source::Files;
    let d = dirs("pogo", false);
    let built = stage_and_pogo(&d, content_kit::fixture::fixture(0), Files::Baked);
    let held = content_kit::served::placed_in(std::io::Cursor::new(built.bytes.as_slice()));
    assert!(held.is_some(), "the built map holds the three weapons");
    let kits = &built.receipt.kits;
    assert_eq!(
        kits.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(),
        ["stage", "pogo"]
    );
    assert!(kits[1].fingerprint.starts_with("pogo kit v"), "{}", kits[1].fingerprint);
    for weap in pogo_weapons() {
        assert!(kits[1].added.contains(&weap), "{weap}: {:?}", kits[1].added);
    }
    assert!(kits[1].added.iter().any(|key| key == r"pgcm:objects\weapons\multiplayer\pogo\camera"));

    // A kit that needs a tag set still may not follow the stage.
    local_project(&d, "p", "kits = [\"stage\", \"adds\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let stage = Lays("stage", content_kit::fixture::fixture(0));
    let e = build(&d.roots, &f, &tools(&[&stage, &Adds]))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("put stage last"), "{e}");
}

#[test]
fn a_map_already_holding_the_pogo_is_left_alone() {
    use content_kit::source::Files;
    let d = dirs("pogo-held", false);
    let first = stage_and_pogo(&d, content_kit::fixture::fixture(0), Files::Baked);
    let again = stage_and_pogo(&d, first.bytes.clone(), Files::Baked);
    let pogo = &again.receipt.kits[1];
    assert_eq!(pogo.added, Vec::<String>::new());
    assert!(
        pogo.notes.iter().any(|n| n.contains("holds the Pogo already")),
        "{:?}",
        pogo.notes
    );
    assert_eq!(again.bytes, first.bytes, "the map is left as the stage laid it out");
}

#[test]
fn the_built_in_and_the_folders_pogo_install_the_same_tags() {
    use content_kit::source::Files;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let d = dirs("pogo-dir", false);
    let baked = stage_and_pogo(&d, content_kit::fixture::fixture(0), Files::Baked);
    let dir = stage_and_pogo(
        &d,
        content_kit::fixture::fixture(0),
        Files::in_checkout(&repo),
    );
    assert_eq!(dir.receipt.kits[1].added, baked.receipt.kits[1].added);
    assert_eq!(
        dir.receipt.kits[1].fingerprint,
        baked.receipt.kits[1].fingerprint
    );
    assert_eq!(dir.bytes, baked.bytes);
    assert!(crate::pogo_kit::installed(&dir.bytes));

    let missing = crate::pogo_kit::PogoKit {
        files: Files::Dir(d.root.join("no-such-folder")),
    };
    let e = missing.package().unwrap_err();
    assert!(e.contains("no-such-folder"), "{e}");
}

const OTHER_SCENARIO: &str = "invented\\scenarios\\other";

/// The tree of [`dirs`] with a second scenario that reaches only damage tag
/// B, and a package `multi` of two fresh levels, `one` (the first scenario,
/// which reaches A) and `two` (the second), with `project.toml` `shared`.
fn multi(name: &str, shared: &str, one_extra: &str) -> Dirs {
    let d = dirs(name, false);
    let other = TagKey::new(FourCC(*b"scnr"), OTHER_SCENARIO);
    let mut repo = TagRepo::open(&d.roots.tree).unwrap();
    repo.put(&scenario_tag(other.clone(), &[jpt_key(B)])).unwrap();
    let mut m = repo.manifest(BASE).unwrap();
    m.tags.push((other, None));
    repo.put_manifest(&m, &[0; 0x800]).unwrap();
    repo.record_map(
        BASE,
        MapRecord {
            file: "invented".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let two = format!(
        "mode = \"fresh\"\nbase = \"{BASE}\"\nname = \"two\"\nscenario = '{OTHER_SCENARIO}'\nkits = [\"adds\"]\n"
    );
    let one = spec_text("one", &format!("kits = [\"adds\"]\n{one_extra}"));
    let items = "[[item]]\nkind = \"map\"\nsource = \"two.toml\"\nmaps = \"all\"\n";
    let dir = d.roots.data.join("packages/multi");
    package(
        &dir,
        "multi",
        Some(&one),
        items,
        &[("two.toml", two.as_str()), ("project.toml", shared)],
    );
    // `package` named the first item's source map.toml: both are levels.
    d
}

#[test]
fn a_package_is_a_project_and_each_map_item_is_a_level() {
    let d = multi("levels", "", "");
    let items = levels(&d.roots, "multi").unwrap();
    let names: Vec<String> = items
        .iter()
        .map(|f| f.project.as_ref().unwrap().name.clone())
        .collect();
    assert_eq!(names, ["one", "two"]);
    let by_dir = levels(&d.roots, &d.roots.data.join("packages/multi").display().to_string());
    assert_eq!(by_dir.unwrap().len(), 2);
    assert!(levels(&d.roots, "nobody").is_err());

    let two = load(&d.roots, "multi/two").unwrap();
    assert_eq!((two.project.name.as_str(), two.item), ("two", 1));
    assert_eq!(two.levels, ["one", "two"]);
    let dir_two = d.roots.data.join("packages/multi/ONE").display().to_string();
    assert_eq!(load(&d.roots, &dir_two).unwrap().item, 0);
    // The map's name alone still names a level.
    assert_eq!(load(&d.roots, "two").unwrap().item, 1);
    let e = load(&d.roots, "multi").unwrap_err().to_string();
    assert!(e.contains("name the level") && e.contains("multi/one, multi/two"), "{e}");
    let dir = d.roots.data.join("packages/multi").display().to_string();
    let e = load(&d.roots, &dir).unwrap_err().to_string();
    assert!(e.contains("multi/two"), "{e}");
    let e = load(&d.roots, "multi/three").unwrap_err().to_string();
    assert!(e.contains("no level \"three\""), "{e}");

    let listed = list_packages(&d.roots);
    let multi = listed.iter().find(|p| p.package.as_deref() == Some("multi")).unwrap();
    assert_eq!(multi.levels, ["one", "two"]);
    let rows = crate::project::list(&d.roots);
    assert!(rows.iter().any(|r| r.level.as_deref() == Some("multi/two")));
}

#[test]
fn shared_assets_apply_first_and_the_levels_own_edits_win() {
    let d = multi(
        "shared",
        "edits = [\"assets/tag-edits/shared.yaml\"]\n",
        "edits = [\"assets/tag-edits/shared.yaml\"]\n",
    );
    let checkout = d.roots.checkout.clone().unwrap();
    write(&checkout.join("assets/tag-edits/shared.yaml"), &set_a(2.0));
    write(&d.roots.workspace().join("edits/multi.yaml"), &set_a(5.0));
    write(&d.roots.workspace().join("edits/one.yaml"), &set_a(3.0));

    let f = load(&d.roots, "multi/one").unwrap();
    let mut o = open_stack(&d.roots, &f, false).unwrap();
    let kinds: Vec<(&str, &str)> = o.layers.iter().map(|l| (l.kind, l.name.as_str())).collect();
    // The shared file once (the level lists it too), the package's own file
    // (the Engine edits' home), then the level's own.
    assert_eq!(
        kinds,
        vec![
            ("edits", "assets/tag-edits/shared.yaml"),
            ("edits", "multi"),
            ("edits", "one"),
            ("tree", BASE)
        ]
    );
    assert_eq!(o.shared_edits, 2);
    let a = o.stack.read(&jpt_key(A)).unwrap().unwrap();
    assert_eq!(lower_bound(&a), Some(Val::Float(3.0)));
    // The other level has no file of its own: the package's applies.
    let f = load(&d.roots, "multi/two").unwrap();
    let mut o = open_stack(&d.roots, &f, false).unwrap();
    let a = o.stack.read(&jpt_key(A)).unwrap().unwrap();
    assert_eq!(lower_bound(&a), Some(Val::Float(5.0)));
    // A package with no project.toml has no shared assets.
    local_project(&d, "solo", "kits = [\"k\"]\n");
    write(&d.roots.workspace().join("edits/other.yaml"), &set_a(9.0));
    let f = load(&d.roots, "solo").unwrap();
    assert!(f.shared.is_none());
    let bad = d.roots.data.join("packages/multi/project.toml");
    write(&bad, "colour = 1\n");
    let e = load(&d.roots, "multi/one").unwrap_err().to_string();
    assert!(e.contains("project.toml") && e.contains("colour"), "{e}");
}

#[test]
fn a_shared_edit_rebuilds_only_the_levels_that_reach_the_tag() {
    let d = multi("fan", "", "");
    let t = tools(&[&Adds]);
    let first = build_levels(&d.roots, "multi", &t).unwrap();
    let names: Vec<&str> = first.iter().map(|l| l.level.as_str()).collect();
    assert_eq!(names, ["one", "two"]);
    for l in &first {
        let (built, wrote) = l.result.as_ref().unwrap_or_else(|e| panic!("{}: {e}", l.level));
        assert!(!built.cache.output_reused);
        assert!(wrote.dir.ends_with(&l.level), "{}", wrote.dir);
        assert!(built.receipt.shared_edit_files.is_empty());
    }
    // The shared edit file is the package's own local file.
    std::fs::write(d.roots.data.join("packages/multi/project.toml"), "edits = [\"engine\"]\n")
        .unwrap();
    write(&d.roots.workspace().join("edits/engine.yaml"), &set_a(4.0));
    let second = build_levels(&d.roots, "multi", &t).unwrap();
    let reused: Vec<(&str, bool)> = second
        .iter()
        .map(|l| {
            let (built, _) = l.result.as_ref().unwrap_or_else(|e| panic!("{}: {e}", l.level));
            assert_eq!(built.receipt.shared_edit_files, ["engine"]);
            (l.level.as_str(), built.cache.output_reused)
        })
        .collect();
    // Level one reaches A and builds again; level two does not, and
    // gives its last output.
    assert_eq!(reused, [("one", false), ("two", true)]);
    let one = second[0].result.as_ref().unwrap();
    assert_ne!(one.0.bytes, first[0].result.as_ref().unwrap().0.bytes);
    assert!(d.roots.maps().join("one").is_dir() && d.roots.maps().join("two").is_dir());
    // A level that fails reports on its own and does not stop the other.
    write(&d.roots.workspace().join("edits/engine.yaml"), "- tag: 'jpt!:invented\\nowhere'\n  set:\n    - {path: damage_lower_bound, value: 1.0}\n");
    let third = build_levels(&d.roots, "multi", &t).unwrap();
    assert!(third.iter().all(|l| l.result.is_err()), "an edit to no tag stops both");
}

/// Map Pack maps in the tree are bases like the disc's: `base_maps` lists
/// them after the disc's with the shared caches left out, and a package
/// whose levels name a disc map and a Map Pack map opens each level's stack
/// over its own map's manifest.
#[test]
fn a_map_pack_map_is_a_base_for_a_level_beside_a_disc_map() {
    let d = dirs("mappack-levels", false);
    let mut repo = TagRepo::open(&d.roots.tree).unwrap();
    let disc = repo.manifest(BASE).unwrap();
    for (name, set) in [
        ("pack", MapSet::MapPack),
        ("alpha", MapSet::MapPack),
        ("shared", MapSet::Disc),
        ("zulu", MapSet::Disc),
    ] {
        let m = Manifest {
            map: name.into(),
            set,
            name: name.into(),
            ..disc.clone()
        };
        repo.put_manifest(&m, &[0; 0x800]).unwrap();
    }
    assert_eq!(
        base_maps(&d.roots).unwrap(),
        [
            BaseMap { map: BASE.into(), set: "disc".into(), scenario: Some(SCENARIO.into()) },
            BaseMap { map: "zulu".into(), set: "disc".into(), scenario: Some(SCENARIO.into()) },
            BaseMap { map: "alpha".into(), set: "mappack".into(), scenario: Some(SCENARIO.into()) },
            BaseMap { map: "pack".into(), set: "mappack".into(), scenario: Some(SCENARIO.into()) },
        ],
        "the disc's first, the Map Pack's after, the shared cache not a level"
    );
    // The manifest keeps its set across a read.
    assert_eq!(repo.manifest("pack").unwrap().set, MapSet::MapPack);
    assert_eq!(repo.manifest(BASE).unwrap().set, MapSet::Disc);

    let over_pack = format!(
        "mode = \"fresh\"\nbase = \"pack\"\nname = \"packed\"\nscenario = '{SCENARIO}'\nkits = [\"adds\"]\n"
    );
    let dir = d.roots.data.join("packages/mixed");
    package(
        &dir,
        "mixed",
        Some(&spec_text("plain", "kits = [\"adds\"]\n")),
        "[[item]]\nkind = \"map\"\nsource = \"packed.toml\"\nmaps = \"all\"\n",
        &[("packed.toml", over_pack.as_str())],
    );
    let names: Vec<String> = levels(&d.roots, "mixed")
        .unwrap()
        .iter()
        .map(|f| f.project.as_ref().unwrap().name.clone())
        .collect();
    assert_eq!(names, ["plain", "packed"]);
    for (level, base) in [("mixed/plain", BASE), ("mixed/packed", "pack")] {
        let f = load(&d.roots, level).unwrap();
        assert_eq!(f.project.base, base, "{level}");
        let mut o = open_stack(&d.roots, &f, false).unwrap();
        let last = o.layers.last().unwrap();
        assert_eq!((last.kind, last.name.as_str()), ("tree", base), "{level}");
        assert!(o.stack.read(&jpt_key(A)).unwrap().is_some(), "{level}");
    }
    // A base nobody extracted is a named error that lists what is held.
    let missing = d.roots.data.join("packages/missing");
    package(
        &missing,
        "missing",
        Some(
            &spec_text("gone", "kits = [\"adds\"]\n").replace("base = \"tiny\"", "base = \"warlock\""),
        ),
        "",
        &[],
    );
    let f = load(&d.roots, "missing").unwrap();
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("no map warlock") && e.contains("tiny, zulu, alpha, pack"), "{e}");
}

/// A tag only the campaign map holds, taken into the multiplayer map `p`:
/// the build closes over it and what it reaches, and the stack names it.
#[test]
fn a_take_brings_a_campaign_only_tag_and_what_it_reaches_into_a_multiplayer_map() {
    use crate::edit::SetLine;
    use crate::patches::{self, MapInfo, Patch, World};
    use content::package::{MapScope, Maps};

    let d = dirs("take", false);
    let only = TagKey::new(FourCC(*b"scen"), "invented\\camp\\only");
    let dep = TagKey::new(FourCC(*b"scen"), "invented\\camp\\dep");
    let mut repo = TagRepo::open(&d.roots.tree).unwrap();
    for t in [
        plain(only.clone(), &[dep.clone(), jpt_key(A)]),
        plain(dep.clone(), &[]),
    ] {
        repo.put(&t).unwrap();
    }
    repo.put_manifest(
        &Manifest {
            map: "camp".into(),
            name: "camp".into(),
            cache_type: 0,
            tags: [&only, &dep, &jpt_key(A)]
                .into_iter()
                .map(|k| (k.clone(), None))
                .collect(),
            ..Default::default()
        },
        &[0; 0x800],
    )
    .unwrap();

    // Without the take: the closure of the multiplayer map alone.
    local_project(&d, "p", "kits = [\"adds\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let before = build(&d.roots, &f, &tools(&[&Adds])).unwrap();
    assert!(before.receipt.layers.iter().all(|l| l.kind != "taken"));

    // The patch, lowered over the world of the two maps.
    let held = |keys: Vec<TagKey>| keys.into_iter().map(|k| (k, None)).collect::<BTreeMap<_, _>>();
    let world = World {
        maps: BTreeMap::from([
            (
                "p".to_owned(),
                MapInfo { class: MapScope::Multiplayer, tags: held(vec![jpt_key(A), jpt_key(B)]) },
            ),
            (
                "camp".to_owned(),
                MapInfo {
                    class: MapScope::Campaign,
                    tags: held(vec![only.clone(), dep.clone(), jpt_key(A)]),
                },
            ),
        ]),
        ..World::default()
    };
    let patch = Patch::take(
        "p-0001",
        "scen:invented\\camp\\only",
        "camp",
        None,
        Maps::Names(vec!["p".into()]),
    )
    .unwrap();
    let mut guard = |_: &TagKey, _: Option<&str>, _: &SetLine| -> Result<Option<String>, String> { Ok(None) };
    let (lowered, receipt) = patches::lower(&[patch], &world, &mut guard).unwrap();
    assert_eq!(receipt.maps["p"].applies, vec!["p-0001".to_owned()]);
    let source = "patches/p-0001.scen.yaml";
    assert_eq!(lowered.items[0].source.as_deref(), Some(source));

    let dir = d.roots.data.join("packages/p");
    package(
        &dir,
        "p",
        Some(&spec_text("p", "kits = [\"adds\"]\n")),
        &tag_item(source, "invented\\camp\\only", "p"),
        &[(source, std::str::from_utf8(&lowered.files[source]).unwrap())],
    );
    let f = load(&d.roots, "p").unwrap();
    let after = build(&d.roots, &f, &tools(&[&Adds])).unwrap();
    assert_eq!(after.receipt.closure, before.receipt.closure + 2, "{:?}", after.receipt);
    assert_eq!(after.receipt.authored, vec!["scen:invented\\camp\\only".to_owned()]);
    assert!(after.receipt.layers.iter().any(|l| l.kind == "taken" && l.name.contains("from camp")));
    assert_ne!(after.receipt.key, before.receipt.key);
    map::Map::from_reader(std::io::Cursor::new(after.bytes.as_slice())).unwrap();

    // A tag the tree does not hold is a named error, not a quiet gap.
    let bad = tag_item(source, "invented\\camp\\nowhere", "p");
    package(&dir, "p", Some(&spec_text("p", "kits = [\"adds\"]\n")), &bad, &[(source, "take: 'camp'\n")]);
    let f = load(&d.roots, "p").unwrap();
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("the tree holds no such tag"), "{e}");
}

/// A tag a converted Halo 3 level reads at a variant (its main file is a
/// stale copy naming nothing), taken into `p`: the build reads the level's
/// copy and adds what that copy names; the stack names the donor with its
/// store revision, and a new revision moves the build key.
#[test]
fn a_take_from_a_converted_level_builds_the_level_copy() {
    use crate::edit::SetLine;
    use crate::patches::{self, MapInfo, Patch, World};
    use content::package::{MapScope, Maps};

    let d = dirs("take-converted", false);
    let only = TagKey::new(FourCC(*b"scen"), "halo3\\camp\\only");
    let dep = TagKey::new(FourCC(*b"scen"), "halo3\\camp\\dep");
    let mut repo = TagRepo::open(&d.roots.tree).unwrap();
    repo.put(&plain(only.clone(), &[])).unwrap();
    repo.put(&plain(dep.clone(), &[])).unwrap();
    let v1 = repo.path_of(&only, Some("v1"));
    std::fs::write(&v1, tags::repo::format::encode(&plain(only.clone(), &[dep.clone(), jpt_key(A)]))).unwrap();
    let store = d.roots.tree.join("halo3");
    std::fs::create_dir_all(store.join("levels")).unwrap();
    std::fs::write(
        store.join("levels/camp.toml"),
        "stem = \"camp\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo2\"\n\
         scenario = 'scnr:halo3\\camp\\camp'\n\n[variants]\n'scen:halo3\\camp\\only' = \"v1\"\n",
    )
    .unwrap();
    std::fs::write(store.join("revision"), "r1\n").unwrap();

    local_project(&d, "p", "kits = [\"adds\"]\n");
    let f = load(&d.roots, "p").unwrap();
    let before = build(&d.roots, &f, &tools(&[&Adds])).unwrap();

    let world = World {
        maps: BTreeMap::from([(
            "p".to_owned(),
            MapInfo {
                class: MapScope::Multiplayer,
                tags: [jpt_key(A), jpt_key(B)].into_iter().map(|k| (k, None)).collect(),
            },
        )]),
        donors: BTreeMap::from([("halo3_camp".to_owned(), BTreeSet::from([only.clone()]))]),
        forks: BTreeMap::new(),
    };
    let take = |from: &str| {
        Patch::take("p-0001", "scen:halo3\\camp\\only", from, None, Maps::Names(vec!["p".into()])).unwrap()
    };
    let mut guard = |_: &TagKey, _: Option<&str>, _: &SetLine| -> Result<Option<String>, String> { Ok(None) };
    // A level no donor names is skipped, named.
    let (_, receipt) = patches::lower(&[take("halo3_nowhere")], &world, &mut guard).unwrap();
    assert_eq!(receipt.maps["p"].skips[0].why, "no map halo3_nowhere");
    let (lowered, receipt) = patches::lower(&[take("halo3_camp")], &world, &mut guard).unwrap();
    assert_eq!(receipt.maps["p"].applies, vec!["p-0001".to_owned()]);
    let source = "patches/p-0001.scen.yaml";

    let dir = d.roots.data.join("packages/p");
    let write = || {
        package(
            &dir,
            "p",
            Some(&spec_text("p", "kits = [\"adds\"]\n")),
            &tag_item(source, "halo3\\camp\\only", "p"),
            &[(source, std::str::from_utf8(&lowered.files[source]).unwrap())],
        )
    };
    write();
    let f = load(&d.roots, "p").unwrap();
    let after = build(&d.roots, &f, &tools(&[&Adds])).unwrap();
    // The variant names `dep`; the stale main file names nothing.
    assert_eq!(after.receipt.closure, before.receipt.closure + 2, "{:?}", after.receipt);
    let layers = &after.receipt.layers;
    assert!(layers.iter().any(|l| l.kind == "donor" && l.name.contains("halo3_camp@r1")), "{layers:?}");
    assert!(layers.iter().any(|l| l.kind == "taken" && l.name.contains("from halo3_camp@r1")), "{layers:?}");
    map::Map::from_reader(std::io::Cursor::new(after.bytes.as_slice())).unwrap();

    // The store converted again: a new build key.
    std::fs::write(store.join("revision"), "r2\n").unwrap();
    let f = load(&d.roots, "p").unwrap();
    let again = build(&d.roots, &f, &tools(&[&Adds])).unwrap();
    assert_ne!(again.receipt.key, after.receipt.key);

    // The variant gone: the build refuses, named, and never reads the main file.
    std::fs::remove_file(&v1).unwrap();
    let f = load(&d.roots, "p").unwrap();
    let e = open_stack(&d.roots, &f, false).err().unwrap().to_string();
    assert!(e.contains("taking scen:halo3\\camp\\only from halo3_camp") && e.contains("in no layer"), "{e}");
}
