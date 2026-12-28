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
        ("Ascension", "ascension", 240),
        ("Coagulation", "coagulation", 183),
        ("Lockout", "lockout", 110),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, map, seconds))| FilmRow {
        path: root.join("films").join(format!("{name} (stand-in).h2film")),
        root: root.clone(),
        id: format!("{map}-stand-in"),
        map: map.into(),
        game_type: Some("Slayer".into()),
        variant: "Team Slayer".into(),
        started_ms: now.saturating_sub(i as u64 * 3_600_000),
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
        ("Opening run", 0, 38),
        ("On the bridge", 102, 148),
        ("Last stand", 192, 224),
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
    player.take_state(serde_json::from_value(json!({
        "id": active.id, "tick": 135 * 30, "length_ticks": active.length_ticks,
        "paused": true, "speed": 1.0, "seeking": false, "camera": "follow", "camera_player": "Kestrel",
    }))?, Instant::now());
    let mut clip = ClipPlay::of(&films.clips[1]);
    clip.sought = true;
    player.clip = Some(clip);
    films.player = player;
    Ok((films, active.path))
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
) -> Result<(Picture, Ring, tempfile::TempDir), String> {
    std::fs::create_dir_all(root).map_err(|why| why.to_string())?;
    let dir = tempfile::Builder::new()
        .prefix("tour-stand-in-frame-")
        .tempdir_in(root)
        .map_err(|why| why.to_string())?;
    let path = dir.path().join("frame.ring");
    let (width, height) = (640, 360);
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
        &scene_rgba(width, height, 0.6),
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
