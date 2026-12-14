//! `vr.capture {view: "wide"}`: one wide picture from the head's centre eye
//! (docs/extensions/agent/agent-api-input.md, "vr.capture"; the maths is
//! `agent_proto_vr::wide`).
//!
//! The method asks a [`FaceDraw`] for the cube faces the picture reaches,
//! drawn from the middle of the eyes with the head's axes (the roll taken
//! out unless `level: false`), at full quality and with no foveation, and
//! the HUD only when asked. The answer comes on whatever thread the drawer
//! finishes on; the remap to the projection and the PNG run on a thread of
//! their own, so neither the render thread nor the headset's frames wait
//! for them. The reply is a slot the method's deferred reply polls
//! ([`poll`]), as `vr.capture`'s eye views do.
//!
//! The drawer is the renderer's side of the seam ([`install`]). A build with
//! the GPU renderer installs [`NativeFaces`] when the VR methods register
//! ([`install_native`]): each face is an immersive frame whose eyes are
//! the face's (`native_render::wide_face`), read back at the eyes' own
//! size, one face a frame. A build with none answers the method with a
//! named refusal.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use agent_proto_vr::wide::{self, CubeFaces, HeadAxes};
use agent_proto_vr::{VrCaptureReply, WideShot};

pub use crate::vr_capture::Slot;

/// How long a wide shot waits for its faces and the remap, from [`arm`].
pub const WAIT: Duration = Duration::from_secs(30);

/// What the renderer is asked to draw: the faces `needed` (indexed as
/// `wide::Face::index`), each `edge` texels square with a 90 degree field,
/// from `centre` with the camera axes `axes.face(face)` gives, in the
/// space the headset's draw pose is in.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceRequest {
    pub centre: [f32; 3],
    pub axes: HeadAxes,
    pub needed: [bool; 6],
    pub edge: u32,
    /// Draw the HUD in the world panel.
    pub hud: bool,
    /// The pose the faces are drawn from.
    pub epoch: u32,
    pub pose_id: u64,
}

/// The renderer's answer: the cube, or why it could not draw it.
pub type Done = Box<dyn FnOnce(Result<CubeFaces, String>) + Send>;

/// Draws a request's faces off the headset's frame path and calls `done`
/// once, from any thread. A drawer that drops `done` unanswered leaves the
/// method to its [`WAIT`].
pub trait FaceDraw: Send + Sync {
    fn draw(&self, request: FaceRequest, done: Done);
}

static DRAW: Mutex<Option<Arc<dyn FaceDraw>>> = Mutex::new(None);

/// The shot still being drawn, if any: one at a time. Its token lives in the
/// drawer's `done` until the faces are in, so a drawer that drops `done`
/// frees the next shot.
static ACTIVE: Mutex<Option<Weak<()>>> = Mutex::new(None);

/// The drawer is a process global: the tests that touch it take turns.
#[cfg(test)]
pub(crate) static SERIAL: Mutex<()> = Mutex::new(());

/// Puts the renderer's drawer in place, or takes it away with `None`.
pub fn install(draw: Option<Arc<dyn FaceDraw>>) {
    *DRAW.lock().unwrap_or_else(|e| e.into_inner()) = draw;
}

/// Whether the renderer can draw cube faces.
pub fn available() -> bool {
    DRAW.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// The headset pose a shot is drawn from, in the draw space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The middle of the eyes.
    pub centre: [f32; 3],
    /// The head's orientation, `[x, y, z, w]`.
    pub head_q: [f32; 4],
    pub epoch: u32,
    pub id: u64,
}

/// Asks the drawer for the faces `shot` reaches from `pose`; the slot fills
/// with the reply once the PNG is written at `path`.
pub fn arm(shot: WideShot, path: PathBuf, pose: Pose) -> Result<Slot, String> {
    let draw = DRAW
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or("this build's renderer draws no cube faces, so it cannot make a wide shot")?;
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    if active.as_ref().is_some_and(|w| w.strong_count() > 0) {
        return Err("a wide shot is already being drawn".into());
    }
    let size = (shot.size[0], shot.size[1]);
    let request = FaceRequest {
        centre: pose.centre,
        axes: HeadAxes::of(pose.head_q, shot.level),
        needed: wide::faces_needed(&shot.lens, size),
        edge: wide::face_edge(&shot.lens, size),
        hud: shot.hud,
        epoch: pose.epoch,
        pose_id: pose.id,
    };
    let slot = Slot::default();
    let token = Arc::new(());
    *active = Some(Arc::downgrade(&token));
    drop(active);
    let fill = Arc::clone(&slot);
    let needed = request.needed;
    let done: Done = Box::new(move |faces| {
        // The remap is a pass over every pixel: not on the thread that
        // finished the draw.
        std::thread::spawn(move || {
            // The faces are in: the next shot may start while this one is
            // remapped and written.
            drop(token);
            let answer = faces.and_then(|cube| {
                cube.check(needed)?;
                assemble(&cube, &shot, &path)?;
                Ok(VrCaptureReply {
                    path: path.display().to_string(),
                    size: shot.size,
                    view: "wide".into(),
                    present: 0,
                    epoch: pose.epoch,
                    pose_id: pose.id,
                    fov_deg: Some(shot.lens.fov_deg),
                    projection: Some(shot.lens.projection),
                })
            });
            *fill.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer);
        });
    });
    draw.draw(request, done);
    Ok(slot)
}

/// Remaps `cube` to `shot`'s projection and writes the PNG at `path`.
pub fn assemble(cube: &CubeFaces, shot: &WideShot, path: &Path) -> Result<(), String> {
    let size = (shot.size[0], shot.size[1]);
    let rgba = wide::remap(cube, &shot.lens, size);
    let mut png = Vec::new();
    crate::png_out::encode_png(&mut png, &rgba, size.0, size.1).map_err(|e| format!("encoding the PNG: {e}"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, &png).map_err(|e| format!("{}: {e}", path.display()))
}

/// The method's deferred reply, `waited` after it armed `slot`: the slot's
/// answer, the timeout at [`WAIT`] (which also stops the renderer's faces),
/// else `None`.
pub fn poll(slot: &Slot, waited: Duration) -> Option<Result<VrCaptureReply, String>> {
    if let Some(done) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Some(done);
    }
    (waited >= WAIT).then(|| {
        #[cfg(feature = "gpu")]
        native_render::wide_face::cancel("the wide shot timed out");
        Err(format!("the wide shot's faces were not drawn in {} s", WAIT.as_secs()))
    })
}

/// The cube from the faces the renderer read: each face's left eye rows
/// stretched to `edge` square ([`wide::resample_square`]).
#[cfg(feature = "gpu")]
fn cube_of(images: Vec<native_render::wide_face::FaceImage>, edge: u32) -> Result<CubeFaces, String> {
    use crate::vr_capture::{View, crop};
    let mut cube = CubeFaces { size: edge, faces: Default::default() };
    for image in images {
        let (size, rows) = crop(View::Left, image.size, &image.rgba)
            .ok_or_else(|| format!("face {} ({}x{}) is not two eyes side by side", image.face, image.size.0, image.size.1))?;
        cube.faces[usize::from(image.face)] =
            wide::resample_square(size, &rows, edge).ok_or_else(|| format!("face {} did not resample", image.face))?;
    }
    Ok(cube)
}

/// The renderer's drawer: the faces as immersive frames of the face's own
/// eyes, one a frame (`native_render::wide_face`). The headset keeps its
/// frames except the one each face took, which its stream skips
/// ([`face_read`]).
#[cfg(feature = "gpu")]
pub struct NativeFaces;

#[cfg(feature = "gpu")]
impl FaceDraw for NativeFaces {
    fn draw(&self, request: FaceRequest, done: Done) {
        use native_render::wide_face as wf;
        let faces: Result<Vec<wf::FaceSpec>, String> = wide::Face::ALL
            .into_iter()
            .filter(|face| request.needed[face.index()])
            .map(|face| {
                let (right, up, forward) = request.axes.face(face);
                wide::quat_of_axes(right, up, forward)
                    .map(|q| wf::FaceSpec { face: face.index() as u8, q })
                    .ok_or_else(|| format!("the {face:?} face's axes do not stand square"))
            })
            .collect();
        match faces {
            Ok(faces) => {
                let edge = request.edge;
                let job = wf::Job {
                    centre: request.centre,
                    faces,
                    hud: request.hud,
                    done: Box::new(move |images| done(images.and_then(|images| cube_of(images, edge)))),
                };
                // A refusal reaches `done` through the job.
                let _ = wf::start(job);
            }
            Err(why) => done(Err(why)),
        }
    }
}

/// Puts [`NativeFaces`] in as the drawer.
#[cfg(feature = "gpu")]
pub fn install_native() {
    install(Some(Arc::new(NativeFaces)));
}

/// An eye read answers: when the draw it reads was a wide shot's face, the
/// face takes the rows (the frame writer then leaves the headset's stream
/// out of it) and this is `true`. Called on the render thread's answer, where
/// the draw being answered is known.
#[cfg(feature = "gpu")]
pub fn face_read(result: &crate::vr_capture::ReadbackResult, rgba: bool) -> bool {
    use native_render::wide_face as wf;
    let Some(id) = native_render::immersive::answered_draw().map(|draw| draw.sample.draw_pose.id) else {
        return false;
    };
    if !wf::is_face_id(id) {
        return false;
    }
    let image = match result {
        Ok(_) if !rgba => Err("the face's read came back in the stream's format, not RGBA".to_owned()),
        Ok((size, rows)) => Ok((*size, rows.clone())),
        Err(why) => Err(why.clone()),
    };
    wf::answer(id, image);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto_vr::wide::{Face, Lens, Projection};

    /// The renderer's own drawer, installed as the game installs it, answers
    /// a wide shot's faces as the renderer would: each needed face claimed
    /// on a scene, drawn, read as two eyes and put on the cube.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_installed_renderer_drawer_answers_a_wide_shot_from_its_faces() {
        use native_render::wide_face as wf;
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        wf::cancel("a test starts clean");
        install(None);
        assert!(!available());
        install_native();
        assert!(available(), "the glue's install leaves a drawer, so the method no longer refuses");
        let wanted = shot(90.0, Projection::Rectilinear, [24, 24]);
        let path = temp("native.png");
        let slot = arm(wanted, path.clone(), pose()).unwrap();
        // Exactly the faces a 90 degree rectilinear picture reaches: the front.
        assert!(wf::active() && !wf::wants_read());
        let real = native_render::immersive::ImmersivePose {
            epoch: 3,
            id: 77,
            time: 0,
            head: ([0.0, 0.0, 0.0, 1.0], [0.0, 1.6, 0.0]),
            eyes: [([0.0, 0.0, 0.0, 1.0], [-0.03, 1.6, 0.0], [-0.8, 0.8, 0.8, -0.8]); 2],
        };
        let now = timeline::host_clock::Instant::now();
        let sample = native_render::immersive::Sample {
            draw_pose: real,
            local_pose: real,
            extent: (4, 4),
            encoded: (4, 4),
            generation: 1,
            overscan_degrees: 0.0,
            received_at: now,
            inset: None,
        };
        let id = frame_scene::SceneId { map_epoch: 1, frame: 1, tick: 1 };
        wf::on_scene_begin(id);
        let gathered = wf::scene_pose(Some(real)).unwrap();
        assert!(wf::is_face_id(gathered.id) && wf::face_of_id(gathered.id) == Some(Face::Front.index() as u8));
        let drawn = wf::draw_sample(sample, id);
        // The eyes read side by side: two 4 by 4 eyes, the left one red.
        let mut rows = Vec::new();
        for _ in 0..4 {
            for x in 0..8 {
                rows.extend_from_slice(if x < 4 { &[250, 0, 0, 255] } else { &[0, 0, 250, 255] });
            }
        }
        assert!(wf::answer(drawn.draw_pose.id, Ok(((8, 4), rows))));
        let reply = wait(&slot).unwrap();
        assert_eq!((reply.size, reply.pose_id), ([24, 24], 77));
        let png = std::fs::read(&path).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert!(!wf::active());
        install(None);
        let _ = std::fs::remove_file(path);
    }

    /// Faces the drawer is asked for are exactly those the field reaches,
    /// whatever the renderer then does.
    #[test]
    fn the_drawer_is_asked_for_exactly_the_faces_the_field_reaches() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (fov, projection, reaches, never) in [
            (90.0, Projection::Rectilinear, vec![Face::Front], vec![Face::Back, Face::Left, Face::Right, Face::Up, Face::Down]),
            (150.0, Projection::Fisheye, vec![Face::Front, Face::Left, Face::Right], vec![Face::Back]),
            (200.0, Projection::Fisheye, vec![Face::Front, Face::Left, Face::Right], vec![Face::Back]),
        ] {
            let fake = Fake::new(Ok(cube(wide::FACE_MIN)), false);
            install(Some(fake.clone()));
            let path = temp("faces.png");
            wait(&arm(shot(fov, projection, [64, 36]), path.clone(), pose()).unwrap()).unwrap();
            let ask = fake.seen.lock().unwrap()[0].clone();
            for face in reaches {
                assert!(ask.needed[face.index()], "{projection:?} {fov}: {face:?} is reached");
            }
            for face in never {
                assert!(!ask.needed[face.index()], "{projection:?} {fov}: {face:?} is not");
            }
            let _ = std::fs::remove_file(path);
        }
        install(None);
    }

    /// A drawer that answers at once with flat faces, or holds the answer.
    struct Fake {
        seen: Mutex<Vec<FaceRequest>>,
        answer: Mutex<Option<Result<CubeFaces, String>>>,
        hold: Mutex<Option<Done>>,
        keep: bool,
    }

    impl Fake {
        fn new(answer: Result<CubeFaces, String>, keep: bool) -> Arc<Fake> {
            Arc::new(Fake { seen: Mutex::default(), answer: Mutex::new(Some(answer)), hold: Mutex::default(), keep })
        }
    }

    impl FaceDraw for Fake {
        fn draw(&self, request: FaceRequest, done: Done) {
            self.seen.lock().unwrap().push(request);
            if self.keep {
                *self.hold.lock().unwrap() = Some(done);
            } else {
                done(self.answer.lock().unwrap().take().expect("one answer"));
            }
        }
    }

    fn cube(edge: u32) -> CubeFaces {
        let colours = [[200, 0, 0, 255], [0, 200, 0, 255], [0, 0, 200, 255], [200, 200, 0, 255], [0, 200, 200, 255], [200, 0, 200, 255]];
        CubeFaces { size: edge, faces: colours.map(|c| c.repeat((edge * edge) as usize)) }
    }

    fn shot(fov: f32, projection: Projection, size: [u32; 2]) -> WideShot {
        WideShot { lens: Lens { projection, fov_deg: fov }, size, level: true, hud: false }
    }

    fn pose() -> Pose {
        Pose { centre: [0.0, 1.6, 0.0], head_q: [0.0, 0.0, 0.0, 1.0], epoch: 3, id: 77 }
    }

    fn wait(slot: &Slot) -> Result<VrCaptureReply, String> {
        for _ in 0..500 {
            if let Some(done) = poll(slot, Duration::ZERO) {
                return done;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the wide shot was never answered");
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2-vr-wide-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn a_build_with_no_drawer_refuses_by_name() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        install(None);
        assert!(!available());
        let why = arm(shot(150.0, Projection::Fisheye, [64, 36]), temp("none.png"), pose()).unwrap_err();
        assert!(why.contains("cube faces"), "{why}");
    }

    #[test]
    fn a_drawn_cube_becomes_a_png_of_the_asked_size() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let wanted = shot(150.0, Projection::Fisheye, [96, 54]);
        let size = (96, 54);
        let edge = wide::face_edge(&wanted.lens, size);
        let fake = Fake::new(Ok(cube(edge)), false);
        install(Some(fake.clone()));
        let path = temp("wide.png");
        let slot = arm(wanted, path.clone(), pose()).unwrap();
        let reply = wait(&slot).unwrap();
        assert_eq!((reply.view.as_str(), reply.size, reply.epoch, reply.pose_id), ("wide", [96, 54], 3, 77));
        assert_eq!((reply.fov_deg, reply.projection), (Some(150.0), Some(Projection::Fisheye)));
        let png = std::fs::read(&path).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 96);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 54);
        // What the drawer was asked: the centre eye, the faces the picture
        // reaches, level axes, no HUD.
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let ask = &seen[0];
        assert_eq!((ask.centre, ask.edge, ask.hud, ask.pose_id), ([0.0, 1.6, 0.0], edge, false, 77));
        assert_eq!(ask.needed, wide::faces_needed(&wanted.lens, size));
        assert!(ask.needed[Face::Front.index()] && !ask.needed[Face::Back.index()]);
        assert_eq!(ask.axes, HeadAxes::of([0.0, 0.0, 0.0, 1.0], true));
        install(None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_level_shot_asks_for_level_axes_and_a_rolled_one_for_the_head_s() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let half = 15f32.to_radians();
        let rolled = Pose { head_q: [0.0, 0.0, half.sin(), half.cos()], ..pose() };
        for level in [true, false] {
            let wanted = WideShot { level, ..shot(90.0, Projection::Rectilinear, [32, 32]) };
            let fake = Fake::new(Ok(cube(wide::FACE_MIN)), false);
            install(Some(fake.clone()));
            let path = temp("level.png");
            wait(&arm(wanted, path.clone(), rolled).unwrap()).unwrap();
            let up = fake.seen.lock().unwrap()[0].axes.up;
            assert_eq!(up[0].abs() < 1e-5, level, "level {level}: up {up:?}");
            let _ = std::fs::remove_file(path);
        }
        install(None);
    }

    #[test]
    fn the_hud_is_passed_through() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let wanted = WideShot { hud: true, ..shot(90.0, Projection::Rectilinear, [32, 32]) };
        let fake = Fake::new(Ok(cube(wide::FACE_MIN)), false);
        install(Some(fake.clone()));
        let path = temp("hud.png");
        wait(&arm(wanted, path.clone(), pose()).unwrap()).unwrap();
        assert!(fake.seen.lock().unwrap()[0].hud);
        install(None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_drawer_that_fails_or_comes_up_short_answers_the_reason() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        install(Some(Fake::new(Err("the cube target did not allocate".into()), false)));
        let slot = arm(shot(150.0, Projection::Fisheye, [32, 18]), temp("fail.png"), pose()).unwrap();
        assert!(wait(&slot).unwrap_err().contains("did not allocate"));
        drop(slot);
        // A face the picture reaches that is not there.
        let mut short = cube(wide::FACE_MIN);
        short.faces[Face::Front.index()].clear();
        install(Some(Fake::new(Ok(short), false)));
        let slot = arm(shot(150.0, Projection::Fisheye, [32, 18]), temp("short.png"), pose()).unwrap();
        assert!(wait(&slot).unwrap_err().contains("Front"));
        install(None);
    }

    #[test]
    fn one_shot_is_drawn_at_a_time_and_a_late_drawer_times_out() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let held = Fake::new(Ok(cube(wide::FACE_MIN)), true);
        install(Some(held.clone()));
        let slot = arm(shot(90.0, Projection::Rectilinear, [32, 32]), temp("held.png"), pose()).unwrap();
        assert!(poll(&slot, Duration::from_secs(1)).is_none(), "still waiting");
        let why = arm(shot(90.0, Projection::Rectilinear, [32, 32]), temp("second.png"), pose()).unwrap_err();
        assert!(why.contains("already"), "{why}");
        assert!(poll(&slot, WAIT).unwrap().unwrap_err().contains("not drawn"));
        // The drawer lets go of its answer: the next shot is free to start.
        drop(held.hold.lock().unwrap().take());
        drop(slot);
        let fake = Fake::new(Ok(cube(wide::FACE_MIN)), false);
        install(Some(fake));
        let path = temp("third.png");
        wait(&arm(shot(90.0, Projection::Rectilinear, [32, 32]), path.clone(), pose()).unwrap()).unwrap();
        install(None);
        let _ = std::fs::remove_file(path);
    }
}
