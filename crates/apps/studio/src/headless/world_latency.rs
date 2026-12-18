//! Opt-in end-to-end benchmark of the local World, including the IOSurface
//! handoff. See docs/apps/studio/game-view.md, Live camera and latency.
use super::*;
use crate::{Action, App};
use serde_json::json;
use std::io::Write;
use std::time::{Duration, Instant};

fn draw(h: &mut Headless, app: &mut App) -> Instant {
    h.device.poll(wgpu::PollType::Poll).unwrap();
    h.frame(app, 1. / 120.).unwrap();
    let submitted = Instant::now();
    if let Some(picture) = app.pairing.picture.as_mut() {
        picture.after_submit(&h.queue);
    }
    submitted
}

fn status(h: &mut Headless, app: &mut App) -> serde_json::Value {
    h.api.call(app, "game.status", json!({})).unwrap()
}

#[test]
fn world_camera_latency() {
    let Some(dir) = std::env::var_os("H2_BENCH_WORLD").map(std::path::PathBuf::from) else {
        return;
    };
    let disc = std::path::PathBuf::from(std::env::var_os("H2_DISC").unwrap());
    assert!(disc.is_file());
    let map = std::env::var("H2_BENCH_WORLD_MAP").unwrap_or_else(|_| "lockout".into());
    let variant = std::env::var("H2_BENCH_WORLD_VARIANT").unwrap_or_else(|_| "capped".into());
    let unpadded = match variant.as_str() {
        "fixes" => true,
        "capped" => false,
        _ => panic!("H2_BENCH_WORLD_VARIANT must be fixes or capped"),
    };
    std::fs::create_dir_all(&dir).unwrap();
    let mut log = std::fs::File::create(dir.join("timings.txt")).unwrap();
    writeln!(log, "map {map}, variant {variant}").unwrap();
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("world-latency");
    let mut h = Headless::new([1280., 800.], 1.).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let games = std::process::Command::new("pgrep")
        .args(["-lf", "h2 (play|run|serve)"])
        .output()
        .unwrap();
    assert_eq!(
        games.status.code(),
        Some(1),
        "another game is running: {}",
        String::from_utf8_lossy(&games.stdout)
    );
    app.pairing.live_world = true;
    app.pairing.pane.unpadded = unpadded;
    app.dispatch(Action::OpenSource(disc));
    app.dispatch(Action::SelectMap(map.clone()));
    let start = Instant::now();
    let mut stable = 0;
    for i in 0.. {
        let frame = Instant::now();
        draw(&mut h, &mut app);
        if i % 240 == 0 {
            let state = status(&mut h, &mut app);
            std::fs::write(
                dir.join("startup.json"),
                serde_json::to_vec_pretty(&state).unwrap(),
            )
            .unwrap();
            assert!(
                start.elapsed() < Duration::from_secs(120)
                    && state["exited"].is_null()
                    && state["recovery"]["state"] != "failed",
                "{state}"
            );
        }
        let ready = app
            .pairing
            .picture
            .as_ref()
            .and_then(|p| p.frame())
            .is_some_and(|f| f.camera.is_some() && f.surface.is_some())
            && app.pairing.live_camera.json()["connection"] == "own"
            && app.frame.world.drawn.is_some();
        stable = if ready { stable + 1 } else { 0 };
        if stable == 180 {
            break;
        }
        std::thread::sleep(Duration::from_secs_f64(1. / 120.).saturating_sub(frame.elapsed()));
    }
    let initial = status(&mut h, &mut app);
    assert_eq!(initial["session"]["origin"], "launched", "{initial}");
    assert_eq!(initial["session"]["map"], map, "{initial}");
    assert_eq!(app.pairing.pane.rect.is_some(), !unpadded);
    writeln!(log, "host {}", initial["h2"]["path"]).unwrap();
    let baseline = &initial["live"]["camera"];
    let mut events = std::collections::BTreeMap::new();
    let mut moves = Vec::new();
    let mut samples = Vec::new();
    let mut last_number = 0;
    let mut rtts = Vec::new();
    let mut inputs = Vec::new();
    let mut previous_sent = baseline["sent"].as_u64().unwrap();
    let origin = *app.session.camera();
    let started = Instant::now();
    let mut captured = false;
    let mut clipped = 0;
    let mut sizes = std::collections::BTreeMap::new();
    let mut previous_size = None;
    let mut resizes = 0;
    let mut lag = Vec::new();
    const N: usize = 360;
    for i in 0..N {
        let now = Instant::now();
        let mut cam = origin;
        // A 200 point/s mouse sweep at peak speed, one radian peak to peak.
        let angle = 0.5 * (2.4 * started.elapsed().as_secs_f32()).sin();
        crate::camera::look(&mut cam, angle, 0.);
        let moved = Instant::now();
        let params = json!({
            "yaw": cam.yaw.to_degrees(), "pitch": cam.pitch.to_degrees(),
            "target": cam.target, "distance": cam.distance
        });
        h.api.call(&mut app, "view.camera", params).unwrap();
        let requested = app.session.camera().forward();
        let submitted = draw(&mut h, &mut app);
        let live = app.pairing.live_camera.json();
        if live["sent"].as_u64().unwrap() != previous_sent {
            previous_sent = live["sent"].as_u64().unwrap();
            if let Some(rtt) = live["rtt_ms"].as_f64() {
                rtts.push(rtt)
            }
        }
        let picture = app.pairing.picture.as_ref().unwrap();
        let (sent, taken, received) = picture.camera_times();
        for (frame, copy, published) in received {
            events.insert(frame, (copy, published));
        }
        let f = picture.frame().unwrap();
        let c = f.camera.unwrap();
        let size = [f.width, f.height];
        *sizes.entry(size).or_insert(0usize) += 1;
        if previous_size.replace(size).is_some_and(|prev| prev != size) {
            resizes += 1;
            writeln!(
                log,
                "resize draw {i}, size {size:?}, vertical FOV {:.2}",
                c.fov.to_degrees()
            )
            .unwrap();
        }
        let dot = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let difference = dot(requested, c.forward).clamp(-1., 1.).acos();
        lag.push(difference.to_degrees() as f64);
        if let Some(sent) = sent.filter(|s| *s >= moved) {
            moves.push((requested, moved, sent));
        }
        if f.number != last_number {
            last_number = f.number;
            if i > 5
                && let Some(ms) = picture.stats(submitted).input_to_photon_ms
            {
                inputs.push(ms)
            }
            if let Some(&(_, m, s)) = moves
                .iter()
                .rev()
                .find(|(p, _, _)| p.iter().zip(c.forward).all(|(a, b)| (a - b).abs() < 2e-6))
                && samples.last().is_none_or(|&(_, prev, _, _, _)| prev != m)
            {
                samples.push((f.number, m, s, taken.unwrap(), submitted));
            }
        }
        let shown = app.frame.world.drawn.unwrap();
        let aspect = f.width as f32 / f.height as f32;
        use crate::play::predict::{View, warp};
        let pane = shown.pane.map(|n| n as f32);
        let crop = app
            .pairing
            .pane
            .rect
            .unwrap_or_else(|| crate::play::pane_size::cover(pane, size));
        let drawn = View::of_picture(&c).unwrap();
        let current = View::new(cam.eye(), requested, cam.basis()[2], c.fov).unwrap();
        if let Some(grid) = warp(&drawn, &current, aspect, crop)
            && grid
                .iter()
                .any(|uv| uv.is_none_or(|p| p.into_iter().any(|x| !(0.0..=1.0).contains(&x))))
        {
            clipped += 1;
        }
        // Compare the same part of a leftward sweep across runs. Keep a
        // fallback in case slow draws step across the whole interval.
        let left = angle.to_degrees();
        if !captured
            && i > N / 3
            && difference > 0.015
            && ((-10.9..=-9.6).contains(&left) || i > N * 3 / 4 && angle.abs() < 0.20)
        {
            let rgba = h.read(&h.target).unwrap();
            write_png(&dir.join("moving.png"), &rgba, 1280, 800).unwrap();
            captured = true;
            writeln!(
                log,
                "capture lag {:.2} deg, yaw delta {:.2} deg",
                difference.to_degrees(),
                angle.to_degrees()
            )
            .unwrap();
        }
        std::thread::sleep(Duration::from_secs_f64(1. / 120.).saturating_sub(now.elapsed()));
    }
    let elapsed = started.elapsed();
    let end = status(&mut h, &mut app);
    let perf = h
        .api
        .call(&mut app, "studio.perf", json!({"top":32}))
        .unwrap();
    let shown = app.frame.world.drawn.unwrap();
    h.studio.play.play.stop_world(&mut app);
    std::fs::write(
        dir.join("perf.json"),
        serde_json::to_vec_pretty(&perf).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("status.json"),
        serde_json::to_vec_pretty(&end).unwrap(),
    )
    .unwrap();
    let live = &end["live"]["camera"];
    writeln!(log, "{shown:?} camera={origin:?}").unwrap();
    let pixels: usize = sizes
        .iter()
        .map(|([w, h], count)| (w * h) as usize * count)
        .sum();
    writeln!(
        log,
        "resizes {resizes}, mean pixels {}, draws by size {sizes:?}",
        pixels / N
    )
    .unwrap();
    let predicted =
        live["predicted_draws"].as_u64().unwrap() - baseline["predicted_draws"].as_u64().unwrap();
    writeln!(log, "draws {N} in {elapsed:?}, {} moves, {predicted} predicted, {clipped} clipped, {} matches, {} events",
        moves.len(), samples.len(), events.len()).unwrap();
    writeln!(log, "{}\n{}", live, end["picture"]).unwrap();
    let ms = |a: Instant, b: Instant| {
        (b.duration_since(a).as_secs_f64() - a.duration_since(b).as_secs_f64()) * 1000.
    };
    let mut stages: [Vec<f64>; 7] = Default::default();
    for (number, m, s, t, d) in samples {
        if let Some(&(copy, published)) = events.get(&number) {
            for (bucket, x) in stages.iter_mut().zip([
                ms(m, s),
                ms(s, copy),
                ms(copy, published),
                ms(published, t),
                ms(t, d),
                ms(m, d),
                ms(s, published),
            ]) {
                bucket.push(x);
            }
        }
    }
    for (label, mut values) in [
        "send",
        "game",
        "publish",
        "take",
        "draw",
        "total",
        "game_and_publish",
    ]
    .into_iter()
    .zip(stages)
    .chain([("rtt", rtts), ("input_to_frame", inputs), ("degrees", lag)])
    {
        values.sort_by(f64::total_cmp);
        let n = values.len();
        assert!(n > 0, "no {label} samples");
        writeln!(
            log,
            "{label} n={n} p50={:.3} p95={:.3} max={:.3}",
            values[n / 2],
            values[n * 95 / 100],
            values[n - 1]
        )
        .unwrap();
    }
}
