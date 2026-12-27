# Larger pictures in the game

Status: Partly built. The opaque world, light passes and menu and HUD overlays read the pack. Other material passes need the renderer hook below.
Code: `crates/extensions/game-render/src/upscale.rs` (`picture`, `cube`, `stages`, `overlay`), `crates/platform/texture-pack/src/lib.rs` (`Pack::lookup_checked`).
Tests: `game_render::upscale::tests`, `texture_pack::tests`.
Switch: none.

```text
mounted map + edits -> decode -> stage palette -> source check -> signed bias -> GPU
                                                      ^
                            local pack, one image at a time
```

[Studio](upscale.md) builds display textures. The game reads them on the
next map load. Guest dimensions, tag memory, resource offsets, mip choices
in the simulation, sprite bounds and UVs stay as authored. The display
resolution and its [render targets](../../../engine/native-render/post/high-resolution.md#which-surfaces-scale)
are independent.

## Where a replacement fits

| Route | What it changes |
|---|---|
| [Package](../../../tools/workspace/asset-store-packages.md) | `workspace/src/bitmap.rs::replace` writes a new record and raw resources into a map build. `bitmap_images.rs` appends images and keeps the original slot. Both enter the guest map. |
| [Only here](../click-to-edit.md) | `App::make_own` copies the chain of tags a use needs. Those copies take tag memory and enter the [Xbox export](../xbox-export.md). |
| [Live edit](../realtime-edits.md#the-native-refresh) | A raw overlay replaces guest bytes. `native_render::gpu::check_rewrite` rejects a different size, level count or block format. |
| Local picture pack | `game_render::upscale` supplies only host pixels. No package item, tag, raw overlay or Xbox export refers to it. |

The file stem, full bitmap path and image number select an entry. The game
uses the cache header's name for the stem. A shared raw pointer belongs to
the level whose bitmap names it. A shared cache with its own tags has its
own entries. A stripped or renamed tag has no match. The check hashes the
decoded top level in face order, including alpha. A different palette, a
painted image or a changed disc keeps its own picture when the hash differs.
The hash covers neither the lower mips nor metadata-only edits.

| Site in `crates/extensions/game-render/src/` | Choice |
|---|---|
| `native_world_glue.rs::material_programs` | `stages` replaces 2D and cube images after the opaque material walk, also on a shader refresh. A live image edit with a size mismatch requests a BSP swap through `refresh_world`. |
| `native_world_glue.rs::light_image` | A material image takes its stage palette first. The separate lightmap readers, shadow surfaces and generated lighting stay unchanged. |
| `hud_overlay.rs::pick` | A registered `hires` card wins. Otherwise only the top level is needed. The overlay's glyph pages still come from the [font rasteriser](../../../engine/native-render/post/high-resolution.md#text). |
| `upscale.rs::current` | Cache the index and selection per data root and map generation. A missing, disabled or unreadable pack leaves the map alone. The browser has no local pack reader at run time. |

A substitute must have the same face count, be 2x or 4x on both axes and
fit the installed device. `gpu::Image::with_blocks` keeps BC3 only for a
base size in whole blocks. `gpu::texture` needs BC support to use them.
A signed-channel edit (`program::bias_signed`) drops the blocks. The CPU
holds RGBA8 and eligible blocks until upload, and `release_decoded` frees
the world's copies. Cubes carry all six faces at each level.

## Patch for the remaining draws

**Design.** The object, first-person, decorator, cutout and transparent
loaders share `native_render::stage_images`. A pass that loads its own
image outside the opaque walk still sees the original. The two callbacks
below are defined in `game_render::upscale`. The renderer only knows
function pointers. It has no dependency on Studio, the pack format or Burn.

1. In `crates/engine/native-render/src/stage_images.rs`, add this registry
   beside `StageImages`. Use the source tag's image index before
   `palette_variant` encodes a stage in the key.

```rust
pub struct DisplayPictures {
    pub flat: fn(&str, &str, u32, &Image) -> Option<Image>,
    pub cube: fn(&str, &str, u32, &crate::light_gpu::LayeredImage)
        -> Option<crate::light_gpu::LayeredImage>,
}
pub static DISPLAY_PICTURES: std::sync::OnceLock<DisplayPictures> =
    std::sync::OnceLock::new();

pub(crate) fn display_image<R: std::io::Read + std::io::Seek>(
    map: &Map<R>, id: TagId, index: usize, base: Image,
) -> Image {
    let pick = || {
        let path = map.tag(id).ok()?.name.as_deref()?;
        (DISPLAY_PICTURES.get()?.flat)(&map.header().name, path, index.try_into().ok()?, &base)
    };
    pick().unwrap_or(base)
}
```

2. End `decode_stage` with the following expression. This runs inside
   `SharedDecodes` and applies equally to `decode_stages` on a live edit.
   The original linear-layout check and palette tracking still apply.

```rust
Ok((display_image(map, id, index, with_blocks(image, blocks)), palettized, layout))
```

3. In the `layered_dimension_in` decode closure, keep its validation.
   Replace the final call to `layered` with the following. The check stays
   inside the decode cache and never turns a volume into a cube.

```rust
let base = crate::light_gpu::layered(decoded.levels, dim)
    .ok_or_else(|| "incomplete layered bitmap".to_owned())?;
if dim == crate::light_gpu::TextureDim::Cube
    && let Some(provider) = DISPLAY_PICTURES.get()
    && let Some(path) = map.tag(bitmap).ok().and_then(|t| t.name.as_deref())
    && let Some(big) = (provider.cube)(&map.header().name, path, index, &base)
{
    return Ok(big);
}
Ok(base)
```

4. In `crates/engine/native-render/src/load.rs::decode_image`, append
   `.map(|base| crate::stage_images::display_image(map, id, index, base))`
   to the final `Image::from_levels(...)` for the effects that read a
   2D image directly. Leave `decode_lightmap`, `level_world::materials::mean`,
   the GPU's render targets and the guest texture cache alone.
5. In `crates/apps/boot/src/lib.rs`, in the GPU window arm immediately
   before `render_glue::install_game`, register once. `game` re-exports
   `game_render` with the GPU feature. Hosts with no renderer register
   nothing.

```rust
#[cfg(not(target_arch = "wasm32"))]
{
    use native_render::stage_images::{DISPLAY_PICTURES, DisplayPictures};
    let _ = DISPLAY_PICTURES.set(DisplayPictures {
        flat: game::upscale::picture,
        cube: game::upscale::cube,
    });
}
```

6. With the callbacks installed, remove the `upscale::stages` call at
   the end of `material_programs` and its helper to avoid a second lookup.
   Keep the independent `light_image` and overlay calls. A live edit
   can switch back to the original size. The object and first-person
   `rewrite_image` sites keep the old upload on refusal until a map
   reload. For immediate refresh, route `ImageRefusal::Size` through the
   existing model reloads (`native_objects_glue::refresh_models` and
   `native_first_person_glue::refresh_edits`), and the decorator through
   `native_map_work::reload_bsp_swap`.

## Space and memory

| Per face at each actual mip of size w by h | Bytes |
|---|---:|
| BC3 | `16 * ceil(w / 4) * ceil(h / 4)` |
| RGBA8 | `4 * w * h` |
| Overlay upload | RGBA8 for level zero only |

Start with the scaled width and height, halve each down to one and count
all faces, images and frames. A sprite sheet can stop early to keep its
rectangles apart. A complete square chain costs about a third more than its
top level. The pack compresses each chain with zstd. Disk use counts
unique blobs plus the index, marks, selection, model if chosen and any
older cached blobs. A colouring or channel treatment that prevents sharing
can add another blob.

**S, capacity example.** The [memory notes](../../app/notes/play-memory-cpu.md)
record 440 MiB of decoded CPU copies in a growing campaign run and 130 MiB
in Lockout. Use these as *assumed RGBA8 chain sizes* for a large level and
a smaller cache. They include neither an inventory of eligible textures
nor a count of physical GPU allocations. For a stress case with no sharing,
use 15 large and 15 small sets, 8,550 MiB in total, for the
[30 map files](../../../formats/map/map-builder.md) including
[15 campaign and 12 multiplayer levels](../../../live/live-server/art/live-art-pipeline.md).
Multiply that size by 4 or 16. Divide the BC3 share by four, ignoring the
tiny block tails. Figures are GiB before zstd or deduplication.

| Set | BC3 only | 75% BC3, 25% RGBA8 by texels | All RGBA8 |
|---|---:|---:|---:|
| Large level 2x | 0.43 | 0.75 | 1.72 |
| Large level 4x | 1.72 | 3.01 | 6.88 |
| All files 2x | 8.35 | 14.61 | 33.40 |
| All files 4x | 33.40 | 58.45 | 133.59 |

The same table gives the payload for one GPU copy in each format. The
all-files GPU rows are hypothetical. The renderer loads the active level,
and can hold overlapping uploads, old and new BSPs during a swap and
separate signed variants. Add render targets, geometry, driver overhead
and the rest of the game. A fast GPU without BC support still pays the
RGBA8 cost. These costs favour 2x colour and cutouts first.

## Check with a disc

Run each estimate in Studio, reading the completed status before the next.
The estimate walks the selected images on this disc. The build supplies
actual stored sizes.

```sh
h2 studio upscale.estimate '{"scale":2,"network":false,"kinds":["colour","cutout"]}'
h2 studio upscale.status '{}'
h2 studio upscale.estimate '{"scale":4,"network":false,"kinds":["colour","cutout"]}'
h2 studio upscale.status '{}'
```

Compare `report.maps` for the largest level against `report.all`.
`pixel_bytes` counts unique chains before storage compression,
`gpu_bytes` the proposed formats per image, `rgba_bytes` the expanded
case and `stored_bytes` unique file bytes when known. A duplicate in
two map budgets can occupy one disk file. The estimate reserves a full
chain even where the sheet stops early.

At fixed resolution and lighting, load the same level with the pack off,
then at each scale. Repeat the view for each load. Read
`metal.current_allocated_bytes` where available and compare the differences
after upload, alongside `native.decoded_image_bytes` for CPU staging.
Keep all frames local.

```sh
h2 agent game.load '{"scenario":"03a_oldmombasa","difficulty":"heroic"}'
h2 agent host.memory '{}'
h2 agent render.capture '{}'
```

## Not verified

Real-disc counts, storage ratios, device residency, pack load time and
pixel agreement on the running game need the checks above. Check a wall
at a grazing angle, a cutout against sky, a normal in moving light, a cube
edge, an animated sheet and menu art. Compare a repeated shot before and
after painting one bitmap. Check that the changed image uses the paint.
