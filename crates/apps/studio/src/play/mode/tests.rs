use std::path::PathBuf;

use variants::ext::Mode as ScriptMode;
use variants::portable;

use super::*;
use crate::play::launch::{self, Launch};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-mode-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(in crate::play) fn launch_with(variant_file: Option<PathBuf>) -> Launch {
    Launch {
        h2: "/h2".into(),
        disc: "/d.iso".into(),
        data: "/data".into(),
        level: "ascension".into(),
        disc_level: false,
        socket: "/c/editor-1-2.sock".into(),
        map_dir: None,
        editor: true,
        variant_file,
        bots: None,
        sim_speed: 1,
        forge: false,
        sandbox: Default::default(),
        map_variant_file: None,
        size: None,
        hold: false,
        editor_view: None,
        walkthrough: false,
        mission_file: None,
        audio: false,
        film: None,
        original: false,
        stock_variant: None,
    }
}

#[test]
fn the_default_mode_starts_with_no_variant_file() {
    assert_eq!(Mode::Default.variant_text(), Ok(None));
    let (_, args, _) = launch_with(None).command();
    assert!(!args.iter().any(|a| a == "--game-variant"), "{args:?}");
}

#[test]
fn a_script_mode_writes_its_record_and_the_launch_names_the_file() {
    let mode = Mode::Script("siege".into());
    let text = mode.variant_text().unwrap().expect("siege has a record");
    let bundle = portable::read(&text).unwrap();
    assert_eq!(bundle.name, mode.label());
    let (record, _) = portable::import(&text).unwrap();
    assert_eq!(record.ext().script.mode, ScriptMode::Rules);

    let dir = scratch("script");
    let file = launch::write_variant(&dir, &text).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    let (_, args, _) = launch_with(Some(file.clone())).command();
    assert!(args.ends_with(&["--game-variant".to_owned(), file.display().to_string()]), "{args:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_game_type_mode_starts_on_its_scripts_record() {
    let slayer = Mode::from_params(None, Some("slayer"), None).unwrap().unwrap();
    assert!(matches!(&slayer, Mode::GameType(k) | Mode::Script(k) if k == "slayer"), "{slayer:?}");
    let text = slayer.variant_text().unwrap().expect("slayer has a record");
    let (record, _) = portable::import(&text).unwrap();
    assert_eq!(record.ext().script.mode, ScriptMode::Rules);
}

#[test]
fn firefight_starts_on_a_firefight_record() {
    let text = Mode::Firefight.variant_text().unwrap().expect("firefight has a record");
    let (record, _) = portable::import(&text).unwrap();
    assert_eq!(record.ext().script.mode, ScriptMode::Firefight);
}

#[test]
fn a_variant_file_mode_sends_the_files_text() {
    let text = Mode::Script("siege".into()).variant_text().unwrap().unwrap();
    let dir = scratch("variant");
    let file = dir.join("siege.h2variant");
    std::fs::write(&file, &text).unwrap();
    assert_eq!(Mode::Variant(file).variant_text().unwrap(), Some(text));
    let missing = Mode::Variant(dir.join("nope.h2variant")).variant_text().unwrap_err();
    assert!(missing.contains("nope.h2variant"), "{missing}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_rules_file_mode_builds_the_file() {
    let dir = scratch("rules");
    let file = dir.join("mine.rules");
    std::fs::write(&file, rules::builtin::SLAYER).unwrap();
    let mode = Mode::from_params(None, Some(file.to_str().unwrap()), None).unwrap().unwrap();
    assert_eq!(mode, Mode::Script(file.display().to_string()));
    assert_eq!(mode.label(), "mine.rules");
    let text = mode.variant_text().unwrap().unwrap();
    assert_eq!(portable::import(&text).unwrap().0.ext().script.mode, ScriptMode::Rules);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn game_start_params_parse_and_refuse_what_they_do_not_know() {
    assert_eq!(Mode::from_params(None, None, None), Ok(None));
    assert_eq!(Mode::from_params(None, Some("siege"), None), Ok(Some(Mode::Script("siege".into()))));
    assert_eq!(
        Mode::from_params(Some("/x/a.h2variant"), None, None),
        Ok(Some(Mode::Variant("/x/a.h2variant".into())))
    );
    assert_eq!(Mode::from_params(None, None, Some("default")), Ok(Some(Mode::Default)));
    assert_eq!(Mode::from_params(None, None, Some("firefight")), Ok(Some(Mode::Firefight)));
    // Forge and bots are options of a start (`play::start`), not modes.
    for name in ["forge", "bots"] {
        assert!(Mode::from_params(None, None, Some(name)).unwrap_err().contains(name));
    }
    let unknown = Mode::from_params(None, Some("no-such-script"), None).unwrap_err();
    assert!(unknown.contains("no-such-script") && unknown.contains("siege"), "{unknown}");
    let unknown = Mode::from_params(None, None, Some("campaign")).unwrap_err();
    assert!(unknown.contains("campaign") && unknown.contains("firefight"), "{unknown}");
    assert!(Mode::from_params(Some("a.h2variant"), Some("siege"), None).is_err());
    assert!(Mode::from_params(None, Some("siege"), Some("firefight")).is_err());
    assert!(Mode::from_params(Some(" "), None, None).is_err());
}

#[test]
fn the_picker_lists_types_scripts_and_firefight_and_each_id_reads_back() {
    let entries = Mode::catalogue();
    let has = |mode: &Mode| entries.iter().any(|e| &e.mode == mode);
    assert_eq!(entries[0].mode, Mode::Default);
    assert!(has(&Mode::Script("siege".into())));
    assert!(has(&Mode::GameType("slayer".into())));
    assert!(has(&Mode::Firefight));
    let mut ids: Vec<String> = entries.iter().map(|e| e.mode.id()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), entries.len(), "every row has its own id");

    let mut every: Vec<Mode> = entries.into_iter().map(|e| e.mode).collect();
    every.extend([
        Mode::Variant("/x/with:colon/a.h2variant".into()),
        Mode::Script("/x/a.rules".into()),
    ]);
    for mode in every {
        assert_eq!(Mode::parse_id(&mode.id()), Some(mode.clone()), "{}", mode.id());
    }
    assert_eq!(Mode::parse_id("nonsense"), None);
    assert_eq!(Mode::parse_id("other:x"), None);
}

#[test]
fn each_document_keeps_its_own_mode() {
    let mut modes = Modes::default();
    assert_eq!(modes.get("ascension"), Mode::Default);
    modes.set("ascension", Mode::Script("siege".into()));
    modes.set("coagulation", Mode::Firefight);
    assert_eq!(modes.get("ascension"), Mode::Script("siege".into()));
    assert_eq!(modes.get("coagulation"), Mode::Firefight);
    assert_eq!(modes.get("zanzibar"), Mode::Default);
    modes.set("ascension", Mode::Default);
    assert_eq!(modes.get("ascension"), Mode::Default);
    assert_eq!(modes.get("coagulation"), Mode::Firefight);
}

/// Superbounce is a game type of its own in the picker, and Launch starts
/// the map on its script's record: the record names the script that turns
/// the Superbounce mode on (HUD, readout, guide, assist), and the command
/// line carries it as `--game-variant` to a game that registers the mode.
#[test]
fn superbounce_is_a_launch_game_type_and_starts_on_its_scripts_record() {
    let entries = Mode::catalogue();
    let rows: Vec<_> = entries.iter().filter(|e| e.mode == Mode::Script(SUPERBOUNCE.into())).collect();
    assert_eq!(rows.len(), 1, "listed once");
    assert_eq!(rows[0].group, "Rules");
    assert_eq!(
        Mode::from_params(None, Some("superbounce"), None),
        Ok(Some(Mode::Script("superbounce".into())))
    );
    assert_eq!(Mode::parse_id(&Mode::Script("superbounce".into()).id()), Some(Mode::Script("superbounce".into())));

    let mode = Mode::Script(SUPERBOUNCE.into());
    let text = mode.variant_text().unwrap().expect("superbounce has a record");
    let (record, _) = portable::import(&text).unwrap();
    assert_eq!(record.ext().script.mode, ScriptMode::Rules);
    assert_eq!(portable::read(&text).unwrap().name, mode.label());

    let dir = scratch("superbounce");
    let file = launch::write_variant(&dir, &text).unwrap();
    let (_, args, _) = launch_with(Some(file.clone())).command();
    assert!(args.contains(&"--editor".to_owned()), "{args:?}");
    assert!(args.ends_with(&["--game-variant".to_owned(), file.display().to_string()]), "{args:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_sandbox_run_keeps_the_mode_and_skips_the_editor_override() {
    let mut launch = launch_with(Some("/scratch/selected.h2variant".into()));
    assert!(!launch.command().1.iter().any(|arg| arg.starts_with("game.sandbox=")));
    launch.sandbox = Some(crate::play::setup::Sandbox::Halo3);
    let (_, args, env) = launch.command();
    assert!(args.windows(2).any(|w| w == ["--set", "game.sandbox=halo3"]));
    assert!(args.windows(2).any(|w| w == ["--game-variant", "/scratch/selected.h2variant"]));
    assert!(!env.iter().any(|(key, _)| key == "H2_MAP_DIR"));
}

#[test]
fn mixed_launch_flags_cover_both_modes_and_keep_the_variant_and_forge() {
    let mut launch = launch_with(Some("/scratch/selected.h2variant".into()));
    let mut mix = vfs::level_map::Mix::uniform("native");
    mix.hud = "halo1".into();
    mix.weapons = "halo3".into();
    mix.multiplayer_characters = Some("halo2".into());
    mix.campaign_overrides.weapons = Some("campaign-evolved".into());
    mix.campaign_overrides.gameplay = Some("halo1".into());
    launch.sandbox = Some(crate::play::setup::Sandbox::from_mix(&mix).unwrap());
    launch.forge = true;
    launch.map_variant_file = Some("/scratch/selected.h2mapvariant".into());
    let (_, args, env) = launch.command();
    let sets = args.windows(2).filter(|w| w[0] == "--set")
        .map(|w| w[1].as_str()).collect::<Vec<_>>();
    for (definition, (_, source)) in boot::setting_defs::SANDBOX_ALL.into_iter().zip(mix.axes()) {
        assert!(sets.contains(&format!("{}={source}", definition.key).as_str()), "{sets:?}");
    }
    assert!(args.contains(&"--forge".to_owned()));
    assert!(args.windows(2).any(|w| w == ["--map-variant", "/scratch/selected.h2mapvariant"]));
    assert!(args.windows(2).any(|w| w == ["--game-variant", "/scratch/selected.h2variant"]));
    assert!(!env.iter().any(|(key, _)| key == "H2_MAP_DIR"));
}

#[test]
fn an_installed_source_reaches_the_full_run_override() {
    let mut launch = launch_with(None);
    let mut mix = vfs::level_map::Mix::uniform("native");
    mix.vehicles = "local-vehicles".into();
    let sandbox = crate::play::setup::Sandbox::from_mix(&mix).unwrap();
    let expected = format!("game.sandbox={}", sandbox.id());
    launch.sandbox = Some(sandbox);
    assert!(launch.command().1.windows(2).any(|w| w[0] == "--set" && w[1] == expected));
}

#[test]
fn every_launch_rule_has_an_editable_starter_in_one_library() {
    let mut editor = crate::app::rules_edit::RulesEditor::default();
    for entry in Mode::catalogue().into_iter().skip(1) {
        assert_eq!(entry.group, "Rules");
        let starter = entry.mode.starter().unwrap_or_else(|| panic!("no starter for {}", entry.label));
        editor.open_starter(&starter).unwrap();
        // An untouched starter opens clean, with no file: its Save writes a copy.
        assert!(!editor.dirty() && editor.path.is_none() && editor.is_starter(), "a starter opens as a clean, unsaved starter: {starter}");
        assert_eq!(editor.text, crate::app::rules_edit::find_starter(&starter).unwrap().1);
    }
    assert_eq!(Mode::from_params(None, Some("firefight"), None), Ok(Some(Mode::Firefight)));
    let (_, source) = crate::app::rules_edit::find_starter("Firefight").unwrap();
    let (ir, _) = rules::ship(source).unwrap();
    assert_eq!(ir.header.name, "Firefight");
    let mut def = firefight::builtin::definitions()[0].clone();
    def.name = "Firefight".into();
    assert_eq!(ir.id(), firefight::script::load(&def).unwrap().id());
}
