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
    let t = bake(&world, &sky(1), receivers);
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
fn the_file_drops_sky_links_and_taps_each_texel_on_its_own_wall() {
    let (_, t) = shaft();
    let lb = bounce_file(&t, [0.0, 0.0, 1.0]);
    assert_eq!(lb.surfels.len(), t.surfels.len());
    let to_surfels = t.surfel_links.packed.iter().filter(|&&l| sender(l) < t.surfels.len()).count();
    assert!(to_surfels < t.surfel_links.packed.len(), "the open top sends sky links");
    assert_eq!(lb.links.len(), to_surfels, "only links to surfels are kept");
    assert_eq!(lb.pages.iter().map(|p| p.page).collect::<Vec<_>>(), vec![0, 1, 2, 3]);
    for p in &lb.pages {
        assert_eq!(p.crop, [0, 0, GRID[0], GRID[1]]);
        for taps in &p.taps {
            let sum: f32 = taps.iter().map(|&w| tap_weight(w)).sum();
            assert!((sum - 1.0).abs() <= 4.0 / 4095.0, "page {}: {sum}", p.page);
            for &w in taps.iter().filter(|&&w| tap_weight(w) > 0.0) {
                assert!(dot(lb.surfels[surfel_of(w)].normal, WALLS[p.page as usize]) > 0.5, "page {} taps another wall", p.page);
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

/// Coagulation's faceted cliffs: two triangles of one wall meet at a crease
/// of 12°, one's face normal leaning to +x (the +x facing cell), the
/// other's to +y. Each surfel of the +x facing is given a bounce of 1 and
/// each of the +y facing 0, as two facings that see different light do.
/// The two texels either side of the shared edge, with the edge's one
/// smooth shading normal, read nearly the same bounce: neither triangle's
/// face normal picks its taps.
#[test]
fn texels_either_side_of_a_triangle_edge_read_the_same_bounce() {
    const SIZE: f32 = 0.5;
    let (n_a, n_b) = (unit([1.0, 0.8, 0.0]).unwrap(), unit([0.8, 1.0, 0.0]).unwrap());
    let (t_a, t_b) = (unit([-0.8, 1.0, 0.0]).unwrap(), unit([-1.0, 0.8, 0.0]).unwrap());
    let on = |s: f32, z: f32| -> (V3, V3) {
        if s >= 0.0 { ([s * t_a[0], s * t_a[1], z], n_a) } else { ([s * t_b[0], s * t_b[1], z], n_b) }
    };
    let mut cells: std::collections::BTreeMap<Cell, (V3, V3, f32)> = std::collections::BTreeMap::new();
    for i in 0..80 {
        for j in 0..40 {
            let (p, n) = on(-2.0 + 0.05 * (i as f32 + 0.5), 0.05 * (j as f32 + 0.5));
            let a = cells.entry(Cell::of(0, n, p, SIZE)).or_insert(([0.0; 3], [0.0; 3], 0.0));
            for c in 0..3 {
                a.0[c] += p[c];
                a.1[c] += n[c];
            }
            a.2 += 1.0;
        }
    }
    let surfels: Vec<Surfel> = cells
        .into_iter()
        .map(|(cell, (p, n, count))| Surfel {
            position: p.map(|x| x / count),
            normal: unit(n).unwrap(),
            area: count,
            albedo: [0.5; 3],
            emission: [0.0; 3],
            glow: None,
            cluster: 0,
            cell,
        })
        .collect();
    let bounce: Vec<f32> = surfels.iter().map(|s| if s.cell.facing == 0 { 1.0 } else { 0.0 }).collect();
    assert!(bounce.contains(&1.0) && bounce.contains(&0.0), "both facings hold surfels");
    let shading = unit([n_a[0] + n_b[0], n_a[1] + n_b[1], 0.0]).unwrap();
    let receivers = [(0u16, 0.005f32), (1, -0.005)]
        .map(|(x, s)| {
            let (p, geometric) = on(s, 1.1);
            Receiver { position: p, normal: shading, geometric, cluster: 0, chart: 0, at: At::Texel { page: 0, x, y: 0 } }
        })
        .to_vec();
    let n = surfels.len();
    let t = Transport {
        surfels,
        surfel_links: Links { offsets: vec![0; n + 1], packed: Vec::new() },
        receivers,
        receiver_links: Links::default(),
        probes: Vec::new(),
        probe_links: Links::default(),
        probe_dirs: Vec::new(),
        skies: 0,
        sky_dirs: Vec::new(),
        footprints: Vec::new(),
        back_rays: 0,
        back_by_origin: [0; 3],
        lost_rays: 0,
        cell: SIZE,
    };
    let rho = vec![[0.5; 3]; n];
    let lb = live::make(
        &t,
        &live::Inputs {
            state_hash: content_hash::Sha256([1; 32]),
            to_sun: [0.0, 0.0, 1.0],
            k: [1.0; 3],
            rho: &rho,
            lit: &|_| true,
            grid: &|_| Some([2, 1]),
        },
    )
    .unwrap();
    let read = |x: u32| -> f32 {
        let taps = lb.pages[0].taps_at(x, 0).expect("the texel has taps");
        let sum: f32 = taps.iter().map(|&w| tap_weight(w)).sum();
        assert!((sum - 1.0).abs() <= 4.0 / 4095.0, "texel {x}: weights sum to {sum}");
        taps.iter().map(|&w| tap_weight(w) * bounce[surfel_of(w)]).sum()
    };
    let (a, b) = (read(0), read(1));
    assert!((a - b).abs() < 0.05, "a step at the triangle edge: {a} on the +x leaning side, {b} on the +y");
}
