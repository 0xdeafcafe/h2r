//! A native pass's shader swapped in the running game
//! (docs/platform/hot-render/hot-iteration.md, "Native shader requests"): a
//! file of the pass's name in the render overrides folder takes the place of
//! the one the build carries, from the next frame the pass draws.
//!
//! The file is the pass's own `.wgsl`, as the repository has it. What the
//! pass puts ahead of it (the noise the clouds and the mist share) is put
//! ahead of the file too. A file is taken only when it parses, asks for no
//! more than the pass binds and the GPU takes its pipelines; else the pass
//! keeps the shader it has and `render.overrides` says why.

use hot_render::Hub;

/// The passes' files, declared before the folder is first read so that a file
/// left in it is taken by the pass's first frame.
pub const FILES: [&str; 4] = [crate::clouds::RENDER_FILE, crate::clouds::MAKE_FILE, crate::mist::FILE, crate::falling::FILE];

/// Declares [`FILES`] on `hub`. A second call changes nothing.
pub fn declare(hub: &Hub) {
    for file in FILES {
        hub.declare_native_shader(file);
    }
}

/// What a pass has seen of one file.
#[derive(Debug)]
pub struct Watched {
    file: &'static str,
    /// The hub's generation last looked at: a frame with nothing new takes no
    /// lock.
    generation: u64,
    /// The last request answered.
    request: u64,
}

impl Watched {
    pub const fn new(file: &'static str) -> Self {
        Self { file, generation: 0, request: 0 }
    }

    /// Once a frame: what `make` makes of a new request's module, `None` when
    /// there is none or it is refused. `module` is the pass's whole module
    /// from its file's text, the build's own with none.
    pub fn take<T>(
        &mut self,
        hub: &Hub,
        module: impl Fn(Option<&str>) -> String,
        make: impl FnOnce(&str) -> Option<T>,
    ) -> Option<T> {
        let generation = hub.generation();
        if generation == self.generation {
            return None;
        }
        self.generation = generation;
        let (request, text) = hub.native_candidate(self.file, self.request)?;
        self.request = request;
        let source = module(text.as_deref());
        let checked = if text.is_some() { hot_render::iface::check(&module(None), &source) } else { Ok(()) };
        let made = checked.and_then(|()| make(&source).ok_or_else(|| "the GPU refused its pipelines (the log says why)".to_owned()));
        let (made, answer) = match made {
            Ok(made) => (Some(made), Ok(())),
            Err(why) => (None, Err(why)),
        };
        // A newer request than this one is answered at the next frame.
        hub.report_native(self.file, request, answer).then_some(made).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "fn half(x: f32) -> f32 { return x * 0.5; }\n";
    const STOCK: &str = "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { return vec4f(half(p.x)); }";

    fn module(text: Option<&str>) -> String {
        format!("{HEAD}{}", text.unwrap_or(STOCK))
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("native-reload-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_saved_file_is_taken_once_and_a_bad_one_leaves_the_pass_as_it_was() {
        const FILE: &str = "pass.wgsl";
        let dir = folder("taken");
        let hub = Hub::new();
        hub.set_dir(Some(dir.clone()));
        hub.declare_native_shader(FILE);
        let mut watched = Watched::new(FILE);
        let made = |s: &str| Some(s.to_owned());
        assert_eq!(watched.take(&hub, module, made), None, "nothing asked for");

        let edited = STOCK.replace("half(p.x)", "half(p.y)");
        std::fs::write(dir.join(FILE), &edited).unwrap();
        hub.reload();
        assert_eq!(watched.take(&hub, module, made), Some(format!("{HEAD}{edited}")), "with what goes ahead of it");
        assert_eq!(watched.take(&hub, module, made), None, "once");

        // It does not parse, it binds what the pass does not, the GPU says no.
        for (text, gpu) in [
            ("fn broken(".to_owned(), true),
            (format!("@group(0) @binding(9) var t: texture_2d<f32>;\n{}", STOCK.replace("half(p.x)", "textureLoad(t, vec2i(0), 0).x")), true),
            (STOCK.replace("half(p.x)", "half(p.z)"), false),
        ] {
            std::fs::write(dir.join(FILE), &text).unwrap();
            hub.reload();
            assert_eq!(watched.take(&hub, module, |s| gpu.then(|| s.to_owned())), None, "{text}");
            let status = &hub.status().native_shaders[0];
            assert!(matches!(status.applied, hot_render::Applied::Rejected { .. }), "{status:?}");
        }

        std::fs::remove_file(dir.join(FILE)).unwrap();
        hub.reload();
        assert_eq!(watched.take(&hub, module, made), Some(module(None)), "the build's own again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
