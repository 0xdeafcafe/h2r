//! A map's own ground in its build: no disc. The pictures here are plain
//! squares in place of a level's.

use ground_edit::cave::Plan;
use ground_edit::{Brush, Op, Step, Stroke};

use super::*;
use crate::template::{Kind as MapKind, Template};

fn no_disc(stem: &str) -> std::result::Result<Vec<u8>, String> {
    Err(format!("no {stem} here"))
}

/// One block with a hill in the middle of it.
pub(crate) fn hill() -> Recipe {
    let raise = Op::Stroke(Stroke::new(Brush::Raise { by: 4.0 }, vec![[16.0, 16.0]], 10.0));
    Recipe { at: [0, 0], blocks: [1, 1], z: 0.5, steps: vec![Step::new("Hill", vec![raise])], pools: Vec::new() }
}

/// `recipe` with a plain picture for every material that shows.
pub(crate) fn plainly(recipe: &Recipe) -> Ready {
    let mut ready = shaped(recipe).expect("a ground");
    let cloth = |k: usize| {
        let image = Image { width: 8, height: 8, pixels: [if k == 0 { 60 } else { 200 }, 90, 60, 255].repeat(64) };
        woven(format!("plain_{k}"), image, 16.0, "hard_terrain_stone").expect("a cloth")
    };
    let count = ready.ground.paint().materials.len();
    let cloths = (0..count).map(|k| ready.shows(k).then(|| cloth(k))).collect();
    ready.wear(cloths);
    ready
}

#[test]
fn the_ground_builds_to_faces_lit_as_one_and_a_solid_block() {
    let ready = plainly(&hill().dressed(Look::GrassAndRock).expect("the look"));
    let (scene, options) = ready.under(None).expect("a scene");
    let mut built = structure_import::build(&scene, &options, &|_| None).expect("the ground builds");
    assert!(built.report.problems.is_empty(), "{:?}", built.report.problems);
    assert!(!built.brushed.collision.surfaces.is_empty());
    ready.dress(&mut built.brushed, [0.6, 0.0, 0.8]).expect("dressed");
    let b = &built.brushed;
    b.check().expect("the kit takes it");
    assert_eq!(b.materials.len(), ready.pairs.len());
    assert!(b.materials.iter().all(|m| matches!(m, Material::Blend(b) if b.times == [[2, 2]; 2])));
    // One relief for all of it, and the colour of a place in every picture
    // that lies over it: only which two show there differs.
    let blends: Vec<&Blend> =
        b.materials.iter().filter_map(|m| if let Material::Blend(b) = m { Some(b) } else { None }).collect();
    let relief = |b: &Blend| b.relief.clone().map(|r| (r.picture.name.clone(), r.times));
    assert!(blends.iter().all(|b| relief(b) == Some(("ground_relief".into(), [2, 2]))));
    let colour = |b: &Blend| b.over.pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>();
    assert!(blends.iter().all(|b| colour(b) == colour(blends[0])));
    // The hill's sides are redder than the grass round it.
    let red = |x: usize, y: usize| blends[0].over.pixels[(y * 8 * 256 + x * 8) * 4];
    let steepest = (4..28).map(|x| red(x, 16)).max().expect("a row");
    assert!(steepest > red(1, 1) + 20, "{steepest} {}", red(1, 1));
    let chart = b.chart.as_ref().expect("its light");
    assert_eq!(chart.faces.len(), b.mesh.faces.len(), "nothing but ground stands here");
    assert_eq!((chart.from, chart.size, chart.columns), ([0.0; 2], [32.0; 2], 249));
    assert_eq!(b.lighting, Lighting::Quick);
}

#[test]
fn a_wall_goes_down_from_every_edge_and_faces_out() {
    let ready = shaped(&hill()).expect("a ground");
    let sides = ready.sides();
    let (under, walls) = sides.split_last().expect("an underside");
    let low = under[0][2];
    assert_eq!(low, 0.0 - DEEP, "whole units under the lowest place, at 0.5");
    assert!(under.iter().all(|p| p[2] == low) && under.len() == 4);
    // The tops of the walls go once round the sheet.
    let round: f32 = walls.iter().map(|w| (w[0][0] - w[1][0]).abs() + (w[0][1] - w[1][1]).abs()).sum();
    assert!((round - 4.0 * 32.0).abs() < 1e-3, "{round}");
    for w in walls {
        let [a, b] = [1, 2].map(|k| [0, 1, 2].map(|i| w[k][i] - w[k - 1][i]));
        let out = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2]];
        let from_middle = [w[0][0] - 16.0, w[0][1] - 16.0];
        assert!(out[0] * from_middle[0] + out[1] * from_middle[1] > 0.0, "{w:?} faces in");
    }
    // Something may be built under a hole, so nothing closes it off below.
    let mut open = hill();
    let hole = Op::Stroke(Stroke::new(Brush::Hole { fill: false }, vec![[8.0, 8.0]], 2.0));
    open.steps.push(Step::new("Hole", vec![hole]));
    let sides = shaped(&open).expect("a ground").sides();
    assert!(sides.iter().all(|s| s[0][2] != s[2][2]), "an underside over a hole");
}

/// Two blocks by two of field, with a cave down into it.
pub(crate) fn with_a_cave() -> Recipe {
    let mut recipe = Recipe { at: [0, 0], blocks: [2, 2], z: 0.5, steps: Vec::new(), pools: Vec::new() }
        .dressed(Look::GrassAndRock)
        .expect("the look");
    let plan = Plan { width: 3.0, height: 2.2, room: 4.0, rough: 0.2, seed: 1, depth: 0.0, out: false };
    let ground = recipe.make().expect("a field");
    let cave = plan.cave("den", &ground, &[[32.0, 12.0], [32.0, 44.0]]).expect("a cave");
    recipe.steps.push(Step::new("Cave", vec![Op::Cave(cave)]));
    recipe
}

#[test]
fn a_cave_is_solid_rock_lit_apart_from_the_ground_over_it() {
    let ready = plainly(&with_a_cave());
    assert!(!ready.rock.is_empty());
    let of = &ready.ground.paint().materials[ready.rock_of].name;
    assert_eq!(ground_edit::materials::source(of).map(|s| s.kind), Some(ground_edit::Kind::Rock), "{of} is the ground's own rock");
    let sides = ready.sides();
    let under = sides.last().expect("an underside");
    assert!(under.iter().all(|p| p[2] == under[0][2]), "its rock closes what the mouth takes out");
    assert!(ready.rock.iter().flatten().all(|c| c.0[2] > under[0][2]), "the block of earth goes deeper than it");
    let (scene, options) = ready.under(None).expect("a scene");
    let mut built = structure_import::build(&scene, &options, &|_| None).expect("it builds");
    assert!(built.report.problems.is_empty(), "{:?}", built.report.problems);
    ready.dress(&mut built.brushed, [0.6, 0.0, 0.8]).expect("dressed");
    let b = &built.brushed;
    b.check().expect("the kit takes it");
    let rock = b.materials.iter().position(|m| matches!(m, Material::Picture(p) if p.name == ROCK)).expect("its rock");
    let Material::Picture(p) = &b.materials[rock] else { unreachable!() };
    assert_eq!(p.image.width, 8, "the ground's own picture, with its colours");
    let of_rock = b.material.iter().filter(|m| usize::from(**m) == rock).count();
    assert!(of_rock > 0);
    assert_eq!(b.chart.as_ref().expect("the ground's light").faces.len(), b.mesh.faces.len() - of_rock);
    assert!(ready.note().contains("a cave in"), "{}", ready.note());

    // A game that has the ground as live patches keeps the rock.
    let left = gone(&with_a_cave()).expect("what is left");
    assert_eq!(left.rock.len(), ready.rock.len());
}

#[test]
fn a_ground_that_is_gone_leaves_a_scrap_of_each_material_in_the_same_order() {
    let recipe = hill().dressed(Look::GrassAndRock).expect("the look");
    let stood = plainly(&recipe);
    let left = gone(&recipe).expect("what is left");
    let order = |ready: &Ready| {
        let mut seen = Vec::new();
        for (_, pair) in &ready.faces {
            if !seen.contains(pair) {
                seen.push(*pair);
            }
        }
        seen
    };
    assert_eq!(order(&left), order(&stood));
    assert_eq!(left.faces.len(), order(&stood).len(), "one scrap each");
    let lowest = |ready: &Ready| ready.faces.iter().flat_map(|(t, _)| t).map(|c| c.0[2]).fold(f32::MAX, f32::min);
    assert!(lowest(&left) <= lowest(&stood) - DEEP, "far under where it was");
    let (scene, options) = left.under(None).expect("a scene");
    let built = structure_import::build(&scene, &options, &|_| None).expect("it builds");
    assert!(built.brushed.collision.surfaces.len() >= left.faces.len());
    assert!(!nothing_solid().expect("nothing").surfaces.is_empty(), "a game takes no empty collision");
}

#[test]
fn a_layer_is_built_in_its_own_size_turn_and_sound() {
    let plain = || {
        let pixels = (0..64).flat_map(|n: u8| [n * 3, 90, 60, 255]).collect();
        woven("plain".into(), Image { width: 8, height: 8, pixels }, 16.0, "hard_terrain_stone").expect("a cloth")
    };
    let layer = ground_edit::Material::new("ground/coagulation_grass");
    assert_eq!(plain().laid_as(&layer), plain(), "as it comes");
    let mine = ground_edit::Material { times: Some(4), turns: 1, sounds: Some(Kind::Snow), ..layer };
    let laid = plain().laid_as(&mine);
    assert_eq!((laid.across, laid.made_of), (4.0, "soft_terrain_snow"));
    assert_ne!(laid.picture.image, plain().picture.image);
    let mut back = laid.clone();
    for _ in 0..3 {
        back = back.laid_as(&mine);
    }
    assert_eq!((&back.picture.image, &back.tile), (&plain().picture.image, &plain().tile), "four quarters are a whole turn");

    // The build repeats each of a pair's pictures by its own size.
    let mut ready = plainly(&hill().dressed(Look::GrassAndRock).expect("the look"));
    let first = ready.cloths[0].take().expect("the first layer shows");
    ready.cloths[0] = Some(first.laid_as(&mine));
    let (scene, options) = ready.under(None).expect("a scene");
    let mut built = structure_import::build(&scene, &options, &|_| None).expect("it builds");
    ready.dress(&mut built.brushed, [0.6, 0.0, 0.8]).expect("dressed");
    let times: Vec<_> = built.brushed.materials.iter().filter_map(|m| if let Material::Blend(b) = m { Some(b.times) } else { None }).collect();
    assert!(times.iter().flatten().any(|t| *t == [8, 8]) && times.iter().flatten().any(|t| *t == [2, 2]), "{times:?}");
}

#[test]
fn ground_of_two_materials_is_the_one_most_of_it_shows() {
    let ready = plainly(&hill().dressed(Look::GrassAndRock).expect("the look"));
    let mixed = ready.pairs.iter().position(|p| p[0] != p[1]).expect("grass and rock meet");
    for want in ready.pairs[mixed] {
        let mut only = ready.clone();
        only.faces.retain(|(corners, _)| {
            let middle = [0, 1].map(|i| corners.iter().map(|c| c.0[i]).sum::<f32>() / 3.0);
            only.ground.material_at(middle) == Some(want)
        });
        assert!(!only.faces.is_empty(), "material {want} shows");
        assert_eq!(only.mostly()[mixed], want);
    }
}

#[test]
fn only_the_shaders_a_build_makes_for_ground_are_ground() {
    let made = format!("scenarios\\multi\\yard\\shaders\\import\\{}", over_name([0, 1]));
    assert!(disc_ground::draws_built(&made));
    assert!(!disc_ground::draws_built("scenarios\\multi\\yard\\shaders\\import\\brick"));
    assert!(!disc_ground::draws_built("scenarios\\multi\\ground_over_there\\shaders\\grass"));
}

#[test]
fn a_material_is_read_from_the_level_that_has_it_and_a_missing_level_is_named() {
    // Bare ground is the plain material, which no disc is needed for.
    let bare = ready(&hill(), "coagulation", &no_disc).expect("the plain material");
    assert_eq!(bare.cloths.len(), 1);
    let recipe = hill().dressed(Look::GrassAndRock).expect("the look");
    let grass = recipe.make().expect("a ground").paint().materials[0].name.clone();
    let level = disc_ground::source(&grass).expect("a listed material").map;
    let why = ready(&recipe, "coagulation", &no_disc).expect_err("no disc").to_string();
    assert!(why.contains(&grass) && why.contains(&format!("no {level} here")), "{why}");
}

#[test]
fn the_ground_a_new_map_has_is_a_field_with_hills_all_round() {
    let t = Template::named(crate::FIRST).expect("the first template");
    let recipe = t.land.as_ref().expect("its ground").recipe().expect("its steps");
    let ready = plainly(&recipe);
    let z = |x: f32, y: f32| ready.ground.at_place([x, y]).expect("ground").z;
    let mut places: Vec<[f32; 3]> = t.multiplayer.spawns.iter().map(|s| s.at).collect();
    places.extend(t.multiplayer.flags.iter().map(|f| f.at));
    places.extend(t.multiplayer.items.iter().map(|i| i.at));
    places.push(t.campaign.start.at);
    places.push(t.campaign.ai.squad.at);
    places.extend(&t.campaign.ai.zone.firing_positions);
    for at in places {
        let under = ready.ground.at_place([at[0], at[1]]).expect("ground under it");
        assert!(under.slope < 25.0, "{at:?} is on a slope of {} degrees", under.slope);
        assert!((ready.over(at)[2] - under.z - at[2]).abs() < 1e-4, "{at:?}");
    }
    // Whoever stands in the field sees hills wherever they look.
    let middle = z(0.0, 0.0);
    for i in 0..72 {
        let (y, x) = (i as f32 * 5.0).to_radians().sin_cos();
        let top = (36..62).map(|r| z(x * r as f32, y * r as f32)).fold(f32::MIN, f32::max);
        assert!(top - middle > 2.0, "{} degrees round the hills are {} high", i * 5, top - middle);
    }
    assert!(ready.faces.len() < Budget::default().triangles + 1, "{}", ready.faces.len());
}

#[test]
fn a_package_s_ground_and_sky_lead_over_the_template_s() {
    let dir = tempfile::tempdir().expect("a folder");
    let at = dir.path();
    let t = Template::named(crate::FIRST).expect("the first template");
    assert!(t.sky_preset.is_some());
    // A package that keeps neither has neither.
    let bare = t.clone().of_package(at, MapKind::Multiplayer).expect("an empty folder");
    assert!(bare.land.is_none() && bare.sky_preset.is_none() && bare.worn.is_none());

    keep(at, Some(&hill())).expect("written");
    let own = t.of_package(at, MapKind::Multiplayer).expect("its ground");
    assert_eq!(own.land, Some(Land::of(hill())));
    assert!(own.ground_ready().is_err(), "its materials are not read yet");
    let (own, sky) = own.prepared(MapKind::Multiplayer, &no_disc).expect("plain ground");
    assert!(own.ground_ready().expect("read").is_some() && sky.is_none());
    // Places are over this ground: the hill is 4 over 0.5.
    assert!((own.stood([16.0, 16.0, 0.05])[2] - 4.55).abs() < 0.01);

    assert_eq!(read_built(at), None, "not built yet");
    keep_built(at, Some(&hill())).expect("written");
    assert_eq!(read_built(at), read(at).expect("read"));
    keep_built(at, None).expect("taken away");
    assert_eq!(read_built(at), None);
}

#[test]
fn a_template_starts_under_the_sky_it_names() {
    let mut t = Template::named(crate::FIRST).expect("the first template");
    t.land = None;
    let (ready, sky) = t.prepared(MapKind::Multiplayer, &no_disc).expect("a sky");
    assert_eq!(sky, sky_edit::presets::named("clear day"));
    let sun = ready.worn.expect("drawn").worn.lamp;
    assert!(sun.up > 10.0 && sun.power > 0.3, "a day has a sun and shadows: {sun:?}");
    t.sky_preset = Some("plaid".into());
    let why = t.prepared(MapKind::Multiplayer, &no_disc).expect_err("no such sky").to_string();
    assert!(why.contains("plaid") && why.contains("clear day"), "{why}");
}
