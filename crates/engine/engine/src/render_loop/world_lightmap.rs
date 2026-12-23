//! The BSP walk and palette reset read the same live lightmap groups.
//! See `tags::structure::LightmapGroup` for the file representation and
//! `native_render::load` for the per-placement UV and lighting streams.

/// The palette shortcut is shared by every stage.
pub const LAST_PALETTE: u32 = 0x0046_7000;
pub const PALETTE_COUNT: u32 = 0x0050_93ac;
pub const STAGE_PALETTES: u32 = 0x0048_4dc0;
pub const PALETTE_HEADERS: u32 = 0x0048_4dd0;
pub const PALETTE_CAPACITY: u32 = 32;

guest_layout::layout! {
    /// Live `ltmp` header. The BSP draws from the first group.
    pub struct Lightmap: 0x104 {
        GROUP_COUNT group_count @ 0x80: i32,
        GROUPS groups @ 0x84: u32,
    }
}

guest_layout::layout! {
    /// Group stride and palette block from `0x15b70`, lighting fields from `0x2d000`.
    pub struct LightmapGroup: 0x68 {
        STRUCTURE_CHECKSUM structure_checksum @ 0x04: u32,
        PALETTE_COUNT palette_count @ 0x08: i32,
        PALETTES palettes @ 0x0c: u32,
        BITMAP bitmap @ 0x1c: guest_layout::Datum,
        BUCKETS buckets @ 0x44: u32,
        INSTANCE_BUCKET_REFS instance_bucket_refs @ 0x54: u32,
    }
}

guest_layout::layout! {
    /// One palette in the scene table populated by `0x15b70`.
    pub struct PaletteHeader: 0xc {
        COMMON common @ 0x0: u32,
        DATA data @ 0x4: u32,
        DEVICE device @ 0x8: u32,
    }
}
