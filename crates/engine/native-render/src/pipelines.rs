//! Native pipeline compilation and per-program prewarming. The private disk
//! archive contains shader fingerprints and exact pipeline descriptors. The
//! shader and its bind group layouts come from the current map and device.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak, mpsc};

use gfx::pipeline_store::PipelineStore;
use gfx::compile::{Compiler, Pending, PendingPipeline, Priority};
use gfx::pipeline::{PipelineKey, ShaderProgram, create_render_pipeline};

static COMPILER: LazyLock<Arc<Compiler>> = LazyLock::new(|| {
    Compiler::with_worker_setup(background::workers(), "native pipeline", background::lower_current)
});
static ARCHIVE: OnceLock<Option<mpsc::SyncSender<Message>>> = OnceLock::new();
const ARCHIVE_QUEUE: usize = 256;
const ARCHIVE_RECIPES: usize = 8192;
const PROGRAM_PIPELINES: usize = 256;
/// Whether a program's pipelines of earlier sessions are built as it is made,
/// drawn or not. A map makes a program for every object the game knows, about
/// a thousand pipelines at half a megabyte each: a TV or a phone, whose system
/// ends a game at 2 GB, builds each as it is first drawn.
const WARMS: bool = !cfg!(any(target_os = "tvos", target_os = "ios"));

enum Message {
    Warm(Weak<Program>),
    Record(u64, PipelineKey),
}

/// Install the compile workers before the first draw. The disk archive is
/// optional and only its worker opens or updates it.
pub fn start(path: Option<PathBuf>) {
    LazyLock::force(&COMPILER);
    // The browser keeps no disk archive: it has no files to keep one in,
    // and the archive's worker is a service loop, which would hold the
    // page's one thread (docs/runtime/background/background-work.md).
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let path: Option<PathBuf> = {
        let _ = path;
        None
    };
    let Some(path) = path else { return };
    ARCHIVE.get_or_init(|| {
        let (send, receive) = mpsc::sync_channel(ARCHIVE_QUEUE);
        match background::spawn("native pipeline archive", move || run_archive(path, receive, ARCHIVE_RECIPES)) {
            Ok(_) => Some(send),
            Err(error) => {
                eprintln!("native pipeline archive: {error}");
                None
            }
        }
    });
}

/// The native archive's record format (`gfx::pipeline_store` versions every
/// line): bump it when a fingerprint or a stored descriptor changes meaning.
const ARCHIVE_VERSION: u32 = 1;

fn run_archive(path: PathBuf, receive: mpsc::Receiver<Message>, limit: usize) {
    let _scope = mem_watch::scope("render.pipeline");
    let (mut store, loaded) = PipelineStore::open::<u64>(&path, ARCHIVE_VERSION);
    let mut recipes: HashMap<u64, HashSet<PipelineKey>> = HashMap::new();
    let mut recorded = loaded.pipelines.len();
    for item in loaded.pipelines.into_iter().rev().take(limit) {
        if let Some(id) = item.program {
            recipes.entry(id).or_default().insert(item.key);
        }
    }
    for message in receive {
        match message {
            Message::Warm(weak) => {
                if let Some(program) = weak.upgrade()
                    && let Some(keys) = recipes.get(&program.id)
                {
                    for key in keys.iter().take(PROGRAM_PIPELINES) {
                        program.request(key, Priority::Background);
                    }
                }
            }
            Message::Record(id, key) => {
                if recorded < limit && recipes.entry(id).or_default().insert(key.clone()) {
                    recorded += 1;
                    store.record_program(id, &id, None);
                    store.record(Some(id), false, &key);
                }
            }
        }
    }
}

/// FNV-1a over the stage family, entry points and WGSL. A collision can
/// only schedule an extra compile: the live program owns all GPU handles.
fn fingerprint(source: &str, shader: &ShaderProgram, label: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for field in [label, &shader.vs_entry, &shader.fs_entry, source] {
        for byte in field.bytes().chain(std::iter::once(0)) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

static NATIVE_PIPELINES: mem_watch::Counter = mem_watch::Counter::new("native.pipeline_cache_entries");

struct Entry {
    _count: mem_watch::Gauge,
    pipeline: Arc<PendingPipeline>,
    priority: Priority,
}

struct Program {
    device: wgpu::Device,
    /// The program's module slot in the shader cache, which owns the
    /// module between asks: a wgpu module keeps the naga IR it was
    /// parsed from, so the cache takes the modules back once no pipeline
    /// work is left ([`settle_when_idle`]) rather than holding the IR
    /// for the process. A variant asked for after that makes the module
    /// again from the kept source, on this worker, before its pipeline.
    slot: crate::shader_cache::Slot,
    layout: wgpu::PipelineLayout,
    vs_entry: String,
    fs_entry: String,
    label: &'static str,
    id: u64,
    // The archive can seed this table while the guest requests a variant.
    // The lock never covers shader compilation or file I/O.
    entries: Mutex<HashMap<PipelineKey, Entry>>,
}

impl Program {
    fn request(self: &Arc<Self>, key: &PipelineKey, priority: Priority) -> Arc<PendingPipeline> {
        let mut entries = self.entries.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = entries.get_mut(key) {
            if entry.priority == Priority::Background && priority == Priority::Draw {
                entry.priority = Priority::Draw;
                if !entry.pipeline.is_ready() && entry.pipeline.built_on().is_none() {
                    COMPILER.submit(&entry.pipeline, priority);
                }
            }
            return Arc::clone(&entry.pipeline);
        }
        if entries.len() == PROGRAM_PIPELINES {
            entries.clear();
        }
        // Queued jobs may outlive the map. They only retain this small key
        // until claimed; their device, layouts and module slots belong to
        // the map, the modules themselves to the shader cache.
        let _scope = mem_watch::scope("render.pipeline");
        let weak = Arc::downgrade(self);
        let recipe = key.clone();
        let pipeline = Pending::new(move || {
            let _scope = mem_watch::scope("render.pipeline");
            let program = weak.upgrade()?;
            let _timer = timeline::setup::Stage::Pipelines.worker();
            let result = crate::shader_cache::ask(&program.slot, &program.device).and_then(|module| {
                let shader = ShaderProgram {
                    module,
                    layout: program.layout.clone(),
                    vs_entry: program.vs_entry.clone(),
                    fs_entry: program.fs_entry.clone(),
                };
                gfx::program::validated_resource(&program.device, || {
                    create_render_pipeline(&program.device, &recipe, &shader, program.label)
                })
            });
            if result.is_some() && let Some(Some(send)) = ARCHIVE.get() {
                let _ = send.try_send(Message::Record(program.id, recipe));
            }
            let device = program.device.clone();
            drop(program);
            settle_when_idle(&device);
            result
        });
        COMPILER.submit(&pipeline, priority);
        entries.insert(key.clone(), Entry { _count: NATIVE_PIPELINES.track(1), pipeline: Arc::clone(&pipeline), priority });
        pipeline
    }
}

/// Settles `device`'s shader modules when nothing will ask for one right
/// away: no pipeline is queued and no load is reading models (a prewarm).
/// Called as each pipeline job ends and when a load's prewarm drops, so
/// the naga IR the modules keep is freed between bursts of pipeline
/// creation instead of living as long as the process.
pub(crate) fn settle_when_idle(device: &wgpu::Device) {
    if COMPILER.queued() == 0 && !crate::shader_cache::loading() {
        crate::shader_cache::settle(device);
    }
}

/// One live shader, layout and table of validated pipelines.
#[derive(Clone)]
pub struct Pipelines(Arc<Program>);

impl Pipelines {
    /// The table for `shader` on `device`. The shader's module is parked
    /// in the shader cache ([`crate::shader_cache::park`]): the program
    /// keeps the layout and entry points, and each pipeline build asks
    /// the cache for the module, so the naga IR the module keeps is
    /// freed between pipeline bursts instead of living as long as the
    /// program.
    pub fn new(device: &wgpu::Device, source: &str, shader: ShaderProgram, label: &'static str) -> Self {
        let id = fingerprint(source, &shader, label);
        let slot = crate::shader_cache::park(device, label, source, shader.module);
        let program = Arc::new(Program {
            device: device.clone(),
            slot,
            layout: shader.layout,
            vs_entry: shader.vs_entry,
            fs_entry: shader.fs_entry,
            label,
            id,
            entries: Mutex::default(),
        });
        if WARMS && let Some(Some(send)) = ARCHIVE.get() {
            let _ = send.try_send(Message::Warm(Arc::downgrade(&program)));
        }
        Self(program)
    }

    /// Queue the exact live variant ahead of speculative prewarms. Admission
    /// reads `previous_frame`; recording only consumes admitted variants.
    pub fn request(&self, device: &wgpu::Device, key: &PipelineKey) -> Arc<PendingPipeline> {
        debug_assert_eq!(device, &self.0.device);
        // The live shader already selects the table. Diagnostic IDs assigned
        // by encounter order can differ when the same map is loaded again.
        let mut recipe = key.clone();
        recipe.shader = gfx::pipeline::ShaderId(0);
        self.0.request(&recipe, Priority::Draw)
    }
}

/// Queue live native shader translation and module creation on the same
/// low-QoS workers as pipeline creation.
pub fn background<T: Send + Sync + 'static>(build: impl FnOnce() -> T + Send + 'static) -> Arc<Pending<T>> {
    let pending = Pending::new(move || {
        let _timer = timeline::setup::Stage::Pipelines.worker();
        let _scope = mem_watch::scope("render.pipeline");
        build()
    });
    COMPILER.submit(&pending, Priority::Draw);
    pending
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::pipeline::ShaderId;
    use gfx::vertex::OwnedVertexBufferLayout;

    const SOURCE: &str = "
        @vertex fn vs_main(@location(0) p: vec4f) -> @builtin(position) vec4f { return p; }
        @fragment fn fs_main() -> @location(0) vec4f { return vec4f(1.0); }";

    fn program(device: &wgpu::Device) -> Pipelines {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None, source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None, bind_group_layouts: &[], immediate_size: 0,
        });
        Pipelines::new(device, SOURCE, ShaderProgram {
            module, layout, vs_entry: "vs_main".into(), fs_entry: "fs_main".into(),
        }, "archive test")
    }

    #[test]
    fn archive_recipe_limit_survives_reopening() {
        let key = PipelineKey {
            shader: ShaderId(0),
            vertex_buffers: Vec::new(),
            primitive: Default::default(),
            depth_stencil: None,
            color_target: wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL,
            },
            samples: 1,
            multiview: false,
        };
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("h2-native-archive-limit-{}-{stamp}", std::process::id()));
        for ids in [1..5, 5..10] {
            let (send, recv) = mpsc::channel();
            for id in ids {
                send.send(Message::Record(id, key.clone())).unwrap();
            }
            drop(send);
            run_archive(path.clone(), recv, 2);
            let (store, _) = PipelineStore::open::<u64>(&path, ARCHIVE_VERSION);
            assert_eq!(store.len(), (2, 2));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_reloaded_shader_warms_the_exact_instanced_descriptor_from_disk() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let key = PipelineKey {
            shader: ShaderId(73),
            vertex_buffers: vec![OwnedVertexBufferLayout {
                stride: 16, step_mode: wgpu::VertexStepMode::Instance,
                attributes: wgpu::vertex_attr_array![0 => Float32x4].to_vec(),
            }],
            primitive: Default::default(), depth_stencil: None,
            color_target: wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL,
            },
            samples: 1,
            multiview: false,
        };
        let original = program(&ctx.device);
        assert!(original.request(&ctx.device, &key).get().is_some());
        let mut recipe = key.clone();
        recipe.shader = ShaderId(0);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("h2-native-archive-{}-{stamp}", std::process::id()));
        let (send, recv) = mpsc::channel();
        send.send(Message::Record(original.0.id, recipe.clone())).unwrap();
        drop(send);
        run_archive(path.clone(), recv, ARCHIVE_RECIPES);
        drop(original);
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(!file.contains("vs_main"));
        assert!(file.contains("instance"));

        let reloaded = program(&ctx.device);
        let (send, recv) = mpsc::channel();
        send.send(Message::Warm(Arc::downgrade(&reloaded.0))).unwrap();
        drop(send);
        run_archive(path.clone(), recv, ARCHIVE_RECIPES);
        let warm = reloaded.0.entries.lock().unwrap()[&recipe].pipeline.clone();
        let mut current = key;
        current.shader = ShaderId(95);
        assert!(Arc::ptr_eq(&warm, &reloaded.request(&ctx.device, &current)));
        assert!(warm.get().is_some());
        std::fs::remove_file(path).unwrap();
    }

    /// A program's module belongs to the shader cache, not the program:
    /// once every pipeline of the source so far is created and the cache
    /// settles, it holds only the source, and a variant asked for after
    /// that (lazy creation, unchanged) still builds, its module parsed
    /// once more on the build's worker.
    #[test]
    fn a_settled_program_builds_a_later_variant_from_the_source_again() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let device = &ctx.device;
        let source = format!("{SOURCE} // settle test");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None, source: wgpu::ShaderSource::Wgsl(source.as_str().into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None, bind_group_layouts: &[], immediate_size: 0,
        });
        let pipelines = Pipelines::new(device, &source, ShaderProgram {
            module, layout, vs_entry: "vs_main".into(), fs_entry: "fs_main".into(),
        }, "settle test");
        assert!(crate::shader_cache::held(device, &source), "the program's module is the cache's");
        assert_eq!(crate::shader_cache::parses(device, &source), 0, "the made module parsed once, outside the cache");
        let key = PipelineKey {
            shader: ShaderId(0),
            vertex_buffers: vec![OwnedVertexBufferLayout {
                stride: 16, step_mode: wgpu::VertexStepMode::Vertex,
                attributes: vec![wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 0 }],
            }],
            primitive: Default::default(),
            depth_stencil: None,
            color_target: wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL,
            },
            samples: 1,
            multiview: false,
        };
        let r0 = crate::shader_cache::counters().find(|(name, _)| *name == "native_shader_module_released").unwrap().1;
        assert!(pipelines.request(device, &key).get().is_some(), "the first variant builds");
        // The job's own settle-when-idle may have taken the module already;
        // a direct settle takes it if not, and either way one module on
        // this device was released.
        let took = crate::shader_cache::settle(device);
        assert!(took <= 1);
        assert!(!crate::shader_cache::held(device, &source), "only the source is kept");
        assert!(
            crate::shader_cache::counters().any(|(name, value)| name == "native_shader_module_released" && value > r0),
            "the built program's module was released"
        );
        let mut later = key;
        later.samples = 4;
        assert!(pipelines.request(device, &later).get().is_some(), "a variant after the settle still builds");
        assert_eq!(crate::shader_cache::parses(device, &source), 1, "its module was parsed once more");
    }
}
