//! Live overscan policy. The game owns all state and samples one policy per
//! stereo pair. Reload is available with a trusted local development directory.

use std::sync::Mutex;
#[cfg(target_os = "macos")]
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use ::xr_projection::{self as math, EyeFovs, MAX_OVERSCAN_DEGREES, OVERSCAN_DEGREES};
use agent_proto_vr::VrProjectionReply;

#[derive(Clone, Default)]
enum Policy {
    #[default]
    Stock,
    #[cfg(target_os = "macos")]
    Module(Arc<Module>),
}

impl Policy {
    fn generation(&self) -> u32 {
        match self {
            Self::Stock => 0,
            #[cfg(target_os = "macos")]
            Self::Module(module) => module.generation,
        }
    }

    fn project(&self, input: EyeFovs, degrees: f32) -> Option<EyeFovs> {
        let result = match self {
            Self::Stock => math::project(input, degrees),
            #[cfg(target_os = "macos")]
            Self::Module(module) => module.project(input, degrees)?,
        };
        math::valid(result).then_some(result)
    }
}

#[cfg(target_os = "macos")]
struct Module {
    generation: u32,
    project: unsafe extern "C" fn(*const EyeFovs, f32, *mut EyeFovs) -> u32,
    _library: libloading::Library,
}

#[cfg(target_os = "macos")]
impl Module {
    fn open(dir: &Path, generation: u32) -> Result<Self, String> {
        use math::{ABI_VERSION, Api, Header};
        let path = dir.join(format!("xr-projection-{generation}.dylib"));
        let file =
            std::fs::symlink_metadata(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        if !file.is_file() {
            return Err(format!("{} is not a regular library file", path.display()));
        }
        let signature = std::process::Command::new("/usr/bin/codesign")
            .arg("--verify")
            .arg(&path)
            .output()
            .map_err(|err| format!("checking the projection signature: {err}"))?;
        if !signature.status.success() {
            let detail = String::from_utf8_lossy(&signature.stderr);
            return Err(format!("{}: {}", path.display(), detail.trim()));
        }
        // SAFETY: The directory holds trusted modules built for this ABI.
        let library = unsafe { libloading::Library::new(&path) }
            .map_err(|err| format!("{}: {err}", path.display()))?;
        let project = unsafe {
            let entry: libloading::Symbol<'_, unsafe extern "C" fn() -> *const Header> = library
                .get(b"h2_xr_projection_v1\0")
                .map_err(|err| format!("projection ABI entry: {err}"))?;
            let header = entry();
            let Some(header_value) = header.as_ref() else {
                return Err("projection ABI entry returned a null pointer".into());
            };
            if header_value.version != ABI_VERSION
                || header_value.size as usize != std::mem::size_of::<Api>()
            {
                return Err("projection ABI version or size does not match the host".into());
            }
            // Read the nullable representation before treating it as a callable
            // Rust function pointer. Both forms have the same C ABI layout.
            type Project = unsafe extern "C" fn(*const EyeFovs, f32, *mut EyeFovs) -> u32;
            let slot = header
                .cast::<u8>()
                .add(std::mem::offset_of!(Api, project))
                .cast::<Option<Project>>();
            slot.read()
                .ok_or("projection ABI entry has no project function")?
        };
        Ok(Self {
            generation,
            project,
            _library: library,
        })
    }

    fn project(&self, input: EyeFovs, degrees: f32) -> Option<EyeFovs> {
        let mut result = [[f32::NAN; 4]; 2];
        // SAFETY: These disjoint local arrays satisfy the ABI. The Module
        // containing the libloading handle is borrowed throughout the call.
        let status = unsafe { (self.project)(&input, degrees, &mut result) };
        (status == math::PROJECT_OK).then_some(result)
    }
}

#[cfg(target_os = "macos")]
fn module_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let path = PathBuf::from(std::env::var_os("H2_XR_PROJECTION_DIR")?);
        path.is_absolute().then_some(path)
    })
    .as_deref()
}

struct Projection {
    active: Policy,
    previous: Policy,
    /// `vr.projection.set`'s margin; `None` follows the VR tuning's
    /// `stream.overscan_deg`.
    degrees: Option<f32>,
    error: Option<String>,
    request: u64,
}

static PROJECTION: Mutex<Projection> = Mutex::new(Projection {
    active: Policy::Stock,
    previous: Policy::Stock,
    degrees: None,
    error: None,
    request: 0,
});

/// The margin in force: the session's override, else the tuning's.
fn degrees_of(current: &Projection) -> f32 {
    current.degrees.unwrap_or_else(|| ::vr_tuning::get().stream.overscan_deg)
}

fn state() -> std::sync::MutexGuard<'static, Projection> {
    PROJECTION.lock().unwrap_or_else(|error| error.into_inner())
}

pub struct Projected {
    pub generation: u32,
    pub degrees: f32,
    pub eyes: EyeFovs,
    rejection: Option<Rejection>,
}

struct Rejection {
    generation: u32,
    degrees: f32,
    request: u64,
}

impl Projected {
    /// Only a pose that wins acceptance can retire a working selection.
    pub fn accept(&self) {
        let Some(rejected) = &self.rejection else {
            return;
        };
        let mut current = state();
        if current.request != rejected.request
            || current.active.generation() != rejected.generation
            || degrees_of(&current) != rejected.degrees
        {
            return;
        }
        current.error = Some(format!(
            "generation {} returned an invalid stereo projection",
            rejected.generation,
        ));
        let previous = std::mem::take(&mut current.previous);
        current.active = if self.generation == previous.generation() {
            previous
        } else {
            Policy::Stock
        };
    }
}

pub fn project(input: EyeFovs) -> Projected {
    let (active, previous, degrees, request) = {
        let current = state();
        (
            current.active.clone(),
            current.previous.clone(),
            degrees_of(&current),
            current.request,
        )
    };
    let active_generation = active.generation();
    if let Some(eyes) = active.project(input, degrees) {
        return Projected {
            generation: active_generation,
            degrees,
            eyes,
            rejection: None,
        };
    }

    // Recompute both eyes from one known-good policy. The stock margin
    // guarantees a useful interval even for unusual near-pole eye angles.
    let rejection = (active_generation != 0).then_some(Rejection {
        generation: active_generation,
        degrees,
        request,
    });
    let (generation, degrees, eyes) = fallback_projection(&previous, input, degrees);
    Projected {
        generation,
        degrees,
        eyes,
        rejection,
    }
}

fn fallback_projection(previous: &Policy, input: EyeFovs, degrees: f32) -> (u32, f32, EyeFovs) {
    previous
        .project(input, degrees)
        .map(|eyes| (previous.generation(), degrees, eyes))
        .unwrap_or_else(|| (0, OVERSCAN_DEGREES, math::project(input, OVERSCAN_DEGREES)))
}

pub fn status() -> VrProjectionReply {
    let current = state();
    let applied = native_render::immersive::sample_projection();
    VrProjectionReply {
        overscan_degrees: degrees_of(&current),
        active_generation: current.active.generation(),
        previous_generation: current.previous.generation(),
        applied_generation: applied.map(|(generation, _)| generation),
        applied_overscan_degrees: applied.map(|(_, degrees)| degrees),
        last_error: current.error.clone(),
        #[cfg(target_os = "macos")]
        reload_enabled: module_dir().is_some(),
        #[cfg(not(target_os = "macos"))]
        reload_enabled: false,
    }
}

pub fn set(degrees: f32) -> Result<(), String> {
    if !degrees.is_finite() || !(0.0..=MAX_OVERSCAN_DEGREES).contains(&degrees) {
        return Err(format!(
            "overscan_degrees must be from 0 to {MAX_OVERSCAN_DEGREES}"
        ));
    }
    state().degrees = Some(degrees);
    Ok(())
}

/// Back to the VR tuning's margin.
pub fn reset() {
    state().degrees = None;
}

#[cfg(target_os = "macos")]
pub fn reload(generation: u32) -> Result<(), String> {
    let dir =
        module_dir().ok_or("H2_XR_PROJECTION_DIR must name a trusted absolute local directory")?;
    if generation == 0 {
        return Err("generation 0 is the built-in policy. Use vr.projection.revert".into());
    }
    let request = {
        let mut current = state();
        current.request += 1;
        if current.active.generation() == generation {
            return Ok(());
        }
        current.request
    };
    let candidate = (|| {
        let candidate = Policy::Module(Arc::new(Module::open(dir, generation)?));
        let degrees = degrees_of(&state());
        candidate
            .project(
                [[-0.8, 0.65, 0.76, -0.83], [-0.65, 0.8, 0.76, -0.83]],
                degrees,
            )
            .ok_or("module rejected the stereo preflight")?;
        Ok::<_, String>(candidate)
    })();
    let mut current = state();
    if current.request != request {
        return Err("a newer projection request superseded this reload".into());
    }
    match candidate {
        Ok(candidate) => {
            current.previous = std::mem::replace(&mut current.active, candidate);
            current.error = None;
            Ok(())
        }
        Err(error) => {
            current.error = Some(error.clone());
            Err(error)
        }
    }
}

pub fn revert(generation: u32) -> Result<(), String> {
    let mut current = state();
    if generation != 0 && current.previous.generation() != generation {
        return Err("only the previous and built-in generations can be restored".into());
    }
    let policy = if generation == 0 {
        Policy::Stock
    } else {
        current.previous.clone()
    };
    current.request += 1;
    current.active = policy;
    current.previous = Policy::Stock;
    current.error = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invalid_eye_recomputes_the_whole_sample() {
        // Valid input beyond the supported projection range on one eye.
        // A zero-margin policy cannot produce a valid pair for it.
        let input = [[-0.8, 0.7, 0.7, -0.8], [1.50, 1.55, 0.7, -0.8]];
        assert!(Policy::Stock.project(input, 0.0).is_none());
        let (generation, applied, eyes) = fallback_projection(&Policy::Stock, input, 0.0);
        assert_eq!(applied, OVERSCAN_DEGREES);
        assert_eq!(generation, 0);
        assert_eq!(eyes, math::project(input, OVERSCAN_DEGREES));
        assert_ne!(eyes[0], input[0]);
    }

    #[test]
    fn the_margin_follows_the_vr_tuning_until_a_session_overrides_it() {
        assert_eq!(status().overscan_degrees, 20.0);
        assert_eq!(OVERSCAN_DEGREES, ::vr_tuning::Stream::default().overscan_deg);
        let mut tuning = ::vr_tuning::get();
        tuning.stream.overscan_deg = 14.0;
        ::vr_tuning::set(tuning);
        assert_eq!(status().overscan_degrees, 14.0);
        set(8.0).unwrap();
        assert_eq!(status().overscan_degrees, 8.0);
        reset();
        assert_eq!(status().overscan_degrees, 14.0);
        ::vr_tuning::reset();
    }
}
