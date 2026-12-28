# Larger pictures from your disc

Status: Built in desktop Studio. Some game passes need the [renderer patch](#patch-for-the-remaining-draws). Disc and device checks are open.
Code: `crates/apps/studio/src/upscale.rs`, `crates/apps/studio/src/upscale_work.rs`, `crates/apps/studio/src/ui/screens/picture/upscale.rs`, `crates/apps/studio/src/ui/kit/compare/sizes.rs`, `crates/apps/studio/src/api/upscale.rs`, `crates/tools/texture-upscale`, `crates/tools/texture-upscale-run`, `crates/tools/texture-upscale-wire`, `crates/platform/texture-pack`, `crates/extensions/game-render/src/upscale.rs`.
Tests: `studio::upscale::tests`, `studio::upscale::work::tests`, `studio::ui::screens::picture::tests`, `texture_upscale::disc::tests`, `texture_upscale::filter::tests`, `texture_upscale::model::tests`, `texture_upscale_run::model::tests`, `crates/tools/texture-upscale-run/tests/process.rs`, `texture_upscale_wire::tests`, `texture_upscale::work::tests`, `texture_pack::tests`, `studio::api::upscale::tests`, `studio::app::bitmap_preview::upscale::tests`.
Switch: none.

```text
Settings > Pictures                     Picture > Upscale
[ ] Use larger pictures                 [Flat | Model] [One size | Compare] [Fit] [Loupe]
[2× | 4×] [Sharpen | Model]             +-----------+-----------+-----------+  Queue
Colour, Cut-outs, Bumps, Masks          | Original  |    2×     |    4×     |  Progress, space
HUD, Font pictures, Menus               |           |           |           |  [Stop] [Pack settings]
[Check space and time]                  |           |           |           |  Filter the queue
[Build pack]                            +-----------+-----------+-----------+  Pictures on this disc
```

Open the disc in desktop Studio. Start with **2x**, **Sharpen**, **Colour**
and **Cut-outs**. The switch starts off. **Check space and time** counts
the selected pictures and estimates the extra disk space, time and largest
level on the card. [Space and memory](upscale-render.md#space-and-memory)
gives the assumptions and the cost of 4x. The check makes no download.
**Build pack** uses the checked disc and choices. **Stop** takes effect at an
image, mip or model tile boundary. Check again and build to carry on.
A new check during a build prices a separate proposal. A matching check
can queue one pack behind the current build. Only one pack writes at a
time. Studio checks available space again when the next build starts on
systems that report it. Stop cancels the queued start and keeps completed
pictures. A failed build also leaves the next pack unstarted.
A build under way shows the disk space it was allowed. After 20 pictures and
10 seconds it also shows how long is left, at the pace of the pictures made
so far (`Job::time_left`).
The switch and exclusions take effect on the next level load. The browser
explains that this needs the desktop app.

Settings compares the original and the selected Sharpen scale on a colour
texture from the level. The sample uses a 2D diffuse texture with visible
contrast. Select the texture name to search for another one. Settings
shows a message if the level has no suitable texture. **Compare sizes**
opens the selected texture in Picture. The sample is drawn by
`crates/apps/studio/src/ui/screens/settings/pictures.rs`.

In [Picture](picture.md), choose a frame or cube side and open **Upscale**.
Drag either divider or tab to it and use Left and Right. Move the
pointer or use the arrow keys on the picture to inspect one spot in
all three sizes under the loupe. Plus and minus zoom, zero fits.
**One size** shows one choice across the whole view. Flat uses the
selected channel, with RGB and Alpha in the toolbar and the individual
channels in its menu. The zoom field shows the current magnification.
Model uses the same subject, camera and lighting at each size. Choose the
subject in Preview. The Picture view menu returns to Paint, Wrap, Make or Form.

Studio reads the original level bitmap and checks each replacement
against the original pixel hash, even when the display switch is off.
A 4× pack supplies the 2× sample from its first smaller level when it
has one. Missing sizes show **Waiting**. The comparison uploads only
tiles visible in a strip or in the loupe. It leaves the paint layers alone.

The Queue shows the pack's completed and total pictures, the gigabytes
written of those it needs, and the time left. The time goes by the pace of
the pictures made in this run and shows once eight are made. Under it are the
first frames of the disc check, each with its status at the right of its row.
**Show all** lists every one. **Properties**, the tab beside Queue, has the
same rows Picture has for the one in front: its size, how it is kept and what
it takes.
Search by picture or level. Click a frame
from the open level or press Return to compare it. Open the corresponding
level first for pictures on another map. The context menu offers Open,
Leave out or Include again, and a fresh check for skipped or interrupted
work. **Leave out** applies to all frames of that path in every level.
**Left out** lists the picture paths excluded from this computer’s packs.
Open a row or choose **Include again** to restore it. Undo in Queue restores
the previous inclusion choice. Build again if the last build omits the picture. **Pack settings** opens Settings at Pictures.

## Local model

**Model** uses Xintao Wang's [Real-ESRGAN general x4v3 release](https://github.com/xinntao/Real-ESRGAN/releases/tag/v0.2.5.0).
The project uses the [BSD 3-Clause licence](https://github.com/xinntao/Real-ESRGAN/blob/master/LICENSE)
(copyright 2021, Xintao Wang). Redistribution retains the notice, conditions
and disclaimer and observes the non-endorsement clause. The release gives
no separate weight-specific terms. This repository carries no weights.

| Item | Value |
|---|---|
| Upstream | [realesr-general-x4v3.pth](https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesr-general-x4v3.pth) |
| Size | 4,885,111 bytes |
| SHA-256 | `8dc7edb9ac80ccdc30c3a5dca6616509367f05fbc184ad95b731f05bece96292` |
| Cache | `<data>/models/realesr-general-x4v3.pth` |

On the first missing picture that uses the model, Studio fetches the fixed
public URL over HTTPS. Only the model request leaves the computer. Studio
checks length and digest before saving and on each load. A bad copy stops
the job. Remove that copy to fetch again or choose Sharpen to work offline.

Studio starts `texture-upscale-run` beside Studio or the selected h2 when
a picture first needs inference. Run `h2 update` to install the helper, or
choose Sharpen. Estimates and cached results remain available without
the helper. Studio passes the checked weights and padded RGBA through
private pipes. It keeps the disc paths, source checks and pack writes in
Studio. The helper reports completed tiles and returns output RGBA or an
error. Stop sends a cancellation request, and the process exits if
Studio's input pipe closes.

The helper reads the 101 float tensor records directly. Burn runs the [compact network](https://github.com/xinntao/Real-ESRGAN/blob/master/realesrgan/archs/srvgg_arch.py)
with [the general model's parameters](https://github.com/xinntao/Real-ESRGAN/blob/master/inference_realesrgan.py)
on Metal on macOS and wgpu elsewhere. A 192 pixel tile has 34 pixels of
context per side for 34 convolutions. Pixel shuffle and the nearest input
give 4x. A 2 by 2 area average of the residual gives 2x. Sharpen uses a
cubic filter on the CPU and needs neither a GPU nor a connection.

## Pixel rules

`disc.rs` opens each map and pins local and shared resource ranges. It
reads one image at a time. Bitmap use, layout, cache policy and format
guide the choice. Names help separate ambiguous masks, UI and lookups.
Wrap is an inference for ordinary non-linear materials. One bitmap can
have several shader address modes.

| Kind | Treatment |
|---|---|
| Colour | RGB through the model or a sharp cubic in linear light. Alpha stays separate for shine or team colour. |
| Cut-outs and interface art | Filter premultiplied colour and alpha, extend edge colour into transparent pixels and preserve binary cut-out coverage in mips. Only fully opaque cut-out regions can use the model. HUD, font bitmaps and menu art are independent choices. Packed game fonts keep their own rasteriser. |
| Bumps | Expand P8 bump through the disc executable's palette. Decode RGB, RG, GB, fixed blue, A8L8 and signed pairs as directions. Normalise at each size and restore the stage channels before signed bias. |
| Masks | Filter channels independently in their stored space. |
| Tiles and cubes | Pad across the repeat or project into adjacent cube faces. Join cube edges at each mip. |
| Frames and sheets | Process each image and each sprite rectangle separately. End the chain before rectangles merge. |
| Leave alone | Lightmap references, shadow and lookup data, unsupported layouts, volumes, floating point and ordinary P8, missing top levels and unnamed tags. |

Output is limited to 8,192 per side and 67,108,864 pixels across
faces. Colour and interface chains use BC3. Sheets,
cubes, masks and directions retain RGBA8. Every chain also uses zstd.
Decode the stored top level and average back to the original size. Reject
a channel above 24 mean absolute byte values per face or region, or 56
in any 16 by 16 patch. Coverage uses premultiplied colour. Reports include
up to 20 reasons. A refusal keeps that image out of the new index.

## Local files

The pack lives under `<data>/disc-textures/`. Each file carries the
[Built from your disc mark](../structure-pack.md#built-from-your-disc).
The marked `package.toml` also sets `built_from_disc = true`. The same
refusals cover publishing, upload, export, lobbies, cloud saves and lab
transfer. The pack stays outside the package stack and Xbox export.

| File | Contents |
|---|---|
| `selection` | Switch and excluded paths |
| `index` | Map, tag and image number to original pixel hash and blob key |
| `pixels/<prefix>/<key>` | Checked dimensions, format, face and mip chains, digest and pixels |

The key covers decoded level zero on every face, dimensions, treatment,
wrap, rectangles, scale, filter revision and model digest when used.
Equal work across maps shares a blob. Incomplete builds keep the prior
index. Only a completed non-empty build replaces it atomically. Older
blobs stay available for reuse. The game's [display reader](upscale-render.md)
checks the current mounted pixels before taking a replacement.

## Studio API

Use the [desktop socket](../agent-api/agent-api.md). The window and calls
share one job. Invalid choices give `INVALID_PARAMS`. Missing inputs,
a busy worker or a request that needs a finished check give `REFUSED`.

| Method | Input and result |
|---|---|
| `upscale.estimate` | Optional `scale` (2 or 4), `network` (boolean) and `kinds` (non-empty array of `colour`, `cutout`, `normal`, `mask`, `hud`, `font`, `menu`). Omitted fields use the defaults above. Starts a scan. |
| `upscale.start` | Empty object. Requires `ready` and the checked disc. Starts a build or queues one behind the running build. |
| `upscale.stop` | Empty object. Requests cancellation. |
| `upscale.status` | Empty object. Returns the same job state as the other job and selection calls. |
| `upscale.enable` | Boolean `enabled`. Saves the switch locally. |
| `upscale.exclude` | Bitmap path `tag` with optional `bitm:` prefix and boolean `exclude`. Invalidates the estimate. |
| `upscale.compare` | `view` is `flat`, `model` or `off`. Optional `line` positions the first divider from 0.02 to 0.98, default one third. The view reserves room for the second divider. `ready: true` opens a completed frame of the open level from this job. `zoom` (1 to 32, relative to Fit) resets the comparison and loupe at that magnification. Returns `view`, `line` and the original, 2× and 4× sizes (800 by 600 for the model check), with null for a missing size or for the whole list when off. |

The active job keeps its own `active_settings`. A separate `proposal`
has its own phase, settings, progress, report and error. `queued` says
whether it starts on successful completion of the active build.
State includes `enabled`, `excluded`, `settings`, `ready`, `error` and `phase`
(`idle`, `checking`, `estimated`, `building`, `done`, `stopped` or `failed`).
`progress` reports the map, tag and counts visited, written, reused and
refused. `report` gives [per-map and overall costs](upscale-render.md#check-with-a-disc),
skips, refusals, examples, model bytes, additional bytes and seconds.
Budget the missing chains plus 1% and 4 KiB each, 512 bytes per entry
and the missing model. The two time estimates assume 100,000 to 2,000,000
input pixels per second for Sharpen and 20,000 to 500,000 for Model at
2x, with four times the allowance at 4x. They exclude reading the disc
and downloading weights. These are planning assumptions.

### Check on a disc

Open Studio with a local disc path in `H2_DISC`. In another terminal
run the estimate. Read status when it finishes. Start only at `ready`.

```sh
h2studio --disc "$H2_DISC" --pick 03a_oldmombasa
```

```sh
h2 studio upscale.estimate '{"scale":2,"network":false,"kinds":["colour","cutout"]}'
h2 studio upscale.status '{}'
h2 studio upscale.start '{}'
```

Try Stop part way through. Repeat the check and build, then inspect
`reused`, `refused`, `examples` and `stored_bytes` at `done`. Enable the pack.
Open a built picture in the level, choose an object in Preview and capture
both comparisons locally.

```sh
h2 studio upscale.status '{}'
h2 studio upscale.enable '{"enabled":true}'
h2 studio upscale.compare '{"view":"flat","ready":true,"zoom":1.5}'
h2 studio shell.capture '{}'
h2 studio upscale.compare '{"view":"model","line":0.5}'
h2 studio shell.capture '{}'
```

Repeat at 4x and with `network` true. Check the [game captures and GPU census](upscale-render.md#check-with-a-disc).
Keep the disc, outputs, reports and captures on this computer.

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
   the end of `material_programs`, its cfg attribute and its helper to avoid a second lookup.
   Keep the independent `light_image` and overlay calls. A live edit
   can switch back to the original size. The object and first-person
   `rewrite_image` sites keep the old upload on refusal until a map
   reload. For immediate refresh, route `ImageRefusal::Size` through the
   existing model reloads (`native_objects_glue::refresh_models` and
   `native_first_person_glue::refresh_edits`), and the decorator through
   `native_map_work::reload_bsp_swap`.
