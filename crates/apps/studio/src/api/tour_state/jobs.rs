use std::{path::Path, time::Instant};

use perf_recording::{Frame, Function, Memory, Part, Recording, Tick, costs::Kind};
use serde_json::json;

use crate::{
    App,
    app::{
        extract::{Extract, Written},
        films::{self, Clip, ClipPlay, FilmRow, Films, Phase, Player, PlayerRow, ShotMeta, ShotRow},
        profiler::{Against, Profiler, Shown},
        training::{self, Open, Training},
    },
};

pub(super) fn activity(root: &Path) -> Result<(crate::app::jobs::Jobs, tempfile::TempDir), String> {
    std::fs::create_dir_all(root).map_err(|why| why.to_string())?;
    let logs = tempfile::Builder::new().prefix("tour-stand-in-jobs-").tempdir_in(root)
        .map_err(|why| why.to_string())?;
    let mut tasks = crate::app::jobs::Jobs::default();
    tasks.tour_entry(logs.path(), "import-bitmap", "success", "Stand-in: wrote relay paint")?;
    tasks.tour_entry(logs.path(), "build-level", "running", "Stand-in: making the game, 37%, 4 min left")?;
    tasks.tour_entry(logs.path(), "bake-lightmaps", "failed", "error: Lake temple stand-in ran out of memory at room 14 of 31")?;
    Ok((tasks, logs))
}

const HITCH: u64 = 48_211;

fn recording(name: &str, ended: u64, base: bool) -> Recording {
    let calls = [("update vehicle", 14.2), ("check contacts", 5.8), ("move object", 2.2), ("update player", 1.1)];
    let parts = |items: &[(&str, f64)]| items.iter().map(|&(name, ms)| Part {
        name: name.into(),
        calls: 1,
        ms,
        max_ms: Some(ms),
        ..Default::default()
    }).collect();
    let frames = (48_070..48_270).map(|number| {
        let hitch = !base && matches!(number, 48_097 | 48_160 | HITCH | 48_246);
        let ms = if hitch { 41.8 } else { 14.0 + (number % 5) as f64 * 0.3 };
        Frame {
            number,
            tick: Some(number / 2),
            map: Some("coagulation".into()),
            ms,
            busy_ms: Some(ms),
            phases: [("cpu".into(), ms - 9.8), ("encode".into(), 5.2), ("gpu-wait".into(), 4.6)].into(),
            counts: [("draws".into(), 418), ("triangles".into(), 1_904_212)].into(),
            sim: Some(Tick {
                ticks: 1,
                ms: if hitch { 28.4 } else { 6.5 },
                systems: if hitch { parts(&[("physics", 21.6), ("objects", 3.8), ("players", 1.6)]) } else { parts(&[("physics", 3.0)]) },
                calls: if hitch { parts(&calls) } else { Vec::new() },
                faults: if hitch { 32 } else { 0 },
                ..Default::default()
            }),
            ..Default::default()
        }
    }).collect();
    Recording {
        name: name.into(),
        ended,
        build: Some("Tour stand-in".into()),
        frames,
        functions: calls.iter().zip([32, 21, 12, 5]).map(|(&(name, _), samples)| Function {
            name: name.into(), samples,
        }).collect(),
        samples: 70,
        memory: vec![Memory { at_ms: 0.0, bytes: 2_100_000_000, peak: 2_300_000_000 }],
        census: [("draws".into(), 418.0), ("triangles".into(), 1_904_212.0)].into(),
        ..Default::default()
    }
}

pub(super) fn profiler() -> Profiler {
    let mut profile = Profiler::default();
    let base = profile.files.add(recording("Base (stand-in)", 1, true));
    let active = profile.files.add(recording("Coagulation (stand-in)", 2, false));
    profile.show(Shown::Kept(active));
    profile.hold_against(Against::Kept(base));
    profile.kind = Some(Kind::System);
    profile.hold(true);
    profile.pick(Some(HITCH));
    profile
}

pub(super) fn training(root: &Path) -> Training {
    use sim_bench::{clanker::{Run, Scored, Setup, Step}, config::BotParams};
    let setup = Setup {
        maps: vec!["lockout".into()],
        rounds: 12,
        steps: 24,
        ..Default::default()
    };
    let id = "lockout-pairs-stand-in";
    let mut run = Run::new("Lockout pairs (stand-in)", setup.clone(), &BotParams::default(), 1);
    run.steps = (1..=24).map(|n| {
        let reward = 0.25 + 0.46 * (1.0 - (-(n as f64) / 8.0).exp());
        let params = run.now.clone();
        let start = Scored {
            id: format!("s{n}-t0"),
            params: params.clone(),
            reward,
            within: Some(0.06),
            seeds: 12,
            planned: 12,
            win: 0.67,
            mine: [("kills".into(), 7.3), ("deaths".into(), 6.1), ("accuracy".into(), 0.43)].into(),
            theirs: [("kills".into(), 6.1), ("deaths".into(), 7.3), ("accuracy".into(), 0.41)].into(),
            ..Default::default()
        };
        let attempt = Scored { id: format!("s{n}-t1"), reward: reward - 0.08, ..start.clone() };
        Step { n, start, tries: vec![attempt], params, width: run.width, ..Default::default() }
    }).collect();
    let open = Open { id: id.into(), dir: root.join(id), run };
    let row = training::Kept {
        id: id.into(),
        name: open.run.name.clone(),
        made: open.run.made,
        steps: open.run.steps.len(),
        of: setup.steps,
        reward: open.run.steps.last().map(|s| s.start.reward),
    };
    let model = training::Model::of(&open, &open.run.steps[19], "Cobalt (stand-in)", 1)
        .expect("the fixture name fits");
    Training::tour_result(setup, open, row, model, 20)
}

pub(super) fn extract(app: &App) -> Extract {
    use crate::app::extract::Kind;
    let items = app.extract_candidates();
    let first = |kind, name: &str| items.iter().find(|i| i.kind == kind && i.name.ends_with(name))
        .or_else(|| items.iter().find(|i| i.kind == kind));
    let selected: Vec<_> = [
        first(Kind::Model, "warthog"),
        first(Kind::Sound, "warthog_engine"),
        first(Kind::Bitmap, "warthog_body"),
        items.iter().filter(|i| i.kind == Kind::Sound).nth(1),
        items.iter().filter(|i| i.kind == Kind::Bitmap).nth(1),
    ].into_iter().flatten().collect();
    let out = app.data_root().join("tour-stand-in").join("Extract").join("Coagulation");
    let mut extract = Extract::default();
    extract.picked = selected.iter().map(|i| i.tag).collect();
    extract.picked.dedup();
    extract.out = out.display().to_string();
    let results = [
        (Kind::Model, "warthog", &["glb", "bin", "png", "json", "obj", "mtl", "physics.glb", "collision.glb"][..]),
        (Kind::Sound, "warthog_engine", &["wav", "json"][..]),
        (Kind::Sound, "warthog_idle", &["wav", "json"][..]),
        (Kind::Bitmap, "warthog_body", &["png"][..]),
        (Kind::Bitmap, "metal_detail", &["png"][..]),
    ].into_iter().enumerate().map(|(i, (kind, name, extensions))| Written {
        id: selected.get(i).map_or_else(|| format!("tour-stand-in:{name}"), |item| item.id.clone()),
        kind,
        files: extensions.iter().map(|ext| out.join(format!("{name}.{ext}"))).collect(),
        notes: Vec::new(),
        error: None,
    }).collect();
    extract.remember_run(out, results);
    extract
}

pub(super) fn captures(root: &Path) -> Result<(Films, std::path::PathBuf), serde_json::Error> {
    let root = root.join("tour-stand-in");
    let now = films::now_ms();
    let mut films = Films::default();
    films.scanned = true;
    films.roots = vec![root.clone()];
    films.films = [
        ("Ascension", "ascension", 240),
        ("Coagulation", "coagulation", 183),
        ("Lockout", "lockout", 110),
    ].into_iter().enumerate().map(|(i, (name, map, seconds))| FilmRow {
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
            ("Kestrel", 1, 6), ("Comet", 0, 4), ("Quartz", 1, 3), ("Rook", 0, 1),
        ].into_iter().map(|(name, team, score)| PlayerRow { name: name.into(), team, score }).collect(),
        bytes: 2_300_000,
        problem: None,
        retired: None,
    }).collect();
    let active = films.films[0].clone();
    films.clips = [
        ("Opening run", 0, 38), ("On the bridge", 102, 148),
        ("Last stand", 192, 224), ("Opening", 0, 26),
    ].into_iter().enumerate().map(|(i, (title, from, to))| {
        let film = &films.films[usize::from(i == 3)];
        films::ClipRow {
            root: root.clone(),
            clip: Clip { film: film.id.clone(), from_tick: from * 30, to_tick: to * 30, title: title.into() },
            film_path: Some(film.path.clone()),
            map: film.map.clone(),
            tps: 30,
            problem: None,
        }
    }).collect();
    films.shots = ["Bridge", "Tower", "Walkway", "Last stand"].into_iter().map(|name| ShotRow {
        path: root.join("screenshots").join(format!("{name} (stand-in).png")),
        root: root.clone(),
        bytes: 12_500,
        taken_ms: now,
        width: 320,
        height: 180,
        meta: ShotMeta { map: Some(active.map.clone()), film: Some(active.path.display().to_string()), ..Default::default() },
    }).collect();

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_stand_in_recording_has_a_base_and_a_hitch() {
        let profile = profiler();
        assert_eq!(profile.showing().unwrap().frames.len(), 200);
        assert!(profile.files.entry(&profile.against_id().unwrap()).unwrap().head.name.starts_with("Base"));
        assert_eq!(profile.picked, Some(HITCH));
    }

    #[test]
    fn training_result_contains_the_kept_step_and_curve() {
        let training = training(Path::new("tour-stand-in"));
        assert_eq!(training.state, training::State::Done);
        assert_eq!(training.open.unwrap().run.steps.len(), 24);
        assert_eq!(training.step, Some(20));
    }
}
