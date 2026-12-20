use super::*;

/// A box room `[x0, x1] × [y0, y1] × [0, h]` as inward-facing surfaces,
/// with a doorway portal in its east wall to cluster `to`.
fn room(x0: f32, x1: f32, y0: f32, y1: f32, h: f32) -> Vec<Surface> {
    let s = |ring: Vec<V3>| Surface {
        ring,
        shader: Some("wall".into()),
        flags: 0,
    };
    vec![
        // Floor facing up, ceiling facing down.
        s(vec![[x0, y0, 0.], [x1, y0, 0.], [x1, y1, 0.], [x0, y1, 0.]]),
        s(vec![[x0, y0, h], [x0, y1, h], [x1, y1, h], [x1, y0, h]]),
        // West wall facing +x.
        s(vec![[x0, y0, 0.], [x0, y1, 0.], [x0, y1, h], [x0, y0, h]]),
    ]
}

fn door(x: f32, yc: f32, w: f32, h: f32, clusters: [i16; 2]) -> Portal {
    Portal {
        clusters,
        points: vec![
            [x, yc - w / 2., 0.],
            [x, yc + w / 2., 0.],
            [x, yc + w / 2., h],
            [x, yc - w / 2., h],
        ],
    }
}

#[test]
fn a_roofed_room_with_a_doorway_is_a_chunk_with_an_outward_socket() {
    let bounds = [[0., 20., 0., 16., 0., 8.], [20., 200., 0., 16., 0., 8.]];
    let portals = [door(20., 8., 1.4, 1.2, [0, 1])];
    let chunks = cut(&bounds, &portals, &room(0., 20., 0., 16., 8.));
    assert_eq!(chunks.len(), 1, "the 180 wu cluster is too wide");
    let c = &chunks[0];
    assert_eq!(
        (c.clusters.clone(), c.surfaces.len(), c.sockets.len()),
        (vec![0], 3, 1)
    );
    let s = &c.sockets[0];
    assert_eq!((s.to, s.portal), (1, 0));
    assert!(
        (s.normal[0] - 1.).abs() < 1e-5 && s.normal[1].abs() < 1e-5,
        "{:?}",
        s.normal
    );
    assert!((s.width - 1.4).abs() < 1e-4 && (s.height - 1.2).abs() < 1e-4);
    assert_eq!(s.at, [20., 8., 0.]);
}

#[test]
fn an_open_court_and_a_floor_hatch_are_not_chunks_or_sockets() {
    let bounds = [[0., 20., 0., 16., 0., 8.]];
    let mut open = room(0., 20., 0., 16., 8.);
    open.remove(1);
    assert!(
        cut(&bounds, &[door(20., 8., 1.4, 1.2, [0, 1])], &open).is_empty(),
        "no roof"
    );
    let hatch = Portal {
        clusters: [0, 1],
        points: vec![[5., 5., 0.], [9., 5., 0.], [9., 9., 0.], [5., 9., 0.]],
    };
    assert!(
        cut(&bounds, &[hatch], &room(0., 20., 0., 16., 8.)).is_empty(),
        "a level portal is no door"
    );
}

#[test]
fn a_joined_chunk_meets_the_socket_facing_it_without_overlap() {
    let a = cut(
        &[[0., 20., 0., 16., 0., 8.]],
        &[door(20., 8., 1.4, 1.2, [0, 1])],
        &room(0., 20., 0., 16., 8.),
    )
    .remove(0);
    // A room elsewhere, higher, with its door on its own east wall too.
    let b = cut(
        &[[100., 116., 50., 70., 3., 11.]],
        &[door(116., 60., 1.45, 1.25, [0, 4])],
        &room(100., 116., 50., 70., 11.)
            .into_iter()
            .map(|mut s| {
                s.ring
                    .iter_mut()
                    .for_each(|p| p[2] += if p[2] > 0. { 0. } else { 3. });
                s
            })
            .collect::<Vec<_>>(),
    )
    .remove(0);
    let (sa, sb) = (&a.sockets[0], &b.sockets[0]);
    assert!(matches(sa, sb));
    let j = join(sa, sb);
    let at = j.apply(sb.at);
    assert!(
        at.iter().zip(sa.at).all(|(p, q)| (p - q).abs() < 1e-3),
        "{at:?} vs {:?}",
        sa.at
    );
    let n = j.turn(sb.normal);
    assert!(
        (n[0] + sa.normal[0]).abs() < 1e-4 && (n[1] + sa.normal[1]).abs() < 1e-4,
        "faces it: {n:?}"
    );
    assert_eq!(overlap(&a, &b, &j), 0.);
    // A socket twice as wide doesn't match.
    let wide = Socket {
        width: sa.width * 2.,
        ..sa.clone()
    };
    assert!(!matches(sa, &wide));
}

#[test]
fn a_slab_is_closed_and_convex_with_its_face_outward() {
    let ring = vec![[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]];
    let (faces, planes) = slab(&ring, 0.25).unwrap();
    assert_eq!((faces.len(), planes.len()), (6, 6));
    assert_eq!(planes[0], [0., 0., 1., 0.]);
    // Every corner lies on or inside every plane.
    for p in faces.iter().flatten() {
        for &[a, b, c, d] in &planes {
            assert!(
                a * p[0] + b * p[1] + c * p[2] <= d + 1e-4,
                "{p:?} outside {:?}",
                [a, b, c, d]
            );
        }
    }
    // Each face is wound to face along its own plane.
    for (f, pl) in faces.iter().zip(&planes) {
        let n = newell(f);
        assert!(dot(n, [pl[0], pl[1], pl[2]]) > 0., "{f:?}");
    }
    assert!(slab(&[[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]], 0.25).is_none());
}

#[test]
fn neighbouring_clusters_grow_into_one_chunk_with_only_its_outer_doors() {
    // A 20 wu hall (0), a 4 wu doorway pocket east of it (1) and a 200 wu
    // outdoors (2); a second 20 wu hall (3) past the pocket would make the
    // group 44 wu across, past the 32 wu cap.
    let bounds = [
        [0., 20., 0., 16., 0., 8.],
        [20., 24., 6., 10., 0., 8.],
        [24., 224., 0., 200., 0., 50.],
        [-20., 0., 0., 16., 0., 8.],
    ];
    let portals = [
        door(20., 8., 1.4, 1.2, [0, 1]),
        door(24., 8., 1.4, 1.2, [1, 2]),
        door(0., 8., 1.4, 1.2, [3, 0]),
    ];
    let mut surfaces = room(0., 20., 0., 16., 8.);
    surfaces.extend(room(20., 24., 6., 10., 8.));
    let chunks = cut(&bounds, &portals, &surfaces);
    let c = chunks.iter().find(|c| c.clusters.contains(&0)).unwrap();
    assert_eq!(c.clusters, vec![0, 1]);
    let mut doors: Vec<usize> = c.sockets.iter().map(|s| s.portal).collect();
    doors.sort();
    assert_eq!(
        doors,
        vec![1, 2],
        "the inner door between hall and pocket is no socket"
    );
    assert!(
        c.sockets
            .iter()
            .all(|s| !c.clusters.contains(&(s.to as usize)))
    );
    assert!(
        chunks.iter().all(|c| !c.clusters.contains(&2)),
        "outdoors is too wide to be a chunk"
    );
}
