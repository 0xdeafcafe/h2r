//! The Pose page on a real character (the disc's lockout Master Chief),
//! drawn headless at 1440x900 and 900x640: the side panels' cards
//! (`theme::card`), and Cmd+Z on the page taking back a turned arm
//! (`EditOwner::Pose`). Three PNGs a size in `<temp>/studio-frame-shots/`:
//! `pose-<size>-1-before`, `-2-rotated` and `-3-cmd-z`.
use std::path::{Path, PathBuf};

use dear_imgui_rs::Key;

use super::*;
use crate::ToolKind;
use crate::app::shell::LinkPage;
use crate::app::{Action, App};

/// A turn of `degrees` about `axis` (unit).
fn turn(axis: [f32; 3], degrees: f32) -> [f32; 4] {
    let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

/// Press `key` with Cmd (Ctrl in the headless frame, as the keys resolve
/// either), and Shift when `shift`.
fn chord(h: &mut Headless, app: &mut App, key: Key, shift: bool) {
    h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
    if shift {
        h.ctx.io_mut().add_key_event(Key::ModShift, true);
    }
    h.step(app, &Step::Key(key, 1)).unwrap();
    if shift {
        h.ctx.io_mut().add_key_event(Key::ModShift, false);
    }
    h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
    h.frames(app, 2).unwrap();
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_pose_page_shots_cards_and_cmd_z_on_master_chief() {
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let disc = std::env::var_os("H2_DISC").map_or_else(|| root.join("disc/halo2.iso"), PathBuf::from);
    let t = crate::app::shell_tests::Temp::new("pose-shots");
    let dir = super::frame_shots::out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    for size in [[1440.0, 900.0], [900.0, 640.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(disc.clone()));
        app.dispatch(Action::SelectMap("lockout".into()));
        app.dispatch(Action::SetTool(ToolKind::Tags));
        // The map settles (its World page comes forward) before Pose opens,
        // as when a person opens it.
        h.frames(&mut app, 6).unwrap();
        let rows = app.pose_characters().unwrap();
        let chief = rows
            .iter()
            .find(|c| c.group == "bipd" && c.name.contains("masterchief"))
            .unwrap_or_else(|| panic!("no Master Chief among {:?}", rows.iter().map(|r| &r.name).collect::<Vec<_>>()));
        app.open_link_page(LinkPage::Pose);
        app.pose_open(chief.object).unwrap();
        let nodes = app.pose_nodes().unwrap().to_vec();
        let named = |n: &anim_edit::Node| n.name.as_deref().unwrap_or("").to_ascii_lowercase();
        let arm = nodes
            .iter()
            .position(|n| named(n).contains("upperarm") && named(n).contains(" r "))
            .or_else(|| nodes.iter().position(|n| named(n).contains("upperarm")))
            .unwrap_or_else(|| panic!("no upper arm among {:?}", nodes.iter().map(named).collect::<Vec<_>>()));
        app.pose.selected = Some(arm);
        assert_eq!(app.front_page(), crate::app::shell::Page::Link(LinkPage::Pose));
        let name = |step: &str| dir.join(format!("pose-{}x{}-{step}.png", size[0], size[1]));
        h.screenshot(&mut app, 12, &name("1-before")).unwrap();
        assert_eq!(app.front_page(), crate::app::shell::Page::Link(LinkPage::Pose), "Pose stays in front");
        assert!(!app.can_undo(), "a fresh pose has no step");

        app.pose_set(arm, Some(turn([0.0, 0.0, 1.0], 75.0)), None).unwrap();
        assert_eq!(app.edit_menu_text(true), format!("Undo Rotate {}", app.pose_bone_name(arm)));
        h.screenshot(&mut app, 6, &name("2-rotated")).unwrap();
        assert_eq!(app.pose_keyed(arm).unwrap(), [true, false]);

        chord(&mut h, &mut app, Key::Z, false);
        assert_eq!(app.pose_keyed(arm).unwrap(), [false, false], "Cmd+Z took the turn back");
        assert_eq!(app.edit_menu_text(false), format!("Redo Rotate {}", app.pose_bone_name(arm)));
        h.screenshot(&mut app, 6, &name("3-cmd-z")).unwrap();

        chord(&mut h, &mut app, Key::Z, true);
        assert_eq!(app.pose_keyed(arm).unwrap(), [true, false], "Shift+Cmd+Z turned it again");
        eprintln!("pose shots at {size:?}: {}", name("*").display());
    }
    drop(turn_lock);
}

/// The kit's card in its states (`controls::card`): open, folded, with a
/// count and commands, a body that fills, and the same at the compact
/// density, on a sidebar. `card-states.png` in the shots folder.
#[test]
fn card_states_shot() {
    use crate::theme::{self, ButtonKind, Density};
    use crate::ui::controls::{self, CardHead, drawer::Act};
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([760.0, 520.0], 1.0) else {
        return;
    };
    let dir = super::frame_shots::out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    // The Face card shows folded: its body hidden.
    let mut folded = false;
    let mut pressed = None;
    let column = |ui: &dear_imgui_rs::Ui, id: &str, x: f32, density: Density, folded: &mut bool, pressed: &mut Option<usize>| {
        let _density = theme::density(ui, density);
        let _bg = ui.push_style_color(dear_imgui_rs::StyleColor::WindowBg, theme::SIDEBAR);
        ui.window(id)
            .position([x, 0.0], dear_imgui_rs::Condition::Always)
            .size([360.0, 520.0], dear_imgui_rs::Condition::Always)
            .flags(dear_imgui_rs::WindowFlags::NO_DECORATION)
            .build(|| {
                controls::card(ui, "##open", CardHead::new("Bone"), || {
                    controls::readout(ui, "l_forearm under l_upperarm", Some(theme::TEXT));
                    let mut v = 0.4;
                    let bar = theme::ValueBar { label: "X", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
                    theme::value_bar(ui, "##x", &mut v, ui.content_region_avail()[0], bar);
                });
                controls::card(ui, "##folded", CardHead::new("Face").count(2).fold(folded), || {
                    controls::readout(ui, "hidden while folded", None);
                });
                let acts = [Act::button("Reset", "card-reset", ButtonKind::Ghost), Act::button("Save", "card-save", ButtonKind::Ghost)];
                if let Some(i) = controls::card(ui, "##acts", CardHead::new("Presets with a long title that cuts").count(12).acts(&acts), || {
                    for name in ["salute", "wave", "crouch"] {
                        controls::list_row(ui, name, name == "wave");
                    }
                }) {
                    *pressed = Some(i);
                }
                controls::card_filling(ui, "##fill", CardHead::new("Fills the rest"), || {
                    controls::readout(ui, "A body ending in a list that scrolls", None);
                });
            });
    };
    for _ in 0..4 {
        h.draw(|ui| {
            column(ui, "##cards-comfortable", 0.0, Density::Comfortable, &mut folded, &mut pressed);
            column(ui, "##cards-compact", 380.0, Density::Compact, &mut folded, &mut pressed);
        })
        .unwrap();
    }
    let [w, hh] = Headless::pixels(h.size, h.scale);
    write_png(&dir.join("card-states.png"), &h.read(&h.target).unwrap(), w, hh).unwrap();
    assert!(!folded, "nothing clicked the fold open");
    assert_eq!(pressed, None);
    drop(turn_lock);
}
