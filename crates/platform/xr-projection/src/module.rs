//! Standalone cdylib entry built by scripts/build-xr-projection.

#[cfg(not(test))]
#[allow(dead_code)]
#[path = "lib.rs"]
mod policy;
#[cfg(test)]
use crate as policy;

use policy::{Api, EyeFovs, Header};

unsafe extern "C" fn project(input: *const EyeFovs, degrees: f32, output: *mut EyeFovs) -> u32 {
    if input.is_null()
        || output.is_null()
        || !degrees.is_finite()
        || !(0.0..=policy::MAX_OVERSCAN_DEGREES).contains(&degrees)
    {
        return 1;
    }
    // SAFETY: The ABI caller supplies one readable pair and one writable pair.
    let result = policy::project(unsafe { input.read() }, degrees);
    if !policy::valid(result) {
        return 1;
    }
    unsafe { output.write(result) };
    policy::PROJECT_OK
}

static API: Api = Api {
    header: Header {
        version: policy::ABI_VERSION,
        size: std::mem::size_of::<Api>() as u32,
    },
    project,
};

#[unsafe(no_mangle)]
extern "C" fn h2_xr_projection_v1() -> *const Header {
    &API.header
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_module_abi_applies_the_same_asymmetric_stereo_policy_as_the_host() {
        let header = h2_xr_projection_v1();
        let api = unsafe { &*header.cast::<Api>() };
        assert_eq!(api.header.version, policy::ABI_VERSION);
        assert_eq!(api.header.size as usize, std::mem::size_of::<Api>());
        let input = [[-0.8, 0.65, 0.76, -0.83], [-0.65, 0.8, 0.76, -0.83]];
        let mut output = [[f32::NAN; 4]; 2];
        let margin = policy::OVERSCAN_DEGREES;
        assert_eq!(
            unsafe { (api.project)(&input, margin, &mut output) },
            policy::PROJECT_OK
        );
        assert_eq!(output, policy::project(input, margin));

        for invalid_margin in [f32::NAN, -1.0, policy::MAX_OVERSCAN_DEGREES + 1.0] {
            assert_ne!(
                unsafe { (api.project)(&input, invalid_margin, &mut output) },
                policy::PROJECT_OK
            );
            assert_eq!(output, policy::project(input, margin));
        }
    }
}
