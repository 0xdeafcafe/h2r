//! The HUD and Screen benches' stage (docs/apps/studio/benches.md, "One
//! shape"): the Draft | Game | Diff strip and the picture under it.
//!
//! Draft is drawn inline and redrawn on every edit, by the same tool state
//! `hud.render` and `ui.render` write from (`App::hud`, `App::ui_screens`):
//! a retail `nhdt` or `wgit` and a screen of ours show the tool's own
//! picture, a kit HUD of ours the picture `hud.kit.render` writes, drawn
//! again when its file changes. Game is the capture `game.preview` took
//! (`bench.stage` asks for it, and the two views share one capture), and
//! Diff the difference picture `bench.compare` writes between the two.
//! Where they differ the game is right.
//!
//! The strip is the shared segmented control of `ui/controls.rs`.

use std::path::{Path, PathBuf};

use dear_imgui_rs::{Ui, WindowFlags};
use dear_imgui_wgpu::ExternalTextureId;
use serde_json::{Value, json};

use super::{Rect, pinned};
use crate::app::bench_stage::StageView;
use crate::app::frame::{self, NodeType};
use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::{Studio, controls, hud, states, ui_screens};
use crate::viewport::Gpu;

const VIEWS: [StageView; 3] = [StageView::Draft, StageView::Game, StageView::Diff];
const LABELS: [&str; 3] = ["Draft", "Game", "Diff"];

/// The strip: Draft, Game, Diff, Draft by default. `key` names the preview
/// the capture is of (a change of it drops the capture).
fn strip(ui: &Ui, app: &mut App, key: &str, paired: bool) -> StageView {
    let on = VIEWS.iter().position(|v| *v == app.bench_stage.view).unwrap_or(0);
    let none = (!paired).then_some("Needs a paired game: Draft is Studio's own render.");
    let picked = if ui.content_region_avail()[0] >= NARROW_STRIP {
        controls::segmented_off(ui, &LABELS, &[None, none, none], "stage-view", on)
    } else {
        // Too narrow for three tabs: one menu, `Draft`, with the other two inside.
        let mut picked = None;
        if let Some(_m) = controls::menu(ui, LABELS[on], "stage-view-menu", "Draft, Game or Diff") {
            for (i, label) in LABELS.iter().enumerate() {
                let off = [None, none, none][i];
                let _off = ui.begin_disabled_with_cond(off.is_some());
                if ui.selectable_config(format!("{label}###stage-view-{i}")).selected(i == on).build() {
                    picked = Some(i);
                }
                if let Some(why) = off {
                    ui.set_item_tooltip(why);
                }
            }
        }
        picked
    };
    if let Some(i) = picked {
        // Game and Diff need a job of the game (`bench.stage` starts it).
        let _ = app.bench_stage.select(VIEWS[i], key);
    }
    app.bench_stage.view
}

/// Narrowest stage, points, that still has the three tabs.
const NARROW_STRIP: f32 = 300.0;
/// A bench narrower than this stacks the stage over its checks.
const STACK_UNDER: f32 = 560.0;

/// The HUD tool failed to open the tag: its panel is in the error state.
fn hud_failed(app: &mut App) -> bool {
    matches!(app.panel_state(crate::app::panel_state::Panel::HudPreview), crate::app::panel_state::State::Error(_))
}

/// A PNG on the GPU, loaded again when its key changes.
#[derive(Default)]
pub struct StageImage {
    key: String,
    rgba: Vec<u8>,
    size: [u32; 2],
    texture: Option<(wgpu::Texture, ExternalTextureId, [u32; 2])>,
    uploaded: String,
    /// The kit HUD's rail, read again when its file changes.
    rail: Option<(String, Value)>,
}

fn read_png(path: &Path) -> Result<([u32; 2], Vec<u8>), String> {
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(|e| at(&e))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| at(&e))?;
    let size = reader.output_buffer_size().ok_or_else(|| at(&"too large to read"))?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(|e| at(&e))?;
    let bytes = &buf[..info.buffer_size()];
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(at(&"an indexed PNG left unexpanded")),
    };
    let mut rgba = Vec::with_capacity((info.width * info.height * 4) as usize);
    for px in bytes.chunks_exact(channels) {
        match channels {
            1 => rgba.extend_from_slice(&[px[0], px[0], px[0], 255]),
            2 => rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]),
            3 => rgba.extend_from_slice(&[px[0], px[1], px[2], 255]),
            _ => rgba.extend_from_slice(px),
        }
    }
    Ok(([info.width, info.height], rgba))
}

impl StageImage {
    /// The file at `path`, taken as picture `key` (read once for a key).
    fn load(&mut self, key: &str, path: &Path) -> Result<(), String> {
        if self.key == key {
            return Ok(());
        }
        let (size, rgba) = read_png(path)?;
        self.key = key.to_owned();
        self.size = size;
        self.rgba = rgba;
        Ok(())
    }

    /// Draws the picture at `zoom`, uploaded when it changed.
    fn draw(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, zoom: f32) {
        let [w, h] = self.size;
        if w == 0 || h == 0 {
            return;
        }
        let fresh = self.texture.as_ref().is_none_or(|(_, _, s)| *s != self.size);
        if fresh {
            if let Some((_, id, _)) = self.texture.take() {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("bench stage"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // Dear ImGui takes texels as sRGB-encoded already.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            match gpu.renderer.register_external_texture(&view) {
                Ok(id) => self.texture = Some((texture, id, self.size)),
                Err(e) => {
                    ui.text_disabled(format!("the stage has no texture: {e}"));
                    return;
                }
            }
            self.uploaded.clear();
        }
        let Some((texture, id, _)) = self.texture.as_ref() else {
            return;
        };
        if self.uploaded != self.key {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &self.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            self.uploaded = self.key.clone();
        }
        ui.image(id.texture_id(), [w as f32 * zoom, h as f32 * zoom]);
    }
}

/// The file's identity for a cache: its length and modification time.
fn stamp(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(m) => format!(
            "{}:{}:{:?}",
            path.display(),
            m.len(),
            m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos())
        ),
        Err(_) => format!("{}:none", path.display()),
    }
}

impl Studio {
    /// The stage and the rail of a HUD or a screen: `address` is a retail
    /// `nhdt` or `wgit`, a kit HUD (`hud:`) or a screen of ours (`screen:`).
    pub(super) fn stage_lens(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        address: &Address,
        t: NodeType,
        r: Rect,
        actions: &mut Vec<Action>,
    ) {
        let is_hud = t == NodeType::HUD;
        let kit = is_hud && matches!(address, Address::Other { .. });
        let key = format!("{}:{}", t.name, frame::short_name(address));
        // Something is picked: a kit HUD always is, the rest once the tool has a picture.
        let picked = kit || if is_hud { app.hud.shot().is_some() } else { app.ui_screens.shot().is_some() };
        let (stage, rail) = if !picked {
            (r, None)
        } else if r.size[0] < STACK_UNDER {
            // Stage on top, the checks below it.
            let (stage, rail) = r.split_y(r.size[1] * 0.65);
            (stage, Some(rail))
        } else {
            // Stage left, checks right at 30 % clamped to 240..320.
            let width = (r.size[0] * 0.30).clamp(240.0, 320.0);
            let (stage, rail) = r.split_x(r.size[0] - width);
            (stage, Some(rail))
        };

        let paired = self.play.play.is_paired();
        let fonts = &self.fonts;
        let dialogs = self.dialogs;
        let image = &mut self.stage_image;
        let mut show_fields = false;
        let window = pinned(ui.window("Stage###bench-stage"), stage, WindowFlags::HORIZONTAL_SCROLLBAR);
        let hud_ui = &mut self.hud;
        let screens_ui = &mut self.ui_screens;
        window.build(|| match strip(ui, app, &key, paired) {
            StageView::Draft => {
                if kit {
                    kit_draft(ui, app, gpu, image, &frame::short_name(address));
                } else if is_hud && app.hud.shot().is_none() && hud_failed(app) {
                    // LANE-B2: `theme::empty_state_action(icon::ALERT, "This HUD did not open", <reason>, "Show fields")`.
                    if states::empty_action(ui, "This HUD did not open: the tool has no picture of it", "Show fields") {
                        show_fields = true;
                    }
                } else if is_hud {
                    hud::preview(ui, app, hud_ui, fonts, gpu, actions);
                } else {
                    ui_screens::preview(ui, app, screens_ui, gpu, actions);
                }
            }
            view => game_picture(ui, app, gpu, image, view, is_hud && !kit),
        });
        if show_fields
            && let Some(link) = app.frame.chain.cursor.and_then(|i| app.frame.chain.links.get_mut(i))
        {
            link.lens = "fields".into();
        }

        let Some(rail) = rail else { return };
        let window = pinned(ui.window("Parts###bench-rail"), rail, WindowFlags::empty());
        let image = &mut self.stage_image;
        window.build(|| {
            if kit {
                kit_rail(ui, app, image, &frame::short_name(address));
            } else if is_hud {
                hud::inspector(ui, app, hud_ui, fonts, dialogs, actions);
            } else {
                ui_screens::inspector(ui, app, screens_ui, fonts, dialogs, actions);
            }
        });
    }
}

/// The kit HUD's Draft: the picture `hud.kit.render` writes, made again when
/// the file changes.
fn kit_draft(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, image: &mut StageImage, name: &str) {
    let Some(file) = crate::api::kit_file(app, name) else {
        ui.text_disabled(format!("{name}: no file of that HUD in the checkout"));
        return;
    };
    let key = format!("kit:{}", stamp(&file));
    if image.key != key {
        match crate::api::kit_draft(app, name) {
            Ok(png) => {
                if let Err(e) = image.load(&key, &png) {
                    ui.text_colored(theme::WARN, e);
                    return;
                }
            }
            Err(e) => {
                ui.text_colored(theme::WARN, format!("{name} could not be drawn: {e}"));
                return;
            }
        }
    }
    image.draw(ui, gpu, 1.0);
}

/// The kit HUD's rail: its elements, and where each departs from its
/// template.
fn kit_rail(ui: &Ui, app: &mut App, image: &mut StageImage, name: &str) {
    let Some(file) = crate::api::kit_file(app, name) else {
        return;
    };
    let key = stamp(&file);
    if image.rail.as_ref().is_none_or(|(k, _)| *k != key) {
        let read = crate::api::kit_read(app, name).unwrap_or_else(|e| json!({"error": e}));
        image.rail = Some((key, read));
    }
    let Some((_, read)) = image.rail.as_ref() else {
        return;
    };
    if let Some(e) = read["error"].as_str() {
        ui.text_colored(theme::WARN, e);
        return;
    }
    theme::section(ui, "ELEMENTS");
    for el in read["elements"].as_array().into_iter().flatten() {
        ui.text(format!("{}  {}", el["id"].as_str().unwrap_or(""), el["kind"].as_str().unwrap_or("")));
        for d in el["differs"].as_array().into_iter().flatten() {
            ui.text_disabled(format!(
                "  differs {}: {} (template {})",
                d["field"].as_str().unwrap_or(""),
                d["kit"].as_str().unwrap_or(""),
                d["template"].as_str().unwrap_or("")
            ));
        }
        if let Some(why) = el["why"].as_str() {
            ui.text_disabled(format!("  why: {why}"));
        }
    }
}

/// The picture of the game's capture (Game), or the difference between it
/// and the Draft (Diff).
fn game_picture(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, image: &mut StageImage, view: StageView, tool: bool) {
    let Some(capture) = app.bench_stage.capture.clone() else {
        match app.bench_stage.job {
            Some(job) => ui.text_disabled(format!("The game is taking the capture (preview job {job}).")),
            None => ui.text_disabled(
                "No capture yet. bench.stage {view, preview} asks the game for one: the Game and Diff share it.",
            ),
        }
        return;
    };
    let shown: PathBuf = if view == StageView::Diff {
        match diff_picture(ui, app, &capture, tool) {
            Some(p) => p,
            None => return,
        }
    } else {
        capture
    };
    match image.load(&format!("{view:?}:{}", stamp(&shown)), &shown) {
        Ok(()) => image.draw(ui, gpu, 1.0),
        Err(e) => ui.text_colored(theme::WARN, e),
    }
}

/// Writes the Draft beside the capture and the difference of the two
/// (`bench.compare`): the path of the difference picture, with its counts
/// in a line above.
fn diff_picture(ui: &Ui, app: &mut App, capture: &Path, tool: bool) -> Option<PathBuf> {
    let dir = capture.parent()?.to_path_buf();
    let draft = dir.join("stage-draft.png");
    let out = dir.join("stage-diff.png");
    let written = if tool {
        app.hud.shot().map(|s| s.picture.canvas.write_png(&draft).is_ok())
    } else {
        app.ui_screens.shot().map(|s| s.canvas.write_png(&draft).is_ok())
    };
    if written != Some(true) {
        ui.text_disabled("The Draft could not be written beside the capture.");
        return None;
    }
    match crate::api::bench_diff(&draft, capture, &out) {
        Ok(v) => {
            ui.text(format!(
                "{} of {} pixels differ ({:.1}%)",
                v["differing"],
                v["size"][0].as_u64().unwrap_or(0) * v["size"][1].as_u64().unwrap_or(0),
                v["share"].as_f64().unwrap_or(0.0) * 100.0
            ));
            Some(out)
        }
        Err(e) => {
            ui.text_colored(theme::WARN, e);
            None
        }
    }
}
