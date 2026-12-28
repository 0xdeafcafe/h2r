//! A cloud layer as the text of its tag's source, in both builds
//! (docs/engine/native-render/post/clouds.md, "The cloud tag").

use sky_clouds::SkyClouds;
use sky_clouds::tag::write_source;

/// A new source's text: every field of `layer` off its default, coverage
/// always.
pub(in crate::app) fn source_text(map: &str, layer: &SkyClouds) -> String {
    format!(
        "# {map}'s cloud layer: the `clds` tag (docs/engine/native-render/post/clouds.md,\n# \"The cloud tag\"), added in ick. Every field by its definition name, a\n# field left out at its default.\n{}",
        write_source(layer, &[])
    )
}
