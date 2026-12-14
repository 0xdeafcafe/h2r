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
 {"identifier":"DDDD-4","hardwareProperties":{"deviceType":"watch","platform":"watchOS"}},
 {"identifier":"EEEE-5","deviceProperties":{"name":"Desk iPad"},
  "hardwareProperties":{"deviceType":"iPad","platform":"iOS","udid":"00008110-0005"},
  "connectionProperties":{"pairingState":"paired","tunnelState":"disconnected"}},
 {"identifier":"FFFF-6","deviceProperties":{"name":"Sim Phone"},
  "hardwareProperties":{"deviceType":"iPhone","platform":"iOS","reality":"simulated","udid":"SIM-6"},
  "connectionProperties":{"pairingState":"paired","tunnelState":"connected"}}
]}}"#;

fn found(devices: Vec<Device>) -> Found {
    Found { devices, apple_listed: true, ..Default::default() }
}

#[test]
fn devicectl_lists_apple_hardware_with_stable_ids_and_why_it_is_unavailable() {
    let list = parse_devicectl(DEVICECTL).unwrap();
    assert_eq!(list.len(), 5);
    let phone = &list[0];
    assert_eq!((phone.id.as_str(), phone.target, phone.state.as_str()), ("00008110-0001", Some(Target::Ios), "connected"));
    assert_eq!(phone.aliases, ["Ana's iPhone", "AAAA-1"]);
    assert_eq!(phone.unavailable, None);
    let tv = &list[1];
    assert_eq!((tv.kind.as_str(), tv.target, tv.state.as_str()), ("Apple TV", Some(Target::Tvos), "unavailable"));
    assert!(tv.unavailable.as_deref().unwrap().starts_with("Unavailable"));
    // No UDID: the identifier. No recipe builds for Vision.
    assert_eq!((list[2].id.as_str(), list[2].target), ("CCCC-3", None));
    assert!(list[2].unavailable.is_some());
    // Paired and not unavailable is what h2_devices accepts.
    assert_eq!(list[3].unavailable, None);
    let sim = &list[4];
    assert!(sim.simulator);
    assert_eq!(sim.unavailable.as_deref(), Some(SIMULATOR));
    assert!(parse_devicectl("{}").is_err());
    assert!(parse_devicectl("nope").is_err());
}

#[test]
fn simctl_lists_simulators_as_unavailable_with_the_reason() {
    let text = r#"{"devices":{
      "com.apple.CoreSimulator.SimRuntime.iOS-17-5":[
        {"name":"iPhone 15","udid":"U1","state":"Booted","isAvailable":true},
        {"name":"iPad Air","udid":"U2","state":"Shutdown","isAvailable":true},
        {"name":"Old","udid":"U3","state":"Shutdown","isAvailable":false}],
      "com.apple.CoreSimulator.SimRuntime.tvOS-17-5":[
        {"name":"Apple TV 4K","udid":"U4","state":"Shutdown","isAvailable":true}],
      "com.apple.CoreSimulator.SimRuntime.watchOS-10-5":[
        {"name":"Watch","udid":"U5","state":"Shutdown","isAvailable":true}]}}"#;
    let mut list = parse_simctl(text).unwrap();
    sort_devices(&mut list);
    let ids: Vec<_> = list.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["U4", "U2", "U1"]);
    assert!(list.iter().all(|d| d.simulator && d.unavailable.is_some()));
    let phone = list.iter().find(|d| d.id == "U1").unwrap();
    assert_eq!((phone.os.as_str(), phone.state.as_str(), phone.target), ("17.5", "booted", Some(Target::Ios)));
    assert_eq!(list.iter().find(|d| d.id == "U2").unwrap().kind, "iPad");
    assert!(parse_simctl("[]").is_err());
}

#[test]
fn a_refresh_keeps_the_order_and_ids_of_the_same_devices() {
    let mut first = parse_devicectl(DEVICECTL).unwrap();
    let mut again = first.clone();
    again.reverse();
    sort_devices(&mut first);
    sort_devices(&mut again);
    assert_eq!(first, again);
    // Hardware before simulators.
    assert!(!first[0].simulator && first.last().unwrap().simulator);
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
fn destination_takes_the_single_device_asks_for_a_pick_and_refuses_stale_ones() {
    let list = parse_devicectl(DEVICECTL).unwrap();
    let one = found(list.clone());
    // Single: blank becomes the one available iPhone or iPad by UDID.
    // (The iPad's tunnel is disconnected, not unavailable, so two answer.)
    let phones: Vec<Device> = list.iter().filter(|d| d.id != "00008110-0005").cloned().collect();
    assert_eq!(
        destination(Some(&found(phones)), Target::Ios, " "),
        Ok(Destination::Device("00008110-0001".into()))
    );
    // Multiple: a pick is needed.
    assert!(destination(Some(&one), Target::Ios, "").unwrap_err().contains("2 devices"));
    // A name or identifier resolves to the stable id.
    assert_eq!(
        destination(Some(&one), Target::Ios, "Ana's iPhone"),
        Ok(Destination::Device("00008110-0001".into()))
    );
    assert_eq!(destination(Some(&one), Target::Ios, "EEEE-5"), Ok(Destination::Device("00008110-0005".into())));
    // Stale: unavailable now, or gone from the list.
    assert!(destination(Some(&one), Target::Tvos, "00008110-0002").unwrap_err().starts_with("Living Room: Unavailable"));
    assert!(destination(Some(&one), Target::Tvos, "").unwrap_err().starts_with("No paired Apple TV"));
    assert!(destination(Some(&one), Target::Ios, "Old Phone").unwrap_err().contains("not among"));
    // A simulator is never a destination.
    assert!(destination(Some(&one), Target::Ios, "SIM-6").unwrap_err().contains("Simulator"));
    // Another target's device does not answer.
    assert!(destination(Some(&one), Target::Tvos, "Ana's iPhone").is_err());
    // No lookup, a failed devicectl, or not Apple: as typed.
    assert_eq!(destination(None, Target::Ios, "x"), Ok(Destination::AsTyped));
    let failed = Found { devices: list, ..Default::default() };
    assert_eq!(destination(Some(&failed), Target::Ios, ""), Ok(Destination::AsTyped));
    assert_eq!(destination(Some(&one), Target::Xbox, ""), Ok(Destination::AsTyped));
}

#[test]
fn content_detection_finds_discs_store_levels_and_custom_maps() {
    let root = std::env::temp_dir().join(format!("h2-device-content-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let data = root.join("data");
    let h3_store = data.join("tags/halo3");
    fs::create_dir_all(h3_store.join("levels")).unwrap();
    fs::write(h3_store.join("levels/guardian.toml"), "").unwrap();
    fs::write(h3_store.join("levels/construct.toml"), "").unwrap();
    fs::write(h3_store.join("levels/notes.txt"), "").unwrap();
    fs::write(h3_store.join("sources.txt"), "xbox360\tabc\thalo3.iso\tconstruct,guardian\n").unwrap();
    let h1_store = data.join("tags/halo1");
    fs::create_dir_all(h1_store.join("levels")).unwrap();
    fs::write(h1_store.join("levels/a10.toml"), "").unwrap();
    fs::write(h1_store.join("sources.txt"), "xbox\tdef\thalo1-elsewhere.iso\ta10\n").unwrap();
    fs::create_dir_all(data.join("maps/my_arena")).unwrap();
    fs::create_dir_all(data.join("maps/cache")).unwrap();
    fs::write(data.join("maps/loose.map"), "").unwrap();
    fs::create_dir_all(data.join("packages/mine")).unwrap();
    fs::write(data.join("packages/set.toml"), "").unwrap();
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
    let discs: Vec<_> = found.iter().filter(|c| c.origin == "disc").collect();
    assert_eq!(discs.iter().map(|c| c.slot).collect::<Vec<_>>(), [Some(Slot::Halo2), Some(Slot::Halo3), None]);
    assert!(discs[2].unavailable.is_some(), "a folder of maps says why");
    let store: Vec<_> = found.iter().filter(|c| c.origin == "store").collect();
    assert_eq!(store.len(), 2);
    // Halo 1 came from an image not in the disc folder: listed with why.
    assert_eq!(store[0].game, "Halo 1");
    assert_eq!(store[0].carry, None);
    assert!(store[0].unavailable.as_deref().unwrap().contains("halo1-elsewhere.iso"));
    // Halo 3's source is in the disc folder: carried by the recipe's halo3=.
    assert_eq!(store[1].levels, ["construct", "guardian"]);
    assert_eq!(store[1].carry, Some(Carry { game: CarryGame::Halo3, iso: h3.clone(), levels: 2 }));
    assert_eq!(store[1].json()["carried_as"], "halo3");
    let custom: Vec<_> = found.iter().filter(|c| c.origin == "package").collect();
    assert_eq!(custom.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["loose.map", "my_arena", "mine"]);
    assert!(custom.iter().all(|c| c.unavailable.is_some() && c.carry.is_none()));

    // The carry step fills halo3= and leaves halo1 blank.
    let look = Found { content: found, ..Default::default() };
    let mut opts = crate::device_build::Options { target: Target::Xbox, ..Default::default() };
    opts.carry(Action::Build, &look.carries()).unwrap();
    assert_eq!(opts.halo3, h3.display().to_string());
    assert!(opts.halo1.is_empty());

    assert!(detect_content(&root.join("missing"), &[]).is_empty());
    let _ = fs::remove_dir_all(&root);
}
