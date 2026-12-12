//! The canvas's device for the draw (feature `draw`, wasm32 only): the
//! wasm-bindgen exports the game worker (`web/src/halo2/gameWorker.ts`)
//! calls around the raw `h2rt_*` ones (src/exports.rs).
//!
//! - [`h2rt_gpu`], once, before `h2rt_init`: the WebGPU device on the
//!   worker's `OffscreenCanvas` (`gfx::GfxContext::for_offscreen_canvas`,
//!   awaited on the browser's event loop), its presenter at the canvas's
//!   size, both handed to `services::draw::prepare`. `h2rt_init` then
//!   installs boot's renderer on them and sets the machine's presenter
//!   (`services::draw::take`).
//! - [`h2rt_resize`] and [`h2rt_render_options`], between steps: the
//!   canvas's size and the page's render options (`services::draw::resize`,
//!   `services::draw::set_options`), from the next frame. The in-game
//!   Graphics rows lie over the page's options at each frame
//!   (`services::draw`), so the page needs no call for them.
//!
//! A worker without WebGPU calls neither: `h2rt_init` installs no renderer
//! and the machine runs with no canvas.

use wasm_bindgen::prelude::*;

use crate::services::draw;

fn fail(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

use crate::host::log_line as log;

/// The Graphics rows from `text`: `field=value` pairs
/// (`native_render::options::FIELDS`, the values `RenderOptions::apply`
/// reads), separated by `&`, `;`, commas or spaces, over the retail rows.
/// Empty is retail.
fn render_options(text: &str) -> Result<native_render::RenderOptions, String> {
    let mut options = native_render::RenderOptions::default();
    for pair in text.split(['&', ';', ',', ' ', '\n', '\t']).filter(|p| !p.is_empty()) {
        let (field, value) = pair.split_once('=').ok_or_else(|| format!("render options: {pair:?} is not field=value"))?;
        options.apply(field.trim(), value.trim())?;
    }
    Ok(options)
}

/// Makes the WebGPU device on `canvas` (at its `width` by `height`, which
/// the worker sets first), its presenter, and hands both with the Graphics
/// rows `options` ([`render_options`]) to `services::draw::prepare` for
/// the next `h2rt_init`. Resolves to the adapter's name; rejects with why
/// there is no device.
#[wasm_bindgen]
pub async fn h2rt_gpu(canvas: web_sys::OffscreenCanvas, options: String) -> Result<String, JsValue> {
    // The first entry with WebGPU: a panic making the device is logged too.
    crate::host::log_panics();
    let options = render_options(&options).map_err(fail)?;
    let size = (canvas.width().max(1), canvas.height().max(1));
    // No compile thread, no pipeline cache: the worker has one thread and
    // no disk. Set before the first device.
    gfx::options::set(gfx::options::GfxOptions::web());
    let (ctx, surface) = gfx::GfxContext::for_offscreen_canvas(canvas)
        .await
        .map_err(|e| fail(format!("WebGPU: {e}")))?;
    // The browser reports a refused resource here, after the call that
    // made it (gfx::program::validated_resource cannot wait for it): the
    // log gets the first few, where wgpu's default would panic.
    ctx.device.on_uncaptured_error(std::sync::Arc::new(|error| {
        static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n < 16 {
            log(&format!("WebGPU: {error}"));
        } else if n == 16 {
            log("WebGPU: more errors; only the first 16 are logged");
        }
    }));
    let presenter = gfx::Presenter::new(&ctx, surface, size).map_err(|e| fail(format!("the canvas: {e}")))?;
    let adapter = ctx.adapter.get_info().name;
    draw::prepare(ctx, presenter, size, options);
    Ok(adapter)
}

/// The canvas's new size in device pixels, from the next frame; zero
/// sizes are ignored.
#[wasm_bindgen]
pub fn h2rt_resize(width: u32, height: u32) {
    draw::resize((width, height));
}

/// The Graphics rows ([`render_options`]), from the next frame.
#[wasm_bindgen]
pub fn h2rt_render_options(options: &str) -> Result<(), JsValue> {
    draw::set_options(render_options(options).map_err(fail)?);
    Ok(())
}
