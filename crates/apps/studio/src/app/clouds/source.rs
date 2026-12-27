//! A cloud layer as the text of its tag's source, in both builds
//! (docs/engine/native-render/post/clouds.md, "The cloud tag").

use sky_clouds::SkyClouds;
use sky_clouds::tag::{FLAG_NAMES, LAYOUT};

use super::{COVERAGE, changed};

/// A number as a source writes it: the shortest form that reads back as
/// the same `f32`, a whole number with its `.0`.
pub fn yaml_num(v: f32) -> String {
    let s = format!("{v}");
    if s.contains(['.', 'e', 'E']) || s.contains("inf") || s.contains("NaN") { s } else { format!("{s}.0") }
}

/// The source's key of a field: a vector's (`wind` for `wind.x`), `flags`
/// for a flag.
pub(super) fn yaml_key(field: &str) -> &str {
    if FLAG_NAMES.contains(&field) { "flags" } else { field.split('.').next().unwrap_or(field) }
}

/// The source's value of `key` in `layer`: a number, a vector, or `flags`
/// as `[full_res]` (`None`: the line goes, every flag clear).
pub(super) fn yaml_value(layer: &SkyClouds, key: &str) -> Option<String> {
    if key == "flags" {
        let on: Vec<&str> = FLAG_NAMES.into_iter().filter(|name| layer.field(name) == Some(1.0)).collect();
        return (!on.is_empty()).then(|| format!("[{}]", on.join(", ")));
    }
    let parts: Vec<String> = LAYOUT
        .iter()
        .filter(|(n, _)| *n == key || n.strip_prefix(key).is_some_and(|r| r.starts_with('.')))
        .filter_map(|(n, _)| layer.field(n).map(yaml_num))
        .collect();
    match parts.len() {
        0 => None,
        1 => parts.into_iter().next(),
        _ => Some(format!("[{}]", parts.join(", "))),
    }
}

/// A new source's text: every field of `layer` off its default, coverage
/// always.
pub(in crate::app) fn source_text(map: &str, layer: &SkyClouds) -> String {
    format!(
        "# {map}'s cloud layer: the `clds` tag (docs/engine/native-render/post/clouds.md,\n# \"The cloud tag\"), added in ick. Every field by its definition name, a\n# field left out at its default.\n{}",
        fields_text(layer)
    )
}

/// Those fields with nothing said of them: what a map made here keeps in its
/// sky (`Sky::depth`).
pub(in crate::app) fn fields_text(layer: &SkyClouds) -> String {
    let mut text = String::from("fields:\n");
    let mut keys: Vec<&str> = vec![yaml_key(COVERAGE)];
    for f in changed(&SkyClouds::default(), layer) {
        let k = yaml_key(f);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    for k in keys {
        if let Some(v) = yaml_value(layer, k) {
            text.push_str(&format!("  {k}: {v}\n"));
        }
    }
    text
}
