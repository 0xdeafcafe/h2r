//! All campaign levels, including the ones with no squads. No game needed.
use crate::app::App;
use scenario_edit::{BlockKind, encounters::{audit::zone_bsp, start_position}};

fn census(name: &str) {
    let path = super::cine_shots::disc().expect("H2_DISC or disc/halo2.iso");
    let mut app = App::new();
    app.session.build_scenes = false;
    app.session.open_disc(&path).unwrap();
    let source = app.session.disc_maps().iter().find(|(n, _)| n == name).unwrap().1.clone();
    app.session.open(source).unwrap();
    app.scenario_bsps();
    let level = app.session.collision().unwrap();
    let state = app.session.encounters().unwrap();
    assert!(state.error.is_none(), "{name}: {:?}", state.error);
    let mut total = 0;
    let mut assigned = 0;
    let mut agreed = 0;
    let mut missed = Vec::new();
    let mut check = |label: String, point, recorded: Option<usize>| {
        total += 1;
        assigned += usize::from(recorded.is_some());
        if let Some(hit) = level.locate(point, None) {
            agreed += usize::from(recorded == Some(hit.bsp));
        } else {
            missed.push((label, point));
        }
    };
    for squad in &state.now.squads {
        let zone = usize::try_from(squad.zone()).ok().and_then(|i| state.now.zones.get(i));
        for (i, start) in squad.starts.iter().enumerate() {
            check(format!("{} {i}", squad.name()), start_position(start), zone.and_then(|z| zone_bsp(&z.raw)));
        }
    }
    let starts = app.session.scenario().unwrap().block(BlockKind::StartingLocations);
    for m in app.session.markers().iter().filter(|m| m.block == BlockKind::StartingLocations) {
        let r = starts.entry(m.index).unwrap();
        check(format!("player {}", m.index), m.position, usize::try_from(i16::from_le_bytes([r[0x12],r[0x13]])).ok());
    }
    let raw = app.bsp_repairs(true);
    let count = |code: &str| raw.iter().filter(|(p, _)| p.code == code).count();
    let shown = app.bsp_repairs(false);
    println!("{name}: landed {}/{total}, agree {agreed}/{assigned} recorded, raw zone {}, squad/zone {}, object {}, after source exclusions {}",
        total - missed.len(), count("zone.bsp"), count("squad.zone_bsp"), count("object.bsp"), shown.len());
    assert!(shown.is_empty(), "{name}: {shown:?}");
    // Find a real pair whose assignment would be wrong on this map.
    // The test prints the same edit an agent can make and undo for a photo.
    let pair = state.now.squads.iter().enumerate().find_map(|(i, s)| {
        let start = s.starts.first()?;
        let hit = level.locate(start_position(start), None)?;
        if !hit.unique || !s.starts.iter().all(|p| {
            p[0x10..0x12] == [255, 255] && level.locate(start_position(p), None)
                .is_some_and(|h| h.unique && hit.bsp == h.bsp)
        }) { return None; }
        let z = state.now.zones.iter().enumerate().position(|(z, row)| {
            if s.zone() == z as i16 { return false; }
            let owner = zone_bsp(&row.raw).or_else(|| {
                let b = level.locate(scenario_edit::encounters::position_at(row.positions.first()?), None)?.bsp;
                row.positions.iter().all(|p| p[0xc..0xe] == [255, 255]
                    && level.locate(scenario_edit::encounters::position_at(p), None)
                        .is_some_and(|l| l.unique && l.bsp == b)).then_some(b)
            });
            owner.is_some_and(|b| b != hit.bsp && b < level.bsps.len())
        })?;
        Some((i, z, hit.bsp))
    });
    // Exercise the same repair as the Problems link on a real assignment.
    let object = app.session.markers().iter().find_map(|m| {
        let scenario = app.session.scenario()?;
        let row = scenario.block(m.block).entry(m.index)?;
        if level.bsps.len() < 2 || !level.locate(m.position, None)?.unique
            || scenario.block(m.block).def.object_type.is_none() || row[0x30] != 0 { return None; }
        let old = scenario.get(m.block, m.index, "origin bsp").ok()?.as_int()?;
        (old == level.locate(m.position, None)?.bsp as i64).then_some((m.block, m.index, old))
    });
    if let Some((kind, index, old)) = object {
        let bad = scenario_edit::Value::Int((old + 1) % level.bsps.len() as i64);
        app.session.apply(scenario_edit::Command::set(kind, index, "origin bsp", bad)).unwrap();
        let problem = app.bsp_repairs(false).into_iter().next().unwrap().0;
        app.dispatch(crate::app::Action::FixBsps(problem.field));
        assert!(app.bsp_repairs(false).is_empty());
        assert!(app.session.undo());
        assert_eq!(app.session.scenario().unwrap().get(kind, index, "origin bsp").unwrap(), bad);
        app.dispatch(crate::app::Action::FixBsps(None));
        assert!(app.bsp_repairs(false).is_empty());
    }
    if let Some((i, z, bsp)) = pair {
        use scenario_edit::encounters::{Target, Val};
        use serde_json::json;
        let target = json!({"kind":"squad","index":i});
        println!("{name} photo: encounters.select {}", json!({"target":target}));
        println!("{name} photo: area.render {}", json!({"bsp":bsp,"menu":true}));
        println!("{name} photo: encounters.edit {}", json!({"op":"set","target":target,"fields":{"initial_zone":z}}));
        app.session.edit_encounters("change zone", None, |e, limits| {
            e.set(Target::Squad(i), "initial_zone", Val::Int(z as i64), &limits)
        }).unwrap();
        let problem = app.bsp_repairs(false).into_iter().find(|(p, _)| p.code == "squad.zone_bsp").unwrap().0;
        app.dispatch(crate::app::Action::FixBsps(problem.field));
        assert!(app.bsp_repairs(false).is_empty());
        assert!(app.session.undo());
        assert_eq!(app.session.encounters().unwrap().now.squads[i].zone(), z as i16);
    }
    assert!(missed.is_empty(), "{name}: {missed:?}");
}

macro_rules! levels {
    ($($test:ident),*) => { $(
        #[test]
        #[ignore = "reads the Halo 2 disc"]
        fn $test() { census(&stringify!($test)[4..]); }
    )* };
}
levels!(bsp_00a_introduction, bsp_01a_tutorial, bsp_01b_spacestation,
    bsp_03a_oldmombasa, bsp_03b_newmombasa, bsp_04a_gasgiant, bsp_04b_floodlab,
    bsp_05a_deltaapproach, bsp_05b_deltatowers, bsp_06a_sentinelwalls, bsp_06b_floodzone,
    bsp_07a_highcharity, bsp_07b_forerunnership, bsp_08a_deltacliffs, bsp_08b_deltacontrol);

/// Bypass the on-disk cache so that a previous render cannot make the test
/// pass. Use the same meshes, wall cut, compositor and row crops as the picker.
fn picker_picture(name: &str) {
    use level_view::atlas::PIXELS;
    use crate::app::rendered_bsp::pictures::Prepared;
    use level_view::atlas_picture::Renderer;
    use std::collections::HashSet;
    use std::time::Instant;

    let path = super::cine_shots::disc().expect("H2_DISC or disc/halo2.iso");
    let mut app = App::new();
    app.session.build_scenes = false;
    app.session.open_disc(&path).unwrap();
    let source = app.session.disc_maps().iter().find(|(n, _)| n == name).unwrap().1.clone();
    app.session.open(source.clone()).unwrap();
    let started = Instant::now();
    app.update_bsp();
    let cold = app.bsp_map_picture().unwrap();
    let atlas = app.bsp_atlas().unwrap().clone();
    assert!(!atlas.parts.is_empty(), "{name}: no structures");
    println!("{name}: cold plan {:?}", started.elapsed());

    // Count actual wall intersections well inside the floor extents, away
    // from the arrow. A closed rectangle with its perimeter traced fails.
    let view = app.areas.rendered.pictures.frame(app.bsp_now());
    let [mx, my] = view.local(atlas.project(app.session.camera().eye()));
    let mut interior = 0;
    let side = level_view::atlas::SIDE;
    for part in &atlas.parts {
        let (mut lo, mut hi) = ([side; 2], [0; 2]);
        for (i, &v) in part.mask.iter().enumerate() {
            if v == 0 { continue; }
            let xy = [i%side, i/side];
            for k in 0..2 {
                lo[k] = lo[k].min(xy[k]);
                hi[k] = hi[k].max(xy[k]);
            }
        }
        for (i, &wall) in part.walls.iter().enumerate() {
            let xy = [i%side, i/side];
            let [x,y] = view.local(xy.map(|v| v as f32 + 0.5));
            if wall < 96 || (x-mx).hypot(y-my) < 32.
                || ![x,y].iter().all(|v| (0.0..PIXELS as f32).contains(v)) { continue; }
            let at = 4*(y as usize * PIXELS + x as usize);
            if (0..2).all(|k| xy[k] > lo[k]+2 && xy[k]+2 < hi[k])
                && cold.rgba[at..at+3] != cold.rgba[..3]
            {
                interior += 1;
            }
        }
    }
    assert!(interior >= 12, "{name}: only {interior} internal wall pixels on the cold plan");

    let loaded = app.session.take_picker_geometry();
    assert!(atlas.parts.len() == 1 || loaded.is_some(), "{name}: picker lost the opening meshes");
    let mut renderer = Renderer::new(&source, loaded).unwrap();
    let colours = |bytes: &[u8]| {
        bytes.chunks_exact(4).filter(|p| p[3] != 0)
            .map(|p| [p[0],p[1],p[2]]).collect::<HashSet<_>>().len()
    };
    for i in 0..atlas.parts.len() {
        let layer = renderer.draw(&atlas, i).unwrap_or_else(|e| panic!("{name} BSP {i}: {e}"));
        let distinct = colours(&layer.rgba);
        println!("{name} BSP {i}: {distinct} colours, {:?}, {:?}", started.elapsed(), layer.warning);
        assert!(distinct >= 24, "{name} BSP {i}: {distinct} colours before walls and labels");
        app.areas.rendered.pictures.receive(i, Prepared::rendered(layer.rgba, atlas.parts[i].frame));
        assert_eq!(app.areas.rendered.picture_state(i as u16), "ready");
    }
    let picture = app.bsp_map_picture().unwrap();
    assert!(colours(&picture.rgba) >= 128 && picture.rgba != cold.rgba, "{name}: flat picker");
    let mut rows = 0;
    app.areas.rendered.pictures.upload(|i, kind, row| {
        if kind != "row" { return None; }
        assert!(colours(&row.rgba) >= 24, "{name} BSP {i}: flat crop");
        rows += 1;
        None
    });
    assert_eq!(rows, atlas.parts.len());
}

#[test]
#[ignore = "reads the Halo 2 disc"]
fn bsp_picker_03a_oldmombasa() { picker_picture("03a_oldmombasa"); }

#[test]
#[ignore = "reads the Halo 2 disc"]
fn bsp_picker_05a_deltaapproach() { picker_picture("05a_deltaapproach"); }

#[test]
#[ignore = "reads the Halo 2 disc"]
fn bsp_picker_08b_deltacontrol() { picker_picture("08b_deltacontrol"); }
