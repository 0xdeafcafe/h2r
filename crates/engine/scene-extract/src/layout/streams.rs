//! Shared layout of the resident geometry and vertex streams.

/// A geometry block info's resident byte: set, the cache gives it at once
/// (`0x0012de70`'s first test).
pub const RESIDENT: u32 = 0x1e;

/// A vertex buffer descriptor's fields, as the draw binds a stream
/// (`0x0004e458`..`0x0004e47a`: `0x0001c620`, then `SetVertexShaderInput`
/// through `0x0001c710`): byte `+0` its stream type, byte `+1` the stride
/// ([`STREAM_STRIDE`]), `+8` the byte offset, `+0x10` the D3D vertex
/// buffer ([`STREAM_BUFFER`]). The set's own geometry is read from its tag
/// (`native_render::decorators_load::load_set_geometry`), not from here.
pub const STREAM_STRIDE: u32 = 1;
pub const STREAM_BUFFER: u32 = 0x10;
/// A D3D resource's `Data` (`+4`): a physical address, read through the
/// contiguous mapping `0x80000000 | (data & 0x0fffffff)`.
pub const RESOURCE_DATA: u32 = 4;
