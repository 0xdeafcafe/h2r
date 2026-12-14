//! Live Metal allocations for the renderer's size-dependent textures.
//! A view, a cached binding or a queued command can outlive the texture's
//! original owner. Associate the two gauges with the allocation itself so
//! those references keep the bytes visible, without taking a reference here.

/// A fixed set of probe names, never derived from a map or device label.
pub struct Owner {
    #[cfg(target_os = "macos")]
    count: mem_watch::Counter,
    #[cfg(target_os = "macos")]
    bytes: mem_watch::Counter,
}

macro_rules! owner {
    ($id:ident, $name:literal) => {
        pub static $id: Owner = Owner {
            #[cfg(target_os = "macos")]
            count: mem_watch::Counter::new(concat!("gfx.metal_", $name, "_textures")),
            #[cfg(target_os = "macos")]
            bytes: mem_watch::Counter::new(concat!("gfx.metal_", $name, "_bytes")),
        };
    };
}

owner!(SCENE, "scene");
owner!(GAME, "game");
owner!(AUXILIARY, "auxiliary");
owner!(PRESENTER, "presenter");
owner!(HANDOFF, "handoff");
owner!(GLOW, "glow");
owner!(SCREEN, "screen");
owner!(SNAPSHOT, "snapshot");
owner!(SMAA, "smaa");
owner!(GLAMOUR, "glamour");
owner!(SHOWCASE, "showcase");
owner!(UI_TARGET, "ui_target");
owner!(UI_BITMAP, "ui_bitmap");
owner!(UI_GLYPH, "ui_glyph");
owner!(UI_MOVIE, "ui_movie");

/// These are overlapping subsets of the allocation gauges. Count each
/// texture once in each cache, even across multiple materials and views.
#[derive(Clone, Copy)]
pub enum Cache {
    Glow,
    World,
}

/// Kept beside a cache key and dropped when that key leaves the cache.
/// No texture or view references are stored here.
pub struct Bindings {
    #[cfg(target_os = "macos")]
    _charges: Vec<std::sync::Arc<metal::Charge>>,
}

impl Cache {
    pub fn bindings<'a>(self, views: impl Iterator<Item = &'a wgpu::TextureView>) -> Bindings {
        #[cfg(not(target_os = "macos"))]
        let _ = views;
        Bindings {
            #[cfg(target_os = "macos")]
            _charges: views
                .filter_map(|view| metal::binding(self, view.texture()))
                .collect(),
        }
    }
}

impl Owner {
    /// Create the underlying texture once. All mips, layers, samples and
    /// driver padding are included in Metal's reported size.
    pub fn create(
        &'static self,
        device: &wgpu::Device,
        desc: &wgpu::TextureDescriptor<'_>,
    ) -> wgpu::Texture {
        let texture = device.create_texture(desc);
        #[cfg(target_os = "macos")]
        metal::record(self, &texture);
        texture
    }
}

#[cfg(target_os = "macos")]
mod metal {
    use super::{Cache, Owner};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{AnyThread, DefinedClass, define_class, ffi, msg_send};
    use objc2_metal::MTLResource;
    use std::sync::{Arc, Mutex, Weak};

    owner!(GLOW_BOUND, "glow_bound");
    owner!(WORLD_BOUND, "world_bound");

    static KEY: u8 = 0;

    pub(super) struct Charge {
        _count: mem_watch::Gauge,
        pub(super) bytes: mem_watch::Gauge,
    }

    impl Charge {
        fn new(owner: &'static Owner, bytes: u64) -> Self {
            Self {
                _count: owner.count.track(1),
                bytes: owner.bytes.track(bytes),
            }
        }
    }

    struct Allocation {
        live: Charge,
        glow: Mutex<Weak<Charge>>,
        world: Mutex<Weak<Charge>>,
    }

    impl Allocation {
        fn binding(&self, cache: Cache) -> Arc<Charge> {
            let (owner, slot) = match cache {
                Cache::Glow => (&GLOW_BOUND, &self.glow),
                Cache::World => (&WORLD_BOUND, &self.world),
            };
            let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(charge) = slot.upgrade() {
                return charge;
            }
            let charge = Arc::new(Charge::new(owner, self.live.bytes.get()));
            *slot = Arc::downgrade(&charge);
            charge
        }
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements. The runtime
        // drops our ivars, which only subtract from process-wide atomics.
        #[unsafe(super(NSObject))]
        #[ivars = Allocation]
        struct TextureAccounting;
    );

    fn attach(owner: &'static Owner, object: &AnyObject, bytes: u64) {
        let this = TextureAccounting::alloc().set_ivars(Allocation {
            live: Charge::new(owner, bytes),
            glow: Mutex::default(),
            world: Mutex::default(),
        });
        // SAFETY: NSObject's init takes no arguments. The texture is live
        // for the whole call, and this private static key is assigned once,
        // before publishing the texture. The runtime retains only the
        // accounting object and releases it on the texture's deallocation.
        unsafe {
            let ticket: Retained<TextureAccounting> = msg_send![super(this), init];
            ffi::objc_setAssociatedObject(
                std::ptr::from_ref(object).cast_mut(),
                std::ptr::addr_of!(KEY).cast(),
                Retained::as_ptr(&ticket).cast_mut().cast(),
                ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
            );
        }
    }

    pub(super) fn record(owner: &'static Owner, texture: &wgpu::Texture) {
        // SAFETY: The HAL guard spans the size read and association.
        // Nothing destroys the resource or stores a pointer to it.
        if let Some(hal) = unsafe { texture.as_hal::<wgpu::hal::api::Metal>() } {
            let native = hal.raw_handle();
            attach(owner, native.as_ref(), native.allocatedSize() as u64);
        }
    }

    pub(super) fn binding(cache: Cache, texture: &wgpu::Texture) -> Option<Arc<Charge>> {
        // SAFETY: The guard keeps the texture alive. Only attach() writes
        // this key, once, before publishing a texture. Its value remains
        // a live TextureAccounting for the lifetime of the texture.
        unsafe {
            let hal = texture.as_hal::<wgpu::hal::api::Metal>()?;
            let object: &AnyObject = hal.raw_handle().as_ref();
            let value = ffi::objc_getAssociatedObject(object, std::ptr::addr_of!(KEY).cast());
            let ticket = value.cast::<TextureAccounting>().as_ref()?;
            Some(ticket.ivars().binding(cache))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        owner!(LIFETIME, "test_lifetime");
        owner!(VIEW, "test_view");

        #[test]
        fn texture_memory_tracks_the_final_native_reference() {
            let a = NSObject::new();
            let b = NSObject::new();
            let retained = a.clone();
            attach(&LIFETIME, &a, 64);
            attach(&LIFETIME, &b, 256);
            let reading = || {
                let gpu = mem_watch::gpu::census();
                (
                    gpu["gfx.metal_test_lifetime_textures"],
                    gpu["gfx.metal_test_lifetime_bytes"],
                )
            };
            drop(a);
            assert_eq!(reading(), (2, 320));
            drop(b);
            assert_eq!(reading(), (1, 64));
            drop(retained);
            assert_eq!(reading(), (0, 0));
        }

        #[test]
        fn texture_memory_charges_a_view_once_at_metal_size() {
            let Ok(ctx) = crate::GfxContext::headless() else {
                return;
            };
            let texture = VIEW.create(
                &ctx.device,
                &wgpu::TextureDescriptor {
                    label: Some("texture memory test"),
                    size: wgpu::Extent3d {
                        width: 128,
                        height: 64,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 3,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
            );
            let first = texture.create_view(&Default::default());
            let second = texture.create_view(&Default::default());
            // SAFETY: Only read the allocation size under the HAL guard.
            let Some(bytes) = (unsafe { texture.as_hal::<wgpu::hal::api::Metal>() })
                .map(|h| h.raw_handle().allocatedSize() as u64)
            else {
                return;
            };
            let glow = Cache::Glow.bindings([&first, &second].into_iter());
            let other = Cache::Glow.bindings([&second].into_iter());
            let world = Cache::World.bindings([&second].into_iter());
            assert_eq!(glow._charges.len(), 2);
            assert!(Arc::ptr_eq(&glow._charges[0], &glow._charges[1]));
            assert!(Arc::ptr_eq(&glow._charges[0], &other._charges[0]));
            assert!(!Arc::ptr_eq(&glow._charges[0], &world._charges[0]));
            assert_eq!(glow._charges[0].bytes.get(), bytes);
            let held = Arc::downgrade(&glow._charges[0]);
            drop(glow);
            assert!(held.upgrade().is_some());
            drop(other);
            assert!(held.upgrade().is_none());
            drop(world);
            drop(texture);
            drop(first);
            let gpu = mem_watch::gpu::census();
            assert_eq!(gpu["gfx.metal_test_view_textures"], 1);
            assert_eq!(gpu["gfx.metal_test_view_bytes"], bytes);
            drop(second);
        }
    }
}
