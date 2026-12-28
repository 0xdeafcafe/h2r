use std::path::Path;

use perf_recording::{Frame, Function, Memory, Part, Recording, Tick, costs::Kind};
use serde_json::json;

use crate::{
    App,
    app::{
        extract::{Extract, Written},
        profiler::{Against, Profiler, Shown},
        training::{self, Open, Training},
    },
};

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum JobState {
    Running,
    Failed,
    Overflow,
}

pub(super) fn activity(
    root: &Path,
    focus: Option<JobState>,
) -> Result<(crate::app::jobs::Jobs, tempfile::TempDir), String> {
    std::fs::create_dir_all(root).map_err(|why| why.to_string())?;
    let logs = tempfile::Builder::new()
        .prefix("tour-stand-in-jobs-")
        .tempdir_in(root)
        .map_err(|why| why.to_string())?;
    let mut tasks = crate::app::jobs::Jobs::default();
    if focus.is_none() {
        tasks.tour_entry(
            logs.path(),
            "import-bitmap",
            "success",
            "Stand-in: wrote relay paint",
            None,
        )?;
    }
    if matches!(focus, None | Some(JobState::Running)) {
        tasks.tour_entry(
            logs.path(),
            "build-level",
            "running",
            "Stand-in: making the game, 4 min left",
            Some(if focus.is_none() { 0.37 } else { 0.71 }),
        )?;
    }
    if matches!(focus, None | Some(JobState::Failed)) {
        tasks.tour_entry(
            logs.path(),
            "bake-lightmaps",
            "failed",
            "error: Lake temple stand-in ran out of memory at room 14 of 31",
            None,
        )?;
    }
    if focus == Some(JobState::Overflow) {
        for room in 1..=16 {
            tasks.tour_entry(
                logs.path(),
                "bake-lightmaps",
                "failed",
                &format!("error: Room {room} (stand-in) has no lightmap"),
                None,
            )?;
        }
    }
    Ok((tasks, logs))
}

#[cfg(test)]
#[test]
fn home_job_poses_supply_only_the_requested_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (running, _files) = activity(dir.path(), Some(JobState::Running)).unwrap();
    let (id, _, _, _) = running.running().next().unwrap();
    assert_eq!(running.tour_progress(id), Some(0.71));
    assert!(running.failed().is_empty());
    let (overflow, _files) = activity(dir.path(), Some(JobState::Overflow)).unwrap();
    assert_eq!(overflow.failed().len(), 16);
}

const HISTORY: &str = "studio-tour-history";

/// A pair of local stand-in pictures for the Evening light entry.
pub(crate) fn history_pictures(key: &str) -> Option<crate::app::past::Sides> {
    use crate::app::map_pack::Picture;
    if !super::CAPTURE.get().history || key != "change:studio-tour-history/c-0005" {
        return None;
    }
    let picture = |seed| {
        let (width, height) = (640, 360);
        std::sync::Arc::new(Picture {
            width,
            height,
            rgba: super::captures::scene_rgba(width, height, seed),
        })
    };
    Some(crate::app::past::Sides::Pictures {
        before: Some(picture(0.0)),
        after: Some(picture(1.0)),
        pixels: false,
        moved: Vec::new(),
    })
}

pub(super) fn add_history(
    app: &mut App,
    history: &mut Option<std::path::PathBuf>,
) -> Result<(), agent_proto::RpcError> {
    if history.is_some() {
        return Ok(());
    }
    let root = app.data_root();
    let package = root.join(::workspace::PACKAGES_DIR).join(HISTORY);
    if package.exists() {
        return Err(super::err(
            studio_proto::code::REFUSED,
            "The slot for the tour's History package is already occupied",
        ));
    }
    crate::app::package_doc::new(&root, HISTORY, "Tour history (stand-in)")
        .map_err(super::failed)?;
    *history = Some(package.clone());
    use ::workspace::journal::{self, FieldRow, Note, Row};
    let now = crate::app::dates::now_ms() / 1000;
    for (days, name, by, before, after) in [
        (5, "Start the relay", "owner", 6.0, 7.0),
        (4, "Blue base lights moved", "agent:tour-stand-in", 7.0, 8.0),
        (3, "Larger aim marker", "owner", 8.0, 9.0),
        (1, "New starts on the beach", "owner", 9.0, 10.0),
    ] {
        let row = Row::Field(FieldRow {
            patch: "patches/tour-stand-in.yaml".into(),
            key: "wrld:tour_stand_in/canyon".into(),
            field: "sun_elevation".into(),
            maps: Default::default(),
            disc: None,
            before: Some(serde_yaml_ng::Value::from(before)),
            after: Some(serde_yaml_ng::Value::from(after)),
        });
        let at = journal::utc(now.saturating_sub(days * 86_400));
        let note = Note {
            name: Some(name.into()),
            ..Default::default()
        };
        journal::record(&package, by, &at, note, vec![row]).map_err(super::failed)?;
    }
    let rows = [
        ("time_of_day", 12.0, 18.67),
        ("sun_elevation", 62.0, 8.0),
        ("light_strength", 1.0, 0.65),
        ("haze", 0.12, 0.28),
    ]
    .into_iter()
    .map(|(field, before, after)| {
        Row::Field(FieldRow {
            patch: "patches/tour-stand-in.yaml".into(),
            key: "wrld:tour_stand_in/canyon".into(),
            field: field.into(),
            maps: Default::default(),
            disc: None,
            before: Some(serde_yaml_ng::Value::from(before)),
            after: Some(serde_yaml_ng::Value::from(after)),
        })
    })
    .collect();
    let note = Note {
        name: Some("Evening light over the canyon".into()),
        ..Default::default()
    };
    journal::record(&package, "owner", &journal::now(), note, rows).map_err(super::failed)?;
    app.packages_changed();
    Ok(())
}

pub(super) fn remove_history(
    app: &mut App,
    history: &mut Option<std::path::PathBuf>,
) -> Result<(), agent_proto::RpcError> {
    if let Some(path) = history.as_ref() {
        std::fs::remove_dir_all(path)
            .or_else(|why| {
                if why.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(why)
                }
            })
            .map_err(super::failed)?;
        *history = None;
        app.packages_changed();
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn history_pictures_belong_to_one_isolated_entry() {
    assert!(history_pictures("change:studio-tour-history/c-0005").is_none());
    let _scope = super::Restore(super::CAPTURE.replace(super::Pose {
        history: true,
        ..super::Pose::default()
    }));
    assert!(history_pictures("change:studio-tour-history/c-0004").is_none());
    let Some(crate::app::past::Sides::Pictures {
        before: Some(before),
        after: Some(after),
        ..
    }) = history_pictures("change:studio-tour-history/c-0005")
    else {
        panic!("missing comparison")
    };
    assert_ne!(before.rgba, after.rgba);
}

const HITCH: u64 = 48_211;

fn recording(name: &str, ended: u64, base: bool) -> Recording {
    let calls = [
        ("update vehicle", 14.2),
        ("check contacts", 5.8),
        ("move object", 2.2),
        ("update player", 1.1),
    ];
    let parts = |items: &[(&str, f64)]| {
        items
            .iter()
            .map(|&(name, ms)| Part {
                name: name.into(),
                calls: 1,
                ms,
                max_ms: Some(ms),
                ..Default::default()
            })
            .collect()
    };
    let frames = (48_070..48_270)
        .map(|number| {
            let hitch = !base && matches!(number, 48_097 | 48_160 | HITCH | 48_246);
            let ms = if hitch {
                41.8
            } else {
                14.0 + (number % 5) as f64 * 0.3
            };
            Frame {
                number,
                tick: Some(number / 2),
                map: Some("coagulation".into()),
                ms,
                busy_ms: Some(ms),
                phases: [
                    ("cpu".into(), ms - 9.8),
                    ("encode".into(), 5.2),
                    ("gpu-wait".into(), 4.6),
                ]
                .into(),
                counts: [("draws".into(), 418), ("triangles".into(), 1_904_212)].into(),
                sim: Some(Tick {
                    ticks: 1,
                    ms: if hitch { 28.4 } else { 6.5 },
                    systems: if hitch {
                        parts(&[("physics", 21.6), ("objects", 3.8), ("players", 1.6)])
                    } else {
                        parts(&[("physics", 3.0)])
                    },
                    calls: if hitch { parts(&calls) } else { Vec::new() },
                    faults: if hitch { 32 } else { 0 },
                    ..Default::default()
                }),
                ..Default::default()
            }
        })
        .collect();
    Recording {
        name: name.into(),
        ended,
        build: Some("Tour stand-in".into()),
        frames,
        functions: calls
            .iter()
            .zip([32, 21, 12, 5])
            .map(|(&(name, _), samples)| Function {
                name: name.into(),
                samples,
            })
            .collect(),
        samples: 70,
        memory: vec![Memory {
            at_ms: 0.0,
            bytes: 2_100_000_000,
            peak: 2_300_000_000,
        }],
        census: [("draws".into(), 418.0), ("triangles".into(), 1_904_212.0)].into(),
        ..Default::default()
    }
}

pub(super) fn profiler() -> Profiler {
    let mut profile = Profiler::default();
    let base = profile.files.add(recording("Base (stand-in)", 1, true));
    let active = profile
        .files
        .add(recording("Coagulation (stand-in)", 2, false));
    profile.show(Shown::Kept(active));
    profile.hold_against(Against::Kept(base));
    profile.kind = Some(Kind::System);
    profile.hold(true);
    profile.pick(Some(HITCH));
    profile
}

pub(super) fn training(root: &Path) -> Result<(Training, tempfile::TempDir), String> {
    use sim_bench::spatial::{Event, FILE_NAME, Header, Place, SAMPLE_EVERY, Trace};
    std::fs::create_dir_all(root).map_err(|why| why.to_string())?;
    let files = tempfile::Builder::new()
        .prefix("tour-stand-in-training-")
        .tempdir_in(root)
        .map_err(|why| why.to_string())?;
    let dirs = training::Dirs {
        runs: files.path().join("runs"),
        models: files.path().join("models"),
    };
    use sim_bench::{
        clanker::{Run, Scored, Setup, Step},
        config::BotParams,
    };
    let setup = Setup {
        maps: vec!["lockout".into()],
        rounds: 12,
        steps: 24,
        ..Default::default()
    };
    let id = "lockout-pairs-stand-in";
    let mut run = Run::new(
        "Lockout pairs (stand-in)",
        setup.clone(),
        &BotParams::default(),
        1,
    );
    run.steps = (1..=24)
        .map(|n| {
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
                mine: [
                    ("kills".into(), 7.3),
                    ("deaths".into(), 6.1),
                    ("accuracy".into(), 0.43),
                ]
                .into(),
                theirs: [
                    ("kills".into(), 6.1),
                    ("deaths".into(), 7.3),
                    ("accuracy".into(), 0.41),
                ]
                .into(),
                ..Default::default()
            };
            let attempt = Scored {
                id: format!("s{n}-t1"),
                reward: reward - 0.08,
                ..start.clone()
            };
            Step {
                n,
                start,
                tries: vec![attempt],
                params,
                width: run.width,
                ..Default::default()
            }
        })
        .collect();
    let dir = dirs.runs.join(id);
    let mut watching = None;
    for seed in 1..=4 {
        let round = format!("lockout-s{seed}");
        let at = dir.join("step-20/s20-t0/results/runs").join(&round);
        std::fs::create_dir_all(&at).map_err(|why| why.to_string())?;
        let report = json!({
            "format": sim_bench::metrics::FORMAT, "match": {"stand_in":true,"map":"lockout","seed":seed},
            "result": {"end":"game_over","winner":null}, "ticks": 3_600,
            "game_seconds": 120.0, "wall": sim_bench::metrics::Wall::default(),
            "players": [], "kills": [], "nav": "missing", "notes": ["Tour stand-in"],
        });
        std::fs::write(at.join("report.json"), report.to_string())
            .map_err(|why| why.to_string())?;
        let trace = Trace {
            header: Header {
                map: "lockout".into(),
                game_type: "Slayer".into(),
                seed,
                team_play: true,
                end_tick: 3_600,
                ..Default::default()
            },
            events: (0..=3_600)
                .step_by(SAMPLE_EVERY as usize)
                .flat_map(|tick| {
                    (0..4).map(move |player| {
                        let motion = tick as f32 * 0.008 + f32::from(player);
                        Event::Sample {
                            tick,
                            player,
                            at: Place {
                                pos: [motion.sin() * 4.0, motion.cos() * 4.0, 1.0],
                                poly: None,
                            },
                            yaw: motion,
                            pitch: 0.0,
                        }
                    })
                })
                .collect(),
        };
        trace.write(&at.join(FILE_NAME))?;
        run.steps[19].start.played.push(round.clone());
        if watching.is_none() {
            let mut shown = training::Watching::of(20, &round, &setup, &trace);
            shown.playing = false;
            shown.at = 12.0;
            watching = Some(shown);
        }
    }
    let text = serde_json::to_string(&run).map_err(|why| why.to_string())?;
    std::fs::write(dir.join("run.json"), text).map_err(|why| why.to_string())?;
    let open = Open {
        id: id.into(),
        dir,
        run,
    };
    let row = training::Kept {
        id: id.into(),
        name: open.run.name.clone(),
        made: open.run.made,
        steps: open.run.steps.len(),
        of: setup.steps,
        reward: open.run.steps.last().map(|s| s.start.reward),
    };
    let mut model = training::Model::of(&open, &open.run.steps[19], "Cobalt (stand-in)", 1)?;
    model.id = model.save(&dirs.models)?;
    let mut training = Training::tour_result(setup, open, row, model, 20, dirs);
    training.watching = watching;
    Ok((training, files))
}

pub(super) fn extract(app: &mut App) -> Extract {
    use crate::app::extract::{Kind, Options};
    let items = app.extract_candidates();
    let selected = [
        r"vehi:objects\vehicles\warthog\warthog",
        r"bitm:objects\vehicles\warthog\bitmaps\warthog_standard",
        r"bitm:objects\vehicles\warthog\bitmaps\tires",
        r"snd!:sound\vehicles\warthog\new_warthog_left\track1\loop",
        r"snd!:sound\vehicles\warthog\new_warthog_left\track1\in",
    ]
    .into_iter()
    .filter_map(|id| items.iter().find(|item| item.id.eq_ignore_ascii_case(id)));
    let out = app
        .data_root()
        .join("tour-stand-in")
        .join("Extract")
        .join("Coagulation");
    let mut extract = Extract::default();
    extract.query = "warthog".into();
    extract.picked = selected.clone().map(|item| item.tag).collect();
    extract.show_written = Some(extract.picked.clone());
    extract.out = out.display().to_string();
    extract.options = Options {
        materials: false,
        collision: true,
        physics: true,
        dds: true,
        ..Options::default()
    };
    // The tour uses the writer's plan for the result, without running a job.
    let results: Vec<Written> = selected
        .map(|item| {
            let plan = app.extract_plan_item(item, &out, &extract.options);
            let mut notes = plan.notes;
            let error = if plan.files.is_empty() && !notes.is_empty() {
                Some(notes.remove(0))
            } else {
                None
            };
            Written {
                id: plan.item.id,
                kind: plan.item.kind,
                files: plan.files,
                notes,
                error,
            }
        })
        .collect();
    let highlight = results
        .iter()
        .find(|row| row.kind == Kind::Model)
        .and_then(|row| row.files.first())
        .cloned();
    extract.remember_run(out, results);
    extract.selected_output = highlight;
    extract
}

pub(super) fn pick_output(
    extract: &mut Extract,
    name: Option<&str>,
) -> Result<(), agent_proto::RpcError> {
    let Some(name) = name else { return Ok(()) };
    let mut matches = extract
        .last
        .iter()
        .flat_map(|row| &row.files)
        .filter(|file| file.file_name().and_then(|leaf| leaf.to_str()) == Some(name));
    let path = matches.next().filter(|_| matches.next().is_none());
    let Some(path) = path else {
        return Err(super::err(
            super::code::INVALID_PARAMS,
            "Choose one written file by its unique name",
        ));
    };
    extract.selected_output = Some(path.clone());
    Ok(())
}

#[cfg(test)]
#[test]
fn the_written_view_picks_an_existing_file_only() {
    use crate::app::extract::Kind;
    let mut written = Extract::default();
    written.last.push(Written {
        id: "vehi:example".into(),
        kind: Kind::Model,
        files: vec!["out/warthog.glb".into()],
        notes: Vec::new(),
        error: None,
    });
    pick_output(&mut written, Some("warthog.glb")).unwrap();
    let picked = written.selected_output.clone().unwrap();
    assert!(picked.ends_with("warthog.glb"));
    assert!(pick_output(&mut written, Some("missing.glb")).is_err());
    assert_eq!(written.selected_output, Some(picked));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_tour_keeps_the_search_when_the_map_has_no_warthog_tags() {
        let extract = extract(&mut App::new());
        assert_eq!(extract.query, "warthog");
        assert!(extract.picked.is_empty());
        assert!(extract.last.is_empty());
        assert!(extract.selected_output.is_none());
    }

    #[test]
    fn selected_stand_in_recording_has_a_base_and_a_hitch() {
        let profile = profiler();
        assert_eq!(profile.showing().unwrap().frames.len(), 200);
        assert!(
            profile
                .files
                .entry(&profile.against_id().unwrap())
                .unwrap()
                .head
                .name
                .starts_with("Base")
        );
        assert_eq!(profile.picked, Some(HITCH));
    }

    #[test]
    fn training_result_contains_the_kept_step_and_curve() {
        let root = tempfile::tempdir().unwrap();
        let (training, _files) = training(root.path()).unwrap();
        assert_eq!(training.state, training::State::Done);
        assert_eq!(training.rounds(20).len(), 4);
        assert_eq!(training.watching.as_ref().unwrap().step, 20);
        assert_eq!(training.open.unwrap().run.steps.len(), 24);
        assert_eq!(training.step, Some(20));
    }
}
