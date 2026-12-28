use super::*;
use asset_flow::{Sheet, View};
use image::{Rgba, RgbaImage};
use mesh_edit::math::{cross, dot, length, sub};

const BOX: &str = "parts:\n  - name: block\n    role: body\n    shapes:\n      - {type: box, size: [1,1,1], material: paint}\n";

fn sheet() -> (Sheet, SheetViews) {
    let mut image = RgbaImage::from_pixel(84, 22, Rgba([255; 4]));
    let mut sheet = Sheet {
        picture: "drawing.png".into(),
        views: Default::default(),
        scale: 1. / 16.,
    };
    for (i, v) in View::ALL.into_iter().enumerate() {
        let start = 3 + 20 * i as u32;
        sheet.views.insert(v, [start, 3, 16, 16]);
        for x in start..start + 16 {
            for y in 3..19 {
                image.put_pixel(x, y, Rgba([100, 10, 5, 255]));
            }
        }
    }
    let views = SheetViews::new(&sheet, &image).unwrap();
    (sheet, views)
}

#[test]
fn repair_uses_source_faults_then_four_difference_pictures() {
    struct Improve(usize);
    impl steps::Writer for Improve {
        fn write(&mut self, prompt: &str, diff: &[Difference]) -> Result<String, String> {
            self.0 += 1;
            assert!(prompt.contains("loft") && prompt.contains("0.0625"));
            match self.0 {
                1 => Ok(BOX.replace("[1,1,1]", "[0,1,1]")),
                2 => {
                    assert!(prompt.contains("line 5: block:"), "{prompt}");
                    assert!(diff.is_empty());
                    Ok(BOX.replace("[1,1,1]", "[0.5,1,1]"))
                }
                3 => {
                    assert_eq!(diff.len(), 4);
                    assert!(prompt.contains("block: 12 triangles"));
                    assert!(diff[0].overlap < 0.7 && prompt.contains("Too small"));
                    Ok(format!("```yaml\n{BOX}```"))
                }
                _ => panic!("the box already fits"),
            }
        }
    }
    let (sheet, views) = sheet();
    let done = steps::run(&mut Improve(0), &sheet, &views, "a red cube", 5, |_, _| {
        Ok(())
    })
    .unwrap();
    assert_eq!((done.attempts, done.best.attempt), (3, 3));
    assert_eq!(done.best.recipe, BOX.trim());
    assert!(done.best.worst_overlap() >= steps::TARGET);
    assert_eq!(done.best.mesh.triangles(), 12);
}

#[test]
fn budget_keeps_the_best_valid_draft_and_stop_interrupts() {
    struct Worse;
    impl steps::Writer for Worse {
        fn write(&mut self, _: &str, diff: &[Difference]) -> Result<String, String> {
            Ok(if diff.is_empty() {
                BOX.replace("[1,1,1]", "[0.5,1,1]")
            } else {
                "parts: []".into()
            })
        }
    }
    let (sheet, views) = sheet();
    let done = steps::run(&mut Worse, &sheet, &views, "", 2, |_, _| Ok(())).unwrap();
    assert_eq!((done.attempts, done.best.attempt), (2, 1));
    assert!(done.last_fault.unwrap().contains("line 1"));
    assert_eq!(
        steps::run(&mut Worse, &sheet, &views, "", 3, |_, _| Err(
            "stopped".into()
        ))
        .err()
        .unwrap(),
        "stopped"
    );
}

#[test]
fn moving_parts_have_contact_names_pivots_and_line_numbers() {
    let text = format!(
        "{BOX}  - name: lid\n    role: door\n    pivot: [0,0,0.5]\n    shapes:\n      - {{type: plate, size: [0.8,0.8,0.2], bevel: 0.02, at: [0,0,0.6], material: trim}}"
    );
    let mut mesh = build(&text).unwrap();
    assert_eq!(mesh.parts[1].info.pivot, [0., 0., 0.5]);
    assert!(mesh.parts[1].triangles.len() > 12);
    mesh.stand();
    assert_eq!(mesh.parts[1].info.pivot, [0., 0., 1.]);
    assert_eq!(mesh.parts[0].info.pivot, [0., 0., 0.5]);
    assert!(
        mesh.parts
            .iter()
            .flat_map(|p| &p.triangles)
            .flat_map(|t| t.vertices)
            .all(|v| v.position[2] >= 0.)
    );
    let error = build(&text.replace("0.6]", "1.6]")).unwrap_err();
    assert!(error.contains("line 6: lid: floating"), "{error}");
    let fault = build(&BOX.replace("type: box", "type: box, array: {count: 700, step: [1,0,0]}"))
        .unwrap_err();
    assert!(
        fault.contains("line 5: block: too many triangles"),
        "{fault}"
    );
    assert!(build(&BOX.replace("size:", "typo:")).is_err());
    assert!(build(&BOX.replace("size:", "triangles: [], size:")).is_err());
    for (before, after) in [("block", "Block"), ("paint", "_paint")] {
        let fault = build(&BOX.replace(before, after)).unwrap_err();
        assert!(fault.contains("changes on import"), "{fault}");
    }
}

#[test]
fn packed_faces_have_distinct_uvs_and_orthogonal_frames() {
    let m = build(&BOX.replace(
        "type: box",
        "type: box, caps: top, at: [0,1,0], array: {count: 2, step: [2,0,0]}, mirror: y",
    ))
    .unwrap();
    assert_eq!(m.triangles(), 48);
    assert_eq!(
        m.parts[0]
            .triangles
            .iter()
            .filter(|t| t.material == "top")
            .count(),
        16
    );
    let mut density = None;
    let mut pixels = std::collections::BTreeSet::new();
    for t in &m.parts[0].triangles {
        for v in t.vertices {
            let [x, y, z, w] = v.tangent;
            assert_eq!(w.abs(), 1.);
            assert!(dot(v.normal, [x, y, z]).abs() < 0.0001);
        }
        let [a, b, c] = t.vertices.map(|v| [v.uv[0], v.uv[1], 0.]);
        let area = length(cross(sub(b, a), sub(c, a)));
        assert!(area > 0. && (area - *density.get_or_insert(area)).abs() < 1e-5);
        for x in 0..96 {
            for y in 0..96 {
                let p = [(x as f32 + 0.5) / 96., (y as f32 + 0.5) / 96., 0.];
                let sides = [(a, b), (b, c), (c, a)].map(|(i, j)| cross(sub(j, i), sub(p, i))[2]);
                if sides.iter().all(|&s| s > 1e-7) || sides.iter().all(|&s| s < -1e-7) {
                    assert!(pixels.insert((x, y)), "overlapping UVs");
                }
            }
        }
    }
}

#[test]
fn cut_and_panel_line_make_recesses_with_their_own_materials() {
    for detail in [
        "cut: [{type: box, material: edge, size: [0.25,0.25,2]}]",
        "panel_lines: [{path: [[-0.4,0,0.5],[0.4,0,0.5]], width: 0.06, material: edge}]",
    ] {
        let m = build(&BOX.replace("type: box", &format!("type: box, {detail}"))).unwrap();
        assert!(m.parts[0].triangles.iter().any(|f| f.material == "edge"));
    }
}

#[test]
fn game_sized_batch_of_chamfered_blocks_survives_the_whole_pipeline() {
    let source = BOX.replace(
        "type: box",
        "type: box, bevel: 0.1, rotate: [0,0,15], array: {count: 80, step: [2,0,0]}",
    );
    let mesh = build(&source).unwrap();
    assert_eq!(mesh.triangles(), 80 * 44);
    let bytes = glb(
        &mesh,
        &RgbaImage::from_pixel(32, 32, Rgba([80, 90, 100, 255])),
    )
    .unwrap();
    assert!(bytes.starts_with(b"glTF"));
}

#[test]
fn angle_controls_highlights_and_mirrors_preserve_winding() {
    let block = |angle| {
        build(&BOX.replace(
            "type: box",
            &format!("type: box, smooth: {angle}, at: [0,2,0], mirror: y"),
        ))
        .unwrap()
    };
    for (mesh, smooth) in [(block(0), false), (block(100), true)] {
        for tri in &mesh.parts[0].triangles {
            let [a, b, c] = tri.vertices.map(|v| v.position);
            let n = mesh_edit::math::normalize(cross(sub(b, a), sub(c, a)));
            for v in tri.vertices {
                assert!(dot(n, v.normal) > 0.);
                assert_eq!(dot(n, v.normal) < 0.95, smooth);
            }
        }
    }
}

#[test]
fn real_outline_sections_revolutions_and_bent_tubes_build_from_yaml() {
    for shape in [
        "type: loft, sections: [[[0,0,0],[1,0,0],[0,1,0]],[[0,0,1],[0.8,0,1],[0,0.8,1]]]",
        "type: extrude, outline: [[0,0],[1,0],[1,0.5],[0.4,0.5],[0.4,1],[0,1]], height: 0.1",
        "type: revolve, profile: [[0,0],[0.5,0.2],[0.4,0.8],[0,1]], segments: 16",
        "type: tube, path: [[0,0,0],[0,0,1],[1,0,1]], radius: 0.1, segments: 12",
    ] {
        let mesh = build(&BOX.replace("type: box, size: [1,1,1]", shape)).unwrap();
        assert!(mesh.triangles() >= 8);
    }
}

#[test]
fn nested_tool_and_schema_faults_name_the_part_and_exact_start_line() {
    let bad = "parts:\n- name: case\n  role: body\n  shapes:\n  - type: box\n    size: [1,1,1]\n    material: red\n    cut:\n    # small bore\n    - {type: tube, path: [], radius: 0.1, material: grey}";
    let fault = build(bad).unwrap_err();
    assert!(fault.contains("line 10: case:"), "{fault}");
    let fault = build(&BOX.replace("type: box", "type: triangles")).unwrap_err();
    assert!(fault.contains("line 5: block:"), "{fault}");
    let fault = build(&BOX.replace(
        "type: box, size: [1,1,1]",
        "type: extrude, outline: [[0,0],[0,1],[1,1],[1,0]], height: 1",
    ))
    .unwrap_err();
    assert!(
        fault.contains("line 5: block:") && fault.contains("inside out"),
        "{fault}"
    );
}
