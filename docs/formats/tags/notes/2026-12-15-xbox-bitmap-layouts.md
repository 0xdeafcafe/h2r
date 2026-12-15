# Swizzled or linear: bitmap image layouts on the Xbox, and an imported sky

Date: 2026-12-15. Commit: `24f6134696`.
Files, read only: the two Xbox maps of `disc/h2x/`, the Xbox multiplayer
level whose sky shader the first imported level borrows (cut from
`disc/halo2.iso`), and that imported level, built from its Vista map by
`h2-tools cache import` at that commit. The page these results support is
[vista-mcc-bitmaps.md](../vista-mcc-bitmaps.md#layout-on-the-xbox).

Method: a stand-alone Go probe (not kept) walks each map's tag index,
and for every `bitm` image element (`0x74` bytes) reads width `+4`,
height `+6`, flags `+0xe` (bit 3 swizzled, bit 4 linear), mip count
`+0x14` and cache policy `+0x17`. A second probe dumps the sky's render
model sections (header, parts, vertex descriptors) on both sides.

## Uncompressed images by layout (the retail level)

| Images | Power of two | Layout |
|---|---|---|
| cache policy other than HUD (15) and UI (16) | yes | swizzled, every one (342) |
| cache policy HUD or UI | yes, one level | 232 swizzled, 23 linear |
| cache policy HUD or UI | yes, with levels | swizzled, every one (66) |
| any policy | no | linear, every one (561) |

The two `disc/h2x/` maps have the same HUD and UI counts and no linear
power-of-two image outside those policies.

## The imported level

| | Retail level | Imported level |
|---|---|---|
| Sky model sections | classification 1, compression `0x3`, streams `0x02`/6, `0x19`/4, `0x1b`/12 | the same |
| Sky dome shader | the store's | the same tag, the same resolved material |
| Its stage 2 bitmap (same name) | DXT1, 512x512 | the Vista map's own: X8R8G8B8, 2048x2048, one level, **linear**, cache policy sky |
| Linear power-of-two images outside HUD and UI | 0 | 1, that bitmap |

The game's object pass refuses a linear stage image
(`native_render::stage_images`, `decode` with `refuse_linear`), so the sky
dome's layer-15 pass does not compile and its part has no draw.
