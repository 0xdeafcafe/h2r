use super::*;

#[test]
fn ordered_source_layers_replace_scalars_and_apply_array_operators() {
    let mut ini = Ini::default();
    ini.apply(
        "Base.ini",
        "[Array]\n+Value=one\n+Value=one\n.Value=one\n+Value=two\n[Mode]\nClass=old\n",
    )
    .unwrap();
    assert_eq!(ini.values("array", "value").len(), 3);
    ini.apply(
        "Project.ini",
        "[Array]\n-Value=one\n[Mode]\nClass=\"new\"\n",
    )
    .unwrap();
    assert_eq!(ini.values("Array", "Value")[0].value, "two");
    assert_eq!(
        ini.scalar("Mode", "Class").unwrap().unwrap().file,
        "Project.ini"
    );
    ini.apply("Platform.ini", "[Array]\n!Value=ClearArray\n.Value=three\n")
        .unwrap();
    assert_eq!(ini.values("Array", "Value")[0].value, "three");
}

#[test]
fn declared_game_mode_never_invents_a_pawn_or_selects_an_array_element() {
    let mut ini = Ini::default();
    ini.apply("Source.ini","[/Script/EngineSettings.GameMapsSettings]\nGlobalDefaultGameMode=BlueprintGeneratedClass'/Game/Modes/Mode.Mode_C'\n[/Game/Modes/Mode.Mode_C]\nDefaultPawnClass=Class'/Game/Pawns/Pawn.Pawn_C'\n").unwrap();
    let config = ProjectConfig {
        layers: vec!["Source.ini".into()],
        ini,
    };
    let mode = config.game_mode().unwrap().unwrap();
    assert_eq!(mode.path, "/Game/Modes/Mode.Mode_C");
    assert_eq!(
        config.pawn_for_class(&mode).unwrap().unwrap().path,
        "/Game/Pawns/Pawn.Pawn_C"
    );
    assert!(config.server_game_mode().unwrap().is_none());
    let other = ClassReference {
        path: "/Game/Modes/Other.Other_C".into(),
        declared: mode.declared,
    };
    assert!(config.pawn_for_class(&other).unwrap().is_none());
    let mut ini = Ini::default();
    ini.apply("Invalid.ini","[/Script/EngineSettings.GameMapsSettings]\n.GlobalDefaultGameMode=/Game/A.A_C\n.GlobalDefaultGameMode=/Game/B.B_C\n").unwrap();
    assert!(
        ProjectConfig {
            layers: Vec::new(),
            ini
        }
        .game_mode()
        .is_err()
    );
}

#[test]
fn refuses_malformed_values_and_decodes_source_text_boms() {
    assert!(Ini::default().apply("a", "Value=x").is_err());
    assert!(
        Ini::default()
            .apply("a", "[x]\nValue=\"unterminated")
            .is_err()
    );
    let mut text = vec![0xff, 0xfe];
    for word in "[x]\nName=日本".encode_utf16() {
        text.extend(word.to_le_bytes());
    }
    let mut ini = Ini::default();
    ini.apply("wide.ini", &decode_text(&text).unwrap()).unwrap();
    assert_eq!(ini.scalar("x", "name").unwrap().unwrap().value, "日本");
    text.push(0);
    assert!(decode_text(&text).is_err());
}

#[test]
fn installed_project_config_declares_its_game_mode_class() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let mut pak = Pak::open(&std::path::Path::new(&paks).join("pakchunk0-Windows.pak")).unwrap();
    let config = ProjectConfig::from_pak(&mut pak, "Meteorite", "Windows").unwrap();
    let mode = config
        .game_mode()
        .unwrap()
        .expect("source project declares a game mode");
    assert!(mode.path.starts_with("/Game/") || mode.path.starts_with("/Script/"));
    if let Some(out) = std::env::var_os("CAMPAIGN_EVOLVED_PROJECT_CONFIG_OUT") {
        std::fs::write(out,serde_json::to_vec_pretty(&serde_json::json!({
            "layers":config.layers,
            "game_mode":mode.path,
            "declared":{"file":mode.declared.file,"line":mode.declared.line,"value":mode.declared.value},
            "pawn_override":config.pawn_for_class(&mode).unwrap().map(|p|p.path),
        })).unwrap()).unwrap();
    }
    eprintln!(
        "declared source game mode {} ({}:{})",
        mode.path, mode.declared.file, mode.declared.line
    );
}
