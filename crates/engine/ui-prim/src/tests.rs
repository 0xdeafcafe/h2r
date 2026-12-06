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

    fn bitmap_size(&mut self, tag: &str, _: u16) -> Option<[f32; 2]> {
        (tag == r"ui\test\tick").then_some([16.0, 16.0])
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

    fn rows(&self, list: &str) -> Option<usize> {
        (list == "marks").then_some(3)
    }

    fn item_number(&self, list: &str, row: usize, field: &str) -> Option<f32> {
        match (list, field) {
            ("marks", "at") => Some(row as f32 * 10.0),
            ("marks", "focused") => Some(if row == 1 { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    fn point(&self, name: &str) -> PointRead {
        match name {
            "follow" => PointRead::At([300.0, 200.0]),
            "behind" => PointRead::Hidden,
            _ => PointRead::Unbound,
        }
    }
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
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
        "primitive: t\npoints: { skull: { kind: point } }\nparts:\n  - effect: { name: test.wash, params: { alpha: 0.5 } }\n  - model: { view: skull, rect: [10, 10, 100, 100] }\n  - clip:\n      rect: [0, 0, 25, 100]\n      parts:\n        - repeat:\n            count: 3\n            step: [10, 0]\n            parts:\n              - fill: { rect: [$index, 0, 8, 8] }\n  - effect: { name: test.none }\n",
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

#[test]
fn quad_is_four_free_corners_flat_or_a_ring_segment() {
    let (list, gaps) = draw(
        "primitive: t\nsize: [200, 200]\nparts:\n  - quad: { corners: [[0, 0], [10, 2], [12, 10], [1, 8]], colour: [0, 255, 0] }\n  - quad: { polar: [0, 100%, 0, 90], colour: [255, 255, 255, 128] }\n  - quad: { corners: [[0, 0], [8, 0], [8, 8], [0, 8]], bitmap: { tag: 'ui\\test\\tick', image: 1 } }\n",
    );
    assert!(gaps.is_empty(), "{gaps:?}");
    assert_eq!(list.items.len(), 3);
    let free = &list.items[0];
    assert_eq!(free.kind, OverlayKind::Quad);
    assert_eq!(free.material.program, Program::Fixed(Combiner::Flat));
    let v = list.vertices_of(free);
    assert_eq!([v[1].position, v[2].position, v[3].position], [[10.0, 2.0], [12.0, 10.0], [1.0, 8.0]]);
    assert_eq!(v[0].color, [0.0, 1.0, 0.0, 1.0]);
    // A quarter ring from up to right about the centre of a 200 by 200 box:
    // the outer edge is at the box's edge, the inner one at the centre.
    let v = list.vertices_of(&list.items[1]);
    assert!(near(v[0].position, [100.0, 0.0]) && near(v[1].position, [200.0, 100.0]), "{:?}", v.iter().map(|v| v.position).collect::<Vec<_>>());
    assert!(near(v[2].position, [100.0, 100.0]) && near(v[3].position, [100.0, 100.0]));
    assert_eq!(list.items[2].material.texture, OverlayTexture::Bitmap { tag: TICK, image: 1 });
    assert_eq!(list.vertices_of(&list.items[2])[2].uv, [1.0, 1.0]);
}

#[test]
fn nine_slice_is_nine_quads_round_fixed_edges() {
    let (list, gaps) = draw(
        "primitive: t\nparts:\n  - nine-slice: { bitmap: { tag: 'ui\\test\\tick' }, rect: [0, 0, 100, 60], edges: [4, 4, 8, 4] }\n  - nine-slice: { bitmap: { tag: 'ui\\test\\none' }, rect: [0, 0, 100, 60], edges: [4, 4, 4, 4] }\n",
    );
    assert_eq!(gaps, [r"ui primitive: bitmap `ui\test\none` is not loaded"]);
    assert_eq!(list.items.len(), 9);
    assert!(list.items.iter().all(|i| i.material.texture == OverlayTexture::Bitmap { tag: TICK, image: 0 }));
    let corner = list.vertices_of(&list.items[0]);
    assert_eq!((corner[0].position, corner[2].position), ([0.0, 0.0], [4.0, 4.0]));
    assert_eq!((corner[0].uv, corner[2].uv), ([0.0, 0.0], [0.25, 0.25]));
    let middle = list.vertices_of(&list.items[4]);
    assert_eq!((middle[0].position, middle[2].position), ([4.0, 4.0], [92.0, 56.0]));
    assert_eq!((middle[0].uv, middle[2].uv), ([0.25, 0.25], [0.5, 0.75]));
    let right = list.vertices_of(&list.items[5]);
    assert_eq!((right[0].position[0], right[2].position[0], right[2].uv[0]), (92.0, 100.0, 1.0));
}

#[test]
fn nine_slice_edges_shrink_together_when_they_overrun_the_rect() {
    let (xs, us) = crate::lower::slice_axis(0.0, 8.0, 6.0, 6.0, 16.0);
    assert_eq!(xs, [0.0, 4.0, 4.0, 8.0]);
    assert_eq!(us, [0.0, 0.375, 0.625, 1.0]);
}

#[test]
fn line_is_a_flat_quad_the_width_across() {
    let (list, gaps) = draw(
        "primitive: t\nparts:\n  - line: { from: [0, 0], to: [10, 0], width: 4, colour: [255, 0, 0] }\n  - line: { from: [5, 5], to: [5, 5], width: 4 }\n",
    );
    assert!(gaps.is_empty());
    // The segment of no length has no pixels.
    assert_eq!(list.items.len(), 1);
    let v = list.vertices_of(&list.items[0]);
    assert_eq!([v[0].position, v[1].position, v[2].position, v[3].position], [[0.0, 2.0], [10.0, 2.0], [10.0, -2.0], [0.0, -2.0]]);
}

#[test]
fn anchor_places_its_parts_at_a_screen_anchor_a_world_point_or_a_part() {
    let (list, gaps) = draw(
        "primitive: t\npoints: { follow: { kind: point }, behind: { kind: point } }\nparts:\n  - anchor:\n      to: bottom-right\n      size: [100, 20]\n      parts:\n        - fill: { rect: [0, 0, 100%, 100%] }\n  - anchor:\n      world: follow\n      size: [50, 20]\n      offset: [10, 0]\n      parts:\n        - fill: { rect: [0, 0, 100%, 100%] }\n  - anchor:\n      world: behind\n      parts:\n        - fill: { rect: [0, 0, 5, 5] }\n  - fill: { id: box, rect: [10, 10, 20, 20] }\n  - anchor:\n      part: box\n      size: [5, 5]\n      parts:\n        - fill: { rect: [0, 0, 100%, 100%] }\n",
    );
    assert!(gaps.is_empty(), "{gaps:?}");
    // The point behind the camera hides its parts and is no gap.
    assert_eq!(list.items.len(), 4);
    let corners = |n: usize| {
        let v = list.vertices_of(&list.items[n]);
        (v[0].position, v[2].position)
    };
    assert_eq!(corners(0), ([540.0, 460.0], [640.0, 480.0]));
    assert_eq!(corners(1), ([310.0, 200.0], [360.0, 220.0]));
    assert_eq!(corners(3), ([10.0, 10.0], [15.0, 15.0]));
}

#[test]
fn an_anchor_to_a_part_not_yet_laid_out_or_a_point_nothing_binds_is_a_gap() {
    for (src, want) in [
        ("primitive: t\nparts:\n  - anchor: { part: later, parts: [] }\n  - fill: { id: later }\n", "parts.0.anchor.part: no part `later` is laid out before this anchor"),
        ("primitive: t\npoints: { nowhere: { kind: point } }\nparts:\n  - anchor: { world: nowhere, parts: [] }\n", "parts.0.anchor.world: `$nowhere` is unbound"),
    ] {
        let doc = Primitive::parse(src).unwrap();
        let mut host = TestHost::default();
        let list = render(&doc, CANVAS, Bounds::new(0.0, 0.0, 640.0, 480.0), &NoValues, &mut host).unwrap();
        assert!(list.is_empty());
        assert_eq!(host.gaps, [format!("ui primitive `t`: {want}")]);
    }
}

#[test]
fn repeat_over_a_list_has_each_row_and_the_focused_rows_state() {
    let src = "primitive: t\npoints: { marks: { kind: list } }\nparts:\n  - repeat:\n      over: marks\n      parts:\n        - fill: { id: tick, rect: [$item.at, 0, 4, 4] }\nstates:\n  item.focus: { tick: { colour: [255, 0, 0] } }\n";
    let (list, gaps) = draw(src);
    assert!(gaps.is_empty());
    assert_eq!(list.items.len(), 3);
    let at = |n: usize| list.vertices_of(&list.items[n])[0].position[0];
    assert_eq!([at(0), at(1), at(2)], [0.0, 10.0, 20.0]);
    let colour = |n: usize| list.vertices_of(&list.items[n])[0].color;
    assert_eq!([colour(0), colour(1), colour(2)], [[1.0; 4], [1.0, 0.0, 0.0, 1.0], [1.0; 4]]);
    // A list nothing binds is named, not an empty list.
    let doc = Primitive::parse(src).unwrap();
    let mut host = TestHost::default();
    let list = render(&doc, CANVAS, Bounds::new(0.0, 0.0, 640.0, 480.0), &NoValues, &mut host).unwrap();
    assert!(list.is_empty());
    assert_eq!(host.gaps, ["ui primitive `t`: parts.0.repeat.over: the list `marks` is unbound"]);
}

#[test]
fn repeat_around_sets_each_item_on_a_circle() {
    let (list, _) = draw(
        "primitive: t\nsize: [200, 200]\nparts:\n  - repeat:\n      count: 4\n      around: { radius: 50%, from: 0 }\n      parts:\n        - fill: { rect: [100, 100, 2, 2] }\n",
    );
    let at: Vec<[f32; 2]> = list.items.iter().map(|i| list.vertices_of(i)[0].position).collect();
    assert_eq!(at.len(), 4);
    // Four items round a circle of radius 50 from up, clockwise.
    for (got, want) in at.iter().zip([[100.0, 50.0], [150.0, 100.0], [100.0, 150.0], [50.0, 100.0]]) {
        assert!(near(*got, want), "{at:?}");
    }
}

#[test]
fn a_state_sets_fields_by_part_id_and_is_checked_by_path() {
    let src = "primitive: t\nparts:\n  - fill: { id: bar, rect: [0, 0, 20, 2] }\nstates:\n  focus: { bar: { rect: [0, 0, 50, 2], colour: [0, 0, 255] } }\n";
    let doc = Primitive::parse(src).unwrap();
    assert_eq!(doc.check(), vec![]);
    let mut host = TestHost::default();
    let width = |doc: &Primitive, host: &mut TestHost| {
        let list = render(doc, CANVAS, Bounds::new(0.0, 0.0, 640.0, 480.0), &NoValues, host).unwrap();
        let v = list.vertices_of(&list.items[0]).to_vec();
        (v[2].position[0], v[0].color)
    };
    assert_eq!(width(&doc, &mut host), (20.0, [1.0; 4]));
    assert_eq!(width(&doc.in_state("rest").unwrap(), &mut host), (20.0, [1.0; 4]));
    assert_eq!(width(&doc.in_state("focus").unwrap(), &mut host), (50.0, [0.0, 0.0, 1.0, 1.0]));

    for (bad, path) in [
        ("states:\n  focus: { bar: { shade: 1 } }\n", "states.focus.bar.parts.0.fill.shade"),
        ("states:\n  hover: { bar: {} }\n", "states.hover"),
        ("states:\n  focus: { bar: { id: x } }\n", "states.focus.bar"),
    ] {
        let found = Primitive::parse(&format!("primitive: t\nparts:\n  - fill: {{ id: bar }}\n{bad}")).map(|_| ()).unwrap_err();
        assert_eq!(found.path, path, "{bad}");
    }
    let doc = Primitive::parse("primitive: t\nparts:\n  - fill: { id: bar }\nstates:\n  focus: { nope: { alpha: 1 } }\n").unwrap();
    assert_eq!(doc.check().iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["states.focus.nope"]);
}

#[test]
fn a_states_samples_are_the_values_ui_render_draws_it_with() {
    let doc = Primitive::parse(
        "primitive: t\npoints: { position: { kind: value }, range: { kind: value }, marks: { kind: list }, follow: { kind: point } }\nparts:\n  - fill: { rect: [$position * 100%, 0, $range.in, 2] }\nsamples:\n  rest: { position: 0.4, range: { in: 0.3 }, marks: [{ at: 0.2, kind: kill }], follow: { x: 3, y: 4 } }\n  focus: { position: 0.5 }\n",
    )
    .unwrap();
    let rest = SampleValues::of(&doc, "rest");
    assert_eq!((rest.number("position"), rest.number("range.in")), (Some(0.4), Some(0.3)));
    assert_eq!((rest.rows("marks"), rest.item_number("marks", 0, "at"), rest.item_text("marks", 0, "kind").as_deref()), (Some(1), Some(0.2), Some("kill")));
    assert_eq!(rest.point("follow"), PointRead::At([3.0, 4.0]));
    let focus = SampleValues::of(&doc, "focus");
    assert_eq!((focus.number("position"), focus.number("range.in")), (Some(0.5), Some(0.3)));
    let list = render(&doc, CANVAS, Bounds::new(0.0, 0.0, 640.0, 480.0), &focus, &mut TestHost::default()).unwrap();
    assert_eq!(list.vertices_of(&list.items[0])[0].position[0], 320.0);
}
