//! The native loader: the generated module is a dylib opened with
//! `dlopen` or `LoadLibraryExW` (`LoadPackagedLibrary` in a UWP package),
//! its boot bridge installed and its rows registered with the runtime's
//! dispatch. Not on wasm32, where the module is the lifted wasm module the
//! page instantiates and `web-runtime` registers (`web_load.rs`,
//! docs/runtime/web-runtime/wasm32-port.md, "Host services").

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::{fallback, host_report, prune, shim};

/// A loaded generated module. Keep it alive while the runtime may call it.
pub struct Module {
    _lib: libloading::Library,
    pub entries: usize,
    pub resumes: usize,
    pub slim: bool,
    /// The replaced entries the lift cut, from the module's pruned table
    /// (empty: nothing left out). Boot checks them against its plan
    /// (`boot::registration::check_pruned`).
    pub pruned: Vec<emit::pruned::Root>,
}

/// Opens the generated module. In a packaged (UWP) process on Windows a
/// module inside the package is opened with `LoadPackagedLibrary`, the
/// app container's loader (the Xbox app, docs/apps/uwp-host/xbox.md); everything
/// else, and every other platform, uses `dlopen` or `LoadLibraryExW`.
pub(crate) unsafe fn open_module(path: &Path) -> Result<libloading::Library> {
    #[cfg(windows)]
    if let Some(root) = packaged::package_root()
        && let Some(rel) = crate::package_relative(path, &root)
    {
        return unsafe { packaged::load(&rel) };
    }
    Ok(unsafe { emit::host::open_library(path) }?)
}

#[cfg(windows)]
mod packaged {
    use std::ffi::c_void;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentPackagePath(length: *mut u32, path: *mut u16) -> i32;
        fn LoadPackagedLibrary(name: *const u16, reserved: u32) -> *mut c_void;
    }

    /// The installed package's root, when this process has package identity.
    pub fn package_root() -> Option<PathBuf> {
        let mut len = 0u32;
        // ERROR_INSUFFICIENT_BUFFER with the length when packaged,
        // APPMODEL_ERROR_NO_PACKAGE otherwise.
        // SAFETY: a null buffer with a zero length only asks for the length.
        if unsafe { GetCurrentPackagePath(&mut len, std::ptr::null_mut()) } != 122 || len == 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        // SAFETY: `buf` holds `len` units.
        if unsafe { GetCurrentPackagePath(&mut len, buf.as_mut_ptr()) } != 0 {
            return None;
        }
        buf.truncate(buf.iter().position(|&c| c == 0).unwrap_or(buf.len()));
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buf)))
    }

    /// # Safety
    /// As `libloading::Library::new`: the module's initialisers run.
    pub unsafe fn load(rel: &Path) -> anyhow::Result<libloading::Library> {
        let wide: Vec<u16> = rel
            .as_os_str()
            .encode_wide()
            .map(|c| {
                if c == u16::from(b'/') {
                    u16::from(b'\\')
                } else {
                    c
                }
            })
            .chain([0])
            .collect();
        // SAFETY: NUL-terminated; the caller's contract for the rest.
        let h = unsafe { LoadPackagedLibrary(wide.as_ptr(), 0) };
        if h.is_null() {
            anyhow::bail!(
                "LoadPackagedLibrary({}): {}",
                rel.display(),
                std::io::Error::last_os_error()
            );
        }
        // SAFETY: a module handle we own from here on.
        Ok(unsafe { libloading::os::windows::Library::from_raw(h as isize) }.into())
    }
}

impl Module {
    /// With a module built with `H2_PGO=gen`, write its raw profile now
    /// (`H2_PGO_OUT`, default `$TMPDIR/h2.profraw`) and say so on stderr.
    /// The profile runtime writes it again at exit; this one covers a run
    /// that ends here (`H2_BOOT_STOP_AT_PRESENT`) but not the process.
    pub fn write_profile(&self) {
        // SAFETY: load_module only accepts our modules.
        match unsafe { emit::compile::pgo::write_profile(&self._lib) } {
            None => {}
            Some(Ok(path)) => eprintln!("pgo: raw profile written to {}", path.display()),
            Some(Err(e)) => eprintln!("pgo: {e}"),
        }
    }
}

/// Install `bridge` into a generated dylib's boot bridge: the whole table
/// where it has `h2boot_install_v3`, else (a module built before
/// `h2abi_v1_exit`) the v2 prefix, whose `charge` and `fast_release` its
/// handlers still call. Returns the version installed.
///
/// # Safety
/// `lib` must be a dylib built with [`BRIDGE`] (any version) for this host.
pub unsafe fn install_bridge(lib: &libloading::Library, bridge: &shim::Bridge) -> Result<u32> {
    type Install = unsafe extern "C" fn(*const shim::Bridge, usize) -> u32;
    let (version, size, install) = unsafe {
        if let Ok(f) = lib.get::<Install>(b"h2boot_install_v3") {
            (3, std::mem::size_of::<shim::Bridge>(), *f)
        } else {
            let f = lib
                .get::<Install>(b"h2boot_install_v2")
                .context("boot bridge predates optional callbacks; rebuild the generated module")?;
            (2, shim::Bridge::V2_SIZE, *f)
        }
    };
    if unsafe { install(bridge, size) } != 1 {
        bail!("boot bridge layout mismatch; rebuild the generated module");
    }
    Ok(version)
}

/// Load the generated dylib, install the bridge, and register every entry
/// and resume with the runtime's dispatch (RUNTIME-CONTRACT.md §3).
///
/// # Safety
/// `path` must be a dylib produced by [`build`] for this host.
pub unsafe fn load_module(path: &Path, rt: &runtime::Runtime, xbe_bytes: &[u8]) -> Result<Module> {
    let lib =
        unsafe { open_module(path) }.with_context(|| format!("loading {}", path.display()))?;
    unsafe {
        let version: libloading::Symbol<unsafe extern "C" fn() -> u32> =
            lib.get(b"h2gen_module_abi_version")?;
        if version() != runtime::cpu::ABI_VERSION {
            bail!(
                "module ABI {} != runtime {}",
                version(),
                runtime::cpu::ABI_VERSION
            );
        }
        install_bridge(&lib, &shim::bridge())?;
        let install_x87: libloading::Symbol<
            unsafe extern "C" fn(*const *const std::ffi::c_void, u32),
        > = lib.get(b"h2x87bridge_install")?;
        let fns = shim::x87_helpers();
        install_x87(fns.as_ptr(), fns.len() as u32);
        // A fast-tier module's own helpers (clif's bridge object).
        type InstallHelpers = unsafe extern "C" fn(*const *const std::ffi::c_void, u32);
        if let Ok(install_clif) = lib.get::<InstallHelpers>(b"h2clif_install_v1") {
            let fns = shim::clif_helpers();
            install_clif(fns.as_ptr(), fns.len() as u32);
        }
        let module: libloading::Symbol<*const runtime::H2GenModule> = lib.get(b"h2gen_module")?;
        let m = &**module;
        if m.abi_version != runtime::cpu::ABI_VERSION {
            bail!("module table ABI {}", m.abi_version);
        }
        let entries = std::slice::from_raw_parts(m.entries, m.entry_count as usize);
        let resumes = std::slice::from_raw_parts(m.resumes, m.resume_count as usize);
        let cold = match lib.get::<*const u32>(b"h2gen_cold_v1") {
            Ok(table) => {
                // The generated symbol starts with the two counts, followed
                // by those many [selector, owner] rows (emit's registry).
                let table = *table;
                let entries = *table as usize;
                let resumes = *table.add(1) as usize;
                let rows = table.add(2).cast::<[u32; 2]>();
                Some(fallback::ColdRoutes {
                    entries: std::slice::from_raw_parts(rows, entries),
                    resumes: std::slice::from_raw_parts(rows.add(entries), resumes),
                })
            }
            Err(_) => None,
        };
        // The lift's left-out code, if it left any (prune.rs).
        let pruned = match lib.get::<*const std::ffi::c_char>(emit::pruned::SYMBOL.as_bytes()) {
            Ok(text) => {
                let text = std::ffi::CStr::from_ptr(*text).to_str().context("pruned table is not UTF-8")?;
                Some(emit::pruned::Table::parse(text).map_err(anyhow::Error::msg)?)
            }
            Err(_) => None,
        };
        if std::env::var_os(host_report::ENV).is_some_and(|p| !p.is_empty()) {
            anyhow::ensure!(cold.is_none(), "host audit requires a full generated module");
            rt.enable_guest_coverage(entries, resumes);
        }
        let mut rows = Vec::with_capacity(entries.len());
        for e in entries {
            let (Some(_), Some(v)) = (e.handler, e.abi_version) else {
                bail!("entry {:#x}: null row", e.addr)
            };
            if v() != runtime::cpu::ABI_VERSION {
                bail!("entry {:#x}: object ABI {}", e.addr, v());
            }
            rows.push(e.addr);
        }
        let res: Vec<(u32, u32, u32)> = resumes.iter().map(|r| (r.pc, r.owner, r.start)).collect();
        fallback::init_with_cold(xbe_bytes, &rows, &res, cold).map_err(anyhow::Error::msg)?;
        let pruned_table = pruned.as_ref().map(prune::runtime_table);
        if let Some(p) = &pruned_table {
            fallback::set_pruned(p.clone());
        }
        // Each row is registered as itself, a slim module's left-out owners
        // go to the interpreter, and the runtime hands every generated STOP
        // to the fallback (fallback.rs).
        rt.edit_dispatch(|d| -> Result<()> {
            d.register_generated_module(m, *version)
                .context("registering generated module")?;
            if let Some(cold) = cold {
                fallback::register_cold(d, cold, fallback::interpret_cold)
                    .context("registering slim host interpreter routes")?;
            }
            if let Some(p) = pruned_table {
                d.set_pruned(p);
            }
            Ok(())
        })?;
        fallback::install_stop_recovery(rt);
        Ok(Module {
            _lib: lib,
            entries: entries.len(),
            resumes: resumes.len(),
            slim: cold.is_some(),
            pruned: pruned.map(|t| t.roots).unwrap_or_default(),
        })
    }
}
