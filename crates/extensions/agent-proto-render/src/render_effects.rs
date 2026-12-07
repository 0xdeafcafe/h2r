//! `render.effects` (docs/extensions/agent/agent-api-render-checks.md,
//! "render.effects"): the contrail ribbons, effect quads, billboards (light
//! volume samples, lens flare reflections) and weather plates of the last
//! sealed frame's views, each with the material the ribbon stage draws it
//! with and its first vertex.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderEffectsParams {
    /// Only the items of this view (its index in the sealed frame).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<u32>,
    /// Only the items of this kind: `ribbon`, `quad`, `light_volume`,
    /// `reflection` or `weather_plate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// At most this many items (default 100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One effect item of a view, as the ribbon stage draws it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderEffect {
    /// The view's index in the sealed frame, and the item's in its list.
    pub view: u32,
    pub index: u32,
    /// `ribbon`, `quad`, `light_volume`, `reflection` or `weather_plate`.
    pub kind: String,
    /// A ribbon's or quad's `effect` datum index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<u32>,
    /// The bitmap tag's datum (hex) and name, and the image.
    pub bitmap: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitmap_name: Option<String>,
    pub image: i32,
    /// The blend mode (`0x000142f0`'s index) and what it draws as.
    pub blend: i32,
    pub blend_name: String,
    /// Material block `+0x28` (bit 1 the three-stage combiner) and `+0x2e`.
    pub flags: u32,
    pub map_flags: u32,
    pub depth_tested: bool,
    pub vertices: u32,
    /// The first vertex's position and its `D3DCOLOR` (hex `AARRGGBB`),
    /// none for a vertex format without one.
    pub position: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// The bitmap's registered image: its size and its texels' mean RGBA
    /// (0..255), none when the game has not registered it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitmap_size: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitmap_mean: Option<[f32; 4]>,
    /// Whether the stage draws it, and why not.
    pub drawn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// A weather plate's own words: none for the other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<RenderEffectPlate>,
}

/// A weather plate's layers and sheet, as the game gives them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderEffectPlate {
    /// Each layer's scroll as the game gives it, then as the stage draws
    /// it (taken into `[0, 1)`; the sampler wraps).
    pub scroll: [[f32; 2]; 3],
    pub drawn_scroll: [[f32; 2]; 3],
    /// Each layer's coordinates span `-size` to `size` over the sheet.
    pub size: [f32; 3],
    pub tint: [f32; 3],
    /// The sheet's window in guest pixels: left, top, right, bottom.
    pub window: [i16; 4],
    /// The element's two depth words (`+0x80`, `+0x84`) the placement
    /// reads.
    #[serde(default)]
    pub extent: [f32; 2],
    /// The sheet's view depth in world units: the plate draws over what
    /// lies further than this. None when the placement refuses the plate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f32>,
}

/// `render.effects`' answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderEffects {
    /// The sealed frame the items are of; none before one sealed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<u64>,
    /// Items of the kept views and kinds, before the limit.
    pub total: u32,
    pub items: Vec<RenderEffect>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_effects_params_take_a_view_a_kind_and_a_limit() {
        let p: RenderEffectsParams =
            serde_json::from_value(serde_json::json!({"view": 0, "kind": "ribbon", "limit": 3})).unwrap();
        assert_eq!((p.view, p.kind.as_deref(), p.limit), (Some(0), Some("ribbon"), Some(3)));
        assert_eq!(serde_json::from_value::<RenderEffectsParams>(serde_json::json!({})).unwrap(), RenderEffectsParams::default());
        assert!(serde_json::from_value::<RenderEffectsParams>(serde_json::json!({"object": 1})).is_err());
    }

    #[test]
    fn an_item_leaves_out_what_it_does_not_have() {
        let e = RenderEffect { kind: "light_volume".into(), blend: 3, drawn: true, ..Default::default() };
        let v = serde_json::to_value(&e).unwrap();
        assert!(v.get("owner").is_none() && v.get("refused").is_none() && v.get("bitmap_mean").is_none(), "{v}");
        assert!(v.get("plate").is_none(), "{v}");
        assert_eq!(serde_json::from_value::<RenderEffect>(v).unwrap(), e);
        let plated = RenderEffect { kind: "weather_plate".into(), plate: Some(RenderEffectPlate { size: [2.0; 3], ..Default::default() }), ..e };
        let v = serde_json::to_value(&plated).unwrap();
        assert_eq!(v["plate"]["size"], serde_json::json!([2.0, 2.0, 2.0]));
        assert_eq!(serde_json::from_value::<RenderEffect>(v).unwrap(), plated);
    }
}
