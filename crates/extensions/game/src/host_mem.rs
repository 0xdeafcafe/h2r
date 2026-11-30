//! This process's memory, for the sim report's `wall` block
//! (docs/live/sim-bench/sim.md §6): peak resident set everywhere, and the
//! physical footprint on macOS, where the two differ by the clean mapped
//! pages (the shared dylib's code, the disc image's resident pages).

use live_proto::host_pack::memory::ResidentMemory;
use sim_bench::metrics::MemoryUsage;

/// The Linux split is read only on demand because smaps walks the mappings.
pub(super) fn resident_split() -> Option<ResidentMemory> {
    #[cfg(target_os = "linux")]
    {
        ResidentMemory::from_rollup(&std::fs::read_to_string("/proc/self/smaps_rollup").ok()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// The process's memory now. `ru_maxrss` is a high-water mark, so this is
/// safe to sample wherever a report is built.
pub fn usage() -> MemoryUsage {
    MemoryUsage {
        peak_rss_mib: peak_rss_mib(),
        footprint_mib: footprint_mib(),
        ..MemoryUsage::default()
    }
}

/// The bytes of the regular files under `root`, for the report's
/// `wall.data_dir_bytes`. Symbolic links are not followed (a linked map is
/// not the run's own data); a hard link counts at each name. `None` when
/// `root` cannot be read.
pub fn dir_bytes(root: &std::path::Path) -> Option<u64> {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    let mut first = true;
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) if !first => continue,
            Err(_) => return None,
        };
        first = false;
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    Some(total)
}

/// `getrusage`'s `ru_maxrss`: KiB on Linux and bytes on macOS, by host;
/// MiB out.
fn peak_rss_mib() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: rusage has no preconditions; the result is by value.
        let mut rusage = unsafe { std::mem::zeroed::<libc::rusage>() };
        // SAFETY: a valid pointer to that struct.
        let ok = unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut rusage) } == 0;
        if !ok {
            return 0;
        }
        let raw = rusage.ru_maxrss.max(0) as u64;
        let bytes = if cfg!(target_os = "macos") {
            raw
        } else {
            raw * 1024
        };
        bytes / (1 << 20)
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// Returns a snapshot of the calling process's resource use.
#[cfg(target_os = "macos")]
pub(super) fn process_rusage() -> Option<libc::rusage_info_v4> {
    mem_watch::process_rusage(std::process::id())
}

/// The physical footprint in MiB on macOS.
fn footprint_mib() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        process_rusage().map(|info| info.ri_phys_footprint / (1 << 20))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_has_a_peak_rss() {
        let m = usage();
        assert!(m.peak_rss_mib > 0, "{m:?}");
    }

    #[test]
    fn a_directory_totals_its_files_and_ignores_links() {
        let dir = std::env::temp_dir().join(format!(
            "h2-dir-bytes-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("one"), [0u8; 10]).unwrap();
        std::fs::write(dir.join("a/two"), [0u8; 5]).unwrap();
        std::fs::write(dir.join("a/b/three"), [0u8; 1]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("one"), dir.join("link")).unwrap();
        assert_eq!(dir_bytes(&dir), Some(16));
        assert_eq!(dir_bytes(&dir.join("missing")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_footprint_is_reported_where_the_host_has_one() {
        let m = usage();
        if cfg!(target_os = "macos") {
            assert!(m.footprint_mib.is_some_and(|f| f > 0), "{m:?}");
        } else {
            assert_eq!(m.footprint_mib, None);
        }
    }
}
