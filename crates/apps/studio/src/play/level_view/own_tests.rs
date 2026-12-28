//! The level drawn in ick's own process, with a renderer that draws nothing
//! and notes what it was asked for.

use std::sync::Mutex;
use std::sync::mpsc;

use ::level_view::desk::{Desk, Drawing, Progress};
use ::level_view::picture::Frame;
use ::level_view::state::{self, Shared};
use agent_proto::picture::PictureCamera;

use super::own::Own;
use super::*;
use crate::play::testing::{Temp, editor};

type Drawn = Arc<Mutex<Vec<([f32; 3], (u32, u32))>>>;

struct Fake {
    device: wgpu::Device,
    drawn: Drawn,
    /// The frame it panics at, counted from 0.
    breaks: Option<usize>,
}

impl Drawing for Fake {
    fn follow(&mut self, _: &state::Wanted) -> bool {
        false
    }

    fn progress(&self, wanted: &state::Wanted) -> Progress {
        Progress { ready: true, shown: Some(wanted.serial), ..Progress::default() }
    }

    fn draw(&mut self, wanted: &state::Wanted) -> Option<Frame> {
        let eye = wanted.pose?.eye;
        let mut drawn = self.drawn.lock().unwrap_or_else(|e| e.into_inner());
        assert_ne!(Some(drawn.len()), self.breaks, "the renderer breaks here, as the test asks");
        drawn.push((eye, wanted.size));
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
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            }),
            size: wanted.size,
            camera: PictureCamera { position: eye, forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0, near: 0.1, far: 10.0 },
        })
    }

    fn let_go(&mut self, _: Instant, _: bool) -> Option<Instant> {
        None
    }
}

fn gpu() -> Option<gfx::GfxContext> {
    gfx::GfxContext::headless().map_err(|why| eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}")).ok()
}

fn own(ctx: &gfx::GfxContext, breaks: Option<usize>) -> (Own, Drawn) {
    let shared = Arc::new(Shared::default());
    let drawn = Drawn::default();
    let fake = Fake { device: ctx.device.clone(), drawn: Arc::clone(&drawn), breaks };
    let desk = Desk::new(Arc::clone(&shared), Box::new(fake));
    (Own::with(ctx.clone(), shared, desk), drawn)
}

fn from(x: f32, size: (u32, u32)) -> Seen {
    Seen { pose: Some(state::Pose { eye: [x, 0.0, 0.0], yaw: 0.0, pitch: 0.0, fov: 70.0 }), eyes: Vec::new(), size }
}

/// Flying through a slow frame and a resize: the picture in hand after each
/// frame is of that frame's camera, and of its pane's shape whatever size it
/// is drawn at.
#[test]
fn flying_shows_each_frames_own_camera_and_no_stretched_one() {
    let Some(ctx) = gpu() else { return };
    let (mut own, drawn) = own(&ctx, None);
    let mut picture = Picture::own();
    let mut now = Instant::now();
    for n in 0..60u32 {
        now += Duration::from_millis(if n == 30 { 400 } else { 16 });
        // A window being dragged wider, and then narrow and tall.
        let pane = match n {
            0..20 => (640, 360),
            20..40 => (640 + 16 * (n - 20), 360),
            _ => (240, 720),
        };
        let seen = own.paced(from(n as f32, pane), now);
        own.frame(seen, true, &mut picture, now);
        let frame = picture.frame().unwrap_or_else(|| panic!("frame {n} was not drawn"));
        assert_eq!(frame.camera.unwrap().position[0], n as f32, "frame {n}");
        assert_eq!(drawn.lock().unwrap().len(), n as usize + 1);
        let tall = frame.width as f32 * pane.1 as f32 / pane.0 as f32;
        assert!((tall - frame.height as f32).abs() <= 2.0, "frame {n}: {}x{} for {pane:?}", frame.width, frame.height);
    }
}

/// A panic in the drawing goes no further: the last picture stays, and the
/// renderer says why it is over.
#[test]
fn a_panic_in_the_drawing_is_caught() {
    let Some(ctx) = gpu() else { return };
    let (mut own, _) = own(&ctx, Some(2));
    let mut picture = Picture::own();
    let mut now = Instant::now();
    for n in 0..4 {
        now += Duration::from_millis(16);
        own.frame(from(n as f32, (64, 32)), true, &mut picture, now);
        assert_eq!(own.broke().is_some(), n >= 2, "frame {n}");
    }
    assert!(own.broke().unwrap().contains("breaks here"));
    assert_eq!(picture.frame().unwrap().camera.unwrap().position[0], 1.0, "the last one it drew");
}

/// The level that broke is said in Problems and drawn again from the start.
#[test]
fn a_level_whose_drawing_broke_is_drawn_again() {
    let Some(ctx) = gpu() else { return };
    let t = Temp::new("level-own-broke");
    let mut app = editor(&t);
    let mut now = Instant::now();
    let (own, _) = own(&ctx, Some(0));
    let mut view = LevelView { enabled: true, lent: Lent(Some(ctx)), ..Default::default() };
    view.renderer = Some(Renderer::drawn_by(own).unwrap());
    view.step(&mut app, Some([64, 32]), now);
    let camera = *app.session.camera();
    view.draw_from(&camera, [64, 32], now);
    now += Duration::from_millis(16);
    view.step(&mut app, Some([64, 32]), now);
    assert!(!view.is_here() && view.trouble().is_some(), "it is let go of, and said");
    app.problems.drawing = view.trouble();
    assert_eq!(app.level_drawing_rows().len(), 1);
    view.step(&mut app, Some([64, 32]), now + BACKOFF);
    assert!(view.is_here(), "another one draws");
    assert_eq!(view.starts, 1);
    view.stop();
}

/// Reading a level takes as long as it takes: nothing the window calls waits
/// for it. The reader here ends only once every frame has been through, so
/// a wait would hold this test for good.
#[test]
fn no_frame_waits_for_a_reader() {
    let Some(ctx) = gpu() else { return };
    let t = Temp::new("level-own-reader");
    let mut app = editor(&t);
    let mut now = Instant::now();
    let (own, drawn) = own(&ctx, None);
    let (done, reads) = mpsc::channel::<()>();
    let files = tempfile::tempdir().unwrap();
    let control = Arc::new(Control::default());
    control.said().connected = true;
    let renderer = Renderer::served(Draws::Here(Box::new(own)), control, Some(Picture::own()), files, move |_, _| {
        let _ = reads.recv();
        Ok(())
    });
    let mut view = LevelView { enabled: true, lent: Lent(Some(ctx)), ..Default::default() };
    view.renderer = Some(renderer.unwrap());
    for n in 0..60 {
        now += Duration::from_millis(16);
        view.step(&mut app, Some([64, 32]), now);
        crate::camera::look(app.session.camera_mut(), 0.01, 0.0);
        let camera = *app.session.camera();
        view.draw_from(&camera, [64, 32], now);
        assert!(drawn.lock().unwrap().len() > n, "frame {n} is drawn");
    }
    done.send(()).unwrap();
    view.stop();
}
