//! The desktop launcher owns the game module. The editor remains a sibling
//! executable and protocol calls never start it (docs/apps/studio/editor.md).
use super::{Launch, beside, exec};
use crate::update_cmd::{UPSCALE_BIN, UPSCALE_BUILD};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::Command;

/// `h2 studio extract`: h2studio runs it, and it needs no game.
const EXTRACT: &str = "extract";

fn editor_args(args: &[String]) -> Option<&[String]> {
    match args.split_first() {
        None => Some(args),
        Some((verb, rest)) if verb == "launch" => Some(rest),
        // Tags of a map as files (docs/apps/studio/extract.md): the editor's
        // own command, with no window and no running Studio.
        Some((verb, _)) if verb == EXTRACT => Some(args),
        // A socket option, method, short form or stdin script always goes
        // to the agent client, even if an argument later looks like a flag.
        Some((flag, _))
            if matches!(
                flag.as_str(),
                "--disc"
                    | "--map"
                    | "--folder"
                    | "--no-disc"
                    | "--pick"
                    | "--data"
                    | "--serve"
                    | "--no-listen"
                    | "--tool"
                    | "--package"
            ) =>
        {
            Some(args)
        }
        _ => None,
    }
}

/// From a checkout (`cargo h2 studio`): build `h2studio` into this h2's
/// profile directory with `cli` selected too, so the shared crates resolve
/// to the one feature set `cargo h2-all` builds them with
/// (docs/apps/studio/editor-play.md, "Launching Studio"), and the
/// `level-view` Studio shows a level with beside it.
const EDITOR_BUILD: &[&str] = &["-p", "cli", "-p", "studio", "-p", "level-view", "--bin", "h2studio", "--bin", "level-view"];

fn editor_build(launch: &Launch, selection: &[&str]) -> Option<Command> {
    let (cargo, manifest) = launch.cargo.as_ref()?;
    let mut c = Command::new(cargo);
    c.arg("build")
        .args(launch.profile.args())
        .args(["-q", "--locked", "--manifest-path"])
        .arg(manifest.join("Cargo.toml"))
        .args(selection);
    Some(c)
}

fn editor_command(launch: &Launch, args: &[String]) -> Result<Command> {
    let h2 = launch
        .exe
        .canonicalize()
        .with_context(|| format!("finding {}", launch.exe.display()))?;
    let mut editor = if launch.cargo.is_some() {
        // `editor_build` puts it beside this h2, in the same profile.
        Command::new(launch.exe.with_file_name(format!(
            "h2studio{}",
            std::env::consts::EXE_SUFFIX
        )))
    } else {
        let path = beside(&h2, "h2studio").map_err(|_| {
            anyhow::anyhow!(
                "Studio is missing beside {}. Run `h2 update` in the checkout (`cargo h2 update` the first time): it builds h2 and h2studio together and installs both there.",
                h2.display()
            )
        })?;
        // Started for ick.app: the app's own copy, which macOS takes for it.
        Command::new(crate::studio_app::editor_here(&h2).unwrap_or(path))
    };
    editor.env("H2_BIN", h2).args(args);
    Ok(editor)
}

fn game_disc(
    args: &[String],
    default: impl FnOnce() -> Option<PathBuf>,
) -> Result<Option<PathBuf>> {
    if args.first().is_some_and(|a| a == EXTRACT) {
        return Ok(None);
    }
    if args
        .iter()
        .any(|s| matches!(s.as_str(), "--no-disc" | "--help" | "-h" | "--screenshot"))
    {
        return Ok(None);
    }
    if let Some(i) = args.iter().position(|s| s == "--disc") {
        let disc = args
            .get(i + 1)
            .filter(|s| !s.is_empty() && !s.starts_with("--"))
            .context("--disc needs an ISO path")?;
        return Ok(Some(PathBuf::from(disc)));
    }
    // Loose map work and headless authoring need no game image.
    if args
        .iter()
        .any(|s| matches!(s.as_str(), "--map" | "--folder" | "--serve"))
    {
        return Ok(None);
    }
    Ok(default())
}

pub(crate) fn run(args: Vec<String>) -> Result<()> {
    let Some(words) = editor_args(&args) else {
        if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
            // The product's full name (crates/apps/studio/src/brand.rs, PRODUCT):
            // the cli does not link the editor crate.
            println!(
                "h2 studio                         Open ick and prepare the game\nh2 studio launch [EDITOR OPTIONS]  Pass options to h2studio\nh2 studio extract MAP [OPTIONS]    Write tags out as WAV, glTF, PNG and JSON\n"
            );
        }
        return studio_proto::cli::run("h2 studio", args);
    };
    // Its help needs no editor built.
    if words.first().is_some_and(|w| w == EXTRACT) && studio_proto::extract::parse(&words[1..])?.is_none() {
        studio_proto::extract::HELP.exit();
    }
    if std::env::var_os("H2_STUDIO_AGENT").is_some_and(|s| !s.is_empty()) {
        bail!("This Studio grant is for API calls. Give a method such as session.methods.");
    }
    let launch = Launch::current()?;
    // Both builds write beside h2. Separate invocations keep the model
    // runner's features out of the editor's dependency graph.
    for (selection, label) in [(EDITOR_BUILD, "h2studio"), (UPSCALE_BUILD, UPSCALE_BIN)] {
        if let Some(mut build) = editor_build(&launch, selection) {
            let status = build.status().with_context(|| format!("building {label}"))?;
            if !status.success() {
                bail!("building {label} failed ({status})");
            }
        }
    }
    let mut editor = editor_command(&launch, words)?;
    if let Some(disc) = game_disc(words, || cli_common::default_disc().ok())? {
        let out = crate::play_cmd::default_image_dir();
        let xbe = boot::read_xbe(&disc)
            .with_context(|| format!("opening {} for Studio", disc.display()))?;
        let choice = boot::tier::Choice::from_env()?;
        let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
        // Same stamp, lock and cache as Play. No package import or game
        // process here. Play checks again if the author changes the disc.
        boot::tier::prepare(&xbe, &disc, &out, choice, jobs, false)
            .context("preparing the game for Studio")?;
        editor.env("H2_DISC", disc).env("H2_IMAGE", out);
    }
    exec(&mut editor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn clients_never_prepare_or_spawn_a_game() {
        for args in [
            &["open", "zanzibar"][..],
            &["session.methods"],
            &["--socket", "api.sock", "status"],
            &["--timeout", "5", "status"],
            &["-"],
            &["--help"],
            &["shell.open", "--disc"],
        ] {
            assert_eq!(editor_args(&words(args)), None, "{args:?}");
        }
        assert_eq!(editor_args(&[]), Some(&[][..]));
        let a = words(&["launch", "--pick", "zanzibar"]);
        assert_eq!(editor_args(&a), Some(&a[1..]));
        assert_eq!(editor_args(&a[1..]), Some(&a[1..]));
    }

    #[test]
    fn extract_runs_in_the_editor_and_prepares_no_game() {
        let a = words(&["extract", "lockout", "--kind", "sound", "--disc", "h2.iso"]);
        assert_eq!(editor_args(&a), Some(&a[..]));
        assert_eq!(game_disc(&a, || panic!()).unwrap(), None);
        // The API's own methods still go to the running Studio.
        assert_eq!(editor_args(&words(&["extract.run", "{}"])), None);
    }

    #[test]
    fn explicit_disc_wins_and_offline_editor_does_no_work() {
        for args in [
            &["--map", "x.map"][..],
            &["--no-disc"],
            &["--folder", "maps"],
            &["--serve"],
            &["--help"],
        ] {
            assert_eq!(game_disc(&words(args), || panic!()).unwrap(), None);
        }
        assert_eq!(
            game_disc(&words(&["--disc", "a disc.iso"]), || panic!()).unwrap(),
            Some("a disc.iso".into())
        );
        assert!(game_disc(&words(&["--disc"]), || panic!()).is_err());
        assert_eq!(
            game_disc(&[], || Some("default.iso".into())).unwrap(),
            Some("default.iso".into())
        );
    }

    #[test]
    fn installed_editor_uses_the_game_beside_it() {
        let dir = std::env::temp_dir().join(format!("studio-pair-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let exe = dir.join("h2");
        std::fs::write(&exe, []).unwrap();
        let installed = Launch {
            exe: exe.clone(),
            cargo: None,
            profile: super::super::CargoProfile::Release,
        };
        assert!(
            editor_command(&installed, &[])
                .unwrap_err()
                .to_string()
                .contains("h2studio")
        );
        let sibling = dir.join(format!("h2studio{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&sibling, []).unwrap();
        let cmd = editor_command(&installed, &words(&["--pick", "a map"])).unwrap();
        assert_eq!(
            std::path::Path::new(cmd.get_program()),
            sibling.canonicalize().unwrap()
        );
        assert!(cmd.get_args().eq(["--pick", "a map"]));
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "H2_BIN" && v == Some(exe.canonicalize().unwrap().as_os_str()))
        );
        std::fs::remove_file(sibling).unwrap();
        std::fs::remove_file(exe).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn cargo_launch_preserves_profile_game_binary_and_arguments() {
        let exe = std::env::current_exe().unwrap();
        let launch = Launch {
            exe: exe.clone(),
            cargo: Some(("cargo".into(), PathBuf::from("cli"))),
            profile: super::super::CargoProfile::Play,
        };
        let build = editor_build(&launch, EDITOR_BUILD).unwrap();
        let args: Vec<_> = build.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.starts_with(&["build", "--profile", "play"]));
        assert!(args.ends_with(&["-p", "cli", "-p", "studio", "-p", "level-view", "--bin", "h2studio", "--bin", "level-view"]));
        let helper = editor_build(&launch, UPSCALE_BUILD).unwrap();
        let args: Vec<_> = helper.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.starts_with(&["build", "--profile", "play"]));
        assert!(args.ends_with(&["-p", UPSCALE_BIN, "--bin", UPSCALE_BIN]));
        let cmd = editor_command(&launch, &words(&["--data", "My data"])).unwrap();
        assert_eq!(
            std::path::Path::new(cmd.get_program()),
            exe.with_file_name(format!("h2studio{}", std::env::consts::EXE_SUFFIX))
        );
        assert!(cmd.get_args().eq(["--data", "My data"]));
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "H2_BIN" && v == Some(OsStr::new(&exe.canonicalize().unwrap())))
        );
    }
}
