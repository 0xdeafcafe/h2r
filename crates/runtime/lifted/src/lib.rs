//! The lifted original: the image's own code, lifted and run on the IR
//! interpreter (docs/runtime/lifted/shadow-exec.md). Differential tests use
//! [`image::Image`] to load the XBE, [`code::Original`] to lift functions
//! on demand, and [`cpu`] to convert between the runtime and interpreter
//! register files. [`map_load`] is retail's map loader, asked whether it
//! takes a file.

pub mod code;
pub mod cpu;
pub mod image;
pub mod map_load;
pub mod memory;

pub use code::{Assembled, Code, Original, StepError};
