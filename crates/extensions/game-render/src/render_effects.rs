//! `render.effects`' source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.effects"): the contrail ribbons, effect quads, billboards and
//! weather plates of the last sealed frame's views
//! (`render_bridge::scene_step::last`), each with the material the ribbon
//! stage draws it with (`native_render::frame_graph`'s `ribbons`), its
//! first vertex, and the bitmap the game registered for it
//! (`native_render::effect_bitmaps`). CPU only.

use agent_proto_render::{RenderEffect, RenderEffectPlate, RenderEffects, RenderEffectsParams};
use frame_scene::FrameScene;
use frame_scene::effect::{BillboardPass, EffectItem, EffectMaterial};
use native_render::ribbon_draw::{self, PLATE_BLEND, RIBBON_STRIDE};

/// Items an answer holds when the params give no limit.
const DEFAULT_LIMIT: usize = 100;

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_effects_source(source);
}

fn source(p: &RenderEffectsParams) -> Result<RenderEffects, String> {
    let Some(scene) = render_bridge::scene_step::last() else {
        return Ok(RenderEffects::default());
    };
    Ok(answer(&scene, p, &|datum| crate::native_effect_items::bitmap_name(datum)))
}

/// The bitmap's size and its level 0 texels' mean RGBA, when registered.
fn bitmap_stats(m: &EffectMaterial) -> Option<([u32; 2], [f32; 4])> {
    let b = native_render::effect_bitmaps::get(m.bitmap, m.image)?;
    let texels = b.image.rgba.chunks_exact(4);
    let n = texels.len().max(1) as f64;
    let mut sum = [0f64; 4];
    for t in texels {
        for (s, c) in sum.iter_mut().zip(t) {
            *s += f64::from(*c);
        }
    }
    let mean = sum.map(|s| ((s / n) * 10.0).round() as f32 / 10.0);
    Some(([b.image.width, b.image.height], mean))
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    bytes.get(at..at + 4).map_or(0.0, |b| f32::from_le_bytes(b.try_into().expect("four bytes")))
}

/// One item as the stage draws it; none for a particle (`render.particles`).
fn row(view: u32, index: u32, item: &EffectItem, camera: &frame_scene::RenderCamera) -> Option<RenderEffect> {
    let (kind, owner, material, depth_tested, vertices, position, colour) = match item {
        EffectItem::Ribbon(r) => {
            let colour = (r.stride == RIBBON_STRIDE)
                .then(|| r.vertices.get(20..24).map(|c| u32::from_le_bytes(c.try_into().expect("four bytes"))))
                .flatten();
            let position = [f32_at(&r.vertices, 0), f32_at(&r.vertices, 4), f32_at(&r.vertices, 8)];
            let n = r.vertices.len() / (r.stride.max(1) as usize);
            ("ribbon", Some(u32::from(r.effect)), r.material, true, n, position, colour)
        }
        EffectItem::Quad(q) => {
            let position = [f32_at(&q.vertices, 0), f32_at(&q.vertices, 4), f32_at(&q.vertices, 8)];
            let n = q.vertices.len() / (q.stride.max(1) as usize);
            ("quad", Some(u32::from(q.effect)), q.material, true, n, position, None)
        }
        EffectItem::Billboard(b) => {
            let kind = match b.pass {
                BillboardPass::LightVolume => "light_volume",
                BillboardPass::Reflection { .. } => "reflection",
            };
            (kind, None, b.material, b.depth_tested, 4, b.position, Some(b.colour))
        }
        EffectItem::WeatherPlate(w) => {
            let material = EffectMaterial { bitmap: w.bitmaps[0], image: 0, blend: PLATE_BLEND, flags: 0, map_flags: 0 };
            ("weather_plate", Some(u32::from(w.element)), material, true, 4, [0.0; 3], None)
        }
        EffectItem::Particle(_) => return None,
    };
    let bytes = match item {
        EffectItem::Ribbon(r) => Some((r.stride, r.vertices.len())),
        EffectItem::Quad(q) => Some((q.stride, q.vertices.len())),
        EffectItem::Billboard(_) => Some((RIBBON_STRIDE, 4 * RIBBON_STRIDE as usize)),
        _ => None,
    };
    let stats = bitmap_stats(&material);
    let refused = match bytes {
        Some((stride, len)) => ribbon_draw::refused(&material, stride, len),
        None => None,
    }
    .or(stats.is_none().then_some("bitmap_unregistered"));
    Some(RenderEffect {
        view,
        index,
        kind: kind.to_owned(),
        owner,
        bitmap: format!("{:#010x}", material.bitmap),
        bitmap_name: None,
        image: i32::from(material.image),
        blend: i32::from(material.blend),
        blend_name: ribbon_draw::blend_name(material.blend).to_owned(),
        flags: u32::from(material.flags),
        map_flags: u32::from(material.map_flags),
        depth_tested,
        vertices: vertices as u32,
        position,
        colour: colour.map(|c| format!("{c:#010x}")),
        bitmap_size: stats.map(|s| s.0),
        bitmap_mean: stats.map(|s| s.1),
        drawn: refused.is_none(),
        refused: refused.map(str::to_owned),
        plate: match item {
            EffectItem::WeatherPlate(w) => Some(RenderEffectPlate {
                scroll: w.scroll,
                drawn_scroll: w.scroll.map(|s| s.map(native_render::weather_scene::wrapped)),
                size: w.size,
                tint: w.tint,
                window: w.window,
                extent: w.extent,
                depth: native_render::weather_scene::placed(w, camera.near, camera.far).map(|p| p.depth),
            }),
            _ => None,
        },
    })
}

/// The items of `scene` the params keep, `name` naming their bitmaps.
fn answer(scene: &FrameScene, p: &RenderEffectsParams, name: &dyn Fn(u32) -> Option<String>) -> RenderEffects {
    let limit = p.limit.map_or(DEFAULT_LIMIT, |l| l as usize);
    let mut items = Vec::new();
    let mut total = 0;
    for (v, view) in scene.views.iter().enumerate() {
        if p.view.is_some_and(|w| w as usize != v) {
            continue;
        }
        for (i, item) in view.effects.items().iter().enumerate() {
            let Some(mut r) = row(v as u32, i as u32, item, &view.camera) else { continue };
            if p.kind.as_deref().is_some_and(|k| k != r.kind) {
                continue;
            }
            total += 1;
            if items.len() < limit {
                r.bitmap_name = u32::from_str_radix(r.bitmap.trim_start_matches("0x"), 16).ok().and_then(name);
                items.push(r);
            }
        }
    }
    RenderEffects { frame: Some(scene.id.frame), total, items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::effect::{Billboard, Ribbon};
    use frame_scene::{RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};

    const MATERIAL: EffectMaterial = EffectMaterial { bitmap: 0xe123_0002, image: 0, blend: 3, flags: 2, map_flags: 0 };

    fn scene() -> std::sync::Arc<FrameScene> {
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        let mut vertices = Vec::new();
        for i in 0..4u32 {
            for c in [i as f32, 2.0, 3.0, 0.0, 1.0] {
                vertices.extend(c.to_le_bytes());
            }
            vertices.extend(0xff20_4060u32.to_le_bytes());
        }
        let mut b = SceneBuilder::default();
        b.begin(SceneId { frame: 9, ..Default::default() });
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        b.push_effect(EffectItem::Ribbon(Ribbon { effect: 5, vertices, stride: 24, material: MATERIAL })).unwrap();
        b.push_effect(EffectItem::Billboard(Billboard {
            position: [8.0, 0.0, 1.0],
            extent: [1.0, 1.0],
            turn: [1.0, 0.0],
            colour: 0x80ff_6262,
            depth_tested: true,
            pass: BillboardPass::LightVolume,
            material: EffectMaterial { blend: 8, ..MATERIAL },
        }))
        .unwrap();
        b.seal(Stamp::default()).unwrap()
    }

    #[test]
    fn each_item_has_its_material_first_vertex_and_why_it_is_not_drawn() {
        let s = scene();
        let name = |d: u32| (d == 0xe123_0002).then(|| "fx\\glow".to_owned());
        let a = answer(&s, &RenderEffectsParams::default(), &name);
        assert_eq!((a.frame, a.total, a.items.len()), (Some(9), 2, 2));
        let r = &a.items[0];
        assert_eq!((r.kind.as_str(), r.owner, r.blend, r.blend_name.as_str(), r.flags), ("ribbon", Some(5), 3, "add", 2));
        assert_eq!((r.vertices, r.position, r.colour.as_deref()), (4, [0.0, 2.0, 3.0], Some("0xff204060")));
        assert_eq!((r.bitmap.as_str(), r.bitmap_name.as_deref()), ("0xe1230002", Some("fx\\glow")));
        assert_eq!((r.drawn, r.refused.as_deref()), (false, Some("bitmap_unregistered")), "no bitmap registered in the test");
        let b = &a.items[1];
        assert_eq!((b.kind.as_str(), b.colour.as_deref(), b.position), ("light_volume", Some("0x80ff6262"), [8.0, 0.0, 1.0]));
        assert_eq!(b.refused.as_deref(), Some("blend_constant"), "the material's refusal comes first");
        let only = answer(&s, &RenderEffectsParams { kind: Some("light_volume".into()), ..Default::default() }, &name);
        assert_eq!((only.total, only.items[0].index), (1, 1));
        let one = answer(&s, &RenderEffectsParams { limit: Some(1), ..Default::default() }, &name);
        assert_eq!((one.total, one.items.len()), (2, 1));
        assert!(answer(&s, &RenderEffectsParams { view: Some(1), ..Default::default() }, &name).items.is_empty());
    }

    /// A weather plate reports its depth words and the view depth its sheet
    /// stands at, so a check can set it against a step in the frame.
    #[test]
    fn a_weather_plate_reports_where_its_sheet_stands() {
        let s = scene();
        let mut b = SceneBuilder::default();
        b.begin(SceneId { frame: 10, ..Default::default() });
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, s.views[0].camera).unwrap();
        let plate = frame_scene::effect::WeatherPlate {
            element: 2,
            player: 0,
            window: [0, 0, 640, 480],
            bitmaps: [0xe600_0001, 0xe600_0002, 0xe600_0003],
            layer_scale: [1.0; 3],
            scroll: [[0.0; 2]; 3],
            extent: [1.0, 4.0],
            size: [1.0; 3],
            tint: [1.0; 3],
            fill: [0.0; 3],
            scale: 1.0,
            limit: 0.0,
        };
        b.push_effect(EffectItem::WeatherPlate(plate.clone())).unwrap();
        b.push_effect(EffectItem::WeatherPlate(frame_scene::effect::WeatherPlate { extent: [4.0, 1.0], ..plate })).unwrap();
        let s = b.seal(Stamp::default()).unwrap();
        let a = answer(&s, &RenderEffectsParams::default(), &|_| None);
        let placed = a.items[0].plate.as_ref().unwrap();
        assert_eq!((placed.extent, placed.depth), ([1.0, 4.0], Some(1.0)));
        assert_eq!(a.items[1].plate.as_ref().unwrap().depth, None, "a refused plate stands nowhere");
    }
}
