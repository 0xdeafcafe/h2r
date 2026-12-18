//! Solo expedition guidance. Project at frame seal so turning the camera
//! moves the pointers even between successive objective updates.
use super::canvas::{self, Canvas, Colour, ICE, TEXT};
use frame_scene::{
    ClipRect, FrameScene, Overlay, OverlayBlend, OverlayMaterial, OverlayVertex, ViewKind, ViewSlot,
};
use frame_types::{RenderCamera, transform};
use std::sync::atomic::{AtomicBool, Ordering};

const SHADOW: Colour = [0.008, 0.035, 0.105, 0.78];
const CAPTION_WIDTH: f32 = 144.;
const CAPTION_HEIGHT: f32 = 17.;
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
        TEXT,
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

    // Two strokes of the chevron share a tip. The dark edge preserves
    // the silhouette against sky and snow.
    for (offset, thickness, color) in [(1., 4.5, SHADOW), (0., 2.5, ICE)] {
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
                    vertex(6., s * 8.),
                    vertex(6. + thickness, s * 8.),
                    vertex(thickness, 0.),
                ],
            );
        }
    }
}

fn label(
    c: &mut Canvas<'_>,
    text: &str,
    x: f32,
    y: f32,
    height: f32,
    room: f32,
    colour: Colour,
) -> f32 {
    let font = hud_kit_core::model::NAVPOINT_FONT.engine();
    let Some((line, h)) = c.fonts.layout(font, text) else {
        return 0.;
    };
    let scale = (height / h.max(1) as f32).min(room / line.width.max(1) as f32);
    let width = line.width as f32 * scale;
    let left = x - width / 2.;
    let top = y + (height - h as f32 * scale) / 2.;
    // Keep contrast over bright terrain without obscuring the view between glyphs.
    let mut glyphs = canvas::glyphs(&line, [left + 1., top + 1.], scale);
    if !glyphs.is_empty() {
        let material = OverlayMaterial::text(font as u16);
        let _ = c.overlay.push_text_run(material, c.clip, SHADOW, &glyphs);
        for glyph in &mut glyphs {
            glyph.rect = glyph.rect.map(|coord| coord - 1.);
        }
        let _ = c.overlay.push_text_run(material, c.clip, colour, &glyphs);
    }
    width
}

fn caption_top([x, y]: [f32; 2], first: Option<[f32; 2]>) -> f32 {
    // When the controls line up, put the lower caption below both tips.
    // The projected arrows always stay on their actual targets.
    if let Some([a, b]) = first
        && (a - x).abs() < CAPTION_WIDTH + 2.
        && (b - y).abs() < 48.
    {
        y + 14.
    } else {
        y - 32.
    }
}

// The run's ending and the pause screen's seed line sit above menus
// and the game view alike. Both are text only, over a dark plate.
fn run_screen(summary: Option<&game_core::hud_kit::IncursionSummary>, seed: Option<u32>) {
    let lines = match (summary, seed) {
        (Some(summary), _) => summary.lines(),
        (None, Some(seed)) => vec![format!("Incursion seed {seed}")],
        (None, None) => return,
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
    let (plate, rows) = panel(&lines, width);
    let [x, y, w, h] = plate;
    c.fill(x, y, w, h, SHADOW);
    for row in rows {
        label(&mut c, row.text, row.centre[0], row.centre[1], row.height, w - 24., row.colour);
    }
    c.overlay.set_slot(ViewSlot::Ui);
    canvas::submit(c.overlay.into(), &fonts, output, "Incursion run");
}

struct Row<'a> {
    text: &'a str,
    centre: [f32; 2],
    height: f32,
    colour: Colour,
}

// A summary is a centred plate with a title, the total and one row per
// line. A lone line is the pause screen's seed, low on the left. The
// plate is x, y, width and height in the 720-line layout.
fn panel(lines: &[String], width: f32) -> ([f32; 4], Vec<Row<'_>>) {
    if let [only] = lines {
        let row = Row { text: only, centre: [134., HEIGHT - 58.], height: 22., colour: ICE };
        return ([24., HEIGHT - 64., 220., 34.], vec![row]);
    }
    let height = 72. + 30. * lines.len() as f32;
    let top = (HEIGHT - height) / 2.;
    let rows = lines.iter().enumerate().map(|(i, text)| {
        let (y, height, colour) = match i {
            0 => (top + 16., 34., TEXT),
            1 => (top + 56., 28., ICE),
            _ => (top + 36. + 30. * i as f32, 20., TEXT),
        };
        Row { text, centre: [width / 2., y], height, colour }
    });
    ([width / 2. - 300., top, 600., height], rows.collect())
}

pub(crate) fn draw(scene: &FrameScene) {
    if AUTO_LOBBY.swap(false, Ordering::Relaxed) && game_core::incursion_menu::private_loading() {
        loading_screen();
        return;
    }
    let summary = game_core::hud_kit::incursion_summary();
    if summary.is_some() {
        run_screen(summary.as_ref(), None);
        return;
    }
    run_screen(None, game_core::hud_kit::incursion_paused_seed());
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
        label(
            &mut c,
            &format!("{total} Merit"),
            width / 2.,
            14.,
            16.,
            180.,
            ICE,
        );
    }
    let w = label(
        &mut c,
        objective.text,
        width / 2.,
        33.,
        22.,
        (width * 0.45).min(460.),
        TEXT,
    );
    if let Some(held) = objective.capture.filter(|held| *held > 0.) {
        c.fill((width - w) / 2., 58., w * held.min(1.), 2., ICE);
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
        let x = marker.tip[0];
        let top = caption_top(marker.tip, first);
        let text = match target.metres {
            Some(m) => format!("{}  {m} m", target.label),
            None => target.label.to_owned(),
        };
        label(&mut c, &text, x, top, CAPTION_HEIGHT, CAPTION_WIDTH, ICE);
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
    fn captions_use_only_hud_glyphs_and_their_shadow() {
        let file = super::super::tests::invented_font(&[(u16::from(b'A'), 6, 8, 15)]);
        let fonts =
            hud_edit::render::Fonts::served(b"0\n1\n2\n3\n4\n5\nhud", [("hud".to_owned(), file)]);
        let mut c = Canvas {
            fonts: &fonts,
            overlay: Overlay::new([1280, 720]),
            clip: ClipRect::full([1280, 720]),
        };
        let width = label(&mut c, "AAAA", 640., 33., 22., 24., TEXT);
        assert!((width - 24.).abs() < 0.001);
        assert_eq!(c.overlay.items.len(), 2);
        assert!(
            c.overlay
                .items
                .iter()
                .all(|i| i.material == OverlayMaterial::text(6))
        );
        assert_eq!(c.overlay.items[0].color, SHADOW);
        assert_eq!(c.overlay.items[1].color, TEXT);
        let (shadow, face) = c.overlay.glyphs.split_at(4);
        assert_eq!(face.len(), 4);
        for (s, f) in shadow.iter().zip(face) {
            assert_eq!(s.rect.map(|coord| coord - 1.), f.rect);
        }
    }

    #[test]
    fn the_summary_and_the_seed_line_keep_every_row_inside_their_plate() {
        let summary = game_core::hud_kit::IncursionSummary {
            seed: Some(42),
            merit: 1350,
            legs: (1..=4)
                .map(|index| game_core::hud_kit::IncursionLeg { index, merit: 300, objective: index != 3 })
                .collect(),
            objectives: 3,
            deaths: 1,
            seconds: 900,
        };
        let lines = summary.lines();
        for width in [960., 1280.] {
            for lines in [&lines[..], &["Incursion seed 42".to_owned()][..]] {
                let ([x, y, w, h], rows) = panel(lines, width);
                assert_eq!(rows.len(), lines.len());
                assert!(x >= 0. && x + w <= width && y >= 0. && y + h <= HEIGHT);
                let mut last = y;
                for row in rows {
                    assert!(row.centre[1] >= last && row.centre[1] + row.height <= y + h, "{}", row.text);
                    assert!((x..=x + w).contains(&row.centre[0]));
                    last = row.centre[1] + row.height;
                }
            }
        }
    }

    #[test]
    fn coincident_waypoints_leave_both_captions_clear_of_the_chevron() {
        let tip = [640., 360.];
        assert!(caption_top(tip, None) + CAPTION_HEIGHT < tip[1] - 13.);
        assert!(caption_top(tip, Some(tip)) > tip[1] + 13.);
        let separate = [840., 360.];
        assert_eq!(
            caption_top(separate, Some(tip)),
            caption_top(separate, None)
        );
    }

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
