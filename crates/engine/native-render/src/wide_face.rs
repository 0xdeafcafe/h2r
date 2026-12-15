//! The wide shot's cube faces, drawn as ordinary immersive frames
//! (docs/extensions/agent/agent-api-input.md, "vr.capture"; the faces'
//! maths is `agent_proto_vr::wide`).
//!
//! A face is the headset's own draw with its pose swapped: both eyes at
//! the centre eye, looking along the face with a 90 degree square lens.
//! The swap is made twice, for one scene and its first draw:
//!
//! | Where | What | Call |
//! |---|---|---|
//! | The scene's gather (`render-bridge`'s `scene_step`) | the eyes, and so the cover frustum the portals, clusters and objects are gathered by, are the face's: its own gather and cull, not the headset's | [`on_scene_begin`], [`scene_pose`] |
//! | The scene's first draw ([`crate::renderer::Renderer::draw`]) | the draw pose is the face's, on the eye targets at their own size, with no foveation and no HUD unless asked | [`draw_sample`] |
//! | The readback of that draw | the eye image is the face | [`answer`] |
//!
//! One scene at a time is claimed, so at most one gathered scene is drawn
//! wrong for the headset (its later presents show the headset's eyes over
//! the face's cull), and the headset's stream skips the frame that was the
//! face (`game-vr`). Hand aim, the pose the game reads and the pose the
//! stream sends are untouched: only the two reads above see the face.
//!
//! A face's pose id carries [`FACE_BIT`] and its index, so the draw, its
//! readback and the camera maths ([`crate::immersive::eyes`]: no pitch
//! limit, no cutscene camera) know it from the headset's.

use std::sync::Mutex;

use frame_scene::SceneId;

use crate::immersive::{ImmersivePose, Sample};

/// Set in the pose id of a face's draw.
pub const FACE_BIT: u64 = 1 << 62;
/// Set in a face's pose id when the HUD is asked for.
pub const HUD_BIT: u64 = 1 << 61;
const FACE_SHIFT: u32 = 48;
const FACE_MASK: u64 = 0xf;

/// Scenes begun after a claim that was never drawn before it is claimed
/// again (the draw skipped it, or a newer scene replaced it).
pub const CLAIM_SCENES: u32 = 12;
/// Scenes begun after a draw whose read never answered before the face is
/// asked again.
pub const READ_SCENES: u32 = 180;
/// Reads refused (overtaken, skipped) a face is asked again after, at most.
pub const RETRIES: u32 = 12;

/// Whether `id` is a face's pose id.
pub fn is_face_id(id: u64) -> bool {
    id & FACE_BIT != 0
}

/// Whether a draw with pose id `id` is a face drawn with no HUD.
pub fn hides_hud(id: u64) -> bool {
    is_face_id(id) && id & HUD_BIT == 0
}

/// The cube face index a face's pose id names.
pub fn face_of_id(id: u64) -> Option<u8> {
    is_face_id(id).then_some(((id >> FACE_SHIFT) & FACE_MASK) as u8)
}

/// A face to draw: its index (`wide::Face::index`) and the orientation
/// `[x, y, z, w]` of a camera looking along it, in the draw pose's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceSpec {
    pub face: u8,
    pub q: [f32; 4],
}

/// A drawn face: the left eye's rows as read.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceImage {
    pub face: u8,
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

/// Called once with every face, in the order asked, or why none came.
pub type Done = Box<dyn FnOnce(Result<Vec<FaceImage>, String>) + Send>;

/// What to draw.
pub struct Job {
    /// The centre eye, in the draw pose's space.
    pub centre: [f32; 3],
    pub faces: Vec<FaceSpec>,
    /// Draw the HUD in the world panel.
    pub hud: bool,
    pub done: Done,
}

enum Phase {
    /// The next scene begun is claimed.
    Want,
    /// A scene is claimed (being gathered, or sealed): its first draw is the face's.
    Claimed { id: SceneId, age: u32 },
    /// The face is drawn; its read is awaited.
    Drawn { age: u32 },
}

struct Active {
    centre: [f32; 3],
    faces: Vec<FaceSpec>,
    hud: bool,
    images: Vec<FaceImage>,
    phase: Phase,
    retries: u32,
    /// The scene being built is the claimed one.
    building: bool,
    done: Option<Done>,
}

impl Active {
    fn spec(&self) -> Option<FaceSpec> {
        self.faces.get(self.images.len()).copied()
    }

    fn finish(&mut self, result: Result<Vec<FaceImage>, String>) {
        if let Some(done) = self.done.take() {
            done(result);
        }
    }
}

static STATE: Mutex<Option<Active>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Active>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts drawing `job`'s faces, one a frame in turn. Refused while a job
/// runs or with no face asked.
pub fn start(job: Job) -> Result<(), String> {
    let refused = if job.faces.is_empty() {
        Some("a wide shot needs at least one face")
    } else if lock().is_some() {
        Some("a wide shot is already being drawn")
    } else {
        None
    };
    if let Some(why) = refused {
        // The job's owner hears it as well as the caller.
        (job.done)(Err(why.to_owned()));
        return Err(why.to_owned());
    }
    let mut state = lock();
    *state = Some(Active {
        centre: job.centre,
        faces: job.faces,
        hud: job.hud,
        images: Vec::new(),
        phase: Phase::Want,
        retries: 0,
        building: false,
        done: Some(job.done),
    });
    Ok(())
}

/// Gives the job up (its method timed out): `done` is told.
pub fn cancel(why: &str) {
    let job = lock().take();
    if let Some(mut job) = job {
        job.finish(Err(why.to_owned()));
    }
}

/// Whether a job runs.
pub fn active() -> bool {
    lock().is_some()
}

/// Whether frames sealed now carry an eye readback for the face: a scene
/// is claimed or drawn and its picture is still to come.
pub fn wants_read() -> bool {
    lock().as_ref().is_some_and(|a| !matches!(a.phase, Phase::Want))
}

/// A scene `id` begins (`scene_step::begin_step`): the next one of a job
/// that wants one is claimed, and a claim or a read that has waited too
/// long is given up on.
pub fn on_scene_begin(id: SceneId) {
    let mut state = lock();
    let Some(a) = state.as_mut() else { return };
    a.building = false;
    match &mut a.phase {
        Phase::Want => {}
        Phase::Claimed { age, .. } => {
            *age += 1;
            if *age >= CLAIM_SCENES {
                a.phase = Phase::Want;
            }
        }
        Phase::Drawn { age } => {
            *age += 1;
            if *age >= READ_SCENES {
                a.phase = Phase::Want;
            }
        }
    }
    if matches!(a.phase, Phase::Want) && a.spec().is_some() {
        a.phase = Phase::Claimed { id, age: 0 };
        a.building = true;
    }
}

fn face_pose(real: ImmersivePose, a: &Active, spec: FaceSpec) -> ImmersivePose {
    // 45 degrees each way: a 90 degree square lens, `projection_xy` 1, 1, 0, 0.
    let quarter = std::f32::consts::FRAC_PI_4;
    let eye = (spec.q, a.centre, [-quarter, quarter, quarter, -quarter]);
    let id = real.id | FACE_BIT | (u64::from(spec.face) << FACE_SHIFT) | if a.hud { HUD_BIT } else { 0 };
    ImmersivePose { epoch: real.epoch, id, time: real.time, head: (spec.q, a.centre), eyes: [eye; 2] }
}

/// The pose the scene being built is gathered with: the face's while it is
/// the claimed scene, else `real`.
pub fn scene_pose(real: Option<ImmersivePose>) -> Option<ImmersivePose> {
    let state = lock();
    match (state.as_ref(), real) {
        (Some(a), Some(real)) if a.building => a.spec().map_or(Some(real), |spec| Some(face_pose(real, a, spec))),
        (_, real) => real,
    }
}

/// The sample scene `id` is drawn with: the face's the first time the
/// claimed scene is drawn, else `sample`.
pub fn draw_sample(sample: Sample, id: SceneId) -> Sample {
    let mut state = lock();
    let Some(a) = state.as_mut() else { return sample };
    let Phase::Claimed { id: claimed, .. } = a.phase else { return sample };
    if claimed != id {
        return sample;
    }
    let Some(spec) = a.spec() else { return sample };
    a.phase = Phase::Drawn { age: 0 };
    Sample {
        draw_pose: face_pose(sample.draw_pose, a, spec),
        local_pose: face_pose(sample.local_pose, a, spec),
        // A face is the eyes alone: no inset (inset foveation) in its read.
        inset: None,
        ..sample
    }
}

/// The read of the draw whose pose id is `pose_id` answers with `image` (the
/// left eye's rows). `false` when it was not a face the job awaits.
pub fn answer(pose_id: u64, image: Result<((u32, u32), Vec<u8>), String>) -> bool {
    let Some(face) = face_of_id(pose_id) else { return false };
    let mut state = lock();
    let Some(a) = state.as_mut() else { return false };
    if !matches!(a.phase, Phase::Drawn { .. }) || a.spec().map(|s| s.face) != Some(face) {
        return false;
    }
    match image {
        Ok((size, rgba)) => {
            a.images.push(FaceImage { face, size, rgba });
            a.retries = 0;
            a.phase = Phase::Want;
            if a.images.len() == a.faces.len() {
                let mut job = state.take().expect("held");
                let images = std::mem::take(&mut job.images);
                drop(state);
                job.finish(Ok(images));
            }
        }
        Err(why) => {
            a.retries += 1;
            if a.retries > RETRIES {
                let mut job = state.take().expect("held");
                drop(state);
                job.finish(Err(format!("face {face} was not read: {why}")));
            } else {
                a.phase = Phase::Want;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// The job is a process global: the tests take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    fn real() -> ImmersivePose {
        ImmersivePose {
            epoch: 5,
            id: 9,
            time: 1,
            head: (ID, [1.0, 2.0, 3.0]),
            eyes: [(ID, [0.9, 2.0, 3.0], [-0.8, 0.7, 0.6, -0.9]), (ID, [1.1, 2.0, 3.0], [-0.7, 0.9, 0.4, -0.6])],
        }
    }

    fn sample() -> Sample {
        let now = timeline::host_clock::Instant::now();
        Sample { draw_pose: real(), local_pose: real(), extent: (64, 64), encoded: (64, 64), generation: 1, overscan_degrees: 0.0, received_at: now, inset: None }
    }

    fn scene(tick: u32) -> SceneId {
        SceneId { map_epoch: 1, frame: u64::from(tick), tick }
    }

    fn job(faces: &[u8], hud: bool) -> (Job, mpsc::Receiver<Result<Vec<FaceImage>, String>>) {
        let (send, receive) = mpsc::channel();
        let faces = faces.iter().map(|&face| FaceSpec { face, q: ID }).collect();
        (Job { centre: [0.0, 1.6, 0.0], faces, hud, done: Box::new(move |r| send.send(r).unwrap()) }, receive)
    }

    fn clear() {
        cancel("test over");
    }

    #[test]
    fn a_face_id_is_the_headsets_with_the_bits_set() {
        assert!(!is_face_id(9));
        let id = 9 | FACE_BIT | (3u64 << FACE_SHIFT);
        assert_eq!((is_face_id(id), face_of_id(id), hides_hud(id)), (true, Some(3), true));
        assert!(!hides_hud(id | HUD_BIT));
        assert_eq!(face_of_id(9), None);
    }

    #[test]
    fn a_face_is_both_eyes_at_the_centre_through_a_square_lens() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let (j, _rx) = job(&[0], false);
        start(j).unwrap();
        on_scene_begin(scene(1));
        let pose = scene_pose(Some(real())).unwrap();
        assert!(is_face_id(pose.id) && hides_hud(pose.id));
        assert_eq!((pose.epoch, pose.time), (5, 1));
        assert_eq!(pose.eyes[0], pose.eyes[1], "no disparity");
        assert_eq!(pose.eyes[0].1, [0.0, 1.6, 0.0]);
        let xy = crate::immersive::lens(pose.eyes[0].2).unwrap();
        assert!((xy[0] - 1.0).abs() < 1e-6 && (xy[1] - 1.0).abs() < 1e-6 && xy[2].abs() < 1e-6 && xy[3].abs() < 1e-6, "{xy:?}");
        clear();
    }

    #[test]
    fn the_up_face_looks_exactly_up_not_to_the_pitch_limit() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        // +90 degrees about x turns -z (forward) to +y (up).
        let half = std::f32::consts::FRAC_PI_4;
        let (send, _rx) = mpsc::channel();
        start(Job { centre: [0.0; 3], faces: vec![FaceSpec { face: 4, q: [half.sin(), 0.0, 0.0, half.cos()] }], hud: false, done: Box::new(move |r| send.send(r).unwrap()) }).unwrap();
        on_scene_begin(scene(1));
        let pose = scene_pose(Some(real())).unwrap();
        let base = frame_scene::RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: Some([0.8, 1.2, 0.0, 0.0]),
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1000.0,
        };
        let eyes = crate::immersive::eyes(&base, &pose);
        // The base's up is +z: the face looks along it to a thousandth of a degree.
        assert!((eyes[0].forward[2] - 1.0).abs() < 1e-5, "{:?}", eyes[0].forward);
        // The same pose as a headset's is held to 89 degrees.
        let headset = ImmersivePose { id: pose.id & !FACE_BIT, ..pose };
        assert!(crate::immersive::eyes(&base, &headset)[0].forward[2] < 0.9999);
        clear();
    }

    #[test]
    fn each_face_is_claimed_gathered_drawn_and_read_in_turn() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let (j, rx) = job(&[0, 2], true);
        start(j).unwrap();
        assert!(active() && !wants_read(), "nothing is claimed before a scene begins");
        // Before the claim the headset's own pose is gathered and drawn.
        assert_eq!(scene_pose(Some(real())), Some(real()));
        assert_eq!(draw_sample(sample(), scene(1)).draw_pose, real());

        on_scene_begin(scene(1));
        assert!(wants_read());
        let gathered = scene_pose(Some(real())).unwrap();
        assert_eq!(face_of_id(gathered.id), Some(0));
        assert!(!hides_hud(gathered.id), "the HUD was asked for");
        // A later scene is the headset's; the claimed scene's draw is the face's, once.
        on_scene_begin(scene(2));
        assert_eq!(scene_pose(Some(real())), Some(real()));
        assert_eq!(draw_sample(sample(), scene(7)).draw_pose, real(), "not the claimed scene");
        let drawn = draw_sample(sample(), scene(1));
        assert_eq!(face_of_id(drawn.draw_pose.id), Some(0));
        assert_eq!(face_of_id(drawn.local_pose.id), Some(0));
        assert_eq!(drawn.extent, (64, 64), "the eye targets keep their size");
        assert_eq!(draw_sample(sample(), scene(1)).draw_pose, real(), "its later presents are the headset's");

        // The read of a headset frame, or of the wrong face, is not the face's.
        assert!(!answer(9, Ok(((2, 2), vec![0; 16]))));
        assert!(!answer(9 | FACE_BIT | (2u64 << FACE_SHIFT), Ok(((2, 2), vec![0; 16]))));
        assert!(answer(drawn.draw_pose.id, Ok(((2, 2), vec![1; 16]))));
        assert!(rx.try_recv().is_err(), "one face of two");

        on_scene_begin(scene(3));
        assert_eq!(face_of_id(scene_pose(Some(real())).unwrap().id), Some(2));
        let second = draw_sample(sample(), scene(3));
        assert!(answer(second.draw_pose.id, Ok(((2, 2), vec![2; 16]))));
        let images = rx.try_recv().unwrap().unwrap();
        assert_eq!(images.iter().map(|i| (i.face, i.rgba[0])).collect::<Vec<_>>(), [(0, 1), (2, 2)]);
        assert!(!active() && !wants_read());
        assert_eq!(scene_pose(Some(real())), Some(real()));
    }

    #[test]
    fn a_claim_that_is_never_drawn_and_a_read_that_never_comes_are_asked_again() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let (j, _rx) = job(&[1], false);
        start(j).unwrap();
        on_scene_begin(scene(1));
        for t in 2..(2 + CLAIM_SCENES) {
            on_scene_begin(scene(t));
        }
        // The last begin gave the old claim up and made a new one.
        assert!(scene_pose(Some(real())).is_some_and(|p| is_face_id(p.id)));
        assert_eq!(draw_sample(sample(), scene(1)).draw_pose, real(), "the old claim is gone");
        let drawn = draw_sample(sample(), scene(1 + CLAIM_SCENES));
        assert!(is_face_id(drawn.draw_pose.id));
        for t in 0..READ_SCENES {
            on_scene_begin(scene(100 + t));
        }
        assert!(scene_pose(Some(real())).is_some_and(|p| is_face_id(p.id)), "asked again");
        clear();
    }

    #[test]
    fn a_refused_read_is_retried_and_then_fails_with_its_reason() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let (j, rx) = job(&[0], false);
        start(j).unwrap();
        for t in 0..=RETRIES {
            on_scene_begin(scene(t));
            let drawn = draw_sample(sample(), scene(t));
            assert!(answer(drawn.draw_pose.id, Err("a newer picture was read first".into())));
            if t < RETRIES {
                assert!(rx.try_recv().is_err(), "retry {t}");
            }
        }
        let why = rx.try_recv().unwrap().unwrap_err();
        assert!(why.contains("newer picture") && why.contains("face 0"), "{why}");
        assert!(!active());
    }

    #[test]
    fn one_job_runs_at_a_time_and_a_cancel_tells_it_why() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let (a, rx) = job(&[0], false);
        start(a).unwrap();
        let (b, refused) = job(&[0], false);
        assert!(start(b).unwrap_err().contains("already"));
        assert!(refused.try_recv().unwrap().unwrap_err().contains("already"), "the refused job's owner is told");
        let (empty, _rx) = job(&[], false);
        assert!(start(empty).is_err());
        cancel("timed out");
        assert_eq!(rx.try_recv().unwrap().unwrap_err(), "timed out");
        assert!(!active());
    }
}
