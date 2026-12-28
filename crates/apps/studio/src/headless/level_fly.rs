//! How long a frame of the window takes while the camera flies through a
//! level that ick draws itself, with the disc
//! (docs/apps/studio/level-view.md, "How long a frame takes").

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, ensure};

use super::{Headless, ONE_CONTEXT};
use crate::app::{Action, App};

const FRAME: Duration = Duration::from_micros(16_667);
/// Ten seconds of them.
const FRAMES: u32 = 600;
/// A campaign level has all of it to read and upload first.
const READS_FOR: Duration = Duration::from_secs(180);

/// The median, the 95th of a hundred and the worst, in milliseconds.
fn spread(mut times: Vec<f64>) -> [f64; 3] {
    times.sort_by(f64::total_cmp);
    let at = |share: f64| times.get(((times.len() as f64 * share) as usize).min(times.len().saturating_sub(1))).copied().unwrap_or_default();
    [at(0.5), at(0.95), at(1.0)]
}

/// One frame of the window at the screen's rate, and how long it was held.
fn frame(h: &mut Headless, app: &mut App) -> Result<f64> {
    let began = Instant::now();
    h.device.poll(wgpu::PollType::Poll)?;
    h.frame(app, FRAME.as_secs_f32())?;
    let held = began.elapsed();
    std::thread::sleep(FRAME.saturating_sub(held));
    Ok(held.as_secs_f64() * 1000.0)
}

fn fly(disc: &std::path::Path, map: &str) -> Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let temp = crate::app::shell_tests::Temp::new(&format!("level-fly-{map}"));
    let mut h = Headless::new([1440.0, 900.0], 2.0)?;
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    app.no_window = true;
    app.pairing.game_never = true;
    app.pairing.level_view.enabled = true;
    app.dispatch(Action::OpenSource(disc.to_owned()));
    app.dispatch(Action::SelectMap(map.into()));
    let world = app.session.world_rev();
    let began = Instant::now();
    let mut opening = Vec::new();
    while !app.pairing.level_view.rests(world) {
        opening.push(frame(&mut h, &mut app)?);
        let why = app.pairing.level_view.failure();
        ensure!(why.is_none(), "{map} is not drawn: {why:?}");
        ensure!(began.elapsed() < READS_FOR, "{map} is still read: {}", app.pairing.level_view.json(world));
    }
    let read = began.elapsed().as_secs_f64();
    ensure!(app.pairing.level_view.is_here() && app.pairing.level_view.has_world(), "ick draws the World");

    // Out and back along where the level opens, looking about.
    let from = *app.session.camera();
    let ahead = from.forward();
    let (mut held, mut level) = (Vec::new(), Vec::new());
    for n in 0..FRAMES {
        let t = n as f32 / FRAMES as f32 * std::f32::consts::TAU;
        let mut camera = from;
        crate::camera::look(&mut camera, 1.2 * (2.0 * t).sin(), 0.2 * t.sin());
        let along = 6.0 * (1.0 - t.cos());
        camera.target = std::array::from_fn(|i| camera.target[i] + ahead[i] * along);
        *app.session.camera_mut() = camera;
        held.push(frame(&mut h, &mut app)?);
        level.extend(app.pairing.level_view.drawn_ms());
        let shown = app.pairing.level_view.picture().and_then(|p| p.frame()).and_then(|f| f.camera);
        let shown = shown.ok_or_else(|| anyhow!("frame {n} shows no camera"))?;
        let off = (0..3).map(|i| (shown.position[i] - camera.eye()[i]).abs()).fold(0.0, f32::max);
        ensure!(off < 0.01, "frame {n} is drawn {off} units from where it is seen");
    }
    for (what, times) in [("opening", opening), ("flying", held), ("the level alone", level)] {
        let count = times.len();
        let [median, most, worst] = spread(times);
        println!("{map}: {what}: median {median:.1} ms, 95th {most:.1} ms, worst {worst:.1} ms over {count} frames");
    }
    println!("{map}: read in {read:.1} s");
    Ok(())
}

/// Run it with `--release` for numbers that say something.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn flying_through_a_level() -> Result<()> {
    let disc = super::cine_shots::disc().ok_or_else(|| anyhow!("missing disc/halo2.iso or H2_DISC"))?;
    for map in ["coagulation", "03a_oldmombasa"] {
        fly(&disc, map)?;
    }
    Ok(())
}
