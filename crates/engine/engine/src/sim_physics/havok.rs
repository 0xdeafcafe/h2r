//! Aligned Havok vector access and SIMD faults.
use super::*;
use super::spatial::fp_error;
use crate::light_constants::Error;

pub(super) fn vector(g: &Guest, p: u32) -> Result<u128> {
    let mut v = [0; 16];
    g.read_bytes(p, &mut v, 16)?;
    Ok(u128::from_le_bytes(v))
}
pub(super) fn put_vector(g: &mut Guest, p: u32, v: u128) -> Result<()> {
    g.write_bytes(p, &v.to_le_bytes(), 16)
}
pub(super) fn splat(v: u32) -> u128 {
    u128::from(v) * (u128::MAX / u128::from(u32::MAX))
}
pub(super) fn simd_fault(_: simd::Xm) -> GuestFault { fp_error(Error::Simd) }
