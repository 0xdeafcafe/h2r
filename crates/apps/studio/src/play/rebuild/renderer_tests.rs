//! The renderer's rebuild against an invented one: its program is a shell
//! script that puts a real `level-view` socket, served here, where the
//! start asked for one. It answers and publishes as the process does, and
//! draws one shade.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_proto::picture::PictureCamera;
use level_view::picture::{Frame, Pictures};
use level_view::server::Server;
use level_view::state::Shared;
use level_view::wire::State;
use serde_json::{Value, json};

use super::tests::{Rig, script, shade};
use crate::app::rebuild::Part;

const SIZE: (u32, u32) = (4, 2);

struct Renderer {
    socket: PathBuf,
    shared: Arc<Shared>,
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.shared.end();
        let _ = std::fs::remove_file(&self.socket);
    }
}

impl Renderer {
    fn start(ctx: &gfx::GfxContext, rig: &Rig, tag: &str, shade: u8) -> Self {
        // A socket's path is short: a test's own folder may be too long.
        let socket = PathBuf::from("/tmp").join(format!("h2s-{tag}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let shared = Arc::new(Shared::default());
        let pictures = Arc::new(Pictures::new(rig.t.0.join(tag), Some("a test shares no surface".into())));
        Server::new(Arc::clone(&shared), Arc::clone(&pictures)).listen(&socket).unwrap();
        let (ctx, drawing) = (ctx.clone(), Arc::clone(&shared));
        let texture = shaded(&ctx, shade);
        std::thread::spawn(move || {
            let mut rev = 0;
            loop {
                let woken = drawing.wait(rev, Some(Instant::now() + Duration::from_millis(5)));
                if woken.end {
                    return;
                }
                rev = woken.wanted.rev;
                let serial = woken.wanted.serial;
                if woken.wanted.open.is_none() {
                    continue;
                }
                let frame = Frame {
                    seq: serial,
                    serial,
                    texture: texture.clone(),
                    size: SIZE,
                    camera: PictureCamera {
                        position: [0.0; 3],
                        forward: [1.0, 0.0, 0.0],
                        up: [0.0, 0.0, 1.0],
                        fov: 1.0,
                        near: 0.1,
                        far: 100.0,
                    },
                };
                pictures.publish(&ctx, &frame).unwrap();
                drawing.say(serial, |s| {
                    (s.state, s.reading, s.settled) = (State::Ready, false, true);
                    (s.shown, s.frames) = (Some(serial), 1);
                });
            }
        });
        Self { socket, shared }
    }

    fn program(&self) -> String {
        format!("ln -s '{}' \"$2\"\nexec sleep 60\n", self.socket.display())
    }
}

fn shaded(ctx: &gfx::GfxContext, shade: u8) -> wgpu::Texture {
    let size = wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 };
    let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("invented picture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let row = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE.0 * 4), rows_per_image: None };
    ctx.queue.write_texture(texture.as_image_copy(), &[shade; (SIZE.0 * SIZE.1 * 4) as usize], row, size);
    texture
}

/// The level at rest in the game, and drawn by a renderer of shade 40. One
/// of shade 80 is what a build gives. None with no GPU, said as a skip.
fn rig(tag: &str, first: u32) -> Option<(Rig, Renderer, Renderer)> {
    let ctx = match gfx::GfxContext::headless() {
        Ok(ctx) => ctx,
        Err(why) => {
            eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}");
            return None;
        }
    };
    let mut rig = Rig::new(tag, first);
    let old = Renderer::start(&ctx, &rig, &format!("{tag}-a"), 40);
    let new = Renderer::start(&ctx, &rig, &format!("{tag}-b"), 80);
    let program = rig.root().join("target/release/level-view");
    script(&program, &old.program());
    script(&rig.root().join("new-view"), &new.program());
    // Another test's renderers have other sockets.
    rig.app.pairing.level_view.starts = first;
    rig.app.pairing.level_view.program = Some(program);
    rig.app.pairing.level_view.enabled = true;
    rig.until("the renderer's picture", |_, app| app.pairing.level_view.shows(app.session.world_rev()));
    Some((rig, old, new))
}

const BUILDS: &str = r#"echo "$@" > args
echo '   Compiling level-view v0.1.0 (/x)' >&2
rm target/release/level-view && cp new-view target/release/level-view
"#;

#[test]
fn a_rebuilt_renderer_draws_the_level_and_leaves_the_game_alone() {
    let Some((mut rig, _old, new)) = rig("renderer-ok", 7640) else { return };
    let game = rig.play.child.as_ref().map(|c| c.id());
    let camera = *rig.app.session.camera();

    let v = rig.rebuild_with(json!({"target": "renderer"}), BUILDS);
    let r = &v["result"];
    assert_eq!((&v["state"], &v["target"], &r["running"]), (&json!("done"), &json!("renderer"), &json!("new")), "{v}");
    assert_eq!((&r["why"], &r["moment"]), (&Value::Null, &Value::Null), "{v}");
    assert_eq!((shade(&r["before"]), shade(&r["after"])), (40, 80));
    for key in ["build_s", "boot_s", "first_picture_s"] {
        assert!(r[key].is_f64(), "{key}: {v}");
    }
    let args = std::fs::read_to_string(rig.root().join("args")).unwrap();
    assert_eq!(args.trim(), "build -p level-view --bin level-view --profile release --message-format=json");

    assert_eq!(rig.play.child.as_ref().map(|c| c.id()), game, "the same game");
    assert!(rig.play.is_paired() && rig.app.is_dirty());
    assert_eq!(*rig.app.session.camera(), camera);
    assert!(new.shared.wait(0, None).wanted.pose.is_some(), "it was given the camera");
}

/// The old binary draws again, and the answer says why the new one did not.
#[test]
fn a_renderer_that_does_not_start_gives_the_old_one_back() {
    let Some((mut rig, _old, _new)) = rig("renderer-dead", 7660) else { return };
    script(&rig.root().join("new-view"), "exit 3\n");
    let v = rig.rebuild_with(json!({"target": "renderer"}), BUILDS);
    let r = &v["result"];
    assert_eq!((&v["state"], &r["stage"], &r["running"]), (&json!("failed"), &json!("start"), &json!("old")), "{v}");
    let why = r["why"].as_str().unwrap();
    assert!(why.contains("Drawing the level stopped (exit status: 3)") && why.contains("from before the build runs again"), "{why}");
    assert_eq!((shade(&r["before"]), &r["after"]), (40, &Value::Null));
    let kept = rig.root().join("target/release/level-view-before");
    assert_eq!(rig.runs_instead(Part::Renderer), Some(kept.canonicalize().unwrap()));
    assert_eq!(rig.app.rebuild.run_instead(Part::Game), None, "the game's next start is its own");
    assert!(rig.app.pairing.level_view.shows(rig.app.session.world_rev()));
}
