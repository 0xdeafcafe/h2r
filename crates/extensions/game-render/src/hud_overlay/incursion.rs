//! Solo expedition guidance. Project at frame seal so turning the camera
//! moves the pointers even between successive objective updates.
use super::canvas::{self, Canvas, Colour, FONT, ICE, TEXT};
use frame_scene::{
    ClipRect, FrameScene, Overlay, OverlayBlend, OverlayMaterial, OverlayVertex, ViewKind, ViewSlot,
};
use frame_types::{RenderCamera, transform};
use std::sync::atomic::{AtomicBool, Ordering};

const BACK: Colour = [0.008, 0.035, 0.105, 0.84];
const HEIGHT: f32 = 720.;

// The automatic host still needs its lobby to run. Cover just that
// screen at frame seal, before the loading animation samples the display.
static AUTO_LOBBY: AtomicBool = AtomicBool::new(false);

fn cover_lobby(top: Option<u32>, dialog: bool, facts: &bots::lobby::Facts) -> bool {
    top == Some(game_core::lobby_options::SCREEN)
        && !dialog
        && !facts.map_failed_here
        && bots::lobby::map_status(&facts.maps) != 1
}

pub(super) fn observe_menu(mem: &dyn guest_layout::GuestMemory, loading: bool) {
    let cover = !loading && {
        let ui = game_core::ui_watch::read(&game_core::layout_glue::ReadGm(mem));
        bots::lobby::facts(mem).is_ok_and(|facts| {
            cover_lobby(ui.top.map(|screen| screen.id), ui.dialog.is_some(), &facts)
        })
    };
    AUTO_LOBBY.store(cover, Ordering::Relaxed);
}

fn loading_screen() {
    let Some(fonts) = super::fonts() else { return };
    let output = crate::render_aspect::layout_output();
    let width = (HEIGHT * output.0 as f32 / output.1.max(1) as f32)
        .round()
        .max(640.);
    let size = [width as u32, HEIGHT as u32];
    let mut c = Canvas {
        fonts: &fonts,
        overlay: Overlay::new(size),
        clip: ClipRect::full(size),
    };
    c.fill(0., 0., width, HEIGHT, [0.008, 0.035, 0.105, 1.]);
    label(
        &mut c,
        "Loading Incursion",
        width / 2.,
        (HEIGHT - 32.) / 2.,
        32.,
        width * 0.8,
    );
    c.overlay.set_slot(ViewSlot::Ui);
    canvas::submit(c.overlay.into(), &fonts, output, "Incursion loading");
}

#[derive(Clone, Copy, Debug)]
struct Marker {
    tip: [f32; 2],
    direction: [f32; 2],
}

/// Keep enough room above the pointer for a name and distance, clear of
/// the banner. Use clip XY before dividing by depth so rear targets don't
/// swap sides. When directly behind, choose a right turn.
fn project(camera: &RenderCamera, [x, y, z]: [f32; 3], width: f32) -> Option<Marker> {
    let [x, y, _, w] = transform(&camera.view_projection(), [x, y, z, 1.]);
    if ![x, y, w].into_iter().all(f32::is_finite) {
        return None;
    }
    let cx = width / 2.;
    let cy = HEIGHT / 2.;
    let dx = x * cx;
    let dy = -y * cy;
    let side = cx - 96.;
    let vertical = cy - 148.;
    if w <= 0. {
        let turn = if dx < 0. { -1. } else { 1. };
        return Some(Marker {
            tip: [cx + turn * side, cy],
            direction: [turn, 0.],
        });
    }
    let edge = (dx.abs() / side).max(dy.abs() / vertical);
    let scale = edge.max(w);
    let direction = if edge > w {
        let length = dx.hypot(dy);
        [dx / length, dy / length]
    } else {
        [0., 1.]
    };
    Some(Marker {
        tip: [cx + dx / scale, cy + dy / scale],
        direction,
    })
}

fn pointer(c: &mut Canvas<'_>, marker: Marker) {
    let [x, y] = marker.tip;
    let [dx, dy] = marker.direction;
    let colour = [0.52, 0.91, 1., 1.];
    // Two strokes of the chevron share a tip. The dark edge preserves
    // the silhouette against sky and snow.
    for (offset, thickness, color) in [(2., 9., BACK), (0., 5., colour)] {
        let vertex = |along: f32, across: f32| OverlayVertex {
            position: [
                x + (offset - along) * dx - across * dy,
                y + (offset - along) * dy + across * dx,
            ],
            uv: [0.; 2],
            color,
        };
        for s in [-1., 1.] {
            let _ = c.overlay.push_quad(
                OverlayMaterial::fill(OverlayBlend::ALPHA),
                c.clip,
                [
                    vertex(0., 0.),
                    vertex(10., s * 12.),
                    vertex(10. + thickness, s * 12.),
                    vertex(thickness, 0.),
                ],
            );
        }
    }
}

fn label(c: &mut Canvas<'_>, text: &str, x: f32, y: f32, height: f32, room: f32) -> f32 {
    let Some((line, h)) = c.fonts.layout(FONT, text) else {
        return 0.;
    };
    let width = (line.width as f32 * height / h.max(1) as f32).min(room);
    let left = x - width / 2.;
    c.fill(left - 9., y - 3., width + 18., height + 6., BACK);
    c.text(text, [left, y], room, height, TEXT, false);
    width + 18.
}

pub(crate) fn draw(scene: &FrameScene) {
    if AUTO_LOBBY.swap(false, Ordering::Relaxed) && game_core::incursion_menu::private_loading() {
        loading_screen();
        return;
    }
    let Some(objective) = game_core::hud_kit::incursion() else {
        return;
    };
    let Some(view) = scene.views.iter().find(|v| v.key.kind == ViewKind::Game) else {
        return;
    };
    let Some(fonts) = super::fonts() else { return };
    let output = crate::render_aspect::layout_output();
    let width = (HEIGHT * output.0 as f32 / output.1.max(1) as f32)
        .round()
        .max(640.);
    let size = [width as u32, HEIGHT as u32];
    let mut c = Canvas {
        fonts: &fonts,
        overlay: Overlay::new(size),
        clip: ClipRect::full(size),
    };

    if let Some(total) = objective.merit {
        label(&mut c, &format!("{total} Merit"), width / 2., 11., 18., 180.);
    }
    let w = label(
        &mut c,
        objective.text,
        width / 2.,
        38.,
        26.,
        (width * 0.45).min(460.),
    );
    if let Some(held) = objective.capture.filter(|held| *held > 0.) {
        c.fill((width - w) / 2., 67., w * held, 4., ICE);
    }
    let mut marks = objective.targets.map(|target| {
        let target = target?;
        Some((target, project(&view.camera, target.at, width)?))
    });
    // Keep the higher caption above both arrows when the controls line up.
    if let [Some((_, a)), Some((_, b))] = marks
        && a.tip[1] > b.tip[1]
    {
        marks.swap(0, 1);
    }
    let mut first: Option<[f32; 2]> = None;
    for (target, marker) in marks.into_iter().flatten() {
        let [x, y] = marker.tip;
        let mut top = y - 46.;
        // The two controls can have the same bearing. Stack their
        // captions without moving either arrow off its actual target.
        if let Some([a, b]) = first
            && (a - x).abs() < 174.
            && (b - y).abs() < 68.
        {
            top = y.max(b) + 22.;
        }
        let text = match target.metres {
            Some(m) => format!("{}  {m} m", target.label),
            None => target.label.to_owned(),
        };
        label(&mut c, &text, x, top, 19., 156.);
        pointer(&mut c, marker);
        first = Some(marker.tip);
    }
    c.overlay.set_slot(ViewSlot::Hud);
    canvas::submit(c.overlay.into(), &fonts, output, "Incursion");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_boot_keeps_other_screens_dialogs_and_map_failures_visible() {
        let lobby = Some(game_core::lobby_options::SCREEN);
        let mut facts = bots::lobby::Facts::default();
        assert!(cover_lobby(lobby, false, &facts));
        assert!(!cover_lobby(None, false, &facts));
        assert!(!cover_lobby(Some(0x08), false, &facts));
        assert!(!cover_lobby(lobby, true, &facts));
        facts.map_failed_here = true;
        assert!(!cover_lobby(lobby, false, &facts));
        facts.map_failed_here = false;
        facts.maps = vec![2];
        assert!(cover_lobby(lobby, false, &facts));
        facts.maps = vec![1];
        assert!(!cover_lobby(lobby, false, &facts));
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1., 2., 3.],
            forward: [1., 0., 0.],
            up: [0., 0., 1.],
            fov: std::f32::consts::FRAC_PI_2,
            projection_xy: Some([0.5, 1., 0., 0.]),
            viewport: [0, 0, 720, 1440],
            near: 0.1,
            far: 1000.,
        }
    }

    #[test]
    fn in_view_uses_the_rendered_lens_and_points_at_the_control() {
        let marker = project(&camera(), [11., -3., 5.], 1440.).unwrap();
        assert_eq!(marker.tip, [900., 288.]);
        assert_eq!(marker.direction, [0., 1.]);
        assert!(project(&camera(), [f32::NAN; 3], 1440.).is_none());
    }

    #[test]
    fn side_and_rear_targets_stay_on_the_correct_turn_edge() {
        for width in [960., 1280., 1680.] {
            for depth in [1., 0., -10.] {
                for side in [-1., 1.] {
                    let marker =
                        project(&camera(), [1. + depth, 2. - side * 20., 3.], width).unwrap();
                    let edge = if side < 0. { 96. } else { width - 96. };
                    assert!((marker.tip[0] - edge).abs() < 0.001);
                    assert_eq!(marker.tip[1], 360.);
                    assert_eq!(marker.direction, [side, 0.]);
                }
            }
        }
        let behind = project(&camera(), [-1., 2., 3.], 1280.).unwrap();
        assert_eq!(behind.direction, [1., 0.]);
        let above = project(&camera(), [2., 2., 23.], 1280.).unwrap();
        assert_eq!(above.tip[0], 640.);
        assert!((above.tip[1] - 148.).abs() < 0.001);
        assert_eq!(above.direction, [0., -1.]);
    }
}
