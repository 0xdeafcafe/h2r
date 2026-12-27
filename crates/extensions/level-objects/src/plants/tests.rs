use super::*;

const BASE: u32 = 0x8000_0000;

fn put(image: &mut Vec<u8>, at: u32, value: u32) {
    let at = (at - BASE) as usize;
    if image.len() < at + 4 {
        image.resize(at + 4, 0);
    }
    image[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn word(image: &[u8]) -> impl Fn(u32) -> Option<u32> + '_ {
    |at| {
        let at = at.checked_sub(BASE)? as usize;
        Some(u32::from_le_bytes(image.get(at..at + 4)?.try_into().ok()?))
    }
}

/// A set of one shader, a model class of two variants (the second names no
/// shader) and one model.
fn set() -> Vec<u8> {
    let mut b = Vec::new();
    let array = |b: &mut Vec<u8>, at, count, address| {
        put(b, at, count);
        put(b, at + 4, address);
    };
    array(&mut b, BASE + SHADERS, 1, BASE + 0x100);
    put(&mut b, BASE + FADE, 0.25f32.to_bits());
    put(&mut b, BASE + FADE + 4, 4.0f32.to_bits());
    array(&mut b, BASE + CLASSES, 1, BASE + 0x200);
    array(&mut b, BASE + MODELS, 1, BASE + 0x300);
    put(&mut b, BASE + 0x104, 0xe100_0007);
    array(&mut b, BASE + 0x200 + VARIANTS, 2, BASE + 0x400);
    put(&mut b, BASE + 0x304, 12 | 30 << 16);
    put(&mut b, BASE + 0x400 + 8, 1);
    put(&mut b, BASE + 0x400 + 0xc, 0.5f32.to_bits());
    put(&mut b, BASE + 0x400 + 0x10, 1.5f32.to_bits());
    put(&mut b, BASE + 0x400 + VARIANT_SIZE + 4, 0xff);
    put(&mut b, BASE + 0x500, 0);
    b
}

#[test]
fn a_sets_variants_are_read_with_their_shader_and_model() {
    let image = set();
    let parts = Parts::read(BASE, &word(&image)).unwrap();
    assert_eq!(parts.fade, [0.25, 4.0]);
    assert_eq!(parts.models, [12..42]);
    assert_eq!(parts.kind(0), Some(PlantKind::Model));
    assert_eq!(parts.kind(1), None);
    let v = parts.variant(0, 0).unwrap();
    assert_eq!(v.shader, TagId(0xe100_0007));
    assert_eq!((v.permutation.flags, v.permutation.model), (1, 0));
    assert_eq!(v.permutation.scale, [0.5, 1.5]);
    assert_eq!(parts.variant(0, 1), None, "it names no shader");
}

#[test]
fn a_set_whose_arrays_run_past_the_map_does_not_read() {
    let mut image = set();
    put(&mut image, BASE + CLASSES + 4, BASE + 0x10_0000);
    assert_eq!(Parts::read(BASE, &word(&image)), None);
    let mut image = set();
    put(&mut image, BASE + CLASSES, u32::MAX);
    assert_eq!(Parts::read(BASE, &word(&image)), None);
}

#[test]
fn the_angle_step_is_read_from_where_start_up_copies_it() {
    let image = |at: u32, len: usize| {
        assert_eq!(len, 4);
        let v: f32 = match at {
            constant::ONE => 1.0,
            constant::ANGLE_STEP => panic!("it is not in the file"),
            ANGLE_STEP => 6.25,
            OFFSET_SLOPE => 0.25,
            _ => 2.0,
        };
        Some(v.to_le_bytes().to_vec())
    };
    let read = PlantConstants::read(image).unwrap();
    assert_eq!(read.draw.angle_step, 6.25);
    assert_eq!((read.offset.units, read.offset.slope), (-1.0, -0.25));
    assert!(PlantConstants::read(|_, _| None).is_err());
    let other = |_, _| Some(3.0f32.to_le_bytes().to_vec());
    assert!(PlantConstants::read(other).is_err(), "another executable");
}

fn sphere(x: f32) -> Sphere {
    Sphere {
        centre: [x, 0.0, 0.0],
        radius: 1.0,
    }
}

#[test]
fn quads_that_blend_are_drawn_from_the_furthest_after_those_that_do_not() {
    let near_far = [(0..2, sphere(1.0)), (2..5, sphere(9.0))];
    let other = [(0..1, sphere(5.0))];
    let solid = [
        (0..4, sphere(3.0)),
        (4..6, sphere(2.0)),
        (6..7, sphere(-50.0)),
    ];
    let meshes = [
        (true, near_far.as_slice()),
        (true, other.as_slice()),
        (false, solid.as_slice()),
    ];
    let seen = |s: &Sphere| s.centre[0] > 0.0;
    let got = in_order(&meshes, [0.0; 3], &seen);
    assert_eq!(got, [(2, 0..6), (0, 2..5), (1, 0..1), (0, 0..2)]);
}

#[test]
fn the_passes_of_a_group_stay_in_their_order() {
    let groups = [(0..2, sphere(1.0)), (2..5, sphere(9.0))];
    let meshes = [(true, groups.as_slice()), (true, groups.as_slice())];
    let got = in_order(&meshes, [0.0; 3], &|_| true);
    assert_eq!(got, [(0, 2..5), (1, 2..5), (0, 0..2), (1, 0..2)]);
}

#[test]
fn a_mesh_holds_no_more_quads_than_its_indices_reach() {
    let quads = [MOST_QUADS - 1, 1, 1, 40];
    assert_eq!(runs(&quads, |n| *n), [0..2, 2..4]);
    assert!(runs(&[] as &[usize], |n| *n).is_empty());
    assert!(MOST_QUADS * 4 <= usize::from(u16::MAX) + 1);
}

#[test]
fn models_that_are_seen_are_drawn_together_and_the_rest_left_out() {
    let group = |shader, rows: Range<usize>, x| ModelGroup {
        key: (1, shader),
        indices: 0..6,
        rows,
        sphere: sphere(x),
    };
    let groups = [
        group(7, 0..2, 1.0),
        group(7, 2..3, -1.0),
        group(7, 3..5, 1.0),
        group(8, 5..6, 1.0),
    ];
    let rows: Vec<_> = (0..6).map(|i| [[i as f32; 4]; REGISTERS]).collect();
    let mut into = Vec::new();
    let seen = groups.iter().filter(|g| g.sphere.centre[0] > 0.0);
    let got = joined(seen, &rows, &mut into);
    let got: Vec<_> = got.iter().map(|(g, r)| (g.key.1, r.clone())).collect();
    assert_eq!(got, [(7, 0..4), (8, 4..5)]);
    let kept: Vec<f32> = into.iter().map(|r| r[0][0]).collect();
    assert_eq!(kept, [0.0, 1.0, 3.0, 4.0, 5.0]);
}

/// A level built with a document has the document's plants of its own, as
/// near as a cache keeps them. They are the document's to draw.
#[test]
fn a_built_levels_plants_are_left_to_the_document_that_laid_them() {
    // 10 bits of x and y and 12 of z across a cell of 8 units.
    let at = |x: f32| (x / 8.0 * 1023.0).round() as u32;
    let group = |set: i8, xs: &[f32]| Drawn {
        set,
        class: 0,
        variant: 0,
        corner: [0.0; 3],
        centre: [4.0, 0.0, 0.0],
        radius: 4.0,
        instances: xs
            .iter()
            .flat_map(|x| {
                let mut plant = vec![0; Drawn::INSTANCE];
                plant[4..8].copy_from_slice(&at(*x).to_le_bytes());
                plant
            })
            .collect(),
        vertices: Vec::new(),
    };
    let own = [
        (0, group(0, &[1.0, 2.345, 6.0])),
        (1, group(1, &[2.345])),
        (2, group(2, &[3.0])),
    ];
    let places = |xs: &[f32]| xs.iter().map(|x| [*x, 0.0, 0.0]).collect::<Places>();
    let built = HashMap::from([(0, places(&[1.0, 2.345])), (2, places(&[3.0]))]);
    let left: Vec<(usize, usize)> = without(&own, &built)
        .iter()
        .map(|(set, d)| (*set, d.count()))
        .collect();
    assert_eq!(left, [(0, 1), (1, 1)], "another set's plant there stays");
    assert_eq!(without(&own, &HashMap::new()), own);
}
