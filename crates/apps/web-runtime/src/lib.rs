//! The runtime the lifted game needs in the browser (docs/apps/web-runtime/web-runtime.md).
//!
//! The page's game worker loads this crate built for
//! `wasm32-unknown-unknown`, beside the module the WebAssembly lifter
//! backend makes from the visitor's own XBE. Both share this module's one
//! linear memory: guest RAM is a heap block in it (the runtime's
//! `Backing::Heap`). The lifted code makes a guest access in place where
//! the runtime's page table allows it (the fast-memory view each frame
//! carries, [`lifted::with_view`]) and through the checked helpers its
//! imports name everywhere else (`wasmgen-abi`, the contract both sides
//! build against; [`lifted`]), so the faults the native build takes as
//! signals are explicit statuses here. The kernel
//! runs every guest thread cooperatively on this one host thread, on its
//! logical clock; [`machine::WebMachine::step`] runs it until a frame is
//! done and returns to the page.
//!
//! Without the `machine` feature the crate is the page contract alone,
//! std-only: [`options`], [`clock`], [`disc`], [`store`] and [`frame`].
//! With it (the default), [`machine`], [`lifted`] and [`storage`] put the
//! runtime, kernel and VFS behind that contract, and on wasm32 the
//! `h2rt_*` exports are the page's entry points. Feature `services` adds
//! the HLE services ([`services`]: XAPI, DirectSound, the D3D entries and
//! the frame step) and the content packages the disc is served through
//! ([`content`]), what Studio's page asks of the converted levels ([`shelf`]), and `draw` the canvas behind them: on wasm32 a `draw`
//! build is a wasm-bindgen module whose `h2rt_gpu` takes the worker's
//! `OffscreenCanvas` (`page_gpu`). [`net`] is the network every Live
//! client runs over in the browser: the worker's synchronous requests and
//! WebSockets, installed with the services. [`agent`] is what the agent
//! API answers in the browser, for a page on the dev server.

pub mod agent;
pub mod clock;
pub mod disc;
pub mod frame;
mod host;
pub mod net;
pub mod options;
pub mod store;

#[cfg(all(feature = "machine", target_arch = "wasm32", target_os = "unknown"))]
mod exports;
#[cfg(feature = "services")]
pub mod content;
#[cfg(feature = "machine")]
pub mod extra;
#[cfg(feature = "halo1")]
pub mod data_root;
#[cfg(feature = "halo1")]
pub mod halo1;
#[cfg(feature = "services")]
pub mod halo3;
#[cfg(feature = "halo1")]
pub mod halo2_tags;
#[cfg(feature = "halo1")]
pub mod imports;
#[cfg(feature = "services")]
pub mod levels;
#[cfg(feature = "services")]
pub mod shelf;
#[cfg(feature = "halo1")]
pub mod sources;
#[cfg(feature = "services")]
pub mod forge;
#[cfg(feature = "services")]
pub mod forge_copy;
#[cfg(feature = "services")]
pub mod placed;
#[cfg(feature = "services")]
mod forge_input;
#[cfg(feature = "services")]
pub mod firefight;
#[cfg(feature = "machine")]
pub mod lifted;
#[cfg(feature = "machine")]
pub mod map_pack;
#[cfg(feature = "machine")]
pub mod machine;
#[cfg(feature = "services")]
pub mod play;
#[cfg(feature = "services")]
pub mod page_accounts;
#[cfg(feature = "services")]
pub mod page_settings;
#[cfg(feature = "machine")]
pub mod services;
#[cfg(feature = "machine")]
pub mod storage;
#[cfg(all(feature = "draw", target_arch = "wasm32", target_os = "unknown"))]
mod page_gpu;
