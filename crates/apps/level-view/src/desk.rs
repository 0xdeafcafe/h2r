//! One level's picture, a frame at a time, for whoever keeps the time: the
//! process's draw loop ([`crate::draw`]) or Studio's own frame.
//!
//! ```text
//!  the calls ─> Shared ──┐
//!  the camera of now ────┼─> Desk::follow, draw ─> Drawing::draw ─> Frame
//!  what drifts, settles ─┘
//! ```
//!
//! [`Drawing`] is the seam to the renderer: what is wanted goes in with its
//! camera and its size, and a picture comes out. It knows no simulation and
//! no game.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::draw::Settling;
use crate::picture::Frame;
use crate::state::{Pose, Shared, Wanted};
use crate::wire::{BspPicture, Eye};

/// How far a level's picture is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// There is something of it to draw.
    pub ready: bool,
    /// More of it is on its way.
    pub reading: bool,
    /// Programs the last frame went without.
    pub compiling: usize,
    /// Something in it falls or drifts, so that it changes with nothing
    /// asked.
    pub moves: bool,
    /// A run's bodies are between two of its moments: every frame is another.
    pub runs: bool,
    /// The open it shows.
    pub shown: Option<u64>,
}

/// A renderer of a level. None but [`Drawing::bsp_frame`], which makes
/// a renderer of its own at its first call, waits for a reader, a program or
/// the GPU.
pub trait Drawing: Send {
    /// Takes in what is wanted and what was read of it. True when the picture
    /// changes by it.
    fn follow(&mut self, wanted: &Wanted) -> bool;

    fn progress(&self, wanted: &Wanted) -> Progress;

    /// Draws it from `wanted`'s camera at `wanted`'s size, and submits it.
    fn draw(&mut self, wanted: &Wanted) -> Option<Frame>;

    /// Lets go of what only a reader needs, by now or at once. Returns when
    /// to ask again.
    fn let_go(&mut self, now: Instant, at_once: bool) -> Option<Instant>;

    /// One structure by itself, in a texture the next one is drawn over.
    fn bsp_frame(&mut self, _: &Wanted, _: &BspPicture) -> Result<(wgpu::Texture, (u32, u32)), String> {
        Err("this renderer draws no single structures".into())
    }
}

/// Where a frame is seen from: the camera and the size of that very frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub pose: Option<Pose>,
    /// The lenses of a headset in place of `pose`.
    pub eyes: Vec<Eye>,
    pub size: (u32, u32),
}

pub struct Desk {
    shared: Arc<Shared>,
    drawing: Box<dyn Drawing>,
    settling: Settling,
    /// What to draw next.
    wanted: Wanted,
    /// The open whose level `frame` is of.
    base: u64,
    frame: Option<Frame>,
    /// How many were drawn of this level.
    drawn: u64,
    /// How long drawing the last frame held its caller.
    took: Duration,
    lets_go: Option<Instant>,
}

impl Desk {
    pub fn new(shared: Arc<Shared>, drawing: Box<dyn Drawing>) -> Self {
        let wanted = shared.wanted();
        Self {
            shared,
            drawing,
            settling: Settling::default(),
            // Nothing was followed yet.
            wanted: Wanted { rev: u64::MAX, ..wanted },
            base: 0,
            frame: None,
            drawn: 0,
            took: Duration::ZERO,
            lets_go: None,
        }
    }

    /// Takes in what the clients want by now, seen from `seen` or from where
    /// they said, and what was read of it. Nothing is drawn. Returns true
    /// when another level took the last one's place.
    pub fn follow(&mut self, mut wanted: Wanted, seen: Option<Seen>, now: Instant) -> bool {
        if let Some(Seen { pose, eyes, size }) = seen {
            (wanted.pose, wanted.eyes, wanted.size) = (pose, eyes, size);
        }
        let another = wanted.base != self.base;
        let had = &self.wanted;
        if (wanted.rev, wanted.pose, wanted.size) != (had.rev, had.pose, had.size) || wanted.eyes != had.eyes {
            self.settling.change(now);
        }
        self.wanted = wanted;
        if another {
            // The last level's picture is not the new one's.
            self.base = self.wanted.base;
            (self.frame, self.drawn) = (None, 0);
        }
        if self.drawing.follow(&self.wanted) {
            self.settling.change(now);
        }
        another
    }

    /// Draws the level when its picture changed since the last one. Returns
    /// true when there is a new frame.
    pub fn draw(&mut self, now: Instant) -> bool {
        let progress = self.progress();
        let moves = progress.runs || progress.moves && self.settling.moves_at(now);
        if !progress.ready || !(self.settling.due(now) || moves) {
            return false;
        }
        let started = Instant::now();
        let Some(frame) = self.drawing.draw(&self.wanted) else {
            return false;
        };
        self.took = started.elapsed();
        self.settling.drew(now, self.drawing.progress(&self.wanted).compiling);
        self.frame = Some(frame);
        self.drawn += 1;
        true
    }

    /// Tells the clients how far the picture is. Returns whether it is the
    /// one asked for.
    pub fn say(&mut self, now: Instant) -> bool {
        let progress = self.drawing.progress(&self.wanted);
        let settled = progress.ready && !progress.reading && self.settling.is_settled();
        self.shared.say(self.wanted.serial, |s| {
            s.settled = settled;
            s.shown = progress.shown;
            s.size = [self.wanted.size.0, self.wanted.size.1];
            s.frames = self.drawn;
            s.present = self.frame.as_ref().map_or(0, |f| f.seq);
        });
        self.lets_go = self.drawing.let_go(now, self.shared.take_spare());
        settled
    }

    pub fn progress(&self) -> Progress {
        self.drawing.progress(&self.wanted)
    }

    /// Whether more frames come with nothing new asked for.
    pub fn goes_on(&self) -> bool {
        let progress = self.progress();
        progress.ready && (progress.moves || progress.runs || !self.settling.is_settled())
    }

    /// Nothing is asked of it and nothing of it settles: what moves is the
    /// rain, or mist.
    pub fn only_drifts(&self) -> bool {
        let progress = self.progress();
        progress.moves && !progress.runs && self.settling.is_settled()
    }

    /// When to look again with nothing new asked for, if somebody looks.
    pub fn wake(&self, looked_at: bool) -> Option<Instant> {
        let progress = self.progress();
        let next = if !looked_at || !progress.ready {
            None
        } else if progress.moves || progress.runs {
            self.settling.next()
        } else {
            self.settling.wake()
        };
        crate::draw::sooner(next, self.lets_go)
    }

    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    /// How long drawing the last frame held its caller.
    pub fn took(&self) -> Duration {
        self.took
    }

    /// Draws one structure by itself. Its pixels are read before the next one
    /// is drawn.
    pub fn draw_bsp(&mut self, picture: &BspPicture) -> Result<(wgpu::Texture, (u32, u32)), String> {
        self.drawing.bsp_frame(&self.wanted, picture)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::wire::OpenParams;
    use agent_proto::picture::PictureCamera;
    use std::sync::Mutex;

    /// Draws nothing, and notes what it was to draw.
    struct Fake {
        device: wgpu::Device,
        drawn: Arc<Mutex<Vec<(Option<Pose>, (u32, u32))>>>,
        progress: Arc<Mutex<Progress>>,
    }

    impl Drawing for Fake {
        fn follow(&mut self, _: &Wanted) -> bool {
            false
        }

        fn progress(&self, _: &Wanted) -> Progress {
            *self.progress.lock().unwrap()
        }

        fn draw(&mut self, wanted: &Wanted) -> Option<Frame> {
            let mut drawn = self.drawn.lock().unwrap();
            drawn.push((wanted.pose, wanted.size));
            Some(Frame {
                seq: drawn.len() as u64,
                serial: wanted.serial,
                texture: self.device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d { width: wanted.size.0, height: wanted.size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                }),
                size: wanted.size,
                camera: PictureCamera {
                    position: wanted.pose?.eye,
                    forward: [1.0, 0.0, 0.0],
                    up: [0.0, 0.0, 1.0],
                    fov: 1.0,
                    near: 0.1,
                    far: 10.0,
                },
            })
        }

        fn let_go(&mut self, _: Instant, _: bool) -> Option<Instant> {
            None
        }
    }

    fn pose(x: f32) -> Pose {
        Pose { eye: [x, 0.0, 0.0], yaw: 0.0, pitch: 0.0, fov: 70.0 }
    }

    fn seen(x: f32, size: (u32, u32)) -> Option<Seen> {
        Some(Seen { pose: Some(pose(x)), eyes: Vec::new(), size })
    }

    /// Sixty frames of flying, one of them slow and one after a resize: each
    /// is drawn from its own camera at its own size, and none is left out.
    #[test]
    fn each_frame_is_drawn_from_its_own_camera() {
        let ctx = match gfx::GfxContext::headless() {
            Ok(ctx) => ctx,
            Err(why) => return eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}"),
        };
        let shared = Arc::new(Shared::default());
        shared
            .open(OpenParams {
                name: "fixture".into(),
                map: "x.map".into(),
                region: None,
                store: None,
                shared: None,
                discs: Vec::new(),
                bakes: None,
                data: None,
                custom: false,
                objects: Vec::new(),
                keep: false,
            })
            .unwrap();
        let drawn: Arc<Mutex<Vec<_>>> = Arc::default();
        let progress = Arc::new(Mutex::new(Progress { ready: true, shown: Some(1), ..Progress::default() }));
        let fake = Fake { device: ctx.device.clone(), drawn: Arc::clone(&drawn), progress: Arc::clone(&progress) };
        let mut desk = Desk::new(Arc::clone(&shared), Box::new(fake));
        let mut now = Instant::now();
        for n in 0..60u32 {
            now += Duration::from_millis(if n == 30 { 400 } else { 8 });
            let size = if n < 40 { (64, 32) } else { (80, 32) };
            desk.follow(shared.wanted(), seen(n as f32, size), now);
            assert!(desk.draw(now), "frame {n}");
            let frame = desk.frame().unwrap();
            assert_eq!((frame.camera.position[0], frame.size), (n as f32, size), "frame {n}");
            assert_eq!(drawn.lock().unwrap().last(), Some(&(Some(pose(n as f32)), size)));
        }
        assert!(!desk.say(now) && desk.goes_on(), "it settles");
        // At rest it is drawn until it has settled, and then no more.
        let mut frames = 0;
        for _ in 0..600 {
            now += Duration::from_millis(8);
            desk.follow(shared.wanted(), seen(59.0, (80, 32)), now);
            frames += u32::from(desk.draw(now));
        }
        assert!((30..70).contains(&frames), "{frames} frames of settling");
        assert!(desk.say(now) && !desk.goes_on());
        // Rain falls with nothing asked for.
        progress.lock().unwrap().moves = true;
        now += Duration::from_millis(50);
        assert!(desk.goes_on() && desk.draw(now));
    }
}
