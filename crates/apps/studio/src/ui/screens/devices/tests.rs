//! The page as it is used, headless. No job is started, and no `xcrun`,
//! `adb` or `git` is run.

use super::plan::{LABELS, STEPS};
use crate::app::commands::menu_bar::WindowItem;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App, Doc, shell_tests};
use crate::device_build::{ContentMode, State, Target};
use crate::headless::Headless;
use crate::script::{Button, Step};

const DEVICES: Page = Page::Link(LinkPage::Devices);

fn click(label: &str) -> Step {
    Step::Click(label.into(), Button::Left)
}

fn has(h: &Headless, label: &str) -> bool {
    h.scene.find(label).is_ok()
}

/// The page over an empty data folder.
fn page(h: &mut Headless, temp: &crate::app::map_cards_tests::Temp) -> App {
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    app.dispatch(Action::ShowHome);
    h.capture(&mut app, 3).unwrap();
    app
}

/// The devices at the left, the steps of the one picked, Content open while
/// the Halo 2 disc is missing, and the others under More.
#[test]
fn each_device_has_its_steps_and_opening_one_starts_nothing() {
    let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1280.0, 1400.0], 1.0) else {
        return;
    };
    let t = crate::app::map_cards_tests::Temp::new("devices-page");
    let mut app = page(&mut h, &t);
    h.step(&mut app, &click("###start-devices")).unwrap();
    h.capture(&mut app, 2).unwrap();
    for (i, label) in LABELS.iter().enumerate() {
        assert!(has(&h, &format!("{label}###device-target-{i}")), "{label}");
    }
    for step in STEPS {
        let title = step.title();
        assert!(has(&h, &format!("{title}###device-step-{}", title.to_lowercase())), "{title}");
    }
    for field in ["##device-iso", "##device-mappack", "##device-halo1", "##device-halo3"] {
        assert!(has(&h, field), "{field}: with no Halo 2 disc, Content is next and stands open");
    }
    for start in [
        "Build unsigned app###device-start-build",
        "Build, install and launch###device-start-install",
        "Launch installed app###device-start-run",
        "Launch with console###device-start-debug",
    ] {
        assert!(has(&h, start), "{start}");
    }
    assert!(!has(&h, "##device-destination"), "Apple's devices are picked from what was found");
    h.step(&mut app, &click("###device-pick")).unwrap();
    h.step(&mut app, &click("###menu-device-manual")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(has(&h, "##device-destination"));

    // The files beside the app keep their sources, which Data sends later.
    h.step(&mut app, &click("###device-content-1")).unwrap();
    assert!(has(&h, "##device-mappack"));

    h.step(&mut app, &click("Quest###device-target-2")).unwrap();
    h.capture(&mut app, 2).unwrap();
    for there in ["##device-destination", "Transfer Quest pack###device-start-data", "Build APK###device-start-build"] {
        assert!(has(&h, there), "{there}");
    }
    h.step(&mut app, &click("Build###device-step-build")).unwrap();
    assert!(has(&h, "###device-key-export"));
    assert!(has(&h, "###device-key-import"));

    h.step(&mut app, &click("Xbox###device-target-4")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(!has(&h, "Data###device-tool-data"));
    assert!(has(&h, "Build signed MSIX###device-start-build"));
    assert!(has(&h, "Reload screen###device-start-reload"));
    assert!(has(&h, "##device-xbox-keys"), "the signing folder is in Build");

    h.step(&mut app, &click("Quest viewer###device-target-3")).unwrap();
    h.capture(&mut app, 2).unwrap();
    for gone in ["##device-iso", "##device-screen", "Reload###device-tool-reload", "win:pane-devices-found"] {
        assert!(!has(&h, gone), "{gone}: the viewer takes no files");
    }
    assert!(has(&h, "Read device logs###device-start-debug"));

    // The menu brings the page back as it was left.
    app.dispatch(Action::ShowHome);
    h.capture(&mut app, 2).unwrap();
    app.window_menus.queued.push(WindowItem::DeviceBuilds);
    h.capture(&mut app, 3).unwrap();
    assert!(has(&h, "Read device logs###device-start-debug"));
    assert_eq!(app.device_build.state, State::Idle);
}

/// Data asks how the app on the device was built, unless it was installed
/// from here, and one with its files inside goes to Install.
#[test]
fn data_asks_how_the_app_was_built_and_sends_a_bundled_one_to_install() {
    let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1280.0, 1400.0], 1.0) else {
        return;
    };
    let t = crate::app::map_cards_tests::Temp::new("devices-data");
    let mut app = page(&mut h, &t);
    // A look that found nothing: no device, no custom map.
    app.device_build.scan.found = Some(Default::default());
    super::open(&mut app);
    h.capture(&mut app, 3).unwrap();
    assert!(has(&h, "###device-new-scenario"), "the pane says how to make a custom map");
    // Content folded, so Data's section is in sight.
    h.step(&mut app, &click("Content###device-step-content")).unwrap();
    h.step(&mut app, &click("Data###device-tool-data")).unwrap();
    assert!(has(&h, "###device-installed-0"));
    assert!(has(&h, "###device-installed-2"));
    assert!(!has(&h, "###device-install-instead"));
    h.step(&mut app, &click("###device-installed-1")).unwrap();
    h.capture(&mut app, 1).unwrap();
    assert!(has(&h, "###device-install-instead"));
    h.step(&mut app, &click("###device-install-instead")).unwrap();
    h.capture(&mut app, 1).unwrap();
    assert!(has(&h, "##device-signed"), "Install is open");
    assert!(!has(&h, "###device-installed-0"), "and Data is folded");

    app.device_build.record_install(Target::Ios, "", ContentMode::External);
    h.step(&mut app, &click("Data###device-tool-data")).unwrap();
    assert!(!has(&h, "###device-installed-0"), "an install from here is the answer");
    assert!(!has(&h, "###device-install-instead"));
    assert_eq!(app.device_build.state, State::Idle);
}

/// Devices is a page of the strip, one of it: the menu opens it over the
/// unsaved tag in front, which keeps its edits, and the tag's tab brings the
/// tag back as it was (docs/apps/studio/frame.md, "Pages and focus").
#[test]
fn the_page_leaves_the_unsaved_document_in_front_as_it_was() {
    let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 960.0], 1.0) else {
        return;
    };
    let t = shell_tests::Temp::new("devices-dirty");
    let mut app = shell_tests::app(&t.0);
    let kit = Doc::Tag(shell_tests::kit_id());
    app.dispatch(Action::OpenDoc(kit));
    shell_tests::set(&mut app, shell_tests::kit_id(), "count", serde_json::json!(9));
    h.capture(&mut app, 3).unwrap();
    assert!(app.doc_dirty(kit));
    let before = (app.scope(), app.front_doc());
    assert!(!has(&h, "##document-tabs>###page-devices"));
    for _ in 0..2 {
        h.step(&mut app, &click("##menu-row>###menus-head-7")).unwrap();
        h.step(&mut app, &click("###menu-device-builds")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), DEVICES);
        assert!(has(&h, "##document-tabs>###page-devices"));
        assert_eq!(app.frame_view()["body"], "page:devices");
        assert_eq!(app.front_doc(), Some(kit));
        assert!(app.doc_dirty(kit));
        assert_eq!(app.strip_pages().iter().filter(|p| **p == DEVICES).count(), 1);
    }

    app.dispatch(Action::FocusDoc(kit));
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), Page::Doc(kit));
    assert_eq!((app.scope(), app.front_doc()), before);
    assert!(app.doc_dirty(kit));
    assert!(has(&h, "##document-tabs>###page-devices"), "Devices stays in the strip");

    app.open_page("devices").unwrap();
    app.close_link_page(LinkPage::Devices);
    assert_eq!(app.front_page(), Page::Doc(kit), "closed, the page under it shows again");
}

/// It opens with nothing open at all, and a device asked for from elsewhere
/// opens it once with that one picked.
#[test]
fn a_device_asked_for_opens_the_page_once_with_nothing_open() {
    let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1100.0, 920.0], 1.0) else {
        return;
    };
    let t = crate::app::map_cards_tests::Temp::new("devices-home");
    let mut app = page(&mut h, &t);
    assert!(app.tabs().is_empty());
    super::open(&mut app);
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), DEVICES);
    assert_eq!(app.strip_pages(), [Page::Link(LinkPage::Home), DEVICES]);
    assert!(has(&h, "win:screen-devices"));
    app.close_link_page(LinkPage::Devices);
    assert!(app.home_front());

    app.device_build.open_target = Some(Target::Quest);
    h.capture(&mut app, 3).unwrap();
    assert_eq!(app.front_page(), DEVICES);
    assert!(app.device_build.open_target.is_none());
    assert!(has(&h, "Build APK###device-start-build"), "the Quest is picked");
    assert_eq!(app.device_build.state, State::Idle);
    app.dispatch(Action::ShowHome);
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Home), "and it does not come back by itself");
}
