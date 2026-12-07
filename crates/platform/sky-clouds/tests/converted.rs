//! The `clds` tag sources of `content/sky` hold the values of the YAML
//! documents they replaced (`tests/before/`, the documents as they were,
//! kept for this check; docs/engine/native-render/post/clouds.md, "The
//! cloud tag").
use serde_yaml_ng::Value;
use sky_clouds::SkyClouds;
use sky_clouds::tag::read_source;

fn here(path: &str) -> String {
    std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// An old document's layer and its painted list.
fn before(name: &str) -> (SkyClouds, Vec<String>) {
    let text = here(&format!("tests/before/{name}.clouds.yaml"));
    let Value::Mapping(mut map) = serde_yaml_ng::from_str::<Value>(&text).unwrap() else { panic!("{name}: a mapping") };
    let painted = map
        .remove("painted_clouds")
        .map(|v| serde_yaml_ng::from_value::<Vec<String>>(v).unwrap())
        .unwrap_or_default();
    let layer: SkyClouds = serde_yaml_ng::from_value(Value::Mapping(map)).unwrap();
    layer.check().unwrap();
    (layer, painted)
}

/// The painted layers an edits file adds to `clds:sky\clouds`.
fn edited_painted(path: &str) -> Vec<String> {
    let entries: Vec<Value> = serde_yaml_ng::from_str(&here(path)).unwrap();
    let mut out = Vec::new();
    for entry in entries {
        assert_eq!(entry["tag"].as_str(), Some(r"clds:sky\clouds"));
        for line in entry["set"].as_sequence().unwrap() {
            let value = line["value"].as_str().unwrap();
            out.push(value.strip_prefix("shad:").unwrap().to_owned());
        }
    }
    out
}

#[test]
fn each_tag_source_holds_the_values_of_the_document_it_replaced() {
    for name in ["ascension", "burial_mounds", "containment", "delta", "earth", "headlong", "multiplayer", "zanzibar"] {
        let (old, old_painted) = before(name);
        let (layer, mut painted) = read_source(&here(&format!("../../../content/sky/tags/{name}.clds.yaml")))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(layer, old, "{name}");
        if name == "multiplayer" {
            // On the two maps whose sky has the shader (the edits item).
            assert!(painted.is_empty(), "the shared source names no shader");
            painted = edited_painted("../../../content/sky/edits/coagulation.yaml");
        }
        assert_eq!(painted, old_painted, "{name}");
    }
}
