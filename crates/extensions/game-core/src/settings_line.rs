//! The watermark's settings line (docs/apps/app/app-overlays.md,
//! "Watermark"): the `graphics.*` settings that change the picture, in
//! short labels, so a screenshot says how it was taken.
//!
//! ```text
//! Gfx Custom · Light Dynamic · LM Rebaked · LM Filter Bicubic · Shadows High · Refl Off · AO Off
//! ```
//!
//! The values are what the run uses now (`Store::get`), labelled as the
//! settings menu labels them. Under Lightmaps Rebaked the line also says
//! whether the loaded BSPs draw a matching bundle, a stale one or none,
//! from `lighting.state` ([`Bundle::from_state`]).

use serde_json::Value;
use settings::Store;

/// The rows the line lists, in order, with their short labels.
const ITEMS: &[(&str, &str)] = &[
    ("graphics.preset", "Gfx"),
    ("graphics.lighting", "Light"),
    ("graphics.lightmaps", "LM"),
    ("graphics.lightmap_filtering", "LM Filter"),
    ("graphics.shadows", "Shadows"),
    ("graphics.reflections", "Refl"),
    ("graphics.ambient_occlusion", "AO"),
    ("graphics.anti_aliasing", "AA"),
    ("graphics.texture_filtering", "Aniso"),
    ("graphics.clouds", "Clouds"),
    ("graphics.glamour", "Glamour"),
    ("graphics.sun_glare", "Glare"),
    ("graphics.sharpen", "Sharpen"),
    ("graphics.resolution", "Res"),
    ("graphics.fov", "FOV"),
    ("graphics.lod_distance", "LOD"),
];

/// Whether the loaded BSPs draw our lightmap bundle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bundle {
    /// `lighting.state` has not answered, or no BSP is loaded.
    #[default]
    Unknown,
    /// Every loaded BSP draws a bundle of its state.
    Loaded,
    /// No BSP has a matching bundle and at least one has a stale one.
    Stale,
    /// No BSP has a bundle; they draw the map's lightmaps.
    Missing,
    /// Some BSPs have a matching bundle: `have` of `total`.
    Partial { have: usize, total: usize },
    /// A loaded BSP's world refused the bundle it took (`installed`
    /// false): it draws the map's lightmaps under every row.
    Refused,
}

impl Bundle {
    /// `lighting.state`'s answer (`{"bsps": [{"source": "bundle" | "stale" | "retail", "installed": bool | null}]}`).
    pub fn from_state(v: &Value) -> Self {
        let Some(bsps) = v["bsps"].as_array().filter(|b| !b.is_empty()) else {
            return Self::Unknown;
        };
        if bsps.iter().any(|b| b["installed"] == false) {
            return Self::Refused;
        }
        let count = |s: &str| bsps.iter().filter(|b| b["source"] == s).count();
        let (total, have, stale) = (bsps.len(), count("bundle"), count("stale"));
        match (have, stale) {
            (h, _) if h == total => Self::Loaded,
            (0, s) if s > 0 => Self::Stale,
            (0, _) => Self::Missing,
            _ => Self::Partial { have, total },
        }
    }

    fn note(self) -> String {
        match self {
            Self::Unknown | Self::Loaded => String::new(),
            Self::Stale => " (stale)".into(),
            Self::Missing => " (no bundle)".into(),
            Self::Partial { have, total } => format!(" ({have}/{total} bundled)"),
            Self::Refused => " (bundle refused)".into(),
        }
    }
}

/// The line for `store`'s current values; a row the store does not hold is
/// left out.
pub fn line(store: &Store, bundle: Bundle) -> String {
    ITEMS
        .iter()
        .filter_map(|(key, short)| {
            let label = store.def(key)?.label(store.get(key)?);
            let note = if *key == "graphics.lightmaps" && label == "Rebaked" {
                bundle.note()
            } else {
                String::new()
            };
            Some(format!("{short} {label}{note}"))
        })
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> Store {
        Store::defaults(crate::setting_defs::ALL)
    }

    #[test]
    fn every_item_is_a_setting_the_store_lists() {
        for (key, _) in ITEMS {
            assert!(
                crate::setting_defs::ALL.iter().any(|d| d.key == *key),
                "{key} is not a setting"
            );
        }
    }

    #[test]
    fn the_line_names_each_row_as_the_menu_labels_it() {
        let s = store();
        s.set("graphics.lighting", settings::Value::Int(2)).unwrap();
        s.set("graphics.shadows", settings::Value::Int(1)).unwrap();
        let l = line(&s, Bundle::Loaded);
        assert!(l.starts_with("Gfx "), "{l}");
        assert!(
            l.contains("Light Dynamic \u{b7} LM Rebaked \u{b7} LM Filter Bicubic \u{b7} Shadows High"),
            "{l}"
        );
        assert!(l.contains("Refl Retail"), "{l}");
        assert!(l.contains("Res Native"), "{l}");
        assert!(l.contains("FOV 70"), "{l}");
        assert!(l.ends_with("LOD Highest"), "{l}");
    }

    #[test]
    fn a_rebaked_row_says_what_bundle_is_loaded() {
        let s = store();
        assert!(line(&s, Bundle::Stale).contains("LM Rebaked (stale) \u{b7}"));
        assert!(line(&s, Bundle::Missing).contains("LM Rebaked (no bundle) \u{b7}"));
        assert!(line(&s, Bundle::Partial { have: 2, total: 3 }).contains("LM Rebaked (2/3 bundled) \u{b7}"));
        assert!(line(&s, Bundle::Refused).contains("LM Rebaked (bundle refused) \u{b7}"));
        s.set("graphics.lightmaps", settings::Value::Int(0)).unwrap();
        assert!(line(&s, Bundle::Stale).contains("LM Retail \u{b7}"));
    }

    #[test]
    fn the_bundle_comes_from_lighting_state() {
        let state = |sources: &[&str]| {
            json!({"bsps": sources.iter().map(|s| json!({"source": s})).collect::<Vec<_>>()})
        };
        assert_eq!(Bundle::from_state(&json!({"bsps": []})), Bundle::Unknown);
        assert_eq!(Bundle::from_state(&state(&["bundle", "bundle"])), Bundle::Loaded);
        assert_eq!(Bundle::from_state(&state(&["stale", "retail"])), Bundle::Stale);
        assert_eq!(Bundle::from_state(&state(&["retail"])), Bundle::Missing);
        assert_eq!(
            Bundle::from_state(&state(&["bundle", "retail", "stale"])),
            Bundle::Partial { have: 1, total: 3 }
        );
        let refused = json!({"bsps": [
            {"source": "bundle", "installed": true},
            {"source": "bundle", "installed": false, "refused": "2 lightmap pages did not decode"},
        ]});
        assert_eq!(Bundle::from_state(&refused), Bundle::Refused, "a bundle the world did not bind draws nothing");
        let unsaid = json!({"bsps": [{"source": "bundle", "installed": null}]});
        assert_eq!(Bundle::from_state(&unsaid), Bundle::Loaded);
    }
}
