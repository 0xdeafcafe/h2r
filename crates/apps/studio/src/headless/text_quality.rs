//! Real ImGui glyphs through Studio's renderer and sRGB attachment.
use super::{Headless, ONE_CONTEXT, write_png};
use crate::theme::{self, Theme};
use crate::ui::kit::tokens as kit;
use gfx::context::{GfxContext, GfxError};

const COLUMN: u32 = 300;
const HEIGHT: u32 = 24;

/// The first I of "Inspector" has a straight, isolated vertical stroke.
/// Measure the middle of its stem as a fraction of full ink in linear
/// light. The steepest one-pixel step catches a second filtering pass.
fn stem(row: &[u8], scale: f32, ground: f32, ink: f32) -> (f32, f32, f32) {
    fn linear(v: f32) -> f32 {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    let base = linear(ground);
    let span = linear(ink) - base;
    let mut peak = 0.0_f32;
    let mut edge = 0.0_f32;
    let mut sum = 0.0;
    let mut prev = 0.0;
    let begin = ((COLUMN + 8) as f32 * scale) as usize;
    for x in begin..=begin + (3.0 * scale).round() as usize {
        let v = (linear(f32::from(row[x * 4]) / 255.0) - base) / span;
        peak = peak.max(v);
        edge = edge.max((v - prev).abs());
        sum += v;
        prev = v;
    }
    (peak, edge, sum / scale)
}

#[test]
fn studio_text_stems_and_edges() -> anyhow::Result<()> {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::var_os("H2_STUDIO_SHOT_DIR");
    let gpu = match GfxContext::headless() {
        Err(GfxError::Adapter(e)) if dir.is_none() => {
            eprintln!("skipping offscreen text comparison, no adapter: {e}");
            return Ok(());
        }
        other => other?,
    };
    theme::init_theme(Theme::Dark, false, |_| Ok(()));
    let width = 4 * COLUMN;
    let mut strip = Vec::new();
    let mut readings = Vec::new();
    for scale in [1.0, 1.5, 2.0] {
        let size = [(2 * COLUMN) as f32, HEIGHT as f32];
        let mut h = Headless::on(gpu.clone(), size, scale)?;
        let before = theme::comparison_font(&h.ctx);
        let after = h.studio.fonts().regular;
        let [w, height] = Headless::pixels(size, scale);
        // Same renderer and font ids across the switch. A stale bake
        // would give both themes the same integrated stroke coverage.
        for mode in [Theme::Light, Theme::Dark] {
            theme::choose(mode).unwrap();
            let light = mode == Theme::Light;
            h.draw(|ui| {
                assert_eq!(theme::is_light(), light);
                let dl = ui.get_foreground_draw_list();
                dl.add_rect([0.0, 0.0], size, theme::ink(kit::PANE))
                    .filled(true)
                    .build();
                let split = COLUMN as f32;
                dl.add_rect([split - 1.0, 0.0], [split, size[1]], theme::ink(kit::LINE))
                    .filled(true)
                    .build();
                for (font, left) in [(before, 0.0), (after, split)] {
                    let _font = ui.push_font(font);
                    assert_eq!(ui.text_line_height(), 12.0);
                    assert_eq!(ui.current_baked_font().rasterizer_density(), scale);
                    for (x, words, role, day) in [
                        (8.0, "Inspector", kit::TEXT, 0x101014),
                        (80.0, "Open a level", kit::LINK, 0x005596),
                        (174.0, "No game running", kit::DIM, 0x535660),
                    ] {
                        // The original path truncated the origin to points.
                        // Give the new path a deliberately off-grid origin.
                        let (at, ink) = if left == 0.0 {
                            ([x, 6.0], if light { theme::illustration_ink(day) } else { role })
                        } else {
                            let fraction = 0.34 / scale;
                            ([left + x + fraction, 6.0 + fraction], theme::ink(role))
                        };
                        dl.add_text(at, ink, words);
                    }
                }
            })?;
            let rgba = h.read(&h.target)?;
            let stride = w as usize * 4;
            let y = (12.0 * scale) as usize;
            let row = &rgba[y * stride..(y + 1) * stride];
            let [ground, ink] = [kit::PANE, kit::TEXT].map(theme::look_colour);
            readings.push((scale, mode, stem(row, scale, ground[0], ink[0])));
            // Keep each side at native resolution, aligned on the divider.
            let pad = ((width - w) / 2) as usize;
            for row in rgba.chunks_exact(stride).take(height as usize) {
                for _ in 0..pad {
                    strip.extend_from_slice(&row[..4]);
                }
                strip.extend_from_slice(row);
                for _ in 0..pad {
                    strip.extend_from_slice(&row[..4]);
                }
            }
        }
    }
    if let Some(dir) = dir {
        let path = std::path::PathBuf::from(dir).join("studio-text.png");
        write_png(&path, &strip, width, (strip.len() / 4 / width as usize) as u32)?;
    }
    for &(scale, mode, (peak, edge, area)) in &readings {
        super::note(&format!(
            "{mode:?} {scale}x peak {peak:.3}, edge {edge:.3}, width {area:.3} pt"
        ));
        assert!(peak > 0.85, "{mode:?} {scale}x weak stem {peak}");
        assert!(edge > 0.53, "{mode:?} {scale}x soft edge {edge}");
        assert!((0.9..1.45).contains(&area), "{mode:?} {scale}x stroke width {area}");
    }
    for pair in readings.chunks_exact(2) {
        let [(_, _, (_, _, light)), (_, _, (_, _, dark))] = pair else {
            unreachable!()
        };
        assert!(*light > *dark + 0.05, "coverage did not follow appearance: {pair:?}");
    }
    Ok(())
}
