# assets

Glue from decoded game tags to `gfx` texture decoding. It covers bitmap
(`bitm`) tags: it maps a decoded `tags::Image` to a `gfx::TextureDesc`,
fetches the raw pixel bytes from the map files the image points into, runs
the CPU decode to RGBA8, and writes PNGs. No game data is embedded.

## Where it sits

Domain `platform`; it depends on `gfx`, `map` and `tags`. `viewer`, the
editors, `h1-convert`, `h1-assets`, `studio`, `game`, `boot`, `cli` and `h2-web` (the browser's boot load) use
it.

## Layout

- `src/bitmap.rs`: `texture_desc`, `decode_image`, `decode_image_blocks`,
  `d3d_format`.
- `src/encode.rs`: `encode_lod`, `encode_tiles`: RGBA8 back to stored bytes, whole or by tile.
- `src/write.rs`: `plan_image`, `reshaped`: what saving an edited image writes to a map.
- `src/resource.rs`: `ResourceFiles`, `Region` (a path) and `ReaderSource`
  (a `Read + Seek` stream, as the web build reads), the raw-pointer fetch.
- `src/xpr.rs`: XPR resource headers.
- `src/png.rs`: PNG output.

## Tests

`cargo nextest run -p assets`.

## Docs

- [docs/platform/assets/bitmaps.md](../../../docs/platform/assets/bitmaps.md)
- [docs/platform/gfx/graphics.md](../../../docs/platform/gfx/graphics.md)
