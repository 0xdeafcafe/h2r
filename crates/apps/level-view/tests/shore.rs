//! A picture of Zanzibar's beach with Halo 3's water as it was made and with
//! its shore measured from the ground, by the process Studio draws with
//! (docs/engine/native-render/water.md, "The shore"). It reads the Halo 2
//! disc `H2_DISC` names, and writes four PNGs in the folder
//! `H2_SHORE_PICTURES` names.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use agent_proto::{Client, Endpoint};
use level_view::wire::{OpenParams, Opened, Shore, State, Status, method};
use scenario_edit::native_view::sketch::Readers;
use scenario_edit::water::Body;
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(300);
/// World units a side of the squares the shore is sorted into.
const SQUARE: f32 = 6.0;

struct Process(Child, PathBuf);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + LIMIT;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "no {what} in {LIMIT:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The square with the most gentle shore in it: its middle, and the way down
/// into the water.
fn beach(ground: &[[[f32; 3]; 3]], z: f32, over: [[f32; 2]; 2]) -> Option<([f32; 2], [f32; 2])> {
    let mut squares: BTreeMap<[i32; 2], (f32, [f32; 2], [f32; 2])> = BTreeMap::new();
    for t in ground {
        let [u, v] = [1, 2].map(|k| [0, 1, 2].map(|i| t[k][i] - t[0][i]));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let long = n.iter().map(|v| v * v).sum::<f32>().sqrt();
        // Up to about 25 degrees, and not flat.
        if long < 1e-6 || !(0.9..0.9995).contains(&(n[2].abs() / long)) {
            continue;
        }
        let cut: Vec<[f32; 2]> = (0..3)
            .filter_map(|i| {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                ((a[2] > z) != (b[2] > z)).then(|| {
                    let s = (z - a[2]) / (b[2] - a[2]);
                    [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s]
                })
            })
            .collect();
        let [a, b] = cut[..] else { continue };
        let middle = [0, 1].map(|k| (a[k] + b[k]) * 0.5);
        if (0..2).any(|k| middle[k] < over[0][k] || middle[k] > over[1][k]) {
            continue;
        }
        let length = (a[0] - b[0]).hypot(a[1] - b[1]);
        let down = [n[0] * n[2].signum() / long, n[1] * n[2].signum() / long];
        let square = squares.entry(middle.map(|v| (v / SQUARE).floor() as i32)).or_default();
        square.0 += length;
        for k in 0..2 {
            square.1[k] += middle[k] * length;
            square.2[k] += down[k] * length;
        }
    }
    let (length, at, down) = squares.into_values().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let steep = down[0].hypot(down[1]).max(1e-6);
    Some((at.map(|v| v / length), down.map(|v| v / steep)))
}

/// The box round a water, seen from above.
fn across(b: &Body) -> [[f32; 2]; 2] {
    let mut out = [[f32::MAX; 2], [f32::MIN; 2]];
    for p in b.tris.iter().flat_map(|t| t.p) {
        for k in 0..2 {
            out[0][k] = out[0][k].min(p[k]);
            out[1][k] = out[1][k].max(p[k]);
        }
    }
    out
}

fn area(b: &Body) -> f32 {
    let [lo, hi] = across(b);
    (hi[0] - lo[0]) * (hi[1] - lo[1])
}

#[test]
#[ignore = "reads the Halo 2 disc and draws Zanzibar on a GPU"]
fn zanzibar_s_beach_as_it_was_made_and_with_its_shore() {
    let disc = std::env::var_os("H2_DISC").map(PathBuf::from).expect("H2_DISC names a Halo 2 disc image");
    let out = std::env::var_os("H2_SHORE_PICTURES").map(PathBuf::from).expect("H2_SHORE_PICTURES names a folder");
    std::fs::create_dir_all(&out).unwrap();
    let mut session = scenario_edit::Session::new();
    session.build_scenes = false;
    session.open_disc(&disc).unwrap();
    let source = session.disc_maps().iter().find(|(n, _)| n == "zanzibar").expect("the disc has Zanzibar").1.clone();
    let (shapes, errors) = Readers::open(&source, 1, || {}).unwrap().shapes();
    assert!(errors.is_empty(), "{errors:?}");
    session.open(source.clone()).unwrap();
    let bodies = &session.water().unwrap().expect("its water").bodies;
    let ground: Vec<[[f32; 3]; 3]> =
        shapes.iter().flat_map(|s| s.surface(&|_| false)).flatten().flat_map(|(_, tris)| tris).map(|t| t.p).collect();
    let flat = |b: &&Body| b.tris.iter().flat_map(|t| t.p).all(|p| (p[2] - b.centre[2]).abs() < 0.01);
    let sea = bodies.iter().filter(flat).max_by(|a, b| area(a).total_cmp(&area(b))).expect("flat water");
    let z = sea.centre[2];
    let (at, down) = beach(&ground, z, across(sea)).expect("a beach");
    println!("the beach is at {at:?}, the water at {z}, and down it is {down:?}");

    // A socket's path is short.
    let dir = PathBuf::from("/tmp").join(format!("h2shore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("s");
    let child = Command::new(env!("CARGO_BIN_EXE_level-view"))
        .arg("--socket")
        .arg(&socket)
        .env_remove(agent_proto::editor::PARENT_ENV)
        .spawn()
        .unwrap();
    let _process = Process(child, dir);
    let mut client = wait_for("socket", || Client::connect_to(&Endpoint::Unix(socket.clone())).ok());
    client.set_timeout(Some(LIMIT)).unwrap();
    client.call(agent_proto::host_window::method::RESIZE, json!({"width": 1600, "height": 900})).unwrap();
    client.call(method::LOOK, json!({"dynamic": true})).unwrap();
    let params = OpenParams {
        name: "zanzibar".into(),
        map: source.path,
        region: source.region,
        store: None,
        shared: source.shared,
        discs: vec![disc],
        bakes: None,
        custom: false,
        objects: Vec::new(),
        keep: false,
    };
    let opened: Opened = serde_json::from_value(client.call(method::OPEN, json!(params)).unwrap()).unwrap();

    // Along the beach from a little inland, and down at it from over the water.
    let side = [-down[1], down[0]];
    let along = [at[0] - down[0] * 1.5 - side[0] * 4.0, at[1] - down[1] * 1.5 - side[1] * 4.0, z + 1.6];
    let over = [at[0] + down[0] * 7.0, at[1] + down[1] * 7.0, z + 5.0];
    let look = |eye: [f32; 3]| {
        let to = [at[0] + down[0] - eye[0], at[1] + down[1] - eye[1], z - eye[2]];
        json!({"eye": eye, "yaw": to[1].atan2(to[0]), "pitch": to[2].atan2(to[0].hypot(to[1])), "fov": 70.0})
    };
    for (kind, name) in [("made", "before"), ("measured", "after")] {
        let shore: Shore = serde_json::from_value(json!({"kind": kind})).unwrap();
        let styles: BTreeMap<&str, &str> = bodies.iter().map(|b| (b.id.as_str(), "halo3")).collect();
        let shores: BTreeMap<&str, Shore> = bodies.iter().map(|b| (b.id.as_str(), shore)).collect();
        client.call(method::WATER, json!({"serial": opened.serial, "styles": styles, "shores": shores})).unwrap();
        for (view, eye) in [("along", along), ("over", over)] {
            client.call(agent_proto_render::method::RENDER_VIEW, look(eye)).unwrap();
            // The shore is measured before the picture settles.
            wait_for("settled level", || {
                let s: Status = serde_json::from_value(client.call(method::STATUS, Value::Null).unwrap()).unwrap();
                assert_ne!(s.state, State::Failed, "{:?}", s.why);
                (s.state == State::Ready).then_some(())
            });
            let shot = client.call(agent_proto_render::method::RENDER_CAPTURE, Value::Null).unwrap();
            let shot = PathBuf::from(shot["path"].as_str().unwrap());
            let to = out.join(format!("zanzibar-{view}-{name}.png"));
            std::fs::copy(&shot, &to).unwrap();
            std::fs::remove_file(&shot).unwrap();
            println!("{}", to.display());
        }
    }
    let read = |name: &str| std::fs::read(out.join(format!("zanzibar-over-{name}.png"))).unwrap();
    assert!(read("before") != read("after"), "the shore shows");
}
