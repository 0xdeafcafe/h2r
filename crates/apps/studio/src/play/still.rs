//! **Take a picture** (Game, F12): the running game's picture as it shows
//! now, kept with the other captures (docs/apps/studio/films.md). It says its
//! level, its tick and where the camera was, as the game's own do.

use std::path::{Path, PathBuf};
use std::time::Instant;

use agent_proto::picture::PictureCamera;

use super::picture::Frame;
use crate::app::App;
use crate::app::films::{Pose, ShotMeta, png_meta, shot_dirs};

/// Why no picture can be taken now.
pub(crate) fn off(app: &App) -> Option<&'static str> {
    let shown = app.pairing.picture.as_ref().is_some_and(|p| p.frame().is_some());
    (!shown).then_some("Play the level first: it takes the running game's picture")
}

/// Keep the picture that shows, and answer where.
pub(crate) fn take(app: &mut App) -> Result<PathBuf, String> {
    let root = app.data_root();
    let map = app.session.map_name().map(str::to_owned);
    let picture = app.pairing.picture.as_mut().ok_or("the game shows no picture")?;
    let frame = picture.snapshot(Instant::now()).ok_or("the game has drawn no picture yet")?;
    let out = keep(frame, map, &root)?;
    app.films.rescan(&root);
    Ok(out)
}

fn keep(frame: &Frame, map: Option<String>, root: &Path) -> Result<PathBuf, String> {
    if frame.rgba.is_empty() {
        return Err("the picture could not be read".into());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?;
    let [dir, _] = shot_dirs(root);
    let out = dir.join(format!("h2-{}.png", now.as_nanos()));
    crate::headless::write_png(&out, &frame.rgba, frame.width, frame.height).map_err(|e| format!("{e:#}"))?;
    let aspect = frame.width as f32 / frame.height.max(1) as f32;
    let camera = frame.camera.as_ref().map(|c| pose(c, aspect));
    let meta = ShotMeta { map, camera, tick: frame.tick, film: None };
    png_meta::write(&out, &meta.texts())?;
    Ok(out)
}

/// The camera as a capture says it: yaw about up from +x, pitch up from
/// level, and the angle across in degrees where the game's is up and down.
fn pose(c: &PictureCamera, aspect: f32) -> Pose {
    let [x, y, z] = c.forward;
    let across = 2.0 * ((c.fov / 2.0).tan() * aspect).atan();
    Pose { position: c.position, yaw: y.atan2(x), pitch: z.clamp(-1.0, 1.0).asin(), fov: across.to_degrees() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::films::read_shot;

    #[test]
    fn a_picture_is_kept_with_its_level_tick_and_camera() {
        let dir = std::env::temp_dir().join(format!("studio-still-{}", std::process::id()));
        let camera = PictureCamera {
            position: [1.0, 2.0, 3.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: std::f32::consts::FRAC_PI_2,
            near: 0.1,
            far: 100.0,
        };
        let frame = Frame {
            camera: Some(camera),
            width: 2,
            height: 2,
            rgba: vec![255; 16],
            number: 1,
            tick: Some(90),
            present: 1,
            rev: 1,
            surface: None,
            own: None,
        };
        let out = keep(&frame, Some("lockout".into()), &dir).unwrap();
        let shot = read_shot(&out, &dir).unwrap();
        assert_eq!((shot.width, shot.height, shot.meta.tick), (2, 2, Some(90)));
        assert_eq!(shot.meta.map.as_deref(), Some("lockout"));
        let at = shot.meta.camera.unwrap();
        assert_eq!(at.position, [1.0, 2.0, 3.0]);
        assert!((at.yaw - std::f32::consts::FRAC_PI_2).abs() < 0.001 && at.pitch.abs() < 0.001);
        assert!((at.fov - 90.0).abs() < 0.01, "a square picture is as wide as it is high");
        let none = Frame { rgba: Vec::new(), ..frame };
        assert!(keep(&none, None, &dir).is_err(), "a picture with no pixels is not kept");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
