use super::*;
use crate::ui_kit::layout::{self, Rules};
use crate::ui_kit::page::{Focus, ListEffect, Page};
use crate::ui_kit::preview::From;
use crate::ui_kit::spec::check_fallback;

const FRESH: Run = Run {
    vr_on: false,
    switched: false,
    asking: false,
};

fn offer() -> Arc<Offer> {
    Arc::new(Offer::new(Arc::new(Store::defaults(&[&VR_ON_HEADSET]))))
}

/// The question on screen, as the driver leaves it after the open.
fn shown(offer: &Offer) {
    offer.state().question.as_mut().unwrap().screen = Screen::Open(42);
}

fn device(serial: &str, state: &str) -> Device {
    Device {
        serial: serial.into(),
        state: state.into(),
        adb: true,
    }
}

/// A held from before the dialog opened (a jump) does not choose row 0;
/// released and pressed again, it does. A d-pad held from before moves
/// nothing either.
#[test]
fn a_button_held_from_before_the_dialog_opened_is_dropped_until_pressed_again() {
    let pads = Arc::new(Mutex::new(PadHeld::default()));
    let mut o = Offer::new(Arc::new(Store::defaults(&[&VR_ON_HEADSET])));
    let read = Arc::clone(&pads);
    o.pads = Arc::new(move || *read.lock().unwrap());
    let o = Arc::new(o);
    let pad = |held: u16| pads.lock().unwrap().read(held);
    // Jumping, and holding down on the d-pad, as the headset attaches.
    pad(Input::A.bit() | Input::Down.bit());
    o.knock("2G0YC1");
    o.latch.arm((o.pads)());
    shown(&o);
    let page = o.page();
    let mut focus = Focus::default();
    assert_eq!(page.step(&mut focus, Input::Down), ListEffect::Hook);
    assert_eq!(page.step(&mut focus, Input::A), ListEffect::Hook);
    assert_eq!(focus, Focus(0));
    assert_eq!(o.reply().dialog.answer, None);
    assert_eq!(o.reply().dialog.state, DialogState::Open);
    // Still held over more reads: still dropped.
    pad(Input::A.bit() | Input::Down.bit());
    assert_eq!(page.step(&mut focus, Input::A), ListEffect::Hook);
    assert_eq!(o.reply().dialog.answer, None);
    // A released, then pressed again: row 0 is chosen.
    pad(Input::Down.bit());
    pad(Input::A.bit() | Input::Down.bit());
    assert!(matches!(
        page.step(&mut focus, Input::A),
        ListEffect::Action | ListEffect::Close
    ));
    assert_eq!(o.reply().dialog.answer, Some(Choice::Switch));
}

#[test]
fn ask_shows_the_dialog_always_switches_never_ignores() {
    assert_eq!(decide(OnHeadset::Ask, FRESH), Action::Ask);
    assert_eq!(decide(OnHeadset::Always, FRESH), Action::Switch);
    assert_eq!(decide(OnHeadset::Never, FRESH), Action::Ignore);
}

#[test]
fn a_knock_does_nothing_with_vr_on_a_headset_switched_or_a_question_up() {
    for on in [OnHeadset::Ask, OnHeadset::Always] {
        for run in [
            Run {
                vr_on: true,
                ..FRESH
            },
            Run {
                switched: true,
                ..FRESH
            },
            Run {
                asking: true,
                ..FRESH
            },
        ] {
            assert_eq!(decide(on, run), Action::Ignore, "{on:?} {run:?}");
        }
    }
}

#[test]
fn each_answer_saves_what_it_says_and_switches_when_it_says() {
    assert_eq!(answer_effect(Some(Choice::Switch)), (None, true));
    assert_eq!(
        answer_effect(Some(Choice::Always)),
        (Some(OnHeadset::Always), true)
    );
    assert_eq!(answer_effect(Some(Choice::NotNow)), (None, false));
    assert_eq!(
        answer_effect(Some(Choice::Never)),
        (Some(OnHeadset::Never), false)
    );
    // B is "Not now".
    assert_eq!(answer_effect(None), (None, false));
}

#[test]
fn a_second_knock_after_not_now_asks_again() {
    let o = offer();
    assert_eq!(o.knock("2G0YC1"), Action::Ask);
    // A second attach while the question waits asks nothing more.
    assert_eq!(o.knock("2G0YC1"), Action::Ignore);
    shown(&o);
    assert!(o.answer(Some(Choice::NotNow)));
    assert!(o.close(42).is_none());
    assert_eq!(o.knock("2G0YC1"), Action::Ask);
    assert_eq!(OnHeadset::of(&o.store), OnHeadset::Ask);
}

#[test]
fn after_dont_ask_again_a_knock_asks_nothing() {
    let o = offer();
    assert_eq!(o.knock("2G0YC1"), Action::Ask);
    shown(&o);
    assert!(o.answer(Some(Choice::Never)));
    o.close(42);
    assert_eq!(OnHeadset::of(&o.store), OnHeadset::Never);
    assert_eq!(o.knock("2G0YC1"), Action::Ignore);
    assert_eq!(o.knock("OTHER"), Action::Ignore);
    assert_eq!(o.reply().setting, "never");
}

#[test]
fn always_switch_automatically_saves_always() {
    let o = offer();
    assert_eq!(o.knock("2G0YC1"), Action::Ask);
    shown(&o);
    assert!(o.answer(Some(Choice::Always)));
    o.close(42);
    assert_eq!(OnHeadset::of(&o.store), OnHeadset::Always);
    // No question is waiting for a second answer.
    assert!(!o.answer(Some(Choice::Switch)));
}

#[test]
fn b_closes_the_question_as_not_now() {
    let o = offer();
    o.knock("2G0YC1");
    shown(&o);
    o.close(42);
    let reply = o.reply();
    assert_eq!(reply.dialog.state, DialogState::None);
    assert_eq!(reply.dialog.answer, None);
    assert_eq!(reply.setting, "ask");
    assert_eq!(o.knock("2G0YC1"), Action::Ask);
    assert_eq!(o.reply().dialog.state, DialogState::Queued);
}

#[test]
fn adb_devices_is_read_line_by_line() {
    let text = "* daemon not running; starting now at tcp:5037\n* daemon started successfully\n\
                List of devices attached\n2G0YC1\tdevice\nR58M\tunauthorized\nemulator-5554\toffline\n\n";
    assert_eq!(
        parse_devices(text),
        vec![
            device("2G0YC1", "device"),
            device("R58M", "unauthorized"),
            device("emulator-5554", "offline"),
        ]
    );
    assert!(parse_devices("List of devices attached\n\n").is_empty());
    assert!(parse_devices("").is_empty());
    // `adb devices -l`'s extra fields are left out.
    assert_eq!(
        parse_devices(
            "List of devices attached\n2G0YC1         device usb:1-1 product:eureka model:Quest_3\n"
        ),
        vec![device("2G0YC1", "device")]
    );
}

#[test]
fn an_attach_is_a_headset_newly_ready() {
    let none: Vec<Device> = Vec::new();
    let ready = vec![device("A", "device")];
    // Present at boot: the first poll sees it new.
    assert_eq!(attaches(&none, &ready), vec!["A".to_owned()]);
    // Still there: nothing.
    assert!(attaches(&ready, &ready).is_empty());
    // Unauthorised, then allowed: an attach.
    assert_eq!(
        attaches(&[device("A", "unauthorized")], &ready),
        vec!["A".to_owned()]
    );
    // Not ready yet: nothing.
    assert!(attaches(&none, &[device("A", "unauthorized")]).is_empty());
    // Unplugged and plugged back in: an attach again.
    assert!(attaches(&ready, &none).is_empty());
    assert_eq!(attaches(&none, &ready), vec!["A".to_owned()]);
}

#[test]
fn the_dialog_has_four_answers_and_fits() {
    for (inputs, wanted) in [
        (vec![Input::A], Some(Choice::Switch)),
        (vec![Input::Down, Input::A], Some(Choice::Always)),
        (
            vec![Input::Down, Input::Down, Input::A],
            Some(Choice::NotNow),
        ),
        (
            vec![Input::Down, Input::Down, Input::Down, Input::A],
            Some(Choice::Never),
        ),
        (vec![Input::B], None),
    ] {
        let o = offer();
        o.knock("2G0YC1");
        shown(&o);
        let page = o.page();
        let mut focus = Focus::default();
        let spec = page.spec(&focus);
        let labels: Vec<_> = spec.rows.iter().map(|r| r.label.clone()).collect();
        assert_eq!(labels, LABELS);
        assert!(check_fallback(&spec).is_empty());
        let effect = inputs.into_iter().map(|i| page.step(&mut focus, i)).last();
        assert!(matches!(
            effect,
            Some(ListEffect::Action | ListEffect::Close)
        ));
        o.close(42);
        assert_eq!(o.reply().dialog.answer, wanted);
    }
    let o = offer();
    for focus in [Focus(0), Focus(3)] {
        let spec = o.page().spec(&focus);
        let preview = From::Synthetic;
        let v = preview.view(&spec, "test").unwrap();
        let report = layout::check(&v, preview.source(), &Rules::for_spec(&spec));
        assert!(report.issues.is_empty(), "{:?}", report.issues);
        let body = v.widget("body").unwrap().text().unwrap();
        assert_eq!(body.lines().count(), 1, "{body}");
    }
}

#[test]
fn the_driver_uses_the_ui_update_point() {
    let mut registry = hooks::Registry::new(hooks::Switches::defaults());
    install(&mut registry, &agent::Agent::new(), None, false).unwrap();
    let plan = registry.build(&hooks::Base).unwrap().text();
    assert!(
        plan.lines()
            .any(|l| l.contains("UI_UPDATE") && l.contains("VR headset question")),
        "{plan}"
    );
}

/// A game started from Finder has no shell PATH: adb is still looked for in
/// the SDK, Android Studio's and Homebrew's places, after the PATH's.
#[test]
fn adb_is_looked_for_past_the_path_where_android_tools_install() {
    let got = adb_candidates(
        Some(OsString::from("/usr/bin:/bin")),
        Some(OsString::from("/sdk")),
        None,
        Some(OsString::from("/Users/me")),
    );
    let want: Vec<PathBuf> = [
        "/usr/bin/adb",
        "/bin/adb",
        "/sdk/platform-tools/adb",
        "/Users/me/Library/Android/sdk/platform-tools/adb",
        "/opt/homebrew/bin/adb",
        "/usr/local/bin/adb",
    ]
    .map(PathBuf::from)
    .to_vec();
    assert_eq!(got, want);
    let bare = adb_candidates(None, None, None, None);
    assert_eq!(bare, ["/opt/homebrew/bin/adb", "/usr/local/bin/adb"].map(PathBuf::from).to_vec());
}

/// A captured-style `ioreg -p IOUSB -l -w0`: a Quest and a keyboard.
const IOREG: &str = r#"+-o Root  <class IORegistryEntry, id 0x100000100, retain 25>
  +-o AppleT8103USBXHCI@00000000  <class AppleT8103USBXHCI, id 0x100000a1f, registered, matched, active, busy 0 (1 ms), retain 20>
    +-o Quest 3@00100000  <class IOUSBHostDevice, id 0x100003c2e, registered, matched, active, busy 0 (3 ms), retain 30>
      | {
      |   "sessionID" = 1234
      |   "idProduct" = 8199
      |   "idVendor" = 10291
      |   "USB Product Name" = "Quest 3"
      |   "USB Serial Number" = "2G0YC1ZF8B0123"
      |   "locationID" = 1048576
      | }
    +-o Apple Keyboard@00200000  <class IOUSBHostDevice, id 0x100003c30, registered, matched, active, busy 0 (3 ms), retain 30>
      | {
      |   "idProduct" = 641
      |   "idVendor" = 1452
      |   "USB Serial Number" = "KBD0001"
      |   "locationID" = 2097152
      | }
    +-o Quest 2@00300000  <class IOUSBHostDevice, id 0x100003c31, registered, matched, active, busy 0 (3 ms), retain 30>
      | {
      |   "idVendor" = 10291
      |   "locationID" = 3145728
      | }
"#;

#[test]
fn ioreg_lists_the_meta_devices_with_their_serials_and_no_adb() {
    let found = parse_ioreg(IOREG);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].serial, "2G0YC1ZF8B0123");
    assert_eq!(found[1].serial, "usb-3145728", "no serial: the location");
    assert!(found.iter().all(|d| d.state == "device" && !d.adb));
    assert_eq!(attaches(&[], &found).len(), 2);
    assert!(parse_ioreg("").is_empty());
}

#[test]
fn the_no_adb_body_fits_the_dialog_width() {
    use crate::ui_kit::{dialog, text_fit};
    let room = i32::from(dialog::RIGHT - dialog::LEFT);
    assert!(text_fit::width(body(false)) <= room, "{}", text_fit::width(body(false)));
    assert!(body(false).starts_with(body(true)));
}

#[test]
fn a_knock_without_adb_asks_with_its_own_body() {
    let o = offer();
    assert_eq!(o.knock_via("usb-1", false), Action::Ask);
    assert!(!o.state().question.as_ref().unwrap().adb);
}

#[test]
fn a_knock_is_for_the_first_headset_adb_sees_ready() {
    let mut usb = device("usb-1", "device");
    usb.adb = false;
    assert_eq!(knock_target(&[]), None);
    assert_eq!(knock_target(&[device("A", "unauthorized"), usb.clone()]), None);
    assert_eq!(
        knock_target(&[device("A", "unauthorized"), usb, device("B", "device")]),
        Some("B".into())
    );
}

#[test]
fn only_a_post_to_knock_is_a_knock() {
    assert!(is_knock("POST /knock HTTP/1.1\r\nHost: 127.0.0.1:8772\r\n\r\n"));
    assert!(!is_knock("GET /knock HTTP/1.1\r\n\r\n"));
    assert!(!is_knock("POST /other HTTP/1.1\r\n\r\n"));
    assert!(!is_knock(""));
}

#[test]
fn the_listener_answers_a_knock_and_ignores_anything_else() {
    use std::sync::atomic::AtomicUsize;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let knocks = Arc::new(AtomicUsize::new(0));
    let (flag, count) = (Arc::clone(&stop), Arc::clone(&knocks));
    let server = std::thread::spawn(move || {
        serve_knocks(listener, &flag, || {
            count.fetch_add(1, Ordering::SeqCst);
        })
    });
    let send = |request: &str| {
        let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        c.write_all(request.as_bytes()).unwrap();
        let mut reply = String::new();
        c.read_to_string(&mut reply).unwrap();
        reply
    };
    assert!(send("GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 400"));
    assert_eq!(knocks.load(Ordering::SeqCst), 0);
    assert!(send("POST /knock HTTP/1.1\r\nContent-Length: 0\r\n\r\n").starts_with("HTTP/1.1 204"));
    // The answer goes out before the knock is counted: count once it has ended.
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    assert_eq!(knocks.load(Ordering::SeqCst), 1);
}

/// Plugging a headset in is not a knock: the devices list changes and no
/// question is queued.
#[test]
fn plugging_a_headset_in_asks_nothing_until_it_knocks() {
    let o = offer();
    o.state().devices = vec![device("2G0YC1", "device")];
    assert_eq!(o.reply().dialog.state, DialogState::None);
    assert!(o.state().question.is_none());
    assert_eq!(knock_target(&o.state().devices), Some("2G0YC1".into()));
    assert_eq!(o.knock("2G0YC1"), Action::Ask);
    assert_eq!(o.reply().dialog.state, DialogState::Queued);
}

#[test]
fn a_knock_with_always_switches_and_with_never_does_nothing() {
    let o = offer();
    o.store
        .set(VR_ON_HEADSET.key, SettingValue::Int(VR_ON_HEADSET_NEVER))
        .unwrap();
    assert_eq!(o.knock("2G0YC1"), Action::Ignore);
    assert!(o.state().question.is_none());
    o.store
        .set(VR_ON_HEADSET.key, SettingValue::Int(VR_ON_HEADSET_ALWAYS))
        .unwrap();
    assert_eq!(o.knock("2G0YC1"), Action::Switch);
}
