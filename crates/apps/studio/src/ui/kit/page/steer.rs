//! The page's steered camera: the rig over a stage with nothing in it, that
//! can be turned, moved and looked through, as **Steer in 3D** does.

use dear_imgui_rs::Ui;

use crate::ui::kit::field::steer_button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::steer::{self, Grip, Lens, Rig, Stand};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{end_at, still};

pub(super) struct Steer {
    stand: Stand,
    grip: Grip,
    /// Where it is looked at from: round, up, and how far away.
    yaw: f32,
    pitch: f32,
    far: f32,
    pressed: u32,
}

impl Default for Steer {
    fn default() -> Self {
        Self { stand: Stand { at: [0.0, -1.8, 0.9], axes: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]] }, grip: Grip::default(), yaw: -0.4, pitch: 0.35, far: 6.0, pressed: 0 }
    }
}

impl Steer {
    fn lens(&self, min: [f32; 2], size: [f32; 2]) -> Lens {
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        let away = [-cy * cp, -sy * cp, -sp];
        Lens {
            eye: away.map(|v| -v * self.far),
            across: [-sy, cy, 0.0],
            up: [-cy * sp, -sy * sp, cp],
            away,
            tall: 0.4,
            min,
            max: [min[0] + size[0], min[1] + size[1]],
        }
    }
}

pub(super) fn draw(ui: &Ui, s: &mut Steer) {
    const SIZE: [f32; 2] = [720.0, 480.0];
    crate::ui::kit::words::coloured(ui, t::LABEL, "Drag a ring to turn it, drag the camera to move it, drag beside them to look round. Tab to one and the arrows do the same");
    let min = ui.cursor_screen_pos();
    let (up, sees) = ([0.0, 0.0, 1.0], Some(([0.7, 0.5], 1.6)));
    let rig = Rig { id: "kit-steer", name: "Camera", icon: Icon::Camera, stand: s.stand, up, lens: s.lens(min, SIZE), sees, turns: [true; 3] };
    let grips = rig.grips(ui);
    let tip = Tip::new("Round it", "A drag looks round and the wheel goes nearer");
    let hit = Stage { id: "kit-steer-round", tip, picture: None, icon: Icon::Mesh, words: "", busy: false }.show(ui, SIZE);
    let moved = rig.show(ui, grips, &hit.touch, &mut s.grip);
    let ([x, y, z], [ahead, ..]) = (s.stand.at, s.stand.axes);
    let (turn, tilt) = (ahead[1].atan2(ahead[0]).to_degrees(), ahead[2].clamp(-1.0, 1.0).asin().to_degrees());
    rig.readout(ui, [&format!("x {x:.1}   y {y:.1}   z {z:.1}"), &format!("turn {turn:.0}\u{b0}   tilt {tilt:.0}\u{b0}")]);
    if let Some(moved) = moved {
        s.stand = s.stand.after(moved);
    }
    if !s.grip.held() {
        s.yaw -= hit.turn[0];
        s.pitch = (s.pitch + hit.turn[1]).clamp(-1.5, 1.5);
        s.far = (s.far / hit.nearer).clamp(2.0, 20.0);
    }
    const SEES: [f32; 2] = [200.0, 150.0];
    ui.set_cursor_screen_pos([min[0] + SIZE[0] - SEES[0] - space::WORD, min[1] + SIZE[1] - SEES[1] - space::WORD]);
    still(ui, "##kit-steer-corner", SEES, || {
        if steer::sight(ui, "kit-steer-sees", Tip::new("What it sees", "A press looks through it"), None, SEES) {
            s.pressed += 1;
        }
    });
    end_at(ui, [min[0], min[1] + SIZE[1] + space::EDGE]);
    if steer_button("kit-steer-again", None).show(ui) {
        *s = Steer::default();
    }
}

#[cfg(test)]
mod tests {
    use dear_imgui_rs::Key;

    use super::*;
    use crate::app::App;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    use crate::ui::kit::page::{PARTS, SAMPLE, show_part};
    use crate::ui::kit::touch::roll;

    fn page() -> (Headless, App) {
        let mut h = Headless::new([1500.0, 1000.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("kit").unwrap();
        let part = PARTS.iter().position(|p| *p == "Steer in 3D").unwrap();
        show_part(part);
        SAMPLE.with(|s| s.borrow_mut().steer = Steer::default());
        h.step(&mut app, &Step::Wait(3)).unwrap();
        h.step(&mut app, &Step::Click(format!("###kit-parts-{part}"), Button::Left)).unwrap();
        (h, app)
    }

    fn see<T>(read: impl FnOnce(&Steer) -> T) -> T {
        SAMPLE.with(|s| read(&s.borrow().steer))
    }

    fn drag(h: &mut Headless, app: &mut App, from: &str, by: [f32; 2]) {
        h.step(app, &Step::Hover(from.into())).unwrap();
        let [x, y] = h.scene.find(from).unwrap().1;
        for step in [Step::Down, Step::Move(format!("{},{}", x + by[0], y + by[1])), Step::Up, Step::Wait(2)] {
            h.step(app, &step).unwrap();
        }
    }

    fn tab_to(h: &mut Headless, app: &mut App, parts: &[(u32, String)], name: &str) {
        let (id, _) = parts.iter().find(|(_, n)| n == name).expect(name);
        for _ in 0..parts.len() * 2 + 8 {
            if roll::ringed() == *id {
                return;
            }
            // The Tab that begins steering is sent again (`keys::begin`), a
            // press each frame, and the ring is drawn the frame after it
            // moves: only then are the arrows the part's.
            for step in [Step::Key(Key::Tab, 1), Step::Wait(4)] {
                h.step(app, &step).unwrap();
            }
        }
        panic!("Tab never reaches {name}");
    }

    #[test]
    fn the_camera_is_moved_and_turned_and_the_rest_looks_round() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let start = see(|s| (s.stand, s.yaw));

        drag(&mut h, &mut app, "##kit-steer-move", [80.0, 0.0]);
        let moved = see(|s| s.stand);
        assert!(moved.at != start.0.at && moved.axes == start.0.axes, "{moved:?}");
        drag(&mut h, &mut app, "##kit-steer-turn", [30.0, 0.0]);
        let turned = see(|s| s.stand);
        assert!(turned.at == moved.at && turned.axes[0] != moved.axes[0], "{turned:?}");
        assert!(turned.axes[0][2].abs() < 1e-4, "it stays level");
        assert_eq!(see(|s| s.yaw), start.1, "the picture stays while the rig is held");

        h.step(&mut app, &Step::Click("##kit-steer-sees".into(), Button::Left)).unwrap();
        assert_eq!(see(|s| s.pressed), 1, "the corner has its own press");
        drag(&mut h, &mut app, "###kit-steer-round@30,440", [60.0, 0.0]);
        assert!(see(|s| s.yaw) != start.1 && see(|s| s.stand) == turned, "beside it the drag looks round");
    }

    #[test]
    fn the_arrows_do_what_a_drag_does() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut h, mut app) = page();
        let start = see(|s| s.stand);
        roll::start();
        h.step(&mut app, &Step::Wait(1)).unwrap();
        let parts = roll::take();
        tab_to(&mut h, &mut app, &parts, "Camera");
        h.step(&mut app, &Step::Key(Key::UpArrow, 2)).unwrap();
        let up = see(|s| s.stand.at[2]);
        assert!(up > start.at[2], "up the picture: {up}");
        tab_to(&mut h, &mut app, &parts, "Turn");
        h.step(&mut app, &Step::Key(Key::LeftArrow, 1)).unwrap();
        let ahead = see(|s| s.stand.axes[0]);
        assert!((ahead[0] + (5.0f32).to_radians().sin()).abs() < 1e-3, "five degrees to its left: {ahead:?}");
    }
}
