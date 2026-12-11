//! The lightmaps-on-disk read over invented bundle folders.
use super::*;
use crate::play::testing::Temp;

fn bundle(data: &Path, folder: &str, name: &str, bytes: usize) -> PathBuf {
    let dir = data.join("lightmaps").join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, vec![0u8; bytes]).unwrap();
    file
}

#[test]
fn a_bsps_newest_bundle_is_its_lightmap() {
    let t = Temp::new("lightmap-disk");
    bundle(&t.0, "ascension-bsp0", "aaa.h2lm", 10);
    let live = bundle(&t.0, "ascension-bsp1", "bbb.h2lm", 20);
    std::fs::write(level_packs::live_bounce::LiveBounce::path_beside(&live), b"x").unwrap();
    // Another map's, and a map whose name starts with this one's.
    bundle(&t.0, "ascension2-bsp0", "ccc.h2lm", 5);
    bundle(&t.0, "other-bsp0", "ddd.h2lm", 5);
    std::fs::create_dir_all(t.0.join("lightmaps/ascension-bsp2")).unwrap();
    let disk = read_disk(&t.0, "ascension");
    assert_eq!(disk.iter().map(|b| b.bsp).collect::<Vec<_>>(), [0, 1], "an empty folder is no lightmap");
    assert_eq!((disk[0].state.as_str(), disk[0].bytes, disk[0].live_bounce), ("aaa", 10, false));
    assert_eq!((disk[1].state.as_str(), disk[1].bytes, disk[1].live_bounce), ("bbb", 20, true));
    assert!(disk[0].baked_ms.is_some());
    let j = disk[1].json();
    assert_eq!((j["baked"].clone(), j["live_bounce"].clone()), (json!(true), json!(true)));
    assert!(read_disk(&t.0, "nothing").is_empty());
}

#[test]
fn a_recipe_save_marks_the_bakes_out_of_date() {
    let mut app = App::new();
    assert_eq!(app.lightmaps_stale(), None);
    app.light_bake.rebake_needed = true;
    assert_eq!(app.lightmaps_stale(), Some("Out of date: the recipe changed since"));
    assert_eq!(app.lightmaps_json(None)["stale"], "Out of date: the recipe changed since");
}

#[test]
fn the_world_offers_texel_density_among_its_shadings() {
    let ids: Vec<String> = shadings().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(ids, ["game", "flat", "lightmap", "lightmap_density", "collision"]);
}
