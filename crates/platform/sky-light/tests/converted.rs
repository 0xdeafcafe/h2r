//! The `wrld` tag sources of `content/sky` hold the worlds of the YAML
//! documents they replaced (`tests/before/`, the documents as they were,
//! kept for this check; docs/engine/native-render/post/clouds.md, "The
//! cloud tag").
use sky_light::world::SkyWorld;
use sky_light::world::tag::read_source;

fn here(path: &str) -> String {
    std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn each_tag_source_holds_the_world_of_the_document_it_replaced() {
    for name in ["alpha", "delta", "earth", "fixed", "valhalla", "zanzibar"] {
        let old = SkyWorld::parse(&here(&format!("tests/before/{name}.world.yaml"))).unwrap();
        let new = read_source(&here(&format!("../../../content/sky/tags/{name}.wrld.yaml"))).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(new, old, "{name}");
    }
}
