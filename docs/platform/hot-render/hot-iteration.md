# Hot iteration: live tag edits and a hot host renderer

Status: Partly built. The watched directory supports translated WGSL programs and the native cloud shaders. The agent API also provides shader parameters, pass toggles, program dumps and journalled tag edits. See [What is left](#what-is-left).
Code: `crates/extensions/agent/src/hot.rs`, `crates/extensions/agent-proto/src/hot.rs`, `crates/platform/hot-render/src/lib.rs`. Tests: `crates/extensions/agent/src/hot/tests.rs`, `crates/platform/hot-render/src/tests.rs`.
Switch: none.

Nothing here was established by running the game.

| What you edit | Loop | Mechanism |
|---|---|---|
| how a translated program shades | save a WGSL file, seen next frame | `render.*` overrides, parameters, toggles |
| the values a tag feeds the renderer | `edit.set`, seen next frame | `edit.*` writes guest memory under a journal |

## Why

A rendering change otherwise needs a game image rebuild (host renderer) or a `.map` re-patch and restart (tag), minutes per look. The aim is an edit-to-see loop of about a frame for the two things iterated most: how a translated program shades, and the values tags feed it.

## Choices

**Translated shader overrides.** The renderer already has the
seam: every draw that is not the built-in shader runs a translated
program registered under a shader id, and re-registering an id drops the
cached pipelines (`gfx::Renderer::register_shader`). An override is a
WGSL file that replaces one program's module. Compared with
reloading host render code as a dylib:

- it is the fastest loop there is: save the file, the next frame draws
  with it (a quarter-second poll, then one pipeline rebuild);
- it needs no stable ABI across wgpu types, statics and thread locals,
  which a Rust dylib reload does not give (reloading code that owns GPU
  objects is the riskiest change on the list);
- it can be checked before it runs. naga parses it, and its interface is
  compared with the program it replaces (`hot_render::iface::check`):
  same entry points, no resource binding the layout lacks, no vertex input
  the buffers lack, no output the targets lack, varyings that link. wgpu
  ends the run on a validation error; a failed check is a rejected
  override and the last good module keeps running.

### Native shader requests

A native pass registers a WGSL filename with `Hub::declare_native_shader`,
through `native_render::native_reload` (`FILES`, `Watched`):

| File in the folder | Replaces | Seen |
|---|---|---|
| `clouds.wgsl` | the cloud passes: march, resolve, shafts, composite | next frame, the history dropped |
| `clouds_make.wgsl` | the passes that make the shape, detail and weather noise | next frame, the noise made again |
| `mist.wgsl` | the mist's passes: sun, light, gather, composite | next frame, the history dropped |

```sh
cp crates/engine/native-render/src/clouds.wgsl ~/Library/Caches/h2recomp/render-overrides/
# edit the copy; each save draws. Whether it was taken, and why not:
h2 agent render.overrides
rm ~/Library/Caches/h2recomp/render-overrides/clouds.wgsl   # the build's own again
```

The file is the repository's own, whole. `clouds_noise.wgsl` is put ahead of
it, as in the build. It may bind no more than the pass does, at the same types
and sizes (`hot_render::iface::check`), and the GPU must take its pipelines.
A constant with a twin in `clouds.rs` changes in the shader alone, so what the
host works out from the layer (`fine_step`, `density_of`) stays the build's.
A file left in the folder is taken at every start until it is removed.

The pass reads the latest request with `Hub::native_candidate` and reports
validation at a frame boundary with `Hub::report_native`. A newer request
supersedes an older candidate. A rejection keeps the active generation.
Removing the file or turning `overrides` off requests the stock shader.

Native passes also read live parameters and toggles where they expose
them. Rust code changes to a pass require a host rebuild.

**Keyed by the pipeline cache's program id.** `d3d::pipeline_store::
program_id` (an FNV hash of the program key: vertex microcode or the
synthesized program, the combiner program with its constants cleared,
the options) already names programs across runs. Override files are
`<id, 16 hex digits>[_note].wgsl`. `render.programs` lists the ids;
`render.dump` writes a program's translated WGSL to start from.

**Parameters by text.** `{{name=default}}` in an override is replaced by
the parameter's value as a float literal before checking. Setting a
parameter recompiles only the overrides that use it. This keeps the
uniform layout the translator's (adding a binding would change the
contract with `gfx::program`) at the cost of a pipeline rebuild per
change, which is a frame.

**Tags edited where the game holds them.** The loaded map's metadata sits
in guest memory at the virtual addresses its pointers use. The tag index
is found from the engine's globals (`TAG_INDEX` `0x00547f00`, the 16-byte
entry table at `TAG_ENTRIES` `0x004e3b44`; docs/hooking/guest-layout/tag_get_checked.md).
Fields are named by the editor crates' definitions (`tags::defs`, the
same ones the Sapien-style `.map` patching uses), so a path like
`postprocess[0].colors[1].color` resolves through blocks by their stored
count and address. Groups without a definition take raw fields
(`+0x10:f32[3]`), and raw blocks, `+<offset>/<stride>[<index>]`: element
`index` of the (count, address) pair at that offset, `stride` bytes per
element, checked against the stored count, followed by raw fields only.
`scnr` has no definition, so the editor reaches a placement this way, with
`scenario_edit::layout`'s offsets: `+0x50/0x54[3].+0x8:f32[3]` names a
block at `+0x50` with `0x54`-byte elements (numbers invented here).

**Invalidation by the write barrier.** Tag writes go through
`Guest::write_bytes`, which is the runtime's write barrier: boot's D3D
glue drains it into the device's write tracker before every D3D call
(docs/graphics/d3d.md, "Integration"). So a write to bytes the device
copied (texture or vertex data) re-uploads them at the next draw that
uses them, with no extra invalidation path. Program changes invalidate
by re-registering (pipelines); nothing else on the host caches tag data.

## What shows when

| Edit | Shows | Why |
|---|---|---|
| a shader's postprocess colours (`postprocess[0].colors[n].color`) and vectors (`vectors[n].vector`) | next frame | read at each draw into pixel and vertex constants (E `0x0001717b`, `0x00017039`; docs/formats/tags/shader-instances.md) |
| a shader's bitmap (`postprocess[0].bitmaps[n].bitmap`, a `bitm` datum) | next frame | read at each draw (E `0x00016f60`); the texture is the other bitmap's, already resident or loaded by the game's own cache |
| a shader bitmap slot's image and LOD offset (`postprocess[0].bitmaps[n].image`, `.lod_offset`) | next frame | read at each draw with the datum (E `0x00016f60`, `0x0001b15c`); `shad.txt` marks them `applies=frame` |
| bytes the D3D device made a host copy of | next draw that samples them | the write barrier (above) |
| an override file, a parameter, the `overrides` toggle | next frame | the provider's once-a-frame look at the hub |
| a `pass.*` toggle | next stage drawn | its setter switches a bit the frame graph reads at each stage (`native_render::passes`) |
| the shader `parameters` block | never by itself | the draw path does not read it (shad.txt): edit the postprocess |
| a bitmap's own header or LOD pointers | when the game reloads it | its texture cache already holds the pixels |
| a projectile's gravity scales, final speed, collision radius, range and what starts its timer | next tick, shots in flight included | the flight step reads them each tick (E `0x000f8eb0`, `0x000fc030`); `proj.txt` marks them `applies=frame` |
| a projectile's initial speed, turn rate, arming time, fuse and damage ranges | next shot | read when the projectile is made (E `0x000f8200` to `0x000f8487`); `applies=creation` |
| a projectile's effects, damage and material responses | next hit or detonation | read there (E `0x000faa60`, `0x000fc330`); `applies=use` |
| a damage effect's amounts, cones, stun, shake and player responses | next time it is dealt | read as the damage is dealt (E `0x000d74e0`, `0x000d9b60`, `0x000ca0b0`); `jpt_.txt` marks them `applies=use` |
| placements, object definitions | when the object is made again | read once at creation |

The journal is per map: an edit records the scenario datum it was made
under, and a change made on another map is listed as `stale` and never
written back. A revert leaves alone bytes the game changed since.

## Use

`h2 serve` (or any run with `H2_AGENT`) adds the methods and watches
`$H2_RENDER_OVERRIDES`, else `~/Library/Caches/h2recomp/render-overrides`.

```sh
# Programs, and one written out to start from
h2 agent render programs
h2 agent render dump <id>
# -> <override dir>/translated/<id>.wgsl
cp ~/Library/Caches/h2recomp/render-overrides/translated/<id>.wgsl \
   ~/Library/Caches/h2recomp/render-overrides/<id>_test.wgsl
# edit it; it loads on save. Then:
h2 agent render overrides            # applied, or why not
h2 agent render param tint 0.25      # a {{tint=...}} in the file
h2 agent render toggle overrides off # compare with the translation
h2 agent render toggle pass.shadows off # skip a native pass (agent-api-edit.md, "Pass toggles")

# Tags
h2 agent edit tags shad metal
h2 agent edit get 0xe1230045 postprocess[0]
h2 agent edit set 0xe1230045 postprocess[0].colors[0].color 0xffff00ff
h2 agent edit changes
h2 agent edit revert
```

Names (`edit get "shaders\...\metal" ...`) need the loaded map's file,
which `h2 serve` finds through the VFS; datums always work. A name
several tags share (a weapon's `weap`, `hlmt`, `mode`, `coll` and `jmad`)
needs its group: `group`, `shad:shaders\...\metal` or
`shaders\...\metal.shad`.

## Methods

Host methods (`agent_proto::hot::method`, `crates/extensions/agent/src/hot.rs`):

| Method | Access | Params → result |
|---|---|---|
| `edit.tags` | read | `{group?, name?, limit?}` → `{scenario, names, total, tags: [{tag, group, name, address, size, defined}]}` |
| `edit.get` | read | `{tag, group?, path?}` → the field (`value`, `type`, `addr`, `meaning`) or the element's `fields` |
| `edit.set` | act | `{tag, group?, path, value}` → the change `{id, old, new, ...}` |
| `edit.changes` | read | → `{changes: [{id, path, old, new, now, live, stale}]}` |
| `edit.revert` | act | `{id?}` → `{reverted, dropped}` |
| `render.overrides` | read | → `{dir, watching, enabled, overrides: [{program, file, params, state, error?}], native_shaders?, problems, programs, last_dump}` |
| `render.reload` | act | `{dir?}` → `{loaded, changed, native_shaders?, problems, generation}` |
| `render.programs` | read | `{vertex?, limit?}` → `{total, programs: [{program, shader, vertex, textures, discards, warnings, override}]}` |
| `render.dump` | act | `{program?, to?}` → queued; written at the next frame |
| `render.param` | act | `{}` list, `{name}` read, `{name, value}` set, `{name, value: null}` reset; the host's own too: `sun.*`, `clouds.<field>` ([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live") |
| `render.toggle` | act | `{}` list, `{name}` read, `{name, on}` set, `{name, on: null}` reset |

Native shader status rows carry `file`, the `requested` and `active`
generations, and `stock` for the active generation. The request's `state`
is `pending`, `applied` or `rejected`, with `error` on rejection.
The active generation stays available after rejection.

Integers take numbers or hex strings. Arrays such as `f32[3]` take several
values, enums take names and flags take an array of names. A `char[n]` field
takes one string of at most n − 1 printable ASCII characters. Datums use
`"0x…"` or null and unknown bytes use hex.

## Where the pieces are

- `crates/platform/hot-render`: the hub (overrides, parameters, toggles, dumps),
  the interface check, the directory watch. No GPU.
- `crates/extensions/hot-tags`: the tag index in guest memory, paths, values, the
  editor and journal.
- `crates/extensions/agent/src/hot.rs`, `crates/extensions/agent-proto/src/hot.rs`: the methods.
- `crates/extensions/game-core/src/hot_glue.rs`: installs them on the agent with the
  runtime's memory and the map file's names.
- `crates/apps/cmd-dev/src/agent_hot_cmd.rs`: `h2 agent edit …`, `h2 agent render …`.

## What is left

- **Live placement** (slice 4). A scenario placement is read when its
  object is made, so editing it shows only on respawn. Moving a live
  object means writing the object's own position and letting the engine
  re-cluster it; that needs the object update path read first
  (docs/formats/tags/objects.md), not a blind write.
- **Definitions for lights, fog and sky.** Their groups have no
  definition yet, so they take raw fields only. Names need engine
  evidence, as the other definitions have (docs/formats/tags/tag-definitions.md).
- **Native pass knobs.** The `pass.*` toggles skip whole native passes
  ([agent-api-edit.md, "Pass toggles"](../../extensions/agent/agent-api-edit.md#pass-toggles)); no native
  pass reads a parameter yet. The candidates are Vibey lighting's shadow
  factor and the reprojection's limits, owned by other work at the moment.
- **`impl.render.*` at run time.** Those switches choose guest-function
  overrides when the feature plan is built; switching one mid-run means
  swapping dispatch entries while the render front-end may be inside
  them. Not attempted.
- **Finding a program on screen.** Today: dump, override with a flat
  colour, look. A `render.highlight {program}` that does that in one call
  would help.
- **A first-frame flash.** A program first seen after its override was
  loaded draws one frame with its translation before the provider's next
  look swaps it.
