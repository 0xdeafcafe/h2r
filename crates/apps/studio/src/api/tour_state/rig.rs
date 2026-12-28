//! A private glTF source clip for exercising the real Rig Match importer.

use serde_json::{Value, json};
use studio_proto::code;

use super::failed;
use crate::App;
use crate::api::{MethodDef, Reply, def, err};

pub(super) const METHOD: MethodDef = def(
    "tour.rig_match",
    "Open an invented source clip as a stand-in for the Rig Match drawing. Requires an open character and isolated serve. The clip has original two-key motion and two unmatched finger names, and lives under the private run's data root.",
    r#"{}"#,
    r#"{"file":"string"}"#,
    r#"{}"#,
);

/// Two key times (0 and 61/30 s) and two quaternions (rest and a small turn).
const KEYS: &str =
    "data:application/octet-stream;base64,AAAAACEiAkAAAAAAAAAAAAAAAAAAAIA/AAAAAAAAAACsK/U9tSh+Pw==";

fn clip(names: &[String]) -> Value {
    let mut nodes: Vec<_> = names
        .iter()
        .map(|name| json!({"name": name, "translation": [0.0, 0.1, 0.0]}))
        .collect();
    nodes[0]["children"] = json!((1..nodes.len()).collect::<Vec<_>>());
    let channels: Vec<_> = (0..nodes.len())
        .map(|node| json!({"sampler": 0, "target": {"node": node, "path": "rotation"}}))
        .collect();
    json!({
        "asset": {"version": "2.0"},
        "nodes": nodes,
        "buffers": [{"uri": KEYS, "byteLength": 40}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 8},
            {"buffer": 0, "byteOffset": 8, "byteLength": 32}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [2.033333]},
            {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4"}
        ],
        "animations": [{"name": "wave", "samplers": [{"input": 0, "output": 1}], "channels": channels}]
    })
}

pub(super) fn open(app: &mut App, params: &Value) -> Reply {
    if !params.as_object().is_some_and(|p| p.is_empty()) {
        return Err(err(
            code::INVALID_PARAMS,
            "tour.rig_match takes no parameters",
        ));
    }
    let target = app
        .pose_nodes()
        .map_err(|why| err(code::REFUSED, why.to_string()))?;
    let mut names: Vec<_> = target
        .iter()
        .filter_map(|node| node.name.as_ref())
        .filter(|name| !name.is_empty() && !anim_edit::is_finger(name))
        .take(24)
        .cloned()
        .collect();
    names.insert(names.len().min(12), "LeftHandPinky1".to_owned());
    names.insert(names.len().min(21), "RightHandPinky1".to_owned());
    let dir = app.data_root().join("studio/tour");
    std::fs::create_dir_all(&dir).map_err(failed)?;
    let file = dir.join("wave.gltf");
    let bytes = serde_json::to_vec(&clip(&names)).map_err(failed)?;
    std::fs::write(&file, bytes).map_err(failed)?;
    app.match_open(&file)
        .map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({"file": file}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_imports_named_moving_bones() {
        let names = ["hips".to_owned(), "LeftHandPinky1".to_owned()];
        let bytes = serde_json::to_vec(&clip(&names)).unwrap();
        let file =
            std::env::temp_dir().join(format!("h2studio-rig-tour-{}.gltf", std::process::id()));
        std::fs::write(&file, bytes).unwrap();
        let source = anim_edit::read_gltf(&file, 0);
        std::fs::remove_file(file).unwrap();
        let source = source.unwrap();
        let moving = anim_edit::moving(&source.clip);
        assert_eq!(moving, [0, 1]);
        assert_eq!(
            source.clip.nodes()[1].name.as_deref(),
            Some("LeftHandPinky1")
        );
        assert_eq!(source.clip.frames(), 62);
    }
}
