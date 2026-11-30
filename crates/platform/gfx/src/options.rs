//! The process-wide options gfx reads once: how many pipeline compile
//! workers to start, where the pipeline cache lives and how many programs
//! it prewarms (docs/runtime/switches.md: `H2_GFX_COMPILE_THREADS`,
//! `H2_PIPELINE_CACHE`, `H2_PREWARM_PROGRAMS`).
//!
//! A host reads them from the environment ([`GfxOptions::from_env`]); the
//! web build has no environment, so the page's caller passes them in with
//! [`set`] before the first device is made, and without it gets
//! [`GfxOptions::web`] (docs/runtime/web-runtime/wasm32-port.md, `gfx`).

use std::path::PathBuf;
use std::sync::OnceLock;

/// What [`Compiler::global`](crate::compile::Compiler::global),
/// [`pipeline_store::default_path`](crate::pipeline_store::default_path) and
/// [`pipeline_store::prewarm_cap`](crate::pipeline_store::prewarm_cap) answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GfxOptions {
    /// Pipeline compile workers; 0 builds every pipeline on its first user.
    pub compile_threads: usize,
    /// The pipeline cache file; `None` turns the cache off.
    pub pipeline_cache: Option<PathBuf>,
    /// Most programs prewarmed per scope.
    pub prewarm_programs: usize,
}

impl GfxOptions {
    /// The host's: `H2_GFX_COMPILE_THREADS` (default half the cores, 2 to
    /// 4), `H2_PIPELINE_CACHE` (default the cache directory's
    /// [`FILE_NAME`](crate::pipeline_store::FILE_NAME)) and
    /// `H2_PREWARM_PROGRAMS`.
    pub fn from_env() -> Self {
        Self {
            compile_threads: std::env::var("H2_GFX_COMPILE_THREADS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 4))),
            pipeline_cache: crate::pipeline_store::path_from(std::env::var_os("H2_PIPELINE_CACHE"), host_dirs::cache()),
            prewarm_programs: crate::pipeline_store::cap_from(std::env::var_os("H2_PREWARM_PROGRAMS")),
        }
    }

    /// The web build's: no compile thread (wasm32 has one), no pipeline
    /// cache (nothing is written to disk) and so nothing to prewarm.
    pub fn web() -> Self {
        Self { compile_threads: 0, pipeline_cache: None, prewarm_programs: 0 }
    }

    /// This target's when nobody [`set`] any: [`from_env`](Self::from_env)
    /// on a host, [`web`](Self::web) on wasm32.
    pub fn for_target() -> Self {
        if cfg!(target_arch = "wasm32") { Self::web() } else { Self::from_env() }
    }
}

static OPTIONS: OnceLock<GfxOptions> = OnceLock::new();

/// Sets the options, before the first device is made: what [`get`] answers
/// from then on. `false` (and nothing changes) when they were already set.
/// On wasm32 a compile thread count above 0 is read as 0: the target cannot
/// start threads.
pub fn set(options: GfxOptions) -> bool {
    OPTIONS.set(options).is_ok()
}

/// The options: what [`set`] gave, else [`GfxOptions::for_target`], read
/// at each call (a host's environment as it is then).
pub fn get() -> GfxOptions {
    OPTIONS.get().cloned().unwrap_or_else(GfxOptions::for_target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_web_options_start_nothing_and_write_nothing() {
        let web = GfxOptions::web();
        assert_eq!(web.compile_threads, 0);
        assert_eq!(web.pipeline_cache, None);
        assert_eq!(web.prewarm_programs, 0);
    }

    #[test]
    fn the_host_default_starts_compile_workers() {
        // Read with the variables as the test process has them: unset in CI.
        if std::env::var_os("H2_GFX_COMPILE_THREADS").is_none() {
            assert!((2..=4).contains(&GfxOptions::from_env().compile_threads));
        }
        assert_eq!(GfxOptions::for_target(), GfxOptions::from_env());
    }
}
