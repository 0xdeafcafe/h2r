//! The fast tier's shard object cache (docs/recompiler/clif/cranelift-tier.md, "The
//! object cache"): a shard whose owners and code generator are unchanged
//! is taken from the cache instead of being compiled again, and every
//! shard's object goes to disk as soon as its worker has it, so the
//! objects are never all in memory at once.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use cranelift_codegen::isa::OwnedTargetIsa;
use emit::Owner;

use crate::{Error, compile_shard, error, shards};

/// A store of shard objects shared between fast builds. Entries are named
/// by [`shard_key`] and written through a fresh temporary that is renamed
/// into place, so concurrent builds and checkouts can share one directory
/// (clang's `H2_OBJ_CACHE`).
#[derive(Debug, Clone)]
pub struct ObjCache {
    pub dir: PathBuf,
    /// Everything besides the owners and the ISA that decides a shard's
    /// machine code: a digest of the sources that lower IR to Cranelift
    /// (clif, ir, emit, x87, simd), the Cranelift version and the Rust
    /// compiler. Not the lifter's or the analyzer's: what they produce is
    /// the owners, which the key hashes in full.
    pub codegen: String,
}

/// `H2_CLIF_CACHE`: whether fast builds use the object cache. On unless
/// `off` or `0`.
pub fn enabled() -> Result<bool, String> {
    parse_enabled(std::env::var("H2_CLIF_CACHE").ok().as_deref())
}

fn parse_enabled(v: Option<&str>) -> Result<bool, String> {
    match v {
        None | Some("") | Some("on") | Some("1") => Ok(true),
        Some("off") | Some("0") => Ok(false),
        Some(v) => Err(format!("H2_CLIF_CACHE={v}: expected on or off")),
    }
}

/// FNV-1a 64 (as `emit::fnv64`) and a byte count over everything written
/// to it: the owners' `Debug` text streams through without being kept.
struct Fnv(u64, u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325, 0)
    }

    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= x as u64;
            self.0 = self.0.wrapping_mul(0x100_0000_01b3);
        }
        self.1 = self.1.wrapping_add(b.len() as u64);
    }

    /// A field with its length first, so two fields cannot run together.
    fn field(&mut self, b: &[u8]) {
        self.bytes(&(b.len() as u64).to_le_bytes());
        self.bytes(b);
    }
}

impl std::fmt::Write for Fnv {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.bytes(s.as_bytes());
        Ok(())
    }
}

/// The ISA's identity: its triple, the shared flags (the optimisation
/// level among them) and the ISA-specific flags (the CPU's features).
pub fn isa_identity(isa: &OwnedTargetIsa) -> String {
    let isa_flags: Vec<String> = isa.isa_flags().iter().map(|v| v.to_string()).collect();
    format!("{} | {} | {}", isa.triple(), isa.flags(), isa_flags.join(","))
}

/// The cache key of shard `stem` holding `owners`, given the code
/// generator's identity ([`ObjCache::codegen`]) and the ISA's
/// ([`isa_identity`]): those, the stem (the object's name and its probe's
/// symbol) and every field of every owner through their derived `Debug`,
/// in order. Every field, not only those lowering reads today, so a
/// lowering that starts reading another cannot reuse a stale object. The
/// second half is the number of bytes hashed.
pub fn shard_key(codegen: &str, isa: &str, stem: &str, owners: &[&Owner]) -> (u64, u64) {
    use std::fmt::Write;
    let mut h = Fnv::new();
    h.field(b"clif shard object 1");
    h.field(codegen.as_bytes());
    h.field(isa.as_bytes());
    h.field(stem.as_bytes());
    for o in owners {
        let _ = write!(
            h,
            "{:?}\u{1}{:?}\u{1}{:?}\u{1}{:?}\u{1}{}\u{1}{:?}\u{1}{:?}\u{2}",
            o.func, o.selectors, o.entries, o.resumes, o.entry_exits, o.loops, o.opt
        );
    }
    (h.0, h.1)
}

/// The entry's file name: an object (`.o`), so
/// `emit::compile::prune_obj_cache` ages it out with clang's.
fn entry_name(arch: &str, stem: &str, key: (u64, u64)) -> String {
    format!("{stem}.clif-{arch}.{:016x}{:012x}.o", key.0, key.1 & 0xffff_ffff_ffff)
}

/// Hard-link `from` to `to` (a copy across file systems), replacing `to`.
fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(to) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    let tmp = emit::output::Temporary::new(to)?;
    std::fs::copy(from, tmp.path())?;
    tmp.publish(to)
}

/// One shard's object, as [`compile_to_files`] made it.
struct Made {
    bytes: u64,
    reused: bool,
    /// The cache entry it came from or went to.
    entry: Option<PathBuf>,
}

/// Shard `stem`'s object in `obj/<stem>.o`: from the cache when it holds
/// the shard's key, else compiled and added to the cache.
fn shard_object(
    isa: &OwnedTargetIsa,
    ident: Option<(&ObjCache, &str, &str)>,
    stem: &str,
    owners: &[&Owner],
    obj: &Path,
    key_nanos: &AtomicU64,
) -> Result<Made, Error> {
    let dest = obj.join(format!("{stem}.o"));
    let entry = ident.map(|(c, isa_id, arch)| {
        let t = std::time::Instant::now();
        let key = shard_key(&c.codegen, isa_id, stem, owners);
        key_nanos.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        c.dir.join(entry_name(arch, stem, key))
    });
    if let Some(entry) = &entry
        && let Ok(m) = std::fs::metadata(entry)
        && m.is_file()
        && m.len() > 0
        && link_or_copy(entry, &dest).is_ok()
    {
        // Pruning by modification time drops the least recently used.
        let _ = std::fs::File::options()
            .append(true)
            .open(entry)
            .and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return Ok(Made { bytes: m.len(), reused: true, entry: Some(entry.clone()) });
    }
    let bytes = compile_shard(isa, stem, owners)?;
    let len = bytes.len() as u64;
    // Best effort: a cache that can't be written costs the next build a
    // compile, never this build its object.
    let entry = entry.filter(|e| emit::output::replace(e, &bytes).is_ok() && link_or_copy(e, &dest).is_ok());
    if entry.is_none() {
        emit::output::replace(&dest, &bytes).map_err(|e| error(None, format!("{}: {e}", dest.display())))?;
    }
    Ok(Made { bytes: len, reused: false, entry })
}

/// What [`compile_to_files`] made.
#[derive(Debug, Default)]
pub struct Files {
    /// `obj/<stem>.o` for every shard, in shard order.
    pub paths: Vec<PathBuf>,
    pub compiled: usize,
    pub reused: usize,
    pub bytes: u64,
    /// CPU seconds keying shards, summed over the workers.
    pub key_cpu_secs: f64,
    /// The cache entries this build used or added.
    pub entries: Vec<PathBuf>,
}

/// Every shard's object in `obj/<stem>.o`, on `jobs` threads, largest
/// shard first: taken from `cache` when it holds the shard's key, else
/// compiled ([`compile_shard`]). Each worker writes its object as soon as
/// it has it. The first error stops the build.
pub fn compile_to_files(
    isa: &OwnedTargetIsa,
    owners: &[Owner],
    jobs: usize,
    obj: &Path,
    cache: Option<&ObjCache>,
) -> Result<Files, Error> {
    let shards: Vec<(String, Vec<&Owner>)> = shards(owners).into_iter().collect();
    let size = |i: usize| {
        shards[i].1.iter().map(|o| o.func.blocks.values().map(|b| b.insns.len()).sum::<usize>()).sum::<usize>()
    };
    let mut order: Vec<usize> = (0..shards.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(size(i)));
    if let Some(c) = cache {
        // Without the directory every shard is compiled, as with no cache.
        let _ = std::fs::create_dir_all(&c.dir);
    }
    // The lowering's switches are part of the code too (`H2_FASTMEM`,
    // `H2_SSE_NATIVE`).
    let isa_id = format!(
        "{} | fastmem {} | sse {}",
        isa_identity(isa),
        crate::lower::fast_memory(),
        crate::lower::fast_sse()
    );
    let arch = isa.triple().architecture.to_string();
    let ident = cache.map(|c| (c, isa_id.as_str(), arch.as_str()));
    let key_nanos = AtomicU64::new(0);
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<Made, Error>>>> = shards.iter().map(|_| Mutex::new(None)).collect();
    let seats = emit::budget::Seats::new();
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            s.spawn(|| {
                let seat = seats.take();
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&i) = order.get(k) else { break };
                    let _token = seat.token();
                    let (stem, os) = &shards[i];
                    let r = shard_object(isa, ident, stem, os, obj, &key_nanos);
                    let failed = r.is_err();
                    *results[i].lock().unwrap() = Some(r);
                    if failed {
                        // Stop handing out work.
                        next.store(order.len(), Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let mut f = Files { paths: Vec::with_capacity(shards.len()), ..Default::default() };
    for ((stem, _), r) in shards.into_iter().zip(results) {
        match r.into_inner().unwrap() {
            Some(Ok(m)) => {
                f.paths.push(obj.join(format!("{stem}.o")));
                f.bytes += m.bytes;
                if m.reused {
                    f.reused += 1;
                } else {
                    f.compiled += 1;
                }
                f.entries.extend(m.entry);
            }
            Some(Err(e)) => return Err(e),
            None => return Err(error(None, format!("{stem}: not compiled (an earlier shard failed)"))),
        }
    }
    f.key_cpu_secs = key_nanos.into_inner() as f64 / 1e9;
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_parses() {
        for v in [None, Some(""), Some("on"), Some("1")] {
            assert_eq!(parse_enabled(v), Ok(true), "{v:?}");
        }
        for v in [Some("off"), Some("0")] {
            assert_eq!(parse_enabled(v), Ok(false), "{v:?}");
        }
        assert!(parse_enabled(Some("yes")).is_err());
    }

    #[test]
    fn fields_do_not_run_together() {
        let k = |a: &[u8], b: &[u8]| {
            let mut h = Fnv::new();
            h.field(a);
            h.field(b);
            (h.0, h.1)
        };
        assert_ne!(k(b"ab", b"c"), k(b"a", b"bc"));
    }
}
