//! The shapes and the picture of a graph (no game data). The draws need a
//! device and pass without one.

use shader_edit::graph::Template;

use super::*;

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3)
}

/// The device, or none on a machine without one.
fn painter() -> Option<(gfx::GfxContext, Painter)> {
    let gpu = gfx::GfxContext::headless().ok()?;
    let painter = Painter::new(&gpu.device, &gpu.queue);
    Some((gpu, painter))
}

/// `graph` on `mesh`, as pixels.
fn draw(
    gpu: &gfx::GfxContext,
    painter: &mut Painter,
    mesh: &Mesh,
    graph: Option<(&Graph, Option<u16>)>,
    seconds: f32,
) -> Vec<u8> {
    let size = [96, 96];
    let target = Target::new(&gpu.device, size);
    let shape = painter.shape(mesh);
    let camera = preview::framing_fill(mesh.bounds, 0.8, 0.35, size, 0.86);
    let object = ObjectBlock {
        seconds,
        ..ObjectBlock::default()
    };
    let made = graph.map(|(g, on)| (g.compile().unwrap(), g.values(), on));
    let shown = made.as_ref().map(|(program, values, on)| Shown {
        program,
        values,
        on: *on,
    });
    painter.draw(&target, &shape, shown, &camera, &object, BACKGROUND);
    crate::headless::read_texture(&gpu.device, &gpu.queue, target.colour()).unwrap()
}

#[test]
fn a_models_frames_come_from_its_picture() {
    // The sheet with its frames forgotten and its triangles turned over.
    let whole = Mesh::sheet();
    let mut vertices: Vec<Vertex> = whole
        .vertices
        .iter()
        .map(|v| Vertex {
            binormal: [0.0; 3],
            tangent: [0.0; 3],
            ..*v
        })
        .collect();
    let mut indices: Vec<u32> = whole
        .indices
        .chunks_exact(3)
        .flat_map(|t| [t[0], t[2], t[1]])
        .collect();
    face_out(&vertices, &mut indices);
    assert_eq!(indices, whole.indices);
    lay_frames(&mut vertices, &indices);
    for (made, was) in vertices.iter().zip(&whole.vertices) {
        assert!(
            near(made.tangent, was.tangent) && near(made.binormal, was.binormal),
            "{made:?} {was:?}"
        );
    }
    // Mirrored, the picture runs the other way and up is still up.
    for v in &mut vertices {
        v.uv[0] = 1.0 - v.uv[0];
    }
    lay_frames(&mut vertices, &indices);
    assert!(
        near(vertices[0].tangent, [-1.0, 0.0, 0.0]) && near(vertices[0].binormal, [0.0, 1.0, 0.0])
    );
    // Without a picture there is still a frame.
    for v in &mut vertices {
        v.uv = [0.0; 2];
    }
    lay_frames(&mut vertices, &indices);
    for v in &vertices {
        assert!(
            (dot(v.tangent, v.tangent) - 1.0).abs() < 1e-3 && dot(v.tangent, v.normal).abs() < 1e-3
        );
    }
}

#[test]
fn a_corner_is_as_wide_as_the_program_says() {
    let mut bytes = Vec::new();
    Vertex::default().write(&mut bytes);
    assert_eq!(bytes.len() as u64, STRIDE);
}

#[test]
fn the_sky_meets_at_its_edges() {
    // The right edge of +x is the left edge of -z, as the device reads it.
    for v in [-0.9f32, 0.0, 0.9] {
        assert!(near(sky_way(0, 1.0, v), sky_way(5, -1.0, v)));
        assert!(near(sky_way(4, 1.0, v), sky_way(0, -1.0, v)));
    }
    assert!(sky_colour([0.0, 0.0, 1.0])[2] > sky_colour([0.0, 0.0, -1.0])[2]);
}

#[test]
fn every_template_draws_on_a_ball() {
    let Some((gpu, mut painter)) = painter() else {
        return;
    };
    let ball = Mesh::ball();
    for t in Template::ALL {
        let g = t.graph();
        let rgba = draw(&gpu, &mut painter, &ball, Some((&g, None)), 0.4);
        // A ball that fills most of the picture; one that lets light
        // through can be black in places.
        assert!(preview::covered(&rgba, BACKGROUND) > 300, "{}", t.label());
        assert!(
            rgba.chunks_exact(4).all(|p| p[3] == 255),
            "{} is see-through in the window",
            t.label()
        );
        assert!(painter.is_ready(&g.compile().unwrap()));
    }
}

#[test]
fn a_picture_that_is_not_there_draws_grey_and_is_named() {
    let Some((gpu, mut painter)) = painter() else {
        return;
    };
    let mut g = Template::Metal.graph();
    for n in &mut g.nodes {
        if let Kind::Texture { picture, .. } = &mut n.kind {
            *picture = "tests\\gone".to_owned();
        }
    }
    let program = g.compile().unwrap();
    for path in painter.wants(&program) {
        painter.take(&path, None);
    }
    assert!(painter.wants(&program).is_empty());
    assert!(program.pictures.is_empty() || !painter.lacks(&program).is_empty());
    let rgba = draw(&gpu, &mut painter, &Mesh::ball(), Some((&g, None)), 0.0);
    assert!(preview::covered(&rgba, BACKGROUND) > 0);
}

#[test]
fn a_graph_goes_on_one_material_and_the_rest_keep_their_look() {
    let Some((gpu, mut painter)) = painter() else {
        return;
    };
    // The sheet's two triangles, each a material, the second red.
    let mut mesh = Mesh::sheet();
    mesh.parts = vec![
        Part {
            material: 3,
            first: 0,
            count: 3,
            clear: false,
        },
        Part {
            material: 7,
            first: 3,
            count: 3,
            clear: false,
        },
    ];
    mesh.skins.insert(7, Image::solid([255, 0, 0, 255]));
    let mut g = Graph::new("Green");
    let surface = g.surface().unwrap().id;
    let mut doc = shader_edit::graph::Document::open(g.clone()).unwrap();
    let value = shader_edit::graph::Value::Colour([0.0, 1.0, 0.0]);
    doc.apply(&Op::Value {
        node: surface,
        input: "colour".into(),
        value,
    })
    .unwrap();
    g = doc.graph().clone();
    let count = |rgba: &[u8], lane: usize| {
        rgba.chunks_exact(4)
            .filter(|p| (0..3).all(|k| k == lane || p[k] < 40) && p[lane] > 60)
            .count()
    };
    let one = draw(&gpu, &mut painter, &mesh, Some((&g, Some(3))), 0.0);
    assert!(
        count(&one, 1) > 100 && count(&one, 0) > 100,
        "{} {}",
        count(&one, 1),
        count(&one, 0)
    );
    let all = draw(&gpu, &mut painter, &mesh, Some((&g, None)), 0.0);
    assert!(count(&all, 1) > 200 && count(&all, 0) == 0);
    let none = draw(&gpu, &mut painter, &mesh, None, 0.0);
    assert!(count(&none, 1) == 0 && count(&none, 0) > 100);
}

/// A decal lays one mark of its sheet, not all of them.
#[test]
fn a_mark_is_cut_out_of_its_sheet() {
    // Four marks across, each of one colour, two texels to a side.
    let texel = |x: u32| [x as u8 / 2, 0, 0, 255];
    let rgba: Vec<u8> = (0..2).flat_map(|_| (0..8).flat_map(texel)).collect();
    let sheet = Image::from_rgba(8, 2, rgba, Vec::new());
    let mark = cut_out(&sheet, [0.5, 0.75, 0.0, 1.0]);
    assert_eq!((mark.width, mark.height), (2, 2));
    assert_eq!(mark.rgba, [2u8, 0, 0, 255].repeat(4));
    assert_eq!(cut_out(&sheet, [0.5, 0.5, 0.0, 1.0]), sheet, "no part of it is all of it");
}
