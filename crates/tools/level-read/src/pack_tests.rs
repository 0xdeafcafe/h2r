//! The pack's own files, on invented structures and pictures; no disc.
use content::package::{Manifest, Package};
use structure_pack::Stand;
use structure_pack::pack::{PACKAGE, Summary};

use super::*;

fn recipe(key: &str, level: &str) -> Recipe {
    let text = format!(
        "format = 1\n[[level]]\nname = \"{level}\"\ntitle = \"One\"\nstyle = \"human\"\n\
         [[structure]]\nkey = \"{key}\"\nname = \"One\"\nlevel = \"{level}\"\nstyle = \"human\"\n\
         kind = \"base\"\nground = 0.0\ncut = [{{ rooms = [1] }}]\n"
    );
    Recipes::parse(&text).unwrap().structures.remove(0)
}

fn row(key: &str) -> Row {
    Row {
        summary: Summary {
            recipe: recipe(key, "lockout"),
            from: "Lockout".into(),
            size: [2.0, 3.0, 4.0],
            triangles: 1,
            objects: 0,
            holes_closed: 1,
            holes_left: 2,
            joints: 1,
            rims: 0,
            solid_faces: 0,
            ladders: 0,
            open: 0.0,
            open_objects: 1,
            things: Vec::new(),
            parted: 0,
            missing: vec!["glass".into()],
        },
        pictures: vec![format!("{TEXTURES}/{key}.png")],
    }
}

#[test]
fn a_structure_a_level_uses_is_built_too() {
    let t = tempfile::tempdir().unwrap();
    let mut used = Placements::default();
    let stand = Stand {
        at: [0.0; 3],
        turn: 0.0,
    };
    used.add(&recipe("theirs", "lockout"), stand);
    let dir = content::store::maps_dir(t.path()).join("yard/sources/yard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(placed::FILE), used.to_toml()).unwrap();
    let recipes = with_used(Recipes::built_in().unwrap(), t.path());
    assert!(recipes.structures.iter().any(|r| r.key == "theirs"));
}

#[test]
fn the_package_says_it_is_from_the_disc_and_keeps_only_what_it_lists() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path();
    let put = |name: &str| write_atomic(&dir.join(name), b"x").unwrap();
    let index = Index {
        structures: vec![row("kept")],
        ..Index::default()
    };
    [file_of("kept"), picture_of("kept"), file_of("gone")]
        .iter()
        .for_each(|name| put(name));
    put("textures/kept.png");
    put("textures/gone.png");
    finish(dir, &index).unwrap();
    for (name, there) in [
        (file_of("kept"), true),
        (picture_of("kept"), true),
        ("textures/kept.png".into(), true),
        (file_of("gone"), false),
        ("textures/gone.png".into(), false),
    ] {
        assert_eq!(dir.join(&name).is_file(), there, "{name}");
    }
    let text = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let manifest = Manifest::from_toml(&text(MANIFEST_FILE)).unwrap();
    let lock = Lock::from_toml(&text(LOCK_FILE)).unwrap();
    let package = Package::new(manifest, lock).unwrap();
    assert!(package.manifest.package.built_from_disc);
    assert_eq!(package.manifest.package.id, PACKAGE);
    assert_eq!(had(dir).unwrap(), index);

    let read =
        || [INDEX, "package.toml", "package.lock"].map(|f| std::fs::read(dir.join(f)).unwrap());
    let before = read();
    assert!(disc_mark::holds(&before[0]));
    finish(dir, &index).unwrap();
    assert_eq!(read(), before);
}

#[test]
fn the_order_is_the_recipe_files_however_it_was_built() {
    let mut recipes = Recipes::built_in().unwrap();
    recipes.structures = vec![recipe("b", "lockout"), recipe("a", "lockout")];
    let mut index = Index::default();
    index.renew(["z", "a", "y", "b"].map(row).into());
    in_order(&mut index, &recipes);
    let keys = index.structures.iter().map(|r| &r.summary.recipe.key);
    assert_eq!(keys.collect::<Vec<_>>(), ["b", "a", "y", "z"]);
}

#[test]
fn only_what_the_pack_lacks_is_cut_and_each_once() {
    let index = Index {
        structures: vec![row("kept"), row("changed")],
        ..Index::default()
    };
    let changed = Recipe {
        ground: 1.0,
        ..recipe("changed", "lockout")
    };
    let renamed = Recipe {
        name: "Another name".into(),
        ..recipe("kept", "lockout")
    };
    let asked = [
        renamed,
        changed,
        recipe("new", "zanzibar"),
        recipe("new", "zanzibar"),
    ];
    let keys: Vec<&str> = missing(&index, &asked)
        .iter()
        .map(|r| r.key.as_str())
        .collect();
    assert_eq!(keys, ["changed", "new"]);
}

#[test]
fn a_pack_that_does_not_read_is_never_written_over() {
    let t = tempfile::tempdir().unwrap();
    assert_eq!(
        had(t.path()).unwrap(),
        Index::default(),
        "none is an empty one"
    );
    write_atomic(&t.path().join(INDEX), b"not a list").unwrap();
    assert!(format!("{:#}", had(t.path()).unwrap_err()).contains("h2 structures pack"));
    let old = Index {
        format: 1,
        structures: vec![row("kept")],
    };
    write_atomic(&t.path().join(INDEX), &disc_mark::seal(&old.encode())).unwrap();
    assert_eq!(had(t.path()).unwrap(), Index::default(), "an older build's is cut again");
    let newer = Index {
        format: structure_pack::pack::FORMAT + 1,
        structures: vec![row("kept")],
    };
    write_atomic(&t.path().join(INDEX), &disc_mark::seal(&newer.encode())).unwrap();
    let why = format!("{:#}", had(t.path()).unwrap_err());
    assert!(why.contains("a newer build cut it"), "{why}");
}

#[test]
fn a_build_from_the_disc_leaves_the_levels_it_does_not_have() {
    let t = tempfile::tempdir().unwrap();
    let whole = |level: &str| {
        let row = LevelRow {
            name: level.into(),
            title: "One".into(),
            style: structure_pack::Style::Human,
            ground: Vec::new(),
            built: Vec::new(),
            rock: Vec::new(),
        };
        structure_pack::whole::recipe(&row, 0, None)
    };
    let [own, other] = [whole("lockout"), whole("other_level")];
    let of = |recipe: &Recipe| {
        let mut row = row(&recipe.key);
        row.summary.recipe = recipe.clone();
        row
    };
    let index = Index {
        structures: vec![of(&own), of(&other), row("tower")],
        ..Index::default()
    };
    write_atomic(&t.path().join(INDEX), &disc_mark::seal(&index.encode())).unwrap();
    let recipes = Recipes::built_in().unwrap();
    let kept = brought(t.path(), &recipes).structures;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].summary.recipe, other);

    // A shared map that names one of the disc's has it cut from the disc.
    assert_eq!(missing(&index, &[own]), Vec::<&Recipe>::new());
}
