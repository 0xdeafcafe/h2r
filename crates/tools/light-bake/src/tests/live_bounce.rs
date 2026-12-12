//! The live sun's bounce (live-bounce.md, "The live sun's bounce"): the file
//! made from an invented shaft's transport, and its CPU reference
//! (`level_packs::live_bounce::Solver`) with the sun turned and dragged.
use super::{GREY, bake, room, sky};
use crate::transport::{self, At, Cell, Links, Receiver, Surfel, Transport, sender};
use crate::{Solid, V3, World, dot, live, solve, unit};
use level_packs::live_bounce::{LiveBounce, Mode, REFERENCE_PASSES, REFERENCE_PER_FRAME, SETTLE_FRAMES, Solver, surfel_of, tap_weight};

/// Each wall's receivers' grid.
const GRID: [u32; 2] = [4, 12];

/// Each wall's inward normal, by page.
const WALLS: [V3; 4] = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]];

/// An open-topped grey shaft, 2 by 2 and 6 high, with a grid of 4 by 12
/// receivers on each wall: page 0 the -x wall (facing +x), 1 the +x wall,
/// 2 the -y wall, 3 the +y wall. Narrow and tall, so a wall sees more of
/// the wall opposite it than of either beside it (for long strips, a view
/// factor of 0.41 against 0.29).
fn shaft() -> (World<'static>, Transport) {
    shaft_of(&sky(1))
}

/// [`shaft`] traced with `sources`.
fn shaft_of(sources: &crate::Sources) -> (World<'static>, Transport) {
    let m = [Some(0), Some(0), Some(0), Some(0), Some(0), None];
    let world = World::new(room([0.0; 3], [2.0, 2.0, 6.0], m, 0), vec![GREY], &Solid);
    let mut receivers = Vec::new();
    for (page, axis, at, sign) in [(0u32, 0usize, 0.0f32, 1.0f32), (1, 0, 2.0, -1.0), (2, 1, 0.0, 1.0), (3, 1, 2.0, -1.0)] {
        let mut n = [0.0; 3];
        n[axis] = sign;
        for y in 0..GRID[1] as u16 {
            for x in 0..GRID[0] as u16 {
                let mut p = [0.0; 3];
                p[axis] = at;
                p[1 - axis] = 0.25 + 0.5 * f32::from(x);
                p[2] = 0.25 + 0.5 * f32::from(y);
                receivers.push(Receiver { position: p, normal: n, geometric: n, cluster: 0, chart: page, at: At::Texel { page, x, y } });
            }
        }
    }
    let t = bake(&world, sources, receivers);
    (world, t)
}

fn bounce_file(t: &Transport, to_sun: V3) -> LiveBounce {
    let rho = solve::reflectance(t, 1.0);
    live::make(
        t,
        &live::Inputs {
            state_hash: content_hash::Sha256([1; 32]),
            to_sun,
            k: [1.0; 3],
            rho: &rho,
            lit: &|_| true,
            grid: &|_| Some(GRID),
            fine: None,
            dynamic: None,
        },
    )
    .unwrap()
}

/// Each surfel's lit fraction towards `to_sun`, by the bake's shadow ray.
fn lit_fraction(world: &World, t: &Transport, to_sun: V3) -> Vec<f32> {
    t.surfels
        .iter()
        .map(|s| if transport::sun_share(world, to_sun, s.position, s.normal) > 0.0 { 1.0 } else { 0.0 })
        .collect()
}

/// Runs the live bounce at `to_sun` until it settles (the reference first,
/// when it has not run).
fn settle(s: &mut Solver<'_>, world: &World, t: &Transport, to_sun: V3) {
    let mut visible = |d: V3| lit_fraction(world, t, d);
    for _ in 0..(REFERENCE_PASSES / REFERENCE_PER_FRAME + SETTLE_FRAMES + 1) {
        s.step(to_sun, 1.0, Mode::Drawn, &mut visible, &|_, _, _| [0.0; 3]);
    }
    assert!(s.schedule.settled());
}

/// The mean over a wall's texels of its live bounce, or of the change that
/// makes from the baked sun's.
fn on_wall(s: &Solver<'_>, page: usize, change: bool) -> f32 {
    let mut sum = 0.0;
    for y in 0..GRID[1] {
        for x in 0..GRID[0] {
            sum += if change { s.change(page, x, y)[0] } else { s.texel(page, x, y, [0.0; 3], Mode::Alone)[0] };
        }
    }
    sum / (GRID[0] * GRID[1]) as f32
}

#[test]
fn the_file_drops_sky_links_and_each_texel_gathers_the_walls_its_receiver_sees() {
    let (_, t) = shaft();
    let lb = bounce_file(&t, [0.0, 0.0, 1.0]);
    assert_eq!(lb.surfels.len(), t.surfels.len());
    let to_surfels = t.surfel_links.packed.iter().filter(|&&l| sender(l) < t.surfels.len()).count();
    assert!(to_surfels < t.surfel_links.packed.len(), "the open top sends sky links");
    assert_eq!(lb.links.len(), to_surfels, "only links to surfels are kept");
    assert_eq!(lb.pages.iter().map(|p| p.page).collect::<Vec<_>>(), vec![0, 1, 2, 3]);
    assert_eq!(lb.gather_count(), t.receivers.len(), "a gather a texel receiver");
    for p in &lb.pages {
        assert_eq!(p.crop, [0, 0, GRID[0], GRID[1]]);
        for y in 0..GRID[1] {
            for x in 0..GRID[0] {
                let g = p.gather_at(x, y).expect("every texel has a gather");
                let words = lb.gather(g);
                assert!(words.len() <= live::MAX_GATHER);
                let sum: f32 = words.iter().map(|&w| tap_weight(w)).sum();
                assert!(sum > 0.2 && sum <= 1.0 + 4e-3, "page {}: the walls a receiver sees, under its sky: {sum}", p.page);
                for &w in words {
                    assert!(dot(lb.surfels[surfel_of(w)].normal, WALLS[p.page as usize]) < 0.5, "page {} gathers its own flat wall", p.page);
                }
            }
        }
    }
    assert_eq!(LiveBounce::from_bytes(&lb.to_bytes()).unwrap(), lb);
}

/// The owner's check: the sun baked over the +x wall lights the top of the
/// -x wall (the floor stays in shade), whose bounce falls most on the +x
/// wall opposite; turned a quarter to come over the +y wall, it lights the
/// -y wall, and the bounce moves to the +y wall, away from the +x one.
#[test]
fn a_sun_turned_a_quarter_moves_the_bounce_to_the_wall_opposite_the_newly_lit_one() {
    let (world, t) = shaft();
    let (east, north) = (unit([1.0, 0.0, 2.0]).unwrap(), unit([0.0, 1.0, 2.0]).unwrap());
    let lb = bounce_file(&t, east);
    let mut s = Solver::new(&lb);
    settle(&mut s, &world, &t, east);
    let before = [0, 1, 2, 3].map(|p| on_wall(&s, p, false));
    assert!(before[1] > before[2] && before[1] > before[3], "baked: the bounce is opposite the lit -x wall: {before:?}");
    for p in 0..4 {
        assert!(on_wall(&s, p, true).abs() < 1e-5, "baked sun: nothing changes on page {p}");
    }
    settle(&mut s, &world, &t, north);
    let after = [0, 1, 2, 3].map(|p| on_wall(&s, p, false));
    assert!(after[3] > after[0] && after[3] > after[1], "turned: the bounce is opposite the lit -y wall: {after:?}");
    assert!(after[3] > before[3] && after[1] < before[1], "before {before:?} after {after:?}");
    assert!(on_wall(&s, 3, true) > 0.0 && on_wall(&s, 1, true) < 0.0, "the drawn change follows");
}

/// A sun dragged a quarter turn over 30 frames, as Studio's Sun strip or a
/// script moves it, settles where a sun set straight there does.
#[test]
fn a_sun_moved_every_frame_settles_where_one_set_there_does() {
    let (world, t) = shaft();
    let at = |f: u32| {
        let yaw = std::f32::consts::FRAC_PI_2 * f as f32 / 30.0;
        unit([yaw.cos(), yaw.sin(), 2.0]).unwrap()
    };
    let lb = bounce_file(&t, at(0));
    let (mut moved, mut set) = (Solver::new(&lb), Solver::new(&lb));
    settle(&mut moved, &world, &t, at(0));
    settle(&mut set, &world, &t, at(0));
    let mut visible = |d: V3| lit_fraction(&world, &t, d);
    for f in 1..=30 {
        let w = moved.step(at(f), 1.0, Mode::Drawn, &mut visible, &|_, _, _| [0.0; 3]);
        assert!(w.sun_map.is_some() && w.bounce.is_some(), "a moving sun keeps the passes running");
    }
    settle(&mut moved, &world, &t, at(30));
    settle(&mut set, &world, &t, at(30));
    let top = set.indirect.iter().flatten().fold(0.0f32, |m, &x| m.max(x));
    assert!(top > 0.0);
    for (a, b) in moved.indirect.iter().zip(&set.indirect) {
        for c in 0..3 {
            assert!((a[c] - b[c]).abs() <= 1e-4 * top, "{a:?} against {b:?}");
        }
    }
    for p in 0..4 {
        assert!((on_wall(&moved, p, true) - on_wall(&set, p, true)).abs() <= 1e-4 * top, "page {p}");
    }
}

/// A transport of `surfels` (each with the links given, by surfel) and
/// texel receivers on page 0 (each with its links), with no sky.
fn invented(surfels: Vec<Surfel>, surfel_links: Vec<Vec<u32>>, receivers: Vec<(Receiver, Vec<u32>)>) -> Transport {
    let rows = |rows: Vec<Vec<u32>>| {
        let mut l = Links { offsets: vec![0], packed: Vec::new() };
        for r in rows {
            l.packed.extend(r);
            l.offsets.push(l.packed.len() as u32);
        }
        l
    };
    let (receivers, receiver_links): (Vec<Receiver>, Vec<Vec<u32>>) = receivers.into_iter().unzip();
    Transport {
        surfels,
        surfel_links: rows(surfel_links),
        receivers,
        receiver_links: rows(receiver_links),
        probes: Vec::new(),
        probe_links: Links::default(),
        probe_dirs: Vec::new(),
        skies: 0,
        sky_dirs: Vec::new(),
        footprints: Vec::new(),
        back_rays: 0,
        back_by_origin: [0; 3],
        lost_rays: 0,
        cell: 0.5,
    }
}

fn surfel(position: V3, normal: V3) -> Surfel {
    Surfel { position, normal, area: 0.25, albedo: [0.5; 3], emission: [0.0; 3], glow: None, cluster: 0, cell: Cell::of(0, normal, position, 0.5) }
}

fn texel(x: u16, position: V3, shading: V3, geometric: V3) -> Receiver {
    Receiver { position, normal: shading, geometric, cluster: 0, chart: 0, at: At::Texel { page: 0, x, y: 0 } }
}

/// The live bounce alone of each texel of page 0's first row, `texels`
/// long, settled with the sun towards `to_sun` lighting every surfel that
/// faces it.
fn alone(t: &Transport, to_sun: V3, texels: u32) -> Vec<f32> {
    let rho = vec![[0.5; 3]; t.surfels.len()];
    let lb = live::make(
        t,
        &live::Inputs {
            state_hash: content_hash::Sha256([1; 32]),
            to_sun,
            k: [1.0; 3],
            rho: &rho,
            lit: &|_| true,
            grid: &|_| Some([texels, 1]),
            fine: None,
            dynamic: None,
        },
    )
    .unwrap();
    let mut s = Solver::new(&lb);
    let mut visible = |_: V3| vec![1.0f32; t.surfels.len()];
    for _ in 0..(REFERENCE_PASSES / REFERENCE_PER_FRAME + SETTLE_FRAMES + 1) {
        s.step(to_sun, 1.0, Mode::Alone, &mut visible, &|_, _, _| [0.0; 3]);
    }
    (0..texels).map(|x| s.texel(0, x, 0, [0.0; 3], Mode::Alone)[0]).collect()
}

/// Coagulation's ground under `gi.bounce.view 1`: black while the cliff
/// above it is bright. A surfel gathers from its cell's mean, lifted a
/// millimetre along its face normal; on a bump or a convex crease that
/// mean is under the surface, every ray meets a back face and the surfel
/// gathers nothing (03a's transport: 8% of upward surfels gather from
/// under an eighth of their rays). The texel's own receiver, traced from
/// the surface about its shading normal, sees the lit wall: the texel
/// draws its receiver's gather, a quarter of the wall's radiance, not the
/// empty surfel under it.
#[test]
fn a_texel_draws_its_receivers_gather_not_the_surfel_under_it() {
    let up = [0.0, 0.0, 1.0];
    let ground = surfel([0.0, 0.0, -0.01], up);
    let wall = surfel([1.0, 0.0, 0.5], [-1.0, 0.0, 0.0]);
    let t = invented(
        vec![ground, wall],
        vec![Vec::new(), Vec::new()],
        vec![(texel(0, [0.0, 0.0, 0.0], up, up), vec![transport::pack(1, 64, 0)])],
    );
    let to_sun = unit([-1.0, 0.0, 1.0]).unwrap();
    let e = alone(&t, to_sun, 1)[0];
    // The wall's radiance: rho times the sun's k times its cosine.
    let r = 0.5 * -to_sun[0];
    assert!((e - 0.25 * r).abs() < 1e-3 * r, "the ground texel draws {e}; its receiver's gather is {}", 0.25 * r);
}

/// Coagulation's faceted cliffs: two facets of one cliff 2 units apart,
/// one's face tilted up to the open sky (its surfel gathers nothing), the
/// other's down to the lit ground (its surfel gathers half the ground).
/// Their texels, side by side on one chart with the cliff's smooth shading
/// normal, gather about that normal: their receivers see the ground alike
/// (60 and 68 of 256 rays), their gathers join, and both draw the same
/// bounce, as the bundle's smooth `ambient` does. Read from the facets'
/// surfels they would differ by the whole bounce.
#[test]
fn texels_of_two_facets_with_one_shading_normal_draw_the_same_bounce() {
    let (n_up, n_down) = (unit([1.0, 0.0, 0.5]).unwrap(), unit([1.0, 0.0, -0.5]).unwrap());
    let shading = [1.0, 0.0, 0.0];
    let facet_up = surfel([0.0, 0.0, 3.0], n_up);
    let facet_down = surfel([0.0, 0.0, 1.0], n_down);
    let ground = surfel([2.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let t = invented(
        vec![facet_up, facet_down, ground],
        vec![Vec::new(), vec![transport::pack(2, 128, 0)], Vec::new()],
        vec![
            (texel(0, [0.0, 0.0, 3.0], shading, n_up), vec![transport::pack(2, 60, 0)]),
            (texel(1, [0.0, 0.0, 1.0], shading, n_down), vec![transport::pack(2, 68, 0)]),
        ],
    );
    let e = alone(&t, [0.0, 0.0, 1.0], 2);
    assert!(e[0] > 0.0 && (e[0] - e[1]).abs() < 1e-3 * e[0], "a step between the facets: {e:?}");
    // The ground's radiance, rho times k, over 64 of 256 rays.
    assert!((e[0] - 0.25 * 0.5).abs() < 2e-3, "the joined gather: {e:?}");
}

/// The same two facets: each gather carries its receiver's smooth shading
/// normal, not the facet's own, so the arm lights the live sun's facing on
/// one smooth cliff and no facet takes the sun as a unit
/// (live-sun-facing.md, "The facing").
#[test]
fn each_gather_carries_its_receivers_shading_normal_not_the_facets() {
    let (n_up, n_down) = (unit([1.0, 0.0, 0.5]).unwrap(), unit([1.0, 0.0, -0.5]).unwrap());
    let shading = [1.0, 0.0, 0.0];
    let t = invented(
        vec![surfel([2.0, 0.0, 0.0], [0.0, 0.0, 1.0])],
        vec![Vec::new()],
        vec![
            (texel(0, [0.0, 0.0, 3.0], shading, n_up), vec![transport::pack(0, 60, 0)]),
            (texel(1, [0.0, 0.0, 1.0], shading, n_down), vec![transport::pack(0, 68, 0)]),
        ],
    );
    let rho = vec![[0.5; 3]; t.surfels.len()];
    let lb = live::make(
        &t,
        &live::Inputs {
            state_hash: content_hash::Sha256([1; 32]),
            to_sun: [0.0, 0.0, 1.0],
            k: [1.0; 3],
            rho: &rho,
            lit: &|_| true,
            grid: &|_| Some([2, 1]),
            fine: None,
            dynamic: None,
        },
    )
    .unwrap();
    assert_eq!(lb.texel_normal.len(), lb.gather_count());
    for (g, &w) in lb.texel_normal.iter().enumerate() {
        let n = level_packs::live_bounce::normal_of(w).expect("a normal a gather");
        assert!(dot(n, shading) > 0.999, "gather {g} carries {n:?}, not the shading normal");
    }
}

/// The shaft's sky: every sender the same blue, page units.
const BLUE: V3 = [0.1, 0.15, 0.3];

/// The shaft lit for Bright Dynamic: its sky, one lamp of definition 0
/// halfway up and every receiver's fitted light `target`.
fn bright_file(world: &World, t: &Transport, sources: &crate::Sources, to_sun: V3, target: V3) -> LiveBounce {
    let rho = solve::reflectance(t, 1.0);
    let sky = vec![BLUE; t.skies as usize * transport::SKY_BINS];
    let fill = vec![[0.0; 3]; t.receivers.len()];
    let target = vec![target; t.receivers.len()];
    live::make(
        t,
        &live::Inputs {
            state_hash: content_hash::Sha256([1; 32]),
            to_sun,
            k: [1.0; 3],
            rho: &rho,
            lit: &|_| true,
            grid: &|_| Some(GRID),
            fine: None,
            dynamic: Some(live::Dynamic { world, sources, sky: &sky, glows: &[], lamps: &[[2.0; 3]], fill: &fill, target: &target }),
        },
    )
    .unwrap()
}

fn lit_sources() -> crate::Sources {
    crate::Sources {
        lights: vec![crate::PointLight { position: [1.0, 1.0, 3.0], radius: 8.0, definition: 0, cone: None }],
        definitions: 1,
        ..sky(1)
    }
}

/// The sky is folded from the links the transport traced: a wall's texel
/// near the open top sees more sky than one at the foot, bent up; the
/// flat sky is the senders' blue; the lamp halfway up taps the walls and
/// reaches the surfels through its footprints.
#[test]
fn the_file_folds_sky_visibility_and_taps_the_lamp() {
    let sources = lit_sources();
    let (world, t) = shaft_of(&sources);
    let lb = bright_file(&world, &t, &sources, [0.0, 0.0, 1.0], [0.2; 3]);
    let page = &lb.pages[0];
    let open = |y: u32| level_packs::live_bounce::openness(lb.texel_sky[page.gather_at(1, y).unwrap() as usize]);
    assert!(open(GRID[1] - 1) > 2.0 * open(0), "top {} foot {}", open(GRID[1] - 1), open(0));
    let top = level_packs::live_bounce::bent(lb.texel_sky[page.gather_at(1, GRID[1] - 1).unwrap() as usize]);
    assert!(top[2] > 0.5, "the top texel's sky is above it: {top:?}");
    // The flat sky is the senders' blue, its hue refitted towards the
    // retail page's (`fit_hue`) at the same luminance.
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let sky = lb.clusters[0].sky;
    assert!((luma(sky) - luma(BLUE)).abs() < 0.1 * luma(BLUE), "the flat sky: {sky:?}");
    assert!(lb.surfels.iter().any(|s| level_packs::live_bounce::openness(s.sky) > 0.0));
    let mid = page.gather_at(1, 5).unwrap();
    assert!(!lb.taps(mid).is_empty(), "the lamp taps a wall beside it");
    assert!(lb.taps(mid).len() <= level_packs::live_bounce::MAX_TAPS);
    assert!(!lb.lamp_words.is_empty(), "the lamp's footprint reaches the surfels");
    assert_eq!(lb.lamps, vec![[2.0; 3]]);
    assert_eq!(LiveBounce::from_bytes(&lb.to_bytes()).unwrap(), lb);
}

/// The owner's check for Bright Dynamic: the wall the sun cannot reach is
/// lit by the sky, not black, and reads blue where the sky does; `gi.sky 0`
/// takes that away. The key matches the fitted light: raising every
/// texel's target by a quarter raises the key by a quarter.
#[test]
fn shade_is_sky_coloured_not_black_and_the_key_follows_the_fit() {
    let sources = sky(1);
    let (world, t) = shaft_of(&sources);
    let east = unit([1.0, 0.0, 2.0]).unwrap();
    let lb = bright_file(&world, &t, &sources, east, [0.2; 3]);
    let mut s = Solver::new(&lb);
    // Auto exposure would brighten the dark shaft back: off, to compare.
    s.knobs.auto = false;
    let mut visible = |d: V3| lit_fraction(&world, &t, d);
    for _ in 0..(REFERENCE_PASSES / REFERENCE_PER_FRAME + 64) {
        s.step(east, 1.0, Mode::Live, &mut visible, &|_, _, _| [0.0; 3]);
    }
    assert!(s.schedule.settled());
    // Page 1 is the +x wall, facing -x: the sun from the east never lights it.
    let shade = s.texel(1, 1, GRID[1] - 2, [0.0; 3], Mode::Live);
    let floor = lb.tint.map(|x| x * s.knobs.floor);
    assert!(shade[2] > floor[2] && shade[2] > shade[0], "the shaded wall: {shade:?}, the floor {floor:?}");
    s.knobs.sky = 0.0;
    for _ in 0..64 {
        s.step(east, 1.0, Mode::Live, &mut visible, &|_, _, _| [0.0; 3]);
    }
    let dark = s.texel(1, 1, GRID[1] - 2, [0.0; 3], Mode::Live);
    assert!(dark[2] < shade[2], "gi.sky 0: {dark:?} against {shade:?}");
    let raised = bright_file(&world, &t, &sources, east, [0.25; 3]);
    let (lo, hi) = level_packs::live_bounce::KEY_RANGE;
    let want = (lb.clusters[0].key * 1.25).clamp(lo, hi);
    assert!((raised.clusters[0].key - want).abs() < 1e-3 * want, "{} against {want}", raised.clusters[0].key);
    assert!(lb.meter_ref.is_finite() && lb.meter_ref > level_packs::live_bounce::METER_FLOOR.ln());
}

/// Two facets of a shallow crease share their edge's normals; a wall at 90
/// degrees to the floor keeps its own.
#[test]
fn a_shallow_crease_smooths_and_a_wall_keeps_its_edge() {
    use crate::Tri;
    let tri = |p: [V3; 3]| Tri { p, uv: [[0.0; 2]; 3], material: 0, cluster: 0 };
    // Floor facet, a facet tilted up 20 degrees past x = 1, and a wall at x = 0.
    let rise = 20f32.to_radians().tan();
    let tris = [
        tri([[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]]),
        tri([[1., 0., 0.], [2., 0., rise], [1., 1., 0.]]),
        tri([[0., 0., 0.], [0., 1., 0.], [0., 0., 1.]]),
    ];
    let n = transport::smooth_normals(&tris);
    // Corner 1 of the floor is corner 0 of the tilted facet: one normal.
    for c in 0..3 {
        assert!((n[0][1][c] - n[1][0][c]).abs() < 1e-5);
    }
    assert!(n[0][1][2] < 1.0 && n[0][1][0] < 0.0, "the shared corner leans towards the tilt");
    // The wall's corner at the origin is the wall's face normal alone.
    let wall = tris[2].normal().unwrap();
    for c in 0..3 {
        assert!((n[2][0][c] - wall[c]).abs() < 1e-5);
    }
}
