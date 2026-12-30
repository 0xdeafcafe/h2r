//! Invented packages and light states only.
use super::*;
use content::package::{ManifestError, MapScope, Maps};

/// A fresh scratch folder under the system temp dir.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("h2-lightmap-recipe-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A package folder `id` with one `lightmap` item a recipe of `text`, for `maps`.
fn package(root: &Path, id: &str, maps: &str, text: &str) -> PathBuf {
    let dir = root.join(id);
    std::fs::create_dir_all(dir.join(RECIPE_DIR)).unwrap();
    std::fs::write(
        dir.join(MANIFEST_FILE),
        format!(
            "[package]\nformat = 1\nid = \"{id}\"\nname = \"{id}\"\n\n[[item]]\nkind = \"lightmap\"\nsource = \"lightmaps/{id}.lightmap.yaml\"\nmaps = {maps}\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join(RECIPE_DIR).join(format!("{id}{RECIPE_SUFFIX}")), text).unwrap();
    dir
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[test]
fn the_built_in_item_gives_every_map_the_default_recipe() {
    let stack = vec![repo().join(BUILT_IN)];
    for map in ["ascension", "maps/Lockout.map", "03a_oldmombasa", "mainmenu"] {
        let r = resolve(&stack, map);
        assert_eq!(r.problems, Vec::<String>::new(), "{map}");
        assert_eq!(r.recipe, Recipe::default(), "{map}");
        assert_eq!(r.from, vec!["lighting:lightmaps/default.lightmap.yaml".to_owned()]);
    }
    let d = Recipe::default();
    assert_eq!((d.density, d.shade_density, d.tier), (2, 1, Tier::Final));
    assert_eq!((d.sun_radius_deg, d.sky_gain, d.texels_per_metre), (2.0, 1.0, None));
}

#[test]
fn an_item_scoped_to_one_map_reaches_only_it() {
    let root = scratch("scoped");
    let all = package(&root, "a-all", "\"all\"", "density: 2\nshade_density: 4\n");
    let one = package(&root, "b-one", "[\"ascension\"]", "density: 4\nsky_gain: 1.5\n");
    let stack = vec![all, one];
    let asc = resolve(&stack, "maps/ascension.map");
    assert_eq!((asc.recipe.density, asc.recipe.sky_gain), (4, 1.5));
    assert_eq!(asc.from.len(), 2);
    let lockout = resolve(&stack, "lockout");
    assert_eq!((lockout.recipe.density, lockout.recipe.sky_gain), (2, 1.0));
    assert_eq!(lockout.from, vec!["a-all:lightmaps/a-all.lightmap.yaml".to_owned()]);
    // A later item changes only the fields it names.
    assert_eq!(asc.recipe.shade_density, 4);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_bad_recipe_is_skipped_by_name() {
    let root = scratch("bad");
    let bad = package(&root, "bad", "\"all\"", "density: 3\n");
    let r = resolve(&[bad], "lockout");
    assert_eq!(r.recipe, Recipe::default());
    assert_eq!(r.problems.len(), 1);
    assert!(r.problems[0].contains("density"), "{:?}", r.problems);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn removed_fields_reject_the_whole_item_and_identify_its_source() {
    let root = scratch("removed");
    for (field, value) in [("fill", "1.0"), ("calibrate", "retail")] {
        let text = format!("density: 4\n{field}: {value}\n");
        let bad = package(&root, field, "\"all\"", &text);
        let r = resolve(&[bad], "lockout");
        assert_eq!(r.recipe, Recipe::default());
        assert!(r.from.is_empty());
        assert_eq!(r.problems.len(), 1);
        let error = &r.problems[0];
        assert!(error.contains(&format!("{field}:lightmaps/{field}.lightmap.yaml")), "{error}");
        assert!(error.contains(&format!("unknown field `{field}`")), "{error}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_recipe_knows_every_field_by_name() {
    let doc = RecipeDoc::parse("format: 1\ndensity: 4\nsun_radius_deg: 0.5\nsky_gain: 0.0\ntier: standard\n").unwrap();
    let r = doc.over(Recipe::default());
    assert_eq!((r.density, r.sun_radius_deg, r.sky_gain, r.tier), (4, 0.5, 0.0, Tier::Standard));
    assert_eq!(RecipeDoc::parse("").unwrap(), RecipeDoc::default());
    assert!(RecipeDoc::parse("densty: 2\n").is_err());
    assert!(RecipeDoc::parse("format: 2\n").unwrap_err().contains("format"));
    assert!(RecipeDoc::parse("sky_gain: -1\n").unwrap_err().contains("sky_gain"));
    assert!(RecipeDoc::parse("sun_radius_deg: 0\n").unwrap_err().contains("sun_radius_deg"));
    assert!(RecipeDoc::parse("tier: best\n").is_err());
    assert_eq!(RecipeDoc::parse("shade_density: 8\n").unwrap().over(Recipe::default()).shade_density, 8);
    assert!(RecipeDoc::parse("shade_density: 3\n").unwrap_err().contains("shade_density"));
}

#[test]
fn the_stack_is_the_built_in_package_then_the_users_in_set_order_less_the_off() {
    let root = scratch("stack");
    let data = root.join("data");
    let packages = data.join("packages");
    package(&packages, "zeta", "\"all\"", "");
    package(&packages, "alpha", "\"all\"", "");
    package(&packages, "off-one", "\"all\"", "");
    std::fs::write(packages.join(SET_FILE), "order = [\"zeta\"]\noff = [\"off-one\"]\n").unwrap();
    let names: Vec<String> = stack(&repo(), &data)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["lighting", "zeta", "alpha"]);
    let _ = std::fs::remove_dir_all(&root);
}

fn lights(sky_yaw: f32) -> Vec<(String, Vec<u8>)> {
    vec![
        ("sky[0] sky\\day".into(), sky_yaw.to_le_bytes().to_vec()),
        ("fixture[0] lights\\lamp".into(), vec![1, 2, 3]),
    ]
}

fn hash(recipe: &Recipe, lights: &[(String, Vec<u8>)], structure: u32) -> Sha256 {
    state_hash(&StateInputs {
        recipe,
        map_checksum: 7,
        structure_checksum: structure,
        lights,
        version: BAKE_VERSION,
    })
}

#[test]
fn a_patched_sky_changes_the_hash_and_the_tier_does_not() {
    let r = Recipe::default();
    let base = hash(&r, &lights(0.5), 9);
    assert_eq!(base, hash(&r, &lights(0.5), 9));
    assert_ne!(base, hash(&r, &lights(0.6), 9), "a patched sky's yaw");
    assert_ne!(base, hash(&r, &lights(0.5)[..1], 9), "a fixture removed");
    assert_ne!(base, hash(&r, &lights(0.5), 10), "another structure");
    assert_ne!(base, hash(&Recipe { density: 4, ..r }, &lights(0.5), 9));
    assert_ne!(base, hash(&Recipe { shade_density: 2, ..r }, &lights(0.5), 9));
    assert_ne!(base, hash(&Recipe { sky_gain: 2.0, ..r }, &lights(0.5), 9));
    assert_ne!(base, hash(&Recipe { sun_radius_deg: 0.5, ..r }, &lights(0.5), 9));
    assert_eq!(base, hash(&Recipe { tier: Tier::Standard, ..r }, &lights(0.5), 9), "a tier is not a state");
    let other_version = state_hash(&StateInputs {
        recipe: &r,
        map_checksum: 7,
        structure_checksum: 9,
        lights: &lights(0.5),
        version: BAKE_VERSION + 1,
    });
    assert_ne!(base, other_version);
}

#[test]
fn tiers_rank_and_take_their_density() {
    assert!(Tier::rank("final") > Tier::rank("standard"));
    assert!(Tier::rank("standard") > Tier::rank("preview"));
    assert!(Tier::rank("preview") > Tier::rank("draft"));
    assert_eq!(Tier::parse("preview"), Some(Tier::Preview));
    assert_eq!(Tier::rank("import"), 0);
    let r = Recipe { density: 4, ..Recipe::default() };
    assert_eq!((Tier::Standard.density(&r), Tier::Final.density(&r)), (1, 4));
    assert_eq!(Tier::Preview.density(&r), 1);
}

#[test]
fn texels_per_metre_reads_hashes_and_scales_by_tier() {
    let doc = RecipeDoc::parse("texels_per_metre: 24").unwrap();
    let r = doc.over(Recipe::default());
    assert_eq!(r.texels_per_metre, Some(24.0));
    assert!(RecipeDoc::parse("texels_per_metre: 0").is_err());
    assert!(RecipeDoc::parse("texels_per_metre: -3").is_err());
    let base = hash(&Recipe::default(), &lights(0.5), 9);
    assert_ne!(base, hash(&r, &lights(0.5), 9), "a target is a state");
    // Final's density is 2: Standard's pages are half as wide, so half the texels a metre.
    assert_eq!(r.texels_per_metre_at(Tier::Final), Some(24.0));
    assert_eq!(r.texels_per_metre_at(Tier::Standard), Some(12.0));
    assert_eq!(Recipe::default().texels_per_metre_at(Tier::Final), None, "the default fills the pages");
}

#[test]
fn scope_words_take_their_maps() {
    assert!(Maps::Scope(MapScope::Campaign).takes("03a_oldmombasa"));
    assert!(!Maps::Scope(MapScope::Campaign).takes("zanzibar"));
    assert!(Maps::Scope(MapScope::Multiplayer).takes("maps\\zanzibar.map"));
    assert!(Maps::Names(vec!["Ascension".into()]).takes("ascension"));
    assert!(Maps::Scope(MapScope::All).takes("anything"));
}

/// Halo 2 and Halo 3 both have a `zanzibar`, and Halo 1 and Halo 2 a
/// `beavercreek`: the light of one is not the light of the other.
#[test]
fn a_recipe_is_for_the_level_of_its_own_game() {
    let root = scratch("games");
    let pkg = package(&root, "mine", "[\"zanzibar\"]", "density: 4\n");
    let from = |map: &str| resolve(&[pkg.clone()], map).from.len();
    assert_eq!((from("zanzibar"), from("maps/Zanzibar.map")), (1, 1));
    for other in ["halo3/zanzibar", "halo3_zanzibar.map"] {
        assert_eq!(from(other), 0, "{other}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_manifest_refuses_a_bundle_or_a_transport_cache() {
    for file in ["lightmaps/x.h2lm", "transport.h2gi", "lightmaps/x.h2lb"] {
        let text = format!(
            "[package]\nformat = 1\nid = \"p\"\nname = \"p\"\n\n[[item]]\nkind = \"data\"\nsource = \"{file}\"\n"
        );
        assert!(
            matches!(Manifest::from_toml(&text), Err(ManifestError::Forbidden { .. })),
            "{file}"
        );
    }
}
