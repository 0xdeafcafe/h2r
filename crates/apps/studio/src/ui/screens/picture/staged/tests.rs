#[test]
fn the_two_views_use_the_staged_pixels_and_leave_them_intact() {
    use super::*;

    let before = [70, 80, 90, 0, 100, 110, 120, 128, 130, 140, 150, 255];
    let source = Staged {
        file: "relay_paint.png".into(),
        format: "PNG",
        width: 3,
        height: 1,
        rgba: Arc::from(before),
        revision: 1,
        alpha: true,
    };
    assert_eq!(unavailable(Some(&source), 4), None);
    assert_eq!(picture(&source, true).rgba, [0, 0, 0, 255, 128, 128, 128, 255, 255, 255, 255, 255]);
    assert_eq!(picture(&source, false).rgba, [80, 80, 80, 255, 110, 115, 120, 255, 130, 140, 150, 255]);
    assert_eq!(&*source.rgba, &before);

    let opaque = Staged { rgba: Arc::from([70, 80, 90, 255]), width: 1, alpha: false, ..source };
    assert_eq!(picture(&opaque, false).rgba, [70, 80, 90, 255]);
    assert_eq!(picture(&opaque, true).rgba, [255; 4]);
    assert!(unavailable(Some(&opaque), 0).is_some());
    let incomplete = Staged { width: 2, ..opaque };
    assert!(unavailable(Some(&incomplete), 4).is_some());
}

#[test]
fn changing_the_source_resets_its_view() {
    use super::*;

    let mut preview = Preview::default();
    assert!(preview.set_revision(Some(1)));
    preview.view.step(true);
    preview.alpha = true;
    let zoom = preview.view.zoom();

    assert!(!preview.set_revision(Some(1)));
    assert!(preview.alpha);
    assert_eq!(preview.view.zoom(), zoom);

    assert!(preview.set_revision(Some(2)));
    assert!(!preview.alpha);
    assert_eq!(preview.view, View::default());
    assert!(preview.set_revision(None));
    assert!(!preview.set_revision(None));
}

#[test]
fn the_preview_controls_choose_a_file_switch_channel_and_change_zoom() {
    use dear_imgui_rs::Condition;

    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::ui::kit;

    fn frame(h: &mut Headless, preview: &mut Preview, loaded: bool) -> bool {
        let mut choose = false;
        h.draw(|ui| {
            kit::begin_frame(ui);
            ui.window("Staged picture")
                .position([0.0; 2], Condition::Always)
                .size([560.0, 420.0], Condition::Always)
                .build(|| {
                    let off = (!loaded).then_some(CHOOSE_FIRST);
                    preview.zoom_tools(ui, off);
                    let button = Button::new("make-staged-choose", "Choose file…", "Choose a file");
                    let mut parts = Dock::new(ui, Area::here(ui, [520.0, 340.0]));
                    let file = if loaded { "relay_paint.png" } else { "" };
                    let channels = tabs::switch_width(ui, &CHANNELS);
                    choose = parts.top(size::PANE_TOOLS, |area| preview.source(ui, area, file, button, channels, off)).unwrap_or_default();
                    if loaded {
                        parts.fill(|area| preview.canvas(ui, area, [512, 512], None));
                    }
                });
            kit::end_frame(ui);
        })
        .unwrap();
        choose
    }

    fn click(h: &mut Headless, preview: &mut Preview, loaded: bool, item: &str) -> bool {
        let (_, at) = h.scene.find(item).unwrap();
        let mut chose = false;
        for down in [false, true, false] {
            h.mouse(at, down);
            chose |= frame(h, preview, loaded);
        }
        chose
    }

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([600.0, 460.0], 1.0).unwrap();
    let mut preview = Preview::default();

    assert!(!frame(&mut h, &mut preview, false));
    assert!(!frame(&mut h, &mut preview, false));
    assert!(!click(&mut h, &mut preview, false, "##make-staged-channel-1"));
    assert!(!preview.alpha);
    assert!(click(&mut h, &mut preview, false, "##make-staged-choose"));

    assert!(!frame(&mut h, &mut preview, true));
    assert!(h.scene.find("##make-staged-picture").is_ok());
    let fit = preview.view.zoom();

    assert!(!click(&mut h, &mut preview, true, "##make-staged-channel-1"));
    assert!(preview.alpha);
    assert_eq!(preview.view.zoom(), fit);

    assert!(!click(&mut h, &mut preview, true, "##make-staged-zoom-in"));
    let nearer = preview.view.zoom();
    assert!(nearer > fit);
    assert!(!click(&mut h, &mut preview, true, "##make-staged-zoom-out"));
    assert!(preview.view.zoom() < nearer);

    assert!(!click(&mut h, &mut preview, true, "##make-staged-zoom-in"));
    assert!(!click(&mut h, &mut preview, true, "##make-staged-fit"));
    assert_eq!(preview.view.zoom(), fit);
    assert!(preview.alpha);
    assert!(h.scene.find("##make-staged-picture").is_ok());
}
