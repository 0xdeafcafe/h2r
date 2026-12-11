use super::*;

#[test]
fn the_bake_runs_niced_with_this_starts_paths() {
    let env = BakeEnv { exe: "/b/h2".into(), disc: "/d.iso".into(), data: "/data".into(), out: "/img".into(), tier: Some("clang".into()) };
    let c = command(&env, "ascension", 1, true, Some(std::path::Path::new("/t/p.pressure")));
    assert_eq!(c.get_program(), NICE_BIN);
    let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(&args[..4], ["-n", NICE, "/b/h2", "lighting"]);
    assert!(args.windows(2).any(|w| w == ["--memory", "low"]));
    assert!(args.windows(2).any(|w| w == ["--out", "/img"]));
    let tier: Vec<_> = c.get_envs().filter(|(k, _)| *k == "H2_TIER").map(|(_, v)| v).collect();
    assert_eq!(tier, [Some(std::ffi::OsStr::new("clang"))], "the bake boots the module the game runs");
    // Paced on the GPU, holding to the game's frame times.
    assert!(args.windows(2).any(|w| w == ["--gpu-share", "low"]));
    let pressure: Vec<_> = c.get_envs().filter(|(k, _)| *k == PRESSURE_ENV).map(|(_, v)| v).collect();
    assert_eq!(pressure, [Some(std::ffi::OsStr::new("/t/p.pressure"))]);
    let c = command(&env, "ascension", 1, false, None);
    assert_eq!(c.get_program(), "/b/h2");
    assert!(!c.get_args().any(|a| a == "--resume"), "lighting.rebake bakes again what it is asked");
    assert!(!c.get_args().any(|a| a == "--drop-caches"), "lighting.rebake keeps its caches for the next");
    // The rebuild at launch in the menus: the whole GPU, and a bundle of
    // the state another bake wrote meanwhile is kept.
    let c = command_with(&env, "ascension", 1, true, None, Opts { share: "full", resume: true, drop_caches: false });
    let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert!(args.windows(2).any(|w| w == ["--gpu-share", "full"]));
    assert!(args.iter().any(|a| a == "--resume"));
    assert!(args.windows(2).any(|w| w == ["--memory", "low"]));
    // Behind a menu: pieces of a few ms on the balanced profile.
    let c = command_with(&env, "ascension", 1, true, None, Opts { share: "menu", resume: true, drop_caches: true });
    let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert!(args.windows(2).any(|w| w == ["--gpu-share", "menu"]));
    assert!(args.iter().any(|a| a == "--drop-caches"), "the rebuild keeps no caches");
    assert!(args.windows(2).any(|w| w == ["--memory", "balanced"]));
}
