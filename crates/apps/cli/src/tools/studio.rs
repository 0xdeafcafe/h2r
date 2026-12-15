//! The desktop launcher owns the game module. The editor remains a sibling
//! executable and protocol calls never start it (docs/apps/studio/editor.md).
use super::{Launch, beside, exec};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::Command;

fn editor_args(args: &[String]) -> Option<&[String]> {
    match args.split_first() {
        None => Some(args),
        Some((verb, rest)) if verb == "launch" => Some(rest),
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
/// to the one feature set `cargo h2-all` builds both binaries with
/// (docs/apps/studio/editor-play.md, "Launching Studio").
fn editor_build(launch: &Launch) -> Option<Command> {
    let (cargo, manifest) = launch.cargo.as_ref()?;
    let mut c = Command::new(cargo);
    c.arg("build")
        .args(launch.profile.args())
        .args(["-q", "--locked", "--manifest-path"])
        .arg(manifest.join("Cargo.toml"))
        .args(["-p", "cli", "-p", "studio", "--bin", "h2studio"]);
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
        Command::new(path)
    };
    editor.env("H2_BIN", h2).args(args);
    Ok(editor)
}

/// The private companion always uses a built local editor. Resolve an
/// installed h2 through the same sibling lookup as the Studio launcher when
/// the current h2 came from a checkout without a sibling editor.
pub(crate) fn companion() -> Result<Command> {
    let exe = std::env::current_exe()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    companion_in(&exe, std::env::split_paths(&path))
}

fn companion_in(exe: &std::path::Path, dirs: impl Iterator<Item = PathBuf>) -> Result<Command> {
    let installed = dirs.filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(format!("h2{}", std::env::consts::EXE_SUFFIX)));
    for game in std::iter::once(exe.to_path_buf()).chain(installed) {
        if let Ok(path) = beside(&game, "h2studio") {
            let mut command = Command::new(path);
            command.env("H2_BIN", exe);
            return Ok(command);
        }
    }
    bail!("Incursion needs a matching installed h2studio beside h2 or on PATH")
}

fn game_disc(
    args: &[String],
    default: impl FnOnce() -> Option<PathBuf>,
) -> Result<Option<PathBuf>> {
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
                "h2 studio                         Open Halo 2 Studio 2 (soon) and prepare the game\nh2 studio launch [EDITOR OPTIONS]  Pass options to h2studio\n"
            );
        }
        return studio_proto::cli::run("h2 studio", args);
    };
    if std::env::var_os("H2_STUDIO_AGENT").is_some_and(|s| !s.is_empty()) {
        bail!("This Studio grant is for API calls. Give a method such as session.methods.");
    }
    let launch = Launch::current()?;
    if let Some(mut build) = editor_build(&launch) {
        let status = build.status().context("building h2studio")?;
        if !status.success() {
            bail!("building h2studio failed ({status})");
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
        let checkout = dir.join("checkout").join("h2");
        assert!(companion_in(&checkout, std::iter::once(dir.clone())).is_err());
        std::fs::write(&sibling, []).unwrap();
        let fallback = companion_in(&checkout, std::iter::once(dir.clone())).unwrap();
        assert_eq!(fallback.get_program(), sibling.as_os_str());
        assert_eq!(companion_in(&exe, std::iter::empty()).unwrap().get_program(), sibling.as_os_str());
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
        let build = editor_build(&launch).unwrap();
        let args: Vec<_> = build.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.starts_with(&["build", "--profile", "play"]));
        assert!(args.ends_with(&["-p", "cli", "-p", "studio", "--bin", "h2studio"]));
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
