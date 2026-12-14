use super::*;
use std::fs;

const DEVICECTL: &str = r#"{"result":{"devices":[
 {"identifier":"AAAA-1","deviceProperties":{"name":"Ana's iPhone","osVersionNumber":"18.1"},
  "hardwareProperties":{"deviceType":"iPhone","platform":"iOS","udid":"00008110-0001"},
  "connectionProperties":{"pairingState":"paired","tunnelState":"connected"}},
 {"identifier":"BBBB-2","deviceProperties":{"name":"Living Room"},
  "hardwareProperties":{"deviceType":"appleTV","platform":"tvOS","udid":"00008110-0002"},
  "connectionProperties":{"pairingState":"paired","tunnelState":"unavailable"}},
 {"identifier":"CCCC-3","deviceProperties":{"name":"Goggles"},
  "hardwareProperties":{"deviceType":"realityDevice","platform":"xrOS"},
  "connectionProperties":{"pairingState":"unpaired"}},
 {"identifier":"DDDD-4","hardwareProperties":{"deviceType":"watch","platform":"watchOS"}}
]}}"#;

#[test]
fn devicectl_lists_apple_hardware_with_the_target_each_fits() {
    let list = parse_devicectl(DEVICECTL).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!((list[0].id.as_str(), list[0].target, list[0].state.as_str()), ("00008110-0001", Some(Target::Ios), "connected"));
    assert_eq!(list[0].name, "Ana's iPhone");
    assert_eq!((list[1].kind.as_str(), list[1].target, list[1].state.as_str()), ("Apple TV", Some(Target::Tvos), "paired"));
    // No UDID: the identifier. No recipe builds for Vision.
    assert_eq!((list[2].id.as_str(), list[2].target), ("CCCC-3", None));
    assert!(parse_devicectl("{}").is_err());
    assert!(parse_devicectl("nope").is_err());
}

#[test]
fn simctl_lists_available_simulators_by_runtime() {
    let text = r#"{"devices":{
      "com.apple.CoreSimulator.SimRuntime.iOS-17-5":[
        {"name":"iPhone 15","udid":"U1","state":"Booted","isAvailable":true},
        {"name":"iPad Air","udid":"U2","state":"Shutdown","isAvailable":true},
        {"name":"Old","udid":"U3","state":"Shutdown","isAvailable":false}],
      "com.apple.CoreSimulator.SimRuntime.tvOS-17-5":[
        {"name":"Apple TV 4K","udid":"U4","state":"Shutdown","isAvailable":true}],
      "com.apple.CoreSimulator.SimRuntime.watchOS-10-5":[
        {"name":"Watch","udid":"U5","state":"Shutdown","isAvailable":true}]}}"#;
    let list = parse_simctl(text).unwrap();
    let ids: Vec<_> = list.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["U4", "U2", "U1"]);
    assert!(list.iter().all(|d| d.simulator));
    let phone = list.iter().find(|d| d.id == "U1").unwrap();
    assert_eq!((phone.os.as_str(), phone.state.as_str(), phone.target), ("17.5", "booted", Some(Target::Ios)));
    assert_eq!(list.iter().find(|d| d.id == "U2").unwrap().kind, "iPad");
    assert!(parse_simctl("[]").is_err());
}

#[test]
fn xbox_lists_only_the_configured_console_without_credentials() {
    assert_eq!(xbox_consoles(Some(" 192.0.2.1 ")).len(), 1);
    assert_eq!(xbox_consoles(Some("192.0.2.1"))[0].id, "192.0.2.1");
    assert_eq!(xbox_consoles(Some("192.0.2.1"))[0].target, Some(Target::Xbox));
    assert!(xbox_consoles(Some("user:pw@192.0.2.1")).is_empty());
    assert!(xbox_consoles(Some(" ")).is_empty());
    assert!(xbox_consoles(None).is_empty());
}

#[test]
fn content_detection_finds_discs_store_levels_and_custom_maps() {
    let root = std::env::temp_dir().join(format!("h2-device-content-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = root.join("data");
    let levels = data.join("tags/halo3/levels");
    fs::create_dir_all(&levels).unwrap();
    fs::write(levels.join("guardian.toml"), "").unwrap();
    fs::write(levels.join("construct.toml"), "").unwrap();
    fs::write(levels.join("notes.txt"), "").unwrap();
    fs::create_dir_all(data.join("tags/halo1/levels")).unwrap();
    fs::create_dir_all(data.join("maps/my_arena")).unwrap();
    fs::create_dir_all(data.join("maps/cache")).unwrap();
    fs::write(data.join("maps/loose.map"), "").unwrap();
    fs::create_dir_all(data.join("packages/mine")).unwrap();
    let iso = root.join("halo2.iso");
    fs::write(&iso, "").unwrap();
    let h3 = root.join("halo3.iso");
    fs::write(&h3, "").unwrap();
    let ce = root.join("ce-maps");
    fs::create_dir_all(&ce).unwrap();

    let found = detect_content(
        &data,
        &[(Kind::Halo2Xbox, iso.clone()), (Kind::Halo3Xbox, h3.clone()), (Kind::Halo1Ce, ce)],
    );
    let slots: Vec<_> = found.iter().filter(|c| c.origin == "disc").map(|c| c.slot).collect();
    assert_eq!(slots, [Some(Slot::Halo2), Some(Slot::Halo3), None]);
    let store: Vec<_> = found.iter().filter(|c| c.origin == "store").collect();
    assert_eq!(store.len(), 1, "an empty Halo 1 store is not listed");
    assert_eq!((store[0].game.as_str(), store[0].levels.clone()), ("Halo 3", vec!["construct".to_owned(), "guardian".to_owned()]));
    let custom: Vec<_> = found.iter().filter(|c| c.origin == "package").map(|c| c.label.as_str()).collect();
    assert_eq!(custom, ["loose.map", "my_arena", "mine"]);
    assert!(detect_content(&root.join("missing"), &[]).is_empty());
    let _ = fs::remove_dir_all(&root);
}
