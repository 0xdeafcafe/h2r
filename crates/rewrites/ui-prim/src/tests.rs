//! A table test per base op against its overlay items, on invented tags.

use frame_scene::{
    ClipRect, Combiner, Overlay, OverlayBlend, OverlayCamera, OverlayError, OverlayGlyph, OverlayKind,
    OverlayModelView, OverlayTexture, Program,
};
use serde_yaml_ng::Value;

use super::*;
use crate::doc::Justify;

#[derive(Default)]
struct TestHost {
    gaps: Vec<String>,
}

const TICK: u32 = 0xe100_0010;

impl Host for TestHost {
    fn bitmap(&mut self, tag: &str) -> Option<u32> {
        (tag == r"ui\test\tick").then_some(TICK)
    }

    fn glyphs(&mut self, font: u16, text: &str, rect: Bounds, _: Justify) -> Option<Vec<OverlayGlyph>> {
        (font == 2).then(|| {
            text.chars()
                .enumerate()
                .map(|(n, c)| {
                    let x = rect.x0 + n as f32 * 8.0;
                    OverlayGlyph { index: c as u32, rect: [x, rect.y0, x + 8.0, rect.y0 + 12.0] }
                })
                .collect()
        })
    }

    fn model(&mut self, view: &str) -> Option<OverlayModelView> {
        (view == "skull").then(|| OverlayModelView {
            camera: OverlayCamera { fov_y: 1.0, planes: [0.1, 100.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], ..OverlayCamera::default() },
            objects: vec![7],
            lights: vec![],
        })
    }

    fn effect(&mut self, name: &str, params: &Value, rect: Bounds, list: &mut Overlay) -> Result<bool, OverlayError> {
        if name != "test.wash" {
            return Ok(false);
        }
        let a = params.get("alpha").and_then(Value::as_f64).unwrap_or(1.0) as f32;
        list.push_fill(ClipRect::full(list.size), [rect.x0, rect.y0, rect.x1, rect.y1], [0.0, 0.0, 0.0, a], OverlayBlend::ALPHA)?;
        Ok(true)
    }

    fn gap(&mut self, what: &str) {
        self.gaps.push(what.to_owned());
    }
}

struct Sample;

impl Values for Sample {
    fn number(&self, name: &str) -> Option<f32> {
        match name {
            "position" => Some(0.5),
            "time" => Some(83.0),
            _ => None,
        }
    }
}

const CANVAS: [u32; 2] = [640, 480];

fn draw(src: &str) -> (Overlay, Vec<String>) {
    let doc = Primitive::parse(src).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(doc.check(), vec![], "{src}");
    let mut host = TestHost::default();
    let list = render(&doc, CANVAS, Bounds::new(0.0, 0.0, 640.0, 480.0), &Sample, &mut host).unwrap();
    assert!(list.check().is_ok(), "{:?}", list.check());
    (list, host.gaps)
}

#[test]
fn fill_is_a_flat_fill_of_its_rect_at_its_alpha() {
    let (list, gaps) = draw(
        "primitive: t\npoints: { position: { kind: value } }\nsize: [504, 12]\nparts:\n  - fill: { id: played, rect: [10, 4, $position * 100%, 4], colour: [255, 0, 0], alpha: 128 }\n",
    );
    assert!(gaps.is_empty());
    assert_eq!(list.items.len(), 1);
    let item = &list.items[0];
    assert_eq!(item.kind, OverlayKind::Fill);
    assert_eq!(item.material.program, Program::Fixed(Combiner::Flat));
    let v = list.vertices_of(item);
    assert_eq!(v[0].position, [10.0, 4.0]);
    assert_eq!(v[2].position, [10.0 + 252.0, 8.0]);
    assert_eq!(v[0].color, [1.0, 0.0, 0.0, 128.0 / 255.0]);
}

#[test]
fn bitmap_is_a_textured_quad_cropped_and_turned() {
    let (list, gaps) = draw(
        "primitive: t\npoints: { position: { kind: value } }\nparts:\n  - bitmap: { bitmap: { tag: 'ui\\test\\tick', image: 2 }, rect: [100, 100, 40, 20], crop: [0, $position] }\n  - bitmap: { bitmap: { tag: 'ui\\test\\tick' }, rect: [0, 0, 20, 20], turn: 90 }\n",
    );
    assert!(gaps.is_empty());
    assert_eq!(list.items.len(), 2);
    let crop = &list.items[0];
    assert_eq!(crop.kind, OverlayKind::Quad);
    assert_eq!(crop.material.texture, OverlayTexture::Bitmap { tag: TICK, image: 2 });
    assert_eq!(crop.material.program, Program::Fixed(Combiner::Texture));
    let v = list.vertices_of(crop);
    assert_eq!(v[1].position, [120.0, 100.0]);
    assert_eq!(v[1].uv, [0.5, 0.0]);
    let turned = list.vertices_of(&list.items[1]);
    // A quarter turn clockwise takes the top left corner to the top right.
    assert!((turned[0].position[0] - 20.0).abs() < 1e-4 && turned[0].position[1].abs() < 1e-4, "{:?}", turned[0]);
}

#[test]
fn text_is_one_run_of_the_hosts_glyphs_and_formats_a_number() {
    let (list, gaps) = draw(
        "primitive: t\npoints: { time: { kind: value } }\nparts:\n  - text: { text: $time, format: 'mm:ss', font: 2, rect: [8, 8, 100, 16] }\n  - text: { text: Hi, font: 9 }\n",
    );
    assert_eq!(list.items.len(), 1);
    assert_eq!(list.items[0].kind, OverlayKind::TextRun);
    let glyphs = list.glyphs_of(&list.items[0]);
    assert_eq!(glyphs.iter().map(|g| char::from_u32(g.index).unwrap()).collect::<String>(), "1:23");
    assert_eq!(glyphs[0].rect[0], 8.0);
    assert_eq!(gaps, ["ui primitive: font 9 has no glyphs for `Hi`"]);
}

#[test]
fn model_clip_repeat_and_effect_lower_in_order() {
    let (list, gaps) = draw(
        "primitive: t\nparts:\n  - effect: { name: test.wash, params: { alpha: 0.5 } }\n  - model: { view: skull, rect: [10, 10, 100, 100] }\n  - clip:\n      rect: [0, 0, 25, 100]\n      parts:\n        - repeat:\n            count: 3\n            step: [10, 0]\n            parts:\n              - fill: { rect: [$index, 0, 8, 8] }\n  - effect: { name: test.none }\n",
    );
    let kinds: Vec<_> = list.items.iter().map(|i| i.kind).collect();
    assert_eq!(kinds, [OverlayKind::Fill, OverlayKind::ModelView, OverlayKind::Fill, OverlayKind::Fill, OverlayKind::Fill]);
    assert_eq!(list.vertices_of(&list.items[0])[0].color[3], 0.5);
    assert_eq!(list.items[1].clip, ClipRect { x: 10, y: 10, width: 100, height: 100 });
    // The third repeat starts at 22: inside the clip by three pixels.
    assert_eq!(list.vertices_of(&list.items[4])[0].position, [22.0, 0.0]);
    assert_eq!(list.items[4].clip, ClipRect { x: 0, y: 0, width: 25, height: 100 });
    assert_eq!(gaps, ["ui primitive: no engine effect `test.none`"]);
}

#[test]
fn a_missing_bitmap_and_an_unbound_value_draw_nothing_and_say_so() {
    let doc = Primitive::parse("primitive: t\npoints: { seek: { kind: value } }\nparts:\n  - fill: { rect: [$seek, 0, 1, 1] }\n").unwrap();
    let mut host = TestHost::default();
    let list = render(&doc, CANVAS, Bounds::new(0.0, 0.0, 640.0, 480.0), &Sample, &mut host).unwrap();
    assert!(list.is_empty());
    assert_eq!(host.gaps, ["ui primitive `t`: parts.0.fill.rect: `$seek` is unbound"]);
    let (list, gaps) = draw("primitive: t\nparts:\n  - bitmap: { bitmap: { tag: 'ui\\test\\none' } }\n");
    assert!(list.is_empty());
    assert_eq!(gaps, [r"ui primitive: bitmap `ui\test\none` is not loaded"]);
}

#[test]
fn the_doc_refuses_unknown_ops_and_fields_and_names_undeclared_points() {
    for (src, path) in [
        ("primitive: t\nparts:\n  - sprite: { rect: [0, 0, 1, 1] }\n", "parts.0.sprite"),
        ("primitive: t\nparts:\n  - fill: { rect: [0, 0, 1, 1], colour: [1, 2, 3], shade: 1 }\n", "parts.0.fill.shade"),
        ("primitive: t\nparts:\n  - fill: { rect: [0, 0, 1] }\n", "parts.0.fill.rect"),
        ("primitive: t\nparts:\n  - fill: { rect: [0, 0, 1, '1 +'] }\n", "parts.0.fill.rect"),
        ("primitive: t\npoints: { a: { kind: knob } }\n", "points.a.kind"),
        ("primitive: t\nfoo: 1\n", "foo"),
    ] {
        assert_eq!(Primitive::parse(src).map(|_| ()).unwrap_err().path, path, "{src}");
    }
    let doc = Primitive::parse(
        "primitive: t\npoints: { marks: { kind: list } }\nparts:\n  - repeat:\n      count: 2\n      parts:\n        - fill: { rect: [$index, $count, $marks, $range.in] }\n",
    )
    .unwrap();
    let found = doc.check();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path, "parts.0.repeat.parts.0.fill.rect");
    assert!(found[0].message.contains("$range.in"));
}

#[test]
fn the_stack_draws_bottom_to_top_and_ticks_the_top() {
    struct One(Primitive, bool);
    impl Screen for One {
        fn doc(&self) -> &Primitive {
            &self.0
        }
        fn values(&self) -> &dyn Values {
            &NoValues
        }
        fn tick(&mut self) -> Transition {
            if self.1 { Transition::Close } else { Transition::Stay }
        }
    }
    let wash = |a: f32, id: &str| Primitive::parse(&format!("primitive: {id}\nparts:\n  - effect: {{ name: test.wash, params: {{ alpha: {a} }} }}\n")).unwrap();
    let mut stack = Stack::new();
    stack.push(Box::new(One(wash(0.25, "under"), false)));
    stack.push(Box::new(One(wash(0.75, "over"), true)));
    assert_eq!(stack.ids(), ["under", "over"]);
    let mut host = TestHost::default();
    let list = stack.draw(CANVAS, Bounds::new(0.0, 0.0, 640.0, 480.0), &mut host).unwrap();
    let alphas: Vec<f32> = list.items.iter().map(|i| list.vertices_of(i)[0].color[3]).collect();
    assert_eq!(alphas, [0.25, 0.75]);
    stack.tick();
    assert!(stack.holds("under") && !stack.holds("over"));
}
