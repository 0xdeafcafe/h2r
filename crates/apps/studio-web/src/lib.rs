//! Studio in the browser (docs/apps/studio-web/web-editor.md): the
//! wasm32-unknown-unknown module the page at /editor/ loads. All of the
//! editor is Studio's `web` build (`studio::web`); this crate is the module's
//! allocator and its start function. `scripts/studio-web.sh` builds it with
//! the link arguments the Dear ImGui provider needs and runs wasm-bindgen.
//!
//! On a native target the crate is empty, so workspace builds pass over it.

#![cfg(target_arch = "wasm32")]

use wasm_bindgen::prelude::wasm_bindgen;

/// Rust and the `imgui-sys-v1` provider allocate from one shared memory
/// through the provider's allocator (the dear-imgui-rs WASM guide).
#[global_allocator]
static ALLOCATOR: dear_imgui_rs::sys::WasmProviderAllocator = dear_imgui_rs::sys::WasmProviderAllocator;

/// The files of the `ui` package, by their paths in it (`build.rs`).
#[cfg(feature = "screens")]
mod ui {
    include!(concat!(env!("OUT_DIR"), "/ui_files.rs"));
}

/// Called by the module's `init`: starts Studio on the page's canvas.
#[wasm_bindgen(start)]
pub fn start() {
    // The tag definitions, before the tag document reads one.
    tags::defs::install(tag_defs_data::FILES);
    #[cfg(feature = "screens")]
    studio::web::bring_ui(ui::UI);
    studio::web::start();
}
