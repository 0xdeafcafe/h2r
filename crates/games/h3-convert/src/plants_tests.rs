//! On made-up bytes.
use super::*;

/// A plant at the middle of its box, of kind 2, half moving, turned a half
/// turn about +z at size 1.
const PLANT: [u8; INSTANCE] = [
    0x80, 0, 0x40, 0, 0, 0, 2, 0x80, // place, kind and motion
    0, 127, 0, 0, // w, k, j, i
    127, 255, 128, 0, // exponent, red, green, blue
];

#[test]
fn a_plant_reads_as_the_shader_fetches_it() {
    let p = Packed::of(&PLANT);
    assert_eq!((p.place, p.kind, p.motion), ([0x8000, 0x4000, 0], 2, 0x80));
    assert_eq!(p.quaternion(), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(p.scale(), 1.0);
    let [r, g, b] = p.light();
    assert!((r - 1.0).abs() < 1e-3 && (g - 0.502).abs() < 1e-3 && b == 0.0, "{:?}", [r, g, b]);
}

#[test]
fn a_quaternion_of_half_the_length_is_a_quarter_of_the_size() {
    let mut b = PLANT;
    b[9] = 64;
    assert!((Packed::of(&b).scale() - 0.254).abs() < 1e-3);
}

fn buffer(stride: u16, data: Vec<u8>) -> VertexBuffer {
    VertexBuffer { count: (data.len() / usize::from(stride)) as u32, declaration: 0, stride, data }
}

#[test]
fn a_group_takes_its_own_run_and_no_more() {
    let mut data = vec![0; INSTANCE];
    data.extend(PLANT);
    let buffers = Buffers { vertex: vec![buffer(16, data)], index: Vec::new() };
    let group = Group { offset: INSTANCE, count: 1, ..Group::default() };
    assert_eq!(instances(&buffers, &group).unwrap(), PLANT);
    for wrong in [Group { count: 2, ..group }, Group { buffer: 1, ..group }] {
        assert!(instances(&buffers, &wrong).is_err());
    }
}

#[test]
fn a_vertex_is_spread_over_its_models_bounds() {
    let mut b = buffer(16, [&[0xff, 0xff, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0][..], &(1023u32 << 21).to_be_bytes()].concat());
    let bounds = Compression { position: [[-1.0, 3.0], [2.0, 4.0], [0.0, 1.0]], texcoord: [[0.0, 2.0], [0.5, 1.0]] };
    assert!(vertices(&b, &bounds).is_err(), "another declaration");
    b.declaration = geometry::DECL_DECORATOR;
    let v = vertices(&b, &bounds).unwrap()[0];
    assert_eq!((v.position, v.texcoord, v.normal), ([3.0, 2.0, 0.0], [2.0, 0.5], [0.0, 0.0, 1.0]));
}

#[test]
fn a_strip_keeps_each_vertex_once_and_drops_flat_triangles() {
    let raw = |x: u8| [x, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    // The last vertex is the first again.
    let bytes = [raw(0), raw(1), raw(2), raw(0)].concat();
    let b = buffer(16, bytes);
    let v = |x: f32| geometry::Vertex { position: [x, 0.0, 0.0], ..Default::default() };
    let all = [v(0.0), v(1.0), v(2.0), v(0.0)];
    let s = shape(&b, &all, [0, 4]).unwrap();
    assert_eq!(s.vertices.len(), 3);
    assert_eq!(s.triangles.len(), 2);
    assert!(s.triangles.iter().flatten().all(|i| *i < 3));
    // A repeated vertex joins two strips and draws nothing.
    let joined = buffer(16, [raw(0), raw(1), raw(1), raw(2)].concat());
    assert_eq!(shape(&joined, &all, [0, 4]).unwrap().triangles.len(), 0);
    assert!(shape(&b, &all, [2, 4]).is_err(), "past the buffer");
}
