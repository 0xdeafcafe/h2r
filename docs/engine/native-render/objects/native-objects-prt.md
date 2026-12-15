# Native objects: the per-view PRT build

Status: Built. Part of stage 2 ([native-objects.md](native-objects.md)); `one_frame` builds each object's PRT entry as retail's setup does and draws layer 5's PRT parts from it.
Code: `crates/engine/engine/src/render/prt/` (`build`, port of `0x00023690`), `crates/engine/render-bridge/src/native_scene_lists/setup/sections.rs` (`prt_entry`), `crates/engine/scene-extract/src/layout/prt.rs` (`read_entry`, `read`), `crates/formats/tags/src/model.rs` (`PrtGeometry`), `crates/extensions/game-render/src/native_objects_glue/frame.rs` (`layer5`), `plan.rs` (`fill_prt`). Tests: `crates/engine/engine/tests/prt_differential.rs`, `crates/engine/scene-extract/src/layout/prt.rs`.
Switch: none.

A model with a PRT block (`mode +0x74`/`+0x78`) draws its layer-5 parts with an extra vertex stream and per-object vertex constants (`c[68]` on). The constants come from the object's PRT entry, which the object setup builds once per view after it fills the object's palette. The port is instruction for instruction: SSE and x87 through `light_constants::{Sse, X87}` under the setup's MXCSR `0x1f80` and control word `0x027f`, constants read from the image.

## How it works

```
setup (sections::prepare_model)          frame step (frame.rs)              render thread (plan.rs)
 palette::fill ──► prt_entry ──► build    DisplaySection::prt ──► layer5 ──► fill_prt ──► PRT variant
 (effect bit 6)    0x00023690             read_entry (entry +             LayerItem::prt   mounted
                   entry + pool           section's first vertex)          PrtStream        PrtGeometry
```

1. **Residency.** `sections::prepare` sets effect bit 6 when the PRT block is resident (`0x0004bdb4`). With mounted geometry the native renderer holds the stream (`tags::model::PrtGeometry`), so a model whose `+0x74` count is positive counts as resident; the guest cache is not asked.
2. **Build.** `prepare_model` calls `prt_entry` right after `palette::fill` (`0x0004b99b`..`0x0004b9f6`), for a record with effect bit 6 that is not first person. `build` returns AL 0 when the render pool has no room; the setup then drops the model from the view (`0x0004ba6f`), as a full palette does.
3. **Per view.** The walk's overlay starts with `[0x005093e8] = 0` and the pool cursor at 0, as `0x00022850` clears them at each view's begin.
4. **Read back.** `model_records` reads each record's entry from the overlay (`scene_extract::layout::prt::read_entry`): the constants `0x00024040` sets and the section's first vertex at the entry's level (`0x00024490`'s pair offset over 5).
5. **Draw.** `frame::layer5` makes the item's `PrtStream`: kind and stride from the mounted stream, `data` the byte offset (10 bytes a vertex for type `0x39`, else 20), the entry's constants. `plan::fill_prt` gathers the vertices from the mounted stream through the stream format table's declaration for the type (`LitObjects::fill_prt`).

| Guest | Port | Does |
|---|---|---|
| `0x00023690` | `prt::build` | the entry and its coefficients |
| `0x00023540` | `offsets` | per-region offsets and counts (matrices up to 2) |
| `0x000235a0` | `frame` | a palette matrix as a node frame |
| `0x00023600` | `node_position` + `NodeMaps` | a region's node position |
| `0x00022cf0`, `0x00022750`, `0x00022c30` | `probe::sample` | SH from the lightmap's probes |
| `0x00146020`, `0x00143360` | `sh::directional_light`, `sh::basis` | SH of a directional light |
| `0x00142bf0` | `rotate::rotation` | the frame's inverse rotation |
| `0x00143600`, `0x00143250` | `rotate::rotate` | SH rotated, order 3 |
| `0x00023ca0` | `project::project` | coefficients over the level's cluster basis |

## Interfaces

- `0x00023690` (stdcall, `ret 0x1c`): the PRT block, the chosen detail step, the object, its node block (`0x00487b1c` + palette datum), the regions, their section indices, the model datum (`prt::Call`).
- Entry table `0x004b89b0` (`0x68` each, count `[0x005093e8]`, at most 24): `+0` object, `+4` step, `+8` pool datum, `+0xc` 16 offsets, `+0x4c` 16 counts, `+0x5c` probe vector. Coefficients in the pool at `0x00487b1c` the palettes share (cursor `0x00487b18`, limit `0x27000`).
- Lit entry: the active lightmap `[0x004e0344]` has groups and its first group's structure is the active one; else a white light along `(0, 0, [0x0045dbcc])`.
- Node maps: mounted models answer from their section node maps (`sections::MountedMaps`); the guest's are read when no geometry is mounted.

## Rules and limits

- `build` refuses (`ObjectModelRefusal::Prt`, the object skipped as a named gap): an SH order other than 3 or 4, more than 16 regions, a region past its sections, a node map shorter than the node it names, and a lit entry whose first sample is not resident (the guest projects its stack's leftovers).
- An object without an entry, or past the view's 24 in walk order (`frame.rs` counts them across the walks), draws nothing in layer 5, as retail's stream setup finds no stream. A slot without coefficients or a level without the section's pair is `Layer5Stream`, a named gap.
- A model with a PRT block and no mounted stream, or one whose raw block does not read, is `Layer5Stream` with the cause logged.
- Each object's walk has its own overlay, so the pool's room is per object, not shared across the view.
- The fixed coefficients flag `[0x005093f4]` and its words at `0x004b8940` are read from the guest as they stand.

## Evidence

- Code: `0x0004b9a4`..`0x0004b9f6` pushes the call's arguments; AL lands in BL, and BL 0 jumps past the model's count increment to `0x0004bac7`.
- Code: the PRT raw block's section struct opens with a vertex-buffer descriptor (type, stride, `+8` offset), the header the guest binds at `[prt +0x30]`; `PrtGeometry` reads it as `decorators_load::load_set_geometry` reads a decorator set's.
- Test: `prt_differential` runs the lifted `0x00023690` and all its callees on the IR interpreter from seeded states (entry table, PRT blocks of order 3 and 4, 0 to 3 matrices a region, a lit and unlit lightmap with 0 to 5 probes or the fixed flag, several FPU words) and compares AL and memory byte for byte with `build`.

## Not verified

- The PRT descriptor layout on disc and the gathered stream's look: on 05b_deltatowers the Regret gondola near the start should draw its colour and take fog, with no `object_layer5_stream` gap for it.

## Related

[native-objects-programs.md](native-objects-programs.md) ("Layer 5's PRT constants"), [native-objects.md](native-objects.md#an-item-whose-streams-lack-the-programs-registers), [lighting.md](../../../formats/tags/lighting.md) (probes).
