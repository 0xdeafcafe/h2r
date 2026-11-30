//! One shader module per distinct WGSL source and device, for the process.
//! A map's materials repeat a few hundred generated programs across models,
//! sets and passes; naga parses, validates and translates each source on
//! `create_shader_module`, so the load threads made the same module over
//! and over (docs/rewrites/native-render/objects/native-objects.md, "Shared program resources").
//! Pipelines still differ per layout and live in `pipelines`.

use std::sync::atomic::{AtomicU64, Ordering};

static PARSED: AtomicU64 = AtomicU64::new(0);
static REUSED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

/// The cache's key for `source`: two independent FNV-1a 64 passes with the
/// length folded in. A collision would hand one program another's module,
/// so the key is 128 bits wide.
pub fn key(source: &str) -> u128 {
    let mut a = 0xcbf2_9ce4_8422_2325u64;
    let mut b = 0x9e37_79b9_7f4a_7c15u64 ^ source.len() as u64;
    for &byte in source.as_bytes() {
        a = (a ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(5);
    }
    (u128::from(a) << 64) | u128::from(b)
}

/// The counters, named as `render.scene` lists them: sources parsed by
/// naga, sources served from the cache (parses avoided), sources the
/// device refused.
pub fn counters() -> impl Iterator<Item = (&'static str, u64)> {
    [
        ("native_shader_module_parsed", PARSED.load(Ordering::Relaxed)),
        ("native_shader_module_reused", REUSED.load(Ordering::Relaxed)),
        ("native_shader_module_refused", REFUSED.load(Ordering::Relaxed)),
    ]
    .into_iter()
}

#[cfg(feature = "gpu")]
mod gpu {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};

    type Slot = Arc<OnceLock<Option<wgpu::ShaderModule>>>;

    /// Per key the device the module belongs to and the module's slot. A
    /// slot is filled outside the map's lock, by whichever thread asks
    /// first; the others block on it rather than parse the same source.
    static MODULES: Mutex<Option<HashMap<u128, (wgpu::Device, Slot)>>> = Mutex::new(None);

    /// The module for `source` on `device`, made (parsed and validated) the
    /// first time and shared after. `None` when the device refuses it.
    pub fn module(device: &wgpu::Device, label: &'static str, source: &str) -> Option<wgpu::ShaderModule> {
        let key = key(source);
        let slot = {
            let mut guard = MODULES.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(HashMap::new);
            match map.get(&key) {
                Some((owner, slot)) if owner == device => Arc::clone(slot),
                _ => {
                    let slot = Slot::default();
                    map.insert(key, (device.clone(), Arc::clone(&slot)));
                    slot
                }
            }
        };
        let mut made = false;
        let module = slot.get_or_init(|| {
            made = true;
            let module = gfx::program::validated_resource(device, || {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(label),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                })
            });
            if module.is_some() {
                PARSED.fetch_add(1, Ordering::Relaxed);
            } else {
                REFUSED.fetch_add(1, Ordering::Relaxed);
            }
            module
        });
        if !made {
            REUSED.fetch_add(1, Ordering::Relaxed);
        }
        module.clone()
    }
}

#[cfg(feature = "gpu")]
pub use gpu::module;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_sources_share_a_key_and_distinct_ones_do_not() {
        let a = "fn vs_main() {}";
        assert_eq!(key(a), key(&String::from(a)));
        assert_ne!(key(a), key("fn fs_main() {}"));
        assert_ne!(key("abc"), key("abd"));
        assert_ne!(key("abc"), key("abcd"));
        assert_ne!(key(""), key("\0"));
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_second_ask_for_a_source_parses_nothing() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let src = "@vertex fn vs_main(@location(0) p: vec4f) -> @builtin(position) vec4f { return p; } // cache test";
        let (p0, r0) = (PARSED.load(Ordering::Relaxed), REUSED.load(Ordering::Relaxed));
        assert!(module(&ctx.device, "test", src).is_some());
        assert!(module(&ctx.device, "test", &String::from(src)).is_some());
        assert_eq!(PARSED.load(Ordering::Relaxed) - p0, 1);
        assert_eq!(REUSED.load(Ordering::Relaxed) - r0, 1);
    }
}
