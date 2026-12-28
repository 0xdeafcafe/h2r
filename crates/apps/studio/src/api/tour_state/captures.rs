use std::{path::Path, sync::Arc, time::Instant};

use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
use serde_json::json;

use crate::{
    app::films::{
        self, Clip, ClipPlay, FilmRow, Films, Phase, Player, PlayerRow, ShotMeta, ShotRow,
    },
    play::picture::Picture,
};

pub(super) fn library(root: &Path) -> Result<(Films, std::path::PathBuf), serde_json::Error> {
    let root = root.join("tour-stand-in");
    let now = films::now_ms();
    let mut films = Films::default();
    films.scanned = true;
    films.roots = vec![root.clone()];
    films.films = [
        ("ascension_1604.h2film", "ascension", 240),
        ("Coagulation (stand-in).h2film", "coagulation", 183),
        ("Lockout (stand-in).h2film", "lockout", 110),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, map, seconds))| FilmRow {
        path: root.join("films").join(name),
        root: root.clone(),
        id: format!("{map}-stand-in"),
        map: map.into(),
        game_type: Some("Slayer".into()),
        variant: "Team Slayer".into(),
        started_ms: local_today_at(now, 16 - i as i64, 4),
        length_ticks: seconds * 30,
        tps: 30,
        players: [
            ("Kestrel", 1, 6),
            ("Comet", 0, 4),
            ("Quartz", 1, 3),
            ("Rook", 0, 1),
        ]
        .into_iter()
        .map(|(name, team, score)| PlayerRow {
            name: name.into(),
            team,
            score,
        })
        .collect(),
        bytes: 2_300_000,
        problem: None,
        retired: None,
    })
    .collect();
    let active = films.films[0].clone();
    films.clips = [
        ("Opening run", 6, 44),
        ("On the bridge", 102, 148),
        ("Last stand", 196, 228),
        ("Opening", 0, 26),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (title, from, to))| {
        let film = &films.films[usize::from(i == 3)];
        films::ClipRow {
            root: root.clone(),
            clip: Clip {
                film: film.id.clone(),
                from_tick: from * 30,
                to_tick: to * 30,
                title: title.into(),
            },
            film_path: Some(film.path.clone()),
            map: film.map.clone(),
            tps: 30,
            problem: None,
        }
    })
    .collect();
    films.shots = ["Bridge", "Tower", "Walkway", "Last stand"]
        .into_iter()
        .map(|name| ShotRow {
            path: root
                .join("screenshots")
                .join(format!("{name} (stand-in).png")),
            root: root.clone(),
            bytes: 12_500,
            taken_ms: now,
            width: 320,
            height: 180,
            meta: ShotMeta {
                map: Some(active.map.clone()),
                film: Some(active.path.display().to_string()),
                ..Default::default()
            },
        })
        .collect();

    for (i, shot) in films.shots.iter().enumerate() {
        let picture = Arc::new(crate::app::map_pack::Picture {
            width: shot.width,
            height: shot.height,
            rgba: scene_rgba(shot.width, shot.height, i as f32 * 1.7),
        });
        films.pictures.put(&shot.path, true, picture.clone());
        films.pictures.put(&shot.path, false, picture);
    }
    let mut player = Player::idle(active.clone(), None);
    player.phase = Phase::Playing;
    let kills = [139, 142, 146, 153, 158, 166, 171, 174, 181, 185, 193, 201, 218, 228]
        .map(|seconds| seconds * u64::from(active.tps));
    player.take_state(serde_json::from_value(json!({
        "id": active.id, "tick": 135 * 30, "length_ticks": active.length_ticks,
        "paused": true, "speed": 1.0, "seeking": false, "camera": "first-person", "camera_player": "Kestrel",
        "kills": kills,
    }))?, Instant::now());
    let mut clip = ClipPlay::of(&films.clips[1]);
    clip.sought = true;
    player.clip = Some(clip);
    films.player = player;
    Ok((films, active.path))
}

/// Keep the recording time on today's local calendar, including daylight
/// saving changes between the time the tour runs and the fixture time.
fn local_today_at(now_ms: u64, hour: i64, minute: i64) -> u64 {
    let now = now_ms / 1000;
    let offset = host_shell::clock::ahead(now);
    let midnight = (now as i64 + offset).div_euclid(86_400) * 86_400;
    let wall_time = midnight + (hour * 60 + minute) * 60;
    let target_offset = host_shell::clock::ahead((wall_time - offset).max(0) as u64);
    (wall_time - target_offset).max(0) as u64 * 1000
}

/// A synthetic scene, `w` by `h`: a sky, a far ridge and a lit ground, so a
/// shot of the film player or the viewer reads as a game's picture.
pub(super) fn scene_rgba(w: u32, h: u32, seed: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let ridge = 0.52 + 0.05 * (u * 9.0 + seed).sin() + 0.03 * (u * 23.0 + seed * 2.0).sin();
            let [r, g, b] = if v < ridge {
                let t = v / ridge;
                [0.36 + 0.30 * t, 0.52 + 0.28 * t, 0.78 + 0.12 * t]
            } else {
                let t = (v - ridge) / (1.0 - ridge);
                let stripe = if (u * 40.0 + t * 12.0).sin() > 0.6 {
                    0.04
                } else {
                    0.0
                };
                [
                    0.34 - 0.16 * t + stripe,
                    0.40 - 0.18 * t + stripe,
                    0.26 - 0.12 * t,
                ]
            };
            out.extend([r, g, b].map(|c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8));
            out.push(255);
        }
    }
    out
}

/// The normal playback reader sees a single frame on the private ring.
pub(super) fn picture(
    root: &Path,
    tick: u64,
    image: Option<&crate::app::map_pack::Picture>,
) -> Result<(Picture, Ring, tempfile::TempDir), String> {
    std::fs::create_dir_all(root).map_err(|why| why.to_string())?;
    let dir = tempfile::Builder::new()
        .prefix("tour-stand-in-frame-")
        .tempdir_in(root)
        .map_err(|why| why.to_string())?;
    let path = dir.path().join("frame.ring");
    let (generated, width, height, rgba);
    if let Some(image) = image {
        (width, height, rgba) = (image.width, image.height, image.rgba.as_slice());
    } else {
        (width, height) = (640, 360);
        generated = scene_rgba(width, height, 0.6);
        rgba = &generated;
    }
    let writer = Ring::create(&path, (width, height)).map_err(|why| why.to_string())?;
    writer.publish(
        SlotMeta {
            camera: None,
            frame: 1,
            tick: Some(tick),
            present: 1,
            time_us: 0,
            width,
            height,
        },
        rgba,
    );
    let reader = Ring::open(&path).map_err(|why| why.to_string())?;
    let opened = Opened {
        id: 1,
        transport: Transport::Ring,
        path: Some(path),
        size: [width, height],
        format: "rgba8".into(),
        fps: 30,
    };
    Ok((
        Picture::with_ring(reader, opened, Instant::now()),
        writer,
        dir,
    ))
}

pub(super) fn drive_frame(
    root: &Path,
    input: &Path,
) -> Result<crate::app::map_pack::Picture, agent_proto::RpcError> {
    use std::io::Read;
    let bad = |why| super::err(super::code::INVALID_PARAMS, why);
    let root = root.canonicalize().map_err(super::failed)?;
    let path = root.join(input).canonicalize().map_err(super::failed)?;
    if !path.starts_with(&root) || path.extension().and_then(|ext| ext.to_str()) != Some("png") {
        return Err(bad("drive_frame must be a PNG in the isolated data root"));
    }
    if !std::fs::metadata(&path).map_err(super::failed)?.is_file() {
        return Err(bad("drive_frame must be a regular file"));
    }
    let file = std::fs::File::open(&path).map_err(super::failed)?;
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut png = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut png)
        .map_err(super::failed)?;
    if png.len() as u64 > LIMIT
        || png.get(..8) != Some(b"\x89PNG\r\n\x1a\n")
        || png.get(12..16) != Some(b"IHDR")
    {
        return Err(bad("drive_frame must be a PNG of at most 8 MiB"));
    }
    let dimension = |offset| {
        png.get(offset..offset + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_be_bytes)
            .unwrap_or_default()
    };
    if [dimension(16), dimension(20)]
        .into_iter()
        .any(|side| !(1..=2048).contains(&side))
    {
        return Err(bad("drive_frame dimensions must be at most 2048 points"));
    }
    let (width, height, rgba) = bitmap_edit::decode_png(&png).map_err(super::failed)?;
    Ok(crate::app::map_pack::Picture {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
#[test]
fn the_drive_frame_reads_only_the_private_png() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let png = bitmap_edit::encode_png(1, 1, &[10, 20, 30, 255]).unwrap();
    std::fs::write(dir.path().join("outside.png"), &png).unwrap();
    std::fs::write(data.join("frame.png"), &png).unwrap();
    let picture = drive_frame(&data, Path::new("frame.png")).unwrap();
    assert_eq!(picture.rgba, [10, 20, 30, 255]);
    assert!(drive_frame(&data, Path::new("../outside.png")).is_err());
}
