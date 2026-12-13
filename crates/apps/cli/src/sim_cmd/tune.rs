//! `h2 sim sweep` with `target = "bot"`: Clanker parameters tuned by arm
//! swaps (docs/live/sim-bench/sim-parallel.md, "Tuning Clanker parameters").
//! The pure parts (candidates, batch files, scoring) are `sim_bench::tune`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use sim_bench::config::BotParams;
use sim_bench::sweep::{Method, SweepConfig};
use sim_bench::tune as t;

/// Plays `batch_file` as `h2 sim batch`, then scores candidate `c` from its
/// results directory `dir`.
fn play(
    c: &t::BotCandidate,
    dir: &Path,
    batch_file: &Path,
    kd_weight: f64,
    pass: &[String],
) -> Result<Option<t::BotScore>> {
    let status = Command::new(std::env::current_exe()?)
        .args(["sim".to_string(), "batch".into(), batch_file.display().to_string()])
        .args(pass)
        .stdin(Stdio::null())
        .status()
        .context("starting h2 sim batch")?;
    if !status.success() {
        eprintln!(
            "{}: the batch exited {status}; scoring the runs it finished",
            c.id
        );
    }
    Ok(super::compare_dir(dir)
        .ok()
        .and_then(|cmp| t::score(c, kd_weight, &cmp)))
}

fn write_batch(
    orig: &sim_bench::config::BatchConfig,
    orig_dir: &Path,
    base: &BotParams,
    c: &t::BotCandidate,
    seeds: &[u64],
    maps: Option<&[String]>,
    dir: &Path,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let file = dir.join("batch.toml");
    std::fs::write(
        &file,
        toml::to_string(&t::candidate_batch(orig, orig_dir, base, c, seeds, maps))?,
    )?;
    Ok(file)
}

/// The sweep: each round's candidates against the round's baseline, the
/// winner as the next baseline, then the holdout.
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
    let orig_dir = s.batch.parent().unwrap_or(Path::new(".")).to_path_buf();
    std::fs::create_dir_all(&s.out)?;
    let per_seed = (checked.runs.len() / orig.seeds.len().max(1)).max(1) * 2;
    println!(
        "bot sweep {} ({}, win_kd), about {} matches a seed a candidate (both legs), into {}",
        file.display(),
        s.method.name(),
        per_seed,
        s.out.display()
    );
    let mut centre = s.base.clone();
    let mut rounds: Vec<t::Round> = Vec::new();
    for round in 1..=s.rounds() {
        let cands = match (s.method, round) {
            (Method::Grid, _) => s.grid(),
            (Method::Random, _) => s.random(),
            (Method::Coordinate, _) => s.round(&centre, round),
        };
        let seeds = s.seeds(round, orig.seeds.len());
        let centre_key = t::key(&centre);
        println!(
            "\nround {round}: {} candidates against {}, seeds {seeds:?}",
            cands.len(),
            if centre_key.is_empty() { "the batch's arm A" } else { centre_key.as_str() }
        );
        let mut scored = Vec::new();
        let mut missing = Vec::new();
        for c in &cands {
            let dir = t::dir_of(&s.out, round, &c.id);
            let batch_file = write_batch(&orig, &orig_dir, &centre, c, &seeds, None, &dir)?;
            println!("{} {}", c.id, c.key);
            if dry {
                continue;
            }
            match play(c, &dir, &batch_file, s.kd_weight, pass)? {
                Some(sc) => {
                    println!(
                        "  win {:.3} score {:+.3} lower {}{}",
                        sc.win,
                        sc.score,
                        sc.lower.map_or("-".to_string(), |l| format!("{l:+.3}")),
                        sc.rejected.as_ref().map_or(String::new(), |w| format!(" REJECTED: {w}"))
                    );
                    scored.push(sc);
                }
                None => missing.push(c.id.clone()),
            }
        }
        if dry {
            println!("\n(--dry-run: later rounds start from the winner, unknown yet)");
            return Ok(());
        }
        t::rank(&mut scored);
        let winner = t::leader(&scored, s.min_lower).cloned();
        rounds.push(t::Round {
            round,
            seeds,
            base_key: centre_key,
            base: centre.clone(),
            winner: winner.as_ref().map(|w| w.id.clone()),
            candidates: scored,
            missing,
        });
        if let Some(w) = winner {
            println!("round {round}: {} takes over ({})", w.id, w.key);
            centre = w.params;
        } else {
            println!("round {round}: nothing beat the baseline with 95% confidence");
        }
    }
    // The holdout: the final best against where it started, on maps no
    // round played.
    let mut holdout = None;
    if !s.config.holdout_maps.is_empty() && !t::same_play(&centre, &s.base) {
        let seeds = s.seeds(s.rounds() + 1, orig.seeds.len());
        let c = t::BotCandidate {
            id: "holdout".into(),
            key: t::key(&centre),
            params: centre.clone(),
        };
        let dir = s.out.join("holdout");
        let batch_file = write_batch(
            &orig,
            &orig_dir,
            &s.base,
            &c,
            &seeds,
            Some(&s.config.holdout_maps),
            &dir,
        )?;
        println!("\nholdout on {}: {}", s.config.holdout_maps.join(", "), c.key);
        if let Some(sc) = play(&c, &dir, &batch_file, s.kd_weight, pass)? {
            println!(
                "  win {:.3} score {:+.3} lower {}",
                sc.win,
                sc.score,
                sc.lower.map_or("-".to_string(), |l| format!("{l:+.3}"))
            );
            holdout = Some(t::Holdout {
                maps: s.config.holdout_maps.clone(),
                seeds,
                score: sc,
            });
        }
    }
    let result = t::BotResult::new(&s, rounds, centre.clone(), holdout);
    std::fs::write(s.out.join("sweep.json"), serde_json::to_string_pretty(&result)?)?;
    std::fs::write(s.out.join("sweep.csv"), t::csv(&result))?;
    let md = t::markdown(&result, 20);
    std::fs::write(s.out.join("sweep.md"), &md)?;
    let params = t::params_toml(&centre).map_err(anyhow::Error::msg)?;
    let best = s.out.join("best-params.toml");
    std::fs::write(&best, &params)?;
    if let Some(p) = out_params {
        std::fs::write(&p, &params).with_context(|| p.display().to_string())?;
        println!("best params: {}", p.display());
    }
    print!("\n{md}");
    println!("\n{}\n{}", s.out.join("sweep.json").display(), best.display());
    Ok(())
}
