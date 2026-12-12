//! `render.sun.coverage`: where the dynamic sun shadow's maps are
//! (docs/extensions/agent/agent-api-render.md, "render.sun.coverage").

use serde::{Deserialize, Serialize};

/// `render.sun.coverage`' answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderSunCoverage {
    /// `null` when the renderer has no sun shadow to report: before the
    /// first planned frame, or when the last planned frame cast none.
    pub coverage: Option<SunShadowCoverage>,
}

/// The static and moving-caster maps as the last planned frame left them.
/// World units; `to_light` is a unit vector towards the casting light.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SunShadowCoverage {
    /// The point the static map was fitted over.
    pub centre: [f32; 3],
    /// Half the static map's width, along the light's two axes.
    pub half: f32,
    /// World size of one static texel.
    pub texel: f32,
    /// The light the static map being read was drawn for.
    pub to_light: [f32; 3],
    /// A staged redraw of the static map; `null` when the map is whole.
    pub redraw: Option<SunShadowRedraw>,
    /// The moving-caster map's centre (the camera).
    pub moving_centre: [f32; 3],
    pub moving_half: f32,
    pub moving_texel: f32,
    /// The view depths at which the shadow starts to fade and ends.
    pub fade: [f32; 2],
}

/// A staged redraw of the static map in progress.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SunShadowRedraw {
    /// Bands drawn, of `bands`.
    pub bands_done: u32,
    pub bands: u32,
    /// The light the new map is drawn for.
    pub to_light: [f32; 3],
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn no_shadow_and_a_whole_map_are_explicit_nulls() {
        assert_eq!(
            serde_json::to_value(RenderSunCoverage::default()).unwrap(),
            json!({ "coverage": null })
        );
        let whole = RenderSunCoverage {
            coverage: Some(SunShadowCoverage::default()),
        };
        let v = serde_json::to_value(&whole).unwrap();
        assert_eq!(v["coverage"]["redraw"], Value::Null);
        assert!(v["coverage"].as_object().unwrap().contains_key("redraw"));
        assert_eq!(
            serde_json::from_value::<RenderSunCoverage>(v).unwrap(),
            whole
        );
    }
}
