//! The play-space files `h2 playspace` and `h2 h1 playspace` write: a
//! profile's histograms as JSON, and one line per space with its features.
//! `pathfind::metrics` reads none of it back; the generator's tuning reads
//! it (docs/formats/pathfind/play-space-metrics.md).

use crate::metrics::{HISTOGRAMS, Profile, Tile};

/// The profile file: the maps it came from, the bin edges and each
/// histogram's shares.
pub fn profile(maps: &[String], p: &Profile) -> serde_json::Value {
    let histograms: serde_json::Map<String, serde_json::Value> = HISTOGRAMS
        .iter()
        .zip(&p.histograms)
        .map(|((label, edges), h)| {
            (label.to_string(), serde_json::json!({ "edges": edges, "share": h.iter().map(round).collect::<Vec<_>>() }))
        })
        .collect();
    serde_json::json!({ "maps": maps, "samples": p.samples, "histograms": histograms })
}

/// One space of a `--tiles` file: its map's profile shape plus `features`.
pub fn tile(map: &str, t: &Tile) -> serde_json::Value {
    let mut v = profile(&[map.to_owned()], &t.profile);
    v["features"] = serde_json::json!(t.features.iter().map(round).collect::<Vec<_>>());
    v
}

/// Three decimals, as every share and feature is written.
pub fn round(v: &f32) -> f64 {
    (f64::from(*v) * 1000.).round() / 1000.
}
