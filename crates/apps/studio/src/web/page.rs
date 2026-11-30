//! The page side of the web build (docs/apps/studio-web/web-editor.md, "How files
//! get in"): the file picker, a `.map` dropped on the window, the download
//! of a patched copy, and the status line over the canvas.
//!
//! Files are read on the main thread: `Blob.arrayBuffer()` copies the
//! picked or dropped `File` into the module's memory, up to
//! [`MAX_MAP_BYTES`](super::shell::MAX_MAP_BYTES). Dear ImGui's provider and this module share one
//! memory on one thread (the dear-imgui-rs WASM guide, "Runtime model"), so
//! the read is not done in a worker the way the site's player does it.

use std::cell::RefCell;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, DragEvent, Event, File, HtmlAnchorElement, HtmlCanvasElement,
    HtmlElement, HtmlInputElement, Url,
};

use super::shell::{Incoming, refusal};

/// The page's hidden file input, made by [`install`].
const INPUT_ID: &str = "studio-file";
/// The page's status line over the canvas (`web/halo2/public/editor/index.html`).
const STATUS_ID: &str = "studio-status";

thread_local! {
    /// What the page has for the shell, taken each frame.
    static INBOX: RefCell<Vec<Incoming>> = const { RefCell::new(Vec::new()) };
}

/// Everything the page has handed in since the last call.
pub fn take() -> Vec<Incoming> {
    INBOX.with_borrow_mut(std::mem::take)
}

fn post(event: Incoming) {
    INBOX.with_borrow_mut(|inbox| inbox.push(event));
}

fn text(e: wasm_bindgen::JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

/// Show `message` over the canvas, or hide the status line (`None`).
pub fn status(message: Option<&str>) {
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(STATUS_ID))
    else {
        return;
    };
    el.set_text_content(message);
    if let Ok(el) = el.dyn_into::<HtmlElement>() {
        let _ = el.style().set_property("display", if message.is_some() { "block" } else { "none" });
    }
}

/// Make the hidden file input and listen for picks and for files dropped
/// on `canvas`.
pub fn install(canvas: &HtmlCanvasElement) -> Result<(), String> {
    let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
    let input: HtmlInputElement = match document.get_element_by_id(INPUT_ID) {
        Some(el) => el.dyn_into().map_err(|_| format!("#{INPUT_ID} is not an input"))?,
        None => {
            let el: HtmlInputElement =
                document.create_element("input").map_err(text)?.dyn_into().map_err(|_| "no input element")?;
            el.set_id(INPUT_ID);
            el.set_type("file");
            el.set_accept(".map");
            let _ = el.style().set_property("display", "none");
            document.body().ok_or("no body")?.append_child(&el).map_err(text)?;
            el
        }
    };
    let picked = input.clone();
    let on_change = Closure::<dyn FnMut(Event)>::new(move |_e: Event| {
        if let Some(file) = picked.files().and_then(|list| list.item(0)) {
            read(file);
        }
        // The same file can be picked again.
        picked.set_value("");
    });
    input
        .add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref())
        .map_err(text)?;
    on_change.forget();

    // A drop needs dragover's default prevented first.
    let on_over = Closure::<dyn FnMut(DragEvent)>::new(move |e: DragEvent| {
        e.prevent_default();
        if let Some(dt) = e.data_transfer() {
            dt.set_drop_effect("copy");
        }
    });
    let on_drop = Closure::<dyn FnMut(DragEvent)>::new(move |e: DragEvent| {
        e.prevent_default();
        if let Some(file) = e.data_transfer().and_then(|dt| dt.files()).and_then(|list| list.item(0)) {
            read(file);
        }
    });
    canvas
        .add_event_listener_with_callback("dragover", on_over.as_ref().unchecked_ref())
        .map_err(text)?;
    canvas
        .add_event_listener_with_callback("drop", on_drop.as_ref().unchecked_ref())
        .map_err(text)?;
    on_over.forget();
    on_drop.forget();
    Ok(())
}

/// Show the file picker. Browsers let a page open it shortly after the
/// visitor's click or key press; the shell asks for it on the frame after
/// File > Open map, inside that window.
pub fn pick() {
    if let Some(input) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(INPUT_ID))
        .and_then(|el| el.dyn_into::<HtmlElement>().ok())
    {
        input.click();
    }
}

/// Read `file` into memory and hand it to the shell.
fn read(file: File) {
    let name = file.name();
    let size = file.size() as u64;
    if let Some(why) = refusal(&name, size) {
        post(Incoming::Failed(why));
        return;
    }
    post(Incoming::Reading(name.clone()));
    wasm_bindgen_futures::spawn_local(async move {
        let blob: &Blob = &file;
        match JsFuture::from(blob.array_buffer()).await {
            Ok(buffer) => {
                let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
                post(Incoming::Opened(name, bytes));
            }
            Err(e) => post(Incoming::Failed(format!("{name}: {}", text(e)))),
        }
    });
}

/// Download `bytes` as `name` through an object URL.
pub fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::of1(&array);
    let options = BlobPropertyBag::new();
    options.set_type("application/octet-stream");
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).map_err(text)?;
    let url = Url::create_object_url_with_blob(&blob).map_err(text)?;
    let a: HtmlAnchorElement =
        document.create_element("a").map_err(text)?.dyn_into().map_err(|_| "no anchor element")?;
    a.set_href(&url);
    a.set_download(name);
    a.click();
    // Freed once the browser has had the download long enough to start it.
    let revoke = Closure::<dyn FnMut()>::new(move || {
        let _ = Url::revoke_object_url(&url);
    });
    let _ = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.as_ref().unchecked_ref(), 60_000);
    revoke.forget();
    Ok(())
}

/// Go to another page of the site.
pub fn navigate(href: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_href(href);
    }
}
