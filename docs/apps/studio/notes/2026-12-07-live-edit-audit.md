# Live edit audit: what a paired game does with each Studio edit

Evidence for [realtime-edits.md](../realtime-edits.md) ("What is live
and what is not") and [live-mirror.md](../../live-mirror/live-mirror.md)
("How an edit applies"). The design pages state what the code does; this
note records the audit and what it moved.

## 2026-12-07: every edit Studio sends, read from the code

Base commit `e34068e384` (branch `lane/hot-edit`). Method: static reading
only, no game run. Each Studio path was followed from the write to the
agent method it calls, and each method to the host copies that read the
written bytes.

**Reproduce.**

```sh
rg -o 'method::[A-Z_]+|hot::[A-Z_]+' crates/apps/studio/src/play crates/apps/studio/src/app/blockout_live.rs | sort -u
rg -n 'Effect::Reload' crates/apps/studio/src/play             # every place an edit is held for a reload
rg -n 'reload_for_play|MAP_RELOAD' crates/apps/studio/src/play  # who sends map.reload
rg -n 'native_edits::drain' crates/extensions/game-render/src   # the native copies that follow an edit
rg -n 'fn tag_written' -A 40 crates/extensions/game-core/src/hot_glue.rs
```

### The table

"Before" is the base commit; "after" is this branch. "In memory" means
the edit is written to guest memory or a host copy at a tick or frame
boundary and the map stays loaded. A **BSP world rebuild**
(`native_map_work::reload_bsp`) builds the native renderer's copy of the
loaded BSP again on a worker from the overlaid file: the map, the
simulation and every object stay, as at a BSP switch.

| Edit in Studio | Studio path | Game method | What the game does | Before | After |
|---|---|---|---|---|---|
| Field of a weapon, vehicle, biped, projectile, equipment, damage effect | `tag_sync::diff_live`, `Write` | `edit.batch` `writes` | `hot_tags::Editor` writes guest memory; the `TagWrite` notice drops the sim's typed copy (`sim_bridge::tag_store::written`); aim assist adopts `weap`/`matg` aim fields | in memory: next frame, use or spawn per `applies`; `next_spawn` rows respawn by definition | same |
| Field of an effect, particle system, light, sound | as above | `edit.batch` | read in place by the lifted code and the native-from-packet stages | in memory | same |
| Field of a shader, template, pass, vertex shader | as above | `edit.batch` | `Edit::Shader`: world material programs refreshed in place (constants or programs), object models with the shader loaded again, first person dropped; fog, water, layers, lights, decorators that draw it rebuild the BSP world | in memory | same |
| Field of a render model (`mode`) | as above | `edit.batch` | `Edit::Tag` ignored by every native copy: stale until the map loads | stale natively | `Edit::Model`: objects, first person, light models and decorators load that model again (`native_edits::normalized`) |
| Field of a bitmap header (`bitm`) | as above | `edit.batch` | guest memory; the native textures keep their decode | stale natively | same (a size, level or format change cannot be rewritten in place) |
| Painted pixels, same size and format | `raw_sync` | `edit.batch` `raw` | overlay + resident write; `Edit::Image` rewrites every native texture made from it | in memory | same |
| Field of `sky ` | `tag_sync` | `edit.batch` | guest memory; the native sky sections are built at the objects load | stale natively | same |
| Environment look, sun, clouds, render passes | `play/look.rs`, `play/sun.rs`, `play/engine.rs`, `render_passes.rs` | `render.param`, `render.sun`, `render.clouds`, `render.pass.*` | host render overrides, no tag | in memory | same |
| Field of the loaded `sbsp` or its `ltmp` | `tag_sync::region_write` | none: held | Studio refused it ("geometry or collision is built at map load"); `tune.*` planned rung 5 | map reload | `edit.batch` `writes` by guest address; the notice rebuilds the BSP world (`native_world_glue::refresh_plan`), skipped when a section of it is in the same drain |
| Field of an inactive BSP | `tag_sync::region_write` | `edit.batch` `raw` `{bsp: {index}}` | overlay; read at the switch | in memory at the switch | same |
| Field of `coll` or `phmo` | `tag_sync::effect` | none: held | Studio refused it; `tune.*` rung 5 | map reload | `edit.batch`; read in place by collision queries, copied into physics at creation: `next_spawn` |
| Block add, or removal or copy of the last element | `tag_sync::block_moves` | `edit.batch` `moves` | block copied into the edit arena, root repointed | in memory | same |
| Block insert or removal in the middle, a new string, a tag reference to a tag the map lacks, a new tag | `tag_sync::diff_live` (Shape rows) | `map.reload {file}` (own game), Pending (attached) | the play copy loads | map reload | same |
| Placement field | `play/sync.rs` | `edit.batch` on `scnr` | next creation; **Respawn now** | in memory | same |
| Placement add or remove | `play/objects/drive/placements.rs` | `world.placement.edit` | object made or deleted at the tick | in memory; reload for shapes creation refuses | same |
| Object move, delete, respawn | `play/objects/drive/wire.rs` | `world.object.set`, `.delete`, `.respawn` | at the tick | in memory | same |
| Vertices moved in a cluster, instance definition or `mode` section | `raw_sync` | `edit.batch` `raw` + bounds `writes` | `Edit::Section` replaced in place | in memory | same |
| Section topology grown | `raw_sync` | `edit.raw.append`, `edit.batch` `evict` | the guest pages the new block in; BSP world rebuild | in memory, BSP world rebuild | same |
| Level or `coll` collision | `collision_sync` | `edit.collision.stage`, `.commit` | blocks committed, one structure activation | in memory | same |
| Sound samples, same encoding and length | `raw_sync` | `edit.batch` `raw` + `evict` | overlay; the sound cache entry is dropped | in memory | same |
| Lightmap bake | `play/light_reload.rs` | `lighting.reload` | the new bundle is read; BSP world rebuild | BSP world rebuild | same |
| Forge place, move, delete | `play/forge.rs` | `forge.propose` | in the Forge session | in memory | same |
| Block-out brush | `app/blockout_live.rs` | `world.instance.*`, collision commit | live instances; the structure is built again only on Bake | in memory; Bake is `map.reload` | same |
| Rules script, shader override, our UI YAML, HUD kit | `Route::HostReload` | `rules.reload`, `render.reload`, `ui.reload`, `hud.kit.reload` | host source reloaded | in memory | same |
| Reload map, Play here, a Shape change in the own game | `Play::reload_for_play` | `map.reload {file}` | the play copy loads | map reload | same |

Delivery cadence: field batches went at most every 200 ms
(`play::PUSH_EVERY`). After this branch a document change goes on its
frame when no batch, raw plan or collision step waits for an answer
(`Play::edit_in_flight`), so a drag sends one coalesced batch a frame.

### What still reloads, and why

| Edit | Why it cannot be patched |
|---|---|
| A new tag, a reference to a tag the map lacks, a new string ID | the tag index, datum salts, string table and every reference would need building in guest memory (the survey's **NEW**, XL) |
| A block layout change that shifts elements | the definitions do not say which blocks index which, so other blocks' indices would point at the wrong elements |
| A bitmap resized or reformatted, an image or sequence added | the guest texture cache and every native texture keyed on the old shape |
| A sound of another length or encoding | the sound cache's chunk records and the permutation table |
| A placement shape creation refuses | the creation code has no path for it (realtime-edits.md, "Placements") |
| Block-out Bake | it is the structure build itself |

### Not verified

No game was run. The loaded BSP's region taking `{at}` writes rests on
`hot_tags::Editor::holder` finding the `sbsp` entry in the guest's tag
index at the region's virtual address, as the bounds writes of
`raw_sync` already rely on. The edit-to-frame time of a BSP world rebuild
is not measured.
