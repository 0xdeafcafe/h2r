//! `h2 play`'s side of `lighting.rebake {restart: true}`, the fallback
//! that closes the game (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Rebake from the game"; the default bakes beside the running game,
//! `game_render::rebake_job`): once the window has closed and the run returned, bake each BSP
//! the game handed over with `h2 lighting lightmaps` in a child process
//! (its progress on this terminal), then start `h2 play` again on the map.
//! The game is gone while the bake runs: it never bakes in process.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use agent_proto::rebake::Handoff;

/// Runs each bake of `h` in turn, as `h2 lighting lightmaps` with this
/// start's disc, data root and image. A failed bake is reported and the
/// rest still run; the game starts again either way and draws what it has.
pub fn bake(h: &Handoff, disc: &Path, data: &Path, out: &Path) {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("play: rebake: can't find this executable ({e}); run {}", h.commands().join("; "));
            return;
        }
    };
    let total = h.bsps.len();
    for (n, args) in h.bake_args().into_iter().enumerate() {
        println!("play: rebake {}/{total}: h2 {}", n + 1, args.join(" "));
        let status = Command::new(&exe)
            .args(&args)
            .arg("--disc")
            .arg(disc)
            .arg("--data")
            .arg(data)
            .arg("--out")
            .arg(out)
            .status();
        match status {
            Ok(s) if s.success() => println!("play: rebake {}/{total}: done", n + 1),
            Ok(s) => eprintln!("play: rebake {}/{total}: failed ({s}); the game keeps its old lightmaps", n + 1),
            Err(e) => eprintln!("play: rebake {}/{total}: could not start ({e})", n + 1),
        }
    }
}

/// This start's arguments with `--level` set to the baked map (and
/// `--difficulty` to the handoff's, when it names one); every other
/// argument is kept.
pub fn relaunch_args(args: Vec<OsString>, h: &Handoff) -> Vec<OsString> {
    let drop_difficulty = h.difficulty.is_some();
    let mut out = Vec::with_capacity(args.len() + 4);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let s = a.to_string_lossy();
        let flag = |name: &str| s == name;
        let joined = |name: &str| s.starts_with(&format!("{name}="));
        if flag("--level") || (drop_difficulty && flag("--difficulty")) {
            it.next();
            continue;
        }
        if joined("--level") || (drop_difficulty && joined("--difficulty")) {
            continue;
        }
        out.push(a);
    }
    out.push("--level".into());
    out.push(h.map.clone().into());
    if let Some(d) = &h.difficulty {
        out.push("--difficulty".into());
        out.push(d.into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_relaunch_keeps_the_flags_and_sets_the_level() {
        let h = Handoff { map: "ascension".into(), bsps: vec![0], difficulty: None };
        assert_eq!(
            relaunch_args(os(&["--disc", "/d.iso", "--level", "lockout", "--difficulty", "heroic", "--fps", "60"]), &h),
            os(&["--disc", "/d.iso", "--difficulty", "heroic", "--fps", "60", "--level", "ascension"])
        );
        assert_eq!(relaunch_args(os(&["--level=lockout"]), &h), os(&["--level", "ascension"]));
        let h = Handoff { difficulty: Some("legendary".into()), ..h };
        assert_eq!(
            relaunch_args(os(&["--difficulty=easy", "--level", "x"]), &h),
            os(&["--level", "ascension", "--difficulty", "legendary"])
        );
    }
}
