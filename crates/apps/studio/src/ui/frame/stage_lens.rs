//! The HUD and Screen benches' stage (docs/apps/studio/benches.md, "One
//! shape"): the Draft | Game | Diff strip and the picture under it.
//!
//! Draft is drawn inline and redrawn on every edit, by the same tool state
//! `hud.render` and `ui.render` write from (`App::hud`, `App::ui_screens`):
//! a retail `nhdt` or `wgit` and a screen of ours show the tool's own
//! picture, a kit HUD of ours the picture `hud.kit.render` writes, drawn
//! again when its file, layout or named state changes. Game shows the
//! capture from `game.preview` requested by `bench.stage`, and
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
use crate::ui::{Studio, controls, hud, ui_screens};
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
    rail: Option<KitRail>,
    layout: Option<usize>,
    state: String,
    rendered: Value,
}

struct KitRail {
    name: String,
    file: Option<PathBuf>,
    key: String,
    read: Value,
}

impl StageImage {
    fn refresh_kit(&mut self, app: &mut App, name: &str) {
        let builtin = name == hud_kit::views::superbounce_all::NAME;
        let current = self.rail.as_ref().filter(|r| r.name == name);
        // Watching one path avoids parsing every package on every frame.
        let file = if builtin {
            None
        } else {
            current
                .and_then(|r| r.file.clone())
                .filter(|p| p.exists())
                .or_else(|| crate::api::kit_file(app, name))
        };
        let key = file.as_deref().map(stamp).unwrap_or_else(|| name.to_owned());
        if current.is_some_and(|r| r.key == key) {
            return;
        }
        let read = crate::api::kit_read(app, name).unwrap_or_else(|e| json!({"error": e}));
        let states = read["states"].as_array().map(Vec::as_slice).unwrap_or_default();
        if current.is_none() || !states.iter().any(|s| s.as_str() == Some(self.state.as_str())) {
            self.state = states.first().and_then(Value::as_str).unwrap_or_default().to_owned();
        }
        self.rail = Some(KitRail { name: name.to_owned(), file, key, read });
        self.rendered = Value::Null;
    }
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
        let name = frame::short_name(address);
        let key = format!("{}:{name}", t.name);
        if kit {
            self.stage_image.refresh_kit(app, &name);
        }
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
                if is_hud {
                    kit_menu(ui, app, kit.then_some(name.as_str()));
                }
                if kit {
                    kit_draft(ui, app, gpu, image);
                } else if is_hud && app.hud.shot().is_none() && hud_failed(app) {
                    if crate::theme::empty_state_action(ui, crate::theme::icon::ALERT, "This HUD did not open", "The tool has no picture of it.", "Show fields") {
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
                kit_rail(ui, image, app.bench_stage.view);
            } else if is_hud {
                hud::inspector(ui, app, hud_ui, fonts, dialogs, actions);
            } else {
                ui_screens::inspector(ui, app, screens_ui, fonts, dialogs, actions);
            }
        });
    }
}

/// The same picker on a retail HUD and a kit HUD keeps the editor on
/// the chain, so Back returns to the original widget.
pub(in crate::ui) fn kit_menu(ui: &Ui, app: &mut App, current: Option<&str>) {
    let title = current.map_or_else(|| "Extra HUD fields".into(), |name| format!("Extra HUD fields · {name}"));
    let Some(_menu) = controls::menu(ui, &title, "kit-picker", "Preview extra HUD fields") else { return };
    let list = crate::api::kit_list(app);
    let mut entry = |name: &str, package: &str, label: &str| {
        if ui.selectable_config(format!("{label}##kit-{package}-{name}")).selected(current == Some(name)).build() {
            app.bench_stage.view = StageView::Draft;
            super::hop(app, Address::Other { kind: "hud".into(), rest: format!("{package}/{name}") });
        }
    };
    if let Ok(list) = &list {
        for row in list["huds"].as_array().into_iter().flatten() {
            if let (Some(name), Some(package)) = (row["name"].as_str(), row["package"].as_str()) {
                entry(name, package, name);
            }
        }
        ui.separator();
    } else {
        ui.text_disabled("Open a checkout for package HUDs.");
    }
    entry(hud_kit::views::superbounce_all::NAME, "superbounce", "Superbounce · combined preview");
}

/// Choose a profile and a named moment before drawing the same PNG as the API.
fn kit_draft(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, image: &mut StageImage) {
    const LAYOUTS: [&str; 3] = ["halo1", "halo2", "halo3"];
    let Some(rail) = &image.rail else { return };
    if rail.read["error"].is_string() {
        return;
    }
    let selected = image.layout.get_or_insert(1);
    if let Some(i) = controls::segmented(ui, &["Halo 1", "Halo 2", "Halo 3"], "kit-layout", *selected) {
        *selected = i;
    }
    let layout = LAYOUTS[*selected];
    let width = ui.content_region_avail()[0];
    if width > 510.0 {
        ui.same_line();
    }
    let label = format!("State · {}", image.state);
    if let Some(_combo) = theme::combo(ui, "##kit-state", &label, ui.content_region_avail()[0].min(300.0)) {
        for state in rail.read["states"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if ui.selectable_config(state).selected(state == image.state).build() {
                image.state = state.to_owned();
            }
        }
    }
    let key = format!("kit:{}:{layout}:{}", rail.key, image.state);
    if image.key != key || image.rendered.is_null() {
        image.rendered = Value::Null;
        match crate::api::kit_draft(app, &rail.name, layout, &image.state) {
            Ok((png, rendered)) => {
                if let Err(e) = image.load(&key, &png) {
                    ui.text_colored(theme::WARN, e);
                    return;
                }
                image.rendered = rendered;
            }
            Err(e) => {
                ui.text_colored(theme::WARN, format!("Could not draw this HUD: {e}"));
                return;
            }
        }
    }
    let [w, h] = ui.content_region_avail();
    let zoom = (w / image.size[0] as f32).min(h / image.size[1] as f32).clamp(0.25, 1.0);
    image.draw(ui, gpu, zoom);
}

/// Show the visible values even without disc fonts, then the complete file.
fn kit_rail(ui: &Ui, image: &StageImage, view: StageView) {
    let Some(KitRail { read, .. }) = &image.rail else { return };
    if let Some(e) = read["error"].as_str() {
        ui.text_colored(theme::WARN, e);
        return;
    }
    if view == StageView::Draft && let Some(elements) = image.rendered["elements"].as_array() {
        theme::section(ui, "VISIBLE FIELDS");
        if !elements.iter().any(|e| e["drawn"] == true) {
            ui.text_disabled("No fields in this state.");
        }
        for field in elements.iter().filter(|e| e["drawn"] == true) {
            let label = field["text"].as_str().filter(|s| !s.is_empty()).or_else(|| field["id"].as_str());
            ui.text_wrapped(label.unwrap_or_default());
        }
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
