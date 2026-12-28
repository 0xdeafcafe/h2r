//! Cursors and buttons, each view at 1440x900 and 1000x700. Pictures go
//! to `<temp>/studio-frame-shots/{cursors,cursors-vr,buttons}-<w>x<h>.png`.
use super::narrow_pages::checked_to;
use super::package_shots::click;
use super::*;
use crate::app::controls::View;
use crate::app::{package_doc, shell_tests::Temp};

/// Each size starts with a fresh working package. Use the same controls
/// as the window and check the page at the end of the interaction.
fn picture(name: &str, exercise: impl Fn(&mut Headless, &mut App)) {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = super::frame_shots::out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    for size in [[1440.0, 900.0], [1000.0, 700.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let t = Temp::new(&format!("controls-{name}-{}", size[0]));
        package_doc::new(&t.0, "ui-tweaks", "UI tweaks").unwrap();
        package_doc::edit_target(&t.0, Some("ui-tweaks"), false).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.clone());
        app.open_page("controls").unwrap();
        app.controls_open(View::Screen).unwrap();
        app.controls.cursor = 1; // Covenant
        app.controls.button = 2; // PlayStation
        app.controls.unit = 0;
        h.frames(&mut app, 4).unwrap();
        exercise(&mut h, &mut app);
        h.step(&mut app, &Step::Move("2,2".into())).unwrap();
        let path = dir.join(format!("{name}-{}x{}.png", size[0], size[1]));
        checked_to(&mut h, &mut app, &path, &["controls"], |h| {
            assert!(h.scene.find("##controls-new").is_ok(), "{name} at {size:?} is missing New set");
            assert!(h.id_conflicts.is_empty(), "{name} at {size:?}: {:?}", h.id_conflicts);
        });
    }
}

fn violet(app: &mut App) {
    let mut set = app.controls.cursor_set().clone();
    set.size = 28;
    set.hot = [[9; 2]; 2];
    set.elite = true;
    app.controls_edit_cursor(set).unwrap();
}

#[test]
fn cursors_switch_between_pressed_and_rest() {
    picture("cursors", |h, app| {
        click(h, app, "##controls-new");
        assert_eq!(app.controls.cursor_set().name, "Covenant copy");
        h.step(app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        assert_eq!(app.controls.cursor_set().name, "Covenant");
        assert!(!app.controls.dirty());
        click(h, app, "##controls-new");
        h.step(app, &Step::Type("Violet".into())).unwrap();
        h.step(app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        assert_eq!(app.controls.cursor_set().name, "Violet");
        let before = app.controls.cursor_set().hot;
        for step in [Step::Move("##controls-picture@8,8".into()), Step::Down, Step::Move("##controls-picture".into()), Step::Up] {
            h.step(app, &step).unwrap();
        }
        let moved = app.controls.cursor_set().hot;
        assert_ne!(before, moved);
        assert_eq!(moved[0], moved[1]);
        app.controls_undo(false).unwrap();
        assert_eq!(app.controls.cursor_set().hot, before);
        violet(app);
        click(h, app, "##controls-pressed");
        assert!(app.controls.pressed);
        click(h, app, "##controls-rest");
        assert!(!app.controls.pressed);
        assert!(matches!(app.controls.view, View::Screen));
    });
}

#[test]
fn headset_shares_the_selection_and_can_show_both_eyes() {
    picture("cursors-vr", |h, app| {
        app.controls_new("Violet").unwrap();
        violet(app);
        app.controls_edit_headset(content::controls::Headset { cursor_deg: 1.6, ..Default::default() }).unwrap();
        click(h, app, "##controls-headset");
        assert!(matches!(app.controls.view, View::Headset));
        assert_eq!(app.controls.cursor_set().name, "Violet");
        click(h, app, "##controls-both");
        assert!(app.controls.both);
        click(h, app, "##controls-both");
        assert!(!app.controls.both);
        click(h, app, "##controls-screen");
        assert!(matches!(app.controls.view, View::Screen));
        assert!(h.scene.find("##controls-rest").is_ok());
        click(h, app, "##controls-headset");
        assert!(h.scene.find("##controls-both").is_ok());
    });
}

#[test]
fn buttons_keep_the_picked_control_when_comparing_sets() {
    picture("buttons", |h, app| {
        click(h, app, "##controls-buttons");
        assert!(matches!(app.controls.view, View::Buttons));
        click(h, app, "##controls-tile-2-2");
        assert_eq!(app.controls.unit, 2);
        click(h, app, "##controls-compare");
        assert!(app.controls.compare);
        click(h, app, "##controls-compare");
        assert!(!app.controls.compare);
        assert_eq!((app.controls.button, app.controls.unit), (2, 2));
        app.controls_new("Arcade").unwrap();
        for unit in 0..2 {
            app.controls.unit = unit;
            app.controls_clear();
            assert!(app.controls.button_set().copied[unit].is_none());
        }
        app.controls.unit = 2;
        h.frames(app, 3).unwrap();
        for n in 0..18 {
            let id = format!("##controls-tile-6-{n}");
            assert!(h.scene.items.iter().any(|i| i.label.ends_with(&id)), "missing {id}");
        }
    });
}
