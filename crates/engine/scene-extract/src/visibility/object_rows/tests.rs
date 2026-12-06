//! The guest's rows over invented references: the scenario of the render
//! bridge's gather test (two clusters, a view sphere), then each flag, the
//! masks and the declines.

use super::*;
use crate::lights::gather::{GatherView, LightInfo, LightWorld, gather};
use crate::visibility::flood::Reached;

fn handle(i: u32) -> u32 {
    0x10000 | i
}

fn object(x: f32) -> RowObject {
    RowObject {
        info: ObjectInfo { centre: [x, 0.0, 0.0], radius: 0.5, kind: 0 },
        one_sided: false,
        clip_mask: false,
    }
}

fn view(main_view: bool) -> RowView {
    RowView {
        main_view,
        flags: 0,
        capacity: 16,
        small_sphere: 0.0,
        plane: None,
        masks_used: 0,
        mask_zero: [0; 4],
        restrict_to: None,
    }
}

fn reached(clusters: &[u16]) -> Reached {
    Reached { clusters: clusters.to_vec(), ..Reached::default() }
}

fn sphere(radius: f32) -> Clip {
    Clip::Sphere { centre: [0.0; 3], radius }
}

/// Clusters 0 and 1 of the bridge's test: 0 lists object 0 then 1 and 2,
/// 1 lists 1 and 2 then nothing; object 1 is one-sided, 2 out of reach.
fn light_world() -> RowWorld {
    let mut one_sided = object(3.4);
    one_sided.one_sided = true;
    RowWorld {
        refs: HashMap::from([
            (0, [vec![handle(0)], vec![handle(1), handle(2)]]),
            (1, [vec![handle(1), handle(2)], vec![]]),
        ]),
        objects: HashMap::from([(handle(0), object(0.0)), (handle(1), one_sided), (handle(2), object(8.0))]),
        ..RowWorld::default()
    }
}

#[test]
fn a_light_view_lists_each_object_once_with_the_flags_the_guest_writes() {
    let rows = object_rows(&light_world(), &view(false), &reached(&[0, 1]), &sphere(3.0)).unwrap();
    assert_eq!(
        rows.rows,
        [
            // Wholly inside the sphere: no mask, both sides, both planes.
            Row { handle: handle(0), flags: 0xf800, mask: NO_MASK },
            // Reaching its edge, one-sided: not on the second side.
            Row { handle: handle(1), flags: 0xd000, mask: NO_MASK },
        ]
    );
    assert_eq!(rows.stamps, [0, 1], "the unreached object is not stamped");
    assert_eq!((rows.masks_used, rows.mask_words.len()), (0, 0));
}

#[test]
fn the_sky_marks_its_clusters_objects_and_the_sky_pass_forces_its_own() {
    let world = RowWorld {
        refs: HashMap::from([(0, [vec![handle(0)], vec![]]), (2, [vec![handle(0), handle(2)], vec![]])]),
        objects: HashMap::from([(handle(0), object(0.0)), (handle(2), object(1.0))]),
        sky_clusters: HashSet::from([0]),
        sky: Some(2),
        ..RowWorld::default()
    };
    let rows = object_rows(&world, &view(true), &reached(&[0]), &Clip::All).unwrap();
    assert_eq!(
        rows.rows,
        [
            Row { handle: handle(0), flags: 0xf600, mask: NO_MASK },
            Row { handle: handle(2), flags: 0xf200, mask: NO_MASK },
        ]
    );
    assert_eq!(rows.stamps, [0, 2]);
}

#[test]
fn a_partly_clipped_object_takes_a_mask_that_each_cluster_that_lists_it_adds_to() {
    let mut masked = object(3.4);
    masked.clip_mask = true;
    let world = RowWorld {
        refs: HashMap::from([
            (1, [vec![handle(1)], vec![]]),
            (2, [vec![], vec![]]),
            (3, [vec![], vec![]]),
            (4, [vec![], vec![handle(1)]]),
        ]),
        objects: HashMap::from([(handle(1), masked)]),
        ..RowWorld::default()
    };
    let mut v = view(false);
    v.masks_used = 5;
    let rows = object_rows(&world, &v, &reached(&[1, 2, 3, 4]), &sphere(3.0)).unwrap();
    assert_eq!(rows.rows, [Row { handle: handle(1), flags: 0xf000, mask: 5 }]);
    assert_eq!(rows.masks_used, 6);
    assert_eq!(
        rows.mask_words,
        BTreeMap::from([((5, 0), 0b1001), ((5, 1), 0), ((5, 2), 0), ((5, 3), 0)]),
        "ordinals 0 and 3 of the mask's first word, the rest cleared"
    );
}

#[test]
fn a_full_list_still_allocates_masks_and_the_masks_running_out_gives_mask_zero() {
    let mut masked = object(0.0);
    masked.clip_mask = true;
    let world = RowWorld {
        refs: HashMap::from([(0, [vec![handle(0), handle(1), handle(2)], vec![]])]),
        objects: HashMap::from([(handle(0), masked), (handle(1), masked), (handle(2), masked)]),
        ..RowWorld::default()
    };
    let mut v = view(false);
    v.capacity = 2;
    let rows = object_rows(&world, &v, &reached(&[0]), &Clip::All).unwrap();
    assert_eq!(rows.rows.len(), 1, "a list of two holds one");
    assert_eq!(rows.stamps, [0]);
    assert_eq!(rows.masks_used, 3, "the two that did not fit were allocated all the same");

    let mut v = view(false);
    v.masks_used = MASK_LIMIT;
    let rows = object_rows(&world, &v, &reached(&[0]), &Clip::All).unwrap();
    assert_eq!(rows.rows[0].mask, 0, "no mask left: mask 0, written nowhere");
    assert_eq!((rows.masks_used, rows.mask_words.len()), (MASK_LIMIT, 0));
}

#[test]
fn the_clip_plane_and_the_prior_list_set_the_sides() {
    let world = RowWorld {
        refs: HashMap::from([(0, [vec![handle(0), handle(1)], vec![]])]),
        objects: HashMap::from([(handle(0), object(2.0)), (handle(1), object(-2.0))]),
        ..RowWorld::default()
    };
    let mut v = view(true);
    v.flags = 0x200 | 1;
    v.plane = Some(([1.0, 0.0, 0.0], 0.0));
    v.restrict_to = Some(vec![handle(0)]);
    let rows = object_rows(&world, &v, &reached(&[0]), &Clip::All).unwrap();
    assert_eq!(
        rows.rows,
        [
            Row { handle: handle(0), flags: 0x7000, mask: NO_MASK },
            Row { handle: handle(1), flags: 0x8000, mask: NO_MASK },
        ],
        "in front only, on both sides; behind only, and not in the prior list"
    );
}

#[test]
fn a_view_that_admits_all_lists_what_its_clip_rejects_on_the_first_side() {
    let mut v = view(false);
    v.flags = view_flags::ADMIT_ALL;
    let rows = object_rows(&light_world(), &v, &reached(&[0, 1]), &sphere(3.0)).unwrap();
    let far = rows.rows.iter().find(|r| r.handle == handle(2)).unwrap();
    assert_eq!(far.flags, 0xf000);
}

#[test]
fn the_view_flags_pick_the_first_partitions_type_and_no_objects() {
    let mut world = light_world();
    world.objects.get_mut(&handle(0)).unwrap().info.kind = KEPT_TYPE;
    let mut v = view(false);
    v.flags = view_flags::FIRST_PARTITION_TYPE;
    let rows = object_rows(&world, &v, &reached(&[0, 1]), &sphere(3.0)).unwrap();
    // Cluster 0's first partition keeps object 0 only; 1's keeps none.
    assert_eq!(rows.rows.iter().map(|r| r.handle).collect::<Vec<_>>(), [handle(0), handle(1)]);
    v.flags = view_flags::NO_OBJECTS;
    world.refs.clear();
    assert!(object_rows(&world, &v, &reached(&[0, 1]), &sphere(3.0)).unwrap().rows.is_empty());
}

#[test]
fn what_the_guest_would_not_do_declines() {
    let r = reached(&[0, 1]);
    let mut world = light_world();
    world.stamped.insert(1);
    assert_eq!(object_rows(&world, &view(false), &r, &sphere(3.0)), Err(Decline::layout()), "a stamped slot");

    let mut world = light_world();
    world.refs.get_mut(&0).unwrap()[0].push(0x20001);
    world.objects.insert(0x20001, object(0.0));
    assert_eq!(object_rows(&world, &view(false), &r, &sphere(3.0)), Err(Decline::layout()), "a slot under two salts");

    let mut world = light_world();
    world.objects.remove(&handle(0));
    assert_eq!(object_rows(&world, &view(false), &r, &sphere(3.0)), Err(Decline::layout()), "an unmapped body");

    let mut world = light_world();
    world.refs.remove(&1);
    assert_eq!(object_rows(&world, &view(false), &r, &sphere(3.0)), Err(Decline::field("cluster object references")));

    let mut v = view(false);
    v.masks_used = MASK_LIMIT + 1;
    assert_eq!(object_rows(&light_world(), &v, &r, &sphere(3.0)), Err(Decline::layout()));

    let mut masked = object(0.0);
    masked.clip_mask = true;
    let world = RowWorld {
        refs: HashMap::from([(0, [vec![], vec![]]), (2, [vec![handle(1)], vec![]])]),
        objects: HashMap::from([(handle(1), masked)]),
        sky: Some(2),
        ..RowWorld::default()
    };
    assert_eq!(
        object_rows(&world, &view(true), &reached(&[0]), &Clip::All),
        Err(Decline::Mode),
        "a mask for the sky pass's ordinal aliases the next field"
    );
}

#[test]
fn lights_stamped_this_pass_are_not_listed() {
    let light = |x| LightInfo { active: true, centre: [x, 0.0, 0.0], radius: 0.5, cluster: 0 };
    let mut world = LightWorld {
        refs: HashMap::from([(0, vec![handle(0), handle(1), handle(2)])]),
        lights: HashMap::from([(handle(0), light(0.0)), (handle(1), light(1.0)), (handle(2), light(9.0))]),
        ..LightWorld::default()
    };
    let view = GatherView { flags: 0, start: 0, capacity: 8 };
    let clip = sphere(3.0);
    assert_eq!(gather(&world, &view, &reached(&[0]), &clip), [handle(0), handle(1)]);
    world.stamped.insert(1);
    assert_eq!(gather(&world, &view, &reached(&[0]), &clip), [handle(0)]);
}
