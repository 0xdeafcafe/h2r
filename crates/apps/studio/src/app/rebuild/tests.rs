//! What cargo says, read, and what is built for which `h2`.

use super::*;

/// A `compiler-message` line, its reason first as cargo writes it.
fn message(level: &str, spans: Value) -> String {
    format!(
        r#"{{"reason":"compiler-message","target":{{"name":"clock"}},"message":{{"level":"{level}","message":"no such thing","code":null,"spans":{spans}}}}}"#
    )
}

#[test]
fn the_progress_line_and_the_messages_count_the_units() {
    let mut o = Output::default();
    let root = Path::new("/nowhere");
    assert_eq!(o.count(), None);
    o.take(root, "stderr", "    Blocking waiting for file lock on build directory");
    assert_eq!(o.said, "Blocking waiting for file lock on build directory");
    o.take(root, "stderr", "   Compiling clock v0.1.0 (/x)\u{1b}[K");
    o.take(root, "stderr", "    Building [==>   ] 3/12: clock\r    Building [===>  ] 4/12: clock, d3d(build)\r   Compiling d3d v0.1.0");
    assert_eq!(o.count(), Some((4, 12)));
    assert_eq!((o.krate.as_str(), o.said.as_str()), ("d3d", ""));
    for _ in 0..6 {
        o.take(root, "stdout", r#"{"reason":"compiler-artifact","target":{"name":"d3d"}}"#);
    }
    assert_eq!(o.count(), Some((6, 12)), "the messages come between two progress lines");
    assert_eq!(o.crates, ["clock", "d3d"]);
}

/// The child's reader gives a long line in pieces.
#[test]
fn a_diagnostic_longer_than_one_read_is_one_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "").unwrap();
    let line = message("error", json!([{"file_name": "lib.rs", "line_start": 7, "column_start": 3, "is_primary": true}]));
    let mut o = Output::default();
    let (a, b) = line.split_at(line.len() / 2);
    o.take(dir.path(), "stdout", a);
    assert!(o.errors.is_empty());
    o.take(dir.path(), "stdout", b);
    assert_eq!(o.errors.len(), 1);
    assert_eq!((o.errors[0].file.clone(), o.errors[0].line, o.errors[0].col), (Some(dir.path().join("lib.rs")), 7, 3));
    // The same error for another target of the crate, and a warning.
    o.take(dir.path(), "stdout", &line);
    o.take(dir.path(), "stdout", &message("warning", json!([])));
    assert_eq!((o.errors.len(), o.warnings), (1, 1));
}

/// An error inside another crate's macro opens where the macro was used.
#[test]
fn an_error_in_a_foreign_macro_is_at_its_use() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("use.rs"), "").unwrap();
    let span = json!([{
        "file_name": "/rustc/abc/library/std/src/macros.rs", "line_start": 1, "column_start": 1, "is_primary": true,
        "expansion": {"span": {"file_name": "use.rs", "line_start": 40, "column_start": 9, "expansion": null}},
    }]);
    let mut o = Output::default();
    o.take(dir.path(), "stdout", &message("error", span));
    assert_eq!((o.errors[0].file.clone(), o.errors[0].line), (Some(dir.path().join("use.rs")), 40));
}

/// A build that fails with no diagnostic still gives a row.
#[test]
fn cargos_own_error_is_a_row_with_no_file() {
    let mut o = Output::default();
    o.take(Path::new("/nowhere"), "stderr", "error: failed to parse manifest at `/x/Cargo.toml`");
    o.failure("cargo exited with 101");
    assert_eq!(o.errors[0].message, "error: failed to parse manifest at `/x/Cargo.toml`");
    assert_eq!(o.errors[0].json()["line"], Value::Null);
    assert_eq!(o.errors[0].problem().at, None);
    let mut silent = Output::default();
    silent.failure("cargo exited with 101");
    assert_eq!(silent.errors[0].message, "cargo exited with 101");
}

fn checkout(dir: &Path) {
    std::fs::create_dir_all(dir.join("crates/apps/cli")).unwrap();
    std::fs::write(dir.join("Cargo.toml"), "").unwrap();
    std::fs::write(dir.join("crates/apps/cli/Cargo.toml"), "").unwrap();
}

fn game_binary(dir: &Path) -> PathBuf {
    dir.join(format!("h2{}", std::env::consts::EXE_SUFFIX))
}

#[test]
fn the_plan_is_the_profile_and_target_the_h2_came_from() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tree");
    checkout(&root);
    let target = root.join("target");
    std::fs::create_dir_all(target.join("debug/.fingerprint")).unwrap();
    let h2 = game_binary(&target.join("debug"));
    std::fs::write(&h2, "").unwrap();
    let plan = Plan::of(Part::Game, &h2, None, false).unwrap();
    assert_eq!((plan.profile.as_str(), &plan.binary, &plan.root, &plan.target), ("dev", &h2, &root, &target));
    assert!(!plan.command(None).get_envs().any(|(k, _)| k == "CARGO_TARGET_DIR"), "the checkout's own target");

    let plan = Plan::of(Part::Game, &h2, Some("play"), false).unwrap();
    assert_eq!((plan.profile.as_str(), plan.binary), ("play", game_binary(&target.join("play"))));
    assert!(Plan::of(Part::Game, &h2, Some("--config=x"), false).unwrap_err().contains("not a cargo profile"));

    // A binary cargo did not build there is built in the checkout.
    let copied = game_binary(&root.join("bin"));
    std::fs::create_dir_all(copied.parent().unwrap()).unwrap();
    std::fs::write(&copied, "").unwrap();
    let plan = Plan::of(Part::Game, &copied, None, false).unwrap();
    assert_eq!((plan.profile.as_str(), plan.binary), ("release", game_binary(&target.join("release"))));
}

/// A rebuild uses the loop's profile where the checkout has it, beside the
/// game's own binary, with incremental state on whatever the shell says.
#[test]
fn a_rebuild_uses_the_loop_profile_unless_the_game_is_a_dev_build() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tree");
    checkout(&root);
    std::fs::write(root.join("Cargo.toml"), "[profile.engine-loop]\ninherits = \"release\"\n").unwrap();
    let target = root.join("target");
    let h2 = |profile: &str| {
        std::fs::create_dir_all(target.join(profile).join(".fingerprint")).unwrap();
        let h2 = game_binary(&target.join(profile));
        std::fs::write(&h2, "").unwrap();
        h2
    };
    let set = |plan: &Plan, name: &str| {
        plan.command(None).get_envs().any(|(k, v)| k == name && v == Some("1".as_ref()))
    };

    let plan = Plan::of(Part::Game, &h2("release"), None, false).unwrap();
    assert_eq!((plan.profile.as_str(), &plan.binary, plan.first), ("engine-loop", &game_binary(&target.join("engine-loop")), true));
    assert!(set(&plan, "CARGO_INCREMENTAL") && set(&plan, "KACHE_PRESERVE_INCREMENTAL"));
    let plan = Plan::of(Part::Game, &h2("engine-loop"), None, false).unwrap();
    assert_eq!((plan.profile.as_str(), plan.first), ("engine-loop", false));

    let plan = Plan::of(Part::Game, &game_binary(&target.join("release")), Some("release"), false).unwrap();
    assert_eq!((plan.profile.as_str(), plan.first), ("release", false));
    assert!(!set(&plan, "CARGO_INCREMENTAL"));
    let plan = Plan::of(Part::Game, &h2("debug"), None, false).unwrap();
    assert_eq!((plan.profile.as_str(), plan.binary), ("dev", game_binary(&target.join("debug"))));
}

/// The checkout this is built from has the profile a rebuild asks for.
#[test]
fn this_checkout_has_the_loop_profile() {
    assert!(has_loop_profile(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")));
}

/// A target directory outside the checkout is named to cargo, and the
/// build is admitted by `scripts/agent-build` where the checkout has it.
#[cfg(unix)]
#[test]
fn a_linked_binary_builds_in_its_own_target_directory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tree");
    checkout(&root);
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/agent-build"), "").unwrap();
    let target = dir.path().join("builds/lane");
    std::fs::create_dir_all(target.join("release/.fingerprint")).unwrap();
    std::fs::write(target.join("release/h2"), "").unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let link = root.join("bin/h2");
    std::os::unix::fs::symlink(target.join("release/h2"), &link).unwrap();

    let plan = Plan::of(Part::Game, &link, None, false).unwrap();
    assert_eq!(plan.root, root);
    assert!(same_file(&plan.binary, &link));
    let cmd = plan.command(None);
    assert_eq!(cmd.get_program(), root.join("scripts/agent-build").as_os_str());
    assert_eq!(cmd.get_args().next(), Some("cargo".as_ref()));
    let named = cmd.get_envs().find(|(k, _)| *k == "CARGO_TARGET_DIR").and_then(|(_, v)| v).unwrap();
    assert!(same_file(Path::new(named), &target));
}

#[test]
fn a_test_never_starts_cargo() {
    assert!(Rebuild::default().start(Part::Game, None, false, false).unwrap_err().contains("builder"));
}
