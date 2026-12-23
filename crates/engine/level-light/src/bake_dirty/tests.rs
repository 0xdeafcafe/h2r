use super::*;

fn inputs() -> Inputs {
    Inputs {
        recipe: recipe_fields(&Recipe::default()),
        map_checksum: 7,
        structures: BTreeMap::from([(0, 100), (1, 200)]),
        lights: vec![
            ("sky[0] sky\\clear".into(), vec![1, 2]),
            ("fixture[0] lights\\lamp".into(), vec![0, 10]),
            ("fixture[1] lights\\lamp".into(), vec![0, 20]),
            ("ligh lights\\lamp".into(), vec![9]),
        ],
        materials: BTreeMap::from([("shaders\\rock".into(), 1)]),
    }
}

/// Fixtures whose row's second byte is their area; BSP 0, range one area.
struct Rooms;

impl Areas for Rooms {
    fn fixture_reach(&self, row: &[u8]) -> Option<(u16, BTreeSet<u32>)> {
        Some((0, BTreeSet::from([u32::from(row[1])])))
    }

    fn pages_of(&self, bsp: u16, areas: &BTreeSet<u32>) -> Option<BTreeSet<u32>> {
        (bsp == 0).then(|| areas.iter().map(|a| a * 2).collect())
    }
}

fn caps() -> Caps {
    Caps { pages: true }
}

#[test]
fn nothing_changed_is_nothing_to_bake() {
    assert!(diff(Some(&inputs()), &inputs(), &Rooms).is_empty());
}

#[test]
fn a_level_with_no_bundle_is_a_first_bake_of_the_map() {
    let e = diff(None, &inputs(), &Rooms);
    assert_eq!(e, vec![Edit { cause: Cause::FirstBake, reach: Reach::Map }]);
    let mut d = Dirty::new([0, 1]);
    d.mark_all(&e);
    assert_eq!(d.plan(caps(), &Rooms, None), vec![Piece::Bsp(0), Piece::Bsp(1)]);
}

#[test]
fn the_recipe_and_the_sky_reach_the_whole_map() {
    let mut now = inputs();
    now.recipe = recipe_fields(&Recipe { sky_gain: 2.0, ..Recipe::default() });
    now.lights[0].1 = vec![3];
    let e = diff(Some(&inputs()), &now, &Rooms);
    assert!(e.contains(&Edit { cause: Cause::Recipe("sky gain".into()), reach: Reach::Map }));
    assert!(e.contains(&Edit { cause: Cause::Sky("sky[0] sky\\clear".into()), reach: Reach::Map }));
    let mut d = Dirty::new([0, 1]);
    d.mark_all(&e);
    assert_eq!(d.plan(caps(), &Rooms, None), vec![Piece::Bsp(0), Piece::Bsp(1)]);
}

#[test]
fn setting_changing_or_clearing_texels_per_metre_reaches_the_whole_map() {
    let mut baked = inputs();
    for texels_per_metre in [Some(16.0), Some(24.0), None] {
        let mut now = baked.clone();
        now.recipe = recipe_fields(&Recipe { texels_per_metre, ..Recipe::default() });
        assert_eq!(
            diff(Some(&baked), &now, &Rooms),
            vec![Edit { cause: Cause::Recipe("texels per metre".into()), reach: Reach::Map }]
        );
        baked = now;
    }
}

#[test]
fn a_moved_light_reaches_its_old_and_new_areas_only() {
    let mut now = inputs();
    now.lights[1].1 = vec![0, 30];
    let e = diff(Some(&inputs()), &now, &Rooms);
    assert_eq!(
        e,
        vec![Edit { cause: Cause::Light("lights\\lamp".into()), reach: Reach::Areas { bsp: 0, areas: BTreeSet::from([10, 30]) } }]
    );
    let mut d = Dirty::new([0, 1]);
    d.mark_all(&e);
    let plan = d.plan(caps(), &Rooms, None);
    assert_eq!(
        plan,
        vec![Piece::Pages { bsp: 0, areas: BTreeSet::from([10, 30]), pages: BTreeSet::from([20, 60]) }]
    );
    assert_eq!(d.units().count(), 2);
}

#[test]
fn a_fixture_inserted_before_the_others_is_one_change_not_all() {
    let mut now = inputs();
    now.lights.insert(1, ("fixture[0] lights\\lamp".into(), vec![0, 5]));
    now.lights[2].0 = "fixture[1] lights\\lamp".into();
    now.lights[3].0 = "fixture[2] lights\\lamp".into();
    let e = diff(Some(&inputs()), &now, &Rooms);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].reach, Reach::Areas { bsp: 0, areas: BTreeSet::from([5]) });
}

#[test]
fn a_light_definition_reaches_the_areas_of_its_fixtures() {
    let mut now = inputs();
    now.lights[3].1 = vec![8];
    let e = diff(Some(&inputs()), &now, &Rooms);
    assert_eq!(e[0].reach, Reach::Areas { bsp: 0, areas: BTreeSet::from([10, 20]) });
}

#[test]
fn where_a_light_reaches_is_not_known_the_whole_map_is_dirty() {
    let mut now = inputs();
    now.lights[1].1 = vec![0, 30];
    let e = diff(Some(&inputs()), &now, &NoAreas);
    assert_eq!(e, vec![Edit { cause: Cause::Light("lights\\lamp".into()), reach: Reach::Map }]);
}

#[test]
fn areas_whose_pages_are_not_known_bake_their_bsp() {
    let mut d = Dirty::new([0, 1]);
    d.mark(&Edit { cause: Cause::Light("l".into()), reach: Reach::Areas { bsp: 1, areas: BTreeSet::from([3]) } });
    assert_eq!(d.plan(caps(), &Rooms, None), vec![Piece::Bsp(1)], "Rooms knows BSP 0 only");
    d.mark(&Edit { cause: Cause::Light("l".into()), reach: Reach::Areas { bsp: 0, areas: BTreeSet::from([3]) } });
    assert_eq!(d.plan(Caps { pages: false }, &Rooms, None), vec![Piece::Bsp(0), Piece::Bsp(1)], "a baker with no page seam");
}

#[test]
fn geometry_dirties_its_bsp_and_a_material_the_map() {
    let mut now = inputs();
    now.structures.insert(1, 201);
    now.materials.insert("shaders\\rock".into(), 2);
    let e = diff(Some(&inputs()), &now, &Rooms);
    assert!(e.contains(&Edit { cause: Cause::Geometry, reach: Reach::Bsp(1) }));
    assert!(e.contains(&Edit { cause: Cause::Material("shaders\\rock".into()), reach: Reach::Map }));
}

#[test]
fn the_active_bsp_bakes_first() {
    let mut d = Dirty::new([0, 1, 2]);
    d.mark(&Edit { cause: Cause::Geometry, reach: Reach::Map });
    let order: Vec<u16> = d.plan(caps(), &Rooms, Some(2)).iter().map(Piece::bsp).collect();
    assert_eq!(order, vec![2, 0, 1]);
}

#[test]
fn a_finished_bake_cleans_what_it_covered_and_not_what_was_edited_since() {
    let mut d = Dirty::new([0]);
    let area = |a: u32| Edit { cause: Cause::Light("l".into()), reach: Reach::Areas { bsp: 0, areas: BTreeSet::from([a]) } };
    d.mark(&area(1));
    let started = d.mark_now();
    d.mark(&area(2));
    assert!(d.touched_since(0, started));
    let piece = Piece::Pages { bsp: 0, areas: BTreeSet::from([1, 2]), pages: BTreeSet::from([2, 4]) };
    d.clean(&piece, started);
    assert_eq!(d.units().areas, vec![(0, vec![2])], "area 2 was edited after the bake started");
    d.clean(&piece, d.mark_now());
    assert!(d.is_clean());
}

#[test]
fn a_whole_bsp_edited_again_stays_dirty_after_its_stale_bake() {
    let mut d = Dirty::new([0]);
    d.mark(&Edit { cause: Cause::Geometry, reach: Reach::Bsp(0) });
    let started = d.mark_now();
    d.mark(&Edit { cause: Cause::Geometry, reach: Reach::Bsp(0) });
    d.clean(&Piece::Bsp(0), started);
    assert!(!d.is_clean());
    d.clean(&Piece::Bsp(0), d.mark_now());
    assert!(d.is_clean());
}
