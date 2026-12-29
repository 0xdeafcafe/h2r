use super::*;

#[test]
fn an_object_that_does_not_compile_alone_is_the_structure_s_and_it_is_said() {
    let tri = |object| Tri {
        mesh: 0,
        res: 0,
        slot: 0,
        v: [0, 1, 2],
        pts: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        drawn: false,
        collides: true,
        object,
    };
    let mut tris = [tri(Some(3)), tri(Some(4))];
    // A part with nothing in it stands for one the compiler refuses.
    let part = Part { at: [0.0; 3], polys: Vec::new(), surfaces: 1 };
    let object = Object { number: 3, tris: vec![0], cut: 2, covered: 1, parts: vec![part] };
    let apart = Apart { objects: vec![object], notes: Vec::new() };
    let solids = apart.build(&mut tris, 1);
    assert_eq!(tris.map(|t| t.object), [None, Some(4)]);
    assert!(solids.placed.is_empty());
    assert_eq!((solids.objects, solids.surfaces, solids.cut, solids.covered), (0, 0, 0, 0));
    let [note] = solids.notes.as_slice() else { panic!("{:?}", solids.notes) };
    assert!(note.starts_with("placed object 3") && note.ends_with("it is in the structure's own"), "{note}");
}
