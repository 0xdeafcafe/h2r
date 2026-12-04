# FrameScene slice 4: whole-call replacement for the opaque block

World layer draws use `FrameScene` inputs and native render stages. `scene-extract` records the visible layer items; `native-render` loads supported material programs; and `one_frame` schedules the native work alongside the guest calls that still own layer setup and unsupported draws. The path has no independent `frame-scene.layers` switch or editor `NativeLayers` preview.

The current code is in `crates/rewrites/frame-scene`, `crates/rewrites/native-render/src/layers_load.rs`, `crates/rewrites/render-bridge/src/one_frame/`, and `crates/extensions/game-render/src/native_layers_glue.rs`. Layer admission follows the scene data and the device state at each call site.

## Layers 1, 5, 7, 8 and 20

The scene carries typed layer items and their material inputs. Native stages draw the items whose material programs, resources and device state are supported; guest draws continue for unsupported items.

## Layer 3

Layer 3 is the base world and object path. Its details are in [native-world.md](../rewrites/native-render/world/native-world.md) and [native-objects.md](../rewrites/native-render/objects/native-objects.md).

## The light passes and the shadow layers

Light and shadow geometry is gathered into typed scene groups and drawn by the native light and shadow stages. See [native-lights.md](../rewrites/native-render/lighting/native-lights.md) and [native-shadows.md](../rewrites/native-render/lighting/native-shadows.md).

## The entry census

The renderer follows the producer and consumer paths described in [framescene.md](../rewrites/frame-scene/frame-scene.md). There is no separate layer-plan counter family.

## Replacing an entry

`one_frame` owns the call sites that the native renderer handles. Guest calls remain for work the native stages do not take.

## A BSP part the layer does not draw

`native_layers_glue/frame.rs` logs one gap per part it leaves out, by cause:

| Log text | Cause |
|---|---|
| `owner number past 16 bits` | the cluster or placement number does not fit the scene's 16-bit `LayerOwner`. The world's index buffer is 32-bit (`wgpu::IndexFormat::Uint32`), so vertex indices are not the limit |
| `not in the shader set: <why>` | the part planned (`layers_load`) but `upload_layers` dropped it: `FogSet::refusal` names the first check that failed (material did not upload, named by which of its stage image, frame stage, frame choice, fog words or fog pass failed; no rigid slot for the placement, lightmap page or stage textures did not bind, no indices), kept in `LayerData::dropped` |
