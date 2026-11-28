//! Layout of the view gather's region output (the PVS and sphere modes of
//! `0x00132d60`'s caller): the counts, the region rows, the order vector
//! and the window table, which [`super::portal_regions`] writes.

pub(super) const REGION_COUNT: u32 = 0xa6c;
pub(super) const REGIONS: u32 = 0xa6e;
pub(super) const REGION_STRIDE: u32 = 0x1a;
pub(super) const ORDER: u32 = 0x1770;
pub(super) const WINDOW_COUNT: u32 = 0x1970;
pub(super) const WINDOWS: u32 = 0x1974;
