//! The page glue (docs/apps/play-web/web-scene.md, "Interfaces"): the module's
//! exports the scene worker (`web/src/halo2/menuSceneWorker.ts`) calls, and the
//! worker's file reads the scene load goes through.
//!
//! `start` makes the WebGPU device on the worker's OffscreenCanvas
//! (asynchronously, the browser's way; the host's `pollster` has no place
//! here), loads the scene and uploads it. `Viewer::frame` draws one frame;
//! the worker calls it from its animation frame callback, so no thread is
//! started and nothing is read from the environment.

use std::io::{self, Read, Seek, SeekFrom};

use h2_web::boot::{Part, Place};
use serde::Deserialize;
use wasm_bindgen::prelude::*;

use crate::camera::{Orbit, PERIOD};
use crate::render::Renderer;
use crate::scene::{self, Sources};

#[wasm_bindgen]
extern "C" {
    /// Up to `len` bytes at `offset` of the worker's file `handle`; fewer
    /// at its end.
    #[wasm_bindgen(js_namespace = h2scene, js_name = readAt)]
    fn read_at(handle: u32, offset: f64, len: u32) -> js_sys::Uint8Array;
    /// The size of the file `handle` in bytes.
    #[wasm_bindgen(js_namespace = h2scene, js_name = size)]
    fn file_size(handle: u32) -> f64;
}

/// A file the worker holds, read through `h2scene.readAt` (the worker's
/// `FileReaderSync`), as `h2_web::PageFile` reads the disc worker's.
#[derive(Clone, Copy)]
struct PageFile {
    handle: u32,
    pos: u64,
    len: u64,
}

impl PageFile {
    fn new(handle: u32) -> Self {
        Self { handle, pos: 0, len: file_size(handle) as u64 }
    }
}

impl Read for PageFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min((self.len - self.pos) as usize).min(u32::MAX as usize);
        let got = read_at(self.handle, self.pos as f64, want as u32);
        let n = (got.length() as usize).min(want);
        got.subarray(0, n as u32).copy_to(&mut buf[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for PageFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let next = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = next.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
}

/// `start`'s second argument: the maps as the boot load names them
/// (`h2_web::boot::Spec`), with the scene worker's handles.
#[derive(Deserialize)]
struct Spec {
    mainmenu: Place,
    #[serde(default)]
    shared: Option<Place>,
    #[serde(default)]
    single_player_shared: Option<Place>,
}

/// A file the worker holds, as the load reads it: the loose file, or the
/// entry at `inside` of the disc image.
fn part(p: &Place, fallback: &str) -> Result<Part<PageFile>, String> {
    let f = PageFile::new(p.handle);
    let (base, length) = match p.inside.as_deref() {
        Some(path) if !path.is_empty() => h2_web::report::iso_file(f, path)?,
        _ => (0, f.len),
    };
    let name = match p.name.is_empty() {
        false => p.name.clone(),
        true => p.inside.as_deref().and_then(|s| s.rsplit('/').next()).unwrap_or(fallback).to_owned(),
    };
    Ok(Part { name, reader: PageFile::new(p.handle), base, length })
}

fn fail(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// The scene on the worker's canvas.
#[wasm_bindgen]
pub struct Viewer {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    orbit: Orbit,
    stats: String,
}

#[wasm_bindgen]
impl Viewer {
    /// Draws the frame `time_ms` into the page's clock at `width` by
    /// `height` device pixels, resizing the canvas when they change.
    pub fn frame(&mut self, time_ms: f64, width: u32, height: u32) -> Result<(), JsValue> {
        let max = self.device.limits().max_texture_dimension_2d;
        let (width, height) = (width.clamp(1, max), height.clamp(1, max));
        if (width, height) != (self.config.width, self.config.height) {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
        let (frame, reconfigure) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => (f, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (f, true),
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return Ok(()),
            wgpu::CurrentSurfaceTexture::Validation => return Err(fail("the canvas texture failed WebGPU validation")),
        };
        let view = frame.texture.create_view(&Default::default());
        // Within one orbit, so f32 keeps its precision however long the
        // page stays open.
        let t = ((time_ms / 1000.0) % f64::from(PERIOD)) as f32;
        let view_proj = self.orbit.view_proj(t, width as f32 / height as f32);
        self.renderer.render(&self.device, &self.queue, &view, [width, height], &view_proj);
        self.queue.present(frame);
        if reconfigure {
            self.surface.configure(&self.device, &self.config);
        }
        Ok(())
    }

    /// What the load read (`scene::Stats`), as JSON.
    pub fn stats(&self) -> String {
        self.stats.clone()
    }
}

/// Starts the scene on `canvas`: makes the device, loads the maps `spec`
/// names (`Spec`, JSON) through the worker's files, uploads the scene.
#[wasm_bindgen]
pub async fn start(canvas: web_sys::OffscreenCanvas, spec: String) -> Result<Viewer, JsValue> {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("play-web: {info}")));
    }));
    let spec: Spec = serde_json::from_str(&spec).map_err(fail)?;
    let (width, height) = (canvas.width().max(1), canvas.height().max(1));
    let instance =
        wgpu::util::new_instance_with_webgpu_detection(wgpu::InstanceDescriptor::new_without_display_handle()).await;
    let surface = instance.create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas)).map_err(fail)?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await
        .map_err(|e| fail(format!("this browser offers no WebGPU adapter ({e})")))?;
    // No compute or storage: WebGL2-sized limits with the adapter's own
    // texture sizes and alignment, as Studio's web build asks for.
    let required_limits =
        wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()).using_alignment(adapter.limits());
    let (device, queue) =
        adapter.request_device(&wgpu::DeviceDescriptor { required_limits, ..Default::default() }).await.map_err(fail)?;
    let caps = surface.get_capabilities(&adapter);
    // A plain format: the shading is in gamma space (render.rs).
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| !f.is_srgb())
        .or_else(|| caps.formats.first().copied())
        .ok_or_else(|| fail("the canvas offers no surface format"))?;
    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width,
        height,
        present_mode: wgpu::PresentMode::Fifo,
        alpha_mode: wgpu::CompositeAlphaMode::Auto,
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
    };
    surface.configure(&device, &config);

    let optional = |p: &Option<Place>, name: &str| p.as_ref().and_then(|p| part(p, name).ok());
    let sources = Sources {
        map: part(&spec.mainmenu, "mainmenu.map").map_err(fail)?,
        shared: optional(&spec.shared, "shared.map"),
        single_player_shared: optional(&spec.single_player_shared, "single_player_shared.map"),
    };
    let scene = scene::load(sources).map_err(fail)?;
    let orbit = Orbit::around(scene.bounds.0, scene.bounds.1);
    let stats = serde_json::to_string(&scene.stats).map_err(fail)?;
    let renderer = Renderer::new(&device, &queue, format, scene);
    Ok(Viewer { surface, config, device, queue, renderer, orbit, stats })
}
