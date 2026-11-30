//! The browser's loader seam. On wasm32 the generated module is not a
//! dylib: it is the lifted wasm module (`wasmgen`) the page compiles and
//! instantiates beside this one, and `web-runtime` registers its rows with
//! the runtime's dispatch (`web_runtime::lifted::register`). Whatever runs
//! the boot there installs that loader with [`set_loader`]; until one is
//! installed [`load_module`] answers an error, as the native loader does
//! for a missing dylib (docs/runtime/web-runtime/wasm32-port.md, "Host services").

use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Result, bail};

/// A loaded generated module, as the native loader's `Module` reports it.
/// The lifted module's instance is the page's, so nothing is held here.
pub struct Module {
    pub entries: usize,
    pub resumes: usize,
    pub slim: bool,
    /// The replaced entries the lift cut (empty: nothing left out).
    pub pruned: Vec<emit::pruned::Root>,
}

impl Module {
    /// No profile runtime in the browser: nothing to write.
    pub fn write_profile(&self) {}
}

/// Loads and registers the generated module: `(module path, runtime, image)`.
pub type Loader = fn(&Path, &runtime::Runtime, &[u8]) -> Result<Module>;

static LOADER: OnceLock<Loader> = OnceLock::new();

/// Install the browser's loader. `false` when one is already installed.
pub fn set_loader(loader: Loader) -> bool {
    LOADER.set(loader).is_ok()
}

/// Load the generated module through the installed [`Loader`].
///
/// # Safety
/// As the native `load_module`: the loader registers code the runtime
/// calls, which must be the module built from `xbe_bytes`.
pub unsafe fn load_module(path: &Path, rt: &runtime::Runtime, xbe_bytes: &[u8]) -> Result<Module> {
    match LOADER.get() {
        Some(load) => load(path, rt, xbe_bytes),
        None => bail!(
            "loading {}: no module loader in the browser; web-runtime supplies the lifted module (recomp::set_loader)",
            path.display()
        ),
    }
}
