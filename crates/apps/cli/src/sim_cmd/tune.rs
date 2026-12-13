//! `h2 sim sweep` with `target = "bot"`: Clanker parameters tuned by arm
//! swaps (docs/live/sim-bench/sim-parallel.md, "Tuning Clanker parameters").
//! The pure parts (candidates, seeds, batch files, scoring, stage
//! selection, the checks) are `sim_bench::tune`; this plays the batches.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use sim_bench::config::BotParams;
use sim_bench::sweep::SweepConfig;
use sim_bench::tune as t;

/// What a batch needs to be scored: how many (map, seed) pairs it plans.
struct Planned {
    file: PathBuf,
    dir: PathBuf,
    pairs: usize,
}

/// The scoring settings every stage shares.
struct Rules {
    kd_weight: f64,
    max_stuck_s: f64,
}

/// Plays `p`'s batch as `h2 sim batch`, then scores candidate `c` from its
/// results directory. A candidate with a planned pair missing (or no score)
/// gets its batch played once more before it is scored as it stands.
fn play(c: &t::BotCandidate, p: &Planned, rules: &Rules, pass: &[String]) -> Result<Option<t::BotScore>> {
    let mut last = None;
    for attempt in 0..2 {
        let status = Command::new(std::env::current_exe()?)
            .args(["sim".to_string(), "batch".into(), p.file.display().to_string()])
            .args(pass)
            .stdin(Stdio::null())
            .status()
            .context("starting h2 sim batch")?;
        if !status.success() {
            eprintln!("{}: the batch exited {status}", c.id);
        }
        last = super::compare_dir(&p.dir)
            .ok()
            .and_then(|cmp| t::score(c, rules.kd_weight, rules.max_stuck_s, p.pairs, &cmp));
        if last.as_ref().is_some_and(|s| s.pairs >= p.pairs) {
            break;
        }
        if attempt == 0 {
            eprintln!("{}: missing legs; playing the batch once more", c.id);
        }
    }
    Ok(last)
}

/// Writes candidate `c`'s batch into `dir` and counts its planned pairs.
fn write_batch(
    orig: &sim_bench::config::BatchConfig,
    orig_dir: &Path,
    base: &BotParams,
    c: &t::BotCandidate,
    seeds: &[u64],
    maps: Option<&[String]>,
    dir: PathBuf,
) -> Result<Planned> {
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("batch.toml");
    std::fs::write(
        &file,
        toml::to_string(&t::candidate_batch(orig, orig_dir, base, c, seeds, maps))?,
    )?;
    let runs = sim_bench::config::load_batch(&file)
        .map_err(|e| anyhow::anyhow!("{}:\n{e}", file.display()))?
        .runs
        .len();
    Ok(Planned {
        file,
        dir,
        pairs: runs / 2,
    })
}

fn show(sc: &t::BotScore) {
    println!(
        "  pairs {}/{} win {:.3} score {:+.3} lower {}{}",
        sc.pairs,
        sc.planned,
        sc.win,
        sc.score,
        sc.lower.map_or("-".to_string(), |l| format!("{l:+.3}")),
        sc.rejected.as_ref().map_or(String::new(), |w| format!(" EXCLUDED: {w}"))
    );
}

/// Writes `sweep.json`, `.csv`, `.md` and `best-params.toml` (the promoted
/// finalist, else the original baseline), and prints the summary.
fn finish(s: &t::BotSweep, result: &t::BotResult, out_params: Option<PathBuf>) -> Result<()> {
    std::fs::write(s.out.join("sweep.json"), serde_json::to_string_pretty(result)?)?;
    std::fs::write(s.out.join("sweep.csv"), t::csv(result))?;
    let md = t::markdown(result, 20);
    std::fs::write(s.out.join("sweep.md"), &md)?;
    let params = t::params_toml(&result.best).map_err(anyhow::Error::msg)?;
    let best = s.out.join("best-params.toml");
    std::fs::write(&best, &params)?;
    if let Some(p) = out_params {
        std::fs::write(&p, &params).with_context(|| p.display().to_string())?;
        println!(
            "{} params: {}",
            if result.promoted { "promoted" } else { "original baseline (not promoted)" },
            p.display()
        );
    }
    print!("\n{md}");
    println!("\n{}\n{}", s.out.join("sweep.json").display(), best.display());
    Ok(())
}

/// The staged sweep: the A/A check, the screening stages over the search
/// maps, then the finalist against the original baseline on the
/// confirmation maps. Only a passing confirmation writes new params.
pub(super) fn sweep_bot(
    file: &Path,
    config: SweepConfig,
    dry: bool,
    pass: &[String],
    out_params: Option<PathBuf>,
) -> Result<()> {
    let s = t::plan_bot(config, file.parent().unwrap_or(Path::new(".")))
        .map_err(|e| anyhow::anyhow!("{}:\n{e}", file.display()))?;
    let checked = sim_bench::config::load_batch(&s.batch)
        .map_err(|e| anyhow::anyhow!("{}:\n{e}", s.batch.display()))?;
    anyhow::ensure!(
        !checked.runs.is_empty(),
        "{}: the batch has no runs",
        s.batch.display()
    );
    let orig = sim_bench::sweep::read_batch_config(&s.batch).map_err(anyhow::Error::msg)?;
    t::check_confirm_maps(&orig.maps, &s.confirm_maps)
        .map_err(|e| anyhow::anyhow!("{}:\n{e}", file.display()))?;
    let orig_dir = s.batch.parent().unwrap_or(Path::new(".")).to_path_buf();
    std::fs::create_dir_all(&s.out)?;
    let search_maps = orig.maps.len().max(1);
    let plan = s.seed_plan(search_maps);
    let rules = Rules {
        kd_weight: s.kd_weight,
        max_stuck_s: s.max_stuck_s,
    };
    let base_key = t::key(&s.base);

    // Stage 0 first: its batch also tells how many match pairs a (map, seed) is.
    let aa_c = s.aa_candidate();
    let aa = write_batch(
        &orig,
        &orig_dir,
        &s.base,
        &aa_c,
        &plan.aa,
        None,
        t::dir_of(&s.out, 0, &aa_c.id),
    )?;
    let per_seed_map = (aa.pairs / (plan.aa.len() * search_maps)).max(1);
    let planned = s.planned_matches(search_maps, per_seed_map);
    println!(
        "bot sweep {} (staged, win_kd): {} candidates, {planned} matches planned (both legs, before retries), into {}",
        file.display(),
        s.candidates.len(),
        s.out.display()
    );
    println!(
        "  A/A {} pairs; stages {:?} pairs keeping {:?}; confirmation {} pairs on {}",
        plan.aa.len() * search_maps * per_seed_map,
        s.stage_seeds,
        s.stage_keep,
        s.confirm_seeds,
        s.confirm_maps.join(", ")
    );
    if dry {
        for c in &s.candidates {
            let w = write_batch(
                &orig,
                &orig_dir,
                &s.base,
                c,
                &plan.stages[0],
                None,
                t::dir_of(&s.out, 1, &c.id),
            )?;
            println!("{} {} ({} pairs): {}", c.id, c.key, w.pairs, w.file.display());
        }
        println!("\n(--dry-run: later stages depend on the earlier results)");
        return Ok(());
    }

    let mut rounds: Vec<t::Round> = Vec::new();
    let mut finalist: Option<t::BotCandidate> = None;
    let mut confirmation = None;
    let mut reason = None;

    // Stage 0: A/A.
    println!("\nstage 0, A/A: the baseline against itself, seeds {:?}", plan.aa);
    let aa_score = play(&aa_c, &aa, &rules, pass)?;
    let mut failure = match &aa_score {
        Some(sc) => {
            show(sc);
            t::aa_check(sc).err()
        }
        None => Some("A/A: no result".to_string()),
    };
    rounds.push(t::Round {
        round: 0,
        seeds: plan.aa.clone(),
        base_key: base_key.clone(),
        base: s.base.clone(),
        winner: None,
        kept: Vec::new(),
        candidates: aa_score.into_iter().collect(),
        missing: Vec::new(),
    });

    // Stages 1..: each surviving candidate against the original baseline.
    let mut alive: Vec<t::BotCandidate> = s.candidates.clone();
    if failure.is_none() {
        for stage in 1..=s.stages() {
            let seeds = plan.stages[stage - 1].clone();
            println!(
                "\nstage {stage}: {} candidates against {}, seeds {seeds:?}",
                alive.len(),
                if base_key.is_empty() { "the batch's arm A" } else { base_key.as_str() }
            );
            let mut scored = Vec::new();
            let mut missing = Vec::new();
            for c in &alive {
                println!("{} {}", c.id, c.key);
                let w = write_batch(
                    &orig,
                    &orig_dir,
                    &s.base,
                    c,
                    &seeds,
                    None,
                    t::dir_of(&s.out, stage, &c.id),
                )?;
                match play(c, &w, &rules, pass)? {
                    Some(sc) => {
                        show(&sc);
                        scored.push(sc);
                    }
                    None => missing.push(c.id.clone()),
                }
            }
            t::rank(&mut scored);
            let kept = t::kept(&scored, s.stage_keep[stage - 1]);
            alive.retain(|c| kept.contains(&c.id));
            println!("stage {stage} keeps: {}", kept.join(", "));
            rounds.push(t::Round {
                round: stage,
                seeds,
                base_key: base_key.clone(),
                base: s.base.clone(),
                winner: kept.first().cloned(),
                kept,
                candidates: scored,
                missing,
            });
            if alive.is_empty() {
                reason = Some("no candidate completed every planned pair".to_string());
                break;
            }
        }
        // The finalist: the last stage's best by paired mean.
        if let Some(last) = rounds.last().filter(|r| r.round >= s.stages()) {
            finalist = last
                .kept
                .first()
                .and_then(|id| alive.iter().find(|c| &c.id == id))
                .cloned();
        }
    } else {
        reason = failure.clone();
    }

    // Confirmation: the finalist against the original baseline, on maps
    // the search never played.
    if let Some(f) = &finalist {
        let c = t::BotCandidate {
            id: "confirm".into(),
            key: f.key.clone(),
            params: f.params.clone(),
        };
        let w = write_batch(
            &orig,
            &orig_dir,
            &s.base,
            &c,
            &plan.confirm,
            Some(&s.confirm_maps),
            s.out.join("confirm"),
        )?;
        println!(
            "\nconfirmation of {} on {}: {}",
            f.id,
            s.confirm_maps.join(", "),
            f.key
        );
        match play(&c, &w, &rules, pass)? {
            Some(sc) => {
                show(&sc);
                let verdict = t::promotion(&sc, s.min_lower);
                confirmation = Some(t::Confirmation {
                    maps: s.confirm_maps.clone(),
                    seeds: plan.confirm.clone(),
                    promoted: verdict.is_ok(),
                    reason: verdict.err().unwrap_or_default(),
                    score: sc,
                });
            }
            None => reason = Some("the confirmation produced no result".to_string()),
        }
    } else if reason.is_none() {
        reason = Some("no finalist".to_string());
    }

    let result = t::BotResult::new(
        &s,
        rounds,
        confirmation,
        finalist.map(|f| f.params),
        reason,
        planned,
    );
    finish(&s, &result, out_params)?;
    if let Some(why) = failure.take() {
        anyhow::bail!("{why}; the results are in {}", s.out.display());
    }
    if !result.promoted {
        println!("\nnot promoted: {}\nbest-params.toml is the original baseline", result.reason);
    }
    Ok(())
}
